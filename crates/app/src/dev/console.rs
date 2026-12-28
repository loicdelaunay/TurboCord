//! What extensions write, and what they cost.

use crate::{
    format,
    i18n::{Lang, Translate, dev as t},
    plugins::{self, Changed, Plugins},
    shared::{AppExt, sleep},
};
use gpui_kit::{prelude::*, *};
use std::{collections::VecDeque, time::Duration};
use turbocord_plugin_host::{LogEntry, LogLevel, Origin, PluginInfo};
use turbocord_ui::{
    UiExt,
    base::IconBtn,
    controls::{Emphasis, button, chip},
    icons::Glyph,
    theme::{ColorRole, Type, TypeExt, color},
};

/// As many as the host remembers.
const MAX_LINES: usize = 1000;
const STEP: Duration = Duration::from_secs(1);

pub struct Console {
    lines: VecDeque<LogEntry>,
    cursor: u64,
    /// Only this one.
    plugin: Option<String>,
    list: ListState,
    _subscription: Subscription,
    _tick: Task<()>,
}

impl Console {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let hub = cx.hub();
        let subscription = cx.subscribe(&hub, |this, _, changed: &Changed, cx| match changed {
            Changed::Logged => this.read(cx),
            Changed::Status | Changed::Shown(_) => cx.notify(),
        });
        // What extensions cost changes without a word: looked at while shown.
        let core = cx.core().clone();
        let tick = cx.spawn(async move |this, cx| {
            while this.update(cx, |_, cx| cx.notify()).is_ok() {
                sleep(&core, STEP).await;
            }
        });
        let mut this = Self {
            lines: VecDeque::new(),
            cursor: 0,
            plugin: None,
            list: ListState::new(0, ListAlignment::Bottom, px(200.0)),
            _subscription: subscription,
            _tick: tick,
        };
        this.read(cx);
        this
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let Some(host) = plugins::host(cx) else { return };
        let (new, cursor) = host.logs(self.cursor);
        self.cursor = cursor;
        self.lines.extend(new);
        let excess = self.lines.len().saturating_sub(MAX_LINES);
        self.lines.drain(..excess);
        self.list.reset(self.shown().count());
        cx.notify();
    }

    fn shown(&self) -> impl Iterator<Item = &LogEntry> {
        self.lines.iter().filter(|l| self.plugin.as_ref().is_none_or(|p| *p == l.plugin))
    }

    fn choose(&mut self, plugin: Option<String>, cx: &mut Context<Self>) {
        self.plugin = plugin;
        self.list.reset(self.shown().count());
        cx.notify();
    }

    fn line(&self, index: usize, cx: &App) -> AnyElement {
        let Some(entry) = self.shown().nth(index) else { return div().into_any_element() };
        let ink = match entry.level {
            LogLevel::Error => ColorRole::ERROR,
            LogLevel::Warn => ColorRole::WARNING,
            LogLevel::Info => ColorRole::ON_SURFACE,
            LogLevel::Debug => ColorRole::ON_SURFACE_VARIANT,
        };
        let time = format::local(entry.time).strftime("%H:%M:%S%.3f").to_string();
        let quiet = |width: f32, text: String| {
            div().flex_none().w(px(width)).truncate().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(text)
        };
        div()
            .flex()
            .w_full()
            .gap(px(10.0))
            .px(px(10.0))
            .py(px(1.0))
            .font_family(cx.ui().mono_family())
            .type_scale(Type::Small)
            .child(quiet(92.0, time))
            .child(quiet(130.0, entry.plugin.clone()))
            .child(div().flex_1().min_w_0().text_color(color(ink)).child(entry.text.clone()))
            .into_any_element()
    }

    /// One extension: what it cost since it started.
    fn cost(&self, info: &PluginInfo, cx: &App) -> AnyElement {
        let lang = cx.lang();
        let id = info.manifest.id.clone();
        let stats = info.stats;
        let average = stats.total.checked_div(u32::try_from(stats.calls).unwrap_or(u32::MAX)).unwrap_or_default();
        let mut parts = vec![
            t::calls(lang, stats.calls),
            t::timing(lang, time(stats.total, lang), time(average, lang), time(stats.longest, lang)),
            format::bytes(lang, stats.memory as u64),
        ];
        if stats.failures > 0 {
            parts.push(t::failures(lang, stats.failures));
        }
        if !info.enabled {
            parts.push(t::STOPPED.get(lang).into());
        }
        let reload = matches!(info.origin, Origin::Folder(_)).then(|| {
            let id = id.clone();
            IconBtn::new("reload", Glyph::Refresh, cx.t(t::RELOAD)).size(24.0).icon_size(16.0).on_click(
                move |_, _, cx| {
                    let store = cx.global::<Plugins>().store.clone();
                    store.update(cx, |store, cx| store.reload(id.clone(), cx));
                },
            )
        });
        div()
            .id(ElementId::Name(id.clone().into()))
            .flex()
            .items_center()
            .gap(px(8.0))
            .min_h(px(24.0))
            .type_scale(Type::Small)
            .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).child(id))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(parts.join(" · ")),
            )
            .children(reload)
            .into_any_element()
    }
}

/// Short times need their microseconds.
fn time(duration: Duration, lang: Lang) -> String {
    let text = match duration.as_micros() {
        0..1000 => return format!("{} µs", duration.as_micros()),
        1000..1_000_000 => format!("{:.1} ms", duration.as_secs_f64() * 1000.0),
        _ => format!("{:.1} s", duration.as_secs_f64()),
    };
    if lang == Lang::French { text.replace('.', ",") } else { text }
}

impl Render for Console {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let installed = plugins::host(cx).map(|h| h.list()).unwrap_or_default();
        let this = cx.weak_entity();
        let filter = |id: Option<String>, label: SharedString| {
            let this = this.clone();
            chip(ElementId::Name(label.clone()), label, self.plugin == id, move |_, _, cx| {
                let _ = this.update(cx, |this, cx| this.choose(id.clone(), cx));
            })
        };
        let filters: Vec<_> = std::iter::once(filter(None, cx.t(t::EVERY)))
            .chain(installed.iter().map(|i| filter(Some(i.manifest.id.clone()), i.manifest.id.clone().into())))
            .collect();
        let load = button("load", cx.t(t::LOAD), Emphasis::Tonal, cx).on_click(|_, _, cx| plugins::choose_folder(cx));
        let costs = if installed.is_empty() {
            vec![div().type_scale(Type::Small).child(cx.t(t::NO_EXTENSION)).into_any_element()]
        } else {
            installed.iter().map(|info| self.cost(info, cx)).collect()
        };
        let empty = (self.list.item_count() == 0).then(|| {
            div()
                .absolute()
                .p(px(10.0))
                .type_scale(Type::Small)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(cx.t(t::NO_LOG))
        });
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(10.0))
                    .pb(px(6.0))
                    .children(filters)
                    .child(div().flex_1())
                    .child(load),
            )
            .child(div().flex().flex_col().flex_none().px(px(10.0)).pb(px(6.0)).children(costs))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .bg(color(ColorRole::SURFACE_CONTAINER_LOWEST))
                    .children(empty)
                    .child(list(self.list.clone(), cx.processor(|this, i: usize, _, cx| this.line(i, cx))).size_full()),
            )
    }
}
