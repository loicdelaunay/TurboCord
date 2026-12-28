//! Who sees a channel and what each may do there: a simple view, and every
//! permission below.

use super::overwrites::{Access, State};
use crate::{
    bridge::follow,
    i18n::{Text, Translate, manage as t},
    images,
    manage::{
        choose::{self, Choice, Look, sorted_roles},
        draft::{self, Draft, Drafted},
        guild::is_official,
        permissions::Scope,
        widgets::{card, hint},
    },
    overlay::{self, Confirm},
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use std::collections::HashMap;
use turbocord_core::{Change, Core, Key, Snowflake};
use turbocord_model::{Channel, ChannelKind, Overwrite, OverwriteKind, Permissions, User};
use turbocord_ui::{
    UiExt,
    avatar::Avatar,
    base::{IconBtn, tip},
    controls::{Emphasis, button, switch},
    icons::{Glyph, icon},
    overlay::MenuEntry,
    page::{SettingRow, setting_group},
    theme::{ColorRole, Type, TypeExt, color, readable, tint},
};

pub struct ChannelPermissions {
    channel: Key,
    guild: Key,
    known: Access,
    access: Access,
    /// The role or the member whose permissions are below.
    shown: Snowflake,
    advanced: bool,
    /// Members the core has not met, asked for by name.
    people: HashMap<Snowflake, User>,
    draft: Draft,
    _follow: Subscription,
}

/// A role or a member, as the lists show them.
struct Target {
    id: Snowflake,
    kind: OverwriteKind,
    name: SharedString,
    look: Look,
}

impl ChannelPermissions {
    pub fn new(channel: Key, guild: Key, cx: &mut Context<Self>) -> Self {
        let known = cx.core().read(|s| s.channel(channel).map(Access::of)).unwrap_or_default();
        let follow = follow(cx, move |this: &mut Self, batch, cx| {
            if batch.has(Change::Channels(guild))
                || batch.has(Change::Guild(guild))
                || batch.has(Change::Members(guild))
            {
                let new = cx.core().read(|s| s.channel(channel).map(Access::of));
                if let Some(new) = new.filter(|_| !this.is_dirty()) {
                    (this.known, this.access) = (new.clone(), new);
                }
                cx.notify();
            }
        });
        let this = Self {
            channel,
            guild,
            access: known.clone(),
            known,
            shown: guild.id,
            advanced: false,
            people: HashMap::new(),
            draft: Draft::default(),
            _follow: follow,
        };
        this.meet(cx);
        this
    }

    fn is_dirty(&self) -> bool {
        !self.access.same(&self.known)
    }

    /// Learns the names of the members who have permissions here.
    fn meet(&self, cx: &mut Context<Self>) {
        let members = self.access.all().iter().filter(|o| o.kind == OverwriteKind::Member).map(|o| o.id);
        let guild = self.guild;
        let unknown: Vec<_> =
            cx.core().read(|s| members.filter(|id| s.user(guild.with(*id)).is_none()).take(50).collect());
        if unknown.is_empty() {
            return;
        }
        let core = cx.core().clone();
        cx.spawn(async move |this, cx| {
            for id in unknown {
                // Someone who left keeps their identifier for a name.
                let Ok(member) = core.member(guild, id).await else { continue };
                let _ = this.update(cx, |this, cx| {
                    this.people.extend(member.user.map(|u| (id, u)));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn target(&self, overwrite: &Overwrite, cx: &App) -> Target {
        let (id, guild) = (overwrite.id, self.guild);
        let (name, look) = cx.core().read(|s| {
            if overwrite.kind == OverwriteKind::Member {
                let user = s.user(guild.with(id)).or_else(|| self.people.get(&id));
                let name = user.map_or_else(|| id.to_string(), |u| s.display_name(guild, u).to_owned());
                let instance = s.instance(guild.instance);
                let avatar = instance.zip(user).and_then(|(i, u)| images::member_avatar(i, Some(guild.id), u, 24.0));
                return (name, Look::Person(avatar));
            }
            let role = s.guild(guild).and_then(|g| g.role(id));
            let name = role.map_or_else(|| id.to_string(), |r| r.name.clone());
            (name, Look::Dot(role.map_or(0, |r| r.color)))
        });
        Target { id, kind: overwrite.kind, name: name.into(), look }
    }

    /// Roles from the highest, `@everyone` first as on Discord, then members.
    fn targets(&self, cx: &App) -> Vec<Target> {
        let order: Vec<_> = sorted_roles(self.guild, cx).into_iter().map(|r| r.id).collect();
        let everyone = Overwrite { id: self.guild.id, ..Default::default() };
        let mut all: Vec<_> =
            self.access.all().iter().filter(|o| o.id != self.guild.id).map(|o| self.target(o, cx)).collect();
        all.sort_by_cached_key(|t| {
            let place = order.iter().position(|id| *id == t.id).unwrap_or(usize::MAX);
            (t.kind == OverwriteKind::Member, place, t.name.to_lowercase())
        });
        all.insert(0, self.target(&everyone, cx));
        all
    }

    /// Ourselves, unless we see everything whatever is written here.
    fn myself(&self, cx: &App) -> Option<Snowflake> {
        cx.core().read(|s| {
            let me = s.instance(self.guild.instance)?.me.id;
            let all = s.guild(self.guild)?.base_permissions(me).contains(Permissions::ADMINISTRATOR);
            (!all).then_some(me)
        })
    }

    /// Whether we would still see the channel.
    fn keeps_access(&self, cx: &App) -> bool {
        cx.core().read(|s| {
            let found = s.instance(self.guild.instance).zip(s.guild(self.guild)).zip(s.channel(self.channel));
            let Some(((instance, guild), channel)) = found else { return true };
            let me = instance.me.id;
            let roles = guild.members.get(&me).map(|m| m.roles.clone()).unwrap_or_default();
            let changed = Channel { permission_overwrites: self.access.all().to_vec(), ..channel.clone() };
            let after = guild.base_permissions(me).in_channel(self.guild.id, &changed, me, &roles);
            after.contains(Permissions::VIEW_CHANNEL)
        })
    }

    fn set_private(&mut self, private: bool, cx: &mut Context<Self>) {
        let me = self.myself(cx);
        self.access.set_private(self.guild.id, private, me);
        cx.notify();
    }

    fn grant(&mut self, id: Snowflake, kind: OverwriteKind, view: bool, cx: &mut Context<Self>) {
        if view {
            self.access.set(id, kind, Permissions::VIEW_CHANNEL, State::Allow);
        } else {
            self.access.add(id, kind);
        }
        self.shown = id;
        self.meet(cx);
        cx.notify();
    }

    /// Adds a role or a member. `view` lets them see the channel at once.
    fn add(&mut self, view: bool, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let (guild, this) = (self.guild, cx.weak_entity());
        let present: Vec<_> = self.access.all().iter().map(|o| o.id).collect();
        overlay::menu(at, window, cx, move |_, cx| {
            let (role, member, present) = (this.clone(), this.clone(), present.clone());
            vec![
                MenuEntry::new(cx.t(t::ADD_ROLE_ACCESS), move |window, cx| {
                    let (this, present) = (role.clone(), present.clone());
                    let list = move |cx: &App| {
                        choose::roles(guild, |r| r.id != guild.id && (view || !present.contains(&r.id)), cx)
                    };
                    choose::open(at, list, window, cx, move |id, _, cx| {
                        let _ = this.update(cx, |this, cx| this.grant(Snowflake(id), OverwriteKind::Role, view, cx));
                    });
                })
                .icon(Glyph::Badge),
                MenuEntry::new(cx.t(t::ADD_MEMBER_ACCESS), move |window, cx| {
                    let this = member.clone();
                    choose::person(guild, None, at, window, cx, move |id, _, cx| {
                        let _ = this.update(cx, |this, cx| this.grant(id, OverwriteKind::Member, view, cx));
                    });
                })
                .icon(Glyph::Person),
            ]
        });
    }

    // ---- The category ----

    fn category(&self, cx: &App) -> Option<(SharedString, Access)> {
        cx.core().read(|s| {
            let parent = s.channel(self.channel)?.parent_id?;
            let category = s.channel(self.guild.with(parent))?;
            Some((category.name.clone().unwrap_or_default().into(), Access::of(category)))
        })
    }

    fn sync(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (name, category) = self.category(cx)?;
        let m = *cx.ui().metrics();
        let synced = self.access.same(&category);
        let lang = cx.lang();
        let text = if synced { t::synced(lang, &name) } else { t::not_synced(lang, &name) };
        let action = (!synced).then(|| {
            button("sync", cx.t(t::SYNC), Emphasis::Tonal, cx).on_click(cx.listener(move |_, _, window, cx| {
                let (this, category) = (cx.weak_entity(), category.clone());
                let question =
                    Confirm { title: cx.t(t::SYNC), text: cx.t(t::SYNC_TEXT), action: cx.t(t::SYNC), danger: false };
                overlay::confirm(question, window, cx, move |window, cx| {
                    let category = category.clone();
                    let _ = this.update(cx, |this, cx| {
                        this.access = category;
                        this.save(window, cx);
                    });
                });
            }))
        });
        let (glyph, ink) = if synced {
            (Glyph::Sync, ColorRole::ON_SURFACE_VARIANT)
        } else {
            (Glyph::SyncProblem, ColorRole::WARNING)
        };
        Some(
            card(cx)
                .gap(px(m.gap * 1.5))
                .child(icon(glyph, px(m.icon)).text_color(color(ink)))
                .child(div().flex_1().min_w_0().child(text))
                .children(action)
                .into_any_element(),
        )
    }

    // ---- The simple view ----

    fn simple(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let kind = cx.core().read(|s| s.channel(self.channel).map(|c| c.kind)).unwrap_or_default();
        let private = self.access.is_private(self.guild.id);
        let (title, detail) = if kind == ChannelKind::Category {
            (t::PRIVATE_CATEGORY, t::PRIVATE_CATEGORY_D)
        } else {
            (t::PRIVATE_CHANNEL, t::PRIVATE_CHANNEL_D)
        };
        let toggle =
            switch("private", cx.t(title), private, cx.listener(|this, on: &bool, _, cx| this.set_private(*on, cx)));
        let row = SettingRow::new(cx.t(title)).detail(cx.t(detail)).control(toggle);
        let mut parts = vec![setting_group(None, [row.into_any_element()], cx).into_any_element()];
        if !private {
            return parts;
        }
        let m = *cx.ui().metrics();
        let mut rows = Vec::new();
        // Whoever administers the guild cannot be kept out.
        for role in sorted_roles(self.guild, cx) {
            if role.permissions.contains(Permissions::ADMINISTRATOR) {
                let look = Look::Dot(role.color);
                rows.push(self.accessor(Choice::new(role.id.0, role.name, look), None, cx));
            }
        }
        for target in self.targets(cx) {
            if self.access.state(target.id, Permissions::VIEW_CHANNEL) == State::Allow {
                let choice = Choice::new(target.id.0, target.name, target.look);
                rows.push(self.accessor(choice, Some(target.kind), cx));
            }
        }
        parts.push(
            div()
                .flex()
                .flex_col()
                .gap(px(m.gap))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .child(div().flex_1().type_scale(Type::Title).child(cx.t(t::WHO_HAS_ACCESS)))
                        .child(button("add", cx.t(t::ADD_ACCESS), Emphasis::Filled, cx).on_click(
                            cx.listener(|this, e: &ClickEvent, window, cx| this.add(true, e.position(), window, cx)),
                        )),
                )
                .children(rows)
                .into_any_element(),
        );
        parts
    }

    /// Someone who sees the channel. `kind` is absent for those who always do.
    fn accessor(&self, choice: Choice, kind: Option<OverwriteKind>, cx: &mut Context<Self>) -> AnyElement {
        let height = cx.ui().metrics().list_row.min(44.0);
        let id = Snowflake(choice.id);
        let action = match kind {
            Some(kind) => IconBtn::new(("revoke", id.0), Glyph::Close, cx.t(t::REMOVE))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.access.set(id, kind, Permissions::VIEW_CHANNEL, State::Inherit);
                    cx.notify();
                }))
                .into_any_element(),
            None => hint(cx.t(t::ALWAYS_ACCESS)).type_scale(Type::Small).flex_none().into_any_element(),
        };
        card(cx).py(px(0.0)).child(choose::row(&choice, height, cx).flex_1().w_auto()).child(action).into_any_element()
    }

    // ---- The advanced view ----

    fn three_states(&self, target: &Target, bit: Permissions, locked: bool, cx: &mut Context<Self>) -> Div {
        let now = self.access.state(target.id, bit);
        let (id, kind) = (target.id, target.kind);
        const CHOICES: [(State, Glyph, Text, ColorRole, ColorRole); 3] = [
            (State::Deny, Glyph::Close, t::DENY, ColorRole::ERROR, ColorRole::ON_ERROR),
            (State::Inherit, Glyph::Remove, t::INHERIT, ColorRole::OUTLINE, ColorRole::SURFACE),
            (State::Allow, Glyph::Check, t::ALLOW, ColorRole::SUCCESS, ColorRole::ON_SUCCESS),
        ];
        let segment = |(i, (state, glyph, label, back, ink)): (usize, (State, Glyph, Text, ColorRole, ColorRole))| {
            let chosen = state == now;
            let plain = match state {
                State::Deny => ColorRole::ERROR,
                State::Inherit => ColorRole::ON_SURFACE_VARIANT,
                State::Allow => ColorRole::SUCCESS,
            };
            div()
                .id(ElementId::NamedInteger(["deny", "inherit", "allow"][i].into(), bit.bits()))
                .role(Role::RadioButton)
                .aria_label(cx.t(label))
                .aria_selected(chosen)
                .flex()
                .items_center()
                .justify_center()
                .w(px(34.0))
                .h(px(28.0))
                .when(i == 0, |d| d.rounded_l(px(7.0)))
                .when(i == 2, |d| d.rounded_r(px(7.0)))
                .text_color(color(if chosen { ink } else { plain }))
                .when(chosen, |d| d.bg(color(back)))
                .tooltip(tip(cx.t(label)))
                .when(!locked, |d| {
                    d.cursor_pointer().when(!chosen, |d| d.hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.1)))).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.access.set(id, kind, bit, state);
                            cx.notify();
                        }),
                    )
                })
                .child(icon(glyph, px(18.0)))
        };
        let segments: Vec<_> = CHOICES.into_iter().enumerate().map(segment).collect();
        div()
            .flex()
            .flex_none()
            .rounded(px(8.0))
            .border_1()
            .border_color(color(ColorRole::OUTLINE_VARIANT))
            .when(locked, |d| d.opacity(0.4))
            .children(segments)
    }

    fn advanced(&self, wide: bool, cx: &mut Context<Self>) -> AnyElement {
        let m = *cx.ui().metrics();
        let targets = self.targets(cx);
        let height = m.list_row.min(40.0);
        let shown = targets.iter().find(|t| t.id == self.shown).or(targets.first());
        let chosen = shown.map(|t| t.id);
        let list = targets.iter().map(|target| {
            let id = target.id;
            let selected = Some(id) == chosen;
            let ink = match &target.look {
                Look::Dot(rgb) if *rgb != 0 => Some(readable(*rgb)),
                _ => None,
            };
            let leading = match &target.look {
                Look::Person(source) => {
                    Avatar::new("avatar", target.name.clone(), 20.0).image(source.clone()).into_any_element()
                }
                _ => div()
                    .size(px(10.0))
                    .rounded_full()
                    .bg(ink.unwrap_or_else(|| color(ColorRole::ON_SURFACE_VARIANT).into()))
                    .into_any_element(),
            };
            div()
                .id(("target", id.0))
                .role(Role::Button)
                .aria_label(target.name.clone())
                .aria_selected(selected)
                .tab_index(0)
                .flex()
                .flex_none()
                .items_center()
                .w_full()
                .h(px(height))
                .px(px(m.gap * 1.25))
                .gap(px(m.gap))
                .rounded(cx.ui().radius(height / 2.0))
                .cursor_pointer()
                .type_scale(Type::Label)
                .when(selected, |d| {
                    d.bg(color(ColorRole::SECONDARY_CONTAINER)).text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
                })
                .when(!selected, |d| d.hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.08))))
                .child(div().flex().flex_none().justify_center().w(px(20.0)).child(leading))
                .child(div().flex_1().min_w_0().truncate().child(target.name.clone()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.shown = id;
                    cx.notify();
                }))
        });
        let list: Vec<_> = list.collect();
        let side = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(2.0))
            .map(|d| if wide { d.w(px(200.0)) } else { d.w_full() })
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .type_scale(Type::Small)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(cx.t(t::ROLES_AND_MEMBERS)),
                    )
                    .child(IconBtn::new("add-target", Glyph::Add, cx.t(t::ADD_ACCESS)).on_click(
                        cx.listener(|this, e: &ClickEvent, window, cx| this.add(false, e.position(), window, cx)),
                    )),
            )
            .children(list);
        let detail = shown.map(|target| self.detail(target, cx));
        div()
            .flex()
            .w_full()
            .gap(px(m.padding))
            .when(!wide, |d| d.flex_col())
            .child(side)
            .child(div().flex().flex_col().flex_1().min_w_0().gap(px(m.padding)).children(detail.into_iter().flatten()))
            .into_any_element()
    }

    fn detail(&self, target: &Target, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let m = *cx.ui().metrics();
        let official = is_official(self.guild, cx);
        let (kind, voice, mine) = cx.core().read(|s| {
            let kind = s.channel(self.channel).map(|c| c.kind).unwrap_or_default();
            let voice = s.guild(self.guild).is_some_and(|g| g.channels.values().any(|c| c.kind.is_voice()));
            (kind, voice || official, s.permissions(self.channel))
        });
        let mut parts = Vec::new();
        if target.id != self.guild.id {
            let (id, name) = (target.id, target.name.clone());
            let remove =
                button("remove", cx.t(t::REMOVE), Emphasis::Text, cx).on_click(cx.listener(move |_, _, window, cx| {
                    let this = cx.weak_entity();
                    let question = Confirm {
                        title: t::remove_overwrite_title(cx.lang(), &name).into(),
                        text: cx.t(t::REMOVE_OVERWRITE_TEXT),
                        action: cx.t(t::REMOVE),
                        danger: true,
                    };
                    overlay::confirm(question, window, cx, move |_, cx| {
                        let _ = this.update(cx, |this, cx| {
                            this.access.remove(id);
                            this.shown = this.guild.id;
                            cx.notify();
                        });
                    });
                }));
            parts.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(m.gap))
                    .child(div().flex_1().min_w_0().truncate().type_scale(Type::Title).child(target.name.clone()))
                    .child(remove)
                    .into_any_element(),
            );
        }
        let scope = Scope { channel: Some(kind), official, voice };
        for (title, entries) in scope.groups("", cx.lang()) {
            let rows: Vec<_> = entries
                .into_iter()
                .map(|entry| {
                    // Nobody can give or take what they do not have here.
                    let locked = !mine.contains(entry.bit);
                    SettingRow::new(cx.t(entry.name))
                        .detail(cx.t(entry.detail))
                        .control(self.three_states(target, entry.bit, locked, cx))
                        .into_any_element()
                })
                .collect();
            parts.push(setting_group(Some(cx.t(title)), rows, cx).into_any_element());
        }
        parts
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (write, gone) = self.access.changes_from(&self.known);
        let (channel, sent) = (self.channel, self.access.clone());
        draft::run(
            self,
            window,
            cx,
            |core: Core| async move {
                // What opens the channel leaves first, for nobody to be locked out
                // half way.
                let (first, last): (Vec<_>, Vec<_>) =
                    write.into_iter().partition(|o| o.allow.contains(Permissions::VIEW_CHANNEL));
                for overwrite in first.into_iter().chain(last) {
                    core.set_overwrite(channel, overwrite).await?;
                }
                for target in gone {
                    core.delete_overwrite(channel, target).await?;
                }
                Ok(())
            },
            |this, (), _, _| this.known = sent,
        );
    }
}

impl Drafted for ChannelPermissions {
    fn draft(&mut self) -> &mut Draft {
        &mut self.draft
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.keeps_access(cx) {
            return self.send(window, cx);
        }
        let this = cx.weak_entity();
        let question = Confirm {
            title: cx.t(t::LOSES_ACCESS_TITLE),
            text: cx.t(t::LOSES_ACCESS_TEXT),
            action: cx.t(crate::i18n::common::SAVE),
            danger: true,
        };
        // Later: this may be called while the page is updated by another question.
        window.defer(cx, move |window, cx| {
            overlay::confirm(question, window, cx, move |window, cx| {
                let _ = this.update(cx, |this, cx| this.send(window, cx));
            });
        });
    }

    fn reset(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.access = self.known.clone();
        cx.notify();
    }
}

impl Render for ChannelPermissions {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let dirty = self.is_dirty();
        let bar = draft::bar(self, dirty, window, cx);
        let wide = window.bounds().size.width > px(900.0);
        let toggle = div()
            .id("advanced")
            .role(Role::Button)
            .aria_label(cx.t(t::ADVANCED_PERMISSIONS))
            .tab_index(0)
            .flex()
            .items_center()
            .gap(px(m.gap))
            .cursor_pointer()
            .type_scale(Type::Title)
            .child(icon(if self.advanced { Glyph::ChevronDown } else { Glyph::ChevronRight }, px(m.icon)))
            .child(cx.t(t::ADVANCED_PERMISSIONS))
            .on_click(cx.listener(|this, _, _, cx| {
                this.advanced = !this.advanced;
                cx.notify();
            }));
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(m.padding))
            .pb(px(72.0))
            .child(hint(cx.t(t::PERMISSIONS_INTRO)))
            .children(self.sync(cx))
            .children(self.simple(cx))
            .child(toggle)
            .when(self.advanced, |d| d.child(self.advanced(wide, cx)))
            .children(bar)
    }
}
