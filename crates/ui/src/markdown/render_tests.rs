use super::{Activation, Mention, RichText, Target, TextResolver, Time};
use crate::markdown::{Inline, TimeStyle, parse_inline};
use crate::media::Source;
use gpui_kit::base::TextSelection;
use gpui_kit::{
    App, Context, Entity, IntoElement, Modifiers, MouseButton, ParentElement, Render, Styled, TestAppContext,
    VisualTestContext, Window, div, point, px,
};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct Recorder(RefCell<Vec<Target>>);

impl TextResolver for Recorder {
    fn user(&self, _: u64, _: &App) -> Option<Mention> {
        Some(Mention { label: "@ann".into(), color: None })
    }
    fn role(&self, _: u64, _: &App) -> Option<Mention> {
        None
    }
    fn channel(&self, _: u64, _: &App) -> Option<Mention> {
        None
    }
    fn emoji(&self, _: u64, _: bool, _: &App) -> Source {
        "https://pictures.test/emoji".into()
    }
    fn time(&self, _: i64, _: TimeStyle, _: &App) -> Time {
        Time { text: "soon".into(), full: "very soon".into() }
    }
    fn activate(&self, activation: Activation, _: &mut Window, _: &mut App) {
        self.0.borrow_mut().push(activation.target);
    }
}

struct Page {
    inline: Inline,
    resolver: Rc<Recorder>,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(gpui_kit::base::TextSelectionLayer).child(div().w(px(600.0)).child(RichText::new(
            "text",
            self.inline.clone(),
            self.resolver.clone(),
        )))
    }
}

fn open<'a>(source: &str, cx: &'a mut TestAppContext) -> (Rc<Recorder>, Entity<Page>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        crate::init(Default::default(), Default::default(), crate::Strings::keys(), cx);
        let http = gpui_kit::http_client::FakeHttpClient::with_404_response();
        crate::Media::init(http, 1 << 20, crate::media::Animate::default(), cx);
    });
    let resolver = Rc::new(Recorder::default());
    let page = Page { inline: parse_inline(source), resolver: resolver.clone() };
    let (view, cx) = cx.add_window_view(|_, _| page);
    cx.run_until_parked();
    (resolver, view, cx)
}

fn click(x: f32, cx: &mut VisualTestContext) {
    cx.simulate_click(point(px(x), px(8.0)), Modifiers::default());
    cx.run_until_parked();
}

fn select_all(cx: &mut VisualTestContext) -> String {
    cx.simulate_mouse_down(point(px(0.5), px(8.0)), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(point(px(599.0), px(8.0)), Some(MouseButton::Left), Modifiers::default());
    cx.simulate_mouse_up(point(px(599.0), px(8.0)), MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    cx.update(TextSelection::selected_text)
}

#[gpui_kit::test]
fn mentions_and_links_are_clickable(cx: &mut TestAppContext) {
    let (resolver, _, cx) = open("<@7> [here](https://a.example) text", cx);
    click(4.0, cx);
    assert_eq!(*resolver.0.borrow(), [Target::User(7)]);
    click(300.0, cx);
    assert_eq!(resolver.0.borrow().len(), 1, "nothing beyond the text");
}

#[gpui_kit::test]
fn a_spoiler_opens_before_what_it_hides(cx: &mut TestAppContext) {
    let (resolver, _, cx) = open("||<@7> hidden||", cx);
    click(4.0, cx);
    assert!(resolver.0.borrow().is_empty());
    click(4.0, cx);
    assert_eq!(*resolver.0.borrow(), [Target::User(7)]);
}

#[gpui_kit::test]
fn copies_names_and_sources(cx: &mut TestAppContext) {
    let (_, _, cx) = open("<@7> likes <:cat:9> **a lot**", cx);
    assert_eq!(select_all(cx), "@ann likes :cat: a lot");
}
