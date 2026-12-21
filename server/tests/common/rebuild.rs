//! [F3] The import undone: rebuilds each payload from what the server answers, with the inverse of
//! SCHEMA §8.5 written out here on its own, so a mistake in the importer's mapping can't hide.
#![allow(dead_code)]

use super::*;
use std::collections::HashMap;

/// (payload key, answer field, how to turn it back)
type Keys = &'static [(&'static str, &'static str, char)];

// '=' as is · '$' money string to number · 'd' date to New York midnight · 't' instant to ms · 'r' reference to old id
const BILLER: Keys = &[("name", "name", '='), ("linkedBillId", "linked_bill_id", 'r'), ("isArchived", "is_archived", '='), ("normalizedName", "normalized_name", '=')];
const BILL: Keys = &[
    ("name", "name", '='), ("amount", "amount", '$'), ("subcategory", "subcategory", '='), ("category", "legacy_category", '='),
    ("frequency", "frequency", '='), ("dueDay", "due_day", '='), ("autoPay", "auto_pay", '='), ("renewalDateMillis", "renewal_date", 'd'),
    ("initialPurchaseDateMillis", "initial_purchase_date", 'd'), ("recurrenceUnit", "recurrence_unit", '='),
    ("recurrenceIntervalCount", "recurrence_interval_count", '='), ("recurrenceTimezone", "recurrence_timezone", '='),
    ("isRecurring", "is_recurring", '='), ("rateValidUntilMillis", "rate_valid_until", 'd'), ("isCancelled", "is_cancelled", '='),
    ("cancelledAt", "cancelled_utc", 't'), ("statusHistory", "status_history", '='), ("accountName", "account_name", '='),
    ("notes", "notes", '='), ("isPaid", "is_paid", '='), ("lastPaidDate", "last_paid_date", 'd'),
    ("creditCardDetails", "credit_card_details", '='), ("linkedBillerId", "company_id", 'r'), ("billerName", "biller_name", '='),
    ("linkedCreditAccountId", "credit_account_id", 'r'), ("payFromBankAccountId", "pay_from_bank_account_id", 'r'),
    ("payFromCreditAccountId", "pay_from_credit_account_id", 'r'),
];
const PAYMENT: Keys = &[("date", "paid_date", 'd'), ("amount", "amount", '$')];
const CREDIT: Keys = &[
    ("name", "name", '='), ("type", "account_type", '='), ("institution", "institution", '='), ("accountNumberLast4", "account_number_last4", '='),
    ("apr", "apr", '='), ("standardApr", "standard_apr", '='), ("promotionalApr", "promotional_apr", '='),
    ("promotionalAprEndDate", "promotional_apr_end_date", 'd'), ("promotionAppliesTo", "promotion_applies_to", '='),
    ("deferredInterest", "deferred_interest", '='), ("currentBalance", "current_balance", '$'),
    ("statementBalanceAsOfMillis", "statement_balance_as_of_utc", 't'), ("statementAmountDue", "statement_amount_due", '$'),
    ("dueDay", "due_day", '='), ("creditLimit", "credit_limit", '$'), ("minimumPaymentType", "minimum_payment_type", '='),
    ("minimumPaymentValue", "minimum_payment_value", '='), ("originalPrincipal", "original_principal", '$'), ("termMonths", "term_months", '='),
    ("monthlyPaymentAmount", "monthly_payment_amount", '$'), ("startDate", "start_date", 'd'), ("endDate", "end_date", 'd'),
    ("annualFeeAmount", "annual_fee_amount", '$'), ("annualFeeRenewalDateMillis", "annual_fee_renewal_date", 'd'),
    ("annualFeeFrequency", "annual_fee_frequency", '='), ("homePrice", "home_price", '$'), ("annualPropertyTax", "annual_property_tax", '$'),
    ("annualHomeInsurance", "annual_home_insurance", '$'), ("monthlyHoa", "monthly_hoa", '$'), ("monthlyPmi", "monthly_pmi", '$'),
    ("extraMonthlyPrincipal", "extra_monthly_principal", '$'), ("propertyTaxEscrowed", "property_tax_escrowed", '='),
    ("homeInsuranceEscrowed", "home_insurance_escrowed", '='), ("hoaEscrowed", "hoa_escrowed", '='), ("pmiEscrowed", "pmi_escrowed", '='),
    ("linkedBillId", "payment_bill_id", 'r'), ("annualFeeLinkedBillId", "annual_fee_bill_id", 'r'),
    ("linkedPropertyTaxBillId", "property_tax_bill_id", 'r'), ("linkedHomeInsuranceBillId", "home_insurance_bill_id", 'r'),
    ("linkedHoaBillId", "hoa_bill_id", 'r'), ("linkedPmiBillId", "pmi_bill_id", 'r'), ("notes", "notes", '='),
    ("simplefinAccountKey", "simplefin_account_key", '='), ("simplefinBalance", "simplefin_balance", '$'),
    ("simplefinBalanceAsOf", "simplefin_balance_as_of_utc", 't'),
];
const BANK: Keys = &[
    ("name", "name", '='), ("type", "account_type", '='), ("balance", "balance", '$'), ("availableBalance", "available_balance", '$'),
    ("balanceAsOf", "balance_as_of_utc", 't'), ("simplefinAccountKey", "simplefin_account_key", '='),
];
const BTC: Keys = &[("name", "name", '='), ("sats", "sats", '='), ("retirement", "retirement", '='), ("notes", "notes", '=')];
const CASH: Keys = &[("name", "name", '='), ("amount", "amount", '$'), ("notes", "notes", '=')];
const GOAL: Keys = &[
    ("name", "name", '='), ("category", "category", '='), ("targetAmount", "target_amount", '$'), ("currentAmount", "current_amount", '$'),
    ("monthlyContribution", "monthly_contribution", '$'), ("targetDate", "target_date", 'd'), ("notes", "notes", '='), ("color", "color", '='),
];
const BUDGET: Keys = &[("periodMonth", "period_month", '='), ("categoryBudgets", "categories", 'c')];
const SALARY: Keys = &[
    ("name", "name", '='), ("payType", "pay_type", '='), ("hourlyRate", "hourly_rate", '$'), ("annualSalary", "annual_salary", '$'),
    ("standardHoursPerPeriod", "standard_hours_per_period", '='), ("overtimeHours", "overtime_hours", '='),
    ("overtimeMultiplier", "overtime_multiplier", '='), ("payFrequency", "pay_frequency", '='), ("filingStatus", "filing_status", '='),
    ("state", "state", '='), ("county", "county", '='), ("allowances", "allowances", '='), ("preTaxDeductions", "pre_tax_deductions", '='),
    ("postTaxDeductions", "post_tax_deductions", '='), ("directDeposits", "direct_deposits", '='), ("taxOverrides", "tax_overrides", '='),
    ("firstPaydayOfYearMillis", "first_payday_of_year", 'd'),
];
const RAISE: Keys = &[
    ("effectiveDate", "effective_date", 'd'), ("payType", "pay_type", '='), ("hourlyRate", "hourly_rate", '$'),
    ("annualSalary", "annual_salary", '$'), ("standardHoursPerPeriod", "standard_hours_per_period", '='), ("note", "note", '='),
];
const CHECK: Keys = &[
    ("payDate", "pay_date", 'd'), ("grossPay", "gross_pay", '$'), ("netPay", "net_pay", '$'), ("totalTaxes", "total_taxes", '$'),
    ("totalPreTaxDeductions", "total_pre_tax_deductions", '$'), ("totalPostTaxDeductions", "total_post_tax_deductions", '$'),
    ("overtimeHours", "overtime_hours", '='), ("notes", "notes", '='), ("earnings", "earnings", '='), ("taxes", "taxes", '='),
    ("preTaxDeductions", "pre_tax_deductions", '='), ("postTaxDeductions", "post_tax_deductions", '='),
    ("employerContributions", "employer_contributions", '='), ("autoGenerated", "auto_generated", '='),
];

/// EF type → (record type, its keys).
pub fn target(ty: &str) -> Option<(&'static str, Keys)> {
    Some(match ty {
        "biller" => ("company", BILLER),
        "bill" => ("bill", BILL),
        "credit" => ("credit_account", CREDIT),
        "settings/bank" => ("bank_account", BANK),
        "btc" => ("btc_wallet", BTC),
        "cash" => ("cash_holding", CASH),
        "goal" => ("goal", GOAL),
        "budget" => ("monthly_budget", BUDGET),
        "salary" => ("paycheck_settings", SALARY),
        _ => return None,
    })
}

fn num(s: &Value) -> Value {
    s.as_str().map(|t| serde_json::from_str(t).unwrap()).unwrap_or(Value::Null)
}
fn ms(s: &Value) -> Value {
    s.as_str().map(|t| json!(t.parse::<jiff::Timestamp>().unwrap().as_millisecond())).unwrap_or(Value::Null)
}

pub struct Rebuilder<'a> {
    pub ts: &'a TestServer,
    pub who: &'a Person,
    /// New id → the id the payloads used.
    pub old: HashMap<String, String>,
}

impl<'a> Rebuilder<'a> {
    pub fn new(ts: &'a TestServer, who: &'a Person) -> Self {
        let old = ts.sql(|c| {
            c.prepare("SELECT target_id, old_id FROM import_items WHERE target_id IS NOT NULL AND outcome = 'written'")
                .unwrap()
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        });
        Rebuilder { ts, who, old }
    }

    fn fields(&self, rec: &Value, keys: Keys, out: &mut serde_json::Map<String, Value>) -> Value {
        let ext = rec["extensions"].as_object().cloned().unwrap_or_default();
        let notes = ext.get("org.fiatlife.import").cloned().unwrap_or(json!({}));
        for (k, col, how) in keys {
            let v = &rec[*col];
            let back = match how {
                '=' => v.clone(),
                '$' => num(v),
                'd' => v.as_str().map(|d| json!(super::export::ny(d))).unwrap_or(Value::Null),
                't' => ms(v),
                'r' => v.as_str().map(|i| json!(self.old[i])).unwrap_or(Value::Null),
                'c' => Value::Array(v.as_array().unwrap().iter().map(|c| json!({"key": c["key"], "kind": c["kind"], "target": num(&c["target"]), "manualSpent": num(&c["manual_spent"])})).collect()),
                _ => unreachable!(),
            };
            out.insert(k.to_string(), back);
        }
        for (k, v) in ext {
            if !k.starts_with("org.") {
                out.insert(k, v);
            }
        }
        notes
    }

    /// Put back what the importer noted: keys that weren't there, nulls, and exact originals.
    fn notes(&self, notes: &Value, out: &mut serde_json::Map<String, Value>) {
        for group in ["ms", "enum", "dangling", "sent", "unmapped"] {
            for (k, v) in notes[group].as_object().into_iter().flatten() {
                out.insert(k.clone(), v.clone());
            }
        }
        for (k, v) in notes["exact"].as_object().into_iter().flatten() {
            let n: Value = serde_json::from_str(v.as_str().unwrap()).unwrap_or(v.clone());
            if k.contains('/') {
                let mut root = Value::Object(std::mem::take(out));
                *root.pointer_mut(&format!("/{k}")).unwrap_or_else(|| panic!("no {k}")) = n;
                *out = root.as_object().unwrap().clone();
            } else {
                out.insert(k.clone(), n);
            }
        }
        for k in notes["null"].as_array().into_iter().flatten() {
            out.insert(k.as_str().unwrap().into(), Value::Null);
        }
        for k in notes["absent"].as_array().into_iter().flatten() {
            out.shift_remove(k.as_str().unwrap());
        }
    }

    async fn children(&self, plural: &str, by: &str, parent: &str, keys: Keys) -> Vec<Value> {
        let mut all = vec![];
        let mut cursor = String::new();
        loop {
            let p = self.ts.get(&format!("/api/v1/households/home/{plural}?{by}={parent}&limit=200{cursor}"), b(self.who)).await;
            assert_eq!(p.code(), 200, "{}", p.json);
            all.extend(p.json[plural.replace('-', "_")].as_array().unwrap().clone());
            match p.json["next_cursor"].as_str() {
                Some(c) => cursor = format!("&cursor={c}"),
                None => break,
            }
        }
        let ext = |r: &Value| ts_ext(r);
        all.sort_by_key(|r| ext(r).as_u64().expect("position"));
        let mut out = vec![];
        for r in &all {
            let mut m = serde_json::Map::new();
            let notes = self.fields(r, keys, &mut m);
            if plural != "bill-payments" {
                m.insert("id".into(), json!(r["external_id"].as_str().map(|e| e.rsplit('/').next().unwrap().to_string())));
            }
            if plural == "paychecks" {
                let f = &r["files"][0];
                m.insert("attachmentHash".into(), f["sha256"].clone());
                m.insert("attachmentLabel".into(), f["name"].clone());
            }
            self.notes(&notes, &mut m);
            out.push(Value::Object(m));
        }
        out
    }

    /// The payload a record came from.
    pub async fn payload(&self, ty: &str, id: &str) -> Value {
        let (t, keys) = target(ty).unwrap();
        let r = self.ts.get(&url("home", t, id), b(self.who)).await;
        assert_eq!(r.code(), 200, "{ty} {id}");
        let mut m = serde_json::Map::new();
        let notes = self.fields(&r.json, keys, &mut m);
        m.insert("id".into(), json!(self.old[id]));
        m.insert("createdAt".into(), ms(&r.json["created_utc"]));
        m.insert("updatedAt".into(), ms(&r.json["updated_utc"]));
        if ty == "bill" || ty == "credit" {
            let f = |role: &str| r.json["files"].as_array().unwrap().iter().filter(|f| f["role"] == role).cloned().collect::<Vec<_>>();
            m.insert("attachmentHashes".into(), f("attachment").iter().map(|f| f["sha256"].clone()).collect());
            m.insert("statementEntries".into(), f("statement").iter().map(|f| json!({"hash": f["sha256"], "addedAt": ms(&f["meta"]["added_utc"]), "label": f["name"]})).collect());
        }
        if ty == "bill" {
            m.insert("paymentHistory".into(), Value::Array(self.children("bill-payments", "bill_id", id, PAYMENT).await));
        }
        if ty == "salary" {
            m.insert("payRateHistory".into(), Value::Array(self.children("pay-changes", "paycheck_settings_id", id, RAISE).await));
            m.insert("paycheckLog".into(), Value::Array(self.children("paychecks", "paycheck_settings_id", id, CHECK).await));
        }
        self.notes(&notes, &mut m);
        Value::Object(m)
    }
}

fn ts_ext(r: &Value) -> Value {
    r["extensions"]["org.fiatlife.import"]["position"].clone()
}

/// Equal as JSON, numbers by value and key order ignored; else where they differ.
pub fn differs(a: &Value, b: &Value, at: &str) -> Option<String> {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => (x.as_f64() != y.as_f64()).then(|| format!("{at}: {x} is not {y}")),
        (Value::Array(x), Value::Array(y)) => {
            if x.len() != y.len() {
                return Some(format!("{at}: {} items, not {}", x.len(), y.len()));
            }
            x.iter().zip(y).enumerate().find_map(|(i, (p, q))| differs(p, q, &format!("{at}/{i}")))
        }
        (Value::Object(x), Value::Object(y)) => x
            .iter()
            .find_map(|(k, v)| match y.get(k) {
                Some(w) => differs(v, w, &format!("{at}/{k}")),
                None => Some(format!("{at}/{k}: extra")),
            })
            .or_else(|| y.keys().find(|k| !x.contains_key(*k)).map(|k| format!("{at}/{k}: missing"))),
        _ => (a != b).then(|| format!("{at}: {a} is not {b}")),
    }
}
