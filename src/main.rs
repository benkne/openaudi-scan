#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(target_os = "android"))]
fn main() -> eframe::Result<()> {
    openaudi::run()
}

/// On Android the program starts in `android.rs` of the library.
#[cfg(target_os = "android")]
fn main() {}
