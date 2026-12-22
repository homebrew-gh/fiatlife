//! What every account held at the end of each day, and net worth over time (SCHEMA §2.17, §6.4).
//!
//! Rows are written by the server only: whenever an account changes, and once a day for every
//! account. A row says nothing about who may see it; the account does, each time it is read.

use std::collections::{BTreeMap, HashMap};

use rusqlite::{params, Transaction};
use serde_json::{json, Map, Value};

use homebrew_server::auth::Caller;
use homebrew_server::jobs::{commit, enqueue, handler, JobCtx, JobError, JobHandler};
use homebrew_server::records::Record;
use homebrew_server::server::SchedulerProducer;
use homebrew_server::State;

use crate::cards::btc_price;
use crate::rules::{self, fmt_money, money, NetWorth};
use crate::types::{visible_rows, Owner};

/// The types that hold money: (type, table, the column that says how much).
pub const HOLDINGS: &[(&str, &str, &str)] = &[
    ("bank_account", "bank_accounts", "balance"),
    ("cash_holding", "cash_holdings", "amount"),
    ("btc_wallet", "btc_wallets", "sats"),
    ("credit_account", "credit_accounts", "current_balance"),
];

/// The longest history one request answers: five years.
pub const MAX_DAYS: i64 = 1830;

/// Save today's figure for every live account that matches `cond`.
fn save(tx: &Transaction<'_>, today: &str, holding: &(&str, &str, &str), cond: &str, arg: &str) -> rusqlite::Result<()> {
    let (t, table, column) = holding;
    let home = if *t == "credit_account" { "home_price" } else { "NULL" };
    tx.execute(
        &format!(
            "INSERT INTO balance_days (household_id, record_type, record_id, day, value, home_price)
             SELECT household_id, '{t}', id, ?1, CAST({column} AS TEXT), {home} FROM {table}
              WHERE deleted_utc IS NULL AND {column} IS NOT NULL AND {cond} = ?2
             ON CONFLICT(record_id, day) DO UPDATE SET value = excluded.value, home_price = excluded.home_price"
        ),
        params![today, arg],
    )?;
    Ok(())
}

/// An account was just written: today's row follows it.
pub fn note(tx: &Transaction<'_>, st: &State, rtype: &str, id: &str) -> rusqlite::Result<()> {
    match HOLDINGS.iter().find(|h| h.0 == rtype) {
        Some(h) => save(tx, &st.today(), h, "id", id),
        None => Ok(()),
    }
}

/// An account is gone for good, and its history with it.
pub fn forget(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM balance_days WHERE record_id = ?1", [id])?;
    Ok(())
}

/// The day's bitcoin price: the last one fetched that day stays.
pub fn note_price(tx: &Transaction<'_>, st: &State, usd: &str) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO btc_price_days (day, usd) VALUES (?1, ?2) ON CONFLICT(day) DO UPDATE SET usd = excluded.usd",
        [&st.today(), usd],
    )?;
    Ok(())
}

/// Each pass queues today's snapshot for every household, once.
pub fn producer() -> SchedulerProducer {
    std::sync::Arc::new(|st: &State, tx: &Transaction<'_>, now| {
        let today = st.today();
        let now = homebrew_server::clock::fmt_utc(now);
        let ids: Vec<String> = tx.prepare("SELECT id FROM households")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        for h in ids {
            enqueue(tx, &now, "balance_day", Some(&format!("balance_day:{h}:{today}")), &json!({"household_id": h}), None)?;
        }
        Ok(())
    })
}

pub fn day_handler() -> JobHandler {
    handler(|ctx: JobCtx| async move {
        let hid = ctx.payload["household_id"].as_str().ok_or_else(|| JobError::Permanent("household_id".into()))?.to_string();
        let st = ctx.state.clone();
        commit(&ctx, move |tx| {
            // The day it is now: a job that ran late must not write today's figures under yesterday.
            let today = st.today();
            HOLDINGS.iter().try_for_each(|h| save(tx, &today, h, "household_id", &hid)).map_err(|e| JobError::Transient(e.to_string()))
        })
        .await
        .map(|_| ())
    })
}

/// One account over the days asked for.
struct Line {
    rtype: &'static str,
    record: Record,
    /// `day → (value, home price)`, from the last row before the first day on.
    rows: BTreeMap<String, (String, Option<String>)>,
}

impl Line {
    /// The account's fields as they were on `day`; None before its first row.
    fn at(&self, day: &str) -> Option<Map<String, Value>> {
        let (_, (value, home)) = self.rows.range(..=day.to_string()).next_back()?;
        let mut f = self.record.fields.clone();
        let column = HOLDINGS.iter().find(|h| h.0 == self.rtype).map_or("", |h| h.2);
        f.insert(column.into(), if self.rtype == "btc_wallet" { json!(value.parse::<i64>().unwrap_or(0)) } else { json!(value) });
        if self.rtype == "credit_account" {
            f.insert("home_price".into(), json!(home));
        }
        Some(f)
    }

    /// What it was worth on `day`, as the account shows it: a debt is what is owed.
    fn shown(&self, f: &Map<String, Value>) -> Option<String> {
        let column = HOLDINGS.iter().find(|h| h.0 == self.rtype)?.2;
        match f.get(column)? {
            Value::Number(sats) => Some(sats.to_string()),
            v => v.as_str().and_then(money).map(fmt_money),
        }
    }
}

/// Net worth for each of the last `days` days, today last, from accounts the caller can see. The
/// answer starts at the first day anything was saved. A day with no row keeps the day before's
/// figure: the server was off, and nothing is known to have changed.
pub fn history(tx: &Transaction<'_>, st: &State, caller: &Caller, household_id: &str, owner: &Owner, days: i64) -> rusqlite::Result<Value> {
    let today = st.today();
    let from = rules::shift_days(&today, 1 - days).unwrap_or_else(|| today.clone());
    let mut lines = vec![];
    for (t, ..) in HOLDINGS {
        let (cond, args) = owner.sql(t);
        for record in visible_rows(tx, st, caller, household_id, t, &cond, args, "r.name COLLATE NOCASE, r.id")? {
            let rows = tx
                .prepare_cached(
                    "SELECT day, value, home_price FROM balance_days WHERE record_id = ?1 AND day <= ?3
                       AND day >= COALESCE((SELECT max(day) FROM balance_days WHERE record_id = ?1 AND day <= ?2), ?2)",
                )?
                .query_map(params![record.id, from, today], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
                .collect::<Result<_, _>>()?;
            lines.push(Line { rtype: t, record, rows });
        }
    }
    let prices: BTreeMap<String, String> = tx.prepare("SELECT day, usd FROM btc_price_days")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    let now = btc_price(tx)?.and_then(|p| p["usd"].as_str().map(str::to_string));

    let first = lines.iter().filter_map(|l| l.rows.keys().next()).min().cloned().unwrap_or_else(|| today.clone());
    let mut day = first.max(from);
    let mut out = vec![];
    let mut values: HashMap<&str, Vec<Option<String>>> = HashMap::new();
    while day <= today {
        let last = day == today;
        let mut sum = NetWorth::default();
        for l in &lines {
            // Today is the accounts as they stand, so the last point is what `/net-worth` answers.
            let f = if last { Some(l.record.fields.clone()) } else { l.at(&day) };
            if let Some(f) = &f {
                sum.add(l.rtype, f);
            }
            values.entry(&l.record.id).or_default().push(f.as_ref().and_then(|f| l.shown(f)));
        }
        let usd = if last { now.as_deref() } else { prices.range(..=day.clone()).next_back().map(|p| p.1.as_str()) };
        let mut m = sum.to_json(usd);
        m.insert("date".into(), json!(day));
        out.push(Value::Object(m));
        let Some(next) = rules::shift_days(&day, 1) else { break };
        day = next;
    }
    let accounts: Vec<Value> = lines
        .iter()
        .map(|l| {
            json!({
                "ref": st.ref_of(l.rtype, &l.record.id),
                "id": l.record.id,
                "type": l.rtype,
                "name": l.record.str("name"),
                "values": values.remove(l.record.id.as_str()).unwrap_or_default(),
            })
        })
        .collect();
    Ok(json!({"days": out, "accounts": accounts}))
}
