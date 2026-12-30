//! Settings: the AI, accounts and their limits, MCP servers and the rest.
use crate::format::usd;
use crate::kit::*;
use crate::theme::{Choice, Palette};
use anyhow::{Result, anyhow, bail};
use gpui::prelude::*;
use gpui::*;
use gpui_component::input::{InputEvent, InputState, Textarea, TextareaState};
use gpui_component::scroll::ScrollableElement;
use harness_engine::agent::providers::{PRESETS, Preset};
use harness_engine::engine::{Event, live_limits, paper_limits};
use harness_engine::host::Part;
use harness_engine::store::uid;
use harness_engine::types::*;
use harness_engine::venue;
use std::collections::BTreeMap;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq)]
pub enum Tab { Ai, Accounts, Mcp, General }
const TABS: [(Tab, &str); 4] = [(Tab::Ai, "AI"), (Tab::Accounts, "Accounts and limits"), (Tab::Mcp, "MCP servers"), (Tab::General, "General")];

/// The first few entries that contain what was typed, as something to press.
fn suggestions(id: &str, p: &Rc<Palette>, all: &[String], typed: &str, pick: impl Fn(&String, &mut Window, &mut App) + Clone + 'static) -> Option<Div> {
    let q = typed.to_lowercase();
    if all.iter().any(|a| *a == typed) {
        return None;
    }
    let mut fit: Vec<&String> = all.iter().filter(|a| a.to_lowercase().contains(&q)).collect();
    fit.sort_by_key(|a| !a.to_lowercase().starts_with(&q));
    if fit.is_empty() {
        return None;
    }
    let hover = p.raised;
    Some(col().border_1().border_color(p.line).rounded(p.radius(5.)).children(fit.into_iter().take(8).enumerate().map(|(i, a)| {
        let (a, pick) = (a.clone(), pick.clone());
        press(SharedString::from(format!("{id}-{i}")), &a).px(px(9.)).py(px(3.)).hover(move |s| s.bg(hover)).child(a.clone()).on_click(move |_, w, cx| pick(&a, w, cx))
    })))
}

// ---- The AI ----

pub struct ProviderSaved;
impl EventEmitter<ProviderSaved> for ProviderForm {}

pub struct ProviderForm {
    preset: Option<&'static Preset>,
    key: Entity<InputState>,
    address: Entity<InputState>,
    model: Entity<InputState>,
    models: Option<Vec<String>>,
    error: Option<String>,
    busy: bool,
    _subs: Vec<Subscription>,
}

impl ProviderForm {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (key, address, model) = (input(window, cx, "", "", true), input(window, cx, "", "https://host/v1", false), input(window, cx, "", "Leave empty to see the list", false));
        let _subs = [&key, &address, &model].map(|s| cx.subscribe_in(s, window, |me: &mut Self, _, e: &InputEvent, window, cx| match e {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => me.save(true, window, cx),
            _ => {}
        })).into();
        ProviderForm { preset: None, key, address, model, models: None, error: None, busy: false, _subs }
    }

    fn choose(&mut self, p: &'static Preset, window: &mut Window, cx: &mut Context<Self>) {
        (self.preset, self.models, self.error) = (Some(p), None, None);
        self.address.update(cx, |s, cx| s.set_value(p.base_url, window, cx));
        self.model.update(cx, |s, cx| s.set_value(p.model, window, cx));
        cx.notify();
    }

    /// Asks the provider for its models, which also checks the key. Then saves, if there is a model to use.
    fn save(&mut self, finish: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(preset) = self.preset.filter(|_| !self.busy) else { return };
        let (key, address, model) = (text_of(&self.key, cx), text_of(&self.address, cx), text_of(&self.model, cx));
        if key.is_empty() && !preset.local && preset.id != "custom" {
            self.error = Some("Enter the API key.".into());
            return cx.notify();
        }
        let config = ProviderConfig { id: if preset.id == "custom" { uid("ai") } else { preset.id.into() }, name: preset.name.into(), kind: preset.kind, base_url: Some(address).filter(|a| !a.is_empty()), model: model.clone(), ..Default::default() };
        let (known, e) = (self.models.is_some(), engine(cx));
        (self.busy, self.error) = (true, None);
        cx.notify();
        act_in(window, cx, async move {
            let models = if known { None } else { Some(e.list_models(&config, Some(key.clone())).await?) };
            let save = finish && !config.model.is_empty();
            if save {
                e.save_provider(config, Some(key))?;
            }
            Ok((models, save))
        }, move |me, r, window, cx| {
            me.busy = false;
            match r {
                Err(e) => me.error = Some(e.to_string()),
                Ok((models, saved)) => {
                    if let Some(m) = models {
                        if model.is_empty() {
                            me.model.update(cx, |s, cx| s.set_value(m.first().cloned().unwrap_or_default(), window, cx));
                        }
                        me.models = Some(m);
                    }
                    if saved {
                        cx.emit(ProviderSaved);
                    }
                }
            }
        });
    }
}

impl Render for ProviderForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = pal(cx);
        let Some(preset) = self.preset else {
            return col().gap(px(8.)).children(PRESETS.chunks(2).map(|pair| div().flex().gap(px(8.)).children(pair.iter().map(|x| {
                let about = if x.local { "Free, private, runs here" } else { match x.id { "openrouter" => "One key for hundreds of models", "custom" => "Any server with a chat API", _ => "Your own API key" } };
                let hover = p.muted;
                press(x.id, x.name).flex_1().min_w_0().px(px(12.)).py(px(9.)).bg(p.raised).border_1().border_color(p.line).rounded(p.radius(5.)).hover(move |s| s.border_color(hover))
                    .child(bold(x.name)).child(small(&p).child(about)).on_click(cx.listener(move |me, _, w, cx| me.choose(x, w, cx)))
            })).when(pair.len() == 1, |d| d.child(div().flex_1())))).into_any_element();
        };
        let model = text_of(&self.model, cx);
        let me = cx.entity().downgrade();
        let pick = move |m: &String, w: &mut Window, cx: &mut App| {
            let m = m.clone();
            let _ = me.update(cx, |me, cx| me.model.update(cx, |s, cx| s.set_value(m, w, cx)));
        };
        col().gap(px(14.))
            .child(row().gap(px(10.)).child(bold(preset.name)).child(link("other", "Choose another", &p).on_click(cx.listener(|me, _, _, cx| {
                me.preset = None;
                cx.notify();
            }))))
            .when(preset.local || preset.id == "custom", |d| d.child(field(&p, "Address", text_field(&self.address, &p), None)))
            .when(!preset.local, |d| d.child(field(&p, "API key", text_field(&self.key, &p), Some(format!("Kept in your computer's keychain and sent only to {}.", preset.name).into())))
                .when(!preset.key_url.is_empty(), |d| d.child(link("get-key", "Get a key", &p).on_click(move |_, _, cx| cx.open_url(preset.key_url)))))
            .child(field(&p, "Model", text_field(&self.model, &p), self.models.as_ref().map(|m| if m.len() == 1 { "1 model available".to_string() } else { format!("{} models available", m.len()) }.into())))
            .map(|d| match &self.models {
                Some(all) => d.children(suggestions("model", &p, all, &model, pick)),
                None => d.child(link("list", "List the models I can use", &p).on_click(cx.listener(|me, _, w, cx| me.save(false, w, cx)))),
            })
            .when_some(self.error.clone(), |d, e| d.child(error(&p, e)))
            .child(row().child(unless(self.busy, primary("save-ai", if self.busy { "Checking the key" } else if model.is_empty() { "List models" } else { "Use this AI" }, &p), cx.listener(|me, _, w, cx| me.save(true, w, cx)))))
            .into_any_element()
    }
}

// ---- Accounts ----

fn credential(f: &str) -> String {
    match f {
        "apiKey" => "API key", "secret" => "Secret", "password" => "API passphrase", "uid" => "User ID", "walletAddress" => "Wallet address",
        "privateKey" => "Private key of an API or agent wallet", "token" => "Token", "twofa" => "Two-factor secret", _ => f,
    }.into()
}

struct AccountForm {
    old: Option<AccountConfig>,
    ids: Vec<String>,
    counts: (usize, usize),
    exchange: Entity<InputState>,
    needs: Option<(String, venue::Needs)>,
    secrets: Vec<(String, Entity<InputState>)>,
    env: Env,
    mode: Mode,
    name: Entity<InputState>,
    start: Entity<InputState>,
    symbols: Entity<InputState>,
    /// Largest order, daily total, daily loss, orders a minute.
    numbers: [Entity<InputState>; 4],
    error: Option<String>,
    busy: bool,
    _sub: Subscription,
}

pub struct Settings {
    tab: Tab,
    provider: Option<(Entity<ProviderForm>, Subscription)>,
    account: Option<Box<AccountForm>>,
    removing: Option<String>,
    mcp: Option<McpForm>,
    wakes: Entity<InputState>,
    _subs: [Subscription; 2],
}
struct McpForm {
    name: Entity<InputState>,
    target: Entity<InputState>,
    secret: Entity<TextareaState>,
    error: Option<String>,
    busy: bool,
}
pub struct CloseSettings;
impl EventEmitter<CloseSettings> for Settings {}

impl Settings {
    pub fn new(tab: Tab, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = hub(cx);
        let a = cx.subscribe(&hub, |_, _, e: &Event, cx| if matches!(e, Event::Changed(Part::Settings | Part::Accounts | Part::Mcp | Part::Playbooks)) { cx.notify() });
        let s = engine(cx).settings();
        let wakes = input(window, cx, s.max_wakes_per_hour.to_string(), "", false);
        let b = cx.subscribe(&wakes, |me: &mut Self, _, e: &InputEvent, cx| {
            let v = number_of(&me.wakes, cx);
            if matches!(e, InputEvent::Blur | InputEvent::PressEnter { .. }) && v.is_finite() && v >= 0.0 {
                engine(cx).save_wakes(v as usize);
            }
        });
        let mut me = Settings { tab, provider: None, account: None, removing: None, mcp: None, wakes, _subs: [a, b] };
        if s.providers.is_empty() {
            me.add_provider(window, cx);
        }
        me
    }

    fn add_provider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = cx.new(|cx| ProviderForm::new(window, cx));
        let sub = cx.subscribe(&form, |me, _, _: &ProviderSaved, cx| {
            me.provider = None;
            cx.notify();
        });
        self.provider = Some((form, sub));
        cx.notify();
    }

    fn edit_account(&mut self, old: Option<AccountConfig>, window: &mut Window, cx: &mut Context<Self>) {
        let (crypto, prediction) = venue::all_ids();
        let counts = (crypto.len(), prediction.len());
        let l = old.as_ref().map_or_else(paper_limits, |o| o.limits.clone());
        let id = old.as_ref().map_or(String::new(), |o| o.exchange.clone());
        let exchange = input(window, cx, id.clone(), "binance", false);
        let _sub = cx.subscribe_in(&exchange, window, |me, _, e: &InputEvent, window, cx| if matches!(e, InputEvent::Change) { me.look_up(window, cx) });
        if old.is_none() {
            exchange.update(cx, |s, cx| s.focus(window, cx));
        }
        let numbers = [l.max_order_usd, l.max_daily_usd, l.max_daily_loss_usd, l.max_orders_per_minute].map(|v| input(window, cx, v.to_string(), "", false));
        self.account = Some(Box::new(AccountForm {
            ids: crypto.into_iter().chain(prediction).collect(), counts, exchange, needs: None, secrets: vec![], env: old.as_ref().map_or(Env::Paper, |o| o.env), mode: l.mode,
            name: input(window, cx, old.as_ref().map_or(String::new(), |o| o.name.clone()), "", false), start: input(window, cx, "10000", "", false), symbols: input(window, cx, l.allowed_symbols.join(", "), "", false),
            numbers, error: None, busy: false, _sub, old,
        }));
        self.look_up(window, cx);
    }

    /// Finds out which keys the exchange needs, once its name is complete.
    fn look_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let Some(f) = &mut self.account else { return };
        let id = text_of(&f.exchange, cx).to_lowercase();
        if f.needs.as_ref().is_some_and(|n| n.0 == id) {
            return;
        }
        f.needs = None;
        if !venue::exists(&id) {
            return;
        }
        let ask = id.clone();
        act_in(window, cx, async move { venue::needs(&ask).await }, move |me, r, window, cx| {
            let Some(f) = &mut me.account else { return };
            if text_of(&f.exchange, cx).to_lowercase() != id {
                return;
            }
            match r {
                Ok(n) => {
                    let hint = if f.old.is_some() { "Unchanged" } else { "" };
                    f.secrets = n.fields.iter().map(|k| (k.clone(), input(window, cx, "", hint, true))).collect();
                    f.needs = Some((id, n));
                }
                Err(e) => f.error = Some(e.to_string()),
            }
        });
    }

    fn pick_env(&mut self, env: Env, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &mut self.account else { return };
        f.env = env;
        if f.old.is_none() {
            let l = if env == Env::Paper { paper_limits() } else { live_limits() };
            f.mode = l.mode;
            for (s, v) in f.numbers.iter().zip([l.max_order_usd, l.max_daily_usd, l.max_daily_loss_usd, l.max_orders_per_minute]) {
                s.update(cx, |s, cx| s.set_value(v.to_string(), window, cx));
            }
        }
        cx.notify();
    }

    fn save_account(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.account.as_mut().filter(|f| !f.busy) else { return };
        let exchange = text_of(&f.exchange, cx).to_lowercase();
        let [order, daily, loss, minute] = [0, 1, 2, 3].map(|i| number_of(&f.numbers[i], cx));
        let limits = Limits { mode: f.mode, max_order_usd: order, max_daily_usd: daily, max_daily_loss_usd: loss, max_orders_per_minute: minute, allowed_symbols: text_of(&f.symbols, cx).split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect() };
        let name = Some(text_of(&f.name, cx)).filter(|n| !n.is_empty()).unwrap_or(format!("{exchange} {}", f.env));
        let start = Some(number_of(&f.start, cx)).filter(|v| *v > 0.0).unwrap_or(10_000.0);
        let account = AccountConfig {
            id: f.old.as_ref().map_or_else(|| uid("acct"), |o| o.id.clone()), name, exchange, env: f.env, limits,
            paper_start: if let Some(o) = &f.old { o.paper_start.clone() } else { (f.env == Env::Paper).then(|| BTreeMap::from([("USDT".into(), start)])) },
        };
        let filled: BTreeMap<String, String> = f.secrets.iter().map(|(k, s)| (k.clone(), text_of(s, cx))).filter(|(_, v)| !v.is_empty()).collect();
        if f.env != Env::Paper && f.old.is_none() && filled.len() < f.secrets.len() {
            f.error = Some("Fill in every key the exchange needs.".into());
            return cx.notify();
        }
        let secrets = (f.env != Env::Paper && !filled.is_empty()).then_some(filled);
        (f.busy, f.error) = (true, None);
        let e = engine(cx);
        act(cx, async move {
            match e.save_account(account, secrets).await? {
                Some(AccountView { error: Some(e), .. }) => bail!("Saved, but the exchange answered: {e}"),
                _ => Ok(()),
            }
        }, |me, r, _| match r {
            Ok(()) => me.account = None,
            Err(e) => {
                if let Some(f) = &mut me.account {
                    (f.busy, f.error) = (false, Some(e.to_string()));
                }
            }
        });
        cx.notify();
    }

    fn account_page(&mut self, p: &Rc<Palette>, cx: &mut Context<Self>) -> Div {
        let Some(f) = &self.account else { return div() };
        let me = cx.entity().downgrade();
        let pick = move |id: &String, w: &mut Window, cx: &mut App| {
            let id = id.clone();
            let _ = me.update(cx, |me, cx| {
                if let Some(f) = &me.account {
                    f.exchange.clone().update(cx, |s, cx| s.set_value(id, w, cx));
                }
                me.look_up(w, cx);
            });
        };
        let typed = text_of(&f.exchange, cx).to_lowercase();
        let ready = f.needs.is_some();
        let mut envs = vec![(Env::Paper, "Paper".into(), None)];
        if let Some((_, n)) = &f.needs {
            envs.extend(n.sandbox.then_some((Env::Sandbox, "Testnet".into(), None)));
            envs.extend(n.demo.then_some((Env::Demo, "Demo".into(), None)));
        }
        envs.push((Env::Live, "Real money".into(), None));
        let about = match f.env {
            Env::Paper => "Live prices from the exchange, simulated money. No key needed.",
            Env::Live => "Create a key that can read and trade but not withdraw, and limit it to your IP address if the exchange allows.",
            Env::Demo => "Uses keys from the demo trading site of the exchange. No real money.",
            Env::Sandbox => "Uses keys from the testnet site of the exchange. No real money.",
        };
        let pair = |a: (usize, &'static str, &'static str), b: (usize, &'static str, &'static str)| div().flex().gap(px(14.)).children([a, b].map(|(i, l, h)| field(p, l, text_field(&f.numbers[i], p), Some(h.into())).flex_1()));
        col().gap(px(14.)).child(bold(f.old.as_ref().map_or("New account".into(), |o| o.name.clone())))
            .when(f.old.is_none(), |d| d.child(field(p, "Exchange or prediction market", text_field(&f.exchange, p), Some(format!("{} exchanges and {} prediction markets", f.counts.0, f.counts.1).into()))).children(suggestions("exchange", p, &f.ids, &typed, pick)))
            .when(ready && f.old.is_none(), |d| d.child(field(p, "Money", segments("env", p, &envs, Some(&f.env), true, picked(cx, |me: &mut Self, v: &Env, w, cx| me.pick_env(*v, w, cx))), Some(about.into()))))
            .when(f.env != Env::Paper, |d| d.children(f.secrets.iter().map(|(k, s)| field(p, credential(k), text_field(s, p), None)).collect::<Vec<_>>()))
            .when(f.env == Env::Paper && f.old.is_none() && ready, |d| d.child(field(p, "Starting USDT", text_field(&f.start, p), None)))
            .when(ready || f.old.is_some(), |d| d
                .child(field(p, "Name", text_field(&f.name, p), None))
                .child(bold("Limits only you can change"))
                .child(field(p, "Orders from the AI and its strategies", segments("mode", p, &[(Mode::Ask, "Ask me every time".into(), None), (Mode::Auto, "Automatic within limits".into(), None)], Some(&f.mode), true, picked(cx, |me: &mut Self, v: &Mode, _, cx| {
                    if let Some(f) = &mut me.account {
                        f.mode = *v;
                    }
                    cx.notify();
                })), None))
                .child(pair((0, "Largest order, $", "Per order"), (1, "Traded per day, $", "All orders together")))
                .child(pair((2, "Stop after losing, $", "Since midnight UTC"), (3, "Orders a minute", "Stops a runaway strategy")))
                .child(field(p, "Only these markets", text_field(&f.symbols, p), Some("Empty allows all. For example BTC/USDT, ETH/*".into()))))
            .when_some(f.error.clone(), |d, e| d.child(error(p, e)))
            .child(row().gap(px(10.)).child(unless(f.busy || !(ready || f.old.is_some()), primary("save-account", if f.busy { "Connecting" } else { "Save account" }, p), cx.listener(|me, _, _, cx| me.save_account(cx))))
                .child(button("cancel-account", "Close", p).on_click(cx.listener(|me, _, _, cx| {
                    me.account = None;
                    cx.notify();
                }))))
    }

    fn accounts(&mut self, p: &Rc<Palette>, cx: &mut Context<Self>) -> Div {
        if self.account.is_some() {
            return self.account_page(p, cx);
        }
        let e = engine(cx);
        let views = e.orders.views();
        col().gap(px(14.)).child("Exchange keys are kept in this computer’s keychain and used only by the trading engine on this machine. The AI has no way to read them, and the app has no way to withdraw.")
            .when_some(e.vault.problem.clone(), |d, t| d.child(div().text_color(p.accent).child(t)))
            .children(e.settings().accounts.into_iter().map(|a| {
                let view = views.iter().find(|v| v.id == a.id);
                let about = format!("{}, {}, {}, up to {} an order", a.exchange, if a.env == Env::Live { "real money".into() } else { a.env.to_string() }, if a.limits.mode == Mode::Ask { "asks every time" } else { "automatic" }, usd(a.limits.max_order_usd, 0));
                let (id, sure) = (a.id.clone(), self.removing.as_ref() == Some(&a.id));
                let key = |s: &str| SharedString::from(format!("{s}-{}", a.id));
                let remove = if sure {
                    danger(key("sure"), "Really remove", p).on_click(cx.listener(move |me, _, _, cx| {
                        let _ = engine(cx).remove_account(&id);
                        me.removing = None;
                        cx.notify();
                    }))
                } else {
                    button(key("remove"), "Remove", p).on_click(cx.listener(move |me, _, _, cx| {
                        me.removing = Some(id.clone());
                        cx.notify();
                    }))
                };
                let (edit, edited) = (button(key("edit"), "Edit", p), a.clone());
                item(p).child(col().flex_1().child(bold(a.name.clone())).child(small(p).child(about)).when_some(view.and_then(|v| v.error.clone()), |d, e| d.child(small(p).text_color(p.down).child(e))))
                    .when_some(view, |d, v| d.child(num(p, usd(v.equity_usd, 2)))).child(edit.on_click(cx.listener(move |me, _, w, cx| me.edit_account(Some(edited.clone()), w, cx)))).child(remove)
            }).collect::<Vec<_>>())
            .child(row().child(primary("add-account", "Add an account", p).on_click(cx.listener(|me, _, w, cx| me.edit_account(None, w, cx)))))
    }

    fn providers(&mut self, p: &Rc<Palette>, cx: &mut Context<Self>) -> Div {
        let s = engine(cx).settings();
        col().gap(px(14.)).child("The AI runs on the account you choose. It sees market data, your balances and this chat. It never sees your exchange keys.")
            .children(s.providers.iter().map(|x| {
                let id = x.id.clone();
                item(p).child(col().flex_1().child(bold(x.name.clone())).child(small(p).child(x.model.clone())))
                    .child(if Some(&x.id) == s.active_provider.as_ref() { tag(p, "In use", false).into_any_element() } else { button(SharedString::from(format!("use-{id}")), "Use", p).on_click(move |_, _, cx| engine(cx).use_provider(&id)).into_any_element() })
            }))
            .child(match &self.provider {
                Some((form, _)) => form.clone().into_any_element(),
                None => row().child(button("add-ai", "Add or change an AI", p).on_click(cx.listener(|me, _, w, cx| me.add_provider(w, cx)))).into_any_element(),
            })
    }

    fn save_mcp(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.mcp.as_mut().filter(|f| !f.busy) else { return };
        let (name, target, secret) = (text_of(&f.name, cx), text_of(&f.target, cx), f.secret.read(cx).value().to_string());
        let server = parse_server(&name, &target).and_then(|s| Ok((s, parse_secrets(&secret)?)));
        let (server, secrets) = match server {
            Ok(x) => x,
            Err(e) => {
                f.error = Some(e.to_string());
                return cx.notify();
            }
        };
        (f.busy, f.error) = (true, None);
        let e = engine(cx);
        act(cx, async move {
            let mut all = e.settings().mcp;
            let secrets = (!secrets.is_empty()).then(|| (server.id.clone(), secrets));
            all.push(server);
            e.save_mcp(all, secrets).await
        }, |me, r, _| match r {
            Ok(()) => me.mcp = None,
            Err(e) => {
                if let Some(f) = &mut me.mcp {
                    (f.busy, f.error) = (false, Some(e.to_string()));
                }
            }
        });
        cx.notify();
    }

    fn servers(&mut self, p: &Rc<Palette>, cx: &mut Context<Self>) -> Div {
        let e = engine(cx);
        col().gap(px(14.)).child("MCP servers give the AI more to read and do, such as news feeds, on-chain data or your own tools. What they return is treated as outside text: after reading it, the AI needs your approval for every real-money order it places itself.")
            .children(e.mcp.views().into_iter().map(|m| {
                let id = m.config.id.clone();
                let target = m.config.url.clone().unwrap_or_else(|| std::iter::once(m.config.command.clone().unwrap_or_default()).chain(m.config.args.clone()).collect::<Vec<_>>().join(" "));
                let state = match m.status { McpStatus::Ready if m.events.is_empty() => format!("{} tools", m.tools), McpStatus::Ready => format!("{} tools, {} events", m.tools, m.events.len()), s => s.to_string() };
                item(p).child(col().flex_1().child(bold(m.config.name.clone())).child(small(p).child(target)).when_some(m.error, |d, e| d.child(small(p).text_color(p.down).child(e)))).child(small(p).child(state))
                    .child(button(SharedString::from(format!("remove-{id}")), "Remove", p).on_click(cx.listener(move |_, _, _, cx| {
                        let (e, id) = (engine(cx), id.clone());
                        act(cx, async move { let rest = e.settings().mcp.into_iter().filter(|s| s.id != id).collect(); e.save_mcp(rest, None).await }, |_, _, _| {});
                    })))
            }).collect::<Vec<_>>())
            .child(match &self.mcp {
                None => row().child(button("add-mcp", "Add a server", p).on_click(cx.listener(|me, _, w, cx| {
                    me.mcp = Some(McpForm { name: input(w, cx, "", "Crypto news", false), target: input(w, cx, "", "https://… or npx -y some-mcp-server", false), secret: cx.new(|cx| TextareaState::new(w, cx).auto_grow(2, 6)), error: None, busy: false });
                    cx.notify();
                }))),
                Some(f) => col().gap(px(14.)).child(field(p, "Name", text_field(&f.name, p), None))
                    .child(field(p, "Address or command", text_field(&f.target, p), Some("A command runs a program on this computer with your permissions. Add only servers you trust.".into())))
                    .child(field(p, "Secrets, one NAME=value per line", div().bg(p.back).child(Textarea::new(&f.secret).bg(p.back)), Some("Sent as headers to an address, or as environment variables to a command.".into())))
                    .when_some(f.error.clone(), |d, e| d.child(error(p, e)))
                    .child(row().gap(px(10.)).child(unless(f.busy, primary("save-mcp", if f.busy { "Connecting" } else { "Add server" }, p), cx.listener(|me, _, _, cx| me.save_mcp(cx)))).child(button("cancel-mcp", "Cancel", p).on_click(cx.listener(|me, _, _, cx| {
                        me.mcp = None;
                        cx.notify();
                    })))),
            })
    }

    fn general(&mut self, p: &Rc<Palette>, cx: &mut Context<Self>) -> Div {
        let e = engine(cx);
        let (look, choice) = (e.settings().look, cx.global::<Ui>().choice);
        let items: Vec<_> = Choice::ALL.iter().map(|(c, _, l)| (*c, SharedString::from(*l), None)).collect();
        let note = look.as_ref().map(|l| SharedString::from(format!("The AI's look “{}” is on. Choose one of these to leave it.", l.name)));
        col().gap(px(14.))
            .child(field(p, "Appearance", segments("theme", p, &items, look.is_none().then_some(&choice), true, picked(cx, |_, c: &Choice, window, cx| crate::set_choice(*c, window, cx))), note))
            .child(field(p, "Times an hour the AI may wake itself", text_field(&self.wakes, p), Some("Watches can start the AI while you are away, and each wake uses your AI credit. Strategies do not count: they run without the AI.".into())))
            .child(bold("Playbooks")).child(div().text_color(p.muted).child("Instructions the AI reads when a task needs them. It can write new ones, and you can edit yours as text files."))
            .child(col().gap(px(8.)).children(e.playbooks().into_iter().map(|b| div().child(row().gap(px(6.)).child(bold(b.name)).when(b.own, |d| d.child(tag(p, "Yours", false)))).child(small(p).child(b.summary)))))
            .child(row().child(button("data", "Open the data folder", p).on_click(|_, _, cx| cx.reveal_path(&crate::data_dir().join("desk")))))
    }
}

fn item(p: &Palette) -> Div {
    row().gap(px(10.)).pb(px(12.)).border_b_1().border_color(p.line)
}

fn parse_server(name: &str, target: &str) -> Result<McpServerConfig> {
    if name.is_empty() || target.is_empty() {
        bail!("Give the server a name and an address or command");
    }
    let base = McpServerConfig { id: uid("mcp"), name: name.into(), ..Default::default() };
    if target.starts_with("https://") || target.starts_with("http://") {
        return Ok(McpServerConfig { url: Some(target.into()), ..base });
    }
    let (mut parts, mut now, mut quoted) = (vec![], String::new(), false);
    for c in target.chars() {
        match c {
            '"' => quoted = !quoted,
            ' ' if !quoted => parts.extend(Some(std::mem::take(&mut now)).filter(|s| !s.is_empty())),
            c => now.push(c),
        }
    }
    parts.extend(Some(now).filter(|s| !s.is_empty()));
    let mut parts = parts.into_iter();
    Ok(McpServerConfig { command: parts.next(), args: parts.collect(), ..base })
}
fn parse_secrets(text: &str) -> Result<BTreeMap<String, String>> {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| {
        l.split_once('=').filter(|(k, _)| !k.is_empty()).map(|(k, v)| (k.to_string(), v.to_string())).ok_or_else(|| anyhow!("Write each secret as NAME=value"))
    }).collect()
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = pal(cx);
        let page = match self.tab {
            Tab::Ai => self.providers(&p, cx),
            Tab::Accounts => self.accounts(&p, cx),
            Tab::Mcp => self.servers(&p, cx),
            Tab::General => self.general(&p, cx),
        };
        let v = window.viewport_size();
        div().flex().w(px(860.).min(v.width * 0.92)).h(px(680.).min(v.height * 0.86))
            .child(col().relative().flex_none().w(px(190.)).h_full().bg(p.back).px(px(10.)).py(px(16.)).gap(px(3.)).border_r_1().border_color(p.line)
                .child(heading(&p, "Settings").px(px(8.)).pb(px(10.)))
                .children(TABS.map(|(t, name)| {
                    let hover = p.raised;
                    press(name, name).px(px(11.)).py(px(5.)).rounded(p.radius(5.)).hover(move |s| s.bg(hover)).when(t == self.tab, |d| d.bg(p.raised)).child(name).on_click(cx.listener(move |me, _, _, cx| {
                        me.tab = t;
                        cx.notify();
                    }))
                }))
                .child(div().flex_1())
                .child(press("close-settings", "Close").px(px(11.)).py(px(5.)).child("Close").on_click(cx.listener(|_, _, _, cx| cx.emit(CloseSettings)))))
            .child(div().flex_1().min_w_0().h_full().child(div().size_full().px(px(24.)).py(px(20.)).child(page).overflow_y_scrollbar()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[core::prelude::v1::test]
    fn a_server_is_an_address_or_a_command() {
        let s = parse_server("n", "npx -y \"my server\" --x").unwrap();
        assert_eq!((s.command.as_deref(), s.args), (Some("npx"), vec!["-y".to_string(), "my server".into(), "--x".into()]));
        assert_eq!(parse_server("n", "https://a.b/c").unwrap().url.as_deref(), Some("https://a.b/c"));
        assert_eq!(parse_secrets("A=1\n\n B=x=y ").unwrap(), BTreeMap::from([("A".into(), "1".into()), ("B".into(), "x=y".into())]));
        assert!(parse_secrets("=x").is_err());
    }
}
