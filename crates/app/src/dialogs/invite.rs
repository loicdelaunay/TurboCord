use crate::{
    errors,
    i18n::{Translate, common, dialogs as t},
    menus, overlay,
    shared::{AppExt, copy},
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Key, client::NewInvite};
use turbocord_ui::{
    Label, UiExt,
    controls::{Emphasis, button},
    overlay::{dialog, dialog_body},
    theme::{ColorRole, color},
};

/// Creates an invitation and shows its link.
pub fn open(channel: Key, window: &mut Window, cx: &mut App) {
    let name = cx.core().read(|s| s.guild_of(channel).and_then(|g| Some(s.guild(g)?.info.name.clone())));
    let view = cx.new(|cx| {
        cx.spawn(async move |this: WeakEntity<Invite>, cx| {
            const WEEK: u32 = 7 * 24 * 3600;
            let core = cx.update(|cx| cx.core().clone());
            let created = core.create_invite(channel, NewInvite { max_age: Some(WEEK), ..Default::default() }).await;
            let _ = this.update(cx, |this, cx| {
                this.link = Some(match created {
                    Ok(invite) => Ok(link(channel, &invite.code, cx).into()),
                    Err(e) => Err(errors::describe(&e, cx.lang())),
                });
                cx.notify();
            });
        })
        .detach();
        Invite { guild: name.unwrap_or_default().into(), link: None }
    });
    overlay::dialog(view, window, cx);
}

fn link(channel: Key, code: &str, cx: &App) -> String {
    let official = cx.core().read(|s| s.instance(channel.instance).is_some_and(|i| i.config.endpoints.quirks.official));
    if official {
        return format!("https://discord.gg/{code}");
    }
    let site = menus::link(channel, None, cx).and_then(|l| Some(l.split_once("/channels/")?.0.to_owned()));
    format!("{}/invite/{code}", site.unwrap_or_default())
}

struct Invite {
    guild: SharedString,
    link: Option<Result<SharedString, SharedString>>,
}

impl Render for Invite {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let box_ = |ink, text: SharedString| {
            div()
                .w_full()
                .p(px(12.0))
                .rounded(cx.ui().radius(12.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                .text_color(color(ink))
                .child(text)
        };
        let shown = match &self.link {
            None => box_(ColorRole::ON_SURFACE_VARIANT, cx.tr(Label::Loading)),
            Some(Ok(link)) => box_(ColorRole::ON_SURFACE, link.clone()),
            Some(Err(e)) => box_(ColorRole::ERROR, e.clone()),
        };
        let link = self.link.as_ref().and_then(|l| l.as_ref().ok()).cloned();
        dialog("invite", cx.t(t::INVITE_TITLE), |window, cx| _ = overlay::close(window, cx))
            .supporting_text(t::invite_text(cx.lang(), &self.guild))
            .content(dialog_body().child(shown))
            .action(
                button("close", cx.t(common::OK), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(button("copy", cx.t(t::COPY), Emphasis::Filled, cx).disabled(link.is_none()).on_click(
                move |_, window, cx| {
                    if let Some(link) = &link {
                        copy(link.to_string(), cx);
                        overlay::close(window, cx);
                    }
                },
            ))
    }
}
