//! Someone in a call, below their channel or on its page. Each one is a view of its own: people
//! start and stop talking all the time, and only what shows them is drawn again.

use super::{move_to, peek, show::Screen};
use crate::{
    flair,
    i18n::{Lang, Text, Translate, calls as t, video as video_text},
    images, menus, popups,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{
    Key, Location, Snowflake, State,
    client::voice::PersonState,
    state::{CallStatus, VideoId},
};
use turbocord_model::{Permissions, VoiceState};
use turbocord_ui::{
    UiExt,
    avatar::Avatar,
    channels::{Speaker, VoiceMark},
    flair::Flair,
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
    flair: Flair,
    speaking: bool,
    marks: Vec<VoiceMark>,
    note: Option<(SharedString, ColorRole)>,
    /// Not connected yet.
    away: bool,
    /// By us.
    movable: bool,
    /// Their camera, when it can be shown.
    camera: bool,
    /// They share their screen, and whether a click may lead to it.
    live: Option<bool>,
}

pub struct PersonView {
    channel: Key,
    /// Where they are named: the guild, or the conversation itself.
    place: Key,
    user: Snowflake,
    look: Look,
    shown: Shown,
    /// Of their camera, in a tile.
    screen: Option<Entity<Screen>>,
    #[cfg(test)]
    pub drawn: usize,
}

/// Where the people of a channel are named.
pub fn place(state: &State, channel: Key) -> Key {
    state.guild_of(channel).unwrap_or(channel)
}

/// What the page of a call is on: above the messages of a conversation, or in a pane of its own.
pub fn ground(channel: Key, place: Key) -> ColorRole {
    if place == channel { ColorRole::SURFACE_CONTAINER_LOWEST } else { ColorRole::SURFACE }
}

/// The people whom the server shows in a channel or in a private call, by name.
pub fn names_of(state: &State, channel: Key) -> Vec<Snowflake> {
    let there = state.voice_states(channel);
    sorted(state, place(state, channel), there.into_iter().map(|v| v.user_id).collect())
}

/// The same, with those who can hear us without being shown, those being called, and ourselves on
/// our way.
pub fn everybody(state: &State, channel: Key) -> Vec<Snowflake> {
    let mut there = names_of(state, channel);
    let call = state.call.as_ref().filter(|call| call.channel == channel);
    let me = state.instance(channel.instance).map(|i| i.me.id);
    let connected = call.into_iter().flat_map(|call| call.people.keys().copied().chain(me));
    // Whoever is called and is not us: the card that rings already says that.
    let called = state.private_call(channel).into_iter().flat_map(|call| &call.ringing);
    for user in connected.chain(called.copied().filter(|user| Some(*user) != me)) {
        if !there.contains(&user) {
            there.push(user);
        }
    }
    sorted(state, place(state, channel), there)
}

fn sorted(state: &State, place: Key, people: Vec<Snowflake>) -> Vec<Snowflake> {
    let name = |id: Snowflake| state.user(place.with(id)).map(|u| state.display_name(place, u).to_lowercase());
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

fn shown(state: &State, channel: Key, place: Key, user: Snowflake, (side, tile): (f32, bool), lang: Lang) -> Shown {
    let Some(instance) = state.instance(channel.instance) else { return Shown::default() };
    let person = place.with(user);
    let known = state.user(person);
    let me = instance.me.id == user;
    let mut there = state.voice_state(channel, user);
    let listed = there.is_some();
    let called = !listed && state.private_call(channel).is_some_and(|call| call.ringing.contains(&user));
    let ours = VoiceState {
        self_mute: state.saved.muted || state.saved.deafened,
        self_deaf: state.saved.deafened,
        ..there.cloned().unwrap_or_default()
    };
    let call = state.call.as_ref().filter(|call| call.channel == channel);
    if me && call.is_some() {
        // At once, before the server says it back.
        there = Some(&ours);
    }
    let mut marks = Vec::new();
    let (mut note, mut away, mut speaking) = (None, false, false);
    if let Some(call) = call {
        let connected = call.status == CallStatus::Connected;
        if me {
            (away, speaking) = (call.status == CallStatus::Joining, connected && call.speaking);
        } else {
            let known = call.people.get(&user);
            speaking = known.is_some_and(|p| p.speaking);
            match known.map(|p| p.state) {
                Some(PersonState::Unreadable) => {
                    marks.push(mark(Glyph::SyncProblem, t::UNREADABLE_DETAIL, ColorRole::ERROR, lang));
                    note = Some((t::UNREADABLE.get(lang).into(), ColorRole::ERROR));
                }
                Some(PersonState::Ready) if !listed => {
                    marks.push(mark(Glyph::Visibility, t::UNLISTED, ColorRole::ERROR, lang));
                }
                Some(PersonState::Ready) => {}
                Some(PersonState::Arriving) | None => away = connected,
            }
        }
    }
    if called {
        (away, note) = (true, Some((t::RINGING.get(lang).into(), ColorRole::ON_SURFACE_VARIANT)));
    }
    let heard = state.settings.voice.heard(person);
    if !me && (heard.muted || heard.volume == 0.0) {
        marks.push(mark(Glyph::VolumeOff, t::MUTED_HERE, ColorRole::ON_SURFACE_VARIANT, lang));
    }
    marks.extend(there.into_iter().flat_map(|there| silences(there, lang)));
    let videos = &state.videos;
    let video = VideoId { person: channel.with(user), screen: false };
    // What we are not in cannot be shown, but it is said all the same.
    let camera = call.is_some()
        && !videos.failed.contains_key(&video)
        && if me {
            videos.camera.as_ref().is_some_and(|sent| !sent.formats.is_empty())
        } else {
            videos.cameras.contains_key(&video.person)
        };
    if !camera && there.is_some_and(|there| there.self_video) || camera && !tile {
        marks.push(mark(Glyph::Camcorder, video_text::HAS_CAMERA, ColorRole::ON_SURFACE_VARIANT, lang));
    }
    if let Some(error) = videos.failed.get(&video).filter(|_| call.is_some()) {
        note = note.or(Some((super::video::failure(error, lang).into(), ColorRole::ERROR)));
    }
    let shares = if me && call.is_some() { videos.screen.is_some() } else { there.is_some_and(|v| v.self_stream) };
    let watches = || !me && call.is_some() && !videos.watched.contains_key(&video.person);
    Shown {
        name: known.map_or_else(|| t::SOMEONE.get(lang).into(), |u| state.display_name(place, u).to_owned().into()),
        avatar: known.and_then(|u| images::member_avatar(instance, state.guild_of(channel).map(|g| g.id), u, side)),
        flair: known.map(|u| flair::of(state, place, u, side, flair::Place::List, lang)).unwrap_or_default(),
        speaking,
        marks,
        note,
        away,
        movable: listed && is_movable(state, channel, user),
        camera,
        live: shares.then(watches),
    }
}

/// Going elsewhere by oneself asks nobody, except when it is another device that is there.
pub fn is_movable(state: &State, channel: Key, user: Snowflake) -> bool {
    // There is no other channel in a conversation.
    if state.guild_of(channel).is_none() {
        return false;
    }
    let me = state.instance(channel.instance).is_some_and(|i| i.me.id == user);
    let here = state.call.as_ref().is_some_and(|call| call.channel == channel);
    (me && here) || state.permissions(channel).contains(Permissions::MOVE_MEMBERS)
}

impl PersonView {
    pub fn new(channel: Key, place: Key, user: Snowflake, look: Look, cx: &Context<Self>) -> Self {
        let mut this = Self {
            channel,
            place,
            user,
            look,
            shown: Shown::default(),
            screen: None,
            #[cfg(test)]
            drawn: 0,
        };
        this.shown = this.now(cx);
        this
    }

    fn now(&self, cx: &App) -> Shown {
        // As large as it can be drawn: servers only have a few sizes.
        let look = match self.look {
            Look::Line(_) => (cx.ui().metrics().avatar_list, false),
            Look::Tile(_) => (112.0, true),
        };
        let mut shown = cx.core().read(|s| shown(s, self.channel, self.place, self.user, look, cx.lang()));
        if crate::notes::is_noted(self.channel, self.user, cx) {
            shown.marks.insert(0, mark(Glyph::Note, crate::i18n::notes::NOTED, ColorRole::PRIMARY, cx.lang()));
        }
        shown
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
        let (channel, place, user) = (self.channel, self.place, self.user);
        #[cfg(test)]
        {
            self.drawn += 1;
        }
        // Again: the language may be another one.
        self.shown = self.now(cx);
        let shown = self.shown.clone();
        // Received for as long as it is drawn.
        let seen = shown.camera && matches!(self.look, Look::Tile(_));
        if seen != self.screen.is_some() {
            let video = VideoId { person: channel.with(user), screen: false };
            self.screen = seen.then(|| cx.new(|cx| Screen::new(video, true, cx)));
        }
        let picture = self.screen.clone().filter(|screen| screen.read(cx).is_there(cx));
        let waiting = self.screen.clone().filter(|_| picture.is_none());
        let person = Speaker::new("person", shown.name.clone())
            .picture(picture, ground(channel, place))
            .avatar(shown.avatar.clone())
            .flair(shown.flair)
            .speaking(shown.speaking.then(|| cx.t(t::SPEAKING)))
            .marks(shown.marks)
            .note(shown.note)
            .away(shown.away)
            .on_click(move |e, window, cx| popups::profile::open(place, user, e.position(), window, cx))
            .on_menu(move |at, window, cx| menus::user::open(place, user, at, window, cx));
        let person = match shown.live {
            Some(true) => person.live(
                cx.t(video_text::LIVE),
                cx.t(video_text::LIVE_WATCH),
                Some(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    super::video::watch(channel.with(user), cx);
                    cx.core().reveal(Location::Channel(channel));
                }),
            ),
            Some(false) => person.live(
                cx.t(video_text::LIVE),
                cx.t(video_text::LIVE_DETAIL),
                None::<fn(&ClickEvent, &mut Window, &mut App)>,
            ),
            None => person,
        };
        let person = match self.look {
            Look::Line(indent) => person.indent(indent),
            Look::Tile(size) => person.tile(size),
        };
        let held = DraggedPerson {
            guild: place,
            user,
            from: channel.id,
            name: shown.name.clone(),
            avatar: shown.avatar.clone(),
            grip: Point::default(),
        };
        let whole = div().id("place").debug_selector(move || format!("person-{user}")).size_full().child(person);
        let whole = match shown.live {
            Some(_) => whole.hoverable_tooltip(peek::bubble(channel, user, shown.name, shown.avatar)),
            None => whole,
        };
        // The first picture has to be asked for, by a place that is painted.
        let whole =
            whole.relative().children(waiting.map(|screen| div().absolute().inset_0().opacity(0.0).child(screen)));
        let whole = if shown.movable {
            whole.on_drag(held, |held, grip, _, cx| cx.new(|_| DraggedPerson { grip, ..held.clone() }))
        } else {
            whole
        };
        accept(whole, channel, place)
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
