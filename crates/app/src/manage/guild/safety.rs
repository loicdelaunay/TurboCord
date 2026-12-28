//! What members need before writing, and whose pictures are looked at.

use super::is_official;
use crate::{
    bridge::follow,
    i18n::{Text, Translate, manage as t},
    manage::widgets::concerns,
    shared::{AppExt, act},
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Key, client::GuildEdit};
use turbocord_ui::{
    UiExt,
    icons::{Glyph, icon},
    page::setting_group,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

pub struct Safety {
    guild: Key,
    _follow: Subscription,
}

const LEVELS: [(u8, Text, Text); 5] = [
    (0, t::LEVEL_0, t::LEVEL_0_D),
    (1, t::LEVEL_1, t::LEVEL_1_D),
    (2, t::LEVEL_2, t::LEVEL_2_D),
    (3, t::LEVEL_3, t::LEVEL_3_D),
    (4, t::LEVEL_4, t::LEVEL_4_D),
];

const FILTERS: [(u8, Text); 3] = [(0, t::FILTER_0), (1, t::FILTER_1), (2, t::FILTER_2)];

impl Safety {
    pub fn new(guild: Key, cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, move |_, batch, cx| {
            if concerns(batch, guild) {
                cx.notify();
            }
        });
        Self { guild, _follow: follow }
    }
}

/// One of several exclusive choices, on a line.
pub fn option(
    id: impl Into<ElementId>,
    title: SharedString,
    detail: Option<SharedString>,
    chosen: bool,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let m = cx.ui().metrics();
    let ring = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(20.0))
        .rounded_full()
        .border_2()
        .border_color(color(if chosen { ColorRole::PRIMARY } else { ColorRole::ON_SURFACE_VARIANT }))
        .when(chosen, |d| d.child(div().size(px(10.0)).rounded_full().bg(color(ColorRole::PRIMARY))));
    div()
        .id(id)
        .role(Role::RadioButton)
        .aria_label(title.clone())
        .aria_selected(chosen)
        .tab_index(0)
        .flex()
        .items_center()
        .w_full()
        .min_h(px(m.list_row))
        .py(px(m.gap * 0.75))
        .gap(px(m.gap * 1.5))
        .cursor_pointer()
        .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.05)))
        .child(ring)
        .child(div().flex_1().min_w_0().child(div().type_scale(Type::Label).child(title)).children(
            detail.map(|d| div().type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(d)),
        ))
        .on_click(on_click)
        .into_any_element()
}

impl Render for Safety {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let guild = self.guild;
        let official = is_official(guild, cx);
        let (level, filter) = cx.core().read(|s| {
            let info = s.guild(guild).map(|g| &g.info);
            let read = |field: fn(&turbocord_model::Guild) -> Option<u8>| info.and_then(field).unwrap_or(0);
            (read(|g| g.verification_level), read(|g| g.explicit_content_filter))
        });
        // Self-hosted servers verify neither e-mail addresses nor phone numbers.
        let levels = LEVELS.iter().filter(|(n, ..)| official || matches!(n, 0 | 2 | 3)).map(|(n, title, detail)| {
            let n = *n;
            option(("level", usize::from(n)), cx.t(*title), Some(cx.t(*detail)), n == level, cx, move |_, _, cx| {
                let edit = GuildEdit { verification_level: Some(n), ..Default::default() };
                act(cx, |core| async move { core.edit_guild(guild, edit).await });
            })
        });
        let levels: Vec<_> = levels.collect();
        let explain = |title: Text, detail: Text| {
            div()
                .child(div().type_scale(Type::Title).child(cx.t(title)))
                .child(div().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(cx.t(detail)))
        };
        let filters = official.then(|| {
            let rows = FILTERS.iter().map(|(n, title)| {
                let n = *n;
                option(("filter", usize::from(n)), cx.t(*title), None, n == filter, cx, move |_, _, cx| {
                    let edit = GuildEdit { explicit_content_filter: Some(n), ..Default::default() };
                    act(cx, |core| async move { core.edit_guild(guild, edit).await });
                })
            });
            let rows: Vec<_> = rows.collect();
            [explain(t::FILTER, t::FILTER_D), setting_group(None, rows, cx)]
        });
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(cx.ui().metrics().padding))
            .child(
                div()
                    .flex()
                    .gap(px(12.0))
                    .child(icon(Glyph::Shield, px(28.0)).text_color(color(ColorRole::PRIMARY)))
                    .child(explain(t::VERIFICATION, t::VERIFICATION_D)),
            )
            .child(setting_group(None, levels, cx))
            .children(filters.into_iter().flatten())
    }
}
