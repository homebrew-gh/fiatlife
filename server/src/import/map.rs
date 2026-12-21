//! Payload to rows (SCHEMA §8.4, §8.5). Every rule is reversible: what a column can't hold exactly
//! is noted in `extensions["org.fiatlife.import"]`, and a value no rule accepts is a problem that
//! refuses the run.

use std::collections::{BTreeMap, HashMap, HashSet};

use homebrew_server::records::{Field, ImportRow, Kind, RecordType};
use homebrew_server::State;
use serde_json::{json, Map, Value};

use super::cypherlog::Sub;
use super::json::{Dec, J};
use super::zip::{is_hash, Rec};
use crate::types;

pub const NOTES: &str = "org.fiatlife.import";

type Keys = &'static [(&'static str, &'static str)];

const COMPANY: Keys = &[("name", "name"), ("linkedBillId", "linked_bill_id"), ("isArchived", "is_archived")];
const BILL: Keys = &[
    ("name", "name"), ("amount", "amount"), ("subcategory", "subcategory"), ("category", "legacy_category"), ("frequency", "frequency"),
    ("dueDay", "due_day"), ("autoPay", "auto_pay"), ("renewalDateMillis", "renewal_date"), ("initialPurchaseDateMillis", "initial_purchase_date"),
    ("recurrenceUnit", "recurrence_unit"), ("recurrenceIntervalCount", "recurrence_interval_count"), ("recurrenceTimezone", "recurrence_timezone"),
    ("isRecurring", "is_recurring"), ("rateValidUntilMillis", "rate_valid_until"), ("isCancelled", "is_cancelled"), ("cancelledAt", "cancelled_utc"),
    ("statusHistory", "status_history"), ("accountName", "account_name"), ("notes", "notes"), ("isPaid", "is_paid"), ("lastPaidDate", "last_paid_date"),
    ("creditCardDetails", "credit_card_details"), ("linkedBillerId", "company_id"), ("billerName", "biller_name"),
    ("linkedCreditAccountId", "credit_account_id"), ("payFromBankAccountId", "pay_from_bank_account_id"), ("payFromCreditAccountId", "pay_from_credit_account_id"),
];
const PAYMENT: Keys = &[("date", "paid_date"), ("amount", "amount")];
const CREDIT: Keys = &[
    ("name", "name"), ("type", "account_type"), ("institution", "institution"), ("accountNumberLast4", "account_number_last4"), ("apr", "apr"),
    ("standardApr", "standard_apr"), ("promotionalApr", "promotional_apr"), ("promotionalAprEndDate", "promotional_apr_end_date"),
    ("promotionAppliesTo", "promotion_applies_to"), ("deferredInterest", "deferred_interest"), ("currentBalance", "current_balance"),
    ("statementBalanceAsOfMillis", "statement_balance_as_of_utc"), ("statementAmountDue", "statement_amount_due"), ("dueDay", "due_day"),
    ("creditLimit", "credit_limit"), ("minimumPaymentType", "minimum_payment_type"), ("minimumPaymentValue", "minimum_payment_value"),
    ("originalPrincipal", "original_principal"), ("termMonths", "term_months"), ("monthlyPaymentAmount", "monthly_payment_amount"),
    ("startDate", "start_date"), ("endDate", "end_date"), ("annualFeeAmount", "annual_fee_amount"), ("annualFeeRenewalDateMillis", "annual_fee_renewal_date"),
    ("annualFeeFrequency", "annual_fee_frequency"), ("homePrice", "home_price"), ("annualPropertyTax", "annual_property_tax"),
    ("annualHomeInsurance", "annual_home_insurance"), ("monthlyHoa", "monthly_hoa"), ("monthlyPmi", "monthly_pmi"),
    ("extraMonthlyPrincipal", "extra_monthly_principal"), ("propertyTaxEscrowed", "property_tax_escrowed"), ("homeInsuranceEscrowed", "home_insurance_escrowed"),
    ("hoaEscrowed", "hoa_escrowed"), ("pmiEscrowed", "pmi_escrowed"), ("linkedBillId", "payment_bill_id"), ("annualFeeLinkedBillId", "annual_fee_bill_id"),
    ("linkedPropertyTaxBillId", "property_tax_bill_id"), ("linkedHomeInsuranceBillId", "home_insurance_bill_id"), ("linkedHoaBillId", "hoa_bill_id"),
    ("linkedPmiBillId", "pmi_bill_id"), ("notes", "notes"), ("simplefinAccountKey", "simplefin_account_key"), ("simplefinBalance", "simplefin_balance"),
    ("simplefinBalanceAsOf", "simplefin_balance_as_of_utc"),
];
const BANK: Keys = &[
    ("name", "name"), ("type", "account_type"), ("balance", "balance"), ("availableBalance", "available_balance"), ("balanceAsOf", "balance_as_of_utc"),
    ("simplefinAccountKey", "simplefin_account_key"),
];
const BTC: Keys = &[("name", "name"), ("sats", "sats"), ("retirement", "retirement"), ("notes", "notes")];
const CASH: Keys = &[("name", "name"), ("amount", "amount"), ("notes", "notes")];
const GOAL: Keys = &[
    ("name", "name"), ("category", "category"), ("targetAmount", "target_amount"), ("currentAmount", "current_amount"),
    ("monthlyContribution", "monthly_contribution"), ("targetDate", "target_date"), ("notes", "notes"), ("color", "color"),
];
const SALARY: Keys = &[
    ("name", "name"), ("payType", "pay_type"), ("hourlyRate", "hourly_rate"), ("annualSalary", "annual_salary"), ("standardHoursPerPeriod", "standard_hours_per_period"),
    ("overtimeHours", "overtime_hours"), ("overtimeMultiplier", "overtime_multiplier"), ("payFrequency", "pay_frequency"), ("filingStatus", "filing_status"),
    ("state", "state"), ("county", "county"), ("allowances", "allowances"), ("preTaxDeductions", "pre_tax_deductions"), ("postTaxDeductions", "post_tax_deductions"),
    ("directDeposits", "direct_deposits"), ("taxOverrides", "tax_overrides"), ("firstPaydayOfYearMillis", "first_payday_of_year"),
];
const RAISE: Keys = &[
    ("effectiveDate", "effective_date"), ("payType", "pay_type"), ("hourlyRate", "hourly_rate"), ("annualSalary", "annual_salary"),
    ("standardHoursPerPeriod", "standard_hours_per_period"), ("note", "note"),
];
const CHECK: Keys = &[
    ("payDate", "pay_date"), ("grossPay", "gross_pay"), ("netPay", "net_pay"), ("totalTaxes", "total_taxes"), ("totalPreTaxDeductions", "total_pre_tax_deductions"),
    ("totalPostTaxDeductions", "total_post_tax_deductions"), ("overtimeHours", "overtime_hours"), ("notes", "notes"), ("earnings", "earnings"), ("taxes", "taxes"),
    ("preTaxDeductions", "pre_tax_deductions"), ("postTaxDeductions", "post_tax_deductions"), ("employerContributions", "employer_contributions"),
    ("autoGenerated", "auto_generated"),
];

/// The record type each export type becomes, and its keys.
pub fn target(ef_type: &str) -> Option<(&'static str, Keys)> {
    Some(match ef_type {
        "biller" => ("company", COMPANY),
        "bill" => ("bill", BILL),
        "credit" => ("credit_account", CREDIT),
        "settings/bank" => ("bank_account", BANK),
        "btc" => ("btc_wallet", BTC),
        "cash" => ("cash_holding", CASH),
        "goal" => ("goal", GOAL),
        "budget" => ("monthly_budget", &[]),
        "salary" => ("paycheck_settings", SALARY),
        "cypherlog_subscription" | "subscription_legacy" => ("bill", &[]),
        _ => return None,
    })
}

/// A file a row names.
pub struct FileRef {
    pub row: usize,
    pub role: &'static str,
    pub sha256: String,
    pub name: Option<String>,
    pub meta: Value,
}

/// `needs_look` of the report: list name → `{d_tag, event_id, field?}`.
pub type Looks = BTreeMap<&'static str, Vec<Value>>;
pub const LOOKS: &[&str] = &[
    "problems", "refused", "live_but_deleted_by_kind5", "changed_since_import", "dangling_refs", "unknown_enums", "index_parts", "duplicate_company_names",
    "duplicate_simplefin_keys", "rounded_money", "non_midnight_dates", "unnamed", "filled_in", "budget_categories_dropped", "household_budget_kept", "blossom_url_dropped",
    "unplaced_files", "read_from_tags_only",
];

/// What the run knows that one record doesn't.
pub struct Shared<'a> {
    pub state: &'a State,
    pub tz: jiff::tz::TimeZone,
    /// (record type, old id) → (row id, that row's own old id).
    pub refs: HashMap<(&'static str, String), (String, String)>,
    /// Normalized company names this person already has.
    pub names: HashSet<String>,
    /// (record type, SimpleFIN account key) this person already has.
    pub links: HashSet<(&'static str, String)>,
}

/// One record's rows.
pub struct Mapped {
    pub rows: Vec<ImportRow>,
    pub files: Vec<FileRef>,
    pub looks: Looks,
}

/// Where an old date came from: midnight where the person lives, or some other moment.
pub fn local_date(tz: &jiff::tz::TimeZone, ms: i64) -> Option<(String, bool)> {
    let z = jiff::Timestamp::from_millisecond(ms).ok()?.to_zoned(tz.clone());
    let d = z.date();
    let midnight = d.to_zoned(tz.clone()).is_ok_and(|m| m.timestamp().as_millisecond() == ms);
    (0..=9999).contains(&d.year()).then(|| (d.to_string(), midnight))
}

pub fn utc(ms: i64) -> Option<String> {
    let t = time::OffsetDateTime::from_unix_timestamp_nanos(ms as i128 * 1_000_000).ok()?;
    (1..=9999).contains(&t.year()).then(|| homebrew_server::clock::fmt_utc(t))
}

struct Mapper<'a, 'b> {
    sh: &'a mut Shared<'b>,
    rec: &'a Rec,
    out: Mapped,
}

/// One row being built.
struct Row {
    rt: &'static str,
    /// Where it is in the payload, for the report: "" or "paymentHistory/3/".
    at: String,
    body: Map<String, Value>,
    notes: Map<String, Value>,
}

impl Row {
    fn new(rt: &'static str, at: String) -> Row {
        Row { rt, at, body: Map::new(), notes: Map::new() }
    }
    fn note(&mut self, group: &str, key: &str, v: Value) {
        let g = self.notes.entry(group).or_insert_with(|| json!({}));
        g.as_object_mut().expect("object").insert(key.into(), v);
    }
    fn list(&mut self, group: &str, key: &str) {
        self.notes.entry(group).or_insert_with(|| json!([])).as_array_mut().expect("list").push(json!(key));
    }
    /// Keep the payload's own value beside what the column got.
    fn sent(&mut self, key: &str, v: &J) {
        let v = self.keep(key, v);
        self.note("sent", key, v);
    }
    /// `v` as stored JSON; numbers a float can't hold are noted by their place.
    fn keep(&mut self, key: &str, v: &J) -> Value {
        let mut inexact = Map::new();
        let out = v.value(&super::json::escape(key), &mut inexact);
        for (at, spelled) in inexact {
            self.note("exact", &at, spelled);
        }
        out
    }
}

impl Mapper<'_, '_> {
    fn look(&mut self, list: &'static str, field: Option<String>) {
        let e = entry(self.rec, field);
        self.out.looks.entry(list).or_default().push(e);
    }
    fn problem(&mut self, row: &Row, key: &str) {
        self.look("problems", Some(format!("{}{key}", row.at)));
    }

    /// Map the named keys of `p` onto `row`'s columns.
    fn fields(&mut self, row: &mut Row, keys: Keys, p: &J) {
        let st = self.sh.state.clone();
        let rt = st.app.record(row.rt).expect("registered");
        for (key, col) in keys {
            let f = rt.field(col).expect("column");
            match p.get(key) {
                None => {
                    row.list("absent", key);
                    self.fill(row, f, key);
                }
                Some(J::Null) if f.required => {
                    row.list("null", key);
                    self.fill(row, f, key);
                }
                Some(J::Null) => {
                    row.body.insert(col.to_string(), Value::Null);
                }
                Some(v) => self.field(row, f, key, v),
            }
        }
    }

    /// A column that must have a value and has no default gets one the report names.
    fn fill(&mut self, row: &mut Row, f: &Field, key: &str) {
        if !f.required || f.default.is_some() {
            return;
        }
        let v = match f.kind {
            Kind::Money => json!("0.00"),
            Kind::Date => json!(local_date(&self.sh.tz, self.rec.created_at as i64 * 1000).map(|d| d.0)),
            Kind::Enum(_) => json!("OTHER"),
            _ if key == "name" => return self.unnamed(row),
            _ => Value::Null,
        };
        row.body.insert(f.name.into(), v);
        if key != "subcategory" {
            self.look("filled_in", Some(format!("{}{key}", row.at)));
        }
    }

    fn unnamed(&mut self, row: &mut Row) {
        row.body.insert("name".into(), json!(format!("Unnamed {}", row.rt.replace('_', " "))));
        self.look("unnamed", None);
    }

    fn field(&mut self, row: &mut Row, f: &Field, key: &str, v: &J) {
        let value = match (f.kind, v) {
            (Kind::Text(_), J::Str(s)) if key == "name" && s.trim().is_empty() => {
                row.sent(key, v);
                return self.unnamed(row);
            }
            (Kind::Text(_), J::Str(s)) if key == "color" => {
                let ok = s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit());
                if !ok {
                    row.sent(key, v);
                    return self.look("unknown_enums", Some(format!("{}{key}", row.at)));
                }
                Some(json!(s))
            }
            (Kind::Text(max), J::Str(s)) => (s.chars().count() <= max && !s.chars().any(char::is_control)).then(|| json!(s)),
            (Kind::LongText(max), J::Str(s)) => (s.chars().count() <= max && !homebrew_server::util::has_controls(s, true)).then(|| json!(s)),
            (Kind::Bool, J::Bool(b)) => Some(json!(b)),
            (Kind::Int { min, max }, J::Num(_)) => v.int().filter(|n| (min..=max).contains(n)).map(|n| json!(n)),
            (Kind::Real { min, max }, J::Num(_)) => {
                let n = row.keep(key, v);
                n.as_f64().filter(|x| (min..=max).contains(x)).map(|x| json!(x))
            }
            (Kind::Money, J::Num(n)) => Dec::parse(n).and_then(|d| d.money()).map(|(m, exact)| {
                if !exact {
                    row.note("exact", key, json!(n));
                    self.look("rounded_money", Some(format!("{}{key}", row.at)));
                }
                json!(m)
            }),
            (Kind::Date | Kind::Timestamp, J::Num(_)) => v.int().and_then(|ms| {
                // Both apps read 0 as "not set".
                if ms == 0 && !f.required {
                    row.note("ms", key, json!(0));
                    return Some(Value::Null);
                }
                if matches!(f.kind, Kind::Timestamp) {
                    return utc(ms).map(Value::String);
                }
                let (d, midnight) = local_date(&self.sh.tz, ms)?;
                if !midnight {
                    row.note("ms", key, json!(ms));
                    self.look("non_midnight_dates", Some(format!("{}{key}", row.at)));
                }
                Some(json!(d))
            }),
            (Kind::Enum(allowed), J::Str(s)) => {
                if allowed.contains(&s.as_str()) {
                    Some(json!(s))
                } else {
                    row.note("enum", key, json!(s));
                    // Android reads bank types in any case.
                    let upper = s.to_uppercase();
                    if allowed.contains(&upper.as_str()) {
                        Some(json!(upper))
                    } else {
                        if !s.is_empty() {
                            self.look("unknown_enums", Some(format!("{}{key}", row.at)));
                        }
                        Some(f.default.clone().unwrap_or(if f.required { json!("OTHER") } else { Value::Null }))
                    }
                }
            }
            (Kind::Ref(t), J::Str(s)) => Some(self.reference(row, t, key, s)),
            (Kind::JsonList, J::Arr(a)) => a.iter().all(|x| matches!(x, J::Obj(_))).then(|| row.keep(key, v)).filter(fits),
            (Kind::JsonObject, J::Obj(_)) => Some(row.keep(key, v)).filter(fits),
            _ => None,
        };
        match value {
            Some(v) => {
                row.body.insert(f.name.into(), v);
            }
            None => self.problem(row, key),
        }
    }

    /// T5: the row an old id became, or NULL and a note.
    fn reference(&mut self, row: &mut Row, t: &'static str, key: &str, old: &str) -> Value {
        if old.is_empty() {
            row.note("sent", key, json!(""));
            return Value::Null;
        }
        match self.sh.refs.get(&(t, old.to_string())) {
            Some((id, own)) => {
                if own != old {
                    row.note("sent", key, json!(old));
                }
                json!(id)
            }
            None => {
                row.note("dangling", key, json!(old));
                self.look("dangling_refs", Some(format!("{}{key}", row.at)));
                Value::Null
            }
        }
    }

    /// Payload keys no column takes: kept as they are, or under `unmapped` when the name is one the
    /// server uses itself.
    fn unknown(&mut self, row: &mut Row, p: &J, taken: &[&str], keys: Keys) {
        let J::Obj(o) = p else { return };
        let st = self.sh.state.clone();
        let rt = st.app.record(row.rt).expect("registered");
        for (k, v) in o {
            if taken.contains(&k.as_str()) || keys.iter().any(|(n, _)| n == k) {
                continue;
            }
            let v = row.keep(k, v);
            if reserved(rt, k) {
                row.note("unmapped", k, v);
            } else {
                row.body.insert(k.clone(), v);
            }
        }
    }

    fn push(&mut self, mut row: Row, id: String, part: &str, times: (String, String), position: Option<usize>) -> usize {
        if let Some(p) = position {
            row.notes.insert("position".into(), json!(p));
        }
        if !row.notes.is_empty() {
            row.body.insert(NOTES.into(), Value::Object(row.notes));
        }
        let part = if part.is_empty() { String::new() } else { format!("/{part}") };
        self.out.rows.push(ImportRow {
            rtype: row.rt.into(),
            id,
            external_id: format!("nostr:{}{part}", self.rec.event_id),
            created_utc: times.0,
            updated_utc: times.1,
            body: row.body,
        });
        self.out.rows.len() - 1
    }

    /// `createdAt` and `updatedAt`, else the event's own time.
    fn times(&mut self, row: &mut Row, p: &J) -> (String, String) {
        let event = utc(self.rec.created_at as i64 * 1000).unwrap_or_else(|| self.sh.state.now());
        let mut one = |key: &str| match p.get(key) {
            None => {
                row.list("absent", key);
                event.clone()
            }
            Some(v) => v.int().filter(|ms| *ms > 0).and_then(utc).unwrap_or_else(|| {
                row.sent(key, v);
                event.clone()
            }),
        };
        (one("createdAt"), one("updatedAt"))
    }

    /// The row's old id (`data.id`), noted when the payload's differs from what references use.
    fn old_id(&mut self, row: &mut Row, p: &J, old: &str) {
        match p.get("id") {
            None => row.list("absent", "id"),
            Some(J::Str(s)) if s == old => {}
            Some(v) => row.sent("id", v),
        }
    }

    /// `attachmentHashes` and `statementEntries` as files. A list that isn't plainly rebuildable
    /// from its files is kept as well.
    fn attachments(&mut self, row: &mut Row, p: &J, index: usize) {
        for (key, role) in [("attachmentHashes", "attachment"), ("statementEntries", "statement")] {
            let Some(v) = p.get(key) else {
                row.list("absent", key);
                continue;
            };
            let (mut plain, mut seen) = (matches!(v, J::Arr(_)), HashSet::new());
            for e in v.arr().unwrap_or(&[]) {
                let raw = if role == "attachment" { e.str() } else { e.get("hash").and_then(J::str) }.unwrap_or("");
                let sha = raw.trim().to_lowercase();
                if !is_hash(&sha) || !seen.insert(sha.clone()) {
                    plain = false;
                    continue;
                }
                plain &= sha == raw;
                let (mut name, mut meta) = (None, json!({}));
                if role == "statement" {
                    name = e.get("label").and_then(J::str).filter(|l| label_ok(l)).map(str::to_string);
                    let added = e.get("addedAt").and_then(J::int).filter(|ms| *ms > 0).and_then(utc);
                    plain &= name.is_some() && added.is_some() && matches!(e, J::Obj(o) if o.len() == 3);
                    if let Some(a) = added {
                        meta = json!({"added_utc": a});
                    }
                }
                self.out.files.push(FileRef { row: index, role, sha256: sha, name, meta });
            }
            if !plain {
                row.sent(key, v);
            }
        }
    }

    /// A list of entries that each become a row, or `None` when it isn't one.
    fn entries<'p>(&mut self, row: &mut Row, p: &'p J, key: &str) -> &'p [J] {
        match p.get(key) {
            None => row.list("absent", key),
            Some(J::Null) => row.list("null", key),
            Some(J::Arr(a)) if a.iter().all(|e| matches!(e, J::Obj(_))) => return a,
            Some(_) => self.problem(row, key),
        }
        &[]
    }

    /// The parts that name each entry: its own id when every one has a usable one of its own, else
    /// its place in the list.
    fn parts(&mut self, list: &[J], key: &str) -> Vec<String> {
        let mut count: HashMap<&str, usize> = HashMap::new();
        for e in list {
            *count.entry(e.get("id").and_then(J::str).unwrap_or("")).or_default() += 1;
        }
        let usable = |id: &str| (1..=100).contains(&id.len()) && !id.starts_with('#') && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b)) && count[id] == 1;
        let parts: Vec<String> = list.iter().enumerate().map(|(i, e)| e.get("id").and_then(J::str).filter(|id| usable(id)).map_or(format!("#{i}"), str::to_string)).collect();
        if parts.iter().any(|p| p.starts_with('#')) {
            self.look("index_parts", Some(key.into()));
        }
        parts
    }

    /// Hashes under fields nobody maps, whose bytes are in the zip: named, since nothing keeps them.
    fn unplaced(&mut self, p: &J, blobs: &HashMap<String, Vec<u8>>) {
        let placed: HashSet<String> = self.out.files.iter().map(|f| f.sha256.clone()).collect();
        let mut hit = false;
        p.clone().strings("", &mut |_, s| hit |= blobs.contains_key(s.as_str()) && !placed.contains(s.as_str()));
        if hit {
            self.look("unplaced_files", None);
        }
    }
}

fn fits(v: &Value) -> bool {
    v.to_string().len() <= 64 * 1024
}

fn label_ok(l: &str) -> bool {
    l.chars().count() <= 200 && !l.chars().any(char::is_control)
}

/// Names a payload can't use for an unknown field: the type's own, the crate's, and ours.
fn reserved(rt: &RecordType, k: &str) -> bool {
    const CRATE: &[&str] = &[
        "id", "ref", "household", "household_id", "owner_user_id", "version", "change_seq", "created_utc", "updated_utc", "deleted_utc", "deleted", "created_by",
        "updated_by", "extensions", "extensions_json", "expected_version", "links", "type", "pos", "visibility", "external_id", "files",
    ];
    rt.field(k).is_some() || CRATE.contains(&k) || k.starts_with("org.")
}

pub fn entry(r: &Rec, field: Option<String>) -> Value {
    let mut e = json!({"d_tag": r.d, "event_id": r.event_id});
    if let Some(f) = field {
        e["field"] = json!(f);
    }
    e
}

/// Android's and the web's `fromLegacyCategory`.
fn from_legacy_category(c: &str) -> &str {
    match c {
        "CABLE_STREAMING" => "STREAMING",
        "SUBSCRIPTION" => "OTHER_SUBSCRIPTION",
        c if types::SUBCATEGORIES.contains(&c) => c,
        _ => "OTHER",
    }
}

/// Map a live FiatLife record whose main row gets `id`; `old` is the id references use for it.
pub fn record(sh: &mut Shared<'_>, rec: &Rec, id: &str, old: &str, blobs: &HashMap<String, Vec<u8>>) -> Mapped {
    let (rt, keys) = target(&rec.ty).expect("a mapped type");
    let mut m = Mapper { sh, rec, out: Mapped { rows: vec![], files: vec![], looks: Looks::new() } };
    let mut row = Row::new(rt, String::new());
    let Some(p @ J::Obj(_)) = &rec.data else {
        m.look("problems", Some("data".into()));
        return m.out;
    };
    m.fields(&mut row, keys, p);
    m.old_id(&mut row, p, old);
    let times = m.times(&mut row, p);
    let mut taken = vec!["id", "createdAt", "updatedAt"];
    match rt {
        "company" => {
            taken.push("normalizedName");
            // The server names it; two companies the app told apart by id get " (2)" (types.rs).
            let base = types::normalize_name(row.body.get("name").and_then(Value::as_str).unwrap_or(""));
            let n = types::free_name(&base, |n| Ok::<_, ()>(m.sh.names.contains(n))).unwrap_or_default();
            if n != base {
                m.look("duplicate_company_names", None);
            }
            match p.get("normalizedName") {
                None => row.list("absent", "normalizedName"),
                Some(J::Str(s)) if *s == n => {}
                Some(v) => row.sent("normalizedName", v),
            }
            m.sh.names.insert(n);
        }
        "bill" => {
            taken.extend(["attachmentHashes", "statementEntries", "paymentHistory"]);
            let known = p.get("subcategory").and_then(J::str).is_some_and(|s| types::SUBCATEGORIES.contains(&s.to_uppercase().as_str()));
            if !known {
                let c = p.get("category").and_then(J::str).unwrap_or("OTHER");
                row.body.insert("subcategory".into(), json!(from_legacy_category(c)));
            }
            m.attachments(&mut row, p, 0);
            let list = m.entries(&mut row, p, "paymentHistory");
            m.unknown(&mut row, p, &taken, keys);
            m.push(row, id.into(), "", times.clone(), None);
            for (i, e) in list.iter().enumerate() {
                let mut r = Row::new("bill_payment", format!("paymentHistory/{i}/"));
                r.body.insert("bill_id".into(), json!(id));
                m.fields(&mut r, PAYMENT, e);
                m.unknown(&mut r, e, &[], PAYMENT);
                m.push(r, homebrew_server::util::new_id(), &format!("payment/#{i}"), times.clone(), Some(i));
            }
            m.unplaced(p, blobs);
            return m.out;
        }
        "paycheck_settings" => {
            taken.extend(["payRateHistory", "paycheckLog"]);
            let raises = m.entries(&mut row, p, "payRateHistory");
            let checks = m.entries(&mut row, p, "paycheckLog");
            m.unknown(&mut row, p, &taken, keys);
            m.push(row, id.into(), "", times.clone(), None);
            for (list, key, rt, part, keys) in [(raises, "payRateHistory", "pay_change", "pay-change", RAISE), (checks, "paycheckLog", "paycheck", "paycheck", CHECK)] {
                for (i, (e, own)) in list.iter().zip(m.parts(list, key)).enumerate() {
                    let mut r = Row::new(rt, format!("{key}/{i}/"));
                    r.body.insert("paycheck_settings_id".into(), json!(id));
                    m.fields(&mut r, keys, e);
                    m.old_id(&mut r, e, &own);
                    let mut taken = vec!["id"];
                    if rt == "paycheck" {
                        taken.extend(["attachmentHash", "attachmentLabel"]);
                        m.paystub(&mut r, e);
                    }
                    m.unknown(&mut r, e, &taken, keys);
                    m.push(r, homebrew_server::util::new_id(), &format!("{part}/{own}"), times.clone(), Some(i));
                }
            }
            m.unplaced(p, blobs);
            return m.out;
        }
        "monthly_budget" => {
            taken.extend(["periodMonth", "categoryBudgets"]);
            m.budget(&mut row, p);
        }
        "credit_account" => {
            taken.extend(["attachmentHashes", "statementEntries"]);
            m.attachments(&mut row, p, 0);
        }
        "bank_account" => {
            // One account per SimpleFIN link (SCHEMA §2.6): the first keeps it.
            if let Some(Value::String(k)) = row.body.get("simplefin_account_key").cloned() {
                if k.is_empty() || !m.sh.links.insert((rt, k.clone())) {
                    row.note("sent", "simplefinAccountKey", json!(k));
                    row.body.insert("simplefin_account_key".into(), Value::Null);
                    if !k.is_empty() {
                        m.look("duplicate_simplefin_keys", None);
                    }
                }
            }
        }
        _ => {}
    }
    m.unknown(&mut row, p, &taken, keys);
    m.push(row, id.into(), "", times, None);
    m.unplaced(p, blobs);
    m.out
}

impl Mapper<'_, '_> {
    fn paystub(&mut self, row: &mut Row, e: &J) {
        let hash = e.get("attachmentHash");
        let sha = hash.and_then(J::str).map(|h| h.trim().to_lowercase()).filter(|h| is_hash(h));
        match hash {
            None => row.list("absent", "attachmentHash"),
            Some(v) if v.str() != sha.as_deref() || matches!(v, J::Num(_) | J::Bool(_) | J::Arr(_) | J::Obj(_)) => row.sent("attachmentHash", v),
            _ => {}
        }
        let label = e.get("attachmentLabel");
        let name = label.and_then(J::str).filter(|l| label_ok(l) && sha.is_some()).map(str::to_string);
        match label {
            None => row.list("absent", "attachmentLabel"),
            Some(J::Null) => {}
            Some(v) if v.str() != name.as_deref() || name.is_none() => row.sent("attachmentLabel", v),
            _ => {}
        }
        if let Some(sha256) = sha {
            let row = self.out.rows.len();
            self.out.files.push(FileRef { row, role: "paystub", sha256, name, meta: json!({}) });
        }
    }

    /// `normalizeBudgetConfig`: known categories once each, amounts at least 0.
    fn budget(&mut self, row: &mut Row, p: &J) {
        let month = p.get("periodMonth").and_then(J::str).filter(|m| m.len() == 7 && crate::rules::parse_date(&format!("{m}-01")).is_some());
        let own = month.map(str::to_string).or_else(|| Some(local_date(&self.sh.tz, self.rec.created_at as i64 * 1000)?.0[..7].to_string()));
        row.body.insert("period_month".into(), json!(own));
        match p.get("periodMonth") {
            None => row.list("absent", "periodMonth"),
            Some(v) if month.is_none() => row.sent("periodMonth", v),
            _ => {}
        }
        let Some(v) = p.get("categoryBudgets") else { return row.list("absent", "categoryBudgets") };
        let list = v.arr().unwrap_or(&[]);
        let (mut out, mut seen, mut dropped, mut exact) = (vec![], HashSet::new(), false, matches!(v, J::Arr(_)));
        for c in list {
            let key = c.get("key").and_then(J::str).unwrap_or("");
            let Some(variable) = types::budget_kind(key).filter(|_| !key.contains(':') && seen.insert(key)) else {
                dropped = true;
                continue;
            };
            let mut amount = |k: &str| {
                let m = c.get(k).and_then(|v| if let J::Num(n) = v { Dec::parse(n)?.money() } else { None }).filter(|(m, _)| !m.starts_with('-'));
                exact &= m.as_ref().is_some_and(|(_, e)| *e);
                m.map_or("0.00".to_string(), |(m, _)| m)
            };
            let (target, spent) = (amount("target"), amount("manualSpent"));
            let spent = if variable { spent } else {
                exact &= spent == "0.00";
                "0.00".into()
            };
            let kind = if variable { "variable" } else { "bill" };
            exact &= c.get("kind").and_then(J::str) == Some(kind) && matches!(c, J::Obj(o) if o.len() == 4);
            out.push(json!({"key": key, "kind": kind, "target": target, "manual_spent": spent}));
        }
        if dropped {
            self.look("budget_categories_dropped", None);
        }
        if dropped || !exact {
            row.sent("categoryBudgets", v);
        }
        row.body.insert("categories".into(), Value::Array(out));
    }
}

/// Map a CypherLog subscription (SCHEMA §8.7): the bill the app shows, with the subscription itself
/// kept whole beside it.
pub fn subscription(sh: &mut Shared<'_>, rec: &Rec, sub: &Sub, id: &str) -> Mapped {
    let mut m = Mapper { sh, rec, out: Mapped { rows: vec![], files: vec![], looks: Looks::new() } };
    let mut row = Row::new("bill", String::new());
    let num = |f: f64| J::Num(f.to_string());
    let opt = |v: &Option<String>| v.clone().map_or(J::Null, J::Str);
    let ms = |v: Option<i64>| v.map_or(J::Null, |n| J::Num(n.to_string()));
    let mut p = vec![
        ("name", J::Str(sub.name.clone())),
        ("amount", num(sub.amount)),
        ("subcategory", J::Str(sub.subcategory.clone())),
        ("frequency", J::Str(sub.frequency.clone())),
        ("recurrenceTimezone", opt(&sub.timezone)),
        ("isRecurring", J::Bool(sub.is_recurring)),
        ("isCancelled", J::Bool(sub.is_cancelled)),
        ("cancelledAt", ms(sub.cancelled_at)),
        ("accountName", J::Str(sub.account_name.clone())),
        ("notes", J::Str(sub.notes.clone())),
        ("isPaid", J::Bool(sub.is_paid)),
        ("lastPaidDate", ms(sub.last_paid)),
        ("billerName", J::Str(sub.biller_name.clone())),
        ("payFromBankAccountId", opt(&sub.bank)),
        ("payFromCreditAccountId", opt(&sub.credit)),
        ("recurrenceUnit", sub.recurrence_unit.map_or(J::Null, |u| J::Str(u.into()))),
    ];
    if (1..=31).contains(&sub.due_day) {
        p.push(("dueDay", J::Num(sub.due_day.to_string())));
    } else {
        m.look("filled_in", Some("dueDay".into()));
    }
    p.push(("recurrenceIntervalCount", J::Num(sub.interval_count.clamp(1, 1000).to_string())));
    let p = J::Obj(p.into_iter().map(|(k, v)| (k.to_string(), v)).collect());
    m.fields(&mut row, BILL, &p);
    // The subscription itself is kept below, so its bill form needs no list of what was missing.
    row.notes.remove("absent");
    for (col, d) in [("renewal_date", &sub.renewal_date), ("initial_purchase_date", &sub.initial_purchase_date), ("rate_valid_until", &sub.rate_valid_until)] {
        row.body.insert(col.into(), json!(d));
    }
    row.body.insert("origin".into(), json!("cypherlog"));
    let data = rec.data.as_ref().map_or(Value::Null, |d| row.keep("org.cypherlog.subscription/data", d));
    row.body.insert(
        "org.cypherlog.subscription".into(),
        json!({"kind": rec.kind, "d_tag": rec.d, "preserved_tags": sub.preserved, "tags": rec.tags, "data": data}),
    );
    let event = utc(rec.created_at as i64 * 1000).unwrap_or_else(|| m.sh.state.now());
    let updated = Some(sub.updated_ms).filter(|n| *n > 0).and_then(utc).unwrap_or_else(|| event.clone());
    let times = (event, updated);
    m.push(row, id.into(), "", times.clone(), None);
    for (i, (date, amount)) in sub.payments.iter().enumerate() {
        let mut r = Row::new("bill_payment", format!("fiatlife_payment/{i}/"));
        r.body.insert("bill_id".into(), json!(id));
        let e = J::Obj(vec![("date".into(), J::Num(date.to_string())), ("amount".into(), num(*amount))]);
        m.fields(&mut r, PAYMENT, &e);
        m.push(r, homebrew_server::util::new_id(), &format!("payment/#{i}"), times.clone(), Some(i));
    }
    m.out
}
