//! What plays, above our name at the bottom of the sidebar.
//!
//! The connection to the system belongs to this view: it goes with the window, or as
//! soon as the setting is off.

use super::{AVAILABLE, Line, MAX_LENGTH, Order, Players, Playing, System, system};
use crate::{
    bridge::follow,
    i18n::{Translate, features as t},
    interface, overlay,
    shared::AppExt,
};
use futures::{StreamExt, channel::mpsc};
use gpui_kit::{prelude::*, *};
use std::time::{Duration, Instant};
use turbocord_core::Change;
use turbocord_ui::{
    Metrics, UiExt,
    base::{IconBtn, Tone, tip_with},
    controls::ThinSlider,
    icons::{Glyph, icon},
    media::{Picture, Source},
    overlay::MenuEntry,
    theme::{ColorRole, Type, TypeExt, color},
};

/// How long what the user chose holds against what a player says meanwhile.
const HOLD: Duration = Duration::from_millis(500);

pub struct PlayerCard {
    /// `None` when the setting is off.
    system: Option<Box<dyn System>>,
    listening: Task<()>,
    players: Players,
    folded: bool,
    /// The window is on screen.
    visible: bool,
    /// The next move of the progress line.
    beat: Option<Task<()>>,
    /// When the volume was last changed here.
    volume_set: Option<Instant>,
    _subscriptions: [Subscription; 2],
}

impl PlayerCard {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subscriptions = [
            follow(cx, |this: &mut Self, batch, cx| {
                if batch.has(Change::Settings) {
                    this.listen(cx);
                }
            }),
            cx.observe_window_visibility(window, |this, visibility, _, cx| {
                this.visible = visibility.is_visible();
                this.beat = None;
                cx.notify();
            }),
        ];
        let mut this = Self {
            system: None,
            listening: Task::ready(()),
            players: Players::default(),
            folded: interface::read(cx.core()).player_folded,
            visible: window.is_visible(),
            beat: None,
            volume_set: None,
            _subscriptions: subscriptions,
        };
        this.listen(cx);
        this
    }

    /// Starts or stops with the setting.
    fn listen(&mut self, cx: &mut Context<Self>) {
        let on = AVAILABLE && cx.core().read(|s| s.settings.features.player);
        if on == self.system.is_some() {
            return;
        }
        (self.listening, self.beat) = (Task::ready(()), None);
        self.players = Players::default();
        self.system = None;
        if on {
            let (tell, told) = mpsc::unbounded();
            self.system = system::listen(tell, cx.core());
            self.hear(told, cx);
        }
        cx.notify();
    }

    fn hear(&mut self, mut told: mpsc::UnboundedReceiver<Vec<Playing>>, cx: &mut Context<Self>) {
        self.listening = cx.spawn(async move |this, cx| {
            while let Some(all) = told.next().await {
                if this.update(cx, |this, cx| this.told(all, cx)).is_err() {
                    break;
                }
            }
        });
    }

    fn told(&mut self, mut all: Vec<Playing>, cx: &mut Context<Self>) {
        let now = Instant::now();
        cx.core().read(|s| {
            let servers = || s.instances.iter().flat_map(|i| [&i.config.endpoints.api, &i.config.endpoints.cdn]);
            all.iter_mut().for_each(|p| _ = p.cover.take_if(|cover| is_among(cover, servers())));
        });
        if self.volume_set.is_some_and(|at| now.duration_since(at) < HOLD)
            && let Some(shown) = self.players.current()
            && let Some(told) = all.iter_mut().find(|p| p.id == shown.id)
        {
            told.volume = told.volume.and(shown.volume);
        }
        if self.players.told(all, now) && self.visible {
            self.beat = None;
            cx.notify();
        }
    }

    fn order(&mut self, order: Order, cx: &mut Context<Self>) {
        let now = Instant::now();
        let (Some(system), Some(playing)) = (&self.system, self.players.current_mut()) else { return };
        system.order(&playing.id, order);
        // Shown at once: not all players say it, and it is read again later.
        match order {
            Order::Seek(to) => {
                if let Some(line) = &mut playing.line {
                    (line.at, line.told) = (to.min(line.length), now);
                }
            }
            Order::Volume(volume) => {
                playing.volume = Some(volume);
                self.volume_set = Some(now);
            }
            Order::Previous | Order::Toggle | Order::Next => {}
        }
        self.beat = None;
        cx.notify();
    }

    fn fold(&mut self, folded: bool, cx: &mut Context<Self>) {
        self.folded = folded;
        self.beat = None;
        interface::update(cx, |i| i.player_folded = folded);
        cx.notify();
    }

    fn choose(&mut self, id: String, cx: &mut Context<Self>) {
        self.players.choose(id);
        self.volume_set = None;
        self.beat = None;
        cx.notify();
    }

    /// Draws the line again when the time it shows changes. Only called as it is drawn:
    /// a card that nobody sees wakes up once at most.
    fn beat(&mut self, line: &Line, cx: &mut Context<Self>) {
        if self.beat.is_some() || !self.visible {
            return;
        }
        let Some(wait) = line.next_change(Instant::now()) else { return };
        self.beat = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                this.beat = None;
                cx.notify();
            });
        }));
    }

    fn menu(&self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        overlay::menu_above(at, window, cx, move |_, cx| {
            let Some(card) = this.upgrade() else { return Vec::new() };
            let players = &card.read(cx).players;
            let entry = |p: &Playing| {
                let (this, id) = (this.clone(), p.id.clone());
                let entry = MenuEntry::new(p.player.clone(), move |_, cx| {
                    let _ = this.update(cx, |this, cx| this.choose(id.clone(), cx));
                });
                entry.detail(p.title.clone()).checked(Some(&p.id) == players.shown.as_ref())
            };
            players.all.iter().map(entry).collect()
        });
    }

    fn button(
        &self,
        id: &'static str,
        glyph: Glyph,
        label: SharedString,
        enabled: bool,
        order: Order,
        cx: &Context<Self>,
    ) -> IconBtn {
        let m = cx.ui().metrics();
        IconBtn::new(id, glyph, label)
            .size(m.touch_target.min(36.0))
            .disabled(!enabled)
            .on_click(cx.listener(move |this, _, _, cx| this.order(order, cx)))
    }

    fn toggle(&self, playing: &Playing, cx: &Context<Self>) -> IconBtn {
        let (glyph, label) = if playing.paused { (Glyph::Play, t::PLAY) } else { (Glyph::Pause, t::PAUSE) };
        self.button("toggle", glyph, cx.t(label), playing.can.toggle, Order::Toggle, cx)
    }

    fn progress(&self, line: Line, seeks: bool, cx: &Context<Self>) -> Div {
        let (at, length) = (line.now(Instant::now()), line.length);
        let text = t::position(cx.lang(), mark(at), mark(length));
        let done = at.div_duration_f32(length);
        // Ten seconds for each press of an arrow.
        let step = Duration::from_secs(10).div_duration_f32(length).min(1.0);
        let slider = ThinSlider::new("position", cx.t(t::POSITION), done, text).step(step).without_drag();
        let slider =
            if seeks { slider.on_change(slide(cx, move |to| Order::Seek(length.mul_f32(to)))) } else { slider };
        div()
            .flex()
            .items_center()
            .w_full()
            .gap(px(cx.ui().metrics().gap))
            .type_scale(Type::Small)
            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
            .child(mark(at))
            .child(slider)
            .child(mark(length))
    }

    fn controls(&self, playing: &Playing, m: &Metrics, cx: &Context<Self>) -> Div {
        let volume = playing.volume.map(|volume| {
            let text = t::percent(cx.lang(), (volume * 100.0).round());
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(m.gap * 0.5))
                .pr(px(m.gap))
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(icon(Glyph::Voice, px(m.icon_small)))
                .child(
                    ThinSlider::new("volume", cx.t(t::VOLUME), volume, text)
                        // Hundredths are enough: a drag would tell far more.
                        .on_change(slide(cx, |to| Order::Volume((to * 100.0).round() / 100.0))),
                )
        });
        let can = playing.can;
        div()
            .flex()
            .items_center()
            .w_full()
            .gap(px(m.gap * 0.25))
            .child(self.button("previous", Glyph::Previous, cx.t(t::PREVIOUS), can.previous, Order::Previous, cx))
            .child(self.toggle(playing, cx).tone(Tone::Tonal))
            .child(self.button("next", Glyph::Next, cx.t(t::NEXT), can.next, Order::Next, cx))
            .child(div().w(px(m.gap * 0.5)))
            .child(match volume {
                Some(volume) => volume,
                None => div().flex_1(),
            })
            .when(self.players.all.len() > 1, |d| {
                let label = t::choose(cx.lang(), &playing.player);
                d.child(
                    IconBtn::new("players", Glyph::Switch, label)
                        .size(m.touch_target.min(36.0))
                        .icon_size(m.icon_small)
                        .on_click(cx.listener(|this, e: &ClickEvent, window, cx| this.menu(e.position(), window, cx))),
                )
            })
    }
}

/// The servers of the user are not for players to reach.
fn is_among<'a>(cover: &Source, mut servers: impl Iterator<Item = &'a url::Url>) -> bool {
    let Source::Url(url) = cover else { return false };
    url::Url::parse(url).is_ok_and(|url| servers.any(|own| own.host() == url.host()))
}

fn slide(
    cx: &Context<PlayerCard>,
    order: impl Fn(f32) -> Order + 'static,
) -> impl Fn(f32, &mut Window, &mut App) + 'static {
    let this = cx.weak_entity();
    move |to, _, cx| {
        let _ = this.update(cx, |this, cx| this.order(order(to), cx));
    }
}

/// `3:07`, `1:02:09`.
fn mark(time: Duration) -> String {
    let seconds = time.min(MAX_LENGTH).as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours == 0 { format!("{minutes}:{seconds:02}") } else { format!("{hours}:{minutes:02}:{seconds:02}") }
}

fn picture(cover: Option<Source>, side: f32, cx: &App) -> AnyElement {
    let radius = cx.ui().radius(side * 0.2);
    let nothing = || {
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(side))
            .rounded(radius)
            .bg(color(ColorRole::SECONDARY_CONTAINER))
            .text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
            .child(icon(Glyph::Audio, px(side * 0.6)))
    };
    match cover {
        Some(cover) => Picture::square("cover", cover, side)
            .radius(radius)
            .placeholder(nothing())
            .failed(nothing())
            .into_any_element(),
        None => nothing().into_any_element(),
    }
}

impl Render for PlayerCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(playing) = self.players.current().cloned() else { return div() };
        let m = *cx.ui().metrics();
        let folded = self.folded;
        if let Some(line) = playing.line.filter(|_| !folded) {
            self.beat(&line, cx);
        }
        // Some players only tell that they play.
        let title = if playing.title.is_empty() { playing.player.clone() } else { playing.title.clone() };
        let artist = Some(playing.artist.clone()).filter(|a| !a.is_empty());
        let detail = artist.clone().map_or_else(|| playing.player.clone(), |a| format!("{a} · {}", playing.player));
        let second = artist.clone().unwrap_or_else(|| playing.player.clone());
        // As for our own name, just below.
        let two_lines = m.avatar_list >= 24.0 && !folded;
        let side = if two_lines { (m.avatar_list + m.gap).round() } else { m.touch_target.min(28.0) };
        let first = match &artist {
            Some(artist) if !two_lines => format!("{title} · {artist}"),
            _ => title.clone(),
        };
        let text = div()
            .id("what")
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .tooltip(tip_with(title, Some(detail.into())))
            .child(div().truncate().type_scale(Type::Label).line_height(relative(1.25)).child(first))
            .when(two_lines, |d| {
                d.child(
                    div()
                        .truncate()
                        .type_scale(Type::Small)
                        .line_height(relative(1.25))
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(second),
                )
            });
        let (glyph, label) = if folded { (Glyph::ChevronUp, t::UNFOLD) } else { (Glyph::ChevronDown, t::FOLD) };
        let fold = IconBtn::new("fold", glyph, cx.t(label))
            .size(m.touch_target.min(28.0))
            .icon_size(m.icon_small)
            .on_click(cx.listener(move |this, _, _, cx| this.fold(!folded, cx)));
        let head = div()
            .flex()
            .items_center()
            .w_full()
            .gap(px(m.gap))
            .child(picture(playing.cover.clone(), side, cx))
            .child(text)
            .when(folded, |d| d.child(self.toggle(&playing, cx)))
            .child(fold);
        let card = div()
            .id("player")
            .role(Role::Group)
            .aria_label(cx.t(t::PLAYING))
            .flex()
            .flex_col()
            .w_full()
            .gap(px(m.gap * 0.5))
            .p(px(m.gap * 0.75))
            .rounded(cx.ui().radius(12.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
            .child(head)
            .when(!folded, |d| {
                d.children(playing.line.map(|line| self.progress(line, playing.can.seek, cx)))
                    .child(self.controls(&playing, &m, cx))
            });
        div().flex_none().w_full().px(px(m.gap)).pt(px(m.gap)).bg(color(ColorRole::SURFACE_CONTAINER_LOW)).child(card)
    }
}

#[cfg(test)]
#[path = "card_tests.rs"]
mod tests;
