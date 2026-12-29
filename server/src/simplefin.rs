//! SimpleFIN: one person's read-only view of their bank balances and transactions (SCHEMA §2.16, §6.2). The access
//! URL is a password. It is sealed, opened only for a fetch, and never in an answer, a log or a job.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{Path, State as AxState};
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine as _;
use rusqlite::{params, OptionalExtension, Transaction};
use serde_json::{json, Map, Value};
use url::Url;

use homebrew_server::accounts::household_tx;
use homebrew_server::clock::{fmt_utc, parse_utc};
use homebrew_server::jobs::{commit, enqueue, handler, JobCtx, JobError, JobHandler};
use homebrew_server::records;
use homebrew_server::routes::{Access, Ctx, RouteTable};
use homebrew_server::secrets::{open_user_credential, store_user_credential};
use homebrew_server::server::SchedulerProducer;
use homebrew_server::{ApiError, ApiResult, State};

use crate::net::{Ask, Net};
use crate::rules::{fmt_money, money, to_cents};
use crate::transactions::{self, Asked};

pub const KIND: &str = "simplefin_access_url";
pub const FAILED: &str = "simplefin_failed";
/// Fixed text: nothing about the bank or its error (SCHEMA §7, F12).
pub const FAILED_MESSAGE: &str = "FiatLife couldn't refresh your bank balances. Open FiatLife to reconnect.";
/// Every way connecting can fail reads the same; the log has the reason.
const NOT_CONNECTED: ApiError = ApiError::BadRequest("couldn't connect to SimpleFIN");

/// SimpleFIN Bridge's own limit, shared with the old apps.
const FETCHES_A_DAY: i64 = 24;
const HOUR: time::Duration = time::Duration::hours(1);
const EVERY: time::Duration = time::Duration::hours(6);
const TIMEOUT: Duration = Duration::from_secs(90);

// ---- Addresses ----

/// A pasted setup token is a base64 https address.
fn claim_url(token: &str) -> Option<Url> {
    let t: String = token.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = [STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD].iter().find_map(|e| e.decode(&t).ok())?;
    Url::parse(String::from_utf8(bytes).ok()?.trim()).ok().filter(|u| u.scheme() == "https")
}

fn decode(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), vec![], 0);
    while i < b.len() {
        let hex = |at: usize| b.get(at).and_then(|c| (*c as char).to_digit(16));
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Where to ask for balances, and for transactions since `since` (seconds) when there is one, with
/// the name and password to ask with, taken out of the address.
fn accounts_url(access: &str, since: Option<i64>) -> Option<(Url, (String, String))> {
    let mut u = Url::parse(access.trim()).ok().filter(|u| u.scheme() == "https" && !u.username().is_empty())?;
    let auth = (decode(u.username()), decode(u.password().unwrap_or("")));
    u.set_username("").ok()?;
    u.set_password(None).ok()?;
    let path = format!("{}/accounts", u.path().trim_end_matches('/'));
    u.set_path(&path);
    u.set_query(Some(&since.map_or("version=2&balances-only=1".into(), |s| format!("version=2&pending=1&start-date={s}"))));
    u.set_fragment(None);
    Some((u, auth))
}

// ---- Reading an answer ----

#[derive(Debug, Clone, PartialEq)]
pub struct Account {
    /// `conn_id:account_id`: account ids are unique only within a connection.
    pub key: String,
    pub name: String,
    pub institution: String,
    pub balance: Option<String>,
    pub available: Option<String>,
    pub date: Option<String>,
    /// `None` when the answer said nothing of transactions.
    pub transactions: Option<Vec<Entry>>,
}

/// One transaction as the bank reports it: negative is money out of the account.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: String,
    pub amount: String,
    pub description: String,
    pub payee: String,
    pub memo: String,
    /// Seconds, when the bank says.
    pub posted: Option<i64>,
    pub made: Option<i64>,
    pub pending: bool,
}

fn seconds(v: &Value) -> Option<i64> {
    match v {
        Value::String(s) => s.trim().parse::<i64>().ok(),
        n => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
    }
    .filter(|s| *s > 0)
}

fn entry(v: &Value) -> Option<Entry> {
    let id = v["id"].as_str().map(str::trim).filter(|i| !i.is_empty() && i.len() <= 300)?.to_string();
    let text = |k: &str| clean(v[k].as_str().unwrap_or(""));
    let posted = seconds(&v["posted"]);
    let amount = amount(&v["amount"]).filter(|a| money(a) != Some(0))?;
    Some(Entry { id, amount, description: text("description"), payee: text("payee"), memo: text("memo"), posted, made: seconds(&v["transacted_at"]), pending: v["pending"] == true || posted.is_none() })
}

/// Text from outside: no control characters, and not endless.
fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(300).collect::<String>().trim().to_string()
}

fn amount(v: &Value) -> Option<String> {
    let t = match v {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    money(&t).map(fmt_money)
}

/// The accounts in an answer. `None`: not an answer, or errors and no account at all.
fn read(body: &[u8]) -> Option<Vec<Account>> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let list = v.get("accounts")?.as_array()?;
    let some = |v: Option<&Value>| v.and_then(Value::as_str).filter(|s| !s.trim().is_empty()).map(str::to_string);
    let connections: HashMap<&str, &Value> = v["connections"].as_array().into_iter().flatten().filter_map(|c| Some((c["conn_id"].as_str()?, c))).collect();
    let mut out: Vec<Account> = vec![];
    for a in list.iter().take(500) {
        let Some(id) = some(a.get("id")) else { continue };
        let conn = some(a.get("conn_id"));
        let c = conn.as_deref().and_then(|c| connections.get(c));
        let institution = some(a.get("conn_name"))
            .or_else(|| some(c?.get("name")))
            .or_else(|| some(c?.get("org_name")))
            .or_else(|| some(a["org"].get("name")))
            .or_else(|| some(a["org"].get("domain")));
        let key = conn.map_or(id.clone(), |c| format!("{c}:{id}"));
        if key.len() > 300 || out.iter().any(|o| o.key == key) {
            continue;
        }
        out.push(Account {
            key,
            name: clean(a["name"].as_str().unwrap_or("")),
            institution: clean(&institution.unwrap_or_default()),
            balance: amount(&a["balance"]),
            available: amount(&a["available-balance"]),
            date: seconds(&a["balance-date"]).and_then(|s| time::OffsetDateTime::from_unix_timestamp(s).ok()).map(fmt_utc),
            transactions: a["transactions"].as_array().map(|l| l.iter().filter_map(entry).collect()),
        });
    }
    let errors = ["errlist", "errors"].iter().filter_map(|k| v[*k].as_array()).map(Vec::len).max().unwrap_or(0);
    if errors > 0 {
        // Its text can name a bank, so only the count is logged.
        tracing::warn!("SimpleFIN reported {errors} problems and {} accounts", out.len());
    }
    (errors == 0 || !out.is_empty()).then_some(out)
}

// ---- Applying balances ----

/// What a sync changes on a linked record, if anything (`accountsNeedingBalanceUpdate` and
/// `debtAccountsNeedingBalanceUpdate` in today's web app).
fn change(rtype: &str, have: &Map<String, Value>, a: &Account) -> Option<Map<String, Value>> {
    let text = |k: &str| have.get(k).and_then(Value::as_str);
    let same = |k: &str, v: &Option<String>| text(k).and_then(money) == v.as_deref().and_then(money);
    let older = |k: &str| matches!((&a.date, text(k)), (Some(new), Some(old)) if parse_utc(new) < parse_utc(old));
    let balance = a.balance.as_ref()?;
    let new = if rtype == "bank_account" {
        let as_of = text("balance_as_of_utc").and_then(parse_utc) == a.date.as_deref().and_then(parse_utc);
        if older("balance_as_of_utc") || (same("balance", &a.balance) && same("available_balance", &a.available) && as_of) {
            return None;
        }
        json!({"balance": balance, "available_balance": a.available, "balance_as_of_utc": a.date})
    } else {
        // Banks don't agree on the sign of a debt, so it is the size that counts. A balance typed in
        // by hand stands until the bank reports a different amount than it last did.
        let owed = Some(fmt_money(to_cents(money(balance)?.abs())));
        if older("simplefin_balance_as_of_utc") || same("simplefin_balance", &owed) {
            return None;
        }
        json!({"current_balance": owed, "simplefin_balance": owed, "simplefin_balance_as_of_utc": a.date})
    };
    new.as_object().cloned()
}

fn apply(tx: &Transaction<'_>, ctx: &JobCtx, household: &str, user: &str, accounts: &[Account], asked: &[Asked]) -> ApiResult<()> {
    let st = &ctx.state;
    let now = st.now();
    tx.execute("DELETE FROM simplefin_accounts WHERE household_id = ?1 AND user_id = ?2", [household, user])?;
    for a in accounts {
        tx.execute(
            "INSERT INTO simplefin_accounts (household_id, user_id, account_key, name, institution, balance, available_balance, balance_date_utc, seen_utc)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![household, user, a.key, a.name, a.institution, a.balance, a.available, a.date, now],
        )?;
    }
    let Some(caller) = homebrew_server::jobs::caller(tx, ctx, user)? else { return Ok(()) };
    let slug: String = tx.query_row("SELECT slug FROM households WHERE id = ?1", [household], |r| r.get(0))?;
    let h = household_tx(tx, &caller, &slug)?;
    let by_key: HashMap<&str, &Account> = accounts.iter().map(|a| (a.key.as_str(), a)).collect();
    for t in ["bank_account", "credit_account"] {
        let rt = st.app.record(t).expect("registered");
        let ids: Vec<(String, String)> = tx
            .prepare(&format!("SELECT id, simplefin_account_key FROM {} WHERE household_id = ?1 AND owner_user_id = ?2 AND deleted_utc IS NULL AND simplefin_account_key IS NOT NULL", rt.table))?
            .query_map([household, user], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        for (id, key) in ids {
            let (Some(a), Some(rec)) = (by_key.get(key.as_str()), records::load(tx, rt, &id)?) else { continue };
            let Some(new) = change(t, &rec.fields, a) else { continue };
            // One record that can't be changed doesn't stop the others.
            tx.execute_batch("SAVEPOINT one")?;
            match records::edit(tx, st, &caller, &h, rt, &rec, new, rec.version) {
                Ok(_) => tx.execute_batch("RELEASE one")?,
                Err(e) => {
                    tx.execute_batch("ROLLBACK TO one; RELEASE one")?;
                    tracing::warn!("a synced balance wasn't saved on {t} {id}: {e}");
                }
            }
        }
    }
    transactions::store(tx, st, household, user, &by_key, asked)?;
    // A bill that can't be marked is no reason to lose what the bank sent.
    tx.execute_batch("SAVEPOINT bills")?;
    match crate::spending::mark_and_settle(tx, st, &caller, &h) {
        Ok(()) => tx.execute_batch("RELEASE bills")?,
        Err(e) => {
            tx.execute_batch("ROLLBACK TO bills; RELEASE bills")?;
            tracing::warn!("bills weren't marked paid from their charges: {e}");
        }
    }
    Ok(())
}

// ---- The job ----

/// When this connection may next be asked: an hour after the last time anyone asked, the old app
/// included when the connection came from its export.
fn next_allowed(attempt: Option<&str>, fetched: Option<&str>) -> Option<time::OffsetDateTime> {
    [attempt, fetched].into_iter().flatten().filter_map(parse_utc).max().map(|t| t + HOUR)
}

struct Fetch {
    credential: String,
    secret: Option<String>,
    asked: Vec<Asked>,
}

/// Count this fetch against the limits, before it is made: a crash can't give one back.
/// `None`: not now, or no connection.
fn reserve(tx: &Transaction<'_>, st: &State, household: &str, user: &str) -> ApiResult<Option<Fetch>> {
    type Row = (String, Option<String>, Option<String>, i64, Option<String>);
    let row: Option<Row> = tx
        .query_row(
            "SELECT c.credential_id, c.last_attempt_utc, c.last_fetched_utc, c.fetches_today, c.fetch_day FROM simplefin_connections c
             JOIN household_members m ON m.household_id = c.household_id AND m.user_id = c.user_id
             JOIN users u ON u.id = c.user_id AND u.status = 'active'
             WHERE c.household_id = ?1 AND c.user_id = ?2",
            [household, user],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let Some((credential, attempt, fetched, count, day)) = row else { return Ok(None) };
    let today = st.today();
    let count = if day.as_deref() == Some(&today) { count } else { 0 };
    if count >= FETCHES_A_DAY || next_allowed(attempt.as_deref(), fetched.as_deref()).is_some_and(|t| t > st.clock.now()) {
        return Ok(None);
    }
    let secret = open_user_credential(tx, st, &credential, user, household, KIND)?.map(|s| s.to_string());
    if secret.is_some() {
        tx.execute(
            "UPDATE simplefin_connections SET last_attempt_utc = ?3, fetches_today = ?4, fetch_day = ?5 WHERE household_id = ?1 AND user_id = ?2",
            params![household, user, st.now(), count + 1, today],
        )?;
    }
    Ok(Some(Fetch { credential, secret, asked: transactions::linked(tx, st, household, user)? }))
}

async fn fetch(net: &Arc<dyn Net>, st: &State, access: &str, since: Option<i64>) -> Option<Vec<Account>> {
    let (url, auth) = accounts_url(access, since)?;
    let (code, body) = net.ask(st, Ask { post: false, url, auth: Some(auth), local: false, timeout: TIMEOUT }).await?;
    if code != 200 {
        tracing::warn!("SimpleFIN answered {code}");
        return None;
    }
    let got = read(&body);
    if got.is_none() {
        tracing::warn!("SimpleFIN's answer had no accounts to read");
    }
    got
}

pub fn sync_handler(net: Arc<dyn Net>) -> JobHandler {
    handler(move |ctx: JobCtx| {
        let net = net.clone();
        async move {
            let part = |k: &str| ctx.payload[k].as_str().map(str::to_string).ok_or_else(|| JobError::Permanent(k.into()));
            let (h, u) = (part("household_id")?, part("user_id")?);
            let (st, h2, u2) = (ctx.state.clone(), h.clone(), u.clone());
            let ready = ctx.state.db.write(move |tx| reserve(tx, &st, &h2, &u2)).await.map_err(|e| JobError::Transient(e.to_string()))?;
            let Some(f) = ready else { return Ok(()) };
            let lost = f.secret.is_none();
            let got = match &f.secret {
                Some(s) => fetch(&net, &ctx.state, s, f.asked.iter().map(|a| a.since).min()).await,
                None => None,
            };
            let inner = JobCtx { state: ctx.state.clone(), id: ctx.id.clone(), kind: ctx.kind.clone(), payload: Value::Null, attempts: ctx.attempts, cancel: ctx.cancel.clone() };
            commit(&ctx, move |tx| finish(tx, &inner, &h, &u, &f, lost, got).map_err(|e| JobError::Transient(e.to_string()))).await
        }
    })
}

/// Save what a fetch brought, unless the person disconnected or connected again meanwhile.
fn finish(tx: &Transaction<'_>, ctx: &JobCtx, h: &str, u: &str, f: &Fetch, lost: bool, got: Option<Vec<Account>>) -> ApiResult<()> {
    let credential = f.credential.as_str();
    let now = ctx.state.now();
    let mine = "household_id = ?1 AND user_id = ?2 AND credential_id = ?3";
    let failures: Option<i64> = tx.query_row(&format!("SELECT failures FROM simplefin_connections WHERE {mine}"), [h, u, credential], |r| r.get(0)).optional()?;
    let Some(failures) = failures else { return Ok(()) };
    if let Some(accounts) = got {
        tx.execute(&format!("UPDATE simplefin_connections SET last_result = 'ok', last_fetched_utc = ?4, failures = 0 WHERE {mine}"), params![h, u, credential, now])?;
        return apply(tx, ctx, h, u, &accounts, &f.asked);
    }
    let result = if lost { "needs_reentry" } else { "failed" };
    tx.execute(&format!("UPDATE simplefin_connections SET last_result = ?4, failures = failures + 1 WHERE {mine}"), params![h, u, credential, result])?;
    // A key that won't open can't mend itself; anything else gets three tries. Once, either way.
    if (lost && failures == 0) || (!lost && failures + 1 == 3) {
        homebrew_server::notify::emit(tx, &ctx.state, u, FAILED, &format!("{credential}:{now}"), FAILED_MESSAGE)?;
    }
    Ok(())
}

fn queue(tx: &Transaction<'_>, now: time::OffsetDateTime, household: &str, user: &str) -> rusqlite::Result<bool> {
    let now = fmt_utc(now);
    enqueue(tx, &now, "simplefin_sync", Some(&format!("simplefin_sync:{household}:{user}")), &json!({"household_id": household, "user_id": user}), None)
}

/// Every 6 hours per connection. One that needs its key again waits for the person.
pub fn producer() -> SchedulerProducer {
    Arc::new(|_: &State, tx: &Transaction<'_>, now| {
        let before = fmt_utc(now - EVERY);
        let due: Vec<(String, String)> = tx
            .prepare(
                "SELECT household_id, user_id FROM simplefin_connections WHERE coalesce(last_result, '') <> 'needs_reentry'
                 AND max(coalesce(last_attempt_utc, ''), coalesce(last_fetched_utc, '')) <= ?1",
            )?
            .query_map([before], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        for (h, u) in due {
            queue(tx, now, &h, &u)?;
        }
        Ok(())
    })
}

// ---- Routes ----

pub fn register(t: &mut RouteTable, net: Arc<dyn Net>) {
    t.add(Method::GET, "/households/{slug}/simplefin", Access::Session, show);
    t.add(Method::POST, "/households/{slug}/simplefin/connect", Access::Session, move |s: AxState<State>, c: Extension<Ctx>, p: Path<String>, b: Bytes| connect(net.clone(), s, c, p, b));
    t.add(Method::POST, "/households/{slug}/simplefin/sync", Access::Session, sync_now);
    t.add(Method::DELETE, "/households/{slug}/simplefin", Access::Session, disconnect);
}

fn object(b: &Bytes) -> ApiResult<Map<String, Value>> {
    if b.is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_slice(b) {
        Ok(Value::Object(m)) => Ok(m),
        _ => Err(ApiError::BadRequest(homebrew_server::error::bad::BODY)),
    }
}

fn state_of(tx: &Transaction<'_>, st: &State, household: &str, user: &str) -> ApiResult<Value> {
    type Row = (String, Option<String>, Option<String>, Option<String>);
    let c: Option<Row> = tx
        .query_row(
            "SELECT connected_utc, last_fetched_utc, last_result, last_attempt_utc FROM simplefin_connections WHERE household_id = ?1 AND user_id = ?2",
            [household, user],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((connected, fetched, result, attempt)) = c else { return Ok(json!({"connected": false, "accounts": []})) };
    let accounts: Vec<Value> = tx
        .prepare("SELECT account_key, name, institution, balance, available_balance, balance_date_utc, seen_utc FROM simplefin_accounts WHERE household_id = ?1 AND user_id = ?2 ORDER BY institution, name, account_key")?
        .query_map([household, user], |r| {
            let t = |i: usize| r.get::<_, Option<String>>(i);
            Ok(json!({"account_key": t(0)?, "name": t(1)?, "institution": t(2)?, "balance": t(3)?, "available_balance": t(4)?, "balance_date_utc": t(5)?, "seen_utc": t(6)?}))
        })?
        .collect::<Result<_, _>>()?;
    let next = next_allowed(attempt.as_deref(), fetched.as_deref()).filter(|t| *t > st.clock.now()).map(fmt_utc);
    Ok(json!({"connected": true, "connected_utc": connected, "last_fetched_utc": fetched, "last_result": result, "next_sync_after_utc": next, "accounts": accounts}))
}

async fn show(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(slug): Path<String>) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let st = s.clone();
    let v = s.db.read(move |tx| { let h = household_tx(tx, &caller, &slug)?; state_of(tx, &st, &h.id, &caller.user_id) }).await?;
    Ok(Json(v).into_response())
}

/// `{setup_token}`: SimpleFIN swaps it, once, for the access URL. The browser never sees that.
async fn connect(net: Arc<dyn Net>, AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(slug): Path<String>, b: Bytes) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let m = object(&b)?;
    if let Some(k) = m.keys().find(|k| *k != "setup_token") {
        return Err(ApiError::Validation(k.clone()));
    }
    let url = m.get("setup_token").and_then(Value::as_str).filter(|t| t.len() <= 8192).and_then(claim_url).ok_or(ApiError::Validation("setup_token".into()))?;
    // A token works once, so everything that can be checked first is.
    let (c, sl) = (caller.clone(), slug.clone());
    s.db.read(move |tx| household_tx(tx, &c, &sl).map(|_| ())).await?;
    let (code, body) = net.ask(&s, Ask { post: true, url, auth: None, local: false, timeout: TIMEOUT }).await.ok_or(NOT_CONNECTED)?;
    let access = String::from_utf8(body).unwrap_or_default().trim().to_string();
    if code != 200 || access.len() > 8192 || accounts_url(&access, None).is_none() {
        tracing::warn!("SimpleFIN refused a setup token or answered oddly ({code})");
        return Err(NOT_CONNECTED);
    }
    let st = s.clone();
    let v = s
        .db
        .write(move |tx| -> ApiResult<Value> {
            let h = household_tx(tx, &caller, &slug)?;
            remove(tx, &h.id, &caller.user_id)?;
            let cid = store_user_credential(tx, &st, &caller.user_id, &h.id, KIND, "SimpleFIN", &access)?;
            tx.execute(
                "INSERT INTO simplefin_connections (household_id, user_id, credential_id, connected_utc) VALUES (?1, ?2, ?3, ?4)",
                params![h.id, caller.user_id, cid, st.now()],
            )?;
            queue(tx, st.clock.now(), &h.id, &caller.user_id)?;
            state_of(tx, &st, &h.id, &caller.user_id)
        })
        .await?;
    Ok((StatusCode::CREATED, Json(v)).into_response())
}

/// Drop a person's connection: its sealed address, its state and its account list.
fn remove(tx: &Transaction<'_>, household: &str, user: &str) -> rusqlite::Result<bool> {
    tx.execute("DELETE FROM simplefin_accounts WHERE household_id = ?1 AND user_id = ?2", [household, user])?;
    tx.execute("DELETE FROM simplefin_connections WHERE household_id = ?1 AND user_id = ?2", [household, user])?;
    let n = tx.execute("DELETE FROM credentials WHERE household_id = ?1 AND owner_user_id = ?2 AND kind = ?3", [household, user, KIND])?;
    Ok(n > 0)
}

/// Queue a sync now. `queued` is false inside the hour after the last one, or when one is waiting.
async fn sync_now(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(slug): Path<String>) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let st = s.clone();
    let v = s
        .db
        .write(move |tx| -> ApiResult<Value> {
            let h = household_tx(tx, &caller, &slug)?;
            let mut v = state_of(tx, &st, &h.id, &caller.user_id)?;
            if v["connected"] != true {
                return Err(ApiError::NotFound);
            }
            let ready = v["next_sync_after_utc"].is_null() && v["last_result"] != "needs_reentry";
            v["queued"] = json!(ready && queue(tx, st.clock.now(), &h.id, &caller.user_id)?);
            Ok(v)
        })
        .await?;
    Ok((StatusCode::ACCEPTED, Json(v)).into_response())
}

/// Needs a step-up (B §5). Linked accounts keep their last balances.
async fn disconnect(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(slug): Path<String>, b: Bytes) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let m = object(&b)?;
    let (c, sl) = (caller.clone(), slug.clone());
    let h = s.db.read(move |tx| household_tx(tx, &c, &sl)).await?;
    homebrew_server::auth::step_up(&s, &ctx, &m, &caller.user_id).await?;
    let gone = s.db.write(move |tx| -> ApiResult<bool> { Ok(remove(tx, &h.id, &caller.user_id)?) }).await?;
    if gone { Ok(StatusCode::NO_CONTENT.into_response()) } else { Err(ApiError::NotFound) }
}
