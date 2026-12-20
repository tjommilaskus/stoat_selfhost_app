//! The GPUI front end. [`Stoat`] is the root view: it owns the [`Session`], pumps
//! [`net::Update`]s into it, and lays out the panels.

mod chat;
mod composer;
mod friends;
mod members;
mod login;
mod rail;
mod settings;
mod sidebar;

use crate::config::Settings;
use crate::net;
use crate::session::Session;
use crate::theme::{self, Icon};
use gpui::{
    AnyElement, AppContext as _, Context, Focusable as _, Div, Entity, FocusHandle, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Task, Window, div, px, rgb,
};
use gpui::StyledImage as _;
use gpui_component::input::{Input, InputEvent, InputState};

pub struct Stoat {
    pub session: Session,
    email: Entity<InputState>,
    password: Entity<InputState>,
    /// The URL settings overlay, while it is open.
    settings: Option<settings::Form>,
    /// The friends page and its tab, while it is open (home only).
    friends: Option<friends::Tab>,
    adding_friend: bool,
    friend_input: Entity<InputState>,
    timelines: std::collections::HashMap<String, chat::Timeline>,
    editing: Option<chat::Editing>,
    /// The message under the pointer, and the one whose toolbar is: tracked apart so
    /// crossing from the row onto its toolbar keeps both up.
    row_hover: Option<String>,
    bar_hover: Option<String>,
    typing_wake: Option<(std::time::Instant, Task<()>)>,
    composer: Entity<gpui_component::input::TextareaState>,
    picker: Option<composer::Picker>,
    /// While set, the emoji picker reacts to this message instead of typing into the draft.
    react_to: Option<String>,
    gif_query: Entity<InputState>,
    /// The emoji under the pointer in the picker, for its footer: `:name:` and source.
    picker_hover: Option<(String, String)>,
    composer_placeholder: SharedString,
    /// The member column, on by default as on the web; the header's people button flips it.
    show_members: bool,
    _subs: Vec<Subscription>,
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

        let email = cx.new(|cx| InputState::new(window, cx).placeholder("Email"));
        let password = cx.new(|cx| InputState::new(window, cx).placeholder("Password").masked(true));
        let submit = |this: &mut Self, _: &Entity<InputState>, ev: &InputEvent, window: &mut Window, cx: &mut Context<Self>| {
            if let InputEvent::PressEnter { .. } = ev {
                this.submit_login(window, cx);
            }
        };
        let friend_input = cx.new(|cx| InputState::new(window, cx).placeholder("username#0000"));
        let composer = cx.new(|cx| {
            gpui_component::input::TextareaState::new(window, cx).auto_grow(1, 10).submit_on_enter(true)
        });
        let gif_query = cx.new(|cx| InputState::new(window, cx).placeholder("Search for GIFs..."));
        let subs = vec![
            cx.subscribe_in(&email, window, submit),
            cx.subscribe_in(&password, window, submit),
            cx.subscribe_in(&friend_input, window, |this, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.add_friend(window, cx);
                }
            }),
            // Enter sends; Shift+Enter has already put a newline in.
            cx.subscribe_in(&composer, window, |this, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { shift: false, .. } = ev {
                    this.send_composer(window, cx);
                }
            }),
            cx.subscribe_in(&gif_query, window, |this, _, ev: &InputEvent, _, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.search_gifs(cx);
                }
            }),
        ];

        Self {
            session,
            email,
            password,
            settings: None,
            friends: None,
            adding_friend: false,
            friend_input,
            timelines: Default::default(),
            editing: None,
            row_hover: None,
            bar_hover: None,
            typing_wake: None,
            composer,
            picker: None,
            react_to: None,
            gif_query,
            picker_hover: None,
            composer_placeholder: SharedString::default(),
            show_members: true,
            _subs: subs,
            _pump: pump,
        }
    }

    fn submit_login(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let email = self.email.read(cx).value();
        let password = self.password.read(cx).value();
        if self.session.login(email.trim(), &password) {
            self.password.update(cx, |p, cx| p.set_value("", window, cx));
            cx.notify();
        }
    }

    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings = Some(settings::Form::new(&self.session.settings, window, cx));
        cx.notify();
    }

    fn error_banner(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let err = self.session.error.clone()?;
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .flex()
                .items_center()
                .gap_2()
                .px_4()
                .py_2()
                .bg(rgb(theme::ERROR_CONTAINER))
                .text_color(rgb(theme::ON_ERROR_CONTAINER))
                .text_size(px(14.))
                .child(div().flex_1().child(err))
                .child(icon_button("dismiss-error", Icon::Close, 32.).on_click(cx.listener(|this, _, _, cx| {
                    this.session.error = None;
                    cx.notify();
                }))),
        )
    }
}

impl Stoat {
    /// Signed in: rail, then one rounded surface holding the sidebar, the content column
    /// (header over the message card) and the member list.
    fn shell(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let card: AnyElement = if self.friends_page_open() {
            friends::render(self, window, cx).into_any_element()
        } else {
            chat::render(self, window, cx).into_any_element()
        };
        let members = self.member_server(window).map(|server| members::render(self, &server, window, cx).into_any_element());
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .bg(rgb(theme::SURFACE_CONTAINER_HIGH))
            .child(rail::render(self, window, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .bg(rgb(theme::SURFACE_CONTAINER_LOW))
                    .rounded_l(theme::RADIUS_LG)
                    .child(sidebar::render(self, window, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(self.header(window, cx))
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .flex()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .m(px(8.))
                                            .rounded(theme::RADIUS_XL)
                                            .bg(rgb(theme::SURFACE_CONTAINER_LOWEST))
                                            .overflow_hidden()
                                            .child(card),
                                    )
                                    .children(members),
                            ),
                    ),
            )
    }
}

impl Stoat {
    fn friends_page_open(&self) -> bool {
        self.friends.is_some() && self.session.selected.is_none() && self.session.rail_server.is_none()
    }

    /// The title bar over the card: an icon for the kind of view and its name.
    fn header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = &self.session;
        let channel = s.selected.as_ref().and_then(|c| s.store.channels.get(c));
        let (icon, title) = match channel {
            Some(c) if c.kind == crate::models::ChannelKind::DirectMessage => (Icon::AlternateEmail, s.store.channel_label(c)),
            Some(c) if c.kind == crate::models::ChannelKind::SavedMessages => (Icon::StickyNote, s.store.channel_label(c)),
            Some(c) if c.kind == crate::models::ChannelKind::Group => (Icon::Group, s.store.channel_label(c)),
            Some(c) => (if c.has_voice() { Icon::Headphones } else { Icon::Tag }, s.store.channel_label(c)),
            None if self.friends_page_open() => (Icon::Group, "Friends".into()),
            None => (Icon::Home, "Home".into()),
        };
        // The people button only where a member list can show: a server channel, in a
        // window wide enough for the column.
        let on_server = channel.is_some_and(|c| c.server.is_some()) && members::fits(window.viewport_size().width.into());
        let dm_presence = channel
            .filter(|c| c.kind == crate::models::ChannelKind::DirectMessage)
            .and_then(|c| c.recipients.iter().find(|id| Some(id.as_str()) != s.store.me.as_deref()))
            .and_then(|id| s.store.users.get(id))
            .map(|u| u.presence());
        div()
            .flex_none()
            .h(px(48.))
            .mt(px(8.))
            .px_4()
            .flex()
            .items_center()
            .gap_2()
            .child(theme::icon(icon, px(24.)))
            .child(div().truncate().text_size(px(16.)).font_weight(gpui::FontWeight(550.)).child(title))
            // A DM's title carries the other person's presence, as on the web.
            .children(dm_presence.map(|p| div().flex_none().size(px(8.)).rounded_full().bg(rgb(theme::presence_colour(p)))))
            // The web client shows nothing while connected; 0.0.3 always showed the gateway
            // state, so it stays, but only when it is news.
            .child(div().flex_1())
            .when(s.status != "connected", |d| {
                d.child(div().flex_none().text_size(px(12.)).text_color(rgb(theme::OUTLINE)).child(s.status.clone()))
            })
            .when(on_server, |d| {
                d.child(
                    icon_button("members-toggle", Icon::Group, 40.)
                        .text_color(rgb(theme::ON_SURFACE_VARIANT))
                        .on_click(cx.listener(|this, _: &gpui::ClickEvent, _, cx| {
                            this.show_members = !this.show_members;
                            cx.notify();
                        })),
                )
            })
    }
}

/// A remote image in a fixed box. While it loads, or if it fails (a 404 avatar, a
/// dead proxy), the box keeps its size and shows a neutral fill instead.
pub fn avatar(uri: String, size: gpui::Pixels, radius: gpui::Pixels) -> impl IntoElement {
    let placeholder = move || {
        div()
            .size(size)
            .rounded(radius)
            .bg(rgb(theme::SURFACE_CONTAINER_HIGHEST))
            .into_any_element()
    };
    gpui::img(uri)
        .flex_none()
        .size(size)
        .rounded(radius)
        .object_fit(gpui::ObjectFit::Cover)
        .with_loading(placeholder)
        .with_fallback(placeholder)
}

impl Render for Stoat {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body: AnyElement = if self.session.logged_in {
            self.shell(window, cx).into_any_element()
        } else {
            login::render(self, window, cx).into_any_element()
        };
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(rgb(theme::SURFACE))
            .text_color(rgb(theme::ON_SURFACE))
            .font_family("Inter")
            .text_size(px(14.))
            // Files dropped anywhere on the window stage for the next message.
            .on_drop(cx.listener(|this, paths: &gpui::ExternalPaths, _, cx| {
                this.session.pending.extend(paths.paths().iter().cloned());
                cx.notify();
            }))
            .child(body)
            .children(self.settings.is_some().then(|| settings::render(self, window, cx)))
            // Last, so it stays above the settings overlay.
            .children(self.error_banner(cx))
    }
}

/// A round, borderless icon button with the hover state layer, as the web client draws
/// its header and toolbar buttons.
pub fn icon_button(id: &'static str, name: Icon, size: f32) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .size(px(size))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.bg(theme::hover_layer()))
        .child(theme::icon(name, px(24.)))
}

/// A Material filled text field: a tinted box with an indicator line along the bottom
/// that thickens and turns primary while focused. With `label`, the label sits small
/// above the value; without one, the input's placeholder does the job.
pub fn filled_field(
    state: &Entity<InputState>,
    label: Option<&'static str>,
    suffix: Option<AnyElement>,
    window: &Window,
    cx: &gpui::App,
) -> Div {
    let focus: FocusHandle = state.read(cx).focus_handle(cx);
    let focused = focus.contains_focused(window, cx);
    div()
        .w_full()
        .h(px(56.))
        .flex()
        .items_center()
        .gap_2()
        .px_4()
        .bg(rgb(theme::SURFACE_CONTAINER_HIGHEST))
        .rounded_t(theme::RADIUS_XS)
        .when_else(
            focused,
            |d| d.border_b_2().border_color(rgb(theme::PRIMARY)),
            |d| d.border_b_1().border_color(rgb(theme::ON_SURFACE_VARIANT)),
        )
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .children(label.map(|l| {
                    div()
                        .text_size(px(12.))
                        .text_color(if focused { rgb(theme::PRIMARY) } else { rgb(theme::ON_SURFACE_VARIANT) })
                        .child(l)
                }))
                .child(Input::new(state).appearance(false).text_size(px(16.)).p_0()),
        )
        .children(suffix)
}

/// The pill buttons the web client uses for primary actions; `filled` is the primary
/// colour, otherwise it is a tonal (secondary-container) button.
pub fn pill_button(id: &'static str, label: &'static str, filled: bool) -> gpui::Stateful<Div> {
    let (bg, fg) = if filled {
        (theme::PRIMARY, theme::ON_PRIMARY)
    } else {
        (theme::SECONDARY_CONTAINER, theme::ON_SECONDARY_CONTAINER)
    };
    div()
        .id(id)
        .h(px(40.))
        .px_6()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(rgb(bg))
        .text_color(rgb(fg))
        .text_size(px(14.))
        .font_weight(theme::MEDIUM)
        .cursor_pointer()
        .hover(move |s| s.bg(theme::mix(bg, fg, 0.08)))
        .child(label)
}

use gpui::prelude::FluentBuilder as _;
