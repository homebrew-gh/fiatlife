//! FiatLife's MCP tools (SCHEMA §5), each a thin call to its route with the agent's own token.

use std::sync::Arc;

use axum::http::Method;
use serde_json::{json, Map, Value};

use homebrew_server::mcp::{arg, enc, McpTool};

/// Each type's route plural and the list filters SCHEMA §3.1 gives it (`owner` goes with all).
pub const LIST_FILTERS: &[(&str, &str, &[&str])] = &[
    ("company", "companies", &["include_archived"]),
    ("bill", "bills", &["company_id", "subcategory", "credit_account_id", "is_cancelled", "origin"]),
    ("bill_payment", "bill-payments", &["bill_id"]),
    ("bill_statement", "bill-statements", &["bill_id"]),
    ("credit_account", "credit-accounts", &["account_type"]),
    ("bank_account", "bank-accounts", &["account_type"]),
    ("btc_wallet", "btc-wallets", &["retirement"]),
    ("cash_holding", "cash-holdings", &[]),
    ("goal", "goals", &["category"]),
    ("monthly_budget", "monthly-budgets", &[]),
    ("paycheck_settings", "paycheck-settings", &[]),
    ("pay_change", "pay-changes", &["paycheck_settings_id"]),
    ("paycheck", "paychecks", &["paycheck_settings_id", "year"]),
];

fn s(d: &str) -> Value {
    json!({"type": "string", "description": d})
}

fn tool(name: &'static str, description: &'static str, props: Value, required: &[&str], route: homebrew_server::mcp::RouteMap) -> McpTool {
    McpTool { name, description, input_schema: json!({"type": "object", "properties": props, "required": required}), route }
}

fn query_value(v: &Value) -> Option<String> {
    match v {
        Value::String(x) => Some(x.clone()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn opt_int(a: &Map<String, Value>, k: &str) -> Result<Option<i64>, String> {
    match a.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_i64().map(Some).ok_or_else(|| format!("{k} must be a whole number")),
    }
}

pub fn tools() -> Vec<McpTool> {
    vec![
        tool(
            "list_records",
            "List records of one type (company, bill, bill_payment, bill_statement, credit_account, bank_account, btc_wallet, cash_holding, goal, monthly_budget, paycheck_settings, pay_change, paycheck), with that type's filters and owner (me, a user id, or all).",
            json!({
                "household": s("household slug"),
                "type": s("record type"),
                "filters": {"type": "object", "description": "filters for the type, e.g. {\"owner\": \"me\"}"},
                "limit": {"type": "integer"},
                "cursor": s("next_cursor from the previous page"),
            }),
            &["household", "type"],
            Arc::new(|a| {
                let t = arg(a, "type")?;
                let (_, plural, allowed) = LIST_FILTERS.iter().find(|(n, _, _)| *n == t).ok_or("unknown type")?;
                let mut q = vec![];
                if let Some(f) = a.get("filters") {
                    let f = f.as_object().ok_or("filters must be an object")?;
                    for (k, v) in f {
                        if k != "owner" && !allowed.contains(&k.as_str()) {
                            return Err(format!("unknown filter {k}"));
                        }
                        let v = query_value(v).ok_or_else(|| format!("filter {k} must be a string, number or boolean"))?;
                        q.push(format!("{}={}", enc(k), enc(&v)));
                    }
                }
                if let Some(l) = opt_int(a, "limit")? {
                    q.push(format!("limit={l}"));
                }
                if let Some(c) = a.get("cursor").and_then(Value::as_str) {
                    q.push(format!("cursor={}", enc(c)));
                }
                let mut p = format!("/api/v1/households/{}/{plural}", enc(arg(a, "household")?));
                if !q.is_empty() {
                    p.push('?');
                    p.push_str(&q.join("&"));
                }
                Ok((Method::GET, p, None))
            }),
        ),
        tool(
            "bills_due",
            "Bills and card minimums due within a number of days (default 30), overdue first, with totals for each person.",
            json!({"household": s("household slug"), "within_days": {"type": "integer"}, "owner": s("me, a user id, or all")}),
            &["household"],
            Arc::new(|a| {
                let mut q = owner(a);
                if let Some(d) = opt_int(a, "within_days")? {
                    q.push(format!("within_days={d}"));
                }
                Ok((Method::GET, with_query(format!("/api/v1/households/{}/bills/due", enc(arg(a, "household")?)), &q), None))
            }),
        ),
        tool(
            "net_worth",
            "Cash, investments, bitcoin, home value and debt, combined and for each person.",
            json!({"household": s("household slug"), "owner": s("me, a user id, or all")}),
            &["household"],
            Arc::new(|a| Ok((Method::GET, with_query(format!("/api/v1/households/{}/net-worth", enc(arg(a, "household")?)), &owner(a)), None))),
        ),
        tool(
            "net_worth_history",
            "Net worth on each of the last days (default 90, today last), and what each account held then.",
            json!({"household": s("household slug"), "days": {"type": "integer"}, "owner": s("me, a user id, or all")}),
            &["household"],
            Arc::new(|a| {
                let mut q = owner(a);
                if let Some(d) = opt_int(a, "days")? {
                    q.push(format!("days={d}"));
                }
                Ok((Method::GET, with_query(format!("/api/v1/households/{}/net-worth/history", enc(arg(a, "household")?)), &q), None))
            }),
        ),
        tool(
            "company_history",
            "A company's bills and payments, newest first, with totals.",
            json!({"household": s("household slug"), "company_id": s("company id")}),
            &["household", "company_id"],
            Arc::new(|a| Ok((Method::GET, format!("/api/v1/households/{}/companies/{}/history", enc(arg(a, "household")?), enc(arg(a, "company_id")?)), None))),
        ),
        tool(
            "list_transactions",
            "Bank and card transactions, newest first. A negative amount is money out. category NONE is what still needs a category; source person shows what the person chose themselves, which is the best guide to what they want. source says who set a category: person, rule, agent, or match (worked out by FiatLife).",
            json!({
                "household": s("household slug"),
                "category": s("a category, or NONE"),
                "source": s("person, rule, agent or match"),
                "merchant": s("exactly this merchant, as an earlier answer gave it"),
                "q": s("text to find"),
                "account_id": s("one account"),
                "from": s("first day, YYYY-MM-DD"),
                "to": s("last day, YYYY-MM-DD"),
                "owner": s("me, a user id, or all"),
                "limit": {"type": "integer", "description": "1 to 500, else 100"},
                "cursor": s("next_cursor from the previous page"),
            }),
            &["household"],
            Arc::new(|a| {
                let mut q = owner(a);
                for k in ["category", "source", "merchant", "q", "account_id", "from", "to", "cursor"] {
                    q.extend(a.get(k).and_then(Value::as_str).map(|v| format!("{k}={}", enc(v))));
                }
                if let Some(l) = opt_int(a, "limit")? {
                    q.push(format!("limit={l}"));
                }
                Ok((Method::GET, with_query(format!("/api/v1/households/{}/transactions", enc(arg(a, "household")?)), &q), None))
            }),
        ),
        tool(
            "categorize_transactions",
            "Set the category of up to 500 transactions at once. It takes effect straight away and the person can undo it. What a person chose or a rule covers is skipped, with the reason. Leave out any you aren't sure of. Categories: GROCERIES, DINING, TRANSPORTATION, ENTERTAINMENT, SHOPPING, PERSONAL_CARE, SAVINGS, MISC, PERSONAL_SPENDING:<user id>; for bills AUTO, UTILITIES, HOME, HEALTH, CREDIT_LOANS, SUBSCRIPTION, PERSONAL, OTHER; not spending: INCOME, TRANSFER (between the household's own accounts, or paying a card), HIDDEN. null takes back a category an agent set.",
            json!({
                "household": s("household slug"),
                "items": {"type": "array", "maxItems": 500, "items": {
                    "type": "object",
                    "properties": {"id": s("transaction id"), "category": {"type": ["string", "null"]}},
                    "required": ["id", "category"],
                }},
            }),
            &["household", "items"],
            Arc::new(|a| {
                let items = a.get("items").ok_or("items is required")?;
                Ok((Method::POST, format!("/api/v1/households/{}/transactions/categorize", enc(arg(a, "household")?)), Some(json!({"items": items}))))
            }),
        ),
        tool(
            "merchant_rules",
            "The person's merchant rules: every transaction whose merchant is, or begins with, the rule's words gets its category.",
            json!({"household": s("household slug")}),
            &["household"],
            Arc::new(|a| Ok((Method::GET, format!("/api/v1/households/{}/transaction-rules", enc(arg(a, "household")?)), None))),
        ),
        tool(
            "set_merchant_rule",
            "Make a merchant rule, or change the category of one an agent made. It sorts past and future transactions at once, except those a person chose. A rule a person made can't be changed (forbidden). Use the merchant as list_transactions gives it, or its first words.",
            json!({"household": s("household slug"), "merchant": s("merchant, or its first words"), "category": s("a category, as in categorize_transactions")}),
            &["household", "merchant", "category"],
            Arc::new(|a| {
                let b = json!({"merchant": arg(a, "merchant")?, "category": arg(a, "category")?});
                Ok((Method::POST, format!("/api/v1/households/{}/transaction-rules", enc(arg(a, "household")?)), Some(b)))
            }),
        ),
        tool(
            "delete_merchant_rule",
            "Remove a merchant rule an agent made. What it sorted goes back to having no category.",
            json!({"household": s("household slug"), "rule_id": s("rule id")}),
            &["household", "rule_id"],
            Arc::new(|a| Ok((Method::DELETE, format!("/api/v1/households/{}/transaction-rules/{}", enc(arg(a, "household")?), enc(arg(a, "rule_id")?)), None))),
        ),
        tool(
            "spending",
            "What each category came to in each of the last months (default 6, this month last), with refunds taken off, plus income and how many transactions have no category yet.",
            json!({"household": s("household slug"), "months": {"type": "integer"}, "owner": s("me, a user id, or all")}),
            &["household"],
            Arc::new(|a| {
                let mut q = owner(a);
                if let Some(m) = opt_int(a, "months")? {
                    q.push(format!("months={m}"));
                }
                Ok((Method::GET, with_query(format!("/api/v1/households/{}/spending", enc(arg(a, "household")?)), &q), None))
            }),
        ),
        tool(
            "submit_paycheck",
            "Fill in a paycheck from a paystub, for the person to review and log. Copy the figures of this pay period, never the year-to-date ones, and never guess one you can't read. The earnings must add up to gross_pay, and gross_pay less the taxes and deductions to net_pay, to the cent; otherwise it is refused, with what the lines came to. If the paystub adds something after taxes, such as a reimbursement, count it as an earnings line and in gross_pay. If it lists pay that isn't paid out, such as imputed life insurance, give it as an earnings line and again as a post-tax deduction. Amounts are positive; a correction in the other direction is negative. For a check that pays only a bonus, set bonus. The answer says whether that payday is already logged or waiting (tell the person), and where to send the paystub file itself.",
            json!({
                "household": s("household slug"),
                "pay_date": s("the day it is paid, not the end of the pay period, YYYY-MM-DD"),
                "gross_pay": s("gross pay this period, as printed, e.g. 3400.00"),
                "net_pay": s("take-home pay this period, as printed"),
                "earnings": pay_lines("Each earnings line. Use the labels Regular, Overtime, Bonus, Commission, Holiday, PTO, Tips or Reimbursement where one fits, else the paystub's own.", true),
                "taxes": pay_lines("Each tax withheld. Use the labels Federal income tax, State income tax, Social Security, Medicare and Local tax where one fits: FiatLife looks for them.", false),
                "pre_tax_deductions": pay_lines("Each deduction taken before tax, e.g. 401(k), health insurance, HSA", false),
                "post_tax_deductions": pay_lines("Each deduction taken after tax, e.g. Roth 401(k), a garnishment", false),
                "employer_contributions": pay_lines("What the employer pays on top, e.g. a 401(k) match. Not part of gross or net.", false),
                "deposits": pay_lines("Each direct deposit the paystub lists. They must add up to net_pay. Where one is clearly an account in the person's paycheck_settings direct_deposits, use its accountName as the label; its bankName is the bank the paystub may print instead. Leave this out if the paystub doesn't list them: the person's usual split is used.", false),
                "bonus": {"type": "boolean", "description": "true for a bonus paid on its own check, such as a yearly one: it counts in the year's totals but not as a regular paycheck. Leave it out when a regular paycheck includes a bonus line"},
                "notes": s("kept with the paycheck, e.g. the pay period's dates"),
                "message": s("shown to the person while they review it: anything you weren't sure of"),
                "draft_id": s("to correct a paycheck you submitted that is still waiting; it replaces every field, and keeps the attached paystub"),
            }),
            &["household", "pay_date", "gross_pay", "net_pay", "earnings"],
            Arc::new(|a| {
                let mut b = a.clone();
                b.remove("household");
                Ok((Method::POST, format!("/api/v1/households/{}/paycheck-drafts", enc(arg(a, "household")?)), Some(Value::Object(b))))
            }),
        ),
        tool(
            "submit_bill_statement",
            "Enter one month's bill from its statement, such as an electric, gas or water bill, for the person to review and add. First find the bill with list_records (type bill) and give its bill_id; if none fits, leave bill_id out and give biller and kind, and the person adds the bill. Copy the figures as printed and never guess one you can't read. If nothing is owed this time, don't submit it: tell the person. Usage (kWh, gallons, therms) isn't kept in FiatLife, so leave it out. The answer says whether that due date is already added or waiting (tell the person), and where to send the statement file itself.",
            json!({
                "household": s("household slug"),
                "bill_id": s("the bill this is a statement of"),
                "biller": s("who it is from, as printed. Needed without a bill_id"),
                "kind": s("without a bill_id, what it is for: ELECTRIC, GAS_HEATING, WATER_SEWER, TRASH, INTERNET, PHONE or OTHER"),
                "amount": s("the total amount due now, with any earlier balance it includes, e.g. 142.18"),
                "due_date": s("the day it is due, or the day autopay takes it, YYYY-MM-DD"),
                "period_start": s("first day of the billing period, YYYY-MM-DD"),
                "period_end": s("last day of the billing period, YYYY-MM-DD"),
                "note": s("kept with the statement, e.g. that it includes an earlier balance"),
                "message": s("shown to the person while they review it: anything you weren't sure of"),
                "draft_id": s("to correct a statement you submitted that is still waiting; it replaces every field, and keeps the attached file"),
            }),
            &["household", "amount", "due_date"],
            Arc::new(|a| {
                let mut b = a.clone();
                b.remove("household");
                Ok((Method::POST, format!("/api/v1/households/{}/statement-drafts", enc(arg(a, "household")?)), Some(Value::Object(b))))
            }),
        ),
        tool(
            "tax_figures",
            "The tax figures the household has saved by year, beyond the ones built into FiatLife (federal ones for 2025 to 2027, and 2026 state rates), and what you have waiting for review.",
            json!({"household": s("household slug")}),
            &["household"],
            Arc::new(|a| Ok((Method::GET, format!("/api/v1/households/{}/tax-figures", enc(arg(a, "household")?)), None))),
        ),
        tool(
            "submit_tax_figures",
            "Propose a year's tax figures, for the person to check and use. Take them only from the official publication for that tax year: the IRS revenue procedure (usually October or November) for brackets and standard deductions, the Social Security Administration for the wage base, the state's revenue department for its rate. Never estimate one or raise last year's; leave out what isn't published yet. Send only the parts you have: each replaces that part of the year, and the rest stays as it is. For state_rates send the household's own state, which list_records gives (type paycheck_settings, state). Check every number against the source before you send it.",
            json!({
                "household": s("household slug"),
                "year": {"type": "integer", "description": "the tax year the figures are for, not the year they were published"},
                "brackets": {"type": "object", "description": "federal income tax brackets", "required": ["up_to"], "properties": {
                    "rates": {"type": "array", "items": {"type": "number"}, "description": "percentages, lowest first. Leave out while they are 10, 12, 22, 24, 32, 35, 37"},
                    "up_to": by_status(json!({"type": "array", "items": s("e.g. 12800")}), "the taxable income where each bracket ends, lowest first, for every bracket but the last: 6 amounts for 7 rates"),
                }},
                "standard_deduction": by_status(s("e.g. 16600"), "the basic standard deduction, without the extra for age or blindness"),
                "social_security_wage_base": s("the most pay Social Security tax is taken from in the year, e.g. 192300"),
                "state_rates": {"type": "object", "additionalProperties": {"type": "number"}, "description": "state income tax as a percentage by two-letter code, e.g. {\"PA\": 3.07}. For a state with brackets, the rate most of the person's pay falls under; say so in message"},
                "sources": {"type": "array", "minItems": 1, "maxItems": 20, "description": "where each figure is from", "items": {"type": "object", "properties": {"title": s("e.g. IRS Rev. Proc. 2026-35"), "url": s("https address of the publication")}, "required": ["url"]}},
                "message": s("shown to the person while they check: anything you weren't sure of"),
            }),
            &["household", "year", "sources"],
            Arc::new(|a| {
                let mut b = a.clone();
                b.remove("household");
                Ok((Method::POST, format!("/api/v1/households/{}/tax-figure-drafts", enc(arg(a, "household")?)), Some(Value::Object(b))))
            }),
        ),
    ]
}

fn by_status(each: Value, description: &str) -> Value {
    let props: Map<String, Value> = crate::types::FILING.iter().map(|s| (s.to_string(), each.clone())).collect();
    json!({"type": "object", "description": description, "properties": props, "required": crate::types::FILING})
}

fn pay_lines(description: &str, hours: bool) -> Value {
    let mut props = json!({"label": s("what it is"), "amount": s("this period, e.g. 120.50")});
    if hours {
        props["hours"] = json!({"type": "number", "description": "hours, when printed"});
    }
    json!({"type": "array", "maxItems": 100, "description": description, "items": {"type": "object", "properties": props, "required": ["label", "amount"]}})
}

fn owner(a: &Map<String, Value>) -> Vec<String> {
    a.get("owner").and_then(Value::as_str).map(|o| format!("owner={}", enc(o))).into_iter().collect()
}

fn with_query(path: String, q: &[String]) -> String {
    if q.is_empty() {
        path
    } else {
        format!("{path}?{}", q.join("&"))
    }
}
