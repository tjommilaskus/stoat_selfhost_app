# Reference: Stoat web client as served by chat.vjd.no

Captured 2026-12-19 from the signed-in client in Chrome. Viewport 1436×682 CSS px (dpr 2).
The window would not resize to 1000×700, so the layout numbers below are CSS px at that
size. Every panel except the content column is fixed-width, so the numbers carry over.
Screenshots are in `reference/` (gitignored). This file holds measurements only, no
conversation content.

## Tokens

Material 3 dark scheme, computed on `<body>`:

| Role | Hex | Role | Hex |
|---|---|---|---|
| primary | `#b9c3ff` | on-primary | `#202c61` |
| primary-container | `#384379` | on-primary-container | `#dde1ff` |
| secondary | `#c3c5dd` | on-secondary | `#2c2f42` |
| secondary-container | `#424659` | on-secondary-container | `#dfe1f9` |
| tertiary | `#e5bad8` | on-tertiary | `#44263e` |
| tertiary-container | `#5c3c55` | on-tertiary-container | `#ffd7f3` |
| error | `#ffb4ab` | on-error | `#690005` |
| error-container | `#93000a` | on-error-container | `#ffdad6` |
| surface / surface-dim | `#121318` | surface-bright | `#38393f` |
| surface-container-lowest | `#0d0e13` | surface-container-low | `#1b1b21` |
| surface-container | `#1f1f25` | surface-container-high | `#292a2f` |
| surface-container-highest | `#34343a` | on-surface | `#e3e1e9` |
| on-surface-variant | `#c6c5d0` | outline | `#90909a` |
| outline-variant | `#45464f` | inverse-surface | `#e3e1e9` |
| inverse-on-surface | `#303036` | inverse-primary | `#505b92` |
| scrim / shadow | `#000000` | | |

Not Material roles: presence online `#3abf7e`. The other presence colours were not visible
in this capture, so keep 0.0.3's values: idle `#f39c12`, focus `#4a90d9`, busy `#d94a4a`.

**Radii** (`--borderRadius-*`): none 0, xs 4, sm 8, md 12, lg 16, li 20, xl 28, xli 32,
xxl 48, full = pill, circle = 100%.

**Gaps** (`--gap-*`): xxs 1, xs 2, sm 4, s 6, md 8, l 12, lg 15, x 28, xl 32, xxl 64.

**Type:** Inter throughout (`--fonts-primary`). Monospace is `"Fira Code", "Jetbrains Mono"`;
neither is bundled, so use a system mono. Scale used:

| Use | Size / weight / line height |
|---|---|
| Message body, member name | 14 / 400 (name 500) / 21 |
| Author name | 14 / 500 |
| Timestamp, "(edited)" | 12 / 400, outline colour |
| Sidebar and channel row | 15 / 500 |
| Sidebar title, header title | 16 / 550–600 |
| Section label (Direct Messages) | 13 / 500 |
| Member group label, date divider | 11 / 500–600 |
| Settings nav label | 12 / 700, outline colour, uppercase |
| Login heading | 43 / 720, letter spacing −1.94 px |

**Icons:** Material Symbols **Outlined**, 24 px, `FILL 0, GRAD 0, wght 400`. The rail's
home and settings glyphs are filled SVGs, 32 px.

**Emoji:** standard emoji are Microsoft Fluent 3D, loaded from
`https://static.stoat.chat/emoji/fluent-3d/<codepoint hex>.svg`, e.g. `1f600.svg`.

**State layers** (`md-ripple`): hover is on-surface at opacity 0.08, with a 15 ms fade.

**Motion** (`--mdui-motion-*`): standard easing `cubic-bezier(.2,0,0,1)`; durations short1
50 ms, short2 100 ms, short3 150 ms, short4 200 ms, medium2 300 ms.

## Layout (all screens)

- Window background (behind the rail): surface-container-high `#292a2f`.
- **Rail:** x 0, width 56. Items are 42×42 circles at x 7, on a 56 px pitch from y 7.
  Order: home, you (avatar with a 13 px presence dot cut out at bottom-right), DMs, a
  separator, servers, then `+` (add server: **omit**). Settings is pinned at the bottom
  (y 633). The separator is 32×1, outline-variant, at x 12. A server without an icon shows
  its first letter, 12/600, on surface-container-low. **Selection indicator:** a `::before`
  bar on the item, 12 px wide at left −8 (4 px visible), radius 4, on-surface colour. Its
  height is 32 when selected and 0 otherwise, with transition `0.1s ease-in-out`.
- **Sidebar:** x 56, width 248, surface-container-low `#1b1b21`, radius
  `16 0 0 16` (rounded on the rail side only).
  - Home title "Conversations": 16/550, padding 23 px 8 px, row height 70.
  - Nav rows (Home, Friends, Saved Notes): 224×42, radius 28, padding 0 8, 24 px icon
    plus 15/500 label in outline colour. Selected: primary-container `#384379`
    background, on-primary-container `#dde1ff` text and icon. Hover: the state layer.
  - "Direct Messages" section header: 13/500 on-surface, padding 27 15 8, with a `+`
    (new group: **omit**).
  - DM rows: 32 px avatar with a presence dot, 15/500 label. Selected styling as above.
  - Server title row: server name 16/600 at x 80, y 16, height 32, plus a gear (server
    settings: **omit**).
  - Channel rows: the same pill rows as the nav (184 px label area), with a `#` icon for
    text channels and a headset for voice channels.
- **Content column:** starts at x 304 on the same surface-container-low background.
  - Header: y 8, height 48, radius 16, padding 0 16. Back chevron, then a 24 px icon
    (`#` for a channel, `@` for a DM, house on Home, people on Friends), then the title
    16/550 on-surface. A DM title is followed by an 8 px presence dot. Header buttons are
    40×40 circles with on-surface-variant icons. The member-list toggle (people icon)
    stays. Channel settings, pins, call and "Search messages…" are **omitted**.
  - Card: x 312, y 64, inset 8 px from the column on the left, right and bottom.
    Background surface-container-lowest `#0d0e13`, radius 28.
- **Member list:** outside the card, on the column background, x 1188, width 240.
  - "N members online": a green dot plus 11/500 text, padding 28 14 0.
  - Group labels ("Online – 1"): 11/500 on-surface.
  - Rows: 32 px avatar with presence dot, name 14/500 on-surface.
  - Offline rows: opacity 0.3 on avatar and name, name colour outline-variant.

## Screens

### Home (`home.jpg`)
The card shows the instance branding ("Revo") and four action tiles (new group, feedback,
donate, settings). All of them are features this app lacks, except settings. **Ruling for
Task 5:** the home card stays an empty card, with the friends list reachable from the
sidebar's Friends row. No tiles.

### Friends (`friends.jpg`)
The card holds a vertical tab strip at x 320: an add button (40×40, primary background,
radius 12, on-primary `+`), then tabs Online / All / Pending / Blocked. Each tab is a
56×56 rail item with an icon and a 12 px label; the selected icon sits in a
secondary-container pill. To the right is a list with subheader "Online – 0" (11/500
on-surface-variant, padding 0 15) and empty text in outline colour 16/400.
0.0.3 has requests, sent and friends groups, so map them to tabs **All / Pending** (Pending
covers incoming plus outgoing, each with accept, deny or remove). Online is the friends
filtered by online status. **Omit** Blocked. Add (the `+` button) opens an inline
`username#0000` field.

### Server channel (`server-channel.jpg`, `message-hover.jpg`)
- Message list inside the card at x 320, width 852 (card padding 8).
- **Group head row:** margin-top 12, padding 2 0. Flex with gap 8: a 62 px avatar column
  holding a 36 px circle avatar at +14, then the content column with padding-right 15.
  Header line: author 14/500, then timestamp 12/400 outline, then "(edited)" 12/400
  outline. Body 14/400/21 on-surface. Content stack gap 4.
- Timestamps show as `dd.mm.yyyy` for past days. The capture had no same-day messages;
  use `HH:mm` for today.
- **Date divider** between days: 1 px outline-variant line across the list with a label
  ("4. august 2026" style: day, month name, year), 11/600 outline colour, on a card-coloured
  background chip (radius 12, padding 0 5) at the left.
- **Hover:** row background surface-container `#1f1f25`, radius 12, transition
  `background-color 0.1s ease-in-out`.
- **Hover toolbar:** secondary-container background, radius 4. Its top edge sits 18 px
  above the row and its right edge 16 px inside the row. Buttons are 28×28 with padding 4
  and 20 px on-surface icons. Web order: reply, react, edit, delete, more. **Keep** react
  (opens the emoji picker for reactions, falling back to quick reactions), edit and
  delete (own messages only), and more (opens the context menu). **Omit** reply.
- **Reaction chip:** secondary-container background, radius 12, padding 8, 17 px emoji,
  count 14/600 on-secondary-container. Your own reaction is not distinguished in this
  capture, so use a 1 px primary outline (0.0.3 used bold text).
- **Links:** primary `#b9c3ff`.
- **Images:** shown at their natural size up to the cap. No radius observed.

### Context menu (`message-context-menu.jpg`)
Surface-container background, radius 4, padding 8 0, shadow `0 0 3px #000`, width ≈ 200.
Items are 37 px tall, padding 8 15, with a 16–18 px icon then the label 14/400 on-surface.
Destructive items (delete) use the error colour `#ffb4ab`. Separators are 1 px
outline-variant between groups. **Keep:** React (opens the picker), Edit message, and
Delete message (error colour). **Omit:** reply, mark unread, copy text, pin, remove
reactions, copy link (none are in 0.0.3).

### DM (`dm.jpg`)
Same as a channel, but the header has the `@` icon, name and presence dot. No member
column, so the card spans to x 1428. Markdown: lists indented 21 px; inline code in
monospace 14 px with no background; paragraph spacing comes from blank lines.

### Composer (`server-channel.jpg`)
Bottom of the card, y 618, height 48. It is a split pill:
- Input box: x 320 to 1116, surface-container-high `#292a2f`, radius `28 12 12 28`,
  padding 4 8. Inside it: a 40×40 round `+` button (on-surface-variant icon), the
  textarea 14/400 with placeholder "Message <channel>" in outline colour, a GIF button,
  and an emoji button (`:-)`), both 40×40 round.
- Send button: 48×48, 8 px to the right, on-surface at 0.1 alpha, radius `12 28 28 12`,
  24 px on-secondary-container send icon.

### Emoji and GIF picker (`emoji-picker.jpg`, `gif-picker.jpg`)
One popover, 400×400, anchored above the composer's right end. Surface-container
background, radius 16, padding 8 0, shadow `0 0 3px #000`.
- Top: a segmented pair of tabs [GIFs | Emoji], each 40 px tall with padding 0 16 and
  14/500 text. Selected tab: primary background, on-primary text, radius 48. The
  unselected tab uses secondary-container background with radius `48 12 12 48` on the
  left tab (mirrored on the right).
- **Emoji tab:** server emoji section (server icon plus name header 16/400), then
  "Default". Grid cells are 40×40 with radius 8 and padding 4, holding 32 px emoji, nine
  per row. A footer shows the hovered emoji's `:name:` and its source. **Omit** the
  search field (0.0.3 has no emoji search).
- **GIF tab:** an outlined search field (384×56, radius 4, outline border, 2 px primary
  border when focused), then a two-column grid of 190×119 tiles with radius 12 on a
  surface-container-highest placeholder background. The web client shows categories with
  14/550 white labels; this app shows trending results for an empty query (0.0.3
  behaviour), so the tiles are GIF thumbnails without labels. **Omit** the "powered by
  Gifbox" notice.

### Settings (`settings.jpg`)
Full-window overlay.
- Left nav on surface-container-highest `#34343a`: items 218×49, radius 8, padding 6 8.
  The selected item is primary-container. Section labels are 12/700 outline colour,
  uppercase.
- Content panel: x 427 to the right edge, surface-container-low background, radius
  `30 0 0 30`.
- Rows: 676×65 cards on secondary-container, radius 12, padding 13. Each has a 36 px
  icon circle on surface `#121318`, a title 14/500 and subtitle 12/500, both
  on-secondary-container, and a chevron.
- Close: a 40×40 circle (secondary-container) with an X, and an "ESC" label under it, at
  the top right of the content.

**This app's settings:** one nav section, "Instance", with one page holding the five URL
fields as Material filled text fields. Below them sit Save, Reset to defaults and Revert
buttons, and the note "URL changes apply on the next start." Sign out goes at the bottom
of the nav, as the web client does.

### Login (`login.jpg`, from stoat.chat's public login page)
Captured on stoat.chat's public login page (same client) so the owner did not have to sign
out. The left marketing panel is stoat.chat's own branding, so **omit** it. Build the right
column only, centred on surface `#121318`:
- A 62×50 icon tile (secondary-container, radius `16 16 16 5`).
- "Welcome back" heading, 43/720, letter spacing −1.94.
- Subtitle 16/400 on-surface-variant. Use the instance API URL as the subtitle (0.0.3 shows it).
- Email and password as Material **filled** fields, 440×56, surface-container-highest,
  radius `4 4 0 0`, 1 px on-surface-variant bottom indicator (2 px primary when
  focused). Password has a reveal (eye) toggle.
- "Log in" button: 440×54 pill, primary background, on-primary 15/700 text.
- Text-button links: 14/500 primary. Keep only **Settings** (opens the URL settings).
  **Omit** create account, forgot password and resend verification.

### Not captured
- **Voice:** no call was running, and joining is not allowed during capture. Use the
  channel-row and sidebar styles. The voice bar sits at the bottom of the sidebar on
  surface-container with on-surface text; style it like a nav row.
- **Rail overflow:** the account has three servers. The rail scrolls in the web client.
- **Typing indicator:** not observed. Place it as 12/400 outline text directly above the
  composer.

## Message grouping (from the client bundle)

A message continues the previous message's group (no header) only when all of these hold:
- same author;
- less than 420,000 ms (7 minutes) between them;
- same calendar day;
- same masquerade;
- neither is a system message;
- the later message has no replies.

The client also inserts a date divider between days.

## Known differences
Deliberate, or not yet worth the cost. Each one is a ruling in the build ledger.

- **Language.** Dates ("19 December 2026") and placeholders ("Message general") are in
  English. The reference was captured in a Norwegian locale.
- **Italic** renders upright. Only four upright Inter weights are bundled, and adding
  Inter Italic means shipping another font file.
- **Links** are underlined. The web client does not underline them.
- **Reactions** are sorted by emoji, as in 0.0.3. The web keeps the order they were added.
- **Drafts:** one composer draft follows you between channels, as in 0.0.3. The web keeps
  one per channel.
- **Connection status** shows at the right of the header while the gateway is not
  connected. The web shows nothing.
- **Selection bar** in the rail animates in only; deselecting is instant.
- **Names** use the web's rule (display name, else the bare username), so two people with
  the same username and no display name look alike, as on the web.
- **Omitted, because 0.0.3 has no feature behind them:** search, pins, replies, calls,
  add server, new group, server and channel settings, the emoji picker's category rail
  and search field, and the GIF picker's Search button (Enter searches).
- **Timestamps** for past days read "18 Dec, 15:12" (0.0.3's format); the web shows
  `dd.mm.yyyy`.
- **Hover toolbar** has no "more" button: the context menu it opens would hold exactly the
  react, edit and delete buttons already beside it. Reply is omitted with the feature.
- **Reaction picker** opens above the composer, where the emoji picker lives, rather than
  beside the toolbar.
- **Pictures** in a column narrower than 400 px shrink with it, but the row keeps a
  little space under the picture (GPUI's list measures rows before max-width applies).
- **Caret** stops blinking after ten quiet seconds and stays lit, so a focused composer
  costs no CPU at idle.
- **Emoji picker footer** shows the name and source, without the small preview image.
- **Hover** stays on a row if the pointer leaves the window straight from it.
- **Voice bar** not compared: there is no call in the reference, and joining one on the
  real instance waits for the owner.
