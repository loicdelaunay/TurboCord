//! Saving files on the computer.

use crate::{
    http::Downloads,
    i18n::{Translate, chat as t, common},
    overlay::toast,
};
use gpui_kit::{App, AsyncApp, Global, PathPromptOptions};
use std::path::PathBuf;

/// The downloader, shared with the pictures.
pub struct Downloader(pub Downloads);

impl Global for Downloader {}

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
    let downloads = cx.global::<Downloader>().0.clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let path = match chosen.await {
            Ok(Ok(Some(path))) => path,
            // Without a file chooser, the downloads folder is where people look.
            Ok(Err(_)) => folder.join(&name),
            _ => return,
        };
        let saved = downloads.save(url, &path).await;
        cx.update(|cx| {
            let text = if saved.is_ok() { t::SAVED_FILE } else { t::DOWNLOAD_FAILED };
            toast(cx.t(text), cx);
        });
    })
    .detach();
}
