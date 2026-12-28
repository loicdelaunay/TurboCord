//! The quick switcher: anywhere, on every server, in a few letters.

use crate::{
    bridge::follow,
    i18n::{Translate, find as t},
    images, overlay,
    people::presence,
    shared::{AppExt, act},
    shell::{channel_icon, go, open_in_new_tab},
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use turbocord_core::{
    Change, Location, State,
    state::{Found, FoundKind},
};
use turbocord_model::ChannelKind;
use turbocord_ui::{
    UiExt,
    avatar::{Avatar, Presence},
    base::count_badge,
    controls::SearchBox,
    icons::{Glyph, icon},
    media::Source,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

const SHOWN: usize = 30;

pub fn open(window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| Switcher::new(window, cx));
    overlay::dialog(view.clone(), window, cx);
    overlay::focus_field(&view.read(cx).query, window);
}

struct Switcher {
    query: Entity<InputState>,
    found: Vec<Line>,
    selected: usize,
    scroll: ScrollHandle,
    _typed: Subscription,
    _follow: Subscription,
}

enum Leading {
    Glyph(Glyph),
    Picture(Option<Source>, Option<Presence>),
}

struct Line {
    found: Found,
    leading: Leading,
    /// Where it is: the guild, then the server when there are several.
    place: SharedString,
}

fn line(state: &State, found: Found, lang: crate::i18n::Lang) -> Option<Line> {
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
    Some(Line { found, leading, place: place.into() })
}

impl Switcher {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = cx.t(t::SWITCH);
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let typed = cx.subscribe_in(&query, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                this.selected = 0;
                this.search(cx);
                this.scroll.scroll_to_item(0);
            }
            InputEvent::PressEnter { secondary, .. } => this.choose(this.selected, *secondary, window, cx),
            _ => {}
        });
        let follow = follow(cx, |this: &mut Self, batch, cx| {
            if batch.has(Change::Guilds) || batch.has(Change::PrivateChannels) || batch.instances() {
                this.search(cx);
            }
        });
        let mut this =
            Self { query, found: Vec::new(), selected: 0, scroll: ScrollHandle::new(), _typed: typed, _follow: follow };
        this.search(cx);
        this
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let (text, lang) = (self.query.read(cx).value(), cx.lang());
        self.found =
            cx.core().read(|s| s.quick_switch(&text, SHOWN).into_iter().filter_map(|f| line(s, f, lang)).collect());
        cx.notify();
    }

    fn choose(&mut self, index: usize, new_tab: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(line) = self.found.get(index) else { return };
        let (key, location) = (line.found.key, cx.core().read(|s| line.found.location(s)));
        window.defer(cx, move |window, cx| {
            overlay::close(window, cx);
            match location {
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
            }
        });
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
        let badge = line.found.badge;
        let side = height * 0.62;
        let leading = match &line.leading {
            Leading::Glyph(glyph) => icon(*glyph, px(m.icon)).into_any_element(),
            Leading::Picture(source, presence) => Avatar::new("picture", line.found.name.clone(), side)
                .image(source.clone())
                .presence(*presence)
                .into_any_element(),
        };
        div()
            .id(("result", index))
            .role(Role::ListBoxOption)
            .aria_label(line.found.name.clone())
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
                    .child(line.found.name.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .max_w(relative(0.5))
                    .truncate()
                    .type_scale(Type::Small)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(line.place.clone()),
            )
            .when(badge.mentions > 0, |d| d.child(count_badge(badge.mentions, cx)))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                let new_tab = e.modifiers().secondary(cx);
                this.choose(index, new_tab, window, cx);
            }))
            .into_any_element()
    }
}

impl Render for Switcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let rows: Vec<_> = (0..self.found.len()).map(|i| self.row(i, cx)).collect();
        let empty = rows.is_empty();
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
            .child(prefix("*", t::GUILDS));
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
                    .max_w(px(600.0))
                    .max_h((bounds.height * 0.7).max(px(200.0)))
                    .p(px(m.gap * 1.75))
                    .gap(px(m.gap))
                    .rounded(cx.ui().radius(20.0))
                    .shadow_lg()
                    .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
                    .text_color(color(ColorRole::ON_SURFACE))
                    .type_scale(Type::Body)
                    .child(SearchBox::new("query", &self.query))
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
                                d.child(div().p(px(m.padding)).text_center().text_color(muted).child(cx.t(t::NOTHING)))
                            }),
                    )
                    .child(help),
            )
    }
}
