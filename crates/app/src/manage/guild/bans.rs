//! Banned people: finding one, letting them come back.

use crate::{
    dialogs::moderate::Moderated,
    i18n::{Translate, manage as t},
    manage::widgets::{Loaded, hint, person},
    overlay::{self, Confirm},
    shared::{AppExt, act_then, sleep},
    signals,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use std::{ops::Range, time::Duration};
use turbocord_core::{Core, Key, Snowflake};
use turbocord_model::Ban;
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, SearchBox, button},
    icons::Glyph,
    page::EmptyState,
    theme::{ColorRole, color, tint},
};

/// As many as the server gives at once.
const PAGE: usize = 1000;

pub struct Bans {
    guild: Key,
    query: Entity<InputState>,
    /// Without a search, or what a search found.
    bans: Loaded<Vec<Ban>>,
    has_more: bool,
    asking: Option<Task<()>>,
    scroll: UniformListScrollHandle,
    _subscriptions: Vec<Subscription>,
}

/// On the server when it can search, else among those it lists.
async fn find(core: &Core, guild: Key, query: String) -> turbocord_core::Result<Vec<Ban>> {
    if query.is_empty() {
        return core.bans(guild, None).await;
    }
    match core.search_bans(guild, query.clone()).await {
        Err(turbocord_core::Error::Client(turbocord_core::client::Error::Api { status: 404 | 405, .. })) => {
            let all = core.bans(guild, None).await?;
            let query = query.to_lowercase();
            let matches = |b: &Ban| {
                b.user.username.to_lowercase().contains(&query)
                    || b.user.display_name().to_lowercase().contains(&query)
                    || b.user.id.to_string() == query
            };
            Ok(all.into_iter().filter(matches).collect())
        }
        found => found,
    }
}

impl Bans {
    pub fn new(guild: Key, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = cx.t(t::SEARCH_BANS);
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let subscriptions = vec![
            cx.subscribe(&query, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.reload(true, cx);
                }
            }),
            signals::follow(cx, move |this: &mut Self, done: &Moderated, cx| {
                if done.guild == guild && done.gone {
                    this.reload(false, cx);
                }
            }),
        ];
        let mut this = Self {
            guild,
            query,
            bans: Loaded::Waiting,
            has_more: false,
            asking: None,
            scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        this.reload(false, cx);
        this
    }

    fn reload(&mut self, typing: bool, cx: &mut Context<Self>) {
        let (core, guild) = (cx.core().clone(), self.guild);
        let query = self.query.read(cx).value().trim().to_owned();
        self.asking = Some(cx.spawn(async move |this, cx| {
            if typing {
                sleep(&core, Duration::from_millis(300)).await;
            }
            let whole = query.is_empty();
            let result = find(&core, guild, query).await;
            let _ = this.update(cx, |this, cx| {
                this.asking = None;
                this.has_more = whole && result.as_ref().is_ok_and(|b| b.len() >= PAGE);
                this.bans = Loaded::from(result, cx);
                cx.notify();
            });
        }));
    }

    fn load_more(&mut self, cx: &mut Context<Self>) {
        let last = self.bans.ready().and_then(|b| b.last()).map(|b| b.user.id);
        if self.asking.is_some() || !self.has_more || last.is_none() {
            return;
        }
        let (core, guild) = (cx.core().clone(), self.guild);
        self.asking = Some(cx.spawn(async move |this, cx| {
            let result = core.bans(guild, last).await;
            let _ = this.update(cx, |this, cx| {
                this.asking = None;
                let new = result.unwrap_or_default();
                this.has_more = new.len() >= PAGE;
                if let Some(bans) = this.bans.ready_mut() {
                    bans.extend(new);
                }
                cx.notify();
            });
        }));
    }

    fn rows(&mut self, range: Range<usize>, height: f32, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let count = self.bans.ready().map_or(0, Vec::len);
        if range.end + 50 >= count && self.has_more && self.asking.is_none() {
            let this = cx.weak_entity();
            cx.defer(move |cx| _ = this.update(cx, |this, cx| this.load_more(cx)));
        }
        let m = *cx.ui().metrics();
        let guild = self.guild;
        let bans = self.bans.ready().map(Vec::as_slice).unwrap_or_default();
        let shown = bans.get(range).unwrap_or_default().iter();
        shown
            .map(|ban| {
                let id = ban.user.id;
                let name = ban.user.display_name().to_owned();
                let reason = ban.reason.clone().filter(|r| !r.is_empty());
                let reason = reason.unwrap_or_else(|| cx.t(t::NO_REASON).to_string());
                let detail = format!("{} · {reason}", ban.user.username);
                let named = name.clone();
                let this = cx.weak_entity();
                div()
                    .id(("ban", id.0))
                    .flex()
                    .items_center()
                    .w_full()
                    .h(px(height))
                    .px(px(m.gap))
                    .gap(px(m.gap))
                    .rounded(cx.ui().radius(12.0))
                    .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.06)))
                    .child(person(guild.instance, None, &ban.user, name, None, Some(detail.into()), cx))
                    .child(
                        button(("unban", id.0), cx.t(t::UNBAN), Emphasis::Outlined, cx)
                            .on_click(move |_, window, cx| unban(guild, id, &named, this.clone(), window, cx)),
                    )
                    .into_any_element()
            })
            .collect()
    }
}

fn unban(guild: Key, user: Snowflake, name: &str, page: WeakEntity<Bans>, window: &mut Window, cx: &mut App) {
    let question = Confirm {
        title: t::unban_title(cx.lang(), name).into(),
        text: cx.t(t::UNBAN_TEXT),
        action: cx.t(t::UNBAN),
        danger: false,
    };
    overlay::confirm(question, window, cx, move |_, cx| {
        let page = page.clone();
        act_then(
            cx,
            |core| async move { core.unban(guild, user).await },
            move |(), cx| {
                let _ = page.update(cx, |this, cx| {
                    if let Some(bans) = this.bans.ready_mut() {
                        bans.retain(|b| b.user.id != user);
                    }
                    cx.notify();
                });
            },
        );
    });
}

impl Render for Bans {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let count = self.bans.ready().map_or(0, Vec::len);
        let searches = !self.query.read(cx).value().trim().is_empty();
        // Two lines of text.
        let height = (m.avatar_list + m.gap * 1.5).max(m.list_row).max(36.0);
        let content = match self.bans.placeholder(cx.listener(|this, _, _, cx| this.reload(false, cx)), cx) {
            Some(waiting) => waiting,
            None if count == 0 && searches => EmptyState::new(Glyph::Search, cx.t(t::NOTHING_FOUND)).into_any_element(),
            None if count == 0 => {
                EmptyState::new(Glyph::Gavel, cx.t(t::NO_BANS)).detail(cx.t(t::NO_BANS_D)).into_any_element()
            }
            None => uniform_list(
                "bans",
                count,
                cx.processor(move |this, range: Range<usize>, _, cx| this.rows(range, height, cx)),
            )
            .track_scroll(&self.scroll)
            .size_full()
            .into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .w_full()
            .flex_1()
            .min_h_0()
            .gap(px(m.padding))
            .text_color(color(ColorRole::ON_SURFACE))
            .child(hint(cx.t(t::BANS_INTRO)))
            .child(SearchBox::new("search", &self.query))
            .child(div().flex_1().min_h_0().child(content))
    }
}
