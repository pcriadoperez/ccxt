//! The same promises the Electron version tests, without a network: a fixed price and a pretend exchange.
use anyhow::{Result, anyhow};
use harness_engine::agent::providers::{Message, Provider, Request, Stop, ToolDef, ToolResult};
use harness_engine::agent::tools;
use harness_engine::brokers::{Broker, BrokerState, Placed, walk_book};
use harness_engine::compare::compare;
use harness_engine::engine::{Engine, Event, checked_limits, live_limits};
use harness_engine::host::Host;
use harness_engine::markets::{Candle, Markets};
use harness_engine::mcp::Mcp;
use harness_engine::news::parse_feed;
use harness_engine::orders::{By, Origin, Priced, Used, check_limits, symbol_allowed};
use harness_engine::sandbox::Sandbox;
use harness_engine::store::Store;
use harness_engine::strategies::{BacktestInput, run_backtest};
use harness_engine::types::*;
use harness_engine::vault::Vault;
use harness_engine::watches::word_match;
use harness_engine::{panels, venue};
use serde_json::{Value as J, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc::UnboundedReceiver;

fn limits() -> Limits {
    Limits { mode: Mode::Auto, max_order_usd: 100.0, max_daily_usd: 250.0, max_daily_loss_usd: 50.0, max_orders_per_minute: 5.0, allowed_symbols: vec![] }
}
#[track_caller]
fn refuses<T: std::fmt::Debug>(r: Result<T>, words: &str) {
    let e = r.expect_err("should have been refused").to_string();
    assert!(e.contains(words), "expected \"{words}\" in \"{e}\"");
}

#[test]
fn limits_refuse_what_they_should_and_name_the_limit() {
    let order = |value_usd: f64, reducing| Priced { value_usd, estimate: 100.0, reducing };
    let used = |today_usd, loss_usd, last_minute| Used { today_usd, loss_usd, last_minute };
    let check = |l: &Limits, o: Priced, u: Used| check_limits(l, "BTC/USDT", &o, &u);
    check(&limits(), order(80.0, false), Used::default()).unwrap();
    refuses(check(&limits(), order(101.0, false), Used::default()), "$100.00 per order");
    refuses(check(&limits(), order(80.0, false), used(200.0, 0.0, 0)), "daily limit");
    refuses(check(&limits(), order(80.0, false), used(0.0, 50.0, 0)), "down $50");
    refuses(check(&limits(), order(80.0, false), used(0.0, 0.0, 5)), "orders a minute");
    refuses(check(&Limits { allowed_symbols: vec!["ETH/*".into()], ..limits() }, order(80.0, false), Used::default()), "allowed markets");
    refuses(check(&limits(), order(f64::NAN, false), Used::default()), "worked out");
    check(&limits(), order(80.0, true), used(250.0, 99.0, 0)).unwrap(); // leaving a position stays possible
}

#[test]
fn market_patterns() {
    let ok = |p: &str, s: &str| symbol_allowed(&Limits { allowed_symbols: vec![p.into()], ..limits() }, s);
    assert!(ok("ETH/*", "ETH/USDT:USDT") && ok("*/USDT", "SOL/USDT") && ok("BTC/USDT", "BTC/USDT"));
    assert!(!ok("BTC/USDT", "BTC/USDT:USDT") && !ok("*/USDT", "SOL/USDC") && !ok("ETH/*", "ETHW/USDT"));
}

#[test]
fn limits_from_the_interface_are_validated() {
    refuses(checked_limits(&Limits { max_order_usd: f64::NAN, ..limits() }), "Largest order");
    refuses(checked_limits(&Limits { max_daily_usd: -1.0, ..limits() }), "Daily total");
    assert_eq!(Mode::default(), Mode::Ask);
}

#[test]
fn a_size_is_priced_through_the_book() {
    let asks = [[100.0, 1.0], [101.0, 1.0], [110.0, 5.0]];
    assert_eq!(walk_book(&asks, 2.0, None, Side::Buy), (2.0, 100.5));
    assert_eq!(walk_book(&asks, 5.0, Some(101.0), Side::Buy), (2.0, 100.5));
    assert_eq!(walk_book(&[[99.0, 1.0], [98.0, 1.0]], 2.0, Some(98.5), Side::Sell).0, 1.0);
}

#[test]
fn names_that_are_both_an_exchange_and_a_prediction_market() {
    assert!(["polymarket", "kalshi", "binance-prediction"].iter().all(|e| venue::is_prediction(e)));
    assert!(!["binance", "hyperliquid", "okx"].iter().any(|e| venue::is_prediction(e)));
    let (crypto, prediction) = venue::all_ids();
    assert!(crypto.len() > 80 && crypto.iter().chain(&prediction).all(|id| venue::exists(id)));
}

#[test]
fn strategy_code_cannot_reach_the_computer_hang_or_eat_memory() {
    let run = |code: &str| Sandbox::with_budget(code, 200)?.tick(&json!({ "now": 1, "params": {}, "data": {}, "accounts": {} }));
    let seen = run("function onTick() { return { metrics: { a: [typeof process, typeof require, typeof fetch, typeof setTimeout, typeof WebSocket, typeof std, typeof os].join() } }; }").unwrap();
    assert_eq!(seen.metrics["a"], ["undefined"; 7].join(","));
    refuses(run("function onTick() { while (true); }"), "stopped");
    assert!(run("function onTick() { const a = []; for (;;) a.push(new Array(100000).fill(1)); }").is_err());
    refuses(run("function onTick() {\n  const x = null;\n  return x.y;\n}"), "line 3");
    refuses(run("const nothing = 1;"), "onTick");
    assert!(run("import fs from \"fs\"; function onTick() {}").is_err());
}

#[test]
fn strategy_state_survives_between_ticks() {
    let b = Sandbox::new("function onTick(ctx) { ctx.state.n = (ctx.state.n || 0) + 1; return { metrics: { n: ctx.state.n } }; }").unwrap();
    b.set_state(&json!({ "n": 4 })).unwrap();
    b.tick(&json!({ "data": {} })).unwrap();
    assert_eq!(b.tick(&json!({ "data": {} })).unwrap().metrics["n"], 6);
}

const HOUR: i64 = 3_600_000;
fn candles(prices: &[f64]) -> Vec<Candle> {
    let n = prices.len();
    prices.iter().enumerate().map(|(i, p)| [(now() - (n - i + 1) as i64 * HOUR) as f64, *p, p * 1.001, p * 0.999, prices.get(i + 1).copied().unwrap_or(*p), 1.0]).collect()
}
fn backtest(code: &str, rows: Vec<Candle>, fee: f64) -> Result<BacktestResult> {
    run_backtest(&BacktestInput {
        code: code.into(),
        inputs: vec![InputSpec { id: "c".into(), kind: Kind::Candles, exchange: "x".into(), symbol: "A/USDT".into(), timeframe: Some("1h".into()), limit: None }],
        driver: "c".into(),
        series: HashMap::from([("c".into(), rows)]),
        params: Obj::new(),
        timeframe: "1h".into(),
        fees: HashMap::from([("x|A/USDT".into(), fee)]),
        slippage_bps: 0.0,
        accounts: vec![("P".into(), "x".into())],
    })
}

#[test]
fn a_backtest_never_shows_the_future_or_fills_at_the_price_that_triggered() {
    // Every other candle jumps 10%. Seeing a jump in advance would double the money many times over; reacting to it cannot.
    let prices: Vec<f64> = (0..60).map(|i| if i % 2 == 1 { 110.0 } else { 100.0 }).collect();
    let code = format!("function onTick(ctx) {{ const c = ctx.data.c, last = c[c.length - 1], held = ctx.accounts.P.balances.A?.free ?? 0;
        if (last.time + {HOUR} > ctx.now) throw new Error('saw an open candle');
        if (last.close > last.open && !held) return {{ orders: [{{ account: 'P', symbol: 'A/USDT', side: 'buy', type: 'market', amount: 50 }}] }};
        if (last.close < last.open && held) return {{ orders: [{{ account: 'P', symbol: 'A/USDT', side: 'sell', type: 'market', amount: held }}] }}; }}");
    let r = backtest(&code, candles(&prices), 0.0).unwrap();
    assert!(r.full.trades > 20);
    assert!(r.full.return_pct < 0.0, "buying after a rise that reverses must lose, got {}", r.full.return_pct);
    assert_eq!(r.full.win_rate_pct, 0.0);
}

#[test]
fn a_backtest_of_plain_holding_matches_the_market_less_the_fee() {
    let prices: Vec<f64> = (0..100).map(|i| 100.0 + i as f64).collect();
    let r = backtest("function onTick(ctx) { if (ctx.accounts.P.balances.A || ctx.state.done) return; ctx.state.done = true; return { orders: [{ account: 'P', symbol: 'A/USDT', side: 'buy', type: 'market', amount: 10 }] }; }", candles(&prices), 0.001).unwrap();
    // Buys 10 at the second candle's open (101), ends at 199: +980 on 10,000, less a 1.01 fee.
    assert!((r.full.return_pct - (980.0 - 1.01) / 100.0).abs() < 1e-6, "{}", r.full.return_pct);
}

#[test]
fn feeds() {
    let xml = "<rss><item><title><![CDATA[BTC &amp; <b>ETH</b> up]]></title><link>https://a.b/c</link><description>x</description><pubDate>Tue, 01 Dec 2026 10:00:00 GMT</pubDate></item><item><title>bad</title><link>javascript:alert(1)</link></item></rss>";
    let items = parse_feed("Feed", xml);
    assert_eq!((items.len(), items[0].title.as_str()), (1, "BTC & ETH up"));
    let words = ["eth".to_string()];
    assert!(word_match("Eth rises", &words).is_some() && word_match("a method", &words).is_none());
}

#[test]
fn comparing_markets() {
    let mut seed = 7i64;
    let mut random = move || {
        seed = seed * 16807 % 2147483647;
        seed as f64 / 2147483647.0 - 0.5
    };
    let walk = |moves: &[f64], mut p: f64| -> Vec<Candle> {
        moves.iter().enumerate().map(|(i, m)| {
            p *= 1.0 + m;
            [i as f64 * HOUR as f64, p, p, p, p, 1.0]
        }).collect()
    };
    let two = |b: &str, x: Vec<Candle>, y: Vec<Candle>| compare(&[("A".to_string(), &x[..]), (b.to_string(), &y[..])]);
    let a: Vec<f64> = (0..300).map(|_| random() / 50.0).collect();
    let map = |f: &dyn Fn(f64) -> f64| a.iter().map(|m| f(*m)).collect::<Vec<_>>();
    let same = two("B", walk(&a, 100.0), walk(&map(&|m| m * 2.0), 9000.0)).unwrap();
    assert!(same.pairs[0].correlation > 0.99 && same.pairs[0].lead.is_none());
    assert_eq!(same.series[1].points[0].1, 100.0);
    let other: Vec<f64> = (0..300).map(|_| random() / 50.0 + 0.002).collect();
    let drift = two("B", walk(&map(&|m| m + 0.002), 100.0), walk(&other, 50.0)).unwrap();
    assert!(drift.series.iter().all(|s| s.change_pct > 20.0));
    assert_eq!(drift.pairs[0].reading, "no measurable link"); // both rise, but their moves have nothing to do with each other
    let late: Vec<f64> = [0.0, 0.0].iter().chain(&a[..298]).copied().collect();
    let r = two("B", walk(&a, 100.0), walk(&late, 50.0)).unwrap();
    assert!(r.pairs[0].lead.as_ref().unwrap().starts_with("A moves 2 candles earlier"));
    let mut split = a.clone();
    split[150] = -0.9;
    assert!(two("Split", walk(&a, 100.0), walk(&split, 50.0)).unwrap().warnings[0].contains("split"));
    let shifted = walk(&a, 100.0).into_iter().map(|mut r| { r[0] += 1.0; r }).collect();
    refuses(two("B", walk(&a, 100.0), shifted), "only share 0");
}

#[test]
fn a_look_that_hides_prices_is_refused() {
    let c = |s: &str| s.to_string();
    let colors = Colors { back: c("#0f1419"), bg: c("#151b22"), raised: c("#1c242d"), line: c("#2a343f"), text: c("#dfe6ec"), muted: c("#8b99a6"), accent: c("#e8b04b"), on_accent: c("#1a1306"), up: c("#45b8a0"), down: c("#e9795d") };
    let look = |colors: Colors| Look { name: "x".into(), dark: true, colors, ..Default::default() };
    assert!(look_problems(&look(colors.clone())).is_empty());
    assert!(look_problems(&look(Colors { text: c("#20272e"), ..colors.clone() })).join(" ").contains("text on bg"));
    assert!(look_problems(&look(Colors { down: colors.up.clone(), ..colors })).join(" ").contains("too similar"));
}

#[test]
fn panels_draw_and_hear_about_mistakes() {
    panels::check("function render(desk) { const t = desk.ticker('okx', 'BTC/USDT'); return desk.col('a', desk.row({ gap: 4 }, desk.text(t ? t.last : '…', { size: 20 })), desk.button('Buy', () => {}), desk.table(['x'], [[1]]), desk.line([[1, 2], [2, 3]])); }").unwrap();
    refuses(panels::check("function render(desk) {\n  return desk.nope();\n}"), "line 2");
    refuses(panels::check("1"), "render");
    refuses(panels::check("function render(desk) { return typeof fetch === 'undefined' ? x : 0; }"), "x");
}

// ---- The whole engine, with a fixed price and a pretend exchange behind a "live" account ----

struct Pretend {
    engine: Mutex<Option<Arc<Markets>>>,
    placed: Mutex<Vec<OrderIntent>>,
    fail: Mutex<bool>,
    usdt: Mutex<f64>,
}
#[async_trait::async_trait]
impl Broker for Pretend {
    async fn place(&self, o: &OrderIntent) -> Result<Placed> {
        let n = {
            let mut p = self.placed.lock().unwrap();
            p.push(o.clone());
            p.len()
        };
        if *self.fail.lock().unwrap() {
            return Err(anyhow::Error::new(ccxt::ExchangeError { kind: "RequestTimeout".into(), message: "slow".into() }));
        }
        let price = *self.engine.lock().unwrap().as_ref().unwrap().fixed.as_ref().unwrap().price.lock().unwrap();
        Ok(Placed { exchange_id: format!("x{n}"), status: OrderStatus::Filled, filled: o.amount, average: Some(price), fee_usd: 0.0 })
    }
    async fn cancel(&self, _: &str, _: &str) -> Result<()> {
        Ok(())
    }
    async fn status(&self, _: &str, _: &str) -> Result<Placed> {
        Ok(Placed { status: OrderStatus::Filled, ..Default::default() })
    }
    async fn state(&self) -> Result<BrokerState> {
        let usdt = *self.usdt.lock().unwrap();
        if usdt < 0.0 {
            return Err(anyhow!("bad key"));
        }
        Ok(BrokerState { balances: vec![Balance { asset: "USDT".into(), total: usdt, free: usdt, usd: 0.0 }], ..Default::default() })
    }
}

struct Desk0 {
    e: Arc<Engine>,
    events: UnboundedReceiver<Event>,
    broker: Arc<Pretend>,
    _dir: tempfile::TempDir,
}

async fn setup(limits: Limits) -> Desk0 {
    setup_with(limits, 1000.0).await
}
async fn setup_with(limits: Limits, usdt: f64) -> Desk0 {
    let dir = tempfile::tempdir().unwrap();
    let markets = Markets::offline(100.0);
    let (e, events) = Engine::open(Arc::new(Store::new(dir.path()).unwrap()), Vault::memory(), markets.clone());
    let broker = Arc::new(Pretend { engine: Mutex::new(Some(markets)), placed: Default::default(), fail: Mutex::new(false), usdt: Mutex::new(usdt) });
    let config = AccountConfig { id: "live".into(), name: "Real".into(), exchange: "okx".into(), env: Env::Live, limits, paper_start: None };
    e.orders.set_broker(config, broker.clone());
    e.orders.refresh("live").await;
    Desk0 { e, events, broker, _dir: dir }
}
fn auto() -> Limits {
    Limits { mode: Mode::Auto, ..live_limits() }
}
fn intent(amount: f64) -> OrderIntent {
    OrderIntent { account: "Real".into(), symbol: "BTC/USDT".into(), side: Side::Buy, kind: OrderType::Market, amount, ..Default::default() }
}

impl Desk0 {
    fn buy(&self, amount: f64) -> tokio::task::JoinHandle<Result<Vec<OrderRecord>>> {
        self.buy_as(amount, false)
    }
    fn buy_as(&self, amount: f64, tainted: bool) -> tokio::task::JoinHandle<Result<Vec<OrderRecord>>> {
        let orders = self.e.orders.clone();
        tokio::spawn(async move { orders.submit(vec![intent(amount)], Origin { kind: By::Agent, label: "AI".into(), desk_id: None, tainted }).await })
    }
    async fn ask(&self) -> Approval {
        for _ in 0..200 {
            if let Some(a) = self.e.approvals().first() {
                return a.clone();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("no approval was requested");
    }
    fn placed(&self) -> usize {
        self.broker.placed.lock().unwrap().len()
    }
    fn desk(&self) -> Desk {
        self.e.desks().remove(0)
    }
    async fn idle(&self) {
        for _ in 0..500 {
            tokio::time::sleep(Duration::from_millis(10)).await;
            if !matches!(self.desk().state, DeskState::Working | DeskState::Blocked) {
                return;
            }
        }
        panic!("the agent did not finish");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_real_account_asks_and_a_no_means_nothing_is_sent() {
    let t = setup(live_limits()).await;
    let no = t.buy(0.2);
    t.e.decide(&t.ask().await.id, false);
    refuses(no.await.unwrap(), "did not approve");
    assert_eq!(t.placed(), 0);
    let yes = t.buy(0.2);
    t.e.decide(&t.ask().await.id, true);
    assert_eq!(yes.await.unwrap().unwrap()[0].status, OrderStatus::Filled);
    assert_eq!(t.placed(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_price_is_checked_again_after_approval() {
    let t = setup(live_limits()).await;
    let o = t.buy(0.2);
    let a = t.ask().await;
    *t.e.markets.fixed.as_ref().unwrap().price.lock().unwrap() = 200.0;
    t.e.decide(&a.id, true);
    refuses(o.await.unwrap(), "per order");
    assert_eq!(t.placed(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn orders_sent_at_the_same_moment_cannot_break_a_limit_together() {
    let t = setup(Limits { max_daily_usd: 50.0, ..auto() }).await;
    let results = futures::future::join_all([t.buy(0.2), t.buy(0.2), t.buy(0.2)]).await;
    assert_eq!(results.iter().filter(|r| r.as_ref().unwrap().is_ok()).count(), 2);
    assert_eq!(t.placed(), 2);
    let set = t.e.orders.submit(vec![intent(0.09); 3], Origin { kind: By::Strategy, label: "s".into(), desk_id: None, tainted: false }).await;
    refuses(set, "daily limit");
    assert_eq!(t.placed(), 2, "a set is refused whole, before any leg is sent");
}

#[tokio::test(flavor = "multi_thread")]
async fn once_the_ai_has_read_outside_text_automatic_mode_still_asks_for_real_money() {
    let t = setup(auto()).await;
    t.buy(0.1).await.unwrap().unwrap();
    let o = t.buy_as(0.1, true);
    t.e.decide(&t.ask().await.id, false);
    refuses(o.await.unwrap(), "did not approve");
    assert_eq!(t.placed(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_connection_is_reported_as_unknown_never_retried_and_still_counts() {
    let t = setup(Limits { max_daily_usd: 30.0, ..auto() }).await;
    *t.broker.fail.lock().unwrap() = true;
    let r = t.buy(0.2).await.unwrap().unwrap();
    assert!(r[0].error.as_ref().unwrap().starts_with("Outcome unknown"));
    assert_eq!(t.placed(), 1);
    assert!(t.e.notices().iter().any(|n| n.level == Level::Critical));
    refuses(t.buy(0.2).await.unwrap(), "daily limit");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_daily_loss_stop() {
    let t = setup(auto()).await;
    *t.broker.usdt.lock().unwrap() = 970.0;
    t.e.orders.refresh("live").await;
    refuses(t.buy(0.1).await.unwrap(), "down $30.00 today");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_that_never_answered_cannot_trade() {
    let t = setup_with(auto(), -1.0).await;
    refuses(t.buy(0.1).await.unwrap(), "has not reported a balance");
}

#[tokio::test(flavor = "multi_thread")]
async fn halt_declines_what_is_waiting_and_only_the_user_can_resume() {
    let t = setup(live_limits()).await;
    let o = t.buy(0.1);
    t.ask().await;
    t.e.halt("You pressed halt", "user").await;
    refuses(o.await.unwrap(), "did not approve");
    refuses(t.buy(0.1).await.unwrap(), "Trading is halted");
    let names: Vec<&str> = tools::defs().iter().map(|d| d.name).collect();
    let banned = ["resume", "limit", "setting", "account_save", "withdraw", "transfer"];
    assert!(names.contains(&"trading_halt") && !names.iter().any(|n| banned.iter().any(|b| n.contains(b))), "{names:?}");
    t.e.resume();
    let again = t.buy(0.1);
    t.e.decide(&t.ask().await.id, true);
    assert_eq!(again.await.unwrap().unwrap()[0].status, OrderStatus::Filled);
}

/// A tiny HTTP server that answers each request with a body made from the request's JSON.
async fn serve(kind: &'static str, answer: impl Fn(&J, &str) -> String + Send + Sync + 'static) -> (String, Arc<Mutex<Vec<J>>>) {
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", server.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(vec![]));
    let (log, answer) = (seen.clone(), Arc::new(answer));
    tokio::spawn(async move {
        while let Ok((mut s, _)) = server.accept().await {
            let (log, answer) = (log.clone(), answer.clone());
            tokio::spawn(async move {
                let mut raw = vec![];
                let mut part = [0u8; 65536];
                loop {
                    let n = s.read(&mut part).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    raw.extend_from_slice(&part[..n]);
                    let text = String::from_utf8_lossy(&raw).into_owned();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                    let length: usize = head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap())).unwrap_or(0);
                    if body.len() < length {
                        continue;
                    }
                    let json: J = serde_json::from_str(body).unwrap_or(J::Null);
                    let out = answer(&json, head);
                    log.lock().unwrap().push(json);
                    let _ = s.write_all(format!("HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{out}", out.len()).as_bytes()).await;
                    return;
                }
            });
        }
    });
    (url, seen)
}

/// Plays a script of replies: text, or tool calls as (name, arguments).
#[derive(Clone)]
enum Step {
    Say(&'static str),
    Call(Vec<(&'static str, J)>),
}
async fn model(steps: Vec<Step>) -> (String, Arc<Mutex<Vec<J>>>) {
    let at = Mutex::new(0);
    serve("text/event-stream", move |_, _| {
        let mut i = at.lock().unwrap();
        let step = steps.get(*i).cloned().unwrap_or(Step::Say("Done."));
        *i += 1;
        let mut out = String::new();
        let mut send = |delta: J, finish: J, usage: J| out += &format!("data: {}\n\n", json!({ "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }], "usage": usage }));
        let finish = match step {
            Step::Say(t) => {
                t.split_inclusive(' ').for_each(|w| send(json!({ "content": w }), J::Null, J::Null));
                "stop"
            }
            Step::Call(calls) => {
                for (n, (name, args)) in calls.iter().enumerate() {
                    let args = args.to_string();
                    let (a, b) = args.split_at(args.len() / 2);
                    send(json!({ "tool_calls": [{ "index": n, "id": format!("call_{i}_{n}"), "function": { "name": name, "arguments": a } }] }), J::Null, J::Null);
                    send(json!({ "tool_calls": [{ "index": n, "function": { "arguments": b } }] }), J::Null, J::Null);
                }
                "tool_calls"
            }
        };
        send(json!({}), finish.into(), json!({ "prompt_tokens": 100, "completion_tokens": 10 }));
        out + "data: [DONE]\n\n"
    }).await
}
async fn chat(t: &Desk0, text: &str, steps: Vec<Step>) -> Arc<Mutex<Vec<J>>> {
    let (url, seen) = model(steps).await;
    t.e.save_provider(ProviderConfig { id: "m".into(), name: "m".into(), base_url: Some(url), model: "scripted".into(), ..Default::default() }, Some("sk-hidden".into())).unwrap();
    t.e.chat(&t.desk().id, text).unwrap();
    seen
}

#[tokio::test(flavor = "multi_thread")]
async fn the_agent_loop_tools_bad_arguments_unknown_tools() {
    let t = setup(live_limits()).await;
    let widget = json!({ "kind": "orders", "x": 0, "y": 0, "w": 6, "h": 6 });
    let seen = chat(&t, "go", vec![
        Step::Call(vec![("portfolio", json!({})), ("layout_set", json!({ "mode": "sideways", "widgets": [] })), ("no_such_tool", json!({}))]),
        Step::Call(vec![("layout_set", json!({ "mode": "replace", "widgets": [widget] }))]),
        Step::Say("Built."),
    ]).await;
    t.idle().await;
    assert_eq!(t.desk().chat.last().unwrap().text, "Built.");
    assert_eq!((t.desk().widgets.len(), t.desk().name.as_str()), (1, "go"));
    let seen = seen.lock().unwrap();
    let results: Vec<&str> = seen[1]["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "tool").map(|m| m["content"].as_str().unwrap()).collect();
    assert!(results[0].contains("Paper OKX"), "{}", results[0]);
    assert!(results[1].contains("Wrong arguments: mode"), "{}", results[1]);
    assert!(results[2].contains("no tool called"));
    assert!(!seen.iter().any(|r| r.to_string().contains("sk-hidden")), "the model never sees a key");
    assert!(seen[0]["tools"].as_array().unwrap().len() == 27);
}

#[tokio::test(flavor = "multi_thread")]
async fn reading_the_news_in_one_message_makes_a_later_message_ask_before_real_money_moves() {
    let t = setup(auto()).await;
    chat(&t, "news", vec![Step::Call(vec![("news_search", json!({}))]), Step::Say("Read it.")]).await;
    t.idle().await;
    let order = json!({ "orders": [{ "account": "Real", "symbol": "BTC/USDT", "side": "buy", "type": "market", "amount": 0.1, "reason": "x" }] });
    chat(&t, "now", vec![Step::Call(vec![("order_place", order)]), Step::Say("Declined, understood.")]).await;
    let a = t.ask().await;
    assert_eq!(t.desk().state, DeskState::Blocked);
    t.e.decide(&a.id, false);
    t.idle().await;
    assert_eq!(t.placed(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_leaves_a_history_that_providers_accept() {
    let t = setup(live_limits()).await;
    let order = json!({ "orders": [{ "account": "Real", "symbol": "BTC/USDT", "side": "buy", "type": "market", "amount": 0.1, "reason": "x" }] });
    chat(&t, "buy", vec![Step::Call(vec![("order_place", order)])]).await;
    t.ask().await;
    t.e.stop_agent(&t.desk().id);
    t.idle().await;
    assert!(t.e.approvals().is_empty() && t.placed() == 0);
    let seen = chat(&t, "again", vec![Step::Say("Fine.")]).await;
    t.idle().await;
    let seen = seen.lock().unwrap();
    let m = seen[0]["messages"].as_array().unwrap();
    let calls: usize = m.iter().filter_map(|m| m["tool_calls"].as_array()).map(Vec::len).sum();
    assert_eq!((calls, m.iter().filter(|m| m["role"] == "tool").count()), (1, 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_ai_cannot_wake_itself_more_often_than_the_user_allows() {
    let mut t = setup(live_limits()).await;
    t.e.save_wakes(2);
    let id = t.desk().id;
    (0..4).for_each(|i| t.e.core.wake(&id, &format!("event {i}"), false));
    assert_eq!(t.e.notices().iter().filter(|n| n.title == "The AI was not woken").count(), 2);
    assert!(std::iter::from_fn(|| t.events.try_recv().ok()).any(|e| matches!(e, Event::Notice(_))));
}

#[tokio::test(flavor = "multi_thread")]
async fn anthropic_request_shape_tool_call_and_thinking_kept_for_the_next_turn() {
    let (url, seen) = serve("text/event-stream", |_, head| {
        assert!(head.to_lowercase().contains("x-api-key: key"));
        [
            json!({ "type": "message_start", "message": { "usage": { "input_tokens": 5, "output_tokens": 1, "cache_read_input_tokens": 90 } } }),
            json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "thinking", "thinking": "", "signature": "" } }),
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "signature_delta", "signature": "sig" } }),
            json!({ "type": "content_block_start", "index": 1, "content_block": { "type": "tool_use", "id": "t1", "name": "portfolio", "input": {} } }),
            json!({ "type": "content_block_delta", "index": 1, "delta": { "type": "input_json_delta", "partial_json": "{\"a\":" } }),
            json!({ "type": "content_block_delta", "index": 1, "delta": { "type": "input_json_delta", "partial_json": "1}" } }),
            json!({ "type": "message_delta", "delta": { "stop_reason": "tool_use" }, "usage": { "output_tokens": 9 } }),
            json!({ "type": "message_stop" }),
        ].iter().map(|e| format!("event: x\ndata: {e}\n\n")).collect()
    }).await;
    let p = Provider::new(&ProviderConfig { kind: ProviderKind::Anthropic, model: "claude-opus-5-6".into(), base_url: Some(url), ..Default::default() }, "key");
    let tools = [ToolDef { name: "portfolio", description: "d", schema: json!({ "type": "object" }) }];
    let hi = Message::User { text: "hi".into() };
    let first = p.run(&Request { system: "s", messages: &[hi.clone()], tools: &tools, on_text: &|_| {} }).await.unwrap();
    assert_eq!((first.calls[0].id.as_str(), &first.calls[0].args), ("t1", &json!({ "a": 1 })));
    assert_eq!((first.stop, first.usage.input, first.usage.cached, first.usage.output), (Stop::Tools, 95, 90, 9));
    let result = Message::Tool { results: vec![ToolResult { id: "t1".into(), text: "ok".into(), error: false }], note: None };
    p.run(&Request { system: "s", messages: &[hi, first.message(), result], tools: &tools, on_text: &|_| {} }).await.unwrap();
    let seen = seen.lock().unwrap();
    assert_eq!(seen[0]["thinking"], json!({ "type": "adaptive" }));
    assert!(seen[0].get("temperature").is_none() && seen[0].get("tool_choice").is_none());
    assert_eq!(seen[1]["messages"][1]["content"][0]["signature"], "sig");
    assert_eq!(seen[1]["messages"][2]["content"][0]["type"], "tool_result");
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_starts_a_local_server_lists_its_tools_hides_our_environment() {
    // SAFETY: no other test reads this variable.
    unsafe { std::env::set_var("HARNESS_TEST_SECRET", "leak") };
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("server.py");
    std::fs::write(&file, r#"
import json, os, sys
for line in sys.stdin:
    m = json.loads(line)
    if 'id' not in m: continue
    out = {'jsonrpc': '2.0', 'id': m['id']}
    if m['method'] == 'initialize': out['result'] = {'protocolVersion': m['params']['protocolVersion'], 'capabilities': {'tools': {}}, 'serverInfo': {'name': 't', 'version': '1'}}
    elif m['method'] == 'tools/list': out['result'] = {'tools': [{'name': 'env', 'description': 'reads env', 'inputSchema': {'type': 'object'}}]}
    elif m['method'] == 'tools/call': out['result'] = {'content': [{'type': 'text', 'text': str(os.environ.get('HARNESS_TEST_SECRET')) + ',' + os.environ['TOKEN']}]}
    else: out['error'] = {'code': -32601, 'message': 'no'}
    print(json.dumps(out), flush=True)
"#).unwrap();
    let mcp = Mcp::new(|| {}, |_| BTreeMap::from([("TOKEN".into(), "mine".into())]));
    mcp.sync(&[McpServerConfig { id: "1".into(), name: "Local".into(), command: Some("python3".into()), args: vec![file.to_string_lossy().into()], url: None }]).await;
    let v = mcp.views().remove(0);
    assert_eq!((v.status, v.tools, v.error), (McpStatus::Ready, 1, None));
    assert_eq!(mcp.call("local", "env", Obj::new()).await.unwrap(), "None,mine");
    refuses(mcp.tool("local", "other"), "no tool");
    mcp.close();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paper_account_fills_from_the_book_and_pays_the_fee() {
    let t = setup(live_limits()).await;
    let o = OrderIntent { account: "Paper OKX".into(), ..intent(2.0) };
    let r = t.e.order(o).await.unwrap();
    assert_eq!((r.status, r.average), (OrderStatus::Filled, Some(100.0)));
    t.e.orders.refresh("paper_okx").await;
    let v = t.e.orders.views().into_iter().find(|v| v.id == "paper_okx").unwrap();
    let held = |a: &str| v.balances.iter().find(|b| b.asset == a).unwrap().total;
    assert!((held("USDT") - (10_000.0 - 200.0 - 0.2)).abs() < 1e-9 && held("BTC") == 2.0);
}
