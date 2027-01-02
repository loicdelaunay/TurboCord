//! Headless application state and per-instance routing: everything TurboCord
//! does, without its window.
//!
//! [`Core`] is the entry point. [`Core::read`] gives access to the [`State`],
//! a [`ChangeReceiver`] tells when to look at it again, and every action takes a
//! [`Key`], whose instance alone decides where the request goes.

mod changes;
pub mod clock;
pub mod composer;
mod config;
mod core;
pub mod devtools;
mod disk;
mod error;
mod fuzzy;
pub mod gif;
mod hooks;
pub mod markup;
mod panes;
mod secrets;
pub mod split;
pub mod state;
mod tabs;

pub use changes::{Change, ChangeReceiver, Changes, Form, Notice};
pub use config::{
    Animations, Appearance, ChatSettings, Density, EditsShown, ExtensionList, ExtensionSettings, FeatureSettings,
    GifSettings, InstanceConfig, Language, LightLevel, LightPicture, Lighten, NotificationSettings, PersonSound,
    RailEntry, RailFolder, RailSection, Saved, Settings, TwiceKey, UpdateSettings, VideoSettings, VoiceSettings,
};
pub use core::{
    Backends, CODECS, CallMeasures, CameraTest, Core, CoreConfig, Forum, LoginSession, LoginStep, Outgoing, QrStep,
    SharedSounds, Unfinished, VideoFeed, Wanted, WeakCore,
};
pub use error::{Error, Result};
pub use fuzzy::Matcher;
pub use hooks::{DeleteDecision, Hooks, NoHooks};
pub use panes::{Axis, Layout, MAX_PANES, PaneId, Part, Side, Split};
pub use secrets::{MemoryStore, SecretStore, SystemKeyring};
pub use state::{State, View};
pub use tabs::{Location, Pane, Tab, TabId, Tabs};
pub use turbocord_audio as audio;
pub use turbocord_client as client;
pub use turbocord_model::{InstanceId, Key, Snowflake};
pub use turbocord_video as video;
