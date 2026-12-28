//! What only the owner does: giving the guild away, or deleting it.

use crate::manage::widgets::field_gap;
use crate::{
    i18n::{Translate, manage as t},
    manage::{choose, factor},
    overlay::{self, Confirm},
    shared::AppExt,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use turbocord_core::{Key, Location, Snowflake, client::GuildEdit};
use turbocord_ui::{
    Label, UiExt,
    controls::{Emphasis, button, text_field},
    overlay::{dialog, dialog_body},
    theme::{ColorRole, color},
};

/// Asks for the name of the guild: nothing brings it back.
pub fn delete(guild: Key, window: &mut Window, cx: &mut App) {
    let Some(name) = cx.core().read(|s| s.guild(guild).map(|g| g.info.name.clone())) else { return };
    let view = cx.new(|cx| {
        let typed = cx.new(|cx| InputState::new(window, cx));
        let changed =
            cx.subscribe_in(&typed, window, |this: &mut Delete, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } if this.is_ready(cx) => this.run(window, cx),
                _ => cx.notify(),
            });
        Delete { guild, name, typed, _changed: changed }
    });
    overlay::dialog(view.clone(), window, cx);
    overlay::focus_field(&view.read(cx).typed, window);
}

struct Delete {
    guild: Key,
    name: String,
    typed: Entity<InputState>,
    _changed: Subscription,
}

impl Delete {
    fn is_ready(&self, cx: &App) -> bool {
        self.typed.read(cx).value().trim() == self.name.trim()
    }

    fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let guild = self.guild;
        window.defer(cx, move |window, cx| {
            overlay::close(window, cx);
            let said = cx.t(t::GUILD_DELETED);
            factor::act_and_say(guild.instance, said, window, cx, move |core| async move {
                let there = core.read(|s| s.shown_guild() == Some(guild));
                core.delete_guild(guild).await?;
                if there {
                    core.go(Location::Friends);
                }
                Ok(())
            });
        });
    }
}

impl Render for Delete {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.is_ready(cx);
        let text = t::delete_guild_text(cx.lang(), &self.name);
        dialog("delete-guild", cx.t(t::DELETE_GUILD), |window, cx| _ = overlay::close(window, cx))
            .content(
                dialog_body()
                    .gap(field_gap(cx))
                    .child(div().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(text))
                    .child(text_field("name", &self.typed, cx.t(t::NAME), cx)),
            )
            .action(
                button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(
                button("delete", cx.t(t::DELETE_GUILD), Emphasis::Danger, cx)
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, window, cx| this.run(window, cx))),
            )
    }
}

/// Chooses the new owner, then asks again.
pub fn transfer(guild: Key, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let me = cx.core().read(|s| s.instance(guild.instance).map(|i| i.me.id));
    choose::person(guild, me, at, window, cx, move |user, window, cx| {
        let known = cx.core().read(|s| {
            let user = s.user(guild.with(user))?;
            Some((s.display_name(guild, user).to_owned(), user.bot, s.instance(guild.instance)?.me.id))
        });
        let Some((name, bot, me)) = known else { return };
        if bot || me == user {
            return overlay::toast(cx.t(crate::i18n::errors::FORBIDDEN), cx);
        }
        give(guild, user, &name, window, cx);
    });
}

pub fn give(guild: Key, user: Snowflake, name: &str, window: &mut Window, cx: &mut App) {
    let question = Confirm {
        title: t::transfer_title(cx.lang(), name).into(),
        text: cx.t(t::TRANSFER_TEXT),
        action: cx.t(t::TRANSFER),
        danger: true,
    };
    overlay::confirm(question, window, cx, move |window, cx| {
        let said = cx.t(t::TRANSFERRED);
        factor::act_and_say(guild.instance, said, window, cx, move |core| async move {
            core.edit_guild(guild, GuildEdit { owner_id: Some(user), ..Default::default() }).await
        });
    });
}
