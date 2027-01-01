//! The card of someone, on a click on their name or picture.

use crate::{
    chat::{Medium, names},
    dialogs, errors, flair, format,
    i18n::{Translate, popups as t, shell, social},
    images, menus, overlay,
    people::{custom_text, presence, status_text},
    settings,
    shared::AppExt,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    component::input::Input,
    prelude::*,
    *,
};
use turbocord_core::{Key, Outgoing, Snowflake, client::Profile, clock};
use turbocord_ui::{
    UiExt,
    avatar::{Avatar, Presence},
    base::{IconBtn, Tone, tag},
    flair::Flair,
    icons::{Glyph, icon},
    markdown::{parse, render},
    media::{Picture, Source},
    theme::{ColorRole, Type, TypeExt, color, readable, tint},
};

const WIDTH: f32 = 320.0;
const AVATAR: f32 = 80.0;
const BANNER: f32 = 76.0;

/// `place` is the channel, or the guild, where the person was clicked.
pub fn open(place: Key, user: Snowflake, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| Card::new(place, user, window, cx));
    overlay::popup(view.clone(), at, Anchor::TopLeft, window, cx);
    // For the keyboard, and for someone who wants to write at once.
    if let Some(field) = &view.read(cx).message {
        overlay::focus_field(field, window);
    }
}

/// Follows someone as long as something shows them, whether we know them or not.
pub fn watch<T: 'static>(person: Key, cx: &mut Context<T>) {
    let core = cx.core().clone();
    core.view(|v| _ = v.watched.insert(person));
    cx.on_release(move |_, _| core.view(|v| _ = v.watched.remove(&person))).detach();
}

struct Card {
    place: Key,
    person: Key,
    /// What the server says, once it answered.
    profile: Option<Profile>,
    /// Absent for ourselves and for applications.
    message: Option<Entity<InputState>>,
    note: Note,
    _sent: Option<Subscription>,
    _follow: Subscription,
}

/// What is known without asking.
pub struct Shown {
    pub name: SharedString,
    pub username: SharedString,
    pub color: Option<u32>,
    pub flair: Flair,
    /// The guild of their tag, when we are in it.
    pub tagged: Option<(Key, SharedString)>,
    pub accent: Option<u32>,
    pub banner: Option<Source>,
    pub avatar: Option<Source>,
    pub presence: Presence,
    pub status: Option<SharedString>,
    pub roles: Vec<(SharedString, Option<u32>)>,
    pub joined: Option<u64>,
    pub me: bool,
    pub bot: bool,
}

pub fn shown(place: Key, person: Key, profile: Option<&Profile>, side: f32, cx: &App) -> Option<Shown> {
    cx.core().read(|s| {
        let instance = s.instance(person.instance)?;
        let user = profile.map(|p| &p.user).or_else(|| s.user(person))?;
        let guild = s.guild_of(place).or(Some(place)).and_then(|g| s.guild(g));
        let member = guild.and_then(|g| g.members.get(&user.id));
        let known = instance.presences.get(&user.id);
        let me = user.id == instance.me.id;
        let mut roles: Vec<_> = guild
            .into_iter()
            .flat_map(|g| &g.info.roles)
            .filter(|r| member.is_some_and(|m| m.roles.contains(&r.id)))
            .collect();
        roles.sort_by_key(|r| std::cmp::Reverse(r.position));
        // Our own presence only comes with the lists where we appear.
        let own = instance.account.custom_status.as_ref().filter(|_| me).and_then(custom_text);
        let banner = profile.and_then(|p| p.user_profile.banner.as_ref()).or(user.banner.as_ref());
        Some(Shown {
            name: s.display_name(place, user).to_owned().into(),
            username: user.username.clone().into(),
            color: s.name_color(place, user.id),
            flair: flair::of(s, place, user, side, flair::Place::Alone, cx.lang()),
            tagged: instance.guild_tag(user).and_then(|tag| Some((tag.guild, tag.name?.into()))),
            accent: user.accent_color.or_else(|| profile.and_then(|p| p.user_profile.accent_color)),
            banner: banner.map(|hash| instance.config.endpoints.cdn().user_banner(user.id, hash, 1024, false).into()),
            avatar: images::member_avatar(instance, guild.map(|g| g.info.id), user, side),
            presence: presence(if me { instance.account.status } else { known.map(|p| p.status) }),
            status: own.or_else(|| known.and_then(status_text)).map(Into::into),
            roles: roles.iter().map(|r| (r.name.clone().into(), Some(r.color).filter(|c| *c != 0))).collect(),
            joined: member.and_then(|m| m.joined_at.as_deref()).and_then(clock::parse_iso),
            me,
            bot: user.bot,
        })
    })
}

/// Shows the avatar of someone alone, or their banner, over the window.
pub fn look(place: Key, person: Key, profile: Option<&Profile>, banner: bool, window: &mut Window, cx: &mut App) {
    let found = cx.core().read(|s| {
        let instance = s.instance(person.instance)?;
        let user = profile.map(|p| &p.user).or_else(|| s.user(person))?;
        let url = if banner {
            let hash = profile.and_then(|p| p.user_profile.banner.as_ref()).or(user.banner.as_ref())?;
            instance.config.endpoints.cdn().user_banner(user.id, hash, 2048, true)
        } else {
            images::whole_avatar(instance, s.guild_of(place).map(|g| g.id), user)?
        };
        Some(Medium::alone(url, &user.username, s.display_name(place, user)))
    });
    if let Some(picture) = found {
        super::viewer::open(vec![picture], 0, None, window, cx);
    }
}

/// The text someone wrote about themselves, the one for this guild first.
pub fn bio(profile: Option<&Profile>) -> Option<String> {
    let profile = profile?;
    let own = profile.guild_member_profile.as_ref().and_then(|p| p.bio.clone()).filter(|b| !b.trim().is_empty());
    own.or(profile.user_profile.bio.clone()).filter(|b| !b.trim().is_empty())
}

/// A private note about someone, saved when the field loses the keyboard.
pub struct Note {
    pub field: Entity<InputState>,
    /// What the server has.
    saved: Option<String>,
    _events: Subscription,
}

impl Note {
    /// `note` gives it back from the view that holds it.
    pub fn new<T: 'static>(
        person: Key,
        note: fn(&mut T) -> &mut Note,
        window: &mut Window,
        cx: &mut Context<T>,
    ) -> Self {
        let hint = cx.t(social::NOTE_HINT);
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let events = cx.subscribe(&field, move |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                note(this).save(person, cx);
            }
        });
        let core = cx.core().clone();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(text) = core.note(person).await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                let note = note(this);
                note.saved = Some(text.clone());
                let field = note.field.clone();
                field.update(cx, |field, cx| {
                    if field.value().is_empty() {
                        field.set_value(text, window, cx);
                    }
                });
                cx.notify();
            });
        })
        .detach();
        Self { field, saved: None, _events: events }
    }

    fn save(&mut self, person: Key, cx: &mut App) {
        // Nothing is written over a note that was not read.
        let Some(saved) = &mut self.saved else { return };
        let text = self.field.read(cx).value().trim().to_owned();
        if *saved != text {
            saved.clone_from(&text);
            crate::shared::act(cx, |core| async move { core.set_note(person, text).await });
        }
    }

    /// Before the view goes away with what was typed.
    pub fn leave(&mut self, person: Key, cx: &mut App) {
        self.save(person, cx);
    }
}

impl Card {
    fn new(place: Key, user: Snowflake, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let person = place.with(user);
        watch(person, cx);
        let core = cx.core().clone();
        cx.spawn(async move |this, cx| {
            let guild = core.read(|s| s.guild_of(place)).map(|g| g.id);
            // Without it, the card shows what is already known.
            let Ok(profile) = core.profile(person, guild).await else { return };
            let _ = this.update(cx, |this: &mut Self, cx| {
                this.profile = Some(profile);
                cx.notify();
            });
        })
        .detach();
        let known = shown(place, person, None, AVATAR, cx);
        let writable = known.as_ref().is_none_or(|k| !k.me && !k.bot);
        let message = writable.then(|| {
            let name = known.map(|k| k.name).unwrap_or_default();
            let hint = social::write_to(cx.lang(), name);
            cx.new(|cx| InputState::new(window, cx).placeholder(hint))
        });
        let sent = message.as_ref().map(|field| {
            cx.subscribe_in(field, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.write(window, cx);
                }
            })
        });
        let note = Note::new(person, |this: &mut Self| &mut this.note, window, cx);
        cx.on_release(move |this: &mut Self, cx| this.note.leave(person, cx)).detach();
        let follow = crate::bridge::follow(cx, move |_, batch, cx| {
            if batch.has(turbocord_core::Change::Presence) || batch.has(turbocord_core::Change::Relationships) {
                cx.notify();
            }
        });
        Self { place, person, profile: None, message, note, _sent: sent, _follow: follow }
    }

    /// Sends what was typed, in the private conversation that opens.
    fn write(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = &self.message else { return };
        let text = field.read(cx).value().trim().to_owned();
        let person = self.person;
        window.defer(cx, move |window, cx| {
            overlay::close(window, cx);
            let core = cx.core().clone();
            cx.spawn(async move |cx: &mut AsyncApp| {
                match core.open_private_channel(person.instance, vec![person.id]).await {
                    // How it goes shows in the conversation.
                    Ok(channel) if !text.is_empty() => _ = core.send(channel, Outgoing::text(text)).await,
                    Ok(_) => {}
                    Err(e) => cx.update(|cx| overlay::toast(errors::describe(&e, cx.lang()), cx)),
                }
            })
            .detach();
        });
    }
}

/// Which guild the tag of someone is of, and the way there.
pub fn tag_section(shown: &Shown, cx: &App) -> Option<Div> {
    let tag = shown.flair.tag.clone()?;
    let line = div().flex().items_center().gap(px(8.0)).type_scale(Type::Small);
    let line = match shown.tagged.clone() {
        Some((guild, name)) => line.child(tag.render(None)).child(
            div().id("tagged").min_w_0().truncate().cursor_pointer().hover(|s| s.underline()).child(name).on_click(
                move |_, window, cx| {
                    window.defer(cx, move |window, cx| {
                        overlay::close(window, cx);
                        cx.core().go_to_guild(guild);
                    });
                },
            ),
        ),
        None => {
            let label = tag.label.clone();
            line.child(tag.render(None)).child(div().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(label))
        }
    };
    Some(section(cx.t(crate::i18n::people::SERVER_TAG), line))
}

/// Round chips with the colour of each role.
pub fn roles(roles: Vec<(SharedString, Option<u32>)>, cx: &App) -> Div {
    let muted = color(ColorRole::ON_SURFACE_VARIANT);
    let chips = roles.into_iter().map(|(name, ink)| {
        let dot = ink.map_or_else(|| Hsla::from(muted), readable);
        div()
            .flex()
            .max_w_full()
            .items_center()
            .gap(px(5.0))
            .px(px(8.0))
            .py(px(2.0))
            .rounded(cx.ui().radius(8.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
            .type_scale(Type::Small)
            .child(div().flex_none().size(px(9.0)).rounded_full().bg(dot))
            .child(div().min_w_0().truncate().child(name))
    });
    div().flex().flex_wrap().gap(px(5.0)).children(chips.collect::<Vec<_>>())
}

/// The banner, or the colour in its place, `height` tall. `radius` is the one of the card.
pub fn banner(shown: &Shown, width: Pixels, height: f32, radius: Pixels) -> Div {
    let area = div().relative().flex_none().w_full().h(px(height)).rounded_t(radius).overflow_hidden();
    match (&shown.banner, shown.accent) {
        (Some(source), _) => {
            area.child(Picture::new("banner", source.clone(), size(width, px(height))).heading(radius))
        }
        (None, Some(accent)) => area.bg(rgb(accent)),
        (None, None) => area.bg(color(ColorRole::PRIMARY_CONTAINER)),
    }
}

/// A small title over something.
pub fn section(title: SharedString, content: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .type_scale(Type::Small)
                .font_weight(FontWeight::MEDIUM)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(title),
        )
        .child(content)
}

/// Names of what an account was distinguished for. Discord's pictures are its own.
pub fn badges(profile: Option<&Profile>) -> Option<Div> {
    let badges = &profile?.badges;
    let chips = badges.iter().filter(|b| !b.description.is_empty()).map(|badge| {
        div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .px(px(8.0))
            .py(px(2.0))
            .rounded_full()
            .bg(color(ColorRole::TERTIARY_CONTAINER))
            .text_color(color(ColorRole::ON_TERTIARY_CONTAINER))
            .type_scale(Type::Small)
            .child(icon(Glyph::Shield, px(12.0)))
            .child(badge.description.clone())
    });
    let chips: Vec<_> = chips.collect();
    (!chips.is_empty()).then(|| div().flex().flex_wrap().gap(px(5.0)).children(chips))
}

/// The dates of the account and of the membership.
pub fn dates(person: Key, joined: Option<u64>, cx: &App) -> Div {
    let lang = cx.lang();
    let day = |at: u64| format::date(lang, format::local(at).date());
    let line = |text: String| div().type_scale(Type::Small).child(text);
    div()
        .flex()
        .flex_col()
        .child(line(social::on_discord(lang, day(person.id.timestamp_ms()))))
        .children(joined.map(|at| line(social::on_guild(lang, day(at)))))
}

impl Render for Card {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let surface = ColorRole::SURFACE_CONTAINER_HIGH;
        let radius = cx.ui().radius(16.0);
        let card = div()
            .id("profile")
            .flex()
            .flex_col()
            .w(px(WIDTH))
            .max_h(px(600.0))
            .overflow_y_scroll()
            .rounded(radius)
            .shadow_lg()
            .bg(color(surface))
            .text_color(color(ColorRole::ON_SURFACE));
        let (place, person) = (self.place, self.person);
        let Some(shown) = shown(place, person, self.profile.as_ref(), AVATAR, cx) else {
            return card.child(turbocord_ui::page::message_skeletons(2, cx));
        };
        let lang = cx.lang();
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let full = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            window.defer(cx, move |window, cx| {
                overlay::close(window, cx);
                dialogs::profile::open(place, person.id, window, cx);
            });
        };
        let picture = div()
            .id("picture")
            .absolute()
            .top(px(BANNER - 40.0))
            .left(px(14.0))
            .p(px(5.0))
            .rounded_full()
            .bg(color(surface))
            .cursor_pointer()
            .tooltip(turbocord_ui::base::tip(cx.t(social::FULL_PROFILE)))
            .on_click(full)
            .child(
                Avatar::new("avatar", shown.name.clone(), AVATAR)
                    .image(shown.avatar.clone())
                    .decoration(shown.flair.decoration.clone())
                    .presence(shown.presence)
                    .on(surface),
            );
        let more = IconBtn::new("more", Glyph::More, cx.t(crate::i18n::menus::MORE))
            .tone(Tone::Tonal)
            .size(30.0)
            .on_click(move |e, window, cx| menus::user::open(place, person.id, e.position(), window, cx));
        let blocked = cx.core().read(|s| s.instance(person.instance).is_some_and(|i| i.is_blocked(person.id)));
        let call = (!shown.me && !shown.bot && !blocked).then(|| {
            IconBtn::new("call", Glyph::Call, cx.t(crate::i18n::calls::CALL_PERSON))
                .tone(Tone::Tonal)
                .size(30.0)
                .on_click(move |_, window, cx| {
                    window.defer(cx, move |window, cx| {
                        overlay::close(window, cx);
                        crate::calls::call(person, cx);
                    });
                })
        });
        let mutual = self.profile.as_ref().filter(|_| !shown.me).map(|p| {
            let friends = p.mutual_friends_count.unwrap_or(p.mutual_friends.len() as u32);
            let parts = [
                (p.mutual_guilds.is_empty(), social::mutual_guilds(lang, p.mutual_guilds.len() as u64)),
                (friends == 0, social::mutual_friends(lang, u64::from(friends))),
            ];
            parts.into_iter().filter(|(none, _)| !none).map(|(_, text)| text).collect::<Vec<_>>().join(" · ")
        });
        let mutual = mutual.filter(|m| !m.is_empty()).map(|text| {
            div()
                .id("mutual")
                .type_scale(Type::Small)
                .text_color(muted)
                .cursor_pointer()
                .hover(|s| s.underline())
                .child(text)
                .on_click(full)
        });
        let about = bio(self.profile.as_ref()).map(|bio| {
            let text = render("bio", &parse(&bio), &names(place), None);
            section(cx.t(t::ABOUT), div().type_scale(Type::Body).child(text))
        });
        let pronouns = self.profile.as_ref().and_then(|p| p.user_profile.pronouns.clone()).filter(|p| !p.is_empty());
        let username = match pronouns {
            Some(pronouns) => format!("{} · {pronouns}", shown.username),
            None => shown.username.to_string(),
        };
        let name = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .id("name")
                    .min_w_0()
                    .truncate()
                    .type_scale(Type::Headline)
                    .cursor_pointer()
                    .hover(|s| s.underline())
                    .when_some(shown.color, |d, c| d.text_color(readable(c)))
                    .child(turbocord_ui::flair::name(&shown.name, shown.flair.gradient))
                    .on_click(full),
            )
            .children(shown.flair.tag.clone().map(|tag| tag.render(None)))
            .when(shown.bot, |d| d.child(tag(cx.t(shell::APP_TAG), ColorRole::PRIMARY, ColorRole::ON_PRIMARY)));
        let quiet_field = |field: &Entity<InputState>, cx: &App| {
            div()
                .px(px(10.0))
                .py(px(6.0))
                .rounded(cx.ui().radius(10.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.14)))
                .type_scale(Type::Body)
                .child(Input::new(field).appearance(false).bordered(false).p_0())
        };
        let note = (!shown.me).then(|| section(cx.t(social::NOTE), quiet_field(&self.note.field, cx)));
        let foot = match &self.message {
            Some(field) => quiet_field(field, cx).into_any_element(),
            None if shown.me => turbocord_ui::controls::button(
                "edit",
                cx.t(t::EDIT_PROFILE),
                turbocord_ui::controls::Emphasis::Tonal,
                cx,
            )
            .on_click(|_, window, cx| {
                overlay::close(window, cx);
                settings::profile::open(None, window, cx);
            })
            .into_any_element(),
            None => div().into_any_element(),
        };
        let member_roles = (!shown.roles.is_empty()).then(|| section(cx.t(t::ROLES), roles(shown.roles.clone(), cx)));
        card.child(
            div()
                .relative()
                .flex_none()
                .w_full()
                .h(px(BANNER + 48.0))
                .child(banner(&shown, px(WIDTH), BANNER, radius))
                .child(picture)
                .child(div().absolute().top(px(8.0)).right(px(8.0)).flex().gap(px(6.0)).children(call).child(more)),
        )
        .child(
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
                        .children(shown.status.clone().map(|s| div().pt(px(6.0)).type_scale(Type::Body).child(s)))
                        .children(mutual.map(|m| div().pt(px(4.0)).child(m))),
                )
                .children(menus::ignoring::note(person, cx))
                .children(badges(self.profile.as_ref()))
                .children(about)
                .children(member_roles)
                .children(tag_section(&shown, cx))
                .child(section(cx.t(social::MEMBER_SINCE), dates(person, shown.joined, cx)))
                .children(note)
                .child(foot),
        )
    }
}
