//! What a bill came to each time, from its statements (SCHEMA §2.22): a bill whose amount and date
//! change, such as a utility's, follows its newest one. An agent reads a statement and drafts it; a
//! person adds it from the web app's Bills page.

use axum::body::Bytes;
use axum::extract::{Path, Query, State as AxState};
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use rusqlite::types::Value as SqlValue;
use rusqlite::{params, Transaction};
use serde_json::{json, Map, Value};

use homebrew_server::accounts::household_tx;
use homebrew_server::records::{self, Record, WriteCtx};
use homebrew_server::routes::{Access, Ctx, RouteOpts, RouteTable, Scope};
use homebrew_server::{ApiError, ApiResult, State};

use crate::paystubs::{self, cents, own_draft, text, Source};
use crate::routes::{body, invalid};
use crate::rules::{self, fmt_money, money};
use crate::types::{payments, visible_record, visible_rows, yes_no, SUBCATEGORIES};

const STATEMENT: Source = Source { rtype: "bill_statement", role: "statement", name: "Statement" };

pub fn register(t: &mut RouteTable) {
    t.add(Method::POST, "/households/{slug}/statement-drafts", Access::Token(Scope::Draft), submit_route);
    let mut o = RouteOpts::new(Access::Token(Scope::Draft));
    o.max_body = paystubs::MAX_PAYSTUB;
    o.binary_body = true;
    t.add_with(Method::POST, "/households/{slug}/statement-drafts/{id}/file", o, attach_route);
    t.add(Method::GET, "/households/{slug}/statement-drafts/{id}/file", Access::Token(Scope::Read), view_route);
}

// ---- The record ----

fn field<'a>(m: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    m.get(k).and_then(Value::as_str)
}

pub fn validate(m: &Map<String, Value>) -> ApiResult<()> {
    if field(m, "amount").and_then(money).is_none_or(|a| a <= 0) {
        return Err(invalid("amount"));
    }
    if matches!((field(m, "period_start"), field(m, "period_end")), (Some(a), Some(b)) if a > b) {
        return Err(invalid("period_end"));
    }
    Ok(())
}

/// Whether a bill has a statement for this due date.
pub fn exists(tx: &Transaction<'_>, bill: &str, due: &str) -> rusqlite::Result<bool> {
    tx.query_row("SELECT EXISTS (SELECT 1 FROM bill_statements WHERE bill_id = ?1 AND due_date = ?2 AND deleted_utc IS NULL)", [bill, due], |r| r.get(0))
}

/// Why a bill can't have statements, if it can't.
fn unfit(bill: &Record) -> Option<&'static str> {
    if rules::is_credit(&bill.fields) {
        Some("bill_id: a card's or loan's payment follows its account, not a statement")
    } else if yes_no(&bill.fields, "is_cancelled") {
        Some("bill_id: that bill is cancelled")
    } else {
        None
    }
}

/// Before a statement is saved: its bill can have one, and has none for that date yet.
pub fn check(tx: &Transaction<'_>, ctx: &WriteCtx<'_>, m: &Map<String, Value>) -> ApiResult<()> {
    let (bill, due) = (field(m, "bill_id").unwrap_or(""), field(m, "due_date").unwrap_or(""));
    if ctx.before.is_some_and(|b| b.str("due_date") == Some(due)) {
        return Ok(());
    }
    let b = records::load(tx, ctx.state.app.record("bill").expect("bill"), bill)?.ok_or_else(|| invalid("bill_id"))?;
    if let Some(why) = unfit(&b) {
        return Err(invalid(why));
    }
    if exists(tx, bill, due)? {
        return Err(invalid("due_date: this bill already has a statement for that date"));
    }
    Ok(())
}

/// Put a bill on its newest statement: the amount and the exact date, until it is paid. The date goes
/// where a chosen renewal date does, so every due-date rule (SCHEMA §6.1) already follows it. A
/// statement for a time the bill has moved past is only history.
pub fn apply(tx: &Transaction<'_>, ctx: &WriteCtx<'_>, rec: &Record) -> ApiResult<()> {
    let (Some(bill), Some(due), Some(amount)) = (rec.str("bill_id"), rec.str("due_date"), rec.str("amount")) else { return Ok(()) };
    let same = |k: &str| ctx.before.is_some_and(|b| b.str(k) == rec.str(k));
    if rec.deleted_utc.is_some() || (same("due_date") && same("amount") && ctx.before.is_some_and(|b| b.deleted_utc.is_none())) {
        return Ok(());
    }
    let newer: bool = tx.query_row("SELECT EXISTS (SELECT 1 FROM bill_statements WHERE bill_id = ?1 AND due_date > ?2 AND deleted_utc IS NULL)", [bill, due], |r| r.get(0))?;
    let rt = ctx.state.app.record("bill").expect("bill");
    let Some(b) = records::load(tx, rt, bill)?.filter(|b| b.deleted_utc.is_none() && !newer) else { return Ok(()) };
    let next = b.str("next_due_date").unwrap_or(due);
    let corrected = ctx.before.and_then(|o| o.str("due_date")).is_some_and(|d| b.str("renewal_date") == Some(d));
    if !corrected && rules::nearest_due(&b.fields, next, due).is_none_or(|(d, _)| d.as_str() < next) {
        return Ok(());
    }
    // A due day past a short month's end already gives that month's last day.
    let day = b.fields.get("due_day").and_then(Value::as_i64).unwrap_or(1);
    let day = if rules::falls_on(due, day) { day } else { due[8..].parse().unwrap_or(day) };
    let mut on = b.fields.clone();
    on.insert("due_day".into(), json!(day));
    // Paid before the statement was entered: a payment of just this amount, about this date or since the one before.
    let paid = (corrected && yes_no(&b.fields, "is_paid") && b.str("last_paid_date") >= b.str("renewal_date"))
        || payments(tx, bill)?.iter().any(|(d, a)| money(a) == money(amount) && (rules::pays_early(&on, due, d) || rules::nearest_due(&on, due, d).is_some_and(|(n, _)| n == due)));
    let mut edit = json!({"amount": amount, "due_day": day, "renewal_date": due, "is_paid": paid});
    if paid {
        edit["last_paid_date"] = json!(b.str("last_paid_date").max(Some(due)));
    }
    records::edit(tx, ctx.state, ctx.caller, ctx.household, rt, &b, edit.as_object().cloned().unwrap_or_default(), b.version)?;
    Ok(())
}

/// Marking a bill paid before its statement's due date covers that date. Without this the bill would
/// stay due, since a date someone chose moves on only once a payment reaches it.
pub fn paid_early(tx: &Transaction<'_>, before: &Record, m: &mut Map<String, Value>) -> rusqlite::Result<()> {
    let (Some(due), Some(last)) = (field(m, "renewal_date").map(str::to_string), field(m, "last_paid_date")) else { return Ok(()) };
    let newly = !yes_no(&before.fields, "is_paid") || before.str("last_paid_date") != Some(last);
    if yes_no(m, "is_paid") && newly && rules::pays_early(m, &due, last) && exists(tx, &before.id, &due)? {
        m.insert("last_paid_date".into(), json!(due));
    }
    Ok(())
}

// ---- What an agent sends ----

const FIELDS: &[&str] = &["bill_id", "biller", "kind", "amount", "due_date", "period_start", "period_end", "note", "message", "draft_id"];

/// Propose a statement, or correct one still waiting (`draft_id`). Without a `bill_id` the person
/// says which bill it is, or adds one; `biller` and `kind` help them.
async fn submit_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(slug): Path<String>, b: Bytes) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let m = body(&b, FIELDS)?;
    let day = |k: &str| -> ApiResult<Option<String>> {
        match m.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(d)) if rules::parse_date(d).is_some() => Ok(Some(d.clone())),
            _ => Err(invalid(k)),
        }
    };
    let due = day("due_date")?.ok_or_else(|| invalid("due_date"))?;
    let bill = text(m.get("bill_id"), "bill_id", 100)?.map(|b| b.to_ascii_lowercase());
    let biller = text(m.get("biller"), "biller", 200)?;
    let kind = text(m.get("kind"), "kind", 40)?;
    if kind.as_deref().is_some_and(|k| !SUBCATEGORIES.contains(&k)) {
        return Err(invalid("kind"));
    }
    if bill.is_none() && biller.is_none() {
        return Err(invalid("biller: say who the bill is from when you give no bill_id"));
    }
    let mut content = json!({
        "amount": fmt_money(cents(m.get("amount"), "amount")?), "due_date": due,
        "period_start": day("period_start")?, "period_end": day("period_end")?, "note": text(m.get("note"), "note", 2000)?,
    });
    // Kept only while it waits: what is in the draft beyond the record's own fields.
    for (k, v) in [("bill_id", &bill), ("biller", &biller), ("kind", &kind)] {
        if let Some(v) = v {
            content[k] = json!(v);
        }
    }
    let mut content = content.as_object().cloned().unwrap_or_default();
    validate(&content)?;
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
            let mut logged = vec![];
            if let Some(id) = &bill {
                let b = visible_record(tx, &st, &caller, "bill", id)?.filter(|b| b.household_id == h.id).ok_or_else(|| invalid("bill_id"))?;
                if let Some(why) = unfit(&b) {
                    return Err(invalid(why));
                }
                logged = visible_rows(tx, &st, &caller, &h.id, "bill_statement", "r.bill_id = ? AND r.due_date = ?", vec![SqlValue::Text(id.clone()), SqlValue::Text(due.clone())], "r.id")?;
            }
            let id = match again {
                Some(id) => {
                    if let Some(files) = own_draft(tx, &caller, &h, STATEMENT.rtype, &id)?.remove("files") {
                        content.insert("files".into(), files);
                    }
                    paystubs::save(tx, &st, &id, &content)?;
                    if message.is_some() {
                        tx.execute("UPDATE drafts SET note = ?2 WHERE id = ?1", params![id, message])?;
                    }
                    id
                }
                None => paystubs::add(tx, &st, &caller, &h, STATEMENT.rtype, &content, message.as_deref())?,
            };
            // Its own only: a key sees no other key's drafts.
            let waiting: Vec<String> = tx
                .prepare(
                    "SELECT id FROM drafts WHERE user_id = ?1 AND household_id = ?2 AND record_type = 'bill_statement' AND target_id IS NULL AND id <> ?3
                     AND json_extract(content_json, '$.due_date') = ?4 AND (?5 IS NULL OR drafted_by_token_id = ?5)
                     AND (json_extract(content_json, '$.bill_id') = ?6 OR lower(json_extract(content_json, '$.biller')) = lower(?7)) ORDER BY id",
                )?
                .query_map(params![caller.user_id, h.id, id, due, if caller.is_agent() { caller.token_id.clone() } else { None }, bill, biller], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            Ok(json!({
                "draft_id": id,
                "status": "waiting for the person to review and add it on FiatLife's Bills page",
                "already_added": logged.iter().map(|p| json!({"id": p.id, "amount": p.str("amount")})).collect::<Vec<_>>(),
                "already_waiting": waiting,
                "attach_statement": {
                    "method": "POST",
                    "path": format!("/api/v1/households/{}/statement-drafts/{id}/file?name=statement.pdf", h.slug),
                    "body": "the file's bytes (PDF or picture, up to 10 MB), sent to this server with the same bearer key as MCP",
                },
            }))
        })
        .await?;
    Ok((StatusCode::CREATED, Json(v)).into_response())
}

async fn attach_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(at): Path<(String, String)>, Query(q): Query<std::collections::HashMap<String, String>>, b: Bytes) -> ApiResult<Response> {
    paystubs::attach(s, ctx, at, q, b, &STATEMENT).await
}

async fn view_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(at): Path<(String, String)>) -> ApiResult<Response> {
    paystubs::view(s, ctx, at, &STATEMENT).await
}
