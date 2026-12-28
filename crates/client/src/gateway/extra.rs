use super::GatewayEvent;
use crate::Choice;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, value::RawValue};
use turbocord_model::{Emoji, Event, Snowflake, VoiceState, gateway::ReactionEvent};

#[derive(Clone, PartialEq, Debug)]
pub enum Extra {
    /// Channels that changed in guilds without a subscription, whose messages are not received.
    ChannelUnreads { guild: Snowflake, channels: Vec<ChannelUnread> },
    /// What became of an interaction of ours.
    Interaction { id: Snowflake, nonce: Option<String>, outcome: InteractionOutcome },
    /// Suggestions asked with [`crate::Rest::autocomplete`].
    Autocomplete { nonce: Option<String>, choices: Vec<Choice> },
    /// A form an application wants filled, for [`crate::Rest::submit_modal`].
    Modal {
        id: Snowflake,
        application: Snowflake,
        channel: Snowflake,
        nonce: Option<String>,
        custom_id: String,
        title: String,
        components: Value,
    },
    /// Our note about someone changed.
    Note { user: Snowflake, note: String },
    /// The commands of a guild have to be read again.
    CommandsChanged { guild: Snowflake },
    /// The server ignored a request for members made too soon after another.
    MembersRefused { guild: Snowflake, nonce: Option<String>, retry_after: f64 },
}

#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
pub struct ChannelUnread {
    pub id: Snowflake,
    pub last_message_id: Option<Snowflake>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InteractionOutcome {
    /// Received by the server, the application has not answered yet.
    Pending,
    Done,
    Failed,
}

/// Turns one dispatched event into what the application receives.
pub(super) fn translate(
    name: &str,
    data: Option<&RawValue>,
    out: &mut dyn FnMut(GatewayEvent),
) -> serde_json::Result<()> {
    fn read<T: DeserializeOwned>(data: Option<&RawValue>) -> serde_json::Result<T> {
        serde_json::from_str(data.map_or("null", RawValue::get))
    }
    #[derive(Deserialize)]
    struct Interaction {
        id: Snowflake,
        nonce: Option<String>,
    }
    let interaction = |outcome| {
        let i: Interaction = read(data)?;
        serde_json::Result::Ok(Extra::Interaction { id: i.id, nonce: i.nonce, outcome })
    };

    let extra = match name {
        "CHANNEL_UNREAD_UPDATE" => {
            #[derive(Deserialize)]
            struct Update {
                guild_id: Snowflake,
                channel_unread_updates: Vec<ChannelUnread>,
            }
            let u: Update = read(data)?;
            Extra::ChannelUnreads { guild: u.guild_id, channels: u.channel_unread_updates }
        }
        "PASSIVE_UPDATE_V2" => {
            #[derive(Deserialize)]
            struct Update {
                guild_id: Snowflake,
                #[serde(default)]
                updated_channels: Vec<ChannelUnread>,
                #[serde(default)]
                updated_voice_states: Vec<VoiceState>,
                #[serde(default)]
                removed_voice_states: Vec<Snowflake>,
            }
            let u: Update = read(data)?;
            let guild_id = Some(u.guild_id);
            let left = u.removed_voice_states.into_iter().map(|user_id| VoiceState { user_id, ..Default::default() });
            for state in u.updated_voice_states.into_iter().chain(left) {
                out(GatewayEvent::Event(Event::VoiceStateUpdate(VoiceState { guild_id, ..state })));
            }
            if u.updated_channels.is_empty() {
                return Ok(());
            }
            Extra::ChannelUnreads { guild: u.guild_id, channels: u.updated_channels }
        }
        "MESSAGE_REACTION_ADD_MANY" => {
            #[derive(Deserialize)]
            struct Group {
                users: Vec<Snowflake>,
                emoji: Emoji,
            }
            #[derive(Deserialize)]
            struct Many {
                channel_id: Snowflake,
                message_id: Snowflake,
                guild_id: Option<Snowflake>,
                reactions: Vec<Group>,
            }
            let many: Many = read(data)?;
            for group in many.reactions {
                for user_id in group.users {
                    out(GatewayEvent::Event(Event::MessageReactionAdd(ReactionEvent {
                        user_id,
                        channel_id: many.channel_id,
                        message_id: many.message_id,
                        guild_id: many.guild_id,
                        emoji: group.emoji.clone(),
                    })));
                }
            }
            return Ok(());
        }
        "INTERACTION_CREATE" => interaction(InteractionOutcome::Pending)?,
        "INTERACTION_SUCCESS" => interaction(InteractionOutcome::Done)?,
        "INTERACTION_FAILURE" => interaction(InteractionOutcome::Failed)?,
        "APPLICATION_COMMAND_AUTOCOMPLETE_RESPONSE" => {
            #[derive(Deserialize)]
            struct Response {
                nonce: Option<String>,
                choices: Vec<Choice>,
            }
            let r: Response = read(data)?;
            Extra::Autocomplete { nonce: r.nonce, choices: r.choices }
        }
        "INTERACTION_MODAL_CREATE" => {
            #[derive(Deserialize)]
            struct Application {
                id: Snowflake,
            }
            #[derive(Deserialize)]
            struct Modal {
                id: Snowflake,
                channel_id: Snowflake,
                application: Application,
                nonce: Option<String>,
                custom_id: String,
                title: String,
                components: Value,
            }
            let m: Modal = read(data)?;
            Extra::Modal {
                id: m.id,
                application: m.application.id,
                channel: m.channel_id,
                nonce: m.nonce,
                custom_id: m.custom_id,
                title: m.title,
                components: m.components,
            }
        }
        "USER_NOTE_UPDATE" => {
            #[derive(Deserialize)]
            struct Note {
                id: Snowflake,
                note: String,
            }
            let n: Note = read(data)?;
            Extra::Note { user: n.id, note: n.note }
        }
        "GUILD_APPLICATION_COMMAND_INDEX_UPDATE" => {
            #[derive(Deserialize)]
            struct Changed {
                guild_id: Snowflake,
            }
            Extra::CommandsChanged { guild: read::<Changed>(data)?.guild_id }
        }
        "RATE_LIMITED" => {
            #[derive(Deserialize)]
            struct Meta {
                guild_id: Snowflake,
                nonce: Option<String>,
            }
            #[derive(Deserialize)]
            struct Limited {
                retry_after: f64,
                meta: Meta,
            }
            let l: Limited = read(data)?;
            Extra::MembersRefused { guild: l.meta.guild_id, nonce: l.meta.nonce, retry_after: l.retry_after }
        }
        _ => {
            out(GatewayEvent::Event(Event::parse(name, data)?));
            return Ok(());
        }
    };
    out(GatewayEvent::Extra(extra));
    Ok(())
}
