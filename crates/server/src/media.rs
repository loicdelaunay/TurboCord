//! Pictures and attachments: receiving, resizing, serving.

use crate::{
    app::{App, Tx},
    error::{Error, Result},
    id::{hex, now_ms, random, sha256},
    store::{RowExt, Sql, ToDb},
};
use anyhow::Context;
use axum::{
    Router,
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, Path, Query, Request, State},
    http::{
        HeaderMap, HeaderName, HeaderValue, StatusCode,
        header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_SECURITY_POLICY, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS},
    },
    response::{IntoResponse, Response},
    routing::{get, put},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use futures::{Stream, StreamExt};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, metadata::Orientation};
use rusqlite::Connection;
use serde::Deserialize;
use std::{
    fs,
    io::Cursor,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{io::AsyncWriteExt, time::timeout};
use tower::ServiceExt;
use tower_http::services::ServeFile;
use turbocord_model::Snowflake;

const MAX_CACHE: u64 = 256 << 20;
/// Side of the pictures kept for avatars, icons and banners.
pub const MAX_SIDE: u32 = 1024;
/// Raw GIFs are kept as they are, to stay animated.
const MAX_GIF: usize = 4 << 20;
/// Phones make pictures of 24 million pixels, some of them and many cameras of 32 or a
/// little more. Reading one takes up to nine bytes of memory for each (a progressive
/// JPEG), however small the file.
const MAX_PIXELS: u64 = 33_000_000;
const STALE_UPLOAD_MS: u64 = 24 * 3_600_000;
/// An upload that stops moving is abandoned.
const SILENCE: Duration = Duration::from_secs(60);
const MAX_PENDING_UPLOADS: u32 = 50;

pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/attachments/{channel}/{id}/{filename}", get(attachment))
        .route("/avatars/{owner}/{file}", get(picture))
        .route("/banners/{owner}/{file}", get(picture))
        .route("/icons/{owner}/{file}", get(picture))
        .route("/channel-icons/{owner}/{file}", get(picture))
        .route("/role-icons/{owner}/{file}", get(picture))
        .route("/guild-events/{owner}/{file}", get(picture))
        .route("/guilds/{guild}/users/{owner}/avatars/{file}", get(member_avatar))
        .route("/emojis/{file}", get(emoji))
        .route("/stickers/{file}", get(sticker))
        .route("/stream-previews/{file}", get(stream_preview))
        .route("/uploads/{blob}", put(upload).layer(DefaultBodyLimit::disable()))
}

// ---- Resized pictures -----------------------------------------------------

/// Resized pictures on disk, one directory per original. Wiped when full.
pub struct Cache {
    dir: PathBuf,
    size: AtomicU64,
}

impl Cache {
    pub fn open(dir: PathBuf) -> anyhow::Result<Self> {
        fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
        let files = fs::read_dir(&dir)?.flatten().filter_map(|d| fs::read_dir(d.path()).ok()).flatten().flatten();
        let size = files.filter_map(|f| Some(f.metadata().ok()?.len())).sum();
        Ok(Self { dir, size: AtomicU64::new(size) })
    }

    fn put(&self, original: &str, side: u32, data: &[u8]) -> std::io::Result<()> {
        let len = data.len() as u64;
        if self.size.fetch_add(len, Ordering::Relaxed) + len > MAX_CACHE {
            fs::remove_dir_all(&self.dir)?;
            self.size.store(len, Ordering::Relaxed);
        }
        let dir = self.dir.join(original);
        fs::create_dir_all(&dir)?;
        // Readers must never see half a file.
        let partial = dir.join(format!("{side}.{}", hex(&random::<4>())));
        fs::write(&partial, data)?;
        fs::rename(partial, dir.join(side.to_string()))
    }

    pub fn forget(&self, original: &str) {
        let _ = fs::remove_dir_all(self.dir.join(original));
    }
}

fn unreadable() -> Error {
    Error::field("image", "IMAGE_INVALID", "This picture cannot be read.")
}

/// The picture as it is stored, and how it has to be turned.
fn decode(data: &[u8]) -> Result<(DynamicImage, Orientation)> {
    let invalid = |_| unreadable();
    let mut reader = ImageReader::new(Cursor::new(data)).with_guessed_format()?;
    let mut limits = Limits::default();
    (limits.max_image_width, limits.max_image_height, limits.max_alloc) = (Some(10_000), Some(10_000), Some(128 << 20));
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(invalid)?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(unreadable());
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    Ok((DynamicImage::from_decoder(decoder).map_err(invalid)?, orientation))
}

/// Upright, with at most `side` pixels on each side.
fn fit(mut image: DynamicImage, orientation: Orientation, side: u32) -> DynamicImage {
    let (width, height) = (image.width(), image.height());
    let longest = width.max(height);
    if longest > side {
        let scale = |n: u32| (f64::from(n) * f64::from(side) / f64::from(longest)).round().max(1.0) as u32;
        let (to_width, to_height) = (scale(width), scale(height));
        // Resizing works on a copy of sixteen bytes for each pixel: a small file could
        // take all the memory of a small server. This coarser reduction first does not.
        if longest > 2 * side {
            image = image.thumbnail_exact((2 * to_width).min(width), (2 * to_height).min(height));
        }
        image = image.resize_exact(to_width, to_height, image::imageops::FilterType::Triangle);
    }
    // Last, for turning makes a copy too.
    image.apply_orientation(orientation);
    image
}

/// At most `side` pixels on each side, as PNG if something is transparent and
/// as JPEG otherwise. Metadata such as the location does not survive.
fn shrink(data: &[u8], side: u32) -> Result<Vec<u8>> {
    let (image, orientation) = decode(data)?;
    let image = fit(image, orientation, side);
    let mut out = Cursor::new(Vec::new());
    if image.color().has_alpha() && image.to_rgba8().pixels().any(|p| p.0[3] < 255) {
        image.write_to(&mut out, ImageFormat::Png)?;
    } else {
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88);
        image.to_rgb8().write_with_encoder(encoder)?;
    }
    Ok(out.into_inner())
}

/// The picture named `key` at a power-of-two size, from the cache if possible.
async fn resized(
    app: &Arc<App>,
    key: String,
    side: u32,
    original: impl FnOnce(&App) -> Result<Vec<u8>> + Send + 'static,
) -> Result<Response> {
    let side = side.clamp(16, 2048).next_power_of_two();
    let path = app.cache.dir.join(&key).join(side.to_string());
    let data = match tokio::fs::read(&path).await {
        Ok(data) => data,
        Err(_) => {
            let permit = app.imaging.clone().acquire_owned().await?;
            let app = app.clone();
            tokio::task::spawn_blocking(move || {
                let _permit = permit;
                // Several people may have asked for it while it was being made.
                if let Ok(data) = fs::read(&path) {
                    return Ok(data);
                }
                let data = match shrink(&original(&app)?, side) {
                    // Kept empty: failing takes as long as succeeding.
                    Err(Error::Field(..)) => Vec::new(),
                    made => made?,
                };
                if let Err(e) = app.cache.put(&key, side, &data) {
                    tracing::warn!("resized picture not cached: {e}");
                }
                Ok::<_, Error>(data)
            })
            .await??
        }
    };
    if data.is_empty() {
        return Err(unreadable());
    }
    let mime = image::guess_format(&data).map_or("application/octet-stream", |f| f.to_mime_type());
    Ok(file_response(mime, data))
}

fn file_response(mime: &str, data: Vec<u8>) -> Response {
    let mut response = Bytes::from(data).into_response();
    protect(response.headers_mut(), mime, None);
    response
}

/// What is served here was sent by strangers: it must never run as a page of
/// this site.
fn protect(headers: &mut HeaderMap, mime: &str, download: Option<&str>) {
    let mut set = |name: HeaderName, value: &str| {
        if let Ok(v) = HeaderValue::from_str(value) {
            headers.insert(name, v);
        }
    };
    set(CONTENT_TYPE, mime);
    set(X_CONTENT_TYPE_OPTIONS, "nosniff");
    set(CONTENT_SECURITY_POLICY, "default-src 'none'; sandbox");
    set(CACHE_CONTROL, "private, max-age=31536000, immutable");
    if let Some(name) = download {
        let kind = if shown_in_place(mime) { "inline" } else { "attachment" };
        set(CONTENT_DISPOSITION, &format!("{kind}; filename*=UTF-8''{}", percent_encode(name)));
    }
}

fn is_picture(mime: &str) -> bool {
    matches!(mime, "image/png" | "image/jpeg" | "image/gif" | "image/webp")
}

fn shown_in_place(mime: &str) -> bool {
    let media = ["image/avif", "image/bmp", "video/mp4", "video/webm", "video/quicktime"];
    is_picture(mime) || media.contains(&mime) || mime.starts_with("audio/")
}

pub fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Keeps a name recognizable while making it harmless on any system.
pub fn clean_filename(name: &str) -> String {
    let safe = |c: char| !c.is_control() && !r#"/\:*?"<>|"#.contains(c) && !('\u{202a}'..='\u{202e}').contains(&c);
    let name: String = name.trim_start_matches('.').chars().map(|c| if safe(c) { c } else { '_' }).collect();
    let name = name.trim();
    // Keep the end: that is where the extension is.
    let skip = name.chars().count().saturating_sub(100);
    let name: String = name.chars().skip(skip).collect();
    if name.is_empty() { "file".into() } else { name }
}

// ---- Avatars, icons, banners, emojis --------------------------------------

/// A picture sent as a `data:` URI, checked and ready to be stored.
pub struct Picture {
    pub hash: String,
    pub animated: bool,
    mime: &'static str,
    data: Vec<u8>,
}

impl Picture {
    /// In bytes.
    pub fn size(&self) -> usize {
        self.data.len()
    }

    pub fn into_data(self) -> Vec<u8> {
        self.data
    }
}

impl App {
    pub async fn read_picture(self: &Arc<Self>, field: &'static str, uri: String, side: u32) -> Result<Picture> {
        let permit = self.imaging.clone().acquire_owned().await?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let invalid = || Error::field(field, "IMAGE_INVALID", "Must be a PNG, JPEG, GIF or WebP picture.");
            let (_, encoded) =
                uri.strip_prefix("data:image/").and_then(|r| r.split_once(";base64,")).ok_or_else(invalid)?;
            let data = BASE64_STANDARD.decode(encoded).map_err(|_| invalid())?;
            let small = shrink(&data, side).map_err(|_| invalid())?;
            let animated = image::guess_format(&data).ok() == Some(ImageFormat::Gif) && data.len() <= MAX_GIF;
            let data = if animated { data } else { small };
            let mime = image::guess_format(&data)?.to_mime_type();
            let hash = format!("{}{}", if animated { "a_" } else { "" }, hex(&sha256(&data)[..16]));
            Ok(Picture { hash, animated, mime, data })
        })
        .await?
    }

    /// Reads a field of a partial update: absent, `null` or a new picture.
    pub async fn read_picture_change(
        self: &Arc<Self>,
        field: &'static str,
        change: Option<Option<String>>,
    ) -> Result<Option<Option<Picture>>> {
        Ok(match change {
            None => None,
            Some(None) => Some(None),
            // Some clients send back the current hash when nothing changed.
            Some(Some(uri)) if !uri.starts_with("data:") => None,
            Some(Some(uri)) => Some(Some(self.read_picture(field, uri, MAX_SIDE).await?)),
        })
    }
}

impl Tx<'_> {
    pub fn store_picture(&self, owner: Snowflake, hash: &str, p: &Picture) -> Result<()> {
        if stored(self)? + p.size() as u64 > self.app.config.limits.total_storage_mb << 20 {
            return Err(Error::STORAGE_FULL);
        }
        self.run(
            "INSERT OR REPLACE INTO images (owner_id, hash, mime, data) VALUES (?, ?, ?, ?)",
            (owner.db(), hash, p.mime, &p.data),
        )?;
        Ok(())
    }

    /// Stores or clears the picture in `column` of the row `owner`.
    pub fn set_picture(
        &self,
        table: &'static str,
        column: &'static str,
        owner: Snowflake,
        picture: Option<&Picture>,
    ) -> Result<()> {
        if let Some(p) = picture {
            self.store_picture(owner, &p.hash, p)?;
        }
        self.run(&format!("UPDATE {table} SET {column} = ? WHERE id = ?"), (picture.map(|p| &p.hash), owner.db()))?;
        self.tidy_pictures(owner)
    }

    /// Deletes the pictures of `owner` that nothing refers to any more.
    pub fn tidy_pictures(&self, owner: Snowflake) -> Result<()> {
        self.run(
            "DELETE FROM images WHERE owner_id = ?1 AND NOT EXISTS (SELECT 1 FROM (
                 SELECT avatar AS used FROM users WHERE id = ?1
                 UNION ALL SELECT banner FROM users WHERE id = ?1
                 UNION ALL SELECT avatar FROM members WHERE user_id = ?1
                 UNION ALL SELECT icon FROM guilds WHERE id = ?1
                 UNION ALL SELECT banner FROM guilds WHERE id = ?1
                 UNION ALL SELECT icon FROM channels WHERE id = ?1
                 UNION ALL SELECT icon FROM roles WHERE id = ?1
                 UNION ALL SELECT avatar FROM webhooks WHERE id = ?1
                 UNION ALL SELECT image FROM scheduled_events WHERE id = ?1
             ) WHERE used = hash)",
            [owner.db()],
        )?;
        Ok(())
    }
}

#[derive(Deserialize)]
struct Sizes {
    size: Option<u32>,
    width: Option<u32>,
    height: Option<u32>,
}

async fn picture(
    State(app): State<Arc<App>>,
    Path((owner, file)): Path<(Snowflake, String)>,
    Query(sizes): Query<Sizes>,
) -> Result<Response> {
    let (hash, extension) = file.rsplit_once('.').unwrap_or((&file, "png"));
    let animated = extension == "gif";
    serve_picture(&app, owner, hash.to_owned(), animated, sizes.size).await
}

/// Kept with the other pictures of the user.
async fn member_avatar(
    app: State<Arc<App>>,
    Path((_, owner, file)): Path<(Snowflake, Snowflake, String)>,
    sizes: Query<Sizes>,
) -> Result<Response> {
    picture(app, Path((owner, file)), sizes).await
}

async fn emoji(State(app): State<Arc<App>>, Path(file): Path<String>, Query(sizes): Query<Sizes>) -> Result<Response> {
    let (id, extension) = file.rsplit_once('.').unwrap_or((&file, "png"));
    let id = id.parse().map_err(|_| Error::NOT_FOUND)?;
    serve_picture(&app, id, String::new(), extension == "gif", sizes.size).await
}

/// Of a screen being shared, for as long as it is.
async fn stream_preview(State(app): State<Arc<App>>, Path(file): Path<String>) -> Result<Response> {
    let name = file.split('.').next().unwrap_or_default();
    let data = crate::voice::streams::preview(&app, name).ok_or(Error::NOT_FOUND)?;
    let mime = image::guess_format(&data).map_or("application/octet-stream", |f| f.to_mime_type());
    Ok(file_response(mime, data.to_vec()))
}

/// As it was sent, for the animated ones to stay so.
async fn sticker(State(app): State<Arc<App>>, Path(file): Path<String>) -> Result<Response> {
    let id = file.split('.').next().unwrap_or_default();
    let id: Snowflake = id.parse().map_err(|_| Error::NOT_FOUND)?;
    let (mime, data) = app
        .read(move |cx| {
            let sql = "SELECT mime, data FROM images WHERE owner_id = ? AND hash = 'sticker'";
            cx.one(sql, [id.db()], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))?.ok_or(Error::NOT_FOUND)
        })
        .await?;
    Ok(file_response(&mime, data))
}

/// Side of a sticker, as on Discord.
const STICKER_SIDE: u32 = 320;
/// Beyond it an animated sticker is refused; the others are made smaller.
const MAX_STICKER: usize = 512 << 10;

/// Checks a sticker and tells its format.
pub fn read_sticker(data: Vec<u8>) -> Result<(turbocord_model::StickerFormat, Picture)> {
    use image::codecs::png::PngDecoder;
    use turbocord_model::StickerFormat;
    let invalid = || Error::field("file", "STICKER_INVALID", "Must be a PNG, APNG or GIF picture of 512 KB at most.");
    let format = match image::guess_format(&data).map_err(|_| invalid())? {
        ImageFormat::Gif => StickerFormat::Gif,
        ImageFormat::Png => {
            let decoder = PngDecoder::new(Cursor::new(&data)).map_err(|_| invalid())?;
            if decoder.is_apng().map_err(|_| invalid())? { StickerFormat::Apng } else { StickerFormat::Png }
        }
        _ => StickerFormat::Png,
    };
    let (image, orientation) = decode(&data).map_err(|_| invalid())?;
    let fits = image.width() <= STICKER_SIDE && image.height() <= STICKER_SIDE;
    let animated = format != StickerFormat::Png;
    if animated && (!fits || data.len() > MAX_STICKER) {
        let message = format!("An animated sticker is {STICKER_SIDE} pixels wide and 512 KB at most.");
        return Err(Error::field("file", "STICKER_TOO_LARGE", message));
    }
    let data = if animated {
        data
    } else {
        // Written again even when it fits: metadata does not survive.
        let small = fit(image, orientation, STICKER_SIDE);
        let mut out = Cursor::new(Vec::new());
        small.write_to(&mut out, ImageFormat::Png)?;
        out.into_inner()
    };
    let mime = if format == StickerFormat::Gif { "image/gif" } else { "image/png" };
    Ok((format, Picture { hash: "sticker".into(), animated, mime, data }))
}

async fn serve_picture(
    app: &Arc<App>,
    owner: Snowflake,
    hash: String,
    animated: bool,
    side: Option<u32>,
) -> Result<Response> {
    const FIND: &str = "SELECT data FROM images WHERE owner_id = ? AND hash = ?";
    let key = hash.clone();
    let mime: String = app
        .read(move |cx| {
            let find = "SELECT mime FROM images WHERE owner_id = ? AND hash = ?";
            cx.one(find, (owner.db(), &key), |r| r.get(0))?.ok_or(Error::NOT_FOUND)
        })
        .await?;
    let load = {
        let hash = hash.clone();
        move |app: &App| Ok(app.db.reader().value::<Vec<u8>>(FIND, (owner.db(), &hash))?)
    };
    let still = mime == "image/gif" && !animated;
    if (mime == "image/gif" && animated) || (side.is_none() && !still) {
        let shared = app.clone();
        let data = tokio::task::spawn_blocking(move || load(&shared)).await??;
        return Ok(file_response(&mime, data));
    }
    // The database vouches for `hash`: it is safe in a file name.
    resized(app, format!("{owner}{hash}"), side.unwrap_or(MAX_SIDE).min(MAX_SIDE), load).await
}

// ---- Attachments ----------------------------------------------------------

async fn attachment(
    State(app): State<Arc<App>>,
    Path((channel, id, filename)): Path<(Snowflake, Snowflake, String)>,
    Query(sizes): Query<Sizes>,
    request: Request,
) -> Result<Response> {
    let find = "SELECT blob, content_type, filename FROM attachments WHERE id = ? AND channel_id = ?";
    let (blob, mime, stored): (String, String, String) = app
        .read(move |cx| Ok(cx.one(find, [id.db(), channel.db()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?))
        .await?
        .filter(|(_, _, name)| *name == filename)
        .ok_or(Error::NOT_FOUND)?;
    let path = app.blob_path(&blob);
    if let Some(side) = sizes.size.or(sizes.width.max(sizes.height)).filter(|_| is_picture(&mime)) {
        return resized(&app, blob, side, move |_| Ok(fs::read(path)?)).await;
    }
    let mime = if shown_in_place(&mime) { mime.as_str() } else { "application/octet-stream" };
    let mut response = ServeFile::new(path).oneshot(request).await?.map(Body::new);
    if response.status().is_success() {
        protect(response.headers_mut(), mime, Some(&stored));
    }
    Ok(response)
}

/// A file waiting for its message.
pub struct Upload {
    pub filename: String,
    pub size: u64,
}

/// Bytes kept for everyone. A forwarded file is only there once.
fn stored(conn: &Connection) -> Result<u64> {
    let sum: i64 = conn.value(
        "SELECT (SELECT coalesce(sum(size), 0) FROM (SELECT DISTINCT blob, size FROM attachments))
              + (SELECT coalesce(sum(size), 0) FROM uploads)
              + (SELECT coalesce(sum(length(data)), 0) FROM images)",
        [],
    )?;
    Ok(sum as u64)
}

/// Books space for files about to be sent and returns the names they are
/// stored under. Abandoned ones are cleared on the way.
pub fn reserve(tx: &mut Tx, user: Snowflake, files: &[Upload]) -> Result<Vec<String>> {
    let old = now_ms().saturating_sub(STALE_UPLOAD_MS).db();
    let stale = tx.all("DELETE FROM uploads WHERE created_at < ? RETURNING blob", [old], |r| r.get(0))?;
    tx.delete_blobs(stale);

    let limits = &tx.app.config.limits;
    let (max_file, max_user, max_total) =
        (limits.file_mb << 20, limits.user_storage_mb << 20, limits.total_storage_mb << 20);
    if files.iter().any(|f| f.size > max_file) {
        return Err(Error::TOO_LARGE);
    }
    let pending: u32 = tx.value("SELECT count(*) FROM uploads WHERE user_id = ?", [user.db()])?;
    let wanted: u64 = files.iter().map(|f| f.size).sum();
    let own: i64 = tx.value(
        "SELECT (SELECT coalesce(sum(size), 0) FROM (SELECT DISTINCT blob, size FROM attachments WHERE user_id = ?1))
              + (SELECT coalesce(sum(size), 0) FROM uploads WHERE user_id = ?1)",
        [user.db()],
    )?;
    if pending + files.len() as u32 > MAX_PENDING_UPLOADS
        || own as u64 + wanted > max_user
        || stored(tx)? + wanted > max_total
    {
        return Err(Error::STORAGE_FULL);
    }
    let mut blobs = Vec::with_capacity(files.len());
    for f in files {
        let blob = hex(&random::<16>());
        tx.run(
            "INSERT INTO uploads (blob, user_id, filename, size, created_at) VALUES (?, ?, ?, ?, ?)",
            (&blob, user.db(), clean_filename(&f.filename), f.size.db(), now_ms().db()),
        )?;
        blobs.push(blob);
    }
    Ok(blobs)
}

/// The name of the upload is its secret: no token is asked for, as on Discord.
async fn upload(State(app): State<Arc<App>>, Path(blob): Path<String>, body: Body) -> Result<StatusCode> {
    let name = blob.clone();
    let max = app
        .read(move |cx| Ok(cx.one("SELECT size FROM uploads WHERE blob = ? AND stored = 0", [&name], |r| r.uint(0))?))
        .await?
        .ok_or(Error::UNKNOWN_UPLOAD)?;
    receive(&app, &blob, max, body.into_data_stream()).await?;
    Ok(StatusCode::OK)
}

/// Writes the content of a reserved upload to disk.
pub async fn receive<E: Into<axum::BoxError>>(
    app: &Arc<App>,
    blob: &str,
    max: u64,
    mut data: impl Stream<Item = Result<Bytes, E>> + Unpin,
) -> Result<()> {
    let path = app.blob_path(blob);
    let partial = path.with_extension(hex(&random::<4>()));
    let write = async {
        if let Some(dir) = path.parent() {
            tokio::fs::create_dir_all(dir).await?;
        }
        let mut file = tokio::fs::File::create_new(&partial).await?;
        let mut size = 0;
        while let Some(chunk) = timeout(SILENCE, data.next()).await? {
            let chunk = chunk.map_err(|_| Error::Known(400, 0, "The upload was interrupted"))?;
            size += chunk.len() as u64;
            if size > max {
                return Err(Error::TOO_LARGE);
            }
            file.write_all(&chunk).await?;
        }
        file.flush().await?;
        Ok(size)
    };
    let size = match write.await {
        Ok(size) => size,
        Err(e) => {
            let _ = tokio::fs::remove_file(&partial).await;
            return Err(e);
        }
    };
    let (blob, received) = (blob.to_owned(), partial.clone());
    let kept = app
        .write(move |tx| {
            // Only the header is read.
            let dimensions = ImageReader::open(&received)?.with_guessed_format()?.into_dimensions().ok().unzip();
            let sql = "UPDATE uploads SET stored = 1, size = ?, width = ?, height = ? WHERE blob = ? AND stored = 0";
            let kept = tx.run(sql, (size.db(), dimensions.0, dimensions.1, &blob))? > 0;
            if kept {
                fs::rename(&received, &path)?;
            }
            Ok(kept)
        })
        .await;
    if !matches!(kept, Ok(true)) {
        // Cancelled in the meantime, or sent twice: a message may already show the first.
        let _ = tokio::fs::remove_file(&partial).await;
    }
    kept.map(drop)
}

pub fn content_type(filename: &str) -> &'static str {
    mime_guess::from_path(filename).first_raw().unwrap_or("application/octet-stream")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filenames_lose_what_is_dangerous() {
        assert_eq!(clean_filename("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(clean_filename("photo d'été.png"), "photo d'été.png");
        assert_eq!(clean_filename("evil\u{202e}gnp.exe"), "evil_gnp.exe");
        assert_eq!(clean_filename("..."), "file");
        assert!(clean_filename(&format!("{}.png", "a".repeat(500))).ends_with("a.png"));
        assert_eq!(percent_encode("é ?.png"), "%C3%A9%20%3F.png");
    }

    #[test]
    fn pictures_shrink_and_keep_transparency() {
        let encode = |image: DynamicImage| {
            let mut out = Cursor::new(Vec::new());
            image.write_to(&mut out, ImageFormat::Png).unwrap();
            out.into_inner()
        };
        let opaque = shrink(&encode(DynamicImage::new_rgb8(300, 100)), 64).unwrap();
        assert_eq!(image::guess_format(&opaque).unwrap(), ImageFormat::Jpeg);
        let small = image::load_from_memory(&opaque).unwrap();
        assert_eq!((small.width(), small.height()), (64, 21));
        let clear = shrink(&encode(DynamicImage::new_rgba8(10, 10)), 64).unwrap();
        assert_eq!(image::guess_format(&clear).unwrap(), ImageFormat::Png);
        assert!(shrink(b"<svg/>", 64).is_err());
        // A few kilobytes that would take a hundred million bytes to read.
        let grey = |side| encode(DynamicImage::new_luma8(side, side));
        assert!(shrink(&grey(10_000), 64).is_err() && shrink(&grey(5000), 64).is_ok());
        // What cameras of 32 and 33 million pixels make.
        for (width, height) in [(6960, 4640), (6528, 4896), (7008, 4672)] {
            assert!(shrink(&encode(DynamicImage::new_luma8(width, height)), 64).is_ok(), "{width}x{height}");
        }
    }

    #[test]
    fn large_pictures_are_reduced_in_two_steps_then_turned() {
        // Red on the left, blue on the right, to be turned a quarter clockwise.
        let image =
            image::RgbImage::from_fn(1200, 400, |x, _| image::Rgb(if x < 600 { [255, 0, 0] } else { [0, 0, 255] }));
        let upright = fit(image.into(), Orientation::Rotate90, 60).to_rgb8();
        assert_eq!(upright.dimensions(), (20, 60));
        let line = image::RgbImage::new(5000, 1).into();
        assert_eq!(fit(line, Orientation::NoTransforms, 64).to_rgb8().dimensions(), (64, 1));
        assert_eq!((upright.get_pixel(10, 2).0, upright.get_pixel(10, 57).0), ([255, 0, 0], [0, 0, 255]));
    }
}
