//! The game being played on this computer, when the user wants the others to see it.
//!
//! What runs is compared here with the list of games of Discord, and only the game that was found
//! leaves this computer. While it is off, nothing is read nor downloaded.

mod list;

use crate::{
    bridge::follow,
    i18n::{Text, features as t},
    shared::{self, AppExt},
};
use gpui_kit::*;
use list::{Known, Saved};
use std::{
    path::PathBuf,
    time::{Duration, SystemTime},
};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use turbocord_core::{Change, client::Game};

/// Between two looks at what runs.
const EVERY: Duration = Duration::from_secs(15);
/// New games come every day, but few of them matter at once.
const OLD: Duration = Duration::from_secs(7 * 24 * 3600);
/// Before asking again for a list that did not come.
const AGAIN: Duration = Duration::from_secs(600);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Progress {
    #[default]
    Off,
    Downloading,
    /// The list could not be downloaded.
    Failed,
    Looking,
}

#[derive(Default)]
pub struct Games {
    progress: Progress,
    /// Stops with it.
    looking: Option<Task<()>>,
    _follow: Option<Subscription>,
}

struct Shown(Entity<Games>);

impl Global for Shown {}

pub fn init(cx: &mut App) {
    let games = cx.new(|cx| {
        let follow = follow(cx, |this: &mut Games, batch, cx| {
            if batch.has(Change::Settings) {
                this.obey(cx);
            }
        });
        Games { _follow: Some(follow), ..Default::default() }
    });
    games.update(cx, Games::obey);
    cx.set_global(Shown(games));
}

/// For those who show it.
pub fn entity(cx: &App) -> Option<Entity<Games>> {
    cx.try_global::<Shown>().map(|shown| shown.0.clone())
}

impl Games {
    /// What to say when no game is known. `None` while one is looked for.
    pub fn trouble(&self) -> Option<Text> {
        match self.progress {
            Progress::Downloading => Some(t::GAMES_DOWNLOADING),
            Progress::Failed => Some(t::GAMES_FAILED),
            Progress::Off | Progress::Looking => None,
        }
    }

    fn obey(&mut self, cx: &mut Context<Self>) {
        let wanted = cx.core().read(|s| s.settings.features.detect_games);
        if wanted == self.looking.is_some() {
            return;
        }
        self.looking = None;
        self.progress = Progress::Off;
        if wanted {
            self.looking = Some(cx.spawn(async move |this, cx| look(this, cx).await));
        } else {
            cx.core().set_playing(None);
        }
        cx.notify();
    }

    fn say(&mut self, progress: Progress, cx: &mut Context<Self>) {
        if self.progress != progress {
            self.progress = progress;
            cx.notify();
        }
    }
}

async fn look(this: WeakEntity<Games>, cx: &mut AsyncApp) {
    let (core, path) = cx.update(|cx| (cx.core().clone(), cx.shared().data_dir.join("cache").join("games.json")));
    let mut known = None;
    let mut system = match System::new() {
        Ok(system) => system,
        Err(e) => return tracing::warn!("cannot know what runs: {e}"),
    };
    loop {
        if known.is_none() {
            let saved = path.clone();
            let found = cx.background_executor().spawn(async move { read(saved) }).await;
            let fresh = found.as_ref().is_some_and(|(_, fresh)| *fresh);
            known = found.map(|(known, _)| known);
            if !fresh {
                if known.is_none() {
                    let _ = this.update(cx, |this, cx| this.say(Progress::Downloading, cx));
                }
                match core.detectable_games().await {
                    Ok(all) => {
                        let saved = path.clone();
                        known = Some(cx.background_executor().spawn(async move { keep(Saved::new(all), saved) }).await);
                    }
                    // The former list is still good.
                    Err(e) => tracing::info!("no list of games: {e}"),
                }
            }
        }
        let Some(list) = known.take() else {
            let _ = this.update(cx, |this, cx| this.say(Progress::Failed, cx));
            shared::sleep(&core, AGAIN).await;
            continue;
        };
        let _ = this.update(cx, |this, cx| this.say(Progress::Looking, cx));
        let game;
        (system, known, game) = cx
            .background_executor()
            .spawn(async move {
                let game = running(&mut system, &list);
                (system, Some(list), game)
            })
            .await;
        core.set_playing(game);
        shared::sleep(&core, EVERY).await;
    }
}

/// The list of a former day, and whether it is recent enough.
fn read(path: PathBuf) -> Option<(Known, bool)> {
    let saved: Saved = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
    let written = std::fs::metadata(&path).and_then(|m| m.modified()).ok()?;
    let age = SystemTime::now().duration_since(written).unwrap_or_default();
    Some((Known::new(saved), age < OLD))
}

fn keep(saved: Saved, path: PathBuf) -> Known {
    let written = serde_json::to_vec(&saved).map_err(std::io::Error::from).and_then(|bytes| {
        path.parent().map_or(Ok(()), std::fs::create_dir_all)?;
        std::fs::write(&path, bytes)
    });
    if let Err(e) = written {
        tracing::warn!("cannot keep the list of games: {e}");
    }
    Known::new(saved)
}

/// The last game that was started.
fn running(system: &mut System, known: &Known) -> Option<Game> {
    // Neither changes while a program runs: they are read once.
    let once = UpdateKind::OnlyIfNotSet;
    let what = ProcessRefreshKind::nothing().with_exe(once).with_cmd(once).without_tasks();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, what);
    let games = system.processes().values().filter_map(|process| {
        let arguments: Vec<_> = process.cmd().iter().map(|a| a.to_string_lossy()).collect();
        let arguments = arguments.join(" ");
        let exe = process.exe().map(|path| path.to_string_lossy());
        // Through Wine, the program is only named by what it was started with.
        let first = process.cmd().first().map(|a| a.to_string_lossy());
        let (id, name) = [exe, first].into_iter().flatten().find_map(|path| known.find(&path, &arguments))?;
        Some((process.start_time(), id, name))
    });
    let (since, id, name) = games.max_by_key(|(since, ..)| *since)?;
    Some(Game { name: name.to_owned(), application: Some(id), since: since * 1000 })
}

#[cfg(test)]
mod tests {
    use super::{Known, OLD, Saved, keep, read, running};
    use std::time::{Duration, SystemTime};
    use sysinfo::System;

    /// This test is a program like another one.
    #[test]
    fn what_runs_on_this_computer_is_found() {
        let me = std::env::current_exe().unwrap();
        let name = me.file_name().unwrap().to_string_lossy().to_lowercase();
        let os = if cfg!(target_os = "macos") { "darwin" } else { "win32" };
        let list = |program: &str| {
            let games =
                serde_json::json!([{ "id": "5", "name": "Us", "executables": [{ "name": program, "os": os }] }]);
            Known::new(Saved::new(serde_json::from_value(games).unwrap()))
        };
        let mut system = System::new().unwrap();
        assert_eq!(running(&mut system, &list("surely-nobody-runs-this.exe")), None);
        let game = running(&mut system, &list(&format!(">{name}"))).expect("it runs");
        assert_eq!((game.name.as_str(), game.application.map(|id| id.0)), ("Us", Some(5)));
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis() as u64;
        assert!(game.since <= now + 2000 && game.since + 24 * 3_600_000 > now, "{} {now}", game.since);
    }

    #[test]
    fn a_list_is_kept_and_grows_old() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cache").join("games.json");
        assert!(read(path.clone()).is_none());
        keep(Saved::default(), path.clone());
        assert!(read(path.clone()).is_some_and(|(_, fresh)| fresh));
        let file = std::fs::File::options().append(true).open(&path).unwrap();
        file.set_modified(SystemTime::now() - OLD - Duration::from_secs(60)).unwrap();
        assert!(read(path.clone()).is_some_and(|(_, fresh)| !fresh));
        std::fs::write(&path, "half a li").unwrap();
        assert!(read(path).is_none());
    }
}
