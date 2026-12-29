//! Logging in without typing and talking without a microphone, for screenshots and
//! tests of the interface. Compiled in debug builds only.

use crate::{
    shared::{AppExt, with_window},
    shell::with_shell,
};
use gpui_kit::{App, AsyncApp};
use std::sync::Arc;
use turbocord_core::{CoreConfig, Location, audio::synthetic::Synthetic};

/// `TURBOCORD_DEV_MICROPHONE=140`: an invented voice of that pitch, in hertz, instead of the devices
/// of this computer. `0` is a computer without a microphone. Nothing comes out of its speakers.
pub fn microphone(config: &mut CoreConfig) {
    let Some(pitch) = std::env::var("TURBOCORD_DEV_MICROPHONE").ok().and_then(|p| p.parse::<f32>().ok()) else {
        return;
    };
    config.backends = Arc::new(move || {
        let (devices, _) = if pitch > 0.0 { Synthetic::voice(pitch) } else { Synthetic::new(None) };
        Box::new(devices)
    });
}

/// Never for official Discord. `TURBOCORD_DEV_LOGIN="http://127.0.0.1:3080 name password; …"`, where the
/// password can be `token:` followed by a token.
pub fn log_in(cx: &App) {
    let accounts = std::env::var("TURBOCORD_DEV_LOGIN").unwrap_or_default();
    if accounts.is_empty() {
        return;
    }
    let core = cx.core().clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        for account in accounts.split(';') {
            let words: Vec<_> = account.split_whitespace().collect();
            let [address, name, password] = words[..] else { continue };
            let result = async {
                let endpoints = core.discover(address).await?;
                if endpoints.quirks.official {
                    return Ok(());
                }
                let session = core.log_in(endpoints)?;
                match password.strip_prefix("token:") {
                    Some(token) => session.token(token).await.map(drop),
                    None => session.password(name, password).await.map(drop),
                }
            };
            if let Err(e) = result.await {
                eprintln!("TURBOCORD_DEV_LOGIN: {name} on {address}: {e}");
            }
        }
        cx.update(|cx| {
            with_window(cx, |window, cx| {
                with_shell(window, cx, |shell, window, cx| shell.close_page(window, cx));
            });
        });
        // On to the first guild, as somebody would after logging in.
        for _ in 0..50 {
            let guild = core.read(|s| {
                let settled = s.tabs().active().location != Location::Friends;
                let guilds = s.instances.iter().flat_map(|i| i.guilds.keys().map(|g| i.key(*g)));
                // The oldest one, so that every run starts the same.
                if settled { None } else { guilds.min() }
            });
            if let Some(guild) = guild {
                return core.go_to_guild(guild);
            }
            crate::shared::sleep(&core, std::time::Duration::from_millis(100)).await;
        }
    })
    .detach();
}
