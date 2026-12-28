use super::draft;
use crate::{
    bridge::follow,
    i18n::{Text, Translate},
    shell::with_shell,
};
use gpui_kit::{prelude::*, *};
use std::rc::Rc;
use turbocord_ui::{
    icons::Glyph,
    page::{NavEntry, SettingsPage},
};

/// The pages of a screen, usually an enumeration.
pub trait Page: Copy + PartialEq + 'static {
    /// Its name in the interface's own identifiers.
    fn key(self) -> &'static str;
    fn label(self) -> (Text, Glyph);
    /// Whether it holds a long list, which scrolls by itself.
    fn fills(self) -> bool {
        false
    }
    fn is_danger(self) -> bool {
        false
    }
}

pub type Sections<P> = Vec<(Option<SharedString>, Vec<P>)>;
type ListSections<P> = Rc<dyn Fn(&App) -> Sections<P>>;
type OpenPage<P> = Rc<dyn Fn(P, &mut Window, &mut App) -> Option<AnyView>>;

/// What a screen shows.
pub struct Source<P> {
    /// Empty once there is nothing left to manage: the screen closes.
    pub sections: ListSections<P>,
    /// `None` for an entry that does something instead of having a page.
    pub view: OpenPage<P>,
}

pub struct Screen<P: Page> {
    source: Source<P>,
    page: P,
    content: Option<AnyView>,
    scroll: ScrollHandle,
    /// In a narrow window: the content, or the categories.
    reading: bool,
    _follow: Subscription,
}

/// Covers the window with a screen.
pub fn open<P: Page>(source: Source<P>, page: P, window: &mut Window, cx: &mut App) {
    let content = (source.view)(page, window, cx);
    let view = cx.new(|cx| {
        let follow = follow(cx, |_, batch, cx| {
            if batch.any(|c| {
                matches!(
                    c,
                    turbocord_core::Change::Guild(_)
                        | turbocord_core::Change::Channels(_)
                        | turbocord_core::Change::Guilds
                        | turbocord_core::Change::Members(_)
                )
            }) || batch.instances()
            {
                cx.notify();
            }
        });
        Screen { source, page, content, scroll: ScrollHandle::new(), reading: true, _follow: follow }
    });
    with_shell(window, cx, |shell, window, cx| shell.open_page(view, window, cx));
}

pub fn close(window: &mut Window, cx: &mut App) {
    if draft::keeps(window, cx) {
        return;
    }
    // Later: this may be called while the page is drawn or updated.
    window.defer(cx, |window, cx| {
        with_shell(window, cx, |shell, window, cx| shell.close_page(window, cx));
    });
}

impl<P: Page> Screen<P> {
    fn select(&mut self, page: P, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != page && draft::keeps(window, cx) {
            return;
        }
        self.reading = true;
        if self.page != page
            && let Some(content) = (self.source.view)(page, window, cx)
        {
            self.page = page;
            self.content = Some(content);
            self.scroll.set_offset(Point::default());
        }
        cx.notify();
    }
}

impl<P: Page> Render for Screen<P> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sections = (self.source.sections)(cx);
        if sections.is_empty() {
            draft::forget(cx);
            close(window, cx);
        }
        let pages: Vec<P> = sections.iter().flat_map(|(_, pages)| pages.iter().copied()).collect();
        if !pages.contains(&self.page) {
            // The permission for this page was taken away.
            if let Some(first) = pages.first().copied() {
                let this = cx.weak_entity();
                window.defer(cx, move |window, cx| {
                    draft::forget(cx);
                    let _ = this.update(cx, |this, cx| this.select(first, window, cx));
                });
            }
        }
        let this = cx.weak_entity();
        let select = move |key: &SharedString, window: &mut Window, cx: &mut App| {
            if let Some(page) = pages.iter().copied().find(|p| p.key() == key.as_ref()) {
                let _ = this.update(cx, |this, cx| this.select(page, window, cx));
            }
        };
        let title = cx.t(self.page.label().0);
        let mut view = SettingsPage::new("screen", title, self.page.key(), &self.scroll, select, close);
        for (title, pages) in sections {
            let entries = pages.into_iter().map(|page| {
                let (label, glyph) = page.label();
                let entry = NavEntry::new(page.key(), cx.t(label), glyph);
                if page.is_danger() { entry.danger() } else { entry }
            });
            view = view.section(title, entries.collect());
        }
        if window.bounds().size.width < px(700.0) {
            view = view.narrow(
                self.reading,
                cx.listener(|this, _, window, cx| {
                    if !draft::keeps(window, cx) {
                        this.reading = false;
                        cx.notify();
                    }
                }),
            );
        }
        view.fills(self.page.fills()).children(self.content.clone())
    }
}
