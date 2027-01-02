//! Text shown by the components, supplied by the application.

use crate::emoji::{Group, Lang};
use gpui_kit::SharedString;
use std::rc::Rc;

/// Every string the components need. The application translates them.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Label {
    // Presence.
    Online,
    Idle,
    DoNotDisturb,
    Offline,
    // Rail and channels.
    Unread,
    Mentions(u32),
    Muted,
    CreateChannel,
    /// Tooltip of the avatars of people typing, with their number.
    TypingCount(u32),
    // Tabs.
    CloseTab,
    PinnedTab,
    NewTab,
    AllTabs,
    // Messages.
    Sending,
    SendFailed,
    Retry,
    Deleted,
    NewMessages,
    React,
    OriginalDeleted,
    ShowSpoiler,
    Copy,
    SpoilerTag,
    ReactionCount(u32),
    SuperReactionCount(u32),
    // Attachments.
    Download,
    OpenImage,
    PlayVideo,
    MoreImages(u32),
    // Polls.
    Vote,
    Votes(u32),
    /// Share of the votes, from 0 to 100.
    Percent(u8),
    PollEnded,
    PollSelectSeveral,
    // Colours.
    /// Of a field for `#RRGGBB`.
    ColorCode,
    // Composer.
    Attach,
    /// A button that stays pressed while nobody is told that we type.
    HideTyping,
    Translate,
    Gif,
    Sticker,
    Emoji,
    RecordVoice,
    Send,
    RemoveAttachment,
    EditAttachment,
    LightenAttachment,
    /// Whether the person answered is notified.
    ReplyPing(bool),
    Switch(bool),
    ReplyingTo(SharedString),
    EditingMessage,
    Cancel,
    // Picker.
    SearchEmoji,
    EmojiGroup(Group),
    FrequentlyUsed,
    NoResults,
    SkinTone(u8),
    // Panels, dialogs and pages.
    Clear,
    Close,
    Dismiss,
    DragHandle,
    Loading,
    Results(u32),
    // Network inspector.
    ColumnTime,
    ColumnKind,
    ColumnTarget,
    ColumnStatus,
    ColumnDuration,
    ColumnSize,
    // Performance overlay.
    FramesPerSecond,
    FrameTime,
    ImageCache,
}

/// Translates [`Label`]s into one language.
#[derive(Clone)]
pub struct Strings {
    lang: Lang,
    get: Rc<dyn Fn(Label) -> SharedString>,
}

impl Strings {
    /// `lang` selects the emoji names; `get` is called while rendering and must be quick.
    pub fn new(lang: Lang, get: impl Fn(Label) -> SharedString + 'static) -> Self {
        Self { lang, get: Rc::new(get) }
    }

    /// Shows the names of the labels, for tests.
    pub fn keys() -> Self {
        Self::new(Lang::English, |label| format!("{label:?}").into())
    }

    pub fn lang(&self) -> Lang {
        self.lang
    }

    pub fn get(&self, label: Label) -> SharedString {
        (self.get)(label)
    }
}
