use crate::brokers::*;
use crate::host::{Host, Part};
use crate::markets::{Markets, spec};
use crate::store::{Store, uid};
use crate::types::*;
use crate::venue;
use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use tokio::sync::OwnedMutexGuard;

const UNKNOWN: &str = "Outcome unknown.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum By { User, Agent, Strategy }

/// Where an order came from. The gate treats these differently, so callers must be honest about it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Origin {
    pub kind: By,
    pub label: String,
    pub desk_id: Option<String>,
    /// This desk has read text from outside (news, MCP). Its AI then never trades a live account without a click.
    pub tainted: bool,
}
impl Origin {
    pub fn user(label: &str) -> Self {
        Origin { kind: By::User, label: label.into(), desk_id: None, tainted: false }
    }
}

#[derive(Clone, Debug)]
pub struct Priced {
    pub value_usd: f64,
    pub estimate: f64,
    pub reducing: bool,
}
#[derive(Clone, Debug, Default)]
pub struct Used {
    pub today_usd: f64,
    pub loss_usd: f64,
    pub last_minute: usize,
}

pub fn symbol_allowed(limits: &Limits, symbol: &str) -> bool {
    let (base, rest) = symbol.split_once('/').unwrap_or((symbol, ""));
    let quote = rest.split(':').next().unwrap_or("");
    limits.allowed_symbols.is_empty() || limits.allowed_symbols.iter().any(|pattern| {
        let (b, q) = pattern.split_once('/').unwrap_or((pattern, "*"));
        pattern == symbol || (pattern.contains('*') && (b == "*" || b == base) && (q == "*" || q == quote))
    })
}

/// Pure check, so it can be tested without an exchange. The error is a sentence the AI and the user can both act on.
pub fn check_limits(l: &Limits, symbol: &str, order: &Priced, used: &Used) -> Result<()> {
    let value = order.value_usd;
    if !value.is_finite() || value <= 0.0 {
        bail!("Order value could not be worked out, so it was not sent.");
    }
    if !symbol_allowed(l, symbol) {
        bail!("{symbol} is not on this account's list of allowed markets.");
    }
    if value > l.max_order_usd {
        bail!("Order is ${value:.2}. This account allows ${:.2} per order.", l.max_order_usd);
    }
    if used.last_minute as f64 >= l.max_orders_per_minute {
        bail!("This account allows {} orders a minute.", l.max_orders_per_minute);
    }
    if order.reducing {
        return Ok(()); // getting out of a position is never blocked by the daily caps
    }
    if used.today_usd + value > l.max_daily_usd {
        bail!("This would bring today's trading to ${:.2}. The daily limit is ${:.2}.", used.today_usd + value, l.max_daily_usd);
    }
    if used.loss_usd >= l.max_daily_loss_usd {
        bail!("The account is down ${:.2} today, at or past its ${:.2} stop. Only orders that reduce a position are allowed.", used.loss_usd, l.max_daily_loss_usd);
    }
    Ok(())
}

pub struct Account {
    pub config: AccountConfig,
    pub broker: Arc<dyn Broker>,
    state: Option<BrokerState>,
    pub view: Option<AccountView>,
    error: Option<String>,
    gate: Arc<tokio::sync::Mutex<()>>,
}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
struct DayStart {
    day: i64,
    usd: f64,
}
#[derive(Clone)]
struct Hold {
    id: u64,
    account: String,
    usd: f64,
}

#[derive(Default)]
struct Inner {
    accounts: BTreeMap<String, Account>,
    /// Account ids in the order the user added them.
    order: Vec<String>,
    records: Vec<OrderRecord>,
    day_start: HashMap<String, DayStart>,
    pending: Vec<Hold>,
    next_hold: u64,
}

fn midnight() -> i64 {
    now() / 86_400_000 * 86_400_000
}

impl Inner {
    fn find(&self, wanted: &str) -> Result<&Account> {
        self.accounts.get(wanted).or_else(|| self.accounts.values().find(|a| a.config.name.eq_ignore_ascii_case(wanted))).ok_or_else(|| {
            let names: Vec<&str> = self.accounts.values().map(|a| a.config.name.as_str()).collect();
            anyhow!("No account \"{wanted}\". Accounts: {}", if names.is_empty() { "none".into() } else { names.join(", ") })
        })
    }

    fn used(&self, id: &str) -> Used {
        let start = midnight();
        let equity = self.accounts.get(id).and_then(|a| a.view.as_ref()).map_or(0.0, |v| v.equity_usd);
        let mut used = Used { loss_usd: (self.day_start.get(id).map_or(equity, |d| d.usd) - equity).max(0.0), ..Default::default() };
        for r in self.records.iter().filter(|r| r.intent.account == id && r.time >= start) {
            if r.status == OrderStatus::Rejected && !r.error.as_ref().is_some_and(|e| e.starts_with(UNKNOWN)) {
                continue;
            }
            // An unfilled canceled order did not use up the day's allowance.
            used.today_usd += if r.status == OrderStatus::Canceled { r.value_usd * (r.filled / r.intent.amount) } else { r.value_usd };
            used.last_minute += (r.time > now() - 60_000) as usize;
        }
        for h in self.pending.iter().filter(|h| h.account == id) {
            used.today_usd += h.usd;
            used.last_minute += 1;
        }
        used
    }
}

/// The only path from anything in the app to an exchange.
pub struct Orders {
    inner: Mutex<Inner>,
    store: Arc<Store>,
    markets: Arc<Markets>,
    host: Arc<dyn Host>,
    me: Weak<Orders>,
}

/// Releases what an order had reserved, also when its task is dropped half way.
struct Reserved<'a> {
    orders: &'a Orders,
    ids: Vec<u64>,
}
impl Reserved<'_> {
    fn clear(&mut self) {
        let ids = std::mem::take(&mut self.ids);
        self.orders.inner.lock().unwrap().pending.retain(|h| !ids.contains(&h.id));
    }
}
impl Drop for Reserved<'_> {
    fn drop(&mut self) {
        self.clear();
    }
}

struct Leg {
    intent: OrderIntent,
    priced: Priced,
}

impl Orders {
    pub fn new(store: Arc<Store>, markets: Arc<Markets>, host: Arc<dyn Host>) -> Arc<Orders> {
        let mut records: Vec<OrderRecord> = vec![];
        let mut at: HashMap<String, usize> = HashMap::new();
        for r in store.read_lines::<OrderRecord>("orders.jsonl", 4000) {
            match at.get(&r.id) {
                Some(i) => records[*i] = r,
                None => {
                    at.insert(r.id.clone(), records.len());
                    records.push(r);
                }
            }
        }
        let inner = Inner { records, day_start: store.read("day-start.json").unwrap_or_default(), ..Default::default() };
        let me = Arc::new_cyclic(|me| Orders { inner: Mutex::new(inner), store, markets, host, me: me.clone() });
        let weak = Arc::downgrade(&me);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(15)).await;
                let Some(o) = weak.upgrade() else { return };
                futures::future::join_all(o.ids().iter().map(|id| o.refresh(id))).await;
            }
        });
        me
    }

    pub fn ids(&self) -> Vec<String> {
        self.inner.lock().unwrap().order.clone()
    }

    pub fn set_account(&self, config: AccountConfig, secrets: BTreeMap<String, String>) {
        let broker: Arc<dyn Broker> = if config.env == Env::Paper {
            PaperBroker::new(config.clone(), self.markets.clone(), self.store.clone())
        } else {
            ExchangeBroker::new(config.clone(), secrets, self.markets.clone())
        };
        let id = config.id.clone();
        self.set_broker(config, broker);
        if let Some(me) = self.me.upgrade() {
            tokio::spawn(async move { me.refresh(&id).await });
        }
    }

    pub fn set_broker(&self, config: AccountConfig, broker: Arc<dyn Broker>) {
        let mut i = self.inner.lock().unwrap();
        let id = config.id.clone();
        if !i.order.contains(&id) {
            i.order.push(id.clone());
        }
        // The gate survives a change of keys, so an order in flight still holds the account.
        let gate = i.accounts.get(&id).map(|a| a.gate.clone()).unwrap_or_default();
        i.accounts.insert(id, Account { config, broker, state: None, view: None, error: None, gate });
    }

    pub fn update(&self, id: &str, name: &str, limits: &Limits) {
        if let Some(a) = self.inner.lock().unwrap().accounts.get_mut(id) {
            (a.config.name, a.config.limits) = (name.into(), limits.clone());
            if let Some(v) = a.view.as_mut() {
                (v.name, v.limits) = (name.into(), limits.clone());
            }
        }
        self.host.changed(Part::Accounts);
    }

    pub fn remove_account(&self, id: &str) {
        {
            let mut i = self.inner.lock().unwrap();
            i.accounts.remove(id);
            i.order.retain(|x| x != id);
        }
        self.host.changed(Part::Accounts);
    }

    pub fn config(&self, wanted: &str) -> Result<AccountConfig> {
        Ok(self.inner.lock().unwrap().find(wanted)?.config.clone())
    }

    pub fn view(&self, wanted: &str) -> Result<(AccountConfig, Option<AccountView>)> {
        let i = self.inner.lock().unwrap();
        let a = i.find(wanted)?;
        Ok((a.config.clone(), a.view.clone()))
    }

    async fn price(&self, config: &AccountConfig, o: &OrderIntent) -> Result<Priced> {
        let ex = &config.exchange;
        let symbol = &o.symbol;
        if !(o.amount > 0.0) || !o.amount.is_finite() {
            bail!("Amount must be a positive number.");
        }
        let limit = match o.kind {
            OrderType::Limit => Some(o.price.filter(|p| *p > 0.0 && p.is_finite()).ok_or_else(|| anyhow!("A limit order needs a price."))?),
            OrderType::Market => None,
        };
        let m = self.markets.market(ex, symbol).await?;
        let book = self.markets.book(ex, symbol).await?;
        let age = self.markets.age(&spec(Kind::Book, ex, symbol));
        if age > 60_000 {
            bail!("Prices for {symbol} are {} s old, so the order was not sent.", age / 1000);
        }
        let levels = if o.side == Side::Buy { &book.asks } else { &book.bids };
        let best = levels.first().map(|l| l[0]).filter(|p| *p > 0.0).ok_or_else(|| anyhow!("Nobody is quoting {symbol} right now."))?;
        let estimate = match limit {
            None => {
                let (filled, average) = walk_book(levels, o.amount, None, o.side);
                if filled < o.amount * 0.999 {
                    bail!("The visible book is too thin for a market order of {}. Use a limit order or a smaller size.", o.amount);
                }
                let slip = (average / best - 1.0).abs();
                if slip > 0.02 && !m.prediction {
                    bail!("A market order this size would slip {:.1}% through the book. Use a limit order or a smaller size.", slip * 100.0);
                }
                average
            }
            Some(p) => {
                let bad = if o.side == Side::Buy { p > best * 1.05 } else { p < best * 0.95 };
                if bad && !m.prediction {
                    bail!("Limit price {p} is more than 5% through the market ({best}). That looks like a typing mistake.");
                }
                p
            }
        };
        if let Some(min) = m.min_amount.filter(|min| o.amount < *min) {
            bail!("{symbol} on {ex} needs at least {min}.");
        }
        let unit = self.markets.usd(ex, if !m.contract { &m.quote } else if m.inverse { "USD" } else { &m.settle }).await?;
        let value_usd = o.amount * m.contract_size * if m.inverse { 1.0 } else { estimate } * unit;
        if let Some(min) = m.min_cost.filter(|min| !m.contract && o.amount * estimate < *min) {
            bail!("{symbol} on {ex} needs an order worth at least {min} {}.", m.quote);
        }
        let i = self.inner.lock().unwrap();
        let state = i.accounts.get(&config.id).and_then(|a| a.state.as_ref());
        let reducing = state.is_some_and(|s| {
            if m.contract {
                s.positions.iter().any(|p| p.symbol == *symbol && p.amount.signum() == -o.side.sign() && p.amount.abs() >= o.amount * 0.999)
            } else {
                o.side == Side::Sell && s.balances.iter().any(|b| b.asset == m.base && b.total >= o.amount * 0.999)
            }
        });
        Ok(Priced { value_usd, estimate, reducing })
    }

    fn check(&self, id: &str, o: &OrderIntent, priced: &Priced, origin: &Origin) -> Result<()> {
        if origin.kind != By::User
            && let Some(h) = self.host.halted()
        {
            bail!("Trading is halted ({}). Only the user can resume it.", h.reason);
        }
        let i = self.inner.lock().unwrap();
        let a = i.find(id)?;
        if a.config.env != Env::Paper && a.view.is_none() {
            let why = a.error.as_ref().map(|e| format!(" ({e})")).unwrap_or_default();
            bail!("{} has not reported a balance yet{why}, so its limits cannot be checked.", a.config.name);
        }
        check_limits(&a.config.limits, &o.symbol, priced, &i.used(id))
    }

    async fn check_all(&self, intents: &[OrderIntent], origin: &Origin, held: &mut Reserved<'_>) -> Result<Vec<Leg>> {
        held.clear();
        let mut legs = vec![];
        for o in intents {
            let config = self.config(&o.account)?;
            let priced = self.price(&config, o).await?;
            self.check(&o.account, o, &priced, origin)?;
            let mut i = self.inner.lock().unwrap();
            i.next_hold += 1;
            let id = i.next_hold;
            i.pending.push(Hold { id, account: o.account.clone(), usd: if priced.reducing { 0.0 } else { priced.value_usd } });
            held.ids.push(id);
            legs.push(Leg { intent: o.clone(), priced });
        }
        Ok(legs)
    }

    /// One submission at a time per account, otherwise two could each fit a limit that they break together.
    async fn lock(&self, ids: &[String]) -> Vec<OwnedMutexGuard<()>> {
        let gates: Vec<_> = {
            let i = self.inner.lock().unwrap();
            ids.iter().filter_map(|id| i.accounts.get(id).map(|a| a.gate.clone())).collect()
        };
        let mut out = vec![];
        for g in gates {
            out.push(g.lock_owned().await);
        }
        out
    }

    /// Orders that belong together (the two legs of an arbitrage) are checked as a set before any is sent,
    /// then sent at the same moment.
    pub async fn submit(self: &Arc<Self>, intents: Vec<OrderIntent>, origin: Origin) -> Result<Vec<OrderRecord>> {
        // On its own task: once orders are being sent, a caller that stops waiting must not cut the bookkeeping short.
        let me = self.clone();
        tokio::spawn(async move { me.submit_now(intents, origin).await }).await?
    }

    async fn submit_now(self: &Arc<Self>, mut intents: Vec<OrderIntent>, origin: Origin) -> Result<Vec<OrderRecord>> {
        if intents.is_empty() || intents.len() > 10 {
            bail!("Send between 1 and 10 orders at a time.");
        }
        let mut configs = vec![];
        for o in &mut intents {
            let c = self.config(&o.account)?;
            o.account = c.id.clone();
            configs.push(c);
        }
        let mut ids: Vec<String> = configs.iter().map(|c| c.id.clone()).collect();
        ids.sort();
        ids.dedup();
        let mut held = Reserved { orders: self, ids: vec![] };
        let result = async {
            let mut gates = self.lock(&ids).await;
            let mut legs = self.check_all(&intents, &origin, &mut held).await?;
            // Limits may have been changed since the configs were read, so read them again.
            let needs_click = origin.kind != By::User && ids.iter().filter_map(|id| self.config(id).ok()).any(|c| c.env != Env::Paper && (c.limits.mode == Mode::Ask || (origin.tainted && c.env == Env::Live)));
            if needs_click {
                // Do not hold the account while a person decides: their own orders must still get through.
                held.clear();
                drop(gates);
                if !self.host.approve(self.card(&legs, &configs, &origin)).await {
                    bail!("The user did not approve this order.");
                }
                gates = self.lock(&ids).await;
                legs = self.check_all(&intents, &origin, &mut held).await?; // the market, the limits or the halt switch may have moved while waiting
            }
            let results = futures::future::join_all(legs.iter().map(|l| self.send(l, &origin))).await;
            drop(gates);
            self.report_partial(&results, &origin);
            Ok(results)
        }
        .await;
        drop(held);
        for id in ids {
            let me = self.clone();
            tokio::spawn(async move { me.refresh(&id).await });
        }
        result
    }

    fn card(&self, legs: &[Leg], configs: &[AccountConfig], origin: &Origin) -> Approval {
        let word = |o: &OrderIntent| if o.side == Side::Buy { "Buy" } else { "Sell" };
        let why: Vec<&str> = legs.iter().map(|l| l.intent.reason.as_str()).filter(|r| !r.is_empty()).collect();
        Approval {
            kind: ApprovalKind::Order,
            desk_id: origin.desk_id.clone(),
            title: if let [l] = legs { format!("{} {}", word(&l.intent), l.intent.symbol) } else { format!("{} orders together", legs.len()) },
            why: (!why.is_empty()).then(|| why.join(" ")),
            lines: legs.iter().zip(configs).flat_map(|(l, c)| [
                Line { label: format!("{} ({})", c.name, c.env), value: describe(&l.intent) },
                Line { label: "Value".into(), value: format!("${:.2}, estimated price {}", l.priced.value_usd, sig(l.priced.estimate, 7)) },
            ]).collect(),
            ..Default::default()
        }
    }

    fn report_partial(&self, results: &[OrderRecord], origin: &Origin) {
        let (failed, through): (Vec<_>, Vec<_>) = results.iter().partition(|r| r.status == OrderStatus::Rejected);
        if failed.is_empty() || through.is_empty() {
            return;
        }
        let ok: Vec<String> = through.iter().map(|r| format!("{} {}/{} {} went through", r.intent.side, r.filled, r.intent.amount, r.intent.symbol)).collect();
        let bad: Vec<String> = failed.iter().map(|r| format!("{} {} failed: {}", r.intent.side, r.intent.symbol, r.error.as_deref().unwrap_or(""))).collect();
        self.host.notice(Level::Critical, "Only part of a paired trade went through", &format!("{}. {}. You are holding an unhedged position.", ok.join("; "), bad.join("; ")), origin.desk_id.as_deref());
    }

    async fn send(&self, leg: &Leg, origin: &Origin) -> OrderRecord {
        let o = &leg.intent;
        let mut record = OrderRecord { intent: o.clone(), id: uid("ord"), value_usd: leg.priced.value_usd, source: origin.label.clone(), time: now(), ..Default::default() };
        let account = {
            let i = self.inner.lock().unwrap();
            i.accounts.get(&o.account).map(|a| (a.broker.clone(), a.config.name.clone()))
        };
        // Journal before sending, so a crash in between still leaves a trace of what was attempted.
        let written = self.store.append("journal.jsonl", &json!({ "event": "send", "origin": origin, "order": record }));
        let outcome = match (account, written) {
            (None, _) => Err(anyhow!("The account was removed")),
            (_, Err(e)) => Err(anyhow!("The order was not sent, because it could not be written to the journal: {e}")),
            (Some((broker, name)), Ok(())) => broker.place(o).await.map_err(|e| {
                let kind = e.downcast_ref::<ccxt::ExchangeError>().map(|x| x.kind.as_str()).unwrap_or("");
                if !["RequestTimeout", "NetworkError", "ExchangeNotAvailable"].contains(&kind) {
                    return e;
                }
                // Never retry this: the exchange may have accepted the order before the connection dropped.
                self.host.notice(Level::Critical, "An order may or may not have gone through", &format!("{} {} {} on {name}. The connection failed before the exchange answered. Check open orders and positions there before trading again.", o.side, o.amount, o.symbol), origin.desk_id.as_deref());
                anyhow!("{UNKNOWN} {e}")
            }),
        };
        match outcome {
            Ok(p) => apply(&mut record, p),
            Err(e) => {
                record.status = OrderStatus::Rejected;
                record.error = Some(cut(&self.host.clean(&e.to_string()), 400));
            }
        }
        self.inner.lock().unwrap().records.push(record.clone());
        self.persist(&record);
        record
    }

    fn persist(&self, r: &OrderRecord) {
        for (file, line) in [("orders.jsonl", json!(r)), ("journal.jsonl", json!({ "event": "result", "time": now(), "order": r }))] {
            if let Err(e) = self.store.append(file, &line) {
                self.host.notice(Level::Critical, "An order could not be written to disk", &e.to_string(), None);
            }
        }
        self.host.changed(Part::Orders);
    }

    pub async fn cancel(self: &Arc<Self>, id: &str) -> Result<OrderRecord> {
        let (broker, mut record, known) = {
            let i = self.inner.lock().unwrap();
            let known = i.records.iter().find(|r| r.id == id || r.exchange_id.as_deref() == Some(id)).cloned();
            let is_known = known.is_some();
            let record = known.or_else(|| i.accounts.values().filter_map(|a| a.view.as_ref()).flat_map(|v| &v.open_orders).find(|o| o.id == id).cloned()).ok_or_else(|| anyhow!("No open order {id}"))?;
            (i.find(&record.intent.account)?.broker.clone(), record, is_known)
        };
        let exchange_id = record.exchange_id.clone().ok_or_else(|| anyhow!("That order never reached the exchange"))?;
        broker.cancel(&exchange_id, &record.intent.symbol).await?;
        match broker.status(&exchange_id, &record.intent.symbol).await {
            Ok(p) => apply(&mut record, p),
            Err(_) => record.status = OrderStatus::Canceled,
        }
        if known {
            self.replace(&record);
        }
        let (me, account) = (self.clone(), record.intent.account.clone());
        tokio::spawn(async move { me.refresh(&account).await });
        Ok(record)
    }

    fn replace(&self, record: &OrderRecord) {
        if let Some(r) = self.inner.lock().unwrap().records.iter_mut().find(|r| r.id == record.id) {
            *r = record.clone();
        }
        self.persist(record);
    }

    pub async fn cancel_all(self: &Arc<Self>) -> (usize, Vec<String>) {
        let results = futures::future::join_all(self.ids().into_iter().map(|id| async move {
            let (mut done, mut failed) = (0, vec![]);
            self.refresh(&id).await;
            let Some((name, error, broker, open)) = self.inner.lock().unwrap().accounts.get(&id).map(|a| {
                (a.config.name.clone(), a.error.clone(), a.broker.clone(), a.state.as_ref().map(|s| s.open.clone()).unwrap_or_default())
            }) else {
                return (done, failed);
            };
            failed.extend(error.map(|e| format!("{name}: {e}")));
            for o in open {
                match broker.cancel(&o.exchange_id, &o.symbol).await {
                    Ok(()) => done += 1,
                    Err(e) => failed.push(format!("{name} {} {}: {e}", o.symbol, o.exchange_id)),
                }
            }
            self.refresh(&id).await;
            (done, failed)
        })).await;
        results.into_iter().fold((0, vec![]), |(n, mut all), (done, failed)| {
            all.extend(failed);
            (n + done, all)
        })
    }

    pub async fn refresh(&self, id: &str) {
        let Some((config, broker, open)) = ({
            let i = self.inner.lock().unwrap();
            i.accounts.get(id).map(|a| (a.config.clone(), a.broker.clone(), i.records.iter().filter(|r| r.intent.account == id && r.status == OrderStatus::Open).cloned().collect::<Vec<_>>()))
        }) else {
            return;
        };
        for mut r in open {
            let Some(xid) = r.exchange_id.clone() else { continue };
            let Ok(p) = broker.status(&xid, &r.intent.symbol).await else { continue };
            if p.status != r.status || p.filled != r.filled {
                apply(&mut r, p);
                self.replace(&r);
                if r.status == OrderStatus::Filled {
                    self.host.notice(Level::Info, "Order filled", &format!("{} {} {} at {} on {}", r.intent.side, r.filled, r.intent.symbol, sig(r.average.unwrap_or(0.0), 7), config.name), None);
                }
            }
        }
        let result = self.read_state(&config, &*broker).await;
        let mut i = self.inner.lock().unwrap();
        // The account may have been removed or given new keys while we waited.
        if !i.accounts.get(id).is_some_and(|a| Arc::ptr_eq(&a.broker, &broker)) {
            return;
        }
        match result {
            Ok(mut state) => {
                let equity: f64 = state.balances.iter().map(|b| b.usd).sum::<f64>() + state.positions.iter().map(|p| p.unrealized_usd).sum::<f64>();
                let day = midnight();
                if i.day_start.get(id).map(|d| d.day) != Some(day) {
                    i.day_start.insert(id.into(), DayStart { day, usd: equity });
                    self.store.write("day-start.json", &i.day_start);
                }
                state.balances.sort_by(|a, b| b.usd.total_cmp(&a.usd));
                let mut view = AccountView {
                    id: id.into(),
                    name: config.name.clone(),
                    exchange: config.exchange.clone(),
                    env: config.env,
                    equity_usd: equity,
                    day_start_usd: i.day_start[id].usd,
                    balances: state.balances.iter().filter(|b| b.usd > 0.01 || ["USDT", "USDC", "USD"].contains(&b.asset.as_str())).cloned().collect(),
                    positions: state.positions.clone(),
                    open_orders: state.open.iter().map(|o| i.records.iter().find(|r| r.exchange_id.as_deref() == Some(&o.exchange_id)).cloned().unwrap_or_else(|| outside(id, o))).collect(),
                    ..Default::default()
                };
                let a = i.accounts.get_mut(id).unwrap();
                (view.name, view.limits) = (a.config.name.clone(), a.config.limits.clone());
                (a.state, a.view, a.error) = (Some(state), Some(view), None);
                let used = i.used(id).today_usd;
                if let Some(v) = i.accounts.get_mut(id).and_then(|a| a.view.as_mut()) {
                    v.used_today_usd = used;
                }
            }
            Err(e) => {
                let mut why = cut(&self.host.clean(&e.to_string()), 300);
                // OKX keeps its regions apart, so a good key looks missing when it is used on the wrong one.
                if config.exchange == "okx" && why.contains("50119") {
                    why = "OKX does not know this key. If the account is from Europe, add it as \"myokx\" instead. If it is from the US, add it as \"okxus\".".into();
                }
                i.accounts.get_mut(id).unwrap().error = Some(why);
            }
        }
        drop(i);
        self.host.changed(Part::Accounts);
    }

    async fn read_state(&self, c: &AccountConfig, broker: &dyn Broker) -> Result<BrokerState> {
        let mut state = broker.state().await?;
        for b in &mut state.balances {
            let each = if venue::is_prediction(&c.exchange) && b.asset != "USDC" {
                self.markets.book(&c.exchange, &b.asset).await.ok().and_then(|k| k.bids.first().map(|l| l[0])).unwrap_or(0.0)
            } else {
                self.markets.usd(&c.exchange, &b.asset).await.unwrap_or(0.0)
            };
            b.usd = each * b.total;
        }
        Ok(state)
    }

    pub fn views(&self) -> Vec<AccountView> {
        let i = self.inner.lock().unwrap();
        i.order.iter().filter_map(|id| i.accounts.get(id)).map(|a| {
            let c = &a.config;
            let empty = || AccountView { id: c.id.clone(), name: c.name.clone(), exchange: c.exchange.clone(), env: c.env, limits: c.limits.clone(), ..Default::default() };
            AccountView { error: a.error.clone(), ..a.view.clone().unwrap_or_else(empty) }
        }).collect()
    }

    pub fn recent(&self, n: usize) -> Vec<OrderRecord> {
        let i = self.inner.lock().unwrap();
        i.records[i.records.len().saturating_sub(n)..].to_vec()
    }
}

pub fn describe(o: &OrderIntent) -> String {
    let price = o.price.filter(|_| o.kind == OrderType::Limit).map(|p| format!("at {p}")).unwrap_or_else(|| "at market".into());
    format!("{} {} {} {price}", o.side, o.amount, o.symbol)
}

fn apply(r: &mut OrderRecord, p: Placed) {
    if !p.exchange_id.is_empty() {
        r.exchange_id = Some(p.exchange_id);
    }
    (r.status, r.filled, r.average, r.fee_usd) = (p.status, p.filled, p.average, p.fee_usd);
}

fn outside(account: &str, o: &OpenOrder) -> OrderRecord {
    OrderRecord {
        id: o.exchange_id.clone(),
        exchange_id: Some(o.exchange_id.clone()),
        intent: OrderIntent { account: account.into(), symbol: o.symbol.clone(), side: o.side, kind: OrderType::Limit, amount: o.amount, price: o.price, ..Default::default() },
        filled: o.filled,
        source: "outside this app".into(),
        time: o.time,
        ..Default::default()
    }
}
