//! What `fiatlife check` adds: every stored due date equals what the rule gives (INVARIANTS F10),
//! and the sharing rules hold in the rows themselves (F15).

use rusqlite::Connection;

use homebrew_server::db::meta_get;
use homebrew_server::State;

use crate::jobs::scanned_key;
use crate::types::{computed_due, JOINT};

fn ids(c: &Connection, sql: &str) -> rusqlite::Result<Vec<String>> {
    let mut st = c.prepare(sql)?;
    let v = st.query_map([], |r| r.get(0))?.collect();
    v
}

/// Dates move by themselves at midnight and the scan runs a little after (or later, if the server
/// was off). So a stored date is right if it is what the rule gives now, or what it gave when the
/// household was last scanned.
pub fn due_dates(st: &State, c: &Connection) -> rusqlite::Result<Vec<String>> {
    let tx = c.unchecked_transaction()?;
    let mut out = vec![];
    let bills: Vec<(String, String)> = {
        let mut s = tx.prepare("SELECT id, household_id FROM bills WHERE deleted_utc IS NULL ORDER BY id")?;
        let r = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        r
    };
    for (id, household) in bills {
        let Some((have, want)) = computed_due(&tx, st, &id, st.clock.now())? else { continue };
        if have == want {
            continue;
        }
        let scanned = meta_get(&tx, &scanned_key(&household))?.and_then(|t| homebrew_server::clock::parse_utc(&t));
        let then = match scanned {
            Some(at) => computed_due(&tx, st, &id, at)?.map(|d| d.1),
            None => None,
        };
        if then.as_ref() != Some(&have) || have.is_none() {
            out.push(format!("bill {id}: next_due_date is {have:?}, the rule gives {want:?}"));
        }
    }
    Ok(out)
}

pub fn sharing(_st: &State, c: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut out = vec![];
    for t in ["bills", "bill_payments", "bill_statements"] {
        for id in ids(c, &format!("SELECT id FROM {t} WHERE visibility <> 'household'"))? {
            out.push(format!("{t} {id}: a bill, payment or statement that isn't shared"));
        }
    }
    for t in JOINT {
        for id in ids(c, &format!("SELECT id FROM {t}s WHERE joint = 1 AND visibility <> 'household'"))? {
            out.push(format!("{t} {id}: joint but private"));
        }
    }
    Ok(out)
}
