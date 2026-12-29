//! Explanations for car-specific values, coding switches and faults.
//!
//! They come from plain text files in one folder: the person's own notes, files shared by
//! others in the same format, readable label files (`.lbl`), and fault texts from diagnostic
//! data files in the ODX format (ISO 22901-1). Every explanation belongs to
//! a part number, because the same bit means something else in another control unit.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

const OWN: &str = "my-explanations.tsv";
const HEAD: &str = "# Explanations for OpenAudi Scan. One per line: part number<TAB>what<TAB>text";
/// Larger files are not explanations.
const MAX_SIZE: u64 = 8 * 1024 * 1024;
const MAX_ODX: u64 = 128 * 1024 * 1024;
/// A part number without its version letters, such as 8E0906018.
const BASE: usize = 9;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub part: String,
    pub text: String,
    pub source: String,
}

#[derive(Default)]
pub struct Labels {
    dir: PathBuf,
    own: Map,
    files: Map,
    sample: Map,
    /// Lines of the own file that are not explanations; kept when saving.
    other: Vec<String>,
    /// The own file exists but cannot be read, so it must not be overwritten.
    locked: bool,
    pub file_count: usize,
    pub problems: Vec<String>,
    /// Use the invented explanations of the simulated cars.
    pub simulated: bool,
}

type Map = HashMap<String, Vec<Entry>>;
type Line = (String, String, String);

/// Only letters and digits, in capitals.
pub fn clean_part(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect()
}

/// What explanations of a unit are filed under. Units without a part number use their address.
pub fn part_key(addr: u8, part: &str) -> String {
    let p = clean_part(part);
    if p.is_empty() {
        format!("UNIT{addr:02X}")
    } else {
        p
    }
}

pub fn fault(code: &str) -> String {
    // The failure type after the dash has a standard meaning of its own.
    format!("fault {}", code.split('-').next().unwrap_or(code))
}
/// A fault together with its failure type, such as `fault B102B-15`.
pub fn exact_fault(code: &str) -> String {
    format!("fault {code}")
}
pub fn group(g: u8) -> String {
    format!("group {g:03}")
}
pub fn value(g: u8, field: usize) -> String {
    format!("value {g:03}.{field}")
}
pub fn data(id: u16) -> String {
    format!("data {id:04X}")
}
pub fn byte(i: usize) -> String {
    format!("byte {i:02}")
}
pub fn bit(i: usize, bit: u8) -> String {
    format!("bit {i:02}.{bit}")
}

fn decode(b: &[u8]) -> Option<String> {
    if b.contains(&0) {
        return None; // not a text file
    }
    let b = b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b);
    // Older files are in the Western Windows character set.
    Some(match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => b.iter().map(|c| *c as char).collect(),
    })
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// One line of our own format.
fn tsv_line(l: &str) -> Option<Line> {
    if l.starts_with('#') {
        return None;
    }
    let mut f = l.splitn(3, '\t');
    let (part, what, text) = (f.next()?.trim(), one_line(f.next()?), one_line(f.next()?));
    let part = if part == "*" { "*".to_string() } else { clean_part(part) };
    let kind = what.split(' ').next()?;
    let ok = !part.is_empty() && !text.is_empty() && what.contains(' ') && matches!(kind, "fault" | "group" | "value" | "data" | "byte" | "bit");
    ok.then_some((part, what, text))
}

/// Measuring groups of a label file: `group,field,name,more`; field 0 names the group.
/// Long coding: `LC,byte,bit,name`. Other lines (comments, short coding, redirects) have no
/// fixed form and are left out, as are long coding lines about several bits at once.
fn lbl(text: &str, part: &str) -> Vec<Line> {
    let line = |l: &str| {
        let l = l.split(';').next()?;
        let f: Vec<&str> = l.split(',').map(str::trim).collect();
        if f[0].eq_ignore_ascii_case("LC") {
            let (i, name) = (f.get(1)?.parse::<usize>().ok().filter(|i| *i < 256)?, one_line(&f.get(3..)?.join(", ")));
            let what = if f[2].is_empty() { byte(i) } else { bit(i, f[2].parse::<u8>().ok().filter(|b| *b < 8)?) };
            return (!name.is_empty()).then(|| (part.to_string(), what, name));
        }
        if f.len() < 3 || f[0].len() != 3 {
            return None;
        }
        let g = f[0].parse::<u8>().ok().filter(|g| *g > 0)?;
        let field = f[1].parse::<usize>().ok().filter(|n| *n <= 4)?;
        let text = one_line(&f[2..].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(", "));
        (!text.is_empty()).then(|| (part.to_string(), if field == 0 { group(g) } else { value(g, field) }, text))
    };
    text.lines().filter_map(line).collect()
}

/// Fault texts of an ODX file: every `DTC` element with its number and text.
fn odx(text: &str, part: &str) -> Result<Vec<Line>, String> {
    let doc = roxmltree::Document::parse(text).map_err(|e| format!("it is not a proper ODX file ({e})"))?;
    let mut out: Vec<Line> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for d in doc.descendants().filter(|n| n.has_tag_name("DTC")) {
        let get = |name: &str| {
            d.children().find(|c| c.has_tag_name(name)).map(|c| one_line(&c.descendants().filter_map(|t| t.text().filter(|_| t.is_text())).collect::<String>()))
        };
        let (Some(n), Some(t)) = (get("TROUBLE-CODE").and_then(|n| n.parse::<u32>().ok()), get("TEXT").filter(|t| !t.is_empty())) else { continue };
        let what = match n {
            // Newer units: two bytes of code and one for the failure type.
            0x1_0000..=0xFF_FFFF => exact_fault(&crate::obd::full_code(&[(n >> 16) as u8, (n >> 8) as u8, n as u8])),
            _ if n < 0x1_0000 => exact_fault(&crate::audi::vag_fault(n as u16, false).0),
            _ => continue,
        };
        if seen.insert(what.clone()) {
            out.push((part.to_string(), what, t));
        }
    }
    Ok(out)
}

/// The part number in a file name such as `8E0-906-018-AB.lbl`.
fn part_of_name(stem: &str) -> Option<String> {
    let p = clean_part(stem);
    let version = p.get(BASE..)?;
    // Longer endings are engine codes: such a file is not for every car with this part.
    (version.len() <= 2 && version.chars().all(|c| c.is_ascii_alphabetic()) && p[..BASE].chars().any(|c| c.is_ascii_digit())).then_some(p)
}

fn is_lbl(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lbl"))
}

/// `.odx` and its kinds for control units, such as `.odx-d`.
fn is_odx(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.to_string_lossy().to_ascii_lowercase().starts_with("odx"))
}

fn name_of(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn read(p: &Path) -> Result<String, String> {
    let e = |e: std::io::Error| e.to_string();
    if std::fs::metadata(p).map_err(e)?.len() > if is_odx(p) { MAX_ODX } else { MAX_SIZE } {
        return Err("too large".into());
    }
    decode(&std::fs::read(p).map_err(e)?).ok_or("it is encrypted or not a text file".into())
}

/// All explanations in a file. `part` replaces the part number in a label file's name.
fn parse(path: &Path, part: Option<&str>) -> Result<Vec<Line>, String> {
    let text = read(path)?;
    let found = if is_odx(path) {
        let part = part.ok_or("open the control unit it belongs to, then drop it again")?;
        // The texts are the same for all versions of a part.
        odx(&text, part.get(..BASE).filter(|_| !part.starts_with("UNIT")).unwrap_or(part))?
    } else if is_lbl(path) {
        let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let part = part.map(str::to_string).or_else(|| part_of_name(&stem));
        lbl(&text, &part.ok_or("its name is not a part number. Open the control unit it belongs to, then drop it again")?)
    } else {
        text.lines().filter_map(tsv_line).collect()
    };
    if found.is_empty() {
        return Err("no explanations found in it".into());
    }
    Ok(found)
}

fn add(m: &mut Map, lines: Vec<Line>, source: &str) {
    for (part, what, text) in lines {
        m.entry(what).or_default().push(Entry { part, text, source: source.into() });
    }
}

/// The best match: this exact part, then the same part in any version, then notes for all parts.
fn best<'a>(m: &'a Map, part: &str, what: &str) -> Option<&'a Entry> {
    let l = m.get(what)?;
    l.iter()
        .find(|e| e.part == part)
        .or_else(|| l.iter().find(|e| e.part.len() == BASE && part.starts_with(&e.part)))
        .or_else(|| l.iter().find(|e| e.part == "*"))
}

impl Labels {
    pub fn load(dir: PathBuf) -> Self {
        let mut s = Labels { dir, ..Default::default() };
        add(&mut s.sample, include_str!("../assets/simulated_explanations.tsv").lines().filter_map(tsv_line).collect(), "the simulated car (invented)");
        s.reload();
        s
    }

    pub fn reload(&mut self) {
        self.own.clear();
        self.files.clear();
        self.other.clear();
        self.problems.clear();
        self.file_count = 0;
        self.locked = false;
        let own = self.dir.join(OWN);
        if own.exists() {
            match read(&own) {
                Ok(t) => {
                    self.other = t.lines().filter(|l| tsv_line(l).is_none() && !l.trim().is_empty() && *l != HEAD).map(Into::into).collect();
                    add(&mut self.own, t.lines().filter_map(tsv_line).collect(), "your own notes");
                }
                Err(e) => {
                    self.locked = true;
                    self.problems.push(format!("{OWN}: {e}"));
                }
            }
        }
        let mut paths: Vec<PathBuf> = std::fs::read_dir(&self.dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
        paths.sort();
        for p in paths {
            let known = is_lbl(&p) || p.extension().is_some_and(|e| e.eq_ignore_ascii_case("tsv"));
            if !known || name_of(&p) == OWN {
                continue;
            }
            match parse(&p, None) {
                Ok(l) => {
                    self.file_count += 1;
                    add(&mut self.files, l, &name_of(&p));
                }
                Err(e) => self.problems.push(format!("{}: {e}", name_of(&p))),
            }
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn own_count(&self) -> usize {
        self.own.values().map(Vec::len).sum()
    }

    pub fn find(&self, part: &str, what: &str) -> Option<&Entry> {
        best(&self.own, part, what).or_else(|| best(&self.files, part, what)).or_else(|| if self.simulated { best(&self.sample, part, what) } else { None })
    }

    /// The text for a fault: for exactly this failure type, else for the code in general.
    /// The second value says whether the failure type is already part of it.
    pub fn find_fault(&self, part: &str, code: &str) -> Option<(&Entry, bool)> {
        let general = best(&self.own, part, &fault(code));
        general
            .map(|e| (e, false))
            .or_else(|| self.find(part, &exact_fault(code)).map(|e| (e, code.contains('-'))))
            .or_else(|| self.find(part, &fault(code)).map(|e| (e, false)))
    }

    /// The person's own note for exactly this part.
    pub fn own_note(&self, part: &str, what: &str) -> Option<&str> {
        self.own.get(what)?.iter().find(|e| e.part == part).map(|e| e.text.as_str())
    }

    /// Changes an own note and saves the file; an empty text removes the note.
    pub fn set(&mut self, part: &str, what: &str, text: &str) -> Result<(), String> {
        if self.locked {
            return Err(format!("{OWN} cannot be read, so it was left alone"));
        }
        let before = self.own.clone();
        let l = self.own.entry(what.to_string()).or_default();
        l.retain(|e| e.part != part);
        let text = one_line(text);
        if !text.is_empty() {
            l.push(Entry { part: part.into(), text, source: "your own notes".into() });
        }
        self.own.retain(|_, l| !l.is_empty());
        self.write().inspect_err(|_| self.own = before)
    }

    fn write(&self) -> Result<(), String> {
        let mut rows: Vec<String> = self.own.iter().flat_map(|(what, l)| l.iter().map(move |e| format!("{}\t{what}\t{}", e.part, e.text))).collect();
        rows.sort();
        let all: Vec<&str> = std::iter::once(HEAD).chain(self.other.iter().map(String::as_str)).chain(rows.iter().map(String::as_str)).collect();
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        // Written next to the old file first, so a full disk cannot destroy the notes.
        let new = self.dir.join("my-explanations.new");
        std::fs::write(&new, all.join("\n") + "\n").and_then(|_| std::fs::rename(&new, self.dir.join(OWN))).map_err(|e| e.to_string())
    }

    /// Copies a file into the folder and uses it. Returns how many explanations it has.
    pub fn import(&mut self, path: &Path, part: Option<&str>) -> Result<usize, String> {
        let lbl = is_lbl(path);
        let odx = is_odx(path);
        if !lbl && !odx && !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("tsv") || e.eq_ignore_ascii_case("txt")) {
            let packed = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdx") || e.eq_ignore_ascii_case("zip"));
            return Err(
                if packed { "unpack it first, then drop the .odx file inside" } else { "only readable .lbl, .odx, .tsv and .txt files can be used" }.into()
            );
        }
        let found = parse(path, part)?;
        let n = found.len();
        let stem = match part {
            Some(p) if lbl => p.to_string(),
            _ => path.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
        };
        let ext = if lbl { "lbl" } else { "tsv" };
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let mut to = self.dir.join(format!("{stem}.{ext}"));
        if lbl && to.exists() {
            return Err("there is already a file for this part number. Remove that one from the folder first".into());
        }
        let mut i = 2;
        while to.exists() || name_of(&to) == OWN {
            to = self.dir.join(format!("{stem}-{i}.{ext}"));
            i += 1;
        }
        if odx {
            // Only the texts are kept, in the program's own format.
            let rows: String = found.iter().map(|(part, what, text)| format!("{part}\t{what}\t{text}\n")).collect();
            std::fs::write(&to, format!("{HEAD}\n# Taken from {}\n{rows}", name_of(path))).map_err(|e| e.to_string())?;
        } else {
            std::fs::copy(path, &to).map_err(|e| e.to_string())?;
        }
        self.reload();
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("openaudi-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn own_notes_are_kept() {
        let d = folder("own");
        std::fs::write(d.join(OWN), "# mine\n8E0906018\tvalue 001.1\tSpeed\n").unwrap();
        let mut l = Labels::load(d.clone());
        l.set("8E0906018AB", &bit(5, 3), "  Fog lamps\tas  cornering lights ").unwrap();
        l.set("8E0906018AB", &value(1, 1), "Engine speed").unwrap();
        let mut l = Labels::load(d.clone());
        assert_eq!(l.find("8E0906018AB", "bit 05.3").unwrap().text, "Fog lamps as cornering lights");
        // The exact part wins; another version falls back to the general note; another part gets nothing.
        assert_eq!(l.find("8E0906018AB", "value 001.1").unwrap().text, "Engine speed");
        assert_eq!(l.find("8E0906018C", "value 001.1").unwrap().text, "Speed");
        assert!(l.find("8E0906018C", "bit 05.3").is_none() && l.find("8E0907115", "value 001.1").is_none());
        l.set("8E0906018AB", "bit 05.3", "").unwrap();
        let text = std::fs::read_to_string(d.join(OWN)).unwrap();
        assert!(text.contains("# mine") && !text.contains("Fog") && text.contains("8E0906018AB\tvalue 001.1\tEngine speed"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn label_files() {
        let (d, from) = (folder("lbl"), folder("from"));
        let mut l = Labels::load(d.clone());
        let f = from.join("8E0-906-018-AB.lbl");
        std::fs::write(&f, b"; comment\n001,0,General\n001,1,Engine speed,(G28) ; note\n001,2,K\xFChlmittel\nC01,free text\n999,1,x\nLC,05,3,Cornering light, left\nLC,06,,Country\nLC,07,0~3,Several\n").unwrap();
        assert_eq!(l.import(&f, None), Ok(5));
        assert_eq!(l.find("8E0906018AB", "bit 05.3").unwrap().text, "Cornering light, left");
        assert!(l.find("8E0906018AB", "byte 06").is_some() && l.find("8E0906018AB", "byte 07").is_none());
        assert_eq!(l.find("8E0906018AB", "value 001.1").unwrap().text, "Engine speed, (G28)");
        assert_eq!(l.find("8E0906018AB", "value 001.2").unwrap().text, "Kühlmittel");
        assert_eq!(l.find("8E0906018AB", "group 001").unwrap().text, "General");
        assert!(l.import(&f, None).is_err(), "an existing file is not replaced");
        // An engine code in the name needs the person to say which unit it is for.
        let e = from.join("8E0-907-115-AXX.lbl");
        std::fs::copy(&f, &e).unwrap();
        assert!(l.import(&e, None).is_err());
        assert_eq!(l.import(&e, Some("8E0907115B")), Ok(5));
        // Encrypted or foreign files are refused and not copied.
        let b = from.join("8E0-906-019.lbl");
        std::fs::write(&b, [1u8, 0, 200, 7]).unwrap();
        assert!(l.import(&b, None).is_err() && l.import(&from.join("x.mdc"), None).is_err());
        assert_eq!(l.file_count, 2);
        std::fs::remove_dir_all(d).unwrap();
        std::fs::remove_dir_all(from).unwrap();
    }

    /// Written after the element names in ISO 22901-1; no file of a car maker was used.
    #[test]
    fn odx_fault_texts() {
        let (d, from) = (folder("odx"), folder("odx-from"));
        let mut l = Labels::load(d.clone());
        let f = from.join("EV_Test.odx");
        let dtc = |id: &str, n: u32, t: &str| {
            format!("<DTC ID=\"{id}\"><SHORT-NAME>{id}</SHORT-NAME><TROUBLE-CODE>{n}</TROUBLE-CODE><DISPLAY-TROUBLE-CODE>X</DISPLAY-TROUBLE-CODE><TEXT TI=\"t\">{t}</TEXT></DTC>")
        };
        let list = dtc("a", 0x902B15, "Left lamp &amp; wiring\n open circuit")
            + &dtc("b", 0x902B11, "Left lamp short circuit")
            + &dtc("c", 283, "Wheel sensor")
            + &dtc("d", 5, "");
        std::fs::write(&f, format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><ODX MODEL-VERSION=\"2.2.0\"><DIAG-LAYER-CONTAINER><DTC-DOPS><DTC-DOP><DTCS>{list}</DTCS></DTC-DOP></DTC-DOPS></DIAG-LAYER-CONTAINER></ODX>")).unwrap();
        assert!(l.import(&f, None).is_err(), "it must be clear which unit it is for");
        assert_eq!(l.import(&f, Some("8W0907063T")), Ok(3));
        let (e, whole) = l.find_fault("8W0907063K", "B102B-15").unwrap();
        assert_eq!((e.text.as_str(), whole), ("Left lamp & wiring open circuit", true));
        assert_eq!(l.find_fault("8W0907063K", "00283").unwrap().0.text, "Wheel sensor");
        assert!(l.find_fault("8W0907063K", "B102B-13").is_none() && l.find_fault("8W0000000", "B102B-15").is_none());
        // An own note on the code goes first.
        l.set("8W0907063K", "fault B102B", "My lamp").unwrap();
        assert_eq!(l.find_fault("8W0907063K", "B102B-15").unwrap().0.text, "My lamp");
        assert!(l.import(&from.join("x.pdx"), None).unwrap_err().contains("unpack"));
        std::fs::write(&f, "<ODX>").unwrap();
        assert!(l.import(&f, Some("8W0907063T")).is_err());
        std::fs::remove_dir_all(d).unwrap();
        std::fs::remove_dir_all(from).unwrap();
    }

    #[test]
    fn simulated_notes_stay_with_the_simulation() {
        let mut l = Labels::load(folder("sim"));
        assert!(l.find("8E0000018A", "value 001.1").is_none());
        l.simulated = true;
        assert!(l.find("8E0000018A", "value 001.1").is_some());
        std::fs::remove_dir_all(l.dir()).unwrap();
    }
}
