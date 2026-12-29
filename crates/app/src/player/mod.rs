//! What plays on this computer, whatever plays it, and how to drive it. The system
//! tells: no player nor service is asked for an account, and nothing is polled.
//!
//! Players are programs like any other: what they say is bounded and checked here
//! before anything else sees it.

#![cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code, reason = "nothing tells there"))]

mod card;
#[cfg(all(test, target_os = "linux"))]
mod fake;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;
#[cfg(not(any(target_os = "linux", windows)))]
mod system {
    /// macOS only lets an application know about its own media.
    pub fn listen(_: super::Tell, _: &turbocord_core::Core) -> Option<Box<dyn super::System>> {
        None
    }
}

pub use card::PlayerCard;

use futures::channel::mpsc;
use std::time::{Duration, Instant};
use turbocord_ui::media::Source;

/// Whether this system tells what plays.
pub const AVAILABLE: bool = cfg!(any(target_os = "linux", windows));

/// Titles and names are cut there.
const MAX_TEXT: usize = 200;
/// More than that at once is a program gone wrong.
const MAX_PLAYERS: usize = 16;
/// Longer than that is not a track: some players tell it of a live stream.
const MAX_LENGTH: Duration = Duration::from_secs(100 * 3600);

/// What the user asks of a player.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Order {
    Previous,
    /// Plays or pauses.
    Toggle,
    Next,
    Seek(Duration),
    Volume(f32),
}

/// The players of the system. Stops listening when dropped.
trait System {
    fn order(&self, player: &str, order: Order);
}

/// Where a system sends everything that plays or is paused, each time it changes.
type Tell = mpsc::UnboundedSender<Vec<Playing>>;

/// What a player allows.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
struct Can {
    previous: bool,
    toggle: bool,
    next: bool,
    seek: bool,
}

#[derive(Clone, PartialEq, Debug)]
struct Playing {
    /// Known by the system only.
    id: String,
    /// Name of the player.
    player: String,
    title: String,
    artist: String,
    cover: Option<Source>,
    paused: bool,
    can: Can,
    line: Option<Line>,
    /// From 0 to 1, when it can be changed.
    volume: Option<f32>,
}

impl Playing {
    /// Whether nothing would look different.
    fn looks_like(&self, other: &Self, now: Instant) -> bool {
        let lines = match (&self.line, &other.line) {
            (Some(a), Some(b)) => a.agrees(b, now),
            (a, b) => a.is_none() && b.is_none(),
        };
        lines && Self { line: None, ..self.clone() } == Self { line: None, ..other.clone() }
    }
}

/// Where a track is: told once, then worked out.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Line {
    length: Duration,
    at: Duration,
    told: Instant,
    /// 0 when paused.
    speed: f64,
}

impl Line {
    /// Times in seconds. `None` without a length one can believe.
    fn new(length: f64, at: f64, speed: Option<f64>, told: Instant) -> Option<Self> {
        let length = Duration::try_from_secs_f64(length).ok().filter(|l| !l.is_zero() && *l <= MAX_LENGTH)?;
        let at = Duration::try_from_secs_f64(at).unwrap_or_default().min(length);
        let speed = speed.map_or(0.0, |s| if s.is_finite() && s > 0.0 { s.clamp(0.1, 10.0) } else { 1.0 });
        Some(Self { length, at, told, speed })
    }

    fn now(&self, now: Instant) -> Duration {
        let since = now.saturating_duration_since(self.told).min(MAX_LENGTH).mul_f64(self.speed);
        (self.at + since).min(self.length)
    }

    /// How long until the time shown changes. `None` when it does not move.
    fn next_change(&self, now: Instant) -> Option<Duration> {
        let at = self.now(now);
        if self.speed == 0.0 || at >= self.length {
            return None;
        }
        // Going faster than time is no reason to draw more often.
        let rest = if self.speed > 1.0 { 1.0 } else { (1.0 - at.as_secs_f64().fract()) / self.speed };
        // Just after, never just before.
        Some(Duration::from_secs_f64(rest) + Duration::from_millis(5))
    }

    fn agrees(&self, other: &Self, now: Instant) -> bool {
        (self.length, self.speed) == (other.length, other.speed)
            && self.now(now).abs_diff(other.now(now)) < Duration::from_millis(700)
    }
}

/// The start of a text on one line, without what would write over its neighbours.
fn one_line(text: &str) -> String {
    let hidden = |c: &char| matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}');
    let mut line = String::new();
    // Spaces do not count, but they are not read forever either.
    for c in text.chars().take(MAX_TEXT * 4).filter(|c| !hidden(c)).take(MAX_TEXT) {
        if !c.is_whitespace() && !c.is_control() {
            line.push(c);
        } else if !line.is_empty() && !line.ends_with(' ') {
            line.push(' ');
        }
    }
    line.truncate(line.trim_end().len());
    line
}

/// Everything that plays or is paused, and which one is shown.
#[derive(Default)]
struct Players {
    all: Vec<Playing>,
    shown: Option<String>,
    /// By the user: another one that starts does not take its place.
    chosen: bool,
}

impl Players {
    fn current(&self) -> Option<&Playing> {
        self.all.iter().find(|p| Some(&p.id) == self.shown.as_ref())
    }

    fn current_mut(&mut self) -> Option<&mut Playing> {
        self.all.iter_mut().find(|p| Some(&p.id) == self.shown.as_ref())
    }

    /// Returns whether something looks different.
    fn told(&mut self, all: Vec<Playing>, now: Instant) -> bool {
        let same = self.all.len() == all.len() && self.all.iter().zip(&all).all(|(a, b)| a.looks_like(b, now));
        let before = std::mem::replace(&mut self.all, all);
        let former = self.shown.take();
        let kept = self.all.iter().find(|p| Some(&p.id) == former.as_ref());
        self.chosen &= kept.is_some();
        // Pausing the one shown brings no other under the pointer: only one that starts.
        let starts = |p: &&Playing| !p.paused && !before.iter().any(|b| b.id == p.id && !b.paused);
        let next = match kept {
            Some(kept) if self.chosen || !kept.paused => Some(kept),
            Some(kept) => self.all.iter().find(starts).or(Some(kept)),
            None => self.all.iter().find(|p| !p.paused).or(self.all.first()),
        };
        self.shown = next.map(|p| p.id.clone());
        !same || self.shown != former
    }

    fn choose(&mut self, id: String) {
        self.chosen = true;
        self.shown = Some(id);
    }
}

/// Windows only knows players by identifiers such as `Spotify.exe`,
/// `SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify` or `MSEdge`.
#[cfg(any(windows, test))]
fn name_of(identifier: &str) -> String {
    let name = identifier.rsplit(['!', '\\', '/']).next().unwrap_or_default();
    // Applications of the shop often have a single entry, called that way.
    let name = if name.eq_ignore_ascii_case("app") {
        let package = identifier.split(['_', '!']).next().unwrap_or_default();
        package.rsplit('.').next().unwrap_or_default()
    } else {
        name
    };
    let end = name.len().saturating_sub(4);
    let program = name.get(end..).is_some_and(|e| e.eq_ignore_ascii_case(".exe"));
    one_line(if program { &name[..end] } else { name })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playing(id: &str, paused: bool) -> Playing {
        Playing {
            id: id.into(),
            player: id.into(),
            title: "Title".into(),
            artist: String::new(),
            cover: None,
            paused,
            can: Can::default(),
            line: None,
            volume: None,
        }
    }

    #[test]
    fn texts_fit_on_one_line() {
        assert_eq!(one_line("  A\n\tlong \u{0}\u{202E}title\r\n"), "A long title");
        assert_eq!(one_line(&"é".repeat(5000)).chars().count(), MAX_TEXT);
        assert_eq!(one_line(&(" ".repeat(5000) + "late")), "");
        assert_eq!(one_line("Ça va 👍 بخير"), "Ça va 👍 بخير");
    }

    #[test]
    fn the_line_moves_by_itself_and_stops_at_the_end() {
        let told = Instant::now();
        let after = |s: f64| told + Duration::from_secs_f64(s);
        let line = Line::new(10.0, 2.5, Some(1.0), told).unwrap();
        assert_eq!(line.now(after(3.0)), Duration::from_millis(5500));
        assert_eq!(line.now(after(60.0)), Duration::from_secs(10));
        assert_eq!(line.next_change(told), Some(Duration::from_millis(505)));
        assert_eq!(line.next_change(after(60.0)), None, "over");
        let paused = Line { speed: 0.0, ..line };
        assert_eq!((paused.now(after(60.0)), paused.next_change(told)), (Duration::from_millis(2500), None));
        let fast = Line::new(100.0, 0.5, Some(4.0), told).unwrap();
        assert_eq!(fast.now(after(2.0)), Duration::from_millis(8500));
        assert!(fast.next_change(told).unwrap() >= Duration::from_secs(1), "drawn once a second at most");
    }

    #[test]
    fn impossible_times_are_not_believed() {
        let now = Instant::now();
        for length in [0.0, -5.0, f64::NAN, f64::INFINITY, 9e12] {
            assert_eq!(Line::new(length, 1.0, Some(1.0), now), None, "{length}");
        }
        let at = |at, speed| Line::new(10.0, at, speed, now).unwrap();
        assert_eq!(at(50.0, None).at, Duration::from_secs(10));
        assert_eq!(at(-50.0, None).at, Duration::ZERO);
        assert_eq!(at(f64::NAN, None).at, Duration::ZERO);
        for speed in [0.0, -1.0, f64::NAN] {
            assert_eq!(at(0.0, Some(speed)).speed, 1.0);
        }
        assert_eq!(at(0.0, Some(1e9)).speed, 10.0);
    }

    #[test]
    fn what_plays_is_shown_unless_the_user_chose() {
        let now = Instant::now();
        let mut players = Players::default();
        let shown = |p: &Players| p.current().map(|p| p.id.clone());
        assert!(!players.told(Vec::new(), now));
        assert!(players.told(vec![playing("a", true), playing("b", false)], now));
        assert_eq!(shown(&players).as_deref(), Some("b"));
        // Another one starts: what is shown still plays.
        players.told(vec![playing("a", false), playing("b", false)], now);
        assert_eq!(shown(&players).as_deref(), Some("b"));
        // Paused, it stays there to be played again.
        assert!(players.told(vec![playing("a", false), playing("b", true)], now));
        assert_eq!(shown(&players).as_deref(), Some("b"));
        players.told(vec![playing("a", true), playing("b", true)], now);
        assert_eq!(shown(&players).as_deref(), Some("b"));
        players.told(vec![playing("a", false), playing("b", true)], now);
        assert_eq!(shown(&players).as_deref(), Some("a"), "it just started");
        players.choose("b".into());
        players.told(vec![playing("a", false), playing("b", true)], now);
        assert_eq!(shown(&players).as_deref(), Some("b"));
        // It vanished, and the choice with it.
        players.told(vec![playing("a", true)], now);
        assert_eq!((shown(&players).as_deref(), players.chosen), (Some("a"), false));
        assert!(players.told(Vec::new(), now));
        assert_eq!(shown(&players), None);
    }

    #[test]
    fn only_what_looks_different_is_drawn_again() {
        let now = Instant::now();
        let with = |at: f64, told| Playing { line: Line::new(100.0, at, Some(1.0), told), ..playing("a", false) };
        let mut players = Players::default();
        assert!(players.told(vec![with(10.0, now)], now));
        let later = now + Duration::from_secs(5);
        assert!(!players.told(vec![with(15.1, later)], later), "where it was expected");
        assert!(players.told(vec![with(40.0, later)], later), "moved");
        assert!(players.told(vec![Playing { title: "Other".into(), ..with(40.0, later) }], later));
    }

    #[test]
    fn players_of_windows_have_a_name() {
        for (identifier, name) in [
            ("Spotify.exe", "Spotify"),
            ("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "Spotify"),
            ("Microsoft.ZuneMusic_8wekyb3d8bbwe!App", "ZuneMusic"),
            ("MSEdge", "MSEdge"),
            (r"C:\Tools\vlc.EXE", "vlc"),
            ("é.x", "é.x"),
            ("", ""),
        ] {
            assert_eq!(name_of(identifier), name);
        }
    }
}
