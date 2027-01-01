//! One role: how it looks, what it allows, who has it.

use super::{
    is_official, permissions, role_colors,
    roles::is_editable,
};
use crate::{
    bridge::follow,
    i18n::{Translate, manage as t},
    images,
    manage::{
        choose,
        draft::{self, Draft, Drafted},
        permissions::Scope,
        pictures::{self, Picture},
        widgets::{Loaded, OnClick, PictureField, card, concerns, field_gap, hint, person},
    },
    menus, popups,
    shared::{AppExt, act_then},
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use turbocord_core::{
    Key, Snowflake,
    client::{MemberQuery, RoleEdit},
};
use turbocord_model::{Member, Permissions, Role};
use turbocord_ui::{
    UiExt,
    base::IconBtn,
    controls::{Emphasis, SearchBox, button, segmented, switch, text_field},
    icons::{Glyph, icon},
    page::{EmptyState, SettingRow, setting_group},
    theme::{ColorRole, Type, TypeExt, color},
};

/// The colours Discord offers, light ones then dark ones.
pub(super) const COLORS: [u32; 20] = [
    0x1a_bc9c, 0x2e_cc71, 0x34_98db, 0x9b_59b6, 0xe9_1e63, 0xf1_c40f, 0xe6_7e22, 0xe7_4c3c, 0x95_a5a6, 0x60_7d8b,
    0x11_806a, 0x1f_8b4c, 0x20_6694, 0x71_368a, 0xad_1457, 0xc2_7c0e, 0xa8_4300, 0x99_2d22, 0x97_9c9f, 0x54_6e7a,
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Display,
    Permissions,
    Members,
}

/// What stands before the name of the role.
#[derive(Clone)]
enum Mark {
    Picture(Picture),
    Emoji(String),
    Nothing,
}

pub struct Editor {
    guild: Key,
    known: Role,
    tab: Tab,
    name: Entity<InputState>,
    hex: Entity<InputState>,
    rgb: u32,
    /// The other colours, where there can be several.
    pub(super) shades: role_colors::Shades,
    hoist: bool,
    mentionable: bool,
    /// `None` leaves what the server has.
    mark: Option<Mark>,
    permissions: Permissions,
    search: Entity<InputState>,
    members: Loaded<Vec<Member>>,
    draft: Draft,
    _subscriptions: Vec<Subscription>,
}

pub(super) fn hex(rgb: u32) -> String {
    if rgb == 0 { String::new() } else { format!("#{rgb:06X}") }
}

/// `#RRGGBB` or `RRGGBB`; nothing at all is no colour.
pub(super) fn parse_hex(text: &str) -> Option<u32> {
    let digits = text.trim().trim_start_matches('#');
    match digits.len() {
        0 => Some(0),
        6 => u32::from_str_radix(digits, 16).ok(),
        _ => None,
    }
}

impl Editor {
    pub fn new(guild: Key, id: Snowflake, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let known = cx.core().read(|s| s.guild(guild).and_then(|g| g.role(id).cloned())).unwrap_or_default();
        let name = cx.new(|cx| InputState::new(window, cx).default_value(known.name.clone()));
        let code = cx.new(|cx| InputState::new(window, cx).default_value(hex(known.color)));
        let placeholder = cx.t(t::SEARCH_PERMISSIONS);
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let subscriptions = vec![
            cx.subscribe(&name, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.subscribe(&code, |this, code, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && let Some(rgb) = parse_hex(&code.read(cx).value())
                {
                    this.rgb = rgb;
                    cx.notify();
                }
            }),
            follow(cx, move |this, batch, cx| {
                if concerns(batch, guild) {
                    this.refresh(cx);
                }
            }),
        ];
        let everyone = id == guild.id;
        Self {
            guild,
            tab: if everyone { Tab::Permissions } else { Tab::Display },
            name,
            hex: code,
            rgb: known.color,
            shades: role_colors::Shades::new(&known, window, cx),
            hoist: known.hoist,
            mentionable: known.mentionable,
            mark: None,
            permissions: known.permissions,
            known,
            search,
            members: Loaded::Waiting,
            draft: Draft::default(),
            _subscriptions: subscriptions,
        }
    }

    pub fn role(&self) -> Snowflake {
        self.known.id
    }

    pub(super) fn rgb(&self) -> u32 {
        self.rgb
    }

    /// The name as it is being typed.
    pub(super) fn title(&self, cx: &App) -> SharedString {
        self.name.read(cx).value().clone()
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let id = self.known.id;
        let new = cx.core().read(|s| s.guild(self.guild).and_then(|g| g.role(id).cloned()));
        if let Some(new) = new
            && self.edit(cx).is_none()
        {
            (self.rgb, self.hoist, self.mentionable) = (new.color, new.hoist, new.mentionable);
            (self.permissions, self.mark, self.known) = (new.permissions, None, new);
            self.shades.reset(&self.known);
        }
        cx.notify();
    }

    fn edit(&self, cx: &App) -> Option<RoleEdit> {
        let known = &self.known;
        let name = self.name.read(cx).value().trim().to_owned();
        let (icon, emoji) = match &self.mark {
            None => (None, None),
            Some(Mark::Picture(picture)) => (picture.data().map(Some), None),
            Some(Mark::Emoji(emoji)) => (None, Some(Some(emoji.clone()))),
            Some(Mark::Nothing) => {
                (known.icon.is_some().then_some(None), known.unicode_emoji.is_some().then_some(None))
            }
        };
        let (color, colors) = self.shades.change(known, self.rgb);
        let edit = RoleEdit {
            name: (known.id != self.guild.id && name != known.name).then_some(name),
            permissions: (self.permissions != known.permissions).then_some(self.permissions),
            color,
            colors,
            hoist: (self.hoist != known.hoist).then_some(self.hoist),
            mentionable: (self.mentionable != known.mentionable).then_some(self.mentionable),
            icon,
            unicode_emoji: emoji,
        };
        let changed = edit.name.is_some()
            || edit.permissions.is_some()
            || edit.color.is_some()
            || edit.colors.is_some()
            || edit.hoist.is_some()
            || edit.mentionable.is_some()
            || edit.icon.is_some()
            || edit.unicode_emoji.is_some();
        changed.then_some(edit)
    }

    fn show(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        if tab == Tab::Members {
            self.load(cx);
        }
        cx.notify();
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let (core, guild) = (cx.core().clone(), self.guild);
        let query = MemberQuery { role: Some(self.known.id), ..Default::default() };
        cx.spawn(async move |this, cx| {
            let mut all = Vec::new();
            let mut query = query;
            // A role with more people than that is managed from the list of members.
            const PAGES: usize = 5;
            let mut result = Ok(());
            for _ in 0..PAGES {
                match core.browse_members(guild, query.clone()).await {
                    Ok(page) => {
                        let role = query.role;
                        // Servers without this search list everyone.
                        let holders = page.members.into_iter().filter(|m| role.is_some_and(|r| m.roles.contains(&r)));
                        let last = all.len();
                        all.extend(holders);
                        query.after = super::members::cursor(all.last());
                        if !page.has_more || all.len() == last {
                            break;
                        }
                    }
                    Err(e) => {
                        result = Err(e);
                        break;
                    }
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.members = Loaded::from(result.map(|()| all), cx);
                cx.notify();
            });
        })
        .detach();
    }

    // ---- Display ----

    fn display(&self, locked: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let m = *cx.ui().metrics();
        let swatch = |i: usize, rgb: u32, cx: &mut Context<Self>| {
            let chosen = self.rgb == rgb;
            let side = if m.list_row < 40.0 { 24.0 } else { 32.0 };
            div()
                .id(("color", i))
                .role(gpui_kit::Role::Button)
                .aria_label(if rgb == 0 { cx.t(t::NONE) } else { hex(rgb).into() })
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(side))
                .rounded(cx.ui().radius(8.0))
                .bg(if rgb == 0 { Hsla::from(color(ColorRole::ON_SURFACE_VARIANT)) } else { gpui_kit::rgb(rgb).into() })
                .text_color(gpui_kit::rgb(0xff_ffff))
                .when(!locked, |d| {
                    d.cursor_pointer().on_click(cx.listener(move |this, _, window, cx| {
                        this.rgb = rgb;
                        this.hex.update(cx, |h, cx| h.set_value(hex(rgb), window, cx));
                        cx.notify();
                    }))
                })
                .when(chosen, |d| d.child(icon(Glyph::Check, px(side * 0.6))))
        };
        let swatches: Vec<_> = std::iter::once(0).chain(COLORS).enumerate().map(|(i, c)| swatch(i, c, cx)).collect();
        let colors = div()
            .flex()
            .flex_col()
            .gap(px(m.gap * 1.5))
            .child(div().flex().flex_wrap().gap(px(8.0)).children(swatches))
            .child(
                div().w(px(220.0)).child(
                    text_field("hex", &self.hex, cx.t(t::CUSTOM_COLOR), cx)
                        .disabled(locked)
                        .error(parse_hex(&self.hex.read(cx).value()).is_none()),
                ),
            );
        let toggle = |id, label, on, set: fn(&mut Self, bool), cx: &mut Context<Self>| {
            switch(
                id,
                cx.t(label),
                on,
                cx.listener(move |this, on: &bool, _, cx| {
                    set(this, *on);
                    cx.notify();
                }),
            )
            .disabled(locked)
        };
        let hoist = toggle("hoist", t::HOIST, self.hoist, |this, on| this.hoist = on, cx);
        let mention = toggle("mentionable", t::MENTIONABLE, self.mentionable, |this, on| this.mentionable = on, cx);
        let shades = role_colors::row(self, self.guild, &self.known, locked, cx);
        vec![
            text_field("name", &self.name, cx.t(t::ROLE_NAME), cx).max_length(100).disabled(locked).into_any_element(),
            setting_group(
                None,
                [
                    SettingRow::new(cx.t(t::ROLE_COLOR))
                        .detail(cx.t(t::ROLE_COLOR_D))
                        .control(colors)
                        .below()
                        .into_any_element(),
                ]
                .into_iter()
                .chain(shades)
                .chain([
                    SettingRow::new(cx.t(t::ROLE_ICON))
                        .detail(cx.t(t::ROLE_ICON_D))
                        .control(self.mark(locked, cx))
                        .into_any_element(),
                    SettingRow::new(cx.t(t::HOIST)).control(hoist).into_any_element(),
                    SettingRow::new(cx.t(t::MENTIONABLE))
                        .detail(cx.t(t::MENTIONABLE_D))
                        .control(mention)
                        .into_any_element(),
                ]),
                cx,
            )
            .into_any_element(),
        ]
    }

    fn pick(&mut self, files: Option<Vec<std::path::PathBuf>>, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let done = move |picture: Picture, _: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                this.mark = Some(Mark::Picture(picture));
                cx.notify();
            });
        };
        match files {
            Some(files) => pictures::read(files.into_iter().take(1).collect(), pictures::ROLE, window, cx, done),
            None => pictures::pick(pictures::ROLE, false, window, cx, done),
        }
    }

    fn mark(&self, locked: bool, cx: &mut Context<Self>) -> AnyElement {
        const SIDE: f32 = 48.0;
        let emoji = match &self.mark {
            Some(Mark::Emoji(emoji)) => Some(emoji.clone()),
            None => self.known.unicode_emoji.clone(),
            _ => None,
        };
        let source = match &self.mark {
            Some(Mark::Picture(picture)) => Some(picture.preview.clone()),
            None => cx.core().read(|s| images::role_icon(s.instance(self.guild.instance)?, &self.known, SIDE)),
            _ => None,
        };
        if locked {
            return match emoji {
                Some(emoji) => turbocord_ui::base::emoji_glyph(emoji, 32.0, cx).into_any_element(),
                None => div().into_any_element(),
            };
        }
        let has = emoji.is_some() || source.is_some();
        let clear = |this: &mut Self, cx: &mut Context<Self>| {
            this.mark = Some(Mark::Nothing);
            cx.notify();
        };
        let (this, dropped, cleared) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
        let field = match emoji {
            Some(emoji) => {
                div().flex().items_center().child(turbocord_ui::base::emoji_glyph(emoji, SIDE * 0.8, cx)).child(
                    IconBtn::new("clear", Glyph::Close, cx.t(t::REMOVE))
                        .on_click(cx.listener(move |this, _, _, cx| clear(this, cx))),
                )
            }
            None => {
                let field = PictureField {
                    source,
                    letters: "".into(),
                    width: SIDE,
                    height: SIDE,
                    radius: cx.ui().radius(12.0),
                };
                field.render(
                    "icon",
                    cx.t(t::CHOOSE_PICTURE),
                    cx,
                    move |_, window, cx| _ = this.update(cx, |this, cx| this.pick(None, window, cx)),
                    move |files, window, cx| _ = dropped.update(cx, |this, cx| this.pick(Some(files), window, cx)),
                    has.then(|| -> OnClick {
                        Box::new(move |_, _, cx| _ = cleared.update(cx, |this, cx| clear(this, cx)))
                    }),
                )
            }
        };
        let choose = button("emoji", cx.t(t::CHOOSE_EMOJI), Emphasis::Tonal, cx).on_click(cx.listener(
            |_, e: &ClickEvent, window, cx| {
                let this = cx.weak_entity();
                popups::emoji::pick_standard(e.position(), window, cx, move |emoji, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.mark = Some(Mark::Emoji(emoji));
                        cx.notify();
                    });
                });
            },
        ));
        div().flex().items_center().gap(px(12.0)).child(field).child(choose).into_any_element()
    }

    // ---- Permissions ----

    fn permission_list(&self, locked: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let m = *cx.ui().metrics();
        let official = is_official(self.guild, cx);
        let voice = official
            || cx.core().read(|s| s.guild(self.guild).is_some_and(|g| g.channels.values().any(|c| c.kind.is_voice())));
        let scope = Scope { channel: None, official, voice };
        // Nobody can give or take what they do not have.
        let owned = permissions(self.guild, cx);
        let query = self.search.read(cx).value().to_string();
        let mut parts = vec![
            div()
                .flex()
                .items_center()
                .gap(px(m.gap))
                .child(div().flex_1().min_w_0().child(SearchBox::new("search", &self.search)))
                .child(
                    button("clear-all", cx.t(t::CLEAR_PERMISSIONS), Emphasis::Text, cx)
                        .disabled(locked || (self.permissions & owned).is_empty())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            // What we do not have ourselves stays as it is.
                            this.permissions -= owned;
                            cx.notify();
                        })),
                )
                .into_any_element(),
        ];
        let groups = scope.groups(&query, cx.lang());
        if groups.is_empty() {
            parts.push(EmptyState::new(Glyph::Search, cx.t(t::NOTHING_FOUND)).into_any_element());
        }
        for (title, entries) in groups {
            let rows: Vec<_> = entries
                .into_iter()
                .map(|entry| {
                    let bit = entry.bit;
                    let toggle = switch(
                        ("permission", bit.bits()),
                        cx.t(entry.name),
                        self.permissions.contains(bit),
                        cx.listener(move |this, on: &bool, _, cx| {
                            this.permissions.set(bit, *on);
                            cx.notify();
                        }),
                    )
                    .disabled(locked || !owned.contains(bit));
                    SettingRow::new(cx.t(entry.name)).detail(cx.t(entry.detail)).control(toggle).into_any_element()
                })
                .collect();
            parts.push(setting_group(Some(cx.t(title)), rows, cx).into_any_element());
        }
        parts
    }

    // ---- Members ----

    fn add(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let (guild, role, this) = (self.guild, self.known.id, cx.weak_entity());
        choose::person(guild, None, at, window, cx, move |user, _, cx| {
            let this = this.clone();
            act_then(
                cx,
                |core| async move { core.add_role(guild, user, role).await },
                move |(), cx| _ = this.update(cx, |this, cx| this.load(cx)),
            );
        });
    }

    fn holders(&self, locked: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut parts = Vec::new();
        if !locked && !self.known.managed {
            let add = button("add", cx.t(t::ADD_MEMBERS), Emphasis::Tonal, cx)
                .on_click(cx.listener(|this, e: &ClickEvent, window, cx| this.add(e.position(), window, cx)));
            parts.push(div().flex().justify_end().child(add).into_any_element());
        }
        if let Some(waiting) = self.members.placeholder(cx.listener(|this, _, _, cx| this.load(cx)), cx) {
            parts.push(waiting);
            return parts;
        }
        let members = self.members.ready().map(Vec::as_slice).unwrap_or_default();
        if members.is_empty() {
            parts.push(EmptyState::new(Glyph::Members, cx.t(t::NO_ROLE_MEMBERS)).into_any_element());
        }
        let (guild, role) = (self.guild, self.known.id);
        for member in members {
            let Some(user) = &member.user else { continue };
            let id = user.id;
            let name = member.nick.clone().unwrap_or_else(|| user.display_name().to_owned());
            let remove = (!locked && !self.known.managed).then(|| {
                IconBtn::new(("remove", id.0), Glyph::Close, cx.t(t::REMOVE_FROM_ROLE)).on_click(cx.listener(
                    move |_, _, _, cx| {
                        let this = cx.weak_entity();
                        act_then(
                            cx,
                            |core| async move { core.remove_role(guild, id, role).await },
                            move |(), cx| {
                                let _ = this.update(cx, |this, cx| {
                                    if let Some(all) = this.members.ready_mut() {
                                        all.retain(|m| m.id() != Some(id));
                                    }
                                    cx.notify();
                                });
                            },
                        );
                    },
                ))
            });
            let met = user.clone();
            let detail = Some(user.username.clone().into());
            let row = card(cx)
                .child(person(guild.instance, Some(guild.id), user, name, None, detail, cx))
                .children(remove)
                .on_mouse_down(MouseButton::Right, move |e, window, cx| {
                    menus::user::open_known(guild, met.clone(), e.position, window, cx);
                });
            parts.push(row.into_any_element());
        }
        parts
    }
}

impl Drafted for Editor {
    fn draft(&mut self) -> &mut Draft {
        &mut self.draft
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(edit), guild, id) = (self.edit(cx), self.guild, self.known.id) else { return };
        draft::run(
            self,
            window,
            cx,
            |core| async move { core.edit_role(guild, id, edit).await },
            |this, new, window, cx| {
                this.known = new;
                this.reset(window, cx);
            },
        );
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.known.clone();
        self.name.update(cx, |n, cx| n.set_value(known.name.clone(), window, cx));
        self.hex.update(cx, |h, cx| h.set_value(hex(known.color), window, cx));
        (self.rgb, self.hoist, self.mentionable) = (known.color, known.hoist, known.mentionable);
        (self.permissions, self.mark) = (known.permissions, None);
        self.shades.reset(&self.known);
        cx.notify();
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let dirty = self.edit(cx).is_some();
        let bar = draft::bar(self, dirty, window, cx);
        let locked = !is_editable(self.guild, &self.known, cx);
        let everyone = self.known.id == self.guild.id;
        let tabs = (!everyone).then(|| {
            let count = self.members.ready().map_or_else(|| "…".to_owned(), |m| m.len().to_string());
            let members = match self.members {
                Loaded::Ready(_) => t::role_members(cx.lang(), count).into(),
                _ => cx.t(t::MEMBERS),
            };
            let this = cx.weak_entity();
            segmented(
                "tabs",
                self.known.name.clone(),
                [
                    ("display".into(), cx.t(t::ROLE_DISPLAY)),
                    ("permissions".into(), cx.t(t::ROLE_PERMISSIONS)),
                    ("members".into(), members),
                ],
                match self.tab {
                    Tab::Display => "display",
                    Tab::Permissions => "permissions",
                    Tab::Members => "members",
                },
                move |tab: &SharedString, _: &mut Window, cx: &mut App| {
                    let tab = match tab.as_ref() {
                        "display" => Tab::Display,
                        "permissions" => Tab::Permissions,
                        _ => Tab::Members,
                    };
                    let _ = this.update(cx, |this, cx| this.show(tab, cx));
                },
                cx,
            )
        });
        let (guild, id) = (self.guild, self.known.id);
        let title = div()
            .flex()
            .items_center()
            .gap(px(m.gap))
            .child(div().flex_1().min_w_0().truncate().type_scale(Type::Title).child(if everyone {
                cx.t(t::EVERYONE_ROLE)
            } else {
                self.known.name.clone().into()
            }))
            .when(!everyone, |d| {
                d.child(
                    IconBtn::new("more", Glyph::MoreVert, cx.t(crate::i18n::menus::MORE))
                        .on_click(move |e, window, cx| menus::role::open(guild, id, e.position(), window, cx)),
                )
            });
        let note = if self.known.managed {
            Some(t::MANAGED_ROLE)
        } else if locked {
            Some(t::ROLE_LOCKED)
        } else {
            None
        };
        let content = match self.tab {
            Tab::Display => self.display(locked, cx),
            Tab::Permissions => self.permission_list(locked, cx),
            Tab::Members => self.holders(locked, cx),
        };
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(field_gap(cx))
            .pb(px(72.0))
            .child(title)
            .children(note.map(|n| hint(cx.t(n))))
            .children(tabs)
            .children(content)
            .children(bar)
    }
}

#[cfg(test)]
mod tests {
    use super::{hex, parse_hex};

    #[test]
    fn colours_in_words() {
        assert_eq!(
            (parse_hex(" #5865f2 "), parse_hex("5865F2"), parse_hex("")),
            (Some(0x58_65f2), Some(0x58_65f2), Some(0))
        );
        assert_eq!((parse_hex("#58"), parse_hex("#zzzzzz")), (None, None));
        assert_eq!((hex(0), hex(0xff)), (String::new(), "#0000FF".to_owned()));
    }
}
