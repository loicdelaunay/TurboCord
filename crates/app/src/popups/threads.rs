//! The threads of a channel: active and archived, by name.

use super::panel;
use crate::{
    dialogs, format,
    i18n::{Translate, chat, find, popups as t},
    overlay,
    shared::{AppExt, act},
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use turbocord_core::{
    Key,
    client::{ArchivedThreads, ThreadQuery},
    state::PostOrder,
};
use turbocord_model::{ChannelKind, Permissions};
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, SearchBox, button, chip},
    icons::{Glyph, icon},
    page::{EmptyState, message_skeletons},
    theme::{ColorRole, Type, TypeExt, color, tint},
};

pub fn open(channel: Key, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| {
        let hint = cx.t(find::FIND_THREAD);
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let typed = cx.subscribe(&query, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let mut this =
            Threads { channel, query, archived: false, before: None, loading: false, loaded: false, _typed: typed };
        this.load_active(cx);
        this
    });
    let field = view.read(cx).query.clone();
    panel::open(view, Some(at), window, cx);
    field.update(cx, |field, cx| field.focus(window, cx));
}

struct Threads {
    channel: Key,
    query: Entity<InputState>,
    archived: bool,
    /// The date to go on from in the archives, when there is more.
    before: Option<String>,
    loading: bool,
    /// The archives were asked at least once.
    loaded: bool,
    _typed: Subscription,
}

struct Thread {
    key: Key,
    name: String,
    count: u32,
    last: u64,
    archived: bool,
    private: bool,
    joined: bool,
}

impl Threads {
    /// Known ones show at once; the server may have others.
    fn load_active(&mut self, cx: &mut Context<Self>) {
        let (core, channel) = (cx.core().clone(), self.channel);
        self.loading = true;
        cx.spawn(async move |this, cx| {
            let _ = core.load_posts(channel, ThreadQuery::default()).await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn load_archived(&mut self, cx: &mut Context<Self>) {
        let (core, channel, before) = (cx.core().clone(), self.channel, self.before.take());
        (self.loading, self.loaded) = (true, true);
        cx.spawn(async move |this, cx| {
            let found = core.load_archived(channel, ArchivedThreads::Public, before).await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                if let Ok(found) = found {
                    let last = found.posts.last().filter(|_| found.has_more);
                    this.before = last.and_then(|key| {
                        cx.core().read(|s| s.channel(*key)?.thread_metadata.as_ref()?.archive_timestamp.clone())
                    });
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn threads(&self, cx: &App) -> Vec<Thread> {
        let wanted = self.query.read(cx).value().trim().to_lowercase();
        cx.core().read(|s| {
            let one = |key: Key| {
                let thread = s.channel(key)?;
                Some(Thread {
                    key,
                    name: s.channel_name(key),
                    count: thread.message_count,
                    last: thread.last_message_id.unwrap_or(thread.id).timestamp_ms(),
                    archived: thread.thread_metadata.as_ref().is_some_and(|m| m.archived),
                    private: thread.kind == ChannelKind::PrivateThread,
                    joined: s.instance(key.instance).is_some_and(|i| i.follows(key.id)),
                })
            };
            let known = s.posts(self.channel, PostOrder::LastActivity, &[]).into_iter().filter_map(one);
            let shown = known.filter(|t| t.archived == self.archived && t.name.to_lowercase().contains(&wanted));
            shown.collect()
        })
    }

    fn row(thread: Thread, now: u64, cx: &App) -> AnyElement {
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        let key = thread.key;
        let ago = format::relative(lang, -((now.saturating_sub(thread.last) / 1000) as i64));
        let glyph = if thread.private { Glyph::Lock } else { Glyph::Thread };
        div()
            .id(("thread", key.id.0))
            .role(Role::Button)
            .aria_label(thread.name.clone())
            .tab_index(0)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(m.gap))
            .px(px(m.padding))
            .py(px(m.gap))
            .rounded(cx.ui().radius(12.0))
            .bg(color(ColorRole::SURFACE_CONTAINER))
            .cursor_pointer()
            .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.12)))
            .child(icon(glyph, px(m.icon_small)))
            .child(
                div().flex_1().min_w_0().child(div().truncate().type_scale(Type::Label).child(thread.name)).child(
                    div()
                        .truncate()
                        .type_scale(Type::Small)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(format!("{} · {ago}", chat::thread_messages(lang, u64::from(thread.count)))),
                ),
            )
            .on_click(move |_, window, cx| {
                overlay::close(window, cx);
                act(cx, |core| async move { core.go_to_channel(key).await });
            })
            .on_mouse_down(MouseButton::Right, move |e, window, cx| {
                crate::menus::channel::open(key, e.position, window, cx);
            })
            .into_any_element()
    }
}

impl Render for Threads {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let channel = self.channel;
        let threads = self.threads(cx);
        let can_create = cx.core().read(|s| s.permissions(channel).contains(Permissions::CREATE_PUBLIC_THREADS));
        let create = can_create.then(|| {
            button("create", cx.t(t::CREATE_THREAD), Emphasis::Tonal, cx)
                .on_click(move |_, window, cx| {
                    overlay::close(window, cx);
                    dialogs::thread::open(channel, None, window, cx);
                })
                .into_any_element()
        });
        let tabs = [(false, find::ACTIVE), (true, find::ARCHIVED)].map(|(archived, label)| {
            chip(
                ("tab", usize::from(archived)),
                cx.t(label),
                self.archived == archived,
                cx.listener(move |this, _: &bool, _, cx| {
                    this.archived = archived;
                    if archived && !this.loaded {
                        this.load_archived(cx);
                    }
                    cx.notify();
                }),
            )
        });
        let content = if threads.is_empty() {
            if self.loading {
                message_skeletons(3, cx).into_any_element()
            } else {
                let title = if self.archived { find::NO_ARCHIVED } else { t::NO_THREADS };
                EmptyState::new(Glyph::Thread, cx.t(title)).detail(cx.t(t::NO_THREADS_DETAIL)).into_any_element()
            }
        } else {
            let now = turbocord_core::clock::now_ms();
            let title = |text| turbocord_ui::channels::section_title(cx.t(text), cx).flex_none();
            let (mine, others): (Vec<_>, Vec<_>) = threads.into_iter().partition(|t| t.joined && !self.archived);
            let mut rows = Vec::new();
            let both = !mine.is_empty() && !others.is_empty();
            for (heading, list) in [(find::JOINED, mine), (find::OTHERS, others)] {
                if both {
                    rows.push(title(heading).into_any_element());
                }
                rows.extend(list.into_iter().map(|t| Self::row(t, now, cx)));
            }
            let more = (self.archived && self.before.is_some()).then(|| {
                div().flex().flex_none().justify_center().child(
                    button("more", cx.t(find::LOAD_MORE), Emphasis::Tonal, cx)
                        .disabled(self.loading)
                        .on_click(cx.listener(|this, _, _, cx| this.load_archived(cx))),
                )
            });
            panel::list("threads").children(rows).children(more).into_any_element()
        };
        let head = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(8.0))
            .px(px(12.0))
            .pb(px(4.0))
            .child(SearchBox::new("query", &self.query))
            .child(div().flex().gap(px(8.0)).children(tabs));
        let body = div().flex().flex_col().flex_1().min_h_0().child(head).child(content);
        panel::frame(cx.t(t::THREADS), Glyph::Thread, create.into_iter().collect(), body.into_any_element(), window, cx)
    }
}
