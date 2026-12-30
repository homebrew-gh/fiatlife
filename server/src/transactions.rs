//! Bank transactions as SimpleFIN reports them, and how each gets its category (SCHEMA §2.18).
//!
//! Rows are the server's: they aren't records, have no card and never appear in the feed. Who may
//! see one is whoever may see its account, each time it is read. A category comes from the first of
//! these that has one: a person's own choice, a merchant rule, an agent, then what FiatLife can tell
//! by itself (transfers, bills already paid, pay). Only the first and third are kept as chosen;
//! the rest are worked out again by [`settle`].

use std::collections::{HashMap, HashSet};

use rusqlite::{params, OptionalExtension, Transaction};

use homebrew_server::accounts::Household;
use homebrew_server::auth::Caller;
use homebrew_server::clock::{fmt_utc, parse_utc};
use homebrew_server::records::{self, Record};
use homebrew_server::{ApiError, ApiResult, State};

use crate::routes::pay;
use crate::rules::{self, fmt_money, money, UNIT};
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
    auto: bool,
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
/// Banks run words together ("DISNEYPLUS"), so a longer word may also begin one of theirs.
pub fn names_match(names: &[String], words: &str) -> bool {
    const PLAIN: &[&str] = &[
        "bill", "bills", "payment", "card", "cards", "credit", "bank", "insurance", "loan", "service", "services", "monthly", "electric", "electricity", "water", "internet", "phone", "mobile", "mortgage",
        "rent", "home", "energy", "company", "auto", "city", "county", "student", "trash", "sewer", "house", "online", "subscription", "membership",
    ];
    let seen: HashSet<&str> = words.split(|c: char| !c.is_alphanumeric()).collect();
    names.iter().any(|n| n.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| w.len() >= 3 && !PLAIN.contains(&w) && (seen.contains(w) || (w.chars().count() >= 5 && seen.iter().any(|s| s.starts_with(w))))))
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
        .prepare("SELECT id, account_id, date, amount, merchant, description || ' ' || payee || ' ' || memo, category, source, rule_id, bill_id, payment_id, not_a_bill, bill_auto FROM bank_transactions WHERE household_id = ?1 ORDER BY date, id")?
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
                auto: r.get(12)?,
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
    let learned = learned(tx, household)?;
    let payments: Vec<Payment> = tx
        .prepare("SELECT id, bill_id, paid_date, amount FROM bill_payments WHERE household_id = ?1 AND deleted_utc IS NULL ORDER BY paid_date, id")?
        .query_map([household], |r| Ok(Payment { id: r.get(0)?, bill: r.get(1)?, date: r.get(2)?, amount: money(&r.get::<_, String>(3)?).unwrap_or(0) }))?
        .collect::<Result<_, _>>()?;
    let mut pay: Vec<(String, String, i128)> = tx
        .prepare("SELECT owner_user_id, pay_date, net_pay FROM paychecks WHERE household_id = ?1 AND deleted_utc IS NULL")?
        .query_map([household], |r| Ok((r.get(0)?, r.get(1)?, money(&r.get::<_, String>(2)?).unwrap_or(0))))?
        .collect::<Result<_, _>>()?;
    // A split paycheck reaches each account as its own part.
    let parts: Vec<(String, String, f64)> = tx
        .prepare(
            "SELECT p.owner_user_id, p.pay_date, CAST(json_extract(d.value, '$.amount') AS REAL) FROM paychecks p, json_each(p.deposits_json) d
             WHERE p.household_id = ?1 AND p.deleted_utc IS NULL AND json_valid(p.deposits_json) AND d.type = 'object' AND json_extract(d.value, '$.amount') > 0",
        )?
        .query_map([household], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    pay.extend(parts.into_iter().filter_map(|(who, day, amount)| Some((who, day, money(&format!("{amount:.2}"))?))));

    let moved = transfers(&list, &places);
    let live: HashSet<&str> = payments.iter().map(|p| p.id.as_str()).collect();
    let mut used: HashSet<String> = list.iter().filter_map(|t| t.payment.clone()).filter(|p| live.contains(p.as_str())).collect();
    for t in &list {
        let place = &places[&t.account];
        // The payment was removed, or its bill was: it is a plain transaction again.
        let kept = t.payment.as_deref().is_some_and(|p| live.contains(p)) && t.bill.as_deref().is_some_and(|b| bills.contains_key(b));
        let (mut bill, mut payment) = if kept { (t.bill.clone(), t.payment.clone()) } else { (None, None) };
        // Someone removed a payment the server made: it isn't made again.
        let refused = !kept && t.auto && t.bill.as_deref().is_some_and(|b| bills.contains_key(b));
        if !kept && !t.not_a_bill && !refused && t.amount < 0 {
            let found = payments.iter().find(|p| {
                p.amount == -t.amount && !used.contains(&p.id) && rules::days_between(&p.date, &t.date).is_some_and(|d| d.abs() <= 5) && bills.get(&p.bill).is_some_and(|b| names_match(&b.names, &t.words) || known(&learned, &p.bill, &t.merchant, &place.owner, place.shared).is_some())
            });
            if let Some(p) = found {
                used.insert(p.id.clone());
                (bill, payment) = (Some(p.bill.clone()), Some(p.id.clone()));
            }
        }
        if (&bill, &payment) != (&t.bill, &t.payment) {
            tx.execute(
                "UPDATE bank_transactions SET bill_id = ?2, payment_id = ?3, not_a_bill = max(not_a_bill, ?4), bill_auto = 0, payment_made = 0, paid_before = NULL, price_kept = 0 WHERE id = ?1",
                params![t.id, bill, payment, refused],
            )?;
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

/// What a yes taught: charges from this merchant pay this bill.
pub struct Learned {
    bill: String,
    merchant: String,
    owner: String,
    /// Whether they mark it paid, or are only offered: someone took one back.
    auto: bool,
    /// The day of the charge it was learned from. Only later ones are marked.
    since: String,
}

fn learned(tx: &Transaction<'_>, household: &str) -> rusqlite::Result<Vec<Learned>> {
    tx.prepare("SELECT bill_id, merchant, owner_user_id, auto, since FROM bill_merchants WHERE household_id = ?1 ORDER BY auto DESC, bill_id, merchant, owner_user_id")?
        .query_map([household], |r| Ok(Learned { bill: r.get(0)?, merchant: r.get(1)?, owner: r.get(2)?, auto: r.get(3)?, since: r.get(4)? }))?
        .collect()
}

/// What is known of this merchant for a bill, on an account of `owner`. As with merchant rules,
/// what one person taught reaches another's shared accounts only.
fn known<'l>(learned: &'l [Learned], bill: &str, merchant: &str, owner: &str, shared: bool) -> Option<&'l Learned> {
    learned.iter().find(|l| l.bill == bill && l.merchant == merchant && (shared || l.owner == owner))
}

/// Names that stand for many payees teach nothing about the next charge.
fn many_payees(merchant: &str) -> bool {
    const MANY: &[&str] = &["check", "zelle", "venmo", "cash app", "paypal", "atm", "withdrawal", "deposit", "transfer", "online", "ach"];
    merchant.is_empty() || MANY.iter().any(|m| merchant.strip_prefix(m).is_some_and(|r| !r.starts_with(|c: char| c.is_alphanumeric())))
}

/// Remember that this merchant's charges pay this bill, from the day of this one on.
pub fn learn(tx: &Transaction<'_>, household: &str, user: &str, bill: &str, merchant: &str, date: &str) -> rusqlite::Result<()> {
    if many_payees(merchant) {
        return Ok(());
    }
    tx.execute(
        "INSERT INTO bill_merchants (bill_id, merchant, household_id, owner_user_id, auto, since) VALUES (?1, ?2, ?3, ?4, 1, ?5)
         ON CONFLICT(bill_id, merchant, owner_user_id) DO UPDATE SET auto = 1, since = max(since, excluded.since)",
        params![bill, merchant, household, user, date],
    )?;
    Ok(())
}

/// A bill a charge could pay.
struct Open {
    id: String,
    name: String,
    names: Vec<String>,
    amount: i128,
    /// A card's payment, which can be any amount. Never marked paid without asking.
    varies: bool,
    /// The same each time, so another amount is a new price.
    steady: bool,
    fields: serde_json::Map<String, serde_json::Value>,
    due: String,
    /// The days it was paid.
    paid: Vec<String>,
    /// The newest payment.
    latest: Option<String>,
    /// Prices a person said not to keep.
    kept: Vec<i128>,
    /// What its statements say: the due date each is for, and the amount.
    statements: Vec<(String, i128)>,
}

/// Bills with a due date and what is known of their merchants. Every bill is shared, so any member
/// may be told of one.
pub struct Bills {
    open: Vec<Open>,
    learned: Vec<Learned>,
}

/// A charge, as far as finding its bill goes.
pub struct Charge<'a> {
    pub date: &'a str,
    pub amount: i128,
    pub merchant: &'a str,
    pub words: &'a str,
    pub owner: &'a str,
    pub shared: bool,
}

/// One bill a charge could pay, for which due date.
struct Fit<'b> {
    bill: &'b Open,
    known: Option<&'b Learned>,
    due: String,
    /// What it should come to: its statement's amount, else the bill's.
    amount: i128,
    /// The charge is for about that.
    close: bool,
}

/// What to ask about a charge: the likeliest bill, and the others it could be.
pub struct Guess<'b> {
    pub id: &'b str,
    pub name: &'b str,
    pub amount: i128,
    pub others: Vec<(&'b str, &'b str)>,
}

pub fn open_bills(tx: &Transaction<'_>, st: &State, household: &str) -> rusqlite::Result<Bills> {
    let names = bills(tx, household)?;
    let rt = st.app.record("bill").expect("bill");
    let ids: Vec<String> = tx
        .prepare("SELECT id FROM bills WHERE household_id = ?1 AND deleted_utc IS NULL AND is_cancelled = 0 AND next_due_date IS NOT NULL ORDER BY next_due_date, id")?
        .query_map([household], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let mut paid: HashMap<String, Vec<(String, String)>> = HashMap::new();
    let mut rows = tx.prepare("SELECT bill_id, paid_date, id FROM bill_payments WHERE household_id = ?1 AND deleted_utc IS NULL ORDER BY paid_date, created_utc, id")?;
    for r in rows.query_map([household], |r| Ok((r.get::<_, String>(0)?, r.get(1)?, r.get(2)?)))? {
        let (bill, date, id) = r?;
        paid.entry(bill).or_default().push((date, id));
    }
    let mut kept: HashMap<String, Vec<i128>> = HashMap::new();
    let mut rows = tx.prepare("SELECT bill_id, amount FROM bank_transactions WHERE household_id = ?1 AND price_kept = 1 AND bill_id IS NOT NULL")?;
    for r in rows.query_map([household], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (bill, amount) = r?;
        kept.entry(bill).or_default().push(-money(&amount).unwrap_or(0));
    }
    let mut statements: HashMap<String, Vec<(String, i128)>> = HashMap::new();
    let mut rows = tx.prepare("SELECT bill_id, due_date, amount FROM bill_statements WHERE household_id = ?1 AND deleted_utc IS NULL ORDER BY due_date DESC")?;
    for r in rows.query_map([household], |r| Ok((r.get::<_, String>(0)?, r.get(1)?, r.get::<_, String>(2)?)))? {
        let (bill, due, amount) = r?;
        statements.entry(bill).or_default().push((due, money(&amount).unwrap_or(0)));
    }
    let mut open = vec![];
    for id in ids {
        let Some(b) = records::load(tx, rt, &id)? else { continue };
        let mine = paid.remove(&id).unwrap_or_default();
        let statements = statements.remove(&id).unwrap_or_default();
        let varies = rules::is_credit(&b.fields);
        let usage = matches!(b.str("subcategory"), Some("ELECTRIC" | "GAS_HEATING" | "WATER_SEWER" | "TRASH" | "GAS_FUEL" | "GROCERIES" | "MEDICAL" | "CREDIT_CARD"));
        open.push(Open {
            name: b.str("name").unwrap_or("").into(),
            names: names.get(&id).map(|n| n.names.clone()).unwrap_or_default(),
            amount: rules::amount_due(&b.fields),
            varies,
            steady: !varies && !usage && statements.is_empty(),
            due: b.str("next_due_date").unwrap_or("").into(),
            latest: mine.last().map(|p| p.1.clone()),
            paid: mine.into_iter().map(|p| p.0).chain(b.str("last_paid_date").map(str::to_string)).collect(),
            kept: kept.remove(&id).unwrap_or_default(),
            statements,
            fields: b.fields,
            id,
        });
    }
    Ok(Bills { open, learned: learned(tx, household)? })
}

impl Bills {
    /// The bills this charge could pay: its merchant is known to, or it has the bill's name and
    /// about its amount (a tenth either way; a card's can be anything). It is near a due date that
    /// has no payment yet: within ten days, or for a known merchant anywhere nearest to it.
    fn fits(&self, t: &Charge<'_>) -> Vec<Fit<'_>> {
        if t.amount >= 0 {
            return vec![];
        }
        let words = t.words.to_lowercase();
        let mut out: Vec<Fit<'_>> = self
            .open
            .iter()
            .filter_map(|b| {
                let known = known(&self.learned, &b.id, t.merchant, t.owner, t.shared);
                let (mut due, gap) = rules::nearest_due(&b.fields, &b.due, t.date)?;
                let away = rules::days_between(&due, t.date)?.abs();
                let half = gap.map(|g| (g + 1) / 2);
                let reach = match (known, half) {
                    (Some(_), Some(h)) => h,
                    (_, h) => h.unwrap_or(10).min(10),
                };
                if away > reach || b.settled(&due) {
                    due = b.early(t)?;
                }
                let amount = b.amount_for(&due);
                let close = b.varies || (amount + t.amount).abs() * 10 <= amount;
                if known.is_none() && !(close && names_match(&b.names, &words)) {
                    return None;
                }
                Some(Fit { bill: b, known, due, amount, close })
            })
            .collect();
        // Bills whose price is right come before a known merchant's at some other price.
        if out.iter().any(|f| f.close) {
            out.retain(|f| f.close);
        }
        out.sort_by_key(|f| (f.known.is_none(), (f.amount + t.amount).abs()));
        out
    }

    /// What to ask a person about this charge, if anything.
    pub fn guess(&self, t: &Charge<'_>) -> Option<Guess<'_>> {
        let fits = self.fits(t);
        let first = fits.first()?;
        Some(Guess { id: &first.bill.id, name: &first.bill.name, amount: first.amount, others: fits[1..].iter().map(|f| (f.bill.id.as_str(), f.bill.name.as_str())).collect() })
    }

    /// The price a bill has here, when its newest payment says it is another now.
    pub fn old_price(&self, bill: &str, payment: &str, paid: i128) -> Option<i128> {
        let b = self.open.iter().find(|b| b.id == bill)?;
        (b.steady && b.latest.as_deref() == Some(payment) && b.amount != paid && !b.kept.contains(&paid)).then_some(b.amount)
    }

    /// Whether later charges like this one mark this bill paid by themselves.
    pub fn marks(&self, bill: &str, t: &Charge<'_>) -> bool {
        known(&self.learned, bill, t.merchant, t.owner, t.shared).is_some_and(|l| l.auto) && self.open.iter().any(|b| b.id == bill && !b.varies)
    }

    /// The due date of this bill that a charge on `date` is for.
    pub fn due(&self, bill: &str, date: &str) -> Option<String> {
        let b = self.open.iter().find(|b| b.id == bill)?;
        rules::nearest_due(&b.fields, &b.due, date).map(|d| d.0)
    }
}

impl Open {
    /// What it should come to for a due date: that date's statement says, else the bill does. A
    /// statement's own date can be some days from where the bill's schedule puts it.
    fn amount_for(&self, due: &str) -> i128 {
        self.statements.iter().find(|(d, _)| rules::nearest_due(&self.fields, &self.due, d).is_some_and(|(n, _)| n == due)).map_or(self.amount, |s| s.1)
    }

    /// The due date of a statement not paid yet that this charge pays early: it is for just its amount.
    fn early(&self, t: &Charge<'_>) -> Option<String> {
        self.statements.iter().filter(|(d, a)| *a == -t.amount && rules::pays_early(&self.fields, d, t.date)).find_map(|(d, _)| rules::nearest_due(&self.fields, &self.due, d).map(|n| n.0).filter(|n| !self.settled(n)))
    }

    /// Whether the due date has a payment: one nearer to it than to any other.
    fn settled(&self, due: &str) -> bool {
        self.paid.iter().any(|p| rules::nearest_due(&self.fields, &self.due, p).is_some_and(|(d, _)| d == due))
    }
}

/// Mark bills paid from charges like ones a person has said yes to. Only when nothing is in doubt:
/// the charge is final and later than the one it was learned from, its amount is within a tenth,
/// no other bill fits it, and no other charge fits that bill. Everything else is left to ask about.
/// How many were marked; [`settle`] gives them their category.
pub fn mark_paid(tx: &Transaction<'_>, st: &State, caller: &Caller, h: &Household, places: &HashMap<String, Record>, from: &str) -> ApiResult<usize> {
    struct Row {
        id: String,
        account: String,
        date: String,
        amount: String,
        merchant: String,
        words: String,
        pending: bool,
    }
    if !h.role.writes() || !learned(tx, &h.id)?.iter().any(|l| l.auto) {
        return Ok(0);
    }
    let mut rows: Vec<Row> = tx
        .prepare(
            "SELECT id, account_id, date, amount, merchant, description || ' ' || payee || ' ' || memo, pending FROM bank_transactions
              WHERE household_id = ?1 AND date >= ?2 AND bill_id IS NULL AND not_a_bill = 0 AND amount LIKE '-%' ORDER BY date, id",
        )?
        .query_map([&h.id, from], |r| Ok(Row { id: r.get(0)?, account: r.get(1)?, date: r.get(2)?, amount: r.get(3)?, merchant: r.get(4)?, words: r.get(5)?, pending: r.get(6)? }))?
        .collect::<Result<_, _>>()?;
    rows.retain(|r| places.contains_key(&r.account));
    let mut n = 0;
    loop {
        let bills = open_bills(tx, st, &h.id)?;
        let fits: Vec<Vec<Fit<'_>>> = rows
            .iter()
            .map(|r| {
                let p = &places[&r.account];
                bills.fits(&Charge { date: &r.date, amount: money(&r.amount).unwrap_or(0), merchant: &r.merchant, words: &r.words, owner: &p.owner_user_id, shared: p.visibility == "household" })
            })
            .collect();
        let sure = fits.iter().enumerate().find_map(|(i, f)| {
            let [f] = f.as_slice() else { return None };
            let taught = f.known.filter(|k| k.auto && rows[i].date > k.since)?;
            let alone = !fits.iter().enumerate().any(|(j, o)| j != i && o.iter().any(|o| o.close && o.bill.id == f.bill.id && o.due == f.due));
            (f.close && !f.bill.varies && !rows[i].pending && alone).then(|| (i, taught.bill.clone(), f.due.clone()))
        });
        let Some((i, bill, due)) = sure else { return Ok(n) };
        let row = rows.remove(i);
        let bill = records::load(tx, st.app.record("bill").expect("bill"), &bill)?.ok_or(ApiError::NotFound)?;
        tie(tx, st, caller, h, &row.id, &row.date, money(&row.amount).unwrap_or(0), &bill, Some(&due), true)?;
        n += 1;
    }
}

/// This charge paid this bill: join it to a payment already recorded for it, or record one.
#[allow(clippy::too_many_arguments)]
pub fn tie(tx: &Transaction<'_>, st: &State, caller: &Caller, h: &Household, id: &str, date: &str, amount: i128, bill: &Record, due: Option<&str>, auto: bool) -> ApiResult<()> {
    let (payment, made) = match loose_payment(tx, &bill.id, date, -amount)? {
        Some(p) => (p, false),
        None => (pay(tx, st, caller, h, bill, date, &fmt_money(-amount), bill.version, due)?, true),
    };
    tx.execute(
        "UPDATE bank_transactions SET bill_id = ?2, payment_id = ?3, not_a_bill = 0, bill_auto = ?4, payment_made = ?5, paid_before = ?6, price_kept = 0 WHERE id = ?1",
        params![id, bill.id, payment, auto, made, bill.str("last_paid_date").filter(|_| made)],
    )?;
    Ok(())
}

/// This charge didn't pay the bill it is tied to. A payment recorded because of it goes, and the
/// bill is due again; one recorded by hand stays. Charges like it are asked about from now on.
pub fn untie(tx: &Transaction<'_>, st: &State, caller: &Caller, h: &Household, id: &str) -> ApiResult<()> {
    type Row = (Option<String>, Option<String>, bool, Option<String>, String);
    let (bill, payment, made, before, merchant): Row =
        tx.query_row("SELECT bill_id, payment_id, payment_made, paid_before, merchant FROM bank_transactions WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?;
    let Some(bill) = bill else { return Ok(()) };
    tx.execute("UPDATE bill_merchants SET auto = 0 WHERE bill_id = ?1 AND merchant = ?2", [&bill, &merchant])?;
    let clear = "UPDATE bank_transactions SET bill_id = NULL, payment_id = NULL, bill_auto = 0, payment_made = 0, paid_before = NULL, price_kept = 0 WHERE id = ?1";
    tx.execute(clear, [id])?;
    let (rt, prt) = (st.app.record("bill").expect("bill"), st.app.record("bill_payment").expect("bill_payment"));
    let live = |r: Option<Record>| r.filter(|r| r.deleted_utc.is_none());
    let (Some(p), Some(b)) = (live(payment.filter(|_| made).map(|p| records::load(tx, prt, &p)).transpose()?.flatten()), live(records::load(tx, rt, &bill)?)) else { return Ok(()) };
    let date = p.str("paid_date").unwrap_or("").to_string();
    let due = rules::nearest_due(&b.fields, b.str("next_due_date").unwrap_or(""), &date).map(|d| d.0);
    // Whoever may say it paid may say it didn't, so this isn't held to who may delete the bill's
    // other payments. The feed carries it as any other removal.
    let seq = homebrew_server::db::next_change_seq(tx)?;
    tx.execute("UPDATE bill_payments SET deleted_utc = ?2, change_seq = ?3, updated_by = ?4 WHERE id = ?1 AND deleted_utc IS NULL", params![p.id, st.now(), seq, caller.provenance()])?;
    let last: Option<String> = tx.query_row("SELECT max(paid_date) FROM bill_payments WHERE bill_id = ?1 AND deleted_utc IS NULL", [&bill], |r| r.get(0))?;
    if last.as_deref() > Some(date.as_str()) {
        crate::types::recompute_due(tx, st, &bill)?;
        return Ok(());
    }
    let last = last.max(before);
    // An earlier payment moves the due date on once its period ends (SCHEMA §6.1), which would hide
    // that this one is unpaid. The payments themselves still say when it was last paid.
    let last = if b.str("renewal_date").is_none() && due.as_deref().is_some_and(|d| d <= st.today().as_str()) { None } else { last };
    // A bill that waits on a statement is due for it again.
    let waits = match b.str("renewal_date") {
        Some(d) => crate::statements::exists(tx, &bill, d)?,
        None => false,
    };
    let edit = serde_json::json!({"is_paid": last.is_some() && !waits, "last_paid_date": last}).as_object().cloned().unwrap_or_default();
    records::edit(tx, st, caller, h, rt, &b, edit, b.version)?;
    Ok(())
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
    fn a_name_for_many_payees_teaches_nothing() {
        for m in ["check", "zelle to sam", "paypal", ""] {
            assert!(many_payees(m), "{m}");
        }
        for m in ["netflix.com", "checkers", "achieve card"] {
            assert!(!many_payees(m), "{m}");
        }
    }

    #[test]
    fn a_bill_is_known_by_its_telling_words() {
        let names = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(names_match(&names(&["Electric", "Duke Energy"]), "duke-energy web pymt"));
        assert!(names_match(&names(&["Disney+"]), "disneyplus 888-905-7888"));
        assert!(!names_match(&names(&["Max"]), "maxwell shoes"));
        assert!(!names_match(&names(&["Electric", "Reliant Energy"]), "duke energy web pymt"));
        assert!(!names_match(&names(&["Credit card payment"]), "chase credit card payment"));
    }
}
