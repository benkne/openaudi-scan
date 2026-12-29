//! Talking to an ELM327-compatible adapter: the serial link, the adapter's
//! working modes (OBD-II, UDS, raw CAN frames) and turning its text into bytes.
//! Command set from the public ELM327 datasheet; see PROTOCOL.md.

use std::io::{Read, Write};
use std::time::{Duration, Instant};

pub trait Link: Send {
    /// Sends one command line and returns the adapter's text up to the `>` prompt.
    fn send(&mut self, cmd: &str, timeout: Duration) -> Result<String, String>;
    /// Listens to the bus (ATMA) for a while and returns what was heard.
    fn listen(&mut self, time: Duration) -> Result<String, String>;
}

pub struct SerialLink {
    port: Box<dyn serialport::SerialPort>,
}

impl SerialLink {
    pub fn open(name: &str, baud: u32) -> Result<Self, String> {
        let port = serialport::new(name, baud).timeout(Duration::from_millis(10)).open().map_err(|e| format!("Could not open {name}: {e}"))?;
        Ok(SerialLink { port })
    }

    fn write(&mut self, text: &str) -> Result<(), String> {
        self.port.write_all(text.as_bytes()).map_err(|e| format!("Write failed: {e}"))?;
        let _ = self.port.flush();
        Ok(())
    }

    /// Reads until the prompt or until the time is up. Returns the text and whether the prompt came.
    fn read_for(&mut self, time: Duration) -> Result<(Vec<u8>, bool), String> {
        let start = Instant::now();
        let mut out = Vec::new();
        let mut buf = [0u8; 256];
        loop {
            match self.port.read(&mut buf) {
                Ok(n) if n > 0 => {
                    out.extend_from_slice(&buf[..n]);
                    if out.contains(&b'>') {
                        return Ok((out, true));
                    }
                }
                Ok(_) => {}
                Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => {}
                Err(e) => return Err(format!("Read failed: {e}")),
            }
            if start.elapsed() > time {
                return Ok((out, false));
            }
        }
    }
}

fn clean(raw: &[u8]) -> String {
    // Some clones send stray zero bytes; the datasheet says to ignore them.
    raw.iter().filter(|b| **b != 0 && **b != b'>').map(|b| *b as char).collect()
}

impl Link for SerialLink {
    fn send(&mut self, cmd: &str, timeout: Duration) -> Result<String, String> {
        // Throw away anything left over from an earlier answer.
        let _ = self.port.clear(serialport::ClearBuffer::Input);
        self.write(&format!("{cmd}\r"))?;
        let (out, _) = self.read_for(timeout)?;
        if out.is_empty() {
            return Err("The adapter did not answer (timeout)".into());
        }
        let text = clean(&out);
        // Strip a command echo in case echo is still on.
        Ok(text.trim().trim_start_matches(cmd).trim().to_string())
    }

    fn listen(&mut self, time: Duration) -> Result<String, String> {
        let _ = self.port.clear(serialport::ClearBuffer::Input);
        self.write("ATMA\r")?;
        let (mut out, done) = self.read_for(time)?;
        if !done {
            // Any character stops the monitor.
            self.write("\r")?;
            out.extend(self.read_for(Duration::from_millis(300))?.0);
        }
        Ok(clean(&out).trim().trim_start_matches("ATMA").trim().to_string())
    }
}

/// Adapter text that means "no usable answer".
pub fn error_word(text: &str) -> Option<&'static str> {
    let up = text.to_ascii_uppercase();
    const WORDS: &[(&str, &str)] = &[
        ("NO DATA", "NO DATA"),
        ("UNABLE TO CONNECT", "UNABLE TO CONNECT"),
        ("CAN ERROR", "CAN ERROR"),
        ("CAN NO ACK", "CAN ERROR"),
        ("BUS ERROR", "BUS ERROR"),
        ("BUS BUSY", "BUS BUSY"),
        ("BUFFER FULL", "BUFFER FULL"),
        ("DATA ERROR", "DATA ERROR"),
        ("FB ERROR", "FB ERROR"),
        ("LV RESET", "LOW VOLTAGE RESET"),
        ("STOPPED", "STOPPED"),
        ("ERROR", "ERROR"),
        ("?", "UNKNOWN COMMAND"),
    ];
    WORDS.iter().find(|(w, _)| up.contains(w)).map(|(_, m)| *m)
}

pub fn hex_bytes(s: &str) -> Option<Vec<u8>> {
    let clean: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if clean.is_empty() || !clean.len().is_multiple_of(2) || !clean.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    (0..clean.len()).step_by(2).map(|i| u8::from_str_radix(&clean[i..i + 2], 16).ok()).collect()
}

pub fn to_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect()
}

/// Parses an answer given with headers off (ATH0) and CAN auto-formatting on.
/// Returns one byte vector per message. Multi-frame answers ("014" then
/// "0: ..", "1: ..") are joined and cut to the announced length. "Response
/// pending" frames (7F xx 78) are dropped.
pub fn parse_messages(text: &str) -> Result<Vec<Vec<u8>>, String> {
    if let Some(w) = error_word(text) {
        return Err(w.to_string());
    }
    let mut messages = Vec::new();
    let mut pending = false;
    let mut multi_len: Option<usize> = None;
    let mut multi: Vec<u8> = Vec::new();
    // ELM327 ends lines with CR (ATL0) or CR LF (ATL1).
    for raw in text.split(['\r', '\n']) {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("SEARCHING") || line.starts_with("BUS INIT") {
            continue;
        }
        if let Some((idx, rest)) = line.split_once(':') {
            if idx.trim().len() == 1 && idx.trim().chars().all(|c| c.is_ascii_hexdigit()) {
                if let Some(b) = hex_bytes(rest) {
                    multi.extend(b);
                }
                continue;
            }
        }
        let compact: String = line.chars().filter(|c| !c.is_whitespace()).collect();
        if compact.len() == 3 && compact.chars().all(|c| c.is_ascii_hexdigit()) {
            if let Some(len) = multi_len.take() {
                multi.truncate(len);
                messages.push(std::mem::take(&mut multi));
            }
            multi_len = usize::from_str_radix(&compact, 16).ok();
            multi.clear();
            continue;
        }
        if let Some(b) = hex_bytes(line) {
            if b.len() >= 3 && b[0] == 0x7F && b[2] == 0x78 {
                pending = true;
                continue;
            }
            messages.push(b);
        }
    }
    if let Some(len) = multi_len {
        if multi.len() < len {
            // The adapter lost part of the answer; half a fault list must not look complete.
            return Err("INCOMPLETE ANSWER".into());
        }
        multi.truncate(len);
        messages.push(multi);
    }
    if messages.is_empty() {
        return Err(if pending { "RESPONSE PENDING" } else { "NO DATA" }.into());
    }
    Ok(messages)
}

/// One CAN frame with an 11-bit id.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub id: u16,
    pub data: Vec<u8>,
}

/// Parses raw frames printed with headers on (ATH1) and formatting off (ATCAF0).
pub fn parse_frames(text: &str) -> Result<Vec<Frame>, String> {
    let mut out = Vec::new();
    for line in text.split(['\r', '\n']) {
        let compact: String = line.chars().filter(|c| !c.is_whitespace()).collect();
        // A three-digit id plus whole bytes: always an odd number of digits.
        if compact.len() < 5 || compact.len().is_multiple_of(2) || !compact.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        if let (Ok(id), Some(data)) = (u16::from_str_radix(&compact[..3], 16), hex_bytes(&compact[3..])) {
            out.push(Frame { id, data });
        }
    }
    if out.is_empty() {
        match error_word(text) {
            None | Some("NO DATA") | Some("STOPPED") => {}
            Some(w) => return Err(w.into()),
        }
    }
    Ok(out)
}

/// An address as the adapter wants it: three digits, or eight for 29 bits.
fn hex_id(id: u32) -> String {
    if id > 0x7FF {
        format!("{id:08X}")
    } else {
        format!("{id:03X}")
    }
}

/// Quality words shown next to the adapter's shortest response time.
pub fn ping_rating(ms: f64) -> &'static str {
    match ms {
        m if m <= 15.0 => "Excellent",
        m if m <= 35.0 => "Good",
        m if m <= 70.0 => "Average",
        _ => "Slow",
    }
}

/// Human name for the ATDPN protocol number.
pub fn protocol_name(code: &str) -> &'static str {
    match code.trim().trim_start_matches('A') {
        "1" => "SAE J1850 PWM",
        "2" => "SAE J1850 VPW",
        "3" => "K-line ISO 9141-2",
        "4" => "K-line KWP2000 (5 baud)",
        "5" => "K-line KWP2000 (fast)",
        "6" => "CAN 500 kbit/s, 11 bit",
        "7" => "CAN 500 kbit/s, 29 bit",
        "8" => "CAN 250 kbit/s, 11 bit",
        "9" => "CAN 250 kbit/s, 29 bit",
        "B" => "CAN 500 kbit/s, raw",
        _ => "Unknown protocol",
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Unknown,
    /// OBD-II requests to everyone (7DF).
    Obd,
    /// UDS to one control unit; the adapter joins long answers itself.
    Uds,
    /// UDS and OBD-II with 29-bit addresses, as in the newest cars.
    Wide,
    /// Single CAN frames; TP 2.0 (and ISO-TP on poor clones) is done in this program.
    Raw,
}

pub type Logger = Box<dyn Fn(bool, &str) + Send>;

/// The adapter and what it is currently set to, so settings are only sent when they change.
pub struct Elm {
    link: Box<dyn Link>,
    log: Logger,
    pub quiet: bool,
    mode: Mode,
    header: u32,
    filter: Option<u32>,
    /// The car only speaks K-line: leave the adapter in the protocol it found.
    pub kline: bool,
    /// The car answers OBD-II requests only at 29-bit addresses.
    wide_obd: bool,
    /// The clone lacks programmable flow control, so ISO-TP is done here.
    pub soft_isotp: bool,
}

const T_AT: Duration = Duration::from_millis(2000);
const T_REQ: Duration = Duration::from_millis(4000);
/// Pause before a request is repeated after "CAN ERROR".
const CAN_ERROR_PAUSE: Duration = Duration::from_millis(100);
/// Longest silence inside an answer (ISO-TP).
const FRAME_WAIT: Duration = Duration::from_millis(1000);
/// How long a unit may take after "still working" (UDS).
const PENDING_WAIT: Duration = Duration::from_millis(6000);
/// Longest message ISO-TP can carry.
const MAX_MESSAGE: usize = 4095;
/// Our flow control: no limit on frames, 5 ms between them.
const FLOW: [u8; 3] = [0x30, 0x00, 0x05];

impl Elm {
    pub fn new(link: Box<dyn Link>, log: Logger) -> Self {
        Elm { link, log, quiet: false, mode: Mode::Unknown, header: 0, filter: None, kline: false, wide_obd: false, soft_isotp: false }
    }

    /// Forgets the remembered settings, e.g. after a raw command from the terminal.
    pub fn forget(&mut self) {
        self.mode = Mode::Unknown;
        self.header = 0;
        self.filter = None;
    }

    pub fn cmd(&mut self, c: &str, timeout: Duration) -> Result<String, String> {
        if !self.quiet {
            (self.log)(true, c);
        }
        let r = self.link.send(c, timeout);
        if !self.quiet {
            (self.log)(false, r.as_deref().unwrap_or_else(|e| e));
        }
        r
    }

    /// A request to the car. After "CAN ERROR" it is sent once more.
    fn ask(&mut self, hex: &str, timeout: Duration) -> Result<String, String> {
        let r = self.cmd(hex, timeout)?;
        if error_word(&r) != Some("CAN ERROR") {
            return Ok(r);
        }
        std::thread::sleep(CAN_ERROR_PAUSE);
        self.cmd(hex, timeout)
    }

    /// A setting. Returns whether the adapter knows it.
    pub fn at(&mut self, c: &str) -> Result<bool, String> {
        Ok(error_word(&self.cmd(c, T_AT)?).is_none())
    }

    fn enter(&mut self, mode: Mode) -> Result<(), String> {
        if self.mode == mode {
            return Ok(());
        }
        let had = self.mode;
        self.mode = Mode::Unknown;
        match mode {
            Mode::Obd | Mode::Uds | Mode::Wide => {
                if mode == Mode::Wide || !matches!(had, Mode::Obd | Mode::Uds) {
                    self.at(if mode == Mode::Wide { "ATSP7" } else { "ATSP6" })?;
                    self.at("ATCAF1")?;
                    self.at("ATCFC1")?;
                    self.at("ATH0")?;
                    self.at("ATS1")?;
                    self.at("ATAT1")?;
                    self.at("ATST32")?;
                    self.header = 0;
                    self.filter = None;
                }
                if mode == Mode::Obd {
                    self.at("ATFCSM0")?;
                }
            }
            Mode::Raw => {
                // User CAN: 11 bit, variable length, no formatting, 500 kbit/s.
                if self.at("ATPBC001")? {
                    self.at("ATSPB")?;
                } else {
                    self.at("ATSP6")?;
                    self.at("ATV1")?;
                }
                self.at("ATCAF0")?;
                // A TP 2.0 frame can look like an ISO-TP first frame; the adapter must not answer it.
                self.at("ATCFC0")?;
                self.at("ATH1")?;
                self.at("ATS0")?;
                self.at("ATAT0")?;
                // 12 x 4 ms: shorter than the 100 ms the control unit waits for our acknowledge.
                self.at("ATST0C")?;
                self.header = 0;
                self.filter = None;
            }
            Mode::Unknown => {}
        }
        self.mode = mode;
        Ok(())
    }

    fn set_header(&mut self, id: u32) -> Result<(), String> {
        if self.header != id {
            if id > 0x7FF {
                // The first five bits are a setting of their own.
                self.at(&format!("ATCP{:02X}", id >> 24))?;
                self.at(&format!("ATSH{:06X}", id & 0xFF_FFFF))?;
            } else {
                self.at(&format!("ATSH{id:03X}"))?;
            }
            self.header = id;
        }
        Ok(())
    }

    fn set_filter(&mut self, id: u32) -> Result<(), String> {
        if self.filter != Some(id) {
            self.at(&format!("ATCRA{}", hex_id(id)))?;
            self.filter = Some(id);
        }
        Ok(())
    }

    /// An OBD-II request; every emission-related unit may answer.
    pub fn obd(&mut self, hex: &str) -> Result<Vec<Vec<u8>>, String> {
        if self.wide_obd {
            self.enter(Mode::Wide)?;
            if self.header != 0x18DB_33F1 {
                self.at("ATFCSM0")?;
                self.set_header(0x18DB_33F1)?;
                // Every emission-related unit may answer: 18DAF1xx.
                self.at("ATCM1FFFFF00")?;
                self.at("ATCF18DAF100")?;
                self.filter = None;
            }
        } else if !self.kline {
            self.enter(Mode::Obd)?;
            if self.header != 0x7DF {
                self.set_header(0x7DF)?;
                if !self.at("ATCRA")? {
                    // Many clones reject a bare ATCRA; accept the OBD-II reply ids 7E8-7EF instead.
                    self.at("ATCM7F8")?;
                    self.at("ATCF7E8")?;
                }
                self.filter = None;
            }
        }
        parse_messages(&self.ask(hex, T_REQ)?)
    }

    /// Takes over a car that was found on another protocol (its ATDPN number) than CAN 500 with 11 bits.
    pub fn use_found_protocol(&mut self, code: &str) {
        self.wide_obd = code.trim().trim_start_matches('A') == "7";
        self.kline = !self.wide_obd;
        self.mode = Mode::Unknown;
    }

    /// A UDS request to one control unit. Returns the final answer (a refusal is an answer too).
    pub fn uds(&mut self, tx: u32, rx: u32, req: &[u8]) -> Result<Vec<u8>, String> {
        let wide = tx > 0x7FF;
        let by_hand = |s: &mut Self| {
            if wide {
                return Err("this adapter cannot do that with 29-bit addresses".into());
            }
            s.isotp(tx as u16, rx as u16, req)
        };
        if self.soft_isotp {
            return by_hand(self);
        }
        self.enter(if wide { Mode::Wide } else { Mode::Uds })?;
        if self.header != tx {
            self.set_header(tx)?;
            self.set_filter(rx)?;
            // Audi units answer on tx + 6A, so the adapter has to be told where to send flow control.
            let ok = self.at(&format!("ATFCSH{}", hex_id(tx)))? && self.at(&format!("ATFCSD{}", to_hex(&FLOW)))? && self.at("ATFCSM1")?;
            if !ok {
                self.soft_isotp = true;
                return by_hand(self);
            }
        }
        if req.len() > 7 {
            // A plain ELM327 can only send single frames.
            return by_hand(self);
        }
        let hex = to_hex(req);
        let mut res = self.ask(&hex, T_REQ).and_then(|t| parse_messages(&t));
        if matches!(&res, Err(e) if e == "RESPONSE PENDING") {
            // The unit needs longer: wait a full second instead of the adaptive time.
            self.at("ATAT0")?;
            self.at("ATSTFF")?;
            let start = Instant::now();
            while matches!(&res, Err(e) if e == "RESPONSE PENDING") && start.elapsed() < PENDING_WAIT {
                res = self.ask(&hex, PENDING_WAIT).and_then(|t| parse_messages(&t));
            }
            self.at("ATAT1")?;
            self.at("ATST32")?;
        }
        res?.into_iter().next().ok_or_else(|| "NO DATA".to_string())
    }

    /// Sends one CAN frame and returns the frames heard before the adapter's timeout.
    pub fn xfer(&mut self, id: u16, rx: u16, data: &[u8]) -> Result<Vec<Frame>, String> {
        self.enter(Mode::Raw)?;
        self.set_filter(rx as u32)?;
        self.set_header(id as u32)?;
        parse_frames(&self.ask(&to_hex(data), T_REQ)?)
    }

    /// Listens for frames from `rx` without sending.
    pub fn hear(&mut self, rx: u16, time: Duration) -> Result<Vec<Frame>, String> {
        self.enter(Mode::Raw)?;
        self.set_filter(rx as u32)?;
        if !self.quiet {
            (self.log)(true, "ATMA");
        }
        let t = self.link.listen(time);
        if !self.quiet {
            (self.log)(false, t.as_deref().unwrap_or_else(|e| e));
        }
        parse_frames(&t?)
    }

    /// ISO 15765-2 done in this program, frame by frame.
    pub fn isotp(&mut self, tx: u16, rx: u16, req: &[u8]) -> Result<Vec<u8>, String> {
        let pad = |mut v: Vec<u8>| {
            v.resize(8, 0x55);
            v
        };
        if req.len() > MAX_MESSAGE {
            return Err("The message is too long".into());
        }
        let mut queue: std::collections::VecDeque<Frame>;
        if req.len() <= 7 {
            let mut f = vec![req.len() as u8];
            f.extend(req);
            queue = self.xfer(tx, rx, &pad(f))?.into();
        } else {
            let mut f = vec![0x10 | (req.len() >> 8) as u8, req.len() as u8];
            f.extend(&req[..6]);
            let fc = self.xfer(tx, rx, &pad(f))?;
            if !fc.iter().any(|x| x.data.first().is_some_and(|b| b & 0xF0 == 0x30)) {
                return Err("NO DATA".into());
            }
            queue = Default::default();
            for (i, c) in req[6..].chunks(7).enumerate() {
                let mut f = vec![0x20 | ((i as u8 + 1) & 0x0F)];
                f.extend(c);
                queue.extend(self.xfer(tx, rx, &pad(f))?);
            }
        }
        let (mut last, mut wait) = (Instant::now(), FRAME_WAIT);
        let (mut buf, mut len, mut next) = (Vec::new(), 0usize, 1u8);
        loop {
            while let Some(f) = queue.pop_front() {
                let Some(&pci) = f.data.first() else { continue };
                last = Instant::now();
                match pci >> 4 {
                    0 => {
                        let n = (pci & 0x0F) as usize;
                        let msg = f.data.get(1..1 + n).unwrap_or(&[]).to_vec();
                        if msg.len() >= 3 && msg[0] == 0x7F && msg[2] == 0x78 {
                            wait = PENDING_WAIT;
                            continue;
                        }
                        if !msg.is_empty() {
                            return Ok(msg);
                        }
                    }
                    1 if f.data.len() == 8 => {
                        len = ((pci as usize & 0x0F) << 8) | f.data[1] as usize;
                        buf = f.data[2..].to_vec();
                        next = 1;
                        wait = FRAME_WAIT;
                        queue.extend(self.xfer(tx, rx, &pad(FLOW.to_vec()))?);
                    }
                    2 if len > 0 => {
                        if pci & 0x0F != next {
                            return Err("INCOMPLETE ANSWER".into());
                        }
                        next = (next + 1) & 0x0F;
                        buf.extend(&f.data[1..]);
                        if buf.len() >= len {
                            buf.truncate(len);
                            return Ok(buf);
                        }
                    }
                    _ => {}
                }
            }
            if last.elapsed() > wait {
                return Err(if len > 0 { "INCOMPLETE ANSWER" } else { "NO DATA" }.into());
            }
            queue.extend(self.hear(rx, Duration::from_millis(150))?);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_frame_vin() {
        let t = "014\r0: 49 02 01 57 41 55\r1: 5A 5A 5A 38 45 38 37\r2: 41 30 30 30 30 30 31";
        let m = parse_messages(t).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].len(), 20);
        assert_eq!(&m[0][3..6], b"WAU");
    }

    #[test]
    fn single_and_pending() {
        let m = parse_messages("7F 19 78\r59 02 FF 04 20 00 2F").unwrap();
        assert_eq!(m, vec![vec![0x59, 0x02, 0xFF, 0x04, 0x20, 0x00, 0x2F]]);
        assert!(parse_messages("NO DATA").is_err());
        assert_eq!(parse_messages("7F 19 78").unwrap_err(), "RESPONSE PENDING");
        assert_eq!(parse_messages("014\r0: 49 02 01 57 41 55").unwrap_err(), "INCOMPLETE ANSWER");
    }

    #[test]
    fn raw_frames() {
        let want = vec![Frame { id: 0x300, data: vec![0xB1] }, Frame { id: 0x300, data: vec![0x10, 0x00, 0x02, 0x50, 0x89] }];
        assert_eq!(parse_frames("300B1\r3001000025089").unwrap(), want);
        assert_eq!(parse_frames("300 B1\r300 10 00 02 50 89\rSTOPPED").unwrap(), want);
        assert!(parse_frames("NO DATA").unwrap().is_empty());
        assert!(parse_frames("CAN ERROR").is_err());
    }

    struct Flaky {
        fails: u32,
        asked: std::sync::Arc<std::sync::atomic::AtomicU32>,
    }

    impl Link for Flaky {
        fn send(&mut self, cmd: &str, _: Duration) -> Result<String, String> {
            if cmd.starts_with("AT") {
                return Ok("OK".into());
            }
            self.asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if self.fails > 0 {
                self.fails -= 1;
                return Ok("CAN ERROR".into());
            }
            Ok("41 0C 0C 30".into())
        }
        fn listen(&mut self, _: Duration) -> Result<String, String> {
            Ok(String::new())
        }
    }

    /// After "CAN ERROR" a request is repeated once, not more.
    #[test]
    fn can_error_is_retried_once() {
        for (fails, good) in [(0, true), (1, true), (2, false)] {
            let asked = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
            let mut e = Elm::new(Box::new(Flaky { fails, asked: asked.clone() }), Box::new(|_, _| {}));
            assert_eq!(e.obd("010C").is_ok(), good);
            assert_eq!(asked.load(std::sync::atomic::Ordering::Relaxed), 1 + fails.min(1));
        }
        assert!(Elm::new(Box::new(Flaky { fails: 0, asked: Default::default() }), Box::new(|_, _| {})).isotp(0x710, 0x77A, &[0; 4096]).is_err());
    }
}
