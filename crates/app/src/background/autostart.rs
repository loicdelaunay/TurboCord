//! Starting with the session: one file, or one value in the registry, that the
//! user can also see and remove without us.

use anyhow::{Context, Result};
use std::path::PathBuf;

/// What to launch: the AppImage or the bundle, not what is mounted from it.
fn program() -> Result<PathBuf> {
    if let Some(image) = std::env::var_os("APPIMAGE") {
        return Ok(image.into());
    }
    std::env::current_exe().context("this program has no address")
}

pub fn is_enabled() -> bool {
    platform::is_enabled()
}

/// `hidden`: without showing the window. Writes on the disk.
pub fn set(enabled: bool, hidden: bool) -> Result<()> {
    if enabled { platform::enable(&program()?, hidden) } else { platform::disable() }
}

/// The option that starts without a window.
pub const HIDDEN: &str = "--hidden";

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn remove(path: &std::path::Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use std::path::Path;

    fn file() -> Option<PathBuf> {
        Some(dirs::config_dir()?.join("autostart").join(format!("{}.desktop", crate::shell::window::APP_ID)))
    }

    pub fn is_enabled() -> bool {
        file().is_some_and(|f| f.exists())
    }

    pub fn enable(program: &Path, hidden: bool) -> Result<()> {
        let file = file().context("no configuration folder")?;
        std::fs::create_dir_all(file.parent().context("no configuration folder")?)?;
        std::fs::write(file, entry(&program.to_string_lossy(), hidden))?;
        Ok(())
    }

    pub fn disable() -> Result<()> {
        file().map_or(Ok(()), |f| remove(&f))
    }

    /// Quoted by the rules of desktop entries: twice, for strings then for `Exec`.
    pub(super) fn entry(program: &str, hidden: bool) -> String {
        let mut quoted = String::new();
        for c in program.chars() {
            match c {
                '\\' => quoted.push_str(r"\\\\"),
                '"' | '`' | '$' => quoted.extend(['\\', '\\', c]),
                '%' => quoted.push_str("%%"),
                c => quoted.push(c),
            }
        }
        let option = if hidden { format!(" {HIDDEN}") } else { String::new() };
        format!(
            "[Desktop Entry]\nType=Application\nName=TurboCord\nExec=\"{quoted}\"{option}\nIcon={}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
            crate::shell::window::APP_ID
        )
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::path::Path;

    const LABEL: &str = crate::shell::window::APP_ID;

    fn file() -> Option<PathBuf> {
        Some(dirs::home_dir()?.join("Library/LaunchAgents").join(format!("{LABEL}.plist")))
    }

    pub fn is_enabled() -> bool {
        file().is_some_and(|f| f.exists())
    }

    pub fn enable(program: &Path, hidden: bool) -> Result<()> {
        let file = file().context("no home folder")?;
        std::fs::create_dir_all(file.parent().context("no home folder")?)?;
        std::fs::write(file, agent(&program.to_string_lossy(), hidden))?;
        Ok(())
    }

    pub fn disable() -> Result<()> {
        file().map_or(Ok(()), |f| remove(&f))
    }

    fn agent(program: &str, hidden: bool) -> String {
        let program = program.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let option = if hidden { format!("<string>{HIDDEN}</string>") } else { String::new() };
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>{LABEL}</string>
<key>ProgramArguments</key><array><string>{program}</string>{option}</array>
<key>RunAtLoad</key><true/>
<key>ProcessType</key><string>Interactive</string>
</dict></plist>
"#
        )
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::path::Path;
    use windows_registry::CURRENT_USER;

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "TurboCord";

    pub fn is_enabled() -> bool {
        CURRENT_USER.open(RUN).is_ok_and(|run| run.get_string(NAME).is_ok())
    }

    pub fn enable(program: &Path, hidden: bool) -> Result<()> {
        // A path on Windows has no quotes.
        let option = if hidden { format!(" {HIDDEN}") } else { String::new() };
        CURRENT_USER.create(RUN)?.set_string(NAME, format!("\"{}\"{option}", program.display()))?;
        Ok(())
    }

    pub fn disable() -> Result<()> {
        if is_enabled() {
            CURRENT_USER.create(RUN)?.remove_value(NAME)?;
        }
        Ok(())
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod platform {
    use super::*;

    pub fn is_enabled() -> bool {
        false
    }

    pub fn enable(_: &std::path::Path, _: bool) -> Result<()> {
        anyhow::bail!("not known how to do on this system")
    }

    pub fn disable() -> Result<()> {
        Ok(())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::platform::entry;

    #[test]
    fn entries_are_quoted() {
        assert!(entry("/opt/turbocord", false).contains("\nExec=\"/opt/turbocord\"\n"));
        assert!(entry("/opt/turbocord", true).contains("\nExec=\"/opt/turbocord\" --hidden\n"));
        assert!(entry(r#"/a b/50%/$x"y\z"#, false).contains(r#"Exec="/a b/50%%/\\$x\\"y\\\\z""#));
    }
}
