//! Private messages, then every guild of every instance.

use super::{
    Rows,
    navigate::{follow_click, open_in_new_tab},
    rail_order::{Place, drop_on},
};
use crate::{
    bridge::follow,
    dialogs,
    i18n::{Translate, common, shell as t},
    images, menus, overlay,
    plugins::shown,
    shared::{AppExt, act},
};
use gpui_kit::{prelude::*, *};
use std::time::Duration;
use turbocord_core::{
    Change, InstanceId, Key, Location, RailEntry, State,
    state::{Badge, RailItem as Item},
};
use turbocord_plugin_host::Target;
use turbocord_ui::{
    Metrics, UiExt,
    icons::Glyph,
    media::Source,
    rail::{RailItem, Talker, Voice, VoicePlace, rail_folder, rail_separator},
    theme::{ColorRole, color},
};

pub struct Rail {
    /// A number for each guild and folder ever shown: rows are known by numbers.
    known: Vec<(InstanceId, Place)>,
    /// Only those in view are drawn, and their pictures loaded: there can be hundreds.
    rows: Rows<RowId>,
    lines: Vec<Line>,
    shown: Option<Key>,
    /// Where we talk, as last seen.
    call: Option<Key>,
    /// What the heights were measured with.
    measured: Option<Metrics>,
    _follow: Subscription,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum RowId {
    Direct,
    ReadAll,
    Separator(Option<InstanceId>),
    Place(InstanceId, Place),
    Add,
    Discover,
}

#[derive(Clone)]
enum Line {
    /// Private messages: whether they are on screen, and what they hold.
    Direct(bool, Badge),
    /// Marks everything read, while something is not.
    ReadAll,
    Separator(Option<(InstanceId, SharedString)>),
    Face(InstanceId, Option<SharedString>, Face),
    Add,
    Discover,
}

impl Line {
    fn id(&self) -> RowId {
        match self {
            Self::Direct(..) => RowId::Direct,
            Self::ReadAll => RowId::ReadAll,
            Self::Separator(origin) => RowId::Separator(origin.as_ref().map(|(instance, _)| *instance)),
            Self::Face(instance, _, Face::Guild(face)) => RowId::Place(*instance, Place::Guild(face.key.id)),
            Self::Face(instance, _, Face::Folder { id, .. }) => RowId::Place(*instance, Place::Folder(*id)),
            Self::Add => RowId::Add,
            Self::Discover => RowId::Discover,
        }
    }
}

/// Numbers of the buttons, away from those of the guilds.
const DIRECT: u64 = u64::MAX;
const ADD: u64 = u64::MAX - 1;
const DISCOVER: u64 = u64::MAX - 2;
const READ_ALL: u64 = u64::MAX - 3;

#[derive(Clone)]
struct GuildFace {
    key: Key,
    name: SharedString,
    icon: Option<Source>,
    badge: Badge,
    available: bool,
    voice: Option<Voice>,
}

#[derive(Clone)]
enum Face {
    Guild(GuildFace),
    Folder { id: u64, name: SharedString, color: Option<u32>, open: bool, badge: Badge, guilds: Vec<GuildFace> },
}

struct Section {
    instance: InstanceId,
    /// Name and icon of a self-hosted instance.
    origin: Option<SharedString>,
    faces: Vec<Face>,
}

/// Who talks in a guild, channel by channel.
fn voice(state: &State, guild: Key) -> Option<Voice> {
    const NAMED: usize = 8;
    let ours = state.is_talking_in(guild);
    let places = state.talking_in(guild);
    let instance = state.instance(guild.instance)?;
    let places: Vec<_> = places
        .into_iter()
        .map(|(channel, there)| {
            let mut people: Vec<_> = there
                .iter()
                .filter_map(|v| Some((v, state.user(guild.with(v.user_id))?)))
                .map(|(v, user)| {
                    let signs = [
                        (v.self_stream, Glyph::ScreenShare, ColorRole::ERROR),
                        (v.self_video, Glyph::Camcorder, ColorRole::ON_SURFACE_VARIANT),
                        (v.self_deaf || v.deaf, Glyph::HeadphonesOff, ColorRole::ON_SURFACE_VARIANT),
                        ((v.self_mute || v.mute) && !v.self_deaf, Glyph::MicOff, ColorRole::ON_SURFACE_VARIANT),
                    ];
                    Talker {
                        name: state.display_name(guild, user).to_owned().into(),
                        avatar: images::member_avatar(instance, Some(guild.id), user, 24.0),
                        marks: signs.into_iter().filter(|(on, ..)| *on).map(|(_, glyph, role)| (glyph, role)).collect(),
                    }
                })
                .collect();
            people.sort_by_key(|p| p.name.to_lowercase());
            people.truncate(NAMED);
            VoicePlace { name: state.channel_name(channel).into(), more: there.len() - people.len(), people }
        })
        .collect();
    (ours || !places.is_empty()).then_some(Voice { ours, places })
}

fn sections(state: &State, size: f32) -> Vec<Section> {
    let guild = |key: Key, badge: Badge, available: bool| {
        let instance = state.instance(key.instance)?;
        let info = &instance.guilds.get(&key.id)?.info;
        Some(GuildFace {
            key,
            name: info.name.clone().into(),
            icon: images::guild_icon(instance, info, size),
            badge,
            available,
            voice: voice(state, key),
        })
    };
    let face = |item: Item| match item {
        Item::Guild { key, badge, available } => guild(key, badge, available).map(Face::Guild),
        Item::Folder { folder, badge, guilds } => {
            let guilds: Vec<_> = guilds
                .into_iter()
                .filter_map(|g| match g {
                    Item::Guild { key, badge, available } => guild(key, badge, available),
                    Item::Folder { .. } => None,
                })
                .collect();
            let names = || guilds.iter().map(|g| g.name.as_ref()).collect::<Vec<_>>().join(", ");
            let name = folder.name.filter(|n| !n.is_empty()).unwrap_or_else(names);
            Some(Face::Folder {
                id: folder.id,
                name: name.into(),
                color: folder.color,
                open: folder.open,
                badge,
                guilds,
            })
        }
    };
    // Official Discord first, then the others, each after a separator.
    let mut sections: Vec<_> = state
        .rail()
        .into_iter()
        .filter_map(|view| {
            let instance = state.instance(view.instance)?;
            let official = instance.config.endpoints.quirks.official;
            let origin = (!official).then(|| instance.config.name.clone().into());
            Some(Section { instance: view.instance, origin, faces: view.items.into_iter().filter_map(face).collect() })
        })
        .collect();
    sections.sort_by_key(|s| s.origin.is_some());
    sections
}

impl Rail {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |this: &mut Self, batch, cx| {
            let mine = |c: &Change| {
                matches!(
                    c,
                    Change::Instances
                        | Change::Settings
                        | Change::Connection(_)
                        | Change::Guilds
                        | Change::Guild(_)
                        | Change::Unread(_)
                        | Change::PrivateChannels
                        | Change::Tabs
                        | Change::Voice
                )
            };
            // Somebody starts or stops talking many times a minute, which shows nothing here.
            let call = cx.core().read(|s| s.call.as_ref().and_then(|call| call.guild));
            let moved = std::mem::replace(&mut this.call, call) != call;
            if moved || batch.any(mine) {
                cx.notify();
            }
        });
        let ornaments = shown::follow(cx, |_, t| matches!(t, Target::Guild(_)));
        Self {
            known: Vec::new(),
            rows: Rows::new(ListState::new(0, ListAlignment::Top, px(200.0))),
            lines: Vec::new(),
            shown: None,
            call: None,
            measured: None,
            _follow: Subscription::join(follow, ornaments),
        }
    }

    fn number(&mut self, instance: InstanceId, place: Place) -> u64 {
        let found = self.known.iter().position(|k| *k == (instance, place));
        found.unwrap_or_else(|| {
            self.known.push((instance, place));
            self.known.len() - 1
        }) as u64
    }

    fn dropped(&self, dragged: u64, target: (InstanceId, Place), after: bool, cx: &App) {
        let Some((instance, moved)) = usize::try_from(dragged).ok().and_then(|i| self.known.get(i)).copied() else {
            return;
        };
        // A guild cannot leave its server.
        if instance == target.0 {
            cx.core().edit_rail(instance, |entries| drop_on(entries, moved, target.1, after));
        }
    }

    fn guild(&mut self, face: GuildFace, origin: Option<SharedString>, cx: &mut Context<Self>) -> RailItem {
        let key = face.key;
        let place = Place::Guild(key.id);
        let number = self.number(key.instance, place);
        let name = if face.available { face.name } else { t::unavailable(cx.lang(), face.name).into() };
        let item = RailItem::guild(number, name, face.icon)
            .selected(self.shown == Some(key))
            .unread(face.badge.unread)
            .mentions(face.badge.mentions)
            .muted(!face.available)
            .voice(face.voice)
            .ornaments(shown::ornaments(Target::Guild(key), cx))
            .on_click(move |e, _, cx| {
                let entrance = cx.core().read(|s| s.entrance(key));
                follow_click(entrance, e, cx);
            })
            .on_middle_click(move |_, _, cx| {
                let entrance = cx.core().read(|s| s.entrance(key));
                open_in_new_tab(entrance, false, cx);
            })
            .on_menu(move |at, window, cx| menus::guild::open(key, at, window, cx))
            .on_drop(self.on_drop((key.instance, place), cx));
        match origin {
            Some(origin) => item.instance(origin, None),
            None => item,
        }
    }

    fn on_drop(
        &self,
        target: (InstanceId, Place),
        cx: &Context<Self>,
    ) -> impl Fn(u64, bool, &mut Window, &mut App) + 'static + use<> {
        let this = cx.weak_entity();
        move |dragged, after, _, cx| {
            if let Some(this) = this.upgrade() {
                this.read(cx).dropped(dragged, target, after, cx);
            }
        }
    }
}

/// Shows it at once. Servers learn it when nobody can undo it any more, which is a
/// little longer than the message stays: the pointer over it keeps it there.
pub fn read_everything(cx: &mut App) {
    const HOLD: Duration = Duration::from_secs(15);
    act(cx, |core| async move { core.read_everything(HOLD).await });
    overlay::toast_with(cx.t(t::ALL_READ), cx.t(common::UNDO), cx, |_, cx| {
        if !cx.core().undo_read_everything() {
            overlay::toast(cx.t(t::ALREADY_TOLD), cx);
        }
    });
}

/// What the rail shows, from top to bottom.
fn lines(state: &State, size: f32) -> Vec<Line> {
    let mut badge = Badge::default();
    for conversation in state.conversations(None) {
        badge.mentions += conversation.badge.mentions;
        badge.unread |= conversation.badge.unread && !conversation.muted;
    }
    let mut lines = vec![Line::Direct(state.shows_private_channels(), badge)];
    if state.settings.features.read_all_button && state.has_unread() {
        lines.push(Line::ReadAll);
    }
    lines.push(Line::Separator(None));
    for (i, section) in sections(state, size).into_iter().enumerate() {
        let Section { instance, origin, faces } = section;
        // The first section already follows the separator of the conversations.
        if let Some(name) = &origin
            && !(i == 0 && faces.is_empty())
        {
            if i == 0 {
                lines.pop();
            }
            lines.push(Line::Separator(Some((instance, name.clone()))));
        }
        lines.extend(faces.into_iter().map(|face| Line::Face(instance, origin.clone(), face)));
    }
    lines.extend([Line::Add, Line::Discover]);
    lines
}

impl Rail {
    fn row(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(line) = self.lines.get(index).cloned() else { return div().into_any_element() };
        let row = match line {
            Line::Direct(shown, badge) => RailItem::action(DIRECT, cx.t(t::DIRECT_MESSAGES), Glyph::Direct)
                .selected(shown)
                .unread(badge.unread)
                .mentions(badge.mentions)
                .on_click(|e, _, cx| follow_click(Location::Friends, e, cx))
                .on_middle_click(|_, _, cx| open_in_new_tab(Location::Friends, false, cx))
                .into_any_element(),
            Line::ReadAll => RailItem::action(READ_ALL, cx.t(t::READ_ALL), Glyph::MarkRead)
                .on_click(|_, _, cx| read_everything(cx))
                .into_any_element(),
            Line::Separator(origin) => rail_separator(origin.map(|(_, name)| name), cx).into_any_element(),
            Line::Face(_, origin, Face::Guild(face)) => self.guild(face, origin, cx).into_any_element(),
            Line::Face(instance, origin, Face::Folder { id, name, color, open, badge, guilds }) => {
                let place = Place::Folder(id);
                let number = self.number(instance, place);
                let minis = guilds.iter().map(|g| (g.name.clone(), g.icon.clone())).collect();
                let here = guilds.iter().any(|g| self.shown == Some(g.key));
                // Closed, it says for its guilds where we are; the others can wait.
                let talking = guilds.iter().find(|g| g.voice.as_ref().is_some_and(|v| v.ours));
                let talking = talking.filter(|_| !open).and_then(|g| g.voice.clone());
                let folder = RailItem::folder(number, t::folder(cx.lang(), name), color, open, minis)
                    .selected(here && !open)
                    .unread(badge.unread && !open)
                    .voice(talking)
                    .mentions(if open { 0 } else { badge.mentions })
                    .on_click(move |_, _, cx| {
                        cx.core().edit_rail(instance, |entries| {
                            for entry in entries {
                                if let RailEntry::Folder(f) = entry
                                    && f.id == id
                                {
                                    f.open = !f.open;
                                }
                            }
                        });
                    })
                    .on_drop(self.on_drop((instance, place), cx));
                if open {
                    let content: Vec<_> = guilds.into_iter().map(|g| self.guild(g, origin.clone(), cx)).collect();
                    rail_folder(color, cx).child(folder).children(content).into_any_element()
                } else {
                    folder.into_any_element()
                }
            }
            Line::Add => RailItem::action(ADD, cx.t(t::ADD_SERVER), Glyph::Add)
                .accent(true)
                .on_click(|_, window, cx| dialogs::add_server::open(window, cx))
                .into_any_element(),
            Line::Discover => RailItem::action(DISCOVER, cx.t(t::DISCOVER), Glyph::Explore)
                .accent(true)
                .on_click(|_, window, cx| crate::pages::discover::open(window, cx))
                .into_any_element(),
        };
        div().w_full().pb(px(cx.ui().metrics().gap)).child(row).into_any_element()
    }
}

impl Render for Rail {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let (lines, shown) = cx.core().read(|s| (lines(s, m.rail_item), s.shown_guild()));
        self.rows.update(lines.iter().map(Line::id).collect());
        (self.lines, self.shown) = (lines, shown);
        if self.measured.replace(m) != Some(m) {
            self.rows.list.remeasure();
        }
        let rows = list(self.rows.list.clone(), cx.processor(|this, i: usize, _, cx| this.row(i, cx)))
            .size_full()
            .pt(px(m.gap * 1.25))
            .pb(px(m.gap * 0.25));
        div().id("rail").role(Role::Navigation).size_full().bg(color(ColorRole::SURFACE_CONTAINER_LOWEST)).child(rows)
    }
}
