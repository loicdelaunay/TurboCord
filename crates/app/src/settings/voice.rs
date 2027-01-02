//! Sound of the calls: devices, microphone test, when the microphone is sent, cleaning.

use super::chat::toggle;
use crate::{
    bridge::follow,
    i18n::{Lang, Text, Translate, features, live, sound as t},
    overlay,
    popups::soundboard,
    shared::{AppExt, sleep},
    voice::{
        self, Outside,
        everywhere::{self, Trouble, Way},
        talk::TalkKey,
    },
};
use gpui_kit::{
    base::slider::{SliderEvent, SliderState},
    prelude::*,
    *,
};
use std::time::Duration;
use turbocord_core::{
    Change, Settings,
    audio::{self, Activation, Device, DeviceId, DeviceState, Devices, Noise},
    state::Sound,
};
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, button, segmented, slider, switch},
    icons::{Glyph, icon},
    meter::LevelMeter,
    overlay::MenuEntry,
    page::{SettingRow, setting_group},
    theme::{ColorRole, Type, TypeExt, color},
};

/// Between two looks at what is plugged in, while the page is in front.
const LOOK: Duration = Duration::from_secs(3);
/// Between two looks at the microphone, while it is open.
const STEP: Duration = Duration::from_millis(40);
/// The left end of the meter, in decibels. The right one is 0.
const QUIETEST: f32 = -70.0;
/// Where the limit starts when one chooses it: above most rooms, below most voices.
const FIRST_THRESHOLD: f32 = -45.0;
/// How long the microphone stays open once the key is let go, in milliseconds.
const FIRST_RELEASE: u16 = 200;
/// In a window narrower than that, controls go under their text.
pub const NARROW: f32 = 700.0;
/// Letters of a name in the button of a device. A longer one is cut there, and in full next to it.
const LONGEST: usize = 30;

pub struct Voice {
    /// `None` until the system answered.
    devices: Option<Result<Devices, audio::Error>>,
    meter: Entity<Meter>,
    input_volume: Entity<SliderState>,
    output_volume: Entity<SliderState>,
    release: Entity<SliderState>,
    /// The way to talk that is not chosen now, for it to come back as it was.
    other: Activation,
    /// How the devices are, as last drawn.
    sound: Sound,
    video: Entity<super::video::Video>,
    _looking: Task<()>,
    _subscriptions: Vec<Subscription>,
}

/// In percent, as shown.
fn percent(volume: f32) -> f32 {
    (volume * 100.0).clamp(0.0, 200.0)
}

impl Voice {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let sound = cx.core().read(|s| s.settings.voice.sound.clone());
        let range = |max: f32, step: f32, value: f32, cx: &mut Context<Self>| {
            cx.new(|_| SliderState::new().min(0.0).max(max).step(step).default_value(value))
        };
        let (release, other) = match sound.activation {
            Activation::PushToTalk { release } => (release, Activation::Voice { threshold: None }),
            Activation::Voice { .. } => (FIRST_RELEASE, Activation::PushToTalk { release: FIRST_RELEASE }),
        };
        let input_volume = range(200.0, 5.0, percent(sound.input_volume), cx);
        let output_volume = range(200.0, 5.0, percent(sound.output_volume), cx);
        let release = range(1000.0, 20.0, f32::from(release), cx);
        let slid = |state: &Entity<SliderState>, set: fn(&mut audio::Settings, f32), cx: &mut Context<Self>| {
            cx.subscribe(state, move |_, _, event: &SliderEvent, cx| {
                let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                let value = value.end();
                cx.core().update_settings(|s| set(&mut s.voice.sound, value));
                cx.notify();
            })
        };
        let mut subscriptions = vec![
            follow(cx, |this: &mut Self, batch, cx| {
                // Who talks in a call changes nothing here.
                if batch.has(Change::Settings) || cx.core().read(|s| s.sound != this.sound) {
                    cx.notify();
                }
            }),
            slid(&input_volume, |s, value| s.input_volume = value / 100.0, cx),
            slid(&output_volume, |s, value| s.output_volume = value / 100.0, cx),
            slid(
                &release,
                |s, value| {
                    if let Activation::PushToTalk { release } = &mut s.activation {
                        *release = value as u16;
                    }
                },
                cx,
            ),
        ];
        if let Some(keys) = voice::keys(cx) {
            subscriptions.push(cx.observe(&keys, |_, _, cx| cx.notify()));
            keys.update(cx, |keys, cx| keys.try_out(true, cx));
        }
        cx.on_release(|_, cx| {
            // Nobody sees the meter any more: the microphone closes. Even when it does not seem open: a
            // test that was just asked for may not have started yet.
            cx.core().test_microphone(false);
            if let Some(keys) = voice::keys(cx) {
                keys.update(cx, |keys, cx| keys.try_out(false, cx));
            }
        })
        .detach();
        Self {
            devices: None,
            meter: cx.new(Meter::new),
            input_volume,
            output_volume,
            release,
            other,
            sound: Sound::default(),
            video: cx.new(super::video::Video::new),
            _looking: Self::look(cx),
            _subscriptions: subscriptions,
        }
    }

    /// Devices come and go. No system tells it in the same way, and the page is not open for long.
    fn look(cx: &mut Context<Self>) -> Task<()> {
        let core = cx.core().clone();
        cx.spawn(async move |this, cx| {
            loop {
                let found = core.sound_devices().await;
                let kept = this.update(cx, |this, cx| {
                    let found = Some(found.map_err(|error| match error {
                        turbocord_core::Error::Sound(error) => error,
                        error => audio::Error::Other(error.to_string()),
                    }));
                    if this.devices != found {
                        this.devices = found;
                        cx.notify();
                    }
                });
                if kept.is_err() {
                    return;
                }
                sleep(&core, LOOK).await;
                while !core.read(|s| s.view.visible && s.view.focused) {
                    sleep(&core, LOOK).await;
                    if this.upgrade().is_none() {
                        return;
                    }
                }
            }
        })
    }

    fn device(&self, input: bool, sound: &audio::Settings, state: &DeviceState, narrow: bool, cx: &App) -> AnyElement {
        let lang = cx.lang();
        let (title, chosen) = if input { (t::MICROPHONE, &sound.input) } else { (t::SPEAKERS, &sound.output) };
        let devices: Vec<Device> = match &self.devices {
            Some(Ok(found)) if input => found.inputs.clone(),
            Some(Ok(found)) => found.outputs.clone(),
            _ => Vec::new(),
        };
        let known = matches!(self.devices, Some(Ok(_)));
        let named = |id: &DeviceId| devices.iter().find(|d| d.id == *id).map(|d| d.name.clone());
        let label = match chosen {
            None => cx.t(t::DEFAULT),
            Some(id) => match named(id) {
                Some(name) => name.into(),
                None if known => cx.t(t::AWAY),
                None => "…".into(),
            },
        };
        let away = known && chosen.as_ref().is_some_and(|id| named(id).is_none());
        let problem = match (state, &self.devices) {
            (DeviceState::Failed(error), _) => Some(failure(error, lang)),
            (_, Some(Err(_))) => Some(t::NO_SYSTEM.get(lang).into()),
            (_, Some(Ok(_))) if devices.is_empty() => {
                Some(if input { t::NO_MICROPHONE } else { t::NO_SPEAKERS }.get(lang).into())
            }
            _ if away => Some(t::AWAY_DETAIL.get(lang).into()),
            _ => None,
        };
        let detail = match state {
            DeviceState::Open(name) => Some(t::in_use(lang, name)),
            _ => match chosen {
                None => devices.iter().find(|d| d.is_default).map(|d| d.name.clone()),
                // The button may have to cut it.
                Some(id) => named(id).filter(|name| name.chars().count() > LONGEST),
            },
        };
        let current = chosen.clone();
        let choose = button(if input { "input" } else { "output" }, shortened(&label), Emphasis::Tonal, cx)
            .accessibility_label(format!("{}: {label}", cx.t(title)))
            .on_click(move |e, window, cx| {
                let (devices, current) = (devices.clone(), current.clone());
                overlay::menu(e.position(), window, cx, move |_, cx| {
                    let set = |to: Option<DeviceId>| {
                        move |_: &mut Window, cx: &mut App| {
                            let to = to.clone();
                            cx.core().update_settings(|s| {
                                let sound = &mut s.voice.sound;
                                *(if input { &mut sound.input } else { &mut sound.output }) = to;
                            });
                        }
                    };
                    let default = devices.iter().find(|d| d.is_default);
                    let default = default
                        .map_or_else(|| cx.t(t::DEFAULT), |device| t::default_is(cx.lang(), &device.name).into());
                    let mut entries = vec![MenuEntry::new(default, set(None)).checked(current.is_none())];
                    for (i, device) in devices.iter().enumerate() {
                        let entry = MenuEntry::new(device.name.clone(), set(Some(device.id.clone())))
                            .checked(current.as_ref() == Some(&device.id));
                        entries.push(if i == 0 { entry.separated() } else { entry });
                    }
                    entries
                });
            });
        let row = SettingRow::new(cx.t(title)).control(choose);
        let row = if narrow { row.below() } else { row };
        let row = match detail {
            Some(detail) => row.detail(detail),
            None => row,
        };
        with_problem(row, problem, cx)
    }

    /// A slider with its value, next to its title or under it.
    fn level(
        &self,
        state: &Entity<SliderState>,
        title: Text,
        detail: Option<Text>,
        format: impl Fn(f32) -> SharedString + Clone + 'static,
        narrow: bool,
        cx: &App,
    ) -> AnyElement {
        let value = format(state.read(cx).value().end());
        let control = div()
            .flex()
            .items_center()
            .gap(px(cx.ui().metrics().padding))
            .child(div().map(|d| if narrow { d.flex_1() } else { d.w(px(220.0)) }).child(slider(
                state,
                cx.t(title),
                format,
            )))
            .child(div().flex_none().w(px(60.0)).text_right().type_scale(Type::Small).child(value));
        let row = SettingRow::new(cx.t(title)).control(control);
        let row = match detail {
            Some(detail) => row.detail(cx.t(detail)),
            None => row,
        };
        if narrow { row.below() } else { row }.into_any_element()
    }

    fn talking(&self, sound: &audio::Settings, narrow: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let by_key = matches!(sound.activation, Activation::PushToTalk { .. });
        let modes = [("voice", t::BY_VOICE), ("key", t::PUSH_TO_TALK)].map(|(key, label)| (key.into(), cx.t(label)));
        let this = cx.weak_entity();
        let mode = segmented(
            "activation",
            cx.t(t::WHEN),
            modes,
            if by_key { "key" } else { "voice" },
            move |key, _, cx| {
                let key = key.as_ref() == "key";
                let _ = this.update(cx, |this, cx| {
                    let now = cx.core().read(|s| s.settings.voice.sound.activation);
                    if key != matches!(now, Activation::PushToTalk { .. }) {
                        let other = std::mem::replace(&mut this.other, now);
                        cx.core().update_settings(|s| s.voice.sound.activation = other);
                    }
                });
            },
            cx,
        );
        let mode = SettingRow::new(cx.t(t::WHEN)).control(mode);
        let mut rows = vec![if narrow { mode.below() } else { mode }.into_any_element()];
        match sound.activation {
            Activation::Voice { threshold } => {
                rows.push(toggle(
                    "automatic",
                    t::AUTOMATIC,
                    Some(t::AUTOMATIC_DETAIL),
                    threshold.is_none(),
                    |s, on| {
                        s.voice.sound.activation = Activation::Voice { threshold: (!on).then_some(FIRST_THRESHOLD) };
                    },
                    cx,
                ));
            }
            Activation::PushToTalk { .. } => {
                rows.push(self.key(narrow, cx));
                let format = |value: f32| SharedString::from(format!("{value:.0} ms"));
                rows.push(self.level(&self.release, t::RELEASE, Some(t::RELEASE_DETAIL), format, narrow, cx));
                rows.push(self.everywhere(cx));
            }
        }
        rows
    }

    fn key(&self, narrow: bool, cx: &App) -> AnyElement {
        let lang = cx.lang();
        let chosen = cx.core().read(|s| s.settings.voice.talk_key.as_deref().and_then(TalkKey::parse));
        let Some(keys) = voice::keys(cx) else { return div().into_any_element() };
        let (choosing, held) = {
            let keys = keys.read(cx);
            (keys.is_choosing(), keys.is_held())
        };
        let label = match &chosen {
            Some(key) => SharedString::from(key.label(lang)),
            None => cx.t(t::CHOOSE),
        };
        let emphasis = if held || (chosen.is_none() && !choosing) { Emphasis::Filled } else { Emphasis::Tonal };
        let choose = if choosing {
            button("key", cx.t(t::CANCEL), Emphasis::Outlined, cx)
        } else {
            button("key", label.clone(), emphasis, cx)
        };
        let choose = match &chosen {
            Some(_) if !choosing => choose.accessibility_label(t::choose_other(lang, &label)),
            _ => choose,
        };
        let choose = choose.on_click(move |_, _, cx| keys.update(cx, |keys, cx| keys.choose(!choosing, cx)));
        let detail = match &chosen {
            _ if choosing => t::PRESS,
            None => t::KEY_MISSING,
            Some(_) if held => t::KEY_HELD,
            Some(key) if key.writes() => t::KEY_WRITES,
            Some(_) => t::KEY_DETAIL,
        };
        let row = SettingRow::new(cx.t(t::KEY)).detail(cx.t(detail)).control(choose);
        if narrow { row.below() } else { row }.into_any_element()
    }

    fn everywhere(&self, cx: &App) -> AnyElement {
        let lang = cx.lang();
        let on = cx.core().read(|s| s.settings.voice.talk_everywhere);
        let way = everywhere::way();
        let detail = match way {
            Way::None => t::EVERYWHERE_NONE,
            Way::Desktop => t::EVERYWHERE_DESKTOP,
            Way::State if cfg!(windows) => t::EVERYWHERE_WINDOWS,
            Way::State if cfg!(target_os = "macos") => t::EVERYWHERE_MACOS,
            Way::State => t::EVERYWHERE_X11,
        };
        let control = switch("everywhere", cx.t(t::EVERYWHERE), on && way != Way::None, |on, _, cx| {
            let on = *on;
            if on {
                everywhere::ask_permission();
            }
            cx.core().update_settings(|s| s.voice.talk_everywhere = on);
        });
        let row = SettingRow::new(cx.t(t::EVERYWHERE)).control(control.disabled(way == Way::None));
        let outside = voice::keys(cx).map(|keys| keys.read(cx).outside.clone()).unwrap_or_default();
        let (detail, problem) = match outside {
            Outside::Following(Some(name)) => {
                (format!("{} {}.", cx.t(detail), t::chosen_by_desktop(lang, name)).into(), None)
            }
            Outside::Failed(trouble) => {
                let text = match trouble {
                    Trouble::Permission => t::TROUBLE_PERMISSION,
                    Trouble::UnknownKey => t::TROUBLE_KEY,
                    Trouble::Desktop => t::TROUBLE_DESKTOP,
                };
                (cx.t(detail), Some(text.get(lang).to_owned()))
            }
            _ => (cx.t(detail), None),
        };
        with_problem(row.detail(detail), problem, cx)
    }
}

pub fn shortened(name: &str) -> String {
    match name.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}…", name[..end].trim_end()),
        None => name.to_owned(),
    }
}

/// What a device that failed wants to be told.
fn failure(error: &audio::Error, lang: Lang) -> String {
    match error {
        audio::Error::NoDevice => t::FAILED_NONE.get(lang).into(),
        audio::Error::Refused => t::FAILED_REFUSED.get(lang).into(),
        audio::Error::Busy => t::FAILED_BUSY.get(lang).into(),
        audio::Error::Lost => t::FAILED_LOST.get(lang).into(),
        audio::Error::NoAnswer => t::NO_SYSTEM.get(lang).into(),
        audio::Error::Other(why) => t::failed(lang, why.trim_end_matches('.')),
    }
}

/// A row, and what is wrong with it under it.
pub fn with_problem(row: SettingRow, problem: Option<String>, cx: &App) -> AnyElement {
    let Some(problem) = problem else { return row.into_any_element() };
    let m = cx.ui().metrics();
    let problem = div()
        .flex()
        .gap(px(m.gap))
        .pb(px(m.gap))
        .text_color(color(ColorRole::ERROR))
        .type_scale(Type::Small)
        .child(div().flex_none().child(icon(Glyph::Warning, px(16.0))))
        .child(div().flex_1().min_w_0().child(problem));
    div().flex().flex_col().w_full().child(row).child(problem).into_any_element()
}

impl Render for Voice {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (settings, state) = cx.core().read(|s| (s.settings.voice.clone(), s.sound.clone()));
        self.sound = state.clone();
        let sound = &settings.sound;
        let narrow = window.bounds().size.width < px(NARROW);
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        let volume = move |value: f32| SharedString::from(features::percent(lang, value.round()));
        let devices = [
            self.device(true, sound, &state.microphone, narrow, cx),
            self.level(&self.input_volume, t::MICROPHONE_VOLUME, None, volume, narrow, cx),
            self.device(false, sound, &state.speakers, narrow, cx),
            self.level(&self.output_volume, t::SPEAKERS_VOLUME, None, volume, narrow, cx),
        ];
        let testing = state.testing;
        let (label, emphasis) =
            if testing { (t::STOP_TEST, Emphasis::Filled) } else { (t::START_TEST, Emphasis::Tonal) };
        let start =
            button("test", cx.t(label), emphasis, cx).on_click(move |_, _, cx| cx.core().test_microphone(!testing));
        let start = SettingRow::new(cx.t(t::HEAR)).detail(cx.t(t::TEST_DETAIL)).control(start);
        let test = [
            if narrow { start.below() } else { start }.into_any_element(),
            div().w_full().py(px(m.gap)).child(self.meter.clone()).into_any_element(),
        ];
        let set_noise =
            |s: &mut Settings, on: bool| s.voice.sound.noise = if on { Noise::Standard } else { Noise::Off };
        let cleaning = [
            toggle("noise", t::NOISE, Some(t::NOISE_DETAIL), sound.noise != Noise::Off, set_noise, cx),
            toggle(
                "echo",
                t::ECHO,
                Some(t::ECHO_DETAIL),
                sound.echo_cancellation,
                |s, on| s.voice.sound.echo_cancellation = on,
                cx,
            ),
            toggle(
                "gain",
                t::GAIN,
                Some(t::GAIN_DETAIL),
                sound.automatic_gain,
                |s, on| s.voice.sound.automatic_gain = on,
                cx,
            ),
        ];
        let cues = [
            toggle("ring", t::RING, Some(t::RING_DETAIL), settings.ring, |s, on| s.voice.ring = on, cx),
            toggle("cues", t::CUES, Some(t::CUES_DETAIL), settings.cues, |s, on| s.voice.cues = on, cx),
            SettingRow::new(cx.t(live::SOUNDBOARD_VOLUME))
                .detail(cx.t(live::SOUNDBOARD_VOLUME_DETAIL))
                .control(div().flex().w(px(160.0)).child(soundboard::volume(cx)))
                .into_any_element(),
        ];
        let talking = self.talking(sound, narrow, cx);
        div()
            .flex()
            .flex_col()
            .gap(px(m.padding))
            .child(div().type_scale(Type::Body).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(cx.t(t::INTRO)))
            .child(setting_group(Some(cx.t(t::DEVICES)), devices, cx))
            .child(setting_group(Some(cx.t(t::TEST)), test, cx))
            .child(setting_group(Some(cx.t(t::TALKING)), talking, cx))
            .child(setting_group(Some(cx.t(t::CLEANING)), cleaning, cx))
            .child(setting_group(Some(cx.t(t::SOUNDS)), cues, cx))
            .child(self.video.clone())
    }
}

/// How loud the microphone is, drawn alone many times a second. Without an open microphone,
/// nothing is asked nor drawn.
struct Meter {
    /// In decibels, as shown: it rises at once and falls slowly.
    level: Option<f32>,
    passing: bool,
    /// While the engine runs.
    running: Option<Task<()>>,
    _follow: Subscription,
}

/// From decibels to a place on the meter, and back.
fn place(decibels: f32) -> f32 {
    1.0 - (decibels / QUIETEST).clamp(0.0, 1.0)
}

fn decibels(place: f32) -> f32 {
    ((1.0 - place) * QUIETEST).round()
}

impl Meter {
    fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |this, batch, cx| {
            if batch.has(Change::Call) {
                this.run(cx);
            }
            if batch.has(Change::Settings) {
                cx.notify();
            }
        });
        let mut this = Self { level: None, passing: false, running: None, _follow: follow };
        this.run(cx);
        this
    }

    fn run(&mut self, cx: &mut Context<Self>) {
        // Told again when the window comes back.
        let wanted = cx.core().read(|s| s.view.visible && (s.sound.testing || s.call.is_some()));
        if wanted == self.running.is_some() {
            return;
        }
        if !wanted {
            (self.level, self.passing, self.running) = (None, false, None);
            return cx.notify();
        }
        let core = cx.core().clone();
        self.running = Some(cx.spawn(async move |this, cx| {
            loop {
                let (visible, testing) = core.read(|s| (s.view.visible, s.sound.testing));
                if !visible {
                    // A microphone must not stay open for a window that nobody sees.
                    if testing {
                        core.test_microphone(false);
                    }
                    let _ = this.update(cx, |this, _| this.running = None);
                    return;
                }
                let levels = core.sound_levels().unwrap_or_default();
                if this.update(cx, |this, cx| this.show(&levels, cx)).is_err() {
                    return;
                }
                sleep(&core, STEP).await;
            }
        }));
    }

    fn show(&mut self, levels: &audio::Levels, cx: &mut Context<Self>) {
        let level = levels.microphone.map(|now| match self.level {
            Some(before) if before > now => now.max(before - 2.0),
            _ => now,
        });
        // Half a decibel cannot be seen.
        let same = match (level, self.level) {
            (Some(now), Some(before)) => (now.max(QUIETEST) - before.max(QUIETEST)).abs() < 0.5,
            (now, before) => now == before,
        };
        if !same || self.passing != levels.passing {
            (self.level, self.passing) = (level, levels.passing);
            cx.notify();
        }
    }
}

impl Render for Meter {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let activation = cx.core().read(|s| s.settings.voice.sound.activation);
        let level = self.level.map_or(0.0, place);
        let mut meter = LevelMeter::new("level", cx.t(t::LEVEL), level, self.passing);
        let mut limit = None;
        if let Activation::Voice { threshold: Some(threshold) } = activation {
            let level = format!("{threshold:.0}").replace('-', "−");
            meter = meter.limit(place(threshold), format!("{level} dB")).on_change(|to, _, cx| {
                let threshold = Some(decibels(to));
                cx.core().update_settings(|s| s.voice.sound.activation = Activation::Voice { threshold });
            });
            limit = Some(t::threshold(cx.lang(), level));
        }
        let said = match (self.level, self.passing, activation) {
            (None, ..) => t::LEVEL_SILENT,
            (_, true, _) => t::LEVEL_PASSES,
            (.., Activation::PushToTalk { .. }) => t::LEVEL_KEY,
            _ => t::LEVEL_WAITS,
        };
        div().flex().flex_col().w_full().gap(px(2.0)).child(meter).child(
            div()
                .flex()
                .flex_wrap()
                .justify_between()
                .gap_x(px(12.0))
                .type_scale(Type::Small)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(div().max_w_full().child(cx.t(said)))
                .children(limit),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{QUIETEST, decibels, percent, place, shortened};

    #[test]
    fn the_meter_goes_there_and_back() {
        assert_eq!((place(0.0), place(QUIETEST), place(-200.0)), (1.0, 0.0, 0.0));
        for level in [-70.0, -45.0, -12.0, 0.0] {
            assert_eq!(decibels(place(level)), level);
        }
    }

    #[test]
    fn long_names_are_cut_between_letters() {
        assert_eq!(shortened("Casque"), "Casque");
        assert_eq!(shortened(&"é".repeat(30)), "é".repeat(30));
        assert_eq!(shortened(&"é".repeat(31)), format!("{}…", "é".repeat(30)));
    }

    #[test]
    fn volumes_of_the_file_fit_the_slider() {
        assert_eq!((percent(1.0), percent(4.0), percent(-1.0)), (100.0, 200.0, 0.0));
    }
}
