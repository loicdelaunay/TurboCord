//! The thread that listens. It starts with the first sound and ends after a minute without any, which
//! gives back the models and their memory: about 120 MB for each.

use crate::packs::{Language, Need, Packs, helper};
use futures::channel::oneshot;
use parking_lot::{Condvar, Mutex};
use std::{
    collections::VecDeque,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use tinyasr::{DEFAULT_BEAM, Files, Models, Transcription, lid};
use turbocord_packs::Error;

/// Samples a second of what is given, in one channel.
pub const RATE: u32 = tinyasr::SAMPLE_RATE;
/// Of one request.
pub const LONGEST: Duration = Duration::from_secs(20 * 60);
/// Without any request.
const REST: Duration = Duration::from_secs(60);
/// Requests that nobody made by hand wait here.
const QUEUE: usize = 64;
/// Models in memory: two people may speak two languages.
const LOADED: usize = 2;
/// How sure the language has to be, for that many seconds of speech: the less was heard, the surer.
const SURE: [(f32, f32); 3] = [(5.0, 0.6), (2.0, 0.75), (0.0, 0.85)];
/// The same for a language that nobody usually speaks there.
const OBVIOUS: [(f32, f32); 3] = [(8.0, 0.7), (5.0, 0.8), (0.0, 0.9)];
/// From there, a guess is better than nothing.
const PLAUSIBLE: f32 = 0.4;

/// Something to listen to.
#[derive(Clone)]
pub struct Ask {
    /// At [`RATE`], from -1 to 1.
    pub sound: Arc<[f32]>,
    /// To be found out if `None`.
    pub language: Option<Language>,
    /// Those that are usual there, the most likely first: another one has to be obvious, as its model has to
    /// come first.
    pub likely: Vec<Language>,
    /// Names that may be said there, for them to be written as they are.
    pub names: Vec<String>,
    /// Nobody pressed a button: it goes after the others, and first when there are too many.
    pub automatic: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Heard {
    pub text: String,
    pub language: Language,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Failure {
    /// Nobody speaks.
    Silence,
    Missing(Need),
    TooLong,
    /// A file was altered, and has to be downloaded again.
    Damaged,
    Broken,
}

pub type Answer = Result<Heard, Failure>;

struct Request {
    ask: Ask,
    answer: oneshot::Sender<Answer>,
}

#[derive(Default)]
struct Queue {
    waiting: VecDeque<Request>,
    running: bool,
    /// The listener is gone.
    closed: bool,
}

#[derive(Default)]
struct Desk {
    queue: Mutex<Queue>,
    changed: Condvar,
}

/// Dropping it ends what it does.
pub struct Listener {
    packs: Packs,
    desk: Arc<Desk>,
}

impl Listener {
    pub fn new(packs: Packs) -> Self {
        Self { packs, desk: Arc::default() }
    }

    /// Dropping the answer gives up, if it is not being written yet. It is cancelled when too many are waiting.
    pub fn ask(&self, ask: Ask) -> oneshot::Receiver<Answer> {
        let (answer, receiver) = oneshot::channel();
        let mut queue = self.desk.queue.lock();
        queue.waiting.retain(|r| !r.answer.is_canceled());
        let request = Request { ask, answer };
        if request.ask.automatic {
            let automatic = queue.waiting.iter().filter(|r| r.ask.automatic).count();
            if automatic >= QUEUE
                && let Some(oldest) = queue.waiting.iter().position(|r| r.ask.automatic)
            {
                queue.waiting.remove(oldest);
            }
            queue.waiting.push_back(request);
        } else {
            let place = queue.waiting.iter().take_while(|r| !r.ask.automatic).count();
            queue.waiting.insert(place, request);
        }
        if !queue.running {
            let (packs, desk) = (self.packs.clone(), self.desk.clone());
            let started = thread::Builder::new().name("speech".into()).spawn(move || work(packs, &desk));
            match started {
                Ok(_) => queue.running = true,
                // The answers are cancelled.
                Err(e) => {
                    tracing::warn!("nothing can listen: {e}");
                    queue.waiting.clear();
                }
            }
        }
        drop(queue);
        self.desk.changed.notify_one();
        receiver
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let mut queue = self.desk.queue.lock();
        queue.closed = true;
        queue.waiting.clear();
        self.desk.changed.notify_one();
    }
}

fn work(packs: Packs, desk: &Desk) {
    let mut ears = Ears { packs, tongues: None, models: VecDeque::new() };
    loop {
        let request = {
            let mut queue = desk.queue.lock();
            let until = Instant::now() + REST;
            loop {
                if let Some(request) = queue.waiting.pop_front() {
                    break request;
                }
                if queue.closed || desk.changed.wait_until(&mut queue, until).timed_out() && queue.waiting.is_empty() {
                    queue.running = false;
                    return;
                }
            }
        };
        if !request.answer.is_canceled() {
            let _ = request.answer.send(ears.hear(&request.ask));
        }
    }
}

/// Half of the processor at most: a call may be going on.
fn threads() -> usize {
    thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 4))
}

struct Ears {
    packs: Packs,
    /// What tells languages apart.
    tongues: Option<lid::Model>,
    /// The last one used comes last.
    models: VecDeque<(&'static str, Models)>,
}

impl Ears {
    fn read(&self, file: turbocord_packs::File, need: Need) -> Result<Vec<u8>, Failure> {
        self.packs.read(&file).map_err(|e| match e {
            Error::Damaged => Failure::Damaged,
            Error::Io(e) if e.kind() == std::io::ErrorKind::NotFound => Failure::Missing(need),
            e => {
                tracing::warn!("a model cannot be read: {e}");
                Failure::Broken
            }
        })
    }

    fn hear(&mut self, ask: &Ask) -> Answer {
        if ask.sound.len() as u64 > LONGEST.as_secs() * u64::from(RATE) {
            return Err(Failure::TooLong);
        }
        let language = match ask.language {
            Some(language) => language,
            None => self.language(&ask.sound, &ask.likely)?,
        };
        let model = self.model(language)?;
        let broken = |e: String| {
            tracing::warn!("cannot listen: {e}");
            Failure::Broken
        };
        let mut writing = Transcription::new(model, language.code(), DEFAULT_BEAM).map_err(broken)?;
        let names: Vec<_> = ask.names.iter().map(|name| (name.as_str(), 1.0)).collect();
        writing.set_context(&names, 0.0);
        writing.push(&ask.sound);
        writing.finish();
        let mut text = String::new();
        for word in writing.flatten() {
            if !text.is_empty() && !word.join && !text.ends_with(char::is_whitespace) {
                text.push(' ');
            }
            text.push_str(&word.text);
        }
        let text = text.trim().to_owned();
        if text.is_empty() { Err(Failure::Silence) } else { Ok(Heard { text, language }) }
    }

    fn language(&mut self, sound: &[f32], likely: &[Language]) -> Result<Language, Failure> {
        if self.tongues.is_none() {
            let bytes = self.read(helper("tinylid"), Need::Ears)?;
            let mut tongues = lid::Model::from_bytes(&bytes).map_err(broken)?;
            tongues.set_vad(&self.read(helper("silero-vad"), Need::Ears)?).map_err(broken)?;
            tongues.set_threads(threads());
            self.tongues = Some(tongues);
        }
        let Some(tongues) = &self.tongues else { return Err(Failure::Broken) };
        let speech = tongues.speech(lid::first_30s(sound, RATE)).unwrap_or_else(|| sound.to_vec());
        if speech.is_empty() {
            return Err(Failure::Silence);
        }
        let among = |candidates: &[Language]| {
            let codes: Vec<_> = candidates.iter().map(|l| l.code()).collect();
            let (code, sure) = tongues.detect(&speech, &codes)?;
            Some((Language::from_code(&code)?, sure))
        };
        let seconds = speech.len() as f32 / RATE as f32;
        let needed = |steps: [(f32, f32); 3]| steps.iter().find(|(from, _)| seconds >= *from).map_or(1.0, |s| s.1);
        let anywhere = among(&Language::all().collect::<Vec<_>>());
        let mut usual = self.packs.languages();
        usual.extend(likely);
        if let Some((language, sure)) = anywhere {
            let known = usual.is_empty() || usual.contains(&language);
            if sure >= needed(if known { SURE } else { OBVIOUS }) {
                return Ok(language);
            }
        }
        // It is less often wrong among those that one usually hears.
        if let Some((language, sure)) = among(&usual)
            && sure >= PLAUSIBLE
        {
            return Ok(language);
        }
        likely.first().copied().or(anywhere.map(|(language, _)| language)).ok_or(Failure::Silence)
    }

    fn model(&mut self, language: Language) -> Result<&Models, Failure> {
        let (file, need) = (language.model(), Need::Language(language));
        match self.models.iter().position(|(hash, _)| *hash == file.sha256) {
            Some(known) => {
                let model = self.models.remove(known);
                self.models.extend(model);
            }
            None => {
                // The former one goes first, for its memory.
                while self.models.len() >= LOADED {
                    self.models.pop_front();
                }
                let (asr, vad) = (self.read(file, need)?, self.read(helper("silero-vad"), need)?);
                let mut model = Models::load(Files { asr: &asr, vad: &vad }).map_err(broken)?;
                drop(asr);
                model.set_para(Some(&self.read(helper("tinypar"), need)?)).map_err(broken)?;
                model.set_threads(threads());
                self.models.push_back((file.sha256, model));
            }
        }
        self.models.back().map(|(_, model)| model).ok_or(Failure::Broken)
    }
}

fn broken(why: &str) -> Failure {
    tracing::warn!("a model cannot be used: {why}");
    Failure::Broken
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::executor::block_on;

    fn ask(sound: Vec<f32>) -> Ask {
        Ask { sound: sound.into(), language: None, likely: Vec::new(), names: Vec::new(), automatic: false }
    }

    #[test]
    fn what_is_missing_is_said() {
        let dir = tempfile::tempdir().unwrap();
        let listener = Listener::new(Packs::new(dir.path()));
        let hear = |ask| block_on(listener.ask(ask)).unwrap();
        assert_eq!(hear(ask(vec![0.1; 16_000])), Err(Failure::Missing(Need::Ears)));
        let french = Language::from_code("fr").unwrap();
        let known = Ask { language: Some(french), ..ask(vec![0.1; 16_000]) };
        assert_eq!(hear(known), Err(Failure::Missing(Need::Language(french))));
        assert_eq!(hear(ask(vec![0.0; (LONGEST.as_secs() as usize + 1) * 16_000])), Err(Failure::TooLong));
    }

    #[test]
    fn what_waits_is_given_up_with_the_listener() {
        let dir = tempfile::tempdir().unwrap();
        let listener = Listener::new(Packs::new(dir.path()));
        // Never started: nothing takes them.
        listener.desk.queue.lock().running = true;
        let first = listener.ask(Ask { automatic: true, ..ask(vec![]) });
        let others: Vec<_> = (0..QUEUE).map(|_| listener.ask(Ask { automatic: true, ..ask(vec![]) })).collect();
        assert!(block_on(first).is_err(), "too many");
        let pressed = listener.ask(ask(vec![]));
        assert!(!listener.desk.queue.lock().waiting[0].ask.automatic, "before the others");
        drop(listener);
        assert!(block_on(pressed).is_err() && others.into_iter().all(|o| block_on(o).is_err()));
    }
}
