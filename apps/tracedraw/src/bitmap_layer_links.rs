//! Durable link groups for picture layers in the standalone bitmap editor.

use crate::app::{App, EditorKind};
use crate::bitmap_layer_locks::{self, Lock};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use tracedraw_core::{Command, Layer, Shape, ShapeId, ShapeKind};

const KEY: &str = "bitmap.link_group";

fn group(shape: &Shape) -> Option<u64> {
    if !matches!(shape.kind, ShapeKind::Bitmap { .. }) {
        return None;
    }
    let (_, value) = shape.data.iter().find(|(key, _)| key == KEY)?;
    value.parse().ok()
}

fn write_group(data: &mut Vec<(String, String)>, value: Option<u64>) {
    data.retain(|(key, _)| key != KEY);
    if let Some(value) = value {
        data.push((KEY.into(), value.to_string()));
    }
}

fn set_group(shape: &Shape, value: Option<u64>) -> Vec<(String, String)> {
    let mut data = shape.data.clone();
    write_group(&mut data, value);
    data
}

fn unused_groups(app: &App) -> impl Iterator<Item = u64> {
    let used: HashSet<_> = app
        .doc()
        .all_layers()
        .flat_map(|layer| &layer.shapes)
        .filter_map(group)
        .collect();
    (1..).filter(move |id| !used.contains(id))
}

/// Keep links within the pasted set, using IDs unused by the destination.
pub(crate) fn remap_pasted_groups(app: &App, copies: &mut [Shape]) {
    let mut counts = HashMap::new();
    for link in copies.iter().filter_map(group) {
        *counts.entry(link).or_insert(0usize) += 1;
    }
    if counts.is_empty() {
        return;
    }
    let mut available = unused_groups(app);
    let mut remapped = HashMap::new();
    for shape in copies {
        let Some(link) = group(shape) else {
            continue;
        };
        let new_link = if counts.get(&link).is_some_and(|&count| count > 1) {
            *remapped.entry(link).or_insert_with(|| available.next())
        } else {
            None
        };
        write_group(&mut shape.data, new_link);
    }
}

fn selected(app: &App, active: Option<ShapeId>) -> Option<(&[Layer], Vec<&Shape>)> {
    let ids = if let Some(id) = &active {
        std::slice::from_ref(id)
    } else {
        app.selection.as_slice()
    };
    let mut seen = HashSet::new();
    let mut selected = ids
        .iter()
        .copied()
        .filter(|id| seen.insert(*id))
        .filter_map(|id| app.doc().shape(id).ok())
        .filter(|(layer, shape)| {
            matches!(shape.kind, ShapeKind::Bitmap { .. })
                && !layer.locked
                && !shape.locked
                && !bitmap_layer_locks::is_background(shape)
        });
    let (layer, first) = selected.next()?;
    let page = app.doc().page(app.page).ok()?;
    let owns_layer = |layers: &[Layer], layer: &Layer| layers.iter().any(|l| l.id == layer.id);
    let layers = if owns_layer(&page.layers, layer) {
        &page.layers
    } else if owns_layer(&app.doc().master, layer) && layer.applies_to(app.page_index()) {
        &app.doc().master
    } else {
        return None;
    };
    let mut pictures = vec![first];
    for (layer, shape) in selected {
        if !owns_layer(layers, layer) {
            return None;
        }
        pictures.push(shape);
    }
    Some((layers, pictures))
}

fn shapes(layers: &[Layer]) -> impl Iterator<Item = &Shape> {
    layers.iter().flat_map(|layer| &layer.shapes)
}

/// Link indicators for one page's layer list or the shared master section.
pub(crate) fn linked_layers(layers: &[Layer]) -> HashSet<ShapeId> {
    let mut counts = HashMap::new();
    for shape in shapes(layers) {
        if let Some(link) = group(shape) {
            *counts.entry(link).or_insert(0usize) += 1;
        }
    }
    shapes(layers)
        .filter(|shape| {
            group(shape).is_some_and(|link| {
                counts.get(&link) == Some(&2usize)
                    || counts.get(&link).is_some_and(|count| *count > 2)
            })
        })
        .map(|shape| shape.id)
        .collect()
}

fn toggle_state(layers: &[Layer], pictures: &[&Shape]) -> (bool, bool) {
    let linked = pictures
        .first()
        .and_then(|&shape| group(shape))
        .is_some_and(|link| {
            pictures.iter().all(|shape| group(shape) == Some(link))
                && shapes(layers)
                    .filter(|shape| group(shape) == Some(link))
                    .take(2)
                    .count()
                    == 2
        });
    (pictures.len() > 1 || linked, linked)
}

/// Footer button availability and whether it will unlink the current layers.
pub(crate) fn state(app: &App) -> (bool, bool) {
    if app.editor != EditorKind::Bitmap {
        return (false, false);
    }
    let active = app
        .pixel_edit
        .as_ref()
        .filter(|edit| edit.edits_document_picture())
        .map(|edit| edit.shape);
    selected(app, active).map_or((false, false), |(layers, pictures)| {
        toggle_state(layers, &pictures)
    })
}

/// Includes the movable members of the selected link groups on the current page.
/// An unlinked selection keeps its original slice and takes no allocation.
pub(crate) fn transform_ids<'a>(app: &App, ids: &'a [ShapeId]) -> Cow<'a, [ShapeId]> {
    if app.editor != EditorKind::Bitmap {
        return Cow::Borrowed(ids);
    }
    let mut links = ids.iter().filter_map(|&id| {
        let (layer, shape) = app.doc().shape(id).ok()?;
        group(shape).map(|link| (layer.id, link))
    });
    let Some(first) = links.next() else {
        return Cow::Borrowed(ids);
    };
    let layers = app.page_layers();
    let links: HashSet<_> = std::iter::once(first)
        .chain(links)
        .filter(|(id, _)| layers.iter().any(|layer| layer.id == *id))
        .map(|(_, link)| link)
        .collect();
    if links.is_empty() {
        return Cow::Borrowed(ids);
    }
    let mut expanded = Cow::Borrowed(ids);
    for layer in layers.into_iter().filter(|layer| !layer.locked) {
        for shape in &layer.shapes {
            if !shape.locked
                && !bitmap_layer_locks::is_set(shape, Lock::Position)
                && group(shape).is_some_and(|link| links.contains(&link))
                && !expanded.contains(&shape.id)
            {
                expanded.to_mut().push(shape.id);
            }
        }
    }
    expanded
}

/// Links or unlinks the selected picture layers as one document history step.
pub(crate) fn toggle(app: &mut App, active: Option<ShapeId>) -> bool {
    if app.editor != EditorKind::Bitmap {
        return false;
    }
    let Some((layers, pictures)) = selected(app, active) else {
        return false;
    };
    let (enabled, unlink) = toggle_state(layers, &pictures);
    if !enabled {
        return false;
    }
    let changed: HashSet<_> = pictures.iter().map(|shape| shape.id).collect();
    let replaced: HashSet<_> = pictures.iter().filter_map(|shape| group(shape)).collect();
    let next = if unlink {
        None
    } else {
        unused_groups(app).next()
    };
    let mut commands: Vec<_> = pictures
        .into_iter()
        .map(|shape| Command::SetObjectData {
            shape: shape.id,
            data: set_group(shape, next),
        })
        .collect();
    for link in replaced {
        let mut remaining = shapes(layers)
            .filter(|shape| !changed.contains(&shape.id) && group(shape) == Some(link));
        if let Some(shape) = remaining.next().filter(|_| remaining.next().is_none()) {
            commands.push(Command::SetObjectData {
                shape: shape.id,
                data: set_group(shape, None),
            });
        }
    }
    let label = if unlink {
        "Unlink Layers"
    } else {
        "Link Layers"
    };
    if let Err(error) = app.engine.run_batch(label, &commands) {
        app.status = error.to_string();
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn app_with_pictures() -> (App, [ShapeId; 2]) {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let mut ids = [ShapeId(0), ShapeId(0)];
        for (slot, color) in ids.iter_mut().zip([[20, 30, 40, 255], [50, 60, 70, 255]]) {
            assert!(app.insert_bitmap_picture(
                RgbaImage::from_pixel(6, 5, Rgba(color)),
                Some(app.page_rect().center())
            ));
            *slot = app.selection[0];
        }
        app.select(ids.to_vec());
        (app, ids)
    }

    fn is_linked(app: &App, id: ShapeId) -> bool {
        app.doc()
            .pages
            .iter()
            .any(|page| linked_layers(&page.layers).contains(&id))
    }

    #[test]
    fn toggle_links_and_expands_to_the_group() {
        let (mut app, ids) = app_with_pictures();
        assert_eq!(state(&app), (true, false));
        assert!(toggle(&mut app, None));
        assert!(is_linked(&app, ids[0]));
        assert_eq!(transform_ids(&app, &[ids[0]]).as_ref(), ids);
        app.undo();
        assert!(!is_linked(&app, ids[0]));
    }

    #[test]
    fn a_linked_layer_can_unlink_on_its_own() {
        let (mut app, ids) = app_with_pictures();
        assert!(toggle(&mut app, None));
        app.select(vec![ids[0]]);
        assert_eq!(state(&app), (true, true));
        assert!(toggle(&mut app, None));
        assert!(!is_linked(&app, ids[0]));
        assert!(app.doc().find_shape(ids[1]).and_then(group).is_none());
        assert_eq!(transform_ids(&app, &[ids[0]]).as_ref(), [ids[0]]);
    }

    #[test]
    fn links_on_inactive_pages_stay_visible_and_independent() {
        let (mut app, first_page) = app_with_pictures();
        assert!(toggle(&mut app, None));
        app.add_page();
        let mut second_page = Vec::new();
        for _ in 0..2 {
            assert!(app.insert_bitmap_picture(
                RgbaImage::from_pixel(6, 5, Rgba([40, 50, 60, 255])),
                Some(app.page_rect().center())
            ));
            second_page.push(app.selection[0]);
        }
        app.select(second_page.clone());
        assert!(toggle(&mut app, None));
        assert!(is_linked(&app, first_page[0]));
        assert!(is_linked(&app, second_page[0]));
        assert_eq!(
            transform_ids(&app, &[first_page[0]]).as_ref(),
            [first_page[0]]
        );
        assert_eq!(transform_ids(&app, &[second_page[0]]).as_ref(), second_page);
        app.select(vec![first_page[0], second_page[0]]);
        assert_eq!(state(&app), (false, false));
        assert!(!toggle(&mut app, None));
    }

    #[test]
    fn a_copied_layer_keeps_the_link_group() {
        let (mut app, ids) = app_with_pictures();
        assert!(toggle(&mut app, None));
        let (layer, original) = app.doc().shape(ids[0]).unwrap();
        let layer = layer.id;
        let mut copy = original.clone();
        let new_id = app.engine.new_shape_id();
        copy.id = new_id;
        app.run(Command::AddShape { layer, shape: copy });
        assert!(is_linked(&app, ids[0]));
        assert!(is_linked(&app, new_id));
        assert_eq!(
            transform_ids(&app, &[ids[0]]).as_ref(),
            [ids[0], ids[1], new_id]
        );
    }
}
