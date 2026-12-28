use super::form::Form;
use crate::{
    i18n::{Translate, dialogs as t},
    shared::AppExt,
};
use gpui_kit::{App, Window};
use turbocord_core::{Key, client::ChannelEdit};
use turbocord_model::ChannelKind;

/// In a category, from its (+).
pub fn open(category: Key, window: &mut Window, cx: &mut App) {
    if let Some(guild) = cx.core().read(|s| s.guild_of(category)) {
        open_in(guild, Some(category), window, cx);
    }
}

pub fn open_in(guild: Key, category: Option<Key>, window: &mut Window, cx: &mut App) {
    let form = Form::new(cx.t(t::CREATE_CHANNEL), cx.t(t::CREATE)).field(cx.t(t::CHANNEL_NAME), "");
    form.open(window, cx, move |values, core| async move {
        // As the official client does; servers refuse spaces or replace them.
        let name = values.into_iter().next().unwrap_or_default().to_lowercase().replace(' ', "-");
        let edit = ChannelEdit {
            name: Some(name),
            kind: Some(ChannelKind::Text),
            parent_id: category.map(|c| Some(c.id)),
            ..Default::default()
        };
        let channel = core.create_channel(guild, edit).await?;
        core.go_to_channel(guild.with(channel.id)).await
    });
}

pub fn open_category(guild: Key, window: &mut Window, cx: &mut App) {
    let form = Form::new(cx.t(t::CREATE_CATEGORY), cx.t(t::CREATE)).field(cx.t(t::CATEGORY_NAME), "");
    form.open(window, cx, move |values, core| async move {
        let edit =
            ChannelEdit { name: values.into_iter().next(), kind: Some(ChannelKind::Category), ..Default::default() };
        core.create_channel(guild, edit).await.map(drop)
    });
}
