//! Meanings of the numbered values in newer (UDS) control units, from the OBDb project.
//!
//! The list says in which models and years a number was answered, and how its bytes are read.
//! The same number can mean something else in another car, so everything is judged against the
//! car at hand: values seen in the same generation come first, then those of sister models.

use std::sync::OnceLock;

/// CC BY-SA 4.0, unlike the program itself; see assets/obdb/README.md.
const DATA: &str = include_str!("../assets/obdb/signals.tsv");
pub const CREDIT: &str = "Vehicle signal definitions adapted from the OBDb (https://github.com/OBDb), by OBDb contributors, licensed under CC BY-SA 4.0 (https://creativecommons.org/licenses/by-sa/4.0/).";

/// Model years, both ends included.
type Span = (u16, u16);

pub struct Signal {
    first: usize,
    bits: usize,
    signed: bool,
    low_first: bool,
    factor: f64,
    divisor: f64,
    offset: f64,
    none_to: Option<f64>,
    none_from: Option<f64>,
    pub low: Option<f64>,
    pub high: Option<f64>,
    pub unit: &'static str,
    pub name: &'static str,
    texts: Vec<(i64, &'static str)>,
}

/// One way to read the bytes behind a number.
pub struct Meaning {
    /// Model, model years (empty: all) and whether it is only a guess there.
    models: Vec<(&'static str, Vec<Span>, bool)>,
    pub signals: Vec<Signal>,
}

pub struct Def {
    /// CAN address of the request; above 7FF it is a 29-bit one.
    pub to: u32,
    pub id: u16,
    /// Diagnostic session to open if the unit refuses at first.
    pub session: Option<u8>,
    answered: Vec<(&'static str, Vec<Span>)>,
    refused: Vec<(&'static str, Vec<Span>)>,
    pub meanings: Vec<Meaning>,
}

/// How well a number is known for a car, best first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Evidence {
    /// Cars of the same generation answered it.
    Same,
    /// Cars of other models on the same platform answered it.
    Sister,
    /// Listed for the model, but no answer is on record.
    Listed,
    /// Only known from other cars, or refused by the same generation.
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Value {
    pub num: Option<f64>,
    pub text: String,
    pub unit: &'static str,
    /// Outside the range that was expected: probably read the wrong way.
    pub odd: bool,
}

/// A generation: type codes in the VIN, its platform, and the OBDb models with their model years.
/// Model years follow the North American ones, where a new generation often starts a year later.
struct Generation {
    codes: &'static [&'static str],
    platform: &'static str,
    models: &'static [(&'static str, u16, u16)],
}

const NOW: u16 = 9999;
const fn g(codes: &'static [&'static str], platform: &'static str, models: &'static [(&'static str, u16, u16)]) -> Generation {
    Generation { codes, platform, models }
}
const GENERATIONS: &[Generation] = &[
    g(&["8W", "F4"], "MLB evo", &[("A4", 2017, NOW), ("S4", 2018, NOW)]),
    g(&["F5"], "MLB evo", &[("A5", 2018, NOW), ("S5", 2018, NOW), ("RS-5", 2018, NOW)]),
    g(&["FY"], "MLB evo", &[("Q5", 2018, NOW), ("SQ5", 2018, NOW)]),
    g(&["4M"], "MLB evo", &[("Q7", 2017, NOW), ("SQ7", 2017, NOW)]),
    g(&["F1"], "MLB evo", &[("Q8", 2019, NOW)]),
    g(&["F2", "4K"], "MLB evo", &[("A6", 2019, NOW), ("S6", 2019, NOW), ("A7", 2019, NOW)]),
    g(&["4N", "F8"], "MLB evo", &[]),
    g(&["GE"], "MLB evo electric", &[("e-tron", 2019, NOW), ("Q8-e-tron", 2023, NOW)]),
    g(&["8K", "FL"], "MLB", &[("A4", 2009, 2016), ("S4", 2010, 2016)]),
    g(&["8T", "8F"], "MLB", &[("A5", 2008, 2017), ("S5", 2008, 2017)]),
    g(&["8R", "FP"], "MLB", &[("Q5", 2009, 2017), ("SQ5", 2014, 2017)]),
    g(&["4G", "FC"], "MLB", &[("A6", 2012, 2018), ("S6", 2012, 2018), ("A7", 2011, 2018)]),
    g(&["8V"], "MQB", &[("A3", 2013, 2020), ("S3", 2013, 2020), ("RS-3", 2015, 2020), ("A3-e-tron", 2014, 2020)]),
    g(&["GA"], "MQB", &[("Q2", 2017, NOW), ("SQ2", 2019, NOW)]),
    g(&["FV"], "MQB", &[("TT", 2015, NOW)]),
    g(&["8Y", "GY"], "MQB evo", &[("A3", 2021, NOW), ("S3", 2021, NOW), ("RS-3", 2022, NOW)]),
    g(&["F3"], "MQB", &[("Q3", 2019, NOW)]),
    g(&["GB"], "MQB", &[("A1", 2019, NOW)]),
    g(&["8P", "FM"], "PQ35", &[("A3", 2004, 2013), ("S3", 2007, 2013)]),
    g(&["8J"], "PQ35", &[("TT", 2007, 2014)]),
    g(&["8U"], "PQ35", &[("Q3", 2012, 2018)]),
    g(&["8X"], "PQ25", &[("A1", 2011, 2018)]),
    g(&["FZ"], "MEB", &[("Q4-e-tron", 2021, NOW)]),
    g(&["FW"], "J1", &[("RS-e-tron", 2021, NOW)]),
];

/// The car the meanings are judged for.
#[derive(Default, Clone, Copy)]
pub struct Car {
    generation: Option<usize>,
    year: Option<u16>,
}

impl Car {
    pub fn from_vin(vin: &str, year: Option<u32>) -> Car {
        let code = vin.get(6..8).unwrap_or("");
        Car { generation: GENERATIONS.iter().position(|g| g.codes.contains(&code)), year: year.map(|y| y as u16) }
    }

    pub fn known(&self) -> bool {
        self.generation.is_some()
    }

    fn own(&self) -> &'static [(&'static str, u16, u16)] {
        self.generation.map_or(&[], |i| GENERATIONS[i].models)
    }

    fn sisters(&self) -> impl Iterator<Item = &'static (&'static str, u16, u16)> {
        let mine = self.generation;
        let platform = mine.map(|i| GENERATIONS[i].platform);
        GENERATIONS.iter().enumerate().filter(move |(i, g)| Some(*i) != mine && Some(g.platform) == platform).flat_map(|(_, g)| g.models)
    }
}

fn spans(s: &str) -> Vec<Span> {
    let year = |s: &str, empty| if s.is_empty() { Some(empty) } else { s.parse().ok() };
    s.split(',')
        .filter_map(|p| match p.split_once('-') {
            Some((a, b)) => Some((year(a, 0)?, year(b, NOW)?)),
            None => p.parse().ok().map(|y| (y, y)),
        })
        .collect()
}

fn number(s: Option<&&str>) -> Option<f64> {
    s.and_then(|s| s.parse().ok())
}

fn signal(f: &[&'static str]) -> Option<Signal> {
    let flags = f.get(3)?;
    let (first, bits) = (f.get(1)?.parse().ok()?, f.get(2)?.parse().ok()?);
    if bits == 0 || bits > 64 {
        return None;
    }
    Some(Signal {
        first,
        bits,
        signed: flags.contains('s'),
        low_first: flags.contains('l') && bits % 8 == 0,
        factor: number(f.get(4)).unwrap_or(1.0),
        divisor: number(f.get(5)).filter(|d| *d != 0.0).unwrap_or(1.0),
        offset: number(f.get(6)).unwrap_or(0.0),
        none_to: number(f.get(7)),
        none_from: number(f.get(8)),
        low: number(f.get(9)),
        high: number(f.get(10)),
        unit: f.get(11).unwrap_or(&""),
        name: f.get(12)?,
        texts: f.get(13).unwrap_or(&"").split(';').filter_map(|t| t.split_once('=').and_then(|(k, v)| Some((k.parse().ok()?, v)))).collect(),
    })
}

/// `7E0`, or `FC00.7B` for the 29-bit address 17FC007B.
fn address(s: &str) -> Option<u32> {
    match s.split_once('.') {
        Some(("FC00", node)) => Some(0x17FC_0000 | u32::from_str_radix(node, 16).ok()?),
        Some(_) => None,
        None => u32::from_str_radix(s, 16).ok(),
    }
}

fn parse(text: &'static str) -> Vec<Def> {
    let models = |s: &'static str| s.split(' ').filter_map(|m| m.split_once(':')).map(|(m, y)| (m, spans(y))).collect::<Vec<_>>();
    let mut out: Vec<Def> = Vec::new();
    for l in text.lines() {
        let f: Vec<&'static str> = l.split('\t').collect();
        if f[0] == "D" {
            if let (Some(to), Some(id)) = (f.get(1).and_then(|s| address(s)), f.get(2).and_then(|s| u16::from_str_radix(s, 16).ok())) {
                let session = f.get(3).and_then(|s| u8::from_str_radix(s, 16).ok());
                out.push(Def { to, id, session, answered: vec![], refused: vec![], meanings: vec![] });
            }
            continue;
        }
        let Some(d) = out.last_mut() else { continue };
        match (f[0], f.get(1)) {
            ("Y", Some(m)) => d.answered = models(m),
            ("N", Some(m)) => d.refused = models(m),
            ("V", Some(m)) => d.meanings.push(Meaning {
                models: m
                    .split(' ')
                    .map(|m| {
                        let (m, guess) = m.strip_suffix('?').map_or((m, false), |m| (m, true));
                        let (m, y) = m.split_once(':').unwrap_or((m, ""));
                        (m, spans(y), guess)
                    })
                    .collect(),
                signals: vec![],
            }),
            ("S", _) => {
                if let (Some(v), Some(s)) = (d.meanings.last_mut(), signal(&f)) {
                    v.signals.push(s);
                }
            }
            _ => {}
        }
    }
    out
}

/// Everything in the list, sorted by address and number.
pub fn all() -> &'static [Def] {
    static ALL: OnceLock<Vec<Def>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut v = parse(DATA);
        v.sort_by_key(|d| (d.to, d.id));
        v
    })
}

/// All numbers known for the control unit at this address.
pub fn unit(to: u32) -> &'static [Def] {
    let l = all();
    &l[l.partition_point(|d| d.to < to)..l.partition_point(|d| d.to <= to)]
}

pub fn find(to: u32, id: u16) -> Option<&'static Def> {
    let l = unit(to);
    l.binary_search_by_key(&id, |d| d.id).ok().map(|i| &l[i])
}

fn overlap(l: &[(&'static str, Vec<Span>)], m: &(&'static str, u16, u16)) -> bool {
    l.iter().any(|(n, y)| *n == m.0 && y.iter().any(|(a, b)| *a <= m.2 && *b >= m.1))
}

impl Def {
    pub fn evidence(&self, car: &Car) -> Evidence {
        if car.own().iter().any(|m| overlap(&self.answered, m)) {
            Evidence::Same
        } else if car.sisters().any(|m| overlap(&self.answered, m)) {
            Evidence::Sister
        } else if self.meaning(car).is_some_and(|(_, rank)| rank == 0) && !car.own().iter().any(|m| overlap(&self.refused, m)) {
            Evidence::Listed
        } else {
            Evidence::Other
        }
    }

    /// The meaning that fits the car best and how well: 0 written for this model, 1 for a sister
    /// model, 2 for another car, 3 and more only guesses.
    fn meaning(&self, car: &Car) -> Option<(&Meaning, u8)> {
        let fits = |y: &[Span], from: u16, to: u16| {
            // European cars can be a model year ahead of the ones the list was made with.
            let year = car.year.map(|y| y.clamp(from, to));
            y.is_empty() || year.map_or(y.iter().any(|(a, b)| *a <= to && *b >= from), |x| y.iter().any(|(a, b)| (*a..=*b).contains(&x)))
        };
        let rank = |m: &Meaning| {
            m.models
                .iter()
                .map(|(n, y, guess)| {
                    let own = car.own().iter().any(|o| o.0 == *n && fits(y, o.1, o.2));
                    let sister = !own && car.sisters().any(|o| o.0 == *n && fits(y, o.1, o.2));
                    let base = if own { 0 } else { 2 - sister as u8 };
                    base + if *guess { 3 } else { 0 }
                })
                .min()
                .unwrap_or(9)
        };
        // The first of equally good ones: the list starts with the most common.
        self.meanings.iter().map(|m| (m, rank(m))).min_by_key(|x| x.1)
    }

    /// The signals to show for this car, and whether that is more than a guess.
    pub fn signals(&self, car: &Car) -> (&[Signal], bool) {
        self.meaning(car).map_or((&[], false), |(m, rank)| (&m.signals, rank < 2))
    }

    /// Where the knowledge comes from, in words.
    pub fn origin(&self, car: &Car) -> String {
        let list = |l: Vec<&'static str>| l.join(", ");
        let seen = |own: bool| -> Vec<&'static str> {
            let hit = |m: &&(&'static str, u16, u16)| overlap(&self.answered, m);
            let mut l: Vec<_> = if own { car.own().iter().filter(hit).map(|m| m.0).collect() } else { car.sisters().filter(hit).map(|m| m.0).collect() };
            l.dedup();
            l
        };
        let mut s = match self.evidence(car) {
            Evidence::Same => format!("Answered by cars of this generation ({})", list(seen(true))),
            Evidence::Sister => format!("Answered by sister models ({})", list(seen(false))),
            Evidence::Listed => "Listed for this model, but no answer is on record".into(),
            Evidence::Other => "Not known from this generation".into(),
        };
        if let Some((m, rank)) = self.meaning(car) {
            let mut names: Vec<&str> = m.models.iter().map(|m| if m.0 == "*" { "all Audis" } else { m.0 }).collect();
            names.dedup();
            s.push_str(&format!(".\n{} {}", if rank < 3 { "Meaning written for" } else { "Meaning is a guess, listed for" }, names.join(", ")));
        }
        s + ".\nSource: OBDb"
    }
}

impl Signal {
    /// The value in the bytes after the data number, or `None` if there is none.
    pub fn read(&self, data: &[u8]) -> Option<Value> {
        let mut raw = self.raw(data)?;
        if self.low_first {
            raw = raw.swap_bytes() >> (64 - self.bits);
        }
        let mut n = raw as i128;
        if self.signed && raw >> (self.bits - 1) & 1 == 1 {
            n -= 1i128 << self.bits;
        }
        let word = |s: &str| Some(Value { num: None, text: s.into(), unit: "", odd: false });
        if !self.texts.is_empty() {
            return match self.texts.iter().find(|t| t.0 as i128 == n) {
                Some(t) => word(t.1),
                None => Some(Value { num: Some(n as f64), text: n.to_string(), unit: "", odd: true }),
            };
        }
        let v = n as f64 * self.factor / self.divisor + self.offset;
        if self.none_to.is_some_and(|x| v <= x) || self.none_from.is_some_and(|x| v >= x) {
            return None;
        }
        // Units that are really two words, for 0 and 1.
        let words = self.unit.split_once('/').filter(|_| matches!(self.unit, "off/on" | "on/off" | "no/yes" | "yes/no"));
        if let (Some((zero, one)), true) = (words, n == 0 || n == 1) {
            let w = if n == 0 { zero } else { one };
            return word(&(w[..1].to_uppercase() + &w[1..]));
        }
        let unit = if words.is_some() { "" } else { self.unit };
        let step = (self.factor / self.divisor).abs();
        let digits = if step >= 1.0 && self.offset.fract() == 0.0 && self.factor.fract() == 0.0 { 0 } else { (-step.log10()).ceil().clamp(1.0, 3.0) as usize };
        // Rounding slack at the ends of the range.
        let slack = step.max(1e-6);
        let odd = self.low.is_some_and(|x| v < x - slack) || self.high.is_some_and(|x| v > x + slack);
        Some(Value { num: Some(v), text: format!("{v:.digits$}"), unit, odd })
    }

    fn raw(&self, data: &[u8]) -> Option<u64> {
        if self.first + self.bits > data.len() * 8 {
            return None;
        }
        Some((self.first..self.first + self.bits).fold(0u64, |a, i| a << 1 | (data[i / 8] >> (7 - i % 8) & 1) as u64))
    }

    /// Bytes a value needs, counted from the start of the data.
    pub fn end(&self) -> usize {
        (self.first + self.bits).div_ceil(8)
    }

    /// Writes a value into the data of a simulated unit.
    pub fn write(&self, data: &mut [u8], value: f64) {
        let mut raw = ((value - self.offset) * self.divisor / self.factor).round() as i64 as u64;
        if self.low_first {
            raw = raw.swap_bytes() >> (64 - self.bits);
        }
        for k in 0..self.bits {
            let i = self.first + k;
            if let Some(b) = data.get_mut(i / 8) {
                let mask = 0x80 >> (i % 8);
                *b = *b & !mask | if raw >> (self.bits - 1 - k) & 1 == 1 { mask } else { 0 };
            }
        }
    }
}

/// Metric to imperial, for the units the settings promise.
pub fn convert(v: f64, unit: &'static str, imperial: bool) -> (f64, &'static str) {
    match unit {
        "°C" if imperial => (v * 1.8 + 32.0, "°F"),
        "°F" if !imperial => ((v - 32.0) / 1.8, "°C"),
        "km/h" if imperial => (v * 0.621_371, "mph"),
        "km" if imperial => (v * 0.621_371, "mi"),
        "mi" if !imperial => (v / 0.621_371, "km"),
        "bar" if imperial => (v * 14.503_8, "psi"),
        "kPa" if imperial => (v * 0.145_038, "psi"),
        "psi" if !imperial => (v / 14.503_8, "bar"),
        _ => (v, unit),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elm::hex_bytes;

    fn b9() -> Car {
        Car::from_vin("WAUZZZ8W0GA000003", Some(2016))
    }

    /// Answers of real cars, with the values the OBDb project expects.
    #[test]
    fn recorded_answers() {
        let text = include_str!("../tests/data/obdb-recorded.tsv");
        let (mut n, mut cars) = (0, 0);
        for l in text.lines().filter(|l| !l.starts_with('#')) {
            let f: Vec<&str> = l.split('\t').collect();
            let d = find(address(f[0]).unwrap(), u16::from_str_radix(f[1], 16).unwrap()).unwrap();
            let m = &d.meanings[f[2].parse::<usize>().unwrap()];
            let data = hex_bytes(f[3]).unwrap();
            cars += 1;
            for (i, want) in f[4].split(' ').filter_map(|x| x.split_once('=')) {
                let s = &m.signals[i.parse::<usize>().unwrap()];
                let got = s.read(&data);
                let at = format!("{l}\n{}: {got:?}", s.name);
                match (&got, want) {
                    (None, "-") => {}
                    (Some(v), w) => {
                        if let (Some(x), Ok(w)) = (v.num, w.parse::<f64>()) {
                            // OBDb cuts values off at the ends of the range; here they are marked.
                            let x = x.max(s.low.unwrap_or(0.0)).min(s.high.unwrap_or(f64::MAX));
                            assert!((x - w).abs() <= 0.002f64.max(x.abs() * 1e-4), "{at}");
                        } else {
                            assert!(!s.texts.is_empty() || matches!(v.text.as_str(), "On" | "Off" | "Yes" | "No"), "{at}");
                        }
                    }
                    _ => panic!("{at}"),
                }
                n += 1;
            }
        }
        assert!(n > 5000 && cars > 4000, "{n} values in {cars} answers");
    }

    #[test]
    fn the_whole_list_is_read() {
        let l = all();
        let (heads, lines) = (DATA.lines().filter(|l| l.starts_with("D\t")).count(), DATA.lines().filter(|l| l.starts_with("S\t")).count());
        assert_eq!(l.len(), heads);
        assert_eq!(l.iter().flat_map(|d| &d.meanings).map(|m| m.signals.len()).sum::<usize>(), lines);
        assert!(l.windows(2).all(|w| (w[0].to, w[0].id) < (w[1].to, w[1].id)));
        assert!(l.iter().all(|d| d.meanings.iter().all(|m| !m.signals.is_empty() && !m.models.is_empty())));
    }

    /// The first car this was made for: a 2016 A4 (B9).
    #[test]
    fn a4_b9_is_well_covered() {
        let car = b9();
        let count = |to: u32, e: Evidence| unit(to).iter().filter(|d| d.evidence(&car) == e).count();
        for (to, least) in [(0x7E0, 380), (0x7E1, 140), (0x710, 20), (0x714, 6), (0x713, 6), (0x746, 12), (0x70E, 15), (0x715, 5)] {
            assert!(count(to, Evidence::Same) >= least, "{to:X}: {}", count(to, Evidence::Same));
        }
        // The older A4 with the same model year in America must not count as the same car.
        let b8 = Car::from_vin("WAUZZZ8K0GA000003", Some(2016));
        assert!(unit(0x7E0).iter().any(|d| d.evidence(&car) != d.evidence(&b8)));
        // In America the older one has the code FL, the newer one F4.
        let same = |a: &Car, b: &Car| all().iter().all(|d| d.evidence(a) == d.evidence(b));
        assert!(same(&b8, &Car::from_vin("WAUFFAFL0GN000003", Some(2016))));
        assert!(same(&Car::from_vin("WAUZZZ8W0HA000003", Some(2017)), &Car::from_vin("WAUANAF40HN000003", Some(2017))));
        assert!(!Car::from_vin("", None).known() && find(0x7E0, 0x2202).is_none_or(|d| d.evidence(&Car::default()) >= Evidence::Listed));
    }

    #[test]
    fn writing_and_reading_agree() {
        for d in all() {
            for s in d.meanings.iter().flat_map(|m| &m.signals).filter(|s| s.texts.is_empty() && s.bits <= 32 && s.bits > 1) {
                let mut data = vec![0; s.end()];
                let v = s.offset + 1.0 * s.factor / s.divisor;
                s.write(&mut data, v);
                if let Some(x) = s.read(&data).and_then(|x| x.num) {
                    assert!((x - v).abs() < 1e-6, "{} {x} {v}", s.name);
                }
            }
        }
    }
}
