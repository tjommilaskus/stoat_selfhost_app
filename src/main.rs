//! A native Stoat client — GPUI on the main thread, sockets on a tokio thread.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod config;
mod db;
mod http;
// The model layer mirrors the spec rather than only what today's slice reads, so
// "never read" there is expected. Scoped to this module, not the crate.
#[allow(dead_code)]
mod models;
mod net;
mod session;
mod store;
mod text;
mod theme;
mod ui;
mod voice;
mod ws;

fn main() {
    // `reqwest` brings aws-lc-rs and livekit's own reqwest 0.12 brings ring. Cargo
    // unifies both onto one `rustls`, which then refuses to guess and panics on the
    // first TLS connect — taking the whole network thread with it and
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

    use gpui::AppContext as _;
    gpui_platform::application().run(|cx: &mut gpui::App| {
        gpui_component::init(cx);
        theme::install(cx);
        http::install(cx);
        let bounds = gpui::Bounds::centered(None, gpui::size(gpui::px(1000.), gpui::px(700.)), cx);
        let options = gpui::WindowOptions {
            window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
            window_min_size: Some(gpui::size(gpui::px(600.), gpui::px(400.))),
            titlebar: Some(gpui::TitlebarOptions {
                title: Some("Stoat".into()),
                ..Default::default()
            }),
            app_id: Some("stoatapp".into()),
            ..Default::default()
        };
        let opening = cx.open_window(options, |window, cx| {
            let view = cx.new(|cx| ui::Stoat::new(window, cx));
            cx.new(|cx| gpui_component::Root::new(view, window, cx))
        });
        cx.spawn(async move |_| {
            if let Err(e) = opening.await {
                eprintln!("could not open the window: {e}");
            }
        })
        .detach();
        cx.activate(true);
    });
}
