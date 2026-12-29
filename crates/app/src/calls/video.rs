//! Screens and cameras of a call, for people: what the buttons do, and the words for what goes wrong.

use super::{codec, picker};
use crate::{
    background,
    i18n::{Lang, Translate, video as t},
    overlay,
    shared::{AppExt, with_window},
};
use gpui_kit::{App, Global, SharedString};
use std::time::{Duration, Instant};
use turbocord_core::{
    Error as CoreError, Key, State,
    audio::share::Why,
    state::{ShareSound, VideoEnd, VideoId},
    video::{Error, Missing, Source},
};

/// A conversation that is being called with the camera: it comes on once we are in the call. Not
/// for ever: a camera must not come on in another call, much later.
#[derive(Default)]
struct Awaited(Option<(Key, Instant)>);

const PATIENCE: Duration = Duration::from_secs(20);

impl Global for Awaited {}

/// What is prevented, said at once. A codec that is missing is offered.
fn refused(error: &CoreError, again: fn(&mut App), cx: &mut App) {
    match error {
        CoreError::Video(why) if why.wants_codec() => codec::offer(again, cx),
        CoreError::Video(why) => overlay::toast(end(why, cx.lang()), cx),
        error => overlay::toast(crate::errors::describe(error, cx.lang()), cx),
    }
}

/// Our camera, on or off.
pub fn toggle_camera(cx: &mut App) {
    if cx.core().read(|s| s.videos.camera.is_some()) {
        let _ = cx.core().turn_camera(None);
    } else {
        turn_on(cx);
    }
}

/// The chosen camera, or the default one. Also changes the one that is on.
pub fn turn_on(cx: &mut App) {
    let video = cx.core().read(|s| s.settings.video.clone());
    if let Err(error) = cx.core().turn_camera(Some((Source::Camera(video.camera.clone()), video.camera()))) {
        refused(&error, turn_on, cx);
    }
}

/// Chooses what to share, or stops.
pub fn toggle_sharing(cx: &mut App) {
    if cx.core().read(|s| s.videos.screen.is_some()) { cx.core().stop_sharing() } else { choose(cx) }
}

/// Opens the choice of what to share, also to share something else.
pub fn choose(cx: &mut App) {
    match cx.core().read(State::sharing_refused) {
        Some(why) => overlay::toast(end(&why, cx.lang()), cx),
        None => with_window(cx, picker::open),
    }
}

pub fn watch(person: Key, cx: &mut App) {
    if let Err(error) = cx.core().watch(person) {
        refused(&error, |_| (), cx);
    }
}

/// Calls the people of a conversation, and shows ourselves once there.
pub fn start_with_camera(channel: Key, cx: &mut App) {
    cx.default_global::<Awaited>().0 = Some((channel, Instant::now()));
    if super::is_in(channel, cx) { follow_call(cx) } else { super::begin(channel, cx) }
}

/// The call changed: a camera may have been waiting for it.
pub fn follow_call(cx: &mut App) {
    let Some((channel, since)) = cx.default_global::<Awaited>().0 else { return };
    if since.elapsed() > PATIENCE {
        return given_up(cx);
    }
    // Neither before the call is ours, nor for another one.
    let ours = cx.core().read(|s| s.call.as_ref().map(|call| (call.channel == channel, call.since.is_some())));
    match ours {
        Some((true, true)) => {
            given_up(cx);
            if cx.core().read(|s| s.videos.camera.is_none()) {
                turn_on(cx);
            }
        }
        Some((true, false)) | None => {}
        Some((false, _)) => given_up(cx),
    }
}

/// There will be no call, or not that one.
pub fn given_up(cx: &mut App) {
    cx.default_global::<Awaited>().0 = None;
}

/// A video is over without us asking for it.
pub fn ended(video: VideoId, why: &VideoEnd, cx: &mut App) {
    let me = cx.core().read(|s| s.instance(video.person.instance).is_some_and(|i| i.me.id == video.person.id));
    if why.wants_codec() && cx.shared().window.is_some() {
        return codec::offer(if video.screen { choose } else { turn_on }, cx);
    }
    let lang = cx.lang();
    let text = match why {
        VideoEnd::NothingShared if !me => t::stopped_sharing(lang, name(video.person, cx)),
        // It ended because we went elsewhere, and not for lack of a call.
        VideoEnd::NoCall if me => moved(video.screen, lang),
        // There is no camera at all, rather than the chosen one.
        VideoEnd::Failed(Error::NoSource) if !video.screen && cx.core().read(|s| s.settings.video.camera.is_none()) => {
            t::ended(lang, t::YOUR_CAMERA.get(lang), t::NO_CAMERA.get(lang))
        }
        why => {
            let what = match (me, video.screen) {
                (true, true) => t::YOUR_SCREEN,
                (true, false) => t::YOUR_CAMERA,
                (false, _) => t::THEIR_SCREEN,
            };
            t::ended(lang, what.get(lang), end(why, lang))
        }
    };
    if !me || !background::video_ended(&text, cx) {
        overlay::toast(text, cx);
    }
}

/// What we show, or were about to, is for the people of another channel.
pub fn moved(screen: bool, lang: Lang) -> String {
    let what = if screen { t::YOUR_SCREEN } else { t::YOUR_CAMERA };
    t::ended(lang, what.get(lang), t::MOVED.get(lang))
}

/// The computer goes to sleep. Whoever opens it again may not be alone, nor think of the call, which
/// comes back by itself: it takes another click to show something.
pub fn asleep(cx: &mut App) {
    given_up(cx);
    if !cx.core().read(|s| s.videos.shows_something()) {
        return;
    }
    cx.core().stop_sharing();
    let _ = cx.core().turn_camera(None);
    let text = cx.t(t::ASLEEP);
    if !background::video_ended(&text, cx) {
        overlay::toast(text, cx);
    }
}

/// Someone of our call, by the name they have there.
pub fn name(person: Key, cx: &App) -> String {
    cx.core().read(|s| {
        let place = s.call.as_ref().map_or(person, |call| call.guild.unwrap_or(call.channel));
        s.user(person).map_or_else(String::new, |user| s.display_name(place, user).to_owned())
    })
}

/// What we are sharing, in a few words.
pub fn sharing(state: &State, lang: Lang) -> Option<SharedString> {
    let sent = state.videos.screen.as_ref()?;
    Some(match (sent.name.as_str(), &sent.source) {
        ("", _) => t::SHARING.get(lang).into(),
        (name, _) => t::sharing(lang, name).into(),
    })
}

/// What is not as it should be with what we show: the sound that does not go with it, or the network.
pub fn trouble(state: &State, lang: Lang) -> Option<SharedString> {
    let videos = &state.videos;
    if videos.screen.iter().chain(&videos.camera).any(|sent| sent.slow) {
        return Some(t::SLOW.get(lang).into());
    }
    match videos.screen.as_ref().map(|sent| &sent.sound) {
        Some(ShareSound::Impossible(Why::Unsupported)) => Some(t::SOUND_UNSUPPORTED.get(lang).into()),
        Some(ShareSound::Impossible(Why::Device(error))) => Some(t::sound(lang, super::sound(error, lang)).into()),
        _ => None,
    }
}

/// Why there is no video.
pub fn end(why: &VideoEnd, lang: Lang) -> String {
    let text = match why {
        VideoEnd::NoCall => t::NO_CALL,
        VideoEnd::Forbidden => t::FORBIDDEN,
        VideoEnd::NothingShared => t::NOTHING_SHARED,
        VideoEnd::Full => t::FULL,
        VideoEnd::NoAnswer => t::NO_ANSWER,
        VideoEnd::Refused => t::REFUSED,
        VideoEnd::Lost => t::LOST,
        VideoEnd::Failed(error) => return failure(error, lang),
    };
    text.get(lang).to_owned()
}

pub fn failure(error: &Error, lang: Lang) -> String {
    let text = match error {
        Error::NoSource => t::NO_SOURCE,
        Error::Refused => t::DENIED,
        Error::Cancelled => t::CANCELLED,
        Error::Busy => t::BUSY,
        Error::Lost => t::SOURCE_LOST,
        Error::NoCodec(Missing::NotDownloaded) => t::NO_CODEC,
        Error::NoCodec(Missing::Impossible) => t::NO_CODEC_AT_ALL,
        Error::Undecodable => t::UNDECODABLE,
        Error::Unsupported => t::UNSUPPORTED,
        Error::NoAnswer => t::SILENT,
        Error::Other(what) => return t::other(lang, what),
    };
    text.get(lang).to_owned()
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_end_is_said_in_words() {
        let failures = [
            Error::NoSource,
            Error::Refused,
            Error::Cancelled,
            Error::Busy,
            Error::Lost,
            Error::NoCodec(Missing::NotDownloaded),
            Error::NoCodec(Missing::Impossible),
            Error::Undecodable,
            Error::Unsupported,
            Error::NoAnswer,
            Error::Other("x".into()),
        ];
        let mut all = vec![
            VideoEnd::NoCall,
            VideoEnd::Forbidden,
            VideoEnd::NothingShared,
            VideoEnd::Full,
            VideoEnd::NoAnswer,
            VideoEnd::Refused,
            VideoEnd::Lost,
        ];
        all.extend(failures.map(VideoEnd::Failed));
        for lang in [Lang::English, Lang::French] {
            let mut said: Vec<_> = all.iter().map(|why| end(why, lang)).collect();
            assert!(said.iter().all(|text| text.ends_with('.')), "{said:?}");
            said.sort();
            said.dedup();
            assert_eq!(said.len(), all.len(), "each one has its own");
        }
    }
}
