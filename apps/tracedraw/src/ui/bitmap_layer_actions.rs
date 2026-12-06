//! Document commands for the standalone bitmap workspace's picture layers.

use crate::app::{App, EditorKind};
use crate::i18n::tr;
use tracedraw_core::{Command, LayerId, Shape, ShapeId, ShapeKind};

/// A clear layer has a page-sized bitmap but takes no canvas pick hits.
pub(crate) const BLANK_LAYER_KEY: &str = "bitmap.blank_layer";

pub(super) fn unlocked(app: &App, id: ShapeId) -> Option<(LayerId, &Shape)> {
    if app.editor != EditorKind::Bitmap {
        return None;
    }
    let (layer, index) = app.doc().locate(id).ok()?;
    let layer = app
        .page_layers()
        .into_iter()
        .find(|l| l.id == layer && !l.locked)?;
    let shape = layer.shapes.get(index)?;
    (!shape.locked && matches!(shape.kind, ShapeKind::Bitmap { .. })).then_some((layer.id, shape))
}

pub(super) fn editable(app: &App, id: ShapeId) -> Option<(LayerId, &Shape)> {
    unlocked(app, id).filter(|(_, shape)| !crate::bitmap_layer_locks::is_background(shape))
}

pub(super) fn rename(app: &mut App, id: ShapeId, name: String) -> bool {
    let Some((_, shape)) = editable(app, id) else {
        return false;
    };
    let name = name.trim();
    let name = (!name.is_empty()).then(|| name.to_owned());
    if shape.name == name {
        return false;
    }
    app.run(Command::SetShapeName { shape: id, name });
    true
}

/// Copy the pixels already stored on the document object. The caller
/// commits any pixel session before structural changes to the stack.
pub(super) fn duplicate(app: &mut App, id: ShapeId) -> Option<ShapeId> {
    let (layer, original) = unlocked(app, id)?;
    let ShapeKind::Bitmap { .. } = &original.kind else {
        return None;
    };
    let mut copy = original.clone();
    if let Some(data) = crate::bitmap_layer_locks::data_without_background(original) {
        copy.data = data;
    }
    let copy_id = app.engine.new_shape_id();
    copy.id = copy_id;
    copy.uid = None;
    let commands = [
        Command::AddShape { layer, shape: copy },
        Command::OrderRelative {
            shapes: vec![copy_id],
            reference: id,
            in_front: true,
        },
    ];
    if let Err(error) = app.engine.run_batch("Duplicate", &commands) {
        app.status = error.to_string();
        return None;
    }
    app.picked_layer = Some(layer);
    app.select(vec![copy_id]);
    Some(copy_id)
}

pub(super) fn default_name(app: &App) -> String {
    let base = tr("pixel.layer.name");
    let names: std::collections::HashSet<_> = app
        .page_layers()
        .into_iter()
        .flat_map(|layer| &layer.shapes)
        .filter_map(|picture| picture.name.as_deref())
        .collect();
    (1..)
        .map(|n| format!("{base} {n}"))
        .find(|n| !names.contains(n.as_str()))
        .unwrap_or(base)
}

/// Add a clear, page-sized bitmap that can receive a pixel tool immediately.
pub(crate) fn add(
    app: &mut App,
    anchor: Option<ShapeId>,
    below: bool,
    name: Option<String>,
) -> Option<ShapeId> {
    if app.editor != EditorKind::Bitmap {
        return None;
    }
    let layer = app.active_layer()?;
    if !app.doc().layer(layer).ok()?.visible {
        return None;
    }
    let rect = app.page_rect();
    let (width_px, height_px, _) = app.bitmap_resolution(rect);
    let png = crate::bitmap_fx::encode(&image::RgbaImage::new(width_px, height_px))?;
    let id = app.engine.new_shape_id();
    let mut shape = Shape::new(
        id,
        ShapeKind::Bitmap {
            rect,
            width_px,
            height_px,
            png: png.into(),
            fx: None,
        },
    );
    shape.stroke = None;
    shape.name = Some(
        name.filter(|name| !name.is_empty())
            .unwrap_or_else(|| default_name(app)),
    );
    shape.data.push((BLANK_LAYER_KEY.into(), "1".into()));
    insert(app, layer, shape, anchor, below)
}

pub(super) fn insert(
    app: &mut App,
    layer: LayerId,
    mut shape: Shape,
    anchor: Option<ShapeId>,
    below: bool,
) -> Option<ShapeId> {
    let id = shape.id;
    let reference = anchor.filter(|id| {
        app.doc()
            .locate(*id)
            .is_ok_and(|(existing, _)| existing == layer)
    });
    let slot =
        reference.map(|id| super::bitmap_layer_folders::new_layer_slot(app, id, &mut shape, below));
    let add = Command::AddShape { layer, shape };
    if let Some((reference, in_front)) = slot {
        if let Err(error) = app.engine.run_batch(
            "Create Object",
            &[
                add,
                Command::OrderRelative {
                    shapes: vec![id],
                    reference,
                    in_front,
                },
            ],
        ) {
            app.status = error.to_string();
            return None;
        }
    } else {
        app.run(add);
    }
    app.doc().find_shape(id)?;
    app.picked_layer = Some(layer);
    app.select(vec![id]);
    Some(id)
}

pub(super) fn delete(app: &mut App, id: ShapeId) -> bool {
    if editable(app, id).is_none() {
        return false;
    }
    app.run(Command::DeleteShapes { shapes: vec![id] });
    if app.doc().find_shape(id).is_some() {
        return false;
    }
    let mut selection = app.selection.clone();
    selection.retain(|picked| *picked != id);
    app.select(selection);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitmap_layer_appearance::{apply, Change};
    use tracedraw_core::{Affine, Vec2};

    fn insert(app: &mut App, color: [u8; 4]) -> ShapeId {
        let picture = image::RgbaImage::from_pixel(3, 2, image::Rgba(color));
        assert!(app.insert_bitmap_picture(picture, None));
        *app.selection.first().expect("selected picture")
    }

    #[test]
    fn duplicate_keeps_position_pixels_and_stacking_in_one_undo_step() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let source = insert(&mut app, [34, 56, 78, 255]);
        let top = insert(&mut app, [50, 80, 90, 255]);
        let layer = app.active_layer().expect("drawing layer");
        let transform = Affine::translate(Vec2::new(12.0, 35.0));
        app.run(Command::TransformShapes {
            shapes: vec![source],
            transform,
        });
        assert!(rename(&mut app, source, "Photo".to_owned()));
        assert!(apply(&mut app, source, Change::Opacity(0.45)));

        let id = duplicate(&mut app, source).expect("picture copy");
        assert_eq!(app.selection, [id]);
        let original = app.doc().find_shape(source).expect("original picture");
        let copy = app.doc().find_shape(id).expect("copy");
        assert_ne!(copy.uid, original.uid);
        assert_eq!(copy.name, original.name);
        assert_eq!(copy.kind, original.kind);
        assert_eq!(copy.transform, original.transform);
        assert_eq!(copy.opacity, original.opacity);
        let (_, original_index) = app.doc().locate(source).expect("original slot");
        assert_eq!(
            app.doc().locate(id).expect("copy slot"),
            (layer, original_index + 1)
        );
        assert_eq!(
            app.doc().locate(top).expect("top slot"),
            (layer, original_index + 2)
        );

        app.undo();
        assert!(app.doc().find_shape(id).is_none());
        assert!(app.doc().find_shape(source).is_some());
    }

    #[test]
    fn duplicate_keeps_saved_pixel_layers() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let id = insert(&mut app, [29, 70, 120, 255]);
        assert!(app.open_bitmap_pixel_target(id));
        let edit = app.pixel_edit.as_mut().expect("picture pixels");
        assert!(edit.apply_all(true, |picture| {
            picture.add_layer("Paint");
            Some([0, 0, picture.width(), picture.height()])
        }));
        app.finish_bitmap_workspace_edit();
        app.bitmap_kept.clear();

        let copy = duplicate(&mut app, id).expect("picture copy");
        assert!(app.open_bitmap_pixel_target(copy));
        let session = app.pixel_edit.as_ref().expect("editing the copy");
        assert_eq!(session.pi.layers.len(), 2);
        assert_eq!(session.pi.layers.get(1).expect("paint layer").name, "Paint");
    }

    #[test]
    fn a_clear_picture_has_page_bounds_and_can_be_deleted_and_restored() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let page = app.page;
        let page_rect = app.page_rect();
        let id = add(&mut app, None, false, None).expect("transparent picture");
        let shape = app.doc().find_shape(id).expect("new picture");
        let ShapeKind::Bitmap { rect, png, .. } = &shape.kind else {
            panic!("transparent layer is a bitmap")
        };
        assert_eq!(*rect, page_rect);
        assert_eq!(app.selection, [id]);
        assert!(shape.data.iter().any(|(key, _)| key == BLANK_LAYER_KEY));
        let pixels = crate::bitmap_fx::decode(png).expect("transparent pixels");
        assert!(pixels.pixels().all(|pixel| pixel[3] == 0));

        let copy = duplicate(&mut app, id).expect("transparent copy");
        let copied = app
            .doc()
            .find_shape(copy)
            .expect("copied transparent layer");
        assert!(copied.data.iter().any(|(key, _)| key == BLANK_LAYER_KEY));
        app.undo();
        assert!(delete(&mut app, id));
        assert!(app.selection.is_empty());
        assert!(app.doc().page(page).is_ok());
        app.undo();
        assert!(app.doc().find_shape(id).is_some());
    }

    #[test]
    fn clear_pictures_go_just_above_active_picture_in_one_step() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let bottom = insert(&mut app, [20, 40, 60, 255]);
        let top = insert(&mut app, [70, 90, 100, 255]);
        let layer = app.active_layer().expect("page layer");
        let first = add(&mut app, Some(bottom), false, None).expect("first clear layer");
        let second = add(&mut app, Some(first), false, None).expect("second clear layer");
        let order = |app: &App| {
            app.doc()
                .layer(layer)
                .expect("page layer")
                .shapes
                .iter()
                .map(|s| s.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(order(&app), [bottom, first, second, top]);
        assert_ne!(
            app.doc().find_shape(first).and_then(|s| s.name.as_ref()),
            app.doc().find_shape(second).and_then(|s| s.name.as_ref())
        );
        app.undo();
        assert_eq!(order(&app), [bottom, first, top]);
    }

    #[test]
    fn new_layer_below_respects_the_group_branch_and_the_background() {
        use super::super::bitmap_layer_folders as folders;

        let mut app = App::headless();
        app.open_bitmap_editor();
        let background = insert(&mut app, [255; 4]);
        let mut shape = app
            .doc()
            .find_shape(background)
            .expect("background")
            .clone();
        crate::bitmap_layer_locks::mark_background(&mut shape);
        app.run(Command::SetObjectData {
            shape: background,
            data: shape.data,
        });
        let child = insert(&mut app, [20, 40, 60, 255]);
        let top = insert(&mut app, [70, 90, 100, 255]);
        app.select(vec![child, top]);
        let group = folders::create(&mut app, None, false).expect("group");
        let rows = |app: &App| {
            let layer = app
                .doc()
                .layer(app.active_layer().expect("layer"))
                .expect("layer");
            folders::rows(layer, |_| true)
                .into_iter()
                .map(|(shape, depth)| (shape.id, depth))
                .collect::<Vec<_>>()
        };
        assert!(app.begin_bitmap_layer_at(true, None));
        let below_group = app.selection[0];
        assert_eq!(
            rows(&app),
            [
                (group, 0),
                (top, 1),
                (child, 1),
                (below_group, 0),
                (background, 0)
            ]
        );

        app.select(vec![top]);
        assert!(app.begin_bitmap_layer_at(true, None));
        let below_child = app.selection[0];
        assert_eq!(
            &rows(&app)[..4],
            [(group, 0), (top, 1), (below_child, 1), (child, 1)]
        );

        app.select(vec![background]);
        assert!(app.begin_bitmap_layer_at(true, None));
        let above_background = app.selection[0];
        assert!(rows(&app).ends_with(&[(above_background, 0), (background, 0)]));
    }

    #[test]
    fn layer_properties_skip_no_ops_and_opacity_undo_restores_the_previous_value() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let id = insert(&mut app, [29, 70, 120, 255]);
        assert!(rename(&mut app, id, "  Detail  ".to_owned()));
        let revision = app.engine.revision();
        assert!(!rename(&mut app, id, "Detail".to_owned()));
        assert!(!apply(&mut app, id, Change::Opacity(f64::NAN)));
        assert!(!apply(&mut app, id, Change::Opacity(2.0)));
        assert_eq!(app.engine.revision(), revision);
        assert!(apply(&mut app, id, Change::Opacity(0.35)));
        assert_eq!(app.doc().find_shape(id).expect("picture").opacity, 0.35);
        app.undo();
        let picture = app.doc().find_shape(id).expect("picture");
        assert_eq!(picture.opacity, 1.0);
        assert_eq!(picture.name.as_deref(), Some("Detail"));
    }
}
