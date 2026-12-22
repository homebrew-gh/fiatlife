//! Payments linked to CypherLog's businesses and projects (SCHEMA §2.19). The links are kept here;
//! the names are CypherLog's, asked for with the viewer's own key each time, so nobody is shown one
//! they couldn't see there.

use std::collections::{BTreeSet, HashMap};

use axum::body::Bytes;
use axum::extract::{Path, Query, State as AxState};
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use rusqlite::{params, OptionalExtension, Transaction};
use serde_json::{json, Map, Value};

use homebrew_server::accounts::{household_tx, Household};
use homebrew_server::auth::Caller;
use homebrew_server::interop::{ask_peer, PeerError};
use homebrew_server::mcp::enc;
use homebrew_server::records::parse_ref;
use homebrew_server::routes::{Access, Ctx, RouteTable, Scope};
use homebrew_server::{ApiError, ApiResult, State};

use crate::routes::{body, invalid};
use crate::rules::{fmt_money, money};
use crate::spending::{find, ids, places, show_one, writer};
use crate::transactions::{self as txs, Place, INCOME, TRANSFER};
use crate::types::Owner;

type Q = Query<HashMap<String, String>>;

const HOME: &str = "cypherlog";
/// What a payment can have one of, and CypherLog's type for it.
const ROLES: &[(&str, &str)] = &[("business", "company"), ("project", "project")];
/// The most refs asked about, and payments answered, at once.
const REFS: usize = 100;
const PAYMENTS: usize = 500;

pub fn register(t: &mut RouteTable) {
    t.add(Method::PUT, "/households/{slug}/transactions/{id}/links/{role}", Access::Session, link_route);
    t.add(Method::GET, "/households/{slug}/link-rules", Access::Session, rules_route);
    t.add(Method::POST, "/households/{slug}/link-rules", Access::Session, add_rule_route);
    t.add(Method::DELETE, "/households/{slug}/link-rules/{id}", Access::Session, delete_rule_route);
    t.add(Method::GET, "/linked-targets", Access::Session, targets_route);
    t.add(Method::GET, "/linked-payments", Access::Token(Scope::Peer), payments_route);
}

/// Whether `r` names a CypherLog record of type `t`.
fn names_a(r: &str, t: &str) -> bool {
    parse_ref(r).is_some_and(|(app, rt, id)| app == HOME && rt == t && id.len() == 36 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'))
}

/// A CypherLog record as this person's key shows it.
#[derive(Clone)]
struct Target {
    r: String,
    name: String,
    detail: Option<String>,
    shared: bool,
    url: Option<String>,
}

impl Target {
    fn read(v: &Value) -> Option<Target> {
        let text = |k: &str| v[k].as_str().map(str::to_string);
        // Only a web address goes to a browser as one.
        let url = text("url").filter(|u| url::Url::parse(u).is_ok_and(|u| matches!(u.scheme(), "http" | "https")));
        Some(Target { r: text("ref")?, name: text("name")?, detail: text("detail"), shared: v["visibility"] == "household", url })
    }
    fn json(&self) -> Value {
        json!({"ref": self.r, "name": self.name, "detail": self.detail, "visibility": if self.shared { "household" } else { "private" }, "url": self.url})
    }
}

async fn ask(s: &State, user: &str, query: &str) -> Result<Vec<Target>, PeerError> {
    let v = ask_peer(s, user, HOME, &format!("/api/v1/link-targets?{query}")).await?;
    Ok(v["targets"].as_array().ok_or(PeerError::Unavailable)?.iter().filter_map(Target::read).collect())
}

/// The records behind some refs that this person can see in CypherLog now.
async fn look_up(s: &State, user: &str, refs: &BTreeSet<String>) -> Result<HashMap<String, Target>, PeerError> {
    let mut out = HashMap::new();
    for part in refs.iter().collect::<Vec<_>>().chunks(REFS) {
        let list = part.iter().map(|r| enc(r)).collect::<Vec<_>>().join(",");
        out.extend(ask(s, user, &format!("refs={list}")).await?.into_iter().filter(|t| refs.contains(&t.r)).map(|t| (t.r.clone(), t)));
    }
    Ok(out)
}

/// The one record `r` names, for a person about to link it.
async fn target(s: &State, user: &str, r: &str) -> ApiResult<Target> {
    match look_up(s, user, &BTreeSet::from([r.to_string()])).await {
        Ok(mut m) => m.remove(r).ok_or_else(|| invalid("ref")),
        Err(_) => Err(ApiError::Conflict),
    }
}

/// Give each transaction its `links`. A link whose record the viewer can't see in CypherLog, now or
/// because it isn't answering, is left out; only who set it is told it is there, without a name.
/// Agents aren't told of links at all.
pub async fn attach(s: &State, caller: &Caller, list: &mut [Value]) -> ApiResult<()> {
    if caller.is_agent() {
        return Ok(());
    }
    let all = json!(list.iter().map(|t| &t["id"]).collect::<Vec<_>>()).to_string();
    let rows: Vec<[String; 5]> = s
        .db
        .read(move |tx| -> ApiResult<_> {
            Ok(tx
                .prepare("SELECT transaction_id, role, ref, source, set_by FROM transaction_links WHERE ref <> '' AND transaction_id IN (SELECT value FROM json_each(?1))")?
                .query_map([all], |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?]))?
                .collect::<Result<_, _>>()?)
        })
        .await?;
    let refs: BTreeSet<String> = rows.iter().map(|r| r[2].clone()).collect();
    let known = if refs.is_empty() { HashMap::new() } else { look_up(s, &caller.user_id, &refs).await.unwrap_or_default() };
    let mut by: HashMap<String, Map<String, Value>> = HashMap::new();
    for [id, role, r, source, set_by] in rows {
        let t = known.get(&r);
        if t.is_some() || set_by == caller.user_id {
            by.entry(id).or_default().insert(role, json!({"ref": r, "name": t.map(|t| &t.name), "url": t.and_then(|t| t.url.as_ref()), "source": source}));
        }
    }
    for t in list {
        t["links"] = Value::Object(t["id"].as_str().and_then(|i| by.remove(i)).unwrap_or_default());
    }
    Ok(())
}

/// One transaction with its links, as every route that changes one answers.
pub async fn answer(s: &State, caller: &Caller, v: Value) -> ApiResult<Response> {
    let mut one = [v];
    attach(s, caller, &mut one).await?;
    let [v] = one;
    Ok(Json(v).into_response())
}

/// Whether money of this category is a payment to someone. What the budget leaves out still is.
const PAID: &str = "coalesce(t.category, '') NOT IN ('TRANSFER', 'INCOME')";

fn set(tx: &Transaction<'_>, st: &State, id: &str, role: &str, r: &str, user: &str) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO transaction_links (transaction_id, role, ref, source, set_by, set_utc, rule_id) VALUES (?1, ?2, ?3, 'person', ?4, ?5, NULL)
         ON CONFLICT(transaction_id, role) DO UPDATE SET ref = excluded.ref, source = 'person', set_by = excluded.set_by, set_utc = excluded.set_utc, rule_id = NULL",
        params![id, role, r, user, st.now()],
    )?;
    Ok(())
}

/// Find a transaction that `t` may be linked to: a payment, and on a shared account only a shared
/// record, or its name would be a private one on a payment others see.
fn linkable(tx: &Transaction<'_>, st: &State, caller: &Caller, h: &Household, id: &str, t: &Target) -> ApiResult<String> {
    let (one, place) = find(tx, st, caller, h, id)?;
    if one.category.as_deref().is_some_and(|c| c == TRANSFER || c == INCOME) || (place.visibility == "household" && !t.shared) {
        return Err(invalid("ref"));
    }
    Ok(one.id)
}

/// `{ref}`: this payment belongs to that business or project. `null`: to none, and no rule links it.
async fn link_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path((slug, id, role)): Path<(String, String, String)>, b: Bytes) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let (role, kind) = *ROLES.iter().find(|(r, _)| *r == role).ok_or(ApiError::NotFound)?;
    let m = body(&b, &["ref"])?;
    let (st, c, sl, i) = (s.clone(), caller.clone(), slug.clone(), id.clone());
    // Asked of CypherLog only by someone who may link this payment.
    s.db.read(move |tx| -> ApiResult<()> { find(tx, &st, &c, &writer(tx, &c, &sl)?, &i).map(|_| ()) }).await?;
    let to = match m.get("ref") {
        Some(Value::Null) => None,
        Some(Value::String(r)) if names_a(r, kind) => Some(target(&s, &caller.user_id, r).await?),
        _ => return Err(invalid("ref")),
    };
    let (st, c) = (s.clone(), caller.clone());
    let v = s
        .db
        .write(move |tx| -> ApiResult<Value> {
            let h = writer(tx, &c, &slug)?;
            let id = match &to {
                Some(t) => {
                    let id = linkable(tx, &st, &c, &h, &id, t)?;
                    set(tx, &st, &id, role, &t.r, &c.user_id)?;
                    id
                }
                None => {
                    let id = find(tx, &st, &c, &h, &id)?.0.id;
                    if role == "business" {
                        set(tx, &st, &id, role, "", &c.user_id)?;
                    } else {
                        tx.execute("DELETE FROM transaction_links WHERE transaction_id = ?1 AND role = ?2", [&id, role])?;
                    }
                    id
                }
            };
            show_one(tx, &st, &c, &h, &id)
        })
        .await?;
    answer(&s, &caller, v).await
}

// ---- Rules ----

struct Rule {
    id: String,
    owner: String,
    r: String,
    shared: bool,
}

/// Work out again every business a rule gives. A person's choice stands, "none" included. A rule for
/// a private business reaches private accounts only.
pub fn settle(tx: &Transaction<'_>, household: &str, places: &HashMap<String, Place>) -> rusqlite::Result<()> {
    let mut rules: HashMap<String, Vec<Rule>> = HashMap::new();
    let rows: Vec<(String, Rule)> = tx
        .prepare(
            "SELECT r.merchant, r.id, r.owner_user_id, r.ref, r.shared FROM link_rules r
               JOIN household_members m ON m.household_id = r.household_id AND m.user_id = r.owner_user_id
              WHERE r.household_id = ?1 ORDER BY r.created_utc, r.id",
        )?
        .query_map([household], |r| Ok((r.get(0)?, Rule { id: r.get(1)?, owner: r.get(2)?, r: r.get(3)?, shared: r.get(4)? })))?
        .collect::<Result<_, _>>()?;
    for (merchant, rule) in rows {
        rules.entry(merchant).or_default().push(rule);
    }
    type Row = (String, String, String, bool, Option<String>, Option<String>, Option<String>);
    let list: Vec<Row> = tx
        .prepare(&format!(
            "SELECT t.id, t.account_id, t.merchant, {PAID}, l.source, l.ref, l.rule_id FROM bank_transactions t
               LEFT JOIN transaction_links l ON l.transaction_id = t.id AND l.role = 'business' WHERE t.household_id = ?1"
        ))?
        .query_map([household], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))?
        .collect::<Result<_, _>>()?;
    for (id, account, merchant, paid, source, have, by) in list {
        let Some(place) = places.get(&account).filter(|_| source.as_deref() != Some("person")) else { continue };
        let rule = if paid { txs::best(&rules, place, &merchant, |r| &r.owner, |r| r.shared || !place.shared) } else { None };
        match rule {
            Some(r) if have.as_ref() == Some(&r.r) && by.as_ref() == Some(&r.id) => {}
            Some(r) => {
                tx.execute(
                    "INSERT INTO transaction_links (transaction_id, role, ref, source, set_by, set_utc, rule_id) VALUES (?1, 'business', ?2, 'rule', ?3, NULL, ?4)
                     ON CONFLICT(transaction_id, role) DO UPDATE SET ref = excluded.ref, set_by = excluded.set_by, rule_id = excluded.rule_id",
                    params![id, r.r, r.owner, r.id],
                )?;
            }
            None if have.is_some() => {
                tx.execute("DELETE FROM transaction_links WHERE transaction_id = ?1 AND role = 'business'", [&id])?;
            }
            None => {}
        }
    }
    Ok(())
}

fn rules_json(tx: &Transaction<'_>, h: &Household, user: &str, id: Option<&str>) -> rusqlite::Result<Vec<Value>> {
    tx.prepare(
        "SELECT x.id, x.merchant, x.ref, x.created_utc, (SELECT count(*) FROM transaction_links l WHERE l.rule_id = x.id)
           FROM link_rules x WHERE x.household_id = ?1 AND x.owner_user_id = ?2 AND (?3 IS NULL OR x.id = ?3) ORDER BY x.merchant",
    )?
    .query_map(params![h.id, user, id], |r| {
        Ok(json!({"id": r.get::<_, String>(0)?, "merchant": r.get::<_, String>(1)?, "ref": r.get::<_, String>(2)?, "created_utc": r.get::<_, String>(3)?, "count": r.get::<_, i64>(4)?}))
    })?
    .collect()
}

/// The caller's own rules, with the names CypherLog gives them now (`null` when it doesn't).
async fn rules_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(slug): Path<String>) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let c = caller.clone();
    let mut list = s.db.read(move |tx| -> ApiResult<_> { Ok(rules_json(tx, &household_tx(tx, &c, &slug)?, &c.user_id, None)?) }).await?;
    let refs: BTreeSet<String> = list.iter().filter_map(|r| r["ref"].as_str().map(str::to_string)).collect();
    let known = if refs.is_empty() { HashMap::new() } else { look_up(&s, &caller.user_id, &refs).await.unwrap_or_default() };
    for r in &mut list {
        r["name"] = json!(r["ref"].as_str().and_then(|x| known.get(x)).map(|t| &t.name));
    }
    Ok(Json(json!({"rules": list})).into_response())
}

/// `{merchant, ref, transaction_id?}`: payments to this merchant, past and future, belong to that
/// business. The same merchant again replaces it. The transaction it was set from follows it too,
/// whatever was chosen for that one before.
async fn add_rule_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(slug): Path<String>, b: Bytes) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let m = body(&b, &["merchant", "ref", "transaction_id"])?;
    let (c, sl) = (caller.clone(), slug.clone());
    s.db.read(move |tx| writer(tx, &c, &sl).map(|_| ())).await?;
    let merchant = m.get("merchant").and_then(Value::as_str).and_then(txs::rule_merchant).ok_or_else(|| invalid("merchant"))?;
    let r = m.get("ref").and_then(Value::as_str).filter(|r| names_a(r, "company")).ok_or_else(|| invalid("ref"))?;
    let from = match m.get("transaction_id") {
        None | Some(Value::Null) => None,
        Some(Value::String(i)) => Some(i.clone()),
        _ => return Err(invalid("transaction_id")),
    };
    let to = target(&s, &caller.user_id, r).await?;
    let st = s.clone();
    let v = s
        .db
        .write(move |tx| -> ApiResult<Value> {
            let h = writer(tx, &caller, &slug)?;
            let from = from.map(|i| linkable(tx, &st, &caller, &h, &i, &to)).transpose()?;
            let have: Option<String> = tx.query_row("SELECT id FROM link_rules WHERE household_id = ?1 AND owner_user_id = ?2 AND merchant = ?3", [&h.id, &caller.user_id, &merchant], |r| r.get(0)).optional()?;
            let id = have.unwrap_or_else(homebrew_server::util::new_id);
            tx.execute(
                "INSERT INTO link_rules (id, household_id, owner_user_id, merchant, ref, shared, created_utc) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(id) DO UPDATE SET ref = excluded.ref, shared = excluded.shared",
                params![id, h.id, caller.user_id, merchant, to.r, to.shared, st.now()],
            )?;
            if let Some(t) = &from {
                tx.execute("DELETE FROM transaction_links WHERE transaction_id = ?1 AND role = 'business'", [t])?;
            }
            txs::settle(tx, &h.id)?;
            if let Some(t) = &from {
                // Someone else's rule, or a longer one, may hold it: what was picked here still counts.
                let got: Option<String> = tx.query_row("SELECT ref FROM transaction_links WHERE transaction_id = ?1 AND role = 'business'", [t], |r| r.get(0)).optional()?;
                if got.as_ref() != Some(&to.r) {
                    set(tx, &st, t, "business", &to.r, &caller.user_id)?;
                }
            }
            let mut v = rules_json(tx, &h, &caller.user_id, Some(&id))?.pop().ok_or(ApiError::NotFound)?;
            v["name"] = json!(to.name);
            Ok(v)
        })
        .await?;
    Ok((StatusCode::CREATED, Json(v)).into_response())
}

async fn delete_rule_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path((slug, id)): Path<(String, String)>) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    s.db
        .write(move |tx| -> ApiResult<()> {
            let h = writer(tx, &caller, &slug)?;
            if tx.execute("DELETE FROM link_rules WHERE id = ?1 AND household_id = ?2 AND owner_user_id = ?3", [&id.to_ascii_lowercase(), &h.id, &caller.user_id])? == 0 {
                return Err(ApiError::NotFound);
            }
            Ok(txs::settle(tx, &h.id)?)
        })
        .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

// ---- Between the apps ----

/// `?type=company|project&q=`: what the caller can pick from in CypherLog. `status` says why there
/// is nothing: `not_connected`, `refused` or `unavailable`.
async fn targets_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Query(q): Q) -> ApiResult<Response> {
    let caller = ctx.caller()?;
    let t = q.get("type").filter(|t| ROLES.iter().any(|(_, k)| k == t)).ok_or_else(|| invalid("type"))?;
    let text = q.get("q").map(|x| x.chars().take(100).collect::<String>()).unwrap_or_default();
    Ok(Json(match ask(&s, &caller.user_id, &format!("type={t}&q={}", enc(&text))).await {
        Ok(l) => json!({"status": "ok", "targets": l.iter().map(Target::json).collect::<Vec<_>>()}),
        Err(e) => json!({"status": e.as_str(), "targets": []}),
    })
    .into_response())
}

/// `?ref=`, for CypherLog's key: the payments linked to one business or project that the key's
/// person can see, newest first, what they come to, and the day this person's records begin.
async fn payments_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Query(q): Q) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let r = q.get("ref").filter(|r| ROLES.iter().any(|(_, t)| names_a(r, t))).cloned().ok_or(ApiError::BadRequest(homebrew_server::error::bad::REF))?;
    let st = s.clone();
    let v = s
        .db
        .read(move |tx| -> ApiResult<Value> {
            let homes: Vec<String> = tx
                .prepare("SELECT h.slug FROM households h JOIN household_members m ON m.household_id = h.id WHERE m.user_id = ?1")?
                .query_map([&caller.user_id], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            let mut seen = HashMap::new();
            for slug in homes {
                // A household the key wasn't given for reads as none.
                if let Ok(h) = household_tx(tx, &caller, &slug) {
                    seen.extend(places(tx, &st, &caller, &h, &Owner::All)?);
                }
            }
            let seen = ids(&seen);
            let first: Option<String> = tx.query_row("SELECT min(date) FROM bank_transactions WHERE account_id IN (SELECT value FROM json_each(?1))", [&seen], |r| r.get(0))?;
            let rows: Vec<(String, String, String, String, bool)> = tx
                .prepare(&format!(
                    "SELECT t.id, t.date, coalesce(nullif(trim(t.payee), ''), t.description), t.amount, t.pending FROM bank_transactions t
                       JOIN transaction_links l ON l.transaction_id = t.id AND l.ref = ?2
                      WHERE t.account_id IN (SELECT value FROM json_each(?1)) AND {PAID} ORDER BY t.date DESC, t.id DESC"
                ))?
                .query_map(params![seen, r], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
                .collect::<Result<_, _>>()?;
            // Money out is what was paid; a refund takes off.
            let paid = |a: &str| -money(a).unwrap_or(0);
            let total: i128 = rows.iter().map(|x| paid(&x.3)).sum();
            let list: Vec<Value> = rows
                .iter()
                .take(PAYMENTS)
                .map(|(id, date, payee, amount, pending)| json!({"id": id, "date": date, "payee": payee, "amount": fmt_money(paid(amount)), "pending": pending, "url": format!("{}/app/spending?txn={id}", st.cfg.public_url)}))
                .collect();
            Ok(json!({"payments": list, "total": fmt_money(total), "count": rows.len(), "first_date": first}))
        })
        .await?;
    Ok(Json(v).into_response())
}
