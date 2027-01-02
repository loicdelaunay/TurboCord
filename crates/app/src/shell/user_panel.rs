//! Who we are, at the bottom of the sidebar.

use crate::{
    bridge::follow,
    calls,
    i18n::{Translate, calls as calls_text, shell as t},
    images, menus, overlay,
    people::presence,
    settings,
    shared::{AppExt, act_then},
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{InstanceId, State, client::SettingsEdit, state::Connection};
use turbocord_model::Status;
use turbocord_ui::{
    UiExt,
    avatar::Avatar,
    base::{IconBtn, Tone},
    icons::Glyph,
    overlay::MenuEntry,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

/// Whether the others see what we play with this account. `None` where nothing is ever shown.
pub fn shows_game(state: &State, account: InstanceId) -> Option<bool> {
    let instance = state.instance(account).filter(|i| i.config.endpoints.quirks.official)?;
    Some(instance.account.show_current_game.unwrap_or(true))
}

/// For the account, and so in every application where it is logged in.
pub fn show_game(account: InstanceId, shown: bool, cx: &mut App) {
    let edit = SettingsEdit { show_current_game: Some(shown), ..Default::default() };
    let told = if shown { t::GAME_SHOWN } else { t::GAME_HIDDEN };
    act_then(
        cx,
        move |core| async move { core.edit_privacy(account, edit).await },
        move |(), cx| overlay::toast(cx.t(told), cx),
    );
}

pub struct UserPanel {
    sound: Sound,
    _follow: Subscription,
}

/// What we turned off, for this call or the next one, and what a moderator did in this one.
#[derive(Clone, Copy, PartialEq, Default)]
struct Sound {
    muted: bool,
    deafened: bool,
    silenced: bool,
    unhearing: bool,
}

impl Sound {
    fn now(state: &State) -> Self {
        let place = state.call.as_ref().and_then(|call| {
            let me = state.instance(call.channel.instance)?.me.id;
            calls::place_of(state, call.guild?, me)
        });
        let place = place.map(|(place, _)| place).unwrap_or_default();
        Self {
            muted: state.saved.muted || state.saved.deafened,
            deafened: state.saved.deafened,
            silenced: place.mute || place.suppress,
            unhearing: place.deaf,
        }
    }

    fn buttons(self, cx: &App) -> [Div; 2] {
        let m = cx.ui().metrics();
        let button = |id, (on, off): (Glyph, Glyph), pressed: bool, forced: bool, label| {
            let glyph = if pressed || forced { off } else { on };
            let tone = if pressed || forced { Tone::Danger } else { Tone::Standard };
            IconBtn::new(id, glyph, cx.t(label)).size(m.touch_target.min(36.0)).tone(tone).toggle(pressed)
        };
        let microphone = match self {
            Self { silenced: true, .. } => calls_text::MUTED_FOR_ALL,
            Self { muted: true, .. } => calls_text::UNMUTE,
            _ => calls_text::MUTE,
        };
        let sound = match self {
            Self { unhearing: true, .. } => calls_text::DEAFENED_FOR_ALL,
            Self { deafened: true, .. } => calls_text::UNDEAFEN,
            _ => calls_text::DEAFEN,
        };
        [
            button("microphone", (Glyph::Mic, Glyph::MicOff), self.muted, self.silenced, microphone)
                .on_click(|_, _, cx| calls::toggle_microphone(cx)),
            button("sound", (Glyph::Headphones, Glyph::HeadphonesOff), self.deafened, self.unhearing, sound)
                .on_click(|_, _, cx| calls::toggle_sound(cx)),
        ]
        .map(|button| {
            // As on Discord, a right click leads to the devices.
            div().flex_none().child(button).on_mouse_down(MouseButton::Right, |e, window, cx| {
                cx.stop_propagation();
                overlay::menu(e.position, window, cx, |_, cx| {
                    let open = |window: &mut Window, cx: &mut App| settings::open(settings::Page::Voice, window, cx);
                    vec![MenuEntry::new(cx.t(calls_text::VOICE_SETTINGS), open).icon(Glyph::Settings)]
                });
            })
        })
    }
}

/// The account used where we are; the first one outside of any server.
pub fn account(state: &State) -> Option<InstanceId> {
    let here = match &state.tabs().active().location {
        turbocord_core::Location::Channel(key) | turbocord_core::Location::Guild(key) => Some(key.instance),
        _ => None,
    };
    here.filter(|id| state.instance(*id).is_some()).or_else(|| state.instances.first().map(|i| i.id()))
}

pub fn height(cx: &App) -> f32 {
    let m = cx.ui().metrics();
    let row = m.avatar_list.max(m.touch_target) + m.gap * 1.5;
    (row + m.gap * 2.0).round()
}

impl UserPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |this: &mut Self, batch, cx| {
            // Who talks changes a call all the time, and nothing here.
            let sound = cx.core().read(Sound::now);
            if batch.has(turbocord_core::Change::Settings)
                || batch.instances()
                || batch.has(turbocord_core::Change::Tabs)
                || sound != this.sound
            {
                this.sound = sound;
                cx.notify();
            }
        });
        Self { sound: cx.core().read(Sound::now), _follow: follow }
    }
}

impl Render for UserPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        let me = cx.core().read(|s| {
            let id = account(s)?;
            let instance = s.instance(id)?;
            let online = instance.connection == Connection::Online;
            let status = if online { instance.account.status.unwrap_or(Status::Online) } else { Status::Offline };
            let custom = instance.account.custom_status.as_ref().and_then(|c| c.text.clone()).filter(|t| !t.is_empty());
            let hidden = instance.account.show_current_game == Some(false);
            let playing = s.playing.as_ref().filter(|_| online && !hidden).map(|game| t::playing(lang, &game.name));
            let detail = match (custom.or(playing), s.instances.len()) {
                (Some(text), _) => text,
                // Which of the accounts this is.
                (None, 2..) => instance.config.name.clone(),
                (None, _) => t::status(status, lang).to_owned(),
            };
            let avatar = images::avatar(instance, &instance.me, m.avatar_list);
            Some((id, instance.me.display_name().to_owned(), avatar, status, detail))
        });
        let panel = div()
            .flex()
            .items_center()
            .size_full()
            .gap(px(m.gap * 0.5))
            .p(px(m.gap * 0.5))
            .rounded(cx.ui().radius(12.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGH));
        let identity = me.map(|(id, name, avatar, status, detail)| {
            let two_lines = m.avatar_list >= 24.0;
            div()
                .id("me")
                .role(Role::Button)
                .aria_label(cx.t(t::STATUS))
                .tab_index(0)
                .flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .items_center()
                .gap(px(m.gap))
                .px(px(m.gap * 0.5))
                .rounded(cx.ui().radius(10.0))
                .cursor_pointer()
                .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.08)))
                .tooltip(turbocord_ui::base::tip(cx.t(t::STATUS)))
                .child(
                    Avatar::new("avatar", name.clone(), m.avatar_list)
                        .image(avatar)
                        .presence(presence(Some(status)))
                        .on(ColorRole::SURFACE_CONTAINER_HIGH),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().type_scale(Type::Label).line_height(relative(1.25)).child(name))
                        .when(two_lines, |d| {
                            d.child(
                                div()
                                    .truncate()
                                    .type_scale(Type::Small)
                                    .line_height(relative(1.25))
                                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                    .child(detail),
                            )
                        }),
                )
                .on_click(move |e, window, cx| menus::status::open(id, e.position(), window, cx))
        });
        // The name comes first where there is little room.
        let roomy = m.sidebar_width >= (m.touch_target.min(36.0) * 4.0 + m.avatar_list + m.gap * 6.0).max(200.0);
        let game = cx.core().read(|s| {
            let id = account(s).filter(|_| roomy && s.settings.features.game_button)?;
            Some((id, shows_game(s, id)?))
        });
        let game = game.map(|(id, shown)| {
            let (glyph, label) = if shown { (Glyph::Game, t::HIDE_GAME) } else { (Glyph::GameOff, t::SHOW_GAME) };
            let button = IconBtn::new("game", glyph, cx.t(label))
                .size(m.touch_target.min(36.0))
                .tone(if shown { Tone::Standard } else { Tone::Danger })
                .toggle(!shown)
                .on_click(move |_, _, cx| show_game(id, !shown, cx));
            div().debug_selector(|| "game-button".into()).flex_none().child(button)
        });
        div().size_full().p(px(m.gap)).bg(color(ColorRole::SURFACE_CONTAINER_LOW)).child(
            panel
                .children(identity)
                .when(cx.core().read(|s| s.instances.is_empty()), |d| d.child(div().flex_1()))
                .children(game)
                .children(self.sound.buttons(cx))
                .child(
                    IconBtn::new("settings", Glyph::Settings, cx.t(t::SETTINGS))
                        .size(m.touch_target.min(36.0))
                        .on_click(|_, window, cx| settings::open(settings::Page::default(), window, cx)),
                ),
        )
    }
}
