//! The page of a voice channel, or what is above a conversation where there is a call: who is there,
//! and our own controls once we are too.

use super::{
    Look, PersonView, code, join, key_to_hold, obstacle, panel, person, stage as stages, status,
    stream::{self, StreamView},
    toggle_microphone, toggle_sound, video,
};
use crate::{
    bridge::{Batch, follow},
    i18n::{Translate, calls as t, live, notes as nt, video as video_text},
    notes,
    popups::soundboard,
    shared::{AppExt, act},
};
use gpui_kit::{prelude::*, *};
use std::collections::HashMap;
use turbocord_core::{
    Change, Key, Snowflake,
    state::{CallStatus, NoSoundboard, Part, Stage as Speakers},
};
use turbocord_ui::{
    Metrics, UiExt,
    base::{IconBtn, Tone},
    controls::{Emphasis, button},
    icons::Glyph,
    page::EmptyState,
    theme::{ColorRole, Type, TypeExt, color},
};

pub struct VoicePage {
    channel: Key,
    /// Where the people are named: the guild, or the conversation.
    place: Key,
    /// In their order on the page.
    people: Vec<Snowflake>,
    views: HashMap<Snowflake, Entity<PersonView>>,
    /// Those who share their screen, and among them those whom we watch.
    streams: Vec<Snowflake>,
    watched: Vec<Snowflake>,
    screens: HashMap<Snowflake, Entity<StreamView>>,
    controls: Controls,
    /// What is left to the people, once measured.
    room: Size<Pixels>,
    _follow: Subscription,
}

/// What the page draws besides people.
#[derive(Clone, PartialEq, Default)]
struct Controls {
    /// `None` when our call is not here.
    status: Option<CallStatus>,
    encrypted: Option<bool>,
    muted: bool,
    deafened: bool,
    /// What to hold to be heard.
    key: Option<SharedString>,
    /// Why it cannot be joined.
    obstacle: Option<SharedString>,
    /// Alone in a private call, without anybody being called.
    alone: bool,
    /// What the others see of us.
    camera: bool,
    sharing: bool,
    /// Whether we may show anything here.
    shows: bool,
    /// Whether there is a soundboard here, usable or not.
    sounds: bool,
    /// Who does what, on a stage.
    stage: Option<Speakers>,
    /// What the channel says of itself, and whether we may change it.
    words: (Option<String>, bool),
}

/// How people share a page.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Arrangement {
    /// That many beside one another.
    Tiles(usize, Size<Pixels>),
    /// Without room for tiles, that many lines beside one another.
    Lines(usize),
}

/// The largest tiles that all fit, or lines. In a narrow pane they are nearly square. Tiles that would
/// be too small give way to lines, which scroll when they are many.
fn arrange(people: usize, room: Size<Pixels>, m: &Metrics) -> Arrangement {
    // Tiles are there to recognise people: larger ones would only be empty.
    arrange_up_to(440.0, people, room, m)
}

fn arrange_up_to(largest: f32, people: usize, room: Size<Pixels>, m: &Metrics) -> Arrangement {
    const SHAPES: [f32; 2] = [16.0 / 10.0, 1.1];
    let (width, height) = (f32::from(room.width), f32::from(room.height));
    // The picture, the name, and what may be wrong.
    let least = (m.avatar_list * 2.2 + 52.0 * m.text_scale).max(88.0);
    for shape in SHAPES {
        let mut best = (0.0, 1);
        for columns in 1..=people.clamp(1, 12) {
            let rows = people.div_ceil(columns).max(1);
            let wide = (width - m.gap * (columns - 1) as f32) / columns as f32;
            let high = (height - m.gap * (rows - 1) as f32) / rows as f32;
            let side = wide.min(high * shape).min(largest);
            if side > best.0 {
                best = (side, columns);
            }
        }
        let (side, columns) = best;
        if side / shape >= least {
            return Arrangement::Tiles(columns, size(px(side.floor()), px((side / shape).floor())));
        }
    }
    let line = m.sidebar_width * 0.9;
    Arrangement::Lines((((width + m.gap) / (line + m.gap)) as usize).clamp(1, people.max(1)))
}

/// How screens being watched share the page with everything else.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Stage {
    columns: usize,
    screen: Size<Pixels>,
    /// Of the others, below: in one line, or in that many columns where a narrow page has the
    /// height. `None` without room for them.
    others: Option<(Size<Pixels>, Option<usize>)>,
}

/// The screens as large as possible, in the shape that most of them have, and the others below when
/// that leaves enough.
fn stage(screens: usize, others: usize, room: Size<Pixels>, m: &Metrics) -> Stage {
    const SHAPE: f32 = 16.0 / 9.0;
    let (width, height) = (f32::from(room.width), f32::from(room.height));
    let tile = (height * 0.2).clamp(74.0 * m.text_scale.max(1.0), 132.0);
    let strip = (others > 0 && height - tile - m.gap >= tile * 1.6).then(|| size(px((tile * 1.6).floor()), px(tile)));
    let height = strip.map_or(height, |strip| height - f32::from(strip.height) - m.gap);
    let mut best = (0.0, 1);
    for columns in 1..=screens.max(1) {
        let rows = screens.max(1).div_ceil(columns);
        let wide = (width - m.gap * (columns - 1) as f32) / columns as f32;
        let high = (height - m.gap * (rows - 1) as f32) / rows as f32;
        let side = wide.min(high * SHAPE);
        if side > best.0 {
            best = (side, columns);
        }
    }
    let (side, columns) = best;
    let screen = size(px(side.floor()), px((side / SHAPE).floor()));
    let rows = screens.max(1).div_ceil(columns) as f32;
    let left = f32::from(room.height) - (f32::from(screen.height) + m.gap) * rows;
    let below = strip.map(|strip| match arrange(others, size(room.width, px(left)), m) {
        Arrangement::Tiles(columns, tile) if tile.height > strip.height => (tile, Some(columns)),
        _ => (strip, None),
    });
    Stage { columns, screen, others: below }
}

impl VoicePage {
    pub fn new(channel: Key, cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, Self::changed);
        let mut this = Self {
            channel,
            place: channel,
            people: Vec::new(),
            views: HashMap::new(),
            streams: Vec::new(),
            watched: Vec::new(),
            screens: HashMap::new(),
            controls: Controls::default(),
            room: Size::default(),
            _follow: follow,
        };
        this.refresh(cx);
        this
    }

    pub fn channel(&self) -> Key {
        self.channel
    }

    /// Whether a screen is being watched here, which takes more room than people do.
    pub fn is_watching(&self) -> bool {
        !self.watched.is_empty()
    }

    #[cfg(test)]
    pub fn screen_of(&self, user: Snowflake) -> Option<&Entity<StreamView>> {
        self.screens.get(&user)
    }

    #[cfg(test)]
    pub fn person_views(&self) -> impl Iterator<Item = (Snowflake, &Entity<PersonView>)> {
        self.views.iter().map(|(user, view)| (*user, view))
    }

    fn changed(&mut self, batch: &Batch, cx: &mut Context<Self>) {
        let mine = |c: &Change| match c {
            Change::Call | Change::Settings | Change::Relationships => true,
            Change::Channels(guild) | Change::Guild(guild) => *guild == self.place,
            Change::PrivateChannels => self.place == self.channel,
            _ => false,
        };
        if batch.any(mine) || batch.instances() {
            self.refresh(cx);
        }
    }

    /// The page is only drawn again for what is around the people. They look after themselves.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let (channel, obstacle, lang) = (self.channel, obstacle(self.channel, cx), cx.lang());
        let (place, people, controls, streams, watched) = cx.core().read(|s| {
            let call = s.call.as_ref().filter(|call| call.channel == channel);
            let controls = Controls {
                status: call.map(|call| call.status),
                encrypted: call.and_then(|call| call.encrypted),
                muted: s.saved.muted || s.saved.deafened,
                deafened: s.saved.deafened,
                key: key_to_hold(s, lang).and_then(Result::ok).map(|key| t::hold(lang, key).into()),
                obstacle: obstacle.filter(|_| call.is_none()),
                alone: call.is_some_and(|c| c.status == CallStatus::Connected && c.people.is_empty())
                    && s.private_call(channel).is_some_and(|c| c.people.len() <= 1 && c.ringing.is_empty()),
                camera: call.is_some() && s.videos.camera.is_some(),
                sharing: call.is_some() && s.videos.screen.is_some(),
                shows: call.is_some() && s.sharing_refused().is_none(),
                sounds: call.is_some() && s.soundboard_refused() != Some(NoSoundboard::Absent),
                stage: s.stage(channel),
                words: (status::words(s, channel), s.may_set_status(channel)),
            };
            // The audience is apart: a stage is about who speaks.
            let people = match &controls.stage {
                Some(stage) => stage.speakers.clone(),
                None => person::everybody(s, channel),
            };
            let streams = stream::everybody(s, channel);
            let watched =
                streams.iter().copied().filter(|user| call.is_some() && stream::is_watched(s, channel.with(*user)));
            let watched: Vec<_> = watched.collect();
            (person::place(s, channel), people, controls, streams, watched)
        });
        for view in self.views.values() {
            view.update(cx, |view, cx| view.refresh(cx));
        }
        self.screens.retain(|user, _| streams.contains(user));
        for view in self.screens.values() {
            view.update(cx, |view, cx| view.refresh(cx));
        }
        if (place, &people, &controls) != (self.place, &self.people, &self.controls)
            || (&streams, &watched) != (&self.streams, &self.watched)
        {
            self.views.retain(|user, _| people.contains(user));
            (self.place, self.people, self.controls) = (place, people, controls);
            (self.streams, self.watched) = (streams, watched);
            cx.notify();
        }
    }

    /// Tells how much room there is, for the next drawing if it changed.
    fn measured(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let (this, known) = (cx.weak_entity(), self.room);
        let measure = move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
            if bounds.size != known {
                window.defer(cx, move |_, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.room = bounds.size;
                        cx.notify();
                    });
                });
            }
        };
        canvas(measure, |_, (), _, _| ()).absolute().size_full()
    }

    fn person(&mut self, user: Snowflake, look: Look, cx: &mut Context<Self>) -> AnyElement {
        let (channel, place) = (self.channel, self.place);
        let view =
            self.views.entry(user).or_insert_with(|| cx.new(|cx| PersonView::new(channel, place, user, look, cx)));
        let view = view.clone();
        view.update(cx, |view, cx| view.set_look(look, cx));
        PersonView::cached(&view, cx).into_any_element()
    }

    fn screen(&mut self, user: Snowflake, size: Size<Pixels>, cx: &mut Context<Self>) -> AnyElement {
        let channel = self.channel;
        let view = self.screens.entry(user).or_insert_with(|| cx.new(|cx| StreamView::new(channel, user, size, cx)));
        let view = view.clone();
        view.update(cx, |view, cx| view.set_size(size, cx));
        view.into_any_element()
    }

    /// What we watch in front, and everybody else below.
    fn stage(&mut self, m: &Metrics, cx: &mut Context<Self>) -> Div {
        let others: Vec<_> = self.streams.iter().copied().filter(|user| !self.watched.contains(user)).collect();
        let Stage { columns, screen, others: tile } =
            stage(self.watched.len(), others.len() + self.people.len(), self.room, m);
        let front: Vec<_> = self.watched.clone().into_iter().map(|user| self.screen(user, screen, cx)).collect();
        let width = screen.width * columns as f32 + px(m.gap * (columns - 1) as f32 + 0.5);
        let below = tile.map(|(tile, columns)| {
            let mut all: Vec<_> = others.into_iter().map(|user| self.screen(user, tile, cx)).collect();
            all.extend(self.people.clone().into_iter().map(|user| self.person(user, Look::Tile(tile), cx)));
            if let Some(columns) = columns {
                let width = tile.width * columns as f32 + px(m.gap * (columns - 1) as f32 + 0.5);
                let all = div().flex().flex_wrap().justify_center().gap(px(m.gap)).w(width).children(all);
                return all.into_any_element();
            }
            // In the middle, or from the left when there are too many.
            let fits = (tile.width + px(m.gap)) * all.len() as f32 <= self.room.width + px(m.gap);
            div()
                .id("others")
                .flex_none()
                .w_full()
                .h(tile.height)
                .overflow_x_scroll()
                .flex()
                .when(fits, |d| d.justify_center())
                .gap(px(m.gap))
                .children(all)
                .into_any_element()
        });
        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .size_full()
            .gap(px(m.gap))
            .child(div().flex().flex_wrap().justify_center().gap(px(m.gap)).w(width).children(front))
            .children(below)
    }

    fn everybody(&mut self, m: &Metrics, cx: &mut Context<Self>) -> Div {
        if !self.watched.is_empty() {
            return self.stage(m, cx);
        }
        let arrangement = arrange(self.people.len() + self.streams.len(), self.room, m);
        let (look, tile) = match arrangement {
            Arrangement::Tiles(_, size) => (Look::Tile(size), size),
            // As high as a line and a button, for what is shared to be reached all the same.
            Arrangement::Lines(columns) => {
                let width = (f32::from(self.room.width) - m.gap * (columns - 1) as f32 - 0.5) / columns as f32;
                (Look::Line(0.0), size(px(width), px(88.0 * m.text_scale.max(1.0))))
            }
        };
        let mut all: Vec<_> = self.streams.clone().into_iter().map(|user| self.screen(user, tile, cx)).collect();
        all.extend(self.people.clone().into_iter().map(|user| self.person(user, look, cx)));
        let list = div().flex().flex_wrap().justify_center().gap(px(m.gap));
        match arrangement {
            Arrangement::Tiles(columns, size) => {
                // Half a pixel more, or rounding would send the last one below.
                let width = size.width * columns as f32 + px(m.gap * (columns - 1) as f32 + 0.5);
                list.w(width).children(all)
            }
            Arrangement::Lines(columns) => {
                let gaps = px(m.gap * (columns - 1) as f32 + 0.5);
                let width = (self.room.width - gaps) / columns as f32;
                list.w_full().justify_start().children(all.into_iter().map(|p| div().flex_none().w(width).child(p)))
            }
        }
    }

    /// Mute, deafen, leave: at the bottom, whatever the room.
    fn bar(&self, status: CallStatus, m: &Metrics, cx: &Context<Self>) -> Div {
        let controls = &self.controls;
        // Nine at most, with what is on both sides: smaller in a narrow pane.
        let most = (f32::from(self.room.width) - m.padding * 2.0) / 9.0 - m.gap;
        let side = (m.touch_target * 1.25).min(most.max(28.0)).round();
        let round = |id, glyph, label, on: bool| {
            let tone = if on { Tone::Danger } else { Tone::Tonal };
            IconBtn::new(id, glyph, cx.t(label)).size(side).tone(tone).toggle(on)
        };
        // Green while the others see something, as the light of a camera.
        let shown = |id, glyph, label, on: bool| {
            let tone = if on { Tone::Go } else { Tone::Tonal };
            IconBtn::new(id, glyph, cx.t(label)).size(side).tone(tone)
        };
        let (mic, mic_label) = if controls.muted { (Glyph::MicOff, t::UNMUTE) } else { (Glyph::Mic, t::MUTE) };
        let (sound, sound_label) =
            if controls.deafened { (Glyph::HeadphonesOff, t::UNDEAFEN) } else { (Glyph::Headphones, t::DEAFEN) };
        let (label, role) = panel::status(status);
        // Once connected, the buttons say it, but not that a key is needed.
        let said = match (status, &controls.key) {
            _ if controls.alone => Some((ColorRole::ON_SURFACE_VARIANT, cx.t(t::ALONE))),
            (CallStatus::Connected, Some(key)) if !controls.muted => Some((ColorRole::ON_SURFACE_VARIANT, key.clone())),
            (CallStatus::Connected, _) => None,
            _ => Some((role, cx.t(label))),
        };
        let said =
            said.map(|(role, said)| div().text_center().type_scale(Type::Label).text_color(color(role)).child(said));
        // On its side of the buttons.
        let words = f32::from(self.room.width) > 420.0 * m.text_scale + side * 4.0;
        let lock = controls.encrypted.map(|encrypted| {
            if words {
                code::chip(encrypted, side, cx).into_any_element()
            } else {
                code::button(encrypted, side, m.icon, cx).into_any_element()
            }
        });
        let channel = self.channel;
        let again = controls.alone.then(|| {
            round("ring", Glyph::Call, t::RING_AGAIN, false)
                .on_click(move |_, _, cx| act(cx, |core| async move { core.ring(channel, None).await }))
        });
        // On both sides, so that the buttons stay in the middle.
        let edge = || div().flex().flex_1().min_w_0().items_center();
        let stage = controls.stage.as_ref();
        // Who is in the audience has no microphone to open.
        let speaks = stage.is_none_or(|stage| stage.part.is_none_or(|part| part == Part::Speaker));
        let buttons = div()
            .flex()
            .w_full()
            .items_center()
            .gap(px(m.gap))
            .child(edge().children(lock))
            .children(controls.shows.then(|| {
                let (glyph, label) = match controls.camera {
                    true => (Glyph::Camcorder, video_text::CAMERA_OFF),
                    false => (Glyph::CamcorderOff, video_text::CAMERA_ON),
                };
                shown("camera", glyph, label, controls.camera).on_click(|_, _, cx| video::toggle_camera(cx))
            }))
            .children(controls.shows.then(|| {
                let (glyph, label) = match controls.sharing {
                    true => (Glyph::StopSharing, video_text::STOP_SHARING),
                    false => (Glyph::ScreenShare, video_text::SHARE),
                };
                shown("share", glyph, label, controls.sharing).on_click(|_, _, cx| video::toggle_sharing(cx))
            }))
            .children(controls.sounds.then(|| {
                round("soundboard", Glyph::Soundboard, live::SOUNDBOARD, false)
                    .on_click(|e, window, cx| soundboard::open(e.position(), window, cx))
            }))
            .children(speaks.then(|| {
                round("microphone", mic, mic_label, controls.muted).on_click(|_, _, cx| toggle_microphone(cx))
            }))
            .children(stage.and_then(|stage| stages::hand(channel, stage, side, cx)))
            .children(notes::is_on(cx).then(|| {
                let on = notes::going(channel, None, cx).is_some();
                let label = if on { nt::STOP_CHANNEL } else { nt::NOTE_CHANNEL };
                let button = IconBtn::new("notes", Glyph::Note, cx.t(label)).size(side).toggle(on);
                let button = button.tone(if on { Tone::Go } else { Tone::Tonal });
                let place = div().debug_selector(|| "note-channel".into());
                place.child(button.on_click(move |_, _, cx| notes::toggle(channel, None, cx)))
            }))
            .child(round("sound", sound, sound_label, controls.deafened).on_click(|_, _, cx| toggle_sound(cx)))
            .child(
                IconBtn::new("leave", Glyph::CallEnd, cx.t(t::LEAVE))
                    .size(side)
                    .tone(Tone::Stop)
                    .on_click(|_, _, cx| cx.core().leave_call()),
            )
            .child(edge().children(again));
        let bar = div().flex().flex_none().flex_col().w_full().items_center().gap(px(m.gap * 0.5));
        bar.px(px(m.padding))
            .py(px(m.gap))
            .children(stage.and_then(|stage| stages::own_place(channel, stage, cx)))
            .children(said.filter(|_| speaks))
            .child(buttons)
    }

    /// The way in, or what is in the way.
    fn door(&self, m: &Metrics, cx: &Context<Self>) -> Div {
        let channel = self.channel;
        let door =
            div().flex().flex_none().flex_col().w_full().items_center().px(px(m.padding)).py(px(m.gap)).gap(px(m.gap));
        match &self.controls.obstacle {
            Some(why) => {
                door.child(div().text_center().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(why.clone()))
            }
            None => door
                .child(button("join", cx.t(t::JOIN), Emphasis::Filled, cx).on_click(move |_, _, cx| join(channel, cx))),
        }
    }
}

impl Render for VoicePage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let people = if self.room.width == px(0.0) {
            // Not measured yet.
            div().into_any_element()
        } else if self.people.is_empty() && self.streams.is_empty() {
            match &self.controls.stage {
                Some(_) => EmptyState::new(Glyph::Stage, cx.t(live::NO_SPEAKER)),
                None => EmptyState::new(Glyph::Voice, cx.t(t::EMPTY)),
            }
            .into_any_element()
        } else {
            self.everybody(&m, cx).into_any_element()
        };
        let below = match self.controls.status {
            Some(status) => self.bar(status, &m, cx),
            None => self.door(&m, cx),
        };
        let channel = self.channel;
        let (above, apart) = match &self.controls.stage {
            Some(stage) => (Some(stages::head(channel, stage, cx)), stages::audience(channel, stage, cx)),
            None => (status::banner(channel, cx), None),
        };
        div()
            .id("voice")
            .debug_selector(|| "voice-page".into())
            .flex()
            .flex_col()
            .size_full()
            .type_scale(Type::Body)
            .children(above)
            .child(
                div().relative().flex_1().min_h_0().w_full().p(px(m.padding)).pb_0().child(
                    div()
                        .id("people")
                        .relative()
                        .size_full()
                        .overflow_y_scroll()
                        .child(self.measured(cx))
                        .child(div().flex().w_full().min_h_full().items_center().justify_center().child(people)),
                ),
            )
            .children(apart)
            .child(below)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn people_always_fit() {
        let m = Metrics::default();
        for people in 1..40 {
            for (width, height) in [(1200.0, 700.0), (400.0, 620.0), (320.0, 200.0), (900.0, 90.0), (90.0, 900.0)] {
                let room = size(px(width), px(height));
                match arrange(people, room, &m) {
                    Arrangement::Tiles(columns, tile) => {
                        let rows = people.div_ceil(columns) as f32;
                        let wide = f32::from(tile.width) * columns as f32 + m.gap * (columns - 1) as f32;
                        let high = f32::from(tile.height) * rows + m.gap * (rows - 1.0);
                        assert!(wide <= width && high <= height, "{people} in {room:?}: {columns} of {tile:?}");
                    }
                    Arrangement::Lines(columns) => assert!((1..=people).contains(&columns)),
                }
            }
        }
        for (screens, others) in [(1, 0), (1, 5), (2, 3), (3, 30)] {
            for (width, height) in [(1200.0, 700.0), (400.0, 620.0), (320.0, 180.0), (900.0, 90.0)] {
                let stage = stage(screens, others, size(px(width), px(height)), &m);
                let rows = screens.div_ceil(stage.columns) as f32;
                let below = stage.others.map_or(0.0, |(tile, columns)| {
                    (f32::from(tile.height) + m.gap) * columns.map_or(1, |columns| others.div_ceil(columns)) as f32
                });
                let high = f32::from(stage.screen.height) * rows + m.gap * (rows - 1.0) + below;
                let wide = f32::from(stage.screen.width) * stage.columns as f32 + m.gap * (stage.columns - 1) as f32;
                assert!(wide <= width && high <= height, "{screens} and {others} in {width} x {height}: {stage:?}");
            }
        }
        assert_eq!(stage(2, 0, size(px(1200.0), px(400.0)), &m).columns, 2);
        assert_eq!(stage(2, 0, size(px(400.0), px(700.0)), &m).columns, 1);
        let narrow = size(px(400.0), px(620.0));
        assert!(matches!(arrange(5, narrow, &m), Arrangement::Tiles(2, _)), "a small window has room for five");
        assert!(matches!(arrange(30, narrow, &m), Arrangement::Lines(1)));
    }
}
