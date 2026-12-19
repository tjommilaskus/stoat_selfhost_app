//! The far-left column: home, you, your direct messages, a rule, your servers, and
//! settings pinned to the bottom. `rail_server` is the whole navigation state: `None` is
//! home, `Some(id)` is that server.

use super::{Stoat, avatar};
use crate::theme::{self, Icon};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    Animation, AnimationExt as _, AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, div, ease_in_out, px, rgb,
};
use gpui_component::tooltip::Tooltip;
use std::time::Duration;

const ITEM: f32 = 42.;

pub fn render(stoat: &mut Stoat, _window: &mut Window, cx: &mut Context<Stoat>) -> impl IntoElement {
    let s = &stoat.session;
    // Home only counts as the selection when no DM is open, or its bar and the DM's
    // would both be lit at once.
    let dm_open = s
        .selected
        .as_ref()
        .is_some_and(|c| s.store.channels.get(c).is_some_and(|ch| ch.server.is_none()));

    let mut entries: Vec<AnyElement> = Vec::new();
    entries.push(
        item("rail-home", "Home", s.rail_server.is_none() && !dm_open, round_glyph(Icon::Home))
            .on_click(cx.listener(|this, _, _, cx| {
                this.session.rail_server = None;
                cx.notify();
            }))
            .into_any_element(),
    );

    // You. Not clickable: it says who you are signed in as.
    if let Some(me) = s.store.me.clone() {
        let user = s.store.users.get(&me);
        let name = user.map(|u| u.label()).unwrap_or_else(|| "You".into());
        let dot = user.map(|u| theme::presence_colour(u.presence())).unwrap_or(theme::OUTLINE);
        let face = div()
            .relative()
            .size(px(ITEM))
            .child(avatar(s.avatar_uri("", &me), px(ITEM), px(ITEM / 2.)))
            .child(
                div()
                    .absolute()
                    .right(px(-2.))
                    .bottom(px(-2.))
                    .size(px(13.))
                    .rounded_full()
                    .border_2()
                    .border_color(rgb(theme::SURFACE_CONTAINER_HIGH))
                    .bg(rgb(dot)),
            );
        entries.push(item("rail-me", name, false, face).into_any_element());
    }

    // Direct messages, most recently active first: `direct_channels` sorts by last
    // message id, which is a ULID and therefore send order.
    for (cid, label, unread) in s.store.direct_channels() {
        let selected = s.selected.as_deref() == Some(cid.as_str());
        let face = avatar(s.dm_avatar(&cid), px(ITEM), px(ITEM / 2.));
        let tip = if unread { format!("{label} \u{2022}") } else { label };
        entries.push(
            item(ElementId::Name(cid.clone().into()), tip, selected, face)
                .on_click(cx.listener(move |this, _, _, cx| {
                    // A DM belongs to no server, so home is the view that lists it.
                    this.session.rail_server = None;
                    this.session.select(cid.clone());
                    cx.notify();
                }))
                .into_any_element(),
        );
    }

    entries.push(
        div()
            .flex_none()
            .w(px(32.))
            .h(px(1.))
            .mx(px(12.))
            .my(px(4.))
            .bg(rgb(theme::OUTLINE_VARIANT))
            .into_any_element(),
    );

    let mut servers: Vec<_> = s.store.servers.values().collect();
    servers.sort_by(|a, b| a.name.cmp(&b.name));
    for server in servers {
        let id = server.id.clone();
        let selected = s.rail_server.as_deref() == Some(id.as_str());
        let face = match &server.icon {
            Some(file) => avatar(s.autumn(file), px(ITEM), px(ITEM / 2.)).into_any_element(),
            // No icon: the first letter, which is what the web client falls back to.
            None => div()
                .size(px(ITEM))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(theme::SURFACE_CONTAINER_LOW))
                .text_size(px(12.))
                .font_weight(theme::SEMIBOLD)
                .child(server.name.chars().next().unwrap_or('?').to_string())
                .into_any_element(),
        };
        entries.push(
            item(ElementId::Name(id.clone().into()), server.name.clone(), selected, face)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.session.rail_server = Some(id.clone());
                    cx.notify();
                }))
                .into_any_element(),
        );
    }

    div()
        .w(px(56.))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .child(
            div()
                .id("rail-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .pt(px(7.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(14.))
                .children(entries),
        )
        .child(
            div().flex().flex_col().items_center().py(px(7.)).child(
                item("rail-settings", "Settings", false, round_glyph(Icon::Settings))
                    .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx))),
            ),
        )
}

/// One rail entry: the face, a tooltip, and the selection bar the web client draws as
/// `::before` (12 px wide at left −8, so 4 px show; 32 tall when selected, growing over
/// 100 ms).
fn item(
    id: impl Into<ElementId>,
    tip: impl Into<SharedString>,
    selected: bool,
    face: impl IntoElement,
) -> gpui::Stateful<gpui::Div> {
    let id = id.into();
    let tip: SharedString = tip.into();
    div()
        .id(id.clone())
        .relative()
        .flex_none()
        .w(px(56.))
        .flex()
        .justify_center()
        .cursor_pointer()
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .when(selected, |d| {
            d.child(
                div()
                    .absolute()
                    .left(px(-8.))
                    .top(px(ITEM / 2.))
                    .w(px(12.))
                    .rounded(theme::RADIUS_XS)
                    .bg(rgb(theme::ON_SURFACE))
                    // Keyed on the id so selecting another entry replays the growth.
                    .with_animation(
                        ElementId::NamedChild(std::sync::Arc::new(id), "bar".into()),
                        Animation::new(Duration::from_millis(100)).with_easing(ease_in_out),
                        |bar, t| bar.h(px(32. * t)).mt(px(-16. * t)),
                    ),
            )
        })
        .child(face)
}

/// Home and settings: a filled 32 px glyph in a 42 px circle.
fn round_glyph(icon: Icon) -> impl IntoElement {
    div()
        .size(px(ITEM))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgb(theme::SURFACE_CONTAINER_LOW))
        .hover(|s| s.bg(theme::mix(theme::SURFACE_CONTAINER_LOW, theme::ON_SURFACE, 0.08)))
        .child(theme::icon_filled(icon, px(28.)))
}
