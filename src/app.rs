//! The egui front end.
//!
//! One file rather than the `ui/` directory sketched in the plan: login, sidebar, chat and
//! settings came to well under a screenful each, and five files of forty lines is worse to
//! navigate than one of four hundred. Split it when a panel earns its own file.
//!
//! This owns the [`Store`]; the network thread owns the sockets and only sends
//! [`net::Update`]s. Nothing here blocks, and nothing repaints on a timer except an active
//! typing indicator.

use crate::config::Settings;
use crate::net::{self, Command, Update};
use crate::models::Presence;
use crate::store::{Change, Store, TYPING_TTL};
use eframe::egui;
use std::collections::HashSet;

pub struct App {
    settings: Settings,
    net: net::Handle,
    store: Store,

    logged_in: bool,
    email: String,
    password: String,
    login_error: Option<String>,
    logging_in: bool,

    selected: Option<String>,
    composer: String,
    /// Channels with a fetch in flight, so scrolling does not stack duplicate requests.
    fetching: HashSet<String>,
    /// Channels the server says have more history behind them.
    has_more: HashSet<String>,
    status: String,
    error: Option<String>,

    show_settings: bool,
    draft: Settings,

    /// Message currently being edited, and the working copy of its text.
    editing: Option<(String, String)>,
    /// Files staged by the file picker or a drag-and-drop, sent with the next message.
    pending: Vec<std::path::PathBuf>,
    picked_tx: std::sync::mpsc::Sender<Vec<std::path::PathBuf>>,
    picked_rx: std::sync::mpsc::Receiver<Vec<std::path::PathBuf>>,
    /// Shared markdown render cache — reuses parsed/laid-out output between frames.
    markdown: egui_commonmark::CommonMarkCache,
    /// Server highlighted in the far-left rail.
    rail_server: Option<String>,
    show_members: bool,
    show_emoji: bool,
    show_gifs: bool,
    gif_query: String,
    gif_results: Vec<crate::models::Gif>,
    friend_input: String,
    /// Channel of the call we are in, if any.
    voice_channel: Option<String>,
    voice_connecting: bool,
    voice_users: Vec<String>,
    voice_speaking: Vec<String>,
    muted: bool,
    db: Option<crate::db::Db>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        // Gives `egui::Image::new(url)` HTTP fetch, decode and a texture cache. Autumn and
        // `default_avatar` are both public on this instance, so no auth header is needed
        // and there is nothing to hand-roll.
        egui_extras::install_image_loaders(&cc.egui_ctx);
        install_fonts(&cc.egui_ctx);
        crate::theme::install(&cc.egui_ctx);
        let settings = Settings::load();
        let net = net::spawn(cc.egui_ctx.clone(), settings.clone());
        let (picked_tx, picked_rx) = std::sync::mpsc::channel();
        let mut store = Store::default();
        // Cached users make author names resolve before `Ready` lands.
        if let Some(db) = crate::db::Db::open() {
            for user in db.load_users() {
                store.users.insert(user.id.clone(), user);
            }
        }
        Self {
            draft: settings.clone(),
            settings,
            net,
            store,
            logged_in: false,
            email: String::new(),
            password: String::new(),
            login_error: None,
            logging_in: false,
            selected: None,
            composer: String::new(),
            fetching: HashSet::new(),
            has_more: HashSet::new(),
            status: "connecting…".into(),
            error: None,
            show_settings: false,
            editing: None,
            pending: Vec::new(),
            picked_tx,
            picked_rx,
            markdown: egui_commonmark::CommonMarkCache::default(),
            rail_server: None,
            show_members: true,
            show_emoji: false,
            show_gifs: false,
            gif_query: String::new(),
            gif_results: Vec::new(),
            friend_input: String::new(),
            voice_channel: None,
            voice_connecting: false,
            voice_users: Vec::new(),
            voice_speaking: Vec::new(),
            muted: false,
            db: crate::db::Db::open(),
        }
    }

    fn drain(&mut self, ctx: &egui::Context) {
        while let Ok(update) = self.net.rx.try_recv() {
            match update {
                Update::LoggedIn(me) => {
                    self.store.me = Some(me.id.clone());
                    self.store.users.insert(me.id.clone(), *me);
                    self.logged_in = true;
                    self.logging_in = false;
                    self.password.clear();
                    self.login_error = None;
                }
                Update::LoginFailed(msg) => {
                    self.logging_in = false;
                    self.login_error = Some(msg);
                }
                Update::LoggedOut => {
                    self.logged_in = false;
                    self.store = Store::default();
                    self.selected = None;
                    self.status = "signed out".into();
                }
                Update::Connected => self.status = "connected".into(),
                Update::Disconnected(msg) => self.status = format!("disconnected: {msg}"),
                Update::Failed(msg) => self.error = Some(msg),
                Update::Gifs(gifs) => self.gif_results = gifs,
                Update::Voice(update) => {
                    use crate::voice::VoiceUpdate as V;
                    match update {
                        V::Connecting(_) => self.voice_connecting = true,
                        V::Joined(channel) => {
                            self.voice_connecting = false;
                            self.voice_channel = Some(channel);
                            self.muted = false;
                        }
                        V::Left => {
                            self.voice_connecting = false;
                            self.voice_channel = None;
                            self.voice_users.clear();
                            self.voice_speaking.clear();
                        }
                        V::Participants { users, speaking } => {
                            self.voice_users = users;
                            self.voice_speaking = speaking;
                        }
                        V::Muted(muted) => self.muted = muted,
                        V::Failed(msg) => {
                            self.voice_connecting = false;
                            self.error = Some(msg);
                        }
                    }
                }
                Update::DmOpened(channel) => {
                    let id = channel.id.clone();
                    self.store.channels.insert(id.clone(), *channel);
                    self.select(id);
                }

                Update::Messages {
                    channel,
                    page,
                    more,
                } => {
                    self.fetching.remove(&channel);
                    if more {
                        self.has_more.insert(channel.clone());
                    } else {
                        self.has_more.remove(&channel);
                    }
                    self.store.absorb(*page);
                    if let Some(db) = &self.db {
                        if let Some(msgs) = self.store.messages.get(&channel) {
                            db.save_messages(&channel, msgs);
                        }
                        db.save_users(self.store.users.values().cloned());
                    }
                    // The ack in `select` runs before this page exists, so a channel
                    // opened for the first time has to be acked again once it lands.
                    if self.selected.as_deref() == Some(channel.as_str()) {
                        self.ack_latest(&channel);
                    }
                }

                Update::Event(event) => {
                    let focused = ctx.input(|i| i.focused);
                    if let Change::NewMessage { channel, message } = self.store.apply(*event) {
                        let viewing =
                            focused && self.selected.as_deref() == Some(channel.as_str());
                        if viewing {
                            // Reading it as it arrives counts as reading it.
                            self.net.send(Command::Ack {
                                channel: channel.clone(),
                                message,
                            });
                        } else {
                            self.notify(&channel);
                        }
                        if let Some(db) = &self.db
                            && let Some(msgs) = self.store.messages.get(&channel)
                        {
                            db.save_messages(&channel, msgs);
                        }
                    }
                }
            }
        }
    }

    fn select(&mut self, channel: String) {
        if self.selected.as_deref() == Some(channel.as_str()) {
            return;
        }
        if !self.store.messages.contains_key(&channel) {
            // Show the cached window instantly; the live fetch below replaces it.
            if let Some(db) = &self.db {
                for msg in db.load_messages(&channel) {
                    self.store.insert_message(msg);
                }
            }
            if self.fetching.insert(channel.clone()) {
                self.net.send(Command::FetchMessages {
                    channel: channel.clone(),
                    before: None,
                });
            }
        }
        self.ack_latest(&channel);
        self.selected = Some(channel);
    }

    /// Desktop notification for a message the user is not looking at. Failures are
    /// ignored: no notification daemon is a normal state, not an error worth a banner.
    fn notify(&self, channel: &str) {
        let Some(msg) = self.store.messages.get(channel).and_then(|m| m.last()) else {
            return;
        };
        let who = self.author_label(channel, &msg.author);
        let where_ = self
            .store
            .channels
            .get(channel)
            .and_then(|c| c.name.clone())
            .unwrap_or_default();
        let body = match msg.content.as_deref() {
            Some(text) if !text.is_empty() => text.to_owned(),
            _ if !msg.attachments.is_empty() => format!("{} attachment(s)", msg.attachments.len()),
            _ => String::new(),
        };
        let summary = if where_.is_empty() {
            who
        } else {
            format!("{who} in #{where_}")
        };
        // Off the main thread: `show()` can spin a native modal, and doing that from
        // inside egui's draw call re-enters winit's event handler, which panics with
        // "tried to handle event while another event is currently being handled".
        std::thread::spawn(move || {
            let _ = notify_rust::Notification::new()
                .summary(&summary)
                .body(&body)
                .appname("Stoat")
                .show();
        });
    }

    fn ack_latest(&self, channel: &str) {
        if let Some(last) = self
            .store
            .messages
            .get(channel)
            .and_then(|m| m.last())
            .map(|m| m.id.clone())
            && self.store.is_unread(channel)
        {
            self.net.send(Command::Ack {
                channel: channel.to_owned(),
                message: last,
            });
        }
    }

    /// Name to show for a message author: server nickname, then display name, then the id.
    fn author_label(&self, channel: &str, author: &str) -> String {
        let member = self
            .store
            .channels
            .get(channel)
            .and_then(|c| c.server.as_deref())
            .and_then(|server| {
                self.store.members.get(&crate::models::MemberKey {
                    server: server.to_owned(),
                    user: author.to_owned(),
                })
            });
        if let Some(nick) = member.and_then(|m| m.nickname.as_deref()) {
            return nick.to_owned();
        }
        match self.store.users.get(author) {
            Some(u) => u.label(),
            None => author.to_owned(),
        }
    }

    /// Embed media must go through January, not be loaded directly. An `Image` embed's
    /// `url` is the *page* the image was found on (gifbox `/view/...` answers `text/html`);
    /// January is what turns it into actual image bytes.
    fn proxy(&self, url: &str) -> String {
        format!(
            "{}/proxy?url={}",
            self.settings.january_url,
            percent_encoding::utf8_percent_encode(url, percent_encoding::NON_ALPHANUMERIC)
        )
    }

    /// `{autumn}/{tag}/{id}` — confirmed against the instance. This Autumn build ignores
    /// resize query params, so images arrive at full size and are scaled when drawn.
    fn autumn(&self, file: &crate::models::File) -> String {
        format!("{}/{}/{}", self.settings.autumn_url, file.tag, file.id)
    }

    /// Per-server member avatar wins over the account avatar, matching the web client.
    /// Falls back to the server-rendered default, which is public and always resolves.
    fn avatar_uri(&self, channel: &str, user: &str) -> String {
        let member = self
            .store
            .channels
            .get(channel)
            .and_then(|c| c.server.as_deref())
            .and_then(|server| {
                self.store.members.get(&crate::models::MemberKey {
                    server: server.to_owned(),
                    user: user.to_owned(),
                })
            });
        if let Some(file) = member.and_then(|m| m.avatar.as_ref()) {
            return self.autumn(file);
        }
        if let Some(file) = self.store.users.get(user).and_then(|u| u.avatar.as_ref()) {
            return self.autumn(file);
        }
        format!("{}/users/{user}/default_avatar", self.settings.api_url)
    }

    /// Stoat message text is not quite CommonMark. Two rewrites before rendering:
    ///
    /// * `:<emoji id>:` becomes an inline image from Autumn. The server sends custom
    ///   emoji as bare ids, which would otherwise show as `:01KXEA85RC0N...:`.
    /// * bare URLs become `<autolinks>`. CommonMark only linkifies inside `<>` or
    ///   `[]()`, so a pasted link renders as dead text without this.
    ///
    /// Text inside backticks is left alone, so a URL or a colon-wrapped word in `code`
    /// survives intact.
    fn to_markdown(&self, content: &str) -> String {
        let mut out = String::with_capacity(content.len() + 32);
        for (i, part) in content.split('`').enumerate() {
            if i > 0 {
                out.push('`');
            }
            // Odd segments sit between a pair of backticks, i.e. inside code.
            if i % 2 == 1 {
                out.push_str(part);
            } else {
                let with_emoji = self.expand_emoji(part);
                out.push_str(&autolink(&with_emoji));
            }
        }
        out
    }

    fn expand_emoji(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(open) = rest.find(':') {
            out.push_str(&rest[..open]);
            let after = &rest[open + 1..];
            let Some(close) = after.find(':') else {
                out.push(':');
                out.push_str(after);
                return out;
            };
            let id = &after[..close];
            if is_emoji_id(id) {
                let name = self
                    .store
                    .emojis
                    .get(id)
                    .map(|e| e.name.as_str())
                    .unwrap_or("emoji");
                out.push_str(&format!(
                    "![{name}]({}/emojis/{id})",
                    self.settings.autumn_url
                ));
                rest = &after[close + 1..];
            } else {
                out.push(':');
                rest = after;
            }
        }
        out.push_str(rest);
        out
    }

    /// Text and custom emoji laid out on one wrapped line, emoji sized to the text.
    fn inline_body(&self, ui: &mut egui::Ui, content: &str) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for segment in split_emoji(content) {
                match segment {
                    Segment::Unicode(cluster) => {
                        emoji_image(ui, cluster, EMOJI);
                    }
                    Segment::Custom(id) => {
                        let name = self
                            .store
                            .emojis
                            .get(id)
                            .map(|e| e.name.as_str())
                            .unwrap_or("emoji");
                        ui.add(
                            egui::Image::new(format!("{}/emojis/{id}", self.settings.autumn_url))
                                .fit_to_exact_size(egui::vec2(EMOJI, EMOJI))
                                .show_loading_spinner(false)
                                .alt_text(name),
                        )
                        .on_hover_text(format!(":{name}:"));
                    }
                    Segment::Text(text) => {
                        for word in text.split_inclusive(char::is_whitespace) {
                            let trimmed = word.trim_end();
                            if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                                ui.hyperlink_to(trimmed, trimmed);
                            } else if !trimmed.is_empty() {
                                ui.label(trimmed);
                            }
                        }
                    }
                }
            }
        });
    }

    fn login_screen(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(80.0);
            ui.heading("Stoat");
            ui.label(egui::RichText::new(&self.settings.api_url).weak());
            ui.add_space(16.0);

            let mut submit = false;
            egui::Grid::new("login").num_columns(2).show(ui, |ui| {
                ui.label("Email");
                submit |= ui
                    .add(egui::TextEdit::singleline(&mut self.email).desired_width(220.0))
                    .lost_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.end_row();
                ui.label("Password");
                submit |= ui
                    .add(
                        egui::TextEdit::singleline(&mut self.password)
                            .password(true)
                            .desired_width(220.0),
                    )
                    .lost_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.end_row();
            });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                submit |= ui
                    .add_enabled(!self.logging_in, egui::Button::new("Sign in"))
                    .clicked();
                if ui.button("Settings").clicked() {
                    self.show_settings = true;
                }
            });

            if self.logging_in {
                ui.add_space(8.0);
                ui.spinner();
            }
            if let Some(err) = &self.login_error {
                ui.add_space(8.0);
                ui.colored_label(ui.visuals().error_fg_color, err);
            }

            if submit && !self.logging_in && !self.email.is_empty() && !self.password.is_empty() {
                self.logging_in = true;
                self.login_error = None;
                self.net.send(Command::Login {
                    email: self.email.clone(),
                    password: std::mem::take(&mut self.password),
                });
            }
        });
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(&self.status).small().weak());
        });
        ui.separator();

        egui::ScrollArea::vertical().show(ui, |ui| {
            // The rail owns the navigation: home lists people, a server lists its channels.
            match self.rail_server.clone() {
                None => {
                    self.friends_section(ui);
                    let dms = self.store.direct_channels();
                    if !dms.is_empty() {
                        ui.add_space(4.0);
                        egui::CollapsingHeader::new("Direct messages")
                            .default_open(true)
                            .show(ui, |ui| {
                                for (cid, label, unread) in dms {
                                    self.channel_row(ui, &cid, &label, unread);
                                }
                            });
                    }
                }
                Some(id) => {
                    let name = self
                        .store
                        .servers
                        .get(&id)
                        .map(|s| s.name.clone())
                        .unwrap_or_else(|| id.clone());
                    ui.label(egui::RichText::new(name).strong());
                    ui.add_space(4.0);
                    self.server_channel_list(ui, &id);
                }
            }
        });
    }

    /// Every channel in one server: text rows, and voice rows with their join button and
    /// current occupants.
    fn server_channel_list(&mut self, ui: &mut egui::Ui, id: &str) {
        let channels: Vec<(String, String, bool, bool)> = self
            .store
            .server_channels(id)
            .iter()
            .map(|c| {
                (
                    c.id.clone(),
                    c.name.clone().unwrap_or_else(|| c.id.clone()),
                    self.store.is_unread(&c.id),
                    c.has_voice(),
                )
            })
            .collect();
        for (cid, cname, unread, voice) in channels {
            if !voice {
                self.channel_row(ui, &cid, &format!("# {cname}"), unread);
                continue;
            }
            ui.horizontal(|ui| {
                self.channel_row(ui, &cid, &format!("\u{1F3A7} {cname}"), unread);
                let here = self.voice_channel.as_deref() == Some(cid.as_str());
                let busy = self.voice_connecting;
                if ui
                    .add_enabled(
                        !busy,
                        egui::Button::new(if here { "Leave" } else { "Join" }).small(),
                    )
                    .clicked()
                {
                    self.net.send(if here {
                        Command::LeaveVoice
                    } else {
                        Command::JoinVoice {
                            channel: cid.clone(),
                        }
                    });
                }
            });
            // For the call we are in, LiveKit's own participant list is authoritative —
            // gateway presence can lag it, and it misses anyone who joined before we
            // connected. Elsewhere, gateway presence is all we have, and it is enough to
            // show occupancy.
            let in_this_call = self.voice_channel.as_deref() == Some(cid.as_str());
            let occupants: Vec<(String, bool)> = if in_this_call {
                self.voice_users
                    .iter()
                    .map(|u| {
                        // Our own mute state is local; nobody reports it.
                        let muted = self.store.me.as_deref() == Some(u.as_str()) && self.muted;
                        (u.clone(), muted)
                    })
                    .collect()
            } else {
                self.store
                    .voice_members(&cid)
                    .iter()
                    .map(|s| (s.id.clone(), !s.is_publishing))
                    .collect()
            };
            for (user, muted) in occupants {
                let who = self
                    .store
                    .users
                    .get(&user)
                    .map(|u| u.label())
                    .unwrap_or(user);
                ui.horizontal(|ui| {
                    ui.add_space(18.0);
                    let mic = if muted { " (muted)" } else { "" };
                    ui.label(egui::RichText::new(format!("{who}{mic}")).small().weak());
                });
            }
        }
    }

    /// Far-left column, top to bottom: home, you, your direct messages, a rule, then one
    /// icon per server. Settings at the bottom.
    ///
    /// `rail_server` is the whole navigation state — `None` is home, `Some(id)` is that
    /// server — and [`Self::sidebar`] renders whichever of the two is selected.
    fn server_rail(&mut self, ui: &mut egui::Ui) {
        // ponytail: the rail does not scroll. It never did, but it now carries your DMs as
        // well as your servers, so it will run off the bottom sooner. Wrap the entries
        // above the settings button in a `ScrollArea` when someone actually overflows it.
        ui.add_space(6.0);

        // Home only counts as the selection when you are not reading a DM, or its pill and
        // the DM's would both be lit at once.
        let dm_open = self.selected.as_ref().is_some_and(|c| {
            self.store
                .channels
                .get(c)
                .is_some_and(|ch| ch.server.is_none())
        });
        if rail_item(ui, "home", self.rail_server.is_none() && !dm_open, |ui| {
            emoji_image(ui, HOME_ICON, RAIL_ICON).interact(egui::Sense::click())
        })
        .on_hover_text("Home")
        .clicked()
        {
            self.rail_server = None;
        }

        // You. Not clickable: it says who you are signed in as, and settings already has
        // its own button at the bottom.
        if let Some(me) = self.store.me.clone() {
            let uri = self.avatar_uri("", &me);
            ui.vertical_centered(|ui| {
                ui.add(
                    egui::Image::new(&uri)
                        .fit_to_exact_size(egui::vec2(RAIL_ICON, RAIL_ICON))
                        .corner_radius((RAIL_ICON / 2.0) as u8)
                        .show_loading_spinner(false),
                )
                .on_hover_text(
                    self.store
                        .users
                        .get(&me)
                        .map(|u| u.label())
                        .unwrap_or_else(|| "You".into()),
                );
            });
            ui.add_space(6.0);
        }

        // Direct messages, most recently active first — `direct_channels` already sorts by
        // last message id, which is a ULID and therefore send order.
        for (cid, label, unread) in self.store.direct_channels() {
            let uri = self.dm_avatar(&cid);
            let selected = self.selected.as_deref() == Some(cid.as_str());
            let clicked = rail_item(ui, &cid, selected, |ui| {
                ui.add(
                    egui::Image::new(&uri)
                        .fit_to_exact_size(egui::vec2(RAIL_ICON, RAIL_ICON))
                        .corner_radius(if selected { 8u8 } else { (RAIL_ICON / 2.0) as u8 })
                        .show_loading_spinner(false)
                        .alt_text(&label)
                        .sense(egui::Sense::click()),
                )
            })
            .on_hover_text(if unread {
                format!("{label} \u{2022}")
            } else {
                label.clone()
            })
            .clicked();
            if clicked {
                // A DM belongs to no server, so home is the view that lists it.
                self.rail_server = None;
                self.select(cid);
            }
        }

        ui.separator();
        ui.add_space(2.0);

        let mut servers: Vec<(String, String, Option<String>)> = self
            .store
            .servers
            .values()
            .map(|s| (s.id.clone(), s.name.clone(), s.icon.as_ref().map(|f| self.autumn(f))))
            .collect();
        servers.sort_by(|a, b| a.1.cmp(&b.1));

        for (id, name, icon) in servers {
            let selected = self.rail_server.as_deref() == Some(id.as_str());
            let clicked = rail_item(ui, &id, selected, |ui| match &icon {
                Some(uri) => ui.add(
                    egui::Image::new(uri)
                        .fit_to_exact_size(egui::vec2(RAIL_ICON, RAIL_ICON))
                        .corner_radius(if selected { 8u8 } else { (RAIL_ICON / 2.0) as u8 })
                        .sense(egui::Sense::click()),
                ),
                // No icon: the first character, which is what the web client falls back to.
                None => ui.add_sized(
                    [RAIL_ICON, RAIL_ICON],
                    egui::Button::new(name.chars().next().unwrap_or('?').to_string())
                        .corner_radius(if selected { 8u8 } else { (RAIL_ICON / 2.0) as u8 }),
                ),
            })
            .on_hover_text(&name)
            .clicked();
            if clicked {
                self.rail_server = Some(id);
            }
        }

        // Settings pinned to the bottom, as in the reference layout.
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
            ui.add_space(8.0);
            if ui.button("\u{2699}").on_hover_text("Settings").clicked() {
                self.show_settings = true;
            }
            // Same story for U+23FB POWER SYMBOL.
            if ui.small_button("Exit").on_hover_text("Sign out").clicked() {
                self.net.send(Command::Logout);
            }
        });
    }

    /// The face to show for a direct message, group or note in the rail.
    fn dm_avatar(&self, channel: &str) -> String {
        let ch = self.store.channels.get(channel);
        // A group carries its own icon; a two-person DM shows the other person.
        if let Some(file) = ch.and_then(|c| c.icon.as_ref()) {
            return self.autumn(file);
        }
        let who = ch
            .and_then(|c| {
                c.recipients
                    .iter()
                    .find(|id| Some(id.as_str()) != self.store.me.as_deref())
            })
            // Saved notes have no other recipient, so they show as you.
            .or(self.store.me.as_ref());
        who.map(|u| self.avatar_uri(channel, u)).unwrap_or_default()
    }

    /// Right-hand column: who is in this server, split by presence.
    fn member_list(&mut self, ui: &mut egui::Ui) {
        let Some(server) = self
            .selected
            .as_ref()
            .and_then(|c| self.store.channels.get(c))
            .and_then(|c| c.server.clone())
        else {
            ui.label(egui::RichText::new("No member list for direct messages").small().weak());
            return;
        };

        // Members of this server, resolved against the user table for presence.
        let mut online: Vec<(String, String, Presence)> = Vec::new();
        let mut offline: Vec<(String, String, Presence)> = Vec::new();
        for key in self.store.members.keys().filter(|k| k.server == server) {
            let Some(user) = self.store.users.get(&key.user) else {
                continue;
            };
            let name = self.author_label(self.selected.as_deref().unwrap_or_default(), &key.user);
            let entry = (key.user.clone(), name, user.presence());
            if user.online && user.presence() != Presence::Invisible {
                online.push(entry);
            } else {
                offline.push(entry);
            }
        }
        online.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
        offline.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            presence_dot(ui, Presence::Online);
            ui.label(format!("{} members online", online.len()));
        });
        ui.add_space(4.0);

        egui::ScrollArea::vertical().show(ui, |ui| {
            for (title, group) in [("Online", &online), ("Offline", &offline)] {
                if group.is_empty() {
                    continue;
                }
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(format!("{title}  \u{2014} {}", group.len()))
                        .small()
                        .strong()
                        .weak(),
                );
                for (id, name, presence) in group.iter() {
                    ui.horizontal(|ui| {
                        let uri = self.avatar_uri(self.selected.as_deref().unwrap_or_default(), id);
                        ui.add(
                            egui::Image::new(uri)
                                .fit_to_exact_size(egui::vec2(MEMBER_AVATAR, MEMBER_AVATAR))
                                .corner_radius((MEMBER_AVATAR / 2.0) as u8)
                                .show_loading_spinner(false),
                        );
                        presence_dot(ui, *presence);
                        let text = if *presence == Presence::Invisible {
                            egui::RichText::new(name).weak()
                        } else {
                            egui::RichText::new(name)
                        };
                        // Clicking a member opens a DM with them.
                        if ui.selectable_label(false, text).clicked() {
                            self.net.send(Command::OpenDm { user: id.clone() });
                        }
                    });
                }
            }
        });
    }

    /// Call status strip, shown only while connected or connecting.
    fn voice_bar(&mut self, ui: &mut egui::Ui) {
        if !self.voice_connecting && self.voice_channel.is_none() {
            return;
        }
        ui.separator();
        let name = self
            .voice_channel
            .as_ref()
            .and_then(|c| self.store.channels.get(c))
            .and_then(|c| c.name.clone())
            .unwrap_or_else(|| "voice".into());

        if self.voice_connecting {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(egui::RichText::new("Connecting…").small().weak());
            });
            return;
        }

        ui.label(egui::RichText::new(format!("\u{1F50A} {name}")).small().strong());
        for user in self.voice_users.clone() {
            let label = self
                .store
                .users
                .get(&user)
                .map(|u| u.label())
                .unwrap_or_else(|| user.clone());
            ui.horizontal(|ui| {
                // A filled dot marks whoever is talking right now.
                let talking = self.voice_speaking.contains(&user);
                let (rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                if talking {
                    ui.painter()
                        .circle_filled(rect.center(), 4.0, egui::Color32::from_rgb(0x3a, 0xbf, 0x7e));
                }
                ui.label(egui::RichText::new(label).small());
            });
        }
        ui.horizontal(|ui| {
            if ui
                .selectable_label(self.muted, if self.muted { "Unmute" } else { "Mute" })
                .clicked()
            {
                self.net.send(Command::SetMuted(!self.muted));
            }
            if ui.button("Leave").clicked() {
                self.net.send(Command::LeaveVoice);
            }
        });
    }

    /// Friends, incoming requests and outgoing requests, from the relationship list the
    /// API keeps on our own user object.
    fn friends_section(&mut self, ui: &mut egui::Ui) {
        use crate::models::RelationshipStatus as R;
        let Some(me) = self.store.me.clone() else {
            return;
        };
        let relations: Vec<(String, R)> = self
            .store
            .users
            .get(&me)
            .map(|u| u.relations.iter().map(|r| (r.id.clone(), r.status)).collect())
            .unwrap_or_default();

        egui::CollapsingHeader::new("Friends")
            .default_open(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.friend_input)
                            .hint_text("username#0000")
                            .desired_width(120.0),
                    );
                    if ui.button("Add").clicked() && !self.friend_input.trim().is_empty() {
                        self.net.send(Command::AddFriend {
                            username: std::mem::take(&mut self.friend_input),
                        });
                    }
                });

                for (title, want) in [
                    ("Requests", R::Incoming),
                    ("Sent", R::Outgoing),
                    ("Friends", R::Friend),
                ] {
                    let group: Vec<&String> = relations
                        .iter()
                        .filter(|(_, status)| *status == want)
                        .map(|(id, _)| id)
                        .collect();
                    if group.is_empty() {
                        continue;
                    }
                    ui.label(egui::RichText::new(title).small().weak());
                    for id in group {
                        let name = self
                            .store
                            .users
                            .get(id)
                            .map(|u| u.label())
                            .unwrap_or_else(|| id.clone());
                        ui.horizontal(|ui| {
                            if ui.selectable_label(false, &name).clicked() {
                                self.net.send(Command::OpenDm { user: id.clone() });
                            }
                            match want {
                                R::Incoming => {
                                    // U+2713/U+2715 are in none of the bundled fonts and
                                    // drew as empty boxes; words always render.
                                    if ui.small_button("Accept").clicked() {
                                        self.net.send(Command::SetFriend {
                                            user: id.clone(),
                                            add: true,
                                        });
                                    }
                                    if ui.small_button("Deny").clicked() {
                                        self.net.send(Command::SetFriend {
                                            user: id.clone(),
                                            add: false,
                                        });
                                    }
                                }
                                // Cancelling a sent request and unfriending are the same call.
                                _ => {
                                    if ui.small_button("Remove").clicked() {
                                        self.net.send(Command::SetFriend {
                                            user: id.clone(),
                                            add: false,
                                        });
                                    }
                                }
                            }
                        });
                    }
                }
            });
    }

    fn channel_row(&mut self, ui: &mut egui::Ui, id: &str, label: &str, unread: bool) {
        let selected = self.selected.as_deref() == Some(id);
        let text = if unread {
            egui::RichText::new(label).strong()
        } else {
            egui::RichText::new(label).weak()
        };
        if ui.selectable_label(selected, text).clicked() {
            self.select(id.to_owned());
        }
    }

    fn chat(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(channel) = self.selected.clone() else {
            ui.centered_and_justified(|ui| {
                ui.label(if self.store.ready {
                    "Pick a channel."
                } else {
                    "Loading…"
                });
            });
            return;
        };

        let title = self
            .store
            .channels
            .get(&channel)
            .and_then(|c| c.name.clone())
            .unwrap_or_else(|| channel.clone());
        // A server channel gets the `#`; a DM has no hash in any client, so key off whether
        // the channel belongs to a server rather than off the name.
        let hash = self
            .store
            .channels
            .get(&channel)
            .is_some_and(|c| c.server.is_some());
        ui.horizontal(|ui| {
            if hash {
                ui.label(egui::RichText::new("#").heading().weak());
            }
            ui.heading(title);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .selectable_label(self.show_members, "\u{1F465}")
                    .on_hover_text("Members")
                    .clicked()
                {
                    self.show_members = !self.show_members;
                }
            });
        });
        ui.separator();

        // Composer sits below the scroll area, so reserve it first.
        egui::Panel::bottom("composer")
            .show_separator_line(false)
            .show(ui, |ui| {
                self.composer_row(ui, &channel);
            });

        let (edit_start, edit, delete, react) = egui::ScrollArea::vertical()
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.has_more.contains(&channel) {
                    ui.vertical_centered(|ui| {
                        let busy = self.fetching.contains(&channel);
                        if ui
                            .add_enabled(!busy, egui::Button::new("Load older messages"))
                            .clicked()
                        {
                            let before = self
                                .store
                                .messages
                                .get(&channel)
                                .and_then(|v| v.first())
                                .map(|m| m.id.clone());
                            self.fetching.insert(channel.clone());
                            self.net.send(Command::FetchMessages {
                                channel: channel.clone(),
                                before,
                            });
                        }
                    });
                    ui.separator();
                }

                let Some(messages) = self.store.messages.get(&channel) else {
                    ui.label("…");
                    return (None, None, None, None);
                };
                let rows: Vec<Row> = messages
                    .iter()
                    .map(|m| {
                        let (mut images, mut files) = (Vec::new(), Vec::new());
                        for a in &m.attachments {
                            let uri = self.autumn(a);
                            match a.metadata {
                                crate::models::Metadata::Image { width, height, .. } => {
                                    images.push((uri, a.filename.clone(), width, height))
                                }
                                _ => files.push((uri, a.filename.clone(), a.size)),
                            }
                        }
                        let content = m.content.clone().unwrap_or_default();
                        Row {
                            id: m.id.clone(),
                            has_emoji: has_emoji(&content),
                            markdown: self.to_markdown(&content),
                            embeds: m
                                .embeds
                                .iter()
                                .filter_map(embed_preview)
                                .map(|(url, w, h, cap)| (self.proxy(&url), w, h, cap))
                                .collect(),
                            mine: self.store.me.as_deref() == Some(m.author.as_str()),
                            reactions: m
                                .reactions
                                .iter()
                                .map(|(emoji, users)| {
                                    (
                                        emoji.clone(),
                                        users.len(),
                                        self.store
                                            .me
                                            .as_ref()
                                            .is_some_and(|me| users.contains(me)),
                                    )
                                })
                                .collect(),
                            author: self.author_label(&channel, &m.author),
                            avatar: self.avatar_uri(&channel, &m.author),
                            time: format_time(&m.id),
                            content,
                            edited: m.edited.is_some(),
                            images,
                            files,
                        }
                    })
                    .collect();

                // Actions are collected and applied after the loop: the row closures
                // already borrow `self`, so they cannot call `self.net.send` inline.
                let (mut edit_start, mut edit, mut delete, mut react) = (None, None, None, None);
                let mut last_author: Option<&str> = None;
                for row in &rows {
                    // Consecutive messages from one person share a header, as in the web
                    // client — it roughly halves the vertical space a burst takes.
                    let starts_group = last_author != Some(row.author.as_str());
                    if starts_group {
                        ui.add_space(8.0);
                    }
                    // Reserved before any content is drawn so the hover highlight below lands
                    // behind the message rather than over it.
                    let bg = ui.painter().add(egui::Shape::Noop);
                    let mut header_rect = egui::Rect::NOTHING;
                    if starts_group {
                        header_rect = ui
                            .horizontal(|ui| {
                                ui.add(
                                    egui::Image::new(&row.avatar)
                                        .fit_to_exact_size(egui::vec2(AVATAR, AVATAR))
                                        .corner_radius((AVATAR / 2.0) as u8)
                                        .show_loading_spinner(false)
                                        .alt_text(&row.author),
                                );
                                ui.label(egui::RichText::new(&row.author).strong());
                                ui.label(egui::RichText::new(&row.time).small().weak());
                            })
                            .response
                            .rect;
                        last_author = Some(&row.author);
                    }
                    let body = ui.horizontal(|ui| {
                        // Line the body up under the name rather than the avatar.
                        ui.add_space(AVATAR + ui.spacing().item_spacing.x);
                        ui.vertical(|ui| {
                            match &mut self.editing {
                                // Inline edit box replaces the body of the message being
                                // edited; Enter commits, Escape cancels.
                                Some((id, draft)) if *id == row.id => {
                                    let resp = ui.add(
                                        egui::TextEdit::multiline(draft)
                                            .desired_rows(1)
                                            .desired_width(f32::INFINITY),
                                    );
                                    let commit = resp.lost_focus()
                                        && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                    let cancel =
                                        ui.input(|i| i.key_pressed(egui::Key::Escape));
                                    if commit && !draft.trim().is_empty() {
                                        edit = Some((
                                            row.id.clone(),
                                            expand_shortcodes(draft.trim()),
                                        ));
                                    } else if cancel || commit {
                                        edit = Some((String::new(), String::new()));
                                    }
                                }
                                // Messages carrying custom emoji get an inline renderer:
                                // egui_commonmark cannot size inline images (its
                                // `max_image_width` only ever grows them, and InlineHtml
                                // bypasses the render hook), so a 128px emoji would sit on
                                // its own line at full size. Markdown formatting is given
                                // up for these, which in practice are short messages.
                                _ if row.has_emoji => {
                                    self.inline_body(ui, &row.content);
                                }
                                _ if !row.content.is_empty() => {
                                    // `max_image_width` also caps user-typed markdown
                                    // images, but in chat those are essentially always
                                    // custom emoji — real pictures arrive as attachments,
                                    // which are drawn below by our own code.
                                    egui_commonmark::CommonMarkViewer::new()
                                        .max_image_width(Some(EMOJI as usize))
                                        .show(ui, &mut self.markdown, &row.markdown);
                                    if row.edited {
                                        ui.label(
                                            egui::RichText::new("(edited)").small().weak(),
                                        );
                                    }
                                }
                                _ => {}
                            }
                            for (uri, name, w, h) in &row.images {
                                // Cap on screen but never upscale a small image.
                                let scale =
                                    (MAX_IMAGE / *w as f32).min(MAX_IMAGE_H / *h as f32).min(1.0);
                                ui.add(
                                    egui::Image::new(uri)
                                        .fit_to_exact_size(egui::vec2(
                                            *w as f32 * scale,
                                            *h as f32 * scale,
                                        ))
                                        .corner_radius(4u8)
                                        .alt_text(name),
                                )
                                .on_hover_text(name.as_str());
                            }
                            for (uri, name, size) in &row.files {
                                ui.hyperlink_to(format!("{name}  ({})", human_size(*size)), uri);
                            }
                            for (uri, w, h, caption) in &row.embeds {
                                if let Some(text) = caption {
                                    ui.label(egui::RichText::new(text).small().weak());
                                }
                                let scale =
                                    (MAX_IMAGE / *w as f32).min(MAX_IMAGE_H / *h as f32).min(1.0);
                                ui.add(
                                    egui::Image::new(uri)
                                        .fit_to_exact_size(egui::vec2(
                                            *w as f32 * scale,
                                            *h as f32 * scale,
                                        ))
                                        .corner_radius(4u8),
                                );
                            }
                            if !row.reactions.is_empty() {
                                ui.horizontal_wrapped(|ui| {
                                    for (emoji, count, mine) in &row.reactions {
                                        // A reaction key is either a standard emoji or a
                                        // custom emoji id; both render as images now.
                                        let clicked = ui
                                            .scope_builder(
                                                egui::UiBuilder::new()
                                                    .sense(egui::Sense::click()),
                                                |ui| {
                                                    ui.horizontal(|ui| {
                                                        if is_emoji_id(emoji) {
                                                            ui.add(
                                                                egui::Image::new(format!(
                                                                    "{}/emojis/{emoji}",
                                                                    self.settings.autumn_url
                                                                ))
                                                                .fit_to_exact_size(
                                                                    egui::vec2(EMOJI, EMOJI),
                                                                )
                                                                .show_loading_spinner(false),
                                                            );
                                                        } else {
                                                            emoji_image(ui, emoji, EMOJI);
                                                        }
                                                        let text =
                                                            egui::RichText::new(count.to_string())
                                                                .small();
                                                        ui.label(if *mine {
                                                            text.strong()
                                                        } else {
                                                            text.weak()
                                                        });
                                                    });
                                                },
                                            )
                                            .response
                                            .clicked();
                                        if clicked {
                                            react = Some((
                                                row.id.clone(),
                                                emoji.clone(),
                                                !*mine,
                                            ));
                                        }
                                    }
                                });
                            }
                        });
                    });

                    // Discord highlights a whole message on hover, header included, right
                    // across the column — so the target is the union of the two rows widened
                    // to the full scroll width, not either row's own content bounds.
                    //
                    // ponytail: a plain geometric hit test. It is layer-aware, so an open
                    // context menu or tooltip above it does not trigger a highlight
                    // underneath, but unlike `interact` it registers no widget — which is the
                    // point, since a real widget here would sit on top of the links and
                    // images inside the message and swallow their hovers.
                    let hover_rect = egui::Rect::from_x_y_ranges(
                        ui.max_rect().x_range(),
                        header_rect.union(body.response.rect).y_range(),
                    )
                    .expand2(egui::vec2(0.0, 2.0));
                    let hovered = ui.rect_contains_pointer(hover_rect);
                    if hovered {
                        ui.painter().set(
                            bg,
                            egui::Shape::rect_filled(hover_rect, 4u8, ui.visuals().faint_bg_color),
                        );
                    }

                    // A message continuing a group has no header, so nothing shows when it
                    // was sent. Discord puts the clock in the empty avatar gutter on hover.
                    // Painted rather than laid out: the gutter is already reserved by the
                    // body's `add_space`, so this must not take part in layout or it would
                    // push the text across.
                    if hovered && !starts_group {
                        let gutter = body.response.rect;
                        ui.painter().text(
                            egui::pos2(gutter.left() + AVATAR, gutter.top() + 3.0),
                            egui::Align2::RIGHT_TOP,
                            clock_time(&row.id),
                            egui::FontId::proportional(10.0),
                            ui.visuals().weak_text_color(),
                        );
                    }

                    // Discord's hover toolbar, top-right of the message. Every button here
                    // writes to the same sink as its context-menu twin below, so there is no
                    // second action path to keep in step — only a second way to reach it.
                    if hovered {
                        let toolbar = ui.painter().add(egui::Shape::Noop);
                        // Kept strictly inside `hover_rect`: the toolbar only exists while the
                        // pointer is in that rect, so a button poking out above it would
                        // vanish the instant you reached for it.
                        let slot = egui::Rect::from_min_max(
                            egui::pos2(hover_rect.left(), hover_rect.top()),
                            egui::pos2(hover_rect.right() - 8.0, hover_rect.top() + 22.0),
                        );
                        // `new_child`, not `scope_builder`. The toolbar floats over the
                        // message and must stay out of the layout entirely: `scope_builder`
                        // finishes by calling `advance_cursor_after_rect`, which would drag
                        // the parent's cursor back up to this rect at the top of the message
                        // and lay every message below it back over itself.
                        let mut bar = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(slot)
                                .layout(egui::Layout::right_to_left(egui::Align::Center)),
                        );
                        bar.spacing_mut().item_spacing.x = 4.0;
                        // Drawn through the Twemoji renderer rather than as font glyphs: the
                        // bundled fonts have no dingbats, which is the same trap the Exit
                        // button hit, and the assets are asserted by the coverage test.
                        if row.mine {
                            if emoji_image(&mut bar, DELETE_ICON, 16.0)
                                .interact(egui::Sense::click())
                                .on_hover_text("Delete")
                                .clicked()
                            {
                                delete = Some(row.id.clone());
                            }
                            if emoji_image(&mut bar, EDIT_ICON, 16.0)
                                .interact(egui::Sense::click())
                                .on_hover_text("Edit")
                                .clicked()
                            {
                                edit_start = Some((row.id.clone(), row.content.clone()));
                            }
                        }
                        for emoji in QUICK_REACTIONS {
                            if emoji_image(&mut bar, emoji, 16.0)
                                .interact(egui::Sense::click())
                                .clicked()
                            {
                                react = Some((row.id.clone(), (*emoji).to_owned(), true));
                            }
                        }
                        // Backed only now that the buttons have been laid out and their true
                        // width is known — otherwise the plate would be the full row wide.
                        ui.painter().set(
                            toolbar,
                            egui::Shape::rect_filled(
                                bar.min_rect().expand(4.0),
                                6u8,
                                crate::theme::SIDEBAR,
                            ),
                        );
                    }

                    body.response.context_menu(|ui| {
                        if row.mine {
                            if ui.button("Edit").clicked() {
                                edit_start = Some((row.id.clone(), row.content.clone()));
                                ui.close();
                            }
                            if ui.button("Delete").clicked() {
                                delete = Some(row.id.clone());
                                ui.close();
                            }
                        }
                        ui.horizontal(|ui| {
                            for emoji in QUICK_REACTIONS {
                                if emoji_image(ui, emoji, 22.0)
                                    .interact(egui::Sense::click())
                                    .clicked()
                                {
                                    react = Some((row.id.clone(), (*emoji).to_owned(), true));
                                    ui.close();
                                }
                            }
                        });
                    });
                }
                (edit_start, edit, delete, react)
            })
            .inner;

        // Applied out here, where `self` is no longer borrowed by the row closures.
        if let Some(start) = edit_start {
            self.editing = Some(start);
        }
        if let Some((message, content)) = edit {
            // An empty id is the cancel signal from the edit box.
            if !message.is_empty() {
                self.net.send(Command::Edit {
                    channel: channel.clone(),
                    message,
                    content,
                });
            }
            self.editing = None;
        }
        if let Some(message) = delete {
            self.net.send(Command::Delete {
                channel: channel.clone(),
                message,
            });
        }
        if let Some((message, emoji, add)) = react {
            self.net.send(Command::React {
                channel: channel.clone(),
                message,
                emoji,
                add,
            });
        }

        // The one place this client repaints on a clock: a typing indicator has to be able
        // to disappear without an event arriving to trigger the frame.
        let typing = self.store.typing_in(&channel);
        if !typing.is_empty() {
            ctx.request_repaint_after(TYPING_TTL);
        }
    }

    fn composer_row(&mut self, ui: &mut egui::Ui, channel: &str) {
        let typing: Vec<String> = self
            .store
            .typing_in(channel)
            .iter()
            .map(|u| self.author_label(channel, u))
            .collect();
        ui.label(
            egui::RichText::new(match typing.len() {
                0 => String::new(),
                1 => format!("{} is typing…", typing[0]),
                _ => format!("{} people are typing…", typing.len()),
            })
            .small()
            .weak(),
        );

        // Claim plain Enter before the TextEdit turns it into a newline; Shift+Enter still
        // falls through and inserts one.
        let submit = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        // Staged attachments, each removable before sending.
        if !self.pending.is_empty() {
            ui.horizontal_wrapped(|ui| {
                let mut drop_at = None;
                for (i, path) in self.pending.iter().enumerate() {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    if ui.button(format!("{name}  \u{00d7}")).clicked() {
                        drop_at = Some(i);
                    }
                }
                if let Some(i) = drop_at {
                    self.pending.remove(i);
                }
            });
        }

        ui.horizontal(|ui| {
            // Plain ASCII: the bundled fonts (Hack / Ubuntu-Light / NotoEmoji) have no
            // glyph for U+FF0B FULLWIDTH PLUS, so it drew as an empty box.
            if ui
                .button("+")
                .on_hover_text("Attach files (or drop them here)")
                .clicked()
            {
                // Same re-entrancy hazard as notifications: the native file dialog runs
                // its own event loop, so it has to open from off the main thread and hand
                // the result back through a channel.
                let tx = self.picked_tx.clone();
                std::thread::spawn(move || {
                    if let Some(files) = rfd::FileDialog::new().pick_files() {
                        let _ = tx.send(files);
                    }
                });
            }
            if ui.button("GIF").on_hover_text("Search gifbox").clicked() {
                self.show_gifs = !self.show_gifs;
                // Blank query lands on trending, so the grid is never empty on open.
                if self.show_gifs && self.gif_results.is_empty() {
                    self.net.send(Command::SearchGifs {
                        query: String::new(),
                    });
                }
            }
            if ui.button(":-)").on_hover_text("Emoji").clicked() {
                self.show_emoji = !self.show_emoji;
            }
            ui.add_sized(
                [ui.available_width() - 60.0, 24.0],
                egui::TextEdit::multiline(&mut self.composer)
                    .desired_rows(1)
                    .hint_text("Message"),
            );
            let send = ui.button("Send").clicked() || submit;
            // An attachment alone is a valid message; text alone is too.
            if send && !(self.composer.trim().is_empty() && self.pending.is_empty()) {
                let content = expand_shortcodes(self.composer.trim());
                if self.pending.is_empty() {
                    self.net.send(Command::Send {
                        channel: channel.to_owned(),
                        content,
                    });
                } else {
                    self.net.send(Command::SendFiles {
                        channel: channel.to_owned(),
                        content,
                        paths: std::mem::take(&mut self.pending),
                    });
                }
                self.composer.clear();
            }
        });
        ui.add_space(4.0);
    }

    /// Files dropped anywhere on the window stage onto the current channel. egui surfaces
    /// this natively through winit, so it costs nothing beyond reading the input state.
    fn take_dropped_files(&mut self, ctx: &egui::Context) {
        while let Ok(files) = self.picked_rx.try_recv() {
            self.pending.extend(files);
        }
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if dropped.is_empty() {
            return;
        }
        self.pending
            .extend(dropped.into_iter().filter_map(|f| f.path));
    }

    /// Custom emoji from this instance, plus a small unicode set. Clicking inserts into
    /// the composer rather than sending, so several can be combined with text.
    fn emoji_picker(&mut self, ctx: &egui::Context) {
        let mut open = self.show_emoji;
        egui::Window::new("Emoji")
            .open(&mut open)
            .resizable(false)
            .default_width(260.0)
            .show(ctx, |ui| {
                let mut custom: Vec<(String, String)> = self
                    .store
                    .emojis
                    .values()
                    .map(|e| (e.id.clone(), e.name.clone()))
                    .collect();
                custom.sort_by(|a, b| a.1.cmp(&b.1));

                if !custom.is_empty() {
                    ui.label(egui::RichText::new("This server").small().weak());
                    ui.horizontal_wrapped(|ui| {
                        for (id, name) in &custom {
                            let clicked = ui
                                .add(
                                    egui::Image::new(format!(
                                        "{}/emojis/{id}",
                                        self.settings.autumn_url
                                    ))
                                    .fit_to_exact_size(egui::vec2(28.0, 28.0))
                                    .sense(egui::Sense::click()),
                                )
                                .on_hover_text(format!(":{name}:"))
                                .clicked();
                            if clicked {
                                self.composer.push_str(&format!(":{id}:"));
                            }
                        }
                    });
                    ui.separator();
                }

                ui.label(egui::RichText::new("Standard").small().weak());
                ui.horizontal_wrapped(|ui| {
                    // Twemoji covers the whole standard set, so unlike the old font path
                    // there is nothing to filter out here — and these come out in colour.
                    for (emoji, shortcode) in UNICODE_EMOJI {
                        if emoji_image(ui, emoji, 26.0)
                            .interact(egui::Sense::click())
                            .on_hover_text(*shortcode)
                            .clicked()
                        {
                            self.composer.push_str(shortcode);
                        }
                    }
                });
            });
        self.show_emoji = open;
    }

    /// Gifbox search. Picking one sends its page URL as the message — January turns that
    /// into an `Image` embed server-side, which is how the web client does it too.
    fn gif_picker(&mut self, ctx: &egui::Context) {
        let mut open = self.show_gifs;
        let mut chosen = None;
        egui::Window::new("GIFs")
            .open(&mut open)
            .default_width(420.0)
            .default_height(420.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.gif_query)
                            .hint_text("Search gifbox")
                            .desired_width(280.0),
                    );
                    let submit = response.lost_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if submit || ui.button("Search").clicked() {
                        self.net.send(Command::SearchGifs {
                            query: self.gif_query.clone(),
                        });
                    }
                });
                ui.separator();
                if self.gif_results.is_empty() {
                    ui.label(
                        egui::RichText::new("Search, or leave it blank for trending.")
                            .small()
                            .weak(),
                    );
                }
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for gif in &self.gif_results {
                            // Skip results with no drawable still rather than showing a hole.
                            let Some(thumb) = gif.thumbnail() else {
                                continue;
                            };
                            let [w, h] = thumb.dimensions;
                            let scale = (GIF_THUMB / w.max(1.0)).min(GIF_THUMB / h.max(1.0));
                            if ui
                                .add(
                                    egui::Image::new(&thumb.url)
                                        .fit_to_exact_size(egui::vec2(w * scale, h * scale))
                                        .corner_radius(4u8)
                                        .show_loading_spinner(false)
                                        .sense(egui::Sense::click()),
                                )
                                .clicked()
                            {
                                chosen = Some(gif.url.clone());
                            }
                        }
                    });
                });
            });
        if let Some(url) = chosen
            && let Some(channel) = self.selected.clone()
        {
            self.net.send(Command::Send {
                channel,
                content: url,
            });
            open = false;
        }
        self.show_gifs = open;
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_settings;
        egui::Window::new("Settings")
            .open(&mut open)
            .resizable(false)
            .show(ctx, |ui| {
                egui::Grid::new("urls").num_columns(2).show(ui, |ui| {
                    for (label, value) in [
                        ("API", &mut self.draft.api_url),
                        ("Gateway", &mut self.draft.ws_url),
                        ("Autumn (files)", &mut self.draft.autumn_url),
                        ("January (embeds)", &mut self.draft.january_url),
                        ("Gifbox", &mut self.draft.gifbox_url),
                    ] {
                        ui.label(label);
                        ui.add(egui::TextEdit::singleline(value).desired_width(300.0));
                        ui.end_row();
                    }
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        match self.draft.save() {
                            Ok(()) => {
                                self.settings = self.draft.clone();
                                self.error = Some("Saved. Restart to connect to the new URLs.".into());
                            }
                            Err(e) => self.error = Some(format!("could not save settings: {e}")),
                        }
                    }
                    if ui.button("Reset to defaults").clicked() {
                        self.draft = Settings::default();
                    }
                    if ui.button("Revert").clicked() {
                        self.draft = self.settings.clone();
                    }
                });
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("URL changes apply on the next start.")
                        .small()
                        .weak(),
                );
            });
        self.show_settings = open;
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Cheap (Arc) clone so panels can borrow `ui` mutably while we still hold a
        // context for `Window` and `request_repaint_after`.
        let ctx = ui.ctx().clone();
        self.drain(&ctx);
        self.take_dropped_files(&ctx);
        self.settings_window(&ctx);

        if let Some(err) = self.error.clone() {
            egui::Panel::top("error").show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.colored_label(ui.visuals().error_fg_color, &err);
                    if ui.button("Dismiss").clicked() {
                        self.error = None;
                    }
                });
            });
        }

        if !self.logged_in {
            egui::CentralPanel::default().show(ui, |ui| self.login_screen(ui));
            return;
        }

        // The three surfaces get lighter left to right, which is what separates them —
        // there are no borders doing that work.
        let style = ui.style().clone();

        egui::Panel::left("rail")
            .exact_size(60.0)
            .frame(crate::theme::panel(&style, crate::theme::RAIL))
            .show(ui, |ui| {
                self.server_rail(ui);
            });

        egui::Panel::left("nav")
            .default_size(210.0)
            .frame(crate::theme::panel(&style, crate::theme::SIDEBAR))
            .show(ui, |ui| {
                egui::Panel::bottom("voice")
                    .show_separator_line(false)
                    .frame(crate::theme::panel(&style, crate::theme::SIDEBAR))
                    .show(ui, |ui| self.voice_bar(ui));
                self.sidebar(ui);
            });

        // Member list mirrors the web client's right-hand column.
        if self.show_members && self.selected.is_some() {
            egui::Panel::right("members")
                .default_size(200.0)
                .frame(crate::theme::panel(&style, crate::theme::SIDEBAR))
                .show(ui, |ui| self.member_list(ui));
        }

        egui::CentralPanel::default().show(ui, |ui| self.chat(ui, &ctx));
        self.emoji_picker(&ctx);
        self.gif_picker(&ctx);
    }
}

const AVATAR: f32 = 32.0;
const RAIL_ICON: f32 = 40.0;
const MEMBER_AVATAR: f32 = 22.0;
const GIF_THUMB: f32 = 120.0;

/// Draws one standard emoji as a colour image. `bytes://` is egui's own scheme for
/// in-memory sources, and the URI doubles as the texture cache key — so each emoji is
/// decoded once for the whole session no matter how often it appears.
fn emoji_image(ui: &mut egui::Ui, cluster: &str, size: f32) -> egui::Response {
    match twemoji(cluster) {
        Some(bytes) => ui.add(
            egui::Image::from_bytes(format!("bytes://twemoji/{cluster}"), bytes)
                .fit_to_exact_size(egui::vec2(size, size))
                .show_loading_spinner(false)
                .alt_text(cluster),
        ),
        // Not in the Twemoji set: fall back to the font, which may still have it.
        None => ui.label(cluster),
    }
}

/// Inter as the UI face, ahead of egui's defaults.
///
/// Discord's own `gg sans` is proprietary; Inter is the closest open equivalent and reads
/// the same way at UI sizes. Bundled as the variable TTF whose default instance is
/// `wght=400`, which is what ab_glyph renders — no static cut needed.
///
/// egui's bundled fonts stay in the chain *behind* Inter as fallbacks, so glyphs Inter
/// lacks still resolve instead of turning into boxes.
fn install_fonts(ctx: &egui::Context) {
    use egui::{FontData, FontFamily};
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "Inter".to_owned(),
        std::sync::Arc::new(FontData::from_static(include_bytes!(
            "../assets/Inter-Variable.ttf"
        ))),
    );
    if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
        family.insert(0, "Inter".to_owned());
    }
    ctx.set_fonts(fonts);
}

/// Enough to cover ordinary chat reactions without building a full emoji index.
///
/// Each entry carries its `:shortcode:` because the composer is a plain `TextEdit`: it
/// renders through the font, and no font can show a colour emoji — several of these have
/// no glyph at all in the bundled fonts and came out as empty boxes. Picking one inserts
/// the shortcode instead, which is readable, and [`expand_shortcodes`] turns it back into
/// the real character on send. Typing `:fire:` by hand works for the same reason.
const UNICODE_EMOJI: &[(&str, &str)] = &[
    ("\u{1F44D}", ":thumbsup:"),
    ("\u{1F44E}", ":thumbsdown:"),
    ("\u{1F602}", ":joy:"),
    ("\u{1F923}", ":rofl:"),
    ("\u{2764}", ":heart:"),
    ("\u{1F525}", ":fire:"),
    ("\u{1F389}", ":tada:"),
    ("\u{1F440}", ":eyes:"),
    ("\u{1F62D}", ":sob:"),
    ("\u{1F621}", ":rage:"),
    ("\u{1F914}", ":thinking:"),
    ("\u{1F60E}", ":sunglasses_cool:"),
    ("\u{1F480}", ":skull:"),
    ("\u{2705}", ":white_check_mark:"),
    ("\u{274C}", ":x:"),
    ("\u{1F680}", ":rocket:"),
    ("\u{1F44B}", ":wave:"),
    ("\u{1F64F}", ":pray:"),
];

/// Replaces `:shortcode:` with the emoji itself, just before sending.
///
/// Backed by the full Emojibase name table (~4800 entries) that ships with
/// `twemoji-assets`, so this is not limited to what the picker offers — `:unicorn:` and
/// `:pineapple:` work just as well as the eighteen buttons.
fn expand_shortcodes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find(':') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find(':') else {
            // Unclosed colon: the rest is ordinary text.
            out.push(':');
            out.push_str(after);
            return out;
        };
        match shortcode_emoji(&after[..close]) {
            Some(emoji) => {
                out.push_str(emoji);
                rest = &after[close + 1..];
            }
            // Not a shortcode. Resume scanning just past this colon rather than past the
            // pair, so `a:b:fire:` still finds the real one.
            None => {
                out.push(':');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn shortcode_emoji(name: &str) -> Option<&'static str> {
    // Custom emoji travel as `:<ulid>:` and are resolved from Autumn, not from Twemoji.
    if name.is_empty() || is_emoji_id(name) {
        return None;
    }
    twemoji_assets::png::PngTwemojiAsset::from_name(name).map(|asset| asset.emoji)
}
/// Custom emoji render at roughly one line of body text.
const EMOJI: f32 = 22.0;
const MAX_IMAGE: f32 = 400.0;
const MAX_IMAGE_H: f32 = 300.0;

/// One rendered message. Built per frame from the store so the draw loop never holds a
/// borrow across a `&mut self` call.
struct Row {
    id: String,
    /// Whether `content` contains a `:<ulid>:` custom emoji.
    has_emoji: bool,
    /// `content` run through [`App::to_markdown`]; kept beside the raw text because the
    /// edit box must show what the user typed, not the rewritten form.
    markdown: String,
    /// `(uri, width, height, caption)` for each renderable link preview.
    embeds: Vec<(String, u32, u32, Option<String>)>,
    /// Whether the local user wrote it — only own messages offer edit/delete.
    mine: bool,
    /// `(emoji, count, reacted-by-me)`, in the message's stable BTreeMap order.
    reactions: Vec<(String, usize, bool)>,
    author: String,
    avatar: String,
    time: String,
    content: String,
    edited: bool,
    /// `(uri, filename, width, height)` — dimensions come from the attachment metadata, so
    /// the row reserves the right space before the bytes have finished downloading.
    images: Vec<(String, String, u32, u32)>,
    files: Vec<(String, String, i64)>,
}

/// Time-of-day for today's messages, date and time for older ones.
fn format_time(id: &str) -> String {
    let Some(local) = crate::models::ulid_millis(id)
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|dt| dt.with_timezone(&chrono::Local))
    else {
        return String::new();
    };
    if local.date_naive() == chrono::Local::now().date_naive() {
        local.format("%H:%M").to_string()
    } else {
        local.format("%d %b, %H:%M").to_string()
    }
}

/// Just the clock, for the gutter timestamp on a grouped message.
///
/// [`format_time`] prefixes a date once a message is not from today, which is right for a
/// group header but far too wide for the 32px avatar gutter.
fn clock_time(id: &str) -> String {
    crate::models::ulid_millis(id)
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|dt| dt.with_timezone(&chrono::Local).format("%H:%M").to_string())
        .unwrap_or_default()
}

/// The renderable part of an embed, if it has one.
///
/// January resolves link previews server-side and pushes them on the message, so this
/// never calls January itself. `Website` embeds only render when they carry an image —
/// a bare title-and-description card is not worth the vertical space in a chat log.
fn embed_preview(embed: &crate::models::Embed) -> Option<(String, u32, u32, Option<String>)> {
    use crate::models::Embed;
    match embed {
        Embed::Image(img) => Some((img.url.clone(), img.width, img.height, None)),
        Embed::Website {
            image: Some(img),
            title,
            site_name,
            ..
        } => {
            let caption = match (site_name.as_deref(), title.as_deref()) {
                (Some(site), Some(t)) => Some(format!("{site} — {t}")),
                (None, Some(t)) => Some(t.to_owned()),
                (Some(site), None) => Some(site.to_owned()),
                (None, None) => None,
            };
            Some((img.url.clone(), img.width, img.height, caption))
        }
        // Video embeds need a player; the link itself is already clickable in the body.
        _ => None,
    }
}

enum Segment<'a> {
    Text(&'a str),
    /// Instance-specific emoji, drawn from Autumn.
    Custom(&'a str),
    /// A standard emoji, drawn from the bundled Twemoji set — in colour, which no font
    /// path can give us (egui's rasteriser has no COLR/CBDT support).
    Unicode(&'a str),
}

fn has_emoji(content: &str) -> bool {
    split_emoji(content)
        .iter()
        .any(|s| !matches!(s, Segment::Text(_)))
}

/// Splits `:<26-char ulid>:` custom emoji and standard emoji out of the text.
fn split_emoji(content: &str) -> Vec<Segment<'_>> {
    let mut out = Vec::new();
    for chunk in split_custom(content) {
        match chunk {
            Segment::Text(text) => out.extend(split_unicode(text)),
            other => out.push(other),
        }
    }
    out
}

fn split_custom(content: &str) -> Vec<Segment<'_>> {
    let mut out = Vec::new();
    let mut rest = content;
    while let Some(open) = rest.find(':') {
        let after = &rest[open + 1..];
        let Some(close) = after.find(':') else { break };
        if is_emoji_id(&after[..close]) {
            if open > 0 {
                out.push(Segment::Text(&rest[..open]));
            }
            out.push(Segment::Custom(&after[..close]));
            rest = &after[close + 1..];
        } else {
            // Not an emoji — keep scanning past this colon.
            let consumed = open + 1 + close;
            out.push(Segment::Text(&rest[..consumed]));
            rest = &rest[consumed..];
        }
    }
    if !rest.is_empty() {
        out.push(Segment::Text(rest));
    }
    out
}

/// Grapheme clusters, not chars: a family emoji or a skin-tone variant is several
/// codepoints joined by ZWJ, and splitting inside one would look up nothing.
fn split_unicode(text: &str) -> Vec<Segment<'_>> {
    use unicode_segmentation::UnicodeSegmentation;
    let mut out: Vec<Segment<'_>> = Vec::new();
    let mut run_start = 0usize;
    for (offset, cluster) in text.grapheme_indices(true) {
        if twemoji(cluster).is_none() {
            continue;
        }
        if offset > run_start {
            out.push(Segment::Text(&text[run_start..offset]));
        }
        out.push(Segment::Unicode(cluster));
        run_start = offset + cluster.len();
    }
    if run_start < text.len() {
        out.push(Segment::Text(&text[run_start..]));
    }
    out
}

/// Twemoji PNG bytes for a grapheme cluster, if it is a standard emoji.
fn twemoji(cluster: &str) -> Option<&'static [u8]> {
    twemoji_assets::png::PngTwemojiAsset::from_emoji(cluster).map(|asset| **asset)
}

/// Custom emoji ids are ULIDs. Anything else between colons is ordinary text — `:)` and
/// `10:30` must not be swallowed.
fn is_emoji_id(s: &str) -> bool {
    s.len() == 26 && s.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Wraps bare `http(s)://` tokens in `<>`. Tokens containing markdown link punctuation are
/// skipped, since those are already inside `[]()` or `<>`.
fn autolink(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for token in text.split_inclusive(char::is_whitespace) {
        let trimmed = token.trim_end();
        let trailing = &token[trimmed.len()..];
        let bare = (trimmed.starts_with("http://") || trimmed.starts_with("https://"))
            && !trimmed.contains(['<', '>', '(', ')', '[', ']']);
        if bare {
            out.push('<');
            out.push_str(trimmed);
            out.push('>');
        } else {
            out.push_str(trimmed);
        }
        out.push_str(trailing);
    }
    out
}

fn human_size(bytes: i64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{size:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_segmentation_keeps_surrounding_text() {
        let parts = split_emoji("hi :01KXEA85RC0N0DRR48GMMY0044: there");
        assert_eq!(parts.len(), 3);
        assert!(matches!(parts[0], Segment::Text("hi ")));
        assert!(matches!(parts[1], Segment::Custom("01KXEA85RC0N0DRR48GMMY0044")));
        assert!(matches!(parts[2], Segment::Text(" there")));
        assert!(has_emoji("x :01KXEA85RC0N0DRR48GMMY0044:"));
    }

    #[test]
    fn ordinary_colons_are_not_mistaken_for_emoji() {
        // Times, smileys and ratios must survive untouched.
        for text in ["meet at 10:30 ok", "smile :) now", "ratio 3:4:5", "no colons"] {
            assert!(!has_emoji(text), "{text}");
            let joined: String = split_emoji(text)
                .iter()
                .map(|s| match s {
                    Segment::Text(t) => *t,
                    _ => unreachable!("no emoji expected in {text:?}"),
                })
                .collect();
            assert_eq!(joined, text, "segmentation must be lossless for {text:?}");
        }
    }

    /// Standard emoji have to come out as their own segments so they can be drawn as
    /// colour images, and multi-codepoint sequences must not be split down the middle.
    #[test]
    fn standard_emoji_split_out_as_whole_clusters() {
        let parts = split_emoji("nice \u{1F44D} work");
        assert!(matches!(parts[0], Segment::Text("nice ")));
        assert!(matches!(parts[1], Segment::Unicode("\u{1F44D}")));
        assert!(matches!(parts[2], Segment::Text(" work")));

        // A ZWJ family sequence is one grapheme and one Twemoji asset, not four emoji.
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        let parts = split_emoji(family);
        assert_eq!(parts.len(), 1, "ZWJ sequence must stay whole");
        assert!(matches!(parts[0], Segment::Unicode(c) if c == family));

        // Skin-tone modifiers likewise.
        let waving = "\u{1F44B}\u{1F3FD}";
        assert!(matches!(split_emoji(waving)[0], Segment::Unicode(c) if c == waving));
    }

    #[test]
    fn twemoji_covers_what_the_picker_offers() {
        for emoji in UNICODE_EMOJI
            .iter()
            .map(|(e, _)| *e)
            .chain(QUICK_REACTIONS.iter().copied())
            // The hover toolbar draws its icons the same way, and a missing asset there
            // would show as an empty box rather than a button.
            .chain([EDIT_ICON, DELETE_ICON, HOME_ICON])
        {
            assert!(twemoji(emoji).is_some(), "no Twemoji asset for {emoji:?}");
        }
    }

    /// The composer holds shortcodes; the wire must carry real emoji.
    #[test]
    fn shortcodes_expand_on_send() {
        assert_eq!(expand_shortcodes("nice :fire: work"), "nice \u{1F525} work");
        assert_eq!(expand_shortcodes(":thumbsup::tada:"), "\u{1F44D}\u{1F389}");
        // Text that merely contains colons is untouched.
        assert_eq!(expand_shortcodes("meet at 10:30"), "meet at 10:30");
        assert_eq!(expand_shortcodes(":definitelynotanemoji:"), ":definitelynotanemoji:");
        // The full Emojibase table, not just the picker's eighteen.
        assert_eq!(expand_shortcodes(":unicorn:"), "\u{1F984}");
        assert_eq!(expand_shortcodes(":pineapple:"), "\u{1F34D}");
        // A real shortcode still resolves after a stray colon. Note `:b:` is itself a
        // real emoji (the B button), so this uses a name that is not one.
        assert_eq!(expand_shortcodes("a:zz:fire:"), "a:zz\u{1F525}");
        // Single-letter shortcodes do exist, and expanding them is correct behaviour.
        assert_eq!(expand_shortcodes(":x:"), "\u{274C}");
        // A custom emoji id must survive: it is not a shortcode.
        let custom = ":01KXEA85RC0N0DRR48GMMY0044:";
        assert_eq!(expand_shortcodes(custom), custom);
    }

    /// Every shortcode the picker can insert has to round-trip back to an emoji we can
    /// actually draw, or picking it would send literal text.
    #[test]
    fn every_shortcode_round_trips() {
        for (emoji, code) in UNICODE_EMOJI {
            let expanded = expand_shortcodes(code);
            assert_ne!(&expanded, code, "{code} is not a real Emojibase name");
            assert!(
                twemoji(&expanded).is_some(),
                "{code} expanded to something undrawable"
            );
            assert_eq!(&expanded, emoji, "{code} expanded to a different emoji");
        }
    }

    #[test]
    fn bare_urls_become_autolinks_but_markdown_links_are_left_alone() {
        assert_eq!(
            autolink("see https://gifbox.me/view/AO_Kyz here"),
            "see <https://gifbox.me/view/AO_Kyz> here"
        );
        // Already a markdown link — wrapping it again would break it.
        assert_eq!(
            autolink("[gif](https://gifbox.me/x)"),
            "[gif](https://gifbox.me/x)"
        );
        // Already an autolink.
        assert_eq!(autolink("<https://a.test>"), "<https://a.test>");
        // Trailing whitespace and newlines survive, so line breaks are not eaten.
        assert_eq!(autolink("a https://b.test\nc"), "a <https://b.test>\nc");
        assert_eq!(autolink("no links here"), "no links here");
    }

    #[test]
    fn only_ulid_shaped_colon_pairs_are_treated_as_emoji() {
        assert!(is_emoji_id("01KXEA85RC0N0DRR48GMMY0044"));
        // Ordinary text that happens to contain colons must not be swallowed.
        assert!(!is_emoji_id(")"));
        assert!(!is_emoji_id("30"));
        assert!(!is_emoji_id("smile"));
        assert!(!is_emoji_id("01KXEA85RC0N0DRR48GMMY004"), "25 chars");
        assert!(!is_emoji_id("01KXEA85RC0N0DRR48GMMY00_4"), "non-alphanumeric");
    }

    #[test]
    fn sizes_are_human_readable() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(2048), "2.0 KB");
        assert_eq!(human_size(5 * 1024 * 1024), "5.0 MB");
    }

    #[test]
    fn unparseable_ids_format_to_nothing_rather_than_a_wrong_time() {
        assert_eq!(format_time("not-an-id"), "");
        assert!(!format_time("01KXE25D4T0TYTP6694FT1GX03").is_empty());
    }
}

/// Offered in the message context menu. Deliberately short — a full emoji picker is a
/// project of its own, and these cover the overwhelming majority of real use.
const QUICK_REACTIONS: &[&str] = &["\u{1F44D}", "\u{1F602}", "\u{2764}", "\u{1F389}", "\u{1F440}"];

/// Icons for the hover toolbar, as emoji so they come from Twemoji rather than a font.
const EDIT_ICON: &str = "\u{270F}";
const DELETE_ICON: &str = "\u{1F5D1}";
/// Same reasoning for the rail's home button.
const HOME_ICON: &str = "\u{1F3E0}";

/// One entry in the rail: the icon, the left-edge pill marking hover and selection, and
/// the air beneath it.
///
/// Discord's pill is nothing at rest, a stub on hover, and full height on the active
/// entry. It is the only thing marking the selection once an icon is a photo rather than a
/// letter, so it earns the animation. `key` only has to be unique within the rail.
///
/// Returns the icon's own response, so callers hang their tooltip and click off it.
fn rail_item(
    ui: &mut egui::Ui,
    key: &str,
    selected: bool,
    icon: impl FnOnce(&mut egui::Ui) -> egui::Response,
) -> egui::Response {
    let response = ui.vertical_centered(icon).inner;
    let target = if selected {
        RAIL_ICON
    } else if response.hovered() {
        RAIL_ICON / 4.0
    } else {
        0.0
    };
    let height = ui.ctx().animate_value_with_time(ui.id().with(key), target, 0.12);
    if height >= 1.0 {
        ui.painter().rect_filled(
            egui::Rect::from_min_size(
                egui::pos2(ui.max_rect().left(), response.rect.center().y - height / 2.0),
                egui::vec2(4.0, height),
            ),
            2u8,
            egui::Color32::WHITE,
        );
    }
    ui.add_space(6.0);
    response
}

/// The small coloured status dot the web client puts beside every name.
fn presence_dot(ui: &mut egui::Ui, presence: Presence) {
    let colour = match presence {
        Presence::Online => egui::Color32::from_rgb(0x3a, 0xbf, 0x7e),
        Presence::Idle => egui::Color32::from_rgb(0xf3, 0x9c, 0x12),
        Presence::Focus => egui::Color32::from_rgb(0x4a, 0x90, 0xd9),
        Presence::Busy => egui::Color32::from_rgb(0xd9, 0x4a, 0x4a),
        Presence::Invisible => egui::Color32::GRAY,
    };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, colour);
}
