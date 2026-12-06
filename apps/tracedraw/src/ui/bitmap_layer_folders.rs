//! Folders for the standalone bitmap layer stack.
//!
//! The folder marker and its members stay on the same document layer. A flat
//! drawing order keeps blends, adjustment layers and live pixel edits on the
//! existing compositor path. The marker sits above its children in that order.

use crate::app::{App, EditorKind};
use crate::bitmap_layer_locks::{self, is_background, Lock};
use crate::i18n::tr;
use std::collections::{HashMap, HashSet};
use tracedraw_core::{Command, Layer, LayerId, Shape, ShapeId, ShapeKind};

pub(crate) mod clipboard;

const FOLDER: &str = "bitmap.layer_folder";
const PARENT: &str = "bitmap.layer_folder_parent";
const OPEN_EYE: &str = "bitmap.layer_folder_open_eye";

fn value<'a>(shape: &'a Shape, key: &str) -> Option<&'a str> {
    shape
        .data
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

fn token(shape: &Shape) -> Option<&str> {
    match &shape.kind {
        ShapeKind::Group { children } if children.is_empty() => value(shape, FOLDER),
        _ => None,
    }
}

pub(crate) fn is_folder(shape: &Shape) -> bool {
    token(shape).is_some()
}

pub(super) fn eye_open(shape: &Shape) -> bool {
    shape.visible || value(shape, OPEN_EYE).is_some()
}

fn set_key(data: &mut Vec<(String, String)>, key: &str, next: Option<&str>) {
    data.retain(|(k, _)| k != key);
    if let Some(value) = next {
        data.push((key.into(), value.into()));
    }
}

#[derive(Default)]
struct Tree<'a> {
    shapes: HashMap<ShapeId, &'a Shape>,
    parents: HashMap<ShapeId, ShapeId>,
    children: HashMap<Option<ShapeId>, Vec<&'a Shape>>,
}

impl<'a> Tree<'a> {
    fn new(layer: &'a Layer) -> Self {
        let mut tree = Self::default();
        let mut folders = HashMap::new();
        for shape in layer.shapes.iter().rev() {
            if let Some(parent) = value(shape, PARENT).and_then(|key| folders.get(key).copied()) {
                tree.parents.insert(shape.id, parent);
            }
            if let Some(key) = token(shape) {
                folders.insert(key, shape.id);
            } else if !matches!(shape.kind, ShapeKind::Bitmap { .. }) {
                continue;
            }
            tree.shapes.insert(shape.id, shape);
            tree.children
                .entry(tree.parent(shape.id))
                .or_default()
                .push(shape);
        }
        tree
    }

    fn parent(&self, id: ShapeId) -> Option<ShapeId> {
        self.parents.get(&id).copied()
    }

    fn shape(&self, id: ShapeId) -> Option<&'a Shape> {
        self.shapes.get(&id).copied()
    }

    fn children(&self, id: Option<ShapeId>) -> &[&'a Shape] {
        self.children.get(&id).map_or(&[], Vec::as_slice)
    }

    /// A parent can only be a marker above its child. Even damaged files
    /// cannot cause a cycle, and traversal does not use the call stack.
    fn rows(
        &self,
        root: Option<ShapeId>,
        open: impl Fn(ShapeId) -> bool,
    ) -> Vec<(&'a Shape, usize)> {
        let mut pending: Vec<_> = self.children(root).iter().rev().map(|&s| (s, 0)).collect();
        let mut rows = Vec::new();
        while let Some((shape, depth)) = pending.pop() {
            rows.push((shape, depth));
            if is_folder(shape) && open(shape.id) {
                pending.extend(
                    self.children(Some(shape.id))
                        .iter()
                        .rev()
                        .map(|&s| (s, depth + 1)),
                );
            }
        }
        rows
    }

    fn branch(&self, id: ShapeId) -> Vec<&'a Shape> {
        let mut out: Vec<_> = self
            .rows(Some(id), |_| true)
            .into_iter()
            .map(|(s, _)| s)
            .collect();
        out.extend(self.shape(id));
        out
    }

    fn branch_bottom(&self, layer: &Layer, id: ShapeId) -> ShapeId {
        let members: HashSet<_> = self.branch(id).into_iter().map(|shape| shape.id).collect();
        layer
            .shapes
            .iter()
            .find(|shape| members.contains(&shape.id))
            .map_or(id, |shape| shape.id)
    }

    fn roots(&self, selection: impl IntoIterator<Item = ShapeId>) -> Vec<ShapeId> {
        let items: HashSet<_> = selection.into_iter().collect();
        items
            .iter()
            .copied()
            .filter(|&id| {
                if self.shape(id).is_none() {
                    return false;
                }
                let mut parent = self.parent(id);
                while let Some(id) = parent {
                    if items.contains(&id) {
                        return false;
                    }
                    parent = self.parent(id);
                }
                true
            })
            .collect()
    }
}

pub(super) fn rows(layer: &Layer, open: impl Fn(ShapeId) -> bool) -> Vec<(&Shape, usize)> {
    if layer.shapes.iter().any(is_folder) {
        Tree::new(layer).rows(None, open)
    } else {
        layer
            .shapes
            .iter()
            .rev()
            .filter(|shape| matches!(shape.kind, ShapeKind::Bitmap { .. }))
            .map(|shape| (shape, 0))
            .collect()
    }
}

pub(super) fn adjacent(layer: &Layer, source: ShapeId, above: bool) -> Option<ShapeId> {
    let tree = Tree::new(layer);
    let siblings = tree.children(tree.parent(source));
    let index = siblings.iter().position(|shape| shape.id == source)?;
    let next = if above {
        index.checked_sub(1)?
    } else {
        index + 1
    };
    let shape = siblings.get(next)?;
    (!is_background(shape)).then_some(shape.id)
}

fn set_parent(shape: &Shape, parent: Option<&Shape>) -> Command {
    let mut data = shape.data.clone();
    set_key(&mut data, PARENT, parent.and_then(token));
    Command::SetObjectData {
        shape: shape.id,
        data,
    }
}

/// A child keeps its own eye state when a folder hides it. Its actual
/// visibility still goes through the regular drawing and hit-test paths.
fn visibility(
    tree: &Tree<'_>,
    shape: &Shape,
    open: bool,
    parent_visible: bool,
    cmds: &mut Vec<Command>,
) {
    let mut pending = vec![(shape, open, parent_visible)];
    while let Some((shape, own, parent)) = pending.pop() {
        let visible = own && parent;
        let remember = own && !visible;
        if remember != value(shape, OPEN_EYE).is_some() {
            let mut data = shape.data.clone();
            set_key(&mut data, OPEN_EYE, remember.then_some("1"));
            cmds.push(Command::SetObjectData {
                shape: shape.id,
                data,
            });
        }
        if visible != shape.visible {
            cmds.push(Command::SetVisible {
                shapes: vec![shape.id],
                visible,
            });
        }
        if is_folder(shape) {
            pending.extend(
                tree.children(Some(shape.id))
                    .iter()
                    .map(|child| (*child, eye_open(child), visible)),
            );
        }
    }
}

fn run(app: &mut App, label: &'static str, cmds: &[Command]) -> bool {
    if cmds.is_empty() {
        return false;
    }
    if let Err(error) = app.engine.run_batch(label, cmds) {
        app.status = error.to_string();
        return false;
    }
    true
}

pub(super) fn set_visible(app: &mut App, id: ShapeId, open: bool) -> bool {
    let Ok((layer, shape)) = app.doc().shape(id) else {
        return false;
    };
    if layer.locked || (!is_folder(shape) && value(shape, PARENT).is_none()) {
        return false;
    }
    let tree = Tree::new(layer);
    let parent_visible = tree
        .parent(id)
        .and_then(|id| tree.shape(id))
        .is_none_or(|p| p.visible);
    let mut cmds = Vec::new();
    visibility(&tree, shape, open, parent_visible, &mut cmds);
    run(app, "Object Visibility", &cmds);
    true
}

pub(super) fn can_create(app: &App) -> bool {
    app.editor == EditorKind::Bitmap
        && !app.bitmap_free_transform_active()
        && app
            .active_layer()
            .and_then(|id| app.doc().layer(id).ok())
            .is_some_and(|layer| layer.visible)
}

pub(super) fn default_name(layer: &Layer) -> String {
    let base = tr("bitmap.layers.group");
    let existing: HashSet<_> = layer
        .shapes
        .iter()
        .filter_map(|shape| shape.name.as_deref())
        .collect();
    (1..)
        .map(|n| format!("{base} {n}"))
        .find(|n| !existing.contains(n.as_str()))
        .unwrap_or(base)
}

pub(super) fn create(app: &mut App, active: Option<ShapeId>, below: bool) -> Option<ShapeId> {
    create_with_name(app, active, below, None)
}

pub(super) fn create_with_name(
    app: &mut App,
    active: Option<ShapeId>,
    below: bool,
    name: Option<String>,
) -> Option<ShapeId> {
    if !can_create(app) {
        return None;
    }
    let id = app.engine.new_shape_id();
    let layer_id = app.active_layer()?;
    let layer = app.doc().layer(layer_id).ok()?;
    let tree = Tree::new(layer);
    let selected = tree.roots(active.into_iter().chain(app.selection.iter().copied()));
    let top = active.or_else(|| {
        app.selection
            .iter()
            .rev()
            .copied()
            .find(|&id| selected.contains(&id))
    });
    let parent = top.and_then(|id| tree.parent(id));
    let parent_shape = parent.and_then(|id| tree.shape(id));
    // The named action also groups a single editable selection.
    let group_selected = !below
        && (selected.len() > 1 || (name.is_some() && selected.len() == 1))
        && selected.iter().all(|&id| {
            tree.parent(id) == parent
                && tree
                    .shape(id)
                    .is_some_and(|s| !s.locked && !is_background(s))
        });
    let mut folder = Shape::new(
        id,
        ShapeKind::Group {
            children: Vec::new(),
        },
    );
    folder.stroke = None;
    folder.name = Some(
        name.filter(|name| !name.is_empty())
            .unwrap_or_else(|| default_name(layer)),
    );
    folder.visible = parent_shape.is_none_or(|p| p.visible);
    folder.data.push((FOLDER.into(), id.raw().to_string()));
    set_key(&mut folder.data, PARENT, parent_shape.and_then(token));
    if !folder.visible {
        folder.data.push((OPEN_EYE.into(), "1".into()));
    }
    let mut members = HashSet::new();
    let anchor = if group_selected {
        for &id in &selected {
            members.extend(tree.branch(id).into_iter().map(|s| s.id));
        }
        layer.shapes.iter().rev().find(|s| members.contains(&s.id))
    } else {
        top.and_then(|id| tree.shape(id))
    };
    // A below drop goes before the entire branch. The Background always
    // stays at the bottom.
    let reference = anchor.map(|shape| {
        if !below || is_background(shape) {
            (shape.id, true)
        } else {
            (tree.branch_bottom(layer, shape.id), false)
        }
    });
    let mut cmds = Vec::new();
    if group_selected {
        cmds.extend(
            selected
                .into_iter()
                .filter_map(|id| tree.shape(id))
                .map(|shape| set_parent(shape, Some(&folder))),
        );
    }
    cmds.push(Command::AddShape {
        layer: layer_id,
        shape: folder,
    });
    if let Some((reference, in_front)) = reference {
        cmds.push(Command::OrderRelative {
            shapes: vec![id],
            reference,
            in_front,
        });
    }
    if group_selected {
        cmds.push(Command::OrderRelative {
            shapes: layer
                .shapes
                .iter()
                .filter(|s| members.contains(&s.id))
                .map(|s| s.id)
                .collect(),
            reference: id,
            in_front: false,
        });
    }
    if run(app, "New Layer Group", &cmds) {
        select(app, id, false);
        Some(id)
    } else {
        None
    }
}

pub(super) fn select(app: &mut App, id: ShapeId, extend: bool) {
    let Ok((layer, _)) = app.doc().shape(id) else {
        return;
    };
    let tree = Tree::new(layer);
    let branch = tree.branch(id);
    let mut picked = if extend {
        app.selection.clone()
    } else {
        Vec::new()
    };
    if picked.contains(&id) {
        let members: HashSet<_> = branch.into_iter().map(|s| s.id).collect();
        picked.retain(|id| !members.contains(id));
    } else {
        let selected: HashSet<_> = picked.iter().copied().collect();
        picked.extend(
            branch
                .into_iter()
                .filter(|s| (s.id == id || s.visible) && !selected.contains(&s.id))
                .map(|s| s.id),
        );
    }
    app.picked_layer = Some(layer.id);
    app.select(picked);
}

pub(crate) fn selected_folder(app: &App) -> Option<ShapeId> {
    app.selection
        .iter()
        .rev()
        .copied()
        .find(|id| app.doc().find_shape(*id).is_some_and(is_folder))
}

/// Add hidden descendants at commit time so only visible layers set the transform box.
pub(crate) fn include_hidden_children(app: &App, shapes: &mut Vec<ShapeId>) {
    let mut folders = HashMap::new();
    for &id in &app.selection {
        let Ok((layer, shape)) = app.doc().shape(id) else {
            continue;
        };
        if !layer.locked && is_folder(shape) {
            let (_, ids) = folders
                .entry(layer.id)
                .or_insert_with(|| (layer, Vec::new()));
            ids.push(id);
        }
    }
    if folders.is_empty() {
        return;
    }
    let mut included: HashSet<_> = shapes.iter().copied().collect();
    for (layer, ids) in folders.into_values() {
        let tree = Tree::new(layer);
        for root in tree.roots(ids) {
            shapes.extend(tree.branch(root).into_iter().filter_map(|shape| {
                (!shape.visible
                    && !shape.locked
                    && !is_folder(shape)
                    && !bitmap_layer_locks::is_set(shape, Lock::Position)
                    && included.insert(shape.id))
                .then_some(shape.id)
            }));
        }
    }
}

/// Place a new layer in the selected folder or alongside its reference.
pub(super) fn new_layer_slot(
    app: &App,
    anchor: ShapeId,
    shape: &mut Shape,
    below: bool,
) -> (ShapeId, bool) {
    let Ok((layer, reference)) = app.doc().shape(anchor) else {
        return (anchor, true);
    };
    let folder = is_folder(reference);
    let inside = folder && !below;
    let parent = if inside {
        Some(reference)
    } else if let Some(key) = value(reference, PARENT) {
        layer.shapes.iter().rev().find(|s| token(s) == Some(key))
    } else {
        None
    };
    if let Some(parent) = parent {
        set_key(&mut shape.data, PARENT, token(parent));
        if !parent.visible {
            shape.visible = false;
            set_key(&mut shape.data, OPEN_EYE, Some("1"));
        }
    }
    if below && !is_background(reference) {
        let reference = if folder {
            Tree::new(layer).branch_bottom(layer, anchor)
        } else {
            anchor
        };
        (reference, false)
    } else {
        (anchor, !inside)
    }
}

pub(super) fn can_delete(app: &App, ids: &[ShapeId]) -> bool {
    !ids.is_empty()
        && ids.iter().all(|&id| {
            let Ok((layer, shape)) = app.doc().shape(id) else {
                return false;
            };
            !layer.locked
                && app.page_layers().iter().any(|l| l.id == layer.id)
                && (matches!(shape.kind, ShapeKind::Bitmap { .. }) || is_folder(shape))
                && !shape.locked
                && !is_background(shape)
                && (!is_folder(shape)
                    || Tree::new(layer)
                        .branch(id)
                        .iter()
                        .all(|s| !s.locked && !is_background(s)))
        })
}

pub(super) fn delete(app: &mut App, ids: &[ShapeId]) -> bool {
    if !can_delete(app, ids) {
        return false;
    }
    if let [id] = ids {
        if app.doc().find_shape(*id).is_some_and(|s| !is_folder(s)) {
            return super::bitmap_layer_actions::delete(app, *id);
        }
    }
    let mut deleting: Vec<_> = ids
        .iter()
        .flat_map(|&id| {
            app.doc()
                .shape(id)
                .ok()
                .filter(|(_, s)| is_folder(s))
                .map_or_else(
                    || vec![id],
                    |(layer, _)| {
                        Tree::new(layer)
                            .branch(id)
                            .into_iter()
                            .map(|s| s.id)
                            .collect()
                    },
                )
        })
        .collect();
    deleting.sort_unstable();
    deleting.dedup();
    app.run(Command::DeleteShapes { shapes: deleting });
    let selection = app
        .selection
        .iter()
        .copied()
        .filter(|id| app.doc().find_shape(*id).is_some())
        .collect();
    app.select(selection);
    ids.iter().all(|id| app.doc().find_shape(*id).is_none())
}

pub(super) fn ungroup(app: &mut App, id: ShapeId) {
    let Ok((layer, shape)) = app.doc().shape(id) else {
        return;
    };
    if !is_folder(shape) || !can_delete(app, &[id]) {
        return;
    }
    let tree = Tree::new(layer);
    let parent = tree.parent(id).and_then(|parent| tree.shape(parent));
    let parent_visible = parent.is_none_or(|s| s.visible);
    let children = tree.children(Some(id));
    let mut cmds = Vec::new();
    let picked = children
        .iter()
        .filter(|s| eye_open(s) && parent_visible)
        .map(|s| s.id)
        .collect();
    for &child in children {
        visibility(&tree, child, eye_open(child), parent_visible, &mut cmds);
        set_parent_after_visibility(child, parent, &mut cmds);
    }
    cmds.push(Command::DeleteShapes { shapes: vec![id] });
    if run(app, "Ungroup", &cmds) {
        app.select(picked);
    }
}

fn set_parent_after_visibility(shape: &Shape, parent: Option<&Shape>, cmds: &mut Vec<Command>) {
    if let Some(data) = cmds.iter_mut().rev().find_map(|cmd| match cmd {
        Command::SetObjectData { shape: id, data } if *id == shape.id => Some(data),
        _ => None,
    }) {
        set_key(data, PARENT, parent.and_then(token));
    } else {
        cmds.push(set_parent(shape, parent));
    }
}

#[derive(Clone, Copy)]
pub(super) enum Placement {
    Above,
    Below,
    Inside,
}

fn placement(
    app: &App,
    source: ShapeId,
    target: ShapeId,
    to: Placement,
) -> Option<(LayerId, &Shape, &Shape)> {
    let (src_layer, src) = app.doc().shape(source).ok()?;
    let (dst_layer, dst) = app.doc().shape(target).ok()?;
    if source == target
        || src_layer.id != dst_layer.id
        || src_layer.locked
        || src.locked
        || is_background(src)
        || is_background(dst) && !matches!(to, Placement::Above)
        || matches!(to, Placement::Inside) && (!is_folder(dst) || dst.locked)
        || !app.page_layers().iter().any(|l| l.id == src_layer.id)
        || ![src, dst]
            .iter()
            .any(|s| is_folder(s) || value(s, PARENT).is_some())
    {
        return None;
    }
    Some((src_layer.id, src, dst))
}

pub(super) fn uses_group_order(app: &App, source: ShapeId, target: ShapeId) -> bool {
    [source, target].iter().any(|&id| {
        app.doc()
            .find_shape(id)
            .is_some_and(|shape| is_folder(shape) || value(shape, PARENT).is_some())
    })
}

pub(super) fn can_move(app: &App, source: ShapeId, target: ShapeId, to: Placement) -> bool {
    let Some((layer, src, dst)) = placement(app, source, target, to) else {
        return false;
    };
    let Ok(layer) = app.doc().layer(layer) else {
        return false;
    };
    let tree = Tree::new(layer);
    tree.shape(src.id).is_some()
        && tree.shape(dst.id).is_some()
        && tree
            .branch(src.id)
            .iter()
            .all(|s| s.id != dst.id && !s.locked && !is_background(s))
}

pub(super) fn move_relative(app: &mut App, source: ShapeId, target: ShapeId, to: Placement) {
    if !can_move(app, source, target, to) {
        return;
    }
    let Some((layer, src, dst)) = placement(app, source, target, to) else {
        return;
    };
    let Ok(layer) = app.doc().layer(layer) else {
        return;
    };
    let tree = Tree::new(layer);
    let parent = match to {
        Placement::Inside => Some(dst),
        _ => tree.parent(target).and_then(|id| tree.shape(id)),
    };
    let branch: HashSet<_> = tree.branch(source).into_iter().map(|s| s.id).collect();
    let reference = match to {
        Placement::Below => {
            let dest: HashSet<_> = tree.branch(target).into_iter().map(|s| s.id).collect();
            layer
                .shapes
                .iter()
                .find(|s| dest.contains(&s.id) && !branch.contains(&s.id))
                .map_or(target, |s| s.id)
        }
        _ => target,
    };
    let mut cmds = Vec::new();
    if parent.map(|s| s.id) != tree.parent(source) {
        visibility(
            &tree,
            src,
            eye_open(src),
            parent.is_none_or(|p| p.visible),
            &mut cmds,
        );
        set_parent_after_visibility(src, parent, &mut cmds);
    }
    cmds.push(Command::OrderRelative {
        shapes: layer
            .shapes
            .iter()
            .filter(|s| branch.contains(&s.id))
            .map(|s| s.id)
            .collect(),
        reference,
        in_front: matches!(to, Placement::Above),
    });
    run(app, "Order Objects", &cmds);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(app: &mut App) -> ShapeId {
        let image = image::RgbaImage::from_pixel(4, 3, image::Rgba([25, 90, 160, 255]));
        assert!(app.insert_bitmap_picture(image, None));
        app.selection[0]
    }

    fn stack(app: &App, expanded: bool) -> Vec<(ShapeId, usize)> {
        let layer = app
            .doc()
            .layer(app.active_layer().expect("page layer"))
            .expect("layer");
        rows(layer, |_| expanded)
            .into_iter()
            .map(|(shape, depth)| (shape.id, depth))
            .collect()
    }

    #[test]
    fn bitmap_group_orders_selected_layers_and_collapses_them_as_a_unit() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let first = picture(&mut app);
        let middle = picture(&mut app);
        let last = picture(&mut app);
        app.select(vec![first, last]);
        let group = create(&mut app, None, false).expect("group selected layers");
        assert!(stack(&app, true).starts_with(&[(group, 0), (last, 1), (first, 1), (middle, 0)]));
        assert!(stack(&app, false).starts_with(&[(group, 0), (middle, 0)]));
        let layer = app
            .doc()
            .layer(app.active_layer().expect("page layer"))
            .expect("layer");
        assert_eq!(adjacent(layer, middle, true), Some(group));
        assert_eq!(adjacent(layer, first, false), None);
        app.undo();
        assert!(stack(&app, true).starts_with(&[(last, 0), (middle, 0), (first, 0)]));
        app.redo();
        assert!(stack(&app, true).starts_with(&[(group, 0), (last, 1), (first, 1), (middle, 0)]));
    }

    #[test]
    fn bitmap_group_inherits_visibility_and_keeps_the_childs_eye_state() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let child = picture(&mut app);
        let group = create(&mut app, None, false).expect("empty group");
        move_relative(&mut app, child, group, Placement::Inside);
        assert!(set_visible(&mut app, child, false));
        assert!(set_visible(&mut app, group, false));
        let new = super::super::bitmap_layer_actions::add(&mut app, Some(child), false, None)
            .expect("new layer");
        assert!(stack(&app, true).starts_with(&[(group, 0), (new, 1), (child, 1)]));
        assert!(app
            .doc()
            .find_shape(new)
            .is_some_and(|shape| !shape.visible && eye_open(shape)));
        assert!(set_visible(&mut app, group, true));
        assert!(app.doc().find_shape(new).is_some_and(|shape| shape.visible));
        assert!(app
            .doc()
            .find_shape(child)
            .is_some_and(|shape| !eye_open(shape)));
        app.undo();
        assert!(app
            .doc()
            .find_shape(new)
            .is_some_and(|shape| !shape.visible));
    }

    #[test]
    fn bitmap_group_transform_carries_hidden_children_except_position_locked_layers() {
        use tracedraw_core::{Affine, Vec2};

        let mut app = App::headless();
        app.open_bitmap_editor();
        let visible = picture(&mut app);
        let hidden = picture(&mut app);
        let locked = picture(&mut app);
        app.select(vec![hidden, locked]);
        let inner = create(&mut app, None, false).expect("nested group");
        app.select(vec![visible, inner]);
        let outer = create(&mut app, None, false).expect("outer group");
        assert!(set_visible(&mut app, hidden, false));
        assert!(set_visible(&mut app, locked, false));
        assert!(bitmap_layer_locks::set(
            &mut app,
            locked,
            Lock::Position,
            true
        ));
        select(&mut app, outer, false);
        assert!(app.selection.contains(&visible));
        assert!(!app.selection.contains(&hidden));
        assert!(!app.selection.contains(&locked));

        let transform = |app: &App, id| app.doc().find_shape(id).expect("picture").transform;
        let ids = [visible, hidden, locked];
        let before = ids.map(|id| transform(&app, id));
        let translate = Affine::translate(Vec2::new(10.0, 20.0));
        app.commit_bitmap_object_transform(translate);
        let expected = [translate * before[0], translate * before[1], before[2]];
        assert_eq!(ids.map(|id| transform(&app, id)), expected);
        let hidden_layer = app.doc().find_shape(hidden).expect("hidden picture");
        assert!(!hidden_layer.visible);
        app.undo();
        assert_eq!(ids.map(|id| transform(&app, id)), before);
    }

    #[test]
    fn bitmap_group_moves_its_bottom_child_out_and_protects_locked_members() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let first = picture(&mut app);
        let second = picture(&mut app);
        app.select(vec![first, second]);
        let group = create(&mut app, None, false).expect("group selected layers");
        move_relative(&mut app, first, group, Placement::Below);
        assert!(stack(&app, true).starts_with(&[(group, 0), (second, 1), (first, 0)]));
        app.run(Command::SetLocked {
            shapes: vec![second],
            locked: true,
        });
        assert!(!can_delete(&app, &[group]));
        assert!(!can_move(&app, group, first, Placement::Below));
        app.undo();
        assert!(set_visible(&mut app, second, false));
        assert!(delete(&mut app, &[group]));
        assert!(app.doc().find_shape(group).is_none());
        assert!(app.doc().find_shape(second).is_none());
        app.undo();
        assert!(stack(&app, true).starts_with(&[(group, 0), (second, 1), (first, 0)]));
        assert!(app
            .doc()
            .find_shape(second)
            .is_some_and(|shape| !shape.visible));
    }
}
