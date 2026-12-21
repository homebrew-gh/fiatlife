//! [F17] What accounts held on past days: kept once a day, following edits, and shown only to
//! people who can see the account (SCHEMA §2.17).
#![allow(non_snake_case)]

mod common;
use common::*;

const DAY: u64 = 86_400;

/// A scheduler pass, and whatever it queued.
async fn pass(ts: &TestServer) {
    homebrew_server::jobs::scheduler_once(&ts.state).await.unwrap();
    ts.run_jobs().await;
}

async fn history(ts: &TestServer, p: &Person, q: &str) -> Value {
    let r = ts.get(&format!("/api/v1/households/home/net-worth/history{q}"), b(p)).await;
    assert_eq!(r.code(), 200, "{q}: {}", r.json);
    r.json
}
fn totals(h: &Value) -> Vec<&str> {
    h["days"].as_array().unwrap().iter().map(|d| d["total"].as_str().unwrap()).collect()
}
fn values(h: &Value, name: &str) -> Value {
    h["accounts"].as_array().unwrap().iter().find(|a| a["name"] == name).unwrap_or_else(|| panic!("no {name} in {h}"))["values"].clone()
}
async fn patch(ts: &TestServer, p: &Person, pl: &str, rec: &Value, mut v: Value) -> Value {
    v["expected_version"] = rec["version"].clone();
    let r = ts.patch(&format!("/api/v1/households/home/{pl}/{}", id(rec)), b(p), &v).await;
    assert_eq!(r.code(), 200, "{}", r.json);
    r.json
}

#[tokio::test(flavor = "multi_thread")]
async fn TestInvBalanceHistory() {
    let w = world();
    let ts = &w.ts;
    let o = &w.owner;
    // Accounts from before this version have no rows until the first day's job.
    let bank = ts.create(b(o), "home", "bank-accounts", json!({"name": "Checking", "balance": "1000", "visibility": "household"})).await;
    let loan = ts.create(b(o), "home", "credit-accounts", json!({"name": "House", "account_type": "MORTGAGE", "current_balance": "200", "home_price": "500", "visibility": "household"})).await;
    ts.sql(|c| c.execute("DELETE FROM balance_days", []).unwrap());
    let h = history(ts, o, "").await;
    assert_eq!(totals(&h), ["1300.00"], "today is always known");
    pass(ts).await;
    pass(ts).await;
    assert_eq!(ts.count("SELECT count(*) FROM balance_days"), 2);

    // Day 2: the last edit of the day is what the day keeps.
    ts.advance(DAY);
    pass(ts).await;
    let bank = patch(ts, o, "bank-accounts", &bank, json!({"balance": "900"})).await;
    let bank = patch(ts, o, "bank-accounts", &bank, json!({"balance": "800.5"})).await;
    // Days 3 and 4: the server was off. Day 5: a new wallet, before any price is known.
    ts.advance(3 * DAY);
    pass(ts).await;
    ts.create(b(o), "home", "btc-wallets", json!({"name": "Cold", "sats": 50_000_000, "visibility": "household"})).await;
    let h = history(ts, o, "").await;
    assert_eq!(totals(&h), ["1300.00", "1100.50", "1100.50", "1100.50", "1100.50"]);
    assert_eq!(values(&h, "Checking"), json!(["1000.00", "800.50", "800.50", "800.50", "800.50"]));
    assert_eq!(values(&h, "Cold"), json!([null, null, null, null, "50000000"]));
    assert_eq!((&h["days"][4]["bitcoin_usd"], &h["days"][3]["bitcoin_usd"]), (&Value::Null, &json!("0.00")));

    // Each day keeps its own bitcoin price and home price.
    let price = |usd: &str| {
        ts.sql(|c| {
            homebrew_server::db::meta_set(c, "btc_price_json", &json!({"usd": usd, "as_of_utc": ts.state.now(), "source": "x"}).to_string()).unwrap();
            c.execute("INSERT INTO btc_price_days (day, usd) VALUES (?1, ?2)", [&ts.state.today(), usd]).unwrap()
        })
    };
    price("100");
    ts.advance(DAY);
    pass(ts).await;
    price("300");
    patch(ts, o, "credit-accounts", &loan, json!({"home_price": "600", "current_balance": "150"})).await;
    let h = history(ts, o, "?days=2").await;
    assert_eq!(totals(&h), ["1150.50", "1400.50"], "{h}");
    assert_eq!(h["days"].as_array().unwrap().last().unwrap()["date"], ts.state.today());
    // The last point is what `/net-worth` answers.
    let now = ts.get("/api/v1/households/home/net-worth", b(o)).await.json;
    for k in ["cash", "bitcoin_usd", "home_value", "mortgage_debt", "assets", "debt", "total"] {
        assert_eq!(h["days"][1][k], now[k], "{k}");
    }
    // A window that starts between rows still knows what came before it.
    ts.sql(|c| c.execute("DELETE FROM balance_days WHERE day > (SELECT min(day) FROM balance_days)", []).unwrap());
    assert_eq!(values(&history(ts, o, "?days=2").await, "Checking"), json!(["1000.00", "800.50"]));

    for q in ["?days=0", "?days=1831", "?days=x", "?owner=nope"] {
        assert_eq!(ts.get(&format!("/api/v1/households/home/net-worth/history{q}"), b(o)).await.code(), 400, "{q}");
    }
    // Deleted, it leaves every past day; restored, it is back; gone for good, so are its rows.
    let url = format!("/api/v1/households/home/bank-accounts/{}", id(&bank));
    assert_eq!(ts.delete(&url, b(o)).await.code(), 204);
    assert!(!history(ts, o, "").await.to_string().contains("Checking"));
    assert_eq!(ts.post(&format!("{url}/restore"), b(o), &json!({})).await.code(), 200);
    assert_eq!(values(&history(ts, o, "?days=2").await, "Checking"), json!(["1000.00", "800.50"]));
    assert_eq!(ts.delete(&format!("{url}?hard=true"), b(o)).await.code(), 204);
    assert_eq!(ts.sql(|c| c.query_row("SELECT count(*) FROM balance_days WHERE record_id = ?1", [id(&bank)], |r| r.get::<_, i64>(0)).unwrap()), 0);
}

/// The past follows the account's sharing as it is now, and mine plus theirs is everything.
#[tokio::test(flavor = "multi_thread")]
async fn TestInvBalanceHistoryFollowsSharing() {
    let w = world();
    let ts = &w.ts;
    let (o, m) = (&w.owner, &w.member);
    ts.create(b(o), "home", "bank-accounts", json!({"name": "Shared", "balance": "10", "visibility": "household"})).await;
    let secret = ts.create(b(o), "home", "bank-accounts", json!({"name": "ZZSECRET", "balance": "7731", "visibility": "private"})).await;
    ts.create(b(m), "home", "cash-holdings", json!({"name": "Safe", "amount": "5", "visibility": "household"})).await;
    ts.advance(DAY);
    pass(ts).await;
    let seen = history(ts, m, "").await;
    assert!(!seen.to_string().contains("ZZSECRET"));
    assert_eq!(totals(&seen), ["15.00", "15.00"]);
    assert_eq!(totals(&history(ts, m, &format!("?owner={}", o.id)).await), ["10.00", "10.00"]);
    assert_eq!(totals(&history(ts, m, "?owner=me").await), ["5.00", "5.00"]);
    assert_eq!(totals(&history(ts, o, "").await), ["7746.00", "7746.00"]);
    // Shared later, it shows with its past; made private again, all of it goes.
    let secret = patch(ts, o, "bank-accounts", &secret, json!({"visibility": "household"})).await;
    assert_eq!(totals(&history(ts, m, "").await), ["7746.00", "7746.00"]);
    patch(ts, o, "bank-accounts", &secret, json!({"visibility": "private"})).await;
    assert_eq!(history(ts, m, "").await, seen);
    assert_eq!(ts.get("/api/v1/households/home/net-worth/history", b(&w.stranger)).await.code(), 404);
}

/// [B13] A snapshot that lost its lease writes nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn TestInvBalanceDayFenced() {
    use std::sync::Arc;
    use tokio::sync::Notify;
    let (started, go) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let (s2, g2, real) = (started.clone(), go.clone(), fiatlife::balances::day_handler());
    let mut a = app();
    a.jobs = vec![(
        "balance_day",
        homebrew_server::jobs::handler(move |ctx| {
            let (started, go, real) = (s2.clone(), g2.clone(), real.clone());
            async move {
                started.notify_one();
                go.notified().await;
                real(ctx).await
            }
        }),
    )];
    let w = Arc::new(world_with(a));
    let ts = &w.ts;
    ts.create(b(&w.owner), "home", "bank-accounts", json!({"name": "c", "balance": "1"})).await;
    ts.sql(|c| c.execute("DELETE FROM balance_days", []).unwrap());
    let run = |lose: bool| {
        let (w, started, go) = (w.clone(), started.clone(), go.clone());
        async move {
            w.ts.enqueue("balance_day", json!({"household_id": w.home}));
            let bg = tokio::spawn({
                let w = w.clone();
                async move { w.ts.run_jobs().await }
            });
            started.notified().await;
            if lose {
                w.ts.advance(homebrew_server::jobs::LEASE_SECS as u64 + 1);
                let lease = homebrew_server::clock::fmt_utc(w.ts.state.clock.now() + time::Duration::seconds(120));
                w.ts.sql(|c| c.execute("UPDATE jobs SET leased_by = 'worker-b', attempts = attempts + 1, lease_expires_utc = ?1 WHERE kind = 'balance_day'", [&lease]).unwrap());
            }
            go.notify_one();
            bg.await.unwrap();
            w.ts.count("SELECT count(*) FROM balance_days")
        }
    };
    assert_eq!(run(true).await, 0, "[B13] a snapshot that lost its lease still wrote");
    assert_eq!(run(false).await, 1, "[B19]");
}
