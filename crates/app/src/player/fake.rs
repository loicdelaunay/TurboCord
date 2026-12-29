//! A player that plays nothing, for the tests and for `examples/fake_player.rs`. It
//! answers messages by itself, in order to say whatever it is told to.

use futures::StreamExt;
use parking_lot::Mutex;
use std::{collections::HashMap, sync::Arc, time::Instant};
use zbus::{Connection, Message, MessageStream, ObjectPath, OwnedVariant, Variant, connection::Builder, message::Type};

const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

type Properties = HashMap<String, OwnedVariant>;

struct State {
    identity: String,
    properties: Properties,
    /// In seconds, at that instant.
    position: (f64, Instant),
    calls: Vec<String>,
    /// How many times it was read.
    reads: usize,
    /// Reads nothing any more.
    hangs: bool,
}

impl State {
    fn is_playing(&self) -> bool {
        self.properties.get("PlaybackStatus").is_some_and(|s| **s == Variant::from("Playing"))
    }

    fn position(&self) -> f64 {
        let (at, since) = self.position;
        if self.is_playing() { at + since.elapsed().as_secs_f64() } else { at }
    }

    fn set(&mut self, name: &str, value: Variant<'_>) {
        self.properties.insert(name.to_owned(), value.try_into().expect("not a file"));
    }
}

#[derive(Clone)]
pub struct Fake {
    pub bus: Connection,
    state: Arc<Mutex<State>>,
}

/// What a well-behaved player says of a track, with its length in seconds.
pub fn track(title: &str, artist: &str, length: i64, cover: &str) -> Variant<'static> {
    let mut about: HashMap<String, Variant<'_>> = HashMap::new();
    about.insert("mpris:trackid".into(), ObjectPath::try_from(format!("/track/{}", title.len())).unwrap().into());
    about.insert("mpris:length".into(), (length * 1_000_000).into());
    about.insert("mpris:artUrl".into(), cover.to_owned().into());
    about.insert("xesam:title".into(), title.to_owned().into());
    about.insert("xesam:artist".into(), vec![artist.to_owned()].into());
    about.into()
}

impl Fake {
    /// Plays `track` under `org.mpris.MediaPlayer2.{name}`.
    pub async fn start(bus: Builder<'_>, name: &str, identity: &str, track: Variant<'_>) -> zbus::Result<Self> {
        let bus = bus.build().await?;
        let mut state = State {
            identity: identity.to_owned(),
            properties: HashMap::new(),
            position: (0.0, Instant::now()),
            calls: Vec::new(),
            reads: 0,
            hangs: false,
        };
        state.set("PlaybackStatus", "Playing".into());
        state.set("Metadata", track);
        state.set("Volume", 0.5.into());
        for can in ["CanControl", "CanGoNext", "CanGoPrevious", "CanPlay", "CanPause", "CanSeek"] {
            state.set(can, true.into());
        }
        let fake = Self { bus, state: Arc::new(Mutex::new(state)) };
        let mut messages = MessageStream::from(&fake.bus);
        fake.bus.request_name(format!("org.mpris.MediaPlayer2.{name}")).await?;
        let own = fake.clone();
        tokio::spawn(async move {
            while let Some(Ok(message)) = messages.next().await {
                if message.message_type() == Type::MethodCall && !own.state.lock().hangs {
                    let _ = own.answer(&message).await;
                }
            }
        });
        Ok(fake)
    }

    /// Changes a property and says so.
    pub async fn set(&self, name: &str, value: Variant<'_>) -> zbus::Result<()> {
        self.state.lock().set(name, value);
        self.say(name).await
    }

    async fn say(&self, name: &str) -> zbus::Result<()> {
        let changed: Properties = {
            let state = self.state.lock();
            state.properties.get(name).into_iter().map(|v| (name.to_owned(), v.try_clone().unwrap())).collect()
        };
        let body = (PLAYER, changed, Vec::<String>::new());
        self.bus.emit_signal(None::<&str>, PATH, PROPERTIES, "PropertiesChanged", &body).await
    }

    async fn moved(&self, to: f64) -> zbus::Result<()> {
        self.state.lock().position = (to, Instant::now());
        self.bus.emit_signal(None::<&str>, PATH, PLAYER, "Seeked", &((to * 1e6) as i64,)).await
    }

    /// The orders received so far.
    pub fn calls(&self) -> Vec<String> {
        self.state.lock().calls.clone()
    }

    pub fn reads(&self) -> usize {
        self.state.lock().reads
    }

    pub fn hang(&self, hangs: bool) {
        self.state.lock().hangs = hangs;
    }

    async fn answer(&self, call: &Message) -> zbus::Result<()> {
        let header = call.header();
        let member = header.member().map(|m| m.as_str().to_owned()).unwrap_or_default();
        let body = call.body();
        let mut detail = String::new();
        match member.as_str() {
            "Get" => {
                let identity = Variant::from(self.state.lock().identity.clone());
                return self.bus.reply(&header, &identity).await;
            }
            "GetAll" => {
                let all: Properties = {
                    let mut state = self.state.lock();
                    state.reads += 1;
                    if !state.properties.contains_key("Position") {
                        let position = (state.position() * 1e6) as i64;
                        state.set("Position", position.into());
                    }
                    let all = state.properties.iter().map(|(k, v)| (k.clone(), v.try_clone().unwrap())).collect();
                    state.properties.remove("Position");
                    all
                };
                return self.bus.reply(&header, &all).await;
            }
            "Set" => {
                let (_, name, value): (String, String, OwnedVariant) = body.deserialize()?;
                detail = format!(" {name} {}", *value);
                self.set(&name, value.into()).await?;
            }
            "PlayPause" => {
                let playing = {
                    let mut state = self.state.lock();
                    state.position = (state.position(), Instant::now());
                    state.is_playing()
                };
                self.set("PlaybackStatus", if playing { "Paused" } else { "Playing" }.into()).await?;
            }
            "SetPosition" => {
                let (track, to): (ObjectPath<'_>, i64) = body.deserialize()?;
                detail = format!(" {track} {}", to / 1_000_000);
                self.moved(to as f64 / 1e6).await?;
            }
            "Seek" => {
                let (by,): (i64,) = body.deserialize()?;
                detail = format!(" {}", by / 1_000_000);
                let to = self.state.lock().position() + by as f64 / 1e6;
                self.moved(to).await?;
            }
            "Next" | "Previous" => {
                self.state.lock().position = (0.0, Instant::now());
                let title = if member == "Next" { "The one after" } else { "The one before" };
                self.set("Metadata", track(title, "Somebody else", 200, "")).await?;
            }
            _ => {}
        }
        self.state.lock().calls.push(member + &detail);
        self.bus.reply(&header, &()).await
    }
}
