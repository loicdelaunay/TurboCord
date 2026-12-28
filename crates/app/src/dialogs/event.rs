//! Creating an event, or changing it.

use crate::{
    errors, format,
    i18n::{Lang, Translate, common, events as t},
    manage::{
        choose::{self, Choice, Look},
        guild::is_official,
        pictures::{self, Picture},
        widgets::{PictureField, select},
    },
    overlay,
    shared::AppExt,
};
use chrono::{DateTime, Days, Local, NaiveDate, NaiveTime, TimeZone, Timelike};
use gpui_kit::{
    base::input::{InputEvent, InputState, TextareaState},
    prelude::*,
    *,
};
use turbocord_core::{Key, Snowflake, client::ScheduledEventEdit, clock};
use turbocord_model::ScheduledEvent;
use turbocord_ui::{
    Label, UiExt,
    controls::{Emphasis, button, segmented, text_area, text_field},
    icons::Glyph,
    overlay::{dialog, dialog_body},
    theme::{ColorRole, Type, TypeExt, color},
};

const VOICE: u8 = 2;
const SOMEWHERE: u8 = 3;

/// Everything here is in the time of this computer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Moment {
    day: NaiveDate,
    time: NaiveTime,
}

impl Moment {
    fn of(time: DateTime<Local>) -> Self {
        Self { day: time.date_naive(), time: time.time().with_second(0).unwrap_or_default() }
    }

    /// In Unix milliseconds. An hour that does not exist, when the clocks
    /// change, becomes the next one.
    fn ms(self) -> u64 {
        let naive = self.day.and_time(self.time);
        let found = Local.from_local_datetime(&naive).earliest();
        let found = found.or_else(|| Local.from_local_datetime(&(naive + chrono::Duration::hours(1))).earliest());
        found.map_or(0, |t| u64::try_from(t.timestamp_millis()).unwrap_or(0))
    }

    fn later(self, hours: i64) -> Self {
        let naive = self.day.and_time(self.time) + chrono::Duration::hours(hours);
        Self { day: naive.date(), time: naive.time() }
    }
}

/// The next half hour that leaves some time to people.
fn next_slot(now: DateTime<Local>) -> Moment {
    let now = Moment::of(now);
    let half = if now.time.minute() < 30 { 30 } else { 60 };
    let naive = now.day.and_time(now.time) + chrono::Duration::minutes(i64::from(half - now.time.minute()));
    Moment { day: naive.date(), time: naive.time() }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Start,
    Finish,
}

struct Editor {
    guild: Key,
    known: Option<ScheduledEvent>,
    name: Entity<InputState>,
    location: Entity<InputState>,
    description: Entity<TextareaState>,
    kind: u8,
    channel: Option<Snowflake>,
    start: Moment,
    end: Moment,
    cover: Option<Option<Picture>>,
    error: Option<SharedString>,
    busy: bool,
    _typed: Vec<Subscription>,
}

pub fn open(guild: Key, known: Option<ScheduledEvent>, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| {
        let event = known.clone().unwrap_or_default();
        let place = event.entity_metadata.as_ref().and_then(|m| m["location"].as_str()).unwrap_or_default().to_owned();
        let name = cx.new(|cx| InputState::new(window, cx).default_value(event.name.clone()));
        let location = cx.new(|cx| InputState::new(window, cx).default_value(place));
        let description = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 6));
        description.update(cx, |d, cx| d.set_value(event.description.clone().unwrap_or_default(), window, cx));
        let moment = |text: &str| clock::parse_iso(text).map(|ms| Moment::of(format::local(ms)));
        let start = moment(&event.scheduled_start_time).unwrap_or_else(|| next_slot(format::now()));
        let end = event.scheduled_end_time.as_deref().and_then(moment).unwrap_or_else(|| start.later(1));
        let typed = vec![
            cx.subscribe(&name, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.subscribe(&location, |_, _, _: &InputEvent, cx| cx.notify()),
        ];
        Editor {
            guild,
            kind: if event.entity_type == 0 { SOMEWHERE } else { event.entity_type },
            channel: event.channel_id,
            known,
            name,
            location,
            description,
            start,
            end,
            cover: None,
            error: None,
            busy: false,
            _typed: typed,
        }
    });
    overlay::dialog(view.clone(), window, cx);
    overlay::focus_field(&view.read(cx).name, window);
}

impl Editor {
    fn is_ready(&self, cx: &App) -> bool {
        let place = match self.kind {
            SOMEWHERE => !self.location.read(cx).value().trim().is_empty(),
            _ => self.channel.is_some(),
        };
        !self.busy && place && !self.name.read(cx).value().trim().is_empty()
    }

    /// An event under way keeps its start.
    fn started(&self) -> bool {
        self.known.as_ref().is_some_and(|e| e.status == 2)
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_ready(cx) {
            return;
        }
        let (start, end) = (self.start.ms(), self.end.ms());
        let was = self.known.as_ref().and_then(|e| clock::parse_iso(&e.scheduled_start_time));
        // Unchanged, it may be only minutes away or already past.
        let moved = was.is_none_or(|was| was / 60_000 != start / 60_000);
        let wrong = if moved && start <= clock::now_ms() {
            Some(t::PAST)
        } else if self.kind == SOMEWHERE && end <= start {
            Some(t::BACKWARDS)
        } else {
            None
        };
        if let Some(wrong) = wrong {
            self.error = Some(cx.t(wrong));
            return cx.notify();
        }
        let somewhere = self.kind == SOMEWHERE;
        let description = self.description.read(cx).value().trim().to_owned();
        let edit = ScheduledEventEdit {
            name: Some(self.name.read(cx).value().trim().to_owned()),
            description: Some(Some(description).filter(|d| !d.is_empty())),
            scheduled_start_time: moved.then(|| clock::to_iso(start)),
            scheduled_end_time: somewhere.then(|| Some(clock::to_iso(end))),
            entity_type: Some(self.kind),
            channel_id: Some(self.channel.filter(|_| !somewhere)),
            location: somewhere.then(|| self.location.read(cx).value().trim().to_owned()),
            image: match &self.cover {
                Some(Some(picture)) => picture.data().map(Some),
                Some(None) => Some(None),
                None => None,
            },
            status: None,
        };
        let (core, guild, id) = (cx.core().clone(), self.guild, self.known.as_ref().map(|e| e.id));
        self.busy = true;
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = match id {
                Some(id) => core.edit_scheduled_event(guild, id, edit).await,
                None => core.create_scheduled_event(guild, edit).await,
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(_) => window.defer(cx, |window, cx| _ = overlay::close(window, cx)),
                    Err(e) => this.error = Some(errors::describe(&e, cx.lang())),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn moment(&mut self, end: End) -> &mut Moment {
        match end {
            End::Start => &mut self.start,
            End::Finish => &mut self.end,
        }
    }

    /// Moving the start takes the end along.
    fn set(&mut self, end: End, new: Moment, cx: &mut Context<Self>) {
        let length = self.end.ms().saturating_sub(self.start.ms());
        *self.moment(end) = new;
        if end == End::Start {
            self.end = Moment::of(format::local(self.start.ms() + length.max(60_000)));
        }
        self.error = None;
        cx.notify();
    }

    fn choose_day(&mut self, end: End, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        const DAYS: u64 = 366;
        let this = cx.weak_entity();
        let first = format::now().date_naive();
        let list = move |cx: &App| {
            let lang = cx.lang();
            let days = (0..DAYS).filter_map(|n| Some((n, first.checked_add_days(Days::new(n))?)));
            days.map(|(n, day)| Choice::new(n, day_name(lang, day), Look::Plain)).collect()
        };
        choose::open(at, list, window, cx, move |n, _, cx| {
            let _ = this.update(cx, |this, cx| {
                if let Some(day) = first.checked_add_days(Days::new(n)) {
                    let time = this.moment(end).time;
                    this.set(end, Moment { day, time }, cx);
                }
            });
        });
    }

    fn choose_time(&mut self, end: End, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        const STEP: u32 = 15;
        let this = cx.weak_entity();
        let time = |n: u64| NaiveTime::from_num_seconds_from_midnight_opt(n as u32 * STEP * 60, 0);
        let list = move |cx: &App| {
            let lang = cx.lang();
            let all = (0..u64::from(24 * 60 / STEP)).filter_map(|n| Some((n, time(n)?)));
            all.map(|(n, time)| Choice::new(n, time_name(lang, time), Look::Plain)).collect()
        };
        choose::open(at, list, window, cx, move |n, _, cx| {
            let _ = this.update(cx, |this, cx| {
                if let Some(time) = time(n) {
                    let day = this.moment(end).day;
                    this.set(end, Moment { day, time }, cx);
                }
            });
        });
    }

    fn when(&self, end: End, cx: &mut Context<Self>) -> Div {
        let lang = cx.lang();
        let (label, moment, ids) = match end {
            End::Start => (t::STARTS, self.start, ["start-day", "start-time"]),
            End::Finish => (t::ENDS, self.end, ["end-day", "end-time"]),
        };
        let locked = end == End::Start && self.started();
        let day = Choice::new(0, day_name(lang, moment.day), Look::Glyph(Glyph::Event));
        let time = Choice::new(0, time_name(lang, moment.time), Look::Glyph(Glyph::Schedule));
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .when(locked, |d| d.opacity(0.5))
            .child(div().type_scale(Type::Label).child(cx.t(label)))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(div().flex_1().min_w_0().child(select(ids[0], &day, cx).when(!locked, |d| {
                        d.on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                            this.choose_day(end, e.position(), window, cx);
                        }))
                    })))
                    .child(div().w(px(150.0)).child(select(ids[1], &time, cx).when(!locked, |d| {
                        d.on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                            this.choose_time(end, e.position(), window, cx);
                        }))
                    }))),
            )
    }

    fn pick(&mut self, files: Option<Vec<std::path::PathBuf>>, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let done = move |picture: Picture, _: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                this.cover = Some(Some(picture));
                cx.notify();
            });
        };
        match files {
            Some(files) => pictures::read(files.into_iter().take(1).collect(), pictures::EVENT, window, cx, done),
            None => pictures::pick(pictures::EVENT, false, window, cx, done),
        }
    }

    fn place(&self, cx: &mut Context<Self>) -> Div {
        let guild = self.guild;
        // Only Discord has voice channels to hold one.
        let choice = is_official(guild, cx).then(|| {
            let this = cx.weak_entity();
            segmented(
                "where",
                cx.t(t::WHERE),
                [("voice".into(), cx.t(t::VOICE)), ("else".into(), cx.t(t::SOMEWHERE))],
                if self.kind == SOMEWHERE { "else" } else { "voice" },
                move |value: &SharedString, _: &mut Window, cx: &mut App| {
                    let kind = if value.as_ref() == "else" { SOMEWHERE } else { VOICE };
                    let _ = this.update(cx, |this, cx| {
                        this.kind = kind;
                        cx.notify();
                    });
                },
                cx,
            )
        });
        let body = div().flex().flex_col().gap(px(8.0)).children(choice);
        if self.kind == SOMEWHERE {
            return body.child(text_field("location", &self.location, cx.t(t::LOCATION), cx).max_length(100));
        }
        let name = self.channel.map(|c| cx.core().read(|s| s.channel_name(guild.with(c)))).unwrap_or_default();
        let channel = Choice::new(0, name, Look::Glyph(Glyph::Voice));
        body.child(select("channel", &channel, cx).on_click(cx.listener(move |_, e: &ClickEvent, window, cx| {
            let this = cx.weak_entity();
            let list = move |cx: &App| choose::channels(guild, |k| k.is_voice(), cx);
            choose::open(e.position(), list, window, cx, move |id, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.channel = Some(Snowflake(id));
                    cx.notify();
                });
            });
        })))
    }
}

fn day_name(lang: Lang, day: NaiveDate) -> String {
    let noon = NaiveTime::from_hms_opt(12, 0, 0).unwrap_or_default();
    // "Monday, December 28, 2026 12:00 PM", without its hour.
    let full = Local.from_local_datetime(&day.and_time(noon)).earliest().map(|t| format::full(lang, &t));
    let full = full.unwrap_or_default();
    let clock = time_name(lang, noon);
    full.strip_suffix(&clock).unwrap_or(&full).trim_end().to_owned()
}

fn time_name(lang: Lang, time: NaiveTime) -> String {
    let today = format::now().date_naive();
    let known = Local.from_local_datetime(&today.and_time(time)).earliest();
    known.map_or_else(|| time.format("%H:%M").to_string(), |t| format::clock(lang, &t))
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let (width, height) = (300.0, 120.0);
        let source = match &self.cover {
            Some(new) => new.as_ref().map(|p| p.preview.clone()),
            None => self.known.as_ref().and_then(|event| {
                let guild = self.guild;
                cx.core().read(|s| {
                    s.instance(guild.instance)?.config.endpoints.cdn().event_image(event, 1024).map(Into::into)
                })
            }),
        };
        let has = source.is_some();
        let (this, dropped, cleared) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
        let cover = PictureField { source, letters: "".into(), width, height, radius: cx.ui().radius(16.0) }.render(
            "cover",
            cx.t(t::COVER),
            cx,
            move |_, window, cx| _ = this.update(cx, |this, cx| this.pick(None, window, cx)),
            move |files, window, cx| _ = dropped.update(cx, |this, cx| this.pick(Some(files), window, cx)),
            has.then(|| -> Box<dyn Fn(&ClickEvent, &mut Window, &mut App)> {
                Box::new(move |_, _, cx| {
                    let _ = cleared.update(cx, |this, cx| {
                        this.cover = Some(None);
                        cx.notify();
                    });
                })
            }),
        );
        let error =
            self.error.clone().map(|e| div().type_scale(Type::Small).text_color(color(ColorRole::ERROR)).child(e));
        let ready = self.is_ready(cx);
        let title = if self.known.is_some() { t::EDIT } else { t::CREATE };
        let action = if self.known.is_some() { common::SAVE } else { t::CREATE };
        let body = dialog_body()
            .gap(px(m.padding * 0.75))
            .child(text_field("name", &self.name, cx.t(t::TOPIC), cx).max_length(100))
            .child(self.place(cx))
            .child(self.when(End::Start, cx))
            .when(self.kind == SOMEWHERE, |d| d.child(self.when(End::Finish, cx)))
            .child(text_area("description", &self.description, cx.t(t::DESCRIPTION), cx).max_length(1000))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(div().type_scale(Type::Label).child(cx.t(t::COVER)))
                    .child(cover),
            )
            .children(error);
        dialog("event", cx.t(title), |window, cx| _ = overlay::close(window, cx))
            .max_width(560.0)
            .content(body)
            .action(
                button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(
                button("save", cx.t(action), Emphasis::Filled, cx)
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Moment, day_name, next_slot, time_name};
    use crate::i18n::Lang;
    use chrono::{Local, NaiveDate, NaiveTime, TimeZone};

    #[test]
    fn slots_are_on_the_half_hour() {
        let at = |h, m| Local.with_ymd_and_hms(2026, 12, 28, h, m, 0).unwrap();
        let slot = |h, m| {
            let s = next_slot(at(h, m));
            (s.day.to_string(), s.time.format("%H:%M").to_string())
        };
        assert_eq!(slot(14, 5), ("2026-12-28".into(), "14:30".into()));
        assert_eq!(slot(14, 30), ("2026-12-28".into(), "15:00".into()));
        assert_eq!(slot(23, 45), ("2026-12-29".into(), "00:00".into()));
        let start = Moment::of(at(23, 30));
        assert_eq!(start.later(1).ms() - start.ms(), 3_600_000);
        assert_eq!(start.later(1).day.to_string(), "2026-12-29");
    }

    #[test]
    fn days_and_hours_in_words() {
        let day = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
        assert_eq!(day_name(Lang::French, day), "lundi 28 décembre 2026");
        assert_eq!(day_name(Lang::English, day), "Monday, December 28, 2026");
        let time = NaiveTime::from_hms_opt(20, 15, 0).unwrap();
        assert_eq!((time_name(Lang::French, time), time_name(Lang::English, time)), ("20:15".into(), "8:15 PM".into()));
    }
}
