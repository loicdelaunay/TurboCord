use super::panel;
use crate::{
    chat::{Preview, preview},
    errors,
    i18n::{Translate, popups as t},
    overlay,
    shared::AppExt,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use turbocord_core::{Key, client::SearchQuery};
use turbocord_ui::{
    UiExt,
    icons::Glyph,
    page::{EmptyState, SearchPanel, SearchStatus, search_result},
    theme::{ColorRole, color},
};

/// Searches the guild on screen, or the private conversation.
pub fn open(at: Option<Point<Pixels>>, window: &mut Window, cx: &mut App) {
    let Some(channel) = cx.core().read(|s| s.tabs().active().location.channel()) else { return };
    let view = cx.new(|cx| Search::new(channel, window, cx));
    panel::open(view.clone(), at, window, cx);
    view.update(cx, |view, cx| view.query.update(cx, |q, cx| q.focus(window, cx)));
}

struct Search {
    channel: Key,
    query: Entity<InputState>,
    status: SearchStatus,
    found: Vec<Preview>,
    error: Option<SharedString>,
    /// Dropped by the next search, whose results are the only ones wanted.
    asking: Option<Task<()>>,
    _enter: Subscription,
}

impl Search {
    fn new(channel: Key, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = cx.t(t::SEARCH);
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let enter = cx.subscribe(&query, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.run(cx);
            }
        });
        Self { channel, query, status: SearchStatus::Idle, found: Vec::new(), error: None, asking: None, _enter: enter }
    }

    fn run(&mut self, cx: &mut Context<Self>) {
        let content = self.query.read(cx).value().trim().to_owned();
        if content.is_empty() {
            return;
        }
        self.status = SearchStatus::Loading;
        self.error = None;
        let core = cx.core().clone();
        let channel = self.channel;
        let place = core.read(|s| s.guild_of(channel)).unwrap_or(channel);
        let query = SearchQuery { content, ..Default::default() };
        self.asking = Some(cx.spawn(async move |this, cx| {
            let answer = core.search(place, query).await;
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(results) => {
                        this.status = SearchStatus::Found(results.total);
                        let shown = results.messages.into_iter();
                        this.found = shown.filter_map(|m| preview(channel.with(m.channel_id), m, cx)).collect();
                    }
                    Err(e) => {
                        this.status = SearchStatus::Idle;
                        this.error = Some(errors::describe(&e, cx.lang()));
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

impl Render for Search {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows: Vec<_> = self
            .found
            .iter()
            .map(|found| {
                let (channel, id) = (found.channel, found.message.id);
                let place = panel::place(channel, cx);
                search_result(
                    ("result", id.0),
                    place,
                    found.render(cx),
                    move |_, window, cx| {
                        overlay::close(window, cx);
                        crate::shell::jump(channel, id, window, cx);
                    },
                    cx,
                )
                .into_any_element()
            })
            .collect();
        let idle = matches!(self.status, SearchStatus::Idle).then(|| match &self.error {
            Some(e) => EmptyState::new(Glyph::Error, e.clone()),
            None => EmptyState::new(Glyph::Search, cx.t(t::SEARCH_IDLE)),
        });
        let list = SearchPanel::new("search", &self.query, self.status, |_, window, cx| _ = overlay::close(window, cx))
            .children(idle.map(IntoElement::into_any_element))
            .children(if idle_only(self.status) { Vec::new() } else { rows });
        div()
            .w(px(460.0))
            .h(px(560.0))
            .rounded(cx.ui().radius(16.0))
            .shadow_lg()
            .overflow_hidden()
            .text_color(color(ColorRole::ON_SURFACE))
            .child(list)
    }
}

fn idle_only(status: SearchStatus) -> bool {
    matches!(status, SearchStatus::Idle)
}
