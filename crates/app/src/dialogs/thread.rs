use super::form::Form;
use crate::i18n::{Translate, dialogs as t};
use gpui_kit::{App, Window};
use turbocord_core::{Key, Location, Snowflake, client::NewThread};
use turbocord_model::ChannelKind;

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
