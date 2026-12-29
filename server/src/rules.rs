//! FiatLife's own computations: bill due dates (SCHEMA §6.1), net worth (§3.2) and exact money
//! (§1.2). Pure functions, so `check` and the tests use exactly what writes use.

use serde_json::{json, Map, Value};
use time::{Date, Duration, Month};

// ---- Dates ----

pub fn parse_date(s: &str) -> Option<Date> {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' || !s.is_ascii() {
        return None;
    }
    Date::from_calendar_date(s[0..4].parse().ok()?, Month::try_from(s[5..7].parse::<u8>().ok()?).ok()?, s[8..10].parse().ok()?).ok()
}

pub fn fmt_date(d: Date) -> String {
    format!("{:04}-{:02}-{:02}", d.year(), u8::from(d.month()), d.day())
}

pub fn days_between(from: &str, to: &str) -> Option<i64> {
    Some((parse_date(to)? - parse_date(from)?).whole_days())
}

pub fn shift_days(d: &str, n: i64) -> Option<String> {
    parse_date(d)?.checked_add(Duration::days(n)).map(fmt_date)
}

/// `day` of the month `months` after `d`'s, or that month's last day when it is shorter.
fn month_day(d: Date, months: i64, day: u8) -> Option<Date> {
    let total = d.year() as i64 * 12 + (u8::from(d.month()) as i64 - 1) + months;
    let y: i32 = total.div_euclid(12).try_into().ok()?;
    let m = Month::try_from((total.rem_euclid(12) + 1) as u8).ok()?;
    if !(1..=9999).contains(&y) {
        return None;
    }
    Date::from_calendar_date(y, m, day.clamp(1, m.length(y))).ok()
}

// ---- Bill due dates ----

#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Day,
    Week,
    Month,
    Year,
}

fn text<'a>(m: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    m.get(k).and_then(Value::as_str)
}
fn flag(m: &Map<String, Value>, k: &str, default: bool) -> bool {
    m.get(k).and_then(Value::as_bool).unwrap_or(default)
}
fn date(m: &Map<String, Value>, k: &str) -> Option<Date> {
    text(m, k).and_then(parse_date)
}

fn recurrence(b: &Map<String, Value>) -> (Unit, i64) {
    let unit = match text(b, "recurrence_unit") {
        Some("DAY") => Unit::Day,
        Some("WEEK") => Unit::Week,
        Some("MONTH") => Unit::Month,
        Some("YEAR") => Unit::Year,
        _ => {
            return match text(b, "frequency").unwrap_or("MONTHLY") {
                "WEEKLY" => (Unit::Week, 1),
                "BIWEEKLY" => (Unit::Week, 2),
                "BIMONTHLY" => (Unit::Month, 2),
                "QUARTERLY" => (Unit::Month, 3),
                "SEMIANNUALLY" => (Unit::Month, 6),
                "ANNUALLY" => (Unit::Year, 1),
                _ => (Unit::Month, 1),
            }
        }
    };
    (unit, b.get("recurrence_interval_count").and_then(Value::as_i64).unwrap_or(1).max(1))
}

/// `d` plus `n` units; months and years land on the due day.
fn step(d: Date, unit: Unit, n: i64, day: u8) -> Option<Date> {
    match unit {
        Unit::Day => d.checked_add(Duration::days(n)),
        Unit::Week => d.checked_add(Duration::weeks(n)),
        Unit::Month => month_day(d, n, day),
        Unit::Year => month_day(d, n.checked_mul(12)?, day),
    }
}

fn on_due_day(d: Date, unit: Unit, day: u8) -> Option<Date> {
    match unit {
        Unit::Month | Unit::Year => month_day(d, 0, day),
        _ => Some(d),
    }
}

/// Whether the bill is a credit card's or a loan's payment.
pub fn is_credit(b: &Map<String, Value>) -> bool {
    let set = |k: &str| b.get(k).is_some_and(|v| !v.is_null());
    set("credit_card_details") || set("credit_account_id")
}

/// The first due day on or after the day a bill was added: where a bill with no start date counts
/// from when its day alone doesn't say which week or month it falls in (SCHEMA §6.1).
fn first_due(day: u8, added: &str) -> Option<Date> {
    let added = parse_date(added)?;
    let this = month_day(added, 0, day)?;
    if this >= added { Some(this) } else { month_day(added, 1, day) }
}

/// Months between the due dates of a bill due every 2, 3 or 6 months.
fn months(frequency: &str) -> Option<i64> {
    match frequency {
        "BIMONTHLY" => Some(2),
        "QUARTERLY" => Some(3),
        "SEMIANNUALLY" => Some(6),
        _ => None,
    }
}

/// The next date after today, when nothing has been paid.
fn from_frequency(b: &Map<String, Value>, day: u8, added: &str, today: Date) -> Option<Date> {
    let (unit, n) = recurrence(b);
    if let Some(start) = date(b, "initial_purchase_date") {
        // The start is where counting begins, not a due date: the first is one full period later.
        let mut next = step(on_due_day(start, unit, day)?, unit, n, day)?;
        while next <= today {
            next = step(next, unit, n, day)?;
        }
        return Some(next);
    }
    let frequency = text(b, "frequency").unwrap_or("MONTHLY");
    match frequency {
        "ANNUALLY" => {
            let jan = Date::from_calendar_date(today.year(), Month::January, day).ok()?;
            if jan > today {
                Some(jan)
            } else {
                month_day(jan, 12, day)
            }
        }
        "WEEKLY" | "BIWEEKLY" => {
            let first = first_due(day, added)?;
            let period = if frequency == "WEEKLY" { 7 } else { 14 };
            let past = (today - first).whole_days();
            let k = if past < 0 { 0 } else { past / period + 1 };
            first.checked_add(Duration::days(k * period))
        }
        _ => {
            let (first, every) = match months(frequency) {
                Some(n) => (first_due(day, added)?, n),
                None => (month_day(today, 0, day)?, 1),
            };
            let mut next = first;
            while next <= today {
                next = month_day(next, every, day)?;
            }
            Some(next)
        }
    }
}

/// SCHEMA §6.1: the next unpaid due date, as today's apps compute it (`nextDueDateMillis`), on
/// calendar dates. `payments` are `(paid_date, amount)`; `added` is the day the bill was entered.
///
/// A due day past a short month's end is that month's last day, and no month is skipped.
pub fn next_due(b: &Map<String, Value>, payments: &[(String, String)], added: &str, today: &str) -> Option<String> {
    due_date(b, payments, added, parse_date(today)?).map(fmt_date)
}

fn due_date(b: &Map<String, Value>, payments: &[(String, String)], added: &str, today: Date) -> Option<Date> {
    let day = b.get("due_day").and_then(Value::as_i64).unwrap_or(1).clamp(1, 31) as u8;
    if !flag(b, "is_recurring", true) {
        return date(b, "renewal_date").or_else(|| date(b, "initial_purchase_date"));
    }
    if is_credit(b) {
        let this = month_day(today, 0, day)?;
        return if this > today { Some(this) } else { month_day(this, 1, day) };
    }
    let (unit, n) = recurrence(b);
    let paid = flag(b, "is_paid", false);
    let last_paid = date(b, "last_paid_date");
    if let Some(renewal) = date(b, "renewal_date") {
        let mut next = renewal;
        if paid {
            let reference = last_paid.unwrap_or(today);
            while next <= reference {
                next = step(next, unit, n, day)?;
            }
        }
        return Some(next);
    }
    let next = from_frequency(b, day, added, today)?;
    let previous = step(next, unit, -n, day)?;
    // With no start date, a bill was never due before the day it was added.
    let counted = date(b, "initial_purchase_date").is_none();
    let existed = !counted || first_due(day, added).is_some_and(|f| previous >= f);
    let current = if previous <= today && existed { previous } else { next };
    // A bill marked paid counts as paid for seven days; after that, or once this period has a
    // payment, the next date shows.
    let reset = last_paid.is_some_and(|p| today - p >= Duration::days(7));
    // A cancelled bill counts as paid.
    let marked = (paid && !reset) || flag(b, "is_cancelled", false);
    let in_history = payments.iter().any(|(d, a)| parse_date(d).is_some_and(|d| d >= previous) && money(a).is_some_and(|a| a > 0));
    Some(if marked || reset || in_history { next } else { current })
}

/// The due date nearest to `date`, counting both ways from the bill's stored one, and the days
/// from it to its neighbour. A one-time bill has no neighbour. The stored date moves on when a
/// period ends, so a charge that arrives on the due day or after it belongs to an earlier one.
pub fn nearest_due(b: &Map<String, Value>, next: &str, date: &str) -> Option<(String, Option<i64>)> {
    let (next, date) = (parse_date(next)?, parse_date(date)?);
    if !flag(b, "is_recurring", true) {
        return Some((fmt_date(next), None));
    }
    let day = b.get("due_day").and_then(Value::as_i64).unwrap_or(1).clamp(1, 31) as u8;
    let (unit, n) = if is_credit(b) { (Unit::Month, 1) } else { recurrence(b) };
    let at = |k: i64| step(next, unit, n.checked_mul(k)?, day);
    let way = if date < next { -1 } else { 1 };
    let (mut k, mut near) = (0, next);
    // Far enough for a daily bill over a year.
    for i in 1..=400 {
        let d = at(way * i)?;
        if (d - date).whole_days().abs() >= (near - date).whole_days().abs() {
            break;
        }
        (k, near) = (way * i, d);
    }
    let gap = (at(k + 1)? - near).whole_days();
    Some((fmt_date(near), Some(gap)))
}

/// Whether a payment on `date` can be an early one for `due`: before it, and after the date before it.
pub fn pays_early(b: &Map<String, Value>, due: &str, date: &str) -> bool {
    let (Some(due), Some(date)) = (parse_date(due), parse_date(date)) else { return false };
    let day = b.get("due_day").and_then(Value::as_i64).unwrap_or(1).clamp(1, 31) as u8;
    let (unit, n) = recurrence(b);
    date < due && (!flag(b, "is_recurring", true) || step(due, unit, -n, day).is_some_and(|before| date > before))
}

/// Whether a due day gives this date in its month.
pub fn falls_on(date: &str, day: i64) -> bool {
    parse_date(date).is_some_and(|d| month_day(d, 0, day.clamp(1, 31) as u8) == Some(d))
}

// ---- Money ----

/// One dollar in the units sums are kept in (10⁻⁸; SCHEMA §1.2 allows 8 places).
pub const UNIT: i128 = 100_000_000;

/// A money amount in units of 10⁻⁸, exact.
pub fn money(s: &str) -> Option<i128> {
    if !homebrew_server::records::valid_money(s) {
        return None;
    }
    let t = s.trim_start_matches('-');
    let (int, frac) = t.split_once('.').unwrap_or((t, ""));
    let v = int.parse::<i128>().ok()? * UNIT + format!("{frac:0<8}").parse::<i128>().ok()?;
    Some(if s.starts_with('-') { -v } else { v })
}

/// Units of 10⁻⁸ with at least two places and no trailing zeros past them.
pub fn fmt_money(v: i128) -> String {
    let a = v.unsigned_abs();
    let mut frac = format!("{:08}", a % UNIT as u128);
    while frac.len() > 2 && frac.ends_with('0') {
        frac.pop();
    }
    format!("{}{}.{frac}", if v < 0 { "-" } else { "" }, a / UNIT as u128)
}

/// `v` times `pct` percent, to the cent. A percentage is a rate, not money (SCHEMA §1.2).
pub fn percent(v: i128, pct: f64) -> i128 {
    to_cents(((v as f64) * pct / 100.0).round() as i128)
}

pub fn to_cents(v: i128) -> i128 {
    let c = UNIT / 100;
    (v + v.signum() * c / 2) / c * c
}

/// For people: `$1,234.56`.
pub fn dollars(v: i128) -> String {
    let cents = to_cents(v).unsigned_abs() / (UNIT as u128 / 100);
    let int = (cents / 100).to_string();
    let mut out = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    format!("{}${out}.{:02}", if v < 0 && cents > 0 { "-" } else { "" }, cents % 100)
}

/// A bill's minimum or full amount (`effectiveAmountDue`), before coverage.
pub fn amount_due(b: &Map<String, Value>) -> i128 {
    if let Some(c) = b.get("credit_card_details").and_then(Value::as_object) {
        // Today's embedded card, kept as sent: its figures are JSON numbers.
        let n = |k: &str, d: f64| c.get(k).and_then(Value::as_f64).unwrap_or(d);
        let as_money = |x: f64| to_cents((x * UNIT as f64).round() as i128).max(0);
        let (balance, value) = (n("currentBalance", 0.0), n("minimumPaymentValue", 2.0));
        return match c.get("minimumPaymentType").and_then(Value::as_str) {
            Some("FIXED") => as_money(value),
            Some("FULL_BALANCE") => as_money(balance),
            _ => as_money(balance * value / 100.0),
        };
    }
    text(b, "amount").and_then(money).unwrap_or(0)
}

/// What the household carries of a bill: its amount less what someone else covers (SCHEMA §1.6).
pub fn carried(b: &Map<String, Value>) -> i128 {
    let full = amount_due(b);
    match text(b, "coverage") {
        Some("full") => 0,
        Some("partial") => (full - text(b, "covered_amount").and_then(money).unwrap_or(0)).max(0),
        _ => full,
    }
}

/// A card's or loan's minimum payment (`minimumDue`).
pub fn minimum_due(a: &Map<String, Value>) -> i128 {
    let balance = text(a, "current_balance").and_then(money).unwrap_or(0);
    let value = a.get("minimum_payment_value").and_then(Value::as_f64).unwrap_or(0.0);
    match text(a, "minimum_payment_type") {
        Some("FIXED") => to_cents((value * UNIT as f64).round() as i128).max(0),
        Some("FULL_BALANCE") => balance.max(0),
        _ => percent(balance, value).max(0),
    }
}

/// The next `due_day` of a card or loan, today included.
pub fn account_due(due_day: i64, today: &str) -> Option<String> {
    let today = parse_date(today)?;
    let day = due_day.clamp(1, 31) as u8;
    let this = month_day(today, 0, day)?;
    if this >= today { Some(this) } else { month_day(this, 1, day) }.map(fmt_date)
}

// ---- Net worth ----

/// Running net-worth sums, the same as `netWorth.ts` and Android's `computeNetWorth`.
#[derive(Debug, Clone, Default)]
pub struct NetWorth {
    bank_cash: i128,
    physical: i128,
    invested: i128,
    sats: i128,
    home: i128,
    mortgage: i128,
    debt: i128,
}

impl NetWorth {
    /// Count one record; other types change nothing.
    pub fn add(&mut self, rtype: &str, f: &Map<String, Value>) {
        let m = |k: &str| text(f, k).and_then(money).unwrap_or(0);
        match rtype {
            "bank_account" => match text(f, "account_type") {
                Some("RETIREMENT" | "INVESTMENT") => self.invested += m("balance"),
                _ => self.bank_cash += m("balance"),
            },
            "cash_holding" => self.physical += m("amount"),
            "btc_wallet" => self.sats += f.get("sats").and_then(Value::as_i64).unwrap_or(0) as i128,
            "credit_account" => {
                let (balance, price) = (m("current_balance"), m("home_price"));
                self.debt += balance;
                if text(f, "account_type") == Some("MORTGAGE") && price > 0 {
                    self.home += price;
                    self.mortgage += balance.max(0);
                }
            }
            _ => {}
        }
    }

    /// The API's figures. `bitcoin_usd` is null while there are sats and no price.
    pub fn to_json(&self, usd_per_btc: Option<&str>) -> Map<String, Value> {
        let btc = match usd_per_btc.and_then(money) {
            Some(p) => Some(to_cents((self.sats * p + UNIT / 2) / UNIT)),
            None if self.sats == 0 => Some(0),
            None => None,
        };
        let cash = self.bank_cash + self.physical;
        let assets = cash + self.invested + btc.unwrap_or(0) + self.home;
        let mut m = Map::new();
        for (k, v) in [
            ("cash", Some(cash)),
            ("physical_cash", Some(self.physical)),
            ("invested", Some(self.invested)),
            ("bitcoin_usd", btc),
            ("home_value", Some(self.home)),
            ("mortgage_debt", Some(self.mortgage)),
            ("other_debt", Some(self.debt - self.mortgage)),
            ("assets", Some(assets)),
            ("debt", Some(self.debt)),
            ("total", Some(assets - self.debt)),
        ] {
            m.insert(k.into(), json!(v.map(fmt_money)));
        }
        m.insert("bitcoin_sats".into(), json!(self.sats as i64));
        m
    }
}

/// `d` plus whole months, clamped to the month's last day.
pub fn add_months(d: &str, n: i64) -> Option<String> {
    let d = parse_date(d)?;
    month_day(d, n, d.day()).map(fmt_date)
}
