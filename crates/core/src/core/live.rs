//! Voice messages, the soundboard, the status of voice channels, and stages.

use super::{Core, Inner, call::Order, messages::Outgoing};
use crate::{
    Change, Error, InstanceId, Key, Result, clock,
    disk::File,
    state::{Connection, NoSoundboard, SendFailure},
};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use parking_lot::Mutex;
use std::{sync::Arc, time::Duration};
use tokio::sync::Semaphore;
use turbocord_audio::{Clip, Recorded, Recorder, Track};
use turbocord_client::{SoundData, SoundEdit, Upload, UploadSource, VoiceInfo};
use turbocord_model::{MessageFlags, Snowflake, SoundboardSound, StageInstance, VoiceEffect};

/// The longest voice message. Discord gives no limit but that of files, which an hour would reach.
const LONGEST_MESSAGE: Duration = Duration::from_secs(20 * 60);
/// The longest sound of the soundboard played here: twice what official Discord accepts.
const LONGEST_SOUND: Duration = Duration::from_secs(10);
/// Sounds kept in memory, ready to be played again. Each one takes a megabyte at most, or nearly.
const KEPT: usize = 24;
/// Sounds fetched at once. More are not worth hearing.
const FETCHED: usize = 4;

/// The sounds heard lately.
pub(super) struct Clips {
    /// The last one used is the last.
    known: Mutex<Vec<(Key, Arc<Clip>)>>,
    fetching: Semaphore,
}

impl Default for Clips {
    fn default() -> Self {
        Self { known: Mutex::default(), fetching: Semaphore::new(FETCHED) }
    }
}

impl Clips {
    fn get(&self, sound: Key) -> Option<Arc<Clip>> {
        let mut known = self.known.lock();
        let found = known.iter().position(|(key, _)| *key == sound)?;
        let found = known.remove(found);
        let clip = found.1.clone();
        known.push(found);
        Some(clip)
    }

    fn keep(&self, sound: Key, clip: Arc<Clip>) {
        let mut known = self.known.lock();
        known.retain(|(key, _)| *key != sound);
        known.push((sound, clip));
        let excess = known.len().saturating_sub(KEPT);
        known.drain(..excess);
    }
}

impl Core {
    // ---- Voice messages ----

    /// Opens the microphone for a voice message, with a call or without. It closes once what this
    /// gives is finished or dropped.
    pub fn record(&self) -> Result<Recorder> {
        let settings = self.read(|s| s.settings.voice.sound.clone());
        Ok(Recorder::start((self.0.backends)(), &settings, LONGEST_MESSAGE)?)
    }

    /// Sends a voice message, which holds nothing else. `reply_to` is the message it answers, and
    /// whether to notify its author.
    pub async fn send_voice(
        &self,
        channel: Key,
        recorded: Recorded,
        reply_to: Option<(Snowflake, bool)>,
    ) -> Result<Snowflake, SendFailure> {
        self.send(channel, Outgoing { reply_to, ..Outgoing::voice(recorded) }).await
    }

    /// Plays something for us alone, in place of what was played before, whether there is a call or
    /// not. To be called again when the track was paused, moved or stopped. Nothing stops.
    pub fn listen(&self, track: Option<Arc<Track>>) {
        self.0.order(Order::Listen(track));
    }

    // ---- The status of a voice channel ----

    /// See [`crate::State::may_set_status`]. `None` takes it away.
    pub async fn set_voice_status(&self, channel: Key, status: Option<String>) -> Result<()> {
        let status = status.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        self.request(
            channel.instance,
            move |rest| async move { rest.set_voice_status(channel.id, status.as_deref()).await },
        )
        .await
    }

    // ---- Soundboard ----

    /// Asks a server for its sounds, once: those of everybody first, without which there is no
    /// soundboard, then those of each guild. They come with [`Change::Guild`].
    pub fn load_sounds(&self, instance: InstanceId) {
        let inner = self.0.clone();
        {
            let mut links = inner.links.lock();
            let Some(link) = links.get_mut(&instance).filter(|link| !link.sounds_asked) else { return };
            link.sounds_asked = true;
        }
        self.0.rt.spawn(async move { inner.fetch_sounds(instance).await });
    }

    /// Plays a sound for everybody in our call. We hear it when the server says it back.
    pub async fn play_sound(&self, sound: Key) -> Result<()> {
        let (channel, from) = self.read(|s| {
            let call = s.call.as_ref().filter(|call| call.channel.instance == sound.instance);
            let channel = call.ok_or(Error::NotFound)?.channel;
            Ok::<_, Error>((channel, s.sound(sound).ok_or(Error::NotFound)?.guild_id))
        })?;
        self.request(channel.instance, move |rest| async move { rest.play_sound(channel.id, sound.id, from).await })
            .await
    }

    /// Lets us alone hear a sound. What it gives can be stopped: see [`Self::listen`].
    pub async fn preview_sound(&self, sound: Key) -> Result<Arc<Track>> {
        let inner = self.0.clone();
        let clip = self.run(async move { inner.clip(sound).await }).await??;
        let track = Track::new(clip);
        self.listen(Some(track.clone()));
        Ok(track)
    }

    /// Puts a sound among the favourites, or takes it out.
    pub fn toggle_favourite_sound(&self, sound: Key) {
        const MAX_FAVOURITES: usize = 200;
        {
            let list = &mut self.0.state.write().saved.favourite_sounds;
            let before = list.len();
            list.retain(|known| *known != sound);
            if list.len() == before {
                list.push(sound);
                let excess = list.len().saturating_sub(MAX_FAVOURITES);
                list.drain(..excess);
            }
        }
        self.0.disk.changed(File::State);
        self.0.changes.send([Change::Settings], []);
    }

    /// The sounds of a guild as those who manage them see them: with who added each one.
    pub async fn guild_sounds(&self, guild: Key) -> Result<Vec<SoundboardSound>> {
        self.request(guild.instance, move |rest| async move { rest.sounds(guild.id).await }).await
    }

    /// `edit` must have a name. The event that follows changes what is displayed.
    pub async fn create_sound(&self, guild: Key, sound: SoundData, edit: SoundEdit) -> Result<SoundboardSound> {
        self.request(guild.instance, move |rest| async move { rest.create_sound(guild.id, &sound, &edit).await }).await
    }

    pub async fn edit_sound(&self, guild: Key, sound: Snowflake, edit: SoundEdit) -> Result<SoundboardSound> {
        self.request(guild.instance, move |rest| async move { rest.edit_sound(guild.id, sound, &edit).await }).await
    }

    pub async fn delete_sound(&self, guild: Key, sound: Snowflake) -> Result<()> {
        self.request(guild.instance, move |rest| async move { rest.delete_sound(guild.id, sound).await }).await
    }

    // ---- Stages ----

    /// Asks to speak on the stage where we are, or not any more.
    pub async fn raise_hand(&self, channel: Key, raised: bool) -> Result<()> {
        let (guild, since) = (self.guild_around(channel)?, raised.then(|| clock::to_iso(clock::now_ms())));
        self.request(channel.instance, move |rest| async move {
            rest.ask_to_speak(guild, channel.id, since.as_deref()).await
        })
        .await
    }

    /// Goes among the speakers, by right or because a moderator lets us, or back to the audience,
    /// which also refuses to speak. The microphone stays closed until then.
    pub async fn speak_on_stage(&self, channel: Key, speak: bool) -> Result<()> {
        let guild = self.guild_around(channel)?;
        self.request(channel.instance, move |rest| async move { rest.speak_on_stage(guild, channel.id, speak).await })
            .await
    }

    /// Invites someone to speak, or sends them back to the audience: for moderators.
    pub async fn let_speak(&self, channel: Key, user: Snowflake, speak: bool) -> Result<()> {
        let guild = self.guild_around(channel)?;
        self.request(channel.instance, move |rest| async move { rest.let_speak(guild, channel.id, user, speak).await })
            .await
    }

    /// Opens a stage, or changes what it is about. Nobody is notified.
    pub async fn set_stage_topic(&self, channel: Key, topic: String) -> Result<StageInstance> {
        let live = self.read(|s| s.stage(channel)).is_some_and(|stage| stage.topic.is_some());
        self.request(channel.instance, move |rest| async move {
            if live {
                rest.rename_stage(channel.id, &topic).await
            } else {
                rest.start_stage(channel.id, &topic, false).await
            }
        })
        .await
    }

    pub async fn end_stage(&self, channel: Key) -> Result<()> {
        self.request(channel.instance, move |rest| async move { rest.end_stage(channel.id).await }).await
    }

    fn guild_around(&self, channel: Key) -> Result<Snowflake> {
        self.read(|s| s.guild_of(channel)).map(|guild| guild.id).ok_or(Error::NotFound)
    }
}

impl Outgoing {
    /// A voice message, alone as it must be.
    pub fn voice(recorded: Recorded) -> Self {
        let Recorded { file, duration, waveform } = recorded;
        let voice = VoiceInfo { duration_secs: duration.as_secs_f64(), waveform: BASE64_STANDARD.encode(waveform) };
        let file = Upload {
            source: UploadSource::Memory(file.into()),
            filename: "voice-message.ogg".into(),
            description: None,
            voice: Some(voice),
        };
        Self { files: vec![file], ..Self::default() }
    }

    /// Of the files: a voice message is told by a flag.
    pub(super) fn flags(&self) -> MessageFlags {
        let voice = self.files.iter().any(|file| file.voice.is_some());
        if voice { MessageFlags::IS_VOICE_MESSAGE } else { MessageFlags::empty() }
    }
}

impl Inner {
    async fn fetch_sounds(self: &Arc<Self>, id: InstanceId) {
        let Ok(rest) = self.rest(id) else { return };
        let sounds = match rest.default_sounds().await {
            Ok(sounds) => sounds,
            Err(error) => {
                // Most servers of our own have no such page, which is not worth a word.
                tracing::debug!(%error, "no soundboard");
                // Without an answer, it may be there another time.
                if !matches!(error, turbocord_client::Error::Api { .. })
                    && let Some(link) = self.links.lock().get_mut(&id)
                {
                    link.sounds_asked = false;
                }
                Vec::new()
            }
        };
        let (known, guilds) = self.update(|state, fx| {
            let Some(instance) = state.instance_mut(id) else { return (false, Vec::new()) };
            instance.sounds = Some(sounds);
            let guilds: Vec<_> = instance.guilds.keys().copied().collect();
            fx.changes.insert(Change::Call);
            fx.changes.extend(guilds.iter().map(|guild| Change::Guild(Key::new(id, *guild))));
            (instance.has_soundboard(), guilds)
        });
        if known && let Some(link) = self.links.lock().get(&id) {
            link.gateway.request_sounds(&guilds);
        }
    }

    /// A sound, from the memory or from the server.
    async fn clip(&self, sound: Key) -> Result<Arc<Clip>> {
        if let Some(clip) = self.clips.get(sound) {
            return Ok(clip);
        }
        let file = self.rest(sound.instance)?.sound_file(sound.id).await?;
        let read = tokio::task::spawn_blocking(move || Clip::read(&file, LONGEST_SOUND)).await;
        let clip = read.map_err(|_| Error::Interrupted)?.map_err(|_| turbocord_client::Error::InvalidSound)?;
        self.clips.keep(sound, clip.clone());
        Ok(clip)
    }

    /// Someone played a sound in our call: it is heard here too, unless we chose otherwise.
    pub(super) fn hear_effect(self: &Arc<Self>, id: InstanceId, effect: &VoiceEffect) {
        let Some(sound) = effect.sound_id.map(|sound| Key::new(id, sound)) else { return };
        let volume = {
            let state = self.state.read();
            let here = state.call.as_ref().is_some_and(|call| call.channel == Key::new(id, effect.channel_id));
            let heard = state.settings.voice.heard(Key::new(id, effect.user_id));
            let deaf = state.soundboard_refused() == Some(NoSoundboard::Deafened) || state.saved.deafened;
            if !here || deaf || heard.muted {
                return;
            }
            let own = effect.sound_volume.or_else(|| state.sound(sound).map(|s| s.volume)).unwrap_or(1.0);
            own.clamp(0.0, 1.0) * state.settings.voice.soundboard.clamp(0.0, 2.0)
        };
        if volume.is_nan() || volume <= 0.0 {
            return;
        }
        let inner = self.clone();
        self.rt.spawn(async move {
            // Too many at once: it would be heard long after it was played.
            let Ok(_turn) = inner.clips.fetching.try_acquire() else { return };
            match tokio::time::timeout(Duration::from_secs(5), inner.clip(sound)).await {
                Ok(Ok(clip)) => inner.order(Order::Effect(id, clip, volume)),
                Ok(Err(error)) => tracing::info!(%error, "sound not played"),
                Err(_) => tracing::info!("sound not played: too slow"),
            }
        });
    }

    /// Asks once for each session what the channels of a guild on screen say of themselves. Our own
    /// server says it with the channels.
    pub(super) fn ask_statuses(&self, id: InstanceId, guilds: impl Iterator<Item = Snowflake>) {
        let official = self
            .state
            .read()
            .instance(id)
            .is_some_and(|i| i.connection == Connection::Online && i.ready && i.config.endpoints.quirks.official);
        let mut links = self.links.lock();
        let Some(link) = links.get_mut(&id).filter(|_| official) else { return };
        for guild in guilds {
            if link.statuses_asked.insert(guild) {
                link.gateway.request_statuses(guild);
            }
        }
    }
}
