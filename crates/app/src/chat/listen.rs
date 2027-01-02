//! Listening to the voice messages received, where they are. One at a time, whatever shows it.

use crate::{
    calls, files, format,
    i18n::{Translate, chat as t, live},
    overlay,
    shared::AppExt,
};
use base64::{Engine, prelude::BASE64_STANDARD};
use gpui_kit::{prelude::*, *};
use std::{sync::Arc, time::Duration};
use turbocord_core::{
    Snowflake,
    audio::{Clip, Track},
};
use turbocord_model::Attachment;
use turbocord_ui::{content::AudioCard, icons::Glyph};

/// No voice message is longer.
const LONGEST: Duration = Duration::from_secs(3600);
/// Nor heavier: an hour at twice the usual quality.
const HEAVIEST: u64 = 32 << 20;
/// How often what was heard is drawn.
pub const BEAT: Duration = Duration::from_millis(80);

/// The one being listened to.
#[derive(Default)]
struct Player {
    /// The file, whatever its address becomes.
    file: Option<Snowflake>,
    state: State,
}

#[derive(Default)]
enum State {
    #[default]
    Nothing,
    Loading(#[allow(dead_code, reason = "dropping it gives up")] Task<()>),
    Ready(Arc<Track>, #[allow(dead_code, reason = "dropping it stops the drawings")] Option<Task<()>>),
}

struct Shared(Entity<Player>);

impl Global for Shared {}

fn player(cx: &mut App) -> Entity<Player> {
    if let Some(known) = cx.try_global::<Shared>() {
        return known.0.clone();
    }
    let player = cx.new(|_| Player::default());
    cx.set_global(Shared(player.clone()));
    player
}

/// What a card shows of its own file.
#[derive(Clone, Copy, PartialEq)]
enum Heard {
    Not,
    Loading,
    At { position: Duration, paused: bool },
}

impl Player {
    fn heard(&self, file: Snowflake) -> Heard {
        match &self.state {
            _ if self.file != Some(file) => Heard::Not,
            State::Nothing => Heard::Not,
            State::Loading(_) => Heard::Loading,
            State::Ready(track, _) if track.is_over() => Heard::Not,
            State::Ready(track, _) => Heard::At { position: track.position(), paused: track.is_paused() },
        }
    }

    /// Plays, pauses, or goes on.
    fn press(&mut self, file: &Attachment, cx: &mut Context<Self>) {
        match (self.heard(file.id), &self.state) {
            (Heard::At { paused, .. }, State::Ready(track, _)) => {
                track.pause(!paused);
                self.follow(track.clone(), cx);
            }
            (Heard::Loading, _) => (self.file, self.state) = (None, State::Nothing),
            _ => self.load(file, None, cx),
        }
        cx.notify();
    }

    fn seek(&mut self, file: &Attachment, to: f32, cx: &mut Context<Self>) {
        match (self.heard(file.id), &self.state) {
            (Heard::At { .. }, State::Ready(track, _)) => {
                track.go_to(track.clip().duration().mul_f32(to));
                cx.core().listen(Some(track.clone()));
            }
            (Heard::Loading, _) => {}
            _ => self.load(file, Some(to), cx),
        }
        cx.notify();
    }

    fn load(&mut self, file: &Attachment, from: Option<f32>, cx: &mut Context<Self>) {
        // Silence meanwhile, rather than the former one.
        cx.core().listen(None);
        let Some(downloads) = cx.try_global::<files::Downloader>().map(|d| d.downloads.clone()) else { return };
        let (id, url) = (file.id, file.url.clone());
        self.file = Some(id);
        self.state = State::Loading(cx.spawn(async move |this, cx| {
            let read = async {
                let file = downloads.bytes(url.clone(), HEAVIEST).await?;
                let read = cx.background_spawn(async move { Clip::read(&file, LONGEST) });
                anyhow::Ok(read.await?)
            };
            let read = read.await;
            let _ = this.update(cx, |this, cx| {
                match read {
                    Ok(clip) => {
                        let track = Track::new(clip);
                        if let Some(from) = from {
                            track.go_to(track.clip().duration().mul_f32(from));
                        }
                        this.follow(track, cx);
                    }
                    Err(error) => {
                        tracing::info!("voice message not played: {error:#}");
                        (this.file, this.state) = (None, State::Nothing);
                        overlay::toast_with(cx.t(live::UNREADABLE), cx.t(live::OPEN_OUTSIDE), cx, move |_, cx| {
                            turbocord_ui::open_link(&url, cx);
                        });
                    }
                }
                cx.notify();
            });
        }));
    }

    /// Gives a track to the speakers, and draws how far it is for as long as it goes on.
    fn follow(&mut self, track: Arc<Track>, cx: &mut Context<Self>) {
        cx.core().listen(Some(track.clone()));
        let beat = (!track.is_paused()).then(|| {
            let track = track.clone();
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(BEAT).await;
                    let over = track.is_over() || track.is_paused();
                    let said = this.update(cx, |_, cx| {
                        if let Some(error) = track.problem() {
                            overlay::toast(calls::silent(&error, cx.lang()), cx);
                        }
                        cx.notify();
                    });
                    if over || said.is_err() {
                        return;
                    }
                }
            })
        });
        self.state = State::Ready(track, beat);
    }
}

/// A voice message that was received, or is on its way.
#[derive(IntoElement)]
pub struct VoiceMessage {
    file: Attachment,
    /// Its weight, and what it is.
    detail: SharedString,
}

impl VoiceMessage {
    pub fn new(file: Attachment, detail: impl Into<SharedString>) -> Self {
        Self { file, detail: detail.into() }
    }
}

impl RenderOnce for VoiceMessage {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = ("voice-message", self.file.id.0);
        let view = window.use_keyed_state(id, cx, |_, cx| Card::new(self.file.clone(), cx));
        view.update(cx, |card, _| (card.file, card.detail) = (self.file, self.detail));
        view
    }
}

/// Drawn alone while it plays.
struct Card {
    file: Attachment,
    detail: SharedString,
    wave: Vec<u8>,
    heard: Heard,
    _player: Subscription,
}

impl Card {
    fn new(file: Attachment, cx: &mut Context<Self>) -> Self {
        let player = player(cx);
        let follow = cx.observe(&player, |this, player, cx| {
            let heard = player.read(cx).heard(this.file.id);
            if heard != this.heard {
                this.heard = heard;
                cx.notify();
            }
        });
        let wave = file.waveform.as_deref().map(waveform).unwrap_or_default();
        let heard = player.read(cx).heard(file.id);
        Self { file, detail: SharedString::default(), wave, heard, _player: follow }
    }
}

impl Render for Card {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let length = Duration::from_secs_f64(self.file.duration_secs.unwrap_or(0.0).clamp(0.0, 86_400.0));
        let (glyph, hint, detail, heard) = match self.heard {
            Heard::Not => (Glyph::Play, live::LISTEN, self.detail.clone(), None),
            Heard::Loading => (Glyph::Pause, live::PAUSE, cx.t(live::LOADING), Some(0.0)),
            Heard::At { position, paused } => {
                let (glyph, hint) = if paused { (Glyph::Play, live::LISTEN) } else { (Glyph::Pause, live::PAUSE) };
                let text = format!("{} / {}", format::elapsed(position), format::elapsed(length.max(position)));
                let part = position.as_secs_f32() / length.as_secs_f32().max(0.1);
                (glyph, hint, text.into(), Some(part))
            }
        };
        let file = self.file.clone();
        let (pressed, moved, saved) = (file.clone(), file.clone(), file.clone());
        let card = AudioCard::new("card", cx.t(t::VOICE_MESSAGE), detail, cx.t(hint))
            .wave(self.wave.clone())
            .glyph(glyph)
            .heard(heard);
        // Not there yet: it is on its way.
        if file.url.is_empty() {
            return card;
        }
        card.on_open(move |_, _, cx| player(cx).update(cx, |player, cx| player.press(&pressed, cx)))
            .on_seek(move |to, _, cx| player(cx).update(cx, |player, cx| player.seek(&moved, to, cx)))
            .on_download(move |_, _, cx| files::save_as(saved.url.clone(), &saved.filename, cx))
    }
}

/// The shape of a voice message, or nothing if it is something else.
pub fn waveform(text: &str) -> Vec<u8> {
    const MAX: usize = 1024;
    if text.len() > MAX { Vec::new() } else { BASE64_STANDARD.decode(text).unwrap_or_default() }
}

#[cfg(test)]
mod tests {
    use super::waveform;

    #[test]
    fn shapes_of_voice_messages() {
        assert_eq!(waveform("AP8Q/w=="), [0, 255, 16, 255]);
        assert_eq!(waveform("AP8="), [0, 255]);
        assert!(waveform("not base64!").is_empty() && waveform("").is_empty());
    }
}
