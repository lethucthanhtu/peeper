//! Frame upload to GL textures.
//!
//! Ported from the S1 spike: one `RGBA8` texture per tile, filled with BGRA bytes through
//! `tex_sub_image_2d`, honouring the decoder stride with `UNPACK_ROW_LENGTH`. Each texture is
//! registered with eframe exactly once, so its `egui::TextureId` stays the same for the life
//! of the tile even when the frame size changes.

use std::collections::HashMap;

use eframe::egui;
use eframe::glow::{self, HasContext};

use camdeck_core::frame::{CropRect, DecodedFrame};
use camdeck_core::ids::DeviceId;

/// `UNPACK_ROW_LENGTH` in pixels for a BGRA frame whose rows are `stride` bytes apart.
pub fn row_length_px(stride: u32, _w: u32) -> i32 {
    (stride / 4) as i32
}

/// Bytes GL reads for a `w`×`h` BGRA frame with `stride`-byte rows: every row but the last
/// is a full stride, the last is only `w * 4`. `None` if the frame cannot be uploaded.
pub fn upload_len(stride: u32, w: u32, h: u32) -> Option<usize> {
    let row = w as usize * 4;
    if w == 0 || h == 0 || !stride.is_multiple_of(4) || (stride as usize) < row {
        return None;
    }
    Some(stride as usize * (h as usize - 1) + row)
}

/// One GL texture registered with eframe for one tile.
pub struct TileTexture {
    tex: glow::Texture,
    id: egui::TextureId,
    w: u32,
    h: u32,
    /// The part of the source the last frame shows (ADR-0053).
    crop: CropRect,
}

impl TileTexture {
    /// Creates the texture at `w`×`h` and registers it once with eframe.
    pub fn new(
        gl: &glow::Context,
        frame: &mut eframe::Frame,
        w: u32,
        h: u32,
    ) -> Result<Self, String> {
        let (w, h) = (w.max(1), h.max(1));
        // SAFETY: called on the UI thread that owns the current GL context; the texture is
        // allocated with no initial data.
        let tex = unsafe {
            let tex = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            for (p, v) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, p, v as i32);
            }
            alloc(gl, w, h);
            gl.bind_texture(glow::TEXTURE_2D, None);
            tex
        };
        // eframe now owns the texture and deletes it on exit; it is never deleted here.
        let id = frame.register_native_glow_texture(tex);
        Ok(Self {
            tex,
            id,
            w,
            h,
            crop: CropRect::FULL,
        })
    }

    pub fn texture_id(&self) -> egui::TextureId {
        self.id
    }

    /// Size of the last frame uploaded (or the allocation size before the first one).
    pub fn size(&self) -> (u32, u32) {
        (self.w, self.h)
    }

    /// The part of the source the last frame uploaded shows.
    pub fn crop(&self) -> CropRect {
        self.crop
    }

    /// Uploads one frame. On a size change the same texture is reallocated first, so the
    /// `TextureId` does not change. Frames with a bad stride or short buffer are skipped.
    pub fn upload(&mut self, gl: &glow::Context, f: &DecodedFrame) -> Result<(), String> {
        let need = upload_len(f.stride, f.width, f.height)
            .filter(|n| f.data.len() >= *n)
            .ok_or_else(|| {
                format!(
                    "frame {}x{} stride {} len {} cannot be uploaded",
                    f.width,
                    f.height,
                    f.stride,
                    f.data.len()
                )
            })?;
        let resize = (f.width, f.height) != (self.w, self.h);
        // SAFETY: UI thread with the current GL context; `f.data` holds at least `need` bytes,
        // which covers `height` rows of `stride` bytes as GL reads them with UNPACK_ROW_LENGTH.
        unsafe {
            gl.bind_texture(glow::TEXTURE_2D, Some(self.tex));
            if resize {
                alloc(gl, f.width, f.height);
            }
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, row_length_px(f.stride, f.width));
            gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                0,
                0,
                f.width as i32,
                f.height as i32,
                glow::BGRA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&f.data[..need])),
            );
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
            gl.bind_texture(glow::TEXTURE_2D, None);
        }
        (self.w, self.h) = (f.width, f.height);
        self.crop = f.crop;
        Ok(())
    }

    /// Shrinks the texture to 1×1 so a parked texture holds almost no GPU memory.
    fn shrink(&mut self, gl: &glow::Context) {
        // SAFETY: UI thread with the current GL context; no initial data.
        unsafe {
            gl.bind_texture(glow::TEXTURE_2D, Some(self.tex));
            alloc(gl, 1, 1);
            gl.bind_texture(glow::TEXTURE_2D, None);
        }
        (self.w, self.h) = (1, 1);
        self.crop = CropRect::FULL;
    }
}

/// (Re)allocates the bound texture with no data.
///
/// # Safety
/// The caller is on the GL thread with a texture bound to `TEXTURE_2D`.
unsafe fn alloc(gl: &glow::Context, w: u32, h: u32) {
    // SAFETY: forwarded from the caller.
    unsafe {
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            w as i32,
            h as i32,
            0,
            glow::BGRA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(None),
        );
    }
}

/// The UI's textures, by device.
///
/// eframe 0.37 has no way to unregister a native texture (`Frame` exposes only
/// `register_native_glow_texture`), and deleting a registered texture would make eframe
/// delete it twice. So the texture of a removed camera is shrunk to 1×1 and parked, and the
/// next new tile reuses it instead of registering another one.
#[derive(Default)]
pub struct TileTextures {
    live: HashMap<DeviceId, TileTexture>,
    spare: Vec<TileTexture>,
}

impl TileTextures {
    pub fn get(&self, id: &DeviceId) -> Option<&TileTexture> {
        self.live.get(id)
    }

    /// Uploads `f` into the device's texture, taking a parked texture or creating one first.
    pub fn upload(
        &mut self,
        gl: &glow::Context,
        frame: &mut eframe::Frame,
        id: &DeviceId,
        f: &DecodedFrame,
    ) -> Result<(), String> {
        if !self.live.contains_key(id) {
            let tex = match self.spare.pop() {
                Some(t) => t,
                None => TileTexture::new(gl, frame, f.width, f.height)?,
            };
            self.live.insert(id.clone(), tex);
        }
        self.live.get_mut(id).map_or(Ok(()), |t| t.upload(gl, f))
    }

    /// Parks the textures of devices for which `keep` is false.
    pub fn retain(&mut self, gl: &glow::Context, mut keep: impl FnMut(&DeviceId) -> bool) {
        let gone: Vec<DeviceId> = self.live.keys().filter(|id| !keep(id)).cloned().collect();
        for id in gone {
            if let Some(mut t) = self.live.remove(&id) {
                t.shrink(gl);
                self.spare.push(t);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stride_padding_rows_upload_correct_len() {
        // 1280 px wide, rows padded to 1344 px (5376 bytes).
        assert_eq!(row_length_px(5376, 1280), 1344);
        assert_eq!(row_length_px(1280 * 4, 1280), 1280);
        // Last row is only w*4 bytes.
        assert_eq!(upload_len(5376, 1280, 720), Some(5376 * 719 + 1280 * 4));
        assert_eq!(upload_len(16, 4, 1), Some(16));
    }

    #[test]
    fn bad_strides_are_rejected() {
        assert_eq!(upload_len(5378, 1280, 720), None, "not a multiple of 4");
        assert_eq!(upload_len(1000, 1280, 720), None, "shorter than a row");
        assert_eq!(upload_len(5376, 0, 720), None);
        assert_eq!(upload_len(5376, 1280, 0), None);
    }
}
