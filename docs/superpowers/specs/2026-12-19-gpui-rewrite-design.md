# GPUI rewrite — design

2026-12-19 · stoatapp 0.0.3 → next

## Intent

Replace the egui front end with [GPUI](https://gpui.rs) and restyle the app to look like the
Stoat web client. Nothing is functionally wrong with 0.0.3; this is about the look and about
how the look gets written. The owner prefers GPUI's Tailwind-style chained styling
(`.flex().px_2().rounded_lg()`) over egui's style structs, and wants GPU-rendered animations.

The reference is the web client the owner's instance serves today: `https://chat.vjd.no`,
which is Stoat's new Solid.js client (`stoatchat/for-web`). It uses Material 3 theming, the
Inter font and Material Symbols icons. Its `--md-sys-color-*` tokens are computed in the
browser from a seed colour, so they are not in its CSS and have to be read off the running page.

## Goals

- **Looks like the Stoat web client.** Layout, colours, type, icons, corner radii, spacing,
  hover/press states and animations match the reference at the same window size.
- **Feature parity with 0.0.3.** Every item on the checklist below works.
- **Stays idle at ~0% CPU.** It redraws when something changes, never on a timer. The
  exceptions are the typing indicator's expiry and animations while they run.
- **Builds and runs on macOS, Linux and Windows**, with the same CI matrix as today.

## Non-goals

- New features. The README's "Not implemented" list (MFA, video, admin, search, replies,
  scroll-to-load-history) stays not implemented.
- Theme switching, light mode, or a user-picked Material seed. There is one dark scheme:
  whatever the reference shows by default.
- Changing behaviour in `api`, `ws`, `store`, `db`, `voice`, `config` or `models`.
- A mobile or narrow-window layout beyond what the current minimum window size needs.

## Anti-goals (a failure even if it works)

- Anything visible that still looks like `gpui-component`'s stock shadcn style.
- A 0.0.3 feature that quietly goes missing.
- Constant redrawing, which would make the app draw CPU while idle.
- Reformatting files the change does not touch. The repo is hand-formatted, so never run
  `cargo fmt`.
- Dead UI: a web-client button for a feature this app does not have.

## Constraints

- `gpui-component 1.0.0` requires `gpui =0.3.0` exactly. Both are pinned together.
- Keep what `main.rs` and `build.rs` already work around: the explicit rustls `aws_lc_rs`
  provider install, the macOS notification bundle-id workaround, the macOS `-ObjC` link
  argument for libwebrtc, and Windows `crt-static`.
- The 37 existing tests keep passing. The pure helpers in `app.rs` (emoji segmentation,
  shortcodes, autolink, `human_size`, time formatting) move along with their tests.
- egui stays on `main` until the GPUI version reaches parity. The work happens on a `gpui`
  branch.

## Approaches

1. **GPUI, plus `gpui-component` only for the hard widgets.** *Chosen.* The library supplies
   the text inputs, markdown rendering, the scrolling message list and popovers/menus, all
   re-themed with Stoat tokens. Every surface the user looks at is hand-written in GPUI's
   Tailwind style. Trade-off: GPUI upgrades are gated on the library, and its widgets need
   their theme overridden so they do not look like shadcn.
2. **GPUI only.** Full control, but a text input (selection, clipboard, IME), a markdown
   renderer, a virtual list and menus would cost an estimated 1,500–2,000 lines before any
   Stoat styling. Rejected: that effort is spent on plumbing, not on the look this rewrite is for.
3. **Restyle egui.** Cheapest, but it keeps the styling model the owner wants to leave.
   Rejected.

## What is decided

**Scope of the rewrite.** The UI layer only: `app.rs`, `theme.rs` and the eframe parts of
`main.rs`. The `eframe`, `egui_extras` and `egui_commonmark` dependencies go. `net.rs` loses
its `egui::Context`. Today it wakes the UI with `request_repaint()` after each `Update`. That
becomes a GPUI-side task that awaits updates, applies them to the store and calls `cx.notify()`.

**State.** As today, one root view owns the `Store`, and the network thread owns the sockets.
Widgets with their own state (input fields) live as GPUI entities held by that view.

**Fidelity is measured, not eyeballed.** Before writing views:

1. Capture the reference from `chat.vjd.no` while signed in, using the owner's own Chrome
   through the Claude in Chrome extension, in a new tab. This is look-only: navigate between
   screens, never send, react, edit or change a setting. Use one fixed window size (the
   app's default, 1000×700). Take screenshots of every screen on the checklist, and record the
   computed values of the `--md-sys-color-*` tokens, plus the radii, gaps, font sizes and
   weights, and which Material Symbols variant is in use (the page preloads outlined, rounded
   and sharp). Tokens go in `theme.rs` as constants. Screenshots go in `reference/`, which is
   gitignored: they show real conversations and the repo is public, so they are never committed.
   If the owner has changed the web client's Appearance settings, the captured tokens reflect
   that choice, which is the intent: match what they see.
2. A screen counts as done when the app's screenshot next to the reference matches on layout,
   colour, type and icons. Any differences that remain are written down, not hidden.

**Where the web client and 0.0.3 disagree, the web client wins on layout and placement**,
but the feature set stays 0.0.3's. Example: if the web client puts the member-list toggle
somewhere else, move it there. If the web client shows a button for search, leave it out.

**Theme.** `theme.rs` holds the Stoat tokens. The same values are written into
`gpui-component`'s theme, so its inputs, menus and markdown inherit them.

**Fonts.** Inter is already bundled and gets loaded into GPUI's text system. Material Symbols
(Apache 2.0) gets bundled for icons.

**Images.** GPUI 0.3 loads URL images through an `HttpClient` set with
`App::set_http_client`. Implement that trait on top of the `reqwest` client already in the
tree. Twemoji PNGs still come from the `twemoji-assets` bytes.

**Animations** go only where the reference animates (hover fades, the rail indicator, modals
and popovers opening), using GPUI's animation API. None are added beyond the reference.

## Parity checklist

Every item works and is styled to the reference:

- **Session:** email/password login with error display. Auto-login from the keychain token.
  Logout. "connecting…" status. A dismissable error banner.
- **Rail:** home, you and DMs above the servers. Unread marks and the selection indicator.
  It scrolls when it overflows (0.0.3 does not; this fixes a known gap). Presence dots if the
  reference shows them.
- **Sidebar, scoped to the selection:** a server's text channels, and voice channels with
  Join and the list of who's in them. The DM list. Friends: add by `username#0000`,
  accept/deny requests, click a name to open a DM. Unread state.
- **Channel header:** `#` for server channels and none for DMs, plus the member-list toggle.
- **Messages:** avatars, author line, gutter timestamps, grouping as the reference does it.
  Markdown. Custom emoji and Twemoji. Inline images and file attachments with size. Embed
  previews. Reactions with counts and "mine" state, plus adding a reaction. A hover toolbar.
  Edit (inline) and delete. The "Load older messages" button. Sticks to the bottom as new
  messages arrive. Typing indicator.
- **Composer:** Enter sends, Shift+Enter adds a newline. `:shortcode:` expands on send. Attach
  with the + button (file picker) or by dropping files on the window, with staged files shown
  before send. Emoji picker. GIF picker (an empty search shows trending).
- **Member list:** online/offline sections.
- **Voice:** join/leave, mute, the speaking indicator, and the voice bar at the bottom of the
  sidebar.
- **Background:** desktop notifications for channels not being watched, a read ack when
  viewing, and the sqlite cache warming users and messages at startup.
- **Settings:** the five service URLs, a save button, and the "takes effect on next start" note.

## Left to the builder

- Exactly how `net.rs` wakes the GPUI side (async channel type, task shape).
- How icons are delivered: the Material Symbols font by codepoint, or SVGs.
- File layout. The egui app is one 2,300-line `app.rs`; the GPUI version will be longer, so
  split it where a panel earns its own file.
- Which `gpui-component` list or scroller backs the message view, as long as it sticks to the
  bottom and does not redraw while idle.
- Order of work after the reference capture. Chat first is suggested: login, rail, channels,
  messages, composer.

## Risks

- `gpui-component` 1.0 and GPUI 0.3 are young, and their APIs move. Pinning contains that.
- On Linux, GPUI renders through Vulkan as far as is known; egui used OpenGL. Machines
  without Vulkan may not run the new build. Check this early on the Linux CI artifact.
- Build time and binary size grow. GPUI and libwebrtc are both large.
- `gpui-component`'s markdown view may not restyle far enough to match Stoat's markdown
  (code blocks, quotes, spoilers). The fallback is rendering message bodies by hand.
