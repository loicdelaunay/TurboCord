//! Every note, as the exchange that it was. Several can be read together: what each person said goes back to its
//! place in the discussion.

use super::{
    Notes, shared,
    store::{Line, Note, What, together, written},
};
use crate::{
    format,
    i18n::{Translate, invites, languages, notes as t, translate as tr},
    images,
    overlay::{self, Confirm},
    shared::{AppExt, copy},
    shell::with_shell,
    translate,
};
use gpui_kit::{prelude::*, *};
use std::collections::{BTreeSet, HashMap};
use turbocord_core::{Key, Snowflake};
use turbocord_speech::Language;
use turbocord_ui::{
    UiExt,
    avatar::Avatar,
    controls::{Emphasis, button},
    icons::{Glyph, icon},
    media::Source,
    overlay::MenuEntry,
    page::{EmptyState, NavEntry, SettingsPage},
    theme::{ColorRole, Type, TypeExt, color},
};

/// Opens the page of the notes, on one of them or on the last one.
pub fn open(note: Option<u64>, window: &mut Window, cx: &mut App) {
    if shared(cx).is_none() {
        return;
    }
    let view = cx.new(|cx| Page::new(note, cx));
    with_shell(window, cx, |shell, window, cx| shell.open_page(view, window, cx));
}

struct Page {
    /// The last one first.
    all: Vec<Note>,
    chosen: Option<u64>,
    /// Those that are read with it.
    others: BTreeSet<u64>,
    /// By text, in the language of the user.
    translated: HashMap<String, SharedString>,
    translating: Option<Task<()>>,
    scroll: ScrollHandle,
    /// In a narrow window: the exchange, or the list.
    reading: bool,
    focus: FocusHandle,
    _notes: Option<Subscription>,
}

impl Page {
    fn new(note: Option<u64>, cx: &mut Context<Self>) -> Self {
        let notes = shared(cx);
        let follow = notes.as_ref().map(|notes| cx.observe(notes, |this, notes, cx| this.refresh(&notes, cx)));
        let mut this = Self {
            all: Vec::new(),
            chosen: note,
            others: BTreeSet::new(),
            translated: HashMap::new(),
            translating: None,
            scroll: ScrollHandle::new(),
            reading: note.is_some(),
            focus: cx.focus_handle(),
            _notes: follow,
        };
        if let Some(notes) = notes {
            this.refresh(&notes, cx);
        }
        this
    }

    fn refresh(&mut self, notes: &Entity<Notes>, cx: &mut Context<Self>) {
        let notes = notes.read(cx);
        // What goes on is more recent than what the disk has of it.
        let mut all: Vec<_> = notes.current().cloned().collect();
        let going: BTreeSet<_> = all.iter().map(|note| note.began).collect();
        all.extend(notes.store().all().into_iter().filter(|note| !going.contains(&note.began)));
        all.sort_by_key(|note| std::cmp::Reverse(note.began));
        self.all = all;
        let there = |began: &u64| self.all.iter().any(|note| note.began == *began);
        self.chosen = self.chosen.filter(there).or(self.all.first().map(|note| note.began));
        self.others = self.others.iter().copied().filter(there).collect();
        cx.notify();
    }

    fn shown(&self) -> Vec<&Note> {
        let wanted = |note: &&Note| Some(note.began) == self.chosen || self.others.contains(&note.began);
        let mut notes: Vec<_> = self.all.iter().filter(wanted).collect();
        notes.sort_by_key(|note| note.began);
        notes
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(began) = self.chosen else { return };
        let question =
            Confirm { title: cx.t(t::DELETE_TITLE), text: cx.t(t::DELETE_TEXT), action: cx.t(t::DELETE), danger: true };
        let this = cx.weak_entity();
        overlay::confirm(question, window, cx, move |_, cx| {
            let Some(notes) = shared(cx) else { return };
            notes.update(cx, |notes, cx| {
                // One that goes on stops first: it would come back.
                if notes.current().any(|note| note.began == began) {
                    notes.stop(began, cx);
                }
                if let Err(e) = notes.store().delete(began) {
                    tracing::warn!("a note cannot be deleted: {e}");
                    overlay::toast(cx.t(t::NOT_SAVED), cx);
                }
            });
            let _ = this.update(cx, |this, cx| this.refresh(&notes, cx));
        });
    }

    fn export(&self, cx: &mut Context<Self>) {
        let notes = self.shown();
        let Some(first) = notes.first() else { return };
        let text = written(&notes, cx.lang());
        let clean = |c: char| if c.is_alphanumeric() || " -_".contains(c) { c } else { '-' };
        let day = format::local(first.began).date();
        let name = format!("{} {day}.md", first.title().chars().map(clean).collect::<String>());
        let folder = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_default();
        let chosen = cx.prompt_for_new_path(&folder, Some(&name));
        cx.spawn(async move |_, cx| {
            let path = match chosen.await {
                Ok(Ok(Some(path))) => path,
                // Without a file chooser.
                Ok(Err(_)) => folder.join(&name),
                _ => return,
            };
            let saved = cx.background_spawn(async move { std::fs::write(&path, text).map(|()| path) }).await;
            cx.update(|cx| {
                let said = match saved {
                    Ok(path) => t::exported(cx.lang(), path.display()).into(),
                    Err(e) => {
                        tracing::warn!("a note was not written: {e}");
                        cx.t(t::NOT_SAVED)
                    }
                };
                overlay::toast(said, cx);
            });
        })
        .detach();
    }

    /// What was said in another language than ours, one sentence after the other.
    fn translate(&mut self, cx: &mut Context<Self>) {
        let wanted = |line: Line| match line.what {
            What::Said { text, language } => Some((text, language)),
            _ => None,
        };
        let lines: Vec<_> = together(self.shown()).into_iter().filter_map(wanted).collect();
        let foreign: Vec<_> = lines
            .into_iter()
            .filter(|(text, language)| !self.translated.contains_key(text) && translate::is_foreign(language, cx))
            .collect();
        self.translating = Some(cx.spawn(async move |this, cx| {
            for (text, language) in foreign {
                let Some(answer) = cx.update(|cx| translate::spoken(text.clone(), &language, false, cx)) else { break };
                let answer = answer.await;
                let goes_on = this.update(cx, |this, cx| match answer {
                    Ok(translated) => {
                        this.translated.insert(text, translated.into());
                        cx.notify();
                        true
                    }
                    Err(failure) => {
                        overlay::toast(translate::reason(&failure, cx), cx);
                        false
                    }
                });
                if !goes_on.unwrap_or(false) {
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.translating = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// The note chosen, those read with it, and what one can do with them.
    fn head(&self, notes: &[&Note], cx: &Context<Self>) -> Div {
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        let quiet = color(ColorRole::ON_SURFACE_VARIANT);
        let about = notes.iter().map(|note| {
            let (began, lasted) = (format::local(note.began), (note.end() - note.began) / 1000);
            let when = format::message_time(lang, &began, format::now().date());
            let going = shared(cx).is_some_and(|n| n.read(cx).current().any(|known| known.began == note.began));
            let state = if going { cx.t(t::GOING).to_string() } else { format::duration(lasted) };
            let there = (!note.there.is_empty()).then(|| t::there(lang, note.there.join(", ")));
            let words = [Some(note.title()), Some(when), Some(state), there];
            div().child(words.into_iter().flatten().collect::<Vec<_>>().join(" · "))
        });
        let chosen = self.chosen;
        let others: Vec<_> =
            self.all.iter().filter(|n| Some(n.began) != chosen).map(|n| (n.began, n.title())).collect();
        let (this, read) = (cx.weak_entity(), self.others.clone());
        let group = button("group", cx.t(t::READ_WITH), Emphasis::Tonal, cx).disabled(others.is_empty()).on_click(
            move |e, window, cx| {
                let (this, others, read) = (this.clone(), others.clone(), read.clone());
                overlay::menu(e.position(), window, cx, move |_, cx| {
                    let lang = cx.lang();
                    let entry = |(began, title): &(u64, String)| {
                        let (this, began) = (this.clone(), *began);
                        let when = format::message_time(lang, &format::local(began), format::now().date());
                        MenuEntry::new(format!("{title} · {when}"), move |_, cx| {
                            let _ = this.update(cx, |this, cx| {
                                if !this.others.remove(&began) {
                                    this.others.insert(began);
                                }
                                cx.notify();
                            });
                        })
                        .checked(read.contains(&began))
                    };
                    others.iter().map(entry).collect()
                });
            },
        );
        let text = written(notes, lang);
        let foreign = together(notes.iter().copied()).into_iter().any(|line| match &line.what {
            What::Said { text, language } => !self.translated.contains_key(text) && translate::is_foreign(language, cx),
            _ => false,
        });
        let translate = foreign.then(|| {
            let label = if self.translating.is_some() { tr::TRANSLATING } else { tr::TRANSLATE };
            button("translate", cx.t(label), Emphasis::Tonal, cx)
                .disabled(self.translating.is_some())
                .on_click(cx.listener(|this, _, _, cx| this.translate(cx)))
        });
        let actions = div()
            .flex()
            .flex_wrap()
            .gap(px(m.gap))
            .child(group)
            .children(translate)
            .child(
                button("copy", cx.t(invites::COPY), Emphasis::Tonal, cx)
                    .on_click(move |_, _, cx| copy(text.clone(), cx)),
            )
            .child(
                button("export", cx.t(t::EXPORT), Emphasis::Tonal, cx)
                    .on_click(cx.listener(|this, _, _, cx| this.export(cx))),
            )
            .child(
                button("delete", cx.t(t::DELETE), Emphasis::Text, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.delete(window, cx))),
            );
        let about = div().type_scale(Type::Small).text_color(quiet).children(about.collect::<Vec<_>>());
        div().flex().flex_col().gap(px(m.gap)).child(about).child(actions)
    }

    /// Everything that someone says in a row is a paragraph, with when it began.
    fn exchange(&self, notes: &[&Note], cx: &App) -> Div {
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        let quiet = color(ColorRole::ON_SURFACE_VARIANT);
        let channel = notes.first().map(|note| note.channel);
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut lines = together(notes.iter().copied()).into_iter().peekable();
        let mut number = 0usize;
        while let Some(line) = lines.next() {
            number += 1;
            let time = format::clock(lang, &format::local(line.at));
            let What::Said { text, language } = line.what else {
                let (glyph, words) = match line.what {
                    What::Joined => (Glyph::ArrowForward, t::joined(lang, &line.name)),
                    _ => (Glyph::Logout, t::left(lang, &line.name)),
                };
                let words = div().child(format!("{words} · {time}"));
                let row = div().flex().items_center().gap(px(m.gap)).type_scale(Type::Small).text_color(quiet);
                rows.push(row.child(icon(glyph, px(14.0))).child(words).into_any_element());
                continue;
            };
            let mut said = vec![(text, language)];
            while let Some(Line { what: What::Said { text, language }, .. }) =
                lines.next_if(|next| next.who == line.who && matches!(next.what, What::Said { .. }))
            {
                said.push((text, language));
            }
            let foreign = said.iter().find(|(_, language)| translate::is_foreign(language, cx));
            let foreign = foreign.and_then(|(_, code)| Language::from_code(code));
            let text = said.iter().map(|(text, _)| text.as_str()).collect::<Vec<_>>().join(" ");
            let translated = said.iter().any(|(text, _)| self.translated.contains_key(text)).then(|| {
                let ours = |(text, _): &(String, String)| {
                    self.translated.get(text).map_or_else(|| text.clone(), ToString::to_string)
                };
                let words = said.iter().map(ours).collect::<Vec<_>>().join(" ");
                div().text_color(quiet).child(words)
            });
            let head = div()
                .flex()
                .items_baseline()
                .gap(px(m.gap))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(line.name.clone()))
                .child(div().type_scale(Type::Small).text_color(quiet).child(time))
                .children(
                    foreign.map(|l| div().type_scale(Type::Small).text_color(quiet).child(languages::spoken(lang, l))),
                );
            let avatar = Avatar::new(("speaker", number), line.name.clone(), 32.0);
            let avatar = avatar.image(channel.and_then(|channel| picture(channel, line.who, cx)));
            let words =
                div().flex().flex_col().flex_1().min_w_0().child(head).child(div().child(text)).children(translated);
            rows.push(div().flex().gap(px(m.gap * 1.5)).child(avatar).child(words).into_any_element());
        }
        let nothing = rows.is_empty().then(|| div().text_color(quiet).child(cx.t(t::NOTHING_SAID)));
        div().flex().flex_col().gap(px(m.gap * 1.5)).type_scale(Type::Body).children(nothing).children(rows)
    }
}

fn picture(channel: Key, user: Snowflake, cx: &App) -> Option<Source> {
    cx.core().read(|s| {
        let guild = s.guild_of(channel).map(|g| g.id);
        images::member_avatar(s.instance(channel.instance)?, guild, s.user(channel.with(user))?, 32.0)
    })
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (this, lang) = (cx.weak_entity(), cx.lang());
        let select = move |key: &SharedString, _: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                this.chosen = key.parse().ok();
                this.others.clear();
                this.reading = true;
                cx.notify();
            });
        };
        let chosen = self.chosen.map(|began| began.to_string()).unwrap_or_default();
        let mut view = SettingsPage::new("notes", cx.t(t::TITLE), chosen, &self.scroll, select, |window, cx| {
            with_shell(window, cx, |shell, window, cx| shell.close_page(window, cx));
        });
        let today = format::now().date();
        let entry = |note: &Note| {
            let when = format::message_time(lang, &format::local(note.began), today);
            let glyph = if note.whom.is_some() { Glyph::Person } else { Glyph::Voice };
            let about = note.whom.as_ref().map_or_else(|| note.place.split(" / ").next(), |(_, name)| Some(name));
            NavEntry::new(note.began.to_string(), format!("{} · {when}", about.unwrap_or_default()), glyph)
        };
        view = view.section(Some(cx.t(t::TITLE)), self.all.iter().map(entry).collect());
        if window.bounds().size.width < px(700.0) {
            view = view.narrow(
                self.reading,
                cx.listener(|this, _, _, cx| {
                    this.reading = false;
                    cx.notify();
                }),
            );
        }
        let notes = self.shown();
        let content = if notes.is_empty() {
            div().child(EmptyState::new(Glyph::Note, cx.t(t::NONE)).detail(cx.t(t::NONE_DETAIL)))
        } else {
            let gap = px(cx.ui().metrics().padding);
            div().flex().flex_col().gap(gap).child(self.head(&notes, cx)).child(self.exchange(&notes, cx))
        };
        div().size_full().track_focus(&self.focus).child(view.child(content))
    }
}
