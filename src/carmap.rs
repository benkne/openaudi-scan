//! The car seen from above with its control units where they sit.

use crate::audi;
use crate::widgets::*;
use crate::worker::{Faults, Unit};
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Rounding, Sense, Shape, Stroke, Ui, Vec2};

/// Half width of the body along its length, both from 0 to 1.
const BODY: &[(f32, f32)] = &[
    (0.000, 0.16),
    (0.006, 0.26),
    (0.022, 0.355),
    (0.055, 0.42),
    (0.11, 0.452),
    (0.20, 0.462),
    (0.35, 0.460),
    (0.50, 0.462),
    (0.65, 0.462),
    (0.80, 0.458),
    (0.89, 0.44),
    (0.945, 0.405),
    (0.98, 0.335),
    (0.995, 0.24),
    (1.000, 0.15),
];

/// Smooths the outline (Catmull-Rom).
fn smooth(p: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    for i in 0..p.len() - 1 {
        let (a, b, c, d) = (p[i.saturating_sub(1)], p[i], p[i + 1], p[(i + 2).min(p.len() - 1)]);
        for s in 0..8 {
            let t = s as f32 / 8.0;
            let f = |a: f32, b: f32, c: f32, d: f32| {
                0.5 * (2.0 * b + (c - a) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t + (3.0 * b - a - 3.0 * c + d) * t * t * t)
            };
            out.push((f(a.0, b.0, c.0, d.0), f(a.1, b.1, c.1, d.1)));
        }
    }
    out.push(p[p.len() - 1]);
    out
}

/// Draws the car and returns the unit that was clicked.
pub fn show(ui: &mut Ui, size: Vec2, units: &[Unit], selected: Option<u8>) -> Option<u8> {
    let (area, _) = ui.allocate_exact_size(size, Sense::hover());
    let h = size.y.min(size.x / 0.47);
    let car = Rect::from_center_size(area.center(), Vec2::new(h * 0.45, h));
    let at = |x: f32, y: f32| Pos2::new(car.min.x + x * car.width(), car.min.y + y * car.height());
    let p = ui.painter().clone();
    let edge = Stroke::new(1.6_f32, pal().muted);
    let thin = Stroke::new(1.0_f32, pal().border);
    let glass = pal().raised;

    for (x, y) in [(0.015, 0.175), (0.985, 0.175), (0.015, 0.805), (0.985, 0.805)] {
        let r = Rect::from_center_size(at(x + if x < 0.5 { 0.045 } else { -0.045 }, y), Vec2::new(car.width() * 0.075, car.height() * 0.105));
        p.rect(r, Rounding::same(4.0), pal().raised, thin);
    }
    for s in [-1.0, 1.0] {
        let m = [at(0.5 + s * 0.45, 0.325), at(0.5 + s * 0.545, 0.337), at(0.5 + s * 0.54, 0.358), at(0.5 + s * 0.45, 0.352)];
        p.add(Shape::convex_polygon(m.to_vec(), pal().raised, thin));
    }
    let side = smooth(BODY);
    let mut outline: Vec<Pos2> = side.iter().map(|q| at(0.5 + q.1, q.0)).collect();
    outline.extend(side.iter().rev().map(|q| at(0.5 - q.1, q.0)));
    p.add(Shape::convex_polygon(outline, pal().panel, edge));

    let poly = |pts: &[(f32, f32)]| p.add(Shape::convex_polygon(pts.iter().map(|q| at(q.0, q.1)).collect(), glass, thin));
    // Windscreen, rear window, side windows; between them the roof.
    poly(&[(0.13, 0.300), (0.30, 0.278), (0.50, 0.272), (0.70, 0.278), (0.87, 0.300), (0.79, 0.375), (0.50, 0.362), (0.21, 0.375)]);
    poly(&[(0.23, 0.735), (0.50, 0.745), (0.77, 0.735), (0.84, 0.800), (0.50, 0.822), (0.16, 0.800)]);
    for s in [-1.0_f32, 1.0] {
        let x = |v: f32| 0.5 + s * v;
        poly(&[(x(0.395), 0.330), (x(0.312), 0.392), (x(0.306), 0.545), (x(0.404), 0.552)]);
        poly(&[(x(0.404), 0.562), (x(0.306), 0.556), (x(0.292), 0.720), (x(0.385), 0.765)]);
        // Bonnet crease, lamps.
        p.add(Shape::line(vec![at(x(0.36), 0.285), at(x(0.30), 0.16), at(x(0.20), 0.035)], thin));
        poly(&[(x(0.40), 0.052), (x(0.27), 0.022), (x(0.25), 0.034), (x(0.405), 0.082)]);
        poly(&[(x(0.41), 0.925), (x(0.36), 0.965), (x(0.25), 0.982), (x(0.25), 0.970), (x(0.35), 0.945)]);
    }

    let mut hit = None;
    let hub = audi::unit(0x19).map(|d| at(d.pos.0, d.pos.1)).unwrap_or(car.center());
    if !units.is_empty() {
        for d in audi::UNITS.iter().filter(|d| units.iter().any(|u| u.addr == d.addr)) {
            let on = selected == Some(d.addr);
            let st = if on { Stroke::new(2.0_f32, pal().accent) } else { Stroke::new(1.0_f32, pal().muted.gamma_multiply(0.28)) };
            p.line_segment([hub, at(d.pos.0, d.pos.1)], st);
        }
    }
    let radius = (h * 0.0205).clamp(10.0, 14.0);
    for d in audi::UNITS {
        let c = at(d.pos.0, d.pos.1);
        let Some(u) = units.iter().find(|u| u.addr == d.addr) else {
            p.circle_filled(c, 2.5, pal().muted.gamma_multiply(0.45));
            continue;
        };
        let resp = ui.interact(Rect::from_center_size(c, Vec2::splat(radius * 2.0 + 2.0)), ui.id().with(("node", d.addr)), Sense::click());
        let r = radius + if resp.hovered() { 2.0 } else { 0.0 };
        let (fill, ink, ring) = look(u);
        if selected == Some(d.addr) {
            p.circle_filled(c, r + 4.0, pal().accent);
        }
        p.circle(c, r, fill, Stroke::new(1.5_f32, ring));
        p.text(c, Align2::CENTER_CENTER, format!("{:02X}", d.addr), mono(radius * 0.92), ink);
        if resp.clicked() {
            hit = Some(d.addr);
        }
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, &u.name));
        resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!("{}\n{}", u.name, state_text(u)));
    }
    hit
}

/// Fill, text and ring colour. A unit with faults is filled, a healthy one only outlined.
fn look(u: &Unit) -> (Color32, Color32, Color32) {
    match &u.faults {
        Faults::Read(f) if f.is_empty() => (pal().card, pal().text, pal().good),
        Faults::Read(_) => (pal().bad, pal().on_bad, pal().bad),
        Faults::Failed(_) => (pal().card, pal().warn, pal().warn),
        Faults::NotRead => (pal().card, pal().muted, pal().muted),
    }
}

pub fn state_text(u: &Unit) -> String {
    match &u.faults {
        Faults::Read(f) if f.is_empty() => "No faults".into(),
        Faults::Read(f) => plural(f.len(), "fault"),
        Faults::Failed(_) => "Could not be read".into(),
        Faults::NotRead => "Reading…".into(),
    }
}

pub fn state_color(u: &Unit) -> Color32 {
    match &u.faults {
        Faults::Read(f) if f.is_empty() => pal().good,
        Faults::Read(_) => pal().bad,
        Faults::Failed(_) => pal().warn,
        Faults::NotRead => pal().muted,
    }
}

pub fn plural(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}
