//! FiatLife's own routes (SCHEMA §3.2). Each answers only from records the caller can see
//! (B §16 rule 2).

use std::collections::{BTreeMap, HashMap};

use axum::body::Bytes;
use axum::extract::{Path, Query, State as AxState};
use axum::http::Method;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use rusqlite::types::Value as SqlValue;
use rusqlite::Transaction;
use serde_json::{json, Map, Value};

use homebrew_server::accounts::{household_tx, Household};
use homebrew_server::auth::Caller;
use homebrew_server::records::{self, Record};
use homebrew_server::routes::{Access, Ctx, RouteTable, Scope};
use homebrew_server::{ApiError, ApiResult, State};

use crate::balances;
use crate::cards::btc_price;
use crate::rules::{self, fmt_money, money, NetWorth};
use crate::types::{person_of, visible_rows, yes_no, Owner};

type Q = Query<HashMap<String, String>>;

pub fn register(t: &mut RouteTable) {
    t.add(Method::POST, "/households/{slug}/bills/{id}/pay", Access::Token(Scope::Write), pay_route);
    t.add(Method::GET, "/households/{slug}/bills/due", Access::Token(Scope::Read), due_route);
    t.add(Method::GET, "/households/{slug}/net-worth", Access::Token(Scope::Read), net_worth_route);
    t.add(Method::GET, "/households/{slug}/net-worth/history", Access::Token(Scope::Read), net_worth_history_route);
    t.add(Method::GET, "/households/{slug}/companies/{id}/history", Access::Token(Scope::Read), history_route);
    t.add(Method::POST, "/households/{slug}/share", Access::Session, share_route);
    t.add(Method::GET, "/btc/price", Access::Token(Scope::Read), price_route);
}

pub fn invalid(f: &str) -> ApiError {
    ApiError::Validation(f.into())
}

pub fn body(b: &Bytes, allowed: &[&str]) -> ApiResult<Map<String, Value>> {
    let v: Value = serde_json::from_slice(b).map_err(|_| ApiError::BadRequest(homebrew_server::error::bad::BODY))?;
    let Value::Object(m) = v else { return Err(ApiError::BadRequest(homebrew_server::error::bad::BODY)) };
    match m.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(k) => Err(invalid(k)),
        None => Ok(m),
    }
}

pub fn owner_of(q: &HashMap<String, String>, caller: &Caller) -> ApiResult<Owner> {
    q.get("owner").map_or(Ok(Owner::All), |v| Owner::parse(v, caller))
}

/// Add a payment to a bill and mark it paid; the payment's id. `covers` is the due date it is for,
/// when that is known: a renewal paid a day early is still that renewal's.
#[allow(clippy::too_many_arguments)]
pub fn pay(tx: &Transaction<'_>, st: &State, caller: &Caller, h: &Household, bill: &Record, date: &str, amount: &str, version: i64, covers: Option<&str>) -> ApiResult<String> {
    let (rt, prt) = (st.app.record("bill").expect("bill"), st.app.record("bill_payment").expect("bill_payment"));
    let covers = covers.filter(|_| bill.str("renewal_date").is_some());
    // For a date before the statement the bill is on: that one is still to pay.
    let older = match (covers, bill.str("renewal_date")) {
        (Some(c), Some(on)) => c < on && crate::statements::exists(tx, &bill.id, on)?,
        _ => false,
    };
    if !older {
        // The edit first: it refuses a reader and a stale version before anything is written.
        let last = bill.str("last_paid_date").max(Some(date)).max(covers);
        let edit = json!({"is_paid": true, "last_paid_date": last}).as_object().cloned().unwrap_or_default();
        records::edit(tx, st, caller, h, rt, bill, edit, version)?;
    }
    let pay = json!({"bill_id": bill.id, "paid_date": date, "amount": amount}).as_object().cloned().unwrap_or_default();
    Ok(match records::create(tx, st, caller, h, prt, pay)? {
        records::Created::New(p) | records::Created::Existing(p) => p.id,
    })
}

/// `{paid_date, amount, expected_version}`: the payment and the bill's paid state in one write.
async fn pay_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path((slug, id)): Path<(String, String)>, b: Bytes) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let m = body(&b, &["paid_date", "amount", "expected_version"])?;
    let version = records::expected_version(&ctx, &m)?;
    let date = m.get("paid_date").and_then(Value::as_str).filter(|d| rules::parse_date(d).is_some()).ok_or_else(|| invalid("paid_date"))?.to_string();
    let amount = match m.get("amount") {
        Some(Value::String(a)) => a.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => return Err(invalid("amount")),
    };
    if money(&amount).is_none_or(|a| a <= 0) {
        return Err(invalid("amount"));
    }
    let st = s.clone();
    let v = s
        .db
        .write(move |tx| -> ApiResult<Value> {
            let h = household_tx(tx, &caller, &slug)?;
            let rt = st.app.record("bill").expect("bill");
            let bill = records::visible_in(tx, &caller, &h, rt, &id)?;
            pay(tx, &st, &caller, &h, &bill, &date, &amount, version, None)?;
            let now = records::load(tx, rt, &bill.id)?.ok_or(ApiError::NotFound)?;
            Ok(records::to_json(tx, &st, &caller, rt, &now, &h.slug)?)
        })
        .await?;
    Ok(Json(v).into_response())
}

/// Sums of what is due: how many, their full amounts, and what the household carries.
#[derive(Default, Clone)]
struct Due {
    count: i64,
    amount: i128,
    carried: i128,
}

impl Due {
    fn add(&mut self, amount: i128, carried: i128) {
        self.count += 1;
        self.amount += amount;
        self.carried += carried;
    }
    fn to_json(&self) -> Value {
        json!({"count": self.count, "amount": fmt_money(self.amount), "carried_amount": fmt_money(self.carried)})
    }
}

async fn due_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(slug): Path<String>, Query(q): Q) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let within = match q.get("within_days") {
        None => 30,
        Some(v) => v.parse::<i64>().ok().filter(|n| (0..=366).contains(n)).ok_or_else(|| invalid("within_days"))?,
    };
    let owner = owner_of(&q, &caller)?;
    let st = s.clone();
    let v = s
        .db
        .read(move |tx| -> ApiResult<Value> {
            let h = household_tx(tx, &caller, &slug)?;
            let today = st.today();
            let until = rules::shift_days(&today, within).ok_or_else(|| invalid("within_days"))?;
            let mut total = Due::default();
            let mut by: BTreeMap<String, Due> = BTreeMap::new();
            let mut count = |who: &str, amount: i128, carried: i128| {
                total.add(amount, carried);
                by.entry(who.to_string()).or_default().add(amount, carried);
            };
            let (cond, mut args) = owner.sql("bill");
            args.push(SqlValue::Text(until.clone()));
            let bills = visible_rows(tx, &st, &caller, &h.id, "bill", &format!("{cond} AND r.is_cancelled = 0 AND r.next_due_date <= ?"), args, "r.next_due_date, r.id")?;
            let mut due = vec![];
            for b in &bills {
                let (amount, carried) = (rules::amount_due(&b.fields), rules::carried(&b.fields));
                // Untagged, it is its owner's (Sam, 21 Dec 2026).
                let person = person_of(tx, b)?.unwrap_or_else(|| b.owner_user_id.clone());
                count(&person, amount, carried);
                let date = b.str("next_due_date").unwrap_or("");
                due.push(json!({
                    "ref": st.ref_of("bill", &b.id),
                    "id": b.id,
                    "person": person,
                    "coverage": b.str("coverage"),
                    "name": b.str("name"),
                    "amount": fmt_money(amount),
                    "carried_amount": fmt_money(carried),
                    "next_due_date": date,
                    "days_until": rules::days_between(&today, date),
                    "auto_pay": yes_no(&b.fields, "auto_pay"),
                }));
            }
            // Cards' and loans' minimums, except where a bill already stands for the account.
            let (cond, args) = owner.sql("credit_account");
            let unbilled = "NOT EXISTS (SELECT 1 FROM bills b WHERE b.credit_account_id = r.id AND b.deleted_utc IS NULL AND b.is_cancelled = 0)";
            let mut debt = vec![];
            for a in visible_rows(tx, &st, &caller, &h.id, "credit_account", &format!("{cond} AND {unbilled}"), args, "r.id")? {
                let amount = rules::minimum_due(&a.fields);
                let Some(date) = rules::account_due(a.fields.get("due_day").and_then(Value::as_i64).unwrap_or(1), &today) else { continue };
                if amount <= 0 || date > until {
                    continue;
                }
                let person = (!yes_no(&a.fields, "joint")).then(|| a.owner_user_id.clone());
                count(person.as_deref().unwrap_or("joint"), amount, amount);
                debt.push((date.clone(), json!({
                    "ref": st.ref_of("credit_account", &a.id),
                    "id": a.id,
                    "person": person,
                    "name": a.str("name"),
                    "amount": fmt_money(amount),
                    "next_due_date": date,
                    "days_until": rules::days_between(&today, &date),
                })));
            }
            debt.sort_by(|a, b| a.0.cmp(&b.0));
            Ok(json!({
                "due": due,
                "debt": debt.into_iter().map(|d| d.1).collect::<Vec<_>>(),
                "total": total.to_json(),
                "by_person": by.iter().map(|(k, d)| (k.clone(), d.to_json())).collect::<Map<_, _>>(),
            }))
        })
        .await?;
    Ok(Json(v).into_response())
}

async fn net_worth_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(slug): Path<String>, Query(q): Q) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let owner = owner_of(&q, &caller)?;
    let st = s.clone();
    let v = s
        .db
        .read(move |tx| -> ApiResult<Value> {
            let h = household_tx(tx, &caller, &slug)?;
            let mut all = NetWorth::default();
            let mut by: BTreeMap<String, NetWorth> = BTreeMap::new();
            for t in ["bank_account", "cash_holding", "btc_wallet", "credit_account"] {
                let (cond, args) = owner.sql(t);
                for r in visible_rows(tx, &st, &caller, &h.id, t, &cond, args, "r.id")? {
                    all.add(t, &r.fields);
                    let who = if yes_no(&r.fields, "joint") { "joint".to_string() } else { r.owner_user_id.clone() };
                    by.entry(who).or_default().add(t, &r.fields);
                }
            }
            let price = btc_price(tx)?;
            let usd = price.as_ref().and_then(|p| p["usd"].as_str());
            let mut m = all.to_json(usd);
            m.insert("by_person".into(), Value::Object(by.iter().map(|(k, n)| (k.clone(), Value::Object(n.to_json(usd)))).collect()));
            m.insert("btc_price".into(), price.clone().unwrap_or(Value::Null));
            Ok(Value::Object(m))
        })
        .await?;
    Ok(Json(v).into_response())
}

/// `?days=` (1 to 1830, else 90) and `owner=`.
async fn net_worth_history_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(slug): Path<String>, Query(q): Q) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let days = match q.get("days") {
        None => 90,
        Some(v) => v.parse::<i64>().ok().filter(|n| (1..=balances::MAX_DAYS).contains(n)).ok_or_else(|| invalid("days"))?,
    };
    let owner = owner_of(&q, &caller)?;
    let st = s.clone();
    let v = s
        .db
        .read(move |tx| -> ApiResult<Value> {
            let h = household_tx(tx, &caller, &slug)?;
            Ok(balances::history(tx, &st, &caller, &h.id, &owner, days)?)
        })
        .await?;
    Ok(Json(v).into_response())
}

async fn history_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path((slug, id)): Path<(String, String)>) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let st = s.clone();
    let v = s
        .db
        .read(move |tx| -> ApiResult<Value> {
            let h = household_tx(tx, &caller, &slug)?;
            let c = records::visible_in(tx, &caller, &h, st.app.record("company").expect("company"), &id)?;
            let me = || vec![SqlValue::Text(c.id.clone())];
            let bills = visible_rows(tx, &st, &caller, &h.id, "bill", "r.company_id = ?", me(), "r.updated_utc DESC, r.id DESC")?;
            let names: HashMap<&str, &str> = bills.iter().map(|b| (b.id.as_str(), b.str("name").unwrap_or(""))).collect();
            let pays = visible_rows(
                tx,
                &st,
                &caller,
                &h.id,
                "bill_payment",
                "r.bill_id IN (SELECT id FROM bills WHERE company_id = ? AND deleted_utc IS NULL)",
                me(),
                "r.paid_date DESC, r.id DESC",
            )?;
            let total: i128 = pays.iter().filter_map(|p| p.str("amount").and_then(money)).sum();
            Ok(json!({
                "ref": st.ref_of("company", &c.id),
                "name": c.str("name"),
                "bills": bills.iter().map(|b| json!({
                    "ref": st.ref_of("bill", &b.id),
                    "id": b.id,
                    "name": b.str("name"),
                    "amount": fmt_money(rules::amount_due(&b.fields)),
                    "next_due_date": b.str("next_due_date"),
                    "is_cancelled": yes_no(&b.fields, "is_cancelled"),
                })).collect::<Vec<_>>(),
                "payments": pays.iter().map(|p| json!({
                    "ref": st.ref_of("bill_payment", &p.id),
                    "id": p.id,
                    "bill_id": p.str("bill_id"),
                    "bill_name": p.str("bill_id").and_then(|b| names.get(b)),
                    "paid_date": p.str("paid_date"),
                    "amount": p.str("amount").and_then(money).map(fmt_money),
                })).collect::<Vec<_>>(),
                "total_paid": fmt_money(total),
                "payment_count": pays.len(),
                "last_paid_date": pays.first().and_then(|p| p.str("paid_date")),
            }))
        })
        .await?;
    Ok(Json(v).into_response())
}

/// `{visibility, types?, ids?}`: many of the caller's own records at once, all or none, each with
/// the checks a single edit makes.
async fn share_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(slug): Path<String>, b: Bytes) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let m = body(&b, &["visibility", "types", "ids"])?;
    let vis = m.get("visibility").and_then(Value::as_str).filter(|v| ["private", "household"].contains(v)).ok_or_else(|| invalid("visibility"))?.to_string();
    let strings = |k: &str| -> ApiResult<Vec<String>> {
        match m.get(k) {
            None | Some(Value::Null) => Ok(vec![]),
            Some(Value::Array(a)) if a.len() <= 1000 => a.iter().map(|x| x.as_str().map(str::to_string).ok_or_else(|| invalid(k))).collect(),
            _ => Err(invalid(k)),
        }
    };
    let (types, ids) = (strings("types")?, strings("ids")?);
    if types.is_empty() && ids.is_empty() {
        return Err(invalid("ids"));
    }
    let st = s.clone();
    let changed = s
        .db
        .write(move |tx| -> ApiResult<usize> {
            let h = household_tx(tx, &caller, &slug)?;
            let mut todo = vec![];
            for t in &types {
                let rt = st.app.record(t).filter(|r| r.parent.is_none()).ok_or_else(|| invalid("types"))?;
                if rt.always_shared && vis == "private" {
                    return Err(invalid("visibility"));
                }
                let mine = Owner::Person(caller.user_id.clone()).sql("");
                for r in visible_rows(tx, &st, &caller, &h.id, t, &mine.0, mine.1, "r.id")? {
                    todo.push((rt, r.id));
                }
            }
            for id in &ids {
                let (rt, r) = records::find_any(tx, &st, &id.to_ascii_lowercase())?.ok_or(ApiError::NotFound)?;
                if r.household_id != h.id || !records::can_see(tx, &caller, &r)? {
                    return Err(ApiError::NotFound);
                }
                if r.owner_user_id != caller.user_id {
                    return Err(ApiError::Forbidden);
                }
                todo.push((rt, r.id));
            }
            let mut n = 0;
            for (rt, id) in todo {
                // Read again: sharing one record can touch another in the list.
                let r = records::load(tx, rt, &id)?.ok_or(ApiError::NotFound)?;
                if r.visibility == vis {
                    continue;
                }
                let v = r.version;
                records::edit(tx, &st, &caller, &h, rt, &r, Map::from_iter([("visibility".to_string(), json!(vis))]), v)?;
                n += 1;
            }
            Ok(n)
        })
        .await?;
    Ok(Json(json!({"changed": changed})).into_response())
}

async fn price_route(AxState(s): AxState<State>) -> ApiResult<Response> {
    let v = s.db.read(move |tx| -> ApiResult<Value> { btc_price(tx)?.ok_or(ApiError::NotFound) }).await?;
    Ok(Json(v).into_response())
}
