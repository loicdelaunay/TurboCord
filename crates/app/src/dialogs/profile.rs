//! Everything there is to know about someone, over the window.

use crate::{
    chat::names,
    format,
    i18n::{Translate, popups as t, social},
    images, menus, overlay,
    popups::profile::{Note, Shown, badges, banner, bio, dates, look, roles, section, shown, tag_section, watch},
    shared::{AppExt, act, copy},
};
use gpui_kit::{component::input::Input, prelude::*, *};
use turbocord_core::{Key, Snowflake, client::Profile, clock};
use turbocord_model::RelationshipKind;
use turbocord_ui::{
    UiExt,
    avatar::Avatar,
    base::{IconBtn, Tone, focus_ring},
    channels::ChannelRow,
    controls::{Emphasis, button, chip},
    icons::{Glyph, icon},
    markdown::{parse, render},
    page::{EmptyState, message_skeletons},
    theme::{ColorRole, Type, TypeExt, color, readable, tint},
};

const WIDTH: f32 = 600.0;
const AVATAR: f32 = 112.0;
const BANNER: f32 = 160.0;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    About,
    Friends,
    Guilds,
}

pub fn open(place: Key, user: Snowflake, window: &mut Window, cx: &mut App) {
    let person = place.with(user);
    let view = cx.new(|cx| {
        watch(person, cx);
        let core = cx.core().clone();
        cx.spawn(async move |this, cx| {
            let guild = core.read(|s| s.guild_of(place)).map(|g| g.id);
            let found = core.profile(person, guild).await.ok();
            let _ = this.update(cx, |this: &mut Full, cx| {
                (this.profile, this.asked) = (found, true);
                cx.notify();
            });
        })
        .detach();
        let note = Note::new(person, |this: &mut Full| &mut this.note, window, cx);
        cx.on_release(move |this: &mut Full, cx| this.note.leave(person, cx)).detach();
        Full { place, person, profile: None, asked: false, page: Page::About, note, focus: cx.focus_handle() }
    });
    overlay::cover(view.clone(), window, cx);
    view.read(cx).focus.clone().focus(window, cx);
}

struct Full {
    place: Key,
    person: Key,
    profile: Option<Profile>,
    asked: bool,
    page: Page,
    note: Note,
    focus: FocusHandle,
}

impl Full {
    fn about(&self, shown: &Shown, cx: &App) -> AnyElement {
        let lang = cx.lang();
        let about = bio(self.profile.as_ref()).map(|bio| {
            let text = render("bio", &parse(&bio), &names(self.place), None);
            section(cx.t(t::ABOUT), div().type_scale(Type::Body).child(text))
        });
        let member_roles = (!shown.roles.is_empty()).then(|| section(cx.t(t::ROLES), roles(shown.roles.clone(), cx)));
        let since = cx.core().read(|s| {
            let relationship = s.instance(self.person.instance)?.relationships.get(&self.person.id)?;
            let friend = relationship.kind == RelationshipKind::Friend;
            clock::parse_iso(relationship.since.as_deref().filter(|_| friend)?)
        });
        let since = since.map(|at| {
            let day = format::date(lang, format::local(at).date());
            section(cx.t(social::FRIEND_SINCE), div().type_scale(Type::Small).child(day))
        });
        let accounts = self.profile.iter().flat_map(|p| &p.connected_accounts).map(|account| {
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .px(px(10.0))
                .py(px(5.0))
                .rounded(cx.ui().radius(8.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                .type_scale(Type::Small)
                .child(icon(Glyph::Link, px(14.0)))
                .child(format!("{} · {}", account.kind, account.name))
                .when(account.verified, |d| d.child(icon(Glyph::CheckCircle, px(13.0))))
        });
        let accounts: Vec<_> = accounts.collect();
        let accounts = (!accounts.is_empty())
            .then(|| section(cx.t(social::CONNECTIONS), div().flex().flex_wrap().gap(px(6.0)).children(accounts)));
        let note = (!shown.me).then(|| {
            let field = div()
                .px(px(10.0))
                .py(px(6.0))
                .rounded(cx.ui().radius(10.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                .type_scale(Type::Body)
                .child(Input::new(&self.note.field).appearance(false).bordered(false).p_0());
            section(cx.t(social::NOTE), field)
        });
        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .children(menus::ignoring::note(self.person, cx))
            .children(badges(self.profile.as_ref()))
            .children(about)
            .children(member_roles)
            .children(tag_section(shown, cx))
            .child(section(cx.t(social::MEMBER_SINCE), dates(self.person, shown.joined, cx)))
            .children(since)
            .children(accounts)
            .children(note)
            .into_any_element()
    }

    fn friends(&self, cx: &App) -> AnyElement {
        let place = self.place;
        let friends = self.profile.as_ref().map(|p| p.mutual_friends.as_slice()).unwrap_or_default();
        if friends.is_empty() {
            return EmptyState::new(Glyph::Friends, cx.t(social::NO_MUTUAL_FRIEND)).into_any_element();
        }
        let rows = friends.iter().map(|friend| {
            let id = friend.id;
            let (name, avatar) = cx.core().read(|s| {
                let picture = s.instance(place.instance).and_then(|i| images::avatar(i, friend, 32.0));
                (s.display_name(place.with(Snowflake(0)), friend).to_owned(), picture)
            });
            ChannelRow::conversation(("friend", id.0), name, avatar, None).on_click(move |_, window, cx| {
                window.defer(cx, move |window, cx| {
                    overlay::close(window, cx);
                    open(place, id, window, cx);
                });
            })
        });
        div().flex().flex_col().gap(px(2.0)).children(rows.collect::<Vec<_>>()).into_any_element()
    }

    fn guilds(&self, cx: &App) -> AnyElement {
        let place = self.place;
        let mutual = self.profile.as_ref().map(|p| p.mutual_guilds.as_slice()).unwrap_or_default();
        let rows = mutual.iter().filter_map(|mutual| {
            let key = place.with(mutual.id);
            let (name, picture) = cx.core().read(|s| {
                let guild = &s.guild(key)?.info;
                Some((guild.name.clone(), images::guild_icon(s.instance(key.instance)?, guild, 32.0)))
            })?;
            let nick = mutual.nick.clone().filter(|n| !n.is_empty()).map(Into::into);
            Some(ChannelRow::conversation(("guild", key.id.0), name, picture, None).subtitle(nick).on_click(
                move |_, window, cx| {
                    window.defer(cx, move |window, cx| {
                        overlay::close(window, cx);
                        cx.core().go_to_guild(key);
                    });
                },
            ))
        });
        let rows: Vec<_> = rows.collect();
        if rows.is_empty() {
            return EmptyState::new(Glyph::Dns, cx.t(social::NO_MUTUAL_GUILD)).into_any_element();
        }
        div().flex().flex_col().gap(px(2.0)).children(rows).into_any_element()
    }

    fn actions(&self, shown: &Shown, cx: &App) -> Vec<AnyElement> {
        if shown.me {
            return Vec::new();
        }
        use crate::i18n::menus as m;
        let (place, person) = (self.place, self.person);
        let relationship =
            cx.core().read(|s| s.instance(person.instance).map(|i| i.relationship(person.id)).unwrap_or_default());
        let mut actions = Vec::new();
        if relationship != RelationshipKind::Blocked {
            actions.push(
                button("message", cx.t(t::MESSAGE), Emphasis::Filled, cx)
                    .on_click(move |_, window, cx| {
                        window.defer(cx, move |window, cx| {
                            overlay::close(window, cx);
                            menus::user::message(person, cx);
                        });
                    })
                    .into_any_element(),
            );
            if !shown.bot {
                actions.push(
                    button("call", cx.t(crate::i18n::calls::CALL_PERSON), Emphasis::Tonal, cx)
                        .on_click(move |_, window, cx| {
                            window.defer(cx, move |window, cx| {
                                overlay::close(window, cx);
                                crate::calls::call(person, cx);
                            });
                        })
                        .into_any_element(),
                );
            }
        }
        let friend = match relationship {
            RelationshipKind::Incoming => Some(m::ACCEPT_FRIEND),
            RelationshipKind::None | RelationshipKind::Implicit if !shown.bot => Some(m::ADD_FRIEND),
            _ => None,
        };
        actions.extend(friend.map(|label| {
            button("friend", cx.t(label), Emphasis::Tonal, cx)
                .on_click(move |_, _, cx| act(cx, |core| async move { core.add_friend(person).await }))
                .into_any_element()
        }));
        actions.push(
            IconBtn::new("more", Glyph::More, cx.t(m::MORE))
                .tone(Tone::Tonal)
                .on_click(move |e, window, cx| menus::user::open(place, person.id, e.position(), window, cx))
                .into_any_element(),
        );
        actions
    }
}

impl Render for Full {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let surface = ColorRole::SURFACE_CONTAINER_HIGH;
        let radius = cx.ui().radius(28.0);
        let bounds = window.bounds().size;
        let width = px(WIDTH).min(bounds.width - px(32.0));
        let card = div()
            .id("full-profile")
            .occlude()
            .on_click(|_, _, cx| cx.stop_propagation())
            .flex()
            .flex_col()
            .w(width)
            .h((bounds.height - px(64.0)).min(px(720.0)))
            .rounded(radius)
            .overflow_hidden()
            .shadow_lg()
            .bg(color(surface))
            .text_color(color(ColorRole::ON_SURFACE));
        let scrim = div()
            .id("scrim")
            .occlude()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(tint(ColorRole::SCRIM, 0.5))
            .on_click(|_, window, cx| _ = overlay::close(window, cx))
            .on_key_down(|e, window, cx| {
                if e.keystroke.key == "escape" {
                    cx.stop_propagation();
                    window.defer(cx, |window, cx| _ = overlay::close(window, cx));
                }
            });
        let Some(shown) = shown(self.place, self.person, self.profile.as_ref(), AVATAR, cx) else {
            return scrim.child(card.child(message_skeletons(3, cx)));
        };
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let (friends, guilds) =
            self.profile.as_ref().map_or((0, 0), |p| (p.mutual_friends.len(), p.mutual_guilds.len()));
        let lang = cx.lang();
        let mut pages = vec![(Page::About, cx.t(social::ABOUT))];
        if !shown.me {
            pages.push((Page::Friends, social::count(lang, social::MUTUAL_FRIENDS, friends).into()));
            pages.push((Page::Guilds, social::count(lang, social::MUTUAL_GUILDS, guilds).into()));
        }
        let tabs = pages.into_iter().enumerate().map(|(i, (page, label))| {
            chip(
                ("tab", i),
                label,
                self.page == page,
                cx.listener(move |this, _: &bool, _, cx| {
                    this.page = page;
                    cx.notify();
                }),
            )
        });
        let tabs: Vec<_> = tabs.collect();
        let content = match self.page {
            Page::About => self.about(&shown, cx),
            _ if !self.asked => message_skeletons(3, cx).into_any_element(),
            Page::Friends => self.friends(cx),
            Page::Guilds => self.guilds(cx),
        };
        let username = shown.username.to_string();
        let pronouns = self.profile.as_ref().and_then(|p| p.user_profile.pronouns.clone()).filter(|p| !p.is_empty());
        let line = pronouns.map_or_else(|| username.clone(), |p| format!("{username} · {p}"));
        let actions = self.actions(&shown, cx);
        // Each opens alone in the viewer.
        let looks = |id: &'static str, label, is_banner| {
            let area = div().id(id).role(Role::Button).aria_label(cx.t(label)).tab_index(0).cursor_pointer();
            area.focus_visible(|s| s.shadow(focus_ring())).on_click(cx.listener(move |this, _, window, cx| {
                look(this.place, this.person, this.profile.as_ref(), is_banner, window, cx);
            }))
        };
        let header = banner(&shown, width, BANNER, radius);
        let header = match &shown.banner {
            Some(_) => looks("see-banner", social::SEE_BANNER, true).w_full().child(header).into_any_element(),
            None => header.into_any_element(),
        };
        let avatar = Avatar::new("avatar", shown.name.clone(), AVATAR)
            .image(shown.avatar.clone())
            .decoration(shown.flair.decoration.clone())
            .presence(shown.presence)
            .on(surface);
        let avatar = match &shown.avatar {
            Some(_) => looks("see-avatar", social::SEE_AVATAR, false).rounded_full().child(avatar).into_any_element(),
            None => avatar.into_any_element(),
        };
        scrim.child(
            card.child(
                div()
                    .relative()
                    .flex_none()
                    .w_full()
                    .h(px(BANNER + AVATAR * 0.5 + 6.0))
                    .child(header)
                    .child(
                        div()
                            .absolute()
                            .top(px(BANNER - AVATAR * 0.5))
                            .left(px(20.0))
                            .p(px(6.0))
                            .rounded_full()
                            .bg(color(surface))
                            .child(avatar),
                    )
                    .child(
                        div()
                            .absolute()
                            .bottom_0()
                            .right(px(20.0))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .children(actions),
                    )
                    .child(
                        div().absolute().top(px(12.0)).right(px(12.0)).child(
                            IconBtn::new("close", Glyph::Close, cx.t(crate::i18n::media::CLOSE))
                                .tone(Tone::Tonal)
                                .on_click(|_, window, cx| {
                                    window.defer(cx, |window, cx| _ = overlay::close(window, cx));
                                }),
                        ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .px(px(24.0))
                    .pt(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .type_scale(Type::Headline)
                                    .when_some(shown.color, |d, c| d.text_color(readable(c)))
                                    .child(turbocord_ui::flair::name(&shown.name, shown.flair.gradient)),
                            )
                            .children(shown.flair.tag.clone().map(|tag| tag.render(None))),
                    )
                    .child(
                        div()
                            .id("username")
                            .type_scale(Type::Body)
                            .text_color(muted)
                            .cursor_pointer()
                            .tooltip(turbocord_ui::base::tip(cx.t(social::COPY_NAME)))
                            .child(line)
                            .on_click(move |_, _, cx| copy(username.clone(), cx)),
                    )
                    .children(shown.status.clone().map(|s| div().pt(px(4.0)).child(s)))
                    .child(div().flex().flex_wrap().gap(px(8.0)).pt(px(14.0)).pb(px(10.0)).children(tabs)),
            )
            .child(div().id("content").flex_1().min_h_0().overflow_y_scroll().px(px(24.0)).pb(px(24.0)).child(content)),
        )
    }
}
