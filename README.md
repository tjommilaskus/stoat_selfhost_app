# Stoat self hosted Rust client

[![build](https://github.com/tjommilaskus/stoat_selfhost_app/actions/workflows/build.yml/badge.svg)](https://github.com/tjommilaskus/stoat_selfhost_app/actions/workflows/build.yml)

A small native desktop client for a **self-hosted [Stoat](https://github.com/revoltchat)
instance** (Stoat is the project formerly known as Revolt).

The official web client is good, but running it — or an Electron wrapper around it — means
shipping a browser engine to talk to your own server. This is a plain native app instead:
Rust, [GPUI](https://www.gpui.rs) for the interface, and no embedded browser. It is drawn to
look like the official web client, down to its colours, spacing and emoji.
It idles at **0% CPU**: nothing redraws until something changes. (The 135 MB figure from the
egui version has not been re-measured with a call connected yet.)

> **Alpha (0.0.3).** Runs on macOS, Linux and Windows — text, images, emoji and voice
> verified by hand on each. Still one instance and one pair of eyes; expect rough edges.

---

## What it does

**Chat**
- Servers, channels, direct messages, unread indicators
- Send, edit, delete, react
- Markdown rendering
- Attachments: drag-and-drop or a file picker, uploaded to Autumn, images shown inline
- Link previews, resolved by January server-side
- Colour emoji (Fluent 3D, as the web client shows them, with bundled Twemoji when
  offline), plus your instance's own custom emoji
- GIF search through your instance's gifbox
- Typing indicators, presence, and a member list with online/offline

**Voice**
- Join and leave voice channels, mute, see who is talking
- Joining moves the call to the machine you are on — an account can hold only one voice
  connection at a time
- Audio only — see [Not implemented](#not-implemented)

**Everything else**
- Desktop notifications when a message arrives in a channel you are not watching
- Read state synced with the server, so unread marks match the web client
- Message history cached to sqlite, so opening a channel does not wait on the network
- Session token stored in the OS keychain, never in a config file
- All service URLs editable in Settings

## Install

Grab a build from the [latest release](https://github.com/tjommilaskus/stoat_selfhost_app/releases),
or build it yourself — see [PACKAGING.md](PACKAGING.md).

Nothing is code-signed yet, so every platform will complain on first launch.

| | |
|---|---|
| **macOS** | Open `Stoat.dmg`, drag `Stoat.app` to Applications. Gatekeeper blocks unsigned apps: right-click → **Open**, or `xattr -dr com.apple.quarantine /Applications/Stoat.app`. Grant microphone access when asked — voice needs it. |
| **Linux** | Unpack the tarball and run `./install.sh` (installs to `~/.local/bin`, no root). Needs `libasound2` and `libpulse` present for voice. |
| **Windows** | Run `stoatapp.exe`. SmartScreen will warn: **More info → Run anyway**. |

## First run

1. Open **Settings** and point the URLs at your instance. They default to the author's
   server, so this is the first thing to change:

   | Service | Default |
   |---|---|
   | API | `https://chat.vjd.no/api` |
   | Gateway | `wss://chat.vjd.no/ws` |
   | Autumn (files) | `https://chat.vjd.no/autumn` |
   | January (embeds) | `https://chat.vjd.no/january` |
   | Gifbox | `https://chat.vjd.no/gifbox` |

   URL changes take effect on the next start.

2. Sign in with your email and password. The session token goes into the OS keychain, so
   you stay signed in without a password on disk.

## Using it

| | |
|---|---|
| Send | **Enter**. **Shift+Enter** for a newline. |
| Attach | The **+** button, or drop files anywhere on the window. |
| Emoji | The **:-)** button, or type a shortcode like `:fire:` — the full Emojibase set works, not just what the picker shows. |
| GIFs | The **GIF** button. Leave the search box empty for trending. |
| Edit / delete / react | Hover a message for its toolbar, or right-click it. |
| Voice | **Join** next to a voice channel. Mute and Leave appear at the bottom of the sidebar. |
| Friends | The **Friends** section in the sidebar — add by `username#0000`, accept or deny requests. Click any name to open a DM. |
| Member list | The people icon in the channel header. |

## Not implemented

- **Video and screen sharing.** The server grants permission for both, and LiveKit would
  carry them; they need a capture backend per platform, which is not written.
- **MFA login.** The API half exists, but there is no screen to type a code into, so an
  account with MFA enabled cannot sign in.
- Server and channel administration — creating servers, invites, roles, moderation.
- Message search, pinned messages, and replies as a threaded view.
- Older history loads with a **Load older messages** button rather than on scroll.

## Building

```sh
cargo run --release
```

The release profile uses fat LTO, so a clean build takes several minutes — most of it
linking libwebrtc. Platform prerequisites and packaging steps are in
[PACKAGING.md](PACKAGING.md).

```sh
cargo test        # 54 tests, no network required
```

## How it is put together

| | |
|---|---|
| `src/models.rs` | Types hand-written against `spec/openapi-0.14.3.json`, each carrying the schema it mirrors |
| `src/api.rs` | REST client |
| `src/ws.rs` | Bonfire gateway: bootstrap, event stream, keepalive, reconnect |
| `src/store.rs` | All client state; mutated only by gateway events |
| `src/net.rs` | The tokio side — owns the sockets, talks to the UI over channels |
| `src/session.rs` | What the interface acts on: selection, drafts, send rules |
| `src/ui/` | The GPUI interface, one file per surface (rail, sidebar, chat, composer, members…) |
| `src/theme.rs` | The web client's Material 3 palette, sizes and radii |
| `src/voice.rs` | LiveKit |
| `src/db.rs` | sqlite cache |

Two decisions worth knowing about:

**The types are hand-written, not generated.** The instance serves a live OpenAPI document,
but it models its unions as untagged `oneOf`s with no discriminator — a generated client
deserializes those into whichever variant happens to match first, and fails silently when
none does. The Bonfire gateway protocol is not in that spec at all; those frames were
captured from a live instance. `spec/openapi-0.14.3.json` is vendored so every type stays
checkable against the exact version it was written for.

**The interface owns the state; the network thread owns the sockets.** They communicate over two
channels and share nothing, so the paint loop can never block on a lock. The UI repaints on
events rather than on a timer, which is where the idle CPU figure comes from.

## Licence

The bundled fonts and emoji keep their own licences: Inter under the
[SIL Open Font License](assets/Inter-OFL.txt), Material Symbols under the
[Apache License 2.0](assets/MaterialSymbols-LICENSE.txt), and Twemoji artwork under CC-BY 4.0.
