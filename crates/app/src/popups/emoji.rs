//! The emoji picker, to react or to write.

use crate::{
    i18n::{Lang, Translate, media as t},
    images, interface, overlay,
    shared::{AppExt, act},
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{
    Key, Snowflake, State,
    state::{GuildState, Locked, RailItem},
};
use turbocord_model::Emoji;
use turbocord_ui::picker::{
    CustomEmoji, EmojiChoice, EmojiPicker, EmojiPickerEvent, EmojiSection, PickerFrame, emoji_picker_size,
};

/// Why an emoji or a sticker cannot be used here.
pub fn reason(locked: Locked, lang: Lang) -> SharedString {
    let text = match locked {
        Locked::Unavailable => t::LOCKED_UNAVAILABLE,
        Locked::Role => t::LOCKED_ROLE,
        Locked::Nitro => t::LOCKED_NITRO,
        Locked::Permission => t::LOCKED_PERMISSION,
    };
    text.get(lang).into()
}

/// The guilds of an account as the bar has them, the one on screen first.
pub fn guilds(state: &State, channel: Key) -> Vec<&GuildState> {
    let Some(instance) = state.instance(channel.instance) else { return Vec::new() };
    let here = state.guild_of(channel).map(|g| g.id);
    let mut order = Vec::new();
    for item in state.rail().into_iter().filter(|view| view.instance == channel.instance).flat_map(|view| view.items) {
        match item {
            RailItem::Guild { key, .. } => order.push(key.id),
            RailItem::Folder { guilds, .. } => {
                order.extend(guilds.iter().filter_map(|g| match g {
                    RailItem::Guild { key, .. } => Some(key.id),
                    RailItem::Folder { .. } => None,
                }));
            }
        }
    }
    let place = |id| order.iter().position(|known| *known == id).unwrap_or(usize::MAX);
    let mut guilds: Vec<_> = instance.guilds.values().collect();
    guilds.sort_by_cached_key(|g| (Some(g.info.id) != here, place(g.info.id), g.info.name.to_lowercase()));
    guilds
}

/// Emoji of the guild on screen first, then of the others of the same account.
/// The names belong to a server: they mean nothing on another one.
fn sections(state: &State, channel: Key, lang: Lang) -> Vec<EmojiSection> {
    let Some((instance, rules)) = state.instance(channel.instance).zip(state.expression_rules(channel)) else {
        return Vec::new();
    };
    let hide = state.settings.features.hide_locked_emojis;
    let section = |g: &GuildState| EmojiSection {
        title: g.info.name.clone().into(),
        icon: images::guild_icon(instance, &g.info, 24.0),
        emoji: g
            .info
            .emojis
            .iter()
            .filter_map(|e| {
                let id = e.id?;
                let locked = rules.emoji(g, e);
                if hide && locked.is_some() {
                    return None;
                }
                Some(CustomEmoji {
                    id: id.0,
                    name: e.name.clone().unwrap_or_default().into(),
                    image: images::emoji(state, channel.instance, id, e.animated, 32.0),
                    locked: locked.map(|l| reason(l, lang)),
                })
            })
            .collect(),
    };
    guilds(state, channel).into_iter().filter(|g| !g.info.emojis.is_empty()).map(section).collect()
}

/// Custom emoji are remembered by their identifier, the others by themselves.
fn remembered(choice: &EmojiChoice) -> String {
    match choice {
        EmojiChoice::Unicode(emoji) => emoji.to_string(),
        EmojiChoice::Custom(custom) => custom.id.to_string(),
    }
}

fn recent(state: &State, sections: &[EmojiSection]) -> Vec<EmojiChoice> {
    let find = |id: u64| sections.iter().flat_map(|s| &s.emoji).find(|e| e.id == id).cloned();
    let recent = state.saved.recent_emojis.iter();
    recent
        .filter_map(|known| match known.parse::<u64>() {
            Ok(id) => find(id).map(EmojiChoice::Custom),
            Err(_) => Some(EmojiChoice::Unicode(known.clone().into())),
        })
        .collect()
}

/// The picker itself, to put in a pop-up. With `custom`, it also has the emoji of
/// the guilds.
pub fn picker(channel: Key, custom: bool, window: &mut Window, cx: &mut App) -> Entity<EmojiPicker> {
    let lang = cx.lang();
    let (sections, recent) = cx.core().read(|s| {
        let sections = if custom { sections(s, channel, lang) } else { Vec::new() };
        let recent = recent(s, &sections);
        (sections, recent)
    });
    let tone = interface::read(cx.core()).skin_tone;
    cx.new(|cx| EmojiPicker::new(sections, recent, tone, window, cx))
}

/// What every use of the picker has in common. Returns the choice, and whether the
/// pop-up stays.
pub fn chosen(event: &EmojiPickerEvent, cx: &App) -> Option<(EmojiChoice, bool)> {
    match event.clone() {
        EmojiPickerEvent::ToneChanged(tone) => {
            interface::update(cx, |i| i.skin_tone = tone);
            None
        }
        EmojiPickerEvent::Pick { choice, keep_open } => {
            cx.core().used_emoji(&remembered(&choice));
            Some((choice, keep_open))
        }
    }
}

fn open(
    channel: Key,
    custom: bool,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
    picked: impl Fn(EmojiChoice, &mut Window, &mut App) + 'static,
) {
    let picker = picker(channel, custom, window, cx);
    let handle = window.window_handle();
    let events = cx.subscribe(&picker, move |_, event: &EmojiPickerEvent, cx| {
        let Some((choice, keep_open)) = chosen(event, cx) else { return };
        let _ = handle.update(cx, |_, window, cx| {
            if !keep_open {
                overlay::close(window, cx);
            }
            picked(choice, window, cx);
        });
    });
    let view = cx.new(|_| Framed { picker: picker.clone(), _events: events });
    overlay::popup(view, at, Anchor::BottomRight, window, cx);
    picker.focus_handle(cx).focus(window, cx);
}

/// Keeps the subscription as long as the picker is on screen.
struct Framed {
    picker: Entity<EmojiPicker>,
    _events: Subscription,
}

impl Render for Framed {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        PickerFrame::new("emoji", emoji_picker_size(window, cx)).child(self.picker.clone())
    }
}

fn reaction_of(choice: EmojiChoice) -> Emoji {
    match choice {
        EmojiChoice::Unicode(emoji) => Emoji { name: Some(emoji.to_string()), ..Default::default() },
        EmojiChoice::Custom(c) => {
            Emoji { id: Some(Snowflake(c.id)), name: Some(c.name.to_string()), ..Default::default() }
        }
    }
}

/// Adds a super reaction to a message.
pub fn super_react(channel: Key, message: Snowflake, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    open(channel, true, at, window, cx, move |choice, _, cx| {
        let emoji = reaction_of(choice);
        let present = cx.core().read(|s| {
            s.message(channel, message)
                .is_some_and(|i| i.message.reactions.iter().any(|r| r.me_burst && r.emoji.same(&emoji)))
        });
        if !present {
            super::super_reaction::toggle(channel, message, emoji, cx);
        }
    });
}

/// Adds a reaction to a message.
pub fn react(channel: Key, message: Snowflake, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    open(channel, true, at, window, cx, move |choice, _, cx| {
        let emoji = reaction_of(choice);
        // The picker adds: taking a reaction back is done on the message.
        let present = cx.core().read(|s| {
            s.message(channel, message)
                .is_some_and(|i| i.message.reactions.iter().any(|r| r.me && r.emoji.same(&emoji)))
        });
        if !present {
            act(cx, |core| async move { core.toggle_reaction(channel, message, emoji).await });
        }
    });
}

/// How to write an emoji in a message, and what it stands for.
pub fn written(channel: Key, choice: &EmojiChoice, cx: &App) -> (String, Option<String>) {
    match choice {
        EmojiChoice::Unicode(emoji) => (emoji.to_string(), None),
        EmojiChoice::Custom(custom) => {
            let animated = cx.core().read(|s| {
                let guilds = s.instance(channel.instance).into_iter().flat_map(|i| i.guilds.values());
                let mut emoji = guilds.flat_map(|g| &g.info.emojis);
                emoji.any(|e| e.animated && e.id == Some(Snowflake(custom.id)))
            });
            let wire = format!("<{}:{}:{}>", if animated { "a" } else { "" }, custom.name, custom.id);
            (format!(":{}:", custom.name), Some(wire))
        }
    }
}

/// Only the standard ones, for what several servers or none would show.
pub fn pick_standard(
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
    write: impl Fn(String, &mut Window, &mut App) + 'static,
) {
    // Custom emoji come from an account, and none has this number.
    let nowhere = Key::new(turbocord_core::InstanceId(u16::MAX), Snowflake(0));
    open(nowhere, false, at, window, cx, move |choice, window, cx| {
        if let EmojiChoice::Unicode(emoji) = choice {
            write(emoji.to_string(), window, cx);
        }
    });
}

/// Gives the text to write for an emoji, where nothing hides its number.
pub fn pick(
    channel: Key,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
    write: impl Fn(String, &mut Window, &mut App) + 'static,
) {
    open(channel, true, at, window, cx, move |choice, window, cx| {
        let (label, wire) = written(channel, &choice, cx);
        write(wire.unwrap_or(label), window, cx);
    });
}
