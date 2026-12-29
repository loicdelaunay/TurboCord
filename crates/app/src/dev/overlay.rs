//! Frames, memory, processor and latency, measured once a second while shown.

use super::process::{self, Usage};
use crate::{
    format,
    i18n::{Text, Translate, dev as t, sound},
    shared::{AppExt, sleep},
};
use gpui_kit::{prelude::*, *};
use std::time::{Duration, Instant};
use turbocord_core::client::voice::Route;
use turbocord_ui::devtools::PerfOverlay;

const STEP: Duration = Duration::from_secs(1);

pub struct Overlay {
    last: Option<(Instant, Usage)>,
    /// Of one core, over the last step.
    cpu: f32,
    /// The same for the thread of the sound, where the system tells it apart.
    sound: Option<f32>,
    last_sound: Option<(Instant, Duration)>,
    _tick: Task<()>,
}

impl Overlay {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let core = cx.core().clone();
        let tick = cx.spawn(async move |this, cx| {
            // Ends with the view, whose task this is.
            while this.update(cx, Self::measure).is_ok() {
                sleep(&core, STEP).await;
            }
        });
        Self { last: None, cpu: 0.0, sound: None, last_sound: None, _tick: tick }
    }

    fn measure(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        if let Some(usage) = process::usage() {
            if let Some((then, former)) = self.last {
                let spent = usage.cpu.saturating_sub(former.cpu).as_secs_f32();
                self.cpu = spent / (now - then).as_secs_f32().max(0.001) * 100.0;
            }
            self.last = Some((now, usage));
        }
        let spent = process::thread_time("voice").map(|time| (now, time));
        self.sound = spent.zip(self.last_sound).map(|((now, time), (then, former))| {
            time.saturating_sub(former).as_secs_f32() / (now - then).as_secs_f32().max(0.001) * 100.0
        });
        self.last_sound = spent;
        cx.notify();
    }
}

impl Render for Overlay {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let stats = cx.core().stats();
        let mut lines: Vec<(SharedString, SharedString)> = Vec::new();
        let bytes = |size: u64| format::bytes(lang, size);
        if let Some((_, usage)) = self.last {
            lines.push((cx.t(t::MEMORY), bytes(usage.resident).into()));
            if let Some(private) = usage.private {
                lines.push((format!("– {}", t::PRIVATE_MEMORY.get(lang)).into(), bytes(private).into()));
            }
            lines.push((cx.t(t::CPU), format!("{:.1} %", self.cpu).into()));
        }
        let sum =
            |f: fn(&turbocord_core::devtools::InstanceStats) -> usize| stats.instances.iter().map(f).sum::<usize>();
        lines.push((cx.t(t::CHANNELS), sum(|i| i.channels).to_string().into()));
        lines.push((cx.t(t::PEOPLE), sum(|i| i.users).to_string().into()));
        lines.push((cx.t(t::MESSAGES), format!("{} + {}", sum(|i| i.messages), stats.recent_messages).into()));
        if stats.deleted_kept > 0 {
            lines.push((cx.t(t::KEPT), stats.deleted_kept.to_string().into()));
        }
        let inspector = format!("{} · {}", stats.inspector_entries, bytes(stats.inspector_bytes as u64));
        lines.push((cx.t(t::INSPECTOR), inspector.into()));
        for instance in &stats.instances {
            let name = cx.core().read(|s| s.instance(instance.id).map(|i| i.config.name.clone())).unwrap_or_default();
            let latency = instance.network.as_ref().and_then(|n| n.latency);
            let value = match (&instance.network, latency) {
                (None, _) => "–".into(),
                (_, None) => "…".into(),
                (_, Some(latency)) => format!("{:.0} ms", latency.as_secs_f32() * 1000.0),
            };
            lines.push((name.into(), value.into()));
        }
        lines.extend(self.call(cx));
        PerfOverlay::new(lines)
    }
}

impl Overlay {
    /// What the call costs and suffers, if there is one.
    fn call(&self, cx: &App) -> Vec<(SharedString, SharedString)> {
        let measures = cx.core().call_measures();
        let mut lines: Vec<(Text, String)> = Vec::new();
        let ms = |time: Option<Duration>| time.map_or("…".into(), |t| format!("{:.0} ms", t.as_secs_f32() * 1000.0));
        if let Some(network) = measures.network {
            let route = network.route.map_or("…", |route| match route {
                Route::Udp => "UDP",
                Route::Tunnel => "WebSocket",
            });
            lines.push((sound::ROUTE, route.into()));
            lines.push((sound::ROUND_TRIP, ms(network.latency)));
            lines.push((sound::JITTER, ms(network.jitter)));
            let expected = network.packets_received + network.packets_lost;
            lines.push((sound::LOSS, share(network.packets_lost, expected)));
        }
        if let Some(heard) = measures.sound {
            lines.push((sound::INVENTED, share(heard.invented, heard.heard)));
            lines.push((sound::DELAY, format!("{} ms", heard.delay)));
            lines.push((sound::MISSED, heard.missed.to_string()));
            if let Some(cpu) = self.sound {
                lines.push((sound::PROCESSOR, format!("{cpu:.1} %")));
            }
        }
        lines.into_iter().map(|(name, value)| (cx.t(name), value.into())).collect()
    }
}

/// Since the call started, in percent.
fn share(part: u64, whole: u64) -> String {
    format!("{:.1} %", part as f64 * 100.0 / whole.max(1) as f64)
}
