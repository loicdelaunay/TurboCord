/// Qualities of one video, sent side by side.
pub const MAX_LAYERS: u8 = 2;
/// Numbers set apart for one person.
const STRIDE: u32 = 8;

/// The SSRCs of one person on our server: sound, then video and its repairs for each quality.
/// On Discord they are the ones it gives, whatever they are.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Ssrcs(u32);

/// What an SSRC carries.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Sound,
    /// With its layer: 0 is the best quality.
    Video(u8),
    /// Video packets sent again.
    Repair(u8),
}

impl Ssrcs {
    /// Any number does, random or counted by eight: nobody shares one with the seven others that
    /// follow the same multiple. Never 0, which means no video.
    pub const fn new(seed: u32) -> Self {
        let base = seed - seed % STRIDE;
        Self(if base == 0 { STRIDE } else { base })
    }

    /// Whose numbers these are.
    pub const fn of(ssrc: u32) -> Self {
        Self::new(ssrc)
    }

    pub const fn sound(self) -> u32 {
        self.0
    }

    /// `layer` is below [`MAX_LAYERS`].
    pub const fn video(self, layer: u8) -> u32 {
        self.0 + 1 + 2 * (layer % MAX_LAYERS) as u32
    }

    pub const fn repair(self, layer: u8) -> u32 {
        self.video(layer) + 1
    }

    /// `None` for one that is not of this person, or not in use.
    pub const fn role(self, ssrc: u32) -> Option<Role> {
        match ssrc.wrapping_sub(self.0) {
            0 => Some(Role::Sound),
            1 => Some(Role::Video(0)),
            2 => Some(Role::Repair(0)),
            3 => Some(Role::Video(1)),
            4 => Some(Role::Repair(1)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everyone_has_their_own_numbers() {
        for seed in [0, 1, 8, 12_871, u32::MAX] {
            let s = Ssrcs::new(seed);
            assert_ne!(s.sound(), 0);
            assert_eq!(s.role(s.sound()), Some(Role::Sound));
            for layer in 0..MAX_LAYERS {
                assert_eq!(s.role(s.video(layer)), Some(Role::Video(layer)));
                assert_eq!(s.role(s.repair(layer)), Some(Role::Repair(layer)));
                assert_eq!(Ssrcs::of(s.repair(layer)), s);
            }
            assert_eq!(s.role(s.sound().wrapping_add(5)), None);
            assert_eq!(s.role(s.sound().wrapping_sub(1)), None);
        }
        assert_ne!(Ssrcs::new(16), Ssrcs::new(24));
    }
}
