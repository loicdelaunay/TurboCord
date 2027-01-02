//! Choosing the tag shown beside our name. It applies at once: it is not part of the draft
//! of the profile.

use super::whose;
use crate::{
    flair,
    i18n::{Translate, people as t},
    manage::widgets::hint,
    shared::{AppExt, act},
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{InstanceId, Snowflake};
use turbocord_ui::{
    UiExt,
    flair::GuildTag,
    icons::{Glyph, icon},
    page::setting_group,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

/// Nothing on the servers that do not know tags.
pub fn section(account: InstanceId, cx: &App) -> Option<AnyElement> {
    let lang = cx.lang();
    let (tags, ours) = cx.core().read(|s| {
        let instance = s.instance(account)?;
        let tags = instance.own_tags().into_iter().map(|known| {
            let name: SharedString = known.name.clone().unwrap_or_default().into();
            (known.guild.id, name, flair::tag(instance, known, lang))
        });
        let ours = instance.me.primary_guild.as_ref().and_then(|p| p.shown()).map(|(guild, _)| guild);
        Some((tags.collect::<Vec<_>>(), ours))
    })?;
    if tags.is_empty() && ours.is_none() && !whose::is_official(account, cx) {
        return None;
    }
    let m = *cx.ui().metrics();
    let row = |id: u64, guild: Option<Snowflake>, name: SharedString, tag: Option<GuildTag>| {
        let chosen = ours == guild;
        div()
            .id(("server-tag", id))
            .role(Role::RadioButton)
            .aria_label(name.clone())
            .aria_selected(chosen)
            .tab_index(0)
            .flex()
            .items_center()
            .gap(px(m.gap))
            .min_h(px(m.list_row.min(44.0)))
            .px(px(m.gap))
            .rounded(cx.ui().radius(8.0))
            .type_scale(Type::Body)
            .cursor_pointer()
            .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.08)))
            .children(tag.map(|tag| tag.render(None)))
            .child(div().flex_1().min_w_0().truncate().child(name))
            .when(chosen, |d| {
                d.child(div().text_color(color(ColorRole::PRIMARY)).child(icon(Glyph::Check, px(m.icon_small))))
            })
            .on_click(move |_, _, cx| {
                if !chosen {
                    act(cx, |core| async move { core.show_tag_of(account, guild).await });
                }
            })
            .into_any_element()
    };
    let none = tags.is_empty().then(|| hint(cx.t(t::NO_TAG_TO_SHOW)).py(px(m.gap)).into_any_element());
    let first = (!tags.is_empty() || ours.is_some()).then(|| row(0, None, cx.t(t::NO_TAG), None));
    let rows = tags.into_iter().map(|(guild, name, tag)| row(guild.0, Some(guild), name, Some(tag)));
    let rows: Vec<_> = first.into_iter().chain(rows).chain(none).collect();
    Some(
        div()
            .flex()
            .flex_col()
            .gap(px(m.gap))
            .child(setting_group(Some(cx.t(t::SERVER_TAG)), rows, cx))
            .child(hint(cx.t(t::SERVER_TAG_D)).type_scale(Type::Small))
            .into_any_element(),
    )
}
