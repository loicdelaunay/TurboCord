use super::panel;
use crate::{
    dialogs, format,
    i18n::{Translate, chat, popups as t},
    overlay,
    shared::{AppExt, act},
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Key, client::ThreadQuery, state::PostOrder};
use turbocord_model::Permissions;
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, button},
    icons::{Glyph, icon},
    page::EmptyState,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

/// The threads of a channel.
pub fn open(channel: Key, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| {
        // Known ones show at once; the server may have others.
        cx.spawn(async move |this: WeakEntity<Threads>, cx| {
            let core = cx.update(|cx| cx.core().clone());
            let _ = core.load_posts(channel, ThreadQuery::default()).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
        Threads { channel }
    });
    panel::open(view, Some(at), window, cx);
}

struct Threads {
    channel: Key,
}

impl Render for Threads {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let channel = self.channel;
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        let (threads, can_create) = cx.core().read(|s| {
            let known = s.posts(channel, PostOrder::LastActivity, &[]).into_iter().filter_map(|key| {
                let thread = s.channel(key)?;
                let last = thread.last_message_id.unwrap_or(thread.id);
                Some((key, s.channel_name(key), thread.message_count, last.timestamp_ms()))
            });
            (known.collect::<Vec<_>>(), s.permissions(channel).contains(Permissions::CREATE_PUBLIC_THREADS))
        });
        let create = can_create.then(|| {
            button("create", cx.t(t::CREATE_THREAD), Emphasis::Tonal, cx)
                .on_click(move |_, window, cx| {
                    overlay::close(window, cx);
                    dialogs::thread::open(channel, None, window, cx);
                })
                .into_any_element()
        });
        let content = if threads.is_empty() {
            EmptyState::new(Glyph::Thread, cx.t(t::NO_THREADS)).detail(cx.t(t::NO_THREADS_DETAIL)).into_any_element()
        } else {
            let now = turbocord_core::clock::now_ms();
            let rows = threads.into_iter().map(|(key, name, count, last)| {
                let ago = format::relative(lang, -((now.saturating_sub(last) / 1000) as i64));
                div()
                    .id(("thread", key.id.0))
                    .role(Role::Button)
                    .tab_index(0)
                    .flex()
                    .items_center()
                    .gap(px(m.gap))
                    .px(px(m.padding))
                    .py(px(m.gap))
                    .rounded(cx.ui().radius(12.0))
                    .bg(color(ColorRole::SURFACE_CONTAINER))
                    .cursor_pointer()
                    .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.12)))
                    .child(icon(Glyph::Thread, px(m.icon_small)))
                    .child(
                        div().flex_1().min_w_0().child(div().truncate().type_scale(Type::Label).child(name)).child(
                            div()
                                .truncate()
                                .type_scale(Type::Small)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                .child(format!("{} · {ago}", chat::thread_messages(lang, u64::from(count)))),
                        ),
                    )
                    .on_click(move |_, window, cx| {
                        overlay::close(window, cx);
                        act(cx, |core| async move { core.go_to_channel(key).await });
                    })
            });
            panel::list("threads").children(rows.collect::<Vec<_>>()).into_any_element()
        };
        panel::frame(cx.t(t::THREADS), Glyph::Thread, create.into_iter().collect(), content, cx)
    }
}
