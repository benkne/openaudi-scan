//! Background worker: owns the adapter, runs one job at a time and reports to
//! the window through events, so the window stays responsive while the car is slow.

use crate::audi::{self, Reading};
use crate::elm::{self, Elm, Link, SerialLink};
use crate::obd;
use crate::sim::{Model, SimLink};
use crate::tp20::{Channel, KEEP_ALIVE};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, PartialEq)]
pub enum Port {
    Sim(Model),
    /// Try every serial port and speed until an ELM327 answers.
    Auto,
    Serial(String, u32),
}

pub enum Cmd {
    Connect(Port),
    Disconnect,
    /// Find all control units, identify them and read their faults.
    Scan,
    ReadFaults(u8),
    /// One unit, or the whole car.
    ClearFaults(Option<u8>),
    ReadReadiness,
    LiveObd(Vec<u8>),
    LiveBlocks(u8, Vec<u8>),
    LiveVoltage,
    StopLive,
    /// One value by number, with the session it may need.
    ReadData(u8, u16, Option<u8>),
    /// Try many numbers and report those that are answered.
    FindData(u8, Vec<Ask>),
    /// Read these numbers over and over.
    LiveData(u8, Vec<Ask>),
    WriteCoding {
        addr: u8,
        old: Vec<u8>,
        new: Vec<u8>,
        login: Option<u32>,
        backup: PathBuf,
    },
    Raw(String),
}

/// A data number and the diagnostic session it may need.
pub type Ask = (u16, Option<u8>);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LogKind {
    Tx,
    Rx,
    Info,
    Good,
    Warn,
    Error,
}

#[derive(Clone, Debug, Default)]
pub struct AdapterInfo {
    pub port: String,
    pub version: String,
    pub voltage: String,
    pub protocol: String,
    pub ping_ms: f64,
    pub rating: String,
}

#[derive(Clone, Debug, Default)]
pub struct VehicleInfo {
    pub vin: String,
    pub maker: String,
    pub model: Option<String>,
    pub year: Option<u32>,
    pub supported_pids: Vec<u8>,
}

/// How a control unit is reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proto {
    Uds(u16),
    /// UDS with 29-bit addresses, by node number.
    Node(u8),
    Tp20(u8),
}

impl Proto {
    pub fn label(self) -> &'static str {
        match self {
            Proto::Uds(_) => "UDS",
            Proto::Node(_) => "UDS (29 bit)",
            Proto::Tp20(_) => "KWP2000 (TP 2.0)",
        }
    }

    /// Request and reply address, for units that speak UDS.
    pub fn uds_ids(self) -> Option<(u32, u32)> {
        match self {
            Proto::Uds(tx) => Some((tx as u32, audi::uds_reply(tx) as u32)),
            Proto::Node(n) => Some(audi::node_ids(n)),
            Proto::Tp20(_) => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Fault {
    pub code: String,
    pub text: String,
    pub notes: Vec<String>,
    /// Present now, or confirmed with the lamp on.
    pub active: bool,
    pub raw: String,
}

#[derive(Clone, Debug)]
pub enum Faults {
    NotRead,
    Read(Vec<Fault>),
    Failed(String),
}

impl Faults {
    pub fn count(&self) -> usize {
        match self {
            Faults::Read(f) => f.len(),
            _ => 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Unit {
    pub addr: u8,
    pub name: String,
    pub proto: Proto,
    pub system: String,
    pub part: String,
    pub software: String,
    pub coding: Option<Vec<u8>>,
    pub faults: Faults,
}

pub enum Event {
    Log(LogKind, String),
    Busy(Option<String>),
    Progress(f32),
    Connected(AdapterInfo),
    Disconnected(Option<String>),
    Vehicle(VehicleInfo),
    ScanStarted,
    /// A unit was found or changed.
    Unit(Unit),
    ScanDone,
    ObdFaults(Faults),
    Cleared(usize, Vec<String>),
    Readiness(Vec<u8>),
    LiveObd(Vec<(u8, f64)>, f64),
    LiveBlock(u8, u8, Result<Vec<Reading>, String>),
    Voltage(f64),
    LiveStopped,
    Data(u8, u16, Result<Vec<u8>, String>),
    /// Numbers tried so far, of how many, and how many were answered.
    Finding(u8, usize, usize, usize),
    /// One round of live values by number, and rounds per second.
    LiveData(u8, Vec<(u16, Vec<u8>)>, f64),
    CodingDone(Result<String, String>),
}

enum Live {
    Obd(Vec<u8>),
    Blocks(u8, Vec<u8>),
    Voltage,
    Find { addr: u8, list: Vec<Ask>, next: usize, found: usize },
    Data(u8, Vec<Ask>),
}

type Wake = std::sync::Arc<dyn Fn() + Send + Sync>;

pub fn spawn(rx: Receiver<Cmd>, tx: Sender<Event>, wake: Wake) {
    std::thread::spawn(move || {
        Worker { elm: None, tx, wake, units: Vec::new(), channel: None, session: None, multi_pid: true }.run(rx);
    });
}

struct Worker {
    elm: Option<Elm>,
    tx: Sender<Event>,
    wake: Wake,
    units: Vec<Unit>,
    /// The open TP 2.0 channel and the workshop address it belongs to.
    channel: Option<(u8, Channel)>,
    /// The unit that was put into another diagnostic session, which one, and when it last answered.
    session: Option<(u8, u8, Instant)>,
    multi_pid: bool,
}

const T_AT: Duration = Duration::from_millis(2000);
/// The adapter's own protocol search; a command sent too early would abort it.
const T_SEARCH: Duration = Duration::from_millis(15000);
/// Speeds tried by the automatic search, most common for cheap adapters first.
pub const BAUDS: &[u32] = &[38_400, 115_200, 9_600, 57_600, 19_200, 500_000, 230_400, 1_000_000, 2_000_000];

impl Worker {
    fn emit(&self, e: Event) {
        let _ = self.tx.send(e);
        (self.wake)();
    }
    fn log(&self, k: LogKind, s: impl Into<String>) {
        self.emit(Event::Log(k, s.into()));
    }
    fn busy(&self, s: impl Into<String>) {
        self.emit(Event::Busy(Some(s.into())));
    }
    fn elm(&mut self) -> Result<&mut Elm, String> {
        self.elm.as_mut().ok_or_else(|| "Not connected".to_string())
    }

    fn run(&mut self, rx: Receiver<Cmd>) {
        let mut live: Option<Live> = None;
        let mut fails = 0;
        let (mut samples, mut window, mut rate) = (0u32, Instant::now(), 0.0);
        loop {
            // An open channel needs its test on time.
            let wait = Duration::from_millis(match (&live, &self.channel) {
                (Some(_), _) => 0,
                (None, Some(_)) => 50,
                (None, None) => 300,
            });
            let cmd = match rx.recv_timeout(wait) {
                Ok(c) => Some(c),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => {
                    self.close_channel();
                    return;
                }
            };
            let start = match cmd {
                Some(Cmd::LiveObd(p)) => Some(Live::Obd(p)),
                Some(Cmd::LiveBlocks(a, g)) => Some(Live::Blocks(a, g)),
                Some(Cmd::LiveVoltage) => Some(Live::Voltage),
                Some(Cmd::FindData(addr, list)) => Some(Live::Find { addr, list, next: 0, found: 0 }),
                Some(Cmd::LiveData(a, l)) => Some(Live::Data(a, l)),
                Some(other) => {
                    if live.take().is_some() {
                        self.emit(Event::LiveStopped);
                    }
                    self.quiet(false);
                    self.end_session();
                    self.handle(other);
                    self.emit(Event::Busy(None));
                    continue;
                }
                None => None,
            };
            if let Some(l) = start {
                if self.elm.is_some() {
                    self.quiet(false);
                    self.end_session();
                    live = Some(l);
                    (samples, window, fails) = (0, Instant::now(), 0);
                }
                continue;
            }
            let Some(l) = &mut live else {
                self.keep_alive();
                continue;
            };
            let mut tick = || {
                samples += 1;
                let el = window.elapsed().as_secs_f64();
                if el >= 1.0 {
                    rate = samples as f64 / el;
                    (samples, window) = (0, Instant::now());
                }
                rate
            };
            let mut finished = false;
            let res = match l {
                Live::Obd(p) => self.poll_obd(p).map(|v| self.emit(Event::LiveObd(v, tick()))),
                Live::Blocks(a, g) => self.poll_blocks(*a, g),
                Live::Voltage => self.poll_voltage(),
                Live::Data(a, list) => self.poll_data(*a, list).map(|v| self.emit(Event::LiveData(*a, v, tick()))),
                Live::Find { addr, list, next, found } => {
                    let r = match list.get(*next) {
                        Some(ask) => self.try_data(*addr, *ask).map(|hit| *found += hit as usize),
                        None => Ok(()),
                    };
                    // A number that got no answer at all is asked once more, then skipped.
                    if r.is_ok() || fails > 0 && fails < 4 {
                        *next += 1;
                    }
                    self.emit(Event::Finding(*addr, (*next).min(list.len()), list.len(), *found));
                    finished = *next >= list.len();
                    r
                }
            };
            // The first round is logged in full, the rest would flood the log.
            self.quiet(true);
            match res {
                Ok(()) => fails = 0,
                Err(e) => {
                    fails += 1;
                    self.log(LogKind::Warn, format!("Live values: {e}"));
                    if fails >= 5 || self.elm.is_none() {
                        live = None;
                        self.quiet(false);
                        self.end_session();
                        self.emit(Event::LiveStopped);
                        self.log(LogKind::Error, "Live values stopped after five failed readings");
                    } else {
                        std::thread::sleep(Duration::from_millis(250));
                    }
                }
            }
            if finished && live.take().is_some() {
                self.quiet(false);
                self.end_session();
                self.emit(Event::LiveStopped);
            }
        }
    }

    fn quiet(&mut self, q: bool) {
        if let Some(e) = &mut self.elm {
            e.quiet = q;
        }
    }

    fn handle(&mut self, c: Cmd) {
        if self.elm.is_none() && !matches!(c, Cmd::Connect(_) | Cmd::Disconnect | Cmd::StopLive) {
            self.log(LogKind::Warn, "Not connected. Connect to an adapter first");
            return;
        }
        match c {
            Cmd::Connect(p) => {
                if let Err(e) = self.connect(p) {
                    self.log(LogKind::Error, e.clone());
                    self.disconnect(Some(e));
                }
            }
            Cmd::Disconnect => self.disconnect(None),
            Cmd::Scan => self.scan(),
            Cmd::ReadFaults(a) => {
                if let Some(u) = self.unit(a) {
                    self.busy(format!("Reading faults of {}…", u.name));
                    self.read_faults(a);
                }
            }
            Cmd::ClearFaults(a) => self.clear_faults(a),
            Cmd::ReadReadiness => {
                self.busy("Reading the exhaust self-tests…");
                let r = self.elm().and_then(|e| e.obd("0101"));
                match r.ok().and_then(|m| m.into_iter().find(|m| m.len() >= 6 && m[..2] == [0x41, 0x01])) {
                    Some(m) => self.emit(Event::Readiness(m[2..6].to_vec())),
                    None => self.log(LogKind::Error, "The engine did not report its self-tests"),
                }
            }
            Cmd::ReadData(a, id, session) => {
                let r = self.read_data(a, (id, session));
                self.emit(Event::Data(a, id, r));
            }
            Cmd::WriteCoding { addr, old, new, login, backup } => {
                self.busy("Writing the coding…");
                let r = self.write_coding(addr, &old, &new, login, &backup);
                match &r {
                    Ok(s) => self.log(LogKind::Good, s.clone()),
                    Err(e) => self.log(LogKind::Error, format!("Coding: {e}")),
                }
                self.emit(Event::CodingDone(r));
            }
            Cmd::Raw(s) => {
                self.close_channel();
                if let Ok(e) = self.elm() {
                    // The answer appears in the log like all other traffic.
                    let r = e.cmd(s.trim(), Duration::from_secs(5));
                    // A raw command may change the adapter behind our back.
                    e.forget();
                    if let Err(why) = r {
                        self.log(LogKind::Error, why);
                    }
                }
            }
            Cmd::LiveObd(_) | Cmd::LiveBlocks(..) | Cmd::LiveVoltage | Cmd::LiveData(..) | Cmd::FindData(..) | Cmd::StopLive => {}
        }
    }

    fn disconnect(&mut self, why: Option<String>) {
        self.close_channel();
        if let Some(mut e) = self.elm.take() {
            // Let the adapter release the car's bus.
            let _ = e.at("ATPC");
            self.log(LogKind::Info, "Disconnected");
        }
        self.units.clear();
        self.emit(Event::Disconnected(why));
    }

    // ───────────── connecting ─────────────

    fn make(&self, link: Box<dyn Link>) -> Elm {
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        Elm::new(
            link,
            Box::new(move |out, text| {
                let one = text.split(['\r', '\n']).map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" | ");
                let _ = tx.send(Event::Log(if out { LogKind::Tx } else { LogKind::Rx }, one));
                wake();
            }),
        )
    }

    /// Asks every serial port at every usual speed for an ELM327.
    fn find_adapter(&self) -> Result<(String, u32), String> {
        let ports = serialport::available_ports().unwrap_or_default();
        // USB and Bluetooth first; built-in ports are rarely an adapter.
        let mut names: Vec<(u8, String)> = ports
            .into_iter()
            .map(|p| {
                let rank = match p.port_type {
                    serialport::SerialPortType::UsbPort(_) => 0,
                    serialport::SerialPortType::BluetoothPort => 1,
                    _ => 2,
                };
                (rank, p.port_name)
            })
            .collect();
        names.sort();
        if names.is_empty() {
            return Err("No serial port found. Plug the adapter into the computer, or pair it by Bluetooth, and try again.".into());
        }
        let total = names.len() * BAUDS.len();
        for (i, (_, name)) in names.iter().enumerate() {
            for (j, baud) in BAUDS.iter().enumerate() {
                self.busy(format!("Looking for the adapter on {name} at {baud} baud…"));
                self.emit(Event::Progress((i * BAUDS.len() + j) as f32 / total as f32));
                let mut link = match SerialLink::open(name, *baud) {
                    Ok(l) => l,
                    Err(e) => {
                        self.log(LogKind::Info, e);
                        break;
                    }
                };
                // An empty line first ends whatever half command is in the adapter's buffer.
                let _ = link.send("", Duration::from_millis(150));
                if let Ok(t) = link.send("ATI", Duration::from_millis(500)) {
                    let up = t.to_ascii_uppercase();
                    if up.contains("ELM") || up.contains("STN") || up.contains("OBD") {
                        self.log(LogKind::Good, format!("Adapter found on {name} at {baud} baud"));
                        return Ok((name.clone(), *baud));
                    }
                }
            }
        }
        Err("No adapter answered. Is it plugged into the car? Many cheap adapters get their power from the car's socket.".into())
    }

    fn connect(&mut self, port: Port) -> Result<(), String> {
        self.close_channel();
        self.elm = None;
        self.session = None;
        self.units.clear();
        self.multi_pid = true;
        let (name, link): (String, Box<dyn Link>) = match port {
            Port::Sim(m) => (m.title().into(), Box::new(SimLink::new(m))),
            Port::Auto => {
                let (p, b) = self.find_adapter()?;
                (p.clone(), Box::new(SerialLink::open(&p, b)?))
            }
            Port::Serial(p, b) => (p.clone(), Box::new(SerialLink::open(&p, b)?)),
        };
        self.busy(format!("Connecting to {name}…"));
        let mut e = self.make(link);
        let is_elm = |t: &str| ["ELM", "STN", "OBD"].iter().any(|w| t.to_ascii_uppercase().contains(w));
        let mut hello = e.cmd("ATZ", Duration::from_millis(3000)).unwrap_or_default();
        if !is_elm(&hello) {
            // Some clones answer the reset slowly; give it one more try.
            std::thread::sleep(Duration::from_millis(500));
            hello = e.cmd("ATZ", Duration::from_millis(3000))?;
            if !is_elm(&hello) {
                return Err("Something answered on this port, but it is not an ELM327 adapter. Check the port and the speed.".into());
            }
        }
        for c in ["ATE0", "ATL0", "ATS1", "ATH0", "ATAL"] {
            e.at(c)?;
        }
        let first_line = |s: String| s.lines().next().unwrap_or("").trim().to_string();
        let version = first_line(e.cmd("ATI", T_AT)?);
        let mut ping = f64::MAX;
        let mut voltage = String::new();
        for _ in 0..5 {
            let t = Instant::now();
            voltage = first_line(e.cmd("ATRV", T_AT)?);
            ping = ping.min(t.elapsed().as_secs_f64() * 1000.0);
        }

        self.busy("Talking to the car…");
        let mut first = e.obd("0100");
        if let Err(why) = &first {
            self.log(LogKind::Info, format!("No answer on CAN 500 ({why}), letting the adapter search"));
            for c in ["ATD", "ATE0", "ATL0", "ATS1", "ATH0", "ATSP0"] {
                e.at(c)?;
            }
            e.forget();
            first = e.cmd("0100", T_SEARCH).and_then(|t| elm::parse_messages(&t));
            if first.is_ok() {
                let code = e.cmd("ATDPN", T_AT)?;
                e.use_found_protocol(&code);
            } else {
                // Leave search mode, or every later request would start a new search.
                e.at("ATSP6")?;
            }
        }
        let ok = first.is_ok();
        let protocol = if ok { elm::protocol_name(&e.cmd("ATDPN", T_AT)?).to_string() } else { "No answer from the engine".into() };
        let info = AdapterInfo { port: name, version, voltage, protocol, ping_ms: ping, rating: elm::ping_rating(ping).into() };
        self.log(LogKind::Good, format!("Adapter ready: {} ({:.0} ms, {})", info.version, info.ping_ms, info.rating));
        if !ok {
            self.log(
                LogKind::Warn,
                "The engine did not answer. Is the ignition on? If the adapter has an HS/MS switch, set it to HS: Audi's diagnostic bus is on those pins",
            );
        }
        self.elm = Some(e);
        self.emit(Event::Connected(info));

        let mut v = VehicleInfo::default();
        if let Ok(m) = first {
            v.supported_pids = bitmap(&m, 0);
            for base in [0x20u8, 0x40] {
                if v.supported_pids.contains(&base) {
                    if let Ok(m) = self.elm()?.obd(&format!("01{base:02X}")) {
                        v.supported_pids.extend(bitmap(&m, base));
                    }
                }
            }
            if let Ok(m) = self.elm()?.obd("0902") {
                v.vin = m.iter().find(|m| m.len() > 3 && m[0] == 0x49).map(|m| vin_text(&m[3..])).unwrap_or_default();
            }
        }
        if v.vin.len() != 17 && !self.elm()?.kline {
            // Some cars only tell the VIN through the gateway or the cluster.
            for tx in [0x7E0, 0x710, 0x714] {
                if let Ok(a) = self.elm()?.uds(tx, audi::uds_reply(tx as u16) as u32, &[0x22, 0xF1, 0x90]) {
                    if a.first() == Some(&0x62) && a.len() > 3 {
                        v.vin = vin_text(&a[3..]);
                        break;
                    }
                }
            }
        }
        v.maker = audi::vin_maker(&v.vin).into();
        v.model = audi::vin_model(&v.vin).filter(|_| v.maker == "Audi").map(Into::into);
        v.year = obd::vin_model_year(&v.vin);
        if !v.vin.is_empty() || ok {
            self.emit(Event::Vehicle(v));
        }
        Ok(())
    }

    // ───────────── talking to control units ─────────────

    fn unit(&self, addr: u8) -> Option<Unit> {
        self.units.iter().find(|u| u.addr == addr).cloned()
    }

    fn close_channel(&mut self) {
        if let (Some((_, c)), Some(e)) = (self.channel.take(), self.elm.as_mut()) {
            c.close(e);
        }
    }

    fn keep_alive(&mut self) {
        if let (Some((_, c)), Some(e)) = (&mut self.channel, self.elm.as_mut()) {
            if c.last_use.elapsed() >= KEEP_ALIVE {
                e.quiet = true;
                let r = c.keep_alive(e);
                e.quiet = false;
                if r.is_err() {
                    self.channel = None;
                }
            }
        }
    }

    /// Makes sure a TP 2.0 channel to this unit is open. `false`: nobody there.
    fn open_channel(&mut self, addr: u8, tp: u8) -> Result<bool, String> {
        if matches!(&self.channel, Some((a, _)) if *a == addr) {
            return Ok(true);
        }
        self.close_channel();
        let e = self.elm()?;
        let Some(mut c) = Channel::open(e, tp)? else { return Ok(false) };
        // Audi's diagnostic session. Units that refuse it still answer in their default session.
        c.request(e, &[0x10, 0x89])?;
        self.channel = Some((addr, c));
        Ok(true)
    }

    fn ask_proto(&mut self, addr: u8, p: Proto, req: &[u8]) -> Result<Vec<u8>, String> {
        match p {
            Proto::Uds(_) | Proto::Node(_) => {
                self.close_channel();
                let (tx, rx) = p.uds_ids().ok_or("no address")?;
                self.elm()?.uds(tx, rx, req)
            }
            Proto::Tp20(tp) => {
                let mut last = String::from("NO DATA");
                // A channel can time out between two requests; open it once more then.
                for _ in 0..2 {
                    if !self.open_channel(addr, tp)? {
                        return Err("NO DATA".into());
                    }
                    let (Some((_, c)), Some(e)) = (&mut self.channel, self.elm.as_mut()) else { break };
                    match c.request(e, req) {
                        Ok(a) => return Ok(a),
                        Err(x) => last = x,
                    }
                    self.channel = None;
                }
                Err(last)
            }
        }
    }

    /// A request to a found unit; a refusal becomes an error in words.
    fn ask(&mut self, addr: u8, req: &[u8]) -> Result<Vec<u8>, String> {
        let u = self.unit(addr).ok_or("This control unit was not found in the car")?;
        let a = self.ask_proto(addr, u.proto, req)?;
        match audi::refusal(&a) {
            Some(why) => Err(why),
            None if a.first() == Some(&(req[0] + 0x40)) => Ok(a),
            None => Err(format!("unexpected answer {}", elm::to_hex(&a[..a.len().min(8)]))),
        }
    }

    // ───────────── scanning ─────────────

    fn scan(&mut self) {
        self.close_channel();
        self.units.clear();
        self.emit(Event::ScanStarted);
        self.read_obd_faults();
        if self.elm.as_ref().is_some_and(|e| e.kline) {
            self.log(LogKind::Warn, "This car talks over the older K-line. An ELM327 adapter reaches only the engine's OBD-II functions there");
            self.emit(Event::ScanDone);
            return;
        }
        let total = (audi::UNITS.len() + audi::NODES.len()) * 2;
        // First the newer way (UDS), then TP 2.0 for everything that did not answer. Mixed cars exist.
        for (n, d) in audi::UNITS.iter().enumerate() {
            self.emit(Event::Progress(n as f32 / total as f32));
            let Some(tx) = d.uds else { continue };
            self.busy(format!("Asking {} ({:02X})…", d.name, d.addr));
            self.look_for(d.addr, d.name, Proto::Uds(tx));
        }
        for (n, (node, name)) in audi::NODES.iter().enumerate() {
            self.emit(Event::Progress((audi::UNITS.len() + n) as f32 / total as f32));
            self.busy(format!("Asking {name}…"));
            self.look_for(*node, name, Proto::Node(*node));
        }
        let mut fitted: Vec<(u8, u8)> = Vec::new();
        if !self.units.iter().any(|u| u.addr == 0x19) {
            // The gateway knows which units are fitted and their TP 2.0 addresses.
            let r = self.ask_proto(0x19, Proto::Tp20(0x1F), &[0x1A, 0x9F]);
            if let Some(l) = r.ok().and_then(|a| audi::gateway_list(&a)) {
                self.log(LogKind::Info, format!("The gateway lists {} fitted units", l.len()));
                fitted = l;
            }
        }
        let mut plan: Vec<(u8, u8, String)> = audi::UNITS
            .iter()
            .filter_map(|d| {
                let listed = fitted.iter().find(|f| f.0 == d.addr).map(|f| f.1);
                Some((d.addr, listed.or(d.tp20)?, d.name.to_string()))
            })
            .collect();
        for (a, tp) in fitted {
            if audi::unit(a).is_none() {
                plan.push((a, tp, format!("Control unit {a:02X}")));
            }
        }
        plan.retain(|p| !self.units.iter().any(|u| u.addr == p.0));
        for (n, (addr, tp, name)) in plan.iter().enumerate() {
            self.emit(Event::Progress(0.5 + 0.5 * n as f32 / plan.len() as f32));
            self.busy(format!("Asking {name} ({addr:02X})…"));
            match self.open_channel(*addr, *tp) {
                Ok(true) => self.found(*addr, name, Proto::Tp20(*tp)),
                Ok(false) => {}
                Err(e) => self.log(LogKind::Info, format!("{name}: {e}")),
            }
        }
        self.close_channel();
        self.emit(Event::Progress(1.0));
        self.log(LogKind::Good, format!("{} control units found", self.units.len()));
        self.emit(Event::ScanDone);
    }

    /// Asks whether anyone is at a UDS address, and identifies the unit if so.
    fn look_for(&mut self, addr: u8, name: &str, proto: Proto) {
        match self.ask_proto(addr, proto, &[0x3E, 0x00]) {
            Ok(a) if a.first() == Some(&0x7E) || (a.first() == Some(&0x7F) && a.get(1) == Some(&0x3E)) => self.found(addr, name, proto),
            Err(e) if e != "NO DATA" => self.log(LogKind::Info, format!("{name}: {e}")),
            _ => {}
        }
    }

    /// Identifies a unit that answered and reads its faults.
    fn found(&mut self, addr: u8, name: &str, proto: Proto) {
        let mut u =
            Unit { addr, name: name.into(), proto, system: String::new(), part: String::new(), software: String::new(), coding: None, faults: Faults::NotRead };
        self.units.push(u.clone());
        match proto {
            Proto::Uds(_) | Proto::Node(_) => {
                let text = |w: &mut Self, id: u8| w.ask(addr, &[0x22, 0xF1, id]).ok().and_then(|a| a.get(3..).map(ascii)).unwrap_or_default();
                u.part = text(self, 0x87);
                u.software = text(self, 0x89);
                u.system = text(self, 0x97);
                u.coding = self.ask(addr, &[0x22, 0x06, 0x00]).ok().and_then(|a| a.get(3..).map(<[u8]>::to_vec)).filter(|c| !c.is_empty());
            }
            Proto::Tp20(_) => {
                if let Some((p, s, n)) = self.ask(addr, &[0x1A, 0x9B]).ok().and_then(|a| audi::kwp_identity(&a)) {
                    (u.part, u.software, u.system) = (p, s, n);
                }
            }
        }
        if let Some(x) = self.units.iter_mut().find(|x| x.addr == addr) {
            *x = u;
        }
        self.read_faults(addr);
    }

    fn read_faults(&mut self, addr: u8) {
        let Some(u) = self.unit(addr) else { return };
        let r = match u.proto {
            // Only codes whose test has failed; asking for all also returns every test that has not run yet.
            Proto::Uds(_) | Proto::Node(_) => self.ask(addr, &[0x19, 0x02, obd::STATUS_FAULT_MASK]).map(|a| uds_faults(&a)),
            Proto::Tp20(_) => self.ask(addr, &[0x18, 0x02, 0xFF, 0x00]).map(|a| kwp_faults(&a, addr <= 2)),
        };
        let faults = match r {
            Ok(f) => Faults::Read(f),
            Err(e) => {
                self.log(LogKind::Warn, format!("{}: faults could not be read, {e}", u.name));
                Faults::Failed(e)
            }
        };
        if let Some(x) = self.units.iter_mut().find(|x| x.addr == addr) {
            x.faults = faults;
            let x = x.clone();
            self.emit(Event::Unit(x));
        }
    }

    /// Stored, pending and permanent codes every car must offer.
    fn read_obd_faults(&mut self) {
        self.busy("Reading the exhaust-related codes…");
        self.close_channel();
        let mut all: Vec<Fault> = Vec::new();
        let mut failed = None;
        for (mode, note) in [(0x03u8, "Stored"), (0x07, "Pending"), (0x0A, "Permanent")] {
            match self.elm().and_then(|e| e.obd(&format!("{mode:02X}"))) {
                Ok(msgs) => {
                    for m in msgs.iter().filter(|m| m.first() == Some(&(mode + 0x40))) {
                        // CAN answers carry a count byte after the service number.
                        let data = if m.len() % 2 == 0 { &m[2..] } else { &m[1..] };
                        for p in data.chunks_exact(2).filter(|p| p[0] | p[1] != 0) {
                            let code = obd::decode_dtc(p[0], p[1]);
                            if let Some(f) = all.iter_mut().find(|f| f.code == code) {
                                f.notes.push(note.into());
                                continue;
                            }
                            all.push(Fault { text: obd::dtc_description(&code), code, notes: vec![note.into()], active: mode != 0x07, raw: elm::to_hex(p) });
                        }
                    }
                }
                // Every car must answer 03; 07 and 0A are optional.
                Err(e) if mode == 0x03 => failed = Some(e),
                Err(_) => {}
            }
        }
        self.emit(Event::ObdFaults(match failed {
            Some(e) => Faults::Failed(e),
            None => Faults::Read(all),
        }));
    }

    fn clear_faults(&mut self, only: Option<u8>) {
        let list: Vec<Unit> = self.units.iter().filter(|u| only.is_none_or(|a| a == u.addr)).cloned().collect();
        let (mut ok, mut failed) = (0, Vec::new());
        for (n, u) in list.iter().enumerate() {
            self.emit(Event::Progress(n as f32 / list.len() as f32));
            self.busy(format!("Clearing faults of {}…", u.name));
            let r = match u.proto {
                Proto::Uds(_) | Proto::Node(_) => self.ask(u.addr, &[0x14, 0xFF, 0xFF, 0xFF]),
                Proto::Tp20(_) => self.ask(u.addr, &[0x14, 0xFF, 0x00]),
            };
            match r {
                Ok(_) => ok += 1,
                Err(e) => {
                    self.log(LogKind::Warn, format!("{}: not cleared, {e}", u.name));
                    failed.push(u.name.clone());
                }
            }
            self.read_faults(u.addr);
        }
        if only.is_none_or(|a| a == 1) {
            self.close_channel();
            let r = self.elm().and_then(|e| e.obd("04"));
            if !matches!(&r, Ok(m) if m.iter().any(|x| x.first() == Some(&0x44))) {
                failed.push("Exhaust-related codes".into());
            }
            self.read_obd_faults();
        }
        self.emit(Event::Cleared(ok, failed));
    }

    // ───────────── coding ─────────────

    /// Checks, saves a backup, writes and reads back. Only for UDS units.
    fn write_coding(&mut self, addr: u8, old: &[u8], new: &[u8], login: Option<u32>, backup: &PathBuf) -> Result<String, String> {
        let u = self.unit(addr).ok_or("control unit not found")?;
        if !matches!(u.proto, Proto::Uds(_)) {
            return Err("coding can only be changed on newer (UDS) control units".into());
        }
        if new.len() != old.len() || new == old {
            return Err("nothing to change, or the length differs".into());
        }
        let read = |w: &mut Self| w.ask(addr, &[0x22, 0x06, 0x00]).map(|a| a[3..].to_vec());
        if read(self)? != old {
            return Err("the coding in the car is not the one shown here. Read the unit again first".into());
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let (y, m, d) = audi::civil_date(now);
        let line = format!(
            "{y}-{m:02}-{d:02} (UTC, {now})\r\nControl unit {addr:02X} {}  {}  software {}\r\nCoding before: {}\r\nCoding after:  {}\r\n\r\n",
            u.name,
            u.part,
            u.software,
            elm::to_hex(old),
            elm::to_hex(new)
        );
        use std::io::Write;
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(backup)
            .and_then(|mut f| f.write_all(line.as_bytes()))
            .map_err(|e| format!("the backup could not be saved, so nothing was written ({e})"))?;

        self.ask(addr, &[0x10, 0x03])?;
        let r = self.write_steps(addr, new, login, (y, m, d));
        let after = read(self);
        let _ = self.ask(addr, &[0x10, 0x01]);
        if let Ok(c) = &after {
            if let Some(x) = self.units.iter_mut().find(|x| x.addr == addr) {
                x.coding = Some(c.clone());
                let x = x.clone();
                self.emit(Event::Unit(x));
            }
        }
        r?;
        match after {
            Ok(c) if c == new => {
                Ok("The new coding is stored and was read back correctly. Some units use it only after the ignition was off and on again.".into())
            }
            Ok(_) => Err("the unit accepted the coding but reports a different one. Check it, and write the old value back if needed".into()),
            Err(e) => Err(format!("written, but it could not be read back ({e}). Read the unit again to check")),
        }
    }

    fn write_steps(&mut self, addr: u8, new: &[u8], login: Option<u32>, (y, m, d): (i64, u32, u32)) -> Result<(), String> {
        if let Some(code) = login {
            let a = self.ask(addr, &[0x27, 0x03])?;
            let seed = a.get(2..6).ok_or("unexpected login answer")?;
            let key = u32::from_be_bytes([seed[0], seed[1], seed[2], seed[3]]).wrapping_add(code);
            let mut r = vec![0x27, 0x04];
            r.extend(key.to_be_bytes());
            self.ask(addr, &r)?;
        }
        // Units want to know workshop and date first. The workshop code already in the car is kept.
        if let Some(shop) = self.ask(addr, &[0x22, 0xF1, 0x98]).ok().and_then(|a| a.get(3..).map(<[u8]>::to_vec)) {
            let mut r = vec![0x2E, 0xF1, 0x98];
            r.extend(shop);
            let _ = self.ask(addr, &r);
        }
        let bcd = |n: u32| (((n / 10) << 4) | (n % 10)) as u8;
        let _ = self.ask(addr, &[0x2E, 0xF1, 0x99, bcd((y % 100) as u32), bcd(m), bcd(d)]);
        let mut r = vec![0x2E, 0x06, 0x00];
        r.extend(new);
        self.ask(addr, &r).map(|_| ())
    }

    // ───────────── values by number ─────────────

    /// Reads one value. If the unit refuses and another session may help, that is opened first.
    fn read_data(&mut self, addr: u8, (id, session): Ask) -> Result<Vec<u8>, String> {
        let req = [0x22, (id >> 8) as u8, id as u8];
        let mut r = self.ask(addr, &req);
        if let (Err(e), Some(s)) = (&r, session) {
            let open = matches!(self.session, Some((a, x, t)) if a == addr && x == s && t.elapsed() < SESSION_ENDS);
            if !open && !silent(e) && self.ask(addr, &[0x10, s]).is_ok() {
                self.session = Some((addr, s, Instant::now()));
                r = self.ask(addr, &req);
            }
        }
        if let (Ok(_), Some(x)) = (&r, &mut self.session) {
            x.2 = Instant::now();
        }
        let r = r?;
        if r.get(1..3) != Some(&req[1..]) || r.len() < 4 {
            return Err("empty answer".into());
        }
        Ok(r[3..].to_vec())
    }

    /// Leaves the special session, so the unit works as before.
    fn end_session(&mut self) {
        if let Some((addr, _, t)) = self.session.take() {
            // After five silent seconds a unit does this by itself.
            if t.elapsed() < SESSION_ENDS && self.elm.is_some() {
                let _ = self.ask(addr, &[0x10, 0x01]);
            }
        }
    }

    /// Tries a number and reports the answer. `false`: the unit does not have it.
    fn try_data(&mut self, addr: u8, ask: Ask) -> Result<bool, String> {
        match self.read_data(addr, ask) {
            Ok(b) => {
                self.emit(Event::Data(addr, ask.0, Ok(b)));
                Ok(true)
            }
            Err(e) if silent(&e) => Err(e),
            Err(_) => Ok(false),
        }
    }

    fn poll_data(&mut self, addr: u8, list: &[Ask]) -> Result<Vec<(u16, Vec<u8>)>, String> {
        let mut out = Vec::new();
        let mut last = "NO DATA".to_string();
        for ask in list {
            match self.read_data(addr, *ask) {
                Ok(b) => out.push((ask.0, b)),
                Err(e) if silent(&e) => return Err(e),
                // One refused value must not stop the others.
                Err(e) => last = e,
            }
        }
        if out.is_empty() {
            return Err(last);
        }
        Ok(out)
    }

    // ───────────── live values ─────────────

    fn poll_obd(&mut self, pids: &[u8]) -> Result<Vec<(u8, f64)>, String> {
        self.close_channel();
        let mut out = Vec::new();
        let kline = self.elm()?.kline;
        let chunk = if self.multi_pid && !kline { 6 } else { 1 };
        for group in pids.chunks(chunk) {
            let req: String = std::iter::once("01".to_string()).chain(group.iter().map(|p| format!("{p:02X}"))).collect();
            let msgs = match self.elm()?.obd(&req) {
                Ok(m) => m,
                Err(e) if group.len() > 1 && e == "NO DATA" => {
                    self.multi_pid = false;
                    self.log(LogKind::Info, "Several values per request are not accepted, reading one at a time");
                    return Ok(out);
                }
                // One missing value must not stop the others.
                Err(e) if e == "NO DATA" => continue,
                Err(e) => return Err(e),
            };
            for m in msgs.iter().filter(|m| m.first() == Some(&0x41)) {
                let mut i = 1;
                while let Some(def) = m.get(i).and_then(|p| obd::pid_def(*p)) {
                    let Some(d) = m.get(i + 1..i + 1 + def.bytes) else { break };
                    out.push((def.pid, (def.formula)(d)));
                    i += 1 + def.bytes;
                }
            }
        }
        if out.is_empty() {
            return Err("NO DATA".into());
        }
        Ok(out)
    }

    fn poll_blocks(&mut self, addr: u8, groups: &[u8]) -> Result<(), String> {
        for g in groups {
            let r = self.ask(addr, &[0x21, *g]).and_then(|a| audi::measuring_block(&a).ok_or_else(|| "empty group".into()));
            // A group the unit does not have is shown in place; a lost connection stops the loop.
            if let Err(e) = &r {
                if e == "NO DATA" || e.starts_with("The unit") || self.elm.is_none() {
                    return Err(e.clone());
                }
            }
            self.emit(Event::LiveBlock(addr, *g, r));
        }
        Ok(())
    }

    fn poll_voltage(&mut self) -> Result<(), String> {
        let t = self.elm()?.cmd("ATRV", T_AT)?;
        let v = t.trim().trim_end_matches(['V', 'v']).trim().parse::<f64>().map_err(|_| format!("no voltage in “{}”", t.trim()))?;
        self.emit(Event::Voltage(v));
        std::thread::sleep(Duration::from_millis(40));
        Ok(())
    }
}

/// A session without requests ends by itself after five seconds; a little margin is left.
const SESSION_ENDS: Duration = Duration::from_millis(4500);

/// Whether an error means that no proper answer came, unlike a refusal.
fn silent(e: &str) -> bool {
    e == "Not connected"
        || e.starts_with("The adapter")
        || e.starts_with("Write failed")
        || e.starts_with("Read failed")
        || e.chars().all(|c| c.is_ascii_uppercase() || c == ' ')
}

/// Supported-value bitmap: bit 7 of the first byte is `base` + 1.
fn bitmap(msgs: &[Vec<u8>], base: u8) -> Vec<u8> {
    let mut out = Vec::new();
    for m in msgs.iter().filter(|m| m.len() >= 6 && m[0] == 0x41 && m[1] == base) {
        for bit in 0..32u8 {
            if m[2 + bit as usize / 8] & (0x80 >> (bit % 8)) != 0 {
                out.push(base + bit + 1);
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

fn ascii(b: &[u8]) -> String {
    b.iter().filter(|c| (0x20..0x7F).contains(*c)).map(|c| *c as char).collect::<String>().trim().to_string()
}

fn vin_text(b: &[u8]) -> String {
    b.iter().filter(|c| c.is_ascii_alphanumeric()).map(|c| *c as char).collect()
}

fn uds_faults(a: &[u8]) -> Vec<Fault> {
    a.get(3..)
        .unwrap_or(&[])
        .chunks_exact(4)
        .filter(|r| (r[0] | r[1] | r[2]) != 0 && obd::is_fault(r[3]))
        .map(|r| {
            let code = obd::full_code(&[r[0], r[1], r[2]]);
            Fault {
                text: obd::dtc_description(&code),
                code,
                notes: obd::status_flags(r[3] & obd::STATUS_FAULT_MASK).into_iter().map(Into::into).collect(),
                active: r[3] & 0x81 != 0,
                raw: elm::to_hex(r),
            }
        })
        .collect()
}

fn kwp_faults(a: &[u8], powertrain: bool) -> Vec<Fault> {
    a.get(2..)
        .unwrap_or(&[])
        .chunks_exact(3)
        .filter(|r| r[0] | r[1] != 0)
        .map(|r| {
            let (code, text) = audi::vag_fault(u16::from_be_bytes([r[0], r[1]]), powertrain);
            Fault {
                code,
                text,
                notes: audi::kwp_status(r[2]).into_iter().map(Into::into).collect(),
                active: r[2] & 0x60 == 0x60 || r[2] & 0x80 != 0,
                raw: elm::to_hex(r),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    fn start(m: Model) -> (Sender<Cmd>, Receiver<Event>) {
        let (tx, wrx) = channel();
        let (wtx, rx) = channel();
        spawn(wrx, wtx, std::sync::Arc::new(|| {}));
        tx.send(Cmd::Connect(Port::Sim(m))).unwrap();
        (tx, rx)
    }

    /// Collects events until one matches; an error in the log fails the test.
    fn until(rx: &Receiver<Event>, f: impl Fn(&Event) -> bool) -> Vec<Event> {
        let end = Instant::now() + Duration::from_secs(60);
        let mut all = Vec::new();
        while Instant::now() < end {
            if let Ok(e) = rx.recv_timeout(Duration::from_millis(200)) {
                if let Event::Log(LogKind::Error, s) = &e {
                    panic!("error: {s}");
                }
                let hit = f(&e);
                all.push(e);
                if hit {
                    return all;
                }
            }
        }
        panic!("timed out");
    }

    fn units(ev: &[Event]) -> Vec<Unit> {
        ev.iter().filter_map(|e| if let Event::Unit(u) = e { Some(u.clone()) } else { None }).collect()
    }

    #[test]
    fn a4_over_tp20() {
        let (tx, rx) = start(Model::A4);
        let ev = until(&rx, |e| matches!(e, Event::Vehicle(_)));
        let Some(Event::Vehicle(v)) = ev.last() else { unreachable!() };
        assert_eq!((v.vin.as_str(), v.model.as_deref(), v.year), ("WAUZZZ8E87A000001", Some("A4"), Some(2007)));

        tx.send(Cmd::Scan).unwrap();
        let ev = until(&rx, |e| matches!(e, Event::ScanDone));
        let u = units(&ev);
        assert_eq!(u.len(), 12);
        assert!(u.iter().all(|u| matches!(u.proto, Proto::Tp20(_)) && !u.part.is_empty() && matches!(u.faults, Faults::Read(_))), "{u:#?}");
        // The steering column has no known TP 2.0 address and is only found through the gateway's list.
        assert_eq!(u.iter().find(|u| u.addr == 0x16).unwrap().system, "Lenksaeule");
        let Faults::Read(f) = &u.iter().find(|u| u.addr == 1).unwrap().faults else { unreachable!() };
        assert_eq!(f[0].code, "P0420");
        // This one answers late, while the program is listening.
        let Faults::Read(f) = &u.iter().find(|u| u.addr == 3).unwrap().faults else { unreachable!() };
        assert_eq!((f[0].code.as_str(), f[0].text.as_str()), ("00283", "Wheel speed sensor, front left"));

        tx.send(Cmd::LiveBlocks(1, vec![1, 200])).unwrap();
        let ev = until(&rx, |e| matches!(e, Event::LiveBlock(1, 200, _)));
        let b = ev.iter().find_map(|e| if let Event::LiveBlock(1, 1, Ok(b)) = e { Some(b.clone()) } else { None }).unwrap();
        assert_eq!((b.len(), b[0].unit, b[1].unit), (4, "rpm", "°C"));
        assert!(matches!(ev.last(), Some(Event::LiveBlock(_, 200, Err(_)))));

        tx.send(Cmd::ClearFaults(None)).unwrap();
        let ev = until(&rx, |e| matches!(e, Event::Cleared(..)));
        assert!(units(&ev).iter().all(|u| u.faults.count() == 0));
        assert!(matches!(ev.last(), Some(Event::Cleared(12, f)) if f.is_empty()));
    }

    #[test]
    fn a3_over_uds_with_coding() {
        let (tx, rx) = start(Model::A3);
        until(&rx, |e| matches!(e, Event::Vehicle(_)));
        tx.send(Cmd::Scan).unwrap();
        let ev = until(&rx, |e| matches!(e, Event::ScanDone));
        let u = units(&ev);
        assert_eq!(u.len(), 15);
        assert!(u.iter().all(|u| matches!(u.proto, Proto::Uds(_)) && u.coding.is_some()), "{u:#?}");
        let bcm = u.iter().find(|u| u.addr == 9).unwrap();
        let Faults::Read(f) = &bcm.faults else { unreachable!() };
        assert_eq!(f.len(), 1, "a test that has not run is not a fault");
        assert_eq!(f[0].code, "B102B-15");

        let old = bcm.coding.clone().unwrap();
        let mut new = old.clone();
        new[2] ^= 0x04;
        let backup = std::env::temp_dir().join(format!("openaudi-test-{}.txt", std::process::id()));
        let write = |login| Cmd::WriteCoding { addr: 9, old: old.clone(), new: new.clone(), login, backup: backup.clone() };
        // Without and with a wrong login the unit refuses and keeps its coding.
        for login in [None, Some(1)] {
            tx.send(write(login)).unwrap();
            loop {
                if let Event::CodingDone(r) = rx.recv_timeout(Duration::from_secs(10)).unwrap() {
                    assert!(r.is_err());
                    break;
                }
            }
        }
        tx.send(write(Some(20103))).unwrap();
        let ev = until(&rx, |e| matches!(e, Event::CodingDone(..)));
        assert!(matches!(ev.last(), Some(Event::CodingDone(Ok(_)))));
        assert_eq!(units(&ev)[0].coding.as_ref(), Some(&new));
        let saved = std::fs::read_to_string(&backup).unwrap();
        let _ = std::fs::remove_file(&backup);
        assert!(saved.contains(&format!("Coding before: {}", elm::to_hex(&old))));

        tx.send(Cmd::LiveObd(vec![0x0C, 0x0D, 0x05, 0x04, 0x11, 0x42, 0x10])).unwrap();
        let ev = until(&rx, |e| matches!(e, Event::LiveObd(..)));
        assert!(matches!(ev.last(), Some(Event::LiveObd(v, _)) if v.len() == 7));
    }

    /// The first car this was made for: finds its values, reads them live, and leaves the session again.
    #[test]
    fn a4_b9_values() {
        use crate::signals::{self, Car, Evidence};
        let (tx, rx) = start(Model::A4B9);
        let ev = until(&rx, |e| matches!(e, Event::Vehicle(_)));
        let Some(Event::Vehicle(v)) = ev.last() else { unreachable!() };
        assert_eq!((v.model.as_deref(), v.year), (Some("A4"), Some(2016)));
        let car = Car::from_vin(&v.vin, v.year);
        tx.send(Cmd::Scan).unwrap();
        let u = units(&until(&rx, |e| matches!(e, Event::ScanDone)));
        assert!(u.len() >= 14 && u.iter().all(|u| matches!(u.proto, Proto::Uds(_))));
        for (addr, to) in [(0x01u8, 0x7E0u32), (0x09, 0x70E), (0x19, 0x710)] {
            let list: Vec<Ask> = signals::unit(to).iter().filter(|d| d.evidence(&car) <= Evidence::Sister).take(60).map(|d| (d.id, d.session)).collect();
            tx.send(Cmd::FindData(addr, list.clone())).unwrap();
            let ev = until(&rx, |e| matches!(e, Event::LiveStopped));
            let hits: Vec<(u16, Vec<u8>)> = ev.iter().filter_map(|e| if let Event::Data(_, id, Ok(b)) = e { Some((*id, b.clone())) } else { None }).collect();
            assert!(hits.len() >= list.len() / 2 && hits.len() < list.len(), "{addr:02X}: {} of {}", hits.len(), list.len());
            assert!(ev.iter().any(|e| matches!(e, Event::Finding(_, a, b, n) if a == b && *n == hits.len())));
            for (id, b) in &hits {
                let (s, _) = signals::find(to, *id).unwrap().signals(&car);
                assert!(s.iter().any(|s| s.read(b).is_some_and(|v| !v.odd)), "{addr:02X} {id:04X} {b:02X?}");
            }
            let two: Vec<Ask> = hits.iter().take(2).map(|h| (h.0, signals::find(to, h.0).unwrap().session)).collect();
            tx.send(Cmd::LiveData(addr, two.clone())).unwrap();
            let ev = until(&rx, |e| matches!(e, Event::LiveData(..)));
            assert!(matches!(ev.last(), Some(Event::LiveData(_, v, _)) if v.len() == two.len()));
            tx.send(Cmd::StopLive).unwrap();
            until(&rx, |e| matches!(e, Event::LiveStopped));
        }
    }

    /// An electric car that answers only at 29-bit addresses.
    #[test]
    fn etron_with_long_addresses() {
        let (tx, rx) = start(Model::Etron);
        let ev = until(&rx, |e| matches!(e, Event::Vehicle(_)));
        let Some(Event::Vehicle(v)) = ev.last() else { unreachable!() };
        assert_eq!((v.vin.len(), v.model.as_deref()), (17, Some("e-tron")));
        tx.send(Cmd::Scan).unwrap();
        let u = units(&until(&rx, |e| matches!(e, Event::ScanDone)));
        let b = u.iter().find(|u| u.proto == Proto::Node(0x7B)).expect("battery");
        assert!(!b.part.is_empty() && matches!(b.faults, Faults::Read(_)));
        assert!(u.iter().any(|u| u.proto == Proto::Uds(0x710)), "11 and 29 bits in one car");
        tx.send(Cmd::ReadData(0x7B, 0xF190, None)).unwrap();
        let ev = until(&rx, |e| matches!(e, Event::Data(..)));
        assert!(matches!(ev.last(), Some(Event::Data(_, _, Ok(b))) if b.len() == 17));
        tx.send(Cmd::LiveObd(vec![0x0D, 0x42])).unwrap();
        assert!(matches!(until(&rx, |e| matches!(e, Event::LiveObd(..))).last(), Some(Event::LiveObd(v, _)) if v.len() == 2));
    }

    /// The same car through an adapter without flow control commands: ISO-TP is done here.
    #[test]
    fn poor_clone() {
        let mut s = SimLink::new(Model::A3);
        s.poor_clone = true;
        let mut e = Elm::new(Box::new(s), Box::new(|_, _| {}));
        e.at("ATE0").unwrap();
        let a = e.uds(0x710, 0x77A, &[0x22, 0xF1, 0x90]).unwrap();
        assert!(e.soft_isotp);
        assert_eq!(vin_text(&a[3..]), "WAUZZZ8V6EA000002");
        assert_eq!(e.uds(0x710, 0x77A, &[0x3E, 0x00]).unwrap(), [0x7E, 0x00]);
        // 29-bit addresses need the missing commands.
        assert!(e.uds(0x17FC_007B, 0x17FE_007B, &[0x3E, 0x00]).is_err());
        assert_eq!(e.uds(0x7FE, 0x7FF, &[0x3E, 0x00]).unwrap_err(), "NO DATA");
        // And back to ordinary OBD-II on the same adapter.
        assert_eq!(e.obd("010C").unwrap()[0][..2], [0x41, 0x0C]);
    }
}
