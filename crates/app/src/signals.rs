//! What one part of the window did that others may want to know, when no server
//! says it: a kind of value is announced, and whoever follows that kind hears it.

use gpui_kit::{App, AppContext, Context, Entity, EventEmitter, Global, Subscription};
use std::marker::PhantomData;

struct Signal<E>(PhantomData<E>);

impl<E: 'static> EventEmitter<E> for Signal<E> {}

struct Holder<E: 'static>(Entity<Signal<E>>);

impl<E: 'static> Global for Holder<E> {}

fn signal<E: 'static>(cx: &mut App) -> Entity<Signal<E>> {
    if !cx.has_global::<Holder<E>>() {
        let signal = cx.new(|_| Signal(PhantomData));
        cx.set_global(Holder::<E>(signal));
    }
    cx.global::<Holder<E>>().0.clone()
}

pub fn tell<E: 'static>(what: E, cx: &mut App) {
    signal::<E>(cx).update(cx, |_, cx| cx.emit(what));
}

pub fn follow<T: 'static, E: 'static>(
    cx: &mut Context<T>,
    mut f: impl FnMut(&mut T, &E, &mut Context<T>) + 'static,
) -> Subscription {
    let signal = signal::<E>(cx);
    cx.subscribe(&signal, move |this, _, what: &E, cx| f(this, what, cx))
}
