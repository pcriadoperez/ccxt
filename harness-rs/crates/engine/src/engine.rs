use crate::agent::chat::{Agent, Turn};
use crate::agent::providers::{Provider, explain};
use crate::agent::tools::external;
use crate::host::{Host, Part};
use crate::markets::Markets;
use crate::mcp::Mcp;
use crate::news::News;
use crate::orders::{Orders, Origin};
use crate::panels;
use crate::store::{Store, uid};
use crate::strategies::Strategies;
use crate::types::*;
use crate::vault::Vault;
use crate::venue;
use crate::watches::Watches;
use anyhow::{Result, anyhow, bail};
use futures::future::BoxFuture;
use serde_json::{Value as J, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

const APPROVAL_MS: i64 = 10 * 60_000;

pub fn paper_limits() -> Limits {
    Limits { mode: Mode::Auto, max_order_usd: 5000.0, max_daily_usd: 1_000_000.0, max_daily_loss_usd: 2000.0, max_orders_per_minute: 60.0, allowed_symbols: vec![] }
}
/// Real accounts start strict. The user loosens them on purpose.
pub fn live_limits() -> Limits {
    Limits { mode: Mode::Ask, max_order_usd: 25.0, max_daily_usd: 250.0, max_daily_loss_usd: 25.0, max_orders_per_minute: 10.0, allowed_symbols: vec![] }
}

/// What the interface hears about. It then reads the part that changed.
#[derive(Clone, Debug)]
pub enum Event {
    Changed(Part),
    /// A piece of an answer that is still being written.
    Delta { desk: String, id: String, text: String },
    Notice(Notice),
    Metric(String),
    Attention(Approval),
}

struct State {
    settings: Settings,
    desks: Vec<Desk>,
    panels: Vec<PanelSpec>,
    notices: Vec<Notice>,
    equity: Vec<(i64, f64)>,
    wakes: Vec<i64>,
    approvals: Vec<(Approval, oneshot::Sender<bool>)>,
    dirty: HashSet<Part>,
}

/// Settings, desks, approvals and messages: what the other parts share.
pub struct Core {
    pub store: Arc<Store>,
    pub vault: Vault,
    s: Mutex<State>,
    events: mpsc::UnboundedSender<Event>,
    engine: OnceLock<Weak<Engine>>,
}

/// Everything except the windows. It runs on its own threads, so a busy interface cannot hold up a strategy.
pub struct Engine {
    pub core: Arc<Core>,
    pub markets: Arc<Markets>,
    pub orders: Arc<Orders>,
    pub strategies: Arc<Strategies>,
    pub watches: Arc<Watches>,
    pub news: Arc<News>,
    pub mcp: Arc<Mcp>,
    agents: Mutex<HashMap<String, Arc<Agent>>>,
}
impl std::ops::Deref for Engine {
    type Target = Core;
    fn deref(&self) -> &Core {
        &self.core
    }
}

fn blank_desk(name: &str) -> Desk {
    Desk { id: uid("desk"), name: name.into(), ..Default::default() }
}

impl Core {
    fn send(&self, e: Event) {
        let _ = self.events.send(e);
    }

    fn engine(&self) -> Option<Arc<Engine>> {
        self.engine.get()?.upgrade()
    }

    /// Some exchanges repeat the signed request in an error. Nothing is shown, stored or sent to a model with a key in it.
    pub fn redact(&self, text: &str) -> String {
        self.vault.values().iter().fold(text.to_string(), |t, v| if t.contains(v.as_str()) { t.replace(v.as_str(), "[hidden]") } else { t })
    }

    pub fn settings(&self) -> Settings {
        self.s.lock().unwrap().settings.clone()
    }

    fn set<T>(&self, f: impl FnOnce(&mut Settings) -> T) -> T {
        let (out, copy) = {
            let mut s = self.s.lock().unwrap();
            let out = f(&mut s.settings);
            (out, s.settings.clone())
        };
        self.store.write("settings.json", &copy);
        self.changed(Part::Settings);
        out
    }

    fn with_desk<T>(&self, id: &str, f: impl FnOnce(&mut Desk) -> T) -> Result<T> {
        let mut s = self.s.lock().unwrap();
        let d = s.desks.iter_mut().find(|d| d.id == id).ok_or_else(|| anyhow!("No such desk"))?;
        Ok(f(d))
    }

    pub fn chat_item(&self, desk: &str, mut item: ChatItem) {
        item.text = self.redact(&item.text);
        if let Some(t) = &mut item.tool {
            t.detail = t.detail.as_ref().map(|d| self.redact(d));
        }
        let _ = self.with_desk(desk, |d| {
            match d.chat.iter_mut().rev().find(|c| c.id == item.id) {
                Some(old) => *old = item,
                None => d.chat.push(item),
            }
            let extra = d.chat.len().saturating_sub(400);
            d.chat.drain(..extra);
        });
        self.changed(Part::Desks);
    }

    pub fn say(&self, desk: &str, role: Role, text: &str, id: Option<String>) {
        self.chat_item(desk, ChatItem { id: id.unwrap_or_else(|| uid("msg")), time: now(), role, text: text.into(), tool: None });
    }

    pub fn stream(&self, desk: &str, id: &str, text: &str) {
        self.send(Event::Delta { desk: desk.into(), id: id.into(), text: text.into() });
    }

    pub fn count(&self, desk: &str, u: &Usage) {
        let _ = self.with_desk(desk, |d| {
            d.usage.input += u.input;
            d.usage.output += u.output;
            d.usage.cached += u.cached;
        });
    }

    pub fn provider(&self) -> Option<(ProviderConfig, String)> {
        let s = self.settings();
        let config = s.providers.into_iter().find(|p| Some(&p.id) == s.active_provider.as_ref())?;
        let key = self.vault.get(&format!("provider:{}", config.id)).remove("apiKey").unwrap_or_default();
        Some((config, key))
    }

    pub fn notify(&self, level: Level, title: &str, text: &str, desk: Option<&str>) {
        let n = Notice { id: uid("note"), time: now(), level, title: self.redact(title), text: self.redact(text), desk_id: desk.map(Into::into) };
        {
            let mut s = self.s.lock().unwrap();
            s.notices.push(n.clone());
            let extra = s.notices.len().saturating_sub(100);
            s.notices.drain(..extra);
        }
        let _ = self.store.append("notices.jsonl", &n);
        self.send(Event::Notice(n));
        self.changed(Part::Notices);
    }

    pub fn notices(&self) -> Vec<Notice> {
        self.s.lock().unwrap().notices.clone()
    }

    pub fn equity(&self) -> Vec<(i64, f64)> {
        self.s.lock().unwrap().equity.clone()
    }

    pub fn approvals(&self) -> Vec<Approval> {
        self.s.lock().unwrap().approvals.iter().map(|a| a.0.clone()).collect()
    }

    pub fn panels(&self) -> Vec<PanelSpec> {
        self.s.lock().unwrap().panels.clone()
    }

    pub fn panel(&self, id: &str) -> Result<PanelSpec> {
        self.s.lock().unwrap().panels.iter().find(|p| p.id == id).cloned().ok_or_else(|| anyhow!("No panel \"{id}\""))
    }

    pub fn save_panel(&self, id: Option<&str>, title: &str, code: &str) -> Result<PanelSpec> {
        if code.len() > 200_000 {
            bail!("The panel is too large");
        }
        let old = id.map(|id| self.panel(id)).transpose()?;
        panels::check(code)?;
        let p = PanelSpec { id: old.as_ref().map(|p| p.id.clone()).unwrap_or_else(|| uid("panel")), title: title.into(), code: code.into(), version: old.map_or(0, |p| p.version) + 1 };
        {
            let mut s = self.s.lock().unwrap();
            s.panels.retain(|x| x.id != p.id);
            s.panels.push(p.clone());
        }
        self.store.write(&format!("panels/{}.json", p.id), &p);
        self.changed(Part::Panels);
        Ok(p)
    }

    /// Shows an approval card and waits. Answered with no when it runs out, when trading is halted or when the desk is stopped.
    pub fn ask(&self, mut a: Approval) -> BoxFuture<'static, bool> {
        (a.id, a.expires) = (uid("ask"), now() + APPROVAL_MS);
        let (tx, rx) = oneshot::channel();
        self.s.lock().unwrap().approvals.push((a.clone(), tx));
        self.changed(Part::Approvals);
        self.send(Event::Attention(a.clone()));
        let agent = self.engine().and_then(|e| e.agents.lock().unwrap().get(a.desk_id.as_deref()?).cloned());
        let Some(core) = self.engine().map(|e| e.core.clone()) else { return Box::pin(async { false }) };
        struct Waiting(Arc<Core>, Option<Arc<Agent>>, String);
        impl Drop for Waiting {
            fn drop(&mut self) {
                // Also reached when the asker gave up, so a card never outlives its question.
                self.0.s.lock().unwrap().approvals.retain(|a| a.0.id != self.2);
                self.1.iter().for_each(|a| a.block(false));
                self.0.changed(Part::Approvals);
            }
        }
        agent.iter().for_each(|a| a.block(true));
        let waiting = Waiting(core, agent, a.id.clone());
        Box::pin(async move {
            let ok = matches!(tokio::time::timeout(Duration::from_millis(APPROVAL_MS as u64), rx).await, Ok(Ok(true)));
            let _ = waiting.0.store.append("journal.jsonl", &json!({ "event": "approval", "time": now(), "ok": ok, "approval": a }));
            ok
        })
    }

    pub fn decide(&self, id: &str, ok: bool) {
        let found = {
            let mut s = self.s.lock().unwrap();
            s.approvals.iter().position(|a| a.0.id == id).map(|i| s.approvals.remove(i))
        };
        if let Some((_, tx)) = found {
            let _ = tx.send(ok);
        }
        self.changed(Part::Approvals);
    }

    fn decline(&self, which: impl Fn(&Approval) -> bool) {
        let ids: Vec<String> = self.approvals().into_iter().filter(which).map(|a| a.id).collect();
        ids.iter().for_each(|id| self.decide(id, false));
    }

    pub fn set_look(&self, look: Option<Look>) {
        self.set(|s| s.look = look);
    }

    pub fn playbooks(&self) -> Vec<Playbook> {
        let summary = |t: &str| cut(t.lines().next().unwrap_or("").trim_start_matches('#').trim(), 140);
        let mut all: Vec<Playbook> = PLAYBOOKS.iter().map(|(n, t)| Playbook { name: n.to_string(), summary: summary(t), own: false }).collect();
        all.extend(self.store.list("playbooks").iter().filter_map(|f| {
            let name = f.strip_suffix(".md")?;
            Some(Playbook { name: name.into(), summary: summary(&self.store.read_text(&format!("playbooks/{f}"))?), own: true })
        }));
        all
    }

    pub fn playbook(&self, name: &str) -> Result<String> {
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
            bail!("Playbook names use lowercase letters, digits and dashes");
        }
        let built_in = PLAYBOOKS.iter().find(|p| p.0 == name).map(|p| p.1.to_string());
        built_in.or_else(|| self.store.read_text(&format!("playbooks/{name}.md"))).ok_or_else(|| {
            let names: Vec<String> = self.playbooks().into_iter().map(|p| p.name).collect();
            anyhow!("No playbook \"{name}\". There are: {}", names.join(", "))
        })
    }

    pub fn save_playbook(&self, name: &str, text: &str) -> Result<()> {
        if !(3..=40).contains(&name.len()) || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
            bail!("Playbook names use 3 to 40 lowercase letters, digits and dashes");
        }
        if PLAYBOOKS.iter().any(|p| p.0 == name) {
            bail!("\"{name}\" is a built-in playbook. Choose another name.");
        }
        self.store.write_text(&format!("playbooks/{name}.md"), text)?;
        self.changed(Part::Playbooks);
        Ok(())
    }

    pub fn remember(&self, fact: &str) -> Result<()> {
        let old = self.store.read_text("notes.md").unwrap_or_default();
        let skip = old.chars().count().saturating_sub(6000);
        let tail: String = old.chars().skip(skip).collect();
        self.store.write_text("notes.md", &format!("{tail}- {}\n", fact.split_whitespace().collect::<Vec<_>>().join(" ")))
    }

    pub fn layout(&self, desk: &str, mut widgets: Vec<WidgetSpec>, add: bool) -> Result<Vec<WidgetSpec>> {
        widgets.iter_mut().for_each(|w| w.id = uid("w"));
        self.with_desk(desk, |d| {
            if add {
                let hits = |a: &WidgetSpec, b: &WidgetSpec| a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
                if widgets.iter().any(|m| d.widgets.iter().any(|x| hits(m, x))) {
                    let bottom = d.widgets.iter().map(|w| w.y + w.h).max().unwrap_or(0);
                    widgets.iter_mut().for_each(|m| m.y += bottom);
                }
                d.widgets.extend(widgets.iter().cloned());
            } else {
                d.widgets = widgets.clone();
            }
        })?;
        self.changed(Part::Desks);
        Ok(widgets)
    }

    pub fn move_widgets(&self, desk: &str, at: &[WidgetSpec]) {
        let _ = self.with_desk(desk, |d| {
            for w in &mut d.widgets {
                if let Some(n) = at.iter().find(|n| n.id == w.id) {
                    (w.x, w.y, w.w, w.h) = (n.x, n.y, n.w, n.h);
                }
            }
        });
        self.changed(Part::Desks);
    }

    pub fn remove_widget(&self, desk: &str, id: &str) {
        let _ = self.with_desk(desk, |d| d.widgets.retain(|w| w.id != id));
        self.changed(Part::Desks);
    }

    pub fn rename_desk(&self, desk: &str, name: &str) {
        let name = cut(name.trim(), 60);
        let _ = self.with_desk(desk, |d| d.name = if name.is_empty() { "Desk".into() } else { name });
        self.changed(Part::Desks);
    }

    pub fn save_wakes(&self, n: usize) {
        self.set(|s| s.max_wakes_per_hour = n.min(120));
    }

    pub fn use_provider(&self, id: &str) {
        self.set(|s| s.active_provider = Some(id.into()));
    }

    pub fn save_provider(&self, p: ProviderConfig, key: Option<String>) -> Result<()> {
        if let Some(k) = key {
            self.vault.set(&format!("provider:{}", p.id), Some(BTreeMap::from([("apiKey".into(), k)])))?;
        }
        self.set(|s| {
            s.active_provider = Some(p.id.clone());
            s.providers.retain(|x| x.id != p.id);
            s.providers.push(p);
        });
        Ok(())
    }

    pub async fn list_models(&self, p: &ProviderConfig, key: Option<String>) -> Result<Vec<String>> {
        let key = key.unwrap_or_else(|| self.vault.get(&format!("provider:{}", p.id)).remove("apiKey").unwrap_or_default());
        Provider::new(p, &key).models().await.map_err(|e| anyhow!("{}", self.redact(&explain(&e).replace(&key, if key.is_empty() { "" } else { "[hidden]" }))))
    }

    pub fn resume(&self) {
        self.set(|s| s.halted = None);
    }
}

impl Host for Core {
    fn halted(&self) -> Option<Halted> {
        self.s.lock().unwrap().settings.halted.clone()
    }
    fn approve(&self, request: Approval) -> BoxFuture<'static, bool> {
        self.ask(request)
    }
    fn notice(&self, level: Level, title: &str, text: &str, desk: Option<&str>) {
        self.notify(level, title, text, desk);
    }
    fn changed(&self, part: Part) {
        self.s.lock().unwrap().dirty.insert(part);
    }
    /// An unattended AI turn. Rate-limited because each one costs the user money.
    fn wake(&self, desk: &str, text: &str, outside: bool) {
        let Some(engine) = self.engine() else { return };
        let Ok(agent) = engine.agent(desk) else { return };
        let full = {
            let mut s = self.s.lock().unwrap();
            s.wakes.retain(|t| *t > now() - 3_600_000);
            let full = s.wakes.len() >= s.settings.max_wakes_per_hour;
            if !full {
                s.wakes.push(now());
            }
            full.then_some(s.wakes.len())
        };
        if let Some(n) = full {
            return self.notify(Level::Warn, "The AI was not woken", &format!("It already woke {n} times in the last hour, which is your limit. The event was: {}", cut(text, 200)), Some(desk));
        }
        static TAG: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"<[^>]+>").unwrap());
        self.say(desk, Role::Event, &cut(TAG.replace_all(text, "").trim(), 600), None);
        agent.send(Turn { text: text.into(), attended: false, external: outside });
    }
    fn metric(&self, strategy: &str) {
        self.send(Event::Metric(strategy.into()));
    }
    fn clean(&self, text: &str) -> String {
        self.redact(text)
    }
}

const PLAYBOOKS: &[(&str, &str)] = &[
    ("arbitrage", include_str!("../playbooks/arbitrage.md")),
    ("custom-panels", include_str!("../playbooks/custom-panels.md")),
    ("funding-carry", include_str!("../playbooks/funding-carry.md")),
    ("grid-and-dca", include_str!("../playbooks/grid-and-dca.md")),
    ("market-making", include_str!("../playbooks/market-making.md")),
    ("mean-reversion", include_str!("../playbooks/mean-reversion.md")),
    ("prediction-markets", include_str!("../playbooks/prediction-markets.md")),
    ("rebalancing", include_str!("../playbooks/rebalancing.md")),
    ("strategy-code", include_str!("../playbooks/strategy-code.md")),
    ("trend-following", include_str!("../playbooks/trend-following.md")),
];

impl Engine {
    /// Must be called inside a tokio runtime.
    pub fn open(store: Arc<Store>, vault: Vault, markets: Arc<Markets>) -> (Arc<Engine>, mpsc::UnboundedReceiver<Event>) {
        let paper = |id: &str, name: &str, exchange: &str| AccountConfig { id: id.into(), name: name.into(), exchange: exchange.into(), env: Env::Paper, limits: paper_limits(), paper_start: Some(BTreeMap::from([("USDT".into(), 10_000.0)])) };
        let settings: Settings = store.read("settings.json").unwrap_or_else(|| Settings { accounts: vec![paper("paper_okx", "Paper OKX", "okx"), paper("paper_kucoin", "Paper KuCoin", "kucoin")], max_wakes_per_hour: 12, ..Default::default() });
        let mut desks: Vec<Desk> = store.read("desks.json").unwrap_or_default();
        if desks.is_empty() {
            desks.push(blank_desk("New desk"));
        }
        let panels = store.list("panels").iter().filter(|f| f.ends_with(".json")).filter_map(|f| store.read::<PanelSpec>(&format!("panels/{f}"))).collect();
        let (events, receiver) = mpsc::unbounded_channel();
        let state = State { settings: settings.clone(), desks, panels, notices: store.read_lines("notices.jsonl", 100), equity: store.read_lines("equity.jsonl", 5000), wakes: vec![], approvals: vec![], dirty: Default::default() };
        let core = Arc::new(Core { store: store.clone(), vault, s: Mutex::new(state), events, engine: OnceLock::new() });
        let host: Arc<dyn Host> = core.clone();
        let orders = Orders::new(store.clone(), markets.clone(), host.clone());
        let strategies = Strategies::new(store.clone(), markets.clone(), orders.clone(), host.clone());
        let (a, b) = (core.clone(), core.clone());
        let mcp = Mcp::new(move || a.changed(Part::Mcp), move |id| b.vault.get(&format!("mcp:{id}")));
        let c = core.clone();
        let watches = Watches::new(store, markets.clone(), mcp.clone(), host, Box::new(move |w, text, outside| {
            if w.action == WatchAction::Notify {
                return c.notify(Level::Warn, &w.name, text, Some(&w.desk_id));
            }
            let what = if outside { external("watch", text) } else { text.into() };
            c.wake(&w.desk_id, &format!("Watch \"{}\" fired. {what}\nWhat you asked yourself to do: {}", w.name, w.prompt.as_deref().unwrap_or("Decide whether this matters to the user.")), outside);
        }));
        let news = if markets.fixed.is_some() {
            Arc::new(News::default())
        } else {
            let (c, w) = (core.clone(), Arc::downgrade(&watches));
            News::start(move |fresh| {
                c.changed(Part::News);
                if let Some(w) = w.upgrade() {
                    w.on_news(fresh);
                }
            })
        };
        let engine = Arc::new(Engine { core, markets, orders, strategies, watches, news, mcp, agents: Default::default() });
        let _ = engine.core.engine.set(Arc::downgrade(&engine));
        for a in &settings.accounts {
            engine.connect(a.clone());
        }
        for d in engine.desks() {
            let _ = engine.agent(&d.id);
        }
        let m = engine.mcp.clone();
        tokio::spawn(async move { m.sync(&settings.mcp).await });
        let weak = Arc::downgrade(&engine);
        tokio::spawn(async move {
            let mut n = 0u64;
            loop {
                tokio::time::sleep(Duration::from_millis(200)).await;
                let Some(e) = weak.upgrade() else { return };
                e.flush();
                n += 1;
                if n % 300 == 0 {
                    e.record_equity();
                }
            }
        });
        (engine, receiver)
    }

    fn connect(&self, a: AccountConfig) {
        let keys = self.vault.get(&format!("account:{}", a.id));
        self.orders.set_account(a, keys);
    }

    fn flush(&self) {
        let mut dirty = std::mem::take(&mut self.s.lock().unwrap().dirty);
        if dirty.is_empty() {
            return;
        }
        // These decide the dot beside a desk's name.
        if dirty.iter().any(|p| matches!(p, Part::Strategies | Part::Watches | Part::Approvals)) {
            dirty.insert(Part::Desks);
        }
        if dirty.contains(&Part::Desks) {
            let desks = self.desks();
            self.store.write("desks.json", &desks);
        }
        dirty.into_iter().for_each(|p| self.send(Event::Changed(p)));
    }

    fn record_equity(&self) {
        let views = self.orders.views();
        if views.is_empty() || views.iter().any(|v| v.error.is_some() || v.day_start_usd == 0.0) {
            return; // a missing account would look like a loss
        }
        let row = (now(), (views.iter().map(|v| v.equity_usd).sum::<f64>() * 100.0).round() / 100.0);
        {
            let mut s = self.s.lock().unwrap();
            s.equity.push(row);
            let extra = s.equity.len().saturating_sub(5000);
            s.equity.drain(..extra);
        }
        let _ = self.store.append("equity.jsonl", &row);
        self.changed(Part::Equity);
    }

    pub fn desks(&self) -> Vec<Desk> {
        let mut busy: HashSet<String> = self.watches.all().into_iter().map(|w| w.desk_id).collect();
        busy.extend(self.strategies.all().into_iter().filter(|s| s.status == Run::Running).map(|s| s.desk_id));
        let asked: Vec<Option<String>> = self.approvals().into_iter().map(|a| a.desk_id).collect();
        let agents = self.agents.lock().unwrap().clone();
        let mut s = self.s.lock().unwrap();
        for d in &mut s.desks {
            let a = agents.get(&d.id);
            d.state = if a.is_some_and(|a| a.waiting()) || asked.iter().any(|x| x.as_ref() == Some(&d.id)) {
                DeskState::Blocked
            } else if a.is_some_and(|a| a.busy()) {
                DeskState::Working
            } else if busy.contains(&d.id) {
                DeskState::Watching
            } else {
                DeskState::Idle
            };
        }
        s.desks.clone()
    }

    fn agent(&self, desk: &str) -> Result<Arc<Agent>> {
        self.with_desk(desk, |_| ())?;
        let me = self.core.engine().ok_or_else(|| anyhow!("The engine is closing"))?;
        Ok(self.agents.lock().unwrap().entry(desk.into()).or_insert_with(|| Agent::new(desk, &me)).clone())
    }

    /// What the AI needs to know at the start of each turn, kept small because it is sent every time.
    pub fn desk_state(&self, desk: &str) -> J {
        let widgets = self.with_desk(desk, |d| d.widgets.clone()).unwrap_or_default();
        json!({
            "time": chrono::Utc::now().to_rfc3339(),
            "timezone": iana_time_zone::get_timezone().unwrap_or_default(),
            "halted": self.halted().map(|h| h.reason),
            "accounts": self.orders.views().iter().map(|a| json!({ "name": a.name, "exchange": a.exchange, "env": a.env, "equityUsd": (a.equity_usd * 100.0).round() / 100.0, "mode": a.limits.mode, "maxOrderUsd": a.limits.max_order_usd, "error": a.error })).collect::<Vec<_>>(),
            "strategies": self.strategies.all().iter().filter(|s| s.desk_id == desk).map(|s| json!({ "id": s.id, "name": s.name, "status": s.status, "metrics": s.metrics, "error": s.error })).collect::<Vec<_>>(),
            "watches": self.watches.all().iter().filter(|w| w.desk_id == desk).map(|w| json!({ "id": w.id, "name": w.name, "condition": w.condition, "action": w.action, "error": w.error })).collect::<Vec<_>>(),
            "layout": widgets.iter().map(|w| json!({ "kind": w.kind, "props": w.props, "x": w.x, "y": w.y, "w": w.w, "h": w.h })).collect::<Vec<_>>(),
            "panels": self.panels().iter().map(|p| json!({ "id": p.id, "title": p.title })).collect::<Vec<_>>(),
            "mcpServers": self.mcp.views().iter().map(|m| json!({ "name": m.config.name, "status": m.status, "tools": m.tools, "events": m.events })).collect::<Vec<_>>(),
            "playbooks": self.playbooks().iter().map(|p| format!("{}: {}", p.name, p.summary)).collect::<Vec<_>>(),
        })
    }

    pub fn chat(&self, desk: &str, text: &str) -> Result<()> {
        let clean = cut(text.trim(), 50_000);
        if clean.is_empty() {
            return Ok(());
        }
        let agent = self.agent(desk)?;
        self.say(desk, Role::User, &clean, None);
        self.with_desk(desk, |d| {
            if d.name == "New desk" {
                let line = clean.split_whitespace().collect::<Vec<_>>().join(" ");
                d.name = cut(&line, 38) + if line.chars().count() > 38 { "…" } else { "" };
            }
        })?;
        agent.send(Turn { text: clean, attended: true, external: false });
        Ok(())
    }

    pub fn stop_agent(&self, desk: &str) {
        self.decline(|a| a.desk_id.as_deref() == Some(desk));
        if let Ok(a) = self.agent(desk) {
            a.stop();
        }
    }

    pub fn add_desk(&self) -> String {
        let d = blank_desk("New desk");
        let id = d.id.clone();
        self.s.lock().unwrap().desks.push(d);
        let _ = self.agent(&id);
        self.changed(Part::Desks);
        id
    }

    pub fn remove_desk(&self, id: &str) {
        self.stop_agent(id);
        self.agents.lock().unwrap().remove(id);
        self.strategies.all().iter().filter(|s| s.desk_id == id).for_each(|s| self.strategies.remove(&s.id));
        self.watches.all().iter().filter(|w| w.desk_id == id).for_each(|w| drop(self.watches.remove(&w.id)));
        let empty = {
            let mut s = self.s.lock().unwrap();
            s.desks.retain(|d| d.id != id);
            s.desks.is_empty()
        };
        self.store.remove(&format!("chats/{id}.json"));
        if empty {
            self.add_desk();
        }
        self.changed(Part::Desks);
    }

    pub async fn order(&self, intent: OrderIntent) -> Result<OrderRecord> {
        let mut done = self.orders.submit(vec![intent], Origin::user("You")).await.map_err(|e| anyhow!("{}", self.redact(&e.to_string())))?;
        Ok(done.remove(0))
    }

    pub async fn halt(&self, reason: &str, by: &str) -> String {
        self.set(|s| s.halted = Some(Halted { time: now(), reason: reason.into(), by: by.into() }));
        self.decline(|_| true);
        self.strategies.stop_all(&format!("Trading was halted: {reason}"));
        let (canceled, failed) = self.orders.cancel_all().await;
        let mut text = format!("{canceled} open orders canceled. Positions were left as they are.");
        if !failed.is_empty() {
            text += &format!(" Could not cancel: {}", failed.join("; "));
        }
        self.notify(Level::Critical, &format!("Trading halted by {}", if by == "user" { "you" } else { "the AI" }), &format!("{reason}. {text}"), None);
        text
    }

    pub fn add_paper_account(&self, exchange: &str, name: &str, start: BTreeMap<String, f64>) -> Result<String> {
        if self.settings().accounts.iter().any(|a| a.name.eq_ignore_ascii_case(name)) {
            bail!("There is already an account called \"{name}\"");
        }
        let a = AccountConfig { id: uid("paper"), name: name.into(), exchange: exchange.into(), env: Env::Paper, limits: paper_limits(), paper_start: Some(start) };
        self.set(|s| s.accounts.push(a.clone()));
        self.connect(a.clone());
        Ok(a.id)
    }

    /// Saves an account from Settings. With `secrets` it is opened again; without, only its name and limits change.
    pub async fn save_account(&self, mut a: AccountConfig, secrets: Option<BTreeMap<String, String>>) -> Result<Option<AccountView>> {
        a.limits = checked_limits(&a.limits)?;
        a.name = cut(a.name.trim(), 60);
        if a.name.is_empty() {
            bail!("Give the account a name");
        }
        if !venue::exists(&a.exchange) {
            bail!("Unknown exchange \"{}\"", a.exchange);
        }
        let s = self.settings();
        if s.accounts.iter().any(|x| x.id != a.id && x.name.eq_ignore_ascii_case(&a.name)) {
            bail!("Another account already has this name");
        }
        if s.accounts.iter().any(|x| x.id == a.id) && secrets.is_none() {
            self.set(|s| s.accounts.iter_mut().filter(|x| x.id == a.id).for_each(|x| (x.name, x.limits) = (a.name.clone(), a.limits.clone())));
            self.orders.update(&a.id, &a.name, &a.limits);
        } else {
            if let Some(k) = secrets.filter(|k| !k.is_empty()) {
                self.vault.set(&format!("account:{}", a.id), Some(k))?;
            }
            self.set(|s| {
                s.accounts.retain(|x| x.id != a.id);
                s.accounts.push(a.clone());
            });
            self.connect(a.clone());
        }
        self.orders.refresh(&a.id).await;
        Ok(self.orders.views().into_iter().find(|v| v.id == a.id))
    }

    pub fn remove_account(&self, id: &str) -> Result<()> {
        self.strategies.forget_account(id);
        self.orders.remove_account(id);
        self.set(|s| s.accounts.retain(|a| a.id != id));
        self.store.remove(&format!("paper-{id}.json"));
        self.vault.set(&format!("account:{id}"), None)
    }

    pub async fn save_mcp(&self, servers: Vec<McpServerConfig>, secrets: Option<(String, BTreeMap<String, String>)>) -> Result<()> {
        if let Some((id, s)) = secrets {
            self.vault.set(&format!("mcp:{id}"), Some(s))?;
        }
        self.set(|s| s.mcp = servers.clone());
        self.mcp.sync(&servers).await;
        Ok(())
    }

    pub fn close(&self) {
        self.flush();
        self.agents.lock().unwrap().values().for_each(|a| a.stop());
        self.strategies.close();
        self.watches.close();
        self.mcp.close();
        self.markets.close();
        let desks = self.desks();
        self.store.write("desks.json", &desks);
    }
}

pub fn checked_limits(l: &Limits) -> Result<Limits> {
    for (v, name) in [(l.max_order_usd, "Largest order"), (l.max_daily_usd, "Daily total"), (l.max_daily_loss_usd, "Daily loss stop"), (l.max_orders_per_minute, "Orders a minute")] {
        if !v.is_finite() || v < 0.0 {
            bail!("{name} must be zero or more");
        }
    }
    Ok(Limits { allowed_symbols: l.allowed_symbols.iter().map(|s| s.trim().to_uppercase()).filter(|s| !s.is_empty()).collect(), ..l.clone() })
}
