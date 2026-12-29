//! <https://docs.klipy.com/gifs-api/gifs-search-api> and
//! <https://docs.klipy.com/gifs-api/gifs-trending-api>, read in December 2026.
//!
//! No `customer_id` is sent, and shares are not reported: both are optional.

use super::{GifError, GifItem, GifPage, GifProvider, GifSource, fetch};
use futures::future::BoxFuture;
use serde::Deserialize;
use turbocord_client::Token;
use url::Url;

pub struct Klipy {
    pub http: reqwest::Client,
    pub key: Token,
    pub base: Url,
    /// `xx_YY`
    pub locale: &'static str,
    pub safe: bool,
}

impl Klipy {
    /// The host is given in <https://docs.klipy.com/network-requirements>.
    pub const BASE: &str = "https://api.klipy.com/";
}

const PER_PAGE: u32 = 24;

#[derive(Deserialize)]
struct Answer {
    data: Page,
}

#[derive(Deserialize)]
struct Page {
    data: Vec<Gif>,
    #[serde(default)]
    current_page: u32,
    #[serde(default)]
    has_next: bool,
}

#[derive(Deserialize)]
struct Gif {
    #[serde(default)]
    slug: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    file: Sizes,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Sizes {
    hd: Formats,
    md: Formats,
    sm: Formats,
    xs: Formats,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Formats {
    gif: Option<File>,
    jpg: Option<File>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct File {
    url: String,
    width: u32,
    height: u32,
}

impl GifProvider for Klipy {
    fn source(&self) -> GifSource {
        GifSource::Klipy
    }

    fn page<'a>(&'a self, query: &'a str, cursor: u32) -> BoxFuture<'a, Result<GifPage, GifError>> {
        Box::pin(async move {
            let what = if query.is_empty() { "trending" } else { "search" };
            let mut url = self.base.clone();
            url.path_segments_mut().map_err(|()| GifError::Unavailable)?.pop_if_empty().extend([
                "api",
                "v1",
                self.key.expose(),
                "gifs",
                what,
            ]);
            url.query_pairs_mut()
                .append_pair("page", &(cursor + 1).to_string())
                .append_pair("per_page", &PER_PAGE.to_string())
                .append_pair("locale", self.locale)
                .append_pair("format_filter", "gif,jpg")
                .append_pair("content_filter", if self.safe { "high" } else { "low" });
            if !query.is_empty() {
                url.query_pairs_mut().append_pair("q", query);
            }
            let page = fetch::<Answer>(self.http.get(url)).await?.data;
            let next = page.has_next.then_some(page.current_page.max(cursor + 1));
            Ok(GifPage { items: page.data.into_iter().filter_map(item).collect(), next })
        })
    }
}

fn item(gif: Gif) -> Option<GifItem> {
    let Sizes { hd, md, sm, xs } = gif.file;
    let full = hd.gif.clone().or(md.gif.clone())?;
    let small = sm.gif.or(xs.gif).or(md.gif).unwrap_or_else(|| full.clone());
    let still = sm.jpg.or(xs.jpg).or(md.jpg).or(hd.jpg).unwrap_or_default();
    Some(GifItem {
        source: GifSource::Klipy,
        id: gif.slug,
        title: gif.title,
        url: full.url,
        file: None,
        animation: small.url,
        preview: still.url,
        width: full.width,
        height: full.height,
    })
}
