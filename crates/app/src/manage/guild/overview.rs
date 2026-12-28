//! Name, pictures, system messages, default notifications.

use super::{is_official, owns};
use crate::{
    bridge::follow,
    i18n::{Translate, manage as t},
    images,
    manage::{
        choose::{self, Choice, Look},
        draft::{self, Draft, Drafted},
        pictures::{self, Picture},
        widgets::{PictureField, concerns, hint, select},
    },
    shared::AppExt,
};
use gpui_kit::{
    base::input::{InputEvent, InputState, TextareaState},
    prelude::*,
    *,
};
use turbocord_core::{Key, Snowflake, client::GuildEdit};
use turbocord_model::{ChannelKind, Guild, NotificationLevel};
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, button, segmented, switch, text_area, text_field},
    icons::Glyph,
    page::{SettingRow, setting_group},
    theme::{Type, TypeExt},
};

/// The feature that puts a guild in the directory of a self-hosted server.
const LISTED: &str = "DISCOVERABLE";

pub struct Overview {
    guild: Key,
    known: Guild,
    name: Entity<InputState>,
    description: Entity<TextareaState>,
    /// A new picture, or `Some(None)` to have none.
    icon: Option<Option<Picture>>,
    banner: Option<Option<Picture>>,
    system: Option<Snowflake>,
    level: NotificationLevel,
    listed: bool,
    draft: Draft,
    _subscriptions: Vec<Subscription>,
}

impl Overview {
    pub fn new(guild: Key, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let known = cx.core().read(|s| s.guild(guild).map(|g| g.info.clone())).unwrap_or_default();
        let name = cx.new(|cx| InputState::new(window, cx).default_value(known.name.clone()));
        let description = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 6));
        let text = known.description.clone().unwrap_or_default();
        description.update(cx, |d, cx| d.set_value(text, window, cx));
        let subscriptions = vec![
            cx.subscribe(&name, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.subscribe(&description, |_, _, _: &InputEvent, cx| cx.notify()),
            follow(cx, move |this, batch, cx| {
                if concerns(batch, guild) {
                    this.refresh(cx);
                }
            }),
        ];
        let mut this = Self {
            guild,
            known: Guild::default(),
            name,
            description,
            icon: None,
            banner: None,
            system: None,
            level: NotificationLevel::All,
            listed: false,
            draft: Draft::default(),
            _subscriptions: subscriptions,
        };
        this.adopt(known);
        this
    }

    /// Shows what the server has, but for the text fields.
    fn adopt(&mut self, guild: Guild) {
        self.system = guild.system_channel_id;
        self.level = guild.default_message_notifications.unwrap_or(NotificationLevel::All);
        self.listed = guild.features.iter().any(|f| f == LISTED);
        (self.icon, self.banner) = (None, None);
        self.known = guild;
    }

    /// Changes made elsewhere show, unless something is being changed here.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(new) = cx.core().read(|s| s.guild(self.guild).map(|g| g.info.clone())) else { return };
        if self.edit(cx).is_none() {
            self.adopt(new);
        }
        cx.notify();
    }

    /// What differs from the server.
    fn edit(&self, cx: &App) -> Option<GuildEdit> {
        let known = &self.known;
        let name = self.name.read(cx).value().trim().to_owned();
        let text = self.description.read(cx).value().trim().to_owned();
        let listed = known.features.iter().any(|f| f == LISTED);
        let picture = |change: &Option<Option<Picture>>, had: bool| match change {
            Some(Some(picture)) => picture.data().map(Some),
            Some(None) if had => Some(None),
            _ => None,
        };
        let edit = GuildEdit {
            name: (name != known.name).then_some(name),
            description: (text != known.description.as_deref().unwrap_or_default())
                .then(|| Some(text).filter(|t| !t.is_empty())),
            icon: picture(&self.icon, known.icon.is_some()),
            banner: picture(&self.banner, known.banner.is_some()),
            system_channel_id: (self.system != known.system_channel_id).then_some(self.system),
            default_message_notifications: (Some(self.level) != known.default_message_notifications)
                .then(|| self.level.code()),
            features: (self.listed != listed).then(|| {
                let others = known.features.iter().filter(|f| *f != LISTED).cloned();
                others.chain(self.listed.then(|| LISTED.to_owned())).collect()
            }),
            ..Default::default()
        };
        let changed = edit.name.is_some()
            || edit.description.is_some()
            || edit.icon.is_some()
            || edit.banner.is_some()
            || edit.system_channel_id.is_some()
            || edit.default_message_notifications.is_some()
            || edit.features.is_some();
        changed.then_some(edit)
    }

    fn pick(
        &mut self,
        banner: bool,
        files: Option<Vec<std::path::PathBuf>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.weak_entity();
        let shape = if banner { pictures::GUILD_BANNER } else { pictures::AVATAR };
        let done = move |picture: Picture, _: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                *(if banner { &mut this.banner } else { &mut this.icon }) = Some(Some(picture));
                cx.notify();
            });
        };
        match files {
            Some(files) => pictures::read(files.into_iter().take(1).collect(), shape, window, cx, done),
            None => pictures::pick(shape, false, window, cx, done),
        }
    }

    fn clear(&mut self, banner: bool, cx: &mut Context<Self>) {
        *(if banner { &mut self.banner } else { &mut self.icon }) = Some(None);
        cx.notify();
    }

    fn pictures(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (icon, banner) = cx.core().read(|s| {
            let Some(instance) = s.instance(self.guild.instance) else { return (None, None) };
            let banner = instance.config.endpoints.cdn().guild_banner(&self.known, 640, false).map(Into::into);
            (images::guild_icon(instance, &self.known, 96.0), banner)
        });
        let shown = |change: &Option<Option<Picture>>, known| match change {
            Some(new) => new.as_ref().map(|p| p.preview.clone()),
            None => known,
        };
        let field = |banner: bool, id, label, source, (width, height, radius)| {
            let has = matches!(&source, Some(_));
            let (this, dropped, cleared) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
            PictureField { source, letters: self.known.name.clone().into(), width, height, radius }.render(
                id,
                label,
                cx,
                move |_, window, cx| _ = this.update(cx, |this, cx| this.pick(banner, None, window, cx)),
                move |files, window, cx| _ = dropped.update(cx, |this, cx| this.pick(banner, Some(files), window, cx)),
                has.then(|| -> Box<dyn Fn(&ClickEvent, &mut Window, &mut App)> {
                    Box::new(move |_, _, cx| _ = cleared.update(cx, |this, cx| this.clear(banner, cx)))
                }),
            )
        };
        let (big, radius) = (96.0, cx.ui().radius(96.0 * 0.3));
        let icon = field(false, "icon", cx.t(t::CHANGE_ICON), shown(&self.icon, icon), (big, big, radius));
        let wide = field(
            true,
            "banner",
            cx.t(t::CHANGE_BANNER),
            shown(&self.banner, banner),
            (big * 16.0 / 9.0, big, cx.ui().radius(16.0)),
        );
        let column = |title, field: Div| {
            div().flex().flex_col().gap(px(6.0)).child(div().type_scale(Type::Label).child(cx.t(title))).child(field)
        };
        div()
            .flex()
            .flex_wrap()
            .items_end()
            .gap(px(24.0))
            .child(column(t::ICON, icon))
            .child(column(t::BANNER, wide))
            .child(hint(cx.t(t::ICON_HINT)).flex_1().min_w(px(180.0)))
    }

    fn choose_system(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let (guild, this) = (self.guild, cx.weak_entity());
        let list = move |cx: &App| {
            let none = Choice::new(0, cx.t(t::NO_SYSTEM), Look::Glyph(Glyph::Close));
            let text = |kind| matches!(kind, ChannelKind::Text | ChannelKind::Announcement);
            std::iter::once(none).chain(choose::channels(guild, text, cx)).collect()
        };
        choose::open(at, list, window, cx, move |id, _, cx| {
            let _ = this.update(cx, |this, cx| {
                this.system = Some(Snowflake(id)).filter(|id| id.0 != 0);
                cx.notify();
            });
        });
    }
}

impl Drafted for Overview {
    fn draft(&mut self) -> &mut Draft {
        &mut self.draft
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(edit), guild) = (self.edit(cx), self.guild) else { return };
        draft::run(
            self,
            window,
            cx,
            |core| async move { core.edit_guild(guild, edit).await },
            |this, new, window, cx| {
                // The event that tells everyone comes too, but not always first.
                this.known = Guild { roles: Vec::new(), emojis: Vec::new(), ..new };
                this.reset(window, cx);
            },
        );
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.known.clone();
        self.name.update(cx, |n, cx| n.set_value(known.name.clone(), window, cx));
        let text = known.description.clone().unwrap_or_default();
        self.description.update(cx, |d, cx| d.set_value(text, window, cx));
        self.adopt(known);
        cx.notify();
    }
}

impl Render for Overview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let dirty = self.edit(cx).is_some();
        let bar = draft::bar(self, dirty, window, cx);
        let guild = self.guild;
        let owner = cx.core().read(|s| {
            let user = s.user(guild.with(s.guild(guild)?.info.owner_id?))?;
            Some(s.display_name(guild, user).to_owned())
        });
        let system = match self.system {
            Some(id) => {
                let name = cx.core().read(|s| s.channel_name(guild.with(id)));
                Choice::new(id.0, name, Look::Glyph(Glyph::Text))
            }
            None => Choice::new(0, cx.t(t::NO_SYSTEM), Look::Glyph(Glyph::Close)),
        };
        let level = if self.level == NotificationLevel::Mentions { "mentions" } else { "all" };
        let levels = segmented(
            "level",
            cx.t(t::DEFAULT_NOTIFICATIONS),
            [("all".into(), cx.t(t::ALL_MESSAGES)), ("mentions".into(), cx.t(t::ONLY_MENTIONS))],
            level,
            {
                let this = cx.weak_entity();
                move |value: &SharedString, _: &mut Window, cx: &mut App| {
                    let only = value.as_ref() == "mentions";
                    let _ = this.update(cx, |this, cx| {
                        this.level = if only { NotificationLevel::Mentions } else { NotificationLevel::All };
                        cx.notify();
                    });
                }
            },
            cx,
        );
        let mut rows = vec![
            SettingRow::new(cx.t(t::SYSTEM_CHANNEL))
                .detail(cx.t(t::SYSTEM_CHANNEL_D))
                .control(select("system", &system, cx).w(px(240.0)).on_click(
                    cx.listener(|this, e: &ClickEvent, window, cx| this.choose_system(e.position(), window, cx)),
                ))
                .into_any_element(),
            SettingRow::new(cx.t(t::DEFAULT_NOTIFICATIONS))
                .detail(cx.t(t::DEFAULT_NOTIFICATIONS_D))
                .control(levels)
                .below()
                .into_any_element(),
        ];
        // On official Discord being listed takes an application on its site.
        if !is_official(guild, cx) {
            let listed = switch(
                "listed",
                cx.t(t::LISTED),
                self.listed,
                cx.listener(|this, on: &bool, _, cx| {
                    this.listed = *on;
                    cx.notify();
                }),
            );
            rows.push(SettingRow::new(cx.t(t::LISTED)).detail(cx.t(t::LISTED_D)).control(listed).into_any_element());
        }
        let ownership = owns(guild, cx).then(|| {
            let row = SettingRow::new(cx.t(t::TRANSFER)).detail(cx.t(t::TRANSFER_D)).control(
                button("transfer", cx.t(t::TRANSFER), Emphasis::Outlined, cx)
                    .on_click(move |e, window, cx| super::transfer(guild, e.position(), window, cx)),
            );
            setting_group(Some(cx.t(t::OWNER)), [row.into_any_element()], cx)
        });
        let owner = owner
            .filter(|_| ownership.is_none())
            .map(|name| setting_group(None, [SettingRow::new(cx.t(t::OWNER)).detail(name).into_any_element()], cx));
        div()
            .flex()
            .flex_col()
            .gap(px(m.padding * 1.25))
            // Room for the bar of unsaved changes.
            .pb(px(72.0))
            .child(self.pictures(cx))
            .child(text_field("name", &self.name, cx.t(t::NAME), cx).max_length(100))
            .child(
                text_area("description", &self.description, cx.t(t::DESCRIPTION), cx)
                    .supporting_text(cx.t(t::DESCRIPTION_HINT)),
            )
            .child(setting_group(None, rows, cx))
            .children(ownership)
            .children(owner)
            .children(bar)
    }
}
