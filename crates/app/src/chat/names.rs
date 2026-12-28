//! Gives their meaning to the identifiers found in messages.

use crate::{
    dialogs, format,
    i18n::Translate,
    images, popups,
    shared::{AppExt, act},
};
use gpui_kit::{App, SharedString, Window};
use turbocord_core::{Key, Location, Snowflake};
use turbocord_ui::{
    markdown::{Activation, Mention, Target, TextResolver, Time, TimeStyle},
    media::Source,
};

/// Names as seen from a channel.
pub struct Names {
    channel: Key,
}

impl Names {
    pub fn new(channel: Key) -> Self {
        Self { channel }
    }

    fn key(&self, id: u64) -> Key {
        self.channel.with(Snowflake(id))
    }
}

impl TextResolver for Names {
    fn user(&self, id: u64, cx: &App) -> Option<Mention> {
        cx.core().read(|s| {
            let user = s.user(self.key(id))?;
            let label = format!("@{}", s.display_name(self.channel, user));
            Some(Mention { label: label.into(), color: None })
        })
    }

    fn role(&self, id: u64, cx: &App) -> Option<Mention> {
        cx.core().read(|s| {
            let role = s.guild(s.guild_of(self.channel)?)?.role(Snowflake(id))?;
            let color = Some(role.color).filter(|c| *c != 0);
            Some(Mention { label: format!("@{}", role.name.trim_start_matches('@')).into(), color })
        })
    }

    fn channel(&self, id: u64, cx: &App) -> Option<Mention> {
        cx.core().read(|s| {
            let key = self.key(id);
            s.channel(key)?;
            Some(Mention { label: format!("#{}", s.channel_name(key)).into(), color: None })
        })
    }

    fn emoji(&self, id: u64, animated: bool, cx: &App) -> Source {
        // Large enough for a message made of emoji alone.
        cx.core().read(|s| images::emoji(s, self.channel.instance, Snowflake(id), animated, 48.0))
    }

    fn time(&self, unix: i64, style: TimeStyle, cx: &App) -> Time {
        format::timestamp(cx.lang(), unix, style)
    }

    fn activate(&self, activation: Activation, window: &mut Window, cx: &mut App) {
        match activation.target {
            Target::Link { url, masked } => follow(self.channel, url, masked, window, cx),
            Target::User(id) => popups::profile::open(self.channel, Snowflake(id), activation.position, window, cx),
            Target::Channel(id) => {
                let key = self.key(id);
                act(cx, |core| async move { core.go_to_channel(key).await });
            }
            Target::Role(_) | Target::Command(_) => {}
        }
    }
}

/// Opens a link. Those of this server are places of the application.
pub fn follow(from: Key, url: SharedString, masked: bool, window: &mut Window, cx: &mut App) {
    let site = cx.core().read(|s| {
        let endpoints = &s.instance(from.instance)?.config.endpoints;
        Some(endpoints.api.origin().ascii_serialization())
    });
    match site.and_then(|site| place(&url, &site)) {
        Some((channel, Some(message))) => crate::shell::jump(from.with(channel), message, window, cx),
        Some((channel, None)) => {
            let known = cx.core().read(|s| s.channel(from.with(channel)).is_some());
            if known {
                cx.core().go(Location::Channel(from.with(channel)));
            } else {
                act(cx, |core| async move { core.go_to_channel(from.with(channel)).await });
            }
        }
        None => dialogs::link::open(url, masked, window, cx),
    }
}

/// The channel and message of a link such as `site/channels/1/2/3`.
fn place(url: &str, site: &str) -> Option<(Snowflake, Option<Snowflake>)> {
    let path = url.strip_prefix(site)?.strip_prefix("/channels/")?;
    let mut parts = path.trim_end_matches('/').split('/');
    parts.next()?;
    let channel = parts.next()?.parse().ok()?;
    let message = parts.next().map(str::parse).transpose().ok()?;
    parts.next().is_none().then_some((channel, message))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_to_messages_stay_inside() {
        let place = |url| place(url, "https://chat.example.org");
        let ids = |c, m: Option<u64>| Some((Snowflake(c), m.map(Snowflake)));
        assert_eq!(place("https://chat.example.org/channels/1/2/3"), ids(2, Some(3)));
        assert_eq!(place("https://chat.example.org/channels/@me/2"), ids(2, None));
        for url in [
            "https://chat.example.org.evil.org/channels/1/2",
            "https://chat.example.org/channels/1",
            "https://chat.example.org/channels/1/2/x",
            "https://chat.example.org/channels/1/2/3/4",
            "https://discord.com/channels/1/2/3",
        ] {
            assert_eq!(place(url), None, "{url}");
        }
    }
}
