//! What is specific to Audi: control unit addresses, vehicle identification,
//! the older VAG fault numbers and the measuring block formulas.
//! Everything here is public community knowledge or an ISO standard; which is
//! which, and what is estimated, is listed in PROTOCOL.md.

/// One control unit the program knows how to ask for.
pub struct UnitDef {
    /// The two-digit address used in every Audi workshop (01 = engine).
    pub addr: u8,
    pub name: &'static str,
    /// UDS request id on CAN, for cars from about 2008.
    pub uds: Option<u16>,
    /// TP 2.0 address, for cars from about 2003 to 2010.
    pub tp20: Option<u8>,
    /// Where it sits on the car drawing, from the left and from the front (0 to 1).
    pub pos: (f32, f32),
}

const fn u(addr: u8, name: &'static str, uds: u16, tp20: u8, x: f32, y: f32) -> UnitDef {
    UnitDef { addr, name, uds: if uds == 0 { None } else { Some(uds) }, tp20: if tp20 == 0 { None } else { Some(tp20) }, pos: (x, y) }
}

pub const UNITS: &[UnitDef] = &[
    u(0x01, "Engine", 0x7E0, 0x01, 0.50, 0.115),
    u(0x02, "Transmission", 0x7E1, 0x02, 0.50, 0.225),
    u(0x03, "Brakes (ABS / ESP)", 0x713, 0x03, 0.27, 0.205),
    u(0x05, "Keyless entry and start", 0x732, 0, 0.73, 0.415),
    u(0x08, "Climate control", 0x746, 0x08, 0.62, 0.345),
    u(0x09, "Central electrics", 0x70E, 0x20, 0.25, 0.300),
    u(0x10, "Parking aid", 0x70A, 0, 0.50, 0.955),
    u(0x13, "Distance control", 0x757, 0, 0.62, 0.045),
    u(0x15, "Airbags", 0x715, 0x05, 0.50, 0.480),
    u(0x16, "Steering column", 0x70C, 0, 0.33, 0.405),
    u(0x17, "Instrument cluster", 0x714, 0x07, 0.38, 0.345),
    u(0x19, "Gateway", 0x710, 0x1F, 0.50, 0.345),
    u(0x22, "All-wheel drive", 0x70F, 0, 0.50, 0.800),
    u(0x36, "Driver's seat", 0x74C, 0, 0.35, 0.540),
    u(0x42, "Driver's door", 0x74A, 0x22, 0.13, 0.470),
    u(0x44, "Power steering", 0x712, 0x09, 0.36, 0.270),
    u(0x46, "Comfort system", 0x70D, 0x21, 0.66, 0.700),
    u(0x51, "Electric drive", 0x7E6, 0, 0.50, 0.165),
    u(0x52, "Passenger's door", 0x74B, 0x23, 0.87, 0.470),
    u(0x53, "Parking brake", 0x752, 0, 0.36, 0.800),
    u(0x55, "Headlight range", 0x754, 0, 0.24, 0.085),
    u(0x56, "Radio", 0, 0, 0.62, 0.415),
    u(0x5F, "Infotainment", 0x773, 0, 0.50, 0.415),
    u(0x62, "Rear left door", 0, 0x24, 0.13, 0.645),
    u(0x65, "Tyre pressure", 0x70B, 0, 0.30, 0.700),
    u(0x69, "Trailer", 0x747, 0, 0.36, 0.920),
    u(0x72, "Rear right door", 0, 0x25, 0.87, 0.645),
    u(0x75, "Emergency call / telematics", 0x767, 0, 0.66, 0.800),
    u(0x8C, "High-voltage battery", 0x7E5, 0, 0.50, 0.610),
    u(0xA5, "Front camera", 0x74F, 0, 0.62, 0.270),
    u(0xC5, "Heat management", 0x742, 0, 0.38, 0.165),
    u(0xC6, "On-board charger", 0x744, 0, 0.73, 0.860),
];

/// Units that newer electric cars reach only at 29-bit addresses: node number and name.
/// They have no workshop address here, so the node number stands in for it.
pub const NODES: &[(u8, &str)] =
    &[(0x76, "Electric drive (node 76)"), (0x77, "Transmission (node 77)"), (0x7B, "High-voltage battery (node 7B)"), (0xB9, "Voltage converter (node B9)")];

/// Request and reply address of such a node.
pub fn node_ids(node: u8) -> (u32, u32) {
    (0x17FC_0000 | node as u32, 0x17FE_0000 | node as u32)
}

pub fn unit(addr: u8) -> Option<&'static UnitDef> {
    UNITS.iter().find(|u| u.addr == addr)
}

/// Reply id for a UDS request id: +8 for the two emission units, +6A for all others.
pub fn uds_reply(tx: u16) -> u16 {
    if tx & 0x7F8 == 0x7E0 {
        tx + 8
    } else {
        tx + 0x6A
    }
}

/// Audi model from the 7th and 8th VIN character.
pub fn vin_model(vin: &str) -> Option<&'static str> {
    Some(match vin.get(6..8)? {
        "8L" | "8P" | "8V" | "8Y" | "GY" | "FM" => "A3",
        "8X" | "GB" => "A1",
        "8D" | "8E" | "8H" | "8K" | "8W" | "F4" | "FL" => "A4",
        "8T" | "8F" | "F5" => "A5",
        "4B" | "4F" => "A6",
        "4G" | "4K" | "F2" | "FC" => "A6 / A7",
        "4D" | "4E" | "4H" | "4N" | "F8" => "A8",
        "8U" | "F3" => "Q3",
        "8R" | "FY" | "FP" => "Q5",
        "4L" | "4M" => "Q7",
        "F1" => "Q8",
        "FZ" => "Q4 e-tron",
        "FW" => "e-tron GT",
        "GA" => "Q2",
        "GE" => "e-tron",
        "8N" | "8J" | "FV" => "TT",
        "42" | "4S" => "R8",
        _ => return None,
    })
}

pub fn vin_maker(vin: &str) -> &'static str {
    match vin.get(0..3).unwrap_or("") {
        "WAU" | "TRU" | "WA1" | "WUA" | "93U" | "93V" | "WU1" => "Audi",
        "WVW" | "WV1" | "WV2" | "WVG" | "3VW" | "1VW" => "Volkswagen",
        "TMB" => "Skoda",
        "VSS" => "Seat",
        "" => "Unknown maker",
        _ => "Not an Audi",
    }
}

/// A fault number from an older unit (KWP2000, two bytes) as `(code, text)`.
/// Engine-type numbers map to standard P-codes; the rest are five-digit VAG numbers.
/// Later engine and transmission units (`powertrain`) already send standard codes.
pub fn vag_fault(raw: u16, powertrain: bool) -> (String, String) {
    let p = match raw {
        // Old numbering: decimal, P0000 starts at 16384, P1000 at 17408, P2000 at 18432, P3000 at 19456.
        16384..=17407 => Some(format!("P{:04}", raw - 16384)),
        17408..=18431 => Some(format!("P{:04}", raw - 16408)),
        18432..=19455 => Some(format!("P{:04}", raw - 16432)),
        19456..=20479 => Some(format!("P{:04}", raw - 16456)),
        _ => None,
    };
    if let Some(c) = p {
        let t = crate::obd::dtc_description(&c);
        return (c, t);
    }
    if (raw >= 0xC000 && raw != 0xFFFF) || (powertrain && raw < 0x4000) {
        let c = crate::obd::decode_dtc((raw >> 8) as u8, raw as u8);
        let t = crate::obd::dtc_description(&c);
        return (c, t);
    }
    let text = VAG_TEXTS.iter().find(|t| t.0 == raw).map(|t| t.1).unwrap_or("No public description for this number");
    (format!("{raw:05}"), text.to_string())
}

/// Common five-digit fault numbers, worded by us.
const VAG_TEXTS: &[(u16, &str)] = &[
    (283, "Wheel speed sensor, front left"),
    (285, "Wheel speed sensor, front right"),
    (287, "Wheel speed sensor, rear right"),
    (290, "Wheel speed sensor, rear left"),
    (532, "Supply voltage"),
    (588, "Driver's airbag igniter"),
    (589, "Passenger's airbag igniter 1"),
    (591, "Driver's seat belt switch"),
    (778, "Steering angle sensor"),
    (779, "Outside temperature sensor"),
    (787, "Fresh air intake temperature sensor"),
    (792, "Air conditioning pressure sensor"),
    (1044, "Control unit coded incorrectly"),
    (1130, "ABS operation, implausible signal"),
    (1217, "Driver's side airbag igniter"),
    (1218, "Passenger's side airbag igniter"),
    (1276, "ABS hydraulic pump"),
    (1304, "Radio, no communication"),
    (1312, "Drivetrain data bus"),
    (1314, "Engine control unit, no communication"),
    (1315, "Transmission control unit, no communication"),
    (1316, "Brake control unit, no communication"),
    (1317, "Instrument cluster, no communication"),
    (1321, "Airbag control unit, no communication"),
    (1330, "Comfort control unit, no communication"),
    (1331, "Driver's door control unit, no communication"),
    (1332, "Passenger's door control unit, no communication"),
    (1333, "Rear left door control unit, no communication"),
    (1334, "Rear right door control unit, no communication"),
    (1336, "Comfort data bus"),
    (65535, "Control unit defective (internal memory error)"),
];

/// Status byte of a KWP2000 fault (ISO 14230-3): symptom, storage state, lamp.
pub fn kwp_status(s: u8) -> Vec<&'static str> {
    let mut v = Vec::new();
    match s & 0x0F {
        1 => v.push("Above the upper limit"),
        2 => v.push("Below the lower limit"),
        4 => v.push("No signal"),
        8 => v.push("Implausible signal"),
        _ => {}
    }
    match (s >> 5) & 3 {
        1 => v.push("Not present now"),
        2 => v.push("Intermittent"),
        3 => v.push("Present now"),
        _ => {}
    }
    if s & 0x80 != 0 {
        v.push("Warning lamp on");
    }
    v
}

/// One field of a measuring block: number (if it has one), text to show, unit.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub num: Option<f64>,
    pub text: String,
    pub unit: &'static str,
}

/// Decodes one three-byte field: formula number and two data bytes.
pub fn measuring(kind: u8, a: u8, b: u8) -> Reading {
    let (x, y) = (a as f64, b as f64);
    let ab = x * 256.0 + y;
    let n = |v: f64, digits: usize, unit: &'static str| Reading { num: Some(v), text: format!("{v:.digits$}"), unit };
    let t = |s: String| Reading { num: None, text: s, unit: "" };
    match kind {
        1 => n(x * y / 5.0, 0, "rpm"),
        2 => n(x * y * 0.002, 1, "%"),
        3 => n(x * y * 0.002, 1, "°"),
        4 => n((y - 127.0).abs() * 0.01 * x, 1, if b > 127 { "° ATDC" } else { "° BTDC" }),
        5 => n(x * (y - 100.0) * 0.1, 1, "°C"),
        6 => n(x * y * 0.001, 2, "V"),
        7 => n(x * y * 0.01, 0, "km/h"),
        8 => n(x * y * 0.1, 1, ""),
        9 => n((y - 127.0) * 0.02 * x, 1, "°"),
        10 => t(if b == 0 { "Cold" } else { "Warm" }.into()),
        11 => n(0.0001 * x * (y - 128.0) + 1.0, 3, "λ factor"),
        12 => n(x * y * 0.001, 2, "Ω"),
        13 => n((y - 127.0) * 0.001 * x, 2, "mm"),
        14 => n(x * y * 0.005, 2, "bar"),
        15 => n(x * y * 0.01, 2, "ms"),
        16 => t(format!("{:08b}", a & b)),
        17 => t([a, b].iter().map(|c| if c.is_ascii_graphic() { *c as char } else { ' ' }).collect()),
        18 => n(x * y * 0.04, 0, "mbar"),
        19 => n(x * y * 0.01, 1, "l"),
        20 => n(x * (y - 128.0) / 128.0, 1, "%"),
        21 => n(x * y * 0.001, 3, "V"),
        22 => n(x * y * 0.001, 2, "ms"),
        23 => n(y / 256.0 * x, 1, "%"),
        24 => n(x * y * 0.001, 2, "A"),
        25 => n(y * 1.421 + x / 182.0, 2, "g/s"),
        26 => n(y - x, 0, "°C"),
        27 => n((y - 128.0).abs() * 0.01 * x, 1, if b < 128 { "° ATDC" } else { "° BTDC" }),
        28 => n(y - x, 0, ""),
        29 => t(if b < a { "Map 1" } else { "Map 2" }.into()),
        30 => n(y / 12.0 * x, 1, "° crank"),
        31 => n(y / 2560.0 * x, 1, "°C"),
        32 => n(b as i8 as f64, 0, ""),
        33 => n(if a == 0 { 100.0 * y } else { 100.0 * y / x }, 1, "%"),
        34 => n((y - 128.0) * 0.01 * x, 1, "kW"),
        35 => n(x * y * 0.01, 1, "l/h"),
        36 => n(x * 2560.0 + y * 10.0, 0, "km"),
        38 => n((y - 128.0) * 0.001 * x, 2, "° crank"),
        39 => n(y / 256.0 * x, 1, "mg/stroke"),
        40 => n(y * 0.1 + 25.5 * x - 400.0, 1, "A"),
        41 => n(y + x * 255.0, 0, "Ah"),
        42 => n(y * 0.1 + 25.5 * x - 400.0, 1, "kW"),
        43 => n(y * 0.1 + 25.5 * x, 1, "V"),
        44 => t(format!("{a:02}:{b:02}")),
        45 => n(x * y * 0.001, 3, ""),
        46 => n((x * y - 3200.0) * 0.0027, 2, "° crank"),
        47 => n((y - 128.0) * x, 0, "ms"),
        48 => n(y + x * 255.0, 0, ""),
        49 => n(y / 4.0 * x * 0.1, 1, "mg/stroke"),
        50 => n(if a == 0 { 0.0 } else { (y - 128.0) / (0.01 * x) }, 0, "mbar"),
        51 => n((y - 128.0) / 255.0 * x, 1, "mg/stroke"),
        52 => n(y * 0.02 * x - x, 1, "Nm"),
        53 => n((y - 128.0) * 1.4222 + 0.006 * x, 1, "g/s"),
        54 | 56 => n(ab, 0, ""),
        55 => n(x * y / 200.0, 1, "s"),
        57 => n(ab + 65536.0, 0, ""),
        59 => n(ab / 32768.0, 3, ""),
        60 => n(ab * 0.01, 2, "s"),
        61 => n(if a == 0 { y - 128.0 } else { (y - 128.0) / x }, 2, ""),
        62 => n(0.256 * x * y, 1, "S"),
        64 => n(x + y, 0, "Ω"),
        65 => n(0.01 * x * (y - 127.0), 2, "mm"),
        66 => n(x * y / 511.12, 2, "V"),
        67 => n(640.0 * x + y * 2.5, 1, "°"),
        68 => n(ab / 7.365, 1, "°/s"),
        69 => n(ab * 0.3254, 1, "bar"),
        70 => n(ab * 0.192, 2, "m/s²"),
        _ => t(format!("{a:02X} {b:02X}")),
    }
}

/// Splits the answer to "read measuring block" (`61 <block> ...`) into its fields.
pub fn measuring_block(answer: &[u8]) -> Option<Vec<Reading>> {
    if answer.first() != Some(&0x61) || answer.len() < 5 {
        return None;
    }
    // Formula 37 with zeros and formula 0 mark unused fields.
    Some(answer[2..].chunks_exact(3).map(|c| if c[0] == 0 { Reading { num: None, text: "–".into(), unit: "" } } else { measuring(c[0], c[1], c[2]) }).collect())
}

/// Part number, software version and name from a KWP2000 identification (`5A 9B ...`).
pub fn kwp_identity(answer: &[u8]) -> Option<(String, String, String)> {
    if answer.first() != Some(&0x5A) || answer.len() < 18 {
        return None;
    }
    let text = |b: &[u8]| b.iter().filter(|c| (0x20..0x7F).contains(*c)).map(|c| *c as char).collect::<String>().trim().to_string();
    // The name is the text at the end; the bytes between are coding data without a public layout.
    let tail = &answer[18..];
    let from = tail.iter().rposition(|c| !(0x20..0x7F).contains(c)).map_or(0, |i| i + 1);
    Some((text(&answer[2..14]), text(&answer[14..18]), text(&tail[from..])))
}

/// Gateway list of fitted units (`5A 9F` + 4 bytes each: workshop address, TP 2.0 address, two status bytes).
/// Only trusted when it says that unit 01 sits at TP 2.0 address 01.
pub fn gateway_list(answer: &[u8]) -> Option<Vec<(u8, u8)>> {
    if answer.first() != Some(&0x5A) || answer.get(1) != Some(&0x9F) {
        return None;
    }
    let l: Vec<(u8, u8)> = answer[2..].chunks_exact(4).map(|c| (c[0], c[1])).collect();
    l.contains(&(0x01, 0x01)).then_some(l)
}

/// Names of values that have the same number in every UDS unit (mostly ISO 14229-1).
pub fn data_name(id: u16) -> Option<&'static str> {
    Some(match id {
        0x0600 => "Coding",
        0xF180 => "Boot software",
        0xF181 => "Application software",
        0xF182 => "Application data",
        0xF186 => "Active session",
        0xF187 => "Part number",
        0xF188 => "Software part number",
        0xF189 => "Software version",
        0xF18A => "Supplier",
        0xF18B => "Date of manufacture",
        0xF18C => "Serial number",
        0xF190 => "Vehicle identification number (VIN)",
        0xF191 => "Hardware part number",
        0xF192 => "Supplier's hardware number",
        0xF193 => "Supplier's hardware version",
        0xF194 => "Supplier's software number",
        0xF195 => "Supplier's software version",
        0xF197 => "System name",
        0xF198 => "Workshop code of the last change",
        0xF199 => "Date of the last programming",
        0xF19E => "Data set name",
        _ => return None,
    })
}

/// Why a control unit said no (ISO 14229 / ISO 14230).
pub fn refusal(answer: &[u8]) -> Option<String> {
    if answer.len() < 3 || answer[0] != 0x7F {
        return None;
    }
    let why = match answer[2] {
        0x10 => "general refusal",
        0x11 => "the unit does not know this service",
        0x12 => "the unit does not know this function",
        0x13 => "wrong length",
        0x22 => "conditions not met (ignition on, engine off?)",
        0x31 => "value not accepted",
        0x33 => "access denied, a login code is needed",
        0x35 => "wrong login code",
        0x36 => "too many attempts",
        0x37 => "wait before the next attempt",
        0x7E | 0x7F => "not possible in this session",
        _ => "refused",
    };
    Some(format!("{why} ({:02X})", answer[2]))
}

/// Year, month, day (UTC) of a number of seconds since 1970.
pub fn civil_date(secs: u64) -> (i64, u32, u32) {
    let z = (secs / 86400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fault_numbers() {
        assert_eq!(vag_fault(16804, true).0, "P0420");
        assert_eq!(vag_fault(17978, true).0, "P1570");
        assert_eq!(vag_fault(18432, true).0, "P2000");
        assert_eq!(vag_fault(49441, false).0, "U0121");
        assert_eq!(vag_fault(1314, false).0, "01314");
        assert_eq!(vag_fault(768, true).0, "P0300");
        assert_eq!(kwp_status(0x64), ["No signal", "Present now"]);
        assert_eq!(kwp_status(0xA8), ["Implausible signal", "Not present now", "Warning lamp on"]);
    }

    #[test]
    fn formulas() {
        assert_eq!(measuring(1, 40, 105).num, Some(840.0));
        assert_eq!(measuring(5, 10, 190).num, Some(90.0));
        assert_eq!(measuring(6, 100, 141).text, "14.10");
        assert_eq!((measuring(29, 5, 4).text.as_str(), measuring(29, 5, 5).text.as_str()), ("Map 1", "Map 2"));
        for (kind, a, b, want) in [
            (30, 6, 24, 12.0),
            (32, 0, 255, -1.0),
            (32, 0, 5, 5.0),
            (38, 100, 138, 1.0),
            (40, 16, 20, 10.0),
            (42, 16, 0, 8.0),
            (43, 1, 5, 26.0),
            (45, 10, 100, 1.0),
            (46, 32, 100, 0.0),
            (48, 1, 2, 257.0),
            (57, 1, 0, 65792.0),
            (61, 0, 130, 2.0),
            (61, 4, 136, 2.0),
            (62, 10, 100, 256.0),
            (67, 1, 4, 650.0),
            (69, 0, 10, 3.254),
            (70, 0, 100, 19.2),
        ] {
            let v = measuring(kind, a, b).num.unwrap();
            assert!((v - want).abs() < 1e-6, "formula {kind}: {v}");
        }
        assert_eq!(measuring_block(&[0x61, 1, 1, 40, 105, 5, 10, 190, 0, 0, 0]).unwrap().len(), 3);
    }

    #[test]
    fn identity_and_dates() {
        let mut a = vec![0x5A, 0x9B];
        a.extend(b"8E0906018CA 0010\x03\x00\x12\x34\x00\x00\x00\x00\x00\x001.8T R4/5VT   ");
        assert_eq!(kwp_identity(&a).unwrap(), ("8E0906018CA".into(), "0010".into(), "1.8T R4/5VT".into()));
        assert_eq!(civil_date(0), (1970, 1, 1));
        assert_eq!(civil_date(1_709_164_800), (2024, 2, 29));
        assert_eq!(vin_model("WAUZZZ8V6EA000002"), Some("A3"));
        assert_eq!(uds_reply(0x710), 0x77A);
        assert_eq!(uds_reply(0x7E0), 0x7E8);
    }

    #[test]
    fn addresses_are_unique() {
        for (i, a) in UNITS.iter().enumerate() {
            for b in &UNITS[i + 1..] {
                assert_ne!(a.addr, b.addr);
                assert!(a.uds.is_none() || a.uds != b.uds);
                assert!(a.tp20.is_none() || a.tp20 != b.tp20);
            }
        }
    }
}
