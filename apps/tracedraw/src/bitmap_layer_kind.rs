//! Layer kinds for documents open in the bitmap workspace.

use crate::app::{App, EditorKind};
use crate::bitmap_layer_locks::{self, Lock};
use crate::i18n::tr;
use crate::pixel_edit::{BrushOpts, MergeMode, PixelImage, PixelLayer};
use crate::pixel_edit_app::PixelEdit;
use tracedraw_core::{Command, Layer, LayerId, Point, Rect, Shape, ShapeId, ShapeKind};

/// Kinds in the bitmap workspace's layer filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Pixels,
    Adjustment,
    Text,
    Shape,
    Embedded,
}

impl Kind {
    pub(crate) fn bit(self) -> u8 {
        1 << self as u8
    }
}

pub(crate) const KIND_KEY: &str = "bitmap.layer_kinds";
const EMBEDDED_KEY: &str = "bitmap.embedded";

/// The primary kind of a document layer. A compound bitmap may also contain
/// other kinds, tested by `matches`.
pub(crate) fn kind(shape: &Shape) -> Kind {
    match &shape.kind {
        ShapeKind::Text { .. } => Kind::Text,
        ShapeKind::Bitmap { .. } if tracedraw_render::is_bitmap_adjustment(shape) => {
            Kind::Adjustment
        }
        ShapeKind::Bitmap { .. } if is_embedded(shape) => Kind::Embedded,
        ShapeKind::Bitmap { .. } => {
            let kinds = saved_kinds(shape);
            [Kind::Adjustment, Kind::Text, Kind::Shape]
                .into_iter()
                .find(|kind| kinds == kind.bit())
                .unwrap_or(Kind::Pixels)
        }
        _ => Kind::Shape,
    }
}

/// Legacy text and adjustment layers have no index. Read their descriptors
/// without decoding the PNGs or constructing per-layer strings.
fn saved_kinds(shape: &Shape) -> u8 {
    if let Some((_, value)) = shape.data.iter().find(|(key, _)| key == KIND_KEY) {
        return value.parse::<u8>().unwrap_or(Kind::Pixels.bit());
    }
    shape
        .data
        .iter()
        .find(|(key, _)| key == crate::pixel_keep::DATA_KEY)
        .map_or(Kind::Pixels.bit(), |(_, value)| {
            crate::pixel_keep::saved_kinds(value).unwrap_or(Kind::Pixels.bit())
        })
}

pub(crate) fn matches(shape: &Shape, filter: Kind) -> bool {
    match &shape.kind {
        ShapeKind::Bitmap { .. } if tracedraw_render::is_bitmap_adjustment(shape) => {
            filter == Kind::Adjustment
        }
        ShapeKind::Bitmap { .. } if !is_embedded(shape) => saved_kinds(shape) & filter.bit() != 0,
        _ => kind(shape) == filter,
    }
}

pub(crate) fn pixel_kind(layer: &PixelLayer) -> Kind {
    if layer.adjust.is_some() {
        Kind::Adjustment
    } else if layer.text.is_some() {
        Kind::Text
    } else if layer.bitmap_shape {
        Kind::Shape
    } else {
        Kind::Pixels
    }
}

pub(crate) fn matches_image(pi: &PixelImage, filter: Kind) -> bool {
    pi.layers.iter().any(|layer| pixel_kind(layer) == filter)
}

/// A single shape layer uses the cropped bitmap and its kind flag.
/// Compound pictures keep each kind in the saved layer stack.
pub(crate) fn restore_single_shape(shape: &Shape, pi: &mut PixelImage) {
    if !shape
        .data
        .iter()
        .any(|(key, value)| key == KIND_KEY && value.parse::<u8>() == Ok(Kind::Shape.bit()))
    {
        return;
    }
    if let [layer] = pi.layers.as_mut_slice() {
        layer.bitmap_shape = true;
        layer.name = shape.name.clone().unwrap_or_else(|| tr("pixel.tool.shape"));
    }
}

/// Draw onto a dedicated shape layer, so painting underneath remains editable.
pub(crate) fn draw_shape_layer(
    pe: &mut PixelEdit,
    start: (f32, f32),
    end: (f32, f32),
    options: &BrushOpts,
) -> bool {
    if pe.pi.active_lock_box()
        || pe.bitmap_locked(Lock::Pixels)
        || pe.bitmap_locked(Lock::Transparency)
    {
        return false;
    }
    let name = tr("pixel.tool.shape");
    pe.apply_all(false, |pi| {
        let can_use_active = pi.layers.get(pi.active).is_some_and(|layer| {
            pixel_kind(layer) == Kind::Pixels
                && layer.visible
                && layer.opacity == 1.0
                && layer.merge == MergeMode::Normal
                && layer.mask.is_none()
                && !layer.clip
                && layer.shown_style().is_none()
                && !pi.img.pixels().any(|pixel| pixel[3] != 0)
        });
        if !can_use_active {
            pi.add_layer(name.clone());
        }
        let area = crate::pixel_paint::draw_shape(pi, start, end, options)?;
        if let Some(layer) = pi.layers.get_mut(pi.active) {
            layer.name = name;
            layer.bitmap_shape = true;
        }
        Some(area)
    })
}

pub(crate) fn update(data: &mut Vec<(String, String)>, pi: &PixelImage) {
    let kinds = pi
        .layers
        .iter()
        .fold(0, |mask, layer| mask | pixel_kind(layer).bit());
    data.retain(|(key, _)| key != KIND_KEY);
    if kinds != Kind::Pixels.bit() || pi.is_layered() {
        data.push((KIND_KEY.into(), kinds.to_string()));
    }
}

pub(crate) fn is_embedded(shape: &Shape) -> bool {
    matches!(shape.kind, ShapeKind::Bitmap { .. })
        && shape
            .data
            .iter()
            .any(|(key, value)| key == EMBEDDED_KEY && value == "1")
}

/// An embedded layer keeps its original PNG at source resolution. The
/// existing object transform controls its on-page size and orientation.
pub(crate) fn place_embedded(
    app: &mut App,
    image: crate::ops::PreparedImage,
    name: String,
    center: Point,
    layer: LayerId,
) -> bool {
    image.remember_bitmap_bounds();
    let scale = 25.4 / crate::image_dpi::DEFAULT_DPI;
    let half_width = f64::from(image.width) * scale / 2.0;
    let half_height = f64::from(image.height) * scale / 2.0;
    let rect = Rect::new(
        center.x - half_width,
        center.y - half_height,
        center.x + half_width,
        center.y + half_height,
    );
    let id = app.engine.new_shape_id();
    let mut shape = Shape::new(
        id,
        ShapeKind::Bitmap {
            rect,
            width_px: image.width,
            height_px: image.height,
            png: image.png,
            fx: None,
        },
    );
    shape.stroke = None;
    shape.name = Some(name);
    shape.data.push((EMBEDDED_KEY.into(), "1".into()));
    if let Err(error) = app.engine.run(&Command::AddShape { layer, shape }) {
        app.status = error.to_string();
        return false;
    }
    app.select(vec![id]);
    true
}

#[cfg(test)]
impl App {
    pub(crate) fn can_add_bitmap_adjustment(&self) -> bool {
        if self.editor != EditorKind::Bitmap {
            return false;
        }
        if self.bitmap_object_mode() {
            return matches!(self.selection.as_slice(), [id] if self.can_edit_bitmap(*id)
                && !self.bitmap_layer_is_locked(*id, Lock::Pixels)
                && !self.bitmap_layer_is_locked(*id, Lock::Transparency));
        }
        self.pixel_edit
            .as_ref()
            .is_some_and(|pe| !pe.bitmap_components_locked())
    }

    /// Keep the current picture unchanged and run an effect on its lower layers.
    pub(crate) fn add_bitmap_adjustment(&mut self, id: &str) -> bool {
        if !self.can_add_bitmap_adjustment()
            || crate::fx::spec(id).is_none()
            || !self.ensure_bitmap_pixel_target()
        {
            return false;
        }
        let Some(pe) = self.pixel_edit.as_mut() else {
            return false;
        };
        let effect = crate::fx::new_effect(id);
        let name = tr(&format!("fx.{id}"));
        if !pe.apply_all(true, |pi| {
            let (w, h) = pi.img.dimensions();
            pi.add_adjustment_layer(name, effect);
            Some([0, 0, w, h])
        }) {
            return false;
        }
        pe.effect = None;
        self.open_docker(crate::app::DockerTab::PixelEffects);
        true
    }
}

impl App {
    pub(crate) fn import_embedded_bitmaps(&mut self) {
        if self.editor != EditorKind::Bitmap {
            return;
        }
        let target = (self.engine.instance(), self.page);
        crate::files::Dialog::new()
            .set_title(crate::files::Dialog::command_title(
                "bitmap.layers.place_embedded",
            ))
            .add_filter(tr("file.images"), crate::app::PICTURE_EXTENSIONS)
            .pick_files(self, move |app, paths| {
                if target != (app.engine.instance(), app.page) {
                    return;
                }
                for path in paths {
                    let name = path
                        .file_stem()
                        .filter(|name| !name.is_empty())
                        .map_or_else(
                            || tr("bitmap.filter.embedded"),
                            |name| name.to_string_lossy().into_owned(),
                        );
                    match crate::files::open_image(&path).and_then(crate::files::rgba8_of) {
                        Ok(img) => {
                            if !app.insert_embedded_bitmap(img, None, name) {
                                app.status = tr("pixel.status.unreadable");
                            }
                        }
                        Err(e) => {
                            app.status = crate::i18n::trf("status.import_failed", &[("e", &e)])
                        }
                    }
                }
            });
    }

    /// Make an embedded layer editable with pixel tools, as one document command.
    pub(crate) fn rasterize_bitmap_layer(&mut self, id: ShapeId) -> bool {
        if !self.can_rasterize_bitmap_layer(id) {
            return false;
        }
        let Some(shape) = self.doc().find_shape(id) else {
            return false;
        };
        let mut data = shape.data.clone();
        data.retain(|(key, _)| key != EMBEDDED_KEY);
        if let Err(error) = self.engine.run(&Command::SetObjectData { shape: id, data }) {
            self.status = error.to_string();
            return false;
        }
        true
    }

    pub(crate) fn can_rasterize_bitmap_layer(&self, id: ShapeId) -> bool {
        if self.editor != EditorKind::Bitmap {
            return false;
        }
        let Ok((layer, shape)) = self.doc().shape(id) else {
            return false;
        };
        can_rasterize(layer, shape) && self.page_layers().iter().any(|shown| shown.id == layer.id)
    }
}

pub(crate) fn can_rasterize(layer: &Layer, shape: &Shape) -> bool {
    !layer.locked
        && layer.visible
        && !shape.locked
        && shape.visible
        && !bitmap_layer_locks::is_set(shape, Lock::Pixels)
        && is_embedded(shape)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixel_edit::PixelTool;
    use crate::pixel_edit_app::pixel_release;
    use image::{Rgba, RgbaImage};
    use tracedraw_core::{Affine, Document, Vec2};

    fn standalone() -> App {
        let mut app = App::headless();
        app.open_bitmap_editor();
        app
    }

    fn insert_picture(app: &mut App, image: &RgbaImage) -> ShapeId {
        assert!(app.insert_bitmap_picture(image.clone(), None));
        *app.selection.first().expect("selected picture")
    }

    fn round_trip(app: &mut App) {
        let mut packed = Vec::new();
        app.doc()
            .write_tdraw_version(&mut packed, tracedraw_core::document::TDRAW_FORMAT_VERSION)
            .expect("save drawing");
        app.engine
            .replace(Document::from_tdraw_bytes(&packed).expect("reload drawing"));
    }

    #[test]
    fn bitmap_adjustment_respects_layer_locks_before_opening_or_editing_a_picture() {
        let mut app = standalone();
        assert!(!app.can_add_bitmap_adjustment());
        let original = RgbaImage::from_pixel(8, 6, Rgba([70, 110, 130, 160]));
        let id = insert_picture(&mut app, &original);

        for lock in [Lock::Pixels, Lock::Transparency] {
            assert!(bitmap_layer_locks::set(&mut app, id, lock, true));
            let revision = app.engine.revision();
            assert!(!app.can_add_bitmap_adjustment());
            assert!(!app.add_bitmap_adjustment("gamma"));
            assert!(app.bitmap_object_mode());
            assert_eq!(app.selection, vec![id]);
            assert_eq!(app.engine.revision(), revision);

            assert!(app.open_bitmap_pixel_target(id));
            assert!(!app.can_add_bitmap_adjustment());
            assert!(!app.add_bitmap_adjustment("gamma"));
            let pe = app.pixel_edit.as_ref().expect("locked picture");
            assert!(!pe.changed);
            assert_eq!(pe.pi.layers.len(), 1);
            assert_eq!(pe.pi.img, original);
            app.finish_bitmap_workspace_edit();
            app.ensure_bitmap_editor();
            assert!(bitmap_layer_locks::set(&mut app, id, lock, false));
            app.select(vec![id]);
        }

        assert!(bitmap_layer_locks::set(&mut app, id, Lock::Position, true));
        assert!(app.can_add_bitmap_adjustment());
        assert!(!app.add_bitmap_adjustment("unknown-effect"));
        assert!(app.bitmap_object_mode());
        assert!(app.add_bitmap_adjustment("gamma"));
        assert!(app.can_add_bitmap_adjustment());
        let pe = app.pixel_edit.as_ref().expect("adjustment session");
        assert_eq!(pe.pi.layer_pixels(0), Some(&original));
        assert_eq!(pixel_kind(&pe.pi.layers[pe.pi.active]), Kind::Adjustment);
    }

    #[test]
    fn bitmap_layer_kinds_follow_drawing_typing_adjustments_and_native_save() {
        let mut app = standalone();
        let original = RgbaImage::from_pixel(24, 18, Rgba([64, 96, 128, 255]));
        let id = insert_picture(&mut app, &original);
        let photo = app.doc().find_shape(id).expect("pixel layer");
        assert_eq!(kind(photo), Kind::Pixels);
        assert!(!matches(photo, Kind::Adjustment));

        assert!(app.add_bitmap_adjustment("gamma"));
        let pe = app.pixel_edit.as_mut().expect("adjustment session");
        assert_eq!(pixel_kind(&pe.pi.layers[pe.pi.active]), Kind::Adjustment);
        let before = pe.pi.composite();
        pe.remember();
        let active = pe.pi.active;
        pe.pi.layers[active]
            .adjust
            .as_mut()
            .expect("effect")
            .params
            .insert("gamma".into(), 2.0);
        assert_ne!(pe.pi.composite(), before);
        assert_eq!(pe.pi.layer_pixels(0), Some(&original));

        pe.tool = PixelTool::Shape;
        pe.opts.color = [200, 10, 20, 255];
        pe.drag_from = Some((1.0, 1.0));
        pe.drag_to = Some((5.0, 6.0));
        pixel_release(pe, egui::Modifiers::NONE);
        assert_eq!(pixel_kind(&pe.pi.layers[pe.pi.active]), Kind::Shape);
        assert_eq!(pixel_kind(&pe.pi.layers[1]), Kind::Adjustment);
        pe.undo();
        assert!(!matches_image(&pe.pi, Kind::Shape));
        pe.redo();
        assert!(matches_image(&pe.pi, Kind::Shape));
        pe.start_text(6.0, 10.0);
        pe.change_text(|text| text.text = "Label".into());
        pe.end_text();
        for filter in [Kind::Pixels, Kind::Adjustment, Kind::Text, Kind::Shape] {
            assert!(matches_image(&pe.pi, filter), "missing live {filter:?}");
        }
        app.finish_bitmap_workspace_edit();
        round_trip(&mut app);

        let photo = app.doc().find_shape(id).expect("reopened picture");
        for filter in [Kind::Pixels, Kind::Adjustment, Kind::Text, Kind::Shape] {
            assert!(matches(photo, filter), "missing saved {filter:?}");
        }
        assert!(!matches(photo, Kind::Embedded));
        let mut legacy = photo.clone();
        legacy.data.retain(|(key, _)| key != KIND_KEY);
        assert!(matches(&legacy, Kind::Text) && matches(&legacy, Kind::Adjustment));
        assert!(app.open_bitmap_pixel_target(id));
        let pe = app.pixel_edit.as_ref().expect("restored edit session");
        assert_eq!(pe.pi.layer_pixels(0), Some(&original));
        assert_eq!(
            pe.pi.layers[1].adjust.as_ref().unwrap().params.get("gamma"),
            Some(&2.0)
        );
        assert_eq!(
            pe.active_text().map(|text| text.text.as_str()),
            Some("Label")
        );
    }

    #[test]
    fn bitmap_layer_kinds_keep_a_standalone_shape_cropped_and_rasterize_painting() {
        let mut app = standalone();
        assert!(app.begin_bitmap_drawing(app.page_rect().center(), PixelTool::Shape));
        let pe = app.pixel_edit.as_mut().expect("shape draft");
        pe.tool = PixelTool::Shape;
        pe.opts.color = [20, 200, 10, 255];
        pe.drag_from = Some((15.0, 15.0));
        pe.drag_to = Some((30.0, 25.0));
        pixel_release(pe, egui::Modifiers::NONE);
        assert!(matches_image(&pe.pi, Kind::Shape));
        app.finish_bitmap_workspace_edit();
        let id = *app.selection.first().expect("selected shape");
        round_trip(&mut app);
        let shape = app.doc().find_shape(id).expect("shape layer");
        assert_eq!(kind(shape), Kind::Shape);
        assert!(!matches(shape, Kind::Pixels));
        let ShapeKind::Bitmap {
            width_px,
            height_px,
            ..
        } = &shape.kind
        else {
            panic!("shape bitmap");
        };
        assert!(
            *width_px < 20 && *height_px < 15,
            "{width_px} × {height_px}"
        );
        assert!(app.open_bitmap_pixel_target(id));
        let pe = app.pixel_edit.as_mut().expect("reopened shape");
        assert!(matches_image(&pe.pi, Kind::Shape));
        assert!(pe.apply(false, |pi| {
            pi.img.put_pixel(0, 0, Rgba([180, 10, 20, 255]));
            Some([0, 0, 1, 1])
        }));
        assert!(matches_image(&pe.pi, Kind::Pixels));
        pe.undo();
        assert!(matches_image(&pe.pi, Kind::Shape));
    }

    #[test]
    fn bitmap_layer_kinds_keep_embedded_source_and_undo_rasterizing() {
        let mut app = standalone();
        let pixels = RgbaImage::from_pixel(12, 8, Rgba([64, 96, 128, 255]));
        assert!(app.insert_embedded_bitmap(pixels.clone(), None, "Embedded picture".into()));
        let id = *app.selection.first().expect("selected embedded layer");
        assert!(!app.open_bitmap_pixel_target(id));
        let transform = Affine::translate(Vec2::new(80.0, 60.0)) * Affine::scale(2.5);
        app.run(Command::TransformShapes {
            shapes: vec![id],
            transform,
        });
        round_trip(&mut app);
        let shape = app.doc().find_shape(id).expect("embedded layer");
        assert_eq!(kind(shape), Kind::Embedded);
        assert!(!matches(shape, Kind::Pixels));
        assert_eq!(shape.transform, transform);
        let ShapeKind::Bitmap {
            png,
            width_px,
            height_px,
            ..
        } = &shape.kind
        else {
            panic!("embedded layer uses a bitmap");
        };
        assert_eq!((*width_px, *height_px), pixels.dimensions());
        assert_eq!(crate::bitmap_fx::decode(png), Some(pixels));

        assert!(app.rasterize_bitmap_layer(id));
        let rasterized = app.doc().find_shape(id).expect("rasterized layer");
        assert_eq!(kind(rasterized), Kind::Pixels);
        assert_eq!(rasterized.transform, transform);
        assert!(app.can_edit_bitmap(id));
        app.undo();
        assert!(!app.can_edit_bitmap(id));
        assert!(matches(app.doc().find_shape(id).unwrap(), Kind::Embedded));
    }
}
