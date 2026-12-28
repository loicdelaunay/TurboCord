//! Private messages, then every guild of every instance.

use super::{
    navigate::{follow_click, open_in_new_tab},
    rail_order::{Place, drop_on},
};
use crate::{
    bridge::follow,
    dialogs,
    i18n::{Translate, shell as t},
    images, menus,
    plugins::shown,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{
    Change, InstanceId, Key, Location, RailEntry, State,
    state::{Badge, RailItem as Item},
};
use turbocord_plugin_host::Target;
use turbocord_ui::{
    UiExt,
    icons::Glyph,
    media::Source,
    rail::{RailItem, rail_folder, rail_separator},
    theme::{ColorRole, color},
};

pub struct Rail {
    /// A number for each guild and folder ever shown: rows are known by numbers.
    known: Vec<(InstanceId, Place)>,
    _follow: Subscription,
}

/// Numbers of the buttons, away from those of the guilds.
const DIRECT: u64 = u64::MAX;
const ADD: u64 = u64::MAX - 1;
const DISCOVER: u64 = u64::MAX - 2;

struct GuildFace {
    key: Key,
    name: SharedString,
    icon: Option<Source>,
    badge: Badge,
    available: bool,
}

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
        let follow = follow(cx, |_, batch, cx| {
            let mine = |c: &Change| {
                matches!(
                    c,
                    Change::Instances
                        | Change::Guilds
                        | Change::Guild(_)
                        | Change::Unread(_)
                        | Change::PrivateChannels
                        | Change::Tabs
                )
            };
            if batch.any(mine) {
                cx.notify();
            }
        });
        let ornaments = shown::follow(cx, |_, t| matches!(t, Target::Guild(_)));
        Self { known: Vec::new(), _follow: Subscription::join(follow, ornaments) }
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

    fn guild(
        &mut self,
        face: GuildFace,
        shown: Option<Key>,
        origin: Option<SharedString>,
        cx: &mut Context<Self>,
    ) -> RailItem {
        let key = face.key;
        let place = Place::Guild(key.id);
        let number = self.number(key.instance, place);
        let name = if face.available { face.name } else { t::unavailable(cx.lang(), face.name).into() };
        let item = RailItem::guild(number, name, face.icon)
            .selected(shown == Some(key))
            .unread(face.badge.unread)
            .mentions(face.badge.mentions)
            .muted(!face.available)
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

impl Render for Rail {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let (sections, shown, private, private_badge) = cx.core().read(|s| {
            let mut badge = Badge::default();
            for conversation in s.conversations(None) {
                badge.mentions += conversation.badge.mentions;
                badge.unread |= conversation.badge.unread && !conversation.muted;
            }
            (sections(s, m.rail_item), s.shown_guild(), s.shows_private_channels(), badge)
        });
        let direct = RailItem::action(DIRECT, cx.t(t::DIRECT_MESSAGES), Glyph::Direct)
            .selected(private)
            .unread(private_badge.unread)
            .mentions(private_badge.mentions)
            .on_click(|e, _, cx| follow_click(Location::Friends, e, cx))
            .on_middle_click(|_, _, cx| open_in_new_tab(Location::Friends, false, cx));
        let mut rows = vec![direct.into_any_element(), rail_separator(None, cx).into_any_element()];
        for (i, section) in sections.into_iter().enumerate() {
            let Section { instance, origin, faces } = section;
            // The first section already follows the separator of the conversations.
            if let Some(name) = &origin
                && !(i == 0 && faces.is_empty())
            {
                if i == 0 {
                    rows.pop();
                }
                rows.push(rail_separator(Some(name.clone()), cx).into_any_element());
            }
            for face in faces {
                rows.push(match face {
                    Face::Guild(face) => self.guild(face, shown, origin.clone(), cx).into_any_element(),
                    Face::Folder { id, name, color, open, badge, guilds } => {
                        let place = Place::Folder(id);
                        let number = self.number(instance, place);
                        let minis = guilds.iter().map(|g| (g.name.clone(), g.icon.clone())).collect();
                        let here = guilds.iter().any(|g| shown == Some(g.key));
                        let folder = RailItem::folder(number, t::folder(cx.lang(), name), color, open, minis)
                            .selected(here && !open)
                            .unread(badge.unread && !open)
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
                        if !open {
                            folder.into_any_element()
                        } else {
                            let content: Vec<_> =
                                guilds.into_iter().map(|g| self.guild(g, shown, origin.clone(), cx)).collect();
                            rail_folder(color, cx).child(folder).children(content).into_any_element()
                        }
                    }
                });
            }
        }
        rows.push(
            RailItem::action(ADD, cx.t(t::ADD_SERVER), Glyph::Add)
                .accent(true)
                .on_click(|_, window, cx| dialogs::add_server::open(window, cx))
                .into_any_element(),
        );
        rows.push(
            RailItem::action(DISCOVER, cx.t(t::DISCOVER), Glyph::Explore)
                .accent(true)
                .on_click(|_, window, cx| crate::pages::discover::open(window, cx))
                .into_any_element(),
        );
        div()
            .id("rail")
            .role(Role::Navigation)
            .flex()
            .flex_col()
            .size_full()
            .py(px(m.gap * 1.25))
            .gap(px(m.gap))
            .overflow_y_scroll()
            .bg(color(ColorRole::SURFACE_CONTAINER_LOWEST))
            .children(rows)
    }
}
