//! The bitcoin price (SCHEMA §6.3): the person's own mempool, then mempool.space, then Coinbase.
//! The requests say nothing about anyone; they are made only while someone here has a wallet.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use rusqlite::Transaction;

use homebrew_server::jobs::{commit, enqueue, exists, handler, JobCtx, JobError, JobHandler};
use homebrew_server::server::SchedulerProducer;
use homebrew_server::State;
use url::Url;

use crate::net::{Ask, Net};
use crate::rules::{fmt_money, money};

/// What `FIATLIFE_MEMPOOL_URL` and `FIATLIFE_BTC_PRICE` say.
#[derive(Clone, Default)]
pub struct Prices {
    pub own_mempool: Option<String>,
    /// `FIATLIFE_BTC_PRICE=off`: never ask anyone.
    pub off: bool,
}

impl Prices {
    pub fn from_env() -> Self {
        let get = |k: &str| std::env::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        Prices { own_mempool: get("FIATLIFE_MEMPOOL_URL"), off: get("FIATLIFE_BTC_PRICE").as_deref() == Some("off") }
    }

    /// (address, is it the admin's own, what to call it), in order.
    fn sources(&self) -> Vec<(Url, bool, &'static str)> {
        let own = self.own_mempool.as_deref().map(|b| format!("{}/api/v1/prices", b.trim_end_matches('/')));
        [
            (own.as_deref().unwrap_or(""), true, "your mempool"),
            ("https://mempool.space/api/v1/prices", false, "mempool.space"),
            ("https://api.coinbase.com/v2/prices/BTC-USD/spot", false, "Coinbase"),
        ]
        .into_iter()
        .filter_map(|(u, local, name)| Some((Url::parse(u).ok().filter(|u| matches!(u.scheme(), "http" | "https"))?, local, name)))
        .collect()
    }
}

/// `{"USD": 86602}` or `{"data": {"amount": "86493.515"}}`.
fn read(body: &[u8]) -> Option<String> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let t = match v.get("USD").unwrap_or(&v["data"]["amount"]) {
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.trim().to_string(),
        _ => return None,
    };
    money(&t).filter(|m| *m > 0).map(fmt_money)
}

pub fn price_handler(net: Arc<dyn Net>, prices: Prices) -> JobHandler {
    handler(move |ctx: JobCtx| {
        let (net, prices) = (net.clone(), prices.clone());
        async move {
            for (url, local, source) in prices.sources() {
                let timeout = Duration::from_secs(15);
                let got = net.ask(&ctx.state, Ask { post: false, url, auth: None, local, timeout }).await;
                let Some(usd) = got.filter(|(code, _)| *code == 200).and_then(|(_, b)| read(&b)) else {
                    tracing::warn!("no bitcoin price from {source}");
                    continue;
                };
                let price = json!({"usd": usd, "as_of_utc": ctx.state.now(), "source": source}).to_string();
                let st = ctx.state.clone();
                return commit(&ctx, move |tx| {
                    homebrew_server::db::meta_set(tx, "btc_price_json", &price)
                        .and_then(|_| crate::balances::note_price(tx, &st, &usd))
                        .map_err(|e| JobError::Transient(e.to_string()))
                })
                .await
                .map(|_| ());
            }
            Err(JobError::Transient("no bitcoin price from anyone".into()))
        }
    })
}

/// Once a UTC hour.
pub fn producer(prices: Prices) -> SchedulerProducer {
    Arc::new(move |_: &State, tx: &Transaction<'_>, now| {
        if prices.off || !tx.prepare("SELECT 1 FROM btc_wallets WHERE deleted_utc IS NULL LIMIT 1")?.exists([])? {
            return Ok(());
        }
        let now = homebrew_server::clock::fmt_utc(now);
        let key = format!("btc_price:{}", &now[..13]);
        if !exists(tx, &key)? {
            enqueue(tx, &now, "btc_price", Some(&key), &json!({}), None)?;
        }
        Ok(())
    })
}
