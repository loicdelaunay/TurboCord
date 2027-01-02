//! Icons: Material Symbols Rounded, embedded one SVG at a time.
//!
//! The variable font weighs 15 MB; the outlines used here weigh a few kilobytes.
//! After adding a line to the list, run
//! `cargo run -p turbocord-ui --example export_icons --features export-icons`.

use gpui_kit::component::Icon;
use gpui_kit::{AssetSource, Pixels, Result, SharedString, Styled};
use std::borrow::Cow;

macro_rules! glyphs {
    ($($name:ident = $symbol:literal $fill:literal $file:literal,)+) => {
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
        pub enum Glyph { $($name),+ }

        impl Glyph {
            pub const ALL: &'static [Self] = &[$(Self::$name),+];

            /// Name in the Material Symbols catalogue, whether it is filled, and file name.
            pub const fn source(self) -> (&'static str, bool, &'static str) {
                match self { $(Self::$name => ($symbol, $fill == 1, $file)),+ }
            }

            /// The path the Material kit gives to the same icon, so that its own
            /// components find theirs here.
            pub const fn path(self) -> &'static str {
                match self {
                    $(Self::$name => concat!("material-symbols/rounded/", $symbol, "/", $fill, "/400/0/24.svg")),+
                }
            }

            /// The exporter cannot need the files it is about to write.
            #[cfg(feature = "export-icons")]
            const fn svg(self) -> &'static [u8] {
                b""
            }

            #[cfg(not(feature = "export-icons"))]
            const fn svg(self) -> &'static [u8] {
                match self { $(Self::$name => include_bytes!(concat!("../assets/icons/", $file, ".svg"))),+ }
            }
        }
    };
}

glyphs! {
    // Channels.
    Text = "tag" 0 "tag",
    Voice = "volume_up" 0 "volume_up",
    Announcement = "campaign" 0 "campaign",
    Forum = "forum" 0 "forum",
    Media = "photo_library" 0 "photo_library",
    Stage = "podium" 0 "podium",
    Soundboard = "library_music" 1 "library_music-fill",
    RaiseHand = "back_hand" 1 "back_hand-fill",
    // Calls.
    Mic = "mic" 1 "mic-fill",
    MicOff = "mic_off" 1 "mic_off-fill",
    Headphones = "headphones" 1 "headphones-fill",
    HeadphonesOff = "headset_off" 1 "headset_off-fill",
    Game = "videogame_asset" 1 "videogame_asset-fill",
    GameOff = "videogame_asset_off" 1 "videogame_asset_off-fill",
    VolumeOff = "volume_off" 0 "volume_off",
    CallEnd = "call_end" 1 "call_end-fill",
    Call = "call" 1 "call-fill",
    Signal = "signal_cellular_alt" 0 "signal_cellular_alt",
    Camcorder = "videocam" 1 "videocam-fill",
    CamcorderOff = "videocam_off" 1 "videocam_off-fill",
    ScreenShare = "screen_share" 1 "screen_share-fill",
    StopSharing = "stop_screen_share" 1 "stop_screen_share-fill",
    Screen = "monitor" 0 "monitor",
    Window = "web_asset" 0 "web_asset",
    Expand = "open_in_full" 0 "open_in_full",
    Fullscreen = "fullscreen" 0 "fullscreen",
    FullscreenExit = "fullscreen_exit" 0 "fullscreen_exit",
    LockOpen = "no_encryption" 0 "no_encryption",
    Thread = "comment" 0 "comment",
    Lock = "lock" 0 "lock",
    LockFill = "lock" 1 "lock-fill",
    Warning = "warning" 0 "warning",
    // Navigation.
    Direct = "chat" 1 "chat-fill",
    Friends = "group" 1 "group-fill",
    Members = "group" 0 "group",
    PersonAdd = "person_add" 0 "person_add",
    Person = "person" 0 "person",
    Explore = "explore" 0 "explore",
    Home = "home" 0 "home",
    Dns = "dns" 0 "dns",
    Inbox = "inbox" 0 "inbox",
    Search = "search" 0 "search",
    Settings = "settings" 1 "settings-fill",
    Menu = "menu" 0 "menu",
    Tab = "tab" 0 "tab",
    SplitRight = "splitscreen_right" 0 "splitscreen_right",
    SplitDown = "splitscreen_bottom" 0 "splitscreen_bottom",
    // Actions.
    Add = "add" 0 "add",
    AddCircle = "add_circle" 1 "add_circle-fill",
    Close = "close" 0 "close",
    Check = "check" 0 "check",
    CheckCircle = "check_circle" 0 "check_circle",
    More = "more_horiz" 0 "more_horiz",
    MoreVert = "more_vert" 0 "more_vert",
    Edit = "edit" 0 "edit",
    Delete = "delete" 0 "delete",
    Copy = "content_copy" 0 "content_copy",
    Link = "link" 0 "link",
    OpenNew = "open_in_new" 0 "open_in_new",
    Reply = "reply" 0 "reply",
    Forward = "forward" 0 "forward",
    AddReaction = "add_reaction" 0 "add_reaction",
    Emoji = "mood" 1 "mood-fill",
    Gif = "gif_box" 1 "gif_box-fill",
    Sticker = "sticky_note_2" 1 "sticky_note_2-fill",
    Send = "send" 1 "send-fill",
    Attach = "attach_file" 0 "attach_file",
    Upload = "upload_file" 0 "upload_file",
    Download = "download" 0 "download",
    Pin = "keep" 0 "keep",
    PinFill = "keep" 1 "keep-fill",
    Bell = "notifications" 0 "notifications",
    BellOff = "notifications_off" 0 "notifications_off",
    Visibility = "visibility" 0 "visibility",
    VisibilityOff = "visibility_off" 0 "visibility_off",
    Refresh = "refresh" 0 "refresh",
    Undo = "undo" 0 "undo",
    Logout = "logout" 0 "logout",
    MarkRead = "mark_chat_read" 0 "mark_chat_read",
    MarkUnread = "mark_chat_unread" 0 "mark_chat_unread",
    Star = "star" 0 "star",
    StarFill = "star" 1 "star-fill",
    Tune = "tune" 0 "tune",
    Compress = "compress" 0 "compress",
    Folder = "folder" 1 "folder-fill",
    Bookmark = "bookmark" 0 "bookmark",
    ZoomIn = "zoom_in" 0 "zoom_in",
    ZoomOut = "zoom_out" 0 "zoom_out",
    Poll = "ballot" 0 "ballot",
    At = "alternate_email" 0 "alternate_email",
    Sort = "sort" 0 "sort",
    GroupAdd = "group_add" 0 "group_add",
    Key = "key" 0 "key",
    Note = "edit_note" 0 "edit_note",
    // Arrows.
    ChevronRight = "chevron_right" 0 "chevron_right",
    ChevronLeft = "chevron_left" 0 "chevron_left",
    ChevronDown = "keyboard_arrow_down" 0 "keyboard_arrow_down",
    ChevronUp = "keyboard_arrow_up" 0 "keyboard_arrow_up",
    ArrowBack = "arrow_back" 0 "arrow_back",
    ArrowForward = "arrow_forward" 0 "arrow_forward",
    ArrowDown = "arrow_downward" 0 "arrow_downward",
    DropDown = "arrow_drop_down" 0 "arrow_drop_down",
    DropRight = "arrow_right" 0 "arrow_right",
    // Files.
    File = "draft" 0 "draft",
    Image = "image" 0 "image",
    ImageSearch = "image_search" 0 "image_search",
    BrokenImage = "broken_image" 0 "broken_image",
    Video = "movie" 0 "movie",
    Audio = "music_note" 0 "music_note",
    Archive = "folder_zip" 0 "folder_zip",
    Code = "code" 0 "code",
    Play = "play_arrow" 1 "play_arrow-fill",
    Pause = "pause" 1 "pause-fill",
    Stop = "stop" 1 "stop-fill",
    Previous = "skip_previous" 1 "skip_previous-fill",
    Next = "skip_next" 1 "skip_next-fill",
    Switch = "swap_horiz" 0 "swap_horiz",
    // Status and settings.
    Info = "info" 0 "info",
    Error = "error" 0 "error",
    Cancel = "cancel" 0 "cancel",
    Progress = "progress_activity" 0 "progress_activity",
    CloudOff = "cloud_off" 0 "cloud_off",
    Schedule = "schedule" 0 "schedule",
    Palette = "palette" 0 "palette",
    Density = "density_medium" 0 "density_medium",
    Extension = "extension" 0 "extension",
    Shield = "shield" 0 "shield",
    Keyboard = "keyboard" 0 "keyboard",
    KeyboardOff = "keyboard_off" 0 "keyboard_off",
    Language = "language" 0 "language",
    Translate = "translate" 0 "translate",
    Speed = "speed" 0 "speed",
    Network = "lan" 0 "lan",
    Terminal = "terminal" 0 "terminal",
    Update = "system_update_alt" 0 "system_update_alt",
    LightMode = "light_mode" 0 "light_mode",
    DarkMode = "dark_mode" 0 "dark_mode",
    Help = "help" 0 "help",
    Event = "event" 0 "event",
    Crown = "crown" 1 "crown-fill",
    // Managing guilds and accounts.
    Gavel = "gavel" 0 "gavel",
    PersonRemove = "person_remove" 0 "person_remove",
    Timer = "timer" 0 "timer",
    Webhook = "webhook" 0 "webhook",
    History = "history" 0 "history",
    Badge = "badge" 0 "badge",
    Mail = "mail" 0 "mail",
    Devices = "devices" 0 "devices",
    Block = "block" 0 "block",
    Drag = "drag_indicator" 0 "drag_indicator",
    Remove = "remove" 0 "remove",
    Place = "location_on" 0 "location_on",
    School = "school" 0 "school",
    Brush = "brush" 0 "brush",
    Sync = "sync" 0 "sync",
    SyncProblem = "sync_problem" 0 "sync_problem",
    Camera = "photo_camera" 0 "photo_camera",
    // Emoji groups.
    Nature = "pets" 0 "pets",
    Food = "restaurant" 0 "restaurant",
    Travel = "flight" 0 "flight",
    Activities = "sports_esports" 0 "sports_esports",
    Objects = "lightbulb" 0 "lightbulb",
    Symbols = "favorite" 0 "favorite",
    Flags = "flag" 0 "flag",
    Smileys = "sentiment_satisfied" 0 "sentiment_satisfied",
    HandWave = "waving_hand" 0 "waving_hand",
}

/// An icon in the colour of the surrounding text.
pub fn icon(glyph: Glyph, size: impl Into<Pixels>) -> Icon {
    Icon::default().path(SharedString::new_static(glyph.path())).size(size.into()).flex_none()
}

/// Serves the icons above, then whatever the application embeds itself.
pub struct Assets<F = ()>(pub F);

impl<F: AssetSource> AssetSource for Assets<F> {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match Glyph::ALL.iter().find(|g| g.path() == path) {
            Some(glyph) => Ok(Some(Cow::Borrowed(glyph.svg()))),
            None => self.0.load(path),
        }
    }

    fn list(&self, prefix: &str) -> Result<Vec<SharedString>> {
        self.0.list(prefix)
    }
}

#[cfg(all(test, not(feature = "export-icons")))]
mod tests {
    use super::*;
    use gpui_kit_material::icons::IconName;

    #[test]
    fn every_icon_is_an_outline() {
        for glyph in Glyph::ALL {
            let svg = std::str::from_utf8(glyph.svg()).unwrap();
            assert!(svg.starts_with("<svg") && svg.contains(" d=\"M"), "{glyph:?}");
        }
    }

    #[test]
    fn icons_of_the_material_kit_are_served() {
        for name in IconName::ALL {
            assert!(Assets(()).load(name.path()).unwrap().is_some(), "{}", name.path());
        }
        assert!(Assets(()).load("missing.svg").unwrap().is_none());
    }
}
