//! [F16] One household budget: everyone sees the same one and may edit it (PROPOSALS F14).
#![allow(non_snake_case)]

mod common;
use common::export::generated;
use common::*;
use serde_json::{json, Value};

const BUDGETS: &str = "/api/v1/households/home/monthly-budgets";

#[tokio::test]
async fn TestInvOneHouseholdBudget() {
    let w = &world();
    let ts = &w.ts;
    let refused = json!({"error": "validation error: visibility"});
    let r = ts.post(BUDGETS, b(&w.owner), &json!({"period_month": "2024-05", "visibility": "private"})).await;
    assert_eq!((r.code(), r.json.clone()), (400, refused.clone()), "[F16] never private");
    let m = ts.create(b(&w.owner), "home", "monthly-budgets", json!({"period_month": "2024-05", "categories": [{"key": "DINING", "target": "100"}]})).await;
    assert_eq!(m["visibility"], "household", "[F16] shared without asking");
    // One for the household, whoever asks for a second.
    for who in [&w.owner, &w.member] {
        let r = ts.post(BUDGETS, b(who), &json!({"period_month": "2024-05"})).await;
        assert_eq!((r.code(), r.json.clone()), (409, json!({"error": "conflict"})), "[F16] a second budget");
    }
    let u = url("home", "monthly_budget", &id(&m));
    assert_eq!(ts.get(&u, b(&w.reader)).await.code(), 200);
    assert_eq!(ts.get(&u, b(&w.stranger)).await.code(), 404);
    // The other person edits it; someone who only reads doesn't.
    let edit = json!({"expected_version": 1, "categories": [{"key": "DINING", "target": "150"}]});
    assert_eq!(ts.patch(&u, b(&w.reader), &edit).await.code(), 403);
    let r = ts.patch(&u, b(&w.member), &edit).await;
    assert_eq!((r.code(), r.json["categories"][0]["target"].clone()), (200, json!("150")), "[F16] both edit");
    assert_eq!(ts.patch(&u, b(&w.owner), &edit).await.code(), 409, "an edit on an old copy is refused");
    assert_eq!(ts.patch(&u, b(&w.owner), &json!({"expected_version": 2, "visibility": "private"})).await.json, refused);
    assert_eq!(ts.post("/api/v1/households/home/share", b(&w.owner), &json!({"visibility": "private", "types": ["monthly_budget"]})).await.code(), 400);
    // Another household's budget is its own.
    ts.create(b(&w.stranger), "away", "monthly-budgets", json!({"period_month": "2024-05"})).await;
    // Deleting it makes room; the old one can't come back beside the new.
    assert_eq!(ts.delete(&u, b(&w.owner)).await.code(), 204);
    assert_eq!(ts.post(BUDGETS, b(&w.member), &json!({"period_month": "2024-06"})).await.code(), 201);
    assert_eq!(ts.post(&format!("{u}/restore"), b(&w.owner), &json!({})).await.code(), 409);
}

#[tokio::test]
async fn personal_spending_is_a_members() {
    let w = &world();
    let ts = &w.ts;
    let mine = |u: &str| json!({"key": format!("PERSONAL_SPENDING:{u}"), "target": "60", "manual_spent": "12.5"});
    let m = ts.create(b(&w.owner), "home", "monthly-budgets", json!({"period_month": "2024-05", "categories": [mine(&w.owner.id), mine(&w.member.id)]})).await;
    assert_eq!(m["categories"][1], json!({"key": format!("PERSONAL_SPENDING:{}", w.member.id), "kind": "variable", "target": "60", "manual_spent": "12.5"}));
    let u = url("home", "monthly_budget", &id(&m));
    let err = json!({"error": "validation error: categories"});
    for bad in [w.stranger.id.as_str(), "nobody", ""] {
        let r = ts.patch(&u, b(&w.owner), &json!({"expected_version": 1, "categories": [mine(bad)]})).await;
        assert_eq!((r.code(), r.json.clone()), (400, err.clone()), "{bad:?}: an outsider and a made-up id answer alike");
    }
    // Someone who has left: their line goes at the next edit, which isn't refused for it.
    ts.sql(|c| c.execute("DELETE FROM household_members WHERE user_id = ?1", [&w.member.id]).unwrap());
    let r = ts.patch(&u, b(&w.owner), &json!({"expected_version": 1, "categories": [mine(&w.owner.id), mine(&w.member.id), {"key": "DINING", "target": "5"}]})).await;
    let keys: Vec<Value> = r.json["categories"].as_array().unwrap().iter().map(|c| c["key"].clone()).collect();
    assert_eq!((r.code(), keys), (200, vec![json!(format!("PERSONAL_SPENDING:{}", w.owner.id)), json!("DINING")]));
}

/// The second person's export has a budget too. The household's stays, theirs is named in the
/// report, and everything else comes in.
#[tokio::test(flavor = "multi_thread")]
async fn a_second_persons_budget_stays_in_their_zip() {
    let w = world();
    let ts = &w.ts;
    ts.sql(|c| c.execute("UPDATE household_members SET role = 'owner' WHERE user_id = ?1", [&w.member.id]).unwrap());
    let a = import(ts, &w.owner, &generated(&w.owner.keys, 2, 2, 0).0.zip(), "").await.json;
    assert_eq!((a["status"].clone(), a["rows"]["monthly_budgets"].clone()), (json!("ok"), json!(1)), "{a}");
    let before = ts.sql(|c| c.query_row("SELECT id || version || categories_json FROM monthly_budgets", [], |r| r.get::<_, String>(0)).unwrap());
    let zip = generated(&w.member.keys, 2, 2, 0).0.zip();
    for query in ["&dry_run=true", "", ""] {
        let c = import(ts, &w.member, &zip, query).await.json;
        assert_eq!(c["status"], "ok", "{c}");
        assert_eq!(c["types"]["budget"]["outcomes"], json!({"skipped_household_has_one": 1}));
        assert_eq!((c["needs_look"]["household_budget_kept"][0]["d_tag"].clone(), c["rows"]["monthly_budgets"].clone()), (json!("fiatlife/budget"), json!(0)));
    }
    assert_eq!(ts.count("SELECT count(*) FROM paycheck_settings"), 2, "the rest came in");
    assert_eq!(ts.sql(|c| c.query_row("SELECT id || version || categories_json FROM monthly_budgets", [], |r| r.get::<_, String>(0)).unwrap()), before, "[F16] the household's budget is untouched");
}
