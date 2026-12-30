//! One type for every exchange. CCXT has a struct per exchange; the engine only wants "this method on that exchange".
use crate::ids;
use anyhow::{Result, anyhow, bail};
use ccxt::exchange::{ExchangeVisitor, TypedExchange};
use ccxt::types::{OHLCV, OrderBook, Ticker};
use ccxt::{Config, Exchange, ExchangeBase, Params, Value};
use futures::future::BoxFuture;
use serde_json::Value as J;
use std::collections::BTreeMap;

pub type Answer<T> = Result<T, ccxt::ExchangeError>;

pub type Ex = Box<dyn DynExchange + Send>;

pub trait DynExchange: Send + 'static {
    fn state(&self) -> &Exchange;
    fn state_mut(&mut self) -> &mut Exchange;
    fn call<'a>(&'a mut self, method: &'a str, args: Vec<Value>) -> BoxFuture<'a, Answer<Value>>;
    fn watch_book<'a>(&'a mut self, symbol: &'a str) -> BoxFuture<'a, Answer<OrderBook>>;
    fn watch_ticker<'a>(&'a mut self, symbol: &'a str) -> BoxFuture<'a, Answer<Ticker>>;
    fn watch_candles<'a>(&'a mut self, symbol: &'a str, timeframe: &'a str) -> BoxFuture<'a, Answer<Vec<OHLCV>>>;
    fn sandbox(&mut self) -> Answer<()>;
    fn demo(&mut self) -> Answer<()>;
}

struct Wrap<E>(E);

impl<E: TypedExchange + 'static> DynExchange for Wrap<E> {
    fn state(&self) -> &Exchange {
        &self.0
    }
    fn state_mut(&mut self) -> &mut Exchange {
        &mut self.0
    }
    fn call<'a>(&'a mut self, method: &'a str, args: Vec<Value>) -> BoxFuture<'a, Answer<Value>> {
        Box::pin(TypedExchange::call::<Value>(&mut self.0, method, args))
    }
    fn watch_book<'a>(&'a mut self, symbol: &'a str) -> BoxFuture<'a, Answer<OrderBook>> {
        Box::pin(TypedExchange::call::<OrderBook>(&mut self.0, "watch_order_book", vec![Value::from(symbol)]))
    }
    fn watch_ticker<'a>(&'a mut self, symbol: &'a str) -> BoxFuture<'a, Answer<Ticker>> {
        Box::pin(ExchangeBase::watch_ticker(&mut self.0, symbol, Params::default()))
    }
    fn watch_candles<'a>(&'a mut self, symbol: &'a str, timeframe: &'a str) -> BoxFuture<'a, Answer<Vec<OHLCV>>> {
        Box::pin(ExchangeBase::watch_ohlcv(&mut self.0, symbol, Some(timeframe), None, None, Params::default()))
    }
    fn sandbox(&mut self) -> Answer<()> {
        ExchangeBase::set_sandbox_mode(&mut self.0, true)
    }
    fn demo(&mut self) -> Answer<()> {
        ExchangeBase::enable_demo_trading(&mut self.0, true)
    }
}

struct Boxer;
impl ExchangeVisitor for Boxer {
    type Output = Ex;
    async fn visit<E: TypedExchange + 'static>(self, exchange: E) -> Self::Output {
        Box::new(Wrap(exchange))
    }
}
impl ccxt_prediction::PredictionVisitor for Boxer {
    type Output = Ex;
    async fn visit<E: TypedExchange + ccxt_prediction::PredictionBase + 'static>(self, exchange: E) -> Self::Output {
        Box::new(Wrap(exchange))
    }
}

/// CCXT keeps prediction markets in their own namespace, and some names exist in both. For binance and hyperliquid
/// the plain name means the exchange, and "-prediction" is added for the other one.
pub fn is_prediction(id: &str) -> bool {
    id.ends_with("-prediction") || (ids::PREDICTION.contains(&id) && id != "binance" && id != "hyperliquid")
}

pub fn exists(id: &str) -> bool {
    if is_prediction(id) { ids::PREDICTION.contains(&id.trim_end_matches("-prediction")) } else { ids::CRYPTO.contains(&id) }
}

pub fn all_ids() -> (Vec<String>, Vec<String>) {
    (
        ids::CRYPTO.iter().filter(|e| !is_prediction(e)).map(|e| e.to_string()).collect(),
        ids::PREDICTION.iter().map(|e| if is_prediction(e) { e.to_string() } else { format!("{e}-prediction") }).collect(),
    )
}

fn proxy(names: &[&str]) -> Option<String> {
    names.iter().find_map(|n| std::env::var(n).ok().filter(|v| !v.is_empty()))
}

fn config(secrets: &BTreeMap<String, String>) -> Config {
    let mut c = Config::new().enable_rate_limit(true).set_int("timeout", 20_000);
    if let Some(p) = proxy(&["HTTPS_PROXY", "https_proxy"]) {
        c = c.set_str("httpsProxy", &p).set_str("wsProxy", &p);
    }
    for (k, v) in secrets {
        c = c.set_str(k, v);
    }
    c
}

/// `pro` adds the WebSocket methods. A few exchanges only have REST.
pub fn create<'a>(id: &'a str, secrets: &'a BTreeMap<String, String>, pro: bool) -> BoxFuture<'a, Result<Ex>> {
    Box::pin(open(id, secrets, pro))
}

async fn open(id: &str, secrets: &BTreeMap<String, String>, pro: bool) -> Result<Ex> {
    if !exists(id) {
        bail!("Unknown exchange \"{id}\"");
    }
    let made = if is_prediction(id) {
        ccxt_prediction::prediction::with_exchange_config(id.trim_end_matches("-prediction"), config(secrets), Boxer).await
    } else if pro && ids::PRO.contains(&id) {
        ccxt_pro::pro::with_exchange_config(id, config(secrets), Boxer).await
    } else {
        ccxt::exchanges::with_exchange_config(id, config(secrets), Boxer).await
    };
    made.ok_or_else(|| anyhow!("Unknown exchange \"{id}\""))
}

pub fn has(ex: &dyn DynExchange, method: &str) -> bool {
    match ex.state().has.get(method) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Str(s)) => s == "emulated",
        _ => false,
    }
}

/// Which keys an exchange needs, and whether it has a testnet or a demo mode.
#[derive(Clone, Debug, Default)]
pub struct Needs {
    pub fields: Vec<String>,
    pub sandbox: bool,
    pub demo: bool,
}

pub async fn needs(id: &str) -> Result<Needs> {
    let ex = create(id, &BTreeMap::new(), false).await?;
    let s = ex.state();
    let j = J::from(&s.requiredCredentials);
    let urls = J::from(&Value::from(s.urls.clone()));
    Ok(Needs {
        fields: j.as_object().map(|o| o.iter().filter(|(_, v)| v.as_bool() == Some(true)).map(|(k, _)| k.clone()).collect()).unwrap_or_default(),
        sandbox: urls.get("test").is_some_and(|v| !v.is_null()),
        demo: urls.get("demo").is_some_and(|v| !v.is_null()),
    })
}

/// CCXT reports errors as panics that it catches itself. Without this every refused request would print a backtrace.
pub fn quiet_panics() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let normal = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let file = info.location().map(|l| l.file().to_owned()).unwrap_or_default();
            if !file.contains("ccxt-") || std::env::var("HARNESS_DEBUG").is_ok() {
                normal(info);
            }
        }));
    });
}
