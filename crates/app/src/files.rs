//! Saving files on the computer.

use crate::{
    http::Downloads,
    i18n::{Translate, chat as t},
    overlay::toast,
};
use gpui_kit::{App, AsyncApp, Global};

/// The downloader, shared with the pictures.
pub struct Downloader(pub Downloads);

impl Global for Downloader {}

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
