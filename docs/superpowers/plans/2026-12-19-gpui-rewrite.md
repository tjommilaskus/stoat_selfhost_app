# GPUI rewrite Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the egui front end with GPUI, styled to match the Stoat web client served by `chat.vjd.no`, keeping every 0.0.3 feature.

**Architecture:** Network, gateway, store, sqlite, voice and config modules stay as they are. The UI-agnostic logic that lives in `app.rs` today (update handling, selection, acks, notifications, URL builders, text helpers) moves into plain Rust modules with unit tests. GPUI views then only render `Session` state and send `net::Command`s. `gpui-component` supplies text inputs, markdown, the message scroller and menus, re-themed with Stoat tokens. Everything else is hand-written GPUI.

**Tech Stack:** Rust 2024, `gpui =0.3.0`, `gpui-component =1.0.0`, GPUI platform crates `=0.3.0`, tokio (existing), reqwest (existing), Inter (bundled), Material Symbols (to bundle).

**Spec:** `docs/superpowers/specs/2026-12-19-gpui-rewrite-design.md`

## Global Constraints

- `gpui = "=0.3.0"` and `gpui-component = "=1.0.0"`, pinned together. Platform crates are also `=0.3.0`: `gpui_platform` on Linux/Windows (features `font-kit`, `wayland`, `x11`, `runtime_shaders`, `default-features = false`) and `gpui_platform_apple` on macOS (`font-kit`, `runtime_shaders`). This mirrors `gpui-component` 1.0.0's own dev-dependencies. Follow gpui.rs/get-started for the constructor.
- No behaviour change in `api.rs`, `ws.rs`, `store.rs`, `db.rs`, `voice.rs`, `config.rs`, `models.rs`. `net.rs` changes only how the UI is woken.
- Keep the `main.rs` workarounds (the rustls `aws_lc_rs` provider install before any socket, and the macOS notification bundle id), the `build.rs` `-ObjC` link argument, and the `.cargo/config.toml` Windows `crt-static`.
- Window: default 1000×700, minimum 600×400, title `Stoat`.
- Feature set is exactly 0.0.3's. The web client decides layout and placement. No dead UI for features this app lacks.
- Never run `cargo fmt`. The repo is hand-formatted; match the surrounding style by hand.
- `reference/` (screenshots) is gitignored and never committed.
- Event-driven redraw: no frame loop. The only timers are typing-indicator expiry and running animations.
- Animate only what the reference animates (hover fades, the rail indicator, popovers and modals opening), with its durations and easing from `reference.md`. Nothing extra.
- Commit messages end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Review Focus

1. **Long content:** a 4,000-character message, a 200-character unbroken URL, or a 60-line code block wraps or scrolls inside the message column. It never widens the window or pushes the member list off-screen. (Task 7 check.)
2. **Media that fails to load** (404 avatar, Autumn down, broken embed): the reserved box stays the metadata size and shows a neutral placeholder. No layout jump, no panic. (Task 5 test, Task 7 check.)
3. **Typing indicator with no further events:** it disappears 5 s (`TYPING_TTL`) after the last `ChannelStartTyping` even if nothing else arrives. (Task 3 test.)
4. **Overflow at minimum window size** (600×400, 30 servers and DMs): the rail and sidebar scroll, and the composer stays visible. (Task 5 and 6 checks.)
5. **Reconnect mid-session:** after the gateway drops and returns, status reflects it, history has no duplicates, and the selected channel stays selected. (Task 3 test.)

---

## File Structure

| File | Responsibility |
|---|---|
| `src/text.rs` | Pure text helpers moved from `app.rs`, with their tests: emoji segmentation, shortcodes, autolink, sizes, times, embed preview, emoji tables |
| `src/session.rs` | UI-agnostic client state and logic moved from `App`: applies `net::Update`s, selection, acks, notifications, author/avatar/URL resolution, member and voice lists, message grouping |
| `src/http.rs` | `gpui::http_client::HttpClient` implemented on `reqwest`, so `img(url)` loads |
| `src/theme.rs` | Stoat tokens from the reference capture. Installs fonts and writes tokens into `gpui_component::Theme`. Material Symbols codepoints |
| `src/ui/mod.rs` | Root view `Stoat`: owns `Session` and input entities, pumps updates, lays out panels, overlays |
| `src/ui/login.rs` | Login screen |
| `src/ui/rail.rs` | Server rail |
| `src/ui/sidebar.rs` | Channel list, home (friends and DMs), voice bar |
| `src/ui/chat.rs` | Channel header, message list, message row, hover toolbar, context menu, typing line |
| `src/ui/composer.rs` | Composer, staged files, emoji picker, GIF picker |
| `src/ui/members.rs` | Member list |
| `src/ui/settings.rs` | Settings modal |
| `docs/superpowers/reference.md` | Measured tokens and per-screen layout notes (no conversation content) |
| `assets/MaterialSymbols*.ttf`, `assets/MaterialSymbols-LICENSE.txt` | Icon font and its Apache-2.0 licence |
| Deleted: `src/app.rs` | |

---

### Task 1: Capture the reference

**Files:**
- Create: `docs/superpowers/reference.md`
- Create (gitignored): `reference/*.png`

**Interfaces:**
- Produces: `reference.md` with (a) a token table mapping each `--md-sys-color-*` role to its computed hex (`primary`, `on-primary`, `primary-container`, `on-primary-container`, `secondary`, `secondary-container`, `on-secondary-container`, `surface`, `surface-dim`, `surface-container-lowest`, `surface-container-low`, `surface-container`, `surface-container-high`, `surface-container-highest`, `on-surface`, `on-surface-variant`, `outline`, `outline-variant`, `error`, `on-error`, plus any other role the page sets); (b) the radii, gaps and type scale (size, weight, line height) the client uses; (c) the Material Symbols variant in use; (d) one section per screen, listing each element's size, padding, colour role, font and hover/active state, plus any animation's property, duration and easing; (e) the message-grouping rule (same author, and the time gap that breaks a group).

- [ ] **Step 1:** Load the Chrome tools in one ToolSearch call, call `tabs_context_mcp`, and open `https://chat.vjd.no` in a **new** tab. Resize to 1000×700. If it is not signed in, stop and ask the owner to sign in. Never type their credentials.
- [ ] **Step 2:** Read tokens with `javascript_tool`: `getComputedStyle(document.documentElement)` for every property starting `--md-sys-color-`, `--borderRadius-`, `--gap-`, plus `document.fonts` for the loaded families. Record them in the table.
- [ ] **Step 3:** Screenshot each screen into `reference/` and note its measurements: `login` (never sign out yourself: ask the owner whether they will sign out and back in themselves for this one shot; if not, note "login: not captured", and Task 4 builds it from the tokens plus the input and button styles measured on other screens), `home` (friends and DMs), `server-channel`, `dm`, `members`, `voice` (only if a call is already running: **do not join**), `message-hover`, `message-context-menu`, `emoji-picker`, `gif-picker`, `settings`, `rail-overflow` (shrink the window). Look only: never send, react, edit, join or change a setting.
- [ ] **Step 4:** For hover and active states, measure with `javascript_tool` (computed `background-color`, `transition` on the hovered element) rather than guessing from pixels.
- [ ] **Step 5:** Verify: every screen above has either a png or a written reason, and the token table has no empty cells. `git status` shows no files under `reference/`.
- [ ] **Step 6: Commit** `docs/superpowers/reference.md` ("Reference: Stoat web client tokens and layout").

### Task 2: Move pure text helpers into `src/text.rs`

**Files:**
- Create: `src/text.rs`
- Modify: `src/app.rs` (remove moved items, `use crate::text::*`), `src/main.rs` (`mod text;`)

**Interfaces:**
- Produces (all `pub(crate)`, same signatures as today in `app.rs`): `expand_shortcodes(&str) -> String`, `shortcode_emoji(&str) -> Option<&'static str>`, `enum Segment<'a> { Text(&'a str), Custom(&'a str), Unicode(&'a str) }`, `split_emoji(&str) -> Vec<Segment<'_>>`, `has_emoji(&str) -> bool`, `twemoji(&str) -> Option<&'static [u8]>`, `is_emoji_id(&str) -> bool`, `autolink(&str) -> String`, `human_size(i64) -> String`, `format_time(&str) -> String`, `clock_time(&str) -> String`, `embed_preview(&models::Embed) -> Option<(String, u32, u32, Option<String>)>`, `UNICODE_EMOJI`, `QUICK_REACTIONS`.

- [ ] **Step 1:** Move the items above and their `#[cfg(test)]` tests from `app.rs` into `text.rs` unchanged.
- [ ] **Step 2:** Run `cargo test`. Expected: 37 passed, the same count as before the move.
- [ ] **Step 3: Commit** ("Move text helpers out of the egui module").

### Task 3: Replace the shell: `Session`, net wake-up, GPUI window

**Files:**
- Create: `src/session.rs`, `src/ui/mod.rs`
- Modify: `src/net.rs`, `src/main.rs`, `Cargo.toml`
- Delete: `src/app.rs`, `src/theme.rs` (recreated in Task 4)

**Interfaces:**
- Consumes: `text::*` (Task 2).
- Produces:
  - `net::spawn(settings: Settings) -> Handle`, with `Handle { tx: tokio_mpsc::UnboundedSender<Command>, rx: tokio_mpsc::UnboundedReceiver<Update> }`. `Notifier` loses its `egui::Context` and the `request_repaint` call. Tokio's mpsc is runtime-agnostic, so the GPUI side can `.recv().await` it on GPUI's executor. No new dependency.
  - `session::Session` with fields lifted from `App`: `settings`, `store`, `db: Option<Db>`, `logged_in`, `logging_in`, `login_error: Option<String>`, `selected: Option<String>`, `rail_server: Option<String>`, `fetching: HashSet<String>`, `has_more: HashSet<String>`, `status: String`, `error: Option<String>`, `pending: Vec<PathBuf>`, `gif_results: Vec<Gif>`, `voice_channel: Option<String>`, `voice_connecting: bool`, `voice_users: Vec<String>`, `voice_speaking: Vec<String>`, `muted: bool`, plus `out: tokio_mpsc::UnboundedSender<Command>`.
  - Methods: `Session::new(settings, out, db: Option<Db>) -> Self` (warms users from `db` when present, as `App::new` does; `main` passes `Db::open()`, tests pass `None` so they never touch the real cache), `apply(&mut self, update: Update, focused: bool)` (the body of `App::drain` for one update), `select(&mut self, channel: String)`, `send(&self, cmd: Command)`, `author_label(&self, channel: &str, user: &str) -> String`, `avatar_uri(&self, channel: &str, user: &str) -> String`, `dm_avatar(&self, channel: &str) -> String`, `autumn(&self, file: &File) -> String`, `proxy(&self, url: &str) -> String`, `emoji_url(&self, id: &str) -> String`, `to_markdown(&self, content: &str) -> String`, `typing_deadline(&self, channel: &str) -> Option<Instant>` (the earliest moment a current typer expires), `starts_group(prev: Option<&Message>, msg: &Message) -> bool` (rule from `reference.md`, section (e)).
  - `ui::Stoat` root view: `Stoat::new(window, cx) -> Self`. On creation it `cx.spawn`s a loop that awaits `rx.recv()`, calls `session.apply(update, window.is_window_active())` and then `cx.notify()`.

- [ ] **Step 1: Write the failing tests** in `src/session.rs`. Build a `Session` with a test `out` channel, so no network is involved.
  - `select_fetches_once`: `select("01CH")` twice sends exactly one `Command::FetchMessages { channel: "01CH", before: None }`.
  - `messages_page_clears_fetching_and_tracks_more`: after `apply(Update::Messages { channel: "01CH", page, more: true })`, `fetching` lacks `"01CH"` and `has_more` contains it. With `more: false`, `has_more` lacks it.
  - `logged_out_resets`: after `apply(Update::LoggedOut)`, `logged_in == false`, `selected == None`, `store.ready == false`.
  - `typing_expires_without_events` (Review Focus 3): after a `ChannelStartTyping` event, `typing_deadline("01CH")` is `Some(t)` with `now < t <= now + TYPING_TTL`. Then backdate that entry in `store.typing` (it is `pub`) to `now - TYPING_TTL`: `typing_deadline` is `None` and `store.typing_in("01CH")` is empty.
  - `reconnect_keeps_selection_and_dedupes` (Review Focus 5): select `"01CH"`, apply a page with message `01MSG`, apply `Update::Disconnected(..)` then `Update::Connected` and the same page again. Expect `selected == Some("01CH")`, exactly one `01MSG`, and `status == "connected"`.
  - `starts_group_rules`: same author within the gap gives `false`; a different author gives `true`; same author past the gap gives `true`; no previous message gives `true`.
- [ ] **Step 2:** Run `cargo test session`. Expected: FAIL (module missing).
- [ ] **Step 3:** Implement `session.rs` by lifting the bodies from `app.rs` (`drain`, `select`, `notify`, `ack_latest`, `author_label`, `proxy`, `autumn`, `avatar_uri`, `dm_avatar`, `to_markdown`, `expand_emoji`). Keep their comments. Notifications still spawn off-thread.
- [ ] **Step 4:** Run `cargo test`. Expected: all pass (37 + 6).
- [ ] **Step 5:** Swap the dependencies. Remove `eframe`, `egui_extras`, `egui_commonmark`. Add `gpui`, `gpui-component` and the platform crates (Global Constraints). Delete `app.rs` and `theme.rs`. Rewrite `main.rs`'s `eframe::run_native` as a GPUI application that calls `gpui_component::init`, opens one window at 1000×700 (min 600×400, title `Stoat`) wrapping `Stoat` in `gpui_component::Root`, and keeps the rustls and notification workarounds above it. `Stoat::render` shows `session.status` centred for now.
- [ ] **Step 6:** Run `cargo run`. Expected: a window titled Stoat. With a saved keychain token, the status goes `connecting…` → `connected`. After 30 s idle, `ps -o %cpu -p <pid>` reads ≤ 1.0.
- [ ] **Step 7: Commit** ("Replace egui shell with GPUI; lift client logic into Session").

### Task 4: Theme, fonts, icons, login screen, settings, error banner

**Files:**
- Create: `src/theme.rs`, `src/ui/login.rs`, `src/ui/settings.rs`, `assets/MaterialSymbols<Variant>.ttf`, `assets/MaterialSymbols-LICENSE.txt`
- Modify: `src/ui/mod.rs`

**Interfaces:**
- Consumes: `reference.md` tokens and type scale; `Session`.
- Produces:
  - `theme.rs`: one `pub const` per token role, named after the role in SCREAMING_SNAKE (`SURFACE_CONTAINER_LOW: Rgba`, `ON_SURFACE_VARIANT: Rgba`, …), values from the token table; radius and gap constants (`RADIUS_SM`, `RADIUS_MD`, `RADIUS_LG`, `GAP_SM`, `GAP_MD`, `GAP_LG`, …) as `Pixels`; `pub fn install(cx: &mut App)` that loads Inter and Material Symbols into the text system, then sets `gpui_component::Theme` colours (background, foreground, primary, input, border, popover, muted, …) from those constants, so library widgets match; `pub fn icon(name: Icon) -> impl IntoElement` rendering a Material Symbols glyph by codepoint; `pub enum Icon` with one variant per icon the screens use, each mapped to its codepoint.
  - `ui::login::render(stoat: &mut Stoat, window, cx) -> impl IntoElement`. Email and password are `Entity<InputState>`s owned by `Stoat` (password masked). Enter in either input, or the button, submits through the same guard as today: not already logging in, both fields non-empty. The password is cleared on submit.
  - `ui::settings`: a modal over the window with five URL inputs, Save / Reset to defaults / Revert, and the note "URL changes apply on the next start." Opened from the login screen and from the rail.
  - Error banner: dismissable, on top, showing `session.error`.
- [ ] **Step 1:** Download Material Symbols (the variant `reference.md` names) as a static TTF from the google/material-design-icons repository, together with its licence. Read the licence before adding it.
- [ ] **Step 2:** Implement `theme.rs`, login, settings and the banner, styled per the `reference.md` login and settings sections.
- [ ] **Step 3:** Verify by running the app signed out (`Logout` from a signed-in session, or a missing keychain entry). Screenshot the login screen at 1000×700 and compare it with `reference/login.png` (if it was captured; otherwise check it against the tokens and shared input and button styles). List any remaining differences in the commit message. A wrong password shows the error. Save writes `config.toml`.
- [ ] **Step 4: Commit** ("Stoat theme, login and settings").

### Task 5: Image loading, layout shell and server rail

**Files:**
- Create: `src/http.rs`, `src/ui/rail.rs`
- Modify: `src/main.rs` (`App::set_http_client`), `src/ui/mod.rs` (panel layout: rail | sidebar | chat | members)

**Interfaces:**
- Produces:
  - `http::ReqwestClient` implementing `gpui::http_client::HttpClient`, built on its own `reqwest::Client` running on a dedicated tokio runtime handle. GPUI's executor is not tokio, so requests must be spawned onto that handle. `pub fn install(cx: &mut App)`.
  - `ui::rail::render(stoat, window, cx)`: home, you (not clickable, tooltip with your name), DMs (most recent first), a separator, servers (sorted by name, falling back to the first letter of the name), then settings and sign-out pinned at the bottom. Presence dots on avatars if the reference shows them. Placement and styling follow `reference.md`'s rail section where it differs. The entries scroll when they overflow. The selection and hover indicator animates per the reference timing. Click behaviour matches today: a DM sets `rail_server = None` and `select(dm)`; a server sets `rail_server`. Home is lit only when no DM is open.
  - `ui::avatar(uri: String, size: Pixels, radius: Pixels) -> impl IntoElement`: an `img` with a fixed box and a neutral placeholder fill on error or while loading.
- [ ] **Step 1: Write the failing test** `http_get_maps_status_and_body` in `src/http.rs`: start a `tokio::net::TcpListener` on `127.0.0.1:0` that answers one request with `HTTP/1.1 404` and body `nope`. `ReqwestClient::send` on that URL returns a response with status 404 and body bytes `nope`, not an error (Review Focus 2: a 404 avatar must reach GPUI as a failed image, not a panic).
- [ ] **Step 2:** Run `cargo test http`. Expected: FAIL.
- [ ] **Step 3:** Implement `http.rs` and install it.
- [ ] **Step 4:** Run `cargo test`. Expected: all pass.
- [ ] **Step 5:** Implement the layout shell and rail. Verify against `reference/home.png` and `reference/server-channel.png` (rail column only). Then shrink to 600×400 with enough entries to overflow (Review Focus 4): the rail scrolls, and settings and sign-out stay reachable. Hover a server, then select it: the indicator animation matches the reference duration. Idle CPU is still ≤ 1.0 after the animation ends.
- [ ] **Step 6: Commit** ("Rail and image loading").

### Task 6: Sidebar: channels, home, friends, voice bar

**Files:**
- Create: `src/ui/sidebar.rs`
- Modify: `src/session.rs` (two helpers below), `src/ui/mod.rs`

**Interfaces:**
- Produces:
  - `Session::voice_occupants(&self, channel: &str) -> Vec<(String, bool)>`: `(user id, muted)`. It uses LiveKit's list for the call we are in (our own mute is local) and gateway presence elsewhere, lifted from `server_channel_list`.
  - `Session::relations(&self) -> Vec<(String, RelationshipStatus)>`: from our user's `relations`.
  - `ui::sidebar::render(stoat, window, cx)`: the server name header, then text channels (selected, hover and unread states per reference) and voice channels with Join/Leave (disabled while connecting) and their occupants. For home: friends (an add-by-`username#0000` input, Requests with Accept/Deny, Sent and Friends with Remove, click to open a DM) and DMs. The voice bar sits at the bottom while connecting or connected: channel name, participants with the speaking indicator, Mute/Unmute, Leave. All `Command`s are the same as today.
- [ ] **Step 1: Write the failing tests:** `own_mute_shows_only_in_joined_call` (in our call, our row shows `muted == session.muted`; in another channel, rows come from `store.voice_members` with `muted == !is_publishing`) and `relations_read_from_own_user`.
- [ ] **Step 2:** Run `cargo test session`. Expected: FAIL.
- [ ] **Step 3:** Implement the helpers, then the sidebar.
- [ ] **Step 4:** Run `cargo test`. Expected: all pass.
- [ ] **Step 5:** Verify against `reference/home.png`, `reference/server-channel.png` and `reference/voice.png` (sidebar column). At 600×400 with a long channel list, the list scrolls and the voice bar stays pinned. Join and leave a voice channel on your own test server only, with the owner's OK. The voice bar appears and disappears.
- [ ] **Step 6: Commit** ("Sidebar, friends and voice bar").

### Task 7: Chat view: header, messages, interactions

**Files:**
- Create: `src/ui/chat.rs`
- Modify: `src/ui/mod.rs` (message scroller state per selected channel, edit input entity)

**Interfaces:**
- Consumes: `Session::starts_group`, `to_markdown`, `author_label`, `avatar_uri`, `emoji_url`, `proxy`, `autumn`, `typing_deadline`; `text::{split_emoji, has_emoji, twemoji, format_time, clock_time, embed_preview, human_size, QUICK_REACTIONS}`.
- Produces:
  - `ui::chat::render(stoat, window, cx)`. The header shows `#` plus the name for server channels, the name alone for DMs, and the member toggle placed where the reference puts it. With nothing selected: "Pick a channel." (or "Loading…" before `Ready`).
  - The message list is `gpui_component::message_scroller::MessageScroller`, holding one `Entity<MessageScrollerState>` per channel. On a new message, `append` keeps the view following the tail. "Load older messages" goes at the top when `has_more` (disabled while fetching), and `prepend` keeps the scroll position when the page lands.
  - Each row: a group header (avatar, author, `format_time`) when `starts_group`, otherwise `clock_time` in the gutter on hover. The body is `TextView::markdown` when there is no emoji. A body containing emoji renders as a wrapping flex row of words, Twemoji `img`s (from `twemoji` bytes) and custom emoji `img`s at body-text size. Then "(edited)", images scaled into 400×300 without upscaling, using metadata dimensions so the box is reserved before load; file links with `human_size`; embed previews with caption; and reactions (count, "mine" state, click toggles).
  - Hover highlight across the full row width, and a hover toolbar (quick reactions; edit and delete on own messages) inside the row's bounds. Right-click opens a context menu with the same actions. Edit replaces the body with an `InputState` where Enter commits through `expand_shortcodes(trimmed)`, Escape cancels, and an empty draft cancels. Commands are the same as today.
  - Typing line ("X is typing…" / "N people are typing…"). When `typing_deadline` is `Some(t)`, spawn a timer to `t` that calls `cx.notify()`. This is the only clock-driven redraw.
- [ ] **Step 1:** Implement the header and read-only rows. Verify against `reference/server-channel.png` and `reference/dm.png` at 1000×700.
- [ ] **Step 2: Long-content check** (Review Focus 1). In a channel on your own test server, with the owner's OK, view (or temporarily inject into `store.messages` in a debug build, never sending) a 4,000-character message, a 200-character unbroken URL and a 60-line code block. Expected: all stay inside the column, the window does not widen, and the member list stays put.
- [ ] **Step 3: Broken-media check** (Review Focus 2). Point one attachment's URL at a 404 in a debug build. Expected: a placeholder box at the metadata size, and no shift in the rows below.
- [ ] **Step 4:** Implement hover, toolbar, context menu, inline edit, delete, react, load older and the typing line. Verify against `reference/message-hover.png` and `reference/message-context-menu.png`. Edit, delete and react on your own message in a test channel, with the owner's OK. Scroll up, load older, and check that the position holds. Idle with someone typing: the line clears within 5 s and CPU returns to ≤ 1.0.
- [ ] **Step 5: Commit** ("Chat view").

### Task 8: Composer, attachments, emoji and GIF pickers

**Files:**
- Create: `src/ui/composer.rs`
- Modify: `src/ui/mod.rs` (composer `InputState`, `show_emoji`, `show_gifs`, `gif_query` input, file-drop handler on the root)

**Interfaces:**
- Produces:
  - `ui::composer::render(stoat, window, cx)`: a multi-line `InputState`. `InputEvent::PressEnter { shift: false, .. }` sends; with `shift: true` it inserts a newline. Send uses the same rules as today: text or files required, `expand_shortcodes(trimmed)`, `Command::Send`, or `Command::SendFiles` when files are pending, then clear. Staged files show as removable chips. The + button opens `rfd::FileDialog::pick_files` off the main thread and returns through a channel the root polls on wake. GIF and emoji buttons, and layout and styling, follow `reference.md`.
  - Files dropped anywhere on the window (GPUI `ExternalPaths` drop on the root) extend `session.pending`.
  - Emoji picker popover: the server's custom emoji (inserts `:id:`) and `UNICODE_EMOJI` (inserts the shortcode) at the cursor.
  - GIF picker popover: a search input (Enter or a Search button sends `Command::SearchGifs`, and opening with no results sends an empty query for trending) and a thumbnail grid (`gif.thumbnail()`, 120px box, skipping results with no thumbnail). Clicking one sends `gif.url` to the selected channel and closes.
- [ ] **Step 1:** Implement. Verify against `reference/emoji-picker.png` and `reference/gif-picker.png`, plus the composer strip in `reference/server-channel.png`.
- [ ] **Step 2:** In a test channel, with the owner's OK: Enter sends, Shift+Enter makes a newline, `:fire:` arrives as 🔥, a dropped file and a picked file both stage and send, removing a chip unstages it, and a GIF sends. Type with an IME (macOS Japanese input): composition does not send early on Enter.
- [ ] **Step 3: Commit** ("Composer and pickers").

### Task 9: Member list

**Files:**
- Create: `src/ui/members.rs`
- Modify: `src/session.rs`, `src/ui/mod.rs`

**Interfaces:**
- Produces:
  - `Session::member_groups(&self, server: &str) -> (Vec<(String, String, Presence)>, Vec<(String, String, Presence)>)`: `(online, offline)` as `(user id, label, presence)`, each sorted case-insensitively by label. Invisible users count as offline. Lifted from `member_list`.
  - `ui::members::render(stoat, window, cx)`: shown when `show_members` and a server channel is selected. It has online and offline sections with counts, avatars, presence dots (colours from `reference.md`, falling back to today's values) and click to open a DM. For a DM: whatever the reference shows (no column, or the recipient's profile), with no dead UI.
- [ ] **Step 1: Write the failing test** `member_groups_split_and_sort`: three members (online "bob", online-but-invisible "Alice", offline "carol") give online = [bob] and offline = [Alice, carol].
- [ ] **Step 2:** Run `cargo test session`. Expected: FAIL.
- [ ] **Step 3:** Implement the helper and the view.
- [ ] **Step 4:** Run `cargo test`. Expected: all pass. Verify against `reference/members.png`.
- [ ] **Step 5: Commit** ("Member list").

### Task 10: Parity pass, CI, docs

**Files:**
- Modify: `.github/workflows/build.yml` (Linux packages GPUI needs: `libxkbcommon-dev`, `libxkbcommon-x11-dev`, `libwayland-dev`, `libvulkan-dev`, `libx11-xcb-dev`, `libfontconfig-dev`, plus whatever the first CI run reports), `README.md` (egui → GPUI in the intro and "How it is put together", RAM figure re-measured), `PACKAGING.md` (prerequisites)

- [ ] **Step 1:** Walk the spec's parity checklist line by line in the running app. Every line works; note any line that does not, and fix it before going on.
- [ ] **Step 2:** Take side-by-side screenshots for every reference screen at 1000×700. Record the remaining differences in `docs/superpowers/reference.md` under "Known differences".
- [ ] **Step 3:** Idle CPU ≤ 1.0 after 60 s signed in with a channel open. Measure RAM with a call connected and update the README figure. (This also closes the open "unverified 135 MB" item.)
- [ ] **Step 4:** Run `cargo test --release --locked`. Expected: all pass.
- [ ] **Step 5:** Push the `gpui` branch (ask first) and confirm CI is green on macOS, Linux and Windows. Download the Linux artifact and run it on a machine or VM without Vulkan, to settle the spec's Vulkan risk.
- [ ] **Step 6: Commit** ("GPUI parity, CI and docs").
