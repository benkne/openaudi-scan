//! Values of newer control units: finding the ones a car has, reading them live, saving them.

use super::{spaced, App, Live, HISTORY};
use crate::audi;
use crate::carmap::plural;
use crate::labels;
use crate::obd;
use crate::signals::{self, Car, Def, Evidence};
use crate::widgets::*;
use crate::worker::{self, Cmd, Unit};
use eframe::egui::{self, Align, Layout, RichText, Ui, Vec2};
use std::collections::{HashMap, VecDeque};

/// More at once would make every single one slow.
const MOST_LIVE: usize = 8;

/// One round of live values: number and bytes.
type Round = Vec<(u16, Vec<u8>)>;

/// What the values page of the open control unit remembers.
#[derive(Default)]
pub struct Values {
    /// Tried, of how many, answered; while searching and afterwards.
    pub progress: Option<(usize, usize, usize)>,
    /// Also try numbers that are only known from other cars.
    everything: bool,
    filter: String,
    /// Numbers read over and over.
    pub live: Vec<u16>,
    /// Values over time, by number and position in it.
    history: HashMap<(u16, usize), VecDeque<(f64, f64)>>,
    pub rows: Vec<(f64, Round)>,
    pub rate: f64,
}

impl Values {
    /// Takes in one round of live values.
    pub fn add(&mut self, t: f64, to: u32, car: &Car, vals: &[(u16, Vec<u8>)], rate: f64) {
        self.rate = rate;
        for (id, b) in vals {
            for (i, v) in read(signals::find(to, *id), car, b).into_iter().enumerate().filter_map(|(i, v)| Some((i, v.num?))) {
                let h = self.history.entry((*id, i)).or_default();
                h.push_back((t, v));
                while h.front().is_some_and(|x| t - x.0 > HISTORY) {
                    h.pop_front();
                }
            }
        }
    }
}

/// One line of the list: a value in words, ready to show.
#[derive(Clone, Default)]
struct Line {
    name: String,
    text: String,
    unit: &'static str,
    num: Option<f64>,
    /// Range the value is expected in.
    range: Option<(f64, f64)>,
    odd: bool,
    guess: bool,
}

/// Every value behind a number, in metric units. Something is returned even if nothing is known.
fn read(d: Option<&Def>, car: &Car, b: &[u8]) -> Vec<Line> {
    let Some(d) = d else { return vec![] };
    let (l, sure) = d.signals(car);
    l.iter()
        .map(|s| {
            let line = Line { name: s.name.into(), guess: !sure, range: s.low.or(Some(0.0)).zip(s.high), ..Default::default() };
            match s.read(b) {
                Some(v) => Line { text: v.text, unit: v.unit, num: v.num, odd: v.odd, ..line },
                None => Line { text: "–".into(), ..line },
            }
        })
        .collect()
}

/// Bytes nobody has described: as text if they are one, else as a number.
fn plain(b: &[u8]) -> String {
    let text: String = b.iter().filter(|c| (0x20..0x7F).contains(*c)).map(|c| *c as char).collect();
    if b.len() >= 4 && text.len() == b.len() {
        text.trim().into()
    } else if b.len() <= 4 {
        b.iter().fold(0u32, |a, x| a << 8 | *x as u32).to_string()
    } else {
        String::new()
    }
}

/// A field of a table file.
fn field(s: &str) -> String {
    // A leading = + - @ would be run as a formula by spreadsheets; numbers are left alone.
    let s = if s.starts_with(['=', '+', '@']) || s.starts_with('-') && s.parse::<f64>().is_err() { format!("'{s}") } else { s.to_string() };
    if s.contains([',', '"', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

impl App {
    pub(super) fn car(&self) -> Car {
        self.vehicle.as_ref().map(|v| Car::from_vin(&v.vin, v.year)).unwrap_or_default()
    }

    /// The numbers worth trying in this unit, best known first within the list's order.
    fn candidates(&self, to: u32, everything: bool) -> Vec<worker::Ask> {
        let car = self.car();
        signals::unit(to).iter().filter(|d| everything || !car.known() || d.evidence(&car) <= Evidence::Sister).map(|d| (d.id, d.session)).collect()
    }

    pub(super) fn find_values(&mut self, u: &Unit) {
        let Some((to, _)) = u.proto.uds_ids() else { return };
        let list = self.candidates(to, self.found.everything);
        self.found.progress = Some((0, list.len(), 0));
        self.live = Some(Live::Find);
        self.send(Cmd::FindData(u.addr, list));
    }

    /// Starts, changes or ends live reading, depending on what is ticked.
    pub(super) fn watch(&mut self, u: &Unit) {
        self.found.history.retain(|k, _| self.found.live.contains(&k.0));
        let on = if self.found.live.is_empty() { None } else { Some(Live::Data(u.addr)) };
        self.set_live(on);
    }

    pub(super) fn data_values(&mut self, ui: &mut Ui, u: &Unit) {
        let Some((to, _)) = u.proto.uds_ids() else { return };
        let (addr, part, car) = (u.addr, labels::part_key(u.addr, &u.part), self.car());
        let known = signals::unit(to).len();
        let likely = self.candidates(to, false).len();
        let finding = self.live == Some(Live::Find);
        let reading = self.live == Some(Live::Data(addr));
        note(
            ui,
            match (known, car.known(), likely) {
                (0, ..) => "No values are listed for this control unit yet. A single one can be read by its number.".to_string(),
                (_, false, _) => format!("The car's model is not known here, so all {} listed for this control unit are tried.", plural(known, "number")),
                (_, true, 0) => "Nothing is known about this control unit in this model. The numbers of other Audis can be tried.".into(),
                (_, true, n) => format!("{} answered in cars like this one. Which of them your car has depends on its equipment.", plural(n, "number")),
            },
        );
        self.sample_note(ui);
        ui.add_space(6.0);
        let idle = self.idle() && !finding;
        if known > 0 {
            ui.horizontal(|ui| {
                if finding {
                    if button(ui, "Stop searching", true) {
                        self.set_live(None);
                    }
                } else if primary(ui, if self.data.is_empty() { "Find values" } else { "Find again" }, idle && (likely > 0 || self.found.everything)) {
                    self.find_values(u);
                }
                if let Some((n, of, hits)) = self.found.progress {
                    if finding {
                        ui.add(egui::ProgressBar::new(n as f32 / of.max(1) as f32).desired_width(140.0));
                    }
                    ui.label(format!("{hits} found, {n} of {of} tried"));
                }
                if likely < known && car.known() {
                    ui.add_space(8.0);
                    ui.add_enabled_ui(!finding, |ui| {
                        check(ui, &mut self.found.everything, &format!("Try all {known} known in any Audi"));
                    });
                }
            });
        }
        ui.horizontal(|ui| {
            ui.label("Single number");
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.data_id)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(70.0)
                    .margin(egui::Margin::symmetric(9.0, 7.0))
                    .hint_text(hint("F190")),
            );
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let id = u16::from_str_radix(self.data_id.trim(), 16).ok();
            if let Some(id) = id.filter(|_| button(ui, "Read", idle && id.is_some()) || enter && idle) {
                self.send(Cmd::ReadData(addr, id, signals::find(to, id).and_then(|d| d.session)));
            }
            for (id, name) in [(0xF187u16, "Part number"), (0xF189, "Software"), (0xF191, "Hardware"), (0xF18C, "Serial number")] {
                if button(ui, name, idle) {
                    self.send(Cmd::ReadData(addr, id, None));
                }
            }
        });
        ui.add_space(8.0);
        if !self.found.live.is_empty() {
            self.live_cards(ui, u, to, &car, reading);
        }
        if self.data.is_empty() {
            return;
        }
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.found.filter)
                    .desired_width(230.0)
                    .margin(egui::Margin::symmetric(9.0, 7.0))
                    .hint_text(hint("Search in the values")),
            );
            if button(ui, "Save list", !finding) {
                self.save_values(u, to, &car);
            }
            note(ui, format!("Tick up to {MOST_LIVE} to watch them live."));
        });
        ui.add_space(4.0);
        self.value_list(ui, u, to, &part, &car, finding);
    }

    fn value_list(&mut self, ui: &mut Ui, u: &Unit, to: u32, part: &str, car: &Car, finding: bool) {
        let words = self.found.filter.trim().to_lowercase();
        let (mut edit, mut tick, mut shown) = (None, None, 0);
        card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 5.0;
            for (id, r) in &self.data {
                let def = signals::find(to, *id);
                let what = labels::data(*id);
                let own = self.labels.find(part, &what);
                // F400 to F4FF repeat the standard engine values.
                let standard = if id >> 8 == 0xF4 { obd::pid_def(*id as u8) } else { None };
                let given = own.map(|e| e.text.clone());
                let mut lines = match r {
                    Ok(b) => match standard.filter(|d| b.len() == d.bytes) {
                        Some(d) => {
                            let v = (d.formula)(b);
                            vec![Line {
                                name: d.name.into(),
                                text: fmt_value(v),
                                unit: d.unit,
                                num: Some(v),
                                range: Some((d.min, d.max)),
                                ..Default::default()
                            }]
                        }
                        None => read(def, car, b),
                    },
                    Err(e) => vec![Line { text: format!("not available: {e}"), ..Default::default() }],
                };
                if let (true, Ok(b)) = (lines.is_empty(), r) {
                    lines.push(Line { text: plain(b), ..Default::default() });
                }
                for l in &mut lines {
                    if l.name.is_empty() {
                        l.name = audi::data_name(*id).map_or("Not named yet".into(), Into::into);
                    }
                }
                let hit = |s: &str| s.to_lowercase().contains(&words);
                if !(words.is_empty() || hit(&format!("{id:04X}")) || given.as_deref().is_some_and(hit) || lines.iter().any(|l| hit(&l.name))) {
                    continue;
                }
                shown += 1;
                let bytes = r.as_ref().map(|b| spaced(b)).unwrap_or_default();
                let origin = def.map(|d| d.origin(car)).unwrap_or_default();
                for (i, l) in lines.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.set_min_height(24.0);
                        if i == 0 {
                            let mut on = self.found.live.contains(id);
                            let free = !finding && r.is_ok() && (on || self.found.live.len() < MOST_LIVE);
                            ui.add_enabled_ui(free, |ui| {
                                if check(ui, &mut on, &format!("{id:04X}")) {
                                    tick = Some(*id);
                                }
                            });
                        }
                        ui.add_space((86.0 - (ui.cursor().min.x - ui.max_rect().min.x)).max(0.0));
                        let name = match (&given, lines.len()) {
                            (Some(g), 1) => g.clone(),
                            (Some(g), _) => format!("{g}: {}", l.name),
                            (None, _) => l.name.clone(),
                        };
                        let w = (ui.available_width() - 290.0).max(120.0);
                        ui.allocate_ui_with_layout(Vec2::new(w, 24.0), Layout::left_to_right(Align::Center), |ui| {
                            ui.set_width(w);
                            let from = own.map(|e| format!("Named in {}\n", e.source)).unwrap_or_default();
                            ui.add(egui::Label::new(&name).truncate(true)).on_hover_text(format!("{name}\n{from}{origin}\nBytes: {bytes}"));
                        });
                        let (v, unit) =
                            l.num.map_or((None, l.unit), |v| Some(signals::convert(v, l.unit, self.imperial)).map(|(v, u)| (Some(v), u)).unwrap_or_default());
                        // Keep the digits of the decoder unless the value was converted.
                        let text = if unit == l.unit { l.text.clone() } else { v.map(fmt_value).unwrap_or_default() };
                        let color = if l.odd { pal().warn } else { pal().text };
                        ui.allocate_ui_with_layout(Vec2::new(150.0, 24.0), Layout::left_to_right(Align::Center), |ui| {
                            ui.set_width(150.0);
                            let t = RichText::new(format!("{text} {unit}")).font(strong(15.0)).color(color);
                            let r = ui.add(egui::Label::new(t).truncate(true));
                            if l.odd {
                                r.on_hover_text("Outside the expected range: this number probably means something else in your car.");
                            }
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if i == 0 && pen(ui, "Name this value") {
                                edit = Some(super::naming(&self.labels, part, what.clone(), format!("Value {id:04X}")));
                            }
                            if l.guess && given.is_none() {
                                chip(ui, "Unconfirmed", pal().warn).on_hover_text("The bytes are real, but their meaning in this model is a guess.");
                            }
                        });
                    });
                }
            }
            if shown == 0 {
                note(ui, "Nothing found for this search.");
            }
        });
        if edit.is_some() {
            self.naming = edit;
        }
        if let Some(id) = tick {
            if self.found.live.contains(&id) {
                self.found.live.retain(|x| *x != id);
            } else {
                self.found.live.push(id);
            }
            self.watch(u);
        }
    }

    fn live_cards(&mut self, ui: &mut Ui, u: &Unit, to: u32, car: &Car, reading: bool) {
        ui.horizontal(|ui| {
            title(ui, "Live");
            if reading {
                note(ui, format!("{:.1} rounds per second", self.found.rate));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, "Close", true) {
                    self.found.live.clear();
                    self.watch(u);
                }
                if reading {
                    if button(ui, "Pause", true) {
                        self.set_live(None);
                    }
                } else if button(ui, "Continue", self.idle() && self.live != Some(Live::Find)) {
                    self.watch(u);
                }
                if self.recording && reading {
                    if danger(ui, "Stop recording", true) {
                        self.recording = false;
                    }
                    ui.label(RichText::new(plural(self.found.rows.len(), "row")).color(pal().bad));
                } else {
                    if button(ui, "Record", reading) {
                        self.found.rows.clear();
                        self.recording = true;
                    }
                    if !self.found.rows.is_empty() && button(ui, &format!("Save {}", plural(self.found.rows.len(), "row")), true) {
                        self.save_rows(to, car);
                    }
                }
            });
        });
        let now = self.now();
        let mut cards = Vec::new();
        for id in &self.found.live {
            let Some(b) = self.data.iter().find(|d| d.0 == *id).and_then(|d| d.1.as_ref().ok()) else { continue };
            let lines = read(signals::find(to, *id), car, b);
            for (i, l) in lines.into_iter().enumerate().filter(|(_, l)| l.num.is_some()) {
                cards.push((*id, i, l));
            }
        }
        let gap = 10.0;
        let w = ui.available_width();
        let cols = ((w + gap) / 270.0).floor().max(1.0) as usize;
        let cw = (w - gap * (cols as f32 - 1.0)) / cols as f32;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(gap);
            for (r, row) in cards.chunks(cols).enumerate() {
                ui.horizontal(|ui| {
                    for (k, (id, i, l)) in row.iter().enumerate() {
                        let conv = |v: f64| signals::convert(v, l.unit, self.imperial).0;
                        let pts: Vec<(f64, f64)> = self.found.history.get(&(*id, *i)).map(|h| h.iter().map(|q| (q.0, conv(q.1))).collect()).unwrap_or_default();
                        let unit = signals::convert(0.0, l.unit, self.imperial).1;
                        // A range as wide as the number itself says nothing; then the graph scales to the values.
                        let (lo, hi) = l.range.filter(|r| r.1 - r.0 < 20_000.0).unwrap_or((0.0, 1.0));
                        value_card(ui, Vec2::new(cw, 150.0), &l.name, l.num.map(conv), unit, (conv(lo), conv(hi)), &pts, now, pal().series[(r * cols + k) % 4]);
                    }
                });
            }
        });
        ui.add_space(8.0);
    }

    /// All values that were read, with their bytes, as a table.
    fn save_values(&mut self, u: &Unit, to: u32, car: &Car) {
        let mut s = String::from("control unit,part number,software,number,name,value,unit,confirmed,bytes\n");
        for (id, r) in &self.data {
            // The VIN identifies the owner, so it stays out of a file that may be shared.
            let (Ok(b), true) = (r, *id != 0xF190) else { continue };
            let mut lines = read(signals::find(to, *id), car, b);
            if lines.is_empty() {
                lines.push(Line { name: audi::data_name(*id).unwrap_or("").into(), text: plain(b), guess: true, ..Default::default() });
            }
            for l in lines {
                let sure = if l.guess || l.odd { "no" } else { "yes" };
                let f =
                    [&format!("{:02X} {}", u.addr, u.name), &u.part, &u.software, &format!("{id:04X}"), &l.name, &l.text, l.unit, sure, &spaced(b)].map(field);
                s.push_str(&(f.join(",") + "\n"));
            }
        }
        self.save(&format!("values-{:02X}", u.addr), "csv", s);
    }

    /// The recorded rounds as a table, one column for each value.
    fn save_rows(&mut self, to: u32, car: &Car) {
        let mut ids: Vec<u16> = self.found.rows.iter().flat_map(|r| r.1.iter().map(|x| x.0)).collect();
        ids.sort();
        ids.dedup();
        let mut s = String::from("time_s");
        for id in &ids {
            for l in signals::find(to, *id).map(|d| d.signals(car).0).unwrap_or(&[]) {
                s.push_str(&format!(",{}", field(&format!("{} ({})", l.name, if l.unit.is_empty() { format!("{id:04X}") } else { l.unit.to_string() }))));
            }
        }
        s.push('\n');
        let t0 = self.found.rows.first().map_or(0.0, |r| r.0);
        for (t, vals) in &self.found.rows {
            s.push_str(&format!("{:.3}", t - t0));
            for id in &ids {
                let n = signals::find(to, *id).map_or(0, |d| d.signals(car).0.len());
                let lines = vals.iter().find(|v| v.0 == *id).map(|v| read(signals::find(to, *id), car, &v.1)).unwrap_or_default();
                for i in 0..n {
                    s.push(',');
                    s.push_str(&lines.get(i).map(|l| field(&l.text)).unwrap_or_default());
                }
            }
            s.push('\n');
        }
        self.save("unit-values", "csv", s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_fields() {
        assert_eq!(field("Speed, left"), "\"Speed, left\"");
        assert_eq!((field("=1+1"), field("-12.5"), field("-x")), ("'=1+1".into(), "-12.5".into(), "'-x".into()));
        assert_eq!((plain(&[0x01, 0x02]), plain(b"8W0906"), plain(&[0; 5])), ("258".into(), "8W0906".into(), String::new()));
    }

    /// Live values end up in the graph's history under their own position.
    #[test]
    fn history_by_position() {
        let car = Car::from_vin("WAUZZZ8W0GA000003", Some(2016));
        let d = signals::unit(0x7E0)
            .iter()
            .find(|d| d.evidence(&car) == Evidence::Same && d.signals(&car).0.len() == 1 && d.signals(&car).0[0].unit == "°C")
            .unwrap();
        let s = &d.signals(&car).0[0];
        let mut b = vec![0; s.end()];
        s.write(&mut b, 80.0);
        let mut v = Values::default();
        v.add(0.0, 0x7E0, &car, &[(d.id, b.clone())], 1.0);
        v.add(100.0, 0x7E0, &car, &[(d.id, b)], 1.0);
        let h = &v.history[&(d.id, 0)];
        assert!(h.len() == 1 && (h[0].1 - 80.0).abs() < 1.0, "{h:?}");
    }
}
