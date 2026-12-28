//! The first payload of a session, tens of megabytes for large accounts.

use serde::Deserialize;
use serde_json::{Value, value::RawValue};
use turbocord_model::{Guild, NotificationLevel, VoiceState, gateway::Ready};

/// A guild, with what its shared type leaves out.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct ReadyGuild {
    pub guild: Guild,
    /// For members who did not choose.
    pub default_message_notifications: Option<NotificationLevel>,
    pub voice_states: Vec<VoiceState>,
}

impl ReadyGuild {
    fn read(raw: &RawValue) -> serde_json::Result<Self> {
        let value: Value = serde_json::from_str(raw.get())?;
        let part = |key: &str| value.get(key).or_else(|| value.get("properties")?.get(key));
        Ok(Self {
            default_message_notifications: part("default_message_notifications")
                .and_then(|v| NotificationLevel::deserialize(v).ok()),
            voice_states: part("voice_states").and_then(|v| Vec::deserialize(v).ok()).unwrap_or_default(),
            guild: Guild::normalize(value)?,
        })
    }
}

/// Reads the guilds one by one. As a whole, their generic form would take ten
/// times the size of the text, memory that the allocator rarely gives back.
pub(super) fn read(data: Option<&RawValue>) -> serde_json::Result<(Box<Ready>, Vec<Option<ReadyGuild>>)> {
    #[derive(Deserialize)]
    struct Outline<'a> {
        #[serde(borrow)]
        guilds: Option<&'a RawValue>,
    }
    let text = data.map_or("null", RawValue::get);
    let Some(list) = serde_json::from_str::<Outline>(text)?.guilds.map(RawValue::get) else {
        return Ok((serde_json::from_str(text)?, Vec::new()));
    };
    let guilds = Option::<Vec<&RawValue>>::deserialize(&mut serde_json::Deserializer::from_str(list))?;
    let guilds = guilds.unwrap_or_default().into_iter().map(|raw| {
        // One guild must not hide the others.
        ReadyGuild::read(raw)
            .inspect_err(|e| tracing::warn!(line = e.line(), column = e.column(), "guild not understood"))
            .ok()
    });
    let guilds = guilds.collect();
    // `list` is a part of `text`: everything around it is read as usual.
    let start = list.as_ptr() as usize - text.as_ptr() as usize;
    let rest = [&text[..start], "[]", &text[start + list.len()..]].concat();
    Ok((serde_json::from_str(&rest)?, guilds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guilds_are_read_apart() {
        let read = |json: &str| read(Some(serde_json::from_str(json).unwrap())).unwrap();
        let (ready, guilds) = read(
            r#"{"v":9,"guilds":[
                {"id":"1","properties":{"name":"a","default_message_notifications":1}},
                {"id":"no"},
                {"id":"3","name":"c","voice_states":[{"user_id":"5","channel_id":"6"}],"default_message_notifications":null}
            ],"session_id":"s"}"#,
        );
        assert_eq!((ready.v, ready.session_id.as_str(), ready.guilds.len()), (9, "s", 0));
        let [Some(a), None, Some(c)] = guilds.as_slice() else { panic!("{guilds:?}") };
        assert_eq!((a.guild.name.as_str(), c.guild.name.as_str()), ("a", "c"));
        assert_eq!(
            (a.default_message_notifications, c.default_message_notifications),
            (Some(NotificationLevel::Mentions), None)
        );
        assert_eq!(c.voice_states.len(), 1);
        assert_eq!(read(r#"{"v":9}"#).1.len(), 0);
    }
}
