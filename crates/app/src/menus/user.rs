use super::copy_id;
use crate::{
    calls::{self, stream},
    dialogs::{
        group,
        moderate::{self, Action, Moderated},
    },
    i18n::{Translate, calls as c, dialogs as d, features, menus as t, moderation as mt, notes as nt, social, video},
    manage, notes,
    overlay::{self, Confirm},
    popups,
    shared::{AppExt, act, act_then},
    shell::{active_channel, with_composer_of},
    signals,
};
use gpui_kit::{App, Pixels, Point, SharedString, Window};
use turbocord_core::{Key, Location, PersonSound, Snowflake, State, audio::MAX_VOLUME, client::MemberEdit, clock};
use turbocord_model::{ChannelKind, Member, Permissions, RelationshipKind, User};
use turbocord_ui::{icons::Glyph, overlay::MenuEntry};

/// What a group conversation allows.
struct Group {
    owned: bool,
    nicknames: bool,
}

/// `place` is the channel, or the guild, where the person was clicked.
pub fn open(place: Key, user: Snowflake, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    super::apps::prepare(place, cx);
    overlay::menu(at, window, cx, move |_, cx| entries(place, user, None, at, cx));
}

/// What the menu of someone says.
#[cfg(test)]
pub fn labels(place: Key, user: Snowflake, cx: &App) -> Vec<String> {
    entries(place, user, None, Point::default(), cx).iter().map(|e| e.label().to_string()).collect()
}

/// For someone the core may not have met, from a list that says who they are.
pub fn open_known(guild: Key, user: User, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    overlay::menu(at, window, cx, move |_, cx| entries(guild, user.id, Some(&user), at, cx));
}

/// Opens the private conversation with someone.
pub fn message(user: Key, cx: &mut App) {
    act(cx, |core| async move {
        let channel = core.open_private_channel(user.instance, vec![user.id]).await?;
        core.go(Location::Channel(channel));
        Ok(())
    });
}

/// Whether there is a message field on screen, to write in.
fn is_writing(state: &State) -> bool {
    let shown = state.shown_channel().and_then(|key| Some((key, state.channel(key)?)));
    shown.is_some_and(|(key, channel)| {
        // Those of a voice channel are not shown yet.
        channel.kind.has_messages()
            && !channel.kind.is_voice()
            && state.permissions(key).contains(Permissions::SEND_MESSAGES)
    })
}

fn entries(place: Key, user: Snowflake, met: Option<&User>, at: Point<Pixels>, cx: &App) -> Vec<MenuEntry> {
    let person = place.with(user);
    let known = cx.core().read(|s| {
        let instance = s.instance(place.instance)?;
        let known = s.user(person).or(met)?;
        let name = s.display_name(place, known).to_owned();
        let info = instance.channel(place.id);
        let private = info.is_some_and(|c| c.kind == ChannelKind::Dm);
        let here = |c: &&turbocord_model::Channel| c.recipient_ids.contains(&user) || user == instance.me.id;
        let group = info.filter(|c| c.kind == ChannelKind::GroupDm).filter(here).map(|c| Group {
            owned: c.owner_id == Some(instance.me.id),
            nicknames: !instance.config.endpoints.quirks.official,
        });
        Some((name, instance.relationship(user), instance.me.id == user, known.bot, private, group))
    });
    let mut entries = vec![
        MenuEntry::new(cx.t(t::PROFILE), move |window, cx| popups::profile::open(place, user, at, window, cx))
            .icon(Glyph::Person),
    ];
    let Some((name, relationship, me, bot, private, in_group)) = known else { return entries };
    // The settings hide the message being written.
    if met.is_none() && cx.core().read(is_writing) {
        let mentioned = name.clone();
        entries.push(
            MenuEntry::new(cx.t(t::MENTION), move |window, cx| {
                let (label, wire) = (format!("@{mentioned}"), format!("<@{user}>"));
                // From the list of members, `place` is what the active pane shows.
                let shown = active_channel(cx).filter(|c| cx.core().read(|s| s.guild_of(*c)) == Some(place));
                with_composer_of(shown.unwrap_or(place), window, cx, |c, window, cx| {
                    c.insert_name(label, wire, window, cx);
                });
            })
            .icon(Glyph::At),
        );
    }
    if !me && !private {
        entries.push(MenuEntry::new(cx.t(t::MESSAGE), move |_, cx| message(person, cx)).icon(Glyph::Direct));
    }
    if !me && !bot && relationship != RelationshipKind::Blocked && !calls::is_in(place, cx) {
        let run =
            move |_: &mut Window, cx: &mut App| if private { calls::start(place, cx) } else { calls::call(person, cx) };
        entries.push(MenuEntry::new(cx.t(c::CALL_PERSON), run).icon(Glyph::Call));
    }
    if relationship == RelationshipKind::Friend {
        entries.push(
            MenuEntry::new(cx.t(social::FRIEND_NICKNAME), move |window, cx| {
                group::friend_nickname(person, window, cx);
            })
            .icon(Glyph::Edit),
        );
    }
    if let Some(known) = in_group {
        let mut own = Vec::new();
        if known.nicknames {
            own.push(
                MenuEntry::new(cx.t(social::GROUP_NICKNAME), move |window, cx| {
                    group::nickname(place, user, window, cx);
                })
                .icon(Glyph::Note),
            );
        }
        if known.owned && !me {
            let (owner, removed) = (name.clone(), name.clone());
            own.push(
                MenuEntry::new(cx.t(social::MAKE_OWNER), move |window, cx| {
                    group::make_owner(place, user, &owner, window, cx);
                })
                .icon(Glyph::Crown),
            );
            own.push(
                MenuEntry::new(cx.t(social::REMOVE_FROM_GROUP), move |window, cx| {
                    group::remove(place, user, &removed, window, cx);
                })
                .icon(Glyph::Close)
                .danger(),
            );
        }
        let first = entries.len();
        entries.extend(own);
        if first < entries.len() {
            let entry = entries.remove(first);
            entries.insert(first, entry.separated());
        }
    }
    let (hearing, silencing) = voice(place, user, me, cx);
    super::add_group(&mut entries, hearing);
    super::add_group(&mut entries, noting(place, user, cx));
    entries.extend(super::apps::entry(place, super::apps::USER, user, cx));
    if !me && !bot {
        let ask = move |_: &mut Window, cx: &mut App| act(cx, |core| async move { core.add_friend(person).await });
        let undo = move |_: &mut Window, cx: &mut App| {
            act(cx, |core| async move { core.remove_relationship(person).await });
        };
        let friend = match relationship {
            RelationshipKind::Friend => {
                let name = name.clone();
                Some(
                    MenuEntry::new(cx.t(t::REMOVE_FRIEND), move |window, cx| remove(person, &name, window, cx))
                        .icon(Glyph::Close),
                )
            }
            RelationshipKind::Incoming => Some(MenuEntry::new(cx.t(t::ACCEPT_FRIEND), ask).icon(Glyph::PersonAdd)),
            RelationshipKind::Outgoing => Some(MenuEntry::new(cx.t(t::CANCEL_REQUEST), undo).icon(Glyph::Close)),
            RelationshipKind::Blocked => None,
            _ => Some(MenuEntry::new(cx.t(t::ADD_FRIEND), ask).icon(Glyph::PersonAdd)),
        };
        entries.extend(friend.map(MenuEntry::separated));
        if relationship != RelationshipKind::Blocked {
            entries.push(super::ignoring::entry(person, &name, cx));
        }
        entries.push(if relationship == RelationshipKind::Blocked {
            MenuEntry::new(cx.t(t::UNBLOCK), undo).icon(Glyph::Undo)
        } else {
            MenuEntry::new(cx.t(t::BLOCK), move |window, cx| block(person, &name, window, cx))
                .icon(Glyph::Cancel)
                .danger()
        });
    }
    super::add_group(&mut entries, silencing);
    super::add_group(&mut entries, moderation(place, user, me, cx));
    entries.extend(copy_id(t::COPY_USER_ID, user, cx));
    entries.extend(crate::dev::raw::entry(crate::dev::raw::Object::User { channel: place, id: user }, cx));
    entries
}

/// Writing down what someone of our call says, ourselves included.
fn noting(place: Key, user: Snowflake, cx: &App) -> Vec<MenuEntry> {
    let channel = cx.core().read(|s| {
        let channel = s.call.as_ref()?.channel;
        // The same person, seen from another account or server, is not the one of the call.
        let there = channel.instance == place.instance && calls::names_of(s, channel).contains(&user);
        there.then_some(channel)
    });
    let Some(channel) = channel.filter(|_| notes::is_on(cx)) else { return Vec::new() };
    let on = notes::going(channel, Some(user), cx).is_some();
    let label = if on { nt::STOP_PERSON } else { nt::NOTE_PERSON };
    vec![MenuEntry::new(cx.t(label), move |_, cx| notes::toggle(channel, Some(user), cx)).icon(Glyph::Note)]
}

/// How we hear someone.
fn hearing(person: Key, cx: &App) -> Vec<MenuEntry> {
    let heard = cx.core().read(|s| s.settings.voice.heard(person));
    let percent = features::percent(cx.lang(), (heard.volume * 100.0).round());
    let set = move |to: f32, _: &mut Window, cx: &mut App| {
        // Around what they are, the pointer cannot be that precise.
        let volume = if (to * MAX_VOLUME - 1.0).abs() < 0.04 { 1.0 } else { to * MAX_VOLUME };
        let volume = (volume * 100.0).round() / 100.0;
        let now = cx.core().read(|s| s.settings.voice.heard(person));
        if now.volume != volume {
            cx.core().hear_person(PersonSound { volume, ..now });
        }
    };
    let at = (heard.volume / MAX_VOLUME, 1.0 / MAX_VOLUME, 0.025);
    let volume = MenuEntry::slider(cx.t(c::VOLUME), at, percent, cx.t(c::RESET_VOLUME), set).icon(Glyph::Voice);
    let mute = MenuEntry::new(cx.t(c::MUTE_HERE), move |_, cx| {
        let now = cx.core().read(|s| s.settings.voice.heard(person));
        cx.core().hear_person(PersonSound { muted: !now.muted, ..now });
    });
    let mut entries = vec![volume, mute.icon(Glyph::VolumeOff).checked(heard.muted).stays()];
    let (watched, shares) = cx.core().read(|s| (stream::is_watched(s, person), s.watching_refused(person).is_none()));
    if watched {
        entries.push(stream::volume_entry(person, cx));
        entries.push(
            MenuEntry::new(cx.t(video::LEAVE_STREAM), move |_, cx| cx.core().stop_watching(person)).icon(Glyph::Close),
        );
    } else if shares {
        entries.push(
            MenuEntry::new(cx.t(video::WATCH_SCREEN), move |_, cx| calls::video::watch(person, cx))
                .icon(Glyph::ScreenShare),
        );
    }
    entries
}

/// About someone of a conversation with a call: how we hear them, or having it ring at them again.
fn in_private_call(channel: Key, user: Snowflake, me: bool, cx: &App) -> Option<Vec<MenuEntry>> {
    let (there, ringing) = cx.core().read(|s| {
        let call = s.private_call(channel)?;
        Some((call.people.contains_key(&user), call.ringing.contains(&user)))
    })?;
    if me {
        return Some(Vec::new());
    }
    if there {
        return Some(hearing(channel.with(user), cx));
    }
    // Only those who are in it call the others.
    let entry = calls::is_in(channel, cx).then(|| {
        if ringing {
            MenuEntry::new(cx.t(c::STOP_RINGING), move |_, cx| {
                act(cx, |core| async move { core.stop_ringing(channel, user).await });
            })
            .icon(Glyph::CallEnd)
        } else {
            MenuEntry::new(cx.t(c::RING), move |_, cx| {
                act(cx, |core| async move { core.ring(channel, Some(user)).await });
            })
            .icon(Glyph::Call)
        }
    });
    Some(entry.into_iter().collect())
}

/// About someone in a call: how we hear them, then what we may do to them in a channel.
fn voice(place: Key, user: Snowflake, me: bool, cx: &App) -> (Vec<MenuEntry>, Vec<MenuEntry>) {
    if let Some(entries) = in_private_call(place, user, me, cx) {
        return (entries, Vec::new());
    }
    let person = place.with(user);
    let known = cx.core().read(|s| {
        let guild = s.guild(place).map(|_| place).or_else(|| s.guild_of(place))?;
        let (there, permissions) = calls::place_of(s, guild, user)?;
        // Those where we could go ourselves: servers want it.
        let open = |key: Key| s.permissions(key).contains(Permissions::VIEW_CHANNEL | Permissions::CONNECT);
        let voice = |key: &Key| {
            s.channel(*key).is_some_and(|c| c.kind == ChannelKind::Voice) && Some(key.id) != there.channel_id
        };
        let rows = s.channel_rows(guild, true).into_iter().map(|row| row.key);
        let others = rows.filter(voice).filter(|key| open(*key));
        let others: Vec<_> = others.map(|key| (key.id, s.channel_name(key))).collect();
        Some((guild, there, permissions, others))
    });
    let Some((guild, there, permissions, others)) = known else { return Default::default() };
    let hearing = if me { Vec::new() } else { hearing(person, cx) };
    let mut silencing = Vec::new();
    let toggle = |label, glyph, on: bool, edit: MemberEdit| {
        MenuEntry::new(cx.t(label), move |_, cx| calls::silence(guild, user, edit.clone(), cx))
            .icon(glyph)
            .checked(on)
            .stays()
    };
    if let Some(channel) = there.channel_id {
        silencing.extend(calls::stage::person_entries(guild.with(channel), user, cx));
    }
    if permissions.contains(Permissions::MUTE_MEMBERS) {
        let edit = MemberEdit { mute: Some(!there.mute), ..Default::default() };
        silencing.push(toggle(c::SERVER_MUTE, Glyph::MicOff, there.mute, edit));
    }
    if permissions.contains(Permissions::DEAFEN_MEMBERS) {
        let edit = MemberEdit { deaf: Some(!there.deaf), ..Default::default() };
        silencing.push(toggle(c::SERVER_DEAFEN, Glyph::HeadphonesOff, there.deaf, edit));
    }
    if permissions.contains(Permissions::MOVE_MEMBERS) {
        if !others.is_empty() {
            let entry = |(id, name): (Snowflake, String)| {
                MenuEntry::new(name, move |_, cx| calls::move_to(guild, user, Some(id), cx)).icon(Glyph::Voice)
            };
            let entries = others.into_iter().map(entry).collect();
            silencing.push(MenuEntry::submenu(cx.t(c::MOVE_TO), entries).icon(Glyph::ArrowForward));
        }
        silencing.push(
            MenuEntry::new(cx.t(c::DISCONNECT), move |_, cx| calls::move_to(guild, user, None, cx))
                .icon(Glyph::CallEnd)
                .danger(),
        );
    }
    (hearing, silencing)
}

/// What we may change of a member: name, roles, and whether they stay.
fn moderation(place: Key, user: Snowflake, me: bool, cx: &App) -> Vec<MenuEntry> {
    struct Known {
        guild: Key,
        name: SharedString,
        permissions: Permissions,
        above: bool,
        member: Option<Member>,
        owned: bool,
    }
    let known = cx.core().read(|s| {
        let guild = s.guild(place).map(|_| place).or_else(|| s.guild_of(place))?;
        let (state, instance) = (s.guild(guild)?, s.instance(guild.instance)?);
        let known = s.user(place.with(user));
        Some(Known {
            guild,
            name: known.map_or_else(|| user.to_string(), |u| s.display_name(guild, u).to_owned()).into(),
            permissions: state.base_permissions(instance.me.id),
            above: instance.outranks(guild.id, user),
            member: state.members.get(&user).cloned(),
            owned: state.info.owner_id == Some(instance.me.id),
        })
    });
    let Some(Known { guild, name, permissions, above, member, owned }) = known else { return Vec::new() };
    let can = |p| permissions.contains(p);
    let mut entries = Vec::new();
    if me && can(Permissions::CHANGE_NICKNAME) || !me && above && can(Permissions::MANAGE_NICKNAMES) {
        entries.push(
            MenuEntry::new(cx.t(mt::CHANGE_NICKNAME), move |window, cx| moderate::nickname(guild, user, window, cx))
                .icon(Glyph::Edit),
        );
    }
    if can(Permissions::MANAGE_ROLES) && (me || above) {
        let roles = roles(guild, user, member.as_ref(), cx);
        if !roles.is_empty() {
            entries.push(MenuEntry::submenu(cx.t(mt::ROLES), roles).icon(Glyph::Badge));
        }
    }
    if me || !above {
        return entries;
    }
    let lang = cx.lang();
    let silenced = member
        .as_ref()
        .and_then(|m| clock::parse_iso(m.communication_disabled_until.as_deref()?))
        .is_some_and(|until| until > clock::now_ms());
    let action = |label: String, glyph, action: Action| {
        let person = (user, name.clone());
        MenuEntry::new(label, move |window, cx| moderate::open(action, guild, vec![person.clone()], window, cx))
            .icon(glyph)
            .danger()
    };
    let mut last = Vec::new();
    if can(Permissions::MODERATE_MEMBERS) {
        last.push(if silenced {
            MenuEntry::new(mt::remove_timeout(lang, &name), move |_, cx| moderate::end_timeout(guild, user, cx))
                .icon(Glyph::Timer)
        } else {
            action(mt::timeout(lang, &name), Glyph::Timer, Action::Timeout)
        });
    }
    if can(Permissions::KICK_MEMBERS) {
        last.push(action(mt::kick(lang, &name), Glyph::PersonRemove, Action::Kick));
    }
    if can(Permissions::BAN_MEMBERS) {
        last.push(action(mt::ban(lang, &name), Glyph::Gavel, Action::Ban));
    }
    if owned {
        let name = name.clone();
        last.push(
            MenuEntry::new(cx.t(mt::TRANSFER), move |window, cx| manage::guild::give(guild, user, &name, window, cx))
                .icon(Glyph::Crown),
        );
    }
    super::add_group(&mut entries, last);
    entries
}

/// The roles we may hand out, ticked when the member has them.
fn roles(guild: Key, user: Snowflake, member: Option<&Member>, cx: &App) -> Vec<MenuEntry> {
    let Some(member) = member else { return Vec::new() };
    let all = manage::choose::sorted_roles(guild, cx).into_iter();
    let given = all.filter(|r| r.id != guild.id && !r.managed && manage::guild::is_editable_role(guild, r, cx));
    given
        .map(|role| {
            let (id, has) = (role.id, member.roles.contains(&role.id));
            MenuEntry::new(role.name, move |_, cx| {
                act_then(
                    cx,
                    |core| async move {
                        if has { core.remove_role(guild, user, id).await } else { core.add_role(guild, user, id).await }
                    },
                    move |(), cx| {
                        signals::tell(Moderated { guild, users: vec![user], gone: false }, cx);
                    },
                );
            })
            .checked(has)
            .stays()
        })
        .collect()
}

fn remove(person: Key, name: &str, window: &mut Window, cx: &mut App) {
    let question = Confirm {
        title: d::remove_friend_title(cx.lang(), name).into(),
        text: cx.t(d::REMOVE_FRIEND_TEXT),
        action: cx.t(t::REMOVE_FRIEND),
        danger: true,
    };
    overlay::confirm(question, window, cx, move |_, cx| {
        act(cx, |core| async move { core.remove_relationship(person).await });
    });
}

fn block(person: Key, name: &str, window: &mut Window, cx: &mut App) {
    let question = Confirm {
        title: d::block_title(cx.lang(), name).into(),
        text: cx.t(d::BLOCK_TEXT),
        action: cx.t(t::BLOCK),
        danger: true,
    };
    overlay::confirm(question, window, cx, move |_, cx| {
        act(cx, |core| async move { core.block(person).await });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_is_mentioned_where_nothing_is_written() {
        let mut state = State::default();
        state.view.visible = true;
        assert_eq!(state.tabs().active().location, Location::Friends);
        assert!(!is_writing(&state));
    }
}
