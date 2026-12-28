use super::form::Form;
use crate::{
    i18n::{Translate, common, dialogs as t},
    shared::AppExt,
};
use gpui_kit::{App, Window};
use turbocord_core::{Key, client::ChannelEdit};
use turbocord_model::ChannelKind;

/// Name and topic of a channel, or name of a category.
pub fn open(channel: Key, window: &mut Window, cx: &mut App) {
    let known = cx.core().read(|s| {
        s.channel(channel).map(|c| (c.kind, c.name.clone().unwrap_or_default(), c.topic.clone().unwrap_or_default()))
    });
    let Some((kind, name, topic)) = known else { return };
    let category = kind == ChannelKind::Category;
    let title = if category { t::EDIT_CATEGORY } else { t::EDIT_CHANNEL };
    let label = if category { t::CATEGORY_NAME } else { t::CHANNEL_NAME };
    let mut form = Form::new(cx.t(title), cx.t(common::SAVE)).field(cx.t(label), name);
    if !category && !kind.is_thread() {
        form = form.optional(cx.t(t::TOPIC), topic);
    }
    form.open(window, cx, move |values, core| async move {
        let mut values = values.into_iter();
        let edit = ChannelEdit {
            name: values.next(),
            topic: values.next().map(|t| Some(t).filter(|t| !t.is_empty())),
            ..Default::default()
        };
        core.edit_channel(channel, edit).await.map(drop)
    });
}
