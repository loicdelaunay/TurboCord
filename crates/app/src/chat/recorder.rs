//! Recording a voice message, in place of the text. The microphone is only open while it says so.

use super::listen::BEAT;
use crate::{
    calls, format,
    i18n::{Text, Translate, calls as c, live as t},
    keys::Escape,
    overlay,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use std::{sync::Arc, time::Duration};
use turbocord_core::{
    audio::{Clip, Progress, RecordState, Recorded, Recorder, Track},
    state::CallStatus,
};
use turbocord_ui::{
    UiExt,
    base::{IconBtn, Tone},
    icons::{Glyph, icon},
    theme::{ColorRole, Type, TypeExt, color, danger},
    wave::{Wave, bars},
};

/// Less is a slip of the hand.
const SHORTEST: Duration = Duration::from_millis(400);
/// Bars of the shape.
const BARS: usize = 40;

/// What the message field does of it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wish {
    Discard,
    Send,
}

/// From the moment the microphone opens until it is sent or deleted.
pub struct Recording {
    stage: Stage,
    beat: Option<Task<()>>,
    focus: FocusHandle,
}

enum Stage {
    Live(Recorder, Progress),
    Done {
        recorded: Recorded,
        /// Ready to be listened to, once asked.
        clip: Option<Arc<Clip>>,
        track: Option<Arc<Track>>,
        /// Why it ended by itself.
        note: Option<Text>,
    },
    /// Nothing can be sent.
    Failed(SharedString),
    /// It left.
    Sent,
}

impl EventEmitter<Wish> for Recording {}

impl Recording {
    /// Opens the microphone.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let stage = match cx.core().record() {
            Ok(recorder) => {
                let progress = recorder.progress(BARS);
                Stage::Live(recorder, progress)
            }
            Err(error) => Stage::Failed(crate::errors::describe(&error, cx.lang())),
        };
        // What plays would be recorded.
        cx.core().listen(None);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut this = Self { stage, beat: None, focus };
        this.watch(cx);
        this
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.focus.focus(window, cx);
    }

    /// Looks at the microphone, or at what plays, for as long as there is something to see.
    fn watch(&mut self, cx: &mut Context<Self>) {
        self.beat = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(BEAT).await;
                if !this.update(cx, Self::look).unwrap_or(false) {
                    return;
                }
            }
        }));
    }

    /// Returns whether to look again.
    fn look(&mut self, cx: &mut Context<Self>) -> bool {
        cx.notify();
        match &mut self.stage {
            Stage::Live(recorder, progress) => {
                *progress = recorder.progress(BARS);
                let note = match &progress.state {
                    RecordState::Opening | RecordState::Recording => return true,
                    RecordState::Full => Some(t::FULL),
                    RecordState::Failed(_) => Some(t::CUT),
                };
                self.finish(note, cx);
                false
            }
            Stage::Done { track: Some(track), .. } => {
                if let Some(error) = track.problem() {
                    overlay::toast(calls::silent(&error, cx.lang()), cx);
                }
                track.is_playing()
            }
            _ => false,
        }
    }

    /// Closes the microphone. What was said waits to be sent.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        if matches!(self.stage, Stage::Live(..)) {
            self.finish(None, cx);
        } else if let Stage::Done { track, .. } = &mut self.stage
            && track.take().is_some()
        {
            cx.core().listen(None);
        }
    }

    fn finish(&mut self, note: Option<Text>, cx: &mut Context<Self>) {
        let Stage::Live(recorder, progress) = std::mem::replace(&mut self.stage, Stage::Sent) else { return };
        self.beat = None;
        self.stage = match (recorder.finish(), &progress.state) {
            (Some(recorded), _) if recorded.duration >= SHORTEST => {
                Stage::Done { recorded, clip: None, track: None, note }
            }
            (_, RecordState::Failed(error)) => {
                let why = calls::sound(error, cx.lang());
                Stage::Failed(c::microphone(cx.lang(), why).into())
            }
            _ => Stage::Failed(cx.t(t::NOT_RECORDED)),
        };
        cx.notify();
    }

    #[cfg(test)]
    pub fn duration(&self) -> std::time::Duration {
        match &self.stage {
            Stage::Live(_, progress) => progress.duration,
            _ => Default::default(),
        }
    }

    pub fn can_send(&self) -> bool {
        match &self.stage {
            Stage::Live(_, progress) => progress.duration >= SHORTEST,
            Stage::Done { .. } => true,
            Stage::Failed(_) | Stage::Sent => false,
        }
    }

    /// What is to be sent, closing the microphone if it is still open.
    pub fn take(&mut self, cx: &mut Context<Self>) -> Option<Recorded> {
        self.stop(cx);
        match std::mem::replace(&mut self.stage, Stage::Sent) {
            Stage::Done { recorded, .. } => Some(recorded),
            other => {
                self.stage = other;
                None
            }
        }
    }

    /// Plays it, pauses, or goes on, from `from` if it is said.
    fn listen(&mut self, from: Option<f32>, cx: &mut Context<Self>) {
        let Stage::Done { recorded, clip, track, .. } = &mut self.stage else { return };
        let clip = match clip {
            Some(clip) => clip.clone(),
            None => match Clip::read(&recorded.file, Duration::MAX) {
                Ok(read) => clip.insert(read).clone(),
                Err(error) => return tracing::error!(%error, "our own recording"),
            },
        };
        let known = track.clone().filter(|track| !track.is_over());
        let current = known.clone().unwrap_or_else(|| Track::new(clip));
        match from {
            Some(from) => current.go_to(current.clip().duration().mul_f32(from)),
            None if known.is_some() => current.pause(!current.is_paused()),
            None => {}
        }
        *track = Some(current.clone());
        cx.core().listen(Some(current));
        self.watch(cx);
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "enter" if self.can_send() => cx.emit(Wish::Send),
            "space" => match &self.stage {
                Stage::Live(..) => self.stop(cx),
                _ => self.listen(None, cx),
            },
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Render for Recording {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let (side, height) = ((m.composer_height - 8.0).min(36.0), m.composer_height * 0.6);
        let button = |id, glyph, label| IconBtn::new(id, glyph, cx.t(label)).size(side).icon_size(m.icon);
        let small =
            |text: SharedString, role| div().flex_none().type_scale(Type::Small).text_color(color(role)).child(text);
        let discard = button("discard", Glyph::Delete, t::DISCARD)
            .tone(Tone::Danger)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(Wish::Discard)));
        let line = div()
            .id("recording")
            .debug_selector(|| "recording".into())
            .key_context("Recording")
            .track_focus(&self.focus)
            // That of the window would mark the channel read.
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(Wish::Discard)))
            .on_key_down(cx.listener(Self::key))
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(m.gap))
            .child(discard);
        let muted = ColorRole::ON_SURFACE_VARIANT;
        match &self.stage {
            Stage::Live(_, progress) => {
                let opening = progress.state == RecordState::Opening;
                // They are not cut off: it is for us to know.
                let heard = cx.core().read(|s| {
                    s.call.as_ref().is_some_and(|call| call.status == CallStatus::Connected) && !s.saved.muted
                });
                let mut recent = progress.recent.clone();
                // New moments come from the right.
                recent.splice(0..0, std::iter::repeat_n(0, BARS - recent.len().min(BARS)));
                let light = div().flex_none().size(px(10.0)).rounded_full().bg(color(danger().0));
                let time =
                    div().flex_none().font_weight(FontWeight::SEMIBOLD).child(format::elapsed(progress.duration));
                line.role(Role::Status)
                    .aria_label(cx.t(t::RECORDING))
                    .when(opening, |d| d.child(small(cx.t(t::OPENING), muted)))
                    .when(!opening, |d| {
                        d.child(light).child(time).child(Wave::new("level", cx.t(t::RECORDING), recent, height))
                    })
                    .when(heard, |d| {
                        d.child(
                            div()
                                .id("heard")
                                .flex()
                                .min_w_0()
                                .items_center()
                                .gap(px(4.0))
                                .text_color(color(ColorRole::WARNING))
                                .tooltip(turbocord_ui::base::tip(cx.t(t::HEARD_IN_CALL)))
                                .child(icon(Glyph::Warning, px(m.icon_small)))
                                .child(div().truncate().type_scale(Type::Small).child(cx.t(t::HEARD_IN_CALL))),
                        )
                    })
                    .child(button("stop", Glyph::Stop, t::STOP).on_click(cx.listener(|this, _, _, cx| this.stop(cx))))
            }
            Stage::Done { recorded, track, note, .. } => {
                let track = track.as_ref().filter(|track| !track.is_over());
                let (glyph, label) = match track {
                    Some(track) if !track.is_paused() => (Glyph::Pause, t::PAUSE),
                    _ => (Glyph::Play, t::LISTEN),
                };
                let position = track.map(|track| track.position());
                let time = match position {
                    Some(at) => format!("{} / {}", format::elapsed(at), format::elapsed(recorded.duration)),
                    None => format::elapsed(recorded.duration),
                };
                let mut wave = Wave::new("wave", cx.t(t::RECORDED), bars(&recorded.waveform, BARS), height);
                if let Some(at) = position {
                    wave = wave.heard(at.as_secs_f32() / recorded.duration.as_secs_f32(), time.clone());
                }
                let this = cx.weak_entity();
                let wave = wave.on_seek(move |to, _, cx| _ = this.update(cx, |this, cx| this.listen(Some(to), cx)));
                line.child(button("listen", glyph, label).on_click(cx.listener(|this, _, _, cx| this.listen(None, cx))))
                    .child(wave)
                    .child(small(time.into(), muted))
                    .children(note.map(|note| div().min_w_0().truncate().child(small(cx.t(note), ColorRole::ERROR))))
            }
            Stage::Failed(why) => line.child(div().min_w_0().text_color(color(ColorRole::ERROR)).child(why.clone())),
            Stage::Sent => line,
        }
    }
}
