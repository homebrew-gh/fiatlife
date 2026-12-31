//! Paychecks an agent reads from a paystub (SCHEMA §2.21). It fills in the whole form and may attach
//! the paystub; the result is a draft, and a person logs it from the web app's Paycheck page.

use axum::body::Bytes;
use axum::extract::{Path, Query, State as AxState};
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use rusqlite::types::Value as SqlValue;
use rusqlite::{params, OptionalExtension, Transaction};
use serde_json::{json, Map, Value};

use homebrew_server::accounts::{household_tx, Household};
use homebrew_server::auth::Caller;
use homebrew_server::routes::{Access, Ctx, RouteOpts, RouteTable, Scope};
use homebrew_server::util::new_id;
use homebrew_server::{ApiError, ApiResult, State};

use crate::routes::{body, invalid};
use crate::rules::{self, fmt_money, money, UNIT};
use crate::types::{visible_rows, yes_no, Owner};

const MAX_LINES: usize = 100;
pub const MAX_PAYSTUB: usize = 10 * 1024 * 1024;
const PAYSTUB_TYPES: &[&str] = &["application/pdf", "image/jpeg", "image/png", "image/webp", "image/heic"];

pub fn register(t: &mut RouteTable) {
    t.add(Method::POST, "/households/{slug}/paycheck-drafts", Access::Token(Scope::Draft), submit_route);
    let mut o = RouteOpts::new(Access::Token(Scope::Draft));
    o.max_body = MAX_PAYSTUB;
    o.binary_body = true;
    t.add_with(Method::POST, "/households/{slug}/paycheck-drafts/{id}/paystub", o, attach_route);
    t.add(Method::GET, "/households/{slug}/paycheck-drafts/{id}/paystub", Access::Token(Scope::Read), view_route);
}

pub fn text(v: Option<&Value>, field: &str, max: usize) -> ApiResult<Option<String>> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.chars().count() <= max && !s.chars().any(|c| c.is_control() && c != '\n') => Ok(Some(s.trim().to_string()).filter(|s| !s.is_empty())),
        _ => Err(invalid(field)),
    }
}

/// An amount in whole cents, sent as a number or a string.
pub fn cents(v: Option<&Value>, field: &str) -> ApiResult<i128> {
    let s = match v {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => return Err(invalid(field)),
    };
    money(&s).filter(|m| m % (UNIT / 100) == 0).ok_or_else(|| invalid(field))
}

/// One of the paystub's lists as the screens keep it, and what it comes to.
fn lines(m: &Map<String, Value>, field: &str) -> ApiResult<(Vec<Value>, i128)> {
    let list = match m.get(field) {
        None | Some(Value::Null) => return Ok((vec![], 0)),
        Some(Value::Array(a)) if a.len() <= MAX_LINES => a,
        _ => return Err(invalid(field)),
    };
    let hours_too = field == "earnings";
    let (mut out, mut sum) = (vec![], 0);
    for (i, l) in list.iter().enumerate() {
        let at = |k: &str| format!("{field}[{i}].{k}");
        let l = l.as_object().ok_or_else(|| invalid(&format!("{field}[{i}]")))?;
        if let Some(k) = l.keys().find(|k| !(["label", "amount"].contains(&k.as_str()) || hours_too && *k == "hours")) {
            return Err(invalid(&at(k)));
        }
        let label = text(l.get("label"), &at("label"), 200)?.ok_or_else(|| invalid(&at("label")))?;
        let amount = cents(l.get("amount"), &at("amount"))?;
        sum += amount;
        let mut line = json!({"id": new_id(), "label": label, "amount": fmt_money(amount).parse::<f64>().unwrap_or(0.0)});
        match l.get("hours") {
            None | Some(Value::Null) => {}
            Some(h) => line["hours"] = json!(h.as_f64().filter(|h| (0.0..=1000.0).contains(h)).ok_or_else(|| invalid(&at("hours")))?),
        }
        out.push(line);
    }
    Ok((out, sum))
}

const FIELDS: &[&str] = &[
    "pay_date", "gross_pay", "net_pay", "earnings", "taxes", "pre_tax_deductions", "post_tax_deductions", "employer_contributions", "deposits", "notes", "bonus", "message", "draft_id",
];

/// A bonus paid apart from the regular paychecks: marked, or with nothing but bonus lines. The
/// clients' `isBonusCheck`.
pub fn is_bonus(m: &Map<String, Value>) -> bool {
    let mut lines = m.get("earnings").and_then(Value::as_array).into_iter().flatten().filter(|l| l["amount"].as_f64() != Some(0.0)).peekable();
    yes_no(m, "bonus") || lines.peek().is_some() && lines.all(|l| l["label"].as_str().is_some_and(|s| s.to_lowercase().contains("bonus")))
}

/// The paycheck record's fields from what the agent sent. Refused unless the lines come to the gross
/// and the net the paystub prints: that is how a misread figure shows.
fn paycheck(m: &Map<String, Value>) -> ApiResult<Map<String, Value>> {
    let date = m.get("pay_date").and_then(Value::as_str).filter(|d| rules::parse_date(d).is_some()).ok_or_else(|| invalid("pay_date"))?;
    let (gross, net) = (cents(m.get("gross_pay"), "gross_pay")?, cents(m.get("net_pay"), "net_pay")?);
    let (earnings, earned) = lines(m, "earnings")?;
    if earnings.is_empty() {
        return Err(invalid("earnings"));
    }
    let (taxes, taxed) = lines(m, "taxes")?;
    let (pre, pre_sum) = lines(m, "pre_tax_deductions")?;
    let (post, post_sum) = lines(m, "post_tax_deductions")?;
    let (employer, _) = lines(m, "employer_contributions")?;
    // The sender's own figures added up, so saying them back tells nothing it didn't send.
    if earned != gross {
        return Err(invalid(&format!("gross_pay is {}, but the earnings lines come to {}", fmt_money(gross), fmt_money(earned))));
    }
    let left = gross - taxed - pre_sum - post_sum;
    if left != net {
        return Err(invalid(&format!("net_pay is {}, but gross pay less the tax and deduction lines comes to {}", fmt_money(net), fmt_money(left))));
    }
    let (deposits, deposited) = lines(m, "deposits")?;
    if !deposits.is_empty() && deposited != net {
        return Err(invalid(&format!("net_pay is {}, but the deposits come to {}; give every deposit, or leave them out", fmt_money(net), fmt_money(deposited))));
    }
    // As the screens keep them. Where each goes is for the web app to tell from the person's own split.
    let deposits: Vec<Value> = deposits.into_iter().map(|l| json!({"id": l["id"], "accountName": l["label"], "amount": l["amount"]})).collect();
    let bonus = match m.get("bonus") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        _ => return Err(invalid("bonus")),
    };
    // The first overtime line's hours, as the web form reads them.
    let overtime = earnings.iter().find(|l| {
        let s = l["label"].as_str().unwrap_or("").to_lowercase();
        s.contains("overtime") || s.split(|c: char| !c.is_alphanumeric()).next() == Some("ot")
    });
    let content = json!({
        "pay_date": date,
        "gross_pay": fmt_money(gross),
        "net_pay": fmt_money(net),
        "total_taxes": fmt_money(taxed),
        "total_pre_tax_deductions": fmt_money(pre_sum),
        "total_post_tax_deductions": fmt_money(post_sum),
        "overtime_hours": overtime.map_or(Value::Null, |l| l["hours"].clone()),
        "notes": text(m.get("notes"), "notes", 2000)?,
        "earnings": earnings,
        "taxes": taxes,
        "pre_tax_deductions": pre,
        "post_tax_deductions": post,
        "employer_contributions": employer,
        "deposits": deposits,
        "bonus": bonus,
    });
    let mut content = content.as_object().cloned().unwrap_or_default();
    content.insert("bonus".into(), json!(is_bonus(&content)));
    Ok(content)
}

/// The content of a new record's draft this caller may handle: a person's own, or a key's own.
pub fn own_draft(tx: &Transaction<'_>, caller: &Caller, h: &Household, rtype: &str, id: &str) -> ApiResult<Map<String, Value>> {
    let row: Option<(String, Option<String>)> = tx
        .query_row(
            "SELECT content_json, drafted_by_token_id FROM drafts
             WHERE id = ?1 AND user_id = ?2 AND household_id = ?3 AND record_type = ?4 AND target_id IS NULL",
            params![id, caller.user_id, h.id, rtype],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let (content, token) = row.ok_or(ApiError::NotFound)?;
    if caller.is_agent() && token.as_deref() != caller.token_id.as_deref() {
        return Err(ApiError::NotFound);
    }
    Ok(serde_json::from_str(&content).unwrap_or_default())
}

pub fn save(tx: &Transaction<'_>, st: &State, id: &str, content: &Map<String, Value>) -> rusqlite::Result<usize> {
    tx.execute("UPDATE drafts SET content_json = ?2, updated_utc = ?3 WHERE id = ?1", params![id, json!(content).to_string(), st.now()])
}

/// A new draft; its id.
pub fn add(tx: &Transaction<'_>, st: &State, caller: &Caller, h: &Household, rtype: &str, content: &Map<String, Value>, message: Option<&str>) -> rusqlite::Result<String> {
    let (id, now) = (new_id(), st.now());
    let by = caller.is_agent().then(|| caller.provenance());
    let token = by.as_ref().and(caller.token_id.clone());
    tx.execute(
        "INSERT INTO drafts (id, user_id, household_id, record_type, content_json, drafted_by, drafted_by_token_id, note, created_utc, updated_utc)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)",
        params![id, caller.user_id, h.id, rtype, json!(content).to_string(), by, token, message, now],
    )?;
    Ok(id)
}

/// Propose a paycheck, or correct one still waiting (`draft_id`).
async fn submit_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(slug): Path<String>, b: Bytes) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let m = body(&b, FIELDS)?;
    let mut content = paycheck(&m)?;
    let message = text(m.get("message"), "message", 500)?;
    let again = text(m.get("draft_id"), "draft_id", 100)?;
    let st = s.clone();
    let v = s
        .db
        .write(move |tx| -> ApiResult<Value> {
            let h = household_tx(tx, &caller, &slug)?;
            if !h.role.writes() {
                return Err(ApiError::Forbidden);
            }
            let (mine, args) = Owner::Person(caller.user_id.clone()).sql("paycheck_settings");
            let settings = visible_rows(tx, &st, &caller, &h.id, "paycheck_settings", &mine, args, "r.id")?;
            let settings = settings.first().ok_or_else(|| invalid("the person has no pay setup this key can see; they add it on the Paycheck page first"))?;
            content.insert("paycheck_settings_id".into(), json!(settings.id));
            let id = match again {
                Some(id) => {
                    if let Some(files) = own_draft(tx, &caller, &h, "paycheck", &id)?.remove("files") {
                        content.insert("files".into(), files);
                    }
                    save(tx, &st, &id, &content)?;
                    if message.is_some() {
                        tx.execute("UPDATE drafts SET note = ?2 WHERE id = ?1", params![id, message])?;
                    }
                    id
                }
                None => add(tx, &st, &caller, &h, "paycheck", &content, message.as_deref())?,
            };
            let date = content["pay_date"].as_str().unwrap_or("").to_string();
            let same_day = vec![SqlValue::Text(settings.id.clone()), SqlValue::Text(date.clone())];
            let logged = visible_rows(tx, &st, &caller, &h.id, "paycheck", "r.paycheck_settings_id = ? AND r.pay_date = ?", same_day, "r.id")?;
            // Its own only: a key sees no other key's drafts.
            let waiting: Vec<String> = tx
                .prepare(
                    "SELECT id FROM drafts WHERE user_id = ?1 AND household_id = ?2 AND record_type = 'paycheck' AND target_id IS NULL AND id <> ?3
                     AND json_extract(content_json, '$.pay_date') = ?4 AND (?5 IS NULL OR drafted_by_token_id = ?5) ORDER BY id",
                )?
                .query_map(params![caller.user_id, h.id, id, date, if caller.is_agent() { caller.token_id.clone() } else { None }], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            Ok(json!({
                "draft_id": id,
                "status": "waiting for the person to review and log it on FiatLife's Paycheck page",
                "already_logged": logged.iter().map(|p| json!({"id": p.id, "net_pay": p.str("net_pay"), "estimated": yes_no(&p.fields, "auto_generated"), "bonus": is_bonus(&p.fields)})).collect::<Vec<_>>(),
                "already_waiting": waiting,
                "attach_paystub": {
                    "method": "POST",
                    "path": format!("/api/v1/households/{}/paycheck-drafts/{id}/paystub?name=paystub.pdf", h.slug),
                    "body": "the file's bytes (PDF or picture, up to 10 MB), sent to this server with the same bearer key as MCP",
                },
            }))
        })
        .await?;
    Ok((StatusCode::CREATED, Json(v)).into_response())
}

/// The file an agent read, on its draft of a record that keeps it under `role`.
pub struct Source {
    pub rtype: &'static str,
    pub role: &'static str,
    /// Its name when none is given.
    pub name: &'static str,
}
const PAYSTUB: Source = Source { rtype: "paycheck", role: "paystub", name: "Paystub" };

type Names = std::collections::HashMap<String, String>;

async fn attach_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(at): Path<(String, String)>, Query(q): Query<Names>, b: Bytes) -> ApiResult<Response> {
    attach(s, ctx, at, q, b, &PAYSTUB).await
}

async fn view_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(at): Path<(String, String)>) -> ApiResult<Response> {
    view(s, ctx, at, &PAYSTUB).await
}

/// `?name=`; the body is the file. It goes on this one draft and nowhere else; a second replaces it.
pub async fn attach(s: State, ctx: Ctx, (slug, id): (String, String), q: Names, b: Bytes, source: &'static Source) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let name = q.get("name").map(|n| n.trim()).filter(|n| !n.is_empty()).unwrap_or(source.name).to_string();
    if name.chars().count() > 200 || name.chars().any(char::is_control) {
        return Err(invalid("name"));
    }
    if !homebrew_server::files::detect_type(&b).is_some_and(|t| PAYSTUB_TYPES.contains(&t)) {
        return Err(invalid(&format!("the {} must be a PDF or a picture", source.role)));
    }
    let st = s.clone();
    let v = s
        .db
        .write(move |tx| -> ApiResult<Value> {
            let h = household_tx(tx, &caller, &slug)?;
            if !h.role.writes() {
                return Err(ApiError::Forbidden);
            }
            let mut content = own_draft(tx, &caller, &h, source.rtype, &id)?;
            let (sha, bytes, mime) = homebrew_server::files::store(&st, tx, &b)?;
            tx.execute(
                "INSERT INTO draft_paystubs (draft_id, sha256, name) VALUES (?1, ?2, ?3)
                 ON CONFLICT(draft_id) DO UPDATE SET sha256 = excluded.sha256, name = excluded.name",
                params![id, sha, name],
            )?;
            content.insert("files".into(), json!([{"role": source.role, "sha256": sha, "name": name}]));
            save(tx, &st, &id, &content)?;
            Ok(json!({"draft_id": id, "name": name, "bytes": bytes, "mime": mime}))
        })
        .await?;
    Ok(Json(v).into_response())
}

pub async fn view(s: State, ctx: Ctx, (slug, id): (String, String), source: &'static Source) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let (sha, name): (String, String) = s
        .db
        .read(move |tx| -> ApiResult<_> {
            let h = household_tx(tx, &caller, &slug)?;
            own_draft(tx, &caller, &h, source.rtype, &id)?;
            tx.query_row("SELECT sha256, name FROM draft_paystubs WHERE draft_id = ?1", [&id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?.ok_or(ApiError::NotFound)
        })
        .await?;
    Ok(homebrew_server::files::respond(&s, &sha, true, Some(&name)))
}

/// Whether `sha` waits on one of this person's own drafts here, so that logging it may keep the file.
pub fn on_own_draft(tx: &Transaction<'_>, sha: &str, user: &str, household: &str) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM draft_paystubs p JOIN drafts d ON d.id = p.draft_id WHERE p.sha256 = ?1 AND d.user_id = ?2 AND d.household_id = ?3)",
        params![sha, user, household],
        |r| r.get(0),
    )
}
