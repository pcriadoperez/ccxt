//! Candles and lines, painted straight to the GPU. Scroll to zoom, drag to move along the time axis.
use crate::format::{price, time};
use crate::kit::pal;
use crate::theme::Palette;
use gpui::prelude::*;
use gpui::*;
use harness_engine::markets::{Candle, step_ms};
use harness_engine::types::{OrderRecord, Side};
use std::rc::Rc;
use std::sync::Arc;

const AXIS_H: f32 = 22.0;
const PAD: f32 = 5.0;

pub type Format = fn(f64) -> String;

#[derive(Clone, PartialEq)]
pub struct Line {
    pub label: String,
    pub color: Hsla,
    pub points: Vec<(i64, f64)>,
}
#[derive(Clone, Copy, PartialEq)]
pub struct Fill {
    pub time: i64,
    pub buy: bool,
}

enum Data {
    Candles { rows: Arc<Vec<Candle>>, fills: Vec<Fill>, step: i64, digits: usize },
    Lines { times: Vec<i64>, lines: Vec<Line>, area: bool, format: Format },
}

pub struct Plot {
    data: Rc<Data>,
    /// What is on screen, counted in candles or points from the first.
    from: f64,
    to: f64,
    moved: bool,
    hover: Option<Point<Pixels>>,
    drag: Option<(Pixels, f64, f64)>,
    bounds: Bounds<Pixels>,
}

impl Data {
    fn len(&self) -> usize {
        match self {
            Data::Candles { rows, .. } => rows.len(),
            Data::Lines { times, .. } => times.len(),
        }
    }
    fn time(&self, i: usize) -> i64 {
        match self {
            Data::Candles { rows, .. } => rows[i][0] as i64,
            Data::Lines { times, .. } => times[i],
        }
    }
    fn write(&self, v: f64) -> String {
        match self {
            Data::Candles { digits, .. } => price(Some(v), Some(*digits)),
            Data::Lines { format, .. } => format(v),
        }
    }
}

impl Plot {
    pub fn candles() -> Plot {
        Self::with(Data::Candles { rows: Default::default(), fills: vec![], step: 60_000, digits: 2 })
    }
    pub fn lines(area: bool, format: Format) -> Plot {
        Self::with(Data::Lines { times: vec![], lines: vec![], area, format })
    }
    fn with(data: Data) -> Plot {
        Plot { data: Rc::new(data), from: 0.0, to: 1.0, moved: false, hover: None, drag: None, bounds: Bounds::default() }
    }
    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn set_candles(&mut self, next: Arc<Vec<Candle>>, orders: &[OrderRecord], timeframe: &str, cx: &mut Context<Self>) {
        let Some(last) = next.last() else { return };
        let old = self.data.len();
        let digits = match last[4] { p if p >= 1000.0 => 1, p if p >= 10.0 => 2, p if p >= 0.1 => 4, _ => 7 };
        let first = next[0][0] as i64;
        let fills = orders.iter().filter(|o| o.time >= first && o.filled > 0.0).map(|o| Fill { time: o.time, buy: o.intent.side == Side::Buy }).collect();
        let n = next.len() as f64;
        if old == 0 {
            (self.from, self.to) = (n - 120.0, n + 3.0);
        } else if self.to >= old as f64 {
            // The newest candle is on screen: keep it there.
            let by = n - old as f64;
            (self.from, self.to) = (self.from + by, self.to + by);
        }
        self.data = Rc::new(Data::Candles { rows: next, fills, step: step_ms(timeframe).unwrap_or(60_000), digits });
        cx.notify();
    }

    pub fn set_lines(&mut self, next: Vec<Line>, cx: &mut Context<Self>) {
        let Data::Lines { lines, area, format, .. } = &*self.data else { return };
        if *lines == next {
            return;
        }
        let mut times: Vec<i64> = next.iter().flat_map(|l| l.points.iter().map(|p| p.0)).collect();
        times.sort_unstable();
        times.dedup();
        let (area, format, n, old) = (*area, *format, times.len() as f64, self.data.len() as f64);
        if !self.moved {
            (self.from, self.to) = (0.0, n.max(2.0));
        } else if self.to >= old {
            (self.from, self.to) = (self.from + n - old, self.to + n - old);
        }
        self.data = Rc::new(Data::Lines { times, lines: next, area, format });
        cx.notify();
    }

    fn zoom(&mut self, delta: Point<Pixels>, at: Pixels, cx: &mut Context<Self>) {
        let n = self.data.len() as f64;
        let width = f64::from(self.bounds.size.width).max(1.0);
        let span = self.to - self.from;
        self.moved = true;
        if delta.x.abs() > delta.y.abs() {
            let by = -f64::from(delta.x) / width * span;
            (self.from, self.to) = (self.from + by, self.to + by);
        } else {
            let next = (span * (-f64::from(delta.y) / 300.0).clamp(-0.5, 0.5).exp()).clamp(10.0, (n * 1.5).max(20.0));
            let share = (f64::from(at - self.bounds.left()) / width).clamp(0.0, 1.0);
            self.from += (span - next) * share;
            self.to = self.from + next;
        }
        self.keep_inside();
        cx.notify();
    }
    /// At least a few candles stay on screen.
    fn keep_inside(&mut self) {
        let (n, span) = (self.data.len() as f64, self.to - self.from);
        self.from = self.from.clamp(5.0 - span, (n - 5.0).max(5.0 - span));
        self.to = self.from + span;
    }
}

struct Painter<'a> {
    p: &'a Palette,
    font: Font,
    size: Pixels,
}
impl Painter<'_> {
    fn shape(&self, text: String, color: Hsla, window: &mut Window) -> ShapedLine {
        let run = TextRun { len: text.len(), font: self.font.clone(), color, background_color: None, underline: None, strikethrough: None };
        window.text_system().shape_line(text.into(), self.size, &[run], None)
    }
    fn write(&self, line: &ShapedLine, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
        let _ = line.paint(at, self.size * 1.3, TextAlign::Left, None, window, cx);
    }
    /// A label on a colored box, used on both axes.
    fn badge(&self, text: String, color: Hsla, back: Hsla, right_of: Option<Pixels>, middle: Point<Pixels>, window: &mut Window, cx: &mut App) {
        let line = self.shape(text, color, window);
        let h = self.size * 1.3;
        let x = right_of.map_or(middle.x - line.width / 2., |x| x + px(PAD));
        let y = middle.y - h / 2.;
        window.paint_quad(fill(Bounds::new(point(x - px(PAD), y - px(1.)), size(line.width + px(PAD * 2.), h + px(2.))), back));
        self.write(&line, point(x, y), window, cx);
    }
}

fn nice_step(range: f64, lines: f64) -> f64 {
    let raw = range / lines.max(1.0);
    let unit = 10f64.powf(raw.log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|m| m * unit).find(|s| *s >= raw).unwrap_or(raw)
}

fn paint(data: &Data, from: f64, to: f64, hover: Option<Point<Pixels>>, bounds: Bounds<Pixels>, p: &Palette, window: &mut Window, cx: &mut App) {
    let n = data.len();
    if n == 0 || bounds.size.width < px(60.) || bounds.size.height < px(50.) {
        return;
    }
    let pen = Painter { p, font: font(p.num.clone()), size: p.chart_size() };
    let (first, last) = (from.floor().max(0.0) as usize, (to.ceil().max(1.0) as usize).min(n));
    if first >= last {
        return;
    }
    // The scale fits what is on screen.
    let (mut low, mut high) = (f64::MAX, f64::MIN);
    match data {
        Data::Candles { rows, .. } => rows[first..last].iter().for_each(|r| (low, high) = (low.min(r[3]), high.max(r[2]))),
        Data::Lines { times, lines, .. } => {
            let (a, b) = (times[first], times[last - 1]);
            lines.iter().flat_map(|l| &l.points).filter(|p| (a..=b).contains(&p.0)).for_each(|p| (low, high) = (low.min(p.1), high.max(p.1)));
        }
    }
    if low > high {
        return;
    }
    if high - low < 1e-12 {
        let by = (high.abs() * 0.001).max(1e-6);
        (low, high) = (low - by, high + by);
    }
    let candles = matches!(data, Data::Candles { .. });
    let height = f64::from(bounds.size.height) - AXIS_H as f64;
    let (top, bottom) = if candles { (height * 0.06, height * 0.8) } else { (height * 0.1, height * 0.9) };
    let y_of = |v: f64| bounds.top() + px((bottom - (v - low) / (high - low) * (bottom - top)) as f32);
    let v_of = |y: Pixels| low + (bottom - f64::from(y - bounds.top())) / (bottom - top) * (high - low);

    let step = nice_step(high - low, height / 48.0);
    let ticks: Vec<f64> = {
        let (a, b) = (v_of(bounds.top() + px(height as f32)), v_of(bounds.top()));
        let start = (a / step).ceil() as i64;
        (start..).map(|i| i as f64 * step).take_while(|v| *v <= b).take(40).collect()
    };
    let labels: Vec<ShapedLine> = ticks.iter().map(|v| pen.shape(data.write(*v), p.muted, window)).collect();
    let newest = match data {
        Data::Candles { rows, .. } => pen.shape(data.write(rows[n - 1][4]), p.text, window).width,
        Data::Lines { lines, .. } => lines.iter().filter_map(|l| l.points.last()).map(|v| pen.shape(data.write(v.1), p.text, window).width).fold(px(0.), Pixels::max),
    };
    let axis_w = labels.iter().map(|l| l.width).fold(newest, Pixels::max) + px(PAD * 2.);
    let plot = Bounds::new(bounds.origin, size(bounds.size.width - axis_w, px(height as f32)));
    let per = f64::from(plot.size.width) / (to - from);
    let x_of = |i: f64| plot.left() + px(((i - from + 0.5) * per) as f32);

    for (v, label) in ticks.iter().zip(&labels) {
        let y = y_of(*v);
        window.paint_quad(fill(Bounds::new(point(plot.left(), y), size(plot.size.width, px(1.))), p.line));
        if y > bounds.top() + px(6.) && y < plot.bottom() - px(4.) {
            pen.write(label, point(bounds.right() - axis_w + px(PAD), y - pen.size * 0.65), window, cx);
        }
    }
    // Times, only where the clock passes a round step.
    const MIN: i64 = 60_000;
    let spacing = ((data.time(last - 1) - data.time(first)) as f64 / ((last - first) as f64).max(1.0)).max(1.0);
    let wanted = 76.0 / per * spacing;
    let every = [1, 2, 5, 10, 15, 30, 60, 120, 180, 360, 720, 1440, 2880, 10_080, 43_200, 129_600].iter().map(|m| m * MIN).find(|s| *s as f64 >= wanted).unwrap_or(518_400 * MIN);
    let local = |t: i64| t + chrono::Local::now().offset().local_minus_utc() as i64 * 1000;
    let mut free = plot.left();
    for i in first.max(1)..last {
        let (a, b) = (local(data.time(i - 1)), local(data.time(i)));
        if a.div_euclid(every) == b.div_euclid(every) {
            continue;
        }
        let day = a.div_euclid(1440 * MIN) != b.div_euclid(1440 * MIN);
        let label = pen.shape(time(data.time(i), if day { "%-d %b" } else { "%H:%M" }), if day { p.text } else { p.muted }, window);
        let x = x_of(i as f64) - label.width / 2.;
        if x < free || x + label.width > plot.right() {
            continue;
        }
        free = x + label.width + px(14.);
        pen.write(&label, point(x, plot.bottom() + px(4.)), window, cx);
    }

    window.with_content_mask(Some(ContentMask { bounds: plot, ..Default::default() }), |window| match data {
        Data::Candles { rows, fills, step, .. } => {
            let seen = &rows[first..last];
            let most = seen.iter().map(|r| r[5]).fold(0.0, f64::max).max(1e-12);
            let body = ((per * 0.72).floor() as f32).clamp(1.0, 40.0);
            for (k, r) in seen.iter().enumerate() {
                let x = x_of((first + k) as f64);
                let tall = px((r[5] / most * height * 0.16) as f32);
                window.paint_quad(fill(Bounds::new(point(x - px(body / 2.), plot.bottom() - tall), size(px(body), tall)), p.volume));
            }
            for (k, r) in seen.iter().enumerate() {
                let x = x_of((first + k) as f64);
                let color = if r[4] >= r[1] { p.up } else { p.down };
                let (h, l) = (y_of(r[2]), y_of(r[3]));
                window.paint_quad(fill(Bounds::new(point(x - px(0.5), h), size(px(1.), (l - h).max(px(1.)))), color));
                let (a, b) = (y_of(r[1].max(r[4])), y_of(r[1].min(r[4])));
                window.paint_quad(fill(Bounds::new(point(x - px(body / 2.), a), size(px(body), (b - a).max(px(1.)))), color));
            }
            for f in fills {
                let at = rows.partition_point(|r| r[0] as i64 <= f.time);
                if at == 0 || f.time - rows[at - 1][0] as i64 > *step || !(first..last).contains(&(at - 1)) {
                    continue;
                }
                let (r, x) = (&rows[at - 1], x_of((at - 1) as f64));
                let (tip, dir, color) = if f.buy { (y_of(r[3]) + px(5.), 1.0, p.up) } else { (y_of(r[2]) - px(5.), -1.0, p.down) };
                let mut path = PathBuilder::fill();
                path.move_to(point(x, tip));
                path.line_to(point(x + px(6.), tip + px(8. * dir)));
                path.line_to(point(x - px(6.), tip + px(8. * dir)));
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
                window.paint_quad(fill(Bounds::new(point(x - px(2.), if f.buy { tip + px(8.) } else { tip - px(14.) }), size(px(4.), px(6.))), color));
            }
        }
        Data::Lines { times, lines, area, .. } => {
            for l in lines {
                let mut at = 0;
                let mut seen: Vec<Point<Pixels>> = vec![];
                // Never more than two points for each pixel across: the highest and the lowest.
                let mut bucket: Option<(i32, Point<Pixels>, Point<Pixels>)> = None;
                for (t, v) in &l.points {
                    while times[at] < *t {
                        at += 1;
                    }
                    if at + 1 < first || at > last {
                        continue;
                    }
                    let q = point(x_of(at as f64), y_of(*v));
                    let key = f32::from(q.x) as i32;
                    match &mut bucket {
                        Some((k, a, b)) if *k == key => {
                            if q.y < a.y { *a = q }
                            if q.y > b.y { *b = q }
                        }
                        other => {
                            if let Some((_, a, b)) = other.replace((key, q, q)) {
                                if a.x <= b.x { seen.extend([a, b]) } else { seen.extend([b, a]) }
                            }
                        }
                    }
                }
                if let Some((_, a, b)) = bucket {
                    if a.x <= b.x { seen.extend([a, b]) } else { seen.extend([b, a]) }
                }
                seen.dedup();
                if seen.len() < 2 {
                    continue;
                }
                if *area {
                    let mut path = PathBuilder::fill();
                    path.move_to(point(seen[0].x, plot.bottom()));
                    seen.iter().for_each(|q| path.line_to(*q));
                    path.line_to(point(seen[seen.len() - 1].x, plot.bottom()));
                    path.close();
                    if let Ok(path) = path.build() {
                        window.paint_path(path, linear_gradient(180., linear_color_stop(l.color.opacity(0.2), 0.), linear_color_stop(l.color.opacity(0.), 1.)));
                    }
                }
                let mut path = PathBuilder::stroke(px(2.));
                path.move_to(seen[0]);
                seen[1..].iter().for_each(|q| path.line_to(*q));
                if let Ok(path) = path.build() {
                    window.paint_path(path, l.color);
                }
            }
        }
    });

    let edge = bounds.right() - axis_w;
    match data {
        Data::Candles { rows, .. } => {
            let r = &rows[n - 1];
            let (y, color) = (y_of(r[4]).clamp(plot.top(), plot.bottom()), if r[4] >= r[1] { p.up } else { p.down });
            let mut x = plot.left();
            while x < plot.right() {
                window.paint_quad(fill(Bounds::new(point(x, y), size(px(2.), px(1.))), color));
                x += px(5.);
            }
            pen.badge(data.write(r[4]), p.bg, color, Some(edge), point(px(0.), y), window, cx);
        }
        Data::Lines { lines, .. } => {
            for l in lines {
                if let Some(v) = l.points.last() {
                    pen.badge(data.write(v.1), p.bg, l.color, Some(edge), point(px(0.), y_of(v.1).clamp(plot.top(), plot.bottom())), window, cx);
                }
            }
        }
    }

    if let Some(h) = hover.filter(|h| plot.contains(h)) {
        let i = ((f64::from(h.x - plot.left()) / per + from).floor().max(0.0) as usize).min(n - 1);
        let x = x_of(i as f64);
        let mut y = plot.top();
        while y < plot.bottom() {
            window.paint_quad(fill(Bounds::new(point(x, y), size(px(1.), px(3.))), p.muted));
            y += px(6.);
        }
        let mut x2 = plot.left();
        while x2 < plot.right() {
            window.paint_quad(fill(Bounds::new(point(x2, h.y), size(px(3.), px(1.))), p.muted));
            x2 += px(6.);
        }
        pen.badge(data.write(v_of(h.y)), p.text, p.raised, Some(edge), h, window, cx);
        let half = px(52.);
        pen.badge(time(data.time(i), "%-d %b %H:%M"), p.text, p.raised, None, point(x.clamp(plot.left() + half, (plot.right() - half).max(plot.left() + half)), plot.bottom() + px(11.)), window, cx);
    }
    let _ = pen.p;
}

impl Render for Plot {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (data, from, to, hover, p, me) = (self.data.clone(), self.from, self.to, self.hover, pal(cx), cx.entity().downgrade());
        div()
            .id("plot").absolute().inset_0()
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if let Some((x, from, to)) = this.drag.filter(|_| e.pressed_button == Some(MouseButton::Left)) {
                    let by = f64::from(x - e.position.x) / f64::from(this.bounds.size.width).max(1.0) * (to - from);
                    (this.from, this.to, this.moved) = (from + by, to + by, true);
                    this.keep_inside();
                }
                this.hover = Some(e.position);
                cx.notify();
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, _, _| this.drag = Some((e.position.x, this.from, this.to))))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.drag = None))
            .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                if !inside {
                    (this.hover, this.drag) = (None, None);
                    cx.notify();
                }
            }))
            .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
                cx.stop_propagation();
                this.zoom(e.delta.pixel_delta(px(20.)), e.position.x, cx);
            }))
            .child(
                canvas(|_, _, _| (), move |b, _, window, cx| {
                    let _ = me.update(cx, |this, _| this.bounds = b);
                    paint(&data, from, to, hover, b, &p, window, cx);
                })
                .absolute().inset_0(),
            )
    }
}

/// Names the lines, so color is never the only key.
pub fn legend(p: &Palette, lines: &[(String, Hsla)]) -> Div {
    div().flex().flex_wrap().gap_x(px(14.)).px(px(12.)).pb(px(4.)).text_size(p.size(12.)).text_color(p.muted)
        .children(lines.iter().map(|(label, color)| div().flex().items_center().gap(px(6.)).child(div().w(px(12.)).h(px(2.)).bg(*color)).child(label.clone())))
}
