//! What lives in voice channels besides the voices: their status, the soundboard, stages.

use super::{Rest, edit, read_body};
use crate::{Error, Result};
use base64::{Engine, prelude::BASE64_STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::json;
use turbocord_model::{Snowflake, SoundboardSound, StageInstance};

edit! {
    /// A sound of a guild. Its emoji is one of the guild, or a Unicode one.
    SoundEdit {
        name: String,
        /// From 0 to 1.
        volume: f32,
        emoji_id: Option<Snowflake>,
        emoji_name: Option<String>,
    }
}

/// A sound sent within a request.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct SoundData(String);

impl SoundData {
    /// What official Discord takes, as of its documentation: 512 KB, and 5.2 seconds.
    pub const MAX_SIZE: usize = 512 * 1024;

    /// From the content of an MP3 or OGG file.
    pub fn new(bytes: &[u8]) -> Result<Self> {
        let kind = match bytes {
            [b'O', b'g', b'g', b'S', ..] => "ogg",
            [b'I', b'D', b'3', ..] | [0xff, 0xe0..=0xff, ..] => "mpeg",
            _ => return Err(Error::InvalidSound),
        };
        Ok(Self(format!("data:audio/{kind};base64,{}", BASE64_STANDARD.encode(bytes))))
    }
}

impl Rest {
    /// A few words below the name of a voice channel, 500 characters at most. `None` takes them away.
    pub async fn set_voice_status(&self, channel: Snowflake, status: Option<&str>) -> Result<()> {
        self.put(format!("/channels/{channel}/voice-status")).json(&json!({ "status": status })).done().await
    }

    // ---- Soundboard ----

    /// The sounds that everybody has. A server without a soundboard has none, or no such page.
    pub async fn default_sounds(&self) -> Result<Vec<SoundboardSound>> {
        self.get("/soundboard-default-sounds").receive("sounds").await
    }

    /// Those of a guild, with who added them for whoever manages them.
    pub async fn sounds(&self, guild: Snowflake) -> Result<Vec<SoundboardSound>> {
        #[derive(Deserialize)]
        struct Sounds {
            items: Vec<SoundboardSound>,
        }
        let all: Sounds = self.get(format!("/guilds/{guild}/soundboard-sounds")).receive("sounds").await?;
        Ok(all.items)
    }

    /// Plays a sound for everybody in the call where we are, ourselves included.
    pub async fn play_sound(&self, channel: Snowflake, sound: Snowflake, from: Option<Snowflake>) -> Result<()> {
        let mut body = json!({ "sound_id": sound });
        if let Some(guild) = from {
            body["source_guild_id"] = json!(guild);
        }
        self.post(format!("/channels/{channel}/send-soundboard-sound")).json(&body).done().await
    }

    /// `edit` must have a name.
    pub async fn create_sound(&self, guild: Snowflake, sound: &SoundData, edit: &SoundEdit) -> Result<SoundboardSound> {
        let mut body = json!(edit);
        body["sound"] = json!(sound);
        self.post(format!("/guilds/{guild}/soundboard-sounds")).json(&body).receive("sound").await
    }

    pub async fn edit_sound(&self, guild: Snowflake, sound: Snowflake, edit: &SoundEdit) -> Result<SoundboardSound> {
        self.patch(format!("/guilds/{guild}/soundboard-sounds/{sound}")).json(edit).receive("sound").await
    }

    pub async fn delete_sound(&self, guild: Snowflake, sound: Snowflake) -> Result<()> {
        self.delete(format!("/guilds/{guild}/soundboard-sounds/{sound}")).done().await
    }

    /// The file of a sound, MP3 or OGG. Asked without the token, as anything of the CDN.
    pub async fn sound_file(&self, sound: Snowflake) -> Result<Vec<u8>> {
        // Twice what may be sent: nobody can make us keep more.
        const MAX: usize = 1024 * 1024;
        let answer = self.inner.http.get(self.endpoints().cdn().sound(sound)).send().await?;
        if !answer.status().is_success() {
            return Err(Error::from_response(answer.status(), b"", false));
        }
        read_body(answer, MAX).await
    }

    // ---- Stages ----

    /// Raises our hand, or lowers it. `since` is now, as an ISO 8601 date: the past is refused.
    pub async fn ask_to_speak(&self, guild: Snowflake, channel: Snowflake, since: Option<&str>) -> Result<()> {
        let body = json!({ "channel_id": channel, "request_to_speak_timestamp": since });
        self.patch(format!("/guilds/{guild}/voice-states/@me")).json(&body).done().await
    }

    /// Goes among the speakers, by right or once invited, or back to the audience. Also refuses an
    /// invitation.
    pub async fn speak_on_stage(&self, guild: Snowflake, channel: Snowflake, speak: bool) -> Result<()> {
        let body = json!({ "channel_id": channel, "suppress": !speak, "request_to_speak_timestamp": null });
        self.patch(format!("/guilds/{guild}/voice-states/@me")).json(&body).done().await
    }

    /// Invites someone to speak, who still has to accept, or sends them back to the audience.
    pub async fn let_speak(&self, guild: Snowflake, channel: Snowflake, user: Snowflake, speak: bool) -> Result<()> {
        let body = json!({ "channel_id": channel, "suppress": !speak });
        self.patch(format!("/guilds/{guild}/voice-states/{user}")).json(&body).done().await
    }

    /// Opens a stage, for the members of its guild. `notify` tells everybody.
    pub async fn start_stage(&self, channel: Snowflake, topic: &str, notify: bool) -> Result<StageInstance> {
        let body = json!({
            "channel_id": channel, "topic": topic, "privacy_level": 2, "send_start_notification": notify,
        });
        self.post("/stage-instances").json(&body).receive("stage").await
    }

    pub async fn rename_stage(&self, channel: Snowflake, topic: &str) -> Result<StageInstance> {
        self.patch(format!("/stage-instances/{channel}")).json(&json!({ "topic": topic })).receive("stage").await
    }

    pub async fn end_stage(&self, channel: Snowflake) -> Result<()> {
        self.delete(format!("/stage-instances/{channel}")).done().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_are_recognized_by_content() {
        assert!(SoundData::new(b"OggS\0").unwrap().0.starts_with("data:audio/ogg;base64,T2dnUw"));
        for mp3 in [&b"ID3\x04"[..], &[0xff, 0xfb, 0x90], &[0xff, 0xf3, 0x40]] {
            assert!(SoundData::new(mp3).unwrap().0.starts_with("data:audio/mpeg;"));
        }
        assert!(matches!(SoundData::new(b"RIFF....WAVE"), Err(Error::InvalidSound)));
    }
}
