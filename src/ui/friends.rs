//! The friends page, inside the content card: a vertical tab strip (add, Online, All,
//! Pending) and the list for the chosen tab. Pending holds both incoming requests (Accept,
//! Deny) and sent ones (Remove); Blocked is left out, as this app has no blocking.

use super::{Stoat, avatar, filled_field, pill_button, sidebar::with_dot};
use crate::models::{Presence, RelationshipStatus as R};
use crate::net::Command;
use crate::theme::{self, Icon};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    Window, div, px, rgb,
};

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Tab {
    #[default]
    Online,
    All,
    Pending,
}

impl Stoat {
    pub(super) fn add_friend(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.friend_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        self.session.send(Command::AddFriend { username: name });
        self.friend_input.update(cx, |f, cx| f.set_value("", window, cx));
    }
}

pub fn render(stoat: &mut Stoat, window: &mut Window, cx: &mut Context<Stoat>) -> impl IntoElement {
    let tab = stoat.friends.unwrap_or_default();
    let relations = stoat.session.relations();
    let users = &stoat.session.store.users;
    let online = |id: &str| users.get(id).is_some_and(|u| u.presence() != Presence::Invisible);

    let pick = |status: R, only_online: bool| -> Vec<String> {
        let mut ids: Vec<String> = relations
            .iter()
            .filter(|(id, s)| *s == status && (!only_online || online(id)))
            .map(|(id, _)| id.clone())
            .collect();
        ids.sort_by_key(|id| users.get(id).map(|u| u.label().to_lowercase()).unwrap_or_default());
        ids
    };
    let groups: Vec<(&str, Vec<String>, R)> = match tab {
        Tab::Online => vec![("Online", pick(R::Friend, true), R::Friend)],
        Tab::All => vec![("All", pick(R::Friend, false), R::Friend)],
        Tab::Pending => vec![("Incoming", pick(R::Incoming, false), R::Incoming), ("Outgoing", pick(R::Outgoing, false), R::Outgoing)],
    };

    let mut list: Vec<AnyElement> = Vec::new();
    if stoat.adding_friend {
        list.push(
            div()
                .flex()
                .items_center()
                .gap_2()
                .px(px(15.))
                .pb_4()
                .child(div().w(px(320.)).child(filled_field(&stoat.friend_input, Some("Add by username#0000"), None, window, cx)))
                .child(pill_button("add-friend-send", "Send request", true).on_click(cx.listener(|this, _, window, cx| this.add_friend(window, cx))))
                .into_any_element(),
        );
    }
    let empty = groups.iter().all(|(_, ids, _)| ids.is_empty());
    for (title, ids, status) in groups {
        list.push(
            div()
                .px(px(15.))
                .pt_2()
                .pb_1()
                .text_size(px(11.))
                .font_weight(theme::MEDIUM)
                .text_color(rgb(theme::ON_SURFACE_VARIANT))
                .child(format!("{title} – {}", ids.len()))
                .into_any_element(),
        );
        for id in ids {
            list.push(person(stoat, &id, status, cx).into_any_element());
        }
    }
    if empty {
        list.push(
            div()
                .px(px(15.))
                .pt_4()
                .text_size(px(16.))
                .text_color(rgb(theme::OUTLINE))
                .child("Nobody here right now!")
                .into_any_element(),
        );
    }

    div()
        .size_full()
        .flex()
        .child(
            div()
                .w(px(72.))
                .flex_none()
                .pt(px(14.))
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .id("friends-add")
                        .size(px(40.))
                        .mb_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(theme::RADIUS_MD)
                        .bg(rgb(theme::PRIMARY))
                        .text_color(rgb(theme::ON_PRIMARY))
                        .cursor_pointer()
                        .child(theme::icon(Icon::PersonAdd, px(24.)))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.adding_friend = !this.adding_friend;
                            if this.adding_friend {
                                this.friend_input.update(cx, |f, cx| f.focus(window, cx));
                            }
                            cx.notify();
                        })),
                )
                .child(tab_button(Tab::Online, Icon::WavingHand, "Online", tab, cx))
                .child(tab_button(Tab::All, Icon::Inbox, "All", tab, cx))
                .child(tab_button(Tab::Pending, Icon::Schedule, "Pending", tab, cx)),
        )
        .child(
            div()
                .id("friends-list")
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_y_scroll()
                .pt(px(20.))
                .pr_4()
                .flex()
                .flex_col()
                .children(list),
        )
}

fn tab_button(this: Tab, icon: Icon, label: &'static str, current: Tab, cx: &mut Context<Stoat>) -> impl IntoElement {
    let selected = this == current;
    div()
        .id(label)
        .w(px(56.))
        .flex()
        .flex_col()
        .items_center()
        .gap_1()
        .cursor_pointer()
        .child(
            div()
                .w(px(56.))
                .h(px(32.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .map(|d| if selected { d.bg(rgb(theme::SECONDARY_CONTAINER)) } else { d.hover(|s| s.bg(theme::hover_layer())) })
                .child(theme::icon(icon, px(24.))),
        )
        .child(div().text_size(px(12.)).font_weight(theme::MEDIUM).child(label))
        .on_click(cx.listener(move |stoat, _, _, cx| {
            stoat.friends = Some(this);
            cx.notify();
        }))
}

/// One person: avatar with presence, name, and the actions their status allows. The row
/// opens a DM with them.
fn person(stoat: &Stoat, id: &str, status: R, cx: &mut Context<Stoat>) -> impl IntoElement {
    let s = &stoat.session;
    let user = s.store.users.get(id);
    let name = user.map(|u| u.label()).unwrap_or_else(|| id.to_string());
    let dot = user.map(|u| theme::presence_colour(u.presence()));
    let open = id.to_string();
    let action = |label: &'static str, icon: Icon, add: bool, cx: &mut Context<Stoat>| {
        let user = id.to_string();
        super::icon_button(label, icon, 36.)
            .bg(rgb(theme::SECONDARY_CONTAINER))
            .text_color(rgb(theme::ON_SECONDARY_CONTAINER))
            .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(label).build(window, cx))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.session.send(Command::SetFriend { user: user.clone(), add });
            }))
    };
    let actions: Vec<AnyElement> = match status {
        R::Incoming => vec![
            action("Accept", Icon::Check, true, cx).into_any_element(),
            action("Deny", Icon::Close, false, cx).into_any_element(),
        ],
        // Cancelling a sent request and unfriending are the same call.
        _ => vec![action("Remove", Icon::PersonRemove, false, cx).into_any_element()],
    };
    div()
        .id(ElementId::Name(format!("friend-{id}").into()))
        .h(px(56.))
        .px(px(15.))
        .flex()
        .items_center()
        .gap_3()
        .rounded(theme::RADIUS_MD)
        .cursor_pointer()
        .hover(|s| s.bg(theme::hover_layer()))
        .child(with_dot(avatar(s.avatar_uri("", id), px(36.), px(18.)), px(36.), dot, theme::SURFACE_CONTAINER_LOWEST))
        .child(div().flex_1().min_w_0().truncate().text_size(px(14.)).font_weight(theme::MEDIUM).child(name))
        .children(actions)
        .on_click(cx.listener(move |this, _, _, _| this.session.send(Command::OpenDm { user: open.clone() })))
}
