//! What people of the call say, sentence by sentence, for whoever writes it down. Nothing is listened to, nor
//! even copied, unless it was asked for.

use super::Core;
use crate::clock;
use parking_lot::{Mutex, RwLock};
use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::Duration,
};
use tokio::sync::mpsc as channel;
use turbocord_audio::{Said, Sentences};
use turbocord_model::Snowflake;

/// Frames waiting to be read: several seconds of a full channel.
const WAITING: usize = 4096;
/// Between two looks at who stopped speaking.
const LOOK: Duration = Duration::from_millis(200);

/// Who is listened to.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub enum Wanted {
    #[default]
    Nobody,
    Some(BTreeSet<Snowflake>),
    Everybody,
}

struct Frame {
    person: Snowflake,
    timestamp: u32,
    data: Box<[u8]>,
    at: u64,
}

#[derive(Default)]
pub(super) struct Scribe {
    wanted: RwLock<Wanted>,
    /// To the thread that reads, while there is one.
    frames: Mutex<Option<mpsc::SyncSender<Frame>>>,
}

impl Scribe {
    /// Called from the network and from the microphone: returns at once.
    pub fn hear(&self, person: Snowflake, timestamp: u32, data: &[u8]) {
        let wanted = match &*self.wanted.read() {
            Wanted::Nobody => false,
            Wanted::Some(people) => people.contains(&person),
            Wanted::Everybody => true,
        };
        if wanted && let Some(frames) = &*self.frames.lock() {
            // Too many wait: a word is lost rather than the call.
            let _ = frames.try_send(Frame { person, timestamp, data: data.into(), at: clock::now_ms() });
        }
    }
}

impl Core {
    /// Listens to these people from now on, ourselves included if asked, whatever the call. Those we muted are
    /// not heard: the server does not send their sound. What they say
    /// comes from the receiver, until something else is asked for: a new receiver is then given.
    pub fn write_down(&self, wanted: Wanted) -> channel::UnboundedReceiver<Said> {
        let (tell, said) = channel::unbounded_channel();
        let scribe = &self.0.scribe;
        // The former thread ends once it has read what it was given.
        let mut place = scribe.frames.lock();
        *place = None;
        if wanted != Wanted::Nobody {
            let (frames, received) = mpsc::sync_channel(WAITING);
            match thread::Builder::new().name("words".into()).spawn(move || read(&received, &tell)) {
                Ok(_) => *place = Some(frames),
                Err(e) => tracing::warn!("nothing can be written down: {e}"),
            }
        }
        drop(place);
        *scribe.wanted.write() = wanted;
        said
    }
}

fn read(frames: &mpsc::Receiver<Frame>, tell: &channel::UnboundedSender<Said>) {
    let mut sentences = Sentences::default();
    loop {
        match frames.recv_timeout(LOOK) {
            Ok(Frame { person, timestamp, data, at }) => sentences.receive(person.0, timestamp, &data, at),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        for said in sentences.take(clock::now_ms()) {
            if tell.send(said).is_err() {
                return;
            }
        }
    }
    for said in sentences.finish() {
        let _ = tell.send(said);
    }
}

/// Shared with what hears the call.
pub(super) type Shared = Arc<Scribe>;
