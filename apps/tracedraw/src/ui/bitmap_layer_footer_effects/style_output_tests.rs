use super::style_edit::{stage_preview, StyleEdit};
use super::Effect;
use crate::app::App;
use crate::bitmap_layer_appearance;
use image::{Rgba, RgbaImage};
use std::sync::Arc;
use tracedraw_core::{Affine, Command, Document, PageId, Point, ShapeId, Size};
use tracedraw_render::{render_page_on_one_thread, BitmapOverride, RenderOptions, ViewTransform};

const WIDTH: u32 = 84;
const HEIGHT: u32 = 76;
const PIXELS_PER_MM: f64 = crate::image_dpi::DEFAULT_DPI / 25.4;

fn render(
    doc: &Document,
    page: PageId,
    bitmap_override: Option<Arc<BitmapOverride>>,
) -> tiny_skia::Pixmap {
    render_page_on_one_thread(
        doc,
        page,
        &RenderOptions {
            width: WIDTH,
            height: HEIGHT,
            view: ViewTransform {
                zoom: PIXELS_PER_MM,
                origin_x: 0.0,
                origin_y: f64::from(HEIGHT),
                stretch_y: 1.0,
            },
            bitmap_override,
            ..Default::default()
        },
    )
    .expect("render the bitmap page")
}

#[test]
fn bitmap_layer_footer_each_style_changes_visible_page_pixels() {
    let mut app = App::headless();
    app.open_bitmap_editor();
    let mut metadata = app.doc().metadata.clone();
    metadata.resolution_dpi = crate::image_dpi::DEFAULT_DPI;
    app.run(Command::SetMetadata { metadata });
    app.run(Command::ResizePage {
        page: app.page,
        size: Size::new(
            f64::from(WIDTH) / PIXELS_PER_MM,
            f64::from(HEIGHT) / PIXELS_PER_MM,
        ),
    });
    let source = RgbaImage::from_fn(64, 64, |x, y| {
        if (18..48).contains(&x) && (14..46).contains(&y) && (x < 34 || y < 30) {
            Rgba([116, 153, 203, 255])
        } else {
            Rgba([0; 4])
        }
    });
    let at = Point::new(42.0 / PIXELS_PER_MM, 39.0 / PIXELS_PER_MM);
    assert!(app.insert_bitmap_picture(source, Some(at)));
    let picture = app.selection[0];
    let before = render(app.doc(), app.page, None);
    let ctx = egui::Context::default();

    for effect in Effect::ALL {
        app.select(vec![picture]);
        let key = effect.key();
        let outside = matches!(effect, Effect::OuterGlow | Effect::DropShadow);
        let mut edit = StyleEdit::new(&app).expect("selected bitmap layer");
        *effect.check(&mut edit.style) = true;
        let revision = app.engine.revision();

        stage_preview(&ctx, &app, Some(&edit), true, true);
        let preview = bitmap_layer_appearance::preview_document(&ctx, &app, None)
            .expect("preview on the bitmap page");
        let preview_pixels = render(&preview.document, app.page, preview.pixels);
        assert_eq!(app.engine.revision(), revision, "preview committed {key}");
        stage_preview(&ctx, &app, None, false, false);
        edit.apply(&mut app);

        let applied = render(app.doc(), app.page, None);
        let differences = before
            .data()
            .chunks_exact(4)
            .zip(preview_pixels.data().chunks_exact(4))
            .zip(applied.data().chunks_exact(4))
            .filter(|&((source, preview), applied)| {
                if outside {
                    source[3] == 0 && preview[3] > 8 && applied[3] > 8
                } else {
                    source[3] == 255
                        && preview[3] == 255
                        && applied[3] == 255
                        && (0..3).any(|i| {
                            source[i].abs_diff(preview[i]) > 8 && source[i].abs_diff(applied[i]) > 8
                        })
                }
            })
            .count();
        assert!(
            differences >= 8,
            "{key} affected only {differences} visible pixels"
        );
        assert!(app.bitmap_object_mode());
        assert_eq!(app.selection, [picture]);
        let mut saved = StyleEdit::new(&app).expect("saved effects").style;
        assert_eq!(saved.count(), 1, "{key} changed other effects");
        assert!(*effect.check(&mut saved), "{key} was not saved");

        app.undo();
        assert_eq!(
            render(app.doc(), app.page, None).data(),
            before.data(),
            "undo {key}"
        );
        app.redo();
        assert_eq!(
            render(app.doc(), app.page, None).data(),
            applied.data(),
            "redo {key}"
        );
        app.undo();
    }
}

fn scaled_picture(scale: (f64, f64)) -> (App, ShapeId) {
    let mut app = App::headless();
    app.open_bitmap_editor();
    let mut metadata = app.doc().metadata.clone();
    metadata.resolution_dpi = crate::image_dpi::DEFAULT_DPI;
    app.run(Command::SetMetadata { metadata });
    app.run(Command::ResizePage {
        page: app.page,
        size: Size::new(
            f64::from(WIDTH) / PIXELS_PER_MM,
            f64::from(HEIGHT) / PIXELS_PER_MM,
        ),
    });
    let center = Point::new(42.0 / PIXELS_PER_MM, 39.0 / PIXELS_PER_MM);
    let source = RgbaImage::from_pixel(2, 2, Rgba([190, 50, 30, 255]));
    assert!(app.insert_bitmap_picture(source, Some(center)));
    let picture = app.selection[0];
    app.run(Command::TransformShapes {
        shapes: vec![picture],
        transform: Affine::translate((center.x, center.y))
            * Affine::scale_non_uniform(scale.0, scale.1)
            * Affine::translate((-center.x, -center.y)),
    });
    (app, picture)
}

#[test]
fn bitmap_layer_style_shadow_uses_document_pixels_on_an_enlarged_small_source() {
    // Keep picture edges away from the renderer's half-pixel snapping threshold.
    let (mut app, picture) = scaled_picture((28.0, 28.0));
    let before = render(app.doc(), app.page, None);
    let preview_ctx = egui::Context::default();
    let mut edit = StyleEdit::new(&app).expect("selected bitmap");
    edit.style.drop_shadow.on = true;
    edit.style.drop_shadow.angle = 180.0;
    edit.style.drop_shadow.distance = 5.0;
    edit.style.drop_shadow.size = 2.0;
    stage_preview(&preview_ctx, &app, Some(&edit), true, true);
    let preview = bitmap_layer_appearance::preview_document(&preview_ctx, &app, None)
        .expect("preview for the enlarged picture");
    let previewed = render(&preview.document, app.page, preview.pixels);
    edit.apply(&mut app);
    let after = render(app.doc(), app.page, None);
    assert_eq!(previewed.data(), after.data());

    // Measure across the solid middle of the picture. The shadow reaches
    // 5 px for the offset plus the blur, on the right only.
    let middle = 37;
    let end = |image: &tiny_skia::Pixmap| {
        (0..WIDTH)
            .rev()
            .find(|&x| image.pixel(x, middle).expect("pixel in page").alpha() > 8)
            .expect("visible picture")
    };
    let extension = end(&after) - end(&before);
    assert!(
        (5..=8).contains(&extension),
        "shadow extends {extension} px"
    );
    assert_eq!(after.pixel(42, middle), before.pixel(42, middle));
    assert_eq!(app.selection, [picture]);

    let mut archive = Vec::new();
    app.doc()
        .write_tdraw_version(&mut archive, tracedraw_core::document::TDRAW_FORMAT_VERSION)
        .expect("save the styled picture");
    let reopened = Document::from_tdraw_bytes(&archive).expect("read the styled picture");
    assert_eq!(render(&reopened, app.page, None).data(), after.data());
    let saved_style = StyleEdit::new(&app).expect("reopen the style").style;
    assert!((saved_style.drop_shadow.distance - 5.0).abs() < 0.01);
    assert!((saved_style.drop_shadow.size - 2.0).abs() < 0.01);
    app.undo();
    assert_eq!(render(app.doc(), app.page, None).data(), before.data());
    app.redo();
    assert_eq!(render(app.doc(), app.page, None).data(), after.data());
}

#[test]
fn bitmap_layer_style_stroke_has_a_uniform_width_on_a_stretched_source() {
    let (mut app, _) = scaled_picture((24.0, 8.0));
    let before = render(app.doc(), app.page, None);
    let mut edit = StyleEdit::new(&app).expect("selected bitmap");
    edit.style.stroke.on = true;
    edit.style.stroke.at = crate::pixel_style::StrokeAt::Outside;
    edit.style.stroke.size = 3.0;
    edit.style.stroke.opacity = 1.0;
    edit.apply(&mut app);
    let after = render(app.doc(), app.page, None);
    let edge = |image: &tiny_skia::Pixmap, horizontal| {
        (0..42)
            .find(|&pixel| {
                let (x, y) = if horizontal { (pixel, 37) } else { (42, pixel) };
                image.pixel(x, y).expect("pixel in page").alpha() > 150
            })
            .expect("visible picture")
    };
    assert_eq!(edge(&before, true) - edge(&after, true), 3);
    assert_eq!(edge(&before, false) - edge(&after, false), 3);
    assert_eq!(before.pixel(42, 37), after.pixel(42, 37));
}

#[test]
fn bitmap_layer_style_keeps_the_source_selection_on_a_transparent_stretched_picture() {
    let mut document = Document::new("Transparent bitmap", Size::new(210.0, 297.0));
    let (key, value) = crate::documents::BITMAP_EDITOR_DATA;
    document.data.push((key.into(), value.into()));
    document.metadata.resolution_dpi = 300.0;
    let mut app = App::headless();
    app.open_document(document, None);

    let mut source = RgbaImage::new(3, 3);
    source.put_pixel(1, 1, Rgba([190, 50, 30, 255]));
    let center = app.page_rect().center();
    assert!(app.insert_bitmap_picture(source, Some(center)));
    let picture = app.selection[0];
    app.run(Command::TransformShapes {
        shapes: vec![picture],
        transform: Affine::translate((center.x, center.y))
            * Affine::scale_non_uniform(7.7, 4.4)
            * Affine::translate((-center.x, -center.y)),
    });
    let before = app.selection_bounds().expect("source selection");
    let outside = Point::new(before.x0 - 0.04, before.center().y);
    let check = |app: &App| {
        let after = app.selection_bounds().expect("styled selection");
        for (original, styled) in [before.x0, before.y0, before.x1, before.y1]
            .into_iter()
            .zip([after.x0, after.y0, after.x1, after.y1])
        {
            assert!((original - styled).abs() < 1e-9, "{original} != {styled}");
        }
        let shape = app.doc().find_shape(picture).expect("picture");
        assert_eq!(crate::bitmap_paint_bounds::source_size(shape), Some((3, 3)));
        assert!(app.shape_hit(shape, before.center(), 0.0));
        assert!(!app.shape_hit(shape, outside, 0.0));
    };
    check(&app);

    for stroke_size in [3.0, 9.0] {
        let mut edit = StyleEdit::new(&app).expect("selected transparent picture");
        edit.style.stroke.on = true;
        edit.style.stroke.at = crate::pixel_style::StrokeAt::Outside;
        edit.style.stroke.size = stroke_size;
        edit.style.stroke.opacity = 1.0;
        edit.apply(&mut app);
        check(&app);
    }
    let mut archive = Vec::new();
    app.doc()
        .write_tdraw_version(&mut archive, tracedraw_core::document::TDRAW_FORMAT_VERSION)
        .expect("save styled picture");
    let document = Document::from_tdraw_bytes(&archive).expect("read styled picture");
    let mut reopened = App::headless();
    reopened.open_document(document, None);
    reopened.select(vec![picture]);
    check(&reopened);
}

#[test]
fn bitmap_layer_style_shadow_blends_with_the_layer_below() {
    use crate::bitmap_layer_appearance::BlendMode;

    let mut app = App::headless();
    let mut document = app.doc().clone();
    let (key, value) = crate::documents::BITMAP_EDITOR_DATA;
    document.data.push((key.into(), value.into()));
    document.metadata.resolution_dpi = crate::image_dpi::DEFAULT_DPI;
    app.open_document(document, None);
    app.run(Command::ResizePage {
        page: app.page,
        size: Size::new(
            f64::from(WIDTH) / PIXELS_PER_MM,
            f64::from(HEIGHT) / PIXELS_PER_MM,
        ),
    });
    let backdrop = Rgba([80, 160, 200, 255]);
    let center = Point::new(42.0 / PIXELS_PER_MM, 39.0 / PIXELS_PER_MM);
    assert!(app.insert_bitmap_picture(RgbaImage::from_pixel(WIDTH, HEIGHT, backdrop), Some(center)));
    assert!(app.insert_bitmap_picture(
        RgbaImage::from_pixel(10, 10, Rgba([210, 170, 110, 255])),
        Some(center)
    ));
    let ctx = egui::Context::default();
    let read_shadow = |image: &tiny_skia::Pixmap| {
        let pixel = image.pixel(50, 37).expect("shadow beside the source layer");
        [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()]
    };
    let before = render(app.doc(), app.page, None);
    assert_eq!(read_shadow(&before), backdrop.0);
    for (merge, expected) in [
        (BlendMode::Multiply, [63, 63, 39]),
        (BlendMode::Screen, [217, 197, 211]),
    ] {
        let mut edit = StyleEdit::new(&app).expect("selected bitmap layer");
        edit.style.drop_shadow.on = true;
        edit.style.drop_shadow.opacity = 1.0;
        edit.style.drop_shadow.angle = 180.0;
        edit.style.drop_shadow.distance = 5.0;
        edit.style.drop_shadow.size = 0.0;
        edit.style.drop_shadow.color = [200, 100, 50];
        edit.style.drop_shadow.merge = merge;
        stage_preview(&ctx, &app, Some(&edit), true, true);
        let preview =
            bitmap_layer_appearance::preview_document(&ctx, &app, None).expect("live blend");
        let live = render(&preview.document, app.page, preview.pixels);
        edit.apply(&mut app);
        let applied = render(app.doc(), app.page, None);
        let actual = read_shadow(&applied);
        assert_eq!(read_shadow(&live), actual);
        for (value, expected) in actual.into_iter().zip(expected.into_iter().chain([255])) {
            assert!(
                value.abs_diff(expected) <= 1,
                "shadow {merge:?}: {actual:?}"
            );
        }
        let mut archive = Vec::new();
        app.doc()
            .write_tdraw_version(&mut archive, tracedraw_core::document::TDRAW_FORMAT_VERSION)
            .expect("save separated style passes");
        let reopened = Document::from_tdraw_bytes(&archive).expect("reopen separated style passes");
        let saved = render(&reopened, app.page, None);
        assert_eq!(read_shadow(&saved), actual);
        app.undo();
        assert_eq!(read_shadow(&render(app.doc(), app.page, None)), backdrop.0);
        app.redo();
        assert_eq!(read_shadow(&render(app.doc(), app.page, None)), actual);
        app.undo();
    }
}

#[test]
fn bitmap_layer_style_opacity_applies_to_content_and_shadow_together() {
    let mut app = App::headless();
    let mut document = app.doc().clone();
    let (key, value) = crate::documents::BITMAP_EDITOR_DATA;
    document.data.push((key.into(), value.into()));
    document.metadata.resolution_dpi = crate::image_dpi::DEFAULT_DPI;
    app.open_document(document, None);
    app.run(Command::ResizePage {
        page: app.page,
        size: Size::new(
            f64::from(WIDTH) / PIXELS_PER_MM,
            f64::from(HEIGHT) / PIXELS_PER_MM,
        ),
    });
    let center = Point::new(42.0 / PIXELS_PER_MM, 39.0 / PIXELS_PER_MM);
    assert!(app.insert_bitmap_picture(
        RgbaImage::from_pixel(WIDTH, HEIGHT, Rgba([80, 160, 200, 255])),
        Some(center),
    ));
    assert!(app.insert_bitmap_picture(
        RgbaImage::from_pixel(10, 10, Rgba([210, 170, 110, 255])),
        Some(center),
    ));
    app.run(Command::SetOpacity {
        shapes: app.selection.clone(),
        opacity: 0.5,
    });
    let ctx = egui::Context::default();
    let mut edit = StyleEdit::new(&app).expect("selected bitmap layer");
    edit.style.drop_shadow.on = true;
    edit.style.drop_shadow.opacity = 1.0;
    edit.style.drop_shadow.angle = 180.0;
    edit.style.drop_shadow.distance = 5.0;
    edit.style.drop_shadow.size = 0.0;
    edit.style.drop_shadow.color = [200, 100, 50];
    edit.style.drop_shadow.merge = bitmap_layer_appearance::BlendMode::Multiply;
    stage_preview(&ctx, &app, Some(&edit), true, true);
    let preview = bitmap_layer_appearance::preview_document(&ctx, &app, None).expect("live style");
    let live = render(&preview.document, app.page, preview.pixels);
    edit.apply(&mut app);
    let applied = render(app.doc(), app.page, None);
    for (x, expected) in [
        (38, [145, 165, 155]),
        (44, [145, 165, 155]),
        (50, [72, 112, 120]),
    ] {
        let pixel = applied.pixel(x, 37).expect("sample inside the page");
        assert_eq!(live.pixel(x, 37), Some(pixel));
        assert_eq!(pixel.alpha(), 255);
        for (value, expected) in [pixel.red(), pixel.green(), pixel.blue()]
            .into_iter()
            .zip(expected)
        {
            assert!(value.abs_diff(expected) <= 1, "pixel at {x}: {pixel:?}");
        }
    }
}
