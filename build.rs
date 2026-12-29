//! Embeds the program icon and version details into the Windows executable.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        // The icon is drawn by `cargo run --example make_icon`, which must also build without it.
        if std::path::Path::new("assets/icon.ico").exists() {
            res.set_icon("assets/icon.ico");
        }
        res.set("ProductName", "OpenAudi Scan");
        res.set("FileDescription", "OpenAudi Scan");
        res.compile().expect("could not embed the Windows icon");
    }
}
