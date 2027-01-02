//! What is kept between two runs, and how it is read back whatever happened to it.

use crate::{InstanceId, Key, gif::GifItem, tabs::Tabs};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{collections::BTreeSet, path::PathBuf};
use turbocord_client::Endpoints;
use turbocord_model::Snowflake;
use turbocord_video::Content;

/// A choice stored under a readable name.
macro_rules! choice {
    ($($(#[$m:meta])* $name:ident { $($(#[$vm:meta])* $v:ident),+ $(,)? })+) => { $(
        $(#[$m])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub enum $name { $($(#[$vm])* $v),+ }
    )+ };
}

choice! {
    Language { #[default] System, French, English }
    Appearance { System, Light, #[default] Dark }
    Density { SuperCompact, Compact, #[default] Normal, Large }
    /// When animated images move.
    Animations { Always, #[default] OnHover, Never }
    /// Where the former texts of an edited message are.
    EditsShown { #[default] Below, Inline, Hover }
    /// What happens to the attachments that are too large.
    Lighten { #[default] Ask, Automatic, Never }
    LightLevel { Light, #[default] Balanced, High }
    LightPicture { #[default] WebP, Jpeg, Png }
    /// The key pressed twice to search everywhere.
    TwiceKey { #[default] Shift, Control, Alt, Off }
}

/// Groups of settings: a missing one takes its default.
macro_rules! settings {
    ($($(#[$m:meta])* $name:ident { $($(#[$fm:meta])* $f:ident: $t:ty = $d:expr),* $(,)? })+) => { $(
        $(#[$m])*
        #[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
        #[serde(default)]
        pub struct $name { $($(#[$fm])* pub $f: $t),* }
        impl Default for $name {
            fn default() -> Self { Self { $($f: $d),* } }
        }
    )+ };
}

settings! {
    Settings {
        language: Language = Language::default(),
        /// Identifier of a built-in theme or file name of one in `themes/`.
        theme: String = "blurple".into(),
        appearance: Appearance = Appearance::default(),
        /// Instead of what the theme says: from -1 to 1.
        contrast: Option<f32> = None,
        /// Instead of what the theme says: 0 is square, 1 is Material's default.
        roundness: Option<f32> = None,
        /// Instead of what the theme says: a font installed on this computer.
        font: Option<String> = None,
        /// Used as it is, unless `auto_density` lets the window's width decide.
        density: Density = Density::default(),
        auto_density: bool = false,
        /// In percent.
        zoom: u16 = 100,
        animations: Animations = Animations::default(),
        /// Tells the others when we are typing.
        send_typing: bool = true,
        show_member_list: bool = true,
        /// Opens the search of everything. Ctrl+K always does too.
        search_key: TwiceKey = TwiceKey::default(),
        /// Keeps the bar of the system above the window, where we can do without.
        system_title_bar: bool = false,
        /// Closing the window keeps receiving messages.
        run_in_background: bool = true,
        start_hidden: bool = false,
        developer_mode: bool = false,
        /// The warning about official Discord was read and accepted.
        official_warning_accepted: bool = false,
        notifications: NotificationSettings = NotificationSettings::default(),
        updates: UpdateSettings = UpdateSettings::default(),
        gifs: GifSettings = GifSettings::default(),
        chat: ChatSettings = ChatSettings::default(),
        extensions: ExtensionSettings = ExtensionSettings::default(),
        features: FeatureSettings = FeatureSettings::default(),
        voice: VoiceSettings = VoiceSettings::default(),
        video: VideoSettings = VideoSettings::default(),
    }

    NotificationSettings {
        enabled: bool = true,
        sound: bool = true,
        /// Shows what was written, and not only by whom.
        show_content: bool = true,
        /// Counts mentions on the application's icon.
        badge: bool = true,
        /// Instances that stay silent.
        muted_instances: BTreeSet<InstanceId> = BTreeSet::new(),
    }

    UpdateSettings {
        check: bool = true,
        download: bool = true,
        plugins: bool = true,
    }

    ChatSettings {
        /// Pictures in messages, or only a card to open them.
        show_media: bool = true,
        /// Previews of links.
        show_embeds: bool = true,
        /// Turns `:)` into its emoji when sending.
        emoticons: bool = true,
        /// Whether answering someone notifies them, unless told otherwise.
        reply_ping: bool = true,
        /// Pictures kept on the disk, in megabytes. 0 keeps none.
        cache_size: u32 = 256,
        /// Attachments made lighter on this computer before they are sent.
        lighten: Lighten = Lighten::Ask,
        /// Those that could be sent as they are, too.
        lighten_all: bool = false,
        light_level: LightLevel = LightLevel::Balanced,
        light_picture: LightPicture = LightPicture::WebP,
    }

    /// What Discord does not have, each with its own switch. One that is off costs nothing.
    FeatureSettings {
        /// A button in the message field to hide that we are typing.
        typing_button: bool = true,
        /// Looks at the programs of this computer for the game being played, and tells it.
        detect_games: bool = false,
        /// A button beside our name to hide what we play, on official Discord.
        game_button: bool = true,
        /// A button to mark everything as read, on every server.
        read_all_button: bool = true,
        /// Offers to send a text that is too long as several messages.
        split_long: bool = true,
        /// Leaves out of the picker the emoji that this account cannot use here.
        hide_locked_emojis: bool = true,
        /// Every picture of the conversation in the viewer, not only those of the message.
        gallery: bool = true,
        /// A button on the pictures of messages to save them.
        save_button: bool = true,
        /// Looking for a picture on the web, in the browser.
        reverse_search: bool = true,
        /// What plays on this computer, above our name.
        player: bool = false,
        /// How long the call has lasted, next to its channel.
        call_timer: bool = true,
        /// What people put around their picture and behind their name.
        decorations: bool = true,
        /// What is said in voice messages can be written, on this computer.
        transcribe: bool = false,
        /// By itself, for those on screen.
        transcribe_all: bool = false,
        /// Notes of what people say in a call.
        take_notes: bool = false,
        /// Translations made on this computer.
        translator: bool = false,
        /// What messages are translated into, `None` for the language of the application.
        translate_to: Option<String> = None,
        /// Languages that are not translated by themselves either, since the user reads them.
        languages_read: BTreeSet<String> = BTreeSet::new(),
        /// Every message on screen in another language is translated, in every conversation.
        translate_all: bool = false,
        /// Deleted messages stay on screen, and former texts of the edited ones. In memory only.
        keep_deleted: bool = false,
        keep_edits: bool = false,
        edits_shown: EditsShown = EditsShown::default(),
        /// When a message was deleted is only said under the pointer.
        deletion_on_hover: bool = false,
        /// Ours and those of bots too.
        keep_own: bool = false,
        keep_bots: bool = false,
        /// The oldest deleted messages go first.
        keep_most: u32 = 500,
    }

    /// Of every call, whatever the server.
    VoiceSettings {
        /// Devices, their volume, cleaning, and when the microphone is sent.
        sound: turbocord_audio::Settings = turbocord_audio::Settings::default(),
        /// The key to hold to talk, as the interface writes it.
        talk_key: Option<String> = None,
        /// Follows that key while another program has the keyboard too.
        talk_everywhere: bool = false,
        /// Short sounds when someone comes or goes, and when muting oneself.
        cues: bool = true,
        /// Rings when someone calls us.
        ring: bool = true,
        /// How loud the sounds that people play in a call are, from 0 to 2, 1 being as they were made.
        soundboard: f32 = 1.0,
        /// The people heard otherwise than as they are. Change it with [`Self::hear`].
        people: Vec<PersonSound> = Vec::new(),
    }

    /// How to show something in a call. What was shared is not kept, nor that the camera was on:
    /// both take a click each time.
    VideoSettings {
        /// Of a shared screen: how many lines at most, and pictures a second. Lowered to what the
        /// server allows.
        screen_height: u32 = 720,
        screen_framerate: u32 = 30,
        /// When the network is too slow, smaller pictures rather than fewer.
        screen_motion: bool = false,
        screen_cursor: bool = true,
        /// Sends the sound of the computer, or of the program, with it.
        screen_sound: bool = false,
        /// `None` for the default one of the system.
        camera: Option<turbocord_video::SourceId> = None,
        /// Blurs what is behind us.
        camera_blur: bool = false,
    }

    ExtensionSettings {
        /// The list of extensions that comes with TurboCord.
        own_list: bool = true,
        /// Those the user added, in that order.
        lists: Vec<ExtensionList> = Vec::new(),
    }

    GifSettings {
        instance: bool = true,
        klipy: bool = true,
        giphy: bool = true,
        favourites: bool = true,
        /// Folder of images on this computer.
        folder: Option<PathBuf> = None,
        /// Leaves out what the providers find unsuitable for everyone.
        safe: bool = true,
    }
}

/// How we chose to hear someone. A number of one server means nothing on another: it goes with
/// the instance.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct PersonSound {
    pub person: Key,
    /// From 0 to [`turbocord_audio::MAX_VOLUME`], 1 being as they are.
    pub volume: f32,
    #[serde(default)]
    pub muted: bool,
    /// The same as `volume`, for the sound of the screen that they share.
    #[serde(default = "as_it_is")]
    pub stream: f32,
}

fn as_it_is() -> f32 {
    1.0
}

impl PersonSound {
    fn unchanged(person: Key) -> Self {
        Self { person, volume: 1.0, muted: false, stream: 1.0 }
    }
}

impl VideoSettings {
    /// How to capture a screen or a window. The size is that of an ordinary screen of that height.
    pub fn screen(&self) -> turbocord_video::Settings {
        let height = self.screen_height.clamp(144, 2160);
        turbocord_video::Settings {
            width: height * 16 / 9,
            height,
            framerate: self.screen_framerate,
            content: if self.screen_motion { Content::Motion } else { Content::Detail },
            layers: 1,
            cursor: self.screen_cursor,
            blur: false,
        }
    }

    /// How to capture a camera. The best that the server takes, in two qualities.
    pub fn camera(&self) -> turbocord_video::Settings {
        turbocord_video::Settings {
            width: 1280,
            height: 720,
            framerate: 30,
            content: Content::Motion,
            layers: turbocord_video::MAX_LAYERS as u8,
            cursor: false,
            blur: self.camera_blur,
        }
    }
}

impl VoiceSettings {
    /// The oldest choices go first.
    const MAX_PEOPLE: usize = 1000;

    /// How we hear someone.
    pub fn heard(&self, person: Key) -> PersonSound {
        self.people.iter().find(|p| p.person == person).copied().unwrap_or(PersonSound::unchanged(person))
    }

    /// Chooses how to hear someone, from now on.
    pub fn hear(&mut self, mut sound: PersonSound) {
        for volume in [&mut sound.volume, &mut sound.stream] {
            *volume = if volume.is_finite() { volume.clamp(0.0, turbocord_audio::MAX_VOLUME) } else { 1.0 };
        }
        self.people.retain(|p| p.person != sound.person);
        if sound != PersonSound::unchanged(sound.person) {
            self.people.push(sound);
        }
        let excess = self.people.len().saturating_sub(Self::MAX_PEOPLE);
        self.people.drain(..excess);
    }
}

/// A repository that lists extensions.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct ExtensionList {
    /// As `owner/repo`.
    pub repo: String,
    #[serde(default = "yes")]
    pub enabled: bool,
}

/// An instance and the account used there. Its token is in the keyring.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct InstanceConfig {
    pub id: InstanceId,
    /// Chosen by the user, or given by the instance.
    pub name: String,
    pub user_id: Snowflake,
    #[serde(default)]
    pub username: String,
    /// Connects when the application starts.
    #[serde(default = "yes")]
    pub connect: bool,
    pub endpoints: Endpoints,
}

fn yes() -> bool {
    true
}

impl InstanceConfig {
    /// Name of its token in the keyring. It contains the host, so that no mix-up
    /// of identifiers can ever hand a token to another server.
    pub(crate) fn secret_name(&self) -> String {
        format!("{} {}", self.endpoints.api.origin().ascii_serialization(), self.user_id)
    }
}

/// `config.toml`
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ConfigFile {
    pub settings: Settings,
    pub instances: Vec<InstanceConfig>,
}

/// One entry of the guild rail.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RailEntry {
    Guild(Snowflake),
    Folder(RailFolder),
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RailFolder {
    /// Unique within its instance.
    pub id: u64,
    pub name: Option<String>,
    pub color: Option<u32>,
    pub open: bool,
    pub guilds: Vec<Snowflake>,
}

/// The order of an instance's guilds.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct RailSection {
    pub instance: InstanceId,
    /// Changed on this computer, so the order of the account no longer applies.
    #[serde(default)]
    pub custom: bool,
    #[serde(default)]
    pub entries: Vec<RailEntry>,
}

/// `state.json`: what the user did not decide in the settings.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub(crate) next_instance: u16,
    pub tabs: Tabs,
    pub rail: Vec<RailSection>,
    /// Closed categories.
    pub collapsed: BTreeSet<Key>,
    /// Guilds whose muted channels are hidden.
    pub hide_muted: BTreeSet<Key>,
    /// The channel to come back to, by guild.
    pub(crate) last_channels: Vec<(Key, Snowflake)>,
    /// Most recent last.
    pub(crate) drafts: Vec<(Key, String)>,
    pub gif_favourites: Vec<GifItem>,
    /// Most recent first.
    pub recent_emojis: Vec<String>,
    /// Sounds of the soundboard, the last one chosen being the last.
    pub favourite_sounds: Vec<Key>,
    /// Our microphone and the others, in calls: kept from one to the next. Being deafened mutes too.
    pub muted: bool,
    pub deafened: bool,
    /// Position of the window or anything else that only the interface understands.
    pub interface: Value,
}

/// Reads as much of `input` as possible. Tells whether something was lost.
pub(crate) fn tolerant<T: Default + Serialize + DeserializeOwned>(input: Value) -> (T, bool) {
    if let Ok(whole) = T::deserialize(&input) {
        return (whole, false);
    }
    let Ok(mut good) = serde_json::to_value(T::default()) else { return (T::default(), true) };
    merge::<T>(&mut good, &mut Vec::new(), input);
    (T::deserialize(&good).unwrap_or_default(), true)
}

/// Adds `value` at `path` of `good`, or the parts of it that `T` accepts.
fn merge<T: DeserializeOwned>(good: &mut Value, path: &mut Vec<String>, value: Value) {
    fn at<'a>(root: &'a mut Value, path: &[String]) -> Option<&'a mut Value> {
        path.iter().try_fold(root, |v, key| match v {
            Value::Object(map) => Some(map.entry(key.clone()).or_insert(Value::Null)),
            Value::Array(list) => list.get_mut(key.parse::<usize>().ok()?),
            _ => None,
        })
    }
    let Some(slot) = at(good, path) else { return };
    let before = std::mem::replace(slot, value.clone());
    if !path.is_empty() && T::deserialize(&*good).is_ok() {
        return;
    }
    if let Some(slot) = at(good, path) {
        *slot = before;
    }
    match value {
        Value::Object(map) => {
            if at(good, path).is_some_and(|v| v.is_object()) {
                for (key, value) in map {
                    path.push(key);
                    merge::<T>(good, path, value);
                    path.pop();
                }
                // A refused key that did not exist before must not remain as `null`.
                if let Some(Value::Object(map)) = at(good, path) {
                    map.retain(|_, v| !v.is_null());
                }
            }
        }
        Value::Array(list) if at(good, path).is_some_and(|v| v.is_array()) => {
            for value in list {
                let Some(Value::Array(kept)) = at(good, path) else { return };
                kept.push(value);
                if T::deserialize(&*good).is_err()
                    && let Some(Value::Array(kept)) = at(good, path)
                {
                    kept.pop();
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn damaged_settings_keep_what_is_readable() {
        let (config, lost) = tolerant::<ConfigFile>(json!({
            "settings": {
                "theme": "forest", "zoom": "big", "unknown": 1, "density": "gigantic",
                "notifications": { "sound": false, "enabled": 12 },
            },
            "instances": [
                { "id": "x" },
                { "id": 3, "name": "home", "user_id": "9", "endpoints": Endpoints::discord() },
            ],
        }));
        assert!(lost);
        assert_eq!((config.settings.theme.as_str(), config.settings.zoom), ("forest", 100));
        assert_eq!(config.settings.density, Density::Normal);
        assert!(!config.settings.notifications.sound && config.settings.notifications.enabled);
        assert_eq!(config.instances.len(), 1);
        assert_eq!(config.instances[0].id, InstanceId(3));
    }

    #[test]
    fn config_round_trips_through_toml() {
        let mut config = ConfigFile::default();
        config.settings.gifs.folder = Some("/pictures".into());
        config.instances.push(InstanceConfig {
            id: InstanceId(1),
            name: "Discord".into(),
            user_id: Snowflake(5),
            username: "loic".into(),
            connect: true,
            endpoints: Endpoints::discord(),
        });
        let voice = &mut config.settings.voice;
        voice.sound.input = Some(turbocord_audio::DeviceId("a card".into()));
        voice.hear(PersonSound {
            person: Key::new(InstanceId(1), Snowflake(5)),
            volume: 1.25,
            muted: true,
            stream: 0.5,
        });
        use turbocord_audio::Activation::{PushToTalk, Voice};
        for activation in [Voice { threshold: None }, Voice { threshold: Some(-42.5) }, PushToTalk { release: 200 }] {
            config.settings.voice.sound.activation = activation;
            let text = toml::to_string_pretty(&config).unwrap();
            let (read, lost) = tolerant::<ConfigFile>(toml::from_str(&text).unwrap());
            assert_eq!((read, lost), (config.clone(), false));
        }
    }

    #[test]
    fn how_people_are_heard_belongs_to_one_instance() {
        let mut voice = VoiceSettings::default();
        let [here, there] = [1, 2].map(|instance| Key::new(InstanceId(instance), Snowflake(5)));
        let sound = |person, volume| PersonSound { person, volume, muted: false, stream: 1.0 };
        voice.hear(sound(here, 0.5));
        voice.hear(sound(here, 1.5));
        assert_eq!((voice.heard(here).volume, voice.heard(there).volume), (1.5, 1.0));
        voice.hear(sound(there, f32::NAN));
        voice.hear(sound(here, -3.0));
        assert_eq!(voice.people, [sound(here, 0.0)]);
        voice.hear(sound(here, 1.0));
        assert!(voice.people.is_empty());
        for id in 0..2000 {
            voice.hear(sound(here.with(Snowflake(id)), 2.0));
        }
        assert_eq!((voice.people.len(), voice.heard(here).volume), (1000, 1.0));
        assert_eq!(voice.heard(here.with(Snowflake(1999))).volume, 2.0);
    }

    #[test]
    fn secret_names_depend_on_the_host() {
        let mut a = InstanceConfig {
            id: InstanceId(1),
            name: String::new(),
            user_id: Snowflake(5),
            username: String::new(),
            connect: true,
            endpoints: Endpoints::discord(),
        };
        let before = a.secret_name();
        a.endpoints.api = "https://chat.example.org/api/v9".parse().unwrap();
        assert_ne!(before, a.secret_name());
    }
}
