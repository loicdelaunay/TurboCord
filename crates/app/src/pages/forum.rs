//! The posts of a forum, most recent first.

use crate::{
    bridge::follow,
    chat::{Preview, preview},
    format,
    i18n::{Translate, chat, pages as t},
    images, menus,
    shared::{AppExt, act},
};
use gpui_kit::{prelude::*, *};
use std::collections::HashMap;
use turbocord_core::{Change, Key, Snowflake, client::ThreadQuery, state::PostOrder};
use turbocord_ui::{
    UiExt,
    avatar::Avatar,
    base::tag,
    controls::{Emphasis, button},
    icons::Glyph,
    media::Source,
    page::{EmptyState, message_skeletons},
    theme::{ColorRole, Type, TypeExt, color, tint},
};

pub struct Forum {
    channel: Key,
    /// By post; the state does not keep them.
    first: HashMap<Snowflake, Preview>,
    loaded: u32,
    has_more: bool,
    loading: bool,
    failed: bool,
    _follow: Subscription,
}

struct Post {
    key: Key,
    name: String,
    count: u32,
    last: u64,
    author: Option<(SharedString, Option<Source>)>,
    tags: Vec<String>,
    archived: bool,
    unread: bool,
}

impl Forum {
    pub fn new(channel: Key, cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, move |this: &mut Self, batch, cx| {
            let guild = cx.core().read(|s| s.guild_of(channel));
            if guild.is_some_and(|g| batch.has(Change::Channels(g)) || batch.has(Change::Unread(g))) {
                cx.notify();
            }
            // The first attempt may come before the connection.
            if this.failed && batch.connection(channel.instance) {
                this.load(cx);
            }
        });
        let mut this = Self {
            channel,
            first: HashMap::new(),
            loaded: 0,
            has_more: false,
            loading: false,
            failed: false,
            _follow: follow,
        };
        this.load(cx);
        this
    }

    pub fn channel(&self) -> Key {
        self.channel
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        (self.loading, self.failed) = (true, false);
        let channel = self.channel;
        let query = ThreadQuery { offset: self.loaded, ..Default::default() };
        let core = cx.core().clone();
        cx.spawn(async move |this, cx| {
            let found = core.load_posts(channel, query).await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                match found {
                    Ok(forum) => {
                        this.loaded += forum.posts.len() as u32;
                        this.has_more = forum.has_more && !forum.posts.is_empty();
                        for (post, message) in forum.first_messages {
                            this.first.extend(preview(channel.with(post), message, cx).map(|p| (post, p)));
                        }
                    }
                    Err(_) => this.failed = true,
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn posts(&self, cx: &App) -> Vec<Post> {
        let channel = self.channel;
        cx.core().read(|s| {
            let Some(instance) = s.instance(channel.instance) else { return Vec::new() };
            let guild = instance.guild_of(channel.id);
            let post = |key: Key| {
                let thread = s.channel(key)?;
                let author = thread.owner_id.and_then(|id| s.user(channel.with(id)));
                let tags = thread.applied_tags.iter().filter_map(|t| guild?.tag(channel.id, *t));
                Some(Post {
                    key,
                    name: thread.name.clone().unwrap_or_default(),
                    count: thread.message_count,
                    last: thread.last_message_id.unwrap_or(thread.id).timestamp_ms(),
                    author: author.map(|u| {
                        let avatar = images::member_avatar(instance, guild.map(|g| g.info.id), u, 20.0);
                        (s.display_name(channel, u).to_owned().into(), avatar)
                    }),
                    tags: tags.map(|t| t.name.clone()).collect(),
                    archived: thread.thread_metadata.as_ref().is_some_and(|m| m.archived),
                    unread: instance.is_unread(key.id),
                })
            };
            s.posts(channel, PostOrder::LastActivity, &[]).into_iter().filter_map(post).collect()
        })
    }

    fn card(&self, post: Post, now: u64, cx: &App) -> impl IntoElement + use<> {
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        let key = post.key;
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let ago = format::relative(lang, -((now.saturating_sub(post.last) / 1000) as i64));
        let mut detail = format!("{} · {ago}", chat::thread_messages(lang, u64::from(post.count)));
        if post.archived {
            detail = format!("{detail} · {}", cx.t(t::ARCHIVED));
        }
        let excerpt = self
            .first
            .get(&key.id)
            .map(|p| cx.core().read(|s| turbocord_core::markup::plain(s, key, &p.message.content)));
        let tags = post.tags.into_iter().map(|t| {
            tag(t, ColorRole::SECONDARY_CONTAINER, ColorRole::ON_SECONDARY_CONTAINER).rounded_full().px(px(8.0))
        });
        div()
            .id(("post", key.id.0))
            .role(Role::Button)
            .aria_label(post.name.clone())
            .tab_index(0)
            .flex()
            .flex_col()
            .w_full()
            .gap(px(m.gap * 0.75))
            .p(px(m.padding))
            .rounded(cx.ui().radius(16.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .cursor_pointer()
            .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.08)))
            .child(div().flex().flex_wrap().gap(px(4.0)).children(tags.collect::<Vec<_>>()))
            .child(
                div()
                    .type_scale(Type::Title)
                    .when(post.unread, |d| d.font_weight(FontWeight::BOLD))
                    .truncate()
                    .child(post.name),
            )
            .children(excerpt.filter(|e| !e.is_empty()).map(|e| div().truncate().text_color(muted).child(e)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .type_scale(Type::Small)
                    .text_color(muted)
                    .children(post.author.map(|(name, avatar)| {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(Avatar::new("author", name.clone(), 20.0).image(avatar))
                            .child(name)
                            .child("·")
                    }))
                    .child(detail),
            )
            .on_click(move |_, _, cx| act(cx, |core| async move { core.go_to_channel(key).await }))
            .on_mouse_down(MouseButton::Right, move |e, window, cx| {
                menus::channel::open(key, e.position, window, cx);
            })
    }
}

impl Render for Forum {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let posts = self.posts(cx);
        let page = div().id("forum").size_full().overflow_y_scroll().p(px(m.padding));
        if posts.is_empty() {
            return page.child(if self.loading {
                message_skeletons(6, cx).into_any_element()
            } else if self.failed {
                EmptyState::new(Glyph::CloudOff, cx.t(t::POSTS_ERROR)).into_any_element()
            } else {
                EmptyState::new(Glyph::Forum, cx.t(t::NO_POSTS)).into_any_element()
            });
        }
        let now = turbocord_core::clock::now_ms();
        let cards: Vec<_> = posts.into_iter().map(|p| self.card(p, now, cx)).collect();
        let more = (self.has_more || self.failed).then(|| {
            button("more", cx.t(t::LOAD_MORE), Emphasis::Tonal, cx)
                .disabled(self.loading)
                .on_click(cx.listener(|this, _, _, cx| this.load(cx)))
        });
        page.child(
            div()
                .flex()
                .flex_col()
                .w_full()
                .max_w(px(900.0))
                .mx_auto()
                .gap(px(m.gap))
                .children(cards)
                .children(more.map(|b| div().flex().justify_center().child(b))),
        )
    }
}
