//! Calls in the window: who is in a channel, the panel above our name, the page of a channel, who
//! calls us.
//! The call itself is in the core, and goes on without any of this.

pub mod cinema;
mod code;
pub mod codec;
mod incoming;
pub mod mini;
mod page;
mod panel;
mod peek;
mod person;
mod picker;
pub mod show;
pub mod stream;
mod strip;
pub mod video;

pub use incoming::{IncomingCalls, first as first_incoming};
pub use page::VoicePage;
pub use panel::CallPanel;
pub use peek::init as init_previews;
#[cfg(test)]
pub use person::is_movable;
pub use person::{Look, PersonView, accept, names_of};
pub use strip::Strip;

use crate::{
    background, errors,
    i18n::{Lang, Text, Translate, calls as t, video as i18n_video},
    interface,
    overlay::{self, Confirm},
    shared::{AppExt, act, act_then, with_window},
    shell,
    voice::talk::TalkKey,
};
use gpui_kit::{App, SharedString};
use turbocord_core::{
    Error, Key, Location, Snowflake, State,
    audio::{self, Activation, DeviceState},
    client::MemberEdit,
    state::{CallEnd, Connection},
};
use turbocord_model::{ChannelKind, Permissions, VoiceState};
use turbocord_ui::{channels::VoiceMark, icons::Glyph, theme::ColorRole};

/// Joins a voice channel or the call of a conversation, leaving the one where we were. What is known
/// to prevent it is said.
pub fn join(channel: Key, cx: &mut App) {
    // Of a video call that never began: this one was not asked for with the camera.
    video::given_up(cx);
    once_agreed(channel, cx, enter);
}

/// Calls the people of a conversation, or joins them if there is a call already.
pub fn start(channel: Key, cx: &mut App) {
    video::given_up(cx);
    begin(channel, cx);
}

fn begin(channel: Key, cx: &mut App) {
    once_agreed(channel, cx, |channel, cx| {
        if cx.core().read(|s| s.instance(channel.instance).is_some_and(|i| i.connection != Connection::Online)) {
            return overlay::toast(cx.t(t::AWAY), cx);
        }
        act(cx, |core| async move { core.start_call(channel).await });
    });
}

/// Calls someone, in the conversation with them, which opens.
pub fn call(person: Key, cx: &mut App) {
    act_then(cx, |core| async move { core.open_private_channel(person.instance, vec![person.id]).await }, start);
}

/// Answers a call, and shows its conversation, whatever covers the window.
pub fn answer(channel: Key, cx: &mut App) {
    with_window(cx, move |window, cx| {
        let mut free = false;
        shell::with_shell(window, cx, |shell, window, cx| free = shell.uncover(window, cx));
        // Changes that are not saved keep their page: the call does not wait for them.
        if free {
            cx.core().reveal(Location::Channel(channel));
        }
    });
    join(channel, cx);
}

pub fn decline(channel: Key, cx: &mut App) {
    act(cx, |core| async move { core.refuse_call(channel).await });
}

fn once_agreed(channel: Key, cx: &mut App, go: fn(Key, &mut App)) {
    if !goes_around_proxy(channel, cx) || obstacle(channel, cx).is_some() {
        return go(channel, cx);
    }
    let question =
        Confirm { title: cx.t(t::PROXY), text: cx.t(t::PROXY_DETAIL), action: cx.t(t::JOIN_ANYWAY), danger: false };
    with_window(cx, move |window, cx| {
        overlay::confirm(question, window, cx, move |_, cx| {
            interface::update(cx, |i| i.direct_calls_told = true);
            go(channel, cx);
        });
    });
}

/// Whether the sound would show an address that the user hides behind a proxy, without knowing it.
/// The calls of our own server follow the proxy.
fn goes_around_proxy(channel: Key, cx: &App) -> bool {
    !interface::read(cx.core()).direct_calls_told
        && cx.core().read(|s| {
            let endpoints = s.instance(channel.instance).map(|i| &i.config.endpoints);
            endpoints.is_some_and(|e| e.quirks.official && e.is_behind_proxy())
        })
}

fn enter(channel: Key, cx: &mut App) {
    let Err(e) = cx.core().join_call(channel) else { return };
    // Its own page says it already.
    let shown = shell::active_channel(cx) == Some(channel) && obstacle(channel, cx).is_some();
    if !shown || matches!(e, Error::LoggedOut) {
        overlay::toast(refusal(channel, &e, cx), cx);
    }
}

/// Whether our call is, or is about to be, in this channel.
pub fn is_in(channel: Key, cx: &App) -> bool {
    cx.core().read(|s| s.call.as_ref().is_some_and(|call| call.channel == channel))
}

fn refusal(channel: Key, error: &Error, cx: &App) -> SharedString {
    match error {
        // A connection that is coming back is no log out.
        Error::LoggedOut => cx.t(t::AWAY),
        Error::Call(CallEnd::Gone) if is_stage(channel, cx) => cx.t(t::STAGE),
        error => errors::describe(error, cx.lang()),
    }
}

fn is_stage(channel: Key, cx: &App) -> bool {
    cx.core().read(|s| s.channel(channel).is_some_and(|c| c.kind == ChannelKind::Stage))
}

/// Why a channel cannot be joined now, as far as we know.
fn obstacle(channel: Key, cx: &App) -> Option<SharedString> {
    let why = cx.core().read(|s| s.call_refused(channel))?;
    Some(refusal(channel, &why.into(), cx))
}

/// Our microphone, in a call or for the next one. It is off too while we are deafened.
pub fn toggle_microphone(cx: &App) {
    let off = cx.core().read(|s| s.saved.muted || s.saved.deafened);
    cx.core().mute_self(!off);
}

pub fn toggle_sound(cx: &App) {
    let off = cx.core().read(|s| s.saved.deafened);
    cx.core().deafen_self(!off);
}

/// Someone silenced or deafened by a moderator, for everybody.
pub fn silence(guild: Key, user: Snowflake, edit: MemberEdit, cx: &mut App) {
    act(cx, |core| async move { core.edit_member(guild, user, edit, String::new()).await });
}

/// Moves someone to another channel of their guild, or out of the call.
pub fn move_to(guild: Key, user: Snowflake, channel: Option<Snowflake>, cx: &mut App) {
    // Going somewhere by ourselves asks nobody.
    let me = cx.core().read(|s| s.instance(guild.instance).is_some_and(|i| i.me.id == user));
    let here = cx.core().read(|s| s.call.as_ref().is_some_and(|call| call.guild == Some(guild)));
    match channel {
        Some(channel) if me && here => join(guild.with(channel), cx),
        None if me && here => cx.core().leave_call(),
        channel => silence(guild, user, MemberEdit { channel_id: Some(channel), ..Default::default() }, cx),
    }
}

/// Where someone is, and what we may do about it there.
pub fn place_of(state: &State, guild: Key, user: Snowflake) -> Option<(VoiceState, Permissions)> {
    let place = state.guild(guild)?.voice.get(&user)?;
    Some((place.clone(), state.permissions(guild.with(place.channel_id?))))
}

/// What a conversation with a call shows in the lists.
pub fn mark(state: &State, channel: Key, lang: Lang) -> Option<VoiceMark> {
    let call = state.private_call(channel)?;
    let (glyph, label, role) = if state.call.as_ref().is_some_and(|call| call.channel == channel) {
        (Glyph::Voice, t::IN_CALL, ColorRole::SUCCESS)
    } else if state.incoming().iter().any(|call| call.channel == channel) {
        (Glyph::Call, t::CALLS_YOU, ColorRole::SUCCESS)
    } else if call.people.is_empty() {
        return None;
    } else {
        (Glyph::Voice, t::CALL_GOING_ON, ColorRole::ON_SURFACE_VARIANT)
    };
    let me = state.instance(channel.instance).map(|i| i.me.id);
    let shares = call.people.values().any(|v| v.self_stream && Some(v.user_id) != me);
    let (glyph, label) = if shares { (Glyph::ScreenShare, i18n_video::LIVE_DETAIL) } else { (glyph, label) };
    Some(VoiceMark { glyph, label: label.get(lang).into(), role })
}

/// How many people there are, and how many there can be when there is a limit.
pub fn count(state: &State, channel: Key) -> Option<SharedString> {
    let info = state.channel(channel).filter(|c| c.kind == ChannelKind::Voice)?;
    let limit = info.user_limit.filter(|n| *n > 0)?;
    let guild = state.guild(state.guild_of(channel)?)?;
    let there = guild.voice.values().filter(|v| v.channel_id == Some(channel.id)).count();
    Some(format!("{there}/{limit}").into())
}

/// The call ended without us asking for it.
pub fn ended(channel: Key, why: &CallEnd, cx: &mut App) {
    video::given_up(cx);
    let gone = matches!(why, CallEnd::Gone);
    let private = cx.core().read(|s| s.channel(channel).is_some_and(|c| c.kind.is_dm()));
    // One that is gone may still be known for a moment, or not any more: said in the same way.
    let name = cx.core().read(|s| s.channel(channel).filter(|_| !gone).map(|_| s.channel_name(channel)));
    let why = end(why, cx.lang());
    let text = match name {
        Some(name) => t::ended(cx.lang(), name, why),
        None => why,
    };
    if background::call_ended(&text, cx) {
        return;
    }
    // Whatever happened may be over: a full channel empties, a connection comes back.
    let open = |s: &State| !private || s.private_call(channel).is_some();
    let again = cx.core().read(|s| s.call_refused(channel).is_none() && open(s));
    if again {
        overlay::toast_with(text, cx.t(t::JOIN_AGAIN), cx, move |_, cx| join(channel, cx));
    } else {
        overlay::toast(text, cx);
    }
}

/// Why there is no call, for people.
pub fn end(why: &CallEnd, lang: Lang) -> String {
    let text = match why {
        CallEnd::Forbidden => t::FORBIDDEN,
        CallEnd::Full => t::FULL,
        CallEnd::Gone => t::GONE,
        CallEnd::NoAnswer => t::NO_ANSWER,
        CallEnd::Disconnected => t::DISCONNECTED,
        CallEnd::Over => t::OVER,
        CallEnd::CannotCall => t::CANNOT_CALL,
        CallEnd::Elsewhere => t::ELSEWHERE,
        CallEnd::Unencrypted => t::UNENCRYPTED,
        CallEnd::Incompatible => t::INCOMPATIBLE,
        CallEnd::Refused(code) => return t::refused(lang, code),
        CallEnd::NoRoute => t::NO_ROUTE,
        CallEnd::Lost => t::LOST,
        CallEnd::NoSound(error) => return sound(error, lang),
    };
    text.get(lang).to_owned()
}

/// What is wrong with a device, or with all of them.
pub fn sound(error: &audio::Error, lang: Lang) -> String {
    let text = match error {
        audio::Error::NoDevice => t::NO_DEVICE,
        audio::Error::Refused => t::DEVICE_REFUSED,
        audio::Error::Busy => t::DEVICE_BUSY,
        audio::Error::Lost => t::DEVICE_LOST,
        audio::Error::NoAnswer => t::DEVICE_SILENT,
        audio::Error::Other(what) => return t::device(lang, what),
    };
    text.get(lang).to_owned()
}

/// The key without which we are not heard, or that there is none. `None` when no key is needed.
fn key_to_hold(state: &State, lang: Lang) -> Option<Result<String, Text>> {
    let voice = &state.settings.voice;
    let needed = matches!(voice.sound.activation, Activation::PushToTalk { .. });
    let key = || voice.talk_key.as_deref().and_then(TalkKey::parse);
    needed.then(|| key().map(|key| key.label(lang)).ok_or(t::NO_KEY))
}

/// What our own side prevents during a call.
fn own_trouble(state: &State, lang: Lang) -> Option<SharedString> {
    let trouble = |device: &DeviceState, name: fn(Lang, String) -> String| match device {
        DeviceState::Failed(error) => Some(name(lang, sound(error, lang)).into()),
        DeviceState::Closed | DeviceState::Open(_) => None,
    };
    trouble(&state.sound.microphone, t::microphone).or_else(|| trouble(&state.sound.speakers, t::speakers)).or_else(
        || match key_to_hold(state, lang) {
            Some(Err(why)) if !state.saved.muted && !state.saved.deafened => Some(why.get(lang).into()),
            _ => None,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_end_is_said_in_words() {
        use audio::Error as E;
        let all = [
            CallEnd::Forbidden,
            CallEnd::Full,
            CallEnd::Gone,
            CallEnd::NoAnswer,
            CallEnd::Disconnected,
            CallEnd::Over,
            CallEnd::CannotCall,
            CallEnd::Elsewhere,
            CallEnd::Unencrypted,
            CallEnd::Incompatible,
            CallEnd::Refused(4016),
            CallEnd::NoRoute,
            CallEnd::Lost,
            CallEnd::NoSound(E::NoDevice),
            CallEnd::NoSound(E::Refused),
            CallEnd::NoSound(E::Busy),
            CallEnd::NoSound(E::Lost),
            CallEnd::NoSound(E::NoAnswer),
            CallEnd::NoSound(E::Other("x".into())),
        ];
        for lang in [Lang::English, Lang::French] {
            let mut said: Vec<_> = all.iter().map(|why| end(why, lang)).collect();
            assert!(said.iter().all(|text| text.ends_with('.')), "{said:?}");
            said.sort();
            said.dedup();
            assert_eq!(said.len(), all.len(), "each one has its own");
        }
    }
}
