//! Writing the editable pixels of a standalone bitmap document, including recovery copies.

use super::{
    bitmap_picture_rect, live_bitmap_pixels, BitmapCanvas, BitmapPageImage, BitmapPreviewTarget,
    PixelEdit, PixelPicture, LABEL,
};
use crate::app::App;
use crate::i18n::tr;
use crate::pixel_edit::{History, PixelImage};
use crate::{
    bitmap_fx, bitmap_layer_appearance, bitmap_layer_kind, bitmap_paint_bounds, pixel_keep,
};
use image::RgbaImage;
use std::borrow::Cow;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use tracedraw_core::{
    Affine, Command, Document, Engine, LayerId, Point, Rect, Shape, ShapeId, ShapeKind,
};
use tracedraw_render::BitmapStylePasses;

/// The backup worker can read the current revision while painting continues.
#[derive(Debug, Clone)]
pub(crate) struct SessionPixels {
    pixels: Arc<PixelImage>,
    /// Sliders can change one layer several times within a single undo step.
    revision: u64,
}

#[cfg(test)]
impl PartialEq for SessionPixels {
    fn eq(&self, other: &Self) -> bool {
        self.pixels == other.pixels
    }
}

impl From<PixelImage> for SessionPixels {
    fn from(pixels: PixelImage) -> Self {
        Self {
            pixels: Arc::new(pixels),
            revision: 0,
        }
    }
}

impl Deref for SessionPixels {
    type Target = PixelImage;

    fn deref(&self) -> &PixelImage {
        &self.pixels
    }
}

impl DerefMut for SessionPixels {
    fn deref_mut(&mut self) -> &mut PixelImage {
        self.revision = self.revision.wrapping_add(1);
        Arc::make_mut(&mut self.pixels)
    }
}

impl SessionPixels {
    /// Keep the old pixels for undo without copying a snapshot held by a worker.
    pub(super) fn commit_style(&mut self, pixels: Arc<PixelImage>, history: &mut History) {
        self.revision = self.revision.wrapping_add(1);
        history.push_shared(std::mem::replace(&mut self.pixels, pixels));
    }

    pub(super) fn into_pixels(self) -> PixelImage {
        Arc::unwrap_or_clone(self.pixels)
    }
}

/// Data needed to write the edited object. View state and undo history stay in the window.
pub(crate) struct BitmapBackup {
    draft: Option<(LayerId, String)>,
    shape: ShapeId,
    rect: Rect,
    size_px: (u32, u32),
    img_to_page: Affine,
    pi: SessionPixels,
    text_step: Option<u64>,
    editing_text: Option<(usize, String)>,
}

impl PixelEdit {
    pub(crate) fn bitmap_backup_revision(&self) -> Option<(u64, u64)> {
        (matches!(
            self.bitmap_canvas,
            Some(BitmapCanvas::Draft(_) | BitmapCanvas::Picture { .. })
        ) && (self.changed || self.bitmap_text_step.is_some()))
        .then(|| (self.session, self.rev.get().wrapping_add(self.pi.revision)))
    }

    pub(crate) fn bitmap_backup_snapshot(&self) -> Option<BitmapBackup> {
        self.bitmap_backup_revision()?;
        self.bitmap_snapshot()
    }

    pub(crate) fn bitmap_snapshot(&self) -> Option<BitmapBackup> {
        Some(BitmapBackup {
            draft: match self.bitmap_canvas? {
                BitmapCanvas::Draft(layer) => {
                    let is_shape = matches!(self.pi.layers.as_slice(), [l] if l.bitmap_shape);
                    Some((
                        layer,
                        tr(if is_shape {
                            "pixel.tool.shape"
                        } else {
                            "kind.bitmap_short"
                        }),
                    ))
                }
                BitmapCanvas::Picture { .. } => None,
                BitmapCanvas::Idle => return None,
            },
            shape: self.shape,
            rect: self.rect,
            size_px: self.size_px,
            img_to_page: self.img_to_page,
            pi: self.pi.clone(),
            text_step: self.bitmap_text_step,
            editing_text: self.text_edit.map(|e| (e.layer, tr("pixel.text.layer"))),
        })
    }
}

fn finish_text_layer(pi: &mut PixelImage, index: usize, default_name: &str) {
    let Some(layer) = pi.layers.get(index) else {
        return;
    };
    let Some(text) = &layer.text else {
        return;
    };
    if text.text.trim().is_empty() {
        if pi.layers.len() > 1 {
            pi.set_active(index);
            pi.delete_layer();
        } else if let Some(layer) = pi.layers.get_mut(index) {
            layer.text = None;
        }
        return;
    }
    if layer.name == default_name {
        let name: String = text
            .text
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .chars()
            .take(24)
            .collect();
        if !name.is_empty() {
            if let Some(layer) = pi.layers.get_mut(index) {
                layer.name = name;
            }
        }
    }
}

impl BitmapBackup {
    pub(crate) fn layer_style_picture(app: &App, id: ShapeId) -> Option<Self> {
        Some(Self::from_picture(id, app.load_bitmap_picture(id)?))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn layer_style_picture_source(
        app: &App,
        id: ShapeId,
    ) -> impl FnOnce() -> Option<Self> + Send + 'static + use<> {
        let doc = app.engine.shared_document();
        let drawing = app.engine.instance();
        let kept = app.bitmap_kept.clone();
        move || {
            let picture = App::decode_bitmap_picture(&doc, &kept, drawing, id)?;
            Some(Self::from_picture(id, picture))
        }
    }

    fn from_picture(id: ShapeId, picture: PixelPicture) -> Self {
        Self {
            draft: None,
            shape: id,
            rect: picture.rect,
            size_px: picture.image.dimensions(),
            img_to_page: picture.img_to_page,
            pi: picture.pixels.into(),
            text_step: None,
            editing_text: None,
        }
    }

    pub(crate) fn pixels(&self) -> &PixelImage {
        &self.pi
    }

    pub(crate) fn image_to_page(&self) -> Affine {
        self.img_to_page
    }

    pub(crate) fn finish_live_text(mut self) -> Self {
        if let Some((index, name)) = self.editing_text.take() {
            finish_text_layer(&mut self.pi, index, &name);
        }
        self
    }

    pub(crate) fn edited_picture_commands(&self, doc: &Document) -> Option<Vec<Command>> {
        self.commands(doc, &self.pi, None, None)
    }

    pub(crate) fn resampled(&self, size_px: (u32, u32)) -> Self {
        let img_to_page = self.img_to_page
            * Affine::scale_non_uniform(
                f64::from(self.size_px.0.max(1)) / f64::from(size_px.0.max(1)),
                f64::from(self.size_px.1.max(1)) / f64::from(size_px.1.max(1)),
            );
        Self {
            draft: self.draft.clone(),
            shape: self.shape,
            rect: self.rect,
            size_px,
            img_to_page,
            pi: self.pi.clone(),
            text_step: self.text_step,
            editing_text: self.editing_text.clone(),
        }
    }

    pub(crate) fn styled_fill_pixels(&self, fill: f64) -> Option<PixelImage> {
        let mut pixels = self.pixels().clone();
        let style = if let Some(style) = &mut pixels.bitmap_object_style {
            style
        } else {
            let layer = pixels.layers.get_mut(pixels.active)?;
            layer.style.get_or_insert_with(Default::default)
        };
        style.fill_opacity = fill.clamp(0.0, 1.0) as f32;
        Some(pixels)
    }

    pub(crate) fn layer_style_commands(
        &self,
        doc: &Document,
        pixels: &PixelImage,
        fill: f64,
    ) -> Option<Vec<Command>> {
        self.commands(doc, pixels, Some(fill), None)
    }

    pub(crate) fn layer_style_commands_with_composite(
        &self,
        doc: &Document,
        pixels: &PixelImage,
        fill: f64,
        composite: &RgbaImage,
        passes: Option<&BitmapStylePasses>,
    ) -> Option<Vec<Command>> {
        if composite.dimensions() != pixels.img.dimensions() {
            return None;
        }
        self.commands(doc, pixels, Some(fill), Some((composite, passes)))
    }

    pub(crate) fn layer_style_preview(
        &self,
        doc: &Document,
        pixels: &PixelImage,
    ) -> Option<BitmapPageImage> {
        let rendered = pixels.render_bitmap_style_passes();
        match rendered {
            Some((image, passes)) => self.rendered_layer_style_preview(
                doc,
                pixels,
                Cow::Owned(image),
                passes.map(Arc::new),
            ),
            None => self.rendered_layer_style_preview(
                doc,
                pixels,
                live_bitmap_pixels(pixels, None)?,
                None,
            ),
        }
    }

    pub(crate) fn layer_style_preview_with_composite(
        &self,
        doc: &Document,
        pixels: &PixelImage,
        composite: &RgbaImage,
        passes: Option<Arc<BitmapStylePasses>>,
    ) -> Option<BitmapPageImage> {
        if composite.dimensions() != pixels.img.dimensions() {
            return None;
        }
        self.rendered_layer_style_preview(doc, pixels, Cow::Borrowed(composite), passes)
    }

    fn rendered_layer_style_preview(
        &self,
        doc: &Document,
        pixels: &PixelImage,
        composite: Cow<'_, RgbaImage>,
        passes: Option<Arc<BitmapStylePasses>>,
    ) -> Option<BitmapPageImage> {
        BitmapPreviewTarget {
            draft: self.draft.as_ref().map(|(layer, _)| *layer),
            shape: self.shape,
            rect: bitmap_picture_rect(self.rect, self.size_px, pixels),
        }
        .rendered_with_style(doc, composite, passes)
    }

    /// The same commands as an explicit save, applied to a private document.
    pub(crate) fn document(&self, doc: &Document) -> Option<Document> {
        let mut pixels = self.pi.clone();
        if let Some((index, name)) = &self.editing_text {
            finish_text_layer(&mut pixels, *index, name);
        }
        let commands = self.commands(doc, &pixels, None, None)?;
        if commands.is_empty() {
            return Some(doc.clone());
        }
        let mut engine = Engine::new(doc.clone());
        engine.run_batch(LABEL, &commands).ok()?;
        let snapshot = engine.shared_document();
        drop(engine);
        Some(Arc::unwrap_or_clone(snapshot))
    }

    fn commands(
        &self,
        doc: &Document,
        pi: &PixelImage,
        style_fill: Option<f64>,
        composite: Option<(&RgbaImage, Option<&BitmapStylePasses>)>,
    ) -> Option<Vec<Command>> {
        let layered = pi.is_layered()
            || pi.bitmap_object_style.is_some()
            || pi
                .layers
                .iter()
                .any(|l| l.text.is_some() || l.style.is_some());
        if self.text_step.is_some()
            && !pi
                .layers
                .iter()
                .any(|l| l.text.as_ref().is_some_and(|t| !t.text.trim().is_empty()))
            && !has_layer_pixels(pi)
        {
            return Some(vec![Command::DeleteShapes {
                shapes: vec![self.shape],
            }]);
        }
        let rendered;
        let (pixels, passes) = match composite {
            Some((composite, passes)) => (Cow::Borrowed(composite), passes),
            None => {
                rendered = pi.render_bitmap_style_passes();
                match rendered.as_ref() {
                    Some((image, passes)) => (Cow::Borrowed(image), passes.as_ref()),
                    None => (live_bitmap_pixels(pi, None)?, None),
                }
            }
        };
        let full = [0, 0, pixels.width(), pixels.height()];
        let (bounds, rect) = match &self.draft {
            None => (full, bitmap_picture_rect(self.rect, self.size_px, pi)),
            Some(_) => {
                let bounds = if layered {
                    if !pi.layers.iter().any(|l| l.text.is_some())
                        && !has_layer_pixels(pi)
                        && !pixels.pixels().any(|p| p[3] > 0)
                    {
                        return Some(Vec::new());
                    }
                    full
                } else if let Some(bounds) = bitmap_paint_bounds::occupied(&pixels) {
                    bounds
                } else {
                    return Some(Vec::new());
                };
                let page = |x, y| {
                    self.img_to_page
                        * Point::new(
                            f64::from(x) + pi.origin.0 as f64,
                            f64::from(y) + pi.origin.1 as f64,
                        )
                };
                let start = page(bounds[0], bounds[1]);
                let end = page(bounds[2], bounds[3]);
                (bounds, Rect::new(start.x, end.y, end.x, start.y))
            }
        };
        let [x0, y0, x1, y1] = bounds;
        let image = if bounds == full {
            pixels
        } else {
            Cow::Owned(image::imageops::crop_imm(&*pixels, x0, y0, x1 - x0, y1 - y0).to_image())
        };
        let mut png = bitmap_fx::encode(&image)?;
        if let Some(passes) = passes.filter(|_| bounds == full) {
            png = bitmap_fx::store_bitmap_style_passes(png, passes)?;
        }
        let layers = if layered {
            Some(pixel_keep::save_at_origin(pi, &png, pi.origin)?)
        } else {
            None
        };
        let png = tracedraw_core::SharedBytes::from(png);
        let (width_px, height_px) = image.dimensions();
        let kind = ShapeKind::Bitmap {
            rect,
            width_px,
            height_px,
            png: png.clone(),
            fx: None,
        };
        match &self.draft {
            None => {
                let original = doc.find_shape(self.shape)?;
                let mut commands = vec![Command::SetShapeKind {
                    shape: self.shape,
                    kind,
                }];
                if original.picture_inks.is_some() {
                    commands.push(Command::SetPictureInks {
                        shape: self.shape,
                        cmyk: original.cmyk_bitmap,
                        inks: None,
                    });
                }
                let mut data: Vec<_> = original
                    .data
                    .iter()
                    .filter(|(key, _)| key != "bitmap.link" && key != pixel_keep::DATA_KEY)
                    .cloned()
                    .collect();
                let style_source_size = if style_fill.is_some() {
                    bitmap_paint_bounds::source_size(original)
                } else {
                    bitmap_paint_bounds::stored_source_size(&original.data)
                };
                if let Some(source_size) = style_source_size {
                    let bounds = if style_fill.is_some() {
                        bitmap_paint_bounds::picture_style_bounds(
                            original,
                            &self.pi,
                            self.size_px,
                            pi.origin,
                        )
                    } else {
                        bitmap_paint_bounds::style_source_bounds(pi)
                            .map(|bounds| bounds.map(f64::from))
                    };
                    bitmap_paint_bounds::update_after_style(&mut data, source_size, bounds);
                } else {
                    bitmap_paint_bounds::update_after_edit(&mut data, &image);
                }
                bitmap_layer_kind::update(&mut data, pi);
                bitmap_layer_appearance::write_object_style(&mut data, pi.bitmap_object_style)?;
                if let Some(fill) = style_fill {
                    bitmap_layer_appearance::set_styled_fill(&mut data, fill);
                    if composite.is_some() {
                        bitmap_layer_appearance::mark_document_style_units(&mut data);
                    }
                } else if let (None, Some(saved), [layer]) = (
                    pi.bitmap_object_style,
                    bitmap_layer_appearance::styled_fill(original),
                    pi.layers.as_slice(),
                ) {
                    let fill = layer.style.map_or(1.0, |style| style.fill_opacity);
                    if fill != saved as f32 {
                        bitmap_layer_appearance::set_styled_fill(&mut data, f64::from(fill));
                    }
                }
                if let Some(layers) = layers {
                    data.push((pixel_keep::DATA_KEY.into(), layers));
                }
                pixel_keep::update_mask_properties(&mut data, pi);
                if data != original.data {
                    commands.push(Command::SetObjectData {
                        shape: self.shape,
                        data,
                    });
                }
                if style_fill.is_some()
                    && image.as_raw().len() <= tracedraw_core::bytes::HANDOFF_BUDGET
                {
                    tracedraw_core::bytes::offer_pixels(
                        &png,
                        width_px,
                        height_px,
                        image.into_owned().into_raw(),
                    );
                }
                Some(commands)
            }
            Some((layer, name)) => {
                let mut shape = Shape::new(self.shape, kind);
                shape.stroke = None;
                shape.name = Some(name.clone());
                bitmap_layer_kind::update(&mut shape.data, pi);
                if let Some(layers) = layers {
                    shape.data.push((pixel_keep::DATA_KEY.into(), layers));
                }
                pixel_keep::update_mask_properties(&mut shape.data, pi);
                Some(vec![Command::AddShape {
                    layer: *layer,
                    shape,
                }])
            }
        }
    }

    pub(super) fn commit(self, app: &mut App) {
        let Some(commands) = self.commands(app.doc(), &self.pi, None, None) else {
            app.status = tr("pixel.status.unreadable");
            return;
        };
        let result = match commands.as_slice() {
            [] => return,
            [command @ Command::DeleteShapes { .. }] => {
                if !self
                    .text_step
                    .is_some_and(|step| app.engine.withdraw_step(step))
                {
                    app.run(command.clone());
                }
                app.selection.clear();
                return;
            }
            [command @ Command::AddShape { .. }] => app.engine.run(command),
            _ if self.text_step.is_some() && app.engine.last_step_id() == self.text_step => {
                app.engine.amend_batch("Add Text", &commands)
            }
            _ => app.engine.run_batch(LABEL, &commands),
        };
        if let Err(error) = result {
            app.status = error.to_string();
            return;
        }
        let key = (app.engine.instance(), self.shape);
        let saved = app.engine.shared_document();
        let source = saved.find_shape(self.shape).and_then(|shape| {
            let ShapeKind::Bitmap { png, .. } = &shape.kind else {
                return None;
            };
            let (_, data) = shape
                .data
                .iter()
                .find(|(key, _)| key == pixel_keep::DATA_KEY)?;
            Some((png, data))
        });
        if let Some((png, data)) = source {
            app.bitmap_kept.keep(key, png, data, self.pi.into_pixels());
        } else {
            app.bitmap_kept.forget(key);
        }
        if self.draft.is_some() {
            app.select(vec![self.shape]);
        }
        app.status = tr("pixel.status.finished");
    }
}

fn has_layer_pixels(pi: &PixelImage) -> bool {
    pi.layers.iter().enumerate().any(|(i, _)| {
        pi.layer_pixels(i)
            .is_some_and(|img| img.pixels().any(|p| p[3] > 0))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixel_edit::PixelTool;
    use image::{GrayImage, Luma, Rgba, RgbaImage};

    fn picture() -> (App, ShapeId) {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let img = RgbaImage::from_pixel(20, 10, Rgba([30, 70, 110, 255]));
        assert!(app.insert_bitmap_picture(img, None));
        let shape = app.selection[0];
        assert!(app.open_bitmap_pixel_target(shape));
        (app, shape)
    }

    #[test]
    fn bitmap_style_preserves_source_dimensions_and_selection_edges() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let color = Rgba([30, 70, 110, 255]);
        assert!(app.insert_bitmap_picture(RgbaImage::from_pixel(2, 2, color), None));
        let id = app.selection[0];
        let initial = app.selection_bounds().expect("original selection");
        let snapshot = BitmapBackup::layer_style_picture(&app, id).expect("original picture");
        let mut styled = snapshot.pixels().clone();
        styled.img = RgbaImage::from_pixel(16, 16, color);
        styled.expand_canvas(6, 6, 6, 6, 3).expect("effect padding");
        let mut style = crate::pixel_style::LayerStyle::default();
        style.stroke.on = true;
        style.stroke.at = crate::pixel_style::StrokeAt::Outside;
        style.stroke.size = 3.0;
        style.stroke.opacity = 1.0;
        styled.layers[0].style = Some(style);
        let flattened = styled
            .composite_bitmap_region([0, 0, 28, 28], None)
            .expect("effect");
        assert!(flattened.get_pixel(5, 14)[3] > 0);
        let commands = snapshot
            .resampled((16, 16))
            .layer_style_commands_with_composite(app.doc(), &styled, 1.0, &flattened, None)
            .expect("style commands");
        app.engine
            .run_batch("Set Effects", &commands)
            .expect("apply effect");
        let check = |app: &App| {
            let shape = app.doc().find_shape(id).expect("styled picture");
            assert_eq!(bitmap_paint_bounds::source_size(shape), Some((2, 2)));
            assert!(bitmap_layer_appearance::style_uses_document_units(shape));
            let source = bitmap_paint_bounds::local_bounds(shape).expect("source bounds");
            assert!((source.x0 - initial.x0).abs() < 1e-10);
            assert!((source.y0 - initial.y0).abs() < 1e-10);
            assert!((source.x1 - initial.x1).abs() < 1e-10);
            assert!((source.y1 - initial.y1).abs() < 1e-10);
            let ShapeKind::Bitmap { rect, png, .. } = &shape.kind else {
                panic!("expected bitmap");
            };
            assert!(rect.x0 < source.x0 && rect.x1 > source.x1);
            let decoded = bitmap_fx::decode(png).expect("flattened bitmap");
            assert_eq!(decoded.dimensions(), (28, 28));
            assert!(decoded.get_pixel(5, 14)[3] > 0);
        };
        check(&app);
        app.undo();
        assert_eq!(app.selection_bounds(), Some(initial));
        assert!(bitmap_paint_bounds::local_bounds(
            app.doc().find_shape(id).expect("original picture")
        )
        .is_none());
        app.redo();
        check(&app);

        let mut saved = Vec::new();
        app.doc()
            .write_tdraw_version(&mut saved, tracedraw_core::document::TDRAW_FORMAT_VERSION)
            .expect("save style");
        let restored = Document::from_tdraw_bytes(&saved).expect("restore style");
        let mut reopened = App::headless();
        reopened.open_document(restored, None);
        check(&reopened);
    }

    #[test]
    fn bitmap_mask_properties_match_live_preview_saved_pixels_and_history() {
        use crate::new_document::{self, NewDocState};
        use tracedraw_core::BitmapMaskProperties;

        let mut app = App::headless();
        let mut state = NewDocState::from_settings(&app.settings.new_document, "Bitmap".into());
        state.editor = crate::app::EditorKind::Bitmap;
        state.bitmap_white_background = false;
        new_document::create(&mut app, &state);
        assert!(app.insert_bitmap_picture(
            RgbaImage::from_pixel(20, 10, Rgba([30, 70, 110, 255])),
            None
        ));
        let id = app.selection[0];
        assert!(app.open_bitmap_pixel_target(id));
        assert!(app
            .pixel_edit
            .as_mut()
            .expect("picture")
            .apply_all(true, |pixels| {
                let raw = GrayImage::from_fn(20, 10, |x, _| Luma([if x < 10 { 0 } else { 255 }]));
                pixels.layers.get_mut(pixels.active)?.mask = Some(raw);
                Some([0, 0, 20, 10])
            }));
        let values = BitmapMaskProperties {
            density: 50,
            inverted: true,
            ..BitmapMaskProperties::default()
        };
        assert!(app.set_bitmap_picture_mask_properties(id, values));
        let live_alpha = |app: &App| {
            let editor = app.pixel_edit.as_ref().expect("picture");
            let live = editor.live_bitmap_pixels().expect("preview pixels");
            (live.get_pixel(2, 3)[3], live.get_pixel(17, 3)[3])
        };
        assert_eq!(live_alpha(&app), (255, 127));
        app.pixel_edit.as_mut().expect("picture").undo();
        assert_eq!(live_alpha(&app), (0, 255));
        app.pixel_edit.as_mut().expect("picture").redo();
        assert_eq!(live_alpha(&app), (255, 127));
        app.finish_bitmap_workspace_edit();
        assert_eq!(app.bitmap_picture_mask_properties(id), Some(values));
        let shape = app.doc().find_shape(id).expect("original shape");
        let ShapeKind::Bitmap { png, .. } = &shape.kind else {
            panic!("expected bitmap");
        };
        let png = bitmap_fx::decode(png).expect("flattened pixels");
        assert_eq!(
            (png.get_pixel(2, 3)[3], png.get_pixel(17, 3)[3]),
            (255, 127)
        );
        let mut archive = Vec::new();
        app.doc()
            .write_tdraw_version(&mut archive, tracedraw_core::document::TDRAW_FORMAT_VERSION)
            .expect("save mask");
        let document = Document::from_tdraw_bytes(&archive).expect("reopen mask");
        let mut reopened = App::headless();
        reopened.open_document(document, None);
        assert_eq!(reopened.bitmap_picture_mask_properties(id), Some(values));
        assert!(reopened.open_bitmap_pixel_target(id));
        let edit = reopened.pixel_edit.as_ref().expect("editable picture");
        let mask = edit.pi.layers[edit.pi.active]
            .mask
            .as_ref()
            .expect("raw mask");
        assert_eq!(
            (mask.get_pixel(2, 3)[0], mask.get_pixel(17, 3)[0]),
            (0, 255)
        );
        assert_eq!(live_alpha(&reopened), (255, 127));
    }

    #[test]
    fn bitmap_backup_preserves_cropped_layer_pixels_masks_and_text_origins() {
        let (mut app, id) = picture();
        let edit = app.pixel_edit.as_mut().expect("picture");
        assert!(edit.apply_all(true, |pi| {
            pi.origin = (4, -3);
            pi.img = RgbaImage::from_pixel(8, 6, Rgba([3, 5, 7, 255]));
            pi.add_layer("Caption");
            pi.img.put_pixel(2, 1, Rgba([19, 101, 37, 255]));
            let layer = pi.layers.get_mut(pi.active)?;
            layer.text = Some(crate::pixel_text::PixelText {
                text: "Caption".into(),
                at: (8.0, 2.0),
                ..Default::default()
            });
            layer.mask = Some(GrayImage::from_pixel(8, 6, Luma([151])));
            layer.visible = false;
            Some([0, 0, 8, 6])
        }));
        let snap = edit.bitmap_backup_snapshot().expect("edited revision");
        assert!(Arc::ptr_eq(&snap.pi.pixels, &edit.pi.pixels));
        let revision = edit.bitmap_backup_revision();
        edit.pi.layers[1].opacity = 0.75;
        assert_ne!(edit.bitmap_backup_revision(), revision);
        edit.pi.layers[1].opacity = 1.0;
        let original = app.engine.shared_document();
        let before = app.engine.revision();
        let worker = std::thread::spawn(move || snap.document(&original).expect("backup"));
        let edit = app.pixel_edit.as_mut().expect("still open");
        edit.undo();
        assert_eq!(edit.pi.img.dimensions(), (20, 10));
        edit.redo();
        assert_eq!(edit.pi.layers[1].text.as_ref().unwrap().at, (8.0, 2.0));
        assert_eq!(before, app.engine.revision());
        app.finish_bitmap_workspace_edit();
        let saved = app.doc().find_shape(id).unwrap();
        let backup = worker.join().unwrap();
        let recovered = backup.find_shape(id).unwrap();
        assert_eq!(saved, recovered);
        let ShapeKind::Bitmap { png, rect, .. } = &saved.kind else {
            panic!("bitmap")
        };
        let (stack, active) = pixel_keep::load(
            &saved
                .data
                .iter()
                .find(|(k, _)| k == pixel_keep::DATA_KEY)
                .unwrap()
                .1,
            png,
        )
        .unwrap();
        assert_eq!(active, 1);
        assert!(!stack[1].visible);
        assert_eq!(stack[1].text.as_ref().unwrap().at, (4.0, 5.0));
        assert_eq!(stack[1].mask.as_ref().unwrap().get_pixel(2, 1)[0], 151);
        assert_eq!(stack[1].img.get_pixel(2, 1), &Rgba([19, 101, 37, 255]));
        assert!(rect.width() > 0.0 && rect.height() > 0.0);
        assert!(app.open_bitmap_pixel_target(id));
        assert_eq!(
            app.pixel_edit.as_ref().unwrap().pi.layers[1]
                .text
                .as_ref()
                .unwrap()
                .at,
            (4.0, 5.0)
        );
    }

    #[test]
    fn bitmap_backup_keeps_faint_draft_pixels_and_hidden_layers() {
        for hidden in [false, true] {
            let mut app = App::headless();
            app.open_bitmap_editor();
            let rect = Rect::new(10.0, 12.0, 18.0, 18.0);
            let layer = app.active_layer().unwrap();
            let id = app.engine.new_shape_id();
            app.start_bitmap_canvas(
                id,
                rect,
                (8, 6),
                BitmapCanvas::Draft(layer),
                PixelTool::Brush,
            );
            let edit = app.pixel_edit.as_mut().unwrap();
            assert!(edit.apply_all(true, |pi| {
                if hidden {
                    pi.add_layer("Hidden");
                }
                pi.img.put_pixel(3, 2, Rgba([120, 45, 90, 1]));
                if hidden {
                    pi.layers.get_mut(pi.active)?.visible = false;
                }
                Some([3, 2, 4, 3])
            }));
            let recovery = edit
                .bitmap_backup_snapshot()
                .unwrap()
                .document(app.doc())
                .unwrap();
            app.finish_bitmap_workspace_edit();
            let saved = app.doc().find_shape(id).unwrap();
            let recovered = recovery.find_shape(id).unwrap();
            assert_eq!(saved.kind, recovered.kind);
            assert_eq!(saved.data, recovered.data);
            let ShapeKind::Bitmap {
                rect: bounds, png, ..
            } = &saved.kind
            else {
                panic!("bitmap")
            };
            if hidden {
                assert_eq!(*bounds, rect);
                let (stack, _) = pixel_keep::load(
                    &saved
                        .data
                        .iter()
                        .find(|(k, _)| k == pixel_keep::DATA_KEY)
                        .unwrap()
                        .1,
                    png,
                )
                .unwrap();
                assert!(!stack[1].visible);
                assert_eq!(stack[1].img.get_pixel(3, 2)[3], 1);
            } else {
                assert_eq!(*bounds, Rect::new(13.0, 15.0, 14.0, 16.0));
                let bytes = bitmap_fx::decode(png).unwrap();
                assert_eq!(bytes.dimensions(), (1, 1));
                assert_eq!(*bytes.get_pixel(0, 0), Rgba([120, 45, 90, 1]));
            }
        }
    }

    #[test]
    fn bitmap_backup_while_typing_handles_empty_text_and_keeps_the_live_editor_open() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        assert!(app.start_bitmap_text(Point::new(3.0, 6.0)));
        let text_step = app.engine.last_step_id().unwrap();
        let edit = app.pixel_edit.as_ref().unwrap();
        let id = edit.shape;
        let empty = edit
            .bitmap_backup_snapshot()
            .unwrap()
            .document(app.doc())
            .unwrap();
        assert!(empty.find_shape(id).is_none());
        let edit = app.pixel_edit.as_mut().unwrap();
        assert!(edit.text_edit.is_some());
        edit.change_text(|t| t.text = "Watercolour".into());
        let live = edit
            .bitmap_backup_snapshot()
            .unwrap()
            .document(app.doc())
            .unwrap();
        app.finish_bitmap_workspace_edit();
        let finished = app.doc().find_shape(id).unwrap();
        assert_eq!(finished, live.find_shape(id).unwrap());
        assert_eq!(app.engine.last_step_id(), Some(text_step));
        app.undo();
        assert!(app.doc().find_shape(id).is_none());
    }
}
