//! Messages written by the server: who, then what they did.

use super::rows::Row;
use crate::i18n::{Lang, Text, system as t};
use turbocord_core::{Key, State};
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
        MessageKind::Call => plain(Glyph::Voice, t::CALL),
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
