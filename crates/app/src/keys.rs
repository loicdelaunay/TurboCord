//! Keyboard shortcuts: Discord's own, plus those of the tabs, which are a browser's,
//! and those of the panes, which are an editor's.

use gpui_kit::{App, KeyBinding, actions};

actions!(
    turbocord,
    [
        NewTab,
        CloseTab,
        ReopenTab,
        NextTab,
        PreviousTab,
        SplitRight,
        SplitDown,
        ClosePane,
        FocusLeft,
        FocusRight,
        FocusUp,
        FocusDown,
        GoBack,
        GoForward,
        PreviousChannel,
        NextChannel,
        PreviousUnread,
        NextUnread,
        PreviousGuild,
        NextGuild,
        ToggleMembers,
        OpenSettings,
        OpenEmoji,
        OpenGifs,
        OpenStickers,
        OpenPins,
        OpenSearch,
        ToggleInbox,
        AttachFiles,
        Escape,
        MarkGuildRead,
        ToggleTools,
        TogglePerformance,
        Quit,
        ScrollUp,
        ScrollDown,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        // In the message field; each gives way to the field when it does not apply.
        EditLast,
        PasteFiles,
        CancelMode,
        MoveDown,
        Complete,
        FocusMessages,
        // In the list of messages.
        LeaveMessages,
        // In the viewer.
        SavePicture,
        // In the search of everything.
        NextKind,
        PreviousKind,
        // In a call, and for the next one.
        ToggleMicrophone,
        ToggleSound,
        AnswerCall,
        StartCall,
        // Windows over the others.
        QuickSwitch,
        ShowShortcuts,
    ]
);

/// The whole window, and a text field inside it.
pub const WINDOW: &str = "TurboCord";
pub const COMPOSER: &str = "Composer";
/// The list of messages, when it has the keyboard: its keys are letters, see
/// `chat::Messages`.
pub const MESSAGES: &str = "Messages";
/// The search of everything.
pub const FINDER: &str = "Finder";
/// A picture over the window.
pub const VIEWER: &str = "Viewer";

/// Command on macOS and Control elsewhere.
macro_rules! command {
    ($keys:literal) => {
        if cfg!(target_os = "macos") { concat!("cmd-", $keys) } else { concat!("ctrl-", $keys) }
    };
}

/// From a pane to another. Alt+Shift with the arrows up and down is Discord's, and
/// desktops take Ctrl+Alt with the others; on macOS Option+Shift selects words.
macro_rules! toward {
    ($keys:literal) => {
        if cfg!(target_os = "macos") { concat!("cmd-alt-", $keys) } else { concat!("alt-shift-", $keys) }
    };
}

fn bindings() -> Vec<KeyBinding> {
    let mut all = Vec::new();
    // Text fields use some of these keys for themselves: ours win there too.
    let inside = format!("{WINDOW} > Input");
    macro_rules! everywhere {
        ($($keys:expr => $action:ident,)+) => { $(
            all.push(KeyBinding::new($keys, $action, Some(WINDOW)));
            all.push(KeyBinding::new($keys, $action, Some(&inside)));
        )+ };
    }
    everywhere! {
        command!("t") => NewTab,
        command!("w") => CloseTab,
        command!("shift-t") => ReopenTab,
        "ctrl-tab" => NextTab,
        "ctrl-shift-tab" => PreviousTab,
        "ctrl-pagedown" => NextTab,
        "ctrl-pageup" => PreviousTab,
        command!("\\") => SplitRight,
        command!("shift-\\") => SplitDown,
        // With the key as it is typed: Shift makes it another one.
        command!("|") => SplitDown,
        command!("shift-|") => SplitDown,
        command!("shift-w") => ClosePane,
        toward!("left") => FocusLeft,
        toward!("right") => FocusRight,
        toward!("pageup") => FocusUp,
        toward!("pagedown") => FocusDown,
        "alt-left" => GoBack,
        "alt-right" => GoForward,
        "alt-up" => PreviousChannel,
        "alt-down" => NextChannel,
        "alt-shift-up" => PreviousUnread,
        "alt-shift-down" => NextUnread,
        command!("alt-up") => PreviousGuild,
        command!("alt-down") => NextGuild,
        command!("u") => ToggleMembers,
        command!(",") => OpenSettings,
        command!("e") => OpenEmoji,
        command!("p") => OpenPins,
        command!("f") => OpenSearch,
        command!("i") => ToggleInbox,
        command!("shift-u") => AttachFiles,
        command!("k") => QuickSwitch,
        command!("/") => ShowShortcuts,
        command!("g") => OpenGifs,
        command!("s") => OpenStickers,
        "shift-escape" => MarkGuildRead,
        command!("shift-m") => ToggleMicrophone,
        command!("shift-d") => ToggleSound,
        // Gives way to the field when nobody calls.
        command!("enter") => AnswerCall,
        command!("'") => StartCall,
        command!("shift-i") => ToggleTools,
        command!("shift-p") => TogglePerformance,
        command!("q") => Quit,
        command!("=") => ZoomIn,
        command!("+") => ZoomIn,
        command!("-") => ZoomOut,
        command!("0") => ZoomReset,
    }
    all.push(KeyBinding::new("escape", Escape, Some(WINDOW)));
    all.push(KeyBinding::new("pageup", ScrollUp, Some(WINDOW)));
    all.push(KeyBinding::new("pagedown", ScrollDown, Some(WINDOW)));
    let composer = format!("{COMPOSER} > Input");
    all.push(KeyBinding::new("up", EditLast, Some(&composer)));
    all.push(KeyBinding::new(command!("v"), PasteFiles, Some(&composer)));
    all.push(KeyBinding::new("shift-insert", PasteFiles, Some(&composer)));
    all.push(KeyBinding::new("escape", CancelMode, Some(&composer)));
    all.push(KeyBinding::new("down", MoveDown, Some(&composer)));
    all.push(KeyBinding::new("tab", Complete, Some(&composer)));
    all.push(KeyBinding::new("shift-tab", FocusMessages, Some(&composer)));
    all.push(KeyBinding::new("pageup", ScrollUp, Some(&composer)));
    all.push(KeyBinding::new("pagedown", ScrollDown, Some(&composer)));
    let finder = format!("{FINDER} > Input");
    all.push(KeyBinding::new("tab", NextKind, Some(&finder)));
    all.push(KeyBinding::new("shift-tab", PreviousKind, Some(&finder)));
    // Without this one, Escape would be the one of the whole window.
    all.push(KeyBinding::new("escape", LeaveMessages, Some(MESSAGES)));
    all.push(KeyBinding::new(command!("s"), SavePicture, Some(VIEWER)));
    all
}

pub fn init(cx: &mut App) {
    cx.bind_keys(bindings());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn no_key_does_two_things() {
        let mut seen = HashMap::new();
        for binding in bindings() {
            let keys: Vec<_> = binding.keystrokes().iter().map(|k| format!("{:?}", k.inner())).collect();
            let place = binding.predicate().map(|p| p.to_string());
            let former = seen.insert((keys.join(" "), place), binding.action().name());
            assert_eq!(former, None, "{keys:?} was already {former:?}");
        }
    }
}
