use crate::host::{Host, Part};
use crate::markets::{Candle, Market, Markets, step_ms};
use crate::orders::{By, Orders, Origin};
use crate::sandbox::{Sandbox, TickOutput, heavy};
use crate::store::{Store, uid};
use crate::types::*;
use anyhow::{Result, anyhow, bail};
use serde_json::{Value as J, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const MAX_FAILURES: u32 = 5;

type MetricRow = (i64, BTreeMap<String, f64>);

/// Runs strategies between AI turns. The model writes and adjusts them, but it is not in the tick loop.
pub struct Strategies {
    views: Mutex<BTreeMap<String, StrategyView>>,
    history: Mutex<HashMap<String, Vec<MetricRow>>>,
    running: Mutex<HashMap<String, CancellationToken>>,
    store: Arc<Store>,
    markets: Arc<Markets>,
    orders: Arc<Orders>,
    host: Arc<dyn Host>,
}

fn number(v: &J) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))
}

pub fn text_of(v: &J) -> String {
    match v {
        J::String(s) => s.clone(),
        J::Null => String::new(),
        other => other.to_string(),
    }
}

fn intents_of(out: &TickOutput, name: &str) -> Vec<OrderIntent> {
    out.orders.iter().take(10).map(|o| OrderIntent {
        account: text_of(&o["account"]),
        symbol: text_of(&o["symbol"]),
        side: if o["side"] == "sell" { Side::Sell } else { Side::Buy },
        kind: if o["type"] == "limit" { OrderType::Limit } else { OrderType::Market },
        amount: number(&o["amount"]).unwrap_or(f64::NAN),
        price: number(&o["price"]),
        reduce_only: o["reduceOnly"] == true,
        post_only: o["postOnly"] == true,
        reason: cut(o["reason"].as_str().unwrap_or(name), 200),
    }).collect()
}

/// An order that says neither buy nor sell must not turn into a buy.
fn check_shape(out: &TickOutput) -> Result<()> {
    match out.orders.iter().find(|o| o["side"] != "buy" && o["side"] != "sell") {
        Some(o) => bail!("Order without a side: {}", cut(&o.to_string(), 200)),
        None => Ok(()),
    }
}

fn only_scalars(m: &Obj) -> Obj {
    m.iter().take(24).filter_map(|(k, v)| match v {
        J::Number(_) => Some((cut(k, 40), v.clone())),
        J::String(s) => Some((cut(k, 40), J::String(cut(s, 80)))),
        _ => None,
    }).collect()
}

impl Strategies {
    pub fn new(store: Arc<Store>, markets: Arc<Markets>, orders: Arc<Orders>, host: Arc<dyn Host>) -> Arc<Strategies> {
        let mut views = BTreeMap::new();
        for f in store.list("strategies").iter().filter(|f| f.ends_with(".json")) {
            let Some(mut v) = store.read::<StrategyView>(&format!("strategies/{f}")) else { continue };
            // Nothing resumes by itself after a restart: the market has moved and the user should choose.
            if v.status == Run::Running {
                (v.status, v.error) = (Run::Stopped, Some("Stopped because the app was closed".into()));
            }
            views.insert(v.id.clone(), v);
        }
        Arc::new(Strategies { views: Mutex::new(views), history: Default::default(), running: Default::default(), store, markets, orders, host })
    }

    pub fn all(&self) -> Vec<StrategyView> {
        self.views.lock().unwrap().values().cloned().collect()
    }

    pub fn get(&self, id: &str) -> Result<StrategyView> {
        let v = self.views.lock().unwrap();
        v.get(id).or_else(|| v.values().find(|s| s.name.eq_ignore_ascii_case(id))).cloned().ok_or_else(|| anyhow!("No strategy \"{id}\""))
    }

    pub fn history(&self, id: &str) -> Vec<MetricRow> {
        self.history.lock().unwrap().get(id).cloned().unwrap_or_default()
    }

    fn change(&self, id: &str, f: impl FnOnce(&mut StrategyView)) -> Option<StrategyView> {
        let mut v = self.views.lock().unwrap();
        let s = v.get_mut(id)?;
        f(s);
        Some(s.clone())
    }

    fn persist(&self, id: &str) {
        if let Some(v) = self.views.lock().unwrap().get(id) {
            self.store.write(&format!("strategies/{id}.json"), v);
        }
        self.host.changed(Part::Strategies);
    }

    /// Compile and try one tick before saving, so the author hears about mistakes straight away.
    /// Returns the strategy and the log of that first tick.
    pub async fn save(&self, id: Option<&str>, mut next: StrategyView) -> Result<(StrategyView, Vec<String>)> {
        let old = id.map(|id| self.get(id)).transpose()?;
        next.accounts = next.accounts.iter().map(|a| self.orders.config(a).map(|c| c.id)).collect::<Result<_>>()?;
        next.id = old.as_ref().map(|o| o.id.clone()).unwrap_or_else(|| uid("strat"));
        next.version = old.as_ref().map_or(0, |o| o.version) + 1;
        next.orders = old.as_ref().map_or(0, |o| o.orders);
        next.every_seconds = next.every_seconds.max(1.0);
        for (n, i) in next.inputs.iter().enumerate() {
            if next.inputs[..n].iter().any(|x| x.id == i.id) {
                bail!("Two inputs are called \"{}\"", i.id);
            }
            self.markets.market(&i.exchange, &i.symbol).await?;
        }
        let ctx = self.context(&next, false).await?;
        let trial = heavy(|| {
            let out = Sandbox::new(&next.code)?.tick(&ctx)?;
            check_shape(&out).map(|_| out)
        })?;
        self.stop(&next.id, Some("Stopped because its code changed"), false);
        next.metrics = only_scalars(&trial.metrics);
        self.views.lock().unwrap().insert(next.id.clone(), next.clone());
        self.persist(&next.id);
        Ok((next, trial.log))
    }

    async fn context(&self, s: &StrategyView, check_age: bool) -> Result<J> {
        let feeds = futures::future::try_join_all(s.inputs.iter().map(|i| async move {
            let feed = self.markets.read(i).await?;
            let age = self.markets.age(i);
            if check_age && i.kind != Kind::Candles && age > 60_000 {
                bail!("{} ({} on {}) has not updated for {} s", i.id, i.symbol, i.exchange, age / 1000);
            }
            Ok((i.id.clone(), feed.json(i.limit.unwrap_or(200))))
        })).await?;
        let mut accounts = Obj::new();
        for id in &s.accounts {
            let (c, view) = self.orders.view(id)?;
            let v = view.unwrap_or_default();
            accounts.insert(c.name.clone(), json!({
                "exchange": c.exchange,
                "equityUsd": v.equity_usd,
                "balances": v.balances.iter().map(|b| (b.asset.clone(), json!({ "free": b.free, "total": b.total }))).collect::<Obj>(),
                "positions": v.positions.iter().map(|p| (p.symbol.clone(), json!({ "amount": p.amount, "entry": p.entry, "mark": p.mark }))).collect::<Obj>(),
                "openOrders": v.open_orders.iter().map(|o| json!({ "id": o.id, "symbol": o.intent.symbol, "side": o.intent.side, "amount": o.intent.amount, "price": o.intent.price, "filled": o.filled })).collect::<Vec<_>>(),
            }));
        }
        Ok(json!({ "now": now(), "params": s.params, "data": feeds.into_iter().collect::<Obj>(), "accounts": accounts }))
    }

    pub fn start(self: &Arc<Self>, id: &str) -> Result<StrategyView> {
        let view = self.get(id)?;
        if self.running.lock().unwrap().contains_key(&view.id) {
            return Ok(view);
        }
        if self.host.halted().is_some() {
            bail!("Trading is halted. Only the user can resume it.");
        }
        let vm = Sandbox::new(&view.code)?;
        let saved: J = self.store.read(&format!("strategies/{}.state", view.id)).unwrap_or(J::Null);
        if saved["version"] == view.version {
            vm.set_state(&saved["state"])?;
        }
        let token = CancellationToken::new();
        self.running.lock().unwrap().insert(view.id.clone(), token.clone());
        let started = self.change(&view.id, |v| (v.status, v.error, v.started_at) = (Run::Running, None, Some(now())));
        self.persist(&view.id);
        let (me, id) = (self.clone(), view.id.clone());
        tokio::spawn(async move {
            let mut clock = tokio::time::interval(Duration::from_secs_f64(view.every_seconds));
            clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip); // a slow tick is skipped, never stacked
            let mut failures = 0;
            loop {
                tokio::select! { _ = token.cancelled() => return, _ = clock.tick() => {} }
                let result = tokio::select! { _ = token.cancelled() => return, r = me.tick(&id, &vm, &token) => r };
                if token.is_cancelled() {
                    return;
                }
                match result {
                    Ok(()) => {
                        failures = 0;
                        me.change(&id, |v| v.error = None);
                    }
                    Err(e) => {
                        failures += 1;
                        me.failed(&id, &cut(&e.to_string(), 400), failures);
                    }
                }
                me.host.changed(Part::Strategies);
            }
        });
        started.ok_or_else(|| anyhow!("The strategy was removed"))
    }

    fn failed(&self, id: &str, why: &str, failures: u32) {
        self.say(id, format!("Error: {why}"));
        let Some(v) = self.change(id, |v| v.error = Some(why.into())) else { return };
        if failures >= MAX_FAILURES {
            self.stop(id, Some(why), true);
            self.host.notice(Level::Critical, &format!("{} stopped", v.name), &format!("It failed {MAX_FAILURES} times in a row: {why}"), Some(&v.desk_id));
            self.host.wake(&v.desk_id, &format!("Strategy \"{}\" (id {id}) stopped after {MAX_FAILURES} errors in a row: {why}. Find the cause, fix it if it is in the code, and tell the user.", v.name), false);
        }
    }

    pub fn stop(&self, id: &str, why: Option<&str>, failed: bool) {
        let Some(token) = self.running.lock().unwrap().remove(id) else { return };
        token.cancel();
        self.change(id, |v| (v.status, v.error) = (if failed { Run::Error } else { Run::Stopped }, why.map(Into::into)));
        self.persist(id);
    }

    pub fn stop_all(&self, why: &str) {
        let ids: Vec<String> = self.running.lock().unwrap().keys().cloned().collect();
        ids.iter().for_each(|id| self.stop(id, Some(why), false));
    }

    pub fn remove(&self, id: &str) {
        self.stop(id, None, false);
        self.views.lock().unwrap().remove(id);
        self.store.remove(&format!("strategies/{id}.json"));
        self.store.remove(&format!("strategies/{id}.state"));
        self.host.changed(Part::Strategies);
    }

    /// Stops what used an account that is going away, and takes the account off its list.
    pub fn forget_account(&self, account: &str) {
        for s in self.all().into_iter().filter(|s| s.accounts.iter().any(|a| a == account)) {
            self.stop(&s.id, Some("Stopped because one of its accounts was removed"), false);
            self.change(&s.id, |v| v.accounts.retain(|a| a != account));
            self.persist(&s.id);
        }
    }

    fn say(&self, id: &str, text: String) {
        self.change(id, |v| {
            v.log.push(LogLine { time: now(), text });
            let extra = v.log.len().saturating_sub(200);
            v.log.drain(..extra);
        });
    }

    async fn tick(&self, id: &str, vm: &Sandbox, token: &CancellationToken) -> Result<()> {
        let view = self.get(id)?;
        let ctx = self.context(&view, true).await?;
        let out = heavy(|| vm.tick(&ctx))?;
        let time = now();
        let metrics = only_scalars(&out.metrics);
        let numbers: BTreeMap<String, f64> = metrics.iter().filter_map(|(k, v)| Some((k.clone(), v.as_f64()?))).collect();
        self.change(id, |v| (v.ticks, v.last_tick, v.metrics) = (v.ticks + 1, Some(time), metrics));
        out.log.iter().for_each(|l| self.say(id, l.clone()));
        if !numbers.is_empty() {
            let mut h = self.history.lock().unwrap();
            let rows = h.entry(id.into()).or_default();
            rows.push((time, numbers));
            if rows.len() > 5500 {
                rows.drain(..500);
            }
            drop(h);
            self.host.metric(id);
        }
        self.store.write(&format!("strategies/{id}.state"), &json!({ "version": view.version, "state": out.state }));
        check_shape(&out)?;
        for c in out.cancel.iter().take(20) {
            if let Err(e) = self.orders.cancel(&text_of(c)).await {
                self.say(id, format!("Cancel failed: {e}"));
            }
        }
        let intents = intents_of(&out, &view.name);
        for i in &intents {
            if !view.accounts.contains(&self.orders.config(&i.account)?.id) {
                bail!("Order for {}, which is not one of this strategy's accounts", i.account);
            }
        }
        if !intents.is_empty() {
            self.trade(&view, intents, token).await;
        }
        for a in out.alerts.iter().take(5) {
            let text = cut(a["text"].as_str().map(str::to_owned).unwrap_or_else(|| text_of(a)).as_str(), 500);
            let level = match a["level"].as_str() {
                Some("critical") => Level::Critical,
                Some("warn") => Level::Warn,
                _ => Level::Info,
            };
            self.host.notice(level, &view.name, &text, Some(&view.desk_id));
            if a["wake"] == true {
                self.host.wake(&view.desk_id, &format!("Strategy \"{}\" asked for you: {text}", view.name), false);
            }
        }
        Ok(())
    }

    async fn trade(&self, view: &StrategyView, intents: Vec<OrderIntent>, token: &CancellationToken) {
        let origin = Origin { kind: By::Strategy, label: view.name.clone(), desk_id: Some(view.desk_id.clone()), tainted: false };
        let results = match self.orders.submit(intents, origin).await {
            Ok(r) => r,
            Err(e) => return self.say(&view.id, format!("Order refused: {e}")), // a limit said no; the strategy itself is healthy
        };
        let ok = results.iter().filter(|r| r.status != OrderStatus::Rejected).count();
        self.change(&view.id, |v| v.orders += ok as u64);
        for r in &results {
            let at = r.average.map(|a| format!(" at {}", sig(a, 7))).unwrap_or_default();
            let why = r.error.as_ref().map(|e| format!(" ({e})")).unwrap_or_default();
            self.say(&view.id, format!("{} {} {}: {}{at}{why}", r.intent.side, sig(r.intent.amount, 6), r.intent.symbol, r.status));
        }
        if ok > 0 && ok < results.len() && !token.is_cancelled() {
            self.stop(&view.id, Some("Stopped: only part of a paired trade went through"), true);
            self.host.wake(&view.desk_id, &format!("Strategy \"{}\" was stopped because only some legs of a paired trade went through. Check the resulting position and tell the user what happened and what you suggest.", view.name), false);
        }
    }

    pub async fn backtest(&self, id: &str, days: f64, slippage_bps: f64) -> Result<BacktestResult> {
        let view = self.get(id)?;
        let driver = view.inputs.iter().find(|i| i.kind == Kind::Candles).or(view.inputs.first()).ok_or_else(|| anyhow!("The strategy has no inputs"))?;
        let timeframe = if driver.kind == Kind::Candles { driver.timeframe.clone().unwrap_or_else(|| "1m".into()) } else { "1m".into() };
        let to = now();
        let from = to - (days * 86_400_000.0) as i64;
        let series = futures::future::try_join_all(view.inputs.iter().filter(|i| i.kind != Kind::Funding).map(|i| {
            let tf = if i.kind == Kind::Candles { i.timeframe.clone().unwrap_or_else(|| "1m".into()) } else { timeframe.clone() };
            async move { Ok::<_, anyhow::Error>((i.id.clone(), self.markets.history(&i.exchange, &i.symbol, &tf, from, to).await?)) }
        })).await?;
        let mut fees = HashMap::new();
        for i in &view.inputs {
            let m: Market = self.markets.market(&i.exchange, &i.symbol).await?;
            fees.insert(format!("{}|{}", i.exchange, i.symbol), m.taker);
        }
        let accounts = view.accounts.iter().map(|a| self.orders.config(a).map(|c| (c.name, c.exchange))).collect::<Result<Vec<_>>>()?;
        let input = BacktestInput { code: view.code.clone(), inputs: view.inputs.clone(), driver: driver.id.clone(), series: series.into_iter().collect(), params: view.params.clone(), timeframe, fees, slippage_bps, accounts };
        let mut result = tokio::task::spawn_blocking(move || run_backtest(&input)).await??;
        result.version = view.version;
        self.change(&view.id, |v| v.backtest = Some(result.clone()));
        self.persist(&view.id);
        Ok(result)
    }

    pub fn close(&self) {
        for (id, token) in self.running.lock().unwrap().drain() {
            token.cancel();
            // Saved as running, so the next start can say why it stopped.
            if let Some(v) = self.views.lock().unwrap().get(&id) {
                self.store.write(&format!("strategies/{id}.json"), v);
            }
        }
    }
}

pub struct BacktestInput {
    pub code: String,
    pub inputs: Vec<InputSpec>,
    pub driver: String,
    pub series: HashMap<String, Vec<Candle>>,
    pub params: Obj,
    pub timeframe: String,
    pub fees: HashMap<String, f64>,
    pub slippage_bps: f64,
    /// (name, exchange)
    pub accounts: Vec<(String, String)>,
}

#[derive(Clone, Default)]
struct Hold {
    amount: f64,
    entry: f64,
}
struct Resting {
    id: String,
    order: OrderIntent,
    price: f64,
}
struct Books {
    name: String,
    exchange: String,
    cash: f64,
    held: BTreeMap<String, Hold>,
    open: Vec<Resting>,
}
#[derive(Default)]
struct Tally {
    closed: Vec<(i64, f64)>,
    fees: Vec<(i64, f64)>,
}

impl Books {
    fn key(&self, symbol: &str) -> String {
        format!("{}|{symbol}", self.exchange)
    }

    fn fill(&mut self, o: &OrderIntent, price: f64, time: i64, fee_rate: f64, t: &mut Tally) {
        let (sign, perp) = (o.side.sign(), o.symbol.contains(':'));
        let h = self.held.entry(o.symbol.clone()).or_default();
        let mut amount = o.amount;
        if o.reduce_only || (!perp && o.side == Side::Sell) {
            amount = amount.min(if sign < 0.0 { h.amount.max(0.0) } else { (-h.amount).max(0.0) });
        }
        if !perp && o.side == Side::Buy {
            amount = amount.min(self.cash / (price * 1.002));
        }
        if amount > 0.0 {
            let fee = amount * price * fee_rate;
            let closing = if h.amount != 0.0 && h.amount.signum() != sign { h.amount.abs().min(amount) } else { 0.0 };
            let pnl = closing * (price - h.entry) * h.amount.signum();
            if closing > 0.0 {
                t.closed.push((time, pnl - fee));
            }
            let (before, opening) = (h.amount.abs() - closing, amount - closing);
            if opening > 0.0 {
                h.entry = if closing > 0.0 { price } else { (before * h.entry + opening * price) / (before + opening) };
            }
            h.amount += sign * amount;
            self.cash += if perp { pnl } else { -sign * amount * price } - fee;
            t.fees.push((time, fee));
        }
        if h.amount.abs() < 1e-12 {
            self.held.remove(&o.symbol);
        }
    }

    fn worth(&self, price: &HashMap<String, f64>) -> f64 {
        self.cash + self.held.iter().map(|(s, h)| {
            let p = price.get(&self.key(s)).copied().unwrap_or(h.entry);
            h.amount * if s.contains(':') { p - h.entry } else { p }
        }).sum::<f64>()
    }

    fn json(&self, price: &HashMap<String, f64>) -> J {
        let cash = json!({ "free": self.cash, "total": self.cash });
        let mut balances: Obj = ["USDT", "USDC", "USD"].iter().map(|c| (c.to_string(), cash.clone())).collect();
        let mut positions = Obj::new();
        for (s, h) in &self.held {
            if s.contains(':') {
                positions.insert(s.clone(), json!({ "amount": h.amount, "entry": h.entry, "mark": price.get(&self.key(s)) }));
            } else {
                balances.insert(s.split('/').next().unwrap_or(s).into(), json!({ "free": h.amount, "total": h.amount }));
            }
        }
        let open: Vec<J> = self.open.iter().map(|r| json!({ "id": r.id, "symbol": r.order.symbol, "side": r.order.side, "amount": r.order.amount, "price": r.price, "filled": 0 })).collect();
        json!({ "exchange": self.exchange, "equityUsd": self.worth(price), "balances": balances, "positions": positions, "openOrders": open })
    }
}

/// Replays the same onTick the live runner uses. It sees only candles that have closed, and its orders fill at the
/// next candle's open plus slippage and fees, never at the price that triggered them.
pub fn run_backtest(b: &BacktestInput) -> Result<BacktestResult> {
    let step = step_ms(&b.timeframe)?;
    let driver = b.series.get(&b.driver).map(Vec::as_slice).unwrap_or_default();
    if driver.len() < 30 {
        bail!("Only {} closed candles came back for this period. Use a shorter timeframe or more days.", driver.len());
    }
    let mut warnings: Vec<String> = vec![];
    if b.inputs.iter().any(|i| matches!(i.kind, Kind::Ticker | Kind::Book)) {
        warnings.push("Order books and tickers were rebuilt from candle closes with a guessed spread, so spreads and arbitrage results here mean little. Paper trading is the real test for those.".into());
    }
    if b.inputs.iter().any(|i| i.kind == Kind::Funding) {
        warnings.push("Funding rates are not replayed and read as zero.".into());
    }
    if ((driver.len() as i64 * step) as f64) < 0.8 * (now() - driver[0][0] as i64) as f64 {
        warnings.push("The exchange returned gaps in this history.".into());
    }
    struct Line<'a> {
        key: String,
        rows: &'a [Candle],
        step: i64,
        closed: usize,
    }
    let width = |i: &InputSpec| if i.kind == Kind::Candles { step_ms(i.timeframe.as_deref().unwrap_or("1m")) } else { Ok(step) };
    let mut lines: Vec<Line> = vec![];
    let mut candles: Vec<(&InputSpec, Line)> = vec![];
    for i in &b.inputs {
        let Some(rows) = b.series.get(&i.id) else { continue };
        let key = format!("{}|{}", i.exchange, i.symbol);
        let make = |key: String| Ok::<_, anyhow::Error>(Line { key, rows, step: width(i)?, closed: 0 });
        lines.retain(|l| l.key != key);
        lines.push(make(key.clone())?);
        if i.kind == Kind::Candles {
            candles.push((i, make(key)?));
        }
    }
    let advance = |l: &mut Line, t: i64| {
        while l.closed < l.rows.len() && l.rows[l.closed][0] as i64 + l.step <= t {
            l.closed += 1;
        }
    };
    let mut books: Vec<Books> = b.accounts.iter().map(|(n, e)| Books { name: n.clone(), exchange: e.clone(), cash: 10_000.0, held: Default::default(), open: vec![] }).collect();
    let vm = Sandbox::new(&b.code)?;
    vm.load(&candles.iter().map(|(i, l)| (i.id.as_str(), i.limit.unwrap_or(200), l.rows)).collect::<Vec<_>>())?;
    let mut tally = Tally::default();
    let mut equity: Vec<(i64, f64)> = Vec::with_capacity(driver.len());
    let mut price: HashMap<String, f64> = HashMap::new();
    let mut queue: Vec<OrderIntent> = vec![];
    let mut next_id = 0;
    let fee = |key: &str| b.fees.get(key).copied().unwrap_or(0.001);
    for bar in driver {
        let time = bar[0] as i64 + step;
        for o in queue.drain(..) {
            let book = books.iter_mut().find(|x| x.name.eq_ignore_ascii_case(&o.account)).ok_or_else(|| anyhow!("Order for unknown account \"{}\"", o.account))?;
            let key = book.key(&o.symbol);
            let line = lines.iter().find(|l| l.key == key).ok_or_else(|| anyhow!("Order for {} on {}, which is not one of the inputs", o.symbol, book.exchange))?;
            let Some(own) = line.rows[line.closed.min(line.rows.len())..].iter().find(|r| r[0] >= bar[0]) else { continue };
            if o.kind == OrderType::Market {
                book.fill(&o, own[1] * (1.0 + o.side.sign() * b.slippage_bps / 10_000.0), own[0] as i64, fee(&key), &mut tally);
                continue;
            }
            let limit = o.price.ok_or_else(|| anyhow!("A limit order needs a price"))?;
            if if o.side == Side::Buy { limit >= own[1] } else { limit <= own[1] } {
                book.fill(&o, own[1], own[0] as i64, fee(&key), &mut tally);
            } else {
                next_id += 1;
                book.open.push(Resting { id: format!("bt_{next_id}"), price: limit, order: o });
            }
        }
        for l in &mut lines {
            advance(l, time);
            if l.closed > 0 {
                price.insert(l.key.clone(), l.rows[l.closed - 1][4]);
            }
        }
        for book in &mut books {
            for r in std::mem::take(&mut book.open) {
                let key = book.key(&r.order.symbol);
                let row = lines.iter().find(|l| l.key == key).and_then(|l| l.rows.get(l.closed.max(1) - 1));
                if row.is_some_and(|row| if r.order.side == Side::Buy { row[3] < r.price } else { row[2] > r.price }) {
                    book.fill(&r.order, r.price, time, fee(&key), &mut tally);
                } else {
                    book.open.push(r);
                }
            }
        }
        equity.push((time, books.iter().map(|x| x.worth(&price)).sum()));
        let mut upto = Obj::new();
        for (i, l) in &mut candles {
            advance(l, time);
            upto.insert(i.id.clone(), l.closed.into());
        }
        let mut data = Obj::new();
        for i in b.inputs.iter().filter(|i| i.kind != Kind::Candles) {
            let p = price.get(&format!("{}|{}", i.exchange, i.symbol)).copied().unwrap_or(0.0);
            data.insert(i.id.clone(), match i.kind {
                Kind::Funding => json!({ "rate": 0, "hours": 8, "annualPct": 0 }),
                Kind::Ticker => json!({ "last": p, "bid": p * 0.99995, "ask": p * 1.00005, "time": time }),
                _ => json!({ "bids": [[p * 0.99995, 1e9 / p]], "asks": [[p * 1.00005, 1e9 / p]], "time": time }),
            });
        }
        let accounts: Obj = books.iter().map(|x| (x.name.clone(), x.json(&price))).collect();
        let out = vm.replay(&json!({ "now": time, "params": b.params, "data": data, "accounts": accounts, "upto": upto }))?;
        check_shape(&out)?;
        for c in out.cancel.iter().map(text_of) {
            books.iter_mut().for_each(|x| x.open.retain(|r| r.id != c));
        }
        queue = intents_of(&out, "backtest");
        queue.retain(|o| o.amount > 0.0);
    }
    if !books.is_empty() && tally.closed.is_empty() {
        warnings.push("No position was closed in this period, so the win rate and profit factor say nothing yet.".into());
    }
    let n = equity.len();
    let every = (n / 400).max(1);
    Ok(BacktestResult {
        from: driver[0][0] as i64,
        to: driver[n - 1][0] as i64 + step,
        bars: n,
        timeframe: b.timeframe.clone(),
        full: stats(&equity, driver, &tally, step),
        out_of_sample: stats(&equity[n * 7 / 10..], &driver[n * 7 / 10..], &tally, step),
        equity: equity.iter().enumerate().filter(|(i, _)| i % every == 0 || *i == n - 1).map(|(_, e)| *e).collect(),
        warnings,
        version: 0,
    })
}

fn stats(part: &[(i64, f64)], bars: &[Candle], t: &Tally, step: i64) -> BacktestStats {
    let returns: Vec<f64> = part.windows(2).map(|w| w[1].1 / w[0].1 - 1.0).collect();
    let n = returns.len().max(1) as f64;
    let mean = returns.iter().sum::<f64>() / n;
    let sd = (returns.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / n).sqrt();
    let (mut peak, mut drawdown) = (f64::MIN, 0.0f64);
    for (_, v) in part {
        peak = peak.max(*v);
        drawdown = drawdown.max(1.0 - v / peak);
    }
    let (first, last) = (part[0], part[part.len() - 1]);
    let inside = |time: i64| time >= first.0 && time <= last.0;
    let closed: Vec<f64> = t.closed.iter().filter(|c| inside(c.0)).map(|c| c.1).collect();
    let wins: f64 = closed.iter().filter(|p| **p > 0.0).sum();
    let losses: f64 = -closed.iter().filter(|p| **p <= 0.0).sum::<f64>();
    BacktestStats {
        return_pct: (last.1 / first.1 - 1.0) * 100.0,
        hold_pct: (bars[bars.len() - 1][4] / bars[0][4] - 1.0) * 100.0,
        max_drawdown_pct: drawdown * 100.0,
        sharpe: if sd > 0.0 { mean / sd * (365.0 * 86_400_000.0 / step as f64).sqrt() } else { 0.0 },
        trades: closed.len(),
        win_rate_pct: if closed.is_empty() { 0.0 } else { closed.iter().filter(|p| **p > 0.0).count() as f64 / closed.len() as f64 * 100.0 },
        profit_factor: if losses > 0.0 { wins / losses } else if wins > 0.0 { 999.0 } else { 0.0 },
        fees_usd: t.fees.iter().filter(|f| inside(f.0)).map(|f| f.1).sum(),
    }
}
