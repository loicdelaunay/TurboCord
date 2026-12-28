//! What others see of us: the profile of the account, and the one of each guild.

use super::{Page, whose};
use crate::{
    bridge::follow,
    i18n::{Translate, account as t, manage as mt},
    images,
    manage::{
        choose::{self, Choice, Look},
        draft::{self, Draft, Drafted},
        pictures::{self, Picture},
        widgets::{PictureField, hint, select},
    },
    shared::AppExt,
};
use gpui_kit::{
    base::input::{InputEvent, InputState, TextareaState},
    prelude::*,
    *,
};
use turbocord_core::{
    Core, InstanceId, Key, Snowflake,
    client::{AccountEdit, OwnMemberEdit, ProfileEdit},
};
use turbocord_model::{Member, User};
use turbocord_ui::{
    UiExt,
    avatar::{Avatar, Presence},
    controls::{segmented, text_area, text_field},
    markdown::{parse, render},
    media::{Picture as Image, Source},
    theme::{ColorRole, Type, TypeExt, color},
};

/// The guild whose profile is wanted, for the next page to be opened.
#[derive(Default)]
struct Wanted(Option<Key>);

impl Global for Wanted {}

/// Opens the settings on our profile, in one guild when it is given.
pub fn open(guild: Option<Key>, window: &mut Window, cx: &mut App) {
    if let Some(guild) = guild {
        whose::choose(guild.instance, cx);
    }
    cx.default_global::<Wanted>().0 = guild;
    super::open(Page::Profile, window, cx);
}

/// What the server knows of us.
#[derive(Clone, Default)]
struct Known {
    user: User,
    bio: String,
    pronouns: String,
    /// In the chosen guild.
    member: Member,
}

pub struct Profile {
    account: Option<InstanceId>,
    /// The profile of a guild rather than that of the account.
    of_guild: bool,
    guild: Option<Key>,
    known: Known,
    name: Entity<InputState>,
    pronouns: Entity<InputState>,
    bio: Entity<TextareaState>,
    accent: Entity<InputState>,
    nick: Entity<InputState>,
    avatar: Option<Option<Picture>>,
    banner: Option<Option<Picture>>,
    guild_avatar: Option<Option<Picture>>,
    draft: Draft,
    _subscriptions: Vec<Subscription>,
}

fn hex(rgb: Option<u32>) -> String {
    rgb.map(|c| format!("#{c:06X}")).unwrap_or_default()
}

/// `Some(None)` for no colour, `None` for what is not one.
fn read_hex(text: &str) -> Option<Option<u32>> {
    let digits = text.trim().trim_start_matches('#');
    match digits.len() {
        0 => Some(None),
        6 => u32::from_str_radix(digits, 16).ok().map(Some),
        _ => None,
    }
}

fn change(new: &Option<Option<Picture>>, had: bool) -> Option<Option<turbocord_core::client::ImageData>> {
    match new {
        Some(Some(picture)) => picture.data().map(Some),
        Some(None) if had => Some(None),
        _ => None,
    }
}

impl Profile {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let wanted = cx.default_global::<Wanted>().0.take();
        let mut field = |cx: &mut Context<Self>| cx.new(|cx| InputState::new(window, cx));
        let (name, pronouns, accent, nick) = (field(cx), field(cx), field(cx), field(cx));
        let bio = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 8));
        let mut subscriptions: Vec<_> =
            [&name, &pronouns, &accent, &nick].map(|f| cx.subscribe(f, |_, _, _: &InputEvent, cx| cx.notify())).into();
        subscriptions.push(cx.subscribe(&bio, |_, _, _: &InputEvent, cx| cx.notify()));
        subscriptions.push(follow(cx, |_, batch, cx| {
            if batch.instances() {
                cx.notify();
            }
        }));
        let mut this = Self {
            account: whose::account(cx),
            of_guild: wanted.is_some(),
            guild: wanted,
            known: Known::default(),
            name,
            pronouns,
            bio,
            accent,
            nick,
            avatar: None,
            banner: None,
            guild_avatar: None,
            draft: Draft::default(),
            _subscriptions: subscriptions,
        };
        this.read(window, cx);
        this
    }

    /// Starts again from what is known, then completes it: the words of a profile
    /// are not always part of the account.
    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account else { return };
        let (user, member) = cx.core().read(|s| {
            let user = s.instance(account).map(|i| i.me.clone()).unwrap_or_default();
            let member = self.guild.and_then(|g| s.guild(g)?.members.get(&user.id).cloned());
            (user, member.unwrap_or_default())
        });
        self.known = Known {
            bio: user.bio.clone().unwrap_or_default(),
            pronouns: user.pronouns.clone().unwrap_or_default(),
            user,
            member,
        };
        self.reset(window, cx);
        let (core, me) = (cx.core().clone(), Key::new(account, self.known.user.id));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(profile) = core.profile(me, None).await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                if this.account != Some(account) || this.is_dirty(cx) {
                    return;
                }
                let words = profile.user_profile;
                this.known.bio = words.bio.or(profile.user.bio).unwrap_or_default();
                this.known.pronouns = words.pronouns.or(profile.user.pronouns).unwrap_or_default();
                this.known.user.banner = words.banner.or(profile.user.banner);
                this.known.user.accent_color = words.accent_color.or(profile.user.accent_color);
                this.reset(window, cx);
            });
        })
        .detach();
    }

    fn text(field: &Entity<InputState>, cx: &App) -> String {
        field.read(cx).value().trim().to_owned()
    }

    fn account_edit(&self, cx: &App) -> Option<AccountEdit> {
        let user = &self.known.user;
        let name = Self::text(&self.name, cx);
        let edit = AccountEdit {
            global_name: (name != user.global_name.as_deref().unwrap_or_default())
                .then(|| Some(name).filter(|n| !n.is_empty())),
            avatar: change(&self.avatar, user.avatar.is_some()),
            ..Default::default()
        };
        (edit.global_name.is_some() || edit.avatar.is_some()).then_some(edit)
    }

    fn profile_edit(&self, cx: &App) -> Option<ProfileEdit> {
        let known = &self.known;
        let (bio, pronouns) = (self.bio.read(cx).value().trim().to_owned(), Self::text(&self.pronouns, cx));
        let accent = read_hex(&self.accent.read(cx).value()).unwrap_or(known.user.accent_color);
        let edit = ProfileEdit {
            bio: (bio != known.bio.trim()).then_some(Some(bio)),
            pronouns: (pronouns != known.pronouns.trim()).then_some(Some(pronouns)),
            banner: change(&self.banner, known.user.banner.is_some()),
            accent_color: (accent != known.user.accent_color).then_some(accent),
        };
        let changed =
            edit.bio.is_some() || edit.pronouns.is_some() || edit.banner.is_some() || edit.accent_color.is_some();
        changed.then_some(edit)
    }

    fn member_edit(&self, cx: &App) -> Option<OwnMemberEdit> {
        self.guild?;
        let member = &self.known.member;
        let nick = Self::text(&self.nick, cx);
        let edit = OwnMemberEdit {
            nick: (nick != member.nick.as_deref().unwrap_or_default()).then(|| Some(nick).filter(|n| !n.is_empty())),
            avatar: change(&self.guild_avatar, member.avatar.is_some()),
        };
        (edit.nick.is_some() || edit.avatar.is_some()).then_some(edit)
    }

    fn is_dirty(&self, cx: &App) -> bool {
        self.account_edit(cx).is_some() || self.profile_edit(cx).is_some() || self.member_edit(cx).is_some()
    }

    fn pick(
        &mut self,
        which: fn(&mut Self) -> &mut Option<Option<Picture>>,
        shape: pictures::Shape,
        files: Option<Vec<std::path::PathBuf>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.weak_entity();
        let done = move |picture: Picture, _: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                *which(this) = Some(Some(picture));
                cx.notify();
            });
        };
        match files {
            Some(files) => pictures::read(files.into_iter().take(1).collect(), shape, window, cx, done),
            None => pictures::pick(shape, false, window, cx, done),
        }
    }

    /// A picture that a click changes. `shown` is the one of the server.
    #[allow(clippy::too_many_arguments)]
    fn picture(
        &mut self,
        id: &'static str,
        label: SharedString,
        shown: Option<Source>,
        which: fn(&mut Self) -> &mut Option<Option<Picture>>,
        shape: pictures::Shape,
        (width, height, radius): (f32, f32, Pixels),
        cx: &mut Context<Self>,
    ) -> Div {
        let source = match which(self) {
            Some(new) => new.as_ref().map(|p| p.preview.clone()),
            None => shown,
        };
        let has = source.is_some();
        let (this, dropped, cleared) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
        let letters = self.known.user.display_name().to_owned().into();
        PictureField { source, letters, width, height, radius }.render(
            id,
            label,
            cx,
            move |_, window, cx| _ = this.update(cx, |this, cx| this.pick(which, shape, None, window, cx)),
            move |files, window, cx| {
                let _ = dropped.update(cx, |this, cx| this.pick(which, shape, Some(files), window, cx));
            },
            has.then(|| -> Box<dyn Fn(&ClickEvent, &mut Window, &mut App)> {
                Box::new(move |_, _, cx| {
                    let _ = cleared.update(cx, |this, cx| {
                        *which(this) = Some(None);
                        cx.notify();
                    });
                })
            }),
        )
    }

    /// The pictures the server has: avatar, banner, avatar in the guild.
    fn shown(&self, cx: &App) -> [Option<Source>; 3] {
        let (Some(account), user) = (self.account, &self.known.user) else { return [None, None, None] };
        cx.core().read(|s| {
            let Some(i) = s.instance(account) else { return [None, None, None] };
            let cdn = i.config.endpoints.cdn();
            let banner = user.banner.as_ref().map(|hash| cdn.user_banner(user.id, hash, 1024, false).into());
            let member = Member { user_id: Some(user.id), ..self.known.member.clone() };
            let own = self.guild.and_then(|g| cdn.member_avatar(g.id, &member, 256, false)).map(Into::into);
            [images::avatar(i, user, 96.0), banner, own]
        })
    }

    fn account_fields(&mut self, cx: &mut Context<Self>) -> Div {
        let m = *cx.ui().metrics();
        let [avatar, banner, _] = self.shown(cx);
        const SIDE: f32 = 80.0;
        let (label, wide) = (cx.t(t::CHANGE_AVATAR), cx.t(mt::CHANGE_BANNER));
        let (round, soft) = (cx.ui().round(SIDE), cx.ui().radius(12.0));
        let avatar =
            self.picture("avatar", label, avatar, |p| &mut p.avatar, pictures::AVATAR, (SIDE, SIDE, round), cx);
        let banner =
            self.picture("banner", wide, banner, |p| &mut p.banner, pictures::BANNER, (SIDE * 2.5, SIDE, soft), cx);
        let titled = |title, field: Div| {
            div().flex().flex_col().gap(px(6.0)).child(div().type_scale(Type::Label).child(cx.t(title))).child(field)
        };
        let wrong = read_hex(&self.accent.read(cx).value()).is_none();
        div()
            .flex()
            .flex_col()
            .gap(px(m.padding))
            .child(text_field("name", &self.name, cx.t(t::DISPLAY_NAME), cx).max_length(32))
            .child(text_field("pronouns", &self.pronouns, cx.t(t::PRONOUNS), cx).max_length(40))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(m.padding * 1.25))
                    .child(titled(t::AVATAR, avatar))
                    .child(titled(t::BANNER, banner)),
            )
            .child(text_field("accent", &self.accent, cx.t(t::ACCENT), cx).placeholder("#5865F2").error(wrong))
            .child(
                text_area("bio", &self.bio, cx.t(t::BIO), cx)
                    .supporting_text(cx.t(t::BIO_HINT))
                    .max_length(if self.account.is_some_and(|a| whose::is_official(a, cx)) { 190 } else { 1000 }),
            )
    }

    fn choose_guild(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(account), this) = (self.account, cx.weak_entity()) else { return };
        let list = move |cx: &App| guilds(account, cx);
        choose::open(at, list, window, cx, move |id, window, cx| {
            let _ = this.update(cx, |this, cx| {
                this.guild = Some(Key::new(account, Snowflake(id)));
                this.read(window, cx);
            });
        });
    }

    fn guild_fields(&mut self, cx: &mut Context<Self>) -> Div {
        let m = *cx.ui().metrics();
        let name = self.guild.and_then(|g| cx.core().read(|s| s.guild(g).map(|g| g.info.name.clone())));
        let value = match name {
            Some(name) => Choice::new(0, name, Look::Plain),
            None => Choice::new(0, cx.t(mt::NONE), Look::Plain),
        };
        let choice = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(div().type_scale(Type::Label).child(cx.t(t::WHICH_GUILD)))
            .child(select("guild", &value, cx).on_click(cx.listener(|this, e: &ClickEvent, window, cx| {
                if !draft::keeps(window, cx) {
                    this.choose_guild(e.position(), window, cx);
                }
            })));
        let body = div().flex().flex_col().gap(px(m.padding)).child(hint(cx.t(t::GUILD_PROFILE_D))).child(choice);
        if self.guild.is_none() {
            return body;
        }
        let [.., own] = self.shown(cx);
        const SIDE: f32 = 80.0;
        let (label, round) = (cx.t(t::CHANGE_AVATAR), cx.ui().round(SIDE));
        let avatar = self.picture(
            "guild-avatar",
            label,
            own,
            |p| &mut p.guild_avatar,
            pictures::AVATAR,
            (SIDE, SIDE, round),
            cx,
        );
        body.child(text_field("nick", &self.nick, cx.t(t::GUILD_NICK), cx).max_length(32)).child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(div().type_scale(Type::Label).child(cx.t(t::GUILD_AVATAR)))
                .child(avatar),
        )
    }

    /// The card others will see, with what is being typed.
    fn preview(&mut self, cx: &mut Context<Self>) -> Div {
        const WIDTH: f32 = 280.0;
        const BANNER: f32 = 100.0;
        const SIDE: f32 = 80.0;
        let m = *cx.ui().metrics();
        let surface = ColorRole::SURFACE_CONTAINER_HIGH;
        let radius = cx.ui().radius(16.0);
        let [avatar, banner, own] = self.shown(cx);
        let new = |change: &Option<Option<Picture>>, shown: Option<Source>| match change {
            Some(new) => new.as_ref().map(|p| p.preview.clone()),
            None => shown,
        };
        let (mut avatar, banner) = (new(&self.avatar, avatar), new(&self.banner, banner));
        let mut name = Self::text(&self.name, cx);
        if self.of_guild && self.guild.is_some() {
            avatar = new(&self.guild_avatar, own).or(avatar);
            let nick = Self::text(&self.nick, cx);
            if !nick.is_empty() {
                name = nick;
            }
        }
        if name.is_empty() {
            name.clone_from(&self.known.user.username);
        }
        let accent = read_hex(&self.accent.read(cx).value()).flatten();
        let pronouns = Self::text(&self.pronouns, cx);
        let username = match pronouns.is_empty() {
            true => self.known.user.username.clone(),
            false => format!("{} · {pronouns}", self.known.user.username),
        };
        let bio = self.bio.read(cx).value().trim().to_owned();
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let top = div().w_full().h(px(BANNER)).rounded_t(radius).overflow_hidden().map(|d| match (banner, accent) {
            (Some(source), _) => d.child(Image::new("banner", source, size(px(WIDTH), px(BANNER)))),
            (None, Some(accent)) => d.bg(rgb(accent)),
            _ => d.bg(color(ColorRole::PRIMARY_CONTAINER)),
        });
        let place = Key::new(self.account.unwrap_or(InstanceId(0)), Snowflake(0));
        let about = (!bio.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(div().type_scale(Type::Small).text_color(muted).child(cx.t(t::BIO)))
                .child(render("bio", &parse(&bio), &crate::chat::names(place), None))
        });
        let card = div()
            .relative()
            .w(px(WIDTH))
            .rounded(radius)
            .shadow_md()
            .bg(color(surface))
            .child(top)
            .child(
                div()
                    .absolute()
                    .top(px(BANNER - SIDE / 2.0))
                    .left(px(m.padding))
                    .p(px(5.0))
                    .rounded_full()
                    .bg(color(surface))
                    .child(Avatar::new("me", name.clone(), SIDE).image(avatar).presence(Presence::Online).on(surface)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .p(px(m.padding))
                    .pt(px(SIDE / 2.0 + 14.0))
                    .child(
                        div()
                            .child(div().truncate().type_scale(Type::Headline).child(name))
                            .child(div().type_scale(Type::Body).text_color(muted).child(username)),
                    )
                    .children(about),
            );
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(6.0))
            .child(div().type_scale(Type::Label).child(cx.t(t::PREVIEW)))
            .child(card)
    }
}

/// The guilds of an account, by name.
fn guilds(account: InstanceId, cx: &App) -> Vec<Choice> {
    let mut all: Vec<_> = cx.core().read(|s| {
        let instance = s.instance(account).into_iter();
        instance
            .flat_map(|i| i.guilds.values().map(move |g| (i, g)))
            .map(|(i, g)| {
                Choice::new(g.info.id.0, g.info.name.clone(), Look::Person(images::guild_icon(i, &g.info, 24.0)))
            })
            .collect()
    });
    all.sort_by_cached_key(|c| c.label.to_lowercase());
    all
}

async fn send(
    core: Core,
    account: InstanceId,
    guild: Option<Key>,
    edits: (Option<AccountEdit>, Option<ProfileEdit>, Option<OwnMemberEdit>),
) -> turbocord_core::Result<()> {
    if let Some(edit) = edits.0 {
        core.edit_account(account, edit).await?;
    }
    if let Some(edit) = edits.1 {
        core.edit_profile(account, edit).await?;
    }
    if let (Some(guild), Some(edit)) = (guild, edits.2) {
        core.edit_own_member(guild, edit).await?;
    }
    Ok(())
}

impl Drafted for Profile {
    fn draft(&mut self) -> &mut Draft {
        &mut self.draft
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account else { return };
        let edits = (self.account_edit(cx), self.profile_edit(cx), self.member_edit(cx));
        let guild = self.guild;
        draft::run(
            self,
            window,
            cx,
            |core| send(core, account, guild, edits),
            |this, (), window, cx| {
                // Until the events that say so arrive.
                let accent = read_hex(&this.accent.read(cx).value()).flatten();
                let text = |f: &Entity<InputState>| Some(Self::text(f, cx)).filter(|t| !t.is_empty());
                this.known.user.global_name = text(&this.name);
                this.known.member.nick = text(&this.nick);
                this.known.pronouns = Self::text(&this.pronouns, cx);
                this.known.bio = this.bio.read(cx).value().trim().to_owned();
                this.known.user.accent_color = accent;
                (this.avatar, this.banner, this.guild_avatar) = (None, None, None);
                // The new pictures come with their address.
                let this = cx.weak_entity();
                let core = cx.core().clone();
                cx.spawn_in(window, async move |_, cx| {
                    crate::shared::sleep(&core, std::time::Duration::from_millis(400)).await;
                    let _ = this.update_in(cx, |this: &mut Self, window, cx| {
                        if !this.is_dirty(cx) {
                            this.read(window, cx);
                        }
                    });
                })
                .detach();
            },
        );
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.known.clone();
        for (field, value) in [
            (&self.name, known.user.global_name.clone().unwrap_or_default()),
            (&self.pronouns, known.pronouns),
            (&self.accent, hex(known.user.accent_color)),
            (&self.nick, known.member.nick.unwrap_or_default()),
        ] {
            field.update(cx, |f, cx| f.set_value(value, window, cx));
        }
        self.bio.update(cx, |f, cx| f.set_value(known.bio, window, cx));
        (self.avatar, self.banner, self.guild_avatar) = (None, None, None);
        cx.notify();
    }
}

impl Render for Profile {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let dirty = self.is_dirty(cx);
        let bar = draft::bar(self, dirty, window, cx);
        let picker = whose::picker(self.account, cx, |this: &mut Self, id, window, cx| {
            if !draft::keeps(window, cx) {
                (this.account, this.guild) = (Some(id), None);
                this.read(window, cx);
            }
        });
        let page = div().flex().flex_col().w_full().gap(px(m.padding * 1.25)).pb(px(72.0)).children(picker);
        let Some(account) = self.account else { return page.child(whose::none(cx)) };
        let this = cx.weak_entity();
        let tabs = segmented(
            "tabs",
            cx.t(t::PROFILES),
            [("user".into(), cx.t(t::USER_PROFILE)), ("guild".into(), cx.t(t::GUILD_PROFILES))],
            if self.of_guild { "guild" } else { "user" },
            move |tab: &SharedString, window: &mut Window, cx: &mut App| {
                let of_guild = tab.as_ref() == "guild";
                let _ = this.update(cx, |this, cx| {
                    this.of_guild = of_guild;
                    if of_guild && this.guild.is_none() {
                        let first = guilds(account, cx).first().map(|c| Key::new(account, Snowflake(c.id)));
                        let here = cx.core().read(|s| s.shown_guild()).filter(|g| g.instance == account);
                        this.guild = here.or(first);
                        if !this.is_dirty(cx) {
                            this.read(window, cx);
                        }
                    }
                    cx.notify();
                });
            },
            cx,
        );
        let fields = if self.of_guild { self.guild_fields(cx) } else { self.account_fields(cx) };
        let nitro = whose::is_official(account, cx).then(|| hint(cx.t(t::NITRO_ONLY)));
        let preview = self.preview(cx);
        let wide = window.bounds().size.width > px(980.0);
        page.child(tabs)
            .children(nitro)
            .child(
                div()
                    .flex()
                    .gap(px(m.padding * 1.5))
                    .when(!wide, |d| d.flex_col())
                    .child(fields.flex_1().min_w_0())
                    .child(preview),
            )
            .children(bar)
    }
}

#[cfg(test)]
mod tests {
    use super::{hex, read_hex};

    #[test]
    fn a_colour_or_none() {
        assert_eq!((read_hex(" "), read_hex("#0000ff"), read_hex("0000F")), (Some(None), Some(Some(255)), None));
        assert_eq!((hex(None), hex(Some(255))), (String::new(), "#0000FF".into()));
        assert_eq!(read_hex(&hex(Some(0))), Some(Some(0)), "black is a colour");
    }
}
