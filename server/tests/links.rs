//! [F19] Payments linked to CypherLog: one business and one project each, a person's choice over a
//! rule's, private accounts and private names staying that way, and CypherLog's key reading linked
//! payments and nothing else (SCHEMA §2.19).
#![allow(non_snake_case)]

mod common;
use common::bridge::{token, Bridge};
use common::*;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const P: &str = "/api/v1/households/home";
const DAY: i64 = 86_400;

/// CypherLog, as far as this server knows it: records with an owner and a visibility, and a key for
/// each person. It answers `/link-targets` as the real one does.
#[derive(Default)]
struct Home {
    /// (id, type, name, owner's key, shared)
    records: Vec<(String, &'static str, &'static str, &'static str, bool)>,
    keys: Vec<&'static str>,
    asked: usize,
    down: bool,
}

impl Home {
    fn answer(&self, key: &str, query: &str) -> Option<String> {
        let args: std::collections::HashMap<String, String> = url::form_urlencoded::parse(query.as_bytes()).into_owned().collect();
        self.keys.iter().find(|k| **k == key)?;
        let list: Vec<Value> = self
            .records
            .iter()
            .filter(|r| r.4 || r.3 == key)
            .filter(|r| match args.get("refs") {
                Some(refs) => refs.split(',').any(|x| x == format!("cypherlog:{}:{}", r.1, r.0)),
                None => args["type"] == r.1 && r.2.to_lowercase().contains(&args.get("q").cloned().unwrap_or_default().to_lowercase()),
            })
            .map(|r| json!({"ref": format!("cypherlog:{}:{}", r.1, r.0), "type": r.1, "name": r.2, "detail": null, "visibility": if r.4 { "household" } else { "private" }, "url": format!("https://log.example/asset/{}/{}", r.1, r.0)}))
            .collect();
        Some(json!({"targets": list}).to_string())
    }
}

async fn cypherlog() -> (u16, Arc<Mutex<Home>>) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let h: Arc<Mutex<Home>> = Default::default();
    let h2 = h.clone();
    tokio::spawn(async move {
        while let Ok((mut c, _)) = l.accept().await {
            let mut buf = vec![0u8; 65536];
            let n = c.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = req.split_whitespace().nth(1).unwrap_or("").to_string();
            let key = req.lines().find_map(|l| l.to_lowercase().starts_with("authorization: bearer ").then(|| l[22..].trim().to_string())).unwrap_or_default();
            let (status, body) = {
                let mut h = h2.lock().unwrap();
                h.asked += 1;
                match path.strip_prefix("/api/v1/link-targets?") {
                    _ if h.down => ("500 Oops", "{}".to_string()),
                    Some(q) => h.answer(&key, q).map_or(("401 Unauthorized", "{}".into()), |a| ("200 OK", a)),
                    None => ("403 Forbidden", "{}".into()),
                }
            };
            let _ = c.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
        }
    });
    (port, h)
}

struct X {
    ts: TestServer,
    owner: Person,
    member: Person,
    reader: Person,
    stranger: Person,
    net: Arc<Bridge>,
    log: Arc<Mutex<Home>>,
}

impl X {
    /// Olive and Max share `home`; both gave FiatLife a key for CypherLog. Olive's card is shared,
    /// her checking account is private.
    async fn new() -> X {
        let (port, log) = cypherlog().await;
        let net = Bridge::new();
        net.claims();
        let ts = TestServer::with_config(fiatlife::app_with(net.clone(), Default::default()), |c| {
            c.peers.insert("cypherlog".into(), format!("http://127.0.0.1:{port}"));
            c.outbound_allow = vec!["127.0.0.1".into()];
        });
        let [owner, member, reader, stranger] = ["olive", "max", "rita", "sam"].map(|n| ts.person(n, false));
        let home = ts.household("home", &owner);
        ts.join(&home, &member, "contributor");
        ts.join(&home, &reader, "reader");
        ts.household("away", &stranger);
        log.lock().unwrap().keys = vec!["olives", "maxs", "ritas"];
        let x = X { ts, owner, member, reader, stranger, net, log };
        for (p, k) in [(&x.owner, "olives"), (&x.member, "maxs")] {
            assert_eq!(x.ts.post("/api/v1/me/peer-tokens", b(p), &json!({"app": "cypherlog", "token": k})).await.code(), 201);
        }
        x.account("credit-accounts", "visa", "CREDIT_CARD", "household").await;
        x.account("bank-accounts", "chk", "CHECKING", "private").await;
        x
    }
    async fn account(&self, pl: &str, key: &str, kind: &str, vis: &str) -> String {
        id(&self.ts.create(b(&self.owner), "home", pl, json!({"name": key, "simplefin_account_key": format!("C:{key}"), "visibility": vis, "account_type": kind})).await)
    }
    fn ago(&self, n: i64) -> i64 {
        let now = self.ts.state.clock.now().unix_timestamp();
        now - now % DAY - n * DAY
    }
    fn t(&self, id: &str, days_ago: i64, amount: &str, what: &str) -> Value {
        json!({"id": id, "posted": self.ago(days_ago), "amount": amount, "description": what})
    }
    /// The bank's answer: the first connects, the rest sync an hour later.
    async fn bank(&self, visa: Vec<Value>, chk: Vec<Value>) {
        let n = self.ago(0);
        self.net.transactions(&[("visa", n, visa), ("chk", n, chk)]);
        let had = self.ts.get(&format!("{P}/simplefin"), b(&self.owner)).await.json["connected"] == true;
        if had {
            self.ts.advance(3600);
            self.ts.post(&format!("{P}/simplefin/sync"), b(&self.owner), &json!({})).await;
        } else {
            let r = self.ts.post(&format!("{P}/simplefin/connect"), b(&self.owner), &json!({"setup_token": token("https://bridge.example/claim/abc")})).await;
            assert_eq!(r.code(), 201, "{}", r.json);
        }
        self.ts.run_jobs().await;
    }
    fn record(&self, t: &'static str, name: &'static str, owner: &'static str, shared: bool) -> String {
        let i = homebrew_server::util::new_id();
        self.log.lock().unwrap().records.push((i.clone(), t, name, owner, shared));
        format!("cypherlog:{t}:{i}")
    }
    async fn list(&self, cred: Cred<'_>) -> Vec<Value> {
        let r = self.ts.get(&format!("{P}/transactions?limit=500"), cred).await;
        assert_eq!(r.code(), 200, "{}", r.json);
        r.json["transactions"].as_array().unwrap().clone()
    }
    async fn find(&self, who: &Person, what: &str) -> Value {
        let l = self.list(b(who)).await;
        l.iter().find(|t| t["description"].as_str().unwrap().contains(what)).unwrap_or_else(|| panic!("no {what} in {l:?}")).clone()
    }
    async fn link(&self, who: &Person, t: &Value, role: &str, to: Value) -> Resp {
        self.ts.send("PUT", &format!("{P}/transactions/{}/links/{role}", id(t)), b(who), Some(&json!({"ref": to}))).await
    }
    async fn rule(&self, who: &Person, body: Value) -> Resp {
        self.ts.post(&format!("{P}/link-rules"), b(who), &body).await
    }
    fn key(&self, p: &Person, vis: &[&str]) -> String {
        self.ts.mint(p, "peer_app", &["peer"], &["*"], vis).1
    }
    async fn paid(&self, key: &str, r: &str) -> Value {
        let a = self.ts.get(&format!("/api/v1/linked-payments?ref={r}"), Cred::Bearer(key)).await;
        assert_eq!(a.code(), 200, "{}", a.json);
        a.json
    }
}

/// (name, who chose it) of a transaction's link.
fn got<'v>(t: &'v Value, role: &str) -> (&'v str, &'v str) {
    (t["links"][role]["name"].as_str().unwrap_or(""), t["links"][role]["source"].as_str().unwrap_or(""))
}

const BOTH: &[&str] = &["private", "household"];

#[tokio::test(flavor = "multi_thread")]
async fn a_payment_has_one_business_and_one_project() {
    let x = X::new().await;
    let o = &x.owner;
    let (acme, zed, deck) = (x.record("company", "Acme Plumbing", "olives", true), x.record("company", "Zed Electric", "olives", true), x.record("project", "Deck", "olives", true));
    x.bank(vec![x.t("1", 3, "-120.50", "ACME PLUMB"), x.t("2", 2, "20.25", "ACME PLUMB REFUND"), x.t("3", 1, "-30", "LUMBER YARD")], vec![]).await;
    let t = x.find(o, "ACME PLUMB REFUND").await;
    let pay = x.list(b(o)).await.into_iter().find(|t| t["amount"] == "-120.50").unwrap();
    assert_eq!(pay["links"], json!({}), "nothing linked, nothing asked");
    assert_eq!(x.log.lock().unwrap().asked, 0, "CypherLog is asked only about links there are");

    let r = x.link(o, &pay, "business", json!(acme)).await;
    assert_eq!(r.code(), 200, "{}", r.json);
    assert_eq!(got(&r.json, "business"), ("Acme Plumbing", "person"));
    assert!(r.json["links"]["business"]["url"].as_str().unwrap().starts_with("https://log.example/"));
    x.link(o, &pay, "project", json!(deck)).await;
    x.link(o, &t, "project", json!(deck)).await;
    let lumber = x.find(o, "LUMBER").await;
    x.link(o, &lumber, "project", json!(deck)).await;
    // Another business takes the first one's place.
    assert_eq!(got(&x.link(o, &pay, "business", json!(zed)).await.json, "business"), ("Zed Electric", "person"));
    assert_eq!(x.ts.count("SELECT count(*) FROM transaction_links"), 4);

    let k = x.key(o, BOTH);
    let p = x.paid(&k, &deck).await;
    assert_eq!((&p["total"], &p["count"], &p["first_date"]), (&json!("130.25"), &json!(3), &x.list(b(o)).await.last().unwrap()["date"]), "[F19] a refund comes off: {p}");
    let mut keys: Vec<&str> = p["payments"][0].as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort();
    assert_eq!(keys, ["amount", "date", "id", "payee", "pending", "url"], "[F19] never the account");
    assert_eq!((&p["payments"][0]["payee"], &p["payments"][0]["amount"], &p["payments"][1]["amount"]), (&json!("LUMBER YARD"), &json!("30.00"), &json!("-20.25")), "newest first, as money paid");
    assert!(p["payments"][0]["url"].as_str().unwrap().ends_with(&format!("/app/spending?txn={}", id(&lumber))));
    assert_eq!(x.paid(&k, &acme).await["count"], 0);

    // The address opens that one payment, for whoever can see it.
    let one = |cred, i: String| { let ts = &x.ts; async move { ts.get(&format!("{P}/transactions?id={i}"), cred).await.json["transactions"].as_array().unwrap().iter().map(id).collect::<Vec<_>>() } };
    assert_eq!(one(b(o), id(&lumber)).await, [id(&lumber)]);
    assert_eq!(lumber["account_visibility"], "household");

    // Transfers and income aren't payments; what is left out of the budget still is one.
    let cat = |t: &Value, c: &str| { let (u, v) = (format!("{P}/transactions/categorize"), json!({"items": [{"id": t["id"], "category": c}]})); let ts = &x.ts; async move { ts.post(&u, b(o), &v).await } };
    cat(&lumber, "TRANSFER").await;
    assert_eq!(x.paid(&k, &deck).await["total"], "100.25", "[F19]");
    assert_eq!(x.link(o, &lumber, "business", json!(acme)).await.code(), 400);
    cat(&lumber, "HIDDEN").await;
    assert_eq!(x.paid(&k, &deck).await["total"], "130.25");

    // Taken off again, and what can't be linked at all.
    assert_eq!(x.link(o, &pay, "project", Value::Null).await.json["links"].get("project"), None);
    assert_eq!(x.paid(&k, &deck).await["total"], "9.75");
    let none = format!("cypherlog:company:{}", homebrew_server::util::new_id());
    for (role, to) in [("business", json!(deck)), ("project", json!(acme)), ("business", json!(none)), ("business", json!("nonsense")), ("business", json!("fiatlife:company:x")), ("business", json!(5))] {
        assert_eq!(x.link(o, &pay, role, to.clone()).await.code(), 400, "{role} {to}");
    }
    assert_eq!(x.link(o, &pay, "vehicle", json!(acme)).await.code(), 404);
    assert_eq!(x.link(&x.reader, &pay, "business", json!(acme)).await.code(), 403);
    // Gone for good, a transaction takes its links along.
    let visa = pay["account_id"].as_str().unwrap();
    x.ts.delete(&format!("{}?hard=true", url("home", "credit_account", visa)), b(o)).await;
    assert_eq!(x.ts.count("SELECT count(*) FROM transaction_links"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn TestInvLinkRulesNeverOverrideAPerson() {
    let x = X::new().await;
    let (o, m) = (&x.owner, &x.member);
    let (acme, zed, own) = (x.record("company", "Acme Plumbing", "olives", true), x.record("company", "Zed Electric", "olives", true), x.record("company", "Private Clinic", "olives", false));
    let list = |x: &X| (vec![x.t("1", 5, "-10", "ACME PLUMB"), x.t("2", 4, "-20", "ACME PLUMB"), x.t("3", 3, "-30", "ACME PLUMB"), x.t("4", 3, "40", "ACME PLUMB")], vec![x.t("5", 3, "-50", "ACME PLUMB")]);
    let (visa, chk) = list(&x);
    x.bank(visa.clone(), chk.clone()).await;
    let by = |amount: &'static str| { let x = &x; async move { x.list(b(o)).await.into_iter().find(|t| t["amount"] == amount).unwrap() } };
    x.link(o, &by("-10.00").await, "business", json!(zed)).await;
    x.link(o, &by("-20.00").await, "business", Value::Null).await;

    let r = x.rule(o, json!({"merchant": "Acme Plumb", "ref": acme})).await;
    assert_eq!((r.code(), &r.json["count"], &r.json["name"]), (201, &json!(3), &json!("Acme Plumbing")), "{}", r.json);
    let check = |new: &'static str, want: Vec<(&'static str, &'static str)>| {
        let x = &x;
        async move {
            for (amount, name) in want {
                let l = x.list(b(o)).await;
                let t = l.iter().find(|t| t["amount"] == amount).unwrap();
                assert_eq!(got(t, "business").0, name, "[F19] {new} {amount}");
            }
        }
    };
    // The past too, refunds and the private account included; never what a person set or took off.
    let all = vec![("-10.00", "Zed Electric"), ("-20.00", ""), ("-30.00", "Acme Plumbing"), ("40.00", "Acme Plumbing"), ("-50.00", "Acme Plumbing")];
    check("made", all.clone()).await;
    // New ones as they come in.
    let mut more = visa.clone();
    more.push(x.t("9", 0, "-90", "ACME PLUMB"));
    x.bank(more.clone(), chk.clone()).await;
    let mut now = all.clone();
    now.push(("-90.00", "Acme Plumbing"));
    check("synced", now).await;
    // Taken off one, it stays off after every later pass.
    x.link(o, &by("-30.00").await, "business", Value::Null).await;
    x.bank(more, chk).await;
    check("taken off", vec![("-30.00", ""), ("-90.00", "Acme Plumbing")]).await;
    // A transfer isn't a payment to anyone.
    let t = by("-90.00").await;
    x.ts.post(&format!("{P}/transactions/categorize"), b(o), &json!({"items": [{"id": t["id"], "category": "TRANSFER"}]})).await;
    check("transfer", vec![("-90.00", "")]).await;
    x.ts.post(&format!("{P}/transactions/categorize"), b(o), &json!({"items": [{"id": t["id"], "category": "HOME"}]})).await;
    check("payment again", vec![("-90.00", "Acme Plumbing")]).await;

    // Ticked on a payment a person had chosen for, that one follows the rule again.
    let r = x.rule(o, json!({"merchant": "acme plumb", "ref": acme, "transaction_id": by("-10.00").await["id"]})).await;
    assert_eq!(r.code(), 201);
    assert_eq!(got(&by("-10.00").await, "business"), ("Acme Plumbing", "rule"));
    let rules = x.ts.get(&format!("{P}/link-rules"), b(o)).await.json;
    assert_eq!((rules["rules"].as_array().unwrap().len(), &rules["rules"][0]["name"], &rules["rules"][0]["merchant"]), (1, &json!("Acme Plumbing"), &json!("acme plumb")), "the same merchant again is the same rule");

    // The account owner's rule stands before another member's, which reaches shared accounts only.
    let max = x.record("company", "Max's Pick", "maxs", true);
    assert_eq!(x.rule(m, json!({"merchant": "acme", "ref": max})).await.code(), 201);
    check("two rules", vec![("-90.00", "Acme Plumbing")]).await;
    assert_eq!(x.ts.get(&format!("{P}/link-rules"), b(m)).await.json["rules"].as_array().unwrap().len(), 1, "only their own");
    let rule = id(&rules["rules"][0]);
    assert_eq!(x.ts.delete(&format!("{P}/link-rules/{rule}"), b(m)).await.code(), 404, "[B1]");
    assert_eq!(x.ts.delete(&format!("{P}/link-rules/{rule}"), b(o)).await.code(), 204);
    check("removed", vec![("-90.00", "Max's Pick"), ("-50.00", ""), ("-30.00", "")]).await;

    // A private business follows its rule to private accounts, not to shared ones.
    assert_eq!(x.rule(o, json!({"merchant": "acme plumb", "ref": own})).await.code(), 201);
    check("private business", vec![("-50.00", "Private Clinic"), ("-90.00", "Max's Pick")]).await;
    for bad in [json!({"merchant": "a", "ref": acme}), json!({"merchant": "acme", "ref": "x"}), json!({"merchant": "acme"}), json!({"merchant": "acme", "ref": format!("cypherlog:project:{}", homebrew_server::util::new_id())})] {
        assert_eq!(x.rule(o, bad.clone()).await.code(), 400, "{bad}");
    }
    assert_eq!(x.rule(&x.reader, json!({"merchant": "acme", "ref": acme})).await.code(), 403);
}

#[tokio::test(flavor = "multi_thread")]
async fn TestInvLinkedPaymentsHidePrivateAccounts() {
    let x = X::new().await;
    let (o, m) = (&x.owner, &x.member);
    let deck = x.record("project", "Deck", "olives", true);
    let gift = x.record("project", "ZZ Surprise", "olives", false);
    x.bank(vec![x.t("1", 3, "-100", "LUMBER")], vec![x.t("2", 9, "-7731", "ZZSECRET SHOP")]).await;
    let (shared, private) = (x.find(o, "LUMBER").await, x.find(o, "ZZSECRET").await);
    x.link(o, &shared, "project", json!(deck)).await;
    x.link(o, &private, "project", json!(deck)).await;
    assert_eq!(private["account_visibility"], "private");
    let r = x.ts.get(&format!("{P}/transactions?id={}", id(&private)), b(m)).await.json;
    assert_eq!((&r["count"], &r["transactions"]), (&json!(0), &json!([])), "[F19] by its address either");
    let (hers, his) = (x.key(o, BOTH), x.key(m, BOTH));
    let (a, z) = (x.paid(&hers, &deck).await, x.paid(&his, &deck).await);
    assert_eq!((&a["total"], &a["count"]), (&json!("7831.00"), &json!(2)));
    // [F19] Not in the list, the total or the count; and the date records begin is his own too.
    assert_eq!((&z["total"], &z["count"], &z["first_date"]), (&json!("100.00"), &json!(1), &shared["date"]), "[F19][B2] {z}");
    assert!(!z.to_string().to_lowercase().contains("zzsecret") && !z.to_string().contains(&id(&private)));
    // A key kept from private records shows its own person no more than that.
    assert_eq!(x.paid(&x.key(o, &["household"]), &deck).await, z, "[F19]");

    // [F19] A shared payment can't carry a private name.
    assert_eq!(x.link(o, &shared, "project", json!(gift)).await.code(), 400, "[F19]");
    assert_eq!(x.link(o, &private, "project", json!(gift)).await.code(), 200);
    // Its account shared later, the link shows to nobody else.
    let acc = url("home", "bank_account", private["account_id"].as_str().unwrap());
    let v = x.ts.get(&acc, b(o)).await.json["version"].clone();
    assert_eq!(x.ts.send("PATCH", &acc, b(o), Some(&json!({"visibility": "household", "expected_version": v}))).await.code(), 200);
    let seen = x.find(m, "ZZSECRET").await;
    assert_eq!(seen["links"], json!({}), "[F19] {seen}");
    assert_eq!(got(&x.find(o, "ZZSECRET").await, "project").0, "ZZ Surprise");
    // A name made private in CypherLog later goes the same way.
    x.log.lock().unwrap().records.iter_mut().for_each(|r| r.4 = false);
    assert_eq!((x.find(m, "LUMBER").await["links"].clone(), got(&x.find(o, "LUMBER").await, "project").0.to_string()), (json!({}), "Deck".into()), "[F19]");

    // Someone else's private payment can't be linked, and reads as missing.
    x.ts.send("PATCH", &acc, b(o), Some(&json!({"visibility": "private", "expected_version": x.ts.get(&acc, b(o)).await.json["version"]}))).await;
    let missing = json!({"id": homebrew_server::util::new_id()});
    let (h, n) = (x.link(m, &private, "project", json!(deck)).await, x.link(m, &missing, "project", json!(deck)).await);
    assert_eq!((h.code(), h.body), (404, n.body), "[B1]");
}

#[tokio::test(flavor = "multi_thread")]
async fn TestInvCypherLogKeyReadsLinkedPaymentsOnly() {
    let x = X::new().await;
    let o = &x.owner;
    let deck = x.record("project", "Deck", "olives", true);
    x.bank(vec![x.t("1", 3, "-100", "LUMBER")], vec![]).await;
    x.link(o, &x.find(o, "LUMBER").await, "project", json!(deck)).await;
    let k = x.key(o, BOTH);
    let mut refused = 0;
    for e in &x.ts.routes {
        if matches!(e.access, homebrew_server::routes::Access::Public | homebrew_server::routes::Access::PublicCookieWrite) || e.path == "/api/v1/linked-payments" {
            continue;
        }
        let p = homebrew_server::testkit::fill(&e.path, &[("slug", "home")]);
        let body = (!matches!(e.method.as_str(), "GET" | "DELETE")).then(|| json!({}));
        let c = x.ts.send(e.method.as_str(), &p, Cred::Bearer(&k), body.as_ref()).await.code();
        assert!(c == 401 || c == 403, "[F19] CypherLog's key reached {} {p}: {c}", e.method);
        refused += 1;
    }
    assert!(refused > 150, "[B19] {refused}");
    // Nobody else reads that route, and it answers about CypherLog's businesses and projects alone.
    let agent = x.ts.mint(o, "mcp", &["read", "draft"], &["*"], BOTH).1;
    for c in [b(o), Cred::Bearer(&agent)] {
        assert_eq!(x.ts.get(&format!("/api/v1/linked-payments?ref={deck}"), c).await.code(), 403);
    }
    for r in ["", "nonsense", "cypherlog:pet:x", "fiatlife:bill:x"] {
        assert_eq!(x.ts.get(&format!("/api/v1/linked-payments?ref={r}"), Cred::Bearer(&k)).await.code(), 400, "{r}");
    }
    assert_eq!(x.paid(&x.key(&x.stranger, BOTH), &deck).await["count"], 0, "[F19] another household's key");
    // Agents aren't told of links at all.
    let l = x.list(Cred::Bearer(&agent)).await;
    assert!(l.len() == 1 && l[0].get("links").is_none(), "[F19] {l:?}");
    // The key removed, that ends at once.
    let mine = x.ts.get("/api/v1/auth/tokens", b(o)).await.json["tokens"].as_array().unwrap().iter().find(|t| t["kind"] == "peer_app").unwrap()["id"].as_str().unwrap().to_string();
    x.ts.delete(&format!("/api/v1/auth/tokens/{mine}"), b(o)).await;
    assert_eq!(x.ts.get(&format!("/api/v1/linked-payments?ref={deck}"), Cred::Bearer(&k)).await.code(), 401, "[F19]");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_cypherlog_everything_else_works() {
    let x = X::new().await;
    let (o, m) = (&x.owner, &x.member);
    let acme = x.record("company", "Acme Plumbing", "olives", true);
    x.bank(vec![x.t("1", 3, "-100", "ACME")], vec![]).await;
    let find = |u: &str| format!("/api/v1/linked-targets?type=company{u}");
    let r = x.ts.get(&find("&q=acme"), b(o)).await.json;
    assert_eq!((&r["status"], &r["targets"][0]["ref"], &r["targets"][0]["visibility"]), (&json!("ok"), &json!(acme), &json!("household")), "{r}");
    assert_eq!(x.ts.get(&find("&q=zz"), b(o)).await.json["targets"], json!([]));
    assert_eq!(x.ts.get("/api/v1/linked-targets?type=pet", b(o)).await.code(), 400);
    assert_eq!(x.ts.get(&find(""), b(&x.reader)).await.json, json!({"status": "not_connected", "targets": []}));
    let t = x.find(o, "ACME").await;
    x.link(o, &t, "business", json!(acme)).await;

    // Stopped: the list still comes. Who set the link is told there is one, so they can take it off.
    x.log.lock().unwrap().down = true;
    let l = &x.find(o, "ACME").await["links"]["business"];
    assert_eq!((&l["ref"], &l["name"]), (&json!(acme), &Value::Null), "{l}");
    assert_eq!(x.find(m, "ACME").await["links"], json!({}));
    assert_eq!(x.ts.get(&find(""), b(o)).await.json["status"], "unavailable");
    let r = x.link(o, &t, "business", json!(acme)).await;
    assert_eq!((r.code(), &r.json["error"]), (409, &json!("conflict")), "nothing new is linked unseen");
    assert_eq!(x.link(o, &t, "business", Value::Null).await.code(), 200, "taking one off needs nobody");
    assert_eq!(x.paid(&x.key(o, BOTH), &acme).await["count"], 0);
    // Disconnected.
    x.log.lock().unwrap().down = false;
    x.link(o, &t, "business", json!(acme)).await;
    let key = id(&x.ts.get("/api/v1/me/peer-tokens", b(o)).await.json["peer_tokens"][0]);
    x.ts.delete(&format!("/api/v1/me/peer-tokens/{key}"), b(o)).await;
    assert_eq!(x.find(o, "ACME").await["links"]["business"]["name"], Value::Null);
    assert_eq!(got(&x.find(m, "ACME").await, "business").0, "Acme Plumbing", "someone else's key still reads a shared name");
}
