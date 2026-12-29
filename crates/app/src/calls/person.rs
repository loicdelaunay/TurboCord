//! Someone in a call, below their channel or on its page. Each one is a view of its own: people
//! start and stop talking all the time, and only what shows them is drawn again.

use super::move_to;
use crate::{
    i18n::{Lang, Text, Translate, calls as t},
    images, menus, popups,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Key, Snowflake, State, client::voice::PersonState, state::CallStatus};
use turbocord_model::{Permissions, VoiceState};
use turbocord_ui::{
    UiExt,
    avatar::Avatar,
    channels::{Speaker, VoiceMark},
    icons::Glyph,
    media::Source,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Look {
    /// Below a channel of the sidebar, or in a list, with that much room on the left.
    Line(f32),
    Tile(Size<Pixels>),
}

/// Everything that is drawn: nothing else asks for another drawing.
#[derive(Clone, PartialEq, Default)]
struct Shown {
    name: SharedString,
    avatar: Option<Source>,
    speaking: bool,
    marks: Vec<VoiceMark>,
    note: Option<SharedString>,
    /// Not connected yet.
    away: bool,
    /// By us.
    movable: bool,
}

pub struct PersonView {
    channel: Key,
    guild: Key,
    user: Snowflake,
    look: Look,
    shown: Shown,
    #[cfg(test)]
    pub drawn: usize,
}

/// The people whom the server shows in a channel, by name.
pub fn names_of(state: &State, channel: Key) -> Vec<Snowflake> {
    let Some(guild) = state.guild_of(channel).and_then(|key| Some((key, state.guild(key)?))) else { return Vec::new() };
    let there = guild.1.voice.values().filter(|v| v.channel_id == Some(channel.id));
    sorted(state, guild.0, there.map(|v| v.user_id).collect())
}

/// The same, with those who can hear us without being shown, and ourselves on our way.
pub fn everybody(state: &State, channel: Key) -> Vec<Snowflake> {
    let mut there = names_of(state, channel);
    let call = state.call.as_ref().filter(|call| call.channel == channel);
    if let (Some(call), Some(instance)) = (call, state.instance(channel.instance)) {
        let more = call.people.keys().copied().chain([instance.me.id]);
        more.for_each(|user| {
            if !there.contains(&user) {
                there.push(user);
            }
        });
        return sorted(state, call.guild, there);
    }
    there
}

fn sorted(state: &State, guild: Key, people: Vec<Snowflake>) -> Vec<Snowflake> {
    let name = |id: Snowflake| state.user(guild.with(id)).map(|u| state.display_name(guild, u).to_lowercase());
    let mut named: Vec<_> = people.into_iter().map(|id| (name(id), id)).collect();
    named.sort();
    named.into_iter().map(|(_, id)| id).collect()
}

fn mark(glyph: Glyph, label: Text, role: ColorRole, lang: Lang) -> VoiceMark {
    VoiceMark { glyph, label: label.get(lang).into(), role }
}

/// The marks of what someone turned off, and of what a moderator did. The second ones are red.
fn silences(place: &VoiceState, lang: Lang) -> Vec<VoiceMark> {
    let (own, moderated) = (ColorRole::ON_SURFACE_VARIANT, ColorRole::ERROR);
    let microphone = match place {
        v if v.mute => Some((t::MUTED_BY_MODERATOR, moderated)),
        v if v.suppress => Some((t::MAY_NOT_SPEAK, moderated)),
        v if v.self_mute || v.self_deaf => Some((t::MUTED, own)),
        _ => None,
    };
    let sound = match place {
        v if v.deaf => Some((t::DEAFENED_BY_MODERATOR, moderated)),
        v if v.self_deaf => Some((t::DEAFENED, own)),
        _ => None,
    };
    let microphone = microphone.map(|(label, role)| mark(Glyph::MicOff, label, role, lang));
    let sound = sound.map(|(label, role)| mark(Glyph::HeadphonesOff, label, role, lang));
    microphone.into_iter().chain(sound).collect()
}

fn shown(state: &State, channel: Key, guild: Key, user: Snowflake, side: f32, lang: Lang) -> Shown {
    let Some(instance) = state.instance(channel.instance) else { return Shown::default() };
    let person = guild.with(user);
    let known = state.user(person);
    let me = instance.me.id == user;
    let mut place = state.guild(guild).and_then(|g| g.voice.get(&user)).filter(|v| v.channel_id == Some(channel.id));
    let listed = place.is_some();
    let ours = VoiceState {
        self_mute: state.saved.muted || state.saved.deafened,
        self_deaf: state.saved.deafened,
        ..place.cloned().unwrap_or_default()
    };
    let call = state.call.as_ref().filter(|call| call.channel == channel);
    if me && call.is_some() {
        // At once, before the server says it back.
        place = Some(&ours);
    }
    let mut marks = Vec::new();
    let (mut note, mut away, mut speaking) = (None, false, false);
    if let Some(call) = call {
        let connected = call.status == CallStatus::Connected;
        if me {
            (away, speaking) = (call.status == CallStatus::Joining, connected && call.speaking);
        } else {
            let there = call.people.get(&user);
            speaking = there.is_some_and(|p| p.speaking);
            match there.map(|p| p.state) {
                Some(PersonState::Unreadable) => {
                    marks.push(mark(Glyph::SyncProblem, t::UNREADABLE_DETAIL, ColorRole::ERROR, lang));
                    note = Some(t::UNREADABLE.get(lang).into());
                }
                Some(PersonState::Ready) if !listed => {
                    marks.push(mark(Glyph::Visibility, t::UNLISTED, ColorRole::ERROR, lang));
                }
                Some(PersonState::Ready) => {}
                Some(PersonState::Arriving) | None => away = connected,
            }
        }
    }
    let heard = state.settings.voice.heard(person);
    if !me && (heard.muted || heard.volume == 0.0) {
        marks.push(mark(Glyph::VolumeOff, t::MUTED_HERE, ColorRole::ON_SURFACE_VARIANT, lang));
    }
    marks.extend(place.into_iter().flat_map(|place| silences(place, lang)));
    Shown {
        name: known.map_or_else(|| t::SOMEONE.get(lang).into(), |u| state.display_name(guild, u).to_owned().into()),
        avatar: known.and_then(|u| images::member_avatar(instance, Some(guild.id), u, side)),
        speaking,
        marks,
        note,
        away,
        movable: listed && is_movable(state, channel, user),
    }
}

/// Going elsewhere by oneself asks nobody, except when it is another device that is there.
pub fn is_movable(state: &State, channel: Key, user: Snowflake) -> bool {
    let me = state.instance(channel.instance).is_some_and(|i| i.me.id == user);
    let here = state.call.as_ref().is_some_and(|call| call.channel == channel);
    (me && here) || state.permissions(channel).contains(Permissions::MOVE_MEMBERS)
}

impl PersonView {
    pub fn new(channel: Key, guild: Key, user: Snowflake, look: Look, cx: &Context<Self>) -> Self {
        let mut this = Self {
            channel,
            guild,
            user,
            look,
            shown: Shown::default(),
            #[cfg(test)]
            drawn: 0,
        };
        this.shown = this.now(cx);
        this
    }

    fn now(&self, cx: &App) -> Shown {
        // As large as it can be drawn: servers only have a few sizes.
        let side = match self.look {
            Look::Line(_) => cx.ui().metrics().avatar_list,
            Look::Tile(_) => 112.0,
        };
        cx.core().read(|s| shown(s, self.channel, self.guild, self.user, side, cx.lang()))
    }

    /// Draws again only when something it shows has changed.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.now(cx) != self.shown {
            cx.notify();
        }
    }

    pub fn set_look(&mut self, look: Look, cx: &mut Context<Self>) {
        if self.look != look {
            self.look = look;
            cx.notify();
        }
    }

    /// Drawn again as long as it stays the same size.
    pub fn cached(this: &Entity<Self>, cx: &App) -> impl IntoElement + use<> {
        let style = StyleRefinement::default().flex_none();
        let style = match this.read(cx).look {
            Look::Line(_) => style.w_full().h(px(cx.ui().metrics().channel_row)),
            Look::Tile(size) => style.w(size.width).h(size.height),
        };
        this.clone().cached(style)
    }
}

impl Render for PersonView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (channel, guild, user) = (self.channel, self.guild, self.user);
        #[cfg(test)]
        {
            self.drawn += 1;
        }
        // Again: the language may be another one.
        self.shown = self.now(cx);
        let shown = self.shown.clone();
        let person = Speaker::new("person", shown.name.clone())
            .avatar(shown.avatar.clone())
            .speaking(shown.speaking.then(|| cx.t(t::SPEAKING)))
            .marks(shown.marks)
            .note(shown.note)
            .away(shown.away)
            .on_click(move |e, window, cx| popups::profile::open(guild, user, e.position(), window, cx))
            .on_menu(move |at, window, cx| menus::user::open(guild, user, at, window, cx));
        let person = match self.look {
            Look::Line(indent) => person.indent(indent),
            Look::Tile(size) => person.tile(size),
        };
        let held = DraggedPerson {
            guild,
            user,
            from: channel.id,
            name: shown.name,
            avatar: shown.avatar,
            grip: Point::default(),
        };
        let place = div().id("place").debug_selector(move || format!("person-{user}")).size_full().child(person);
        let place = if shown.movable {
            place.on_drag(held, |held, grip, _, cx| cx.new(|_| DraggedPerson { grip, ..held.clone() }))
        } else {
            place
        };
        accept(place, channel, guild)
    }
}

/// Someone being taken to another channel.
#[derive(Clone)]
pub struct DraggedPerson {
    guild: Key,
    user: Snowflake,
    from: Snowflake,
    name: SharedString,
    avatar: Option<Source>,
    /// Where the pointer took them, from the corner of what showed them.
    grip: Point<Pixels>,
}

impl DraggedPerson {
    /// Whether they can be let go on a channel, as far as we know.
    fn fits(&self, channel: Key, guild: Key, cx: &App) -> bool {
        let connects = |s: &State| s.permissions(channel).contains(Permissions::VIEW_CHANNEL | Permissions::CONNECT);
        self.guild == guild && self.from != channel.id && cx.core().read(connects)
    }
}

impl Render for DraggedPerson {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let label = div()
            .flex()
            .items_center()
            .gap(px(m.gap))
            .h(px(m.channel_row))
            .px(px(m.gap * 1.5))
            .rounded(cx.ui().radius(m.channel_row / 2.0))
            .shadow_lg()
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
            .text_color(color(ColorRole::ON_SURFACE))
            .font_family(cx.ui().font_family())
            .type_scale(Type::Body)
            .child(Avatar::new("avatar", self.name.clone(), m.avatar_list * 0.75).image(self.avatar.clone()))
            .child(self.name.clone());
        // Under the pointer: a tile is much larger than this.
        let corner = self.grip - point(px(m.gap * 2.0), px(m.channel_row / 2.0));
        div().flex().pl(corner.x.max(px(0.0))).pt(corner.y.max(px(0.0))).child(label)
    }
}

/// Lets people be dropped on what shows a voice channel.
pub fn accept(place: Stateful<Div>, channel: Key, guild: Key) -> Stateful<Div> {
    place
        .drag_over::<DraggedPerson>(move |style, held, _, cx| {
            if held.fits(channel, guild, cx) { style.bg(tint(ColorRole::PRIMARY, 0.2)).rounded(px(8.0)) } else { style }
        })
        .on_drop(move |held: &DraggedPerson, _, cx| {
            if held.fits(channel, guild, cx) {
                move_to(guild, held.user, Some(channel.id), cx);
            }
        })
}
