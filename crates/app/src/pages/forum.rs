//! The posts of a forum: sorted, filtered by tag and by name.

use crate::{
    bridge::follow,
    chat::{Preview, preview},
    dialogs, format,
    i18n::{Translate, chat, find, pages as t},
    images, menus,
    shared::{AppExt, act},
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use std::{collections::HashMap, time::Duration};
use turbocord_core::{Change, Key, Snowflake, client::ThreadQuery, state::PostOrder};
use turbocord_model::{ChannelFlags, ForumTag, Permissions};
use turbocord_ui::{
    UiExt,
    avatar::Avatar,
    base::tag,
    controls::{Emphasis, SearchBox, button, chip, segmented},
    icons::{Glyph, icon},
    media::Source,
    page::{EmptyState, message_skeletons},
    theme::{ColorRole, Type, TypeExt, color, tint},
};

pub struct Forum {
    channel: Key,
    /// By post; the state does not keep them.
    first: HashMap<Snowflake, Preview>,
    loaded: u32,
    order: PostOrder,
    tags: Vec<Snowflake>,
    query: Entity<InputState>,
    /// Waits for the end of the typing, then asks the server.
    searching: Option<Task<()>>,
    has_more: bool,
    loading: bool,
    failed: bool,
    /// Answers to former filters are ignored.
    generation: u32,
    _subscriptions: [Subscription; 2],
}

struct Post {
    key: Key,
    name: String,
    count: u32,
    last: u64,
    author: Option<(SharedString, Option<Source>)>,
    tags: Vec<String>,
    archived: bool,
    pinned: bool,
    unread: bool,
}

/// "🐛 Bug". Custom emoji are left out: a line of text cannot hold them.
pub fn tag_name(tag: &ForumTag) -> String {
    let emoji = tag.emoji_name.as_ref().filter(|_| tag.emoji_id.is_none());
    emoji.into_iter().chain([&tag.name]).cloned().collect::<Vec<_>>().join(" ")
}

impl Forum {
    pub fn new(channel: Key, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = cx.t(find::FIND_POST);
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let typed = cx.subscribe(&query, |this: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.searching = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(400)).await;
                    let _ = this.update(cx, |this, cx| this.restart(cx));
                }));
                cx.notify();
            }
        });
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
            order: PostOrder::LastActivity,
            tags: Vec::new(),
            query,
            searching: None,
            has_more: false,
            loading: false,
            failed: false,
            generation: 0,
            _subscriptions: [follow, typed],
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
        let (channel, generation) = (self.channel, self.generation);
        let name = self.query.read(cx).value().trim().to_owned();
        let query = ThreadQuery {
            offset: self.loaded,
            name: Some(name).filter(|n| !n.is_empty()),
            tags: self.tags.clone(),
            by_creation: self.order == PostOrder::Creation,
            ..Default::default()
        };
        let core = cx.core().clone();
        cx.spawn(async move |this, cx| {
            let found = core.load_posts(channel, query).await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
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

    /// Asks again from the start, with the filters of now.
    fn restart(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        (self.loading, self.loaded, self.has_more) = (false, 0, false);
        self.load(cx);
    }

    fn posts(&self, cx: &App) -> Vec<Post> {
        let channel = self.channel;
        let wanted = self.query.read(cx).value().trim().to_lowercase();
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
                    tags: tags.map(tag_name).collect(),
                    pinned: thread.flags.contains(ChannelFlags::PINNED),
                    archived: thread.thread_metadata.as_ref().is_some_and(|m| m.archived),
                    unread: instance.is_unread(key.id),
                })
            };
            let known = s.posts(channel, self.order, &self.tags).into_iter().filter_map(post);
            known.filter(|p| p.name.to_lowercase().contains(&wanted)).collect()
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
        let labels = post.pinned.then(|| cx.t(find::PINNED_POST));
        let pinned = labels.map(|label| {
            div()
                .flex()
                .items_center()
                .gap(px(3.0))
                .type_scale(Type::Small)
                .text_color(color(ColorRole::PRIMARY))
                .child(icon(Glyph::PinFill, px(13.0)))
                .child(label)
                .into_any_element()
        });
        let tags = post.tags.into_iter().map(|t| {
            tag(t, ColorRole::SECONDARY_CONTAINER, ColorRole::ON_SECONDARY_CONTAINER)
                .rounded_full()
                .px(px(8.0))
                .into_any_element()
        });
        let tags: Vec<_> = pinned.into_iter().chain(tags).collect();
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
            .when(!tags.is_empty(), |d| d.child(div().flex().flex_wrap().items_center().gap(px(4.0)).children(tags)))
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

impl Forum {
    /// Search, sorting, tags, and the button to write.
    fn tools(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let m = *cx.ui().metrics();
        let channel = self.channel;
        let (known, can_post) = cx.core().read(|s| {
            let tags = s.channel(channel).map(|c| c.available_tags.clone()).unwrap_or_default();
            (tags, s.permissions(channel).contains(Permissions::SEND_MESSAGES))
        });
        let post = can_post.then(|| {
            button("post", cx.t(find::NEW_POST), Emphasis::Filled, cx)
                .on_click(move |_, window, cx| dialogs::post::open(channel, window, cx))
        });
        let this = cx.weak_entity();
        let options = [("activity", find::SORT_ACTIVITY), ("creation", find::SORT_CREATION)];
        let selected = if self.order == PostOrder::Creation { "creation" } else { "activity" };
        let sort = segmented(
            "sort",
            cx.t(find::SORT),
            options.map(|(key, label)| (key.into(), cx.t(label))),
            selected,
            move |key, _, cx| {
                let order = if key == "creation" { PostOrder::Creation } else { PostOrder::LastActivity };
                let _ = this.update(cx, |this, cx| {
                    this.order = order;
                    this.restart(cx);
                });
            },
            cx,
        );
        let tags = known.into_iter().map(|tag| {
            let id = tag.id;
            chip(
                ("tag", id.0),
                tag_name(&tag),
                self.tags.contains(&id),
                cx.listener(move |this, on: &bool, _, cx| {
                    this.tags.retain(|t| *t != id);
                    this.tags.extend(on.then_some(id));
                    this.restart(cx);
                }),
            )
        });
        let tags: Vec<_> = tags.collect();
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(m.gap))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(m.gap))
                    .child(div().flex_1().min_w_0().child(SearchBox::new("query", &self.query)))
                    .children(post),
            )
            .child(div().flex().flex_wrap().items_center().gap(px(m.gap)).child(sort).children(tags))
    }
}

impl Render for Forum {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let posts = self.posts(cx);
        let filtered = !self.tags.is_empty() || !self.query.read(cx).value().trim().is_empty();
        let column = div().flex().flex_col().w_full().max_w(px(900.0)).mx_auto().gap(px(m.gap)).child(self.tools(cx));
        let page = div().id("forum").size_full().overflow_y_scroll().p(px(m.padding));
        if posts.is_empty() {
            return page.child(column.child(if self.loading {
                message_skeletons(6, cx).into_any_element()
            } else if self.failed {
                EmptyState::new(Glyph::CloudOff, cx.t(t::POSTS_ERROR)).into_any_element()
            } else {
                let text = if filtered { find::NO_MATCH } else { t::NO_POSTS };
                EmptyState::new(Glyph::Forum, cx.t(text)).into_any_element()
            }));
        }
        let now = turbocord_core::clock::now_ms();
        let cards: Vec<_> = posts.into_iter().map(|p| self.card(p, now, cx)).collect();
        let more = (self.has_more || self.failed).then(|| {
            button("more", cx.t(t::LOAD_MORE), Emphasis::Tonal, cx)
                .disabled(self.loading)
                .on_click(cx.listener(|this, _, _, cx| this.load(cx)))
        });
        page.child(column.children(cards).children(more.map(|b| div().flex().justify_center().child(b))))
    }
}
