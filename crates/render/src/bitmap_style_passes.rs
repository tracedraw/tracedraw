//! Compositing passes that must see the layers below a styled bitmap.

use super::{bitmap_level, composite_layer, image_cache, merge_blend, snap_upright, Renderer};
use tiny_skia::{BlendMode, FilterQuality, IntRect, Paint, Pattern, Pixmap, SpreadMode, Transform};
use tracedraw_core::live::{Effect, MergeMode};
use tracedraw_core::{Affine, Rect, Shape, ShapeKind};

/// An ancillary PNG chunk. The ordinary image remains a flattened fallback.
pub const BITMAP_STYLE_PASSES_CHUNK: &[u8; 4] = b"tbFx";
const PNG_HEADER: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
const AFTER_HEADER: usize = 33;
// These codes are part of the saved chunk. Append new modes at the end.
const MODES: [MergeMode; 16] = [
    MergeMode::Normal,
    MergeMode::IfDarker,
    MergeMode::Multiply,
    MergeMode::ColorBurn,
    MergeMode::IfLighter,
    MergeMode::Screen,
    MergeMode::ColorDodge,
    MergeMode::Overlay,
    MergeMode::SoftLight,
    MergeMode::HardLight,
    MergeMode::Difference,
    MergeMode::Exclusion,
    MergeMode::Hue,
    MergeMode::Saturation,
    MergeMode::Color,
    MergeMode::Lightness,
];
const MAX_PASSES: usize = 6;

/// The prepared bitmap effects in painting order, followed by the content.
#[derive(Debug)]
pub struct BitmapStylePasses {
    pub behind: Vec<(MergeMode, Pixmap)>,
    pub content: Pixmap,
}

impl BitmapStylePasses {
    /// Serialize one full-size layer per pass using the bitmap's pixel grid.
    pub fn encode(&self) -> Option<Vec<u8>> {
        if self.behind.is_empty() || self.behind.len() >= MAX_PASSES {
            return None;
        }
        let mut encoded = vec![1, (self.behind.len() + 1) as u8];
        let passes = self.behind.iter().map(|(mode, pixels)| (*mode, pixels));
        for (mode, pixels) in passes.chain([(MergeMode::Normal, &self.content)]) {
            let mode = MODES.iter().position(|saved| *saved == mode)? as u8;
            let png = pixels.encode_png().ok()?;
            encoded.push(mode);
            encoded.extend(u32::try_from(png.len()).ok()?.to_be_bytes());
            encoded.extend(png);
        }
        Some(encoded)
    }
}

pub(super) fn chunk(png: &[u8]) -> Option<&[u8]> {
    png.strip_prefix(PNG_HEADER)?;
    let (length, name, data) = take_data(png.get(AFTER_HEADER..)?)?;
    (name == BITMAP_STYLE_PASSES_CHUNK).then_some(data.get(..length)?)
}

fn take_data(bytes: &[u8]) -> Option<(usize, &[u8], &[u8])> {
    let (header, rest) = bytes.split_at_checked(8)?;
    let (length, name) = header.split_at(4);
    let length = u32::from_be_bytes(length.try_into().ok()?) as usize;
    Some((length, name, rest))
}

fn saved_passes(mut bytes: &[u8]) -> Option<Vec<(MergeMode, &[u8])>> {
    let (&version, rest) = bytes.split_first()?;
    let (&count, rest) = rest.split_first()?;
    if version != 1 || !(2..=MAX_PASSES).contains(&usize::from(count)) {
        return None;
    }
    bytes = rest;
    let mut passes = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        let (&mode, rest) = bytes.split_first()?;
        let (length, rest) = rest.split_at_checked(4)?;
        let length = u32::from_be_bytes(length.try_into().ok()?) as usize;
        let (png, rest) = rest.split_at_checked(length)?;
        passes.push((*MODES.get(usize::from(mode))?, png));
        bytes = rest;
    }
    bytes.is_empty().then_some(passes)
}

impl Renderer<'_> {
    pub(super) fn draw_bitmap_style_passes(&mut self, shape: &Shape, parent: Affine) -> bool {
        let ShapeKind::Bitmap {
            rect,
            width_px,
            height_px,
            png,
            fx: None,
        } = &shape.kind
        else {
            return false;
        };
        let live = self
            .bitmap_override
            .and_then(|image| image.style_passes(shape.id, png));
        let saved = chunk(png);
        if live.is_none() && saved.is_none() {
            return false;
        }
        // The standard renderer still handles drawings with vector effects or
        // masks added to the flattened picture in the vector workspace.
        if shape.bitmap_alpha_fill
            || shape.shadow.is_some()
            || shape.opacity_mask.is_some()
            || shape.stroke.is_some()
            || !shape.extra_strokes.is_empty()
            || !shape.extra_fills.is_empty()
            || shape.raster_fx.is_some()
            || shape.picture_inks.is_some()
            || shape.overprint_fill
        {
            return false;
        }
        let Some(content_merge) = (match shape.effects.as_slice() {
            [] => Some(MergeMode::Normal),
            [Effect::Transparency {
                mask: tracedraw_core::Fill::None,
                merge,
                target: 2,
            }] => Some(*merge),
            _ => None,
        }) else {
            return false;
        };
        let to_screen = self.screen * parent * shape.transform;
        let local = |width: u32, height: u32| {
            to_screen
                * Affine::new([
                    rect.width() / f64::from(width.max(1)),
                    0.0,
                    0.0,
                    -rect.height() / f64::from(height.max(1)),
                    rect.x0,
                    rect.y1,
                ])
        };
        let opacity = shape.opacity.clamp(0.0, 1.0) as f32;
        if opacity <= 0.0 {
            return true;
        }
        let bounds = to_screen.transform_rect_bbox(*rect);
        if let Some(passes) = live {
            let behind = passes.behind.iter().map(|(mode, pixels)| (*mode, pixels));
            return self.paint_bitmap_style_stack(
                bounds,
                opacity,
                local,
                behind.chain([(content_merge, &passes.content)]),
            );
        }
        let Some(mut passes) = saved.and_then(saved_passes) else {
            return false;
        };
        if let Some((mode, _)) = passes.last_mut() {
            *mode = content_merge;
        }
        let level = bitmap_level(local(*width_px, *height_px));
        let Some(decoded) = passes
            .into_iter()
            .map(|(mode, png)| Some((mode, image_cache::decode_level(png, level)?)))
            .collect::<Option<Vec<_>>>()
        else {
            return false;
        };
        self.paint_bitmap_style_stack(
            bounds,
            opacity,
            local,
            decoded
                .iter()
                .map(|(mode, pixels)| (*mode, pixels.as_ref())),
        )
    }

    fn paint_bitmap_style_stack<'a>(
        &mut self,
        bounds: Rect,
        opacity: f32,
        transform: impl Fn(u32, u32) -> Affine,
        passes: impl IntoIterator<Item = (MergeMode, &'a Pixmap)>,
    ) -> bool {
        // Effects see the real backdrop. Save only the visible part of it
        // so the finished stack can be mixed back at the layer's opacity.
        let backdrop = if opacity < 1.0 {
            let clip = |v: f64, limit: u32| v.clamp(0.0, f64::from(limit)) as i32;
            let (width, height) = (self.pixmap.width(), self.pixmap.height());
            let Some(area) = IntRect::from_ltrb(
                clip(bounds.x0.floor() - 1.0, width),
                clip(bounds.y0.floor() - 1.0, height),
                clip(bounds.x1.ceil() + 1.0, width),
                clip(bounds.y1.ceil() + 1.0, height),
            ) else {
                return true;
            };
            let Some(before) = self.pixmap.clone_rect(area) else {
                return false;
            };
            Some((area, before))
        } else {
            None
        };
        for (mode, pixels) in passes {
            self.paint_bitmap_style_pass(pixels, transform(pixels.width(), pixels.height()), mode);
        }
        if let Some((area, before)) = backdrop {
            mix_bitmap_style_opacity(self.pixmap, area, &before, opacity);
        }
        true
    }

    fn paint_bitmap_style_pass(&mut self, pixels: &Pixmap, transform: Affine, mode: MergeMode) {
        let (width, height) = (pixels.width(), pixels.height());
        let coefficients = transform.as_coeffs();
        let snap = snap_upright(coefficients, width, height, self.origin);
        let (coefficients, snapped_rect) = match snap {
            Some((_, None)) => return,
            Some((transform, rect)) => (transform, rect),
            None => (coefficients, None),
        };
        let [a, b, c, d, x, y] = coefficients.map(|value| value as f32);
        let transform = Transform::from_row(a, b, c, d, x, y);
        if !transform.is_valid() {
            return;
        }
        let shader = Pattern::new(
            pixels.as_ref(),
            SpreadMode::Pad,
            FilterQuality::Bilinear,
            1.0,
            transform,
        );
        let mut paint = Paint {
            shader,
            anti_alias: self.flags.anti_alias && snapped_rect.is_none(),
            blend_mode: merge_blend(mode),
            ..Paint::default()
        };
        let Some(src) = tiny_skia::Rect::from_xywh(0.0, 0.0, width as f32, height as f32) else {
            return;
        };
        let Some(path) = tiny_skia::PathBuilder::from_rect(src).transform(transform) else {
            return;
        };
        if mode == MergeMode::Lightness {
            let bounds = path.bounds();
            let clamp = |value: f32, limit: u32| value.clamp(0.0, limit as f32) as u32;
            let left = clamp(bounds.left().floor(), self.pixmap.width());
            let top = clamp(bounds.top().floor(), self.pixmap.height());
            let right = clamp(bounds.right().ceil(), self.pixmap.width());
            let bottom = clamp(bounds.bottom().ceil(), self.pixmap.height());
            let Some(mut layer) =
                Pixmap::new(right.saturating_sub(left), bottom.saturating_sub(top))
            else {
                return;
            };
            paint.blend_mode = BlendMode::SourceOver;
            layer.fill_path(
                &path,
                &paint,
                tiny_skia::FillRule::Winding,
                Transform::from_translate(-(left as f32), -(top as f32)),
                None,
            );
            composite_layer(self.pixmap, &layer, (left as i32, top as i32), mode);
        } else if let Some(rect) = snapped_rect {
            self.pixmap
                .fill_rect(rect, &paint, Transform::identity(), None);
        } else {
            self.pixmap.fill_path(
                &path,
                &paint,
                tiny_skia::FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }
}

fn mix_bitmap_style_opacity(target: &mut Pixmap, area: IntRect, before: &Pixmap, opacity: f32) {
    let stride = target.width() as usize * 4;
    let byte_left = area.left() as usize * 4;
    let byte_right = byte_left + area.width() as usize * 4;
    let layer_weight = (opacity * 256.0).round() as u16;
    let backdrop_weight = 256 - layer_weight;
    let finished = target
        .data_mut()
        .chunks_exact_mut(stride)
        .skip(area.top() as usize);
    for (row, original) in finished.zip(before.data().chunks_exact(byte_right - byte_left)) {
        if let Some(changed) = row.get_mut(byte_left..byte_right) {
            for (new, old) in changed.iter_mut().zip(original) {
                *new = ((u16::from(*old) * backdrop_weight + u16::from(*new) * layer_weight + 128)
                    / 256) as u8;
            }
        }
    }
}
