//! The screen that someone shares, on the page of a call: an offer to watch it, then its pictures
//! with what one can do about them. Ours too, to see what the others see.

use super::{cinema, codec, mini, person, show::Screen, video};
use crate::{
    i18n::{Lang, Translate, calls, features, video as t},
    images, overlay,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{
    Key, PersonSound, Snowflake, State,
    audio::MAX_VOLUME,
    state::{VideoEnd, VideoId, VideoStatus},
};
use turbocord_ui::{
    UiExt,
    avatar::Avatar,
    base::IconBtn,
    channels::{live_tag, over_picture},
    controls::{Emphasis, ThinSlider, button},
    icons::{Glyph, icon},
    media::Source,
    overlay::MenuEntry,
    theme::{ColorRole, Type, TypeExt, color},
    video::corners,
};

/// How far a stream is.
#[derive(Clone, PartialEq, Debug)]
enum Phase {
    /// Not watched, and whether we could.
    Offered(bool),
    /// Watched, or ours: with what is awaited before its pictures.
    Shown(Option<SharedString>),
    /// It cannot be shown here, and whether a codec would help.
    Failed(SharedString, bool),
}

/// Everything that is drawn besides the pictures.
#[derive(Clone, PartialEq)]
struct Shown {
    name: SharedString,
    avatar: Option<Source>,
    phase: Phase,
    ours: bool,
    /// What we are sharing, or who watches: a line under the name.
    detail: Option<SharedString>,
    viewers: usize,
    volume: f32,
}

pub struct StreamView {
    channel: Key,
    place: Key,
    user: Snowflake,
    size: Size<Pixels>,
    shown: Option<Shown>,
    screen: Option<Entity<Screen>>,
    focus: FocusHandle,
}

/// Those who share their screen in a channel, as the server says, and ourselves at once.
pub fn everybody(state: &State, channel: Key) -> Vec<Snowflake> {
    let here = state.call.as_ref().is_some_and(|call| call.channel == channel);
    let me = state.instance(channel.instance).map(|i| i.me.id);
    let ours = me.filter(|_| here && state.videos.screen.as_ref().is_some_and(|sent| !sent.formats.is_empty()));
    let there = state.voice_states(channel);
    let mut there: Vec<_> = there
        .iter()
        .filter(|v| v.self_stream && !(here && Some(v.user_id) == me))
        .map(|v| v.user_id)
        .chain(ours)
        .collect();
    there.sort();
    there
}

/// Whether we watch the screen of someone.
pub fn is_watched(state: &State, person: Key) -> bool {
    state.videos.watched.contains_key(&person)
}

pub fn viewers(n: usize, lang: Lang) -> SharedString {
    match n {
        1 => t::ONE_VIEWER.get(lang).into(),
        n => t::viewers(lang, n).into(),
    }
}

fn shown(state: &State, channel: Key, place: Key, user: Snowflake, lang: Lang) -> Option<Shown> {
    let instance = state.instance(channel.instance)?;
    let person = channel.with(user);
    let known = state.user(person);
    let ours = instance.me.id == user && state.videos.screen.is_some();
    let waiting = |status: VideoStatus| match status {
        VideoStatus::Starting => Some(t::CONNECTING.get(lang).into()),
        VideoStatus::Reconnecting => Some(t::RECONNECTING.get(lang).into()),
        VideoStatus::Live => None,
    };
    let (phase, viewers) = if let Some(sent) = state.videos.screen.as_ref().filter(|_| ours) {
        (Phase::Shown(waiting(sent.status)), sent.viewers.len())
    } else if let Some(watched) = state.videos.watched.get(&person) {
        let failed = state.videos.failed.get(&VideoId { person, screen: true }).cloned().map(VideoEnd::from);
        let phase = match failed {
            Some(why) => Phase::Failed(video::end(&why, lang).into(), why.wants_codec()),
            None if watched.paused => Phase::Shown(Some(t::PAUSED.get(lang).into())),
            None => Phase::Shown(waiting(watched.status)),
        };
        (phase, watched.viewers.len())
    } else {
        (Phase::Offered(state.watching_refused(person).is_none()), 0)
    };
    let detail = if ours { video::sharing(state, lang) } else { None };
    Some(Shown {
        name: known.map_or_else(|| calls::SOMEONE.get(lang).into(), |u| state.display_name(place, u).to_owned().into()),
        avatar: known.and_then(|u| images::member_avatar(instance, state.guild_of(channel).map(|g| g.id), u, 80.0)),
        phase,
        ours,
        detail,
        viewers,
        volume: state.settings.voice.heard(person).stream,
    })
}

/// Sets how loud the screen of someone is, from 0 to 1 of the slider.
fn set_volume(person: Key, to: f32, cx: &App) {
    // Around what it is, the pointer cannot be that precise.
    let stream = if (to * MAX_VOLUME - 1.0).abs() < 0.04 { 1.0 } else { (to * MAX_VOLUME * 100.0).round() / 100.0 };
    let now = cx.core().read(|s| s.settings.voice.heard(person));
    if now.stream != stream {
        cx.core().hear_person(PersonSound { stream, ..now });
    }
}

/// The slider of a menu for the same.
pub fn volume_entry(person: Key, cx: &App) -> MenuEntry {
    let volume = cx.core().read(|s| s.settings.voice.heard(person).stream);
    let percent = features::percent(cx.lang(), (volume * 100.0).round());
    let at = (volume / MAX_VOLUME, 1.0 / MAX_VOLUME, 0.025);
    let set = move |to: f32, _: &mut Window, cx: &mut App| set_volume(person, to, cx);
    MenuEntry::slider(cx.t(t::STREAM_VOLUME), at, percent, cx.t(calls::RESET_VOLUME), set).icon(Glyph::Voice)
}

/// The volume of a stream, over its pictures.
pub fn volume_slider(person: Key, width: f32, cx: &App) -> impl IntoElement + use<> {
    let volume = cx.core().read(|s| s.settings.voice.heard(person).stream);
    let percent = features::percent(cx.lang(), (volume * 100.0).round());
    let glyph = if volume > 0.0 { Glyph::Voice } else { Glyph::VolumeOff };
    let slider = ThinSlider::new("volume", cx.t(t::STREAM_VOLUME), volume / MAX_VOLUME, percent)
        .step(0.025)
        .usual(1.0 / MAX_VOLUME, move |_, cx| set_volume(person, 1.0 / MAX_VOLUME, cx))
        .on_change(move |to, _, cx| set_volume(person, to, cx));
    div().flex().items_center().gap(px(6.0)).child(icon(glyph, px(16.0))).child(div().w(px(width)).child(slider))
}

fn entries(video: VideoId, ours: bool, watched: bool, cx: &App) -> Vec<MenuEntry> {
    let person = video.person;
    let large = MenuEntry::new(cx.t(t::LARGE), move |window, cx| cinema::open(video, window, cx)).icon(Glyph::Expand);
    let small = MenuEntry::new(cx.t(t::SMALL), move |_, cx| mini::open(Some(video), cx)).icon(Glyph::OpenNew);
    if ours {
        return vec![
            large,
            small,
            MenuEntry::new(cx.t(t::CHANGE_SOURCE), |_, cx| video::choose(cx)).icon(Glyph::ScreenShare),
            MenuEntry::new(cx.t(t::STOP_SHARING), |_, cx| cx.core().stop_sharing()).icon(Glyph::StopSharing).danger(),
        ];
    }
    if !watched {
        return vec![
            MenuEntry::new(cx.t(t::WATCH_SCREEN), move |_, cx| video::watch(person, cx)).icon(Glyph::Visibility),
        ];
    }
    vec![
        volume_entry(person, cx),
        large.separated(),
        small,
        MenuEntry::new(cx.t(t::LEAVE_STREAM), move |_, cx| cx.core().stop_watching(person)).icon(Glyph::Close),
    ]
}

impl StreamView {
    pub fn new(channel: Key, user: Snowflake, size: Size<Pixels>, cx: &mut Context<Self>) -> Self {
        let place = cx.core().read(|s| person::place(s, channel));
        let mut this = Self { channel, place, user, size, shown: None, screen: None, focus: cx.focus_handle() };
        this.refresh(cx);
        this
    }

    /// Whether there are pictures to see.
    #[cfg(test)]
    pub fn is_there(&self, cx: &App) -> bool {
        self.screen.as_ref().is_some_and(|screen| screen.read(cx).is_there(cx))
    }

    fn video(&self) -> VideoId {
        VideoId { person: self.channel.with(self.user), screen: true }
    }

    /// Draws again only when something it shows has changed. The pictures draw themselves.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let lang = cx.lang();
        let now = cx.core().read(|s| shown(s, self.channel, self.place, self.user, lang));
        if now == self.shown {
            return;
        }
        let video = matches!(now, Some(Shown { phase: Phase::Shown(_), .. }));
        if video != self.screen.is_some() {
            let id = self.video();
            self.screen = video.then(|| cx.new(|cx| Screen::new(id, false, cx)));
        }
        self.shown = now;
        cx.notify();
    }

    pub fn set_size(&mut self, size: Size<Pixels>, cx: &mut Context<Self>) {
        if self.size != size {
            self.size = size;
            cx.notify();
        }
    }

    /// Whose screen it is, and what there is to do before or instead of its pictures.
    fn card(&self, shown: &Shown, cx: &App) -> AnyElement {
        let m = *cx.ui().metrics();
        let person = self.channel.with(self.user);
        // In a small tile, only what is needed: the name is in the corner, the reason in a bubble.
        let (small, tiny) = (self.size.height < px(150.0 * m.text_scale), self.size.height < px(104.0 * m.text_scale));
        let words = |text: SharedString| {
            let lines = if small { 1 } else { 4 };
            div()
                .id("words")
                .max_w_full()
                .text_center()
                .type_scale(Type::Small)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .line_clamp(lines)
                .tooltip(turbocord_ui::base::tip(text.clone()))
                .child(text)
        };
        let act = |id: &'static str, label, run: fn(Key, &mut App)| {
            button(id, cx.t(label), Emphasis::Filled, cx).on_click(move |_, _, cx| run(person, cx))
        };
        let content = div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .size_full()
            .p(px(m.gap))
            .gap(px(m.gap))
            .text_color(color(ColorRole::ON_SURFACE));
        let avatar = (!small)
            .then(|| Avatar::new("avatar", shown.name.clone(), m.avatar_list * 1.4).image(shown.avatar.clone()));
        let title = div().max_w_full().truncate().type_scale(Type::Label);
        let title = title.child(t::screen_of(cx.lang(), &shown.name));
        match &shown.phase {
            Phase::Offered(possible) => {
                content.children(avatar).children((!tiny).then_some(title)).children(possible.then(|| {
                    let user = self.user;
                    let place = div().debug_selector(move || format!("watch-{user}"));
                    place.child(act("watch", t::WATCH, video::watch))
                }))
            }
            Phase::Failed(why, codec) => {
                content.children(avatar).children((!tiny).then(|| words(why.clone()))).child(if *codec {
                    act("codec", t::DOWNLOAD, |_, cx| codec::offer(|_| (), cx))
                } else {
                    // Another view asks for the pictures again.
                    act("again", t::TRY_AGAIN, |person, cx| {
                        cx.core().stop_watching(person);
                        video::watch(person, cx);
                    })
                })
            }
            Phase::Shown(why) => {
                let why = why.clone().unwrap_or_else(|| cx.t(t::CONNECTING));
                content.child(icon(Glyph::Screen, px(m.icon * 1.4))).child(words(why))
            }
        }
        .into_any_element()
    }

    /// Over the pictures, at the bottom: while the pointer or the keyboard is there.
    fn controls(&self, shown: &Shown, cx: &App) -> Div {
        let m = *cx.ui().metrics();
        let video = self.video();
        let person = video.person;
        let side = m.touch_target.min(34.0);
        // Its own colours: what is below may be anything.
        let round = |id: &'static str, glyph, label| IconBtn::new(id, glyph, cx.t(label)).size(side).icon_size(m.icon);
        let slider = !shown.ours && self.size.width > px(300.0);
        div()
            .flex()
            .items_center()
            .gap(px(m.gap * 0.5))
            .children(slider.then(|| volume_slider(person, 84.0, cx)))
            .child(
                round("large", Glyph::Expand, t::LARGE).on_click(move |_, window, cx| cinema::open(video, window, cx)),
            )
            .child(round("small", Glyph::OpenNew, t::SMALL).on_click(move |_, _, cx| mini::open(Some(video), cx)))
            .child(if shown.ours {
                round("stop", Glyph::StopSharing, t::STOP_SHARING).on_click(|_, _, cx| cx.core().stop_sharing())
            } else {
                round("leave", Glyph::Close, t::LEAVE_STREAM).on_click(move |_, _, cx| cx.core().stop_watching(person))
            })
    }
}

impl Render for StreamView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let (video, user) = (self.video(), self.user);
        let radius = cx.ui().radius(12.0);
        let Some(shown) = self.shown.clone() else { return div().into_any_element() };
        let there = self.screen.as_ref().is_some_and(|screen| screen.read(cx).is_there(cx));
        let watched = matches!(shown.phase, Phase::Shown(_));
        let pictures = self.screen.clone().map(|screen| div().absolute().inset_0().child(screen));
        // Until the first picture, and again when it is cut: what was there stays behind.
        let waiting = !there || matches!(shown.phase, Phase::Shown(Some(_)) | Phase::Failed(..) | Phase::Offered(_));
        let card = waiting.then(|| {
            let veil = if there { black().opacity(0.6) } else { color(ColorRole::SURFACE_CONTAINER_HIGH).into() };
            let card = div().absolute().inset_0().bg(veil).child(self.card(&shown, cx));
            if there { card.text_color(white()) } else { card }
        });
        let count = (watched && (shown.viewers > 0 || shown.ours)).then(|| {
            let label = match shown.viewers {
                0 => cx.t(t::NO_VIEWER),
                n => viewers(n, cx.lang()),
            };
            div()
                .id("viewers")
                .flex()
                .items_center()
                .gap(px(3.0))
                .tooltip(turbocord_ui::base::tip(label))
                .child(icon(Glyph::Visibility, px(14.0)))
                .child(shown.viewers.to_string())
        });
        let title =
            if shown.ours { shown.detail.clone().unwrap_or_else(|| cx.t(t::SHARING)) } else { shown.name.clone() };
        let head = div().absolute().top(px(m.gap * 0.75)).left(px(m.gap * 0.75)).right(px(m.gap * 0.75)).flex().child(
            over_picture()
                .flex()
                .items_center()
                .min_w_0()
                .gap(px(m.gap * 0.75))
                .px(px(m.gap * 0.75))
                .py(px(2.0))
                .rounded(cx.ui().radius(8.0))
                .type_scale(Type::Small)
                .child(live_tag(cx.t(t::LIVE)))
                // Elsewhere, the middle of the tile says it.
                .children(watched.then(|| div().min_w_0().truncate().child(title)))
                .children(count),
        );
        let focused = self.focus.contains_focused(window, cx);
        let controls = watched.then(|| {
            let bar = over_picture().rounded(cx.ui().radius(20.0)).px(px(m.gap)).py(px(2.0));
            let bar = bar.child(self.controls(&shown, cx));
            let place = div().absolute().bottom(px(m.gap * 0.75)).left_0().right_0().flex().justify_center();
            let place = place.child(bar);
            if focused { place } else { place.invisible().group_hover("stream", |s| s.visible()) }
        });
        let ours = shown.ours;
        let whole = div()
            .id("stream")
            .debug_selector(move || format!("stream-{user}"))
            .group("stream")
            .role(Role::Group)
            .aria_label(t::screen_of(cx.lang(), &shown.name))
            .track_focus(&self.focus)
            .relative()
            .flex_none()
            .w(self.size.width)
            .h(self.size.height)
            .overflow_hidden()
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
            .text_color(color(ColorRole::ON_SURFACE))
            .children(pictures)
            .children(card)
            .child(corners(radius, person::ground(self.channel, self.place)))
            .child(head)
            .children(controls)
            .on_mouse_down(MouseButton::Right, move |e, window, cx| {
                cx.stop_propagation();
                overlay::menu(e.position, window, cx, move |_, cx| entries(video, ours, watched, cx));
            })
            .on_click(move |e: &ClickEvent, window, cx| {
                if watched && e.click_count() == 2 {
                    cinema::open(video, window, cx);
                }
            });
        whole.into_any_element()
    }
}
