//! Discord protocol types shared by the client and the self-hosted server.
//!
//! Deserialization is deliberately lenient: servers add fields at any time and
//! compatible servers omit some, so everything that is not an identifier has a
//! default and unknown fields are ignored.

pub mod component;
pub mod entity;
pub mod gateway;
pub mod id;
pub mod permissions;
pub mod text;

pub use component::Component;
pub use entity::*;
pub use gateway::{Event, Opcode};
pub use id::{InstanceId, Key, Snowflake};
pub use permissions::Permissions;
