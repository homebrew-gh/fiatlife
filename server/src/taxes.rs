//! A person's W-2s and finished tax return for a year (SCHEMA §2.23). Not a record type, on purpose:
//! records reach agents' keys, search, cards and the change feed, and a tax return must not. Every
//! route here is for a signed-in person only.

use axum::body::Bytes;
use axum::extract::{Path, State as AxState};
use axum::http::Method;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use rusqlite::{params, OptionalExtension, Transaction};
use serde_json::{json, Map, Value};

use homebrew_server::accounts::household_tx;
use homebrew_server::records;
use homebrew_server::routes::{Access, Ctx, RouteTable};
use homebrew_server::util::new_id;
use homebrew_server::{ApiError, ApiResult, State};

use crate::paystubs::{cents, text};
use crate::routes::{body, invalid};
use crate::rules::fmt_money;
use crate::types::FILING;

const ROLES: &[&str] = &["w2", "tax_return", "state_return"];
const MAX_W2S: usize = 20;
const MAX_FILES: usize = 20;
const W2_AMOUNTS: &[&str] = &["wages", "federal_withheld", "social_security", "medicare", "state_withheld"];
const RETURN_AMOUNTS: &[&str] = &["agi", "taxable_income", "total_tax", "federal_withheld", "refund"];

pub fn register(t: &mut RouteTable) {
    t.add(Method::GET, "/households/{slug}/tax-years", Access::Session, list_route);
    t.add(Method::PUT, "/households/{slug}/tax-years/{year}", Access::Session, save_route);
    t.add(Method::DELETE, "/households/{slug}/tax-years/{year}", Access::Session, delete_route);
    t.add(Method::GET, "/households/{slug}/tax-files/{id}", Access::Session, file_route);
}

/// Years a person has closed: `[{"year": 2026}]` on their paycheck settings, each year once.
pub fn check_closed(m: &Map<String, Value>) -> ApiResult<()> {
    let mut seen = std::collections::HashSet::new();
    for c in m.get("closed_years").and_then(Value::as_array).into_iter().flatten() {
        if !c["year"].as_i64().is_some_and(|y| (1900..=9999).contains(&y) && seen.insert(y)) {
            return Err(invalid("closed_years"));
        }
    }
    Ok(())
}

/// A paycheck dated in a closed year can't be added, changed or deleted until the year is reopened.
pub fn check_open(tx: &Transaction<'_>, before: Option<&records::Record>, rec: &records::Record) -> ApiResult<()> {
    let settings: String = tx.query_row("SELECT closed_years_json FROM paycheck_settings WHERE id = ?1", [rec.str("paycheck_settings_id").unwrap_or("")], |r| r.get(0))?;
    let closed: Value = serde_json::from_str(&settings).unwrap_or(json!([]));
    for r in before.into_iter().chain([rec]) {
        let year = r.str("pay_date").and_then(|d| d.get(..4)).and_then(|y| y.parse::<i64>().ok());
        if let Some(y) = year.filter(|y| closed.as_array().is_some_and(|l| l.iter().any(|c| c["year"].as_i64() == Some(*y)))) {
            return Err(invalid(&format!("pay_date: {y} is closed; reopen it on the Paycheck page to change its paychecks")));
        }
    }
    Ok(())
}

// ---- What a person sends ----

/// The listed amounts of `v`, as money, with nothing else allowed beside `other`.
fn amounts(v: &Value, names: &[&str], other: &str, field: &str) -> ApiResult<Map<String, Value>> {
    let m = v.as_object().ok_or_else(|| invalid(field))?;
    if m.keys().any(|k| k != other && !names.contains(&k.as_str())) {
        return Err(invalid(field));
    }
    names
        .iter()
        .map(|k| {
            let a = cents(m.get(*k), &format!("{field}.{k}"))?;
            // Only the refund goes below zero: what was owed.
            if a < 0 && *k != "refund" && *k != "agi" {
                return Err(invalid(&format!("{field}.{k}")));
            }
            Ok((k.to_string(), json!(fmt_money(a))))
        })
        .collect()
}

fn w2s(v: Option<&Value>) -> ApiResult<Value> {
    let l = v.and_then(Value::as_array).filter(|l| l.len() <= MAX_W2S).ok_or_else(|| invalid("w2s"))?;
    let out: ApiResult<Vec<Value>> = l
        .iter()
        .map(|w| {
            let mut m = amounts(w, W2_AMOUNTS, "employer", "w2s")?;
            m.insert("employer".into(), json!(text(w.get("employer"), "w2s.employer", 200)?));
            Ok(Value::Object(m))
        })
        .collect();
    Ok(Value::Array(out?))
}

fn finished(v: Option<&Value>) -> ApiResult<Option<Value>> {
    let Some(v) = v.filter(|v| !v.is_null()) else { return Ok(None) };
    let mut m = amounts(v, RETURN_AMOUNTS, "filing_status", "return")?;
    let status = v["filing_status"].as_str().filter(|s| FILING.contains(s)).ok_or_else(|| invalid("return.filing_status"))?;
    m.insert("filing_status".into(), json!(status));
    Ok(Some(Value::Object(m)))
}

type Wanted = (String, String, Option<String>);

fn wanted_files(v: Option<&Value>) -> ApiResult<Vec<Wanted>> {
    let l = v.and_then(Value::as_array).filter(|l| l.len() <= MAX_FILES).ok_or_else(|| invalid("files"))?;
    let mut out: Vec<Wanted> = vec![];
    for f in l {
        let role = f["role"].as_str().filter(|r| ROLES.contains(r)).ok_or_else(|| invalid("files.role"))?;
        let sha = f["sha256"].as_str().filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())).ok_or_else(|| invalid("files.sha256"))?;
        let (role, sha) = (role.to_string(), sha.to_ascii_lowercase());
        if !out.iter().any(|(r, s, _)| *r == role && *s == sha) {
            out.push((role, sha, text(f.get("name"), "files.name", 200)?));
        }
    }
    Ok(out)
}

fn year_of(y: &str) -> ApiResult<i64> {
    y.parse().ok().filter(|n| (1900..=9999).contains(n)).ok_or(ApiError::NotFound)
}

// ---- Routes ----

/// The years the caller may see: their own, and the ones shared with the household.
fn rows(tx: &Transaction<'_>, household: &str, user: &str) -> ApiResult<Vec<Value>> {
    let mut st = tx.prepare(
        "SELECT id, user_id, year, shared, w2s_json, return_json, version, updated_utc FROM tax_years
         WHERE household_id = ?1 AND (user_id = ?2 OR shared = 1) ORDER BY year DESC, user_id",
    )?;
    let mut out: Vec<Value> = st
        .query_map([household, user], |r| {
            let (w2s, ret): (String, Option<String>) = (r.get(4)?, r.get(5)?);
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "owner_user_id": r.get::<_, String>(1)?,
                "year": r.get::<_, i64>(2)?,
                "shared": r.get::<_, bool>(3)?,
                "w2s": serde_json::from_str::<Value>(&w2s).unwrap_or(json!([])),
                "return": ret.and_then(|t| serde_json::from_str::<Value>(&t).ok()),
                "version": r.get::<_, i64>(6)?,
                "updated_utc": r.get::<_, String>(7)?,
            }))
        })?
        .collect::<Result<_, _>>()?;
    let mut files = tx.prepare("SELECT id, role, sha256, name FROM tax_files WHERE tax_year_id = ?1 ORDER BY position")?;
    for y in &mut out {
        let l: Vec<Value> = files
            .query_map([y["id"].as_str().unwrap_or("")], |r| {
                Ok(json!({"id": r.get::<_, String>(0)?, "role": r.get::<_, String>(1)?, "sha256": r.get::<_, String>(2)?, "name": r.get::<_, Option<String>>(3)?}))
            })?
            .collect::<Result<_, _>>()?;
        y["files"] = Value::Array(l);
    }
    Ok(out)
}

async fn list_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path(slug): Path<String>) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let v = s
        .db
        .read(move |tx| -> ApiResult<Value> {
            let h = household_tx(tx, &caller, &slug)?;
            Ok(json!({"tax_years": rows(tx, &h.id, &caller.user_id)?}))
        })
        .await?;
    Ok(Json(v).into_response())
}

/// The caller's own year, whole: `{shared, w2s, return, files, expected_version}`, version 0 for a new one.
async fn save_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path((slug, year)): Path<(String, String)>, b: Bytes) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let year = year_of(&year)?;
    let m = body(&b, &["shared", "w2s", "return", "files", "expected_version"])?;
    let version = records::expected_version(&ctx, &m)?;
    let shared = m.get("shared").and_then(Value::as_bool).ok_or_else(|| invalid("shared"))?;
    let (w2s, ret, files) = (w2s(m.get("w2s"))?, finished(m.get("return"))?, wanted_files(m.get("files"))?);
    let st = s.clone();
    let v = s
        .db
        .write(move |tx| -> ApiResult<Value> {
            let h = household_tx(tx, &caller, &slug)?;
            if !h.role.writes() {
                return Err(ApiError::Forbidden);
            }
            let have: Option<(String, i64)> = tx
                .query_row("SELECT id, version FROM tax_years WHERE household_id = ?1 AND user_id = ?2 AND year = ?3", params![h.id, caller.user_id, year], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            if have.as_ref().map_or(0, |x| x.1) != version {
                return Err(ApiError::Conflict);
            }
            let id = have.map_or_else(new_id, |x| x.0);
            for (_, sha, _) in &files {
                let on: bool = tx.query_row("SELECT EXISTS (SELECT 1 FROM tax_files WHERE tax_year_id = ?1 AND sha256 = ?2)", [&id, sha], |r| r.get(0))?;
                if !on && !homebrew_server::files::uploaded_by(tx, sha, &caller.user_id, &h.id)? {
                    return Err(invalid("files.sha256"));
                }
            }
            tx.execute(
                "INSERT INTO tax_years (id, household_id, user_id, year, shared, w2s_json, return_json, version, updated_utc) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, ?8)
                 ON CONFLICT(id) DO UPDATE SET shared = excluded.shared, w2s_json = excluded.w2s_json, return_json = excluded.return_json,
                   version = version + 1, updated_utc = excluded.updated_utc",
                params![id, h.id, caller.user_id, year, shared, w2s.to_string(), ret.map(|r| r.to_string()), st.now()],
            )?;
            tx.execute("DELETE FROM tax_files WHERE tax_year_id = ?1", [&id])?;
            for (i, (role, sha, name)) in files.iter().enumerate() {
                tx.execute(
                    "INSERT INTO tax_files (id, tax_year_id, role, sha256, name, position) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![new_id(), id, role, sha, name, i as i64],
                )?;
            }
            rows(tx, &h.id, &caller.user_id)?.into_iter().find(|y| y["id"] == json!(id)).ok_or(ApiError::NotFound)
        })
        .await?;
    Ok(Json(v).into_response())
}

/// Take the caller's own year away, with its files.
async fn delete_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path((slug, year)): Path<(String, String)>) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let year = year_of(&year)?;
    s.db.write(move |tx| -> ApiResult<()> {
        let h = household_tx(tx, &caller, &slug)?;
        if !h.role.writes() {
            return Err(ApiError::Forbidden);
        }
        let n = tx.execute("DELETE FROM tax_years WHERE household_id = ?1 AND user_id = ?2 AND year = ?3", params![h.id, caller.user_id, year])?;
        if n == 0 { Err(ApiError::NotFound) } else { Ok(()) }
    })
    .await?;
    Ok(Json(json!({"ok": true})).into_response())
}

async fn file_route(AxState(s): AxState<State>, Extension(ctx): Extension<Ctx>, Path((slug, id)): Path<(String, String)>) -> ApiResult<Response> {
    let caller = ctx.caller()?.clone();
    let (sha, name): (String, Option<String>) = s
        .db
        .read(move |tx| -> ApiResult<_> {
            let h = household_tx(tx, &caller, &slug)?;
            tx.query_row(
                "SELECT f.sha256, f.name FROM tax_files f JOIN tax_years y ON y.id = f.tax_year_id
                 WHERE f.id = ?1 AND y.household_id = ?2 AND (y.user_id = ?3 OR y.shared = 1)",
                params![id, h.id, caller.user_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or(ApiError::NotFound)
        })
        .await?;
    Ok(homebrew_server::files::respond(&s, &sha, true, name.as_deref()))
}
