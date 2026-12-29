//! Look and feel: colours, fonts, line icons and small building blocks.
//! The interface itself is black, white and grey; colour only ever means a state.

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Response, RichText, Rounding, Sense, Shape, Stroke, Ui, Vec2};
use std::sync::atomic::{AtomicBool, Ordering};

pub struct Palette {
    /// Header, rail and status bar.
    pub bg: Color32,
    /// Page background.
    pub panel: Color32,
    pub card: Color32,
    /// Resting button.
    pub raised: Color32,
    pub hover: Color32,
    /// Text fields and the console.
    pub well: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    /// Main buttons and the selected item, with the ink that goes on it.
    pub accent: Color32,
    pub on_accent: Color32,
    pub good: Color32,
    pub warn: Color32,
    pub bad: Color32,
    /// Text on a filled `bad` shape.
    pub on_bad: Color32,
    /// Chart lines, in order.
    pub series: [Color32; 4],
}

const fn c(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

static DARK: Palette = Palette {
    bg: c(0x0F1012),
    panel: c(0x15171A),
    card: c(0x1C1E22),
    raised: c(0x282B30),
    hover: c(0x33373D),
    well: c(0x0C0D0F),
    border: c(0x2E3137),
    text: c(0xECEDEE),
    muted: c(0x9AA0A8),
    accent: c(0xECEDEE),
    on_accent: c(0x15171A),
    good: c(0x43C396),
    warn: c(0xE9A93A),
    bad: c(0xF2605A),
    on_bad: c(0x1A0605),
    series: [c(0x5AA9E6), c(0xE9A93A), c(0xB79CED), c(0x4CC9B0)],
};

static LIGHT: Palette = Palette {
    bg: c(0xFFFFFF),
    panel: c(0xEFF0F2),
    card: c(0xFFFFFF),
    raised: c(0xE9EBEE),
    hover: c(0xDCDFE3),
    well: c(0xF7F8F9),
    border: c(0xD2D5DA),
    text: c(0x16181B),
    muted: c(0x5A606A),
    accent: c(0x16181B),
    on_accent: c(0xFFFFFF),
    good: c(0x0B7A52),
    warn: c(0x8F5A00),
    bad: c(0xC62828),
    on_bad: c(0xFFFFFF),
    series: [c(0x1F6FB2), c(0x9A5B00), c(0x6B46C1), c(0x0B7A75)],
};

static LIGHT_MODE: AtomicBool = AtomicBool::new(false);

pub fn pal() -> &'static Palette {
    if is_light() {
        &LIGHT
    } else {
        &DARK
    }
}

pub fn is_light() -> bool {
    LIGHT_MODE.load(Ordering::Relaxed)
}

pub fn body(size: f32) -> FontId {
    FontId::proportional(size)
}
pub fn strong(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name("strong".into()))
}
pub fn display(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name("display".into()))
}
pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

fn install_fonts(ctx: &egui::Context) {
    use egui::{FontData, FontFamily};
    let mut fonts = egui::FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    let mut add = |family: FontFamily, name: &str, data: &'static [u8]| {
        fonts.font_data.insert(name.to_owned(), FontData::from_static(data));
        let mut list = vec![name.to_owned()];
        list.extend_from_slice(&fallback);
        fonts.families.insert(family, list);
    };
    add(FontFamily::Proportional, "Barlow", include_bytes!("../assets/fonts/Barlow-Medium.ttf"));
    add(FontFamily::Name("strong".into()), "BarlowStrong", include_bytes!("../assets/fonts/Barlow-SemiBold.ttf"));
    add(FontFamily::Name("display".into()), "BarlowDisplay", include_bytes!("../assets/fonts/BarlowSemiCondensed-SemiBold.ttf"));
    add(FontFamily::Monospace, "B612Mono", include_bytes!("../assets/fonts/B612Mono-Regular.ttf"));
    ctx.set_fonts(fonts);
}

pub fn set_theme(ctx: &egui::Context, light: bool) {
    LIGHT_MODE.store(light, Ordering::Relaxed);
    let p = pal();
    let mut v = if light { egui::Visuals::light() } else { egui::Visuals::dark() };
    v.panel_fill = p.panel;
    v.window_fill = p.card;
    v.extreme_bg_color = p.well;
    v.faint_bg_color = p.card;
    v.window_rounding = Rounding::same(10.0);
    v.menu_rounding = Rounding::same(8.0);
    v.window_stroke = Stroke::new(1.0_f32, p.border);
    v.selection.bg_fill = if light { c(0xC9D3DF) } else { c(0x46505C) };
    v.selection.stroke = Stroke::new(1.0_f32, p.text);
    v.override_text_color = Some(p.text);
    let set = |w: &mut egui::style::WidgetVisuals, fill: Color32, line: Color32| {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = Stroke::new(1.0_f32, line);
        w.rounding = Rounding::same(7.0);
        w.expansion = 0.0;
    };
    set(&mut v.widgets.noninteractive, p.card, p.border);
    set(&mut v.widgets.inactive, p.raised, p.border);
    set(&mut v.widgets.hovered, p.hover, p.muted);
    set(&mut v.widgets.active, p.hover, p.text);
    set(&mut v.widgets.open, p.hover, p.muted);
    // Scroll bars take this one; buttons use the weak fill.
    v.widgets.inactive.bg_fill = p.muted.gamma_multiply(0.55);
    ctx.set_visuals(v);
}

pub fn apply_theme(ctx: &egui::Context, light: bool) {
    install_fonts(ctx);
    set_theme(ctx, light);
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(12.0, 6.0);
    style.spacing.interact_size.y = 32.0;
    style.spacing.scroll.floating = false;
    style.spacing.scroll.bar_width = 6.0;
    style.spacing.scroll.foreground_color = false;
    use egui::{FontFamily, TextStyle};
    style.text_styles = [
        (TextStyle::Heading, display(26.0)),
        (TextStyle::Body, FontId::new(15.0, FontFamily::Proportional)),
        (TextStyle::Button, strong(14.5)),
        (TextStyle::Small, FontId::new(13.0, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
    ]
    .into();
    ctx.set_style(style);
}

// ───────────── icons ─────────────

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Car,
    Warn,
    Pulse,
    Check,
    Report,
    Console,
    Gear,
    Back,
    Sun,
    Moon,
    Lock,
    Pen,
}

/// Draws an icon from strokes on a 24-unit grid, so it is sharp at any size.
pub fn icon(p: &egui::Painter, center: Pos2, size: f32, which: Icon, color: Color32) {
    let k = size / 24.0;
    let at = |x: f32, y: f32| center + Vec2::new((x - 12.0) * k, (y - 12.0) * k);
    let st = Stroke::new((1.7 * k).max(1.2), color);
    let line = |pts: &[(f32, f32)]| {
        p.add(Shape::line(pts.iter().map(|q| at(q.0, q.1)).collect(), st));
    };
    let closed = |pts: &[(f32, f32)]| {
        p.add(Shape::closed_line(pts.iter().map(|q| at(q.0, q.1)).collect(), st));
    };
    match which {
        Icon::Car => {
            closed(&[(3.0, 17.0), (3.0, 12.5), (5.0, 11.0), (7.0, 6.5), (17.0, 6.5), (19.0, 11.0), (21.0, 12.5), (21.0, 17.0)]);
            line(&[(5.0, 11.0), (19.0, 11.0)]);
            line(&[(5.5, 17.0), (5.5, 19.5)]);
            line(&[(18.5, 17.0), (18.5, 19.5)]);
            line(&[(6.0, 14.0), (8.0, 14.0)]);
            line(&[(16.0, 14.0), (18.0, 14.0)]);
        }
        Icon::Warn => {
            closed(&[(12.0, 3.5), (21.5, 20.0), (2.5, 20.0)]);
            line(&[(12.0, 9.5), (12.0, 14.5)]);
            p.circle_filled(at(12.0, 17.2), 1.1 * k, color);
        }
        Icon::Pulse => line(&[(2.0, 13.0), (6.5, 13.0), (9.5, 5.0), (14.0, 19.0), (16.5, 13.0), (22.0, 13.0)]),
        Icon::Check => {
            p.circle_stroke(center, 9.0 * k, st);
            line(&[(7.8, 12.3), (10.8, 15.2), (16.2, 9.0)]);
        }
        Icon::Report => {
            closed(&[(5.0, 3.0), (14.5, 3.0), (19.0, 7.5), (19.0, 21.0), (5.0, 21.0)]);
            line(&[(8.5, 11.0), (15.5, 11.0)]);
            line(&[(8.5, 14.0), (15.5, 14.0)]);
            line(&[(8.5, 17.0), (12.5, 17.0)]);
        }
        Icon::Console => {
            closed(&[(2.5, 4.5), (21.5, 4.5), (21.5, 19.5), (2.5, 19.5)]);
            line(&[(6.0, 9.0), (9.0, 12.0), (6.0, 15.0)]);
            line(&[(11.5, 15.0), (16.5, 15.0)]);
        }
        Icon::Gear => {
            p.circle_stroke(center, 3.0 * k, st);
            p.circle_stroke(center, 7.0 * k, st);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let d = Vec2::angled(a);
                p.line_segment([center + d * 7.0 * k, center + d * 9.8 * k], Stroke::new(st.width * 1.5, color));
            }
        }
        Icon::Back => {
            line(&[(11.0, 5.5), (4.5, 12.0), (11.0, 18.5)]);
            line(&[(4.5, 12.0), (20.0, 12.0)]);
        }
        Icon::Sun => {
            p.circle_stroke(center, 4.2 * k, st);
            for i in 0..8 {
                let d = Vec2::angled(i as f32 * std::f32::consts::TAU / 8.0);
                p.line_segment([center + d * 7.0 * k, center + d * 9.5 * k], st);
            }
        }
        Icon::Moon => {
            // The long way round one circle, then back along a second one up and to the right.
            let arc = |cx: f32, cy: f32, r: f32, from: f32, to: f32| {
                (0..=20).map(move |i| {
                    let a = (from + (to - from) * i as f32 / 20.0).to_radians();
                    (cx + r * a.cos(), cy + r * a.sin())
                })
            };
            let pts: Vec<(f32, f32)> = arc(12.0, 12.0, 8.5, 10.0, 260.0).chain(arc(16.3, 7.7, 7.05, 215.0, 55.0)).collect();
            closed(&pts);
        }
        Icon::Lock => {
            closed(&[(5.0, 11.0), (19.0, 11.0), (19.0, 20.5), (5.0, 20.5)]);
            line(&[(8.0, 11.0), (8.0, 7.5), (9.5, 4.5), (12.0, 3.5), (14.5, 4.5), (16.0, 7.5), (16.0, 11.0)]);
        }
        Icon::Pen => {
            closed(&[(4.0, 20.0), (5.0, 15.5), (16.0, 4.5), (19.5, 8.0), (8.5, 19.0)]);
            line(&[(13.5, 7.0), (17.0, 10.5)]);
        }
    }
}

// ───────────── building blocks ─────────────

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::none()
        .fill(pal().card)
        .rounding(Rounding::same(10.0))
        .stroke(Stroke::new(1.0_f32, pal().border))
        .inner_margin(egui::Margin::same(16.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

pub fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(display(26.0)));
}

pub fn title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(strong(16.5)));
}

pub fn note(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text).size(14.0).color(pal().muted));
}

/// The grey example inside an empty text field.
pub fn hint(text: &str) -> RichText {
    RichText::new(text).color(pal().muted.gamma_multiply(0.8))
}

/// A check box that is clearly on or off in both themes.
pub fn check(ui: &mut Ui, on: &mut bool, text: &str) -> bool {
    let enabled = ui.is_enabled();
    let g = ui.painter().layout_no_wrap(text.to_string(), body(15.0), pal().text);
    let size = Vec2::new(26.0 + g.size().x, g.size().y.max(18.0) + 8.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let dim = |c: Color32| if enabled { c } else { c.gamma_multiply(0.55) };
    let b = Rect::from_center_size(Pos2::new(rect.min.x + 9.0, rect.center().y), Vec2::splat(17.0));
    let edge = if resp.hovered() || resp.has_focus() { pal().text } else { pal().muted };
    let p = ui.painter();
    if *on {
        p.rect_filled(b, Rounding::same(4.0), dim(pal().accent));
        let q = |x: f32, y: f32| b.min + Vec2::new(x, y);
        p.add(Shape::line(vec![q(4.0, 8.8), q(7.2, 12.0), q(13.0, 5.4)], Stroke::new(1.9_f32, pal().on_accent)));
    } else {
        p.rect(b.shrink(0.5), Rounding::same(4.0), pal().well, Stroke::new(1.2_f32, dim(edge)));
    }
    p.galley(Pos2::new(rect.min.x + 26.0, rect.center().y - g.size().y / 2.0), g, pal().text);
    let checked = *on;
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, checked, text));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).changed()
}

/// A small rounded badge.
pub fn chip(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let g = ui.painter().layout_no_wrap(text.to_string(), body(13.0), color);
    let size = g.size() + Vec2::new(14.0, 6.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, Rounding::same(6.0), color.gamma_multiply(0.14));
    ui.painter().galley(rect.min + Vec2::new(7.0, 3.0), g, color);
    resp
}

pub fn primary(ui: &mut Ui, text: &str, enabled: bool) -> bool {
    let (fill, ink) = if enabled { (pal().accent, pal().on_accent) } else { (pal().raised, pal().muted) };
    let b = egui::Button::new(RichText::new(text).color(ink)).fill(fill).stroke(Stroke::NONE).min_size(Vec2::new(0.0, 34.0));
    let r = ui.add_enabled(enabled, b);
    if r.has_focus() {
        ui.painter().rect_stroke(r.rect.expand(2.0), Rounding::same(9.0), Stroke::new(1.5_f32, pal().text));
    }
    r.clicked()
}

pub fn button(ui: &mut Ui, text: &str, enabled: bool) -> bool {
    ui.add_enabled(enabled, egui::Button::new(text).min_size(Vec2::new(0.0, 34.0))).clicked()
}

/// For actions that erase or write something.
pub fn danger(ui: &mut Ui, text: &str, enabled: bool) -> bool {
    let b = egui::Button::new(RichText::new(text).color(pal().bad))
        .fill(pal().bad.gamma_multiply(0.10))
        .stroke(Stroke::new(1.0_f32, pal().bad.gamma_multiply(0.5)))
        .min_size(Vec2::new(0.0, 34.0));
    ui.add_enabled(enabled, b).clicked()
}

/// A square button with only an icon.
pub fn icon_button(ui: &mut Ui, which: Icon, hint: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
    let fill = if resp.hovered() || resp.has_focus() { pal().hover } else { pal().raised };
    ui.painter().rect_filled(rect, Rounding::same(7.0), fill);
    icon(ui.painter(), rect.center(), 19.0, which, pal().text);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, hint));
    resp.on_hover_text(hint).clicked()
}

/// A small pen for writing an explanation next to a value.
pub fn pen(ui: &mut Ui, hint: &str) -> bool {
    // As high as a line of text, so it does not push the row apart.
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(24.0, 18.0), Sense::click());
    let rect = rect.expand2(Vec2::new(0.0, 3.0));
    let hot = resp.hovered() || resp.has_focus();
    if hot {
        ui.painter().rect_filled(rect, Rounding::same(6.0), pal().hover);
    }
    icon(ui.painter(), rect.center(), 15.0, Icon::Pen, if hot { pal().text } else { pal().muted });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, hint));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(hint).clicked()
}

/// Tabs drawn as one bar; returns the clicked one.
pub fn tabs(ui: &mut Ui, labels: &[String], current: usize) -> Option<usize> {
    let mut hit = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 22.0;
        for (i, l) in labels.iter().enumerate() {
            let on = i == current;
            let col = if on { pal().text } else { pal().muted };
            let g = ui.painter().layout_no_wrap(l.clone(), strong(15.0), col);
            let (rect, resp) = ui.allocate_exact_size(g.size() + Vec2::new(0.0, 16.0), Sense::click());
            let col = if resp.hovered() { pal().text } else { col };
            ui.painter().galley_with_override_text_color(rect.min + Vec2::new(0.0, 6.0), g, col);
            if on {
                ui.painter().rect_filled(Rect::from_min_max(Pos2::new(rect.min.x, rect.max.y - 2.0), rect.max), Rounding::ZERO, pal().accent);
            }
            if resp.clicked() {
                hit = Some(i);
            }
        }
    });
    let r = ui.min_rect();
    ui.painter().hline(r.x_range(), ui.cursor().min.y - 8.0, Stroke::new(1.0_f32, pal().border));
    ui.add_space(6.0);
    hit
}

pub fn fmt_value(v: f64) -> String {
    let a = v.abs();
    if (v - v.round()).abs() < 1e-6 || a >= 100.0 {
        format!("{:.0}", v + 0.0)
    } else if a >= 10.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    }
}

/// A live value with its last minute as a line underneath.
#[allow(clippy::too_many_arguments)]
pub fn value_card(ui: &mut Ui, size: Vec2, name: &str, value: Option<f64>, unit: &str, range: (f64, f64), points: &[(f64, f64)], now: f64, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter().with_clip_rect(rect);
    p.rect(rect.shrink(0.5), Rounding::same(10.0), pal().card, Stroke::new(1.0_f32, pal().border));
    p.text(rect.min + Vec2::new(14.0, 11.0), Align2::LEFT_TOP, name, body(14.0), pal().muted);
    let r = p.text(rect.min + Vec2::new(14.0, 30.0), Align2::LEFT_TOP, value.map_or("–".into(), fmt_value), display(34.0), pal().text);
    p.text(Pos2::new(r.max.x + 6.0, r.max.y - 5.0), Align2::LEFT_BOTTOM, unit, body(14.0), pal().muted);
    let plot = Rect::from_min_max(Pos2::new(rect.min.x + 14.0, rect.min.y + 78.0), rect.max - Vec2::new(14.0, 12.0));
    // Scale to what was seen, but never zoom in on noise: at least a tenth of the full range.
    let (mut lo, mut hi) = points.iter().fold((f64::MAX, f64::MIN), |a, q| (a.0.min(q.1), a.1.max(q.1)));
    if points.len() >= 2 {
        let seen = format!("{} to {}", fmt_value(lo), fmt_value(hi));
        p.text(Pos2::new(rect.max.x - 14.0, rect.min.y + 13.0), Align2::RIGHT_TOP, seen, body(13.0), pal().muted);
        let least = (range.1 - range.0) * 0.1;
        if hi - lo < least {
            let mid = (hi + lo) / 2.0;
            (lo, hi) = (mid - least / 2.0, mid + least / 2.0);
        }
        // The line fills the card from the start and then scrolls after a minute.
        line(&p, plot, points, (lo, hi), (now - points[0].0).clamp(10.0, 60.0), now, color);
    } else {
        p.hline(plot.x_range(), plot.max.y, Stroke::new(1.0_f32, pal().border));
    }
}

pub fn line(p: &egui::Painter, plot: Rect, points: &[(f64, f64)], (lo, hi): (f64, f64), span: f64, now: f64, color: Color32) {
    let pts: Vec<Pos2> = points
        .iter()
        .filter(|q| now - q.0 <= span)
        .map(|q| {
            let x = 1.0 - ((now - q.0) / span) as f32;
            let y = ((q.1 - lo) / (hi - lo).max(1e-9)).clamp(0.0, 1.0) as f32;
            Pos2::new(plot.min.x + x * plot.width(), plot.max.y - y * plot.height())
        })
        .collect();
    if pts.len() >= 2 {
        p.add(Shape::line(pts, Stroke::new(2.0_f32, color)));
    }
}

/// The program's mark: an "A" crossed by a scan line. Same shapes as examples/make_icon.rs.
pub fn logo(p: &egui::Painter, center: Pos2, size: f32) {
    let k = size / 24.0;
    let at = |x: f32, y: f32| center + Vec2::new((x - 12.0) * k, (y - 12.0) * k);
    p.rect_filled(Rect::from_center_size(center, Vec2::splat(size)), Rounding::same(5.5 * k), c(0x262A31));
    let legs = [[(10.3, 4.8), (13.7, 4.8), (10.73, 11.8), (7.33, 11.8)], [(5.64, 15.8), (9.04, 15.8), (7.6, 19.2), (4.2, 19.2)]];
    for leg in legs {
        p.add(Shape::convex_polygon(leg.map(|(x, y)| at(x, y)).to_vec(), Color32::WHITE, Stroke::NONE));
        // Mirrored, and reversed so that the corners still run clockwise.
        let mut right = leg.map(|(x, y)| at(24.0 - x, y)).to_vec();
        right.reverse();
        p.add(Shape::convex_polygon(right, Color32::WHITE, Stroke::NONE));
    }
    p.rect_filled(Rect::from_min_max(at(3.0, 12.9), at(21.0, 14.7)), Rounding::same(0.9 * k), c(0x2EE6C5));
}
