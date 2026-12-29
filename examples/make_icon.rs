//! Draws the program icon (an "A" crossed by a scan line) and writes assets/icon.svg,
//! assets/icon.png and assets/icon.ico. Run with `cargo run --example make_icon` after
//! changing it, and keep `logo` in src/widgets.rs the same.

const GRID: f32 = 24.0;
const RADIUS: f32 = 5.5;
const TOP: [f32; 3] = [52.0, 58.0, 68.0];
const BOTTOM: [f32; 3] = [17.0, 19.0, 23.0];
const INK: [f32; 3] = [255.0, 255.0, 255.0];
const SCAN: [f32; 3] = [46.0, 230.0, 197.0];
/// The left leg above and below the scan line; the right one is its mirror image.
const LEGS: [[(f32, f32); 4]; 2] = [[(10.3, 4.8), (13.7, 4.8), (10.73, 11.8), (7.33, 11.8)], [(5.64, 15.8), (9.04, 15.8), (7.6, 19.2), (4.2, 19.2)]];
/// Scan line: left, right, middle height, half thickness.
const LINE: (f32, f32, f32, f32) = (3.0, 21.0, 13.8, 0.9);

fn inside(p: (f32, f32), shape: &[(f32, f32); 4]) -> bool {
    (0..4).all(|i| {
        let (a, b) = (shape[i], shape[(i + 1) % 4]);
        (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0) >= 0.0
    })
}

/// Colour and opacity at one point of the 24-unit grid.
fn sample(x: f32, y: f32) -> ([f32; 3], f32) {
    let edge = GRID / 2.0 - RADIUS;
    let (qx, qy) = ((x - 12.0).abs() - edge, (y - 12.0).abs() - edge);
    if qx.max(0.0).hypot(qy.max(0.0)) > RADIUS {
        return ([0.0; 3], 0.0);
    }
    let (left, right, middle, half) = LINE;
    if (x - x.clamp(left + half, right - half)).hypot(y - middle) < half {
        return (SCAN, 1.0);
    }
    if LEGS.iter().any(|leg| inside((x, y), leg) || inside((GRID - x, y), leg)) {
        return (INK, 1.0);
    }
    let t = y / GRID;
    ([0, 1, 2].map(|k| TOP[k] + (BOTTOM[k] - TOP[k]) * t), 1.0)
}

fn draw(n: u32) -> Vec<u8> {
    const S: u32 = 6;
    let img = image::RgbaImage::from_fn(n, n, |px, py| {
        let mut sum = [0.0f32; 4];
        for i in 0..S * S {
            let f = |p: u32, s: u32| (p as f32 + (s as f32 + 0.5) / S as f32) * GRID / n as f32;
            let (colour, opacity) = sample(f(px, i % S), f(py, i / S));
            for k in 0..3 {
                sum[k] += colour[k] * opacity;
            }
            sum[3] += opacity;
        }
        let a = sum[3].max(1e-6);
        image::Rgba([(sum[0] / a) as u8, (sum[1] / a) as u8, (sum[2] / a) as u8, (sum[3] / (S * S) as f32 * 255.0) as u8])
    });
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageOutputFormat::Png).expect("PNG encoding");
    out.into_inner()
}

fn svg() -> String {
    let hex = |c: [f32; 3]| format!("#{:02X}{:02X}{:02X}", c[0] as u8, c[1] as u8, c[2] as u8);
    let mut legs = String::new();
    for leg in LEGS {
        for mirrored in [false, true] {
            let mut points = leg.map(|(x, y)| format!("{:.2} {y:.2}", if mirrored { GRID - x } else { x }));
            if mirrored {
                // Both legs must run the same way round, or their overlap becomes a hole.
                points.reverse();
            }
            legs += &format!("M{}Z", points.join("L"));
        }
    }
    let (left, right, middle, half) = LINE;
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" role="img" aria-label="OpenAudi Scan">
  <linearGradient id="tile" x2="0" y2="1"><stop stop-color="{}"/><stop offset="1" stop-color="{}"/></linearGradient>
  <rect width="24" height="24" rx="{RADIUS}" fill="url(#tile)"/>
  <path d="{legs}" fill="{}"/>
  <rect x="{left}" y="{:.1}" width="{}" height="{:.1}" rx="{half}" fill="{}"/>
</svg>
"##,
        hex(TOP),
        hex(BOTTOM),
        hex(INK),
        middle - half,
        right - left,
        2.0 * half,
        hex(SCAN)
    )
}

fn main() -> std::io::Result<()> {
    std::fs::write("assets/icon.svg", svg())?;
    std::fs::write("assets/icon.png", draw(256))?;
    let images: Vec<(u32, Vec<u8>)> = [16, 24, 32, 48, 64, 256].into_iter().map(|n| (n, draw(n))).collect();
    let mut ico = vec![0, 0, 1, 0, images.len() as u8, 0];
    let mut offset = 6 + 16 * images.len() as u32;
    for (n, png) in &images {
        ico.extend([*n as u8, *n as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend((png.len() as u32).to_le_bytes());
        ico.extend(offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for (_, png) in &images {
        ico.extend(png);
    }
    std::fs::write("assets/icon.ico", ico)
}
