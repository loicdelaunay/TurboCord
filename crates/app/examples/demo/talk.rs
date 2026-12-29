//! People in a voice channel, each with an invented voice, so that calls can be seen and heard
//! without a microphone. They take turns, as people do.

use super::{PASSWORD, known, left, line};
use anyhow::{Context, Result};
use std::{sync::Arc, time::Duration};
use tokio::time::sleep;
use turbocord_core::{
    Core, CoreConfig, InstanceId, Key, MemoryStore, NoHooks,
    audio::synthetic::{Ear, Synthetic},
    state::CallStatus,
};

struct Talker {
    name: String,
    core: Core,
    /// Silences their microphone.
    ear: Ear,
}

/// Until Ctrl+C.
pub async fn talk(port: &str, channel: &str, people: &[&str]) -> Result<()> {
    let folder = tempfile::tempdir()?;
    let channel = super::find(&known(port, people[0]).await?, channel).await?;
    let mut talkers = Vec::new();
    for (i, person) in people.iter().enumerate() {
        let (devices, ear) = Synthetic::voice(110.0 + 45.0 * i as f32);
        ear.hush(true);
        let mut config = CoreConfig::new(folder.path().join(person), "en-US");
        config.runtime = Some(tokio::runtime::Handle::current());
        config.secrets = Arc::new(MemoryStore::default());
        // One call each: the devices are opened once.
        let devices = parking_lot::Mutex::new(Some(devices));
        config.backends = Arc::new(move || Box::new(devices.lock().take().unwrap_or_else(|| Synthetic::new(None).0)));
        let (core, _) = Core::start(config, Arc::new(NoHooks)).await?;
        // They have nobody to hear: it would only take time.
        core.update_settings(|s| s.voice.sound = Synthetic::settings());
        let id = log_in(&core, port, person).await?;
        let channel = Key::new(id, channel);
        until(|| core.read(|s| s.channel(channel).is_some())).await.context("no such channel")?;
        core.join_call(channel)?;
        let there = || core.read(|s| s.call.as_ref().is_some_and(|c| c.status == CallStatus::Connected));
        until(there).await.context("the call does not connect")?;
        println!("{person} is there");
        talkers.push(Talker { name: (*person).to_owned(), core, ear });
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
        for (i, talker) in talkers.iter().enumerate() {
            talker.ear.hush(!speaks(i));
        }
        sleep(Duration::from_millis(2500 + 700 * (turn as u64 % 3))).await;
        talkers.iter().for_each(|t| t.ear.hush(true));
        sleep(Duration::from_millis(600)).await;
        turn = turn.wrapping_add(1);
    }
}
