//! Discord-flavoured markdown.
//!
//! [`parse`] is a pure function: it never fails, never panics and runs in linear
//! time, whatever the input. Inline content is stored flat (text plus runs)
//! rather than as a tree, which is both smaller and what text layout needs.

mod parse;
pub(crate) mod render;

pub(crate) use parse::is_web_url;
pub use parse::{parse, parse_inline};
pub use render::{Activation, Mention, RichText, Target, TextResolver, Time, render};

use bitflags::bitflags;
use gpui_kit::SharedString;
use std::ops::Range;
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Document {
    pub blocks: Vec<Block>,
    /// The message holds nothing but a few emoji, which are then shown large.
    pub jumbo: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Paragraph(Inline),
    /// Level 1 to 3.
    Heading(u8, Inline),
    /// Small muted text (`-# `).
    Subtext(Inline),
    /// Never contains another quote.
    Quote(Vec<Block>),
    Code {
        lang: Option<SharedString>,
        text: SharedString,
    },
    /// Flat: nesting is each item's `depth`.
    List(Vec<Item>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub depth: u8,
    /// `None` for a bullet.
    pub number: Option<u64>,
    pub content: Inline,
}

/// Text and its styling. Runs are contiguous and cover the whole text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inline {
    pub text: SharedString,
    pub runs: Arc<[Run]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    /// Byte offset of the end in [`Inline::text`].
    pub end: u32,
    pub style: Style,
    /// Spoilers are numbered from 1 in each inline; 0 outside of them.
    pub spoiler: u16,
    pub kind: Kind,
}

bitflags! {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Style: u8 {
        const BOLD = 1;
        const ITALIC = 1 << 1;
        const UNDERLINE = 1 << 2;
        const STRIKE = 1 << 3;
    }
}

/// What a run stands for. The text of mentions, custom emoji and timestamps is
/// their source, for copying and for when they cannot be resolved.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Kind {
    #[default]
    Text,
    Code,
    Link {
        /// Always http or https.
        url: SharedString,
        /// The text is not the address itself.
        masked: bool,
    },
    User(u64),
    Role(u64),
    Channel(u64),
    /// `@everyone` or `@here`.
    Everyone,
    /// A custom emoji; the text is `:name:`.
    Emoji {
        id: u64,
        animated: bool,
    },
    Unicode,
    Timestamp(i64, TimeStyle),
    /// `</name:id>`.
    Command(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TimeStyle {
    ShortTime,
    LongTime,
    ShortDate,
    LongDate,
    #[default]
    ShortDateTime,
    LongDateTime,
    Relative,
}

impl Inline {
    /// Unstyled text, for content that is not markdown.
    pub fn plain(text: impl Into<SharedString>) -> Self {
        let text = text.into();
        let run = Run { end: text.len() as u32, style: Style::empty(), spoiler: 0, kind: Kind::Text };
        Self { runs: if text.is_empty() { Arc::default() } else { Arc::new([run]) }, text }
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (Range<usize>, &Run)> {
        let mut start = 0;
        self.runs.iter().map(move |run| {
            let range = start..run.end as usize;
            start = range.end;
            (range, run)
        })
    }
}
