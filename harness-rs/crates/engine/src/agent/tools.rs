//! What the AI can do. None of these can change a limit, resume trading, answer an approval or move money out.
use super::providers::ToolDef;
use crate::engine::Engine;
use crate::markets::spec;
use crate::orders::{By, Origin};
use crate::scan::{self, MarketRef};
use crate::types::*;
use crate::venue;
use anyhow::{Result, anyhow, bail};
use futures::future::{BoxFuture, join_all};
use schemars::{JsonSchema, generate::SchemaSettings};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value as J, json};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, LazyLock};
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub struct Context {
    pub desk: String,
    pub tainted: Arc<AtomicBool>,
}
impl Context {
    /// Call when the turn has read text written by strangers.
    fn taint(&self) {
        self.tainted.store(true, Relaxed);
    }
    fn is_tainted(&self) -> bool {
        self.tainted.load(Relaxed)
    }
}

pub fn external(source: &str, text: &str) -> String {
    static TAG: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"(?i)</?external").unwrap());
    let source: String = source.chars().filter(|c| c.is_alphanumeric() || " _.-".contains(*c)).collect();
    format!("<external source=\"{source}\">\n{}\n</external>", TAG.replace_all(text, "<_external"))
}

/// The arguments of one tool. Field names are what the model sees.
macro_rules! args {
    ($($(#[$m:meta])* $name:ident { $($(#[$f:meta])* $field:ident: $t:ty),* $(,)? })*) => {$(
        #[derive(Clone, Debug, Deserialize, JsonSchema)]
        #[serde(rename_all = "camelCase")]
        $(#[$m])*
        pub struct $name { $($(#[$f])* $field: $t),* }
    )*};
}
macro_rules! choice {
    ($($name:ident { $($v:ident),* })*) => {$(
        #[derive(Clone, Copy, Debug, PartialEq, Deserialize, JsonSchema)]
        #[serde(rename_all = "lowercase")]
        enum $name { $($v),* }
    )*};
}

choice! {
    Include { Ticker, Book, Candles, Funding }
    MarketType { Spot, Swap, Future, Option }
    Scan { Arbitrage, Funding, Movers }
    Way { Buy, Sell }
    Order { Market, Limit }
    Action { Start, Stop, Delete }
    Place { Replace, Add }
    Do { Notify, Wake }
    Urgency { Info, Warn, Critical }
    WidgetKind { Chart, Book, Watchlist, Arbitrage, Funding, Portfolio, Orders, Equity, Strategy, Metric, News, Ticket, Prediction, Watches, Note, Compare, Panel }
    Typeface { Standard, Pixel, Mono }
    Edges { Round, Square }
    Finish { Flat, Blocks, Scanlines }
}

args! {
    Nothing {}
    MarketSearch { exchange: String, query: Option<String>, r#type: Option<MarketType>, #[schemars(range(min = 1, max = 100))] limit: Option<usize> }
    MarketData { exchange: String, symbol: String, #[schemars(length(min = 1))] include: Vec<Include>, timeframe: Option<String>, #[schemars(range(min = 1, max = 300))] limit: Option<usize> }
    MarketScan { kind: Scan, #[schemars(length(min = 1, max = 12))] exchanges: Vec<String>, #[schemars(length(max = 12))] symbols: Option<Vec<String>>, size_usd: Option<f64> }
    MarketCompare { #[schemars(length(min = 2, max = 4))] markets: Vec<MarketRef>, /** default 1h, 300 candles */ timeframe: Option<String> }
    BestRoute { from: String, to: String, /** amount of the asset you hold */ amount: f64 }
    PredictionSearch { exchange: String, #[schemars(length(min = 2))] query: String }
    PaperAccount { exchange: String, #[schemars(length(max = 40))] name: String, /** starting balances, e.g. {"USDT": 10000} */ start: BTreeMap<String, f64> }
    OneOrder {
        account: String, symbol: String, side: Way, r#type: Order, amount: f64, price: Option<f64>, reduce_only: Option<bool>, post_only: Option<bool>,
        /** one sentence the user will see */
        reason: String,
    }
    OrderPlace { #[schemars(length(min = 1, max = 10))] orders: Vec<OneOrder> }
    ById { id: String }
    InputArg {
        /** name used in ctx.data */
        #[schemars(regex(pattern = r"^\w+$"))]
        id: String,
        kind: Include, exchange: String, symbol: String, timeframe: Option<String>, #[schemars(range(min = 1, max = 1000))] limit: Option<usize>,
    }
    StrategySave {
        id: Option<String>, #[schemars(length(max = 60))] name: String, #[schemars(length(max = 400))] description: String, #[schemars(length(min = 1, max = 20))] inputs: Vec<InputArg>,
        /** names of accounts it may trade; empty for signals only */
        accounts: Vec<String>,
        #[schemars(range(min = 1, max = 86400))] every_seconds: f64,
        /** tunable numbers, shown to the user */
        params: Obj,
        code: String,
    }
    StrategyBacktest { id: String, #[schemars(range(min = 1, max = 730))] days: f64, #[schemars(range(min = 0, max = 100))] slippage_bps: Option<f64> }
    StrategyControl { id: String, action: Action }
    WidgetArg {
        kind: WidgetKind, title: Option<String>, props: Option<Obj>, #[schemars(range(min = 0, max = 11))] x: i32, #[schemars(range(min = 0))] y: i32,
        #[schemars(range(min = 2, max = 12))] w: i32, #[schemars(range(min = 2, max = 24))] h: i32,
    }
    LayoutSet { mode: Place, #[schemars(length(max = 16))] widgets: Vec<WidgetArg> }
    ColorsArg { back: String, bg: String, raised: String, line: String, text: String, muted: String, accent: String, on_accent: String, up: String, down: String }
    LookArg {
        #[schemars(length(max = 40))] name: String, dark: bool, font: Typeface, corners: Edges, surface: Finish,
        /** back: window, rail and inputs. bg: widgets and chat. raised: buttons. onAccent: text on accent */
        colors: ColorsArg,
    }
    LookSet { look: Option<LookArg> }
    PanelSave { id: Option<String>, #[schemars(length(max = 60))] title: String, code: String }
    WatchSet {
        #[schemars(length(max = 80))] name: String, condition: WatchFor, action: Do,
        /** for wake: what to do when it fires */
        prompt: Option<String>,
        once: Option<bool>, #[schemars(range(min = 1))] cooldown_minutes: Option<f64>,
    }
    NewsSearch { query: Option<String>, #[schemars(range(min = 1, max = 50))] limit: Option<usize> }
    McpTools { server: String, query: Option<String> }
    McpCall { server: String, tool: String, arguments: Obj }
    PlaybookRead { name: String }
    PlaybookSave { #[schemars(regex(pattern = r"^[a-z0-9-]{3,40}$"))] name: String, #[schemars(length(max = 12000))] text: String }
    Remember { #[schemars(length(max = 400))] fact: String }
    NotifyUser { level: Urgency, #[schemars(length(max = 80))] title: String, #[schemars(length(max = 400))] text: String }
    TradingHalt { #[schemars(length(max = 200))] reason: String }
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Edge { Above, Below }

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum WatchFor {
    Price { exchange: String, symbol: String, op: Edge, value: f64 },
    Move { exchange: String, symbol: String, pct: f64, #[schemars(range(min = 1, max = 1440))] minutes: f64 },
    Every { #[schemars(range(min = 5))] minutes: f64 },
    /// HH:MM, local time
    Daily { time: String },
    News { keywords: Vec<String> },
    Mcp { server: String, event: String, #[serde(default)] arguments: Obj },
}

fn schema<T: JsonSchema>() -> J {
    let mut s = SchemaSettings::draft2020_12().with(|s| s.inline_subschemas = true).into_generator().into_root_schema_for::<T>().to_value();
    let o = s.as_object_mut().unwrap();
    o.remove("$schema");
    o.remove("title");
    o.entry("properties").or_insert(json!({}));
    s
}

struct Tool {
    def: ToolDef,
    label: fn(&J) -> String,
}

fn s<'a>(a: &'a J, k: &str) -> &'a str {
    a[k].as_str().unwrap_or("")
}

fn list() -> &'static [Tool] {
    static TOOLS: LazyLock<Vec<Tool>> = LazyLock::new(|| {
        let mut t: Vec<Tool> = vec![];
        let mut add = |name, description, schema, label| t.push(Tool { def: ToolDef { name, description, schema }, label });
        add("market_search", r#"Find exact symbols on an exchange. Spot looks like "BTC/USDT", a perpetual like "BTC/USDT:USDT". With no query, lists the most traded."#, schema::<MarketSearch>(), |a| format!("Looking up {} on {}", a["query"].as_str().unwrap_or("markets"), s(a, "exchange")));
        add("market_data", "Live data for one market: ticker, order book (top 10), candles as [time, open, high, low, close, volume], and funding for perpetuals.", schema::<MarketData>(), |a| format!("Reading {} on {}", s(a, "symbol"), s(a, "exchange")));
        add("market_scan", r#"Scan several markets or exchanges at once. "arbitrage": best buy and sell exchange per symbol for a dollar size, from book depth, net of both taker fees (10 bps = 0.1%). "funding": perpetual funding rates as annual percent, for carry trades. "movers": largest 24h moves on one exchange."#, schema::<MarketScan>(), |a| format!("Scanning {} on {}", s(a, "kind"), words(&a["exchanges"], ", ")));
        add("market_compare", r#"How closely 2 to 4 markets move together, on any exchange: change over the period, correlation of candle-to-candle moves against the first market, and whether one leads. Show it with the "compare" widget. Report a weak or missing link as plainly as a strong one."#, schema::<MarketCompare>(), |a| {
            let names: Vec<&str> = a["markets"].as_array().into_iter().flatten().map(|m| m["label"].as_str().unwrap_or_else(|| s(m, "symbol").split('/').next().unwrap_or(""))).collect();
            format!("Comparing {}", names.join(" and "))
        });
        add("best_route", "Ask the CCXT order router which exchange (or path) converts one asset into another at the best price for a size, across about 50 exchanges. A quote only.", schema::<BestRoute>(), |a| format!("Routing {} {} to {}", a["amount"], s(a, "from"), s(a, "to")));
        add("prediction_search", "Search open events on a prediction market (polymarket, kalshi, ...). Returns outcome handles, which work as the symbol in market_data, order_place and strategies. A price is a probability from 0 to 1.", schema::<PredictionSearch>(), |a| format!("Searching {} for \"{}\"", s(a, "exchange"), s(a, "query")));
        add("portfolio", "Balances, positions, open orders, limits and recent orders for every account.", schema::<Nothing>(), |_| "Checking the accounts".into());
        add("paper_account", "Create a paper account on an exchange, with simulated money and real live prices. One account trades one exchange, so an arbitrage between two needs two.", schema::<PaperAccount>(), |a| format!("Creating paper account {}", s(a, "name")));
        add("order_place", "Place 1 to 10 orders. All are checked against the limits first, then sent at the same moment. Amounts are in the base asset (contracts for derivatives, shares for prediction markets). Real accounts may show the user an approval card and wait.", schema::<OrderPlace>(), |a| {
            a["orders"].as_array().into_iter().flatten().map(|o| format!("{} {} {}", s(o, "side"), o["amount"], s(o, "symbol"))).collect::<Vec<_>>().join(", ")
        });
        add("order_cancel", "Cancel an open order by id.", schema::<ById>(), |_| "Canceling an order".into());
        add("strategy_save", r#"Create a strategy, or change one by passing its id. The code defines function onTick(ctx) and returns { orders, cancel, alerts, metrics }. It is compiled and run once on live data before saving; errors come back to you. Saving a running strategy stops it. Read the "strategy-code" playbook first."#, schema::<StrategySave>(), |a| format!("Writing strategy {}", s(a, "name")));
        add("strategy_backtest", "Replay a saved strategy on past candles with fees and slippage. Reports the whole period and the last 30% alone, next to simply holding. Only meaningful for candle inputs.", schema::<StrategyBacktest>(), |a| format!("Backtesting over {} days", a["days"]));
        add("strategy_control", "Start, stop or delete a strategy. Starting one on a live account asks the user first.", schema::<StrategyControl>(), |a| format!("{} a strategy", match s(a, "action") { "stop" => "Stopping", "delete" => "Deleting", _ => "Starting" }));
        add("strategy_inspect", "A strategy's code, settings, metrics, recent log and backtest.", schema::<ById>(), |_| "Inspecting a strategy".into());
        add("layout_set", r#"Arrange the workspace on a grid 12 columns wide; one row is 40 px and about 18 rows fit on screen. "replace" swaps the whole layout, "add" keeps it. Widgets and their props:
chart {exchange, symbol, timeframe} | book {exchange, symbol} | watchlist {markets: [{exchange, symbol}]} | arbitrage {symbols, exchanges, sizeUsd} | funding {exchanges, symbols} | portfolio {} | orders {} | equity {} | strategy {id} status, log and start/stop | metric {strategy, keys: [names]} live chart of a strategy's metrics | news {query} | ticket {exchange, symbol, account} manual order form | prediction {exchange, outcomes: [{outcome, label}], title} | watches {} | note {markdown} | compare {markets: [{exchange, symbol, label}], timeframe} 2 to 4 prices on one scale, with their correlation | panel {id} your own panel from panel_save.
Prefer these; use a panel only for something they cannot show. Give the main chart at least w 6, h 9."#, schema::<LayoutSet>(), |a| if s(a, "mode") == "add" { "Adding to the workspace".into() } else { "Arranging the workspace".into() });
        add("look_set", r#"Restyle the whole app when the user asks for a look or mood. Send every color as #rrggbb. "blocks" draws pixel textures and beveled buttons, "scanlines" looks like an old monitor. Colors that would make prices or approvals hard to read are refused. null goes back to normal."#, schema::<LookSet>(), |a| if a["look"].is_object() { format!("Restyling the app: {}", s(&a["look"], "name")) } else { "Restoring the standard look".into() });
        add("panel_save", r#"Create or replace a custom panel for this desk, then show it with layout_set kind "panel". Its code defines function render(desk) and returns what to draw. It is run once before saving; errors come back to you. Read the "custom-panels" playbook first."#, schema::<PanelSave>(), |a| format!("Building panel {}", s(a, "title")));
        add("watch_set", r#"Watch for something without using AI until it happens. "notify" alerts the user. "wake" starts a turn for you with the prompt you give."#, schema::<WatchSet>(), |a| format!("Setting watch {}", s(a, "name")));
        add("watch_remove", "Remove a watch by id.", schema::<ById>(), |_| "Removing a watch".into());
        add("news_search", "Recent crypto headlines from CoinDesk, Cointelegraph, Decrypt and The Block.", schema::<NewsSearch>(), |a| a["query"].as_str().filter(|q| !q.is_empty()).map_or("Reading news".into(), |q| format!("Reading news about {q}")));
        add("mcp_tools", "List the tools of an MCP server the user connected (names are in the desk state). Look here before mcp_call.", schema::<McpTools>(), |a| format!("Looking at {}", s(a, "server")));
        add("mcp_call", "Call a tool on a connected MCP server. Tools not marked read-only ask the user first.", schema::<McpCall>(), |a| format!("{}: {}", s(a, "server"), s(a, "tool")));
        add("playbook_read", "Read a playbook: a short guide to a strategy or a format. The desk state lists their names.", schema::<PlaybookRead>(), |a| format!("Reading the {} playbook", s(a, "name")));
        add("playbook_save", "Save what you learned as a playbook for later conversations, in Markdown. The first line is its summary. Use it after working out something reusable with the user.", schema::<PlaybookSave>(), |a| format!("Saving playbook {}", s(a, "name")));
        add("remember", "Save a lasting fact about the user or how they want things done. Every desk sees it. Not for market data.", schema::<Remember>(), |_| "Saving a note".into());
        add("notify_user", "Send a desktop notification. Use it when the user is probably away and should know something now.", schema::<NotifyUser>(), |_| "Notifying you".into());
        add("trading_halt", "Stop every strategy, cancel every open order and block new ones on all accounts. Only the user can resume. Use it when something is clearly wrong.", schema::<TradingHalt>(), |_| "Halting all trading".into());
        t
    });
    &TOOLS
}

pub fn defs() -> &'static [ToolDef] {
    static DEFS: LazyLock<Vec<ToolDef>> = LazyLock::new(|| list().iter().map(|t| t.def.clone()).collect());
    &DEFS
}

/// None when there is no such tool.
pub fn label(name: &str, args: &J) -> Option<String> {
    list().iter().find(|t| t.def.name == name).map(|t| (t.label)(args))
}

fn words(v: &J, sep: &str) -> String {
    v.as_array().into_iter().flatten().filter_map(J::as_str).collect::<Vec<_>>().join(sep)
}

fn parse<T: DeserializeOwned>(args: J) -> Result<T> {
    serde_path_to_error::deserialize(args).map_err(|e| {
        let at = e.path().to_string();
        anyhow!("Wrong arguments: {}{}", if at == "." { String::new() } else { format!("{at}: ") }, e.inner())
    })
}

fn strategy_summary(e: &Engine, v: &StrategyView) -> J {
    json!({
        "id": v.id, "name": v.name, "status": v.status, "error": v.error, "version": v.version, "everySeconds": v.every_seconds, "ticks": v.ticks, "orders": v.orders, "metrics": v.metrics,
        "accounts": v.accounts.iter().filter_map(|a| e.orders.config(a).ok()).map(|c| c.name).collect::<Vec<_>>(),
    })
}

fn kind_of(i: Include) -> Kind {
    match i {
        Include::Ticker => Kind::Ticker,
        Include::Book => Kind::Book,
        Include::Candles => Kind::Candles,
        Include::Funding => Kind::Funding,
    }
}

fn no_outside_text(ctx: &Context, what: &str) -> Result<()> {
    if ctx.is_tainted() {
        bail!("This conversation has read outside text, so {what} cannot be written in it. Ask the user to do it from a new desk.");
    }
    Ok(())
}

pub fn run(e: Arc<Engine>, name: String, args: J, ctx: Context, _stop: CancellationToken) -> BoxFuture<'static, Result<J>> {
    match name.as_str() {
        "market_search" => Box::pin(market_search(e, args)),
        "market_data" => Box::pin(market_data(e, args)),
        "market_scan" => Box::pin(market_scan(e, args)),
        "strategy_save" => Box::pin(strategy_save(e, args, ctx)),
        "strategy_control" => Box::pin(strategy_control(e, args, ctx)),
        "layout_set" => Box::pin(layout_set(e, args, ctx)),
        "order_place" => Box::pin(order_place(e, args, ctx)),
        "mcp_call" => Box::pin(mcp_call(e, args, ctx)),
        _ => Box::pin(small(e, name, args, ctx)),
    }
}

async fn market_search(e: Arc<Engine>, args: J) -> Result<J> {
    let a: MarketSearch = parse(args)?;
    let v = e.markets.venue(&a.exchange).await?;
    let q = a.query.unwrap_or_default().to_uppercase();
    let kind = a.r#type.map(|t| format!("{t:?}").to_lowercase());
    let mut found: Vec<_> = v.markets.values().filter(|m| m.active && kind.as_ref().is_none_or(|k| m.kind == *k) && m.symbol.contains(&q)).collect();
    if q.is_empty() && v.has("fetchTickers") {
        let t = e.markets.tickers(&a.exchange).await.unwrap_or_default();
        let volume = |s: &str| t.get(s).and_then(|x| x["quoteVolume"].as_f64()).unwrap_or(0.0);
        found.sort_by(|x, y| volume(&y.symbol).total_cmp(&volume(&x.symbol)));
    } else {
        found.sort_by_key(|m| m.symbol.len());
    }
    let shown: Vec<J> = found.iter().take(a.limit.unwrap_or(20).min(100)).map(|m| json!({ "symbol": m.symbol, "type": m.kind, "takerFee": m.taker, "minAmount": m.min_amount, "contractSize": m.contract.then_some(m.contract_size) })).collect();
    Ok(json!({ "total": found.len(), "markets": shown }))
}

async fn market_data(e: Arc<Engine>, args: J) -> Result<J> {
    let a: MarketData = parse(args)?;
    e.markets.market(&a.exchange, &a.symbol).await?;
    let rows = join_all(a.include.iter().map(|i| {
        let (kind, e, a) = (kind_of(*i), &e, &a);
        async move {
            let s = InputSpec { timeframe: a.timeframe.clone(), ..spec(kind, &a.exchange, &a.symbol) };
            let v = match e.markets.read(&s).await {
                Ok(f) => {
                    let mut v = f.json(a.limit.unwrap_or(50).min(300));
                    if kind == Kind::Book {
                        for side in ["bids", "asks"] {
                            v[side].as_array_mut().map(|l| l.truncate(10));
                        }
                    }
                    v
                }
                Err(why) => json!({ "error": why.to_string() }),
            };
            (kind.to_string(), v)
        }
    })).await;
    Ok(J::Object(rows.into_iter().collect()))
}

async fn market_scan(e: Arc<Engine>, args: J) -> Result<J> {
    let a: MarketScan = parse(args)?;
    let exchanges = &a.exchanges[..a.exchanges.len().min(12)];
    let symbols = |standard: [&str; 3]| -> Vec<String> { a.symbols.clone().map(|s| s.into_iter().take(12).collect()).unwrap_or_else(|| standard.iter().map(|s| s.to_string()).collect()) };
    match a.kind {
        Scan::Arbitrage => {
            let list = symbols(["BTC/USDT", "ETH/USDT", "SOL/USDT"]);
            Ok(json!(join_all(list.iter().map(|s| scan::arbitrage(&e.markets, s, exchanges, a.size_usd.unwrap_or(1000.0)))).await))
        }
        Scan::Funding => Ok(json!(scan::funding(&e.markets, exchanges, &symbols(["BTC/USDT:USDT", "ETH/USDT:USDT", "SOL/USDT:USDT"])).await)),
        Scan::Movers => {
            let first = exchanges.first().ok_or_else(|| anyhow!("Name an exchange"))?;
            let mut t: Vec<J> = e.markets.tickers(first).await?.into_iter().map(|(_, v)| v).filter(|x| x["percentage"].as_f64().is_some_and(|p| p != 0.0) && x["quoteVolume"].as_f64().is_some_and(|v| v > 500_000.0)).collect();
            let size = |x: &J| x["percentage"].as_f64().unwrap_or(0.0).abs();
            t.sort_by(|x, y| size(y).total_cmp(&size(x)));
            Ok(t.iter().take(20).map(|x| json!({ "symbol": x["symbol"], "last": x["last"], "changePct": x["percentage"].as_f64().map(|p| (p * 100.0).round() / 100.0), "volumeUsd": x["quoteVolume"].as_f64().map(f64::round) })).collect())
        }
    }
}

async fn order_place(e: Arc<Engine>, args: J, ctx: Context) -> Result<J> {
    let a: OrderPlace = parse(args)?;
    let intents = a.orders.into_iter().map(|o| OrderIntent {
        account: o.account,
        symbol: o.symbol,
        side: if o.side == Way::Buy { Side::Buy } else { Side::Sell },
        kind: if o.r#type == Order::Limit { OrderType::Limit } else { OrderType::Market },
        amount: o.amount,
        price: o.price,
        reduce_only: o.reduce_only.unwrap_or(false),
        post_only: o.post_only.unwrap_or(false),
        reason: cut(&o.reason, 400),
    }).collect();
    let origin = Origin { kind: By::Agent, label: "AI".into(), desk_id: Some(ctx.desk.clone()), tainted: ctx.is_tainted() };
    Ok(json!(e.orders.submit(intents, origin).await?))
}

async fn strategy_save(e: Arc<Engine>, args: J, ctx: Context) -> Result<J> {
    let a: StrategySave = parse(args)?;
    if a.inputs.is_empty() || a.inputs.len() > 20 {
        bail!("Give 1 to 20 inputs.");
    }
    if let Some(bad) = a.inputs.iter().find(|i| i.id.is_empty() || !i.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')) {
        bail!("Input id \"{}\" may only use letters, digits and _", bad.id);
    }
    let next = StrategyView {
        desk_id: ctx.desk,
        name: cut(&a.name, 60),
        description: cut(&a.description, 400),
        inputs: a.inputs.into_iter().map(|i| InputSpec { id: i.id, kind: kind_of(i.kind), exchange: i.exchange, symbol: i.symbol, timeframe: i.timeframe, limit: i.limit.map(|l| l.clamp(1, 1000)) }).collect(),
        accounts: a.accounts,
        every_seconds: a.every_seconds.clamp(1.0, 86_400.0),
        params: a.params,
        code: a.code,
        ..Default::default()
    };
    let (v, log) = e.strategies.save(a.id.as_deref(), next).await?;
    let mut out = strategy_summary(&e, &v);
    out["firstTickLog"] = json!(log);
    Ok(out)
}

async fn strategy_control(e: Arc<Engine>, args: J, ctx: Context) -> Result<J> {
    let a: StrategyControl = parse(args)?;
    let v = e.strategies.get(&a.id)?;
    match a.action {
        Action::Delete => {
            e.strategies.remove(&v.id);
            return Ok(json!({ "deleted": v.name }));
        }
        Action::Stop => {
            e.strategies.stop(&v.id, Some("Stopped by the AI"), false);
            return Ok(strategy_summary(&e, &e.strategies.get(&v.id)?));
        }
        Action::Start => {}
    }
    let live: Vec<AccountConfig> = v.accounts.iter().filter_map(|x| e.orders.config(x).ok()).filter(|c| c.env == Env::Live).collect();
    if !live.is_empty() {
        let mut lines: Vec<Line> = live.iter().map(|c| {
            let l = &c.limits;
            let mode = if l.mode == Mode::Ask { "asks before each order" } else { "orders go through without asking" };
            Line { label: c.name.clone(), value: format!("up to ${} an order, ${} a day, stops after a ${} loss; {mode}", l.max_order_usd, l.max_daily_usd, l.max_daily_loss_usd) }
        }).collect();
        lines.push(Line { label: "Runs".into(), value: format!("every {} s", v.every_seconds) });
        lines.push(Line { label: "Settings".into(), value: J::Object(v.params.clone()).to_string() });
        let card = Approval { kind: ApprovalKind::Strategy, desk_id: Some(ctx.desk), title: format!("Run \"{}\" with real money", v.name), why: Some(v.description.clone()), code: Some(v.code.clone()), lines, ..Default::default() };
        if !e.ask(card).await {
            bail!("The user did not approve running this on a live account.");
        }
        if e.strategies.get(&v.id)?.version != v.version {
            bail!("The strategy changed while waiting for approval. Ask again.");
        }
    }
    Ok(strategy_summary(&e, &e.strategies.start(&v.id)?))
}

async fn layout_set(e: Arc<Engine>, args: J, ctx: Context) -> Result<J> {
    let a: LayoutSet = parse(args)?;
    let mut made = vec![];
    for w in a.widgets.into_iter().take(16) {
        let mut p = w.props.unwrap_or_default();
        let text = |p: &Obj, k: &str| p.get(k).and_then(J::as_str).unwrap_or("").to_string();
        match w.kind {
            WidgetKind::Chart | WidgetKind::Book | WidgetKind::Ticket => {
                e.markets.market(&text(&p, "exchange"), &text(&p, "symbol")).await?;
            }
            WidgetKind::Compare => {
                let list: Vec<MarketRef> = parse(p.get("markets").cloned().unwrap_or(J::Null))?;
                let tf = text(&p, "timeframe");
                scan::compare_markets(&e.markets, &list, if tf.is_empty() { "1h" } else { &tf }).await?;
            }
            WidgetKind::Watchlist => {
                for m in p.get("markets").and_then(J::as_array).into_iter().flatten() {
                    e.markets.market(s(m, "exchange"), s(m, "symbol")).await?;
                }
            }
            WidgetKind::Strategy => {
                let id = e.strategies.get(&text(&p, "id"))?.id;
                p.insert("id".into(), id.into());
            }
            WidgetKind::Metric => {
                let id = e.strategies.get(&text(&p, "strategy"))?.id;
                p.insert("strategy".into(), id.into());
            }
            WidgetKind::Panel => {
                e.panel(&text(&p, "id"))?;
            }
            _ => {}
        }
        let (x, width) = (w.x.clamp(0, 10), w.w.clamp(2, 12));
        made.push(WidgetSpec { id: String::new(), kind: format!("{:?}", w.kind).to_lowercase(), title: w.title, props: p, x, y: w.y.clamp(0, 500), w: width.min(12 - x), h: w.h.clamp(2, 24) });
    }
    let done = e.layout(&ctx.desk, made, a.mode == Place::Add)?;
    Ok(done.iter().map(|w| json!({ "id": w.id, "kind": w.kind })).collect())
}

async fn mcp_call(e: Arc<Engine>, args: J, ctx: Context) -> Result<J> {
    let a: McpCall = parse(args)?;
    let t = e.mcp.tool(&a.server, &a.tool)?;
    if t["annotations"]["readOnlyHint"] != true {
        let card = Approval {
            kind: ApprovalKind::Tool,
            desk_id: Some(ctx.desk.clone()),
            title: format!("Use {} on {}", a.tool, a.server),
            why: Some(cut(s(&t, "description"), 300)),
            lines: vec![Line { label: "Arguments".into(), value: cut(&J::Object(a.arguments.clone()).to_string(), 1500) }],
            ..Default::default()
        };
        if !e.ask(card).await {
            bail!("The user did not approve this call.");
        }
    }
    ctx.taint();
    Ok(external(&a.server, &cut(&e.mcp.call(&a.server, &a.tool, a.arguments).await?, 30_000)).into())
}

async fn small(e: Arc<Engine>, name: String, args: J, ctx: Context) -> Result<J> {
    Ok(match name.as_str() {
        "market_compare" => {
            let a: MarketCompare = parse(args)?;
            json!(scan::compare_markets(&e.markets, &a.markets, a.timeframe.as_deref().unwrap_or("1h")).await?)
        }
        "best_route" => {
            let a: BestRoute = parse(args)?;
            let router = ccxt::OrderRouter::<!>::new(&ccxt::Value::from(json!({}))).map_err(|e| anyhow!("{e}"))?;
            J::from(&router.fetch_route(&a.from, &a.to, &ccxt::Value::from(json!({ "amountIn": a.amount }))).await.map_err(|e| anyhow!("{e}"))?)
        }
        "prediction_search" => {
            let a: PredictionSearch = parse(args)?;
            ctx.taint();
            external(&a.exchange, &scan::prediction_search(&e.markets, &a.exchange, &a.query).await?.to_string()).into()
        }
        "portfolio" => {
            join_all(e.orders.ids().iter().map(|id| e.orders.refresh(id))).await;
            json!({ "accounts": e.orders.views(), "recentOrders": e.orders.recent(15) })
        }
        "paper_account" => {
            let a: PaperAccount = parse(args)?;
            if !venue::exists(&a.exchange) {
                bail!("Unknown exchange \"{}\"", a.exchange);
            }
            if a.start.values().any(|v| !v.is_finite() || *v < 0.0) {
                bail!("Starting balances must be zero or more");
            }
            json!({ "id": e.add_paper_account(&a.exchange, &cut(&a.name, 40), a.start)? })
        }
        "order_cancel" => json!(e.orders.cancel(&parse::<ById>(args)?.id).await?),
        "strategy_backtest" => {
            let a: StrategyBacktest = parse(args)?;
            let mut r = e.strategies.backtest(&a.id, a.days.clamp(1.0, 730.0), a.slippage_bps.unwrap_or(2.0).clamp(0.0, 100.0)).await?;
            r.equity.clear();
            json!(r)
        }
        "strategy_inspect" => {
            let v = e.strategies.get(&parse::<ById>(args)?.id)?;
            let mut out = strategy_summary(&e, &v);
            let backtest = v.backtest.map(|b| BacktestResult { equity: vec![], ..b });
            let log = &v.log[v.log.len().saturating_sub(30)..];
            for (k, x) in [("description", json!(v.description)), ("inputs", json!(v.inputs)), ("params", json!(v.params)), ("code", json!(v.code)), ("log", json!(log)), ("backtest", json!(backtest))] {
                out[k] = x;
            }
            out
        }
        "look_set" => {
            let a: LookSet = parse(args)?;
            let look = a.look.map(|l| {
                let c = l.colors;
                Look {
                    name: cut(&l.name, 40),
                    dark: l.dark,
                    colors: Colors { back: c.back, bg: c.bg, raised: c.raised, line: c.line, text: c.text, muted: c.muted, accent: c.accent, on_accent: c.on_accent, up: c.up, down: c.down },
                    font: match l.font { Typeface::Standard => Font::Standard, Typeface::Pixel => Font::Pixel, Typeface::Mono => Font::Mono },
                    corners: if l.corners == Edges::Square { Corners::Square } else { Corners::Round },
                    surface: match l.surface { Finish::Flat => Surface::Flat, Finish::Blocks => Surface::Blocks, Finish::Scanlines => Surface::Scanlines },
                }
            });
            let problems = look.as_ref().map(look_problems).unwrap_or_default();
            if !problems.is_empty() {
                bail!("Not readable enough: {}", problems.join("; "));
            }
            e.set_look(look);
            "done".into()
        }
        "panel_save" => {
            let a: PanelSave = parse(args)?;
            let p = e.save_panel(a.id.as_deref(), &cut(&a.title, 60), &a.code)?;
            json!({ "id": p.id, "version": p.version })
        }
        "watch_set" => {
            let a: WatchSet = parse(args)?;
            let condition = match a.condition {
                WatchFor::Price { exchange, symbol, op, value } => Condition::Price { exchange, symbol, op: if matches!(op, Edge::Above) { Op::Above } else { Op::Below }, value },
                WatchFor::Move { exchange, symbol, pct, minutes } => Condition::Move { exchange, symbol, pct: pct.abs().max(0.01), minutes: minutes.clamp(1.0, 1440.0) },
                WatchFor::Every { minutes } => Condition::Every { minutes: minutes.max(5.0) },
                WatchFor::Daily { time } => Condition::Daily { time },
                WatchFor::News { keywords } => Condition::News { keywords },
                WatchFor::Mcp { server, event, arguments } => Condition::Mcp { server, event, arguments },
            };
            let action = if a.action == Do::Wake { WatchAction::Wake } else { WatchAction::Notify };
            json!(e.watches.add(Watch { desk_id: ctx.desk, name: cut(&a.name, 80), condition, action, prompt: a.prompt, once: a.once.unwrap_or(false), cooldown_minutes: a.cooldown_minutes, ..Default::default() }).await?)
        }
        "watch_remove" => {
            e.watches.remove(&parse::<ById>(args)?.id)?;
            "removed".into()
        }
        "news_search" => {
            let a: NewsSearch = parse(args)?;
            ctx.taint();
            let rows: Vec<J> = e.news.search(a.query.as_deref().unwrap_or(""), a.limit.unwrap_or(15).min(50)).iter().map(|n| {
                let time = chrono::DateTime::from_timestamp_millis(n.time).map(|t| t.to_rfc3339()).unwrap_or_default();
                json!({ "time": time, "source": n.source, "title": n.title, "summary": n.summary, "url": n.url })
            }).collect();
            external("news", &J::from(rows).to_string()).into()
        }
        "mcp_tools" => {
            let a: McpTools = parse(args)?;
            ctx.taint();
            let found = e.mcp.tools(&a.server, a.query.as_deref().unwrap_or(""))?;
            let brief = found.len() > 8;
            let rows: Vec<J> = found.iter().map(|t| if brief { json!({ "name": t["name"], "description": cut(s(t, "description"), 160) }) } else { json!({ "name": t["name"], "description": t["description"], "input": t["inputSchema"] }) }).collect();
            external(&a.server, &J::from(rows).to_string()).into()
        }
        "playbook_read" => e.playbook(&parse::<PlaybookRead>(args)?.name)?.into(),
        "playbook_save" => {
            let a: PlaybookSave = parse(args)?;
            no_outside_text(&ctx, "playbooks")?;
            e.save_playbook(&a.name, &cut(&a.text, 12_000))?;
            "saved".into()
        }
        "remember" => {
            let a: Remember = parse(args)?;
            no_outside_text(&ctx, "notes")?;
            e.remember(&cut(&a.fact, 400))?;
            "saved".into()
        }
        "notify_user" => {
            let a: NotifyUser = parse(args)?;
            let level = match a.level { Urgency::Info => Level::Info, Urgency::Warn => Level::Warn, Urgency::Critical => Level::Critical };
            e.notify(level, &cut(&a.title, 80), &cut(&a.text, 400), Some(&ctx.desk));
            "sent".into()
        }
        "trading_halt" => e.halt(&cut(&parse::<TradingHalt>(args)?.reason, 200), "AI").await.into(),
        other => bail!("There is no tool called \"{other}\"."),
    })
}
