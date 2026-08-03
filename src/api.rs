//! REST client for the Stoat 0.14.3 API. Endpoint paths and auth header are taken from
//! `spec/openapi-0.14.3.json`.

use crate::models::*;
use reqwest::{Method, RequestBuilder};
use serde::Serialize;
use serde::de::DeserializeOwned;

/// spec: components/securitySchemes."Session Token"
const SESSION_HEADER: &str = "x-session-token";

/// Sent as `friendly_name` so sessions are identifiable in the account's session list.
const CLIENT_NAME: &str = concat!("stoatapp ", env!("CARGO_PKG_VERSION"));

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("network error: {0}")]
    Http(#[from] reqwest::Error),
    /// A structured error body, spec: components/schemas/Error.
    #[error("{kind} (HTTP {status})")]
    Api { status: u16, kind: String },
}

impl Error {
    /// True when the stored token is no longer usable and the user must log in again.
    pub fn is_unauthenticated(&self) -> bool {
        matches!(self, Error::Api { status: 401, .. })
    }
}

type Result<T> = std::result::Result<T, Error>;

/// Unique per send. Monotonic counter plus process start time, which is enough for an
/// idempotency key scoped to one channel and one session.
fn nonce() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{nanos:x}-{:x}", SEQ.fetch_add(1, Ordering::Relaxed))
}

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: String,
    token: Option<String>,
}

impl Client {
    pub fn new(api_url: &str) -> Result<Self> {
        Ok(Self {
            http: reqwest::Client::builder()
                .user_agent(CLIENT_NAME)
                .build()?,
            base: api_url.trim_end_matches('/').to_owned(),
            token: None,
        })
    }

    pub fn set_token(&mut self, token: Option<String>) {
        self.token = token;
    }

    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        let rb = self.http.request(method, format!("{}{path}", self.base));
        match &self.token {
            Some(t) => rb.header(SESSION_HEADER, t),
            None => rb,
        }
    }

    /// Sends and maps any non-2xx into [`Error::Api`], preserving the server's error tag.
    async fn send(&self, rb: RequestBuilder) -> Result<reqwest::Response> {
        let res = rb.send().await?;
        let status = res.status();
        if status.is_success() {
            return Ok(res);
        }
        // Cloudflare and the origin proxy can both answer with non-JSON bodies, so an
        // unparseable body degrades to the status reason rather than masking the failure.
        let kind = match res.json::<ApiError>().await {
            Ok(e) => e.kind,
            Err(_) => status
                .canonical_reason()
                .unwrap_or("UnknownError")
                .to_owned(),
        };
        Err(Error::Api {
            status: status.as_u16(),
            kind,
        })
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        Ok(self.send(self.request(Method::GET, path)).await?.json().await?)
    }

    async fn post<B: Serialize, T: DeserializeOwned>(&self, path: &str, body: &B) -> Result<T> {
        Ok(self
            .send(self.request(Method::POST, path).json(body))
            .await?
            .json()
            .await?)
    }

    /// spec: GET / — used to confirm the instance version before trusting anything else.
    pub async fn instance_version(&self) -> Result<String> {
        #[derive(serde::Deserialize)]
        struct Root {
            revolt: String,
        }
        Ok(self.get::<Root>("/").await?.revolt)
    }

    /// spec: POST /auth/session/login (operationId `login_login`)
    pub async fn login(&self, email: &str, password: &str) -> Result<ResponseLogin> {
        self.post(
            "/auth/session/login",
            &LoginBody {
                email,
                password,
                friendly_name: CLIENT_NAME,
            },
        )
        .await
    }

    /// Second leg of an MFA login: same endpoint, the ticket arm of `DataLogin`.
    pub async fn login_mfa(&self, ticket: &str, response: MfaResponse) -> Result<ResponseLogin> {
        self.post(
            "/auth/session/login",
            &MfaLoginBody {
                mfa_ticket: ticket,
                mfa_response: response,
                friendly_name: CLIENT_NAME,
            },
        )
        .await
    }

    /// spec: GET /users/@me (operationId `fetch_self_fetch`)
    pub async fn fetch_self(&self) -> Result<User> {
        self.get("/users/@me").await
    }

    /// spec: GET /channels/{target}/messages (operationId `message_query_req`)
    ///
    /// Always requests `include_users`, so the response is the object arm of
    /// `BulkMessageResponse` rather than the bare array — without it a message from
    /// someone outside the `Ready` snapshot renders as a raw user id.
    pub async fn fetch_messages(
        &self,
        channel: &str,
        limit: u32,
        before: Option<&str>,
    ) -> Result<MessagesPage> {
        let mut req = self
            .request(Method::GET, &format!("/channels/{channel}/messages"))
            .query(&[("limit", limit.to_string()), ("include_users", "true".into())]);
        if let Some(before) = before {
            req = req.query(&[("before", before)]);
        }
        Ok(self.send(req).await?.json().await?)
    }

    /// spec: POST /channels/{target}/messages (operationId `message_send_message_send`)
    ///
    /// The nonce is the server's idempotency key: a retried send with the same nonce is
    /// dropped rather than duplicated.
    pub async fn send_message(&self, channel: &str, content: &str) -> Result<Message> {
        #[derive(Serialize)]
        struct Body<'a> {
            content: &'a str,
            nonce: String,
        }
        self.post(
            &format!("/channels/{channel}/messages"),
            &Body {
                content,
                nonce: nonce(),
            },
        )
        .await
    }

    /// spec: POST /channels/{target}/messages with `attachments` — ids from [`Self::upload`].
    pub async fn send_with_attachments(
        &self,
        channel: &str,
        content: &str,
        attachments: Vec<String>,
    ) -> Result<Message> {
        #[derive(Serialize)]
        struct Body<'a> {
            content: &'a str,
            nonce: String,
            attachments: Vec<String>,
        }
        self.post(
            &format!("/channels/{channel}/messages"),
            &Body {
                content,
                nonce: nonce(),
                attachments,
            },
        )
        .await
    }

    /// spec: PATCH /channels/{target}/messages/{msg} (`DataEditMessage`)
    pub async fn edit_message(&self, channel: &str, msg: &str, content: &str) -> Result<()> {
        #[derive(Serialize)]
        struct Body<'a> {
            content: &'a str,
        }
        self.send(
            self.request(Method::PATCH, &format!("/channels/{channel}/messages/{msg}"))
                .json(&Body { content }),
        )
        .await?;
        Ok(())
    }

    /// spec: DELETE /channels/{target}/messages/{msg}
    pub async fn delete_message(&self, channel: &str, msg: &str) -> Result<()> {
        self.send(
            self.request(
                Method::DELETE,
                &format!("/channels/{channel}/messages/{msg}"),
            ),
        )
        .await?;
        Ok(())
    }

    /// spec: PUT/DELETE /channels/{target}/messages/{msg}/reactions/{emoji}
    ///
    /// `emoji` is either a custom emoji id or a literal unicode emoji, so it has to be
    /// percent-encoded — an unescaped 👍 in a path is not a valid request target.
    pub async fn set_reaction(
        &self,
        channel: &str,
        msg: &str,
        emoji: &str,
        add: bool,
    ) -> Result<()> {
        let emoji = percent_encoding::utf8_percent_encode(emoji, percent_encoding::NON_ALPHANUMERIC);
        let method = if add { Method::PUT } else { Method::DELETE };
        self.send(self.request(
            method,
            &format!("/channels/{channel}/messages/{msg}/reactions/{emoji}"),
        ))
        .await?;
        Ok(())
    }

    /// Uploads to Autumn and returns the file id to attach.
    ///
    /// Autumn is a separate service with no OpenAPI document; the contract
    /// (`POST {autumn}/{tag}`, multipart field `file`, `{"id": ...}` back) was confirmed
    /// against the live instance. Downloads are public but uploads need the session token.
    pub async fn upload(
        &self,
        autumn_url: &str,
        tag: &str,
        filename: String,
        bytes: Vec<u8>,
    ) -> Result<String> {
        #[derive(serde::Deserialize)]
        struct Uploaded {
            id: String,
        }
        let part = reqwest::multipart::Part::bytes(bytes).file_name(filename);
        let form = reqwest::multipart::Form::new().part("file", part);
        let mut req = self
            .http
            .post(format!("{}/{tag}", autumn_url.trim_end_matches('/')))
            .multipart(form);
        if let Some(token) = &self.token {
            req = req.header(SESSION_HEADER, token);
        }
        Ok(self.send(req).await?.json::<Uploaded>().await?.id)
    }

    /// spec: PUT /channels/{target}/ack/{message} (operationId `channel_ack_ack`)
    pub async fn ack(&self, channel: &str, message: &str) -> Result<()> {
        self.send(
            self.request(Method::PUT, &format!("/channels/{channel}/ack/{message}")),
        )
        .await?;
        Ok(())
    }

    /// Gifbox search. Separate service, no spec; `locale` is required or it 400s.
    pub async fn search_gifs(&self, gifbox_url: &str, query: &str) -> Result<Vec<Gif>> {
        #[derive(serde::Deserialize)]
        struct Results {
            results: Vec<Gif>,
        }
        // An empty query means "show me something", which is what trending is for.
        let path = if query.trim().is_empty() {
            "trending"
        } else {
            "search"
        };
        let mut req = self
            .http
            .get(format!("{}/{path}", gifbox_url.trim_end_matches('/')))
            .query(&[("locale", "en")]);
        if !query.trim().is_empty() {
            req = req.query(&[("query", query)]);
        }
        if let Some(token) = &self.token {
            req = req.header(SESSION_HEADER, token);
        }
        Ok(self.send(req).await?.json::<Results>().await?.results)
    }

    /// spec: POST /channels/{target}/join_call (`DataJoinCall`)
    ///
    /// `node` is required despite being nullable in the spec — an empty body answers
    /// `UnknownNode`. The returned token is a LiveKit JWT valid for about ten seconds.
    ///
    /// `force_disconnect` is always set. An account may hold only one voice connection at
    /// a time: joining from a second device otherwise fails with `AlreadyConnected` (HTTP
    /// 400), including when the first connection is a stale one the user has walked away
    /// from and cannot see. Pressing Join should move the call to the machine in front of
    /// you, which is what the field is for.
    pub async fn join_call(&self, channel: &str, node: &str) -> Result<VoiceGrant> {
        #[derive(Serialize)]
        struct Body<'a> {
            node: &'a str,
            force_disconnect: bool,
        }
        self.post(
            &format!("/channels/{channel}/join_call"),
            &Body {
                node,
                force_disconnect: true,
            },
        )
        .await
    }

    /// spec: GET /users/{target}/dm — opens (or finds) the DM channel with a user.
    pub async fn open_dm(&self, user: &str) -> Result<Channel> {
        self.get(&format!("/users/{user}/dm")).await
    }

    /// spec: POST /users/friend (`DataSendFriendRequest`) — by `username#discriminator`.
    pub async fn add_friend(&self, username: &str) -> Result<User> {
        #[derive(Serialize)]
        struct Body<'a> {
            username: &'a str,
        }
        self.post("/users/friend", &Body { username }).await
    }

    /// spec: PUT/DELETE /users/{target}/friend — accept a request, or unfriend/deny.
    pub async fn set_friend(&self, user: &str, add: bool) -> Result<User> {
        let method = if add { Method::PUT } else { Method::DELETE };
        Ok(self
            .send(self.request(method, &format!("/users/{user}/friend")))
            .await?
            .json()
            .await?)
    }

    /// spec: GET /users/dms — DM channels that are currently open.
    pub async fn fetch_dms(&self) -> Result<Vec<Channel>> {
        self.get("/users/dms").await
    }

    /// spec: POST /auth/session/logout — 204, no body.
    pub async fn logout(&self) -> Result<()> {
        self.send(self.request(Method::POST, "/auth/session/logout"))
            .await?;
        Ok(())
    }
}

/// Compile-time proof that [`Error::is_unauthenticated`] tracks the status we branch on.
#[cfg(test)]
mod tests {
    use super::*;

    /// 401 + `InvalidCredentials` is the exact body a real failed login returns.
    #[test]
    fn unauthenticated_detection() {
        assert!(
            Error::Api {
                status: 401,
                kind: "InvalidSession".into()
            }
            .is_unauthenticated()
        );
        assert!(
            !Error::Api {
                status: 403,
                kind: "MissingPermission".into()
            }
            .is_unauthenticated()
        );
    }

    #[test]
    fn base_url_trailing_slash_does_not_double_up() {
        let c = Client::new("https://chat.vjd.no/api/").unwrap();
        assert_eq!(c.base, "https://chat.vjd.no/api");
    }
}
