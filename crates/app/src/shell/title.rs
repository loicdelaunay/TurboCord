//! The title of the window, as task bars show it.

use crate::shared::{AppExt, with_window};
use gpui_kit::{App, Global, SharedString, WindowId};

/// What was set last, and on which window: one opened again starts without it.
#[derive(Default, PartialEq)]
struct Shown(Option<(WindowId, SharedString)>);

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
    let Some(window) = cx.shared().window.as_ref().map(|w| w.handle.window_id()) else { return };
    let shown = Shown(Some((window, title.clone().into())));
    if *cx.default_global::<Shown>() != shown {
        cx.set_global(shown);
        with_window(cx, move |window, _| window.set_window_title(&title));
    }
}

#[cfg(test)]
mod tests {
    use super::refresh;
    use crate::testing;
    use gpui_kit::TestAppContext;

    #[gpui_kit::test]
    fn a_window_opened_again_gets_its_title(cx: &mut TestAppContext) {
        for time in ["first", "second"] {
            let cx = testing::window(cx);
            assert_ne!(cx.window_title().as_deref(), Some("TurboCord"));
            cx.update(|_, cx| refresh(cx));
            cx.run_until_parked();
            assert_eq!(cx.window_title().as_deref(), Some("TurboCord"), "{time}");
        }
    }
}
