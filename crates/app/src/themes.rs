//! The user's themes: their files, where new ones come from, and what is wrong
//! with those that cannot be read.

use crate::{
    i18n::{Lang, Text, Translate, themes as t},
    interface,
    look::{self, Look},
    overlay::{self, Confirm},
    shared::{AppExt, on_network, with_window},
};
use gpui_kit::{App, AsyncApp, SharedString, prelude::*};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use turbocord_theme::{
    Error, Expected, Library, Parsed, Problem, ProblemKind, Rgb, Source, Theme, Watcher, save, seed_from_image, slug,
    system_accent,
};

/// Made from the colour of the system or of a picture.
pub const MATERIAL_YOU: &str = "material-you";
/// Longer than any theme.
const MAX_THEME: usize = 64 << 10;
const TIMEOUT: Duration = Duration::from_secs(20);

pub fn dir(cx: &App) -> PathBuf {
    cx.shared().data_dir.join("themes")
}

/// Reads the files again, off the interface.
pub fn reload(cx: &mut App) {
    let dir = dir(cx);
    let read = cx.background_spawn(async move { Library::load(&dir) });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let library = read.await;
        cx.update(|cx| {
            look::set_library(library, cx);
            cx.refresh_windows();
        });
    })
    .detach();
}

/// Reloads after each change of the folder, for as long as this is kept.
pub fn watch(cx: &App) -> Option<Watcher> {
    let (changed, mut changes) = futures::channel::mpsc::unbounded();
    let watcher = Watcher::new(&dir(cx), move || _ = changed.unbounded_send(()));
    cx.spawn(async move |cx: &mut AsyncApp| {
        use futures::StreamExt;
        while changes.next().await.is_some() {
            cx.update(reload);
        }
    })
    .detach();
    watcher.inspect_err(|e| tracing::warn!("themes will not follow their files: {e}")).ok()
}

/// Writes a theme, then shows it as the chosen one.
pub fn keep(theme: Theme, cx: &mut App) {
    let dir = dir(cx);
    let id = theme.id.clone();
    let write = cx.background_spawn(async move { save(&dir, &theme).map(|_| Library::load(&dir)) });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let done = write.await;
        cx.update(|cx| match done {
            Ok(library) => {
                look::set_library(library, cx);
                cx.core().update_settings(|s| s.theme = id);
                cx.refresh_windows();
            }
            Err(e) => {
                tracing::warn!("a theme was not saved: {e}");
                overlay::toast(cx.t(t::FAILED), cx);
            }
        });
    })
    .detach();
}

/// An identifier that no theme has, made from a name.
pub fn free_id(name: &str, library: &Library) -> String {
    let base = slug(name);
    let taken = |id: &str| library.get(id).is_some();
    if !taken(&base) {
        return base;
    }
    (2..).map(|n| format!("{base}-{n}")).find(|id| !taken(id)).unwrap_or(base)
}

/// A copy to modify, with a name of its own.
pub fn duplicate(theme: &Theme, cx: &App) -> Theme {
    let name: String = t::copy_of(cx.lang(), &theme.name).chars().take(64).collect();
    let id = free_id(&name, &cx.global::<Look>().library);
    Theme { id, name, ..theme.clone() }
}

pub fn delete(id: &str, cx: &mut App) {
    let Some(Source::File(path)) = cx.global::<Look>().library.get(id).map(|e| e.source.clone()) else { return };
    if let Err(e) = std::fs::remove_file(&path) {
        tracing::warn!("a theme was not deleted: {e}");
        return overlay::toast(cx.t(t::FAILED), cx);
    }
    // The built-in theme with this name, if any, comes back; else the default one.
    let former = cx.core().read(|s| s.settings.theme == id);
    if former && Library::built_in().get(id).is_none() {
        cx.core().update_settings(|s| s.theme = turbocord_core::Settings::default().theme);
    }
    reload(cx);
}

/// The text of a theme, with the comments of its author when it has a file.
pub fn text_of(id: &str, cx: &App) -> Option<String> {
    let entry = cx.global::<Look>().library.get(id)?;
    let file = if let Source::File(path) = &entry.source { std::fs::read_to_string(path).ok() } else { None };
    Some(file.unwrap_or_else(|| entry.theme.to_toml()))
}

// ---- Material You -----------------------------------------------------------

fn material_you(seed: Rgb) -> Theme {
    Theme::new(MATERIAL_YOU, "Material You", seed)
}

/// `follow`: the system decides again at each start.
pub fn use_seed(seed: Rgb, follow: bool, cx: &mut App) {
    interface::update(cx, |i| i.follow_accent = follow);
    // What the user changed in the former one stays.
    let former = cx.global::<Look>().library.get(MATERIAL_YOU).map(|e| e.theme.clone());
    keep(Theme { seed, ..former.unwrap_or_else(|| material_you(seed)) }, cx);
}

pub fn use_accent(cx: &mut App) {
    let read = cx.background_spawn(async { system_accent() });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let accent = read.await;
        cx.update(|cx| match accent {
            Some(seed) => use_seed(seed, true, cx),
            None => overlay::toast(cx.t(t::NO_ACCENT), cx),
        });
    })
    .detach();
}

/// At start: the colour of the system may have changed since.
pub fn follow_accent(cx: &mut App) {
    let wanted = interface::read(cx.core()).follow_accent && cx.core().read(|s| s.settings.theme == MATERIAL_YOU);
    let known = cx.global::<Look>().library.get(MATERIAL_YOU).map(|e| e.theme.seed);
    if !wanted {
        return;
    }
    let read = cx.background_spawn(async { system_accent() });
    cx.spawn(async move |cx: &mut AsyncApp| {
        if let Some(seed) = read.await.filter(|seed| known != Some(*seed)) {
            cx.update(|cx| use_seed(seed, true, cx));
        }
    })
    .detach();
}

/// Colours of a picture, best first. Empty when it cannot be read.
pub async fn seeds(picture: PathBuf, cx: &mut AsyncApp) -> Vec<Rgb> {
    cx.background_spawn(async move { seed_from_image(&picture).unwrap_or_default() }).await
}

// ---- Import -----------------------------------------------------------------

/// Where to download a theme from: an address of GitHub, or `owner/repo`, whose
/// file is then `theme.toml`, or `owner/repo/some/file.toml`.
pub fn address(text: &str) -> Option<String> {
    const RAW: &str = "https://raw.githubusercontent.com/";
    let text = text.trim();
    if let Some(path) = text.strip_prefix(RAW) {
        return (path.split('/').count() >= 4 && is_plain(path)).then(|| text.to_owned());
    }
    let path = text.strip_prefix("https://github.com/").unwrap_or(text);
    let path = path.strip_prefix("github.com/").unwrap_or(path).trim_end_matches('/');
    if !is_plain(path) {
        return None;
    }
    let parts: Vec<&str> = path.split('/').collect();
    Some(match parts.as_slice() {
        [owner, repo] => format!("{RAW}{owner}/{}/HEAD/theme.toml", repo.trim_end_matches(".git")),
        [owner, repo, "blob" | "raw", revision, file @ ..] if !file.is_empty() => {
            format!("{RAW}{owner}/{repo}/{revision}/{}", file.join("/"))
        }
        [owner, repo, file @ ..] if file.last().is_some_and(|f| f.ends_with(".toml")) => {
            format!("{RAW}{owner}/{repo}/HEAD/{}", file.join("/"))
        }
        _ => return None,
    })
}

fn is_plain(path: &str) -> bool {
    let part = |p: &str| !p.is_empty() && !matches!(p, "." | "..");
    let safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | '%');
    path.chars().all(safe) && path.split('/').all(part)
}

/// Downloads the text of a theme.
pub fn download(url: String, cx: &App) -> impl Future<Output = anyhow::Result<String>> + use<> {
    let work = on_network(cx, async move {
        let mut response =
            crate::start::update::client()?.get(url).timeout(TIMEOUT).send().await?.error_for_status()?;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            anyhow::ensure!(bytes.len() + chunk.len() <= MAX_THEME, "too big to be a theme");
            bytes.extend_from_slice(&chunk);
        }
        Ok(String::from_utf8(bytes)?)
    });
    async move { work.await? }
}

/// The name of a theme that comes without any.
pub const UNNAMED: &str = "imported";

/// Checks the text of a theme, then keeps it as it is, comments included.
/// `name` gives it an identifier when it has none.
pub fn import(text: String, name: &str, cx: &mut App) -> Result<(), Vec<SharedString>> {
    let lang = cx.lang();
    let Parsed { mut theme, .. } = Theme::parse(&text, &slug(name)).map_err(|p| describe_all(&p, lang))?;
    if theme.id == name && matches!(name, UNNAMED | "theme") {
        // Many repositories name their file like this: its title says more.
        theme.id = slug(&theme.name);
    }
    let owner = cx.global::<Look>().library.get(&theme.id).map(|e| e.source.clone());
    match owner {
        // Its own file, whatever its name.
        Some(Source::File(path)) => {
            let question = Confirm {
                title: t::replace_title(lang, &theme.name).into(),
                text: cx.t(t::REPLACE_TEXT),
                action: cx.t(t::REPLACE),
                danger: false,
            };
            with_window(cx, move |window, cx| {
                overlay::confirm(question, window, cx, move |_, cx| write(&path, &text, &theme, cx));
            });
        }
        _ => {
            let path = dir(cx).join(format!("{}.toml", theme.id));
            write(&path, &text, &theme, cx);
        }
    }
    Ok(())
}

fn write(path: &Path, text: &str, theme: &Theme, cx: &mut App) {
    let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(path, text));
    if let Err(e) = written {
        tracing::warn!("a theme was not written: {e}");
        return overlay::toast(cx.t(t::FAILED), cx);
    }
    look::set_library(Library::load(&dir(cx)), cx);
    let id = theme.id.clone();
    cx.core().update_settings(|s| s.theme = id);
    overlay::toast(t::imported(cx.lang(), &theme.name), cx);
    cx.refresh_windows();
}

// ---- What is wrong ----------------------------------------------------------

pub fn describe_error(error: &Error, lang: Lang) -> Vec<SharedString> {
    match error {
        Error::Invalid(problems) => describe_all(problems, lang),
        Error::TooBig => vec![t::TOO_BIG.get(lang).into()],
        other => vec![other.to_string().into()],
    }
}

pub fn describe_all(problems: &[Problem], lang: Lang) -> Vec<SharedString> {
    problems.iter().map(|p| describe(p, lang)).collect()
}

fn describe(problem: &Problem, lang: Lang) -> SharedString {
    let field = &problem.field;
    let fixed = |text: Text| text.get(lang).to_owned();
    let what = match &problem.kind {
        ProblemKind::Syntax(reason) => t::syntax(lang, reason),
        ProblemKind::Missing => t::missing(lang, field),
        ProblemKind::Unknown { suggestion: Some(near) } => t::unknown_near(lang, field, near),
        ProblemKind::Unknown { suggestion: None } => t::unknown(lang, field),
        ProblemKind::WrongType(Expected::Text) => t::wrong_text(lang, field),
        ProblemKind::WrongType(Expected::Number) => t::wrong_number(lang, field),
        ProblemKind::WrongType(Expected::Table) => t::wrong_table(lang, field),
        ProblemKind::WrongType(Expected::Color) | ProblemKind::InvalidColor => t::wrong_color(lang, field),
        ProblemKind::OutOfRange { min, max } => t::out_of_range(lang, field, min, max),
        ProblemKind::UnknownValue { allowed } => t::unknown_value(lang, field, allowed.join(", ")),
        ProblemKind::InvalidId => t::invalid_id(lang, field),
        ProblemKind::TooLong { max } => t::too_long(lang, field, max),
        ProblemKind::DuplicateId => fixed(t::DUPLICATE_ID),
    };
    t::line(lang, problem.line, what).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_of_themes() {
        let raw = |path: &str| Some(format!("https://raw.githubusercontent.com/{path}"));
        for (typed, expected) in [
            ("ana/themes", raw("ana/themes/HEAD/theme.toml")),
            ("https://github.com/ana/themes.git", raw("ana/themes/HEAD/theme.toml")),
            ("https://github.com/ana/themes/", raw("ana/themes/HEAD/theme.toml")),
            ("ana/themes/dark/night.toml", raw("ana/themes/HEAD/dark/night.toml")),
            ("https://github.com/ana/themes/blob/main/dark/night.toml", raw("ana/themes/main/dark/night.toml")),
            (" https://raw.githubusercontent.com/a/b/main/x.toml ", raw("a/b/main/x.toml")),
            ("https://raw.githubusercontent.com/a/b", None),
            ("https://example.com/a/b/main/x.toml", None),
            ("http://github.com/ana/themes", None),
            ("ana/themes/../../x.toml", None),
            ("ana/themes/readme.md", None),
            ("ana", None),
            ("", None),
        ] {
            assert_eq!(address(typed), expected, "{typed}");
        }
    }

    #[test]
    fn problems_name_their_line() {
        let problems = Theme::parse("name = 'x'\nseed = 'red'\ncontrast = 5", "x").unwrap_err();
        let said = describe_all(&problems, Lang::French);
        assert_eq!(said[0], "Ligne 2 : « seed » doit être une couleur comme \"#C4552D\"");
        assert_eq!(said[1], "Ligne 3 : « contrast » doit être entre -1 et 1");
        let broken = Theme::parse("name = ", "x").unwrap_err();
        assert!(describe_all(&broken, Lang::English)[0].starts_with("Line 1: this is not valid TOML"));
    }

    #[test]
    fn copies_get_an_identifier_of_their_own() {
        let library = Library::built_in();
        assert_eq!(free_id("Blurple", &library), "blurple-2");
        assert_eq!(free_id("Something else", &library), "something-else");
    }
}
