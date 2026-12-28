//! The question asked before an extension is installed or gets new rights.

use super::store::Candidate;
use crate::{
    i18n::{Lang, Text, Translate, extensions as t},
    overlay,
};
use gpui_kit::{prelude::*, *};
use turbocord_plugin_host::Permission;
use turbocord_ui::{
    Label, UiExt,
    controls::{Emphasis, button},
    icons::{Glyph, icon},
    overlay::{dialog, dialog_body},
    theme::{ColorRole, Type, TypeExt, color, tint},
};
use turbocord_update::Consent;

struct Question {
    /// Under which name the store follows this installation.
    job: String,
    candidate: Option<Candidate>,
    scroll: ScrollHandle,
}

pub fn open(job: String, candidate: Candidate, window: &mut Window, cx: &mut App) {
    let view = cx.new(|_| Question { job, candidate: Some(candidate), scroll: ScrollHandle::new() });
    overlay::dialog(view, window, cx);
}

/// A permission in plain words: its icon, what it lets do, and what that means.
fn explain(permission: &Permission, lang: Lang) -> (Glyph, SharedString, SharedString) {
    let (glyph, title, detail): (Glyph, Text, Text) = match permission {
        Permission::MessagesRead => (Glyph::Visibility, t::CAN_READ, t::CAN_READ_DETAIL),
        Permission::MessagesDeleted => (Glyph::Delete, t::CAN_READ_DELETED, t::CAN_READ_DELETED_DETAIL),
        Permission::MessagesSend => (Glyph::Send, t::CAN_SEND, t::CAN_SEND_DETAIL),
        Permission::Typing => (Glyph::Keyboard, t::CAN_TYPING, t::CAN_TYPING_DETAIL),
        Permission::Presence => (Glyph::Person, t::CAN_PRESENCE, t::CAN_PRESENCE_DETAIL),
        Permission::Storage => (Glyph::Archive, t::CAN_STORE, t::CAN_STORE_DETAIL),
        Permission::Notifications => (Glyph::Bell, t::CAN_NOTIFY, t::CAN_NOTIFY_DETAIL),
        Permission::Commands => (Glyph::Terminal, t::CAN_COMMANDS, t::CAN_COMMANDS_DETAIL),
        Permission::Decorations => (Glyph::Palette, t::CAN_DECORATE, t::CAN_DECORATE_DETAIL),
        Permission::Http(domain) => {
            return (Glyph::Network, t::can_reach(lang, domain).into(), t::CAN_REACH_DETAIL.get(lang).into());
        }
    };
    (glyph, title.get(lang).into(), detail.get(lang).into())
}

pub fn permissions<'a>(list: impl IntoIterator<Item = &'a Permission>, cx: &App) -> Div {
    let m = cx.ui().metrics();
    let lang = cx.lang();
    let lines = list.into_iter().map(|permission| {
        let (glyph, title, detail) = explain(permission, lang);
        div().flex().gap(px(12.0)).child(icon(glyph, px(20.0)).text_color(color(ColorRole::PRIMARY))).child(
            div().flex().flex_col().flex_1().min_w_0().child(div().type_scale(Type::Label).child(title)).child(
                div().type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(detail),
            ),
        )
    });
    div().flex().flex_col().gap(px(m.gap.max(6.0) * 1.25)).children(lines.collect::<Vec<_>>())
}

/// A key or a fingerprint, which must be readable whole to be compared.
pub fn code(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .w_full()
        .px(px(10.0))
        .py(px(6.0))
        .rounded(cx.ui().radius(8.0))
        .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
        .font_family(cx.ui().mono_family())
        .type_scale(Type::Small)
        .child(text.into())
}

impl Question {
    fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (job, Some(candidate)) = (std::mem::take(&mut self.job), self.candidate.take()) else { return };
        let store = cx.global::<super::Plugins>().store.clone();
        store.update(cx, |store, cx| match candidate {
            Candidate::Release { release, reasons, .. } => store.accept(job, *release, reasons, cx),
            Candidate::Local { package, folder, .. } => store.accept_folder(job, *package, folder, cx),
        });
        window.defer(cx, |window, cx| _ = overlay::close(window, cx));
    }
}

impl Render for Question {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let quiet = |text: SharedString| div().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(text);
        let close = |window: &mut Window, cx: &mut App| _ = overlay::close(window, cx);
        let Some(candidate) = &self.candidate else { return dialog("consent", "", close) };
        let mut body = dialog_body();
        let (title, accept);
        let asks = |asks: Text, list: &[Permission], cx: &App| {
            let title = if list.is_empty() { t::ASKS_NOTHING } else { asks };
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(div().type_scale(Type::Label).child(cx.t(title)))
                .child(permissions(list, cx))
        };
        match candidate {
            Candidate::Release { release, reasons, announced } => {
                let first = reasons.iter().any(|r| matches!(r, Consent::FirstInstall));
                let manifest = &release.manifest;
                let store = &cx.global::<super::Plugins>().store;
                let name = store.read(cx).name_of(&manifest.id, super::code(lang));
                title = if first { t::install_title(lang, &name) } else { t::update_title(lang, &name) };
                accept = if first { t::ACCEPT_INSTALL } else { t::ACCEPT_UPDATE };
                let pin = release.pin();
                let about = format!("{} · {}", t::version(lang, &manifest.version), String::from(pin.repo));
                body = body.child(quiet(about.into()));
                for reason in reasons {
                    let Consent::KeyChanged { known, new } = reason else { continue };
                    body = body.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .p(px(12.0))
                            .rounded(cx.ui().radius(12.0))
                            .bg(tint(ColorRole::ERROR, 0.12))
                            .child(cx.t(t::KEY_CHANGED))
                            .child(cx.t(t::FORMER_KEY))
                            .child(code(known.to_string(), cx))
                            .child(cx.t(t::NEW_KEY))
                            .child(code(new.to_string(), cx)),
                    );
                }
                let added = reasons.iter().find_map(|r| match r {
                    Consent::PermissionsGrown { added } => Some(added),
                    _ => None,
                });
                let wanted = if first { Some(&manifest.permissions) } else { added };
                if let Some(wanted) = wanted {
                    // Names this version does not know cannot be granted: the host refuses them.
                    let list: Vec<Permission> = wanted.iter().filter_map(|p| p.parse().ok()).collect();
                    body = body.child(asks(if first { t::ASKS } else { t::ASKS_MORE }, &list, cx));
                }
                if first && !reasons.iter().any(|r| matches!(r, Consent::KeyChanged { .. })) {
                    let about_key = if *announced { t::KNOWN_KEY } else { t::FIRST_KEY };
                    body = body
                        .child(quiet(cx.t(about_key)).type_scale(Type::Small))
                        .child(code(pin.key.to_string(), cx));
                }
            }
            Candidate::Local { package, folder, missing } => {
                title = t::install_title(lang, package.manifest.name.get(super::code(lang)));
                accept = t::ACCEPT_INSTALL;
                body = body
                    .child(quiet(folder.display().to_string().into()))
                    .child(asks(t::ASKS, missing, cx))
                    .child(quiet(cx.t(t::UNSIGNED)).type_scale(Type::Small));
            }
        }
        let height = (window.bounds().size.height - px(220.0)).max(px(160.0));
        let body = div()
            .id("consent-body")
            .max_h(height)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(body);
        dialog("consent", title, close)
            .width(480.0)
            .content(body)
            .action(
                button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(
                button("accept", cx.t(accept), Emphasis::Filled, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.accept(window, cx))),
            )
    }
}
