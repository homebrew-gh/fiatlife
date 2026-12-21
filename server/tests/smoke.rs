//! Every record type can be created, read, listed, edited, deleted and restored over HTTP, has a
//! card, and keeps its own rules.
#![allow(non_snake_case)]

mod common;
use common::*;

#[tokio::test]
async fn every_type_round_trips() {
    let w = &world();
    let ts = &w.ts;
    let made = make_all(ts, b(&w.owner), "home", "household", 1).await;
    assert_eq!(made.len(), 12);
    for (t, i) in &made {
        let u = url("home", t, i);
        let r = ts.get(&u, b(&w.member)).await;
        assert_eq!(r.code(), 200, "{t}: {}", String::from_utf8_lossy(&r.body));
        assert_eq!((r.json["ref"].clone(), r.json["type"].clone()), (json!(format!("fiatlife:{t}:{i}")), json!(t)));
        let l = ts.get(&format!("/api/v1/households/home/{}", plural(t)), b(&w.member)).await;
        assert_eq!(l.json[plural(t).replace('-', "_")].as_array().unwrap().len(), 1, "{t} list");
        let c = ts.get(&format!("/api/v1/cards/fiatlife:{t}:{i}"), b(&w.member)).await;
        assert_eq!(c.code(), 200, "{t} card");
        assert!(!c.json["title"].as_str().unwrap().is_empty(), "{t} card has no title: {}", c.json);
        let v = r.json["version"].as_i64().unwrap();
        let e = ts.patch(&u, b(&w.member), &json!({"expected_version": v, "extra_field": t})).await;
        assert_eq!(e.code(), 200, "{t} edit by a contributor (F7): {}", String::from_utf8_lossy(&e.body));
        assert_eq!(e.json["extensions"]["extra_field"], json!(t));
        assert_eq!(ts.patch(&u, b(&w.member), &json!({"expected_version": v})).await.code(), 409, "{t} stale edit");
        assert_eq!(ts.patch(&u, b(&w.reader), &json!({"expected_version": v + 1})).await.code(), 403, "{t} reader edit");
    }
    for (t, i) in made.iter().rev() {
        let u = url("home", t, i);
        assert_eq!(ts.delete(&u, b(&w.owner)).await.code(), 204, "{t}");
        assert_eq!(ts.get(&u, b(&w.owner)).await.code(), 404, "{t}");
        assert_eq!(ts.post(&format!("{u}/restore"), b(&w.owner), &json!({})).await.code(), 200, "{t} restore");
    }
}

#[tokio::test]
async fn cards_show_what_the_spec_says() {
    let w = &world();
    let ts = &w.ts;
    let made = make_all(ts, b(&w.owner), "home", "household", 1).await;
    let made = &made;
    let card = |t: &'static str| {
        let r = format!("/api/v1/cards/fiatlife:{t}:{}", of(made, t));
        async move { ts.get(&r, b(&w.member)).await.json }
    };
    let figs = |c: &Value| c["figures"].as_array().unwrap().iter().map(|f| format!("{}={}", f["label"].as_str().unwrap(), f["value"].as_str().unwrap())).collect::<Vec<_>>().join("; ");
    let c = card("bill").await;
    assert_eq!((c["title"].clone(), c["summary"].clone()), (json!("Electric 1"), json!("$120.50 · monthly · Power Co 1")));
    assert!(figs(&c).starts_with("Amount=$120.50; Next due=") && figs(&c).ends_with("; Last paid=2024-04-14; Auto-pay=no"), "{}", figs(&c));
    assert!(c["url"].as_str().unwrap().ends_with(&format!("/bills/{}", of(made, "bill"))));
    let c = card("bill_payment").await;
    assert_eq!((c["title"].clone(), c["summary"].clone(), figs(&c)), (json!("Electric 1"), json!("paid 2024-04-14"), "Amount=$118.20".into()));
    assert!(c["url"].as_str().unwrap().ends_with(&format!("/bills/{}", of(made, "bill"))), "a child's card opens its parent: {}", c["url"]);
    let c = card("credit_account").await;
    assert_eq!(c["summary"], json!("credit card · Acme Bank"));
    assert_eq!(figs(&c), "Balance=$400.00; APR=21.99%; Minimum due=$8.00; Limit=$5,000.00");
    assert!(!c.to_string().contains("4242"), "the account number stays off cards");
    assert_eq!(figs(&card("goal").await), "Saved=$2,500.00; Target=$10,000.00; Percent=25%");
    assert_eq!(figs(&card("monthly_budget").await), "Target=$500.00; Manual spent=$45.10");
    assert_eq!(figs(&card("paycheck").await), "Gross=$3,400.00; Net=$2,510.33");
    assert_eq!(figs(&card("btc_wallet").await), "Sats=250,000", "no USD without a price");
    assert_eq!(card("company").await["summary"], json!("1 bill"));
}

#[tokio::test]
async fn type_rules() {
    let w = &world();
    let ts = &w.ts;
    let h = "/api/v1/households/home";
    let bad = |p: &'static str, body: Value, want: &'static str| {
        let path = format!("{h}/{p}");
        async move {
            let r = ts.post(&path, b(&w.owner), &body).await;
            assert_eq!((r.code(), r.json["error"].clone()), (400, json!(format!("validation error: {want}"))), "{p} {body}");
        }
    };
    bad("companies", json!({"name": "A", "normalized_name": "a"}), "normalized_name can't be changed").await;
    bad("bills", json!({"name": "A", "amount": "1", "subcategory": "OTHER", "next_due_date": "2026-01-01"}), "next_due_date can't be changed").await;
    bad("bills", json!({"name": "A", "amount": "1", "subcategory": "OTHER", "status_history": ["x"]}), "status_history").await;
    bad("bills", json!({"name": "A", "amount": "1", "subcategory": "NOPE"}), "subcategory").await;
    bad("goals", json!({"name": "A", "color": "red"}), "color").await;
    bad("monthly-budgets", json!({"period_month": "2024-13"}), "period_month").await;
    bad("monthly-budgets", json!({"period_month": "2024-05", "categories": [{"key": "NOPE"}]}), "categories").await;
    bad("monthly-budgets", json!({"period_month": "2024-05", "categories": [{"key": "DINING"}, {"key": "DINING"}]}), "categories").await;
    bad("monthly-budgets", json!({"period_month": "2024-05", "categories": [{"key": "DINING", "target": "1e3"}]}), "categories").await;
    bad("bank-accounts", json!({"name": "A", "account_type": null}), "account_type").await;
    // Companies are deduplicated by their normalized name, per person.
    let c = ts.create(b(&w.owner), "home", "companies", json!({"name": "  Power   CO "})).await;
    assert_eq!(c["normalized_name"], json!("power co"));
    assert_eq!(ts.post(&format!("{h}/companies"), b(&w.owner), &json!({"name": "power co"})).await.code(), 409);
    assert_eq!(ts.post(&format!("{h}/companies"), b(&w.member), &json!({"name": "power co"})).await.code(), 201);
    // A budget category's kind comes from its key, whatever was sent.
    let m = ts.create(b(&w.owner), "home", "monthly-budgets", json!({"period_month": "2024-05", "categories": [
        {"key": "UTILITIES", "kind": "VARIABLE", "target": 10.5, "manual_spent": "3"}, {"key": "GROCERIES", "kind": "BILL"}]})).await;
    assert_eq!(m["categories"], json!([
        {"key": "UTILITIES", "kind": "bill", "target": "10.5", "manual_spent": "0"},
        {"key": "GROCERIES", "kind": "variable", "target": "0", "manual_spent": "0"}]));
    // Paychecks filter by year.
    let p = ts.create(b(&w.owner), "home", "paycheck-settings", json!({})).await;
    for d in ["2023-12-29", "2024-01-12", "2024-12-27"] {
        ts.create(b(&w.owner), "home", "paychecks", json!({"paycheck_settings_id": id(&p), "pay_date": d, "gross_pay": "1", "net_pay": "1"})).await;
    }
    assert_eq!(ts.get(&format!("{h}/paychecks?year=2024"), b(&w.owner)).await.json["paychecks"].as_array().unwrap().len(), 2);
    assert_eq!(ts.get(&format!("{h}/paychecks?year=x"), b(&w.owner)).await.code(), 400);
}

#[tokio::test]
async fn TestInvOnePerPerson() {
    let w = &world();
    let ts = &w.ts;
    for (p, body) in [("paycheck-settings", json!({"visibility": "private"})), ("monthly-budgets", json!({"period_month": "2024-05", "visibility": "private"}))] {
        let u = format!("/api/v1/households/home/{p}");
        let first = ts.post(&u, b(&w.owner), &body).await;
        assert_eq!(first.code(), 201);
        let r = ts.post(&u, b(&w.owner), &body).await;
        assert_eq!((r.code(), r.json.clone()), (409, json!({"error": "conflict"})), "[F14] a second {p}");
        assert_eq!(ts.post(&u, b(&w.member), &body).await.code(), 201, "[F14] another person's {p}");
        // Deleting it makes room for a new one; the old one can't come back beside it.
        let one = format!("{u}/{}", id(&first.json));
        assert_eq!(ts.delete(&one, b(&w.owner)).await.code(), 204);
        assert_eq!(ts.post(&u, b(&w.owner), &body).await.code(), 201);
        assert_eq!(ts.post(&format!("{one}/restore"), b(&w.owner), &json!({})).await.code(), 409);
    }
}
