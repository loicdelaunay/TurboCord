//! Several roles or channels chosen in a page, each with a button to take it away, and one to add
//! more. Also texts of one thing per line.

use super::{
    choose::{self, Choice, Look},
    guild::is_editable_role,
};
use crate::{
    i18n::{Lang, Text, Translate, admin as t, manage as mt},
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use std::rc::Rc;
use turbocord_core::{Key, Snowflake};
use turbocord_model::ChannelKind;
use turbocord_ui::{
    UiExt,
    base::IconBtn,
    controls::{Emphasis, button},
    icons::{Glyph, icon},
    theme::{ColorRole, Type, TypeExt, color, readable},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    Roles,
    /// Only those that we may give to someone.
    RolesToGive,
    Channels,
}

/// Receives the whole new list.
pub type Changed = Rc<dyn Fn(Vec<Snowflake>, &mut Window, &mut App)>;

/// A chosen thing, as it is named now. One that is gone keeps its number.
fn named(guild: Key, what: What, id: Snowflake, cx: &App) -> Choice {
    let gone = || Choice::new(id.0, id.to_string(), Look::Plain);
    match what {
        What::Roles | What::RolesToGive => {
            let role = cx.core().read(|s| s.guild(guild).and_then(|g| g.role(id)).cloned());
            role.map_or_else(gone, |r| Choice::new(id.0, r.name, Look::Dot(r.color)))
        }
        What::Channels => cx.core().read(|s| {
            let Some(channel) = s.channel(guild.with(id)) else { return gone() };
            let glyph = match channel.kind {
                ChannelKind::Category => Glyph::Folder,
                kind => crate::shell::channel_icon(kind).glyph(),
            };
            Choice::new(id.0, s.channel_name(guild.with(id)), Look::Glyph(glyph))
        }),
    }
}

/// What can be added.
fn choices(guild: Key, what: What, cx: &App) -> Vec<Choice> {
    match what {
        What::Roles => choose::roles(guild, |r| r.id != guild.id, cx),
        // Those of applications belong to them.
        What::RolesToGive => {
            choose::roles(guild, |r| r.id != guild.id && !r.managed && is_editable_role(guild, r, cx), cx)
        }
        What::Channels => choose::channels(guild, |k| k != ChannelKind::Category, cx),
    }
}

fn chip(choice: &Choice, remove: Option<IconBtn>, cx: &App) -> Div {
    let muted = color(ColorRole::ON_SURFACE_VARIANT);
    let leading = match &choice.look {
        Look::Dot(rgb) => {
            let ink = if *rgb == 0 { Hsla::from(muted) } else { readable(*rgb) };
            Some(div().flex_none().size(px(10.0)).rounded_full().bg(ink).into_any_element())
        }
        Look::Glyph(glyph) => Some(icon(*glyph, px(16.0)).text_color(muted).into_any_element()),
        _ => None,
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .max_w(px(220.0))
        .min_h(px(30.0))
        .gap(px(6.0))
        .pl(px(10.0))
        .pr(px(if remove.is_some() { 3.0 } else { 10.0 }))
        .rounded(cx.ui().radius(8.0))
        .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
        .type_scale(Type::Small)
        .children(leading)
        .child(div().min_w_0().truncate().child(choice.label.clone()))
        .children(remove)
}

/// `None` as `changed` only shows them.
pub fn picks(
    id: &'static str,
    guild: Key,
    what: What,
    chosen: &[Snowflake],
    max: usize,
    changed: Option<Changed>,
    cx: &App,
) -> Div {
    let m = *cx.ui().metrics();
    let chips: Vec<_> = chosen
        .iter()
        .map(|one| {
            let (one, rest) = (*one, chosen.to_vec());
            let remove = changed.clone().map(|changed| {
                IconBtn::new((id, one.0), Glyph::Close, cx.t(mt::REMOVE)).size(24.0).icon_size(16.0).on_click(
                    move |_, window, cx| {
                        changed(rest.iter().copied().filter(|id| *id != one).collect(), window, cx);
                    },
                )
            });
            chip(&named(guild, what, one, cx), remove, cx)
        })
        .collect();
    let add = changed.filter(|_| chosen.len() < max).map(|changed| {
        let label = if what == What::Channels { t::ADD_CHANNEL } else { t::ADD_ROLE };
        let chosen = chosen.to_vec();
        button((id, usize::MAX), cx.t(label), Emphasis::Tonal, cx).on_click(move |e, window, cx| {
            let (known, changed, before) = (chosen.clone(), changed.clone(), chosen.clone());
            let list = move |cx: &App| {
                let mut all = choices(guild, what, cx);
                all.retain(|c| !known.contains(&Snowflake(c.id)));
                all
            };
            choose::open(e.position(), list, window, cx, move |id, window, cx| {
                let mut all = before.clone();
                all.push(Snowflake(id));
                changed(all, window, cx);
            });
        })
    });
    div().flex().flex_wrap().items_center().w_full().gap(px(m.gap)).children(chips).children(add)
}

// ---- Lines --------------------------------------------------------------------

/// One thing per line, without what is empty or there twice.
pub fn lines(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if !found.iter().any(|known| known == line) {
            found.push(line.to_owned());
        }
    }
    found
}

/// What is wrong with a list, if anything.
pub fn wrong(lines: &[String], max: usize, length: usize, lang: Lang) -> Option<SharedString> {
    if lines.len() > max {
        return Some(t::too_many_lines(lang, max).into());
    }
    lines.iter().any(|l| l.chars().count() > length).then(|| t::too_long_line(lang, length).into())
}

/// A title above a field or a list.
pub fn title(text: Text, cx: &App) -> Div {
    div().type_scale(Type::Label).text_color(color(ColorRole::PRIMARY)).child(cx.t(text))
}

/// A sentence in red, for what keeps a page from being saved.
pub fn problem(text: impl Into<SharedString>) -> Div {
    div().type_scale(Type::Small).text_color(color(ColorRole::ERROR)).child(text.into())
}

/// The line that goes back to the list a page comes from.
pub fn back(text: Text, cx: &App, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Div {
    let m = cx.ui().metrics();
    let line = div()
        .id("back")
        .role(Role::Button)
        .aria_label(cx.t(text))
        .tab_index(0)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.0))
        .cursor_pointer()
        .text_color(color(ColorRole::PRIMARY))
        .type_scale(Type::Label)
        .child(icon(Glyph::ArrowBack, px(m.icon_small)))
        .child(cx.t(text))
        .on_click(on_click);
    div().flex().child(line)
}

#[cfg(test)]
mod tests {
    use super::{lines, wrong};
    use crate::i18n::Lang;

    #[test]
    fn one_thing_per_line() {
        assert_eq!(lines(" cat*\n\n*dog \r\ncat*\ni like c++, a lot"), ["cat*", "*dog", "i like c++, a lot"]);
        assert!(lines(" \n ").is_empty());
    }

    #[test]
    fn lists_have_limits() {
        let words = lines("a\nbb\nccc");
        assert_eq!(wrong(&words, 3, 3, Lang::English), None);
        assert_eq!(wrong(&words, 2, 3, Lang::English).unwrap(), "No more than 2 lines.");
        assert_eq!(wrong(&lines("éé"), 9, 2, Lang::English), None, "characters, not bytes");
        assert!(wrong(&words, 3, 2, Lang::French).is_some());
    }
}
