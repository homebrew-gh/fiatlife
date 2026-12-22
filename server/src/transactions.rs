//! Bank transactions as SimpleFIN reports them, and how each gets its category (SCHEMA §2.18).
//!
//! Rows are the server's: they aren't records, have no card and never appear in the feed. Who may
//! see one is whoever may see its account, each time it is read. A category comes from the first of
//! these that has one: a person's own choice, a merchant rule, an agent, then what FiatLife can tell
//! by itself (transfers, bills already paid, pay). Only the first and third are kept as chosen;
//! the rest are worked out again by [`settle`].

use std::collections::{HashMap, HashSet};

use rusqlite::{params, OptionalExtension, Transaction};

use homebrew_server::clock::{fmt_utc, parse_utc};
use homebrew_server::State;

use crate::rules::{self, money, shift_days, UNIT};
use crate::simplefin::{Account, Entry};
use crate::types::bill_category;

pub const INCOME: &str = "INCOME";
/// Money moved between accounts: neither spent nor earned.
pub const TRANSFER: &str = "TRANSFER";
/// Left out of spending because a person said so.
pub const HIDDEN: &str = "HIDDEN";
/// Divided among several categories, listed in `splits_json`.
pub const SPLIT: &str = "SPLIT";

/// SimpleFIN answers at most 90 days at a time.
const REACH: time::Duration = time::Duration::days(89);
/// Banks add transactions late, so each fetch looks back over the days before the last.
const OVERLAP: time::Duration = time::Duration::days(10);
const MOST: usize = 20_000;

// ---- Saving what a bank sent ----

/// An account whose transactions a fetch asks for, since when (seconds).
pub struct Asked {
    pub account_id: String,
    pub account_type: &'static str,
    pub key: String,
    pub since: i64,
}

/// The person's linked accounts. One bank account linked twice is read into the first only.
pub fn linked(tx: &Transaction<'_>, st: &State, household: &str, user: &str) -> rusqlite::Result<Vec<Asked>> {
    let mut out: Vec<Asked> = vec![];
    let earliest = st.clock.now() - REACH;
    for (t, table) in [("bank_account", "bank_accounts"), ("credit_account", "credit_accounts")] {
        let rows: Vec<(String, String, Option<String>)> = tx
            .prepare(&format!(
                "SELECT a.id, a.simplefin_account_key, s.through_utc FROM {table} a
                 LEFT JOIN transaction_accounts s ON s.account_id = a.id AND s.account_key = a.simplefin_account_key
                 WHERE a.household_id = ?1 AND a.owner_user_id = ?2 AND a.deleted_utc IS NULL AND a.simplefin_account_key IS NOT NULL ORDER BY a.created_utc, a.id"
            ))?
            .query_map([household, user], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?;
        for (account_id, key, through) in rows {
            if out.iter().any(|a| a.key == key) {
                continue;
            }
            let since = through.as_deref().and_then(parse_utc).map_or(earliest, |t| (t - OVERLAP).max(earliest));
            out.push(Asked { account_id, account_type: t, key, since: since.unix_timestamp() });
        }
    }
    Ok(out)
}

/// The day a transaction shows under. Many banks send a bare date as midnight UTC.
fn day(st: &State, e: &Entry) -> String {
    let Some(secs) = e.posted.or(e.made) else { return st.today() };
    let Ok(t) = time::OffsetDateTime::from_unix_timestamp(secs) else { return st.today() };
    let local = if secs % 86_400 == 0 { t } else { homebrew_server::jobs::to_home_zone(&st.cfg.timezone, t) };
    rules::fmt_date(local.date())
}

struct Row {
    id: String,
    external_id: String,
    date: String,
    pending: bool,
    amount: String,
    merchant: String,
    description: String,
}

/// Save the transactions of an answer on the accounts it was asked for, then sort them.
pub fn store(tx: &Transaction<'_>, st: &State, household: &str, user: &str, answer: &HashMap<&str, &Account>, asked: &[Asked]) -> rusqlite::Result<()> {
    let still: HashSet<(String, String)> = linked(tx, st, household, user)?.into_iter().map(|a| (a.account_id, a.key)).collect();
    for a in asked {
        // Unlinked or deleted while the bank was being asked: nothing to save it on.
        if !still.contains(&(a.account_id.clone(), a.key.clone())) {
            continue;
        }
        let Some(account) = answer.get(a.key.as_str()) else { continue };
        let Some(entries) = &account.transactions else { continue };
        save(tx, st, household, a, entries)?;
        // As far as the bank itself has got, so nothing is missed after one that was cut off.
        let now = st.clock.now();
        let through = account.date.as_deref().and_then(parse_utc).map_or(now, |d| d.min(now));
        tx.execute(
            "INSERT INTO transaction_accounts (account_id, household_id, account_key, through_utc) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(account_id) DO UPDATE SET account_key = excluded.account_key, through_utc = excluded.through_utc",
            params![a.account_id, household, a.key, fmt_utc(through)],
        )?;
    }
    settle(tx, household)
}

fn save(tx: &Transaction<'_>, st: &State, household: &str, a: &Asked, entries: &[Entry]) -> rusqlite::Result<()> {
    let mut have: Vec<Row> = tx
        .prepare("SELECT id, external_id, date, pending, amount, merchant, description FROM bank_transactions WHERE account_id = ?1")?
        .query_map([&a.account_id], |r| {
            Ok(Row { id: r.get(0)?, external_id: r.get(1)?, date: r.get(2)?, pending: r.get(3)?, amount: r.get(4)?, merchant: r.get(5)?, description: r.get(6)? })
        })?
        .collect::<Result<_, _>>()?;
    let sent: HashSet<&str> = entries.iter().map(|e| e.id.as_str()).collect();
    for e in entries.iter().take(MOST) {
        let merchant = merchant(&e.payee, &e.description);
        let mut date = day(st, e);
        let near = |r: &Row, days: i64| rules::days_between(&r.date, &date).is_some_and(|d| d.abs() <= days);
        // The same transaction under another id: a pending one that has posted, perhaps for another
        // amount (a tip), or one the bank has renumbered. It keeps what was chosen for it.
        let gone = |r: &Row| !sent.contains(r.external_id.as_str());
        let at = have
            .iter()
            .position(|r| r.external_id == e.id)
            .or_else(|| have.iter().position(|r| gone(r) && !r.pending && r.date == date && r.amount == e.amount && r.description == e.description))
            .or_else(|| have.iter().position(|r| gone(r) && r.pending && r.amount == e.amount && near(r, 7)))
            .or_else(|| have.iter().position(|r| gone(r) && r.pending && r.merchant == merchant && r.amount.starts_with('-') == e.amount.starts_with('-') && near(r, 7)));
        match at {
            Some(i) => {
                let r = &mut have[i];
                if e.posted.or(e.made).is_none() {
                    date.clone_from(&r.date);
                }
                tx.execute(
                    "UPDATE bank_transactions SET external_id = ?2, date = ?3, pending = ?4, amount = ?5, description = ?6, payee = ?7, memo = ?8, merchant = ?9 WHERE id = ?1",
                    params![r.id, e.id, date, e.pending, e.amount, e.description, e.payee, e.memo, merchant],
                )?;
                // Parts that no longer add up to it can't stand.
                if r.amount != e.amount {
                    tx.execute(
                        "UPDATE bank_transactions SET category = NULL, splits_json = NULL, source = NULL, set_by = NULL, set_utc = NULL WHERE id = ?1 AND category = 'SPLIT'",
                        [&r.id],
                    )?;
                }
                *r = Row { id: r.id.clone(), external_id: e.id.clone(), date, pending: e.pending, amount: e.amount.clone(), merchant, description: e.description.clone() };
            }
            None => {
                let id = homebrew_server::util::new_id();
                tx.execute(
                    "INSERT INTO bank_transactions (id, household_id, account_type, account_id, external_id, date, pending, amount, description, payee, memo, merchant, created_utc)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                    params![id, household, a.account_type, a.account_id, e.id, date, e.pending, e.amount, e.description, e.payee, e.memo, merchant, st.now()],
                )?;
                have.push(Row { id, external_id: e.id.clone(), date, pending: e.pending, amount: e.amount.clone(), merchant, description: e.description.clone() });
            }
        }
    }
    // A pending charge the bank has dropped never happened.
    for r in have.iter().filter(|r| r.pending && !sent.contains(r.external_id.as_str())) {
        tx.execute("DELETE FROM bank_transactions WHERE id = ?1", [&r.id])?;
    }
    Ok(())
}

/// An account is gone for good, and its transactions with it.
pub fn forget(tx: &Transaction<'_>, account: &str) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM bank_transactions WHERE account_id = ?1", [account])?;
    tx.execute("DELETE FROM transaction_accounts WHERE account_id = ?1", [account])?;
    Ok(())
}

// ---- Merchants ----

/// What card processors and banks put in front of a merchant's name.
const PREFIXES: &[&str] = &[
    "pos debit", "pos purchase", "pos", "debit card purchase", "debit purchase", "debit card", "card purchase", "checkcard", "check card", "visa purchase", "purchase authorized on",
    "recurring payment authorized on", "recurring", "ach debit", "ach credit", "ach", "electronic withdrawal", "external withdrawal", "preauthorized debit", "sq *", "sq*", "tst* ", "tst*", "sp *", "sp ",
    "paypal *", "pp*", "py *", "ic* ", "in *", "ck ",
];
const STATES: &str = " al ak az ar ca co ct de fl ga hi id il in ia ks ky la me md ma mi mn ms mo mt ne nv nh nj nm ny nc nd oh ok or pa ri sc sd tn tx ut vt va wa wv wi wy dc ";

/// A merchant's name without what changes from one purchase to the next, so a rule can hold it.
pub fn merchant(payee: &str, description: &str) -> String {
    let from = if payee.trim().is_empty() { description } else { payee };
    let whole = from.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
    let mut t = whole.as_str();
    while let Some(rest) = PREFIXES.iter().find_map(|p| t.strip_prefix(p).filter(|r| !p.ends_with(|c: char| c.is_alphanumeric()) || r.starts_with(' ') || r.starts_with('*'))) {
        t = rest.trim_start_matches([' ', '*', '-', ':']);
    }
    let mut words: Vec<String> = t
        .split([' ', '*', '/', ',', '|'])
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).replace(['\'', '’'], ""))
        // Store numbers, dates, phone numbers, order codes.
        .filter(|w| !w.is_empty() && w.chars().filter(char::is_ascii_digit).count() < 2)
        .collect();
    if words.len() > 2 && words.last().is_some_and(|w| STATES.contains(&format!(" {w} "))) {
        words.pop();
    }
    words.truncate(5);
    if words.is_empty() { whole.chars().take(100).collect() } else { words.join(" ").chars().take(100).collect() }
}

/// A rule's merchant as it is kept: lower case, single spaces.
pub fn rule_text(s: &str) -> String {
    s.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The merchant of a rule a person writes, or `None` when it can't be one.
pub fn rule_merchant(s: &str) -> Option<String> {
    Some(rule_text(s)).filter(|t| (2..=100).contains(&t.chars().count()) && !homebrew_server::util::has_controls(t, false))
}

// ---- Sorting ----

pub struct Place {
    pub owner: String,
    pub shared: bool,
    /// Cards, checking and savings. Money moving in a loan or an investment account is not spending.
    spends: bool,
    loan: bool,
    card: bool,
}

struct Tx {
    id: String,
    account: String,
    date: String,
    amount: i128,
    merchant: String,
    words: String,
    category: Option<String>,
    source: Option<String>,
    rule: Option<String>,
    bill: Option<String>,
    payment: Option<String>,
    not_a_bill: bool,
}

struct Rule {
    id: String,
    owner: String,
    merchant: String,
    category: String,
    made_by: String,
}

struct Bill {
    names: Vec<String>,
    category: &'static str,
}

struct Payment {
    id: String,
    bill: String,
    date: String,
    amount: i128,
}

const MOVED: &[&str] = &["transfer", "xfer", "payment", "pymt", "pmt", "autopay", "thank you", "epay", "withdrawal to", "deposit from"];
const PAY: &[&str] = &["payroll", "direct dep", "dir dep", "salary", "interest paid", "interest payment", "interest earned"];

/// Whether a bill's payment could look like this: a telling word of its company or name is there.
pub fn names_match(names: &[String], words: &str) -> bool {
    const PLAIN: &[&str] = &[
        "bill", "bills", "payment", "card", "cards", "credit", "bank", "insurance", "loan", "service", "services", "monthly", "electric", "electricity", "water", "internet", "phone", "mobile", "mortgage",
        "rent", "home", "energy", "company", "auto", "city", "county", "student", "trash", "sewer", "house", "online", "subscription", "membership",
    ];
    let seen: HashSet<&str> = words.split(|c: char| !c.is_alphanumeric()).collect();
    names.iter().any(|n| n.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| w.len() >= 3 && !PLAIN.contains(&w) && seen.contains(w)))
}

/// Work out again every category nobody chose, and tie payments already recorded to the money
/// that paid them. The same rows always give the same answer.
pub fn settle(tx: &Transaction<'_>, household: &str) -> rusqlite::Result<()> {
    let mut places: HashMap<String, Place> = HashMap::new();
    for (table, bank) in [("bank_accounts", true), ("credit_accounts", false)] {
        let rows: Vec<(String, String, String, String)> = tx
            .prepare(&format!("SELECT id, owner_user_id, visibility, account_type FROM {table} WHERE household_id = ?1 AND deleted_utc IS NULL"))?
            .query_map([household], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<_, _>>()?;
        for (id, owner, vis, kind) in rows {
            let card = matches!(kind.as_str(), "CREDIT_CARD" | "HELOC");
            let spends = if bank { matches!(kind.as_str(), "CHECKING" | "SAVINGS") } else { card };
            places.insert(id, Place { owner, shared: vis == "household", spends, loan: !bank && !card, card });
        }
    }
    let mut list: Vec<Tx> = tx
        .prepare("SELECT id, account_id, date, amount, merchant, description || ' ' || payee || ' ' || memo, category, source, rule_id, bill_id, payment_id, not_a_bill FROM bank_transactions WHERE household_id = ?1 ORDER BY date, id")?
        .query_map([household], |r| {
            Ok(Tx {
                id: r.get(0)?,
                account: r.get(1)?,
                date: r.get(2)?,
                amount: money(&r.get::<_, String>(3)?).unwrap_or(0),
                merchant: r.get(4)?,
                words: r.get::<_, String>(5)?.to_lowercase(),
                category: r.get(6)?,
                source: r.get(7)?,
                rule: r.get(8)?,
                bill: r.get(9)?,
                payment: r.get(10)?,
                not_a_bill: r.get(11)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    list.retain(|t| places.contains_key(&t.account));
    let mut by_merchant: HashMap<String, Vec<Rule>> = HashMap::new();
    let rules: Vec<Rule> = tx
        .prepare("SELECT id, owner_user_id, merchant, category, made_by FROM merchant_rules WHERE household_id = ?1 ORDER BY created_utc, id")?
        .query_map([household], |r| Ok(Rule { id: r.get(0)?, owner: r.get(1)?, merchant: r.get(2)?, category: r.get(3)?, made_by: r.get(4)? }))?
        .collect::<Result<_, _>>()?;
    for r in rules {
        by_merchant.entry(r.merchant.clone()).or_default().push(r);
    }
    let bills = bills(tx, household)?;
    let payments: Vec<Payment> = tx
        .prepare("SELECT id, bill_id, paid_date, amount FROM bill_payments WHERE household_id = ?1 AND deleted_utc IS NULL ORDER BY paid_date, id")?
        .query_map([household], |r| Ok(Payment { id: r.get(0)?, bill: r.get(1)?, date: r.get(2)?, amount: money(&r.get::<_, String>(3)?).unwrap_or(0) }))?
        .collect::<Result<_, _>>()?;
    let pay: Vec<(String, String, i128)> = tx
        .prepare("SELECT owner_user_id, pay_date, net_pay FROM paychecks WHERE household_id = ?1 AND deleted_utc IS NULL")?
        .query_map([household], |r| Ok((r.get(0)?, r.get(1)?, money(&r.get::<_, String>(2)?).unwrap_or(0))))?
        .collect::<Result<_, _>>()?;

    let moved = transfers(&list, &places);
    let live: HashSet<&str> = payments.iter().map(|p| p.id.as_str()).collect();
    let mut used: HashSet<String> = list.iter().filter_map(|t| t.payment.clone()).filter(|p| live.contains(p.as_str())).collect();
    for t in &list {
        let place = &places[&t.account];
        // The payment was removed, or its bill was: it is a plain transaction again.
        let kept = t.payment.as_deref().is_some_and(|p| live.contains(p)) && t.bill.as_deref().is_some_and(|b| bills.contains_key(b));
        let (mut bill, mut payment) = if kept { (t.bill.clone(), t.payment.clone()) } else { (None, None) };
        if !kept && !t.not_a_bill && t.amount < 0 {
            let found = payments.iter().find(|p| {
                p.amount == -t.amount && !used.contains(&p.id) && rules::days_between(&p.date, &t.date).is_some_and(|d| d.abs() <= 5) && bills.get(&p.bill).is_some_and(|b| names_match(&b.names, &t.words))
            });
            if let Some(p) = found {
                used.insert(p.id.clone());
                (bill, payment) = (Some(p.bill.clone()), Some(p.id.clone()));
            }
        }
        if (&bill, &payment) != (&t.bill, &t.payment) {
            tx.execute("UPDATE bank_transactions SET bill_id = ?2, payment_id = ?3 WHERE id = ?1", params![t.id, bill, payment])?;
        }
        if t.source.as_deref() == Some("person") {
            continue;
        }
        let rule = best(&by_merchant, place, &t.merchant, |r| &r.owner, |_| true);
        let (category, source, by, rule) = if let Some(r) = rule {
            (Some(r.category.clone()), Some("rule"), Some(r.made_by.clone()), Some(r.id.clone()))
        } else if t.source.as_deref() == Some("agent") {
            continue;
        } else {
            let text = |list: &[&str]| list.iter().any(|w| t.words.contains(w));
            let paid = |p: &(String, String, i128)| p.0 == place.owner && (p.2 - t.amount).abs() <= UNIT && rules::days_between(&p.1, &t.date).is_some_and(|d| d.abs() <= 4);
            let c = if !place.spends || moved.contains(t.id.as_str()) || (place.card && t.amount > 0 && text(MOVED)) {
                Some(TRANSFER)
            } else if let Some(b) = bill.as_ref().and_then(|b| bills.get(b)) {
                Some(b.category)
            } else if t.amount > 0 && !place.card && (text(PAY) || pay.iter().any(paid)) {
                Some(INCOME)
            } else {
                None
            };
            (c.map(str::to_string), c.map(|_| "match"), None, None)
        };
        if category != t.category || source != t.source.as_deref() || rule != t.rule {
            tx.execute(
                "UPDATE bank_transactions SET category = ?2, source = ?3, set_by = ?4, set_utc = NULL, rule_id = ?5, batch_id = NULL, splits_json = NULL WHERE id = ?1",
                params![t.id, category, source, by, rule],
            )?;
        }
    }
    crate::links::settle(tx, household, &places)
}

/// The rule that holds a merchant: the account owner's before another member's (which reach shared
/// accounts only), and of one person's the one that says most. Rules that don't fit are passed over.
pub fn best<'r, R>(rules: &'r HashMap<String, Vec<R>>, place: &Place, merchant: &str, owner: impl Fn(&R) -> &str, fits: impl Fn(&R) -> bool) -> Option<&'r R> {
    let mut ends: Vec<usize> = merchant.match_indices(' ').map(|(i, _)| i).chain([merchant.len()]).collect();
    ends.reverse();
    let find = |mine: bool| ends.iter().find_map(|e| rules.get(&merchant[..*e])?.iter().find(|r| (owner(r) == place.owner) == mine && fits(r)));
    find(true).or_else(|| find(false).filter(|_| place.shared))
}

/// Pairs of the same amount leaving one account and reaching another within four days, where either
/// bank calls it a transfer or a payment. Both accounts are one person's, or both are shared, so a
/// category never hints at an account someone can't see.
fn transfers<'t>(list: &'t [Tx], places: &HashMap<String, Place>) -> HashSet<&'t str> {
    let mut into: HashMap<i128, Vec<&Tx>> = HashMap::new();
    for t in list.iter().filter(|t| t.amount > 0 && !places[&t.account].loan) {
        into.entry(t.amount).or_default().push(t);
    }
    let says = |t: &Tx| MOVED.iter().any(|w| t.words.contains(w));
    let mut out = HashSet::new();
    for t in list.iter().filter(|t| t.amount < 0) {
        let from = &places[&t.account];
        let pair = into.get(&-t.amount).into_iter().flatten().filter(|i| {
            let to = &places[&i.account];
            i.account != t.account && !out.contains(i.id.as_str()) && (to.owner == from.owner || (to.shared && from.shared)) && (says(t) || says(i))
        });
        let best = pair.filter_map(|i| Some((rules::days_between(&t.date, &i.date)?.abs(), i))).filter(|(d, _)| *d <= 4).min_by_key(|(d, _)| *d);
        if let Some((_, i)) = best {
            out.insert(t.id.as_str());
            out.insert(i.id.as_str());
        }
    }
    out
}

/// Live bills by id: the names a bank might use for each, and the category its spending has.
fn bills(tx: &Transaction<'_>, household: &str) -> rusqlite::Result<HashMap<String, Bill>> {
    let mut st = tx.prepare(
        "SELECT b.id, b.name, b.biller_name, c.name, b.subcategory FROM bills b LEFT JOIN companies c ON c.id = b.company_id AND c.deleted_utc IS NULL AND c.visibility = 'household'
          WHERE b.household_id = ?1 AND b.deleted_utc IS NULL",
    )?;
    let rows = st.query_map([household], |r| {
        let names = [r.get::<_, Option<String>>(1)?, r.get(2)?, r.get(3)?].into_iter().flatten().collect();
        Ok((r.get(0)?, Bill { names, category: bill_category(&r.get::<_, String>(4)?) }))
    })?;
    rows.collect()
}

/// An unpaid bill one of these names points at, for a transaction of `amount` on `date`.
pub struct Open {
    pub id: String,
    pub name: String,
    names: Vec<String>,
    amount: i128,
    varies: bool,
    due: String,
}

/// Bills with a due date, for [`suggest`]. Every bill is shared, so any member may be told of one.
pub fn open_bills(tx: &Transaction<'_>, st: &State, household: &str) -> rusqlite::Result<Vec<Open>> {
    let names = bills(tx, household)?;
    let rt = st.app.record("bill").expect("bill");
    let ids: Vec<String> = tx
        .prepare("SELECT id FROM bills WHERE household_id = ?1 AND deleted_utc IS NULL AND is_cancelled = 0 AND next_due_date IS NOT NULL ORDER BY next_due_date, id")?
        .query_map([household], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let mut out = vec![];
    for id in ids {
        let Some(b) = homebrew_server::records::load(tx, rt, &id)? else { continue };
        out.push(Open {
            name: b.str("name").unwrap_or("").into(),
            names: names.get(&id).map(|n| n.names.clone()).unwrap_or_default(),
            amount: rules::amount_due(&b.fields),
            varies: b.fields.get("credit_card_details").is_some_and(serde_json::Value::is_object),
            due: b.str("next_due_date").unwrap_or("").into(),
            id,
        });
    }
    Ok(out)
}

/// The bill this looks like a payment of: its name, an amount within a tenth (a card's can be
/// anything), and within ten days of when it is due.
pub fn suggest<'b>(open: &'b [Open], date: &str, amount: i128, words: &str) -> Option<&'b Open> {
    if amount >= 0 {
        return None;
    }
    let words = words.to_lowercase();
    open.iter().find(|b| {
        let near = shift_days(&b.due, -10).is_some_and(|d| d.as_str() <= date) && shift_days(&b.due, 10).is_some_and(|d| date <= d.as_str());
        near && (b.varies || (b.amount + amount).abs() * 10 <= b.amount) && names_match(&b.names, &words)
    })
}

/// A payment of this bill that no transaction stands for yet, for the same amount and week.
pub fn loose_payment(tx: &Transaction<'_>, bill: &str, date: &str, amount: i128) -> rusqlite::Result<Option<String>> {
    let rows: Vec<(String, String, String)> = tx
        .prepare(
            "SELECT p.id, p.paid_date, p.amount FROM bill_payments p WHERE p.bill_id = ?1 AND p.deleted_utc IS NULL
               AND NOT EXISTS (SELECT 1 FROM bank_transactions t WHERE t.payment_id = p.id) ORDER BY p.paid_date DESC, p.id",
        )?
        .query_map([bill], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    Ok(rows.into_iter().find(|(_, d, a)| money(a) == Some(amount) && rules::days_between(d, date).is_some_and(|n| n.abs() <= 7)).map(|r| r.0))
}

/// The batch an agent's work goes in: one per key, until it has been quiet for an hour.
pub fn batch(tx: &Transaction<'_>, st: &State, household: &str, user: &str, by: &str) -> rusqlite::Result<String> {
    let now = st.now();
    let recent = fmt_utc(st.clock.now() - time::Duration::hours(1));
    let open: Option<String> = tx
        .query_row(
            "SELECT id FROM category_batches WHERE household_id = ?1 AND user_id = ?2 AND made_by = ?3 AND last_utc > ?4 ORDER BY last_utc DESC LIMIT 1",
            [household, user, by, &recent],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = open {
        tx.execute("UPDATE category_batches SET last_utc = ?2 WHERE id = ?1", [&id, &now])?;
        return Ok(id);
    }
    let id = homebrew_server::util::new_id();
    tx.execute("INSERT INTO category_batches (id, household_id, user_id, made_by, created_utc, last_utc) VALUES (?1, ?2, ?3, ?4, ?5, ?5)", [&id, household, user, by, &now])?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_merchant_reads_the_same_each_time() {
        for (payee, description, want) in [
            ("", "SQ *BLUE BOTTLE COFFEE OAKLAND CA", "blue bottle coffee oakland"),
            ("", "POS DEBIT 10/03 STARBUCKS #1234", "starbucks"),
            ("", "TST* Noodle House 555-123-4567 NY", "noodle house"),
            ("Corner Market", "CORNERMKT 0021", "corner market"),
            ("", "AMZN Mktp US*2K4LL01Z3", "amzn mktp us"),
            ("", "PAYPAL *SPOTIFY", "spotify"),
            ("", "Trader Joe's #552", "trader joes"),
            ("", "7-ELEVEN 33412", "7-eleven"),
            ("", "POSTMATES", "postmates"),
            ("", "ACHIEVE CARD", "achieve card"),
            ("", "CHECK 1042", "check"),
            ("", "123456", "123456"),
            ("", "", ""),
        ] {
            assert_eq!(merchant(payee, description), want, "{payee} {description}");
        }
    }

    #[test]
    fn a_bill_is_known_by_its_telling_words() {
        let names = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(names_match(&names(&["Electric", "Duke Energy"]), "duke-energy web pymt"));
        assert!(!names_match(&names(&["Electric", "Reliant Energy"]), "duke energy web pymt"));
        assert!(!names_match(&names(&["Credit card payment"]), "chase credit card payment"));
    }
}
