//! Showing, writing and loading explanations of car-specific values, switches and faults.

use super::{App, Page};
use crate::carmap::plural;
use crate::labels::{self, Entry, Labels};
use crate::obd;
use crate::widgets::*;
use crate::worker::{Fault, Faults, LogKind, Unit};
use eframe::egui::{self, Align2, Color32, RichText, Rounding, Sense, Stroke, Ui};
use std::path::PathBuf;

/// Notes on standard engine codes are the same for every part.
pub const OBD: &str = "*";

/// An explanation being written.
pub struct Naming {
    part: String,
    what: String,
    title: String,
    text: String,
    /// There is an own note already.
    had: bool,
}

/// Opens the note for one thing, starting from the text that is shown now.
pub fn naming(l: &Labels, part: &str, what: String, title: String) -> Naming {
    let own = l.own_note(part, &what);
    let text = own.or_else(|| l.find(part, &what).map(|e| e.text.as_str())).unwrap_or_default().to_string();
    Naming { part: part.into(), title, text, had: own.is_some(), what }
}

pub fn name_fault(l: &Labels, part: &str, f: &Fault) -> Naming {
    naming(l, part, labels::fault(&f.code), format!("Fault {}", f.code.split('-').next().unwrap_or(&f.code)))
}

/// An explanation, with where it comes from when pointing at it.
pub fn explained(ui: &mut Ui, e: &Entry, color: Color32) {
    let whose = if e.part == OBD { String::new() } else { format!(", for part {}", e.part) };
    ui.add(egui::Label::new(RichText::new(&e.text).color(color)).truncate(true)).on_hover_text(format!("{}\nFrom {}{whose}", e.text, e.source));
}

/// The fault's text, replaced by an explanation if there is one.
pub fn fault_text(l: &Labels, part: &str, f: &Fault) -> String {
    match (l.find_fault(part, &f.code), obd::failure_text(&f.code)) {
        (Some((e, false)), Some(t)) => format!("{}: {t}", e.text),
        (Some((e, _)), _) => e.text.clone(),
        (None, _) => f.text.clone(),
    }
}

/// The control units with explained faults, for the report.
pub fn explained_units(l: &Labels, units: &[Unit]) -> Vec<Unit> {
    let mut units = units.to_vec();
    for u in &mut units {
        let part = labels::part_key(u.addr, &u.part);
        if let Faults::Read(list) = &mut u.faults {
            list.iter_mut().for_each(|f| f.text = fault_text(l, &part, f));
        }
    }
    units
}

/// Every switch that differs between two codings, in words.
pub fn coding_changes(l: &Labels, part: &str, old: &[u8], new: &[u8]) -> Vec<String> {
    let mut v = Vec::new();
    for (i, (a, b)) in old.iter().zip(new).enumerate() {
        for bit in (0..8u8).filter(|k| (a ^ b) & (1 << k) != 0) {
            let name = l.find(part, &labels::bit(i, bit)).map_or("not named", |e| e.text.as_str());
            v.push(format!("Byte {i}, bit {bit} {}: {name}", if b & (1 << bit) != 0 { "on" } else { "off" }));
        }
    }
    v
}

/// Dims the page and keeps clicks away from it.
pub fn shade(ctx: &egui::Context) {
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new("shade")).order(egui::Order::Middle).fixed_pos(screen.min).show(ctx, |ui| {
        ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
        ui.painter().rect_filled(screen, Rounding::ZERO, Color32::from_black_alpha(130));
    });
}

pub fn dialog_frame() -> egui::Frame {
    egui::Frame::none().fill(pal().card).rounding(Rounding::same(12.0)).stroke(Stroke::new(1.0_f32, pal().border)).inner_margin(egui::Margin::same(22.0))
}

impl App {
    /// Says that the names shown for a simulated car are made up.
    pub(super) fn sample_note(&self, ui: &mut Ui) {
        if self.simulated {
            note(ui, "This is a simulated car: its values and some of the names are invented.");
        }
    }

    pub(super) fn explanations_card(&mut self, ui: &mut Ui) {
        card(ui, |ui| {
            title(ui, "Explanations");
            note(
                ui,
                if cfg!(target_os = "android") {
                    "Names for car-specific values, coding switches and faults. Write your own with the pen. To add files, copy them over USB into the folder \"explanations\" of this app: readable label files (.lbl) or shared notes (.tsv). Encrypted files cannot be used."
                } else {
                    "Names for car-specific values, coding switches and faults. Write your own with the pen, or drop files onto this window: readable label files (.lbl), shared notes (.tsv), or fault texts in the ODX format (.odx) while their control unit is open. Encrypted files cannot be used."
                },
            );
            ui.label(format!("{} of your own, {} added", plural(self.labels.own_count(), "note"), plural(self.labels.file_count, "file")));
            for p in self.labels.problems.iter().take(6) {
                ui.label(RichText::new(format!("Not used: {p}")).color(pal().warn));
            }
            ui.horizontal(|ui| {
                if !cfg!(target_os = "android") && button(ui, "Open folder", true) {
                    let dir = self.labels.dir().to_path_buf();
                    let program = if cfg!(windows) {
                        "explorer"
                    } else if cfg!(target_os = "macos") {
                        "open"
                    } else {
                        "xdg-open"
                    };
                    let r = std::fs::create_dir_all(&dir).and_then(|_| std::process::Command::new(program).arg(&dir).spawn());
                    if let Err(e) = r {
                        self.toast(format!("The folder could not be opened: {e}"), pal().bad);
                    }
                }
                if button(ui, "Read files again", true) {
                    self.labels.reload();
                }
            });
        });
    }

    /// Takes in explanation files that were dropped onto the window.
    pub(super) fn dropped(&mut self, ctx: &egui::Context) {
        let files: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if files.is_empty() {
            return;
        }
        // One file dropped onto an open control unit belongs to that unit.
        let unit = self.selected.filter(|_| self.page == Page::Car && files.len() == 1).and_then(|a| self.unit(a));
        let part = unit.map(|u| labels::part_key(u.addr, &u.part));
        let mut n = 0;
        let mut failed = Vec::new();
        for f in &files {
            match self.labels.import(f, part.as_deref()) {
                Ok(k) => n += k,
                Err(e) => failed.push(format!("{}: {e}", f.file_name().unwrap_or_default().to_string_lossy())),
            }
        }
        for f in &failed {
            self.push_log(LogKind::Warn, f.clone());
        }
        match failed.first() {
            None => self.toast(format!("{} added", plural(n, "explanation")), pal().good),
            Some(f) if failed.len() == 1 => self.toast(f.clone(), pal().warn),
            Some(_) => self.toast(format!("{} could not be used. The console says why.", plural(failed.len(), "file")), pal().warn),
        }
    }

    pub(super) fn naming_dialog(&mut self, ctx: &egui::Context) {
        let Some(n) = &mut self.naming else { return };
        shade(ctx);
        let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut save = None;
        egui::Area::new(egui::Id::new("naming")).order(egui::Order::Foreground).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            dialog_frame().show(ui, |ui| {
                ui.set_width(430.0);
                ui.add_space(6.0);
                ui.label(RichText::new(&n.title).font(display(22.0)));
                let whose = match n.part.strip_prefix("UNIT") {
                    Some(a) => format!("Shown for control unit {a} when it reports no part number."),
                    None if n.part == OBD => "Shown for this code in every car.".into(),
                    None => format!("Shown for every control unit with part number {}.", n.part),
                };
                note(ui, whose);
                ui.add_space(4.0);
                let r = ui.add(
                    egui::TextEdit::singleline(&mut n.text)
                        .desired_width(f32::INFINITY)
                        .margin(egui::Margin::symmetric(9.0, 7.0))
                        .char_limit(300)
                        .hint_text(hint("What does it mean?")),
                );
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.memory(|m| m.focused().is_none()) && !enter {
                    r.request_focus();
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let ok = !n.text.trim().is_empty();
                    if primary(ui, "Save", ok) || enter && ok {
                        save = Some(n.text.clone());
                    }
                    if n.had && button(ui, "Remove my note", true) {
                        save = Some(String::new());
                    }
                    if button(ui, "Cancel", true) {
                        close = true;
                    }
                });
                ui.add_space(4.0);
            })
        });
        if let Some(t) = save {
            match self.labels.set(&n.part, &n.what, &t) {
                Ok(()) => close = true,
                Err(e) => self.toast(format!("Could not be saved: {e}"), pal().bad),
            }
        }
        if close {
            self.naming = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explanations_reach_the_screen() {
        let mut l = Labels::load(std::env::temp_dir().join("openaudi-none"));
        l.simulated = true;
        let v = coding_changes(&l, "8V0000085E", &[0b0001, 0], &[0b0010, 0b1000_0000]);
        assert_eq!(v, ["Byte 0, bit 0 off: Daytime running lights", "Byte 0, bit 1 on: Rear lights on with daytime lights", "Byte 1, bit 7 on: not named"]);
        let f = Fault { code: "B1070-13".into(), text: "old".into(), notes: vec![], active: false, raw: String::new() };
        assert_eq!(fault_text(&l, "8V0000085E", &f), "old");
        assert_eq!(name_fault(&l, "8V0000085E", &f).what, "fault B1070");
    }
}
