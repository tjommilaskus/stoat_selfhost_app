//! Discord-shaped dark palette for egui.
//!
//! Stock egui dark is a single flat gray at every depth. Discord's whole sense of layout
//! comes from three backgrounds getting lighter as you move right — server rail, channel
//! sidebar, then the message view — so the panels read as distinct surfaces without any
//! borders. [`install`] sets the shared style; [`side`] and [`central`] tint the individual
//! panels, since egui has only one `panel_fill` for all of them.

use eframe::egui::{self, Color32, CornerRadius, Frame, Stroke, Style};

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// Server rail — the darkest surface, furthest back.
pub const RAIL: Color32 = rgb(0x1e1f22);
/// Channel list and member list.
pub const SIDEBAR: Color32 = rgb(0x2b2d31);
/// Message view — the lightest surface, closest to the reader.
pub const CHAT: Color32 = rgb(0x313338);
/// Composer and other text fields, one step up from the chat behind them.
const INPUT: Color32 = rgb(0x383a40);
/// Row hover. Deliberately close to [`SIDEBAR`]: Discord's hover is a hint, not a highlight.
const HOVER: Color32 = rgb(0x35373c);
/// Pressed / held.
const ACTIVE: Color32 = rgb(0x404249);
/// Body text.
const TEXT: Color32 = rgb(0xdbdee1);
/// Channel names, timestamps, anything secondary.
const MUTED: Color32 = rgb(0x949ba4);
/// Headers and the author line above a message.
const BRIGHT: Color32 = rgb(0xf2f3f5);
/// Blurple.
const ACCENT: Color32 = rgb(0x5865f2);
/// Links resolve brighter than the accent so they stay legible in body text.
const LINK: Color32 = rgb(0x00a8fc);
const SEPARATOR: Color32 = rgb(0x3f4147);

/// Applies the palette to `ctx`. Call once at startup, after the fonts.
pub fn install(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();

    visuals.panel_fill = CHAT;
    visuals.window_fill = SIDEBAR;
    visuals.extreme_bg_color = INPUT;
    visuals.faint_bg_color = rgb(0x2e3035);
    visuals.hyperlink_color = LINK;
    visuals.window_stroke = Stroke::new(1.0, SEPARATOR);
    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.error_fg_color = rgb(0xf23f43);
    visuals.warn_fg_color = rgb(0xf0b132);

    // ponytail: egui runs one `selection.bg_fill` through both `selectable_label` and
    // dragged-over text, so the selected channel row and a text selection in the composer
    // are necessarily the same colour. Discord's selected row is a neutral #404249, but at
    // that value a selection inside the #383a40 composer would be near-invisible — so this
    // takes the blurple instead, dropped to a third alpha to read as a tint on a row rather
    // than a solid bar. If exact row fidelity matters more, override `visuals.selection`
    // inside `sidebar()` only.
    visuals.selection.bg_fill = ACCENT.gamma_multiply(0.35);
    visuals.selection.stroke = Stroke::new(1.0, BRIGHT);

    // Corner radius is where the Discord feel actually lives: 8px on the pill-shaped rows
    // and buttons, against egui's default 2px.
    for w in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        w.corner_radius = CornerRadius::same(8);
        w.expansion = 0.0;
    }

    // Separators and body text.
    visuals.widgets.noninteractive.bg_fill = CHAT;
    visuals.widgets.noninteractive.weak_bg_fill = CHAT;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, SEPARATOR);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);

    // Resting rows and buttons are transparent so they pick up whichever panel they sit
    // on — the same `channel_row` has to look right on the sidebar and in the member list.
    visuals.widgets.inactive.bg_fill = Color32::TRANSPARENT;
    visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, MUTED);

    visuals.widgets.hovered.bg_fill = HOVER;
    visuals.widgets.hovered.weak_bg_fill = HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::NONE;
    // Stock egui thickens the stroke to 1.5 on hover, which re-rasterises the text a shade
    // bolder and makes rows twitch as the pointer crosses them. Same weight, brighter only.
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, BRIGHT);

    visuals.widgets.active.bg_fill = ACTIVE;
    visuals.widgets.active.weak_bg_fill = ACTIVE;
    visuals.widgets.active.bg_stroke = Stroke::NONE;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, BRIGHT);

    visuals.widgets.open.bg_fill = ACTIVE;
    visuals.widgets.open.weak_bg_fill = ACTIVE;
    visuals.widgets.open.bg_stroke = Stroke::NONE;
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, TEXT);

    let mut style = Style {
        visuals,
        ..Default::default()
    };
    style.spacing.item_spacing = egui::vec2(8.0, 4.0);
    style.spacing.button_padding = egui::vec2(8.0, 4.0);
    style.spacing.menu_margin = egui::Margin::same(8);
    // Channel rows are 32px tall in Discord; egui's default 20px interact height leaves them
    // looking like a list of links rather than a nav.
    style.spacing.interact_size.y = 32.0;

    // egui 0.35 keeps one style per theme and resolves which to use from the OS preference
    // every pass. Setting only the dark slot leaves a light-mode machine on stock egui
    // light, so write the same palette into both slots — there is only one palette here,
    // and this way the OS setting cannot reach the app at all.
    ctx.all_styles_mut(|slot| *slot = style.clone());
}

/// A panel frame filled with `fill`, keeping egui's default panel margins.
///
/// Only the side panels need this. The central panel already draws in [`CHAT`], since that
/// is what `panel_fill` is set to above.
pub fn panel(style: &Style, fill: Color32) -> Frame {
    Frame::side_top_panel(style).fill(fill)
}
