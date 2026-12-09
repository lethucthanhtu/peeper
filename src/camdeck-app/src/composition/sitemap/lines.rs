//! Vertical line segments in a still (poles, door frames, wall corners), for the tilt estimate.
//!
//! Pipeline on a grey copy of at most [`MAX_WORK_WIDTH`] pixels: Sobel gradient, keep strong
//! pixels whose edge is near vertical, thin them to one pixel per row, link them into chains and
//! fit a line to each long, straight chain. A few wrong segments are fine downstream (RANSAC),
//! so the filters favour straight, long chains over recall.

use camdeck_geo::calib::Segment;
use image::RgbImage;

/// Pictures with a side shorter than this give no segments.
const MIN_SIDE_PX: u32 = 64;
/// The working copy is at most this wide (integer box downscale).
const MAX_WORK_WIDTH: u32 = 640;
/// Smallest horizontal Sobel response of an edge pixel (4 times the grey step, so about 25 levels).
const MIN_GRADIENT: i32 = 100;
/// An edge leans at most `tan 35 deg` from vertical: `|gy| * 10 <= |gx| * 7`.
const MAX_GRADIENT_TILT: (i32, i32) = (10, 7);
/// A fitted chain leans at most this (`tan 40 deg`) from vertical.
const MAX_FIT_LEAN_TAN: f32 = 0.84;
/// Shortest chain as a fraction of the working height, and its floor in working pixels.
const MIN_LENGTH_FRAC: f32 = 0.08;
const MIN_LENGTH_PX: f32 = 10.0;
/// Largest rms distance of a chain's pixels from its line, in working pixels.
const MAX_RMS_PX: f32 = 1.2;
/// Fewest edge pixels per unit of chain length (a vertical chain has one per row).
const MIN_FILL: f32 = 0.5;
/// At most this many segments, the longest first.
const MAX_SEGMENTS: usize = 40;
/// Links between edge pixels: one row down with 1 px of slack, or two rows down (a one-row gap)
/// with 2 px of slack. Together with their mirror images they make the neighbourhood.
const LINKS: [(i32, i32); 8] = [
    (-1, 1),
    (0, 1),
    (1, 1),
    (-2, 2),
    (-1, 2),
    (0, 2),
    (1, 2),
    (2, 2),
];

/// Segments of near-vertical structures in `img`, in pixels of `img`.
pub fn vertical_segments(img: &RgbImage) -> Vec<Segment> {
    if img.width() < MIN_SIDE_PX || img.height() < MIN_SIDE_PX {
        return Vec::new();
    }
    let grey = Grey::downscaled(img);
    let edges = thin_vertical_edges(&grey);
    let min_len = (MIN_LENGTH_FRAC * grey.h as f32).max(MIN_LENGTH_PX);
    let mut found: Vec<(f32, Segment)> = chains(&edges, grey.w, grey.h)
        .iter()
        .filter_map(|chain| fit_chain(chain, min_len))
        .collect();
    found.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then(a.1.a[0].total_cmp(&b.1.a[0]))
            .then(a.1.a[1].total_cmp(&b.1.a[1]))
    });
    found.truncate(MAX_SEGMENTS);
    let scale = grey.scale as f32;
    let to_source = |p: [f32; 2]| p.map(|v| (v + 0.5) * scale - 0.5);
    found
        .into_iter()
        .map(|(_, s)| Segment {
            a: to_source(s.a),
            b: to_source(s.b),
        })
        .collect()
}

/// A grey picture, `scale` times smaller than its source in each direction.
struct Grey {
    w: usize,
    h: usize,
    scale: usize,
    px: Vec<u8>,
}

impl Grey {
    /// Box-averaged luminance of `img` reduced to at most [`MAX_WORK_WIDTH`] pixels wide.
    fn downscaled(img: &RgbImage) -> Self {
        let scale = (img.width().div_ceil(MAX_WORK_WIDTH).max(1)) as usize;
        let (w, h) = (img.width() as usize / scale, img.height() as usize / scale);
        let stride = img.width() as usize * 3;
        let raw = img.as_raw();
        let mut px = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let mut sum = 0u32;
                for row in raw.chunks_exact(stride).skip(y * scale).take(scale) {
                    for p in row[x * scale * 3..(x + 1) * scale * 3].as_chunks::<3>().0 {
                        sum += 77 * u32::from(p[0]) + 150 * u32::from(p[1]) + 29 * u32::from(p[2]);
                    }
                }
                px.push((sum / (256 * (scale * scale) as u32)) as u8);
            }
        }
        Self { w, h, scale, px }
    }
}

/// Sign of the horizontal gradient (`1`, `-1`) at one-pixel-wide near-vertical edges, else `0`.
fn thin_vertical_edges(g: &Grey) -> Vec<i8> {
    let at = |x: usize, y: usize| i32::from(g.px[y * g.w + x]);
    let mut gx = vec![0i32; g.w * g.h];
    for y in 1..g.h - 1 {
        for x in 1..g.w - 1 {
            let dx = (at(x + 1, y - 1) + 2 * at(x + 1, y) + at(x + 1, y + 1))
                - (at(x - 1, y - 1) + 2 * at(x - 1, y) + at(x - 1, y + 1));
            let dy = (at(x - 1, y + 1) + 2 * at(x, y + 1) + at(x + 1, y + 1))
                - (at(x - 1, y - 1) + 2 * at(x, y - 1) + at(x + 1, y - 1));
            let near_vertical = dy.abs() * MAX_GRADIENT_TILT.0 <= dx.abs() * MAX_GRADIENT_TILT.1;
            if dx.abs() >= MIN_GRADIENT && near_vertical {
                gx[y * g.w + x] = dx;
            }
        }
    }
    let mut edges = vec![0i8; g.w * g.h];
    for i in 1..gx.len() - 1 {
        let m = gx[i].abs();
        if m > 0 && m > gx[i - 1].abs() && m >= gx[i + 1].abs() {
            edges[i] = gx[i].signum() as i8;
        }
    }
    edges
}

/// Connected chains of same-sign edge pixels as `[x, y]` lists, in scan order.
fn chains(edges: &[i8], w: usize, h: usize) -> Vec<Vec<[u16; 2]>> {
    let mut seen = vec![false; edges.len()];
    let mut out = Vec::new();
    for start in 0..edges.len() {
        if edges[start] == 0 || seen[start] {
            continue;
        }
        seen[start] = true;
        let mut stack = vec![start];
        let mut chain = Vec::new();
        while let Some(i) = stack.pop() {
            let (x, y) = ((i % w) as i32, (i / w) as i32);
            chain.push([x as u16, y as u16]);
            for (dx, dy) in LINKS.iter().flat_map(|&(dx, dy)| [(dx, dy), (-dx, -dy)]) {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                    continue;
                }
                let n = ny as usize * w + nx as usize;
                if edges[n] == edges[start] && !seen[n] {
                    seen[n] = true;
                    stack.push(n);
                }
            }
        }
        out.push(chain);
    }
    out
}

/// Principal-axis line through `chain` and its length, when the chain is long, straight and
/// near vertical enough; the segment runs top to bottom, in working pixels.
fn fit_chain(chain: &[[u16; 2]], min_len: f32) -> Option<(f32, Segment)> {
    let n = chain.len() as f32;
    if n < min_len * MIN_FILL {
        return None;
    }
    let pts = chain.iter().map(|p| [f32::from(p[0]), f32::from(p[1])]);
    let mean = pts
        .clone()
        .fold([0.0, 0.0], |m, p| [m[0] + p[0] / n, m[1] + p[1] / n]);
    let (mut sxx, mut sxy, mut syy) = (0.0f32, 0.0f32, 0.0f32);
    for p in pts.clone() {
        let (dx, dy) = (p[0] - mean[0], p[1] - mean[1]);
        (sxx, sxy, syy) = (sxx + dx * dx / n, sxy + dx * dy / n, syy + dy * dy / n);
    }
    let angle = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    let mut dir = [angle.cos(), angle.sin()];
    if dir[1] < 0.0 {
        dir = [-dir[0], -dir[1]];
    }
    let half_gap = (sxx - syy) / 2.0;
    let rms = ((sxx + syy) / 2.0 - (half_gap * half_gap + sxy * sxy).sqrt())
        .max(0.0)
        .sqrt();
    let along = |p: [f32; 2]| (p[0] - mean[0]) * dir[0] + (p[1] - mean[1]) * dir[1];
    let (lo, hi) = pts.fold((f32::MAX, f32::MIN), |(lo, hi), p| {
        (lo.min(along(p)), hi.max(along(p)))
    });
    let len = hi - lo;
    let straight = rms <= MAX_RMS_PX && dir[0].abs() <= MAX_FIT_LEAN_TAN * dir[1];
    if !straight || len < min_len || n < len * MIN_FILL {
        return None;
    }
    let end = |t: f32| [mean[0] + dir[0] * t, mean[1] + dir[1] * t];
    Some((
        len,
        Segment {
            a: end(lo),
            b: end(hi),
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    const GREY: u8 = 150;
    const DARK: u8 = 40;

    /// A grey picture with soft-edged dark bars of half width `HALF` from `a` to `b` painted in.
    fn picture(w: u32, h: u32, bars: &[([f32; 2], [f32; 2])]) -> RgbImage {
        const HALF: f32 = 4.0;
        let mut img = RgbImage::from_pixel(w, h, Rgb([GREY; 3]));
        for (x, y, px) in img.enumerate_pixels_mut() {
            let p = [x as f32, y as f32];
            let cover = bars
                .iter()
                .map(|&(a, b)| (HALF + 0.5 - distance_to_segment(p, a, b)).clamp(0.0, 1.0))
                .fold(0.0, f32::max);
            let v = f32::from(GREY) + cover * (f32::from(DARK) - f32::from(GREY));
            *px = Rgb([v as u8; 3]);
        }
        img
    }

    fn distance_to_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
        let (ab, ap) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
        let t = ((ap[0] * ab[0] + ap[1] * ab[1]) / (ab[0] * ab[0] + ab[1] * ab[1])).clamp(0.0, 1.0);
        (ap[0] - t * ab[0]).hypot(ap[1] - t * ab[1])
    }

    /// Degrees the segment leans from vertical (positive when the lower end is to the right).
    fn lean_deg(s: &Segment) -> f32 {
        let (d, down) = (s.b[0] - s.a[0], s.b[1] - s.a[1]);
        (d * down.signum()).atan2(down.abs()).to_degrees()
    }

    #[test]
    fn vertical_bars_give_their_edges_and_a_diagonal_gives_none() {
        let centres = [50.0, 110.0, 170.0, 230.0];
        let mut bars: Vec<_> = centres.iter().map(|&x| ([x, 20.0], [x, 220.0])).collect();
        bars.push(([262.0, 30.0], [315.0, 60.0]));
        let segs = vertical_segments(&picture(330, 240, &bars));
        for c in centres {
            let near = |x: f32| (x - (c - 4.0)).abs() <= 2.0 || (x - (c + 4.0)).abs() <= 2.0;
            let best = segs.iter().find(|s| near(s.a[0]) && near(s.b[0]));
            assert!(
                best.is_some_and(|s| s.b[1] - s.a[1] > 150.0),
                "bar at {c}: {segs:?}"
            );
        }
        assert!(segs.len() <= 8, "too many segments: {segs:?}");
        assert!(segs.iter().all(|s| lean_deg(s).abs() < 3.0), "{segs:?}");
    }

    #[test]
    fn leaning_lines_keep_their_lean() {
        let run = 200.0 * 20f32.to_radians().tan();
        let bars: Vec<_> = [90.0, 170.0, 250.0]
            .iter()
            .map(|&x| ([x + run, 20.0], [x, 220.0]))
            .collect();
        let segs = vertical_segments(&picture(400, 240, &bars));
        assert!(segs.len() >= 3, "{segs:?}");
        for s in &segs {
            assert!((lean_deg(s) + 20.0).abs() < 3.0, "{s:?}");
        }
    }

    #[test]
    fn flat_and_tiny_pictures_give_nothing() {
        let flat = RgbImage::from_pixel(1920, 1080, Rgb([GREY; 3]));
        assert!(vertical_segments(&flat).is_empty());
        let tiny = picture(10, 10, &[([5.0, 0.0], [5.0, 10.0])]);
        assert!(vertical_segments(&tiny).is_empty());
    }

    #[test]
    fn large_picture_is_scaled_back_to_source_pixels() {
        let segs = vertical_segments(&picture(1920, 1080, &[([960.0, 100.0], [960.0, 980.0])]));
        assert!(segs.len() <= 2 && !segs.is_empty(), "{segs:?}");
        for s in &segs {
            assert!((s.a[0] - 960.0).abs() < 10.0, "{s:?}");
            assert!(s.b[1] - s.a[1] > 800.0, "{s:?}");
        }
    }
}
