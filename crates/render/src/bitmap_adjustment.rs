use tiny_skia::{FilterQuality, IntSize, Paint, Pattern, Pixmap, SpreadMode, Transform};
use tracedraw_core::geometry::{Affine, Rect};
use tracedraw_core::live::{Effect, Lens, MergeMode};
use tracedraw_core::{BitmapEffect, BitmapMaskProperties, Shape, ShapeKind};

use super::{
    bitmap_level, color_lookup, composite_layer, image_cache, note_scratch, PixelEffects, Renderer,
    PIXEL_EFFECTS,
};

static BITMAP_ADJUSTMENT_EFFECTS: std::sync::OnceLock<PixelEffects> = std::sync::OnceLock::new();

/// Register the effect runner for standalone bitmap adjustment layers.
pub fn set_bitmap_adjustment_effects(run: PixelEffects) {
    let _ = BITMAP_ADJUSTMENT_EFFECTS.set(run);
}

/// The object data key for a bitmap adjustment layer's mask.
pub const BITMAP_ADJUSTMENT_KEY: &str = "bitmap.adjustment";

/// Whether the bitmap carries a page adjustment and uses its pixels as a mask.
pub fn is_adjustment(shape: &Shape) -> bool {
    matches!(shape.kind, ShapeKind::Bitmap { .. })
        && shape
            .data
            .iter()
            .any(|(key, value)| key == BITMAP_ADJUSTMENT_KEY && value == "1")
}

impl Renderer<'_> {
    pub(crate) fn draw_bitmap_adjustment(&mut self, shape: &Shape, parent: Affine) {
        let ShapeKind::Bitmap {
            rect,
            width_px,
            height_px,
            png,
            ..
        } = &shape.kind
        else {
            return;
        };
        let Some(effects) = shape.effects.iter().find_map(|effect| match effect {
            Effect::Lens(Lens::Effects { effects }) if effects.iter().any(|e| e.visible) => {
                Some(effects)
            }
            _ => None,
        }) else {
            return;
        };
        let mut opacity = shape.opacity.clamp(0.0, 1.0);
        for effect in &shape.effects {
            if let Effect::FillOpacity { opacity: fill } = effect {
                if fill.is_finite() {
                    opacity *= fill.clamp(0.0, 1.0);
                }
            }
        }
        let strength = (opacity * 255.0).round() as u32;
        if strength == 0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
            return;
        }

        let to_screen = self.screen * parent * shape.transform;
        let bounds = to_screen.transform_rect_bbox(*rect);
        // Intersect with the current target before allocating a pixel buffer.
        let clamp = |value: f64, limit: u32| value.clamp(0.0, f64::from(limit)) as u32;
        let x0 = clamp(bounds.x0.floor(), self.pixmap.width());
        let y0 = clamp(bounds.y0.floor(), self.pixmap.height());
        let x1 = clamp(bounds.x1.ceil(), self.pixmap.width());
        let y1 = clamp(bounds.y1.ceil(), self.pixmap.height());
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let is_lookup =
            |effect: &BitmapEffect| effect.visible && effect.id == color_lookup::EFFECT_ID;
        let lut = effects
            .iter()
            .any(is_lookup)
            .then(|| {
                let (_, encoded) = shape
                    .data
                    .iter()
                    .find(|(key, _)| key == color_lookup::DATA_KEY)?;
                color_lookup::cached(encoded)
            })
            .flatten();
        let run = BITMAP_ADJUSTMENT_EFFECTS
            .get()
            .or_else(|| PIXEL_EFFECTS.get())
            .filter(|_| {
                effects
                    .iter()
                    .any(|effect| effect.visible && !is_lookup(effect))
            });
        if lut.is_none() && run.is_none() {
            return;
        }

        let (width, height) = (x1 - x0, y1 - y0);
        let to_local = |width: u32, height: u32| {
            Affine::new([
                rect.width() / f64::from(width.max(1)),
                0.0,
                0.0,
                -rect.height() / f64::from(height.max(1)),
                rect.x0,
                rect.y1,
            ])
        };
        let level = bitmap_level(to_screen * to_local(*width_px, *height_px));
        let mask = BitmapMaskProperties::adjustment_from_data(&shape.data).unwrap_or(
            BitmapMaskProperties {
                enabled: false,
                ..Default::default()
            },
        );
        let image = if mask.is_default() {
            self.bitmap_pixels(shape.id, png, level, false)
        } else {
            image_cache::decode_adjustment_mask(png, level, mask)
        };
        let Some(image) = image else {
            return;
        };
        let to_buffer = Affine::translate((-f64::from(x0), -f64::from(y0))) * to_screen;
        let image_to_buffer = to_buffer * to_local(image.width(), image.height());
        let m = image_to_buffer.as_coeffs();
        let transform = Transform::from_row(
            m[0] as f32,
            m[1] as f32,
            m[2] as f32,
            m[3] as f32,
            m[4] as f32,
            m[5] as f32,
        );
        if !transform.is_valid() {
            return;
        }

        // The default 1 x 1 mask needs no scratch image when all pixels of
        // this buffer are covered, as is usual for an unmasked adjustment.
        let covered = if self.flags.anti_alias {
            Rect::new(f64::from(x0), f64::from(y0), f64::from(x1), f64::from(y1))
        } else {
            Rect::new(
                f64::from(x0) + 0.5,
                f64::from(y0) + 0.5,
                f64::from(x1) - 0.5,
                f64::from(y1) - 0.5,
            )
        };
        let uniform = image.width() == 1
            && image.height() == 1
            && m[1] == 0.0
            && m[2] == 0.0
            && bounds.x0 <= covered.x0
            && bounds.y0 <= covered.y0
            && bounds.x1 >= covered.x1
            && bounds.y1 >= covered.y1;
        let (coverage, solid) = if uniform {
            let alpha = image.pixel(0, 0).map_or(0, |pixel| pixel.alpha());
            if alpha == 0 {
                return;
            }
            (None, alpha)
        } else {
            let Some(mut coverage) = Pixmap::new(width, height) else {
                return;
            };
            let Some(source) =
                tiny_skia::Rect::from_xywh(0.0, 0.0, image.width() as f32, image.height() as f32)
            else {
                return;
            };
            let paint = Paint {
                shader: Pattern::new(
                    image.as_ref().as_ref(),
                    SpreadMode::Pad,
                    FilterQuality::Bilinear,
                    1.0,
                    Transform::identity(),
                ),
                anti_alias: self.flags.anti_alias,
                ..Paint::default()
            };
            coverage.fill_rect(source, &paint, transform, None);
            (Some(coverage), 255)
        };

        note_scratch(width, height);
        let stride = self.pixmap.width() as usize;
        let cols = x0 as usize..x1 as usize;
        let mut filtered = Vec::with_capacity(width as usize * height as usize * 4);
        let rows = self
            .pixmap
            .pixels()
            .chunks_exact(stride)
            .skip(y0 as usize)
            .take(height as usize);
        for row in rows {
            for pixel in row.get(cols.clone()).unwrap_or_default() {
                let pixel = pixel.demultiply();
                filtered.extend([pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()]);
            }
        }
        let merge = shape
            .effects
            .iter()
            .find_map(|effect| match effect {
                Effect::Transparency { merge, .. } => Some(*merge),
                _ => None,
            })
            .unwrap_or_default();
        let backdrop = (merge != MergeMode::Normal).then(|| filtered.clone());
        let expected_len = filtered.len();
        if let Some(lut) = lut {
            // Keep the effect order if a file has other filters on this layer.
            for group in effects.split_inclusive(is_lookup) {
                let Some((last, preceding)) = group.split_last() else {
                    continue;
                };
                let apply_lookup = is_lookup(last);
                let filters = if apply_lookup { preceding } else { group };
                if let Some(run) = run.filter(|_| !filters.is_empty()) {
                    run(filters, width, height, &mut filtered);
                    if filtered.len() != expected_len {
                        return;
                    }
                }
                if apply_lookup {
                    lut.apply(&mut filtered);
                }
            }
        } else if let Some(run) = run {
            run(effects, width, height, &mut filtered);
            if filtered.len() != expected_len {
                return;
            }
        }

        if let Some(mut backdrop) = backdrop {
            // Evaluate the mode on straight colours at full alpha. The mask
            // and the original alpha are applied to the result below.
            for buffer in [&mut backdrop, &mut filtered] {
                for pixel in buffer.chunks_exact_mut(4) {
                    pixel[3] = 255;
                }
            }
            let Some(size) = IntSize::from_wh(width, height) else {
                return;
            };
            let (Some(mut backdrop), Some(layer)) = (
                Pixmap::from_vec(backdrop, size),
                Pixmap::from_vec(filtered, size),
            ) else {
                return;
            };
            composite_layer(&mut backdrop, &layer, (0, 0), merge);
            filtered = backdrop.take();
        }

        let rows = self
            .pixmap
            .pixels_mut()
            .chunks_exact_mut(stride)
            .skip(y0 as usize)
            .take(height as usize);
        let pixels = rows.flat_map(|row| row.get_mut(cols.clone()).unwrap_or_default());
        let mask = coverage.as_ref().map_or(&[][..], |mask| mask.pixels());
        for (index, (under, changed)) in pixels.zip(filtered.chunks_exact(4)).enumerate() {
            let [r, g, b, _] = *changed else { continue };
            let mask_alpha = mask.get(index).map_or(solid, |pixel| pixel.alpha());
            let weight = (u32::from(mask_alpha) * strength + 127) / 255;
            let alpha = under.alpha();
            if weight == 0 || alpha == 0 {
                continue;
            }
            // Adjust the straight colours and premultiply by the original
            // alpha, including when an effect changes its input's alpha.
            let mix = |dst: u8, src: u8| {
                const SCALE: u32 = 255 * 255;
                let retained = u32::from(dst) * (255 - weight) * 255;
                let adjusted = u32::from(src) * u32::from(alpha) * weight;
                ((retained + adjusted + SCALE / 2) / SCALE) as u8
            };
            if let Some(pixel) = tiny_skia::PremultipliedColorU8::from_rgba(
                mix(under.red(), r),
                mix(under.green(), g),
                mix(under.blue(), b),
                alpha,
            ) {
                *under = pixel;
            }
        }
    }
}
