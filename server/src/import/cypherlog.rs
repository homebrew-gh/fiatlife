//! CypherLog subscriptions read as the web app reads them (`apps/web/web/src/lib/cypherlog.ts`,
//! SCHEMA §8.7), JavaScript's loose number and date parsing included, so an imported bill shows
//! what the app shows today.

use std::collections::{BTreeMap, HashSet};

use super::json::J;
use super::zip::Rec;

const PREFIX: &str = "subscription:";

/// Tags that have a place in a bill; the rest are kept as `preserved_tags`.
const MAPPED: &[&str] = &[
    "d", "id", "name", "cost", "amount", "currency", "billing_frequency", "recurrence", "subscription_type", "company_name", "company_id",
    "notes", "alt", "due_day", "renewal_date", "next_due_date", "due_date", "initial_purchase_date", "purchase_date", "anchor_date",
    "start_date", "interval_unit", "interval_count", "timezone", "fiatlife_is_recurring", "fiatlife_rate_valid_until", "fiatlife_is_cancelled",
    "fiatlife_cancelled_at", "fiatlife_is_paid", "fiatlife_last_paid_date", "fiatlife_payment", "fiatlife_pay_from_bank_id",
    "fiatlife_pay_from_credit_id", "schema_version", "updated_at",
];

/// A subscription as a bill.
#[derive(Debug, Clone, Default)]
pub struct Sub {
    pub id: String,
    pub name: String,
    pub amount: f64,
    pub subcategory: String,
    pub frequency: String,
    pub due_day: i64,
    pub renewal_date: Option<String>,
    pub initial_purchase_date: Option<String>,
    pub recurrence_unit: Option<&'static str>,
    pub interval_count: i64,
    pub timezone: Option<String>,
    pub is_recurring: bool,
    pub rate_valid_until: Option<String>,
    pub is_cancelled: bool,
    pub cancelled_at: Option<i64>,
    pub is_paid: bool,
    pub last_paid: Option<i64>,
    /// (date in ms, amount)
    pub payments: Vec<(i64, f64)>,
    pub account_name: String,
    pub biller_name: String,
    pub notes: String,
    pub updated_ms: i64,
    pub bank: Option<String>,
    pub credit: Option<String>,
    pub preserved: BTreeMap<String, Vec<String>>,
}

pub fn raw_id(d: &str) -> String {
    d.replacen(PREFIX, "", 1)
}

struct Tags(Vec<(String, String)>);

impl Tags {
    fn of(tags: &[Vec<String>]) -> Tags {
        Tags(tags.iter().filter(|t| t.len() >= 2).map(|t| (t[0].to_lowercase(), t[1].clone())).collect())
    }
    fn first(&self, k: &str) -> Option<&str> {
        self.0.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }
    /// The first of these tags that is there, even when empty (JavaScript's `??`).
    fn any(&self, keys: &[&str]) -> Option<&str> {
        keys.iter().find_map(|k| self.first(k))
    }
    /// The first that isn't empty (JavaScript's `||`).
    fn full(&self, keys: &[&str]) -> Option<&str> {
        keys.iter().filter_map(|k| self.first(k)).find(|v| !v.is_empty())
    }
    fn trimmed(&self, k: &str) -> &str {
        self.first(k).unwrap_or("").trim()
    }
    fn cost(&self) -> Option<f64> {
        let n = |k| self.first(k).and_then(parse_float);
        n("cost").filter(|c| *c != 0.0).or_else(|| n("amount"))
    }
    fn payments(&self) -> Vec<(i64, f64)> {
        self.0.iter().filter(|(k, _)| k == "fiatlife_payment").filter_map(|(_, v)| {
            let p: Vec<&str> = v.split('|').collect();
            (p.len() == 2).then_some(())?;
            Some((parse_int(p[0])?, parse_float(p[1])?))
        }).collect()
    }
    fn updated_ms(&self) -> i64 {
        self.first("updated_at").and_then(parse_int).and_then(|s| s.checked_mul(1000)).unwrap_or(0)
    }
    fn preserved(&self) -> BTreeMap<String, Vec<String>> {
        let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (k, v) in self.0.iter().filter(|(k, _)| !MAPPED.contains(&k.as_str())) {
            out.entry(k.clone()).or_default().push(v.clone());
        }
        out
    }
    fn alt_is_placeholder(&self) -> bool {
        let a = self.first("alt").unwrap_or("").to_lowercase();
        a.contains("encrypted") && a.contains("subscription data")
    }
    fn alt_name(&self) -> String {
        if self.alt_is_placeholder() {
            return String::new();
        }
        let a = self.first("alt").unwrap_or("");
        let cut = a.get(..13).is_some_and(|p| p.eq_ignore_ascii_case("subscription:"));
        (if cut { &a[13..] } else { a }).trim().to_string()
    }
    fn renderable(&self) -> bool {
        let shown = |k| !self.trimmed(k).is_empty();
        shown("name") || self.cost().is_some() || shown("billing_frequency") || shown("subscription_type") || (shown("alt") && !self.alt_is_placeholder())
    }
}

/// JavaScript's `parseInt(s, 10)`.
pub fn parse_int(s: &str) -> Option<i64> {
    let t = s.trim_start();
    let (neg, t) = t.strip_prefix('-').map_or((false, t.strip_prefix('+').unwrap_or(t)), |t| (true, t));
    let n = t.len() - t.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    t[..n].parse::<i64>().ok().map(|v| if neg { -v } else { v })
}

/// JavaScript's `parseFloat(s)`, finite results only.
pub fn parse_float(s: &str) -> Option<f64> {
    let t = s.trim_start();
    let b = t.as_bytes();
    let digits = |mut i: usize| {
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        i
    };
    let start = matches!(b.first(), Some(b'-' | b'+')) as usize;
    let int = digits(start);
    let mut end = int;
    if b.get(int) == Some(&b'.') {
        end = digits(int + 1);
        if end == int + 1 && int == start {
            return None;
        }
    }
    if end == start {
        return None;
    }
    if matches!(b.get(end), Some(b'e' | b'E')) {
        let sign = end + 1 + matches!(b.get(end + 1), Some(b'-' | b'+')) as usize;
        let e = digits(sign);
        if e > sign {
            end = e;
        }
    }
    t[..end].parse::<f64>().ok().filter(|f| f.is_finite())
}

/// `YYYY-MM-DD` or `MM/DD/YYYY`; a day or month past its end rolls over, as `new Date` does.
fn parse_date(s: Option<&str>) -> Option<String> {
    let s = s?.trim();
    let iso: Vec<&str> = s.split('-').collect();
    let us: Vec<&str> = s.split('/').collect();
    let (y, m, d) = match (iso.len(), us.len()) {
        (3, _) => (iso[0], iso[1], iso[2]),
        (_, 3) => (us[2], us[0], us[1]),
        _ => return None,
    };
    let (y, m, d) = (parse_int(y)?, parse_int(m)?, parse_int(d)?.max(1));
    let y = if (0..100).contains(&y) { y + 1900 } else { y };
    let months = y.checked_mul(12)?.checked_add(m - 1)?;
    let first = format!("{:04}-{:02}-01", months.div_euclid(12), months.rem_euclid(12) + 1);
    // Four-digit years only: `shift_days` refuses the rest.
    (d < 100_000).then(|| crate::rules::shift_days(&first, d - 1))?.filter(|d| d.len() == 10)
}

fn day_of(d: &Option<String>) -> Option<i64> {
    d.as_ref()?.get(8..)?.parse().ok()
}

fn frequency(v: Option<&str>) -> &'static str {
    match v.unwrap_or("").to_lowercase().as_str() {
        "weekly" => "WEEKLY",
        "quarterly" => "QUARTERLY",
        "semi-annually" => "SEMIANNUALLY",
        "annually" | "one-time" => "ANNUALLY",
        _ => "MONTHLY",
    }
}

fn unit(v: Option<&str>) -> Option<&'static str> {
    match v.unwrap_or("").trim().to_lowercase().as_str() {
        "day" | "days" => Some("DAY"),
        "week" | "weeks" => Some("WEEK"),
        "month" | "months" => Some("MONTH"),
        "year" | "years" => Some("YEAR"),
        _ => None,
    }
}

fn subcategory(v: Option<&str>) -> &'static str {
    match v.unwrap_or("").trim().to_lowercase().as_str() {
        "streaming" => "STREAMING",
        "software" => "SOFTWARE",
        "health/wellness" | "health" | "wellness" => "HEALTH_WELLNESS",
        "shopping" => "SHOPPING",
        "vehicle" => "VEHICLE",
        "food" => "FOOD",
        "gaming" => "GAMING",
        "news/media" | "news" | "media" => "NEWS_MEDIA",
        "music" => "MUSIC",
        "home" => "SUB_HOME",
        "finance" => "FINANCE",
        "pet care" | "petcare" => "PET_CARE",
        "education" => "EDUCATION",
        "travel" => "TRAVEL",
        "firearm" | "firearms" | "2a" | "gun" | "guns" => "FIREARM",
        _ => "OTHER_SUBSCRIPTION",
    }
}

fn nonempty(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_string())
}

/// `tagsToBill` and `contentJsonToBill` in one: `obj` is the decrypted content when there is any.
/// The web app reads tags with `??` when they stand alone and `||` after content; both are kept.
fn bill(d: &str, t: &Tags, obj: Option<&J>) -> Sub {
    let text = |keys: &[&str]| -> Option<String> {
        keys.iter().find_map(|k| match obj?.get(k)? {
            J::Str(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
            n @ J::Num(_) => n.f64().map(|f| f.to_string()),
            _ => None,
        })
    };
    let tag = |keys: &[&str]| if obj.is_some() { t.full(keys) } else { t.any(keys) }.map(str::to_string);
    let pick = |json: &[&str], tags: &[&str]| text(json).or_else(|| tag(tags));
    let flag = |k: &str| pick(&[k], &[k]).unwrap_or_default().to_lowercase();
    let int = |k: &str| pick(&[k], &[k]).as_deref().and_then(parse_int);

    let mut name = if obj.is_some() { text(&["name", "subscriptionName", "subscription_name", "title", "description"]).unwrap_or_default() } else { t.trimmed("name").to_string() };
    if name.is_empty() {
        name = t.alt_name();
    }
    let amount = match obj {
        Some(o) => ["cost", "amount", "price", "costAmount", "subscriptionCost"].iter().find_map(|k| match o.get(k)? {
            J::Str(s) => parse_float(s),
            n => n.f64(),
        }),
        None => t.cost(),
    };
    let freq = if obj.is_some() { pick(&["billing_frequency", "billingFrequency", "recurrence"], &["billing_frequency"]) } else { tag(&["billing_frequency", "recurrence"]) };
    let company = pick(&["company_name", "companyName"], &["company_name"]).unwrap_or_default();
    let renewal_date = parse_date(pick(&["renewal_date", "next_due_date", "due_date"], &["renewal_date", "next_due_date", "due_date"]).as_deref());
    let initial = ["initial_purchase_date", "purchase_date", "anchor_date", "start_date"];
    let initial_purchase_date = parse_date(pick(&initial, &initial).as_deref());
    let due_day = int("due_day").filter(|d| (1..=31).contains(d)).or(day_of(&renewal_date)).or(day_of(&initial_purchase_date)).unwrap_or(1);
    let id = t.trimmed("id");
    Sub {
        id: if id.is_empty() { raw_id(d) } else { id.to_string() },
        name: if name.is_empty() { "Subscription".into() } else { name },
        amount: amount.unwrap_or(0.0),
        subcategory: subcategory(pick(&["subscription_type", "subscriptionType"], &["subscription_type"]).as_deref()).into(),
        frequency: frequency(freq.as_deref()).into(),
        due_day,
        renewal_date,
        initial_purchase_date,
        recurrence_unit: unit(pick(&["interval_unit"], &["interval_unit"]).as_deref()),
        interval_count: int("interval_count").unwrap_or(1).max(1),
        timezone: pick(&["timezone"], &["timezone"]),
        is_recurring: flag("fiatlife_is_recurring") != "false",
        rate_valid_until: parse_date(pick(&["fiatlife_rate_valid_until"], &["fiatlife_rate_valid_until"]).as_deref()),
        is_cancelled: flag("fiatlife_is_cancelled") == "true",
        cancelled_at: int("fiatlife_cancelled_at").filter(|n| *n != 0),
        is_paid: flag("fiatlife_is_paid") == "true",
        last_paid: int("fiatlife_last_paid_date").filter(|n| *n != 0),
        payments: t.payments(),
        account_name: company.clone(),
        biller_name: company,
        notes: pick(&["notes"], &["notes"]).unwrap_or_default(),
        updated_ms: t.updated_ms(),
        bank: pick(&["fiatlife_pay_from_bank_id"], &["fiatlife_pay_from_bank_id"]).as_deref().and_then(nonempty),
        credit: pick(&["fiatlife_pay_from_credit_id"], &["fiatlife_pay_from_credit_id"]).as_deref().and_then(nonempty),
        preserved: t.preserved(),
    }
}

/// The bill the web app shows for this record, if it shows one.
pub fn parse(r: &Rec) -> Option<Sub> {
    let t = Tags::of(&r.tags);
    let from_tags = |d: &str| t.renderable().then(|| bill(d, &t, None));
    if r.kind != 37004 {
        // Older FiatLife builds: tags, else the bill's own JSON.
        return from_tags(&r.d).or_else(|| legacy(&r.d, r.data.as_ref()?));
    }
    let d = r.d.trim();
    if d.is_empty() || d.starts_with(PREFIX) {
        return None;
    }
    let undecrypted = |j: &J| j.value("", &mut Default::default()).to_string().to_lowercase().contains("could not decrypt");
    let content = r.data.as_ref().filter(|j| !undecrypted(j)).and_then(|j| match j {
        J::Obj(_) if ["name", "cost", "billing_frequency"].iter().any(|k| j.get(k).is_some()) => Some(j),
        J::Obj(_) => Some(j.get("data").filter(|d| matches!(d, J::Obj(_))).unwrap_or(j)),
        J::Arr(a) => a.first().filter(|o| matches!(o, J::Obj(_))),
        _ => None,
    });
    let mut s = match content {
        Some(o) => bill(d, &t, Some(o)),
        None => from_tags(d)?,
    };
    s.updated_ms = s.updated_ms.max(r.created_at as i64 * 1000);
    Some(s)
}

/// `parseCypherLogRecord`'s second half: a whole bill as JSON under `subscription:<id>`.
fn legacy(d: &str, o: &J) -> Option<Sub> {
    if !matches!(o, J::Obj(_)) {
        return None;
    }
    let there = |k: &str| o.get(k).filter(|v| **v != J::Null);
    let text = |k: &str, or: &str| match there(k) {
        Some(J::Str(s)) => s.clone(),
        Some(n @ J::Num(_)) => n.f64().map(|f| f.to_string()).unwrap_or_default(),
        _ => or.to_string(),
    };
    let num = |k: &str| there(k).and_then(|v| match v {
        J::Str(s) => s.trim().parse().ok(),
        n => n.f64(),
    });
    let yes = |k: &str| there(k) == Some(&J::Bool(true));
    let name = text("name", "Subscription");
    if name.trim().is_empty() {
        return None;
    }
    let payments = o.get("paymentHistory").and_then(J::arr).unwrap_or(&[]).iter().filter_map(|p| Some((p.get("date")?.int()?, p.get("amount")?.f64()?))).collect();
    Some(Sub {
        id: text("id", &raw_id(d)),
        name,
        amount: num("amount").unwrap_or(0.0),
        subcategory: text("subcategory", "OTHER_SUBSCRIPTION"),
        frequency: text("frequency", "MONTHLY"),
        due_day: num("dueDay").unwrap_or(1.0) as i64,
        interval_count: 1,
        is_recurring: there("isRecurring") != Some(&J::Bool(false)),
        is_cancelled: yes("isCancelled"),
        is_paid: yes("isPaid"),
        payments,
        biller_name: text("billerName", ""),
        notes: text("notes", ""),
        updated_ms: num("updatedAt").unwrap_or(0.0) as i64,
        ..Default::default()
    })
}

/// Raw ids marked deleted: by a marker's own address, and by the `dTag` inside it.
pub fn deleted_ids(records: &[Rec]) -> HashSet<String> {
    let mut out = HashSet::new();
    for r in records {
        let Some(suffix) = r.d.trim().strip_prefix("fiatlife/cypherlog_deleted/") else { continue };
        if !suffix.trim().is_empty() {
            out.insert(raw_id(suffix.trim()));
        }
        if let Some(d) = r.data.as_ref().filter(|p| p.get("deleted") != Some(&J::Bool(false))).and_then(|p| p.get("dTag")).and_then(J::str) {
            if !d.trim().is_empty() {
                out.insert(raw_id(d.trim()));
            }
        }
    }
    out
}
