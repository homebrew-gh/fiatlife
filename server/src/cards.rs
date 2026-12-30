//! Cards (SCHEMA §4). Every count, sum, date and title from another record comes only from records
//! the caller can see (B §16 rule 2). Cards carry figures, never notes or account numbers.

use rusqlite::types::Value as SqlValue;
use rusqlite::Transaction;
use serde_json::Value;

use homebrew_server::auth::Caller;
use homebrew_server::records::{CardParts, Record};
use homebrew_server::State;

use crate::rules::{self, dollars, money};
use crate::types::{visible_record, visible_rows, yes_no};

const MAX: usize = 140;

fn cut(s: &str) -> String {
    if s.chars().count() <= MAX {
        return s.to_string();
    }
    s.chars().take(MAX - 1).chain(['…']).collect()
}

fn join(parts: &[Option<String>]) -> Option<String> {
    let v: Vec<&str> = parts.iter().flatten().map(String::as_str).filter(|x| !x.trim().is_empty()).collect();
    (!v.is_empty()).then(|| v.join(" · "))
}

fn dash(v: Option<String>) -> String {
    v.unwrap_or_else(|| "—".into())
}

/// `CREDIT_CARD` → `credit card`.
fn words(v: Option<&str>) -> Option<String> {
    v.map(|t| t.to_lowercase().replace('_', " "))
}

fn grouped(n: i64) -> String {
    let s = dollars(n as i128 * rules::UNIT);
    s.trim_start_matches('$').trim_end_matches(".00").to_string()
}

fn repeats(r: &Record) -> String {
    let n = r.fields.get("recurrence_interval_count").and_then(Value::as_i64).unwrap_or(1);
    if !r.fields.get("is_recurring").and_then(Value::as_bool).unwrap_or(true) {
        return "one-time".into();
    }
    match r.str("recurrence_unit") {
        Some(u) if n == 1 => format!("every {}", u.to_lowercase()),
        Some(u) => format!("every {n} {}s", u.to_lowercase()),
        None => words(r.str("frequency")).unwrap_or_default(),
    }
}

/// The live payments of the bills matching `cond` that the caller can see, newest first.
fn payments(tx: &Transaction<'_>, st: &State, caller: &Caller, rec: &Record, cond: &str) -> rusqlite::Result<Vec<Record>> {
    visible_rows(tx, st, caller, &rec.household_id, "bill_payment", cond, vec![SqlValue::Text(rec.id.clone())], "r.paid_date DESC, r.id DESC")
}

pub fn btc_price(tx: &Transaction<'_>) -> rusqlite::Result<Option<Value>> {
    Ok(homebrew_server::db::meta_get(tx, "btc_price_json")?.and_then(|t| serde_json::from_str(&t).ok()))
}

pub fn card(tx: &Transaction<'_>, st: &State, caller: &Caller, t: &str, rec: &Record) -> rusqlite::Result<CardParts> {
    let g = |k: &str| rec.str(k).map(str::to_string);
    let usd = |k: &str| rec.str(k).and_then(money).map(dollars);
    let fig = |l: &str, v: String| (l.to_string(), v);
    let today = st.today();
    let mut c = CardParts { title: g("name").unwrap_or_default(), icon: Some(t.to_string()), ..Default::default() };
    match t {
        "company" => {
            let bills = visible_rows(tx, st, caller, &rec.household_id, "bill", "r.company_id = ?", vec![SqlValue::Text(rec.id.clone())], "r.id")?.len();
            let pays = payments(tx, st, caller, rec, "r.bill_id IN (SELECT id FROM bills WHERE company_id = ? AND deleted_utc IS NULL)")?;
            let year: i128 = pays.iter().filter(|p| p.str("paid_date").is_some_and(|d| d[..4] == today[..4])).filter_map(|p| p.str("amount").and_then(money)).sum();
            c.summary = Some(format!("{bills} {}", if bills == 1 { "bill" } else { "bills" }));
            c.date = pays.first().and_then(|p| p.str("paid_date")).map(str::to_string);
            c.figures = vec![fig("Paid this year", dollars(year)), fig("Last paid", dash(c.date.clone()))];
        }
        "bill" => {
            let company = match rec.str("company_id") {
                Some(id) => visible_record(tx, st, caller, "company", id)?.and_then(|r| r.str("name").map(str::to_string)),
                None => None,
            };
            let amount = dollars(rules::amount_due(&rec.fields));
            let last = payments(tx, st, caller, rec, "r.bill_id = ?")?.first().and_then(|p| p.str("paid_date")).map(str::to_string);
            c.summary = join(&[Some(amount.clone()), Some(repeats(rec)), company.or(g("biller_name"))]);
            c.date = g("next_due_date");
            c.figures = vec![
                fig("Amount", amount),
                fig("Next due", dash(g("next_due_date"))),
                fig("Last paid", dash(last.max(g("last_paid_date")))),
                fig("Auto-pay", if yes_no(&rec.fields, "auto_pay") { "yes" } else { "no" }.into()),
            ];
        }
        "bill_payment" => {
            c.title = match rec.str("bill_id") {
                Some(id) => visible_record(tx, st, caller, "bill", id)?.and_then(|r| r.str("name").map(str::to_string)).unwrap_or_default(),
                None => String::new(),
            };
            c.summary = g("paid_date").map(|d| format!("paid {d}"));
            c.date = g("paid_date");
            c.figures = vec![fig("Amount", dash(usd("amount")))];
        }
        "bill_statement" => {
            c.title = match rec.str("bill_id") {
                Some(id) => visible_record(tx, st, caller, "bill", id)?.and_then(|r| r.str("name").map(str::to_string)).unwrap_or_default(),
                None => String::new(),
            };
            c.summary = g("due_date").map(|d| format!("statement due {d}"));
            c.date = g("due_date");
            c.figures = vec![fig("Amount", dash(usd("amount")))];
        }
        "credit_account" => {
            c.summary = join(&[words(rec.str("account_type")), g("institution")]);
            c.date = rules::account_due(rec.fields.get("due_day").and_then(Value::as_i64).unwrap_or(1), &today);
            let apr = rec.fields.get("apr").and_then(Value::as_f64).unwrap_or(0.0);
            c.figures = vec![
                fig("Balance", dash(usd("current_balance"))),
                fig("APR", format!("{:.2}%", apr * 100.0)),
                fig("Minimum due", dollars(rules::minimum_due(&rec.fields))),
            ];
            if matches!(rec.str("account_type"), Some("CREDIT_CARD" | "HELOC")) {
                c.figures.push(fig("Limit", dash(usd("credit_limit"))));
            } else {
                let term = rec.fields.get("term_months").and_then(Value::as_i64);
                let end = g("end_date").or_else(|| rules::add_months(rec.str("start_date")?, term?));
                c.figures.push(fig("Payoff date", dash(end)));
            }
        }
        "bank_account" => {
            c.summary = words(rec.str("account_type"));
            c.date = g("balance_as_of_utc").map(|d| d[..10].to_string());
            c.figures = vec![fig("Balance", dash(usd("balance"))), fig("Available", dash(usd("available_balance")))];
        }
        "btc_wallet" => {
            let sats = rec.fields.get("sats").and_then(Value::as_i64).unwrap_or(0);
            c.summary = Some(if yes_no(&rec.fields, "retirement") { "retirement" } else { "" }.into());
            c.figures = vec![fig("Sats", grouped(sats))];
            if let Some(p) = btc_price(tx)?.as_ref().and_then(|p| p["usd"].as_str()).and_then(money) {
                c.figures.push(fig("USD", dollars(sats as i128 * p / rules::UNIT)));
            }
        }
        "cash_holding" => {
            c.summary = Some(String::new());
            c.figures = vec![fig("Amount", dash(usd("amount")))];
        }
        "goal" => {
            c.summary = words(rec.str("category"));
            c.date = g("target_date");
            let v = |k: &str| rec.str(k).and_then(money).unwrap_or(0);
            let (saved, target) = (v("current_amount"), v("target_amount"));
            c.figures = vec![
                fig("Saved", dollars(saved)),
                fig("Target", dollars(target)),
                fig("Percent", if target > 0 { format!("{}%", saved * 100 / target) } else { "—".into() }),
            ];
        }
        "monthly_budget" => {
            let cats = rec.fields.get("categories").and_then(Value::as_array).cloned().unwrap_or_default();
            let sum = |k: &str| dollars(cats.iter().filter_map(|x| x[k].as_str().and_then(money)).sum());
            c.title = format!("Budget {}", g("period_month").unwrap_or_default());
            c.summary = Some(format!("{} {}", cats.len(), if cats.len() == 1 { "category" } else { "categories" }));
            c.figures = vec![fig("Target", sum("target")), fig("Manual spent", sum("manual_spent"))];
        }
        "paycheck_settings" => {
            c.summary = join(&[words(rec.str("pay_type")), words(rec.str("pay_frequency"))]);
            c.figures = vec![fig("Rate", dash(rate(rec)))];
        }
        "pay_change" => {
            c.title = "Pay change".into();
            c.summary = rate(rec);
            c.date = g("effective_date");
            c.figures = vec![fig("Rate", dash(rate(rec)))];
        }
        "paycheck" => {
            c.title = format!("{} {}", if crate::paystubs::is_bonus(&rec.fields) { "Bonus check" } else { "Paycheck" }, g("pay_date").unwrap_or_default());
            c.summary = Some(String::new());
            c.date = g("pay_date");
            c.figures = vec![fig("Gross", dash(usd("gross_pay"))), fig("Net", dash(usd("net_pay")))];
        }
        _ => {}
    }
    c.title = cut(&c.title);
    c.summary = c.summary.map(|x| cut(&x));
    Ok(c)
}

/// `$42.50 an hour` or `$90,000.00 a year`.
fn rate(r: &Record) -> Option<String> {
    let usd = |k: &str| r.str(k).and_then(money).map(dollars);
    let (hourly, annual) = (usd("hourly_rate").map(|v| format!("{v} an hour")), usd("annual_salary").map(|v| format!("{v} a year")));
    match r.str("pay_type") {
        Some("SALARY") => annual,
        Some(_) => hourly,
        None => hourly.or(annual),
    }
}
