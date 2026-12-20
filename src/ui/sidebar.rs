//! The second column. Home lists the nav rows (Home, Friends, Saved Notes) and your
//! direct messages; a server lists its channels, voice channels with who is in them. The
//! voice bar sits at the bottom while a call is connecting or up.

use super::{Stoat, avatar};
use crate::models::ChannelKind;
use crate::net::Command;
use crate::theme::{self, Icon};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, Div, ElementId, InteractiveElement, IntoElement, ParentElement, Stateful,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

pub fn render(stoat: &mut Stoat, _window: &mut Window, cx: &mut Context<Stoat>) -> impl IntoElement {
    let list: Vec<AnyElement> = match stoat.session.rail_server.clone() {
        None => home(stoat, cx),
        Some(server) => server_channels(stoat, &server, cx),
    };
    div()
        .w(px(248.))
        .flex_none()
        .h_full()
        .flex()
        .flex_col()
        .child(
            div()
                .id("sidebar-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .pb_2()
                .flex()
                .flex_col()
                .children(list),
        )
        .children(voice_bar(stoat, cx))
}

/// A pill row: 42 tall, radius 28, 8 px padding, a 24 px leading face and a 15/500
/// label. Selected is primary-container; otherwise outline-coloured text with the hover
/// state layer. `unread` lifts the label to on-surface.
pub fn row(id: impl Into<ElementId>, lead: impl IntoElement, label: impl Into<gpui::SharedString>, selected: bool, unread: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .h(px(42.))
        .mx_2()
        .px_2()
        .flex()
        .items_center()
        .gap_2()
        .rounded(theme::RADIUS_XL)
        .text_size(px(15.))
        .font_weight(theme::MEDIUM)
        .cursor_pointer()
        .map(|d| {
            if selected {
                d.bg(rgb(theme::PRIMARY_CONTAINER)).text_color(rgb(theme::ON_PRIMARY_CONTAINER))
            } else {
                d.text_color(rgb(if unread { theme::ON_SURFACE } else { theme::OUTLINE }))
                    .hover(|s| s.bg(theme::hover_layer()))
            }
        })
        .child(lead)
        .child(div().flex_1().min_w_0().truncate().child(label.into()))
}

fn home(stoat: &mut Stoat, cx: &mut Context<Stoat>) -> Vec<AnyElement> {
    let s = &stoat.session;
    let dm_open = s.selected.as_ref().is_some_and(|c| s.store.channels.get(c).is_some_and(|ch| ch.server.is_none()));
    let notes = s.store.channels.values().find(|c| c.kind == ChannelKind::SavedMessages).map(|c| c.id.clone());
    let friends_open = stoat.friends.is_some() && s.selected.is_none();
    let home_lit = stoat.friends.is_none() && !dm_open;

    let mut out: Vec<AnyElement> = vec![
        div()
            .h(px(70.))
            .flex_none()
            .px_4()
            .flex()
            .items_center()
            .text_size(px(16.))
            .font_weight(gpui::FontWeight(550.))
            .child("Conversations")
            .into_any_element(),
        row("nav-home", theme::icon(Icon::Home, px(24.)), "Home", home_lit, false)
            .ml_4()
            .on_click(cx.listener(|this, _, _, cx| {
                this.friends = None;
                this.session.selected = None;
                cx.notify();
            }))
            .into_any_element(),
        row("nav-friends", theme::icon(Icon::Group, px(24.)), "Friends", friends_open, false)
            .ml_4()
            .on_click(cx.listener(|this, _, _, cx| {
                this.friends.get_or_insert_default();
                this.session.selected = None;
                cx.notify();
            }))
            .into_any_element(),
    ];
    if let Some(notes) = notes {
        let lit = s.selected.as_deref() == Some(notes.as_str());
        out.push(
            row("nav-notes", theme::icon(Icon::StickyNote, px(24.)), "Saved Notes", lit, false)
                .ml_4()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.friends = None;
                    this.session.select(notes.clone());
                    cx.notify();
                }))
                .into_any_element(),
        );
    }

    let dms: Vec<_> = s
        .store
        .direct_channels()
        .into_iter()
        .filter(|(cid, _, _)| s.store.channels.get(cid).is_some_and(|c| c.kind != ChannelKind::SavedMessages))
        .collect();
    if !dms.is_empty() {
        out.push(
            div()
                .flex_none()
                .pt(px(27.))
                .pb_2()
                .px(px(23.))
                .text_size(px(13.))
                .font_weight(theme::MEDIUM)
                .child("Direct Messages")
                .into_any_element(),
        );
    }
    for (cid, label, unread) in dms {
        let selected = s.selected.as_deref() == Some(cid.as_str());
        let ch = s.store.channels.get(&cid);
        // A two-person DM shows the other person's presence; a group shows none.
        let presence = ch
            .filter(|c| c.kind == ChannelKind::DirectMessage)
            .and_then(|c| c.recipients.iter().find(|id| Some(id.as_str()) != s.store.me.as_deref()))
            .and_then(|id| s.store.users.get(id))
            .map(|u| theme::presence_colour(u.presence()));
        let face = with_dot(avatar(s.dm_avatar(&cid), px(32.), px(16.)), px(32.), presence, theme::SURFACE_CONTAINER_LOW);
        out.push(
            row(ElementId::Name(cid.clone().into()), face, label, selected, unread)
                .ml_4()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.friends = None;
                    this.session.select(cid.clone());
                    cx.notify();
                }))
                .into_any_element(),
        );
    }
    out
}

/// An avatar with a presence dot cut into its bottom-right corner.
pub fn with_dot(face: impl IntoElement, size: gpui::Pixels, dot: Option<u32>, ring: u32) -> impl IntoElement {
    div().relative().flex_none().size(size).child(face).children(dot.map(|colour| {
        div()
            .absolute()
            .right(px(-2.))
            .bottom(px(-2.))
            .size(px(12.))
            .rounded_full()
            .border_2()
            .border_color(rgb(ring))
            .bg(rgb(colour))
    }))
}

fn server_channels(stoat: &mut Stoat, server: &str, cx: &mut Context<Stoat>) -> Vec<AnyElement> {
    let s = &stoat.session;
    let name = s.store.servers.get(server).map(|v| v.name.clone()).unwrap_or_else(|| server.to_string());
    let mut out: Vec<AnyElement> = vec![
        div()
            .flex_none()
            .h(px(64.))
            .px(px(24.))
            .flex()
            .items_center()
            .text_size(px(16.))
            .font_weight(theme::SEMIBOLD)
            .child(div().truncate().child(name))
            .into_any_element(),
    ];
    let channels: Vec<(String, String, bool, bool)> = s
        .store
        .server_channels(server)
        .iter()
        .map(|c| (c.id.clone(), c.name.clone().unwrap_or_else(|| c.id.clone()), s.store.is_unread(&c.id), c.has_voice()))
        .collect();
    for (cid, cname, unread, voice) in channels {
        let selected = s.selected.as_deref() == Some(cid.as_str());
        let lead = theme::icon(if voice { Icon::Headphones } else { Icon::Tag }, px(24.));
        let pick = cid.clone();
        let mut r = row(ElementId::Name(cid.clone().into()), lead, cname, selected, unread).on_click(cx.listener(
            move |this, _, _, cx| {
                this.friends = None;
                this.session.select(pick.clone());
                cx.notify();
            },
        ));
        if voice {
            let here = s.voice_channel.as_deref() == Some(cid.as_str());
            let busy = s.voice_connecting;
            let target = cid.clone();
            r = r.child(
                div()
                    .id(ElementId::NamedChild(std::sync::Arc::new(ElementId::Name(cid.clone().into())), "join".into()))
                    .px_2()
                    .py_1()
                    .rounded_full()
                    .text_size(px(12.))
                    .font_weight(theme::MEDIUM)
                    .bg(rgb(theme::SECONDARY_CONTAINER))
                    .text_color(rgb(theme::ON_SECONDARY_CONTAINER))
                    .child(if here { "Leave" } else { "Join" })
                    .map(|d| {
                        if busy {
                            d.opacity(0.38)
                        } else {
                            d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                                // The row underneath selects the channel; the button only
                                // joins or leaves.
                                cx.stop_propagation();
                                this.session.send(if here {
                                    Command::LeaveVoice
                                } else {
                                    Command::JoinVoice { channel: target.clone() }
                                });
                            }))
                        }
                    }),
            );
        }
        out.push(r.into_any_element());
        if voice {
            for (user, muted) in s.voice_occupants(&cid) {
                out.push(occupant(stoat, &cid, &user, muted, false, 48.).into_any_element());
            }
        }
    }
    out
}

/// One person in a voice channel: a small avatar, the name, and a crossed-out mic when
/// muted. `speaking` rings the avatar in the online colour.
fn occupant(stoat: &Stoat, channel: &str, user: &str, muted: bool, speaking: bool, indent: f32) -> impl IntoElement {
    let s = &stoat.session;
    div()
        .flex_none()
        .h(px(32.))
        .ml(px(indent))
        .mr_4()
        .flex()
        .items_center()
        .gap_2()
        .text_size(px(13.))
        .font_weight(theme::MEDIUM)
        .text_color(rgb(theme::ON_SURFACE_VARIANT))
        .child(
            div()
                .flex_none()
                .rounded_full()
                .border_2()
                .border_color(if speaking { rgb(theme::ONLINE) } else { gpui::rgba(0) })
                .child(avatar(s.avatar_uri(channel, user), px(22.), px(11.))),
        )
        .child(div().flex_1().min_w_0().truncate().child(s.author_label(channel, user)))
        .when(muted, |d| d.child(theme::icon(Icon::MicOff, px(16.))))
}

fn voice_bar(stoat: &mut Stoat, cx: &mut Context<Stoat>) -> Option<impl IntoElement> {
    let s = &stoat.session;
    if !s.voice_connecting && s.voice_channel.is_none() {
        return None;
    }
    let channel = s.voice_channel.clone().unwrap_or_default();
    let name = s.store.channels.get(&channel).and_then(|c| c.name.clone()).unwrap_or_else(|| "Voice".into());
    let muted = s.muted;
    let bar = div()
        .flex_none()
        .m_2()
        .p_2()
        .rounded(theme::RADIUS_LG)
        .bg(rgb(theme::SURFACE_CONTAINER))
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_1()
                .text_size(px(14.))
                .font_weight(theme::MEDIUM)
                .child(theme::icon(Icon::Headphones, px(20.)))
                .child(div().flex_1().min_w_0().truncate().child(name)),
        );
    if s.voice_connecting {
        return Some(bar.child(
            div().px_1().text_size(px(12.)).text_color(rgb(theme::OUTLINE)).child("Connecting…"),
        ));
    }
    let people: Vec<AnyElement> = s
        .voice_users
        .iter()
        .map(|u| {
            let muted = s.store.me.as_deref() == Some(u.as_str()) && s.muted;
            let speaking = s.voice_speaking.contains(u);
            occupant(stoat, &channel, u, muted, speaking, 4.).into_any_element()
        })
        .collect();
    Some(
        bar.children(people).child(
            div()
                .flex()
                .gap_2()
                .pt_1()
                .child(
                    super::icon_button("voice-mute", if muted { Icon::MicOff } else { Icon::Mic }, 36.)
                        .bg(rgb(if muted { theme::ERROR_CONTAINER } else { theme::SECONDARY_CONTAINER }))
                        .tooltip(move |window, cx| {
                            gpui_component::tooltip::Tooltip::new(if muted { "Unmute" } else { "Mute" }).build(window, cx)
                        })
                        .on_click(cx.listener(move |this, _, _, _| this.session.send(Command::SetMuted(!muted)))),
                )
                .child(
                    super::icon_button("voice-leave", Icon::CallEnd, 36.)
                        .bg(rgb(theme::ERROR_CONTAINER))
                        .text_color(rgb(theme::ON_ERROR_CONTAINER))
                        .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Leave").build(window, cx))
                        .on_click(cx.listener(|this, _, _, _| this.session.send(Command::LeaveVoice))),
                ),
        ),
    )
}
