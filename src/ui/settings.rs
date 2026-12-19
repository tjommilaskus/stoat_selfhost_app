//! The settings overlay: the web client's full-window settings layout, holding this
//! app's one page, the instance URLs.

use super::{Stoat, filled_field, icon_button, pill_button};
use crate::config::Settings;
use crate::net::Command;
use crate::theme::{self, Icon};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AppContext as _, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    Window, div, px, rgb,
};
use gpui_component::input::InputState;

const LABELS: [&str; 5] = ["API", "Gateway", "Autumn (files)", "January (embeds)", "Gifbox"];

/// The five URL inputs, filled from the settings when the overlay opens.
pub struct Form {
    fields: [Entity<InputState>; 5],
}

fn urls(s: &Settings) -> [String; 5] {
    [s.api_url.clone(), s.ws_url.clone(), s.autumn_url.clone(), s.january_url.clone(), s.gifbox_url.clone()]
}

impl Form {
    pub fn new(settings: &Settings, window: &mut Window, cx: &mut Context<Stoat>) -> Self {
        let fields = urls(settings).map(|url| cx.new(|cx| InputState::new(window, cx).default_value(url)));
        fields[0].update(cx, |f, cx| f.focus(window, cx));
        Self { fields }
    }

    fn fill(&self, settings: &Settings, window: &mut Window, cx: &mut Context<Stoat>) {
        for (field, url) in self.fields.iter().zip(urls(settings)) {
            field.update(cx, |f, cx| f.set_value(url, window, cx));
        }
    }

    fn read(&self, cx: &Context<Stoat>) -> Settings {
        let [api_url, ws_url, autumn_url, january_url, gifbox_url] =
            self.fields.each_ref().map(|f| f.read(cx).value().trim().to_string());
        Settings { api_url, ws_url, autumn_url, january_url, gifbox_url }
    }
}

impl Stoat {
    fn close_settings(&mut self, cx: &mut Context<Self>) {
        self.settings = None;
        cx.notify();
    }

    fn save_settings(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &self.settings else { return };
        let draft = form.read(cx);
        match draft.save() {
            Ok(()) => {
                self.session.settings = draft;
                self.session.error = Some("Saved. Restart to connect to the new URLs.".into());
            }
            Err(e) => self.session.error = Some(format!("could not save settings: {e}")),
        }
        cx.notify();
    }
}

pub fn render(stoat: &mut Stoat, window: &mut Window, cx: &mut Context<Stoat>) -> impl IntoElement {
    let form = stoat.settings.as_ref().expect("only rendered while open");
    let fields = form.fields.clone();
    let logged_in = stoat.session.logged_in;

    let nav = div()
        .w(px(300.))
        .h_full()
        .pt(px(74.))
        .pr_3()
        .flex()
        .flex_col()
        .items_end()
        .bg(rgb(theme::SURFACE_CONTAINER_HIGHEST))
        .child(
            div()
                .w(px(218.))
                .px_2()
                .pb_1()
                .text_size(px(12.))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(theme::OUTLINE))
                .child("INSTANCE"),
        )
        .child(nav_item("nav-instance", Icon::Dns, "Server URLs", true))
        .child(div().flex_1())
        .when(logged_in, |d| {
            d.child(
                nav_item("nav-logout", Icon::Logout, "Log out", false)
                    .text_color(rgb(theme::ERROR))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.session.send(Command::Logout);
                        this.close_settings(cx);
                    })),
            )
            .pb_4()
        });

    let content = div()
        .flex_1()
        .h_full()
        .flex()
        .gap_8()
        .pl_8()
        .pt(px(80.))
        .bg(rgb(theme::SURFACE_CONTAINER_LOW))
        .rounded_l(px(30.))
        .child(
            div()
                .id("settings-scroll")
                .flex_1()
                .max_w(px(560.))
                .h_full()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_3()
                .pb_8()
                .children(
                    fields
                        .iter()
                        .zip(LABELS)
                        .map(|(field, label)| filled_field(field, Some(label), None, window, cx)),
                )
                .child(
                    div()
                        .mt_3()
                        .flex()
                        .gap_2()
                        .child(pill_button("save", "Save", true).on_click(cx.listener(|this, _, _, cx| this.save_settings(cx))))
                        .child(pill_button("defaults", "Reset to defaults", false).on_click(cx.listener(
                            |this, _, window, cx| {
                                if let Some(form) = this.settings.take() {
                                    form.fill(&Settings::default(), window, cx);
                                    this.settings = Some(form);
                                }
                            },
                        )))
                        .child(pill_button("revert", "Revert", false).on_click(cx.listener(|this, _, window, cx| {
                            if let Some(form) = this.settings.take() {
                                form.fill(&this.session.settings.clone(), window, cx);
                                this.settings = Some(form);
                            }
                        }))),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(theme::OUTLINE))
                        .child("URL changes apply on the next start."),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .child(
                    icon_button("close-settings", Icon::Close, 40.)
                        .bg(rgb(theme::SECONDARY_CONTAINER))
                        .text_color(rgb(theme::ON_SECONDARY_CONTAINER))
                        .on_click(cx.listener(|this, _, _, cx| this.close_settings(cx))),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(theme::SEMIBOLD)
                        .text_color(rgb(theme::ON_SURFACE_VARIANT))
                        .child("ESC"),
                ),
        );

    div()
        .id("settings")
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .bg(rgb(theme::SURFACE_CONTAINER_HIGHEST))
        .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
            if ev.keystroke.key == "escape" {
                this.close_settings(cx);
            }
        }))
        .child(nav)
        .child(content)
}

fn nav_item(id: &'static str, icon: Icon, label: &'static str, selected: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .w(px(218.))
        .h(px(49.))
        .px_2()
        .flex()
        .items_center()
        .gap_2()
        .rounded(theme::RADIUS_SM)
        .text_size(px(16.))
        .font_weight(theme::MEDIUM)
        .cursor_pointer()
        .map(|d| {
            if selected {
                d.bg(rgb(theme::PRIMARY_CONTAINER)).text_color(rgb(theme::ON_PRIMARY_CONTAINER))
            } else {
                d.hover(|s| s.bg(theme::hover_layer()))
            }
        })
        .child(theme::icon(icon, px(20.)))
        .child(label)
}
