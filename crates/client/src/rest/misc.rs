use super::{Rest, answer};
use crate::{Error, Result};
use base64::{Engine, prelude::BASE64_STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::json;
use turbocord_model::gateway::StreamKey;

/// An image sent within a request: avatar, icon, banner or emoji.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct ImageData(String);

impl ImageData {
    /// From the content of a PNG, JPEG, GIF or WebP file.
    pub fn new(bytes: &[u8]) -> Result<Self> {
        let kind = match bytes {
            [0x89, b'P', b'N', b'G', ..] => "png",
            [0xff, 0xd8, 0xff, ..] => "jpeg",
            [b'G', b'I', b'F', b'8', ..] => "gif",
            [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "webp",
            _ => return Err(Error::InvalidImage),
        };
        Ok(Self(format!("data:image/{kind};base64,{}", BASE64_STANDARD.encode(bytes))))
    }
}

/// A game that Discord recognises by the programs it runs.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(default)]
pub struct DetectableGame {
    pub id: turbocord_model::Snowflake,
    pub name: String,
    pub executables: Vec<Executable>,
}

#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Executable {
    /// The end of its path, in lowercase and with `/`. `>` before it says that it is its whole name.
    pub name: String,
    /// `win32`, `darwin` or `linux`.
    pub os: String,
    pub is_launcher: bool,
    /// To be found among its arguments.
    pub arguments: Option<String>,
}

impl Rest {
    /// Where a recent picture of a shared screen is, for whoever may join its channel. `None` when its
    /// author sent none, or on a server without them.
    pub async fn stream_preview(&self, stream: StreamKey) -> Result<Option<String>> {
        #[derive(Deserialize)]
        struct Answer {
            url: Option<String>,
        }
        match self.get(format!("/streams/{stream}/preview")).receive::<Answer>("preview").await {
            Ok(answer) => Ok(answer.url),
            Err(Error::Api { status: 404, .. }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Shows the others what our own shared screen looks like, before they watch it.
    pub async fn set_stream_preview(&self, stream: StreamKey, picture: &ImageData) -> Result<()> {
        self.post(format!("/streams/{stream}/preview")).json(&json!({ "thumbnail": picture })).done().await
    }

    /// Every game known by official Discord: 3 MB, asked without an account.
    pub async fn detectable_games(&self) -> Result<Vec<DetectableGame>> {
        self.get("/applications/detectable").anonymous().receive("games").await
    }
}

answer! {
    Gif {
        id: String,
        title: String,
        /// What to put in the message.
        url: String,
        /// The animation, in the format asked for.
        src: String,
        /// The animation as a GIF.
        gif_src: String,
        /// A still image.
        preview: String,
        width: u32,
        height: u32,
    }

    GifCategory {
        name: String,
        src: String,
    }

    GifTrends {
        categories: Vec<GifCategory>,
        gifs: Vec<Gif>,
    }
}

const FORMAT: &str = "gif";

impl Rest {
    /// See [`crate::Quirks::gif_search`].
    pub async fn search_gifs(&self, query: &str, limit: u16) -> Result<Vec<Gif>> {
        let call = self.get("/gifs/search").query("q", query).query("limit", limit.clamp(20, 500));
        call.query("media_format", FORMAT).query_some("locale", self.locale()).receive("gifs").await
    }

    pub async fn gif_trends(&self) -> Result<GifTrends> {
        let call = self.get("/gifs/trending").query("media_format", FORMAT);
        call.query_some("locale", self.locale()).receive("gifs").await
    }

    pub async fn trending_gifs(&self, limit: u16) -> Result<Vec<Gif>> {
        let call = self.get("/gifs/trending-gifs").query("limit", limit.clamp(20, 500));
        call.query("media_format", FORMAT).query_some("locale", self.locale()).receive("gifs").await
    }

    fn locale(&self) -> Option<&str> {
        self.inner.locale.as_ref()?.to_str().ok()
    }

    /// Renews expired addresses of attachments. Those the server did not renew are left out.
    pub async fn refresh_urls(&self, urls: &[String]) -> Result<Vec<(String, String)>> {
        #[derive(Deserialize)]
        struct Refreshed {
            original: String,
            refreshed: Option<String>,
        }
        #[derive(Deserialize)]
        struct Answer {
            refreshed_urls: Vec<Refreshed>,
        }
        let mut all = Vec::with_capacity(urls.len());
        for chunk in urls.chunks(50) {
            let body = json!({ "attachment_urls": chunk });
            let answer: Answer = self.post("/attachments/refresh-urls").json(&body).receive("addresses").await?;
            all.extend(answer.refreshed_urls.into_iter().filter_map(|r| Some((r.original, r.refreshed?))));
        }
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_are_recognized_by_content() {
        assert_eq!(ImageData::new(b"GIF89a").unwrap().0, "data:image/gif;base64,R0lGODlh");
        assert!(matches!(ImageData::new(b"<svg>"), Err(Error::InvalidImage)));
    }
}
