use std::path::PathBuf;

/// The folder described in `docs/THEMES.md`, unless `TURBOCORD_DATA_DIR` names another.
pub fn data_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("TURBOCORD_DATA_DIR").filter(|d| !d.is_empty()) {
        return Some(dir.into());
    }
    let name = if cfg!(any(target_os = "windows", target_os = "macos")) { "TurboCord" } else { "turbocord" };
    // Roaming on Windows, Application Support on macOS, `XDG_DATA_HOME` elsewhere.
    Some(dirs::data_dir()?.join(name))
}
