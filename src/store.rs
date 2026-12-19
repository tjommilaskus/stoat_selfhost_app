//! In-memory client state, mutated only by gateway events.
//!
//! Slice 4 adds the sqlite mirror; the shape here is what gets persisted, so keep the
//! collections keyed by id rather than ordered.

use crate::models::*;
use crate::ws::Event;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// How long a typing indicator survives without a refresh. The gateway sends
/// `ChannelStopTyping`, but a client that drops mid-sentence never sends one, so the
/// indicator has to be able to expire on its own.
pub const TYPING_TTL: Duration = Duration::from_secs(5);

#[derive(Debug, Default)]
pub struct Store {
    pub me: Option<String>,
    pub users: HashMap<String, User>,
    pub servers: HashMap<String, Server>,
    pub channels: HashMap<String, Channel>,
    pub members: HashMap<MemberKey, Member>,
    pub emojis: HashMap<String, Emoji>,
    /// Recent messages per channel, oldest first. Message ids are ULIDs, so id order is
    /// send order and no timestamp parsing is needed to sort.
    pub messages: HashMap<String, Vec<Message>>,
    /// Users currently typing per channel, with the last time they said so.
    pub typing: HashMap<String, HashMap<String, Instant>>,
    /// Last message id the local user has acked per channel, from `ChannelAck`.
    pub acked: HashMap<String, String>,
    /// Who is in each voice channel, keyed by channel then user. Driven entirely by
    /// gateway events, so it is correct even for calls this client has not joined.
    pub voice: HashMap<String, HashMap<String, VoiceState>>,
    /// True once `Ready` has landed; the UI shows a connecting state until then.
    pub ready: bool,
}

/// What changed, so the UI can decide whether a repaint is worth it.
#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    /// Nothing the UI renders (a `Pong`, or an event for an unknown channel).
    Nothing,
    /// Redraw, but no new message arrived.
    Redraw,
    /// A message the user has not seen landed in this channel — the notification trigger.
    NewMessage { channel: String, message: String },
}

impl Store {
    /// Folds one gateway event into the state and reports whether the UI needs to react.
    pub fn apply(&mut self, event: Event) -> Change {
        match event {
            Event::Authenticated | Event::Pong { .. } => Change::Nothing,

            Event::Ready {
                users,
                servers,
                channels,
                members,
                emojis,
                voice_states,
            } => {
                // Ready is a full snapshot: replace rather than merge, so entities removed
                // while disconnected do not linger.
                self.users = users.into_iter().map(|u| (u.id.clone(), u)).collect();
                self.servers = servers.into_iter().map(|s| (s.id.clone(), s)).collect();
                self.channels = channels.into_iter().map(|c| (c.id.clone(), c)).collect();
                self.members = members.into_iter().map(|m| (m.id.clone(), m)).collect();
                self.emojis = emojis.into_iter().map(|e| (e.id.clone(), e)).collect();
                self.typing.clear();
                // Seeds calls that were already running before we connected; the
                // VoiceChannel* events only report people who arrive afterwards.
                self.voice = voice_states
                    .into_iter()
                    .map(|channel| {
                        let members = channel
                            .participants
                            .into_iter()
                            .map(|p| (p.id.clone(), p))
                            .collect();
                        (channel.id, members)
                    })
                    .collect();
                self.ready = true;
                Change::Redraw
            }

            Event::Message(msg) => {
                // The author stops "typing" the instant their message lands.
                if let Some(set) = self.typing.get_mut(&msg.channel) {
                    set.remove(&msg.author);
                }
                if let Some(ch) = self.channels.get_mut(&msg.channel) {
                    ch.last_message_id = Some(msg.id.clone());
                }
                let (channel, message) = (msg.channel.clone(), msg.id.clone());
                let own = self.me.as_deref() == Some(msg.author.as_str());
                self.insert_message(msg);
                if own {
                    Change::Redraw
                } else {
                    Change::NewMessage { channel, message }
                }
            }

            Event::MessageUpdate { id, channel, data } => match self.message_mut(&channel, &id) {
                Some(m) => {
                    m.apply(data);
                    Change::Redraw
                }
                // An edit to a message outside the loaded window: the paginated fetch
                // will pick up the current content when the user scrolls to it.
                None => Change::Nothing,
            },

            Event::MessageAppend {
                id,
                channel,
                append,
            } => match self.message_mut(&channel, &id) {
                Some(m) => {
                    m.embeds.extend(append.embeds.into_iter().flatten());
                    Change::Redraw
                }
                None => Change::Nothing,
            },

            Event::MessageDelete { id, channel } => {
                let removed = self
                    .messages
                    .get_mut(&channel)
                    .is_some_and(|v| v.iter().position(|m| m.id == id).is_some_and(|i| {
                        v.remove(i);
                        true
                    }));
                if removed { Change::Redraw } else { Change::Nothing }
            }

            Event::BulkMessageDelete { channel, ids } => {
                let ids: HashSet<_> = ids.into_iter().collect();
                match self.messages.get_mut(&channel) {
                    Some(v) => {
                        let before = v.len();
                        v.retain(|m| !ids.contains(&m.id));
                        if v.len() == before { Change::Nothing } else { Change::Redraw }
                    }
                    None => Change::Nothing,
                }
            }

            Event::MessageReact {
                id,
                channel_id,
                user_id,
                emoji_id,
            } => match self.message_mut(&channel_id, &id) {
                Some(m) => {
                    let users = m.reactions.entry(emoji_id).or_default();
                    if !users.contains(&user_id) {
                        users.push(user_id);
                    }
                    Change::Redraw
                }
                None => Change::Nothing,
            },

            Event::MessageUnreact {
                id,
                channel_id,
                user_id,
                emoji_id,
            } => match self.message_mut(&channel_id, &id) {
                Some(m) => {
                    if let Some(users) = m.reactions.get_mut(&emoji_id) {
                        users.retain(|u| *u != user_id);
                        if users.is_empty() {
                            m.reactions.remove(&emoji_id);
                        }
                    }
                    Change::Redraw
                }
                None => Change::Nothing,
            },

            Event::MessageRemoveReaction {
                id,
                channel_id,
                emoji_id,
            } => match self.message_mut(&channel_id, &id) {
                Some(m) => {
                    m.reactions.remove(&emoji_id);
                    Change::Redraw
                }
                None => Change::Nothing,
            },

            Event::ChannelCreate(ch) => {
                self.channels.insert(ch.id.clone(), ch);
                Change::Redraw
            }

            Event::ChannelUpdate { id, data, clear } => match self.channels.get_mut(&id) {
                Some(ch) => {
                    ch.apply(data, &clear);
                    Change::Redraw
                }
                None => Change::Nothing,
            },

            Event::ChannelDelete { id } => {
                self.messages.remove(&id);
                self.typing.remove(&id);
                self.acked.remove(&id);
                if self.channels.remove(&id).is_some() { Change::Redraw } else { Change::Nothing }
            }

            Event::ChannelGroupJoin { id, user } => {
                if let Some(ch) = self.channels.get_mut(&id)
                    && !ch.recipients.contains(&user)
                {
                    ch.recipients.push(user);
                }
                Change::Redraw
            }

            Event::ChannelGroupLeave { id, user } => {
                if let Some(ch) = self.channels.get_mut(&id) {
                    ch.recipients.retain(|u| *u != user);
                }
                Change::Redraw
            }

            Event::ChannelStartTyping { id, user } => {
                self.typing.entry(id).or_default().insert(user, Instant::now());
                Change::Redraw
            }

            Event::ChannelStopTyping { id, user } => {
                if let Some(set) = self.typing.get_mut(&id) {
                    set.remove(&user);
                }
                Change::Redraw
            }

            // Acks for other sessions of the same account still move our read state.
            Event::ChannelAck { id, message_id, .. } => {
                self.acked.insert(id, message_id);
                Change::Redraw
            }

            Event::ServerCreate {
                server, channels, ..
            } => {
                self.servers.insert(server.id.clone(), server);
                for ch in channels {
                    self.channels.insert(ch.id.clone(), ch);
                }
                Change::Redraw
            }

            Event::ServerUpdate { id, data, clear } => match self.servers.get_mut(&id) {
                Some(s) => {
                    s.apply(data, &clear);
                    Change::Redraw
                }
                None => Change::Nothing,
            },

            Event::ServerDelete { id } => {
                // Drop the server's channels too, otherwise they orphan in the sidebar.
                let owned: Vec<String> = self
                    .channels
                    .values()
                    .filter(|c| c.server.as_deref() == Some(id.as_str()))
                    .map(|c| c.id.clone())
                    .collect();
                for cid in owned {
                    self.channels.remove(&cid);
                    self.messages.remove(&cid);
                    self.typing.remove(&cid);
                    self.acked.remove(&cid);
                }
                self.members.retain(|k, _| k.server != id);
                if self.servers.remove(&id).is_some() { Change::Redraw } else { Change::Nothing }
            }

            Event::ServerRoleUpdate {
                id,
                role_id,
                data,
                clear,
            } => match self.servers.get_mut(&id) {
                Some(s) => {
                    match s.roles.get_mut(&role_id) {
                        Some(role) => role.apply(data, &clear),
                        // A role created while we were connected arrives as an update
                        // against a role we have never seen.
                        None => {
                            s.roles.insert(
                                role_id,
                                Role {
                                    name: data.name.unwrap_or_default(),
                                    permissions: data.permissions.unwrap_or_default(),
                                    colour: data.colour,
                                    hoist: data.hoist.unwrap_or_default(),
                                    rank: data.rank.unwrap_or_default(),
                                },
                            );
                        }
                    }
                    Change::Redraw
                }
                None => Change::Nothing,
            },

            Event::ServerRoleDelete { id, role_id } => {
                if let Some(s) = self.servers.get_mut(&id) {
                    s.roles.remove(&role_id);
                }
                for m in self.members.values_mut() {
                    m.roles.retain(|r| *r != role_id);
                }
                Change::Redraw
            }

            Event::ServerMemberJoin { id, user } => {
                self.members.insert(
                    MemberKey {
                        server: id.clone(),
                        user: user.clone(),
                    },
                    Member {
                        id: MemberKey { server: id, user },
                        joined_at: String::new(),
                        nickname: None,
                        pronouns: None,
                        avatar: None,
                        roles: Vec::new(),
                        timeout: None,
                    },
                );
                Change::Redraw
            }

            Event::ServerMemberLeave { id, user } => {
                self.members.remove(&MemberKey { server: id, user });
                Change::Redraw
            }

            Event::ServerMemberUpdate { id, data, clear } => match self.members.get_mut(&id) {
                Some(m) => {
                    m.apply(data, &clear);
                    Change::Redraw
                }
                None => Change::Nothing,
            },

            Event::UserUpdate { id, data, clear } => match self.users.get_mut(&id) {
                Some(u) => {
                    u.apply(data, &clear);
                    Change::Redraw
                }
                None => Change::Nothing,
            },

            Event::UserRelationship { user, .. } => {
                self.users.insert(user.id.clone(), user);
                Change::Redraw
            }

            Event::VoiceChannelJoin { id, state } => {
                self.voice
                    .entry(id)
                    .or_default()
                    .insert(state.id.clone(), state);
                Change::Redraw
            }

            Event::VoiceChannelLeave { id, user } => {
                if let Some(channel) = self.voice.get_mut(&id) {
                    channel.remove(&user);
                    if channel.is_empty() {
                        self.voice.remove(&id);
                    }
                }
                Change::Redraw
            }

            Event::UserVoiceStateUpdate {
                id,
                channel_id,
                data,
            } => {
                match self.voice.get_mut(&channel_id).and_then(|c| c.get_mut(&id)) {
                    Some(state) => state.apply(data),
                    None => return Change::Nothing,
                }
                Change::Redraw
            }

            Event::EmojiCreate(e) => {
                self.emojis.insert(e.id.clone(), e);
                Change::Redraw
            }

            Event::EmojiDelete { id } => {
                self.emojis.remove(&id);
                Change::Redraw
            }

            // Logout and Error are connection-level; the reconnect loop handles them.
            Event::Logout | Event::Error { .. } => Change::Nothing,

            Event::Unknown => Change::Nothing,
        }
    }

    /// Inserts keeping the per-channel vec sorted by id, and de-duplicates: the gateway
    /// can deliver a message we already fetched over REST.
    pub fn insert_message(&mut self, msg: Message) {
        let list = self.messages.entry(msg.channel.clone()).or_default();
        match list.binary_search_by(|m| m.id.cmp(&msg.id)) {
            Ok(i) => list[i] = msg,
            Err(i) => list.insert(i, msg),
        }
    }

    fn message_mut(&mut self, channel: &str, id: &str) -> Option<&mut Message> {
        self.messages
            .get_mut(channel)?
            .iter_mut()
            .find(|m| m.id == id)
    }

    /// Users currently sitting in a voice channel, whether or not we are in it.
    pub fn voice_members(&self, channel: &str) -> Vec<&VoiceState> {
        let mut out: Vec<&VoiceState> = self
            .voice
            .get(channel)
            .into_iter()
            .flat_map(|c| c.values())
            .collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    /// Who is currently typing in a channel, dropping entries that have gone stale.
    pub fn typing_in(&self, channel: &str) -> Vec<&str> {
        let now = Instant::now();
        self.typing
            .get(channel)
            .into_iter()
            .flatten()
            .filter(|(_, seen)| now.duration_since(**seen) < TYPING_TTL)
            .map(|(user, _)| user.as_str())
            .collect()
    }

    /// A channel is unread when its newest message is past the last ack.
    pub fn is_unread(&self, channel_id: &str) -> bool {
        let Some(ch) = self.channels.get(channel_id) else {
            return false;
        };
        let Some(last) = ch.last_message_id.as_deref() else {
            return false;
        };
        match self.acked.get(channel_id) {
            Some(acked) => last > acked.as_str(),
            None => true,
        }
    }

    /// Folds a REST history page in. The page carries the authors, which matters for
    /// people who were not in the `Ready` snapshot.
    pub fn absorb(&mut self, page: MessagesPage) {
        for u in page.users {
            self.users.entry(u.id.clone()).or_insert(u);
        }
        for m in page.members {
            self.members.entry(m.id.clone()).or_insert(m);
        }
        for msg in page.messages {
            self.insert_message(msg);
        }
    }

    /// DMs, groups and saved notes, most recently active first, as
    /// `(channel id, label, unread)`.
    pub fn direct_channels(&self) -> Vec<(String, String, bool)> {
        let mut out: Vec<(String, String, bool)> = self
            .channels
            .values()
            .filter(|c| {
                matches!(
                    c.kind,
                    ChannelKind::DirectMessage | ChannelKind::Group | ChannelKind::SavedMessages
                )
            })
            .map(|c| (c.id.clone(), self.channel_label(c), self.is_unread(&c.id)))
            .collect();
        // last_message_id is a ULID, so descending id order is most-recent-first.
        out.sort_by(|a, b| {
            let key = |id: &str| {
                self.channels
                    .get(id)
                    .and_then(|c| c.last_message_id.clone())
                    .unwrap_or_default()
            };
            key(&b.0).cmp(&key(&a.0))
        });
        out
    }

    /// A DM has no name of its own — it shows as whoever is on the other end.
    pub fn channel_label(&self, channel: &Channel) -> String {
        match channel.kind {
            ChannelKind::SavedMessages => "Saved Notes".into(),
            ChannelKind::DirectMessage => channel
                .recipients
                .iter()
                .find(|id| Some(id.as_str()) != self.me.as_deref())
                .and_then(|id| self.users.get(id))
                .map(|u| u.label())
                // Falls back to our own name in a self-DM, which is correct.
                .unwrap_or_else(|| "Direct message".into()),
            _ => channel
                .name
                .clone()
                .unwrap_or_else(|| channel.id.clone()),
        }
    }

    /// Text channels of a server, in the server's declared order.
    pub fn server_channels(&self, server_id: &str) -> Vec<&Channel> {
        self.servers
            .get(server_id)
            .into_iter()
            .flat_map(|s| s.channels.iter())
            .filter_map(|id| self.channels.get(id))
            .filter(|c| c.is_conversation())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(json: &str) -> Event {
        serde_json::from_str(json).expect("event should parse")
    }

    fn store_with_channel() -> Store {
        let mut s = Store::default();
        s.me = Some("01ME".into());
        s.apply(ev(
            r#"{"type":"Ready","users":[],"servers":[],
                "channels":[{"channel_type":"TextChannel","_id":"01CH","server":"01SV","name":"general"}],
                "members":[],"emojis":[]}"#,
        ));
        s
    }

    #[test]
    fn ready_replaces_state_and_marks_connected() {
        let s = store_with_channel();
        assert!(s.ready);
        assert_eq!(s.channels["01CH"].kind, ChannelKind::TextChannel);
        assert_eq!(s.channels["01CH"].server.as_deref(), Some("01SV"));
    }

    #[test]
    fn incoming_message_is_new_but_our_own_echo_is_not() {
        let mut s = store_with_channel();
        let change = s.apply(ev(
            r#"{"type":"Message","_id":"01M1","channel":"01CH","author":"01OTHER","content":"hi"}"#,
        ));
        assert_eq!(
            change,
            Change::NewMessage {
                channel: "01CH".into(),
                message: "01M1".into()
            }
        );
        // Our own message must never raise a notification.
        let change = s.apply(ev(
            r#"{"type":"Message","_id":"01M2","channel":"01CH","author":"01ME","content":"yo"}"#,
        ));
        assert_eq!(change, Change::Redraw);
        assert_eq!(s.messages["01CH"].len(), 2);
        // last_message_id tracks the newest arrival, which is what unread reads from.
        assert_eq!(s.channels["01CH"].last_message_id.as_deref(), Some("01M2"));
    }

    #[test]
    fn messages_stay_id_ordered_and_deduplicate() {
        let mut s = store_with_channel();
        for id in ["01M3", "01M1", "01M2", "01M1"] {
            s.apply(ev(&format!(
                r#"{{"type":"Message","_id":"{id}","channel":"01CH","author":"01OTHER"}}"#
            )));
        }
        let ids: Vec<&str> = s.messages["01CH"].iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["01M1", "01M2", "01M3"]);
    }

    #[test]
    fn edit_merges_and_delete_removes() {
        let mut s = store_with_channel();
        s.apply(ev(
            r#"{"type":"Message","_id":"01M1","channel":"01CH","author":"01OTHER","content":"before"}"#,
        ));
        s.apply(ev(
            r#"{"type":"MessageUpdate","id":"01M1","channel":"01CH",
                "data":{"content":"after","edited":"2026-08-03T12:00:00Z"}}"#,
        ));
        let m = &s.messages["01CH"][0];
        assert_eq!(m.content.as_deref(), Some("after"));
        assert_eq!(m.edited.as_deref(), Some("2026-08-03T12:00:00Z"));

        s.apply(ev(r#"{"type":"MessageDelete","id":"01M1","channel":"01CH"}"#));
        assert!(s.messages["01CH"].is_empty());
    }

    #[test]
    fn reactions_add_remove_and_clean_up_empty_entries() {
        let mut s = store_with_channel();
        s.apply(ev(
            r#"{"type":"Message","_id":"01M1","channel":"01CH","author":"01OTHER"}"#,
        ));
        let react = r#"{"type":"MessageReact","id":"01M1","channel_id":"01CH","user_id":"01U","emoji_id":"01E"}"#;
        s.apply(ev(react));
        s.apply(ev(react)); // duplicate must not double-count
        assert_eq!(s.messages["01CH"][0].reactions["01E"], vec!["01U"]);

        s.apply(ev(
            r#"{"type":"MessageUnreact","id":"01M1","channel_id":"01CH","user_id":"01U","emoji_id":"01E"}"#,
        ));
        // The emoji key goes away entirely, so no empty reaction chip is rendered.
        assert!(s.messages["01CH"][0].reactions.is_empty());
    }

    /// `Ready.voice_states`, captured live with a participant already in the call. Without
    /// this seeding, someone sitting in a call stays invisible until they move.
    #[test]
    fn ready_seeds_calls_already_in_progress() {
        let mut s = Store::default();
        s.apply(ev(
            r#"{"type":"Ready","users":[],"servers":[],"channels":[],"members":[],"emojis":[],
                "voice_states":[{"id":"01CH","participants":[
                    {"id":"01PER","joined_at":"2026-08-03T19:10:20.000Z","is_receiving":true,
                     "is_publishing":false,"screensharing":false,"camera":false}]}]}"#,
        ));
        let members = s.voice_members("01CH");
        assert_eq!(members.len(), 1);
        assert_eq!(members[0].id, "01PER");

        // A reconnect with an empty list must clear stale occupancy.
        s.apply(ev(
            r#"{"type":"Ready","users":[],"servers":[],"channels":[],"members":[],"emojis":[]}"#,
        ));
        assert!(s.voice_members("01CH").is_empty());
    }

    /// Exact frames captured from the live gateway on joining a call.
    #[test]
    fn voice_presence_tracks_join_update_and_leave() {
        let mut s = store_with_channel();
        s.apply(ev(
            r#"{"type":"VoiceChannelJoin","id":"01CH","state":{"id":"01U",
                "joined_at":"2026-08-03T18:47:59.000Z","is_receiving":true,
                "is_publishing":false,"screensharing":false,"camera":false}}"#,
        ));
        assert_eq!(s.voice_members("01CH").len(), 1);
        assert!(!s.voice_members("01CH")[0].is_publishing);

        // Only the changed flag is sent; the rest must survive.
        s.apply(ev(
            r#"{"type":"UserVoiceStateUpdate","id":"01U","channel_id":"01CH",
                "data":{"is_publishing":true}}"#,
        ));
        let state = s.voice_members("01CH")[0];
        assert!(state.is_publishing);
        assert!(state.is_receiving, "untouched flags must not be reset");

        s.apply(ev(r#"{"type":"VoiceChannelLeave","id":"01CH","user":"01U"}"#));
        assert!(s.voice_members("01CH").is_empty());
        assert!(!s.voice.contains_key("01CH"), "empty channel entry is dropped");
    }

    #[test]
    fn typing_clears_when_the_author_sends() {
        let mut s = store_with_channel();
        s.apply(ev(
            r#"{"type":"ChannelStartTyping","id":"01CH","user":"01OTHER"}"#,
        ));
        assert!(s.typing["01CH"].contains_key("01OTHER"));
        assert_eq!(s.typing_in("01CH"), ["01OTHER"]);
        s.apply(ev(
            r#"{"type":"Message","_id":"01M1","channel":"01CH","author":"01OTHER"}"#,
        ));
        assert!(s.typing["01CH"].is_empty());
    }

    #[test]
    fn unread_tracks_acks() {
        let mut s = store_with_channel();
        assert!(!s.is_unread("01CH")); // no messages yet
        s.apply(ev(
            r#"{"type":"Message","_id":"01M1","channel":"01CH","author":"01OTHER"}"#,
        ));
        assert!(s.is_unread("01CH"));
        s.apply(ev(
            r#"{"type":"ChannelAck","id":"01CH","user":"01ME","message_id":"01M1"}"#,
        ));
        assert!(!s.is_unread("01CH"));
        // A newer message re-flags it.
        s.apply(ev(
            r#"{"type":"Message","_id":"01M2","channel":"01CH","author":"01OTHER"}"#,
        ));
        assert!(s.is_unread("01CH"));
    }

    #[test]
    fn deleting_a_server_takes_its_channels_and_members_with_it() {
        let mut s = store_with_channel();
        s.apply(ev(
            r#"{"type":"Ready","users":[],
                "servers":[{"_id":"01SV","owner":"01ME","name":"home","channels":["01CH"],"default_permissions":0}],
                "channels":[{"channel_type":"TextChannel","_id":"01CH","server":"01SV","name":"general"}],
                "members":[{"_id":{"server":"01SV","user":"01ME"},"joined_at":"2026-01-01T00:00:00Z"}],
                "emojis":[]}"#,
        ));
        assert_eq!(s.server_channels("01SV").len(), 1);
        s.apply(ev(r#"{"type":"ServerDelete","id":"01SV"}"#));
        assert!(s.servers.is_empty());
        assert!(s.channels.is_empty(), "channels must not orphan");
        assert!(s.members.is_empty(), "members must not orphan");
    }

    #[test]
    fn partial_update_leaves_untouched_fields_alone_and_clear_nulls_them() {
        let mut s = store_with_channel();
        s.apply(ev(
            r#"{"type":"ChannelUpdate","id":"01CH","data":{"description":"the main channel"},"clear":[]}"#,
        ));
        let ch = &s.channels["01CH"];
        assert_eq!(ch.name.as_deref(), Some("general"), "name must survive");
        assert_eq!(ch.description.as_deref(), Some("the main channel"));

        s.apply(ev(
            r#"{"type":"ChannelUpdate","id":"01CH","data":{},"clear":["Description"]}"#,
        ));
        assert_eq!(s.channels["01CH"].description, None);
        assert_eq!(s.channels["01CH"].name.as_deref(), Some("general"));

        // An unrecognised clear target is ignored instead of killing the connection.
        s.apply(ev(
            r#"{"type":"ChannelUpdate","id":"01CH","data":{},"clear":["SomethingFromTheFuture"]}"#,
        ));
        assert_eq!(s.channels["01CH"].name.as_deref(), Some("general"));
    }
}
