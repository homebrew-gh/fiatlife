//! Bitcoin wallets linked to NoMoXcel's (SCHEMA §2.20). While one is linked, its sats are what
//! NoMoXcel last told its owner's key, and nobody types over them.

use std::collections::HashMap;

use axum::body::Bytes;
use axum::extract::{Path, State as AxState};
use axum::http::Method;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use rusqlite::{params, OptionalExtension, Transaction};
use serde_json::{json, Map, Value};

use homebrew_server::accounts::household_tx;
use homebrew_server::auth::Caller;
use homebrew_server::interop::{ask_peer, PeerError};
use homebrew_server::jobs::{commit, enqueue, handler, JobCtx, JobError, JobHandler};
use homebrew_server::records::{self, parse_ref, Record, WriteCtx};
use homebrew_server::routes::{Access, Ctx, RouteTable};
use homebrew_server::server::SchedulerProducer;
use homebrew_server::{ApiError, ApiResult, State};

use crate::routes::{body, invalid};
use crate::spending::writer;

const PEER: &str = "nomoxcel";
const MOST_SATS: i64 = 2_100_000_000_000_000;

pub fn register(t: &mut RouteTable) {
    t.add(Method::GET, "/households/{slug}/nomoxcel-wallets", Access::Session, list_route);
    t.add(Method::PUT, "/households/{slug}/btc-wallets/{id}/nomoxcel", Access::Session, link_route);
}

/// A NoMoXcel wallet as one person's key shows it.
#[derive(Clone)]
struct Theirs {
    r: String,
    name: String,
    /// The whole household sees it there.
    shared: bool,
    archived: bool,
    held: i64,
    /// Without the coins only this person sees.
    shared_sats: i64,
}

impl Theirs {
    fn read(v: &Value) -> Option<Theirs> {
        let sats = |k: &str| v[k].as_i64().filter(|n| (0..=MOST_SATS).contains(n));
        let r = v["ref"].as_str().filter(|r| names_a_wallet(r))?;
        Some(Theirs { r: r.into(), name: v["name"].as_str()?.into(), shared: v["visibility"] == "household", archived: v["archived"] == true, held: sats("held_sats")?, shared_sats: sats("shared_sats")? })
    }
    /// What a FiatLife wallet of this visibility may show, if anything.
    fn figure(&self, visibility: &str) -> Option<i64> {
        match visibility {
            "household" => self.shared.then_some(self.shared_sats),
            _ => Some(self.held),
        }
    }
}

fn names_a_wallet(r: &str) -> bool {
    parse_ref(r).is_some_and(|(app, t, id)| app == PEER && t == "wallet" && id.len() == 36 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'))
}

async fn ask(s: &State, user: &str) -> Result<Vec<Theirs>, PeerError> {
    let v = ask_peer(s, user, PEER, "/api/v1/wallet-totals").await?;
    Ok(v["wallets"].as_array().ok_or(PeerError::Unavailable)?.iter().filter_map(Theirs::read).collect())
}

// ---- What is kept ----

struct Link {
    r: String,
    shared: bool,
    held: i64,
    shared_sats: i64,
    as_of: String,
}

fn link_of(tx: &Transaction<'_>, wallet: &str) -> rusqlite::Result<Option<Link>> {
    tx.prepare_cached("SELECT ref, shared, held_sats, shared_sats, as_of_utc FROM wallet_links WHERE wallet_id = ?1")?
        .query_row([wallet], |r| Ok(Link { r: r.get(0)?, shared: r.get(1)?, held: r.get(2)?, shared_sats: r.get(3)?, as_of: r.get(4)? }))
        .optional()
}

fn keep(tx: &Transaction<'_>, st: &State, wallet: &str, t: &Theirs) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO wallet_links (wallet_id, ref, shared, held_sats, shared_sats, as_of_utc) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(wallet_id) DO UPDATE SET ref = excluded.ref, shared = excluded.shared, held_sats = excluded.held_sats, shared_sats = excluded.shared_sats, as_of_utc = excluded.as_of_utc",
        params![wallet, t.r, t.shared, t.held, t.shared_sats, st.now()],
    )?;
    Ok(())
}

impl Link {
    fn figure(&self, visibility: &str) -> i64 {
        if visibility == "household" { self.shared_sats } else { self.held }
    }
}

/// A linked wallet's sats are the link's. `keep` runs before the edit that brings new ones.
pub fn check_sats(tx: &Transaction<'_>, before: &Record, m: &Map<String, Value>) -> ApiResult<()> {
    match link_of(tx, &before.id)? {
        Some(l) if m.get("sats").and_then(Value::as_i64) != Some(l.figure(&before.visibility)) => Err(invalid("sats")),
        _ => Ok(()),
    }
}

/// After any write to a wallet: a deleted one lets go of its link, and one shared or made private
/// shows what its new audience may see.
pub fn after_write(tx: &Transaction<'_>, ctx: &WriteCtx<'_>, rec: &Record) -> ApiResult<()> {
    if rec.deleted_utc.is_some() {
        tx.execute("DELETE FROM wallet_links WHERE wallet_id = ?1", [&rec.id])?;
        return Ok(());
    }
    if ctx.before.is_none_or(|b| b.visibility == rec.visibility) {
        return Ok(());
    }
    let Some(l) = link_of(tx, &rec.id)? else { return Ok(()) };
    if rec.visibility == "household" {
        if !l.shared {
            return Err(invalid("visibility"));
        }
        if l.held != l.shared_sats {
            // Its past days counted coins the household can't see.
            crate::balances::forget(tx, &rec.id)?;
        }
    }
    tx.execute("UPDATE btc_wallets SET sats = ?2 WHERE id = ?1", params![rec.id, l.figure(&rec.visibility)])?;
    Ok(())
}

/// The keys `extras` adds. A client may send a whole wallet back, but can't set them.
pub const KEYS: [&str; 2] = ["nomoxcel_ref", "nomoxcel_as_of_utc"];

pub fn check_echo(tx: &Transaction<'_>, id: &str, sent: &Map<String, Value>) -> ApiResult<()> {
    match sent.get(KEYS[0]) {
        Some(r) if r.as_str() != link_of(tx, id)?.as_ref().map(|l| l.r.as_str()) => Err(invalid(KEYS[0])),
        _ => Ok(()),
    }
}

/// Which NoMoXcel wallet it follows and when that was last read, on the wallet's own JSON.
pub fn extras(tx: &Transaction<'_>, id: &str, out: &mut Map<String, Value>) -> rusqlite::Result<()> {
    let l = link_of(tx, id)?;
    if let Some(l) = &l {
        // The answer to an edit that shares a wallet was read before `after_write` changed its sats.
        let sats = l.figure(out.get("visibility").and_then(Value::as_str).unwrap_or("household"));
        out.insert("sats".into(), json!(sats));
    }
    out.insert("nomoxcel_ref".into(), json!(l.as_ref().map(|l| &l.r)));
    out.insert("nomoxcel_as_of_utc".into(), json!(l.as_ref().map(|l| &l.as_of)));
    Ok(())
}

fn set_sats(tx: &Transaction<'_>, st: &State, caller: &Caller, slug: &str, rec: &Record, sats: i64) -> ApiResult<()> {
    let h = household_tx(tx, caller, slug)?;
    let m = Map::from_iter([("sats".to_string(), json!(sats))]);
    records::edit(tx, st, caller, &h, st.app.record("btc_wallet").expect("registered"), rec, m, rec.version).map(|_| ())
}

/// Bring one person's linked wallets up to date. One that NoMoXcel no longer shows, or no longer
/// shows to the audience it has here, keeps its last figure and that figure's time.
fn store(tx: &Transaction<'_>, st: &State, caller: &Caller, got: &[Theirs]) -> ApiResult<()> {
    let by: HashMap<&str, &Theirs> = got.iter().map(|t| (t.r.as_str(), t)).collect();
    let rows: Vec<(String, String, String)> = tx
        .prepare(
            "SELECT w.id, l.ref, h.slug FROM wallet_links l JOIN btc_wallets w ON w.id = l.wallet_id JOIN households h ON h.id = w.household_id
              WHERE w.owner_user_id = ?1 AND w.deleted_utc IS NULL ORDER BY w.id",
        )?
        .query_map([&caller.user_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    let rt = st.app.record("btc_wallet").expect("registered");
    for (id, r, slug) in rows {
        let (Some(t), Some(rec)) = (by.get(r.as_str()), records::load(tx, rt, &id)?) else { continue };
        let Some(sats) = t.figure(&rec.visibility) else { continue };
        // One record that can't be changed doesn't stop the others.
        tx.execute_batch("SAVEPOINT one")?;
        let was = link_of(tx, &id)?.map(|l| l.as_of);
        let done = keep(tx, st, &id, t).map_err(ApiError::from).and_then(|()| {
            if rec.fields.get("sats").and_then(Value::as_i64) != Some(sats) {
                set_sats(tx, st, caller, &slug, &rec, sats)?;
            } else if was.is_none_or(|w| w[..13] != st.now()[..13]) {
                // Once an hour, so a phone's copy also says how fresh it is.
                records::touch(tx, rt, &id)?;
            }
            Ok(())
        });
        match done {
            Ok(()) => tx.execute_batch("RELEASE one")?,
            Err(e) => {
                tx.execute_batch("ROLLBACK TO one; RELEASE one")?;
                tracing::warn!("a NoMoXcel total wasn't saved on btc_wallet {id}: {e}");
            }
        }
    }
    Ok(())
}

// ---- The job ----

/// Every ten minutes for each person with a linked wallet.
pub fn producer() -> SchedulerProducer {
    std::sync::Arc::new(|_: &State, tx: &Transaction<'_>, now| {
        let now = homebrew_server::clock::fmt_utc(now);
        let people: Vec<String> = tx
            .prepare("SELECT DISTINCT w.owner_user_id FROM wallet_links l JOIN btc_wallets w ON w.id = l.wallet_id WHERE w.deleted_utc IS NULL")?
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        for u in people {
            // `2026-12-24T09:3`: the ten minutes it is now.
            let key = format!("nomoxcel_sync:{u}:{}", &now[..15]);
            if !tx.prepare_cached("SELECT 1 FROM jobs WHERE dedupe_key = ?1")?.exists([&key])? {
                enqueue(tx, &now, "nomoxcel_sync", Some(&key), &json!({"user_id": u}), None)?;
            }
        }
        Ok(())
    })
}

pub fn sync_handler() -> JobHandler {
    handler(|ctx: JobCtx| async move {
        let user = ctx.payload["user_id"].as_str().ok_or_else(|| JobError::Permanent("user_id".into()))?.to_string();
        // Away, or the key was removed: the last totals stand, and the next ten minutes ask again.
        let Ok(got) = ask(&ctx.state, &user).await else { return Ok(()) };
        let inner = JobCtx { state: ctx.state.clone(), id: ctx.id.clone(), kind: ctx.kind.clone(), payload: Value::Null, attempts: ctx.attempts, cancel: ctx.cancel.clone() };
        commit(&ctx, move |tx| {
            let caller = homebrew_server::jobs::caller(tx, &inner, &user).map_err(|e| JobError::Transient(e.to_string()))?;
            caller.map_or(Ok(()), |c| store(tx, &inner.state, &c, &got)).map_err(|e| JobError::Transient(e.to_string()))
        })
        .await
    })
}

// ---- Routes ----

/// The wallet here, among those the caller can see in this household, that follows `r`.
fn follower(tx: &Transaction<'_>, caller: &Caller, household: &str, r: &str) -> rusqlite::Result<Option<String>> {
    tx.query_row(
        "SELECT w.id FROM wallet_links l JOIN btc_wallets w ON w.id = l.wallet_id
          WHERE l.ref = ?1 AND w.household_id = ?2 AND w.deleted_utc IS NULL AND (w.visibility = 'household' OR w.owner_user_id = ?3) ORDER BY w.id LIMIT 1",
        [r, household, &caller.user_id],
        |x| x.get(0),
    )
    .optional()
}

/// The caller's wallets in NoMoXcel as it shows them now, and which wallet here follows each.
async fn list_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(slug): Path<String>) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let (c, sl) = (caller.clone(), slug.clone());
    s.db.read(move |tx| household_tx(tx, &c, &sl).map(|_| ())).await?;
    let got = match ask(&s, &caller.user_id).await {
        Ok(l) => l,
        Err(e) => return Ok(Json(json!({"status": e.as_str(), "wallets": []})).into_response()),
    };
    let list = s
        .db
        .read(move |tx| -> ApiResult<Vec<Value>> {
            let h = household_tx(tx, &caller, &slug)?;
            got.iter()
                .map(|t| Ok(json!({"ref": t.r, "name": t.name, "visibility": if t.shared { "household" } else { "private" }, "archived": t.archived, "sats": t.held, "shared_sats": t.shared_sats, "linked_to": follower(tx, &caller, &h.id, &t.r)?})))
                .collect()
        })
        .await?;
    Ok(Json(json!({"status": "ok", "wallets": list})).into_response())
}

/// `{ref}`: this wallet follows that one. `null`: it keeps its figure and is typed by hand again.
async fn link_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path((slug, id)): Path<(String, String)>, b: Bytes) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let m = body(&b, &["ref"])?;
    // The caller's own wallet: the figure is what their key is shown.
    let own = |tx: &Transaction<'_>, st: &State, c: &Caller, slug: &str, id: &str| -> ApiResult<(homebrew_server::accounts::Household, Record)> {
        let h = writer(tx, c, slug)?;
        let rec = records::visible_in(tx, c, &h, st.app.record("btc_wallet").expect("registered"), id)?;
        if rec.owner_user_id == c.user_id { Ok((h, rec)) } else { Err(ApiError::Forbidden) }
    };
    let (st, c, sl, i) = (s.clone(), caller.clone(), slug.clone(), id.clone());
    s.db.read(move |tx| own(tx, &st, &c, &sl, &i).map(|_| ())).await?;
    let to = match m.get("ref") {
        Some(Value::Null) => None,
        Some(Value::String(r)) if names_a_wallet(r) => {
            let got = ask(&s, &caller.user_id).await.map_err(|_| ApiError::Conflict)?;
            Some(got.into_iter().find(|t| t.r == *r).ok_or_else(|| invalid("ref"))?)
        }
        _ => return Err(invalid("ref")),
    };
    let st = s.clone();
    let v = s
        .db
        .write(move |tx| -> ApiResult<Value> {
            let (h, rec) = own(tx, &st, &caller, &slug, &id)?;
            let rt = st.app.record("btc_wallet").expect("registered");
            match &to {
                Some(t) => {
                    let sats = t.figure(&rec.visibility).ok_or_else(|| invalid("ref"))?;
                    if follower(tx, &caller, &h.id, &t.r)?.is_some_and(|w| w != rec.id) {
                        return Err(invalid("ref"));
                    }
                    keep(tx, &st, &rec.id, t)?;
                    set_sats(tx, &st, &caller, &slug, &rec, sats)?;
                }
                None => {
                    if tx.execute("DELETE FROM wallet_links WHERE wallet_id = ?1", [&rec.id])? > 0 {
                        records::touch(tx, rt, &rec.id)?;
                    }
                }
            }
            let now = records::load(tx, rt, &rec.id)?.ok_or(ApiError::NotFound)?;
            Ok(records::to_json(tx, &st, &caller, rt, &now, &h.slug)?)
        })
        .await?;
    Ok(Json(v).into_response())
}
