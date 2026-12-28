//! What a message contains, read once and kept as long as it does not change.

use super::{Names, invitation::card, names::follow};
use crate::{
    dialogs::invitation::{self, Invitation},
    files, format,
    i18n::{Translate, chat as t},
    images, popups,
};
use gpui_kit::{prelude::*, *};
use std::rc::Rc;
use turbocord_core::{Key, clock, state::Instance};
use turbocord_model::{Attachment, Embed as Received, EmbedMedia, Message, MessageFlags, Sticker};
use turbocord_ui::{
    UiExt,
    content::{Embed, EmbedCredit, EmbedData, EmbedField, FileCard, ImageGrid, MediaItem},
    markdown::{Document, TextResolver, parse, parse_inline, render},
    media::{Fit, Picture, Source},
    theme::{ColorRole, Type, TypeExt, color},
};

/// An image or a video that a click opens.
#[derive(Clone, Debug, PartialEq)]
pub struct Medium {
    pub item: MediaItem,
    /// The original, for the viewer and to save it.
    pub url: SharedString,
    pub full: Source,
    pub name: SharedString,
}

pub struct Content {
    text: Option<Document>,
    media: Rc<Vec<Medium>>,
    files: Vec<Attachment>,
    embeds: Vec<(Rc<EmbedData>, Option<Medium>)>,
    stickers: Vec<(Sticker, Option<Source>)>,
    invitations: Vec<Invitation>,
    mine: bool,
}

/// Largest side of a picture in a message.
const PICTURE: f32 = 480.0;

fn is_picture(file: &Attachment) -> bool {
    file.content_type.as_deref().is_some_and(|t| t.starts_with("image/") && t != "image/svg+xml")
        && file.width.is_some()
}

fn is_video(file: &Attachment) -> bool {
    file.content_type.as_deref().is_some_and(|t| t.starts_with("video/")) && file.width.is_some()
}

fn size_of(media: &EmbedMedia) -> Option<(u32, u32)> {
    media.width.zip(media.height)
}

impl Content {
    pub fn new(instance: &Instance, message: &Message) -> Self {
        let official = instance.config.endpoints.quirks.official;
        let medium = |file: &Attachment| {
            let video = is_video(file);
            // Only Discord draws a still image of a video.
            if video && !official {
                return None;
            }
            let source = images::attachment(instance, file, PICTURE, PICTURE);
            let mut item = MediaItem::new(source, file.width.zip(file.height));
            item.description = file.description.clone().map(SharedString::from);
            item.spoiler = file.is_spoiler();
            item.video = video;
            Some(Medium {
                item,
                url: file.url.clone().into(),
                full: images::attachment(instance, file, 2000.0, 2000.0),
                name: file.filename.trim_start_matches("SPOILER_").to_owned().into(),
            })
        };
        let (mut media, mut files) = (Vec::new(), Vec::new());
        for file in &message.attachments {
            match medium(file).filter(|_| is_picture(file) || is_video(file)) {
                Some(medium) => media.push(medium),
                None => files.push(file.clone()),
            }
        }
        let mut embeds = Vec::new();
        let mut link_only = false;
        if !message.flags.contains(MessageFlags::SUPPRESS_EMBEDS) {
            for received in &message.embeds {
                // The link of a picture or a GIF: the picture alone says it all.
                let bare = matches!(received.kind.as_deref(), Some("image" | "gifv"));
                let picture = received.image.as_ref().or(received.thumbnail.as_ref()).filter(|_| bare);
                match picture.and_then(|p| linked(instance, received, p)) {
                    Some(medium) => {
                        link_only |= received.url.as_deref() == Some(message.content.trim());
                        media.push(medium);
                    }
                    None => embeds.push(embed(instance, received)),
                }
            }
        }
        let has_text = !message.content.trim().is_empty() && !(link_only && message.embeds.len() == 1);
        Self {
            text: has_text.then(|| parse(&message.content)),
            media: Rc::new(media),
            files,
            embeds,
            invitations: invitation::find(&message.content),
            mine: message.author.id == instance.me.id,
            stickers: message.sticker_items.iter().map(|s| (s.clone(), images::sticker(instance, s))).collect(),
        }
    }

    /// The parts of the message, from top to bottom. `suffix` follows the text,
    /// `width` is the room there is.
    pub fn elements(
        &self,
        channel: Key,
        names: &Rc<dyn TextResolver>,
        suffix: Option<SharedString>,
        width: f32,
        cx: &App,
    ) -> Vec<AnyElement> {
        let mut parts = Vec::new();
        if let Some(text) = &self.text {
            parts.push(render("text", text, names, suffix).into_any_element());
        }
        if !self.media.is_empty() {
            let media = self.media.clone();
            let items = media.iter().map(|m| m.item.clone()).collect();
            let grid = ImageGrid::new("media", items).max_width(width);
            parts.push(grid.on_open(move |i, window, cx| open_medium(&media, i, window, cx)).into_any_element());
        }
        for (i, file) in self.files.iter().enumerate() {
            parts.push(file_card(i, file, cx).into_any_element());
        }
        for (i, (data, picture)) in self.embeds.iter().enumerate() {
            let embed = Embed::new(("embed", i), data.clone(), names.clone())
                .on_open(move |url, window, cx| follow(channel, url, false, window, cx));
            let embed = match picture.clone() {
                Some(picture) => embed.on_image(move |_, window, cx| {
                    open_medium(&Rc::new(vec![picture.clone()]), 0, window, cx);
                }),
                None => embed,
            };
            parts.push(embed.into_any_element());
        }
        for (i, found) in self.invitations.iter().enumerate() {
            parts.push(card(i, channel, found, self.mine, width, cx));
        }
        for (i, (sticker, source)) in self.stickers.iter().enumerate() {
            parts.push(match source {
                Some(source) => {
                    let side = if cx.ui().is_inline() { 80.0 } else { 160.0 };
                    div()
                        .id(("sticker", i))
                        .size(px(side))
                        .tooltip(turbocord_ui::base::tip(sticker.name.clone()))
                        .child(Picture::square("picture", source.clone(), side).fit(Fit::Contain))
                        .into_any_element()
                }
                None => div()
                    .type_scale(Type::Small)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(format!("{} — {}", sticker.name, cx.t(t::LOTTIE)))
                    .into_any_element(),
            });
        }
        parts
    }
}

fn linked(instance: &Instance, embed: &Received, picture: &EmbedMedia) -> Option<Medium> {
    let source = images::embed(instance, picture)?;
    let url = embed.url.clone().or_else(|| picture.url.clone())?;
    let mut item = MediaItem::new(source.clone(), size_of(picture));
    item.video = embed.video.is_some();
    Some(Medium { item, url: url.clone().into(), full: source, name: file_name(&url).into() })
}

fn embed(instance: &Instance, e: &Received) -> (Rc<EmbedData>, Option<Medium>) {
    let filled = |text: &Option<String>| text.clone().filter(|t| !t.trim().is_empty());
    let credit = |c: &turbocord_model::EmbedCredit| {
        let icon = EmbedMedia { url: c.icon_url.clone(), proxy_url: c.proxy_icon_url.clone(), ..Default::default() };
        let name = filled(&c.name)?;
        Some(EmbedCredit {
            name: name.into(),
            url: c.url.clone().map(Into::into),
            icon: images::embed(instance, &icon),
        })
    };
    let media = |m: &EmbedMedia| Some(MediaItem::new(images::embed(instance, m)?, size_of(m)));
    let mut image = e.image.as_ref().and_then(media);
    let mut thumbnail = e.thumbnail.as_ref().and_then(media);
    if e.video.is_some()
        && image.is_none()
        && let Some(mut still) = thumbnail.take()
    {
        still.video = true;
        image = Some(still);
    }
    let footer = e.footer.as_ref().and_then(credit);
    let date = e.timestamp.as_deref().and_then(clock::parse_iso).map(format::local);
    // The date has no language of its own here: numbers read the same everywhere.
    let date = date.map(|d| d.format("%Y-%m-%d %H:%M").to_string());
    let footer = match (footer, date) {
        (Some(mut footer), Some(date)) => {
            footer.name = format!("{} · {date}", footer.name).into();
            Some(footer)
        }
        (None, Some(date)) => Some(EmbedCredit { name: date.into(), ..Default::default() }),
        (footer, None) => footer,
    };
    let picture = image.as_ref().map(|item| {
        let origin = e.video.as_ref().and(e.url.as_ref()).or(e.image.as_ref().and_then(|i| i.url.as_ref()));
        let url = origin.or(e.url.as_ref()).cloned().unwrap_or_default();
        Medium { item: item.clone(), name: file_name(&url).into(), url: url.into(), full: item.source.clone() }
    });
    let data = EmbedData {
        color: e.color,
        provider: e.provider.as_ref().and_then(|p| filled(&p.name)).map(SharedString::from),
        author: e.author.as_ref().and_then(credit),
        title: filled(&e.title).map(|t| parse_inline(&t)),
        url: e.url.clone().map(Into::into),
        description: filled(&e.description).map(|d| parse(&d)),
        fields: e
            .fields
            .iter()
            .map(|f| EmbedField { name: parse_inline(&f.name), value: parse(&f.value), inline: f.inline })
            .collect(),
        thumbnail,
        image,
        footer,
    };
    (Rc::new(data), picture)
}

/// The end of an address, without its parameters.
fn file_name(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    path.trim_end_matches('/').rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or("image").to_owned()
}

/// Videos play in the browser, pictures in the viewer.
fn open_medium(media: &Rc<Vec<Medium>>, index: usize, window: &mut Window, cx: &mut App) {
    let Some(medium) = media.get(index) else { return };
    if medium.item.video {
        turbocord_ui::open_link(&medium.url, cx);
        return;
    }
    let pictures: Vec<_> = media.iter().filter(|m| !m.item.video).cloned().collect();
    let index = pictures.iter().position(|p| p == medium).unwrap_or(0);
    popups::viewer::open(pictures, index, window, cx);
}

fn open_attachment(file: &Attachment, cx: &App) {
    turbocord_ui::open_link(&file.url, cx);
}

fn file_card(index: usize, file: &Attachment, cx: &App) -> FileCard {
    let lang = cx.lang();
    let voice = file.duration_secs.is_some();
    let name = if voice { t::VOICE_MESSAGE.get(lang).to_owned() } else { file.filename.clone() };
    let mut detail = format::bytes(lang, file.size);
    if let Some(seconds) = file.duration_secs {
        detail = format!("{} · {detail}", format::duration(seconds.max(1.0) as u64));
    }
    let (opened, saved) = (file.clone(), (file.url.clone(), file.filename.clone()));
    FileCard::new(("file", index), name, detail)
        .on_open(move |_, _, cx| open_attachment(&opened, cx))
        .on_download(move |_, _, cx| files::save_as(saved.0.clone(), &saved.1, cx))
}

/// The resolver of a channel, ready to be given to the components.
pub fn names(channel: Key) -> Rc<dyn TextResolver> {
    Rc::new(Names::new(channel))
}

#[cfg(test)]
mod tests {
    use super::{Attachment, file_name, is_picture, is_video};

    #[test]
    fn names_of_linked_files() {
        assert_eq!(file_name("https://x.org/a/cat.png?width=3"), "cat.png");
        assert_eq!(file_name("https://x.org/a/"), "a");
        assert_eq!(file_name(""), "image");
    }

    #[test]
    fn what_is_shown_as_a_picture() {
        let file = |kind: &str, width| Attachment {
            content_type: Some(kind.into()),
            width,
            height: width,
            ..Default::default()
        };
        assert!(is_picture(&file("image/png", Some(3))));
        assert!(!is_picture(&file("image/png", None)), "damaged");
        assert!(!is_picture(&file("image/svg+xml", Some(3))));
        assert!(is_video(&file("video/mp4", Some(3))) && !is_video(&file("audio/ogg", None)));
    }
}
