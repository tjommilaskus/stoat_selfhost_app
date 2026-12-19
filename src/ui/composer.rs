//! The composer strip under the message list, the files staged for the next message, and
//! the emoji and GIF picker that opens above it.

use super::{Stoat, avatar, icon_button};
use crate::models::EmojiParent;
use crate::net::Command;
use crate::text::UNICODE_EMOJI;
use crate::theme::{self, Icon};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, BoxShadow, ClickEvent, Context, ElementId, Focusable as _, InteractiveElement, IntoElement, ParentElement,
    PathPromptOptions, SharedString, StatefulInteractiveElement, Styled, StyledImage as _, Window, div, hsla, img,
    point, px, rgb,
};
use gpui_component::input::{Input, Textarea};

#[derive(Clone, Copy, PartialEq)]
pub enum Picker {
    Gifs,
    Emoji,
}

impl Stoat {
    pub(super) fn send_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).value().to_string();
        if self.session.submit(&text) {
            self.composer.update(cx, |c, cx| c.set_value("", window, cx));
        }
        cx.notify();
    }

    /// The platform's own open panel (the XDG portal on Linux); the paths come back to
    /// this view when it closes.
    fn pick_files(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: None });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                let _ = this.update(cx, |this, cx| {
                    this.session.pending.extend(paths);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn toggle_picker(&mut self, tab: Picker, cx: &mut Context<Self>) {
        self.picker = if self.picker == Some(tab) && self.react_to.is_none() { None } else { Some(tab) };
        self.react_to = None;
        self.open_tab(cx);
    }

    /// The web's react button: the emoji picker, aimed at one message.
    pub(super) fn open_react_picker(&mut self, message: String, cx: &mut Context<Self>) {
        self.react_to = Some(message);
        self.picker = Some(Picker::Emoji);
        cx.notify();
    }

    fn open_tab(&mut self, cx: &mut Context<Self>) {
        // A blank query lands on trending, so the grid is never empty on open.
        if self.picker == Some(Picker::Gifs) && self.session.gif_results.is_empty() {
            self.session.send(Command::SearchGifs { query: String::new() });
        }
        cx.notify();
    }

    pub(super) fn search_gifs(&mut self, cx: &mut Context<Self>) {
        let query = self.gif_query.read(cx).value().to_string();
        self.session.send(Command::SearchGifs { query });
    }
}

pub fn render(stoat: &mut Stoat, channel: &str, window: &mut Window, cx: &mut Context<Stoat>) -> impl IntoElement {
    let s = &stoat.session;
    let label = s.store.channels.get(channel).map(|c| s.store.channel_label(c)).unwrap_or_default();
    let placeholder: SharedString = format!("Message {label}").into();
    if stoat.composer_placeholder != placeholder {
        stoat.composer_placeholder = placeholder.clone();
        stoat.composer.update(cx, |c, cx| c.set_placeholder(placeholder, window, cx));
    }

    let chips = s.pending.iter().enumerate().map(|(i, path)| {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        div()
            .id(ElementId::NamedInteger("pending".into(), i as u64))
            .flex()
            .items_center()
            .gap_1()
            .h(px(32.))
            .pl_3()
            .pr_1()
            .rounded(theme::RADIUS_SM)
            .bg(rgb(theme::SECONDARY_CONTAINER))
            .text_color(rgb(theme::ON_SECONDARY_CONTAINER))
            .text_size(px(13.))
            .child(theme::icon(Icon::Description, px(18.)))
            .child(div().max_w(px(220.)).truncate().child(name))
            .child(
                div()
                    .id(ElementId::NamedInteger("unstage".into(), i as u64))
                    .size(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::hover_layer()))
                    .child(theme::icon(Icon::Close, px(16.)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if i < this.session.pending.len() {
                            this.session.pending.remove(i);
                        }
                        cx.notify();
                    })),
            )
    });
    let chips: Vec<_> = chips.collect();

    // A toggle takes the press before the open picker sees it as a click outside, so
    // pressing the open tab's button closes it rather than closing and reopening.
    let toggle = |id: &'static str, face: AnyElement, tab: Picker, cx: &mut Context<Stoat>| {
        div()
            .id(id)
            .flex_none()
            .size(px(40.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .text_color(rgb(theme::ON_SURFACE_VARIANT))
            .hover(|s| s.bg(theme::hover_layer()))
            .child(face)
            .capture_any_mouse_down(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.toggle_picker(tab, cx);
            }))
    };
    let gif_face = theme::icon(Icon::Gif, px(24.)).into_any_element();
    let emoji_face = div().text_size(px(14.)).font_weight(theme::MEDIUM).child(":-)").into_any_element();

    let input_box = div()
        .flex_1()
        .min_w_0()
        .relative()
        .flex()
        .items_center()
        .min_h(px(48.))
        .px_2()
        .py_1()
        .bg(rgb(theme::SURFACE_CONTAINER_HIGH))
        .rounded_tl(px(28.))
        .rounded_bl(px(28.))
        .rounded_tr(theme::RADIUS_MD)
        .rounded_br(theme::RADIUS_MD)
        .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
            if ev.keystroke.key == "escape" && this.picker.is_some() {
                this.picker = None;
                this.react_to = None;
                cx.stop_propagation();
                cx.notify();
            }
        }))
        .child(
            icon_button("attach", Icon::Add, 40.)
                .text_color(rgb(theme::ON_SURFACE_VARIANT))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.pick_files(cx))),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .px_2()
                .child(Textarea::new(&stoat.composer).appearance(false).text_size(px(14.))),
        )
        .child(toggle("gif-toggle", gif_face, Picker::Gifs, cx))
        .child(toggle("emoji-toggle", emoji_face, Picker::Emoji, cx))
        .when_some(stoat.picker, |d, tab| d.child(popover(stoat, tab, window, cx)));

    let send = div()
        .id("send")
        .flex_none()
        .size(px(48.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_tl(theme::RADIUS_MD)
        .rounded_bl(theme::RADIUS_MD)
        .rounded_tr(px(28.))
        .rounded_br(px(28.))
        .bg(theme::hover_layer().opacity(1.25))
        .text_color(rgb(theme::ON_SECONDARY_CONTAINER))
        .cursor_pointer()
        .hover(|s| s.bg(theme::hover_layer().opacity(2.)))
        .child(theme::icon(Icon::Send, px(24.)))
        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.send_composer(window, cx)));

    div()
        .flex_none()
        .flex()
        .flex_col()
        .gap_2()
        .px_2()
        .pb_2()
        .when(!stoat.session.pending.is_empty(), |d| d.child(div().flex().flex_wrap().gap_2().children(chips)))
        .child(div().flex().items_end().gap_2().child(input_box).child(send))
}

/// One popover for both pickers, above the composer's right end, as in the web client.
fn popover(stoat: &Stoat, tab: Picker, window: &mut Window, cx: &mut Context<Stoat>) -> impl IntoElement {
    let tab_button = |id: &'static str, label: &'static str, which: Picker, left: bool| {
        let on = tab == which;
        let (outer, inner) = (px(48.), theme::RADIUS_MD);
        div()
            .id(id)
            .h(px(40.))
            .px_4()
            .flex()
            .items_center()
            .text_size(px(14.))
            .font_weight(theme::MEDIUM)
            .cursor_pointer()
            .map(|d| {
                if on {
                    d.rounded(outer).bg(rgb(theme::PRIMARY)).text_color(rgb(theme::ON_PRIMARY))
                } else {
                    let d = d.bg(rgb(theme::SECONDARY_CONTAINER)).text_color(rgb(theme::ON_SECONDARY_CONTAINER));
                    if left {
                        d.rounded_tl(outer).rounded_bl(outer).rounded_tr(inner).rounded_br(inner)
                    } else {
                        d.rounded_tl(inner).rounded_bl(inner).rounded_tr(outer).rounded_br(outer)
                    }
                }
            })
            .child(label)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.picker = Some(which);
                this.open_tab(cx);
            }))
    };

    div()
        .id("picker")
        .absolute()
        .bottom(gpui::relative(1.))
        .right(px(8.))
        .mb(px(2.))
        .w(px(400.))
        // Never wider than the input box: with the member list open, or in a small window,
        // the card is narrower than 400 and would cut the picker off on the left.
        .max_w_full()
        .h(px(400.))
        .flex()
        .flex_col()
        .py_2()
        .rounded(theme::RADIUS_LG)
        .bg(rgb(theme::SURFACE_CONTAINER))
        .shadow(vec![BoxShadow {
            color: hsla(0., 0., 0., 1.),
            offset: point(px(0.), px(0.)),
            blur_radius: px(3.),
            spread_radius: px(0.),
            inset: false,
        }])
        .occlude()
        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
            this.picker = None;
            this.react_to = None;
            cx.notify();
        }))
        // Reacting takes an emoji only, so the tabs go.
        .when(stoat.react_to.is_none(), |d| {
            d.child(
                div()
                    .flex_none()
                    .flex()
                    .justify_center()
                    .gap_2()
                    .pb_2()
                    .child(tab_button("tab-gifs", "GIFs", Picker::Gifs, true))
                    .child(tab_button("tab-emoji", "Emoji", Picker::Emoji, false)),
            )
        })
        .child(match tab {
            Picker::Gifs => gif_tab(stoat, window, cx).into_any_element(),
            Picker::Emoji => emoji_tab(stoat, cx).into_any_element(),
        })
}

fn emoji_tab(stoat: &Stoat, cx: &mut Context<Stoat>) -> impl IntoElement {
    let s = &stoat.session;
    // `insert` goes into the draft; `key` is what a reaction is stored under (a custom
    // emoji's id, or the character itself).
    let cell = |id: ElementId, face: AnyElement, insert: String, key: String, name: String, source: String, cx: &mut Context<Stoat>| {
        div()
            .id(id)
            .size(px(40.))
            .p_1()
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme::RADIUS_SM)
            .cursor_pointer()
            .hover(|s| s.bg(theme::hover_layer()))
            .child(face)
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.picker_hover = Some((name.clone(), source.clone()));
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| match this.react_to.take() {
                Some(message) => {
                    if let Some(channel) = this.session.selected.clone() {
                        this.session.send(Command::React { channel, message, emoji: key.clone(), add: true });
                    }
                    this.picker = None;
                    cx.notify();
                }
                None => this.composer.update(cx, |c, cx| c.insert(insert.clone(), window, cx)),
            }))
    };
    let grid = || div().flex().flex_wrap().w_full();
    let heading = |icon: Option<AnyElement>, name: String| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .py_2()
            .text_size(px(16.))
            .children(icon)
            .child(name)
    };

    // The instance's emoji, a section per server, sorted by name as 0.0.3 did.
    let mut servers: Vec<(&str, Vec<(&str, &str)>)> = Vec::new();
    for e in s.store.emojis.values() {
        let EmojiParent::Server { id } = &e.parent else { continue };
        match servers.iter_mut().find(|(sid, _)| sid == id) {
            Some((_, list)) => list.push((&e.id, &e.name)),
            None => servers.push((id, vec![(&e.id, &e.name)])),
        }
    }
    let name_of = |sid: &str| s.store.servers.get(sid).map(|sv| sv.name.clone()).unwrap_or_default();
    servers.sort_by_key(|(sid, _)| name_of(sid));
    let mut body = div().id("emoji-scroll").flex_1().min_h_0().overflow_y_scroll().px(px(20.));
    for (sid, mut list) in servers {
        list.sort_by_key(|(_, name)| *name);
        let server = s.store.servers.get(sid);
        let icon = server.and_then(|sv| sv.icon.as_ref()).map(|f| avatar(s.autumn(f), px(24.), px(12.)).into_any_element());
        let source = format!("from {}", name_of(sid));
        let cells = list.into_iter().map(|(id, name)| {
            let face = img(s.emoji_url(id)).size(px(32.)).object_fit(gpui::ObjectFit::Contain).into_any_element();
            cell(ElementId::Name(format!("emoji-{id}").into()), face, format!(":{id}:"), id.to_string(), format!(":{name}:"), source.clone(), cx)
        });
        body = body.child(heading(icon, name_of(sid))).child(grid().children(cells.collect::<Vec<_>>()));
    }
    let defaults = UNICODE_EMOJI.iter().map(|(emoji, code)| {
        let face = crate::ui::chat::emoji_img(ElementId::Name(format!("pface-{code}").into()), emoji, 32.).into_any_element();
        cell(ElementId::Name(format!("emoji-{code}").into()), face, code.to_string(), emoji.to_string(), code.to_string(), "Default".into(), cx)
    });
    body = body.child(heading(None, "Default".into())).child(grid().children(defaults.collect::<Vec<_>>()));

    let footer = stoat.picker_hover.clone().map(|(name, source)| {
        div()
            .flex_none()
            .h(px(44.))
            .px(px(20.))
            .flex()
            .flex_col()
            .justify_center()
            .border_t_1()
            .border_color(rgb(theme::OUTLINE_VARIANT))
            .child(div().text_size(px(14.)).font_weight(theme::SEMIBOLD).child(name))
            .child(div().text_size(px(12.)).text_color(rgb(theme::OUTLINE)).child(source))
    });
    div().flex_1().min_h_0().flex().flex_col().child(body).children(footer)
}

fn gif_tab(stoat: &Stoat, window: &mut Window, cx: &mut Context<Stoat>) -> impl IntoElement {
    let s = &stoat.session;
    let focused = stoat.gif_query.read(cx).focus_handle(cx).contains_focused(window, cx);
    let field = div()
        .flex_none()
        .mx_2()
        .h(px(56.))
        .px_4()
        .flex()
        .items_center()
        .rounded(theme::RADIUS_XS)
        .border(px(if focused { 2. } else { 1. }))
        .border_color(rgb(if focused { theme::PRIMARY } else { theme::OUTLINE }))
        .child(Input::new(&stoat.gif_query).appearance(false).text_size(px(16.)));
    let tiles = s.gif_results.iter().enumerate().filter_map(|(i, gif)| {
        // Skip results with no drawable still rather than showing a hole.
        let thumb = gif.thumbnail()?;
        let url = gif.url.clone();
        // Half the row each, so two columns at any picker width, as on the web.
        Some(div().w(gpui::relative(0.5)).p(px(2.)).child(
            div()
                .id(ElementId::NamedInteger("gif".into(), i as u64))
                .h(px(119.))
                .rounded(theme::RADIUS_MD)
                .overflow_hidden()
                .bg(rgb(theme::SURFACE_CONTAINER_HIGHEST))
                .cursor_pointer()
                // GPUI clips children to a rectangle, not to rounded corners, so the
                // picture carries its own radius too.
                .child(img(thumb.url.clone()).size_full().rounded(theme::RADIUS_MD).object_fit(gpui::ObjectFit::Cover))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(channel) = this.session.selected.clone() {
                        this.session.send(Command::Send { channel, content: url.clone() });
                    }
                    this.picker = None;
                    cx.notify();
                })),
        ))
    });
    let tiles: Vec<_> = tiles.collect();
    let grid = if tiles.is_empty() {
        div()
            .p_4()
            .text_size(px(13.))
            .text_color(rgb(theme::OUTLINE))
            .child("Search, or leave it blank for trending.")
            .into_any_element()
    } else {
        div().flex().flex_wrap().children(tiles).into_any_element()
    };
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .gap_2()
        .child(field)
        .child(div().id("gif-scroll").flex_1().min_h_0().overflow_y_scroll().px_2().child(grid))
}
