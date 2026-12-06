use super::{pointer, Workspace, FIRST_COLOR, INK, REDO_SHORTCUT, TRANSFORM_BLUE};
use crate::{ops::PreparedImage, soft_canvas::Textures};
use egui::{epaint::ClippedShape, Event, Key, Modifiers, Pos2, Rect, Vec2};
use image::RgbaImage;
use tracedraw_core::{Point, ShapeId};

struct Picture {
    ui: Workspace,
    id: ShapeId,
    outline: Rect,
    image: Rect,
    marker: Point,
}

impl Picture {
    fn open(size: (u32, u32), dpi: f64, view_zoom: Option<f32>) -> Self {
        let (width, height) = size;
        let image = RgbaImage::from_fn(width, height, |x, y| {
            if (width * 5 / 8..width * 7 / 8).contains(&x)
                && (height * 3 / 8..height * 5 / 8).contains(&y)
            {
                INK
            } else {
                FIRST_COLOR
            }
        });
        let mut ui = Workspace::open(Some(Textures::default()));
        let center = ui.app.page_rect().center();
        let layer = ui.app.active_layer().expect("picture layer");
        let prepared = PreparedImage::encode_for_bitmap(image).expect("transform test picture");
        let id = ui
            .app
            .place_prepared_image(prepared, None, Some((dpi, dpi)), center, layer)
            .expect("selected picture");
        if let Some(zoom) = view_zoom {
            let device_zoom = ui.app.document_dpi() as f32 / 25.4 * zoom;
            let canvas_center = ui.app.view.to_screen(center);
            ui.app
                .view
                .zoom_at(canvas_center, device_zoom / ui.app.view.zoom);
        }
        let bounds = ui.app.selection_bounds().expect("picture bounds");
        let image = ui.app.view.rect_to_screen(bounds);
        let outline = ui.app.bitmap_object_handle_rect(bounds);
        // Sample inside a source pixel, away from the high-zoom grid lines.
        let half_pixel = 25.4 / dpi / 2.0;
        let marker = Point::new(
            center.x + bounds.width() / 4.0 + half_pixel,
            center.y + half_pixel,
        );
        ui.assert_canvas_pixels(&[(marker, INK.0)]);
        ui.key(Key::T, Modifiers::COMMAND);
        assert!(ui.app.bitmap_free_transform_active());
        Self {
            ui,
            id,
            outline,
            image,
            marker,
        }
    }

    fn assert_frame(&self, shapes: Vec<ClippedShape>, map: impl Fn(Pos2) -> Pos2) {
        assert!(
            handles_follow(&shapes, self.outline, &map),
            "stale transform handles"
        );
        let view = &self.ui.app.view;
        let marker = view.to_page(map(view.to_screen(self.marker)));
        self.ui
            .assert_canvas_pixels_in_frame(shapes, &[(marker, INK.0)]);
    }

    fn assert_texture_frame(&self, shapes: Vec<ClippedShape>, map: impl Fn(Pos2) -> Pos2) {
        assert!(
            picture_follows(&shapes, self.image, &map),
            "stale picture texture"
        );
        self.assert_frame(shapes, map);
    }
}

fn corners(rect: Rect) -> [Pos2; 4] {
    [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ]
}

fn handles_follow(shapes: &[ClippedShape], outline: Rect, map: &impl Fn(Pos2) -> Pos2) -> bool {
    let handles = [
        outline.left_top(),
        outline.center_top(),
        outline.right_top(),
        outline.right_center(),
        outline.right_bottom(),
        outline.center_bottom(),
        outline.left_bottom(),
        outline.left_center(),
    ];
    handles.map(map).into_iter().all(|expected| {
        shapes.iter().any(|clipped| {
            matches!(&clipped.shape, egui::Shape::Rect(rect)
                if rect.stroke.color == TRANSFORM_BLUE
                    && rect.fill == egui::Color32::WHITE
                    && (rect.rect.width() - 7.0).abs() < 0.1
                    && rect.rect.center().distance(expected) < 0.06
                    && clipped.clip_rect.contains(expected))
        })
    })
}

fn picture_follows(shapes: &[ClippedShape], image: Rect, map: &impl Fn(Pos2) -> Pos2) -> bool {
    let expected = corners(image).map(map);
    shapes.iter().any(|clipped| {
        matches!(&clipped.shape, egui::Shape::Mesh(mesh)
        if mesh.texture_id != egui::TextureId::default()
            && mesh.vertices.len() == 4
            && expected.iter().all(|corner| {
                mesh.vertices.iter().any(|v| v.pos.distance(*corner) < 0.06)
            }))
    })
}

fn rotate(point: Pos2, pivot: Pos2, sin: f32, cos: f32) -> Pos2 {
    let offset = point - pivot;
    pivot
        + egui::vec2(
            offset.x * cos - offset.y * sin,
            offset.x * sin + offset.y * cos,
        )
}

#[test]
fn first_move_uses_button_coordinates_when_events_share_a_frame() {
    let mut picture = Picture::open((120, 80), 300.0, Some(0.9));
    let from = picture.outline.center();
    let first_delta = egui::vec2(1.0, 0.0);
    let first = from + first_delta;
    let release_delta = egui::vec2(2.0, -1.0);
    let release = from + release_delta;
    let after = from + egui::vec2(40.0, 24.0);
    let original = picture.ui.app.engine.last_step_id();

    let shapes = picture.ui.frame(vec![
        Event::PointerMoved(from),
        pointer(from, true),
        Event::PointerMoved(first),
    ]);
    picture.assert_texture_frame(shapes, |point| point + first_delta);
    assert_eq!(picture.ui.app.engine.last_step_id(), original);

    let shapes = picture
        .ui
        .frame(vec![pointer(release, false), Event::PointerMoved(after)]);
    picture.assert_frame(shapes, |point| point + release_delta);
    assert_eq!(picture.ui.app.engine.last_step_id(), original);

    picture.ui.undo();
    assert_eq!(picture.ui.app.engine.last_step_id(), original);
    assert!(!picture.ui.app.can_step_bitmap_transform(false));
    let shapes = picture.ui.frame(Vec::new());
    assert!(handles_follow(&shapes, picture.outline, &|point| point));
    picture.ui.key(Key::Z, REDO_SHORTCUT);
    let shapes = picture.ui.frame(Vec::new());
    picture.assert_frame(shapes, |point| point + release_delta);

    picture.ui.key(Key::Enter, Modifiers::NONE);
    let committed = picture
        .ui
        .app
        .engine
        .last_step_id()
        .expect("transform step");
    assert_eq!(picture.ui.app.engine.step_below(committed), original);
    let view = &picture.ui.app.view;
    let expected = view.to_page(release) - view.to_page(from);
    let moved = picture
        .ui
        .app
        .doc()
        .find_shape(picture.id)
        .expect("moved picture");
    assert!((moved.transform * picture.marker - picture.marker - expected).hypot() < 1e-5);
    picture.ui.undo();
    assert_eq!(picture.ui.app.engine.last_step_id(), original);
    let restored = picture
        .ui
        .app
        .doc()
        .find_shape(picture.id)
        .expect("restored picture");
    assert_eq!(restored.transform, tracedraw_core::Affine::IDENTITY);
    picture.ui.assert_canvas_pixels(&[(picture.marker, INK.0)]);
}

#[test]
fn pressing_and_releasing_in_place_leaves_transform_history_empty() {
    let mut picture = Picture::open((120, 80), 300.0, Some(0.9));
    let from = picture.outline.right_center();
    let after = from + egui::vec2(16.0, 0.0);
    let original = picture.ui.app.engine.last_step_id();
    let shapes = picture.ui.frame(vec![
        Event::PointerMoved(from),
        pointer(from, true),
        pointer(from, false),
        Event::PointerMoved(after),
    ]);
    assert!(handles_follow(&shapes, picture.outline, &|point| point));
    picture
        .ui
        .assert_canvas_pixels_in_frame(shapes, &[(picture.marker, INK.0)]);
    assert!(!picture.ui.app.can_step_bitmap_transform(false));
    picture.ui.key(Key::Enter, Modifiers::NONE);
    assert_eq!(picture.ui.app.engine.last_step_id(), original);
}

#[test]
fn first_motion_at_document_zoom_moves_the_painted_marker() {
    let mut picture = Picture::open((120, 80), 300.0, Some(1.0));
    let view = picture.ui.app.view;
    let probe = |fraction| {
        let x = picture.image.left() + picture.image.width() * fraction + 2.0;
        view.to_page(egui::pos2(x, picture.image.center().y))
    };
    let previous = probe(5.0 / 8.0);
    let next = probe(7.0 / 8.0);
    picture
        .ui
        .assert_canvas_pixels(&[(previous, INK.0), (next, FIRST_COLOR.0)]);

    let from = picture.outline.center();
    let delta = egui::vec2(4.0, 0.0);
    picture.ui.press_at(from);
    let shapes = picture.ui.frame(vec![Event::PointerMoved(from + delta)]);
    assert!(handles_follow(&shapes, picture.outline, &|point| point + delta));
    picture
        .ui
        .assert_canvas_pixels_in_frame(shapes, &[(previous, FIRST_COLOR.0), (next, INK.0)]);
}

#[test]
fn first_horizontal_inward_corner_motion_scales_picture_and_box() {
    let mut picture = Picture::open((120, 80), 300.0, Some(0.9));
    let from = picture.outline.right_top();
    let to = from + egui::vec2(-1.0, 0.0);
    let fixed = picture.outline.left_bottom();
    let diagonal = from - fixed;
    let ratio = 1.0 + (to - from).dot(diagonal) / diagonal.length_sq();
    picture.ui.press_at(from);
    let shapes = picture.ui.frame(vec![Event::PointerMoved(to)]);
    picture.assert_texture_frame(shapes, |point| fixed + (point - fixed) * ratio);
}

#[test]
fn first_rotation_moves_the_visible_picture_and_all_handles() {
    let mut picture = Picture::open((120, 80), 300.0, Some(0.9));
    let pivot = picture.outline.center();
    let from = picture.outline.right_top() + egui::vec2(10.0, -10.0);
    let to = from + egui::vec2(1.0, 0.0);
    let angle = (to - pivot).angle() - (from - pivot).angle();
    let (sin, cos) = angle.sin_cos();
    picture.ui.press_at(from);
    let shapes = picture.ui.frame(vec![Event::PointerMoved(to)]);
    picture.assert_texture_frame(shapes, |point| rotate(point, pivot, sin, cos));
}

#[test]
fn first_magnified_motion_moves_by_less_than_a_document_pixel() {
    let mut picture = Picture::open((120, 80), 300.0, Some(6.0));
    let from = picture.outline.center();
    let delta = Vec2::X;
    let to = from + delta;
    let view = picture.ui.app.view;
    let after = view.to_page(to) - view.to_page(from);
    let pixel_mm = 25.4 / picture.ui.app.document_dpi();
    assert!(after.hypot() < pixel_mm);
    picture.ui.press_at(from);
    let shapes = picture.ui.frame(vec![Event::PointerMoved(to)]);
    assert!(handles_follow(&shapes, picture.outline, &|point| point + delta));
    picture
        .ui
        .assert_canvas_pixels_in_frame(shapes, &[(picture.marker, INK.0)]);
    picture.ui.frame(vec![pointer(to, false)]);
    picture.ui.key(Key::Enter, Modifiers::NONE);
    let moved = picture
        .ui
        .app
        .doc()
        .find_shape(picture.id)
        .expect("moved picture");
    assert!((moved.transform * picture.marker - picture.marker - after).hypot() < 1e-5);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "measures the first 1-point Ctrl+T frame of a 4096 by 2048 picture"]
fn frame_times_of_bitmap_free_transform_first_motion() {
    use std::time::Instant;

    let mut picture = Picture::open((4096, 2048), 512.0, None);
    let outline = picture.outline;
    let center = outline.center();
    let rotation = outline.right_top() + egui::vec2(10.0, -10.0);
    let tilt = (rotation + Vec2::X - center).angle() - (rotation - center).angle();
    let (sin, cos) = tilt.sin_cos();
    let gestures: [(_, _, &dyn Fn(Pos2) -> Pos2); 3] = [
        (center, "Move", &|point| point + Vec2::X),
        (outline.right_center(), "Scale", &|point| {
            point + Vec2::X * ((point.x - outline.left()) / outline.width())
        }),
        (rotation, "Rotate", &|point| rotate(point, center, sin, cos)),
    ];
    let mut all_current = true;
    for (from, name, map) in gestures {
        let to = from + Vec2::X;
        let mut times = Vec::new();
        let mut current = 0;
        for _ in 0..12 {
            picture.ui.press_at(from);
            let input = Workspace::input(vec![Event::PointerMoved(to)], None);
            let started = Instant::now();
            let output = picture
                .ui
                .ctx
                .run_ui(input, |root| super::super::root(&mut picture.ui.app, root));
            times.push(started.elapsed());
            let shapes = picture.ui.capture_frame(output).shapes;
            let map = |point| map(point);
            let view = &picture.ui.app.view;
            let marker = view.to_page(map(view.to_screen(picture.marker)));
            current += usize::from(
                handles_follow(&shapes, outline, &map)
                    && picture_follows(&shapes, picture.image, &map)
                    && picture
                        .ui
                        .pixel_mismatch(shapes, &[(marker, INK.0)])
                        .is_none(),
            );
            picture.ui.frame(vec![pointer(to, false)]);
            if picture.ui.app.can_step_bitmap_transform(false) {
                picture.ui.undo();
            }
        }
        times.sort_unstable();
        let ms = |i: usize| times[i].as_secs_f64() * 1000.0;
        eprintln!(
            "{name}: {current}/12 first frames, CPU median {:.2} ms, p95 {:.2} ms",
            (ms(5) + ms(6)) * 0.5,
            ms(11)
        );
        all_current &= current == 12;
    }
    assert!(
        all_current,
        "the picture and all handles must follow the first frame"
    );
}
