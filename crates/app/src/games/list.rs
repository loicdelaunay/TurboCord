//! The games that Discord recognises, and how: by the end of the path of what runs.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use turbocord_core::{Snowflake, client::DetectableGame};

/// What is kept of the list, for this system only: a twentieth of what is downloaded.
#[derive(Serialize, Deserialize, Default)]
pub struct Saved {
    games: Vec<Game>,
}

#[derive(Serialize, Deserialize)]
struct Game {
    id: Snowflake,
    name: Box<str>,
    programs: Vec<Program>,
}

#[derive(Serialize, Deserialize)]
struct Program {
    /// In lowercase, with `/`.
    end: Box<str>,
    /// `end` is the whole name of the file, wherever it is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    whole: bool,
    /// To be found among its arguments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    arguments: Option<Box<str>>,
}

impl Saved {
    pub fn new(all: Vec<DetectableGame>) -> Self {
        // Those of Windows run on Linux too, through Proton.
        let ours = |os: &str| match os {
            "win32" => cfg!(any(windows, target_os = "linux")),
            "darwin" => cfg!(target_os = "macos"),
            "linux" => cfg!(target_os = "linux"),
            _ => false,
        };
        let games = all.into_iter().filter_map(|game| {
            let programs = game.executables.into_iter().filter(|e| ours(&e.os) && !e.is_launcher);
            let programs: Vec<_> = programs
                .filter_map(|e| {
                    let name = e.name.to_lowercase().replace('\\', "/");
                    let whole = name.starts_with('>');
                    let end = name.trim_start_matches(['>', '/']);
                    let arguments = e.arguments.filter(|a| !a.is_empty()).map(|a| a.to_lowercase().into());
                    (!end.is_empty()).then(|| Program { end: end.into(), whole, arguments })
                })
                .collect();
            (!programs.is_empty()).then(|| Game { id: game.id, name: game.name.into(), programs })
        });
        Self { games: games.collect() }
    }
}

/// The same list, to search in.
pub struct Known {
    games: Vec<Game>,
    /// By name of file: the game, and which of its programs.
    files: HashMap<Box<str>, Vec<(u32, u32)>>,
}

fn file_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

impl Known {
    pub fn new(Saved { games }: Saved) -> Self {
        let mut files: HashMap<Box<str>, Vec<_>> = HashMap::new();
        for (i, game) in games.iter().enumerate() {
            for (j, program) in game.programs.iter().enumerate() {
                files.entry(file_of(&program.end).into()).or_default().push((i as u32, j as u32));
            }
        }
        Self { games, files }
    }

    /// The game that a program belongs to. Nothing when several could be: many are `game.exe`.
    pub fn find(&self, path: &str, arguments: &str) -> Option<(Snowflake, &str)> {
        let path = path.to_lowercase().replace('\\', "/");
        let arguments = arguments.to_lowercase();
        // The list often has one name for a game built for two kinds of processors.
        let plain = ["", ".x64", "_64", "x64", "64"].into_iter().map(|mark| match mark {
            "" => path.clone(),
            mark => path.replace(mark, ""),
        });
        plain.into_iter().find_map(|path| self.best(&path, &arguments))
    }

    fn best(&self, path: &str, arguments: &str) -> Option<(Snowflake, &str)> {
        let mut best: Option<(usize, u32)> = None;
        let mut doubt = false;
        for &(game, program) in self.files.get(file_of(path))? {
            let Program { end, whole, arguments: wanted } = &self.games[game as usize].programs[program as usize];
            let there = match path.strip_suffix(&**end) {
                Some(before) => *whole || before.is_empty() || before.ends_with('/'),
                None => false,
            };
            if !there || wanted.as_ref().is_some_and(|w| !arguments.contains(&**w)) {
                continue;
            }
            // The more it says, the surer it is.
            let sure = end.matches('/').count() * 2 + usize::from(wanted.is_some());
            match best {
                Some((known, other)) if known == sure => doubt |= other != game,
                Some((known, _)) if known > sure => {}
                _ => (best, doubt) = (Some((sure, game)), false),
            }
        }
        let (_, game) = best.filter(|_| !doubt)?;
        let game = &self.games[game as usize];
        Some((game.id, &game.name))
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.games.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known() -> Known {
        let os = if cfg!(target_os = "macos") { "darwin" } else { "win32" };
        let game = |id: u64, name: &str, programs: &[(&str, Option<&str>, bool)]| {
            let programs: Vec<_> = programs
                .iter()
                .map(|(name, arguments, launcher)| {
                    serde_json::json!({ "name": name, "os": os, "is_launcher": launcher, "arguments": arguments })
                })
                .collect();
            serde_json::json!({ "id": id.to_string(), "name": name, "executables": programs, "hook": true })
        };
        let all = serde_json::json!([
            game(1, "Counter-Strike 2", &[("win64/cs2.exe", None, false)]),
            game(2, "Team Fortress 2", &[(">hl2.exe", Some("-game tf"), false)]),
            game(3, "Half-Life 2", &[("hl2.exe", None, false)]),
            game(4, "One", &[("one/game.exe", None, false), ("game.exe", None, false)]),
            game(5, "Two", &[("game.exe", None, false)]),
            game(6, "Shop", &[("shop.exe", None, true)]),
            game(7, "Chess", &[("chess.exe", None, false)]),
            { "id": "8", "name": "Elsewhere", "executables": [{ "name": "x", "os": "other" }] },
        ]);
        let saved = Saved::new(serde_json::from_value(all).unwrap());
        // As it comes back from the disk.
        Known::new(serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap())
    }

    #[test]
    fn a_game_is_known_by_what_runs() {
        let known = known();
        assert_eq!(known.len(), 6, "no launcher, nothing of another system");
        let find = |path, arguments| known.find(path, arguments).map(|(id, _)| id.0);
        assert_eq!(find(r"C:\Steam\common\CS2\game\bin\Win64\cs2.exe", ""), Some(1));
        assert_eq!(find(r"C:\other\cs2.exe", ""), None, "not where it should be");
        assert_eq!(find("/games/hl2.exe", "hl2.exe -steam -game tf"), Some(2));
        assert_eq!(find("/games/hl2.exe", "-game other"), Some(3));
        // Two games have a program of that name, and only its folder tells which.
        assert_eq!(find("/games/One/game.exe", ""), Some(4));
        assert_eq!(find("/games/two/game.exe", ""), None);
        assert_eq!(find(r"D:\Chess\chess_64.exe", ""), Some(7));
        assert_eq!(find(r"D:\Chess\mychess.exe", ""), None);
        assert_eq!((find("shop.exe", ""), find("", ""), find("/", "")), (None, None, None));
        assert_eq!(known.find("chess.exe", "").unwrap().1, "Chess");
    }
}
