use crate::{
    bridge::follow,
    cache::Cache,
    files::Downloader,
    format,
    i18n::{Text, Translate, lighten as l, preferences as p, settings as t},
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Change, Lighten, Settings};
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, button, segmented, switch},
    page::{SettingRow, setting_group},
};

pub struct Chat {
    /// What the pictures take on the disk, once counted.
    used: Option<u64>,
    _follow: Subscription,
}

/// In megabytes.
const SIZES: [u32; 5] = [0, 64, 256, 1024, 4096];

fn cache(cx: &App) -> Cache {
    cx.global::<Downloader>().downloads.cache.clone()
}

impl Chat {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |_, batch, cx| {
            if batch.has(Change::Settings) {
                cx.notify();
            }
        });
        let mut this = Self { used: None, _follow: follow };
        this.measure(false, cx);
        this
    }

    fn measure(&mut self, clear: bool, cx: &mut Context<Self>) {
        let cache = cache(cx);
        cx.spawn(async move |this, cx| {
            let work = cx.background_executor().spawn(async move {
                if clear {
                    cache.clear();
                }
                cache.measure()
            });
            let used = work.await;
            let _ = this.update(cx, |this, cx| {
                this.used = Some(used);
                cx.notify();
            });
        })
        .detach();
    }
}

/// A setting that is on or off.
pub fn toggle(
    id: &'static str,
    title: Text,
    detail: Option<Text>,
    on: bool,
    change: fn(&mut Settings, bool),
    cx: &App,
) -> AnyElement {
    let control = switch(id, cx.t(title), on, move |on, _, cx| {
        let on = *on;
        cx.core().update_settings(|s| change(s, on));
    });
    let row = SettingRow::new(cx.t(title)).control(control);
    match detail {
        Some(detail) => row.detail(cx.t(detail)),
        None => row,
    }
    .into_any_element()
}

impl Render for Chat {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (chat, typing, members) =
            cx.core().read(|s| (s.settings.chat.clone(), s.settings.send_typing, s.settings.show_member_list));
        let writing = [
            toggle("typing", t::SEND_TYPING, None, typing, |s, on| s.send_typing = on, cx),
            toggle(
                "ping",
                p::REPLY_PING,
                Some(p::REPLY_PING_DETAIL),
                chat.reply_ping,
                |s, on| s.chat.reply_ping = on,
                cx,
            ),
            toggle(
                "emoticons",
                p::EMOTICONS,
                Some(p::EMOTICONS_DETAIL),
                chat.emoticons,
                |s, on| s.chat.emoticons = on,
                cx,
            ),
        ];
        let reading = [
            toggle(
                "media",
                p::SHOW_MEDIA,
                Some(p::SHOW_MEDIA_DETAIL),
                chat.show_media,
                |s, on| s.chat.show_media = on,
                cx,
            ),
            toggle("embeds", p::SHOW_EMBEDS, None, chat.show_embeds, |s, on| s.chat.show_embeds = on, cx),
            toggle("members", t::SHOW_MEMBERS, None, members, |s, on| s.show_member_list = on, cx),
        ];
        let lang = cx.lang();
        let sizes = SIZES.map(|size| {
            let label = match size {
                0 => cx.t(p::CACHE_NONE),
                size => format::bytes(lang, u64::from(size) << 20).into(),
            };
            (size.to_string().into(), label)
        });
        // One written by hand in the file is shown as the closest.
        let current = SIZES.into_iter().min_by_key(|s| s.abs_diff(chat.cache_size)).unwrap_or(256);
        let choose = segmented(
            "cache",
            cx.t(p::CACHE),
            sizes,
            current.to_string(),
            |size, _, cx| {
                if let Ok(size) = size.parse() {
                    cx.core().update_settings(|s| s.chat.cache_size = size);
                }
            },
            cx,
        );
        let used = format::bytes(lang, self.used.unwrap_or(0));
        let clear = button("clear", cx.t(p::CLEAR_CACHE), Emphasis::Text, cx)
            .disabled(self.used == Some(0))
            .on_click(cx.listener(|this, _, _, cx| this.measure(true, cx)));
        let storage = [SettingRow::new(cx.t(p::CACHE))
            .detail(p::cache_detail(lang, used))
            .control(div().flex().flex_wrap().items_center().gap(px(cx.ui().metrics().gap)).child(choose).child(clear))
            .below()
            .into_any_element()];
        const WHEN: [(Lighten, Text); 3] =
            [(Lighten::Ask, l::ASK), (Lighten::Automatic, l::AUTOMATIC), (Lighten::Never, l::NEVER)];
        let when = WHEN.iter().position(|(when, _)| *when == chat.lighten).unwrap_or(0);
        let when = segmented(
            "lighten",
            cx.t(l::LARGE),
            WHEN.iter().enumerate().map(|(i, (_, name))| (i.to_string().into(), cx.t(*name))),
            when.to_string(),
            |when, _, cx| {
                if let Some((when, _)) = when.parse().ok().and_then(|i: usize| WHEN.get(i)) {
                    cx.core().update_settings(|s| s.chat.lighten = *when);
                }
            },
            cx,
        );
        let large = SettingRow::new(cx.t(l::LARGE)).detail(cx.t(l::LARGE_DETAIL)).control(when).below();
        let mut attachments = vec![large.into_any_element()];
        if chat.lighten != Lighten::Never {
            attachments.push(toggle(
                "lighten-all",
                l::ALL,
                Some(l::ALL_DETAIL),
                chat.lighten_all,
                |s, on| s.chat.lighten_all = on,
                cx,
            ));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(cx.ui().metrics().padding))
            .child(setting_group(Some(cx.t(p::WRITING)), writing, cx))
            .child(setting_group(Some(cx.t(l::FILES)), attachments, cx))
            .child(setting_group(Some(cx.t(p::READING)), reading, cx))
            .child(setting_group(Some(cx.t(p::STORAGE)), storage, cx))
    }
}
