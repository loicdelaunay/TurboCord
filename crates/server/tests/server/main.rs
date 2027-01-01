//! Drives a real server over HTTP and WebSocket.

mod accounts;
mod administration;
mod caller;
mod calls;
mod chat;
mod events;
mod files;
mod gateway;
mod harness;
mod live;
mod management;
mod moderation;
#[path = "../../../core/tests/calls/network.rs"]
#[allow(dead_code, reason = "the tests of the calls use the rest")]
mod network;
mod privacy;
#[cfg(target_os = "linux")]
mod program;
mod security;
mod social;
mod video;
mod voice;
mod webhooks;
