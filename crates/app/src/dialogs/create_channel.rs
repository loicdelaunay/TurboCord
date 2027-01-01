//! A new channel or category: its kind, its name, and who sees it.

use crate::{
    errors,
    i18n::{Text, Translate, calls, common, dialogs as t, live, manage as mt},
    manage::{
        channel::private_overwrites,
        choose::{self, Choice, row, sorted_roles},
        guild::is_official,
    },
    overlay,
    shared::AppExt,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use turbocord_core::{Key, Snowflake, client::ChannelEdit};
use turbocord_model::{ChannelKind, OverwriteKind, Permissions};
use turbocord_ui::{
    Label, UiExt,
    base::IconBtn,
    controls::{Emphasis, button, switch, text_field},
    icons::{Glyph, icon},
    overlay::{dialog, dialog_body},
    page::SettingRow,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

const KINDS: [(ChannelKind, Glyph, Text, Text); 6] = [
    (ChannelKind::Text, Glyph::Text, t::KIND_TEXT, t::KIND_TEXT_D),
    (ChannelKind::Voice, Glyph::Voice, calls::KIND_VOICE, calls::KIND_VOICE_D),
    (ChannelKind::Stage, Glyph::Stage, live::KIND_STAGE, live::KIND_STAGE_D),
    (ChannelKind::Announcement, Glyph::Announcement, t::KIND_NEWS, t::KIND_NEWS_D),
    (ChannelKind::Forum, Glyph::Forum, t::KIND_FORUM, t::KIND_FORUM_D),
    (ChannelKind::Media, Glyph::Media, t::KIND_MEDIA, t::KIND_MEDIA_D),
];

/// In a category, from its (+).
pub fn open(category: Key, window: &mut Window, cx: &mut App) {
    if let Some(guild) = cx.core().read(|s| s.guild_of(category)) {
        open_in(guild, Some(category), window, cx);
    }
}

pub fn open_in(guild: Key, category: Option<Key>, window: &mut Window, cx: &mut App) {
    show(guild, category, ChannelKind::Text, window, cx);
}

/// With a kind already chosen.
pub fn open_kind(guild: Key, category: Option<Key>, kind: ChannelKind, window: &mut Window, cx: &mut App) {
    show(guild, category, kind, window, cx);
}

pub fn open_category(guild: Key, window: &mut Window, cx: &mut App) {
    show(guild, None, ChannelKind::Category, window, cx);
}

fn show(guild: Key, category: Option<Key>, kind: ChannelKind, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| {
        let name = cx.new(|cx| InputState::new(window, cx));
        let typed =
            cx.subscribe_in(&name, window, |this: &mut CreateChannel, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.next(window, cx),
                _ => cx.notify(),
            });
        // A channel starts as private as its category.
        let private = category.is_some_and(|c| {
            cx.core().read(|s| {
                let overwrites = s.channel(c).map(|c| c.permission_overwrites.clone()).unwrap_or_default();
                overwrites.iter().any(|o| o.id == guild.id && o.deny.contains(Permissions::VIEW_CHANNEL))
            })
        });
        CreateChannel {
            guild,
            category,
            kind,
            name,
            inherits: private,
            private,
            choosing: false,
            chosen: Vec::new(),
            error: None,
            busy: false,
            _typed: typed,
        }
    });
    overlay::dialog(view.clone(), window, cx);
    overlay::focus_field(&view.read(cx).name, window);
}

struct CreateChannel {
    guild: Key,
    category: Option<Key>,
    kind: ChannelKind,
    name: Entity<InputState>,
    /// The category is private: what it allows is copied unless this changes.
    inherits: bool,
    private: bool,
    /// The second step, choosing who sees a private channel.
    choosing: bool,
    chosen: Vec<(Choice, OverwriteKind)>,
    error: Option<SharedString>,
    busy: bool,
    _typed: Subscription,
}

impl CreateChannel {
    fn kinds(&self, cx: &App) -> Vec<(ChannelKind, Glyph, Text, Text)> {
        let features = cx.core().read(|s| s.guild(self.guild).map(|g| g.info.features.clone())).unwrap_or_default();
        let official = is_official(self.guild, cx);
        let community = !official || features.iter().any(|f| f == "COMMUNITY");
        // Discord keeps the others for communities.
        let always = |kind| matches!(kind, ChannelKind::Text | ChannelKind::Voice);
        // Our own server has no stages.
        let exists = |kind| official || kind != ChannelKind::Stage;
        KINDS.into_iter().filter(|(kind, ..)| exists(*kind) && (community || always(*kind))).collect()
    }

    fn next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.name.read(cx).value().trim().is_empty() {
            return;
        }
        // Those of a private category are already chosen.
        if self.private && !self.inherits && !self.choosing {
            self.choosing = true;
            return cx.notify();
        }
        self.create(window, cx);
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_owned();
        let category = self.kind == ChannelKind::Category;
        // As the official client does; servers refuse spaces or replace them.
        let name = if category || self.kind.is_voice() { name } else { name.to_lowercase().replace(' ', "-") };
        let guild = self.guild;
        let overwrites = if self.private && !self.inherits {
            let me = cx.core().read(|s| {
                let me = s.instance(guild.instance)?.me.id;
                let all = s.guild(guild)?.base_permissions(me).contains(Permissions::ADMINISTRATOR);
                (!all).then_some(me)
            });
            let chosen: Vec<_> = self.chosen.iter().map(|(c, kind)| (Snowflake(c.id), *kind)).collect();
            Some(private_overwrites(guild.id, me, &chosen))
        } else if !self.private && self.inherits {
            // Opened to everyone inside a private category.
            Some(Vec::new())
        } else {
            None
        };
        let edit = ChannelEdit {
            name: Some(name),
            kind: Some(self.kind),
            parent_id: self.category.map(|c| Some(c.id)),
            permission_overwrites: overwrites,
            ..Default::default()
        };
        let core = cx.core().clone();
        self.busy = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = core.create_channel(guild, edit).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(channel) => {
                        window.defer(cx, |window, cx| _ = overlay::close(window, cx));
                        if !category {
                            let key = guild.with(channel.id);
                            cx.spawn(async move |_, _| core.go_to_channel(key).await).detach();
                        }
                    }
                    Err(e) => this.error = Some(errors::describe(&e, cx.lang())),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn choose(&mut self, role: bool, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let (guild, this) = (self.guild, cx.weak_entity());
        let add = move |id: u64, kind: OverwriteKind, cx: &mut App| {
            let choice = if kind == OverwriteKind::Role {
                sorted_roles(guild, cx)
                    .into_iter()
                    .find(|r| r.id.0 == id)
                    .map(|r| Choice::new(id, r.name, choose::Look::Dot(r.color)))
            } else {
                cx.core().read(|s| {
                    let user = s.user(guild.with(Snowflake(id)))?;
                    let avatar = crate::images::member_avatar(s.instance(guild.instance)?, Some(guild.id), user, 24.0);
                    let name = s.display_name(guild, user).to_owned();
                    Some(Choice::new(id, name, choose::Look::Person(avatar)))
                })
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(choice) = choice.filter(|c| !this.chosen.iter().any(|(known, _)| known.id == c.id)) {
                    this.chosen.push((choice, kind));
                }
                cx.notify();
            });
        };
        if role {
            let list = move |cx: &App| choose::roles(guild, |r| r.id != guild.id, cx);
            choose::open(at, list, window, cx, move |id, _, cx| add(id, OverwriteKind::Role, cx));
        } else {
            choose::person(guild, None, at, window, cx, move |id, _, cx| add(id.0, OverwriteKind::Member, cx));
        }
    }

    fn who(&self, cx: &mut Context<Self>) -> Div {
        let m = *cx.ui().metrics();
        let rows = self.chosen.iter().enumerate().map(|(i, (choice, _))| {
            div().flex().items_center().child(row(choice, m.list_row.min(40.0), cx).flex_1().w_auto()).child(
                IconBtn::new(("remove", i), Glyph::Close, cx.t(mt::REMOVE)).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.chosen.remove(i);
                        cx.notify();
                    },
                )),
            )
        });
        let rows: Vec<_> = rows.collect();
        let add = |id: &'static str, label, role: bool, cx: &mut Context<Self>| {
            button(id, cx.t(label), Emphasis::Tonal, cx).on_click(
                cx.listener(move |this, e: &ClickEvent, window, cx| this.choose(role, e.position(), window, cx)),
            )
        };
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap(px(m.gap))
            .child(add("role", mt::ADD_ROLE_ACCESS, true, cx))
            .child(add("member", mt::ADD_MEMBER_ACCESS, false, cx));
        dialog_body()
            .gap(px(m.gap * 1.5))
            .child(div().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(cx.t(t::WHO_TEXT)))
            .child(buttons)
            .children(rows)
    }

    fn what(&self, cx: &mut Context<Self>) -> Div {
        let m = *cx.ui().metrics();
        let category = self.kind == ChannelKind::Category;
        let kinds = if category { Vec::new() } else { self.kinds(cx) };
        let kinds: Vec<_> = kinds
            .into_iter()
            .map(|(kind, glyph, name, detail)| {
                let chosen = kind == self.kind;
                div()
                    .id(("kind", usize::from(kind.code())))
                    .role(Role::RadioButton)
                    .aria_label(cx.t(name))
                    .aria_selected(chosen)
                    .tab_index(0)
                    .flex()
                    .items_center()
                    .w_full()
                    .gap(px(m.gap * 1.5))
                    .px(px(m.padding * 0.75))
                    .py(px(m.gap))
                    .rounded(cx.ui().radius(12.0))
                    .cursor_pointer()
                    .map(|d| {
                        if chosen {
                            d.bg(color(ColorRole::SECONDARY_CONTAINER))
                                .text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
                        } else {
                            d.bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                                .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.16)))
                        }
                    })
                    .child(icon(glyph, px(m.icon)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().type_scale(Type::Label).child(cx.t(name)))
                            .child(div().type_scale(Type::Small).opacity(0.8).child(cx.t(detail))),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.kind = kind;
                        cx.notify();
                    }))
            })
            .collect();
        let (label, private, detail) = if category {
            (t::CATEGORY_NAME, mt::PRIVATE_CATEGORY, mt::PRIVATE_CATEGORY_D)
        } else {
            (t::CHANNEL_NAME, mt::PRIVATE_CHANNEL, mt::PRIVATE_CHANNEL_D)
        };
        let may = cx.core().read(|s| {
            let me = s.instance(self.guild.instance).map(|i| i.me.id).unwrap_or_default();
            s.guild(self.guild).is_some_and(|g| g.base_permissions(me).contains(Permissions::MANAGE_ROLES))
        });
        let toggle = switch(
            "private",
            cx.t(private),
            self.private,
            cx.listener(|this, on: &bool, _, cx| {
                this.private = *on;
                cx.notify();
            }),
        );
        dialog_body()
            .gap(px(m.gap))
            .children(kinds)
            .child(div().pt(px(m.gap)).child(text_field("name", &self.name, cx.t(label), cx).max_length(100)))
            .when(may, |d| d.child(SettingRow::new(cx.t(private)).detail(cx.t(detail)).control(toggle)))
    }
}

impl Render for CreateChannel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let choosing = self.choosing;
        let body = if choosing { self.who(cx) } else { self.what(cx) };
        let error =
            self.error.clone().map(|e| div().type_scale(Type::Small).text_color(color(ColorRole::ERROR)).child(e));
        let ready = !self.busy && !self.name.read(cx).value().trim().is_empty();
        let title = match (choosing, self.kind) {
            (true, _) => t::WHO_TITLE,
            (_, ChannelKind::Category) => t::CREATE_CATEGORY,
            _ => t::CREATE_CHANNEL,
        };
        let more = self.private && !self.inherits && !choosing;
        let action = match (more, choosing && self.chosen.is_empty()) {
            (true, _) => t::NEXT,
            (_, true) => t::SKIP,
            _ => t::CREATE,
        };
        let back = if choosing {
            button("back", cx.t(common::BACK), Emphasis::Text, cx).on_click(cx.listener(|this, _, _, cx| {
                this.choosing = false;
                cx.notify();
            }))
        } else {
            button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                .on_click(|_, window, cx| _ = overlay::close(window, cx))
        };
        dialog("create-channel", cx.t(title), |window, cx| _ = overlay::close(window, cx))
            .content(body.children(error))
            .action(back)
            .action(
                button("create", cx.t(action), Emphasis::Filled, cx)
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, window, cx| this.next(window, cx))),
            )
    }
}
