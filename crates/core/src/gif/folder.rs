use super::{GifError, GifItem, GifPage, GifProvider, GifSource, matches, words};
use futures::future::BoxFuture;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

/// Images of a folder, found by their name.
pub struct Folder(pub PathBuf);

const PAGE: usize = 50;
const MAX_FILES: usize = 5000;
/// Entries looked at, so that a folder such as the root of a disk ends too.
const MAX_ENTRIES: usize = 50_000;
const MAX_DEPTH: usize = 4;

impl GifProvider for Folder {
    fn source(&self) -> GifSource {
        GifSource::Folder
    }

    fn page<'a>(&'a self, query: &'a str, cursor: u32) -> BoxFuture<'a, Result<GifPage, GifError>> {
        let (root, words) = (self.0.clone(), words(query));
        Box::pin(async move {
            let read = tokio::task::spawn_blocking(move || {
                let files = scan(&root)?;
                let mut found = files.iter().filter(|f| matches(&words, &name(&root, f))).skip(cursor as usize);
                let items: Vec<_> = found.by_ref().take(PAGE).map(|f| item(&root, f)).collect();
                let next = found.next().map(|_| cursor + PAGE as u32);
                Ok(GifPage { items, next })
            });
            read.await.map_err(|_| GifError::Folder)?
        })
    }
}

/// Path from the folder: sub-folders are often categories.
fn name(root: &Path, file: &Path) -> String {
    file.strip_prefix(root).unwrap_or(file).with_extension("").to_string_lossy().into_owned()
}

fn scan(root: &Path) -> Result<Vec<PathBuf>, GifError> {
    let mut files = Vec::new();
    let mut folders = vec![(root.to_owned(), 0)];
    let mut seen = 0;
    while let Some((folder, depth)) = folders.pop() {
        let Ok(entries) = fs::read_dir(&folder) else {
            if depth == 0 {
                return Err(GifError::Folder);
            }
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if files.len() == MAX_FILES || seen > MAX_ENTRIES {
                folders.clear();
                break;
            }
            // Links are not followed: they can go around in circles.
            let Ok(kind) = entry.file_type() else { continue };
            let path = entry.path();
            if kind.is_dir() && depth < MAX_DEPTH {
                folders.push((path, depth + 1));
            } else if kind.is_file()
                && path.extension().is_some_and(|e| ["gif", "webp", "apng"].iter().any(|k| e.eq_ignore_ascii_case(k)))
            {
                files.push(path);
            }
        }
    }
    files.sort_unstable();
    Ok(files)
}

fn item(root: &Path, file: &Path) -> GifItem {
    let (width, height) = gif_size(file).unwrap_or_default();
    GifItem {
        source: GifSource::Folder,
        id: file.to_string_lossy().into_owned(),
        title: name(root, file),
        url: String::new(),
        file: Some(file.to_owned()),
        animation: String::new(),
        preview: String::new(),
        width,
        height,
    }
}

/// From the first bytes of a GIF. Other formats are measured when displayed.
fn gif_size(file: &Path) -> Option<(u32, u32)> {
    let mut header = [0; 10];
    fs::File::open(file).ok()?.read_exact(&mut header).ok()?;
    let [b'G', b'I', b'F', b'8', _, _, w0, w1, h0, h1] = header else { return None };
    Some((u16::from_le_bytes([w0, w1]).into(), u16::from_le_bytes([h0, h1]).into()))
}
