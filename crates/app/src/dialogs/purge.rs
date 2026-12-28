//! Deleting several messages of a channel at once, chosen in a list.

use crate::{
    errors, format,
    i18n::{Translate, moderation as t},
    images, overlay,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use std::collections::BTreeSet;
use turbocord_core::{Core, Key, Snowflake, clock, markup};
use turbocord_model::Permissions;
use turbocord_ui::{
    Label, UiExt,
    avatar::Avatar,
    controls::{Emphasis, button},
    icons::{Glyph, icon},
    media::Source,
    overlay::{dialog, dialog_body},
    theme::{ColorRole, Type, TypeExt, color, tint},
};

/// Discord deletes several at once for bots only, and never old ones.
pub fn applies(channel: Key, cx: &App) -> bool {
    cx.core().read(|s| {
        let official = s.instance(channel.instance).is_none_or(|i| i.config.endpoints.quirks.official);
        !official
            && s.channel(channel).is_some_and(|c| !c.kind.is_dm())
            && s.permissions(channel).contains(Permissions::MANAGE_MESSAGES)
    })
}

struct Line {
    id: Snowflake,
    author: SharedString,
    avatar: Option<Source>,
    text: SharedString,
    time: SharedString,
}

struct Purge {
    channel: Key,
    chosen: BTreeSet<Snowflake>,
    scroll: UniformListScrollHandle,
}

/// The messages in memory, most recent first; `from` and what follows are ticked.
pub fn open(channel: Key, from: Option<Snowflake>, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| {
        let mut this = Purge { channel, chosen: BTreeSet::new(), scroll: UniformListScrollHandle::new() };
        if let Some(from) = from {
            this.chosen = this.lines(cx).iter().map(|l| l.id).filter(|id| *id >= from).collect();
        }
        this
    });
    overlay::dialog(view, window, cx);
}

async fn delete(core: &Core, channel: Key, messages: Vec<Snowflake>) -> turbocord_core::Result<()> {
    if let [one] = messages[..] {
        return core.delete_message(channel, one).await;
    }
    core.delete_messages(channel, messages).await
}

impl Purge {
    fn lines(&self, cx: &App) -> Vec<Line> {
        let lang = cx.lang();
        let today = format::now().date_naive();
        let mut lines: Vec<_> = cx.core().read(|s| {
            let (Some(window), Some(instance)) = (s.messages(self.channel), s.instance(self.channel.instance)) else {
                return Vec::new();
            };
            let guild = s.guild_of(self.channel).map(|g| g.id);
            let sent = window.iter().filter(|i| i.deleted_at.is_none() && !i.is_pending());
            sent.map(|item| {
                let m = &item.message;
                let time = clock::parse_iso(&m.timestamp).map(format::local);
                Line {
                    id: m.id,
                    author: s.display_name(self.channel, &m.author).to_owned().into(),
                    avatar: images::member_avatar(instance, guild, &m.author, 24.0),
                    text: {
                        let text = markup::plain(s, self.channel, &m.content);
                        let text = text.trim();
                        if text.is_empty() { t::NO_TEXT.get(lang).into() } else { text.to_owned().into() }
                    },
                    time: time.map(|t| format::message_time(lang, &t, today)).unwrap_or_default().into(),
                }
            })
            .collect()
        });
        lines.reverse();
        lines
    }

    fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (channel, chosen, core) = (self.channel, std::mem::take(&mut self.chosen), cx.core().clone());
        window.defer(cx, |window, cx| _ = overlay::close(window, cx));
        cx.spawn(async move |_, cx| {
            let result = delete(&core, channel, chosen.into_iter().collect()).await;
            cx.update(|cx| {
                let text = match result {
                    Ok(()) => cx.t(t::PURGED),
                    Err(e) => errors::describe(&e, cx.lang()),
                };
                overlay::toast(text, cx);
            });
        })
        .detach();
    }

    fn row(&self, line: &Line, height: f32, cx: &mut Context<Self>) -> AnyElement {
        let m = *cx.ui().metrics();
        let id = line.id;
        let ticked = self.chosen.contains(&id);
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let check = div().flex().flex_none().items_center().justify_center().size(px(20.0)).rounded(px(5.0)).map(|d| {
            if ticked {
                d.bg(color(ColorRole::PRIMARY))
                    .text_color(color(ColorRole::ON_PRIMARY))
                    .child(icon(Glyph::Check, px(16.0)))
            } else {
                d.border_2().border_color(muted)
            }
        });
        div()
            .id(("message", id.0))
            .role(Role::CheckBox)
            .aria_label(line.text.clone())
            .aria_selected(ticked)
            .flex()
            .items_center()
            .w_full()
            .h(px(height))
            .px(px(m.gap))
            .gap(px(m.gap * 1.25))
            .rounded(cx.ui().radius(10.0))
            .cursor_pointer()
            .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.08)))
            .child(check)
            .child(Avatar::new("avatar", line.author.clone(), 24.0).image(line.avatar.clone()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(div().min_w_0().truncate().type_scale(Type::Label).child(line.author.clone()))
                            .child(
                                div().flex_none().type_scale(Type::Small).text_color(muted).child(line.time.clone()),
                            ),
                    )
                    .child(div().truncate().type_scale(Type::Body).child(line.text.clone())),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.chosen.remove(&id) {
                    this.chosen.insert(id);
                }
                cx.notify();
            }))
            .into_any_element()
    }
}

impl Render for Purge {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        const ROWS: usize = 8;
        /// What a server deletes in one request.
        const MOST: usize = 100;
        let m = *cx.ui().metrics();
        let lines = self.lines(cx);
        let ids: BTreeSet<_> = lines.iter().map(|l| l.id).collect();
        // Those deleted meanwhile are no longer to choose.
        self.chosen.retain(|id| ids.contains(id));
        let count = lines.len();
        let height = m.list_row.max(46.0);
        let all = !self.chosen.is_empty();
        let rows = uniform_list(
            "messages",
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                lines[range].iter().map(|line| this.row(line, height, cx)).collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .h(px(height * count.clamp(1, ROWS) as f32));
        let label = if all { t::PURGE_SELECT_NONE } else { t::PURGE_SELECT_ALL };
        let chosen = self.chosen.len();
        dialog("purge", cx.t(t::DELETE_MESSAGES), |window, cx| _ = overlay::close(window, cx))
            .max_width(560.0)
            .content(
                dialog_body()
                    .child(div().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(cx.t(t::PURGE_TEXT)))
                    .child(div().flex().child(button("all", cx.t(label), Emphasis::Text, cx).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.chosen =
                                if all { BTreeSet::new() } else { ids.iter().rev().take(MOST).copied().collect() };
                            cx.notify();
                        },
                    ))))
                    .child(rows),
            )
            .action(
                button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(
                button("delete", t::purge(cx.lang(), chosen), Emphasis::Danger, cx)
                    .disabled(chosen == 0)
                    .on_click(cx.listener(|this, _, window, cx| this.run(window, cx))),
            )
    }
}
