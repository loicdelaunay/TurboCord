//! Saving files on the computer, with what is on its way in a corner.

use crate::{
    http::Downloads,
    i18n::{Translate, common, media as t},
    overlay::toast,
};
use futures::{StreamExt, channel::mpsc};
use gpui_kit::{prelude::*, *};
use std::{path::PathBuf, sync::Arc, time::Duration};
use turbocord_ui::{
    UiExt,
    base::IconBtn,
    icons::{Glyph, icon},
    theme::{ColorRole, Type, TypeExt, color},
};

/// The downloader, shared with the pictures, and what it is saving.
pub struct Downloader {
    pub downloads: Downloads,
    transfers: Entity<Transfers>,
}

impl Global for Downloader {}

pub fn init(downloads: Downloads, cx: &mut App) {
    let transfers = cx.new(|_| Transfers::default());
    cx.set_global(Downloader { downloads, transfers });
}

pub fn transfers(cx: &App) -> Entity<Transfers> {
    cx.global::<Downloader>().transfers.clone()
}

/// How long a finished download stays in the corner.
const STAY: Duration = Duration::from_secs(8);

enum State {
    /// Received and expected bytes; dropping the task stops it.
    Running(u64, Option<u64>, #[allow(dead_code, reason = "dropping it cancels the download")] Task<()>),
    Done,
    Failed,
}

struct Transfer {
    id: usize,
    name: SharedString,
    path: PathBuf,
    state: State,
}

#[derive(Default)]
pub struct Transfers {
    list: Vec<Transfer>,
    next: usize,
}

/// Asks for one file, or for one folder. `None` when the user gives up.
pub fn choose(folder: bool, cx: &App) -> impl Future<Output = Option<PathBuf>> + use<> {
    let options = PathPromptOptions { files: !folder, directories: folder, multiple: false, prompt: None };
    let chosen = cx.prompt_for_paths(options);
    let app = cx.to_async();
    async move {
        match chosen.await.ok()? {
            Ok(paths) => paths?.into_iter().next(),
            Err(e) => {
                // Some desktops have none, without which nothing would happen at all.
                tracing::warn!("no file chooser: {e:#}");
                app.update(|cx| toast(cx.t(common::NO_CHOOSER), cx));
                None
            }
        }
    }
}

/// Asks where to save the file at `url`, then downloads it there.
pub fn save_as(url: String, name: &str, cx: &mut App) {
    // The name comes from a stranger: only its last part is a name.
    let name = name.rsplit(['/', '\\']).next().unwrap_or("file").to_owned();
    let folder = dirs::download_dir().or_else(dirs::home_dir).unwrap_or_default();
    let chosen = cx.prompt_for_new_path(&folder, Some(&name));
    cx.spawn(async move |cx: &mut AsyncApp| {
        let path = match chosen.await {
            Ok(Ok(Some(path))) => path,
            // Without a file chooser, the downloads folder is where people look.
            Ok(Err(_)) => free(folder.join(&name)),
            _ => return,
        };
        cx.update(|cx| transfers(cx).update(cx, |this, cx| this.start(url, path, cx)));
    })
    .detach();
}

/// Never over a file that is there, when nobody was asked.
fn free(path: PathBuf) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let extension = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let other = (1..1000).map(|i| path.with_file_name(format!("{stem} ({i}){extension}")));
    std::iter::once(path.clone()).chain(other).find(|p| !p.exists()).unwrap_or(path)
}

impl Transfers {
    fn start(&mut self, url: String, path: PathBuf, cx: &mut Context<Self>) {
        self.next += 1;
        let id = self.next;
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let downloads = cx.global::<Downloader>().downloads.clone();
        let to = path.clone();
        let task = cx.spawn(async move |this, cx| {
            // Holds the last figure only: drawing each piece received would be a waste.
            let (mut tell, mut told) = mpsc::channel(1);
            let mut percent = None;
            let progress = Arc::new(parking_lot::Mutex::new((0, None)));
            let shared = progress.clone();
            let saved = downloads.save(url, &to, move |received, total: Option<u64>| {
                *shared.lock() = (received, total);
                let now = total.map_or(received >> 20, |total| received * 100 / total.max(1));
                if percent != Some(now) {
                    percent = Some(now);
                    let _ = tell.try_send(());
                }
            });
            let show = async {
                while told.next().await.is_some() {
                    let (received, total) = *progress.lock();
                    let _ = this.update(cx, |this, cx| this.moved(id, received, total, cx));
                }
            };
            let (saved, ()) = futures::join!(saved, show);
            let done = saved.is_ok();
            let _ = this.update(cx, |this, cx| {
                this.set(id, if done { State::Done } else { State::Failed }, cx);
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(STAY).await;
                    let _ = this.update(cx, |this, cx| this.remove(id, cx));
                })
                .detach();
            });
        });
        self.list.push(Transfer { id, name: name.into(), path, state: State::Running(0, None, task) });
        cx.notify();
    }

    fn moved(&mut self, id: usize, received: u64, total: Option<u64>, cx: &mut Context<Self>) {
        if let Some(Transfer { state: State::Running(r, t, _), .. }) = self.list.iter_mut().find(|t| t.id == id) {
            (*r, *t) = (received, total);
            cx.notify();
        }
    }

    fn set(&mut self, id: usize, state: State, cx: &mut Context<Self>) {
        if let Some(transfer) = self.list.iter_mut().find(|t| t.id == id) {
            // The task that calls this is the one being replaced: it has to end by itself.
            if let State::Running(.., task) = std::mem::replace(&mut transfer.state, state) {
                task.detach();
            }
            cx.notify();
        }
    }

    fn remove(&mut self, id: usize, cx: &mut Context<Self>) {
        self.list.retain(|t| t.id != id);
        cx.notify();
    }

    fn card(&self, transfer: &Transfer, cx: &Context<Self>) -> impl IntoElement + use<> {
        let m = *cx.ui().metrics();
        let (id, lang) = (transfer.id, cx.lang());
        let name = &transfer.name;
        let (glyph, text, bar) = match &transfer.state {
            State::Running(received, total, _) => {
                let bar = total.map(|total| *received as f32 / total.max(1) as f32);
                (Glyph::Download, t::downloading(lang, name), Some(bar))
            }
            State::Done => (Glyph::CheckCircle, t::downloaded(lang, name), None),
            State::Failed => (Glyph::Error, t::download_failed(lang, name), None),
        };
        let running = bar.is_some();
        let ink = if matches!(transfer.state, State::Failed) { ColorRole::ERROR } else { ColorRole::PRIMARY };
        let path = transfer.path.clone();
        let show = matches!(transfer.state, State::Done).then(|| {
            IconBtn::new("show", Glyph::Folder, cx.t(t::SHOW_FOLDER))
                .size(24.0)
                .icon_size(16.0)
                .on_click(move |_, _, cx| cx.reveal_path(&path))
        });
        div()
            .id(("transfer", id))
            .role(Role::Status)
            .aria_label(text.clone())
            .occlude()
            .flex()
            .flex_col()
            .w(px(340.0))
            .p(px(m.gap * 1.5))
            .gap(px(m.gap))
            .rounded(cx.ui().radius(12.0))
            .shadow_lg()
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
            .text_color(color(ColorRole::ON_SURFACE))
            .type_scale(Type::Body)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(m.gap))
                    .child(icon(glyph, px(m.icon)).text_color(color(ink)))
                    .child(div().flex_1().min_w_0().truncate().child(text))
                    .children(show)
                    .child(
                        IconBtn::new("close", Glyph::Close, cx.t(if running { t::CANCEL } else { t::CLOSE }))
                            .size(24.0)
                            .icon_size(16.0)
                            .on_click(cx.listener(move |this, _, _, cx| this.remove(id, cx))),
                    ),
            )
            .children(bar.map(|share| {
                // Without a known size, an empty bar: how much is left is not known.
                div().w_full().h(px(4.0)).rounded_full().bg(color(ColorRole::SECONDARY_CONTAINER)).child(
                    div()
                        .h_full()
                        .w(relative(share.unwrap_or(0.0).clamp(0.0, 1.0)))
                        .rounded_full()
                        .bg(color(ColorRole::PRIMARY)),
                )
            }))
    }
}

impl Render for Transfers {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cards: Vec<_> = self.list.iter().map(|t| self.card(t, cx)).collect();
        div().absolute().right(px(16.0)).bottom(px(80.0)).flex().flex_col().gap(px(8.0)).children(cards)
    }
}

#[cfg(test)]
mod tests {
    use super::free;

    #[test]
    fn nothing_is_overwritten_without_asking() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cat.png");
        assert_eq!(free(path.clone()), path);
        std::fs::write(&path, "").unwrap();
        std::fs::write(dir.path().join("cat (1).png"), "").unwrap();
        assert_eq!(free(path), dir.path().join("cat (2).png"));
    }
}
