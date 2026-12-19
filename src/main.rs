//! Slices 1-3: a native Stoat client — login, gateway, sidebar, message view, send.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod app;
mod config;
mod db;
// The model layer mirrors the spec rather than only what today's slice reads, so
// "never read" there is expected. Scoped to this module, not the crate.
#[allow(dead_code)]
mod models;
mod net;
mod store;
mod text;
mod theme;
mod voice;
mod ws;

fn main() -> eframe::Result {
    // `reqwest` brings aws-lc-rs and `egui_extras`' image loader brings ring (via
    // ehttp -> ureq). Cargo unifies both onto one `rustls`, which then refuses to guess
    // and panics on the first TLS connect — taking the whole network thread with it and
    // leaving the UI stuck on "connecting…". Pick one explicitly, before any socket opens.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    // A bare macOS binary has no app bundle, and `mac-notification-sys` then passes its
    // literal placeholder `use_default` to Launch Services — which pops a "Where is
    // use_default?" application picker instead of showing a notification. Borrow an
    // installed bundle id so notifications have somewhere to come from.
    // The real fix is shipping a .app bundle; this keeps a plain `cargo run` usable.
    #[cfg(target_os = "macos")]
    {
        // Inside a .app we own a real bundle id and notifications come from us. Run
        // straight from `cargo run` and there is none, so borrow the host terminal's —
        // otherwise mac-notification-sys passes its literal `use_default` placeholder to
        // Launch Services, which pops a "Where is use_default?" application picker.
        let bundled = std::env::current_exe()
            .ok()
            .filter(|p| p.to_string_lossy().contains(".app/Contents/MacOS/"))
            .is_some();
        let bundle = if bundled {
            "no.vjd.stoat".to_owned()
        } else {
            notify_rust::get_bundle_identifier_or_default("Terminal")
        };
        let _ = notify_rust::set_application(&bundle);
    }

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1000.0, 700.0])
            .with_min_inner_size([600.0, 400.0])
            .with_title("Stoat"),
        ..Default::default()
    };
    eframe::run_native(
        "stoatapp",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}
