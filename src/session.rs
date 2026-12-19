//! Client state and logic with no UI in it.
//!
//! Lifted out of the egui `App` so the GPUI views only render this and send commands. The
//! network thread owns the sockets and pushes [`Update`]s; [`Session::apply`] folds each one
//! in. Nothing here blocks or draws.

use crate::config::Settings;
use crate::db::Db;
use crate::models::{Channel, File, Gif, MemberKey, Message, Presence};
use crate::net::{Command, Update};
use crate::store::{Change, Store, TYPING_TTL};
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Instant;
use tokio::sync::mpsc::UnboundedSender;

/// Messages from one author closer together than this share a header, as in the web client.
const GROUP_GAP_MS: i64 = 420_000;

pub struct Session {
    pub settings: Settings,
    pub store: Store,
    db: Option<Db>,
    out: UnboundedSender<Command>,

    pub logged_in: bool,
    pub logging_in: bool,
    pub login_error: Option<String>,

    pub selected: Option<String>,
    /// Server highlighted in the rail; `None` is home.
    pub rail_server: Option<String>,
    /// Channels with a fetch in flight, so scrolling does not stack duplicate requests.
    pub fetching: HashSet<String>,
    /// Channels the server says have more history behind them.
    pub has_more: HashSet<String>,
    pub status: String,
    pub error: Option<String>,

    /// Files staged by the file picker or a drag-and-drop, sent with the next message.
    pub pending: Vec<PathBuf>,
    pub gif_results: Vec<Gif>,

    /// Channel of the call we are in, if any.
    pub voice_channel: Option<String>,
    pub voice_connecting: bool,
    pub voice_users: Vec<String>,
    pub voice_speaking: Vec<String>,
    pub muted: bool,
}

impl Session {
    pub fn new(settings: Settings, out: UnboundedSender<Command>, db: Option<Db>) -> Self {
        let mut store = Store::default();
        // Cached users make author names resolve before `Ready` lands.
        if let Some(db) = &db {
            for user in db.load_users() {
                store.users.insert(user.id.clone(), user);
            }
        }
        Self {
            settings,
            store,
            db,
            out,
            logged_in: false,
            logging_in: false,
            login_error: None,
            selected: None,
            rail_server: None,
            fetching: HashSet::new(),
            has_more: HashSet::new(),
            status: "connecting…".into(),
            error: None,
            pending: Vec::new(),
            gif_results: Vec::new(),
            voice_channel: None,
            voice_connecting: false,
            voice_users: Vec::new(),
            voice_speaking: Vec::new(),
            muted: false,
        }
    }

    pub fn send(&self, cmd: Command) {
        // A closed channel means the network thread is gone; there is nothing to tell.
        let _ = self.out.send(cmd);
    }

    /// Folds one update from the network thread in. `focused` is whether the window has
    /// focus: a message landing in the open channel of a focused window counts as read.
    pub fn apply(&mut self, update: Update, focused: bool) {
        match update {
            Update::LoggedIn(me) => {
                self.store.me = Some(me.id.clone());
                self.store.users.insert(me.id.clone(), *me);
                self.logged_in = true;
                self.logging_in = false;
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
                // A DM belongs to no server, so home is the view that lists it.
                self.rail_server = None;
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
                // The ack in `select` runs before this page exists, so a channel opened
                // for the first time has to be acked again once it lands.
                if self.selected.as_deref() == Some(channel.as_str()) {
                    self.ack_latest(&channel);
                }
            }
            Update::Event(event) => {
                if let Change::NewMessage { channel, message } = self.store.apply(*event) {
                    let viewing = focused && self.selected.as_deref() == Some(channel.as_str());
                    if viewing {
                        // Reading it as it arrives counts as reading it.
                        self.send(Command::Ack {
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

    /// Starts a login unless one is in flight or a field is empty. Returns whether it
    /// did, so the caller knows to clear the password field.
    pub fn login(&mut self, email: &str, password: &str) -> bool {
        if self.logging_in || email.is_empty() || password.is_empty() {
            return false;
        }
        self.logging_in = true;
        self.login_error = None;
        self.send(Command::Login { email: email.into(), password: password.into() });
        true
    }

    /// Who is in a voice channel, as `(user, muted)`. For the call we are in, LiveKit's
    /// participant list is authoritative: gateway presence can lag it, and misses anyone
    /// who joined before we connected. Our own mute is local, since nobody reports it.
    /// Elsewhere, gateway presence is all there is.
    pub fn voice_occupants(&self, channel: &str) -> Vec<(String, bool)> {
        if self.voice_channel.as_deref() == Some(channel) {
            let me = self.store.me.as_deref();
            return self.voice_users.iter().map(|u| (u.clone(), me == Some(u.as_str()) && self.muted)).collect();
        }
        self.store.voice_members(channel).iter().map(|s| (s.id.clone(), !s.is_publishing)).collect()
    }

    /// Friends and requests, from the relationship list the API keeps on our own user.
    pub fn relations(&self) -> Vec<(String, crate::models::RelationshipStatus)> {
        self.store
            .me
            .as_ref()
            .and_then(|me| self.store.users.get(me))
            .map(|u| u.relations.iter().map(|r| (r.id.clone(), r.status)).collect())
            .unwrap_or_default()
    }

    pub fn select(&mut self, channel: String) {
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
                self.send(Command::FetchMessages {
                    channel: channel.clone(),
                    before: None,
                });
            }
        }
        self.ack_latest(&channel);
        self.selected = Some(channel);
    }

    /// Asks for the page of history before the oldest message held.
    pub fn load_older(&mut self, channel: &str) {
        if !self.fetching.insert(channel.to_owned()) {
            return;
        }
        let before = self
            .store
            .messages
            .get(channel)
            .and_then(|v| v.first())
            .map(|m| m.id.clone());
        self.send(Command::FetchMessages {
            channel: channel.to_owned(),
            before,
        });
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
        // Off the main thread: `show()` can spin a native modal, which must not run inside
        // the UI's own event handling.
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
            self.send(Command::Ack {
                channel: channel.to_owned(),
                message: last,
            });
        }
    }

    fn member_of(&self, channel: &str, user: &str) -> Option<&crate::models::Member> {
        let server = self.store.channels.get(channel)?.server.as_deref()?;
        self.store.members.get(&MemberKey {
            server: server.to_owned(),
            user: user.to_owned(),
        })
    }

    /// Name to show for a message author: server nickname, then display name, then the id.
    pub fn author_label(&self, channel: &str, author: &str) -> String {
        if let Some(nick) = self.member_of(channel, author).and_then(|m| m.nickname.as_deref()) {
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
    pub fn proxy(&self, url: &str) -> String {
        format!(
            "{}/proxy?url={}",
            self.settings.january_url,
            percent_encoding::utf8_percent_encode(url, percent_encoding::NON_ALPHANUMERIC)
        )
    }

    /// `{autumn}/{tag}/{id}` — confirmed against the instance. This Autumn build ignores
    /// resize query params, so images arrive at full size and are scaled when drawn.
    pub fn autumn(&self, file: &File) -> String {
        format!("{}/{}/{}", self.settings.autumn_url, file.tag, file.id)
    }

    /// A custom emoji's image, by id.
    pub fn emoji_url(&self, id: &str) -> String {
        format!("{}/emojis/{id}", self.settings.autumn_url)
    }

    /// Per-server member avatar wins over the account avatar, matching the web client.
    /// Falls back to the server-rendered default, which is public and always resolves.
    pub fn avatar_uri(&self, channel: &str, user: &str) -> String {
        if let Some(file) = self.member_of(channel, user).and_then(|m| m.avatar.as_ref()) {
            return self.autumn(file);
        }
        if let Some(file) = self.store.users.get(user).and_then(|u| u.avatar.as_ref()) {
            return self.autumn(file);
        }
        format!("{}/users/{user}/default_avatar", self.settings.api_url)
    }

    /// The face to show for a direct message, group or note.
    pub fn dm_avatar(&self, channel: &str) -> String {
        let ch: Option<&Channel> = self.store.channels.get(channel);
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

    /// Stoat message text is not quite CommonMark. Two rewrites before rendering:
    ///
    /// * `:<emoji id>:` becomes an inline image from Autumn. The server sends custom
    ///   emoji as bare ids, which would otherwise show as `:01KXEA85RC0N...:`.
    /// * bare URLs become `<autolinks>`. CommonMark only linkifies inside `<>` or
    ///   `[]()`, so a pasted link renders as dead text without this.
    ///
    /// Text inside backticks is left alone, so a URL or a colon-wrapped word in `code`
    /// survives intact.
    pub fn to_markdown(&self, content: &str) -> String {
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
                out.push_str(&crate::text::autolink(&with_emoji));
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
            if crate::text::is_emoji_id(id) {
                let name = self
                    .store
                    .emojis
                    .get(id)
                    .map(|e| e.name.as_str())
                    .unwrap_or("emoji");
                out.push_str(&format!("![{name}]({})", self.emoji_url(id)));
                rest = &after[close + 1..];
            } else {
                out.push(':');
                rest = after;
            }
        }
        out.push_str(rest);
        out
    }

    /// When the earliest current typer in `channel` expires, so the UI can redraw then
    /// without an event to wake it. `None` when nobody is typing.
    pub fn typing_deadline(&self, channel: &str) -> Option<Instant> {
        let now = Instant::now();
        self.store
            .typing
            .get(channel)?
            .values()
            .map(|seen| *seen + TYPING_TTL)
            .filter(|deadline| *deadline > now)
            .min()
    }

    /// A server's members as `(online, offline)`, each `(user id, label, presence)` and
    /// sorted by label, case ignored. Someone online but invisible counts as offline,
    /// which is what everyone else sees too.
    pub fn member_groups(&self, server: &str) -> (Vec<(String, String, Presence)>, Vec<(String, String, Presence)>) {
        let (mut online, mut offline) = (Vec::new(), Vec::new());
        for (key, member) in self.store.members.iter().filter(|(k, _)| k.server == server) {
            let Some(user) = self.store.users.get(&key.user) else { continue };
            let label = member.nickname.clone().unwrap_or_else(|| user.label());
            let presence = user.presence();
            let entry = (key.user.clone(), label, presence);
            if presence == Presence::Invisible { offline.push(entry) } else { online.push(entry) }
        }
        for group in [&mut online, &mut offline] {
            group.sort_by_cached_key(|(_, label, _)| label.to_lowercase());
        }
        (online, offline)
    }

    /// Sends the composer's text, with the staged files when there are any, to the
    /// selected channel. Text alone or files alone are both a message; blank text with no
    /// files is not. Returns whether it sent, so the caller knows to clear the composer.
    pub fn submit(&mut self, text: &str) -> bool {
        let Some(channel) = self.selected.clone() else { return false };
        let text = text.trim();
        if text.is_empty() && self.pending.is_empty() {
            return false;
        }
        let content = crate::text::expand_shortcodes(text);
        let cmd = if self.pending.is_empty() {
            Command::Send { channel, content }
        } else {
            Command::SendFiles { channel, content, paths: std::mem::take(&mut self.pending) }
        };
        self.send(cmd);
        true
    }

    /// The label for a date divider above `id`, when the previous message is from
    /// another local day. Nothing above the first message loaded.
    pub fn day_divider(prev: Option<&str>, id: &str) -> Option<String> {
        let day = |id: &str| {
            crate::models::ulid_millis(id)
                .and_then(chrono::DateTime::from_timestamp_millis)
                .map(|t| t.with_timezone(&chrono::Local).date_naive())
        };
        let (a, b) = (day(prev?)?, day(id)?);
        (a != b).then(|| b.format("%-d %B %Y").to_string())
    }

    /// Whether `msg` starts a new group (draws its own avatar and name) rather than
    /// continuing `prev`'s. The rule is the web client's: same author, same masquerade,
    /// same day, under seven minutes apart, and neither a system message nor a reply.
    pub fn starts_group(prev: Option<&Message>, msg: &Message) -> bool {
        let Some(prev) = prev else {
            return true;
        };
        let time = |m: &Message| {
            crate::models::ulid_millis(&m.id)
                .and_then(chrono::DateTime::from_timestamp_millis)
                .map(|t| t.with_timezone(&chrono::Local))
        };
        let (Some(a), Some(b)) = (time(prev), time(msg)) else {
            return true;
        };
        let mask = |m: &Message| {
            m.masquerade
                .as_ref()
                .map(|q| (q.name.clone(), q.avatar.clone()))
        };
        prev.author != msg.author
            || mask(prev) != mask(msg)
            || prev.system.is_some()
            || msg.system.is_some()
            || !msg.replies.is_empty()
            || (b - a).num_milliseconds().abs() >= GROUP_GAP_MS
            || a.date_naive() != b.date_naive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Settings;
    use crate::models::{Message, MessagesPage};
    use crate::net::{Command, Update};
    use crate::store::TYPING_TTL;
    use std::time::Instant;
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

    fn session() -> (Session, UnboundedReceiver<Command>) {
        let (tx, rx) = unbounded_channel();
        (Session::new(Settings::default(), tx, None), rx)
    }

    fn page(json: &str) -> Box<MessagesPage> {
        Box::new(serde_json::from_str(json).expect("page should parse"))
    }

    fn drain(rx: &mut UnboundedReceiver<Command>) -> Vec<Command> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    /// A ULID whose timestamp is `ms`, so grouping tests can place messages in time.
    fn ulid_at(ms: i64) -> String {
        const ALPHABET: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
        let mut time = String::new();
        let mut v = ms;
        for _ in 0..10 {
            time.insert(0, ALPHABET[(v % 32) as usize] as char);
            v /= 32;
        }
        time + "0000000000000000"
    }

    fn msg(author: &str, ms: i64) -> Message {
        serde_json::from_value(serde_json::json!({
            "_id": ulid_at(ms), "channel": "01CH", "author": author,
        }))
        .expect("message should parse")
    }

    #[test]
    fn select_fetches_once() {
        let (mut s, mut rx) = session();
        s.select("01CH".into());
        s.select("01CH".into());
        let fetches: Vec<_> = drain(&mut rx)
            .into_iter()
            .filter(|c| matches!(c, Command::FetchMessages { channel, before: None } if channel == "01CH"))
            .collect();
        assert_eq!(fetches.len(), 1);
    }

    #[test]
    fn messages_page_clears_fetching_and_tracks_more() {
        let (mut s, _rx) = session();
        s.select("01CH".into());
        assert!(s.fetching.contains("01CH"));
        let json = r#"{"messages":[{"_id":"01MSG0000000000000000000000","channel":"01CH","author":"01A"}]}"#;
        s.apply(Update::Messages { channel: "01CH".into(), page: page(json), more: true }, true);
        assert!(!s.fetching.contains("01CH"));
        assert!(s.has_more.contains("01CH"));
        s.apply(Update::Messages { channel: "01CH".into(), page: page(json), more: false }, true);
        assert!(!s.has_more.contains("01CH"));
    }

    #[test]
    fn logged_out_resets() {
        let (mut s, _rx) = session();
        s.logged_in = true;
        s.store.ready = true;
        s.selected = Some("01CH".into());
        s.apply(Update::LoggedOut, true);
        assert!(!s.logged_in);
        assert_eq!(s.selected, None);
        assert!(!s.store.ready);
    }

    #[test]
    fn login_needs_both_fields_and_sends_once() {
        let (mut s, mut rx) = session();
        assert!(!s.login("a@b.c", ""));
        assert!(!s.login("", "pw"));
        assert!(drain(&mut rx).is_empty());
        s.login_error = Some("old".into());
        assert!(s.login("a@b.c", "pw"));
        assert!(s.logging_in);
        assert_eq!(s.login_error, None);
        assert!(matches!(&drain(&mut rx)[..], [Command::Login { email, password }] if email == "a@b.c" && password == "pw"));
        // A second Enter while the first attempt is in flight does nothing.
        assert!(!s.login("a@b.c", "pw"));
        assert!(drain(&mut rx).is_empty());
    }

    #[test]
    fn own_mute_shows_only_in_joined_call() {
        let (mut s, _rx) = session();
        s.store.me = Some("me".into());
        s.voice_channel = Some("call".into());
        s.voice_users = vec!["me".into(), "ann".into()];
        s.muted = true;
        assert_eq!(s.voice_occupants("call"), vec![("me".to_string(), true), ("ann".to_string(), false)]);

        let state = |id: &str, publishing: bool| -> crate::models::VoiceState {
            serde_json::from_value(serde_json::json!({ "id": id, "is_publishing": publishing })).unwrap()
        };
        s.store.voice.insert(
            "other".into(),
            [("bo".to_string(), state("bo", true)), ("cy".to_string(), state("cy", false))].into(),
        );
        // Elsewhere the gateway decides, and our local mute does not leak into it.
        assert_eq!(s.voice_occupants("other"), vec![("bo".to_string(), false), ("cy".to_string(), true)]);
    }

    #[test]
    fn relations_read_from_own_user() {
        let (mut s, _rx) = session();
        assert!(s.relations().is_empty());
        let me: crate::models::User = serde_json::from_value(serde_json::json!({
            "_id": "me", "username": "me", "discriminator": "0001", "relationship": "User", "online": true,
            "relations": [{ "_id": "ann", "status": "Friend" }, { "_id": "bo", "status": "Incoming" }]
        }))
        .unwrap();
        s.store.users.insert("me".into(), me);
        s.store.me = Some("me".into());
        use crate::models::RelationshipStatus as R;
        assert_eq!(s.relations(), vec![("ann".to_string(), R::Friend), ("bo".to_string(), R::Incoming)]);
    }

    #[test]
    fn member_groups_split_and_sort() {
        let (mut s, _rx) = session();
        let mut user = |id: &str, name: &str, online: bool, presence: Option<&str>| {
            let mut u = serde_json::json!({ "_id": id, "username": name, "discriminator": "0001", "relationship": "None", "online": online });
            if let Some(p) = presence {
                u["status"] = serde_json::json!({ "presence": p });
            }
            let u: crate::models::User = serde_json::from_value(u).unwrap();
            s.store.users.insert(id.into(), u);
            let m: crate::models::Member = serde_json::from_value(serde_json::json!({
                "_id": { "server": "SV", "user": id }, "joined_at": "2026-01-01T00:00:00Z"
            }))
            .unwrap();
            s.store.members.insert(m.id.clone(), m);
        };
        user("b", "bob", true, None);
        user("a", "Alice", true, Some("Invisible"));
        user("c", "carol", false, None);
        let ids = |g: Vec<(String, String, Presence)>| g.into_iter().map(|(_, label, _)| label).collect::<Vec<_>>();
        let (online, offline) = s.member_groups("SV");
        assert_eq!(ids(online), ["bob"]);
        assert_eq!(ids(offline), ["Alice", "carol"]);
        assert!(s.member_groups("other").0.is_empty());
    }

    #[test]
    fn submit_needs_text_or_files_and_takes_pending() {
        let (mut s, mut rx) = session();
        assert!(!s.submit("hi"), "nothing selected");
        s.selected = Some("01CH".into());
        assert!(!s.submit("  \n "), "blank text and no files");
        assert!(s.submit(" :fire: "));
        assert!(matches!(&drain(&mut rx)[..], [Command::Send { channel, content }] if channel == "01CH" && content == "\u{1F525}"));
        s.pending.push("/tmp/a.png".into());
        assert!(s.submit(""), "a file alone is a message");
        assert!(matches!(&drain(&mut rx)[..], [Command::SendFiles { content, paths, .. }] if content.is_empty() && paths.len() == 1));
        assert!(s.pending.is_empty());
    }

    #[test]
    fn day_divider_only_between_days() {
        // Noon UTC on 4 and 5 August 2026: the same calendar day in any European zone.
        let (d4, d5) = (1_785_844_800_000, 1_785_931_200_000);
        assert_eq!(Session::day_divider(None, &ulid_at(d4)), None);
        assert_eq!(Session::day_divider(Some(&ulid_at(d4)), &ulid_at(d4 + 60_000)), None);
        assert_eq!(Session::day_divider(Some(&ulid_at(d4)), &ulid_at(d5)).as_deref(), Some("5 August 2026"));
    }

    #[test]
    fn typing_expires_without_events() {
        let (mut s, _rx) = session();
        let event = serde_json::from_str(r#"{"type":"ChannelStartTyping","id":"01CH","user":"01OTHER"}"#)
            .expect("event should parse");
        let before = Instant::now();
        s.apply(Update::Event(Box::new(event)), true);
        let t = s.typing_deadline("01CH").expect("someone is typing");
        assert!(t > before && t <= Instant::now() + TYPING_TTL);

        // Nothing else arrives; once the entry is a full TTL old it must be gone.
        s.store
            .typing
            .get_mut("01CH")
            .unwrap()
            .insert("01OTHER".into(), Instant::now() - TYPING_TTL);
        assert_eq!(s.typing_deadline("01CH"), None);
        assert!(s.store.typing_in("01CH").is_empty());
    }

    #[test]
    fn reconnect_keeps_selection_and_dedupes() {
        let (mut s, _rx) = session();
        s.select("01CH".into());
        let json = r#"{"messages":[{"_id":"01MSG0000000000000000000000","channel":"01CH","author":"01A"}]}"#;
        s.apply(Update::Messages { channel: "01CH".into(), page: page(json), more: false }, true);
        s.apply(Update::Disconnected("socket closed".into()), true);
        s.apply(Update::Connected, true);
        s.apply(Update::Messages { channel: "01CH".into(), page: page(json), more: false }, true);
        assert_eq!(s.selected.as_deref(), Some("01CH"));
        assert_eq!(s.store.messages["01CH"].len(), 1);
        assert_eq!(s.status, "connected");
    }

    #[test]
    fn starts_group_rules() {
        let t0 = 1_780_000_000_000; // mid-afternoon UTC, well clear of any local midnight edge below
        let a = msg("01A", t0);
        assert!(Session::starts_group(None, &a), "first message heads a group");
        assert!(!Session::starts_group(Some(&a), &msg("01A", t0 + 60_000)), "same author, a minute later");
        assert!(Session::starts_group(Some(&a), &msg("01B", t0 + 60_000)), "different author");
        assert!(Session::starts_group(Some(&a), &msg("01A", t0 + 420_000)), "7 minutes is the cut-off");
        assert!(!Session::starts_group(Some(&a), &msg("01A", t0 + 419_999)), "just under 7 minutes");

        let mut replying = msg("01A", t0 + 1_000);
        replying.replies = vec!["01X".into()];
        assert!(Session::starts_group(Some(&a), &replying), "a reply always heads a group");

        // Two minutes apart but either side of local midnight: a new day is a new group.
        let midnight = chrono::Local::now()
            .date_naive()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_local_timezone(chrono::Local)
            .earliest()
            .unwrap()
            .timestamp_millis();
        let late = msg("01A", midnight - 60_000);
        assert!(Session::starts_group(Some(&late), &msg("01A", midnight + 60_000)), "day changed");
    }
}
