use crate::parse::{Parsed, Problem, ProblemKind};
use crate::theme::{Theme, slug, valid_id};
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const MAX_FILE: u64 = 64 << 10;
const MAX_THEMES: usize = 500;

/// Built in, so that a theme is available whatever happens to the disk. The
/// first one is the default.
const BUILT_IN: &[&str] = &[
    include_str!("../../../themes/turbocord.toml"),
    include_str!("../../../themes/blurple.toml"),
    include_str!("../../../themes/amoled.toml"),
    include_str!("../../../themes/forest.toml"),
    include_str!("../../../themes/ocean.toml"),
    include_str!("../../../themes/ember.toml"),
    include_str!("../../../themes/high-contrast.toml"),
    include_str!("../../../themes/pastel.toml"),
    include_str!("../../../themes/terminal.toml"),
    include_str!("../../../themes/graphite.toml"),
];

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Io(#[from] io::Error),
    /// Longer than any theme, so probably not one.
    #[error("the file is too big to be a theme")]
    TooBig,
    #[error("the theme has errors: {}", .0.iter().map(ToString::to_string).collect::<Vec<_>>().join("; "))]
    Invalid(Vec<Problem>),
    /// Ask the user, then call again with `replace`.
    #[error("a theme named `{0}` is already installed")]
    Exists(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    BuiltIn,
    File(PathBuf),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub theme: Theme,
    pub source: Source,
    pub warnings: Vec<Problem>,
}

/// A file of the themes folder that cannot be used.
#[derive(Debug)]
pub struct Broken {
    pub path: PathBuf,
    pub error: Error,
}

/// Every theme available: built in, then the user's by name.
#[derive(Debug, Default)]
pub struct Library {
    pub entries: Vec<Entry>,
    pub broken: Vec<Broken>,
}

impl Library {
    pub fn built_in() -> Self {
        let parse = |text| {
            // A test guarantees that they are all valid.
            let Parsed { theme, warnings } = Theme::parse(text, "").ok()?;
            Some(Entry { theme, source: Source::BuiltIn, warnings })
        };
        Self { entries: BUILT_IN.iter().filter_map(|text| parse(text)).collect(), broken: Vec::new() }
    }

    /// Reads the built-in themes and those of `dir`, which may not exist. A file
    /// with the id of a built-in theme replaces it.
    pub fn load(dir: &Path) -> Self {
        let mut library = Self::built_in();
        let mut paths: Vec<_> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| path.extension() == Some(OsStr::new("toml")))
            .take(MAX_THEMES)
            .collect();
        paths.sort_unstable();

        let mut mine: Vec<Entry> = Vec::new();
        for path in paths {
            match read(&path) {
                Ok(Parsed { mut theme, mut warnings }) => {
                    let taken = |id: &str| mine.iter().any(|e| e.theme.id == id);
                    // A copied file whose id was left unchanged must still show up.
                    if taken(&theme.id) {
                        warnings.push(Problem {
                            line: 1,
                            column: 1,
                            field: "id".into(),
                            kind: ProblemKind::DuplicateId,
                        });
                        let base = stem_id(&path);
                        theme.id = base.clone();
                        for n in 2.. {
                            if !taken(&theme.id) {
                                break;
                            }
                            theme.id = format!("{base}-{n}");
                        }
                    }
                    mine.push(Entry { theme, source: Source::File(path), warnings });
                }
                Err(error) => library.broken.push(Broken { path, error }),
            }
        }
        mine.sort_by_cached_key(|e| e.theme.name.to_lowercase());
        library.entries.retain(|e| !mine.iter().any(|m| m.theme.id == e.theme.id));
        library.entries.extend(mine);
        library
    }

    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.theme.id == id)
    }

    /// The theme `id`, or the default one if it is gone or broken.
    pub fn get_or_default(&self, id: &str) -> Option<&Entry> {
        self.get(id).or_else(|| self.entries.first())
    }
}

/// Writes `theme` to its file in `dir`. Comments of a file edited by hand are lost.
pub fn save(dir: &Path, theme: &Theme) -> Result<PathBuf, Error> {
    if !valid_id(&theme.id) {
        // The id becomes a file name: never let it leave the folder.
        let problem = Problem { line: 1, column: 1, field: "id".into(), kind: ProblemKind::InvalidId };
        return Err(Error::Invalid(vec![problem]));
    }
    fs::create_dir_all(dir)?;
    let path = dir.join(format!("{}.toml", theme.id));
    write(&path, theme.to_toml().as_bytes())?;
    Ok(path)
}

/// Copies a theme file, comments included, into `dir`.
pub fn import(dir: &Path, file: &Path, replace: bool) -> Result<Theme, Error> {
    let text = read_text(file)?;
    let theme = Theme::parse(&text, &stem_id(file)).map_err(Error::Invalid)?.theme;
    let path = dir.join(format!("{}.toml", theme.id));
    // The id may also belong to a file with another name.
    let owner = Library::load(dir).entries.into_iter().find_map(|e| match e.source {
        Source::File(path) if e.theme.id == theme.id => Some(path),
        _ => None,
    });
    if !replace && (owner.is_some() || path.exists()) {
        return Err(Error::Exists(theme.id));
    }
    fs::create_dir_all(dir)?;
    write(&owner.unwrap_or(path), text.as_bytes())?;
    Ok(theme)
}

/// Writes a theme anywhere, to be shared.
pub fn export(entry: &Entry, to: &Path) -> Result<(), Error> {
    match &entry.source {
        // Keep the author's comments.
        Source::File(path) => write(to, read_text(path)?.as_bytes())?,
        Source::BuiltIn => write(to, entry.theme.to_toml().as_bytes())?,
    }
    Ok(())
}

fn read(path: &Path) -> Result<Parsed, Error> {
    Theme::parse(&read_text(path)?, &stem_id(path)).map_err(Error::Invalid)
}

fn read_text(path: &Path) -> Result<String, Error> {
    let mut text = String::new();
    fs::File::open(path)?.take(MAX_FILE + 1).read_to_string(&mut text)?;
    if text.len() as u64 > MAX_FILE { Err(Error::TooBig) } else { Ok(text) }
}

fn stem_id(path: &Path) -> String {
    slug(&path.file_stem().unwrap_or_default().to_string_lossy())
}

/// Replaces the file in one step: a crash never leaves half a theme.
fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut partial = path.as_os_str().to_owned();
    partial.push(".partial");
    let result =
        fs::File::create(&partial).and_then(|mut file| file.write_all(bytes)).and_then(|()| fs::rename(&partial, path));
    if result.is_err() {
        let _ = fs::remove_file(&partial);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Mode, Rgb, Role};
    use std::collections::HashSet;

    fn ids(library: &Library) -> Vec<&str> {
        library.entries.iter().map(|e| e.theme.id.as_str()).collect()
    }

    #[test]
    fn built_in_themes_are_valid_and_distinct() {
        for text in BUILT_IN {
            let parsed = Theme::parse(text, "").unwrap_or_else(|e| panic!("{e:?}\n{text}"));
            assert_eq!(parsed.warnings, [], "{}", parsed.theme.id);
        }
        let library = Library::built_in();
        assert_eq!(library.entries[0].theme.id, "turbocord");
        assert_eq!(ids(&library).into_iter().collect::<HashSet<_>>().len(), BUILT_IN.len());
        // Every file of themes/ is embedded, under its own name.
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../themes");
        for path in fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
            let id = path.file_stem().unwrap().to_str().unwrap().to_owned();
            assert_eq!(library.get(&id).map(|e| &e.theme), Some(&read(&path).unwrap().theme), "{id}");
        }
    }

    #[test]
    fn built_in_themes_are_readable() {
        use gpui_kit_material_color::dynamic::{SeedScheme, Variant};
        use gpui_kit_material_color::{Color, ColorRole};

        let luminance = |c: Rgb| {
            let channel = |c: u8| {
                let c = f64::from(c) / 255.0;
                if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * channel(c.0) + 0.7152 * channel(c.1) + 0.0722 * channel(c.2)
        };
        let contrast = |a: Rgb, b: Rgb| {
            let (a, b) = (luminance(a), luminance(b));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        for name in Role::NAMES {
            let known = ColorRole::ALL.iter().any(|kit| format!("{kit:?}") == name.to_uppercase());
            assert!(known, "the kit has no role {name}");
        }
        let surfaces = [
            Role::Surface,
            Role::SurfaceDim,
            Role::SurfaceContainerLowest,
            Role::SurfaceContainerLow,
            Role::SurfaceContainer,
            Role::SurfaceContainerHigh,
            Role::SurfaceContainerHighest,
        ];

        for Entry { theme, .. } in Library::built_in().entries {
            let variant = theme.variant.name().replace('_', "").to_lowercase();
            let variant = Variant::ALL.into_iter().find(|v| format!("{v:?}").to_lowercase() == variant).unwrap();
            for dark in [false, true].into_iter().filter(|dark| theme.is_dark(*dark) == *dark) {
                let scheme = SeedScheme::new(theme.seed.to_u32())
                    .variant(variant)
                    .dark(dark)
                    .contrast(f64::from(theme.contrast))
                    .scheme();
                let color = |role: Role| {
                    let name = role.name().to_uppercase();
                    let kit = ColorRole::ALL.iter().find(|r| format!("{r:?}") == name).unwrap();
                    let derived: Color = scheme.get(*kit);
                    theme
                        .overrides
                        .get(dark)
                        .get(&role)
                        .copied()
                        .unwrap_or(Rgb::from_u32(derived.to_argb() & 0xff_ffff))
                };
                let check = |what: &str, a: Rgb, b: Rgb, least: f64| {
                    let ratio = contrast(a, b);
                    assert!(ratio >= least, "{} dark={dark}: {what} is {ratio:.2}, needs {least}", theme.id);
                };
                let text = if theme.contrast >= 1.0 { 7.0 } else { 4.5 };
                for surface in surfaces {
                    check("on_surface", color(Role::OnSurface), color(surface), text);
                    check("on_surface_variant", color(Role::OnSurfaceVariant), color(surface), text);
                }
                check("primary", color(Role::Primary), color(Role::Surface), 3.0);
                check("on_primary", color(Role::OnPrimary), color(Role::Primary), text);
                if let Some(tint) = theme.chat.deleted {
                    check("deleted", tint.get(dark), color(Role::Surface), text);
                }
                if let Some(tint) = theme.chat.own_message {
                    check("own_message", color(Role::OnSurface), tint.get(dark), text);
                }
            }
        }
    }

    #[test]
    fn user_themes_join_or_replace_the_built_in_ones() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| fs::write(dir.path().join(name), text).unwrap();
        write("zeta.toml", "name = 'Zeta'\nseed = '#123'");
        write("amoled.toml", "name = 'My black'\nseed = '#123'\nmode = 'dark'");
        write("broken.toml", "name = 'Broken'");
        write("ignored.txt", "x");
        write("huge.toml", &"#".repeat(70 << 10));

        let library = Library::load(dir.path());
        assert_eq!(library.entries.len(), BUILT_IN.len() + 1);
        assert_eq!(ids(&library)[BUILT_IN.len() - 1..], ["amoled", "zeta"]);
        assert_eq!(library.get("amoled").unwrap().theme.mode, Mode::Dark);
        assert_eq!(library.broken.len(), 2);
        assert!(library.broken.iter().any(|b| matches!(b.error, Error::TooBig)));
        assert_eq!(library.get_or_default("gone").unwrap().theme.id, "turbocord");
        assert_eq!(Library::load(Path::new("/nonexistent")).entries.len(), BUILT_IN.len());
    }

    #[test]
    fn a_copy_with_the_same_id_still_shows_up() {
        let dir = tempfile::tempdir().unwrap();
        let text = "id = 'one'\nname = 'One'\nseed = '#123'";
        for name in ["a.toml", "b.toml", "one copy.toml"] {
            fs::write(dir.path().join(name), text).unwrap();
        }
        let library = Library::load(dir.path());
        assert_eq!(ids(&library)[BUILT_IN.len()..], ["one", "b", "one-copy"]);
        assert_eq!(library.get("b").unwrap().warnings[0].kind, ProblemKind::DuplicateId);
    }

    #[test]
    fn imports_and_exports_one_file_keeping_comments() {
        let (dir, elsewhere) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let themes = dir.path().join("themes");
        let shared = elsewhere.path().join("Shared Theme.toml");
        fs::write(&shared, "# by a friend\nname = 'Shared'\nseed = '#123456'").unwrap();

        assert_eq!(import(&themes, &shared, false).unwrap().id, "shared-theme");
        assert!(matches!(import(&themes, &shared, false), Err(Error::Exists(id)) if id == "shared-theme"));
        import(&themes, &shared, true).unwrap();
        assert_eq!(fs::read_dir(&themes).unwrap().count(), 1);

        let library = Library::load(&themes);
        let out = elsewhere.path().join("out.toml");
        export(library.get("shared-theme").unwrap(), &out).unwrap();
        assert!(fs::read_to_string(&out).unwrap().starts_with("# by a friend"));
        export(&library.entries[0], &out).unwrap();
        assert_eq!(read(&out).unwrap().theme, library.entries[0].theme);

        fs::write(&shared, "id = '../../evil'\nname = 'x'\nseed = '#123'").unwrap();
        assert!(matches!(import(&themes, &shared, true), Err(Error::Invalid(_))));
    }

    #[test]
    fn saving_never_leaves_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let mut theme = Theme::new("mine", "Mine", Rgb(1, 2, 3));
        let path = save(dir.path(), &theme).unwrap();
        assert_eq!(read(&path).unwrap().theme, theme);
        theme.id = "../mine".into();
        assert!(matches!(save(dir.path(), &theme), Err(Error::Invalid(_))));
    }
}
