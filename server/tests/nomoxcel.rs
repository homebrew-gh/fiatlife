//! [F20] A bitcoin wallet linked to a NoMoXcel wallet: its sats come from there and only from there,
//! the last figure stays when NoMoXcel is away, and a shared wallet shows shared coins only (SCHEMA §2.20).

mod common;
use common::*;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const P: &str = "/api/v1/households/home";
const COLD: &str = "00000000-0000-4000-8000-000000000001";
const IRA: &str = "00000000-0000-4000-8000-000000000002";

struct Wallet {
    id: &'static str,
    name: &'static str,
    shared: bool,
    held: u64,
    shared_sats: u64,
}

/// NoMoXcel, as far as this server knows it: `/wallet-totals` for the keys it accepts.
#[derive(Default)]
struct Coins {
    wallets: Vec<Wallet>,
    keys: Vec<&'static str>,
    down: bool,
}

async fn nomoxcel() -> (u16, Arc<Mutex<Coins>>) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let h: Arc<Mutex<Coins>> = Default::default();
    let h2 = h.clone();
    tokio::spawn(async move {
        while let Ok((mut c, _)) = l.accept().await {
            let mut buf = vec![0u8; 65536];
            let n = c.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = req.split_whitespace().nth(1).unwrap_or("").to_string();
            let key = req.lines().find_map(|l| l.to_lowercase().starts_with("authorization: bearer ").then(|| l[22..].trim().to_string())).unwrap_or_default();
            let (status, body) = {
                let h = h2.lock().unwrap();
                if h.down {
                    ("500 Oops", "{}".to_string())
                } else if !h.keys.contains(&key.as_str()) {
                    ("401 Unauthorized", "{}".into())
                } else if path != "/api/v1/wallet-totals" {
                    ("403 Forbidden", "{}".into())
                } else {
                    // Only the first person's key shows what is private there.
                    let list: Vec<Value> = h.wallets.iter().filter(|w| w.shared || key == "olives").map(|w| json!({"ref": format!("nomoxcel:wallet:{}", w.id), "name": w.name, "visibility": if w.shared { "household" } else { "private" }, "archived": false, "held_sats": if key == "olives" { w.held } else { w.shared_sats }, "shared_sats": w.shared_sats, "url": "https://coins.example/app/home"})).collect();
                    ("200 OK", json!({"wallets": list}).to_string())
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
    coins: Arc<Mutex<Coins>>,
}

impl X {
    async fn new() -> X {
        let (port, coins) = nomoxcel().await;
        *coins.lock().unwrap() = Coins {
            wallets: vec![
                Wallet { id: COLD, name: "Cold", shared: true, held: 5_300_000, shared_sats: 5_000_000 },
                Wallet { id: IRA, name: "IRA", shared: false, held: 900_000, shared_sats: 0 },
            ],
            keys: vec!["olives", "maxs"],
            down: false,
        };
        let ts = TestServer::with_config(quiet(), |c| {
            c.peers.insert("nomoxcel".into(), format!("http://127.0.0.1:{port}"));
            c.outbound_allow = vec!["127.0.0.1".into()];
        });
        let [owner, member] = ["olive", "max"].map(|n| ts.person(n, false));
        let home = ts.household("home", &owner);
        ts.join(&home, &member, "contributor");
        let x = X { ts, owner, member, coins };
        for (p, k) in [(&x.owner, "olives"), (&x.member, "maxs")] {
            assert_eq!(x.ts.post("/api/v1/me/peer-tokens", b(p), &json!({"app": "nomoxcel", "token": k})).await.code(), 201);
        }
        x
    }
    async fn wallet(&self, p: &Person, name: &str, vis: &str, sats: u64) -> String {
        id(&self.ts.create(b(p), "home", "btc-wallets", json!({"name": name, "sats": sats, "visibility": vis})).await)
    }
    async fn link(&self, p: &Person, wallet: &str, to: Option<&str>) -> Resp {
        self.ts.send("PUT", &format!("{P}/btc-wallets/{wallet}/nomoxcel"), b(p), Some(&json!({"ref": to.map(|i| format!("nomoxcel:wallet:{i}"))}))).await
    }
    async fn read(&self, p: &Person, wallet: &str) -> Value {
        self.ts.get(&format!("{P}/btc-wallets/{wallet}"), b(p)).await.json
    }
    async fn edit(&self, wallet: &str, mut m: Value) -> u16 {
        m["expected_version"] = self.read(&self.owner, wallet).await["version"].clone();
        self.ts.patch(&format!("{P}/btc-wallets/{wallet}"), b(&self.owner), &m).await.code()
    }
    /// Some minutes later, when the server has asked again.
    async fn later(&self) {
        self.ts.advance(11 * 60);
        homebrew_server::jobs::scheduler_once(&self.ts.state).await.unwrap();
        self.ts.run_jobs().await;
    }
    async fn net_worth(&self, p: &Person) -> Value {
        self.ts.get(&format!("{P}/net-worth"), b(p)).await.json["bitcoin_sats"].clone()
    }
}

fn quiet() -> homebrew_server::App {
    fiatlife::app_with(common::bridge::Bridge::new(), Default::default())
}

#[tokio::test]
async fn a_linked_wallet_follows_nomoxcel_and_counts_once() {
    let x = X::new().await;
    let w = x.wallet(&x.owner, "Mine", "private", 123).await;
    let list = x.ts.get(&format!("{P}/nomoxcel-wallets"), b(&x.owner)).await;
    assert_eq!(list.json["status"], "ok", "{}", list.json);
    let shown = |v: &Value| v["wallets"].as_array().unwrap().iter().map(|w| (w["name"].clone(), w["sats"].clone(), w["linked_to"].clone())).collect::<Vec<_>>();
    assert_eq!(shown(&list.json), [(json!("Cold"), json!(5_300_000), Value::Null), (json!("IRA"), json!(900_000), Value::Null)]);

    let r = x.link(&x.owner, &w, Some(COLD)).await;
    assert_eq!((r.code(), &r.json["sats"], &r.json["nomoxcel_ref"]), (200, &json!(5_300_000), &json!(format!("nomoxcel:wallet:{COLD}"))), "{}", r.json);
    assert!(r.json["nomoxcel_as_of_utc"].is_string());
    assert_eq!(x.net_worth(&x.owner).await, json!(5_300_000), "[F20] the typed number was counted too");
    let list = x.ts.get(&format!("{P}/nomoxcel-wallets"), b(&x.owner)).await;
    assert_eq!(list.json["wallets"][0]["linked_to"], json!(w));

    // Nothing else can be typed over it, and its other fields still can.
    assert_eq!(x.edit(&w, json!({"sats": 7})).await, 400, "[F20]");
    assert_eq!(x.edit(&w, json!({"name": "Ours", "sats": 5_300_000})).await, 200);
    // Sent back as it is, fine; set by hand, not.
    let all = x.read(&x.owner, &w).await;
    assert_eq!(x.edit(&w, json!({"nomoxcel_ref": all["nomoxcel_ref"], "nomoxcel_as_of_utc": all["nomoxcel_as_of_utc"]})).await, 200);
    assert_eq!(x.edit(&w, json!({"nomoxcel_ref": null})).await, 400, "[F20]");
    assert_eq!(x.read(&x.owner, &w).await["extensions"], all["extensions"]);
    // A second wallet can't count the same coins.
    let two = x.wallet(&x.owner, "Again", "private", 0).await;
    assert_eq!(x.link(&x.owner, &two, Some(COLD)).await.code(), 400, "[F20] counted twice");

    // It follows, and the change reaches the clients through the feed.
    let (_, cursor, _) = x.ts.feed_all(b(&x.owner), "home", 100).await;
    x.coins.lock().unwrap().wallets[0].held = 6_000_000;
    x.later().await;
    assert_eq!(x.read(&x.owner, &w).await["sats"], json!(6_000_000));
    let (items, cursor, _) = x.ts.feed_from(b(&x.owner), "home", 100, Some(cursor)).await;
    assert!(items.iter().any(|i| i.to_string().contains(&w)), "[F20] no change in the feed");
    // Nothing new: only the time moves, and no client is told of a change.
    let was = x.read(&x.owner, &w).await;
    x.later().await;
    let now = x.read(&x.owner, &w).await;
    assert_eq!(was["version"], now["version"]);
    assert!(now["nomoxcel_as_of_utc"].as_str() > was["nomoxcel_as_of_utc"].as_str());
    let hour = |v: &Value| v["nomoxcel_as_of_utc"].as_str().unwrap()[..13].to_string();
    // Told once an hour, so a phone's copy says how fresh it is.
    let told = !x.ts.feed_from(b(&x.owner), "home", 100, Some(cursor)).await.0.is_empty();
    assert_eq!(told, hour(&was) != hour(&now));

    // Unlinked, it keeps the figure and is the person's to type again.
    let r = x.link(&x.owner, &w, None).await;
    assert_eq!((r.code(), &r.json["sats"], &r.json["nomoxcel_ref"]), (200, &json!(6_000_000), &Value::Null));
    assert_eq!(x.edit(&w, json!({"sats": 7})).await, 200);
    // Deleting a linked wallet frees the NoMoXcel wallet, and it comes back as an ordinary one.
    assert_eq!(x.link(&x.owner, &w, Some(COLD)).await.code(), 200);
    assert_eq!(x.ts.delete(&format!("{P}/btc-wallets/{w}"), b(&x.owner)).await.code(), 204);
    assert_eq!(x.link(&x.owner, &two, Some(COLD)).await.code(), 200);
    assert_eq!(x.ts.post(&format!("{P}/btc-wallets/{w}/restore"), b(&x.owner), &json!({})).await.code(), 200);
    assert_eq!(x.read(&x.owner, &w).await["nomoxcel_ref"], Value::Null);
}

#[tokio::test]
async fn the_last_total_stays_when_nomoxcel_is_away() {
    let x = X::new().await;
    let w = x.wallet(&x.owner, "Mine", "private", 0).await;
    assert_eq!(x.link(&x.owner, &w, Some(COLD)).await.code(), 200);
    let was = x.read(&x.owner, &w).await;
    let same = |v: Value| assert_eq!((&v["sats"], &v["nomoxcel_as_of_utc"], &v["nomoxcel_ref"]), (&was["sats"], &was["nomoxcel_as_of_utc"], &was["nomoxcel_ref"]), "[F20]");
    let status = || async { x.ts.get(&format!("{P}/nomoxcel-wallets"), b(&x.owner)).await.json["status"].clone() };
    // Stopped.
    x.coins.lock().unwrap().down = true;
    x.later().await;
    same(x.read(&x.owner, &w).await);
    assert_eq!(status().await, "unavailable");
    let other = x.wallet(&x.owner, "Other", "private", 5).await;
    assert_eq!(x.link(&x.owner, &other, Some(IRA)).await.code(), 409);
    // The wallet is gone there.
    *x.coins.lock().unwrap() = Coins { wallets: vec![], keys: vec!["olives"], down: false };
    x.later().await;
    same(x.read(&x.owner, &w).await);
    // The key was removed there.
    x.coins.lock().unwrap().keys.clear();
    x.later().await;
    same(x.read(&x.owner, &w).await);
    assert_eq!(status().await, "refused");
}

#[tokio::test]
async fn a_shared_wallet_shows_shared_coins_only() {
    let x = X::new().await;
    let w = x.wallet(&x.owner, "Ours", "household", 1).await;
    // A private NoMoXcel wallet can't be put where the household sees it.
    assert_eq!(x.link(&x.owner, &w, Some(IRA)).await.code(), 400, "[F20]");
    assert_eq!(x.link(&x.owner, &w, Some(COLD)).await.json["sats"], json!(5_000_000), "[F20] a private coin's sats were shared");
    assert_eq!(x.read(&x.member, &w).await["sats"], json!(5_000_000));
    // Only its owner links it, with their own key.
    assert_eq!(x.link(&x.member, &w, None).await.code(), 403);
    let list = x.ts.get(&format!("{P}/nomoxcel-wallets"), b(&x.member)).await;
    assert!(!list.json.to_string().contains("IRA"), "[F20]");

    // Made private, it shows all of the owner's; shared again, it doesn't.
    let v = x.read(&x.owner, &w).await["version"].clone();
    let r = x.ts.patch(&format!("{P}/btc-wallets/{w}"), b(&x.owner), &json!({"visibility": "private", "expected_version": v})).await;
    assert_eq!((r.code(), &r.json["sats"]), (200, &json!(5_300_000)), "the answer was out of date");
    assert_eq!(x.read(&x.owner, &w).await["sats"], json!(5_300_000));
    assert_eq!(x.edit(&w, json!({"visibility": "household"})).await, 200);
    assert_eq!(x.read(&x.member, &w).await["sats"], json!(5_000_000), "[F20]");
    // One linked to a private NoMoXcel wallet can't be shared.
    let mine = x.wallet(&x.owner, "Mine", "private", 0).await;
    assert_eq!(x.link(&x.owner, &mine, Some(IRA)).await.json["sats"], json!(900_000));
    assert_eq!(x.edit(&mine, json!({"visibility": "household"})).await, 400, "[F20]");
    let r = x.ts.post(&format!("{P}/share"), b(&x.owner), &json!({"visibility": "household", "types": ["btc_wallet"]})).await;
    assert_eq!(r.code(), 400, "[F20] sharing many at once let it through");
    assert_eq!(x.ts.get(&format!("{P}/btc-wallets/{mine}"), b(&x.member)).await.code(), 404);
    // Made private in NoMoXcel later, a shared wallet keeps what it last showed.
    x.coins.lock().unwrap().wallets[0] = Wallet { id: COLD, name: "Cold", shared: false, held: 9_000_000, shared_sats: 0 };
    x.later().await;
    assert_eq!(x.read(&x.member, &w).await["sats"], json!(5_000_000), "[F20]");
}

#[tokio::test]
async fn a_failed_link_or_reading_changes_nothing() {
    let x = X::new().await;
    let w = x.wallet(&x.owner, "Mine", "private", 7).await;
    let snap = || dump(&x.ts, &["jobs", "auth_tokens", "credentials"]);
    let trigger = |what: &str| x.ts.sql(|c| c.execute_batch(&format!("CREATE TEMP TRIGGER boom BEFORE {what} BEGIN SELECT RAISE(ABORT, 'injected'); END;")).unwrap());
    let clear = || x.ts.sql(|c| c.execute_batch("DROP TRIGGER boom").unwrap());
    let before = snap();
    for at in ["INSERT ON wallet_links", "UPDATE ON btc_wallets"] {
        trigger(at);
        assert!(x.link(&x.owner, &w, Some(COLD)).await.code() >= 400, "[B5] {at}");
        clear();
        assert_eq!(snap(), before, "[B5] a link that failed at {at} left something");
    }
    assert_eq!(x.link(&x.owner, &w, Some(COLD)).await.code(), 200);
    let linked = snap();
    for at in ["DELETE ON wallet_links", "UPDATE ON btc_wallets"] {
        trigger(at);
        assert!(x.link(&x.owner, &w, None).await.code() >= 400, "[B5] {at}");
        clear();
        assert_eq!(snap(), linked, "[B5] an unlink that failed at {at} left something");
    }
    // A reading that can't be saved leaves the last one whole, its time included.
    x.coins.lock().unwrap().wallets[0].held = 6_000_000;
    trigger("UPDATE ON btc_wallets");
    x.later().await;
    clear();
    for t in ["wallet_links", "btc_wallets"] {
        assert_eq!(snap()[t], linked[t], "[B5] half a reading was saved in {t}");
    }
    x.later().await;
    assert_eq!(x.read(&x.owner, &w).await["sats"], json!(6_000_000));
}
