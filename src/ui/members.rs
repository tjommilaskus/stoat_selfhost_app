//! The member column beside a server channel's card: who is online, then everyone
//! else, as the web client lists them. Clicking someone opens a DM with them.

use super::sidebar::with_dot;
use super::{Stoat, avatar};
use crate::models::Presence;
use crate::net::Command;
use crate::theme;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    ClickEvent, Context, ElementId, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    Window, div, px, rgb,
};

impl Stoat {
    /// The server whose members the column lists: the selected channel's, while the
    /// column is switched on and the window has room for it. Nothing for a DM, a group
    /// or a page without a channel.
    pub(super) fn member_server(&self, window: &Window) -> Option<String> {
        let s = &self.session;
        let channel = s.store.channels.get(s.selected.as_deref()?)?;
        (self.show_members && fits(window.viewport_size().width.into())).then(|| channel.server.clone()).flatten()
    }
}

pub fn render(stoat: &mut Stoat, server: &str, _window: &mut Window, cx: &mut Context<Stoat>) -> impl IntoElement {
    let s = &stoat.session;
    let channel = s.selected.clone().unwrap_or_default();
    let (online, offline) = s.member_groups(server);

    let label = |text: String| {
        div().pt_4().pb_1().px(px(14.)).text_size(px(11.)).font_weight(theme::MEDIUM).child(text)
    };
    let row = |(id, name, presence): (String, String, Presence), away: bool, cx: &mut Context<Stoat>| {
        let face = avatar(s.avatar_uri(&channel, &id), px(32.), px(16.));
        let dot = Some(theme::presence_colour(presence));
        div()
            .id(ElementId::Name(format!("member-{id}").into()))
            .h(px(42.))
            .mx_2()
            .px_2()
            .flex()
            .items_center()
            .gap_3()
            .rounded(theme::RADIUS_SM)
            .cursor_pointer()
            .hover(|st| st.bg(theme::hover_layer()))
            .child(div().when(away, |d| d.opacity(0.3)).child(with_dot(face, px(32.), dot, theme::SURFACE_CONTAINER_LOW)))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(14.))
                    .font_weight(theme::MEDIUM)
                    .text_color(rgb(if away { theme::OUTLINE_VARIANT } else { theme::ON_SURFACE }))
                    .child(name),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.session.send(Command::OpenDm { user: id.clone() });
                cx.notify();
            }))
    };

    let mut list = div()
        .id("members")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .pb_2()
        .child(
            div()
                .pt(px(13.))
                .px(px(14.))
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(11.))
                .font_weight(theme::MEDIUM)
                .child(div().size(px(8.)).rounded_full().bg(rgb(theme::ONLINE)))
                .child(format!("{} members online", online.len())),
        );
    for (title, group, away) in [("Online", online, false), ("Offline", offline, true)] {
        if group.is_empty() {
            continue;
        }
        list = list.child(label(format!("{title} \u{2013} {}", group.len())));
        let rows: Vec<_> = group.into_iter().map(|m| row(m, away, cx)).collect();
        list = list.children(rows);
    }
    div().flex_none().w(px(240.)).h_full().flex().flex_col().child(list)
}

/// Whether a window this wide has room for the column beside a usable card: rail,
/// sidebar and column take about 540 px, and the card needs about 360 of its own.
pub(super) fn fits(window_width: f32) -> bool {
    window_width >= 900.
}

#[cfg(test)]
mod tests {
    #[test]
    fn column_steps_aside_in_a_narrow_window() {
        assert!(!super::fits(600.), "the minimum window would leave the card ~50 px");
        assert!(!super::fits(880.));
        assert!(super::fits(900.));
        assert!(super::fits(1000.), "the default window keeps it");
    }
}
