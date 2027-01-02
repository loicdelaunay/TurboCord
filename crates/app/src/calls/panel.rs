//! "Voice connected", above our name: where we talk, for how long, and the way out. It is there
//! whatever the window shows, as long as the call lasts.

use super::{code, mini, own_trouble, video};
use crate::{
    bridge::follow,
    format,
    i18n::{Lang, Text, Translate, calls as t, live, notes as nt, video as video_text},
    notes,
    popups::soundboard,
    shared::AppExt,
    shell,
};
use gpui_kit::{prelude::*, *};
use std::time::Duration;
use turbocord_core::{
    Change, Key, Location, State,
    client::voice::Route,
    clock,
    state::{CallStatus, NoSoundboard},
};
use turbocord_ui::{
    UiExt,
    base::{IconBtn, Tone, tip},
    icons::{Glyph, icon},
    theme::{ColorRole, Type, TypeExt, color, danger, tint},
};

/// Everything that is drawn: who talks is not in it.
#[derive(Clone, PartialEq)]
struct Shown {
    channel: Key,
    status: CallStatus,
    /// The channel and its guild, or the conversation.
    place: SharedString,
    private: bool,
    /// The server, when there are several.
    origin: Option<SharedString>,
    encrypted: Option<bool>,
    since: Option<u64>,
    trouble: Option<SharedString>,
    /// What we share, and whether our camera is on.
    sharing: Option<SharedString>,
    camera: bool,
    /// Whether we may show anything here.
    shows: bool,
    /// Whether there is a soundboard here.
    sounds: bool,
}

fn shown(state: &State, lang: Lang) -> Option<Shown> {
    let call = state.call.as_ref()?;
    let channel = state.channel_name(call.channel);
    let place = match call.guild {
        Some(guild) => format!("{channel} / {}", state.guild(guild).map_or("", |g| &g.info.name)),
        None => channel,
    };
    let several = state.instances.len() > 1;
    let origin = state.instance(call.channel.instance).filter(|_| several).map(|i| i.config.name.clone().into());
    Some(Shown {
        channel: call.channel,
        status: call.status,
        place: place.into(),
        private: call.guild.is_none(),
        origin,
        encrypted: call.encrypted,
        since: call.since.filter(|_| state.settings.features.call_timer),
        trouble: own_trouble(state, lang).or_else(|| video::trouble(state, lang)),
        sharing: video::sharing(state, lang),
        camera: state.videos.camera.is_some(),
        shows: state.sharing_refused().is_none(),
        sounds: state.soundboard_refused() != Some(NoSoundboard::Absent),
    })
}

/// How a status is said, and its colour.
pub fn status(status: CallStatus) -> (Text, ColorRole) {
    match status {
        CallStatus::Joining => (t::JOINING, ColorRole::WARNING),
        CallStatus::Connected => (t::CONNECTED, ColorRole::SUCCESS),
        CallStatus::Reconnecting => (t::RECONNECTING, ColorRole::ERROR),
    }
}

/// How good the connection is, and what is not usual about it.
fn connection(cx: &App) -> String {
    let status = cx.core().read(|s| s.call.as_ref().map(|call| call.status));
    let network = cx.core().call_measures().network.unwrap_or_default();
    let mut said = match (status, network.latency) {
        (Some(CallStatus::Connected), Some(latency)) => t::round_trip(cx.lang(), latency.as_millis().max(1)),
        (status, _) => cx.t(self::status(status.unwrap_or(CallStatus::Joining)).0).to_string(),
    };
    if network.route == Some(Route::Tunnel) {
        said.push('\n');
        said.push_str(&cx.t(t::TUNNEL));
    }
    said
}

pub struct CallPanel {
    shown: Option<Shown>,
    timer: Entity<Timer>,
    _notes: Option<Subscription>,
    _follow: Subscription,
}

impl CallPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |this: &mut Self, batch, cx| {
            let mine = |c: &Change| {
                matches!(
                    c,
                    Change::Call
                        | Change::Settings
                        | Change::Guild(_)
                        | Change::Guilds
                        | Change::Channels(_)
                        | Change::PrivateChannels
                )
            };
            if batch.any(mine) || batch.instances() {
                this.refresh(cx);
            }
        });
        let notes = notes::shared(cx).map(|notes| cx.observe(&notes, |_, _, cx| cx.notify()));
        let mut this = Self { shown: None, timer: cx.new(|cx| Timer::new(window, cx)), _notes: notes, _follow: follow };
        this.refresh(cx);
        this
    }

    /// What the timer counts from.
    #[cfg(test)]
    pub fn counted_from(&self, cx: &App) -> Option<u64> {
        self.timer.read(cx).since
    }

    /// As if the panel was drawn before the call was announced.
    #[cfg(test)]
    pub fn draw_early(&mut self, cx: &mut Context<Self>) {
        self.timer.update(cx, |timer, _| timer.since = None);
        cx.notify();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let shown = cx.core().read(|s| shown(s, cx.lang()));
        // To know whether there is a soundboard: asked once.
        if let Some(shown) = &shown {
            cx.core().load_sounds(shown.channel.instance);
        }
        if shown != self.shown {
            // Kept as it is drawn.
            cx.notify();
        }
    }
}

impl Render for CallPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Again: the language may be another one.
        self.shown = cx.core().read(|s| shown(s, cx.lang()));
        // Drawn before the change was announced, it would never hear of it.
        let since = self.shown.as_ref().and_then(|s| s.since);
        self.timer.update(cx, |timer, cx| timer.set(since, cx));
        let Some(shown) = self.shown.clone() else { return div() };
        let m = *cx.ui().metrics();
        let channel = shown.channel;
        let (label, role) = status(shown.status);
        let side = m.touch_target.min(32.0);
        let lock = shown.encrypted.map(|encrypted| code::button(encrypted, side, m.icon_small, cx));
        let head = div()
            .flex()
            .items_center()
            .w_full()
            .gap(px(m.gap * 0.5))
            .child(
                div()
                    .id("status")
                    // Asked when it is read: it changes all the time.
                    .tooltip(|window, cx| tip(connection(cx))(window, cx))
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(m.gap * 0.75))
                    .text_color(color(role))
                    .child(icon(Glyph::Signal, px(m.icon_small)))
                    .child(div().min_w_0().truncate().type_scale(Type::Label).child(cx.t(label))),
            )
            .children(lock)
            .child(
                div().debug_selector(|| "panel-small".into()).child(
                    IconBtn::new("small", Glyph::OpenNew, cx.t(video_text::SMALL_CALL))
                        .size(side)
                        .icon_size(m.icon_small)
                        .on_click(|_, _, cx| mini::open(None, cx)),
                ),
            )
            .child(
                IconBtn::new("leave", Glyph::CallEnd, cx.t(t::LEAVE))
                    .size(side)
                    .icon_size(m.icon_small)
                    .tone(Tone::Danger)
                    .on_click(|_, _, cx| cx.core().leave_call()),
            );
        let line = |text: SharedString| {
            div().truncate().type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(text)
        };
        let open = cx.t(if shown.private { t::OPEN_CONVERSATION } else { t::OPEN_CHANNEL });
        let place = div()
            .id("place")
            .role(Role::Button)
            .aria_label(open)
            .aria_description(shown.place.clone())
            .tab_index(0)
            .flex()
            .items_center()
            .w_full()
            .gap(px(m.gap))
            .px(px(2.0))
            .rounded(px(4.0))
            .cursor_pointer()
            .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.08)))
            .focus_visible(|s| s.shadow(turbocord_ui::base::focus_ring()))
            .tooltip(tip(shown.place.clone()))
            .child(line(shown.place).flex_1().min_w_0())
            .children(shown.since.map(|_| self.timer.clone()))
            .on_click(move |e, _, cx| shell::navigate::follow_click(Location::Channel(channel), e, cx));
        let trouble = shown.trouble.map(|trouble| {
            div().px(px(2.0)).type_scale(Type::Small).text_color(color(ColorRole::ERROR)).child(trouble)
        });
        // Red and full: it is not to be forgotten.
        let sharing = shown.sharing.clone().map(|what| {
            let (container, content) = danger();
            div()
                .id("sharing")
                .debug_selector(|| "sharing".into())
                .role(Role::Status)
                .flex()
                .items_center()
                .w_full()
                .gap(px(m.gap * 0.75))
                .mt(px(m.gap * 0.5))
                .pl(px(m.gap))
                .pr(px(2.0))
                .py(px(2.0))
                .rounded(cx.ui().radius(8.0))
                .bg(color(container))
                .text_color(color(content))
                .tooltip(tip(what.clone()))
                .child(icon(Glyph::ScreenShare, px(m.icon_small)))
                .child(div().flex_1().min_w_0().truncate().type_scale(Type::Small).child(what))
                .child(
                    IconBtn::new("stop-sharing", Glyph::StopSharing, cx.t(video_text::STOP_SHARING))
                        .size(side)
                        .icon_size(m.icon_small)
                        .tone(Tone::Stop)
                        .on_click(|_, _, cx| cx.core().stop_sharing()),
                )
        });
        let card = div()
            .id("call")
            .debug_selector(|| "call-panel".into())
            .role(Role::Group)
            .aria_label(cx.t(t::CALL))
            .flex()
            .flex_col()
            .w_full()
            .p(px(m.gap * 0.75))
            .rounded(cx.ui().radius(12.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
            .child(head)
            .child(place)
            .children(shown.origin.map(|origin| line(origin).px(px(2.0))))
            .children(sharing)
            .children(noting(shown.channel, cx))
            .children((shown.shows || shown.sounds).then(|| {
                let show = shown.shows.then_some((shown.camera, shown.sharing.is_some()));
                buttons(show, shown.sounds, cx)
            }))
            .children(trouble);
        div().flex_none().w_full().px(px(m.gap)).pt(px(m.gap)).bg(color(ColorRole::SURFACE_CONTAINER_LOW)).child(card)
    }
}

/// That notes are taken, for how long and what they take, and the way to stop.
fn noting(channel: Key, cx: &App) -> Option<impl IntoElement + use<>> {
    let m = *cx.ui().metrics();
    let (count, began, size) = notes::summary(channel, cx)?;
    let lang = cx.lang();
    let what = if count > 1 { nt::going(lang, count).into() } else { cx.t(nt::ONE_GOING) };
    let minutes = clock::now_ms().saturating_sub(began) / 60_000;
    let size = if size > 0 { format!(" · {}", format::bytes(lang, size)) } else { String::new() };
    let said = SharedString::from(format!("{what} · {minutes} min{size}"));
    let side = m.touch_target.min(32.0);
    let stop = IconBtn::new("stop-notes", Glyph::Close, cx.t(nt::STOP)).size(side).icon_size(m.icon_small);
    let read = div()
        .id("read-notes")
        .flex_1()
        .min_w_0()
        .truncate()
        .type_scale(Type::Small)
        .cursor_pointer()
        .hover(|s| s.underline())
        .tooltip(tip(said.clone()))
        .child(said)
        .on_click(|_, window, cx| notes::open(None, window, cx));
    let line = div()
        .debug_selector(|| "noting".into())
        .flex()
        .items_center()
        .w_full()
        .gap(px(m.gap * 0.75))
        .mt(px(m.gap * 0.5))
        .pl(px(m.gap))
        .pr(px(2.0))
        .rounded(cx.ui().radius(8.0))
        .bg(color(ColorRole::PRIMARY_CONTAINER))
        .text_color(color(ColorRole::ON_PRIMARY_CONTAINER))
        .child(icon(Glyph::Note, px(m.icon_small)))
        .child(read)
        .child(stop.on_click(move |_, _, cx| notes::stop_in(channel, cx)));
    Some(line)
}

/// Showing our camera, and our screen: the whole width, for them to be found at once. Then the sounds,
/// in a few pixels when they are not alone.
fn buttons(show: Option<(bool, bool)>, sounds: bool, cx: &App) -> Div {
    let m = *cx.ui().metrics();
    let one = |id: &'static str, glyph, label, short, on: bool, run: fn(&mut App)| {
        let (container, content) = if on {
            (ColorRole::SUCCESS, ColorRole::ON_SUCCESS)
        } else {
            (ColorRole::SECONDARY_CONTAINER, ColorRole::ON_SECONDARY_CONTAINER)
        };
        div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Button)
            .aria_label(cx.t(label))
            .aria_toggled(on.into())
            .tab_index(0)
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .justify_center()
            .gap(px(m.gap * 0.5))
            .h(px(m.touch_target.min(32.0)))
            .px(px(m.gap * 0.75))
            .rounded(cx.ui().radius(if on { 8.0 } else { 16.0 }))
            .bg(color(container))
            .text_color(color(content))
            .type_scale(Type::Small)
            .cursor_pointer()
            .hover(|s| s.opacity(0.88))
            .focus_visible(|s| s.shadow(turbocord_ui::base::focus_ring()))
            .tooltip(tip(cx.t(label)))
            .child(icon(glyph, px(m.icon_small)))
            .child(div().min_w_0().truncate().child(cx.t(short)))
            .on_click(move |_, _, cx| run(cx))
    };
    let board = sounds.then(|| {
        div().debug_selector(|| "panel-soundboard".into()).child(
            IconBtn::new("panel-soundboard", Glyph::Soundboard, cx.t(live::SOUNDBOARD))
                .size(m.touch_target.min(32.0))
                .icon_size(m.icon_small)
                .tone(Tone::Tonal)
                .on_click(|e, window, cx| soundboard::open(e.position(), window, cx)),
        )
    });
    let shown = show.map(|(camera, sharing)| {
        let (eye, eye_label) = match camera {
            true => (Glyph::Camcorder, video_text::CAMERA_OFF),
            false => (Glyph::CamcorderOff, video_text::CAMERA_ON),
        };
        let label = if sharing { video_text::CHANGE_SOURCE } else { video_text::SHARE };
        [
            one("panel-camera", eye, eye_label, video_text::CAMERA_SHORT, camera, video::toggle_camera),
            // Stopping is right above: this one shares something else.
            one("panel-share", Glyph::ScreenShare, label, video_text::SHARE_SHORT, sharing, video::choose),
        ]
    });
    div()
        .flex()
        .w_full()
        .gap(px(m.gap * 0.75))
        .pt(px(m.gap * 0.75))
        .children(shown.into_iter().flatten())
        .children(board)
}

/// How long the call has lasted. Only this is drawn again each second, and only while it is seen.
pub struct Timer {
    /// Unix milliseconds.
    since: Option<u64>,
    /// The window is on screen.
    visible: bool,
    /// The next second.
    beat: Option<Task<()>>,
    _visibility: Subscription,
}

impl Timer {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let visibility = cx.observe_window_visibility(window, |this, visibility, _, cx| {
            this.visible = visibility.is_visible();
            this.beat = None;
            cx.notify();
        });
        Self { since: None, visible: window.is_visible(), beat: None, _visibility: visibility }
    }

    fn set(&mut self, since: Option<u64>, cx: &mut Context<Self>) {
        if self.since != since {
            (self.since, self.beat) = (since, None);
            cx.notify();
        }
    }

    /// Only called as it is drawn: one that nobody sees wakes up once at most.
    fn beat(&mut self, lasted: Duration, cx: &mut Context<Self>) {
        if self.beat.is_some() || !self.visible {
            return;
        }
        let wait = Duration::from_secs(lasted.as_secs() + 1) - lasted;
        self.beat = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                this.beat = None;
                cx.notify();
            });
        }));
    }
}

impl Render for Timer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(since) = self.since else { return div() };
        // The clock of the computer may have been set back meanwhile.
        let lasted = Duration::from_millis(clock::now_ms().saturating_sub(since));
        self.beat(lasted, cx);
        div()
            .flex_none()
            .type_scale(Type::Small)
            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
            .child(format::elapsed(lasted))
    }
}

#[cfg(test)]
mod tests {
    // Not the one of GPUI, which its own attribute would find.
    use super::*;
    use crate::testing;
    use core::prelude::v1::test;

    #[gpui_kit::test]
    fn the_timer_only_beats_while_it_is_seen(cx: &mut TestAppContext) {
        let cx = testing::window(cx);
        let timer = cx.update(|window, cx| cx.new(|cx| Timer::new(window, cx)));
        let beats = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| timer.update(cx, |timer, cx| _ = timer.render(window, cx)));
            timer.read_with(cx, |timer, _| timer.beat.is_some())
        };
        timer.update(cx, |timer, _| timer.visible = true);
        assert!(!beats(cx), "no call, or the setting is off");
        timer.update(cx, |timer, cx| timer.set(Some(clock::now_ms()), cx));
        assert!(beats(cx));
        timer.update(cx, |timer, _| (timer.visible, timer.beat) = (false, None));
        assert!(!beats(cx), "hidden");
        timer.update(cx, |timer, _| timer.visible = true);
        assert!(beats(cx));
        timer.update(cx, |timer, cx| timer.set(None, cx));
        assert!(!beats(cx), "over");
    }
}
