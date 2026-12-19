//! The GPUI front end. [`Stoat`] is the root view: it owns the [`Session`], pumps
//! [`net::Update`]s into it, and lays out the panels.

use crate::config::Settings;
use crate::net;
use crate::session::Session;
use gpui::{Context, IntoElement, ParentElement, Render, Styled, Task, Window, div};

pub struct Stoat {
    pub session: Session,
    /// Awaits updates from the network thread; dropped with the view.
    _pump: Task<()>,
}

impl Stoat {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = Settings::load();
        let net::Handle { tx, mut rx } = net::spawn(settings.clone());
        let session = Session::new(settings, tx, crate::db::Db::open());
        // The only thing that wakes the UI: an update arriving. No frame loop, no polling.
        let pump = cx.spawn_in(window, async move |this, cx| {
            while let Some(update) = rx.recv().await {
                let applied = this.update_in(cx, |stoat, window, cx| {
                    stoat.session.apply(update, window.is_window_active());
                    cx.notify();
                });
                if applied.is_err() {
                    break;
                }
            }
        });
        Self {
            session,
            _pump: pump,
        }
    }
}

impl Render for Stoat {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(self.session.status.clone())
    }
}
