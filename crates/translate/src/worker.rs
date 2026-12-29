//! The thread that translates. It starts with the first text and ends after a minute
//! without any, which gives back the engine, the models and their memory.

use crate::{
    Language, markup,
    packs::{self, Error, Model, Packs},
    sandbox::{GivenUp, Loaded, Sandbox, Stopped},
};
use futures::channel::oneshot;
use parking_lot::{Condvar, Mutex};
use std::{
    collections::VecDeque,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

/// Of one request. A message of Discord has 4,000 at most, its embeds a little more.
pub const MAX_CHARS: usize = 12_000;
/// A request that is not over by then is given up.
const LIMIT: Duration = Duration::from_secs(30);
/// Without any request.
const REST: Duration = Duration::from_secs(60);
/// Requests that nobody made by hand wait here.
const QUEUE: usize = 64;
/// Models in memory: two, to go through English.
const LOADED: usize = 2;

/// Texts that go together, such as those of one message.
pub struct Ask {
    pub texts: Vec<String>,
    /// To be found out if `None`.
    pub from: Option<Language>,
    /// What it most likely is, when it cannot be told.
    pub guess: Option<Language>,
    pub to: Language,
    /// Not translated either: the user reads them.
    pub known: Vec<Language>,
    /// Nobody pressed a button: it goes after the others, and first when there are too many.
    pub automatic: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Translated {
    pub texts: Vec<String>,
    pub from: Language,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Failure {
    /// The language could not be told.
    Unknown,
    /// Already in a language the user reads.
    Known(Language),
    /// These packs are needed.
    Missing(Language, Vec<Language>),
    TooLong,
    TooSlow,
    /// A file was altered, and has to be downloaded again.
    Damaged,
    Broken,
}

pub type Answer = Result<Translated, Failure>;

struct Request {
    ask: Ask,
    answer: oneshot::Sender<Answer>,
}

#[derive(Default)]
struct Queue {
    waiting: VecDeque<Request>,
    running: bool,
    /// The translator is gone.
    closed: bool,
}

#[derive(Default)]
struct Desk {
    queue: Mutex<Queue>,
    changed: Condvar,
}

/// Dropping it ends its thread.
pub struct Translator {
    desk: Arc<Desk>,
    packs: Packs,
}

impl Translator {
    /// Costs nothing until the first request.
    pub fn new(packs: Packs) -> Self {
        Self { desk: Arc::default(), packs }
    }

    /// Dropping the receiver cancels the request. It is cancelled as well, and says so,
    /// when too many wait.
    pub fn ask(&self, ask: Ask) -> oneshot::Receiver<Answer> {
        let (answer, receiver) = oneshot::channel();
        let mut queue = self.desk.queue.lock();
        let first = queue.waiting.iter().position(|r| r.ask.automatic).filter(|_| !ask.automatic);
        let place = first.unwrap_or(queue.waiting.len());
        queue.waiting.insert(place, Request { ask, answer });
        queue.waiting.retain(|r| !r.answer.is_canceled());
        if queue.waiting.len() > QUEUE {
            // The last ones to come are the ones on screen.
            let oldest = queue.waiting.iter().position(|r| r.ask.automatic).unwrap_or(0);
            queue.waiting.remove(oldest);
        }
        if queue.running {
            self.desk.changed.notify_one();
        } else {
            let (desk, packs) = (self.desk.clone(), self.packs.clone());
            let thread = thread::Builder::new().name("translator".into()).spawn(move || work(&desk, packs));
            match thread {
                Ok(_) => queue.running = true,
                Err(e) => {
                    tracing::error!("cannot translate: {e}");
                    queue.waiting.clear();
                }
            }
        }
        receiver
    }
}

impl Drop for Translator {
    fn drop(&mut self) {
        let mut queue = self.desk.queue.lock();
        queue.closed = true;
        queue.waiting.clear();
        self.desk.changed.notify_one();
    }
}

fn work(desk: &Desk, packs: Packs) {
    let mut engine = Engine { packs, sandbox: None, loaded: Vec::new() };
    loop {
        let request = {
            let mut queue = desk.queue.lock();
            loop {
                if queue.closed {
                    return;
                }
                if let Some(request) = queue.waiting.pop_front() {
                    break request;
                }
                if desk.changed.wait_for(&mut queue, REST).timed_out() && queue.waiting.is_empty() {
                    // Under the lock: the next request starts another thread.
                    queue.running = false;
                    return;
                }
            }
        };
        let Request { ask, answer } = request;
        if !answer.is_canceled() {
            let given_up = || answer.is_canceled();
            if let Some(result) = engine.answer(&ask, &given_up) {
                let _ = answer.send(result);
            }
        }
    }
}

/// Everything that takes memory.
struct Engine {
    packs: Packs,
    sandbox: Option<Sandbox>,
    /// The last one used at the end.
    loaded: Vec<(&'static Model, Loaded)>,
}

/// Why a sentence was not translated.
enum Stop {
    /// Nobody waits any more.
    GivenUp,
    Failed(Stopped),
}

impl Engine {
    /// `None` when nobody waits for it any more.
    fn answer(&mut self, ask: &Ask, given_up: &GivenUp<'_>) -> Option<Answer> {
        if ask.texts.iter().map(|t| t.chars().count()).sum::<usize>() > MAX_CHARS {
            return Some(Err(Failure::TooLong));
        }
        let Some(from) = ask.from.or_else(|| Language::of(&ask.texts.join("\n"))).or(ask.guess) else {
            return Some(Err(Failure::Unknown));
        };
        if from == ask.to || ask.from.is_none() && ask.known.contains(&from) {
            return Some(Err(Failure::Known(from)));
        }
        let missing = self.packs.missing(from, ask.to);
        if !missing.is_empty() {
            return Some(Err(Failure::Missing(from, missing)));
        }
        let route = packs::route(from, ask.to);
        let end = Instant::now() + LIMIT;
        let mut sentence = |text: &str| {
            let mut text = text.to_owned();
            for model in &route {
                if given_up() {
                    return Err(Stop::GivenUp);
                }
                text = self.translate(model, &text, end, given_up).map_err(Stop::Failed)?;
            }
            Ok(text)
        };
        let capitals = ask.to.code() == "de";
        let texts = ask.texts.iter().map(|t| markup::translate(t, capitals, &mut sentence)).collect();
        Some(match texts {
            Ok(texts) => Ok(Translated { texts, from }),
            Err(Stop::GivenUp) => return None,
            Err(Stop::Failed(why)) => Err(match why {
                Stopped::TooSlow => Failure::TooSlow,
                Stopped::Pack(Error::Damaged) => Failure::Damaged,
                // Never what was being translated.
                other => {
                    tracing::warn!("cannot translate: {other:#}");
                    Failure::Broken
                }
            }),
        })
    }

    fn translate(
        &mut self,
        model: &'static Model,
        text: &str,
        end: Instant,
        given_up: &GivenUp<'_>,
    ) -> Result<String, Stopped> {
        // Out of the list meanwhile: a failure leaves the instance unusable.
        let mut ready = match self.loaded.iter().position(|(m, _)| std::ptr::eq(*m, model)) {
            Some(i) => self.loaded.remove(i).1,
            None => {
                if self.loaded.len() >= LOADED {
                    self.loaded.remove(0);
                }
                let sandbox = match self.sandbox.take() {
                    Some(sandbox) => sandbox,
                    None => Sandbox::new()?,
                };
                self.sandbox.insert(sandbox).load(&self.packs, model)?
            }
        };
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            self.loaded.push((model, ready));
            return Err(Stopped::TooSlow);
        }
        let translated = ready.translate(text, left, given_up)?;
        self.loaded.push((model, ready));
        Ok(translated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::executor::block_on;

    fn ask(text: &str, automatic: bool) -> Ask {
        let to = Language::ENGLISH;
        Ask { texts: vec![text.into()], from: None, guess: None, to, known: Vec::new(), automatic }
    }

    fn translator() -> (Translator, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        (Translator::new(Packs::new(dir.path())), dir)
    }

    #[test]
    fn what_cannot_be_translated_says_why() {
        let (translator, _dir) = translator();
        let french = Language::from_code("fr").unwrap();
        let answer = |ask| block_on(translator.ask(ask)).unwrap();
        let text = "Je ne sais pas ce que tu veux dire par là";
        assert_eq!(answer(ask(text, false)), Err(Failure::Missing(french, vec![french])));
        assert_eq!(answer(ask("<@1> 123 😀", false)), Err(Failure::Unknown));
        assert_eq!(
            answer(Ask { guess: Some(french), ..ask("zz", false) }),
            Err(Failure::Missing(french, vec![french]))
        );
        assert_eq!(answer(ask(&"a ".repeat(MAX_CHARS), false)), Err(Failure::TooLong));
        assert_eq!(answer(Ask { known: vec![french], ..ask(text, true) }), Err(Failure::Known(french)));
        // Said by the user, it is not guessed.
        assert_eq!(
            answer(Ask { from: Some(Language::ENGLISH), ..ask(text, false) }),
            Err(Failure::Known(Language::ENGLISH))
        );
    }

    #[test]
    fn requests_by_hand_go_first_and_the_queue_is_bounded() {
        let (translator, _dir) = translator();
        // As if the thread was busy.
        translator.desk.queue.lock().running = true;
        let waiting = |t: &Translator| -> Vec<String> {
            t.desk.queue.lock().waiting.iter().map(|r| r.ask.texts[0].clone()).collect()
        };
        let _a = translator.ask(ask("a", true));
        let b = translator.ask(ask("b", true));
        let _c = translator.ask(ask("c", false));
        assert_eq!(waiting(&translator), ["c", "a", "b"]);
        drop(b);
        let _d = translator.ask(ask("d", false));
        assert_eq!(waiting(&translator), ["c", "d", "a"]);
        let many: Vec<_> = (0..QUEUE * 2).map(|i| translator.ask(ask(&i.to_string(), true))).collect();
        let waiting = waiting(&translator);
        assert_eq!(waiting.len(), QUEUE);
        assert_eq!((&*waiting[0], &*waiting[1], &**waiting.last().unwrap()), ("c", "d", &*(QUEUE * 2 - 1).to_string()));
        // The first ones were told.
        assert!(block_on(many.into_iter().next().unwrap()).is_err());
    }
}
