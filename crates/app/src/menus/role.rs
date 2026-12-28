use super::copy_id;
use crate::{
    i18n::{Translate, dialogs as d, manage as t},
    manage::guild::{is_editable_role, open_role},
    overlay::{self, Confirm},
    shared::{AppExt, act},
};
use gpui_kit::{App, Pixels, Point, Window};
use turbocord_core::{Key, Snowflake};
use turbocord_ui::{icons::Glyph, overlay::MenuEntry};

pub fn open(guild: Key, role: Snowflake, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    overlay::menu(at, window, cx, move |_, cx| entries(guild, role, cx));
}

fn entries(guild: Key, role: Snowflake, cx: &App) -> Vec<MenuEntry> {
    let known = cx.core().read(|s| s.guild(guild).and_then(|g| g.role(role).cloned()));
    let Some(known) = known else { return Vec::new() };
    let mut entries = Vec::new();
    if is_editable_role(guild, &known, cx) {
        entries.push(
            MenuEntry::new(cx.t(t::EDIT_ROLE), move |window, cx| open_role(guild, role, window, cx)).icon(Glyph::Edit),
        );
        if role != guild.id && !known.managed {
            let name = known.name.clone();
            entries.push(
                MenuEntry::new(cx.t(t::DELETE_ROLE), move |window, cx| delete(guild, role, &name, window, cx))
                    .icon(Glyph::Delete)
                    .danger(),
            );
        }
    }
    let id = copy_id(t::COPY_ROLE_ID, role, cx).unwrap_or_else(|| {
        MenuEntry::new(cx.t(t::COPY_ROLE_ID), move |_, cx| crate::shared::copy(role.to_string(), cx)).icon(Glyph::Code)
    });
    entries.push(id);
    entries
}

fn delete(guild: Key, role: Snowflake, name: &str, window: &mut Window, cx: &mut App) {
    let question = Confirm {
        title: d::delete_title(cx.lang(), name).into(),
        text: cx.t(t::DELETE_ROLE_TEXT),
        action: cx.t(t::DELETE_ROLE),
        danger: true,
    };
    overlay::confirm(question, window, cx, move |_, cx| {
        act(cx, |core| async move { core.delete_role(guild, role).await });
    });
}
