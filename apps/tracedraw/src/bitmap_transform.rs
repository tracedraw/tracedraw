//! Object transform controls in the standalone bitmap workspace.

use crate::app::{App, Drag, EditorKind, Handle};
use crate::bitmap_layer_links;
use crate::bitmap_layer_locks::Lock;
use crate::pixel_edit::{Dirty, PixelTool};
use crate::pixel_edit_app::{draw_transform_box, MoveDrag, BOX_GRAB};
use crate::pixel_ops::{self, BoxHandle, Placement};
use crate::ui::before_after::History;
use crate::ui::cursors::{bitmap_rotation_cursor, ToolCursor};
use egui::{Painter, PointerButton, Pos2, Response};
use tracedraw_core::{Affine, Point, Rect, ShapeId, Vec2};

struct ObjectFrame {
    width: u32,
    height: u32,
    origin: Point,
    pixels_per_mm: f64,
}

impl ObjectFrame {
    fn new(app: &App, bounds: Rect) -> Self {
        let (width, height, dpi) = app.bitmap_resolution(bounds);
        let pixels_per_mm = dpi / 25.4;
        let center = bounds.center();
        let origin = Point::new(
            center.x - f64::from(width) / (2.0 * pixels_per_mm),
            center.y + f64::from(height) / (2.0 * pixels_per_mm),
        );
        Self {
            width,
            height,
            origin,
            pixels_per_mm,
        }
    }

    fn bounds(&self) -> Dirty {
        [0, 0, self.width, self.height]
    }

    fn to_page(&self, x: f32, y: f32) -> Point {
        Point::new(
            self.origin.x + f64::from(x) / self.pixels_per_mm,
            self.origin.y - f64::from(y) / self.pixels_per_mm,
        )
    }

    fn center(&self) -> Point {
        self.to_page(self.width as f32 / 2.0, self.height as f32 / 2.0)
    }

    fn to_local(&self, point: Point) -> (f32, f32) {
        (
            ((point.x - self.origin.x) * self.pixels_per_mm) as f32,
            ((self.origin.y - point.y) * self.pixels_per_mm) as f32,
        )
    }

    fn handle_at(&self, app: &App, screen: Pos2, placement: &Placement) -> Option<BoxHandle> {
        let pixels_per_point = self.pixels_per_mm as f32 / app.view.zoom;
        pixel_ops::bitmap_box_hit(
            self.bounds(),
            placement,
            self.to_local(app.view.to_page(screen)),
            BOX_GRAB * pixels_per_point,
        )
    }

    fn paint(&self, app: &App, painter: &Painter, placement: &Placement) {
        draw_transform_box(
            painter,
            &|x, y| app.view.to_screen(self.to_page(x, y)),
            self.bounds(),
            placement,
            false,
        );
    }
}

/// Use the screen-space bisector of the two adjacent edges, including their view mapping.
pub(crate) fn bitmap_corner_cursor(
    x: i8,
    y: i8,
    angle: f32,
    image_to_page: Option<Affine>,
) -> ToolCursor {
    let (sin, cos) = angle.sin_cos();
    let across = egui::vec2(cos, sin) * f32::from(x);
    let down = egui::vec2(-sin, cos) * f32::from(y);
    let outward = image_to_page.map_or(across + down, |map| {
        let [xx, yx, xy, yy, ..] = map.as_coeffs();
        let screen = |v: egui::Vec2| {
            let (x, y) = (f64::from(v.x), f64::from(v.y));
            egui::vec2((xx * x + xy * y) as f32, (-yx * x - yy * y) as f32).normalized()
        };
        screen(across) + screen(down)
    });
    bitmap_rotation_cursor(outward)
}

/// Free Transform keeps only placements until the preview is accepted.
#[derive(Default)]
pub(crate) struct TransformHistory(Option<History<Placement>>);

impl TransformHistory {
    pub(crate) fn record(&mut self, from: Placement, to: Placement) {
        if from != to {
            self.0
                .get_or_insert_with(|| History::new(from))
                .record(&to, true);
        }
    }

    pub(crate) fn can_step(
        &self,
        placement: Placement,
        drag: Option<MoveDrag>,
        redo: bool,
    ) -> bool {
        (!redo && drag.is_some_and(|drag| placement != drag.start))
            || self.0.as_ref().is_some_and(|history| {
                if redo {
                    history.can_redo()
                } else {
                    history.can_undo()
                }
            })
    }

    pub(crate) fn step(
        &mut self,
        placement: &mut Placement,
        drag: &mut Option<MoveDrag>,
        redo: bool,
    ) -> bool {
        if !self.can_step(*placement, *drag, redo) {
            return false;
        }
        if let Some(drag) = drag.take() {
            let changed = *placement != drag.start;
            *placement = drag.start;
            // Undo during a held drag drops only that unfinished gesture.
            if changed && !redo {
                return true;
            }
        }
        if let Some(history) = self.0.as_mut() {
            let previous = if redo { history.redo() } else { history.undo() };
            if let Some(previous) = previous {
                *placement = previous;
            }
        }
        true
    }
}

pub(crate) struct ObjectTransform {
    selection: Vec<ShapeId>,
    frame: ObjectFrame,
    placement: Placement,
    drag: Option<MoveDrag>,
    history: TransformHistory,
}

impl ObjectTransform {
    fn new(app: &App, bounds: Rect) -> Self {
        Self {
            selection: app.selection.clone(),
            frame: ObjectFrame::new(app, bounds),
            placement: Placement::default(),
            drag: None,
            history: TransformHistory::default(),
        }
    }

    fn finish_drag(&mut self) {
        if let Some(drag) = self.drag.take() {
            self.history.record(drag.start, self.placement);
        }
    }

    fn drag_to(&mut self, page: Point, shift: bool) {
        let Some(drag) = self.drag else { return };
        let to = self.frame.to_local(page);
        let from = Pos2::from(drag.from);
        let delta = Pos2::from(to) - from;
        self.placement = if delta == egui::Vec2::ZERO {
            drag.start
        } else if drag.handle == BoxHandle::Move {
            // A whole picture can sit between document pixels at high zoom.
            Placement {
                dx: drag.start.dx + delta.x,
                dy: drag.start.dy + delta.y,
                ..drag.start
            }
        } else {
            let mut target = to;
            if let BoxHandle::Scale(x, y) = drag.handle {
                if x != 0 && y != 0 && !shift {
                    // Constrain the pointer to the diagonal through the fixed corner.
                    // Moving just one axis can shrink the picture as well as enlarge it.
                    let [tl, tr, br, bl] =
                        pixel_ops::placed_corners(drag.b, &drag.start).map(Pos2::from);
                    let diagonal = if x == y { br - tl } else { bl - tr }.normalized();
                    let corner = from + diagonal * delta.dot(diagonal);
                    target = (corner.x, corner.y);
                }
            }
            pixel_ops::drag_box(
                drag.b,
                &drag.start,
                drag.handle,
                drag.from,
                target,
                !shift,
                shift,
            )
        };
    }

    fn valid(&self, app: &App) -> bool {
        self.selection == app.selection && !app.bitmap_selection_is_locked(Lock::Position)
    }

    fn affine(&self) -> Option<Affine> {
        let placement = self.placement;
        if placement.is_identity() {
            return None;
        }
        let frame = &self.frame;
        let center = frame.center();
        let offset = frame.to_page(placement.dx, placement.dy) - frame.origin;
        let (sine, cosine) = f64::from(-placement.angle).to_radians().sin_cos();
        let sx = f64::from(placement.sx);
        let sy = f64::from(placement.sy);
        let linear = Affine::new([cosine * sx, sine * sx, -sine * sy, cosine * sy, 0.0, 0.0]);
        Some(
            Affine::translate(Vec2::new(center.x, center.y) + offset)
                * linear
                * Affine::translate(Vec2::new(-center.x, -center.y)),
        )
    }
}

impl App {
    /// Extends the transform box to visible linked pictures without changing the layer selection.
    pub(crate) fn bitmap_transform_bounds(&self) -> Option<Rect> {
        let selected = self.selection_bounds();
        let ids = bitmap_layer_links::transform_ids(self, &self.selection);
        ids.iter()
            .skip(self.selection.len())
            .filter_map(|&id| self.doc().find_shape(id))
            .filter(|shape| shape.visible && !self.is_clear_bitmap_layer(shape))
            .map(|shape| {
                self.bitmap_selection_bounds(shape).trimmed().map_or_else(
                    || self.own_visual_bounds(shape),
                    |bounds| shape.transform.transform_rect_bbox(bounds),
                )
            })
            .chain(selected)
            .reduce(|a, b| a.union(b))
    }

    pub(crate) fn shows_bitmap_object_handles(&self) -> bool {
        self.editor != EditorKind::Bitmap
            || (self.bitmap_show_transform_controls
                && self
                    .pixel_edit
                    .as_ref()
                    .is_some_and(|edit| edit.tool == PixelTool::Move))
    }

    fn bitmap_move_controls_visible(&self) -> bool {
        self.bitmap_object_mode()
            && self.shows_bitmap_object_handles()
            && self.bitmap_object_transform.is_none()
            && self.text_edit.is_none()
            && self.import_placing.is_none()
            && !self.bitmap_selection_is_locked(Lock::Position)
    }

    pub(crate) fn draw_bitmap_move_controls(&self, painter: &Painter, bounds: Rect) {
        if self.bitmap_move_controls_visible() {
            let bounds = self.bitmap_transform_bounds().unwrap_or(bounds);
            ObjectFrame::new(self, bounds).paint(self, painter, &Placement::default());
        }
    }

    pub(crate) fn draw_bitmap_move_preview(&self, painter: &Painter, affine: Affine) -> bool {
        if !self.bitmap_move_controls_visible() || matches!(self.drag, Drag::Skew { .. }) {
            return false;
        }
        let Some(bounds) = self.bitmap_transform_bounds() else {
            return false;
        };
        let frame = ObjectFrame::new(self, bounds);
        let center = frame.center();
        let (dx, dy) = frame.to_local(affine * center);
        let [xx, yx, xy, yy, ..] = affine.as_coeffs();
        let angle = match self.drag {
            Drag::Rotate { .. } => -yx.atan2(xx).to_degrees() as f32,
            _ => 0.0,
        };
        frame.paint(
            self,
            painter,
            &Placement {
                dx: dx - frame.width as f32 / 2.0,
                dy: dy - frame.height as f32 / 2.0,
                sx: xx.hypot(yx) as f32,
                sy: xy.hypot(yy) as f32,
                angle,
                ..Placement::default()
            },
        );
        true
    }

    pub(crate) fn bitmap_object_handle_rect(&self, bounds: Rect) -> egui::Rect {
        let frame = ObjectFrame::new(self, bounds);
        egui::Rect::from_two_pos(
            self.view.to_screen(frame.origin),
            self.view
                .to_screen(frame.to_page(frame.width as f32, frame.height as f32)),
        )
    }

    fn bitmap_move_hit(&self, screen: Pos2) -> Option<(BoxHandle, Rect)> {
        if !self.bitmap_move_controls_visible() {
            return None;
        }
        let bounds = self.bitmap_transform_bounds()?;
        let frame = ObjectFrame::new(self, bounds);
        Some((
            frame.handle_at(self, screen, &Placement::default())?,
            bounds,
        ))
    }

    pub(crate) fn bitmap_move_scale_handle_at(&self, screen: Pos2) -> Option<Handle> {
        match self.bitmap_move_hit(screen)?.0 {
            BoxHandle::Scale(-1, -1) => Some(Handle::NW),
            BoxHandle::Scale(0, -1) => Some(Handle::N),
            BoxHandle::Scale(1, -1) => Some(Handle::NE),
            BoxHandle::Scale(-1, 0) => Some(Handle::W),
            BoxHandle::Scale(1, 0) => Some(Handle::E),
            BoxHandle::Scale(-1, 1) => Some(Handle::SW),
            BoxHandle::Scale(0, 1) => Some(Handle::S),
            BoxHandle::Scale(1, 1) => Some(Handle::SE),
            _ => None,
        }
    }

    pub(crate) fn bitmap_move_rotation_center_at(&self, screen: Pos2) -> Option<Point> {
        let (handle, bounds) = self.bitmap_move_hit(screen)?;
        matches!(handle, BoxHandle::RotateCorner(..)).then(|| bounds.center())
    }

    pub(crate) fn bitmap_move_rotation_cursor(&self, screen: Option<Pos2>) -> Option<ToolCursor> {
        Some(match self.drag {
            Drag::None => {
                let (BoxHandle::RotateCorner(x, y), _) = self.bitmap_move_hit(screen?)? else {
                    return None;
                };
                bitmap_corner_cursor(x, y, 0.0, None)
            }
            Drag::Rotate {
                start_angle,
                current_angle,
                ..
            } => {
                // Page angles run counter-clockwise; cursor directions use screen Y down.
                let (y, x) = (-start_angle).sin_cos();
                let sign = |offset: f64| if offset.is_sign_negative() { -1 } else { 1 };
                bitmap_corner_cursor(sign(x), sign(y), (start_angle - current_angle) as f32, None)
            }
            _ => return None,
        })
    }

    pub(crate) fn can_transform_bitmap(&self) -> bool {
        if self.editor != EditorKind::Bitmap {
            return false;
        }
        if self.bitmap_object_mode() {
            return self.bitmap_transform_bounds().is_some()
                && !self.bitmap_selection_is_locked(Lock::Position);
        }
        self.pixel_edit.as_ref().is_some_and(|edit| {
            if edit.bitmap_geometry_locked() || edit.pi.active_locked() {
                return false;
            }
            let [left, top, right, bottom] = edit.move_box();
            left < right && top < bottom
        })
    }

    pub(crate) fn begin_bitmap_free_transform(&mut self) {
        if self.bitmap_free_transform_active() || !self.can_transform_bitmap() {
            return;
        }
        self.set_bitmap_pixel_tool(PixelTool::Move);
        self.drag = Drag::None;
        self.rotate_mode = false;
        if self.bitmap_object_mode() {
            if let Some(bounds) = self.bitmap_transform_bounds() {
                self.bitmap_object_transform = Some(ObjectTransform::new(self, bounds));
            }
        } else if let Some(edit) = self.pixel_edit.as_mut() {
            edit.move_selected = true;
            edit.bitmap_free_transform = true;
        }
    }

    pub(crate) fn bitmap_free_transform_active(&self) -> bool {
        self.bitmap_object_transform.is_some()
            || self
                .pixel_edit
                .as_ref()
                .is_some_and(|edit| edit.bitmap_free_transform)
    }

    pub(crate) fn can_step_bitmap_transform(&self, redo: bool) -> bool {
        if let Some(transform) = self.bitmap_object_transform.as_ref() {
            return transform.valid(self)
                && transform
                    .history
                    .can_step(transform.placement, transform.drag, redo);
        }
        self.pixel_edit
            .as_ref()
            .is_some_and(|edit| edit.can_step_bitmap_transform(redo))
    }

    pub(crate) fn step_bitmap_transform(&mut self, redo: bool) {
        if let Some(transform) = self.bitmap_object_transform.as_mut() {
            transform
                .history
                .step(&mut transform.placement, &mut transform.drag, redo);
        } else if let Some(edit) = self.pixel_edit.as_mut() {
            edit.step_bitmap_transform(redo);
        }
    }

    pub(crate) fn finish_bitmap_free_transform(&mut self, apply: bool) {
        if let Some(transform) = self.bitmap_object_transform.take() {
            if apply && transform.valid(self) {
                if let Some(affine) = transform.affine() {
                    self.commit_bitmap_object_transform(affine);
                }
            }
        }
        if let Some(edit) = self.pixel_edit.as_mut() {
            edit.finish_bitmap_transform(apply);
        }
    }

    pub(crate) fn bitmap_object_transform_input(&mut self, response: &Response) -> bool {
        let Some(mut transform) = self.bitmap_object_transform.take() else {
            return false;
        };
        if !transform.valid(self) {
            return false;
        }
        // An explicit transform owns its handle on press. Both button events can
        // arrive in one frame, even followed by a hover somewhere else.
        let (buttons, pointer, down, shift) = response.ctx.input(|input| {
            let buttons = input
                .events
                .iter()
                .filter_map(|event| match *event {
                    egui::Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers,
                    } => Some((pos, pressed, modifiers.shift)),
                    _ => None,
                })
                .collect::<Vec<_>>();
            (
                buttons,
                input.pointer.interact_pos(),
                input.pointer.primary_down(),
                input.modifiers.shift,
            )
        });
        for (pos, pressed, shift) in buttons {
            let page = self.view.to_page(pos);
            if pressed {
                if response.enabled()
                    && response.interact_rect.contains(pos)
                    && response
                        .ctx
                        .layer_id_at(pos)
                        .is_none_or(|layer| layer == response.layer_id)
                {
                    transform.drag = transform
                        .frame
                        .handle_at(self, pos, &transform.placement)
                        .map(|handle| MoveDrag {
                            handle,
                            from: transform.frame.to_local(page),
                            start: transform.placement,
                            b: transform.frame.bounds(),
                        });
                }
            } else {
                transform.drag_to(page, shift);
                transform.finish_drag();
            }
        }
        if down {
            if let Some(pos) = pointer {
                transform.drag_to(self.view.to_page(pos), shift);
            }
        } else {
            transform.finish_drag();
        }
        let cursor_pos = if transform.drag.is_some() {
            pointer
        } else {
            response.hover_pos()
        };
        if let Some(pos) = cursor_pos {
            let handle = transform
                .drag
                .map(|drag| drag.handle)
                .or_else(|| transform.frame.handle_at(self, pos, &transform.placement));
            crate::pixel_edit_app::show_bitmap_transform_cursor(
                &response.ctx,
                handle,
                &transform.placement,
                None,
                Some(pos),
            );
        }
        self.bitmap_object_transform = Some(transform);
        true
    }

    pub(crate) fn bitmap_object_transform_preview(&self) -> Option<Affine> {
        self.bitmap_object_transform
            .as_ref()
            .filter(|transform| transform.valid(self))?
            .affine()
    }

    pub(crate) fn draw_bitmap_object_transform(&self, painter: &egui::Painter) -> bool {
        let Some(transform) = self
            .bitmap_object_transform
            .as_ref()
            .filter(|transform| transform.valid(self))
        else {
            return false;
        };
        transform.frame.paint(self, painter, &transform.placement);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};
    use tracedraw_core::ShapeKind;

    fn assert_rect(actual: Rect, expected: Rect) {
        let bottom_right = |r: Rect| Point::new(r.x1, r.y1);
        assert!((actual.origin() - expected.origin()).hypot() < 1e-9);
        assert!((bottom_right(actual) - bottom_right(expected)).hypot() < 1e-9);
    }

    fn assert_visible_transform(app: &mut App, id: ShapeId, visible: Rect, clear: Point) {
        assert_eq!(
            app.pick_at(clear),
            None,
            "transparent padding is not pickable"
        );
        assert_eq!(app.pick_at(visible.center()), Some(id));
        assert_rect(app.selection_bounds().expect("selection bounds"), visible);
        let outlined = crate::canvas::transform_outline_paths(
            app,
            app.doc().find_shape(id).expect("bitmap layer"),
            Affine::IDENTITY,
        );
        let outline = outlined.first().expect("transform outline");
        assert_rect(kurbo::Shape::bounding_box(outline), visible);

        let outside_corner =
            app.bitmap_object_handle_rect(visible).right_top() + egui::vec2(11.0, -11.0);
        let pivot = app
            .bitmap_move_rotation_center_at(outside_corner)
            .expect("rotation area beside the visible corner");
        assert!((pivot - visible.center()).hypot() < 1e-9);

        app.begin_bitmap_free_transform();
        let transform = app
            .bitmap_object_transform
            .as_mut()
            .expect("free transform");
        assert!((transform.frame.center() - visible.center()).hypot() < 1e-9);
        transform.placement.angle = 45.0;
        let rotated = transform.affine().expect("rotation affine");
        assert!((rotated * visible.center() - visible.center()).hypot() < 1e-9);
        app.finish_bitmap_free_transform(false);
    }

    #[test]
    fn bitmap_corner_cursor_uses_the_bisector_of_transformed_edges() {
        let image_to_page = Affine::new([20.0, 0.0, 0.0, -1.0, 200.0, 30.0]);
        for (x, y, direction) in [(-1, -1, 10), (1, -1, 14), (1, 1, 2), (-1, 1, 6)] {
            assert_eq!(
                bitmap_corner_cursor(x, y, 0.0, Some(image_to_page)),
                ToolCursor::BitmapRotate(direction),
            );
            assert_eq!(
                bitmap_corner_cursor(x, y, std::f32::consts::FRAC_PI_2, Some(image_to_page)),
                ToolCursor::BitmapRotate((direction + 4) % 16),
            );
        }
        let mirrored = Affine::new([-1.0, 0.0, 0.0, -1.0, 0.0, 0.0]);
        assert_eq!(
            bitmap_corner_cursor(1, -1, 0.0, Some(mirrored)),
            ToolCursor::BitmapRotate(10),
        );
    }

    #[test]
    fn imported_bitmap_controls_follow_visible_pixels() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        app.view.zoom = 11.0;
        app.bitmap_show_transform_controls = true;
        let picture = RgbaImage::from_fn(80, 60, |x, y| {
            if (8..46).contains(&x) && (22..48).contains(&y) {
                Rgba([30, 40, 50, if x == 8 { 1 } else { 255 }])
            } else {
                Rgba([0; 4])
            }
        });
        assert!(app.insert_bitmap_picture(picture.clone(), Some(Point::new(40.0, 40.0))));
        let id = app.selection[0];
        let shape = app.doc().find_shape(id).expect("imported bitmap");
        let ShapeKind::Bitmap { rect, png, .. } = &shape.kind else {
            panic!("expected an imported bitmap");
        };
        let rect = *rect;
        let png = png.clone();
        let visible = Rect::new(
            rect.x0 + rect.width() * (8.0 / 80.0),
            rect.y1 - rect.height() * (48.0 / 60.0),
            rect.x0 + rect.width() * (46.0 / 80.0),
            rect.y1 - rect.height() * (22.0 / 60.0),
        );
        let clear = Point::new(rect.x1 - 1.0, rect.y1 - 1.0);
        assert_visible_transform(&mut app, id, visible, clear);
        assert_eq!(crate::bitmap_fx::decode(&png), Some(picture));
        assert_eq!(
            app.doc().find_shape(id).expect("same bitmap").bounds(),
            rect
        );
    }

    #[test]
    fn painted_bitmap_controls_follow_ink_on_a_page_sized_layer() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        app.view.zoom = 11.0;
        app.bitmap_show_transform_controls = true;
        let id = crate::ui::bitmap_layer_actions::add(&mut app, None, false, None)
            .expect("blank drawing layer");
        app.select(vec![id]);
        app.choose_bitmap_tool(PixelTool::Brush);
        let edit = app.pixel_edit.as_mut().expect("editing the blank layer");
        let [left, top, right, bottom] = [43, 118, 136, 210];
        let visible = Rect::from_points(
            edit.to_page(left as f32, top as f32),
            edit.to_page(right as f32, bottom as f32),
        );
        let clear = edit.to_page(300.5, 300.5);
        assert!(edit.apply(false, |image| {
            for y in top..bottom {
                for x in left..right {
                    image.img.put_pixel(x, y, Rgba([35, 55, 215, 255]));
                }
            }
            Some([left, top, right, bottom])
        }));
        let page = app.page_rect();
        app.choose_bitmap_tool(PixelTool::Move);
        assert_visible_transform(&mut app, id, visible, clear);
        assert_eq!(
            app.doc().find_shape(id).expect("paint layer").bounds(),
            page
        );
    }
}
