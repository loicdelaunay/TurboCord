//! The address a guild chose for its invitation, above the ordinary ones.

use super::{
    factor,
    guild::{is_official, served::has_feature},
    picks::{problem, title},
    widgets::{Loaded, hint},
};
use crate::{
    bridge::follow,
    dialogs, errors,
    i18n::{Translate, admin as t, common, menus as mt},
    manage::widgets::concerns,
    overlay::{self, Confirm},
    shared::{AppExt, copy},
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use turbocord_core::Key;
use turbocord_model::VanityUrl;
use turbocord_ui::{
    UiExt,
    base::IconBtn,
    controls::{Emphasis, button, text_field},
    icons::{Glyph, icon},
    theme::{ColorRole, Type, TypeExt, color},
};

/// Chooses it and changes it.
const MAY: &str = "VANITY_URL";
/// Was given one: it can only be given up.
const GIVEN: &str = "GUILD_WEB_PAGE_VANITY_URL";

pub struct Vanity {
    guild: Key,
    known: Loaded<VanityUrl>,
    /// The server was asked, which only makes sense with the feature.
    asked: bool,
    code: Entity<InputState>,
    error: Option<SharedString>,
    busy: bool,
    _subscriptions: [Subscription; 2],
}

/// Whether there is anything to say of it: elsewhere than on Discord, only with the feature.
pub fn applies(guild: Key, cx: &App) -> bool {
    is_official(guild, cx) || has_feature(guild, MAY, cx) || has_feature(guild, GIVEN, cx)
}

fn is_sound(code: &str) -> bool {
    (2..=25).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

impl Vanity {
    pub fn new(guild: Key, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let code = cx.new(|cx| InputState::new(window, cx));
        let subscriptions = [
            cx.subscribe_in(&code, window, |this: &mut Self, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.save(window, cx),
                InputEvent::Change => {
                    this.error = None;
                    cx.notify();
                }
                _ => {}
            }),
            follow(cx, move |_, batch, cx| {
                if concerns(batch, guild) {
                    cx.notify();
                }
            }),
        ];
        let known = Loaded::Waiting;
        Self { guild, known, asked: false, code, error: None, busy: false, _subscriptions: subscriptions }
    }

    fn load(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (core, guild) = (cx.core().clone(), self.guild);
        cx.spawn_in(window, async move |this, cx| {
            let result = core.vanity_url(guild).await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(known) => this.adopt(known, window, cx),
                    Err(e) => this.known = Loaded::Failed(errors::describe(&e, cx.lang())),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn adopt(&mut self, known: VanityUrl, window: &mut Window, cx: &mut Context<Self>) {
        let code = known.code.clone().unwrap_or_default();
        self.code.update(cx, |c, cx| c.set_value(code, window, cx));
        self.known = Loaded::Ready(known);
    }

    fn current(&self) -> Option<&str> {
        self.known.ready()?.code.as_deref().filter(|c| !c.is_empty())
    }

    fn typed(&self, cx: &App) -> String {
        self.code.read(cx).value().trim().to_owned()
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let code = self.typed(cx);
        if is_sound(&code) && self.current() != Some(&code) {
            self.set(Some(code), window, cx);
        }
    }

    fn set(&mut self, code: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();
        let (guild, this) = (self.guild, cx.weak_entity());
        let said = cx.t(if code.is_some() { t::VANITY_SAVED } else { t::VANITY_GONE });
        let action = move |core: turbocord_core::Core| {
            let code = code.clone();
            async move { core.set_vanity_url(guild, code).await }
        };
        factor::act(guild.instance, window, cx, action, move |result, window, cx| {
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(new) => {
                        this.adopt(new, window, cx);
                        overlay::toast(said, cx);
                    }
                    Err(e) => this.error = Some(errors::describe(&e, cx.lang())),
                }
                cx.notify();
            });
        });
    }

    fn give_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(code) = self.current() else { return };
        let question = Confirm {
            title: t::give_up_title(cx.lang(), code).into(),
            text: cx.t(t::GIVE_UP_TEXT),
            action: cx.t(t::GIVE_UP),
            danger: true,
        };
        let this = cx.weak_entity();
        overlay::confirm(question, window, cx, move |window, cx| {
            let _ = this.update(cx, |this, cx| this.set(None, window, cx));
        });
    }

    /// What is known of the address, to copy it.
    fn address(&self, known: &VanityUrl, cx: &App) -> Option<Div> {
        let m = *cx.ui().metrics();
        let code = known.code.as_deref().filter(|c| !c.is_empty())?;
        let address = dialogs::invite::link(self.guild.instance, code, cx);
        let copied = address.clone();
        let uses = crate::i18n::manage::uses(cx.lang(), crate::i18n::grouped(cx.lang(), known.uses));
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(m.gap))
                .child(icon(Glyph::Link, px(m.icon_small)).text_color(color(ColorRole::PRIMARY)))
                .child(div().min_w_0().truncate().type_scale(Type::Label).child(address))
                .child(
                    IconBtn::new("copy-vanity", Glyph::Copy, cx.t(mt::COPY_LINK))
                        .on_click(move |_, _, cx| copy(copied.clone(), cx)),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .flex_none()
                        .type_scale(Type::Small)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(uses),
                ),
        )
    }
}

impl Render for Vanity {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let guild = self.guild;
        let (may, given) = (has_feature(guild, MAY, cx), has_feature(guild, GIVEN, cx));
        let card = div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(m.gap * 1.25))
            .p(px(m.padding))
            .rounded(cx.ui().radius(16.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .child(title(t::VANITY, cx));
        if !may && !given {
            let level = cx.core().read(|s| s.guild(guild).map_or(0, |g| g.info.premium_tier));
            return card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(m.gap))
                    .child(icon(Glyph::Lock, px(m.icon_small)).text_color(color(ColorRole::ON_SURFACE_VARIANT)))
                    .child(hint(t::vanity_locked(cx.lang(), level)).flex_1().min_w_0()),
            );
        }
        // Here and not before: a boost may bring the feature while the page is open.
        if !std::mem::replace(&mut self.asked, true) {
            self.load(window, cx);
        }
        let known = match &self.known {
            Loaded::Ready(known) => known.clone(),
            Loaded::Waiting => return card.child(hint("…")),
            Loaded::Failed(e) => return card.child(problem(e.clone())),
        };
        let typed = self.typed(cx);
        let changed = self.current().unwrap_or_default() != typed;
        let sound = is_sound(&typed);
        let host = dialogs::invite::link(guild.instance, "", cx);
        let host: SharedString = host.trim_start_matches("https://").trim_start_matches("http://").to_owned().into();
        let form = may.then(|| {
            div()
                .flex()
                .items_start()
                .gap(px(m.gap))
                .child(
                    div().flex_1().min_w_0().child(
                        text_field("vanity", &self.code, cx.t(t::VANITY_CODE), cx)
                            .prefix(host)
                            .max_length(25)
                            .error(changed && !typed.is_empty() && !sound)
                            .supporting_text(cx.t(t::VANITY_RULES)),
                    ),
                )
                .child(
                    div().pt(px(6.0)).child(
                        button("save-vanity", cx.t(common::SAVE), Emphasis::Filled, cx)
                            .disabled(self.busy || !changed || !sound)
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
                )
        });
        let address = self.address(&known, cx);
        let none = address.is_none().then(|| hint(cx.t(t::VANITY_NONE)));
        let give_up = self.current().is_some().then(|| {
            div().flex().child(
                button("give-up", cx.t(t::GIVE_UP), Emphasis::Text, cx)
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.give_up(window, cx))),
            )
        });
        card.child(hint(cx.t(t::VANITY_D)).type_scale(Type::Small))
            .children(address)
            .children(none)
            .children(form)
            .children(self.error.clone().map(problem))
            .children(give_up)
    }
}

#[cfg(test)]
mod tests {
    use super::is_sound;

    #[test]
    fn addresses_have_a_form() {
        assert!(is_sound("rust-fr") && is_sound("42"));
        for wrong in ["", "a", "Rust", "rust fr", "rust_fr", "é-é", &"x".repeat(26)] {
            assert!(!is_sound(wrong), "{wrong}");
        }
    }
}
