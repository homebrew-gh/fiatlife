//! The figures taxes are worked out from, by year (SCHEMA §2.24), so a new year needs no new version of
//! the apps. An agent looks them up and proposes them; they count once a person has saved them. The
//! apps carry their own figures for the years they were made with, and use those where this has none.

use axum::body::Bytes;
use axum::extract::{Path, State as AxState};
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use rusqlite::{params, OptionalExtension, Transaction};
use serde_json::{json, Map, Value};

use homebrew_server::accounts::household_tx;
use homebrew_server::records;
use homebrew_server::routes::{Access, Ctx, RouteTable, Scope};
use homebrew_server::util::new_id;
use homebrew_server::{ApiError, ApiResult, State};

use crate::paystubs::{cents, text};
use crate::routes::{body, invalid};
use crate::rules::fmt_money;
use crate::types::FILING;

const PARTS: &[&str] = &["brackets", "standard_deduction", "social_security_wage_base", "state_rates"];
/// The rates in law since 2018, for an answer that leaves them out.
const RATES: &[f64] = &[10.0, 12.0, 22.0, 24.0, 32.0, 35.0, 37.0];
const STATES: &[&str] = &[
    "AL", "AK", "AZ", "AR", "CA", "CO", "CT", "DE", "FL", "GA", "HI", "ID", "IL", "IN", "IA", "KS", "KY", "LA", "ME", "MD", "MA", "MI", "MN", "MS", "MO", "MT", "NE", "NV", "NH", "NJ", "NM", "NY", "NC", "ND", "OH", "OK",
    "OR", "PA", "RI", "SC", "SD", "TN", "TX", "UT", "VT", "VA", "WA", "WV", "WI", "WY", "DC",
];
const MAX_SOURCES: usize = 20;

pub fn register(t: &mut RouteTable) {
    t.add(Method::GET, "/households/{slug}/tax-figures", Access::Token(Scope::Read), list_route);
    t.add(Method::PUT, "/households/{slug}/tax-figures/{year}", Access::Session, save_route);
    t.add(Method::DELETE, "/households/{slug}/tax-figures/{year}", Access::Session, delete_route);
    t.add(Method::POST, "/households/{slug}/tax-figure-drafts", Access::Token(Scope::Draft), submit_route);
    t.add(Method::DELETE, "/households/{slug}/tax-figure-drafts/{id}", Access::Session, discard_route);
}

// ---- What is sent ----

/// A percentage, as a number or a string: 5.525 is 5.525%.
fn percent(v: &Value, field: &str, max: f64) -> ApiResult<f64> {
    let n = match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    };
    n.filter(|n| (0.0..=max).contains(n)).map(|n| (n * 10_000.0).round() / 10_000.0).ok_or_else(|| invalid(field))
}

fn above_zero(v: &Value, field: &str) -> ApiResult<i128> {
    cents(Some(v), field).ok().filter(|a| *a > 0).ok_or_else(|| invalid(field))
}

/// One value for each filing status, no more and no fewer.
fn by_status<'a>(v: &'a Value, field: &str) -> ApiResult<&'a Map<String, Value>> {
    v.as_object().filter(|m| m.len() == FILING.len() && FILING.iter().all(|s| m.contains_key(*s))).ok_or_else(|| invalid(&format!("{field}: give each of {}", FILING.join(", "))))
}

fn brackets(v: &Value) -> ApiResult<Value> {
    let m = v.as_object().filter(|m| m.keys().all(|k| k == "rates" || k == "up_to")).ok_or_else(|| invalid("brackets"))?;
    let rates: Vec<f64> = match m.get("rates") {
        None | Some(Value::Null) => RATES.to_vec(),
        Some(Value::Array(l)) if (2..=15).contains(&l.len()) => l.iter().map(|r| percent(r, "brackets.rates", 99.0)).collect::<ApiResult<_>>()?,
        _ => return Err(invalid("brackets.rates")),
    };
    if rates.windows(2).any(|w| w[0] >= w[1]) {
        return Err(invalid("brackets.rates: they must rise, as percentages, lowest first"));
    }
    let given = by_status(m.get("up_to").unwrap_or(&Value::Null), "brackets.up_to")?;
    let mut tops: Map<String, Value> = Map::new();
    let mut all: Vec<Vec<i128>> = vec![];
    for s in FILING {
        let field = format!("brackets.up_to.{s}");
        let l = given[*s].as_array().filter(|l| l.len() == rates.len() - 1).ok_or_else(|| invalid(&format!("{field}: give the top of every bracket but the last, {} of them", rates.len() - 1)))?;
        let l: Vec<i128> = l.iter().map(|a| above_zero(a, &field)).collect::<ApiResult<_>>()?;
        if l.windows(2).any(|w| w[0] >= w[1]) {
            return Err(invalid(&format!("{field}: they must rise")));
        }
        tops.insert(s.to_string(), json!(l.iter().map(|a| fmt_money(*a)).collect::<Vec<_>>()));
        all.push(l);
    }
    // FILING begins with single and joint: columns that were swapped don't get by.
    if all[0].iter().zip(&all[1]).any(|(single, joint)| joint < single) {
        return Err(invalid("brackets.up_to: a joint bracket ends below the single one; check the columns"));
    }
    Ok(json!({"rates": rates, "up_to": tops}))
}

fn deductions(v: &Value) -> ApiResult<Value> {
    let m = by_status(v, "standard_deduction")?;
    let l: Vec<i128> = FILING.iter().map(|s| above_zero(&m[*s], &format!("standard_deduction.{s}"))).collect::<ApiResult<_>>()?;
    if l[1] < l[0] {
        return Err(invalid("standard_deduction: joint is below single; check the columns"));
    }
    Ok(Value::Object(FILING.iter().zip(l).map(|(s, a)| (s.to_string(), json!(fmt_money(a)))).collect()))
}

fn states(v: &Value) -> ApiResult<Value> {
    let m = v.as_object().filter(|m| !m.is_empty()).ok_or_else(|| invalid("state_rates"))?;
    let mut out = Map::new();
    for (k, r) in m {
        if !STATES.contains(&k.as_str()) {
            return Err(invalid("state_rates: use two-letter codes, such as PA"));
        }
        out.insert(k.clone(), json!(percent(r, &format!("state_rates.{k}"), 20.0)?));
    }
    Ok(Value::Object(out))
}

/// The parts of a year that were given, each whole. At least one.
fn figures(m: &Map<String, Value>) -> ApiResult<Value> {
    let mut out = Map::new();
    for part in PARTS {
        let Some(v) = m.get(*part).filter(|v| !v.is_null()) else { continue };
        let v = match *part {
            "brackets" => brackets(v)?,
            "standard_deduction" => deductions(v)?,
            "social_security_wage_base" => json!(fmt_money(above_zero(v, part)?)),
            _ => states(v)?,
        };
        out.insert(part.to_string(), v);
    }
    if out.is_empty() {
        return Err(invalid(&format!("give at least one of {}", PARTS.join(", "))));
    }
    Ok(Value::Object(out))
}

/// Where the figures are from: web pages, which the person can open.
fn sources(v: Option<&Value>) -> ApiResult<Value> {
    let l = match v {
        None | Some(Value::Null) => return Ok(json!([])),
        Some(Value::Array(l)) if l.len() <= MAX_SOURCES => l,
        _ => return Err(invalid("sources")),
    };
    let out: ApiResult<Vec<Value>> = l
        .iter()
        .map(|s| {
            let url = text(s.get("url"), "sources.url", 500)?.filter(|u| u.starts_with("https://") && !u.contains(char::is_whitespace)).ok_or_else(|| invalid("sources.url: give an https:// address"))?;
            Ok(json!({"title": text(s.get("title"), "sources.title", 200)?, "url": url}))
        })
        .collect();
    Ok(Value::Array(out?))
}

fn year_ok(y: &i64) -> bool {
    (2020..=2100).contains(y)
}

// ---- Routes ----

fn parsed(t: String) -> Value {
    serde_json::from_str(&t).unwrap_or(Value::Null)
}

fn saved(tx: &Transaction<'_>, household: &str) -> ApiResult<Vec<Value>> {
    let rows = tx
        .prepare("SELECT year, figures_json, sources_json, version, updated_utc FROM tax_figures WHERE household_id = ?1 ORDER BY year")?
        .query_map([household], |r| {
            Ok(json!({
                "year": r.get::<_, i64>(0)?, "figures": parsed(r.get(1)?), "sources": parsed(r.get(2)?),
                "version": r.get::<_, i64>(3)?, "updated_utc": r.get::<_, String>(4)?,
            }))
        })?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

/// The years in use, and what waits for a person. An agent's key sees only what it sent itself.
async fn list_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(slug): Path<String>) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let v = s
        .db
        .read(move |tx| -> ApiResult<Value> {
            let h = household_tx(tx, &caller, &slug)?;
            let own = if caller.is_agent() { caller.token_id.clone() } else { None };
            let waiting: Vec<Value> = tx
                .prepare(
                    "SELECT d.id, d.year, d.figures_json, d.sources_json, d.message, CASE WHEN t.kind IN ('api', 'mcp') THEN t.label END, d.updated_utc FROM tax_figure_drafts d
                     LEFT JOIN auth_tokens t ON t.id = d.token_id
                     WHERE d.household_id = ?1 AND (?2 IS NULL OR d.token_id = ?2) ORDER BY d.year, d.id",
                )?
                .query_map(params![h.id, own], |r| {
                    Ok(json!({
                        "id": r.get::<_, String>(0)?, "year": r.get::<_, i64>(1)?, "figures": parsed(r.get(2)?), "sources": parsed(r.get(3)?),
                        "message": r.get::<_, Option<String>>(4)?, "from": r.get::<_, Option<String>>(5)?, "updated_utc": r.get::<_, String>(6)?,
                    }))
                })?
                .collect::<Result<_, _>>()?;
            Ok(json!({"years": saved(tx, &h.id)?, "waiting": waiting}))
        })
        .await?;
    Ok(Json(v).into_response())
}

/// Save a year whole, as the person saw it: `{figures, sources, expected_version, draft_id?}`, version 0
/// for a new one. `draft_id` is the proposal it came from, which is then done with.
async fn save_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path((slug, year)): Path<(String, String)>, b: Bytes) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let year = year.parse().ok().filter(year_ok).ok_or(ApiError::NotFound)?;
    let m = body(&b, &["figures", "sources", "expected_version", "draft_id"])?;
    let version = records::expected_version(&ctx, &m)?;
    let given = m.get("figures").and_then(Value::as_object).filter(|f| f.keys().all(|k| PARTS.contains(&k.as_str()))).ok_or_else(|| invalid("figures"))?;
    let (figures, sources) = (figures(given)?, sources(m.get("sources"))?);
    let draft = text(m.get("draft_id"), "draft_id", 100)?;
    let st = s.clone();
    let v = s
        .db
        .write(move |tx| -> ApiResult<Value> {
            let h = household_tx(tx, &caller, &slug)?;
            if !h.role.writes() {
                return Err(ApiError::Forbidden);
            }
            let have: Option<i64> = tx.query_row("SELECT version FROM tax_figures WHERE household_id = ?1 AND year = ?2", params![h.id, year], |r| r.get(0)).optional()?;
            if have.unwrap_or(0) != version {
                return Err(ApiError::Conflict);
            }
            if let Some(d) = draft {
                // Gone when someone else dealt with it, or its agent sent it again since.
                if tx.execute("DELETE FROM tax_figure_drafts WHERE id = ?1 AND household_id = ?2 AND year = ?3", params![d, h.id, year])? == 0 {
                    return Err(ApiError::Conflict);
                }
            }
            tx.execute(
                "INSERT INTO tax_figures (household_id, year, figures_json, sources_json, version, updated_by_user_id, updated_utc) VALUES (?1, ?2, ?3, ?4, 1, ?5, ?6)
                 ON CONFLICT(household_id, year) DO UPDATE SET figures_json = excluded.figures_json, sources_json = excluded.sources_json,
                   version = version + 1, updated_by_user_id = excluded.updated_by_user_id, updated_utc = excluded.updated_utc",
                params![h.id, year, figures.to_string(), sources.to_string(), caller.user_id, st.now()],
            )?;
            saved(tx, &h.id)?.into_iter().find(|y| y["year"] == json!(year)).ok_or(ApiError::NotFound)
        })
        .await?;
    Ok(Json(v).into_response())
}

/// Go back to the apps' own figures for a year.
async fn delete_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path((slug, year)): Path<(String, String)>) -> ApiResult<Response> {
    remove(s, ctx, slug, "DELETE FROM tax_figures WHERE household_id = ?1 AND year = CAST(?2 AS INTEGER)", year).await
}

async fn discard_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path((slug, id)): Path<(String, String)>) -> ApiResult<Response> {
    remove(s, ctx, slug, "DELETE FROM tax_figure_drafts WHERE household_id = ?1 AND id = ?2", id).await
}

async fn remove(s: State, ctx: Ctx, slug: String, sql: &'static str, which: String) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    s.db.write(move |tx| -> ApiResult<()> {
        let h = household_tx(tx, &caller, &slug)?;
        if !h.role.writes() {
            return Err(ApiError::Forbidden);
        }
        if tx.execute(sql, [&h.id, &which])? == 0 { Err(ApiError::NotFound) } else { Ok(()) }
    })
    .await?;
    Ok(Json(json!({"ok": true})).into_response())
}

/// Propose figures for a year. Sending a year again replaces what the same key has waiting for it.
async fn submit_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(slug): Path<String>, b: Bytes) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let m = body(&b, &["year", "brackets", "standard_deduction", "social_security_wage_base", "state_rates", "sources", "message"])?;
    let year = m.get("year").and_then(Value::as_i64).filter(year_ok).ok_or_else(|| invalid("year"))?;
    let (figures, sources) = (figures(&m)?, sources(m.get("sources"))?);
    if sources.as_array().is_none_or(Vec::is_empty) {
        return Err(invalid("sources: say where the figures are from"));
    }
    let message = text(m.get("message"), "message", 500)?;
    let st = s.clone();
    let v = s
        .db
        .write(move |tx| -> ApiResult<Value> {
            let h = household_tx(tx, &caller, &slug)?;
            if !h.role.writes() {
                return Err(ApiError::Forbidden);
            }
            let id = new_id();
            tx.execute("DELETE FROM tax_figure_drafts WHERE household_id = ?1 AND year = ?2 AND user_id = ?3 AND token_id IS ?4", params![h.id, year, caller.user_id, caller.token_id])?;
            tx.execute(
                "INSERT INTO tax_figure_drafts (id, household_id, year, user_id, token_id, figures_json, sources_json, message, updated_utc) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![id, h.id, year, caller.user_id, caller.token_id, figures.to_string(), sources.to_string(), message, st.now()],
            )?;
            Ok(json!({
                "draft_id": id, "year": year, "figures": figures,
                "status": "waiting for the person to check and use on FiatLife's Paycheck page",
                "already_in_use": saved(tx, &h.id)?.into_iter().find(|y| y["year"] == json!(year)),
            }))
        })
        .await?;
    Ok((StatusCode::CREATED, Json(v)).into_response())
}
