//! Automatic macOS Big Sur / Tahoe Squircle & Optical-Size Icon Normalizer.
//! Transforms raw Windows Shell / UWP / Legacy Win32 icons into a cohesive, studio-grade
//! macOS Launchpad & Dock icon set automatically (100% offline, pure Rust):
//! 1. Strips Windows 10 Explorer's translucent gray thumbnail box around 32px/48px icons.
//! 2. Peels Windows 10's flat `#0078D7` accent-blue Metro plate around colored app tiles (e.g., Claude, Acer).
//! 3. Applies true continuous macOS superellipse squircle masks (`|x|^p + |y|^p <= 1`, `p = 4.8`)
//!    with subpixel anti-aliasing + delicate top-edge glass rim to all square/UWP/tile icons.
//! 4. Preserves crisp iconic silhouettes & circles (Chrome, Edge, Spotify, Antigravity, Blender, etc.)
//!    while harmonizing their optical diameter (`110x110` inside `128x128`) with squircle neighbors.
//! 5. Houses tiny, narrow, or jagged legacy Win32 utility icons inside color-harmonized deep Tahoe
//!    liquid-glass squircle plates so every icon in the grid looks uniform and modern.

use image::imageops::FilterType;
use image::{ImageBuffer, Rgba, RgbaImage};

pub const CANVAS: u32 = 128;
const SQUIRCLE_SIZE: u32 = 114;
const SILHOUETTE_SIZE: u32 = 110;
const PLATE_GLYPH_SIZE: u32 = 74;
const SUPERELLIPSE_P: f32 = 4.8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BBox {
    x0: u32,
    y0: u32,
    x1: u32, // inclusive
    y1: u32, // inclusive
}

impl BBox {
    fn w(self) -> u32 {
        self.x1 - self.x0 + 1
    }
    fn h(self) -> u32 {
        self.y1 - self.y0 + 1
    }
}

fn find_alpha_bbox(img: &RgbaImage, min_alpha: u8) -> Option<BBox> {
    let (w, h) = img.dimensions();
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0u32, 0u32);
    let mut found = false;
    for y in 0..h {
        for x in 0..w {
            if img.get_pixel(x, y)[3] >= min_alpha {
                found = true;
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    found.then_some(BBox { x0, y0, x1, y1 })
}

fn color_dist(a: [u8; 3], b: [u8; 3]) -> i32 {
    (a[0] as i32 - b[0] as i32).abs()
        + (a[1] as i32 - b[1] as i32).abs()
        + (a[2] as i32 - b[2] as i32).abs()
}

fn is_win10_metro_blue(rgb: [u8; 3]) -> bool {
    // Classic Windows 10 accent plates: #0078D7 (0,120,215), #0067C0, #0063B1, #0078D4, #1E64D8
    let (r, g, b) = (rgb[0] as i32, rgb[1] as i32, rgb[2] as i32);
    r <= 48 && (72..=152).contains(&g) && b >= 175 && (b - r) >= 145
}

/// Detects Windows Explorer's translucent thumbnail frame (`corner alpha ~ 10..70`) wrapping a small
/// centered legacy icon (`<= 68x68` opaque core inside `128x128` canvas).
fn strip_explorer_thumbnail_frame(img: &RgbaImage) -> Option<RgbaImage> {
    let (w, h) = img.dimensions();
    if w < 64 || h < 64 {
        return None;
    }
    let corners = [
        img.get_pixel(2, 2)[3],
        img.get_pixel(w - 3, 2)[3],
        img.get_pixel(2, h - 3)[3],
        img.get_pixel(w - 3, h - 3)[3],
    ];
    let frame_like_corners = corners.iter().filter(|&&a| (6..=75).contains(&a)).count() >= 3;
    if !frame_like_corners {
        return None;
    }
    let core = find_alpha_bbox(img, 140)?;
    if core.w() > (w * 60 / 100) || core.h() > (h * 60 / 100) {
        return None;
    }
    // Crop tightly around the real inner icon and zero-out the faint gray backdrop residual
    let pad = 2u32;
    let x0 = core.x0.saturating_sub(pad);
    let y0 = core.y0.saturating_sub(pad);
    let x1 = (core.x1 + pad).min(w - 1);
    let y1 = (core.y1 + pad).min(h - 1);
    let cw = x1 - x0 + 1;
    let ch = y1 - y0 + 1;
    let mut out = RgbaImage::new(cw, ch);
    for y in 0..ch {
        for x in 0..cw {
            let mut px = *img.get_pixel(x0 + x, y0 + y);
            if px[3] < 55 {
                px = Rgba([0, 0, 0, 0]);
            }
            out.put_pixel(x, y, px);
        }
    }
    Some(out)
}

/// Checks if the icon has a uniform opaque solid-color outer plate (common on UWP/MSIX/Metro tiles).
fn detect_flat_solid_plate(img: &RgbaImage) -> Option<[u8; 3]> {
    let (w, h) = img.dimensions();
    if w < 32 || h < 32 {
        return None;
    }
    let sample_pts = [
        (2, 2),
        (w - 3, 2),
        (2, h - 3),
        (w - 3, h - 3),
        (w / 2, 2),
        (w / 2, h - 3),
        (2, h / 2),
        (w - 3, h / 2),
    ];
    let mut ref_rgb: Option<[u8; 3]> = None;
    let mut matches = 0usize;
    for (x, y) in sample_pts {
        let p = img.get_pixel(x, y);
        if p[3] < 245 {
            return None;
        }
        let rgb = [p[0], p[1], p[2]];
        if let Some(base) = ref_rgb {
            if color_dist(base, rgb) <= 18 {
                matches += 1;
            }
        } else {
            ref_rgb = Some(rgb);
            matches += 1;
        }
    }
    if matches >= 7 {
        ref_rgb
    } else {
        None
    }
}

/// Finds the inner content bounding box that differs from a solid plate color.
fn find_non_plate_bbox(img: &RgbaImage, bg: [u8; 3]) -> Option<BBox> {
    let (w, h) = img.dimensions();
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0u32, 0u32);
    let mut found = false;
    for y in 2..(h - 2) {
        for x in 2..(w - 2) {
            let p = img.get_pixel(x, y);
            if p[3] > 20 && color_dist([p[0], p[1], p[2]], bg) > 26 {
                found = true;
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    found.then_some(BBox { x0, y0, x1, y1 })
}

/// Attempts to peel Windows 10's flat `#0078D7` blue Metro plate when it wraps a distinct colored
/// inner app tile (like Claude's terracotta-orange tile or Acer's green tile).
fn try_peel_win10_blue_plate(img: &RgbaImage, bg: [u8; 3]) -> Option<RgbaImage> {
    if !is_win10_metro_blue(bg) {
        return None;
    }
    let (w, h) = img.dimensions();
    let inner = find_non_plate_bbox(img, bg)?;
    // Must be clearly inset inside the outer blue plate (e.g. ~32..96px centered inside 128px)
    if inner.x0 < 8 || inner.y0 < 8 || inner.x1 > w - 9 || inner.y1 > h - 9 {
        return None;
    }
    if inner.w() < 24 || inner.h() < 24 {
        return None;
    }

    // Measure whether the inner bbox is itself a filled colored tile (not just a white wireframe glyph)
    let mut filled = 0u32;
    let mut colorful = 0u32;
    let total = inner.w() * inner.h();
    for y in inner.y0..=inner.y1 {
        for x in inner.x0..=inner.x1 {
            let p = img.get_pixel(x, y);
            let rgb = [p[0], p[1], p[2]];
            if color_dist(rgb, bg) > 28 {
                filled += 1;
                let maxc = rgb[0].max(rgb[1]).max(rgb[2]) as i32;
                let minc = rgb[0].min(rgb[1]).min(rgb[2]) as i32;
                if (maxc - minc) > 28 {
                    colorful += 1;
                }
            }
        }
    }

    // Case A: Inner colored tile (like Claude's orange squircle or Acer's green square inside blue plate!)
    if filled * 100 / total >= 68 && colorful * 100 / total >= 30 {
        // Trim 1px inward so no blue anti-aliased fringe remains on the edges
        let x0 = (inner.x0 + 1).min(inner.x1);
        let y0 = (inner.y0 + 1).min(inner.y1);
        let x1 = inner.x1.saturating_sub(1).max(x0);
        let y1 = inner.y1.saturating_sub(1).max(y0);
        let cw = x1 - x0 + 1;
        let ch = y1 - y0 + 1;
        let mut cropped = RgbaImage::new(cw, ch);
        for y in 0..ch {
            for x in 0..cw {
                cropped.put_pixel(x, y, *img.get_pixel(x0 + x, y0 + y));
            }
        }
        return Some(cropped);
    }

    None
}

/// Evaluates continuous macOS superellipse signed coverage (`0.0` outside .. `1.0` inside)
/// with 1.5px subpixel anti-aliasing.
fn superellipse_alpha(x: f32, y: f32, cx: f32, cy: f32, radius: f32) -> f32 {
    let nx = ((x - cx).abs() / radius).min(2.0);
    let ny = ((y - cy).abs() / radius).min(2.0);
    let d = (nx.powf(SUPERELLIPSE_P) + ny.powf(SUPERELLIPSE_P)).powf(1.0 / SUPERELLIPSE_P);
    let dist_px = (d - 1.0) * radius;
    (0.5 - dist_px / 1.5).clamp(0.0, 1.0)
}

/// Computes dominant vibrant accent color (or refined cool slate fallback) from an icon
/// so Tahoe squircle backdrops harmonize organically with each app's own brand palette.
fn dominant_brand_hue(img: &RgbaImage) -> (f32, f32, f32) {
    let (mut sr, mut sg, mut sb, mut sw) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for p in img.pixels() {
        if p[3] < 140 {
            continue;
        }
        let r = p[0] as f32 / 255.0;
        let g = p[1] as f32 / 255.0;
        let b = p[2] as f32 / 255.0;
        let maxc = r.max(g).max(b);
        let minc = r.min(g).min(b);
        let sat = if maxc > 0.01 { (maxc - minc) / maxc } else { 0.0 };
        // Ignore near-black and near-white neutral pixels when hunting accent hue
        if sat > 0.22 && maxc > 0.18 {
            let weight = (sat * sat) as f64 * (p[3] as f64 / 255.0);
            sr += r as f64 * weight;
            sg += g as f64 * weight;
            sb += b as f64 * weight;
            sw += weight;
        }
    }
    if sw > 4.0 {
        ((sr / sw) as f32, (sg / sw) as f32, (sb / sw) as f32)
    } else {
        (0.32, 0.42, 0.58) // refined Apple midnight-slate tint
    }
}

fn blend_pixel(dst: &mut Rgba<u8>, src: Rgba<u8>) {
    let sa = src[3] as f32 / 255.0;
    if sa <= 0.0 {
        return;
    }
    let da = dst[3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.0001 {
        *dst = Rgba([0, 0, 0, 0]);
        return;
    }
    let r = (src[0] as f32 * sa + dst[0] as f32 * da * (1.0 - sa)) / out_a;
    let g = (src[1] as f32 * sa + dst[1] as f32 * da * (1.0 - sa)) / out_a;
    let b = (src[2] as f32 * sa + dst[2] as f32 * da * (1.0 - sa)) / out_a;
    *dst = Rgba([
        r.round().clamp(0.0, 255.0) as u8,
        g.round().clamp(0.0, 255.0) as u8,
        b.round().clamp(0.0, 255.0) as u8,
        (out_a * 255.0).round().clamp(0.0, 255.0) as u8,
    ]);
}

/// Renders a full-bleed square/tile image cleanly into a `128x128` macOS squircle with
/// subtle vertical sheen and crisp top-edge liquid-glass specular rim.
fn render_as_squircle_tile(src: &RgbaImage, add_subtle_gradient: bool) -> RgbaImage {
    let resized = image::imageops::resize(src, SQUIRCLE_SIZE, SQUIRCLE_SIZE, FilterType::Lanczos3);
    let mut canvas: RgbaImage = ImageBuffer::new(CANVAS, CANVAS);
    let offset = (CANVAS - SQUIRCLE_SIZE) / 2;
    let cx = (CANVAS as f32 - 1.0) * 0.5;
    let cy = (CANVAS as f32 - 1.0) * 0.5;
    let radius = SQUIRCLE_SIZE as f32 * 0.5;

    for sy in 0..SQUIRCLE_SIZE {
        for sx in 0..SQUIRCLE_SIZE {
            let x = (offset + sx) as f32;
            let y = (offset + sy) as f32;
            let mask_a = superellipse_alpha(x, y, cx, cy, radius);
            if mask_a <= 0.001 {
                continue;
            }
            let p = *resized.get_pixel(sx, sy);
            let mut r = p[0] as f32;
            let mut g = p[1] as f32;
            let mut b = p[2] as f32;

            // Optional soft macOS vertical lighting gradient for flat solid Metro tiles
            let v_t = sy as f32 / (SQUIRCLE_SIZE as f32 - 1.0);
            if add_subtle_gradient {
                let lift = (0.5 - v_t) * 28.0;
                r = (r + lift).clamp(0.0, 255.0);
                g = (g + lift).clamp(0.0, 255.0);
                b = (b + lift).clamp(0.0, 255.0);
            }

            // Delicate continuous inner rim + top glass highlight (macOS Tahoe aesthetic)
            let nx = (x - cx).abs() / radius;
            let ny = (y - cy).abs() / radius;
            let d = (nx.powf(SUPERELLIPSE_P) + ny.powf(SUPERELLIPSE_P)).powf(1.0 / SUPERELLIPSE_P);
            let inner_px = (1.0 - d) * radius;
            if inner_px >= 0.0 && inner_px <= 1.8 {
                let edge_w = 1.0 - (inner_px / 1.8);
                let top_boost = (1.0 - v_t).powf(1.8) * 0.22 + 0.08;
                let spec = edge_w * top_boost;
                r = r + (255.0 - r) * spec;
                g = g + (255.0 - g) * spec;
                b = b + (255.0 - b) * spec;
            }

            let out_a = ((p[3] as f32 / 255.0) * mask_a * 255.0).round().clamp(0.0, 255.0) as u8;
            canvas.put_pixel(
                offset + sx,
                offset + sy,
                Rgba([
                    r.round().clamp(0.0, 255.0) as u8,
                    g.round().clamp(0.0, 255.0) as u8,
                    b.round().clamp(0.0, 255.0) as u8,
                    out_a,
                ]),
            );
        }
    }
    canvas
}

/// Renders a clean freeform / circular silhouette icon optically centered at `110x110` inside `128x128`.
fn render_as_optical_silhouette(src: &RgbaImage, bbox: BBox) -> RgbaImage {
    let cw = bbox.w();
    let ch = bbox.h();
    let mut cropped = RgbaImage::new(cw, ch);
    for y in 0..ch {
        for x in 0..cw {
            cropped.put_pixel(x, y, *src.get_pixel(bbox.x0 + x, bbox.y0 + y));
        }
    }

    let scale = (SILHOUETTE_SIZE as f32 / cw.max(ch) as f32).min(2.2);
    let tw = ((cw as f32 * scale).round() as u32).clamp(1, SILHOUETTE_SIZE);
    let th = ((ch as f32 * scale).round() as u32).clamp(1, SILHOUETTE_SIZE);
    let resized = image::imageops::resize(&cropped, tw, th, FilterType::Lanczos3);

    let mut canvas: RgbaImage = ImageBuffer::new(CANVAS, CANVAS);
    let ox = (CANVAS - tw) / 2;
    let oy = (CANVAS - th) / 2;
    for y in 0..th {
        for x in 0..tw {
            canvas.put_pixel(ox + x, oy + y, *resized.get_pixel(x, y));
        }
    }
    canvas
}

/// Renders a small, narrow, or legacy Win32 utility icon centered inside a bespoke color-harmonized
/// deep Tahoe liquid-glass squircle tile (matching dark squircles like FxSound / PureRef / DaVinci).
fn render_on_tahoe_plate(src: &RgbaImage, bbox: BBox) -> RgbaImage {
    let cw = bbox.w();
    let ch = bbox.h();
    let mut cropped = RgbaImage::new(cw, ch);
    for y in 0..ch {
        for x in 0..cw {
            cropped.put_pixel(x, y, *src.get_pixel(bbox.x0 + x, bbox.y0 + y));
        }
    }

    let (hr, hg, hb) = dominant_brand_hue(&cropped);
    // Deep velvety tinted dark-glass plate (top lighter tinted charcoal, bottom deep midnight)
    let top_r = (26.0 + hr * 44.0).clamp(18.0, 86.0);
    let top_g = (30.0 + hg * 44.0).clamp(20.0, 88.0);
    let top_b = (38.0 + hb * 50.0).clamp(26.0, 102.0);
    let bot_r = (11.0 + hr * 16.0).clamp(8.0, 36.0);
    let bot_g = (13.0 + hg * 16.0).clamp(10.0, 38.0);
    let bot_b = (18.0 + hb * 20.0).clamp(14.0, 46.0);

    let mut canvas: RgbaImage = ImageBuffer::new(CANVAS, CANVAS);
    let offset = (CANVAS - SQUIRCLE_SIZE) / 2;
    let cx = (CANVAS as f32 - 1.0) * 0.5;
    let cy = (CANVAS as f32 - 1.0) * 0.5;
    let radius = SQUIRCLE_SIZE as f32 * 0.5;

    for sy in 0..SQUIRCLE_SIZE {
        for sx in 0..SQUIRCLE_SIZE {
            let x = (offset + sx) as f32;
            let y = (offset + sy) as f32;
            let mask_a = superellipse_alpha(x, y, cx, cy, radius);
            if mask_a <= 0.001 {
                continue;
            }
            let t = (sy as f32 * 0.72 + sx as f32 * 0.28) / (SQUIRCLE_SIZE as f32 - 1.0);
            let mut r = top_r + (bot_r - top_r) * t;
            let mut g = top_g + (bot_g - top_g) * t;
            let mut b = top_b + (bot_b - top_b) * t;

            // Subtle luminous radial lift behind the center glyph
            let dx = (x - cx) / radius;
            let dy = (y - cy) / radius;
            let radial = (1.0 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
            let glow = radial * radial * 18.0;
            r = (r + glow * (0.5 + hr * 0.5)).min(255.0);
            g = (g + glow * (0.5 + hg * 0.5)).min(255.0);
            b = (b + glow * (0.5 + hb * 0.5)).min(255.0);

            // Crisp macOS Tahoe inner hairline border + top specular highlight
            let nx = (x - cx).abs() / radius;
            let ny = (y - cy).abs() / radius;
            let d = (nx.powf(SUPERELLIPSE_P) + ny.powf(SUPERELLIPSE_P)).powf(1.0 / SUPERELLIPSE_P);
            let inner_px = (1.0 - d) * radius;
            if inner_px >= 0.0 && inner_px <= 1.8 {
                let edge_w = 1.0 - (inner_px / 1.8);
                let v_t = sy as f32 / (SQUIRCLE_SIZE as f32 - 1.0);
                let rim = edge_w * ((1.0 - v_t).powf(1.6) * 0.24 + 0.11);
                r = r + (255.0 - r) * rim;
                g = g + (255.0 - g) * rim;
                b = b + (255.0 - b) * rim;
            }

            canvas.put_pixel(
                offset + sx,
                offset + sy,
                Rgba([
                    r.round().clamp(0.0, 255.0) as u8,
                    g.round().clamp(0.0, 255.0) as u8,
                    b.round().clamp(0.0, 255.0) as u8,
                    (mask_a * 255.0).round().clamp(0.0, 255.0) as u8,
                ]),
            );
        }
    }

    // Upscale / fit the core glyph cleanly at ~74x74 centered inside the 114x114 Tahoe plate
    let scale = (PLATE_GLYPH_SIZE as f32 / cw.max(ch) as f32).min(2.6);
    let tw = ((cw as f32 * scale).round() as u32).clamp(1, PLATE_GLYPH_SIZE);
    let th = ((ch as f32 * scale).round() as u32).clamp(1, PLATE_GLYPH_SIZE);
    let glyph = image::imageops::resize(&cropped, tw, th, FilterType::Lanczos3);
    let gx = (CANVAS - tw) / 2;
    let gy = (CANVAS - th) / 2;

    // Soft contact drop shadow directly beneath the glyph for crisp depth
    for y in 0..th {
        for x in 0..tw {
            let ga = glyph.get_pixel(x, y)[3];
            if ga > 20 {
                let sx = gx + x;
                let sy = (gy + y + 3).min(CANVAS - 1);
                let sa = ((ga as f32 * 0.34).round() as u8).min(100);
                blend_pixel(canvas.get_pixel_mut(sx, sy), Rgba([0, 0, 0, sa]));
            }
        }
    }
    for y in 0..th {
        for x in 0..tw {
            let p = *glyph.get_pixel(x, y);
            if p[3] > 0 {
                blend_pixel(canvas.get_pixel_mut(gx + x, gy + y), p);
            }
        }
    }

    canvas
}

/// Main automatic icon normalizer entry point. Takes any raw extracted RGBA icon image and returns
/// a uniform `128x128` studio-grade macOS Tahoe icon.
pub fn normalize_icon_image(raw: RgbaImage) -> RgbaImage {
    let (rw, rh) = raw.dimensions();
    if rw == 0 || rh == 0 {
        return raw;
    }

    // Step 1: Strip Windows Explorer's translucent gray box around 32px/48px icons (e.g. Cloudflare, IP Scanner)
    if let Some(stripped) = strip_explorer_thumbnail_frame(&raw) {
        if let Some(bbox) = find_alpha_bbox(&stripped, 20) {
            return render_on_tahoe_plate(&stripped, bbox);
        }
    }

    // Step 2: Detect flat solid UWP / Metro plate (e.g. Claude, Acer, ChatGPT, Settings, AMD, Game Bar)
    if let Some(bg) = detect_flat_solid_plate(&raw) {
        // Peel Windows 10 accent-blue plate around distinct colored inner tiles (e.g., Claude orange tile!)
        if let Some(peeled_tile) = try_peel_win10_blue_plate(&raw, bg) {
            return render_as_squircle_tile(&peeled_tile, false);
        }

        // If inner glyph on a solid UWP/Metro plate is tiny (e.g., Windows Security shield ~14px
        // on #0078D7 or Photos tiny picture glyph on dark navy), zoom smoothly so it reads boldly.
        let is_win10_blue = is_win10_metro_blue(bg);
        let zoom_cap_pct = if is_win10_blue { 62 } else { 42 };
        if let Some(inner) = find_non_plate_bbox(&raw, bg) {
            let max_dim = inner.w().max(inner.h());
            if max_dim >= 8 && max_dim <= (rw.max(rh) * zoom_cap_pct / 100) {
                let pad = (max_dim as f32 * 0.42).round().max(4.0) as u32;
                let side = (max_dim + pad * 2).min(rw.min(rh)).max(16);
                let cx = (inner.x0 + inner.x1) as i32 / 2;
                let cy = (inner.y0 + inner.y1) as i32 / 2;
                let half = (side / 2) as i32;
                let mut zoomed = RgbaImage::from_pixel(side, side, Rgba([bg[0], bg[1], bg[2], 255]));
                for y in 0..side {
                    for x in 0..side {
                        let sx = cx - half + x as i32;
                        let sy = cy - half + y as i32;
                        if sx >= 0 && sy >= 0 && (sx as u32) < rw && (sy as u32) < rh {
                            zoomed.put_pixel(x, y, *raw.get_pixel(sx as u32, sy as u32));
                        }
                    }
                }
                return render_as_squircle_tile(&zoomed, is_win10_blue);
            }
        }
        return render_as_squircle_tile(&raw, is_win10_blue);
    }

    // Step 3: Analyze content bounding box & shape archetype for transparent-background icons
    let Some(bbox) = find_alpha_bbox(&raw, 18) else {
        return raw;
    };
    let bw = bbox.w();
    let bh = bbox.h();
    let area = (bw * bh).max(1);
    let aspect = bw as f32 / bh as f32;

    let mut opaque_count = 0u32;
    for y in bbox.y0..=bbox.y1 {
        for x in bbox.x0..=bbox.x1 {
            if raw.get_pixel(x, y)[3] >= 180 {
                opaque_count += 1;
            }
        }
    }
    let fill_ratio = opaque_count as f32 / area as f32;

    // Sample the 4 corners of the tight bounding box (inward 10% to check rounded-square tiles vs circles)
    let inset_x = (bw / 10).max(1);
    let inset_y = (bh / 10).max(1);
    let tile_corners_filled = [
        (bbox.x0 + inset_x, bbox.y0 + inset_y),
        (bbox.x1.saturating_sub(inset_x), bbox.y0 + inset_y),
        (bbox.x0 + inset_x, bbox.y1.saturating_sub(inset_y)),
        (bbox.x1.saturating_sub(inset_x), bbox.y1.saturating_sub(inset_y)),
    ]
    .iter()
    .filter(|&&(x, y)| raw.get_pixel(x, y)[3] >= 180)
    .count();

    // Archetype A: Already a square/rounded-square full tile (iCloud, Calendar, Contacts, Discord, Zalo, Arduino, CPU-Z)
    if (0.84..=1.18).contains(&aspect) && bw >= 52 && bh >= 52 && fill_ratio >= 0.72 && tile_corners_filled >= 3 {
        let mut cropped = RgbaImage::new(bw, bh);
        for y in 0..bh {
            for x in 0..bw {
                cropped.put_pixel(x, y, *raw.get_pixel(bbox.x0 + x, bbox.y0 + y));
            }
        }
        return render_as_squircle_tile(&cropped, false);
    }

    // Archetype C: Small/low-res OR awkward rectangular/tall legacy Win32 utility icons
    // (Calculator, Bonjour, Event Viewer, Command Prompt, Control Panel, Character Map, Disk Cleanup, etc.)
    let too_small = bw.max(bh) < 58;
    let awkward_ratio = !(0.76..=1.30).contains(&aspect);
    if too_small || awkward_ratio {
        return render_on_tahoe_plate(&raw, bbox);
    }

    // Archetype B: Crisp balanced iconic silhouette or circular logo
    // (Chrome, Edge, Spotify, Telegram, VS Code, Antigravity, Blender, VLC, Android Studio, Steam, Office, Git)
    render_as_optical_silhouette(&raw, bbox)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peels_win10_blue_plate_around_colored_tile_like_claude() {
        let mut raw = RgbaImage::from_pixel(128, 128, Rgba([0, 120, 215, 255]));
        // Draw Claude-like terracotta-orange inner square (32..96)
        for y in 32..96 {
            for x in 32..96 {
                raw.put_pixel(x, y, Rgba([217, 119, 87, 255]));
            }
        }
        let out = normalize_icon_image(raw);
        assert_eq!(out.dimensions(), (128, 128));
        // Outer corner must be transparent (squircle mask!)
        assert_eq!(out.get_pixel(2, 2)[3], 0);
        // Center & inner area near edge of squircle must be Claude orange, NOT Windows blue!
        let inner = out.get_pixel(24, 64);
        assert!(inner[0] > 180 && inner[2] < 120, "expected orange squircle, got {:?}", inner);
    }

    #[test]
    fn strips_explorer_gray_frame_and_houses_in_tahoe_plate() {
        // Simulate Explorer's 128x128 alpha=21 box around a 48x21 orange Cloudflare glyph
        let mut raw = RgbaImage::from_pixel(128, 128, Rgba([255, 255, 255, 21]));
        for y in 53..74 {
            for x in 40..88 {
                raw.put_pixel(x, y, Rgba([243, 128, 32, 255]));
            }
        }
        let out = normalize_icon_image(raw);
        // Outer corner must be cleanly transparent (Explorer box gone!)
        assert_eq!(out.get_pixel(1, 1)[3], 0);
        // Squircle plate background must be opaque dark-tinted Tahoe glass (not alpha=21!)
        let plate_px = out.get_pixel(24, 24);
        assert_eq!(plate_px[3], 255);
        assert!(plate_px[0] < 120 && plate_px[1] < 120);
        // Center must still hold the upscaled vibrant orange cloud
        let mid = out.get_pixel(64, 64);
        assert!(mid[0] > 200 && mid[1] > 90 && mid[2] < 80);
    }

    #[test]
    fn preserves_circular_silhouette_without_forcing_square_box() {
        let mut raw = RgbaImage::from_pixel(128, 128, Rgba([0, 0, 0, 0]));
        // Draw crisp 96px diameter green circle (like Spotify / Chrome)
        for y in 0..128i32 {
            for x in 0..128i32 {
                let dx = x - 64;
                let dy = y - 64;
                if dx * dx + dy * dy <= 48 * 48 {
                    raw.put_pixel(x as u32, y as u32, Rgba([30, 215, 96, 255]));
                }
            }
        }
        let out = normalize_icon_image(raw);
        // Diagonal corner of squircle (16, 16) should remain transparent for a true circular silhouette
        assert_eq!(out.get_pixel(16, 16)[3], 0);
        assert_eq!(out.get_pixel(64, 64)[3], 255);
    }

    #[test]
    fn zooms_tiny_centered_glyph_on_solid_plate_like_windows_security_and_photos() {
        // Simulate Windows Security / Photos: tiny 16x16 white glyph centered on solid navy plate
        let mut raw = RgbaImage::from_pixel(128, 128, Rgba([22, 62, 128, 255]));
        for y in 56..72 {
            for x in 56..72 {
                raw.put_pixel(x, y, Rgba([255, 255, 255, 255]));
            }
        }
        let out = normalize_icon_image(raw);
        // After zooming, white glyph must span well beyond its original 16x16 footprint (e.g. at x=46, y=64)
        let expanded = out.get_pixel(46, 64);
        assert!(expanded[0] > 180 && expanded[1] > 180 && expanded[2] > 180, "expected upscaled white glyph at (46,64), got {:?}", expanded);
        // Outer corner must still be masked into a clean macOS squircle
        assert_eq!(out.get_pixel(2, 2)[3], 0);
    }
}
