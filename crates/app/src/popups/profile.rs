//! The card of someone, on a click on their name or picture.

use crate::{
    chat::names,
    format,
    i18n::{Translate, popups as t, shell},
    images, menus, overlay,
    people::{presence, status_text},
    settings,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Key, Snowflake, clock};
use turbocord_ui::{
    UiExt,
    avatar::{Avatar, Presence},
    base::tag,
    controls::{Emphasis, button},
    markdown::{parse, render},
    media::{Picture, Source},
    theme::{ColorRole, Type, TypeExt, color, readable},
};

const WIDTH: f32 = 320.0;
const AVATAR: f32 = 80.0;

/// `place` is the channel, or the guild, where the person was clicked.
pub fn open(place: Key, user: Snowflake, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let person = place.with(user);
    let core = cx.core().clone();
    // Someone met in a message may be unknown to the state.
    core.view(|v| _ = v.watched.insert(person));
    let view = cx.new(|cx| {
        cx.spawn(async move |this: WeakEntity<Profile>, cx| {
            let core = cx.update(|cx| cx.core().clone());
            let guild = core.read(|s| s.guild_of(place)).map(|g| g.id);
            // Without it, the card shows what is already known.
            let Ok(profile) = core.profile(person, guild).await else { return };
            let _ = this.update(cx, |this, cx| {
                let own = profile.guild_member_profile.and_then(|p| p.bio).filter(|b| !b.is_empty());
                this.bio = own.or(profile.user_profile.bio).filter(|b| !b.trim().is_empty());
                this.pronouns = profile.user_profile.pronouns.filter(|p| !p.is_empty());
                this.user = Some(profile.user);
                cx.notify();
            });
        })
        .detach();
        cx.on_release(move |_, _| core.view(|v| _ = v.watched.remove(&person))).detach();
        Profile { place, person, user: None, bio: None, pronouns: None }
    });
    overlay::popup(view, at, Anchor::TopLeft, window, cx);
}

struct Profile {
    place: Key,
    person: Key,
    user: Option<turbocord_model::User>,
    bio: Option<String>,
    pronouns: Option<String>,
}

struct Shown {
    name: SharedString,
    username: SharedString,
    color: Option<u32>,
    accent: Option<u32>,
    banner: Option<Source>,
    avatar: Option<Source>,
    presence: Presence,
    status: Option<SharedString>,
    roles: Vec<(SharedString, Option<u32>)>,
    joined: Option<u64>,
    me: bool,
    bot: bool,
}

impl Profile {
    fn shown(&self, cx: &App) -> Option<Shown> {
        cx.core().read(|s| {
            let instance = s.instance(self.person.instance)?;
            let user = self.user.as_ref().or_else(|| s.user(self.person))?;
            let guild = s.guild_of(self.place).and_then(|g| s.guild(g));
            let member = guild.and_then(|g| g.members.get(&user.id));
            let known = instance.presences.get(&user.id);
            let me = user.id == instance.me.id;
            let mut roles: Vec<_> = guild
                .into_iter()
                .flat_map(|g| &g.info.roles)
                .filter(|r| member.is_some_and(|m| m.roles.contains(&r.id)))
                .collect();
            roles.sort_by_key(|r| std::cmp::Reverse(r.position));
            Some(Shown {
                name: s.display_name(self.place, user).to_owned().into(),
                username: user.username.clone().into(),
                color: s.name_color(self.place, user.id),
                accent: user.accent_color,
                banner: user
                    .banner
                    .as_ref()
                    .map(|hash| instance.config.endpoints.cdn().user_banner(user.id, hash, 640, false).into()),
                avatar: images::member_avatar(instance, guild.map(|g| g.info.id), user, AVATAR),
                presence: presence(if me { instance.account.status } else { known.map(|p| p.status) }),
                status: known.and_then(status_text).map(Into::into),
                roles: roles.iter().map(|r| (r.name.clone().into(), Some(r.color).filter(|c| *c != 0))).collect(),
                joined: member.and_then(|m| m.joined_at.as_deref()).and_then(clock::parse_iso),
                me,
                bot: user.bot,
            })
        })
    }
}

impl Render for Profile {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let surface = ColorRole::SURFACE_CONTAINER_HIGH;
        let radius = cx.ui().radius(16.0);
        let card = div()
            .id("profile")
            .flex()
            .flex_col()
            .w(px(WIDTH))
            .max_h(px(560.0))
            .overflow_y_scroll()
            .rounded(radius)
            .shadow_lg()
            .bg(color(surface))
            .text_color(color(ColorRole::ON_SURFACE));
        let Some(shown) = self.shown(cx) else { return card.child(turbocord_ui::page::message_skeletons(2, cx)) };
        let lang = cx.lang();
        let person = self.person;
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let banner = div().relative().flex_none().w_full().h(px(76.0)).rounded_t(radius).overflow_hidden().map(|d| {
            match (shown.banner, shown.accent) {
                (Some(source), _) => d.child(Picture::new("banner", source, size(px(WIDTH), px(76.0)))),
                (None, Some(accent)) => d.bg(rgb(accent)),
                (None, None) => d.bg(color(ColorRole::PRIMARY_CONTAINER)),
            }
        });
        let picture = div().absolute().top(px(36.0)).left(px(14.0)).p(px(5.0)).rounded_full().bg(color(surface)).child(
            Avatar::new("avatar", shown.name.clone(), AVATAR).image(shown.avatar).presence(shown.presence).on(surface),
        );
        let section = |title, content: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div().type_scale(Type::Small).font_weight(FontWeight::MEDIUM).text_color(muted).child(cx.t(title)),
                )
                .child(content)
        };
        let since = |text: String| div().type_scale(Type::Small).text_color(muted).child(text);
        let account = format::date(lang, format::local(person.id.timestamp_ms()).date_naive());
        let joined = shown.joined.map(|at| format::date(lang, format::local(at).date_naive()));
        let roles = (!shown.roles.is_empty()).then(|| {
            let chips = shown.roles.into_iter().map(|(name, ink)| {
                let dot = ink.map_or_else(|| Hsla::from(muted), readable);
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .px(px(8.0))
                    .py(px(2.0))
                    .rounded(cx.ui().radius(8.0))
                    .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                    .type_scale(Type::Small)
                    .child(div().flex_none().size(px(9.0)).rounded_full().bg(dot))
                    .child(name)
            });
            section(
                t::ROLES,
                div().flex().flex_wrap().gap(px(5.0)).children(chips.collect::<Vec<_>>()).into_any_element(),
            )
        });
        let about = self.bio.as_ref().map(|bio| {
            let text = render("bio", &parse(bio), &names(self.place), None);
            section(t::ABOUT, div().type_scale(Type::Body).child(text).into_any_element())
        });
        let action = if shown.me {
            button("edit", cx.t(t::EDIT_PROFILE), Emphasis::Tonal, cx).on_click(|_, window, cx| {
                overlay::close(window, cx);
                settings::open(settings::Page::Accounts, window, cx);
            })
        } else {
            button("message", cx.t(t::MESSAGE), Emphasis::Filled, cx).on_click(move |_, window, cx| {
                overlay::close(window, cx);
                menus::user::message(person, cx);
            })
        };
        let name = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .type_scale(Type::Headline)
                    .when_some(shown.color, |d, c| d.text_color(readable(c)))
                    .child(shown.name),
            )
            .when(shown.bot, |d| d.child(tag(cx.t(shell::APP_TAG), ColorRole::PRIMARY, ColorRole::ON_PRIMARY)));
        let username = match &self.pronouns {
            Some(pronouns) => format!("{} · {pronouns}", shown.username),
            None => shown.username.to_string(),
        };
        card.child(div().relative().flex_none().w_full().h(px(76.0 + 48.0)).child(banner).child(picture)).child(
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .p(px(16.0))
                .pt(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(name)
                        .child(div().type_scale(Type::Body).text_color(muted).child(username))
                        .children(shown.status.map(|s| div().pt(px(6.0)).type_scale(Type::Body).child(s))),
                )
                .children(about)
                .children(roles)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .children(joined.map(|date| since(t::member_since(lang, date))))
                        .child(since(t::account_since(lang, account))),
                )
                .child(div().flex().child(action)),
        )
    }
}
