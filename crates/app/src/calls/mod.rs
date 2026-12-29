//! Calls in the window: who is in a channel, the panel above our name, the page of a channel.
//! The call itself is in the core, and goes on without any of this.

mod code;
mod page;
mod panel;
mod person;

pub use page::VoicePage;
pub use panel::CallPanel;
pub use person::{Look, PersonView, accept, names_of};

use crate::{
    errors,
    i18n::{Lang, Translate, calls as t},
    overlay,
    shared::{AppExt, act},
    shell,
};
use gpui_kit::{App, SharedString};
use turbocord_core::{
    Error, Key, Snowflake, State,
    audio::{self, DeviceState},
    client::MemberEdit,
    state::CallEnd,
};
use turbocord_model::{ChannelKind, Permissions, VoiceState};

/// Joins a voice channel, leaving the one where we were. What is known to prevent it is said.
pub fn join(channel: Key, cx: &mut App) {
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
    let here = cx.core().read(|s| s.call.as_ref().is_some_and(|call| call.guild == guild));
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
    let name = cx.core().read(|s| s.channel(channel).map(|_| s.channel_name(channel)));
    let why = end(why, cx.lang());
    let text = match name {
        Some(name) => t::ended(cx.lang(), name, why),
        None => why,
    };
    // Whatever happened may be over: a full channel empties, a connection comes back.
    let again = cx.core().read(|s| s.call_refused(channel).is_none());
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
        audio::Error::Other(what) => return t::device(lang, what),
    };
    text.get(lang).to_owned()
}

/// What our own devices prevent during a call.
fn device_trouble(state: &State, lang: Lang) -> Option<SharedString> {
    let trouble = |device: &DeviceState, name: fn(Lang, String) -> String| match device {
        DeviceState::Failed(error) => Some(name(lang, sound(error, lang)).into()),
        DeviceState::Closed | DeviceState::Open(_) => None,
    };
    trouble(&state.sound.microphone, t::microphone).or_else(|| trouble(&state.sound.speakers, t::speakers))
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
