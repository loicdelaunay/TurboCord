//! The title of the window, as task bars show it.

use crate::shared::{AppExt, with_window};
use gpui_kit::{App, Global, SharedString};

#[derive(Default)]
struct Shown(SharedString);

impl Global for Shown {}

pub fn refresh(cx: &mut App) {
    let title = cx.core().read(|s| {
        let mentions = if s.settings.notifications.badge { s.total_badge().mentions } else { 0 };
        let place = s.tabs().active().location.channel().map(|key| {
            let name = s.channel_name(key);
            match s.guild_of(key).and_then(|g| s.guild(g)) {
                Some(guild) => format!("#{name} | {}", guild.info.name),
                None => name,
            }
        });
        let count = if mentions > 0 { format!("({mentions}) ") } else { String::new() };
        match place.filter(|p| !p.is_empty()) {
            Some(place) => format!("{count}{place} – TurboCord"),
            None => format!("{count}TurboCord"),
        }
    });
    if cx.default_global::<Shown>().0 != title.as_str() {
        cx.set_global(Shown(title.clone().into()));
        with_window(cx, move |window, _| window.set_window_title(&title));
    }
}
