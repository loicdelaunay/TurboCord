//! The search of everything: places and people of every server, messages, pages of the settings and
//! what the application does, in a few letters. Opened by Ctrl+K, or by a key pressed twice.

mod actions;
pub mod twice;

use crate::{
    bridge::follow,
    chat::{author, written_at},
    format,
    i18n::{Lang, Text, Translate, find as t},
    images, keys, overlay,
    people::presence,
    shared::{AppExt, act},
    shell::{channel_icon, go, jump, open_in_new_tab, with_shell},
};
use actions::Action;
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use std::time::Duration;
use turbocord_core::{
    Change, Key, Location, Snowflake, State,
    client::SearchQuery,
    markup,
    state::{Badge, Found, FoundKind, Order, Sought},
};
use turbocord_model::{ChannelKind, Message};
use turbocord_ui::{
    UiExt,
    avatar::{Avatar, Presence},
    base::count_badge,
    controls::{SearchBox, chip},
    icons::{Glyph, icon},
    media::Source,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

const SHOWN: usize = 30;

pub fn open(window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| Switcher::new(window, cx));
    overlay::cover(view.clone(), window, cx);
    overlay::focus_field(&view.read(cx).query, window);
}

/// What is looked for, as the buttons under the field say.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Everything,
    Channels,
    People,
    Guilds,
    Messages,
    Actions,
}

const KINDS: [(Kind, Text); 6] = [
    (Kind::Everything, t::ALL),
    (Kind::Channels, t::CHANNELS),
    (Kind::People, t::ALL_PEOPLE),
    (Kind::Guilds, t::ALL_GUILDS),
    (Kind::Messages, t::MESSAGES),
    (Kind::Actions, t::ALL_ACTIONS),
];

const ORDERS: [(Order, Text); 3] =
    [(Order::Best, t::SORT_BEST), (Order::Recent, t::SORT_RECENT), (Order::Name, t::SORT_NAME)];

/// Of each kind, when everything is looked for.
const SOME: (usize, usize, usize) = (12, 5, 5);
/// Before the server is asked: it counts what it is asked.
const IDLE: Duration = Duration::from_millis(500);
/// Shorter, nearly every message answers.
const LEAST: usize = 2;

enum Hit {
    Place(Found),
    Message(Key, Snowflake),
    Action(Action),
    /// Looks for the same among messages.
    Messages,
}

/// What the server found for these words.
struct Online {
    words: String,
    order: Order,
    lines: Vec<Line>,
}

struct Switcher {
    query: Entity<InputState>,
    kind: Kind,
    order: Order,
    found: Vec<Line>,
    selected: usize,
    /// The guild, or the conversation, whose server is asked for messages.
    place: Option<Key>,
    online: Option<Online>,
    asking: Option<Task<()>>,
    scroll: ScrollHandle,
    _typed: Subscription,
    _follow: Subscription,
}

enum Leading {
    Glyph(Glyph),
    Picture(Option<Source>, Option<Presence>),
}

struct Line {
    hit: Hit,
    name: SharedString,
    badge: Badge,
    leading: Leading,
    /// Above the first line of a kind, when there are several.
    heading: Option<Text>,
    /// Where it is: the guild, then the server when there are several.
    place: SharedString,
}

fn line(state: &State, found: Found, lang: Lang) -> Option<Line> {
    let instance = state.instance(found.key.instance)?;
    let status = |id| Some(presence(instance.presences.get(&id).map(|p| p.status)));
    let leading = match found.kind {
        FoundKind::Guild => {
            Leading::Picture(images::guild_icon(instance, &instance.guilds.get(&found.key.id)?.info, 24.0), None)
        }
        FoundKind::User => {
            let user = state.user(found.key)?;
            Leading::Picture(images::avatar(instance, user, 24.0), status(user.id))
        }
        FoundKind::Channel(kind) if kind.is_dm() => {
            let channel = instance.private_channels.get(&found.key.id)?;
            let person = channel.recipient_ids.first().filter(|_| kind == ChannelKind::Dm);
            Leading::Picture(images::conversation(instance, channel, 24.0), person.and_then(|id| status(*id)))
        }
        FoundKind::Channel(kind) => Leading::Glyph(channel_icon(kind).glyph()),
    };
    let what = match found.kind {
        FoundKind::Guild => Some(t::GUILD.get(lang).to_owned()),
        _ => found.context.clone(),
    };
    let server = (state.instances.len() > 1).then(|| instance.config.name.clone());
    let place = what.into_iter().chain(server).collect::<Vec<_>>().join(" · ");
    let (name, badge) = (found.name.clone().into(), found.badge);
    Some(Line { name, badge, leading, heading: None, place: place.into(), hit: Hit::Place(found) })
}

fn message(state: &State, channel: Key, message: &Message, lang: Lang) -> Line {
    let author = author(state, channel, message, 24.0);
    let text = markup::plain(state, channel, &message.content);
    let when = format::short_date(lang, format::local(written_at(message)).date());
    let place = format!("{} · {} · {when}", author.name, state.channel_name(channel));
    Line {
        name: text.split_whitespace().collect::<Vec<_>>().join(" ").into(),
        badge: Badge::default(),
        leading: Leading::Picture(author.avatar, None),
        heading: None,
        place: place.into(),
        hit: Hit::Message(channel, message.id),
    }
}

impl Switcher {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = cx.t(t::FIND_ANYTHING);
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let typed = cx.subscribe_in(&query, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => this.again(cx),
            InputEvent::PressEnter { secondary, .. } => this.choose(this.selected, *secondary, window, cx),
            _ => {}
        });
        let follow = follow(cx, |this: &mut Self, batch, cx| {
            if batch.has(Change::Guilds) || batch.has(Change::PrivateChannels) || batch.instances() {
                this.search(cx);
            }
        });
        let place = cx.core().read(|s| {
            let channel = s.tabs().active().location.channel()?;
            Some(s.guild_of(channel).unwrap_or(channel))
        });
        let mut this = Self {
            query,
            kind: Kind::Everything,
            order: Order::Best,
            found: Vec::new(),
            selected: 0,
            place,
            online: None,
            asking: None,
            scroll: ScrollHandle::new(),
            _typed: typed,
            _follow: follow,
        };
        this.search(cx);
        this
    }

    /// Something else is looked for.
    fn again(&mut self, cx: &mut Context<Self>) {
        self.selected = 0;
        self.search(cx);
        self.ask(cx);
        self.scroll.scroll_to_item(0);
    }

    fn look_for(&mut self, kind: Kind, cx: &mut Context<Self>) {
        if self.kind != kind {
            self.kind = kind;
            self.again(cx);
        }
    }

    /// The kind beside this one, `by` buttons further.
    fn turn(&mut self, by: usize, cx: &mut Context<Self>) {
        let at = KINDS.iter().position(|(kind, _)| *kind == self.kind).unwrap_or_default();
        self.look_for(KINDS[(at + by) % KINDS.len()].0, cx);
    }

    fn sort(&mut self, cx: &mut Context<Self>) {
        let at = ORDERS.iter().position(|(order, _)| *order == self.order).unwrap_or_default();
        self.order = ORDERS[(at + 1) % ORDERS.len()].0;
        self.again(cx);
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let (text, lang) = (self.query.read(cx).value().trim().to_owned(), cx.lang());
        let (kind, order) = (self.kind, self.order);
        let places = |sought, limit| {
            cx.core()
                .read(|s| s.find(&text, sought, order, limit).into_iter().filter_map(|f| line(s, f, lang)).collect())
        };
        let messages = |limit| -> Vec<Line> {
            if text.chars().count() < LEAST {
                return Vec::new();
            }
            cx.core().read(|s| {
                let known = s.known_messages(&text, limit);
                known.iter().map(|(channel, item)| message(s, *channel, &item.message, lang)).collect()
            })
        };
        self.found = match kind {
            Kind::Channels => places(Sought::Channels, SHOWN),
            Kind::People => places(Sought::People, SHOWN),
            Kind::Guilds => places(Sought::Guilds, SHOWN),
            Kind::Actions => actions::find(&text, order, SHOWN, cx),
            Kind::Messages => {
                let mut lines = messages(SHOWN);
                // What the server found replaces what is in memory, which it holds too, except for the
                // other servers.
                if let Some(online) = self.online.take_if(|o| o.words == text && o.order == order) {
                    let there = |line: &Line| online.lines.iter().any(|o| same(o, line));
                    lines.retain(|line| !there(line));
                    lines.splice(0..0, online.lines);
                }
                lines
            }
            // A first character says what is wanted.
            Kind::Everything if text.starts_with(['@', '#', '!', '*']) => places(Sought::Everything, SHOWN),
            Kind::Everything if text.is_empty() => places(Sought::Everything, SHOWN),
            Kind::Everything => {
                let headed = |heading: Text, mut lines: Vec<Line>| {
                    if let Some(first) = lines.first_mut() {
                        first.heading = Some(heading);
                    }
                    lines
                };
                let mut lines = headed(t::PLACES, places(Sought::Everything, SOME.0));
                lines.extend(headed(t::ACTIONS, actions::find(&text, order, SOME.1, cx)));
                lines.extend(headed(t::MESSAGES, messages(SOME.2)));
                if self.place.is_some() && text.chars().count() >= LEAST {
                    lines.push(Line {
                        hit: Hit::Messages,
                        name: t::in_messages(lang, &text).into(),
                        badge: Badge::default(),
                        leading: Leading::Glyph(Glyph::Search),
                        heading: None,
                        place: SharedString::default(),
                    });
                }
                lines
            }
        };
        self.selected = self.selected.min(self.found.len().saturating_sub(1));
        cx.notify();
    }

    /// Asks the server for messages, once nothing more is typed.
    fn ask(&mut self, cx: &mut Context<Self>) {
        self.asking = None;
        let words = self.query.read(cx).value().trim().to_owned();
        let Some(place) = self.place.filter(|_| self.kind == Kind::Messages && words.chars().count() >= LEAST) else {
            return;
        };
        let (order, core) = (self.order, cx.core().clone());
        self.asking = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(IDLE).await;
            let query =
                SearchQuery { content: words.clone(), by_relevance: order == Order::Best, ..SearchQuery::default() };
            let found = core.search(place, query).await.inspect_err(|e| tracing::info!("no search: {e}"));
            let _ = this.update(cx, |this, cx| {
                let lang = cx.lang();
                let lines = cx.core().read(|s| {
                    let found = found.into_iter().flat_map(|found| found.messages);
                    found.map(|m| message(s, place.with(m.channel_id), &m, lang)).collect()
                });
                this.online = Some(Online { words, order, lines });
                this.asking = None;
                this.search(cx);
            });
        }));
    }

    fn choose(&mut self, index: usize, new_tab: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(line) = self.found.get(index) else { return };
        match &line.hit {
            Hit::Messages => self.look_for(Kind::Messages, cx),
            Hit::Action(action) => {
                let action = action.clone();
                window.defer(cx, move |window, cx| {
                    overlay::close(window, cx);
                    action.run(window, cx);
                });
            }
            Hit::Message(channel, id) => {
                let (channel, id) = (*channel, *id);
                leave(window, cx, move |_, cx| jump(channel, id, cx));
            }
            Hit::Place(found) => {
                let (key, location) = (found.key, cx.core().read(|s| found.location(s)));
                leave(window, cx, move |_, cx| match location {
                    Some(location) if new_tab => open_in_new_tab(location, true, cx),
                    Some(location) => go(location, cx),
                    // Someone without a conversation yet.
                    None => act(cx, |core| async move {
                        let channel = core.open_private_channel(key.instance, vec![key.id]).await?;
                        if new_tab {
                            core.tabs(|t| t.open(Location::Channel(channel), true));
                        }
                        Ok(())
                    }),
                });
            }
        }
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let count = self.found.len();
        let step = match event.keystroke.key.as_str() {
            "down" => 1,
            "up" => count.saturating_sub(1),
            _ => return,
        };
        cx.stop_propagation();
        if count > 0 {
            self.selected = (self.selected + step) % count;
            self.scroll.scroll_to_item(self.selected);
            cx.notify();
        }
    }

    fn row(&self, index: usize, cx: &Context<Self>) -> AnyElement {
        let m = *cx.ui().metrics();
        let line = &self.found[index];
        let height = m.list_row.min(44.0);
        let selected = index == self.selected;
        let badge = line.badge;
        let side = height * 0.62;
        let leading = match &line.leading {
            Leading::Glyph(glyph) => icon(*glyph, px(m.icon)).into_any_element(),
            Leading::Picture(source, presence) => Avatar::new("picture", line.name.clone(), side)
                .image(source.clone())
                .presence(*presence)
                .into_any_element(),
        };
        let place = matches!(line.hit, Hit::Place(_));
        let whole = div()
            .id(("result", index))
            .role(Role::ListBoxOption)
            .aria_label(line.name.clone())
            .aria_selected(selected)
            .flex()
            .flex_none()
            .items_center()
            .h(px(height))
            .px(px(m.gap * 1.25))
            .gap(px(m.gap * 1.25))
            .rounded(cx.ui().radius(8.0))
            .cursor_pointer()
            .when(selected, |d| {
                d.bg(color(ColorRole::SECONDARY_CONTAINER)).text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
            })
            .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.1)))
            .child(div().flex().flex_none().justify_center().w(px(side)).child(leading))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .when(badge.unread || badge.mentions > 0, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .child(line.name.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .max_w(relative(if place { 0.5 } else { 0.45 }))
                    .truncate()
                    .type_scale(Type::Small)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(line.place.clone()),
            )
            .when(badge.mentions > 0, |d| d.child(count_badge(badge.mentions, cx)))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                let new_tab = e.modifiers().secondary(cx);
                this.choose(index, new_tab, window, cx);
            }));
        let heading = line.heading.map(|heading| {
            div()
                .px(px(m.gap * 1.25))
                .pt(px(m.gap * 0.75))
                .pb(px(2.0))
                .type_scale(Type::Small)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(ColorRole::PRIMARY))
                .child(cx.t(heading))
        });
        div().flex().flex_none().flex_col().children(heading).child(whole).into_any_element()
    }

    /// What is looked for, and in which order.
    fn choices(&self, cx: &Context<Self>) -> Div {
        let m = *cx.ui().metrics();
        let kinds = KINDS.iter().enumerate().map(|(i, (kind, label))| {
            let kind = *kind;
            let look = cx.listener(move |this, _: &bool, _, cx| this.look_for(kind, cx));
            chip(("kind", i), cx.t(*label), self.kind == kind, look)
        });
        let order = ORDERS.iter().find(|(order, _)| *order == self.order).map_or(t::SORT_BEST, |(_, label)| *label);
        let order = t::sorted(cx.lang(), cx.t(order));
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(px(m.gap * 0.5))
            .children(kinds.collect::<Vec<_>>())
            .child(div().flex_1())
            .child(chip("order", order, false, cx.listener(|this, _: &bool, _, cx| this.sort(cx))))
    }
}

fn same(a: &Line, b: &Line) -> bool {
    match (&a.hit, &b.hit) {
        (Hit::Message(channel, id), Hit::Message(other, there)) => (channel, id) == (other, there),
        _ => false,
    }
}

/// Closes the search, and the page behind it: where one goes is under both. Changes that are not
/// saved keep their page, and us there.
fn leave(window: &mut Window, cx: &mut App, go: impl FnOnce(&mut Window, &mut App) + 'static) {
    window.defer(cx, move |window, cx| {
        overlay::close(window, cx);
        let mut free = false;
        with_shell(window, cx, |shell, window, cx| free = shell.uncover(window, cx));
        if free {
            go(window, cx);
        }
    });
}

impl Render for Switcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let rows: Vec<_> = (0..self.found.len()).map(|i| self.row(i, cx)).collect();
        let empty = rows.is_empty();
        let (nothing, words) = (self.asking.is_some(), self.query.read(cx).value().trim().chars().count());
        let nothing = match self.kind {
            _ if nothing => t::LOOKING,
            Kind::Messages if words < LEAST => t::TYPE_MORE,
            Kind::Messages => t::NO_MESSAGE,
            _ => t::NOTHING,
        };
        let prefix = |symbol: &'static str, text| {
            div()
                .flex()
                .flex_none()
                .gap(px(4.0))
                .child(
                    div()
                        .px(px(5.0))
                        .rounded(px(4.0))
                        .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(symbol),
                )
                .child(cx.t(text))
        };
        let help = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .gap(px(m.gap * 1.5))
            .pt(px(m.gap * 0.5))
            .type_scale(Type::Small)
            .text_color(muted)
            .child(cx.t(t::START_WITH))
            .child(prefix("@", t::PEOPLE))
            .child(prefix("#", t::TEXT))
            .child(prefix("!", t::VOICE))
            .child(prefix("*", t::GUILDS))
            .child(div().flex_1())
            .child(prefix("Tab", t::NEXT_KIND));
        let bounds = window.bounds().size;
        div()
            .id("switcher")
            .occlude()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .pt(relative(0.12))
            .px(px(12.0))
            .bg(tint(ColorRole::SCRIM, 0.4))
            .on_click(|_, window, cx| _ = overlay::close(window, cx))
            .child(
                div()
                    .id("card")
                    .key_context(keys::FINDER)
                    .on_action(cx.listener(|this, _: &keys::NextKind, _, cx| this.turn(1, cx)))
                    .on_action(cx.listener(|this, _: &keys::PreviousKind, _, cx| this.turn(KINDS.len() - 1, cx)))
                    .occlude()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .capture_key_down(cx.listener(Self::key))
                    .on_key_down(|e, window, cx| {
                        if e.keystroke.key == "escape" {
                            cx.stop_propagation();
                            window.defer(cx, |window, cx| _ = overlay::close(window, cx));
                        }
                    })
                    .flex()
                    .flex_col()
                    .w_full()
                    .max_w(px(760.0))
                    .max_h((bounds.height * 0.7).max(px(200.0)))
                    .p(px(m.gap * 1.75))
                    .gap(px(m.gap))
                    .rounded(cx.ui().radius(20.0))
                    .shadow_lg()
                    .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
                    .text_color(color(ColorRole::ON_SURFACE))
                    .type_scale(Type::Body)
                    .child(SearchBox::new("query", &self.query))
                    .child(self.choices(cx))
                    .child(
                        div()
                            .id("results")
                            .role(Role::ListBox)
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .children(rows)
                            .when(empty, |d| {
                                d.child(div().p(px(m.padding)).text_center().text_color(muted).child(cx.t(nothing)))
                            }),
                    )
                    .child(help),
            )
    }
}
