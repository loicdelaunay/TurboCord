//! Pages for what does not appear in the main window at rest.

use crate::data::{self, picture, shared};
use crate::{Gallery, Page};
use gpui_kit::{prelude::*, *};
use std::rc::Rc;
use turbocord_ui::base::{IconBtn, Tone, emoji_glyph};
use turbocord_ui::content::{ImageActions, ImageGrid, MediaItem};
use turbocord_ui::controls::{Emphasis, button, chip, segmented, slider, switch, text_field};
use turbocord_ui::devtools::{NetEntry, NetStatus, NetworkTable, PerfOverlay};
use turbocord_ui::emoji::Lang;
use turbocord_ui::icons::Glyph;
use turbocord_ui::markdown::{self, parse};
use turbocord_ui::media::Fit;
use turbocord_ui::message::MessageRow;
use turbocord_ui::meter::LevelMeter;
use turbocord_ui::overlay::{
    Banner, BannerKind, Menu, MenuEntry, OverlayPanel, at_the_bottom, bottom_sheet, confirm_dialog, popup_at, snackbar,
};
use turbocord_ui::page::{
    EmptyState, NavEntry, SearchPanel, SearchStatus, SettingRow, SettingsPage, message_skeletons, row_skeletons,
    search_result, setting_group,
};
use turbocord_ui::picker::{
    CustomEmoji, EmojiChoice, EmojiPicker, EmojiSection, PickerFrame, TileGrid, TileItem, emoji_picker_size,
};
use turbocord_ui::theme::{ColorRole, Type, TypeExt, color};
use turbocord_ui::{Label, UiExt};

pub fn emoji_picker(window: &mut Window, cx: &mut Context<Gallery>) -> Entity<EmojiPicker> {
    let emoji = (1..14u64)
        .map(|id| CustomEmoji {
            id,
            name: format!("cat_{id}").into(),
            image: picture("emoji", id as u32, 96, 96),
            locked: (id % 5 == 0).then(|| "Needs a role".into()),
        })
        .collect();
    let section = EmojiSection { title: "Rust France".into(), icon: Some(picture("photo", 3, 64, 64)), emoji };
    let recent = ["👍", "🎉", "❤️", "😂"].map(|e| EmojiChoice::Unicode(shared(e))).into();
    let picker = cx.new(|cx| EmojiPicker::new(vec![section], recent, 3, window, cx));
    cx.subscribe(&picker, |_, _, event, _| println!("{event:?}")).detach();
    picker
}

fn menu_entries(cx: &App) -> Vec<MenuEntry> {
    let entry = |label: SharedString, glyph| MenuEntry::new(label, |_, _| {}).icon(glyph);
    vec![
        entry(cx.tr(Label::React), Glyph::AddReaction),
        entry("Edit".into(), Glyph::Edit).detail("E"),
        entry("Reply".into(), Glyph::Reply).detail("R"),
        entry("Forward".into(), Glyph::Forward).disabled(true),
        MenuEntry::submenu(
            "Notifications",
            ["15 min", "1 h", "8 h"].map(|label| MenuEntry::new(label, |_, _| {})).into(),
        )
        .icon(Glyph::Bell)
        .separated(),
        MenuEntry::new("Show embeds", |_, _| {}).checked(true),
        MenuEntry::slider("User volume", (0.4, 0.25, 0.025), "160%", "Back to 100%", |_, _, _| {}).icon(Glyph::Voice),
        entry(cx.tr(Label::Copy), Glyph::Copy).detail("Ctrl+C").separated(),
        entry("Delete message".into(), Glyph::Delete).danger(),
    ]
}

fn toggle(i: usize, cx: &mut Context<Gallery>) -> impl Fn(&bool, &mut Window, &mut App) + 'static + use<> {
    let view = cx.entity();
    move |on, _, cx| {
        view.update(cx, |this, cx| {
            this.toggles[i] = *on;
            cx.notify();
        });
    }
}

impl Gallery {
    /// What floats over the chat on some pages.
    pub fn over(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let back = |cx: &mut Context<Self>| {
            let view = cx.entity();
            move |_: &mut Window, cx: &mut App| {
                view.update(cx, |this, cx| {
                    this.page = Page::Chat;
                    cx.notify();
                });
            }
        };
        match self.page {
            Page::Picker => {
                let corner = window.viewport_size();
                let position = point(corner.width - px(260.0), corner.height - px(90.0));
                let frame = PickerFrame::new("picker", emoji_picker_size(window, cx))
                    .pages(
                        vec![
                            (cx.tr(Label::Gif), Glyph::Gif),
                            (cx.tr(Label::Sticker), Glyph::Sticker),
                            (cx.tr(Label::Emoji), Glyph::Emoji),
                        ],
                        2,
                        |_, _, _| {},
                    )
                    .children(self.emoji.clone());
                vec![popup_at(position, Anchor::BottomRight, frame, back(cx)).into_any_element()]
            }
            Page::Menu => {
                let menu = Menu::new("menu", menu_entries(cx), back(cx)).header(
                    div()
                        .flex()
                        .justify_between()
                        .px(px(8.0))
                        .pb(px(4.0))
                        .children(["👍", "❤️", "😂", "🎉"].map(|e| emoji_glyph(e, 26.0, cx))),
                );
                vec![
                    menu.at(point(px(560.0), px(220.0))).into_any_element(),
                    div()
                        .absolute()
                        .inset_0()
                        .child(at_the_bottom(
                            snackbar("snackbar", "Message copied", |_, _| {})
                                .duration(gpui_kit_material::prelude::SnackbarDuration::Indefinite)
                                .action("Undo", |_, _, _| {}),
                        ))
                        .into_any_element(),
                ]
            }
            Page::Dialog => {
                let dialog = confirm_dialog(
                    "dialog",
                    "Delete this message?",
                    "It will disappear for everyone. This cannot be undone.",
                    ("Delete".into(), true, &cx.focus_handle()),
                    back(cx),
                    back(cx),
                    cx,
                );
                vec![dialog.into_any_element()]
            }
            Page::Sheet => {
                let view = cx.entity();
                let sheet = bottom_sheet(
                    "sheet",
                    "Channel actions",
                    self.sheet,
                    move |_, cx| {
                        view.update(cx, |this, cx| {
                            this.sheet = false;
                            cx.notify();
                        });
                    },
                    cx,
                );
                let rows = [("Mark as read", Glyph::MarkRead), ("Mute", Glyph::BellOff), ("Copy link", Glyph::Link)];
                vec![
                    sheet
                        .child(div().flex().flex_col().p(px(16.0)).gap(px(8.0)).children(rows.map(|(label, glyph)| {
                            div()
                                .flex()
                                .items_center()
                                .gap(px(12.0))
                                .type_scale(Type::Body)
                                .child(turbocord_ui::icons::icon(glyph, px(20.0)))
                                .child(label)
                        })))
                        .into_any_element(),
                ]
            }
            Page::Drawer => vec![
                OverlayPanel::new("drawer", px(320.0), true, back(cx))
                    .child(self.rail(cx))
                    .child(self.sidebar(cx))
                    .into_any_element(),
            ],
            _ => Vec::new(),
        }
    }

    pub fn settings(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity();
        let french = cx.ui().strings().lang() == Lang::French;
        let theme = cx.ui().theme().clone();
        let densities =
            [("super_compact", "Super compact"), ("compact", "Compact"), ("normal", "Normal"), ("large", "Large")]
                .map(|(k, v)| (k.into(), v.into()));
        let on_density = cx.listener(|this, density: &SharedString, window, cx| this.density(density, window, cx));
        let on_dark = cx.listener(|this, dark: &bool, window, cx| this.theme(|t| t.dark = *dark, window, cx));
        let on_french = cx.listener(|this, french: &bool, window, cx| {
            this.language(if *french { Lang::French } else { Lang::English }, window, cx);
        });
        let seeds = [0x5865F2, 0x386A20, 0xB3261E, 0x006A6A, 0xE8A317].map(|seed| {
            div()
                .id(("seed", seed as usize))
                .size(px(32.0))
                .rounded_full()
                .bg(rgb(seed))
                .cursor_pointer()
                .border_2()
                .border_color(if theme.seed == seed {
                    color(ColorRole::ON_SURFACE).into()
                } else {
                    transparent_black()
                })
                .on_click(cx.listener(move |this, _, window, cx| this.theme(|t| t.seed = seed, window, cx)))
        });
        let density = if self.density.is_empty() { "normal".into() } else { self.density.clone() };
        let appearance = [
            SettingRow::new("Dark theme").control(switch("dark", "Dark theme", theme.dark, on_dark)).into_any_element(),
            SettingRow::new("Colour")
                .detail("Every colour of the interface derives from this one.")
                .control(div().flex().gap(px(8.0)).children(seeds))
                .into_any_element(),
            SettingRow::new("Contrast")
                .below()
                .control(slider(&self.contrast, "Contrast", |v| format!("{v:.1}").into()))
                .into_any_element(),
            SettingRow::new("Density")
                .detail("Sizes of rows, text and images.")
                .below()
                .control(segmented("density", "Density", densities, density, on_density, cx))
                .into_any_element(),
        ];
        let meter = |id: &'static str, level, counts| {
            LevelMeter::new(id, "Microphone", level, counts).limit(0.4, "−42 dB").on_change(|_, _, _| ())
        };
        let behaviour = [
            SettingRow::new("Microphone")
                .detail("Silence, then a voice, on both sides of the mark.")
                .below()
                .control(div().children([meter("quiet", 0.25, false), meter("loud", 0.7, true)]))
                .into_any_element(),
            SettingRow::new("Français")
                .control(switch("french", "Français", french, on_french))
                .into_any_element(),
            SettingRow::new("Animate pictures only under the pointer")
                .detail("GIFs and animated emoji stay still otherwise. They never move while the window is in the background.")
                .control(switch("animate", "Animate", self.toggles[0], toggle(0, cx)))
                .into_any_element(),
            SettingRow::new("Developer mode")
                .control(switch("developer", "Developer mode", self.toggles[1], toggle(1, cx)))
                .into_any_element(),
        ];
        let account = [
            div()
                .py(px(12.0))
                .child(text_field("name", &self.name, "Instance", cx).supporting_text("The address of the server"))
                .into_any_element(),
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.0))
                .py(px(8.0))
                .child(button("save", "Save", Emphasis::Filled, cx))
                .child(button("test", "Test the connection", Emphasis::Tonal, cx))
                .child(button("more", "More", Emphasis::Outlined, cx))
                .child(button("cancel", "Cancel", Emphasis::Text, cx))
                .child(button("remove", "Remove", Emphasis::Danger, cx))
                .into_any_element(),
        ];
        let close = move |_: &mut Window, cx: &mut App| {
            view.update(cx, |this, cx| {
                this.page = Page::Chat;
                cx.notify();
            });
        };
        SettingsPage::new("settings", "Appearance", "appearance", &self.settings_scroll, |_, _, _| {}, close)
            .section(
                Some("User".into()),
                vec![
                    NavEntry::new("account", "My account", Glyph::Person),
                    NavEntry::new("instances", "Instances", Glyph::Dns),
                    NavEntry::new("privacy", "Privacy", Glyph::Shield),
                ],
            )
            .section(
                Some("Application".into()),
                vec![
                    NavEntry::new("appearance", "Appearance", Glyph::Palette),
                    NavEntry::new("notifications", "Notifications", Glyph::Bell),
                    NavEntry::new("keyboard", "Keyboard shortcuts", Glyph::Keyboard),
                    NavEntry::new("language", "Language", Glyph::Language),
                    NavEntry::new("plugins", "Plugins", Glyph::Extension),
                ],
            )
            .section(None, vec![NavEntry { danger: true, ..NavEntry::new("logout", "Log out", Glyph::Logout) }])
            .child(setting_group(Some("Theme".into()), appearance, cx))
            .child(setting_group(Some("Behaviour".into()), behaviour, cx))
            .child(setting_group(Some("Connection".into()), account, cx))
    }

    pub fn pieces(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let stickers: Vec<_> = (0..40)
            .map(|i| TileItem {
                image: picture(if i % 7 == 0 { "gif" } else { "emoji" }, i, 160, 160),
                label: "sticker".into(),
                favourite: i % 5 == 0,
                locked: (i % 7 == 3).then(|| "Needs a subscription".into()),
            })
            .collect();
        let photos = |count: u32| {
            (0..count).map(|i| MediaItem::new(picture("photo", i + count, 480, 360), Some((480, 360)))).collect()
        };
        div()
            .flex()
            .size_full()
            .p(px(16.0))
            .gap(px(24.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .justify_end()
                    .w(px(560.0))
                    .h_full()
                    .gap(px(12.0))
                    .child(ImageGrid::new("four", photos(5)).actions(ImageActions::default().on_open(|_, _, _| {})))
                    .child(self.composer(true, cx)),
            )
            .child(
                PickerFrame::new("gifs", size(px(420.0), px(500.0)))
                    .pages(
                        vec![(cx.tr(Label::Gif), Glyph::Gif), (cx.tr(Label::Sticker), Glyph::Sticker)],
                        1,
                        |_, _, _| {},
                    )
                    .child(
                        TileGrid::new(
                            "tiles",
                            Rc::new(stickers),
                            (3, size(px(126.0), px(126.0)), Fit::Contain),
                            &self.rows,
                            |_, _, _| {},
                        )
                        .on_favourite(|_, _, _| {}),
                    ),
            )
    }

    pub fn states(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let m = *cx.ui().metrics();
        let names = self.names.clone();
        let result = |i: usize, author: &'static str, text: &str, cx: &mut Context<Self>| {
            let row = MessageRow::new(i as u64, author, "12:01", "28 December 2026 12:01")
                .avatar(data::avatar(author))
                .child(markdown::render("text", &parse(text), &names, None));
            search_result(("result", i), "#general — Rust France", row, |_, _, _| {}, cx)
        };
        let results = [
            result(0, "Loïc", "the `theme` format changed in **0.2**", cx),
            result(1, "Amélie Dubois", "old themes are converted, see <#5>", cx),
        ];
        let panel = SearchPanel::new("search", &self.query, SearchStatus::Found(2), |_, _, _| {})
            .filter(chip("images", "Images", true, |_, _, _| {}))
            .filter(chip("links", "Links", false, |_, _, _| {}))
            .filter(chip("pinned", "Pinned", false, |_, _, _| {}))
            .children(results);
        let dismiss = cx.listener(|this, _: &ClickEvent, _, cx| {
            this.banner = false;
            cx.notify();
        });
        let empty = EmptyState::new(Glyph::Direct, "No conversation yet")
            .detail("Add a friend or join a server to start talking.")
            .action(button("add", "Add a friend", Emphasis::Tonal, cx));
        let tones = [Tone::Standard, Tone::Tonal, Tone::Filled, Tone::Danger];
        div()
            .flex()
            .flex_col()
            .size_full()
            .when(self.banner, |d| {
                d.child(
                    Banner::new(
                        "offline",
                        BannerKind::Warning,
                        "Connection lost. Trying again in a few seconds; what you write is kept.",
                    )
                    .action("Retry now", |_, _, _| {})
                    .on_dismiss(dismiss),
                )
            })
            .child(Banner::new("error", BannerKind::Error, "Your session has expired."))
            .child(Banner::new("info", BannerKind::Info, "Version 0.2 is ready.").action("Restart", |_, _, _| {}))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(div().flex_none().w(px(m.sidebar_width)).pt(px(8.0)).child(row_skeletons(
                        8,
                        m.channel_row,
                        m.icon,
                        cx,
                    )))
                    .child(
                        div().flex_1().min_w_0().child(message_skeletons(5, cx)).child(
                            div().flex().gap(px(8.0)).p(px(16.0)).children(
                                tones
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, tone)| {
                                        IconBtn::new(("tone", i), Glyph::Edit, "Edit").tone(tone).badge(i as u32)
                                    })
                                    .chain([IconBtn::new("off", Glyph::Edit, "Edit").disabled(true)]),
                            ),
                        ),
                    )
                    .child(div().flex_none().w(px(280.0)).child(empty))
                    .child(div().flex_none().w(px(360.0)).child(panel)),
            )
    }

    pub fn developer(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let rows = [
            ("GET", "/api/v9/channels/1284/messages?limit=50", NetStatus::Ok, "200", "84 ms", "41.2 KB"),
            ("↓", "MESSAGE_CREATE", NetStatus::Received, "op 0", "", "1.3 KB"),
            ("↑", "HEARTBEAT", NetStatus::Sent, "op 1", "", "24 B"),
            ("POST", "/api/v9/channels/1284/messages", NetStatus::Failed, "403", "61 ms", "88 B"),
            (
                "GET",
                "/avatars/20458/8342729096ea3675442027381ff50dfe.webp?size=80&with=a-very-long-query-string-that-does-not-fit",
                NetStatus::Pending,
                "…",
                "",
                "",
            ),
        ];
        let entries: Vec<_> = (0..500u64)
            .map(|key| {
                let (kind, target, state, status, duration, size) = rows[key as usize % rows.len()];
                NetEntry {
                    key,
                    time: format!("12:04:{:02}.{:03}", key / 10 % 60, key * 97 % 1000).into(),
                    kind: kind.into(),
                    target: target.into(),
                    state,
                    status: status.into(),
                    duration: duration.into(),
                    size: size.into(),
                }
            })
            .collect();
        let view = cx.entity();
        div()
            .relative()
            .size_full()
            .child(NetworkTable::new("network", Rc::new(entries), self.request, &self.rows, move |key, _, cx| {
                view.update(cx, |this, cx| {
                    this.request = Some(key);
                    cx.notify();
                });
            }))
            .child(
                div()
                    .absolute()
                    .bottom(px(16.0))
                    .right(px(16.0))
                    .child(PerfOverlay::new(vec![("Memory".into(), "84.0 MiB".into())])),
            )
    }
}
