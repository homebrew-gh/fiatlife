//! [B2] Derived data follows its source: no card, due list, expiring list, summary, history,
//! search, backlink, list filter or feed entry counts, sums, dates or names a record the caller
//! can't see (INVARIANTS B2).
#![allow(non_snake_case)]

mod common;
use common::*;

const SECRET: &str = "ZZSECRETZZ";

/// Everything a member derives from the household, as one comparable list.
async fn derived_view(ts: &TestServer, cred: Cred<'_>, made: &[(&'static str, String)]) -> Vec<(String, String)> {
    let p = "/api/v1/households/home";
    let mut paths = vec![
        format!("{p}/bills/due?within_days=366"),
        format!("{p}/net-worth"),
        format!("{p}/net-worth/history?days=30"),
        format!("{p}/companies/{}/history", of(made, "company")),
        format!("{p}/search?q={SECRET}"),
        format!("{p}/search?q=Truck"),
        format!("{p}/bills?company_id={}", of(made, "company")),
        format!("{p}/bank-accounts?account_type=CHECKING"),
        format!("{p}/goals?owner=me"),
    ];
    for (t, i) in made {
        paths.push(format!("/api/v1/cards/fiatlife:{t}:{i}"));
        paths.push(format!("/api/v1/links?ref=fiatlife:{t}:{i}"));
    }
    for (_, pl) in TYPES {
        paths.push(format!("/api/v1/households/home/{pl}"));
    }
    let mut out = vec![];
    for p in paths {
        let r = ts.get(&p, cred).await;
        assert!(r.code() == 200 || r.code() == 404, "{p}: {}", String::from_utf8_lossy(&r.body));
        out.push((p, format!("{} {}", r.code(), String::from_utf8_lossy(&r.body))));
    }
    let (items, _, _) = ts.feed_all(cred, "home", 500).await;
    out.push(("feed".into(), serde_json::to_string(&items).unwrap()));
    out
}

#[tokio::test]
async fn TestInvDerivedFollowsSource() {
    let w = world();
    let ts = &w.ts;
    let made = make_all(ts, b(&w.owner), "home", "household", 1).await;
    let before_member = derived_view(ts, b(&w.member), &made).await;
    let before_owner = derived_view(ts, b(&w.owner), &made).await;
    let (_, narrow) = ts.mint(&w.owner, "api", &["read"], &["*"], &["household"]);
    let before_narrow = derived_view(ts, Cred::Bearer(&narrow), &made).await;
    let p = "/api/v1/households/home";
    let goal = of(&made, "goal");
    let mut hidden = vec![];
    for (pl, body) in [
        ("companies", json!({"name": format!("{SECRET} co"), "links": [{"ref": format!("fiatlife:goal:{goal}")}]})),
        ("bank-accounts", json!({"name": format!("{SECRET} bank"), "account_type": "CHECKING", "balance": "7731.29"})),
        ("credit-accounts", json!({"name": format!("{SECRET} card"), "current_balance": "9917.83", "due_day": 1})),
        ("btc-wallets", json!({"name": format!("{SECRET} wallet"), "sats": 123_456_789})),
        ("cash-holdings", json!({"name": format!("{SECRET} safe"), "amount": "7731.29"})),
        ("goals", json!({"name": format!("{SECRET} Truck")})),
    ] {
        let mut body = body;
        body["visibility"] = json!("private");
        let r = ts.post(&format!("{p}/{pl}"), b(&w.owner), &body).await;
        assert_eq!(r.code(), 201, "{pl}: {}", String::from_utf8_lossy(&r.body));
        hidden.push(id(&r.json));
    }
    let after_member = derived_view(ts, b(&w.member), &made).await;
    let after_narrow = derived_view(ts, Cred::Bearer(&narrow), &made).await;
    let after_owner = derived_view(ts, b(&w.owner), &made).await;
    let mut checked = 0;
    for (who, before, after) in [("member", &before_member, &after_member), ("household-only token", &before_narrow, &after_narrow)] {
        for ((p, a), (_, z)) in before.iter().zip(after.iter()) {
            assert!(!z.contains(SECRET) && !hidden.iter().any(|h| z.contains(h.as_str())), "[B2] {who}: {p} names a hidden record: {z}");
            assert_eq!(a, z, "[B2] {who}: {p} changed because of records it can't see");
            checked += 1;
        }
    }
    // The owner sees the difference on each kind of derived data (B19: the hidden records were real).
    let differs = |needle: &str| before_owner.iter().zip(after_owner.iter()).any(|((p, a), (_, z))| p.contains(needle) && a != z);
    for needle in ["bills/due", "net-worth", "net-worth/history", "search?q=ZZ", "search?q=Truck", "bank-accounts?", "goals?owner", &format!("links?ref=fiatlife:goal:{goal}"), "feed"] {
        assert!(differs(needle), "[B19] the owner's {needle} didn't change; the hidden records tested nothing");
    }
    assert!(checked >= 2 * 40, "[B19] only {checked} derived views were compared");
    // A deleted payment leaves every sum and date that counted it.
    let c = of(&made, "company");
    let before = ts.get(&format!("{p}/companies/{c}/history"), b(&w.member)).await.json;
    assert_eq!((before["total_paid"].clone(), before["payment_count"].clone()), (json!("118.20"), json!(1)));
    assert_eq!(ts.delete(&format!("{p}/bill-payments/{}", of(&made, "bill_payment")), b(&w.owner)).await.code(), 204);
    for who in [&w.member, &w.owner] {
        let h = ts.get(&format!("{p}/companies/{c}/history"), b(who)).await.json;
        assert_eq!((h["total_paid"].clone(), h["payment_count"].clone(), h["last_paid_date"].clone()), (json!("0.00"), json!(0), Value::Null), "[B2] a deleted payment still counts");
        for r in [format!("fiatlife:company:{c}"), format!("fiatlife:bill:{}", of(&made, "bill"))] {
            assert!(!ts.get(&format!("/api/v1/cards/{r}"), b(who)).await.json.to_string().contains("2024-04-14"), "[B2] {r}'s card still shows a deleted payment");
        }
    }
}
