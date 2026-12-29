//! The H.264 codec that Cisco publishes, for computers without one: asked before it is downloaded,
//! and removed from the settings. See "The codec of Cisco" in `docs/VOICE.md`.

use crate::{
    format,
    i18n::{Translate, video as t},
    overlay,
    shared::{AppExt, on_network, with_window},
};
use anyhow::{Context as _, ensure};
use gpui_kit::{prelude::*, *};
use std::time::Duration;
use turbocord_core::{
    Key,
    video::openh264::{BUILD, Build, HOST, InstallError, LICENCE, NOTICE, VERSION},
};
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, button},
    overlay::{dialog, dialog_body},
    theme::{ColorRole, Type, TypeExt, color},
};

/// The question on screen, or the download it led to.
struct Offer {
    /// What the user wanted when the codec was found missing.
    again: fn(&mut App),
    /// Where we were then: it is not for the people of another channel.
    call: Option<Key>,
    failed: Option<SharedString>,
    downloading: Option<Task<()>>,
}

/// One question at a time: several videos may fail at once.
#[derive(Default)]
struct Asked(Option<WeakEntity<Offer>>);

impl Global for Asked {}

/// Asks whether to download the codec. `again` is run once it is there.
pub fn offer(again: fn(&mut App), cx: &mut App) {
    if BUILD.is_none() || cx.default_global::<Asked>().0.as_ref().is_some_and(|asked| asked.upgrade().is_some()) {
        return;
    }
    with_window(cx, move |window, cx| {
        let call = call(cx);
        let view = cx.new(|_| Offer { again, call, failed: None, downloading: None });
        cx.default_global::<Asked>().0 = Some(view.downgrade());
        overlay::dialog(view, window, cx);
    });
}

fn call(cx: &App) -> Option<Key> {
    cx.core().read(|s| s.call.as_ref().map(|call| call.channel))
}

/// Without a byte for that long, the download failed.
const QUIET: Duration = Duration::from_secs(30);

fn client(quiet: Duration) -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .user_agent(turbocord_core::client::USER_AGENT)
        .referer(false)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(quiet)
        .read_timeout(quiet)
}

/// From Cisco, and nowhere else. What comes is checked before it is kept.
async fn download(build: Build) -> anyhow::Result<Vec<u8>> {
    fetch(client(QUIET).https_only(true).build()?, &build.url(), build.size as usize).await
}

async fn fetch(client: reqwest::Client, url: &str, size: usize) -> anyhow::Result<Vec<u8>> {
    let mut answer = client.get(url).send().await?;
    ensure!(answer.status().is_success(), "{HOST} answers {}", answer.status().as_u16());
    let mut file = Vec::with_capacity(size);
    while let Some(part) = answer.chunk().await? {
        ensure!(file.len() + part.len() <= size, "the file is too large");
        file.extend_from_slice(&part);
    }
    Ok(file)
}

impl Offer {
    fn start(&mut self, cx: &mut Context<Self>) {
        let Some(build) = BUILD else { return };
        let core = cx.core().clone();
        let file = on_network(cx, download(build));
        self.failed = None;
        self.downloading = Some(cx.spawn(async move |this, cx| {
            let done = async {
                let file = file.await?.with_context(|| HOST)?;
                core.install_codec(file).await.map_err(anyhow::Error::from)
            };
            let done = done.await;
            let _ = this.update(cx, |this, cx| {
                this.downloading = None;
                match done {
                    Ok(()) => {
                        // The settings say it too.
                        cx.refresh_windows();
                        let (again, wanted) = (this.again, this.call);
                        overlay::toast(cx.t(t::CODEC_READY), cx);
                        with_window(cx, move |window, cx| {
                            overlay::close(window, cx);
                            if call(cx) == wanted {
                                again(cx);
                            }
                        });
                    }
                    Err(error) => {
                        tracing::warn!("no codec: {error:#}");
                        this.failed = Some(match error.downcast_ref::<InstallError>() {
                            Some(InstallError::Damaged) => cx.t(t::CODEC_DAMAGED),
                            Some(InstallError::Io(why)) => t::codec_unwritten(cx.lang(), why).into(),
                            _ => cx.t(t::CODEC_FAILED),
                        });
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

impl Render for Offer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = format::bytes(cx.lang(), BUILD.map_or(0, |build| build.size));
        let busy = self.downloading.is_some();
        let label = if busy { t::DOWNLOADING } else { t::DOWNLOAD };
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        dialog("codec", cx.t(t::CODEC_TITLE), |window, cx| _ = overlay::close(window, cx))
            .content(
                dialog_body()
                    .child(div().child(t::codec_text(cx.lang(), HOST, size)))
                    .child(div().text_color(muted).child(cx.t(t::CODEC_LATER)))
                    .child(notice(cx))
                    .children(self.failed.clone().map(|why| div().text_color(color(ColorRole::ERROR)).child(why))),
            )
            .action(
                button("later", cx.t(t::NOT_NOW), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(
                button("download", cx.t(label), Emphasis::Filled, cx)
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.start(cx))),
            )
    }
}

/// The sentence that Cisco asks for, with its licence, wherever the codec can be turned on or off.
pub fn notice(cx: &App) -> impl IntoElement + use<> {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .type_scale(Type::Small)
        .child(div().max_w_full().child(format!("{NOTICE} ({VERSION})")))
        .child(button("licence", cx.t(t::LICENCE), Emphasis::Text, cx).on_click(|_, window, cx| {
            let view = cx.new(|_| Licence);
            overlay::dialog(view, window, cx);
        }))
}

struct Licence;

impl Render for Licence {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let height = (window.viewport_size().height - px(260.0)).clamp(px(120.0), px(480.0));
        let text = div()
            .id("licence")
            .h(height)
            .overflow_y_scroll()
            .type_scale(Type::Small)
            .children(LICENCE.split("\n\n").map(|part| div().pb(px(8.0)).child(part.replace('\n', " "))));
        dialog("cisco", cx.t(t::LICENCE), |window, cx| _ = overlay::close(window, cx))
            .width(560.0)
            .content(dialog_body().child(text))
            .action(
                button("close", cx.tr(turbocord_ui::Label::Close), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
    }
}

/// Deletes the codec. The videos that used it stop.
pub fn remove(cx: &mut App) {
    let core = cx.core().clone();
    cx.spawn(async move |cx| {
        let removed = core.remove_codec().await;
        cx.update(|cx| {
            let text = match removed {
                Ok(()) => cx.t(t::CODEC_REMOVED),
                Err(error) => t::codec_kept(cx.lang(), error).into(),
            };
            overlay::toast(text, cx);
            cx.refresh_windows();
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// A line that dies in the middle must not leave the button waiting for ever.
    #[tokio::test]
    async fn a_download_that_stops_is_given_up() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut line, _) = listener.accept().unwrap();
            let _ = line.read(&mut [0; 1024]);
            line.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 10\r\n\r\nhalf").unwrap();
            // Until the other side gives up.
            let _ = line.read(&mut [0; 1]);
        });
        let client = client(Duration::from_millis(200)).no_proxy().build().unwrap();
        let url = format!("http://{address}/");
        let fetched = fetch(client, &url, 10);
        let fetched = tokio::time::timeout(Duration::from_secs(60), fetched).await.expect("it waits for ever");
        assert!(fetched.is_err());
    }
}
