//! The search panel, on the right of the messages as on Discord.

use super::{
    filters::{self, Filter, Name},
    panel,
};
use crate::{
    bridge::follow,
    chat::{Preview, preview},
    errors, format,
    i18n::{Translate, find as t},
    shared::AppExt,
    shell::with_shell,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use turbocord_core::{Change, Key, PaneId, client::SearchQuery};
use turbocord_ui::{
    UiExt,
    base::IconBtn,
    composer::{Completion, CompletionIcon, CompletionItem},
    controls::segmented,
    icons::{Glyph, icon},
    page::{EmptyState, SearchPanel, SearchStatus, search_result},
    theme::{ColorRole, Type, TypeExt, color},
};

/// Searches the guild of the channel of the active pane, or the private conversation.
pub fn open(channel: Key, window: &mut Window, cx: &mut App) {
    let (place, pane) = cx.core().read(|s| (s.guild_of(channel).unwrap_or(channel), s.tabs().active_pane().id));
    let view = cx.new(|cx| Search::new(place, channel, pane, window, cx));
    let field = view.read(cx).query.clone();
    // The shell may be what asks for it.
    window.defer(cx, move |window, cx| {
        with_shell(window, cx, |shell, _, cx| shell.open_aside(place, pane, view, cx));
        window.on_next_frame(move |window, cx| field.update(cx, |field, cx| field.focus(window, cx)));
    });
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Sort {
    Newest,
    Oldest,
    Relevant,
}

struct Search {
    /// The guild, or the private conversation.
    place: Key,
    /// Where names are looked for.
    channel: Key,
    /// Where results are shown.
    pane: PaneId,
    query: Entity<InputState>,
    filters: Vec<Filter>,
    suggestions: Vec<(CompletionItem, Suggested)>,
    selected: usize,
    scroll: ScrollHandle,
    sort: Sort,
    offset: u32,
    status: SearchStatus,
    found: Vec<Preview>,
    error: Option<SharedString>,
    /// Dropped by the next search, whose results are the only ones wanted.
    asking: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

#[derive(Clone)]
enum Suggested {
    /// Writes the name of a filter.
    Name(Name),
    Filter(Filter),
}

/// What servers give at once, and how far they go.
const PAGE: u32 = 25;
const LAST_OFFSET: u32 = 9975;

impl Search {
    fn new(place: Key, channel: Key, pane: PaneId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = cx.t(t::SEARCH);
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let typed = cx.subscribe_in(&query, window, |this, query, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                this.selected = 0;
                let text = query.read(cx).value();
                let people = filters::typed(&text).filter(|t| matches!(t.name, Name::From | Name::Mentions));
                if let Some(people) = people {
                    crate::lookup::ask(this.channel, people.text, cx);
                }
                this.suggest(cx);
            }
            InputEvent::PressEnter { .. } => {
                let text = query.read(cx).value();
                // With filters and no word, Enter is about the filters.
                let typing = filters::typed(&text).is_some() || text.is_empty() && this.filters.is_empty();
                if typing && !this.suggestions.is_empty() {
                    this.pick(this.selected, window, cx);
                } else {
                    this.run(0, cx);
                }
            }
            _ => {}
        });
        let follow = follow(cx, |this: &mut Self, batch, cx| {
            if batch.any(|c| matches!(c, Change::Members(_))) {
                this.suggest(cx);
            }
        });
        let mut this = Self {
            place,
            channel,
            pane,
            query,
            filters: Vec::new(),
            suggestions: Vec::new(),
            selected: 0,
            scroll: ScrollHandle::new(),
            sort: Sort::Newest,
            offset: 0,
            status: SearchStatus::Idle,
            found: Vec::new(),
            error: None,
            asking: None,
            _subscriptions: [typed, follow],
        };
        this.suggest(cx);
        this
    }

    /// The options themselves when nothing is typed, then what completes one.
    fn suggest(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let (text, lang) = (self.query.read(cx).value(), cx.lang());
        self.suggestions = match filters::typed(&text) {
            Some(typed) => {
                let today = format::now().date();
                let found = cx.core().read(|s| filters::suggestions(s, self.channel, &typed, today, lang));
                found.into_iter().map(|(item, filter)| (item, Suggested::Filter(filter))).collect()
            }
            None => {
                let last = text.rsplit(char::is_whitespace).next().unwrap_or_default().to_lowercase();
                let in_guild = self.place != self.channel;
                let offered = Name::ALL.into_iter().filter(|n| in_guild || *n != Name::In).filter(|n| {
                    // While words are typed, only a name that starts so is offered.
                    text.is_empty() || !last.is_empty() && n.texts().0.get(lang).starts_with(&last)
                });
                let item = |name: Name| {
                    let (word, what, glyph) = name.texts();
                    let title = format!("{}:", word.get(lang));
                    (
                        CompletionItem::new(CompletionIcon::Glyph(glyph), title, Some(what.get(lang).into())),
                        Suggested::Name(name),
                    )
                };
                offered.map(item).collect()
            }
        };
    }

    fn pick(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, suggested)) = self.suggestions.get(index).cloned() else { return };
        let text = self.query.read(cx).value();
        match suggested {
            Suggested::Name(name) => {
                // In place of the word being written.
                let start = text
                    .rfind(char::is_whitespace)
                    .map_or(0, |i| i + text[i..].chars().next().map_or(0, char::len_utf8));
                let text = format!("{}{}:", &text[..start], name.texts().0.get(cx.lang()));
                self.write(text, window, cx);
            }
            Suggested::Filter(filter) => {
                let start = filters::typed(&text).map_or(text.len(), |t| t.start);
                self.filters.retain(|old| !filters::replaces(&filter, old));
                self.filters.push(filter);
                self.write(text[..start].trim_end().to_owned(), window, cx);
                self.run(0, cx);
            }
        }
    }

    fn write(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.query.update(cx, |query, cx| {
            let end = text.len();
            query.set_value(text, window, cx);
            query.set_selected_range(end..end, cx);
            query.focus(window, cx);
        });
        self.selected = 0;
        self.suggest(cx);
    }

    fn run(&mut self, offset: u32, cx: &mut Context<Self>) {
        let words = self.query.read(cx).value();
        // A filter without its value is not a word to look for.
        let words = filters::typed(&words).map_or(words.as_ref(), |t| &words[..t.start]).to_owned();
        let query = SearchQuery {
            offset,
            oldest_first: self.sort == Sort::Oldest,
            by_relevance: self.sort == Sort::Relevant,
            ..filters::query(&words, &self.filters)
        };
        self.suggestions.clear();
        (self.offset, self.error) = (offset, None);
        if query.content.is_empty() && self.filters.is_empty() {
            (self.status, self.asking) = (SearchStatus::Idle, None);
            self.found.clear();
            return self.suggest(cx);
        }
        self.status = SearchStatus::Loading;
        let core = cx.core().clone();
        let place = self.place;
        self.asking = Some(cx.spawn(async move |this, cx| {
            let answer = core.search(place, query).await;
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(results) => {
                        this.status = SearchStatus::Found(results.total);
                        let shown = results.messages.into_iter();
                        this.found = shown.filter_map(|m| preview(place.with(m.channel_id), m, cx)).collect();
                    }
                    Err(e) => {
                        this.status = SearchStatus::Idle;
                        this.found.clear();
                        this.error = Some(errors::describe(&e, cx.lang()));
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let count = self.suggestions.len();
        match event.keystroke.key.as_str() {
            "down" | "up" if count > 0 => {
                let step = if event.keystroke.key == "down" { 1 } else { count - 1 };
                self.selected = (self.selected + step) % count;
                self.scroll.scroll_to_item(self.selected + 1);
            }
            // At the start of an empty field, takes the last filter away.
            "backspace" if self.query.read(cx).value().is_empty() && !self.filters.is_empty() => {
                self.filters.pop();
                self.run(0, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn chips(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let one = |(i, filter): (usize, &Filter)| {
            let label = format!("{}: {}", filter.name.texts().0.get(cx.lang()), filter.label);
            div()
                .id(("filter", i))
                .role(Role::Button)
                .aria_label(cx.t(t::REMOVE_FILTER))
                .tab_index(0)
                .flex()
                .max_w_full()
                .items_center()
                .gap(px(4.0))
                .px(px(8.0))
                .py(px(3.0))
                .rounded(cx.ui().radius(8.0))
                .bg(color(ColorRole::SECONDARY_CONTAINER))
                .text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
                .type_scale(Type::Small)
                .cursor_pointer()
                .tooltip(turbocord_ui::base::tip(cx.t(t::REMOVE_FILTER)))
                .child(div().min_w_0().truncate().child(label))
                .child(icon(Glyph::Close, px(13.0)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if i < this.filters.len() {
                        this.filters.remove(i);
                    }
                    this.run(0, cx);
                }))
                .into_any_element()
        };
        self.filters.iter().enumerate().map(one).collect()
    }

    fn sorting(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let options = [("new", t::NEWEST), ("old", t::OLDEST), ("best", t::RELEVANT)];
        let selected = match self.sort {
            Sort::Newest => "new",
            Sort::Oldest => "old",
            Sort::Relevant => "best",
        };
        let this = cx.weak_entity();
        let choose = move |key: &SharedString, _: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                this.sort = match key.as_ref() {
                    "old" => Sort::Oldest,
                    "best" => Sort::Relevant,
                    _ => Sort::Newest,
                };
                this.run(0, cx);
            });
        };
        segmented("sort", cx.t(t::SORT), options.map(|(k, l)| (k.into(), cx.t(l))), selected, choose, cx)
    }

    fn pages(&self, total: u32, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let last = (total.saturating_sub(1) / PAGE).min(LAST_OFFSET / PAGE);
        let page = self.offset / PAGE;
        let arrow = |id, glyph, label, to: Option<u32>, cx: &Context<Self>| {
            IconBtn::new(id, glyph, cx.t(label)).disabled(to.is_none()).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(to) = to {
                    this.run(to * PAGE, cx);
                }
            }))
        };
        (last > 0).then(|| {
            div()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .py(px(8.0))
                .type_scale(Type::Small)
                .child(arrow("back", Glyph::ChevronLeft, crate::i18n::popups::PREVIOUS, page.checked_sub(1), cx))
                .child(t::page(cx.lang(), page + 1, last + 1))
                .child(arrow(
                    "next",
                    Glyph::ChevronRight,
                    crate::i18n::popups::NEXT,
                    Some(page + 1).filter(|p| *p <= last),
                    cx,
                ))
        })
    }
}

impl Render for Search {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (mut former, pane) = (None, self.pane);
        let rows = self.found.iter().map(|found| {
            let (channel, id) = (found.channel, found.message.id);
            // Results of the same channel follow each other under one name.
            let heading = if former == Some(channel) { SharedString::default() } else { panel::place(channel, cx) };
            former = Some(channel);
            search_result(
                ("result", id.0),
                heading,
                found.render(cx),
                move |_, _, cx| {
                    cx.core().tabs(|t| t.focus(pane));
                    crate::shell::jump(channel, id, cx);
                },
                cx,
            )
            .into_any_element()
        });
        let rows: Vec<_> = rows.collect();
        let idle = matches!(self.status, SearchStatus::Idle);
        let empty = (idle && self.suggestions.is_empty()).then(|| match &self.error {
            Some(e) => EmptyState::new(Glyph::Error, e.clone()),
            None => EmptyState::new(Glyph::Search, cx.t(t::IDLE)),
        });
        let list = (!self.suggestions.is_empty()).then(|| {
            let items = self.suggestions.iter().map(|(item, _)| item.clone()).collect();
            let title = match filters::typed(&self.query.read(cx).value()) {
                Some(typed) => typed.name.texts().1,
                None => t::OPTIONS,
            };
            let this = cx.weak_entity();
            Completion::new(cx.t(title), items, self.selected).track_scroll(&self.scroll).on_pick(
                move |i, window, cx| {
                    let _ = this.update(cx, |this, cx| this.pick(i, window, cx));
                },
            )
        });
        let pages = match self.status {
            SearchStatus::Found(total) => self.pages(total, cx),
            _ => None,
        };
        let mut view = SearchPanel::new("search", &self.query, self.status, |_, window, cx| {
            with_shell(window, cx, |shell, window, cx| shell.close_aside(window, cx));
        });
        for chip in self.chips(cx) {
            view = view.filter(chip);
        }
        if let Some(list) = list {
            view = view.filter(div().w_full().child(list));
        } else if !idle {
            view = view.filter(self.sorting(cx));
        }
        let view = view
            .children(empty.map(IntoElement::into_any_element))
            .children(if idle { Vec::new() } else { rows })
            .children(pages.map(IntoElement::into_any_element));
        div().size_full().text_color(color(ColorRole::ON_SURFACE)).capture_key_down(cx.listener(Self::key)).child(view)
    }
}
