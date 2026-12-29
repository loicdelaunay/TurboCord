//! The players of Linux, over D-Bus: MPRIS.
//!
//! A player is known by the unique name of its connection, never by the one it chose:
//! asking something of a name that is gone could start a program.

use super::{Can, Line, MAX_PLAYERS, Order, Playing, Source, System, Tell, one_line};
use futures::{FutureExt, StreamExt, channel::mpsc, future::BoxFuture, select, stream::FuturesUnordered};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::time::{sleep, timeout};
use turbocord_core::Core;
use zbus::{
    Connection, MatchRule, Message, MessageStream, ObjectPath, OwnedVariant, Signature, Variant, fdo,
    message::{Flags, Type},
};

const PATH: &str = "/org/mpris/MediaPlayer2";
const NAMES: &str = "org.mpris.MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const BUS: &str = "org.freedesktop.DBus";
/// Repeats what the others say.
const ECHO: &str = "org.mpris.MediaPlayer2.playerctld";

/// A change comes as several signals: they are read once.
const SETTLE: Duration = Duration::from_millis(100);
/// Not all players say what became of an order.
const CHECK: Duration = Duration::from_secs(1);
const PATIENCE: Duration = Duration::from_secs(3);
const MAX_ADDRESS: usize = 4096;
/// Once read, a list takes up to forty times the room it had in its message.
const MAX_ANSWER: usize = 2 << 20;

struct Mpris {
    orders: mpsc::UnboundedSender<(String, Order)>,
}

impl System for Mpris {
    fn order(&self, player: &str, order: Order) {
        let _ = self.orders.unbounded_send((player.to_owned(), order));
    }
}

pub fn listen(tell: Tell, core: &Core) -> Option<Box<dyn System>> {
    let (orders, received) = mpsc::unbounded();
    core.runtime().spawn(async move {
        let listening = async { serve(Connection::session().await?, received, &tell).await };
        if let Err(e) = listening.await {
            tracing::warn!("what plays on this computer is not known: {e}");
        }
        let _ = tell.unbounded_send(Vec::new());
    });
    Some(Box::new(Mpris { orders }))
}

type Properties = HashMap<String, OwnedVariant>;

/// A connection that owns names of players.
#[derive(Default)]
struct Known {
    /// Empty for a moment once it gave them up: it may well take them again.
    names: Vec<String>,
    /// How it calls itself, once it said it.
    identity: Option<String>,
    /// Something changed since it was last read.
    stale: bool,
    /// It is being read.
    busy: bool,
    playing: Option<(Playing, Option<ObjectPath<'static>>)>,
}

enum Done {
    /// The names taken before we came, with their owners.
    There(Vec<(String, String)>),
    Settled(String),
    /// Time to see what became of an order.
    Obeyed(String),
    /// `None` when it did not answer.
    Read(String, Option<(String, Properties)>),
}

type Work = FuturesUnordered<BoxFuture<'static, Done>>;

fn later(owner: String, delay: Duration) -> BoxFuture<'static, Done> {
    sleep(delay).map(|()| Done::Settled(owner)).boxed()
}

/// Who was there before us. Signals have to be read meanwhile: once a few dozen of them
/// wait, the connection reads no answer any more.
fn there(bus: Connection) -> BoxFuture<'static, Done> {
    async move {
        let mut there = Vec::new();
        let ask = async {
            let bus = fdo::DBusProxy::new(&bus).await?;
            for name in bus.list_names().await?.into_iter().filter(|n| n.starts_with(NAMES)) {
                if let Ok(owner) = bus.get_name_owner(name.inner().clone()).await {
                    there.push((name.to_string(), owner.to_string()));
                }
            }
            Ok::<_, zbus::Error>(())
        };
        ask.await.unwrap_or_else(|e| tracing::warn!("the players already there are not known: {e}"));
        Done::There(there)
    }
    .boxed()
}

fn answer<T: serde::de::DeserializeOwned + zbus::zvariant::Type>(message: &Message) -> zbus::Result<T> {
    let body = message.body();
    if body.len() > MAX_ANSWER {
        return Err(zbus::Error::Failure(format!("{} bytes about a track", body.len())));
    }
    body.deserialize()
}

/// Reads a player whole: its signals leave out where the track is.
fn read(bus: Connection, owner: String, identity: Option<String>) -> BoxFuture<'static, Done> {
    async move {
        let ask = async {
            let to = Some(owner.as_str());
            let identity = match identity {
                Some(known) => known,
                None => {
                    let name = bus.call_method(to, PATH, Some(PROPERTIES), "Get", &(NAMES, "Identity")).await;
                    let name = name.and_then(|n| answer::<OwnedVariant>(&n));
                    name.ok().as_deref().and_then(text).map(one_line).unwrap_or_default()
                }
            };
            let all = bus.call_method(to, PATH, Some(PROPERTIES), "GetAll", &(PLAYER,)).await?;
            Ok::<_, zbus::Error>((identity, answer::<Properties>(&all)?))
        };
        let read = match timeout(PATIENCE, ask).await {
            Ok(read) => read.inspect_err(|e| tracing::debug!("a player cannot be read: {e}")).ok(),
            Err(_) => None,
        };
        Done::Read(owner, read)
    }
    .boxed()
}

struct Desk<'a> {
    bus: Connection,
    players: BTreeMap<String, Known>,
    /// The names heard of, with their owners, while asking who is there.
    since: Option<HashMap<String, Option<String>>>,
    work: Work,
    tell: &'a Tell,
}

impl<'a> Desk<'a> {
    fn new(bus: Connection, tell: &'a Tell) -> Self {
        let mut desk = Self { bus, players: BTreeMap::new(), since: None, work: Work::new(), tell };
        desk.ask();
        desk
    }

    fn ask(&mut self) {
        if self.since.is_none() {
            self.since = Some(HashMap::new());
            self.work.push(there(self.bus.clone()));
        }
    }

    fn tell(&self) {
        let there = self.players.values().filter(|p| !p.names.is_empty());
        let all = there.filter_map(|p| Some(p.playing.as_ref()?.0.clone()));
        let _ = self.tell.unbounded_send(all.collect());
    }

    /// A name of player has another owner, or none.
    fn owned(&mut self, name: String, owner: Option<String>) {
        if name == ECHO {
            return;
        }
        if let Some(since) = &mut self.since {
            since.insert(name.clone(), owner.clone());
        }
        let mut left = None;
        for (id, player) in &mut self.players {
            if let Some(at) = player.names.iter().position(|n| *n == name) {
                player.names.swap_remove(at);
                left = player.names.is_empty().then(|| id.clone());
            }
        }
        if let Some(owner) = owner
            && (self.players.len() < MAX_PLAYERS || self.players.contains_key(&owner))
        {
            let known = self.players.contains_key(&owner);
            let player = self.players.entry(owner.clone()).or_default();
            player.names.push(name);
            if known {
                self.changed(&owner);
            } else {
                player.busy = true;
                self.work.push(read(self.bus.clone(), owner, None));
            }
        }
        // Forgotten in a while, unless it is there again.
        if let Some(left) = left {
            self.changed(&left);
        }
        self.tell();
    }

    fn changed(&mut self, owner: &str) {
        if let Some(player) = self.players.get_mut(owner)
            && !std::mem::replace(&mut player.stale, true)
            && !player.busy
        {
            self.work.push(later(owner.to_owned(), SETTLE));
        }
    }

    fn done(&mut self, done: Done) {
        match done {
            Done::There(there) => {
                let mut all: HashMap<_, _> = there.into_iter().map(|(name, owner)| (name, Some(owner))).collect();
                // More recent.
                all.extend(self.since.take().unwrap_or_default());
                for (name, owner) in all.into_iter().filter(|(_, owner)| owner.is_some()) {
                    if !self.players.values().any(|p| p.names.contains(&name)) {
                        self.owned(name, owner);
                    }
                }
            }
            Done::Obeyed(owner) => self.changed(&owner),
            Done::Settled(owner) if self.players.get(&owner).is_some_and(|p| p.names.is_empty() && !p.busy) => {
                let full = self.players.len() >= MAX_PLAYERS;
                self.players.remove(&owner);
                if full {
                    // There is room again for one that had none.
                    self.ask();
                }
            }
            Done::Settled(owner) => {
                if let Some(player) = self.players.get_mut(&owner)
                    && player.stale
                    && !player.busy
                {
                    (player.stale, player.busy) = (false, true);
                    self.work.push(read(self.bus.clone(), owner, player.identity.clone()));
                }
            }
            Done::Read(owner, answer) => {
                let Some(player) = self.players.get_mut(&owner) else { return };
                player.busy = false;
                player.playing = answer.and_then(|(identity, properties)| {
                    let name = if identity.is_empty() {
                        player.names.first().map_or(String::new(), |n| short(n))
                    } else {
                        identity.clone()
                    };
                    player.identity = Some(identity);
                    playing(&owner, name, &properties, Instant::now())
                });
                if player.stale {
                    self.work.push(later(owner, SETTLE));
                }
                self.tell();
            }
        }
    }

    async fn order(&mut self, owner: String, order: Order) -> zbus::Result<()> {
        let Some((playing, track)) = self.players.get(&owner).and_then(|p| p.playing.as_ref()) else { return Ok(()) };
        // Without waiting for an answer: a player that hangs only stops itself.
        let call = |interface, method| {
            let call = Message::method_call(PATH, method).destination(owner.as_str()).interface(interface);
            call.with_flags(Flags::NO_REPLY_EXPECTED)
        };
        let micros = |d: Duration| i64::try_from(d.as_micros()).unwrap_or(i64::MAX);
        let message = match order {
            Order::Previous => call(PLAYER, "Previous").build(&())?,
            Order::Toggle => call(PLAYER, "PlayPause").build(&())?,
            Order::Next => call(PLAYER, "Next").build(&())?,
            Order::Seek(to) => match track {
                // Does nothing if the track is over meanwhile.
                Some(track) => call(PLAYER, "SetPosition").build(&(track, micros(to)))?,
                None => {
                    let now = playing.line.map_or(Duration::ZERO, |l| l.now(Instant::now()));
                    call(PLAYER, "Seek").build(&(micros(to) - micros(now),))?
                }
            },
            Order::Volume(volume) => {
                // The hundredths a person sees, whatever the size of the number.
                let volume = Variant::from((f64::from(volume) * 100.0).round() / 100.0);
                call(PROPERTIES, "Set").build(&(PLAYER, "Volume", volume))?
            }
        };
        self.bus.send(&message).await?;
        if matches!(order, Order::Seek(_) | Order::Volume(_)) {
            self.work.push(sleep(CHECK).map(|()| Done::Obeyed(owner)).boxed());
        }
        Ok(())
    }
}

async fn serve(bus: Connection, mut orders: mpsc::UnboundedReceiver<(String, Order)>, tell: &Tell) -> zbus::Result<()> {
    let signal = || MatchRule::builder().msg_type(Type::Signal);
    let names = signal().sender(BUS).interface(BUS).member("NameOwnerChanged").arg0ns(NAMES).build()?;
    // `PropertiesChanged` and `Seeked`. Naming the interface that changed would have zbus read
    // each of them whole.
    let changes = signal().path(PATH).build()?;
    // Before asking who is there: nobody can come in between. The changes last: nothing is
    // answered once a few dozen of them wait.
    let mut names = MessageStream::for_match_rule(names, &bus, None).await?.fuse();
    let mut changes = MessageStream::for_match_rule(changes, &bus, None).await?.fuse();

    let mut desk = Desk::new(bus.clone(), tell);
    loop {
        select! {
            order = orders.next() => match order {
                Some((player, order)) => desk.order(player, order).await?,
                // Nobody listens any more.
                None => return Ok(()),
            },
            change = names.next() => match change {
                Some(change) => {
                    if let Ok((name, _, owner)) = change?.body().deserialize::<(String, String, String)>() {
                        desk.owned(name, Some(owner).filter(|o| !o.is_empty()));
                    }
                }
                // The session is over.
                None => return Ok(()),
            },
            change = changes.next() => if let Some(Ok(change)) = change
                && let Some(sender) = change.header().sender()
            {
                desk.changed(sender.as_str());
            },
            done = desk.work.select_next_some() => desk.done(done),
        }
    }
}

/// `vlc` for `org.mpris.MediaPlayer2.vlc.instance12`.
fn short(name: &str) -> String {
    let own = name.strip_prefix(NAMES).unwrap_or_default().trim_start_matches('.');
    one_line(own.split('.').next().unwrap_or_default())
}

fn text<'a>(value: &'a Variant<'_>) -> Option<&'a str> {
    match value {
        Variant::Str(text) => Some(text.as_str()),
        Variant::ObjectPath(path) => Some(path.as_str()),
        Variant::Variant(inner) => text(inner),
        _ => None,
    }
}

/// Players do not agree on the types of numbers.
fn number(value: &Variant<'_>) -> Option<f64> {
    match value {
        Variant::F64(n) => Some(*n).filter(|n| n.is_finite()),
        Variant::I64(n) => Some(*n as f64),
        Variant::U64(n) => Some(*n as f64),
        Variant::I32(n) => Some(f64::from(*n)),
        Variant::U32(n) => Some(f64::from(*n)),
        Variant::Variant(inner) => number(inner),
        _ => None,
    }
}

/// `None` when nothing plays nor is paused there.
fn playing(
    owner: &str,
    player: String,
    properties: &Properties,
    now: Instant,
) -> Option<(Playing, Option<ObjectPath<'static>>)> {
    let property = |name: &str| properties.get(name).map(|v| &**v);
    let paused = match property("PlaybackStatus").and_then(text)? {
        "Playing" => false,
        "Paused" => true,
        _ => return None,
    };
    let metadata: HashMap<&str, &Variant<'_>> = match property("Metadata") {
        Some(Variant::Dict(all)) => all.iter().filter_map(|(key, value)| Some((text(key)?, value))).collect(),
        _ => HashMap::new(),
    };
    // Values are variants inside of a dictionary.
    let about = |name: &str| match metadata.get(name) {
        Some(Variant::Variant(inner)) => Some(&**inner),
        other => other.copied(),
    };
    let title = about("xesam:title").and_then(text).map(one_line).unwrap_or_default();
    let artist = match about("xesam:artist") {
        // Anything else could take a lot of room once read.
        Some(Variant::Array(all)) if *all.element_signature() == Signature::Str => {
            let names: Vec<_> = all.iter().filter_map(text).take(5).map(one_line).filter(|a| !a.is_empty()).collect();
            one_line(&names.join(", "))
        }
        other => other.and_then(text).map(one_line).unwrap_or_default(),
    };
    if paused && title.is_empty() && artist.is_empty() {
        // Open, with nothing in it.
        return None;
    }
    let can = |name| matches!(property(name), Some(Variant::Bool(true)));
    let free = !matches!(property("CanControl"), Some(Variant::Bool(false)));
    let speed = (!paused).then(|| property("Rate").and_then(number).unwrap_or(1.0));
    let seconds = |value: Option<&Variant<'_>>| value.and_then(number).map(|n| n / 1e6);
    let line = seconds(about("mpris:length"))
        .and_then(|length| Line::new(length, seconds(property("Position")).unwrap_or(0.0), speed, now));
    // Some send it as a text.
    let track = about("mpris:trackid").and_then(text).and_then(|t| ObjectPath::try_from(t.to_owned()).ok());
    let track = track.filter(|t| t.as_str() != "/org/mpris/MediaPlayer2/TrackList/NoTrack");
    let playing = Playing {
        id: owner.to_owned(),
        player,
        title,
        artist,
        cover: about("mpris:artUrl").and_then(text).and_then(cover),
        paused,
        can: Can {
            previous: free && can("CanGoPrevious"),
            toggle: free && can(if paused { "CanPlay" } else { "CanPause" }),
            next: free && can("CanGoNext"),
            seek: free && can("CanSeek") && line.is_some(),
        },
        line,
        volume: property("Volume").and_then(number).filter(|_| free).map(|v| v.clamp(0.0, 1.0) as f32),
    };
    Some((playing, track))
}

/// A file of this computer, or an address of the web over HTTPS.
fn cover(address: &str) -> Option<Source> {
    if address.len() > MAX_ADDRESS {
        return None;
    }
    let url = url::Url::parse(address).ok()?;
    match url.scheme() {
        // Fails when it names another computer.
        "file" => Some(Arc::<Path>::from(url.to_file_path().ok()?).into()),
        "https" => Some(String::from(url).into()),
        _ => None,
    }
}

#[cfg(test)]
#[path = "linux_tests.rs"]
mod tests;
