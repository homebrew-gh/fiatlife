//! Every list pages completely: each record exactly once, across pages, when many records share
//! a sort value (integer `position`, a date, an empty one). Found by the kill-loop drill (B18):
//! a text cursor never matched an integer sort column, so paging stopped after the first page.
#![allow(non_snake_case)]

mod common;
use common::*;
use std::collections::{HashMap, HashSet};

#[tokio::test(flavor = "multi_thread")]
async fn TestListsPageCompletely() {
    let w = world();
    let ts = &w.ts;
    let (_, key) = ts.mint(&w.owner, "api", &["read", "draft", "write"], &["*"], &["private", "household"]);
    let cred = Cred::Bearer(&key);
    let base: HashMap<&'static str, String> = make_all(ts, cred, "home", "household", 0).await.into_iter().collect();
    const N: usize = 120;
    let mut pages_seen = 0;
    for (t, pl) in TYPES {
        let mut want: HashSet<String> = ts.get(&format!("/api/v1/households/home/{pl}?limit=200&include_archived=true"), cred).await.json[pl.replace('-', "_")]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap().to_string())
            .collect();
        // One per person: many people each with one. The household's one budget is a single page.
        let many = if *t == "monthly_budget" { 0 } else if ONE_EACH.contains(t) { 45 } else { N };
        for n in 0..many {
            let mut body = body_for(t, &base, 0);
            // Same sort values every time; a company's name must be its own.
            if *t == "company" {
                body["name"] = json!(format!("Same {n}"));
            }
            if *t == "bill_statement" {
                body["due_date"] = json!(fiatlife::rules::shift_days("2024-04-16", -(n as i64)).unwrap());
            }
            if !CHILDREN.contains(t) {
                body["visibility"] = json!("household");
            }
            let other = ONE_EACH.contains(t).then(|| ts.person(&format!("p{n}{}", &t[..3]), false));
            if let Some(p) = &other {
                ts.join(&w.home, p, "contributor");
            }
            let r = ts.post(&format!("/api/v1/households/home/{pl}"), other.as_ref().map_or(cred, b), &body).await;
            assert_eq!(r.code(), 201, "{t}: {}", String::from_utf8_lossy(&r.body));
            want.insert(id(&r.json));
        }
        let mut got: Vec<String> = vec![];
        let mut cursor: Option<String> = None;
        loop {
            let mut p = format!("/api/v1/households/home/{pl}?limit=17&include_archived=true");
            if let Some(c) = &cursor {
                p.push_str(&format!("&cursor={c}"));
            }
            let r = ts.get(&p, cred).await;
            assert_eq!(r.code(), 200, "{p}: {}", String::from_utf8_lossy(&r.body));
            got.extend(r.json[pl.replace('-', "_")].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap().to_string()));
            pages_seen += 1;
            match r.json["next_cursor"].as_str() {
                Some(c) => cursor = Some(c.to_string()),
                None => break,
            }
        }
        let set: HashSet<String> = got.iter().cloned().collect();
        assert_eq!(set.len(), got.len(), "{t}: a record came back twice while paging");
        assert_eq!(set, want, "{t}: paging lost {} of {} records", want.difference(&set).count(), want.len());
    }
    assert!(pages_seen >= 12 * 3, "only {pages_seen} pages read");
    // A cursor that isn't one of ours is refused.
    for bad in ["x", "aTox", &homebrew_server::util::b64url(b"q:1|01a2938a-46b7-76e6-a65c-d77b07b6cf79")] {
        assert_eq!(ts.get(&format!("/api/v1/households/home/goals?cursor={bad}"), cred).await.code(), 400, "{bad}");
    }
}
