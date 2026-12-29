//! What plugins currently show, read by the interface at each frame.

use crate::event::{Decoration, Target};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};
use turbocord_model::Key;

const MAX_DECORATIONS: usize = 4_000;
const MAX_KEPT: usize = 2_000;

#[derive(Default)]
struct Slot {
    decorations: HashMap<Target, Arc<Decoration>>,
    /// Deleted messages left on screen, with their channel.
    kept: HashMap<Key, Key>,
}

#[derive(Default)]
pub(crate) struct Outputs(BTreeMap<String, Slot>);

pub(crate) struct Full;

impl Outputs {
    pub fn get(&self, target: &Target) -> Vec<Arc<Decoration>> {
        self.0.values().filter_map(|slot| slot.decorations.get(target).cloned()).collect()
    }

    fn slot(&mut self, plugin: &str) -> &mut Slot {
        if !self.0.contains_key(plugin) {
            self.0.insert(plugin.into(), Slot::default());
        }
        self.0.get_mut(plugin).expect("inserted above")
    }

    /// Returns whether something changed.
    pub fn decorate(&mut self, plugin: &str, target: Target, value: Option<Decoration>) -> Result<bool, Full> {
        let decorations = &mut self.slot(plugin).decorations;
        let Some(value) = value else { return Ok(decorations.remove(&target).is_some()) };
        match decorations.get(&target) {
            Some(former) if **former == value => return Ok(false),
            None if decorations.len() >= MAX_DECORATIONS => return Err(Full),
            _ => {}
        }
        decorations.insert(target, Arc::new(value));
        Ok(true)
    }

    pub fn keep(&mut self, plugin: &str, message: Key, channel: Key, value: Decoration) -> Result<(), Full> {
        if self.slot(plugin).kept.len() >= MAX_KEPT {
            return Err(Full);
        }
        self.decorate(plugin, Target::Message(message), Some(value))?;
        self.slot(plugin).kept.insert(message, channel);
        Ok(())
    }

    /// Returns the channel of the message if this plugin had kept it.
    pub fn forget(&mut self, plugin: &str, message: Key) -> Option<Key> {
        let slot = self.slot(plugin);
        let channel = slot.kept.remove(&message)?;
        slot.decorations.remove(&Target::Message(message));
        Some(channel)
    }

    /// Drops what decorates a message that left the screen.
    pub fn discard(&mut self, message: Key) {
        for slot in self.0.values_mut().filter(|slot| !slot.kept.contains_key(&message)) {
            slot.decorations.remove(&Target::Message(message));
        }
    }

    /// Everything the plugin showed: decorated targets, then kept messages.
    pub fn clear(&mut self, plugin: &str) -> (Vec<Target>, Vec<(Key, Key)>) {
        let slot = self.0.remove(plugin).unwrap_or_default();
        (slot.decorations.into_keys().collect(), slot.kept.into_iter().collect())
    }
}
