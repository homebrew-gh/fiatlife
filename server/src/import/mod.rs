//! The importer: one **Export everything** zip into this server's records (SCHEMA §8). It reads the
//! zip alone, never a relay or a file server, checks all of it, then writes all of it in one
//! transaction or nothing.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, State as AxState};
use axum::http::Method;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde_json::{json, Map, Value};

use homebrew_server::accounts::{household_tx, Household, Role};
use homebrew_server::auth::Caller;
use homebrew_server::cli::AppCommand;
use homebrew_server::records::{import_rows, Created, ImportRow};
use homebrew_server::routes::{Access, Ctx, RouteOpts, RouteTable};
use homebrew_server::{ApiError, ApiResult, State};

pub mod cypherlog;
pub mod json;
pub mod map;
pub mod zip;

use json::J;
use map::{entry, FileRef, Looks, Shared, LOOKS, NOTES};
use zip::{Export, Rec, Status};

const PLACEHOLDER: &str = "[STORED AS SECRET]";
const REDACTED: &str = "[REDACTED]";
/// Every bad zip answers this one text; the log says which check it was.
const BAD_ZIP: ApiError = ApiError::BadRequest("invalid export file");
/// A sound zip made with a key this person's account doesn't have.
const OTHER_KEY: ApiError = ApiError::BadRequest("this export belongs to a different Nostr key");

/// Why the write transaction ended without a commit.
enum Stop {
    /// A dry run, or a value no rule accepts: the report, and nothing kept.
    Report(Value),
    Api(ApiError),
}
impl From<ApiError> for Stop {
    fn from(e: ApiError) -> Self {
        Stop::Api(e)
    }
}
impl From<rusqlite::Error> for Stop {
    fn from(e: rusqlite::Error) -> Self {
        Stop::Api(e.into())
    }
}
impl From<homebrew_server::db::DbError> for Stop {
    fn from(e: homebrew_server::db::DbError) -> Self {
        Stop::Api(e.into())
    }
}

struct Job {
    id: String,
    caller: Caller,
    slug: String,
    dry: bool,
    timezone: String,
    tz: jiff::tz::TimeZone,
    started: String,
}

/// Import `bytes` as `caller`, who must own the household. The report says what happened; its
/// `status` is `refused` when a record held a value no rule accepts.
pub async fn run(s: &State, caller: &Caller, slug: &str, bytes: Bytes, dry: bool, timezone: Option<&str>) -> ApiResult<Value> {
    let timezone = timezone.filter(|t| !t.is_empty()).unwrap_or(&s.cfg.timezone);
    let timezone = if timezone.is_empty() { "UTC" } else { timezone }.to_string();
    let tz = jiff::tz::TimeZone::get(&timezone).map_err(|_| ApiError::Validation("timezone".into()))?;
    let (c, sl) = (caller.clone(), slug.to_string());
    let (household_id, keys) = s
        .db
        .read(move |tx| -> ApiResult<(String, Vec<String>)> {
            let h = owned(tx, &c, &sl)?;
            let mut st = tx.prepare("SELECT pubkey FROM user_nostr_keys WHERE user_id = ?1")?;
            let keys = st.query_map([&c.user_id], |r| r.get(0))?.collect::<Result<_, _>>()?;
            Ok((h.id, keys))
        })
        .await?;
    let read = tokio::task::spawn_blocking(move || zip::read(&bytes)).await.map_err(ApiError::internal)?;
    let export = Arc::new(read.map_err(|why| {
        eprintln!("import refused: {why}");
        BAD_ZIP
    })?);
    if !keys.contains(&export.pubkey) {
        eprintln!("import refused: not this person's key");
        return Err(OTHER_KEY);
    }

    let job = Arc::new(Job { id: homebrew_server::util::new_id(), caller: caller.clone(), slug: slug.into(), dry, timezone, tz, started: s.now() });
    let (st, j, e) = (s.clone(), job.clone(), export.clone());
    let done = s.db.write(move |tx| -> Result<Value, Stop> { write(tx, &st, &j, &e) }).await;
    // Whatever happened, this run's journal goes, and any file that never got its row.
    cleanup(s);
    let (report, out) = match done {
        Ok(v) => return Ok(v),
        Err(Stop::Report(v)) => (v.clone(), Ok(v)),
        Err(Stop::Api(err @ (ApiError::NotFound | ApiError::Forbidden))) => return Err(err),
        // Everything was checked before writing, so any other error is ours, not the file's.
        Err(Stop::Api(err)) => (json!({"run_id": job.id, "status": "failed"}), Err(ApiError::internal(format!("import: {err}")))),
    };
    let st = s.clone();
    s.db.write(move |tx| -> ApiResult<()> { Ok(save_run(tx, &st, &job, &household_id, &export, &report)?) }).await?;
    out
}

/// The caller's household, when they are its owner; anyone else gets the answer for a missing one.
fn owned(tx: &Transaction<'_>, caller: &Caller, slug: &str) -> ApiResult<Household> {
    let h = household_tx(tx, caller, slug)?;
    if h.role != Role::Owner || !caller.is_person() {
        return Err(ApiError::NotFound);
    }
    Ok(h)
}

fn save_run(tx: &Transaction<'_>, s: &State, job: &Job, household_id: &str, e: &Export, report: &Value) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO import_runs (id, household_id, user_id, started_utc, finished_utc, dry_run, zip_sha256, export_pubkey, exported_at, export_complete, status, report_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT(id) DO UPDATE SET finished_utc = excluded.finished_utc, status = excluded.status, report_json = excluded.report_json",
        params![job.id, household_id, job.caller.user_id, job.started, s.now(), job.dry, e.sha256, e.pubkey, e.exported_at, e.complete, report["status"].as_str(), report.to_string()],
    )?;
    Ok(())
}

/// What an earlier run did with an address.
struct Prior {
    event_id: String,
    outcome: String,
    target_id: Option<String>,
}

/// What this run does with a record.
struct Fate {
    outcome: &'static str,
    /// The main row, new or old: (record type, id, the id references use for it).
    row: Option<(&'static str, String, String)>,
    sub: Option<cypherlog::Sub>,
}

struct Tally {
    rows: BTreeMap<&'static str, usize>,
    expected: BTreeMap<&'static str, usize>,
    looks: Looks,
}

fn write(tx: &Transaction<'_>, s: &State, job: &Job, e: &Export) -> Result<Value, Stop> {
    let h = owned(tx, &job.caller, &job.slug)?;
    let user = &job.caller.user_id;
    let table = |rt: &str| s.app.record(rt).expect("registered").table;
    let address = |r: &Rec| format!("{}:{}:{}", r.kind, e.pubkey, r.d);

    // What is already here.
    let mut prior: HashMap<String, Prior> = HashMap::new();
    let mut refs: HashMap<(&'static str, String), (String, String)> = HashMap::new();
    {
        let mut st = tx.prepare("SELECT address, event_id, outcome, target_type, target_id, old_id FROM import_items WHERE household_id = ?1 AND user_id = ?2 ORDER BY address")?;
        let mut rows = st.query(params![h.id, user])?;
        while let Some(r) = rows.next()? {
            let (t, target_id, old): (Option<String>, Option<String>, Option<String>) = (r.get(3)?, r.get(4)?, r.get(5)?);
            if let (Some(rt), Some(id), Some(old)) = (t.and_then(|t| s.app.record(&t)), &target_id, old) {
                let live = tx.prepare_cached(&format!("SELECT 1 FROM {} WHERE id = ?1 AND deleted_utc IS NULL", rt.table))?.exists([id])?;
                if live {
                    refs.insert((rt.name, old.clone()), (id.clone(), old));
                }
            }
            prior.insert(r.get(0)?, Prior { event_id: r.get(1)?, outcome: r.get(2)?, target_id });
        }
    }
    let texts = |sql: &str| -> rusqlite::Result<HashSet<String>> { tx.prepare(sql)?.query_map(params![h.id, user], |r| r.get(0))?.collect() };
    let names = texts("SELECT normalized_name FROM companies WHERE household_id = ?1 AND owner_user_id = ?2 AND deleted_utc IS NULL")?;
    let links = texts("SELECT simplefin_account_key FROM bank_accounts WHERE household_id = ?1 AND owner_user_id = ?2 AND deleted_utc IS NULL AND simplefin_account_key IS NOT NULL")?;

    let mut t = Tally { rows: BTreeMap::new(), expected: BTreeMap::new(), looks: LOOKS.iter().map(|l| (*l, vec![])).collect() };
    for rt in &s.app.records {
        t.rows.insert(rt.table, 0);
        t.expected.insert(rt.table, 0);
    }

    // Pass one: what happens to each record, and the ids references will lead to.
    let mut fates = decide(e, &prior, &address, &mut t.looks);
    for (r, f) in e.records.iter().zip(&mut fates) {
        let Some((rt, id, old)) = &f.row else { continue };
        if f.outcome != "written" {
            continue;
        }
        // The household has one budget. Another person's stays; this one isn't recorded as
        // imported, so it can still come in if that one is deleted.
        if *rt == "monthly_budget" && tx.prepare("SELECT 1 FROM monthly_budgets WHERE household_id = ?1 AND owner_user_id <> ?2 AND deleted_utc IS NULL")?.exists(params![h.id, user])? {
            f.outcome = "skipped_household_has_one";
            t.looks.entry("household_budget_kept").or_default().push(entry(r, None));
            continue;
        }
        if ["monthly_budget", "paycheck_settings"].contains(rt) {
            let taken = tx.prepare(&format!("SELECT 1 FROM {} WHERE household_id = ?1 AND owner_user_id = ?2 AND deleted_utc IS NULL", table(rt)))?.exists(params![h.id, user])?;
            if taken {
                t.looks.entry("problems").or_default().push(entry(r, Some("already_exists".into())));
            }
        }
        // References name `data.id`; an address of that name wins where the two disagree.
        refs.entry((rt, old.clone())).or_insert_with(|| (id.clone(), old.clone()));
    }
    for (r, f) in e.records.iter().zip(&fates) {
        if let (Some((rt, id, old)), "written") = (&f.row, f.outcome) {
            let last = r.d.rsplit('/').next().unwrap_or("").to_string();
            if last != *old && !last.is_empty() {
                refs.entry((rt, last)).or_insert_with(|| (id.clone(), old.clone()));
            }
        }
    }

    // Pass two: every live record's rows. Records already here are read too, for the counts.
    let mut sh = Shared { state: s, tz: job.tz.clone(), refs, names, links: links.into_iter().map(|k| ("bank_account", k)).collect() };
    let (mut rows, mut files, mut secrets): (Vec<ImportRow>, Vec<(String, FileRef)>, usize) = (vec![], vec![], 0);
    let mut settings = vec![];
    for (r, f) in e.records.iter().zip(&fates) {
        let new = f.outcome == "written";
        if r.deleted_by_kind5 && r.status == Status::Live {
            t.looks.entry("live_but_deleted_by_kind5").or_default().push(entry(r, None));
        }
        if !new {
            for (tbl, n) in shown_rows(r, f) {
                *t.expected.entry(tbl).or_default() += n;
            }
            continue;
        }
        let mut r = r.clone();
        if r.ty == "settings/app" || r.ty == "settings/simplefin" {
            settings.push(r);
            continue;
        }
        let sealed = take_secrets(&mut r);
        let (_, id, old) = f.row.as_ref().expect("a written record has a row");
        let mut m = match &f.sub {
            // Read again now that its secrets are out.
            Some(_) => {
                let sub = cypherlog::parse(&r).ok_or_else(|| ApiError::internal("subscription"))?;
                map::subscription(&mut sh, &r, &sub, id)
            }
            None => map::record(&mut sh, &r, id, old, &e.files),
        };
        for (list, found) in m.looks {
            t.looks.entry(list).or_default().extend(found);
        }
        if m.rows.is_empty() {
            continue;
        }
        if !sealed.is_empty() {
            let notes = m.rows[0].body.entry(NOTES).or_insert_with(|| json!({}));
            for (at, secret) in &sealed {
                let cid = homebrew_server::secrets::store_user_credential(tx, s, user, &h.id, "import_secret", "From the FiatLife import", secret)?;
                notes["secrets"][at] = json!(cid);
            }
            secrets += sealed.len();
        }
        for row in &m.rows {
            *t.rows.entry(table(&row.rtype)).or_default() += 1;
            *t.expected.entry(table(&row.rtype)).or_default() += 1;
        }
        files.extend(m.files.into_iter().map(|f| (m.rows[f.row].id.clone(), f)));
        rows.extend(m.rows);
    }

    let mut status = "ok";
    if !t.looks["problems"].is_empty() {
        status = "refused";
        let bad: HashSet<String> = t.looks["problems"].iter().filter_map(|p| p["event_id"].as_str().map(str::to_string)).collect();
        for (r, f) in e.records.iter().zip(&mut fates) {
            if f.outcome == "written" {
                f.outcome = if bad.contains(&r.event_id) { "refused_unmappable" } else { "held_back" };
            }
        }
        t.rows.values_mut().for_each(|n| *n = 0);
        return Err(Stop::Report(report(s, job, e, &fates, &t, status, "not_imported", 0, json!({}))));
    }

    // Everything is known to be good; write it.
    save_run(tx, s, job, &h.id, e, &json!({"status": "ok"}))?;
    let mut rtypes: HashMap<String, String> = HashMap::new();
    for row in &mut rows {
        rtypes.insert(row.id.clone(), row.rtype.clone());
        if s.app.record(&row.rtype).is_some_and(|rt| rt.parent.is_none()) {
            row.body.insert("visibility".into(), json!("household"));
        }
    }
    let written = import_rows(tx, s, "nostr", &job.caller, &job.slug, rows)?;
    if written.iter().any(|c| matches!(c, Created::Existing(_))) {
        // `import_items` says these were never imported, yet a row carries their event's id.
        return Err(ApiError::internal("an imported row without its bookkeeping").into());
    }
    let stored = store_files(tx, s, job, &h, e, &files, &rtypes)?;
    let mut simplefin = "absent";
    for r in &settings {
        if r.ty == "settings/app" {
            preferences(tx, s, &h, user, r, &mut t.looks, &mut secrets)?;
        } else {
            simplefin = connect(tx, s, &h, user, r, &mut secrets)?;
        }
    }
    if settings.iter().all(|r| r.ty != "settings/simplefin") {
        let of = e.records.iter().zip(&fates).find(|(r, _)| r.ty == "settings/simplefin").map(|(_, f)| f.outcome);
        simplefin = match of {
            Some("skipped_redacted") => "redacted_in_export",
            Some("already_present" | "changed_since_import") => "already_present",
            _ => "absent",
        };
    }
    for (r, f) in e.records.iter().zip(&fates) {
        if !matches!(f.outcome, "written" | "merged" | "skipped_tombstone" | "skipped_deleted_by_cypherlog" | "skipped_not_shown") {
            continue;
        }
        let (tt, id, old) = f.row.as_ref().map_or((None, None, None), |(a, b, c)| (Some(a), Some(b), Some(c)));
        tx.execute(
            "INSERT INTO import_items (household_id, user_id, address, event_id, ef_type, outcome, target_type, target_id, old_id, first_run_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(household_id, user_id, address) DO UPDATE SET event_id = excluded.event_id, outcome = excluded.outcome, target_type = excluded.target_type,
               target_id = excluded.target_id, old_id = excluded.old_id, first_run_id = excluded.first_run_id WHERE event_id <> excluded.event_id",
            params![h.id, user, address(r), r.event_id, r.ty, f.outcome, tt, id, old, job.id],
        )?;
    }
    let rep = report(s, job, e, &fates, &t, status, simplefin, secrets, stored);
    save_run(tx, s, job, &h.id, e, &rep)?;
    if job.dry {
        return Err(Stop::Report(rep));
    }
    Ok(rep)
}

/// SCHEMA §8.3 and §8.7: one outcome per record.
fn decide(e: &Export, prior: &HashMap<String, Prior>, address: &dyn Fn(&Rec) -> String, looks: &mut Looks) -> Vec<Fate> {
    let gone = cypherlog::deleted_ids(&e.records);
    let is_sub = |r: &Rec| r.ty == "cypherlog_subscription" || r.ty == "subscription_legacy";
    // The bill each raw subscription id already is, from an earlier run, under either kind.
    let mut subs: HashMap<String, String> = HashMap::new();
    for (a, p) in prior {
        let d = a.splitn(3, ':').nth(2).unwrap_or("");
        let sub = a.starts_with("37004:") || d.starts_with("subscription:");
        if let (true, Some(id)) = (sub, &p.target_id) {
            subs.insert(cypherlog::raw_id(d), id.clone());
        }
    }
    let mut out: Vec<Fate> = vec![];
    // Raw id → the record that wins so far, in the web app's order: older kind first, later wins ties.
    let mut best: HashMap<String, (usize, i64)> = HashMap::new();
    let mut order: Vec<usize> = (0..e.records.len()).filter(|i| is_sub(&e.records[*i])).collect();
    order.sort_by_key(|i| e.records[*i].kind == 37004);
    let parsed: HashMap<usize, cypherlog::Sub> = order.iter().filter(|i| e.records[**i].status != Status::Tombstoned).filter_map(|i| Some((*i, cypherlog::parse(&e.records[*i])?))).collect();
    for i in order {
        let raw = cypherlog::raw_id(&e.records[i].d);
        if let Some(p) = parsed.get(&i).filter(|_| !gone.contains(&raw)) {
            if best.get(&raw).is_none_or(|(_, ms)| p.updated_ms >= *ms) {
                best.insert(raw, (i, p.updated_ms));
            }
        }
    }
    let mut fresh: HashMap<String, (String, String)> = HashMap::new();
    for (raw, (i, _)) in &best {
        let id = subs.get(raw).cloned().unwrap_or_else(homebrew_server::util::new_id);
        fresh.insert(raw.clone(), (id, parsed[i].id.clone()));
    }
    for (i, r) in e.records.iter().enumerate() {
        let mut look = |list: &'static str| looks.entry(list).or_default().push(entry(r, None));
        let mut f = Fate { outcome: "written", row: None, sub: None };
        let here = prior.get(&address(r));
        let raw = cypherlog::raw_id(&r.d);
        let wins = best.get(&raw).is_some_and(|(w, _)| *w == i);
        if is_sub(r) && wins {
            f.sub = parsed.get(&i).cloned();
        }
        match here {
            Some(p) if p.event_id == r.event_id => {
                f.outcome = match p.outcome.as_str() {
                    "merged" => "merged",
                    "skipped_tombstone" => "skipped_tombstone",
                    "skipped_deleted_by_cypherlog" => "skipped_deleted_by_cypherlog",
                    "skipped_not_shown" => "skipped_not_shown",
                    _ => "already_present",
                };
                out.push(f);
                continue;
            }
            Some(p) if ["written", "merged"].contains(&p.outcome.as_str()) => {
                f.outcome = "changed_since_import";
                look(f.outcome);
                out.push(f);
                continue;
            }
            _ => {}
        }
        if is_sub(r) {
            f.outcome = if r.status == Status::Tombstoned {
                "skipped_tombstone"
            } else if !parsed.contains_key(&i) {
                if r.status == Status::Failed { "refused_failed" } else { "skipped_not_shown" }
            } else if gone.contains(&raw) {
                "skipped_deleted_by_cypherlog"
            } else {
                let (id, old) = fresh[&raw].clone();
                f.row = Some(("bill", id, old));
                if !wins || subs.contains_key(&raw) { "merged" } else { "written" }
            };
            if r.status == Status::Failed && f.outcome == "written" {
                look("read_from_tags_only");
            }
        } else {
            f.outcome = match (r.status, r.ty.as_str(), &r.data) {
                (Status::Failed, ..) => "refused_failed",
                (Status::Tombstoned, ..) | (_, "cypherlog_deleted", _) => "skipped_tombstone",
                // Not recorded, so a later export that holds the address can still bring it.
                (_, "settings/simplefin", d) if r.redacted || d.as_ref().and_then(|d| d.get("accessUrl")).and_then(J::str) == Some(REDACTED) => "skipped_redacted",
                (_, "settings/app" | "settings/simplefin", _) => "written",
                (_, ty, data) => match map::target(ty) {
                    None => "refused_unknown_type",
                    Some(("paycheck_settings", _)) if fold_needed(r) => "refused_salary_fold_needed",
                    Some((rt, _)) => {
                        let last = r.d.rsplit('/').next().unwrap_or("");
                        let old = data.as_ref().and_then(|d| d.get("id")).and_then(J::str).filter(|s| !s.is_empty()).unwrap_or(last);
                        f.row = Some((rt, homebrew_server::util::new_id(), old.to_string()));
                        "written"
                    }
                },
            };
        }
        if f.outcome.starts_with("refused") {
            look("refused");
        }
        out.push(f);
    }
    out
}

/// More than one version of the salary was found and the newest lacks its raises or paychecks: an
/// older copy, which only the person's key opens, may hold them.
fn fold_needed(r: &Rec) -> bool {
    let empty = |k: &str| r.data.as_ref().and_then(|d| d.get(k)).and_then(J::arr).is_none_or(<[J]>::is_empty);
    r.versions > 1 && (empty("payRateHistory") || empty("paycheckLog"))
}

/// What the app shows today for a record this run doesn't write.
fn shown_rows(r: &Rec, f: &Fate) -> Vec<(&'static str, usize)> {
    let len = |k: &str| r.data.as_ref().and_then(|d| d.get(k)).and_then(J::arr).map_or(0, <[J]>::len);
    if let Some(s) = &f.sub {
        return vec![("bills", 1), ("bill_payments", s.payments.len())];
    }
    if r.status != Status::Live {
        return vec![];
    }
    match r.ty.as_str() {
        "biller" => vec![("companies", 1)],
        "bill" => vec![("bills", 1), ("bill_payments", len("paymentHistory"))],
        "credit" => vec![("credit_accounts", 1)],
        "settings/bank" => vec![("bank_accounts", 1)],
        "btc" => vec![("btc_wallets", 1)],
        "cash" => vec![("cash_holdings", 1)],
        "goal" => vec![("goals", 1)],
        "budget" => vec![("monthly_budgets", 1)],
        "salary" => vec![("paycheck_settings", 1), ("pay_changes", len("payRateHistory")), ("paychecks", len("paycheckLog"))],
        _ => vec![],
    }
}

fn report(s: &State, job: &Job, e: &Export, fates: &[Fate], t: &Tally, status: &str, simplefin: &str, secrets: usize, files: Value) -> Value {
    let mut types: BTreeMap<&str, BTreeMap<&str, usize>> = BTreeMap::new();
    for (r, f) in e.records.iter().zip(fates) {
        *types.entry(&r.ty).or_default().entry(f.outcome).or_default() += 1;
    }
    let types: Map<String, Value> = types.into_iter().map(|(ty, o)| (ty.to_string(), json!({"in_export": e.by_type[ty], "outcomes": o}))).collect();
    json!({
        "run_id": job.id, "status": status, "dry_run": job.dry, "started_utc": job.started, "finished_utc": s.now(), "timezone": job.timezone,
        "zip_sha256": e.sha256, "exported_at": e.exported_at, "export_complete": e.complete,
        "types": types, "rows": t.rows, "expected_in_app": t.expected, "files": files, "simplefin": simplefin, "secrets_stored": secrets,
        "deletions": e.deletions, "needs_look": t.looks,
    })
}

// ---- Secrets ----

/// The next URL with a password in `s`: where it starts and ends. It ends at a space or a quote.
fn secret_url(s: &str, from: usize) -> Option<(usize, usize)> {
    let mut at = from;
    while let Some(i) = s[at..].find("://").map(|i| i + at) {
        let start = s[from..i].rfind(|c: char| !(c.is_ascii_alphanumeric() || "+-.".contains(c))).map_or(from, |p| from + p + s[from + p..].chars().next().map_or(1, char::len_utf8));
        let end = s[i..].find(|c: char| c.is_whitespace() || "\"'<>`".contains(c)).map_or(s.len(), |p| i + p);
        let host = &s[i + 3..end];
        let host = &host[..host.find(['/', '?', '#']).unwrap_or(host.len())];
        let user = host.rsplit_once('@').map_or("", |(u, _)| u);
        if start < i && user.split_once(':').is_some_and(|(_, p)| !p.is_empty()) {
            return Some((start, end));
        }
        at = i + 3;
    }
    None
}

/// Take every secret out of a record, leaving the placeholder: the values the exporter listed, and
/// any URL with a password wherever it is.
fn take_secrets(r: &mut Rec) -> Vec<(String, String)> {
    let listed: HashSet<String> = if r.redacted { HashSet::new() } else { r.secret_fields.iter().cloned().collect() };
    let mut out: Vec<(String, String)> = vec![];
    let mut one = |at: &str, s: &mut String| {
        let (mut from, mut clean, mut hit) = (0, String::new(), false);
        while let Some((a, b)) = secret_url(s, from) {
            clean.push_str(&s[from..a]);
            clean.push_str(PLACEHOLDER);
            out.push((if hit { format!("{at}#{a}") } else { at.to_string() }, s[a..b].to_string()));
            (from, hit) = (b, true);
        }
        if hit {
            clean.push_str(&s[from..]);
            *s = clean;
        } else if listed.contains(at) && !s.is_empty() && s != REDACTED {
            out.push((at.to_string(), std::mem::replace(s, PLACEHOLDER.into())));
        }
    };
    if let Some(d) = &mut r.data {
        d.strings("", &mut one);
    }
    for (i, t) in r.tags.iter_mut().enumerate() {
        for (k, v) in t.iter_mut().enumerate().skip(1) {
            one(&format!("tags/{i}/{k}"), v);
        }
    }
    out
}

/// `settings/simplefin` (SCHEMA §8.8): the URL sealed, and a connection made from it.
fn connect(tx: &Transaction<'_>, s: &State, h: &Household, user: &str, r: &Rec, secrets: &mut usize) -> ApiResult<&'static str> {
    let url = r.data.as_ref().and_then(|d| d.get("accessUrl")).and_then(J::str).unwrap_or("").trim();
    if url.is_empty() {
        return Ok("absent");
    }
    *secrets += 1;
    if !url.starts_with("https://") || secret_url(url, 0) != Some((0, url.len())) {
        homebrew_server::secrets::store_user_credential(tx, s, user, &h.id, "import_secret", "From the FiatLife import", url)?;
        return Ok("not_usable");
    }
    if tx.prepare("SELECT 1 FROM simplefin_connections WHERE household_id = ?1 AND user_id = ?2")?.exists(params![h.id, user])? {
        *secrets -= 1;
        return Ok("already_connected");
    }
    let cid = homebrew_server::secrets::store_user_credential(tx, s, user, &h.id, "simplefin_access_url", "SimpleFIN", url)?;
    let ms = |k: &str| r.data.as_ref().and_then(|d| d.get(k)).and_then(J::int).filter(|n| *n > 0).and_then(map::utc);
    let connected = ms("connectedAtMs").or_else(|| map::utc(r.created_at as i64 * 1000)).unwrap_or_else(|| s.now());
    tx.execute(
        "INSERT INTO simplefin_connections (household_id, user_id, credential_id, connected_utc, last_fetched_utc, imported_from) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![h.id, user, cid, connected, ms("lastFetchedAtMs"), format!("nostr:{}", r.event_id)],
    )?;
    Ok("stored")
}

/// `settings/app` into the person's preferences. What they already chose here stays.
fn preferences(tx: &Transaction<'_>, s: &State, h: &Household, user: &str, r: &Rec, looks: &mut Looks, secrets: &mut usize) -> ApiResult<()> {
    let mut r = r.clone();
    if let Some(J::Obj(o)) = &mut r.data {
        if o.iter().any(|(k, v)| k == "blossomUrl" && v.str().is_some_and(|u| !u.is_empty())) {
            looks.entry("blossom_url_dropped").or_default().push(entry(&r, None));
        }
    }
    let sealed = {
        if let Some(J::Obj(o)) = &mut r.data {
            o.retain(|(k, _)| k != "blossomUrl");
        }
        take_secrets(&mut r)
    };
    for (_, secret) in &sealed {
        homebrew_server::secrets::store_user_credential(tx, s, user, &h.id, "import_secret", "From the FiatLife import", secret)?;
    }
    *secrets += sealed.len();
    let Some(Value::Object(mut sent)) = r.data.as_ref().map(|d| d.value("", &mut Map::new())) else { return Ok(()) };
    let have: Option<(String, i64)> = tx
        .query_row("SELECT prefs_json, version FROM user_preferences WHERE user_id = ?1 AND household_id = ?2", params![user, h.id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let (text, version) = have.unwrap_or(("{}".into(), 0));
    let mut prefs: Map<String, Value> = serde_json::from_str(&text).unwrap_or_default();
    if let Some(Value::Object(flags)) = sent.shift_remove("flags") {
        if let Some(mine) = prefs.entry("flags").or_insert_with(|| json!({})).as_object_mut() {
            for (k, v) in flags {
                mine.entry(k).or_insert(v);
            }
        }
    }
    if let Some(v) = sent.shift_remove("schemaVersion") {
        prefs.entry("schemaVersion").or_insert(v);
    }
    if !sent.is_empty() {
        prefs.entry(NOTES).or_insert(Value::Object(sent));
    }
    let new = Value::Object(prefs).to_string();
    if new.len() > 256 * 1024 {
        return Err(ApiError::internal("preferences too large"));
    }
    tx.execute(
        "INSERT INTO user_preferences (user_id, household_id, prefs_json, version, updated_utc) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(user_id, household_id) DO UPDATE SET prefs_json = excluded.prefs_json, version = excluded.version, updated_utc = excluded.updated_utc",
        params![user, h.id, new, version + 1, s.now()],
    )?;
    Ok(())
}

// ---- Files ----

fn blob_path(s: &State, sha: &str) -> Option<std::path::PathBuf> {
    Some(s.data.as_ref()?.files().join(&sha[..2]).join(&sha[2..4]).join(sha))
}

/// Attach the files rows name. Bytes go to the file store, which no transaction covers, so their
/// names are first written to a journal that `cleanup` works from.
fn store_files(tx: &Transaction<'_>, s: &State, job: &Job, h: &Household, e: &Export, files: &[(String, FileRef)], rtypes: &HashMap<String, String>) -> ApiResult<Value> {
    use std::io::Write;
    let named: HashSet<&str> = files.iter().map(|(_, f)| f.sha256.as_str()).collect();
    let here: Vec<&str> = named.iter().copied().filter(|h| e.files.contains_key(*h)).collect();
    if let (false, false, Some(data)) = (job.dry, here.is_empty(), &s.data) {
        let mut f = std::fs::File::create(data.staging().join(format!("import-{}", job.id))).map_err(ApiError::internal)?;
        f.write_all(here.join("\n").as_bytes()).and_then(|_| f.sync_all()).map_err(ApiError::internal)?;
        homebrew_server::data::fsync_dir(&data.staging()).map_err(ApiError::internal)?;
    }
    let mut kept: HashMap<&str, (i64, String)> = HashMap::new();
    if !job.dry {
        for sha in &here {
            let (_, bytes, mime) = homebrew_server::files::store(s, tx, &e.files[*sha])?;
            kept.insert(sha, (bytes, mime));
        }
    }
    let mut position: HashMap<&str, i64> = HashMap::new();
    for (record_id, f) in files {
        let p = position.entry(record_id).or_default();
        let got = kept.get(f.sha256.as_str());
        tx.execute(
            "INSERT INTO record_files (id, household_id, record_type, record_id, role, sha256, name, mime, bytes, status, meta_json, position, created_utc, created_by)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, 'importer:nostr')",
            params![
                homebrew_server::util::new_id(), h.id, rtypes[record_id], record_id, f.role, f.sha256, f.name, got.map(|g| &g.1), got.map(|g| g.0),
                if got.is_some() { "stored" } else { "missing" }, f.meta.to_string(), *p, s.now()
            ],
        )?;
        *p += 1;
    }
    Ok(json!({"referenced": named.len(), "in_zip": e.files.len(), "stored": here.len(), "missing": named.len() - here.len()}))
}

/// Remove what an import that didn't finish left on disk: files it stored whose rows never came,
/// and its journal. Runs after every import and before the server answers anyone.
pub fn cleanup(s: &State) {
    let Some(data) = &s.data else { return };
    // Holding the database means no import or upload is part way through.
    let done = s.db.with_conn(|c| sweep(c, s, &data.staging()));
    if let Err(e) = done {
        eprintln!("import cleanup: {e}");
    }
}

fn sweep(c: &Connection, s: &State, staging: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    let left: Vec<_> = std::fs::read_dir(staging)?.flatten().map(|f| f.path()).collect();
    let is = |p: &std::path::Path, start: &str| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(start));
    let journals: Vec<_> = left.iter().filter(|p| is(p, "import-")).collect();
    if journals.is_empty() {
        return Ok(());
    }
    for j in &journals {
        for sha in std::fs::read_to_string(j)?.lines().filter(|l| zip::is_hash(l)) {
            if c.prepare_cached("SELECT 1 FROM files WHERE sha256 = ?1")?.exists([sha])? {
                continue;
            }
            let Some(p) = blob_path(s, sha).filter(|p| p.exists()) else { continue };
            std::fs::remove_file(&p)?;
            // The two folders above it, when this was all they held.
            let _ = p.parent().map(std::fs::remove_dir).and_then(|r| r.ok()).and_then(|_| p.parent()?.parent()).map(std::fs::remove_dir);
        }
    }
    // A file being written when the import was killed.
    for f in left.iter().filter(|p| is(p, "upload-")) {
        std::fs::remove_file(f)?;
    }
    for j in journals {
        std::fs::remove_file(j)?;
    }
    Ok(())
}

// ---- Routes and the command ----

pub fn register(t: &mut RouteTable) {
    // The router is built before anything is served.
    cleanup(t.state());
    let upload = RouteOpts { access: Access::Session, max_body: homebrew_server::files::MAX_UPLOAD, binary_body: true };
    t.add_with(Method::POST, "/households/{slug}/import/export-zip", upload, import_route);
    t.add(Method::GET, "/households/{slug}/import/runs", Access::Session, runs_route);
    t.add(Method::GET, "/households/{slug}/import/runs/{id}", Access::Session, run_route);
}

async fn import_route(
    AxState(s): AxState<State>,
    Extension(ctx): Extension<Ctx>,
    Path(slug): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    b: Bytes,
) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let dry = match q.get("dry_run").map(String::as_str) {
        None | Some("false") => false,
        Some("true") => true,
        _ => return Err(ApiError::Validation("dry_run".into())),
    };
    Ok(Json(run(&s, &caller, &slug, b, dry, q.get("timezone").map(String::as_str)).await?).into_response())
}

const RUN_COLS: &str = "id, started_utc, finished_utc, dry_run, status, exported_at, export_complete, zip_sha256, report_json";

fn run_json(r: &rusqlite::Row<'_>, full: bool) -> rusqlite::Result<Value> {
    let mut v = json!({
        "id": r.get::<_, String>(0)?, "started_utc": r.get::<_, String>(1)?, "finished_utc": r.get::<_, Option<String>>(2)?, "dry_run": r.get::<_, bool>(3)?,
        "status": r.get::<_, String>(4)?, "exported_at": r.get::<_, String>(5)?, "export_complete": r.get::<_, bool>(6)?, "zip_sha256": r.get::<_, String>(7)?,
    });
    if full {
        v["report"] = serde_json::from_str(&r.get::<_, String>(8)?).unwrap_or(Value::Null);
    }
    Ok(v)
}

/// The caller's own runs, newest first.
async fn runs_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(slug): Path<String>) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let runs = s
        .db
        .read(move |tx| -> ApiResult<Vec<Value>> {
            let h = household_tx(tx, &caller, &slug)?;
            let mut st = tx.prepare(&format!("SELECT {RUN_COLS} FROM import_runs WHERE household_id = ?1 AND user_id = ?2 ORDER BY id DESC LIMIT 100"))?;
            let v = st.query_map(params![h.id, caller.user_id], |r| run_json(r, false))?.collect::<Result<_, _>>()?;
            Ok(v)
        })
        .await?;
    Ok(Json(json!({"runs": runs})).into_response())
}

async fn run_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path((slug, id)): Path<(String, String)>) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let run = s
        .db
        .read(move |tx| -> ApiResult<Value> {
            let h = household_tx(tx, &caller, &slug)?;
            let sql = format!("SELECT {RUN_COLS} FROM import_runs WHERE household_id = ?1 AND user_id = ?2 AND id = ?3");
            tx.query_row(&sql, params![h.id, caller.user_id, id], |r| run_json(r, true)).optional()?.ok_or(ApiError::NotFound)
        })
        .await?;
    Ok(Json(run).into_response())
}

/// `fiatlife import --data DIR --household SLUG --user NAME --zip FILE [--dry-run] [--timezone ZONE]`.
/// (`--data` and `--timezone` are read by the crate.)
pub fn command() -> AppCommand {
    Arc::new(|s, args| {
        Box::pin(async move {
            let need = |k: &str| args.flag(k).map(str::to_string).ok_or(format!("import needs --{k}"));
            let (slug, user, path) = (need("household")?, need("user")?, need("zip")?);
            let dry = args.flag("dry-run") == Some("true");
            let bytes = std::fs::read(&path).map_err(|e| format!("can't read the zip: {e}"))?;
            cleanup(&s);
            let caller = s.db.with_conn(|c| {
                let id: Option<String> = c.query_row("SELECT id FROM users WHERE username = ?1", [&user], |r| r.get(0)).optional()?;
                id.map_or(Ok(None), |id| homebrew_server::backup::person_caller(c, &id))
            });
            let caller = caller.map_err(|e| e.to_string())?.ok_or("no such user")?;
            let rep = run(&s, &caller, &slug, bytes.into(), dry, None).await.map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&rep).unwrap_or_default());
            if rep["status"] == "ok" { Ok(()) } else { Err("nothing was imported: see needs_look.problems above".into()) }
        })
    })
}
