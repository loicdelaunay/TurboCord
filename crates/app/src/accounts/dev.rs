//! Logging in without typing and talking without a microphone, for screenshots and
//! tests of the interface. Compiled in debug builds only.

use crate::{
    shared::{AppExt, with_window},
    shell::with_shell,
};
use gpui_kit::{App, AsyncApp};
use std::sync::Arc;
use turbocord_core::{
    CoreConfig, Location,
    audio::synthetic::Synthetic,
    video::{
        self, Backend, Codecs, Controls, Host, Image, Offer, Offers, Recording, Source, SourceId, Viewer, Watching,
    },
};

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

/// `TURBOCORD_DEV_CAMERA="title"`: a camera that films the window of that title, for computers without one.
/// What it gives is encoded and sent for real.
pub fn camera(config: &mut CoreConfig) {
    if let Ok(title) = std::env::var("TURBOCORD_DEV_CAMERA") {
        config.video = Arc::new(Filmed { system: config.video.clone(), title });
    }
}

struct Filmed {
    system: Arc<dyn Backend>,
    title: String,
}

impl Backend for Filmed {
    fn offers(&self) -> video::Result<Offers> {
        let mut offers = self.system.offers()?;
        offers.windows.retain(|window| window.name != self.title);
        offers.cameras.push(Offer {
            source: Source::Camera(Some(SourceId(self.title.clone()))),
            name: self.title.clone(),
            application: None,
            process: None,
            size: None,
            is_default: true,
        });
        Ok(offers)
    }

    fn preview(&self, source: &Source, size: (u32, u32)) -> video::Result<Image> {
        self.system.preview(source, size)
    }

    fn codecs(&self) -> Codecs {
        self.system.codecs()
    }

    fn record(
        &self,
        source: Source,
        settings: video::Settings,
        controls: Controls,
        host: Box<dyn Host>,
    ) -> video::Result<Box<dyn Recording>> {
        let filmed = |offers: Offers| offers.windows.into_iter().find(|window| window.name == self.title);
        let source = match source {
            // Elsewhere: the list may wait, which the task of the call cannot.
            Source::Camera(_) => {
                let offers = std::thread::scope(|scope| scope.spawn(|| self.system.offers()).join());
                offers.ok().and_then(Result::ok).and_then(filmed).ok_or(video::Error::NoSource)?.source
            }
            source => source,
        };
        self.system.record(source, settings, controls, host)
    }

    fn watch(&self, viewer: Box<dyn Viewer>) -> video::Result<Box<dyn Watching>> {
        self.system.watch(viewer)
    }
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
