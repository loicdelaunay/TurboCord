//! Which graphics card draws the window. Windows has a setting for each program, the one of its page
//! about graphics: ours writes the same, for this program only. It counts from the next start.

/// Elsewhere the system decides alone.
pub const AVAILABLE: bool = cfg!(windows);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Card {
    #[default]
    Automatic,
    /// The one in the processor, usually.
    Saving,
    /// The fastest.
    Fast,
}

impl Card {
    #[cfg_attr(not(windows), allow(dead_code))]
    fn number(self) -> u8 {
        match self {
            Self::Automatic => 0,
            Self::Saving => 1,
            Self::Fast => 2,
        }
    }

    /// `GpuPreference=2;`, among other things that are not ours.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn read(text: &str) -> Self {
        let number = text.split(';').find_map(|part| part.trim().strip_prefix(PREFERENCE));
        match number.map(str::trim) {
            Some("1") => Self::Saving,
            Some("2") => Self::Fast,
            _ => Self::Automatic,
        }
    }

    /// The same text with this choice. `None` when nothing is left to say.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn write(self, text: &str) -> Option<String> {
        // A precise card, chosen in the settings of Windows, would come before ours.
        let ours = |part: &&str| part.starts_with(PREFERENCE) || part.starts_with("SpecificAdapter=");
        let mut parts: Vec<String> =
            text.split(';').map(str::trim).filter(|p| !p.is_empty() && !ours(p)).map(str::to_owned).collect();
        if self != Self::Automatic {
            parts.push(format!("{PREFERENCE}{}", self.number()));
        }
        (!parts.is_empty()).then(|| parts.join(";") + ";")
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
const PREFERENCE: &str = "GpuPreference=";

#[cfg(windows)]
mod system {
    use super::Card;
    use windows_registry::CURRENT_USER;

    const PLACE: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";

    fn program() -> Option<String> {
        Some(std::env::current_exe().ok()?.display().to_string())
    }

    pub fn chosen() -> Card {
        let text = program().and_then(|program| CURRENT_USER.open(PLACE).ok()?.get_string(program).ok());
        text.map(|text| Card::read(&text)).unwrap_or_default()
    }

    pub fn choose(card: Card) -> anyhow::Result<()> {
        let program = program().ok_or_else(|| anyhow::anyhow!("where is this program?"))?;
        let all = CURRENT_USER.create(PLACE)?;
        let former = all.get_string(&program).ok();
        match card.write(former.as_deref().unwrap_or_default()) {
            Some(text) => all.set_string(&program, text)?,
            None if former.is_some() => all.remove_value(&program)?,
            None => {}
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod system {
    use super::Card;

    pub fn chosen() -> Card {
        Card::default()
    }

    pub fn choose(_: Card) -> anyhow::Result<()> {
        anyhow::bail!("not known how to do on this system")
    }
}

pub use system::{choose, chosen};

#[cfg(test)]
mod tests {
    use super::Card;

    #[test]
    fn the_setting_of_windows_keeps_what_is_not_ours() {
        assert_eq!(Card::read(""), Card::Automatic);
        assert_eq!(Card::read("GpuPreference=2;"), Card::Fast);
        assert_eq!(Card::read("SwapEffectUpgradeEnable=1;GpuPreference=1;"), Card::Saving);
        assert_eq!(Card::Fast.write("").as_deref(), Some("GpuPreference=2;"));
        assert_eq!(
            Card::Saving.write("SwapEffectUpgradeEnable=1;GpuPreference=2;").as_deref(),
            Some("SwapEffectUpgradeEnable=1;GpuPreference=1;")
        );
        let precise = "SpecificAdapter=4318&9476&1;GpuPreference=1073741824;";
        assert_eq!(Card::read(precise), Card::Automatic);
        assert_eq!(Card::Fast.write(precise).as_deref(), Some("GpuPreference=2;"));
        assert_eq!(Card::Automatic.write("GpuPreference=2;"), None);
    }
}
