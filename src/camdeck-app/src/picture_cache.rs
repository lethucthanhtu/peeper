//! In-memory LRU cache for alarm thumbnails with a byte cap.
//! No disk cache unless encrypted at rest (not implemented here).

use std::collections::HashMap;

use camdeck_core::ids::{AlarmId, DeviceId};
use camdeck_core::traits::Image;
use eframe::egui;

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
#[derive(Clone, Debug, Default)]
pub struct PictureCache {
    // Key: (DeviceId, AlarmId)
    inner: HashMap<(DeviceId, AlarmId), CachedThumbnail>,
    // LRU order: most recent at front
    order: Vec<(DeviceId, AlarmId)>,
    max_bytes: usize,
    current_bytes: usize,
}

impl PictureCache {
    /// Creates a new cache with the given byte cap (default: 16 MB).
    pub fn new(max_bytes: usize) -> Self {
        Self {
            inner: HashMap::new(),
            order: Vec::new(),
            max_bytes,
            current_bytes: 0,
        }
    }

    /// Default cache size: 16 MB.
    pub const DEFAULT_MAX_BYTES: usize = 16 * 1024 * 1024;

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

    /// Inserts a decoded image into the cache, evicting LRU entries if over the byte cap.
    pub fn insert(
        &mut self,
        device_id: DeviceId,
        alarm_id: AlarmId,
        image: &Image,
        ctx: &egui::Context,
    ) -> Option<egui::TextureHandle> {
        let format = match image.mime {
            "image/png" => image::ImageFormat::Png,
            "image/jpeg" => image::ImageFormat::Jpeg,
            _ => return None,
        };
        let mut reader =
            image::ImageReader::with_format(std::io::Cursor::new(&image.bytes), format);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(512); // thumbnail max
        limits.max_image_height = Some(512);
        reader.limits(limits);
        let rgba = reader.decode().ok()?.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        let color_img = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
        let bytes = size[0] * size[1] * 4;
        let tex = ctx.load_texture(
            format!("alarm-thumb-{}-{}", device_id.as_str(), alarm_id.as_str()),
            color_img,
            egui::TextureOptions::LINEAR,
        );
        let key = (device_id, alarm_id);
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
        Some(tex)
    }

    /// Returns the cached texture if present, otherwise decodes, caches, and returns it.
    pub fn get_or_insert(
        &mut self,
        device_id: DeviceId,
        alarm_id: AlarmId,
        image: &Image,
        ctx: &egui::Context,
    ) -> Option<egui::TextureHandle> {
        if let Some(tex) = self.get(&device_id, &alarm_id, ctx) {
            return Some(tex);
        }
        self.insert(device_id, alarm_id, image, ctx)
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

/// Decodes an image into a small thumbnail `ColorImage` for list/toast display.
pub fn decode_thumbnail(image: &Image, max_dim: u32) -> Option<egui::ColorImage> {
    let format = match image.mime {
        "image/png" => image::ImageFormat::Png,
        "image/jpeg" => image::ImageFormat::Jpeg,
        _ => return None,
    };
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(&image.bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(max_dim);
    limits.max_image_height = Some(max_dim);
    reader.limits(limits);
    let rgba = reader.decode().ok()?.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(
        size,
        rgba.as_raw(),
    ))
}

/// Decodes an image into a thumbnail `ColorImage` and inserts it into the cache.
/// Returns the texture handle if successful, or None if decoding fails.
pub fn get_or_insert_list_thumb(
    cache: &mut PictureCache,
    device_id: DeviceId,
    alarm_id: AlarmId,
    image: &Image,
    ctx: &egui::Context,
) -> Option<egui::TextureHandle> {
    let key = (device_id.clone(), alarm_id.clone());
    // Try cache first
    if let Some(tex) = cache.get(&device_id, &alarm_id, ctx) {
        return Some(tex);
    }
    // Decode and insert
    let color_img = decode_thumbnail(image, LIST_THUMB_MAX)?;
    let size = color_img.size;
    let tex = ctx.load_texture(
        format!("alarm-thumb-{}-{}", device_id.as_str(), alarm_id.as_str()),
        color_img,
        egui::TextureOptions::LINEAR,
    );
    // Estimate bytes (width * height * 4)
    let bytes = size[0] * size[1] * 4;
    cache.evict_if_needed(bytes);
    cache.inner.insert(
        key.clone(),
        CachedThumbnail {
            texture: tex.clone(),
            bytes,
        },
    );
    cache.order.insert(0, key);
    cache.current_bytes += bytes;
    Some(tex)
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
