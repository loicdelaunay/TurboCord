//! Notes of what is said in a call: of one person, or of a whole channel with those who come and go. Only the
//! text is kept, on this computer.

mod page;
pub mod store;

pub use page::open;

use crate::{
    background,
    bridge::follow,
    calls, format,
    i18n::{Translate, notes as t},
    overlay,
    shared::AppExt,
    speech::{self, Trouble},
};
use gpui_kit::{prelude::*, *};
use std::{
    collections::{BTreeSet, HashMap},
    time::Duration,
};
use store::{Line, Note, Store, What};
use turbocord_core::{Change, Key, Outgoing, Snowflake, State, Wanted, audio::Said, clock};
use turbocord_speech::{Ask, Failure, Language};

/// Between two reminders that it goes on.
const REMINDER: Duration = Duration::from_secs(30 * 60);
/// Between two writings on the disk.
const SAVING: Duration = Duration::from_secs(5);

/// A note that goes on.
struct Going {
    note: Note,
    /// Those who were last seen there.
    there: BTreeSet<Snowflake>,
    /// On the disk, in bytes.
    size: u64,
    /// Will be written soon.
    saving: bool,
    _reminder: Task<()>,
}

/// Which note takes what is heard, and from whom.
struct Concerned {
    began: u64,
    channel: Key,
    whom: Option<Snowflake>,
}

pub struct Notes {
    store: Store,
    going: Vec<Going>,
    /// Takes what people say, for as long as somebody is listened to.
    listening: Option<Task<()>>,
    /// The last language of each one.
    tongues: HashMap<Snowflake, Language>,
    /// Sentences that are being written.
    writing: usize,
    /// What prevents it, said once.
    told: Option<Trouble>,
    _follow: Subscription,
}

struct Shared(Entity<Notes>);
impl Global for Shared {}

pub fn init(cx: &mut App) {
    let notes = cx.new(|cx| {
        let follow = follow(cx, |this: &mut Notes, batch, cx| {
            if batch.has(Change::Voice) || batch.has(Change::Call) {
                this.look(cx);
            }
            if batch.has(Change::Settings) && !is_on(cx) {
                this.stop_all(cx);
            }
        });
        Notes {
            store: Store::new(cx.shared().data_dir.join("notes")),
            going: Vec::new(),
            listening: None,
            tongues: HashMap::new(),
            writing: 0,
            told: None,
            _follow: follow,
        }
    });
    cx.set_global(Shared(notes));
}

/// Absent in most tests.
pub fn shared(cx: &App) -> Option<Entity<Notes>> {
    cx.try_global::<Shared>().map(|s| s.0.clone())
}

pub fn is_on(cx: &App) -> bool {
    shared(cx).is_some() && cx.core().read(|s| s.settings.features.take_notes)
}

/// Whether what someone says there is being noted, by itself or with everybody.
pub fn is_noted(channel: Key, user: Snowflake, cx: &App) -> bool {
    let notes = shared(cx).map(|notes| notes.read(cx).going.iter().any(|g| g.concerns(channel, user)));
    notes.unwrap_or_default()
}

/// The note of someone, or of everybody, that goes on in a channel: when it began, and its size.
pub fn going(channel: Key, whom: Option<Snowflake>, cx: &App) -> Option<(u64, u64)> {
    let notes = shared(cx)?;
    let notes = notes.read(cx);
    let found = notes.going.iter().find(|g| g.note.channel == channel && g.note.whom.as_ref().map(|w| w.0) == whom)?;
    Some((found.note.began, found.size))
}

/// How many notes go on in a channel, since when, and what they take on the disk.
pub fn summary(channel: Key, cx: &App) -> Option<(usize, u64, u64)> {
    let notes = shared(cx)?;
    let notes = notes.read(cx);
    let here: Vec<_> = notes.going.iter().filter(|g| g.note.channel == channel).collect();
    Some((here.len(), here.iter().map(|g| g.note.began).min()?, here.iter().map(|g| g.size).sum()))
}

/// Begins to note what someone says, or everybody, or stops.
pub fn toggle(channel: Key, whom: Option<Snowflake>, cx: &mut App) {
    let Some(notes) = shared(cx) else { return };
    match going(channel, whom, cx) {
        Some((began, _)) => notes.update(cx, |notes, cx| notes.stop(began, cx)),
        None => notes.update(cx, |notes, cx| notes.begin(channel, whom, cx)),
    }
}

/// Stops every note of a channel.
pub fn stop_in(channel: Key, cx: &mut App) {
    if let Some(notes) = shared(cx) {
        notes.update(cx, |notes, cx| {
            let here: Vec<_> = notes.going.iter().filter(|g| g.note.channel == channel).map(|g| g.note.began).collect();
            here.into_iter().for_each(|began| notes.stop(began, cx));
        });
    }
}

/// Tells the people of a channel that notes are taken, in its messages.
pub fn warn(channel: Key, cx: &mut App) {
    let content = cx.t(t::WARNING).to_string();
    let core = cx.core().clone();
    cx.spawn(async move |cx| {
        let sent = core.send(channel, Outgoing { content, literal: true, ..Outgoing::default() }).await;
        cx.update(|cx| {
            let said = sent.map_or_else(|failure| crate::chat::failure(&failure, cx.lang()), |_| cx.t(t::WARNED));
            overlay::toast(said, cx);
        });
    })
    .detach();
}

/// Who is in a channel, as the server shows them.
fn present(state: &State, channel: Key) -> BTreeSet<Snowflake> {
    calls::names_of(state, channel).into_iter().collect()
}

fn name(state: &State, channel: Key, user: Snowflake) -> String {
    let place = state.guild_of(channel).unwrap_or(channel);
    state.user(place.with(user)).map_or_else(|| user.to_string(), |u| state.display_name(place, u).to_owned())
}

impl Going {
    fn concerns(&self, channel: Key, user: Snowflake) -> bool {
        self.note.channel == channel && self.note.whom.as_ref().is_none_or(|(whom, _)| *whom == user)
    }
}

impl Notes {
    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Those that go on, as they are now.
    pub fn current(&self) -> impl Iterator<Item = &Note> {
        self.going.iter().map(|g| &g.note)
    }

    fn begin(&mut self, channel: Key, whom: Option<Snowflake>, cx: &mut Context<Self>) {
        let now = clock::now_ms();
        let Some((place, whom, there)) = cx.core().read(|s| {
            let call = s.call.as_ref().filter(|call| call.channel == channel)?;
            let guild = call.guild.and_then(|g| s.guild(g)).map(|g| g.info.name.clone());
            let place = [Some(s.channel_name(channel)), guild].into_iter().flatten().collect::<Vec<_>>().join(" / ");
            Some((place, whom.map(|user| (user, name(s, channel, user))), present(s, channel)))
        }) else {
            return overlay::toast(cx.t(t::NOT_THERE), cx);
        };
        // Two cannot have the same name.
        let began = self.going.iter().map(|g| g.note.began + 1).chain([now]).max().unwrap_or(now);
        let names = cx.core().read(|s| there.iter().map(|user| name(s, channel, *user)).collect());
        let names = if whom.is_none() { names } else { Vec::new() };
        let note = Note { began, channel, place, whom, there: names, ended: None, lines: Vec::new() };
        let reminder = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(REMINDER).await;
                if this.update(cx, |this, cx| this.remind(began, cx)).is_err() {
                    return;
                }
            }
        });
        self.going.push(Going { note, there, size: 0, saving: false, _reminder: reminder });
        self.told = None;
        self.listen(cx);
        self.save(began, cx);
        overlay::toast_with(cx.t(t::BEGUN), cx.t(t::WARN), cx, move |_, cx| warn(channel, cx));
        // Those who are noted have a sign, wherever they are shown.
        cx.refresh_windows();
        cx.notify();
    }

    fn stop(&mut self, began: u64, cx: &mut Context<Self>) {
        let Some(at) = self.going.iter().position(|g| g.note.began == began) else { return };
        let mut going = self.going.remove(at);
        going.note.ended = Some(clock::now_ms());
        self.listen(cx);
        if let Err(e) = self.store.save(&going.note) {
            tracing::warn!("a note cannot be kept: {e}");
            overlay::toast(cx.t(t::NOT_SAVED), cx);
        } else {
            overlay::toast_with(cx.t(t::STOPPED), cx.t(t::OPEN), cx, move |window, cx| open(Some(began), window, cx));
        }
        cx.refresh_windows();
        cx.notify();
    }

    fn stop_all(&mut self, cx: &mut Context<Self>) {
        let all: Vec<_> = self.going.iter().map(|g| g.note.began).collect();
        all.into_iter().for_each(|began| self.stop(began, cx));
    }

    /// Asks for what the people concerned say, and for nothing when nobody is.
    fn listen(&mut self, cx: &mut Context<Self>) {
        let people = self.going.iter().map(|g| g.note.whom.as_ref().map(|(user, _)| *user)).collect::<Vec<_>>();
        let wanted = match people.iter().copied().collect::<Option<BTreeSet<_>>>() {
            Some(people) if people.is_empty() => Wanted::Nobody,
            Some(people) => Wanted::Some(people),
            None => Wanted::Everybody,
        };
        let over = wanted == Wanted::Nobody;
        let mut said = cx.core().write_down(wanted);
        // As they are now: what was being said when one stops still goes in it.
        let concerned = |g: &Going| {
            let note = &g.note;
            Concerned { began: note.began, channel: note.channel, whom: note.whom.as_ref().map(|(user, _)| *user) }
        };
        let notes: Vec<_> = self.going.iter().map(concerned).collect();
        let listening = cx.spawn(async move |this, cx| {
            while let Some(said) = said.recv().await {
                if this.update(cx, |this, cx| this.heard(said, &notes, cx)).is_err() {
                    return;
                }
            }
        });
        // What was being said goes on being read by the former one.
        if let Some(former) = self.listening.take() {
            former.detach();
        }
        self.listening = (!over).then_some(listening);
    }

    /// A sentence, to be written for every note about that person.
    fn heard(&mut self, said: Said, going: &[Concerned], cx: &mut Context<Self>) {
        let (Some(first), Some(speech)) = (going.first(), speech::shared(cx)) else { return };
        let (who, at, channel) = (Snowflake(said.person), said.from, first.channel);
        let notes: Vec<_> = going.iter().filter(|n| n.whom.is_none_or(|whom| whom == who)).map(|n| n.began).collect();
        let (called, names) = cx.core().read(|s| {
            let names = present(s, channel).into_iter().map(|user| name(s, channel, user)).collect();
            (name(s, channel, who), names)
        });
        let likely = self.tongues.get(&who).copied().into_iter().chain(speech::usual(cx)).collect();
        let ask = Ask { sound: said.sound.into(), language: None, likely, names, automatic: false };
        self.writing += 1;
        let speech = speech.downgrade();
        cx.spawn(async move |this, cx| {
            let result = speech::hear(&speech, ask, true, cx).await;
            let _ = this.update(cx, |this, cx| {
                this.writing -= 1;
                match result {
                    Ok(heard) => {
                        this.told = None;
                        this.tongues.insert(who, heard.language);
                        let what = What::Said { text: heard.text, language: heard.language.code().into() };
                        this.add(&notes, Line { at, who, name: called, what }, cx);
                    }
                    // A cough, a keyboard.
                    Err(Trouble::Speech(Failure::Silence)) => {}
                    Err(trouble) if this.told.as_ref() != Some(&trouble) => {
                        overlay::toast(speech::why(&trouble, cx), cx);
                        this.told = Some(trouble);
                    }
                    Err(_) => {}
                }
            });
        })
        .detach();
    }

    /// Writes a line in these notes, those that were stopped meanwhile included.
    fn add(&mut self, notes: &[u64], line: Line, cx: &mut Context<Self>) {
        for began in notes {
            match self.going.iter_mut().find(|g| g.note.began == *began) {
                Some(going) => {
                    going.note.add(line.clone());
                    self.save(*began, cx);
                }
                None => {
                    let known = self.store.all().into_iter().find(|note| note.began == *began);
                    if let Some(mut note) = known {
                        note.add(line.clone());
                        if let Err(e) = self.store.save(&note) {
                            tracing::warn!("a note cannot be kept: {e}");
                        }
                    }
                }
            }
        }
        cx.notify();
    }

    /// Soon: several lines often come together.
    fn save(&mut self, began: u64, cx: &mut Context<Self>) {
        let Some(going) = self.going.iter_mut().find(|g| g.note.began == began && !g.saving) else { return };
        going.saving = true;
        // On its own: once it is writing, another line may ask for the next time.
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVING).await;
            let note = this.update(cx, |this, _| {
                let going = this.going.iter_mut().find(|g| g.note.began == began)?;
                going.saving = false;
                Some((this.store.clone(), going.note.clone()))
            });
            let Ok(Some((store, note))) = note else { return };
            let saved = cx.background_spawn(async move { store.save(&note) }).await;
            let _ = this.update(cx, |this, cx| match saved {
                Ok(size) => {
                    if let Some(going) = this.going.iter_mut().find(|g| g.note.began == began) {
                        going.size = size;
                        cx.notify();
                    }
                }
                Err(e) => {
                    tracing::warn!("a note cannot be kept: {e}");
                    overlay::toast(cx.t(t::NOT_SAVED), cx);
                }
            });
        })
        .detach();
    }

    /// Who came and who left, and the end of the call.
    fn look(&mut self, cx: &mut Context<Self>) {
        if self.going.is_empty() {
            return;
        }
        let call = cx.core().read(|s| s.call.as_ref().map(|call| call.channel));
        let over: Vec<_> = self.going.iter().filter(|g| Some(g.note.channel) != call).map(|g| g.note.began).collect();
        over.into_iter().for_each(|began| self.stop(began, cx));
        let Some(channel) = call else { return };
        let (now, there) = (clock::now_ms(), cx.core().read(|s| present(s, channel)));
        let mut lines = Vec::new();
        for going in &mut self.going {
            let former = std::mem::replace(&mut going.there, there.clone());
            let changed = former.symmetric_difference(&there).filter(|user| going.concerns(channel, **user));
            lines.extend(changed.map(|user| (going.note.began, *user, !former.contains(user))));
        }
        for (began, who, joined) in lines {
            let name = cx.core().read(|s| name(s, channel, who));
            let what = if joined { What::Joined } else { What::Left };
            self.add(&[began], Line { at: now, who, name, what }, cx);
        }
    }

    fn remind(&mut self, began: u64, cx: &mut Context<Self>) {
        let Some(going) = self.going.iter().find(|g| g.note.began == began) else { return };
        let lang = cx.lang();
        let lasted = Duration::from_millis(clock::now_ms().saturating_sub(began));
        let (title, size) = (going.note.title(), format::bytes(lang, going.size));
        let text = t::goes_on(lang, &title, lasted.as_secs() / 60, size);
        background::notify::plain(format!("note-{began}"), cx.t(t::STILL).into(), text.clone(), cx);
        let notes = cx.weak_entity();
        overlay::toast_with(text, cx.t(t::STOP), cx, move |_, cx| {
            let _ = notes.update(cx, |notes, cx| notes.stop(began, cx));
        });
    }
}
