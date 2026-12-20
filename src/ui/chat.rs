//! The message card: one virtual list per channel, the web client's message rows, and the
//! typing line. Rows are drawn lazily by the list, so they read the view through its
//! entity rather than borrowing it.

use super::{Stoat, avatar};
use crate::models::{Message, Metadata};
use crate::net::Command;
use crate::session::Session;
use crate::text::{self, Segment};
use crate::theme::{self, Icon};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, ClickEvent, Context, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, StyledImage as _, Task, Window, div,
    img, px, rgb,
};
use gpui_component::input::{InputEvent, Textarea, TextareaState};
use gpui_component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_component::text::TextView;
use std::sync::Arc;
use std::time::Instant;

const MAX_IMAGE_W: f32 = 400.;
const MAX_IMAGE_H: f32 = 300.;
const EMOJI: f32 = 20.;

/// A channel's list state, and the message ids it last held, so a render can tell an
/// appended page from a prepended one or a delete, and keep the reading position.
pub struct Timeline {
    state: Entity<MessageScrollerState>,
    ids: Vec<String>,
}

#[derive(Debug, PartialEq)]
enum Change {
    Same,
    Prepend(usize),
    Append(usize),
    Remove(usize),
    Reset,
}

/// How the store's messages moved from what the list last showed.
fn change<'a>(old: &[String], new: impl ExactSizeIterator<Item = &'a String> + Clone) -> Change {
    let n = new.len();
    if new.clone().eq(old.iter()) {
        Change::Same
    } else if old.is_empty() {
        Change::Reset
    } else if n > old.len() && new.clone().skip(n - old.len()).eq(old.iter()) {
        Change::Prepend(n - old.len())
    } else if n > old.len() && new.clone().take(old.len()).eq(old.iter()) {
        Change::Append(n - old.len())
    } else if n + 1 == old.len() {
        let at = new.clone().zip(old).take_while(|(a, b)| a == b).count();
        if new.skip(at).eq(old[at + 1..].iter()) { Change::Remove(at) } else { Change::Reset }
    } else {
        Change::Reset
    }
}

/// The message being edited in place, and its input.
pub struct Editing {
    pub id: String,
    input: Entity<TextareaState>,
    _sub: gpui::Subscription,
}

impl Stoat {
    /// The list state for `channel`, brought in line with the store. Row 0 is the "load
    /// older" row, so messages sit at 1.. and a prepended page splices in at 1.
    fn timeline(&mut self, channel: &str, cx: &mut Context<Self>) -> Entity<MessageScrollerState> {
        let msgs: &[Message] = self.session.store.messages.get(channel).map_or(&[], Vec::as_slice);
        let ids = msgs.iter().map(|m| &m.id);
        let tl = self.timelines.entry(channel.to_string()).or_insert_with(|| Timeline {
            state: cx.new(|cx| MessageScrollerState::new(msgs.len() + 1, cx)),
            ids: ids.clone().cloned().collect(),
        });
        let len = msgs.len();
        match change(&tl.ids, ids.clone()) {
            Change::Same => return tl.state.clone(),
            // The old first message may lose its header to the page above it, so it is
            // measured again.
            Change::Prepend(n) => tl.state.update(cx, |st, cx| {
                let top = st.logical_scroll_top();
                st.splice(1..1, n, cx);
                st.remeasure_items(n + 1..n + 2, cx);
                // Reading from the top, the anchor is the "load older" row, which stays
                // first, so the view would follow it up to the oldest page. Keep the message
                // that was under it on screen instead.
                if top.item_ix == 0 {
                    st.scroll_to_offset(gpui::ListOffset { item_ix: n + 1, offset_in_item: px(0.) }, cx);
                }
            }),
            Change::Append(n) => tl.state.update(cx, |st, cx| {
                st.append(n, cx);
            }),
            Change::Remove(at) => tl.state.update(cx, |st, cx| {
                st.splice(at + 1..at + 2, 0, cx);
                if at + 1 < len + 1 {
                    st.remeasure_items(at + 1..at + 2, cx);
                }
            }),
            // A first page, or a reload after reconnect: start over at the tail.
            Change::Reset => tl.state.update(cx, |st, cx| st.reset(len + 1, cx)),
        }
        tl.ids = ids.cloned().collect();
        tl.state.clone()
    }

    fn start_edit(&mut self, id: String, content: String, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(1, 10).submit_on_enter(true).default_value(content)
        });
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, _, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                this.commit_edit(cx);
            }
        });
        input.update(cx, |i, cx| i.focus(window, cx));
        self.editing = Some(Editing { id, input, _sub: sub });
        cx.notify();
    }

    /// Enter commits; an empty draft is a cancel, as Escape is.
    fn commit_edit(&mut self, cx: &mut Context<Self>) {
        let (Some(edit), Some(channel)) = (self.editing.take(), self.session.selected.clone()) else { return };
        let draft = edit.input.read(cx).value().trim().to_string();
        if !draft.is_empty() {
            self.session.send(Command::Edit { channel, message: edit.id, content: text::expand_shortcodes(&draft) });
        }
        cx.notify();
    }

    /// The one clock-driven redraw: wake when the oldest typing entry expires, so the
    /// line clears without an event arriving.
    fn schedule_typing_expiry(&mut self, deadline: Option<Instant>, cx: &mut Context<Self>) {
        if self.typing_wake.as_ref().map(|(d, _)| *d) == deadline {
            return;
        }
        self.typing_wake = deadline.map(|d| {
            let task: Task<()> = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(d.saturating_duration_since(Instant::now())).await;
                let _ = this.update(cx, |this, cx| {
                    this.typing_wake = None;
                    cx.notify();
                });
            });
            (d, task)
        });
    }
}

pub fn render(stoat: &mut Stoat, window: &mut Window, cx: &mut Context<Stoat>) -> impl IntoElement {
    let Some(channel) = stoat.session.selected.clone() else {
        let text = if stoat.session.store.ready { "Pick a channel." } else { "Loading…" };
        return div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(rgb(theme::OUTLINE))
            .child(text)
            .into_any_element();
    };
    let state = stoat.timeline(&channel, cx);
    let deadline = stoat.session.typing_deadline(&channel);
    stoat.schedule_typing_expiry(deadline, cx);

    let typing: Vec<String> =
        stoat.session.store.typing_in(&channel).iter().map(|u| stoat.session.author_label(&channel, u)).collect();
    let typing = match typing.len() {
        0 => String::new(),
        1 => format!("{} is typing…", typing[0]),
        n => format!("{n} people are typing…"),
    };

    let entity = cx.entity();
    let list_channel = channel.clone();
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(
            MessageScroller::new(ElementId::Name(format!("timeline-{channel}").into()), state, move |ix, window, cx| {
                row(&entity, &list_channel, ix, window, cx)
            })
            .jump_button(false)
            // The scroller pads every row for chat bubbles; Stoat rows carry their own spacing.
            .with_row_style(gpui::StyleRefinement::default().p_0())
            .with_list_style(gpui::StyleRefinement::default().pt(px(8.)).pb(px(8.)))
            .flex_1()
            .min_h_0(),
        )
        .child(
            div()
                .flex_none()
                .h(px(18.))
                .px(px(22.))
                .text_size(px(12.))
                .text_color(rgb(theme::OUTLINE))
                .child(typing),
        )
        .child(super::composer::render(stoat, &channel, window, cx))
        .into_any_element()
}

fn row(entity: &Entity<Stoat>, channel: &str, ix: usize, window: &mut Window, cx: &mut App) -> AnyElement {
    let stoat = entity.read(cx);
    let s = &stoat.session;
    let Some(msgs) = s.store.messages.get(channel) else { return div().into_any_element() };
    if ix == 0 {
        return load_older(entity, s, channel, window).into_any_element();
    }
    let Some(m) = msgs.get(ix - 1) else { return div().into_any_element() };
    let prev = (ix >= 2).then(|| &msgs[ix - 2]);
    let head = Session::starts_group(prev, m);
    let divider = Session::day_divider(prev.map(|p| p.id.as_str()), &m.id);
    let mine = s.store.me.as_deref() == Some(m.author.as_str());
    let hovered = stoat.row_hover.as_deref() == Some(m.id.as_str()) || stoat.bar_hover.as_deref() == Some(m.id.as_str());
    let editing = stoat.editing.as_ref().filter(|e| e.id == m.id).map(|e| e.input.clone());
    let id = m.id.clone();

    let gutter = div().w(px(62.)).flex_none().map(|d| {
        if head {
            d.pl(px(14.)).child(avatar(s.avatar_uri(channel, &m.author), px(36.), px(18.)))
        } else if hovered {
            // A continued message has no header, so the time goes in the empty gutter.
            d.pt(px(3.)).pr_2().flex().justify_end().text_size(px(10.)).text_color(rgb(theme::OUTLINE)).child(text::clock_time(&m.id))
        } else {
            d
        }
    });

    let mut content = div().flex_1().min_w_0().pr(px(15.)).flex().flex_col().gap_1();
    if head {
        content = content.child(
            div()
                .flex()
                .items_baseline()
                .gap_2()
                .child(div().text_size(px(14.)).font_weight(theme::MEDIUM).child(s.author_label(channel, &m.author)))
                .child(div().text_size(px(12.)).text_color(rgb(theme::OUTLINE)).child(text::format_time(&m.id)))
                .when(m.edited.is_some(), |d| d.child(div().text_size(px(12.)).text_color(rgb(theme::OUTLINE)).child("(edited)"))),
        );
    }
    content = match editing {
        Some(input) => content.child(
            div()
                .rounded(theme::RADIUS_MD)
                .bg(rgb(theme::SURFACE_CONTAINER_HIGH))
                .px_3()
                .py_2()
                .on_key_down(window.listener_for(entity, |this, ev: &gpui::KeyDownEvent, _, cx| {
                    if ev.keystroke.key == "escape" {
                        this.editing = None;
                        cx.notify();
                    }
                }))
                .child(Textarea::new(&input).appearance(false).text_size(px(14.)))
                .child(div().pt_1().text_size(px(11.)).text_color(rgb(theme::OUTLINE)).child("Enter to save · Escape to cancel")),
        ),
        None => content.children(body(s, entity, m, head, window)),
    };
    content = content.children(attachments(s, m, window, cx)).children(reactions(entity, s, m, window));

    let mut msg = div()
        .id(ElementId::Name(format!("msg-{id}").into()))
        .relative()
        .flex()
        .py(px(2.))
        .rounded(theme::RADIUS_MD)
        .when(head && prev.is_some(), |d| d.mt(px(12.)))
        .when(hovered, |d| d.bg(rgb(theme::SURFACE_CONTAINER)))
        .on_hover(window.listener_for(entity, {
            let id = id.clone();
            move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.row_hover = Some(id.clone());
                } else if this.row_hover.as_deref() == Some(id.as_str()) {
                    this.row_hover = None;
                }
                cx.notify();
            }
        }))
        .child(gutter)
        .child(content);
    if hovered && stoat.editing.is_none() {
        msg = msg.child(toolbar(entity, &id, mine, m.content.clone().unwrap_or_default(), window));
    }
    let menu_entity = entity.clone();
    let menu_id = id.clone();
    let menu_content = m.content.clone().unwrap_or_default();
    let msg = msg.context_menu(move |menu, _, _| {
        let (e, id) = (menu_entity.clone(), menu_id.clone());
        let mut menu = menu.min_w(px(200.)).item(
            PopupMenuItem::element(|_, _| menu_row(theme::icon(Icon::AddReaction, px(18.)), "React".into(), false))
                .on_click(move |_, _, cx| e.update(cx, |this, cx| this.open_react_picker(id.clone(), cx))),
        );
        if mine {
            let (e, id, content) = (menu_entity.clone(), menu_id.clone(), menu_content.clone());
            menu = menu.item(
                PopupMenuItem::element(|_, _| menu_row(theme::icon(Icon::Edit, px(18.)), "Edit message".into(), false))
                    .on_click(move |_, window, cx| {
                        e.update(cx, |this, cx| this.start_edit(id.clone(), content.clone(), window, cx));
                    }),
            );
            let (e, id) = (menu_entity.clone(), menu_id.clone());
            menu = menu.item(
                PopupMenuItem::element(|_, _| menu_row(theme::icon(Icon::Delete, px(18.)), "Delete message".into(), true))
                    .on_click(move |_, _, cx| delete(&e, &id, cx)),
            );
        }
        menu
    });

    div()
        .px_2()
        .children(divider.map(|label| {
            div()
                .mt(px(12.))
                .mb_1()
                .h(px(16.))
                .relative()
                .flex()
                .items_center()
                .child(div().absolute().left(px(13.)).right_0().h(px(1.)).bg(rgb(theme::OUTLINE_VARIANT)))
                .child(
                    div()
                        .relative()
                        .ml(px(13.))
                        .px(px(5.))
                        .rounded(theme::RADIUS_MD)
                        .bg(rgb(theme::SURFACE_CONTAINER_LOWEST))
                        .text_size(px(11.))
                        .font_weight(theme::SEMIBOLD)
                        .text_color(rgb(theme::OUTLINE))
                        .child(label),
                )
        }))
        .child(msg)
        .into_any_element()
}

fn load_older(entity: &Entity<Stoat>, s: &Session, channel: &str, window: &mut Window) -> impl IntoElement {
    let more = s.has_more.contains(channel);
    let busy = s.fetching.contains(channel);
    let channel = channel.to_string();
    div().py_3().flex().justify_center().map(|d| {
        if !more {
            return d;
        }
        d.child(
            super::pill_button("load-older", if busy { "Loading…" } else { "Load older messages" }, false)
                .when(busy, |b| b.opacity(0.6))
                .when(!busy, |b| {
                    b.on_click(window.listener_for(entity, move |this, _: &ClickEvent, _, cx| {
                        this.session.load_older(&channel);
                        cx.notify();
                    }))
                }),
        )
    })
}

/// The text of a message. Markdown, unless it carries emoji: those draw as a wrapping
/// run of words and emoji images at text size, which markdown cannot do inline.
fn body(s: &Session, entity: &Entity<Stoat>, m: &Message, head: bool, window: &mut Window) -> Option<AnyElement> {
    let content = m.content.as_deref().filter(|c| !c.is_empty())?;
    let edited = (!head && m.edited.is_some())
        .then(|| div().text_size(px(12.)).text_color(rgb(theme::OUTLINE)).child("(edited)"));
    if !text::has_emoji(content) {
        let md = TextView::markdown(ElementId::Name(format!("md-{}", m.id).into()), s.to_markdown(content))
            .selectable(true)
            .text_size(px(14.))
            .line_height(px(21.))
            .w_full();
        return Some(div().w_full().min_w_0().child(md).children(edited).into_any_element());
    }
    let mut run = div().flex().flex_wrap().items_center().gap_x(px(4.)).text_size(px(14.)).line_height(px(21.));
    for (i, seg) in text::split_emoji(content).into_iter().enumerate() {
        match seg {
            Segment::Unicode(cluster) => {
                run = run.child(emoji_img(ElementId::Name(format!("{}-e{i}", m.id).into()), cluster, EMOJI))
            }
            Segment::Custom(id) => run = run.child(img(s.emoji_url(id)).size(px(EMOJI)).flex_none()),
            Segment::Text(t) => {
                // Each new line in the text: a full-width spacer wraps the run there.
                let words = t.split('\n').enumerate().flat_map(|(n, line)| (n > 0).then_some(None).into_iter().chain(line.split_whitespace().map(Some)));
                for word in words {
                    let Some(word) = word else {
                        run = run.child(div().w_full().h_0());
                        continue;
                    };
                    if word.starts_with("http://") || word.starts_with("https://") {
                        let url = word.to_string();
                        run = run.child(
                            div()
                                .id(ElementId::Name(format!("{}-{word}", m.id).into()))
                                .text_color(rgb(theme::PRIMARY))
                                .cursor_pointer()
                                .child(word.to_string())
                                .on_click(window.listener_for(entity, move |_, _: &ClickEvent, _, cx| cx.open_url(&url))),
                        );
                    } else {
                        run = run.child(word.to_string());
                    }
                }
            }
        }
    }
    Some(run.children(edited).into_any_element())
}

/// A standard emoji: Fluent 3D from Stoat's CDN, as the web client draws it, with the
/// bundled Twemoji while it loads or if it cannot. GPUI keeps an image's loading state
/// only for elements with an id, so each caller names its own.
pub fn emoji_img(id: ElementId, cluster: &str, size: f32) -> impl IntoElement + use<> {
    let fallback = text::twemoji(cluster).map(|png| Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, png.to_vec())));
    let local = fallback.clone();
    let draw = move |image: Option<Arc<gpui::Image>>| {
        move || match &image {
            Some(i) => img(i.clone()).size(px(size)).into_any_element(),
            None => div().size(px(size)).into_any_element(),
        }
    };
    img(text::fluent_url(cluster))
        .id(id)
        .size(px(size))
        .flex_none()
        .with_loading(draw(local))
        .with_fallback(draw(fallback))
}

/// Images reserve their box from the metadata before they load, so rows below do not
/// jump; files are links with their size; embeds show their caption over the image.
fn attachments(s: &Session, m: &Message, window: &mut Window, cx: &App) -> Vec<AnyElement> {
    let _ = (window, cx);
    let mut out = Vec::new();
    for a in &m.attachments {
        let uri = s.autumn(a);
        match a.metadata {
            Metadata::Image { width, height, .. } => out.push(picture(uri, width, height)),
            _ => {
                let label = format!("{}  ({})", a.filename, text::human_size(a.size));
                out.push(
                    div()
                        .id(ElementId::Name(format!("file-{}", a.id).into()))
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(14.))
                        .text_color(rgb(theme::PRIMARY))
                        .cursor_pointer()
                        .child(theme::icon(Icon::Description, px(20.)))
                        .child(label)
                        .on_click(move |_, _, cx| cx.open_url(&uri))
                        .into_any_element(),
                );
            }
        }
    }
    for (url, w, h, caption) in m.embeds.iter().filter_map(text::embed_preview) {
        if let Some(caption) = caption {
            out.push(div().text_size(px(12.)).text_color(rgb(theme::OUTLINE)).child(caption).into_any_element());
        }
        out.push(picture(s.proxy(&url), w, h));
    }
    out
}

fn picture(uri: String, w: u32, h: u32) -> AnyElement {
    // Scaled into the cap, never up, and narrower still when the column is (a small
    // window, or the member list open): the box keeps the metadata's shape. The picture
    // sits on an absolute layer so its own pixels cannot reshape the box. The list measures
    // rows before max-width applies, so a narrowed row keeps a little space under it.
    let scale = (MAX_IMAGE_W / w.max(1) as f32).min(MAX_IMAGE_H / h.max(1) as f32).min(1.);
    let ratio = w.max(1) as f32 / h.max(1) as f32;
    div().relative().flex_none().w(px(w as f32 * scale)).max_w_full().aspect_ratio(ratio).child(
    img(uri)
        .absolute()
        .inset_0()
        .size_full()
        .with_fallback(move || {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(theme::SURFACE_CONTAINER))
                .text_color(rgb(theme::OUTLINE))
                .child(theme::icon(Icon::BrokenImage, px(24.)))
                .into_any_element()
        }),
    )
    .into_any_element()
}

fn reactions(entity: &Entity<Stoat>, s: &Session, m: &Message, window: &mut Window) -> Option<AnyElement> {
    if m.reactions.is_empty() {
        return None;
    }
    let me = s.store.me.as_deref();
    let chips = m.reactions.iter().map(|(emoji, users)| {
        let mine = me.is_some_and(|me| users.iter().any(|u| u == me));
        let face = if text::is_emoji_id(emoji) {
            img(s.emoji_url(emoji)).size(px(17.)).flex_none().into_any_element()
        } else {
            emoji_img(ElementId::Name(format!("rface-{}-{emoji}", m.id).into()), emoji, 17.).into_any_element()
        };
        let (id, key) = (m.id.clone(), emoji.clone());
        div()
            .id(ElementId::Name(format!("react-{}-{emoji}", m.id).into()))
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .rounded(theme::RADIUS_MD)
            .bg(rgb(theme::SECONDARY_CONTAINER))
            .text_color(rgb(theme::ON_SECONDARY_CONTAINER))
            .text_size(px(14.))
            .font_weight(theme::SEMIBOLD)
            .border_1()
            .border_color(if mine { rgb(theme::PRIMARY) } else { rgb(theme::SECONDARY_CONTAINER) })
            .cursor_pointer()
            .child(face)
            .child(users.len().to_string())
            .on_click(window.listener_for(entity, move |this, _: &ClickEvent, _, cx| {
                if let Some(channel) = this.session.selected.clone() {
                    this.session.send(Command::React { channel, message: id.clone(), emoji: key.clone(), add: !mine });
                }
                cx.notify();
            }))
    });
    Some(div().flex().flex_wrap().gap_1().children(chips).into_any_element())
}

/// The floating bar over a hovered message: quick reactions, then edit and delete on
/// your own. It sits 18 px above the row's top edge, as in the web client; its own hover
/// keeps it up while the pointer crosses from the row onto it.
fn toolbar(entity: &Entity<Stoat>, id: &str, mine: bool, content: String, window: &mut Window) -> impl IntoElement {
    let button = |key: String| {
        div()
            .id(ElementId::Name(key.into()))
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme::RADIUS_XS)
            .cursor_pointer()
            .hover(|s| s.bg(theme::hover_layer()))
    };
    let mut bar = div()
        .id(ElementId::Name(format!("bar-{id}").into()))
        .absolute()
        .top(px(-18.))
        .right(px(16.))
        .flex()
        .p(px(4.))
        .rounded(theme::RADIUS_XS)
        .bg(rgb(theme::SECONDARY_CONTAINER))
        .on_hover(window.listener_for(entity, {
            let id = id.to_string();
            move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.bar_hover = Some(id.clone());
                } else if this.bar_hover.as_deref() == Some(id.as_str()) {
                    this.bar_hover = None;
                }
                cx.notify();
            }
        }));
    let react_id = id.to_string();
    bar = bar.child(
        button(format!("r-{id}"))
            .child(theme::icon(Icon::AddReaction, px(20.)))
            .on_click(window.listener_for(entity, move |this, _: &ClickEvent, _, cx| this.open_react_picker(react_id.clone(), cx))),
    );
    if mine {
        let (edit_id, del_id) = (id.to_string(), id.to_string());
        bar = bar
            .child(
                button(format!("e-{id}"))
                    .child(theme::icon(Icon::Edit, px(20.)))
                    .on_click(window.listener_for(entity, move |this, _: &ClickEvent, window, cx| {
                        this.start_edit(edit_id.clone(), content.clone(), window, cx)
                    })),
            )
            .child(
                button(format!("d-{id}"))
                    .child(theme::icon(Icon::Delete, px(20.)))
                    .on_click(window.listener_for(entity, move |this, _: &ClickEvent, _, cx| {
                        if let Some(channel) = this.session.selected.clone() {
                            this.session.send(Command::Delete { channel, message: del_id.clone() });
                        }
                        cx.notify();
                    })),
            );
    }
    bar
}

fn menu_row(icon: impl IntoElement, label: String, destructive: bool) -> impl IntoElement {
    div()
        .py(px(7.))
        .flex()
        .items_center()
        .gap_3()
        .text_size(px(14.))
        .text_color(rgb(if destructive { theme::ERROR } else { theme::ON_SURFACE }))
        .child(icon)
        .child(SharedString::from(label))
}

fn delete(entity: &Entity<Stoat>, id: &str, cx: &mut App) {
    entity.update(cx, |this, _| {
        if let Some(channel) = this.session.selected.clone() {
            this.session.send(Command::Delete { channel, message: id.to_string() });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{Change, change};

    fn ids(s: &str) -> Vec<String> {
        s.chars().map(String::from).collect()
    }

    #[test]
    fn change_tells_pages_from_deletes() {
        let old = ids("cde");
        let new = |s: &str| ids(s);
        assert_eq!(change(&old, new("cde").iter()), Change::Same);
        assert_eq!(change(&old, new("abcde").iter()), Change::Prepend(2));
        assert_eq!(change(&old, new("cdef").iter()), Change::Append(1));
        assert_eq!(change(&old, new("ce").iter()), Change::Remove(1));
        assert_eq!(change(&old, new("xyz").iter()), Change::Reset);
        assert_eq!(change(&[], new("ab").iter()), Change::Reset);
    }
}
