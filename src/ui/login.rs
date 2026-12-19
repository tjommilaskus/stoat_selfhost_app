//! The signed-out screen: the right-hand column of the web client's login page, centred.

use super::{Stoat, filled_field};
use crate::theme::{self, Icon};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Window,
    div, px, rgb,
};

pub fn render(stoat: &mut Stoat, window: &mut Window, cx: &mut Context<Stoat>) -> impl IntoElement {
    let masked = stoat.password.read(cx).presentation().is_masked();
    let reveal = div()
        .id("reveal")
        .cursor_pointer()
        .text_color(rgb(theme::ON_SURFACE_VARIANT))
        .child(theme::icon(if masked { Icon::Visibility } else { Icon::VisibilityOff }, px(24.)))
        .on_click(cx.listener(|this, _, window, cx| {
            this.password.update(cx, |p, cx| p.toggle_masked(window, cx));
        }));
    let busy = stoat.session.logging_in;

    div().flex_1().flex().items_center().justify_center().child(
        div()
            .w(px(440.))
            .flex()
            .flex_col()
            .child(
                div()
                    .w(px(62.))
                    .h(px(50.))
                    .mb_8()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgb(theme::SECONDARY_CONTAINER))
                    .text_color(rgb(theme::ON_SECONDARY_CONTAINER))
                    .rounded_t(theme::RADIUS_LG)
                    .rounded_br(theme::RADIUS_LG)
                    .rounded_bl(px(5.))
                    .text_size(px(20.))
                    .child("•••"),
            )
            .child(
                div()
                    .text_size(px(43.))
                    .line_height(px(52.))
                    .font_weight(FontWeight(720.))
                    .child("Welcome back"),
            )
            .child(
                div()
                    .mt_2()
                    .mb_8()
                    .text_size(px(16.))
                    .text_color(rgb(theme::ON_SURFACE_VARIANT))
                    .child(stoat.session.settings.api_url.clone()),
            )
            .child(filled_field(&stoat.email, None, None, window, cx))
            .child(div().h(px(18.)))
            .child(filled_field(&stoat.password, None, Some(reveal.into_any_element()), window, cx))
            .child(
                div().flex().justify_center().my_6().child(
                    div()
                        .id("open-settings")
                        .px_3()
                        .py_2()
                        .rounded_full()
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::hover_layer()))
                        .text_color(rgb(theme::PRIMARY))
                        .font_weight(theme::MEDIUM)
                        .child("Settings")
                        .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx))),
                ),
            )
            .child(
                div()
                    .id("log-in")
                    .h(px(54.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(rgb(theme::PRIMARY))
                    .text_color(rgb(theme::ON_PRIMARY))
                    .text_size(px(15.))
                    .font_weight(FontWeight::BOLD)
                    .child(if busy { "Logging in…" } else { "Log in" })
                    .when(busy, |d| d.opacity(0.6))
                    .when(!busy, |d| {
                        d.cursor_pointer()
                            .hover(|s| s.bg(theme::mix(theme::PRIMARY, theme::ON_PRIMARY, 0.08)))
                            .on_click(cx.listener(|this, _, window, cx| this.submit_login(window, cx)))
                    }),
            )
            .children(stoat.session.login_error.clone().map(|err| {
                div().mt_4().text_color(rgb(theme::ERROR)).child(err)
            })),
    )
}
