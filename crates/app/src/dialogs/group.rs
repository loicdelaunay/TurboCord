//! Group conversations: creating, filling, naming and leaving them.

use super::form::Form;
use crate::{
    errors,
    i18n::{Translate, common, social as t},
    images, overlay,
    people::presence,
    shared::{AppExt, act},
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use gpui_kit_material::prelude::MaterialCheckbox;
use turbocord_core::{
    InstanceId, Key, Location, Snowflake,
    client::{ChannelEdit, ImageData},
    state::FriendList,
};
use turbocord_model::ChannelKind;
use turbocord_ui::{
    Label, UiExt,
    avatar::Avatar,
    controls::{Emphasis, SearchBox, button, chip, switch, text_field},
    icons::Glyph,
    media::Source,
    overlay::{dialog, dialog_body},
    page::EmptyState,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

/// People in a group, ourselves included.
const MAX_PEOPLE: usize = 10;

/// Chooses friends for a new group, on the account of the place on screen.
pub fn create(window: &mut Window, cx: &mut App) {
    // An account without friends has nobody to offer.
    let instance = cx.core().read(|s| {
        let current = crate::shell::account(s);
        let others = s.instances.iter().filter(|i| i.ready).map(|i| i.id());
        current.into_iter().chain(others).find(|id| !s.friends(FriendList::All, Some(*id)).is_empty()).or(current)
    });
    let Some(instance) = instance else { return };
    open(instance, None, window, cx);
}

/// Adds friends to a group. From a conversation with one person, a group is made:
/// what was written stays between the two.
pub fn add(channel: Key, window: &mut Window, cx: &mut App) {
    open(channel.instance, Some(channel), window, cx);
}

fn open(instance: InstanceId, channel: Option<Key>, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| {
        let hint = cx.t(t::FIND_FRIENDS);
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let typed = cx.subscribe(&query, |_, _, _: &InputEvent, cx| cx.notify());
        Choose { instance, channel, query, chosen: Vec::new(), problem: None, busy: false, _typed: typed }
    });
    overlay::dialog(view.clone(), window, cx);
    overlay::focus_field(&view.read(cx).query, window);
}

struct Choose {
    instance: InstanceId,
    /// The conversation to add them to.
    channel: Option<Key>,
    query: Entity<InputState>,
    chosen: Vec<Snowflake>,
    problem: Option<SharedString>,
    busy: bool,
    _typed: Subscription,
}

struct Line {
    id: Snowflake,
    name: SharedString,
    username: SharedString,
    avatar: Option<Source>,
    presence: turbocord_ui::avatar::Presence,
}

impl Choose {
    /// Who is there already.
    fn present(&self, cx: &App) -> Vec<Snowflake> {
        let Some(channel) = self.channel else { return Vec::new() };
        cx.core().read(|s| s.channel(channel).map(|c| c.recipient_ids.clone()).unwrap_or_default())
    }

    fn friends(&self, present: &[Snowflake], cx: &App) -> Vec<Line> {
        let wanted = self.query.read(cx).value().trim().to_lowercase();
        cx.core().read(|s| {
            let friends = s.friends(FriendList::All, Some(self.instance)).into_iter();
            let line = |f: turbocord_core::state::Friend| {
                let instance = s.instance(f.user.instance)?;
                let user = s.user(f.user)?;
                let name = instance.name_of(None, user);
                let named = name.to_lowercase().contains(&wanted) || user.username.to_lowercase().contains(&wanted);
                (named && !present.contains(&user.id)).then(|| Line {
                    id: user.id,
                    name: name.to_owned().into(),
                    username: user.username.clone().into(),
                    avatar: images::avatar(instance, user, 32.0),
                    presence: presence(Some(f.status)),
                })
            };
            friends.filter_map(line).collect()
        })
    }

    fn toggle(&mut self, id: Snowflake, room: usize, cx: &mut Context<Self>) {
        if self.chosen.contains(&id) {
            self.chosen.retain(|c| *c != id);
        } else if room > 0 {
            self.chosen.push(id);
        }
        cx.notify();
    }

    fn done(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.chosen.is_empty() {
            return;
        }
        (self.busy, self.problem) = (true, None);
        cx.notify();
        let (core, instance, chosen) = (cx.core().clone(), self.instance, self.chosen.clone());
        let group =
            self.channel.filter(|c| cx.core().read(|s| s.channel(*c).is_some_and(|c| c.kind == ChannelKind::GroupDm)));
        let present = self.present(cx);
        cx.spawn_in(window, async move |this, cx| {
            let made = async {
                if let Some(group) = group {
                    for user in chosen {
                        core.add_recipient(group, user).await?;
                    }
                    core.go(Location::Channel(group));
                } else {
                    let people = present.into_iter().chain(chosen).collect();
                    core.open_private_channel(instance, people).await?;
                }
                turbocord_core::Result::Ok(())
            };
            let made = made.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match made {
                    Ok(()) => window.defer(cx, |window, cx| _ = overlay::close(window, cx)),
                    Err(e) => this.problem = Some(errors::describe(&e, cx.lang())),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for Choose {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let present = self.present(cx);
        let friends = self.friends(&present, cx);
        let room = (MAX_PEOPLE - 1).saturating_sub(present.len() + self.chosen.len());
        let servers = cx.core().read(|s| {
            let ready = s.instances.iter().filter(|i| i.ready);
            ready.map(|i| (i.id(), i.config.name.clone())).collect::<Vec<_>>()
        });
        // Groups hold people of one server.
        let servers = (self.channel.is_none() && servers.len() > 1).then(|| {
            let chips = servers.into_iter().map(|(id, name)| {
                chip(
                    ("server", usize::from(id.0)),
                    name,
                    id == self.instance,
                    cx.listener(move |this, _: &bool, _, cx| {
                        (this.instance, this.chosen) = (id, Vec::new());
                        cx.notify();
                    }),
                )
            });
            div().flex().flex_wrap().gap(px(m.gap)).children(chips.collect::<Vec<_>>())
        });
        let empty = friends.is_empty();
        let rows = friends.into_iter().map(|friend| {
            let id = friend.id;
            let on = self.chosen.contains(&id);
            div()
                .id(("friend", id.0))
                .role(Role::CheckBox)
                .aria_label(friend.name.clone())
                .flex()
                .flex_none()
                .items_center()
                .h(px(m.member_row.max(32.0)))
                .px(px(m.gap))
                .gap(px(m.gap * 1.25))
                .rounded(cx.ui().radius(10.0))
                .cursor_pointer()
                .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.08)))
                .when(!on && room == 0, |d| d.opacity(0.4))
                .child(
                    Avatar::new("avatar", friend.name.clone(), m.avatar_list.max(20.0))
                        .image(friend.avatar)
                        .presence(friend.presence),
                )
                .child(div().min_w_0().truncate().child(friend.name.clone()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .type_scale(Type::Small)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(friend.username),
                )
                .child(MaterialCheckbox::new("box", friend.name).checked(on).on_change({
                    let this = cx.weak_entity();
                    move |_, _, cx| _ = this.update(cx, |this, cx| this.toggle(id, room, cx))
                }))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle(id, room, cx)))
        });
        let rows: Vec<_> = rows.collect();
        let title = if self.channel.is_some() { t::ADD_PEOPLE } else { t::SELECT_FRIENDS };
        let action = if self.channel.is_some() { t::ADD } else { t::CREATE_DM };
        let ready = !self.busy && !self.chosen.is_empty();
        let small = |text: SharedString, ink| div().type_scale(Type::Small).text_color(color(ink)).child(text);
        dialog("group", cx.t(title), |window, cx| _ = overlay::close(window, cx))
            .width(460.0)
            .content(
                dialog_body()
                    .child(small(t::left(cx.lang(), room).into(), ColorRole::ON_SURFACE_VARIANT))
                    .children(servers)
                    .child(SearchBox::new("query", &self.query))
                    .child(
                        div()
                            .id("friends")
                            .flex()
                            .flex_col()
                            .h(px(300.0))
                            .overflow_y_scroll()
                            .children(rows)
                            .when(empty, |d| d.child(EmptyState::new(Glyph::Friends, cx.t(t::NO_FRIENDS)))),
                    )
                    .children(self.problem.clone().map(|e| small(e, ColorRole::ERROR))),
            )
            .action(
                button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(
                button("done", cx.t(action), Emphasis::Filled, cx)
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, window, cx| this.done(window, cx))),
            )
    }
}

// ---- Name and icon ----

pub fn edit(channel: Key, window: &mut Window, cx: &mut App) {
    let known = cx.core().read(|s| {
        let instance = s.instance(channel.instance)?;
        let info = instance.channel(channel.id)?;
        // The name made of those of the people is only shown as an example.
        let example = instance.recipients(info).map(|u| u.display_name()).collect::<Vec<_>>().join(", ");
        Some((info.name.clone().unwrap_or_default(), example, images::conversation(instance, info, 80.0)))
    });
    let Some((name, example, icon)) = known else { return };
    let view = cx.new(|cx| {
        let name = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let enter = cx.subscribe_in(&name, window, |this: &mut Edit, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.save(window, cx);
            }
        });
        Edit { channel, name, example: example.into(), icon, chosen: None, problem: None, busy: false, _enter: enter }
    });
    overlay::dialog(view.clone(), window, cx);
    overlay::focus_field(&view.read(cx).name, window);
}

struct Edit {
    channel: Key,
    name: Entity<InputState>,
    example: SharedString,
    icon: Option<Source>,
    /// A new icon, or `Some(None)` to have none.
    chosen: Option<Option<ImageData>>,
    problem: Option<SharedString>,
    busy: bool,
    _enter: Subscription,
}

impl Edit {
    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions { files: true, directories: false, multiple: false, prompt: None };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let read = path.clone();
            let bytes = cx.background_executor().spawn(async move { std::fs::read(read) }).await;
            let _ = this.update(cx, |this, cx| {
                match bytes.ok().and_then(|bytes| ImageData::new(&bytes).ok()) {
                    Some(image) => {
                        this.icon = Some(Source::File(path.into()));
                        (this.chosen, this.problem) = (Some(Some(image)), None);
                    }
                    None => this.problem = Some(cx.t(t::ICON_ERROR)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        cx.notify();
        let name = self.name.read(cx).value().trim().to_owned();
        let edit = ChannelEdit { name: Some(name), icon: self.chosen.clone(), ..Default::default() };
        let (core, channel) = (cx.core().clone(), self.channel);
        cx.spawn_in(window, async move |this, cx| {
            let saved = core.edit_channel(channel, edit).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match saved {
                    Ok(_) => window.defer(cx, |window, cx| _ = overlay::close(window, cx)),
                    Err(e) => this.problem = Some(errors::describe(&e, cx.lang())),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for Edit {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let remove = self.icon.is_some().then(|| {
            button("remove", cx.t(t::REMOVE_ICON), Emphasis::Text, cx).on_click(cx.listener(|this, _, _, cx| {
                (this.icon, this.chosen) = (None, Some(None));
                cx.notify();
            }))
        });
        let problem =
            self.problem.clone().map(|e| div().type_scale(Type::Small).text_color(color(ColorRole::ERROR)).child(e));
        dialog("edit-group", cx.t(t::EDIT_GROUP), |window, cx| _ = overlay::close(window, cx))
            .width(440.0)
            .content(
                dialog_body()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(16.0))
                            .child(Avatar::new("icon", self.example.clone(), 80.0).image(self.icon.clone()))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .items_start()
                                    .gap(px(4.0))
                                    .child(
                                        button("icon", cx.t(t::CHANGE_ICON), Emphasis::Tonal, cx)
                                            .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx))),
                                    )
                                    .children(remove),
                            ),
                    )
                    .child(
                        text_field("name", &self.name, cx.t(t::GROUP_NAME), cx)
                            .placeholder(self.example.clone())
                            .max_length(100),
                    )
                    .children(problem),
            )
            .action(
                button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(
                button("save", cx.t(common::SAVE), Emphasis::Filled, cx)
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
            )
    }
}

// ---- People ----

/// Names someone for everyone in the group.
pub fn nickname(channel: Key, user: Snowflake, window: &mut Window, cx: &mut App) {
    let current = cx.core().read(|s| {
        let nicks = s.channel(channel).map(|c| c.nicks.as_slice()).unwrap_or_default();
        nicks.iter().find(|n| n.id == user).map(|n| n.nick.clone()).unwrap_or_default()
    });
    Form::new(cx.t(t::GROUP_NICKNAME), cx.t(common::SAVE))
        .text(cx.t(t::GROUP_NICKNAME_TEXT))
        .optional(cx.t(t::NICKNAME), current)
        .open(window, cx, move |values, core| async move {
            let nick = values.into_iter().next().filter(|n| !n.is_empty());
            core.set_group_nick(channel, user, nick).await
        });
}

/// Names a friend, for ourselves only.
pub fn friend_nickname(person: Key, window: &mut Window, cx: &mut App) {
    let current = cx.core().read(|s| s.instance(person.instance)?.relationships.get(&person.id)?.nickname.clone());
    Form::new(cx.t(t::FRIEND_NICKNAME), cx.t(common::SAVE))
        .text(cx.t(t::FRIEND_NICKNAME_TEXT))
        .optional(cx.t(t::NICKNAME), current.unwrap_or_default())
        .open(window, cx, move |values, core| async move {
            let nick = values.into_iter().next().filter(|n| !n.is_empty());
            core.set_friend_nickname(person, nick).await
        });
}

pub fn remove(channel: Key, user: Snowflake, name: &str, window: &mut Window, cx: &mut App) {
    let question = overlay::Confirm {
        title: t::remove_title(cx.lang(), name).into(),
        text: cx.t(t::REMOVE_TEXT),
        action: cx.t(t::REMOVE_FROM_GROUP),
        danger: true,
    };
    overlay::confirm(question, window, cx, move |_, cx| {
        act(cx, |core| async move { core.remove_recipient(channel, user).await });
    });
}

pub fn make_owner(channel: Key, user: Snowflake, name: &str, window: &mut Window, cx: &mut App) {
    let question = overlay::Confirm {
        title: t::owner_title(cx.lang(), name).into(),
        text: cx.t(t::OWNER_TEXT),
        action: cx.t(t::MAKE_OWNER),
        danger: true,
    };
    overlay::confirm(question, window, cx, move |_, cx| {
        let edit = ChannelEdit { owner: Some(user), ..Default::default() };
        act(cx, |core| async move { core.edit_channel(channel, edit).await });
    });
}

// ---- Leaving ----

/// Asks before leaving, and whether to do it quietly.
pub fn leave(channel: Key, window: &mut Window, cx: &mut App) {
    let name = cx.core().read(|s| s.channel_name(channel)).into();
    let view = cx.new(|_| Leave { channel, name, silent: false });
    overlay::dialog(view, window, cx);
}

struct Leave {
    channel: Key,
    name: SharedString,
    silent: bool,
}

impl Render for Leave {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        let silent = switch("silent", cx.t(t::LEAVE_SILENTLY), self.silent, move |on, _, cx| {
            let on = *on;
            let _ = this.update(cx, |this, cx| {
                this.silent = on;
                cx.notify();
            });
        });
        let (channel, quietly) = (self.channel, self.silent);
        dialog("leave", t::leave_title(cx.lang(), &self.name), |window, cx| _ = overlay::close(window, cx))
            .width(420.0)
            .content(
                dialog_body()
                    .child(div().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(cx.t(t::LEAVE_TEXT)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(div().min_w_0().child(cx.t(t::LEAVE_SILENTLY)))
                            .child(silent),
                    ),
            )
            .action(
                button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(button("leave", cx.t(t::LEAVE), Emphasis::Danger, cx).on_click(move |_, window, cx| {
                overlay::close(window, cx);
                act(cx, |core| async move {
                    if quietly {
                        core.leave_group_silently(channel).await?;
                    } else {
                        core.delete_channel(channel).await?;
                    }
                    if core.read(|s| s.tabs().active().location == Location::Channel(channel)) {
                        core.go(Location::Friends);
                    }
                    Ok(())
                });
            }))
    }
}
