//! What a stage has besides its speakers, who are on its page like the people of any voice channel: the
//! topic, the audience, the hands raised, and what moderators do about them.

use crate::{
    dialogs::form::Form,
    i18n::{Lang, Translate, calls as c, common, live as t},
    images, menus,
    overlay::{self, Confirm},
    popups,
    shared::{AppExt, act},
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{
    Key, Snowflake,
    state::{MAX_STAGE_TOPIC, Part, Stage},
};
use turbocord_ui::{
    UiExt,
    avatar::Avatar,
    base::{IconBtn, Tone, tip},
    channels::live_tag,
    controls::{Emphasis, button},
    icons::{Glyph, icon},
    media::Source,
    overlay::MenuEntry,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

/// How many people of the audience are shown. Thousands can listen.
const SHOWN: usize = 60;

fn topic_form(channel: Key, topic: &str, live: bool, cx: &App) -> Form {
    let lang = cx.lang();
    let (title, action) = if live { (t::EDIT_STAGE, common::SAVE) } else { (t::START_STAGE, t::START_STAGE) };
    let form = Form::new(cx.t(title), cx.t(action)).account(channel.instance);
    let form = if live { form } else { form.text(cx.t(t::START_STAGE_DETAIL)) };
    form.field(cx.t(t::TOPIC), topic).check(move |values| {
        let long = values.iter().any(|text| text.chars().count() > MAX_STAGE_TOPIC);
        long.then(|| t::too_long(lang, MAX_STAGE_TOPIC).into())
    })
}

/// Opens the stage, or changes what it is about.
pub fn edit(channel: Key, window: &mut Window, cx: &mut App) {
    let topic = cx.core().read(|s| s.stage(channel)).and_then(|stage| stage.topic);
    let form = topic_form(channel, topic.as_deref().unwrap_or_default(), topic.is_some(), cx);
    form.open(window, cx, move |values, core| async move {
        let topic = values.into_iter().next().unwrap_or_default();
        core.set_stage_topic(channel, topic).await.map(drop)
    });
}

pub fn end(channel: Key, window: &mut Window, cx: &mut App) {
    let question =
        Confirm { title: cx.t(t::END_STAGE), text: cx.t(t::END_STAGE_TEXT), action: cx.t(t::END_STAGE), danger: true };
    overlay::confirm(question, window, cx, move |_, cx| {
        act(cx, |core| async move { core.end_stage(channel).await });
    });
}

/// What moderators may do about the stage itself.
pub fn entries(channel: Key, cx: &App) -> Vec<MenuEntry> {
    let Some(stage) = cx.core().read(|s| s.stage(channel)).filter(|stage| stage.moderator) else { return Vec::new() };
    let live = stage.topic.is_some();
    let label = if live { t::EDIT_STAGE } else { t::START_STAGE };
    let edit = MenuEntry::new(cx.t(label), move |window, cx| edit(channel, window, cx)).icon(Glyph::Stage);
    let end = live.then(|| {
        MenuEntry::new(cx.t(t::END_STAGE), move |window, cx| end(channel, window, cx)).icon(Glyph::Stop).danger()
    });
    std::iter::once(edit).chain(end).collect()
}

/// What moderators may do about someone there.
pub fn person_entries(channel: Key, user: Snowflake, cx: &App) -> Vec<MenuEntry> {
    let part = cx.core().read(|s| {
        let moderator = s.stage(channel)?.moderator;
        s.voice_state(channel, user).filter(|_| moderator).map(Part::of)
    });
    let me = cx.core().read(|s| s.instance(channel.instance).is_some_and(|i| i.me.id == user));
    let Some(part) = part.filter(|_| !me) else { return Vec::new() };
    let to = |label, glyph, speak: bool| {
        MenuEntry::new(cx.t(label), move |_, cx| {
            act(cx, |core| async move { core.let_speak(channel, user, speak).await });
        })
        .icon(glyph)
    };
    vec![match part {
        Part::Speaker | Part::Invited => to(t::SEND_TO_AUDIENCE, Glyph::Members, false),
        Part::Asking => to(t::LET_SPEAK, Glyph::Mic, true),
        Part::Audience => to(t::INVITE_TO_SPEAK, Glyph::Mic, true),
    }]
}

/// Raises our hand, lowers it, or goes on stage for who needs nobody.
fn ask(channel: Key, raised: bool, cx: &mut App) {
    act(cx, |core| async move { core.raise_hand(channel, raised).await });
}

pub fn speak(channel: Key, speak: bool, cx: &mut App) {
    act(cx, |core| async move { core.speak_on_stage(channel, speak).await });
}

/// The topic, whether it is live, and the buttons of moderators.
pub fn head(channel: Key, stage: &Stage, cx: &App) -> AnyElement {
    let m = cx.ui().metrics();
    let (title, detail) = match &stage.topic {
        Some(topic) => (topic.clone().into(), None),
        None => (cx.t(t::NOT_LIVE), Some(cx.t(t::NOT_LIVE_DETAIL))),
    };
    let words =
        div().flex().flex_col().flex_1().min_w(px(160.0)).child(div().type_scale(Type::Title).child(title)).children(
            detail.map(|detail| {
                div().type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(detail)
            }),
        );
    let actions = stage.moderator.then(|| {
        let live = stage.topic.is_some();
        let (label, emphasis) = if live { (t::EDIT_STAGE, Emphasis::Text) } else { (t::START_STAGE, Emphasis::Filled) };
        let edit =
            button("edit-stage", cx.t(label), emphasis, cx).on_click(move |_, window, cx| edit(channel, window, cx));
        let end = live.then(|| {
            button("end-stage", cx.t(t::END_STAGE), Emphasis::Text, cx)
                .on_click(move |_, window, cx| end(channel, window, cx))
        });
        div().flex().flex_wrap().gap(px(m.gap * 0.5)).child(edit).children(end)
    });
    div()
        .id("stage")
        .debug_selector(|| "stage-head".into())
        .flex()
        .flex_none()
        .flex_wrap()
        .w_full()
        .items_center()
        .gap(px(m.gap))
        .px(px(m.padding))
        .py(px(m.gap))
        .children(stage.topic.as_ref().map(|_| live_tag(cx.t(t::LIVE))))
        .child(words)
        .children(actions)
        .into_any_element()
}

struct Person {
    user: Snowflake,
    name: SharedString,
    avatar: Option<Source>,
    invited: bool,
}

fn people(channel: Key, users: &[Snowflake], side: f32, lang: Lang, cx: &App) -> Vec<Person> {
    cx.core().read(|s| {
        let Some(instance) = s.instance(channel.instance) else { return Vec::new() };
        let guild = s.guild_of(channel);
        let person = |user: &Snowflake| {
            let known = s.user(channel.with(*user));
            Person {
                user: *user,
                name: known
                    .map_or_else(|| c::SOMEONE.get(lang).into(), |u| s.display_name(channel, u).to_owned().into()),
                avatar: known.and_then(|u| images::member_avatar(instance, guild.map(|g| g.id), u, side)),
                invited: s.voice_state(channel, *user).is_some_and(|v| Part::of(v) == Part::Invited),
            }
        };
        users.iter().map(person).collect()
    })
}

/// Someone who listens: a click shows who they are.
fn chip(channel: Key, person: Person, side: f32, more: Option<AnyElement>, cx: &App) -> AnyElement {
    let m = cx.ui().metrics();
    let (user, place) = (person.user, cx.core().read(|s| s.guild_of(channel)).unwrap_or(channel));
    let invited = person.invited.then(|| {
        div()
            .id("invited")
            .text_color(color(ColorRole::PRIMARY))
            .tooltip(tip(cx.t(t::WAS_INVITED)))
            .child(icon(Glyph::Mic, px(m.icon_small)))
    });
    div()
        .id(("listener", user.0))
        .debug_selector(move || format!("listener-{user}"))
        .role(Role::Button)
        .aria_label(person.name.clone())
        .tab_index(0)
        .flex()
        .items_center()
        .max_w(px(220.0))
        .gap(px(m.gap * 0.75))
        .pl(px(3.0))
        .pr(px(m.gap))
        .py(px(3.0))
        .rounded_full()
        .bg(color(ColorRole::SURFACE_CONTAINER))
        .hover(|s| s.bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST)))
        .focus_visible(|s| s.shadow(turbocord_ui::base::focus_ring()))
        .cursor_pointer()
        .child(Avatar::new("avatar", person.name.clone(), side).image(person.avatar).on(ColorRole::SURFACE_CONTAINER))
        .child(div().min_w_0().truncate().type_scale(Type::Small).child(person.name))
        .children(invited)
        .children(more)
        .on_click(move |e, window, cx| popups::profile::open(place, user, e.position(), window, cx))
        .on_mouse_down(MouseButton::Right, move |e, window, cx| {
            cx.stop_propagation();
            menus::user::open(place, user, e.position, window, cx);
        })
        .into_any_element()
}

fn title(text: String) -> Div {
    div().type_scale(Type::Label).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(text)
}

/// Who asks to speak, then who listens, below the speakers.
pub fn audience(channel: Key, stage: &Stage, cx: &App) -> Option<AnyElement> {
    let m = *cx.ui().metrics();
    let lang = cx.lang();
    if stage.asking.is_empty() && stage.audience.is_empty() {
        return None;
    }
    let side = (m.avatar_list * 0.8).round();
    let list = || div().flex().flex_wrap().gap(px(m.gap * 0.75));
    let asking = (!stage.asking.is_empty()).then(|| {
        let first = &stage.asking[..stage.asking.len().min(SHOWN)];
        let chips = people(channel, first, side, lang, cx).into_iter().map(|person| {
            let user = person.user;
            let hand = || icon(Glyph::RaiseHand, px(m.icon_small)).text_color(color(ColorRole::TERTIARY));
            let more = if stage.moderator {
                IconBtn::new("let-speak", Glyph::Mic, cx.t(t::LET_SPEAK))
                    .size(side)
                    .icon_size(m.icon_small)
                    .tone(Tone::Tonal)
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        act(cx, |core| async move { core.let_speak(channel, user, true).await });
                    })
                    .into_any_element()
            } else {
                hand().into_any_element()
            };
            chip(channel, person, side, Some(more), cx)
        });
        let chips: Vec<_> = chips.collect();
        div()
            .flex()
            .flex_col()
            .gap(px(m.gap * 0.5))
            .child(title(t::asking(lang, stage.asking.len())))
            .child(list().children(chips))
    });
    let listening = (!stage.audience.is_empty()).then(|| {
        let first = &stage.audience[..stage.audience.len().min(SHOWN)];
        let chips = people(channel, first, side, lang, cx).into_iter().map(|p| chip(channel, p, side, None, cx));
        let chips: Vec<_> = chips.collect();
        let left = stage.audience.len() - first.len();
        let left = (left > 0).then(|| title(t::and_more(lang, left)).self_center());
        div()
            .flex()
            .flex_col()
            .gap(px(m.gap * 0.5))
            .child(title(t::audience(lang, stage.audience.len())))
            .child(list().children(chips).children(left))
    });
    let all = div()
        .id("audience")
        .debug_selector(|| "audience".into())
        .flex()
        .flex_col()
        .flex_none()
        .w_full()
        .max_h(relative(0.36))
        .overflow_y_scroll()
        .gap(px(m.gap))
        .px(px(m.padding))
        .py(px(m.gap))
        .border_t_1()
        .border_color(color(ColorRole::OUTLINE_VARIANT))
        .children(asking)
        .children(listening);
    Some(all.into_any_element())
}

/// What our own place means, above the buttons: nobody must wonder whether they are heard.
pub fn own_place(channel: Key, stage: &Stage, cx: &App) -> Option<AnyElement> {
    let m = cx.ui().metrics();
    let (glyph, text) = match stage.part? {
        Part::Speaker => return None,
        Part::Invited => (Glyph::Mic, t::INVITED),
        Part::Asking => (Glyph::RaiseHand, t::HAND_RAISED),
        Part::Audience => (Glyph::Headphones, t::LISTENING),
    };
    let invited = stage.part == Some(Part::Invited);
    let answers = invited.then(|| {
        div()
            .flex()
            .gap(px(m.gap * 0.5))
            .child(
                button("accept", cx.t(t::ACCEPT), Emphasis::Filled, cx)
                    .on_click(move |_, _, cx| speak(channel, true, cx)),
            )
            .child(
                button("refuse", cx.t(t::REFUSE), Emphasis::Text, cx)
                    .on_click(move |_, _, cx| speak(channel, false, cx)),
            )
    });
    let (ground, ink) = if invited {
        (tint(ColorRole::PRIMARY, 0.14), ColorRole::ON_SURFACE)
    } else {
        (gpui_kit::transparent_black(), ColorRole::ON_SURFACE_VARIANT)
    };
    let line = div()
        .id("own-place")
        .debug_selector(|| "own-place".into())
        .role(Role::Status)
        .flex()
        .flex_wrap()
        .justify_center()
        .items_center()
        .gap(px(m.gap * 0.75))
        .px(px(m.gap * 1.25))
        .py(px(m.gap * 0.5))
        .rounded(cx.ui().radius(12.0))
        .bg(ground)
        .text_color(color(ink))
        .type_scale(Type::Label)
        .child(icon(glyph, px(m.icon_small)))
        .child(div().child(cx.t(text)))
        .children(answers);
    Some(line.into_any_element())
}

/// The button that stands for the microphone of who does not speak.
pub fn hand(channel: Key, stage: &Stage, side: f32, cx: &App) -> Option<IconBtn> {
    let round = |id, glyph, label, on: bool| {
        IconBtn::new(id, glyph, cx.t(label)).size(side).tone(if on { Tone::Go } else { Tone::Tonal }).toggle(on)
    };
    match stage.part? {
        Part::Speaker => Some(
            round("to-audience", Glyph::Members, t::BACK_TO_AUDIENCE, false)
                .on_click(move |_, _, cx| speak(channel, false, cx)),
        ),
        // Two buttons above it already answer.
        Part::Invited => None,
        _ if stage.moderator => Some(
            round("on-stage", Glyph::Stage, t::BECOME_SPEAKER, false)
                .on_click(move |_, _, cx| speak(channel, true, cx)),
        ),
        Part::Asking => {
            Some(round("hand", Glyph::RaiseHand, t::LOWER_HAND, true).on_click(move |_, _, cx| ask(channel, false, cx)))
        }
        Part::Audience if stage.may_ask => {
            Some(round("hand", Glyph::RaiseHand, t::RAISE_HAND, false).on_click(move |_, _, cx| ask(channel, true, cx)))
        }
        Part::Audience => None,
    }
}
