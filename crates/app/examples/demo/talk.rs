//! People in a voice channel or on the telephone, each with an invented voice, so that calls can be
//! seen and heard without a microphone. They take turns, as people do, and some show something.

use super::{PASSWORD, known, left, line, show::Studio};
use anyhow::{Context, Result};
use std::{path::Path, sync::Arc, time::Duration};
use tokio::time::sleep;
use turbocord_core::{
    Core, CoreConfig, InstanceId, Key, MemoryStore, NoHooks, State,
    audio::synthetic::{Ear, Synthetic},
    state::{CallStatus, Connection},
};

struct Talker {
    name: String,
    core: Core,
    /// Silences their microphone, once it was opened.
    ear: Arc<parking_lot::Mutex<Option<Ear>>>,
    /// What they show, once they are in the call.
    studio: Studio,
    shows: (bool, bool),
    /// Says something, and makes their own pauses.
    says: bool,
}

/// `zoe:screen`, `zoe:camera` or `zoe:screen:camera`: who, and what they show.
fn who(person: &str) -> (&str, (bool, bool)) {
    let mut parts = person.split(':');
    let name = parts.next().unwrap_or_default();
    let shows: Vec<_> = parts.collect();
    (name, (shows.contains(&"screen"), shows.contains(&"camera")))
}

/// `omar:say=words.wav`: what they say, in one channel of 16 bits at 16 kHz.
fn words(person: &str) -> Result<Option<Vec<f32>>> {
    let Some(file) = person.split(':').find_map(|part| part.strip_prefix("say=")) else { return Ok(None) };
    let file = std::fs::read(file)?;
    let start = file.windows(4).position(|name| name == b"data").context("not a sound")? + 8;
    let (samples, _) = file[start..].as_chunks::<2>();
    Ok(Some(samples.iter().map(|s| f32::from(i16::from_le_bytes(*s)) / 32768.0).collect()))
}

/// Until Ctrl+C.
pub async fn talk(port: &str, channel: &str, people: &[&str]) -> Result<()> {
    let folder = tempfile::tempdir()?;
    let channel = super::find(&known(port, who(people[0]).0).await?, channel).await?;
    let mut talkers = Vec::new();
    for (i, person) in people.iter().enumerate() {
        let (talker, id) = open(folder.path(), port, person, 110.0 + 45.0 * i as f32).await?;
        let (core, channel) = (&talker.core, Key::new(id, channel));
        until(|| core.read(|s| s.channel(channel).is_some())).await.context("no such channel")?;
        core.join_call(channel)?;
        talker.arrive().await?;
        println!("{person} is there");
        talkers.push(talker);
    }
    let stop = tokio::signal::ctrl_c();
    tokio::select! {
        _ = stop => {}
        () = take_turns(&talkers) => {}
    }
    for talker in &talkers {
        talker.core.shutdown().await;
        println!("{} left", talker.name);
    }
    Ok(())
}

/// `person` calls the main person, or everybody of a conversation, and waits. Until Ctrl+C.
pub async fn call(port: &str, person: &str, channel: Option<&str>) -> Result<()> {
    let folder = tempfile::tempdir()?;
    let main = known(port, super::PEOPLE[0].0).await?;
    let (talker, id) = open(folder.path(), port, person, 130.0).await?;
    let core = &talker.core;
    let channel = match channel {
        Some(channel) => Key::new(id, super::find(&main, channel).await?),
        None => core.private_channel(id, vec![main.me().await?.id]).await?,
    };
    until(|| core.read(|s| s.channel(channel).is_some())).await.context("no such conversation")?;
    core.start_call(channel).await?;
    talker.arrive().await?;
    println!("{person} calls");
    talker.talk().await;
    core.shutdown().await;
    println!("{person} left");
    Ok(())
}

/// `person` answers whoever calls, after a few rings. Until Ctrl+C.
pub async fn answer(port: &str, person: &str) -> Result<()> {
    let folder = tempfile::tempdir()?;
    let (talker, _) = open(folder.path(), port, person, 130.0).await?;
    println!("{person} waits for a call");
    let answering = async {
        loop {
            if let Some(call) = talker.core.read(|s| s.incoming().into_iter().next()) {
                sleep(Duration::from_secs(4)).await;
                let still = talker.core.read(|s| s.incoming().contains(&call));
                if still && talker.core.join_call(call.channel).is_ok() && talker.arrive().await.is_ok() {
                    println!("{person} answers");
                }
            }
            sleep(Duration::from_millis(200)).await;
        }
    };
    tokio::select! {
        () = talker.talk() => {}
        () = answering => {}
    }
    talker.core.shutdown().await;
    Ok(())
}

impl Talker {
    fn is_there(&self) -> bool {
        self.core.read(|s| s.call.as_ref().is_some_and(|c| c.status == CallStatus::Connected))
    }

    /// Waits to be in the call, then shows what there is to show.
    async fn arrive(&self) -> Result<()> {
        until(|| self.is_there()).await.context("the call does not connect")?;
        Ok(self.studio.show(&self.core, self.shows)?)
    }

    async fn talk(&self) {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            () = take_turns(std::slice::from_ref(self)) => {}
        }
    }
}

/// An application without a window, whose microphone hears an invented voice.
async fn open(folder: &Path, port: &str, person: &str, pitch: f32) -> Result<(Talker, InstanceId)> {
    let words = words(person)?;
    let says = words.is_some();
    let (person, shows) = who(person);
    let studio = Studio::new(person.len(), shows);
    let heard = Arc::<parking_lot::Mutex<Option<Ear>>>::default();
    let mut config = CoreConfig::new(folder.join(person), "en-US");
    config.runtime = Some(tokio::runtime::Handle::current());
    config.secrets = Arc::new(MemoryStore::default());
    config.video = Arc::new(studio.backend());
    let last = heard.clone();
    config.backends = Arc::new(move || {
        let (devices, ear) = words.clone().map_or_else(|| Synthetic::voice(pitch), Synthetic::saying);
        ear.hush(true);
        *last.lock() = Some(ear);
        Box::new(devices)
    });
    let (core, _) = Core::start(config, Arc::new(NoHooks)).await?;
    // They have nobody to hear: it would only take time.
    core.update_settings(|s| s.voice.sound = Synthetic::settings());
    let id = log_in(&core, port, person).await?;
    let online = |s: &State| s.instance(id).is_some_and(|i| i.connection == Connection::Online);
    until(|| core.read(online)).await.context("the server does not answer")?;
    Ok((Talker { name: person.to_owned(), core, ear: heard, studio, shows, says }, id))
}

async fn log_in(core: &Core, port: &str, person: &str) -> Result<InstanceId> {
    let session = core.log_in(core.discover(&format!("http://127.0.0.1:{port}")).await?)?;
    // The server limits logins, and tokens are at hand.
    match line(&left(port, "tokens"), person) {
        Ok(token) => Ok(session.token(&token).await?),
        Err(_) => match session.password(person, PASSWORD).await? {
            turbocord_core::LoginStep::Done(id) => Ok(id),
            step => anyhow::bail!("{step:?}"),
        },
    }
}

async fn until(mut done: impl FnMut() -> bool) -> Result<()> {
    for _ in 0..200 {
        if done() {
            return Ok(());
        }
        sleep(Duration::from_millis(50)).await;
    }
    anyhow::bail!("it never happened")
}

/// A few seconds each, sometimes two at once, sometimes nobody.
async fn take_turns(talkers: &[Talker]) {
    let mut turn = 0_usize;
    loop {
        let speaks = |i: usize| i == turn % talkers.len() || turn % 5 == 3 && i == (turn + 1) % talkers.len();
        let hush = |talker: &Talker, quiet| {
            if let Some(ear) = &*talker.ear.lock() {
                ear.hush(quiet);
            }
        };
        for (i, talker) in talkers.iter().enumerate() {
            hush(talker, !speaks(i) && !talker.says);
        }
        sleep(Duration::from_millis(2500 + 700 * (turn as u64 % 3))).await;
        talkers.iter().filter(|talker| !talker.says).for_each(|talker| hush(talker, true));
        sleep(Duration::from_millis(600)).await;
        turn = turn.wrapping_add(1);
    }
}
