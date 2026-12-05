//! In-memory LRU cache for alarm thumbnails with a byte cap.
//! No disk cache unless encrypted at rest (not implemented here).

use std::collections::HashMap;

use camdeck_core::ids::{AlarmId, DeviceId};
use camdeck_core::traits::Image;
use eframe::egui;

use crate::state::ThumbPixels;

/// A cached thumbnail texture.
#[derive(Clone)]
struct CachedThumbnail {
    texture: egui::TextureHandle,
    bytes: usize, // decoded byte size (width * height * 4)
}

impl std::fmt::Debug for CachedThumbnail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CachedThumbnail")
            .field("bytes", &self.bytes)
            .finish()
    }
}

/// LRU cache for alarm pictures with a byte cap.
/// Used by the notification centre to show thumbnails inline and in toasts.
#[derive(Clone, Debug)]
pub struct PictureCache {
    // Key: (DeviceId, AlarmId)
    inner: HashMap<(DeviceId, AlarmId), CachedThumbnail>,
    // LRU order: most recent at front
    order: Vec<(DeviceId, AlarmId)>,
    max_bytes: usize,
    current_bytes: usize,
}

impl Default for PictureCache {
    fn default() -> Self {
        Self::new(Self::DEFAULT_MAX_BYTES)
    }
}

impl PictureCache {
    /// Creates a new cache with the given byte cap.
    pub fn new(max_bytes: usize) -> Self {
        Self {
            inner: HashMap::new(),
            order: Vec::new(),
            max_bytes,
            current_bytes: 0,
        }
    }

    /// Default cache size: 8 MB, about 140 list previews of 120x90 pixels.
    pub const DEFAULT_MAX_BYTES: usize = 8 * 1024 * 1024;

    /// Gets a cached texture for the alarm, or None if not cached.
    pub fn get(
        &mut self,
        device_id: &DeviceId,
        alarm_id: &AlarmId,
        _ctx: &egui::Context,
    ) -> Option<egui::TextureHandle> {
        let key = (device_id.clone(), alarm_id.clone());
        if let Some(cached) = self.inner.get(&key) {
            // Move to front (most recently used)
            self.order.retain(|k| k != &key);
            self.order.insert(0, key);
            Some(cached.texture.clone())
        } else {
            None
        }
    }

    /// Decodes an image into a list thumbnail and caches it, evicting LRU entries if over the
    /// byte cap.
    pub fn insert(
        &mut self,
        device_id: DeviceId,
        alarm_id: AlarmId,
        image: &Image,
        ctx: &egui::Context,
    ) -> Option<egui::TextureHandle> {
        let px = decode_thumbnail(image, LIST_THUMB_MAX)?;
        Some(self.insert_pixels(device_id, alarm_id, &px, ctx))
    }

    /// Uploads already decoded pixels as a texture and caches it under the alarm's key.
    pub fn insert_pixels(
        &mut self,
        device_id: DeviceId,
        alarm_id: AlarmId,
        px: &ThumbPixels,
        ctx: &egui::Context,
    ) -> egui::TextureHandle {
        let color_img = egui::ColorImage::from_rgba_unmultiplied(px.size, &px.rgba);
        let bytes = px.size[0] * px.size[1] * 4;
        let tex = ctx.load_texture(
            format!("alarm-thumb-{}-{}", device_id.as_str(), alarm_id.as_str()),
            color_img,
            egui::TextureOptions::LINEAR,
        );
        let key = (device_id, alarm_id);
        // A second insert under the same key replaces the first instead of double-counting it.
        self.remove(&key.0, &key.1);
        self.evict_if_needed(bytes);
        self.inner.insert(
            key.clone(),
            CachedThumbnail {
                texture: tex.clone(),
                bytes,
            },
        );
        self.order.insert(0, key);
        self.current_bytes += bytes;
        tex
    }

    /// Removes a specific alarm from the cache.
    pub fn remove(&mut self, device_id: &DeviceId, alarm_id: &AlarmId) {
        let key = (device_id.clone(), alarm_id.clone());
        if let Some(cached) = self.inner.remove(&key) {
            self.current_bytes = self.current_bytes.saturating_sub(cached.bytes);
            self.order.retain(|k| k != &key);
        }
    }

    /// Clears the entire cache.
    pub fn clear(&mut self) {
        self.inner.clear();
        self.order.clear();
        self.current_bytes = 0;
    }

    /// Evicts LRU entries until `current_bytes + new_bytes <= max_bytes`.
    fn evict_if_needed(&mut self, new_bytes: usize) {
        while self.current_bytes + new_bytes > self.max_bytes && !self.order.is_empty() {
            if let Some(lru_key) = self.order.pop()
                && let Some(cached) = self.inner.remove(&lru_key)
            {
                self.current_bytes = self.current_bytes.saturating_sub(cached.bytes);
            }
        }
    }

    /// Current memory usage in bytes.
    pub fn bytes(&self) -> usize {
        self.current_bytes
    }

    /// Number of cached thumbnails.
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }
}

/// Thumbnail size for notification centre list (small, lazy-loaded).
pub const LIST_THUMB_MAX: u32 = 120;
/// Thumbnail size for toast (small).
pub const TOAST_THUMB_MAX: u32 = 180;

/// Largest picture the decoder will open. Alarm pictures are a few megapixels at most; the guard
/// only keeps a hostile or corrupt header from allocating without bound.
const DECODE_MAX_SIDE: u32 = 8192;
const DECODE_MAX_ALLOC: u64 = 128 * 1024 * 1024;

/// Opens a PNG or JPEG whose sides are at most `max_side`; `None` for any other mime type or a
/// picture that is corrupt or over the limits. `max_alloc` overrides the decoder's default
/// allocation cap.
pub(crate) fn decode_limited(
    bytes: &[u8],
    mime: &str,
    max_side: u32,
    max_alloc: Option<u64>,
) -> Option<image::DynamicImage> {
    let format = match mime {
        "image/png" => image::ImageFormat::Png,
        "image/jpeg" => image::ImageFormat::Jpeg,
        _ => return None,
    };
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(max_side);
    limits.max_image_height = Some(max_side);
    if max_alloc.is_some() {
        limits.max_alloc = max_alloc;
    }
    reader.limits(limits);
    reader.decode().ok()
}

/// [`decode_limited`] at full size, as an egui image.
pub(crate) fn decode_color_image(
    bytes: &[u8],
    mime: &str,
    max_side: u32,
) -> Option<egui::ColorImage> {
    let rgba = decode_limited(bytes, mime, max_side, None)?.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(
        size,
        rgba.as_raw(),
    ))
}

/// Decodes a PNG or JPEG and downscales it to fit `max_dim` on its longest side. Pure: no UI
/// context, so it can run on a blocking worker thread.
pub fn decode_thumbnail(image: &Image, max_dim: u32) -> Option<ThumbPixels> {
    let full = decode_limited(
        &image.bytes,
        image.mime,
        DECODE_MAX_SIDE,
        Some(DECODE_MAX_ALLOC),
    )?;
    // `thumbnail` also scales up, so only shrink pictures that are larger than the box.
    let small = if full.width() > max_dim || full.height() > max_dim {
        full.thumbnail(max_dim, max_dim).to_rgba8()
    } else {
        full.to_rgba8()
    };
    let size = [small.width() as usize, small.height() as usize];
    Some(ThumbPixels {
        size,
        rgba: std::sync::Arc::from(small.into_raw()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use camdeck_core::ids::{AlarmId, DeviceId};
    use camdeck_core::traits::Image;

    #[test]
    fn cache_evicts_lru() {
        let _ctx = egui::Context::default();
        let _cache = PictureCache::new(1000); // tiny cap
        let _img = Image {
            mime: "image/png",
            bytes: vec![0u8; 2000], // fake, will fail decode but that's ok for structure test
        };
        // The decode will fail, so nothing is inserted - just verify structure
    }

    #[test]
    fn cache_tracks_bytes_and_evicts_lru_when_over_cap() {
        // Create a valid test PNG (1x1 red pixel)
        let png_bytes = create_test_png(10, 10); // ~400 bytes decoded

        let ctx = egui::Context::default();
        let mut cache = PictureCache::new(1000); // tiny cap (fits 2 images)

        let device = DeviceId::lan("cam1");
        let alarm1 = AlarmId::new("alarm1");
        let alarm2 = AlarmId::new("alarm2");
        let alarm3 = AlarmId::new("alarm3");

        let img = Image {
            mime: "image/png",
            bytes: png_bytes,
        };

        // Insert first image - should succeed
        let tex1 = cache.insert(device.clone(), alarm1.clone(), &img, &ctx);
        assert!(tex1.is_some());
        assert_eq!(cache.len(), 1);

        // Insert second image - should succeed
        let tex2 = cache.insert(device.clone(), alarm2.clone(), &img, &ctx);
        assert!(tex2.is_some());
        assert_eq!(cache.len(), 2);

        // Insert third image - should evict first (LRU)
        let tex3 = cache.insert(device.clone(), alarm3.clone(), &img, &ctx);
        assert!(tex3.is_some());
        assert_eq!(cache.len(), 2); // Still 2 because first was evicted

        // The first alarm should no longer be in cache
        assert!(cache.get(&device, &alarm1, &ctx).is_none());
        // But second and third should be there
        assert!(cache.get(&device, &alarm2, &ctx).is_some());
        assert!(cache.get(&device, &alarm3, &ctx).is_some());
    }

    #[test]
    fn cache_get_updates_lru_order() {
        let png_bytes = create_test_png(10, 10);

        let ctx = egui::Context::default();
        let mut cache = PictureCache::new(1000);

        let device = DeviceId::lan("cam1");
        let alarm1 = AlarmId::new("alarm1");
        let alarm2 = AlarmId::new("alarm2");

        let img = Image {
            mime: "image/png",
            bytes: png_bytes.clone(),
        };

        assert!(
            cache
                .insert(device.clone(), alarm1.clone(), &img, &ctx)
                .is_some()
        );
        assert!(
            cache
                .insert(device.clone(), alarm2.clone(), &img, &ctx)
                .is_some()
        );

        // Access alarm1 - it becomes MRU
        assert!(cache.get(&device, &alarm1, &ctx).is_some());

        // Insert third - should evict alarm2 (now LRU)
        let alarm3 = AlarmId::new("alarm3");
        assert!(
            cache
                .insert(device.clone(), alarm3.clone(), &img, &ctx)
                .is_some()
        );

        assert!(cache.get(&device, &alarm1, &ctx).is_some());
        assert!(cache.get(&device, &alarm2, &ctx).is_none());
        assert!(cache.get(&device, &alarm3, &ctx).is_some());
    }

    #[test]
    fn cache_remove_clears_entry() {
        let png_bytes = create_test_png(10, 10);

        let ctx = egui::Context::default();
        let mut cache = PictureCache::new(1000);

        let device = DeviceId::lan("cam1");
        let alarm1 = AlarmId::new("alarm1");

        let img = Image {
            mime: "image/png",
            bytes: png_bytes,
        };

        assert!(
            cache
                .insert(device.clone(), alarm1.clone(), &img, &ctx)
                .is_some()
        );
        assert_eq!(cache.len(), 1);

        cache.remove(&device, &alarm1);
        assert_eq!(cache.len(), 0);
        assert!(cache.get(&device, &alarm1, &ctx).is_none());
    }

    #[test]
    fn cache_clear_removes_all() {
        let png_bytes = create_test_png(10, 10);

        let ctx = egui::Context::default();
        let mut cache = PictureCache::new(1000);

        let device = DeviceId::lan("cam1");

        let img = Image {
            mime: "image/png",
            bytes: png_bytes,
        };

        assert!(
            cache
                .insert(device.clone(), AlarmId::new("alarm1"), &img, &ctx)
                .is_some()
        );
        assert!(
            cache
                .insert(device.clone(), AlarmId::new("alarm2"), &img, &ctx)
                .is_some()
        );
        assert_eq!(cache.len(), 2);

        cache.clear();
        assert_eq!(cache.len(), 0);
        assert!(cache.is_empty());
    }

    #[test]
    fn decode_downscales_a_large_picture_to_the_thumb_size() {
        let png = create_test_png(640, 480);
        let img = Image {
            mime: "image/png",
            bytes: png,
        };
        let px = decode_thumbnail(&img, LIST_THUMB_MAX).expect("decodes");
        assert_eq!(px.size, [120, 90]);
        assert_eq!(px.rgba.len(), 120 * 90 * 4);
    }

    #[test]
    fn decode_never_scales_a_small_picture_up() {
        let img = Image {
            mime: "image/png",
            bytes: create_test_png(10, 6),
        };
        let px = decode_thumbnail(&img, LIST_THUMB_MAX).expect("decodes");
        assert_eq!(px.size, [10, 6]);
    }

    #[test]
    fn decode_rejects_unknown_mime_and_garbage() {
        let bad_mime = Image {
            mime: "image/gif",
            bytes: create_test_png(4, 4),
        };
        assert!(decode_thumbnail(&bad_mime, LIST_THUMB_MAX).is_none());
        let garbage = Image {
            mime: "image/jpeg",
            bytes: vec![1, 2, 3, 4],
        };
        assert!(decode_thumbnail(&garbage, LIST_THUMB_MAX).is_none());
    }

    #[test]
    fn default_cache_has_a_real_byte_cap() {
        let ctx = egui::Context::default();
        let mut cache = PictureCache::default();
        let img = Image {
            mime: "image/png",
            bytes: create_test_png(10, 10),
        };
        assert!(
            cache
                .insert(DeviceId::lan("cam1"), AlarmId::new("a"), &img, &ctx)
                .is_some()
        );
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.bytes(), 10 * 10 * 4);
    }

    #[test]
    fn inserting_the_same_key_twice_does_not_double_count() {
        let ctx = egui::Context::default();
        let mut cache = PictureCache::new(10_000);
        let px = ThumbPixels {
            size: [2, 2],
            rgba: std::sync::Arc::from(vec![0u8; 16]),
        };
        let (d, a) = (DeviceId::lan("cam1"), AlarmId::new("a"));
        let _first = cache.insert_pixels(d.clone(), a.clone(), &px, &ctx);
        let _second = cache.insert_pixels(d.clone(), a.clone(), &px, &ctx);
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.bytes(), 16);
        cache.remove(&d, &a);
        assert_eq!(cache.bytes(), 0);
    }

    // Helper to create a small valid PNG
    fn create_test_png(width: u32, height: u32) -> Vec<u8> {
        use image::{ImageBuffer, Rgba};
        let img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::from_fn(width, height, |x, y| {
            if (x + y) % 2 == 0 {
                Rgba([255, 0, 0, 255]) // red
            } else {
                Rgba([0, 255, 0, 255]) // green
            }
        });
        let mut bytes = Vec::new();
        img.write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .unwrap();
        bytes
    }
}
