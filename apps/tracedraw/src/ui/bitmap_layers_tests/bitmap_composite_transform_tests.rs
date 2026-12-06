use super::{pointer, Workspace, FIRST_COLOR, INK, TRANSFORM_BLUE};
use crate::{
    bitmap_layer_appearance::{set_blend, BlendMode},
    ops::PreparedImage,
    soft_canvas::Textures,
};
use egui::{epaint::ClippedShape, Event, Key, Modifiers, Pos2, Rect};
use image::{Rgba, RgbaImage};
use tracedraw_core::{Color, Command, Point, Shadow, ShapeId, Vec2};

const PAPER: [u8; 4] = [200, 160, 120, 255];
const MULTIPLIED_INK: [u8; 4] = [165, 22, 26, 255];
const SHADOW: [u8; 4] = [47, 50, 47, 255];
const SHADOW_OFFSET: Vec2 = Vec2::new(16.0, -9.0);

struct EffectPicture {
    ui: Workspace,
    id: ShapeId,
    center: Point,
    cover: Point,
    outline: Rect,
    press: Pos2,
}

impl EffectPicture {
    fn open(width: u32) -> Self {
        let mut ui = Workspace::open(Some(Textures::default()));
        let center = ui.app.page_rect().center();
        let layer = ui.app.active_layer().expect("picture layer");
        let ground = PreparedImage::encode_for_bitmap(RgbaImage::from_pixel(192, 192, Rgba(PAPER)))
            .expect("opaque background");
        ui.app
            .place_prepared_image(
                ground,
                Some("Backdrop".into()),
                Some((25.4, 25.4)),
                center,
                layer,
            )
            .expect("placed background");
        let height = width / 2;
        let image = RgbaImage::from_fn(width, height, |x, y| {
            if (width * 3 / 4..width * 17 / 20).contains(&x)
                && (height * 15 / 40..height * 25 / 40).contains(&y)
            {
                INK
            } else if ((width * 3 / 20..width / 4).contains(&x)
                && (height * 17 / 40..height * 23 / 40).contains(&y))
                || ((width * 2 / 5..width * 3 / 5).contains(&x)
                    && (height / 4..height * 3 / 4).contains(&y))
            {
                FIRST_COLOR
            } else {
                Rgba([0; 4])
            }
        });
        let dpi = f64::from(width) * 25.4 / 140.0;
        let prepared = PreparedImage::encode_for_bitmap(image).expect("picture with clear regions");
        let id = ui
            .app
            .place_prepared_image(
                prepared,
                Some("Picture".into()),
                Some((dpi, dpi)),
                center,
                layer,
            )
            .expect("placed picture");
        assert!(set_blend(&mut ui.app, id, BlendMode::Multiply));
        ui.app.run(Command::SetShadow {
            shapes: vec![id],
            shadow: Some(Shadow {
                offset: SHADOW_OFFSET,
                opacity: 1.0,
                blur: 1.0,
                color: Color::rgb8(60, 80, 100),
                ..Shadow::default()
            }),
        });
        let cover = marker(center, 45.0, 34.0);
        let foreground =
            PreparedImage::encode_for_bitmap(RgbaImage::from_pixel(24, 24, FIRST_COLOR))
                .expect("opaque foreground");
        ui.app
            .place_prepared_image(
                foreground,
                Some("Cover".into()),
                Some((76.2, 76.2)),
                cover,
                layer,
            )
            .expect("placed foreground");
        ui.app.select(vec![id]);
        let bounds = ui.app.selection_bounds().expect("transform bounds");
        let outline = ui.app.bitmap_object_handle_rect(bounds);
        let press = outline.right_top() + egui::vec2(10.0, -10.0);
        Self {
            ui,
            id,
            center,
            cover,
            outline,
            press,
        }
    }

    fn mouse(&self, degrees: f32) -> Pos2 {
        let center = self.outline.center();
        center + rotate(self.press - center, degrees)
    }

    fn has_current_handle(&self, shapes: &[ClippedShape], degrees: f32) -> bool {
        let center = self.outline.center();
        let corner = center + rotate(self.outline.right_top() - center, degrees);
        shapes.iter().any(|clipped| {
            matches!(&clipped.shape, egui::Shape::Rect(handle)
                if handle.stroke.color == TRANSFORM_BLUE
                    && handle.fill == egui::Color32::WHITE
                    && handle.rect.center().distance(corner) < 0.1
                    && clipped.clip_rect.contains(corner))
        })
    }

    fn marker(&self, degrees: f32) -> Point {
        // At 45 degrees sample the part of the colour patch beyond the
        // foreground, away from the antialiased edges of either layer.
        let distance = if degrees == 45.0 { 44.0 } else { 42.0 };
        marker(self.center, degrees, distance)
    }

    fn samples(&self, degrees: f32) -> [(Point, [u8; 4]); 3] {
        let mark = self.marker(degrees);
        [
            (mark, MULTIPLIED_INK),
            (mark + SHADOW_OFFSET, SHADOW),
            (self.cover, FIRST_COLOR.0),
        ]
    }

    fn motion_samples(&self, from: f32, to: f32) -> [(Point, [u8; 4]); 5] {
        let [color, shadow, foreground] = self.samples(to);
        let vacated = self.marker(from);
        [
            color,
            shadow,
            foreground,
            (vacated, PAPER),
            (vacated + SHADOW_OFFSET, PAPER),
        ]
    }

    fn assert_motion(&self, shapes: Vec<ClippedShape>, from: f32, to: f32) {
        assert!(
            self.has_current_handle(&shapes, to),
            "handle at {to} degrees"
        );
        let samples = self.motion_samples(from, to);
        if let Some((at, shown, expected)) =
            self.ui.pixel_mismatch(layer_textures(shapes), &samples)
        {
            panic!("{from} to {to} degrees at {at:?}: {shown:?} vs {expected:?}");
        }
    }
}

fn layer_textures(mut shapes: Vec<ClippedShape>) -> Vec<ClippedShape> {
    // All sample points lie on the opaque backdrop. Read the canvas
    // textures separately from the handles that can cross those points.
    shapes.retain(|clipped| {
        matches!(&clipped.shape, egui::Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::default())
    });
    shapes
}

fn marker(center: Point, degrees: f32, distance: f64) -> Point {
    let (sin, cos) = f64::from(degrees).to_radians().sin_cos();
    center + Vec2::new(distance * cos, -distance * sin)
}

fn rotate(offset: egui::Vec2, degrees: f32) -> egui::Vec2 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    egui::vec2(
        offset.x * cos - offset.y * sin,
        offset.x * sin + offset.y * cos,
    )
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn composite_transform_follows_each_angle_and_keeps_layer_order() {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tracedraw_core::Affine;

    for finish in [Key::Enter, Key::Escape] {
        let mut picture = EffectPicture::open(560);
        let initial = picture.samples(0.0);
        let rest = picture.marker(90.0);
        picture.ui.assert_canvas_pixels(&initial);
        picture
            .ui
            .assert_canvas_pixels(&[(rest, PAPER), (rest + SHADOW_OFFSET, PAPER)]);
        let revision = picture.ui.app.engine.revision();
        let history = picture.ui.app.engine.last_step_id();

        let hold = Arc::new(Mutex::new(()));
        picture
            .ui
            .app
            .raster
            .borrow_mut()
            .hold_renders(hold.clone());
        picture.ui.key(Key::T, Modifiers::COMMAND);
        assert!(picture.ui.app.bitmap_free_transform_active());
        picture.ui.press_at(picture.press);
        // The regular page worker may still be rendering an earlier angle.
        let held = hold.lock().expect("hold regular page renders");
        let mut previous = 0.0;
        let mut before_last = previous;
        for angle in [90.0, 45.0, -35.0, -95.0, -150.0] {
            let mouse = picture.mouse(angle);
            let shapes = picture.ui.frame(vec![Event::PointerMoved(mouse)]);
            picture.assert_motion(shapes, previous, angle);
            assert_eq!(picture.ui.app.engine.revision(), revision);
            before_last = previous;
            previous = angle;
        }
        let rest_time = picture.ui.ctx.input(|input| input.time) + 0.12;
        let paused = picture.ui.run_frame_at(Vec::new(), Some(rest_time)).shapes;
        picture.assert_motion(paused, before_last, previous);
        assert!(picture.ui.app.raster.borrow().drawing());

        let last = 115.0;
        let mouse = picture.mouse(last);
        // The release carries a new coordinate without its own move event.
        let released = picture.ui.frame(vec![pointer(mouse, false)]);
        picture.assert_motion(released, previous, last);
        assert_eq!(picture.ui.app.engine.last_step_id(), history);
        let held = if finish == Key::Escape {
            drop(held);
            let deadline = web_time::Instant::now() + Duration::from_secs(5);
            loop {
                let shapes = picture.ui.frame(Vec::new());
                let app = &picture.ui.app;
                let affine = app.bitmap_object_transform_preview().expect("last angle");
                if app
                    .raster
                    .borrow()
                    .shows_preview(app.page, revision, &[picture.id], affine)
                {
                    picture.assert_motion(shapes, previous, last);
                    break;
                }
                assert!(
                    web_time::Instant::now() < deadline,
                    "exact preview did not arrive"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            hold.lock().expect("hold the restore render")
        } else {
            held
        };
        let finished = picture.ui.frame(vec![Event::Key {
            key: finish,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        assert!(!picture.ui.app.bitmap_free_transform_active());
        if finish == Key::Enter {
            let step = picture
                .ui
                .app
                .engine
                .last_step_id()
                .expect("transform step");
            assert_eq!(picture.ui.app.engine.step_below(step), history);
            let expected = picture.motion_samples(previous, last);
            picture
                .ui
                .assert_canvas_pixels_in_frame(finished, &expected);
            drop(held);
            picture.ui.assert_canvas_pixels(&expected);
            picture.ui.undo();
        } else {
            let expected = picture.motion_samples(last, 0.0);
            picture
                .ui
                .assert_canvas_pixels_in_frame(finished, &expected);
            drop(held);
        }
        assert_eq!(picture.ui.app.engine.last_step_id(), history);
        assert_eq!(
            picture
                .ui
                .app
                .doc()
                .find_shape(picture.id)
                .expect("original picture")
                .transform,
            Affine::IDENTITY,
        );
        picture
            .ui
            .assert_canvas_pixels(&picture.motion_samples(last, 0.0));
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "measures continuous Ctrl+T frames with a 4096 by 2048 multiply layer and drop shadow"]
fn frame_times_of_bitmap_composite_rotation() {
    use std::time::{Duration, Instant};

    const FRAMES: usize = 90;
    let mut picture = EffectPicture::open(4096);
    picture
        .ui
        .app
        .raster
        .borrow_mut()
        .hold_renders(Default::default());
    let initial = picture.samples(0.0);
    picture.ui.assert_canvas_pixels(&initial);
    picture.ui.key(Key::T, Modifiers::COMMAND);
    assert!(picture.ui.app.bitmap_free_transform_active());
    picture.ui.press_at(picture.press);
    let mut current = 0;
    let mut times = Vec::with_capacity(FRAMES);
    for i in 0..FRAMES {
        let angle = (((i + 1) * 15) % 360) as f32;
        let mouse = picture.mouse(angle);
        let input = Workspace::input(vec![Event::PointerMoved(mouse)], None);
        let started = Instant::now();
        let output = picture
            .ui
            .ctx
            .run_ui(input, |root| super::super::root(&mut picture.ui.app, root));
        times.push(started.elapsed());
        let shapes = picture.ui.capture_frame(output).shapes;
        let handle = picture.has_current_handle(&shapes, angle);
        let mismatch = picture
            .ui
            .pixel_mismatch(layer_textures(shapes), &picture.samples(angle));
        if handle && mismatch.is_none() {
            current += 1;
        } else if i < 24 {
            eprintln!("{angle} degrees, current handle: {handle}, unexpected sample: {mismatch:?}");
        }
        std::thread::sleep(Duration::from_micros(16_667).saturating_sub(started.elapsed()));
    }
    times.sort_unstable();
    let ms = |index: usize| times[index].as_secs_f64() * 1000.0;
    eprintln!(
        "Composite rotation: {current}/{FRAMES} current frames, CPU median {:.2} ms, p95 {:.2} ms, max {:.2} ms",
        (ms(44) + ms(45)) * 0.5,
        ms(85),
        ms(89),
    );
    assert_eq!(current, FRAMES);
}
