//! Requests and events as they pass, without their secrets.

use crate::{
    format,
    i18n::{Text, Translate, dev as t},
    shared::{AppExt, copy, sleep},
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use std::{collections::VecDeque, rc::Rc, sync::Arc, time::Duration};
use turbocord_core::{
    client::{Direction, Record},
    devtools::Entry,
};
use turbocord_ui::{
    UiExt,
    base::IconBtn,
    controls::{SearchBox, chip},
    devtools::{NetEntry, NetStatus, NetworkTable},
    icons::Glyph,
    theme::{ColorRole, Type, TypeExt, color},
};

/// Between two looks at what was recorded, while this is on screen.
const STEP: Duration = Duration::from_millis(400);
/// As many as the core remembers.
const MAX_ENTRIES: usize = 1000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    All,
    Rest,
    Gateway,
    Errors,
}

const KINDS: [(Kind, Text); 4] =
    [(Kind::All, t::ALL), (Kind::Rest, t::REST), (Kind::Gateway, t::GATEWAY), (Kind::Errors, t::ERRORS)];

pub struct Inspector {
    entries: VecDeque<Arc<Entry>>,
    /// The number of the next one to ask for.
    next: u64,
    shown: Rc<Vec<NetEntry>>,
    selected: Option<Arc<Entry>>,
    kind: Kind,
    limits: bool,
    paused: bool,
    filter: Option<Entity<InputState>>,
    scroll: UniformListScrollHandle,
    details: ScrollHandle,
    _typed: Option<Subscription>,
    _tick: Task<()>,
}

fn is_error(entry: &Entry) -> bool {
    matches!(entry.record, Record::Rest { status, .. } if status.is_none_or(|s| s >= 400))
}

fn matches_text(entry: &Entry, wanted: &str) -> bool {
    let text = match &entry.record {
        Record::Rest { method, path, .. } => format!("{method} {path}"),
        Record::Gateway { event, opcode, .. } => event.clone().unwrap_or_else(|| opcode_name(*opcode).to_owned()),
    };
    text.to_lowercase().contains(wanted)
}

const fn opcode_name(opcode: u8) -> &'static str {
    match opcode {
        0 => "Dispatch",
        1 => "Heartbeat",
        2 => "Identify",
        3 => "Presence update",
        4 => "Voice state update",
        6 => "Resume",
        7 => "Reconnect",
        8 => "Request members",
        9 => "Invalid session",
        10 => "Hello",
        11 => "Heartbeat ACK",
        14 | 37 => "Subscribe",
        _ => "Opcode",
    }
}

fn row(entry: &Entry, lang: crate::i18n::Lang) -> NetEntry {
    let time = |at: std::time::SystemTime| {
        let at = jiff::Timestamp::try_from(at).unwrap_or_default().to_zoned_datetime(jiff::tz::TimeZone::system());
        at.strftime("%H:%M:%S%.3f").to_string()
    };
    match &entry.record {
        Record::Rest { at, method, path, status, duration, received, sent, .. } => NetEntry {
            key: entry.number,
            time: time(*at).into(),
            kind: method.clone().into(),
            target: path.clone().into(),
            state: match status {
                Some(200..=399) => NetStatus::Ok,
                _ => NetStatus::Failed,
            },
            status: status.map_or_else(|| "–".into(), |s| s.to_string()).into(),
            duration: format!("{} ms", duration.as_millis()).into(),
            size: format::bytes(lang, (*received).max(*sent) as u64).into(),
        },
        Record::Gateway { at, direction, opcode, event, size, .. } => {
            let received = *direction == Direction::Received;
            NetEntry {
                key: entry.number,
                time: time(*at).into(),
                kind: format!("OP {opcode}").into(),
                target: event.clone().unwrap_or_else(|| opcode_name(*opcode).to_owned()).into(),
                state: if received { NetStatus::Received } else { NetStatus::Sent },
                status: if received { "↓" } else { "↑" }.into(),
                duration: SharedString::default(),
                size: format::bytes(lang, *size as u64).into(),
            }
        }
    }
}

impl Inspector {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let core = cx.core().clone();
        let tick = cx.spawn(async move |this, cx| {
            while this.update(cx, |this, cx| this.read(cx)).is_ok() {
                sleep(&core, STEP).await;
            }
        });
        Self {
            entries: VecDeque::new(),
            next: 0,
            shown: Rc::default(),
            selected: None,
            kind: Kind::All,
            limits: false,
            paused: false,
            filter: None,
            scroll: UniformListScrollHandle::new(),
            details: ScrollHandle::new(),
            _typed: None,
            _tick: tick,
        }
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        if self.limits {
            // Their countdown moves.
            cx.notify();
        }
        if self.paused {
            return;
        }
        let new = cx.core().devtools().since(self.next);
        let Some(last) = new.last() else { return };
        self.next = last.number + 1;
        self.entries.extend(new);
        let excess = self.entries.len().saturating_sub(MAX_ENTRIES);
        self.entries.drain(..excess);
        self.refresh(cx);
    }

    /// Newest first, so that what just happened is in sight.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let wanted = self.filter.as_ref().map(|f| f.read(cx).value().trim().to_lowercase()).unwrap_or_default();
        let lang = cx.lang();
        let kept = self.entries.iter().rev().filter(|e| {
            let kind = match self.kind {
                Kind::All => true,
                Kind::Rest => matches!(e.record, Record::Rest { .. }),
                Kind::Gateway => matches!(e.record, Record::Gateway { .. }),
                Kind::Errors => is_error(e),
            };
            kind && (wanted.is_empty() || matches_text(e, &wanted))
        });
        self.shown = Rc::new(kept.map(|e| row(e, lang)).collect());
        cx.notify();
    }

    fn bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let filter = match &self.filter {
            Some(filter) => filter.clone(),
            None => {
                let placeholder = cx.t(t::FILTER);
                let filter = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
                self._typed = Some(cx.subscribe(&filter, |this, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.refresh(cx);
                    }
                }));
                self.filter.insert(filter).clone()
            }
        };
        let this = cx.weak_entity();
        let kinds = KINDS.map(|(kind, label)| {
            let this = this.clone();
            chip(label.en, cx.t(label), self.kind == kind, move |_, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.kind = kind;
                    this.refresh(cx);
                });
            })
        });
        let limits = chip("limits", cx.t(t::LIMITS), self.limits, move |on, _, cx| {
            let on = *on;
            let _ = this.update(cx, |this, cx| {
                this.limits = on;
                cx.notify();
            });
        });
        let (glyph, label) = if self.paused { (Glyph::Play, t::RESUME) } else { (Glyph::Pause, t::PAUSE) };
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .px(px(10.0))
            .pb(px(6.0))
            .children(kinds)
            .child(limits)
            .child(div().flex_1().min_w(px(120.0)).child(SearchBox::new("filter", &filter)))
            .child(IconBtn::new("pause", glyph, cx.t(label)).selected(self.paused).on_click(cx.listener(
                |this, _, _, cx| {
                    this.paused = !this.paused;
                    this.read(cx);
                    cx.notify();
                },
            )))
            .child(IconBtn::new("clear", Glyph::Delete, cx.t(t::CLEAR)).on_click(cx.listener(|this, _, _, cx| {
                cx.core().devtools().clear();
                this.entries.clear();
                this.selected = None;
                this.refresh(cx);
            })))
    }

    fn content(&self, entry: &Entry, cx: &Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let instance = cx.core().read(|s| s.instance(entry.instance).map(|i| i.config.name.clone()));
        let heading = |text: String| div().type_scale(Type::Label).text_color(color(ColorRole::PRIMARY)).child(text);
        let code = |id: &'static str, text: &Option<String>| match text {
            None => div()
                .type_scale(Type::Small)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(cx.t(t::NO_CONTENT))
                .into_any_element(),
            Some(text) => turbocord_ui::code::CodeBlock::new(id, Some("json".into()), pretty(text)).into_any_element(),
        };
        let mut parts = vec![heading(instance.unwrap_or_default()).into_any_element()];
        match &entry.record {
            Record::Rest { method, path, attempt, request, response, .. } => {
                parts.push(div().type_scale(Type::Small).child(format!("{method} {path}")).into_any_element());
                if *attempt > 1 {
                    parts.push(div().type_scale(Type::Small).child(t::attempt(lang, attempt)).into_any_element());
                }
                if request.is_some() || method != "GET" {
                    parts.push(heading(t::SENT.get(lang).into()).into_any_element());
                    parts.push(code("request", request));
                }
                parts.push(heading(t::RECEIVED.get(lang).into()).into_any_element());
                parts.push(code("response", response));
            }
            Record::Gateway { opcode, event, sequence, size, wire_size, payload, .. } => {
                let mut about = format!("OP {opcode}");
                if let Some(event) = event {
                    about += &format!(" · {event}");
                }
                if let Some(sequence) = sequence {
                    about += &format!(" · s {sequence}");
                }
                about +=
                    &format!(" · {} ({})", format::bytes(lang, *size as u64), format::bytes(lang, *wire_size as u64));
                parts.push(div().type_scale(Type::Small).child(about).into_any_element());
                parts.push(code("payload", payload));
            }
        }
        let all = match &entry.record {
            Record::Rest { request, response, .. } => [request.clone(), response.clone()],
            Record::Gateway { payload, .. } => [payload.clone(), None],
        };
        let copied = all.into_iter().flatten().map(|t| pretty(&t).to_string()).collect::<Vec<_>>().join("\n\n");
        div()
            .relative()
            .flex()
            .flex_col()
            .p(px(10.0))
            .gap(px(6.0))
            .children(parts)
            .child(
                div()
                    .absolute()
                    .top(px(4.0))
                    .right(px(4.0))
                    .flex()
                    .child(
                        IconBtn::new("copy", Glyph::Copy, cx.t(t::COPY_JSON))
                            .on_click(move |_, _, cx| copy(copied.clone(), cx)),
                    )
                    .child(IconBtn::new("unselect", Glyph::Close, cx.t(t::CLOSE)).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.selected = None;
                            cx.notify();
                        },
                    ))),
            )
            .into_any_element()
    }

    fn rate_limits(&self, cx: &App) -> AnyElement {
        let lang = cx.lang();
        let instances: Vec<_> =
            cx.core().read(|s| s.instances.iter().map(|i| (i.id(), i.config.name.clone())).collect());
        let mut lines = Vec::new();
        for (id, name) in instances {
            for limit in cx.core().rate_limits(id) {
                let most = limit.limit.map_or_else(|| "?".into(), |l| l.to_string());
                let left = t::limit(lang, limit.remaining, most, limit.resets_in.as_secs() + 1);
                let ink = if limit.remaining == 0 { ColorRole::ERROR } else { ColorRole::ON_SURFACE };
                lines.push(
                    div()
                        .flex()
                        .gap(px(10.0))
                        .type_scale(Type::Small)
                        .child(div().flex_none().w(px(110.0)).truncate().child(name.clone()))
                        .child(
                            div().flex_1().min_w_0().truncate().font_family(cx.ui().mono_family()).child(limit.route),
                        )
                        .child(div().flex_none().text_color(color(ink)).child(left))
                        .into_any_element(),
                );
            }
        }
        if lines.is_empty() {
            lines.push(quiet(cx.t(t::NO_LIMIT)).into_any_element());
        }
        div()
            .flex()
            .flex_col()
            .flex_none()
            .max_h(px(110.0))
            .overflow_hidden()
            .gap(px(2.0))
            .px(px(10.0))
            .pb(px(6.0))
            .children(lines)
            .into_any_element()
    }
}

fn quiet(text: SharedString) -> Div {
    div().type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(text)
}

/// Spread over lines; one that was cut is no longer JSON and stays as it is.
fn pretty(text: &str) -> SharedString {
    let value = serde_json::from_str::<serde_json::Value>(text).ok();
    value.and_then(|v| serde_json::to_string_pretty(&v).ok()).unwrap_or_else(|| text.to_owned()).into()
}

impl Render for Inspector {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bar = self.bar(window, cx);
        let limits = self.limits.then(|| self.rate_limits(cx));
        let this = cx.weak_entity();
        let table = NetworkTable::new(
            "network",
            self.shown.clone(),
            self.selected.as_ref().map(|e| e.number),
            &self.scroll,
            move |key, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.selected = this.entries.iter().find(|e| e.number == key).cloned();
                    this.details.set_offset(Point::default());
                    cx.notify();
                });
            },
        );
        // Side by side when there is room.
        let wide = window.bounds().size.width >= px(760.0);
        let table = table.narrow(!wide);
        let empty = self.shown.is_empty().then(|| quiet(cx.t(t::NOTHING)).absolute().top(px(34.0)).left(px(10.0)));
        let details = match &self.selected {
            Some(entry) => self.content(entry, cx),
            None => quiet(cx.t(t::SELECT)).p(px(10.0)).into_any_element(),
        };
        div().flex().flex_col().size_full().child(bar).children(limits).child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .when(wide || self.selected.is_none(), |d| {
                    d.child(div().relative().flex_1().min_w_0().h_full().child(table).children(empty))
                })
                .when(wide || self.selected.is_some(), |d| {
                    d.child(
                        div()
                            .id("details")
                            .flex_none()
                            .w(relative(if wide { 0.42 } else { 1.0 }))
                            .h_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.details)
                            .border_l_1()
                            .border_color(color(ColorRole::OUTLINE_VARIANT))
                            .child(details),
                    )
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{is_error, matches_text, pretty, row};
    use std::time::{Duration, SystemTime};
    use turbocord_core::{InstanceId, client::Record, devtools::Entry};
    use turbocord_ui::devtools::NetStatus;

    fn rest(status: Option<u16>) -> Entry {
        Entry {
            number: 1,
            instance: InstanceId(1),
            record: Record::Rest {
                at: SystemTime::UNIX_EPOCH,
                method: "GET".into(),
                path: "/users/@me".into(),
                status,
                duration: Duration::from_millis(12),
                attempt: 1,
                sent: 0,
                received: 2048,
                request: None,
                response: None,
            },
        }
    }

    #[test]
    fn lines_say_what_matters() {
        let entry = rest(Some(200));
        let line = row(&entry, crate::i18n::Lang::English);
        assert_eq!((line.kind.as_ref(), line.target.as_ref(), line.status.as_ref()), ("GET", "/users/@me", "200"));
        assert_eq!((line.state, line.duration.as_ref()), (NetStatus::Ok, "12 ms"));
        assert!(!is_error(&entry) && is_error(&rest(Some(404))) && is_error(&rest(None)));
        assert!(matches_text(&entry, "get /users") && !matches_text(&entry, "guilds"));
    }

    #[test]
    fn cut_payloads_are_shown_as_they_are() {
        assert_eq!(pretty("{\"a\":1}").as_ref(), "{\n  \"a\": 1\n}");
        assert_eq!(pretty("{\"a\":1…").as_ref(), "{\"a\":1…");
    }
}
