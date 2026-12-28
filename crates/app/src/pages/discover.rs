//! Finding a guild without an invitation: those of a self-hosted server that
//! chose to be found. Discord's own directory is on its site.

use crate::{
    dialogs,
    i18n::{Translate, dialogs as d, invites as t, manage as mt},
    manage::widgets::Loaded,
    overlay,
    shared::{AppExt, sleep},
    shell::with_shell,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use std::time::Duration;
use turbocord_core::{InstanceId, Key, client::ListedGuild};
use turbocord_model::Guild;
use turbocord_ui::{
    Label, UiExt,
    avatar::Avatar,
    base::IconBtn,
    controls::{Emphasis, SearchBox, button, chip},
    icons::Glyph,
    media::Picture,
    page::EmptyState,
    theme::{ColorRole, Type, TypeExt, color},
};

pub struct Discover {
    instance: Option<InstanceId>,
    query: Entity<InputState>,
    found: Loaded<Vec<ListedGuild>>,
    total: u32,
    asking: Option<Task<()>>,
    _typed: Subscription,
}

/// Covers the window with the directory.
pub fn open(window: &mut Window, cx: &mut App) {
    let page = cx.new(|cx| Discover::new(window, cx));
    with_shell(window, cx, |shell, window, cx| shell.open_page(page, window, cx));
}

fn close(window: &mut Window, cx: &mut App) {
    with_shell(window, cx, |shell, window, cx| shell.close_page(window, cx));
}

impl Discover {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = cx.t(mt::SEARCH);
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let typed = cx.subscribe(&query, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.load(true, cx);
            }
        });
        let instance = cx.core().read(crate::shell::account);
        let mut this = Self { instance, query, found: Loaded::Waiting, total: 0, asking: None, _typed: typed };
        this.load(false, cx);
        this
    }

    fn is_official(&self, cx: &App) -> bool {
        let known = cx.core().read(|s| Some(s.instance(self.instance?)?.config.endpoints.quirks.official));
        known.unwrap_or(true)
    }

    fn load(&mut self, typing: bool, cx: &mut Context<Self>) {
        let Some(instance) = self.instance.filter(|_| !self.is_official(cx)) else { return cx.notify() };
        let query = self.query.read(cx).value().trim().to_owned();
        if !typing {
            self.found = Loaded::Waiting;
        }
        let core = cx.core().clone();
        self.asking = Some(cx.spawn(async move |this, cx| {
            if typing {
                sleep(&core, Duration::from_millis(300)).await;
            }
            let result = core.discover_guilds(instance, query, 0).await;
            let _ = this.update(cx, |this, cx| {
                this.total = result.as_ref().map_or(0, |d| d.total);
                this.found = Loaded::from(result.map(|d| d.guilds), cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn load_more(&mut self, cx: &mut Context<Self>) {
        let (Some(instance), Some(known)) = (self.instance, self.found.ready().map(Vec::len)) else { return };
        let (core, query) = (cx.core().clone(), self.query.read(cx).value().trim().to_owned());
        self.asking = Some(cx.spawn(async move |this, cx| {
            let result = core.discover_guilds(instance, query, known as u32).await;
            let _ = this.update(cx, |this, cx| {
                match (result, this.found.ready_mut()) {
                    (Ok(more), Some(found)) => found.extend(more.guilds),
                    (Err(e), _) => {
                        let text = crate::errors::describe(&e, cx.lang());
                        overlay::toast(text, cx);
                    }
                    _ => {}
                }
                cx.notify();
            });
        }));
    }

    fn card(&self, instance: InstanceId, listed: &ListedGuild, cx: &mut Context<Self>) -> AnyElement {
        const WIDTH: f32 = 280.0;
        const BANNER: f32 = 110.0;
        const ICON: f32 = 44.0;
        let lang = cx.lang();
        let guild = Guild {
            id: listed.id,
            name: listed.name.clone(),
            icon: listed.icon.clone(),
            banner: listed.banner.clone(),
            ..Default::default()
        };
        let key = Key::new(instance, listed.id);
        let (icon, banner, member) = cx.core().read(|s| {
            let Some(i) = s.instance(instance) else { return (None, None, false) };
            let banner = i.config.endpoints.cdn().guild_banner(&guild, 560, false);
            (crate::images::guild_icon(i, &guild, ICON), banner, i.guilds.contains_key(&guild.id))
        });
        let radius = cx.ui().radius(16.0);
        let surface = ColorRole::SURFACE_CONTAINER;
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let people = format!(
            "{} · {}",
            t::online(lang, crate::i18n::grouped(lang, listed.approximate_presence_count)),
            crate::i18n::shell::members(lang, listed.approximate_member_count),
        );
        let action = if member {
            button(("go", guild.id.0), cx.t(t::GO), Emphasis::Tonal, cx).on_click(move |_, window, cx| {
                cx.core().go_to_guild(key);
                close(window, cx);
            })
        } else {
            button(("join", guild.id.0), cx.t(t::JOIN), Emphasis::Filled, cx).on_click(move |_, _, cx| {
                crate::shared::act_then(
                    cx,
                    |core| async move {
                        core.join_guild(key).await?;
                        dialogs::join::arrive(&core, key).await;
                        Ok(())
                    },
                    |(), cx| crate::shared::with_window(cx, close),
                );
            })
        };
        div()
            .flex()
            .flex_col()
            .w(px(WIDTH))
            .rounded(radius)
            .overflow_hidden()
            .bg(color(surface))
            .child(div().relative().w_full().h(px(BANNER)).rounded_t(radius).map(|d| match banner {
                Some(url) => {
                    d.child(Picture::new(("banner", guild.id.0), url, size(px(WIDTH), px(BANNER))).heading(radius))
                }
                None => d.bg(color(ColorRole::PRIMARY_CONTAINER)),
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .p(px(14.0))
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                Avatar::new(("icon", guild.id.0), guild.name.clone(), ICON)
                                    .image(icon)
                                    .letters(3)
                                    .radius(cx.ui().radius(ICON * 0.3)),
                            )
                            .child(div().flex_1().min_w_0().truncate().type_scale(Type::Title).child(guild.name)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h(px(36.0))
                            .line_clamp(3)
                            .type_scale(Type::Body)
                            .text_color(muted)
                            .child(listed.description.clone().unwrap_or_default()),
                    )
                    .child(div().type_scale(Type::Small).text_color(muted).child(people))
                    .child(div().flex().child(action)),
            )
            .into_any_element()
    }
}

impl Render for Discover {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let instances: Vec<_> =
            cx.core().read(|s| s.instances.iter().map(|i| (i.id(), i.config.name.clone())).collect());
        let name = instances.iter().find(|(id, _)| Some(*id) == self.instance).map(|(_, n)| n.clone());
        let chips = instances.iter().filter(|_| instances.len() > 1).map(|(id, name)| {
            let id = *id;
            chip(
                ("instance", id.0 as usize),
                d::on_instance(cx.lang(), name),
                Some(id) == self.instance,
                cx.listener(move |this, _, _, cx| {
                    this.instance = Some(id);
                    this.load(false, cx);
                }),
            )
        });
        let chips: Vec<_> = chips.collect();
        let official = self.is_official(cx);
        let invitation = button("invitation", cx.t(t::HAVE_INVITE), Emphasis::Tonal, cx)
            .on_click(|_, window, cx| dialogs::join::open(window, cx));
        let content = if official {
            EmptyState::new(Glyph::Explore, cx.t(t::DIRECTORY_OFFICIAL))
                .detail(cx.t(t::DIRECTORY_OFFICIAL_D))
                .action(
                    button("site", cx.t(t::OPEN_DIRECTORY), Emphasis::Filled, cx)
                        .on_click(|_, _, cx| _ = turbocord_ui::open_link("https://discord.com/servers", cx)),
                )
                .into_any_element()
        } else if let Some(waiting) = self.found.placeholder(cx.listener(|this, _, _, cx| this.load(false, cx)), cx) {
            waiting
        } else {
            let found = self.found.ready().map(Vec::as_slice).unwrap_or_default();
            let cards = self.instance.into_iter().flat_map(|id| found.iter().map(move |g| (id, g)));
            let cards: Vec<_> = cards.map(|(id, g)| self.card(id, g, cx)).collect();
            if cards.is_empty() && self.query.read(cx).value().trim().is_empty() {
                EmptyState::new(Glyph::Explore, cx.t(t::DIRECTORY_EMPTY))
                    .detail(cx.t(t::DIRECTORY_EMPTY_D))
                    .into_any_element()
            } else if cards.is_empty() {
                EmptyState::new(Glyph::Search, cx.t(mt::NOTHING_FOUND)).into_any_element()
            } else {
                let more = (found.len() as u32) < self.total;
                div()
                    .flex()
                    .flex_col()
                    .gap(px(m.padding))
                    .child(div().flex().flex_wrap().gap(px(m.padding)).children(cards))
                    .when(more, |d| {
                        d.child(
                            div().flex().child(
                                button("more", cx.t(mt::LOAD_MORE), Emphasis::Tonal, cx)
                                    .on_click(cx.listener(|this, _, _, cx| this.load_more(cx))),
                            ),
                        )
                    })
                    .into_any_element()
            }
        };
        div().size_full().bg(color(ColorRole::SURFACE)).text_color(color(ColorRole::ON_SURFACE)).child(
            div().id("discover").size_full().overflow_y_scroll().child(
                div().flex().justify_center().child(
                    div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .max_w(px(960.0))
                        .p(px(m.padding * 1.5))
                        .gap(px(m.padding))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(m.gap))
                                .child(
                                    div().flex_1().min_w_0().type_scale(Type::Headline).child(cx.t(t::DISCOVER_TITLE)),
                                )
                                .child(invitation)
                                .child(
                                    IconBtn::new("close", Glyph::Close, cx.tr(Label::Close))
                                        .tone(turbocord_ui::base::Tone::Tonal)
                                        .on_click(|_, window, cx| close(window, cx)),
                                ),
                        )
                        .when(!chips.is_empty(), |d| d.child(div().flex().flex_wrap().gap(px(m.gap)).children(chips)))
                        .when(!official, |d| {
                            let text = t::directory_of(cx.lang(), name.unwrap_or_default());
                            d.child(div().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(text))
                                .child(SearchBox::new("search", &self.query))
                        })
                        .child(content),
                ),
            ),
        )
    }
}
