use std::env::consts::{ARCH, OS};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// How this copy of the app is installed, hence how it can be replaced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Install {
    /// A single executable, on Windows or from the Linux archive.
    Executable(PathBuf),
    AppImage(PathBuf),
    /// The `.app` folder of macOS.
    Bundle(PathBuf),
    /// Something else is in charge: only tell the user about new versions.
    Unmanaged(Unmanaged),
}

/// Why the app does not replace itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unmanaged {
    Flatpak,
    Snap,
    /// Installed by the package manager of the system, Homebrew, Nix, Scoop..
    PackageManager,
    /// The user may not write where the app is.
    ReadOnly,
    /// macOS runs a copy until the app is moved to the Applications folder.
    Translocated,
    /// Built by a developer.
    Development,
}

/// What `detect` looks at, so that every case can be tested anywhere.
#[derive(Default)]
struct Context {
    exe: PathBuf,
    appimage: Option<OsString>,
    appdir: Option<OsString>,
    flatpak: bool,
    snap: bool,
}

impl Install {
    pub fn detect() -> Self {
        if cfg!(debug_assertions) {
            return Self::Unmanaged(Unmanaged::Development);
        }
        // Resolves links, to replace the file and not the link to it.
        let Ok(exe) = std::env::current_exe().and_then(|exe| exe.canonicalize()) else {
            return Self::Unmanaged(Unmanaged::ReadOnly);
        };
        let variable = |name| std::env::var_os(name);
        let install = classify(Context {
            exe: strip_verbatim(exe),
            appimage: variable("APPIMAGE"),
            appdir: mounted(),
            flatpak: variable("FLATPAK_ID").is_some() || Path::new("/.flatpak-info").exists(),
            snap: variable("SNAP").is_some(),
        });
        match install.path() {
            Some(path) if !writable(path) => Self::Unmanaged(Unmanaged::ReadOnly),
            _ => install,
        }
    }

    /// What gets replaced.
    pub(crate) fn path(&self) -> Option<&Path> {
        match self {
            Self::Executable(path) | Self::AppImage(path) | Self::Bundle(path) => Some(path),
            Self::Unmanaged(_) => None,
        }
    }

    /// The name of the matching file in the manifest.
    pub fn target(&self) -> String {
        match self {
            Self::AppImage(_) => format!("{OS}-{ARCH}-appimage"),
            _ => format!("{OS}-{ARCH}"),
        }
    }
}

/// The AppImage this program runs from, whether or not it can replace itself. To be
/// started later in place of the program, whose folder is unmounted with it.
pub fn appimage() -> Option<PathBuf> {
    let exe = std::env::current_exe().and_then(|exe| exe.canonicalize()).ok()?;
    own_appimage(&exe, std::env::var_os("APPIMAGE"), mounted())
}

/// Where the AppImage is mounted. Without links, like the address of the program,
/// or the two would not compare under a linked /tmp.
fn mounted() -> Option<OsString> {
    Some(Path::new(&std::env::var_os("APPDIR")?).canonicalize().ok()?.into())
}

/// The variables of another AppImage are inherited by what it starts: they only
/// count if this program is inside.
fn own_appimage(exe: &Path, appimage: Option<OsString>, appdir: Option<OsString>) -> Option<PathBuf> {
    exe.starts_with(appdir?).then_some(appimage?.into())
}

fn classify(context: Context) -> Install {
    let Context { exe, appimage, appdir, flatpak, snap } = context;
    if let Some(appimage) = own_appimage(&exe, appimage, appdir) {
        return Install::AppImage(appimage);
    }
    if flatpak {
        return Install::Unmanaged(Unmanaged::Flatpak);
    }
    // Inherited too by what a snap starts.
    if snap && exe.starts_with("/snap") {
        return Install::Unmanaged(Unmanaged::Snap);
    }
    let text = exe.to_string_lossy().replace('\\', "/").to_lowercase();
    if text.contains("/apptranslocation/") {
        return Install::Unmanaged(Unmanaged::Translocated);
    }
    const PREFIXES: [&str; 6] = ["/usr/", "/bin/", "/opt/", "/nix/", "/gnu/", "/snap/"];
    const FOLDERS: [&str; 4] = ["/cellar/", "/scoop/apps/", "/winget/packages/", "/chocolatey/"];
    let packaged = PREFIXES.iter().any(|prefix| text.starts_with(prefix)) && !text.starts_with("/usr/local/bin/");
    if packaged || FOLDERS.iter().any(|folder| text.contains(folder)) {
        return Install::Unmanaged(Unmanaged::PackageManager);
    }
    // TurboCord.app/Contents/MacOS/turbocord
    match exe.ancestors().nth(3) {
        Some(bundle) if bundle.extension().is_some_and(|e| e == "app") => Install::Bundle(bundle.into()),
        _ => Install::Executable(exe),
    }
}

/// Replacing a file takes the right to write in its folder.
fn writable(path: &Path) -> bool {
    path.parent().is_some_and(|dir| tempfile::Builder::new().prefix(".turbocord").tempfile_in(dir).is_ok())
}

/// Windows spells canonical paths `\\?\C:\..`, which many programs refuse.
fn strip_verbatim(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
        Some(plain) if !plain.starts_with("UNC") => plain.into(),
        _ => path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exe(path: &str) -> Install {
        classify(Context { exe: path.into(), ..Default::default() })
    }

    #[test]
    fn recognises_each_kind_of_installation() {
        use Unmanaged::*;
        assert_eq!(exe("/home/me/turbocord/turbocord"), Install::Executable("/home/me/turbocord/turbocord".into()));
        assert_eq!(exe("/usr/local/bin/turbocord"), Install::Executable("/usr/local/bin/turbocord".into()));
        assert_eq!(
            exe("/Applications/TurboCord.app/Contents/MacOS/turbocord"),
            Install::Bundle("/Applications/TurboCord.app".into())
        );
        for (path, reason) in [
            ("/usr/bin/turbocord", PackageManager),
            ("/nix/store/abc-turbocord/bin/turbocord", PackageManager),
            ("/opt/homebrew/Cellar/turbocord/1.0/bin/turbocord", PackageManager),
            (r"C:\Users\me\scoop\apps\turbocord\current\turbocord.exe", PackageManager),
            ("/private/var/folders/x/AppTranslocation/1/d/TurboCord.app/Contents/MacOS/turbocord", Translocated),
        ] {
            assert_eq!(exe(path), Install::Unmanaged(reason), "{path}");
        }
        assert_eq!(
            classify(Context { exe: "/app/bin/turbocord".into(), flatpak: true, ..Default::default() }),
            Install::Unmanaged(Flatpak)
        );
    }

    #[test]
    fn the_variables_of_another_appimage_do_not_count() {
        let context = |exe: &str| Context {
            exe: exe.into(),
            appimage: Some("/home/me/Some.AppImage".into()),
            appdir: Some("/tmp/.mount_Some".into()),
            ..Default::default()
        };
        assert_eq!(
            classify(context("/tmp/.mount_Some/usr/bin/turbocord")),
            Install::AppImage("/home/me/Some.AppImage".into())
        );
        assert_eq!(classify(context("/home/me/turbocord")), Install::Executable("/home/me/turbocord".into()));
    }

    #[test]
    fn what_to_start_later() {
        let own = |exe: &str, image: Option<&str>, folder: Option<&str>| {
            own_appimage(Path::new(exe), image.map(Into::into), folder.map(Into::into))
        };
        let (image, folder) = (Some("/home/me/Some.AppImage"), Some("/tmp/.mount_Some"));
        assert_eq!(own("/tmp/.mount_Some/usr/bin/turbocord", image, folder), image.map(Into::into));
        // Started from the terminal of another AppImage.
        assert_eq!(own("/home/me/turbocord", image, folder), None);
        assert_eq!(own("/home/me/turbocord", image, None), None);
    }

    #[test]
    fn write_access_is_really_tried() {
        let dir = tempfile::tempdir().unwrap();
        assert!(writable(&dir.path().join("turbocord")));
        assert!(!writable(Path::new("/nonexistent/turbocord")));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn plain_windows_paths() {
        assert_eq!(strip_verbatim(r"\\?\C:\a\b.exe".into()), PathBuf::from(r"C:\a\b.exe"));
        assert_eq!(strip_verbatim(r"\\?\UNC\server\b.exe".into()), PathBuf::from(r"\\?\UNC\server\b.exe"));
    }
}
