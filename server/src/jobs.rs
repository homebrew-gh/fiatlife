//! The daily bill scan and its notices (SCHEMA §6, §7).

use rusqlite::{params, OptionalExtension, Transaction};
use serde_json::{json, Value};

use homebrew_server::jobs::{commit, handler, JobCtx, JobError, JobHandler};
use homebrew_server::server::SchedulerProducer;
use homebrew_server::State;

use crate::{rules, types};

pub const BILL_DUE: &str = "bill_due";

/// Fixed text: no record content ever leaves the server in a notice (SCHEMA §7, F12).
pub const BILL_DUE_MESSAGE: &str = "A bill is due soon in FiatLife. Open FiatLife to see which.";

/// Days before the due date when a person hasn't chosen, as Android's `BillReminderWorker`.
const DEFAULT_DAYS: &[i64] = &[3];

/// Each pass queues today's scan for every household, once (dedupe per household and local date).
pub fn producer() -> SchedulerProducer {
    std::sync::Arc::new(|st: &State, tx: &Transaction<'_>, now| {
        let today = st.today();
        let nows = homebrew_server::clock::fmt_utc(now);
        let ids: Vec<String> = {
            let mut s = tx.prepare("SELECT id FROM households")?;
            let r = s.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
            r
        };
        for h in ids {
            homebrew_server::jobs::enqueue(tx, &nows, "bill_due_scan", Some(&format!("bill_due_scan:{h}:{today}")), &json!({"household_id": h, "date": today}), None)?;
        }
        Ok(())
    })
}

pub fn bill_due_scan_handler() -> JobHandler {
    handler(|ctx: JobCtx| async move {
        let hid = ctx.payload["household_id"].as_str().ok_or_else(|| JobError::Permanent("household_id".into()))?.to_string();
        let st = ctx.state.clone();
        commit_whole(&ctx, move |tx| Ok(scan(tx, &st, &hid).map(|_| ())?)).await
    })
}

/// Finish a job with `f`'s writes, all or none. The crate's `commit` keeps what was written before
/// `f` failed, so `f` runs inside a savepoint.
pub async fn commit_whole<F>(ctx: &JobCtx, f: F) -> Result<(), JobError>
where
    F: FnOnce(&Transaction<'_>) -> homebrew_server::ApiResult<()> + Send + 'static,
{
    let failed = |e: String| JobError::Transient(e);
    commit(ctx, move |tx| {
        tx.execute_batch("SAVEPOINT job").map_err(|e| failed(e.to_string()))?;
        let done = f(tx);
        let end = if done.is_ok() { "RELEASE job" } else { "ROLLBACK TO job; RELEASE job" };
        tx.execute_batch(end).map_err(|e| failed(e.to_string()))?;
        done.map_err(|e| failed(e.to_string()))
    })
    .await
}

/// The person's `bill_reminder_days`: whole days 0 to 30.
fn thresholds(tx: &Transaction<'_>, user: &str, household_id: &str) -> rusqlite::Result<Vec<i64>> {
    let prefs: Option<String> = tx
        .query_row("SELECT prefs_json FROM user_preferences WHERE user_id = ?1 AND household_id = ?2", [user, household_id], |r| r.get(0))
        .optional()?;
    let chosen = prefs.and_then(|p| serde_json::from_str::<Value>(&p).ok()).and_then(|p| p.get("bill_reminder_days").and_then(Value::as_array).cloned());
    Ok(match chosen {
        Some(a) => a.iter().filter_map(Value::as_i64).filter(|d| (0..=30).contains(d)).collect(),
        None => DEFAULT_DAYS.to_vec(),
    })
}

/// Where the time of a household's last scan is kept, for `check`.
pub fn scanned_key(household_id: &str) -> String {
    format!("bill_due_scan:{household_id}")
}

/// SCHEMA §6.1: bring every due date up to today, drop tags of people who left, then queue
/// `bill_due` notices. Safe to run any number of times.
pub fn scan(tx: &Transaction<'_>, st: &State, household_id: &str) -> rusqlite::Result<usize> {
    let left: Vec<String> = {
        let mut s = tx.prepare(
            "SELECT id FROM bills WHERE household_id = ?1 AND person_user_id IS NOT NULL
               AND person_user_id NOT IN (SELECT user_id FROM household_members WHERE household_id = ?1)",
        )?;
        let r = s.query_map([household_id], |r| r.get(0))?.collect::<Result<_, _>>()?;
        r
    };
    for id in left {
        let seq = homebrew_server::db::next_change_seq(tx)?;
        tx.execute("UPDATE bills SET person_user_id = NULL, change_seq = ?2 WHERE id = ?1", params![id, seq])?;
    }
    let ids: Vec<String> = {
        let mut s = tx.prepare("SELECT id FROM bills WHERE household_id = ?1 AND deleted_utc IS NULL")?;
        let r = s.query_map([household_id], |r| r.get(0))?.collect::<Result<_, _>>()?;
        r
    };
    for id in ids {
        types::recompute_due(tx, st, &id)?;
    }
    homebrew_server::db::meta_set(tx, &scanned_key(household_id), &st.now())?;
    let today = st.today();
    let members: Vec<String> = {
        let mut s = tx.prepare("SELECT user_id FROM household_members WHERE household_id = ?1 ORDER BY user_id")?;
        let r = s.query_map([household_id], |r| r.get(0))?.collect::<Result<_, _>>()?;
        r
    };
    let due: Vec<(String, String)> = {
        let mut s = tx.prepare(
            "SELECT id, next_due_date FROM bills WHERE household_id = ?1 AND deleted_utc IS NULL AND is_cancelled = 0
               AND next_due_date >= ?2 ORDER BY next_due_date, id",
        )?;
        let r = s.query_map([household_id, &today], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        r
    };
    let mut sent = 0;
    for user in members {
        let days = thresholds(tx, &user, household_id)?;
        for (id, date) in &due {
            let Some(left) = rules::days_between(&today, date) else { continue };
            // Every threshold reached is used up at once: a server that was off for a week sends one
            // notice for a bill, not one per threshold.
            let mut new = None;
            for d in days.iter().filter(|d| left <= **d) {
                let key = format!("{BILL_DUE}:{id}:{date}:{d}:{user}");
                let n = tx.execute(
                    "INSERT INTO due_notices (key, household_id, created_utc) VALUES (?1, ?2, ?3) ON CONFLICT(key) DO NOTHING",
                    params![key, household_id, st.now()],
                )?;
                if n > 0 {
                    new = Some(key);
                }
            }
            if let Some(key) = new {
                homebrew_server::notify::emit(tx, st, &user, BILL_DUE, &key, BILL_DUE_MESSAGE)?;
                sent += 1;
            }
        }
    }
    Ok(sent)
}
