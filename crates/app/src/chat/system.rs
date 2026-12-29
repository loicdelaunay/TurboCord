//! Messages written by the server: who, then what they did.

use super::rows::{Row, written_at};
use crate::{
    format,
    i18n::{Lang, Text, calls, system as t},
};
use turbocord_core::{Key, State, clock};
use turbocord_model::{Message, MessageKind};
use turbocord_ui::icons::Glyph;

/// The icon and the sentence that follows the name of the author, or `None` for
/// a message written by someone.
pub fn describe(state: &State, channel: Key, message: &Message, lang: Lang) -> Option<(Glyph, String)> {
    let plain = |glyph, text: Text| Some((glyph, text.get(lang).to_owned()));
    let first_mention = || {
        let user = message.mentions.first();
        user.map_or_else(|| "…".to_owned(), |u| state.display_name(channel, u).to_owned())
    };
    let boost = |level: u8| Some((Glyph::StarFill, t::boost_level(lang, level)));
    match message.kind {
        MessageKind::Default
        | MessageKind::Reply
        | MessageKind::ChatInputCommand
        | MessageKind::ContextMenuCommand
        // Shows the message the thread was started from.
        | MessageKind::ThreadStarterMessage => None,
        MessageKind::RecipientAdd => Some((Glyph::PersonAdd, t::added(lang, first_mention()))),
        MessageKind::RecipientRemove if message.mentions.first().is_none_or(|u| u.id == message.author.id) => {
            plain(Glyph::Logout, t::LEFT)
        }
        MessageKind::RecipientRemove => Some((Glyph::Logout, t::removed(lang, first_mention()))),
        MessageKind::Call => Some(call(state, channel, message, lang)),
        MessageKind::ChannelNameChange => Some((Glyph::Edit, t::renamed(lang, &message.content))),
        MessageKind::ChannelIconChange => plain(Glyph::Image, t::ICON),
        MessageKind::ChannelPinnedMessage => plain(Glyph::Pin, t::PINNED),
        MessageKind::UserJoin => plain(Glyph::PersonAdd, t::JOINED),
        MessageKind::GuildBoost => match message.content.parse::<u32>() {
            Ok(times) if times > 1 => Some((Glyph::StarFill, t::boost_times(lang, times))),
            _ => plain(Glyph::StarFill, t::BOOST),
        },
        MessageKind::GuildBoostTier1 => boost(1),
        MessageKind::GuildBoostTier2 => boost(2),
        MessageKind::GuildBoostTier3 => boost(3),
        MessageKind::ChannelFollowAdd => Some((Glyph::Announcement, t::followed(lang, &message.content))),
        MessageKind::ThreadCreated => Some((Glyph::Thread, t::thread(lang, &message.content))),
        MessageKind::AutoModerationAction => plain(Glyph::Shield, t::AUTOMOD),
        MessageKind::PollResult => {
            // The answer is an embed made of fields.
            let fields = message.embeds.iter().flat_map(|e| &e.fields);
            let question = fields.clone().find(|f| f.name == "poll_question_text").map_or("…", |f| &f.value);
            let winner = fields.clone().find(|f| f.name == "victor_answer_text").map(|f| f.value.as_str());
            let text = match winner {
                Some(winner) => format!("{question} — {winner}"),
                None => question.to_owned(),
            };
            Some((Glyph::CheckCircle, t::poll_result(lang, text)))
        }
        MessageKind::Unknown(_) => plain(Glyph::Info, t::UNKNOWN),
    }
}

/// How a call went: it goes on, it lasted, or it was missed.
fn call(state: &State, channel: Key, message: &Message, lang: Lang) -> (Glyph, String) {
    let me = state.instance(channel.instance).map(|i| i.me.id);
    let over =
        message.call.as_deref().and_then(|call| Some((call, clock::parse_iso(call.ended_timestamp.as_deref()?)?)));
    let Some((call, end)) = over else { return (Glyph::Call, t::CALL.get(lang).to_owned()) };
    let there = |user| call.participants.contains(&user);
    if call.participants.len() < 2 && me == Some(message.author.id) {
        return (Glyph::CallEnd, t::CALL_UNANSWERED.get(lang).to_owned());
    }
    if me.is_some_and(|me| !there(me)) {
        return (Glyph::CallEnd, t::CALL_MISSED.get(lang).to_owned());
    }
    let lasted = end.saturating_sub(written_at(message)) / 60_000;
    let text = if lasted == 0 {
        t::CALL_SHORT.get(lang).to_owned()
    } else {
        t::call_lasted(lang, format::duration(lasted * 60))
    };
    (Glyph::Call, text)
}

/// The button of the message of a call: to join it, or to call when it had no answer. `None` when
/// there is nothing to do, or when we are in it.
pub fn call_button(state: &State, channel: Key, message: &Message) -> Option<Text> {
    let call = message.call.as_deref().filter(|_| message.kind == MessageKind::Call)?;
    let going_on = state.private_call(channel);
    if state.call.as_ref().is_some_and(|ours| ours.channel == channel) || state.call_refused(channel).is_some() {
        return None;
    }
    if call.ended_timestamp.is_none() {
        // One whose end was not told, by a server that stopped, leads nowhere.
        return going_on.filter(|on| on.message == Some(message.id)).map(|_| calls::JOIN);
    }
    let me = state.instance(channel.instance)?.me.id;
    if going_on.is_some() {
        None
    } else if !call.participants.contains(&me) {
        Some(calls::CALL_BACK)
    } else {
        (call.participants.len() < 2 && message.author.id == me).then_some(calls::CALL_AGAIN)
    }
}

/// Where a click on such a message leads: the pinned message, the thread.
pub fn target(row: &Row, channel: Key) -> Option<(Key, Option<turbocord_core::Snowflake>)> {
    let message = &row.item.message;
    let reference = message.message_reference.as_ref()?;
    match message.kind {
        MessageKind::ChannelPinnedMessage | MessageKind::PollResult => Some((channel, Some(reference.message_id?))),
        MessageKind::ThreadCreated => Some((channel.with(reference.channel_id?), None)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use turbocord_core::{InstanceId, Snowflake};
    use turbocord_model::User;

    #[test]
    fn every_kind_has_a_sentence_in_both_languages() {
        let state = State::default();
        let channel = Key::new(InstanceId(1), Snowflake(1));
        let user = |id, name: &str| User { id: Snowflake(id), username: name.into(), ..Default::default() };
        let written = [0, 19, 20, 21, 23];
        for code in 0..=60 {
            let message = Message {
                kind: MessageKind::from_code(code),
                author: user(1, "ana"),
                mentions: vec![user(2, "bob")],
                content: "3".into(),
                ..Default::default()
            };
            for lang in [Lang::English, Lang::French] {
                let found = describe(&state, channel, &message, lang);
                assert_eq!(found.is_none(), written.contains(&code), "{code}");
                assert!(found.is_none_or(|(_, text)| !text.is_empty() && !text.contains('{')));
            }
        }
    }

    #[test]
    fn a_call_says_how_it_went() {
        let state = State::default();
        let channel = Key::new(InstanceId(1), Snowflake(1));
        let said = |minutes: Option<u64>, people: &[u64]| {
            let start = Snowflake::from_timestamp_ms(1_700_000_000_000);
            let ended = minutes.map(|m| clock::to_iso(start.timestamp_ms() + m * 60_000 + 5_000));
            let call = turbocord_model::MessageCall {
                participants: people.iter().copied().map(Snowflake).collect(),
                ended_timestamp: ended,
            };
            let message = Message {
                id: start,
                timestamp: clock::to_iso(start.timestamp_ms()),
                kind: MessageKind::Call,
                call: Some(Box::new(call)),
                ..Default::default()
            };
            (describe(&state, channel, &message, Lang::English).unwrap().1, call_button(&state, channel, &message))
        };
        assert_eq!(said(None, &[1]).0, "started a call.");
        assert_eq!(said(Some(0), &[1, 2]).0, "started a call that lasted less than a minute.");
        assert_eq!(said(Some(125), &[1, 2]).0, "started a call that lasted 2 h 5 min.");
        // Of a conversation that is not known.
        assert_eq!(said(Some(1), &[1]).1, None);
    }

    #[test]
    fn leaving_a_group_is_not_being_removed() {
        let state = State::default();
        let channel = Key::new(InstanceId(1), Snowflake(1));
        let ana = User { id: Snowflake(1), username: "ana".into(), ..Default::default() };
        let mut message = Message {
            kind: MessageKind::RecipientRemove,
            author: ana.clone(),
            mentions: vec![ana],
            ..Default::default()
        };
        let text = |m: &Message| describe(&state, channel, m, Lang::English).unwrap().1;
        assert_eq!(text(&message), t::LEFT.en);
        message.mentions[0] = User { id: Snowflake(2), username: "bob".into(), ..Default::default() };
        assert_eq!(text(&message), "removed bob from the group.");
    }
}
