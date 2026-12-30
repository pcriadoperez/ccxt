//! Colors and fonts. A look made by the AI replaces the built-in palette and picks from a few fixed styles.
use gpui::{App, Bounds, Hsla, Pixels, RenderImage, Rgba, SharedString, Window, WindowAppearance, point, px, size};
use harness_engine::types::{Corners, Font, Look, Surface, rgb};
use std::rc::Rc;
use std::sync::Arc;

pub struct Palette {
    pub back: Hsla,
    pub bg: Hsla,
    pub raised: Hsla,
    pub line: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub up: Hsla,
    pub down: Hsla,
    pub volume: Hsla,
    /// Four colors for chart lines, built to be told apart. A look never changes them.
    pub s: [Hsla; 4],
    pub dark: bool,
    pub font: SharedString,
    pub num: SharedString,
    kind: Font,
    pub square: bool,
    pub scanlines: bool,
    pub tiles: Option<Tiles>,
}
pub struct Tiles {
    pub back: Arc<RenderImage>,
    pub edge: Arc<RenderImage>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Choice {
    Dark,
    Light,
    System,
}
impl Choice {
    pub const ALL: [(Choice, &str, &str); 3] = [(Choice::Dark, "dark", "Dark"), (Choice::Light, "light", "Light"), (Choice::System, "system", "Follow system")];
    pub fn parse(s: &str) -> Choice {
        Self::ALL.iter().find(|c| c.1 == s).map_or(Choice::Dark, |c| c.0)
    }
    pub fn name(self) -> &'static str {
        Self::ALL.iter().find(|c| c.0 == self).unwrap().1
    }
}

fn hex(s: &str) -> Hsla {
    let [r, g, b] = rgb(s).unwrap_or_default().map(|v| v as f32);
    Rgba { r, g, b, a: 1.0 }.into()
}

const DARK: [&str; 15] = ["#0f1419", "#151b22", "#1c242d", "#2a343f", "#dfe6ec", "#8b99a6", "#e8b04b", "#1a1306", "#45b8a0", "#e9795d", "#2f3c49", "#e8b04b", "#5aa9e6", "#45b8a0", "#c58be0"];
const LIGHT: [&str; 15] = ["#e9edf0", "#ffffff", "#f1f4f6", "#d5dce2", "#17212b", "#5b6975", "#96610a", "#ffffff", "#0d7f69", "#bd4527", "#d5dce2", "#96610a", "#2170ad", "#0d7f69", "#8443a8"];

impl Palette {
    pub fn new(choice: Choice, look: Option<&Look>, system: WindowAppearance) -> Palette {
        let light = matches!(system, WindowAppearance::Light | WindowAppearance::VibrantLight);
        let dark = look.map_or(match choice { Choice::Dark => true, Choice::Light => false, Choice::System => !light }, |l| l.dark);
        let base = if dark { DARK } else { LIGHT };
        let c = |i: usize| hex(base[i]);
        let mut p = Palette {
            back: c(0), bg: c(1), raised: c(2), line: c(3), text: c(4), muted: c(5), accent: c(6), on_accent: c(7), up: c(8), down: c(9), volume: c(10),
            s: [c(11), c(12), c(13), c(14)], dark, font: "IBM Plex Sans".into(), num: "IBM Plex Sans Condensed".into(), kind: Font::Standard, square: false, scanlines: false, tiles: None,
        };
        if let Some(l) = look {
            let k = &l.colors;
            (p.back, p.bg, p.raised, p.line, p.text) = (hex(&k.back), hex(&k.bg), hex(&k.raised), hex(&k.line), hex(&k.text));
            (p.muted, p.accent, p.on_accent, p.up, p.down, p.volume) = (hex(&k.muted), hex(&k.accent), hex(&k.on_accent), hex(&k.up), hex(&k.down), hex(&k.line));
            p.kind = l.font;
            match l.font {
                Font::Standard => {}
                Font::Pixel => (p.font, p.num) = ("VT323".into(), "VT323".into()),
                Font::Mono => (p.font, p.num) = ("IBM Plex Mono".into(), "IBM Plex Mono".into()),
            }
            p.square = l.corners == Corners::Square;
            p.scanlines = l.surface == Surface::Scanlines;
            if l.surface == Surface::Blocks {
                p.tiles = Some(Tiles { back: tile(&k.back, 0.3, None), edge: tile(&k.back, 0.3, Some(&k.up)) });
            }
        }
        p
    }

    /// Text sizes are written for the standard font. The pixel font only looks right at a few sizes.
    pub fn size(&self, standard: f32) -> Pixels {
        px(match self.kind {
            Font::Standard => standard,
            Font::Mono if standard == 13.5 => 12.5,
            Font::Mono => standard,
            Font::Pixel if standard >= 16.5 => 24.0,
            Font::Pixel if standard <= 12.0 => 16.0,
            Font::Pixel => 18.0,
        })
    }
    pub fn leading(&self) -> f32 {
        if self.kind == Font::Pixel { 1.2 } else { 1.5 }
    }
    pub fn chart_size(&self) -> Pixels {
        px(if self.kind == Font::Pixel { 16.0 } else { 11.0 })
    }
    pub fn radius(&self, r: f32) -> Pixels {
        px(if self.square { 0.0 } else { r })
    }
    pub fn tone(&self, v: f64) -> Hsla {
        if v > 0.0 { self.up } else if v < 0.0 { self.down } else { self.text }
    }
    /// A color an AI-written panel asked for by name.
    pub fn named(&self, name: &str) -> Hsla {
        match name {
            "up" => self.up,
            "down" => self.down,
            "muted" => self.muted,
            "accent" => self.accent,
            "s1" => self.s[0],
            "s2" => self.s[1],
            "s3" => self.s[2],
            "s4" => self.s[3],
            n if rgb(n).is_some() => hex(n),
            _ => self.text,
        }
    }

    /// Hands the palette to the text fields and scroll bars, which come from a library.
    pub fn apply(self: &Rc<Self>, cx: &mut App) {
        let p = self.clone();
        gpui_component::Theme::change(if p.dark { gpui_component::ThemeMode::Dark } else { gpui_component::ThemeMode::Light }, None, cx);
        gpui_component::Theme::update(cx, |t| {
            (t.font_family, t.font_size, t.mono_font_family, t.mono_font_size) = (p.font.clone(), p.size(13.5), "IBM Plex Mono".into(), px(12.0));
            (t.radius, t.radius_lg, t.focus_ring, t.shadow) = (p.radius(5.0), p.radius(8.0), false, false);
            let c = &mut t.colors;
            (c.background, c.foreground, c.border, c.input) = (p.bg, p.text, p.line, p.line);
            (c.muted, c.muted_foreground, c.caret, c.ring) = (p.raised, p.muted, p.text, p.accent);
            (c.popover, c.popover_foreground, c.accent, c.accent_foreground) = (p.bg, p.text, p.raised, p.text);
            (c.primary, c.primary_foreground, c.selection) = (p.accent, p.on_accent, p.s[1].opacity(0.35));
            (c.scrollbar, c.scrollbar_thumb, c.scrollbar_thumb_hover) = (gpui::transparent_black(), p.line, p.muted);
        });
    }
}

/// A tile of 16 by 16 chunky pixels in slightly different shades of one color, drawn here so no image is needed.
fn tile(color: &str, spread: f64, edge: Option<&str>) -> Arc<RenderImage> {
    let mut seed = i64::from_str_radix(&color[1..], 16).unwrap_or(7).max(1);
    let mut random = move || {
        seed = (seed * 1103515245 + 12345) & 0x7fffffff;
        seed as f64 / 0x7fffffff as f64
    };
    let mut img = image::RgbaImage::new(128, 128);
    for x in 0..16 {
        let fringe = if edge.is_some() { 2 + (random() * 3.0) as u32 } else { 0 };
        for y in 0..16 {
            let (base, amount) = if y < fringe { (edge.unwrap(), spread * 1.6) } else { (color, spread) };
            let by = 1.0 + (random() - 0.5) * amount;
            let [r, g, b] = rgb(base).unwrap_or_default().map(|v| (v * by * 255.0).clamp(0.0, 255.0) as u8);
            for i in 0..64 {
                img.put_pixel(x * 8 + i % 8, y * 8 + i / 8, image::Rgba([b, g, r, 255])); // the renderer reads BGRA
            }
        }
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(img)]))
}

pub fn paint_tiles(tile: &Arc<RenderImage>, bounds: Bounds<Pixels>, only_top: bool, window: &mut Window) {
    let side = 64.0;
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    window.with_content_mask(Some(gpui::ContentMask { bounds, ..Default::default() }), |window| {
        for y in 0..if only_top { 1 } else { (h / side).ceil() as i32 } {
            for x in 0..(w / side).ceil() as i32 {
                let at = bounds.origin + point(px(x as f32 * side), px(y as f32 * side));
                let square = Bounds::new(at, size(px(side), px(side)));
                let _ = window.paint_image(square, square, Default::default(), tile.clone(), 0, false);
            }
        }
    });
}
