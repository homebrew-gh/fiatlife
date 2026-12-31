//! The 13 record types (SCHEMA.md §2) and their rules (§1.3, §1.6, §2).

use rusqlite::types::Value as SqlValue;
use rusqlite::{params, OptionalExtension, Transaction};
use serde_json::{json, Map, Value};

use homebrew_server::auth::Caller;
use homebrew_server::records::{self, CardParts, Field, Kind, Record, RecordHooks, RecordType, WriteCtx};
use homebrew_server::{ApiError, ApiResult, State};

use crate::{files, rules};

pub const SUBCATEGORIES: &[&str] = &[
    "MORTGAGE_RENT", "HOME_INSURANCE", "INTERNET", "PHONE", "HOA",
    "PROPERTY_TAX", "ELECTRIC", "GAS_HEATING", "WATER_SEWER", "TRASH",
    "CAR_PAYMENT", "CAR_INSURANCE", "GAS_FUEL", "CREDIT_CARD", "STUDENT_LOAN",
    "OTHER_LOAN", "EDUCATION", "FINANCE", "FOOD", "GAMING",
    "HEALTH_WELLNESS", "SUB_HOME", "MUSIC", "NEWS_MEDIA", "PET_CARE",
    "TRAVEL", "SHOPPING", "SOFTWARE", "STREAMING", "FIREARM",
    "VEHICLE", "OTHER_SUBSCRIPTION", "GYM_FITNESS", "MEDICAL", "GROCERIES",
    "CHILDCARE", "PET", "OTHER",
];
pub const FREQUENCIES: &[&str] = &["WEEKLY", "BIWEEKLY", "MONTHLY", "BIMONTHLY", "QUARTERLY", "SEMIANNUALLY", "ANNUALLY"];
const RECURRENCE_UNITS: &[&str] = &["DAY", "WEEK", "MONTH", "YEAR"];
const ORIGINS: &[&str] = &["fiatlife", "cypherlog"];
const COVERAGE: &[&str] = &["none", "full", "partial"];
const CREDIT_TYPES: &[&str] = &["CREDIT_CARD", "MORTGAGE", "CAR_LOAN", "STUDENT_LOAN", "PERSONAL_LOAN", "HELOC", "RETIREMENT_LOAN", "OTHER"];
const PROMOTIONS: &[&str] = &["PURCHASES", "BALANCE_TRANSFER", "BOTH"];
const MINIMUMS: &[&str] = &["FIXED", "PERCENT_OF_BALANCE", "FULL_BALANCE"];
const BANK_TYPES: &[&str] = &["CHECKING", "SAVINGS", "RETIREMENT", "INVESTMENT"];
const GOAL_CATEGORIES: &[&str] = &[
    "EMERGENCY_FUND", "RETIREMENT", "HOUSE_DOWN_PAYMENT", "CAR_PURCHASE", "VACATION", "WEDDING", "EDUCATION",
    "DEBT_PAYOFF", "GENERAL_SAVINGS", "INVESTMENT", "HOME_IMPROVEMENT", "MEDICAL", "OTHER",
];
const PAY_TYPES: &[&str] = &["HOURLY", "SALARY"];
const PAY_FREQUENCIES: &[&str] = &["WEEKLY", "BIWEEKLY", "SEMIMONTHLY", "MONTHLY"];
pub const FILING: &[&str] = &["SINGLE", "MARRIED_FILING_JOINTLY", "MARRIED_FILING_SEPARATELY", "HEAD_OF_HOUSEHOLD"];

const SHORT: Kind = Kind::Text(200);
const LONG: Kind = Kind::LongText(20_000);
const RATE: Kind = Kind::Real { min: 0.0, max: 1e6 };
const DAY: Kind = Kind::Int { min: 1, max: 31 };

fn f(name: &'static str, kind: Kind) -> Field {
    Field::new(name, kind)
}
fn req(name: &'static str, kind: Kind) -> Field {
    Field::new(name, kind).required()
}
/// A column that is never NULL and has a value when none is sent.
fn def(name: &'static str, kind: Kind, v: serde_json::Value) -> Field {
    Field::new(name, kind).required().default(v)
}
fn flag(name: &'static str) -> Field {
    def(name, Kind::Bool, json!(false))
}
fn yes(name: &'static str) -> Field {
    def(name, Kind::Bool, json!(true))
}
fn zero(name: &'static str) -> Field {
    def(name, Kind::Money, json!("0"))
}
fn list(name: &'static str, column: &'static str) -> Field {
    Field::list(name, column).required()
}

/// Every FiatLife record type, in SCHEMA §2's order.
pub fn record_types() -> Vec<RecordType> {
    vec![
        RecordType::new(
            "company",
            "companies",
            "companies",
            vec![
                req("name", SHORT),
                f("normalized_name", Kind::Text(300)).derived(),
                f("linked_bill_id", Kind::Ref("bill")),
                flag("is_archived"),
            ],
        )
        .hooks(Hooks { t: "company" })
        .order_by("name", false)
        .archived("is_archived"),
        RecordType::new(
            "bill",
            "bills",
            "bills",
            vec![
                req("name", SHORT),
                req("amount", Kind::Money),
                req("subcategory", Kind::Enum(SUBCATEGORIES)),
                f("legacy_category", SHORT),
                def("frequency", Kind::Enum(FREQUENCIES), json!("MONTHLY")),
                def("due_day", DAY, json!(1)),
                flag("auto_pay"),
                f("renewal_date", Kind::Date),
                f("initial_purchase_date", Kind::Date),
                f("recurrence_unit", Kind::Enum(RECURRENCE_UNITS)),
                def("recurrence_interval_count", Kind::Int { min: 1, max: 1000 }, json!(1)),
                f("recurrence_timezone", SHORT),
                yes("is_recurring"),
                f("rate_valid_until", Kind::Date),
                flag("is_cancelled"),
                f("cancelled_utc", Kind::Timestamp),
                list("status_history", "status_history_json"),
                f("account_name", SHORT),
                f("notes", LONG),
                flag("is_paid"),
                f("last_paid_date", Kind::Date),
                f("credit_card_details", Kind::JsonObject).column("credit_card_details_json"),
                f("company_id", Kind::Ref("company")).masked(),
                f("biller_name", SHORT),
                f("credit_account_id", Kind::Ref("credit_account")).masked(),
                f("pay_from_bank_account_id", Kind::Ref("bank_account")).masked(),
                f("pay_from_credit_account_id", Kind::Ref("credit_account")).masked(),
                def("origin", Kind::Enum(ORIGINS), json!("fiatlife")),
                f("person_user_id", Kind::Text(64)),
                def("coverage", Kind::Enum(COVERAGE), json!("none")),
                f("covered_amount", Kind::Money),
                f("covered_by", SHORT),
                f("next_due_date", Kind::Date).derived(),
            ],
        )
        .hooks(Hooks { t: "bill" })
        .filters(&["company_id", "subcategory", "credit_account_id", "is_cancelled", "origin"])
        .order_by("next_due_date", false)
        .always_shared(),
        RecordType::new(
            "bill_payment",
            "bill-payments",
            "bill_payments",
            vec![
                req("bill_id", Kind::Ref("bill")),
                req("paid_date", Kind::Date),
                req("amount", Kind::Money),
                f("note", LONG),
            ],
        )
        .hooks(Hooks { t: "bill_payment" })
        .child_of("bill_id", "bill")
        .order_by("paid_date", true),
        RecordType::new(
            "bill_statement",
            "bill-statements",
            "bill_statements",
            vec![
                req("bill_id", Kind::Ref("bill")),
                req("due_date", Kind::Date),
                req("amount", Kind::Money),
                f("period_start", Kind::Date),
                f("period_end", Kind::Date),
                f("note", LONG),
            ],
        )
        .hooks(Hooks { t: "bill_statement" })
        .child_of("bill_id", "bill")
        .order_by("due_date", true),
        RecordType::new(
            "credit_account",
            "credit-accounts",
            "credit_accounts",
            vec![
                req("name", SHORT),
                def("account_type", Kind::Enum(CREDIT_TYPES), json!("OTHER")),
                f("institution", SHORT),
                f("account_number_last4", Kind::Text(4)),
                def("apr", RATE, json!(0.0)),
                f("standard_apr", RATE),
                f("promotional_apr", RATE),
                f("promotional_apr_end_date", Kind::Date),
                f("promotion_applies_to", Kind::Enum(PROMOTIONS)),
                flag("deferred_interest"),
                zero("current_balance"),
                f("statement_balance_as_of_utc", Kind::Timestamp),
                f("statement_amount_due", Kind::Money),
                def("due_day", DAY, json!(1)),
                zero("credit_limit"),
                def("minimum_payment_type", Kind::Enum(MINIMUMS), json!("PERCENT_OF_BALANCE")),
                def("minimum_payment_value", RATE, json!(2.0)),
                zero("original_principal"),
                f("term_months", Kind::Int { min: 1, max: 1200 }),
                f("monthly_payment_amount", Kind::Money),
                f("start_date", Kind::Date),
                f("end_date", Kind::Date),
                zero("annual_fee_amount"),
                f("annual_fee_renewal_date", Kind::Date),
                def("annual_fee_frequency", Kind::Enum(FREQUENCIES), json!("ANNUALLY")),
                zero("home_price"),
                zero("annual_property_tax"),
                zero("annual_home_insurance"),
                zero("monthly_hoa"),
                zero("monthly_pmi"),
                zero("extra_monthly_principal"),
                yes("property_tax_escrowed"),
                yes("home_insurance_escrowed"),
                flag("hoa_escrowed"),
                yes("pmi_escrowed"),
                f("payment_bill_id", Kind::Ref("bill")),
                f("annual_fee_bill_id", Kind::Ref("bill")),
                f("property_tax_bill_id", Kind::Ref("bill")),
                f("home_insurance_bill_id", Kind::Ref("bill")),
                f("hoa_bill_id", Kind::Ref("bill")),
                f("pmi_bill_id", Kind::Ref("bill")),
                f("notes", LONG),
                f("simplefin_account_key", SHORT),
                f("simplefin_balance", Kind::Money),
                f("simplefin_balance_as_of_utc", Kind::Timestamp),
                flag("joint"),
            ],
        )
        .hooks(Hooks { t: "credit_account" })
        .filters(&["account_type"])
        .order_by("name", false),
        RecordType::new(
            "bank_account",
            "bank-accounts",
            "bank_accounts",
            vec![
                req("name", SHORT),
                def("account_type", Kind::Enum(BANK_TYPES), json!("CHECKING")),
                f("balance", Kind::Money),
                f("available_balance", Kind::Money),
                f("balance_as_of_utc", Kind::Timestamp),
                f("simplefin_account_key", SHORT),
                flag("joint"),
            ],
        )
        .hooks(Hooks { t: "bank_account" })
        .filters(&["account_type"])
        .order_by("name", false),
        RecordType::new(
            "btc_wallet",
            "btc-wallets",
            "btc_wallets",
            vec![
                req("name", SHORT),
                def("sats", Kind::Int { min: 0, max: 2_100_000_000_000_000 }, json!(0)),
                flag("retirement"),
                f("notes", LONG),
                flag("joint"),
            ],
        )
        .hooks(Hooks { t: "btc_wallet" })
        .filters(&["retirement"])
        .order_by("name", false),
        RecordType::new(
            "cash_holding",
            "cash-holdings",
            "cash_holdings",
            vec![
                req("name", SHORT),
                zero("amount"),
                f("notes", LONG),
                flag("joint"),
            ],
        )
        .hooks(Hooks { t: "cash_holding" })
        .order_by("name", false),
        RecordType::new(
            "goal",
            "goals",
            "goals",
            vec![
                req("name", SHORT),
                def("category", Kind::Enum(GOAL_CATEGORIES), json!("GENERAL_SAVINGS")),
                zero("target_amount"),
                zero("current_amount"),
                zero("monthly_contribution"),
                f("target_date", Kind::Date),
                f("notes", LONG),
                def("color", Kind::Text(7), json!("#4CAF50")),
                flag("joint"),
            ],
        )
        .hooks(Hooks { t: "goal" })
        .filters(&["category"])
        .order_by("target_date", false),
        RecordType::new(
            "monthly_budget",
            "monthly-budgets",
            "monthly_budgets",
            vec![
                req("period_month", Kind::Text(7)),
                list("categories", "categories_json"),
            ],
        )
        .hooks(Hooks { t: "monthly_budget" })
        // The household's one budget (SCHEMA §1.5).
        .always_shared(),
        RecordType::new(
            "paycheck_settings",
            "paycheck-settings",
            "paycheck_settings",
            vec![
                def("name", SHORT, json!("My Salary")),
                def("pay_type", Kind::Enum(PAY_TYPES), json!("HOURLY")),
                zero("hourly_rate"),
                zero("annual_salary"),
                def("standard_hours_per_period", RATE, json!(80.0)),
                def("overtime_hours", RATE, json!(0.0)),
                def("overtime_multiplier", RATE, json!(1.5)),
                def("pay_frequency", Kind::Enum(PAY_FREQUENCIES), json!("BIWEEKLY")),
                def("filing_status", Kind::Enum(FILING), json!("SINGLE")),
                f("state", SHORT),
                f("county", SHORT),
                def("allowances", Kind::Int { min: 0, max: 1000 }, json!(0)),
                list("pre_tax_deductions", "pre_tax_deductions_json"),
                list("post_tax_deductions", "post_tax_deductions_json"),
                list("direct_deposits", "direct_deposits_json"),
                def("tax_overrides", Kind::JsonObject, json!({})).column("tax_overrides_json"),
                f("first_payday_of_year", Kind::Date),
                list("closed_years", "closed_years_json"),
            ],
        )
        .hooks(Hooks { t: "paycheck_settings" }),
        RecordType::new(
            "pay_change",
            "pay-changes",
            "pay_changes",
            vec![
                req("paycheck_settings_id", Kind::Ref("paycheck_settings")),
                req("effective_date", Kind::Date),
                f("pay_type", Kind::Enum(PAY_TYPES)),
                f("hourly_rate", Kind::Money),
                f("annual_salary", Kind::Money),
                f("standard_hours_per_period", RATE),
                f("note", LONG),
            ],
        )
        .hooks(Hooks { t: "pay_change" })
        .child_of("paycheck_settings_id", "paycheck_settings")
        .order_by("effective_date", false),
        RecordType::new(
            "paycheck",
            "paychecks",
            "paychecks",
            vec![
                req("paycheck_settings_id", Kind::Ref("paycheck_settings")),
                req("pay_date", Kind::Date),
                req("gross_pay", Kind::Money),
                req("net_pay", Kind::Money),
                f("total_taxes", Kind::Money),
                f("total_pre_tax_deductions", Kind::Money),
                f("total_post_tax_deductions", Kind::Money),
                f("overtime_hours", RATE),
                f("notes", LONG),
                list("earnings", "earnings_json"),
                list("taxes", "taxes_json"),
                list("pre_tax_deductions", "pre_tax_deductions_json"),
                list("post_tax_deductions", "post_tax_deductions_json"),
                list("employer_contributions", "employer_contributions_json"),
                list("deposits", "deposits_json"),
                flag("auto_generated"),
                flag("bonus"),
            ],
        )
        .hooks(Hooks { t: "paycheck" })
        .child_of("paycheck_settings_id", "paycheck_settings")
        .order_by("pay_date", true),
    ]
}

/// Types with a `joint` column (SCHEMA §1.6).
pub const JOINT: &[&str] = &["credit_account", "bank_account", "btc_wallet", "cash_holding", "goal"];
const BILL_CATEGORIES: &[&str] = &["AUTO", "UTILITIES", "HOME", "HEALTH", "CREDIT_LOANS", "SUBSCRIPTION", "PERSONAL", "OTHER"];
const VARIABLE_CATEGORIES: &[&str] = &["GROCERIES", "DINING", "TRANSPORTATION", "ENTERTAINMENT", "SHOPPING", "PERSONAL_CARE", "SAVINGS", "MISC"];

/// `PERSONAL_SPENDING:<user id>`: one member's own spending money (SCHEMA §2.9).
const PERSONAL_SPENDING: &str = "PERSONAL_SPENDING:";

/// One hooks value serves every type and switches on its name: files, cards and the owner filter
/// are shared, and the per-type parts are short.
pub struct Hooks {
    pub t: &'static str,
}

fn s<'a>(m: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    m.get(k).and_then(Value::as_str)
}
pub fn yes_no(m: &Map<String, Value>, k: &str) -> bool {
    m.get(k).and_then(Value::as_bool).unwrap_or(false)
}
fn invalid(field: &str) -> ApiError {
    ApiError::Validation(field.to_string())
}

impl RecordHooks for Hooks {
    fn validate(&self, m: &Map<String, Value>) -> ApiResult<()> {
        // Structured lists hold objects; what is inside them is kept as sent (SCHEMA §1.2).
        for (k, v) in m {
            if v.as_array().is_some_and(|a| a.iter().any(|x| !x.is_object())) {
                return Err(invalid(k));
            }
        }
        match self.t {
            "bill" => {
                let covered = m.get("covered_amount").filter(|v| !v.is_null());
                let ok = match (s(m, "coverage"), covered) {
                    (Some("partial"), Some(v)) => {
                        let c = v.as_str().and_then(rules::money).unwrap_or(-1);
                        c > 0 && (m.get("credit_card_details").is_some_and(Value::is_object) || c <= rules::amount_due(m))
                    }
                    (Some("partial"), None) | (_, Some(_)) => false,
                    _ => true,
                };
                if !ok {
                    return Err(invalid("covered_amount"));
                }
            }
            "bill_statement" => crate::statements::validate(m)?,
            "paycheck_settings" => crate::taxes::check_closed(m)?,
            "goal" => {
                let c = s(m, "color").unwrap_or("");
                if !(c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit())) {
                    return Err(invalid("color"));
                }
            }
            "monthly_budget" => {
                let p = s(m, "period_month").unwrap_or("");
                if rules::parse_date(&format!("{p}-01")).is_none() {
                    return Err(invalid("period_month"));
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn derive(&self, tx: &Transaction<'_>, ctx: &WriteCtx<'_>, m: &mut Map<String, Value>) -> ApiResult<()> {
        match self.t {
            "company" => {
                let base = normalize_name(s(m, "name").unwrap_or(""));
                let before = ctx.before.filter(|b| normalize_name(b.str("name").unwrap_or("")) == base).and_then(|b| b.str("normalized_name"));
                let n = match before {
                    // An unchanged name keeps what it was stored as, an import's " (2)" included.
                    Some(n) => n.to_string(),
                    // The app told companies apart by id; an import may bring two of one name.
                    None if matches!(ctx.caller.kind, homebrew_server::auth::CallerKind::Importer(_)) => free_name(&base, |n| {
                        let mut st = tx.prepare_cached("SELECT 1 FROM companies WHERE household_id = ?1 AND owner_user_id = ?2 AND normalized_name = ?3 AND deleted_utc IS NULL")?;
                        st.exists(params![ctx.household.id, ctx.caller.user_id, n])
                    })?,
                    None => base,
                };
                m.insert("normalized_name".into(), json!(n));
            }
            "btc_wallet" => {
                if let Some(b) = ctx.before {
                    crate::nomoxcel::check_sats(tx, b, m)?;
                }
            }
            "monthly_budget" => {
                let before = ctx.before.and_then(|b| b.fields.get("categories")).and_then(Value::as_array);
                let had = |key: &str| before.is_some_and(|l| l.iter().any(|c| c["key"].as_str() == Some(key)));
                let mut c = categories(m.get("categories"))?;
                let mut kept = vec![];
                for line in c.as_array_mut().into_iter().flat_map(std::mem::take) {
                    let key = line["key"].as_str().unwrap_or("");
                    match key.strip_prefix(PERSONAL_SPENDING) {
                        Some(u) if !is_member(tx, &ctx.household.id, u)? => {
                            // Someone who has left: their line goes. Naming anyone else is refused.
                            if !had(key) {
                                return Err(invalid("categories"));
                            }
                        }
                        _ => kept.push(line),
                    }
                }
                c = Value::Array(kept);
                m.insert("categories".into(), c);
            }
            "bill" => {
                if let Some(u) = s(m, "person_user_id").map(str::to_string) {
                    if !is_member(tx, &ctx.household.id, &u)? {
                        // Someone who has left: the tag goes. Naming anyone else is refused.
                        if ctx.before.and_then(|b| b.str("person_user_id")) != Some(u.as_str()) {
                            return Err(invalid("person_user_id"));
                        }
                        m.insert("person_user_id".into(), Value::Null);
                    }
                }
                if let Some(b) = ctx.before {
                    crate::statements::paid_early(tx, b, m)?;
                }
                let (pays, added) = match ctx.before {
                    Some(b) => (payments(tx, &b.id)?, home_date(ctx.state, &b.created_utc)),
                    None => (vec![], ctx.today.clone()),
                };
                let due = rules::next_due(m, &pays, &added, &bill_today(ctx.state, m, ctx.state.clock.now()));
                m.insert("next_due_date".into(), json!(due));
            }
            "bill_statement" => crate::statements::check(tx, ctx, m)?,
            _ => {}
        }
        Ok(())
    }

    fn after_write(&self, tx: &Transaction<'_>, ctx: &WriteCtx<'_>, rec: &Record) -> ApiResult<()> {
        if rec.visibility != "household" && yes_no(&rec.fields, "joint") {
            return Err(invalid("joint"));
        }
        if self.t == "btc_wallet" {
            crate::nomoxcel::after_write(tx, ctx, rec)?;
        }
        if self.t == "paycheck" {
            crate::taxes::check_open(tx, ctx.before, rec)?;
        }
        match self.t {
            "bill_payment" => {
                recompute_due(tx, ctx.state, rec.str("bill_id").unwrap_or(""))?;
            }
            "bill_statement" => crate::statements::apply(tx, ctx, rec)?,
            // Restores and imports don't pass through `derive` with the payments in place.
            "bill" => {
                recompute_due(tx, ctx.state, &rec.id)?;
            }
            t => crate::balances::note(tx, ctx.state, t, &rec.id)?,
        }
        Ok(())
    }

    fn after_hard_delete(&self, tx: &Transaction<'_>, st: &State, rec: &Record) -> ApiResult<()> {
        tx.execute("DELETE FROM record_files WHERE record_id = ?1", [&rec.id])?;
        crate::balances::forget(tx, &rec.id)?;
        crate::transactions::forget(tx, &rec.id)?;
        if self.t == "bill_payment" {
            // The payment's row is still there; recompute without it.
            tx.execute("UPDATE bill_payments SET deleted_utc = COALESCE(deleted_utc, ?2) WHERE id = ?1", params![rec.id, st.now()])?;
            recompute_due(tx, st, rec.str("bill_id").unwrap_or(""))?;
        }
        Ok(())
    }

    fn list_filter_for(&self, _s: &State, caller: &Caller, key: &str, value: &str) -> Option<ApiResult<(String, Vec<SqlValue>)>> {
        match (self.t, key) {
            (_, "owner") => Some(Owner::parse(value, caller).map(|o| o.sql(self.t))),
            ("paycheck", "year") => Some(if value.len() == 4 && value.bytes().all(|b| b.is_ascii_digit()) {
                Ok(("substr(r.pay_date, 1, 4) = ?".into(), vec![SqlValue::Text(value.into())]))
            } else {
                Err(invalid("year"))
            }),
            _ => None,
        }
    }

    fn extra_keys(&self) -> &'static [&'static str] {
        if self.t == "btc_wallet" { &["files", crate::nomoxcel::KEYS[0], crate::nomoxcel::KEYS[1]] } else { &["files"] }
    }

    fn write_extras(&self, tx: &Transaction<'_>, ctx: &WriteCtx<'_>, rec: &Record, extras: &Map<String, Value>, _create: bool) -> ApiResult<()> {
        if self.t == "btc_wallet" {
            crate::nomoxcel::check_echo(tx, &rec.id, extras)?;
        }
        match extras.get("files") {
            Some(list) => files::replace(tx, ctx, self.t, rec, list),
            None => Ok(()),
        }
    }

    fn read_extras(&self, tx: &Transaction<'_>, rec: &Record, out: &mut Map<String, Value>) -> rusqlite::Result<()> {
        out.insert("files".into(), files::list_json(tx, &rec.id)?);
        if self.t == "btc_wallet" {
            crate::nomoxcel::extras(tx, &rec.id, out)?;
        }
        if self.t == "bill" && person_of(tx, rec)?.is_none() {
            out.insert("person_user_id".into(), Value::Null);
        }
        Ok(())
    }

    fn card(&self, tx: &Transaction<'_>, st: &State, caller: &Caller, _rt: &RecordType, rec: &Record) -> CardParts {
        crate::cards::card(tx, st, caller, self.t, rec)
            .unwrap_or_else(|_| CardParts { icon: Some(self.t.to_string()), ..Default::default() })
    }
}

/// `owner=me|<user id>|all` (SCHEMA §1.6).
#[derive(Debug, Clone, PartialEq)]
pub enum Owner {
    All,
    Person(String),
}

impl Owner {
    pub fn parse(v: &str, caller: &Caller) -> ApiResult<Owner> {
        match v {
            "all" => Ok(Owner::All),
            "me" => Ok(Owner::Person(caller.user_id.clone())),
            u if u.len() == 36 && u.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') => Ok(Owner::Person(u.to_ascii_lowercase())),
            _ => Err(invalid("owner")),
        }
    }
    /// The condition on a table aliased `r`. A bill is its tagged person's, else its owner's.
    pub fn sql(&self, rtype: &str) -> (String, Vec<SqlValue>) {
        let col = match rtype {
            "bill" => "COALESCE(r.person_user_id, r.owner_user_id)",
            _ => "r.owner_user_id",
        };
        match self {
            Owner::All => ("1".into(), vec![]),
            Owner::Person(u) => (format!("{col} = ?"), vec![SqlValue::Text(u.clone())]),
        }
    }
}

/// Trim, lower case, single spaces: today's `normalizeCompanyName`.
pub fn normalize_name(n: &str) -> String {
    n.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `base`, or the first of `base (2)`, `base (3)`, … that isn't taken.
pub fn free_name<E>(base: &str, taken: impl Fn(&str) -> Result<bool, E>) -> Result<String, E> {
    let mut n = base.to_string();
    let mut i = 1;
    while taken(&n)? {
        i += 1;
        n = format!("{base} ({i})");
    }
    Ok(n)
}

/// The budget category a bill of this kind counts in (the apps' `SUBCATEGORY_GENERAL`).
pub fn bill_category(subcategory: &str) -> &'static str {
    match subcategory {
        "MORTGAGE_RENT" | "HOME_INSURANCE" | "INTERNET" | "PHONE" | "HOA" | "PROPERTY_TAX" => "HOME",
        "ELECTRIC" | "GAS_HEATING" | "WATER_SEWER" | "TRASH" => "UTILITIES",
        "CAR_PAYMENT" | "CAR_INSURANCE" | "GAS_FUEL" => "AUTO",
        "CREDIT_CARD" | "STUDENT_LOAN" | "OTHER_LOAN" => "CREDIT_LOANS",
        "GYM_FITNESS" | "MEDICAL" => "HEALTH",
        "GROCERIES" | "CHILDCARE" | "PET" => "PERSONAL",
        "OTHER" => "OTHER",
        _ => "SUBSCRIPTION",
    }
}

/// Whether a budget category is a variable one (`true`) or follows bills; `None`: no such category.
pub fn budget_kind(key: &str) -> Option<bool> {
    let variable = VARIABLE_CATEGORIES.contains(&key) || key.starts_with(PERSONAL_SPENDING);
    (variable || BILL_CATEGORIES.contains(&key)).then_some(variable)
}

/// Budget categories in their stored form (SCHEMA §2.9): known keys once each, `kind` from the key.
fn categories(v: Option<&Value>) -> ApiResult<Value> {
    let bad = || invalid("categories");
    let amount = |c: &Value, k: &str| -> ApiResult<String> {
        let t = match c.get(k) {
            None | Some(Value::Null) => "0".to_string(),
            Some(Value::String(t)) => t.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => return Err(bad()),
        };
        rules::money(&t).filter(|m| *m >= 0).map(|_| t).ok_or_else(bad)
    };
    let mut seen = std::collections::HashSet::new();
    let mut out = vec![];
    for c in v.and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]) {
        let key = c.get("key").and_then(Value::as_str).ok_or_else(bad)?;
        let variable = budget_kind(key).filter(|_| seen.insert(key)).ok_or_else(bad)?;
        let spent = amount(c, "manual_spent")?;
        out.push(json!({
            "key": key,
            "kind": if variable { "variable" } else { "bill" },
            "target": amount(c, "target")?,
            "manual_spent": if variable { spent } else { "0".into() },
        }));
    }
    Ok(Value::Array(out))
}

// ---- Bills ----

pub fn is_member(tx: &Transaction<'_>, household_id: &str, user_id: &str) -> rusqlite::Result<bool> {
    tx.query_row("SELECT 1 FROM household_members WHERE household_id = ?1 AND user_id = ?2", [household_id, user_id], |_| Ok(()))
        .optional()
        .map(|r| r.is_some())
}

/// Who a bill is tagged to, while that person is still a member.
pub fn person_of(tx: &Transaction<'_>, bill: &Record) -> rusqlite::Result<Option<String>> {
    match bill.str("person_user_id") {
        Some(u) if is_member(tx, &bill.household_id, u)? => Ok(Some(u.to_string())),
        _ => Ok(None),
    }
}

/// `(paid_date, amount)` of a bill's live payments. They are always shared, as their bill is.
pub fn payments(tx: &Transaction<'_>, bill_id: &str) -> rusqlite::Result<Vec<(String, String)>> {
    let mut st = tx.prepare("SELECT paid_date, amount FROM bill_payments WHERE bill_id = ?1 AND deleted_utc IS NULL")?;
    let rows = st.query_map([bill_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect();
    rows
}

fn date_in(tz: &str, t: time::OffsetDateTime) -> String {
    rules::fmt_date(homebrew_server::jobs::to_home_zone(tz, t).date())
}

/// The home-zone date of a stored instant.
fn home_date(st: &State, utc: &str) -> String {
    homebrew_server::clock::parse_utc(utc).map(|t| date_in(&st.cfg.timezone, t)).unwrap_or_else(|| st.today())
}

/// The day it is at `at` where the bill is: its own zone when it names a real one, else the home zone.
fn bill_today(st: &State, m: &Map<String, Value>, at: time::OffsetDateTime) -> String {
    let zone = s(m, "recurrence_timezone").filter(|z| jiff::tz::TimeZone::get(z).is_ok());
    date_in(zone.unwrap_or(&st.cfg.timezone), at)
}

/// A stored bill's `(next_due_date, what the rule gives at the time `at`)`: used by writes, the
/// daily scan and `check`.
pub fn computed_due(tx: &Transaction<'_>, st: &State, id: &str, at: time::OffsetDateTime) -> rusqlite::Result<Option<(Option<String>, Option<String>)>> {
    let rt = st.app.record("bill").expect("bill");
    let Some(rec) = records::load(tx, rt, id)? else { return Ok(None) };
    let want = rules::next_due(&rec.fields, &payments(tx, id)?, &home_date(st, &rec.created_utc), &bill_today(st, &rec.fields, at));
    Ok(Some((rec.str("next_due_date").map(str::to_string), want)))
}

/// Recompute one bill's due date; a change takes a fresh change number.
pub fn recompute_due(tx: &Transaction<'_>, st: &State, id: &str) -> rusqlite::Result<bool> {
    let Some((have, want)) = computed_due(tx, st, id, st.clock.now())? else { return Ok(false) };
    if have == want {
        return Ok(false);
    }
    let seq = homebrew_server::db::next_change_seq(tx)?;
    tx.execute("UPDATE bills SET next_due_date = ?2, change_seq = ?3 WHERE id = ?1", params![id, want, seq])?;
    Ok(true)
}

// ---- Reading what a caller can see ----

/// Live rows of type `t` in a household that the caller can see and that match `cond`.
pub fn visible_rows(tx: &Transaction<'_>, st: &State, caller: &Caller, household_id: &str, t: &str, cond: &str, args: Vec<SqlValue>, order: &str) -> rusqlite::Result<Vec<Record>> {
    let rt = st.app.record(t).expect("registered type");
    let (vis, vp) = records::visible_clause(caller);
    let mut p = vec![SqlValue::Text(household_id.into())];
    p.extend(args);
    p.extend(vp);
    let cols = rt.select_cols().split(", ").map(|c| format!("r.{c}")).collect::<Vec<_>>().join(", ");
    let sql = format!("SELECT {cols} FROM {} r WHERE r.household_id = ? AND r.deleted_utc IS NULL AND ({cond}) AND {vis} ORDER BY {order}", rt.table);
    let mut stmt = tx.prepare(&sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(p), |r| records::row_to_record(rt, r))?.collect();
    rows
}

/// A record of this app the caller can see, by type and id.
pub fn visible_record(tx: &Transaction<'_>, st: &State, caller: &Caller, t: &str, id: &str) -> rusqlite::Result<Option<Record>> {
    let Some(rt) = st.app.record(t) else { return Ok(None) };
    match records::load(tx, rt, id)? {
        Some(r) if records::can_see(tx, caller, &r)? => Ok(Some(r)),
        _ => Ok(None),
    }
}
