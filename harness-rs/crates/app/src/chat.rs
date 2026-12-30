//! The conversation with the AI, the approval cards and the message box.
use crate::kit::*;
use crate::markdown::{code, markdown};
use crate::theme::Palette;
use crate::{NeedProvider, Shell};
use gpui::prelude::*;
use gpui::*;
use gpui_component::input::{InputEvent, Textarea, TextareaState};
use gpui_component::scroll::ScrollableElement;
use harness_engine::engine::Event;
use harness_engine::host::Part;
use harness_engine::types::{Role, *};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// A card that appears or moves under the cursor must not take a click meant for the one before it.
const SETTLE: Duration = Duration::from_millis(700);
/// Older messages are drawn only when asked for.
const SHOWN: usize = 150;

pub struct Composer {
    desk: String,
    big: bool,
    state: Entity<TextareaState>,
    error: Option<String>,
    choosing: bool,
    hint: &'static str,
    shell: WeakEntity<Shell>,
    _subs: [Subscription; 2],
}

impl Composer {
    pub fn new(desk: &str, big: bool, shell: WeakEntity<Shell>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let rows = if big { 3 } else { 1 };
        let state = cx.new(|cx| TextareaState::new(window, cx).auto_grow(rows, 10).submit_on_enter(true));
        state.update(cx, |s, cx| s.focus(window, cx));
        let typed = cx.subscribe_in(&state, window, |me, _, e: &InputEvent, window, cx| match e {
            InputEvent::PressEnter { shift: false, .. } => me.send(window, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        });
        let hub = hub(cx);
        let news = cx.subscribe(&hub, |_, _, e: &Event, cx| if matches!(e, Event::Changed(Part::Desks | Part::Settings)) { cx.notify() });
        Composer { desk: desk.into(), big, state, error: None, choosing: false, hint: "", shell, _subs: [typed, news] }
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.state.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        let e = engine(cx);
        if e.settings().active_provider.is_none() {
            let _ = self.shell.update(cx, |_, cx| cx.emit(NeedProvider(text)));
            return;
        }
        match e.chat(&self.desk, &text) {
            Ok(()) => {
                self.error = None;
                self.state.update(cx, |s, cx| s.set_value("", window, cx));
            }
            Err(e) => self.error = Some(e.to_string()),
        }
        cx.notify();
    }
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (p, e) = (pal(cx), engine(cx));
        let (s, blank) = (e.settings(), self.state.read(cx).value().trim().is_empty());
        let working = e.desks().iter().any(|d| d.id == self.desk && matches!(d.state, DeskState::Working | DeskState::Blocked));
        let hint = if self.big { "Describe a strategy, ask a question, or name something to watch" } else if working { "Add something while it works" } else { "Ask, or tell it to change something" };
        if self.hint != hint {
            self.hint = hint;
            self.state.update(cx, |s, cx| s.set_placeholder(hint, window, cx));
        }
        let focused = self.state.read(cx).focus_handle(cx).is_focused(window);
        let active = s.providers.iter().find(|x| Some(&x.id) == s.active_provider.as_ref());
        let model = match active {
            None => small(&p).child("No AI chosen yet").into_any_element(),
            Some(a) if s.providers.len() == 1 => small(&p).truncate().child(a.model.clone()).into_any_element(),
            Some(a) => div().relative()
                .child(press("model", "Choose the AI model").text_size(p.size(12.)).text_color(p.muted).child(format!("{} ▾", a.model)).on_click(cx.listener(|me, _, _, cx| {
                    me.choosing = !me.choosing;
                    cx.notify();
                })))
                .when(self.choosing, |d| d.child(deferred(col().occlude().absolute().bottom(px(24.)).left_0().min_w(px(220.)).py(px(4.)).bg(p.bg).border_1().border_color(p.line).rounded(p.radius(6.)).children(s.providers.iter().map(|x| {
                    let id = x.id.clone();
                    press(SharedString::from(format!("use-{id}")), &x.model).px(px(12.)).py(px(5.)).whitespace_nowrap().hover(|h| h.bg(p.raised)).child(x.model.clone()).on_click(cx.listener(move |me, _, _, cx| {
                        engine(cx).use_provider(&id);
                        me.choosing = false;
                        cx.notify();
                    }))
                })).on_mouse_down_out(cx.listener(|me, _, _, cx| {
                    me.choosing = false;
                    cx.notify();
                })))))
                .into_any_element(),
        };
        let desk = self.desk.clone();
        col().w_full().bg(p.back).border_1().border_color(if focused { p.muted } else { p.line }).rounded(p.radius(7.)).pt(px(8.)).pr(px(8.)).pb(px(8.)).pl(px(12.))
            .child(div().mx(px(-10.)).child(Textarea::new(&self.state).appearance(false).bordered(false).px_0().py_0().text_size(p.size(if self.big { 16. } else { 13.5 })).aria_label("Message")))
            .child(row().gap(px(10.)).pt(px(4.)).child(model).child(div().flex_1()).child(if working && blank {
                button("stop", "Stop", &p).on_click(move |_, _, cx| engine(cx).stop_agent(&desk))
            } else {
                unless(blank, primary("send", "Send", &p), cx.listener(|me, _, window, cx| me.send(window, cx)))
            }))
            .when_some(self.error.clone(), |d, e| d.child(error(&p, e)))
    }
}

pub struct Chat {
    desk: Desk,
    composer: Entity<Composer>,
    /// Where each card is in the list and since when.
    cards: HashMap<String, (usize, Instant)>,
    open: HashSet<String>,
    all: bool,
    scroll: ScrollHandle,
    pinned: bool,
    _hub: Subscription,
}

impl Chat {
    pub fn new(desk: Desk, shell: WeakEntity<Shell>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = hub(cx);
        let _hub = cx.subscribe(&hub, |me, _, e: &Event, cx| match e {
            Event::Changed(Part::Desks) => {
                if let Some(d) = engine(cx).desks().into_iter().find(|d| d.id == me.desk.id) {
                    me.desk = d;
                    cx.notify();
                }
            }
            Event::Changed(Part::Approvals) => cx.notify(),
            Event::Delta { desk, .. } if *desk == me.desk.id => cx.notify(),
            _ => {}
        });
        let composer = cx.new(|cx| Composer::new(&desk.id, false, shell, window, cx));
        Chat { desk, composer, cards: HashMap::new(), open: HashSet::new(), all: false, scroll: ScrollHandle::new(), pinned: true, _hub }
    }

    fn toggle(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.open.remove(id) {
            self.open.insert(id.into());
        }
        cx.notify();
    }

    fn card(&mut self, a: &Approval, place: usize, p: &Rc<Palette>, cx: &mut Context<Self>) -> Div {
        let entry = self.cards.entry(a.id.clone()).or_insert((usize::MAX, Instant::now()));
        if entry.0 != place {
            *entry = (place, Instant::now());
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SETTLE).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        let since = entry.1;
        let settled = since.elapsed() >= SETTLE;
        let minutes = ((a.expires - now()) as f64 / 60_000.0).ceil().max(1.0);
        let decide = |ok: bool| {
            let id = a.id.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| if since.elapsed() >= SETTLE { engine(cx).decide(&id, ok) }
        };
        let id = |s: &str| SharedString::from(format!("{s}-{}", a.id));
        let (key, open) = (format!("code-{}", a.id), self.open.contains(&format!("code-{}", a.id)));
        col().gap(px(10.)).p(px(12.)).border_1().border_color(p.accent).rounded(p.radius(6.))
            .child(bold(a.title.clone()))
            .child(col().gap(px(4.)).children(a.lines.iter().map(|l| div().flex().gap(px(8.)).child(div().w(relative(0.34)).flex_none().text_color(p.muted).child(l.label.clone())).child(num(p, l.value.clone()).flex_1().min_w_0()))))
            .when_some(a.why.clone().filter(|w| !w.is_empty()), |d, w| d.child(w))
            .when_some(a.code.clone(), |d, c| d.child(link(id("read"), if open { "Hide the code" } else { "Read the code" }, p).on_click(cx.listener(move |me, _, _, cx| me.toggle(&key, cx)))).when(open, |d| d.child(code(id("source"), p, c))))
            .child(row().flex_wrap().gap(px(10.)).child(unless(!settled, primary(id("yes"), "Approve", p), decide(true))).child(unless(!settled, button(id("no"), "Decline", p), decide(false))).child(small(p).child(format!("Declines itself in {minutes} min"))))
    }

    fn tools(&self, items: &[ChatItem], p: &Rc<Palette>, cx: &mut Context<Self>) -> Div {
        let cards: Vec<&ToolCard> = items.iter().filter_map(|i| i.tool.as_ref()).collect();
        let Some(last) = cards.last() else { return div() };
        let running = cards.iter().find(|t| t.status == ToolStatus::Running);
        let failed = cards.iter().filter(|t| t.status == ToolStatus::Error).count();
        let mut label = running.unwrap_or(last).label.clone();
        if cards.len() > 1 {
            label += &format!(" and {} more", cards.len() - 1);
        }
        if failed > 0 {
            label += &format!(", {failed} retried");
        }
        let (id, open) = (items[0].id.clone(), self.open.contains(&items[0].id));
        let light = dot(if running.is_some() { p.accent } else { p.line }, true, 6.);
        let light = if running.is_some() { light.with_animation("pulse", pulse(800), |d, t| d.opacity(1.0 - 0.6 * t)).into_any_element() } else { light.into_any_element() };
        col().text_size(p.size(12.5)).text_color(p.muted)
            .child(press(SharedString::from(format!("tools-{id}")), &label).flex().items_center().gap(px(8.)).child(light).child(div().flex_1().min_w_0().child(label.clone())).on_click(cx.listener(move |me, _, _, cx| me.toggle(&id, cx))))
            .when(open, |d| d.child(col().pt(px(6.)).pl(px(14.)).gap(px(4.)).children(items.iter().filter_map(|i| {
                let (t, id) = (i.tool.as_ref()?, format!("detail-{}", i.id));
                let shown = self.open.contains(&id);
                let key = id.clone();
                Some(col().child(press(SharedString::from(id.clone()), &t.label).when(t.status == ToolStatus::Error, |d| d.text_color(p.down)).child(format!("{} {}", if shown { "▾" } else { "▸" }, t.label)).on_click(cx.listener(move |me, _, _, cx| me.toggle(&key, cx))))
                    .when(shown, |d| d.child(code(SharedString::from(format!("{id}-text")), p, t.detail.clone().unwrap_or("Running…".into())))))
            }))))
    }
}

pub fn pulse(ms: u64) -> Animation {
    let mut a = Animation::new(Duration::from_millis(ms * 2)).repeat().with_easing(|t| 1.0 - (2.0 * t - 1.0).abs());
    a.max_fps = Some(12.0); // a blinking dot is no reason to draw at full speed
    a
}

impl Render for Chat {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (p, e) = (pal(cx), engine(cx));
        let draft = hub(cx).read(cx).drafts.get(&self.desk.id).filter(|d| !self.desk.chat.iter().any(|c| c.id == d.0)).map(|d| d.1.clone());
        let desk = std::mem::take(&mut self.desk);
        let skipped = if self.all { 0 } else { desk.chat.len().saturating_sub(SHOWN) };
        let mut flow: Vec<AnyElement> = vec![];
        if skipped > 0 {
            flow.push(link("earlier", format!("Show {skipped} earlier messages"), &p).on_click(cx.listener(|me, _, _, cx| {
                (me.all, me.pinned) = (true, false);
                cx.notify();
            })).into_any_element());
        }
        let shown = &desk.chat[skipped..];
        let mut i = 0;
        while i < shown.len() {
            let m = &shown[i];
            let from = i;
            i += 1;
            flow.push(match m.role {
                Role::Tool => {
                    while i < shown.len() && shown[i].role == Role::Tool {
                        i += 1;
                    }
                    self.tools(&shown[from..i], &p, cx).into_any_element()
                }
                Role::User => div().flex().justify_end().child(div().max_w(relative(0.92)).px(px(12.)).py(px(8.)).bg(p.raised).rounded(p.radius(6.)).child(gpui_base::SelectableText::new(SharedString::from(m.id.clone()), m.text.clone()).in_paint_order())).into_any_element(),
                Role::Event => div().pl(px(10.)).border_l_2().border_color(p.line).text_size(p.size(12.5)).text_color(p.muted).child(m.text.clone()).into_any_element(),
                Role::Error => error(&p, m.text.clone()).into_any_element(),
                Role::Assistant => markdown(&m.id, &p, &m.text).into_any_element(),
            });
        }
        let busy = shown.iter().any(|c| c.tool.as_ref().is_some_and(|t| t.status == ToolStatus::Running));
        if desk.state == DeskState::Working && draft.is_none() && !busy {
            flow.push(div().text_color(p.muted).text_size(p.size(12.5)).child("Thinking").with_animation("thinking", pulse(1000), |d, t| d.opacity(1.0 - 0.6 * t)).into_any_element());
        }
        if let Some(text) = draft {
            flow.push(markdown("draft", &p, &text).into_any_element());
        }
        let mine: Vec<Approval> = e.approvals().into_iter().filter(|a| a.desk_id.is_none() || a.desk_id.as_ref() == Some(&desk.id)).collect();
        self.cards.retain(|id, _| mine.iter().any(|a| a.id == *id));
        for (i, a) in mine.iter().enumerate() {
            flow.push(self.card(a, i, &p, cx).into_any_element());
        }
        self.desk = desk;
        if self.pinned {
            self.scroll.scroll_to_bottom();
        }
        col().size_full().bg(p.bg)
            .child(div().relative().flex_1().min_h_0().child(div().id("messages").size_full().overflow_y_scroll().track_scroll(&self.scroll)
                .on_scroll(cx.listener(|me, e: &ScrollEvent, _, cx| {
                    let left = me.scroll.max_offset().y + me.scroll.offset().y - e.delta.pixel_delta(px(20.)).y;
                    let pinned = left < px(60.);
                    if pinned != me.pinned {
                        me.pinned = pinned;
                        cx.notify();
                    }
                }))
                .child(div().p(px(14.)).w_full().flex().justify_center().child(col().w_full().max_w(px(720.)).gap(px(12.)).children(flow)))).vertical_scrollbar(&self.scroll))
            .child(div().flex_none().w_full().px(px(10.)).pb(px(10.)).flex().justify_center().child(div().w_full().max_w(px(740.)).child(self.composer.clone())))
    }
}
