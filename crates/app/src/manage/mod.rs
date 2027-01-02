//! Running guilds, channels and accounts: screens that cover the window, with
//! categories on the left and one page at a time.
//!
//! - [`screen`]: the frame, given a list of pages;
//! - [`draft`]: changes that wait to be saved, and what keeps them from being lost;
//! - [`choose`]: a list with a search field, to pick a channel, a role or a person;
//! - [`picks`]: several roles or channels in a page, and texts of one thing per line;
//! - [`pictures`]: choosing a picture and making it small enough;
//! - [`factor`]: actions that want the second factor first;
//! - [`vanity`]: the address a guild chose for its invitation;
//! - [`widgets`]: what several pages draw alike.

pub mod channel;
pub mod choose;
pub mod draft;
pub mod factor;
pub mod guild;
pub mod invites;
pub mod permissions;
pub mod picks;
pub mod pictures;
pub mod screen;
pub mod vanity;
pub mod webhooks;
pub mod widgets;
