//! Stacking order for picture rows in the standalone bitmap workspace.

use crate::app::{App, EditorKind};
use tracedraw_core::{Command, LayerId, Shape, ShapeId, ShapeKind};

pub(super) fn adjacent(app: &App, source: ShapeId, above: bool) -> Option<ShapeId> {
    let (layer, from) = app.doc().locate(source).ok()?;
    let layer = app.doc().layer(layer).ok()?;
    let shapes = &layer.shapes;
    if shapes.iter().any(super::bitmap_layer_folders::is_folder) {
        return super::bitmap_layer_folders::adjacent(layer, source, above);
    }
    let other = if above {
        shapes.iter().skip(from + 1).find(|shape| is_picture(shape))
    } else {
        shapes
            .get(..from)?
            .iter()
            .rev()
            .find(|shape| is_picture(shape))
    }?;
    (above || !crate::bitmap_layer_locks::is_background(other)).then_some(other.id)
}

fn is_picture(shape: &Shape) -> bool {
    matches!(shape.kind, ShapeKind::Bitmap { .. })
}

pub(super) fn can_move(app: &App, source: ShapeId, target: ShapeId, above: bool) -> bool {
    destination(app, source, target, above).is_some()
}

/// Put `source` in front of `target` for an upper-edge drop, or behind it
/// for a lower-edge drop. Each picture stays on its own document layer.
pub(super) fn move_relative(app: &mut App, source: ShapeId, target: ShapeId, above: bool) -> bool {
    let Some((layer, index)) = destination(app, source, target, above) else {
        return false;
    };
    app.run(Command::Reorder {
        shape: source,
        layer,
        index,
    });
    true
}

fn destination(
    app: &App,
    source: ShapeId,
    target: ShapeId,
    above: bool,
) -> Option<(LayerId, usize)> {
    if source == target || app.editor != EditorKind::Bitmap {
        return None;
    }
    let doc = app.doc();
    let (layer, from) = doc.locate(source).ok()?;
    let (target_layer, to) = doc.locate(target).ok()?;
    if layer != target_layer {
        return None;
    }
    let current_layer = app
        .page_layers()
        .into_iter()
        .find(|l| l.id == layer && !l.locked)?;
    let shapes = &current_layer.shapes;
    let source_shape = shapes.get(from)?;
    let target_shape = shapes.get(to)?;
    if source_shape.locked
        || !is_picture(source_shape)
        || !is_picture(target_shape)
        || crate::bitmap_layer_locks::is_background(source_shape)
        || (!above && crate::bitmap_layer_locks::is_background(target_shape))
    {
        return None;
    }

    // Reorder inserts after removing the source. A drop back in the
    // same visible slot also preserves any intervening non-picture objects.
    let index = to - usize::from(from < to) + usize::from(above);
    let crossed = if from < index {
        shapes.get(from + 1..=index)
    } else {
        shapes.get(index..from)
    };
    crossed?.iter().any(is_picture).then_some((layer, index))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::{LayerId, Rect, Shape};

    const BOUNDS: Rect = Rect::new(10.0, 10.0, 20.0, 20.0);

    fn add(app: &mut App, layer: LayerId, kind: ShapeKind) -> ShapeId {
        let id = app.engine.new_shape_id();
        app.run(Command::AddShape {
            layer,
            shape: Shape::new(id, kind),
        });
        id
    }

    fn picture(app: &mut App, layer: LayerId) -> ShapeId {
        let image = image::RgbaImage::from_pixel(2, 2, image::Rgba([120, 40, 210, 255]));
        let png = crate::bitmap_fx::encode(&image).expect("test picture");
        add(
            app,
            layer,
            ShapeKind::Bitmap {
                rect: BOUNDS,
                width_px: 2,
                height_px: 2,
                png: png.into(),
                fx: None,
            },
        )
    }

    fn rectangle(app: &mut App, layer: LayerId) -> ShapeId {
        add(
            app,
            layer,
            ShapeKind::Rect {
                rect: BOUNDS,
                radius: 0.0,
                corners: None,
            },
        )
    }

    fn order(app: &App, layer: LayerId) -> Vec<ShapeId> {
        app.doc()
            .layer(layer)
            .expect("test layer")
            .shapes
            .iter()
            .map(|s| s.id)
            .collect()
    }

    #[test]
    fn picture_order_uses_the_actual_stack_and_is_one_undo_step() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let layer = app.active_layer().expect("current layer");
        let bottom = picture(&mut app, layer);
        let first_rect = rectangle(&mut app, layer);
        let middle = picture(&mut app, layer);
        let second_rect = rectangle(&mut app, layer);
        let top = picture(&mut app, layer);
        let original = [bottom, first_rect, middle, second_rect, top];

        assert!(move_relative(&mut app, top, bottom, false));
        assert_eq!(
            order(&app, layer),
            [top, bottom, first_rect, middle, second_rect]
        );
        app.undo();
        assert_eq!(order(&app, layer), original);

        assert!(move_relative(&mut app, bottom, top, true));
        assert_eq!(
            order(&app, layer),
            [first_rect, middle, second_rect, top, bottom]
        );
        app.undo();
        assert_eq!(order(&app, layer), original);
    }

    #[test]
    fn picture_order_respects_locks_and_skips_the_original_slot() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let layer = app.active_layer().expect("current layer");
        let bottom = picture(&mut app, layer);
        let rect = rectangle(&mut app, layer);
        let top = picture(&mut app, layer);
        app.run(Command::SetLocked {
            shapes: vec![top],
            locked: true,
        });
        let rev = app.engine.revision();

        assert!(!move_relative(&mut app, bottom, bottom, true));
        assert!(!move_relative(&mut app, bottom, top, false));
        assert!(!move_relative(&mut app, top, bottom, false));
        assert!(!move_relative(&mut app, bottom, rect, true));
        assert_eq!(app.engine.revision(), rev);

        assert!(move_relative(&mut app, bottom, top, true));
        assert_eq!(order(&app, layer), [rect, top, bottom]);
        app.run(Command::SetLayerLocked {
            layer,
            locked: true,
        });
        let rev = app.engine.revision();
        assert!(!move_relative(&mut app, bottom, top, false));
        assert_eq!(app.engine.revision(), rev);
    }

    #[test]
    fn picture_order_is_limited_to_one_layer_on_the_current_page() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let first_page = app.page;
        let first_layer = app.active_layer().expect("first page layer");
        let first = picture(&mut app, first_layer);
        app.run(Command::AddLayer {
            page: first_page,
            name: "Second layer".into(),
        });
        let second_layer = app
            .doc()
            .page(first_page)
            .unwrap()
            .layers
            .last()
            .unwrap()
            .id;
        let other_layer = picture(&mut app, second_layer);
        let desktop = app
            .doc()
            .master
            .iter()
            .find(|layer| layer.desktop)
            .unwrap()
            .id;
        let on_desktop = picture(&mut app, desktop);
        app.run(Command::AddMasterLayer {
            name: "Shared layer".into(),
            scope: tracedraw_core::document::MasterScope::All,
        });
        let shared = app.doc().master.last().unwrap().id;
        let on_master = picture(&mut app, shared);
        app.add_page();
        let other_page_layer = app.active_layer().expect("second page layer");
        let other_page_bottom = picture(&mut app, other_page_layer);
        let other_page_top = picture(&mut app, other_page_layer);
        app.goto_page(0);
        let rev = app.engine.revision();

        assert!(!move_relative(&mut app, first, other_layer, true));
        assert!(!move_relative(&mut app, first, on_desktop, true));
        assert!(!move_relative(&mut app, on_master, first, false));
        assert!(!move_relative(
            &mut app,
            other_page_bottom,
            other_page_top,
            true
        ));
        assert_eq!(app.engine.revision(), rev);
    }
}
