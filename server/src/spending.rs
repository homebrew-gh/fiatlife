//! Routes over bank transactions: reading them, choosing categories, merchant rules, and tying a
//! payment to its bill (SCHEMA §3.2). Every answer holds only transactions of accounts the caller
//! can see.
//!
//! An agent's key holds `draft`, never `write`. Here it may set a category where no person or rule
//! has, and keep rules of its own; nothing else. Each run can be undone (PROPOSALS F15).

use std::collections::{BTreeMap, HashMap};

use axum::body::Bytes;
use axum::extract::{Path, Query, State as AxState};
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use rusqlite::types::Value as SqlValue;
use rusqlite::{params, params_from_iter, OptionalExtension, Row, Transaction};
use serde_json::{json, Map, Value};

use homebrew_server::accounts::{household_tx, Household};
use homebrew_server::auth::Caller;
use homebrew_server::records::{self, Record};
use homebrew_server::routes::{Access, Ctx, RouteTable, Scope};
use homebrew_server::util::{b64url, b64url_decode, parse_limit};
use homebrew_server::{ApiError, ApiResult, State};

use crate::links;
use crate::routes::{body, invalid, owner_of};
use crate::rules::{add_months, fmt_money, money, parse_date, shift_days};
use crate::transactions::{self as txs, HIDDEN, INCOME, SPLIT, TRANSFER};
use crate::types::{budget_kind, is_member, visible_rows, Owner};

type Q = Query<HashMap<String, String>>;

/// The most categories one request sets.
const MOST: usize = 500;
/// How far back a payment is still offered to a bill.
const RECENT_DAYS: i64 = 45;
const NONE: &str = "NONE";

pub fn register(t: &mut RouteTable) {
    let p = |rest: &str| format!("/households/{{slug}}/{rest}");
    t.add(Method::GET, &p("transactions"), Access::Token(Scope::Read), list_route);
    t.add(Method::POST, &p("transactions/categorize"), Access::Token(Scope::Draft), categorize_route);
    t.add(Method::GET, &p("transactions/batches"), Access::Token(Scope::Read), batches_route);
    t.add(Method::POST, &p("transactions/batches/{id}/undo"), Access::Token(Scope::Write), undo_route);
    t.add(Method::POST, &p("transactions/{id}/split"), Access::Token(Scope::Write), split_route);
    t.add(Method::POST, &p("transactions/{id}/bill"), Access::Token(Scope::Write), bill_route);
    t.add(Method::POST, &p("transactions/{id}/price"), Access::Token(Scope::Write), price_route);
    t.add(Method::GET, &p("transaction-rules"), Access::Token(Scope::Read), rules_route);
    t.add(Method::POST, &p("transaction-rules"), Access::Token(Scope::Draft), add_rule_route);
    t.add(Method::DELETE, &p("transaction-rules/{id}"), Access::Token(Scope::Draft), delete_rule_route);
    t.add(Method::GET, &p("spending"), Access::Token(Scope::Read), spending_route);
}

/// The accounts whose transactions the caller can see, by id.
pub(crate) fn places(tx: &Transaction<'_>, st: &State, caller: &Caller, h: &Household, owner: &Owner) -> rusqlite::Result<HashMap<String, Record>> {
    let mut out = HashMap::new();
    for t in ["bank_account", "credit_account"] {
        let (cond, args) = owner.sql(t);
        out.extend(visible_rows(tx, st, caller, &h.id, t, &cond, args, "r.id")?.into_iter().map(|r| (r.id.clone(), r)));
    }
    Ok(out)
}

pub(crate) fn ids(places: &HashMap<String, Record>) -> SqlValue {
    SqlValue::Text(json!(places.keys().collect::<Vec<_>>()).to_string())
}

pub(crate) fn writer(tx: &Transaction<'_>, caller: &Caller, slug: &str) -> ApiResult<Household> {
    let h = household_tx(tx, caller, slug)?;
    if h.role.writes() { Ok(h) } else { Err(ApiError::Forbidden) }
}

/// A category a transaction may have: the budget's, or one of the three that aren't spending.
fn check_category(tx: &Transaction<'_>, h: &Household, c: &str, field: &str) -> ApiResult<()> {
    let member = match c.split_once(':') {
        Some((_, u)) => is_member(tx, &h.id, u)?,
        None => true,
    };
    if member && ([INCOME, TRANSFER, HIDDEN].contains(&c) || budget_kind(c).is_some()) { Ok(()) } else { Err(invalid(field)) }
}

pub(crate) struct One {
    pub(crate) id: String,
    account: String,
    date: String,
    amount: String,
    pub(crate) category: Option<String>,
    splits: Option<Value>,
    json: Value,
    words: String,
    bill: Option<String>,
    not_a_bill: bool,
}

const COLUMNS: &str = "t.id, t.account_id, t.date, t.amount, t.category, t.source, t.splits_json, t.pending, t.description, t.payee, t.memo, t.merchant, t.set_by, t.set_utc, t.rule_id, t.bill_id, t.payment_id, t.not_a_bill, t.account_type, t.bill_auto";

fn one(r: &Row<'_>) -> rusqlite::Result<One> {
    let t = |i: usize| r.get::<_, Option<String>>(i);
    let splits = t(6)?.and_then(|s| serde_json::from_str::<Value>(&s).ok());
    let (id, account, date, amount, category, source): (String, String, String, String, _, _) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, t(4)?, t(5)?);
    let (description, payee, memo): (String, String, String) = (r.get(8)?, r.get(9)?, r.get(10)?);
    let (bill, not_a_bill) = (t(15)?, r.get(17)?);
    let json = json!({
        "id": id, "account_id": account, "account_type": t(18)?, "date": date, "pending": r.get::<_, bool>(7)?, "amount": amount,
        "description": description, "payee": payee, "memo": memo, "merchant": t(11)?,
        "category": category, "source": source, "splits": splits, "set_by": t(12)?, "set_utc": t(13)?, "rule_id": t(14)?,
        "bill_id": bill, "payment_id": t(16)?, "bill_auto": r.get::<_, bool>(19)?,
    });
    Ok(One { words: format!("{description} {payee} {memo}"), id, account, date, amount, category, splits, json, bill, not_a_bill })
}

/// One transaction the caller can see. Hidden and missing are the same `404`.
pub(crate) fn find(tx: &Transaction<'_>, st: &State, caller: &Caller, h: &Household, id: &str) -> ApiResult<(One, Record)> {
    let t = tx.query_row(&format!("SELECT {COLUMNS} FROM bank_transactions t WHERE t.id = ?1 AND t.household_id = ?2"), [&id.to_ascii_lowercase(), &h.id], one).optional()?.ok_or(ApiError::NotFound)?;
    let place = places(tx, st, caller, h, &Owner::All)?.remove(&t.account).ok_or(ApiError::NotFound)?;
    Ok((t, place))
}

/// A bill is only suggested until a person has sorted the transaction: by then they have looked.
fn show(mut t: One, place: Option<&Record>, bills: &txs::Bills, since: &str) -> Value {
    let amount = money(&t.amount).unwrap_or(0);
    let merchant = t.json["merchant"].as_str().unwrap_or("").to_string();
    let charge = place.map(|p| txs::Charge { date: &t.date, amount, merchant: &merchant, words: &t.words, owner: &p.owner_user_id, shared: p.visibility == "household" });
    let recent = charge.as_ref().filter(|_| t.date.as_str() >= since);
    let ask = recent.filter(|_| t.bill.is_none() && !t.not_a_bill && t.json["source"] != "person").and_then(|c| bills.guess(c));
    let was = recent.and_then(|_| bills.old_price(t.bill.as_deref()?, t.json["payment_id"].as_str()?, -amount));
    let marks = charge.as_ref().zip(t.bill.as_deref()).is_some_and(|(c, b)| bills.marks(b, c));
    t.json["suggested_bill"] = json!(ask.map(|g| {
        let others: Vec<Value> = g.others.iter().map(|(id, name)| json!({"id": id, "name": name})).collect();
        json!({"id": g.id, "name": g.name, "amount": fmt_money(g.amount), "others": others})
    }));
    // The bill's price before this payment, when it looks to have changed.
    t.json["old_price"] = json!(was.map(fmt_money));
    t.json["bill_marks_next"] = json!(marks);
    t.json["account_name"] = json!(place.and_then(|p| p.str("name")));
    t.json["account_visibility"] = json!(place.map(|p| &p.visibility));
    t.json["owner_user_id"] = json!(place.map(|p| &p.owner_user_id));
    t.json
}

pub(crate) fn show_one(tx: &Transaction<'_>, st: &State, caller: &Caller, h: &Household, id: &str) -> ApiResult<Value> {
    let (t, place) = find(tx, st, caller, h, id)?;
    let since = shift_days(&st.today(), -RECENT_DAYS).unwrap_or_default();
    Ok(show(t, Some(&place), &txs::open_bills(tx, st, &h.id)?, &since))
}

fn date_arg(q: &HashMap<String, String>, k: &str) -> ApiResult<Option<String>> {
    match q.get(k) {
        Some(d) if parse_date(d).is_none() => Err(invalid(k)),
        d => Ok(d.cloned()),
    }
}

/// Newest first. `category=NONE` is what still needs one; `source=person` is what a person chose.
async fn list_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(slug): Path<String>, Query(q): Q) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let owner = owner_of(&q, &caller)?;
    let limit = parse_limit(q.get("limit").map(String::as_str), 1, 500, 100).ok_or_else(|| invalid("limit"))?;
    let (from, to) = (date_arg(&q, "from")?, date_arg(&q, "to")?);
    let after = match q.get("cursor") {
        None => None,
        Some(c) => Some(b64url_decode(c).and_then(|b| String::from_utf8(b).ok()).and_then(|t| t.split_once('|').map(|(a, b)| (a.to_string(), b.to_string()))).ok_or_else(|| invalid("cursor"))?),
    };
    let (st, who) = (s.clone(), caller.clone());
    let mut v = s
        .db
        .read(move |tx| -> ApiResult<Value> {
            let h = household_tx(tx, &caller, &slug)?;
            let places = places(tx, &st, &caller, &h, &owner)?;
            let (mut wh, mut p) = (vec!["t.account_id IN (SELECT value FROM json_each(?))".to_string()], vec![ids(&places)]);
            let mut add = |sql: &str, v: String| {
                wh.push(sql.into());
                p.push(SqlValue::Text(v));
            };
            if let Some(d) = from {
                add("t.date >= ?", d);
            }
            if let Some(d) = to {
                add("t.date <= ?", d);
            }
            if let Some(i) = q.get("id") {
                add("t.id = ?", i.to_ascii_lowercase());
            }
            if let Some(a) = q.get("account_id") {
                add("t.account_id = ?", a.to_ascii_lowercase());
            }
            if let Some(x) = q.get("source") {
                add("t.source = ?", x.clone());
            }
            if let Some(m) = q.get("merchant") {
                add("t.merchant = ?", txs::rule_text(m));
            }
            if let Some(x) = q.get("q").filter(|x| !x.trim().is_empty()) {
                add("instr(lower(t.payee || ' ' || t.description || ' ' || t.memo || ' ' || t.merchant), ?) > 0", x.trim().to_lowercase());
            }
            match q.get("category").map(String::as_str) {
                None => {}
                Some(NONE) => add("t.category IS NULL AND ? <> ''", NONE.into()),
                Some(c) => add("? IN (SELECT t.category UNION ALL SELECT json_extract(value, '$.category') FROM json_each(coalesce(t.splits_json, '[]')))", c.into()),
            }
            let count: i64 = tx.query_row(&format!("SELECT count(*) FROM bank_transactions t WHERE {}", wh.join(" AND ")), params_from_iter(p.iter()), |r| r.get(0))?;
            if let Some((d, i)) = after {
                wh.push("(t.date, t.id) < (?, ?)".into());
                p.extend([SqlValue::Text(d), SqlValue::Text(i)]);
            }
            let mut rows: Vec<One> = tx
                .prepare(&format!("SELECT {COLUMNS} FROM bank_transactions t WHERE {} ORDER BY t.date DESC, t.id DESC LIMIT {}", wh.join(" AND "), limit + 1))?
                .query_map(params_from_iter(p.iter()), one)?
                .collect::<Result<_, _>>()?;
            let more = rows.len() as i64 > limit;
            rows.truncate(limit as usize);
            let next = rows.last().filter(|_| more).map(|t| b64url(format!("{}|{}", t.date, t.id).as_bytes()));
            let open = txs::open_bills(tx, &st, &h.id)?;
            let since = shift_days(&st.today(), -RECENT_DAYS).unwrap_or_default();
            let list: Vec<Value> = rows.into_iter().map(|t| { let place = places.get(&t.account); show(t, place, &open, &since) }).collect();
            Ok(json!({"transactions": list, "count": count, "next_cursor": next}))
        })
        .await?;
    if let Some(list) = v["transactions"].as_array_mut() {
        links::attach(&s, &who, list).await?;
    }
    Ok(Json(v).into_response())
}

/// `{items: [{id, category}]}`; a `null` category goes back to what the server works out. A person
/// sets any of them. An agent is told which it may not change, and the rest are set.
async fn categorize_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(slug): Path<String>, b: Bytes) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let m = body(&b, &["items"])?;
    let items: Vec<(String, Option<String>)> = m
        .get("items")
        .and_then(Value::as_array)
        .filter(|l| !l.is_empty() && l.len() <= MOST)
        .and_then(|l| {
            l.iter()
                .map(|i| {
                    let o = i.as_object().filter(|o| o.keys().all(|k| k == "id" || k == "category"))?;
                    let c = match o.get("category")? {
                        Value::Null => None,
                        c => Some(c.as_str()?.to_string()),
                    };
                    Some((o.get("id")?.as_str()?.to_ascii_lowercase(), c))
                })
                .collect()
        })
        .ok_or_else(|| invalid("items"))?;
    let st = s.clone();
    let v = s
        .db
        .write(move |tx| -> ApiResult<Value> {
            let h = writer(tx, &caller, &slug)?;
            for (_, c) in &items {
                c.as_deref().map_or(Ok(()), |c| check_category(tx, &h, c, "category"))?;
            }
            let places = places(tx, &st, &caller, &h, &Owner::All)?;
            let agent = caller.is_agent();
            let (by, now) = (caller.provenance(), st.now());
            let (mut n, mut skipped, mut batch) = (0, vec![], None);
            for (id, c) in items {
                let have: Option<(String, Option<String>)> =
                    tx.query_row("SELECT account_id, source FROM bank_transactions WHERE id = ?1 AND household_id = ?2", [&id, &h.id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
                let source = have.filter(|(a, _)| places.contains_key(a)).map(|(_, s)| s);
                let why = match source.as_ref().map(Option::as_deref) {
                    None => Some("not found"),
                    Some(Some("person")) if agent => Some("a person chose it"),
                    Some(Some("rule")) if agent => Some("a rule covers it"),
                    Some(src) if agent && c.is_none() && src != Some("agent") => Some("not set by an agent"),
                    _ => None,
                };
                if let Some(why) = why {
                    skipped.push(json!({"id": id, "reason": why}));
                    continue;
                }
                if agent && c.is_some() && batch.is_none() {
                    batch = Some(txs::batch(tx, &st, &h.id, &caller.user_id, &by)?);
                }
                let set = c.as_ref().map(|_| (if agent { "agent" } else { "person" }, by.as_str(), now.as_str()));
                tx.execute(
                    "UPDATE bank_transactions SET category = ?2, source = ?3, set_by = ?4, set_utc = ?5, batch_id = ?6, rule_id = NULL, splits_json = NULL WHERE id = ?1",
                    params![id, c, set.map(|s| s.0), set.map(|s| s.1), set.map(|s| s.2), batch.as_ref().filter(|_| c.is_some())],
                )?;
                n += 1;
            }
            txs::settle(tx, &h.id)?;
            Ok(json!({"changed": n, "skipped": skipped}))
        })
        .await?;
    Ok(Json(v).into_response())
}

/// `{splits: [{category, amount}]}`: two or more parts that add up to it, or none to join it again.
async fn split_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path((slug, id)): Path<(String, String)>, b: Bytes) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let m = body(&b, &["splits"])?;
    let parts: Vec<(String, i128)> = m
        .get("splits")
        .and_then(Value::as_array)
        .filter(|l| l.len() <= 20 && l.len() != 1)
        .and_then(|l| l.iter().map(|p| Some((p["category"].as_str()?.to_string(), money(p["amount"].as_str()?).filter(|a| *a > 0)?))).collect())
        .ok_or_else(|| invalid("splits"))?;
    let (st, who) = (s.clone(), caller.clone());
    let v = s
        .db
        .write(move |tx| -> ApiResult<Value> {
            let h = writer(tx, &caller, &slug)?;
            let (t, _) = find(tx, &st, &caller, &h, &id)?;
            for (c, _) in &parts {
                check_category(tx, &h, c, "splits")?;
            }
            if parts.is_empty() {
                tx.execute("UPDATE bank_transactions SET category = NULL, source = NULL, set_by = NULL, set_utc = NULL, splits_json = NULL WHERE id = ?1 AND category = 'SPLIT'", [&t.id])?;
            } else {
                if Some(parts.iter().map(|p| p.1).sum::<i128>()) != money(&t.amount).map(i128::abs) {
                    return Err(invalid("splits"));
                }
                let list: Vec<Value> = parts.iter().map(|(c, a)| json!({"category": c, "amount": fmt_money(*a)})).collect();
                tx.execute(
                    "UPDATE bank_transactions SET category = ?2, source = 'person', set_by = ?3, set_utc = ?4, splits_json = ?5, rule_id = NULL, batch_id = NULL WHERE id = ?1",
                    params![t.id, SPLIT, caller.provenance(), st.now(), Value::Array(list).to_string()],
                )?;
            }
            txs::settle(tx, &h.id)?;
            show_one(tx, &st, &caller, &h, &t.id)
        })
        .await?;
    links::answer(&s, &who, v).await
}

/// Mark what can be marked without asking, then sort everything again.
pub(crate) fn mark_and_settle(tx: &Transaction<'_>, st: &State, caller: &Caller, h: &Household) -> ApiResult<()> {
    let since = shift_days(&st.today(), -RECENT_DAYS).unwrap_or_default();
    txs::mark_paid(tx, st, caller, h, &places(tx, st, caller, h, &Owner::All)?, &since)?;
    Ok(txs::settle(tx, &h.id)?)
}

/// `{bill_id}`: this money paid that bill, and later charges like it will mark it paid. A payment
/// already recorded for the amount that week is the one meant; otherwise it is recorded, and the
/// bill marked paid. `null`: it paid no bill. A payment recorded because of it is taken back, and
/// charges like it are asked about again.
async fn bill_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path((slug, id)): Path<(String, String)>, b: Bytes) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let m = body(&b, &["bill_id"])?;
    let bill_id = match m.get("bill_id") {
        Some(Value::Null) => None,
        Some(Value::String(b)) => Some(b.to_ascii_lowercase()),
        _ => return Err(invalid("bill_id")),
    };
    let (st, who) = (s.clone(), caller.clone());
    let v = s
        .db
        .write(move |tx| -> ApiResult<Value> {
            let h = writer(tx, &caller, &slug)?;
            let (t, _) = find(tx, &st, &caller, &h, &id)?;
            match bill_id {
                None => {
                    txs::untie(tx, &st, &caller, &h, &t.id)?;
                    tx.execute("UPDATE bank_transactions SET not_a_bill = 1 WHERE id = ?1", [&t.id])?;
                }
                Some(b) => {
                    let rt = st.app.record("bill").expect("bill");
                    let bill = records::visible_in(tx, &caller, &h, rt, &b).map_err(|_| invalid("bill_id"))?;
                    let amount = money(&t.amount).filter(|a| *a < 0).ok_or_else(|| invalid("bill_id"))?;
                    if t.bill.as_deref() != Some(bill.id.as_str()) {
                        txs::untie(tx, &st, &caller, &h, &t.id)?;
                        let due = txs::open_bills(tx, &st, &h.id)?.due(&bill.id, &t.date);
                        txs::tie(tx, &st, &caller, &h, &t.id, &t.date, amount, &bill, due.as_deref(), false)?;
                    }
                    txs::learn(tx, &h.id, &caller.user_id, &bill.id, t.json["merchant"].as_str().unwrap_or(""), &t.date)?;
                }
            }
            mark_and_settle(tx, &st, &caller, &h)?;
            show_one(tx, &st, &caller, &h, &t.id)
        })
        .await?;
    links::answer(&s, &who, v).await
}

/// `{update}`: what this charge came to is the bill's price from now on, or (`false`) it isn't and
/// that amount isn't asked about again.
async fn price_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path((slug, id)): Path<(String, String)>, b: Bytes) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let update = body(&b, &["update"])?.get("update").and_then(Value::as_bool).ok_or_else(|| invalid("update"))?;
    let (st, who) = (s.clone(), caller.clone());
    let v = s
        .db
        .write(move |tx| -> ApiResult<Value> {
            let h = writer(tx, &caller, &slug)?;
            let (t, _) = find(tx, &st, &caller, &h, &id)?;
            let paid = money(&t.amount).filter(|a| *a < 0).map(|a| -a);
            let (Some(bill), Some(paid)) = (&t.bill, paid) else { return Err(ApiError::Conflict) };
            if update {
                let rt = st.app.record("bill").expect("bill");
                let bill = records::visible_in(tx, &caller, &h, rt, bill)?;
                let edit = json!({"amount": fmt_money(paid)}).as_object().cloned().unwrap_or_default();
                records::edit(tx, &st, &caller, &h, rt, &bill, edit, bill.version)?;
            } else {
                tx.execute("UPDATE bank_transactions SET price_kept = 1 WHERE id = ?1", [&t.id])?;
            }
            show_one(tx, &st, &caller, &h, &t.id)
        })
        .await?;
    links::answer(&s, &who, v).await
}

/// The name a person gave the key behind `agent:<id>`.
const LABEL: &str = "(SELECT label FROM auth_tokens WHERE 'agent:' || id = x.made_by)";

/// What the caller's own agents sorted, newest first, while any of it stands.
async fn batches_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(slug): Path<String>) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let st = s.clone();
    let v = s
        .db
        .read(move |tx| -> ApiResult<Value> {
            let h = household_tx(tx, &caller, &slug)?;
            let seen = ids(&places(tx, &st, &caller, &h, &Owner::All)?);
            let list: Vec<Value> = tx
                .prepare(&format!(
                    "SELECT x.id, x.made_by, {LABEL}, x.created_utc, x.last_utc, count(*) FROM category_batches x
                     JOIN bank_transactions t ON t.batch_id = x.id AND t.source = 'agent' AND t.account_id IN (SELECT value FROM json_each(?3))
                     WHERE x.household_id = ?1 AND x.user_id = ?2 GROUP BY x.id ORDER BY x.last_utc DESC, x.id LIMIT 50"
                ))?
                .query_map(params![h.id, caller.user_id, seen], |r| {
                    let t = |i: usize| r.get::<_, Option<String>>(i);
                    Ok(json!({"id": t(0)?, "made_by": t(1)?, "label": t(2)?, "created_utc": t(3)?, "last_utc": t(4)?, "count": r.get::<_, i64>(5)?}))
                })?
                .collect::<Result<_, _>>()?;
            Ok(json!({"batches": list}))
        })
        .await?;
    Ok(Json(v).into_response())
}

/// Take back what one run set, where nobody has changed it since. Only the agent's own person.
async fn undo_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path((slug, id)): Path<(String, String)>) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let n = s
        .db
        .write(move |tx| -> ApiResult<usize> {
            let h = writer(tx, &caller, &slug)?;
            if tx.execute("DELETE FROM category_batches WHERE id = ?1 AND household_id = ?2 AND user_id = ?3", [&id.to_ascii_lowercase(), &h.id, &caller.user_id])? == 0 {
                return Err(ApiError::NotFound);
            }
            let n = tx.execute(
                "UPDATE bank_transactions SET category = NULL, source = NULL, set_by = NULL, set_utc = NULL, batch_id = NULL WHERE batch_id = ?1 AND source = 'agent'",
                [&id.to_ascii_lowercase()],
            )?;
            txs::settle(tx, &h.id)?;
            Ok(n)
        })
        .await?;
    Ok(Json(json!({"changed": n})).into_response())
}

fn rules_json(tx: &Transaction<'_>, h: &Household, user: &str, id: Option<&str>) -> rusqlite::Result<Vec<Value>> {
    tx.prepare(&format!(
        "SELECT x.id, x.merchant, x.category, x.made_by, {LABEL}, x.created_utc, (SELECT count(*) FROM bank_transactions t WHERE t.rule_id = x.id AND t.source = 'rule')
           FROM merchant_rules x WHERE x.household_id = ?1 AND x.owner_user_id = ?2 AND (?3 IS NULL OR x.id = ?3) ORDER BY x.merchant"
    ))?
    .query_map(params![h.id, user, id], |r| {
        let t = |i: usize| r.get::<_, Option<String>>(i);
        Ok(json!({"id": t(0)?, "merchant": t(1)?, "category": t(2)?, "made_by": t(3)?, "label": t(4)?, "created_utc": t(5)?, "count": r.get::<_, i64>(6)?}))
    })?
    .collect()
}

/// The caller's own rules. A merchant can say something about a person, so nobody else's are shown.
async fn rules_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(slug): Path<String>) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let v = s
        .db
        .read(move |tx| -> ApiResult<Value> {
            let h = household_tx(tx, &caller, &slug)?;
            // A key kept from private records isn't shown what was learned from them.
            let list = if caller.vis_private { rules_json(tx, &h, &caller.user_id, None)? } else { vec![] };
            Ok(json!({"rules": list}))
        })
        .await?;
    Ok(Json(v).into_response())
}

/// `{merchant, category}`: from now on, and for everything already here that no person chose. The
/// same merchant again replaces its category; an agent can't replace a person's rule.
async fn add_rule_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(slug): Path<String>, b: Bytes) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let m = body(&b, &["merchant", "category"])?;
    let text = |k: &str| m.get(k).and_then(Value::as_str).map(str::to_string).ok_or_else(|| invalid(k));
    let merchant = txs::rule_merchant(&text("merchant")?).ok_or_else(|| invalid("merchant"))?;
    let category = text("category")?;
    let st = s.clone();
    let v = s
        .db
        .write(move |tx| -> ApiResult<Value> {
            let h = writer(tx, &caller, &slug)?;
            check_category(tx, &h, &category, "category")?;
            let by = caller.provenance();
            let have: Option<(String, String)> = tx
                .query_row("SELECT id, made_by FROM merchant_rules WHERE household_id = ?1 AND owner_user_id = ?2 AND merchant = ?3", [&h.id, &caller.user_id, &merchant], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            may_change(&caller, have.as_ref().map(|h| h.1.as_str()))?;
            let id = have.map_or_else(homebrew_server::util::new_id, |h| h.0);
            tx.execute(
                "INSERT INTO merchant_rules (id, household_id, owner_user_id, merchant, category, made_by, created_utc) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(id) DO UPDATE SET category = excluded.category, made_by = excluded.made_by",
                params![id, h.id, caller.user_id, merchant, category, by, st.now()],
            )?;
            txs::settle(tx, &h.id)?;
            rules_json(tx, &h, &caller.user_id, Some(&id))?.pop().ok_or(ApiError::NotFound)
        })
        .await?;
    Ok((StatusCode::CREATED, Json(v)).into_response())
}

/// Agents change only what an agent made.
fn may_change(caller: &Caller, made_by: Option<&str>) -> ApiResult<()> {
    if caller.is_agent() && made_by.is_some_and(|b| !b.starts_with("agent:")) { Err(ApiError::Forbidden) } else { Ok(()) }
}

async fn delete_rule_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path((slug, id)): Path<(String, String)>) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    s.db
        .write(move |tx| -> ApiResult<()> {
            let h = writer(tx, &caller, &slug)?;
            let by: Option<String> = tx
                .query_row("SELECT made_by FROM merchant_rules WHERE id = ?1 AND household_id = ?2 AND owner_user_id = ?3", [&id.to_ascii_lowercase(), &h.id, &caller.user_id], |r| r.get(0))
                .optional()?;
            let by = by.filter(|_| caller.vis_private).ok_or(ApiError::NotFound)?;
            may_change(&caller, Some(&by))?;
            tx.execute("DELETE FROM merchant_rules WHERE id = ?1", [&id.to_ascii_lowercase()])?;
            txs::settle(tx, &h.id)?;
            Ok(())
        })
        .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `?months=` (1 to 24, else 6), this month last: what each category came to, refunds taken off.
async fn spending_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(slug): Path<String>, Query(q): Q) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let owner = owner_of(&q, &caller)?;
    let months = parse_limit(q.get("months").map(String::as_str), 1, 24, 6).ok_or_else(|| invalid("months"))?;
    let st = s.clone();
    let v = s
        .db
        .read(move |tx| -> ApiResult<Value> {
            let h = household_tx(tx, &caller, &slug)?;
            let places = places(tx, &st, &caller, &h, &owner)?;
            let this = format!("{}-01", &st.today()[..7]);
            #[derive(Default)]
            struct Month {
                spent: BTreeMap<String, i128>,
                income: i128,
                unsorted: i64,
            }
            let mut by: BTreeMap<String, Month> = (0..months).filter_map(|n| add_months(&this, -n)).map(|d| (d[..7].to_string(), Month::default())).collect();
            let from = by.keys().next().map(|m| format!("{m}-01")).unwrap_or(this);
            let rows: Vec<One> = tx
                .prepare(&format!("SELECT {COLUMNS} FROM bank_transactions t WHERE t.account_id IN (SELECT value FROM json_each(?1)) AND t.date >= ?2"))?
                .query_map(params![ids(&places), from], one)?
                .collect::<Result<_, _>>()?;
            for t in rows {
                let Some(m) = by.get_mut(&t.date[..7]) else { continue };
                let amount = money(&t.amount).unwrap_or(0);
                let parts: Vec<(String, i128)> = match (&t.splits, &t.category) {
                    (Some(Value::Array(l)), _) => l
                        .iter()
                        .filter_map(|p| Some((p["category"].as_str()?.to_string(), money(p["amount"].as_str()?)? * amount.signum())))
                        .collect(),
                    (_, Some(c)) => vec![(c.clone(), amount)],
                    _ => {
                        m.unsorted += 1;
                        // Money in that nobody has named may be a refund or a gift: not counted.
                        if amount < 0 { vec![(NONE.into(), amount)] } else { vec![] }
                    }
                };
                for (c, a) in parts {
                    match c.as_str() {
                        TRANSFER | HIDDEN => {}
                        INCOME => m.income += a,
                        _ => *m.spent.entry(c).or_default() -= a,
                    }
                }
            }
            let list: Vec<Value> = by
                .iter()
                .map(|(k, m)| {
                    json!({
                        "month": k,
                        "spent": fmt_money(m.spent.values().sum()),
                        "income": fmt_money(m.income),
                        "unsorted": m.unsorted,
                        "categories": m.spent.iter().map(|(c, a)| (c.clone(), json!(fmt_money(*a)))).collect::<Map<_, _>>(),
                    })
                })
                .collect();
            Ok(json!({"months": list}))
        })
        .await?;
    Ok(Json(v).into_response())
}
