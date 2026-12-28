use super::form::Form;
use crate::{
    i18n::{Translate, common, dialogs as t},
    shared::AppExt,
};
use gpui_kit::{App, Window};
use turbocord_core::{InstanceId, client::CustomStatus};
use turbocord_model::Status;

/// A few words next to our name.
pub fn open(instance: InstanceId, window: &mut Window, cx: &mut App) {
    let (status, text) = cx.core().read(|s| {
        let account = s.instance(instance).map(|i| &i.account);
        let text = account.and_then(|a| a.custom_status.as_ref()?.text.clone());
        (account.and_then(|a| a.status).unwrap_or(Status::Online), text.unwrap_or_default())
    });
    let form = Form::new(cx.t(t::STATUS_TITLE), cx.t(common::SAVE)).optional(cx.t(t::STATUS_FIELD), text);
    form.open(window, cx, move |values, core| async move {
        let text = values.into_iter().next().filter(|t| !t.is_empty());
        let custom = text.map(|text| CustomStatus { text: Some(text), ..Default::default() });
        core.set_status(instance, status, custom).await
    });
}
