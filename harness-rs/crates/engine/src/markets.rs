use crate::types::{InputSpec, Kind, now};
use crate::venue::{self, Answer, DynExchange, Ex};
use anyhow::{Result, anyhow, bail};
use ccxt::Value;
use ccxt::types::{OHLCV, OrderBook, Ticker as CcxtTicker};
use serde::Serialize;
use serde_json::{Value as J, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;
use tokio::sync::{OnceCell, Semaphore, broadcast};

const STABLE: &[&str] = &["USD", "USDT", "USDC", "DAI", "FDUSD", "TUSD", "PYUSD", "USDE", "USDG", "PUSD", "BUSD"];
const IDLE_MS: i64 = 90_000;
/// A socket that says nothing for this long is treated as dead.
const SILENT_MS: i64 = 45_000;

pub type Candle = [f64; 6];

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Book {
    pub bids: Vec<[f64; 2]>,
    pub asks: Vec<[f64; 2]>,
    pub time: i64,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ticker {
    pub last: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bid: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub high: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub low: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume_usd: Option<f64>,
    pub time: i64,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Funding {
    pub rate: f64,
    pub hours: f64,
    pub annual_pct: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark: Option<f64>,
    pub time: i64,
}

#[derive(Clone, Debug)]
pub enum Feed {
    Book(Arc<Book>),
    Ticker(Ticker),
    Candles(Arc<Vec<Candle>>),
    Funding(Funding),
}
impl Feed {
    pub fn json(&self, limit: usize) -> J {
        match self {
            Feed::Candles(c) => json!(c[c.len().saturating_sub(limit)..]),
            Feed::Book(b) => json!(**b),
            Feed::Ticker(t) => json!(t),
            Feed::Funding(f) => json!(f),
        }
    }
}

/// The few facts about a market that the app uses, instead of the exchange's whole record.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Market {
    pub symbol: String,
    pub base: String,
    pub quote: String,
    pub settle: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub contract: bool,
    pub inverse: bool,
    pub contract_size: f64,
    pub taker: f64,
    pub maker: f64,
    pub min_amount: Option<f64>,
    pub min_cost: Option<f64>,
    #[serde(skip)]
    pub prediction: bool,
    #[serde(skip)]
    pub active: bool,
}

impl Market {
    fn read(v: &Value) -> Market {
        let text = |k: &str| v.at(k).as_str().unwrap_or_default().to_string();
        let flag = |k: &str| v.at(k).as_bool().unwrap_or(false);
        let min = |k: &str| v.at("limits").at(k).at("min").as_f64().filter(|m| *m > 0.0);
        Market {
            symbol: text("symbol"),
            base: text("base"),
            quote: text("quote"),
            settle: text("settle"),
            kind: text("type"),
            contract: flag("contract"),
            inverse: flag("inverse"),
            contract_size: v.at("contractSize").as_f64().filter(|s| *s > 0.0).unwrap_or(1.0),
            taker: v.at("taker").as_f64().unwrap_or(0.001),
            maker: v.at("maker").as_f64().unwrap_or(0.001),
            min_amount: min("amount"),
            min_cost: min("cost"),
            prediction: false,
            active: v.at("active").as_bool() != Some(false),
        }
    }
}

/// One exchange: a small pool of connections for requests, and one for its live streams.
pub struct Venue {
    pub id: String,
    pub markets: BTreeMap<String, Market>,
    has: ccxt::value::Dict,
    template: Mutex<ccxt::Exchange>,
    idle: Mutex<Vec<Ex>>,
    slots: Semaphore,
    streams: Mutex<Vec<Arc<Stream>>>,
    wake: tokio::sync::Notify,
    pumping: AtomicBool,
}

impl Venue {
    pub fn has(&self, method: &str) -> bool {
        matches!(self.has.get(method), Some(Value::Bool(true)))
    }

    /// CCXT's methods need exclusive access, so parallel requests each get their own copy. Market data is shared between copies.
    pub async fn call(&self, method: &str, args: Vec<Value>) -> Result<J> {
        let _slot = self.slots.acquire().await?;
        let idle = self.idle.lock().unwrap().pop();
        let mut ex = match idle {
            Some(ex) => ex,
            None => {
                let mut ex = venue::create(&self.id, &BTreeMap::new(), false).await?;
                *ex.state_mut() = self.template.lock().unwrap().clone_self();
                ex
            }
        };
        let out = ex.call(method, args).await;
        self.idle.lock().unwrap().push(ex);
        Ok(J::from(&out?))
    }
}

pub struct Stream {
    pub spec: InputSpec,
    pub topic: String,
    value: Mutex<Option<Feed>>,
    error: Mutex<Option<String>>,
    updated: AtomicI64,
    last_read: AtomicI64,
    listeners: AtomicUsize,
    stopped: AtomicBool,
    failures: AtomicUsize,
    changed: broadcast::Sender<()>,
}

/// Keeps a stream open for as long as it is held.
pub struct Listener {
    pub stream: Arc<Stream>,
    pub changed: broadcast::Receiver<()>,
}
impl Listener {
    pub fn value(&self) -> Option<Feed> {
        self.stream.value.lock().unwrap().clone()
    }
    /// Waits for something new. False once the stream is gone.
    pub async fn changed(&mut self) -> bool {
        !matches!(self.changed.recv().await, Err(broadcast::error::RecvError::Closed))
    }
    pub fn error(&self) -> Option<String> {
        self.stream.error.lock().unwrap().clone()
    }
    /// Waits for the next change and returns the newest value.
    pub async fn next(&mut self) -> Option<Feed> {
        if let Err(broadcast::error::RecvError::Closed) = self.changed.recv().await {
            return None;
        }
        self.value()
    }
}
impl Drop for Listener {
    fn drop(&mut self) {
        self.stream.last_read.store(now(), Relaxed);
        self.stream.listeners.fetch_sub(1, Relaxed);
    }
}

pub fn topic(s: &InputSpec) -> String {
    let base = format!("{}|{}|{}", s.kind, s.exchange, s.symbol);
    if s.kind == Kind::Candles { format!("{base}|{}", s.timeframe.as_deref().unwrap_or("1m")) } else { base }
}

pub fn spec(kind: Kind, exchange: &str, symbol: &str) -> InputSpec {
    InputSpec { kind, exchange: exchange.into(), symbol: symbol.into(), ..Default::default() }
}

/// Prices for the offline tests.
pub struct Fixed {
    pub price: Mutex<f64>,
}

type Cached<T> = Mutex<HashMap<String, (i64, T)>>;

/// One public, keyless connection per exchange, shared by the interface, the strategies and the AI.
/// A stream opens when something first reads it and closes after nobody has read it for a while.
pub struct Markets {
    me: OnceLock<Weak<Markets>>,
    venues: Mutex<HashMap<String, Arc<OnceCell<Arc<Venue>>>>>,
    streams: Mutex<HashMap<String, Arc<Stream>>>,
    funding: Cached<Funding>,
    rates: Cached<f64>,
    pub fixed: Option<Fixed>,
}

impl Markets {
    pub fn new() -> Arc<Markets> {
        Self::build(None)
    }

    pub fn offline(price: f64) -> Arc<Markets> {
        Self::build(Some(Fixed { price: Mutex::new(price) }))
    }

    fn build(fixed: Option<Fixed>) -> Arc<Markets> {
        venue::quiet_panics();
        let m = Arc::new(Markets { me: OnceLock::new(), venues: Default::default(), streams: Default::default(), funding: Default::default(), rates: Default::default(), fixed });
        let weak = Arc::downgrade(&m);
        let _ = m.me.set(weak.clone());
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(15)).await;
                let Some(m) = weak.upgrade() else { return };
                m.sweep();
            }
        });
        m
    }

    fn arc(&self) -> Arc<Markets> {
        self.me.get().and_then(Weak::upgrade).expect("markets are still open")
    }

    pub async fn venue(&self, id: &str) -> Result<Arc<Venue>> {
        if self.fixed.is_some() {
            bail!("offline");
        }
        let cell = self.venues.lock().unwrap().entry(id.to_string()).or_default().clone();
        cell.get_or_try_init(|| async {
            let mut ex = venue::create(id, &BTreeMap::new(), false).await?;
            let mut markets = BTreeMap::new();
            if !venue::is_prediction(id) {
                ex.call("load_markets", vec![]).await?;
                if let Some(all) = ex.state().markets.as_ref() {
                    markets = all.iter().map(|(k, v)| (k.clone(), Market::read(v))).collect();
                }
            }
            Ok(Arc::new(Venue {
                id: id.into(),
                markets,
                has: ex.state().has.clone(),
                template: Mutex::new(ex.state().clone_self()),
                idle: Mutex::new(vec![ex]),
                slots: Semaphore::new(4),
                streams: Default::default(),
                wake: Default::default(),
                pumping: AtomicBool::new(false),
            }))
        })
        .await
        .cloned()
    }

    pub async fn market(&self, exchange: &str, symbol: &str) -> Result<Market> {
        if self.fixed.is_some() {
            let base = symbol.split('/').next().unwrap_or_default().to_string();
            let contract = symbol.contains(':');
            return Ok(Market { symbol: symbol.into(), base, quote: "USDT".into(), settle: "USDT".into(), contract, contract_size: 1.0, taker: 0.001, maker: 0.001, min_amount: Some(0.001), active: true, ..Default::default() });
        }
        if venue::is_prediction(exchange) {
            return Ok(Market { symbol: symbol.into(), base: symbol.into(), quote: "USDC".into(), kind: "spot".into(), contract_size: 1.0, prediction: true, active: true, ..Default::default() });
        }
        let v = self.venue(exchange).await?;
        v.markets.get(symbol).cloned().ok_or_else(|| anyhow!("{exchange} has no market \"{symbol}\". Use market_search to find the exact symbol."))
    }

    /// Latest value of a live feed. Waits for the first update.
    pub async fn read(&self, s: &InputSpec) -> Result<Feed> {
        if let Some(f) = &self.fixed {
            let p = *f.price.lock().unwrap();
            return Ok(match s.kind {
                Kind::Book => Feed::Book(Arc::new(Book { bids: vec![[p * 0.999, 1000.0]], asks: vec![[p, 1000.0]], time: now() })),
                Kind::Ticker => Feed::Ticker(Ticker { last: p, time: now(), ..Default::default() }),
                Kind::Candles => Feed::Candles(Arc::new((0..100).map(|i| [(now() - (100 - i) * 60_000) as f64, p, p, p, p, 1.0]).collect())),
                Kind::Funding => Feed::Funding(Funding::default()),
            });
        }
        let mut l = self.listen(s);
        if let Some(v) = l.value() {
            return Ok(v);
        }
        let start = now();
        loop {
            let _ = tokio::time::timeout(Duration::from_millis(250), l.changed.recv()).await;
            if let Some(v) = l.value() {
                return Ok(v);
            }
            let error = l.stream.error.lock().unwrap().clone();
            let waited = now() - start;
            if waited > 25_000 || (error.is_some() && waited > 10_000) {
                return Err(anyhow!(error.unwrap_or_else(|| format!("No {} from {} for {} within 25 s", s.kind, s.exchange, s.symbol))));
            }
        }
    }

    pub async fn book(&self, exchange: &str, symbol: &str) -> Result<Arc<Book>> {
        match self.read(&spec(Kind::Book, exchange, symbol)).await? {
            Feed::Book(b) => Ok(b),
            _ => bail!("not a book"),
        }
    }

    /// Age matters more than presence: a frozen feed must not look like a quiet market.
    pub fn age(&self, s: &InputSpec) -> i64 {
        if self.fixed.is_some() {
            return 0;
        }
        let at = self.streams.lock().unwrap().get(&topic(s)).map(|s| s.updated.load(Relaxed)).unwrap_or(0);
        if at == 0 { i64::MAX } else { now() - at }
    }

    pub fn listen(&self, s: &InputSpec) -> Listener {
        let key = topic(s);
        let mut fresh = false;
        let stream = self.streams.lock().unwrap().entry(key.clone()).or_insert_with(|| {
            fresh = true;
            Arc::new(Stream {
                spec: s.clone(), topic: key, value: Default::default(), error: Default::default(), updated: AtomicI64::new(0), last_read: AtomicI64::new(now()), listeners: AtomicUsize::new(0),
                stopped: AtomicBool::new(false), failures: AtomicUsize::new(0), changed: broadcast::channel(4).0,
            })
        }).clone();
        stream.last_read.store(now(), Relaxed);
        stream.listeners.fetch_add(1, Relaxed);
        if fresh && self.fixed.is_none() {
            tokio::spawn(self.arc().run(stream.clone()));
        }
        Listener { changed: stream.changed.subscribe(), stream }
    }

    /// Opens a stream, then hands it to the exchange's pump or polls it.
    async fn run(self: Arc<Self>, s: Arc<Stream>) {
        let live = {
            let first = self.first(&s).await;
            match first {
                Ok(live) => live,
                Err(e) => {
                    s.fail(&e.to_string());
                    false
                }
            }
        };
        if live {
            return;
        }
        let me = Arc::downgrade(&self);
        drop(self);
        while !s.stopped.load(Relaxed) {
            let Some(m) = me.upgrade() else { return };
            let every = match m.poll(&s).await {
                Ok(()) => match s.spec.kind { Kind::Book => 1500, Kind::Ticker => 3000, Kind::Candles => 5000, Kind::Funding => 30_000 },
                Err(e) => {
                    s.fail(&e.to_string());
                    (500u64 << s.failures.load(Relaxed).min(6)).min(30_000)
                }
            };
            drop(m);
            tokio::time::sleep(Duration::from_millis(every)).await;
        }
    }

    /// Returns true when the exchange's live connection takes over.
    async fn first(self: &Arc<Self>, s: &Arc<Stream>) -> Result<bool> {
        let v = self.venue(&s.spec.exchange).await?;
        self.market(&s.spec.exchange, &s.spec.symbol).await?;
        if s.spec.kind == Kind::Candles {
            s.emit(Feed::Candles(Arc::new(self.fetch_candles(&v, &s.spec.symbol, s.timeframe(), None, 500).await?)));
        }
        Ok(self.go_live(&v, s))
    }

    fn go_live(self: &Arc<Self>, v: &Arc<Venue>, s: &Arc<Stream>) -> bool {
        let pro = crate::ids::PRO.contains(&v.id.as_str()) && !venue::is_prediction(&v.id);
        if !pro || s.spec.kind == Kind::Funding {
            return false;
        }
        v.streams.lock().unwrap().push(s.clone());
        v.wake.notify_one();
        if !v.pumping.swap(true, Relaxed) {
            tokio::spawn(pump(Arc::downgrade(self), v.clone()));
        }
        true
    }

    async fn poll(&self, s: &Arc<Stream>) -> Result<()> {
        let v = self.venue(&s.spec.exchange).await?;
        let symbol = Value::from(s.spec.symbol.as_str());
        let feed = match s.spec.kind {
            Kind::Book => book_of(v.call("fetch_order_book", vec![symbol]).await?),
            Kind::Ticker => ticker_of(&v.call("fetch_ticker", vec![symbol]).await?)?,
            Kind::Funding => Feed::Funding(self.funding_rate(&s.spec.exchange, &s.spec.symbol).await?),
            Kind::Candles => {
                let old = s.value.lock().unwrap().clone();
                let rows = self.fetch_candles(&v, &s.spec.symbol, s.timeframe(), None, if old.is_some() { 5 } else { 500 }).await?;
                Feed::Candles(Arc::new(match old {
                    Some(Feed::Candles(c)) => merge(&c, &rows),
                    _ => rows,
                }))
            }
        };
        s.emit(feed);
        Ok(())
    }

    fn sweep(&self) {
        self.streams.lock().unwrap().retain(|_, s| {
            let keep = s.listeners.load(Relaxed) > 0 || now() - s.last_read.load(Relaxed) < IDLE_MS;
            if !keep {
                s.stopped.store(true, Relaxed);
            }
            keep
        });
    }

    pub async fn funding_rate(&self, exchange: &str, symbol: &str) -> Result<Funding> {
        if self.fixed.is_some() {
            return Ok(Funding::default());
        }
        let key = format!("{exchange}|{symbol}");
        if let Some((at, f)) = self.funding.lock().unwrap().get(&key)
            && now() - at < 60_000
        {
            return Ok(f.clone());
        }
        let f = self.venue(exchange).await?.call("fetch_funding_rate", vec![symbol.into()]).await?;
        let rate = f["fundingRate"].as_f64().ok_or_else(|| anyhow!("{exchange} gave no funding rate for {symbol}"))?;
        let hours = f["interval"].as_str().and_then(|i| i.trim_end_matches(|c: char| !c.is_ascii_digit()).parse::<f64>().ok()).unwrap_or(8.0);
        let next = f["fundingTimestamp"].as_i64().or(f["nextFundingTimestamp"].as_i64());
        let value = Funding { rate, hours, annual_pct: rate * (24.0 / hours) * 365.0 * 100.0, next, mark: f["markPrice"].as_f64(), time: now() };
        self.funding.lock().unwrap().insert(key, (now(), value.clone()));
        Ok(value)
    }

    pub async fn tickers(&self, exchange: &str) -> Result<serde_json::Map<String, J>> {
        let v = self.venue(exchange).await?;
        match v.call("fetch_tickers", vec![]).await? {
            J::Object(o) => Ok(o),
            _ => bail!("{exchange} gave no tickers"),
        }
    }

    /// Value of one unit of an asset in dollars. Fails rather than guessing, because limits depend on it.
    pub async fn usd(&self, exchange: &str, asset: &str) -> Result<f64> {
        if STABLE.contains(&asset) {
            return Ok(1.0);
        }
        if let Some(f) = &self.fixed {
            return Ok(*f.price.lock().unwrap());
        }
        let key = format!("{exchange}|{asset}");
        if let Some((at, v)) = self.rates.lock().unwrap().get(&key)
            && now() - at < 30_000
        {
            return Ok(*v);
        }
        for id in [exchange, "okx", "kraken"] {
            let Ok(v) = self.venue(id).await else { continue };
            for quote in ["USDT", "USD", "USDC"] {
                let symbol = format!("{asset}/{quote}");
                if !v.markets.contains_key(&symbol) {
                    continue;
                }
                let Ok(t) = v.call("fetch_ticker", vec![symbol.into()]).await else { continue };
                if let Some(value) = ["last", "close", "bid"].iter().find_map(|k| t[*k].as_f64()).filter(|p| *p > 0.0) {
                    self.rates.lock().unwrap().insert(key, (now(), value));
                    return Ok(value);
                }
            }
        }
        bail!("Cannot value {asset} in dollars")
    }

    async fn fetch_candles(&self, v: &Venue, symbol: &str, timeframe: &str, since: Option<i64>, limit: i64) -> Result<Vec<Candle>> {
        let rows = v.call("fetch_ohlcv", vec![symbol.into(), timeframe.into(), Value::from(since), limit.into()]).await?;
        let mut out: Vec<Candle> = rows.as_array().map(|a| a.iter().filter_map(candle_of).collect()).unwrap_or_default();
        out.sort_by(|a, b| a[0].total_cmp(&b[0]));
        Ok(out)
    }

    pub async fn history(&self, exchange: &str, symbol: &str, timeframe: &str, from: i64, to: i64) -> Result<Vec<Candle>> {
        let v = self.venue(exchange).await?;
        self.market(exchange, symbol).await?;
        let step = step_ms(timeframe)?;
        let mut all: BTreeMap<i64, Candle> = BTreeMap::new();
        let mut since = from;
        for _ in 0..200 {
            if since >= to {
                break;
            }
            let rows = self.fetch_candles(&v, symbol, timeframe, Some(since), 300).await?;
            let mut last = None;
            for r in rows.into_iter().filter(|r| r[0] as i64 >= since && r[0] as i64 <= to) {
                last = Some(r[0] as i64);
                all.insert(r[0] as i64, r);
            }
            let Some(last) = last else { break };
            since = last + step;
        }
        // The last candle is still forming. A backtest must not see it.
        let closed = now() - step;
        Ok(all.into_iter().filter(|(t, _)| *t <= closed).map(|(_, c)| c).collect())
    }

    pub fn close(&self) {
        for s in self.streams.lock().unwrap().values() {
            s.stopped.store(true, Relaxed);
        }
    }
}

impl Stream {
    fn timeframe(&self) -> &str {
        self.spec.timeframe.as_deref().unwrap_or("1m")
    }
    fn emit(&self, feed: Feed) {
        *self.value.lock().unwrap() = Some(feed);
        *self.error.lock().unwrap() = None;
        self.updated.store(now(), Relaxed);
        self.failures.store(0, Relaxed);
        let _ = self.changed.send(());
    }
    fn fail(&self, why: &str) {
        self.failures.fetch_add(1, Relaxed);
        *self.error.lock().unwrap() = Some(crate::types::cut(why, 300));
    }
    /// Asks the live connection for this stream's next update.
    async fn watch(&self, ex: &mut dyn DynExchange) -> Answer<()> {
        let feed = match self.spec.kind {
            Kind::Book => Feed::Book(Arc::new(live_book(ex.watch_book(&self.spec.symbol).await?))),
            Kind::Ticker => match live_ticker(ex.watch_ticker(&self.spec.symbol).await?) {
                Some(t) => Feed::Ticker(t),
                None => return Ok(()),
            },
            _ => {
                let rows: Vec<Candle> = ex.watch_candles(&self.spec.symbol, self.timeframe()).await?.into_iter().map(|r: OHLCV| r).collect();
                let old = self.value.lock().unwrap().clone();
                Feed::Candles(Arc::new(match old {
                    Some(Feed::Candles(c)) => merge(&c, &rows),
                    _ => rows,
                }))
            }
        };
        self.emit(feed);
        Ok(())
    }
}

/// All live streams of one exchange share one connection object, because in CCXT for Rust the call that waits is also the
/// call that reads the socket. The pump waits a moment on one stream at a time; frames for the others are kept meanwhile.
async fn pump(markets: Weak<Markets>, v: Arc<Venue>) {
    let mut started: std::collections::HashSet<String> = Default::default();
    let mut ex: Option<Ex> = None;
    let mut turn = 0usize;
    loop {
        if markets.strong_count() == 0 {
            return;
        }
        let list: Vec<Arc<Stream>> = {
            let mut all = v.streams.lock().unwrap();
            for s in all.iter().filter(|s| s.stopped.load(Relaxed)) {
                started.remove(&s.topic);
                if let Some(ex) = ex.as_mut() {
                    unwatch(ex.as_mut(), s);
                }
            }
            all.retain(|s| !s.stopped.load(Relaxed));
            all.clone()
        };
        if list.is_empty() {
            let _ = tokio::time::timeout(Duration::from_secs(30), v.wake.notified()).await;
            continue;
        }
        if ex.is_none() {
            match venue::create(&v.id, &BTreeMap::new(), true).await {
                Ok(mut fresh) => {
                    // Keep the live class's own endpoints and options; borrow only the market lists that were already loaded.
                    let from = v.template.lock().unwrap().clone_self();
                    let to = fresh.state_mut();
                    (to.markets, to.markets_by_id, to.symbols, to.ids) = (from.markets, from.markets_by_id, from.symbols, from.ids);
                    (to.currencies, to.currencies_by_id, to.codes) = (from.currencies, from.currencies_by_id, from.codes);
                    ex = Some(fresh);
                    started.clear();
                }
                Err(e) => {
                    list.iter().for_each(|s| s.fail(&e.to_string()));
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    continue;
                }
            }
        }
        let live = ex.as_mut().unwrap().as_mut();
        turn = turn.wrapping_add(1);
        let mut broken: Option<String> = None;
        let mut asleep = true;
        for (i, s) in list.iter().enumerate() {
            let first = !started.contains(&s.topic);
            // Cancelling the very first call could leave the connection half open, so it gets time to finish.
            let budget = if first { 20_000 } else if i == turn % list.len() { 100 } else { 0 };
            match tokio::time::timeout(Duration::from_millis(budget), s.watch(live)).await {
                Ok(Ok(())) => {
                    started.insert(s.topic.clone());
                    asleep = false;
                }
                Ok(Err(e)) if e.is("NetworkError") || e.is("RequestTimeout") || e.is("ExchangeNotAvailable") => {
                    s.fail(&e.to_string());
                    broken = Some(e.to_string());
                    break;
                }
                Ok(Err(e)) => {
                    s.fail(&e.to_string());
                    started.insert(s.topic.clone());
                    asleep = false;
                    if s.failures.load(Relaxed) >= 3 {
                        fall_back(&markets, &v, s);
                    }
                }
                Err(_) if first => {
                    s.fail("The exchange did not answer on its live connection");
                    fall_back(&markets, &v, s);
                }
                Err(_) => {}
            }
        }
        // One silent stream is a quiet market. All of them silent is a dead connection.
        let newest = list.iter().map(|s| s.updated.load(Relaxed)).max().unwrap_or(0);
        if broken.is_none() && list.iter().any(|s| s.spec.kind == Kind::Book) && newest > 0 && now() - newest > SILENT_MS {
            broken = Some("The live connection went silent".into());
        }
        if broken.is_some() {
            if let Some(old) = ex.take() {
                drop_sockets(old.as_ref());
            }
            for s in &list {
                if s.failures.load(Relaxed) >= 3 {
                    fall_back(&markets, &v, s);
                }
            }
            tokio::time::sleep(Duration::from_millis(1000)).await;
        } else if asleep && list.len() == 1 && list[0].failures.load(Relaxed) > 0 {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
}

/// After repeated socket failures, poll instead.
fn fall_back(markets: &Weak<Markets>, v: &Venue, s: &Arc<Stream>) {
    v.streams.lock().unwrap().retain(|x| !Arc::ptr_eq(x, s));
    let (me, s) = (markets.clone(), s.clone());
    tokio::spawn(async move {
        while !s.stopped.load(Relaxed) {
            let Some(m) = me.upgrade() else { return };
            let every = match m.poll(&s).await {
                Ok(()) => 2000,
                Err(e) => {
                    s.fail(&e.to_string());
                    10_000
                }
            };
            drop(m);
            tokio::time::sleep(Duration::from_millis(every)).await;
        }
    });
}

fn unwatch(_ex: &mut dyn DynExchange, _s: &Stream) {}

fn drop_sockets(ex: &dyn DynExchange) {
    if let Value::Dict(clients) = &ex.state().clients {
        for url in clients.keys() {
            ccxt_pro::pro::ws_client::drop_client(url);
        }
    }
}

pub fn step_ms(timeframe: &str) -> Result<i64> {
    let bad = || anyhow!("\"{timeframe}\" is not a timeframe. Examples: 1m, 15m, 1h, 4h, 1d.");
    let unit = timeframe.chars().last().ok_or_else(bad)?;
    let n: i64 = timeframe[..timeframe.len() - unit.len_utf8()].parse().map_err(|_| bad())?;
    let scale = match unit {
        's' => 1_000,
        'm' => 60_000,
        'h' => 3_600_000,
        'd' => 86_400_000,
        'w' => 604_800_000,
        'M' => 2_592_000_000,
        'y' => 31_536_000_000,
        _ => return Err(bad()),
    };
    if n > 0 { Ok(n * scale) } else { Err(bad()) }
}

fn candle_of(r: &J) -> Option<Candle> {
    let a = r.as_array()?;
    let mut c = [0.0; 6];
    for (i, slot) in c.iter_mut().enumerate() {
        *slot = a.get(i).and_then(J::as_f64).unwrap_or(0.0);
    }
    (c[0] > 0.0 && c[4] > 0.0).then_some(c)
}

fn merge(old: &[Candle], rows: &[Candle]) -> Vec<Candle> {
    let mut out = old.to_vec();
    for r in rows {
        match out.binary_search_by(|c| c[0].total_cmp(&r[0])) {
            Ok(i) => out[i] = *r,
            Err(i) => out.insert(i, *r),
        }
    }
    let extra = out.len().saturating_sub(1000);
    out.drain(..extra);
    out
}

fn live_book(b: OrderBook) -> Book {
    let top = |mut v: Vec<[f64; 2]>| {
        v.truncate(50);
        v.shrink_to_fit();
        v
    };
    Book { bids: top(b.bids), asks: top(b.asks), time: b.timestamp.unwrap_or_else(now) }
}

fn book_of(b: J) -> Feed {
    let side = |k: &str| b[k].as_array().map(|a| a.iter().take(50).filter_map(|l| Some([l.get(0)?.as_f64()?, l.get(1)?.as_f64()?])).collect()).unwrap_or_default();
    Feed::Book(Arc::new(Book { bids: side("bids"), asks: side("asks"), time: b["timestamp"].as_i64().unwrap_or_else(now) }))
}

fn live_ticker(t: CcxtTicker) -> Option<Ticker> {
    let last = t.last.or(t.close).or(t.bid)?;
    Some(Ticker { last, bid: t.bid, ask: t.ask, high: t.high, low: t.low, change_pct: t.percentage, volume_usd: t.quote_volume, time: t.timestamp.unwrap_or_else(now) })
}

fn ticker_of(t: &J) -> Result<Feed> {
    let f = |k: &str| t[k].as_f64();
    let last = f("last").or(f("close")).or(f("bid")).ok_or_else(|| anyhow!("No price in the ticker"))?;
    Ok(Feed::Ticker(Ticker { last, bid: f("bid"), ask: f("ask"), high: f("high"), low: f("low"), change_pct: f("percentage"), volume_usd: f("quoteVolume"), time: t["timestamp"].as_i64().unwrap_or_else(now) }))
}
