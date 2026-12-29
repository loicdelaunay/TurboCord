use super::form::Form;
use crate::i18n::{Translate, common, dialogs as t, menus as m};
use gpui_kit::{App, Window};
use turbocord_core::{
    Key, Location, Snowflake,
    client::{ChannelEdit, NewThread},
};
use turbocord_model::ChannelKind;

pub fn rename(thread: Key, name: &str, window: &mut Window, cx: &mut App) {
    Form::new(cx.t(m::EDIT_THREAD), cx.t(common::SAVE)).field(cx.t(t::THREAD_NAME), name).open(
        window,
        cx,
        move |values, core| async move {
            let edit = ChannelEdit { name: values.into_iter().next(), ..Default::default() };
            core.edit_channel(thread, edit).await.map(drop)
        },
    );
}

/// Starts a thread, from a message when there is one.
pub fn open(channel: Key, message: Option<Snowflake>, window: &mut Window, cx: &mut App) {
    let form = Form::new(cx.t(t::CREATE_THREAD), cx.t(t::CREATE)).field(cx.t(t::THREAD_NAME), "");
    form.open(window, cx, move |values, core| async move {
        let name = values.into_iter().next().unwrap_or_default();
        let thread = match message {
            Some(message) => core.create_thread_from(channel, message, name, None).await?,
            None => {
                core.create_thread(
                    channel,
                    NewThread { name, auto_archive_duration: None, kind: ChannelKind::PublicThread, invitable: None },
                )
                .await?
            }
        };
        let thread = channel.with(thread.id);
        core.join_thread(thread).await?;
        core.go(Location::Channel(thread));
        Ok(())
    });
}
