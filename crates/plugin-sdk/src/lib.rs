//! Write TurboCord plugins in Rust.
//!
//! ```ignore
//! use turbocord_plugin_sdk::*;
//!
//! #[derive(Default)]
//! struct Hello;
//!
//! impl Plugin for Hello {
//!     fn on_event(&mut self, event: Event) {
//!         if let Event::Command(command) = event {
//!             let _ = command.reply(&format!("Hello {}", command.arguments));
//!         }
//!     }
//! }
//!
//! export_plugin!(Hello);
//! ```
//!
//! A plugin has no clock, network or disk of its own: everything goes through
//! the functions of this crate, which fail with [`Error::PermissionDenied`] when
//! `plugin.toml` does not declare the matching permission. See `docs/PLUGINS.md`.

#[doc(hidden)]
#[allow(unsafe_code, clippy::all)]
pub mod bindings {
    wit_bindgen::generate!({
        path: "../../wit",
        world: "plugin",
        additional_derives: [PartialEq, Eq, Hash],
        pub_export_macro: true,
        export_macro_name: "export_bindings",
        default_bindings_module: "turbocord_plugin_sdk::bindings",
    });
}

pub use bindings::turbocord::plugin::host::{
    decorate, fetch, forget_message, language, log, notify, now, send_message, set_timer, setting, show_local_message,
    storage_get, storage_keys, storage_set, toast,
};
pub use bindings::turbocord::plugin::types::*;

/// A plugin. It is created again, with nothing in memory, after a crash.
pub trait Plugin: Default + 'static {
    /// Called once, before any event.
    fn init(&mut self) {}

    /// Something happened that a permission of the plugin covers.
    fn on_event(&mut self, event: Event);

    /// `messages.deleted`: a message is about to disappear. The answer is
    /// awaited for a few milliseconds only.
    fn on_delete(&mut self, _deletion: Deletion) -> DeleteDecision {
        DeleteDecision::Remove
    }
}

/// Makes a type the plugin of this crate, which must be a `cdylib`.
#[macro_export]
macro_rules! export_plugin {
    ($plugin:ty) => {
        ::std::thread_local! {
            static PLUGIN: ::std::cell::RefCell<$plugin> = ::std::cell::RefCell::default();
        }

        struct TurbocordPlugin;

        impl $crate::bindings::Guest for TurbocordPlugin {
            fn init() {
                $crate::report_panics();
                PLUGIN.with_borrow_mut(<$plugin as $crate::Plugin>::init)
            }

            fn on_event(event: $crate::Event) {
                PLUGIN.with_borrow_mut(|plugin| $crate::Plugin::on_event(plugin, event))
            }

            fn on_delete(deletion: $crate::Deletion) -> $crate::DeleteDecision {
                PLUGIN.with_borrow_mut(|plugin| $crate::Plugin::on_delete(plugin, deletion))
            }
        }

        $crate::bindings::export_bindings!(TurbocordPlugin with_types_in $crate::bindings);
    };
}

/// Without this a panic would only show up as an `unreachable` instruction.
#[doc(hidden)]
pub fn report_panics() {
    std::panic::set_hook(Box::new(|info| log(Level::Error, &info.to_string())));
}

impl Command {
    /// Answers with a message only the user sees. Needs `commands`.
    pub fn reply(&self, text: &str) -> Result<(), Error> {
        show_local_message(self.channel, text)
    }

    /// Sends a message as the user, in the channel of the command. Works once
    /// per command, within 30 seconds. Needs `messages.send`.
    pub fn send(&self, text: &str) -> Result<(), Error> {
        send_message(self.channel, text, self.activation)
    }
}

impl Default for Decoration {
    fn default() -> Self {
        Self { color: Color::Neutral, avatars: Vec::new(), badge: None, lines: Vec::new(), tooltip: None }
    }
}

impl Label {
    pub fn text(text: impl Into<String>) -> Self {
        Self { text: text.into(), time: None }
    }

    /// `time`, in milliseconds since the Unix epoch, is written after the text.
    pub fn at(text: impl Into<String>, time: u64) -> Self {
        Self { text: text.into(), time: Some(time) }
    }
}

/// Picks the text in the language of the application.
pub fn tr<'a>(fr: &'a str, en: &'a str) -> &'a str {
    if language() == "fr" { fr } else { en }
}

/// Value of a `bool` setting; `false` if the manifest has none by that name.
pub fn bool_setting(key: &str) -> bool {
    matches!(setting(key), Some(Value::Bool(true)))
}

/// Value of a `number` setting; 0 if the manifest has none by that name.
pub fn number_setting(key: &str) -> i64 {
    if let Some(Value::Number(n)) = setting(key) { n } else { 0 }
}

/// Value of a `text` or `choice` setting; empty if the manifest has none by that name.
pub fn text_setting(key: &str) -> String {
    if let Some(Value::Text(text)) = setting(key) { text } else { String::new() }
}
