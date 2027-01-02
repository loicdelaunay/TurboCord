//! Choosing what to share: a screen or a window with what it shows now, how well, and with its sound
//! or not. Nothing is captured before the last button, except the previews.

use super::{codec, video};
use crate::{
    bridge::follow,
    i18n::{Translate, video as t},
    overlay,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use std::{collections::HashMap, sync::Arc};
use turbocord_core::{
    Change, Error, Key, Settings,
    audio::share::Heard,
    state::{Share, VideoEnd},
    video::{Codec, Missing, Offer, Offers, Source},
};
use turbocord_model::gateway::VideoLimits;
use turbocord_ui::{
    UiExt,
    base::focus_ring,
    controls::{Emphasis, button, segmented, switch},
    icons::{Glyph, icon},
    overlay::{dialog, dialog_body},
    page::SettingRow,
    theme::{ColorRole, Type, TypeExt, color, tint},
    video::{frame, picture},
};

/// Of a preview, in real pixels: enough to recognise a window.
const PREVIEW: (u32, u32) = (400, 225);
const LINES: [u32; 5] = [480, 720, 1080, 1440, 2160];
const RATES: [u32; 3] = [15, 30, 60];

struct Picker {
    /// Where it will be seen. We may be moved while choosing.
    channel: Key,
    /// `None` until the system answered.
    offers: Option<Result<Offers, SharedString>>,
    previews: HashMap<Source, Arc<RenderImage>>,
    windows: bool,
    chosen: Option<Source>,
    /// What this instance takes.
    limits: VideoLimits,
    /// Why nothing can be sent from here, and whether a codec would help.
    codec: Option<Missing>,
    scroll: ScrollHandle,
    _follow: Subscription,
    _looking: Vec<Task<()>>,
}

pub fn open(window: &mut Window, cx: &mut App) {
    let call = cx.core().read(|s| {
        let channel = s.call.as_ref()?.channel;
        Some((channel, s.instance(channel.instance)?.video_limits(false, channel.id)))
    });
    let Some((channel, limits)) = call else { return };
    let view = cx.new(|cx| {
        cx.on_release(|this: &mut Picker, cx| {
            this.previews.drain().for_each(|(_, picture)| cx.drop_image(picture, None));
        })
        .detach();
        Picker {
            channel,
            offers: None,
            previews: HashMap::new(),
            windows: false,
            chosen: None,
            limits,
            codec: None,
            scroll: ScrollHandle::new(),
            _follow: follow(cx, |_, batch, cx| {
                if batch.has(Change::Settings) {
                    cx.notify();
                }
            }),
            _looking: vec![Picker::look(cx), Picker::look_for_codec(cx)],
        }
    });
    overlay::dialog(view, window, cx);
}

/// The choices that a limit allows, with at least the smallest one.
fn within(all: &[u32], most: u32) -> Vec<u32> {
    let allowed: Vec<_> = all.iter().copied().filter(|n| *n <= most).collect();
    if allowed.is_empty() { vec![all[0]] } else { allowed }
}

/// The closest of the choices to what was chosen last time, maybe on another server.
fn nearest(all: &[u32], wanted: u32) -> u32 {
    all.iter().copied().filter(|n| *n <= wanted).max().or(all.first().copied()).unwrap_or(wanted)
}

/// Only one program is heard when it is known which one, and otherwise the whole computer.
fn heard(offer: Option<&Offer>) -> Heard {
    offer.and_then(|offer| offer.process).map_or(Heard::Computer, Heard::Program)
}

impl Picker {
    fn look(cx: &mut Context<Self>) -> Task<()> {
        let core = cx.core().clone();
        cx.spawn(async move |this, cx| {
            let found = core.video_offers().await;
            let sources = this.update(cx, |this, cx| {
                let lang = cx.lang();
                let found = found.map_err(|error| match error {
                    Error::Video(why) => video::end(&why, lang).into(),
                    error => crate::errors::describe(&error, lang),
                });
                let offered = found.as_ref().ok();
                let of = |offers: &[Offer]| offers.iter().map(|offer| offer.source.clone()).collect::<Vec<_>>();
                let (screens, windows) =
                    offered.map(|offers| (of(&offers.screens), of(&offers.windows))).unwrap_or_default();
                if offered.is_some_and(|offers| offers.chooser) {
                    this.chosen = Some(Source::Chooser);
                }
                this.windows = screens.is_empty() && !windows.is_empty();
                this.offers = Some(found);
                this.chosen = this.chosen.take().or(this.only_one());
                cx.notify();
                [screens, windows].concat()
            });
            // One after the other: the first ones show at once, and the system is not flooded.
            for source in sources.unwrap_or_default() {
                let Ok(image) = core.video_preview(source.clone(), PREVIEW).await else { continue };
                let Some(image) = picture(image.width, image.height, image.pixels) else { continue };
                let kept = this.update(cx, |this, cx| {
                    this.previews.insert(source, image);
                    cx.notify();
                });
                if kept.is_err() {
                    return;
                }
            }
        })
    }

    fn look_for_codec(cx: &mut Context<Self>) -> Task<()> {
        let core = cx.core().clone();
        cx.spawn(async move |this, cx| {
            let Ok(codecs) = core.video_codecs().await else { return };
            let _ = this.update(cx, |this, cx| {
                if let Codec::None(missing) = codecs.encode {
                    this.codec = Some(missing);
                    cx.notify();
                }
            });
        })
    }

    /// The screen, when there is only one. A window is always for the user to choose.
    fn only_one(&self) -> Option<Source> {
        let offers = self.offers.as_ref()?.as_ref().ok()?;
        match &offers.screens[..] {
            [only] if !self.windows => Some(only.source.clone()),
            _ => None,
        }
    }

    fn offer(&self, source: &Source) -> Option<&Offer> {
        let offers = self.offers.as_ref()?.as_ref().ok()?;
        offers.screens.iter().chain(&offers.windows).find(|offer| offer.source == *source)
    }

    fn name(&self, offer: &Offer, index: usize, cx: &App) -> SharedString {
        match (offer.name.trim(), &offer.source) {
            ("", Source::Window(_)) => match &offer.application {
                Some(application) => application.clone().into(),
                None => cx.t(t::UNTITLED),
            },
            // The names of screens are those of their sockets: a number says as much.
            (_, Source::Screen(_)) => t::screen(cx.lang(), index + 1).into(),
            (name, _) => name.to_owned().into(),
        }
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.chosen.clone() else { return };
        let offer = self.offer(&source);
        let screens = self.offers.iter().flatten().flat_map(|offers| &offers.screens);
        let index = screens.enumerate().find(|(_, o)| o.source == source).map_or(0, |(index, _)| index);
        let name = offer.map_or_else(String::new, |offer| self.name(offer, index, cx).to_string());
        let heard = heard(offer);
        let video = cx.core().read(|s| s.settings.video.clone());
        let sound = video.screen_sound.then_some(heard);
        let share = Share { channel: self.channel, source, name, settings: video.screen(), sound };
        let there = cx.core().read(|s| s.call.as_ref().map(|call| call.channel));
        if there.is_some_and(|channel| channel != self.channel) {
            return window.defer(cx, |window, cx| {
                overlay::close(window, cx);
                overlay::toast(video::moved(true, cx.lang()), cx);
            });
        }
        let started = cx.core().start_sharing(share);
        window.defer(cx, move |window, cx| {
            overlay::close(window, cx);
            if let Err(Error::Video(why)) = started {
                overlay::toast(video::end(&why, cx.lang()), cx);
            }
        });
    }

    fn tile(&self, offer: &Offer, index: usize, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let m = *cx.ui().metrics();
        let source = offer.source.clone();
        let chosen = self.chosen.as_ref() == Some(&source);
        let name = self.name(offer, index, cx);
        let glyph = if matches!(source, Source::Window(_)) { Glyph::Window } else { Glyph::Screen };
        let height = width * 9.0 / 16.0;
        let radius = cx.ui().radius(10.0);
        let shown = match self.previews.get(&source) {
            Some(preview) => frame(Some(preview.clone()), false),
            None => div()
                .flex()
                .items_center()
                .justify_center()
                .size_full()
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(icon(glyph, px(m.icon * 1.4))),
        };
        let application = offer.application.clone().filter(|application| **application != *name);
        let outline = if chosen { color(ColorRole::PRIMARY) } else { transparent_black().into() };
        div()
            .id(("offer", index))
            .debug_selector(move || format!("offer-{index}"))
            .role(Role::RadioButton)
            .aria_label(name.clone())
            .aria_selected(chosen)
            .tab_index(0)
            .flex()
            .flex_none()
            .flex_col()
            .w(px(width))
            .p(px(4.0))
            .gap(px(4.0))
            .rounded(cx.ui().radius(14.0))
            .border_2()
            .border_color(outline)
            .when(chosen, |d| d.bg(tint(ColorRole::PRIMARY, 0.12)))
            .when(!chosen, |d| d.hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.08))))
            .focus_visible(|s| s.shadow(focus_ring()))
            .cursor_pointer()
            .child(
                div()
                    .w_full()
                    .h(px(height))
                    .rounded(radius)
                    .overflow_hidden()
                    .bg(color(ColorRole::SURFACE_CONTAINER_LOWEST))
                    .child(shown),
            )
            .child(div().w_full().px(px(4.0)).child(div().truncate().type_scale(Type::Label).child(name)).children(
                application.map(|application| {
                    div()
                        .truncate()
                        .type_scale(Type::Small)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(application)
                }),
            ))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                this.chosen = Some(source.clone());
                if e.click_count() == 2 && this.codec.is_none() {
                    this.confirm(window, cx);
                }
                cx.notify();
            }))
            .into_any_element()
    }

    /// What can be chosen, or why nothing can.
    fn choice(&self, width: f32, height: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let m = *cx.ui().metrics();
        let say = |text: SharedString| {
            div()
                .flex()
                .items_center()
                .justify_center()
                .w_full()
                .min_h(px(110.0))
                .text_center()
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(text)
                .into_any_element()
        };
        let offers = match &self.offers {
            None => return say(cx.t(t::LOOKING)),
            Some(Err(why)) => return say(why.clone()),
            Some(Ok(offers)) if offers.chooser => return say(cx.t(t::DESKTOP_ASKS)),
            Some(Ok(offers)) => {
                if self.windows {
                    offers.windows.clone()
                } else {
                    offers.screens.clone()
                }
            }
        };
        if offers.is_empty() {
            return say(cx.t(if self.windows { t::NO_WINDOWS } else { t::NO_SCREENS }));
        }
        let columns = ((width + m.gap) / (156.0 + m.gap)).floor().clamp(1.0, 3.0);
        let side = ((width - m.gap * (columns - 1.0)) / columns).floor();
        let tiles: Vec<_> = offers.iter().enumerate().map(|(i, offer)| self.tile(offer, i, side, cx)).collect();
        div()
            .id("offers")
            .role(Role::RadioGroup)
            .aria_label(cx.t(if self.windows { t::WINDOWS } else { t::SCREENS }))
            .track_scroll(&self.scroll)
            .w_full()
            .max_h(height)
            .overflow_y_scroll()
            .child(div().flex().flex_wrap().gap(px(m.gap)).children(tiles))
            .into_any_element()
    }

    /// The best that can be chosen here, and whom it comes from.
    fn best(&self, cx: &App) -> SharedString {
        let official =
            cx.core().read(|s| s.instance(self.channel.instance).is_some_and(|i| i.config.endpoints.quirks.official));
        let (lines, rate) = (self.limits.height, self.limits.framerate);
        if official { t::best_plan(cx.lang(), lines, rate) } else { t::best_server(cx.lang(), lines, rate) }.into()
    }

    fn options(&self, narrow: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let video = cx.core().read(|s| s.settings.video.clone());
        let row = |title, control: AnyElement| {
            let row = SettingRow::new(cx.t(title)).control(control);
            if narrow { row.below() } else { row }.into_any_element()
        };
        let numbers = |id: &'static str,
                       label,
                       all: Vec<u32>,
                       now: u32,
                       name: fn(u32, &App) -> SharedString,
                       set: fn(&mut Settings, u32)| {
            let named = all.iter().map(|n| (SharedString::from(n.to_string()), name(*n, cx)));
            let chosen = nearest(&all, now).to_string();
            let change = move |key: &SharedString, _: &mut Window, cx: &mut App| {
                if let Ok(n) = key.parse() {
                    cx.core().update_settings(|s| set(s, n));
                }
            };
            segmented(id, cx.t(label), named, chosen, change, cx).into_any_element()
        };
        let lines = within(&LINES, self.limits.height);
        let rates = within(&RATES, self.limits.framerate);
        let quality = numbers(
            "lines",
            t::QUALITY,
            lines,
            video.screen_height,
            |n, cx| t::lines(cx.lang(), n).into(),
            |s, n| {
                s.video.screen_height = n;
            },
        );
        let rate = numbers(
            "rate",
            t::RATE,
            rates,
            video.screen_framerate,
            |n, _| n.to_string().into(),
            |s, n| {
                s.video.screen_framerate = n;
            },
        );
        let modes = [("text", t::SHARP), ("motion", t::SMOOTH)].map(|(key, label)| (key.into(), cx.t(label)));
        let motion = |key: &SharedString, _: &mut Window, cx: &mut App| {
            let motion = key.as_ref() == "motion";
            cx.core().update_settings(|s| s.video.screen_motion = motion);
        };
        let mode = if video.screen_motion { "motion" } else { "text" };
        let mode = segmented("priority", cx.t(t::PRIORITY), modes, mode, motion, cx).into_any_element();
        let offer = self.chosen.as_ref().and_then(|source| self.offer(source));
        let detail = match offer.filter(|offer| offer.process.is_some()).map(|offer| offer.application.as_ref()) {
            Some(application) => {
                let name = application.or(offer.map(|offer| &offer.name)).cloned().unwrap_or_default();
                t::sound_of(lang, name).into()
            }
            None => cx.t(t::SOUND_COMPUTER),
        };
        let sound = switch("sound", cx.t(t::SOUND), video.screen_sound, |on, _, cx| {
            let on = *on;
            cx.core().update_settings(|s| s.video.screen_sound = on);
        });
        vec![
            row(t::QUALITY, quality),
            div()
                .type_scale(Type::Small)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(self.best(cx))
                .into_any_element(),
            row(t::RATE, rate),
            row(t::PRIORITY, mode),
            SettingRow::new(cx.t(t::SOUND)).detail(detail).control(sound).into_any_element(),
        ]
    }
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let room = window.viewport_size();
        let width = (f32::from(room.width) - 48.0).clamp(280.0, 560.0);
        let inside = width - 48.0;
        let narrow = inside < 440.0;
        let options = self.options(narrow, cx);
        // What the rest of the dialog leaves, and one row of tiles at least.
        let rest = m.touch_target * if narrow { 9.0 } else { 6.5 } + 190.0;
        let height = (room.height - px(rest)).clamp(px(150.0), px(400.0));
        let choice = self.choice(inside, height, cx);
        let lists = matches!(&self.offers, Some(Ok(offers)) if !offers.chooser);
        let this = cx.weak_entity();
        let kinds = lists.then(|| {
            let kinds =
                [("screens", t::SCREENS), ("windows", t::WINDOWS)].map(|(key, label)| (key.into(), cx.t(label)));
            let now = if self.windows { "windows" } else { "screens" };
            let change = move |key: &SharedString, _: &mut Window, cx: &mut App| {
                let windows = key.as_ref() == "windows";
                let _ = this.update(cx, |this, cx| {
                    if this.windows != windows {
                        this.windows = windows;
                        // Never something that is not in front of the user.
                        this.chosen = this.only_one();
                    }
                    this.scroll.set_offset(Point::default());
                    cx.notify();
                });
            };
            div().flex().child(segmented("kinds", cx.t(t::PICKER), kinds, now, change, cx))
        });
        let trouble = self.codec.map(|missing| {
            let why = VideoEnd::Failed(turbocord_core::video::Error::NoCodec(missing));
            let text = div().flex_1().min_w_0().child(video::end(&why, cx.lang()));
            let row = div()
                .flex()
                .items_center()
                .gap(px(m.gap))
                .p(px(m.gap))
                .rounded(cx.ui().radius(12.0))
                .bg(color(ColorRole::ERROR_CONTAINER))
                .text_color(color(ColorRole::ON_ERROR_CONTAINER))
                .type_scale(Type::Small)
                .child(text);
            match missing {
                Missing::NotDownloaded => {
                    row.child(button("codec", cx.t(t::DOWNLOAD), Emphasis::Filled, cx).on_click(|_, window, cx| {
                        overlay::close(window, cx);
                        codec::offer(video::choose, cx);
                    }))
                }
                Missing::Impossible => row,
            }
        });
        let chooser = matches!(self.chosen, Some(Source::Chooser));
        dialog("picker", cx.t(t::PICKER), |window, cx| _ = overlay::close(window, cx))
            .width(width)
            .content(
                dialog_body()
                    .children(trouble)
                    .children(kinds)
                    .child(choice)
                    .child(div().flex().flex_col().w_full().children(options)),
            )
            .action(
                button("cancel", cx.tr(turbocord_ui::Label::Cancel), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(
                button("share", cx.t(if chooser { t::CHOOSE } else { t::CONFIRM }), Emphasis::Filled, cx)
                    .disabled(self.chosen.is_none() || self.codec.is_some())
                    .on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn only_what_the_server_takes_is_offered() {
        assert_eq!(within(&LINES, 720), [480, 720]);
        assert_eq!(within(&LINES, 100), [480], "what is sent is lowered anyway");
        assert_eq!((nearest(&[480, 720], 1080), nearest(&[480, 720], 100)), (720, 480));
        assert_eq!(nearest(&[15, 30], 30), 30);
    }
}
