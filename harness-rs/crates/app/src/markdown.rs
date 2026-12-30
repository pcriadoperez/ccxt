//! Enough Markdown for chat. It draws text only: no images, links or markup, so nothing from outside can load anything.
use crate::kit::*;
use crate::theme::Palette;
use gpui::prelude::*;
use gpui::*;
use gpui_base::SelectableText;
use std::ops::Range;

/// Removes `code` and **bold** marks and says which parts they covered.
fn inline(text: &str, p: &Palette) -> (String, Vec<(Range<usize>, HighlightStyle)>) {
    let (mut out, mut marks, mut rest) = (String::new(), vec![], text);
    while let Some(at) = rest.find(['`', '*']) {
        out += &rest[..at];
        rest = &rest[at..];
        let mark = if rest.starts_with('`') { "`" } else { "**" };
        let inner = rest.strip_prefix(mark).and_then(|r| r.find(mark).filter(|n| *n > 0).map(|n| &r[..n]));
        let Some(inner) = inner else {
            out.push(rest.as_bytes()[0] as char);
            rest = &rest[1..];
            continue;
        };
        let start = out.len();
        out += inner;
        let style = if mark == "`" { HighlightStyle { background_color: Some(p.raised), ..Default::default() } } else { HighlightStyle { font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() } };
        marks.push((start..out.len(), style));
        rest = &rest[inner.len() + 2 * mark.len()..];
    }
    (out + rest, marks)
}

fn bullet(line: &str) -> Option<(String, &str)> {
    let t = line.trim_start();
    if let Some(rest) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
        return Some(("•".into(), rest));
    }
    let digits = t.bytes().take_while(u8::is_ascii_digit).count();
    (digits > 0).then(|| t[digits..].strip_prefix(". ").map(|r| (format!("{}.", &t[..digits]), r))).flatten()
}

pub fn code(id: impl Into<ElementId>, p: &Palette, text: impl Into<SharedString>) -> impl IntoElement {
    let id = id.into();
    div().id(id.clone()).font_family("IBM Plex Mono").text_size(p.size(12.)).line_height(relative(1.55)).bg(p.back).border_1().border_color(p.line).rounded(p.radius(5.)).p(px(10.)).max_h(px(340.)).overflow_y_scroll()
        .child(SelectableText::new((id, "text"), text).in_paint_order())
}

pub fn markdown(id: &str, p: &Palette, text: &str) -> Div {
    let mut n = 0;
    let mut say = |t: &str| {
        n += 1;
        let (text, marks) = inline(t, p);
        SelectableText::new(SharedString::from(format!("{id}-{n}")), text).in_paint_order().highlights(marks)
    };
    let mut out = col().gap(px(8.));
    let lines: Vec<&str> = text.lines().collect();
    let cells = |l: &str| l.trim().trim_matches('|').split('|').map(|c| c.trim().to_string()).collect::<Vec<_>>();
    let rule = |l: Option<&&str>| l.is_some_and(|l| l.starts_with('|') && l.contains('-') && l.chars().all(|c| "|:- ".contains(c)));
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        i += 1;
        if line.starts_with("```") {
            let from = i;
            while i < lines.len() && !lines[i].starts_with("```") {
                i += 1;
            }
            out = out.child(code(SharedString::from(format!("{id}-code-{from}")), p, lines[from..i].join("\n")));
            i += 1;
        } else if let Some((mark, rest)) = bullet(line) {
            out = out.child(div().flex().gap(px(8.)).pl(px(4.)).child(div().flex_none().min_w(px(12.)).child(mark)).child(div().flex_1().min_w_0().child(say(rest))));
        } else if line.starts_with('|') && rule(lines.get(i)) {
            let mut rows = vec![cells(line)];
            i += 1;
            while i < lines.len() && lines[i].starts_with('|') {
                rows.push(cells(lines[i]));
                i += 1;
            }
            out = out.child(col().children(rows.into_iter().enumerate().map(|(r, row)| {
                div().flex().gap(px(10.)).py(px(5.)).when(r > 0, |d| d.border_t_1().border_color(p.line)).when(r == 0, |d| d.text_size(p.size(12.)).text_color(p.muted).font_weight(FontWeight::SEMIBOLD))
                    .children(row.iter().map(|c| div().flex_1().min_w_0().child(say(c))).collect::<Vec<_>>())
            }).collect::<Vec<_>>()));
        } else if let Some(h) = line.strip_prefix('#') {
            out = out.child(div().font_weight(FontWeight::SEMIBOLD).child(say(h.trim_start_matches('#').trim())));
        } else if !line.trim().is_empty() {
            let mut whole = line.to_string();
            while i < lines.len() && !lines[i].trim().is_empty() && bullet(lines[i]).is_none() && !lines[i].starts_with(['`', '|', '#']) {
                whole = whole + " " + lines[i];
                i += 1;
            }
            out = out.child(div().child(say(&whole)));
        }
    }
    out
}
