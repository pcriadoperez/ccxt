//! The window: desks on the left, totals on top, the workspace and the chat. The engine runs beside it on its own threads,
//! so closing the window leaves strategies running.
#![cfg_attr(windows, windows_subsystem = "windows")]
mod charts;
mod chat;
mod format;
mod grid;
mod kit;
mod markdown;
mod settings;
mod theme;
mod widgets;

use chat::{Chat, Composer};
use format::{ago, signed, usd};
use gpui::prelude::*;
use gpui::*;
use gpui_component::Root;
use gpui_component::input::{InputEvent, InputState};
use grid::Workspace;
use harness_engine::engine::{Engine, Event};
use harness_engine::host::Part;
use harness_engine::types::*;
use harness_engine::vault::Vault;
use kit::*;
use serde_json::json;
use settings::{ProviderForm, ProviderSaved, Settings, Tab};
use std::borrow::Cow;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use theme::{Choice, Palette};

pub const RAIL: f32 = 208.0;
pub const CHAT: f32 = 372.0;
const NAME: &str = "CCXT Harness RS";

actions!(harness, [Quit, Halt, OpenWindow, CloseWindow]);

const EXAMPLES: [&str; 4] = [
    "Watch BTC, ETH and SOL for arbitrage between OKX, KuCoin and Bitget, and paper trade it when it pays after fees",
    "Build a trend strategy for ETH on 1 hour candles, backtest it, and show me honestly how it compares to holding",
    "Compare funding rates across exchanges and explain the best carry trade right now",
    "Tell me when BTC moves more than 2% in 30 minutes, with the headlines that might explain it",
];

/// A message is waiting for the user to choose an AI.
pub struct NeedProvider(pub String);

enum Modal {
    Settings { view: Entity<Settings>, _sub: Subscription },
    Provider { form: Entity<ProviderForm>, _sub: Subscription },
    Remove(Desk),
}
enum Stage {
    Start(Entity<Composer>),
    Desk { workspace: Option<Entity<Workspace>>, chat: Entity<Chat> },
}

pub struct Shell {
    /// Without their chats, which only the chat needs.
    desks: Vec<Desk>,
    desk: String,
    stage: Option<(String, Stage)>,
    toasts: Vec<Notice>,
    alerts: bool,
    renaming: Option<(String, Entity<InputState>, Subscription)>,
    modal: Option<Modal>,
    _subs: Vec<Subscription>,
}
impl EventEmitter<NeedProvider> for Shell {}

impl Shell {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = hub(cx);
        let mut subs = vec![cx.subscribe_in(&hub, window, |me, _, e: &Event, window, cx| me.hear(e, window, cx))];
        let shell = cx.entity();
        subs.push(cx.subscribe_in(&shell, window, |me, _, e: &NeedProvider, window, cx| me.ask_provider(e.0.clone(), window, cx)));
        subs.push(cx.observe_window_appearance(window, |_, window, cx| repaint(window, cx)));
        let desk = engine(cx).store.read::<serde_json::Value>("ui.json").and_then(|v| Some(v["desk"].as_str()?.to_string())).unwrap_or_default();
        let mut me = Shell { desks: vec![], desk, stage: None, toasts: vec![], alerts: false, renaming: None, modal: None, _subs: subs };
        me.refresh(window, cx);
        me
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut desks = engine(cx).desks();
        let Some(at) = desks.iter().position(|d| d.id == self.desk).or((!desks.is_empty()).then_some(0)) else { return };
        let current = &mut desks[at];
        self.desk = current.id.clone();
        let chat = std::mem::take(&mut current.chat);
        let (started, widgets) = (!chat.is_empty() || !current.widgets.is_empty(), current.widgets.clone());
        desks.iter_mut().for_each(|d| d.chat.clear());
        self.desks = desks;
        let shell = cx.entity().downgrade();
        let id = self.desk.clone();
        let same = self.stage.as_ref().is_some_and(|s| s.0 == id);
        if !started {
            if !same || !matches!(self.stage, Some((_, Stage::Start(_)))) {
                self.stage = Some((id.clone(), Stage::Start(cx.new(|cx| Composer::new(&id, true, shell, window, cx)))));
            }
        } else {
            if !same || !matches!(self.stage, Some((_, Stage::Desk { .. }))) {
                let desk = Desk { chat, ..self.desks.iter().find(|d| d.id == id).cloned().unwrap_or_default() };
                self.stage = Some((id.clone(), Stage::Desk { workspace: None, chat: cx.new(|cx| Chat::new(desk, shell, window, cx)) }));
            }
            if let Some((_, Stage::Desk { workspace, .. })) = &mut self.stage {
                match workspace {
                    _ if widgets.is_empty() => *workspace = None,
                    Some(w) => w.update(cx, |w, cx| w.set(widgets, window, cx)),
                    None => *workspace = Some(cx.new(|cx| Workspace::new(&id, widgets, window, cx))),
                }
            }
        }
        cx.notify();
    }

    fn pick(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.desk = id.into();
        save_ui(cx, |v| v["desk"] = json!(id));
        self.refresh(window, cx);
    }

    fn hear(&mut self, e: &Event, window: &mut Window, cx: &mut Context<Self>) {
        match e {
            Event::Changed(Part::Desks) => self.refresh(window, cx),
            Event::Changed(Part::Settings) => repaint(window, cx),
            // The titles of widgets come from these.
            Event::Changed(Part::Strategies | Part::Panels) => {
                if let Some((_, Stage::Desk { workspace: Some(w), .. })) = &self.stage {
                    w.update(cx, |_, cx| cx.notify());
                }
            }
            Event::Changed(Part::Accounts | Part::Approvals) => cx.notify(),
            Event::Notice(n) => {
                self.toasts.push(n.clone());
                let extra = self.toasts.len().saturating_sub(4);
                self.toasts.drain(..extra);
                if n.level != Level::Critical {
                    let id = n.id.clone();
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(Duration::from_secs(12)).await;
                        let _ = this.update(cx, |me, cx| me.dismiss(&id, cx));
                    })
                    .detach();
                }
                cx.notify();
            }
            _ => {}
        }
    }
    fn dismiss(&mut self, id: &str, cx: &mut Context<Self>) {
        self.toasts.retain(|t| t.id != id);
        cx.notify();
    }

    fn open_settings(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.new(|cx| Settings::new(tab, window, cx));
        let _sub = cx.subscribe(&view, |me, _, _: &settings::CloseSettings, cx| {
            me.modal = None;
            cx.notify();
        });
        self.modal = Some(Modal::Settings { view, _sub });
        cx.notify();
    }
    fn ask_provider(&mut self, held: String, window: &mut Window, cx: &mut Context<Self>) {
        let form = cx.new(|cx| ProviderForm::new(window, cx));
        let _sub = cx.subscribe_in(&form, window, move |me, _, _: &ProviderSaved, window, cx| {
            let _ = engine(cx).chat(&me.desk, &held);
            me.modal = None;
            me.refresh(window, cx);
        });
        self.modal = Some(Modal::Provider { form, _sub });
        cx.notify();
    }
    fn rename(&mut self, d: &Desk, window: &mut Window, cx: &mut Context<Self>) {
        let (state, id) = (input(window, cx, d.name.clone(), "", false), d.id.clone());
        state.update(cx, |s, cx| s.focus(window, cx));
        let sub = cx.subscribe(&state, |me, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Blur | InputEvent::PressEnter { .. })
                && let Some((id, state, _)) = me.renaming.take()
            {
                engine(cx).rename_desk(&id, &text_of(&state, cx));
                cx.notify();
            }
        });
        self.renaming = Some((id, state, sub));
        cx.notify();
    }

    fn rail(&self, p: &Rc<Palette>, cx: &mut Context<Self>) -> Div {
        let desks = self.desks.iter().map(|d| {
            let (group, id, key) = (SharedString::from(d.id.clone()), d.id.clone(), |s: &str| SharedString::from(format!("{s}-{}", d.id)));
            let state = match d.state {
                DeskState::Idle => None,
                DeskState::Working => Some(("Working", dot(p.accent, true, 7.).with_animation("work", chat::pulse(1200), |d, t| d.opacity(1.0 - 0.6 * t)).into_any_element(), p.muted)),
                DeskState::Blocked => Some(("Needs you", div().flex_none().size(px(7.)).bg(p.accent).into_any_element(), p.accent)),
                DeskState::Watching => Some(("Watching", dot(p.up, false, 7.).into_any_element(), p.muted)),
            };
            let (edited, removed) = (d.clone(), d.clone());
            div().group(group.clone()).flex().items_start().rounded(p.radius(5.)).when(d.id == self.desk, |x| x.bg(p.raised))
                .child(match self.renaming.as_ref().filter(|r| r.0 == d.id) {
                    Some((_, state, _)) => text_field(state, p).into_any_element(),
                    None => press(key("pick"), &d.name).flex_1().min_w_0().px(px(8.)).py(px(7.)).child(div().max_h(relative(2. * p.leading())).line_clamp(2).child(d.name.clone()))
                        .when_some(state, |x, (label, light, color)| x.child(row().gap(px(6.)).child(light).child(small(p).text_color(color).child(label))))
                        .on_click(cx.listener(move |me, e: &ClickEvent, window, cx| if e.click_count() == 2 { me.rename(&edited, window, cx) } else { me.pick(&id, window, cx) })).into_any_element(),
                })
                .child(div().pt(px(9.)).invisible().group_hover(group, |s| s.visible()).child(close(key("close"), &format!("Close {}", d.name), p).on_click(cx.listener(move |me, _, _, cx| {
                    me.modal = Some(Modal::Remove(removed.clone()));
                    cx.notify();
                }))))
        }).collect::<Vec<_>>();
        col().relative().flex_none().w(px(RAIL)).h_full().bg(p.back).when_some(p.tiles.as_ref(), |d, t| d.child(tiles(t.back.clone(), false)))
            .child(div().window_control_area(WindowControlArea::Drag).flex_none().h(px(if cfg!(target_os = "macos") { 40. } else { 14. })).w_full())
            .child(col().id("desks").flex_1().min_h_0().overflow_y_scroll().px(px(8.)).pb(px(14.)).gap(px(2.)).child(heading(p, "Desks").px(px(8.)).pb(px(8.))).children(desks)
                .child(button("add-desk", "Add a desk", p).mt(px(8.)).mx(px(8.)).text_center().on_click(cx.listener(|me, _, window, cx| {
                    let id = engine(cx).add_desk();
                    me.pick(&id, window, cx);
                }))))
    }

    fn top(&self, p: &Rc<Palette>, e: &Arc<Engine>, cx: &mut Context<Self>) -> Div {
        let (accounts, approvals, halted) = (e.orders.views(), e.approvals(), e.settings().halted.is_some());
        let total = |real: bool| {
            let set: Vec<_> = accounts.iter().filter(|a| (a.env == Env::Live) == real).collect();
            if set.is_empty() {
                return None;
            }
            let day: f64 = set.iter().filter(|a| a.day_start_usd > 0.0).map(|a| a.equity_usd - a.day_start_usd).sum();
            Some(div().flex().items_baseline().gap(px(9.)).mr(px(18.)).child(small(p).child(if real { "Real money" } else { "Paper and test" }))
                .child(num(p, usd(set.iter().map(|a| a.equity_usd).sum(), 2)).font_weight(FontWeight::SEMIBOLD).text_size(p.size(17.)))
                .child(num(p, format!("{} today", signed(day, 2, ""))).text_color(p.tone((day * 100.0).round()))))
        };
        let waiting = approvals.first().and_then(|a| a.desk_id.clone());
        let needs = if approvals.len() == 1 { "1 decision needs you".to_string() } else { format!("{} decisions need you", approvals.len()) };
        row().relative().flex_none().w_full().min_h(px(48.)).px(px(14.)).py(px(8.)).gap(px(10.)).bg(p.back).when_some(p.tiles.as_ref(), |d, t| d.child(tiles(t.edge.clone(), true)))
            .children(total(true)).children(total(false))
            .child(div().window_control_area(WindowControlArea::Drag).flex_1().h(px(32.)))
            .when(!approvals.is_empty(), |d| d.child(primary("needs", needs, p).on_click(cx.listener(move |me, _, window, cx| if let Some(id) = &waiting { me.pick(id, window, cx) }))))
            .child(div().relative().child(button("alerts", "Alerts", p).on_click(cx.listener(|me, _, _, cx| {
                me.alerts = !me.alerts;
                cx.notify();
            }))).when(self.alerts, |d| d.child(deferred(self.popover(p, e, cx)).with_priority(1))))
            .child(button("settings", "Settings", p).on_click(cx.listener(|me, _, window, cx| me.open_settings(Tab::Ai, window, cx))))
            .child(if halted {
                primary("resume", "Trading is halted. Resume", p).on_click(|_, _, cx| engine(cx).resume())
            } else {
                danger("halt", "Halt trading", p).tooltip(|w, cx| gpui_component::tooltip::Tooltip::new("Stops every strategy and cancels every open order. Positions stay.").build(w, cx)).on_click(|_, _, cx| halt(cx))
            })
    }

    fn popover(&self, p: &Rc<Palette>, e: &Arc<Engine>, cx: &mut Context<Self>) -> impl IntoElement {
        let mut all = e.notices();
        all.reverse();
        div().id("alert-list").occlude().absolute().right_0().top(px(36.)).w(px(360.)).max_h(px(520.)).overflow_y_scroll().px(px(14.)).py(px(4.)).bg(p.bg).border_1().border_color(p.line).rounded(p.radius(6.)).shadow_lg()
            .when(all.is_empty(), |d| d.child(empty(p, "No alerts yet.")))
            .children(all.iter().take(40).enumerate().map(|(i, n)| alert(p, n).py(px(10.)).when(i > 0, |d| d.border_t_1().border_color(p.line)).child(small(p).child(ago(n.time)))))
            .on_mouse_down_out(cx.listener(|me, _, _, cx| {
                me.alerts = false;
                cx.notify();
            }))
    }

    fn start(&self, composer: &Entity<Composer>, p: &Rc<Palette>, e: &Arc<Engine>, cx: &mut Context<Self>) -> Div {
        let paper = e.settings().accounts.iter().all(|a| a.env == Env::Paper);
        div().size_full().bg(p.bg).flex().items_center().justify_center().p(px(24.)).child(col().w(px(680.)).max_w_full().gap(px(18.)).pb(px(48.))
            .child(bold("What should this desk do?").text_size(p.size(27.))).child(composer.clone())
            .child(col().children(EXAMPLES.iter().enumerate().map(|(i, t)| {
                let hover = p.text;
                press(("example", i), t).px(px(2.)).py(px(10.)).text_color(p.muted).when(i > 0, |d| d.border_t_1().border_color(p.line)).hover(move |s| s.text_color(hover)).child(*t).on_click(cx.listener(move |me, _, _, cx| {
                    let e = engine(cx);
                    if e.settings().active_provider.is_some() { drop(e.chat(&me.desk, t)) } else { cx.emit(NeedProvider(t.to_string())) }
                }))
            })))
            .child(div().text_color(p.muted).child(if paper { "Trading on paper: live prices, simulated money. Add real accounts in Settings when you are ready." } else { "It uses paper accounts unless you name a real one." })))
    }

    fn dialog(&self, m: &Modal, p: &Rc<Palette>, cx: &mut Context<Self>) -> impl IntoElement {
        let inner = match m {
            Modal::Settings { view, .. } => view.clone().into_any_element(),
            Modal::Provider { form, .. } => col().w(px(560.)).p(px(22.)).gap(px(14.)).child(heading(p, "Which AI should run your desk?")).child("Your message is kept and sent as soon as this is set up.").child(form.clone()).into_any_element(),
            Modal::Remove(d) => {
                let id = d.id.clone();
                col().w(px(420.)).p(px(22.)).gap(px(14.)).child(heading(p, format!("Close “{}”?", d.name))).child("This deletes its chat, stops and deletes its strategies, and removes its watches. Balances and order history stay.")
                    .child(row().gap(px(10.)).child(danger("really-close", "Close desk", p).on_click(cx.listener(move |me, _, window, cx| {
                        engine(cx).remove_desk(&id);
                        me.modal = None;
                        me.refresh(window, cx);
                    }))).child(button("keep", "Keep it", p).on_click(cx.listener(|me, _, _, cx| {
                        me.modal = None;
                        cx.notify();
                    })))).into_any_element()
            }
        };
        deferred(div().occlude().absolute().inset_0().flex().items_center().justify_center().bg(black().opacity(0.5))
            .child(div().id("dialog").role(gpui::Role::Dialog).overflow_hidden().bg(p.bg).border_1().border_color(p.line).rounded(p.radius(8.)).shadow_xl().child(inner)
                .on_mouse_down_out(cx.listener(|me, _, _, cx| {
                    me.modal = None;
                    cx.notify();
                })))).with_priority(2)
    }
}

fn alert(p: &Palette, n: &Notice) -> Div {
    let color = match n.level { Level::Critical => p.down, Level::Warn => p.accent, Level::Info => p.text };
    col().child(bold(n.title.clone()).text_color(color)).child(n.text.clone())
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::env::var_os("HARNESS_TIMING").is_some() {
            eprintln!("frame"); // counted by bench/measure.swift
        }
        let (p, e) = (pal(cx), engine(cx));
        let full = || StyleRefinement::default().size_full();
        let stage = match self.stage.as_ref().map(|s| &s.1) {
            Some(Stage::Start(c)) => self.start(c, &p, &e, cx),
            Some(Stage::Desk { workspace, chat }) => div().flex().size_full().gap(px(1.)).when_some(workspace.as_ref(), |d, w| d.child(div().flex_1().min_w_0().h_full().child(w.clone().cached(full()))))
                .child(div().h_full().map(|d| if workspace.is_some() { d.flex_none().w(px(CHAT)) } else { d.flex_1() }).child(chat.clone().cached(full()))),
            None => div(),
        };
        div().size_full().relative().flex().gap(px(1.)).bg(p.line).text_color(p.text).font_family(p.font.clone()).text_size(p.size(13.5)).line_height(relative(p.leading()))
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .on_key_down(cx.listener(|me, e: &KeyDownEvent, _, cx| if e.keystroke.key == "escape" && (me.modal.is_some() || me.alerts) {
                (me.modal, me.alerts) = (None, false);
                cx.notify();
            }))
            .child(self.rail(&p, cx))
            .child(col().flex_1().h_full().gap(px(1.)).child(self.top(&p, &e, cx)).child(div().flex_1().min_h_0().w_full().child(stage)))
            .child(deferred(col().absolute().left(px(220.)).bottom(px(14.)).w(px(360.)).gap(px(8.)).children(self.toasts.iter().map(|n| {
                let id = n.id.clone();
                alert(&p, n).occlude().relative().bg(p.raised).border_1().border_color(p.line).rounded(p.radius(6.)).shadow_lg().py(px(10.)).pl(px(14.)).pr(px(30.))
                    .child(div().absolute().right(px(6.)).top(px(8.)).child(close(SharedString::from(format!("toast-{id}")), "Dismiss", &p).on_click(cx.listener(move |me, _, _, cx| me.dismiss(&id, cx)))))
            }))).with_priority(3))
            .children(self.modal.as_ref().map(|m| self.dialog(m, &p, cx).into_any_element()))
            .when(p.scanlines, |d| d.child(deferred(canvas(|_, _, _| (), |b, _, window, _| {
                for y in 0..(f32::from(b.size.height) / 3.0) as i32 {
                    window.paint_quad(fill(Bounds::new(b.origin + point(px(0.), px(y as f32 * 3.0 + 2.0)), size(b.size.width, px(1.))), black().opacity(0.12)));
                }
            }).absolute().inset_0()).with_priority(4)))
    }
}

/// Recomputes the colors and redraws everything, if they changed.
fn repaint(window: &mut Window, cx: &mut App) {
    let look = engine(cx).settings().look;
    let next = Rc::new(Palette::new(cx.global::<Ui>().choice, look.as_ref(), window.appearance()));
    next.apply(cx);
    cx.global_mut::<Ui>().palette = next;
    window.refresh();
}
pub fn set_choice(c: Choice, window: &mut Window, cx: &mut App) {
    cx.global_mut::<Ui>().choice = c;
    save_ui(cx, |v| v["theme"] = json!(c.name()));
    engine(cx).set_look(None);
    repaint(window, cx);
}
fn save_ui(cx: &App, change: impl FnOnce(&mut serde_json::Value)) {
    let store = engine(cx).store.clone();
    let mut v = store.read("ui.json").filter(serde_json::Value::is_object).unwrap_or_else(|| json!({}));
    change(&mut v);
    store.write("ui.json", &v);
}

fn halt(cx: &mut App) {
    let e = engine(cx);
    tokio::spawn(async move { e.halt("You pressed halt", "user").await });
}

pub fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("HARNESS_DATA") {
        return d.into();
    }
    let home = PathBuf::from(std::env::var_os("HOME").or(std::env::var_os("USERPROFILE")).unwrap_or_default());
    match std::env::consts::OS {
        "macos" => home.join("Library/Application Support").join(NAME),
        "windows" => home.join("AppData/Roaming").join(NAME),
        _ => home.join(".config").join(NAME),
    }
}

fn show_window(cx: &mut App) {
    open(None, cx)
}
fn open(started: Option<Instant>, cx: &mut App) {
    if let Some(w) = cx.windows().first() {
        let _ = w.update(cx, |_, window, _| window.activate_window());
        cx.activate(true);
        return;
    }
    let bounds = Bounds::centered(None, size(px(1560.), px(960.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)), window_min_size: Some(size(px(980.), px(640.))),
        titlebar: Some(TitlebarOptions { title: Some(NAME.into()), appears_transparent: cfg!(target_os = "macos"), traffic_light_position: Some(point(px(14.), px(14.))) }),
        ..Default::default()
    };
    let opened = cx.open_window(options, |window, cx| {
        repaint(window, cx);
        let shell = cx.new(|cx| Shell::new(window, cx));
        cx.new(|cx| Root::new(shell, window, cx))
    });
    cx.spawn(async move |cx| {
        let opened = opened.await;
        cx.update(|cx| match opened {
            Ok(w) => {
                cx.activate(true);
                if let Some(started) = started {
                    let _ = w.update(cx, |_, window, _| window.on_next_frame(move |_, _| println!("first frame on screen after {} ms", started.elapsed().as_millis())));
                }
            }
            Err(e) => {
                eprintln!("The window could not be opened: {e}");
                cx.quit();
            }
        });
    })
    .detach();
}

/// Tells the desktop, unless the window is already in front and the news can wait.
fn announce(tag: &str, title: &str, body: &str, urgent: bool, cx: &mut App) {
    if urgent || cx.active_window().is_none() {
        cx.show_system_notification(SystemNotification { tag: SharedString::from(tag.to_string()), title: SharedString::from(title.to_string()), body: cut(body, 300).into(), actions: vec![] });
    }
}

fn main() {
    let started = Instant::now();
    let dir = data_dir();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("{} cannot be used: {e}", dir.display());
        std::process::exit(1);
    }
    // Two copies would both run the same strategies.
    let lock = std::fs::File::create(dir.join("lock")).expect("a lock file");
    if lock.try_lock().is_err() {
        eprintln!("{NAME} is already running.");
        return;
    }
    // Another data folder is another set of accounts, so its keys are stored apart too.
    let service = if std::env::var_os("HARNESS_DATA").is_some() { format!("com.ccxt.harness-rs {}", dir.display()) } else { "com.ccxt.harness-rs".into() };
    let (runtime, engine, mut events) = harness_engine::start(&dir.join("desk"), Vault::open(&service)).expect("the trading engine");
    let _inside = runtime.enter();
    let closing = engine.clone();
    let app = gpui_platform::application().with_assets(gpui_kit_assets::Assets).with_quit_mode(QuitMode::Explicit);
    app.on_reopen(show_window);
    app.run(move |cx| {
        let fonts: [&'static [u8]; 6] = [include_bytes!("../assets/ibm-plex-sans-400.ttf"), include_bytes!("../assets/ibm-plex-sans-600.ttf"), include_bytes!("../assets/ibm-plex-sans-condensed-400.ttf"), include_bytes!("../assets/ibm-plex-sans-condensed-600.ttf"), include_bytes!("../assets/ibm-plex-mono-400.ttf"), include_bytes!("../assets/vt323-400.ttf")];
        cx.text_system().add_fonts(fonts.map(Cow::Borrowed).into()).expect("the fonts");
        gpui_component::init(cx);
        let choice = Choice::parse(engine.store.read::<serde_json::Value>("ui.json").and_then(|v| Some(v["theme"].as_str()?.to_string())).as_deref().unwrap_or("dark"));
        let hub = cx.new(|_| Hub::default());
        cx.set_global(Ui { palette: Rc::new(Palette::new(choice, None, cx.window_appearance())), engine: engine.clone(), hub: hub.clone(), choice });
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_action(|_: &Halt, cx| halt(cx));
        cx.on_action(|_: &OpenWindow, cx| show_window(cx));
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None), KeyBinding::new("cmd-w", CloseWindow, None)]);
        cx.set_menus([
            Menu::new(NAME).items([MenuItem::action("Open window", OpenWindow), MenuItem::action("Halt all trading", Halt), MenuItem::separator(), MenuItem::action("Quit (stops strategies)", Quit)]),
            Menu::new("Edit").items([
                MenuItem::os_action("Cut", gpui_component::input::Cut, OsAction::Cut), MenuItem::os_action("Copy", gpui_component::input::Copy, OsAction::Copy),
                MenuItem::os_action("Paste", gpui_component::input::Paste, OsAction::Paste), MenuItem::os_action("Select All", gpui_component::input::SelectAll, OsAction::SelectAll),
            ]),
            Menu::new("Window").items([MenuItem::action("Close (strategies keep running)", CloseWindow)]),
        ]);
        cx.set_dock_menu(vec![MenuItem::action("Halt all trading", Halt)]);
        cx.on_system_notification_response(|_, cx| show_window(cx));
        if !cfg!(target_os = "macos") {
            // Without a dock there would be no way back to a closed window.
            cx.on_window_closed(|cx, _| if cx.windows().is_empty() { cx.quit() }).detach();
        }
        cx.spawn(async move |cx| {
            while let Some(e) = events.recv().await {
                cx.update(|cx| {
                    match &e {
                        Event::Notice(n) => announce(&n.id, &n.title, &n.text, n.level == Level::Critical, cx),
                        Event::Attention(a) => announce(&a.id, "Your approval is needed", &a.title, true, cx),
                        _ => {}
                    }
                    hub.update(cx, |hub, cx| {
                        match &e {
                            Event::Delta { desk, id, text } => {
                                let d = hub.drafts.entry(desk.clone()).or_default();
                                if d.0 != *id {
                                    *d = (id.clone(), String::new());
                                }
                                d.1 += text;
                            }
                            // A message that is finished, or was given up on, is no longer a draft.
                            Event::Changed(Part::Desks) if !hub.drafts.is_empty() => {
                                let desks = cx.global::<Ui>().engine.desks();
                                hub.drafts.retain(|id, draft| desks.iter().any(|d| d.id == *id && d.state == DeskState::Working && !d.chat.iter().any(|c| c.id == draft.0)));
                            }
                            _ => {}
                        }
                        cx.emit(e.clone());
                    });
                });
            }
        })
        .detach();
        open(std::env::var_os("HARNESS_TIMING").map(|_| started), cx);
    });
    closing.close();
    drop(lock);
    runtime.shutdown_timeout(Duration::from_secs(3));
}
