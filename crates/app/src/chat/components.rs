//! What applications add to their messages: buttons, menus and layouts.

use super::{
    content::{Medium, Origin, actions, linked_media},
    names::follow,
};
use crate::{
    files, format,
    i18n::{Translate, bots as t},
    images,
    interactions::{self, Place},
    popups::select::{self, Choices},
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use std::rc::Rc;
use turbocord_core::{Key, Snowflake, state::Instance};
use turbocord_model::{Attachment, Component, Emoji, Message, component::Button};
use turbocord_ui::{
    Label, UiExt,
    base::tip,
    content::{FileCard, ImageGrid, MediaItem},
    icons::{Glyph, icon},
    interact::{ActionButton, ActionState, ActionStyle, SelectBox, container, separator, veil},
    markdown::{Document, TextResolver, parse, render},
    message::ReactionEmoji,
    theme::{ColorRole, Type, TypeExt, color},
};

/// The components of a message, read once.
pub struct Layout(Vec<Block>);

enum Block {
    Row(Vec<Block>),
    Button(Box<Button>),
    Select(String, Choices, bool),
    Text(Document),
    Section(Vec<Block>, Option<Box<Block>>),
    Thumbnail(Medium),
    Gallery(Rc<Vec<Medium>>),
    File(Box<Attachment>, bool),
    Separator {
        line: bool,
        large: bool,
    },
    Container {
        blocks: Vec<Block>,
        accent: Option<u32>,
        spoiler: bool,
    },
    /// Newer than this version, or damaged.
    Unknown,
}

/// Where a layout is drawn.
pub struct Around<'a> {
    pub channel: Key,
    pub message: Snowflake,
    pub origin: &'a Origin,
    pub names: &'a Rc<dyn TextResolver>,
    pub width: f32,
}

/// Applications nest two or three levels: a message made to nest a thousand must not
/// be followed.
const DEPTH: usize = 6;

impl Layout {
    pub fn new(instance: &Instance, message: &Message) -> Self {
        Self(message.components.iter().map(|c| block(instance, message, c, 0)).collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn pictures(&self) -> Vec<Medium> {
        fn add(blocks: &[Block], hidden: bool, all: &mut Vec<Medium>) {
            let from = all.len();
            for block in blocks {
                match block {
                    Block::Thumbnail(medium) => all.push(medium.clone()),
                    Block::Gallery(media) => all.extend(media.iter().cloned()),
                    Block::Row(blocks) => add(blocks, false, all),
                    Block::Section(blocks, side) => {
                        add(blocks, false, all);
                        add(side.as_deref().map(std::slice::from_ref).unwrap_or_default(), false, all);
                    }
                    Block::Container { blocks, spoiler, .. } => add(blocks, *spoiler, all),
                    _ => {}
                }
            }
            all[from..].iter_mut().for_each(|m| m.item.spoiler |= hidden);
        }
        let mut all = Vec::new();
        add(&self.0, false, &mut all);
        all
    }

    pub fn elements(&self, around: &Around, cx: &App) -> Vec<AnyElement> {
        let mut parts = draw(&self.0, around, "", around.width, cx);
        let failed = interactions::shared(cx).read(cx).has_failed(around.channel, around.message);
        if failed {
            parts.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .type_scale(Type::Small)
                    .text_color(color(ColorRole::ERROR))
                    .child(icon(Glyph::Error, px(14.0)))
                    .child(cx.t(t::FAILED))
                    .into_any_element(),
            );
        }
        parts
    }
}

fn block(instance: &Instance, message: &Message, component: &Component, depth: usize) -> Block {
    if depth > DEPTH {
        return Block::Unknown;
    }
    let inner = |list: &[Component]| list.iter().map(|c| block(instance, message, c, depth + 1)).collect::<Vec<_>>();
    match component {
        Component::ActionRow(row) => Block::Row(inner(&row.components)),
        Component::Button(button) => Block::Button(Box::new(button.clone())),
        Component::TextDisplay(text) => Block::Text(parse(&text.content)),
        Component::Section(section) => {
            let accessory = section.accessory.as_deref().map(|c| Box::new(block(instance, message, c, depth + 1)));
            Block::Section(inner(&section.components), accessory)
        }
        Component::Thumbnail(t) => linked_media(instance, &t.media, t.description.as_deref(), t.spoiler)
            .map_or(Block::Unknown, Block::Thumbnail),
        Component::MediaGallery(gallery) => {
            let media = gallery.items.iter();
            let media = media.filter_map(|i| linked_media(instance, &i.media, i.description.as_deref(), i.spoiler));
            Block::Gallery(Rc::new(media.collect()))
        }
        Component::FileDisplay(file) => {
            let known = message.attachments.iter().find(|a| Some(a.id) == file.file.attachment_id);
            let attachment = known.cloned().unwrap_or_else(|| Attachment {
                filename: file.name.clone().unwrap_or_else(|| "file".into()),
                size: file.size.unwrap_or(0),
                url: file.file.url.clone(),
                ..Default::default()
            });
            Block::File(Box::new(attachment), file.spoiler)
        }
        Component::Separator(s) => Block::Separator { line: s.divider.0, large: s.spacing.0 > 1 },
        Component::Container(c) => {
            Block::Container { blocks: inner(&c.components), accent: c.accent_color, spoiler: c.spoiler }
        }
        menu => {
            let disabled = match menu {
                Component::StringSelect(s) => s.disabled,
                Component::UserSelect(s) => s.disabled,
                Component::RoleSelect(s) => s.disabled,
                Component::MentionableSelect(s) => s.disabled,
                Component::ChannelSelect(s) => s.disabled,
                _ => true,
            };
            match (Choices::new(menu), menu.custom_id()) {
                (Some(choices), Some(id)) => Block::Select(id.to_owned(), choices, disabled),
                _ => Block::Unknown,
            }
        }
    }
}

fn draw(blocks: &[Block], around: &Around, path: &str, width: f32, cx: &App) -> Vec<AnyElement> {
    // A single line for all that this version does not know.
    let unknown = blocks.iter().filter(|b| matches!(b, Block::Unknown)).count();
    let known = blocks.iter().enumerate().filter(|(_, b)| !matches!(b, Block::Unknown));
    let mut parts: Vec<_> = known.map(|(i, b)| one(b, around, format!("{path}.{i}"), width, cx)).collect();
    if unknown > 0 {
        parts.push(
            div()
                .type_scale(Type::Small)
                .italic()
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(cx.t(t::UNKNOWN))
                .into_any_element(),
        );
    }
    parts
}

fn one(block: &Block, around: &Around, path: String, width: f32, cx: &App) -> AnyElement {
    let m = *cx.ui().metrics();
    let id = |what: &str| ElementId::Name(format!("{what}{path}").into());
    match block {
        Block::Row(blocks) => {
            // A menu takes the row for itself.
            let parts = draw(blocks, around, &path, width, cx);
            div().flex().flex_wrap().items_center().w_full().gap(px(m.gap)).children(parts).into_any_element()
        }
        Block::Button(button) => action(id("button"), button, around, cx),
        Block::Select(custom_id, choices, disabled) => menu(id("menu"), custom_id, choices, *disabled, around, cx),
        Block::Text(document) => render(id("text"), document, around.names, None).into_any_element(),
        Block::Section(blocks, accessory) => {
            let side = accessory.as_deref().map(|a| one(a, around, format!("{path}.side"), 85.0, cx));
            let texts = draw(blocks, around, &path, width, cx);
            div()
                .flex()
                .w_full()
                .gap(px(m.gap * 1.5))
                .child(div().flex().flex_col().flex_1().min_w_0().gap(px(4.0)).children(texts))
                .children(side.map(|s| div().flex_none().child(s)))
                .into_any_element()
        }
        Block::Thumbnail(medium) => {
            // Of the size Discord gives them, whatever their proportions.
            let item = MediaItem { dimensions: Some((85, 85)), ..medium.item.clone() };
            ImageGrid::new(id("thumbnail"), vec![item])
                .max_width(85.0)
                .actions(actions(&Rc::new(vec![medium.clone()]), around.origin, cx))
                .into_any_element()
        }
        Block::Gallery(media) => {
            let items = media.iter().map(|m| m.item.clone()).collect();
            let grid = ImageGrid::new(id("gallery"), items).max_width(width.min(560.0));
            grid.actions(actions(media, around.origin, cx)).into_any_element()
        }
        Block::File(file, spoiler) => {
            let (opened, saved) = (file.url.clone(), (file.url.clone(), file.filename.clone()));
            let card = FileCard::new(id("file"), file.filename.clone(), format::bytes(cx.lang(), file.size))
                .on_open(move |_, _, cx| _ = turbocord_ui::open_link(&opened, cx))
                .on_download(move |_, _, cx| files::save_as(saved.0.clone(), &saved.1, cx));
            hidden(*spoiler, id("hidden"), card.into_any_element())
        }
        Block::Separator { line, large } => separator(*line, *large).into_any_element(),
        Block::Container { blocks, accent, spoiler } => {
            let parts = draw(blocks, around, &path, width - m.gap * 3.0 - 4.0, cx);
            let card = container(id("container"), *accent, cx).children(parts);
            hidden(*spoiler, id("hidden"), card.into_any_element())
        }
        Block::Unknown => div().into_any_element(),
    }
}

fn hidden(hidden: bool, id: ElementId, content: AnyElement) -> AnyElement {
    if hidden { Hidden { id, content }.into_any_element() } else { content }
}

/// Hides its content until a click.
#[derive(IntoElement)]
struct Hidden {
    id: ElementId,
    content: AnyElement,
}

impl RenderOnce for Hidden {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let shown = window.use_keyed_state(self.id.clone(), cx, |_, _| false);
        if *shown.read(cx) {
            return self.content;
        }
        veil(self.id, cx.tr(Label::ShowSpoiler), cx)
            .on_click(move |_, _, cx| {
                shown.update(cx, |shown, cx| {
                    *shown = true;
                    cx.notify();
                });
            })
            .into_any_element()
    }
}

fn picture(emoji: &Emoji, around: &Around, cx: &App) -> Option<ReactionEmoji> {
    let name: SharedString = emoji.name.clone().unwrap_or_default().into();
    match emoji.id {
        Some(id) => {
            let image = cx.core().read(|s| images::emoji(s, around.channel.instance, id, emoji.animated, 20.0));
            Some(ReactionEmoji::Custom { name, image })
        }
        None => Some(name).filter(|n| !n.is_empty()).map(ReactionEmoji::Unicode),
    }
}

fn state(around: &Around, custom_id: &str, disabled: bool, cx: &App) -> ActionState {
    if disabled {
        ActionState::Disabled
    } else if interactions::shared(cx).read(cx).is_waiting(around.channel, around.message, custom_id) {
        ActionState::Waiting
    } else {
        ActionState::Ready
    }
}

fn action(id: ElementId, button: &Button, around: &Around, cx: &App) -> AnyElement {
    const LINK: u8 = 5;
    const PURCHASE: u8 = 6;
    let emoji = button.emoji.as_ref().and_then(|e| picture(e, around, cx));
    let label = button.label.clone().unwrap_or_default();
    if button.style == PURCHASE {
        return ActionButton::new(id, cx.t(t::PURCHASE), ActionStyle::Link)
            .on_click(|_, _, cx| _ = turbocord_ui::open_link("https://discord.com/shop", cx))
            .into_any_element();
    }
    if let Some(url) = button.url.clone().filter(|_| button.style == LINK) {
        let url = SharedString::from(url);
        let channel = around.channel;
        let shown = ActionButton::new(id.clone(), label, ActionStyle::Link).emoji(emoji);
        let state = if button.disabled { ActionState::Disabled } else { ActionState::Ready };
        // Its text says nothing of where it goes: the address shows on hover, and
        // is asked about before leaving.
        return div()
            .id(ElementId::from((id, "tip")))
            .tooltip(tip(url.clone()))
            .child(shown.state(state).on_click(move |_, window, cx| follow(channel, url.clone(), true, window, cx)))
            .into_any_element();
    }
    let style = match button.style {
        1 => ActionStyle::Primary,
        3 => ActionStyle::Success,
        4 => ActionStyle::Danger,
        _ => ActionStyle::Secondary,
    };
    let custom_id = button.custom_id.clone().unwrap_or_default();
    let place: Place = (around.channel, around.message, custom_id.clone());
    ActionButton::new(id, label, style)
        .emoji(emoji)
        .state(state(around, &custom_id, button.disabled || custom_id.is_empty(), cx))
        .on_click(move |_, _, cx| interactions::press(place.clone(), Vec::new(), cx))
        .into_any_element()
}

fn menu(id: ElementId, custom_id: &str, choices: &Choices, disabled: bool, around: &Around, cx: &App) -> AnyElement {
    let channel = around.channel;
    let place: Place = (channel, around.message, custom_id.to_owned());
    let known = interactions::shared(cx).read(cx).chosen(&place).map(<[_]>::to_vec);
    let chosen = known.unwrap_or_else(|| choices.defaults(channel, cx));
    let names: Vec<_> = chosen.iter().map(|(_, label)| label.to_string()).collect();
    let text = if names.is_empty() {
        choices.hint.clone().unwrap_or_else(|| cx.t(t::SELECT))
    } else {
        names.join(", ").into()
    };
    let opened = choices.clone();
    let field = SelectBox::new(id, text, !names.is_empty()).state(state(around, custom_id, disabled, cx)).on_click(
        move |e, window, cx| {
            let place = place.clone();
            select::open(channel, opened.clone(), chosen.clone(), e.position(), window, cx, move |chosen, _, cx| {
                interactions::press(place.clone(), chosen, cx);
            });
        },
    );
    div().w_full().child(field).into_any_element()
}
