//! Draw shapes into independent layers in the standalone bitmap workspace.

use crate::app::{App, Drag, EditorKind};
use crate::bitmap_layer_kind::{Kind, KIND_KEY};
use crate::common_shapes::CommonShape;
use crate::i18n::tr;
use crate::pixel_edit::{BrushOpts, PixelTool};
use egui::{CursorIcon, Event, Key, PointerButton, Response};
use tracedraw_core::geometry::{self, PathEl};
use tracedraw_core::{BezPath, Command, Point, Rect, Shape, ShapeKind};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BitmapShape {
    Rect,
    Ellipse,
    Triangle,
    Polygon,
    Star,
    Line,
    Custom,
}

impl BitmapShape {
    pub(crate) const ALL: [Self; 7] = [
        Self::Rect,
        Self::Ellipse,
        Self::Triangle,
        Self::Polygon,
        Self::Star,
        Self::Line,
        Self::Custom,
    ];

    pub(crate) fn next(self) -> Self {
        Self::ALL
            .windows(2)
            .find_map(|pair| match pair {
                [current, next] if *current == self => Some(*next),
                _ => None,
            })
            .unwrap_or(Self::Rect)
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Rect => "pixel.shape.rect",
            Self::Ellipse => "pixel.shape.ellipse",
            Self::Triangle => "shape.triangle",
            Self::Polygon => "pixel.shape.polygon",
            Self::Star => "tool.star",
            Self::Line => "pixel.shape.line",
            Self::Custom => "bitmap.shape.custom",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ShapeOptions {
    pub(crate) kind: BitmapShape,
    pub(crate) preset: CommonShape,
}

impl Default for ShapeOptions {
    fn default() -> Self {
        Self {
            kind: BitmapShape::Rect,
            preset: CommonShape::Heart,
        }
    }
}

impl App {
    pub(crate) fn bitmap_shape_options(&self) -> ShapeOptions {
        self.pixel_edit
            .as_ref()
            .map_or(self.bitmap_shape, |edit| edit.bitmap_shape)
    }

    pub(crate) fn choose_bitmap_shape(&mut self, kind: BitmapShape) {
        if self.editor == EditorKind::Bitmap {
            self.choose_bitmap_tool(PixelTool::Shape);
            if let Some(edit) = self.pixel_edit.as_mut() {
                edit.bitmap_shape.kind = kind;
            }
        }
    }
}

pub(crate) fn cancel(app: &mut App) {
    if matches!(app.drag, Drag::BitmapShape { .. }) {
        app.drag = Drag::None;
    }
}

pub(crate) fn pointer(app: &mut App, response: &Response) -> bool {
    let Some(edit) = app.pixel_edit.as_ref() else {
        return false;
    };
    if edit.tool != PixelTool::Shape {
        cancel(app);
        return false;
    }
    let options = edit.opts;
    if response.hovered() || matches!(app.drag, Drag::BitmapShape { .. }) {
        response.ctx.set_cursor_icon(CursorIcon::Crosshair);
    }
    let (escape, down, released, edges) = response.ctx.input(|input| {
        // egui can omit drag signals when button transitions share a frame.
        // Read the raw positions and keep their order across consecutive drags.
        let released = input.pointer.primary_released();
        let edges = if input.pointer.primary_pressed() || released {
            input
                .events
                .iter()
                .filter_map(|event| match *event {
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        ..
                    } => Some((pos, pressed)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        (
            input.key_pressed(Key::Escape),
            input.pointer.primary_down(),
            released,
            edges,
        )
    });
    if escape || !response.enabled() {
        cancel(app);
        return true;
    }
    // Any release in the frame clears egui's button-down response, even
    // when the final pointer event presses the button again.
    let can_start = response.is_pointer_button_down_on() || released;
    for (pos, pressed) in edges {
        if pressed {
            if can_start
                && response.interact_rect.contains(pos)
                && response
                    .ctx
                    .layer_id_at(pos)
                    .is_none_or(|id| id == response.layer_id)
            {
                let start = app.view.to_page(pos);
                if !app.masks_outside_page() || app.page_rect().contains(start) {
                    app.drag = Drag::BitmapShape {
                        start,
                        current: start,
                    };
                }
            }
        } else if let Drag::BitmapShape { start, .. } = app.drag {
            let end = app.view.to_page(pos);
            cancel(app);
            commit(app, start, end, options);
        }
    }
    if !down {
        cancel(app);
    } else if let (Drag::BitmapShape { current, .. }, Some(pos)) =
        (&mut app.drag, app.pointer_screen)
    {
        *current = app.view.to_page(pos);
    }
    true
}

fn aligned_geometry(app: &App, start: Point, end: Point) -> Option<(Point, Point, Rect)> {
    let density = app.document_dpi().max(1.0) / 25.4;
    let aligned = |p: Point| {
        Point::new(
            (p.x * density).round() / density,
            (p.y * density).round() / density,
        )
    };
    let (start, end) = (aligned(start), aligned(end));
    if !start.is_finite() || !end.is_finite() {
        return None;
    }
    let rect = Rect::from_points(start, end);
    if !(rect.width().is_finite() && rect.height().is_finite()) {
        return None;
    }
    let valid = if app.bitmap_shape_options().kind == BitmapShape::Line {
        start != end
    } else {
        rect.width() > 0.0 && rect.height() > 0.0
    };
    valid.then_some((start, end, rect))
}

pub(crate) fn bounds(app: &App, start: Point, end: Point) -> Option<Rect> {
    aligned_geometry(app, start, end).map(|(_, _, bounds)| bounds)
}

fn path(options: ShapeOptions, start: Point, end: Point, rect: Rect, sides: u32) -> BezPath {
    match options.kind {
        BitmapShape::Rect => geometry::rect_path(rect, 0.0),
        BitmapShape::Ellipse => geometry::ellipse_path(rect),
        BitmapShape::Triangle => CommonShape::Triangle.path(rect),
        BitmapShape::Polygon | BitmapShape::Star => {
            let sharpness = if options.kind == BitmapShape::Star {
                0.5
            } else {
                0.0
            };
            let ellipse = geometry::polygon_rect_for_bounds(rect, sides, sharpness);
            geometry::polygon_path(ellipse, sides, sharpness)
        }
        BitmapShape::Line => geometry::polyline_path(&[start, end], false),
        BitmapShape::Custom => options.preset.path(rect),
    }
}

pub(crate) fn preview(app: &App, start: Point, end: Point) -> Option<BezPath> {
    let (start, end, rect) = aligned_geometry(app, start, end)?;
    let sides = app.pixel_edit.as_ref()?.opts.sides;
    Some(path(app.bitmap_shape_options(), start, end, rect, sides))
}

fn rasterize(
    path: &BezPath,
    rect: Rect,
    size: (u32, u32),
    fill: Option<[u8; 4]>,
    outline: Option<([u8; 4], f32)>,
) -> Option<image::RgbaImage> {
    let (width, height) = size;
    let scale_x = f64::from(width) / rect.width();
    let scale_y = f64::from(height) / rect.height();
    let point = |p: Point| {
        (
            ((p.x - rect.x0) * scale_x) as f32,
            ((rect.y1 - p.y) * scale_y) as f32,
        )
    };
    let mut raster_path = tiny_skia::PathBuilder::new();
    for element in path.elements() {
        match *element {
            PathEl::MoveTo(p) => {
                let (x, y) = point(p);
                raster_path.move_to(x, y);
            }
            PathEl::LineTo(p) => {
                let (x, y) = point(p);
                raster_path.line_to(x, y);
            }
            PathEl::QuadTo(control, to) => {
                let (cx, cy) = point(control);
                let (x, y) = point(to);
                raster_path.quad_to(cx, cy, x, y);
            }
            PathEl::CurveTo(first, second, to) => {
                let (cx, cy) = point(first);
                let (dx, dy) = point(second);
                let (x, y) = point(to);
                raster_path.cubic_to(cx, cy, dx, dy, x, y);
            }
            PathEl::ClosePath => raster_path.close(),
        }
    }
    let raster_path = raster_path.finish()?;
    let mut pixels = tiny_skia::Pixmap::new(width, height)?;
    let transform = tiny_skia::Transform::identity();
    let paint = |[r, g, b, a]: [u8; 4]| {
        let mut paint = tiny_skia::Paint::default();
        paint.anti_alias = true;
        paint.set_color_rgba8(r, g, b, a);
        paint
    };
    if let Some(color) = fill {
        pixels.fill_path(
            &raster_path,
            &paint(color),
            tiny_skia::FillRule::EvenOdd,
            transform,
            None,
        );
    }
    if let Some((color, width)) = outline {
        let stroke = tiny_skia::Stroke {
            width,
            line_join: tiny_skia::LineJoin::Round,
            ..Default::default()
        };
        pixels.stroke_path(&raster_path, &paint(color), &stroke, transform, None);
    }
    if !pixels.pixels().iter().any(|pixel| pixel.alpha() != 0) {
        return None;
    }
    let rgba = pixels
        .pixels()
        .iter()
        .flat_map(|pixel| {
            let color = pixel.demultiply();
            [color.red(), color.green(), color.blue(), color.alpha()]
        })
        .collect();
    image::RgbaImage::from_raw(width, height, rgba)
}

fn commit(app: &mut App, start: Point, end: Point, options: BrushOpts) {
    let Some((start, end, rect)) = aligned_geometry(app, start, end) else {
        return;
    };
    let kind = app.bitmap_shape_options().kind;
    let line = kind == BitmapShape::Line;
    let color_at_opacity = |mut color: [u8; 4]| {
        color[3] = (f32::from(color[3]) * options.opacity).round() as u8;
        (color[3] != 0).then_some(color)
    };
    let fill = (options.shape_fill && !line)
        .then_some(options.color)
        .and_then(color_at_opacity);
    let outline = if line {
        color_at_opacity(options.color)
    } else if options.shape_outline {
        color_at_opacity(options.outline_color)
    } else {
        None
    };
    if fill.is_none() && outline.is_none() {
        return;
    }
    let Some(layer) = app
        .active_layer()
        .filter(|&id| app.doc().layer(id).is_ok_and(|l| l.visible))
    else {
        app.status = tr("pixel.status.layer_locked");
        return;
    };

    // Rasterize only the shape's own bounds at release. The drag preview
    // needs no picture, and the layer stays small even on a large page.
    let density = app.document_dpi().max(1.0) / 25.4;
    let line_width = if options.line_width.is_finite() {
        options.line_width.clamp(0.5, 200.0)
    } else {
        4.0
    };
    let padding = if outline.is_some() {
        (f64::from(line_width) / 2.0).ceil() / density
    } else {
        0.0
    };
    let outer = rect.inflate(padding, padding);
    let (width, height, dpi) = app.bitmap_resolution(outer);
    let path = path(app.bitmap_shape_options(), start, end, rect, options.sides);
    let outline = outline.map(|color| {
        (
            color,
            line_width * (dpi / app.document_dpi().max(1.0)) as f32,
        )
    });
    let Some(pixels) = rasterize(&path, outer, (width, height), fill, outline) else {
        return;
    };
    let Some(png) = crate::bitmap_fx::encode(&pixels) else {
        app.status = tr("pixel.status.unreadable");
        return;
    };
    if !app.bitmap_object_mode() {
        app.finish_bitmap_workspace_edit();
        app.ensure_bitmap_editor();
        app.set_bitmap_pixel_tool(PixelTool::Shape);
    }
    let id = app.engine.new_shape_id();
    let mut shape = Shape::new(
        id,
        ShapeKind::Bitmap {
            rect: outer,
            width_px: width,
            height_px: height,
            png: png.into(),
            fx: None,
        },
    );
    shape.stroke = None;
    shape.name = Some(tr(kind.key()));
    shape
        .data
        .push((KIND_KEY.into(), Kind::Shape.bit().to_string()));
    let add = Command::AddShape { layer, shape };
    let above = app.selection.last().copied().filter(|&id| {
        app.doc()
            .locate(id)
            .is_ok_and(|(current, _)| current == layer)
    });
    let result = if let Some(reference) = above {
        app.engine.run_batch(
            "Create Object",
            &[
                add,
                Command::OrderRelative {
                    shapes: vec![id],
                    reference,
                    in_front: true,
                },
            ],
        )
    } else {
        app.engine.run(&add)
    };
    if let Err(err) = result {
        app.status = err.to_string();
        return;
    }
    app.select(vec![id]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitmap_layer_kind;

    fn units(app: &App, x: f64, y: f64) -> Point {
        let step = 25.4 / app.document_dpi();
        Point::new(x * step, y * step)
    }

    #[test]
    fn bitmap_rectangle_uses_document_pixels_and_keeps_drawing_beyond_the_page() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let start = units(&app, -5.3, 9.1);
        let end = units(&app, 8.2, 4.7);
        let options = BrushOpts {
            color: [200, 35, 11, 255],
            ..Default::default()
        };

        let degenerate = units(&app, -5.2, 4.7);
        let step = app.engine.last_step_id();
        commit(&mut app, start, degenerate, options);
        assert_eq!(app.engine.last_step_id(), step);
        commit(&mut app, start, end, options);

        let [id] = app.selection.as_slice() else {
            panic!("rectangle layer selection");
        };
        let shape = app.doc().find_shape(*id).expect("rectangle layer");
        assert_eq!(bitmap_layer_kind::kind(shape), Kind::Shape);
        let ShapeKind::Bitmap {
            rect,
            width_px,
            height_px,
            png,
            ..
        } = &shape.kind
        else {
            panic!("rectangle layer bitmap");
        };
        assert_eq!((*width_px, *height_px), (13, 4));
        let expected = Rect::from_points(units(&app, -5.0, 5.0), units(&app, 8.0, 9.0));
        for (actual, expected) in [
            (rect.x0, expected.x0),
            (rect.y0, expected.y0),
            (rect.x1, expected.x1),
            (rect.y1, expected.y1),
        ] {
            assert!((actual - expected).abs() < 1.0e-9);
        }
        let pixels = crate::bitmap_fx::decode(png).expect("rectangle pixels");
        assert!(pixels.pixels().all(|p| p.0 == options.color));
    }

    #[test]
    fn bitmap_shapes_draw_closed_shapes_and_axis_aligned_lines() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let options = BrushOpts {
            color: [200, 35, 11, 255],
            ..Default::default()
        };
        let start = units(&app, 20.0, 20.0);
        let opposite = units(&app, 60.0, 60.0);
        let mut added = Vec::new();
        for kind in BitmapShape::ALL {
            app.choose_bitmap_shape(kind);
            assert!(app.bitmap_object_mode());
            let end = if kind == BitmapShape::Line {
                units(&app, 60.0, 20.0)
            } else {
                opposite
            };
            commit(&mut app, start, end, options);
            let [id] = app.selection.as_slice() else {
                panic!("a new shape is selected");
            };
            assert!(!added.contains(id));
            added.push(*id);
            let shape = app.doc().find_shape(*id).expect("created bitmap shape");
            assert_eq!(shape.name.as_deref(), Some(tr(kind.key()).as_str()));
            assert_eq!(bitmap_layer_kind::kind(shape), Kind::Shape);
            let ShapeKind::Bitmap { png, .. } = &shape.kind else {
                panic!("a bitmap shape layer");
            };
            let pixels = crate::bitmap_fx::decode(png).expect("shape pixels");
            assert!(pixels.pixels().any(|pixel| pixel.0 == options.color));
            if kind != BitmapShape::Rect {
                assert!(pixels.pixels().any(|pixel| pixel.0[3] == 0));
            }
        }

        app.choose_bitmap_shape(BitmapShape::Line);
        let vertical = units(&app, 20.0, 60.0);
        commit(&mut app, start, vertical, options);
        let [id] = app.selection.as_slice() else {
            panic!("a new line is selected");
        };
        let line = app.doc().find_shape(*id).expect("vertical shape layer");
        assert!(line.bounds().height() > line.bounds().width());
        assert!(!added.contains(id));
    }

    #[test]
    fn bitmap_shapes_remember_the_selected_shape_per_document_tab() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let first = app.active_doc;
        app.choose_bitmap_shape(BitmapShape::Ellipse);

        app.open_document(
            tracedraw_core::Document::new("Second", tracedraw_core::Size::new(100.0, 100.0)),
            None,
        );
        app.open_bitmap_editor();
        let second = app.active_doc;
        assert_ne!(first, second);
        app.choose_bitmap_shape(BitmapShape::Line);
        app.switch_document(first);
        assert_eq!(app.bitmap_shape_options().kind, BitmapShape::Ellipse);
        app.switch_document(second);
        assert_eq!(app.bitmap_shape_options().kind, BitmapShape::Line);
    }

    #[test]
    fn bitmap_rectangle_inserts_above_selection_as_a_single_step() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let first = units(&app, 10.0, 10.0);
        let second = units(&app, 20.0, 20.0);
        let options = BrushOpts::default();
        commit(&mut app, first, second, options);
        let bottom = app.selection[0];
        commit(&mut app, first, second, options);
        let top = app.selection[0];
        app.select(vec![bottom]);
        commit(&mut app, first, second, options);
        let middle = app.selection[0];
        let (layer, _) = app.doc().locate(bottom).expect("bottom layer");
        let order = |app: &App| {
            app.doc()
                .layer(layer)
                .unwrap()
                .shapes
                .iter()
                .map(|shape| shape.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(order(&app), [bottom, middle, top]);
        app.undo();
        assert_eq!(order(&app), [bottom, top]);
        app.redo();
        assert_eq!(order(&app), [bottom, middle, top]);
    }
}
