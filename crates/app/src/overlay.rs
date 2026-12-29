//! What appears over the window: menus, pop-ups, dialogs, short messages.
//!
//! None of them has to be declared here. A menu is a function giving its
//! entries; anything else is a view that draws itself and calls [`close`]:
//!
//! ```ignore
//! overlay::menu(at, window, cx, |window, cx| vec![MenuEntry::new("Copy", |window, cx| ..)]);
//! overlay::popup(cx.new(|cx| Pins::new(channel, cx)), at, Anchor::TopRight, window, cx);
//! overlay::dialog(cx.new(|cx| CreateGuild::new(window, cx)), window, cx);
//! ```

use crate::shared::AppExt;
use gpui_kit::{base::input::InputState, prelude::*, *};
use gpui_kit_material::components::SnackbarDuration;
use std::rc::Rc;
use turbocord_ui::overlay::{Menu, MenuEntry, at_the_bottom, confirm_dialog, popup_at, snackbar};

type Entries = Rc<dyn Fn(&mut Window, &mut App) -> Vec<MenuEntry>>;
type Header = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;
type Run = Rc<dyn Fn(&mut Window, &mut App)>;

enum Overlay {
    Menu {
        at: Point<Pixels>,
        /// The corner of the menu that goes there.
        anchor: Anchor,
        entries: Entries,
        header: Option<Header>,
    },
    Popup {
        at: Point<Pixels>,
        anchor: Anchor,
        view: AnyView,
    },
    /// A Material dialog.
    Dialog(AnyView),
    /// Anything else that covers the window by itself.
    Cover(AnyView),
}

struct Layer {
    id: usize,
    overlay: Overlay,
    /// What had the keyboard, to give it back.
    focus: Option<FocusHandle>,
}

#[derive(Clone)]
struct Toast {
    id: usize,
    text: SharedString,
    /// Something to do about it, such as undoing.
    action: Option<(SharedString, Run)>,
}

#[derive(Default)]
pub struct Overlays {
    /// The last one is on top.
    layers: Vec<Layer>,
    toast: Option<Toast>,
    next: usize,
}

fn overlays(cx: &App) -> Option<Entity<Overlays>> {
    cx.shared().window.as_ref().map(|w| w.overlays.clone())
}

fn open(overlay: Overlay, window: &mut Window, cx: &mut App) {
    let Some(overlays) = overlays(cx) else { return };
    let focus = window.focused(cx);
    overlays.update(cx, |this, cx| {
        this.next += 1;
        this.layers.push(Layer { id: this.next, overlay, focus });
        cx.notify();
    });
    hide_tooltip(window);
}

/// A tooltip only looks at the pointer when it moves, and would come over what was
/// just opened.
pub fn hide_tooltip(window: &mut Window) {
    window.on_next_frame(|window, _| {
        window.on_next_frame(|window, cx| {
            let still = MouseMoveEvent {
                position: window.mouse_position(),
                modifiers: window.modifiers(),
                ..Default::default()
            };
            window.dispatch_event(PlatformInput::MouseMove(still), cx);
        });
    });
}

/// A context menu. `entries` is called each time the menu is drawn.
pub fn menu(
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
    entries: impl Fn(&mut Window, &mut App) -> Vec<MenuEntry> + 'static,
) {
    open(Overlay::Menu { at, anchor: Anchor::TopLeft, entries: Rc::new(entries), header: None }, window, cx);
}

/// A menu that opens upwards, for the buttons at the bottom.
pub fn menu_above(
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
    entries: impl Fn(&mut Window, &mut App) -> Vec<MenuEntry> + 'static,
) {
    open(Overlay::Menu { at, anchor: Anchor::BottomLeft, entries: Rc::new(entries), header: None }, window, cx);
}

/// A context menu with something above its entries.
pub fn menu_with(
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
    header: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
    entries: impl Fn(&mut Window, &mut App) -> Vec<MenuEntry> + 'static,
) {
    let (entries, header) = (Rc::new(entries), Some(Rc::new(header) as Header));
    open(Overlay::Menu { at, anchor: Anchor::TopLeft, entries, header }, window, cx);
}

/// A view next to `at`, closed by a press outside or Escape.
pub fn popup(view: impl Into<AnyView>, at: Point<Pixels>, anchor: Anchor, window: &mut Window, cx: &mut App) {
    open(Overlay::Popup { at, anchor, view: view.into() }, window, cx);
}

/// A view that draws a Material dialog. One that covers the window by itself is a [`cover`].
pub fn dialog(view: impl Into<AnyView>, window: &mut Window, cx: &mut App) {
    open(Overlay::Dialog(view.into()), window, cx);
}

/// A view that fills the window without being a Material dialog.
pub fn cover(view: impl Into<AnyView>, window: &mut Window, cx: &mut App) {
    open(Overlay::Cover(view.into()), window, cx);
}

/// Gives the keyboard to a field of a dialog just opened. The dialog takes it
/// for itself when it is first drawn: this comes after. What the field already
/// holds is selected: typing replaces it, an arrow keeps it.
pub fn focus_field(field: &Entity<InputState>, window: &mut Window) {
    let field = field.clone();
    after_dialog(window, move |window, cx| {
        field.update(cx, |field, cx| {
            field.focus(window, cx);
            field.select_all(window, cx);
        });
    });
}

/// The same for the button that confirms, which Enter then presses.
pub fn focus_button(button: &FocusHandle, window: &mut Window) {
    let button = button.clone();
    after_dialog(window, move |window, cx| window.focus(&button, cx));
}

#[cfg(not(test))]
fn after_dialog(window: &mut Window, run: impl FnOnce(&mut Window, &mut App) + 'static) {
    window.on_next_frame(move |window, _| window.on_next_frame(run));
}

#[cfg(test)]
fn after_dialog(_: &mut Window, run: impl FnOnce(&mut Window, &mut App) + 'static) {
    crate::testing::on_next_frames(run);
}

/// Closes what is on top. Returns whether there was anything.
pub fn close(window: &mut Window, cx: &mut App) -> bool {
    let layer = overlays(cx).and_then(|o| {
        o.update(cx, |this, cx| {
            cx.notify();
            this.layers.pop()
        })
    });
    let Some(layer) = layer else { return false };
    if is_open(cx) {
        if let Some(focus) = &layer.focus {
            window.focus(focus, cx);
        }
    } else {
        // Later: the shell may be what closes it.
        window.defer(cx, move |window, cx| {
            crate::shell::with_shell(window, cx, |shell, window, cx| shell.regain_focus(layer.focus, window, cx));
        });
    }
    true
}

pub fn is_open(cx: &App) -> bool {
    overlays(cx).is_some_and(|o| !o.read(cx).layers.is_empty())
}

/// A short message at the bottom, which leaves by itself.
pub fn toast(text: impl Into<SharedString>, cx: &mut App) {
    show_toast(text.into(), None, cx);
}

/// The message on screen.
#[cfg(test)]
pub fn said(cx: &App) -> Option<SharedString> {
    overlays(cx)?.read(cx).toast.as_ref().map(|toast| toast.text.clone())
}

/// The same with a button. It stays longer: ten seconds, more under the pointer.
pub fn toast_with(
    text: impl Into<SharedString>,
    label: impl Into<SharedString>,
    cx: &mut App,
    run: impl Fn(&mut Window, &mut App) + 'static,
) {
    show_toast(text.into(), Some((label.into(), Rc::new(run))), cx);
}

fn show_toast(text: SharedString, action: Option<(SharedString, Run)>, cx: &mut App) {
    let Some(overlays) = overlays(cx) else { return };
    overlays.update(cx, |this, cx| {
        this.next += 1;
        this.toast = Some(Toast { id: this.next, text, action });
        cx.notify();
    });
}

/// A question before something that matters.
pub struct Confirm {
    pub title: SharedString,
    pub text: SharedString,
    pub action: SharedString,
    pub danger: bool,
}

struct ConfirmView {
    question: Confirm,
    run: Run,
    /// Of the button that confirms, for Enter.
    focus: FocusHandle,
}

impl Render for ConfirmView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (q, run) = (&self.question, self.run.clone());
        confirm_dialog(
            "confirm",
            q.title.clone(),
            q.text.clone(),
            (q.action.clone(), q.danger, &self.focus),
            move |window, cx| {
                close(window, cx);
                run(window, cx);
            },
            |window, cx| _ = close(window, cx),
            cx,
        )
    }
}

pub fn confirm(question: Confirm, window: &mut Window, cx: &mut App, run: impl Fn(&mut Window, &mut App) + 'static) {
    let focus = cx.focus_handle();
    let view = cx.new(|_| ConfirmView { question, run: Rc::new(run), focus: focus.clone() });
    dialog(view, window, cx);
    focus_button(&focus, window);
}

/// Paints what is at `index` over the layers before it. Material dialogs all paint at
/// 1010, whatever is around them: a layer goes under or over them as a whole.
fn paint_order(index: usize, last_dialog: Option<usize>) -> usize {
    match last_dialog {
        Some(dialog) if index < dialog => 500 + index,
        _ => 2000 + index,
    }
}

/// Material dialogs defer themselves inside the layer that holds them, and GPUI places
/// what is deferred twice after everything deferred once: the pointer would find the
/// dialog before a menu painted over it. Every layer is deferred as many times as they are.
fn as_deep_as_a_dialog(layer: Deferred, index: usize, last_dialog: Option<usize>) -> AnyElement {
    deferred(layer.with_priority(paint_order(index, last_dialog))).with_priority(index).into_any_element()
}

impl Render for Overlays {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dismiss = |window: &mut Window, cx: &mut App| _ = close(window, cx);
        let last_dialog = self.layers.iter().rposition(|l| matches!(l.overlay, Overlay::Dialog(_)));
        let layers: Vec<_> = self
            .layers
            .iter()
            .enumerate()
            .map(|(i, layer)| match &layer.overlay {
                Overlay::Menu { at, anchor, entries, header } => {
                    let menu = Menu::new(("menu", layer.id), entries(window, cx), dismiss);
                    let menu = match header {
                        Some(header) => menu.header(header(window, cx)),
                        None => menu,
                    };
                    as_deep_as_a_dialog(menu.at_corner(*at, *anchor), i, last_dialog)
                }
                Overlay::Popup { at, anchor, view } => {
                    as_deep_as_a_dialog(popup_at(*at, *anchor, view.clone(), dismiss), i, last_dialog)
                }
                Overlay::Cover(view) => {
                    as_deep_as_a_dialog(deferred(div().absolute().inset_0().child(view.clone())), i, last_dialog)
                }
                Overlay::Dialog(view) => {
                    deferred(div().absolute().inset_0().child(view.clone())).with_priority(i).into_any_element()
                }
            })
            .collect();
        let toast = self.toast.clone().map(|Toast { id, text, action }| {
            let this = cx.weak_entity();
            let gone = move |cx: &mut App| {
                let _ = this.update(cx, |this, cx| {
                    if this.toast.as_ref().is_some_and(|t| t.id == id) {
                        this.toast = None;
                        cx.notify();
                    }
                });
            };
            let bar = snackbar(("toast", id), text, {
                let gone = gone.clone();
                move |_, cx| gone(cx)
            });
            let bar = match action {
                Some((label, run)) => bar.duration(SnackbarDuration::Long).action(label, move |_, window, cx| {
                    gone(cx);
                    run(window, cx);
                }),
                None => bar,
            };
            deferred(at_the_bottom(bar)).with_priority(usize::MAX / 4)
        });
        // Nothing below reacts any more: no tooltip comes over a menu.
        let shield = (!self.layers.is_empty()).then(|| div().absolute().inset_0().occlude());
        div().absolute().inset_0().children(shield).children(layers).children(toast)
    }
}

#[cfg(test)]
mod tests {
    // Not the one of GPUI, which its own attribute would find.
    use super::*;
    use crate::testing;
    use core::prelude::v1::test;
    use std::cell::RefCell;

    type Log = Rc<RefCell<Vec<&'static str>>>;

    fn say(log: &Log, what: &'static str) -> impl Fn(&mut Window, &mut App) + use<> {
        let log = log.clone();
        move |_, _| log.borrow_mut().push(what)
    }

    /// A dialog that is little more than its button.
    struct Ask(Log);

    impl Render for Ask {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let pressed = say(&self.0, "dialog");
            let ban = div().id("ban").debug_selector(|| "ban".into()).w_full().h(px(200.0));
            turbocord_ui::overlay::dialog("ask", "Ban", |_, _| ())
                .content(ban.on_click(move |_, window, cx| pressed(window, cx)))
        }
    }

    /// Fills the window, or a part of it.
    struct Sheet(Log, &'static str, Option<f32>);

    impl Render for Sheet {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let pressed = say(&self.0, self.1);
            let sheet = div().id(self.1).occlude().on_click(move |_, window, cx| pressed(window, cx));
            match self.2 {
                Some(side) => sheet.size(px(side)),
                None => sheet.size_full(),
            }
        }
    }

    #[gpui_kit::test]
    fn what_opens_over_a_dialog_has_the_pointer(cx: &mut TestAppContext) {
        let log = Log::default();
        let cx = testing::window(cx);
        let ask = cx.new(|_| Ask(log.clone()));
        cx.update(|window, cx| dialog(ask, window, cx));
        cx.run_until_parked();
        let at = cx.debug_bounds("ban").expect("the button is drawn").center();
        testing::click(at, cx);
        assert_eq!(log.take(), ["dialog"]);

        let inside = at + point(px(30.0), px(20.0));
        let chosen = log.clone();
        cx.update(|window, cx| menu(at, window, cx, move |_, _| vec![MenuEntry::new("12 h", say(&chosen, "menu"))]));
        testing::click(inside, cx);
        assert_eq!(log.take(), ["menu"], "and not what is below");

        let sheet = cx.new(|_| Sheet(log.clone(), "popup", Some(100.0)));
        cx.update(|window, cx| popup(sheet, at, Anchor::TopLeft, window, cx));
        testing::click(inside, cx);
        assert_eq!(log.take(), ["popup"]);
        cx.update(close);

        let sheet = cx.new(|_| Sheet(log.clone(), "cover", None));
        cx.update(|window, cx| cover(sheet, window, cx));
        testing::click(inside, cx);
        assert_eq!(log.take(), ["cover"]);

        // The other way round: a dialog opened from any of them has it back.
        let ask = cx.new(|_| Ask(log.clone()));
        cx.update(|window, cx| dialog(ask, window, cx));
        testing::click(at, cx);
        assert_eq!(log.take(), ["dialog"]);
    }

    #[test]
    fn layers_are_painted_around_the_dialogs() {
        // Where Material dialogs paint themselves.
        const DIALOG: usize = 1010;
        assert!(paint_order(0, None) < paint_order(1, None));
        assert!(paint_order(0, Some(2)) < paint_order(1, Some(2)));
        assert!(paint_order(1, Some(2)) < DIALOG, "a pop-up from which a dialog was opened");
        assert!(paint_order(3, Some(2)) > DIALOG, "a menu of this dialog");
    }
}
