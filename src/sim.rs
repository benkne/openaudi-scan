//! Four simulated Audis with a simulated ELM327 in the socket. They answer with
//! the same text a real adapter sends, down to single TP 2.0 frames, so every
//! screen and the whole protocol code run exactly as with a real car.
//! All vehicle data here is invented.

use crate::audi;
use crate::elm::{hex_bytes, Frame, Link};
use crate::signals::{self, Car, Evidence, Signal};
use crate::tp20;
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Model {
    /// 2007 A4: control units on TP 2.0 / KWP2000.
    A4,
    /// 2014 A3: control units on UDS.
    A3,
    /// 2016 A4 (B9): UDS, with many values by number.
    A4B9,
    /// 2019 e-tron: OBD-II and some units only at 29-bit addresses.
    Etron,
}

impl Model {
    pub fn title(self) -> &'static str {
        match self {
            Model::A4 => "Simulated A4 (2007)",
            Model::A3 => "Simulated A3 (2014)",
            Model::A4B9 => "Simulated A4 (2016)",
            Model::Etron => "Simulated e-tron (2019)",
        }
    }
    fn vin(self) -> &'static str {
        match self {
            Model::A4 => "WAUZZZ8E87A000001",
            Model::A3 => "WAUZZZ8V6EA000002",
            Model::A4B9 => "WAUZZZ8W0GA000003",
            Model::Etron => "WAUZZZGE0KB000004",
        }
    }
}

struct SimUnit {
    addr: u8,
    part: &'static str,
    version: &'static str,
    name: &'static str,
    coding: Vec<u8>,
    /// KWP2000: number and status. UDS: three code bytes and status.
    faults: Vec<Vec<u8>>,
}

fn su(addr: u8, part: &'static str, version: &'static str, name: &'static str, coding: &str, faults: &[&[u8]]) -> SimUnit {
    SimUnit { addr, part, version, name, coding: hex_bytes(coding).unwrap_or_default(), faults: faults.iter().map(|f| f.to_vec()).collect() }
}

fn units(m: Model) -> Vec<SimUnit> {
    match m {
        Model::A4 => vec![
            // 16804 = P0420, 17978 = P1570
            su(0x01, "8E0000018A", "0010", "2.0l R4/4V TFSI", "", &[&[0x41, 0xA4, 0xE8]]),
            su(0x02, "8E0000960B", "0040", "AG6 6HP19", "", &[]),
            su(0x03, "8E0000517C", "0104", "ESP allrad", "", &[&[0x01, 0x1B, 0x24]]),
            su(0x08, "8E0000043D", "0220", "Klimaautomat", "", &[&[0x03, 0x13, 0x22]]),
            su(0x09, "8E0000279E", "0420", "Bordnetz-SG", "", &[]),
            su(0x15, "8E0000655F", "1000", "Airbag", "", &[]),
            su(0x17, "8E0000920G", "0350", "Kombiinstrument", "", &[]),
            su(0x19, "8E0000468H", "0110", "Gateway", "", &[&[0x05, 0x18, 0x24]]),
            su(0x42, "8E0000793J", "0110", "Tuer-SG FS", "", &[]),
            su(0x46, "8E0000433K", "0060", "Komfortgeraet", "", &[]),
            su(0x52, "8E0000794L", "0110", "Tuer-SG BF", "", &[&[0x02, 0x14, 0x22]]),
            su(0x16, "8E0000549M", "0201", "Lenksaeule", "", &[]),
        ],
        Model::A3 => vec![
            su(0x01, "8V0000018A", "0004", "MED17", "012500332447080D2000", &[&[0x02, 0x99, 0x00, 0x2F]]),
            su(0x02, "0D0000300B", "4521", "DQ250", "0014", &[]),
            su(0x03, "8V0000517C", "0353", "ESC", "01FA6AA12521EC24380000300ADF", &[]),
            su(0x08, "8V0000043D", "0311", "Clima", "000000000100", &[&[0x90, 0x70, 0x13, 0x28]]),
            su(0x09, "8V0000085E", "0201", "BCM", "010100109FC94C81C400040010140300", &[&[0x90, 0x2B, 0x15, 0x2B], &[0x92, 0x54, 0x51, 0x40]]),
            su(0x15, "8V0000655F", "0104", "Airbag", "343030303030304B", &[]),
            su(0x16, "8V0000549G", "0140", "SCM", "10140000", &[]),
            su(0x17, "8V0000920H", "0212", "Kombi", "07A1050088082A00", &[]),
            su(0x19, "8V0000468J", "2214", "Gateway", "030104086100045800A12C0F00", &[&[0xC1, 0x55, 0x00, 0x28]]),
            su(0x10, "8V0000283K", "0037", "PDC", "061007", &[]),
            su(0x42, "8V0000593L", "0212", "TSG FS", "00093001080001", &[]),
            su(0x44, "8V0000144M", "2051", "EPS", "0002", &[]),
            su(0x52, "8V0000592N", "0212", "TSG BFS", "00083001080001", &[]),
            su(0x5F, "8V0000842P", "0530", "MU-H", "010304010004000100010A0000", &[]),
            su(0x69, "8V0000383R", "0080", "AAG", "010100", &[]),
        ],
        Model::A4B9 => vec![
            su(0x01, "8W0000018C", "0003", "2.0l R4 TFSI", "012500332447080D2000", &[&[0x02, 0x99, 0x00, 0x2F]]),
            su(0x02, "0CK000158M", "0007", "DL382", "0014", &[]),
            su(0x03, "8W0000517H", "0520", "ESP9", "02FA6AA12521EC24380000300ADF", &[]),
            su(0x08, "8W0000043F", "0140", "Klima", "000000000100", &[&[0x90, 0x70, 0x13, 0x28]]),
            su(0x09, "8W0000063T", "0230", "BCM1", "010100109FC94C81C400040010140300", &[&[0x90, 0x2B, 0x15, 0x2B]]),
            su(0x15, "8W0000655D", "0206", "Airbag", "343030303030304B", &[]),
            su(0x16, "8W0000953A", "0060", "LSM", "10140000", &[]),
            su(0x17, "8W0000920L", "0310", "FBen", "07A1050088082A00", &[]),
            su(0x19, "8W0000468K", "1050", "GW", "030104086100045800A12C0F00", &[&[0xC1, 0x55, 0x00, 0x28]]),
            su(0x42, "8W0000793B", "0205", "TSG FS", "00093001080001", &[]),
            su(0x44, "8W0000144P", "0810", "EPS", "0002", &[]),
            su(0x46, "8W0000983A", "0230", "BCM2", "0101000812", &[]),
            su(0x52, "8W0000792B", "0205", "TSG BF", "00083001080001", &[]),
            su(0x5F, "8W0000035E", "0915", "MU-H", "010304010004000100010A0000", &[]),
            su(0x75, "8W0000283A", "0140", "Telematics", "061007", &[]),
        ],
        Model::Etron => vec![
            su(0x03, "4KE000517A", "0110", "ESP", "02FA6AA12521", &[]),
            su(0x17, "4KE000920A", "0210", "FBen", "07A1050088", &[]),
            su(0x19, "4KE000468A", "0360", "GW", "030104086100", &[]),
            su(0x76, "4KE000159A", "0104", "EDrive", "0102", &[]),
            su(0x7B, "4KE000723A", "0216", "BMS", "0304", &[&[0x0A, 0x1F, 0x00, 0x28]]),
        ],
    }
}

/// The unit's end of one TP 2.0 channel.
struct SimChannel {
    unit: usize,
    rx: Vec<u8>,
    tx_seq: u8,
    rx_seq: u8,
    out: VecDeque<Vec<u8>>,
}

pub struct SimLink {
    model: Model,
    start: Instant,
    units: Vec<SimUnit>,
    echo: bool,
    raw: bool,
    header: u32,
    /// First bits of a 29-bit address (ATCP).
    prefix: u32,
    /// The adapter's protocol number; 0 searches for the right one.
    protocol: u8,
    filter: (u32, u32),
    /// Flow control programmed for this id (ATFCSH + ATFCSM1).
    flow: Option<u32>,
    flow_id: u32,
    /// Behave like a poor clone that lacks the flow control commands.
    pub poor_clone: bool,
    channels: HashMap<u16, SimChannel>,
    /// Frames that come only while listening, like an answer that needs time.
    late: Vec<Frame>,
    isotp_rest: VecDeque<Frame>,
    isotp_in: (Vec<u8>, usize),
    cleared_at: Option<Instant>,
    seeds: u32,
    unlocked: bool,
    /// The unit that is in the extended session.
    extended: Option<usize>,
}

const LOGIN: u32 = 20103; // invented login code for the simulated body control unit

impl SimLink {
    pub fn new(model: Model) -> Self {
        SimLink {
            model,
            start: Instant::now(),
            units: units(model),
            echo: true,
            raw: false,
            header: 0x7DF,
            prefix: 0x18,
            protocol: 0,
            filter: (0, 0),
            flow: None,
            flow_id: 0,
            poor_clone: false,
            channels: HashMap::new(),
            late: Vec::new(),
            isotp_rest: VecDeque::new(),
            isotp_in: (Vec::new(), 0),
            cleared_at: None,
            seeds: 0x0012_3400,
            unlocked: false,
            extended: None,
        }
    }

    /// Invented but plausible bytes for a value this kind of car is known to have.
    fn data(&self, i: usize, id: u16) -> Option<Vec<u8>> {
        let car = Car::from_vin(self.model.vin(), None);
        let d = signals::find(self.unit_ids(i)?.0, id)?;
        // No car has every value: a quarter is refused, always the same ones.
        if d.evidence(&car) > Evidence::Sister || id % 4 == 3 {
            return None;
        }
        // Some values want the extended session, as in real units.
        if d.session.is_some() && id % 2 == 1 && self.extended != Some(i) {
            return None;
        }
        let (l, _) = d.signals(&car);
        let mut b = vec![0; l.iter().map(Signal::end).max()?];
        for s in l {
            s.write(&mut b, self.invent(s, id));
        }
        Some(b)
    }

    fn invent(&self, s: &Signal, id: u16) -> f64 {
        let (rpm, speed, throttle) = self.engine();
        let name = s.name.to_ascii_lowercase();
        let has = |w: &str| name.contains(w);
        let own = (id % 17) as f64;
        let wave = (self.t() * 0.4 + own).sin();
        let v = match s.unit {
            "°C" if has("outside") || has("ambient") => 9.0,
            "°C" if has("coolant") || has("oil") || has("engine") => self.coolant(),
            "°C" => 22.0 + own + wave,
            "rpm" if has("engine") || has("input") => rpm,
            "rpm" => rpm * 0.6,
            "km/h" => speed,
            "V" if s.high.is_some_and(|h| h < 12.0) => 2.2 + wave * 0.3,
            "V" => self.voltage(),
            "%" if has("fuel") => 62.0,
            "%" => throttle + own,
            "bar" => 1.4 + own / 10.0 + wave * 0.1,
            "kPa" => 101.0 + throttle,
            "Nm" => 20.0 + throttle * 4.0,
            "km" => 84_210.0,
            "°" => wave * 6.0,
            "off/on" | "no/yes" => id.is_multiple_of(3) as u8 as f64,
            _ => own,
        };
        v.clamp(s.low.unwrap_or(0.0), s.high.unwrap_or(f64::MAX))
    }

    /// Request and reply address of a unit that speaks UDS.
    fn unit_ids(&self, i: usize) -> Option<(u32, u32)> {
        let a = self.units[i].addr;
        if self.model == Model::Etron && audi::NODES.iter().any(|n| n.0 == a) {
            return Some(audi::node_ids(a));
        }
        audi::unit(a).and_then(|d| d.uds).map(|tx| (tx as u32, audi::uds_reply(tx) as u32))
    }

    fn t(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    /// A gentle 40-second drive: idle, pull away, cruise, slow down.
    fn engine(&self) -> (f64, f64, f64) {
        let t = self.t();
        let phase = t % 40.0;
        let speed = match phase {
            p if p < 8.0 => 0.0,
            p if p < 16.0 => (p - 8.0) / 8.0 * 70.0,
            p if p < 30.0 => 70.0 + 6.0 * ((p - 16.0) * 0.6).sin(),
            p => (1.0 - (p - 30.0) / 10.0).max(0.0) * 70.0,
        };
        let ratio = if speed < 20.0 {
            95.0
        } else if speed < 45.0 {
            55.0
        } else {
            32.0
        };
        let pull = if (8.0..16.0).contains(&phase) { (std::f64::consts::PI * (phase - 8.0) / 8.0).sin() } else { 0.0 };
        let rpm = 780.0 + speed * ratio * 0.3 + 25.0 * (t * 3.1).sin() + 900.0 * pull;
        let throttle = if speed > 1.0 { 16.0 } else { 3.5 } + (34.0 + 6.0 * (t * 2.0).sin()) * pull;
        (rpm.min(6500.0), speed, throttle)
    }

    fn coolant(&self) -> f64 {
        (62.0 + self.t() * 0.6).min(90.0) + (self.t() * 0.2).sin()
    }

    fn voltage(&self) -> f64 {
        // At rest for 6 s, cranking for 0.8 s, then charging, every 40 s.
        let p = self.t() % 40.0;
        match p {
            p if p < 6.0 => 12.6,
            p if p < 6.8 => 10.4 + 0.3 * (p * 30.0).sin(),
            p => 14.2 + 0.1 * (p * 0.7).sin(),
        }
    }

    fn pid_bytes(&self, pid: u8) -> Option<Vec<u8>> {
        let (rpm, speed, tp) = self.engine();
        let t = self.t();
        let load = 18.0 + tp * 0.9;
        let v = |x: f64| x.round().clamp(0.0, 255.0) as u8;
        let w = |x: f64| ((x.round().clamp(0.0, 65535.0)) as u16).to_be_bytes().to_vec();
        Some(match pid {
            0x00 => vec![0xBE, 0x3F, 0xB8, 0x13],
            0x20 => vec![0xA0, 0x07, 0xB0, 0x11],
            0x40 => vec![0xFE, 0xD0, 0x84, 0x00],
            0x01 => {
                let n = if self.cleared_at.is_some() { 0 } else { 1 };
                // Catalyst and evaporative tests start again after a clear.
                vec![if n > 0 { 0x80 | n } else { 0 }, 0x07, 0x65, if n > 0 { 0x04 } else { 0x25 }]
            }
            0x04 => vec![v(load * 2.55)],
            0x05 => vec![v(self.coolant() + 40.0)],
            0x06 => vec![v(128.0 + 5.0 * (t * 1.7).sin())],
            0x07 => vec![132],
            0x0A => vec![v(110.0 + 3.0 * t.sin())],
            0x0B => vec![v(32.0 + tp * 1.4)],
            0x0C => w(rpm * 4.0),
            0x0D => vec![v(speed)],
            0x0E => vec![v((12.0 + 6.0 * (t * 0.9).sin() + 64.0) * 2.0)],
            0x0F => vec![64],
            0x10 => w((2.5 + rpm / 1000.0 * tp * 0.35) * 100.0),
            0x11 => vec![v(tp * 2.55)],
            0x1F => w(t),
            0x21 => w(0.0),
            0x2C => vec![v(if tp < 20.0 { 30.0 } else { 0.0 })],
            0x2F => vec![158],
            0x31 => w(if self.cleared_at.is_some() { 0.0 } else { 1843.0 }),
            0x33 => vec![101],
            0x42 => w(self.voltage() * 1000.0),
            0x43 => w(load * 2.55),
            0x44 => w(32768.0),
            0x45 => vec![v(tp * 2.3)],
            0x46 => vec![49],
            0x49 => vec![v((tp + 12.0) * 2.55)],
            0x5C => vec![v(self.coolant() * 0.95 + 40.0)],
            0x5E => w((0.7 + tp * 0.12) * 20.0),
            _ => return None,
        })
    }

    fn obd(&mut self, req: &[u8]) -> Option<Vec<u8>> {
        let code = if self.model == Model::A4 { [0x04, 0x20] } else { [0x02, 0x99] };
        match req[0] {
            0x01 => {
                let mut out = vec![0x41];
                for pid in &req[1..] {
                    if let Some(b) = self.pid_bytes(*pid) {
                        out.push(*pid);
                        out.extend(b);
                    }
                }
                (out.len() > 1).then_some(out)
            }
            0x03 if self.cleared_at.is_none() => Some(vec![0x43, 1, code[0], code[1]]),
            0x03 | 0x07 | 0x0A => Some(vec![req[0] + 0x40, 0]),
            0x04 => {
                self.cleared_at = Some(Instant::now());
                if let Some(u) = self.units.iter_mut().find(|u| u.addr == 1) {
                    u.faults.clear();
                }
                Some(vec![0x44])
            }
            0x09 if req.get(1) == Some(&0x02) => {
                let mut b = vec![0x49, 0x02, 0x01];
                b.extend(self.model.vin().bytes());
                Some(b)
            }
            _ => None,
        }
    }

    /// Three-byte measuring fields for the simulated engine and a few others.
    fn block(&self, addr: u8, group: u8) -> Option<Vec<u8>> {
        let (rpm, speed, tp) = self.engine();
        let v = |x: f64| x.round().clamp(0.0, 255.0) as u8;
        let rpm_f = [1, v(rpm / 32.0).max(1), 160];
        let temp = [5, 10, v(self.coolant() + 100.0)];
        let volt = [6, 100, v(self.voltage() * 10.0)];
        let speed_f = [7, 100, v(speed)];
        let load = [2, 100, v((18.0 + tp * 0.9) * 5.0)];
        let f: Vec<[u8; 3]> = match (addr, group) {
            (0x01, 1) => vec![rpm_f, temp, [11, 100, v(128.0 + 3.0 * (self.t() * 1.3).sin())], [16, 255, 0b0111_1010]],
            (0x01, 2) => vec![rpm_f, load, [15, 25, v(12.0 + tp)], [25, 0, v(2.0 + rpm / 1000.0 * tp * 0.3)]],
            (0x01, 3) => vec![rpm_f, [18, 25, v(320.0 + tp * 14.0)], [2, 100, v(tp * 5.0)], [4, 75, v(127.0 - 12.0)]],
            (0x01, 4) => vec![rpm_f, volt, temp, [5, 10, 124]],
            (0x01, 115) => vec![rpm_f, load, [18, 100, v(250.0 + tp * 4.0)], [18, 100, v(248.0 + tp * 4.0)]],
            (0x03, 1) => vec![speed_f; 4],
            (0x08, 1) => vec![[5, 10, 121], [5, 10, 109], [14, 20, 85], [10, 0, 1]],
            (0x17, 1) => vec![speed_f, rpm_f, [44, 14, 32], [19, 10, 0]],
            (0x17, 2) => vec![[36, 48, 172], [19, 100, 42], [5, 10, 109], [0, 0, 0]],
            (_, 1) => vec![volt, [16, 255, 0b0000_0101], [0, 0, 0], [0, 0, 0]],
            _ => return None,
        };
        let mut b = vec![0x61, group];
        b.extend(f.concat());
        Some(b)
    }

    /// KWP2000 service of one unit of the A4.
    fn kwp(&mut self, i: usize, req: &[u8]) -> Vec<u8> {
        let addr = self.units[i].addr;
        match req {
            [0x10, s] => vec![0x50, *s],
            [0x3E, ..] => vec![0x7E],
            [0x1A, 0x9B] => {
                let u = &self.units[i];
                let mut b = vec![0x5A, 0x9B];
                b.extend(format!("{:<12}{}", u.part, u.version).bytes());
                b.extend([0x03, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00]);
                b.extend(format!("{:<20}", u.name).bytes());
                b
            }
            [0x1A, 0x9F] if addr == 0x19 => {
                let mut b = vec![0x5A, 0x9F];
                for u in &self.units {
                    b.extend([u.addr, sim_tp(u.addr), 0x00, 0x03]);
                }
                b
            }
            [0x18, 0x02, 0xFF, 0x00] => {
                let f = &self.units[i].faults;
                let mut b = vec![0x58, f.len() as u8];
                b.extend(f.concat());
                b
            }
            [0x14, 0xFF, 0x00] => {
                self.units[i].faults.clear();
                if addr == 1 {
                    self.cleared_at = Some(Instant::now());
                }
                vec![0x54, 0xFF, 0x00]
            }
            [0x21, g] => self.block(addr, *g).unwrap_or(vec![0x7F, 0x21, 0x31]),
            [s, ..] => vec![0x7F, *s, 0x11],
            [] => vec![0x7F, 0, 0x10],
        }
    }

    /// UDS service of one unit of the A3.
    fn uds(&mut self, i: usize, req: &[u8]) -> Vec<u8> {
        let text = |d: u8, s: &str| {
            let mut b = vec![0x62, 0xF1, d];
            b.extend(s.bytes());
            b
        };
        let (addr, vin) = (self.units[i].addr, self.model.vin());
        match req {
            [0x3E, 0x00] => vec![0x7E, 0x00],
            [0x10, s] => {
                self.unlocked = false;
                self.extended = (*s == 3).then_some(i);
                vec![0x50, *s, 0x00, 0x32, 0x01, 0xF4]
            }
            [0x22, 0xF1, 0x90] => text(0x90, vin),
            [0x22, 0xF1, 0x87] => text(0x87, &format!("{:<11}", self.units[i].part)),
            [0x22, 0xF1, 0x89] => text(0x89, self.units[i].version),
            [0x22, 0xF1, 0x91] => text(0x91, &format!("{:<11}", self.units[i].part)),
            [0x22, 0xF1, 0x97] => text(0x97, &format!("{:<13}", self.units[i].name)),
            [0x22, 0xF1, 0x98] => vec![0x62, 0xF1, 0x98, 0, 0, 0, 0, 0x30, 0x39],
            [0x22, 0xF4, pid] if addr == 1 && self.pid_bytes(*pid).is_some() => {
                let mut b = vec![0x62, 0xF4, *pid];
                b.extend(self.pid_bytes(*pid).unwrap_or_default());
                b
            }
            [0x22, 0x06, 0x00] => {
                let mut b = vec![0x62, 0x06, 0x00];
                b.extend(&self.units[i].coding);
                b
            }
            [0x27, 0x03] => {
                self.seeds = self.seeds.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let mut b = vec![0x67, 0x03];
                b.extend(self.seeds.to_be_bytes());
                b
            }
            [0x27, 0x04, k @ ..] if k.len() == 4 => {
                self.unlocked = u32::from_be_bytes([k[0], k[1], k[2], k[3]]) == self.seeds.wrapping_add(LOGIN);
                if self.unlocked {
                    vec![0x67, 0x04]
                } else {
                    vec![0x7F, 0x27, 0x35]
                }
            }
            [0x2E, 0xF1, d, ..] => vec![0x6E, 0xF1, *d],
            // The simulated body control unit wants a login first, the others do not.
            [0x2E, 0x06, 0x00, ..] if addr == 9 && !self.unlocked => vec![0x7F, 0x2E, 0x33],
            [0x2E, 0x06, 0x00, c @ ..] if c.len() == self.units[i].coding.len() => {
                self.units[i].coding = c.to_vec();
                vec![0x6E, 0x06, 0x00]
            }
            [0x2E, ..] => vec![0x7F, 0x2E, 0x31],
            [0x19, 0x02, mask] => {
                let mut b = vec![0x59, 0x02, 0xFF];
                for f in &self.units[i].faults {
                    // Like some real units, also report tests that have not run yet.
                    if f[3] & (mask | 0x40) != 0 {
                        b.extend(f);
                    }
                }
                b
            }
            [0x14, 0xFF, 0xFF, 0xFF] => {
                self.units[i].faults.clear();
                if addr == 1 {
                    self.cleared_at = Some(Instant::now());
                }
                vec![0x54]
            }
            [0x22, h, l] => match self.data(i, u16::from_be_bytes([*h, *l])) {
                Some(d) => [vec![0x62, *h, *l], d].concat(),
                None => vec![0x7F, 0x22, 0x31],
            },
            [s, ..] => vec![0x7F, *s, 0x11],
            [] => vec![0x7F, 0, 0x10],
        }
    }

    fn unit_by_uds(&self, id: u32) -> Option<usize> {
        if self.model == Model::A4 || (id > 0x7FF) != (self.protocol == 7) {
            return None;
        }
        (0..self.units.len()).find(|i| self.unit_ids(*i).is_some_and(|x| x.0 == id))
    }

    fn channel_send(ch: &mut SimChannel, answer: &[u8], id: u16) -> Vec<Frame> {
        ch.out = tp20::split(answer, ch.tx_seq, 15).into();
        Self::channel_push(ch, id)
    }

    /// Sends up to the next frame that wants an acknowledge.
    fn channel_push(ch: &mut SimChannel, id: u16) -> Vec<Frame> {
        let mut v = Vec::new();
        while let Some(f) = ch.out.pop_front() {
            ch.tx_seq = (ch.tx_seq + 1) & 0x0F;
            let stop = f[0] & 0x20 == 0;
            v.push(Frame { id, data: f });
            if stop {
                break;
            }
        }
        v
    }

    /// One raw CAN frame from the adapter; returns what comes back.
    fn frame(&mut self, id: u16, d: &[u8]) -> Vec<Frame> {
        if self.model == Model::A4 && id == 0x200 {
            let Some(i) = self.units.iter().position(|u| d.first() == Some(&sim_tp(u.addr))) else { return vec![] };
            let tx = 0x740 + i as u16;
            self.channels.insert(tx, SimChannel { unit: i, rx: Vec::new(), tx_seq: 0, rx_seq: 0, out: VecDeque::new() });
            return vec![Frame { id: 0x200 + d[0] as u16, data: vec![0x00, 0xD0, 0x00, 0x03, tx as u8, (tx >> 8) as u8, 0x01] }];
        }
        if let Some(mut ch) = self.channels.remove(&id) {
            let one = |b: Vec<u8>| Frame { id: 0x300, data: b };
            let mut out = Vec::new();
            match d.first().copied().unwrap_or(0) {
                0xA0 | 0xA3 => out.push(one(vec![0xA1, 0x0F, 0x8A, 0xFF, 0x4A, 0xFF])),
                0xA8 => return vec![one(vec![0xA8])],
                b if b & 0xF0 == 0xB0 => out.extend(Self::channel_push(&mut ch, 0x300)),
                b if b & 0xC0 == 0 && b & 0x0F == ch.rx_seq => {
                    ch.rx_seq = (ch.rx_seq + 1) & 0x0F;
                    ch.rx.extend(&d[1..]);
                    if b & 0x20 == 0 {
                        out.push(one(vec![0xB0 | ch.rx_seq]));
                    }
                    if b & 0x10 != 0 {
                        let req = ch.rx.split_off(2.min(ch.rx.len()));
                        ch.rx.clear();
                        let answer = self.kwp(ch.unit, &req);
                        let addr = self.units[ch.unit].addr;
                        // The brake unit needs a moment for its fault list, so the answer comes while listening.
                        let frames = Self::channel_send(&mut ch, &answer, 0x300);
                        if addr == 0x03 && req.first() == Some(&0x18) {
                            self.late = frames;
                        } else {
                            out.extend(frames);
                        }
                    }
                }
                _ => {}
            }
            self.channels.insert(id, ch);
            return out;
        }
        self.isotp_frame(id, d)
    }

    /// ISO-TP on the unit's side, for programs that do it frame by frame.
    fn isotp_frame(&mut self, id: u16, d: &[u8]) -> Vec<Frame> {
        let Some(i) = self.unit_by_uds(id as u32) else { return vec![] };
        let rx = audi::uds_reply(id);
        let pci = d.first().copied().unwrap_or(0);
        let req = match pci >> 4 {
            0 => d.get(1..1 + pci as usize).unwrap_or(&[]).to_vec(),
            1 => {
                self.isotp_in = (d[2..].to_vec(), ((pci as usize & 0x0F) << 8) | d[1] as usize);
                return vec![Frame { id: rx, data: vec![0x30, 0, 0, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA] }];
            }
            2 => {
                self.isotp_in.0.extend(&d[1..]);
                if self.isotp_in.0.len() < self.isotp_in.1 {
                    return vec![];
                }
                let (mut v, n) = std::mem::take(&mut self.isotp_in);
                v.truncate(n);
                v
            }
            3 => return self.isotp_rest.drain(..).collect(),
            _ => return vec![],
        };
        let a = self.uds(i, &req);
        let pad = |mut v: Vec<u8>| {
            v.resize(8, 0xAA);
            v
        };
        if a.len() <= 7 {
            let mut f = vec![a.len() as u8];
            f.extend(&a);
            return vec![Frame { id: rx, data: pad(f) }];
        }
        let mut f = vec![0x10 | (a.len() >> 8) as u8, a.len() as u8];
        f.extend(&a[..6]);
        self.isotp_rest = a[6..]
            .chunks(7)
            .enumerate()
            .map(|(n, c)| {
                let mut f = vec![0x20 | ((n as u8 + 1) & 0x0F)];
                f.extend(c);
                Frame { id: rx, data: pad(f) }
            })
            .collect();
        vec![Frame { id: rx, data: f }]
    }

    fn heard(&self, id: u32) -> bool {
        id & self.filter.0 == self.filter.1 & self.filter.0
    }

    /// Frames as the ELM327 prints them with ATH1, ATS0, ATCAF0.
    fn print(&self, frames: Vec<Frame>) -> String {
        frames.iter().filter(|f| self.heard(f.id as u32)).map(|f| format!("{:03X}{}", f.id, crate::elm::to_hex(&f.data))).collect::<Vec<_>>().join("\r")
    }

    /// A joined message as the ELM327 prints it with ATH0, ATS1, ATCAF1.
    fn message(bytes: &[u8]) -> String {
        let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" ");
        if bytes.len() <= 7 {
            return hex(bytes);
        }
        let mut out = format!("{:03X}\r0: {}", bytes.len(), hex(&bytes[..6]));
        for (i, c) in bytes[6..].chunks(7).enumerate() {
            let mut c = c.to_vec();
            c.resize(7, 0xAA);
            out.push_str(&format!("\r{:X}: {}", (i + 1) & 0x0F, hex(&c)));
        }
        out
    }

    fn at(&mut self, at: &str) -> String {
        let id = |s: &str| u32::from_str_radix(s, 16).unwrap_or(0);
        match at {
            "Z" | "D" => {
                self.echo = at == "Z" || self.echo;
                self.raw = false;
                self.header = 0x7DF;
                self.protocol = 0;
                self.filter = (0, 0);
                self.flow = None;
                if at == "D" {
                    return "OK".into();
                }
                std::thread::sleep(Duration::from_millis(250));
                return "ELM327 v1.5".into();
            }
            "I" => return "ELM327 v1.5".into(),
            "@1" => return "OBDII to RS232 Interpreter".into(),
            "RV" => return format!("{:.1}V", self.voltage()),
            "DPN" => return if self.protocol == 7 { "A7" } else { "6" }.into(),
            "SP0" | "SP6" | "SP7" | "SPB" => {
                self.protocol = at[2..].parse().unwrap_or(6);
                self.header = if self.protocol == 7 { 0x18DB_33F1 } else { 0x7DF };
                self.filter = (0, 0);
            }
            "E0" => self.echo = false,
            // Clones often reject ATCRA without an id and keep the old filter.
            "CRA" => return "?".into(),
            "CAF0" => self.raw = true,
            "CAF1" => self.raw = false,
            "FCSM0" => self.flow = None,
            _ if self.poor_clone && at.starts_with("FC") => return "?".into(),
            "FCSM1" => self.flow = Some(self.flow_id),
            _ => {
                if let Some(s) = at.strip_prefix("FCSH") {
                    self.flow_id = id(s);
                    if self.flow.is_some() {
                        self.flow = Some(self.flow_id);
                    }
                } else if let Some(s) = at.strip_prefix("SH") {
                    self.header = if s.len() == 6 { self.prefix << 24 | id(s) } else { id(s) };
                } else if let Some(s) = at.strip_prefix("CP") {
                    self.prefix = id(s);
                } else if let Some(s) = at.strip_prefix("CRA") {
                    self.filter = (0x1FFF_FFFF, id(s));
                } else if let Some(s) = at.strip_prefix("CM") {
                    self.filter.0 = id(s);
                } else if let Some(s) = at.strip_prefix("CF").filter(|s| matches!(s.len(), 3 | 8)) {
                    self.filter.1 = id(s);
                }
            }
        }
        "OK".into()
    }
}

/// TP 2.0 address of a unit in the simulated A4. Units without a known address
/// get one that only the gateway's list reveals.
fn sim_tp(addr: u8) -> u8 {
    audi::unit(addr).and_then(|d| d.tp20).unwrap_or(0x40 | (addr & 0x3F))
}

impl Link for SimLink {
    fn send(&mut self, cmd: &str, _timeout: Duration) -> Result<String, String> {
        let c: String = cmd.to_ascii_uppercase().chars().filter(|c| !c.is_whitespace()).collect();
        // Real adapters take a few milliseconds per request.
        std::thread::sleep(Duration::from_millis(if c.starts_with("AT") { 1 } else { 12 }));
        let reply = if let Some(at) = c.strip_prefix("AT") {
            self.at(at)
        } else if let Some(req) = hex_bytes(&c) {
            if self.raw {
                let f = self.frame(self.header as u16, &req);
                let t = self.print(f);
                if t.is_empty() {
                    "NO DATA".into()
                } else {
                    t
                }
            } else if matches!(self.header, 0x7DF | 0x18DB_33F1) {
                let wide = self.model == Model::Etron;
                if self.protocol == 0 && wide {
                    self.protocol = 7;
                }
                let right = if wide { self.protocol == 7 && self.heard(0x18DA_F110) } else { self.protocol != 7 && self.heard(0x7E8) };
                match right.then(|| self.obd(&req)).flatten() {
                    Some(a) => Self::message(&a),
                    None => "NO DATA".into(),
                }
            } else {
                match self.unit_by_uds(self.header).filter(|i| self.unit_ids(*i).is_some_and(|x| self.heard(x.1))) {
                    Some(i) => {
                        let a = self.uds(i, &req);
                        if a.len() > 7 && self.header & !7 != 0x7E0 && self.flow != Some(self.header) {
                            // Without the right flow control only the first frame arrives.
                            Self::message(&a).split('\r').take(2).collect::<Vec<_>>().join("\r")
                        } else {
                            // The engine needs a moment now and then.
                            let busy = if self.units[i].addr == 1 && req[0] == 0x19 { "7F 19 78\r" } else { "" };
                            format!("{busy}{}", Self::message(&a))
                        }
                    }
                    None => "NO DATA".into(),
                }
            }
        } else {
            "?".into()
        };
        Ok(if self.echo { format!("{cmd}\r{reply}") } else { reply })
    }

    fn listen(&mut self, _time: Duration) -> Result<String, String> {
        std::thread::sleep(Duration::from_millis(10));
        let f = std::mem::take(&mut self.late);
        Ok(self.print(f))
    }
}
