//! From the core to the screen: one task receives what changed, and each view
//! says which changes concern it.

use crate::{notices, shared::AppExt};
use gpui_kit::{App, AsyncApp, Context, EventEmitter, Subscription};
use std::{collections::HashSet, sync::Arc};
use turbocord_core::{Change, ChangeReceiver, InstanceId, Key};

/// Emits every batch of changes. Use [`follow`].
pub struct Hub;

#[derive(Clone)]
pub struct Batch(Arc<HashSet<Change>>);

impl EventEmitter<Batch> for Hub {}

impl Batch {
    pub fn has(&self, change: Change) -> bool {
        self.0.contains(&change)
    }

    pub fn any(&self, f: impl Fn(&Change) -> bool) -> bool {
        self.0.iter().any(f)
    }

    /// Accounts were added, removed, renamed, or their connection changed.
    pub fn instances(&self) -> bool {
        self.any(|c| matches!(c, Change::Instances | Change::Connection(_)))
    }

    pub fn connection(&self, instance: InstanceId) -> bool {
        self.has(Change::Instances) || self.has(Change::Connection(instance))
    }

    /// Anything that can change how people of a guild are named or coloured.
    pub fn names(&self, guild: Option<Key>) -> bool {
        self.has(Change::Relationships)
            || guild.is_some_and(|g| self.has(Change::Guild(g)) || self.has(Change::Members(g)))
    }
}

/// Lets a view react to the changes of the core. Test the batch first: most of
/// them are about something else.
pub fn follow<T: 'static>(
    cx: &mut Context<T>,
    mut f: impl FnMut(&mut T, &Batch, &mut Context<T>) + 'static,
) -> Subscription {
    let hub = cx.hub();
    cx.subscribe(&hub, move |this, _, batch: &Batch, cx| f(this, batch, cx))
}

/// Sleeps until something changes; the core merges what happens meanwhile.
pub fn pump(mut changes: ChangeReceiver, cx: &App) {
    cx.spawn(async move |cx: &mut AsyncApp| {
        while let Some(changes) = changes.recv().await {
            cx.update(|cx| {
                if !changes.set.is_empty() {
                    let batch = Batch(Arc::new(changes.set));
                    cx.hub().update(cx, |_, cx| cx.emit(batch));
                }
                for notice in changes.notices {
                    notices::received(notice, cx);
                }
            });
        }
    })
    .detach();
}
