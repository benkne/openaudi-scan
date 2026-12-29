//! The diagnostic report: one self-contained page for the browser or the printer.

use crate::carmap::plural;
use crate::worker::{AdapterInfo, Fault, Faults, Unit, VehicleInfo};

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Hides the serial part of the VIN, for reports that are shared.
pub fn mask_vin(vin: &str) -> String {
    vin.chars().enumerate().map(|(i, c)| if i >= 11 { '•' } else { c }).collect()
}

pub struct Input<'a> {
    pub date: String,
    pub vehicle: Option<&'a VehicleInfo>,
    pub adapter: Option<&'a AdapterInfo>,
    pub units: &'a [Unit],
    pub obd: &'a Faults,
    /// All faults, with codes in both lists counted once.
    pub total: usize,
    pub note: &'a str,
    pub hide_vin: bool,
    pub simulated: bool,
}

fn faults(f: &Faults) -> String {
    let row = |f: &Fault| format!("<li><b>{}</b> {}<br><small>{}</small></li>", esc(&f.code), esc(&f.text), esc(&f.notes.join(", ")));
    match f {
        Faults::Read(l) if l.is_empty() => "<p class=ok>No faults</p>".into(),
        Faults::Read(l) => format!("<ul>{}</ul>", l.iter().map(row).collect::<String>()),
        Faults::Failed(e) => format!("<p class=warn>Could not be read: {}</p>", esc(e)),
        Faults::NotRead => "<p class=warn>Not read</p>".into(),
    }
}

pub fn html(i: &Input) -> String {
    let car = i.vehicle.map(|v| {
        let vin = if i.hide_vin { mask_vin(&v.vin) } else { v.vin.clone() };
        let name = format!("{} {} {}", v.maker, v.model.as_deref().unwrap_or(""), v.year.map(|y| y.to_string()).unwrap_or_default());
        (name.split_whitespace().collect::<Vec<_>>().join(" "), vin)
    });
    let (name, vin) = car.unwrap_or(("Vehicle not identified".into(), String::new()));
    let failed = i.units.iter().filter(|u| matches!(u.faults, Faults::Failed(_) | Faults::NotRead)).count();
    let mut s = format!(
        "<!doctype html><html lang=en><meta charset=utf-8><title>Diagnostic report</title><style>\
body{{font:15px/1.5 system-ui,sans-serif;color:#16181b;max-width:820px;margin:40px auto;padding:0 20px}}\
h1{{font-size:26px;margin:0}}h2{{font-size:18px;margin:28px 0 8px}}section{{border-top:1px solid #d2d5da;padding:12px 0;break-inside:avoid}}\
section h3{{font-size:16px;margin:0}}small,.dim{{color:#5a606a}}code{{font-family:ui-monospace,monospace}}ul{{margin:6px 0;padding-left:20px}}p{{margin:4px 0}}\
.ok{{color:#0b7a52}}.warn{{color:#8f5a00}}</style>\
<h1>{}</h1><p><code>{}</code></p><p class=dim>{}{}</p><p><b>{}, {}</b>{}</p>",
        esc(&name),
        esc(&vin),
        esc(&i.date),
        i.adapter.map(|a| format!(", adapter {}, battery {}", esc(&a.version), esc(&a.voltage))).unwrap_or_default(),
        plural(i.units.len(), "control unit"),
        plural(i.total, "fault"),
        if failed > 0 { format!(" <span class=warn>({} could not be read)</span>", plural(failed, "unit")) } else { String::new() },
    );
    if i.simulated {
        s.push_str("<p class=warn><b>Simulated car. These are not real measurements.</b></p>");
    }
    if !i.note.trim().is_empty() {
        s.push_str(&format!("<h2>Note</h2><p>{}</p>", esc(i.note.trim()).replace('\n', "<br>")));
    }
    s.push_str(&format!("<h2>Exhaust-related codes (OBD-II)</h2>{}<h2>Control units</h2>", faults(i.obd)));
    for u in i.units {
        let coding = u.coding.as_ref().map(|c| format!("<br>Coding <code>{}</code>", crate::elm::to_hex(c))).unwrap_or_default();
        s.push_str(&format!(
            "<section><h3>{:02X} {}</h3><p class=dim>{} &middot; part <code>{}</code> &middot; software <code>{}</code>{coding}</p>{}</section>",
            u.addr,
            esc(&u.name),
            esc(&u.system),
            esc(&u.part),
            esc(&u.software),
            faults(&u.faults)
        ));
    }
    s.push_str("<p class=dim>Made with OpenAudi Scan, an independent open-source program that is not connected to Audi AG.</p></html>");
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker::Proto;

    #[test]
    fn escapes_and_masks() {
        let v = VehicleInfo { vin: "WAUZZZ8E87A000001".into(), maker: "Audi".into(), ..Default::default() };
        let unit = Unit {
            addr: 9,
            name: "Central electrics".into(),
            proto: Proto::Uds(0x70E),
            system: "BCM".into(),
            part: "8V0000086A".into(),
            software: "0101".into(),
            coding: Some(vec![1, 0x9F]),
            faults: Faults::Read(vec![Fault {
                code: "B1234-11".into(),
                text: "Lamp".into(),
                notes: vec!["Present now".into()],
                active: true,
                raw: "923411".into(),
            }]),
        };
        let i = Input {
            date: "today".into(),
            vehicle: Some(&v),
            adapter: None,
            units: &[unit],
            total: 1,
            obd: &Faults::Read(vec![]),
            note: "<script>",
            hide_vin: true,
            simulated: true,
        };
        let h = html(&i);
        // Kept so that the page can be looked at in a browser.
        let _ = std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/target/report-sample.html"), &h);
        assert!(h.contains("1 control unit, 1 fault</b>"));
        assert!(h.contains("WAUZZZ8E87A••••••") && !h.contains("000001"));
        assert!(h.contains("&lt;script&gt;") && !h.contains("<script>"));
    }
}
