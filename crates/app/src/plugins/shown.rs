//! What plugins add to the window.

use super::{Changed, host};
use crate::{
    format,
    i18n::{Lang, Translate},
    images,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::Key;
use turbocord_plugin_host::{Color, Label, Target};
use turbocord_ui::{
    UiExt,
    channels::Typist,
    ornament::Ornament,
    theme::{ColorRole, Type, TypeExt, color},
};

/// Draws a view again when what plugins add to one of its parts changed.
pub fn follow<T: 'static>(cx: &mut Context<T>, mine: impl Fn(&T, &Target) -> bool + 'static) -> Subscription {
    let hub = cx.hub();
    cx.subscribe(&hub, move |this, _, changed: &Changed, cx| {
        if let Changed::Shown(targets) = changed
            && targets.iter().any(|t| mine(this, t))
        {
            cx.notify();
        }
    })
}

const fn ink(color: Color) -> ColorRole {
    match color {
        Color::Neutral => ColorRole::ON_SURFACE_VARIANT,
        Color::Primary => ColorRole::PRIMARY,
        Color::Secondary => ColorRole::SECONDARY,
        Color::Tertiary => ColorRole::TERTIARY,
        Color::Error => ColorRole::ERROR,
    }
}

/// The time is written like everywhere else.
fn text(label: &Label, lang: Lang) -> SharedString {
    match label.time {
        Some(at) => format!("{} {}", label.text, format::clock(lang, &format::local(at))).into(),
        None => label.text.clone().into(),
    }
}

/// Next to a channel, a guild, a person or the message field.
pub fn ornaments(target: Target, cx: &App) -> Vec<Ornament> {
    let Some(host) = host(cx) else { return Vec::new() };
    let found = host.decorations(target);
    if found.is_empty() {
        return Vec::new();
    }
    let lang = cx.lang();
    let guild = |key| cx.core().read(|s| s.guild_of(key).or_else(|| s.guild(key).map(|_| key)));
    let guild = match target {
        Target::Guild(key) => Some(key),
        Target::Channel(key) | Target::Composer(key) | Target::Member(key) | Target::Message(key) => guild(key),
    };
    let one = |decoration: &turbocord_plugin_host::Decoration| {
        let people = cx.core().read(|s| {
            let person = |key: &Key| {
                let user = s.user(*key)?;
                let avatar = images::member_avatar(s.instance(key.instance)?, guild.map(|g| g.id), user, 24.0);
                Some(Typist { name: s.display_name(guild.unwrap_or(*key), user).to_owned().into(), avatar })
            };
            decoration.avatars.iter().filter_map(person).collect()
        });
        Ornament {
            people,
            badge: decoration.badge.as_ref().map(|b| text(b, lang)),
            tooltip: decoration.tooltip.clone().map(SharedString::from),
            ink: ink(decoration.color),
        }
    };
    found.iter().map(|d| one(d)).collect()
}

/// What plugins say about a message: a word on it, and lines below.
pub struct Note {
    pub badge: Option<SharedString>,
    pub lines: Vec<AnyElement>,
}

/// A text of the past, and until when it was there.
pub fn former(text: &str, until: Option<u64>, lang: Lang) -> AnyElement {
    let rule = div().flex_none().w(px(2.0)).rounded_full().bg(color(ColorRole::OUTLINE_VARIANT));
    let former = div().min_w_0().type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT));
    let time = until.map(|at| format!(" ({})", format::clock(lang, &format::local(at)))).unwrap_or_default();
    div().flex().gap(px(6.0)).child(rule).child(former.child(format!("{text}{time}"))).into_any_element()
}

/// `deleted`: the badge goes with what is already said about the deletion.
pub fn note(message: Key, deleted: bool, cx: &App) -> Option<Note> {
    let found = host(cx)?.decorations(Target::Message(message));
    if found.is_empty() {
        return None;
    }
    let lang = cx.lang();
    let line = |text: SharedString, role: ColorRole| {
        div().type_scale(Type::Small).text_color(color(role)).child(text).into_any_element()
    };
    let mut note = Note { badge: None, lines: Vec::new() };
    for decoration in &found {
        // Former texts are about the past, whatever the colour of the message.
        let lines = decoration.lines.iter().map(|l| former(&l.text, l.time, lang));
        note.lines.extend(lines);
        match &decoration.badge {
            Some(badge) if deleted && note.badge.is_none() => note.badge = Some(text(badge, lang)),
            Some(badge) => note.lines.push(line(text(badge, lang), ink(decoration.color))),
            None => {}
        }
    }
    Some(note)
}

/// Under the message field, when a plugin has something to say there.
pub fn under_composer(channel: Key, cx: &App) -> Option<AnyElement> {
    let ornaments = ornaments(Target::Composer(channel), cx);
    if ornaments.is_empty() {
        return None;
    }
    let m = cx.ui().metrics();
    let drawn = ornaments.iter().enumerate().map(|(i, o)| {
        let drawn = o.render(("ornament", i), m.icon_small.max(12.0), ColorRole::SURFACE, cx);
        div().flex().items_center().gap(px(m.gap * 0.5)).child(drawn).children(o.tooltip.clone())
    });
    let line = div().flex().flex_none().flex_wrap().items_center().gap(px(m.gap)).px(px(m.padding)).pb(px(m.gap * 0.5));
    let line = line.type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT));
    Some(line.children(drawn.collect::<Vec<_>>()).into_any_element())
}
