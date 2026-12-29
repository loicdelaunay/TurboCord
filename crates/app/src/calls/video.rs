//! Screens and cameras of a call, for people.

use crate::i18n::{Lang, video as t};
use turbocord_core::{
    state::VideoEnd,
    video::{Error, Missing},
};

/// Why there is no video.
pub fn end(why: &VideoEnd, lang: Lang) -> String {
    let text = match why {
        VideoEnd::NoCall => t::NO_CALL,
        VideoEnd::Forbidden => t::FORBIDDEN,
        VideoEnd::NothingShared => t::NOTHING_SHARED,
        VideoEnd::Full => t::FULL,
        VideoEnd::NoAnswer => t::NO_ANSWER,
        VideoEnd::Refused => t::REFUSED,
        VideoEnd::Lost => t::LOST,
        VideoEnd::Failed(error) => match error {
            Error::NoSource => t::NO_SOURCE,
            Error::Refused => t::DENIED,
            Error::Cancelled => t::CANCELLED,
            Error::Busy => t::BUSY,
            Error::Lost => t::SOURCE_LOST,
            Error::NoCodec(Missing::NotDownloaded) => t::NO_CODEC,
            Error::NoCodec(Missing::Impossible) => t::NO_CODEC_AT_ALL,
            Error::Undecodable => t::UNDECODABLE,
            Error::Unsupported => t::UNSUPPORTED,
            Error::NoAnswer => t::SILENT,
            Error::Other(what) => return t::other(lang, what),
        },
    };
    text.get(lang).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_end_is_said_in_words() {
        let failures = [
            Error::NoSource,
            Error::Refused,
            Error::Cancelled,
            Error::Busy,
            Error::Lost,
            Error::NoCodec(Missing::NotDownloaded),
            Error::NoCodec(Missing::Impossible),
            Error::Undecodable,
            Error::Unsupported,
            Error::NoAnswer,
            Error::Other("x".into()),
        ];
        let mut all = vec![
            VideoEnd::NoCall,
            VideoEnd::Forbidden,
            VideoEnd::NothingShared,
            VideoEnd::Full,
            VideoEnd::NoAnswer,
            VideoEnd::Refused,
            VideoEnd::Lost,
        ];
        all.extend(failures.map(VideoEnd::Failed));
        for lang in [Lang::English, Lang::French] {
            let mut said: Vec<_> = all.iter().map(|why| end(why, lang)).collect();
            assert!(said.iter().all(|text| text.ends_with('.')), "{said:?}");
            said.sort();
            said.dedup();
            assert_eq!(said.len(), all.len(), "each one has its own");
        }
    }
}
