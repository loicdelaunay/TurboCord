//! Emoji drawn from the system's colour font, as images.
//!
//! Text layout on Linux picks the first font that has a character, and DejaVu,
//! installed about everywhere, has many emoji in black and white; an emoji font
//! cannot be asked for by name either, as GPUI refuses fonts without letters.
//! Other systems draw emoji well as text, and do not use this.

use super::{Fit, decode};
use anyhow::{Context, Result, ensure};
use fontdb::{Database, ID};
use image::{Frame, RgbaImage};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use swash::scale::image::{Content, Image};
use swash::scale::{Render, ScaleContext, Source, StrikeWith};
use swash::shape::ShapeContext;
use swash::{FontRef, GlyphId};

/// Size of the pictures in bitmap emoji fonts: asking for it avoids scaling twice.
const NATIVE_SIZE: f32 = 109.0;
/// Below the root of a font directory.
const MAX_DEPTH: usize = 4;

struct EmojiFont {
    /// Holds the font mapped from its file rather than in memory.
    database: Database,
    face: ID,
}

fn font() -> Option<&'static EmojiFont> {
    static FONT: OnceLock<Option<EmojiFont>> = OnceLock::new();
    FONT.get_or_init(|| directories().iter().find_map(|d| search(d, MAX_DEPTH))).as_ref()
}

/// Whether the system has a colour emoji font.
pub(crate) fn has_font() -> bool {
    font().is_some()
}

fn directories() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let data = std::env::var_os("XDG_DATA_HOME").map_or_else(|| home.join(".local/share"), PathBuf::from);
    vec![
        data.join("fonts"),
        home.join(".fonts"),
        "/usr/local/share/fonts".into(),
        "/usr/share/fonts".into(),
        "/run/current-system/sw/share/X11/fonts".into(),
        "/run/host/fonts".into(),
    ]
}

fn search(directory: &Path, depth: usize) -> Option<EmojiFont> {
    let mut below = Vec::new();
    for entry in std::fs::read_dir(directory).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            below.push(path);
        } else if entry.file_name().to_string_lossy().to_ascii_lowercase().contains("emoji")
            && let Some(font) = open(&path)
        {
            return Some(font);
        }
    }
    let depth = depth.checked_sub(1)?;
    below.iter().find_map(|d| search(d, depth))
}

/// `None` unless the font can draw a common emoji in colour.
fn open(path: &Path) -> Option<EmojiFont> {
    let mut database = Database::new();
    database.load_font_file(path).ok()?;
    let face = database.faces().next()?.id;
    let font = EmojiFont { database, face };
    draw(&font, "😀").is_ok().then_some(font)
}

fn draw(font: &EmojiFont, emoji: &str) -> Result<RgbaImage> {
    font.database
        .with_face_data(font.face, |data, index| {
            let font = FontRef::from_index(data, index as usize).context("unreadable emoji font")?;
            // Fonts disagree on whether sequences hold variation selectors.
            let glyph = single_glyph(font, emoji).or_else(|_| single_glyph(font, &emoji.replace('\u{FE0F}', "")))?;
            let mut context = ScaleContext::new();
            let mut scaler = context.builder(font).size(NATIVE_SIZE).build();
            let sources = [Source::ColorOutline(0), Source::ColorBitmap(StrikeWith::BestFit)];
            let Image { content, placement, data, .. } =
                Render::new(&sources).render(&mut scaler, glyph).context("emoji without a picture")?;
            ensure!(content == Content::Color, "emoji without colours");
            RgbaImage::from_raw(placement.width, placement.height, data).context("malformed emoji picture")
        })
        .context("the emoji font is gone")?
}

/// A sequence (flag, family, skin tone) is one emoji only if the font knows it.
fn single_glyph(font: FontRef, emoji: &str) -> Result<GlyphId> {
    let mut context = ShapeContext::new();
    let mut shaper = context.builder(font).build();
    shaper.add_str(emoji);
    let mut glyphs = Vec::new();
    shaper.shape_with(|cluster| glyphs.extend(cluster.glyphs.iter().filter(|g| g.advance > 0.0).map(|g| g.id)));
    ensure!(glyphs.len() == 1 && glyphs[0] != 0, "emoji missing from the font");
    Ok(glyphs[0])
}

pub(super) fn load(emoji: &str, target: (u32, u32)) -> Result<Vec<Frame>> {
    let picture = draw(font().context("no emoji font")?, emoji)?;
    Ok(vec![decode::fit(picture, target, Fit::Contain)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_every_kind_of_sequence() {
        // Nothing to check on a machine without an emoji font.
        if !has_font() {
            return;
        }
        for emoji in ["😀", "❤️", "👍🏽", "🇫🇷", "👩‍🚀", "1️⃣"] {
            let frames = load(emoji, (32, 32)).unwrap_or_else(|e| panic!("{emoji}: {e:#}"));
            let picture = frames[0].buffer();
            assert!(picture.width().max(picture.height()) == 32, "{emoji}: {:?}", picture.dimensions());
            assert!(picture.pixels().any(|p| p[3] > 200), "{emoji} is blank");
        }
        assert!(load("a", (32, 32)).is_err());
        assert!(load("😀😀", (32, 32)).is_err());
    }
}
