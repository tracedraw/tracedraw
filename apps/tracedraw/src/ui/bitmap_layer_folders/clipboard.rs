//! Preserve the layer tree in copies made by the bitmap workspace.

use super::{can_delete, delete, eye_open, is_folder, selected_folder, set_key, token, value};
use super::{Tree, FOLDER, OPEN_EYE, PARENT};
use crate::app::App;
use std::collections::{HashMap, HashSet};
use tracedraw_core::{Shape, ShapeKind};

pub(crate) fn can_delete_selection(app: &App) -> bool {
    can_delete(app, &app.selection)
}

pub(crate) fn delete_selection(app: &mut App) {
    let selected = app.selection.clone();
    delete(app, &selected);
}

pub(crate) fn copy_selection(app: &App) -> Vec<Shape> {
    if selected_folder(app).is_none() {
        let mut shapes = app.selected_shapes();
        remap(&mut shapes);
        return shapes;
    }

    let mut selected: HashSet<_> = app.selection.iter().copied().collect();
    let mut shapes = Vec::new();
    for layer in app.page_layers() {
        let tree = Tree::new(layer);
        for id in tree.roots(app.selection.iter().copied()) {
            if tree.shape(id).is_some_and(is_folder) {
                selected.extend(tree.branch(id).into_iter().map(|shape| shape.id));
            }
        }
        let start = shapes.len();
        shapes.extend(
            layer
                .shapes
                .iter()
                .filter(|shape| selected.contains(&shape.id))
                .cloned(),
        );
        remap(&mut shapes[start..]);
    }
    shapes
}

/// Update each parent reference to the marker's new ID. Reading from the top
/// also restores the layer's own visibility if its old parent was omitted.
pub(crate) fn remap(shapes: &mut [Shape]) {
    let mut folders = HashMap::<String, (String, bool)>::new();
    for shape in shapes.iter_mut().rev() {
        let own_eye = eye_open(shape);
        let parent = value(shape, PARENT).and_then(|key| folders.get(key));
        shape.visible = own_eye && parent.is_none_or(|(_, visible)| *visible);
        set_key(&mut shape.data, PARENT, parent.map(|(key, _)| key.as_str()));
        let remember_eye = own_eye && !shape.visible;
        set_key(&mut shape.data, OPEN_EYE, remember_eye.then_some("1"));
        if let Some(key) = token(shape).map(str::to_owned) {
            let new = shape.id.raw().to_string();
            set_key(&mut shape.data, FOLDER, Some(&new));
            folders.insert(key, (new, shape.visible));
        }
    }
}

pub(crate) fn can_paste(shapes: &[Shape]) -> bool {
    let includes_group = shapes.iter().any(is_folder);
    !shapes.is_empty()
        && shapes.iter().all(|shape| {
            is_folder(shape)
                || ((shape.visible || includes_group)
                    && matches!(shape.kind, ShapeKind::Bitmap { .. }))
        })
}

#[cfg(test)]
mod tests {
    use super::super::{create, move_relative, select, set_visible, Placement};
    use super::*;
    use crate::bitmap_layer_links::{toggle, transform_ids};
    use crate::clipboard::ClipboardContent;
    use crate::ui::pixel_cmds::PixelCmd;
    use tracedraw_core::{Command, ShapeId};

    fn picture(app: &mut App, shade: u8) -> ShapeId {
        let rgba = image::Rgba([shade, shade, shade, 255]);
        assert!(app.insert_bitmap_picture(image::RgbaImage::from_pixel(2, 2, rgba), None));
        let [id] = app.selection.as_slice() else {
            panic!("one picture selected");
        };
        *id
    }

    #[test]
    fn bitmap_group_clipboard_keeps_hidden_members_and_rekeys_nested_groups() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let outer = create(&mut app, None, false).expect("outer group");
        let inner = create(&mut app, None, false).expect("inner group");
        move_relative(&mut app, inner, outer, Placement::Inside);
        let first = picture(&mut app, 70);
        let second = picture(&mut app, 145);
        move_relative(&mut app, first, inner, Placement::Inside);
        move_relative(&mut app, second, inner, Placement::Inside);

        app.select(vec![first]);
        app.copy();
        let detached = &app.clipboard.as_ref().expect("single layer copy").shapes;
        assert_eq!(detached.len(), 1);
        assert_eq!(value(&detached[0], PARENT), None);

        assert!(set_visible(&mut app, second, false));
        assert!(set_visible(&mut app, outer, false));
        select(&mut app, outer, false);
        assert_eq!(app.selection, [outer]);
        app.copy();
        let content = ClipboardContent {
            text: app.selection_svg(),
            ..Default::default()
        };
        let cb = app.clipboard.as_mut().expect("group clipboard");
        assert_eq!(
            cb.shapes.iter().map(|shape| shape.id).collect::<Vec<_>>(),
            [first, second, inner, outer]
        );
        cb.system = content.mark(None);
        assert!(app.paste_matching_bitmap_objects(&content, None, None));
        let [first_copy, second_copy, inner_copy, outer_copy] = app.selection.as_slice() else {
            panic!("a complete group was pasted");
        };
        let (first_copy, second_copy, inner_copy, outer_copy) =
            (*first_copy, *second_copy, *inner_copy, *outer_copy);
        let (layer, _) = app.doc().shape(outer_copy).expect("pasted root group");
        let tree = Tree::new(layer);
        assert_eq!(tree.parent(inner_copy), Some(outer_copy));
        assert_eq!(tree.parent(first_copy), Some(inner_copy));
        assert_eq!(tree.parent(second_copy), Some(inner_copy));
        assert_eq!(tree.parent(inner), Some(outer));
        assert!(set_visible(&mut app, outer_copy, true));
        let visible = |id| app.doc().find_shape(id).is_some_and(|shape| shape.visible);
        assert!(visible(first_copy));
        assert!(!visible(second_copy));
        assert!(!visible(first));
    }

    #[test]
    fn pasted_bitmap_links_stay_with_the_copied_layers_across_documents() {
        for group_copy in [false, true] {
            let mut source = App::headless();
            source.open_bitmap_editor();
            let source_pair = [picture(&mut source, 15), picture(&mut source, 50)];
            source.select(source_pair.to_vec());
            assert!(toggle(&mut source, None));
            if group_copy {
                create(&mut source, None, false).expect("group the linked pictures");
                assert!(set_visible(&mut source, source_pair[1], false));
            }
            let content = ClipboardContent {
                text: source.selection_svg(),
                ..Default::default()
            };
            source.copy();
            let mut clipboard = source.clipboard.take().expect("copied linked pictures");
            clipboard.system = content.mark(None);

            let mut target = App::headless();
            target.open_bitmap_editor();
            let target_pair = [picture(&mut target, 100), picture(&mut target, 150)];
            target.select(target_pair.to_vec());
            assert!(toggle(&mut target, None));
            target.clipboard = Some(clipboard);
            assert!(target.paste_matching_bitmap_objects(&content, None, None));
            let pasted: Vec<_> = target
                .selection
                .iter()
                .copied()
                .filter(|&id| {
                    target
                        .doc()
                        .find_shape(id)
                        .is_some_and(|shape| !is_folder(shape))
                })
                .collect();
            assert_eq!(pasted.len(), 2);
            assert_eq!(transform_ids(&target, &pasted[..1]).as_ref(), pasted);
            assert_eq!(
                transform_ids(&target, &target_pair[..1]).as_ref(),
                target_pair
            );

            source.select(vec![source_pair[0]]);
            source.copy();
            target.clipboard = source.clipboard.take();
            target.paste();
            let [single] = target.selection.as_slice() else {
                panic!("one copied member must paste as one layer");
            };
            assert_eq!(transform_ids(&target, &[*single]).as_ref(), [*single]);
        }
    }

    #[test]
    fn bitmap_group_delete_and_cut_protect_locked_members_and_remove_hidden_members() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let group = create(&mut app, None, false).expect("layer group");
        let child = picture(&mut app, 80);
        move_relative(&mut app, child, group, Placement::Inside);
        assert!(set_visible(&mut app, child, false));
        app.run(Command::SetLocked {
            shapes: vec![child],
            locked: true,
        });
        select(&mut app, group, false);
        assert!(!app.can_delete());
        assert!(!PixelCmd::Cut.enabled(&app));
        assert!(!PixelCmd::Delete.enabled(&app));
        let revision = app.engine.revision();
        app.cut();
        app.delete_command();
        assert!(app.clipboard.is_none());
        assert_eq!(app.engine.revision(), revision);
        assert!(app.doc().find_shape(group).is_some());
        assert!(app.doc().find_shape(child).is_some());

        app.run(Command::SetLocked {
            shapes: vec![child],
            locked: false,
        });
        assert!(app.can_delete());
        assert!(PixelCmd::Cut.enabled(&app));
        assert!(PixelCmd::Delete.enabled(&app));
        app.delete_command();
        assert!(app.doc().find_shape(group).is_none());
        assert!(app.doc().find_shape(child).is_none());
        app.undo();
        let (layer, restored) = app.doc().shape(child).expect("hidden child restored");
        assert!(!restored.visible);
        assert_eq!(Tree::new(layer).parent(child), Some(group));
    }
}
