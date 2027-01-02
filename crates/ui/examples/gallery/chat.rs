//! The main window, as the application will lay it out.

use crate::data::{self, PEOPLE, avatar, picture, seed_of, shared};
use crate::{Gallery, Page};
use gpui_kit::{prelude::*, *};
use std::rc::Rc;
use turbocord_ui::avatar::{Avatar, Presence};
use turbocord_ui::base::IconBtn;
use turbocord_ui::channels::{
    CategoryHeader, ChannelIcon, ChannelRow, MemberRow, Speaker, Typist, VoiceMark, section_title,
};
use turbocord_ui::composer::{Completion, CompletionIcon, CompletionItem, Composer, ComposerMode, Upload};
use turbocord_ui::content::{
    Embed, EmbedCredit, EmbedData, EmbedField, FileCard, ImageActions, ImageGrid, MediaItem, Poll, PollAnswer,
};
use turbocord_ui::flair::{Burst, Decoration, Flair, Gradient, GuildTag, Nameplate};
use turbocord_ui::icons::{Glyph, icon};
use turbocord_ui::markdown::{self, parse, parse_inline};
use turbocord_ui::message::{
    MessageRow, MessageState, Reaction, ReactionEmoji, ReactionsBar, ReplyPreview, SystemRow, date_divider,
    new_messages_divider,
};
use turbocord_ui::rail::{RailItem, rail_separator};
use turbocord_ui::tabs::{DraggedTab, Tab, TabStrip};
use turbocord_ui::theme::{ColorRole, Type, TypeExt, color};
use turbocord_ui::{Label, UiExt};

pub fn tabs() -> Vec<Tab> {
    let mut pinned = Tab::new(1, "Amélie Dubois", Glyph::Direct);
    pinned.pinned = true;
    pinned.image = avatar("Amélie Dubois");
    let mut general = Tab::new(2, "general", Glyph::Text);
    general.origin = Some(shared("Rust France"));
    let mut releases = Tab::new(3, "releases-and-announcements-of-the-week", Glyph::Announcement);
    releases.unread = true;
    let mut help = Tab::new(4, "help", Glyph::Forum);
    help.mentions = 3;
    help.unread = true;
    vec![pinned, general, releases, help, Tab::new(5, "self-hosting", Glyph::Text)]
}

/// Some show colours, a tag or a nameplate.
fn flair(name: &str) -> Flair {
    let tag = |tag| GuildTag {
        tag: shared(tag),
        badge: Some(picture("emoji", 7, 32, 32)),
        label: "Tag of Rust France".into(),
    };
    match seed_of(name) % 4 {
        0 => Flair { gradient: Some(Gradient::two(0xff5fa2, 0xffc24d)), tag: Some(tag("RUST")), ..Default::default() },
        1 => Flair {
            gradient: Some(Gradient::three(0xa9c9ff, 0xffbbec, 0xffc3a0)),
            nameplate: Some(Nameplate { image: None, rgb: 0x3f9bd8 }),
            ..Default::default()
        },
        2 => {
            let still = picture("avatar", 5, 96, 96);
            Flair { decoration: Some(Decoration { still, moving: None, quiet: true }), ..Default::default() }
        }
        _ => Flair::default(),
    }
}

fn typists(names: &[&str]) -> Vec<Typist> {
    names.iter().map(|n| Typist { name: shared(n), avatar: avatar(n) }).collect()
}

impl Gallery {
    pub fn rail(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let gap = cx.ui().metrics().gap;
        let guild = |key: u64, name: &str, image: bool| {
            RailItem::guild(key, shared(name), image.then(|| picture("photo", key as u32 * 3, 128, 128)))
                .on_drop(|key, after, _, _| println!("moved guild {key} (after: {after})"))
        };
        div()
            .id("rail")
            .flex()
            .flex_col()
            .flex_none()
            .h_full()
            .py(px(gap * 1.25))
            .gap(px(gap))
            .overflow_y_scroll()
            .bg(color(ColorRole::SURFACE_CONTAINER_LOWEST))
            .child(RailItem::action(0, "Direct messages", Glyph::Direct).mentions(2))
            .child(rail_separator(None, cx))
            .child(guild(1, "Rust France", true).selected(true))
            .child(guild(2, "Material Design", false).unread(true))
            .child(guild(3, "Photo club", true).mentions(128).unread(true))
            .child(guild(4, "The quiet place", false).muted(true))
            .child(guild(5, "Game night", true).typing(true))
            .child(rail_separator(Some(shared("chat.example")), cx))
            .child(guild(6, "Family", false).instance("chat.example", Some(picture("photo", 4, 64, 64))).unread(true))
            .child(guild(7, "Work", true).instance("chat.example", None))
            .child(RailItem::action(8, "Add a server", Glyph::Add).accent(true))
            .child(RailItem::action(9, "Explore", Glyph::Explore))
    }

    pub fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let m = *cx.ui().metrics();
        let row = |key: u64, name: &str, glyph: ChannelIcon, this: &Self, cx: &mut Context<Self>| {
            ChannelRow::new(("channel", key), shared(name), glyph)
                .selected(this.channel == key)
                .actions(|_| {
                    vec![
                        IconBtn::new("invite", Glyph::PersonAdd, "Invite").on_click(|_, _, _| {}),
                        IconBtn::new("edit", Glyph::Settings, "Edit").on_click(|_, _, _| {}),
                    ]
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.channel = key;
                    cx.notify();
                }))
        };
        let channels =
            [
                row(1, "general", ChannelIcon::Text, self, cx),
                row(2, "releases", ChannelIcon::Announcement, self, cx).unread(true),
                row(3, "design-discussions-with-a-long-name", ChannelIcon::Text, self, cx)
                    .unread(true)
                    .typing(typists(&["Loïc", "Amélie Dubois", "Omar"])),
                row(4, "Release 0.2 feedback", ChannelIcon::Thread, self, cx).depth(1).mentions(1).unread(true),
                row(5, "help", ChannelIcon::Forum, self, cx).mentions(3).unread(true),
                row(6, "staff", ChannelIcon::Text, self, cx).private(true),
                row(7, "off-topic", ChannelIcon::Text, self, cx).muted(true),
                row(8, "screenshots", ChannelIcon::Media, self, cx),
            ];
        let mark = |glyph, label: &str, role| VoiceMark { glyph, label: shared(label), role };
        let speaker = |id: u64, name: &str| Speaker::new(("speaker", id), shared(name)).indent(m.icon);
        let voice = [
            row(9, "Lounge", ChannelIcon::Voice, self, cx).detail(Some("3/10".into())).into_any_element(),
            speaker(1, "Loïc").speaking(Some("Speaking".into())).into_any_element(),
            speaker(2, "Marie-Hélène de la Tour-du-Pin")
                .marks(vec![
                    mark(Glyph::MicOff, "Muted by a moderator", ColorRole::ERROR),
                    mark(Glyph::HeadphonesOff, "Hears nobody", ColorRole::ON_SURFACE_VARIANT),
                ])
                .into_any_element(),
            speaker(3, "Omar").away(true).into_any_element(),
            speaker(4, "Zoé")
                .live("LIVE", "Shares their screen", Some(|_: &ClickEvent, _: &mut Window, _: &mut App| ()))
                .into_any_element(),
            row(10, "Town hall", ChannelIcon::Stage, self, cx).into_any_element(),
        ];
        let toggle = cx.listener(|this, _: &ClickEvent, _, cx| {
            this.collapsed = !this.collapsed;
            cx.notify();
        });
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(m.sidebar_width))
            .h_full()
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(m.header_height))
                    .px(px(m.padding))
                    .type_scale(Type::Title)
                    .child(div().flex_1().min_w_0().truncate().child("Rust France"))
                    .child(icon(Glyph::ChevronDown, px(m.icon_small))),
            )
            .child(
                div()
                    .id("channels")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .px(px(m.gap))
                    .gap(px(1.0))
                    .overflow_y_scroll()
                    .child(
                        CategoryHeader::new("text", "Text channels", self.collapsed)
                            .on_toggle(toggle)
                            .on_add(|_, _, _| {}),
                    )
                    .children((!self.collapsed).then_some(channels).into_iter().flatten())
                    .child(CategoryHeader::new("voice", "Voice channels", false).on_add(|_, _, _| {}))
                    .children(voice)
                    .child(
                        ChannelRow::conversation(
                            "dm",
                            "Ingrid Ångström",
                            avatar("Ingrid Ångström"),
                            Some(Presence::Idle),
                        )
                        .subtitle(Some("Listening to music".into())),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(m.gap))
                    .m(px(m.gap))
                    .p(px(m.gap * 0.75))
                    .rounded(cx.ui().radius(12.0))
                    .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
                    .child(
                        Avatar::new("me", "Loïc", m.avatar_list)
                            .image(avatar("Loïc"))
                            .presence(Presence::Online)
                            .on(ColorRole::SURFACE_CONTAINER_HIGH),
                    )
                    .child(div().flex_1().min_w_0().truncate().type_scale(Type::Label).child("Loïc"))
                    .child(IconBtn::new("settings", Glyph::Settings, "Settings").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.page = Page::Settings;
                            cx.notify();
                        },
                    ))),
            )
    }

    fn strip(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity();
        let (select, close, moved) = (view.clone(), view.clone(), view);
        TabStrip::new("tabs", self.tabs.clone(), Some(self.tab), &self.tab_scroll)
            .on_select(move |key, _, cx| {
                select.update(cx, |this, cx| {
                    this.tab = key;
                    cx.notify();
                });
            })
            .on_close(move |key, _, cx| {
                close.update(cx, |this, cx| {
                    this.tabs.retain(|t| t.key != key);
                    cx.notify();
                });
            })
            .on_drop::<DraggedTab>(
                |_| true,
                move |dragged, at, _, cx| {
                    moved.update(cx, |this, cx| {
                        let Some(i) = this.tabs.iter().position(|t| t.key == dragged.key()) else { return };
                        let tab = this.tabs.remove(i);
                        this.tabs.insert(at - usize::from(i < at), tab);
                        cx.notify();
                    });
                },
            )
            .on_new(|_, _, _| {})
            .on_overflow(|_, _, _| {})
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let m = *cx.ui().metrics();
        div()
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .h(px(m.header_height))
            .px(px(m.padding))
            .gap(px(m.gap))
            .child(icon(Glyph::Text, px(m.icon)).text_color(color(ColorRole::ON_SURFACE_VARIANT)))
            .child(div().flex_none().type_scale(Type::Title).child("general"))
            .child(div().flex_none().w(px(1.0)).h(relative(0.45)).bg(color(ColorRole::OUTLINE_VARIANT)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .type_scale(Type::Small)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child("Everything about the language, in French or English. Be kind, and use threads for long discussions."),
            )
            .children([
                IconBtn::new("threads", Glyph::Thread, "Threads"),
                IconBtn::new("bell", Glyph::Bell, "Notifications"),
                IconBtn::new("pins", Glyph::Pin, "Pins"),
                IconBtn::new("members", Glyph::Members, "Members").selected(true),
                IconBtn::new("inbox", Glyph::Inbox, "Inbox").badge(4),
            ])
    }

    /// What some samples have besides their text.
    fn extras(&self, i: usize, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let names = self.names.clone();
        match i {
            0 => {
                let reaction = |emoji: &str, count, me| Reaction {
                    emoji: ReactionEmoji::Unicode(shared(emoji)),
                    count,
                    me,
                    burst: None,
                };
                let custom = Reaction {
                    emoji: ReactionEmoji::Custom { name: "cat".into(), image: picture("emoji", 7, 96, 96) },
                    count: 2,
                    me: false,
                    burst: None,
                };
                let burst = Burst { colors: vec![0xf0ca59, 0xe07f45] };
                let fire = Reaction { burst: Some(burst), ..reaction("🔥", 3, true) };
                vec![
                    ReactionsBar::new(vec![fire, reaction("👍", 12, true), reaction("🎉", 4, false), custom])
                        .on_toggle(|_, _, _| {})
                        .on_add(|_, _, _| {})
                        .into_any_element(),
                ]
            }
            5 => {
                let field = |name: &str, value: &str| EmbedField {
                    name: parse_inline(name),
                    value: parse(value),
                    inline: true,
                };
                let data = EmbedData {
                    color: Some(0x2ECC71),
                    provider: None,
                    author: Some(EmbedCredit {
                        name: "TurboCord CI".into(),
                        url: Some("https://example.org/ci".into()),
                        icon: Some(picture("photo", 9, 64, 64)),
                    }),
                    title: Some(parse_inline("Build #1284 succeeded")),
                    url: Some("https://example.org/ci/1284".into()),
                    description: Some(parse("All **3 targets** are green. The binary lost `412 KiB`.")),
                    fields: vec![field("Branch", "`main`"), field("Duration", "4 min 12 s"), field("Author", "<@1>")],
                    thumbnail: Some(MediaItem::new(picture("emoji", 21, 128, 128), Some((128, 128)))),
                    image: None,
                    footer: Some(EmbedCredit { name: "Today at 12:04".into(), ..Default::default() }),
                };
                vec![Embed::new("embed", Rc::new(data), names).on_open(|_, _, _| {}).into_any_element()]
            }
            8 => {
                let photo = |n: u32| MediaItem::new(picture("photo", n, 640, 480), Some((640, 480)));
                let mut items = vec![photo(1), photo(2), photo(3)];
                items[1].spoiler = true;
                items[2].video = true;
                vec![
                    ImageGrid::new("grid", items)
                        .actions(ImageActions::default().on_open(|_, _, _| {}).on_save(|_, _, _| {}))
                        .into_any_element(),
                ]
            }
            10 => {
                let answer = |text: &str, emoji: &str, votes| PollAnswer {
                    text: parse_inline(text),
                    emoji: Some(shared(emoji)),
                    votes,
                    chosen: false,
                };
                let mut answers = vec![
                    answer("Friday", "🍕", 3),
                    answer("Saturday, after the *conference*", "🎤", 8),
                    answer("Sunday", "😴", 1),
                ];
                for (answer, chosen) in answers.iter_mut().zip(self.poll) {
                    answer.chosen = chosen;
                }
                let view = cx.entity();
                vec![
                    Poll::new("poll", parse_inline("When do we meet?"), answers, "23 h left", names)
                        .on_select(move |i, _, cx| {
                            view.update(cx, |this, cx| {
                                this.poll = [false; 3];
                                this.poll[i] = true;
                                cx.notify();
                            });
                        })
                        .on_vote(|_, _, _| {})
                        .into_any_element(),
                ]
            }
            11 => vec![
                FileCard::new("file", "turbocord-0.2.0-x86_64-unknown-linux-gnu.tar.zst", "18.4 MB")
                    .on_download(|_, _, _| {})
                    .into_any_element(),
            ],
            _ => Vec::new(),
        }
    }

    fn message(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let samples = data::samples();
        let sample = &samples[i];
        let grouped = i > 0 && samples[i - 1].author == sample.author && !matches!(i, 11);
        let suffix = (i == 2).then(|| "(edited)".into());
        let state = match i {
            13 => MessageState::Pending(Some(0.4)),
            14 => MessageState::Failed("You cannot write here".into()),
            15 => MessageState::Deleted,
            _ => MessageState::Normal,
        };
        let reply = match i {
            2 => Some(ReplyPreview {
                author: Some("Amélie Dubois".into()),
                author_color: Some(0xE91E63),
                gradient: None,
                avatar: avatar("Amélie Dubois"),
                text: "Hello everyone, the new build is out. Please read the notes in #announcements before updating"
                    .into(),
            }),
            9 => Some(ReplyPreview::default()),
            _ => None,
        };
        let document = markdown::render("text", &self.documents[i], &self.names, suffix);
        let extras = self.extras(i, cx);
        let row =
            MessageRow::new(i as u64, sample.author, sample.time, format!("Monday, 28 December 2026 {}", sample.time))
                .author_color(sample.color)
                .flair(flair(sample.author))
                .avatar(avatar(sample.author))
                .tag((sample.author == "deploy-bot").then(|| "APP".into()))
                .grouped(grouped)
                .mentioned(matches!(i, 4 | 12))
                .own(sample.author == "Loïc")
                .state(state)
                .reply(reply)
                .on_author(|_, _, _| {})
                .on_reply(|_, _, _| {})
                .on_retry(|_, _, _| {})
                .toolbar(|cx| {
                    vec![
                        IconBtn::new("react", Glyph::AddReaction, cx.tr(Label::React)).on_click(|_, _, _| {}),
                        IconBtn::new("reply", Glyph::Reply, "Reply").on_click(|_, _, _| {}),
                        IconBtn::new("forward", Glyph::Forward, "Forward").on_click(|_, _, _| {}),
                        IconBtn::new("more", Glyph::More, "More").on_click(|_, _, _| {}),
                    ]
                })
                .child(document)
                .children(extras);
        let before = match i {
            0 => Some(date_divider("28 December 2026", cx).into_any_element()),
            9 => Some(
                SystemRow::new(100, Glyph::PersonAdd, "12:09")
                    .child("Zoé just joined the server. Say hello!")
                    .into_any_element(),
            ),
            12 => Some(new_messages_divider(cx).into_any_element()),
            _ => None,
        };
        div().w_full().children(before).child(row).into_any_element()
    }

    fn members(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let m = *cx.ui().metrics();
        let presences = [Presence::Online, Presence::Online, Presence::Idle, Presence::DoNotDisturb];
        let row = |i: usize, name: &str, presence| {
            MemberRow::new(("member", i), shared(name), presence)
                .avatar(avatar(name))
                .name_color(
                    data::s("", "", "").color.or([Some(0xE91E63), Some(0x111111), None][seed_of(name) as usize % 3]),
                )
                .flair(flair(name))
                .status([None, Some("Reviewing pull requests all day long".into())][i % 2].clone())
                .tag((name == "deploy-bot").then(|| "APP".into()))
                .owner((i == 0).then(|| "Owner".into()))
                .typing(i == 1)
                .on_click(|_, _, _| {})
        };
        div()
            .id("members")
            .flex()
            .flex_col()
            .flex_none()
            .w(px(m.members_width))
            .h_full()
            .px(px(m.gap))
            .overflow_y_scroll()
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .child(section_title("Moderators — 4", cx))
            .children(PEOPLE[..4].iter().zip(presences).enumerate().map(|(i, (n, p))| row(i, n, p)))
            .child(section_title("Online — 2", cx))
            .children(PEOPLE[4..6].iter().enumerate().map(|(i, n)| row(i + 4, n, Presence::Online)))
            .child(section_title("Offline — 3", cx))
            .children(PEOPLE[6..].iter().enumerate().map(|(i, n)| row(i + 6, n, Presence::Offline)))
    }

    pub fn composer(&self, busy: bool, cx: &mut Context<Self>) -> Composer {
        let composer = Composer::new("composer", &self.composer)
            .can_send(true)
            .typing(typists(&["Amélie Dubois", "Omar"]), "Amélie Dubois and Omar are typing…")
            .on_button(|_, _, _, _| {})
            .on_send(|_, _, _| {});
        if !busy {
            return composer;
        }
        let upload = |name: &str, detail: &str| Upload {
            name: shared(name),
            detail: shared(detail),
            preview: None,
            progress: None,
            failed: false,
            heavy: true,
            spoiler: false,
        };
        let suggestion =
            |icon, title: &str, detail: &str| CompletionItem::new(icon, shared(title), Some(shared(detail)));
        composer
            .mode(Some(ComposerMode::Reply("Amélie Dubois".into())))
            .on_cancel(|_, _, _| {})
            .on_remove_upload(|_, _, _| {})
            .uploads(vec![
                Upload {
                    preview: Some(picture("photo", 12, 320, 240)),
                    progress: Some(0.6),
                    ..upload("sunset-over-the-hills.png", "2.1 MB")
                },
                upload("notes.toml", "3 KB"),
                Upload { failed: true, ..upload("raw-footage.mov", "Over 25 MB") },
            ])
            .completion(Some(Completion::new(
                cx.tr(Label::Emoji),
                vec![
                    suggestion(CompletionIcon::Emoji("🎉".into()), ":tada:", "party popper"),
                    suggestion(CompletionIcon::Image(picture("emoji", 7, 96, 96)), ":cat:", "Rust France"),
                    suggestion(CompletionIcon::Avatar(avatar("Loïc")), "Loïc", "loic"),
                    suggestion(CompletionIcon::Glyph(Glyph::Text), "general", "Text channels"),
                ],
                1,
            )))
    }

    pub fn chat(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Div {
        let list = list(self.messages.clone(), cx.processor(|this, i: usize, _, cx| this.message(i, cx))).size_full();
        // On the drawer's page, they are in the drawer.
        let docked = self.page != Page::Drawer;
        let left = docked.then(|| div().flex().flex_none().h_full().child(self.rail(cx)).child(self.sidebar(cx)));
        div().relative().flex().size_full().children(left).child(
            div().flex().flex_col().flex_1().min_w_0().h_full().child(self.strip(cx)).child(self.header(cx)).child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(div().flex_1().min_h_0().pb(px(8.0)).child(list))
                            .child(self.composer(false, cx)),
                    )
                    .when(docked, |d| d.child(self.members(cx))),
            ),
        )
    }
}
