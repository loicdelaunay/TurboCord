//! GIF search over several sources.
//!
//! Results are never mixed: KLIPY's integration requirements ask for its own
//! section, in its own order (<https://docs.klipy.com/integration-requirements>).

mod folder;
mod giphy;
mod klipy;

pub use folder::Folder;
pub use giphy::Giphy;
pub use klipy::Klipy;

use crate::InstanceId;
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{path::PathBuf, time::Duration};
use turbocord_client::Rest;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GifSource {
    /// The search of the server itself.
    Instance(InstanceId),
    Klipy,
    Giphy,
    Favourites,
    /// Images of this computer.
    Folder,
}

/// What a provider demands to be shown next to its results.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Attribution {
    /// Not to be translated.
    pub text: &'static str,
    /// Text of the empty search field, when imposed.
    pub placeholder: Option<&'static str>,
    pub website: &'static str,
    /// Whether images may be written to the disk.
    pub cache: bool,
}

impl GifSource {
    pub fn attribution(self) -> Option<Attribution> {
        match self {
            // https://docs.klipy.com/attribution
            Self::Klipy => Some(Attribution {
                text: "Powered by KLIPY",
                placeholder: Some("Search KLIPY"),
                website: "https://klipy.com",
                cache: false,
            }),
            // https://developers.giphy.com/docs/api/
            Self::Giphy => Some(Attribution {
                text: "Powered By GIPHY",
                placeholder: None,
                website: "https://giphy.com",
                cache: false,
            }),
            _ => None,
        }
    }

    /// Whether the user has to give a key first.
    pub fn needs_key(self) -> bool {
        matches!(self, Self::Klipy | Self::Giphy)
    }

    pub(crate) fn secret_name(self) -> &'static str {
        if self == Self::Giphy { "gif giphy" } else { "gif klipy" }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct GifItem {
    pub source: GifSource,
    pub id: String,
    #[serde(default)]
    pub title: String,
    /// What to put in the message, exactly as the provider gave it. Empty for a file.
    #[serde(default)]
    pub url: String,
    /// To upload instead.
    #[serde(default)]
    pub file: Option<PathBuf>,
    /// A small animated version.
    #[serde(default)]
    pub animation: String,
    /// A still image, possibly empty.
    #[serde(default)]
    pub preview: String,
    /// 0 when unknown.
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct GifPage {
    pub items: Vec<GifItem>,
    /// To ask for the following ones.
    pub next: Option<u32>,
}

/// Never contains the address, which holds the user's key.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
pub enum GifError {
    #[error("this source needs a key")]
    NoKey,
    #[error("the key was refused")]
    BadKey,
    #[error("too many requests")]
    RateLimited,
    #[error("the network request failed")]
    Network,
    #[error("the provider answered with an error")]
    Unavailable,
    #[error("the folder cannot be read")]
    Folder,
}

/// A source of GIFs.
pub trait GifProvider: Send + Sync {
    fn source(&self) -> GifSource;
    /// Popular ones when `query` is empty. `cursor` is 0, or [`GifPage::next`].
    fn page<'a>(&'a self, query: &'a str, cursor: u32) -> BoxFuture<'a, Result<GifPage, GifError>>;
}

const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_ANSWER: usize = 8 * 1024 * 1024;

/// Reads the JSON answer of a provider.
async fn fetch<T: DeserializeOwned>(request: reqwest::RequestBuilder) -> Result<T, GifError> {
    let mut response = request.timeout(TIMEOUT).send().await.map_err(|_| GifError::Network)?;
    match response.status().as_u16() {
        200..=299 => {}
        401 | 403 => return Err(GifError::BadKey),
        429 => return Err(GifError::RateLimited),
        _ => return Err(GifError::Unavailable),
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| GifError::Network)? {
        body.extend_from_slice(&chunk);
        if body.len() > MAX_ANSWER {
            return Err(GifError::Unavailable);
        }
    }
    serde_json::from_slice(&body).map_err(|_| GifError::Unavailable)
}

/// The search of an instance, see [`turbocord_client::Quirks::gif_search`].
pub struct InstanceGifs {
    pub instance: InstanceId,
    pub rest: Rest,
}

impl GifProvider for InstanceGifs {
    fn source(&self) -> GifSource {
        GifSource::Instance(self.instance)
    }

    fn page<'a>(&'a self, query: &'a str, _: u32) -> BoxFuture<'a, Result<GifPage, GifError>> {
        Box::pin(async move {
            let found = if query.is_empty() {
                self.rest.trending_gifs(50).await
            } else {
                self.rest.search_gifs(query, 100).await
            };
            let gifs = found.map_err(|e| match e {
                turbocord_client::Error::RateLimited { .. } => GifError::RateLimited,
                turbocord_client::Error::Http(_) | turbocord_client::Error::Timeout => GifError::Network,
                _ => GifError::Unavailable,
            })?;
            let items = gifs.into_iter().map(|g| GifItem {
                source: self.source(),
                id: g.id,
                title: g.title,
                url: g.url,
                file: None,
                animation: if g.gif_src.is_empty() { g.src } else { g.gif_src },
                preview: g.preview,
                width: g.width,
                height: g.height,
            });
            Ok(GifPage { items: items.collect(), next: None })
        })
    }
}

/// The ones the user kept, whatever their source.
pub struct Favourites(pub Vec<GifItem>);

impl GifProvider for Favourites {
    fn source(&self) -> GifSource {
        GifSource::Favourites
    }

    fn page<'a>(&'a self, query: &'a str, _: u32) -> BoxFuture<'a, Result<GifPage, GifError>> {
        let words = words(query);
        let items = self.0.iter().rev().filter(|g| matches(&words, &g.title)).cloned().collect();
        Box::pin(std::future::ready(Ok(GifPage { items, next: None })))
    }
}

fn words(query: &str) -> Vec<String> {
    query.split_whitespace().map(str::to_lowercase).collect()
}

fn matches(words: &[String], text: &str) -> bool {
    let text = text.to_lowercase();
    words.iter().all(|w| text.contains(w))
}
