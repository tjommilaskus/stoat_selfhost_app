//! The tokio side of the app.
//!
//! egui owns the main thread and the [`crate::store::Store`]; this owns the sockets. They
//! talk over two channels and nothing else — no shared state, no mutex the paint loop can
//! block on. Every [`Update`] pushed to the UI is followed by `request_repaint`, which is
//! what keeps the client event-driven instead of polling.

use crate::config::Settings;
use crate::models::{MessagesPage, ResponseLogin, User};
use crate::{api, ws};
use eframe::egui;
use std::sync::mpsc as sync_mpsc;
use tokio::sync::mpsc as tokio_mpsc;

pub const PAGE_SIZE: u32 = 50;

#[derive(Debug)]
pub enum Command {
    Login { email: String, password: String },
    Logout,
    /// `before` is the oldest id already held, for scroll-back paging.
    FetchMessages {
        channel: String,
        before: Option<String>,
    },
    Send { channel: String, content: String },
    /// Uploads each path to Autumn, then sends one message carrying all of them.
    SendFiles {
        channel: String,
        content: String,
        paths: Vec<std::path::PathBuf>,
    },
    Edit { channel: String, message: String, content: String },
    Delete { channel: String, message: String },
    React {
        channel: String,
        message: String,
        emoji: String,
        add: bool,
    },
    Ack { channel: String, message: String },
    OpenDm { user: String },
    AddFriend { username: String },
    SetFriend { user: String, add: bool },
    SearchGifs { query: String },
    JoinVoice { channel: String },
    LeaveVoice,
    SetMuted(bool),
}

#[derive(Debug)]
pub enum Update {
    LoggedIn(Box<User>),
    LoginFailed(String),
    LoggedOut,
    Connected,
    Disconnected(String),
    Event(Box<ws::Event>),
    Messages {
        channel: String,
        page: Box<MessagesPage>,
        /// False once the server returns a short page — the channel has no more history.
        more: bool,
    },
    /// A DM channel was opened; the UI selects it.
    DmOpened(Box<crate::models::Channel>),
    Gifs(Vec<crate::models::Gif>),
    Voice(crate::voice::VoiceUpdate),
    Failed(String),
}

/// Clonable handle that pushes an update and wakes the UI for it.
#[derive(Clone)]
struct Notifier {
    tx: sync_mpsc::Sender<Update>,
    ctx: egui::Context,
}

impl Notifier {
    fn send(&self, update: Update) {
        // A closed channel means the window is gone; the worker unwinds on its own.
        if self.tx.send(update).is_ok() {
            self.ctx.request_repaint();
        }
    }
}

pub struct Handle {
    pub tx: tokio_mpsc::UnboundedSender<Command>,
    pub rx: sync_mpsc::Receiver<Update>,
}

impl Handle {
    pub fn send(&self, cmd: Command) {
        let _ = self.tx.send(cmd);
    }
}

/// Starts the worker thread. Returns immediately; the first updates arrive asynchronously.
pub fn spawn(ctx: egui::Context, settings: Settings) -> Handle {
    let (cmd_tx, cmd_rx) = tokio_mpsc::unbounded_channel();
    let (up_tx, up_rx) = sync_mpsc::channel();
    let note = Notifier { tx: up_tx, ctx };

    std::thread::Builder::new()
        .name("stoatapp-net".into())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tokio runtime");
            rt.block_on(worker(settings, cmd_rx, note));
        })
        .expect("spawn net thread");

    Handle {
        tx: cmd_tx,
        rx: up_rx,
    }
}

async fn worker(
    settings: Settings,
    mut cmd_rx: tokio_mpsc::UnboundedReceiver<Command>,
    note: Notifier,
) {
    let Ok(mut client) = api::Client::new(&settings.api_url) else {
        note.send(Update::Failed("could not build an HTTP client".into()));
        return;
    };
    let mut gateway: Option<tokio::task::JoinHandle<()>> = None;
    // The call, if any. Held here rather than in a task so mute can reach it.
    let mut voice: Option<crate::voice::Session> = None;
    let mut voice_events: Option<tokio::sync::mpsc::UnboundedReceiver<livekit::RoomEvent>> = None;

    // A token in the keyring means we can skip the login screen entirely.
    if let Some(token) = settings.token() {
        client.set_token(Some(token.clone()));
        match client.fetch_self().await {
            Ok(me) => {
                note.send(Update::LoggedIn(Box::new(me)));
                gateway = Some(start_gateway(&settings, token, note.clone()));
            }
            Err(e) if e.is_unauthenticated() => {
                settings.clear_token();
                client.set_token(None);
            }
            Err(e) => note.send(Update::Failed(e.to_string())),
        }
    }

    loop {
        let cmd = tokio::select! {
            cmd = cmd_rx.recv() => match cmd {
                Some(cmd) => cmd,
                None => break,
            },
            // Room events only matter while a call is up; `None` disables this arm.
            Some(event) = async {
                match voice_events.as_mut() {
                    Some(rx) => rx.recv().await,
                    None => std::future::pending().await,
                }
            } => {
                if let Some(session) = &voice
                    && let Some(update) = crate::voice::digest(&event, session)
                {
                    let left = update == crate::voice::VoiceUpdate::Left;
                    note.send(Update::Voice(update));
                    if left {
                        voice = None;
                        voice_events = None;
                    }
                }
                continue;
            }
        };
        match cmd {
            Command::Login { email, password } => {
                match login(&client, &email, &password).await {
                    Ok(token) => {
                        if let Err(e) = settings.set_token(&token) {
                            // Not fatal: the session works, it just will not survive a
                            // restart. Say so rather than failing the login.
                            note.send(Update::Failed(format!("keyring write failed: {e}")));
                        }
                        client.set_token(Some(token.clone()));
                        match client.fetch_self().await {
                            Ok(me) => {
                                note.send(Update::LoggedIn(Box::new(me)));
                                if let Some(g) = gateway.take() {
                                    g.abort();
                                }
                                gateway = Some(start_gateway(&settings, token, note.clone()));
                            }
                            Err(e) => note.send(Update::LoginFailed(e.to_string())),
                        }
                    }
                    Err(e) => note.send(Update::LoginFailed(e)),
                }
            }

            Command::Logout => {
                if let Some(g) = gateway.take() {
                    g.abort();
                }
                // Best-effort: drop the local credential even if the server call fails,
                // otherwise a network blip leaves the user seemingly unable to log out.
                let _ = client.logout().await;
                settings.clear_token();
                client.set_token(None);
                note.send(Update::LoggedOut);
            }

            Command::FetchMessages { channel, before } => {
                let (client, note) = (client.clone(), note.clone());
                tokio::spawn(async move {
                    match client
                        .fetch_messages(&channel, PAGE_SIZE, before.as_deref())
                        .await
                    {
                        Ok(page) => {
                            let more = page.messages.len() as u32 >= PAGE_SIZE;
                            note.send(Update::Messages {
                                channel,
                                page: Box::new(page),
                                more,
                            });
                        }
                        Err(e) => note.send(Update::Failed(e.to_string())),
                    }
                });
            }

            // The sent message comes back over the gateway as a `Message` event, so
            // there is nothing to report on success.
            Command::Send { channel, content } => {
                let (client, note) = (client.clone(), note.clone());
                tokio::spawn(async move {
                    if let Err(e) = client.send_message(&channel, &content).await {
                        note.send(Update::Failed(format!("send failed: {e}")));
                    }
                });
            }

            Command::SendFiles {
                channel,
                content,
                paths,
            } => {
                let (client, note, autumn) =
                    (client.clone(), note.clone(), settings.autumn_url.clone());
                tokio::spawn(async move {
                    let mut ids = Vec::new();
                    for path in paths {
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "file".into());
                        match tokio::fs::read(&path).await {
                            Ok(bytes) => {
                                match client.upload(&autumn, "attachments", name, bytes).await {
                                    Ok(id) => ids.push(id),
                                    Err(e) => {
                                        note.send(Update::Failed(format!("upload failed: {e}")));
                                        return;
                                    }
                                }
                            }
                            Err(e) => {
                                note.send(Update::Failed(format!("{}: {e}", path.display())));
                                return;
                            }
                        }
                    }
                    if let Err(e) = client.send_with_attachments(&channel, &content, ids).await {
                        note.send(Update::Failed(format!("send failed: {e}")));
                    }
                });
            }

            // Edits, deletes and reactions all come back over the gateway, so the store
            // updates itself; only failures need reporting.
            Command::Edit {
                channel,
                message,
                content,
            } => {
                let (client, note) = (client.clone(), note.clone());
                tokio::spawn(async move {
                    if let Err(e) = client.edit_message(&channel, &message, &content).await {
                        note.send(Update::Failed(format!("edit failed: {e}")));
                    }
                });
            }

            Command::Delete { channel, message } => {
                let (client, note) = (client.clone(), note.clone());
                tokio::spawn(async move {
                    if let Err(e) = client.delete_message(&channel, &message).await {
                        note.send(Update::Failed(format!("delete failed: {e}")));
                    }
                });
            }

            Command::React {
                channel,
                message,
                emoji,
                add,
            } => {
                let (client, note) = (client.clone(), note.clone());
                tokio::spawn(async move {
                    if let Err(e) = client.set_reaction(&channel, &message, &emoji, add).await {
                        note.send(Update::Failed(format!("reaction failed: {e}")));
                    }
                });
            }

            Command::OpenDm { user } => {
                let (client, note) = (client.clone(), note.clone());
                tokio::spawn(async move {
                    match client.open_dm(&user).await {
                        Ok(channel) => note.send(Update::DmOpened(Box::new(channel))),
                        Err(e) => note.send(Update::Failed(format!("could not open DM: {e}"))),
                    }
                });
            }

            Command::AddFriend { username } => {
                let (client, note) = (client.clone(), note.clone());
                tokio::spawn(async move {
                    if let Err(e) = client.add_friend(&username).await {
                        note.send(Update::Failed(format!("friend request failed: {e}")));
                    }
                });
            }

            // The resulting relationship change arrives over the gateway as
            // `UserRelationship`, so there is nothing to report on success.
            Command::SetFriend { user, add } => {
                let (client, note) = (client.clone(), note.clone());
                tokio::spawn(async move {
                    if let Err(e) = client.set_friend(&user, add).await {
                        note.send(Update::Failed(format!("could not update friend: {e}")));
                    }
                });
            }

            Command::SearchGifs { query } => {
                let (client, note, gifbox) = (
                    client.clone(),
                    note.clone(),
                    settings.gifbox_url.clone(),
                );
                tokio::spawn(async move {
                    match client.search_gifs(&gifbox, &query).await {
                        Ok(gifs) => note.send(Update::Gifs(gifs)),
                        Err(e) => note.send(Update::Failed(format!("gif search failed: {e}"))),
                    }
                });
            }

            Command::JoinVoice { channel } => {
                // Leave any existing call first: one microphone, one room.
                if let Some(old) = voice.take() {
                    voice_events = None;
                    old.leave().await;
                }
                note.send(Update::Voice(crate::voice::VoiceUpdate::Connecting(
                    channel.clone(),
                )));
                match crate::voice::Session::join(&client, &channel).await {
                    Ok((session, events)) => {
                        note.send(Update::Voice(crate::voice::VoiceUpdate::Joined(
                            channel.clone(),
                        )));
                        note.send(Update::Voice(crate::voice::VoiceUpdate::Participants {
                            users: session.participants(),
                            speaking: Vec::new(),
                        }));
                        voice = Some(session);
                        voice_events = Some(events);
                    }
                    Err(e) => note.send(Update::Voice(crate::voice::VoiceUpdate::Failed(e))),
                }
            }

            Command::LeaveVoice => {
                voice_events = None;
                if let Some(session) = voice.take() {
                    session.leave().await;
                }
                note.send(Update::Voice(crate::voice::VoiceUpdate::Left));
            }

            Command::SetMuted(muted) => {
                if let Some(session) = &mut voice {
                    session.set_muted(muted);
                    note.send(Update::Voice(crate::voice::VoiceUpdate::Muted(muted)));
                }
            }

            // Read state is advisory; a failed ack costs an unread dot, not data.
            Command::Ack { channel, message } => {
                let client = client.clone();
                tokio::spawn(async move {
                    let _ = client.ack(&channel, &message).await;
                });
            }
        }
    }
}

/// Returns the session token, or a message fit to show under the password field.
async fn login(client: &api::Client, email: &str, password: &str) -> Result<String, String> {
    match client.login(email, password).await {
        Ok(ResponseLogin::Success(s)) => Ok(s.token),
        Ok(ResponseLogin::Mfa { .. }) => {
            // ponytail: no account on this instance has MFA enabled. The two-step flow is
            // already in `api::login_mfa`; this needs a second UI screen to collect the
            // code, which is not worth building blind.
            Err("this account requires MFA, which this build cannot prompt for yet".into())
        }
        Ok(ResponseLogin::Disabled { .. }) => Err("this account is disabled".into()),
        Err(e) if e.is_unauthenticated() => Err("incorrect email or password".into()),
        Err(e) => Err(e.to_string()),
    }
}

fn start_gateway(settings: &Settings, token: String, note: Notifier) -> tokio::task::JoinHandle<()> {
    let ws_url = settings.ws_url.clone();
    tokio::spawn(async move {
        let connected = note.clone();
        let err = ws::run(ws_url, token, move |event| {
            if matches!(event, ws::Event::Ready { .. }) {
                connected.send(Update::Connected);
            }
            connected.send(Update::Event(Box::new(event)));
        })
        .await;
        note.send(Update::Disconnected(err.to_string()));
    })
}
