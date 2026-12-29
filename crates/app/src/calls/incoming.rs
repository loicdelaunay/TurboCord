//! Those who call us: a card each, over whatever the window shows, until it is answered, refused or
//! given up. It never takes the keyboard from what is being written: shortcuts answer.

use super::{answer, decline, names_of};
use crate::{
    bridge::follow,
    i18n::{Lang, Translate, calls as t, plural},
    images,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Change, Key, State};
use turbocord_ui::{
    UiExt,
    avatar::Avatar,
    base::{IconBtn, Tone},
    icons::Glyph,
    media::Source,
    theme::{ColorRole, Type, TypeExt, color},
};

/// Cards at the same time. The next ones wait for their turn.
const MOST: usize = 3;
const WIDTH: f32 = 380.0;

/// Everything that is drawn.
#[derive(Clone, PartialEq)]
struct Shown {
    channel: Key,
    /// The person, or the group.
    name: SharedString,
    avatar: Option<Source>,
    detail: SharedString,
    /// The server, when there are several.
    origin: Option<SharedString>,
}

pub struct IncomingCalls {
    shown: Vec<Shown>,
    _follow: Subscription,
}

fn shown(state: &State, side: f32, lang: Lang) -> Vec<Shown> {
    let several = state.instances.len() > 1;
    let card = |call: turbocord_core::state::Incoming| {
        let channel = call.channel;
        let instance = state.instance(channel.instance)?;
        let info = instance.private_channels.get(&channel.id)?;
        let group = info.kind == turbocord_model::ChannelKind::GroupDm;
        let names = || {
            let named = names_of(state, channel).into_iter().filter_map(|user| state.user(channel.with(user)));
            named.map(|user| state.display_name(channel, user)).collect::<Vec<_>>().join(", ")
        };
        let there = if group { names() } else { String::new() };
        Some(Shown {
            channel,
            name: state.channel_name(channel).into(),
            avatar: images::conversation(instance, info, side),
            detail: if there.is_empty() { t::INCOMING.get(lang).into() } else { t::already_there(lang, there).into() },
            origin: several.then(|| instance.config.name.clone().into()),
        })
    };
    state.incoming().into_iter().filter_map(card).collect()
}

impl IncomingCalls {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |this: &mut Self, batch, cx| {
            if batch.any(|c| matches!(c, Change::Call | Change::PrivateChannels)) || batch.instances() {
                this.refresh(cx);
            }
        });
        let mut this = Self { shown: Vec::new(), _follow: follow };
        this.refresh(cx);
        this
    }

    fn now(cx: &App) -> Vec<Shown> {
        cx.core().read(|s| shown(s, cx.ui().metrics().avatar_message.max(40.0), cx.lang()))
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let shown = Self::now(cx);
        if shown != self.shown {
            self.shown = shown;
            cx.notify();
        }
    }
}

/// The one that the shortcuts are about: the first that rang.
pub fn first(cx: &App) -> Option<Key> {
    cx.core().read(|s| s.incoming().first().map(|call| call.channel))
}

fn card(shown: Shown, first: bool, cx: &App) -> impl IntoElement + use<> {
    let m = *cx.ui().metrics();
    let channel = shown.channel;
    let side = m.avatar_message.max(40.0);
    let button = (m.touch_target * 1.15).max(40.0).round();
    let line = |text: SharedString| {
        div().truncate().type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(text)
    };
    let id = |what: &str| ElementId::Name(format!("{what}-{}-{}", channel.instance.0, channel.id).into());
    // The keys only answer the first one: said there.
    let hint = |label, keys: &str| {
        let label = cx.t(label);
        if first { format!("{label} ({keys})") } else { label.to_string() }
    };
    let command = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" };
    let enter = if cx.lang() == Lang::French { "Entrée" } else { "Enter" };
    let texts = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .child(div().truncate().type_scale(Type::Title).child(shown.name.clone()))
        // Two lines, for those who are there to be named in a narrow window.
        .child(line(shown.detail.clone()).whitespace_normal().line_clamp(2))
        .children(shown.origin.clone().map(line));
    div()
        .id(id("incoming"))
        .debug_selector(move || format!("incoming-{}", channel.id))
        .role(Role::Alert)
        .aria_label(format!("{} – {}", shown.name, shown.detail))
        .occlude()
        .flex()
        .items_center()
        .w_full()
        .gap(px(m.gap * 1.25))
        .p(px(m.gap * 1.5))
        .rounded(cx.ui().radius(20.0))
        .shadow_lg()
        .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
        .text_color(color(ColorRole::ON_SURFACE))
        .child(Avatar::new("avatar", shown.name, side).image(shown.avatar).on(ColorRole::SURFACE_CONTAINER_HIGHEST))
        .child(texts)
        .child(
            div()
                .flex()
                .flex_none()
                .gap(px(m.gap))
                .child(
                    div().debug_selector(move || format!("decline-{}", channel.id)).child(
                        IconBtn::new(id("decline"), Glyph::CallEnd, hint(t::DECLINE, "Esc"))
                            .size(button)
                            .tone(Tone::Stop)
                            .on_click(move |_, _, cx| decline(channel, cx)),
                    ),
                )
                .child(
                    div().debug_selector(move || format!("answer-{}", channel.id)).child(
                        IconBtn::new(id("answer"), Glyph::Call, hint(t::ANSWER, &format!("{command}+{enter}")))
                            .size(button)
                            .tone(Tone::Go)
                            .on_click(move |_, _, cx| answer(channel, cx)),
                    ),
                ),
        )
}

impl Render for IncomingCalls {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Again: the language may be another one.
        self.shown = Self::now(cx);
        if self.shown.is_empty() {
            return div();
        }
        let m = *cx.ui().metrics();
        let more = self.shown.len().saturating_sub(MOST);
        let width = WIDTH * m.text_scale.max(1.0);
        let cards: Vec<_> =
            self.shown.iter().take(MOST).cloned().enumerate().map(|(i, c)| card(c, i == 0, cx)).collect();
        let more = (more > 0).then(|| {
            div()
                .occlude()
                .px(px(m.gap * 1.5))
                .py(px(m.gap * 0.5))
                .rounded_full()
                .shadow_md()
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                .text_color(color(ColorRole::ON_SURFACE))
                .type_scale(Type::Small)
                .child(plural(cx.lang(), more as u64, t::ONE_MORE, t::MANY_MORE))
        });
        let room = f32::from(window.bounds().size.width) - 2.0 * m.gap;
        // Only the cards take the pointer.
        div().absolute().top(px(m.gap)).left_0().right_0().flex().justify_center().child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .w(px(width.min(room)))
                .gap(px(m.gap))
                .font_family(cx.ui().font_family())
                .children(cards)
                .children(more),
        )
    }
}
