//! Who may use the commands of an application, and where: for all of them, then for each.

use super::permissions;
use crate::{
    i18n::{Translate, admin as t, manage as mt},
    images,
    manage::{
        choose::{self, Choice, Look, row},
        draft::{self, Draft, Drafted},
        picks::title,
        widgets::{Loaded, field_gap, heading, hint},
    },
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Key, Location, Snowflake};
use turbocord_model::{ChannelKind, CommandPermission, CommandPermissions, CommandTarget as Target, Permissions};
use turbocord_ui::{
    UiExt,
    base::{IconBtn, tag},
    controls::{Emphasis, button, segmented},
    icons::{Glyph, icon},
    theme::{ColorRole, Type, TypeExt, color, tint},
};

/// What the server keeps for a command.
const MAX: usize = 100;

struct Command {
    id: Snowflake,
    name: SharedString,
    detail: SharedString,
}

pub struct Commands {
    guild: Key,
    application: Snowflake,
    name: String,
    commands: Loaded<Vec<Command>>,
    /// What was chosen, for the application and for some of its commands.
    known: Vec<CommandPermissions>,
    /// The one being changed.
    open: Option<(Snowflake, Vec<CommandPermission>)>,
    draft: Draft,
}

/// The number that stands for every channel of a guild.
fn all_channels(guild: Key) -> Snowflake {
    Snowflake(guild.id.0.saturating_sub(1))
}

impl Commands {
    pub fn new(guild: Key, application: Snowflake, name: String, cx: &mut Context<Self>) -> Self {
        let this = Self {
            guild,
            application,
            name,
            commands: Loaded::Waiting,
            known: Vec::new(),
            open: None,
            draft: Draft::default(),
        };
        this.load(cx);
        this
    }

    fn load(&self, cx: &mut Context<Self>) {
        let (core, guild, application) = (cx.core().clone(), self.guild, self.application);
        let Location::Channel(channel) = cx.core().read(|s| s.entrance(guild)) else { return };
        cx.spawn(async move |this, cx| {
            let found = futures::try_join!(core.commands(channel), core.command_permissions(guild, application));
            let _ = this.update(cx, |this, cx| {
                let result = found.map(|(index, known)| {
                    this.known = known;
                    let own = index.application_commands.iter().filter(|c| c.application_id == application);
                    own.map(|c| {
                        let name = c.name_localized.as_ref().unwrap_or(&c.name);
                        let name = if c.kind == 1 { format!("/{name}") } else { name.clone() };
                        let detail = c.description_localized.clone().unwrap_or_else(|| c.description.clone());
                        Command { id: c.id, name: name.into(), detail: detail.into() }
                    })
                    .collect()
                });
                this.commands = Loaded::from(result, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn of(&self, id: Snowflake) -> &[CommandPermission] {
        self.known.iter().find(|k| k.id == id).map_or(&[], |k| &k.permissions)
    }

    fn is_changed(&self) -> bool {
        self.open.as_ref().is_some_and(|(id, new)| self.of(*id) != new.as_slice())
    }

    fn may_edit(&self, cx: &App) -> bool {
        permissions(self.guild, cx).contains(Permissions::MANAGE_GUILD | Permissions::MANAGE_ROLES)
    }

    fn toggle(&mut self, id: Snowflake, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_changed() && draft::keeps(window, cx) {
            return;
        }
        let closes = self.open.take().is_some_and(|(open, _)| open == id);
        if !closes {
            self.open = Some((id, self.of(id).to_vec()));
        }
        cx.notify();
    }

    fn set(&mut self, entry: CommandPermission, cx: &mut Context<Self>) {
        let Some((_, list)) = &mut self.open else { return };
        match list.iter_mut().find(|p| (p.id, p.kind) == (entry.id, entry.kind)) {
            Some(known) => *known = entry,
            None => list.push(entry),
        }
        cx.notify();
    }

    fn named(&self, entry: &CommandPermission, cx: &App) -> Choice {
        let (guild, id) = (self.guild, entry.id);
        match entry.kind {
            Target::Role if id == guild.id => Choice::new(id.0, cx.t(t::EVERYONE), Look::Glyph(Glyph::Members)),
            Target::Channel if id == all_channels(guild) => {
                Choice::new(id.0, cx.t(t::ALL_CHANNELS), Look::Glyph(Glyph::Text))
            }
            Target::Channel => {
                let name = cx.core().read(|s| s.channel_name(guild.with(id)));
                Choice::new(id.0, name, Look::Glyph(Glyph::Text))
            }
            Target::User => cx.core().read(|s| {
                let user = s.user(guild.with(id));
                let name = user.map_or_else(|| id.to_string(), |u| s.display_name(guild, u).to_owned());
                let face = user.zip(s.instance(guild.instance));
                let face = face.and_then(|(u, i)| images::member_avatar(i, Some(guild.id), u, 24.0));
                Choice::new(id.0, name, Look::Person(face))
            }),
            _ => {
                let role = cx.core().read(|s| s.guild(guild).and_then(|g| g.role(id)).cloned());
                let (name, rgb) = role.map_or_else(|| (id.to_string(), 0), |r| (r.name, r.color));
                Choice::new(id.0, name, Look::Dot(rgb))
            }
        }
    }

    /// Roles and channels, with what stands for all of them on top.
    fn add(&mut self, kind: Target, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let (guild, this) = (self.guild, cx.weak_entity());
        let used: Vec<_> = self.open.iter().flat_map(|(_, l)| l).filter(|p| p.kind == kind).map(|p| p.id.0).collect();
        let picked = move |id: Snowflake, cx: &mut App| {
            let _ = this.update(cx, |this, cx| this.set(CommandPermission { id, kind, permission: true }, cx));
        };
        if kind == Target::User {
            return choose::person(guild, None, at, window, cx, move |id, _, cx| picked(id, cx));
        }
        let list = move |cx: &App| {
            let mut all = if kind == Target::Role {
                let everyone = Choice::new(guild.id.0, cx.t(t::EVERYONE), Look::Glyph(Glyph::Members));
                std::iter::once(everyone).chain(choose::roles(guild, |r| r.id != guild.id, cx)).collect::<Vec<_>>()
            } else {
                let whole = Choice::new(all_channels(guild).0, cx.t(t::ALL_CHANNELS), Look::Glyph(Glyph::Text));
                let channels = choose::channels(guild, |k| k != ChannelKind::Category, cx);
                std::iter::once(whole).chain(channels).collect()
            };
            all.retain(|c| !used.contains(&c.id));
            all
        };
        choose::open(at, list, window, cx, move |id, _, cx| picked(Snowflake(id), cx));
    }

    fn editor(&self, list: &[CommandPermission], cx: &mut Context<Self>) -> Div {
        let m = *cx.ui().metrics();
        let editable = self.may_edit(cx);
        let rows: Vec<_> = list
            .iter()
            .enumerate()
            .map(|(i, entry)| {
                let entry = *entry;
                let this = cx.weak_entity();
                let value = segmented(
                    "value",
                    cx.t(t::COMMAND_ACCESS),
                    [("no".into(), cx.t(mt::DENY)), ("yes".into(), cx.t(mt::ALLOW))],
                    if entry.permission { "yes" } else { "no" },
                    move |value: &SharedString, _: &mut Window, cx: &mut App| {
                        let permission = value.as_ref() == "yes";
                        let _ = this.update(cx, |this, cx| this.set(CommandPermission { permission, ..entry }, cx));
                    },
                    cx,
                )
                .disabled(!editable);
                let remove = editable.then(|| {
                    IconBtn::new("remove", Glyph::Close, cx.t(mt::REMOVE)).on_click(cx.listener(
                        move |this, _, _, cx| {
                            if let Some((_, list)) = &mut this.open {
                                list.retain(|p| (p.id, p.kind) != (entry.id, entry.kind));
                            }
                            cx.notify();
                        },
                    ))
                });
                div()
                    .id(("entry", i))
                    .flex()
                    .items_center()
                    .w_full()
                    .gap(px(m.gap))
                    .child(div().flex_1().min_w_0().child(row(&self.named(&entry, cx), 36.0, cx)))
                    .child(div().flex_none().child(value))
                    .children(remove)
            })
            .collect();
        let none = rows.is_empty().then(|| hint(cx.t(t::NO_OVERRIDE)).type_scale(Type::Small));
        let add = |id: &'static str, label, kind: Target, cx: &mut Context<Self>| {
            button(id, cx.t(label), Emphasis::Tonal, cx)
                .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| this.add(kind, e.position(), window, cx)))
        };
        let adds = (editable && list.len() < MAX).then(|| {
            div()
                .flex()
                .flex_wrap()
                .gap(px(m.gap))
                .child(add("role", t::ADD_ROLE, Target::Role, cx))
                .child(add("member", t::ADD_MEMBER, Target::User, cx))
                .child(add("channel", t::ADD_CHANNEL, Target::Channel, cx))
        });
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(m.gap))
            .p(px(m.padding))
            .child(title(t::WHO_AND_WHERE, cx))
            .children(rows)
            .children(none)
            .children(adds)
    }

    fn target(&self, id: Snowflake, name: SharedString, detail: SharedString, cx: &mut Context<Self>) -> AnyElement {
        let m = *cx.ui().metrics();
        let open = self.open.as_ref().filter(|(open, _)| *open == id).map(|(_, list)| list.clone());
        let customised = !self.of(id).is_empty();
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let mark = match customised {
            true => tag(cx.t(t::CUSTOMISED), ColorRole::SECONDARY_CONTAINER, ColorRole::ON_SECONDARY_CONTAINER)
                .into_any_element(),
            false if id == self.application => div().into_any_element(),
            false => div()
                .flex_none()
                .type_scale(Type::Small)
                .text_color(muted)
                .child(cx.t(t::FOLLOWS_APP))
                .into_any_element(),
        };
        let header = div()
            .id("header")
            .role(Role::Button)
            .aria_label(name.clone())
            .tab_index(0)
            .flex()
            .items_center()
            .gap(px(m.gap * 1.25))
            .p(px(m.padding * 0.75))
            .cursor_pointer()
            .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.06)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().type_scale(Type::Label).child(name))
                    .when(!detail.is_empty(), |d| {
                        d.child(div().truncate().type_scale(Type::Small).text_color(muted).child(detail))
                    }),
            )
            .child(mark)
            .child(icon(if open.is_some() { Glyph::ChevronUp } else { Glyph::ChevronDown }, px(m.icon_small)))
            .on_click(cx.listener(move |this, _, window, cx| this.toggle(id, window, cx)));
        div()
            .id(("target", id.0))
            .flex()
            .flex_col()
            .w_full()
            .rounded(cx.ui().radius(12.0))
            .overflow_hidden()
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .child(header)
            .children(open.map(|list| self.editor(&list, cx)))
            .into_any_element()
    }
}

impl Drafted for Commands {
    fn draft(&mut self) -> &mut Draft {
        &mut self.draft
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, list)) = self.open.clone() else { return };
        let (guild, application) = (self.guild, self.application);
        draft::run(
            self,
            window,
            cx,
            move |core| async move { core.edit_command_permissions(guild, application, id, list).await },
            move |this, new, _, _| {
                this.known.retain(|k| k.id != id);
                this.open = Some((id, new.permissions.clone()));
                this.known.push(CommandPermissions { id, ..new });
            },
        );
    }

    fn reset(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.open.as_ref().map(|(id, _)| *id) else { return };
        self.open = Some((id, self.of(id).to_vec()));
        cx.notify();
    }
}

impl Render for Commands {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let bar = draft::bar(self, self.is_changed(), window, cx);
        let waiting = self.commands.placeholder(cx.listener(|this, _, _, cx| this.load(cx)), cx);
        let mut targets = Vec::new();
        if let Some(commands) = self.commands.ready() {
            let whole = cx.t(t::ALL_COMMANDS);
            targets.push(self.target(self.application, whole, "".into(), cx));
            for command in commands {
                targets.push(self.target(command.id, command.name.clone(), command.detail.clone(), cx));
            }
        }
        let locked = (!self.may_edit(cx)).then(|| hint(cx.t(t::COMMANDS_LOCKED)));
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(field_gap(cx))
            // Room for the bar of unsaved changes.
            .pb(px(72.0))
            .child(heading(t::commands_of(cx.lang(), &self.name)))
            .child(hint(cx.t(t::COMMANDS_INTRO)))
            .children(locked)
            .children(waiting)
            .child(div().flex().flex_col().w_full().gap(px(m.gap)).children(targets))
            .children(bar)
    }
}
