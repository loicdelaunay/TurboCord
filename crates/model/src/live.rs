//! What lives in voice channels besides the voices: their status, the soundboard, stages. **(U)**
//! marks what is only known from unofficial documentation.

use crate::{Emoji, Snowflake, User, entity::null_default};
use serde::{Deserialize, Serialize};

fn full() -> f32 {
    1.0
}

/// A short sound that anyone may play in a call.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundboardSound {
    /// Small numbers for those that come with Discord.
    pub sound_id: Snowflake,
    pub name: String,
    /// From 0 to 1.
    #[serde(default = "full")]
    pub volume: f32,
    /// One of these two at most.
    pub emoji_id: Option<Snowflake>,
    pub emoji_name: Option<String>,
    /// Absent for those of everybody.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guild_id: Option<Snowflake>,
    /// `false` when its guild lost what allowed it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub available: Option<bool>,
    /// Who added it, in answers to those who manage them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<User>,
}

impl SoundboardSound {
    pub fn emoji(&self) -> Option<Emoji> {
        (self.emoji_id.is_some() || self.emoji_name.is_some()).then(|| Emoji {
            id: self.emoji_id,
            name: self.emoji_name.clone(),
            ..Default::default()
        })
    }
}

/// `SOUNDBOARD_SOUNDS` and `GUILD_SOUNDBOARD_SOUNDS_UPDATE`: those of a guild, or some of them.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GuildSounds {
    pub guild_id: Snowflake,
    #[serde(deserialize_with = "null_default")]
    pub soundboard_sounds: Vec<SoundboardSound>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundDelete {
    pub guild_id: Snowflake,
    pub sound_id: Snowflake,
}

/// Someone played a sound, or threw an emoji, in the call where we are.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceEffect {
    pub channel_id: Snowflake,
    pub guild_id: Option<Snowflake>,
    pub user_id: Snowflake,
    pub emoji: Option<Emoji>,
    pub sound_id: Option<Snowflake>,
    /// From 0 to 1.
    pub sound_volume: Option<f32>,
}

/// A few words below the name of a voice channel, until everybody has left.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceStatus {
    /// The channel.
    pub id: Snowflake,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guild_id: Option<Snowflake>,
    pub status: Option<String>,
}

/// `CHANNEL_INFO`, or `CHANNEL_STATUSES` from older servers (U): those of a whole guild.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceStatuses {
    pub guild_id: Snowflake,
    #[serde(deserialize_with = "null_default")]
    pub channels: Vec<VoiceStatus>,
}

/// A stage that is live.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StageInstance {
    pub id: Snowflake,
    pub guild_id: Snowflake,
    pub channel_id: Snowflake,
    /// What it is about, 120 characters at most.
    #[serde(deserialize_with = "null_default")]
    pub topic: String,
    /// 1 for everybody, 2 for the guild.
    #[serde(deserialize_with = "null_default")]
    pub privacy_level: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guild_scheduled_event_id: Option<Snowflake>,
}

#[cfg(test)]
mod tests {
    use crate::{Event, Snowflake, gateway::RawFrame};

    fn parse(json: &str) -> Event {
        let f: RawFrame = serde_json::from_str(json).unwrap();
        Event::parse(f.t.as_deref().unwrap(), f.d).unwrap()
    }

    /// The examples of both documentations.
    #[test]
    fn sounds_of_the_soundboard() {
        let Event::VoiceEffect(e) = parse(
            r#"{"op":0,"t":"VOICE_CHANNEL_EFFECT_SEND","d":{"guild_id":"839502008108580904","animation_id":0,"animation_type":1,
                "channel_id":"850360749460553769","emoji":{"animated":false,"id":null,"name":"🦆"},"sound_id":1,"sound_volume":1,
                "user_id":"852892297661906993"}}"#,
        ) else {
            panic!()
        };
        assert_eq!((e.sound_id, e.sound_volume), (Some(Snowflake(1)), Some(1.0)), "a number, not a text");
        let Event::SoundCreate(sound) = parse(
            r#"{"op":0,"t":"GUILD_SOUNDBOARD_SOUND_CREATE","d":{"name":"Yay","sound_id":"1106714396018884649","volume":1,
                "emoji_id":"989193655938064464","emoji_name":null,"guild_id":"613425648685547541","available":true}}"#,
        ) else {
            panic!()
        };
        assert_eq!(sound.emoji().unwrap().id, Some(Snowflake(989193655938064464)));
        let Event::SoundboardSounds(all) =
            parse(r#"{"op":0,"t":"SOUNDBOARD_SOUNDS","d":{"guild_id":"1","soundboard_sounds":[{"sound_id":"2"}]}}"#)
        else {
            panic!()
        };
        assert_eq!((all.soundboard_sounds[0].volume, all.soundboard_sounds[0].emoji()), (1.0, None));
    }

    #[test]
    fn statuses_come_in_two_forms() {
        let Event::VoiceStatusUpdate(one) =
            parse(r#"{"op":0,"t":"VOICE_CHANNEL_STATUS_UPDATE","d":{"id":"5","guild_id":"1","status":null}}"#)
        else {
            panic!()
        };
        assert_eq!((one.id, one.status), (Snowflake(5), None));
        for name in ["CHANNEL_INFO", "CHANNEL_STATUSES"] {
            let all = parse(&format!(
                r#"{{"op":0,"t":"{name}","d":{{"guild_id":"1","channels":[{{"id":"5","status":"Chess","voice_start_time":3}}]}}}}"#
            ));
            let (Event::ChannelInfo(all) | Event::ChannelStatuses(all)) = all else { panic!() };
            assert_eq!(all.channels[0].status.as_deref(), Some("Chess"));
        }
    }

    #[test]
    fn stages() {
        let Event::StageInstanceCreate(stage) = parse(
            r#"{"op":0,"t":"STAGE_INSTANCE_CREATE","d":{"id":"840647391636226060","guild_id":"197038439483310086",
                "channel_id":"733488538393510049","topic":"Testing, Testing, 123","privacy_level":1,
                "discoverable_disabled":false,"guild_scheduled_event_id":"947656305244532806","invite_code":"xdMaxHJqp8"}}"#,
        ) else {
            panic!()
        };
        assert_eq!((stage.channel_id, stage.topic.as_str()), (Snowflake(733488538393510049), "Testing, Testing, 123"));
    }
}
