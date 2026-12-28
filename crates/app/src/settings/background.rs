//! What happens without the window, and what notifications say.

use crate::{
    background::{autostart, notify},
    bridge::follow,
    i18n::{Text, Translate, background as t},
    overlay,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Change, Settings};
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, button, switch},
    page::{SettingRow, setting_group},
};

pub struct Background {
    /// Read from the system, which the user can change without us.
    autostart: bool,
    _follow: Subscription,
}

fn toggle(
    id: &'static str,
    title: Text,
    detail: Option<Text>,
    on: bool,
    set: fn(&mut Settings, bool),
    cx: &App,
) -> AnyElement {
    let row = SettingRow::new(cx.t(title)).control(switch(id, cx.t(title), on, move |on, _, cx| {
        let on = *on;
        cx.core().update_settings(|s| set(s, on));
    }));
    match detail {
        Some(detail) => row.detail(cx.t(detail)),
        None => row,
    }
    .into_any_element()
}

impl Background {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |_, batch, cx| {
            if batch.has(Change::Settings) {
                cx.notify();
            }
        });
        Self { autostart: autostart::is_enabled(), _follow: follow }
    }

    /// Writes where the system looks, off the interface.
    fn set_autostart(&mut self, enabled: bool, hidden: bool, cx: &mut Context<Self>) {
        self.autostart = enabled;
        cx.notify();
        let work = cx.background_spawn(async move { autostart::set(enabled, hidden) });
        cx.spawn(async move |this, cx| {
            if let Err(e) = work.await {
                tracing::warn!("the start with the session was not changed: {e:#}");
                let _ = this.update(cx, |this, cx| {
                    this.autostart = autostart::is_enabled();
                    overlay::toast(cx.t(t::AUTOSTART_FAILED), cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

impl Render for Background {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = cx.core().read(|s| s.settings.clone());
        let n = &s.notifications;
        let hidden = s.start_hidden;
        let start = SettingRow::new(cx.t(t::AUTOSTART)).control(switch(
            "autostart",
            cx.t(t::AUTOSTART),
            self.autostart,
            cx.listener(move |this, on: &bool, _, cx| this.set_autostart(*on, hidden, cx)),
        ));
        let mut window = vec![
            toggle("run", t::RUN, Some(t::RUN_DETAIL), s.run_in_background, |s, on| s.run_in_background = on, cx),
            start.into_any_element(),
        ];
        if self.autostart {
            let row = SettingRow::new(cx.t(t::HIDDEN)).detail(cx.t(t::HIDDEN_DETAIL)).control(switch(
                "hidden",
                cx.t(t::HIDDEN),
                hidden,
                cx.listener(|this, on: &bool, _, cx| {
                    let on = *on;
                    cx.core().update_settings(|s| s.start_hidden = on);
                    this.set_autostart(true, on, cx);
                }),
            ));
            window.push(row.into_any_element());
        }
        let quit = button("quit", cx.t(t::STOP), Emphasis::Tonal, cx).on_click(|_, _, cx| cx.quit());
        window.push(SettingRow::new(cx.t(t::QUIT)).detail(cx.t(t::QUIT_DETAIL)).control(quit).into_any_element());
        let mut shown = vec![toggle(
            "notify",
            t::NOTIFY,
            Some(t::NOTIFY_DETAIL),
            n.enabled,
            |s, on| s.notifications.enabled = on,
            cx,
        )];
        if n.enabled {
            shown.extend([
                toggle("sound", t::SOUND, None, n.sound, |s, on| s.notifications.sound = on, cx),
                toggle(
                    "content",
                    t::CONTENT,
                    Some(t::CONTENT_DETAIL),
                    n.show_content,
                    |s, on| s.notifications.show_content = on,
                    cx,
                ),
            ]);
        }
        shown.push(toggle("badge", t::BADGE, None, n.badge, |s, on| s.notifications.badge = on, cx));
        let test = button("test", cx.t(t::TRY), Emphasis::Tonal, cx).on_click(|_, _, cx| notify::test(cx));
        div()
            .flex()
            .flex_col()
            .gap(px(cx.ui().metrics().padding))
            .child(setting_group(Some(cx.t(t::WINDOW_GROUP)), window, cx))
            .child(setting_group(Some(cx.t(t::NOTIFY_GROUP)), shown, cx))
            .child(div().flex().child(test))
    }
}
