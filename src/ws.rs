//! Bonfire, the Stoat event gateway.
//!
//! Not covered by the OpenAPI spec — the frame envelope below was confirmed against the
//! live 0.14.3 instance (`Authenticate` -> `Authenticated` -> `Ready`, and `Ping.data`
//! echoed verbatim as `Pong.data`). Entity payloads inside the events come from
//! `spec/openapi-0.14.3.json`.
//!
//! Every unrecognised frame deserializes to [`Event::Unknown`] and is logged with its raw
//! body rather than dropping the connection: an event type this build has never seen must
//! not be able to take the client offline.

use crate::models::*;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use std::time::Duration;
use tokio_tungstenite::tungstenite;

/// Cloudflare idle-times-out a quiet WebSocket at 100s, so the keepalive has to be well
/// inside that. This is load-bearing, not a health check.
const PING_INTERVAL: Duration = Duration::from_secs(30);
const BACKOFF_START: Duration = Duration::from_secs(1);
const BACKOFF_MAX: Duration = Duration::from_secs(60);

pub type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("websocket: {0}")]
    Ws(#[from] tungstenite::Error),
    #[error("bad frame: {0}")]
    Json(#[from] serde_json::Error),
    #[error("gateway closed the connection")]
    Closed,
    /// The token was rejected. Reconnecting will not help; the UI must send the user
    /// back to the login screen.
    #[error("gateway rejected the session: {0}")]
    Unauthenticated(String),
    /// An `Error` frame that reconnecting can plausibly fix.
    #[error("gateway error: {0}")]
    Gateway(String),
}

/// Bonfire `Error` frames that no amount of reconnecting will clear. Everything else —
/// `InternalError`, `LabelMe`, `AlreadyAuthenticated` — is transient, and dropping the
/// user back to the login screen over a server hiccup would be worse than retrying.
fn is_terminal(error: &str) -> bool {
    matches!(error, "InvalidSession" | "OnboardingNotFinished")
}

/// Frames the gateway sends. Field names are the wire names, not renamed.
#[derive(Debug, Deserialize)]
#[serde(tag = "type")]
pub enum Event {
    Authenticated,
    Ready {
        #[serde(default)]
        users: Vec<User>,
        #[serde(default)]
        servers: Vec<Server>,
        #[serde(default)]
        channels: Vec<Channel>,
        #[serde(default)]
        members: Vec<Member>,
        #[serde(default)]
        emojis: Vec<Emoji>,
        /// Calls already in progress at connect time.
        #[serde(default)]
        voice_states: Vec<ChannelVoiceState>,
    },
    Pong {
        data: i64,
    },

    /// The message body is flattened into the frame itself rather than nested.
    Message(Message),
    MessageUpdate {
        id: String,
        channel: String,
        data: PartialMessage,
    },
    MessageAppend {
        id: String,
        channel: String,
        append: PartialMessage,
    },
    MessageDelete {
        id: String,
        channel: String,
    },
    BulkMessageDelete {
        channel: String,
        ids: Vec<String>,
    },
    // The reaction events use `channel_id`, not `channel`, unlike their siblings above.
    MessageReact {
        id: String,
        channel_id: String,
        user_id: String,
        emoji_id: String,
    },
    MessageUnreact {
        id: String,
        channel_id: String,
        user_id: String,
        emoji_id: String,
    },
    MessageRemoveReaction {
        id: String,
        channel_id: String,
        emoji_id: String,
    },

    ChannelCreate(Channel),
    ChannelUpdate {
        id: String,
        data: PartialChannel,
        #[serde(default)]
        clear: Vec<FieldsChannel>,
    },
    ChannelDelete {
        id: String,
    },
    ChannelGroupJoin {
        id: String,
        user: String,
    },
    ChannelGroupLeave {
        id: String,
        user: String,
    },
    ChannelStartTyping {
        id: String,
        user: String,
    },
    ChannelStopTyping {
        id: String,
        user: String,
    },
    ChannelAck {
        id: String,
        user: String,
        message_id: String,
    },

    ServerCreate {
        id: String,
        server: Server,
        #[serde(default)]
        channels: Vec<Channel>,
    },
    ServerUpdate {
        id: String,
        data: PartialServer,
        #[serde(default)]
        clear: Vec<FieldsServer>,
    },
    ServerDelete {
        id: String,
    },
    ServerRoleUpdate {
        id: String,
        role_id: String,
        data: PartialRole,
        #[serde(default)]
        clear: Vec<FieldsRole>,
    },
    ServerRoleDelete {
        id: String,
        role_id: String,
    },
    ServerMemberJoin {
        id: String,
        user: String,
    },
    ServerMemberLeave {
        id: String,
        user: String,
    },
    ServerMemberUpdate {
        id: MemberKey,
        data: PartialMember,
        #[serde(default)]
        clear: Vec<FieldsMember>,
    },

    UserUpdate {
        id: String,
        data: PartialUser,
        #[serde(default)]
        clear: Vec<FieldsUser>,
    },
    UserRelationship {
        id: String,
        user: User,
    },

    // Voice presence. Not in the OpenAPI spec; these exact shapes were captured from the
    // live 0.14.3 gateway when joining a call.
    VoiceChannelJoin {
        id: String,
        state: VoiceState,
    },
    VoiceChannelLeave {
        id: String,
        user: String,
    },
    UserVoiceStateUpdate {
        id: String,
        channel_id: String,
        data: PartialVoiceState,
    },

    EmojiCreate(Emoji),
    EmojiDelete {
        id: String,
    },

    Error {
        error: String,
    },
    Logout,

    /// Any frame type this build does not model. The raw body is logged at the call site.
    #[serde(other)]
    Unknown,
}

/// Opens the socket and sends `Authenticate`. The caller drives the stream from there.
pub async fn connect(ws_url: &str, token: &str) -> Result<Socket, Error> {
    let url = format!("{}?version=1&format=json", ws_url.trim_end_matches('/'));
    let (mut socket, _) = tokio_tungstenite::connect_async(&url).await?;
    let auth = serde_json::json!({ "type": "Authenticate", "token": token });
    socket
        .send(tungstenite::Message::Text(auth.to_string().into()))
        .await?;
    Ok(socket)
}

/// Next event, skipping the frame types tungstenite surfaces that carry no payload for us.
/// Unparseable frames are logged and skipped rather than propagated.
pub async fn next_event(socket: &mut Socket) -> Result<Event, Error> {
    loop {
        let text = match socket.next().await {
            Some(Ok(tungstenite::Message::Text(t))) => t,
            Some(Ok(tungstenite::Message::Close(_))) | None => return Err(Error::Closed),
            Some(Ok(_)) => continue,
            Some(Err(e)) => return Err(e.into()),
        };
        match serde_json::from_str::<Event>(&text) {
            Ok(Event::Unknown) => eprintln!("ws: unmodelled frame: {text}"),
            Ok(event) => return Ok(event),
            Err(e) => eprintln!("ws: undecodable frame ({e}): {text}"),
        }
    }
}

/// Runs one connection until it fails, handing every event to `on_event`.
async fn run_once(
    ws_url: &str,
    token: &str,
    on_event: &mut impl FnMut(Event),
) -> Result<std::convert::Infallible, Error> {
    let mut socket = connect(ws_url, token).await?;
    let mut ping = tokio::time::interval(PING_INTERVAL);
    ping.tick().await; // the first tick is immediate; skip it
    let mut seq = 0i64;

    loop {
        tokio::select! {
            _ = ping.tick() => {
                seq += 1;
                let frame = serde_json::json!({ "type": "Ping", "data": seq }).to_string();
                socket.send(tungstenite::Message::Text(frame.into())).await?;
            }
            event = next_event(&mut socket) => {
                match event? {
                    Event::Logout => return Err(Error::Unauthenticated("Logout".into())),
                    Event::Error { error } if is_terminal(&error) => {
                        return Err(Error::Unauthenticated(error));
                    }
                    // Anything else the gateway complains about is the server's problem,
                    // not the token's: drop the socket and let backoff retry.
                    Event::Error { error } => return Err(Error::Gateway(error)),
                    event => on_event(event),
                }
            }
        }
    }
}

/// Connects and stays connected, reconnecting with exponential backoff. Returns only when
/// the session itself is rejected, which no amount of retrying will fix.
///
/// ponytail: no jitter on the backoff. One client reconnecting to one homelab instance has
/// nobody to stampede with; add jitter if this ever runs as a fleet.
pub async fn run(ws_url: String, token: String, mut on_event: impl FnMut(Event)) -> Error {
    let mut backoff = BACKOFF_START;
    loop {
        let started = tokio::time::Instant::now();
        let Err(e) = run_once(&ws_url, &token, &mut on_event).await;
        if let Error::Unauthenticated(_) = e {
            return e;
        }
        // A connection that survived a while was healthy; treat the next drop as fresh
        // rather than resuming a long backoff from a previous bad patch.
        if started.elapsed() > BACKOFF_MAX {
            backoff = BACKOFF_START;
        }
        eprintln!("ws: {e}; reconnecting in {}s", backoff.as_secs());
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(BACKOFF_MAX);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Event {
        serde_json::from_str(json).expect("should parse")
    }

    /// Exact bytes captured from the live instance on 2026-08-03.
    #[test]
    fn live_handshake_frames() {
        assert!(matches!(
            parse(r#"{"type":"Authenticated"}"#),
            Event::Authenticated
        ));
        assert!(matches!(parse(r#"{"type":"Pong","data":1}"#), Event::Pong { data: 1 }));

        let ready = parse(
            r#"{"type":"Ready","users":[],"servers":[],"channels":[],"members":[],
                "emojis":[],"voice_states":[],"policy_changes":[]}"#,
        );
        // voice_states and policy_changes are 0.14.3 additions we deliberately ignore;
        // their presence must not break the bootstrap.
        assert!(matches!(ready, Event::Ready { .. }));
    }

    /// The reaction events name the channel `channel_id` while the others use `channel`.
    /// Getting this backwards would make reactions silently no-op against the store.
    #[test]
    fn reaction_events_use_channel_id() {
        let Event::MessageReact { channel_id, id, .. } = parse(
            r#"{"type":"MessageReact","id":"01M","channel_id":"01CH","user_id":"01U","emoji_id":"01E"}"#,
        ) else {
            panic!("expected MessageReact")
        };
        assert_eq!((channel_id.as_str(), id.as_str()), ("01CH", "01M"));
    }

    #[test]
    fn message_body_is_flattened_into_the_frame() {
        let Event::Message(m) = parse(
            r#"{"type":"Message","_id":"01M","channel":"01CH","author":"01U","content":"hi"}"#,
        ) else {
            panic!("expected Message")
        };
        assert_eq!(m.content.as_deref(), Some("hi"));
    }

    #[test]
    fn member_update_is_keyed_by_the_composite_id() {
        let Event::ServerMemberUpdate { id, data, clear } = parse(
            r#"{"type":"ServerMemberUpdate","id":{"server":"01SV","user":"01U"},
                "data":{"nickname":"tj"},"clear":["Avatar"]}"#,
        ) else {
            panic!("expected ServerMemberUpdate")
        };
        assert_eq!(id.server, "01SV");
        assert_eq!(data.nickname.as_deref(), Some("tj"));
        assert_eq!(clear, vec![FieldsMember::Avatar]);
    }

    /// Only a genuinely dead session should log the user out; a server-side hiccup must
    /// reconnect instead.
    #[test]
    fn only_session_errors_are_terminal() {
        assert!(is_terminal("InvalidSession"));
        assert!(is_terminal("OnboardingNotFinished"));
        assert!(!is_terminal("InternalError"));
        assert!(!is_terminal("LabelMe"));
        assert!(!is_terminal("AlreadyAuthenticated"));
    }

    #[test]
    fn unknown_frames_and_missing_clear_arrays_are_survivable() {
        assert!(matches!(
            parse(r#"{"type":"SomeFutureEvent","payload":{"whatever":1}}"#),
            Event::Unknown
        ));
        // `clear` is omitted by the server when nothing is being cleared.
        let Event::ChannelUpdate { clear, .. } =
            parse(r#"{"type":"ChannelUpdate","id":"01CH","data":{"name":"renamed"}}"#)
        else {
            panic!("expected ChannelUpdate")
        };
        assert!(clear.is_empty());
    }
}
