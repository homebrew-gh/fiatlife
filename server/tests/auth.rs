//! [B6] Tokens can't become people, [B7] every route is classified, [B11] cookie writes need
//! Origin and JSON.
#![allow(non_snake_case)]

mod common;
use common::*;
use homebrew_server::routes::Access;
use homebrew_server::testkit::{fill, route_class_sweep, ORIGIN};

/// The routes anyone may call (the crate's). Any other public route is a mistake.
const PUBLIC: &[&str] = &[
    "POST /api/v1/auth/nostr/challenge",
    "POST /api/v1/auth/nostr/verify",
    "POST /api/v1/auth/login",
    "POST /api/v1/auth/logout",
    "POST /api/v1/auth/password-reset",
    "POST /api/v1/auth/password-reset/confirm",
    "POST /api/v1/auth/email-verify/confirm",
    "POST /api/v1/auth/device/authorize",
    "POST /api/v1/auth/device/token",
    "POST /api/v1/invitations/accept",
    "GET /api/v1/health",
    "GET /api/v1/meta",
    "GET /api/v1/openapi.json",
];

/// FiatLife's own routes beyond the per-type ones (SCHEMA §3.2), with the scope each needs.
const OWN: &[(&str, &str)] = &[
    ("GET /api/v1/households/{slug}/bills/due", "read"),
    ("GET /api/v1/households/{slug}/net-worth", "read"),
    ("GET /api/v1/households/{slug}/net-worth/history", "read"),
    ("GET /api/v1/households/{slug}/companies/{id}/history", "read"),
    ("GET /api/v1/btc/price", "read"),
    ("POST /api/v1/households/{slug}/bills/{id}/pay", "write"),
    ("GET /api/v1/households/{slug}/transactions", "read"),
    ("GET /api/v1/households/{slug}/transactions/batches", "read"),
    ("GET /api/v1/households/{slug}/transaction-rules", "read"),
    ("GET /api/v1/households/{slug}/spending", "read"),
    // The only things an agent's key changes without a person's approval (F18).
    ("POST /api/v1/households/{slug}/paycheck-drafts", "draft"),
    ("POST /api/v1/households/{slug}/paycheck-drafts/{id}/paystub", "draft"),
    ("GET /api/v1/households/{slug}/paycheck-drafts/{id}/paystub", "read"),
    ("POST /api/v1/households/{slug}/statement-drafts", "draft"),
    ("POST /api/v1/households/{slug}/statement-drafts/{id}/file", "draft"),
    ("GET /api/v1/households/{slug}/statement-drafts/{id}/file", "read"),
    ("GET /api/v1/households/{slug}/tax-figures", "read"),
    ("POST /api/v1/households/{slug}/tax-figure-drafts", "draft"),
    ("POST /api/v1/households/{slug}/transactions/categorize", "draft"),
    ("POST /api/v1/households/{slug}/transaction-rules", "draft"),
    ("DELETE /api/v1/households/{slug}/transaction-rules/{id}", "draft"),
    ("POST /api/v1/households/{slug}/transactions/{id}/split", "write"),
    ("POST /api/v1/households/{slug}/transactions/{id}/bill", "write"),
    ("POST /api/v1/households/{slug}/transactions/{id}/price", "write"),
    ("POST /api/v1/households/{slug}/transactions/batches/{id}/undo", "write"),
];

#[tokio::test]
async fn TestInvRouteTableCoversEveryRoute() {
    let w = world();
    let ts = &w.ts;
    let mut seen = std::collections::HashSet::new();
    for e in &ts.routes {
        let key = format!("{} {}", e.method, e.path);
        assert!(seen.insert(key.clone()), "[B7] {key} is registered twice");
        if matches!(e.access, Access::Public | Access::PublicCookieWrite) {
            assert!(PUBLIC.contains(&key.as_str()), "[B7] {key} is public but not on the public list");
        }
    }
    // Every route each type implies, with its class.
    let class = |key: &str| ts.routes.iter().find(|e| format!("{} {}", e.method, e.path) == key).map(|e| e.access);
    for (t, pl) in TYPES {
        for (m, p, want) in [
            ("GET", "", Access::Token(homebrew_server::routes::Scope::Read)),
            ("POST", "", Access::Token(homebrew_server::routes::Scope::Write)),
            ("GET", "/{id}", Access::Token(homebrew_server::routes::Scope::Read)),
            ("PATCH", "/{id}", Access::Token(homebrew_server::routes::Scope::Write)),
            ("DELETE", "/{id}", Access::Token(homebrew_server::routes::Scope::Write)),
            ("POST", "/{id}/restore", Access::Token(homebrew_server::routes::Scope::Write)),
            ("POST", "/{id}/links", Access::Token(homebrew_server::routes::Scope::Write)),
            ("DELETE", "/{id}/links", Access::Token(homebrew_server::routes::Scope::Write)),
            ("GET", "/{id}/files/{file_id}", Access::Token(homebrew_server::routes::Scope::Read)),
        ] {
            if p.contains("files") && fiatlife::files::roles(t).is_empty() {
                continue;
            }
            let key = format!("{m} /api/v1/households/{{slug}}/{pl}{p}");
            assert_eq!(class(&key), Some(want), "[B7] {t}: {key} is missing or misclassified");
        }
    }
    for (key, scope) in OWN {
        let want = homebrew_server::routes::Scope::parse(scope).unwrap();
        assert_eq!(class(key), Some(Access::Token(want)), "[B7] {key}");
    }
    assert_eq!(class("GET /api/v1/linked-payments"), Some(Access::Token(homebrew_server::routes::Scope::Peer)), "[B7] another app's key only");
    // Bulk sharing is a person's act: no token reaches it.
    for r in ["PUT /api/v1/households/{slug}/tax-figures/{year}", "DELETE /api/v1/households/{slug}/tax-figures/{year}", "DELETE /api/v1/households/{slug}/tax-figure-drafts/{id}", "GET /api/v1/households/{slug}/tax-years", "PUT /api/v1/households/{slug}/tax-years/{year}", "DELETE /api/v1/households/{slug}/tax-years/{year}", "GET /api/v1/households/{slug}/tax-files/{id}", "PUT /api/v1/households/{slug}/transactions/{id}/links/{role}", "GET /api/v1/households/{slug}/link-rules", "POST /api/v1/households/{slug}/link-rules", "DELETE /api/v1/households/{slug}/link-rules/{id}", "GET /api/v1/linked-targets", "GET /api/v1/households/{slug}/nomoxcel-wallets", "PUT /api/v1/households/{slug}/btc-wallets/{id}/nomoxcel", "POST /api/v1/households/{slug}/share", "GET /api/v1/households/{slug}/simplefin", "POST /api/v1/households/{slug}/simplefin/connect", "POST /api/v1/households/{slug}/simplefin/sync", "DELETE /api/v1/households/{slug}/simplefin", "POST /api/v1/households/{slug}/import/export-zip", "GET /api/v1/households/{slug}/import/runs", "GET /api/v1/households/{slug}/import/runs/{id}"] {
        assert_eq!(class(r), Some(Access::Session), "[B7] {r}");
    }
    // A request outside the table answers 404 or 405, never an unclassified handler.
    for (m, p) in [("GET", "/api/v1/nosuch"), ("POST", "/api/v1/households/home/nosuch"), ("DELETE", "/api/v1/households/home/goals"), ("PUT", "/api/v1/households/home/goals/x"), ("POST", "/api/v1/households/home/bills/due")] {
        let r = ts.send(m, p, b(&w.owner), None).await;
        assert!(r.code() == 404 || r.code() == 405, "[B7] {m} {p} answered {}", r.code());
    }
    // No credential, the wrong kind or a missing scope is refused before any handler, on every route.
    let n = route_class_sweep(ts, "home", &w.member, &w.admin).await;
    assert!(n >= 350, "[B19] the route-class sweep made only {n} checks");
    assert!(ts.routes.len() >= 12 * 8 + 60, "[B19] only {} routes", ts.routes.len());
}

#[tokio::test]
async fn TestInvTokensCantBecomePeople() {
    let w = world();
    let ts = &w.ts;
    let made = make_all(ts, b(&w.owner), "home", "household", 1).await;
    let (_, api) = ts.mint(&w.owner, "api", &["read", "draft", "write"], &["*"], &["private", "household"]);
    let (_, mcp_tok) = ts.mint(&w.owner, "mcp", &["read", "draft"], &["*"], &["private", "household"]);
    let (_, peer) = ts.mint(&w.owner, "peer_app", &["read"], &["*"], &["private", "household"]);
    let mut n = 0;
    // No token reaches a session or admin route (accounts, tokens, invitations, members, admin).
    for e in &ts.routes {
        if !matches!(e.access, Access::Session | Access::Admin) {
            continue;
        }
        let path = fill(&e.path, &[("slug", "home")]);
        let body = (e.method != "GET" && e.method != "DELETE").then(|| json!({}));
        for (who, tok) in [("api", &api), ("mcp", &mcp_tok), ("peer_app", &peer)] {
            let r = ts.send(e.method.as_str(), &path, Cred::Bearer(tok), body.as_ref()).await;
            assert!(r.code() == 401 || r.code() == 403, "[B6] a {who} token reached {} {}: {}", e.method, e.path, r.code());
            n += 1;
        }
    }
    // Agents only draft: an MCP token can't create, edit, delete, restore or link any type.
    let before = ts.sql(|c| {
        TYPES.iter().map(|(t, _)| c.query_row(&format!("SELECT count(*), coalesce(sum(version), 0) FROM {}", fiatlife::app().record(t).unwrap().table), [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).unwrap()).collect::<Vec<_>>()
    });
    let parents: std::collections::HashMap<&'static str, String> = made.iter().cloned().collect();
    for (t, i) in &made {
        let pl = plural(t);
        let one = format!("/api/v1/households/home/{pl}/{i}");
        for (m, p, body) in [
            ("POST", format!("/api/v1/households/home/{pl}"), Some(body_for(t, &parents, 9))),
            ("PATCH", one.clone(), Some(json!({"expected_version": 1, "notes": "x"}))),
            ("DELETE", one.clone(), None),
            ("DELETE", format!("{one}?hard=true"), None),
            ("POST", format!("{one}/restore"), Some(json!({}))),
            ("POST", format!("{one}/links"), Some(json!({"ref": "cypherlog:item:1"}))),
        ] {
            for (who, tok) in [("mcp", &mcp_tok), ("peer_app", &peer)] {
                let r = ts.send(m, &p, Cred::Bearer(tok), body.as_ref()).await;
                assert_eq!(r.code(), 403, "[B6] a {who} token {m} {p}: {}", String::from_utf8_lossy(&r.body));
                n += 1;
            }
        }
        // It may draft, and the draft changes nothing until a person approves it.
        let r = ts.post("/api/v1/households/home/drafts", Cred::Bearer(&mcp_tok), &json!({"record_type": t, "content": body_for(t, &parents, 10)})).await;
        assert_eq!(r.code(), 201, "[B6] mcp draft {t}: {}", String::from_utf8_lossy(&r.body));
        let r = ts.post(&format!("/api/v1/households/home/drafts/{}/done", id(&r.json)), Cred::Bearer(&mcp_tok), &json!({})).await;
        assert_eq!(r.code(), 403, "[B6] an mcp token approved its own {t} draft");
        n += 2;
    }
    let after = ts.sql(|c| {
        TYPES.iter().map(|(t, _)| c.query_row(&format!("SELECT count(*), coalesce(sum(version), 0) FROM {}", fiatlife::app().record(t).unwrap().table), [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).unwrap()).collect::<Vec<_>>()
    });
    assert_eq!(before, after, "[B6] an agent token changed a record");
    // Over MCP, FiatLife's tools only read, but for sorting transactions (F18), which Sam asked for;
    // no record changes through any of them. The others that write only draft: the crate's create_draft,
    // submit_paycheck, submit_bill_statement and submit_tax_figures.
    const SORTS: &[&str] = &["categorize_transactions", "set_merchant_rule", "delete_merchant_rule"];
    let list = ts.post("/mcp", Cred::Bearer(&mcp_tok), &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).await;
    let tools: Vec<String> = list.json["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
    for own in ["list_records", "bills_due", "net_worth", "net_worth_history", "company_history", "list_transactions", "merchant_rules", "spending", "submit_paycheck", "submit_bill_statement", "tax_figures", "submit_tax_figures"].iter().chain(SORTS) {
        assert!(tools.contains(&own.to_string()), "[B6] MCP is missing {own}");
    }
    for t in &tools {
        assert!(!["create", "update", "edit", "set", "delete", "remove", "approve"].iter().any(|v| t.starts_with(v)) || t == "create_draft" || SORTS.contains(&t.as_str()), "[B6] MCP offers a writing tool {t}");
    }
    // An api token with write can write: the refusals above are about the kind, not the setup.
    let r = ts.post("/api/v1/households/home/goals", Cred::Bearer(&api), &json!({"name": "Ok"})).await;
    assert_eq!(r.code(), 201);
    assert!(n >= 12 * 14 + 50, "[B19] only {n} token checks ran");
}

#[tokio::test]
async fn TestInvCookieWritesNeedOriginAndJSON() {
    let w = world();
    let ts = &w.ts;
    let made = make_all(ts, b(&w.owner), "home", "household", 1).await;
    let parents: std::collections::HashMap<&'static str, String> = made.iter().cloned().collect();
    let ck = format!("{}={}", ts.state.cfg.session_cookie(), w.owner.session);
    let snapshot = || ts.sql(|c| {
        TYPES.iter().map(|(t, _)| c.query_row(&format!("SELECT count(*), coalesce(sum(version), 0) FROM {}", fiatlife::app().record(t).unwrap().table), [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).unwrap()).collect::<Vec<_>>()
    });
    let before = snapshot();
    let bad: Vec<(&str, Vec<(&str, String)>)> = vec![
        ("no Origin", vec![("content-type", "application/json".into())]),
        ("a foreign Origin", vec![("content-type", "application/json".into()), ("origin", "https://evil.example".into())]),
        ("Origin null", vec![("content-type", "application/json".into()), ("origin", "null".into())]),
        ("text/plain", vec![("content-type", "text/plain".into()), ("origin", ORIGIN.into())]),
        ("a form", vec![("content-type", "application/x-www-form-urlencoded".into()), ("origin", ORIGIN.into())]),
    ];
    let mut n = 0;
    // Every FiatLife write route.
    let mut routes: Vec<(&str, String, Value)> = vec![];
    for (t, i) in &made {
        let pl = plural(t);
        let one = format!("/api/v1/households/home/{pl}/{i}");
        routes.push(("POST", format!("/api/v1/households/home/{pl}"), body_for(t, &parents, 5)));
        routes.push(("PATCH", one.clone(), json!({"expected_version": 1, "notes": "x"})));
        routes.push(("DELETE", one.clone(), json!({})));
        routes.push(("POST", format!("{one}/restore"), json!({})));
        routes.push(("POST", format!("{one}/links"), json!({"ref": "cypherlog:item:1"})));
        routes.push(("DELETE", format!("{one}/links?ref=cypherlog:item:1"), json!({})));
    }
    routes.push(("POST", format!("/api/v1/households/home/bills/{}/pay", of(&made, "bill")), json!({"paid_date": "2024-05-01", "amount": "1", "expected_version": 1})));
    routes.push(("POST", "/api/v1/households/home/share".into(), json!({"visibility": "private", "types": ["goal"]})));
    let sf = "/api/v1/households/home/simplefin";
    routes.push(("POST", format!("{sf}/connect"), json!({"setup_token": "aHR0cHM6Ly94LmV4YW1wbGUv"})));
    routes.push(("POST", format!("{sf}/sync"), json!({})));
    routes.push(("DELETE", sf.into(), json!({})));
    for (m, p, body) in &routes {
        let bytes = body.to_string();
        for (what, hs) in &bad {
            let mut headers: Vec<(&str, &str)> = vec![("cookie", ck.as_str())];
            headers.extend(hs.iter().map(|(k, v)| (*k, v.as_str())));
            let r = ts.send_with(m, p, &headers, Some(bytes.as_bytes())).await;
            assert_eq!(r.code(), 403, "[B11] a cookie {m} {p} with {what} answered {}", r.code());
            n += 1;
        }
    }
    // The file upload too.
    for (what, origin) in [("no Origin", None), ("a foreign Origin", Some("https://evil.example"))] {
        let mut headers: Vec<(&str, &str)> = vec![("cookie", ck.as_str()), ("content-type", "application/octet-stream")];
        if let Some(o) = origin {
            headers.push(("origin", o));
        }
        let r = ts.send_with("POST", "/api/v1/households/home/files", &headers, Some(b"bytes")).await;
        assert_eq!(r.code(), 403, "[B11] a cookie upload with {what} answered {}", r.code());
        n += 1;
    }
    // And the import, with an export that would work.
    let mut z = common::export::generated(&w.owner.keys, 2, 1, 1).0;
    z.recs.retain(|r| !["budget", "salary"].contains(&r.ty.as_str())); // the owner already has these
    let zip = z.zip();
    let path = "/api/v1/households/home/import/export-zip";
    for (what, origin) in [("no Origin", None), ("a foreign Origin", Some("https://evil.example")), ("Origin null", Some("null"))] {
        let mut headers: Vec<(&str, &str)> = vec![("cookie", ck.as_str()), ("content-type", "application/zip")];
        headers.extend(origin.map(|o| ("origin", o)));
        let r = ts.send_with("POST", path, &headers, Some(&zip)).await;
        assert_eq!(r.code(), 403, "[B11] a cookie import with {what} answered {}", r.code());
        n += 1;
    }
    assert_eq!(ts.count("SELECT count(*) FROM import_runs"), 0, "[B11] a refused import ran");
    assert_eq!(ts.count("SELECT count(*) FROM files"), 0, "[B11] a refused upload stored a file");
    assert_eq!(snapshot(), before, "[B11] a refused cookie write changed a record");
    // Done right, a cookie write works.
    let r = ts.send_with("POST", "/api/v1/households/home/goals", &[("cookie", &ck), ("content-type", "application/json"), ("origin", ORIGIN)], Some(json!({"name": "Rex"}).to_string().as_bytes())).await;
    assert_eq!(r.code(), 201);
    let r = ts.send_with("POST", path, &[("cookie", &ck), ("content-type", "application/zip"), ("origin", ORIGIN)], Some(&zip)).await;
    assert_eq!((r.code(), &r.json["status"]), (200, &json!("ok")));
    assert!(n >= 12 * 6 * 5, "[B19] only {n} cookie writes were tried");
}

/// [P8] A server answers at every address it is given (`also_urls`): a cookie write from any of
/// their origins is accepted and NIP-98 sign-in works at any of them; anything else stays refused.
#[tokio::test]
async fn TestInvEveryConfiguredAddressIsOwn() {
    let also = ["https://box.local", "https://203.0.113.9:8443"];
    let ts = TestServer::with_config(app(), |c| c.also_urls = also.iter().map(|s| s.to_string()).collect());
    let owner = ts.person("olive", false);
    ts.household("home", &owner);
    let ck = format!("{}={}", ts.state.cfg.session_cookie(), owner.session);
    // Cookie writes: JSON and the binary upload, from each address.
    for origin in [ORIGIN, also[0], also[1]] {
        let r = ts.send_with("POST", "/api/v1/households/home/goals", &[("cookie", &ck), ("content-type", "application/json"), ("origin", origin)], Some(json!({"name": "Rex"}).to_string().as_bytes())).await;
        assert_eq!(r.code(), 201, "[P8] a cookie write from {origin} answered {}", r.code());
        let r = ts.send_with("POST", "/api/v1/households/home/files", &[("cookie", &ck), ("content-type", "image/jpeg"), ("origin", origin)], Some(format!("\u{ff}\u{d8}\u{ff}{origin}").as_bytes())).await;
        assert!(r.code() == 201 || r.code() == 200, "[P8] an upload from {origin} answered {}", r.code());
    }
    for origin in ["https://evil.example", "https://box.local.evil.example", "http://box.local"] {
        let r = ts.send_with("POST", "/api/v1/households/home/goals", &[("cookie", &ck), ("content-type", "application/json"), ("origin", origin)], Some(json!({"name": "Rex"}).to_string().as_bytes())).await;
        assert_eq!(r.code(), 403, "[P8] a cookie write from {origin} answered {}", r.code());
    }
    // Nostr sign-in with `u` at each address; a foreign one is refused.
    for (base, want) in [(also[0], 200), (also[1], 200), ("https://evil.example", 401)] {
        let c = ts.challenge("sign_in", Cred::None).await;
        let url = format!("{base}/api/v1/auth/nostr/verify");
        let ev = ts.nip98_with(&owner.keys, "POST", &url, None, Some(&c), ts.state.clock.unix());
        let body = json!({"event": serde_json::from_str::<Value>(&nostr::JsonUtil::as_json(&ev)).unwrap(), "bearer": true});
        let r = ts.send_public("POST", "/api/v1/auth/nostr/verify", &body, None).await;
        assert_eq!(r.code(), want, "[P8] sign-in with u at {base} answered {}", r.code());
    }
}
