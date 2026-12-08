//! Display-only sharpening for zoomed tiles (ADR-0053).
//!
//! A zoomed tile is drawn by one GLSL pass instead of egui's bilinear mesh: a 4x4 Lanczos2
//! resample, clamped to the nearest 2x2 texels so edges do not ring, then a contrast-adaptive
//! sharpen (CAS-like) from the four cross neighbours. It reads the tile's existing texture,
//! so it costs nothing on the CPU and nothing at all while no tile is zoomed. The geometry is
//! the same feathered, rounded-corner mesh egui would draw; only the shader differs.
//!
//! The pass runs in an `egui_glow` paint callback. If the program cannot be built the error
//! is logged once and every later frame falls back to the plain mesh.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use eframe::egui;
use eframe::egui_glow;
use eframe::glow::{self, HasContext};

use camdeck_config::model::SharperZoom;

use crate::ui::zoom::TileZoom;

/// How hard the CAS step sharpens, 0..1 (FidelityFX's "sharpness").
pub const SHARPNESS: f32 = 0.5;

/// The sharpening pass draws this tile: Sharper zoom is Auto and the tile is zoomed in. At
/// 1x the picture is shown at or below its own size and the plain bilinear mesh is kept.
pub fn wants(setting: SharperZoom, zoom: TileZoom) -> bool {
    setting == SharperZoom::Auto && zoom.is_zoomed()
}

/// The Lanczos2 kernel the fragment shader uses (kept here so it can be tested).
pub fn lanczos2(x: f32) -> f32 {
    let x = x.abs();
    if x < 1e-5 {
        return 1.0;
    }
    if x >= 2.0 {
        return 0.0;
    }
    let px = std::f32::consts::PI * x;
    2.0 * px.sin() * (px * 0.5).sin() / (px * px)
}

/// The four normalised Lanczos2 weights for a sample `f` (0..1) past the texel at index 1.
pub fn lanczos2_weights(f: f32) -> [f32; 4] {
    let w = [-1.0, 0.0, 1.0, 2.0].map(|i: f32| lanczos2(i - f));
    let sum: f32 = w.iter().sum();
    w.map(|v| v / sum)
}

/// A point in egui points to clip space for a callback whose GL viewport is `vp` (egui_glow
/// sets it to the callback rect in pixels, `y` from the bottom of a `screen_h`-pixel screen).
pub fn to_ndc(
    p: egui::Pos2,
    ppp: f32,
    vp: &egui::epaint::ViewportInPixels,
    screen_h: u32,
) -> [f32; 2] {
    let (x, y) = (p.x * ppp, screen_h as f32 - p.y * ppp);
    [
        (x - vp.left_px as f32) / vp.width_px as f32 * 2.0 - 1.0,
        (y - vp.from_bottom_px as f32) / vp.height_px as f32 * 2.0 - 1.0,
    ]
}

/// Interleaved vertex data `[x, y, u, v, r, g, b, a]` in clip space, colours 0..1 (still
/// premultiplied gamma, as egui's own shader takes them).
pub fn vertices(
    mesh: &egui::Mesh,
    ppp: f32,
    vp: &egui::epaint::ViewportInPixels,
    screen_h: u32,
) -> Vec<f32> {
    let mut out = Vec::with_capacity(mesh.vertices.len() * 8);
    for v in &mesh.vertices {
        let [x, y] = to_ndc(v.pos, ppp, vp, screen_h);
        let c = v.color.to_array().map(|c| c as f32 / 255.0);
        out.extend_from_slice(&[x, y, v.uv.x, v.uv.y, c[0], c[1], c[2], c[3]]);
    }
    out
}

const VERTEX: &str = r#"
#if NEW_SHADER_INTERFACE
    #define I in
    #define O out
#else
    #define I attribute
    #define O varying
#endif
I vec2 a_pos;
I vec2 a_tc;
I vec4 a_rgba;
O vec2 v_tc;
O vec4 v_rgba;
void main() {
    gl_Position = vec4(a_pos, 0.0, 1.0);
    v_tc = a_tc;
    v_rgba = a_rgba;
}
"#;

const FRAGMENT: &str = r#"
#ifdef GL_ES
    #if defined(GL_FRAGMENT_PRECISION_HIGH) && GL_FRAGMENT_PRECISION_HIGH == 1
        precision highp float;
    #else
        precision mediump float;
    #endif
#endif
uniform sampler2D u_tex;
uniform vec2 u_texel;
uniform float u_sharp;
#if NEW_SHADER_INTERFACE
    in vec2 v_tc;
    in vec4 v_rgba;
    out vec4 f_color;
    #define gl_FragColor f_color
    #define texture2D texture
#else
    varying vec2 v_tc;
    varying vec4 v_rgba;
#endif

float lanczos2(float x) {
    x = abs(x);
    if (x < 1e-5) return 1.0;
    if (x >= 2.0) return 0.0;
    float px = 3.14159265 * x;
    return 2.0 * sin(px) * sin(px * 0.5) / (px * px);
}

vec3 tap(vec2 texel) {
    return texture2D(u_tex, (texel + 0.5) * u_texel).rgb;
}

void main() {
    vec2 pos = v_tc / u_texel - 0.5;
    vec2 base = floor(pos);
    vec2 f = pos - base;
    vec3 sum = vec3(0.0);
    float wsum = 0.0;
    vec3 lo = vec3(1.0);
    vec3 hi = vec3(0.0);
    for (int j = -1; j <= 2; j++) {
        for (int i = -1; i <= 2; i++) {
            vec3 s = tap(base + vec2(float(i), float(j)));
            float w = lanczos2(float(i) - f.x) * lanczos2(float(j) - f.y);
            sum += s * w;
            wsum += w;
            if (i >= 0 && i <= 1 && j >= 0 && j <= 1) {
                lo = min(lo, s);
                hi = max(hi, s);
            }
        }
    }
    // Clamp to the 2x2 around the sample so edges do not ring.
    vec3 c = clamp(sum / wsum, lo, hi);

    // Contrast-adaptive sharpen from the cross neighbours one texel away.
    vec3 n = texture2D(u_tex, v_tc - vec2(0.0, u_texel.y)).rgb;
    vec3 s = texture2D(u_tex, v_tc + vec2(0.0, u_texel.y)).rgb;
    vec3 e = texture2D(u_tex, v_tc + vec2(u_texel.x, 0.0)).rgb;
    vec3 w = texture2D(u_tex, v_tc - vec2(u_texel.x, 0.0)).rgb;
    vec3 mn = min(c, min(min(n, s), min(e, w)));
    vec3 mx = max(c, max(max(n, s), max(e, w)));
    vec3 amp = sqrt(clamp(min(mn, 1.0 - mx) / max(mx, vec3(1e-4)), 0.0, 1.0));
    vec3 k = -amp / mix(8.0, 5.0, u_sharp);
    c = clamp((c + k * (n + s + e + w)) / (1.0 + 4.0 * k), 0.0, 1.0);

    float a = texture2D(u_tex, v_tc).a;
    gl_FragColor = v_rgba * vec4(c, a);
}
"#;

const UNKNOWN: u8 = 0;
const READY: u8 = 1;
const FAILED: u8 = 2;

/// Whether the program built: once it failed, tiles go back to the plain mesh.
static STATUS: AtomicU8 = AtomicU8::new(UNKNOWN);

/// The pass can be used (it has not failed to build).
pub fn available() -> bool {
    STATUS.load(Ordering::Relaxed) != FAILED
}

struct Gl {
    program: glow::Program,
    vao: Option<glow::VertexArray>,
    vbo: glow::Buffer,
    ebo: glow::Buffer,
    a_pos: u32,
    a_tc: u32,
    a_rgba: u32,
    u_tex: glow::UniformLocation,
    u_texel: glow::UniformLocation,
    u_sharp: glow::UniformLocation,
}

thread_local! {
    /// Built on first use on the paint thread; eframe deletes the GL context at exit.
    static GL: RefCell<Option<Gl>> = const { RefCell::new(None) };
}

/// Builds the program.
///
/// # Safety
/// Called on the paint thread with the current GL context.
unsafe fn build(gl: &glow::Context) -> Result<Gl, String> {
    let sv = egui_glow::ShaderVersion::get(gl);
    let header = format!(
        "{}\n#define NEW_SHADER_INTERFACE {}\n",
        sv.version_declaration(),
        i32::from(sv.is_new_shader_interface())
    );
    // SAFETY: forwarded from the caller.
    unsafe {
        let program = gl.create_program()?;
        let mut shaders = Vec::new();
        for (kind, src) in [
            (glow::VERTEX_SHADER, VERTEX),
            (glow::FRAGMENT_SHADER, FRAGMENT),
        ] {
            let sh = gl.create_shader(kind)?;
            gl.shader_source(sh, &format!("{header}{src}"));
            gl.compile_shader(sh);
            if !gl.get_shader_compile_status(sh) {
                return Err(gl.get_shader_info_log(sh));
            }
            gl.attach_shader(program, sh);
            shaders.push(sh);
        }
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            return Err(gl.get_program_info_log(program));
        }
        for sh in shaders {
            gl.detach_shader(program, sh);
            gl.delete_shader(sh);
        }
        let attr = |n| {
            gl.get_attrib_location(program, n)
                .ok_or_else(|| format!("no attribute {n}"))
        };
        let uni = |n| {
            gl.get_uniform_location(program, n)
                .ok_or_else(|| format!("no uniform {n}"))
        };
        Ok(Gl {
            a_pos: attr("a_pos")?,
            a_tc: attr("a_tc")?,
            a_rgba: attr("a_rgba")?,
            u_tex: uni("u_tex")?,
            u_texel: uni("u_texel")?,
            u_sharp: uni("u_sharp")?,
            // Without VAOs (GL 2 / ES 2) egui re-points its attributes on every bind, so the
            // attributes set below never leak into its draws.
            vao: gl.create_vertex_array().ok(),
            vbo: gl.create_buffer()?,
            ebo: gl.create_buffer()?,
            program,
        })
    }
}

/// Draws `mesh` (built by `Path::fill_with_uv`) with the sharpening pass.
fn draw(
    info: &egui::PaintCallbackInfo,
    painter: &egui_glow::Painter,
    mesh: &egui::Mesh,
    size: (u32, u32),
) {
    let gl = painter.gl();
    let Some(tex) = painter.texture(mesh.texture_id) else {
        return;
    };
    GL.with_borrow_mut(|slot| {
        if slot.is_none() && STATUS.load(Ordering::Relaxed) == UNKNOWN {
            // SAFETY: egui_glow calls paint callbacks on the paint thread with its context.
            match unsafe { build(gl) } {
                Ok(g) => {
                    *slot = Some(g);
                    STATUS.store(READY, Ordering::Relaxed);
                }
                Err(e) => {
                    tracing::warn!("sharper zoom shader unavailable, using bilinear: {e}");
                    STATUS.store(FAILED, Ordering::Relaxed);
                }
            }
        }
        let Some(g) = slot.as_ref() else {
            return;
        };
        let vp = info.viewport_in_pixels();
        let verts = vertices(mesh, info.pixels_per_point, &vp, info.screen_size_px[1]);
        let stride = 8 * 4;
        // SAFETY: paint thread, current context; buffers and program are ours. egui_glow
        // restores its own program, VAO, blend and viewport after the callback.
        unsafe {
            gl.use_program(Some(g.program));
            gl.bind_vertex_array(g.vao);
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(g.vbo));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes_f32(&verts), glow::STREAM_DRAW);
            for (loc, n, off) in [(g.a_pos, 2, 0), (g.a_tc, 2, 8), (g.a_rgba, 4, 16)] {
                gl.enable_vertex_attrib_array(loc);
                gl.vertex_attrib_pointer_f32(loc, n, glow::FLOAT, false, stride, off);
            }
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(g.ebo));
            gl.buffer_data_u8_slice(
                glow::ELEMENT_ARRAY_BUFFER,
                bytes_u32(&mesh.indices),
                glow::STREAM_DRAW,
            );
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            gl.uniform_1_i32(Some(&g.u_tex), 0);
            gl.uniform_2_f32(
                Some(&g.u_texel),
                1.0 / size.0.max(1) as f32,
                1.0 / size.1.max(1) as f32,
            );
            gl.uniform_1_f32(Some(&g.u_sharp), SHARPNESS);
            gl.draw_elements(
                glow::TRIANGLES,
                mesh.indices.len() as i32,
                glow::UNSIGNED_INT,
                0,
            );
            for loc in [g.a_pos, g.a_tc, g.a_rgba] {
                gl.disable_vertex_attrib_array(loc);
            }
            gl.bind_vertex_array(None);
        }
    });
}

fn bytes_f32(v: &[f32]) -> &[u8] {
    // SAFETY: f32 has no padding and any bit pattern is a valid u8; the length is in bytes.
    unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), std::mem::size_of_val(v)) }
}

fn bytes_u32(v: &[u32]) -> &[u8] {
    // SAFETY: as `bytes_f32`.
    unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), std::mem::size_of_val(v)) }
}

/// A paint callback that draws `mesh` (whose texture is `size` texels) with the pass.
pub fn callback(mesh: egui::Mesh, size: (u32, u32)) -> egui::PaintCallback {
    // One point of slack so the feathered edge is never cut by the viewport rounding.
    let rect = mesh.calc_bounds().expand(1.0);
    egui::PaintCallback {
        rect,
        callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
            draw(&info, painter, &mesh, size)
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pass_runs_only_on_a_zoomed_tile_with_sharper_zoom_on() {
        let zoomed = TileZoom {
            scale: 2.0,
            ..TileZoom::default()
        };
        assert!(wants(SharperZoom::Auto, zoomed));
        assert!(!wants(SharperZoom::Off, zoomed), "Off keeps bilinear");
        assert!(
            !wants(SharperZoom::Auto, TileZoom::default()),
            "1x keeps bilinear"
        );
    }

    #[test]
    fn lanczos_weights_sum_to_one_and_pass_a_texel_through() {
        assert_eq!(lanczos2(0.0), 1.0);
        assert!(lanczos2(1.0).abs() < 1e-6 && lanczos2(2.0) == 0.0);
        for f in [0.0, 0.25, 0.5, 0.9] {
            let w = lanczos2_weights(f);
            assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-5, "{f}: {w:?}");
        }
        let w = lanczos2_weights(0.0);
        assert!((w[1] - 1.0).abs() < 1e-6 && w[0].abs() < 1e-6 && w[2].abs() < 1e-6);
        // Halfway between two texels both get the same weight, the outer two a small lobe.
        let w = lanczos2_weights(0.5);
        assert!((w[1] - w[2]).abs() < 1e-6 && w[0] < 0.0 && w[3] < 0.0);
    }

    #[test]
    fn points_map_to_clip_space_of_the_callback_viewport() {
        // A 200x100 px viewport at (100, 50) from the top-left of a 600 px high screen, 2x DPI.
        let vp = egui::epaint::ViewportInPixels {
            left_px: 100,
            top_px: 50,
            from_bottom_px: 450,
            width_px: 200,
            height_px: 100,
        };
        let at = |x, y| to_ndc(egui::pos2(x, y), 2.0, &vp, 600);
        assert_eq!(at(50.0, 25.0), [-1.0, 1.0], "top-left");
        assert_eq!(at(150.0, 75.0), [1.0, -1.0], "bottom-right");
        assert_eq!(at(100.0, 50.0), [0.0, 0.0], "centre");
    }

    #[test]
    fn vertices_carry_position_uv_and_colour() {
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(egui::pos2(0.0, 0.0), egui::Color32::from_white_alpha(0));
        mesh.vertices[0].uv = egui::pos2(0.25, 0.75);
        let vp = egui::epaint::ViewportInPixels {
            left_px: 0,
            top_px: 0,
            from_bottom_px: 0,
            width_px: 10,
            height_px: 10,
        };
        let v = vertices(&mesh, 1.0, &vp, 10);
        assert_eq!(v, vec![-1.0, 1.0, 0.25, 0.75, 0.0, 0.0, 0.0, 0.0]);
    }
}
