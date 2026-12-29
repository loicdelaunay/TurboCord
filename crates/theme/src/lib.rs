//! Theme files and density metrics, independent of the UI toolkit.
//!
//! A theme is one TOML file. This crate reads, checks, lists and writes them,
//! finds a seed colour in the system or in an image, and holds the dimensions of
//! each display density. Turning a [`Theme`] into colours is the job of `ui`.

mod accent;
mod color;
mod density;
mod library;
mod names;
mod panels;
mod parse;
mod seed;
mod theme;
mod watch;

pub use accent::system_accent;
pub use color::Rgb;
pub use density::{Density, MessageLayout, Metrics};
pub use library::{Broken, Entry, Error, Library, Source, export, import, save};
pub use panels::{Panels, Placement};
pub use parse::{Expected, Parsed, Problem, ProblemKind};
pub use seed::{SeedError, seed_from_image};
pub use theme::{Chat, Font, Mode, Overrides, Role, Shape, Theme, Tint, Variant, slug};
pub use watch::{WatchError, Watcher};
