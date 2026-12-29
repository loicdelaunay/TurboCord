//! Developer mode: network inspector and performance overlay.

use crate::Media;
use crate::base::OnKey;
use crate::strings::Label;
use crate::theme::{ColorRole, UiExt, color, text_px, tint};
use gpui_kit::{prelude::*, *};
use gpui_kit_material::tokens::state;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NetStatus {
    Ok,
    Failed,
    Pending,
    /// A gateway frame.
    Sent,
    Received,
}

/// A request or a gateway frame, already formatted.
#[derive(Clone, Debug, PartialEq)]
pub struct NetEntry {
    pub key: u64,
    pub time: SharedString,
    /// Method, or opcode.
    pub kind: SharedString,
    /// Path, or event name.
    pub target: SharedString,
    pub state: NetStatus,
    pub status: SharedString,
    pub duration: SharedString,
    pub size: SharedString,
}

/// Widths of the columns around the target, which takes the rest.
const COLUMNS: [f32; 5] = [92.0, 64.0, 64.0, 72.0, 72.0];

/// The network inspector's table. Only the visible rows exist.
#[derive(IntoElement)]
pub struct NetworkTable {
    id: ElementId,
    entries: Rc<Vec<NetEntry>>,
    selected: Option<u64>,
    /// Without the time and the duration, which leave no room for the target.
    narrow: bool,
    scroll: UniformListScrollHandle,
    on_select: OnKey,
}

impl NetworkTable {
    /// `scroll` must be kept by the caller from one frame to the next.
    pub fn new(
        id: impl Into<ElementId>,
        entries: Rc<Vec<NetEntry>>,
        selected: Option<u64>,
        scroll: &UniformListScrollHandle,
        on_select: impl Fn(u64, &mut Window, &mut App) + 'static,
    ) -> Self {
        let on_select = Rc::new(on_select);
        Self { id: id.into(), entries, selected, narrow: false, scroll: scroll.clone(), on_select }
    }

    pub fn narrow(mut self, narrow: bool) -> Self {
        self.narrow = narrow;
        self
    }
}

impl RenderOnce for NetworkTable {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let height = (cx.ui().metrics().list_row * 0.65).clamp(20.0, 36.0);
        let narrow = self.narrow;
        let line = move |cells: [AnyElement; 6]| {
            let [time, kind, target, status, duration, size] = cells;
            let fixed = |i: usize, cell: AnyElement| div().flex_none().w(px(COLUMNS[i])).truncate().child(cell);
            div()
                .flex()
                .items_center()
                .w_full()
                .h(px(height))
                .px(px(10.0))
                .gap(px(8.0))
                .children((!narrow).then(|| fixed(0, time)))
                .child(fixed(1, kind))
                .child(div().flex_1().min_w_0().truncate().child(target))
                .child(fixed(2, status))
                .children((!narrow).then(|| fixed(3, duration).text_right()))
                .child(fixed(4, size).text_right())
        };
        let header = line(
            [
                Label::ColumnTime,
                Label::ColumnKind,
                Label::ColumnTarget,
                Label::ColumnStatus,
                Label::ColumnDuration,
                Label::ColumnSize,
            ]
            .map(|label| cx.tr(label).into_any_element()),
        )
        .flex_none()
        .font_family(cx.ui().font_family())
        .font_weight(FontWeight::MEDIUM)
        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
        .border_b_1()
        .border_color(color(ColorRole::OUTLINE_VARIANT));
        let (entries, selected, on_select) = (self.entries, self.selected, self.on_select);
        let rows = uniform_list("rows", entries.len(), move |range: Range<usize>, _, _| {
            range
                .map(|i| {
                    let entry = &entries[i];
                    let key = entry.key;
                    let on_select = on_select.clone();
                    let ink = match entry.state {
                        NetStatus::Ok => ColorRole::SUCCESS,
                        NetStatus::Failed => ColorRole::ERROR,
                        NetStatus::Pending => ColorRole::WARNING,
                        NetStatus::Sent => ColorRole::TERTIARY,
                        NetStatus::Received => ColorRole::PRIMARY,
                    };
                    let is_selected = selected == Some(key);
                    line([
                        div()
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(entry.time.clone())
                            .into_any_element(),
                        entry.kind.clone().into_any_element(),
                        entry.target.clone().into_any_element(),
                        div().text_color(color(ink)).child(entry.status.clone()).into_any_element(),
                        entry.duration.clone().into_any_element(),
                        entry.size.clone().into_any_element(),
                    ])
                    .id(("request", key))
                    .role(Role::Row)
                    .aria_label(format!("{} {}", entry.kind, entry.target))
                    .aria_selected(is_selected)
                    .tab_index(0)
                    .cursor_pointer()
                    .when(i % 2 == 1, |d| d.bg(tint(ColorRole::ON_SURFACE, 0.025)))
                    .when(is_selected, |d| d.bg(color(ColorRole::SECONDARY_CONTAINER)))
                    .when(!is_selected, |d| d.hover(|s| s.bg(tint(ColorRole::ON_SURFACE, state::HOVER))))
                    .focus_visible(|s| s.shadow(crate::base::focus_ring()))
                    .on_click(move |_, window, cx| on_select(key, window, cx))
                })
                .collect::<Vec<_>>()
        })
        .track_scroll(&self.scroll)
        .flex_1()
        .w_full();
        div()
            .id(self.id)
            .role(Role::Table)
            .flex()
            .flex_col()
            .size_full()
            .font_family(cx.ui().mono_family())
            .text_size(text_px(12.0))
            .line_height(text_px(16.0))
            .child(header)
            .child(rows)
    }
}

/// Times of the last frames, recorded by [`crate::root`].
#[derive(Default)]
pub(crate) struct Frames(RefCell<VecDeque<(Instant, Duration)>>);

impl Global for Frames {}

const HISTORY: usize = 120;

impl Frames {
    pub(crate) fn record(&self, start: Instant) {
        let mut frames = self.0.borrow_mut();
        if frames.len() == HISTORY {
            frames.pop_front();
        }
        frames.push_back((start, start.elapsed()));
    }
}

/// Frames per second, frame times, memory. It never asks for a frame itself:
/// what it shows dates from the last one the application needed.
#[derive(IntoElement)]
pub struct PerfOverlay {
    /// Extra lines from the application: memory, network...
    lines: Vec<(SharedString, SharedString)>,
}

impl PerfOverlay {
    pub fn new(lines: Vec<(SharedString, SharedString)>) -> Self {
        Self { lines }
    }
}

impl RenderOnce for PerfOverlay {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let times: Vec<(Instant, Duration)> =
            cx.try_global::<Frames>().map(|f| f.0.borrow().iter().copied().collect()).unwrap_or_default();
        let last_second = times.iter().filter(|(at, _)| at.elapsed() < Duration::from_secs(1)).count();
        let last = times.last().map_or(0.0, |(_, d)| d.as_secs_f32() * 1000.0);
        let worst = times.iter().map(|(_, d)| d.as_secs_f32() * 1000.0).fold(0.0f32, f32::max);
        let media = Media::stats(cx);
        let mib = |bytes: usize| format!("{:.1} MiB", bytes as f32 / 1_048_576.0);
        let mut lines = vec![
            (cx.tr(Label::FramesPerSecond), last_second.to_string().into()),
            (cx.tr(Label::FrameTime), format!("{last:.1} / {worst:.1} ms").into()),
            (cx.tr(Label::ImageCache), format!("{} · {}", media.images, mib(media.bytes)).into()),
        ];
        lines.extend(self.lines);
        let scale = worst.max(16.7);
        let bars = times.iter().rev().take(60).rev().map(|(_, duration)| {
            let ms = duration.as_secs_f32() * 1000.0;
            let role = if ms > 16.7 { ColorRole::ERROR } else { ColorRole::PRIMARY };
            div().flex_none().w(px(2.0)).h(px((ms / scale * 24.0).max(1.0))).bg(color(role))
        });
        div()
            .flex()
            .flex_col()
            .w(px(200.0))
            .p(px(8.0))
            .gap(px(2.0))
            .rounded(cx.ui().radius(8.0))
            .bg(tint(ColorRole::INVERSE_SURFACE, 0.92))
            .text_color(color(ColorRole::INVERSE_ON_SURFACE))
            .font_family(cx.ui().mono_family())
            .text_size(px(11.0))
            .line_height(px(15.0))
            .children(lines.into_iter().map(|(name, value)| {
                div()
                    .flex()
                    .justify_between()
                    .gap(px(8.0))
                    .child(div().min_w_0().truncate().opacity(0.75).child(name))
                    .child(div().flex_none().child(value))
            }))
            .child(div().flex().items_end().h(px(24.0)).gap(px(1.0)).children(bars))
    }
}
