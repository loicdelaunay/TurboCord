//! Pictures of the application itself.

use gpui_kit::{AssetSource, Result, SharedString};
use std::borrow::Cow;

pub const LOGO: &str = "turbocord/icon.png";

pub struct Own;

impl AssetSource for Own {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok((path == LOGO).then(|| Cow::Borrowed(&include_bytes!("../../../packaging/icon.png")[..])))
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}
