//! The few building blocks every part of the interface uses, and access to the engine behind it.
use crate::theme::{Choice, Palette};
use anyhow::{Result, anyhow};
use gpui::prelude::*;
use gpui::*;
use gpui_component::input::{Input, InputState};
use harness_engine::engine::{Engine, Event};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// Passes the engine's news to whichever views care.
#[derive(Default)]
pub struct Hub {
    /// Text the AI is writing right now, by desk: the message it will become, and what there is of it.
    pub drafts: HashMap<String, (String, String)>,
}
impl EventEmitter<Event> for Hub {}

pub struct Ui {
    pub engine: Arc<Engine>,
    pub hub: Entity<Hub>,
    pub palette: Rc<Palette>,
    pub choice: Choice,
}
impl Global for Ui {}

pub fn engine(cx: &App) -> Arc<Engine> {
    cx.global::<Ui>().engine.clone()
}
pub fn hub(cx: &App) -> Entity<Hub> {
    cx.global::<Ui>().hub.clone()
}
pub fn pal(cx: &App) -> Rc<Palette> {
    cx.global::<Ui>().palette.clone()
}

/// Runs engine work on the engine's threads, then hands the result back to the view.
pub fn act<T: 'static, R: Send + 'static>(cx: &mut Context<T>, work: impl Future<Output = Result<R>> + Send + 'static, done: impl FnOnce(&mut T, Result<R>, &mut Context<T>) + 'static) {
    let work = tokio::spawn(work);
    cx.spawn(async move |this, cx| {
        let r = work.await.unwrap_or_else(|e| Err(anyhow!("{e}")));
        let _ = this.update(cx, |t, cx| {
            done(t, r, cx);
            cx.notify();
        });
    })
    .detach();
}
/// The same, for results that change a text field.
pub fn act_in<T: 'static, R: Send + 'static>(window: &Window, cx: &mut Context<T>, work: impl Future<Output = Result<R>> + Send + 'static, done: impl FnOnce(&mut T, Result<R>, &mut Window, &mut Context<T>) + 'static) {
    let work = tokio::spawn(work);
    cx.spawn_in(window, async move |this, cx| {
        let r = work.await.unwrap_or_else(|e| Err(anyhow!("{e}")));
        let _ = this.update_in(cx, |t, window, cx| {
            done(t, r, window, cx);
            cx.notify();
        });
    })
    .detach();
}

pub fn row() -> Div {
    div().flex().items_center()
}
pub fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
pub fn small(p: &Palette) -> Div {
    div().text_size(p.size(12.0)).text_color(p.muted)
}
pub fn bold(text: impl Into<SharedString>) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).child(text.into())
}
pub fn num(p: &Palette, text: impl Into<SharedString>) -> Div {
    div().font_family(p.num.clone()).child(text.into())
}
pub fn error(p: &Palette, text: impl Into<SharedString>) -> Div {
    div().text_color(p.down).child(text.into())
}
pub fn empty(p: &Palette, text: impl Into<SharedString>) -> Div {
    div().py(px(6.)).text_color(p.muted).child(text.into())
}
pub fn heading(p: &Palette, text: impl Into<SharedString>) -> Div {
    bold(text).text_size(p.size(15.0))
}
pub fn dot(color: Hsla, filled: bool, size: f32) -> Div {
    div().flex_none().size(px(size)).rounded_full().border_1().border_color(color).when(filled, |d| d.bg(color))
}

type Pressed = Stateful<Div>;

/// Anything that can be pressed, by mouse, keyboard or a screen reader.
pub fn press(id: impl Into<ElementId>, label: &str) -> Pressed {
    div().id(id).role(Role::Button).aria_label(label.to_string()).tab_index(0).cursor_pointer()
}
pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, p: &Palette) -> Pressed {
    let label = label.into();
    let (hover, focus) = (p.muted, p.accent);
    press(id, &label)
        .flex_none().px(px(11.)).py(px(4.)).bg(p.raised).border_1().border_color(if p.tiles.is_some() { black() } else { p.line }).rounded(p.radius(5.)).whitespace_nowrap()
        .when(p.tiles.is_some(), |d| d.border_2())
        .hover(move |s| s.border_color(hover)).focus_visible(move |s| s.border_color(focus)).child(label)
}
pub fn primary(id: impl Into<ElementId>, label: impl Into<SharedString>, p: &Palette) -> Pressed {
    let edge = if p.tiles.is_some() { black() } else { p.accent };
    button(id, label, p).bg(p.accent).border_color(edge).text_color(p.on_accent).font_weight(FontWeight::SEMIBOLD)
}
pub fn danger(id: impl Into<ElementId>, label: impl Into<SharedString>, p: &Palette) -> Pressed {
    button(id, label, p).border_color(p.down).text_color(p.down)
}
pub fn link(id: impl Into<ElementId>, label: impl Into<SharedString>, p: &Palette) -> Pressed {
    let label = label.into();
    let (hover, focus) = (p.text, p.accent);
    press(id, &label).text_color(p.muted).underline().hover(move |s| s.text_color(hover)).focus_visible(move |s| s.text_color(focus)).child(label)
}
pub fn close(id: impl Into<ElementId>, label: &str, p: &Palette) -> Pressed {
    let (hover, focus) = (p.text, p.accent);
    press(id, label).flex_none().px(px(5.)).text_size(px(16.)).line_height(px(16.)).text_color(p.muted).hover(move |s| s.text_color(hover)).focus_visible(move |s| s.text_color(focus)).child("×")
}
/// A button that cannot be pressed right now looks faded and does nothing.
pub fn unless(off: bool, b: Pressed, on: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Pressed {
    if off { b.opacity(0.5).cursor_default() } else { b.on_click(on) }
}

pub fn tag(p: &Palette, text: impl Into<SharedString>, strong: bool) -> Div {
    let c = if strong { p.accent } else { p.muted };
    div().flex_none().text_size(p.size(11.5)).px(px(6.)).border_1().border_color(if strong { p.accent } else { p.line }).rounded(p.radius(3.)).text_color(c).child(text.into())
}

/// What a choice does to the view that shows it.
pub fn picked<T: 'static, V: 'static>(cx: &Context<T>, f: impl Fn(&mut T, &V, &mut Window, &mut Context<T>) + 'static) -> impl Fn(&V, &mut Window, &mut App) + 'static {
    let me = cx.entity().downgrade();
    move |v, window, cx| drop(me.update(cx, |me, cx| f(me, v, window, cx)))
}

/// A row of choices of which one is on.
pub fn segments<V: Clone + PartialEq + 'static>(id: &str, p: &Palette, items: &[(V, SharedString, Option<Hsla>)], on: Option<&V>, wide: bool, pick: impl Fn(&V, &mut Window, &mut App) + 'static) -> Div {
    let pick = Rc::new(pick);
    let n = items.len();
    row().children(items.iter().enumerate().map(|(i, (value, label, tint))| {
        let (active, value, pick) = (on == Some(value), value.clone(), pick.clone());
        let r = p.radius(5.);
        let focus = p.accent;
        press(SharedString::from(format!("{id}-{i}")), label)
            .aria_selected(active).border_1().border_color(p.line).text_size(p.size(12.5)).text_color(if active { tint.unwrap_or(p.text) } else { p.muted })
            .when(i > 0, |d| d.ml(px(-1.))).when(i == 0, |d| d.rounded_l(r)).when(i + 1 == n, |d| d.rounded_r(r)).when(active, |d| d.bg(p.raised))
            .map(|d| if wide { d.flex_1().py(px(6.)).text_center() } else { d.px(px(8.)).py(px(2.)) })
            .focus_visible(move |s| s.border_color(focus))
            .on_click(move |_, w, cx| pick(&value, w, cx)).child(label.clone())
    }))
}

pub fn text_field(state: &Entity<InputState>, p: &Palette) -> Div {
    div().w_full().bg(p.back).rounded(p.radius(5.)).child(Input::new(state).bg(p.back).rounded(p.radius(5.)))
}
pub fn field(p: &Palette, label: impl Into<SharedString>, control: impl IntoElement, hint: Option<SharedString>) -> Div {
    col().gap(px(4.)).child(bold(label)).child(control).when_some(hint, |d, h| d.child(small(p).child(h)))
}
pub fn input(window: &mut Window, cx: &mut App, value: impl Into<SharedString>, placeholder: impl Into<SharedString>, secret: bool) -> Entity<InputState> {
    let (value, placeholder) = (value.into(), placeholder.into());
    cx.new(|cx| InputState::new(window, cx).default_value(value).placeholder(placeholder).masked(secret))
}
pub fn text_of(state: &Entity<InputState>, cx: &App) -> String {
    state.read(cx).value().trim().to_string()
}
pub fn number_of(state: &Entity<InputState>, cx: &App) -> f64 {
    text_of(state, cx).replace(',', "").parse().unwrap_or(f64::NAN)
}

/// Fills what it is placed in with the chunky tiles of a "blocks" look.
pub fn tiles(image: Arc<RenderImage>, only_top: bool) -> impl IntoElement {
    canvas(|_, _, _| (), move |b, _, window, _| crate::theme::paint_tiles(&image, b, only_top, window)).absolute().inset_0()
}
