//! Editing protections for layers in a standalone bitmap document.

use crate::app::{App, EditorKind};
use crate::pixel_edit::{Dirty, PixelImage};
use image::RgbaImage;
use tracedraw_core::{Command, Shape, ShapeId, ShapeKind};

const KEY: &str = "bitmap.layer_locks";
const BACKGROUND_KEY: &str = "bitmap.background_layer";
const BACKGROUND_LOCKS: u8 = Lock::Transparency.bit() | Lock::Position.bit();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lock {
    Transparency,
    Pixels,
    Position,
    Page,
    All,
}

impl Lock {
    const fn bit(self) -> u8 {
        match self {
            Self::Transparency => 1,
            Self::Pixels => 2,
            Self::Position => 4,
            Self::Page => 8,
            Self::All => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Locks(u8);

impl Locks {
    pub(crate) fn read(shape: &Shape) -> Self {
        if !matches!(shape.kind, ShapeKind::Bitmap { .. }) {
            return Self::default();
        }
        Self(
            shape
                .data
                .iter()
                .find(|(key, _)| key == KEY)
                .and_then(|(_, value)| value.parse().ok())
                .unwrap_or(0),
        )
    }

    pub(crate) const fn contains(self, lock: Lock) -> bool {
        self.0 & lock.bit() != 0
    }
}

pub(crate) fn is_background(shape: &Shape) -> bool {
    matches!(shape.kind, ShapeKind::Bitmap { .. })
        && shape.data.iter().any(|(key, _)| key == BACKGROUND_KEY)
}

pub(crate) fn mark_background(shape: &mut Shape) {
    shape.data.push((BACKGROUND_KEY.into(), "1".into()));
    write_bits(&mut shape.data, BACKGROUND_LOCKS);
}

pub(crate) fn protects_background(lock: Lock) -> bool {
    BACKGROUND_LOCKS & lock.bit() != 0
}

fn write_bits(data: &mut Vec<(String, String)>, bits: u8) {
    data.retain(|(key, _)| key != KEY);
    if bits != 0 {
        data.push((KEY.into(), bits.to_string()));
    }
}

/// Metadata for turning a background into an ordinary bitmap layer.
pub(crate) fn data_without_background(shape: &Shape) -> Option<Vec<(String, String)>> {
    if !is_background(shape) {
        return None;
    }
    let mut data = shape.data.clone();
    data.retain(|(key, _)| key != BACKGROUND_KEY);
    write_bits(&mut data, Locks::read(shape).0 & !BACKGROUND_LOCKS);
    Some(data)
}

pub(crate) fn unlock_background(app: &mut App, id: ShapeId) -> bool {
    let Ok((layer, shape)) = app.doc().shape(id) else {
        return false;
    };
    if app.editor != EditorKind::Bitmap || layer.locked || shape.locked {
        return false;
    }
    let Some(data) = data_without_background(shape) else {
        return false;
    };
    let before = app.engine.revision();
    app.run(Command::SetObjectData { shape: id, data });
    app.engine.revision() != before
}

pub(crate) fn is_set(shape: &Shape, lock: Lock) -> bool {
    if lock == Lock::All {
        shape.locked
    } else {
        Locks::read(shape).contains(lock)
    }
}

/// The layers panel commits the active pixel session before changing its locks.
pub(crate) fn set(app: &mut App, id: ShapeId, lock: Lock, enabled: bool) -> bool {
    if app.editor != EditorKind::Bitmap {
        return false;
    }
    let Ok((layer, shape)) = app.doc().shape(id) else {
        return false;
    };
    if layer.locked
        || (shape.locked && lock != Lock::All)
        || !matches!(shape.kind, ShapeKind::Bitmap { .. })
        || (protects_background(lock) && is_background(shape))
        || is_set(shape, lock) == enabled
    {
        return false;
    }
    let cmd = if lock == Lock::All {
        Command::SetLocked {
            shapes: vec![id],
            locked: enabled,
        }
    } else {
        let bits = Locks::read(shape).0;
        let bits = if enabled {
            bits | lock.bit()
        } else {
            bits & !lock.bit()
        };
        let mut data = shape.data.clone();
        write_bits(&mut data, bits);
        Command::SetObjectData { shape: id, data }
    };
    let before = app.engine.revision();
    app.run(cmd);
    app.engine.revision() != before
}

/// Restore existing alpha and prevent painting RGB into clear pixels.
pub(crate) fn keep_alpha(image: &mut RgbaImage, before: &RgbaImage, dirty: Dirty) {
    if image.dimensions() != before.dimensions() {
        return;
    }
    let [x0, y0, x1, y1] = dirty;
    for y in y0..y1.min(image.height()) {
        for x in x0..x1.min(image.width()) {
            let old = *before.get_pixel(x, y);
            let new = image.get_pixel_mut(x, y);
            if old[3] == 0 || new[3] == 0 {
                *new = old;
            } else {
                new[3] = old[3];
            }
        }
    }
}

/// Keep the original alpha of every existing layer affected by a command.
/// A canvas resize or a change in its origin would displace protected pixels.
pub(crate) fn protect_picture(image: &mut PixelImage, before: &PixelImage, dirty: Dirty) -> bool {
    if image.img.dimensions() != before.img.dimensions()
        || image.origin != before.origin
        || image.layers.len() != before.layers.len()
        || image.active != before.active
    {
        return false;
    }
    keep_alpha(&mut image.img, &before.img, dirty);
    for (index, (layer, previous)) in image.layers.iter_mut().zip(&before.layers).enumerate() {
        if index != image.active && layer.img != previous.img {
            keep_alpha(&mut layer.img, &previous.img, dirty);
        }
    }
    true
}

impl App {
    pub(crate) fn is_bitmap_background(&self, shape: &Shape) -> bool {
        self.editor == EditorKind::Bitmap && is_background(shape)
    }

    pub(crate) fn bitmap_selection_has_background(&self) -> bool {
        self.editor == EditorKind::Bitmap
            && self
                .selection
                .iter()
                .any(|&id| self.doc().find_shape(id).is_some_and(is_background))
    }

    pub(crate) fn bitmap_layer_is_locked(&self, id: ShapeId, lock: Lock) -> bool {
        self.editor == EditorKind::Bitmap
            && self
                .doc()
                .find_shape(id)
                .is_some_and(|shape| is_set(shape, lock))
    }

    pub(crate) fn bitmap_selection_is_locked(&self, lock: Lock) -> bool {
        self.editor == EditorKind::Bitmap
            && self
                .selection
                .iter()
                .any(|&id| self.bitmap_layer_is_locked(id, lock))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Drag;
    use crate::ui::pixel_cmds::PixelCmd;
    use image::Rgba;
    use tracedraw_core::{Affine, Document};

    fn picture() -> (App, ShapeId, RgbaImage) {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let mut img = RgbaImage::from_pixel(16, 12, Rgba([24, 53, 81, 160]));
        img.put_pixel(3, 3, Rgba([8, 9, 10, 0]));
        assert!(app.insert_bitmap_picture(img.clone(), Some(app.page_rect().center())));
        let &[id] = app.selection.as_slice() else {
            panic!("one imported picture");
        };
        (app, id, img)
    }

    #[test]
    fn pixel_lock_allows_selection_and_rejects_paint_and_picture_commands() {
        let (mut app, id, img) = picture();
        assert!(set(&mut app, id, Lock::Pixels, true));
        assert!(app.open_bitmap_pixel_target(id));
        assert!(PixelCmd::SelectAll.enabled(&app));
        PixelCmd::SelectAll.run(&mut app);
        assert!(PixelCmd::Copy.enabled(&app));
        for cmd in [
            PixelCmd::Fill,
            PixelCmd::FlipH,
            PixelCmd::Delete,
            PixelCmd::Paste,
        ] {
            assert!(!cmd.enabled(&app), "{}", cmd.key());
            cmd.run(&mut app);
        }
        let edit = app.pixel_edit.as_mut().expect("active picture");
        assert!(edit.pi.sel.is_some());
        edit.start_warp();
        edit.fill_light();
        assert!(edit.warp.is_none());
        assert!(!edit.lights.is_live());
        assert!(!edit.apply_all(true, |_| panic!("protected layer stack")));
        assert_eq!(edit.pi.img, img);
    }

    #[test]
    fn transparency_lock_keeps_the_move_preview_and_original_layer_in_place() {
        let (mut app, id, image) = picture();
        assert!(set(&mut app, id, Lock::Transparency, true));
        assert!(app.open_bitmap_pixel_target(id));
        let edit = app.pixel_edit.as_mut().expect("active picture");
        edit.placement.dx = 3.0;
        edit.sync_place_preview();
        assert!(edit.preview.is_none());
        edit.apply_placement(None);
        assert_eq!(edit.pi.img, image);
        assert!(!edit.apply(false, |picture| {
            picture.add_layer("New layer");
            Some([0, 0, picture.width(), picture.height()])
        }));
        assert_eq!(edit.pi.layers.len(), 1);
        assert_eq!(edit.pi.img, image);
        assert!(!edit.history.can_undo());
    }

    #[test]
    fn position_and_page_locks_protect_independent_axes_of_movement() {
        let (mut app, id, _) = picture();
        app.add_page();
        app.goto_page(0);
        app.select(vec![id]);
        let shape_transform = |app: &App| app.doc().find_shape(id).expect("picture").transform;
        let before = shape_transform(&app);
        let shift = Affine::translate((4.0, 3.0));
        assert!(set(&mut app, id, Lock::Position, true));
        app.start_move(app.page_rect().center());
        assert!(matches!(app.drag, Drag::None));
        app.transform_selection(shift);
        assert_eq!(shape_transform(&app), before);
        assert!(set(&mut app, id, Lock::Position, false));

        assert!(set(&mut app, id, Lock::Page, true));
        app.transform_selection(shift);
        assert_eq!(shape_transform(&app), shift * before);
        assert!(!app.send_selection_to_page(1, false));
        assert_eq!(app.page_index(), 0);
        assert!(set(&mut app, id, Lock::Page, false));
        assert!(app.send_selection_to_page(1, false));
        assert_eq!(app.page_index(), 1);
        assert_eq!(app.selection, [id]);
    }

    #[test]
    fn locks_round_trip_and_the_vector_picture_editor_does_not_use_them() {
        let (mut app, id, img) = picture();
        for lock in [
            Lock::Transparency,
            Lock::Pixels,
            Lock::Position,
            Lock::Page,
            Lock::All,
        ] {
            assert!(set(&mut app, id, lock, true));
        }
        app.select(vec![id]);
        assert!(app.selection.is_empty());
        assert!(!app.open_bitmap_pixel_target(id));
        app.undo();
        assert!(!app.bitmap_layer_is_locked(id, Lock::All));
        assert!(app.bitmap_layer_is_locked(id, Lock::Pixels));
        let (key, value) = crate::documents::BITMAP_EDITOR_DATA;
        let mut doc = app.doc().clone();
        doc.data.push((key.to_owned(), value.to_owned()));
        let mut bytes = Vec::new();
        doc.write_tdraw_version(&mut bytes, tracedraw_core::document::TDRAW_FORMAT_VERSION)
            .expect("save drawing");
        let mut restored = App::headless();
        let doc = Document::from_tdraw_bytes(&bytes).expect("read drawing");
        let mut vector_doc = doc.clone();
        vector_doc.data.retain(|(k, _)| k != key);
        restored.open_document(doc, None);
        assert_eq!(restored.editor, EditorKind::Bitmap);
        assert!(restored.open_bitmap_pixel_target(id));
        let edit = restored
            .pixel_edit
            .as_ref()
            .expect("bitmap picture session");
        for lock in [Lock::Transparency, Lock::Pixels, Lock::Position, Lock::Page] {
            assert!(edit.bitmap_locked(lock));
        }

        restored.open_document(vector_doc, None);
        assert_eq!(restored.editor, EditorKind::Vector);
        restored.edit_bitmap_inside(id);
        let edit = restored.pixel_edit.as_mut().expect("vector picture dialog");
        assert!(!edit.bitmap_locked(Lock::Pixels));
        assert!(edit.apply(false, |pi| {
            pi.img.put_pixel(3, 3, Rgba([255, 0, 0, 255]));
            Some([3, 3, 4, 4])
        }));
        assert_ne!(edit.pi.img, img);
    }
}
