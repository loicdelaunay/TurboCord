//! Random lives of a window, compared with what the server holds.

use super::*;
use crate::state::{LoadFailure, apply::Work};
use std::collections::{BTreeSet, VecDeque};

const OTHER: u64 = NESTED;

/// The same on every machine, without a dependency.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % n
    }
}

#[derive(Debug, Clone, Copy)]
enum Told {
    Created(u64, bool),
    Deleted(u64),
    Moved(u64),
}

struct Asked {
    epoch: u32,
    page: Page,
    /// What the server answered, once it did.
    answer: Option<Vec<u64>>,
}

struct Sim {
    world: World,
    dice: Dice,
    server: BTreeSet<u64>,
    /// Never goes back, as on Discord.
    last: u64,
    /// Whether the server sends the messages of this channel.
    subscribed: bool,
    online: bool,
    /// The connection will be resumed: what happens meanwhile is not lost.
    resumes: bool,
    told: VecDeque<Told>,
    asked: Vec<Asked>,
    /// Our messages, that the server accepted: its answer races with its events.
    sent: Vec<u64>,
    /// Those whose deletion was announced.
    deleted: BTreeSet<u64>,
    kept: BTreeSet<u64>,
    /// Something was written where nobody looked, which is not said at once.
    moved: bool,
    loads: usize,
    log: Vec<String>,
}

impl Sim {
    fn new(seed: u64) -> Self {
        let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        for _ in 0..8 {
            dice.below(2);
        }
        let last = 10 + [0, 3, 30, 200, 900][dice.below(5) as usize];
        let mut sim = Self {
            world: World::new(),
            dice,
            server: (10..=last).collect(),
            last,
            subscribed: true,
            online: true,
            resumes: false,
            told: VecDeque::new(),
            asked: Vec::new(),
            sent: Vec::new(),
            deleted: BTreeSet::new(),
            kept: BTreeSet::new(),
            moved: false,
            loads: 0,
            log: Vec::new(),
        };
        sim.log.push(format!("starts with 10..={last}"));
        sim.session();
        sim.world.state.view.set_at_bottom(PaneId(0), false);
        sim.show(true);
        sim
    }

    fn session(&mut self) {
        let mut hello = ready();
        hello["guilds"][0]["channels"][2]["last_message_id"] = json!(nth(self.last));
        self.world.ready(hello);
        self.world.state.instance_mut(ONE).unwrap().connection = Connection::Online;
        self.follow_up();
    }

    fn window(&mut self) -> Option<&mut Window> {
        self.world.state.instance_mut(ONE).unwrap().window_mut(Snowflake(GENERAL))
    }

    fn shown(&self) -> bool {
        self.world.state.shown_channel() == Some(key(GENERAL))
    }

    /// `Inner::finish`.
    fn follow_up(&mut self) {
        if std::mem::take(&mut self.world.fx).work.contains(&Work::Sync) {
            self.sync();
        }
    }

    /// `Inner::sync`.
    fn sync(&mut self) {
        if self.shown() && self.world.state.open_window(key(GENERAL)) && self.online {
            self.load(Page::Latest);
        }
    }

    fn load(&mut self, page: Page) {
        if let Some(epoch) = self.window().and_then(|w| w.begin(page)) {
            self.log.push(format!("  asks {}", say(page)));
            self.loads += 1;
            self.asked.push(Asked { epoch, page, answer: None });
        }
    }

    fn show(&mut self, shown: bool) {
        let to = if shown { GENERAL } else { OTHER };
        self.world.state.saved.tabs.navigate(Location::Channel(key(to)));
        if !shown {
            // `State::leave`.
            if let Some(window) = self.window() {
                (window.failure, window.target) = (None, None);
            }
        }
        self.world.state.view.set_at_bottom(PaneId(0), false);
        self.sync();
    }

    fn tell(&mut self, told: Told) {
        if self.online || self.resumes {
            self.told.push_back(told);
        }
    }

    fn write(&mut self, count: u64) {
        for _ in 0..count {
            self.last += 1;
            self.server.insert(self.last);
            self.announce(false);
        }
    }

    fn announce(&mut self, ours: bool) {
        if self.subscribed {
            self.tell(Told::Created(self.last, ours));
        } else {
            self.moved = true;
        }
    }

    /// In one go, for all that was written.
    fn announce_moves(&mut self) {
        if std::mem::take(&mut self.moved) {
            self.tell(Told::Moved(self.last));
        }
    }

    fn delete(&mut self, id: u64) {
        if self.server.remove(&id) && self.subscribed {
            self.tell(Told::Deleted(id));
        }
    }

    fn hear(&mut self) {
        let Some(told) = self.told.pop_front() else { return };
        self.log.push(format!("  hears {told:?}"));
        match told {
            Told::Created(n, ours) => {
                self.world.receive("MESSAGE_CREATE", message(n, GENERAL, if ours { ME } else { FRIEND }, json!({})));
            }
            Told::Deleted(n) => {
                self.deleted.insert(n);
                let keep = self.dice.below(4) == 0;
                let known = self.window().is_some_and(|w| w.get(nth(n)).is_some());
                if keep && known {
                    self.kept.insert(n);
                }
                let decision = if keep { DeleteDecision::Keep } else { DeleteDecision::Remove };
                self.world.fx = Fx::default();
                self.world.state.delete_message(key(GENERAL), nth(n), decision, &mut self.world.fx);
            }
            Told::Moved(n) => moved(&mut self.world, n),
        }
        self.follow_up();
    }

    /// `Inner::sent`.
    fn accepted(&mut self, n: u64) {
        if self.deleted.contains(&n) {
            // An answer this late does not happen.
            return;
        }
        let message = serde_json::from_value(message(n, GENERAL, ME, json!({}))).unwrap();
        self.world.fx = Fx::default();
        self.world.state.message_received(ONE, message, false, &mut self.world.fx);
        self.follow_up();
    }

    /// The server handles a request.
    fn handle(&mut self, at: usize) {
        let asked = &mut self.asked[at];
        if asked.answer.is_some() {
            return;
        }
        let before = |id: Snowflake| -> Vec<u64> {
            self.server.iter().rev().filter(|n| nth(**n) < id).take(PAGE).copied().collect()
        };
        let after = |id: Snowflake, count: usize| -> Vec<u64> {
            self.server.iter().filter(|n| nth(**n) > id).take(count).copied().collect()
        };
        asked.answer = Some(match asked.page {
            Page::Latest => before(Snowflake(u64::MAX)),
            Page::Before(id) => before(id),
            Page::After(id) => after(id, PAGE),
            Page::Around(id) => {
                let half = PAGE / 2;
                let own = self.server.iter().filter(|n| nth(**n) == id).copied();
                before(id).into_iter().take(half).chain(own).chain(after(id, half - 1)).collect()
            }
        });
    }

    fn answer(&mut self, at: usize, fails: bool) {
        self.handle(at);
        let Asked { epoch, page, answer } = self.asked.remove(at);
        let answer = answer.unwrap();
        self.log.push(format!("  answered {} {}", say(page), if fails { "failure".into() } else { runs(&answer) }));
        if fails {
            self.world.fx = Fx::default();
            let failure = Err(LoadFailure::Network);
            self.world.state.history_received(key(GENERAL), epoch, page, failure, &mut self.world.fx);
            return self.follow_up();
        }
        let missing = self.world.answered(GENERAL, epoch, page, answer.into_iter().map(plain).collect());
        // `Inner::deleted`.
        for id in missing {
            self.world.state.delete_message(key(GENERAL), id, DeleteDecision::Remove, &mut Fx::default());
        }
        self.follow_up();
        self.sync();
    }

    fn step(&mut self) {
        let roll = self.dice.below(103);
        match roll {
            0..=24 => {
                let count = 1 + self.dice.below(3);
                self.log.push(format!("{count} written"));
                self.write(count);
            }
            25..=27 => {
                let count = 40 + self.dice.below(300);
                self.log.push(format!("{count} written"));
                self.write(count);
            }
            28..=33 if !self.server.is_empty() => {
                // Mostly the recent ones.
                let back = if self.dice.below(3) > 0 { self.dice.below(4) } else { self.dice.below(400) };
                let id = self.server.iter().rev().nth(back as usize).copied();
                if let Some(id) = id {
                    self.log.push(format!("{id} deleted"));
                    self.delete(id);
                }
            }
            34..=54 => {
                self.log.push("hears".into());
                for _ in 0..=self.dice.below(20) {
                    self.hear();
                }
            }
            55..=59 if !self.asked.is_empty() => {
                let at = self.dice.below(self.asked.len() as u64) as usize;
                self.log.push(format!("handles {}", say(self.asked[at].page)));
                self.handle(at);
            }
            60..=74 if !self.asked.is_empty() => {
                let at = self.dice.below(self.asked.len() as u64) as usize;
                self.log.push("answer".into());
                let fails = self.dice.below(12) == 0;
                self.answer(at, fails);
            }
            75..=80 if self.shown() && self.online => {
                self.log.push("scrolls up".into());
                self.world.state.view.set_at_bottom(PaneId(0), false);
                self.scroll(true);
            }
            81..=85 if self.shown() && self.online => {
                self.log.push("scrolls down".into());
                self.scroll(false);
            }
            86..=87 if self.shown() && self.online => {
                let from = self.dice.below(self.last) + 1;
                self.log.push(format!("jumps to {from}"));
                self.world.state.view.set_at_bottom(PaneId(0), false);
                self.load(Page::Around(nth(from)));
            }
            88 if self.shown() && self.online => {
                self.log.push("back to the present".into());
                self.load(Page::Latest);
            }
            89..=91 => {
                let to = !self.shown();
                self.log.push(format!("shows {to}"));
                self.show(to);
            }
            92..=93 => {
                self.announce_moves();
                self.subscribed = !self.subscribed;
                self.log.push(format!("subscribed {}", self.subscribed));
            }
            94..=95 if self.online => {
                self.resumes = self.dice.below(2) == 0;
                self.log.push(format!("offline, will resume: {}", self.resumes));
                self.online = false;
                if !self.resumes {
                    self.told.clear();
                }
                self.world.state.instance_mut(ONE).unwrap().connection = Connection::Connecting;
            }
            96..=97 => self.back_online(),
            // Forwarding goes to channels nobody looks at.
            98 if self.online && (self.subscribed || !self.shown()) => {
                self.last += 1;
                self.log.push(format!("{} sent", self.last));
                self.server.insert(self.last);
                self.announce(true);
                self.sent.push(self.last);
            }
            99 if !self.sent.is_empty() => {
                let n = self.sent.remove(0);
                self.log.push(format!("{n} accepted"));
                self.accepted(n);
            }
            100 => {
                let there = self.window().is_some_and(|w| w.is_live());
                self.world.state.view.set_at_bottom(PaneId(0), there);
            }
            101 => self.announce_moves(),
            _ => {
                let failed = self.window().and_then(|w| w.failure.map(|_| w.to_retry()));
                if let Some(page) = failed.filter(|_| self.online) {
                    self.log.push("tries again".into());
                    self.load(page);
                }
            }
        }
    }

    fn back_online(&mut self) {
        if !self.online {
            self.log.push("online".into());
            self.online = true;
            if self.resumes {
                self.world.state.instance_mut(ONE).unwrap().connection = Connection::Online;
                self.world.state.forget_failures(ONE);
                self.sync();
            } else {
                self.told.clear();
                self.session();
            }
        }
    }

    fn scroll(&mut self, up: bool) {
        let Some(window) = self.window() else { return };
        let page = if up { window.oldest().map(Page::Before) } else { window.newest().map(Page::After) };
        if let Some(page) = page {
            self.load(page);
        }
    }

    fn settle(&mut self) {
        self.back_online();
        self.announce_moves();
        self.subscribed = true;
        // Looking at it again says where the channel is at.
        self.show(false);
        self.show(true);
        let start = self.loads;
        loop {
            while !self.told.is_empty() {
                self.hear();
            }
            while !self.sent.is_empty() {
                let n = self.sent.remove(0);
                self.accepted(n);
            }
            if !self.asked.is_empty() {
                self.answer(0, false);
            } else if let Some(page) = self.window().and_then(|w| w.failure.map(|_| w.to_retry())) {
                self.load(page);
            } else {
                break;
            }
            assert!(self.loads - start < 12, "loads for ever");
        }
    }

    /// What is on screen is a run of what the server has.
    fn check(&mut self, settled: bool) {
        let ids: Vec<_> = self.world.window(GENERAL).iter().map(|i| i.message.id).collect();
        assert!(ids.windows(2).all(|w| w[0] < w[1]), "in order, once each: {ids:?}");
        if !settled {
            return;
        }
        let kept: BTreeSet<_> = self.kept.iter().map(|n| nth(*n)).collect();
        let deleted: BTreeSet<_> = self.deleted.iter().map(|n| nth(*n)).collect();
        let window = self.world.window(GENERAL);
        assert!(window.ready && window.loading == Loading::default(), "loaded");
        let first = if window.has_older { ids.first().copied() } else { Some(Snowflake(0)) };
        let last = if window.has_newer { ids.last().copied() } else { Some(Snowflake(u64::MAX)) };
        let (Some(first), Some(last)) = (first, last) else { panic!("empty, with more to load") };
        let there: Vec<_> = self.server.iter().map(|n| nth(*n)).filter(|n| (first..=last).contains(n)).collect();
        let missing: Vec<_> = there.iter().filter(|n| ids.binary_search(n).is_err()).collect();
        assert!(missing.is_empty(), "{} missing, from {:?}", missing.len(), missing.first().map(|n| number(**n)));
        let ghosts: Vec<_> = ids.iter().filter(|n| deleted.contains(n) && !kept.contains(n)).collect();
        assert!(ghosts.is_empty(), "deleted, and still there: {ghosts:?}");
    }

    /// Scrolling leads to both ends.
    fn walk(&mut self) {
        for up in [false, true, false] {
            for turn in 0.. {
                let window = self.world.window(GENERAL);
                if !(if up { window.has_older } else { window.has_newer }) {
                    break;
                }
                assert!(turn < self.server.len() / 10 + 10, "never gets to the end");
                self.world.state.view.set_at_bottom(PaneId(0), false);
                self.scroll(up);
                assert!(!self.asked.is_empty(), "nothing asked, up {up}");
                while !self.asked.is_empty() {
                    self.answer(0, false);
                }
                self.check(true);
            }
        }
    }
}

fn number(id: Snowflake) -> u64 {
    (id.timestamp_ms() - START) / 1000
}

fn say(page: Page) -> String {
    match page {
        Page::Latest => "latest".into(),
        Page::Before(id) => format!("before {}", number(id)),
        Page::After(id) => format!("after {}", number(id)),
        Page::Around(id) => format!("around {}", number(id)),
    }
}

/// `1..=3 5..=9`
fn runs(ids: &[u64]) -> String {
    let mut runs: Vec<(u64, u64)> = Vec::new();
    for n in ids.iter().copied().collect::<BTreeSet<_>>() {
        match runs.last_mut() {
            Some((_, end)) if *end + 1 == n => *end = n,
            _ => runs.push((n, n)),
        }
    }
    runs.iter().map(|(a, b)| format!("{a}..={b} ")).collect()
}

fn live(seed: u64, steps: usize, pause: usize) -> Result<(), String> {
    let mut sim = Sim::new(seed);
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        for step in 0..steps {
            sim.step();
            sim.check(false);
            if step % pause == pause - 1 {
                sim.log.push("-- settles".into());
                sim.settle();
                sim.check(true);
                sim.walk();
            }
        }
    }));
    outcome.map_err(|e| {
        let why = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| (*s).to_owned()));
        let window: Vec<_> = sim.world.window(GENERAL).iter().map(|i| number(i.message.id)).collect();
        let tail: Vec<_> = sim.log.iter().rev().take(4000).rev().cloned().collect();
        format!("seed {seed}: {}\nwindow: {}\n{}", why.unwrap_or_default(), runs(&window), tail.join("\n"))
    })
}

/// `SEED`, `SEEDS`, `STEPS` and `PAUSE` look further than a normal run does.
#[test]
fn whatever_happens_nothing_is_missing_between_two_messages() {
    let env = |name: &str, default: u64| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default);
    let (from, count) = (env("SEED", 1), env("SEEDS", 60));
    let mut failures = Vec::new();
    for seed in from..from + count {
        failures.extend(live(seed, env("STEPS", 160) as usize, env("PAUSE", 40) as usize).err());
    }
    failures.sort_by_key(|f| f.lines().count());
    assert!(failures.is_empty(), "{} of {count} lives\n{}", failures.len(), failures[0]);
}
