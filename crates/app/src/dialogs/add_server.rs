//! The (+) of the rail: create, join, or add another account or address.

use super::form::Form;
use crate::{
    accounts::Accounts,
    i18n::{Translate, dialogs as t},
    overlay,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::InstanceId;
use turbocord_ui::{
    UiExt,
    icons::{Glyph, icon},
    overlay::{dialog, dialog_body},
    theme::{ColorRole, Type, TypeExt, color, tint},
};

pub fn open(window: &mut Window, cx: &mut App) {
    // The account of the place on screen comes first.
    let instances = cx.core().read(|s| {
        let here = crate::shell::account(s);
        let mut all: Vec<_> = s.instances.iter().map(|i| (i.id(), SharedString::from(i.config.name.clone()))).collect();
        all.sort_by_key(|(id, _)| Some(*id) != here);
        all
    });
    if instances.is_empty() {
        return Accounts::open(window, cx);
    }
    let view = cx.new(|_| AddServer { instances, selected: 0 });
    overlay::dialog(view, window, cx);
}

struct AddServer {
    instances: Vec<(InstanceId, SharedString)>,
    selected: usize,
}

fn create(instance: InstanceId, window: &mut Window, cx: &mut App) {
    let form = Form::new(cx.t(t::CREATE_GUILD), cx.t(t::CREATE)).field(cx.t(t::GUILD_NAME), "");
    form.open(window, cx, move |values, core| async move {
        let name = values.into_iter().next().unwrap_or_default();
        let guild = core.create_guild(instance, name, None).await?;
        arrive(&core, turbocord_core::Key::new(instance, guild.id)).await;
        Ok(())
    });
}

fn join(instance: InstanceId, window: &mut Window, cx: &mut App) {
    let form = Form::new(cx.t(t::JOIN), cx.t(t::JOIN_ACTION)).field(cx.t(t::INVITE_CODE), "");
    form.open(window, cx, move |values, core| async move {
        let code = code(values.first().map(String::as_str).unwrap_or_default()).to_owned();
        let invite = core.accept_invite(instance, code).await?;
        if let Some(guild) = invite.guild {
            arrive(&core, turbocord_core::Key::new(instance, guild.id)).await;
        }
        Ok(())
    });
}

/// The code at the end of an invitation link.
fn code(text: &str) -> &str {
    text.trim().trim_end_matches('/').rsplit('/').next().unwrap_or_default()
}

/// Goes to a guild whose channels may still be on their way: the event that
/// brings them follows the answer.
async fn arrive(core: &turbocord_core::Core, guild: turbocord_core::Key) {
    for _ in 0..20 {
        if core.read(|s| s.guild(guild).is_some_and(|g| !g.channels.is_empty())) {
            break;
        }
        crate::shared::sleep(core, std::time::Duration::from_millis(100)).await;
    }
    core.go_to_guild(guild);
}

impl Render for AddServer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let choice = |id: &'static str, glyph, title, detail, run: fn(InstanceId, &mut Window, &mut App)| {
            let instance = self.instances[self.selected].0;
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(cx.t(title))
                .tab_index(0)
                .flex()
                .items_center()
                .w_full()
                .gap(px(m.padding))
                .p(px(m.padding))
                .rounded(cx.ui().radius(16.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                .cursor_pointer()
                .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.16)))
                .child(icon(glyph, px(m.icon)).text_color(color(ColorRole::PRIMARY)))
                .child(div().flex_1().min_w_0().child(div().type_scale(Type::Label).child(cx.t(title))).child(
                    div().type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(cx.t(detail)),
                ))
                .child(icon(Glyph::ChevronRight, px(m.icon_small)))
                .on_click(move |_, window, cx| {
                    overlay::close(window, cx);
                    run(instance, window, cx);
                })
        };
        let instances = (self.instances.len() > 1).then(|| {
            let chips = self.instances.iter().enumerate().map(|(i, (id, name))| {
                turbocord_ui::controls::chip(
                    ("instance", id.0 as usize),
                    t::on_instance(cx.lang(), name),
                    i == self.selected,
                    cx.listener(move |this, _, _, cx| {
                        this.selected = i;
                        cx.notify();
                    }),
                )
            });
            div().flex().flex_wrap().gap(px(m.gap)).children(chips.collect::<Vec<_>>())
        });
        dialog("add-server", cx.t(t::ADD_TITLE), |window, cx| _ = overlay::close(window, cx)).content(
            dialog_body()
                .gap(px(m.gap))
                .children(instances)
                .child(choice("create", Glyph::Add, t::ADD_CREATE, t::ADD_CREATE_DETAIL, create))
                .child(choice("join", Glyph::Link, t::ADD_JOIN, t::ADD_JOIN_DETAIL, join))
                .child(choice("instance", Glyph::Dns, t::ADD_INSTANCE, t::ADD_INSTANCE_DETAIL, |_, window, cx| {
                    Accounts::open(window, cx);
                })),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::code;

    #[test]
    fn invitations_are_links_or_codes() {
        for text in ["abc", " abc ", "https://discord.gg/abc", "https://chat.example.org/invite/abc/"] {
            assert_eq!(code(text), "abc", "{text}");
        }
    }
}
