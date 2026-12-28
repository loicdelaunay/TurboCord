//! A list with a search field, next to what opened it: a channel, a role, a
//! person, or anything too long for a menu.

use crate::{
    bridge::follow,
    i18n::{Translate, manage as t},
    images, overlay,
    shared::AppExt,
    shell::channel_icon,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use std::rc::Rc;
use turbocord_core::{Change, Key, Snowflake};
use turbocord_model::{ChannelKind, Role as GuildRole};
use turbocord_ui::{
    UiExt,
    avatar::Avatar,
    controls::SearchBox,
    icons::{Glyph, icon},
    media::Source,
    theme::{ColorRole, Type, TypeExt, color, readable, tint},
};

#[derive(Clone)]
pub enum Look {
    Glyph(Glyph),
    /// The dot of a role, grey without a colour.
    Dot(u32),
    Person(Option<Source>),
    Plain,
}

#[derive(Clone)]
pub struct Choice {
    pub id: u64,
    pub label: SharedString,
    pub detail: Option<SharedString>,
    pub look: Look,
}

impl Choice {
    pub fn new(id: u64, label: impl Into<SharedString>, look: Look) -> Self {
        Self { id, label: label.into(), detail: None, look }
    }
}

/// Gives every choice; the search is done here.
type List = Rc<dyn Fn(&App) -> Vec<Choice>>;
type Picked = Rc<dyn Fn(u64, &mut Window, &mut App)>;

struct Chooser {
    list: List,
    picked: Picked,
    /// The guild whose members are listed: more are asked for while typing.
    people: Option<Key>,
    query: Entity<InputState>,
    active: usize,
    scroll: UniformListScrollHandle,
    _subscriptions: Vec<Subscription>,
}

pub fn open(
    at: Point<Pixels>,
    list: impl Fn(&App) -> Vec<Choice> + 'static,
    window: &mut Window,
    cx: &mut App,
    picked: impl Fn(u64, &mut Window, &mut App) + 'static,
) {
    show(at, None, Rc::new(list), Rc::new(picked), window, cx);
}

/// Someone of a guild, whether already met or not. `except` is not proposed.
pub fn person(
    guild: Key,
    except: Option<Snowflake>,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
    picked: impl Fn(Snowflake, &mut Window, &mut App) + 'static,
) {
    let list = move |cx: &App| {
        let mut all = members(guild, cx);
        all.retain(|c| Some(Snowflake(c.id)) != except);
        all
    };
    show(at, Some(guild), Rc::new(list), Rc::new(move |id, window, cx| picked(Snowflake(id), window, cx)), window, cx);
}

fn show(at: Point<Pixels>, people: Option<Key>, list: List, picked: Picked, window: &mut Window, cx: &mut App) {
    let hint = cx.t(t::SEARCH);
    let view = cx.new(|cx| {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let typed =
            cx.subscribe_in(&query, window, |this: &mut Chooser, query, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    this.active = 0;
                    this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    let text = query.read(cx).value().trim().to_owned();
                    if let Some(guild) = this.people.filter(|_| !text.is_empty()) {
                        cx.core().search_members(guild, &text);
                    }
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.pick(this.active, window, cx),
                _ => {}
            });
        let mut subscriptions = vec![typed];
        if let Some(guild) = people {
            subscriptions.push(follow(cx, move |_, batch, cx| {
                if batch.has(Change::Members(guild)) {
                    cx.notify();
                }
            }));
        }
        let scroll = UniformListScrollHandle::new();
        Chooser { list, picked, people, query, active: 0, scroll, _subscriptions: subscriptions }
    });
    overlay::popup(view.clone(), at, Anchor::TopLeft, window, cx);
    overlay::focus_field(&view.read(cx).query, window);
}

/// What matches, the names starting with the query first.
fn matching(mut all: Vec<Choice>, query: &str) -> Vec<Choice> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return all;
    }
    let rank = |c: &Choice| {
        let label = c.label.to_lowercase();
        let detail = c.detail.as_ref().is_some_and(|d| d.to_lowercase().contains(&query));
        if label.starts_with(&query) {
            0
        } else if label.contains(&query) {
            1
        } else if detail {
            2
        } else {
            3
        }
    };
    all.retain(|c| rank(c) < 3);
    all.sort_by_cached_key(rank);
    all
}

impl Chooser {
    fn shown(&self, cx: &App) -> Vec<Choice> {
        matching((self.list)(cx), &self.query.read(cx).value())
    }

    fn pick(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(choice) = self.shown(cx).into_iter().nth(index) else { return };
        let picked = self.picked.clone();
        window.defer(cx, move |window, cx| {
            overlay::close(window, cx);
            picked(choice.id, window, cx);
        });
    }

    fn step(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let count = self.shown(cx).len();
        let next = match event.keystroke.key.as_str() {
            "down" => (self.active + 1).min(count.saturating_sub(1)),
            "up" => self.active.saturating_sub(1),
            _ => return,
        };
        self.active = next;
        self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
        cx.stop_propagation();
        cx.notify();
    }
}

impl Render for Chooser {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        const ROWS: usize = 8;
        let m = *cx.ui().metrics();
        let height = m.list_row.min(44.0);
        let shown = self.shown(cx);
        let (count, active) = (shown.len(), self.active);
        let empty = (count == 0).then(|| {
            div()
                .px(px(m.padding))
                .py(px(m.gap))
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(cx.t(t::NOTHING_FOUND))
        });
        let rows = uniform_list(
            "choices",
            count,
            cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|i| Some((i, shown.get(i)?.clone())))
                    .map(|(i, choice)| {
                        row(&choice, height, cx)
                            .id(("choice", i))
                            .cursor_pointer()
                            .when(i == active, |d| d.bg(tint(ColorRole::ON_SURFACE, 0.1)))
                            .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.08)))
                            .on_click(cx.listener(move |this, _, window, cx| this.pick(i, window, cx)))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .h(px(height * count.min(ROWS) as f32));
        div()
            .on_key_down(cx.listener(Self::step))
            .flex()
            .flex_col()
            .w(px(300.0))
            .p(px(m.gap))
            .gap(px(m.gap))
            .rounded(cx.ui().radius(16.0))
            .shadow_lg()
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
            .text_color(color(ColorRole::ON_SURFACE))
            .child(SearchBox::new("query", &self.query))
            .children(empty)
            .child(rows)
    }
}

/// How a choice looks, in the list and where it was made.
pub fn row(choice: &Choice, height: f32, cx: &App) -> Div {
    let m = cx.ui().metrics();
    let side = m.icon_small + 4.0;
    let muted = color(ColorRole::ON_SURFACE_VARIANT);
    let leading = match &choice.look {
        Look::Glyph(glyph) => Some(icon(*glyph, px(m.icon_small)).text_color(muted).into_any_element()),
        Look::Dot(rgb) => {
            let ink = if *rgb == 0 { Hsla::from(muted) } else { readable(*rgb) };
            Some(div().size(px(10.0)).rounded_full().bg(ink).into_any_element())
        }
        Look::Person(source) => Some(
            Avatar::new(("avatar", choice.id), choice.label.clone(), side).image(source.clone()).into_any_element(),
        ),
        Look::Plain => None,
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .w_full()
        .h(px(height))
        .px(px(m.gap))
        .gap(px(m.gap))
        .rounded(cx.ui().radius(8.0))
        .children(leading.map(|l| div().flex().flex_none().justify_center().w(px(side)).child(l)))
        .child(div().min_w_0().truncate().child(choice.label.clone()))
        .children(
            choice
                .detail
                .clone()
                .map(|d| div().flex_1().min_w_0().truncate().type_scale(Type::Small).text_color(muted).child(d)),
        )
}

/// The channels of a guild that we see, in the order of the sidebar.
pub fn channels(guild: Key, wanted: impl Fn(ChannelKind) -> bool, cx: &App) -> Vec<Choice> {
    cx.core().read(|s| {
        s.channel_rows(guild, true)
            .into_iter()
            .filter_map(|row| {
                let channel = s.channel(row.key)?;
                wanted(channel.kind).then(|| {
                    let glyph = if channel.kind == ChannelKind::Category {
                        Glyph::Folder
                    } else {
                        channel_icon(channel.kind).glyph()
                    };
                    let mut choice = Choice::new(row.key.id.0, s.channel_name(row.key), Look::Glyph(glyph));
                    let parent = channel.parent_id.and_then(|p| s.channel(guild.with(p)));
                    choice.detail = parent.and_then(|p| p.name.clone()).map(Into::into);
                    choice
                })
            })
            .collect()
    })
}

/// Its roles, the highest first, without `@everyone` unless `wanted` keeps it.
pub fn roles(guild: Key, wanted: impl Fn(&GuildRole) -> bool, cx: &App) -> Vec<Choice> {
    sorted_roles(guild, cx)
        .into_iter()
        .filter(wanted)
        .map(|r| Choice::new(r.id.0, r.name, Look::Dot(r.color)))
        .collect()
}

/// The highest first.
pub fn sorted_roles(guild: Key, cx: &App) -> Vec<GuildRole> {
    let mut roles = cx.core().read(|s| s.guild(guild).map(|g| g.info.roles.clone())).unwrap_or_default();
    // Two roles at the same height: the oldest is above.
    roles.sort_by_key(|r| (std::cmp::Reverse(r.position), r.id));
    roles
}

/// The members met so far.
fn members(guild: Key, cx: &App) -> Vec<Choice> {
    const SHOWN: usize = 500;
    let mut all: Vec<_> = cx.core().read(|s| {
        let (Some(instance), Some(state)) = (s.instance(guild.instance), s.guild(guild)) else { return Vec::new() };
        let choice = |id: &Snowflake| {
            let user = s.user(guild.with(*id))?;
            let look = Look::Person(images::member_avatar(instance, Some(guild.id), user, 24.0));
            let mut choice = Choice::new(id.0, s.display_name(guild, user).to_owned(), look);
            choice.detail = Some(user.username.clone().into());
            Some(choice)
        };
        state.members.keys().filter_map(choice).collect()
    });
    all.sort_by_cached_key(|c| c.label.to_lowercase());
    all.truncate(SHOWN);
    all
}

#[cfg(test)]
mod tests {
    use super::{Choice, Look, matching};

    #[test]
    fn beginnings_come_first() {
        let choice = |label: &'static str, detail: Option<&'static str>| Choice {
            detail: detail.map(Into::into),
            ..Choice::new(0, label, Look::Plain)
        };
        let all = vec![choice("Zoé", Some("amour")), choice("Samuel", None), choice("Amélie", None), choice("x", None)];
        let found: Vec<_> = matching(all, " AM").into_iter().map(|c| c.label.to_string()).collect();
        assert_eq!(found, ["Amélie", "Samuel", "Zoé"]);
    }
}
