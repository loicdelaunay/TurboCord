//! What a shared screen looks like before one watches it: a small picture that its author sends from
//! time to time, in a bubble over whoever shares. Ours is sent here, for the others.

use super::show;
use crate::{
    bridge::follow,
    i18n::{Translate, video as t},
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use image::{ExtendedColorType, ImageEncoder, RgbImage, codecs::jpeg::JpegEncoder};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use turbocord_core::{Change, Key, Snowflake, state::VideoId};
use turbocord_ui::{
    UiExt,
    avatar::Avatar,
    base::tip_view,
    channels::live_tag,
    media::{Fit, Picture, Source},
    theme::{ColorRole, Type, TypeExt, color},
};

/// Large enough to recognise a game or a document, too small to read it.
const SIZE: (u32, u32) = (480, 270);
const SHOWN: Size<Pixels> = size(px(288.0), px(162.0));
/// Asked again after that.
const FRESH: Duration = Duration::from_secs(60);
/// Before our first one: the window that is shared has had the time to come up.
const FIRST: Duration = Duration::from_secs(4);
const EVERY: Duration = Duration::from_secs(300);

/// What the servers answered lately.
#[derive(Default)]
struct Known(HashMap<Key, (Instant, Option<SharedString>)>);

impl Global for Known {}

/// In the bubble of someone who shares their screen.
struct Peek {
    name: SharedString,
    avatar: Option<Source>,
    /// `None` while it is asked for.
    picture: Option<Option<SharedString>>,
}

/// For GPUI's `tooltip`: nothing is asked before the pointer stays there.
pub fn bubble(
    channel: Key,
    user: Snowflake,
    name: SharedString,
    avatar: Option<Source>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |_, cx| {
        let (name, avatar) = (name.clone(), avatar.clone());
        cx.new(|cx| Peek { name, avatar, picture: ask(channel, user, cx) }).into()
    }
}

/// What is known already. Otherwise the view is told once the server has answered.
fn ask(channel: Key, user: Snowflake, cx: &mut Context<Peek>) -> Option<Option<SharedString>> {
    let person = channel.with(user);
    let known = &mut cx.default_global::<Known>().0;
    known.retain(|_, (when, _)| when.elapsed() < FRESH);
    if let Some((_, picture)) = known.get(&person) {
        return Some(picture.clone());
    }
    let core = cx.core().clone();
    cx.spawn(async move |this, cx| {
        let picture = match core.stream_preview(channel, user).await {
            Ok(picture) => picture.map(SharedString::from),
            Err(e) => {
                tracing::debug!("no preview: {e}");
                None
            }
        };
        cx.update(|cx| cx.default_global::<Known>().0.insert(person, (Instant::now(), picture.clone())));
        let _ = this.update(cx, |this, cx| {
            this.picture = Some(picture);
            cx.notify();
        });
    })
    .detach();
    None
}

impl Render for Peek {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let quiet = |text| {
            div()
                .flex()
                .size_full()
                .items_center()
                .justify_center()
                .text_center()
                .p(px(8.0))
                .type_scale(Type::Small)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(cx.t(text))
        };
        let picture = match &self.picture {
            None => quiet(t::CONNECTING).into_any_element(),
            Some(None) => quiet(t::NO_PREVIEW).into_any_element(),
            Some(Some(url)) => Picture::new("preview", url.clone(), SHOWN)
                .fit(Fit::Contain)
                .radius(px(8.0))
                .failed(quiet(t::NO_PREVIEW))
                .into_any_element(),
        };
        let head = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(Avatar::new("avatar", self.name.clone(), 24.0).image(self.avatar.clone()))
            .child(div().flex_1().min_w_0().truncate().type_scale(Type::Label).child(self.name.clone()))
            .child(live_tag(cx.t(t::LIVE)));
        let frame = div()
            .w(SHOWN.width)
            .h(SHOWN.height)
            .rounded(cx.ui().radius(8.0))
            .overflow_hidden()
            .bg(color(ColorRole::SURFACE_CONTAINER_LOWEST))
            .child(picture);
        let old = matches!(self.picture, Some(Some(_))).then(|| {
            let line = div().type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT));
            line.child(cx.t(t::PREVIEW_OLD))
        });
        let content = div().flex().flex_col().gap(px(8.0)).w(SHOWN.width).child(head).child(frame).children(old);
        tip_view(content, cx)
    }
}

/// Sends what our own shared screen looks like, for as long as it is shared.
struct Sender {
    sending: Option<(VideoId, Task<()>)>,
    _follow: Subscription,
}

struct Sending(#[expect(dead_code, reason = "lives as long as the application")] Entity<Sender>);

impl Global for Sending {}

pub fn init(cx: &mut App) {
    let sender = cx.new(|cx| {
        let follow = follow(cx, |this: &mut Sender, batch, cx| {
            if batch.has(Change::Call) {
                this.obey(cx);
            }
        });
        Sender { sending: None, _follow: follow }
    });
    cx.set_global(Sending(sender));
}

impl Sender {
    fn obey(&mut self, cx: &mut Context<Self>) {
        let ours = cx.core().read(|s| {
            let call = s.call.as_ref()?;
            let live = s.videos.screen.as_ref().is_some_and(|sent| !sent.formats.is_empty());
            let me = s.instance(call.channel.instance)?.me.id;
            live.then(|| VideoId { person: call.channel.with(me), screen: true })
        });
        if self.sending.as_ref().map(|(video, _)| *video) != ours {
            self.sending = ours.map(|video| (video, cx.spawn(async move |_, cx| send(video, cx).await)));
        }
    }
}

async fn send(video: VideoId, cx: &mut AsyncApp) {
    let core = cx.update(|cx| cx.core().clone());
    crate::shared::sleep(&core, FIRST).await;
    loop {
        if let Some(picture) = show::still(video, SIZE, cx).await
            && let Some(file) = cx.background_executor().spawn(async move { jpeg(&picture) }).await
            && let Err(e) = core.set_stream_preview(file).await
        {
            // A server without them: asking again would change nothing.
            tracing::debug!("the preview of our screen was not taken: {e}");
            return;
        }
        crate::shared::sleep(&core, EVERY).await;
    }
}

/// No larger than what is asked for.
fn jpeg(picture: &RenderImage) -> Option<Vec<u8>> {
    let size = picture.size(0);
    let (width, height) = (u32::try_from(size.width.0).ok()?, u32::try_from(size.height.0).ok()?);
    // Blue comes first in what is drawn.
    let pixels = picture.as_bytes(0)?.as_chunks::<4>().0.iter().flat_map(|[b, g, r, _]| [*r, *g, *b]).collect();
    let whole = RgbImage::from_raw(width, height, pixels)?;
    let (width, height) = turbocord_core::video::fit((width, height), SIZE);
    let small = image::imageops::thumbnail(&whole, width, height);
    let mut file = Vec::new();
    JpegEncoder::new_with_quality(&mut file, 80).write_image(&small, width, height, ExtendedColorType::Rgb8).ok()?;
    Some(file)
}

#[cfg(test)]
mod tests {
    use super::{SIZE, jpeg};

    #[test]
    fn a_preview_is_small_and_has_the_right_colours() {
        let red = [0, 0, 255, 255].repeat(1280 * 720);
        let picture = turbocord_ui::video::picture(1280, 720, red).unwrap();
        let file = jpeg(&picture).unwrap();
        let read = image::load_from_memory(&file).unwrap().to_rgb8();
        assert_eq!(read.dimensions(), SIZE);
        let [r, g, b] = read.get_pixel(200, 100).0;
        assert!(r > 240 && g < 15 && b < 15, "{r} {g} {b}");
    }
}
