//! Files on records (SCHEMA §2.13): stored under their own hash, read and hidden exactly with
//! their record, and only the types that hold files take them.
#![allow(non_snake_case)]

mod common;
use common::*;

const P: &str = "/api/v1/households/home";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89";

fn sha(b: &[u8]) -> String {
    homebrew_server::util::sha256_hex(b)
}

#[tokio::test]
async fn files_have_the_roles_their_type_allows() {
    let w = world();
    let ts = &w.ts;
    let made = make_all(ts, b(&w.owner), "home", "household", 1).await;
    let r = ts.send_bytes("POST", &format!("{P}/files"), b(&w.owner), Some(PNG), Some("application/octet-stream")).await;
    let h = r.json["sha256"].clone();
    for (t, i) in &made {
        for role in ["attachment", "statement", "paystub", "receipt"] {
            let v = ts.get(&url("home", t, i), b(&w.owner)).await.json["version"].clone();
            let r = ts.patch(&url("home", t, i), b(&w.owner), &json!({"expected_version": v, "files": [{"role": role, "sha256": h}]})).await;
            let ok = match *t {
                "bill" | "credit_account" => ["attachment", "statement"].contains(&role),
                "paycheck" => role == "paystub",
                "bill_statement" => role == "statement",
                _ => false,
            };
            assert_eq!(r.code(), if ok { 200 } else { 400 }, "{t} {role}: {}", r.json);
        }
    }
    // A file the import never got: listed as missing, not served, kept by an edit, and filled in
    // when its bytes arrive.
    let (card, late) = (of(&made, "credit_account"), b"late statement");
    ts.sql(|c| c.execute("UPDATE record_files SET sha256 = ?2, status = 'missing', mime = NULL, bytes = NULL WHERE record_id = ?1", [&card, &sha(late)]).unwrap());
    let u = url("home", "credit_account", &card);
    let g = ts.get(&u, b(&w.owner)).await.json;
    let f = g["files"][0].clone();
    assert_eq!(f["status"], "missing");
    assert_eq!(ts.get(&format!("{u}/files/{}", f["id"].as_str().unwrap()), b(&w.owner)).await.code(), 404);
    let list = json!([{"role": f["role"], "sha256": f["sha256"]}]);
    let r = ts.patch(&u, b(&w.member), &json!({"expected_version": g["version"], "files": list})).await;
    assert_eq!((r.code(), r.json["files"][0]["status"].clone()), (200, json!("missing")), "{}", r.json);
    ts.send_bytes("POST", &format!("{P}/files"), b(&w.owner), Some(late), Some("application/octet-stream")).await;
    let r = ts.patch(&u, b(&w.owner), &json!({"expected_version": r.json["version"], "files": list})).await;
    assert_eq!(r.json["files"][0]["status"], "stored", "{}", r.json);
    let r = ts.get(&format!("{u}/files/{}", r.json["files"][0]["id"].as_str().unwrap()), b(&w.member)).await;
    assert_eq!((r.code(), &r.body[..]), (200, &late[..]));
}

#[tokio::test]
async fn TestInvFileHashMustMatch() {
    let w = world();
    let ts = &w.ts;
    let owner = &w.owner;
    let up = |bytes: &'static [u8], q: String| async move { ts.send_bytes("POST", &format!("{P}/files{q}"), b(owner), Some(bytes), Some("application/octet-stream")).await };
    // A wrong or malformed expect_sha256 stores nothing.
    for q in [format!("?expect_sha256={}", sha(b"other")), "?expect_sha256=xyz".into(), format!("?expect_sha256={}", "0".repeat(64))] {
        let r = up(PNG, q.clone()).await;
        assert_eq!(r.code(), 400, "[B1] {q}");
        assert_eq!(ts.count("SELECT count(*) FROM files") + ts.count("SELECT count(*) FROM file_uploads"), 0, "[B1] a mismatched upload stored something");
    }
    let blobs = || walk(&ts.state.data.as_ref().unwrap().files());
    assert!(blobs().is_empty(), "[B1] a mismatched upload left bytes on disk");
    // A matching one is stored under its hash, and the bytes on disk hash to their name.
    let r = up(PNG, format!("?expect_sha256={}", sha(PNG).to_uppercase())).await;
    assert_eq!(r.code(), 201, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(r.json["sha256"], json!(sha(PNG)));
    for p in blobs() {
        let bytes = std::fs::read(&p).unwrap();
        assert_eq!(p.file_name().unwrap().to_string_lossy(), sha(&bytes), "[B1] {} doesn't match its bytes", p.display());
    }
    // Attaching a hash the caller never uploaded answers as an unknown file, and changes nothing.
    let card = id(&ts.post(&format!("{P}/credit-accounts"), b(&w.member), &json!({"name": "Card", "visibility": "household"})).await.json);
    for h in [sha(PNG), sha(b"never uploaded")] {
        let r = ts.patch(&format!("{P}/credit-accounts/{card}"), b(&w.member), &json!({"expected_version": 1, "files": [{"role": "statement", "sha256": h}]})).await;
        assert_eq!(r.code(), 400, "[B1] attached a file the member didn't upload: {}", String::from_utf8_lossy(&r.body));
    }
    assert_eq!(ts.count("SELECT count(*) FROM record_files"), 0);
}

fn walk(p: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = vec![];
    if let Ok(rd) = std::fs::read_dir(p) {
        for e in rd.flatten() {
            let q = e.path();
            if q.is_dir() {
                out.extend(walk(&q));
            } else {
                out.push(q);
            }
        }
    }
    out
}

#[tokio::test]
async fn TestInvFilesFollowTheirRecord() {
    let w = world();
    let ts = &w.ts;
    let html = b"<html><script>alert(1)</script></html>".to_vec();
    let mut n = 0;
    for (bytes, want_type) in [(PNG.to_vec(), "image/png"), (html, "application/octet-stream")] {
        let r = ts.send_bytes("POST", &format!("{P}/files"), b(&w.owner), Some(&bytes), Some("text/html")).await;
        let h = r.json["sha256"].as_str().unwrap().to_string();
        // On a private item and a household item.
        let owner = &w.owner;
        let mk = |vis: &'static str| {
            let h = h.clone();
            async move {
                let r = ts.post(&format!("{P}/credit-accounts"), b(owner), &json!({"name": "Card", "visibility": vis, "files": [{"role": "statement", "sha256": h, "name": "r.bin"}]})).await;
                assert_eq!(r.code(), 201, "{}", String::from_utf8_lossy(&r.body));
                (id(&r.json), r.json["files"][0]["id"].as_str().unwrap().to_string())
            }
        };
        let (priv_item, priv_file) = mk("private").await;
        let (hh_item, hh_file) = mk("household").await;
        let url = |item: &str, f: &str| format!("{P}/credit-accounts/{item}/files/{f}");
        // The owner gets the bytes, typed from the bytes, never cached as public.
        let r = ts.get(&url(&hh_item, &hh_file), b(&w.member)).await;
        assert_eq!(r.code(), 200);
        assert_eq!(r.body, bytes);
        let ct = r.headers.get("content-type").unwrap().to_str().unwrap().to_string();
        assert_eq!(ct, want_type, "[B1] served as {ct}");
        let cc = r.headers.get("cache-control").map(|v| v.to_str().unwrap().to_string()).unwrap_or_default();
        assert!(!cc.contains("public"), "[B1] a file was cacheable as public: {cc}");
        // Hidden: another member's private record, a file id from another record, a missing one,
        // another household, a deleted record. All the same 404.
        let missing = homebrew_server::util::new_id();
        let want = ts.get(&url(&missing, &missing), b(&w.member)).await;
        assert_eq!(want.code(), 404);
        for (what, p, who) in [
            ("a private record's file", url(&priv_item, &priv_file), &w.member),
            ("another record's file id", url(&hh_item, &priv_file), &w.member),
            ("a missing file id", url(&hh_item, &missing), &w.member),
            ("another household", url(&hh_item, &hh_file).replace("/home/", "/away/"), &w.stranger),
        ] {
            let r = ts.get(&p, b(who)).await;
            assert_eq!((r.code(), &r.body), (want.code(), &want.body), "[B1] {what} differs from a missing file");
            n += 1;
        }
        assert_eq!(ts.delete(&format!("{P}/credit-accounts/{hh_item}"), b(&w.owner)).await.code(), 204);
        let r = ts.get(&url(&hh_item, &hh_file), b(&w.member)).await;
        assert_eq!((r.code(), &r.body), (want.code(), &want.body), "[B1] a deleted record's file is still served");
        n += 1;
    }
    assert!(n >= 10);
}
