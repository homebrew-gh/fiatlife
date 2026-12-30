//! [F18] Bank transactions: saved once, sorted the same way each time, shown only with their
//! account, and changed by an agent only where nobody has chosen (SCHEMA §2.18).
#![allow(non_snake_case)]

mod common;
use common::bridge::{token, Bridge};
use common::*;
use std::sync::Arc;

const P: &str = "/api/v1/households/home";
const FEED: &str = "https://bridge.example/simplefin/accounts";
const HOUR: u64 = 3600;
const DAY: i64 = 86_400;

struct X {
    w: World,
    net: Arc<Bridge>,
}

impl X {
    fn new() -> X {
        let net = Bridge::new();
        net.claims();
        X { w: world_with(fiatlife::app_with(net.clone(), Default::default())), net }
    }
    /// Midnight UTC, `n` days ago: how a bank sends a bare date.
    fn ago(&self, n: i64) -> i64 {
        let now = self.w.ts.state.clock.now().unix_timestamp();
        now - now % DAY - n * DAY
    }
    fn date(&self, n: i64) -> String {
        fiatlife::rules::shift_days(&self.w.ts.state.today(), -n).unwrap()
    }
    fn t(&self, id: &str, days_ago: i64, amount: &str, what: &str) -> Value {
        json!({"id": id, "posted": self.ago(days_ago), "amount": amount, "description": what})
    }
    async fn account(&self, who: &Person, pl: &str, key: &str, more: Value) -> String {
        let mut v = json!({"name": key, "simplefin_account_key": format!("C:{key}"), "visibility": "household"});
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        id(&self.w.ts.create(b(who), "home", pl, v).await)
    }
    async fn connect(&self, who: &Person) {
        let r = self.w.ts.post(&format!("{P}/simplefin/connect"), b(who), &json!({"setup_token": token("https://bridge.example/claim/abc")})).await;
        assert_eq!(r.code(), 201, "{}", r.json);
        self.w.ts.run_jobs().await;
    }
    /// The bank's answer, an hour after the last.
    async fn sync(&self, who: &Person, list: &[(&str, i64, Vec<Value>)]) {
        self.net.transactions(list);
        self.w.ts.advance(HOUR);
        let r = self.w.ts.post(&format!("{P}/simplefin/sync"), b(who), &json!({})).await;
        assert_eq!(r.json["queued"], true, "{}", r.json);
        self.w.ts.run_jobs().await;
        assert_eq!(self.w.ts.get(&format!("{P}/simplefin"), b(who)).await.json["last_result"], "ok");
    }
    async fn list(&self, cred: Cred<'_>, q: &str) -> Vec<Value> {
        let r = self.w.ts.get(&format!("{P}/transactions{q}"), cred).await;
        assert_eq!(r.code(), 200, "{q}: {}", r.json);
        r.json["transactions"].as_array().unwrap().clone()
    }
    /// One transaction by a word of its description.
    async fn find(&self, what: &str) -> Value {
        let l = self.list(b(&self.w.owner), "?limit=500").await;
        l.iter().find(|t| t["description"].as_str().unwrap().contains(what)).unwrap_or_else(|| panic!("no {what} in {l:?}")).clone()
    }
    async fn sort(&self, cred: Cred<'_>, items: &[(&Value, Value)]) -> Value {
        let items: Vec<Value> = items.iter().map(|(t, c)| json!({"id": t["id"], "category": c})).collect();
        let r = self.w.ts.post(&format!("{P}/transactions/categorize"), cred, &json!({"items": items})).await;
        assert_eq!(r.code(), 200, "{}", r.json);
        r.json
    }
    async fn rule(&self, cred: Cred<'_>, merchant: &str, category: &str) -> Resp {
        self.w.ts.post(&format!("{P}/transaction-rules"), cred, &json!({"merchant": merchant, "category": category})).await
    }
    fn agent(&self, who: &Person) -> String {
        self.w.ts.mint(who, "mcp", &["read", "draft"], &["*"], &["private", "household"]).1
    }
}

fn got(t: &Value) -> (&str, &str) {
    (t["category"].as_str().unwrap_or(""), t["source"].as_str().unwrap_or(""))
}

#[tokio::test(flavor = "multi_thread")]
async fn TestInvTransactionsSavedOnce() {
    let x = X::new();
    let o = &x.w.owner;
    let card = x.account(o, "credit-accounts", "visa", json!({"account_type": "CREDIT_CARD"})).await;
    let now = x.ago(0);
    // Taken now: the clock moves on below, past midnight when this runs late in the day.
    let yesterday = x.date(1);
    x.net.transactions(&[
        ("visa", now, vec![x.t("a", 3, "-10", "SQ *CORNER MARKET 12"), x.t("a2", 3, "-10", "SQ *CORNER MARKET 12"), json!({"id": "p", "pending": true, "posted": 0, "transacted_at": x.ago(1), "amount": "-20.00", "description": "NOODLE HOUSE"}), json!({"id": "drop", "posted": 0, "amount": "-1", "description": "HOLD"}), json!({"id": "zero", "posted": now, "amount": "0", "description": "x"}), json!({"posted": now, "amount": "4"})]),
        ("unlinked", now, vec![x.t("u", 1, "-99", "SECRETSHOP")]),
    ]);
    x.connect(o).await;
    // Asked for the most one request can hold, and for nothing about it in any other way.
    let asked = |n: usize| x.net.0.lock().unwrap().asked.iter().filter(|a| a.1.starts_with(FEED)).nth(n).unwrap().1.clone();
    let start = |n: usize| asked(n).split("start-date=").nth(1).unwrap().parse::<i64>().unwrap();
    assert!(asked(0).contains("version=2&pending=1&start-date="));
    assert_eq!((x.ago(0) - start(0) + DAY) / DAY, 89);
    let l = x.list(b(o), "").await;
    assert_eq!(l.len(), 4, "[F18] {l:?}");
    assert_eq!(x.w.ts.count("SELECT count(*) FROM bank_transactions WHERE description LIKE '%SECRET%'"), 0, "[F18] an account nobody linked was kept");
    let market = x.find("CORNER").await;
    assert_eq!((&market["account_id"], &market["account_name"], &market["amount"], &market["merchant"], &market["date"]), (&json!(card), &json!("visa"), &json!("-10.00"), &json!("corner market"), &json!(x.date(3))));
    let noodles = x.find("NOODLE").await;
    assert_eq!((&noodles["pending"], &noodles["date"]), (&json!(true), &json!(x.date(1))));
    x.sort(b(o), &[(&noodles, json!("DINING"))]).await;

    // Posted under a new id with the tip, it is the same purchase; what never posted is gone.
    let again = vec![x.t("a", 3, "-10", "SQ *CORNER MARKET 12"), x.t("a2", 3, "-10", "SQ *CORNER MARKET 12"), x.t("p-posted", 0, "-24.5", "NOODLE HOUSE 88")];
    for _ in 0..2 {
        x.sync(o, &[("visa", now, again.clone())]).await;
        let after = x.find("NOODLE").await;
        assert_eq!((&after["id"], &after["amount"], &after["pending"], got(&after)), (&noodles["id"], &json!("-24.50"), &json!(false), ("DINING", "person")), "[F18]");
        assert_eq!(x.list(b(o), "").await.len(), 3);
    }
    // Later fetches start ten days before the day the bank had reached, not the day it was asked.
    assert_eq!(start(1), now - 10 * DAY);
    x.w.ts.advance(5 * DAY as u64);
    // The bank gave everything new ids: nothing doubles.
    x.sync(o, &[("visa", now, again.iter().map(|t| { let mut t = t.clone(); t["id"] = json!(format!("new-{}", t["id"].as_str().unwrap())); t }).collect())]).await;
    assert_eq!(start(3), now - 10 * DAY);
    assert_eq!(x.list(b(o), "").await.len(), 3, "[F18]");
    // An answer without this account, or without transactions, takes nothing away.
    x.net.balances(&[("visa", "5", None, now)]);
    x.w.ts.advance(HOUR);
    x.w.ts.post(&format!("{P}/simplefin/sync"), b(o), &json!({})).await;
    x.w.ts.run_jobs().await;
    assert_eq!(x.list(b(o), "").await.len(), 3);

    // Paging sees each once, and filters agree with the whole.
    let mut seen = vec![];
    let mut q = "?limit=1".to_string();
    loop {
        let r = x.w.ts.get(&format!("{P}/transactions{q}"), b(o)).await.json;
        assert_eq!(r["count"], 3);
        seen.extend(r["transactions"].as_array().unwrap().iter().map(id));
        let Some(c) = r["next_cursor"].as_str() else { break };
        q = format!("?limit=1&cursor={c}");
    }
    assert_eq!(seen, x.list(b(o), "").await.iter().map(id).collect::<Vec<_>>());
    for (q, n) in [("category=NONE", 2), ("category=DINING", 1), ("source=person", 1), ("q=noodle", 1), ("merchant=corner%20market", 2), (&format!("account_id={card}"), 3), (&format!("to={yesterday}"), 2), ("owner=me", 3), (&format!("owner={}", x.w.member.id), 0)] {
        assert_eq!(x.list(b(o), &format!("?{q}")).await.len(), n, "{q}");
    }
    for q in ["limit=0", "from=x", "cursor=!", "owner=x"] {
        assert_eq!(x.w.ts.get(&format!("{P}/transactions?{q}"), b(o)).await.code(), 400, "{q}");
    }
    // Deleted, its transactions leave with it; gone for good, so are the rows.
    let u = url("home", "credit_account", &card);
    x.w.ts.delete(&u, b(o)).await;
    assert_eq!(x.list(b(o), "").await.len(), 0);
    x.w.ts.post(&format!("{u}/restore"), b(o), &json!({})).await;
    assert_eq!(x.list(b(o), "").await.len(), 3);
    x.w.ts.delete(&format!("{u}?hard=true"), b(o)).await;
    assert_eq!(x.w.ts.count("SELECT (SELECT count(*) FROM bank_transactions) + (SELECT count(*) FROM transaction_accounts)"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_server_can_tell_by_itself() {
    let x = X::new();
    let o = &x.w.owner;
    let ts = &x.w.ts;
    x.account(o, "bank-accounts", "chk", json!({"account_type": "CHECKING"})).await;
    x.account(o, "bank-accounts", "sav", json!({"account_type": "SAVINGS"})).await;
    x.account(o, "bank-accounts", "ira", json!({"account_type": "RETIREMENT"})).await;
    x.account(o, "credit-accounts", "visa", json!({"account_type": "CREDIT_CARD"})).await;
    x.account(o, "credit-accounts", "house", json!({"account_type": "MORTGAGE"})).await;
    let set = id(&ts.create(b(o), "home", "paycheck-settings", json!({"name": "Job", "hourly_rate": "40"})).await);
    ts.create(b(o), "home", "paychecks", json!({"paycheck_settings_id": set, "pay_date": x.date(5), "gross_pay": "3000", "net_pay": "2100.10",
        "deposits": [{"id": "r", "accountName": "River", "goesTo": "BITCOIN", "amount": 500}, {"id": "c", "accountName": "Checking", "goesTo": "CHECKING", "amount": 1600.10}]})).await;
    let power = ts.create(b(o), "home", "bills", json!({"name": "Electric", "biller_name": "Duke Energy", "amount": "120", "subcategory": "ELECTRIC", "due_day": 1})).await;
    ts.create(b(o), "home", "bill-payments", json!({"bill_id": id(&power), "paid_date": x.date(6), "amount": "118.20"})).await;
    let n = x.ago(0);
    x.net.transactions(&[
        ("chk", n, vec![
            x.t("1", 4, "-250", "ONLINE TRANSFER TO SAVINGS"),
            x.t("2", 3, "-300", "VISA EPAY"),
            x.t("3", 5, "2100.10", "ACME CORP 8821"),
            x.t("4", 4, "-118.20", "DUKE-ENERGY WEB"),
            x.t("5", 2, "-900", "HOMELENDER MORTGAGE PAYMENT"),
            x.t("6", 2, "-42", "HARDWARE STORE"),
            x.t("7", 9, "15", "INTEREST PAID"),
            // The part of a split paycheck that this account gets.
            x.t("14", 5, "1600.10", "WIDGETCO 4410"),
        ]),
        ("sav", n, vec![x.t("8", 4, "250", "DEPOSIT")]),
        ("ira", n, vec![x.t("9", 4, "31", "DIVIDEND")]),
        ("visa", n, vec![x.t("10", 2, "300", "PAYMENT THANK YOU"), x.t("11", 2, "42", "HARDWARE STORE REFUND"), x.t("12", 1, "77", "AUTOPAY RECEIVED")]),
        ("house", n, vec![x.t("13", 2, "900", "PAYMENT RECEIVED")]),
    ]);
    x.connect(o).await;
    for (what, want) in [
        ("ONLINE TRANSFER", "TRANSFER"), ("VISA EPAY", "TRANSFER"), ("ACME", "INCOME"), ("WIDGETCO", "INCOME"), ("DUKE", "UTILITIES"), ("INTEREST", "INCOME"), ("DEPOSIT", "TRANSFER"), ("DIVIDEND", "TRANSFER"),
        ("THANK YOU", "TRANSFER"), ("AUTOPAY", "TRANSFER"), ("PAYMENT RECEIVED", "TRANSFER"),
        // A loan payment is a bill, not a transfer; and equal amounts alone prove nothing.
        ("HOMELENDER", ""), ("STORE REFUND", ""),
    ] {
        let t = x.find(what).await;
        assert_eq!(got(&t), (want, if want.is_empty() { "" } else { "match" }), "{what}");
    }
    let duke = x.find("DUKE").await;
    assert_eq!(duke["bill_id"], power["id"], "a payment already recorded is tied to its money");
    // The payment removed, it is a plain purchase again.
    let pay = duke["payment_id"].as_str().unwrap();
    ts.delete(&url("home", "bill_payment", pay), b(o)).await;
    let s = ts.get(&format!("{P}/spending?months=2"), b(o)).await.json;
    assert_eq!(s["months"].as_array().unwrap().iter().map(|m| fiatlife::rules::money(m["categories"]["UTILITIES"].as_str().unwrap_or("0")).unwrap()).sum::<i128>(), 11_820_000_000);
    let any = x.find("HOMELENDER").await;
    x.sort(b(o), &[(&any, json!("HOME"))]).await;
    assert_eq!((got(&x.find("DUKE").await), &x.find("DUKE").await["bill_id"]), (("", ""), &Value::Null));
}

#[tokio::test(flavor = "multi_thread")]
async fn TestInvAgentSortsOnlyWhatNobodyChose() {
    let x = X::new();
    let (o, ts) = (&x.w.owner, &x.w.ts);
    x.account(o, "credit-accounts", "visa", json!({"account_type": "CREDIT_CARD"})).await;
    let n = x.ago(0);
    x.net.transactions(&[("visa", n, vec![x.t("1", 1, "-5", "MORNING COFFEE 11"), x.t("2", 1, "-6", "MORNING COFFEE 12"), x.t("3", 2, "-60", "CORNER MARKET"), x.t("4", 2, "-70", "BOOKSHOP"), x.t("5", 2, "-80", "ONLINE BAZAAR")])]);
    x.connect(o).await;
    let tok = x.agent(o);
    let bot = Cred::Bearer(&tok);
    x.sort(b(o), &[(&x.find("BOOKSHOP").await, json!("ENTERTAINMENT"))]).await;
    assert_eq!(x.rule(b(o), "corner market", "GROCERIES").await.code(), 201);
    let (c1, c2, market, book, bazaar) = (x.find("COFFEE 11").await, x.find("COFFEE 12").await, x.find("CORNER").await, x.find("BOOKSHOP").await, x.find("BAZAAR").await);

    // Through the agent's own tools: it sees what is left, and what it may not change is named.
    let (err, text) = mcp(ts, &tok, "list_transactions", json!({"household": "home", "category": "NONE"})).await;
    assert!(!err && text.contains("BAZAAR") && !text.contains("BOOKSHOP") && !text.contains("CORNER"), "{text}");
    let none = homebrew_server::util::new_id();
    let items = json!([{"id": c1["id"], "category": "DINING"}, {"id": c2["id"], "category": "DINING"}, {"id": market["id"], "category": "SHOPPING"}, {"id": book["id"], "category": "SHOPPING"}, {"id": none, "category": "MISC"}]);
    let (err, text) = mcp(ts, &tok, "categorize_transactions", json!({"household": "home", "items": items})).await;
    assert!(!err, "{text}");
    for w in ["\"changed\":2", "a rule covers it", "a person chose it", "not found"] {
        assert!(text.replace(": ", ":").contains(w), "[F18] {w}: {text}");
    }
    let c = x.find("COFFEE 11").await;
    assert_eq!((got(&c), c["set_by"].as_str().unwrap().starts_with("agent:")), (("DINING", "agent"), true));
    assert_eq!((got(&x.find("CORNER").await), got(&x.find("BOOKSHOP").await)), (("GROCERIES", "rule"), ("ENTERTAINMENT", "person")), "[F18]");
    // A sync leaves it all as it was.
    x.sync(o, &[("visa", n, vec![])]).await;
    assert_eq!(got(&x.find("COFFEE 11").await), ("DINING", "agent"));

    // The person corrects one; the agent can't take it back, or clear it. Then undoes the rest.
    x.sort(b(o), &[(&c2, json!("SHOPPING"))]).await;
    assert_eq!(x.sort(bot, &[(&c2, json!("DINING")), (&c2, Value::Null), (&bazaar, Value::Null)]).await["changed"], 0, "[F18]");
    x.sort(bot, &[(&bazaar, json!("SHOPPING"))]).await;
    let l = ts.get(&format!("{P}/transactions/batches"), b(o)).await.json["batches"].clone();
    assert_eq!((l.as_array().unwrap().len(), &l[0]["count"]), (2, &json!(1)), "an hour apart, two runs: {l}");
    for (who, code) in [(bot, 403), (b(&x.w.member), 404), (b(o), 200), (b(o), 404)] {
        assert_eq!(ts.post(&format!("{P}/transactions/batches/{}/undo", l[1]["id"].as_str().unwrap()), who, &json!({})).await.code(), code, "[F18]");
    }
    assert_eq!((got(&x.find("COFFEE 11").await), got(&x.find("COFFEE 12").await), got(&x.find("BAZAAR").await)), (("", ""), ("SHOPPING", "person"), ("SHOPPING", "agent")));

    // Its rules are its own to keep; a person's are not.
    let r = x.rule(bot, "Morning  Coffee", "DINING").await;
    assert_eq!((r.code(), &r.json["merchant"], &r.json["count"]), (201, &json!("morning coffee"), &json!(1)), "{}", r.json);
    assert_eq!(x.rule(bot, "corner market", "MISC").await.code(), 403, "[F18]");
    let rules = ts.get(&format!("{P}/transaction-rules"), bot).await.json["rules"].clone();
    let rid = |m: &str| rules.as_array().unwrap().iter().find(|r| r["merchant"] == m).unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(ts.delete(&format!("{P}/transaction-rules/{}", rid("corner market")), bot).await.code(), 403, "[F18]");
    assert_eq!(ts.delete(&format!("{P}/transaction-rules/{}", rid("morning coffee")), bot).await.code(), 204);
    assert_eq!(got(&x.find("COFFEE 11").await), ("", ""));
    // Nothing else a key with these scopes can reach writes.
    for (p, body) in [(format!("transactions/{}/split", id(&c1)), json!({"splits": []})), (format!("transactions/{}/bill", id(&c1)), json!({"bill_id": null})), (format!("transactions/{}/price", id(&c1)), json!({"update": false}))] {
        assert_eq!(ts.post(&format!("{P}/{p}"), bot, &body).await.code(), 403, "[F18]");
    }
    let reader = ts.mint(o, "mcp", &["read"], &["*"], &["private", "household"]).1;
    assert_eq!(ts.post(&format!("{P}/transactions/categorize"), Cred::Bearer(&reader), &json!({"items": [{"id": c1["id"], "category": "MISC"}]})).await.code(), 403);
}

#[tokio::test(flavor = "multi_thread")]
async fn TestInvTransactionsFollowTheirAccount() {
    let x = X::new();
    let (o, m, ts) = (&x.w.owner, &x.w.member, &x.w.ts);
    x.account(o, "credit-accounts", "visa", json!({"account_type": "CREDIT_CARD"})).await;
    let secret = x.account(o, "bank-accounts", "hid", json!({"visibility": "private"})).await;
    let n = x.ago(0);
    x.net.transactions(&[("visa", n, vec![x.t("1", 1, "-5", "MORNING COFFEE")]), ("hid", n, vec![x.t("2", 1, "-7731", "ZZSECRET SHOP"), x.t("3", 1, "-8", "MORNING COFFEE HID")])]);
    x.connect(o).await;
    let hidden = x.find("ZZSECRET").await;
    x.rule(b(o), "zzsecret", "SHOPPING").await;
    let views = |cred| async move {
        let mut out = String::new();
        for p in ["transactions", "transactions?q=zzsecret", "transactions?category=SHOPPING", "transactions/batches", "transaction-rules", "spending"] {
            out += &ts.get(&format!("{P}/{p}"), cred).await.json.to_string();
        }
        out
    };
    let narrow = ts.mint(o, "mcp", &["read", "draft"], &["*"], &["household"]).1;
    for (who, cred) in [("member", b(m)), ("narrow key", Cred::Bearer(&narrow))] {
        let v = views(cred).await.to_lowercase();
        assert!(!v.contains("zzsecret") && !v.contains("7731") && !v.contains(&secret) && v.contains("coffee"), "[F18][B2] {who}: {v}");
    }
    assert!(views(b(o)).await.contains("7731"), "[B19]");
    // Hidden reads as missing, to change as to see.
    for (path, body) in [("split", json!({"splits": []})), ("bill", json!({"bill_id": null})), ("price", json!({"update": false}))] {
        let missing = homebrew_server::util::new_id();
        let (a, z) = (ts.post(&format!("{P}/transactions/{}/{path}", id(&hidden)), b(m), &body).await, ts.post(&format!("{P}/transactions/{missing}/{path}"), b(m), &body).await);
        assert_eq!((a.code(), a.body), (404, z.body), "[B1] {path}");
    }
    assert_eq!(x.sort(b(m), &[(&hidden, json!("MISC"))]).await["skipped"][0]["reason"], "not found");
    let bot = x.agent(o);
    x.sort(Cred::Bearer(&bot), &[(&x.find("COFFEE HID").await, json!("MISC"))]).await;
    let run = id(&ts.get(&format!("{P}/transactions/batches"), b(o)).await.json["batches"][0]);
    let rule = id(&ts.get(&format!("{P}/transaction-rules"), b(o)).await.json["rules"][0]);
    let missing = homebrew_server::util::new_id();
    for i in [&run, &missing] {
        let r = ts.post(&format!("{P}/transactions/batches/{i}/undo"), b(m), &json!({})).await;
        assert_eq!((r.code(), &r.json["error"]), (404, &json!("not found")), "[B1]");
    }
    for i in [&rule, &missing] {
        for who in [b(m), Cred::Bearer(&narrow)] {
            let r = ts.delete(&format!("{P}/transaction-rules/{i}"), who).await;
            assert_eq!((r.code(), &r.json["error"]), (404, &json!("not found")), "[B1]");
        }
    }
    assert_eq!(ts.post(&format!("{P}/transactions/batches/{run}/undo"), b(o), &json!({})).await.json["changed"], 1);
    // A member's rule reaches the shared account, never the private one, and gives way to the owner's.
    x.rule(b(m), "morning coffee", "DINING").await;
    assert_eq!((got(&x.find("COFFEE").await).0, got(&x.find("COFFEE HID").await).0), ("DINING", ""), "[F18]");
    x.rule(b(o), "morning", "GROCERIES").await;
    assert_eq!((got(&x.find("COFFEE").await).0, got(&x.find("COFFEE HID").await).0), ("GROCERIES", "GROCERIES"));
    // A reader looks only; a stranger finds nothing.
    let items = json!({"items": [{"id": x.find("COFFEE").await["id"], "category": "MISC"}]});
    assert_eq!(ts.post(&format!("{P}/transactions/categorize"), b(&x.w.reader), &items).await.code(), 403);
    assert_eq!(x.rule(b(&x.w.reader), "a shop", "MISC").await.code(), 403);
    for p in ["transactions", "transaction-rules", "spending"] {
        assert_eq!(ts.get(&format!("{P}/{p}"), b(&x.w.stranger)).await.code(), 404);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn spending_splits_and_bills() {
    let x = X::new();
    let (o, ts) = (&x.w.owner, &x.w.ts);
    x.account(o, "bank-accounts", "chk", json!({"account_type": "CHECKING"})).await;
    let today = ts.state.today();
    let due: i64 = today[8..].parse().unwrap();
    let bill = ts.create(b(o), "home", "bills", json!({"name": "Car insurance", "biller_name": "Granite Mutual", "amount": "142", "subcategory": "CAR_INSURANCE", "due_day": due})).await;
    let n = x.ago(0);
    x.net.transactions(&[("chk", n, vec![x.t("1", 0, "-100", "BIG BOX"), x.t("2", 0, "20", "RETURN AT BIG B"), x.t("3", 0, "-142", "GRANITE MUTUAL INS"), x.t("4", 0, "-9", "MYSTERY"), x.t("5", 0, "500", "UNKNOWN DEPOSIT")])]);
    x.connect(o).await;
    let (big, back, car) = (x.find("BIG BOX").await, x.find("RETURN").await, x.find("GRANITE").await);
    let split = |parts: Value| {
        let u = format!("{P}/transactions/{}/split", id(&big));
        async move { ts.post(&u, b(o), &json!({"splits": parts})).await }
    };
    for bad in [json!([{"category": "GROCERIES", "amount": "100"}]), json!([{"category": "GROCERIES", "amount": "60"}, {"category": "MISC", "amount": "30"}]), json!([{"category": "NOPE", "amount": "60"}, {"category": "MISC", "amount": "40"}]), json!([{"category": "MISC", "amount": "-60"}, {"category": "MISC", "amount": "160"}])] {
        assert_eq!(split(bad.clone()).await.code(), 400, "{bad}");
    }
    let r = split(json!([{"category": "GROCERIES", "amount": "60.5"}, {"category": "SHOPPING", "amount": "39.5"}])).await;
    assert_eq!((r.code(), got(&r.json)), (200, ("SPLIT", "person")), "{}", r.json);
    x.sort(b(o), &[(&back, json!("GROCERIES"))]).await;
    assert_eq!(x.list(b(o), "?category=SHOPPING").await.len(), 1, "a part counts as having its category");

    // The bill it looks like is offered, never assumed; saying yes records the payment once.
    assert_eq!((got(&car), &car["suggested_bill"]["id"]), (("", ""), &bill["id"]));
    let to_bill = format!("{P}/transactions/{}/bill", id(&car));
    for _ in 0..2 {
        let r = ts.post(&to_bill, b(o), &json!({"bill_id": bill["id"]})).await;
        assert_eq!((r.code(), got(&r.json), &r.json["suggested_bill"]), (200, ("AUTO", "match"), &Value::Null), "{}", r.json);
    }
    let now = ts.get(&url("home", "bill", &id(&bill)), b(o)).await.json;
    assert_eq!((&now["is_paid"], &now["last_paid_date"], ts.count("SELECT count(*) FROM bill_payments")), (&json!(true), &json!(today), 1));
    let s = ts.get(&format!("{P}/spending?months=3"), b(o)).await.json;
    let m = &s["months"][2];
    assert_eq!(s["months"].as_array().unwrap().len(), 3);
    assert_eq!(m["categories"], json!({"AUTO": "142.00", "GROCERIES": "40.50", "NONE": "9.00", "SHOPPING": "39.50"}));
    assert_eq!((&m["spent"], &m["income"], &m["unsorted"]), (&json!("231.00"), &json!("0.00"), &json!(2)));
    // Not a bill after all: no longer tied to it, nor offered again.
    let r = ts.post(&to_bill, b(o), &json!({"bill_id": null})).await;
    assert_eq!((got(&r.json), &r.json["bill_id"], &r.json["suggested_bill"]), (("", ""), &Value::Null, &Value::Null));
    x.sync(o, &[("chk", n, vec![])]).await;
    assert_eq!(x.find("GRANITE").await["bill_id"], Value::Null);
    // Joined again, and money in can't pay a bill.
    assert_eq!(got(&split(json!([])).await.json), ("", ""));
    assert_eq!(ts.post(&format!("{P}/transactions/{}/bill", id(&back)), b(o), &json!({"bill_id": bill["id"]})).await.code(), 400);
    for bad in [json!({}), json!({"items": []}), json!({"items": [{"id": "x"}]}), json!({"items": [{"id": big["id"], "category": "NOPE"}]}), json!({"items": [{"id": big["id"], "category": "PERSONAL_SPENDING:nobody"}]})] {
        assert_eq!(ts.post(&format!("{P}/transactions/categorize"), b(o), &bad).await.code(), 400, "{bad}");
    }
}

impl X {
    async fn pays(&self, t: &Value, bill: Value) -> Value {
        let r = self.w.ts.post(&format!("{P}/transactions/{}/bill", id(t)), b(&self.w.owner), &json!({"bill_id": bill})).await;
        assert_eq!(r.code(), 200, "{}", r.json);
        r.json
    }
    async fn bill(&self, bill: &Value) -> Value {
        self.w.ts.get(&url("home", "bill", &id(bill)), b(&self.w.owner)).await.json
    }
    /// A monthly bill due on the day it was `n` days ago.
    async fn monthly(&self, name: &str, amount: &str, n: i64) -> Value {
        let day: i64 = self.date(n)[8..].parse().unwrap();
        self.w.ts.create(b(&self.w.owner), "home", "bills", json!({"name": name, "amount": amount, "subcategory": "STREAMING", "due_day": day})).await
    }
    fn days(&self, n: u64) {
        self.w.ts.advance(n * DAY as u64);
        // Still signed in, a month on.
        let now = self.w.ts.state.now();
        self.w.ts.sql(|c| c.execute("UPDATE auth_tokens SET expires_utc = '2999-01-01T00:00:00Z', last_used_utc = ?1", [&now]).unwrap());
    }
    fn payments(&self) -> i64 {
        self.w.ts.count("SELECT count(*) FROM bill_payments WHERE deleted_utc IS NULL")
    }
}

/// Days from today to the same day last month, so a charge lands on its due day.
fn month_before(x: &X) -> u64 {
    let today = x.w.ts.state.today();
    let next = fiatlife::rules::add_months(&today, 1).unwrap();
    fiatlife::rules::days_between(&today, &next).unwrap() as u64
}

#[tokio::test(flavor = "multi_thread")]
async fn a_yes_marks_the_next_ones_paid() {
    let x = X::new();
    // Each sync moves the clock an hour on, so start at midnight to stay within a day.
    x.w.ts.advance((DAY - x.w.ts.state.clock.now().unix_timestamp() % DAY) as u64);
    let (o, ts) = (&x.w.owner, &x.w.ts);
    x.account(o, "credit-accounts", "visa", json!({"account_type": "CREDIT_CARD"})).await;
    let bill = x.monthly("Disney+", "13.99", 0).await;
    x.net.transactions(&[("visa", x.ago(0), vec![x.t("1", 0, "-13.99", "DISNEYPLUS 888-905-7888"), x.t("2", 0, "-13.99", "OTHER SHOP")])]);
    x.connect(o).await;
    let t = x.find("DISNEY").await;
    assert_eq!((&t["suggested_bill"]["id"], x.payments()), (&bill["id"], 0), "asked the first time: {t}");
    let t = x.pays(&t, bill["id"].clone()).await;
    assert_eq!((&t["bill_auto"], &t["bill_marks_next"]), (&json!(false), &json!(true)));
    let paid = x.bill(&bill).await;

    // Next month it is charged two days late. It waits while pending, then marks the bill by itself.
    let month = month_before(&x);
    x.days(month + 2);
    let mut late = x.t("3", 0, "-13.99", "DISNEYPLUS 888-905-7888");
    late["pending"] = json!(true);
    x.sync(o, &[("visa", x.ago(0), vec![late])]).await;
    let list = x.list(b(o), "?merchant=disneyplus").await;
    assert_eq!((&list[0]["bill_id"], &list[0]["suggested_bill"]["id"], x.payments()), (&Value::Null, &bill["id"], 1), "{list:?}");
    x.sync(o, &[("visa", x.ago(0), vec![x.t("3", 0, "-14.99", "DISNEYPLUS 888-905-7888")])]).await;
    let t = x.list(b(o), "?merchant=disneyplus").await[0].clone();
    assert_eq!((&t["bill_id"], &t["bill_auto"], &t["old_price"], got(&t)), (&bill["id"], &json!(true), &json!("13.99"), ("SUBSCRIPTION", "match")), "{t}");
    let now = x.bill(&bill).await;
    assert_eq!((&now["last_paid_date"], x.payments()), (&json!(x.date(0)), 2));
    assert!(now["next_due_date"].as_str() > paid["next_due_date"].as_str().filter(|d| *d <= x.date(0).as_str()));
    let by: String = ts.sql(|c| c.query_row("SELECT created_by FROM bill_payments ORDER BY paid_date DESC LIMIT 1", [], |r| r.get(0)).unwrap());
    assert_eq!(by, "job:simplefin_sync", "the record says nobody clicked");

    // The new price, once a person agrees.
    let price = format!("{P}/transactions/{}/price", id(&t));
    assert_eq!(ts.post(&price, b(o), &json!({})).await.code(), 400);
    let r = ts.post(&price, b(o), &json!({"update": true})).await;
    assert_eq!((r.code(), &r.json["old_price"], &x.bill(&bill).await["amount"]), (200, &Value::Null, &json!("14.99")));

    // Undone: the payment goes, the bill is due again, and the next is asked about.
    let t = x.pays(&t, Value::Null).await;
    assert_eq!((&t["bill_id"], &t["suggested_bill"], x.payments()), (&Value::Null, &Value::Null, 1));
    let now = x.bill(&bill).await;
    assert_eq!((&now["is_paid"], &now["next_due_date"]), (&json!(false), &json!(x.date(2))), "{now}");
    x.sync(o, &[("visa", x.ago(0), vec![])]).await;
    assert_eq!(x.payments(), 1, "an undone one isn't marked again");
    x.days(month_before(&x));
    x.sync(o, &[("visa", x.ago(0), vec![x.t("4", 0, "-14.99", "DISNEYPLUS 888-905-7888")])]).await;
    let t = x.list(b(o), "?merchant=disneyplus").await[0].clone();
    assert_eq!((&t["bill_id"], &t["suggested_bill"]["id"], x.payments()), (&Value::Null, &bill["id"], 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_charge_in_doubt_is_asked_about() {
    let x = X::new();
    let (o, ts) = (&x.w.owner, &x.w.ts);
    x.account(o, "credit-accounts", "visa", json!({"account_type": "CREDIT_CARD"})).await;
    let (cloud, music) = (x.monthly("iCloud", "9.99", 0).await, x.monthly("Tunes", "9.99", 0).await);
    let apple = |x: &X, i: &str, amount: &str| x.t(i, 0, amount, "APPLE.COM/BILL");
    x.net.transactions(&[("visa", x.ago(0), vec![apple(&x, "1", "-9.99"), x.t("2", 0, "-9.99", "TUNES")])]);
    x.connect(o).await;
    // Its name says nothing: a person picks the bill.
    let t = x.find("APPLE").await;
    assert_eq!(t["suggested_bill"], Value::Null);
    x.pays(&t, cloud["id"].clone()).await;
    x.pays(&x.find("TUNES").await, music["id"].clone()).await;

    // A much higher price is asked about, not marked.
    x.days(month_before(&x));
    x.sync(o, &[("visa", x.ago(0), vec![apple(&x, "3", "-14.99")])]).await;
    let t = x.find("APPLE").await;
    assert_eq!((&t["suggested_bill"]["id"], &t["suggested_bill"]["amount"], x.payments()), (&cloud["id"], &json!("9.99"), 2), "{t}");
    // A yes teaches the new price only when asked to.
    let t = x.pays(&t, cloud["id"].clone()).await;
    assert_eq!(t["old_price"], "9.99");
    let r = ts.post(&format!("{P}/transactions/{}/price", id(&t)), b(o), &json!({"update": false})).await;
    assert_eq!((&r.json["old_price"], &x.bill(&cloud).await["amount"]), (&Value::Null, &json!("9.99")));

    // Two charges that both fit: which one is the bill's isn't for the server to say.
    x.days(month_before(&x));
    x.sync(o, &[("visa", x.ago(0), vec![apple(&x, "4", "-9.99"), apple(&x, "5", "-10.49")])]).await;
    assert_eq!(x.payments(), 3);
    // One of them settled by a person, the other fits nothing any more.
    let l = x.list(b(o), "?merchant=apple.com%20bill").await;
    let mine = l.iter().find(|t| t["amount"] == "-9.99" && t["bill_id"].is_null()).unwrap();
    x.pays(mine, cloud["id"].clone()).await;
    let l = x.list(b(o), "?merchant=apple.com%20bill").await;
    assert!(l.iter().all(|t| t["suggested_bill"].is_null()), "{l:?}");

    // Two bills one charge could be for: both are named.
    x.pays(&x.list(b(o), "?merchant=apple.com%20bill").await.iter().find(|t| t["amount"] == "-10.49").unwrap().clone(), music["id"].clone()).await;
    let n = x.payments();
    x.days(month_before(&x));
    x.sync(o, &[("visa", x.ago(0), vec![apple(&x, "6", "-9.99")])]).await;
    let t = x.list(b(o), "?merchant=apple.com%20bill").await[0].clone();
    assert_eq!((t["suggested_bill"]["others"].as_array().map(Vec::len), x.payments()), (Some(1), n), "{t}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_payment_recorded_by_hand_stands() {
    let x = X::new();
    let (o, ts) = (&x.w.owner, &x.w.ts);
    x.account(o, "credit-accounts", "visa", json!({"account_type": "CREDIT_CARD"})).await;
    let bill = x.monthly("Netflix", "15.49", 0).await;
    x.net.transactions(&[("visa", x.ago(0), vec![x.t("1", 0, "-15.49", "NETFLIX.COM")])]);
    x.connect(o).await;
    x.pays(&x.find("NETFLIX").await, bill["id"].clone()).await;
    x.days(month_before(&x));
    // Marked by hand first: the charge joins that payment, and saying it isn't leaves it alone.
    ts.create(b(o), "home", "bill-payments", json!({"bill_id": bill["id"], "paid_date": x.date(0), "amount": "15.49"})).await;
    x.sync(o, &[("visa", x.ago(0), vec![x.t("2", 0, "-15.49", "NETFLIX.COM")])]).await;
    let t = x.find("NETFLIX").await;
    assert_eq!((&t["bill_id"], &t["bill_auto"], x.payments()), (&bill["id"], &json!(false), 2));
    x.pays(&t, Value::Null).await;
    assert_eq!(x.payments(), 2);
    // A payment the server made, deleted from the bill's own page, doesn't come back.
    x.days(month_before(&x));
    let t = x.find("NETFLIX").await;
    x.pays(&t, bill["id"].clone()).await;
    x.sync(o, &[("visa", x.ago(0), vec![x.t("3", 0, "-15.49", "NETFLIX.COM")])]).await;
    let t = x.find("NETFLIX").await;
    assert_eq!((&t["bill_auto"], x.payments()), (&json!(true), 3));
    ts.delete(&url("home", "bill_payment", t["payment_id"].as_str().unwrap()), b(o)).await;
    x.sync(o, &[("visa", x.ago(0), vec![])]).await;
    assert_eq!((x.payments(), &x.find("NETFLIX").await["bill_id"]), (2, &Value::Null));
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_private_account_taught_stays_there() {
    let x = X::new();
    let (o, m) = (&x.w.owner, &x.w.member);
    x.account(o, "credit-accounts", "visa", json!({"account_type": "CREDIT_CARD", "visibility": "private"})).await;
    x.account(m, "credit-accounts", "amex", json!({"account_type": "CREDIT_CARD", "visibility": "private"})).await;
    let bill = x.monthly("Films", "15", 0).await;
    x.net.transactions(&[("visa", x.ago(0), vec![x.t("1", 0, "-15", "STREAMCO")]), ("amex", x.ago(0), vec![])]);
    x.connect(o).await;
    x.pays(&x.find("STREAMCO").await, bill["id"].clone()).await;
    x.connect(m).await;
    x.days(month_before(&x));
    x.sync(m, &[("amex", x.ago(0), vec![x.t("2", 0, "-15", "STREAMCO")])]).await;
    let l = x.list(b(m), "").await;
    assert_eq!((l.len(), &l[0]["bill_id"], &l[0]["suggested_bill"]), (1, &Value::Null, &Value::Null), "{l:?}");
}
