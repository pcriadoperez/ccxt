//! Panels the AI writes when no built-in widget fits. The code runs in the same sealed QuickJS as strategies and returns
//! a description of what to draw, so it can never reach the interface around it.
use crate::engine::Engine;
use crate::markets::{Listener, spec};
use crate::orders::Origin;
use crate::sandbox::{Vm, heavy};
use crate::scan;
use crate::strategies::text_of;
use crate::types::*;
use anyhow::{Result, bail};
use serde::Deserialize;
use serde_json::{Value as J, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Weak};
use std::time::Duration;
use tokio::sync::{mpsc, watch};

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Node {
    /// col, row, text, table, line, bar, button or input
    pub t: String,
    pub children: Vec<Node>,
    pub text: String,
    pub name: String,
    pub placeholder: String,
    pub size: Option<f32>,
    pub color: Option<String>,
    pub bold: bool,
    pub primary: bool,
    pub grow: bool,
    pub gap: Option<f32>,
    pub align: Option<String>,
    pub height: Option<f32>,
    pub share: f32,
    pub action: usize,
    pub heads: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
    pub series: Vec<Points>,
}
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Cell {
    pub text: String,
    pub color: Option<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Points {
    pub color: Option<String>,
    pub points: Vec<(f64, f64)>,
}

#[derive(Deserialize)]
struct Drawn {
    tree: Node,
    wants: Vec<String>,
    questions: Vec<Question>,
}
#[derive(Clone, Deserialize)]
struct Question {
    key: String,
    method: String,
    args: J,
}

pub struct Press {
    pub action: usize,
    /// What the user typed into the panel's inputs.
    pub values: BTreeMap<String, String>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PanelView {
    pub tree: Arc<Node>,
    pub error: Option<String>,
}
/// A panel on screen. It stops when this is dropped.
pub struct PanelRun {
    pub view: watch::Receiver<PanelView>,
    pub press: mpsc::UnboundedSender<Press>,
}

fn compile(code: &str) -> Result<Vm> {
    let vm = Vm::new(400, "panel.js")?;
    vm.eval(crate::sandbox::HELPERS, "helpers.js")?;
    vm.eval(code, "panel.js")?;
    vm.eval(include_str!("panel.js"), "driver.js")?;
    if vm.call("ok", "", None)? != "true" {
        bail!("The code must define function render(desk) {{ ... }}");
    }
    Ok(vm)
}

fn draw(vm: &Vm, feeds: &Obj, answers: &Obj) -> Result<Drawn> {
    let out = heavy(|| vm.call("render", &json!({ "feeds": feeds, "answers": answers }).to_string(), None))?;
    Ok(serde_json::from_str(&out)?)
}

/// Compiles the code and draws it once without data, so the author hears about mistakes straight away.
pub fn check(code: &str) -> Result<()> {
    draw(&compile(code)?, &Obj::new(), &Obj::new()).map(|_| ())
}

pub fn run(engine: &Arc<Engine>, desk: &str, code: String) -> PanelRun {
    let (show, view) = watch::channel(PanelView::default());
    let (press, pressed) = mpsc::unbounded_channel();
    tokio::spawn(live(Arc::downgrade(engine), desk.into(), code, show, pressed));
    PanelRun { view, press }
}

fn parse_topic(t: &str) -> Option<InputSpec> {
    let mut parts = t.splitn(3, '|');
    let kind = match parts.next()? {
        "ticker" => Kind::Ticker,
        "book" => Kind::Book,
        "candles" => Kind::Candles,
        _ => return None,
    };
    let (exchange, rest) = (parts.next()?, parts.next()?);
    let (symbol, timeframe) = if kind == Kind::Candles { rest.rsplit_once('|').map(|(s, t)| (s, Some(t.to_string())))? } else { (rest, None) };
    Some(InputSpec { timeframe, ..spec(kind, exchange, symbol) })
}

async fn live(engine: Weak<Engine>, desk: String, code: String, show: watch::Sender<PanelView>, mut pressed: mpsc::UnboundedReceiver<Press>) {
    let fail = |e: String| show.send_modify(|v| v.error = Some(e));
    let vm = match compile(&code) {
        Ok(vm) => vm,
        Err(e) => return fail(e.to_string()),
    };
    let mut listeners: HashMap<String, Listener> = HashMap::new();
    let mut answers = Obj::new();
    let mut asked: HashMap<String, i64> = HashMap::new();
    let (answer_in, mut answer_out) = mpsc::unbounded_channel::<(String, J)>();
    let mut clock = tokio::time::interval(Duration::from_millis(500));
    clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        let mut act = None;
        tokio::select! {
            _ = clock.tick() => {}
            p = pressed.recv() => match p { Some(p) => act = Some(p), None => return },
        }
        let Some(e) = engine.upgrade() else { return };
        if show.is_closed() {
            return;
        }
        if let Some(p) = act {
            match heavy(|| vm.call("act", &json!({ "action": p.action, "values": p.values }).to_string(), None)).and_then(|s| Ok(serde_json::from_str::<Vec<J>>(&s)?)) {
                Ok(orders) => orders.into_iter().take(1).for_each(|o| drop(tokio::spawn(order(e.clone(), desk.clone(), o)))),
                Err(why) => fail(why.to_string()),
            }
        }
        while let Ok((k, v)) = answer_out.try_recv() {
            answers.insert(k, v);
        }
        let feeds: Obj = listeners.iter().filter_map(|(k, l)| Some((k.clone(), l.value()?.json(300)))).collect();
        match draw(&vm, &feeds, &answers) {
            Ok(d) => {
                listeners.retain(|k, _| d.wants.contains(k));
                for t in d.wants.into_iter().take(24) {
                    if !listeners.contains_key(&t)
                        && let Some(s) = parse_topic(&t)
                    {
                        listeners.insert(t, e.markets.listen(&s));
                    }
                }
                for q in d.questions.into_iter().take(12) {
                    let every = if matches!(q.method.as_str(), "arbitrage" | "funding") { 5_000 } else { 1_000 };
                    if asked.get(&q.key).is_none_or(|t| now() - t > every) {
                        asked.insert(q.key.clone(), now());
                        let (e, send) = (e.clone(), answer_in.clone());
                        tokio::spawn(async move { send.send((q.key.clone(), answer(&e, &q).await)) });
                    }
                }
                let next = PanelView { tree: Arc::new(d.tree), error: None };
                show.send_if_modified(|v| std::mem::replace(v, next.clone()) != next);
            }
            Err(why) => fail(why.to_string()),
        }
    }
}

/// The only questions a panel can ask. Anything else, such as changing a limit or answering an approval, has no name here.
async fn answer(e: &Engine, q: &Question) -> J {
    let list = |k: &str| -> Vec<String> { q.args[k].as_array().into_iter().flatten().filter_map(|v| Some(v.as_str()?.to_string())).take(12).collect() };
    match q.method.as_str() {
        "arbitrage" => {
            let (symbols, exchanges) = (list("symbols"), list("exchanges"));
            json!(futures::future::join_all(symbols.iter().map(|s| scan::arbitrage(&e.markets, s, &exchanges, q.args["sizeUsd"].as_f64().unwrap_or(1000.0)))).await)
        }
        "funding" => json!(scan::funding(&e.markets, &list("exchanges"), &list("symbols")).await),
        "accounts" => json!(e.orders.views()),
        "orders" => json!(e.orders.recent(100)),
        "strategies" => json!(e.strategies.all().into_iter().map(|s| StrategyView { code: String::new(), log: vec![], ..s }).collect::<Vec<_>>()),
        "metricHistory" => json!(e.strategies.history(&text_of(&q.args))),
        _ => J::Null,
    }
}

/// An order from a panel always asks, because the AI wrote the button.
async fn order(e: Arc<Engine>, desk: String, o: J) {
    let number = |k: &str| o[k].as_f64().or_else(|| o[k].as_str()?.trim().parse().ok());
    let side = match o["side"].as_str() {
        Some("buy") => Side::Buy,
        Some("sell") => Side::Sell,
        _ => return e.notify(Level::Warn, "A panel's order was not sent", "It did not say whether to buy or sell.", Some(&desk)),
    };
    let intent = OrderIntent {
        account: text_of(&o["account"]),
        symbol: text_of(&o["symbol"]),
        side,
        kind: if o["type"] == "limit" { OrderType::Limit } else { OrderType::Market },
        amount: number("amount").unwrap_or(f64::NAN),
        price: number("price"),
        ..Default::default()
    };
    let card = Approval {
        kind: ApprovalKind::Order,
        desk_id: Some(desk.clone()),
        title: format!("A custom panel wants to {} {}", intent.side, intent.symbol),
        lines: vec![Line { label: intent.account.clone(), value: crate::orders::describe(&intent) }],
        ..Default::default()
    };
    if e.ask(card).await
        && let Err(why) = e.orders.submit(vec![intent], Origin::user("You, from a panel")).await
    {
        e.notify(Level::Warn, "A panel's order was not sent", &why.to_string(), Some(&desk));
    }
}
