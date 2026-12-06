//! The standalone editor's first live texture for a large picture.

use super::{live_bitmap_pixels, BitmapPreviewRevision, PixelEdit, PixelTextures};
use std::sync::{mpsc, Arc};

type Key = (BitmapPreviewRevision, [usize; 2]);

type Prepared = (Arc<egui::ColorImage>, f64);

struct Pending {
    key: Key,
    result: mpsc::Receiver<Option<Prepared>>,
}

#[derive(Default)]
pub(super) struct OverlayPreview {
    sampled: Option<Key>,
    pending: Option<Pending>,
}

impl OverlayPreview {
    /// Supply a sampled texture until the current revision's full texture is
    /// ready. Afterwards the editor can patch dirty rectangles as usual.
    pub(super) fn update(
        &mut self,
        edit: &PixelEdit,
        ctx: &egui::Context,
        view: &mut PixelTextures,
        size: [usize; 2],
    ) -> bool {
        if self.sampled.is_none() && view.tex.is_some() {
            return false;
        }
        let key = (edit.live_bitmap_revision(), size);
        if let Some(job) = &self.pending {
            match job.result.try_recv() {
                Ok(Some((img, seconds))) if job.key == key => {
                    view.tex =
                        Some(ctx.load_texture("pixel_edit", img, egui::TextureOptions::NEAREST));
                    view.full = false;
                    view.dirty = None;
                    view.thumbs.stale = true;
                    view.upload_cost = seconds;
                    *self = Self::default();
                    return true;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                _ => {
                    let failed = job.key == key;
                    self.pending = None;
                    if failed {
                        self.sampled = None;
                        return false;
                    }
                }
            }
        }
        if self.sampled != Some(key) || view.tex.is_none() {
            if edit.preview.is_some() && edit.active_bitmap_preview().is_none() {
                *self = Self::default();
                return false;
            }
            let Some(pixels) = edit.sampled_bitmap_preview() else {
                *self = Self::default();
                return false;
            };
            let small = [pixels.width() as usize, pixels.height() as usize];
            let img = egui::ColorImage::from_rgba_unmultiplied(small, pixels.as_raw());
            view.tex = Some(ctx.load_texture("bitmap_preview", img, egui::TextureOptions::NEAREST));
            self.sampled = Some(key);
        }
        if self.pending.is_none() {
            let pixels = edit.pi.clone();
            let active_preview = edit.active_bitmap_preview().cloned();
            let viewport = ctx.viewport_id();
            let ctx = ctx.clone();
            let (send, result) = mpsc::channel();
            let worker = std::thread::Builder::new()
                .name("bitmap-layer-texture".into())
                .spawn(move || {
                    let started = web_time::Instant::now();
                    let img = live_bitmap_pixels(&pixels, active_preview.as_ref()).map(|rgba| {
                        let px = if rgba.dimensions() == (size[0] as u32, size[1] as u32) {
                            rgba
                        } else {
                            std::borrow::Cow::Owned(image::imageops::thumbnail(
                                &*rgba,
                                size[0] as u32,
                                size[1] as u32,
                            ))
                        };
                        let image = egui::ColorImage::from_rgba_unmultiplied(size, px.as_raw());
                        (Arc::new(image), started.elapsed().as_secs_f64())
                    });
                    if send.send(img).is_ok() {
                        ctx.request_repaint_of(viewport);
                    }
                });
            if let Err(err) = worker {
                log::warn!("bitmap layer texture not started: {err}");
                self.sampled = None;
                return false;
            }
            self.pending = Some(Pending { key, result });
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;

    #[test]
    fn full_compositing_releases_a_pending_sampled_preview() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        assert!(app.insert_bitmap_picture(image::RgbaImage::new(1025, 1024), None));
        assert!(app.open_bitmap_pixel_target(app.selection[0]));
        let edit = app.pixel_edit.as_mut().expect("bitmap session");
        assert!(edit.sampled_bitmap_preview().is_some());

        let size = [1025, 1024];
        let key = (edit.live_bitmap_revision(), size);
        let (send, result) = mpsc::channel();
        let mut overlay = OverlayPreview {
            sampled: Some(key),
            pending: Some(Pending { key, result }),
        };
        let ctx = egui::Context::default();
        let mut view = PixelTextures {
            tex: Some(ctx.load_texture(
                "bitmap_preview",
                egui::ColorImage::filled([1, 1], egui::Color32::TRANSPARENT),
                egui::TextureOptions::NEAREST,
            )),
            ..Default::default()
        };
        edit.pi.layers[0].adjust = Some(crate::fx::new_effect("gaussian_blur"));
        edit.bump();

        assert!(!overlay.update(edit, &ctx, &mut view, size));
        assert!(overlay.sampled.is_none());
        assert!(send.send(None).is_err(), "stale worker result was retained");
    }
}
