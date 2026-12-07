//! Local disk store and in-memory GPU texture LRU cache for PTZ preset thumbnails.
//!
//! Layout under `<DataDir>/preset-thumbs/`:
//! `<sha256_16(device_id)>/<sha256_16(preset_id)>.jpg`
//!
//! Device IDs (which can contain vendor serials) and preset IDs/names are never written
//! to filenames or log messages.

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use camdeck_core::ids::{DeviceId, PresetId};
use eframe::egui;
use sha2::{Digest, Sha256};

use crate::state::ThumbPixels;

/// Maximum thumbnail width in pixels.
pub const THUMB_MAX_W: u32 = 320;
/// Maximum thumbnail height in pixels.
pub const THUMB_MAX_H: u32 = 180;
/// Primary JPEG quality used when encoding thumbnails.
pub const JPEG_QUALITY: u8 = 80;
/// Per-file size cap in bytes enforced on both write and read (128 KiB).
pub const MAX_THUMB_BYTES: usize = 128 * 1024;
/// Maximum number of thumbnail files kept on disk across all cameras.
pub const MAX_THUMB_COUNT: usize = 256;
/// Maximum total disk footprint across all preset thumbnails (16 MiB).
pub const MAX_TOTAL_BYTES: u64 = 16 * 1024 * 1024;
/// Default in-memory GPU texture LRU cache cap (8 MiB).
pub const DEFAULT_CACHE_MAX_BYTES: usize = 8 * 1024 * 1024;

/// Files younger than this survive a prune: the list it uses may predate them.
const PRUNE_GRACE: std::time::Duration = std::time::Duration::from_secs(120);
const JPEG_FALLBACK_QUALITY: u8 = 60;
const SOURCE_MAX_SIDE: u32 = 8192;
const SOURCE_MAX_ALLOC: u64 = 128 * 1024 * 1024;
const CACHED_MAX_SIDE: u32 = 1024;
const CACHED_MAX_ALLOC: u64 = 16 * 1024 * 1024;

/// First 16 lowercase hex characters (8 bytes) of SHA-256 of `input`.
fn hash_hex(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    hex::encode(&digest[..8])
}

/// Privacy-preserving directory for one camera's preset thumbnails.
pub fn camera_dir(root: &Path, device: &DeviceId) -> PathBuf {
    root.join(hash_hex(device.as_str()))
}

/// Privacy-preserving JPEG filename for one preset.
pub fn preset_filename(preset: &PresetId) -> String {
    format!("{}.jpg", hash_hex(preset.as_str()))
}

/// Full path of the cached JPEG for `(device, preset)`.
pub fn thumb_path(root: &Path, device: &DeviceId, preset: &PresetId) -> PathBuf {
    camera_dir(root, device).join(preset_filename(preset))
}

/// Fits `w`x`h` inside [`THUMB_MAX_W`]x[`THUMB_MAX_H`], preserving aspect ratio,
/// never upscaling smaller images, and clamping both dimensions to at least 1.
pub fn fit_thumb(w: u32, h: u32) -> (u32, u32) {
    let w = w.max(1);
    let h = h.max(1);
    if w <= THUMB_MAX_W && h <= THUMB_MAX_H {
        return (w, h);
    }
    let scale = (THUMB_MAX_W as f64 / w as f64).min(THUMB_MAX_H as f64 / h as f64);
    (
        ((w as f64 * scale).round() as u32).clamp(1, THUMB_MAX_W),
        ((h as f64 * scale).round() as u32).clamp(1, THUMB_MAX_H),
    )
}

fn decode_image_limited(
    bytes: &[u8],
    max_side: u32,
    max_alloc: u64,
) -> Option<image::DynamicImage> {
    if bytes.is_empty() {
        return None;
    }
    let make_limits = || {
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(max_side);
        limits.max_image_height = Some(max_side);
        limits.max_alloc = Some(max_alloc);
        limits
    };

    let mut guessed = None;
    if let Ok(mut reader) = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()
        && let Some(fmt) = reader.format()
    {
        guessed = Some(fmt);
        reader.limits(make_limits());
        if let Ok(img) = reader.decode() {
            return Some(img);
        }
    }

    for fmt in [image::ImageFormat::Jpeg, image::ImageFormat::Png] {
        if guessed == Some(fmt) {
            continue;
        }
        let mut reader = image::ImageReader::with_format(Cursor::new(bytes), fmt);
        reader.limits(make_limits());
        if let Ok(img) = reader.decode() {
            return Some(img);
        }
    }

    None
}

fn encode_jpeg(img: &image::RgbImage, quality: u8) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
    img.write_with_encoder(encoder).ok()?;
    Some(out)
}

/// Decodes a JPEG or PNG snapshot, downscales it into [`THUMB_MAX_W`]x[`THUMB_MAX_H`],
/// and encodes it as a bounded JPEG while also returning straight-alpha RGBA pixels for
/// immediate UI display.
///
/// Pure and blocking: safe to run on a background worker thread.
pub fn encode_thumbnail(src_jpeg_or_png: &[u8]) -> Option<(Vec<u8>, ThumbPixels)> {
    let decoded = decode_image_limited(src_jpeg_or_png, SOURCE_MAX_SIDE, SOURCE_MAX_ALLOC)?;
    let (w, h) = (decoded.width(), decoded.height());
    if w == 0 || h == 0 {
        return None;
    }
    let rgb = decoded.to_rgb8();
    let (tw, th) = fit_thumb(w, h);
    let resized = if (tw, th) == (w, h) {
        rgb
    } else {
        image::imageops::resize(&rgb, tw, th, image::imageops::FilterType::Triangle)
    };

    let mut jpeg = encode_jpeg(&resized, JPEG_QUALITY)?;
    if jpeg.len() > MAX_THUMB_BYTES {
        jpeg = encode_jpeg(&resized, JPEG_FALLBACK_QUALITY)?;
        if jpeg.len() > MAX_THUMB_BYTES {
            return None;
        }
    }

    let rgba = image::DynamicImage::ImageRgb8(resized).to_rgba8();
    let pixels = ThumbPixels {
        size: [tw as usize, th as usize],
        rgba: Arc::from(rgba.into_raw()),
    };
    Some((jpeg, pixels))
}

/// Delete generations. A capture records the generation of its camera and preset before it grabs
/// a frame; deleting a preset or camera bumps the generation, so a capture that was still in
/// flight can no longer write its file back (privacy: deleted pictures stay deleted). All disk
/// operations of the store run under this one lock, which also orders prune, load and write.
#[derive(Default)]
struct Gens {
    camera: HashMap<PathBuf, u64>,
    preset: HashMap<PathBuf, u64>,
}

static GENS: OnceLock<Mutex<Gens>> = OnceLock::new();
static GEN_SEQ: AtomicU64 = AtomicU64::new(1);
static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

fn lock_gens() -> std::sync::MutexGuard<'static, Gens> {
    GENS.get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|p| p.into_inner())
}

/// Proof of what was alive when a capture started (see [`begin_capture`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptureToken {
    camera: u64,
    preset: u64,
}

/// Records the delete generations of `(device, preset)`. Call before grabbing the frame.
pub fn begin_capture(root: &Path, device: &DeviceId, preset: &PresetId) -> CaptureToken {
    let g = lock_gens();
    CaptureToken {
        camera: g
            .camera
            .get(&camera_dir(root, device))
            .copied()
            .unwrap_or(0),
        preset: g
            .preset
            .get(&thumb_path(root, device, preset))
            .copied()
            .unwrap_or(0),
    }
}

/// Encodes `src_bytes` and writes the thumbnail atomically under `root`, enforcing the
/// global disk budget afterwards. Returns decoded RGBA pixels on success so the caller
/// does not have to re-decode from disk.
pub fn save_thumbnail(
    root: &Path,
    device: &DeviceId,
    preset: &PresetId,
    src_bytes: &[u8],
) -> Option<ThumbPixels> {
    let token = begin_capture(root, device, preset);
    save_thumbnail_if_current(root, device, preset, src_bytes, token)
}

/// Like [`save_thumbnail`], but writes nothing when the preset or camera was deleted since
/// `token` was taken.
pub fn save_thumbnail_if_current(
    root: &Path,
    device: &DeviceId,
    preset: &PresetId,
    src_bytes: &[u8],
    token: CaptureToken,
) -> Option<ThumbPixels> {
    // Decode and encode outside the lock; only the file work is serialized.
    let (jpeg, pixels) = encode_thumbnail(src_bytes)?;
    let dir = camera_dir(root, device);
    let path = thumb_path(root, device, preset);
    let g = lock_gens();
    let now = (
        g.camera.get(&dir).copied().unwrap_or(0),
        g.preset.get(&path).copied().unwrap_or(0),
    );
    if now != (token.camera, token.preset) {
        return None;
    }
    if let Err(e) = std::fs::create_dir_all(&dir) {
        tracing::warn!(error = %e, "failed to create preset thumbnail dir");
        return None;
    }
    let tmp = path.with_extension(format!("{}.tmp", TMP_SEQ.fetch_add(1, Ordering::Relaxed)));
    let write_result = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(&jpeg)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, &path)
    })();
    if let Err(e) = write_result {
        let _ = std::fs::remove_file(&tmp);
        tracing::warn!(error = %e, "failed to write preset thumbnail");
        return None;
    }

    enforce_budget(root, MAX_THUMB_COUNT, MAX_TOTAL_BYTES);
    Some(pixels)
}
/// Loads and decodes a cached preset thumbnail from disk. Returns `None` if missing,
/// oversized (`> MAX_THUMB_BYTES`), corrupt, or exceeding decode limits.
pub fn load_thumbnail(root: &Path, device: &DeviceId, preset: &PresetId) -> Option<ThumbPixels> {
    let path = thumb_path(root, device, preset);
    let _g = lock_gens();
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > MAX_THUMB_BYTES as u64 {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    if bytes.len() > MAX_THUMB_BYTES {
        return None;
    }
    let decoded = decode_image_limited(&bytes, CACHED_MAX_SIDE, CACHED_MAX_ALLOC)?;
    let rgba = decoded.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    Some(ThumbPixels {
        size: [w as usize, h as usize],
        rgba: Arc::from(rgba.into_raw()),
    })
}

fn remove_dir_if_empty(dir: &Path) {
    let _ = std::fs::remove_dir(dir);
}

/// Deletes the cached thumbnail for one preset and removes the camera's folder if empty.
pub fn delete_preset(root: &Path, device: &DeviceId, preset: &PresetId) {
    let path = thumb_path(root, device, preset);
    let mut g = lock_gens();
    g.preset
        .insert(path.clone(), GEN_SEQ.fetch_add(1, Ordering::Relaxed));
    if let Err(e) = std::fs::remove_file(&path)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::debug!(error = %e, "failed to remove preset thumbnail");
    }
    remove_dir_if_empty(&camera_dir(root, device));
}

/// Deletes all cached thumbnails for a camera.
pub fn delete_camera(root: &Path, device: &DeviceId) {
    let dir = camera_dir(root, device);
    let mut g = lock_gens();
    g.camera
        .insert(dir.clone(), GEN_SEQ.fetch_add(1, Ordering::Relaxed));
    if let Err(e) = std::fs::remove_dir_all(&dir)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::debug!(error = %e, "failed to remove camera preset thumbnail dir");
    }
}

/// Deletes any `.jpg` or `.tmp` file in the camera's thumbnail directory that does not
/// correspond to a preset in `keep`, then removes the directory if empty.
pub fn prune_camera(root: &Path, device: &DeviceId, keep: &[PresetId]) {
    prune_camera_older_than(root, device, keep, PRUNE_GRACE);
}

/// [`prune_camera`] with an explicit grace period for fresh files.
pub fn prune_camera_older_than(
    root: &Path,
    device: &DeviceId,
    keep: &[PresetId],
    grace: std::time::Duration,
) {
    // An empty list is never trusted (a failed or route-uncertain read looks the same), and a
    // file written moments ago may belong to a preset the list was read too early to show.
    if keep.is_empty() {
        return;
    }
    let dir = camera_dir(root, device);
    let _g = lock_gens();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    let keep_names: HashSet<String> = keep.iter().map(preset_filename).collect();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !ext.eq_ignore_ascii_case("jpg") && !ext.eq_ignore_ascii_case("tmp") {
            continue;
        }
        let name = entry.file_name();
        let recent = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age < grace);
        let keep_it = recent || name.to_str().is_some_and(|s| keep_names.contains(s));
        if !keep_it {
            let _ = std::fs::remove_file(&path);
        }
    }
    remove_dir_if_empty(&dir);
}

/// Enforces global count and total-byte caps across all camera subdirectories under
/// `root`, deleting the oldest `.jpg` files first and removing empty subdirectories.
pub fn enforce_budget(root: &Path, max_count: usize, max_bytes: u64) {
    let Ok(subdirs) = std::fs::read_dir(root) else {
        return;
    };
    let mut dirs = Vec::new();
    let mut files: Vec<(PathBuf, SystemTime, u64)> = Vec::new();
    let mut total_bytes: u64 = 0;

    for sub in subdirs.flatten() {
        let dir_path = sub.path();
        let Ok(ft) = sub.file_type() else {
            continue;
        };
        if !ft.is_dir() {
            continue;
        }
        dirs.push(dir_path.clone());
        let Ok(entries) = std::fs::read_dir(&dir_path) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let is_jpg = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("jpg"));
            if !is_jpg {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let len = meta.len();
            let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            total_bytes = total_bytes.saturating_add(len);
            files.push((path, mtime, len));
        }
    }

    let mut count = files.len();
    if count > max_count || total_bytes > max_bytes {
        // Oldest first; tie-break deterministically by path.
        files.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        for (path, _, len) in files {
            if count <= max_count && total_bytes <= max_bytes {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                count = count.saturating_sub(1);
                total_bytes = total_bytes.saturating_sub(len);
            }
        }
    }

    for dir in dirs {
        remove_dir_if_empty(&dir);
    }
}

#[derive(Clone)]
struct CachedPresetThumb {
    texture: egui::TextureHandle,
    bytes: usize,
    revision: u64,
}

impl std::fmt::Debug for CachedPresetThumb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CachedPresetThumb")
            .field("bytes", &self.bytes)
            .field("revision", &self.revision)
            .finish()
    }
}

/// In-memory LRU cache of uploaded egui textures for PTZ preset thumbnails, bounded by
/// decoded RGBA byte size.
#[derive(Clone)]
pub struct PresetThumbCache {
    inner: HashMap<(DeviceId, PresetId), CachedPresetThumb>,
    // LRU order: most recent at front (index 0).
    order: Vec<(DeviceId, PresetId)>,
    max_bytes: usize,
    current_bytes: usize,
}

impl std::fmt::Debug for PresetThumbCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PresetThumbCache")
            .field("len", &self.inner.len())
            .field("current_bytes", &self.current_bytes)
            .field("max_bytes", &self.max_bytes)
            .finish()
    }
}

impl Default for PresetThumbCache {
    fn default() -> Self {
        Self::new(DEFAULT_CACHE_MAX_BYTES)
    }
}

impl PresetThumbCache {
    /// Creates a new cache with the given RGBA byte cap.
    pub fn new(max_bytes: usize) -> Self {
        Self {
            inner: HashMap::new(),
            order: Vec::new(),
            max_bytes,
            current_bytes: 0,
        }
    }

    /// Returns the cached texture for `(device, preset)` and marks it most recently used.
    pub fn get(&mut self, device: &DeviceId, preset: &PresetId) -> Option<egui::TextureHandle> {
        let key = (device.clone(), preset.clone());
        let texture = self.inner.get(&key)?.texture.clone();
        self.order.retain(|k| k != &key);
        self.order.insert(0, key);
        Some(texture)
    }

    /// Returns the revision number of the cached entry, if present, without touching LRU order.
    pub fn revision(&self, device: &DeviceId, preset: &PresetId) -> Option<u64> {
        let key = (device.clone(), preset.clone());
        self.inner.get(&key).map(|entry| entry.revision)
    }

    /// Uploads decoded pixels as an egui texture and stores it under `(device, preset)` at
    /// `rev`. Replaces any existing entry for the same key and evicts LRU entries if needed.
    pub fn insert_pixels(
        &mut self,
        device: DeviceId,
        preset: PresetId,
        rev: u64,
        px: &ThumbPixels,
        ctx: &egui::Context,
    ) -> egui::TextureHandle {
        let color_img = egui::ColorImage::from_rgba_unmultiplied(px.size, &px.rgba);
        let bytes = px.size[0].saturating_mul(px.size[1]).saturating_mul(4);
        let tex = ctx.load_texture(
            format!(
                "preset-thumb-{}-{}",
                hash_hex(device.as_str()),
                hash_hex(preset.as_str())
            ),
            color_img,
            egui::TextureOptions::LINEAR,
        );
        let key = (device, preset);
        // Replace any existing entry under the same key instead of double-counting it.
        self.remove(&key.0, &key.1);
        self.evict_if_needed(bytes);
        self.inner.insert(
            key.clone(),
            CachedPresetThumb {
                texture: tex.clone(),
                bytes,
                revision: rev,
            },
        );
        self.order.insert(0, key);
        self.current_bytes = self.current_bytes.saturating_add(bytes);
        tex
    }

    /// Removes one preset thumbnail from the cache.
    pub fn remove(&mut self, device: &DeviceId, preset: &PresetId) {
        let key = (device.clone(), preset.clone());
        if let Some(cached) = self.inner.remove(&key) {
            self.current_bytes = self.current_bytes.saturating_sub(cached.bytes);
            self.order.retain(|k| k != &key);
        }
    }

    /// Removes all cached preset thumbnails belonging to `device`.
    pub fn remove_camera(&mut self, device: &DeviceId) {
        self.retain_cameras(|d| d != device);
    }

    /// Keeps only entries whose camera satisfies `keep`, updating byte accounting and LRU order.
    pub fn retain_cameras(&mut self, keep: impl Fn(&DeviceId) -> bool) {
        let mut removed_bytes = 0usize;
        self.inner.retain(|(d, _), entry| {
            if keep(d) {
                true
            } else {
                removed_bytes = removed_bytes.saturating_add(entry.bytes);
                false
            }
        });
        self.order.retain(|k| self.inner.contains_key(k));
        self.current_bytes = self.current_bytes.saturating_sub(removed_bytes);
    }

    /// Number of cached thumbnails.
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    /// Current memory usage in decoded RGBA bytes.
    pub fn bytes(&self) -> usize {
        self.current_bytes
    }

    /// Returns `true` if no thumbnails are cached.
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    fn evict_if_needed(&mut self, new_bytes: usize) {
        while self.current_bytes.saturating_add(new_bytes) > self.max_bytes
            && !self.order.is_empty()
        {
            if let Some(lru_key) = self.order.pop()
                && let Some(cached) = self.inner.remove(&lru_key)
            {
                self.current_bytes = self.current_bytes.saturating_sub(cached.bytes);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn create_test_png(width: u32, height: u32) -> Vec<u8> {
        let img: image::ImageBuffer<image::Rgba<u8>, Vec<u8>> =
            image::ImageBuffer::from_fn(width, height, |x, y| {
                if (x + y) % 2 == 0 {
                    image::Rgba([220, 40, 40, 255])
                } else {
                    image::Rgba([40, 180, 90, 255])
                }
            });
        let mut bytes = Vec::new();
        img.write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        bytes
    }

    fn create_test_jpeg(width: u32, height: u32) -> Vec<u8> {
        let img = image::RgbImage::from_pixel(width, height, image::Rgb([30, 120, 210]));
        let mut bytes = Vec::new();
        img.write_with_encoder(image::codecs::jpeg::JpegEncoder::new(&mut bytes))
            .unwrap();
        bytes
    }

    fn set_mtime(path: &Path, at: SystemTime) {
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(at)
            .unwrap();
    }

    fn make_px(w: usize, h: usize) -> ThumbPixels {
        ThumbPixels {
            size: [w, h],
            rgba: Arc::from(vec![0x7fu8; w * h * 4]),
        }
    }

    #[test]
    fn fit_thumb_preserves_aspect_never_upscales_and_guards_zero() {
        assert_eq!(fit_thumb(1920, 1080), (320, 180));
        assert_eq!(fit_thumb(1000, 1000), (180, 180));
        assert_eq!(fit_thumb(1000, 100), (320, 32));
        assert_eq!(fit_thumb(100, 1000), (18, 180));
        // Smaller than box: never upscaled.
        assert_eq!(fit_thumb(120, 90), (120, 90));
        assert_eq!(fit_thumb(320, 180), (320, 180));
        // Zero and extreme aspect ratio guards.
        assert_eq!(fit_thumb(0, 0), (1, 1));
        assert_eq!(fit_thumb(0, 500), (1, 180));
        assert_eq!(fit_thumb(500, 0), (320, 1));
        assert_eq!(fit_thumb(10_000, 1), (320, 1));
    }

    #[test]
    fn save_and_load_round_trip_with_png_and_jpeg_hides_ids_and_cleans_tmp() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("preset-thumbs");
        let dev = DeviceId::bridge("ezviz", "SECRET-SERIAL-9876");
        let preset_png = PresetId::new("front-gate-secret-1");
        let preset_jpg = PresetId::new("driveway-secret-2");

        let saved_png = save_thumbnail(&root, &dev, &preset_png, &create_test_png(640, 360))
            .expect("png save succeeds");
        assert_eq!(saved_png.size, [320, 180]);
        assert_eq!(saved_png.rgba.len(), 320 * 180 * 4);

        let path_png = thumb_path(&root, &dev, &preset_png);
        assert!(path_png.is_file());
        assert!(!path_png.with_extension("tmp").exists());
        let path_str = path_png.to_string_lossy();
        assert!(!path_str.contains("SECRET-SERIAL-9876"));
        assert!(!path_str.contains("front-gate-secret-1"));
        assert_eq!(path_png.extension().and_then(|e| e.to_str()), Some("jpg"));

        let loaded_png = load_thumbnail(&root, &dev, &preset_png).expect("png round-trip loads");
        assert_eq!(loaded_png.size, [320, 180]);
        assert_eq!(loaded_png.rgba.len(), 320 * 180 * 4);

        let saved_jpg = save_thumbnail(&root, &dev, &preset_jpg, &create_test_jpeg(160, 120))
            .expect("jpeg save succeeds");
        assert_eq!(saved_jpg.size, [160, 120], "small image is not upscaled");
        let loaded_jpg = load_thumbnail(&root, &dev, &preset_jpg).expect("jpeg round-trip loads");
        assert_eq!(loaded_jpg.size, [160, 120]);
    }

    #[test]
    fn delete_preset_and_delete_camera_clean_files_and_empty_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("preset-thumbs");
        let dev1 = DeviceId::lan("cam-1");
        let dev2 = DeviceId::lan("cam-2");
        let p1 = PresetId::new("p1");
        let p2 = PresetId::new("p2");
        let jpg = create_test_jpeg(64, 48);

        assert!(save_thumbnail(&root, &dev1, &p1, &jpg).is_some());
        assert!(save_thumbnail(&root, &dev1, &p2, &jpg).is_some());
        assert!(save_thumbnail(&root, &dev2, &p1, &jpg).is_some());

        // Removing one preset leaves the camera dir because p2 remains.
        delete_preset(&root, &dev1, &p1);
        assert!(!thumb_path(&root, &dev1, &p1).exists());
        assert!(thumb_path(&root, &dev1, &p2).exists());
        assert!(camera_dir(&root, &dev1).is_dir());

        // Removing the last preset removes the now-empty camera dir.
        delete_preset(&root, &dev1, &p2);
        assert!(!camera_dir(&root, &dev1).exists());

        // Deleting a missing preset or camera is a no-op.
        delete_preset(&root, &dev1, &p2);
        delete_camera(&root, &dev1);

        // delete_camera removes the whole directory for dev2.
        assert!(camera_dir(&root, &dev2).is_dir());
        delete_camera(&root, &dev2);
        assert!(!camera_dir(&root, &dev2).exists());
    }

    #[test]
    fn prune_camera_keeps_listed_presets_and_deletes_orphans_and_tmp() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("preset-thumbs");
        let dev = DeviceId::lan("cam-prune");
        let keep1 = PresetId::new("keep-1");
        let drop1 = PresetId::new("drop-1");
        let jpg = create_test_jpeg(64, 48);

        assert!(save_thumbnail(&root, &dev, &keep1, &jpg).is_some());
        assert!(save_thumbnail(&root, &dev, &drop1, &jpg).is_some());
        let stray_tmp = camera_dir(&root, &dev).join("deadbeef01234567.tmp");
        std::fs::write(&stray_tmp, b"partial").unwrap();

        // A fresh file survives a prune with the default grace period.
        prune_camera(&root, &dev, std::slice::from_ref(&keep1));
        assert!(thumb_path(&root, &dev, &drop1).exists());
        let now = std::time::Duration::ZERO;
        prune_camera_older_than(&root, &dev, std::slice::from_ref(&keep1), now);
        assert!(thumb_path(&root, &dev, &keep1).is_file());
        assert!(!thumb_path(&root, &dev, &drop1).exists());
        assert!(!stray_tmp.exists());

        // An empty list is never trusted: nothing is pruned.
        prune_camera_older_than(&root, &dev, &[], now);
        assert!(thumb_path(&root, &dev, &keep1).is_file());
    }

    #[test]
    fn enforce_budget_evicts_oldest_over_count_and_byte_caps() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("preset-thumbs");
        let dev_a = DeviceId::lan("cam-a");
        let dev_b = DeviceId::lan("cam-b");
        let base = SystemTime::now() - Duration::from_secs(3600);

        // Create 4 files of 1000 bytes each across two cameras with ascending mtimes.
        let entries = [
            (&dev_a, PresetId::new("p0"), 0u64),
            (&dev_a, PresetId::new("p1"), 10u64),
            (&dev_b, PresetId::new("p2"), 20u64),
            (&dev_b, PresetId::new("p3"), 30u64),
        ];
        for (dev, preset, offset) in &entries {
            let dir = camera_dir(&root, dev);
            std::fs::create_dir_all(&dir).unwrap();
            let path = thumb_path(&root, dev, preset);
            std::fs::write(&path, vec![0xab; 1000]).unwrap();
            set_mtime(&path, base + Duration::from_secs(*offset));
        }

        // Enforce count cap of 3: oldest (dev_a/p0) is removed.
        enforce_budget(&root, 3, 100_000);
        assert!(!thumb_path(&root, &dev_a, &PresetId::new("p0")).exists());
        assert!(thumb_path(&root, &dev_a, &PresetId::new("p1")).exists());
        assert!(thumb_path(&root, &dev_b, &PresetId::new("p2")).exists());
        assert!(thumb_path(&root, &dev_b, &PresetId::new("p3")).exists());

        // Enforce byte cap of 2000: next oldest (dev_a/p1) is removed, and dev_a dir goes empty.
        enforce_budget(&root, 10, 2000);
        assert!(!thumb_path(&root, &dev_a, &PresetId::new("p1")).exists());
        assert!(!camera_dir(&root, &dev_a).exists());
        assert!(thumb_path(&root, &dev_b, &PresetId::new("p2")).exists());
        assert!(thumb_path(&root, &dev_b, &PresetId::new("p3")).exists());
    }

    #[test]
    fn load_thumbnail_rejects_missing_corrupt_and_oversized_files() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("preset-thumbs");
        let dev = DeviceId::lan("cam-bad");
        let missing = PresetId::new("missing");
        let corrupt = PresetId::new("corrupt");
        let oversized = PresetId::new("oversized");

        assert!(load_thumbnail(&root, &dev, &missing).is_none());

        let dir = camera_dir(&root, &dev);
        std::fs::create_dir_all(&dir).unwrap();

        std::fs::write(thumb_path(&root, &dev, &corrupt), b"not an image").unwrap();
        assert!(load_thumbnail(&root, &dev, &corrupt).is_none());

        std::fs::write(
            thumb_path(&root, &dev, &oversized),
            vec![0xff; MAX_THUMB_BYTES + 1],
        )
        .unwrap();
        assert!(load_thumbnail(&root, &dev, &oversized).is_none());
    }

    #[test]
    fn cache_insert_get_replace_remove_and_lru_eviction() {
        let ctx = egui::Context::default();
        // Each 10x10 RGBA thumbnail is 400 bytes; 1000 byte cap fits 2 entries.
        let mut cache = PresetThumbCache::new(1000);
        assert!(cache.is_empty());
        assert_eq!(cache.len(), 0);
        assert_eq!(cache.bytes(), 0);

        let dev1 = DeviceId::lan("cam1");
        let dev2 = DeviceId::lan("cam2");
        let p1 = PresetId::new("p1");
        let p2 = PresetId::new("p2");
        let p3 = PresetId::new("p3");
        let px10 = make_px(10, 10);
        let px5 = make_px(5, 5);

        let _ = cache.insert_pixels(dev1.clone(), p1.clone(), 1, &px10, &ctx);
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.bytes(), 400);
        assert_eq!(cache.revision(&dev1, &p1), Some(1));

        // Replacing same key updates bytes and revision without double-counting.
        let _ = cache.insert_pixels(dev1.clone(), p1.clone(), 2, &px5, &ctx);
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.bytes(), 100);
        assert_eq!(cache.revision(&dev1, &p1), Some(2));

        // Put back 400-byte entry for p1, then insert p2 (total 800 bytes).
        let _ = cache.insert_pixels(dev1.clone(), p1.clone(), 3, &px10, &ctx);
        let _ = cache.insert_pixels(dev1.clone(), p2.clone(), 1, &px10, &ctx);
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.bytes(), 800);

        // Touch p1 so p2 becomes LRU.
        assert!(cache.get(&dev1, &p1).is_some());

        // Inserting p3 evicts p2 (LRU) and keeps p1 + p3.
        let _ = cache.insert_pixels(dev2.clone(), p3.clone(), 1, &px10, &ctx);
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.bytes(), 800);
        assert!(cache.get(&dev1, &p2).is_none());
        assert!(cache.get(&dev1, &p1).is_some());
        assert!(cache.get(&dev2, &p3).is_some());

        // remove_camera drops only dev1's entries and updates byte count.
        cache.remove_camera(&dev1);
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.bytes(), 400);
        assert!(cache.get(&dev1, &p1).is_none());
        assert!(cache.get(&dev2, &p3).is_some());

        // retain_cameras removes remaining camera when predicate returns false.
        cache.retain_cameras(|d| d != &dev2);
        assert!(cache.is_empty());
        assert_eq!(cache.bytes(), 0);

        // remove on a single key works cleanly.
        let _ = cache.insert_pixels(dev1.clone(), p1.clone(), 5, &px5, &ctx);
        cache.remove(&dev1, &p1);
        assert!(cache.is_empty());
        assert_eq!(cache.bytes(), 0);
        assert_eq!(cache.revision(&dev1, &p1), None);
    }

    #[test]
    fn default_cache_uses_default_cap() {
        let cache = PresetThumbCache::default();
        assert_eq!(cache.max_bytes, DEFAULT_CACHE_MAX_BYTES);
        assert!(cache.is_empty());
    }

    #[test]
    fn a_capture_in_flight_cannot_bring_back_a_deleted_preset_or_camera() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("preset-thumbs");
        let dev = DeviceId::lan("cam-race");
        let p = PresetId::new("1");
        let jpg = create_test_jpeg(64, 48);

        let token = begin_capture(&root, &dev, &p);
        delete_preset(&root, &dev, &p);
        assert!(save_thumbnail_if_current(&root, &dev, &p, &jpg, token).is_none());
        assert!(!thumb_path(&root, &dev, &p).exists());

        let token = begin_capture(&root, &dev, &p);
        delete_camera(&root, &dev);
        assert!(save_thumbnail_if_current(&root, &dev, &p, &jpg, token).is_none());
        assert!(!camera_dir(&root, &dev).exists());

        // A capture that starts after the delete works again.
        let token = begin_capture(&root, &dev, &p);
        assert!(save_thumbnail_if_current(&root, &dev, &p, &jpg, token).is_some());
        assert!(thumb_path(&root, &dev, &p).is_file());
    }

    #[test]
    fn temp_files_are_unique_and_never_left_behind() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("preset-thumbs");
        let dev = DeviceId::lan("cam-tmp");
        let p = PresetId::new("1");
        let jpg = create_test_jpeg(64, 48);
        for _ in 0..3 {
            assert!(save_thumbnail(&root, &dev, &p, &jpg).is_some());
        }
        let names: Vec<_> = std::fs::read_dir(camera_dir(&root, &dev))
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(names.len(), 1, "{names:?}");
    }
}
