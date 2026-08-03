//! Voice channels, over the instance's LiveKit node.
//!
//! Audio I/O is entirely libwebrtc's: [`PlatformAudio`] enables the platform Audio Device
//! Module (CoreAudio / WASAPI / PulseAudio-ALSA), which both captures the microphone and
//! plays remote participants back. That is why there is no `cpal` here and no mixing code
//! — publishing an `RtcAudioSource::Device` track is the whole capture path, and remote
//! tracks render through the same ADM without us touching a sample.
//!
//! Video and screen share are deliberately absent. The `join_call` grant permits them
//! (`canPublishSources` includes `screen_share`), but they need per-platform capture
//! backends; audio is the whole scope here.

use crate::api;
use livekit::prelude::*;
use livekit::options::TrackPublishOptions;
use livekit::{PlatformAudio, RoomOptions};

/// The voice node the instance advertises. `join_call` rejects a request with no node
/// (`UnknownNode`), so this is required, not optional.
pub const NODE: &str = "worldwide";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceUpdate {
    Connecting(String),
    /// Connected to the call in this channel.
    Joined(String),
    Left,
    /// Everyone currently in the call, by user id, plus who is talking right now.
    Participants {
        users: Vec<String>,
        speaking: Vec<String>,
    },
    Muted(bool),
    Failed(String),
}

/// A live call. Dropping this leaves the room.
pub struct Session {
    room: Room,
    mic: LocalTrackPublication,
    /// Held for as long as the call lasts: the ADM is reference-counted and shuts down
    /// when the last handle goes away, which would silence playback mid-call.
    _audio: PlatformAudio,
    pub channel: String,
    pub muted: bool,
}

impl Session {
    /// Asks the API for a token and joins. The LiveKit JWT is valid for roughly ten
    /// seconds, so the fetch and the connect have to stay in one call — do not split
    /// these or the token will expire in between.
    pub async fn join(
        client: &api::Client,
        channel: &str,
    ) -> Result<(Self, tokio::sync::mpsc::UnboundedReceiver<RoomEvent>), String> {
        let grant = client
            .join_call(channel, NODE)
            .await
            .map_err(|e| format!("could not get a voice token: {e}"))?;

        // Enabling the platform ADM can fail on a machine with no audio devices at all.
        let audio = PlatformAudio::new().map_err(|e| format!("no usable audio device: {e}"))?;

        let (room, events) = Room::connect(&grant.url, &grant.token, RoomOptions::default())
            .await
            .map_err(|e| format!("voice server refused the connection: {e}"))?;

        let track = LocalAudioTrack::create_audio_track("microphone", audio.rtc_source());
        let mic = room
            .local_participant()
            .publish_track(
                LocalTrack::Audio(track),
                TrackPublishOptions {
                    source: TrackSource::Microphone,
                    // Opus DTX: stop sending during silence. On a home uplink behind a
                    // tunnel that is the cheapest win available.
                    dtx: true,
                    red: true,
                    ..Default::default()
                },
            )
            .await
            .map_err(|e| format!("could not publish the microphone: {e}"))?;

        Ok((
            Self {
                room,
                mic,
                _audio: audio,
                channel: channel.to_owned(),
                muted: false,
            },
            events,
        ))
    }

    /// Everyone in the room, by LiveKit identity — which the API sets to the Stoat user
    /// id, so these map straight onto the user store.
    pub fn participants(&self) -> Vec<String> {
        let mut users = vec![self.room.local_participant().identity().to_string()];
        users.extend(
            self.room
                .remote_participants()
                .values()
                .map(|p| p.identity().to_string()),
        );
        users.sort();
        users
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
        if muted {
            self.mic.mute();
        } else {
            self.mic.unmute();
        }
    }

    pub async fn leave(self) {
        let _ = self.room.close().await;
    }
}

/// Maps a room event onto something the UI cares about. Returns `None` for the many
/// events that do not change what is on screen.
pub fn digest(event: &RoomEvent, session: &Session) -> Option<VoiceUpdate> {
    match event {
        RoomEvent::ParticipantConnected(_) | RoomEvent::ParticipantDisconnected(_) => {
            Some(VoiceUpdate::Participants {
                users: session.participants(),
                speaking: Vec::new(),
            })
        }
        RoomEvent::ActiveSpeakersChanged { speakers } => Some(VoiceUpdate::Participants {
            users: session.participants(),
            speaking: speakers.iter().map(|p| p.identity().to_string()).collect(),
        }),
        RoomEvent::Disconnected { .. } => Some(VoiceUpdate::Left),
        _ => None,
    }
}
