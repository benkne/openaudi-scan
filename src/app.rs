//! The window: a narrow rail with the tasks, the car, and one page per task.

use crate::audi::{self, Reading};
use crate::carmap::{self, plural, state_color, state_text};
use crate::elm::to_hex;
use crate::labels::{self, Labels};
use crate::obd;
use crate::report;
use crate::sim::Model;
use crate::widgets::*;
use crate::worker::{self, AdapterInfo, Cmd, Event, Fault, Faults, LogKind, Port, Proto, Unit, VehicleInfo};
use crate::Options;
use eframe::egui::{self, Align, Align2, Color32, Layout, Pos2, Rect, RichText, Rounding, ScrollArea, Sense, Stroke, Ui, Vec2};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

mod explain;
mod values;
use explain::*;
use values::Values;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    Car,
    Faults,
    Live,
    Checks,
    Report,
    Console,
    Settings,
}

const PAGES: &[(Page, Icon, &str)] = &[
    (Page::Car, Icon::Car, "Car"),
    (Page::Faults, Icon::Warn, "Faults"),
    (Page::Live, Icon::Pulse, "Live"),
    (Page::Checks, Icon::Check, "Checks"),
    (Page::Report, Icon::Report, "Report"),
    (Page::Console, Icon::Console, "Console"),
    (Page::Settings, Icon::Gear, "Settings"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tab {
    Faults,
    Values,
    Coding,
    Details,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Live {
    Obd,
    Blocks(u8),
    Voltage,
    /// Searching for the values a unit has.
    Find,
    /// Values by number of one unit.
    Data(u8),
}

/// What a confirmation dialog is about.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ask {
    ClearAll,
    ClearUnit(u8),
    WriteCoding,
    UnlockCoding,
}

struct CodingEdit {
    addr: u8,
    old: Vec<u8>,
    new: Vec<u8>,
    byte: usize,
    login: String,
}

struct LogLine {
    t: f64,
    kind: LogKind,
    text: String,
}

const HISTORY: f64 = 60.0;

/// Android may stop an app at any time, also while it writes to the car, so there coding can only be read.
const CAN_CODE: bool = !cfg!(target_os = "android");

pub struct App {
    tx: Sender<Cmd>,
    rx: Receiver<Event>,
    start: Instant,
    page: Page,

    ports: Vec<(String, String)>,
    port: String,
    baud: u32,
    connecting: bool,
    simulated: bool,
    last_error: Option<String>,
    adapter: Option<AdapterInfo>,
    vehicle: Option<VehicleInfo>,

    units: Vec<Unit>,
    scanned: bool,
    scanning: bool,
    obd_faults: Faults,
    selected: Option<u8>,
    tab: Tab,
    filter: String,

    live: Option<Live>,
    pids: Vec<u8>,
    values: HashMap<u8, f64>,
    history: HashMap<u8, VecDeque<(f64, f64)>>,
    rate: f64,
    recording: bool,
    rows: Vec<(f64, Vec<(u8, f64)>)>,
    groups: Vec<u8>,
    group_input: String,
    blocks: BTreeMap<u8, Result<Vec<Reading>, String>>,
    data_id: String,
    data: Vec<(u16, Result<Vec<u8>, String>)>,
    found: Values,

    readiness: Option<Vec<u8>>,
    volts: Vec<(f64, f64)>,
    coding: Option<CodingEdit>,
    labels: Labels,
    naming: Option<Naming>,

    note: String,
    hide_vin: bool,
    report_path: Option<PathBuf>,

    log: Vec<LogLine>,
    show_traffic: bool,
    input: String,

    busy: Option<String>,
    progress: f32,
    imperial: bool,
    auto_scan: bool,
    unlocked: bool,
    ask: Option<Ask>,
    toast: Option<(String, Instant, Color32)>,

    shot: Option<(PathBuf, u32)>,
    demo: Option<String>,
    demo_ready: Option<Instant>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext, o: Options) -> Self {
        // Start in the system's theme unless --theme says otherwise.
        let light = match o.theme.as_deref() {
            Some(t) => t.eq_ignore_ascii_case("light"),
            None => cc.integration_info.system_theme == Some(eframe::Theme::Light),
        };
        apply_theme(&cc.egui_ctx, light);
        let (tx, worker_rx) = channel();
        let (worker_tx, rx) = channel();
        let ctx = cc.egui_ctx.clone();
        worker::spawn(worker_rx, worker_tx, std::sync::Arc::new(move || ctx.request_repaint()));
        let mut app = App {
            tx,
            rx,
            start: Instant::now(),
            page: Page::Car,
            ports: Vec::new(),
            port: String::new(),
            baud: 38_400,
            connecting: false,
            simulated: false,
            last_error: None,
            adapter: None,
            vehicle: None,
            units: Vec::new(),
            scanned: false,
            scanning: false,
            obd_faults: Faults::NotRead,
            selected: None,
            tab: Tab::Faults,
            filter: String::new(),
            live: None,
            pids: vec![0x0C, 0x0D, 0x05, 0x04, 0x0B, 0x42],
            values: HashMap::new(),
            history: HashMap::new(),
            rate: 0.0,
            recording: false,
            rows: Vec::new(),
            groups: vec![1, 2, 3],
            group_input: String::new(),
            blocks: BTreeMap::new(),
            data_id: String::new(),
            data: Vec::new(),
            found: Values::default(),
            readiness: None,
            volts: Vec::new(),
            coding: None,
            labels: Labels::load(Self::folder_path().join("explanations")),
            naming: None,
            note: String::new(),
            hide_vin: false,
            report_path: None,
            log: Vec::new(),
            show_traffic: true,
            input: String::new(),
            busy: None,
            progress: 0.0,
            imperial: false,
            auto_scan: true,
            unlocked: false,
            ask: None,
            toast: None,
            shot: o.screenshot.map(|p| (p, 0)),
            demo: o.demo.map(|d| d.to_ascii_lowercase()),
            demo_ready: None,
        };
        app.refresh_ports();
        app.push_log(LogKind::Info, "Ready");
        // --demo <page>: open a simulated car on that page, for previews.
        if app.demo.is_some() {
            app.connect(Port::Sim(match o.car.map(|c| c.to_ascii_lowercase()).as_deref() {
                Some("a3") => Model::A3,
                Some("a4-2007") => Model::A4,
                Some("e-tron") => Model::Etron,
                _ => Model::A4B9,
            }));
        }
        app
    }

    fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    fn push_log(&mut self, kind: LogKind, text: impl Into<String>) {
        self.log.push(LogLine { t: self.now(), kind, text: text.into() });
        if self.log.len() > 6000 {
            self.log.drain(..1000);
        }
    }

    fn toast(&mut self, text: impl Into<String>, color: Color32) {
        self.toast = Some((text.into(), Instant::now(), color));
    }

    fn refresh_ports(&mut self) {
        self.ports = serialport::available_ports()
            .unwrap_or_default()
            .into_iter()
            .map(|p| {
                let what = match &p.port_type {
                    serialport::SerialPortType::UsbPort(u) => u.product.clone().unwrap_or_else(|| "USB".into()),
                    serialport::SerialPortType::BluetoothPort => "Bluetooth".into(),
                    _ => "built-in".into(),
                };
                let label = if what.contains(&p.port_name) { what } else { format!("{}  {what}", p.port_name) };
                (p.port_name, label)
            })
            .collect();
        if !self.ports.iter().any(|p| p.0 == self.port) {
            self.port = self.ports.first().map(|p| p.0.clone()).unwrap_or_default();
        }
    }

    fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }

    fn connected(&self) -> bool {
        self.adapter.is_some()
    }

    /// Whether a new job may be started.
    fn idle(&self) -> bool {
        self.connected() && self.busy.is_none() && !self.scanning
    }

    fn connect(&mut self, p: Port) {
        self.connecting = true;
        self.last_error = None;
        self.simulated = matches!(p, Port::Sim(_));
        self.labels.simulated = self.simulated;
        self.forget_car();
        self.send(Cmd::Connect(p));
    }

    fn forget_car(&mut self) {
        self.vehicle = None;
        self.units.clear();
        self.scanned = false;
        self.scanning = false;
        self.obd_faults = Faults::NotRead;
        self.selected = None;
        self.live = None;
        self.values.clear();
        self.history.clear();
        self.blocks.clear();
        self.data.clear();
        self.found = Values::default();
        self.readiness = None;
        self.volts.clear();
        self.coding = None;
        self.naming = None;
    }

    fn scan(&mut self) {
        self.scanning = true;
        self.send(Cmd::Scan);
    }

    fn set_live(&mut self, l: Option<Live>) {
        self.live = l;
        match l {
            Some(Live::Obd) => self.send(Cmd::LiveObd(self.pids.clone())),
            Some(Live::Blocks(a)) => self.send(Cmd::LiveBlocks(a, self.groups.clone())),
            Some(Live::Voltage) => {
                self.volts.clear();
                self.send(Cmd::LiveVoltage);
            }
            Some(Live::Data(a)) => {
                let to = self.unit(a).and_then(|u| u.proto.uds_ids()).map_or(0, |x| x.0);
                let list = self.found.live.iter().map(|id| (*id, crate::signals::find(to, *id).and_then(|d| d.session))).collect();
                self.send(Cmd::LiveData(a, list));
            }
            // Started with its list of numbers by `find_values`.
            Some(Live::Find) => {}
            None => self.send(Cmd::StopLive),
        }
    }

    fn unit(&self, addr: u8) -> Option<&Unit> {
        self.units.iter().find(|u| u.addr == addr)
    }

    fn open_unit(&mut self, addr: Option<u8>) {
        if self.selected == addr {
            return;
        }
        if matches!(self.live, Some(Live::Blocks(_) | Live::Data(_) | Live::Find)) {
            self.set_live(None);
        }
        self.selected = addr;
        self.tab = Tab::Faults;
        self.blocks.clear();
        self.data.clear();
        self.found = Values::default();
        self.coding = None;
    }

    fn total_faults(&self) -> usize {
        self.units.iter().map(|u| u.faults.count()).sum::<usize>() + self.lone_obd().len()
    }

    /// OBD-II codes that the engine's own list does not already contain.
    fn lone_obd(&self) -> Vec<&Fault> {
        let Faults::Read(l) = &self.obd_faults else { return vec![] };
        let known =
            |c: &str| self.units.iter().any(|u| matches!(&u.faults, Faults::Read(f) if u.addr <= 2 && f.iter().any(|x| x.code.split('-').next() == Some(c))));
        l.iter().filter(|f| !known(&f.code)).collect()
    }

    // ───────────── events ─────────────

    fn handle_events(&mut self) {
        while let Ok(e) = self.rx.try_recv() {
            match e {
                Event::Log(k, s) => self.push_log(k, s),
                Event::Busy(b) => {
                    if b.is_none() {
                        self.progress = 0.0;
                    }
                    self.busy = b;
                }
                Event::Progress(p) => self.progress = p,
                Event::Connected(a) => {
                    self.connecting = false;
                    self.adapter = Some(a);
                    if self.auto_scan {
                        self.scan();
                    }
                }
                Event::Disconnected(why) => {
                    self.connecting = false;
                    self.adapter = None;
                    self.busy = None;
                    self.forget_car();
                    self.last_error = why;
                }
                Event::Vehicle(v) => self.vehicle = Some(v),
                Event::ScanStarted => {
                    self.scanning = true;
                    self.scanned = false;
                    self.units.clear();
                }
                Event::Unit(u) => {
                    match self.units.iter_mut().find(|x| x.addr == u.addr) {
                        Some(x) => *x = u,
                        None => self.units.push(u),
                    }
                    self.units.sort_by_key(|u| u.addr);
                }
                Event::ScanDone => {
                    self.scanning = false;
                    self.scanned = true;
                    self.demo_step();
                }
                Event::ObdFaults(f) => self.obd_faults = f,
                Event::Cleared(n, failed) => {
                    if failed.is_empty() {
                        self.toast(format!("Faults cleared in {}", plural(n, "control unit")), pal().good);
                    } else {
                        self.toast(format!("Not cleared: {}", failed.join(", ")), pal().warn);
                    }
                }
                Event::Readiness(r) => self.readiness = Some(r),
                Event::LiveObd(vals, rate) => {
                    self.live = Some(Live::Obd);
                    let t = self.now();
                    self.rate = rate;
                    for (pid, v) in &vals {
                        self.values.insert(*pid, *v);
                        let h = self.history.entry(*pid).or_default();
                        h.push_back((t, *v));
                        while h.front().is_some_and(|x| t - x.0 > HISTORY) {
                            h.pop_front();
                        }
                    }
                    if self.recording {
                        self.rows.push((t, vals));
                    }
                }
                Event::LiveBlock(a, g, r) => {
                    self.live = Some(Live::Blocks(a));
                    if self.groups.contains(&g) {
                        self.blocks.insert(g, r);
                    }
                }
                Event::Voltage(v) => {
                    self.live = Some(Live::Voltage);
                    let t = self.now();
                    self.volts.push((t, v));
                    if self.volts.first().is_some_and(|x| t - x.0 > HISTORY) {
                        // A minute is enough for the whole test.
                        self.set_live(None);
                    }
                }
                Event::LiveStopped => {
                    let found = self.live == Some(Live::Find);
                    self.live = None;
                    self.recording = false;
                    if found && self.demo.is_some() {
                        self.demo_watch();
                    }
                }
                Event::Data(a, id, r) => {
                    if self.selected == Some(a) {
                        match self.data.iter_mut().find(|d| d.0 == id) {
                            Some(d) => d.1 = r,
                            // One that was asked for goes to the top, a found one to the end.
                            None if self.live == Some(Live::Find) => self.data.push((id, r)),
                            None => self.data.insert(0, (id, r)),
                        }
                    }
                }
                Event::Finding(a, n, of, hits) => {
                    if self.selected == Some(a) {
                        self.found.progress = Some((n, of, hits));
                    }
                }
                Event::LiveData(a, vals, rate) => {
                    if self.selected != Some(a) {
                        continue;
                    }
                    let (t, car) = (self.now(), self.car());
                    let to = self.unit(a).and_then(|u| u.proto.uds_ids()).map_or(0, |x| x.0);
                    self.found.add(t, to, &car, &vals, rate);
                    for (id, b) in &vals {
                        if let Some(d) = self.data.iter_mut().find(|d| d.0 == *id) {
                            d.1 = Ok(b.clone());
                        }
                    }
                    if self.recording {
                        self.found.rows.push((t, vals));
                    }
                }
                Event::CodingDone(r) => {
                    match r {
                        Ok(s) => self.toast(s, pal().good),
                        Err(e) => self.toast(format!("Coding not changed: {e}"), pal().bad),
                    }
                    self.coding = None;
                }
            }
        }
    }

    /// Opens the page asked for with `--demo` once the simulated car is read.
    fn demo_step(&mut self) {
        let Some(d) = self.demo.clone() else { return };
        self.demo_ready = Some(Instant::now());
        match d.as_str() {
            "faults" => self.page = Page::Faults,
            "live" => {
                self.page = Page::Live;
                self.set_live(Some(Live::Obd));
            }
            "checks" => {
                self.page = Page::Checks;
                self.send(Cmd::ReadReadiness);
                self.set_live(Some(Live::Voltage));
            }
            "report" => self.page = Page::Report,
            "console" => self.page = Page::Console,
            "settings" => self.page = Page::Settings,
            "clear" => self.ask = Some(Ask::ClearAll),
            "unit" => self.open_unit(Some(0x01)),
            "name" => {
                self.open_unit(Some(0x09));
                self.tab = Tab::Coding;
                let part = self.unit(9).map(|u| labels::part_key(9, &u.part)).unwrap_or_default();
                self.naming = Some(naming(&self.labels, &part, labels::bit(0, 4), "Byte 0, bit 4".into()));
            }
            "values" | "found" => {
                self.open_unit(Some(0x01));
                self.tab = Tab::Values;
                if matches!(self.unit(1).map(|u| u.proto), Some(Proto::Tp20(_))) {
                    self.set_live(Some(Live::Blocks(1)));
                } else if let Some(u) = self.unit(1).cloned() {
                    self.find_values(&u);
                }
            }
            "coding" => {
                self.open_unit(Some(0x09));
                self.tab = Tab::Coding;
                self.unlocked = true;
            }
            _ => {}
        }
    }

    /// Shows some of the found values live, for previews.
    fn demo_watch(&mut self) {
        if self.demo.as_deref() == Some("found") {
            return;
        }
        let Some(u) = self.unit(1).cloned() else { return };
        let (to, car) = (u.proto.uds_ids().map_or(0, |x| x.0), self.car());
        let moving =
            |id: u16| crate::signals::find(to, id).is_some_and(|d| matches!(d.signals(&car).0, [s] if matches!(s.unit, "rpm" | "km/h" | "Nm" | "bar")));
        self.found.live = self.data.iter().map(|d| d.0).filter(|id| moving(*id)).take(3).collect();
        self.watch(&u);
    }

    // ───────────── files ─────────────

    #[cfg(target_os = "android")]
    fn folder_path() -> PathBuf {
        crate::android::folder()
    }

    #[cfg(not(target_os = "android"))]
    fn folder_path() -> PathBuf {
        let base = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_else(|| ".".into());
        let docs = base.join("Documents");
        let base = if docs.exists() { docs } else { base };
        base.join("OpenAudi Scan")
    }

    fn folder() -> PathBuf {
        let dir = Self::folder_path();
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    /// `2026-01-31` and a file name stamp (UTC).
    fn stamp() -> (String, String) {
        let s = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let (y, m, d) = audi::civil_date(s);
        let (h, mi, sec) = (s / 3600 % 24, s / 60 % 60, s % 60);
        (format!("{y}-{m:02}-{d:02} {h:02}:{mi:02} UTC"), format!("{y}{m:02}{d:02}-{h:02}{mi:02}{sec:02}"))
    }

    fn save(&mut self, name: &str, ext: &str, text: String) -> Option<PathBuf> {
        let path = Self::folder().join(format!("{name}-{}.{ext}", Self::stamp().1));
        match std::fs::write(&path, text) {
            Ok(()) => {
                let place = if cfg!(target_os = "android") { "Saved in the app's folder" } else { "Saved in Documents, folder OpenAudi Scan" };
                self.toast(place, pal().good);
                self.push_log(LogKind::Good, format!("Saved {}", path.display()));
                Some(path)
            }
            Err(e) => {
                self.toast(format!("Could not be saved: {e}"), pal().bad);
                None
            }
        }
    }

    fn save_csv(&mut self) {
        let mut pids: Vec<u8> = self.rows.iter().flat_map(|r| r.1.iter().map(|x| x.0)).collect();
        pids.sort();
        pids.dedup();
        let defs: Vec<&obd::PidDef> = pids.iter().filter_map(|p| obd::pid_def(*p)).collect();
        let mut s = String::from("time_s");
        for d in &defs {
            s.push_str(&format!(",{} ({})", d.name, obd::display_value(d, 0.0, self.imperial).1));
        }
        s.push('\n');
        let t0 = self.rows.first().map_or(0.0, |r| r.0);
        for (t, vals) in &self.rows {
            s.push_str(&format!("{:.3}", t - t0));
            for d in &defs {
                s.push(',');
                if let Some((_, v)) = vals.iter().find(|x| x.0 == d.pid) {
                    s.push_str(&format!("{:.3}", obd::display_value(d, *v, self.imperial).0));
                }
            }
            s.push('\n');
        }
        self.save("live-values", "csv", s);
    }

    fn save_report(&mut self) {
        let html = report::html(&report::Input {
            date: Self::stamp().0,
            vehicle: self.vehicle.as_ref(),
            adapter: self.adapter.as_ref(),
            units: &explained_units(&self.labels, &self.units),
            obd: &self.obd_faults,
            total: self.total_faults(),
            note: &self.note,
            hide_vin: self.hide_vin,
            simulated: self.simulated,
        });
        self.report_path = self.save("report", "html", html);
    }

    // ───────────── frame ─────────────

    fn rail(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.add_space(12.0);
        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::hover());
        logo(ui.painter(), r.center() - Vec2::new(0.0, 2.0), 38.0);
        ui.add_space(8.0);
        let faults = self.total_faults();
        for (page, ic, label) in PAGES {
            let on = self.page == *page;
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 62.0), Sense::click());
            let p = ui.painter();
            if on {
                p.rect_filled(rect, Rounding::same(9.0), pal().raised);
            } else if resp.hovered() || resp.has_focus() {
                p.rect_filled(rect, Rounding::same(9.0), pal().raised.gamma_multiply(0.5));
            }
            let col = if on || resp.hovered() { pal().text } else { pal().muted };
            icon(p, rect.center() - Vec2::new(0.0, 9.0), 23.0, *ic, col);
            p.text(rect.center() + Vec2::new(0.0, 17.0), Align2::CENTER_CENTER, *label, if on { strong(13.5) } else { body(13.5) }, col);
            if *page == Page::Faults && faults > 0 {
                let c = rect.center() + Vec2::new(17.0, -18.0);
                p.circle_filled(c, 9.0, pal().bad);
                p.text(c, Align2::CENTER_CENTER, faults, strong(12.0), pal().on_bad);
            }
            resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, on, *label));
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.page = *page;
            }
        }
    }

    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(8.0);
                match &self.vehicle {
                    Some(v) => {
                        let year = v.year.map(|y| y.to_string()).unwrap_or_default();
                        let name = format!("{} {} {year}", v.maker, v.model.as_deref().unwrap_or(""));
                        ui.label(RichText::new(name.split_whitespace().collect::<Vec<_>>().join(" ")).font(display(21.0)));
                        let vin = if v.vin.is_empty() { "VIN not available" } else { &v.vin };
                        ui.label(RichText::new(vin).font(mono(13.0)).color(pal().muted));
                    }
                    None => {
                        ui.label(RichText::new("OpenAudi Scan").font(display(21.0)));
                        ui.label(RichText::new("No car connected").size(14.0).color(pal().muted));
                    }
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let light = is_light();
                if icon_button(ui, if light { Icon::Moon } else { Icon::Sun }, if light { "Dark colours" } else { "Light colours" }) {
                    set_theme(ui.ctx(), !light);
                }
                if let Some(a) = self.adapter.clone() {
                    if button(ui, "Disconnect", true) {
                        self.send(Cmd::Disconnect);
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new(a.voltage.replace('V', " V")).font(strong(15.0))).on_hover_text("Battery voltage when connecting");
                    ui.label(RichText::new(&a.port).color(pal().muted));
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.0, pal().good);
                } else if self.connecting {
                    ui.label(RichText::new("Connecting…").color(pal().muted));
                    ui.spinner();
                }
            });
        });
    }

    fn status(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            if let Some(b) = &self.busy {
                ui.add(egui::Spinner::new().size(13.0));
                ui.label(RichText::new(b).size(14.0));
                if self.progress > 0.0 && self.progress < 1.0 {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(180.0, 5.0), Sense::hover());
                    ui.painter().rect_filled(r, Rounding::same(2.5), pal().raised);
                    ui.painter().rect_filled(Rect::from_min_size(r.min, Vec2::new(r.width() * self.progress, 5.0)), Rounding::same(2.5), pal().accent);
                }
            } else if let Some(l) = self.log.iter().rev().find(|l| !matches!(l.kind, LogKind::Tx | LogKind::Rx)) {
                let c = if l.kind == LogKind::Info { pal().muted } else { log_color(l.kind) };
                ui.add(egui::Label::new(RichText::new(&l.text).size(14.0).color(c)).truncate(true));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(a) = &self.adapter {
                    let c = match a.rating.as_str() {
                        "Excellent" | "Good" => pal().muted,
                        _ => pal().warn,
                    };
                    ui.label(RichText::new(format!("{}   {}   {:.0} ms", a.version, a.protocol, a.ping_ms)).size(14.0).color(c));
                }
                if self.live == Some(Live::Obd) {
                    ui.label(RichText::new(format!("{:.1} readings/s   ", self.rate)).size(14.0).color(pal().muted));
                }
            });
        });
    }

    // ───────────── car page ─────────────

    fn page_car(&mut self, ui: &mut Ui) {
        let h = ui.available_height();
        let map_w = (h * 0.50).clamp(270.0, 380.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 28.0;
            if let Some(a) = carmap::show(ui, Vec2::new(map_w, h), &self.units, self.selected) {
                self.open_unit(Some(a));
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.set_width(ui.available_width());
                if !self.connected() {
                    ScrollArea::vertical().id_source("connect").auto_shrink([false, false]).show(ui, |ui| self.connect_panel(ui));
                } else if let Some(u) = self.selected.and_then(|a| self.unit(a)).cloned() {
                    self.unit_view(ui, &u);
                } else {
                    self.unit_list(ui);
                }
            });
        });
    }

    fn connect_panel(&mut self, ui: &mut Ui) {
        heading(ui, "Connect your Audi");
        note(ui, "Plug the adapter into the socket under the dashboard and switch the ignition on.");
        ui.add_space(8.0);
        let free = !self.connecting;
        card(ui, |ui| {
            title(ui, "Adapter");
            if cfg!(target_os = "android") {
                note(ui, "This Android version cannot use an adapter yet. You can try everything with a simulated car.");
                return;
            }
            note(ui, "Works with ELM327 adapters and compatible ones, by USB or Bluetooth. If yours has an HS/MS switch, set it to HS.");
            ui.add_space(6.0);
            if primary(ui, "Find my adapter", free) {
                self.connect(Port::Auto);
            }
            ui.add_space(10.0);
            ui.label("Or choose it yourself");
            ui.horizontal(|ui| {
                ui.add_enabled_ui(free, |ui| {
                    let label = self.ports.iter().find(|p| p.0 == self.port).map_or("No port found".to_string(), |p| p.1.clone());
                    egui::ComboBox::from_id_source("port").selected_text(label).width(240.0).show_ui(ui, |ui| {
                        for (n, l) in self.ports.clone() {
                            ui.selectable_value(&mut self.port, n, l);
                        }
                    });
                    egui::ComboBox::from_id_source("baud").selected_text(format!("{} baud", self.baud)).width(130.0).show_ui(ui, |ui| {
                        let mut b = worker::BAUDS.to_vec();
                        b.sort();
                        for b in b {
                            ui.selectable_value(&mut self.baud, b, format!("{b} baud"));
                        }
                    });
                });
                if button(ui, "Refresh", free) {
                    self.refresh_ports();
                }
                if button(ui, "Connect", free && !self.port.is_empty()) {
                    self.connect(Port::Serial(self.port.clone(), self.baud));
                }
            });
            if self.connecting {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(self.busy.clone().unwrap_or("Connecting…".into()));
                });
            }
            if let Some(e) = &self.last_error {
                ui.add_space(6.0);
                ui.label(RichText::new(e).color(pal().bad));
            }
        });
        ui.add_space(14.0);
        card(ui, |ui| {
            title(ui, "No adapter at hand?");
            note(ui, "Open a simulated car. Everything works as with a real one, with invented data.");
            ui.add_space(6.0);
            for (m, name, text) in [
                (Model::A4B9, "A4, 2016", "Newer control units with coding and many named values (UDS)"),
                (Model::A3, "A3, 2014", "Newer control units, smaller car (UDS)"),
                (Model::A4, "A4, 2007", "Older control units with measuring blocks (KWP2000)"),
                (Model::Etron, "e-tron, 2019", "Electric car with 29-bit addresses"),
            ] {
                ui.horizontal(|ui| {
                    if button(ui, name, free) {
                        self.connect(Port::Sim(m));
                    }
                    note(ui, text);
                });
            }
        });
    }

    fn unit_list(&mut self, ui: &mut Ui) {
        let n = self.total_faults();
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let head = if self.scanning {
                    "Reading the car".to_string()
                } else if !self.scanned {
                    "Connected".into()
                } else if n == 0 {
                    "No faults stored".into()
                } else {
                    format!("{} stored", plural(n, "fault"))
                };
                heading(ui, &head);
                let sub = if self.scanned || self.scanning {
                    format!("{} answered", plural(self.units.len(), "control unit"))
                } else {
                    "Read the car to find its control units".into()
                };
                note(ui, sub);
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let idle = self.idle();
                if primary(ui, if self.scanned { "Read again" } else { "Read the car" }, idle) {
                    self.scan();
                }
                if danger(ui, "Clear all faults", idle && n > 0) {
                    self.ask = Some(Ask::ClearAll);
                }
            });
        });
        ui.add_space(6.0);
        if self.scanned && self.units.is_empty() {
            card(ui, |ui| {
                title(ui, "No control unit answered");
                note(ui, "Switch the ignition on and read again. If the adapter has an HS/MS switch, it must be on HS. Cars built before about 2004 use an older line that these adapters only partly reach: Faults, Live and Checks may still work for the engine.");
            });
            return;
        }
        ScrollArea::vertical().id_source("units").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut open = None;
            for u in &self.units {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width() - 6.0, 44.0), Sense::click());
                let p = ui.painter();
                if resp.hovered() || resp.has_focus() {
                    p.rect_filled(rect, Rounding::same(7.0), pal().card);
                }
                p.hline(rect.x_range(), rect.max.y, Stroke::new(1.0_f32, pal().border.gamma_multiply(0.7)));
                let y = rect.center().y;
                let x = |v: f32| Pos2::new(rect.min.x + v, y);
                p.text(x(10.0), Align2::LEFT_CENTER, format!("{:02X}", u.addr), mono(14.0), pal().muted);
                p.text(x(50.0), Align2::LEFT_CENTER, &u.name, strong(15.5), pal().text);
                if rect.width() > 520.0 {
                    p.text(x((rect.width() * 0.46).max(250.0)), Align2::LEFT_CENTER, &u.part, mono(13.0), pal().muted);
                }
                p.text(Pos2::new(rect.max.x - 12.0, y), Align2::RIGHT_CENTER, state_text(u), strong(14.5), state_color(u));
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, format!("{} {}", u.name, state_text(u))));
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    open = Some(u.addr);
                }
            }
            if open.is_some() {
                self.open_unit(open);
            }
        });
    }

    // ───────────── one control unit ─────────────

    fn unit_view(&mut self, ui: &mut Ui, u: &Unit) {
        ui.horizontal(|ui| {
            if icon_button(ui, Icon::Back, "All control units") {
                self.open_unit(None);
            }
            ui.add_space(4.0);
            ui.label(RichText::new(format!("{:02X}", u.addr)).font(mono(20.0)).color(pal().muted));
            heading(ui, &u.name);
        });
        ui.add_space(4.0);
        let all = [Tab::Faults, Tab::Values, Tab::Coding, Tab::Details];
        let n = u.faults.count();
        let labels = [if n > 0 { format!("Faults  {n}") } else { "Faults".into() }, "Values".into(), "Coding".into(), "Details".into()];
        if let Some(i) = tabs(ui, &labels, all.iter().position(|t| *t == self.tab).unwrap_or(0)) {
            if matches!(self.live, Some(Live::Blocks(_) | Live::Data(_) | Live::Find)) && all[i] != Tab::Values {
                self.set_live(None);
            }
            self.tab = all[i];
        }
        ScrollArea::vertical().id_source(("unit", u.addr, self.tab as u8)).auto_shrink([false, false]).show(ui, |ui| {
            ui.set_width(ui.available_width() - 6.0);
            match self.tab {
                Tab::Faults => {
                    let idle = self.idle();
                    ui.horizontal(|ui| {
                        if button(ui, "Read again", idle) {
                            self.send(Cmd::ReadFaults(u.addr));
                        }
                        if danger(ui, "Clear these faults", idle && n > 0) {
                            self.ask = Some(Ask::ClearUnit(u.addr));
                        }
                    });
                    ui.add_space(6.0);
                    let edit = fault_list(ui, &u.faults, &self.labels, &labels::part_key(u.addr, &u.part));
                    if edit.is_some() {
                        self.naming = edit;
                    }
                }
                Tab::Values => match u.proto {
                    Proto::Tp20(_) => self.block_values(ui, u),
                    Proto::Uds(_) | Proto::Node(_) => self.data_values(ui, u),
                },
                Tab::Coding => self.coding_tab(ui, u),
                Tab::Details => details(ui, u),
            }
        });
    }

    fn block_values(&mut self, ui: &mut Ui, u: &Unit) {
        let (addr, part) = (u.addr, labels::part_key(u.addr, &u.part));
        let on = self.live == Some(Live::Blocks(addr));
        let mut changed = false;
        ui.horizontal(|ui| {
            if on {
                if button(ui, "Stop", true) {
                    self.set_live(None);
                }
            } else if primary(ui, "Start reading", self.idle() && !self.groups.is_empty()) {
                self.set_live(Some(Live::Blocks(addr)));
            }
            ui.add_space(10.0);
            ui.label("Group");
            let r = ui
                .add(egui::TextEdit::singleline(&mut self.group_input).desired_width(58.0).margin(egui::Margin::symmetric(9.0, 7.0)).hint_text(hint("1–255")));
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let g = self.group_input.trim().parse::<u8>().ok().filter(|g| *g > 0 && !self.groups.contains(g));
            if (button(ui, "Add", g.is_some() && self.groups.len() < 8) || enter) && self.groups.len() < 8 {
                if let Some(g) = g {
                    self.groups.push(g);
                    self.groups.sort();
                    self.group_input.clear();
                    changed = true;
                }
            }
        });
        note(ui, "Each group holds up to four values. The pen gives a value a name, for example from the repair manual.");
        self.sample_note(ui);
        ui.add_space(6.0);
        let mut remove = None;
        let mut edit = None;
        for g in self.groups.clone() {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    title(ui, &format!("Group {g:03}"));
                    let what = labels::group(g);
                    ui.scope(|ui| {
                        // Leave room for the pen and the button after a long name.
                        ui.set_max_width(ui.available_width() - 130.0);
                        if let Some(e) = self.labels.find(&part, &what) {
                            explained(ui, e, pal().muted);
                        }
                    });
                    if pen(ui, "Name this group") {
                        edit = Some(naming(&self.labels, &part, what, format!("Group {g:03}")));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(egui::Button::new("Remove").small()).clicked() {
                            remove = Some(g);
                        }
                    });
                });
                match self.blocks.get(&g) {
                    Some(Ok(v)) => {
                        let w = (ui.available_width() - 24.0) / 4.0;
                        ui.horizontal_top(|ui| {
                            for (i, f) in v.iter().take(4).enumerate() {
                                ui.allocate_ui_with_layout(Vec2::new(w, 66.0), Layout::top_down(Align::Min), |ui| {
                                    ui.set_width(w);
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    ui.horizontal(|ui| {
                                        let what = labels::value(g, i + 1);
                                        ui.scope(|ui| {
                                            ui.set_max_width(w - 40.0);
                                            match self.labels.find(&part, &what) {
                                                Some(e) => explained(ui, e, pal().text),
                                                None => note(ui, format!("Value {}", i + 1)),
                                            }
                                        });
                                        if pen(ui, "Name this value") {
                                            edit = Some(naming(&self.labels, &part, what, format!("Group {g:03}, value {}", i + 1)));
                                        }
                                    });
                                    let (r, _) = ui.allocate_exact_size(Vec2::new(w, 40.0), Sense::hover());
                                    let p = ui.painter().with_clip_rect(r);
                                    let size = if f.text.len() > 7 { 18.0 } else { 25.0 };
                                    let t = p.text(r.left_center(), Align2::LEFT_CENTER, &f.text, display(size), pal().text);
                                    p.text(Pos2::new(t.max.x + 5.0, r.center().y + 2.0), Align2::LEFT_CENTER, f.unit, body(14.0), pal().muted);
                                });
                            }
                        });
                    }
                    Some(Err(e)) => note(ui, format!("Not available: {e}")),
                    None => note(ui, if on { "Reading…" } else { "Not read yet" }),
                }
            });
            ui.add_space(2.0);
        }
        if edit.is_some() {
            self.naming = edit;
        }
        if let Some(g) = remove {
            self.groups.retain(|x| *x != g);
            self.blocks.remove(&g);
            changed = true;
        }
        if changed && on {
            self.set_live(if self.groups.is_empty() { None } else { Some(Live::Blocks(addr)) });
        }
    }

    fn coding_tab(&mut self, ui: &mut Ui, u: &Unit) {
        let Some(now) = &u.coding else {
            title(ui, "No coding to show");
            note(
                ui,
                match u.proto {
                    Proto::Tp20(_) => {
                        "This program reads and changes the coding of newer (UDS) control units only. How the older ones store it is not publicly documented."
                    }
                    Proto::Uds(_) | Proto::Node(_) => "This control unit does not give out a coding.",
                },
            );
            return;
        };
        if self.coding.as_ref().is_none_or(|c| c.addr != u.addr || c.old != *now) {
            self.coding = Some(CodingEdit { addr: u.addr, old: now.clone(), new: now.clone(), byte: 0, login: String::new() });
        }
        let (idle, unlocked) = (self.idle(), self.unlocked);
        let part = labels::part_key(u.addr, &u.part);
        note(ui, "Choose a byte to see its eight switches. What they mean depends on the part number; the pen writes it down.");
        self.sample_note(ui);
        let Some(c) = &mut self.coding else { return };
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for i in 0..c.new.len() {
                let (r, resp) = ui.allocate_exact_size(Vec2::new(46.0, 50.0), Sense::click());
                let (on, diff) = (c.byte == i, c.new[i] != c.old[i]);
                let (fill, ink) = if on { (pal().accent, pal().on_accent) } else { (pal().card, pal().text) };
                let line = if diff { pal().warn } else { pal().border };
                ui.painter().rect(r.shrink(1.0), Rounding::same(7.0), fill, Stroke::new(if diff { 2.0_f32 } else { 1.0 }, line));
                ui.painter().text(r.center() - Vec2::new(0.0, 6.0), Align2::CENTER_CENTER, format!("{:02X}", c.new[i]), mono(15.0), ink);
                ui.painter().text(r.center() + Vec2::new(0.0, 13.0), Align2::CENTER_CENTER, i, body(12.5), ink.gamma_multiply(0.7));
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, format!("Byte {i}")));
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    c.byte = i;
                }
            }
        });
        ui.add_space(8.0);
        let i = c.byte.min(c.new.len() - 1);
        card(ui, |ui| {
            let mut row = |ui: &mut Ui, what: String, name: String, empty: &str| {
                ui.scope(|ui| {
                    ui.set_max_width(ui.available_width() - 40.0);
                    match self.labels.find(&part, &what) {
                        Some(e) => explained(ui, e, pal().text),
                        None => note(ui, empty),
                    }
                });
                if pen(ui, "Write down what this does") {
                    self.naming = Some(naming(&self.labels, &part, what, name));
                }
            };
            ui.horizontal(|ui| {
                title(ui, &format!("Byte {i}"));
                row(ui, labels::byte(i), format!("Byte {i}"), "");
            });
            ui.spacing_mut().item_spacing.y = 2.0;
            for bit in (0..8u8).rev() {
                ui.horizontal(|ui| {
                    // Where coding can only be read, the switches are not greyed out, to be readable.
                    ui.add_enabled_ui(unlocked || !CAN_CODE, |ui| {
                        let mut on = c.new[i] & (1 << bit) != 0;
                        if check(ui, &mut on, &format!("Bit {bit}")) && unlocked {
                            c.new[i] ^= 1 << bit;
                        }
                    });
                    ui.add_space(8.0);
                    row(ui, labels::bit(i, bit), format!("Byte {i}, bit {bit}"), "Not named yet");
                });
            }
        });
        ui.add_space(4.0);
        if !CAN_CODE {
            note(ui, "Coding can only be read on Android. To change it, use the program on a computer.");
            return;
        }
        if !unlocked {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                    icon(ui.painter(), r.center(), 20.0, Icon::Lock, pal().muted);
                    ui.label("Changes are locked");
                    if button(ui, "Unlock changes", true) {
                        self.ask = Some(Ask::UnlockCoding);
                    }
                });
            });
            return;
        }
        let changed = c.new != c.old;
        card(ui, |ui| {
            egui::Grid::new("coding").num_columns(2).min_row_height(22.0).spacing([18.0, 8.0]).show(ui, |ui| {
                ui.label(RichText::new("Now").color(pal().muted));
                ui.label(RichText::new(to_hex(&c.old)).font(mono(14.0)));
                ui.end_row();
                ui.label(RichText::new("New").color(pal().muted));
                ui.label(RichText::new(to_hex(&c.new)).font(mono(14.0)).color(if changed { pal().warn } else { pal().text }));
                ui.end_row();
                ui.label(RichText::new("Login code").color(pal().muted));
                ui.add(egui::TextEdit::singleline(&mut c.login).desired_width(120.0).margin(egui::Margin::symmetric(9.0, 7.0)).hint_text(hint("if required")));
                ui.end_row();
            });
            ui.add_space(4.0);
            let login_ok = c.login.trim().is_empty() || c.login.trim().parse::<u32>().is_ok();
            ui.horizontal(|ui| {
                if danger(ui, "Write to the car", idle && changed && login_ok) {
                    self.ask = Some(Ask::WriteCoding);
                }
                if button(ui, "Undo changes", changed) {
                    c.new = c.old.clone();
                }
                if !login_ok {
                    ui.label(RichText::new("The login code is a number").color(pal().bad));
                }
            });
        });
    }

    // ───────────── faults page ─────────────

    fn page_faults(&mut self, ui: &mut Ui) {
        let n = self.total_faults();
        ui.horizontal(|ui| {
            heading(
                ui,
                if !self.scanned {
                    "Faults".into()
                } else if n == 0 {
                    "No faults stored".to_string()
                } else {
                    plural(n, "fault")
                }
                .as_str(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let idle = self.idle();
                if primary(ui, "Read again", idle) {
                    self.scan();
                }
                if danger(ui, "Clear all faults", idle && n > 0) {
                    self.ask = Some(Ask::ClearAll);
                }
                ui.add(egui::TextEdit::singleline(&mut self.filter).margin(egui::Margin::symmetric(9.0, 7.0)).hint_text(hint("Search")).desired_width(170.0));
            });
        });
        ui.add_space(6.0);
        if !self.connected() {
            self.need_car(ui);
            return;
        }
        let f = self.filter.to_lowercase();
        let hit =
            |unit: &str, part: &str, x: &Fault| f.is_empty() || format!("{unit} {} {}", x.code, fault_text(&self.labels, part, x)).to_lowercase().contains(&f);
        let mut open = None;
        let mut edit = None;
        ScrollArea::vertical().id_source("allfaults").auto_shrink([false, false]).show(ui, |ui| {
            ui.set_width(ui.available_width() - 6.0);
            let failed: Vec<&str> = self.units.iter().filter(|u| matches!(u.faults, Faults::Failed(_))).map(|u| u.name.as_str()).collect();
            if !failed.is_empty() {
                ui.label(RichText::new(format!("Could not be read: {}. There may be faults that are missing here.", failed.join(", "))).color(pal().warn));
            }
            if let Faults::Failed(_) = &self.obd_faults {
                ui.label(RichText::new("The engine did not report its exhaust-related codes.").color(pal().warn));
            }
            let mut shown = 0;
            for u in &self.units {
                let Faults::Read(l) = &u.faults else { continue };
                let part = labels::part_key(u.addr, &u.part);
                let l: Vec<&Fault> = l.iter().filter(|x| hit(&u.name, &part, x)).collect();
                if l.is_empty() {
                    continue;
                }
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{:02X}", u.addr)).font(mono(14.0)).color(pal().muted));
                    let r = ui.add(egui::Label::new(RichText::new(&u.name).font(strong(16.5))).sense(Sense::click()));
                    if r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Open this control unit").clicked() {
                        open = Some(u.addr);
                    }
                });
                for x in l {
                    if fault_card(ui, x, &self.labels, &part) {
                        edit = Some(name_fault(&self.labels, &part, x));
                    }
                    shown += 1;
                }
                ui.add_space(10.0);
            }
            let lone: Vec<&Fault> = self.lone_obd().into_iter().filter(|x| hit("OBD", OBD, x)).collect();
            if !lone.is_empty() {
                title(ui, "Exhaust-related codes (OBD-II)");
                for x in lone {
                    if fault_card(ui, x, &self.labels, OBD) {
                        edit = Some(name_fault(&self.labels, OBD, x));
                    }
                    shown += 1;
                }
            }
            if shown == 0 && self.scanned {
                note(ui, if n > 0 { "Nothing matches the search." } else { "None of the control units that answered has stored a fault." });
            }
        });
        if edit.is_some() {
            self.naming = edit;
        }
        if open.is_some() {
            self.open_unit(open);
            self.page = Page::Car;
        }
    }

    fn need_car(&mut self, ui: &mut Ui) {
        card(ui, |ui| {
            title(ui, "Connect first");
            note(ui, "Connect the adapter or open a simulated car on the Car page.");
            ui.add_space(4.0);
            if button(ui, "Go to Car", true) {
                self.page = Page::Car;
            }
        });
    }

    // ───────────── live page ─────────────

    fn page_live(&mut self, ui: &mut Ui) {
        let on = self.live == Some(Live::Obd);
        ui.horizontal(|ui| {
            heading(ui, "Live values");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if on {
                    if primary(ui, "Stop", true) {
                        self.set_live(None);
                    }
                } else if primary(ui, "Start", self.idle() && !self.pids.is_empty()) {
                    self.set_live(Some(Live::Obd));
                }
                if self.recording {
                    if danger(ui, "Stop recording", true) {
                        self.recording = false;
                    }
                    ui.label(RichText::new(plural(self.rows.len(), "row")).color(pal().bad));
                } else {
                    if button(ui, "Record", on) {
                        self.rows.clear();
                        self.recording = true;
                    }
                    if !self.rows.is_empty() && button(ui, &format!("Save {}", plural(self.rows.len(), "row")), true) {
                        self.save_csv();
                    }
                }
            });
        });
        ui.add_space(6.0);
        if !self.connected() {
            self.need_car(ui);
            return;
        }
        let mut changed = false;
        let offered = self.vehicle.as_ref().map(|v| v.supported_pids.clone()).unwrap_or_default();
        egui::SidePanel::right("choose")
            .resizable(false)
            .exact_width(236.0)
            .show_separator_line(false)
            .frame(egui::Frame::none().inner_margin(egui::Margin { left: 18.0, ..Default::default() }))
            .show_inside(ui, |ui| {
                title(ui, "Shown values");
                ScrollArea::vertical().id_source("pids").auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for d in obd::PIDS.iter().filter(|d| offered.is_empty() || offered.contains(&d.pid)) {
                        let mut sel = self.pids.contains(&d.pid);
                        if check(ui, &mut sel, d.name) {
                            if sel {
                                self.pids.push(d.pid);
                            } else {
                                self.pids.retain(|p| *p != d.pid);
                            }
                            changed = true;
                        }
                    }
                });
            });
        if changed && on {
            self.set_live(if self.pids.is_empty() { None } else { Some(Live::Obd) });
        }
        let now = self.now();
        ScrollArea::vertical().id_source("values").auto_shrink([false, false]).show(ui, |ui| {
            let gap = 12.0;
            let w = ui.available_width() - 4.0;
            let cols = ((w + gap) / 270.0).floor().max(1.0);
            let cw = (w - gap * (cols - 1.0)) / cols;
            ui.spacing_mut().item_spacing = Vec2::splat(gap);
            for (r, row) in self.pids.chunks(cols as usize).enumerate() {
                ui.horizontal(|ui| {
                    for (i, pid) in row.iter().enumerate() {
                        let Some(d) = obd::pid_def(*pid) else { continue };
                        let conv = |v: f64| obd::display_value(d, v, self.imperial).0;
                        let pts: Vec<(f64, f64)> = self.history.get(pid).map(|h| h.iter().map(|q| (q.0, conv(q.1))).collect()).unwrap_or_default();
                        let unit = obd::display_value(d, 0.0, self.imperial).1;
                        let col = pal().series[(r * cols as usize + i) % 4];
                        value_card(
                            ui,
                            Vec2::new(cw, 176.0),
                            d.name,
                            self.values.get(pid).map(|v| conv(*v)),
                            unit,
                            obd::display_range(d, self.imperial),
                            &pts,
                            now,
                            col,
                        );
                    }
                });
            }
            if self.pids.is_empty() {
                note(ui, "Choose at least one value on the right.");
            }
        });
    }

    // ───────────── checks page ─────────────

    fn page_checks(&mut self, ui: &mut Ui) {
        heading(ui, "Checks");
        ui.add_space(4.0);
        if !self.connected() {
            self.need_car(ui);
            return;
        }
        ui.columns(2, |c| {
            // Columns stretch their contents; plain vertical layouts do not.
            c[0].vertical(|ui| card(ui, |ui| self.battery(ui)));
            c[1].vertical(|ui| card(ui, |ui| self.inspection(ui)));
        });
    }

    fn battery(&mut self, ui: &mut Ui) {
        title(ui, "Battery and alternator");
        note(ui, "Switch lights and radio off. Begin with the engine off, then start it and let it run for a few seconds.");
        ui.add_space(4.0);
        let on = self.live == Some(Live::Voltage);
        if on {
            if button(ui, "Stop", true) {
                self.set_live(None);
            }
        } else if primary(ui, "Begin", self.idle()) {
            self.set_live(Some(Live::Voltage));
        }
        ui.add_space(6.0);
        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 170.0), Sense::hover());
        let p = ui.painter();
        p.rect(r, Rounding::same(8.0), pal().well, Stroke::new(1.0_f32, pal().border));
        let (lo, hi) = (8.0, 16.0);
        let plot = r.shrink2(Vec2::new(12.0, 12.0));
        for v in [10.0, 12.0, 14.0] {
            let y = plot.max.y - plot.height() * ((v - lo) / (hi - lo)) as f32;
            p.hline(plot.min.x + 34.0..=plot.max.x, y, Stroke::new(1.0_f32, pal().border));
            p.text(Pos2::new(plot.min.x, y), Align2::LEFT_CENTER, format!("{v:.0} V"), body(13.0), pal().muted);
        }
        let area = Rect::from_min_max(Pos2::new(plot.min.x + 34.0, plot.min.y), plot.max);
        if let (Some(a), Some(b)) = (self.volts.first(), self.volts.last()) {
            line(p, area, &self.volts, (lo, hi), (b.0 - a.0).max(10.0), b.0, pal().series[0]);
        }
        ui.add_space(8.0);
        let t = battery_result(&self.volts);
        for (name, v, ok, good, bad) in [
            ("At rest", t.rest, t.rest.is_some_and(|v| v >= 12.4), "charged", "low, charge the battery"),
            ("While starting", t.crank, t.crank.is_some_and(|v| v >= 9.6), "fine", "drops too far, test the battery"),
            ("Engine running", t.charge, t.charge.is_some_and(|v| (13.2..=15.0).contains(&v)), "charging", "outside 13.2 to 15 V, check the alternator"),
        ] {
            ui.horizontal(|ui| {
                ui.label(RichText::new(name).color(pal().muted));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| match v {
                    Some(v) => {
                        let (c, s) = if ok { (pal().good, good) } else { (pal().bad, bad) };
                        ui.label(RichText::new(s).color(c));
                        ui.label(RichText::new(format!("{v:.1} V")).font(strong(15.5)));
                    }
                    None => {
                        ui.label(RichText::new("waiting").color(pal().muted));
                    }
                });
            });
        }
        note(ui, "A guide only: cars with smart charging can briefly show less while the engine runs.");
    }

    fn inspection(&mut self, ui: &mut Ui) {
        title(ui, "Ready for the emissions test?");
        note(ui, "The car's own exhaust self-tests should all be complete before an inspection.");
        ui.add_space(4.0);
        if primary(ui, if self.readiness.is_some() { "Read again" } else { "Read self-tests" }, self.idle()) {
            self.send(Cmd::ReadReadiness);
        }
        let Some(r) = self.readiness.as_deref().and_then(obd::decode_readiness) else { return };
        ui.add_space(8.0);
        let used: Vec<_> = r.monitors.iter().filter(|m| m.supported).collect();
        let open = used.iter().filter(|m| !m.complete).count();
        let (text, col) = if r.mil_on {
            ("The engine warning lamp is on. Fix the stored fault first.".to_string(), pal().bad)
        } else if open > 0 {
            (format!("{} not finished. Drive a while, in town and on a motorway.", plural(open, "self-test")), pal().warn)
        } else {
            ("Ready. All self-tests are complete.".into(), pal().good)
        };
        ui.label(RichText::new(text).font(strong(15.5)).color(col));
        ui.add_space(4.0);
        for m in used {
            ui.horizontal(|ui| {
                ui.label(m.name);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (t, c) = if m.complete { ("Complete", pal().good) } else { ("Not finished", pal().warn) };
                    ui.label(RichText::new(t).color(c));
                });
            });
        }
    }

    // ───────────── report, console, settings ─────────────

    fn page_report(&mut self, ui: &mut Ui) {
        heading(ui, "Diagnostic report");
        note(ui, "One page with the car, all control units and their faults, to print or send to a workshop.");
        ui.add_space(6.0);
        if !self.scanned {
            card(ui, |ui| {
                title(ui, "Nothing to report yet");
                note(ui, "Connect and read the car first.");
            });
            return;
        }
        card(ui, |ui| {
            egui::Grid::new("rep").num_columns(2).min_row_height(20.0).spacing([28.0, 8.0]).show(ui, |ui| {
                let vin = self.vehicle.as_ref().map(|v| if self.hide_vin { report::mask_vin(&v.vin) } else { v.vin.clone() }).unwrap_or_default();
                for (k, v) in [
                    ("VIN", vin),
                    ("Control units", self.units.len().to_string()),
                    ("Faults", self.total_faults().to_string()),
                    ("Not readable", self.units.iter().filter(|u| matches!(u.faults, Faults::Failed(_))).count().to_string()),
                ] {
                    ui.label(RichText::new(k).color(pal().muted));
                    ui.label(v);
                    ui.end_row();
                }
            });
            ui.add_space(6.0);
            ui.label("Note");
            ui.add(
                egui::TextEdit::multiline(&mut self.note)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::symmetric(9.0, 7.0))
                    .hint_text(hint("Mileage, symptoms, work done")),
            );
            check(ui, &mut self.hide_vin, "Hide the last part of the VIN");
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if primary(ui, "Save report", !self.scanning) {
                    self.save_report();
                }
                if let Some(p) = self.report_path.clone().filter(|_| !cfg!(target_os = "android")) {
                    if button(ui, "Open in browser", true) {
                        // Goes through the system's own "open" so any path is safe.
                        ui.ctx().open_url(egui::OpenUrl::new_tab(format!("file:///{}", p.display().to_string().replace('\\', "/").replace(' ', "%20"))));
                    }
                }
            });
        });
    }

    fn page_console(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            heading(ui, "Console");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, "Save log", !self.log.is_empty()) {
                    let s = self.log.iter().map(|l| format!("{:>9.3}  {:?}  {}\r\n", l.t, l.kind, l.text)).collect();
                    self.save("log", "txt", s);
                }
                if button(ui, "Clear", true) {
                    self.log.clear();
                }
                check(ui, &mut self.show_traffic, "Show adapter traffic");
            });
        });
        note(ui, "Everything sent and received. The log contains the VIN, so remove it before sharing.");
        ui.add_space(4.0);
        let h = ui.available_height() - 52.0;
        egui::Frame::none()
            .fill(pal().well)
            .rounding(Rounding::same(8.0))
            .stroke(Stroke::new(1.0_f32, pal().border))
            .inner_margin(egui::Margin::same(12.0))
            .show(ui, |ui| {
                ui.spacing_mut().interact_size.y = 0.0;
                ui.spacing_mut().item_spacing.y = 5.0;
                let lines: Vec<&LogLine> = self.log.iter().filter(|l| self.show_traffic || !matches!(l.kind, LogKind::Tx | LogKind::Rx)).collect();
                ScrollArea::both().id_source("log").stick_to_bottom(true).auto_shrink([false, false]).max_height(h - 24.0).show_rows(
                    ui,
                    16.0,
                    lines.len(),
                    |ui, range| {
                        for l in &lines[range] {
                            let mark = match l.kind {
                                LogKind::Tx => ">",
                                LogKind::Rx => "<",
                                _ => "-",
                            };
                            ui.horizontal(|ui| {
                                ui.add(egui::Label::new(RichText::new(format!("{:>8.2}", l.t)).font(mono(12.5)).color(pal().muted)).wrap(false));
                                ui.add(egui::Label::new(RichText::new(format!("{mark} {}", l.text)).font(mono(13.0)).color(log_color(l.kind))).wrap(false));
                            });
                        }
                    },
                );
            });
        ui.horizontal(|ui| {
            let on = self.idle();
            let w = ui.available_width() - 80.0;
            let r = ui.add_enabled(
                on,
                egui::TextEdit::singleline(&mut self.input)
                    .font(egui::TextStyle::Monospace)
                    .margin(egui::Margin::symmetric(9.0, 7.0))
                    .hint_text(hint("Command for the adapter, for example ATRV"))
                    .desired_width(w),
            );
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let has = !self.input.trim().is_empty();
            if (primary(ui, "Send", on && has) || enter) && has && on {
                let line = std::mem::take(&mut self.input);
                self.send(Cmd::Raw(line));
                r.request_focus();
            }
        });
    }

    fn page_settings(&mut self, ui: &mut Ui) {
        heading(ui, "Settings");
        ui.add_space(4.0);
        card(ui, |ui| {
            title(ui, "Units");
            check(ui, &mut self.imperial, "Imperial units (°F, mph, psi) instead of metric");
        });
        ui.add_space(6.0);
        card(ui, |ui| {
            title(ui, "Connection");
            check(ui, &mut self.auto_scan, "Read all control units after connecting");
        });
        ui.add_space(6.0);
        card(ui, |ui| {
            title(ui, "Changing the car");
            if !CAN_CODE {
                note(ui, "Coding can only be read on Android. To change it, use the program on a computer.");
                return;
            }
            note(ui, "Coding changes how a control unit behaves. Before every change the old coding is saved in Documents, folder OpenAudi Scan. The lock closes again when the program ends.");
            let mut on = self.unlocked;
            if check(ui, &mut on, "Allow coding changes") {
                if on {
                    self.ask = Some(Ask::UnlockCoding);
                } else {
                    self.unlocked = false;
                }
            }
        });
        ui.add_space(6.0);
        self.explanations_card(ui);
        ui.add_space(6.0);
        card(ui, |ui| {
            title(ui, "About");
            ui.label(concat!("OpenAudi Scan ", env!("CARGO_PKG_VERSION"), ", open source under the MIT or Apache 2.0 licence."));
            note(ui, "An independent project, not connected to or approved by Audi AG. The name is used only to say which cars it is for. Use at your own risk, and never while driving.");
            note(ui, crate::signals::CREDIT);
            note(ui, "Fault code titles: OBDex (CC0). Fonts: Barlow and B612 Mono (SIL Open Font License).");
        });
    }

    // ───────────── dialogs ─────────────

    fn dialog(&mut self, ctx: &egui::Context) {
        let Some(ask) = self.ask else { return };
        let (head, text, yes) = match ask {
            Ask::ClearAll => (
                "Clear all faults?",
                "This empties the fault memory of every control unit and restarts the exhaust self-tests. A fault whose cause is still there comes back. Save a report first if you want to keep the list.",
                "Clear all faults",
            ),
            Ask::ClearUnit(_) => ("Clear these faults?", "A fault whose cause is still there comes back.", "Clear faults"),
            Ask::WriteCoding => (
                "Write the new coding?",
                "Ignition on, engine off, and the battery charged. The old coding is saved first. A wrong value can switch functions off until the old one is written back.",
                "Write to the car",
            ),
            Ask::UnlockCoding => (
                "Allow coding changes?",
                "Only change bytes whose meaning you know for exactly this part number. Be extra careful with brakes, airbags and steering. This part of the program has not been tested on a real car yet.",
                "Allow changes",
            ),
        };
        shade(ctx);
        let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        egui::Area::new(egui::Id::new("confirm")).order(egui::Order::Foreground).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            dialog_frame().show(ui, |ui| {
                ui.set_width(430.0);
                ui.add_space(6.0);
                ui.label(RichText::new(head).font(display(22.0)));
                ui.label(text);
                if let (Ask::WriteCoding, Some(c)) = (ask, &self.coding) {
                    ui.add_space(4.0);
                    ui.label(RichText::new(format!("{}\n{}", to_hex(&c.old), to_hex(&c.new))).font(mono(13.0)).color(pal().warn));
                    let part = self.unit(c.addr).map(|u| labels::part_key(c.addr, &u.part)).unwrap_or_default();
                    let list = coding_changes(&self.labels, &part, &c.old, &c.new);
                    list.iter().take(10).for_each(|l| {
                        ui.label(l);
                    });
                    if list.len() > 10 {
                        note(ui, format!("and {} more", list.len() - 10));
                    }
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if danger(ui, yes, true) {
                        close = true;
                        match ask {
                            Ask::ClearAll => self.send(Cmd::ClearFaults(None)),
                            Ask::ClearUnit(a) => self.send(Cmd::ClearFaults(Some(a))),
                            Ask::UnlockCoding => self.unlocked = true,
                            Ask::WriteCoding => {
                                if let Some(c) = &self.coding {
                                    self.send(Cmd::WriteCoding {
                                        addr: c.addr,
                                        old: c.old.clone(),
                                        new: c.new.clone(),
                                        login: c.login.trim().parse().ok(),
                                        backup: Self::folder().join("coding-backups.txt"),
                                    });
                                }
                            }
                        }
                    }
                    if button(ui, "Cancel", true) {
                        close = true;
                    }
                });
                ui.add_space(4.0);
            })
        });
        if close {
            self.ask = None;
        }
    }

    fn draw_toast(&mut self, ctx: &egui::Context) {
        let Some((t, at, c)) = self.toast.clone() else { return };
        // Longer messages stay longer.
        if at.elapsed().as_secs_f32() > 3.0 + t.len() as f32 * 0.04 {
            self.toast = None;
            return;
        }
        egui::Area::new(egui::Id::new("toast")).order(egui::Order::Foreground).anchor(Align2::RIGHT_BOTTOM, [-24.0, -48.0]).show(ctx, |ui| {
            egui::Frame::none()
                .fill(pal().card)
                .rounding(Rounding::same(8.0))
                .stroke(Stroke::new(1.0_f32, c))
                .inner_margin(egui::Margin::symmetric(16.0, 11.0))
                .show(ui, |ui| {
                    ui.set_max_width(420.0);
                    ui.label(t);
                });
        });
        ctx.request_repaint_after(Duration::from_millis(200));
    }

    fn screenshot_step(&mut self, ctx: &egui::Context) {
        let Some((path, frames)) = self.shot.as_mut() else { return };
        *frames += 1;
        ctx.request_repaint();
        // With --demo, wait until the simulated car is read and live values have run for a while.
        let settle = match self.demo.as_deref() {
            Some("live" | "checks") => 12.0,
            // The search for values comes first.
            Some("values" | "found") => 25.0,
            _ => 1.0,
        };
        let ready = self.demo.is_none() || self.demo_ready.is_some_and(|t| t.elapsed().as_secs_f32() > settle);
        if *frames >= 120 && ready && *frames < 1_000_000 {
            *frames = 1_000_000;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
        }
        let image = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = image {
            let raw: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Err(e) = image::save_buffer(&*path, &raw, img.size[0] as u32, img.size[1] as u32, image::ColorType::Rgba8) {
                eprintln!("screenshot failed: {e}");
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if *frames > 1_000_600 {
            eprintln!("screenshot never arrived");
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

// ───────────── parts without state ─────────────

fn spaced(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" ")
}

fn log_color(k: LogKind) -> Color32 {
    match k {
        LogKind::Tx | LogKind::Info => pal().text,
        LogKind::Rx => pal().muted,
        LogKind::Good => pal().good,
        LogKind::Warn => pal().warn,
        LogKind::Error => pal().bad,
    }
}

/// Returns whether the pen was clicked.
fn fault_card(ui: &mut Ui, f: &Fault, labels: &Labels, part: &str) -> bool {
    card(ui, |ui| {
        let mut edit = false;
        ui.spacing_mut().item_spacing.y = 5.0;
        // Rows are as high as the text, so that the pen lines up with it.
        ui.spacing_mut().interact_size.y = 18.0;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&f.code).font(mono(15.0)).color(if f.active { pal().bad } else { pal().text })).on_hover_text(format!("Raw {}", f.raw));
            ui.label(RichText::new(fault_text(labels, part, f)).font(strong(15.0)));
            edit = pen(ui, "Write what this fault means");
        });
        if !f.notes.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for n in &f.notes {
                    let hot = matches!(n.as_str(), "Warning lamp on" | "Failed now" | "Present now");
                    chip(ui, n, if hot { pal().bad } else { pal().muted });
                }
            });
        }
        edit
    })
}

/// Returns the note to write when a pen was clicked.
fn fault_list(ui: &mut Ui, f: &Faults, labels: &Labels, part: &str) -> Option<Naming> {
    let mut edit = None;
    match f {
        Faults::Read(l) if l.is_empty() => {
            ui.label(RichText::new("No faults stored").font(strong(16.0)).color(pal().good));
        }
        Faults::Read(l) => {
            for x in l {
                if fault_card(ui, x, labels, part) {
                    edit = Some(name_fault(labels, part, x));
                }
            }
        }
        Faults::Failed(e) => {
            ui.label(RichText::new(format!("The faults could not be read: {e}")).color(pal().warn));
        }
        Faults::NotRead => note(ui, "Not read yet"),
    }
    edit
}

fn details(ui: &mut Ui, u: &Unit) {
    card(ui, |ui| {
        egui::Grid::new("det").num_columns(2).min_row_height(20.0).spacing([28.0, 10.0]).show(ui, |ui| {
            let ids = match (u.proto, u.proto.uds_ids()) {
                (_, Some((tx, rx))) => format!("{tx:03X} / {rx:03X}"),
                (Proto::Tp20(a), _) => format!("TP 2.0 address {a:02X}"),
                _ => String::new(),
            };
            for (k, v) in [
                ("Name in the unit", u.system.clone()),
                ("Part number", u.part.clone()),
                ("Software", u.software.clone()),
                ("Coding", u.coding.as_deref().map(to_hex).unwrap_or_default()),
                ("Protocol", u.proto.label().to_string()),
                ("Bus address", ids),
            ] {
                ui.label(RichText::new(k).color(pal().muted));
                ui.label(RichText::new(if v.is_empty() { "–".into() } else { v }).font(mono(14.0)));
                ui.end_row();
            }
        });
    });
}

#[derive(Default)]
struct Battery {
    rest: Option<f64>,
    crank: Option<f64>,
    charge: Option<f64>,
}

/// Splits a voltage recording into rest, starting and charging.
fn battery_result(v: &[(f64, f64)]) -> Battery {
    let mut b = Battery::default();
    let (Some(first), Some(last)) = (v.first(), v.last()) else { return b };
    let mean = |s: &[(f64, f64)]| s.iter().map(|x| x.1).sum::<f64>() / s.len().max(1) as f64;
    let begin: Vec<_> = v.iter().copied().filter(|x| x.0 - first.0 <= 1.0).collect();
    let rest = mean(&begin);
    // A battery at rest never shows more than 13 V, so the engine was already running.
    if rest < 13.0 {
        b.rest = Some(rest);
        let low = v.iter().map(|x| x.1).fold(f64::MAX, f64::min);
        if rest - low > 0.7 {
            b.crank = Some(low);
        }
    }
    let end: Vec<_> = v.iter().copied().filter(|x| last.0 - x.0 <= 2.0).collect();
    let charge = mean(&end);
    // Judge the alternator only after the engine was started, or when it was running from the beginning.
    if last.0 - first.0 >= 3.0 && (b.rest.is_none() || (b.crank.is_some() && charge > rest - 0.2 && last.0 - first.0 >= 5.0)) {
        b.charge = Some(charge);
    }
    b
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_events();
        self.dropped(ctx);
        if self.live.is_some() || self.busy.is_some() || self.connecting {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        let bar = |x: f32, y: f32| egui::Frame::none().fill(pal().bg).inner_margin(egui::Margin::symmetric(x, y));
        egui::SidePanel::left("rail").exact_width(92.0).resizable(false).frame(bar(8.0, 0.0)).show(ctx, |ui| self.rail(ui));
        egui::TopBottomPanel::top("head").exact_height(64.0).frame(bar(24.0, 0.0)).show(ctx, |ui| self.header(ui));
        egui::TopBottomPanel::bottom("status").exact_height(32.0).frame(bar(24.0, 0.0)).show(ctx, |ui| self.status(ui));
        egui::CentralPanel::default().frame(egui::Frame::none().fill(pal().panel).inner_margin(egui::Margin::symmetric(24.0, 20.0))).show(ctx, |ui| match self
            .page
        {
            Page::Car => self.page_car(ui),
            Page::Faults => self.page_faults(ui),
            Page::Live => self.page_live(ui),
            Page::Console => self.page_console(ui),
            other => {
                ScrollArea::vertical().id_source("page").auto_shrink([false, false]).show(ui, |ui| {
                    ui.set_width((ui.available_width() - 6.0).min(if other == Page::Checks { 1400.0 } else { 820.0 }));
                    match other {
                        Page::Checks => self.page_checks(ui),
                        Page::Report => self.page_report(ui),
                        _ => self.page_settings(ui),
                    }
                });
            }
        });
        self.dialog(ctx);
        self.naming_dialog(ctx);
        self.draw_toast(ctx);
        self.screenshot_step(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_phases() {
        let at = |t: f64| {
            if t < 4.0 {
                12.6
            } else if t < 4.8 {
                10.3
            } else {
                14.2
            }
        };
        let v: Vec<(f64, f64)> = (0..100).map(|i| (i as f64 * 0.1, at(i as f64 * 0.1))).collect();
        let b = battery_result(&v);
        assert!((b.rest.unwrap() - 12.6).abs() < 0.01 && (b.crank.unwrap() - 10.3).abs() < 0.01 && (b.charge.unwrap() - 14.2).abs() < 0.01);
        // Engine still off: nothing to say about starting or charging.
        let b = battery_result(&v[..35]);
        assert!(b.rest.is_some() && b.crank.is_none() && b.charge.is_none());
        // Engine already running.
        let b = battery_result(&v[50..]);
        assert!(b.rest.is_none() && b.charge.is_some());
    }

    #[test]
    fn hex_input() {
        assert_eq!(crate::elm::hex_bytes("01 ff"), Some(vec![1, 255]));
        assert_eq!(spaced(&[1, 255]), "01 FF");
    }
}
