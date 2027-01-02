//! What a guild says of its size. Its history is only on the site of Discord.

use super::{is_official, permissions};
use crate::{
    bridge::follow,
    format,
    i18n::{Translate, admin as t, grouped},
    manage::widgets::{concerns, hint},
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Key, client::GuildFigures};
use turbocord_model::{ChannelKind, Permissions};
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, button},
    icons::{Glyph, icon},
    page::{SettingRow, setting_group},
    theme::{ColorRole, Type, TypeExt, color},
};

/// Lists the guilds whose insights may be seen, as the help of Discord says.
const INSIGHTS: &str = "https://discord.com/developers/servers";

pub struct Figures {
    guild: Key,
    /// `None` until the server answers, or when it does not.
    asked: Option<GuildFigures>,
    _follow: Subscription,
}

/// How many out of a whole, in percent, when both make sense.
fn share(part: Option<u64>, whole: u64) -> Option<u64> {
    part.filter(|p| whole > 0 && *p <= whole).map(|p| (p * 100 + whole / 2) / whole)
}

impl Figures {
    pub fn new(guild: Key, cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, move |_, batch, cx| {
            if concerns(batch, guild) {
                cx.notify();
            }
        });
        let core = cx.core().clone();
        cx.spawn(async move |this, cx| {
            // Without them, what is known here is shown.
            let Ok(asked) = core.guild_figures(guild).await else { return };
            let _ = this.update(cx, |this: &mut Self, cx| {
                this.asked = Some(asked);
                cx.notify();
            });
        })
        .detach();
        Self { guild, asked: None, _follow: follow }
    }

    fn tile(glyph: Glyph, label: SharedString, value: String, detail: Option<String>, cx: &App) -> Div {
        let m = *cx.ui().metrics();
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(190.0))
            .max_w(px(360.0))
            .gap(px(2.0))
            .p(px(m.padding))
            .rounded(cx.ui().radius(16.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .text_color(muted)
                    .type_scale(Type::Small)
                    .child(icon(glyph, px(m.icon_small)))
                    .child(div().min_w_0().truncate().child(label)),
            )
            .child(div().text_size(px(26.0)).line_height(px(34.0)).font_weight(FontWeight::SEMIBOLD).child(value))
            // Its place is kept, for the tiles to have the same height.
            .child(div().h(px(18.0)).type_scale(Type::Small).text_color(muted).children(detail))
    }
}

impl Render for Figures {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let (guild, lang) = (self.guild, cx.lang());
        let asked = self.asked.clone().unwrap_or_default();
        let (members, tier, [channels, roles, emojis]) = cx.core().read(|s| {
            let Some(state) = s.guild(guild) else { return (0, 0, [0; 3]) };
            let channels = state.channels.values().filter(|c| c.kind != ChannelKind::Category).count();
            // `@everyone` is one of them, and nobody counts it.
            let roles = state.info.roles.len().saturating_sub(1);
            (state.info.member_count, state.info.premium_tier, [channels, roles, state.info.emojis.len()])
        });
        let official = is_official(guild, cx);
        let members = asked.approximate_member_count.filter(|n| *n > 0).unwrap_or(members);
        let online = asked.approximate_presence_count;
        let number = |n: u64| grouped(lang, n);
        let max = asked.max_members.filter(|_| official).map(|n| t::of_max(lang, number(n)));
        let mut tiles = vec![Self::tile(Glyph::Members, cx.t(t::F_MEMBERS), number(members), max, cx)];
        if let Some(online) = online {
            let share = share(Some(online), members).map(|p| t::share(lang, p));
            tiles.push(Self::tile(Glyph::Person, cx.t(t::F_ONLINE), number(online), share, cx));
        }
        if official || asked.premium_subscription_count.is_some_and(|n| n > 0) {
            let boosts = asked.premium_subscription_count.unwrap_or(0);
            let level = t::level(lang, tier.max(asked.premium_tier));
            tiles.push(Self::tile(Glyph::StarFill, cx.t(t::F_BOOSTS), number(boosts.into()), Some(level), cx));
        }
        for (glyph, label, count) in [
            (Glyph::Text, t::F_CHANNELS, channels),
            (Glyph::Badge, t::F_ROLES, roles),
            (Glyph::Emoji, t::F_EMOJIS, emojis),
        ] {
            tiles.push(Self::tile(glyph, cx.t(label), number(count as u64), None, cx));
        }
        let created = format::date(lang, format::local(guild.id.timestamp_ms()).date());
        let created = SettingRow::new(cx.t(t::F_CREATED)).control(div().child(created)).into_any_element();
        let sees = permissions(guild, cx).contains(Permissions::VIEW_GUILD_INSIGHTS);
        let insights = (official && sees).then(|| {
            SettingRow::new(cx.t(t::INSIGHTS))
                .detail(cx.t(t::INSIGHTS_D))
                .control(
                    button("insights", cx.t(t::OPEN_INSIGHTS), Emphasis::Tonal, cx)
                        .on_click(|_, _, cx| _ = turbocord_ui::open_link(INSIGHTS, cx)),
                )
                .into_any_element()
        });
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(m.padding))
            .child(hint(cx.t(t::FIGURES_INTRO)))
            .child(div().flex().flex_wrap().w_full().gap(px(m.gap)).children(tiles))
            .child(setting_group(None, std::iter::once(created).chain(insights), cx))
    }
}

#[cfg(test)]
mod tests {
    use super::share;

    #[test]
    fn parts_of_a_whole() {
        assert_eq!(share(Some(1), 3), Some(33));
        assert_eq!(share(Some(2), 3), Some(67));
        assert_eq!(share(None, 3), None);
        assert_eq!(share(Some(1), 0), None);
        assert_eq!(share(Some(5), 3), None, "both are approximate");
    }
}
