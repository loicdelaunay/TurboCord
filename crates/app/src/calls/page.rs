//! The page of a voice channel: who is there, and our own controls once we are too.

use super::{Look, PersonView, code, join, obstacle, panel, person, toggle_microphone, toggle_sound};
use crate::{
    bridge::{Batch, follow},
    i18n::{Translate, calls as t},
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use std::collections::HashMap;
use turbocord_core::{Change, Key, Snowflake, state::CallStatus};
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
    guild: Option<Key>,
    /// In their order on the page.
    people: Vec<Snowflake>,
    views: HashMap<Snowflake, Entity<PersonView>>,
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
    /// Why it cannot be joined.
    obstacle: Option<SharedString>,
}

/// How people share a page.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Arrangement {
    /// That many beside one another.
    Tiles(usize, Size<Pixels>),
    /// Without room for tiles, that many lines beside one another.
    Lines(usize),
}

/// The largest tiles that all fit, or lines. Tiles that would be too small give way to lines, which
/// scroll when they are many.
fn arrange(people: usize, room: Size<Pixels>, m: &Metrics) -> Arrangement {
    const SHAPE: f32 = 16.0 / 10.0;
    const LARGEST: f32 = 440.0;
    let (width, height) = (f32::from(room.width), f32::from(room.height));
    // The picture, the name, and what may be wrong.
    let least = (m.avatar_list * 2.2 + 52.0 * m.text_scale).max(88.0);
    let mut best = (0.0, 1);
    for columns in 1..=people.clamp(1, 12) {
        let rows = people.div_ceil(columns).max(1);
        let wide = (width - m.gap * (columns - 1) as f32) / columns as f32;
        let high = (height - m.gap * (rows - 1) as f32) / rows as f32;
        let side = wide.min(high * SHAPE).min(LARGEST);
        if side > best.0 {
            best = (side, columns);
        }
    }
    let (side, columns) = best;
    if side / SHAPE < least {
        let line = m.sidebar_width * 0.9;
        return Arrangement::Lines((((width + m.gap) / (line + m.gap)) as usize).clamp(1, people.max(1)));
    }
    Arrangement::Tiles(columns, size(px(side.floor()), px((side / SHAPE).floor())))
}

impl VoicePage {
    pub fn new(channel: Key, cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, Self::changed);
        let mut this = Self {
            channel,
            guild: None,
            people: Vec::new(),
            views: HashMap::new(),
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

    #[cfg(test)]
    pub fn person_views(&self) -> impl Iterator<Item = (Snowflake, &Entity<PersonView>)> {
        self.views.iter().map(|(user, view)| (*user, view))
    }

    fn changed(&mut self, batch: &Batch, cx: &mut Context<Self>) {
        let mine = |c: &Change| match c {
            Change::Call | Change::Settings | Change::Relationships => true,
            Change::Channels(guild) | Change::Guild(guild) => Some(*guild) == self.guild,
            _ => false,
        };
        if batch.any(mine) || batch.instances() {
            self.refresh(cx);
        }
    }

    /// The page is only drawn again for what is around the people. They look after themselves.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let (channel, obstacle) = (self.channel, obstacle(self.channel, cx));
        let (guild, people, controls) = cx.core().read(|s| {
            let call = s.call.as_ref().filter(|call| call.channel == channel);
            let controls = Controls {
                status: call.map(|call| call.status),
                encrypted: call.and_then(|call| call.encrypted),
                muted: s.saved.muted || s.saved.deafened,
                deafened: s.saved.deafened,
                obstacle: obstacle.filter(|_| call.is_none()),
            };
            (s.guild_of(channel), person::everybody(s, channel), controls)
        });
        for view in self.views.values() {
            view.update(cx, |view, cx| view.refresh(cx));
        }
        if (guild, &people, &controls) != (self.guild, &self.people, &self.controls) {
            self.views.retain(|user, _| people.contains(user));
            (self.guild, self.people, self.controls) = (guild, people, controls);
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

    fn everybody(&mut self, guild: Key, m: &Metrics, cx: &mut Context<Self>) -> Div {
        let arrangement = arrange(self.people.len(), self.room, m);
        let look = match arrangement {
            Arrangement::Tiles(_, size) => Look::Tile(size),
            Arrangement::Lines(_) => Look::Line(0.0),
        };
        let channel = self.channel;
        let mut all = Vec::new();
        for user in self.people.clone() {
            let view =
                self.views.entry(user).or_insert_with(|| cx.new(|cx| PersonView::new(channel, guild, user, look, cx)));
            let view = view.clone();
            view.update(cx, |view, cx| view.set_look(look, cx));
            all.push(PersonView::cached(&view, cx).into_any_element());
        }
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
        let side = (m.touch_target * 1.25).round();
        let round = |id, glyph, label, on: bool| {
            let tone = if on { Tone::Danger } else { Tone::Tonal };
            IconBtn::new(id, glyph, cx.t(label)).size(side).tone(tone).toggle(on)
        };
        let (mic, mic_label) = if controls.muted { (Glyph::MicOff, t::UNMUTE) } else { (Glyph::Mic, t::MUTE) };
        let (sound, sound_label) =
            if controls.deafened { (Glyph::HeadphonesOff, t::UNDEAFEN) } else { (Glyph::Headphones, t::DEAFEN) };
        let (label, role) = panel::status(status);
        // Once connected, the buttons say it.
        let said = (status != CallStatus::Connected)
            .then(|| div().type_scale(Type::Label).text_color(color(role)).child(cx.t(label)));
        // On its side of the buttons.
        let words = f32::from(self.room.width) > 420.0 * m.text_scale + side * 4.0;
        let lock = controls.encrypted.map(|encrypted| {
            if words {
                code::chip(encrypted, side, cx).into_any_element()
            } else {
                code::button(encrypted, side, m.icon, cx).into_any_element()
            }
        });
        // On both sides, so that the buttons stay in the middle.
        let edge = || div().flex().flex_1().min_w_0().items_center();
        let buttons = div()
            .flex()
            .w_full()
            .items_center()
            .gap(px(m.gap))
            .child(edge().children(lock))
            .child(round("microphone", mic, mic_label, controls.muted).on_click(|_, _, cx| toggle_microphone(cx)))
            .child(round("sound", sound, sound_label, controls.deafened).on_click(|_, _, cx| toggle_sound(cx)))
            .child(
                IconBtn::new("leave", Glyph::CallEnd, cx.t(t::LEAVE))
                    .size(side)
                    .tone(Tone::Stop)
                    .on_click(|_, _, cx| cx.core().leave_call()),
            )
            .child(edge());
        let bar = div().flex().flex_none().flex_col().w_full().items_center().gap(px(m.gap * 0.5));
        bar.px(px(m.padding)).py(px(m.gap)).children(said).child(buttons)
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
        let people = match self.guild {
            // Not measured yet.
            _ if self.room.width == px(0.0) => div().into_any_element(),
            Some(guild) if !self.people.is_empty() => self.everybody(guild, &m, cx).into_any_element(),
            _ => EmptyState::new(Glyph::Voice, cx.t(t::EMPTY)).into_any_element(),
        };
        let below = match self.controls.status {
            Some(status) => self.bar(status, &m, cx),
            None => self.door(&m, cx),
        };
        div()
            .id("voice")
            .debug_selector(|| "voice-page".into())
            .flex()
            .flex_col()
            .size_full()
            .type_scale(Type::Body)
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
            .child(below)
    }
}
