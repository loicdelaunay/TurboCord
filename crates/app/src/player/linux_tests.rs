//! With real players, which play nothing, on a bus of our own.

use super::*;
use crate::player::fake::{Fake, track};
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
};
use zbus::connection::Builder;

struct Bus {
    daemon: Child,
    address: String,
}

impl Bus {
    /// `None` on a computer without D-Bus, which cannot be the one of our releases.
    fn start() -> Option<Self> {
        let mut command = Command::new("dbus-daemon");
        command.args(["--session", "--nofork", "--print-address"]).stdout(Stdio::piped());
        let Ok(mut daemon) = command.spawn() else {
            assert!(std::env::var_os("CI").is_none(), "dbus-daemon is missing");
            eprintln!("skipped: no dbus-daemon");
            return None;
        };
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut address).unwrap();
        Some(Self { daemon, address: address.trim().to_owned() })
    }

    fn connect(&self) -> Builder<'static> {
        Builder::address(self.address.as_str())
    }

    async fn player(&self, name: &str) -> Fake {
        Fake::start(self.connect(), name, name, track("Title", "Artist", 200, "")).await.unwrap()
    }

    async fn listen(&self) -> Heard {
        let (orders, received) = mpsc::unbounded();
        let (tell, told) = mpsc::unbounded();
        let bus = self.connect().build().await.unwrap();
        tokio::spawn(async move { serve(bus, received, &tell).await });
        Heard { orders, told, last: Vec::new() }
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

struct Heard {
    orders: mpsc::UnboundedSender<(String, Order)>,
    told: mpsc::UnboundedReceiver<Vec<Playing>>,
    last: Vec<Playing>,
}

impl Heard {
    /// Waits until what is told looks like that.
    async fn until(&mut self, what: &str, seen: impl Fn(&[Playing]) -> bool) -> Vec<Playing> {
        let wait = async {
            while !seen(&self.last) {
                self.last = self.told.next().await.expect("still listening");
            }
        };
        let done = timeout(Duration::from_secs(10), wait).await;
        assert!(done.is_ok(), "never saw {what}, but {:?}", self.last);
        self.last.clone()
    }

    fn order(&self, order: Order) {
        self.orders.unbounded_send((self.last[0].id.clone(), order)).unwrap();
    }
}

fn titled(title: &'static str) -> impl Fn(&[Playing]) -> bool {
    move |all| all.len() == 1 && all[0].title == title
}

async fn obeyed(player: &Fake, count: usize) -> Vec<String> {
    for _ in 0..500 {
        if player.calls().len() >= count {
            break;
        }
        sleep(Duration::from_millis(10)).await;
    }
    player.calls()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_player_is_shown_driven_and_forgotten() {
    let Some(bus) = Bus::start() else { return };
    let player = bus.player("Tunes").await;
    let mut heard = bus.listen().await;
    let all = heard.until("the player there before us", titled("Title")).await;
    let shown = &all[0];
    assert_eq!((shown.player.as_str(), shown.artist.as_str(), shown.paused), ("Tunes", "Artist", false));
    assert_eq!(shown.can, Can { previous: true, toggle: true, next: true, seek: true });
    assert_eq!((shown.volume, shown.line.unwrap().length), (Some(0.5), Duration::from_secs(200)));

    heard.order(Order::Seek(Duration::from_secs(100)));
    let at = |all: &[Playing]| all[0].line.unwrap().at.as_secs();
    heard.until("the new position", |all| at(all) == 100).await;
    heard.order(Order::Volume(0.25));
    heard.until("the new volume", |all| all[0].volume == Some(0.25)).await;
    heard.order(Order::Toggle);
    let all = heard.until("a pause", |all| all[0].paused).await;
    assert_eq!(all[0].line.unwrap().speed, 0.0);
    heard.order(Order::Next);
    heard.until("the next track", titled("The one after")).await;
    heard.order(Order::Previous);
    heard.until("the previous one", titled("The one before")).await;
    let calls = ["SetPosition /track/5 100", "Set Volume 0.25", "PlayPause", "Next", "Previous"];
    assert_eq!(obeyed(&player, 5).await, calls);

    player.set("PlaybackStatus", "Stopped".into()).await.unwrap();
    heard.until("nothing, once stopped", <[_]>::is_empty).await;
    player.set("PlaybackStatus", "Playing".into()).await.unwrap();
    heard.until("the player again", |all| all.len() == 1).await;
    // Vanishes without a word.
    player.bus.close().await.unwrap();
    heard.until("nothing, once gone", <[_]>::is_empty).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn several_players_are_told_apart() {
    let Some(bus) = Bus::start() else { return };
    let mut heard = bus.listen().await;
    let one = bus.player("One").await;
    let two = bus.player("Two").await;
    // Says what another one says already.
    let _echo = bus.player("playerctld").await;
    // The same player under two names.
    two.bus.request_name("org.mpris.MediaPlayer2.two.instance1").await.unwrap();
    let names = |all: &[Playing]| all.iter().map(|p| p.player.clone()).collect::<Vec<_>>();
    heard.until("both", |all| names(all) == ["One", "Two"]).await;
    let to = heard.last[1].id.clone();
    heard.orders.unbounded_send((to, Order::Next)).unwrap();
    heard.until("the other track", |all| all[1].title == "The one after").await;
    assert_eq!((one.calls(), two.calls()), (vec![], vec!["Next".to_owned()]));
    two.bus.release_name("org.mpris.MediaPlayer2.two.instance1").await.unwrap();
    one.bus.close().await.unwrap();
    heard.until("the one that is left", |all| names(all) == ["Two"]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_player_that_hangs_stops_nobody_else() {
    let Some(bus) = Bus::start() else { return };
    let stuck = bus.player("Stuck").await;
    stuck.hang(true);
    let mut heard = bus.listen().await;
    let _fine = bus.player("Fine").await;
    heard.until("the one that answers", |all| all.len() == 1 && all[0].player == "Fine").await;
    // Read again at its next signal.
    sleep(PATIENCE + SETTLE).await;
    stuck.hang(false);
    stuck.set("Volume", 0.1.into()).await.unwrap();
    heard.until("both", |all| all.len() == 2).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_player_that_never_stops_talking_is_read_now_and_then() {
    let Some(bus) = Bus::start() else { return };
    let player = bus.player("Tunes").await;
    let mut heard = bus.listen().await;
    heard.until("the player", |all| all.len() == 1).await;
    sleep(SETTLE * 3).await;
    assert_eq!(player.reads(), 1, "nothing happened");
    let start = Instant::now();
    for i in 1..=500 {
        player.set("Volume", (f64::from(i) / 1000.0).into()).await.unwrap();
    }
    player.set("Volume", 0.75.into()).await.unwrap();
    heard.until("the last of them", |all| all[0].volume == Some(0.75)).await;
    let most = 2 + (start.elapsed().as_millis() / SETTLE.as_millis()) as usize;
    assert!(player.reads() <= most, "read {} times", player.reads());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crowd_that_shouts_as_we_arrive_is_heard() {
    let Some(bus) = Bus::start() else { return };
    let player = bus.player("Tunes").await;
    for i in 0..100 {
        player.bus.request_name(format!("org.mpris.MediaPlayer2.tunes.instance{i}")).await.unwrap();
    }
    let loud = bus.player("Loud").await;
    let shouting = tokio::spawn(async move { while loud.set("Volume", 0.3.into()).await.is_ok() {} });
    let mut heard = bus.listen().await;
    heard.until("both", |all| all.len() == 2).await;
    shouting.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_player_that_comes_and_goes_is_read_now_and_then() {
    let Some(bus) = Bus::start() else { return };
    let player = bus.player("Tunes").await;
    let mut heard = bus.listen().await;
    heard.until("the player", |all| all.len() == 1).await;
    let start = Instant::now();
    for _ in 0..300 {
        player.bus.release_name("org.mpris.MediaPlayer2.Tunes").await.unwrap();
        player.bus.request_name("org.mpris.MediaPlayer2.Tunes").await.unwrap();
    }
    player.set("Volume", 0.75.into()).await.unwrap();
    heard.until("it is there to stay", |all| all.len() == 1 && all[0].volume == Some(0.75)).await;
    let most = 3 + (start.elapsed().as_millis() / SETTLE.as_millis()) as usize;
    assert!(player.reads() <= most, "read {} times", player.reads());
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_had_no_room_comes_as_another_leaves() {
    let Some(bus) = Bus::start() else { return };
    let mut players = Vec::new();
    for i in 0..=MAX_PLAYERS {
        players.push(bus.player(&format!("Tunes{i}")).await);
    }
    let mut heard = bus.listen().await;
    heard.until("as many as it can", |all| all.len() == MAX_PLAYERS).await;
    let there = |all: &[Playing], player: &Fake| {
        all.iter().any(|p| Some(&*p.id) == player.bus.unique_name().map(|n| n.as_str()))
    };
    let late = players.iter().position(|p| !there(&heard.last, p)).unwrap();
    let late = players.swap_remove(late);
    players.swap_remove(0).bus.close().await.unwrap();
    heard.until("the last one", |all| there(all, &late)).await;
}

/// Who was there is asked while names come and go: what is heard meanwhile is more recent.
#[tokio::test(flavor = "multi_thread")]
async fn one_that_left_as_we_arrived_does_not_come_back() {
    let Some(bus) = Bus::start() else { return };
    let (tell, _told) = mpsc::unbounded();
    let bus = bus.connect().build().await.unwrap();
    let mut desk = Desk::new(bus, &tell);
    let [gone, moved, there] = ["Gone", "Moved", "There"].map(|n| format!("{NAMES}.{n}"));
    desk.owned(gone.clone(), None);
    desk.owned(moved.clone(), Some(":1.7".into()));
    desk.done(Done::There([&gone, &moved, &there].map(|n| (n.clone(), ":1.6".to_owned())).into()));
    let names: Vec<_> = desk.players.iter().map(|(id, p)| (id.as_str(), p.names.clone())).collect();
    assert_eq!(names, [(":1.6", vec![there]), (":1.7", vec![moved])]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_player_that_says_far_too_much_is_not_read() {
    let Some(bus) = Bus::start() else { return };
    let player = bus.player("Tunes").await;
    let mut heard = bus.listen().await;
    heard.until("the player", |all| all.len() == 1).await;
    player.set("Cover", vec![0u8; MAX_ANSWER].into()).await.unwrap();
    heard.until("nothing", <[_]>::is_empty).await;
    player.set("Cover", vec![0u8; 100].into()).await.unwrap();
    heard.until("the player again", |all| all.len() == 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn listening_stops_when_nobody_wants_it() {
    let Some(bus) = Bus::start() else { return };
    let _player = bus.player("Tunes").await;
    let mut heard = bus.listen().await;
    heard.until("the player", |all| all.len() == 1).await;
    drop(heard.orders);
    let rest = timeout(Duration::from_secs(5), async { while heard.told.next().await.is_some() {} });
    assert!(rest.await.is_ok(), "still listening");
}

fn said(all: Vec<(&str, Variant<'_>)>) -> Properties {
    all.into_iter().map(|(name, value)| (name.to_owned(), value.try_into().unwrap())).collect()
}

#[test]
fn lies_are_not_repeated() {
    let mut about: HashMap<&str, Variant<'_>> = HashMap::new();
    about.insert("xesam:title", format!("Two\nlines{}", "!".repeat(10_000)).into());
    about.insert("xesam:artist", vec![0u8; 50_000].into());
    about.insert("mpris:length", (-1i64).into());
    about.insert("mpris:artUrl", "http://192.168.1.1/reboot".into());
    about.insert("mpris:trackid", "not a path".into());
    let properties = said(vec![
        ("PlaybackStatus", "Playing".into()),
        ("Metadata", about.into()),
        ("Position", "yesterday".into()),
        ("Rate", f64::NAN.into()),
        ("Volume", f64::INFINITY.into()),
        ("CanSeek", true.into()),
        ("CanGoNext", 1i32.into()),
    ]);
    let (told, track) = playing(":1.1", "P".into(), &properties, Instant::now()).unwrap();
    assert!(told.title.starts_with("Two lines!") && told.title.chars().count() <= 200);
    assert_eq!((told.artist.as_str(), told.cover, told.line, told.volume), ("", None, None, None));
    assert_eq!((told.can, track), (Can::default(), None));
}

#[test]
fn other_types_are_understood() {
    let mut about: HashMap<&str, Variant<'_>> = HashMap::new();
    about.insert("xesam:artist", "Alone".into());
    about.insert("mpris:length", 60_000_000u64.into());
    about.insert("mpris:trackid", "/com/spotify/track/1".into());
    let mut properties = said(vec![
        ("PlaybackStatus", "Paused".into()),
        ("Metadata", about.into()),
        ("Position", 5_000_000i32.into()),
        ("Volume", 1.4.into()),
        ("CanSeek", true.into()),
        ("CanPlay", true.into()),
    ]);
    let now = Instant::now();
    let (told, track) = playing(":1.1", "P".into(), &properties, now).unwrap();
    assert_eq!((told.artist.as_str(), told.paused, told.volume), ("Alone", true, Some(1.0)));
    assert_eq!(told.line, Line::new(60.0, 5.0, None, now));
    assert_eq!(told.can, Can { toggle: true, seek: true, ..Can::default() });
    assert_eq!(track.unwrap().as_str(), "/com/spotify/track/1");
    // Nothing can be asked of it.
    properties.extend(said(vec![("CanControl", false.into())]));
    let (told, _) = playing(":1.1", "P".into(), &properties, now).unwrap();
    assert_eq!((told.can, told.volume), (Can::default(), None));
}

#[test]
fn only_what_plays_or_is_paused_is_shown() {
    let status = |status: &str| said(vec![("PlaybackStatus", status.to_owned().into())]);
    let shown = |p: &Properties| playing(":1.1", "P".into(), p, Instant::now()).is_some();
    assert!(shown(&status("Playing")), "even without a title");
    assert!(!shown(&status("Paused")), "nothing is in it");
    assert!(!shown(&status("Stopped")) && !shown(&status("?")) && !shown(&Properties::new()));
}

#[test]
fn covers_come_from_here_or_from_https() {
    assert_eq!(cover("file:///tmp/a%20b.png"), Some(Arc::<Path>::from(Path::new("/tmp/a b.png")).into()));
    assert_eq!(cover("https://i.example/c.jpg"), Some("https://i.example/c.jpg".into()));
    let long = format!("https://i.example/{}", "a".repeat(MAX_ADDRESS));
    for refused in
        ["http://i.example/c.jpg", "file://server/share/c.png", "data:image/png;base64,AA", "c.png", "", &long]
    {
        assert_eq!(cover(refused), None, "{refused}");
    }
}

#[test]
fn names_without_an_identity() {
    assert_eq!(short("org.mpris.MediaPlayer2.vlc.instance12"), "vlc");
    assert_eq!(short("org.mpris.MediaPlayer2"), "");
}
