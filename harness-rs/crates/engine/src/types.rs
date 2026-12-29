//! Everything the engine shares with the interface. Files on disk use the same JSON as the Electron version.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as J};
use std::collections::BTreeMap;

pub type Obj = Map<String, J>;
/// Secrets never enter `Settings`. Keys are "account:<id>", "provider:<id>" and "mcp:<id>".
pub type Secrets = BTreeMap<String, BTreeMap<String, String>>;

macro_rules! data {
    ($($(#[$m:meta])* struct $name:ident { $($(#[$f:meta])* $field:ident: $t:ty),* $(,)? })*) => {$(
        $(#[$m])*
        #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        pub struct $name { $($(#[$f])* pub $field: $t),* }
    )*};
}
macro_rules! words {
    ($($(#[$m:meta])* enum $name:ident { $first:ident $(, $rest:ident)* $(,)? })*) => {$(
        $(#[$m])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "lowercase")]
        pub enum $name { #[default] $first $(, $rest)* }
        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str(&format!("{self:?}").to_lowercase()) }
        }
    )*};
}

words! {
    enum Side { Buy, Sell }
    enum OrderType { Market, Limit }
    enum OrderStatus { Open, Filled, Canceled, Rejected }
    enum Env { Paper, Sandbox, Demo, Live }
    /// ask: every order waits for a click. auto: orders inside the limits go straight through.
    enum Mode { Ask, Auto }
    enum Kind { Ticker, Book, Candles, Funding }
    enum Run { Stopped, Running, Error }
    enum Level { Info, Warn, Critical }
    enum DeskState { Idle, Working, Blocked, Watching }
    enum Role { User, Assistant, Tool, Event, Error }
    enum ToolStatus { Running, Ok, Error }
    enum WatchAction { Notify, Wake }
    enum ApprovalKind { Order, Strategy, Tool }
    enum ProviderKind { Openai, Anthropic }
    enum McpStatus { Connecting, Ready, Error }
}

impl Side {
    pub fn sign(self) -> f64 {
        if self == Side::Buy { 1.0 } else { -1.0 }
    }
}


data! {
    /// Set by the user in Settings. No tool can change these, so the AI cannot widen its own mandate.
    struct Limits {
        mode: Mode,
        max_order_usd: f64,
        max_daily_usd: f64,
        /// Stop opening new risk once the account is down this much since midnight UTC.
        max_daily_loss_usd: f64,
        max_orders_per_minute: f64,
        /// Empty means every market. Accepts "BTC/USDT", "ETH/*" or "*/USDT".
        allowed_symbols: Vec<String>,
    }
    struct AccountConfig {
        id: String,
        name: String,
        exchange: String,
        env: Env,
        limits: Limits,
        #[serde(skip_serializing_if = "Option::is_none")]
        paper_start: Option<BTreeMap<String, f64>>,
    }
    struct OrderIntent {
        account: String,
        symbol: String,
        side: Side,
        #[serde(rename = "type")]
        kind: OrderType,
        amount: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        price: Option<f64>,
        reduce_only: bool,
        post_only: bool,
        reason: String,
    }
    struct OrderRecord {
        #[serde(flatten)]
        intent: OrderIntent,
        id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        exchange_id: Option<String>,
        status: OrderStatus,
        filled: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        average: Option<f64>,
        fee_usd: f64,
        value_usd: f64,
        source: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        time: i64,
    }
    struct Position { symbol: String, amount: f64, entry: f64, mark: f64, unrealized_usd: f64 }
    struct Balance { asset: String, total: f64, free: f64, usd: f64 }
    struct AccountView {
        id: String,
        name: String,
        exchange: String,
        env: Env,
        limits: Limits,
        equity_usd: f64,
        day_start_usd: f64,
        used_today_usd: f64,
        balances: Vec<Balance>,
        positions: Vec<Position>,
        open_orders: Vec<OrderRecord>,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    }
    struct InputSpec {
        id: String,
        kind: Kind,
        exchange: String,
        symbol: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        timeframe: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        limit: Option<usize>,
    }
    struct LogLine { time: i64, text: String }
    struct StrategyView {
        id: String,
        desk_id: String,
        name: String,
        description: String,
        inputs: Vec<InputSpec>,
        accounts: Vec<String>,
        every_seconds: f64,
        params: Obj,
        code: String,
        version: u32,
        status: Run,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        started_at: Option<i64>,
        ticks: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        last_tick: Option<i64>,
        metrics: Obj,
        log: Vec<LogLine>,
        orders: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        backtest: Option<BacktestResult>,
    }
    struct BacktestStats {
        return_pct: f64,
        hold_pct: f64,
        max_drawdown_pct: f64,
        sharpe: f64,
        trades: usize,
        win_rate_pct: f64,
        profit_factor: f64,
        fees_usd: f64,
    }
    struct BacktestResult {
        from: i64,
        to: i64,
        bars: usize,
        timeframe: String,
        full: BacktestStats,
        /// The last 30% of the period, reported alone so a curve fit is visible.
        out_of_sample: BacktestStats,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        equity: Vec<(i64, f64)>,
        warnings: Vec<String>,
        version: u32,
    }
    struct Watch {
        id: String,
        desk_id: String,
        name: String,
        condition: Condition,
        /// notify: tell the user, no AI involved. wake: start an AI turn with `prompt`.
        action: WatchAction,
        #[serde(skip_serializing_if = "Option::is_none")]
        prompt: Option<String>,
        once: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        cooldown_minutes: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        last_fired: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    }
    struct WidgetSpec {
        id: String,
        kind: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        props: Obj,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    }
    struct PanelSpec { id: String, title: String, code: String, version: u32 }
    struct ToolCard {
        name: String,
        label: String,
        status: ToolStatus,
        #[serde(skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    }
    struct ChatItem {
        id: String,
        time: i64,
        role: Role,
        text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        tool: Option<ToolCard>,
    }
    struct Usage { input: u64, output: u64, cached: u64 }
    struct Desk { id: String, name: String, state: DeskState, widgets: Vec<WidgetSpec>, chat: Vec<ChatItem>, usage: Usage }
    struct Line { label: String, value: String }
    struct Approval {
        id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        desk_id: Option<String>,
        kind: ApprovalKind,
        title: String,
        lines: Vec<Line>,
        #[serde(skip_serializing_if = "Option::is_none")]
        code: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        why: Option<String>,
        expires: i64,
    }
    struct Notice {
        id: String,
        time: i64,
        level: Level,
        title: String,
        text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        desk_id: Option<String>,
    }
    struct NewsItem { id: String, time: i64, source: String, title: String, url: String, summary: String }
    struct ProviderConfig {
        id: String,
        name: String,
        kind: ProviderKind,
        #[serde(skip_serializing_if = "Option::is_none")]
        base_url: Option<String>,
        model: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
        /// Tokens of history before the conversation is summarised.
        #[serde(skip_serializing_if = "Option::is_none")]
        context_limit: Option<u64>,
    }
    struct McpServerConfig {
        id: String,
        name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        command: Option<String>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        args: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        url: Option<String>,
    }
    struct McpView { config: McpServerConfig, status: McpStatus, error: Option<String>, tools: usize, events: Vec<String> }
    struct Halted { time: i64, reason: String, by: String }
    struct Settings {
        accounts: Vec<AccountConfig>,
        providers: Vec<ProviderConfig>,
        #[serde(skip_serializing_if = "Option::is_none")]
        active_provider: Option<String>,
        mcp: Vec<McpServerConfig>,
        max_wakes_per_hour: usize,
        #[serde(skip_serializing_if = "Option::is_none")]
        look: Option<Look>,
        #[serde(skip_serializing_if = "Option::is_none")]
        halted: Option<Halted>,
    }
    struct Playbook { name: String, summary: String, own: bool }
    /// A look the AI designed. Data only: named colors and a few fixed styles, so it cannot hide or move anything.
    struct Look { name: String, dark: bool, colors: Colors, font: Font, corners: Corners, surface: Surface }
    struct Colors {
        back: String, bg: String, raised: String, line: String, text: String, muted: String, accent: String, on_accent: String, up: String, down: String,
    }
}
words! {
    enum Font { Standard, Pixel, Mono }
    enum Corners { Round, Square }
    enum Surface { Flat, Blocks, Scanlines }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Condition {
    Price { exchange: String, symbol: String, op: Op, value: f64 },
    Move { exchange: String, symbol: String, pct: f64, minutes: f64 },
    Every { minutes: f64 },
    Daily { time: String },
    News { keywords: Vec<String> },
    Mcp { server: String, event: String, #[serde(default)] arguments: Obj },
}
impl Default for Condition {
    fn default() -> Self {
        Condition::Every { minutes: 60.0 }
    }
}
words! { enum Op { Above, Below } }

impl Colors {
    pub fn list(&self) -> [(&'static str, &str); 10] {
        [("back", &self.back), ("bg", &self.bg), ("raised", &self.raised), ("line", &self.line), ("text", &self.text), ("muted", &self.muted), ("accent", &self.accent), ("onAccent", &self.on_accent), ("up", &self.up), ("down", &self.down)]
    }
}

pub fn rgb(hex: &str) -> Option<[f64; 3]> {
    let h = hex.strip_prefix('#').filter(|h| h.len() == 6 && h.is_ascii())?;
    let at = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(|v| v as f64 / 255.0);
    Some([at(0)?, at(2)?, at(4)?])
}

pub fn contrast(a: &str, b: &str) -> f64 {
    let lum = |hex: &str| {
        let c = rgb(hex).unwrap_or_default().map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
        c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722
    };
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// Prices, warnings and approvals must stay readable whatever the theme. Returns what is wrong, or nothing.
pub fn look_problems(look: &Look) -> Vec<String> {
    let colors = look.colors.list();
    let get = |name: &str| colors.iter().find(|c| c.0 == name).unwrap().1;
    let mut problems: Vec<String> = colors.iter().filter(|c| rgb(c.1).is_none()).map(|c| format!("{} must look like #rrggbb", c.0)).collect();
    if !problems.is_empty() {
        return problems;
    }
    for (a, b, min) in [
        ("text", "bg", 4.5), ("text", "back", 4.5), ("text", "raised", 4.5), ("muted", "bg", 3.5), ("muted", "back", 3.5), ("onAccent", "accent", 4.5),
        ("accent", "bg", 3.0), ("up", "bg", 3.0), ("down", "bg", 3.0), ("down", "back", 3.0),
    ] {
        let c = contrast(get(a), get(b));
        if c < min {
            problems.push(format!("{a} on {b} has contrast {c:.1}, needs {min}"));
        }
    }
    let (u, d) = (rgb(get("up")).unwrap(), rgb(get("down")).unwrap());
    if (0..3).map(|i| (u[i] - d[i]).powi(2)).sum::<f64>().sqrt() < 0.4 {
        problems.push("up and down are too similar to tell apart".into());
    }
    problems
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Significant digits, trailing zeros removed.
pub fn sig(v: f64, digits: usize) -> String {
    if v == 0.0 || !v.is_finite() {
        return "0".into();
    }
    let places = (digits as i32 - 1 - v.abs().log10().floor() as i32).max(0) as usize;
    let s = format!("{v:.places$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

pub fn cut(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}
