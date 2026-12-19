//! Stoat's look, measured off the web client (`docs/superpowers/reference.md`).
//!
//! The web client is Material 3: one dark scheme computed from a seed colour. Each `pub
//! const` below is one of its `--md-sys-color-*` roles, named after the role, so a view
//! reads `rgb(SURFACE_CONTAINER_LOW)` the way the web client's CSS reads
//! `var(--md-sys-color-surface-container-low)`. [`install`] also writes them into
//! `gpui-component`'s theme so its inputs, menus and markdown pick up the same palette.

use gpui::{App, Div, FontWeight, IntoElement, ParentElement, Pixels, Styled, div, px, rgb};

pub const PRIMARY: u32 = 0xb9c3ff;
pub const ON_PRIMARY: u32 = 0x202c61;
pub const PRIMARY_CONTAINER: u32 = 0x384379;
pub const ON_PRIMARY_CONTAINER: u32 = 0xdde1ff;
pub const SECONDARY_CONTAINER: u32 = 0x424659;
pub const ON_SECONDARY_CONTAINER: u32 = 0xdfe1f9;
pub const ERROR: u32 = 0xffb4ab;
pub const ON_ERROR: u32 = 0x690005;
pub const ERROR_CONTAINER: u32 = 0x93000a;
pub const ON_ERROR_CONTAINER: u32 = 0xffdad6;
pub const SURFACE: u32 = 0x121318;
pub const SURFACE_CONTAINER_LOWEST: u32 = 0x0d0e13;
pub const SURFACE_CONTAINER_LOW: u32 = 0x1b1b21;
pub const SURFACE_CONTAINER: u32 = 0x1f1f25;
pub const SURFACE_CONTAINER_HIGH: u32 = 0x292a2f;
pub const SURFACE_CONTAINER_HIGHEST: u32 = 0x34343a;
pub const ON_SURFACE: u32 = 0xe3e1e9;
pub const ON_SURFACE_VARIANT: u32 = 0xc6c5d0;
pub const OUTLINE: u32 = 0x90909a;
pub const OUTLINE_VARIANT: u32 = 0x45464f;

/// Presence. Online was measured; the rest were not on screen during the capture and
/// keep 0.0.3's values.
pub const ONLINE: u32 = 0x3abf7e;
pub const IDLE: u32 = 0xf39c12;
pub const FOCUS: u32 = 0x4a90d9;
pub const BUSY: u32 = 0xd94a4a;

pub fn presence_colour(p: crate::models::Presence) -> u32 {
    use crate::models::Presence::*;
    match p {
        Online => ONLINE,
        Idle => IDLE,
        Focus => FOCUS,
        Busy => BUSY,
        Invisible => OUTLINE,
    }
}

/// `--borderRadius-*`.
pub const RADIUS_XS: Pixels = px(4.);
pub const RADIUS_SM: Pixels = px(8.);
pub const RADIUS_MD: Pixels = px(12.);
pub const RADIUS_LG: Pixels = px(16.);
pub const RADIUS_XL: Pixels = px(28.);

/// Material's hover state layer: on-surface at 8% over whatever the row sits on.
pub fn hover_layer() -> gpui::Hsla {
    let mut c: gpui::Hsla = rgb(ON_SURFACE).into();
    c.a = 0.08;
    c
}

/// `over` laid on `base` at opacity `a`: a state layer on a filled surface, as one colour.
pub fn mix(base: u32, over: u32, a: f32) -> gpui::Rgba {
    let (b, o) = (rgb(base), rgb(over));
    let m = |x: f32, y: f32| x + (y - x) * a;
    gpui::Rgba { r: m(b.r, o.r), g: m(b.g, o.g), b: m(b.b, o.b), a: 1. }
}

/// The weights the web client asks Inter for.
pub const MEDIUM: FontWeight = FontWeight(500.);
pub const SEMIBOLD: FontWeight = FontWeight(600.);

/// Static weights: CoreText draws a variable font at its default weight only, so the
/// weights the type scale uses are cut from Inter's variable font as separate files.
const INTER: [&[u8]; 4] = [
    include_bytes!("../assets/Inter-Regular.ttf"),
    include_bytes!("../assets/Inter-Medium.ttf"),
    include_bytes!("../assets/Inter-SemiBold.ttf"),
    include_bytes!("../assets/Inter-Bold.ttf"),
];
const SYMBOLS: &[u8] = include_bytes!("../assets/MaterialSymbolsOutlined.ttf");
const SYMBOLS_FILLED: &[u8] = include_bytes!("../assets/MaterialSymbolsFilled.ttf");

/// Loads the fonts and points `gpui-component` at the Stoat palette. Call once, after
/// `gpui_component::init`.
pub fn install(cx: &mut App) {
    cx.text_system()
        .add_fonts(INTER.into_iter().chain([SYMBOLS, SYMBOLS_FILLED]).map(Into::into).collect())
        .expect("bundled fonts load");

    gpui_component::Theme::change(gpui_component::ThemeMode::Dark, None, cx);
    // `update`, not `global_mut`: it carries the palette on to the base theme that rich
    // text (links, inline code) reads its colours from.
    gpui_component::Theme::update(cx, |theme| {
        theme.font_family = "Inter".into();
        theme.font_size = px(14.);
        theme.radius = RADIUS_XS;
        theme.radius_lg = RADIUS_LG;
        theme.shadow = false;
        theme.focus_ring = false;

        let c = &mut theme.colors;
        c.background = rgb(SURFACE_CONTAINER_LOWEST).into();
        c.foreground = rgb(ON_SURFACE).into();
        c.border = rgb(OUTLINE_VARIANT).into();
        c.input = rgb(OUTLINE).into();
        c.ring = rgb(PRIMARY).into();
        c.caret = rgb(PRIMARY).into();
        c.selection = rgb(PRIMARY_CONTAINER).into();
        c.primary = rgb(PRIMARY).into();
        c.primary_hover = rgb(PRIMARY).into();
        c.primary_active = rgb(PRIMARY).into();
        c.primary_foreground = rgb(ON_PRIMARY).into();
        c.secondary = rgb(SECONDARY_CONTAINER).into();
        c.secondary_hover = rgb(SECONDARY_CONTAINER).into();
        c.secondary_active = rgb(SECONDARY_CONTAINER).into();
        c.secondary_foreground = rgb(ON_SECONDARY_CONTAINER).into();
        c.muted = rgb(SURFACE_CONTAINER_HIGH).into();
        c.muted_foreground = rgb(OUTLINE).into();
        c.accent = hover_layer();
        c.accent_foreground = rgb(ON_SURFACE).into();
        c.popover = rgb(SURFACE_CONTAINER).into();
        c.popover_foreground = rgb(ON_SURFACE).into();
        c.danger = rgb(ERROR).into();
        c.danger_foreground = rgb(ON_ERROR).into();
        c.link = rgb(PRIMARY).into();
        c.link_hover = rgb(PRIMARY).into();
        c.link_active = rgb(PRIMARY).into();
        c.scrollbar = gpui::hsla(0., 0., 0., 0.);
        c.scrollbar_thumb = rgb(OUTLINE_VARIANT).into();
        c.scrollbar_thumb_hover = rgb(OUTLINE).into();
        c.overlay = gpui::hsla(0., 0., 0., 0.5);
    });
}

/// The Material Symbols glyphs this app draws, by codepoint in the subset fonts under
/// `assets/`. Adding one means adding it to the subset as well.
#[derive(Clone, Copy)]
pub enum Icon {
    Add,
    AddReaction,
    AlternateEmail,
    BrokenImage,
    CallEnd,
    Check,
    ChevronRight,
    Close,
    Delete,
    Description,
    Dns,
    Edit,
    ExpandMore,
    Gif,
    Group,
    Headphones,
    History,
    Home,
    Inbox,
    Logout,
    Mic,
    MicOff,
    MoreVert,
    PersonAdd,
    PersonRemove,
    Schedule,
    Send,
    Settings,
    StickyNote,
    Tag,
    Visibility,
    VisibilityOff,
    WavingHand,
}

impl Icon {
    fn glyph(self) -> char {
        let cp = match self {
            Icon::Add => 0xe145,
            Icon::AddReaction => 0xe1d3,
            Icon::AlternateEmail => 0xe0e6,
            Icon::BrokenImage => 0xe3ad,
            Icon::CallEnd => 0xf0bc,
            Icon::Check => 0xe668,
            Icon::ChevronRight => 0xe5cc,
            Icon::Close => 0xe5cd,
            Icon::Delete => 0xe92e,
            Icon::Description => 0xe873,
            Icon::Dns => 0xe875,
            Icon::Edit => 0xf097,
            Icon::ExpandMore => 0xe5cf,
            Icon::Gif => 0xe908,
            Icon::Group => 0xea21,
            Icon::Headphones => 0xf01f,
            Icon::History => 0xe8b3,
            Icon::Home => 0xe9b2,
            Icon::Inbox => 0xe156,
            Icon::Logout => 0xe9ba,
            Icon::Mic => 0xe31d,
            Icon::MicOff => 0xe02b,
            Icon::MoreVert => 0xe5d4,
            Icon::PersonAdd => 0xea4d,
            Icon::PersonRemove => 0xef66,
            Icon::Schedule => 0xefd6,
            Icon::Send => 0xe163,
            Icon::Settings => 0xe8b8,
            Icon::StickyNote => 0xf1fc,
            Icon::Tag => 0xe9ef,
            Icon::Visibility => 0xe8f4,
            Icon::VisibilityOff => 0xe8f5,
            Icon::WavingHand => 0xe766,
        };
        char::from_u32(cp).expect("Material Symbols codepoints are valid chars")
    }
}

/// An outlined icon at `size`, coloured by the surrounding text colour.
pub fn icon(name: Icon, size: Pixels) -> Div {
    glyph("Material Symbols Outlined", name, size)
}

/// The filled variant. Only home and settings are in the filled subset: the rail draws
/// those two filled, as the web client does.
pub fn icon_filled(name: Icon, size: Pixels) -> Div {
    glyph("Material Symbols Filled", name, size)
}

fn glyph(family: &'static str, name: Icon, size: Pixels) -> Div {
    div()
        .flex_none()
        .size(size)
        .flex()
        .items_center()
        .justify_center()
        .font_family(family)
        .text_size(size)
        .line_height(size)
        .child(name.glyph().to_string())
}

/// Text at one of the reference's type-scale steps.
pub fn text(size: f32, weight: FontWeight, colour: u32, s: impl Into<gpui::SharedString>) -> impl IntoElement {
    div()
        .text_size(px(size))
        .font_weight(weight)
        .text_color(rgb(colour))
        .child(s.into())
}
