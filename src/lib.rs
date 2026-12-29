//! OpenAudi Scan: everything but the entry points, which are `main.rs` and `android.rs`.

#[cfg(target_os = "android")]
mod android;
mod app;
mod audi;
mod carmap;
mod elm;
mod labels;
mod obd;
mod report;
mod signals;
mod sim;
mod tp20;
mod widgets;
mod worker;

#[cfg(not(target_os = "android"))]
use eframe::egui;
use std::path::PathBuf;

/// Command-line options, used for previews.
pub struct Options {
    pub screenshot: Option<PathBuf>,
    pub demo: Option<String>,
    pub car: Option<String>,
    pub theme: Option<String>,
}

#[cfg(not(target_os = "android"))]
pub fn run() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let get = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let opts = Options { screenshot: get("--screenshot").map(PathBuf::from), demo: get("--demo"), car: get("--car"), theme: get("--theme") };

    let mut viewport = egui::ViewportBuilder::default().with_title("OpenAudi Scan").with_inner_size([1280.0, 820.0]).with_min_inner_size([1060.0, 660.0]);
    match eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")) {
        Ok(icon) => viewport = viewport.with_icon(icon),
        Err(e) => eprintln!("could not load the window icon: {e}"),
    }
    if opts.screenshot.is_some() {
        // Draw in the background without taking the focus.
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    #[allow(unused_mut)]
    let mut native = eframe::NativeOptions { viewport, ..Default::default() };
    #[cfg(target_os = "macos")]
    if opts.screenshot.is_some() {
        native.event_loop_builder = Some(Box::new(|b| {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            b.with_activate_ignoring_other_apps(false);
        }));
    }
    eframe::run_native("OpenAudi Scan", native, Box::new(move |cc| Box::new(app::App::new(cc, opts))))
}
