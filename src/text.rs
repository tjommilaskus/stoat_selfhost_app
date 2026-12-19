//! Text helpers with no UI in them: emoji segmentation and shortcodes, autolinks, sizes,
//! times and embed previews. Lifted out of the egui module so the GPUI views can share them.

/// Enough to cover ordinary chat reactions without building a full emoji index.
///
/// Each entry carries its `:shortcode:` because the composer is a plain `TextEdit`: it
/// renders through the font, and no font can show a colour emoji — several of these have
/// no glyph at all in the bundled fonts and came out as empty boxes. Picking one inserts
/// the shortcode instead, which is readable, and [`expand_shortcodes`] turns it back into
/// the real character on send. Typing `:fire:` by hand works for the same reason.
pub(crate) const UNICODE_EMOJI: &[(&str, &str)] = &[
    ("\u{1F44D}", ":thumbsup:"),
    ("\u{1F44E}", ":thumbsdown:"),
    ("\u{1F602}", ":joy:"),
    ("\u{1F923}", ":rofl:"),
    ("\u{2764}", ":heart:"),
    ("\u{1F525}", ":fire:"),
    ("\u{1F389}", ":tada:"),
    ("\u{1F440}", ":eyes:"),
    ("\u{1F62D}", ":sob:"),
    ("\u{1F621}", ":rage:"),
    ("\u{1F914}", ":thinking:"),
    ("\u{1F60E}", ":sunglasses_cool:"),
    ("\u{1F480}", ":skull:"),
    ("\u{2705}", ":white_check_mark:"),
    ("\u{274C}", ":x:"),
    ("\u{1F680}", ":rocket:"),
    ("\u{1F44B}", ":wave:"),
    ("\u{1F64F}", ":pray:"),
];

/// Replaces `:shortcode:` with the emoji itself, just before sending.
///
/// Backed by the full Emojibase name table (~4800 entries) that ships with
/// `twemoji-assets`, so this is not limited to what the picker offers — `:unicorn:` and
/// `:pineapple:` work just as well as the eighteen buttons.
pub(crate) fn expand_shortcodes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find(':') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find(':') else {
            // Unclosed colon: the rest is ordinary text.
            out.push(':');
            out.push_str(after);
            return out;
        };
        match shortcode_emoji(&after[..close]) {
            Some(emoji) => {
                out.push_str(emoji);
                rest = &after[close + 1..];
            }
            // Not a shortcode. Resume scanning just past this colon rather than past the
            // pair, so `a:b:fire:` still finds the real one.
            None => {
                out.push(':');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

pub(crate) fn shortcode_emoji(name: &str) -> Option<&'static str> {
    // Custom emoji travel as `:<ulid>:` and are resolved from Autumn, not from Twemoji.
    if name.is_empty() || is_emoji_id(name) {
        return None;
    }
    twemoji_assets::png::PngTwemojiAsset::from_name(name).map(|asset| asset.emoji)
}

/// Time-of-day for today's messages, date and time for older ones.
pub(crate) fn format_time(id: &str) -> String {
    let Some(local) = crate::models::ulid_millis(id)
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|dt| dt.with_timezone(&chrono::Local))
    else {
        return String::new();
    };
    if local.date_naive() == chrono::Local::now().date_naive() {
        local.format("%H:%M").to_string()
    } else {
        local.format("%d %b, %H:%M").to_string()
    }
}

/// Just the clock, for the gutter timestamp on a grouped message.
///
/// [`format_time`] prefixes a date once a message is not from today, which is right for a
/// group header but far too wide for the 32px avatar gutter.
pub(crate) fn clock_time(id: &str) -> String {
    crate::models::ulid_millis(id)
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|dt| dt.with_timezone(&chrono::Local).format("%H:%M").to_string())
        .unwrap_or_default()
}

/// The renderable part of an embed, if it has one.
///
/// January resolves link previews server-side and pushes them on the message, so this
/// never calls January itself. `Website` embeds only render when they carry an image —
/// a bare title-and-description card is not worth the vertical space in a chat log.
pub(crate) fn embed_preview(embed: &crate::models::Embed) -> Option<(String, u32, u32, Option<String>)> {
    use crate::models::Embed;
    match embed {
        Embed::Image(img) => Some((img.url.clone(), img.width, img.height, None)),
        Embed::Website {
            image: Some(img),
            title,
            site_name,
            ..
        } => {
            let caption = match (site_name.as_deref(), title.as_deref()) {
                (Some(site), Some(t)) => Some(format!("{site} — {t}")),
                (None, Some(t)) => Some(t.to_owned()),
                (Some(site), None) => Some(site.to_owned()),
                (None, None) => None,
            };
            Some((img.url.clone(), img.width, img.height, caption))
        }
        // Video embeds need a player; the link itself is already clickable in the body.
        _ => None,
    }
}

pub(crate) enum Segment<'a> {
    Text(&'a str),
    /// Instance-specific emoji, drawn from Autumn.
    Custom(&'a str),
    /// A standard emoji, drawn from the bundled Twemoji set — in colour, which no font
    /// path can give us (egui's rasteriser has no COLR/CBDT support).
    Unicode(&'a str),
}

pub(crate) fn has_emoji(content: &str) -> bool {
    split_emoji(content)
        .iter()
        .any(|s| !matches!(s, Segment::Text(_)))
}

/// Splits `:<26-char ulid>:` custom emoji and standard emoji out of the text.
pub(crate) fn split_emoji(content: &str) -> Vec<Segment<'_>> {
    let mut out = Vec::new();
    for chunk in split_custom(content) {
        match chunk {
            Segment::Text(text) => out.extend(split_unicode(text)),
            other => out.push(other),
        }
    }
    out
}

pub(crate) fn split_custom(content: &str) -> Vec<Segment<'_>> {
    let mut out = Vec::new();
    let mut rest = content;
    while let Some(open) = rest.find(':') {
        let after = &rest[open + 1..];
        let Some(close) = after.find(':') else { break };
        if is_emoji_id(&after[..close]) {
            if open > 0 {
                out.push(Segment::Text(&rest[..open]));
            }
            out.push(Segment::Custom(&after[..close]));
            rest = &after[close + 1..];
        } else {
            // Not an emoji — keep scanning past this colon.
            let consumed = open + 1 + close;
            out.push(Segment::Text(&rest[..consumed]));
            rest = &rest[consumed..];
        }
    }
    if !rest.is_empty() {
        out.push(Segment::Text(rest));
    }
    out
}

/// Grapheme clusters, not chars: a family emoji or a skin-tone variant is several
/// codepoints joined by ZWJ, and splitting inside one would look up nothing.
pub(crate) fn split_unicode(text: &str) -> Vec<Segment<'_>> {
    use unicode_segmentation::UnicodeSegmentation;
    let mut out: Vec<Segment<'_>> = Vec::new();
    let mut run_start = 0usize;
    for (offset, cluster) in text.grapheme_indices(true) {
        if twemoji(cluster).is_none() {
            continue;
        }
        if offset > run_start {
            out.push(Segment::Text(&text[run_start..offset]));
        }
        out.push(Segment::Unicode(cluster));
        run_start = offset + cluster.len();
    }
    if run_start < text.len() {
        out.push(Segment::Text(&text[run_start..]));
    }
    out
}

/// Twemoji PNG bytes for a grapheme cluster, if it is a standard emoji.
/// The web client's standard emoji: Microsoft's Fluent 3D set on Stoat's CDN, named by
/// every codepoint of the cluster in hex, joined with `-` (variation selectors included).
pub(crate) fn fluent_url(cluster: &str) -> String {
    let name: Vec<String> = cluster.chars().map(|c| format!("{:x}", c as u32)).collect();
    format!("https://static.stoat.chat/emoji/fluent-3d/{}.svg?v=1", name.join("-"))
}

pub(crate) fn twemoji(cluster: &str) -> Option<&'static [u8]> {
    twemoji_assets::png::PngTwemojiAsset::from_emoji(cluster).map(|asset| **asset)
}

/// Custom emoji ids are ULIDs. Anything else between colons is ordinary text — `:)` and
/// `10:30` must not be swallowed.
pub(crate) fn is_emoji_id(s: &str) -> bool {
    s.len() == 26 && s.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Wraps bare `http(s)://` tokens in `<>`. Tokens containing markdown link punctuation are
/// skipped, since those are already inside `[]()` or `<>`.
pub(crate) fn autolink(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for token in text.split_inclusive(char::is_whitespace) {
        let trimmed = token.trim_end();
        let trailing = &token[trimmed.len()..];
        let bare = (trimmed.starts_with("http://") || trimmed.starts_with("https://"))
            && !trimmed.contains(['<', '>', '(', ')', '[', ']']);
        if bare {
            out.push('<');
            out.push_str(trimmed);
            out.push('>');
        } else {
            out.push_str(trimmed);
        }
        out.push_str(trailing);
    }
    out
}

pub(crate) fn human_size(bytes: i64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{size:.1} {}", UNITS[unit])
    }
}

/// Offered in the message context menu. Deliberately short — a full emoji picker is a
/// project of its own, and these cover the overwhelming majority of real use.
pub(crate) const QUICK_REACTIONS: &[&str] = &["\u{1F44D}", "\u{1F602}", "\u{2764}", "\u{1F389}", "\u{1F440}"];

#[cfg(test)]
mod tests {
    #[test]
    fn fluent_url_joins_codepoints() {
        assert_eq!(fluent_url("\u{1F44D}"), "https://static.stoat.chat/emoji/fluent-3d/1f44d.svg?v=1");
        assert_eq!(fluent_url("\u{2764}\u{FE0F}"), "https://static.stoat.chat/emoji/fluent-3d/2764-fe0f.svg?v=1");
    }

    use super::*;

    #[test]
    fn emoji_segmentation_keeps_surrounding_text() {
        let parts = split_emoji("hi :01KXEA85RC0N0DRR48GMMY0044: there");
        assert_eq!(parts.len(), 3);
        assert!(matches!(parts[0], Segment::Text("hi ")));
        assert!(matches!(parts[1], Segment::Custom("01KXEA85RC0N0DRR48GMMY0044")));
        assert!(matches!(parts[2], Segment::Text(" there")));
        assert!(has_emoji("x :01KXEA85RC0N0DRR48GMMY0044:"));
    }

    #[test]
    fn ordinary_colons_are_not_mistaken_for_emoji() {
        // Times, smileys and ratios must survive untouched.
        for text in ["meet at 10:30 ok", "smile :) now", "ratio 3:4:5", "no colons"] {
            assert!(!has_emoji(text), "{text}");
            let joined: String = split_emoji(text)
                .iter()
                .map(|s| match s {
                    Segment::Text(t) => *t,
                    _ => unreachable!("no emoji expected in {text:?}"),
                })
                .collect();
            assert_eq!(joined, text, "segmentation must be lossless for {text:?}");
        }
    }

    /// Standard emoji have to come out as their own segments so they can be drawn as
    /// colour images, and multi-codepoint sequences must not be split down the middle.
    #[test]
    fn standard_emoji_split_out_as_whole_clusters() {
        let parts = split_emoji("nice \u{1F44D} work");
        assert!(matches!(parts[0], Segment::Text("nice ")));
        assert!(matches!(parts[1], Segment::Unicode("\u{1F44D}")));
        assert!(matches!(parts[2], Segment::Text(" work")));

        // A ZWJ family sequence is one grapheme and one Twemoji asset, not four emoji.
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        let parts = split_emoji(family);
        assert_eq!(parts.len(), 1, "ZWJ sequence must stay whole");
        assert!(matches!(parts[0], Segment::Unicode(c) if c == family));

        // Skin-tone modifiers likewise.
        let waving = "\u{1F44B}\u{1F3FD}";
        assert!(matches!(split_emoji(waving)[0], Segment::Unicode(c) if c == waving));
    }

    #[test]
    fn twemoji_covers_what_the_picker_offers() {
        for emoji in UNICODE_EMOJI
            .iter()
            .map(|(e, _)| *e)
            .chain(QUICK_REACTIONS.iter().copied())
        {
            assert!(twemoji(emoji).is_some(), "no Twemoji asset for {emoji:?}");
        }
    }

    /// The composer holds shortcodes; the wire must carry real emoji.
    #[test]
    fn shortcodes_expand_on_send() {
        assert_eq!(expand_shortcodes("nice :fire: work"), "nice \u{1F525} work");
        assert_eq!(expand_shortcodes(":thumbsup::tada:"), "\u{1F44D}\u{1F389}");
        // Text that merely contains colons is untouched.
        assert_eq!(expand_shortcodes("meet at 10:30"), "meet at 10:30");
        assert_eq!(expand_shortcodes(":definitelynotanemoji:"), ":definitelynotanemoji:");
        // The full Emojibase table, not just the picker's eighteen.
        assert_eq!(expand_shortcodes(":unicorn:"), "\u{1F984}");
        assert_eq!(expand_shortcodes(":pineapple:"), "\u{1F34D}");
        // A real shortcode still resolves after a stray colon. Note `:b:` is itself a
        // real emoji (the B button), so this uses a name that is not one.
        assert_eq!(expand_shortcodes("a:zz:fire:"), "a:zz\u{1F525}");
        // Single-letter shortcodes do exist, and expanding them is correct behaviour.
        assert_eq!(expand_shortcodes(":x:"), "\u{274C}");
        // A custom emoji id must survive: it is not a shortcode.
        let custom = ":01KXEA85RC0N0DRR48GMMY0044:";
        assert_eq!(expand_shortcodes(custom), custom);
    }

    /// Every shortcode the picker can insert has to round-trip back to an emoji we can
    /// actually draw, or picking it would send literal text.
    #[test]
    fn every_shortcode_round_trips() {
        for (emoji, code) in UNICODE_EMOJI {
            let expanded = expand_shortcodes(code);
            assert_ne!(&expanded, code, "{code} is not a real Emojibase name");
            assert!(
                twemoji(&expanded).is_some(),
                "{code} expanded to something undrawable"
            );
            assert_eq!(&expanded, emoji, "{code} expanded to a different emoji");
        }
    }

    #[test]
    fn bare_urls_become_autolinks_but_markdown_links_are_left_alone() {
        assert_eq!(
            autolink("see https://gifbox.me/view/AO_Kyz here"),
            "see <https://gifbox.me/view/AO_Kyz> here"
        );
        // Already a markdown link — wrapping it again would break it.
        assert_eq!(
            autolink("[gif](https://gifbox.me/x)"),
            "[gif](https://gifbox.me/x)"
        );
        // Already an autolink.
        assert_eq!(autolink("<https://a.test>"), "<https://a.test>");
        // Trailing whitespace and newlines survive, so line breaks are not eaten.
        assert_eq!(autolink("a https://b.test\nc"), "a <https://b.test>\nc");
        assert_eq!(autolink("no links here"), "no links here");
    }

    #[test]
    fn only_ulid_shaped_colon_pairs_are_treated_as_emoji() {
        assert!(is_emoji_id("01KXEA85RC0N0DRR48GMMY0044"));
        // Ordinary text that happens to contain colons must not be swallowed.
        assert!(!is_emoji_id(")"));
        assert!(!is_emoji_id("30"));
        assert!(!is_emoji_id("smile"));
        assert!(!is_emoji_id("01KXEA85RC0N0DRR48GMMY004"), "25 chars");
        assert!(!is_emoji_id("01KXEA85RC0N0DRR48GMMY00_4"), "non-alphanumeric");
    }

    #[test]
    fn sizes_are_human_readable() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(2048), "2.0 KB");
        assert_eq!(human_size(5 * 1024 * 1024), "5.0 MB");
    }

    #[test]
    fn unparseable_ids_format_to_nothing_rather_than_a_wrong_time() {
        assert_eq!(format_time("not-an-id"), "");
        assert!(!format_time("01KXE25D4T0TYTP6694FT1GX03").is_empty());
    }
}
