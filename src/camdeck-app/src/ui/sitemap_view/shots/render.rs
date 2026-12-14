//! Draws one shot of the Map screen on the CPU, framed as the app frames its central pane.
//!
//! The CPU renderer holds at most 1280 x 720 pixels, so egui lays the screen out once at
//! 1440 x 900 and its meshes are drawn in two 1440 x 450 strips.

use std::collections::HashMap;
use std::io;

use dream_soft_render::{ClipRect, Color, Mesh, SoftwareRenderer, TextureId, Vertex};
use eframe::egui;
use eframe::egui::epaint::{ClippedPrimitive, ImageDelta, Primitive};

use super::fixture::Shot;
use crate::ui::Chrome;
use crate::ui::grid::GridMemory;
use crate::ui::map::sketch::Map2dState;
use crate::ui::shell::tests::NoTiles;
use crate::ui::theme::{self, ThemeMode};

/// The size of a shot, pixels at one pixel per point, as the mockup PNGs.
pub(super) const WIDTH: usize = 1440;
pub(super) const HEIGHT: usize = 900;
/// Frames drawn at most before a shot that still changes is taken as it is.
const MAX_FRAMES: usize = 30;
/// The height of a strip: half the shot, inside the renderer's pixel budget.
const STRIP: usize = HEIGHT / 2;
/// An extra column drawn left of each strip and then dropped. dream-soft-render 2.0.0 skips pixel
/// column 0 under a polygon (a rounded rect, a circle) whose left edge lies left of x = 0.5
/// (`polygon_lower_bound_x` in `raster/fan.rs`), so the dropped column takes the loss.
const BLEED: usize = 1;

/// A drawn shot.
pub(super) struct Picture {
    pub image: image::RgbImage,
    /// Frames drawn.
    pub frames: usize,
    /// Whether the last frame matched the one before it.
    pub settled: bool,
}

/// Draws `shot` with the real Map screen until a frame's meshes match the one before it. The
/// messages the screen sends are dropped: a shot never changes its state. Egui's clock moves one
/// predicted frame per pass, never the wall clock, so the same shot gives the same pixels.
pub(super) fn render(shot: Shot) -> io::Result<Picture> {
    let Shot { state, mut view } = shot;
    theme::set_mode(ThemeMode::Dark);
    let ctx = egui::Context::default();
    // A debug build marks widget id clashes on screen; the shipped app does not.
    ctx.options_mut(|o| o.warn_on_id_clash = false);
    crate::i18n::install_fonts(&ctx);
    theme::install(&ctx);
    crate::ui::map::install(&ctx);
    let mut sketch = Map2dState::default();
    let mut grid = GridMemory::default();
    let mut renderer = SoftwareRenderer::default();
    let mut textures = HashMap::new();
    let fill = theme::palette().bg_app;
    let screen =
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(WIDTH as f32, HEIGHT as f32));
    let mut last: Option<Vec<ClippedPrimitive>> = None;
    let mut frames = 0;
    let mut settled = false;
    while frames < MAX_FRAMES && !settled {
        let input = egui::RawInput {
            screen_rect: Some(screen),
            max_texture_side: Some(1024),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            egui::CentralPanel::no_frame()
                .frame(
                    egui::Frame::new()
                        .fill(fill)
                        .inner_margin(Chrome::CONTENT_MARGIN),
                )
                .show(ui, |ui| {
                    crate::ui::map::show(ui, &state, &NoTiles, &mut sketch, &mut view, &mut grid);
                });
        });
        let uploads = !out.textures_delta.set.is_empty();
        for (id, deltas) in &out.textures_delta.set {
            for delta in deltas {
                upload(&mut renderer, &mut textures, *id, delta)?;
            }
        }
        let primitives = ctx.tessellate(out.shapes, 1.0);
        for id in &out.textures_delta.free {
            if let Some(texture) = textures.remove(id) {
                renderer.free_texture(texture).map_err(io::Error::other)?;
            }
        }
        // Applied above; epaint asserts in a debug build that a delta is cleared before it drops.
        out.textures_delta.clear();
        frames += 1;
        settled = !uploads && last.is_some_and(|l| same(&l, &primitives));
        last = Some(primitives);
    }
    let image = draw(&mut renderer, &textures, &last.unwrap_or_default())?;
    Ok(Picture {
        image,
        frames,
        settled,
    })
}

/// Applies one of egui's texture uploads, whole or in part.
fn upload(
    renderer: &mut SoftwareRenderer,
    textures: &mut HashMap<egui::TextureId, TextureId>,
    id: egui::TextureId,
    delta: &ImageDelta,
) -> io::Result<()> {
    let egui::ImageData::Color(image) = &delta.image;
    let [w, h] = image.size;
    let pixels: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
    match (delta.pos, textures.get(&id)) {
        (Some([x, y]), Some(&texture)) => renderer
            .update_texture(texture, x, y, w, h, &pixels)
            .map_err(io::Error::other)?,
        (Some(_), None) => return Err(io::Error::other("a partial upload to an unknown texture")),
        (None, old) => {
            if let Some(&old) = old {
                renderer.free_texture(old).map_err(io::Error::other)?;
            }
            let texture = renderer
                .create_texture(w, h, &pixels)
                .map_err(io::Error::other)?;
            textures.insert(id, texture);
        }
    }
    Ok(())
}

/// Whether two frames tessellate to the same meshes.
fn same(a: &[ClippedPrimitive], b: &[ClippedPrimitive]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.clip_rect == b.clip_rect
                && matches!((&a.primitive, &b.primitive), (Primitive::Mesh(x), Primitive::Mesh(y)) if x == y)
        })
}

/// Draws the meshes strip by strip and joins the strips into one RGB image. Every pixel is opaque
/// (the pane is filled first), so the premultiplied colour is the colour.
fn draw(
    renderer: &mut SoftwareRenderer,
    textures: &HashMap<egui::TextureId, TextureId>,
    primitives: &[ClippedPrimitive],
) -> io::Result<image::RgbImage> {
    let mut image = image::RgbImage::new(WIDTH as u32, HEIGHT as u32);
    let (w, h) = (WIDTH + BLEED, STRIP);
    let mut vertices: Vec<Vertex> = Vec::new();
    for top in [0, STRIP] {
        let mut frame = renderer.begin_frame(w, h).map_err(io::Error::other)?;
        frame.clear(Color::from_rgb(0, 0, 0));
        let offset = egui::vec2(-(BLEED as f32), top as f32);
        for p in primitives {
            let Primitive::Mesh(mesh) = &p.primitive else {
                return Err(io::Error::other("the Map screen drew a paint callback"));
            };
            let Some(clip) = tile_clip(p.clip_rect.translate(-offset), w, h) else {
                continue;
            };
            let texture = textures
                .get(&mesh.texture_id)
                .copied()
                .ok_or_else(|| io::Error::other("a mesh uses an unknown texture"))?;
            vertices.clear();
            vertices.extend(mesh.vertices.iter().map(|v| {
                let pos = v.pos - offset;
                let [r, g, b, a] = v.color.to_array();
                Vertex::new(
                    [pos.x, pos.y],
                    [v.uv.x, v.uv.y],
                    Color::from_rgba_premultiplied(r, g, b, a),
                )
            }));
            let mesh = Mesh {
                vertices: &vertices,
                indices: &mesh.indices,
                texture: Some(texture),
            };
            frame.mesh(mesh, clip).map_err(io::Error::other)?;
        }
        let surface = renderer.surface();
        for (y, row) in surface.pixels.chunks_exact(w * 4).enumerate() {
            for (x, px) in row.as_chunks::<4>().0.iter().enumerate().skip(BLEED) {
                let (x, y) = (x - BLEED, top + y);
                image.put_pixel(x as u32, y as u32, image::Rgb([px[0], px[1], px[2]]));
            }
        }
    }
    Ok(image)
}

/// A clip rectangle in strip pixels, rounded as egui's own GPU painter rounds it; `None` when it
/// misses the strip.
fn tile_clip(rect: egui::Rect, w: usize, h: usize) -> Option<ClipRect> {
    let px = |v: f32, max: usize| v.round().clamp(0.0, max as f32) as u32;
    let clip = ClipRect::new(
        px(rect.min.x, w),
        px(rect.min.y, h),
        px(rect.max.x, w),
        px(rect.max.y, h),
    );
    (clip.min_x < clip.max_x && clip.min_y < clip.max_y).then_some(clip)
}
