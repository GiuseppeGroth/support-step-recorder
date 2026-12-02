//! Baking a non-destructive [`crate::model::ImageEdit`] (crop + arrows) onto
//! its original image into flattened pixels.
//!
//! This runs once, when the edit is confirmed in the editor — never at
//! export time. The result is stored exactly like any other screenshot, so
//! export needs no special case for an edited step (see `editor.rs`'s
//! `apply_image_edit`).
//!
//! Annotations are always drawn on the *full, original* image first, and
//! the crop — if any — is applied last. That way an annotation's relative
//! coordinates stay correct whatever order crop and annotations were added
//! in, and anything drawn outside the kept area is simply cropped away with
//! it (as expected: cropping something out should take its arrow with it).

use image::{Rgba, RgbaImage};

use crate::assets::ImageKind;
use crate::model::{Annotation, CropRect, ImageEdit};

/// Baking always produces a PNG (lossless: a screenshot should not lose
/// quality every time its crop or arrows are tweaked).
pub const RENDERED_KIND: ImageKind = ImageKind::Png;

/// Why an edit could not be baked.
#[derive(Debug)]
pub enum RenderError {
    /// The original image bytes do not decode.
    Decode(String),
    /// The crop rectangle covers no pixels.
    EmptyCrop,
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RenderError::Decode(e) => write!(f, "cannot decode the original image: {e}"),
            RenderError::EmptyCrop => write!(f, "the crop rectangle is empty"),
        }
    }
}

impl std::error::Error for RenderError {}

/// Decode `original`, draw `edit`'s annotations then apply its crop, and
/// re-encode as PNG.
pub fn render_edit(original: &[u8], edit: &ImageEdit) -> Result<Vec<u8>, RenderError> {
    let mut img = image::load_from_memory(original)
        .map_err(|e| RenderError::Decode(e.to_string()))?
        .to_rgba8();

    for a in &edit.annotations {
        match a {
            Annotation::Arrow { from, to, color } => draw_arrow(&mut img, *from, *to, *color),
            Annotation::Rect { from, to, color } => draw_rect(&mut img, *from, *to, *color),
            Annotation::Freehand { points, color } => draw_freehand(&mut img, points, *color),
            Annotation::Pixelate { from, to } => draw_pixelate(&mut img, *from, *to),
            Annotation::Text { at, text, color } => draw_text(&mut img, *at, text, *color),
        }
    }

    let img = match edit.crop {
        Some(c) => crop(&img, c)?,
        None => img,
    };

    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| RenderError::Decode(e.to_string()))?;
    Ok(out.into_inner())
}

fn crop(img: &RgbaImage, c: CropRect) -> Result<RgbaImage, RenderError> {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let x = (c.x.clamp(0.0, 1.0) * w).round() as u32;
    let y = (c.y.clamp(0.0, 1.0) * h).round() as u32;
    let cw = ((c.w.clamp(0.0, 1.0) * w).round() as u32).min(img.width().saturating_sub(x));
    let ch = ((c.h.clamp(0.0, 1.0) * h).round() as u32).min(img.height().saturating_sub(y));
    if cw == 0 || ch == 0 {
        return Err(RenderError::EmptyCrop);
    }
    Ok(image::imageops::crop_imm(img, x, y, cw, ch).to_image())
}

/// A filled arrow from `from` to `to` (coordinates relative to the image,
/// 0.0–1.0): a thick shaft and a triangular head, scaled to the arrow's own
/// length so it looks the same on a small and on a 4K capture.
fn draw_arrow(img: &mut RgbaImage, from: (f32, f32), to: (f32, f32), color: [u8; 3]) {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let p0 = (from.0 * w, from.1 * h);
    let p1 = (to.0 * w, to.1 * h);
    let len = ((p1.0 - p0.0).powi(2) + (p1.1 - p0.1).powi(2)).sqrt();
    if len < 1.0 {
        return;
    }
    let stroke = (len * 0.012).clamp(2.5, 14.0);
    let head_len = (len * 0.18).clamp(10.0, 60.0);
    let head_w = head_len * 0.8;
    let dir = ((p1.0 - p0.0) / len, (p1.1 - p0.1) / len);
    let normal = (-dir.1, dir.0);
    let shaft_end = (p1.0 - dir.0 * head_len * 0.6, p1.1 - dir.1 * head_len * 0.6);

    fill_segment(img, p0, shaft_end, stroke, color);
    let base = (p1.0 - dir.0 * head_len, p1.1 - dir.1 * head_len);
    fill_triangle(
        img,
        p1,
        (base.0 + normal.0 * head_w / 2.0, base.1 + normal.1 * head_w / 2.0),
        (base.0 - normal.0 * head_w / 2.0, base.1 - normal.1 * head_w / 2.0),
        color,
    );
}

/// An outlined rectangle (no fill), e.g. to frame a button.
fn draw_rect(img: &mut RgbaImage, from: (f32, f32), to: (f32, f32), color: [u8; 3]) {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let (x0, y0) = (from.0 * w, from.1 * h);
    let (x1, y1) = (to.0 * w, to.1 * h);
    let diag = (((x1 - x0).powi(2) + (y1 - y0).powi(2)).sqrt()).max(1.0);
    let stroke = (diag * 0.01).clamp(2.5, 10.0);
    fill_segment(img, (x0, y0), (x1, y0), stroke, color);
    fill_segment(img, (x1, y0), (x1, y1), stroke, color);
    fill_segment(img, (x1, y1), (x0, y1), stroke, color);
    fill_segment(img, (x0, y1), (x0, y0), stroke, color);
}

/// A free-hand stroke through a sequence of points (relative, 0.0–1.0).
fn draw_freehand(img: &mut RgbaImage, points: &[(f32, f32)], color: [u8; 3]) {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let stroke = ((w.max(h)) * 0.01).clamp(3.0, 14.0);
    let px: Vec<(f32, f32)> = points.iter().map(|p| (p.0 * w, p.1 * h)).collect();
    for pair in px.windows(2) {
        fill_segment(img, pair[0], pair[1], stroke, color);
    }
}

/// A mosaic over a rectangular region, to make it unrecognizable (e.g. a
/// name or email visible in the capture): each block is replaced by its own
/// average color.
fn draw_pixelate(img: &mut RgbaImage, from: (f32, f32), to: (f32, f32)) {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let x0 = (from.0.min(to.0).clamp(0.0, 1.0) * w).round() as u32;
    let y0 = (from.1.min(to.1).clamp(0.0, 1.0) * h).round() as u32;
    let x1 = (from.0.max(to.0).clamp(0.0, 1.0) * w).round() as u32;
    let y1 = (from.1.max(to.1).clamp(0.0, 1.0) * h).round() as u32;
    pixelate_pixels(img, x0, y0, x1, y1);
}

/// Floute `[x0, x1) x [y0, y1)` (coordonnées pixel, dans `img`) par blocs
/// moyennés — assez grossier pour qu'un texte dessous ne soit pas lisible.
/// Partagé par l'annotation « Verpixeln » (coordonnées normalisées, voir
/// [`draw_pixelate`]) et par le floutage automatique des champs de mot de
/// passe détectés par accessibilité (coordonnées écran, voir `crate::capture`).
pub(crate) fn pixelate_pixels(img: &mut RgbaImage, x0: u32, y0: u32, x1: u32, y1: u32) {
    let (x1, y1) = (x1.min(img.width()), y1.min(img.height()));
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let block = (((x1 - x0).max(y1 - y0)) / 24).clamp(6, 40);
    let mut by = y0;
    while by < y1 {
        let bh = block.min(y1 - by);
        let mut bx = x0;
        while bx < x1 {
            let bw = block.min(x1 - bx);
            let mut sum = [0u64; 3];
            let mut n = 0u64;
            for y in by..by + bh {
                for x in bx..bx + bw {
                    let p = img.get_pixel(x, y);
                    sum[0] += p[0] as u64;
                    sum[1] += p[1] as u64;
                    sum[2] += p[2] as u64;
                    n += 1;
                }
            }
            if n > 0 {
                let avg = [
                    (sum[0] / n) as u8,
                    (sum[1] / n) as u8,
                    (sum[2] / n) as u8,
                    255,
                ];
                for y in by..by + bh {
                    for x in bx..bx + bw {
                        *img.get_pixel_mut(x, y) = Rgba(avg);
                    }
                }
            }
            bx += bw;
        }
        by += bh;
    }
}

/// A short text label, set in a bundled monospace font (no system font
/// dependency), on a filled backdrop so it reads over any background.
fn draw_text(img: &mut RgbaImage, at: (f32, f32), text: &str, color: [u8; 3]) {
    use ab_glyph::{Font, FontRef, PxScale, ScaleFont};

    let Ok(font) = FontRef::try_from_slice(epaint_default_fonts::HACK_REGULAR) else {
        return;
    };
    let (w, h) = (img.width() as f32, img.height() as f32);
    let size = (w.max(h) * 0.028).clamp(14.0, 64.0);
    let scale = PxScale::from(size);
    let scaled = font.as_scaled(scale);
    let origin = (at.0 * w, at.1 * h);
    let pad = size * 0.3;

    let width: f32 = text.chars().map(|c| scaled.h_advance(font.glyph_id(c))).sum();
    let height = scaled.height();
    let (bx0, by0) = (origin.0 - pad, origin.1 - pad);
    let (bx1, by1) = (origin.0 + width + pad, origin.1 + height + pad);
    for y in (by0.floor().max(0.0) as i32)..(by1.ceil().min(h) as i32) {
        for x in (bx0.floor().max(0.0) as i32)..(bx1.ceil().min(w) as i32) {
            blend(img, x, y, [255, 255, 255], 0.88);
        }
    }

    let baseline = origin.1 + scaled.ascent();
    let mut caret = origin.0;
    for c in text.chars() {
        let id = font.glyph_id(c);
        let glyph = id.with_scale_and_position(scale, ab_glyph::point(caret, baseline));
        if let Some(outlined) = scaled.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, coverage| {
                let px = bounds.min.x as i32 + gx as i32;
                let py = bounds.min.y as i32 + gy as i32;
                blend(img, px, py, color, coverage);
            });
        }
        caret += scaled.h_advance(id);
    }
}

/// Every pixel within `width / 2` of segment `a`-`b`, antialiased on its
/// outermost pixel of coverage.
fn fill_segment(img: &mut RgbaImage, a: (f32, f32), b: (f32, f32), width: f32, color: [u8; 3]) {
    let half = width / 2.0;
    let (x0, x1, y0, y1) = bbox(img, [a, b], half);
    let ab = (b.0 - a.0, b.1 - a.1);
    let ab_len2 = (ab.0 * ab.0 + ab.1 * ab.1).max(1e-6);
    for y in y0..y1 {
        for x in x0..x1 {
            let p = (x as f32 + 0.5, y as f32 + 0.5);
            let ap = (p.0 - a.0, p.1 - a.1);
            let t = ((ap.0 * ab.0 + ap.1 * ab.1) / ab_len2).clamp(0.0, 1.0);
            let closest = (a.0 + ab.0 * t, a.1 + ab.1 * t);
            let dist = ((p.0 - closest.0).powi(2) + (p.1 - closest.1).powi(2)).sqrt();
            let coverage = (1.0 - (dist - (half - 1.0)).clamp(0.0, 1.0)).clamp(0.0, 1.0);
            if coverage > 0.0 {
                blend(img, x, y, color, coverage);
            }
        }
    }
}

/// A filled triangle, antialiasing only its outer silhouette would need a
/// supersample — for a screenshot annotation a hard edge is unnoticeable and
/// much simpler, so this one is not antialiased.
fn fill_triangle(img: &mut RgbaImage, a: (f32, f32), b: (f32, f32), c: (f32, f32), color: [u8; 3]) {
    let (x0, x1, y0, y1) = bbox(img, [a, b, c], 0.0);
    for y in y0..y1 {
        for x in x0..x1 {
            let p = (x as f32 + 0.5, y as f32 + 0.5);
            if inside_triangle(p, a, b, c) {
                blend(img, x, y, color, 1.0);
            }
        }
    }
}

/// Integer pixel bounds of `points`' bounding box, expanded by `margin` and
/// clamped to the image.
fn bbox<const N: usize>(img: &RgbaImage, points: [(f32, f32); N], margin: f32) -> (i32, i32, i32, i32) {
    let (iw, ih) = (img.width() as i32, img.height() as i32);
    let min_x = points.iter().fold(f32::MAX, |m, p| m.min(p.0)) - margin - 1.0;
    let max_x = points.iter().fold(f32::MIN, |m, p| m.max(p.0)) + margin + 1.0;
    let min_y = points.iter().fold(f32::MAX, |m, p| m.min(p.1)) - margin - 1.0;
    let max_y = points.iter().fold(f32::MIN, |m, p| m.max(p.1)) + margin + 1.0;
    (
        (min_x.floor() as i32).max(0),
        (max_x.ceil() as i32).min(iw),
        (min_y.floor() as i32).max(0),
        (max_y.ceil() as i32).min(ih),
    )
}

fn inside_triangle(p: (f32, f32), a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
    let sign = |p1: (f32, f32), p2: (f32, f32), p3: (f32, f32)| {
        (p1.0 - p3.0) * (p2.1 - p3.1) - (p2.0 - p3.0) * (p1.1 - p3.1)
    };
    let d1 = sign(p, a, b);
    let d2 = sign(p, b, c);
    let d3 = sign(p, c, a);
    let has_neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_neg && has_pos)
}

fn blend(img: &mut RgbaImage, x: i32, y: i32, color: [u8; 3], alpha: f32) {
    if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 {
        return;
    }
    let a = alpha.clamp(0.0, 1.0);
    let px = img.get_pixel_mut(x as u32, y as u32);
    let mixed = [
        (color[0] as f32 * a + px[0] as f32 * (1.0 - a)).round() as u8,
        (color[1] as f32 * a + px[1] as f32 * (1.0 - a)).round() as u8,
        (color[2] as f32 * a + px[2] as f32 * (1.0 - a)).round() as u8,
        (255.0 * a + px[3] as f32 * (1.0 - a)).round() as u8,
    ];
    *px = Rgba(mixed);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid_png(w: u32, h: u32) -> Vec<u8> {
        let img = RgbaImage::from_pixel(w, h, Rgba([10, 20, 30, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn crop_resizes_the_image() {
        let edit = ImageEdit {
            source: "assets/x.png".into(),
            crop: Some(CropRect {
                x: 0.25,
                y: 0.25,
                w: 0.5,
                h: 0.5,
            }),
            annotations: Vec::new(),
        };
        let out = render_edit(&solid_png(100, 100), &edit).unwrap();
        let decoded = image::load_from_memory(&out).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (50, 50));
    }

    #[test]
    fn an_empty_crop_is_refused() {
        let edit = ImageEdit {
            source: "assets/x.png".into(),
            crop: Some(CropRect {
                x: 1.0,
                y: 1.0,
                w: 0.5,
                h: 0.5,
            }),
            annotations: Vec::new(),
        };
        assert!(matches!(
            render_edit(&solid_png(20, 20), &edit),
            Err(RenderError::EmptyCrop)
        ));
    }

    #[test]
    fn an_arrow_changes_pixels_along_its_line() {
        let edit = ImageEdit {
            source: "assets/x.png".into(),
            crop: None,
            annotations: vec![Annotation::Arrow {
                from: (0.1, 0.5),
                to: (0.9, 0.5),
                color: [255, 0, 0],
            }],
        };
        let out = render_edit(&solid_png(100, 100), &edit).unwrap();
        let decoded = image::load_from_memory(&out).unwrap().to_rgba8();
        // Somewhere along the shaft, the pixel must have turned red.
        let mid = decoded.get_pixel(50, 50);
        assert!(mid[0] > mid[2], "expected a reddish pixel, got {mid:?}");
    }

    #[test]
    fn a_rect_outlines_its_border_only() {
        let edit = ImageEdit {
            source: "assets/x.png".into(),
            crop: None,
            annotations: vec![Annotation::Rect {
                from: (0.1, 0.1),
                to: (0.9, 0.9),
                color: [255, 0, 0],
            }],
        };
        let out = render_edit(&solid_png(100, 100), &edit).unwrap();
        let decoded = image::load_from_memory(&out).unwrap().to_rgba8();
        let border = decoded.get_pixel(50, 10);
        assert!(border[0] > border[2], "expected a reddish border, got {border:?}");
        let inside = decoded.get_pixel(50, 50);
        assert_eq!(inside, &Rgba([10, 20, 30, 255]), "the rectangle's inside must stay untouched");
    }

    #[test]
    fn freehand_changes_pixels_along_its_path() {
        let edit = ImageEdit {
            source: "assets/x.png".into(),
            crop: None,
            annotations: vec![Annotation::Freehand {
                points: vec![(0.1, 0.1), (0.5, 0.5), (0.9, 0.1)],
                color: [255, 0, 0],
            }],
        };
        let out = render_edit(&solid_png(100, 100), &edit).unwrap();
        let decoded = image::load_from_memory(&out).unwrap().to_rgba8();
        let mid = decoded.get_pixel(50, 50);
        assert!(mid[0] > mid[2], "expected a reddish pixel, got {mid:?}");
    }

    #[test]
    fn pixelate_flattens_a_region_into_uniform_blocks() {
        // A checkerboard so an untouched region could not end up uniform by
        // chance.
        let mut img = RgbaImage::new(40, 40);
        for y in 0..40 {
            for x in 0..40 {
                let v = if (x / 4 + y / 4) % 2 == 0 { 250 } else { 5 };
                img.put_pixel(x, y, Rgba([v, v, v, 255]));
            }
        }
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        let edit = ImageEdit {
            source: "assets/x.png".into(),
            crop: None,
            annotations: vec![Annotation::Pixelate {
                from: (0.1, 0.1),
                to: (0.9, 0.9),
            }],
        };
        let out = render_edit(&out.into_inner(), &edit).unwrap();
        let decoded = image::load_from_memory(&out).unwrap().to_rgba8();
        // Every pixel in a block is now the same: sample two neighbours.
        let a = decoded.get_pixel(20, 20);
        let b = decoded.get_pixel(21, 20);
        assert_eq!(a, b, "pixelated block should be uniform, got {a:?} vs {b:?}");
    }

    #[test]
    fn text_draws_a_legible_label() {
        let edit = ImageEdit {
            source: "assets/x.png".into(),
            crop: None,
            annotations: vec![Annotation::Text {
                at: (0.1, 0.1),
                text: "Hi".into(),
                color: [255, 0, 0],
            }],
        };
        let out = render_edit(&solid_png(200, 200), &edit).unwrap();
        let decoded = image::load_from_memory(&out).unwrap().to_rgba8();
        // The backdrop is painted white right at the label's origin.
        let backdrop = decoded.get_pixel(20, 20);
        assert!(backdrop[0] > 200 && backdrop[1] > 200 && backdrop[2] > 200);
    }

    #[test]
    fn no_edit_content_keeps_the_original_pixels() {
        let bytes = solid_png(10, 10);
        let edit = ImageEdit {
            source: "assets/x.png".into(),
            crop: None,
            annotations: Vec::new(),
        };
        assert!(edit.is_empty());
        let out = render_edit(&bytes, &edit).unwrap();
        let decoded = image::load_from_memory(&out).unwrap().to_rgba8();
        assert_eq!(decoded.get_pixel(5, 5), &Rgba([10, 20, 30, 255]));
    }
}
