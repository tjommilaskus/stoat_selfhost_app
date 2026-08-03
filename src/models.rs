//! Serde types hand-written against `spec/openapi-0.14.3.json` (Stoat API 0.14.3).
//!
//! Every type carries the JSON pointer of the schema it mirrors. Unknown fields are
//! ignored by default, so additive server changes do not break deserialization; the
//! things that *would* break are the tagged enums, which the tests at the bottom pin.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// A plain string enum that degrades unknown values to `Unknown` instead of failing.
///
/// Gateway frames are a trust boundary: one unrecognised `clear` entry or channel type
/// must not abort deserialization of the frame that carries it and take the connection
/// down with it. `#[serde(other)]` cannot do this — serde only allows it on internally
/// or adjacently tagged enums, and these are bare strings.
macro_rules! tolerant_enum {
    ($(#[$meta:meta])* $name:ident { $($variant:ident),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum $name { $($variant,)* Unknown }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                Ok(match <std::borrow::Cow<'_, str> as Deserialize>::deserialize(d)?.as_ref() {
                    $(stringify!($variant) => Self::$variant,)*
                    _ => Self::Unknown,
                })
            }
        }
    };
}

/// Applies a `Partial*` payload from an `*Update` gateway event.
///
/// `set:` fields are non-optional on the target (present in the partial means overwrite).
/// `opt:` fields are `Option<T>` on both sides; a partial never carries an explicit null —
/// the gateway clears fields through the separate `clear` array instead.
macro_rules! merge {
    ($dst:expr, $src:expr, set: [$($f:ident),* $(,)?], opt: [$($g:ident),* $(,)?]) => {
        $(if let Some(v) = $src.$f { $dst.$f = v; })*
        $(if let Some(v) = $src.$g { $dst.$g = Some(v); })*
    };
}

// spec: components/schemas/User
#[derive(Serialize, Debug, Clone, Deserialize)]
pub struct User {
    #[serde(rename = "_id")]
    pub id: String,
    pub username: String,
    pub discriminator: String,
    pub display_name: Option<String>,
    pub pronouns: Option<String>,
    pub avatar: Option<File>,
    #[serde(default)]
    pub relations: Vec<Relationship>,
    #[serde(default)]
    pub badges: u32,
    pub status: Option<UserStatus>,
    #[serde(default)]
    pub flags: u32,
    #[serde(default)]
    pub privileged: bool,
    pub bot: Option<BotInformation>,
    pub relationship: RelationshipStatus,
    pub online: bool,
}

impl User {
    /// What the web client shows in a member list: display name, else `username#disc`.
    pub fn label(&self) -> String {
        self.display_name
            .clone()
            .unwrap_or_else(|| format!("{}#{}", self.username, self.discriminator))
    }
}

// spec: components/schemas/UserStatus
#[derive(Serialize, Debug, Clone, Deserialize)]
pub struct UserStatus {
    pub text: Option<String>,
    pub presence: Option<Presence>,
}

// spec: components/schemas/Presence
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Presence {
    Online,
    Idle,
    Focus,
    Busy,
    Invisible,
}

// spec: components/schemas/Relationship
#[derive(Serialize, Debug, Clone, Deserialize)]
pub struct Relationship {
    #[serde(rename = "_id")]
    pub id: String,
    pub status: RelationshipStatus,
}

// spec: components/schemas/RelationshipStatus
#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum RelationshipStatus {
    None,
    User,
    Friend,
    Outgoing,
    Incoming,
    Blocked,
    BlockedOther,
}

// spec: components/schemas/BotInformation
#[derive(Serialize, Debug, Clone, Deserialize)]
pub struct BotInformation {
    pub owner: String,
}

// spec: components/schemas/File
#[derive(Serialize, Debug, Clone, Deserialize)]
pub struct File {
    #[serde(rename = "_id")]
    pub id: String,
    pub tag: String,
    pub filename: String,
    pub metadata: Metadata,
    pub content_type: String,
    pub size: i64,
}

// spec: components/schemas/Metadata
#[derive(Serialize, Debug, Clone, Deserialize)]
#[serde(tag = "type")]
pub enum Metadata {
    File,
    Text,
    Image {
        width: u32,
        height: u32,
        #[serde(default)]
        animated: bool,
    },
    Video {
        width: u32,
        height: u32,
    },
    Audio,
}

// spec: components/schemas/DataLogin, first `anyOf` arm
#[derive(Debug, Serialize)]
pub struct LoginBody<'a> {
    pub email: &'a str,
    pub password: &'a str,
    pub friendly_name: &'a str,
}

// spec: components/schemas/DataLogin, second `anyOf` arm
#[derive(Debug, Serialize)]
pub struct MfaLoginBody<'a> {
    pub mfa_ticket: &'a str,
    pub mfa_response: MfaResponse,
    pub friendly_name: &'a str,
}

// spec: components/schemas/MFAResponse
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MfaResponse {
    Password(String),
    RecoveryCode(String),
    TotpCode(String),
}

// spec: components/schemas/MFAMethod
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum MfaMethod {
    Password,
    Recovery,
    Totp,
}

// spec: components/schemas/ResponseLogin
#[derive(Debug, Deserialize)]
#[serde(tag = "result")]
pub enum ResponseLogin {
    Success(Session),
    #[serde(rename = "MFA", rename_all = "snake_case")]
    Mfa {
        ticket: String,
        allowed_methods: Vec<MfaMethod>,
    },
    #[serde(rename_all = "snake_case")]
    Disabled { user_id: String },
}

/// The `Success` arm of `components/schemas/ResponseLogin`, minus the web-push
/// subscription (we use `notify-rust`, not web push).
#[derive(Debug, Deserialize)]
pub struct Session {
    #[serde(rename = "_id")]
    pub id: String,
    pub user_id: String,
    pub token: String,
    pub name: String,
}

/// spec: components/schemas/Error
///
/// ponytail: only the `type` tag is captured. A handful of arms carry extra fields
/// (`max` on rate limits, `permission` on the permission errors); widen this to an
/// enum if the UI ever needs to render those numbers rather than just the label.
#[derive(Debug, Clone, Deserialize)]
pub struct ApiError {
    #[serde(rename = "type")]
    pub kind: String,
}

// ---------------------------------------------------------------------------
// Servers
// ---------------------------------------------------------------------------

// spec: components/schemas/Server
#[derive(Debug, Clone, Deserialize)]
pub struct Server {
    #[serde(rename = "_id")]
    pub id: String,
    pub owner: String,
    pub name: String,
    pub description: Option<String>,
    #[serde(default)]
    pub channels: Vec<String>,
    pub categories: Option<Vec<Category>>,
    pub system_messages: Option<SystemMessageChannels>,
    #[serde(default)]
    pub roles: HashMap<String, Role>,
    #[serde(default)]
    pub default_permissions: i64,
    pub icon: Option<File>,
    pub banner: Option<File>,
    #[serde(default)]
    pub flags: u32,
    #[serde(default)]
    pub nsfw: bool,
}

impl Server {
    pub fn apply(&mut self, data: PartialServer, clear: &[FieldsServer]) {
        merge!(self, data,
            set: [owner, name, channels, roles, default_permissions, flags, nsfw],
            opt: [description, categories, system_messages, icon, banner]);
        for field in clear {
            match field {
                FieldsServer::Description => self.description = None,
                FieldsServer::Categories => self.categories = None,
                FieldsServer::SystemMessages => self.system_messages = None,
                FieldsServer::Icon => self.icon = None,
                FieldsServer::Banner => self.banner = None,
                FieldsServer::Unknown => {}
            }
        }
    }

    /// Roles highest-rank-first, the order the web client hoists them in.
    pub fn roles_by_rank(&self) -> Vec<(&String, &Role)> {
        let mut v: Vec<_> = self.roles.iter().collect();
        v.sort_by_key(|(id, r)| (r.rank, *id));
        v
    }
}

// spec: components/schemas/PartialServer (minus `id`, which never moves)
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PartialServer {
    pub owner: Option<String>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub channels: Option<Vec<String>>,
    pub categories: Option<Vec<Category>>,
    pub system_messages: Option<SystemMessageChannels>,
    pub roles: Option<HashMap<String, Role>>,
    pub default_permissions: Option<i64>,
    pub icon: Option<File>,
    pub banner: Option<File>,
    pub flags: Option<u32>,
    pub nsfw: Option<bool>,
}

tolerant_enum! {
    /// spec: components/schemas/FieldsServer
    FieldsServer { Description, Categories, SystemMessages, Icon, Banner }
}

// spec: components/schemas/Category
#[derive(Debug, Clone, Deserialize)]
pub struct Category {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub channels: Vec<String>,
}

/// spec: components/schemas/Embed
///
/// `Website` carries per-provider `special` variants (YouTube, Twitch, Bandcamp,
/// Lightspeed) that only matter for playable inline media; they are ignored here, so a
/// YouTube link renders as an ordinary titled preview card.
#[derive(Serialize, Debug, Clone, Deserialize)]
#[serde(tag = "type")]
pub enum Embed {
    Website {
        url: Option<String>,
        title: Option<String>,
        description: Option<String>,
        image: Option<EmbedImage>,
        site_name: Option<String>,
        colour: Option<String>,
    },
    Image(EmbedImage),
    Video {
        url: String,
        width: u32,
        height: u32,
    },
    Text {
        url: Option<String>,
        title: Option<String>,
        description: Option<String>,
        colour: Option<String>,
    },
    None,
    /// A future embed kind: rendered as nothing rather than failing the whole message.
    #[serde(other)]
    Unknown,
}

// spec: components/schemas/Image
#[derive(Serialize, Debug, Clone, Deserialize)]
pub struct EmbedImage {
    pub url: String,
    pub width: u32,
    pub height: u32,
}

// spec: components/schemas/SystemMessageChannels
#[derive(Debug, Clone, Deserialize)]
pub struct SystemMessageChannels {
    pub user_joined: Option<String>,
    pub user_left: Option<String>,
    pub user_kicked: Option<String>,
    pub user_banned: Option<String>,
}

// spec: components/schemas/Role
#[derive(Debug, Clone, Deserialize)]
pub struct Role {
    pub name: String,
    pub permissions: OverrideField,
    pub colour: Option<String>,
    #[serde(default)]
    pub hoist: bool,
    #[serde(default)]
    pub rank: i64,
}

impl Role {
    pub fn apply(&mut self, data: PartialRole, clear: &[FieldsRole]) {
        merge!(self, data, set: [name, permissions, hoist, rank], opt: [colour]);
        for field in clear {
            match field {
                FieldsRole::Colour => self.colour = None,
                FieldsRole::Icon | FieldsRole::Unknown => {}
            }
        }
    }
}

// spec: components/schemas/PartialRole (minus `id`)
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PartialRole {
    pub name: Option<String>,
    pub permissions: Option<OverrideField>,
    pub colour: Option<String>,
    pub hoist: Option<bool>,
    pub rank: Option<i64>,
}

tolerant_enum! {
    /// spec: components/schemas/FieldsRole
    FieldsRole { Colour, Icon }
}

/// spec: components/schemas/OverrideField — allow/deny permission bitfields.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
pub struct OverrideField {
    #[serde(default)]
    pub a: i64,
    #[serde(default)]
    pub d: i64,
}

// ---------------------------------------------------------------------------
// Channels
// ---------------------------------------------------------------------------

/// spec: components/schemas/Channel
///
/// The spec models this as a five-arm `oneOf` discriminated by `channel_type` with no
/// declared `discriminator`. Flattened here into one struct: the tag is still parsed into
/// [`ChannelKind`], so an unrecognised kind is visible rather than silently matching the
/// wrong shape, but every arm's fields live in one place. That makes `ChannelUpdate` a
/// single uniform merge instead of a five-arm match that can quietly miss a case.
#[derive(Debug, Clone, Deserialize)]
pub struct Channel {
    #[serde(rename = "_id")]
    pub id: String,
    #[serde(rename = "channel_type")]
    pub kind: ChannelKind,
    pub name: Option<String>,
    pub description: Option<String>,
    pub icon: Option<File>,
    /// Set on `TextChannel`.
    pub server: Option<String>,
    /// Set on `Group`.
    pub owner: Option<String>,
    /// Set on `SavedMessages`.
    pub user: Option<String>,
    /// Set on `DirectMessage` and `Group`.
    #[serde(default)]
    pub recipients: Vec<String>,
    pub last_message_id: Option<String>,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub nsfw: bool,
    /// Present (even as `{}`) when the channel has voice enabled. In 0.14.3 voice is a
    /// property of a `TextChannel`, not a separate channel type.
    pub voice: Option<VoiceInformation>,
}

/// Not in the OpenAPI spec: a participant's state in a voice channel, from the gateway's
/// `VoiceChannelJoin` frame. Captured live — the server sends this for every participant,
/// so a client can show who is in a call without joining it.
#[derive(Serialize, Debug, Clone, Deserialize)]
pub struct VoiceState {
    pub id: String,
    #[serde(default)]
    pub is_receiving: bool,
    #[serde(default)]
    pub is_publishing: bool,
    #[serde(default)]
    pub screensharing: bool,
    #[serde(default)]
    pub camera: bool,
}

/// Not in the OpenAPI spec: one entry of `Ready.voice_states`, captured live while a
/// participant was sitting in a call. This is the only way to learn about calls that were
/// already in progress when the client connected — the `VoiceChannelJoin` events only
/// cover people who join afterwards.
#[derive(Serialize, Debug, Clone, Deserialize)]
pub struct ChannelVoiceState {
    pub id: String,
    #[serde(default)]
    pub participants: Vec<VoiceState>,
}

/// The `data` payload of `UserVoiceStateUpdate` — only the changed flags are present.
#[derive(Serialize, Debug, Clone, Default, Deserialize)]
pub struct PartialVoiceState {
    pub is_receiving: Option<bool>,
    pub is_publishing: Option<bool>,
    pub screensharing: Option<bool>,
    pub camera: Option<bool>,
}

impl VoiceState {
    pub fn apply(&mut self, data: PartialVoiceState) {
        merge!(self, data,
            set: [is_receiving, is_publishing, screensharing, camera],
            opt: []);
    }
}

// spec: components/schemas/VoiceInformation
#[derive(Serialize, Debug, Clone, Deserialize)]
pub struct VoiceInformation {
    pub max_users: Option<u32>,
}

tolerant_enum! {
    /// An unrecognised kind degrades to `Unknown`, so one odd channel in `Ready` costs one
    /// unusable sidebar entry rather than the whole bootstrap.
    ChannelKind { SavedMessages, DirectMessage, Group, TextChannel }
}

impl Channel {
    /// True for the channels that carry a message history worth showing.
    pub fn is_conversation(&self) -> bool {
        !matches!(self.kind, ChannelKind::Unknown)
    }

    pub fn has_voice(&self) -> bool {
        self.voice.is_some()
    }

    pub fn apply(&mut self, data: PartialChannel, clear: &[FieldsChannel]) {
        merge!(self, data,
            set: [recipients, active, nsfw],
            opt: [name, description, icon, owner, last_message_id, voice]);
        for field in clear {
            match field {
                FieldsChannel::Description => self.description = None,
                FieldsChannel::Icon => self.icon = None,
                // Permissions, voice and slowmode are not modelled: voice is out of
                // scope and permission enforcement is server-side.
                FieldsChannel::Voice => self.voice = None,
                FieldsChannel::DefaultPermissions
                | FieldsChannel::Slowmode
                | FieldsChannel::Unknown => {}
            }
        }
    }
}

// spec: components/schemas/PartialChannel
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PartialChannel {
    pub name: Option<String>,
    pub voice: Option<VoiceInformation>,
    pub owner: Option<String>,
    pub description: Option<String>,
    pub icon: Option<File>,
    pub nsfw: Option<bool>,
    pub active: Option<bool>,
    pub recipients: Option<Vec<String>>,
    pub last_message_id: Option<String>,
}

tolerant_enum! {
    /// spec: components/schemas/FieldsChannel
    FieldsChannel { Description, Icon, DefaultPermissions, Voice, Slowmode }
}

// ---------------------------------------------------------------------------
// Members and emoji
// ---------------------------------------------------------------------------

// spec: components/schemas/MemberCompositeKey
#[derive(Serialize, Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize)]
pub struct MemberKey {
    pub server: String,
    pub user: String,
}

// spec: components/schemas/Member
#[derive(Serialize, Debug, Clone, Deserialize)]
pub struct Member {
    #[serde(rename = "_id")]
    pub id: MemberKey,
    pub joined_at: String,
    pub nickname: Option<String>,
    pub pronouns: Option<String>,
    pub avatar: Option<File>,
    #[serde(default)]
    pub roles: Vec<String>,
    pub timeout: Option<String>,
}

impl Member {
    pub fn apply(&mut self, data: PartialMember, clear: &[FieldsMember]) {
        merge!(self, data,
            set: [joined_at, roles],
            opt: [nickname, pronouns, avatar, timeout]);
        for field in clear {
            match field {
                FieldsMember::Nickname => self.nickname = None,
                FieldsMember::Pronouns => self.pronouns = None,
                FieldsMember::Avatar => self.avatar = None,
                FieldsMember::Roles => self.roles.clear(),
                FieldsMember::Timeout => self.timeout = None,
                // JoinedAt is non-optional on the member; there is nothing to clear it to.
                FieldsMember::JoinedAt | FieldsMember::Unknown => {}
            }
        }
    }
}

// spec: components/schemas/PartialMember (minus `id`)
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PartialMember {
    pub joined_at: Option<String>,
    pub nickname: Option<String>,
    pub pronouns: Option<String>,
    pub avatar: Option<File>,
    pub roles: Option<Vec<String>>,
    pub timeout: Option<String>,
}

tolerant_enum! {
    /// spec: components/schemas/FieldsMember. `CanReceive`, `CanPublish` and
    /// `VoiceChannel` are voice-only and fall through to `Unknown`.
    FieldsMember { Nickname, Pronouns, Avatar, Roles, Timeout, JoinedAt }
}

tolerant_enum! {
    /// spec: components/schemas/FieldsUser. `ProfileContent`, `ProfileBackground` and the
    /// server-internal `Internal` concern state this client does not hold, so they fall
    /// through to `Unknown`.
    FieldsUser { Avatar, StatusText, StatusPresence, DisplayName, Pronouns }
}

/// Not in the OpenAPI spec: the `data` payload of the `UserUpdate` gateway event.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PartialUser {
    pub username: Option<String>,
    pub discriminator: Option<String>,
    pub display_name: Option<String>,
    pub pronouns: Option<String>,
    pub avatar: Option<File>,
    pub badges: Option<u32>,
    pub status: Option<UserStatus>,
    pub flags: Option<u32>,
    pub online: Option<bool>,
}

impl User {
    pub fn apply(&mut self, data: PartialUser, clear: &[FieldsUser]) {
        merge!(self, data,
            set: [username, discriminator, badges, flags, online],
            opt: [display_name, pronouns, avatar, status]);
        for field in clear {
            match field {
                FieldsUser::Avatar => self.avatar = None,
                FieldsUser::DisplayName => self.display_name = None,
                FieldsUser::StatusText => {
                    if let Some(s) = &mut self.status {
                        s.text = None;
                    }
                }
                FieldsUser::StatusPresence => {
                    if let Some(s) = &mut self.status {
                        s.presence = None;
                    }
                }
                FieldsUser::Pronouns => self.pronouns = None,
                FieldsUser::Unknown => {}
            }
        }
    }

    /// Presence as the sidebar renders it: an explicit presence wins, otherwise the
    /// connection flag decides, and an invisible user reads as offline.
    pub fn presence(&self) -> Presence {
        match self.status.as_ref().and_then(|s| s.presence) {
            _ if !self.online => Presence::Invisible,
            Some(p) => p,
            None => Presence::Online,
        }
    }
}

// spec: components/schemas/Emoji
#[derive(Debug, Clone, Deserialize)]
pub struct Emoji {
    #[serde(rename = "_id")]
    pub id: String,
    pub parent: EmojiParent,
    pub creator_id: String,
    pub name: String,
    #[serde(default)]
    pub animated: bool,
    #[serde(default)]
    pub nsfw: bool,
}

// spec: components/schemas/EmojiParent
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type")]
pub enum EmojiParent {
    Server { id: String },
    Detached,
}

// ---------------------------------------------------------------------------
// Messages
// ---------------------------------------------------------------------------

/// Milliseconds since the epoch, decoded from a Stoat id.
///
/// Every id in this API is a ULID, whose first 10 Crockford-base32 characters are a
/// 48-bit millisecond timestamp. That is the only source of a message's send time — the
/// spec has no created-at field on `Message`, only `edited`.
pub fn ulid_millis(id: &str) -> Option<i64> {
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let bytes = id.as_bytes();
    if bytes.len() < 10 {
        return None;
    }
    bytes[..10].iter().try_fold(0i64, |acc, byte| {
        ALPHABET
            .iter()
            .position(|c| c == byte)
            .map(|v| acc * 32 + v as i64)
    })
}

// spec: components/schemas/Message
#[derive(Serialize, Debug, Clone, Deserialize)]
pub struct Message {
    #[serde(rename = "_id")]
    pub id: String,
    pub channel: String,
    pub author: String,
    pub content: Option<String>,
    pub system: Option<SystemMessage>,
    #[serde(default)]
    pub attachments: Vec<File>,
    pub edited: Option<String>,
    /// January populates these server-side and pushes them via `MessageAppend`, so link
    /// previews need no client-side call to January at all.
    #[serde(default)]
    pub embeds: Vec<Embed>,
    #[serde(default)]
    pub mentions: Vec<String>,
    #[serde(default)]
    pub replies: Vec<String>,
    /// BTreeMap, not HashMap: reaction chips are rendered in iteration order and must not
    /// reshuffle between frames.
    #[serde(default)]
    pub reactions: BTreeMap<String, Vec<String>>,
    pub masquerade: Option<Masquerade>,
    #[serde(default)]
    pub pinned: bool,
}

impl Message {
    pub fn apply(&mut self, data: PartialMessage) {
        merge!(self, data,
            set: [attachments, embeds, mentions, replies, reactions, pinned],
            opt: [content, edited]);
    }
}

/// Not in the OpenAPI spec: the `data` payload of the `MessageUpdate` gateway event.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PartialMessage {
    pub content: Option<String>,
    pub edited: Option<String>,
    pub attachments: Option<Vec<File>>,
    pub embeds: Option<Vec<Embed>>,
    pub mentions: Option<Vec<String>>,
    pub replies: Option<Vec<String>>,
    pub reactions: Option<BTreeMap<String, Vec<String>>>,
    pub pinned: Option<bool>,
}

// spec: components/schemas/SystemMessage
#[derive(Serialize, Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SystemMessage {
    Text {
        content: String,
    },
    UserAdded {
        id: String,
        by: String,
    },
    UserRemove {
        id: String,
        by: String,
    },
    UserJoined {
        id: String,
    },
    UserLeft {
        id: String,
    },
    UserKicked {
        id: String,
    },
    UserBanned {
        id: String,
    },
    ChannelRenamed {
        name: String,
        by: String,
    },
    ChannelDescriptionChanged {
        by: String,
    },
    ChannelIconChanged {
        by: String,
    },
    ChannelOwnershipChanged {
        from: String,
        to: String,
    },
    MessagePinned {
        id: String,
        by: String,
    },
    MessageUnpinned {
        id: String,
        by: String,
    },
    #[serde(other)]
    Unknown,
}

// spec: components/schemas/CreateVoiceUserResponse
#[derive(Debug, Clone, Deserialize)]
pub struct VoiceGrant {
    pub token: String,
    pub url: String,
}

/// A gifbox search result. Gifbox is a separate service with no OpenAPI document; this
/// shape was read off the live `{gifbox}/search?query=…&locale=en` response.
///
/// Posting a gif means sending `url` (a `https://gifbox.me/view/<id>` page) as ordinary
/// message text — January then resolves it into an `Image` embed server-side.
#[derive(Debug, Clone, Deserialize)]
pub struct Gif {
    pub url: String,
    pub media_formats: GifFormats,
}

/// Every format is optional. Gifbox does not return the same set for every result — 14 of
/// 50 trending items carry no `gif` at all — and a required field here fails the whole
/// batch on one odd item rather than dropping it.
#[derive(Debug, Clone, Deserialize)]
pub struct GifFormats {
    /// A static poster frame. Present on every result observed, and `image/webp`, which
    /// makes it the right thing for a grid: no animation to decode while browsing.
    pub preview: Option<GifMedia>,
    pub gif: Option<GifMedia>,
    pub tinygif: Option<GifMedia>,
    pub nanogif: Option<GifMedia>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GifMedia {
    pub url: String,
    /// `[width, height]`.
    pub dimensions: [f32; 2],
}

impl Gif {
    /// Cheapest renderable still, or `None` if this result has nothing we can draw.
    pub fn thumbnail(&self) -> Option<&GifMedia> {
        let f = &self.media_formats;
        f.preview
            .as_ref()
            .or(f.tinygif.as_ref())
            .or(f.nanogif.as_ref())
            .or(f.gif.as_ref())
    }
}

/// spec: components/schemas/BulkMessageResponse, the object arm.
///
/// The spec models this as an `anyOf` of "bare array" or "object with users" — which arm
/// comes back depends on the `include_users` query param, something no generated client
/// can express. [`crate::api::Client::fetch_messages`] always passes it, so only this
/// shape is ever decoded.
#[derive(Debug, Clone, Deserialize)]
pub struct MessagesPage {
    pub messages: Vec<Message>,
    #[serde(default)]
    pub users: Vec<User>,
    #[serde(default)]
    pub members: Vec<Member>,
}

// spec: components/schemas/Masquerade
#[derive(Serialize, Debug, Clone, Deserialize)]
pub struct Masquerade {
    pub name: Option<String>,
    pub avatar: Option<String>,
    pub colour: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The three `ResponseLogin` arms are distinguished only by an inline enum-of-one
    /// `result` field with no OpenAPI `discriminator`. This is the thing that silently
    /// breaks if the tagging is ever weakened to `untagged`.
    #[test]
    fn response_login_arms() {
        let success: ResponseLogin = serde_json::from_str(
            r#"{"result":"Success","_id":"01ABC","user_id":"01USR","token":"tok",
                "name":"stoatapp","last_seen":"1970-01-01T00:00:00Z"}"#,
        )
        .unwrap();
        let ResponseLogin::Success(s) = success else {
            panic!("expected Success")
        };
        assert_eq!(s.token, "tok");
        assert_eq!(s.user_id, "01USR");

        let mfa: ResponseLogin = serde_json::from_str(
            r#"{"result":"MFA","ticket":"tkt","allowed_methods":["Totp","Recovery"]}"#,
        )
        .unwrap();
        let ResponseLogin::Mfa {
            ticket,
            allowed_methods,
        } = mfa
        else {
            panic!("expected MFA")
        };
        assert_eq!(ticket, "tkt");
        assert_eq!(allowed_methods, vec![MfaMethod::Totp, MfaMethod::Recovery]);

        let disabled: ResponseLogin =
            serde_json::from_str(r#"{"result":"Disabled","user_id":"01USR"}"#).unwrap();
        assert!(matches!(disabled, ResponseLogin::Disabled { .. }));

        // An unknown `result` must fail loudly rather than fall through to a wrong arm.
        assert!(serde_json::from_str::<ResponseLogin>(r#"{"result":"Teapot"}"#).is_err());
    }

    /// `MFAResponse` is an anyOf of three single-key objects; serde's externally
    /// tagged enum produces exactly that shape.
    #[test]
    fn mfa_response_is_a_bare_single_key_object() {
        assert_eq!(
            serde_json::to_string(&MfaResponse::TotpCode("123456".into())).unwrap(),
            r#"{"totp_code":"123456"}"#
        );
        assert_eq!(
            serde_json::to_string(&MfaResponse::RecoveryCode("aaaa-bbbb".into())).unwrap(),
            r#"{"recovery_code":"aaaa-bbbb"}"#
        );
    }

    /// Shapes taken from a live `{gifbox}/trending?locale=en` response. Gifbox omits
    /// whole format keys per result — 14 of 50 trending items carry no `gif` — and
    /// requiring any one of them made a single odd entry fail the entire batch with
    /// "error decoding response body".
    #[test]
    fn gif_results_tolerate_missing_formats() {
        #[derive(Deserialize)]
        struct Results {
            results: Vec<Gif>,
        }
        let page: Results = serde_json::from_str(
            r#"{"results":[
                {"id":"a","url":"https://gifbox.me/view/a","media_formats":{
                    "preview":{"url":"https://m/poster","dimensions":[726,656]},
                    "gif":{"url":"https://m/gif_high","dimensions":[480,480]}}},
                {"id":"b","url":"https://gifbox.me/view/b","media_formats":{
                    "preview":{"url":"https://m/poster2","dimensions":[1080,1078]},
                    "mp4":{"url":"https://m/mp4","dimensions":[480,480]}}},
                {"id":"c","url":"https://gifbox.me/view/c","media_formats":{
                    "nanogif":{"url":"https://m/nano","dimensions":[90,90]}}},
                {"id":"d","url":"https://gifbox.me/view/d","media_formats":{
                    "webm":{"url":"https://m/webm","dimensions":[480,480]}}}
            ],"next":"x"}"#,
        )
        .expect("a result missing `gif` must not fail the whole batch");
        assert_eq!(page.results.len(), 4);

        // Poster frame wins when present, else fall back through the still formats.
        assert_eq!(page.results[0].thumbnail().unwrap().url, "https://m/poster");
        assert_eq!(page.results[1].thumbnail().unwrap().url, "https://m/poster2");
        assert_eq!(page.results[2].thumbnail().unwrap().url, "https://m/nano");
        // Video-only result has nothing to draw; the picker skips it.
        assert!(page.results[3].thumbnail().is_none());
    }

    /// Vector taken from a real id on the instance: the account
    /// `01KXE25D4T0TYTP6694FT1GX03` was created 2026-07-13T15:40:06.170Z.
    #[test]
    fn ulid_timestamps_decode() {
        assert_eq!(ulid_millis("01KXE25D4T0TYTP6694FT1GX03"), Some(1783957206170));
        assert_eq!(ulid_millis("00000000000000000000000000"), Some(0));
        // `I`, `L`, `O` and `U` are excluded from Crockford base32 — a string containing
        // them is not an id, and must not silently decode to a plausible time.
        assert_eq!(ulid_millis("0I000000000000000000000000"), None);
        assert_eq!(ulid_millis("short"), None);
        // Ids sort by time, so decoded times must agree with string ordering.
        assert!(ulid_millis("01KXE25D4T0TYTP6694FT1GX03") < ulid_millis("01KXE25D4V0TYTP6694FT1GX03"));
    }

    #[test]
    fn user_and_nested_file_metadata() {
        let u: User = serde_json::from_str(
            r#"{"_id":"01USR","username":"tjommi","discriminator":"0001","online":true,
                "relationship":"User","display_name":"Tjommi",
                "avatar":{"_id":"01FIL","tag":"avatars","filename":"a.png","content_type":"image/png",
                          "size":1234,"metadata":{"type":"Image","width":256,"height":256}},
                "future_field_the_server_added":42}"#,
        )
        .unwrap();
        assert_eq!(u.label(), "Tjommi");
        assert!(matches!(
            u.avatar.unwrap().metadata,
            Metadata::Image {
                width: 256,
                height: 256,
                animated: false
            }
        ));

        // No display_name falls back to username#discriminator.
        let u: User = serde_json::from_str(
            r#"{"_id":"01USR","username":"tjommi","discriminator":"0001","online":false,
                "relationship":"None"}"#,
        )
        .unwrap();
        assert_eq!(u.label(), "tjommi#0001");
    }
}
