//! <https://developers.giphy.com/docs/api/endpoint/> and
//! <https://developers.giphy.com/docs/api/schema/>, read in December 2026.

use super::{GifError, GifItem, GifPage, GifProvider, GifSource, fetch};
use futures::future::BoxFuture;
use serde::Deserialize;
use turbocord_client::Token;
use url::Url;

pub struct Giphy {
    pub http: reqwest::Client,
    pub key: Token,
    pub base: Url,
    /// Two letters.
    pub language: &'static str,
    pub safe: bool,
}

impl Giphy {
    pub const BASE: &str = "https://api.giphy.com/";
}

const LIMIT: u32 = 25;
const MAX_QUERY: usize = 50;

#[derive(Deserialize)]
struct Answer {
    data: Vec<Gif>,
    #[serde(default)]
    pagination: Pagination,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Pagination {
    offset: u32,
    total_count: Option<u32>,
    count: u32,
}

#[derive(Deserialize)]
struct Gif {
    id: String,
    #[serde(default)]
    title: String,
    images: Images,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Images {
    original: Image,
    fixed_width: Image,
    fixed_width_still: Image,
}

/// Numbers are sent as text.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Image {
    url: String,
    width: String,
    height: String,
}

impl GifProvider for Giphy {
    fn source(&self) -> GifSource {
        GifSource::Giphy
    }

    fn page<'a>(&'a self, query: &'a str, cursor: u32) -> BoxFuture<'a, Result<GifPage, GifError>> {
        Box::pin(async move {
            // Greatest offsets the provider accepts.
            let (what, last) = if query.is_empty() { ("trending", 499) } else { ("search", 4999) };
            let mut url = self.base.join(&format!("v1/gifs/{what}")).map_err(|_| GifError::Unavailable)?;
            url.query_pairs_mut()
                .append_pair("api_key", self.key.expose())
                .append_pair("limit", &LIMIT.to_string())
                .append_pair("offset", &cursor.min(last).to_string())
                .append_pair("rating", if self.safe { "g" } else { "r" });
            if !query.is_empty() {
                let query: String = query.chars().take(MAX_QUERY).collect();
                url.query_pairs_mut().append_pair("q", &query).append_pair("lang", self.language);
            }
            let Answer { data, pagination: p } = fetch(self.http.get(url)).await?;
            let next = p.offset + p.count;
            let more = p.count > 0 && next <= last && p.total_count.is_none_or(|total| next < total);
            Ok(GifPage { items: data.into_iter().filter_map(item).collect(), next: more.then_some(next) })
        })
    }
}

fn item(gif: Gif) -> Option<GifItem> {
    let Images { original, fixed_width, fixed_width_still } = gif.images;
    let animation = if fixed_width.url.is_empty() { original.url.clone() } else { fixed_width.url };
    (!original.url.is_empty()).then(|| GifItem {
        source: GifSource::Giphy,
        id: gif.id,
        title: gif.title,
        width: original.width.parse().unwrap_or(0),
        height: original.height.parse().unwrap_or(0),
        url: original.url,
        file: None,
        animation,
        preview: fixed_width_still.url,
    })
}
