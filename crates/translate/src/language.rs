use crate::packs;

/// One that can be translated, by its ISO 639-1 code.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct Language(&'static str);

impl Language {
    /// Every model goes from it or to it: it has no pack of its own.
    pub const ENGLISH: Self = Self("en");

    pub(crate) const fn new(code: &'static str) -> Self {
        Self(code)
    }

    pub fn code(self) -> &'static str {
        self.0
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::all().find(|l| l.0 == code)
    }

    /// English, then those that have a pack.
    pub fn all() -> impl Iterator<Item = Self> {
        std::iter::once(Self::ENGLISH).chain(packs::languages())
    }
}
