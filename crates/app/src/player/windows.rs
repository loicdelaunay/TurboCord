//! The players of Windows: the sessions it shows in its own volume panel.
//!
//! Everything happens on a thread of its own, which sleeps until a player changes or
//! the user asks for something.

use super::{Can, Line, MAX_PLAYERS, Order, Playing, Source, System, Tell, name_of, one_line};
use anyhow::Context as _;
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    io::Write,
    sync::mpsc::{Receiver, Sender, channel},
    thread,
    time::{Duration, Instant, SystemTime},
};
use turbocord_core::Core;
use windows::{
    Foundation::TypedEventHandler,
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionMediaProperties as Media,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Storage::Streams::{Buffer, DataReader, IRandomAccessStreamWithContentType, InputStreamOptions},
    core::Result,
};

/// A change comes as several signals: they are read once.
const SETTLE: Duration = Duration::from_millis(100);
/// Not all players say what became of an order.
const CHECK: Duration = Duration::from_secs(1);
const PATIENCE: Duration = Duration::from_secs(3);
const MAX_COVER: u32 = 8 << 20;
const COVER_FILES: &str = "turbocord-cover-";
/// Times are counted in tenths of microseconds, dates since 1601.
const TICKS: f64 = 1e7;
const EPOCH: f64 = 11_644_473_600.0;

enum Signal {
    /// Players came or went.
    Sessions,
    /// Another title or cover.
    Track(String),
    /// Paused, moved...
    Playback,
    Order(String, Order),
    Stop,
}

struct Sessions(Sender<Signal>);

impl System for Sessions {
    fn order(&self, player: &str, order: Order) {
        let _ = self.0.send(Signal::Order(player.to_owned(), order));
    }
}

impl Drop for Sessions {
    fn drop(&mut self) {
        let _ = self.0.send(Signal::Stop);
    }
}

pub fn listen(tell: Tell, _: &Core) -> Option<Box<dyn System>> {
    let (signals, received) = channel();
    let own = signals.clone();
    let listening = move || {
        if let Err(e) = serve(&own, &received, &tell) {
            tracing::warn!("what plays on this computer is not known: {e:#}");
        }
        let _ = tell.unbounded_send(Vec::new());
    };
    thread::Builder::new().name("players".into()).spawn(listening).ok()?;
    Some(Box::new(Sessions(signals)))
}

/// Waits for an answer of the system, but not forever: it may have to ask the player.
fn within<T>(start: impl FnOnce(Sender<Result<T>>) -> Result<()>) -> anyhow::Result<T> {
    let (done, answer) = channel();
    start(done)?;
    Ok(answer.recv_timeout(PATIENCE).context("no answer")??)
}

#[derive(Default)]
struct Track {
    title: String,
    artist: String,
    /// Deleted with it.
    cover: Option<(u64, tempfile::TempPath)>,
}

struct Player {
    id: String,
    session: Session,
    /// Of the three handlers, to remove them. 0 for none.
    tokens: [i64; 3],
    track: Track,
}

impl Drop for Player {
    fn drop(&mut self) {
        let [media, playback, timeline] = self.tokens;
        let _ = self.session.RemoveMediaPropertiesChanged(media);
        let _ = self.session.RemovePlaybackInfoChanged(playback);
        let _ = self.session.RemoveTimelinePropertiesChanged(timeline);
    }
}

fn follow(id: String, session: Session, signals: &Sender<Signal>) -> Result<Player> {
    let (media, playback, timeline) = (signals.clone(), signals.clone(), signals.clone());
    let named = id.clone();
    let mut player = Player { id, session, tokens: [0; 3], track: Track::default() };
    let session = &player.session;
    player.tokens[0] = session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
        let _ = media.send(Signal::Track(named.clone()));
        Ok(())
    }))?;
    player.tokens[1] = session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
        let _ = playback.send(Signal::Playback);
        Ok(())
    }))?;
    player.tokens[2] = session.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
        let _ = timeline.send(Signal::Playback);
        Ok(())
    }))?;
    Ok(player)
}

fn all(manager: &Manager, signals: &Sender<Signal>) -> Result<Vec<Player>> {
    let mut players: Vec<Player> = Vec::new();
    for session in manager.GetSessions()?.into_iter().take(MAX_PLAYERS) {
        // One that leaves meanwhile does not hide the others.
        let Ok(program) = session.SourceAppUserModelId() else { continue };
        let program = program.to_string_lossy();
        // The same program can have several.
        let before = players.iter().filter(|p| p.id.split_once(' ').is_some_and(|(_, of)| of == program)).count();
        players.extend(follow(format!("{before} {program}"), session, signals).ok());
    }
    Ok(players)
}

/// Covers of a former run: the end of the application does not wait for this thread.
fn clean() {
    for file in std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() {
        if file.file_name().to_string_lossy().starts_with(COVER_FILES) {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

fn serve(signals: &Sender<Signal>, received: &Receiver<Signal>, tell: &Tell) -> anyhow::Result<()> {
    clean();
    let manager = within(|done| Manager::RequestAsync()?.when(move |r| _ = done.send(r)))?;
    let coming = signals.clone();
    let token = manager.SessionsChanged(&TypedEventHandler::new(move |_, _| {
        let _ = coming.send(Signal::Sessions);
        Ok(())
    }))?;
    let mut players = Vec::new();
    let mut next = Some(Signal::Sessions);
    // Reads again at that time, for what was ordered.
    let mut check: Option<Instant> = None;
    'listening: loop {
        let first = match (next.take(), check) {
            (Some(signal), _) => signal,
            (None, None) => received.recv()?,
            (None, Some(at)) => {
                received.recv_timeout(at.saturating_duration_since(Instant::now())).unwrap_or_else(|_| {
                    check = None;
                    Signal::Playback
                })
            }
        };
        if !matches!(first, Signal::Order(..) | Signal::Stop) {
            thread::sleep(SETTLE);
        }
        let (mut changed, mut sessions, mut tracks) = (false, false, Vec::new());
        for signal in std::iter::once(first).chain(received.try_iter()) {
            match signal {
                Signal::Stop => break 'listening,
                Signal::Order(id, order) => {
                    if let Some(player) = players.iter().find(|p: &&Player| p.id == id) {
                        // The answer says little: what it does is told as a change.
                        let _ = obey(&player.session, order);
                        check = Some(Instant::now() + CHECK);
                    }
                }
                Signal::Sessions => sessions = true,
                Signal::Track(id) => tracks.push(id),
                Signal::Playback => changed = true,
            }
        }
        if sessions {
            players = all(&manager, signals)?;
        }
        for player in players.iter_mut().filter(|p| sessions || tracks.contains(&p.id)) {
            read_track(&player.session, &mut player.track)
                .unwrap_or_else(|e| tracing::debug!("a track cannot be read: {e:#}"));
        }
        if changed || sessions || !tracks.is_empty() {
            let shown = players.iter().filter_map(|p| playing(p).ok().flatten()).collect();
            if tell.unbounded_send(shown).is_err() {
                break;
            }
        }
    }
    let _ = manager.RemoveSessionsChanged(token);
    Ok(())
}

fn obey(session: &Session, order: Order) -> Result<()> {
    match order {
        Order::Previous => session.TrySkipPreviousAsync()?,
        Order::Toggle => session.TryTogglePlayPauseAsync()?,
        Order::Next => session.TrySkipNextAsync()?,
        Order::Seek(to) => {
            let start = session.GetTimelineProperties()?.StartTime()?.Duration;
            session.TryChangePlaybackPositionAsync(start + (to.as_secs_f64() * TICKS) as i64)?
        }
        // Never offered: Windows has none for a player.
        Order::Volume(_) => return Ok(()),
    };
    Ok(())
}

fn read_track(session: &Session, track: &mut Track) -> anyhow::Result<()> {
    let media = within(|done| session.TryGetMediaPropertiesAsync()?.when(move |r| _ = done.send(r)))?;
    let artist = media.Artist()?.to_string_lossy();
    track.title = one_line(&media.Title()?.to_string_lossy());
    track.artist = one_line(&if artist.is_empty() { media.AlbumArtist()?.to_string_lossy() } else { artist });
    let picture = read_cover(&media).unwrap_or_else(|e| {
        tracing::debug!("a cover cannot be read: {e:#}");
        None
    });
    let known = track.cover.as_ref().map(|(hash, _)| *hash);
    track.cover = match picture {
        Some((hash, _)) if Some(hash) == known => return Ok(()),
        Some((hash, bytes)) => {
            // Pictures are read from files or from the web.
            let mut file = tempfile::Builder::new().prefix(COVER_FILES).tempfile()?;
            file.write_all(&bytes)?;
            Some((hash, file.into_temp_path()))
        }
        None => None,
    };
    Ok(())
}

fn read_cover(media: &Media) -> anyhow::Result<Option<(u64, Vec<u8>)>> {
    // An error stands for none.
    let Ok(reference) = media.Thumbnail() else { return Ok(None) };
    let bytes = within(|done| {
        // Read on that thread: a player that hangs does not keep ours.
        reference.OpenReadAsync()?.when(move |stream| _ = done.send(stream.and_then(|s| read_whole(&s))))
    })?;
    if bytes.is_empty() {
        return Ok(None);
    }
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    Ok(Some((hasher.finish(), bytes)))
}

/// Nothing when it is too large.
fn read_whole(stream: &IRandomAccessStreamWithContentType) -> Result<Vec<u8>> {
    let size = u32::try_from(stream.Size()?).unwrap_or(u32::MAX);
    if size > MAX_COVER {
        return Ok(Vec::new());
    }
    let filled = stream.ReadAsync(&Buffer::Create(size)?, size, InputStreamOptions::None)?.join()?;
    let mut bytes = vec![0; filled.Length()?.min(size) as usize];
    DataReader::FromBuffer(&filled)?.ReadBytes(&mut bytes)?;
    Ok(bytes)
}

fn playing(player: &Player) -> Result<Option<Playing>> {
    let info = player.session.GetPlaybackInfo()?;
    let paused = match info.PlaybackStatus()? {
        // Between two tracks.
        Status::Playing | Status::Changing => false,
        Status::Paused => true,
        _ => return Ok(None),
    };
    let track = &player.track;
    if paused && track.title.is_empty() && track.artist.is_empty() {
        return Ok(None);
    }
    let controls = info.Controls()?;
    let speed = (!paused).then(|| info.PlaybackRate().and_then(|r| r.Value()).unwrap_or(1.0));
    let line = player.session.GetTimelineProperties().and_then(|line| {
        let seconds = |ticks: i64| ticks as f64 / TICKS;
        let start = line.StartTime()?.Duration;
        let at = seconds(line.Position()?.Duration.saturating_sub(start));
        let told = seconds(line.LastUpdatedTime()?.UniversalTime) - EPOCH;
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs_f64();
        // Told a while ago, and it went on since.
        let since = if told > 0.0 { (now - told).max(0.0) } else { 0.0 };
        let length = seconds(line.EndTime()?.Duration.saturating_sub(start));
        Ok(Line::new(length, at + since * speed.unwrap_or(0.0), speed, Instant::now()))
    });
    let line = line.unwrap_or(None);
    let can = |allowed: Result<bool>| allowed.unwrap_or(false);
    let program = player.id.split_once(' ').map_or("", |(_, program)| program);
    Ok(Some(Playing {
        id: player.id.clone(),
        player: name_of(program),
        title: track.title.clone(),
        artist: track.artist.clone(),
        cover: track.cover.as_ref().map(|(_, path)| Source::File(path.to_path_buf().into())),
        paused,
        can: Can {
            previous: can(controls.IsPreviousEnabled()),
            toggle: can(if paused { controls.IsPlayEnabled() } else { controls.IsPauseEnabled() }),
            next: can(controls.IsNextEnabled()),
            seek: can(controls.IsPlaybackPositionEnabled()) && line.is_some(),
        },
        line,
        volume: None,
    }))
}
