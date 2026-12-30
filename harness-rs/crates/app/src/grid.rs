//! The 12-column grid of widgets. Drag a title to move one, or its corner to resize it. Widgets always slide up into free space.
use crate::kit::*;
use crate::widgets::{WidgetView, title};
use gpui::prelude::*;
use gpui::*;
use harness_engine::types::WidgetSpec;
use std::collections::HashMap;

const ROW: f32 = 41.0;

pub struct Workspace {
    desk: String,
    widgets: Vec<WidgetSpec>,
    views: HashMap<String, Entity<WidgetView>>,
    drag: Option<Drag>,
    scroll: ScrollHandle,
}
struct Drag {
    id: String,
    resize: bool,
    start: Point<Pixels>,
    by: Point<Pixels>,
    before: Vec<WidgetSpec>,
}

fn overlap(a: &WidgetSpec, b: &WidgetSpec) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// Places every widget as high as it can go. The one being moved goes before others that start on the same row.
fn settle(widgets: &[WidgetSpec], first: &str) -> Vec<WidgetSpec> {
    let mut order: Vec<&WidgetSpec> = widgets.iter().collect();
    order.sort_by_key(|w| (w.y, w.id != first, w.x));
    let mut placed: Vec<WidgetSpec> = vec![];
    for w in order {
        let mut w = w.clone();
        w.y = 0;
        while let Some(hit) = placed.iter().filter(|o| overlap(o, &w)).map(|o| o.y + o.h).max() {
            w.y = hit.max(w.y + 1);
        }
        placed.push(w);
    }
    widgets.iter().map(|w| placed.iter().find(|x| x.id == w.id).unwrap().clone()).collect()
}

impl Workspace {
    pub fn new(desk: &str, widgets: Vec<WidgetSpec>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut me = Workspace { desk: desk.into(), widgets: vec![], views: HashMap::new(), drag: None, scroll: ScrollHandle::new() };
        me.set(widgets, window, cx);
        me
    }

    pub fn set(&mut self, widgets: Vec<WidgetSpec>, window: &mut Window, cx: &mut Context<Self>) {
        if self.widgets == widgets || self.drag.is_some() {
            return;
        }
        self.views.retain(|id, _| widgets.iter().any(|w| w.id == *id));
        for w in &widgets {
            match self.views.get(&w.id) {
                Some(v) => v.update(cx, |v, cx| if v.spec != *w { v.change(w.clone(), window, cx) }),
                None => {
                    let view = cx.new(|cx| WidgetView::new(&self.desk, w.clone(), window, cx));
                    self.views.insert(w.id.clone(), view);
                }
            }
        }
        self.widgets = widgets;
        cx.notify();
    }

    fn moved(&mut self, at: Point<Pixels>, column: f32, cx: &mut Context<Self>) {
        let Some(d) = &mut self.drag else { return };
        d.by = at - d.start;
        let (dx, dy) = ((f32::from(d.by.x) / column).round() as i32, (f32::from(d.by.y) / ROW).round() as i32);
        let mut next = d.before.clone();
        if let Some(w) = next.iter_mut().find(|w| w.id == d.id) {
            if d.resize {
                (w.w, w.h) = ((w.w + dx).clamp(2, 12 - w.x), (w.h + dy).max(2));
            } else {
                (w.x, w.y) = ((w.x + dx).clamp(0, 12 - w.w), (w.y + dy).max(0));
            }
        }
        self.widgets = settle(&next, &d.id);
        cx.notify();
    }

    fn dropped(&mut self, cx: &mut Context<Self>) {
        if let Some(d) = self.drag.take() {
            if d.before != self.widgets {
                engine(cx).move_widgets(&self.desk, &self.widgets);
            }
            cx.notify();
        }
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (p, e) = (pal(cx), engine(cx));
        let width = f32::from(window.viewport_size().width) - crate::RAIL - crate::CHAT - 2.0;
        let column = (width - 11.0) / 12.0 + 1.0;
        let place = move |w: &WidgetSpec| (w.x as f32 * column, w.y as f32 * ROW, w.w as f32 * column - 1.0, w.h as f32 * ROW - 1.0);
        let tall = self.widgets.iter().map(|w| w.y + w.h).max().unwrap_or(0) as f32 * ROW;
        let mut cards: Vec<(bool, AnyElement)> = vec![];
        for w in &self.widgets {
            let Some(view) = self.views.get(&w.id) else { continue };
            let (mut x, mut y, mut wide, mut high) = place(w);
            let dragged = self.drag.as_ref().filter(|d| d.id == w.id);
            if let Some(d) = dragged {
                cards.push((false, div().absolute().left(px(x)).top(px(y)).w(px(wide)).h(px(high)).bg(p.accent.opacity(0.2)).into_any_element()));
                let (a, b, c, h) = place(d.before.iter().find(|o| o.id == w.id).unwrap());
                let (dx, dy) = (f32::from(d.by.x), f32::from(d.by.y));
                (x, y, wide, high) = if d.resize { (a, b, (c + dx).max(120.0), (h + dy).max(80.0)) } else { (a + dx, b + dy, c, h) };
            }
            let grab = |resize: bool| {
                let id = w.id.clone();
                cx.listener(move |me: &mut Self, e: &MouseDownEvent, _, cx| {
                    me.drag = Some(Drag { id: id.clone(), resize, start: e.position, by: Default::default(), before: me.widgets.clone() });
                    cx.stop_propagation();
                    cx.notify();
                })
            };
            let (group, id, desk) = (SharedString::from(format!("card-{}", w.id)), w.id.clone(), self.desk.clone());
            let name = title(w, &e);
            let card = col().group(group.clone()).absolute().left(px(x)).top(px(y)).w(px(wide)).h(px(high)).bg(p.bg).overflow_hidden()
                .when(p.tiles.is_some(), |d| d.border_2().border_color(black()))
                .when(dragged.is_some(), |d| d.opacity(0.92).border_1().border_color(p.accent))
                .child(row().flex_none().gap(px(8.)).pt(px(7.)).pr(px(8.)).pb(px(5.)).pl(px(12.)).cursor(CursorStyle::OpenHand).on_mouse_down(MouseButton::Left, grab(false))
                    .child(div().flex_1().min_w_0().truncate().text_size(p.size(12.5)).font_weight(FontWeight::SEMIBOLD).child(name.clone()))
                    .child(div().invisible().group_hover(group.clone(), |s| s.visible()).child(close(SharedString::from(format!("close-{id}")), &format!("Remove {name}"), &p).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).on_click(move |_, _, cx| engine(cx).remove_widget(&desk, &id)))))
                .child(div().flex_1().min_h_0().w_full().child(view.clone().cached(StyleRefinement::default().size_full())))
                .child(div().absolute().right_0().bottom_0().size(px(14.)).cursor(CursorStyle::ResizeUpLeftDownRight).on_mouse_down(MouseButton::Left, grab(true))
                    .invisible().group_hover(group, |s| s.visible()).child(div().absolute().right(px(3.)).bottom(px(3.)).size(px(7.)).border_r_2().border_b_2().border_color(p.muted)));
            // The gaps between cards show this, which draws the lines of the grid.
            cards.push((dragged.is_some(), div().absolute().left(px(x - 1.0)).top(px(y - 1.0)).w(px(wide + 2.0)).h(px(high + 2.0)).bg(p.line).into_any_element()));
            cards.push((dragged.is_some(), card.into_any_element()));
        }
        cards.sort_by_key(|c| c.0); // the one in hand is drawn last, on top
        div().id("workspace").size_full().relative().bg(p.back).overflow_y_scroll().track_scroll(&self.scroll)
            .when(self.drag.is_some(), |d| {
                d.on_mouse_move(cx.listener(move |me, e: &MouseMoveEvent, _, cx| if e.pressed_button == Some(MouseButton::Left) { me.moved(e.position, column, cx) } else { me.dropped(cx) }))
                    .on_mouse_up(MouseButton::Left, cx.listener(|me, _, _, cx| me.dropped(cx)))
                    .on_mouse_up_out(MouseButton::Left, cx.listener(|me, _, _, cx| me.dropped(cx)))
            })
            .child(div().relative().w_full().h(px(tall)).when_some(p.tiles.as_ref(), |d, t| d.child(tiles(t.back.clone(), false))).children(cards.into_iter().map(|c| c.1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn w(id: &str, x: i32, y: i32, w: i32, h: i32) -> WidgetSpec {
        WidgetSpec { id: id.into(), x, y, w, h, ..Default::default() }
    }
    #[core::prelude::v1::test]
    fn widgets_never_overlap_and_slide_up() {
        let out = settle(&[w("a", 0, 0, 6, 4), w("b", 0, 9, 6, 4), w("c", 6, 2, 6, 3)], "");
        assert_eq!(out.iter().map(|w| w.y).collect::<Vec<_>>(), [0, 4, 0]);
        // Dropped on another one, the moved widget takes the place and pushes the other down.
        let out = settle(&[w("a", 0, 0, 6, 4), w("b", 2, 0, 6, 4)], "b");
        assert_eq!(out.iter().map(|w| w.y).collect::<Vec<_>>(), [4, 0]);
        for (i, a) in out.iter().enumerate() {
            assert!(out[i + 1..].iter().all(|b| !overlap(a, b)));
        }
    }
}
