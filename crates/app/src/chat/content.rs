//! What a message contains, read once and kept as long as it does not change.

use super::{
    Names,
    components::{self, Layout},
    invitation::card,
    names::follow,
};
use crate::{
    dialogs::invitation::{self, Invitation},
    files, format,
    i18n::{Translate, chat as t, media},
    images, menus, popups,
    shared::AppExt,
};
use base64::prelude::*;
use gpui_kit::{prelude::*, *};
use std::rc::Rc;
use turbocord_core::{ChatSettings, Key, Snowflake, clock, state::Instance};
use turbocord_model::{
    Attachment, Embed as Received, EmbedMedia, Message, MessageFlags, MessageKind, Sticker, User, component::Media,
};
use turbocord_ui::{
    UiExt,
    content::{
        AudioCard, Embed, EmbedCredit, EmbedData, EmbedField, FileCard, ImageActions, ImageGrid, MediaItem, glyph_for,
    },
    icons::Glyph,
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
    /// The picture itself, asked where `full` is: never to the stranger of an embed.
    pub sharp: Source,
    pub name: SharedString,
}

impl Medium {
    /// A picture of a server that is not in a message. `name` becomes the one of the file.
    pub fn alone(url: String, name: &str, description: &str) -> Self {
        let mut item = MediaItem::new(url.clone(), None);
        item.description = Some(description.to_owned().into());
        let file = file_name(&url);
        let extension = file.rsplit_once('.').map(|(_, e)| format!(".{e}")).unwrap_or_default();
        let (full, sharp) = (item.source.clone(), item.source.clone());
        Self { item, url: url.into(), full, sharp, name: format!("{name}{extension}").into() }
    }

    /// What there is to save. A video found elsewhere is only known by its page.
    pub fn file(&self) -> Option<&SharedString> {
        match &self.sharp {
            Source::Url(url) if !self.item.video || *url == self.url => Some(url),
            _ => None,
        }
    }
}

/// The message where a picture was found.
#[derive(Clone, Debug)]
pub struct Origin {
    pub channel: Key,
    pub message: Snowflake,
    pub by: Rc<User>,
}

pub struct Content {
    message: Snowflake,
    /// The message shown, which may only forward this one, and who wrote it.
    shown_in: (Snowflake, Rc<User>),
    text: Option<Document>,
    media: Rc<Vec<Medium>>,
    files: Vec<Attachment>,
    embeds: Vec<(Rc<EmbedData>, Option<Medium>)>,
    stickers: Vec<(Sticker, Option<Source>)>,
    layout: Layout,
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
    pub fn new(instance: &Instance, message: &Message, wanted: &ChatSettings) -> Self {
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
                full: images::attachment(instance, file, 1000.0, 1000.0),
                sharp: file.url.clone().into(),
                name: file.filename.trim_start_matches("SPOILER_").to_owned().into(),
            })
        };
        let (mut media, mut files) = (Vec::new(), Vec::new());
        for file in &message.attachments {
            match medium(file).filter(|_| wanted.show_media && (is_picture(file) || is_video(file))) {
                Some(medium) => media.push(medium),
                None => files.push(file.clone()),
            }
        }
        let mut embeds = Vec::new();
        let mut link_only = false;
        if wanted.show_embeds && !message.flags.contains(MessageFlags::SUPPRESS_EMBEDS) {
            for received in &message.embeds {
                // The link of a picture or a GIF: the picture alone says it all.
                let bare = matches!(received.kind.as_deref(), Some("image" | "gifv"));
                let picture = received.image.as_ref().or(received.thumbnail.as_ref()).filter(|_| bare);
                match picture.filter(|_| wanted.show_media).and_then(|p| linked(instance, received, p)) {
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
            message: message.id,
            shown_in: (message.id, Rc::new(message.author.clone())),
            layout: Layout::new(instance, message),
            text: has_text.then(|| parse(&message.content)),
            media: Rc::new(media),
            files,
            embeds,
            invitations: invitation::find(&message.content),
            mine: message.author.id == instance.me.id,
            stickers: message.sticker_items.iter().map(|s| (s.clone(), images::sticker(instance, s))).collect(),
        }
    }

    /// What the viewer can show of it, in the same order.
    pub fn pictures(self) -> Vec<Medium> {
        let mut all = self.layout.pictures();
        let media = Rc::unwrap_or_clone(self.media);
        all.splice(..0, media.into_iter().chain(self.embeds.into_iter().filter_map(|(_, picture)| picture)));
        all.retain(|m| !m.item.video);
        all
    }

    /// Whether the first of its [`Self::elements`] is what was written.
    pub fn has_text(&self) -> bool {
        self.text.is_some()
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
        let origin = Origin { channel, message: self.shown_in.0, by: self.shown_in.1.clone() };
        if !self.media.is_empty() {
            let items = self.media.iter().map(|m| m.item.clone()).collect();
            let grid = ImageGrid::new("media", items).max_width(width);
            parts.push(grid.actions(actions(&self.media, &origin, cx)).into_any_element());
        }
        for (i, file) in self.files.iter().enumerate() {
            parts.push(file_card(i, file, cx));
        }
        for (i, (data, picture)) in self.embeds.iter().enumerate() {
            let embed = Embed::new(("embed", i), data.clone(), names.clone())
                .on_open(move |url, window, cx| follow(channel, url, false, window, cx));
            let embed = match picture.clone() {
                Some(picture) => embed.image_actions(actions(&Rc::new(vec![picture]), &origin, cx)),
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
        if !self.layout.is_empty() {
            let around = components::Around { channel, message: self.message, origin: &origin, names, width };
            parts.extend(self.layout.elements(&around, cx));
        }
        parts
    }
}

/// What a message shows, then what it forwards.
pub fn contents(instance: &Instance, message: &Message, wanted: &ChatSettings) -> (Content, Option<Content>) {
    // A thread starts by a copy of the message it is about.
    let copied = message.referenced_message.as_deref().filter(|_| message.kind == MessageKind::ThreadStarterMessage);
    let by = Rc::new(message.author.clone());
    let read = |m| Content { shown_in: (message.id, by.clone()), ..Content::new(instance, m, wanted) };
    (read(copied.unwrap_or(message)), message.message_snapshots.first().map(|f| read(&f.message)))
}

/// A picture placed by an application.
pub fn linked_media(instance: &Instance, media: &Media, description: Option<&str>, spoiler: bool) -> Option<Medium> {
    let copy =
        EmbedMedia { url: Some(media.url.clone()), proxy_url: media.proxy_url.clone(), width: None, height: None };
    let source = images::embed(instance, &copy)?;
    let mut item = MediaItem::new(source.clone(), media.width.zip(media.height));
    item.description = description.map(|d| d.to_owned().into());
    item.spoiler = spoiler;
    item.video = media.content_type.as_deref().is_some_and(|t| t.starts_with("video/"));
    Some(Medium {
        item,
        name: file_name(&media.url).into(),
        url: media.url.clone().into(),
        sharp: source.clone(),
        full: source,
    })
}

fn linked(instance: &Instance, embed: &Received, picture: &EmbedMedia) -> Option<Medium> {
    let source = images::embed(instance, picture)?;
    let url = embed.url.clone().or_else(|| picture.url.clone())?;
    let mut item = MediaItem::new(source.clone(), size_of(picture));
    item.video = embed.video.is_some();
    Some(Medium { item, url: url.clone().into(), sharp: source.clone(), full: source, name: file_name(&url).into() })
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
    let date = date.map(|d| d.strftime("%Y-%m-%d %H:%M").to_string());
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
        let (full, sharp) = (item.source.clone(), item.source.clone());
        Medium { item: item.clone(), name: file_name(&url).into(), url: url.into(), full, sharp }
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

/// What a click, a button and a menu do with the pictures of a message.
pub fn actions(media: &Rc<Vec<Medium>>, origin: &Origin, cx: &App) -> ImageActions {
    let button = cx.core().read(|s| s.settings.features.save_button);
    let (opened, saved, asked) = (media.clone(), media.clone(), media.clone());
    let (here, there) = (origin.clone(), origin.clone());
    let actions = ImageActions::default()
        .on_open(move |i, window, cx| open_medium(&opened, i, &here, window, cx))
        .on_menu(move |i, at, window, cx| {
            if let Some(medium) = asked.get(i) {
                menus::picture::open(medium.clone(), there.clone(), at, window, cx);
            }
        });
    if !button || media.iter().any(|m| m.file().is_none()) {
        return actions;
    }
    actions.on_save(move |i, _, cx| {
        if let Some(medium) = saved.get(i) {
            save(medium, cx);
        }
    })
}

/// Asks where, then downloads the original.
pub fn save(medium: &Medium, cx: &mut App) {
    if let Some(url) = medium.file() {
        files::save_as(url.to_string(), &medium.name, cx);
    }
}

/// Videos play in the browser, pictures in the viewer.
fn open_medium(media: &Rc<Vec<Medium>>, index: usize, origin: &Origin, window: &mut Window, cx: &mut App) {
    let Some(medium) = media.get(index) else { return };
    if medium.item.video {
        turbocord_ui::open_link(&medium.url, cx);
        return;
    }
    let pictures: Vec<_> = media.iter().filter(|m| !m.item.video).cloned().collect();
    let index = pictures.iter().position(|p| p == medium).unwrap_or(0);
    popups::viewer::open(pictures, index, Some(origin.clone()), window, cx);
}

fn open_attachment(file: &Attachment, cx: &App) {
    turbocord_ui::open_link(&file.url, cx);
}

fn file_card(index: usize, file: &Attachment, cx: &App) -> AnyElement {
    let lang = cx.lang();
    let name = file.filename.trim_start_matches("SPOILER_").to_owned();
    let mut detail = format::bytes(lang, file.size);
    if let Some(seconds) = file.duration_secs.filter(|s| s.is_finite()) {
        detail = format!("{} · {detail}", format::duration(seconds.clamp(1.0, 1e6) as u64));
    }
    let (opened, saved) = (file.clone(), (file.url.clone(), name.clone()));
    let open = move |_: &ClickEvent, _: &mut Window, cx: &mut App| open_attachment(&opened, cx);
    let download = move |_: &ClickEvent, _: &mut Window, cx: &mut App| files::save_as(saved.0.clone(), &saved.1, cx);
    let sound = file.content_type.as_deref().is_some_and(|t| t.starts_with("audio/"));
    if sound || file.duration_secs.is_some() || glyph_for(&name) == Glyph::Audio {
        let voice = file.duration_secs.is_some();
        let name = if voice { t::VOICE_MESSAGE.get(lang).to_owned() } else { name };
        if voice {
            detail = format!("{name} · {detail}");
        }
        let wave = file.waveform.as_deref().map(waveform).unwrap_or_default();
        return AudioCard::new(("file", index), name, detail, cx.t(media::OPEN_OUTSIDE))
            .wave(wave)
            .on_open(open)
            .on_download(download)
            .into_any_element();
    }
    FileCard::new(("file", index), name, detail).on_open(open).on_download(download).into_any_element()
}

/// The shape of a voice message, or nothing if it is something else.
fn waveform(text: &str) -> Vec<u8> {
    const MAX: usize = 1024;
    if text.len() > MAX { Vec::new() } else { BASE64_STANDARD.decode(text).unwrap_or_default() }
}

/// The resolver of a channel, ready to be given to the components.
pub fn names(channel: Key) -> Rc<dyn TextResolver> {
    Rc::new(Names::new(channel))
}

#[cfg(test)]
mod tests {
    use super::{Attachment, MediaItem, Medium, file_name, is_picture, is_video, waveform};

    #[test]
    fn names_of_linked_files() {
        assert_eq!(file_name("https://x.org/a/cat.png?width=3"), "cat.png");
        assert_eq!(file_name("https://x.org/a/"), "a");
        assert_eq!(file_name(""), "image");
    }

    #[test]
    fn shapes_of_voice_messages() {
        assert_eq!(waveform("AP8Q/w=="), [0, 255, 16, 255]);
        assert_eq!(waveform("AP8="), [0, 255]);
        assert!(waveform("not base64!").is_empty() && waveform("").is_empty());
    }

    #[test]
    fn an_avatar_is_saved_under_the_name_of_its_owner() {
        let avatar = Medium::alone("https://c.org/avatars/1/a_9d5.gif?size=1024".into(), "omar", "Omar");
        assert_eq!((avatar.name.as_ref(), avatar.item.description.as_deref()), ("omar.gif", Some("Omar")));
        assert_eq!(avatar.file().map(|u| u.as_ref()), Some("https://c.org/avatars/1/a_9d5.gif?size=1024"));
    }

    #[test]
    fn only_files_are_saved() {
        let medium = |video, url: &'static str, sharp: &'static str| Medium {
            item: MediaItem { video, ..MediaItem::new("https://c.org/small.webp", None) },
            url: url.into(),
            full: "https://c.org/full.webp".into(),
            sharp: sharp.into(),
            name: "a".into(),
        };
        let sent = medium(true, "https://c.org/a.mp4", "https://c.org/a.mp4");
        assert_eq!(sent.file().map(|u| u.as_ref()), Some("https://c.org/a.mp4"));
        assert_eq!(medium(true, "https://videos.org/watch", "https://c.org/still.png").file(), None);
        // The copy of the server: whoever has the original is not asked.
        let linked = medium(false, "https://else.org/a.png", "https://c.org/copy.png");
        assert_eq!(linked.file().map(|u| u.as_ref()), Some("https://c.org/copy.png"));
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
