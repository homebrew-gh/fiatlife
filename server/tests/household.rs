//! [F15] Mine, theirs and combined add up, and show only what was shared (SCHEMA §1.6).
#![allow(non_snake_case)]

mod common;
use common::*;
use fiatlife::rules::money;

async fn net(w: &World, p: &Person, q: &str) -> Value {
    let r = w.ts.get(&format!("/api/v1/households/home/net-worth{q}"), b(p)).await;
    assert_eq!(r.code(), 200, "{q}: {}", r.json);
    r.json
}
async fn add(w: &World, p: &Person, pl: &str, v: Value) -> Value {
    w.ts.create(b(p), "home", pl, v).await
}
const FIGURES: &[&str] = &["cash", "physical_cash", "invested", "home_value", "mortgage_debt", "other_debt", "assets", "debt", "total"];

/// Shared, joint and private accounts for both people.
async fn fill(w: &World) {
    for (p, n) in [(&w.owner, 1), (&w.member, 2)] {
        add(w, p, "bank-accounts", json!({"name": "c", "balance": format!("{n}000.10"), "visibility": "household"})).await;
        add(w, p, "bank-accounts", json!({"name": "ira", "account_type": "RETIREMENT", "balance": format!("{n}0000.20"), "visibility": "household"})).await;
        add(w, p, "bank-accounts", json!({"name": "SECRETBANK", "balance": format!("{n}7777"), "visibility": "private"})).await;
        add(w, p, "cash-holdings", json!({"name": "safe", "amount": "0.30", "visibility": "household"})).await;
        add(w, p, "credit-accounts", json!({"name": "card", "account_type": "CREDIT_CARD", "current_balance": format!("{n}50.05"), "visibility": "household"})).await;
        add(w, p, "btc-wallets", json!({"name": "w", "sats": 50_000_000, "visibility": "household"})).await;
    }
    add(w, &w.owner, "bank-accounts", json!({"name": "joint", "balance": "500", "joint": true, "visibility": "household"})).await;
    add(w, &w.member, "credit-accounts", json!({"name": "house", "account_type": "MORTGAGE", "current_balance": "200000", "home_price": "300000", "joint": true, "visibility": "household"})).await;
}

#[tokio::test]
async fn TestInvHouseholdViewsAddUp() {
    let w = &world();
    let ts = &w.ts;
    fill(w).await;
    for (me, other) in [(&w.owner, &w.member), (&w.member, &w.owner)] {
        let (all, mine, theirs) = (net(w, me, "").await, net(w, me, "?owner=me").await, net(w, me, &format!("?owner={}", other.id)).await);
        assert_eq!(net(w, me, "?owner=all").await, all);
        assert_eq!(net(w, me, &format!("?owner={}", me.id)).await, mine);
        for f in FIGURES {
            let v = |j: &Value| money(j[*f].as_str().unwrap()).unwrap();
            assert_eq!(v(&all), v(&mine) + v(&theirs), "[F15] {f}: all isn't mine + theirs");
            let parts: i128 = all["by_person"].as_object().unwrap().values().map(v).sum();
            assert_eq!(v(&all), parts, "[F15] {f}: by_person doesn't add up");
        }
        assert_eq!(all["by_person"]["joint"]["cash"], "500.00");
        assert_eq!(all["by_person"]["joint"]["home_value"], "300000.00");
        assert_eq!((all["bitcoin_sats"].clone(), all["bitcoin_usd"].clone(), all["btc_price"].clone()), (json!(100_000_000), Value::Null, Value::Null));
    }
    ts.sql(|c| homebrew_server::db::meta_set(c, "btc_price_json", r#"{"usd":"60000","as_of_utc":"2024-05-01T00:00:00.000Z","source":"mempool"}"#).unwrap());
    let all = net(w, &w.owner, "").await;
    assert_eq!((all["bitcoin_usd"].clone(), all["btc_price"]["usd"].clone()), (json!("60000.00"), json!("60000")));
    assert_eq!(ts.get("/api/v1/btc/price", b(&w.reader)).await.json["usd"], "60000");
    // Every list: all = mine + theirs, for each caller.
    make_all(ts, b(&w.owner), "home", "household", 1).await;
    make_all(ts, b(&w.member), "home", "household", 2).await;
    make_all(ts, b(&w.owner), "home", "private", 3).await;
    add(w, &w.owner, "bills", json!({"name": "tagged", "amount": "1", "subcategory": "OTHER", "person_user_id": w.member.id})).await;
    let mut n = 0;
    for (t, pl) in TYPES {
        let ids = |p: &'static str, q: String, who: String| async move {
            let r = ts.get(&format!("/api/v1/households/home/{p}?owner={q}"), Cred::Bearer(&who)).await;
            assert_eq!(r.code(), 200, "{p} {q}");
            r.json[p.replace('-', "_")].as_array().unwrap().iter().map(id).collect::<std::collections::BTreeSet<_>>()
        };
        for (me, other) in [(&w.owner, &w.member), (&w.member, &w.owner)] {
            let s = me.session.clone();
            let all = ids(pl, "all".into(), s.clone()).await;
            let mine = ids(pl, "me".into(), s.clone()).await;
            let theirs = ids(pl, other.id.clone(), s.clone()).await;
            // The household has one budget; it lists under whoever made it.
            let both = *t == "monthly_budget" || (!mine.is_empty() && !theirs.is_empty());
            assert!(mine.is_disjoint(&theirs) && !all.is_empty() && both, "[F15] {t}");
            assert_eq!(&mine | &theirs, all, "[F15] {t}: all isn't the union");
            assert_eq!(ts.get(&format!("/api/v1/households/home/{pl}?owner=nope"), b(me)).await.code(), 400);
            n += 1;
        }
    }
    assert_eq!(n, 24, "[B19]");
    // A bill is its tagged person's.
    let r = ts.get("/api/v1/households/home/bills?owner=me", b(&w.member)).await;
    assert!(r.json["bills"].as_array().unwrap().iter().any(|x| x["name"] == "tagged"));
}

#[tokio::test]
async fn TestInvHouseholdViewsHidePrivate() {
    let w = &world();
    fill(w).await;
    let paths = ["net-worth", "bills/due", "bank-accounts", "credit-accounts"];
    // What the member sees doesn't change with anything private the owner does.
    let snap = |p: Person| {

        async move {
            let mut out = vec![];
            for path in paths {
                for q in ["all".to_string(), "me".into(), w.owner.id.clone(), w.member.id.clone()] {
                    let r = w.ts.get(&format!("/api/v1/households/home/{path}?owner={q}"), b(&p)).await;
                    assert_eq!(r.code(), 200, "{path}");
                    out.push(r.body);
                }
            }
            out
        }
    };
    let member = w.ts.person("extra", false);
    w.ts.join(&w.home, &member, "contributor");
    let before = snap(member).await;
    let member2 = w.ts.person("extra2", false);
    w.ts.join(&w.home, &member2, "contributor");
    add(w, &w.owner, "bank-accounts", json!({"name": "SECRETBANK", "balance": "99999", "visibility": "private"})).await;
    add(w, &w.owner, "credit-accounts", json!({"name": "SECRETCARD", "current_balance": "5000", "due_day": 1, "visibility": "private"})).await;
    let after = snap(member2).await;
    assert_eq!(before, after, "[F15] a private record changed another member's view");
    for x in &after {
        assert!(!String::from_utf8_lossy(x).contains("SECRET"), "[F15]");
    }
    // Shared nothing, owns nothing, or isn't in the household: all the same.
    let ghost = homebrew_server::util::new_id();
    for path in paths {
        let get = |o: String| {

            async move { w.ts.get(&format!("/api/v1/households/home/{path}?owner={o}"), b(&w.member)).await }
        };
        let (a, z, s) = (get(w.reader.id.clone()).await, get(ghost.clone()).await, get(w.stranger.id.clone()).await);
        assert_eq!((a.code(), &a.body), (z.code(), &z.body), "[F15] {path}");
        assert_eq!((a.code(), &a.body), (s.code(), &s.body), "[F15] {path}");
    }
}

#[tokio::test]
async fn TestInvJointNeedsHousehold() {
    let w = &world();
    let ts = &w.ts;
    for (t, pl) in [("credit_account", "credit-accounts"), ("bank_account", "bank-accounts"), ("btc_wallet", "btc-wallets"), ("cash_holding", "cash-holdings"), ("goal", "goals")] {
        let r = ts.post(&format!("/api/v1/households/home/{pl}"), b(&w.owner), &json!({"name": "x", "joint": true, "visibility": "private"})).await;
        assert_eq!((r.code(), r.json["error"].clone()), (400, json!("validation error: joint")), "[F15] {t} create");
        let x = add(w, &w.owner, pl, json!({"name": "x", "joint": true, "visibility": "household"})).await;
        let u = url("home", t, &id(&x));
        let r = ts.patch(&u, b(&w.owner), &json!({"expected_version": 1, "visibility": "private"})).await;
        assert_eq!((r.code(), r.json["error"].clone()), (400, json!("validation error: joint")), "[F15] {t} narrow");
        assert_eq!(ts.get(&u, b(&w.member)).await.json["joint"], json!(true), "[F15] nothing changed");
        let r = ts.patch(&u, b(&w.owner), &json!({"expected_version": 1, "visibility": "private", "joint": false})).await;
        assert_eq!(r.code(), 200, "[F15] {t}: {}", r.json);
    }
}

#[tokio::test]
async fn TestInvBulkShareOwnOnly() {
    let w = &world();
    let ts = &w.ts;
    let share = |v: Value, who: String| async move { ts.post("/api/v1/households/home/share", Cred::Bearer(&who), &v).await };
    let (o, m) = (w.owner.session.clone(), w.member.session.clone());
    make_all(ts, b(&w.owner), "home", "private", 1).await;
    let theirs = add(w, &w.member, "goals", json!({"name": "m", "visibility": "private"})).await;
    let shared = add(w, &w.member, "goals", json!({"name": "m2", "visibility": "household"})).await;
    let mine = add(w, &w.owner, "goals", json!({"name": "o2", "visibility": "private"})).await;
    let private = || ts.count("SELECT (SELECT count(*) FROM goals WHERE visibility = 'private') + (SELECT count(*) FROM paychecks WHERE visibility = 'private')");
    let n = private();
    // Someone else's private record is missing; their shared one isn't yours to change. Nothing moves.
    let r = share(json!({"visibility": "household", "ids": [id(&mine), id(&theirs)]}), o.clone()).await;
    assert_eq!(r.code(), 404, "[F15]");
    let r = share(json!({"visibility": "private", "ids": [id(&shared)]}), o.clone()).await;
    assert_eq!(r.code(), 403, "[F15]");
    let r = share(json!({"visibility": "household", "ids": [id(&mine), homebrew_server::util::new_id()]}), o.clone()).await;
    assert_eq!(r.code(), 404, "[F15]");
    assert_eq!(private(), n, "[F15] a refused share changed something");
    for bad in [json!({"visibility": "household"}), json!({"visibility": "x", "types": ["goal"]}), json!({"visibility": "household", "types": ["nope"]}), json!({"visibility": "household", "types": ["paycheck"]}), json!({"visibility": "household", "types": "goal"})] {
        assert_eq!(share(bad.clone(), o.clone()).await.code(), 400, "{bad}");
    }
    let (_, tok) = ts.mint(&w.owner, "api", &["read", "draft", "write"], &["*"], &["private", "household"]);
    assert!([401, 403].contains(&share(json!({"visibility": "household", "types": ["goal"]}), tok).await.code()), "a token can't share in bulk");
    // By type: the caller's own, children with their parent, and nobody else's.
    let r = share(json!({"visibility": "household", "types": ["goal", "paycheck_settings"]}), o.clone()).await;
    assert_eq!((r.code(), r.json.clone()), (200, json!({"changed": 3})), "[F15]");
    assert_eq!(private(), 1, "[F15] only the member's own private goal is left");
    assert_eq!(ts.get("/api/v1/households/home/paychecks", b(&w.member)).await.json["paychecks"].as_array().unwrap().len(), 1);
    // Again changes nothing; back again works.
    assert_eq!(share(json!({"visibility": "household", "types": ["goal"]}), o.clone()).await.json, json!({"changed": 0}));
    assert_eq!(share(json!({"visibility": "private", "ids": [id(&mine)]}), o).await.json, json!({"changed": 1}));
    assert_eq!(ts.get(&url("home", "goal", &id(&mine)), Cred::Bearer(&m)).await.code(), 404);
}

#[tokio::test]
async fn TestInvMaskedReferenceRevealsNothing() {
    let w = &world();
    let ts = &w.ts;
    let mask = json!({"private": true});
    let bank = add(w, &w.owner, "bank-accounts", json!({"name": "SECRETBANK", "balance": "7", "visibility": "private"})).await;
    let card = add(w, &w.owner, "credit-accounts", json!({"name": "SECRETCARD", "current_balance": "100", "visibility": "private"})).await;
    let co = add(w, &w.owner, "companies", json!({"name": "SECRETCO", "visibility": "private"})).await;
    let x = add(w, &w.owner, "bills", json!({"name": "Loan", "amount": "10", "subcategory": "OTHER_LOAN", "company_id": id(&co), "credit_account_id": id(&card), "pay_from_bank_account_id": id(&bank), "pay_from_credit_account_id": id(&card)})).await;
    let (i, hidden) = (id(&x), [id(&bank), id(&card), id(&co), "SECRET".into()]);
    let (_, mcp_tok) = ts.mint(&w.member, "mcp", &["read", "draft"], &["*"], &["household"]);
    let clean = |what: &str, t: &str| {
        for h in &hidden {
            assert!(!t.contains(h.as_str()), "[F15] {what} reveals {h}: {t}");
        }
    };
    for p in [url("home", "bill", &i), "/api/v1/households/home/bills".into(), "/api/v1/households/home/bills/due?within_days=366".into(), "/api/v1/households/home/changes".into(),
        "/api/v1/households/home/search?q=loan".into(), format!("/api/v1/cards/fiatlife:bill:{i}"), format!("/api/v1/records/fiatlife:bill:{i}"), "/api/v1/households/home/net-worth".into()] {
        for who in [&w.member, &w.reader] {
            let r = ts.get(&p, b(who)).await;
            assert_eq!(r.code(), 200, "{p}");
            clean(&p, &String::from_utf8_lossy(&r.body));
        }
    }
    for (tool, args) in [("get", json!({"ref": format!("fiatlife:bill:{i}")})), ("bills_due", json!({"household": "home", "within_days": 366})), ("list_records", json!({"household": "home", "type": "bill"}))] {
        let (err, t) = mcp(ts, &mcp_tok, tool, args).await;
        assert!(!err, "{tool}: {t}");
        clean(tool, &t);
    }
    let u = url("home", "bill", &i);
    let g = ts.get(&u, b(&w.member)).await.json;
    for f in ["company_id", "credit_account_id", "pay_from_bank_account_id", "pay_from_credit_account_id"] {
        assert_eq!(g[f], mask, "[F15] {f}");
        let r = ts.patch(&u, b(&w.member), &json!({"expected_version": 1, f: null})).await;
        assert_eq!((r.code(), r.json["error"].clone()), (400, json!(format!("validation error: {f}"))));
    }
    assert_eq!(ts.patch(&u, b(&w.member), &json!({"expected_version": 1, "amount": "12"})).await.code(), 200);
    assert_eq!(ts.get(&u, b(&w.owner)).await.json["company_id"], json!(id(&co)), "[F15] the other person's edit left it alone");
    // The four masked fields are the only references that may be wider than their target.
    let masked: Vec<_> = fiatlife::app().records.iter().flat_map(|r| r.fields.iter().filter(|f| f.masked).map(|f| (r.name, f.name)).collect::<Vec<_>>()).collect();
    assert_eq!(masked, [("bill", "company_id"), ("bill", "credit_account_id"), ("bill", "pay_from_bank_account_id"), ("bill", "pay_from_credit_account_id")]);
}
