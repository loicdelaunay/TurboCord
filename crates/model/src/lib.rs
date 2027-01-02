//! Discord protocol types shared by the client and the self-hosted server.
//!
//! Deserialization is deliberately lenient: servers add fields at any time and
//! compatible servers omit some, so everything that is not an identifier has a
//! default and unknown fields are ignored.

pub mod admin;
pub mod component;
pub mod entity;
pub mod gateway;
pub mod id;
pub mod live;
pub mod permissions;
mod secret;
pub mod text;
pub mod voice;

pub use admin::*;
pub use component::Component;
pub use entity::*;
pub use gateway::{Event, Opcode};
pub use id::{InstanceId, Key, Snowflake};
pub use live::{GuildSounds, SoundDelete, SoundboardSound, StageInstance, VoiceEffect, VoiceStatus, VoiceStatuses};
pub use permissions::Permissions;
pub use secret::Secret;
