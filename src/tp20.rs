//! VW TP 2.0, the transport used by Audi control units on CAN before UDS
//! (about 2003 to 2010). It carries KWP2000 messages. Handshake bytes and
//! times are listed with their sources in PROTOCOL.md.

use crate::elm::{Elm, Frame};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Our side of the channel parameters: block of 15, 100 ms for an acknowledge, 5 ms between frames.
pub const PARAMS: [u8; 6] = [0xA0, 0x0F, 0x8A, 0xFF, 0x32, 0xFF];
/// The CAN id we ask a unit to answer on.
const ANSWER_ID: u16 = 0x300;
/// How long a unit has to answer a channel request.
const SETUP_WAIT: Duration = Duration::from_millis(99);
/// How often the channel parameters are sent until the unit confirms them, and for how long in all.
const PARAMS_AGAIN: Duration = Duration::from_millis(100);
const PARAMS_LIMIT: Duration = Duration::from_millis(1000);
/// How long to wait for a missing acknowledge before sending again.
const ACK_WAIT: Duration = Duration::from_millis(110);
/// A frame is sent this many times at most.
const FRAME_TRIES: u32 = 3;
/// Pause after "taken, but not ready for more".
const NOT_READY: Duration = Duration::from_millis(100);
/// Pause before a message starts again because the unit lost it, and how often it may start.
const MESSAGE_AGAIN: Duration = Duration::from_millis(650);
const MESSAGE_TRIES: u32 = 5;
/// Silence that ends a wait for an answer.
const ANSWER_WAIT: Duration = Duration::from_millis(2500);
/// The same after the unit said "still working".
const PENDING_WAIT: Duration = Duration::from_millis(5500);
/// A unit that says "still working" for longer than this is given up.
const PENDING_LIMIT: Duration = Duration::from_secs(30);
/// Channel test: how long to wait for the reply, and how often to ask.
const TEST_WAIT: Duration = Duration::from_millis(1000);
const TEST_TRIES: u32 = 5;
/// An idle channel is tested this long after the last contact.
pub const KEEP_ALIVE: Duration = Duration::from_micros(948_600);

#[derive(Debug)]
pub struct Channel {
    tx: u16,
    rx: u16,
    block: u8,
    tx_seq: u8,
    rx_seq: u8,
    inbox: VecDeque<Frame>,
    pub last_use: Instant,
}

/// What a unit says about the frames it got.
enum Ack {
    /// All arrived, go on.
    Taken,
    /// All arrived, but wait before the next one.
    Wait,
    /// Send again, starting with this sequence number.
    From(u8),
    /// Not ready and frames were lost: start the message again with this number.
    Restart(u8),
}

/// Splits a KWP2000 message into TP 2.0 frames, starting at sequence number `seq`.
/// Upper half of the first byte: 0 = block full, answer expected; 1 = last frame,
/// answer expected; 2 = more to follow.
pub fn split(msg: &[u8], seq: u8, block: u8) -> Vec<Vec<u8>> {
    let mut stream = vec![(msg.len() >> 8) as u8, msg.len() as u8];
    stream.extend(msg);
    let n = stream.len().div_ceil(7);
    stream
        .chunks(7)
        .enumerate()
        .map(|(i, c)| {
            let op = if i + 1 == n {
                0x10
            } else if block > 0 && (i + 1) % block as usize == 0 {
                0x00
            } else {
                0x20
            };
            let mut f = vec![op | ((seq + i as u8) & 0x0F)];
            f.extend(c);
            f
        })
        .collect()
}

impl Channel {
    /// Opens a channel to the unit with this TP 2.0 address. `Ok(None)`: nobody there.
    pub fn open(elm: &mut Elm, unit: u8) -> Result<Option<Channel>, String> {
        let from = 0x200 + unit as u16;
        // Ask the unit to pick our send id and to answer us on 300.
        let ask = [unit, 0xC0, 0x00, 0x10, ANSWER_ID as u8, (ANSWER_ID >> 8) as u8, 0x01];
        let start = Instant::now();
        let mut heard = elm.xfer(0x200, from, &ask)?;
        let left = SETUP_WAIT.saturating_sub(start.elapsed());
        if heard.is_empty() && !left.is_zero() {
            heard = elm.hear(from, left)?;
        }
        let Some(r) = heard.iter().find(|f| f.id == from && f.data.len() >= 7 && f.data[0] == 0) else { return Ok(None) };
        if r.data[1] != 0xD0 {
            return Err(format!("The unit refused a channel ({:02X})", r.data[1]));
        }
        let id = |lo: u8, hi: u8| (hi & 0x10 == 0).then_some(lo as u16 | ((hi as u16 & 0x07) << 8));
        let (Some(rx), Some(tx)) = (id(r.data[2], r.data[3]), id(r.data[4], r.data[5])) else {
            return Err("The unit gave no valid channel".into());
        };
        if rx != ANSWER_ID {
            return Err("The unit did not accept the answer address".into());
        }
        let mut ch = Channel { tx, rx, block: 15, tx_seq: 0, rx_seq: 0, inbox: VecDeque::new(), last_use: Instant::now() };
        let start = Instant::now();
        loop {
            let mut heard = elm.xfer(tx, rx, &PARAMS)?;
            if !heard.iter().any(|f| matches!(f.data.first(), Some(0xA1 | 0xA8))) {
                heard.extend(elm.hear(rx, PARAMS_AGAIN)?);
            }
            if let Some(p) = heard.iter().find(|f| f.data.first() == Some(&0xA1)) {
                if let Some(b) = p.data.get(1).filter(|b| (1..=15).contains(*b)) {
                    ch.block = *b;
                }
                return Ok(Some(ch));
            }
            if heard.iter().any(|f| f.data.first() == Some(&0xA8)) {
                return Err("The unit closed the channel".into());
            }
            if start.elapsed() > PARAMS_LIMIT {
                return Err("The unit did not confirm the channel".into());
            }
        }
    }

    fn put(&mut self, elm: &mut Elm, data: &[u8]) -> Result<(), String> {
        let f = elm.xfer(self.tx, self.rx, data)?;
        self.inbox.extend(f.into_iter().filter(|f| f.id == self.rx));
        self.last_use = Instant::now();
        Ok(())
    }

    fn hear(&mut self, elm: &mut Elm, time: Duration) -> Result<(), String> {
        let heard = elm.hear(self.rx, time)?;
        self.inbox.extend(heard.into_iter().filter(|f| f.id == self.rx));
        Ok(())
    }

    fn has(&self, first: u8) -> bool {
        self.inbox.iter().any(|f| f.data.first() == Some(&first))
    }

    /// Takes the oldest acknowledge out of the inbox.
    fn take_ack(&mut self) -> Option<Ack> {
        let i = self.inbox.iter().position(|f| f.data.first().is_some_and(|b| b & 0xD0 == 0x90))?;
        let b = self.inbox.remove(i)?.data[0];
        let n = b & 0x0F;
        Some(match (b & 0x20 != 0, n == self.tx_seq) {
            (true, true) => Ack::Taken,
            (false, true) => Ack::Wait,
            (true, false) => Ack::From(n),
            (false, false) => Ack::Restart(n),
        })
    }

    fn send(&mut self, elm: &mut Elm, msg: &[u8]) -> Result<(), String> {
        for _ in 0..MESSAGE_TRIES {
            match self.send_once(elm, msg)? {
                None => return Ok(()),
                Some(n) => {
                    std::thread::sleep(MESSAGE_AGAIN);
                    self.inbox.clear();
                    self.tx_seq = n;
                }
            }
        }
        Err("The unit did not take the message".into())
    }

    /// Sends a message. Returns a sequence number if the unit wants it again from the start.
    fn send_once(&mut self, elm: &mut Elm, msg: &[u8]) -> Result<Option<u8>, String> {
        let frames = split(msg, self.tx_seq, self.block);
        // First frame that is not acknowledged yet.
        let mut open = 0;
        for i in 0..frames.len() {
            self.tx_seq = (self.tx_seq + 1) & 0x0F;
            self.put(elm, &frames[i])?;
            if frames[i][0] & 0x20 != 0 {
                continue;
            }
            let (mut sent, mut from, mut listened) = (1, i, false);
            loop {
                match self.take_ack() {
                    Some(Ack::Taken) => break,
                    Some(Ack::Wait) => {
                        std::thread::sleep(NOT_READY);
                        break;
                    }
                    Some(Ack::Restart(n)) => return Ok(Some(n)),
                    Some(Ack::From(n)) => match frames[open..=i].iter().position(|f| f[0] & 0x0F == n) {
                        Some(p) => {
                            from = open + p;
                            std::thread::sleep(ACK_WAIT);
                        }
                        // A late acknowledge for something older.
                        None => continue,
                    },
                    // A data frame also proves that our whole message arrived.
                    None if i + 1 == frames.len() && self.inbox.iter().any(|f| f.data.first().is_some_and(|b| b & 0xC0 == 0)) => break,
                    None if !listened => {
                        self.hear(elm, ACK_WAIT)?;
                        listened = true;
                        continue;
                    }
                    None => {}
                }
                if sent == FRAME_TRIES {
                    return Err("The unit did not acknowledge".into());
                }
                sent += 1;
                listened = false;
                for f in &frames[from..=i] {
                    self.put(elm, f)?;
                }
            }
            open = i + 1;
        }
        Ok(None)
    }

    fn receive(&mut self, elm: &mut Elm, wait: Duration) -> Result<Vec<u8>, String> {
        let mut quiet_since = Instant::now();
        let mut buf: Vec<u8> = Vec::new();
        loop {
            while let Some(f) = self.inbox.pop_front() {
                let Some(&b0) = f.data.first() else { continue };
                match b0 {
                    0xA3 => self.put(elm, &[0xA1, PARAMS[1], PARAMS[2], PARAMS[3], PARAMS[4], PARAMS[5]])?,
                    0xA8 => return Err("The unit closed the channel".into()),
                    _ if b0 & 0xC0 != 0 => {}
                    _ => {
                        quiet_since = Instant::now();
                        let (op, seq) = (b0 >> 4, b0 & 0x0F);
                        let fresh = seq == self.rx_seq;
                        if fresh {
                            self.rx_seq = (self.rx_seq + 1) & 0x0F;
                            buf.extend(&f.data[1..]);
                        } else if op >= 2 {
                            // Repeated or out of order without a request to confirm: ask again from where we are.
                            continue;
                        }
                        if op < 2 {
                            let ack = 0xB0 | self.rx_seq;
                            self.put(elm, &[ack])?;
                        }
                        if fresh && (op == 1 || op == 3) {
                            let len = if buf.len() >= 2 { ((buf[0] as usize & 0x7F) << 8) | buf[1] as usize } else { 0 };
                            if len == 0 || buf.len() < 2 + len {
                                return Err("INCOMPLETE ANSWER".into());
                            }
                            buf.truncate(2 + len);
                            buf.drain(..2);
                            return Ok(buf);
                        }
                    }
                }
            }
            if quiet_since.elapsed() > wait {
                return Err(if buf.is_empty() { "NO DATA" } else { "INCOMPLETE ANSWER" }.into());
            }
            self.hear(elm, Duration::from_millis(150))?;
        }
    }

    /// One KWP2000 request and its final answer (a refusal is an answer too).
    pub fn request(&mut self, elm: &mut Elm, msg: &[u8]) -> Result<Vec<u8>, String> {
        // Old data must not be taken for the new answer.
        self.inbox.clear();
        self.send(elm, msg)?;
        let start = Instant::now();
        let mut wait = ANSWER_WAIT;
        loop {
            let a = self.receive(elm, wait)?;
            self.last_use = Instant::now();
            if a.len() >= 3 && a[0] == 0x7F && a[2] == 0x78 && start.elapsed() < PENDING_LIMIT {
                wait = PENDING_WAIT;
                continue;
            }
            return Ok(a);
        }
    }

    /// Asks the unit whether the channel is still open, which also keeps it open.
    pub fn keep_alive(&mut self, elm: &mut Elm) -> Result<(), String> {
        for _ in 0..TEST_TRIES {
            self.put(elm, &[0xA3])?;
            let start = Instant::now();
            loop {
                if self.has(0xA8) {
                    return Err("The unit closed the channel".into());
                }
                if self.has(0xA1) {
                    self.inbox.clear();
                    return Ok(());
                }
                if start.elapsed() > TEST_WAIT {
                    break;
                }
                self.hear(elm, Duration::from_millis(150))?;
            }
        }
        Err("The unit no longer answers".into())
    }

    pub fn close(mut self, elm: &mut Elm) {
        let _ = self.put(elm, &[0xA8]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames() {
        assert_eq!(split(&[0x10, 0x89], 0, 15), vec![vec![0x10, 0x00, 0x02, 0x10, 0x89]]);
        let f = split(&[0xAA; 20], 14, 2);
        // 22 bytes in 4 frames; the second fills the block and wants an acknowledge.
        assert_eq!(f.iter().map(|x| x[0]).collect::<Vec<_>>(), [0x2E, 0x0F, 0x20, 0x11]);
        assert_eq!(f[3].len(), 2);
    }

    /// A unit that follows a script: for each frame of ours, the lines it answers with.
    struct Script {
        answers: VecDeque<&'static str>,
        sent: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    }

    impl crate::elm::Link for Script {
        fn send(&mut self, cmd: &str, _: Duration) -> Result<String, String> {
            if cmd.starts_with("AT") {
                return Ok("OK".into());
            }
            self.sent.lock().unwrap().push(cmd.into());
            Ok(self.answers.pop_front().unwrap_or("NO DATA").into())
        }
        fn listen(&mut self, _: Duration) -> Result<String, String> {
            Ok(String::new())
        }
    }

    /// Sends 20 bytes (four frames) with a block size of 3 and returns the result and what went out.
    fn play(answers: &[&'static str]) -> (Result<(), String>, Vec<String>) {
        let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let link = Script { answers: answers.iter().copied().collect(), sent: sent.clone() };
        let mut elm = Elm::new(Box::new(link), Box::new(|_, _| {}));
        let mut ch = Channel { tx: 0x740, rx: 0x300, block: 3, tx_seq: 0, rx_seq: 0, inbox: VecDeque::new(), last_use: Instant::now() };
        let r = ch.send(&mut elm, &[0xAA; 20]);
        let ops = sent.lock().unwrap().iter().map(|s| s[..2].to_string()).collect();
        (r, ops)
    }

    #[test]
    fn acknowledges() {
        // All well; the first acknowledge asks for a pause.
        let (r, ops) = play(&["NO DATA", "NO DATA", "30093", "300B4"]);
        assert!(r.is_ok());
        assert_eq!(ops, ["20", "21", "02", "13"]);
        // The answer itself stands in for the last acknowledge.
        assert!(play(&["NO DATA", "NO DATA", "300B3", "3001000025089"]).0.is_ok());
        // But not in the middle of a message.
        assert!(play(&["NO DATA", "NO DATA", "3001000025089"]).0.is_err());
    }

    #[test]
    fn lost_frames() {
        // The unit missed frame 1 and asks for everything from there.
        let (r, ops) = play(&["NO DATA", "NO DATA", "300B1", "NO DATA", "300B3", "300B4"]);
        assert!(r.is_ok());
        assert_eq!(ops, ["20", "21", "02", "21", "02", "13"]);
        // No acknowledge at all: the last frame goes out three times.
        let (r, ops) = play(&[]);
        assert!(r.is_err());
        assert_eq!(ops, ["20", "21", "02", "02", "02"]);
        // Not ready and out of step: the whole message again, counting from the number given.
        let (r, ops) = play(&["NO DATA", "NO DATA", "30095", "NO DATA", "NO DATA", "300B8", "300B9"]);
        assert!(r.is_ok());
        assert_eq!(ops, ["20", "21", "02", "25", "26", "07", "18"]);
    }
}
