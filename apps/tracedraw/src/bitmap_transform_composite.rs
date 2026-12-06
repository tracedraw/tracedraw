//! Current-angle preview for Free Transform when layer effects need the backdrop.

use super::{try_to_image, Key, ProofLut};
use crate::pixel_channel_view::BitmapChannel;
use egui::{Context, TextureHandle, TextureId, TextureOptions};
use tracedraw_core::{Affine, Document, PageId, ShapeId};
use tracedraw_render::{render_page_on_one_thread, Preview, RenderOptions, ViewTransform};

pub(super) struct TransformComposite {
    pub(super) page: PageId,
    pub(super) selection: Vec<ShapeId>,
    frame: Option<(Key, TextureHandle)>,
    pixel_budget: f64,
}

impl TransformComposite {
    pub(super) fn new(page: PageId, ids: &[ShapeId]) -> Self {
        Self {
            page,
            selection: ids.to_vec(),
            frame: None,
            pixel_budget: 64.0 * 1024.0,
        }
    }

    pub(super) fn has_texture(&self) -> bool {
        self.frame.is_some()
    }

    pub(super) fn texture_for(&self, key: &Key) -> Option<TextureId> {
        self.frame
            .as_ref()
            .filter(|(shown, _)| shown == key)
            .map(|(_, tex)| tex.id())
    }

    /// Sample the same layer stack and blend modes as the final page. Keeping the
    /// view fixed lets consecutive angles reuse the renderer's saved backdrop.
    pub(super) fn frame(
        &mut self,
        ctx: &Context,
        doc: &Document,
        key: &Key,
        view: ViewTransform,
        channel: BitmapChannel,
        proof: Option<&ProofLut>,
    ) -> Option<TextureId> {
        if let Some(id) = self.texture_for(key) {
            return Some(id);
        }
        let (w, h) = key.size;
        let limit = ctx.input(|i| i.max_texture_side) as f64;
        let scale = (self.pixel_budget / (f64::from(w) * f64::from(h)))
            .sqrt()
            .min(limit / f64::from(w.max(h)))
            .min(1.0);
        let width = (f64::from(w) * scale).round().max(1.0) as u32;
        let height = (f64::from(h) * scale).round().max(1.0) as u32;
        let sx = f64::from(width) / f64::from(w);
        let sy = f64::from(height) / f64::from(h);
        let preview = match &key.preview {
            Some((shapes, coeffs)) => Preview {
                shapes: shapes.clone(),
                transform: Affine::new(*coeffs),
                scene: Some(key.revision),
            },
            None => Preview {
                shapes: self.selection.iter().copied().collect(),
                transform: Affine::IDENTITY,
                scene: Some(key.revision),
            },
        };
        let opts = RenderOptions {
            width,
            height,
            view: ViewTransform {
                zoom: view.zoom * sx,
                origin_x: view.origin_x * sx,
                origin_y: view.origin_y * sy,
                stretch_y: view.stretch_y * sy / sx,
            },
            preview: Some(preview),
            wireframe: key.wireframe,
            simulate_overprints: key.simulate_overprints,
            complex_effects: key.complex_effects,
            draft: true,
            focus: key
                .focus
                .as_ref()
                .map(|(ids, opacity)| (ids.clone(), *opacity as f32 / 1000.0)),
            ..Default::default()
        };
        let started = web_time::Instant::now();
        let pixels = render_page_on_one_thread(doc, key.page, &opts)?;
        let image = try_to_image(&pixels, proof, channel)?;
        let elapsed = started.elapsed().as_secs_f64();
        // Allow room for input, the transform handles and presentation in this frame.
        // Only reduce the budget between rendered angles when the current size is costly.
        if self.frame.is_some() && elapsed > 0.010 {
            self.pixel_budget = self
                .pixel_budget
                .min((f64::from(width) * f64::from(height) * (0.007 / elapsed)).max(16.0 * 1024.0));
        }
        let filter = if key.pixels.is_some() && (width, height) == (w, h) {
            TextureOptions::NEAREST
        } else {
            TextureOptions::LINEAR
        };
        let tex = match &mut self.frame {
            Some((shown, texture)) => {
                if texture.size() == image.size {
                    texture.set_partial([0, 0], image, filter);
                } else {
                    texture.set(image, filter);
                }
                shown.clone_from(key);
                texture.id()
            }
            None => {
                let texture = ctx.load_texture("bitmap transform composite", image, filter);
                let id = texture.id();
                self.frame = Some((key.clone(), texture));
                id
            }
        };
        Some(tex)
    }
}
