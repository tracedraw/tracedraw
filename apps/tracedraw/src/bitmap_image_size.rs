//! Image Size in the standalone bitmap workspace.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{Receiver, TryRecvError},
    Arc,
};
use tracedraw_core::{Command, PageId, Size};

use crate::app::{App, EditorKind};
use crate::ui::bitmap_image_size::{ImageSize, ImageSizeRequest};
use crate::ui::dialogs::Dialog;

const FAILED: &str = "bitmap.image_size.failed";

// A cancelled filter can still be finishing its current layer. Keep large
// resampling allocations from overlapping when the dialog is reopened.
#[cfg(not(target_arch = "wasm32"))]
static IMAGE_SIZE_WORKER: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageSizeTarget {
    instance: u64,
    page: PageId,
}

pub(crate) struct ImageSizeJob {
    target: ImageSizeTarget,
    revision: u64,
    cancelled: Arc<AtomicBool>,
    result: Receiver<Result<Command, &'static str>>,
}

impl Drop for ImageSizeJob {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl App {
    pub(crate) fn open_bitmap_image_size(&mut self) {
        if let Some(target) = self
            .bitmap_image_size_target()
            .filter(|_| self.drawing_shown())
        {
            self.cancel_bitmap_image_size();
            self.dialog = Dialog::BitmapImageSize {
                target,
                state: ImageSize::new(
                    self.page_size(),
                    self.document_dpi(),
                    self.doc().pages.len() > 1,
                )
                .with_units(self.units),
            };
        }
    }

    pub(crate) fn bitmap_image_size_target(&self) -> Option<ImageSizeTarget> {
        (self.editor == EditorKind::Bitmap && self.has_document()).then(|| ImageSizeTarget {
            instance: self.engine.instance(),
            page: self.page,
        })
    }

    /// Returns true while pixel preparation runs off the interface thread.
    pub(crate) fn begin_bitmap_image_size(
        &mut self,
        request: ImageSizeRequest,
        ctx: &egui::Context,
    ) -> Result<bool, &'static str> {
        if self.bitmap_image_size_job.is_some() {
            return Err(FAILED);
        }
        let target = self.bitmap_image_size_target().ok_or(FAILED)?;
        let page = target.page;
        let old_size = self.doc().page(page).map_err(|_| FAILED)?.size;
        let old_dpi = self.document_dpi();
        if request.size_mm == old_size && request.dpi == old_dpi {
            return Ok(false);
        }
        let scale = pixel_scale(old_size, old_dpi, request.size_mm, request.dpi)?;
        self.finish_text();
        self.commit_bitmap_workspace_for_file();
        let changes_pixels = (scale.0 - 1.0).abs().max((scale.1 - 1.0).abs()) > 1e-10;
        let Some(method) = request.sample.filter(|_| changes_pixels) else {
            self.apply_bitmap_size_command(size_command(page, request, Vec::new()))?;
            return Ok(false);
        };
        let doc = self.engine.shared_document();
        let prepare = move |cancelled: &AtomicBool| -> Result<Command, &'static str> {
            #[cfg(not(target_arch = "wasm32"))]
            let _worker = IMAGE_SIZE_WORKER.lock().map_err(|_| FAILED)?;
            let bitmaps = crate::bitmap_size_pixels::prepare(&doc, scale, method, cancelled)?;
            Ok(size_command(page, request, bitmaps))
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            let ctx = ctx.clone();
            let viewport = ctx.viewport_id();
            let (sender, result) = std::sync::mpsc::channel();
            let cancelled = Arc::new(AtomicBool::new(false));
            let worker_cancelled = Arc::clone(&cancelled);
            std::thread::Builder::new()
                .name("bitmap-image-size".into())
                .spawn(move || {
                    if sender.send(prepare(&worker_cancelled)).is_ok() {
                        ctx.request_repaint_of(viewport);
                    }
                })
                .map_err(|error| {
                    log::warn!("Could not start image size preparation: {error}");
                    FAILED
                })?;
            self.bitmap_image_size_job = Some(ImageSizeJob {
                target,
                revision: self.engine.revision(),
                cancelled,
                result,
            });
            Ok(true)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = ctx;
            self.apply_bitmap_size_command(prepare(&AtomicBool::new(false))?)?;
            Ok(false)
        }
    }

    pub(crate) fn poll_bitmap_image_size(&mut self) -> Option<Result<(), &'static str>> {
        let job = self.bitmap_image_size_job.as_ref()?;
        let result = match job.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(FAILED),
        };
        let current = Some(job.target) == self.bitmap_image_size_target()
            && job.revision == self.engine.revision();
        self.bitmap_image_size_job = None;
        Some(if current {
            result.and_then(|command| self.apply_bitmap_size_command(command))
        } else {
            Err(FAILED)
        })
    }

    pub(crate) fn cancel_bitmap_image_size(&mut self) {
        self.bitmap_image_size_job = None;
    }

    fn apply_bitmap_size_command(&mut self, command: Command) -> Result<(), &'static str> {
        self.engine.run(&command).map_err(|error| {
            log::warn!("Could not resize bitmap document: {error}");
            FAILED
        })
    }
}

fn pixel_scale(
    old_size: Size,
    old_dpi: f64,
    new_size: Size,
    new_dpi: f64,
) -> Result<(f64, f64), &'static str> {
    if ![
        old_size.width,
        old_size.height,
        old_dpi,
        new_size.width,
        new_size.height,
        new_dpi,
    ]
    .into_iter()
    .all(|value| value.is_finite() && value > 0.0)
    {
        return Err(FAILED);
    }
    let dpi_scale = new_dpi / old_dpi;
    let scale = (
        new_size.width / old_size.width * dpi_scale,
        new_size.height / old_size.height * dpi_scale,
    );
    if [scale.0, scale.1]
        .into_iter()
        .all(|value| value.is_finite() && value > 0.0)
    {
        Ok(scale)
    } else {
        Err(FAILED)
    }
}

fn size_command(
    reference_page: PageId,
    request: ImageSizeRequest,
    bitmaps: Vec<tracedraw_core::command::BitmapResize>,
) -> Command {
    Command::ResizeBitmapDocument {
        reference_page,
        size: request.size_mm,
        dpi: request.dpi,
        bitmaps,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitmap_size_pixels::Sampling;
    use image::{Rgba, RgbaImage};
    use tracedraw_core::{ShapeId, ShapeKind, SharedBytes};

    fn with_bitmap() -> (App, ShapeId) {
        let mut app = App::headless();
        let mut doc = app.doc().clone();
        let (key, value) = crate::documents::BITMAP_EDITOR_DATA;
        doc.data.push((key.into(), value.into()));
        app.open_document(doc, None);
        let pixels = RgbaImage::from_pixel(16, 12, Rgba([50, 80, 120, 255]));
        assert!(app.insert_bitmap_picture(pixels, None));
        let id = *app.selection.first().expect("picture selected");
        (app, id)
    }

    fn source(app: &App, id: ShapeId) -> ((u32, u32), SharedBytes) {
        let &ShapeKind::Bitmap {
            width_px,
            height_px,
            ref png,
            ..
        } = &app.doc().find_shape(id).expect("picture").kind
        else {
            panic!("bitmap source expected");
        };
        ((width_px, height_px), png.clone())
    }

    #[test]
    fn bitmap_image_size_without_resampling_keeps_the_picture_source() {
        let (mut app, id) = with_bitmap();
        let old_page = app.page_size();
        let old_dpi = app.document_dpi();
        let old_source = source(&app, id);
        let request = ImageSizeRequest {
            size_mm: Size::new(old_page.width * 2.0, old_page.height * 2.0),
            dpi: old_dpi / 2.0,
            sample: None,
        };
        assert_eq!(
            app.begin_bitmap_image_size(request, &egui::Context::default()),
            Ok(false)
        );
        assert_eq!(app.document_dpi(), old_dpi / 2.0);
        assert_eq!(app.page_size().width, old_page.width * 2.0);
        assert_eq!(source(&app, id), old_source);
        app.undo();
        assert_eq!(app.page_size(), old_page);
        assert_eq!(app.document_dpi(), old_dpi);
    }

    #[test]
    fn bitmap_image_size_discards_ready_results_after_cancel_or_page_switch() {
        for switch_page in [false, true] {
            let (mut app, _) = with_bitmap();
            app.add_page();
            let original = app.page_size();
            let target = app.bitmap_image_size_target().expect("bitmap page");
            let revision = app.engine.revision();
            let dpi = app.document_dpi();
            let request = ImageSizeRequest {
                size_mm: Size::new(original.width * 2.0, original.height * 2.0),
                dpi: dpi * 2.0,
                sample: Some(Sampling::Nearest),
            };
            let (sender, result) = std::sync::mpsc::channel();
            sender
                .send(Ok(size_command(target.page, request, Vec::new())))
                .expect("queued result");
            let cancelled = Arc::new(AtomicBool::new(false));
            app.bitmap_image_size_job = Some(ImageSizeJob {
                target,
                revision,
                cancelled: Arc::clone(&cancelled),
                result,
            });
            if switch_page {
                app.goto_page(0);
                assert_eq!(app.engine.revision(), revision);
                assert_eq!(app.poll_bitmap_image_size(), Some(Err(FAILED)));
            } else {
                app.cancel_bitmap_image_size();
                assert_eq!(app.poll_bitmap_image_size(), None);
            }
            assert!(cancelled.load(Ordering::Relaxed));
            assert_eq!(app.document_dpi(), dpi);
            assert_eq!(
                app.doc().page(target.page).expect("unchanged page").size,
                original
            );
        }
    }

    #[test]
    fn bitmap_image_size_resamples_the_picture_with_one_undo_step() {
        let (mut app, id) = with_bitmap();
        let old_page = app.page_size();
        let old_source = source(&app, id);
        let request = ImageSizeRequest {
            size_mm: Size::new(old_page.width * 2.0, old_page.height * 2.0),
            dpi: app.document_dpi(),
            sample: Some(Sampling::Nearest),
        };
        let revision = app.engine.revision();
        let pending = app
            .begin_bitmap_image_size(request, &egui::Context::default())
            .expect("image resize");
        if pending {
            assert_eq!(app.engine.revision(), revision);
            let expires = std::time::Instant::now() + std::time::Duration::from_secs(3);
            loop {
                if let Some(result) = app.poll_bitmap_image_size() {
                    assert_eq!(result, Ok(()));
                    break;
                }
                assert!(std::time::Instant::now() < expires, "resizing timed out");
                std::thread::yield_now();
            }
        }
        assert_eq!(source(&app, id).0, (32, 24));
        assert_eq!(app.page_size().width, old_page.width * 2.0);
        assert_eq!(app.engine.undo_label(), Some("Image Size"));
        app.undo();
        assert_eq!(app.page_size(), old_page);
        assert_eq!(source(&app, id), old_source);
        app.redo();
        assert_eq!(source(&app, id).0, (32, 24));
    }
}
