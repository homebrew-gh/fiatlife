//! The figures taxes are worked out from, by year (SCHEMA §2.24).
#![allow(non_snake_case)]

mod common;
use common::*;

const P: &str = "/api/v1/households/home";

fn tops() -> Value {
    json!({"SINGLE": [100, 200, 300, 400, 500, 600], "MARRIED_FILING_JOINTLY": ["200", 400, 600, 800, 1000, 1200.5], "MARRIED_FILING_SEPARATELY": [100, 200, 300, 400, 500, 600], "HEAD_OF_HOUSEHOLD": [150, 250, 350, 450, 550, 650]})
}
fn deduction() -> Value {
    json!({"SINGLE": 17000, "MARRIED_FILING_JOINTLY": 34000, "MARRIED_FILING_SEPARATELY": 17000, "HEAD_OF_HOUSEHOLD": 25500})
}
fn from() -> Value {
    json!([{"title": "IRS", "url": "https://www.irs.gov/made-up"}])
}
fn answer(t: &str) -> Value {
    serde_json::from_str(t.split_once('\n').unwrap().1).unwrap()
}
fn key(w: &World) -> String {
    w.ts.mint(&w.owner, "mcp", &["read", "draft"], &["*"], &["private", "household"]).1
}
async fn put(w: &World, who: Cred<'_>, v: Value) -> Resp {
    w.ts.send("PUT", &format!("{P}/tax-figures/2028"), who, Some(&v)).await
}

#[tokio::test]
async fn TestInvTaxFiguresCountOnlyOnceAPersonUsesThem() {
    let w = world();
    let (k, other) = (key(&w), key(&w));
    let me = || b(&w.owner);
    let send = |extra: Value| {
        let mut v = json!({"household": "home", "year": 2028, "sources": from()});
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        v
    };
    let (err, t) = mcp(&w.ts, &k, "submit_tax_figures", send(json!({"brackets": {"up_to": tops()}, "state_rates": {"PA": "3.07"}, "message": "SSA isn't out yet"}))).await;
    assert!(!err, "{t}");
    let first = answer(&t)["draft_id"].as_str().unwrap().to_string();
    let l = w.ts.get(&format!("{P}/tax-figures"), me()).await.json;
    assert_eq!((l["years"].as_array().unwrap().len(), &l["waiting"][0]["message"]), (0, &json!("SSA isn't out yet")));
    assert!(l["waiting"][0]["from"].is_string(), "the key's name");
    assert_eq!(l["waiting"][0]["figures"]["brackets"]["rates"], json!([10.0, 12.0, 22.0, 24.0, 32.0, 35.0, 37.0]));
    assert_eq!(l["waiting"][0]["figures"]["brackets"]["up_to"]["MARRIED_FILING_JOINTLY"][5], "1200.50");
    // Sent again: it takes the first one's place, so nobody uses what they didn't see.
    let (_, t) = mcp(&w.ts, &k, "submit_tax_figures", send(json!({"standard_deduction": deduction()}))).await;
    let id = answer(&t)["draft_id"].as_str().unwrap().to_string();
    let l = w.ts.get(&format!("{P}/tax-figures"), me()).await.json;
    assert_eq!((l["waiting"].as_array().unwrap().len(), &l["waiting"][0]["id"]), (1, &json!(id)));
    let used = |d: &str, v: i64| json!({"figures": {"standard_deduction": deduction()}, "sources": from(), "expected_version": v, "draft_id": d});
    assert_eq!(put(&w, me(), used(&first, 0)).await.code(), 409);

    // No key can use, discard or take away figures, and one doesn't see another's.
    assert_eq!(put(&w, Cred::Bearer(&k), used(&id, 0)).await.code(), 401);
    for path in ["tax-figures/2028".to_string(), format!("tax-figure-drafts/{id}")] {
        assert_eq!(w.ts.send("DELETE", &format!("{P}/{path}"), Cred::Bearer(&k), None).await.code(), 401);
    }
    let seen = |t: String| answer(&t)["waiting"].as_array().unwrap().len();
    assert_eq!((seen(mcp(&w.ts, &k, "tax_figures", json!({"household": "home"})).await.1), seen(mcp(&w.ts, &other, "tax_figures", json!({"household": "home"})).await.1)), (1, 0));

    let r = put(&w, me(), used(&id, 0)).await;
    assert_eq!((r.code(), &r.json["version"], &r.json["figures"]["standard_deduction"]["SINGLE"]), (200, &json!(1), &json!("17000.00")), "{}", r.json);
    assert_eq!(put(&w, me(), json!({"figures": {"state_rates": {"PA": 3}}, "expected_version": 0})).await.code(), 409, "a stale copy");
    let l = w.ts.get(&format!("{P}/tax-figures"), me()).await.json;
    assert_eq!((l["years"].as_array().unwrap().len(), l["waiting"].as_array().unwrap().len()), (1, 0));
    for code in [200, 404] {
        assert_eq!(w.ts.send("DELETE", &format!("{P}/tax-figures/2028"), me(), None).await.code(), code);
    }
}

#[tokio::test]
async fn figures_that_cant_be_right_are_refused() {
    let w = world();
    let k = key(&w);
    let with = |path: &str, v: Value| {
        let mut b = json!({"household": "home", "year": 2028, "sources": from(), "brackets": {"up_to": tops()}, "standard_deduction": deduction(), "social_security_wage_base": 200000, "state_rates": {"PA": 3.07}});
        *b.pointer_mut(path).unwrap() = v;
        b
    };
    assert!(!mcp(&w.ts, &k, "submit_tax_figures", with("/year", json!(2028))).await.0);
    for (path, v, says) in [
        ("/year", json!(28), "year"),
        ("/sources", json!([]), "sources"),
        ("/sources/0/url", json!("javascript:alert(1)"), "sources.url"),
        ("/brackets/up_to/SINGLE", json!([100, 200, 300, 400, 500]), "SINGLE"),
        ("/brackets/up_to/SINGLE/1", json!(100), "must rise"),
        ("/brackets/up_to/SINGLE/0", json!(-5), "SINGLE"),
        ("/brackets/up_to/MARRIED_FILING_JOINTLY/0", json!(50), "check the columns"),
        ("/brackets", json!({"rates": [0.1, 0.12, 0.1], "up_to": tops()}), "must rise"),
        ("/standard_deduction", json!({"SINGLE": 17000}), "standard_deduction"),
        ("/social_security_wage_base", json!(0), "social_security_wage_base"),
        ("/state_rates", json!({"Pennsylvania": 3.07}), "two-letter"),
        ("/state_rates/PA", json!(307), "state_rates.PA"),
    ] {
        let (err, t) = mcp(&w.ts, &k, "submit_tax_figures", with(path, v)).await;
        assert!(err && t.contains(says), "{path}: {t}");
    }
}
