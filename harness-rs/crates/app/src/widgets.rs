//! The widgets a desk is built from. Each is its own view, so a price tick redraws one widget and not the window.
use crate::charts::{Line, Plot, legend};
use crate::format::*;
use crate::kit::*;
use crate::markdown::{code, markdown};
use crate::theme::Palette;
use anyhow::anyhow;
use gpui::prelude::*;
use gpui::*;
use gpui_component::input::InputState;
use gpui_component::scroll::ScrollableElement;
use harness_engine::compare::Compared;
use harness_engine::engine::{Engine, Event};
use harness_engine::host::Part;
use harness_engine::markets::{Book, Feed, Ticker, spec};
use harness_engine::panels::{self, Node, PanelRun, Press};
use harness_engine::scan::{self, Arbitrage, FundingRow, MarketRef};
use harness_engine::types::{self, *};
use serde_json::Value as J;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Live prices arrive many times a second. Nobody reads faster than this.
const REDRAW: Duration = Duration::from_millis(250);

pub struct WidgetView {
    desk: String,
    pub spec: WidgetSpec,
    body: Body,
    tasks: Vec<Task<()>>,
    _hub: Subscription,
}

struct Quote {
    exchange: String,
    label: String,
    ticker: Option<Ticker>,
    book: Option<Arc<Book>>,
    /// Up or down, while the price is lit after a change.
    flash: Option<bool>,
}
type Polled<T> = Option<Result<T, String>>;

struct Ticket {
    account: String,
    side: Side,
    kind: OrderType,
    size: Entity<InputState>,
    limit: Entity<InputState>,
    ticker: Option<Ticker>,
    busy: bool,
    result: Option<Result<String, String>>,
    _typed: [Subscription; 2],
}
struct Panel {
    version: u32,
    run: PanelRun,
    inputs: HashMap<String, Entity<InputState>>,
    plots: Vec<Entity<Plot>>,
}

enum Body {
    Chart { timeframe: String, plot: Entity<Plot>, ticker: Option<Ticker> },
    Book { book: Option<Arc<Book>>, height: Pixels },
    Quotes(Vec<Quote>),
    Arbitrage(Polled<Vec<Arbitrage>>),
    Funding(Polled<Vec<FundingRow>>),
    Compare { result: Polled<Compared>, plot: Entity<Plot> },
    Curve(Entity<Plot>),
    Metric { plot: Entity<Plot>, names: Vec<(String, Hsla)> },
    Strategy { code: bool, error: Option<String>, busy: bool },
    Orders(Option<String>),
    Ticket(Box<Ticket>),
    Panel(Option<Box<Panel>>),
    Plain,
}

fn text(props: &Obj, key: &str) -> String {
    props.get(key).and_then(J::as_str).unwrap_or_default().to_string()
}
fn list(props: &Obj, key: &str, default: &[&str]) -> Vec<String> {
    props.get(key).and_then(J::as_array).map(|a| a.iter().filter_map(|v| Some(v.as_str()?.to_string())).collect()).unwrap_or_else(|| default.iter().map(|s| s.to_string()).collect())
}
fn markets(props: &Obj) -> Vec<MarketRef> {
    props.get("markets").and_then(|m| serde_json::from_value(m.clone()).ok()).unwrap_or_default()
}

pub fn title(w: &WidgetSpec, e: &Engine) -> String {
    if let Some(t) = w.title.clone().filter(|t| !t.is_empty()) {
        return t;
    }
    let (p, exchange) = (&w.props, venue(&text(&w.props, "exchange")));
    match w.kind.as_str() {
        "chart" => format!("{}, {exchange}", text(p, "symbol")),
        "book" => format!("Order book, {exchange}"),
        "watchlist" => "Watchlist".into(),
        "arbitrage" => "Arbitrage between exchanges".into(),
        "funding" => "Funding rates".into(),
        "portfolio" => "Portfolio".into(),
        "orders" => "Orders".into(),
        "equity" => "Total value".into(),
        "strategy" => e.strategies.get(&text(p, "id")).map_or("Strategy".into(), |s| s.name),
        "metric" => e.strategies.get(&text(p, "strategy")).map_or("Live metrics".into(), |s| s.name),
        "news" => "News".into(),
        "ticket" => format!("Trade {}", text(p, "symbol")),
        "prediction" => format!("Prediction market, {exchange}"),
        "watches" => "Watching for".into(),
        "compare" => markets(p).iter().map(|m| m.label.clone().unwrap_or_else(|| base(&m.symbol).into())).collect::<Vec<_>>().join(" and "),
        "note" => "Note".into(),
        "panel" => e.panel(&text(p, "id")).map_or("Panel".into(), |x| x.title),
        k => k.into(),
    }
}
fn base(symbol: &str) -> &str {
    symbol.split('/').next().unwrap_or(symbol)
}
fn short(symbol: &str) -> &str {
    symbol.split(':').next().unwrap_or(symbol)
}

impl WidgetView {
    pub fn new(desk: &str, spec: WidgetSpec, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = hub(cx);
        let _hub = cx.subscribe(&hub, |this, _, e: &Event, cx| this.hear(e, cx));
        let mut me = WidgetView { desk: desk.into(), spec, body: Body::Plain, tasks: vec![], _hub };
        me.open(window, cx);
        me
    }

    /// The AI changed what this widget shows.
    pub fn change(&mut self, spec: WidgetSpec, window: &mut Window, cx: &mut Context<Self>) {
        let same = self.spec.kind == spec.kind && self.spec.props == spec.props;
        self.spec = spec;
        if !same {
            self.open(window, cx);
        }
        cx.notify();
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tasks.clear();
        let p = self.spec.props.clone();
        let (exchange, symbol) = (text(&p, "exchange"), text(&p, "symbol"));
        self.body = match self.spec.kind.as_str() {
            "chart" => {
                self.follow(spec(Kind::Ticker, &exchange, &symbol), cx, |me, f, _| {
                    if let (Body::Chart { ticker, .. }, Feed::Ticker(t)) = (&mut me.body, f) {
                        *ticker = Some(t);
                    }
                });
                let timeframe = Some(text(&p, "timeframe")).filter(|t| !t.is_empty()).unwrap_or("15m".into());
                Body::Chart { timeframe, plot: cx.new(|_| Plot::candles()), ticker: None }
            }
            "book" => {
                self.follow(spec(Kind::Book, &exchange, &symbol), cx, |me, f, _| {
                    if let (Body::Book { book, .. }, Feed::Book(b)) = (&mut me.body, f) {
                        *book = Some(b);
                    }
                });
                Body::Book { book: None, height: px(300.) }
            }
            "watchlist" => {
                let quotes = markets(&p);
                for (i, m) in quotes.iter().enumerate() {
                    self.follow(spec(Kind::Ticker, &m.exchange, &m.symbol), cx, move |me, f, cx| me.quote(i, f, cx));
                }
                Body::Quotes(quotes.into_iter().map(|m| Quote { exchange: m.exchange, label: m.symbol.clone(), ticker: None, book: None, flash: None }).collect())
            }
            "prediction" => {
                let mut quotes = vec![];
                for (i, o) in p.get("outcomes").and_then(J::as_array).into_iter().flatten().enumerate() {
                    let id = o["outcome"].as_str().unwrap_or_default().to_string();
                    self.follow(spec(Kind::Book, &exchange, &id), cx, move |me, f, _| {
                        if let (Body::Quotes(q), Feed::Book(b)) = (&mut me.body, f) {
                            q[i].book = Some(b);
                        }
                    });
                    quotes.push(Quote { exchange: exchange.clone(), label: o["label"].as_str().unwrap_or(&id).into(), ticker: None, book: None, flash: None });
                }
                Body::Quotes(quotes)
            }
            "arbitrage" => {
                let (symbols, exchanges, usd) = (list(&p, "symbols", &["BTC/USDT", "ETH/USDT", "SOL/USDT"]), list(&p, "exchanges", &["okx", "kucoin"]), p.get("sizeUsd").and_then(J::as_f64).unwrap_or(1000.0));
                self.poll(2000, cx, move |e| {
                    let (symbols, exchanges) = (symbols.clone(), exchanges.clone());
                    async move { Ok(futures_join(symbols, move |s| { let (e, x) = (e.clone(), exchanges.clone()); async move { scan::arbitrage(&e.markets, &s, &x, usd).await } }).await) }
                }, |me, mut r, _| {
                    if let Ok(rows) = &mut r {
                        rows.sort_by(|a, b| b.best.as_ref().map_or(-1e9, |x| x.net_bps).total_cmp(&a.best.as_ref().map_or(-1e9, |x| x.net_bps)));
                    }
                    me.body = Body::Arbitrage(Some(r));
                });
                Body::Arbitrage(None)
            }
            "funding" => {
                let (symbols, exchanges) = (list(&p, "symbols", &["BTC/USDT:USDT", "ETH/USDT:USDT"]), list(&p, "exchanges", &["okx", "kucoin"]));
                self.poll(60_000, cx, move |e| {
                    let (symbols, exchanges) = (symbols.clone(), exchanges.clone());
                    async move { Ok(scan::funding(&e.markets, &exchanges, &symbols).await) }
                }, |me, r, _| me.body = Body::Funding(Some(r)));
                Body::Funding(None)
            }
            "compare" => {
                let (list, timeframe) = (markets(&p), Some(text(&p, "timeframe")).filter(|t| !t.is_empty()).unwrap_or("1h".into()));
                self.poll(60_000, cx, move |e| {
                    let (list, timeframe) = (list.clone(), timeframe.clone());
                    async move { scan::compare_markets(&e.markets, &list, &timeframe).await }
                }, |me, r, cx| {
                    let Body::Compare { result, plot } = &mut me.body else { return };
                    if let Ok(c) = &r {
                        let p = pal(cx);
                        let lines = c.series.iter().enumerate().map(|(i, s)| Line { label: format!("{} {}", s.label, signed(s.change_pct, 1, "%")), color: p.s[i % 4], points: s.points.clone() }).collect();
                        plot.update(cx, |plot, cx| plot.set_lines(lines, cx));
                    } else if matches!(result, Some(Ok(_))) {
                        return; // keep the last good answer
                    }
                    *result = Some(r);
                });
                Body::Compare { result: None, plot: cx.new(|_| Plot::lines(false, |v| format!("{v:.1}"))) }
            }
            "equity" => {
                let plot = cx.new(|_| Plot::lines(true, |v| usd(v, 2)));
                self.body = Body::Curve(plot);
                return self.draw_equity(cx);
            }
            "metric" => {
                self.body = Body::Metric { plot: cx.new(|_| Plot::lines(false, |v| format!("{v:.2}").replace("-", "−"))), names: vec![] };
                return self.draw_metric(cx);
            }
            "strategy" => Body::Strategy { code: false, error: None, busy: false },
            "orders" => Body::Orders(None),
            "ticket" => {
                self.follow(spec(Kind::Ticker, &exchange, &symbol), cx, |me, f, _| {
                    if let (Body::Ticket(t), Feed::Ticker(x)) = (&mut me.body, f) {
                        t.ticker = Some(x);
                    }
                });
                let (size, limit) = (input(window, cx, "", "", false), input(window, cx, "", "", false));
                let _typed = [cx.observe(&size, |_, _, cx| cx.notify()), cx.observe(&limit, |_, _, cx| cx.notify())];
                Body::Ticket(Box::new(Ticket { account: text(&p, "account"), side: Side::Buy, kind: OrderType::Market, size, limit, ticker: None, busy: false, result: None, _typed }))
            }
            "panel" => Body::Panel(None),
            _ => Body::Plain,
        };
        match self.spec.kind.as_str() {
            "chart" => self.draw_candles(cx),
            "panel" => self.run_panel(cx),
            _ => {}
        }
    }

    fn follow(&mut self, s: InputSpec, cx: &mut Context<Self>, apply: impl Fn(&mut Self, Feed, &mut Context<Self>) + 'static) {
        let mut feed = engine(cx).markets.listen(&s);
        self.tasks.push(cx.spawn(async move |this, cx| {
            loop {
                if let Some(v) = feed.value()
                    && this.update(cx, |me, cx| { apply(me, v, cx); cx.notify() }).is_err()
                {
                    return;
                }
                if !feed.changed().await {
                    return;
                }
                cx.background_executor().timer(REDRAW).await;
            }
        }));
    }

    fn poll<R: Send + 'static, F: Future<Output = anyhow::Result<R>> + Send + 'static>(&mut self, ms: u64, cx: &mut Context<Self>, ask: impl Fn(Arc<Engine>) -> F + 'static, apply: impl Fn(&mut Self, Result<R, String>, &mut Context<Self>) + 'static) {
        let e = engine(cx);
        self.tasks.push(cx.spawn(async move |this, cx| {
            loop {
                let r = tokio::spawn(ask(e.clone())).await.unwrap_or_else(|e| Err(anyhow!("{e}"))).map_err(|e| e.to_string());
                if this.update(cx, |me, cx| { apply(me, r, cx); cx.notify() }).is_err() {
                    return;
                }
                cx.background_executor().timer(Duration::from_millis(ms)).await;
            }
        }));
    }

    fn quote(&mut self, i: usize, f: Feed, cx: &mut Context<Self>) {
        let (Body::Quotes(q), Feed::Ticker(t)) = (&mut self.body, f) else { return };
        let before = q[i].ticker.as_ref().map(|t| t.last);
        if let Some(b) = before.filter(|b| *b != t.last) {
            q[i].flash = Some(t.last > b);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                let _ = this.update(cx, |me, cx| {
                    if let Body::Quotes(q) = &mut me.body
                        && let Some(q) = q.get_mut(i)
                    {
                        q.flash = None;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        q[i].ticker = Some(t);
    }

    fn draw_candles(&mut self, cx: &mut Context<Self>) {
        let Body::Chart { timeframe, .. } = &self.body else { return };
        let s = InputSpec { timeframe: Some(timeframe.clone()), ..spec(Kind::Candles, &text(&self.spec.props, "exchange"), &text(&self.spec.props, "symbol")) };
        self.follow(s, cx, |me, f, cx| {
            let (Body::Chart { plot, timeframe, .. }, Feed::Candles(rows)) = (&me.body, f) else { return };
            let (exchange, symbol) = (text(&me.spec.props, "exchange"), text(&me.spec.props, "symbol"));
            let e = engine(cx);
            let here: Vec<String> = e.settings().accounts.into_iter().filter(|a| a.exchange == exchange).map(|a| a.id).collect();
            let mut orders = e.orders.recent(500);
            orders.retain(|o| o.intent.symbol == symbol && here.contains(&o.intent.account));
            let timeframe = timeframe.clone();
            plot.update(cx, |plot, cx| plot.set_candles(rows, &orders, &timeframe, cx));
        });
    }
    fn draw_equity(&mut self, cx: &mut Context<Self>) {
        let Body::Curve(plot) = &self.body else { return };
        let line = Line { label: "Total".into(), color: pal(cx).accent, points: engine(cx).equity() };
        plot.update(cx, |plot, cx| plot.set_lines(vec![line], cx));
    }
    fn draw_metric(&mut self, cx: &mut Context<Self>) {
        let (rows, p) = (engine(cx).strategies.history(&text(&self.spec.props, "strategy")), pal(cx));
        let mut keys = list(&self.spec.props, "keys", &[]);
        if keys.is_empty() {
            keys = rows.last().map(|r| r.1.keys().cloned().collect()).unwrap_or_default();
        }
        let lines: Vec<Line> = keys.iter().take(4).enumerate().map(|(i, k)| Line { label: words(k), color: p.s[i], points: rows.iter().filter_map(|r| Some((r.0, *r.1.get(k)?))).filter(|x| x.1.is_finite()).collect() }).collect();
        if let Body::Metric { plot, names } = &mut self.body {
            *names = lines.iter().map(|l| (l.label.clone(), l.color)).collect();
            plot.update(cx, |plot, cx| plot.set_lines(lines, cx));
        }
    }

    fn run_panel(&mut self, cx: &mut Context<Self>) {
        let e = engine(cx);
        let Ok(spec) = e.panel(&text(&self.spec.props, "id")) else { return };
        let run = panels::run(&e, &self.desk, spec.code);
        let mut view = run.view.clone();
        self.body = Body::Panel(Some(Box::new(Panel { version: spec.version, run, inputs: HashMap::new(), plots: vec![] })));
        self.tasks = vec![cx.spawn(async move |this, cx| {
            while view.changed().await.is_ok() {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
                cx.background_executor().timer(REDRAW).await;
            }
        })];
    }

    fn hear(&mut self, e: &Event, cx: &mut Context<Self>) {
        let Event::Changed(part) = e else {
            if let (Event::Metric(id), Body::Metric { .. }) = (e, &self.body)
                && *id == text(&self.spec.props, "strategy")
            {
                self.draw_metric(cx);
                cx.notify();
            }
            return;
        };
        let mine = match self.spec.kind.as_str() {
            "portfolio" | "ticket" => *part == Part::Accounts,
            "orders" => matches!(part, Part::Orders | Part::Accounts),
            "strategy" => *part == Part::Strategies,
            "news" => *part == Part::News,
            "watches" => *part == Part::Watches,
            "equity" if *part == Part::Equity => {
                self.draw_equity(cx);
                true
            }
            "panel" if *part == Part::Panels => {
                let now = engine(cx).panel(&text(&self.spec.props, "id")).map(|p| p.version).ok();
                if !matches!(&self.body, Body::Panel(Some(p)) if Some(p.version) == now) {
                    self.run_panel(cx);
                }
                true
            }
            _ => false,
        };
        if mine {
            cx.notify();
        }
    }
}

/// Asks about each item at the same time.
async fn futures_join<T: Send + 'static, R: Send + 'static, F: Future<Output = R> + Send + 'static>(items: Vec<T>, ask: impl Fn(T) -> F) -> Vec<R> {
    let running: Vec<_> = items.into_iter().map(|i| tokio::spawn(ask(i))).collect();
    let mut out = vec![];
    for r in running {
        out.extend(r.await.ok());
    }
    out
}

// ---- Drawing ----

/// One cell of a table: what is in it and how wide it is compared with the others.
struct Cell(f32, bool, AnyElement);
fn left(w: f32, e: impl IntoElement) -> Cell {
    Cell(w, false, e.into_any_element())
}
fn right(w: f32, e: impl IntoElement) -> Cell {
    Cell(w, true, e.into_any_element())
}
fn cells(p: &Palette, cells: Vec<Cell>, first: bool) -> Div {
    div().flex().gap(px(10.)).py(px(5.)).when(!first, |d| d.border_t_1().border_color(p.line))
        .children(cells.into_iter().map(|Cell(w, r, e)| div().flex_grow(w).flex_shrink(1.).flex_basis(px(0.)).min_w_0().when(r, |d| d.flex().flex_col().items_end().text_right()).child(e)))
}
fn head(p: &Palette, names: &[(f32, bool, &str)]) -> Div {
    let row = names.iter().map(|(w, r, n)| Cell(*w, *r, div().whitespace_nowrap().child(n.to_string()).into_any_element())).collect();
    cells(p, row, true).font_family(p.num.clone()).font_weight(FontWeight::SEMIBOLD).text_size(p.size(12.)).text_color(p.muted)
}
fn two(p: &Palette, a: impl IntoElement, b: impl Into<SharedString>) -> Div {
    div().child(a).child(small(p).child(b.into()))
}
fn env_tag(p: &Palette, env: Env) -> Div {
    tag(p, match env { Env::Live => "Real money", Env::Paper => "Paper", Env::Demo => "Demo", Env::Sandbox => "Testnet" }, env == Env::Live)
}
fn foot(p: &Palette, t: impl Into<SharedString>) -> Div {
    small(p).pt(px(8.)).child(t.into())
}
fn waiting<T>(p: &Palette, r: &Polled<T>) -> Option<Div> {
    match r {
        None => Some(empty(p, "Waiting for the first update…")),
        Some(Err(e)) => Some(empty(p, e.clone())),
        Some(Ok(_)) => None,
    }
}
fn strs(items: &[&'static str]) -> Vec<(String, SharedString, Option<Hsla>)> {
    items.iter().map(|s| (s.to_string(), SharedString::from(*s), None)).collect()
}

impl WidgetView {
    fn chart(&self, p: &Palette, cx: &mut Context<Self>) -> Div {
        let Body::Chart { timeframe, plot, ticker } = &self.body else { return div() };
        let t = ticker.clone().unwrap_or_default();
        let ready = plot.read(cx).len() > 0;
        col().size_full()
            .child(row().gap(px(10.)).px(px(12.)).pb(px(4.))
                .child(num(p, price(ticker.as_ref().map(|t| t.last), None)).font_weight(FontWeight::SEMIBOLD).text_size(p.size(19.)))
                .when_some(t.change_pct, |d, c| d.child(num(p, signed(c, 2, "%")).text_color(p.tone(c))))
                .child(div().flex_1())
                .child(segments("size", p, &strs(&["1m", "5m", "15m", "1h", "4h", "1d"]), Some(timeframe), false, picked(cx, |me, v: &String, _, cx| {
                    let v = v.clone();
                    if let Body::Chart { timeframe, plot, .. } = &mut me.body {
                        (*timeframe, *plot) = (v, cx.new(|_| Plot::candles()));
                    }
                    me.tasks.truncate(1); // the price stream stays
                    me.draw_candles(cx);
                    cx.notify();
                }))))
            .child(div().flex_1().min_h_0().child(if ready { plot.clone().into_any_element() } else { empty(p, "Waiting for the first update…").px(px(12.)).into_any_element() }))
    }

    fn book(&self, p: &Palette, cx: &mut Context<Self>) -> Div {
        let Body::Book { book, height } = &self.body else { return div() };
        let Some(book) = book else { return empty(p, "Waiting for the first update…").px(px(12.)) };
        let depth = (((f32::from(*height) - 30.0) / 2.0 / 19.0) as usize).max(3);
        let side = |levels: &[[f64; 2]]| {
            let mut sum = 0.0;
            levels.iter().take(depth).map(|[p, a]| { sum += a; (*p, *a, sum) }).collect::<Vec<_>>()
        };
        let (bids, asks) = (side(&book.bids), side(&book.asks));
        let most = bids.last().map_or(0.0, |l| l.2).max(asks.last().map_or(0.0, |l| l.2)).max(1e-12);
        let digits = decimals(bids.iter().chain(&asks).map(|l| l.0));
        let level = |(price_, size, sum): &(f64, f64, f64), color: Hsla| {
            row().relative().justify_between().px(px(12.)).h(px(19.)).line_height(px(19.)).font_family(p.num.clone())
                .child(div().absolute().right_0().top(px(1.)).bottom(px(1.)).w(relative((sum / most) as f32)).bg(color.opacity(0.14)))
                .child(div().text_color(color).child(price(Some(*price_), Some(digits)))).child(amount(*size))
        };
        let (bid, ask) = (bids.first().map(|l| l.0), asks.first().map(|l| l.0));
        let spread = (ask.unwrap_or(0.0) / bid.unwrap_or(1.0) - 1.0) * 10_000.0;
        let me = cx.entity().downgrade();
        col().relative().size_full().justify_center()
            .child(canvas(|_, _, _| (), move |b, _, _, cx| {
                let _ = me.update(cx, |me, cx| {
                    if let Body::Book { height, .. } = &mut me.body
                        && *height != b.size.height
                    {
                        *height = b.size.height;
                        cx.notify();
                    }
                });
            }).absolute().inset_0())
            .children(asks.iter().rev().map(|l| level(l, p.down)))
            .child(row().justify_between().px(px(12.)).py(px(2.)).font_family(p.num.clone()).text_size(p.size(15.)).child(price(bid, Some(digits))).child(small(p).child(format!("spread {spread:.2} bps"))))
            .children(bids.iter().map(|l| level(l, p.up)))
    }

    fn watchlist(&self, p: &Palette) -> Div {
        let Body::Quotes(quotes) = &self.body else { return div() };
        col().child(head(p, &[(1.6, false, "Market"), (1.2, true, "Last"), (0.9, true, "24 h"), (0.9, true, "Volume")])).children(quotes.iter().map(|q| {
            let t = q.ticker.as_ref();
            let change = t.and_then(|t| t.change_pct);
            cells(p, vec![
                left(1.6, two(p, q.label.clone(), venue(&q.exchange))),
                right(1.2, num(p, price(t.map(|t| t.last), None)).when_some(q.flash, |d, up| d.text_color(if up { p.up } else { p.down }))),
                right(0.9, num(p, change.map_or("–".into(), |c| signed(c, 2, "%"))).text_color(p.tone(change.unwrap_or(0.0)))),
                right(0.9, num(p, t.and_then(|t| t.volume_usd).filter(|v| *v > 0.0).map_or("–".into(), amount)).text_color(p.muted)),
            ], false)
        }))
    }

    fn arbitrage(&self, p: &Palette) -> Div {
        let Body::Arbitrage(polled) = &self.body else { return div() };
        let Some(Ok(rows)) = polled else { return waiting(p, polled).unwrap_or(div()) };
        let scale = rows.iter().filter_map(|r| r.best.as_ref()).map(|b| b.net_bps.abs()).fold(10.0, f64::max);
        let exchanges: Vec<String> = list(&self.spec.props, "exchanges", &["okx", "kucoin"]).iter().map(|e| venue(e)).collect();
        let size = rows.first().map_or(1000.0, |r| r.size_usd);
        col().child(head(p, &[(1.2, false, "Market"), (1., false, "Buy"), (1., false, "Sell"), (0.6, true, "Gap"), (0.6, true, "Fees"), (1.8, true, "Net after fees")]))
            .children(rows.iter().map(|r| {
                let Some(b) = &r.best else {
                    let why = r.venues.iter().find_map(|v| v.error.clone()).unwrap_or("No two exchanges have a fresh book".into());
                    return cells(p, vec![left(1.2, bold(r.symbol.clone())), left(5., div().text_color(p.muted).child(why))], false);
                };
                let share = (b.net_bps.abs() / scale * 0.5) as f32;
                let bar = div().relative().w(px(90.)).h(px(6.)).child(div().absolute().left(px(45.)).w(px(1.)).h_full().bg(p.muted))
                    .child(div().absolute().h_full().w(relative(share)).bg(p.tone(b.net_bps)).map(|d| if b.net_bps > 0.0 { d.left(relative(0.5)) } else { d.right(relative(0.5)) }));
                cells(p, vec![
                    left(1.2, bold(r.symbol.clone())), left(1., two(p, venue(&b.buy), price(Some(b.ask), None))), left(1., two(p, venue(&b.sell), price(Some(b.bid), None))),
                    right(0.6, num(p, signed(b.gross_bps, 1, ""))), right(0.6, num(p, signed(-b.fees_bps, 1, "")).text_color(p.muted)),
                    right(1.8, row().gap(px(10.)).child(bar).child(num(p, signed(b.net_bps, 1, "")).font_weight(FontWeight::SEMIBOLD).text_color(p.tone(b.net_bps)))),
                ], false).when(b.net_bps > 0.0, |d| d.bg(p.up.opacity(0.09)))
            }))
            .child(foot(p, format!("In basis points (100 bps = 1%) for {} through the book, checked every 2 s on {}.", usd(size, 0), exchanges.join(", "))))
    }

    fn compare(&self, p: &Palette) -> Div {
        let Body::Compare { result, plot } = &self.body else { return div() };
        let Some(Ok(c)) = result else { return waiting(p, result).unwrap_or(div()).px(px(12.)) };
        let names: Vec<_> = c.series.iter().enumerate().map(|(i, s)| (format!("{} {}", s.label, signed(s.change_pct, 1, "%")), p.s[i % 4])).collect();
        let timeframe = Some(text(&self.spec.props, "timeframe")).filter(|t| !t.is_empty()).unwrap_or("1h".into());
        col().size_full()
            .children(c.pairs.iter().map(|x| {
                let lead = x.lead.as_ref().map_or(String::new(), |l| format!(". {l}"));
                div().flex().items_baseline().gap(px(6.)).px(px(12.)).pb(px(4.)).child(num(p, signed(x.correlation, 2, "")).flex_none().font_weight(FontWeight::SEMIBOLD).text_size(p.size(19.)))
                    .child(div().flex_1().min_w_0().child(format!("{} and {}: {}{lead}", x.label, x.against, x.reading)))
            }))
            .children(c.warnings.iter().map(|w| div().px(px(12.)).pb(px(4.)).text_color(p.accent).child(w.clone())))
            .child(legend(p, &names)).child(div().flex_1().min_h_0().child(plot.clone()))
            .child(small(p).px(px(12.)).pt(px(4.)).pb(px(8.)).child(format!("Start of the period = 100. Correlation of {} moves of {timeframe}: 0 is unrelated, 1 is identical.", c.bars - 1)))
    }

    fn funding(&self, p: &Palette) -> Div {
        let Body::Funding(polled) = &self.body else { return div() };
        let Some(Ok(rows)) = polled else { return waiting(p, polled).unwrap_or(div()) };
        let (symbols, exchanges) = (list(&self.spec.props, "symbols", &["BTC/USDT:USDT", "ETH/USDT:USDT"]), list(&self.spec.props, "exchanges", &["okx", "kucoin"]));
        let yearly = |e: &str, s: &str| rows.iter().find(|r| r.exchange == e && r.symbol == s)?.rate.as_ref().map(|f| f.annual_pct);
        let most = rows.iter().filter_map(|r| r.rate.as_ref()).map(|f| f.annual_pct.abs()).fold(5.0, f64::max);
        let names: Vec<String> = exchanges.iter().map(|e| venue(e)).collect();
        let mut heads = vec![(1., false, "Perpetual")];
        heads.extend(names.iter().map(|n| (1., true, n.as_str())));
        heads.push((1., true, "Spread"));
        col().child(head(p, &heads)).children(symbols.iter().map(|s| {
            let all: Vec<f64> = exchanges.iter().filter_map(|e| yearly(e, s)).collect();
            let mut line = vec![left(1., bold(base(s).to_string()))];
            line.extend(exchanges.iter().map(|e| {
                let v = yearly(e, s);
                right(1., num(p, v.map_or("–".into(), |v| signed(v, 1, "%"))).w_full().px(px(8.)).when_some(v, |d, v| d.bg((if v >= 0.0 { p.up } else { p.down }).opacity((v.abs() / most * 0.34) as f32))))
            }));
            let spread = all.iter().copied().fold(f64::MIN, f64::max) - all.iter().copied().fold(f64::MAX, f64::min);
            line.push(right(1., num(p, if all.len() > 1 { format!("{spread:.1}%") } else { "–".into() })));
            cells(p, line, false)
        })).child(foot(p, "Yearly rate at the current funding. Longs pay shorts when positive."))
    }

    fn portfolio(&self, p: &Palette, e: &Engine) -> Div {
        col().gap(px(14.)).children(e.orders.views().into_iter().map(|a| {
            let day = if a.day_start_usd > 0.0 { a.equity_usd - a.day_start_usd } else { 0.0 };
            let mut held: Vec<_> = a.balances.iter().filter(|b| b.usd >= 0.01 || b.total > 0.0).collect();
            held.sort_by(|x, y| y.usd.total_cmp(&x.usd));
            let mut first = true;
            let mut top = || std::mem::take(&mut first);
            col().child(row().gap(px(8.)).child(bold(a.name.clone())).child(env_tag(p, a.env)).child(div().flex_1()).child(num(p, usd(a.equity_usd, 2)).font_weight(FontWeight::SEMIBOLD)).child(num(p, signed(day, 2, "")).text_color(p.tone(day))))
                .when_some(a.error.clone(), |d, e| d.child(error(p, e)))
                .when(!held.is_empty(), |d| d.child(div().flex().gap(px(2.)).h(px(5.)).mt(px(6.)).mb(px(2.)).children(held.iter().enumerate().map(|(i, b)| div().flex_grow(b.usd.max(0.0) as f32).flex_basis(px(0.)).min_w(px(2.)).h_full().bg(p.s[i % 4])))))
                .children(held.iter().take(8).map(|b| cells(p, vec![left(1.4, b.asset.clone()), right(1., num(p, amount(b.total))), right(1., num(p, usd(b.usd, 2)).text_color(p.muted))], top())).collect::<Vec<_>>())
                .children(a.positions.iter().map(|x| cells(p, vec![
                    left(1.4, two(p, short(&x.symbol).to_string(), format!("{} from {}", if x.amount > 0.0 { "long" } else { "short" }, price(Some(x.entry), None)))),
                    right(1., num(p, amount(x.amount))), right(1., num(p, signed(x.unrealized_usd, 2, "")).text_color(p.tone(x.unrealized_usd))),
                ], top())).collect::<Vec<_>>())
        }))
    }

    fn orders(&self, p: &Rc<Palette>, e: &Engine, cx: &mut Context<Self>) -> Div {
        let Body::Orders(failed) = &self.body else { return div() };
        let (mut orders, accounts) = (e.orders.recent(100), e.settings().accounts);
        if orders.is_empty() {
            return empty(p, "No orders yet.");
        }
        orders.sort_by_key(|o| -o.time);
        col().when_some(failed.clone(), |d, f| d.child(error(p, f)))
            .child(head(p, &[(0.7, false, "Time"), (1.8, false, "Order"), (0.9, true, "Price"), (0.9, true, "Value"), (0.7, false, "Status"), (1.9, false, "Placed by")]))
            .children(orders.into_iter().map(|o| {
                let buy = o.intent.side == Side::Buy;
                let account = accounts.iter().find(|a| a.id == o.intent.account).map_or(o.intent.account.clone(), |a| a.name.clone());
                let what = row().flex_wrap().gap(px(4.)).child(div().text_color(if buy { p.up } else { p.down }).child(if buy { "Buy" } else { "Sell" })).child(num(p, amount(o.intent.amount))).child(short(&o.intent.symbol).to_string());
                let id = o.id.clone();
                let status = if o.status == OrderStatus::Open {
                    link(SharedString::from(format!("cancel-{id}")), "Cancel", p).on_click(cx.listener(move |_, _, _, cx| {
                        let (e, id) = (engine(cx), id.clone());
                        act(cx, async move { e.orders.cancel(&id).await }, |me, r, _| me.body = Body::Orders(r.err().map(|e| e.to_string())));
                    })).into_any_element()
                } else {
                    div().text_color(if o.status == OrderStatus::Rejected { p.down } else { p.muted }).child(o.status.to_string()).into_any_element()
                };
                let why = [Some(o.intent.reason.clone()), o.error.clone()].into_iter().flatten().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n");
                let line = cells(p, vec![
                    left(0.7, num(p, clock(o.time)).text_color(p.muted)), left(1.8, two(p, what, account)), right(0.9, num(p, price(o.average.or(o.intent.price), None))),
                    right(0.9, num(p, usd(o.value_usd, 2))), left(0.7, status), left(1.9, div().text_color(p.muted).child(o.source.clone())),
                ], false).id(SharedString::from(o.id.clone()));
                hint(line, why)
            }))
    }

    fn strategy(&self, p: &Rc<Palette>, e: &Engine, cx: &mut Context<Self>) -> Div {
        let Body::Strategy { code: show, error: failed, busy } = &self.body else { return div() };
        let Ok(s) = e.strategies.get(&text(&self.spec.props, "id")) else { return empty(p, "This strategy was removed.") };
        let running = s.status == Run::Running;
        let (label, color) = match s.status { Run::Running => ("Running", p.up), Run::Error => ("Failed", p.down), Run::Stopped => ("Stopped", p.text) };
        let id = s.id.clone();
        let bar = row().gap(px(10.)).child(bold(label).text_color(color)).child(div().flex_1())
            .child(link("code", if *show { "Hide code" } else { "Code" }, p).on_click(cx.listener(|me, _, _, cx| {
                if let Body::Strategy { code, .. } = &mut me.body {
                    *code = !*code;
                }
                cx.notify();
            })))
            .child(unless(*busy, button("run", if running { "Stop" } else { "Start" }, p), cx.listener(move |me, _, _, cx| {
                let (e, id) = (engine(cx), id.clone());
                me.body = Body::Strategy { code: false, error: None, busy: true };
                act(cx, async move { if running { e.strategies.stop(&id, None, false); Ok(()) } else { e.strategies.start(&id).map(|_| ()) } }, |me, r, _| me.body = Body::Strategy { code: false, error: r.err().map(|e| e.to_string()), busy: false });
            })));
        let d = col().gap(px(6.)).child(bar).when_some(failed.clone().or(s.error.clone()), |d, e| d.child(error(p, e)));
        if *show {
            return d.child(code("source", p, s.code.clone()));
        }
        d.child(div().text_color(p.muted).child(format!("{} Checked {} times, placed {} orders.", s.description, s.ticks, s.orders)))
            .child(div().flex().flex_wrap().gap_x(px(22.)).gap_y(px(6.)).children(s.metrics.iter().map(|(k, v)| {
                let v = v.as_f64().map_or_else(|| v.as_str().map_or(v.to_string(), String::from), number);
                div().child(small(p).child(words(k))).child(num(p, v).text_size(p.size(16.)))
            })))
            .when_some(s.backtest.as_ref(), |d, b| d.child(backtest(p, b, s.version)))
            .child(col().border_t_1().border_color(p.line).pt(px(6.)).text_size(p.size(12.5)).font_family(p.num.clone())
                .children(s.log.iter().rev().take(60).map(|l| div().flex().gap(px(10.)).child(div().flex_none().text_color(p.muted).child(clock(l.time))).child(div().flex_1().min_w_0().child(l.text.clone())))))
    }

    fn news(&self, p: &Rc<Palette>, e: &Engine) -> Div {
        let query = text(&self.spec.props, "query");
        let items = e.news.search(&query, 40);
        if items.is_empty() {
            let asked: Vec<&str> = query.split([' ', ',']).filter(|w| !w.is_empty()).collect();
            return empty(p, if asked.is_empty() { "Loading headlines…".into() } else { format!("No recent headline mentions {}.", asked.join(" or ")) });
        }
        col().children(items.into_iter().enumerate().map(|(i, n)| {
            let url = n.url.clone();
            div().py(px(7.)).when(i > 0, |d| d.border_t_1().border_color(p.line))
                .child(press(SharedString::from(n.id.clone()), &n.title).hover(|s| s.underline()).child(n.title.clone()).on_click(move |_, _, cx| {
                    if url.starts_with("https://") {
                        cx.open_url(&url);
                    }
                }))
                .child(small(p).child(format!("{}, {}", n.source, ago(n.time))))
        }))
    }

    fn ticket(&self, p: &Rc<Palette>, e: &Engine, cx: &mut Context<Self>) -> Div {
        let Body::Ticket(t) = &self.body else { return div() };
        let (exchange, symbol) = (text(&self.spec.props, "exchange"), text(&self.spec.props, "symbol"));
        let fits: Vec<AccountConfig> = e.settings().accounts.into_iter().filter(|a| a.exchange == exchange).collect();
        let Some(chosen) = fits.iter().find(|a| a.id == t.account || a.name == t.account).or(fits.first()).cloned() else {
            return empty(p, format!("No account trades on {}. Add one in Settings.", venue(&exchange)));
        };
        let set = |f: fn(&mut Ticket, &J)| {
            move |me: &mut Self, v: &J, _: &mut Window, cx: &mut Context<Self>| {
                if let Body::Ticket(t) = &mut me.body {
                    f(t, v);
                }
                cx.notify();
            }
        };
        let (size, limit) = (number_of(&t.size, cx), number_of(&t.limit, cx));
        let cost = size * if t.kind == OrderType::Limit { limit } else { t.ticker.as_ref().map_or(0.0, |t| t.last) };
        let word = if t.side == Side::Buy { "Buy" } else { "Sell" };
        let label = if cost > 0.0 { format!("{word} {} for about {}", base(&symbol), usd(cost, 2)) } else { format!("{word} {}", base(&symbol)) };
        let intent = OrderIntent { account: chosen.id.clone(), symbol: symbol.clone(), side: t.side, kind: t.kind, amount: size, price: (t.kind == OrderType::Limit).then_some(limit), ..Default::default() };
        let ready = !t.busy && size > 0.0 && (t.kind == OrderType::Market || limit > 0.0);
        let names: Vec<_> = fits.iter().map(|a| (J::from(a.id.clone()), SharedString::from(a.name.clone()), None)).collect();
        let small_label = |l: String, f: AnyElement| col().gap(px(3.)).child(small(p).child(l)).child(f);
        col().gap(px(9.))
            .child(segments("side", p, &[(J::from("buy"), "Buy".into(), Some(p.up)), (J::from("sell"), "Sell".into(), Some(p.down))], Some(&J::from(t.side.to_string())), true, picked(cx, set(|t, v| t.side = if v == "buy" { Side::Buy } else { Side::Sell }))))
            .child(segments("type", p, &[(J::from("market"), "Market".into(), None), (J::from("limit"), "Limit".into(), None)], Some(&J::from(t.kind.to_string())), true, picked(cx, set(|t, v| t.kind = if v == "limit" { OrderType::Limit } else { OrderType::Market }))))
            .when(fits.len() > 1, |d| d.child(small_label("Account".into(), segments("account", p, &names, Some(&J::from(chosen.id.clone())), true, picked(cx, set(|t, v| t.account = v.as_str().unwrap_or_default().into()))).into_any_element())))
            .child(small_label(format!("Amount, {}", base(&symbol)), text_field(&t.size, p).into_any_element()))
            .when(t.kind == OrderType::Limit, |d| d.child(small_label(format!("Price, now {}", price(t.ticker.as_ref().map(|t| t.last), None)), text_field(&t.limit, p).into_any_element())))
            .child(unless(!ready, primary("send", label, p).text_center(), cx.listener(move |me, _, _, cx| {
                let (e, intent) = (engine(cx), intent.clone());
                if let Body::Ticket(t) = &mut me.body {
                    if t.busy {
                        return;
                    }
                    (t.busy, t.result) = (true, None);
                }
                act(cx, async move { e.order(intent).await }, |me, r, _| {
                    let Body::Ticket(t) = &mut me.body else { return };
                    t.busy = false;
                    t.result = Some(match r {
                        Err(e) => Err(e.to_string()),
                        Ok(r) if r.status == OrderStatus::Rejected => Err(r.error.unwrap_or("Rejected".into())),
                        Ok(r) if r.status == OrderStatus::Filled => Ok(format!("Filled at {}", price(r.average, None))),
                        Ok(_) => Ok("Resting in the book".into()),
                    });
                });
                cx.notify();
            })))
            .child(row().gap(px(6.)).pt(px(4.)).child(env_tag(p, chosen.env)).child(small(p).child(chosen.name.clone())))
            .when_some(t.result.clone(), |d, r| d.child(match r { Ok(t) => div().text_color(p.up).child(t), Err(t) => error(p, t) }))
    }

    fn prediction(&self, p: &Palette) -> Div {
        let Body::Quotes(quotes) = &self.body else { return div() };
        let title = text(&self.spec.props, "title");
        col().when(!title.is_empty(), |d| d.child(bold(title))).children(quotes.iter().map(|q| {
            let side = |s: fn(&Book) -> &Vec<[f64; 2]>| q.book.as_ref().and_then(|b| s(b).first().map(|l| l[0]));
            let (bid, ask) = (side(|b| &b.bids), side(|b| &b.asks));
            let mid = bid.zip(ask).map(|(b, a)| (a + b) / 2.0).or(bid).or(ask);
            col().gap(px(3.)).py(px(7.))
                .child(row().justify_between().gap(px(10.)).child(q.label.clone()).child(num(p, mid.map_or("–".into(), |m| format!("{:.1}%", m * 100.0))).font_weight(FontWeight::SEMIBOLD).text_size(p.size(16.))))
                .child(div().h(px(5.)).bg(p.raised).child(div().h_full().w(relative(mid.unwrap_or(0.0).clamp(0.0, 1.0) as f32)).bg(p.s[1])))
                .child(small(p).font_family(p.num.clone()).child(format!("buy {}, sell {}", price(ask, None), price(bid, None))))
        }))
    }

    fn watches(&self, p: &Rc<Palette>, e: &Engine) -> Div {
        let mut all = e.watches.all();
        all.retain(|w| w.desk_id == self.desk);
        if all.is_empty() {
            return empty(p, "Nothing is being watched. Ask for something like “tell me when BTC drops 3% in an hour”.");
        }
        col().children(all.into_iter().enumerate().map(|(i, w)| {
            let what = match &w.condition {
                Condition::Price { symbol, op, value, .. } => format!("{symbol} {op} {value}"),
                Condition::Move { symbol, pct, minutes, .. } => format!("{symbol} moves {pct}% in {minutes} min"),
                Condition::Every { minutes } => format!("every {minutes} min"),
                Condition::Daily { time } => format!("daily at {time}"),
                Condition::News { keywords } => format!("news: {}", keywords.join(", ")),
                Condition::Mcp { server, event, .. } => format!("{server}: {event}"),
            };
            let id = w.id.clone();
            cells(p, vec![
                left(2., two(p, w.name.clone(), what).when_some(w.error.clone(), |d, e| d.child(small(p).text_color(p.down).child(e)))),
                left(1., div().text_color(p.muted).child(if w.action == WatchAction::Wake { "wakes the AI" } else { "tells you" }).when_some(w.last_fired, |d, t| d.child(small(p).child(format!("last {}", ago(t)))))),
                right(0.6, link(SharedString::from(id.clone()), "Remove", p).on_click(move |_, _, cx| drop(engine(cx).watches.remove(&id)))),
            ], i == 0)
        }))
    }

    fn panel(&mut self, p: &Rc<Palette>, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let Body::Panel(Some(panel)) = &mut self.body else { return empty(p, "This panel was removed.").px(px(12.)) };
        let view = panel.run.view.borrow().clone();
        let mut next_plot = 0;
        let tree = draw_node(&view.tree, p, panel, &mut next_plot, window, cx);
        panel.plots.truncate(next_plot.max(1));
        let (id, desk) = (text(&self.spec.props, "id"), self.desk.clone());
        col().size_full().child(div().id("panel").flex_1().min_h_0().overflow_y_scroll().px(px(12.)).pb(px(10.)).child(tree)).when_some(view.error, |d, e| {
            let ask = format!("The panel {id} shows this error: {}. Please fix it.", types::cut(&e, 200));
            d.child(row().flex_wrap().gap(px(8.)).px(px(12.)).py(px(4.)).child(error(p, types::cut(&e, 200))).child(link("fix", "Ask the AI to fix it", p).on_click(move |_, _, cx| drop(engine(cx).chat(&desk, &ask)))))
        })
    }
}

/// Shows a longer explanation when the pointer rests on something.
fn hint(d: Stateful<Div>, text: String) -> Stateful<Div> {
    if text.is_empty() { d } else { d.tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(text.clone()).build(window, cx)) }
}

fn backtest(p: &Palette, b: &BacktestResult, version: u32) -> Div {
    let old = if b.version != version { " (an older version of the code)" } else { "" };
    col().my(px(6.)).child(bold(format!("Backtest, {} candles of {}{old}", b.bars, b.timeframe)))
        .child(head(p, &[(1., false, ""), (1., true, "Return"), (1., true, "Holding"), (1.1, true, "Worst drop"), (0.8, true, "Trades")]))
        .children([("All", &b.full), ("Last 30%", &b.out_of_sample)].into_iter().map(|(name, r)| cells(p, vec![
            left(1., name), right(1., num(p, signed(r.return_pct, 1, "%")).text_color(p.tone(r.return_pct))), right(1., num(p, signed(r.hold_pct, 1, "%"))), right(1.1, num(p, format!("{:.1}%", r.max_drawdown_pct))), right(0.8, num(p, r.trades.to_string())),
        ], false)))
        .children(b.warnings.iter().map(|w| div().text_color(p.accent).child(w.clone())))
}

fn draw_node(n: &Node, p: &Rc<Palette>, panel: &mut Panel, next_plot: &mut usize, window: &mut Window, cx: &mut Context<WidgetView>) -> AnyElement {
    let color = |c: &Option<String>| c.as_deref().map(|c| p.named(c));
    match n.t.as_str() {
        "text" => div().when_some(n.size, |d, s| d.text_size(p.size(s.clamp(9., 60.))).line_height(relative(1.25))).when_some(color(&n.color), |d, c| d.text_color(c)).when(n.bold, |d| d.font_weight(FontWeight::SEMIBOLD)).child(n.text.clone()).into_any_element(),
        "table" => {
            let numeric = |i: usize| i > 0;
            let heads: Vec<_> = n.heads.iter().enumerate().map(|(i, h)| (1., numeric(i), h.as_str())).collect();
            col().when(!heads.is_empty(), |d| d.child(head(p, &heads))).children(n.rows.iter().enumerate().map(|(r, row)| {
                cells(p, row.iter().enumerate().map(|(i, c)| Cell(1., numeric(i), num(p, c.text.clone()).when_some(color(&c.color), |d, c| d.text_color(c)).into_any_element())).collect(), r == 0 && n.heads.is_empty())
            })).into_any_element()
        }
        "line" => {
            let at = *next_plot;
            *next_plot += 1;
            if panel.plots.len() <= at {
                panel.plots.push(cx.new(|_| Plot::lines(false, |v| price(Some(v), None))));
            }
            let lines = n.series.iter().take(6).enumerate().map(|(i, s)| Line { label: String::new(), color: color(&s.color).unwrap_or(p.s[i % 4]), points: { let mut v: Vec<_> = s.points.iter().map(|q| (q.0 as i64, q.1)).collect(); v.sort_by_key(|q| q.0); v } }).collect();
            panel.plots[at].update(cx, |plot, cx| plot.set_lines(lines, cx));
            div().w_full().h(px(n.height.unwrap_or(140.).clamp(40., 2000.))).child(panel.plots[at].clone()).into_any_element()
        }
        "bar" => div().w_full().h(px(6.)).bg(p.raised).child(div().h_full().w(relative(n.share.clamp(0., 1.))).bg(color(&n.color).unwrap_or(p.s[1]))).into_any_element(),
        "button" => {
            let (send, action) = (panel.run.press.clone(), n.action);
            let inputs = panel.inputs.clone();
            let id = SharedString::from(format!("panel-button-{action}"));
            let b = if n.primary { primary(id, n.text.clone(), p) } else { button(id, n.text.clone(), p) };
            b.on_click(move |_, _, cx| {
                let values = inputs.iter().map(|(k, v)| (k.clone(), text_of(v, cx))).collect();
                let _ = send.send(Press { action, values });
            }).into_any_element()
        }
        "input" => {
            if !panel.inputs.contains_key(&n.name) {
                panel.inputs.insert(n.name.clone(), input(window, cx, n.text.clone(), n.placeholder.clone(), false));
            }
            text_field(&panel.inputs[&n.name], p).into_any_element()
        }
        t => {
            // Inputs are looked up when a button is drawn, so they must exist first.
            for c in &n.children {
                if c.t == "input" && !panel.inputs.contains_key(&c.name) {
                    panel.inputs.insert(c.name.clone(), input(window, cx, c.text.clone(), c.placeholder.clone(), false));
                }
            }
            let kids: Vec<AnyElement> = n.children.iter().map(|c| {
                let e = draw_node(c, p, panel, next_plot, window, cx);
                if t == "row" && (c.grow || matches!(c.t.as_str(), "table" | "line" | "bar" | "input" | "col")) { div().flex_1().min_w_0().child(e).into_any_element() } else { e }
            }).collect();
            let gap = px(n.gap.unwrap_or(8.).clamp(0., 60.));
            let d = if t == "row" { div().flex().flex_wrap().items_center().w_full() } else { col().w_full() };
            d.gap(gap).when(n.align.as_deref() == Some("end"), |d| d.justify_end()).when(n.align.as_deref() == Some("center"), |d| d.justify_center()).when(n.align.as_deref() == Some("between"), |d| d.justify_between()).children(kids).into_any_element()
        }
    }
}

impl Render for WidgetView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (p, e) = (pal(cx), engine(cx));
        let kind = self.spec.kind.clone();
        let flush = matches!(kind.as_str(), "chart" | "book" | "equity" | "metric" | "compare" | "panel");
        let body = match kind.as_str() {
            "chart" => self.chart(&p, cx),
            "book" => self.book(&p, cx),
            "watchlist" => self.watchlist(&p),
            "arbitrage" => self.arbitrage(&p),
            "funding" => self.funding(&p),
            "portfolio" => self.portfolio(&p, &e),
            "orders" => self.orders(&p, &e, cx),
            "compare" => self.compare(&p),
            "strategy" => self.strategy(&p, &e, cx),
            "news" => self.news(&p, &e),
            "ticket" => self.ticket(&p, &e, cx),
            "prediction" => self.prediction(&p),
            "watches" => self.watches(&p, &e),
            "panel" => self.panel(&p, window, cx),
            "note" => markdown(&self.spec.id, &p, &text(&self.spec.props, "markdown")),
            "equity" => match &self.body {
                Body::Curve(plot) if plot.read(cx).len() >= 2 => div().size_full().child(plot.clone()),
                _ => empty(&p, "The curve starts after two minutes of recording.").px(px(12.)),
            },
            "metric" => match &self.body {
                Body::Metric { plot, names } if plot.read(cx).len() >= 2 => col().size_full().when(names.len() > 1, |d| d.child(legend(&p, names))).child(div().flex_1().min_h_0().child(plot.clone())),
                _ => empty(&p, "Draws once the strategy has run twice.").px(px(12.)),
            },
            _ => div(),
        };
        let hold = div().size_full();
        if flush { hold.relative().child(div().absolute().inset_0().flex().flex_col().child(body)).into_any_element() } else { hold.child(div().size_full().px(px(12.)).pt(px(2.)).pb(px(10.)).child(body).overflow_y_scrollbar()).into_any_element() }
    }
}
