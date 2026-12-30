use crate::markets::{Book, Market, Markets};
use crate::store::{Store, uid};
use crate::types::*;
use crate::venue::{self, Ex};
use anyhow::{Result, anyhow, bail};
use ccxt::Value;
use serde::{Deserialize, Serialize};
use serde_json::Value as J;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

#[derive(Clone, Debug, Default)]
pub struct Placed {
    pub exchange_id: String,
    pub status: OrderStatus,
    pub filled: f64,
    pub average: Option<f64>,
    pub fee_usd: f64,
}
#[derive(Clone, Debug, Default)]
pub struct OpenOrder {
    pub exchange_id: String,
    pub symbol: String,
    pub side: Side,
    pub amount: f64,
    pub filled: f64,
    pub price: Option<f64>,
    pub time: i64,
}
#[derive(Clone, Debug, Default)]
pub struct BrokerState {
    pub balances: Vec<Balance>,
    pub positions: Vec<Position>,
    pub open: Vec<OpenOrder>,
}

#[async_trait::async_trait]
pub trait Broker: Send + Sync {
    async fn place(&self, intent: &OrderIntent) -> Result<Placed>;
    async fn cancel(&self, id: &str, symbol: &str) -> Result<()>;
    async fn status(&self, id: &str, symbol: &str) -> Result<Placed>;
    async fn state(&self) -> Result<BrokerState>;
}

/// Walk the book for a size. Returns (filled, average): what would really fill, not the best price times the amount.
pub fn walk_book(levels: &[[f64; 2]], amount: f64, limit: Option<f64>, side: Side) -> (f64, f64) {
    let (mut left, mut cost) = (amount, 0.0);
    for [price, size] in levels {
        if limit.is_some_and(|l| if side == Side::Buy { *price > l } else { *price < l }) {
            break;
        }
        let take = left.min(*size);
        cost += take * price;
        left -= take;
        if left <= 1e-12 {
            break;
        }
    }
    let filled = amount - left.max(0.0);
    (filled, if filled > 0.0 { cost / filled } else { 0.0 })
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct PaperOrder {
    id: String,
    symbol: String,
    side: Side,
    amount: f64,
    filled: f64,
    cost: f64,
    price: f64,
    fee: f64,
    time: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    done: Option<OrderStatus>,
    reduce_only: bool,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Held {
    amount: f64,
    entry: f64,
    settle: String,
    contract_size: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_funding: Option<i64>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Ledger {
    cash: BTreeMap<String, f64>,
    positions: BTreeMap<String, Held>,
    orders: Vec<PaperOrder>,
}

/// What a fill needs to know, read before the ledger is locked.
struct Quote {
    market: Market,
    book: Arc<Book>,
    /// Dollars per unit of the currency that fees are paid in.
    unit: f64,
}

/// Simulated account on real prices. Market orders walk the live book and pay the exchange's taker fee.
/// Resting limit orders fill only once the market trades through them, which is the pessimistic reading.
pub struct PaperBroker {
    config: AccountConfig,
    markets: Arc<Markets>,
    store: Arc<Store>,
    data: Mutex<Ledger>,
}

impl PaperBroker {
    pub fn new(config: AccountConfig, markets: Arc<Markets>, store: Arc<Store>) -> Arc<Self> {
        let start = config.paper_start.clone().unwrap_or_else(|| BTreeMap::from([("USDT".into(), 10_000.0)]));
        let data = store.read(&format!("paper-{}.json", config.id)).unwrap_or(Ledger { cash: start, ..Default::default() });
        let me = Arc::new(PaperBroker { config, markets, store, data: Mutex::new(data) });
        tokio::spawn(settle_loop(Arc::downgrade(&me)));
        me
    }

    fn save(&self, d: &mut Ledger) {
        let done = d.orders.iter().filter(|o| o.done.is_some()).count();
        let mut drop = done.saturating_sub(300);
        d.orders.retain(|o| {
            let old = o.done.is_some() && drop > 0;
            drop -= old as usize;
            !old
        });
        self.store.write(&format!("paper-{}.json", self.config.id), d);
    }

    async fn quote(&self, symbol: &str) -> Result<Quote> {
        let ex = &self.config.exchange;
        let market = self.markets.market(ex, symbol).await?;
        let book = self.markets.book(ex, symbol).await?;
        let unit = self.markets.usd(ex, if market.contract { &market.settle } else { &market.quote }).await?;
        Ok(Quote { market, book, unit })
    }

    fn free(&self, d: &Ledger, asset: &str) -> f64 {
        let prediction = venue::is_prediction(&self.config.exchange);
        let locked: f64 = d.orders.iter().filter(|o| o.done.is_none() && (prediction || !o.symbol.contains(':'))).map(|o| {
            let (base, quote) = if prediction { (o.symbol.as_str(), "USDC") } else { o.symbol.split_once('/').unwrap_or((&o.symbol, "")) };
            match o.side {
                Side::Buy if quote == asset => (o.amount - o.filled) * o.price * 1.002,
                Side::Sell if base == asset => o.amount - o.filled,
                _ => 0.0,
            }
        }).sum();
        d.cash.get(asset).copied().unwrap_or(0.0) - locked
    }

    fn fill(d: &mut Ledger, i: usize, amount: f64, price: f64, maker: bool, q: &Quote) {
        let m = &q.market;
        let (side, symbol) = (d.orders[i].side, d.orders[i].symbol.clone());
        let size = if m.contract { m.contract_size } else { 1.0 };
        let fee = amount * price * size * if maker { m.maker } else { m.taker };
        let sign = side.sign();
        if m.contract {
            let p = d.positions.entry(symbol.clone()).or_insert_with(|| Held { settle: m.settle.clone(), contract_size: size, ..Default::default() });
            let closing = if p.amount != 0.0 && p.amount.signum() != sign { p.amount.abs().min(amount) } else { 0.0 };
            *d.cash.entry(p.settle.clone()).or_default() += closing * (price - p.entry) * p.amount.signum() * size - fee;
            let opening = amount - closing;
            let before = p.amount.abs() - closing;
            p.amount += sign * amount;
            if opening > 0.0 {
                p.entry = if closing > 0.0 { price } else { (before * p.entry + opening * price) / (before + opening) };
            }
            if p.amount.abs() < 1e-12 {
                d.positions.remove(&symbol);
            }
        } else {
            let held = d.cash.entry(m.base.clone()).or_default();
            *held += sign * amount;
            if held.abs() < 1e-12 {
                d.cash.remove(&m.base);
            }
            *d.cash.entry(m.quote.clone()).or_default() -= sign * amount * price + fee;
        }
        let o = &mut d.orders[i];
        o.filled += amount;
        o.cost += amount * price;
        o.fee += fee * q.unit;
        if o.filled >= o.amount - 1e-12 {
            o.done = Some(OrderStatus::Filled);
        }
    }

    /// Fill resting orders the market has traded through, and pay or charge funding on perpetuals.
    async fn settle(&self) {
        let (waiting, held): (Vec<String>, Vec<String>) = {
            let d = self.data.lock().unwrap();
            let mut s: Vec<String> = d.orders.iter().filter(|o| o.done.is_none()).map(|o| o.symbol.clone()).collect();
            s.sort();
            s.dedup();
            (s, d.positions.keys().cloned().collect())
        };
        let mut changed = false;
        for symbol in waiting {
            let Ok(q) = self.quote(&symbol).await else { continue };
            let mut d = self.data.lock().unwrap();
            for i in 0..d.orders.len() {
                let o = &d.orders[i];
                if o.done.is_some() || o.symbol != symbol {
                    continue;
                }
                let best = if o.side == Side::Buy { q.book.asks.first() } else { q.book.bids.first() };
                if !best.is_some_and(|b| if o.side == Side::Buy { b[0] < o.price } else { b[0] > o.price }) {
                    continue;
                }
                let can_reduce = d.positions.get(&symbol).is_some_and(|p| (o.side == Side::Sell) == (p.amount > 0.0));
                if o.reduce_only && !can_reduce {
                    d.orders[i].done = Some(OrderStatus::Canceled);
                } else {
                    let (left, price) = (o.amount - o.filled, o.price);
                    Self::fill(&mut d, i, left, price, true, &q);
                }
                changed = true;
            }
        }
        for symbol in held {
            let Ok(f) = self.markets.funding_rate(&self.config.exchange, &symbol).await else { continue };
            let Some(next) = f.next else { continue };
            let mut d = self.data.lock().unwrap();
            let Some(p) = d.positions.get_mut(&symbol) else { continue };
            let last = p.last_funding.replace(next);
            changed |= last != Some(next);
            if last.is_some_and(|l| next > l && now() >= l) {
                let (cost, settle) = (p.amount * f.mark.unwrap_or(p.entry) * p.contract_size * f.rate, p.settle.clone());
                *d.cash.entry(settle).or_default() -= cost;
            }
        }
        if changed {
            self.save(&mut self.data.lock().unwrap());
        }
    }
}

async fn settle_loop(me: Weak<PaperBroker>) {
    loop {
        tokio::time::sleep(Duration::from_secs(2)).await;
        match me.upgrade() {
            Some(b) => b.settle().await,
            None => return,
        }
    }
}

fn paper_view(o: &PaperOrder) -> Placed {
    Placed { exchange_id: o.id.clone(), status: o.done.unwrap_or(OrderStatus::Open), filled: o.filled, average: (o.filled > 0.0).then(|| o.cost / o.filled), fee_usd: o.fee }
}

#[async_trait::async_trait]
impl Broker for PaperBroker {
    async fn place(&self, intent: &OrderIntent) -> Result<Placed> {
        let OrderIntent { symbol, side, kind, price, .. } = intent;
        let side = *side;
        let q = self.quote(symbol).await?;
        let m = &q.market;
        let mut d = self.data.lock().unwrap();
        let mut amount = intent.amount;
        let position = d.positions.get(symbol).cloned();
        if intent.reduce_only && m.contract {
            let closable = position.as_ref().filter(|p| (side == Side::Sell) == (p.amount > 0.0)).map_or(0.0, |p| p.amount.abs());
            if closable == 0.0 {
                bail!("reduceOnly order, but there is no position to reduce");
            }
            amount = amount.min(closable);
        }
        let levels = if side == Side::Buy { &q.book.asks } else { &q.book.bids };
        let limit = if *kind == OrderType::Limit { Some(price.ok_or_else(|| anyhow!("A limit order needs a price"))?) } else { None };
        let (filled, average) = walk_book(levels, amount, limit, side);
        if intent.post_only && filled > 0.0 {
            bail!("postOnly order would have taken liquidity");
        }
        if limit.is_none() && filled < amount * 0.999 {
            bail!("The visible book only holds {filled} of {amount}");
        }
        let worst = limit.map_or(average, |l| l.max(average));
        if !m.contract {
            let (asset, need) = if side == Side::Buy { (&m.quote, amount * worst * (1.0 + m.taker)) } else { (&m.base, amount) };
            let free = self.free(&d, asset);
            if free + 1e-9 < need {
                bail!("Insufficient {asset}: need {}, free {}", sig(need, 6), sig(free, 6));
            }
        } else if !intent.reduce_only {
            // One-times margin: the simulator does not hand out leverage.
            let held: f64 = d.positions.values().map(|p| (p.amount * p.entry * p.contract_size).abs()).sum();
            let reducing = position.is_some_and(|p| p.amount.signum() != side.sign() && p.amount.abs() >= amount);
            let need = amount * worst * m.contract_size;
            if !reducing && d.cash.get(&m.settle).copied().unwrap_or(0.0) - held < need {
                bail!("Insufficient {} margin: need {need:.2}", m.settle);
            }
        }
        d.orders.push(PaperOrder { id: uid("paper"), symbol: symbol.clone(), side, amount, price: limit.unwrap_or(average), time: now(), reduce_only: intent.reduce_only, ..Default::default() });
        let i = d.orders.len() - 1;
        if filled > 0.0 {
            Self::fill(&mut d, i, filled, average, false, &q);
        }
        let placed = paper_view(&d.orders[i]);
        self.save(&mut d);
        Ok(placed)
    }

    async fn cancel(&self, id: &str, _symbol: &str) -> Result<()> {
        let mut d = self.data.lock().unwrap();
        d.orders.iter_mut().find(|o| o.id == id).ok_or_else(|| anyhow!("No such order"))?.done.get_or_insert(OrderStatus::Canceled);
        self.save(&mut d);
        Ok(())
    }

    async fn status(&self, id: &str, _symbol: &str) -> Result<Placed> {
        self.data.lock().unwrap().orders.iter().find(|o| o.id == id).map(paper_view).ok_or_else(|| anyhow!("No such order"))
    }

    async fn state(&self) -> Result<BrokerState> {
        let d = self.data.lock().unwrap().clone();
        let mut positions = vec![];
        for (symbol, p) in &d.positions {
            let book = self.markets.book(&self.config.exchange, symbol).await?;
            let mark = (book.bids.first().map_or(p.entry, |l| l[0]) + book.asks.first().map_or(p.entry, |l| l[0])) / 2.0;
            positions.push(Position { symbol: symbol.clone(), amount: p.amount, entry: p.entry, mark, unrealized_usd: p.amount * (mark - p.entry) * p.contract_size });
        }
        Ok(BrokerState {
            balances: d.cash.iter().filter(|(_, v)| v.abs() > 1e-12).map(|(a, v)| Balance { asset: a.clone(), total: *v, free: self.free(&d, a), usd: 0.0 }).collect(),
            positions,
            open: d.orders.iter().filter(|o| o.done.is_none()).map(|o| OpenOrder { exchange_id: o.id.clone(), symbol: o.symbol.clone(), side: o.side, amount: o.amount, filled: o.filled, price: Some(o.price), time: o.time }).collect(),
        })
    }
}

/// A real account: production, exchange testnet or exchange demo mode, through CCXT.
pub struct ExchangeBroker {
    config: AccountConfig,
    secrets: BTreeMap<String, String>,
    markets: Arc<Markets>,
    client: tokio::sync::Mutex<Option<Ex>>,
}

type Client<'a> = tokio::sync::MutexGuard<'a, Option<Ex>>;

fn params(pairs: &[(&str, bool)]) -> Value {
    let set: serde_json::Map<String, J> = pairs.iter().filter(|p| p.1).map(|p| (p.0.to_string(), J::Bool(true))).collect();
    Value::from(J::Object(set))
}

fn text(v: &J) -> String {
    v.as_str().map(str::to_owned).unwrap_or_else(|| if v.is_null() { String::new() } else { v.to_string() })
}

impl ExchangeBroker {
    pub fn new(config: AccountConfig, secrets: BTreeMap<String, String>, markets: Arc<Markets>) -> Arc<Self> {
        Arc::new(ExchangeBroker { config, secrets, markets, client: Default::default() })
    }

    async fn open(&self) -> Result<Ex> {
        let mut ex = venue::create(&self.config.exchange, &self.secrets, false).await?;
        match self.config.env {
            Env::Sandbox => ex.sandbox()?,
            Env::Demo => ex.demo()?,
            _ => {}
        }
        if !venue::is_prediction(&self.config.exchange) {
            ex.call("load_markets", vec![]).await?;
        }
        Ok(ex)
    }

    /// Requests on one account run one after another, which also keeps their signatures in order.
    async fn client(&self) -> Result<Client<'_>> {
        let mut guard = self.client.lock().await;
        if guard.is_none() {
            *guard = Some(self.open().await?);
        }
        Ok(guard)
    }

    /// The amount or price the exchange would accept, never rounded down to nothing.
    async fn exact(&self, ex: &mut Ex, method: &str, symbol: &str, v: f64) -> Result<f64> {
        let out = ex.call(method, vec![symbol.into(), v.into()]).await?;
        out.as_f64().filter(|v| *v > 0.0).ok_or_else(|| anyhow!("{} cannot take {v} for {symbol}", self.config.exchange))
    }

    async fn view(&self, o: &J) -> Placed {
        let status = match o["status"].as_str() {
            Some("closed") => OrderStatus::Filled,
            Some("canceled" | "expired") => OrderStatus::Canceled,
            Some("rejected") => OrderStatus::Rejected,
            _ => OrderStatus::Open,
        };
        let mut fees: Vec<J> = o["fees"].as_array().cloned().unwrap_or_default();
        if fees.is_empty() {
            fees.push(o["fee"].clone());
        }
        let mut fee_usd = 0.0;
        for f in fees {
            if let (Some(cost), Some(currency)) = (f["cost"].as_f64().filter(|c| *c != 0.0), f["currency"].as_str()) {
                fee_usd += cost * self.markets.usd(&self.config.exchange, currency).await.unwrap_or(0.0);
            }
        }
        Placed { exchange_id: text(&o["id"]), status, filled: o["filled"].as_f64().unwrap_or(0.0), average: o["average"].as_f64(), fee_usd }
    }

    async fn look_up(ex: &mut Ex, id: &str, symbol: &str) -> Result<J> {
        if venue::has(ex.as_ref(), "fetchOrder") {
            return Ok(J::from(&ex.call("fetch_order", vec![id.into(), symbol.into()]).await?));
        }
        let open = J::from(&ex.call("fetch_open_orders", vec![symbol.into()]).await?);
        if let Some(found) = open.as_array().and_then(|a| a.iter().find(|o| text(&o["id"]) == id)) {
            return Ok(found.clone());
        }
        let trades = J::from(&ex.call("fetch_my_trades", vec![symbol.into()]).await?);
        let mine: Vec<&J> = trades.as_array().map(|a| a.iter().filter(|t| text(&t["order"]) == id).collect()).unwrap_or_default();
        let filled: f64 = mine.iter().filter_map(|t| t["amount"].as_f64()).sum();
        let cost: f64 = mine.iter().filter_map(|t| Some(t["amount"].as_f64()? * t["price"].as_f64()?)).sum();
        let fees: Vec<&J> = mine.iter().map(|t| &t["fee"]).collect();
        Ok(serde_json::json!({ "id": id, "status": if filled > 0.0 { "closed" } else { "canceled" }, "filled": filled, "average": (filled > 0.0).then(|| cost / filled), "fees": fees }))
    }
}

#[async_trait::async_trait]
impl Broker for ExchangeBroker {
    async fn place(&self, i: &OrderIntent) -> Result<Placed> {
        let prediction = venue::is_prediction(&self.config.exchange);
        let raw = {
            let mut client = self.client().await?;
            let ex = client.as_mut().unwrap();
            let (mut amount, mut price) = (i.amount, i.price);
            if !prediction {
                amount = self.exact(ex, "amount_to_precision", &i.symbol, amount).await?;
                if let Some(p) = price {
                    price = Some(self.exact(ex, "price_to_precision", &i.symbol, p).await?);
                }
            }
            let extra = params(&[("reduceOnly", i.reduce_only && i.symbol.contains(':')), ("postOnly", i.post_only)]);
            let args = vec![i.symbol.as_str().into(), i.kind.to_string().into(), i.side.to_string().into(), amount.into(), price.into(), extra];
            let placed = J::from(&ex.call("create_order", args).await?);
            if placed["status"].is_string() && placed["filled"].is_number() {
                placed
            } else {
                Self::look_up(ex, &text(&placed["id"]), &i.symbol).await.unwrap_or(placed)
            }
        };
        Ok(self.view(&raw).await)
    }

    async fn cancel(&self, id: &str, symbol: &str) -> Result<()> {
        self.client().await?.as_mut().unwrap().call("cancel_order", vec![id.into(), symbol.into()]).await?;
        Ok(())
    }

    async fn status(&self, id: &str, symbol: &str) -> Result<Placed> {
        let raw = Self::look_up(self.client().await?.as_mut().unwrap(), id, symbol).await?;
        Ok(self.view(&raw).await)
    }

    async fn state(&self) -> Result<BrokerState> {
        let mut client = self.client().await?;
        let ex = client.as_mut().unwrap();
            let balance = J::from(&ex.call("fetch_balance", vec![]).await?);
            let positions = if venue::has(ex.as_ref(), "fetchPositions") { ex.call("fetch_positions", vec![]).await.map(|v| J::from(&v)).unwrap_or(J::Null) } else { J::Null };
            // Some exchanges only list open orders per market; orders placed here are tracked anyway.
            let open = if venue::has(ex.as_ref(), "fetchOpenOrders") {
                Arc::make_mut(&mut ex.state_mut().options).insert("warnOnFetchOpenOrdersWithoutSymbol".into(), false.into());
                ex.call("fetch_open_orders", vec![]).await.map(|v| J::from(&v)).unwrap_or(J::Null)
            } else {
                J::Null
            };
            let rows = |v: &J| v.as_array().cloned().unwrap_or_default();
            let symbol = |v: &J| v["symbol"].as_str().or(v["outcome"].as_str()).unwrap_or_default().to_string();
            Ok(BrokerState {
                balances: balance["total"].as_object().map(|t| t.iter().filter_map(|(asset, v)| {
                    let total = v.as_f64().filter(|v| *v > 0.0)?;
                    Some(Balance { asset: asset.clone(), total, free: balance["free"][asset].as_f64().unwrap_or(0.0), usd: 0.0 })
                }).collect()).unwrap_or_default(),
                positions: rows(&positions).iter().filter_map(|p| {
                    let n = p["contracts"].as_f64().filter(|n| *n != 0.0)?;
                    let entry = p["entryPrice"].as_f64().unwrap_or(0.0);
                    Some(Position { symbol: symbol(p), amount: if p["side"] == "short" { -n } else { n }, entry, mark: p["markPrice"].as_f64().unwrap_or(entry), unrealized_usd: p["unrealizedPnl"].as_f64().unwrap_or(0.0) })
                }).collect(),
                open: rows(&open).iter().map(|o| OpenOrder {
                    exchange_id: text(&o["id"]),
                    symbol: symbol(o),
                    side: if o["side"] == "sell" { Side::Sell } else { Side::Buy },
                    amount: o["amount"].as_f64().unwrap_or(0.0),
                    filled: o["filled"].as_f64().unwrap_or(0.0),
                    price: o["price"].as_f64(),
                    time: o["timestamp"].as_i64().unwrap_or_else(now),
                }).collect(),
            })
    }
}
