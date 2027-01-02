//! Every component with made-up content, to look at them and to measure them.
//!
//! `GALLERY_DENSITY` super_compact, compact, normal or large; `GALLERY_LIGHT=1`;
//! `GALLERY_LANG=fr`; `GALLERY_PAGE` chat, pieces, picker, menu, dialog, sheet, drawer,
//! settings, states or developer; `GALLERY_STATS=1` prints the frames drawn.

mod chat;
mod data;
mod pages;
// The table of the application: one is enough.
#[path = "../../../app/src/i18n/labels.rs"]
mod strings;

use data::Painter;
use gpui_kit::base::input::{InputState, TextareaState};
use gpui_kit::base::slider::SliderState;
use gpui_kit::{prelude::*, *};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use turbocord_ui::emoji::Lang;
use turbocord_ui::icons::Assets;
use turbocord_ui::markdown::{Document, TextResolver};
use turbocord_ui::picker::EmojiPicker;
use turbocord_ui::tabs::Tab;
use turbocord_ui::theme::{MessageLayout, Variant, set_metrics, set_strings, set_theme};
use turbocord_ui::{Media, Metrics, Strings, UiExt, UiTheme};

thread_local!(static FRAMES: Cell<u32> = const { Cell::new(0) });

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Chat,
    Pieces,
    Picker,
    Menu,
    Dialog,
    Sheet,
    Drawer,
    Settings,
    States,
    Developer,
}

/// The densities of the application, with the sizes of `turbocord-theme`.
pub fn metrics(density: &str) -> Metrics {
    let normal = Metrics::default();
    match density {
        "super_compact" => Metrics {
            message_layout: MessageLayout::Inline,
            text_scale: 0.86,
            rail_width: 40.0,
            rail_item: 28.0,
            sidebar_width: 176.0,
            members_width: 160.0,
            header_height: 32.0,
            tabs_min_height: 26.0,
            channel_row: 20.0,
            member_row: 22.0,
            list_row: 24.0,
            composer_height: 30.0,
            avatar_message: 0.0,
            avatar_list: 16.0,
            icon: 16.0,
            icon_small: 14.0,
            padding: 6.0,
            gap: 4.0,
            message_gap: 0.0,
            group_gap: 2.0,
            touch_target: 20.0,
        },
        "compact" => Metrics {
            text_scale: 0.93,
            rail_width: 56.0,
            rail_item: 40.0,
            sidebar_width: 208.0,
            members_width: 192.0,
            header_height: 40.0,
            tabs_min_height: 26.0,
            channel_row: 26.0,
            member_row: 32.0,
            list_row: 32.0,
            composer_height: 38.0,
            avatar_message: 32.0,
            avatar_list: 24.0,
            icon: 18.0,
            icon_small: 16.0,
            padding: 10.0,
            gap: 6.0,
            message_gap: 1.0,
            group_gap: 8.0,
            touch_target: 26.0,
            ..normal
        },
        "large" => Metrics {
            text_scale: 1.2,
            rail_width: 88.0,
            rail_item: 60.0,
            sidebar_width: 304.0,
            members_width: 288.0,
            header_height: 64.0,
            tabs_min_height: 26.0,
            channel_row: 48.0,
            member_row: 56.0,
            list_row: 56.0,
            composer_height: 60.0,
            avatar_message: 52.0,
            avatar_list: 40.0,
            icon: 24.0,
            icon_small: 22.0,
            padding: 18.0,
            gap: 12.0,
            message_gap: 4.0,
            group_gap: 20.0,
            touch_target: 48.0,
            ..normal
        },
        _ => normal,
    }
}

pub fn strings(lang: Lang) -> Strings {
    Strings::new(lang, move |label| strings::text(lang, label).into())
}

pub struct Gallery {
    pub page: Page,
    pub density: SharedString,
    pub names: Rc<dyn TextResolver>,
    pub documents: Vec<Document>,
    pub messages: ListState,
    pub channel: u64,
    pub collapsed: bool,
    pub tabs: Vec<Tab>,
    pub tab: u64,
    pub tab_scroll: ScrollHandle,
    pub settings_scroll: ScrollHandle,
    pub rows: UniformListScrollHandle,
    pub composer: Entity<TextareaState>,
    pub query: Entity<InputState>,
    pub name: Entity<InputState>,
    pub contrast: Entity<SliderState>,
    pub emoji: Option<Entity<EmojiPicker>>,
    pub sheet: bool,
    pub banner: bool,
    pub toggles: [bool; 3],
    pub poll: [bool; 3],
    pub request: Option<u64>,
}

impl Gallery {
    fn new(page: Page, density: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let documents: Vec<_> = data::samples().iter().map(|s| turbocord_ui::markdown::parse(s.text)).collect();
        let messages = ListState::new(documents.len(), ListAlignment::Bottom, px(200.0));
        let french = cx.ui().strings().lang() == Lang::French;
        let placeholder = if french { "Envoyer un message dans #general" } else { "Message #general" };
        Self {
            page,
            density: density.into(),
            names: Rc::new(data::Names),
            documents,
            messages,
            channel: 1,
            collapsed: false,
            tabs: chat::tabs(),
            tab: 2,
            tab_scroll: ScrollHandle::new(),
            settings_scroll: ScrollHandle::new(),
            rows: UniformListScrollHandle::new(),
            composer: cx.new(|cx| {
                TextareaState::new(window, cx).auto_grow(1, 8).submit_on_enter(true).placeholder(placeholder)
            }),
            query: cx.new(|cx| InputState::new(window, cx).placeholder("from:Loïc theme")),
            name: cx.new(|cx| InputState::new(window, cx).default_value("chat.example.org")),
            contrast: cx.new(|_| SliderState::new().min(-1.0).max(1.0).step(0.1).default_value(0.0)),
            emoji: (page == Page::Picker).then(|| pages::emoji_picker(window, cx)),
            sheet: page == Page::Sheet,
            banner: true,
            toggles: [true, false, true],
            poll: [false, true, false],
            request: Some(3),
        }
    }

    pub fn theme(&mut self, change: impl FnOnce(&mut UiTheme), window: &mut Window, cx: &mut Context<Self>) {
        let mut theme = cx.ui().theme().clone();
        change(&mut theme);
        set_theme(theme, window, cx);
    }

    pub fn density(&mut self, density: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.density = density.clone();
        self.messages.remeasure();
        set_metrics(metrics(density), window, cx);
        cx.notify();
    }

    pub fn language(&mut self, lang: Lang, window: &mut Window, cx: &mut Context<Self>) {
        set_strings(strings(lang), window, cx);
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        FRAMES.set(FRAMES.get() + 1);
        let page = match self.page {
            Page::Settings => self.settings(cx).into_any_element(),
            Page::Pieces => self.pieces(cx).into_any_element(),
            Page::States => self.states(cx).into_any_element(),
            Page::Developer => self.developer(cx).into_any_element(),
            _ => {
                let over = self.over(window, cx);
                self.chat(window, cx).children(over).into_any_element()
            }
        };
        turbocord_ui::root(page, cx)
    }
}

fn main() {
    let env = |name: &str| std::env::var(name).unwrap_or_default();
    let page = match env("GALLERY_PAGE").as_str() {
        "pieces" => Page::Pieces,
        "picker" => Page::Picker,
        "menu" => Page::Menu,
        "dialog" => Page::Dialog,
        "sheet" => Page::Sheet,
        "drawer" => Page::Drawer,
        "settings" => Page::Settings,
        "states" => Page::States,
        "developer" => Page::Developer,
        _ => Page::Chat,
    };
    let density = env("GALLERY_DENSITY");
    let lang = if env("GALLERY_LANG") == "fr" { Lang::French } else { Lang::English };
    let theme = UiTheme {
        dark: env("GALLERY_LIGHT").is_empty(),
        seed: u32::from_str_radix(&env("GALLERY_SEED"), 16).unwrap_or(0x5865F2),
        variant: Variant::TonalSpot,
        ..Default::default()
    };
    gpui_kit::application().with_assets(Assets(())).run(move |cx| {
        turbocord_ui::init(theme, metrics(&density), strings(lang), cx);
        Media::init(Arc::new(Painter), 64 << 20, Default::default(), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(Point::default(), size(px(1280.0), px(800.0))))),
            titlebar: Some(TitlebarOptions { title: Some("TurboCord gallery".into()), ..Default::default() }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| Gallery::new(page, density.clone(), window, cx))
        })
        .detach();
        if std::env::var_os("GALLERY_STATS").is_some() {
            cx.spawn(async move |cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(5)).await;
                    println!("frames: {}, images: {:?}", FRAMES.get(), cx.update(|cx| Media::stats(cx)));
                }
            })
            .detach();
        }
    });
}
