//! A pretend SimpleFIN Bridge and price services. Nothing here opens a connection.

use std::sync::{Arc, Mutex};

use base64::Engine as _;
use fiatlife::net::{Answer, Ask, Net};
use serde_json::{json, Value};

/// What a claim hands back. The password part is what tests look for.
pub const ACCESS: &str = "https://demo:s3cr3t%3Apw@bridge.example/simplefin";

/// One request: (POST?, address, name and password).
pub type Asked = (bool, String, Option<(String, String)>);

#[derive(Default)]
pub struct Inner {
    /// Answers by the start of the address; the last one added wins. No match: unreachable.
    pub answers: Vec<(String, u16, Vec<u8>)>,
    pub asked: Vec<Asked>,
    /// Run while a request is in flight.
    pub during: Option<Box<dyn FnOnce() + Send>>,
}

#[derive(Default)]
pub struct Bridge(pub Mutex<Inner>);

impl Bridge {
    pub fn new() -> Arc<Self> {
        Default::default()
    }
    pub fn answer(&self, start: &str, code: u16, body: impl Into<Vec<u8>>) {
        self.0.lock().unwrap().answers.push((start.into(), code, body.into()));
    }
    pub fn asked(&self, start: &str) -> usize {
        self.0.lock().unwrap().asked.iter().filter(|a| a.1.starts_with(start)).count()
    }
    /// Balances by account id: (id, balance, available, date in seconds).
    pub fn balances(&self, list: &[(&str, &str, Option<&str>, i64)]) {
        let accounts: Vec<Value> = list
            .iter()
            .map(|(id, bal, avail, at)| json!({"id": id, "name": format!("Name {id}"), "conn_id": "C", "currency": "USD", "balance": bal, "available-balance": avail, "balance-date": at}))
            .collect();
        let v = json!({"errlist": [], "connections": [{"conn_id": "C", "name": "My Bank"}], "accounts": accounts});
        self.answer("https://bridge.example/simplefin/accounts", 200, v.to_string());
    }
    /// One answer with these accounts' transactions: (account, balance date, transactions).
    pub fn transactions(&self, list: &[(&str, i64, Vec<Value>)]) {
        let accounts: Vec<Value> = list.iter().map(|(id, at, t)| json!({"id": id, "name": id, "conn_id": "C", "balance": "1", "balance-date": at, "transactions": t})).collect();
        self.answer("https://bridge.example/simplefin/accounts", 200, json!({"errlist": [], "accounts": accounts}).to_string());
    }
    /// A bridge that takes the token `token()` and answers with `ACCESS`.
    pub fn claims(&self) {
        self.answer("https://bridge.example/claim/", 200, ACCESS);
    }
}

pub fn token(url: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(url)
}

impl Net for Bridge {
    fn ask(&self, _: &homebrew_server::State, ask: Ask) -> Answer {
        let mut b = self.0.lock().unwrap();
        let url = ask.url.to_string();
        b.asked.push((ask.post, url.clone(), ask.auth));
        let got = b.answers.iter().rev().find(|a| url.starts_with(&a.0)).map(|a| (a.1, a.2.clone())).filter(|a| a.0 != 0);
        let during = b.during.take();
        drop(b);
        if let Some(f) = during {
            f();
        }
        Box::pin(async move { got })
    }
}
