//! The card below a message that holds an invitation.
//!
//! Only servers where we have an account are asked, since a message comes from a
//! stranger: an invitation to anywhere else is looked at when the user asks.

use crate::{
    dialogs::{
        invitation::{self, Invitation, Place},
        join,
    },
    i18n::{Translate, invites as t},
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use std::collections::HashMap;
use turbocord_core::{InstanceId, Key};
use turbocord_model::Invite;
use turbocord_ui::{
    UiExt,
    avatar::Avatar,
    controls::{Emphasis, button},
    icons::{Glyph, icon},
    page::skeleton,
    theme::{ColorRole, Type, TypeExt, color},
};

#[derive(Clone)]
enum Answer {
    Waiting,
    Valid(Box<Invite>),
    Gone,
}

/// What servers answered, not to ask again each time a message is drawn.
#[derive(Default)]
struct Answers {
    known: HashMap<(InstanceId, String), Answer>,
}

impl Global for Answers {}

/// Forgotten all at once beyond this many: they are few, and asked again.
const MOST: usize = 200;

/// The answer known, asking for it the first time.
fn look(account: InstanceId, code: &str, channel: Key, cx: &App) -> Answer {
    let key = (account, code.to_owned());
    if let Some(answer) = cx.try_global::<Answers>().and_then(|a| a.known.get(&key)) {
        return answer.clone();
    }
    cx.spawn(async move |cx: &mut AsyncApp| {
        let core = cx.update(|cx| {
            let answers = cx.default_global::<Answers>();
            if answers.known.contains_key(&key) {
                return None;
            }
            if answers.known.len() >= MOST {
                answers.known.clear();
            }
            answers.known.insert(key.clone(), Answer::Waiting);
            Some(cx.core().clone())
        });
        let Some(core) = core else { return };
        let answer = match core.invite(key.0, key.1.clone()).await {
            Ok(invite) => Answer::Valid(Box::new(invite)),
            Err(_) => Answer::Gone,
        };
        cx.update(|cx| {
            cx.default_global::<Answers>().known.insert(key, answer);
            core.redraw(channel);
        });
    })
    .detach();
    Answer::Waiting
}

/// `width` is the room there is, `mine` whether we wrote the message.
pub fn card(index: usize, channel: Key, found: &Invitation, mine: bool, width: f32, cx: &App) -> AnyElement {
    const SIDE: f32 = 46.0;
    let accounts = cx.core().read(|s| invitation::accounts(s, &found.place, Some(channel.instance)));
    let muted = color(ColorRole::ON_SURFACE_VARIANT);
    let frame = |title| {
        div()
            .id(("invitation", index))
            .flex()
            .flex_col()
            .w(px(width.min(432.0)))
            .gap(px(10.0))
            .p(px(14.0))
            .my(px(4.0))
            .rounded(cx.ui().radius(14.0))
            .bg(color(ColorRole::SURFACE_CONTAINER))
            .child(div().type_scale(Type::Small).text_color(muted).child(cx.t(title)))
    };
    let shown = found.clone();
    let see = |label, emphasis| {
        button(("see", index), cx.t(label), emphasis, cx)
            .on_click(move |_, window, cx| join::show(shown.clone(), window, cx))
    };
    let row = || div().flex().items_center().gap(px(12.0));
    let words = |title: SharedString, detail: SharedString| {
        div()
            .flex_1()
            .min_w_0()
            .child(div().truncate().type_scale(Type::Title).child(title))
            .child(div().truncate().type_scale(Type::Small).text_color(muted).child(detail))
    };
    let badge = |glyph| {
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(SIDE))
            .rounded(cx.ui().radius(SIDE * 0.3))
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
            .text_color(muted)
            .child(icon(glyph, px(24.0)))
    };
    let title = if mine { t::CARD_SENT } else { t::CARD_TITLE };
    let Some(account) = accounts.first().copied() else {
        let host = match &found.place {
            Place::Host(host) => host.clone(),
            _ => "discord.gg".to_owned(),
        };
        return frame(title)
            .child(
                row()
                    .child(badge(Glyph::Dns))
                    .child(words(cx.t(t::CARD_ELSEWHERE), host.into()))
                    .child(see(t::SEE, Emphasis::Tonal)),
            )
            .into_any_element();
    };
    match look(account, &found.code, channel, cx) {
        Answer::Waiting => frame(title)
            .child(row().child(skeleton(px(SIDE), px(SIDE), cx)).child(
                div().flex().flex_col().gap(px(8.0)).child(skeleton(px(160.0), px(14.0), cx)).child(skeleton(
                    px(110.0),
                    px(10.0),
                    cx,
                )),
            ))
            .into_any_element(),
        Answer::Gone => frame(title)
            .child(
                row()
                    .child(badge(Glyph::CloudOff))
                    .child(words(cx.t(t::CARD_INVALID), cx.t(t::CARD_INVALID_D)))
                    .child(div()),
            )
            .into_any_element(),
        Answer::Valid(invite) => {
            let lang = cx.lang();
            let guild = invite.guild.clone().unwrap_or_default();
            let key = Key::new(account, guild.id);
            let (image, member) = cx.core().read(|s| (join::icon_of(s, account, &guild, SIDE), s.guild(key).is_some()));
            let online = invite.approximate_presence_count.map(|n| t::online(lang, crate::i18n::grouped(lang, n)));
            let people = invite.approximate_member_count.map(|n| crate::i18n::shell::members(lang, n));
            let detail = [online, people].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            let action = if member {
                button(("go", index), cx.t(t::JOINED), Emphasis::Tonal, cx)
                    .on_click(move |_, _, cx| cx.core().go_to_guild(key))
            } else {
                see(t::JOIN, Emphasis::Filled)
            };
            frame(title)
                .child(
                    row()
                        .child(
                            Avatar::new(("guild", guild.id.0), guild.name.clone(), SIDE)
                                .image(image)
                                .letters(3)
                                .radius(cx.ui().radius(SIDE * 0.3)),
                        )
                        .child(words(guild.name.into(), detail.into()))
                        .child(action),
                )
                .into_any_element()
        }
    }
}
