//! Sandboxed WebAssembly plugin host.
//!
//! Plugins are WebAssembly components following `wit/turbocord-plugin.wit`. They
//! receive the events their permissions cover and answer with decorations the
//! application draws and a few actions it performs. They have no access to the
//! network, the disk or a token of their own, and nothing runs while idle.

pub mod manifest;
pub mod package;

#[cfg(feature = "tool")]
pub mod build;

#[cfg(feature = "runtime")]
mod dev;
#[cfg(feature = "runtime")]
mod engine;
#[cfg(feature = "runtime")]
mod event;
#[cfg(feature = "runtime")]
mod files;
#[cfg(feature = "runtime")]
mod guest;
#[cfg(feature = "runtime")]
mod host;
#[cfg(feature = "runtime")]
mod outputs;
#[cfg(feature = "runtime")]
mod worker;

pub use manifest::{Command, Manifest, Permission, Setting, SettingKind, Text, Value};

#[cfg(feature = "runtime")]
pub use {
    engine::{Compiler, run_compiler},
    event::*,
    files::{Fault, Origin},
    guest::LogLevel,
    host::{Error, HostConfig, LogEntry, PluginHost, PluginInfo, Stats},
    package::{Package, PackageError},
};
