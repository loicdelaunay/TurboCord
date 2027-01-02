//! Attachments made lighter before they leave.

use super::*;
use gpui_kit::{ClipboardEntry, ClipboardItem, ExternalPaths};
use std::path::PathBuf;
use turbocord_core::Lighten;
use turbocord_shrink::Kind;

/// What nothing makes lighter without a loss.
fn noise(width: u32, height: u32) -> image::RgbImage {
    let mut seed = 9u32;
    image::RgbImage::from_fn(width, height, |x, y| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        image::Rgb([(seed >> 24) as u8, (x / 4) as u8, (y / 4) as u8])
    })
}

impl App<'_> {
    fn photograph(&self, name: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        noise(1000, 800).save(&path).unwrap();
        path
    }

    /// As if it had been dropped on the conversation.
    fn give(&mut self, files: Vec<PathBuf>) {
        let entries = vec![ClipboardEntry::ExternalPaths(ExternalPaths(files.into()))];
        self.cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem { entries }));
        self.press("ctrl-v");
        self.settle();
    }

    /// The name and the size of each file, and whether it is being made lighter.
    fn files(&mut self) -> Vec<(String, u64, bool)> {
        let (shell, pane) = (self.shell.clone(), self.pane());
        self.cx.update(|_, cx| {
            let composer = shell.read(cx).pane(pane).unwrap().read(cx).composer().clone();
            composer.update(cx, |composer, _| {
                let about = |f: &mut crate::chat::Pending| (f.name().to_owned(), f.size(), f.is_working());
                composer.files().iter_mut().map(about).collect()
            })
        })
    }

    fn worked(&mut self) -> Vec<(String, u64, bool)> {
        until(|| {
            self.cx.executor().advance_clock(Duration::from_millis(200));
            self.settle();
            !self.files().is_empty() && self.files().iter().all(|(.., working)| !working)
        });
        self.files()
    }

    fn lighten(&mut self, when: Lighten, all: bool) {
        self.core.update_settings(|s| (s.chat.lighten, s.chat.lighten_all) = (when, all));
        self.settle();
    }
}

#[gpui_kit::test]
fn a_heavy_file_is_made_lighter_as_one_likes(cx: &mut TestAppContext) {
    let (mut app, [_, right]) = App::side_by_side(cx);
    let photograph = app.photograph("beach.png");
    let heavy = photograph.metadata().unwrap().len();

    // Light enough for this server: nothing is asked.
    app.give(vec![photograph.clone()]);
    assert!(app.bounds("lighten-go").is_none());
    assert_eq!(app.files(), [("beach.png".into(), heavy, false)]);
    app.forget_files();

    // Asked for every one of them, then left as it is.
    app.lighten(Lighten::Ask, true);
    app.give(vec![photograph.clone()]);
    assert!(app.bounds("lighten-go").is_some());
    app.press_on("lighten-keep");
    assert!(app.bounds("lighten-go").is_none());
    assert_eq!(app.files(), [("beach.png".into(), heavy, false)]);
    app.forget_files();

    app.give(vec![photograph.clone()]);
    app.press_on("lighten-go");
    let files = app.worked();
    assert_eq!(files[0].0, "beach.webp");
    assert!(files[0].1 < heavy / 2, "{files:?} of {heavy}");
    assert!(photograph.exists(), "the file itself is left alone");

    // Never, then always.
    app.forget_files();
    app.lighten(Lighten::Never, true);
    app.give(vec![photograph.clone()]);
    assert!(app.bounds("lighten-go").is_none() && app.files()[0].1 == heavy);
    app.forget_files();
    app.lighten(Lighten::Automatic, true);
    app.give(vec![photograph, app.dir.path().join("none.png")]);
    assert!(app.bounds("lighten-go").is_none());
    // It does not leave before it is ready.
    app.press("enter");
    assert_eq!(app.worked()[0].0, "beach.webp");
    app.press("enter");
    let second = app.channels[1];
    app.until(|s| {
        let sent =
            |m: &turbocord_model::Message| m.attachments.iter().any(|a| a.filename == "beach.webp" && a.size > 0);
        s.messages(second).is_some_and(|w| w.iter().any(|i| !i.is_pending() && sent(&i.message)))
    });
    assert_eq!(app.field(right).1, 0);
}

#[gpui_kit::test]
fn a_lighter_file_follows_its_conversation(cx: &mut TestAppContext) {
    let (mut app, _) = App::side_by_side(cx);
    let [first, second] = app.channels;
    app.lighten(Lighten::Automatic, true);
    let photograph = app.photograph("beach.png");
    let heavy = photograph.metadata().unwrap().len();
    app.give(vec![photograph]);
    // It goes on while another conversation is there, and is found again with its own.
    app.core.go(Location::Channel(first));
    app.settle();
    app.core.go(Location::Channel(second));
    app.settle();
    let files = app.worked();
    assert!(files[0].0 == "beach.webp" && files[0].1 < heavy, "{files:?}");
    // Back to what it was, and lighter again from there.
    let id = app.with_first(|file| {
        assert!(file.is_lighter() && file.kind() == Some(Kind::Picture) && file.whole_size() == heavy);
        file.restore();
        assert!(!file.is_lighter());
        file.id
    });
    assert_eq!(app.files(), [("beach.png".into(), heavy, false)]);
    // Removed, it stops what was going on, and nothing comes back.
    let control = app.with_first(|file| {
        assert_eq!(file.id, id);
        file.begin().unwrap().2
    });
    assert!(!control.is_stopped());
    app.forget_files();
    assert!(control.is_stopped() && app.files().is_empty());
}

impl App<'_> {
    fn with_first<R>(&mut self, f: impl FnOnce(&mut crate::chat::Pending) -> R) -> R {
        let (shell, pane) = (self.shell.clone(), self.pane());
        self.cx.update(|_, cx| {
            let composer = shell.read(cx).pane(pane).unwrap().read(cx).composer().clone();
            composer.update(cx, |composer, _| f(&mut composer.files()[0]))
        })
    }

    fn forget_files(&mut self) {
        let (shell, pane) = (self.shell.clone(), self.pane());
        self.cx.update(|_, cx| {
            let composer = shell.read(cx).pane(pane).unwrap().read(cx).composer().clone();
            composer.update(cx, |composer, _| composer.forget_files());
        });
        self.settle();
    }
}
