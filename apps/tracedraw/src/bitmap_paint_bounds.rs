//! The visible bounds of pictures in the standalone bitmap editor.

use crate::pixel_edit::PixelImage;
use crate::ui::bitmap_layer_actions::BLANK_LAYER_KEY;
use image::RgbaImage;
use std::borrow::Cow;
use std::{
    cell::RefCell,
    collections::HashMap,
    sync::{Arc, Weak},
};
use tracedraw_core::{Affine, Point, Rect, Shape, ShapeKind, SharedBytes};

/// Sample a bitmap rectangle at the document resolution within the editor's size limit.
pub(crate) fn resolution(rect: Rect, dpi: f64) -> (u32, u32, f64) {
    let dpi = dpi.clamp(36.0, 10_000.0);
    let raw_width = rect.width().max(0.01) / 25.4 * dpi;
    let raw_height = rect.height().max(0.01) / 25.4 * dpi;
    let scale = (2048.0 / raw_width.max(raw_height)).min(1.0);
    let width = (raw_width * scale).round().max(1.0) as u32;
    let height = (raw_height * scale).round().max(1.0) as u32;
    (width, height, (dpi * scale).max(0.0001))
}

const BITMAP_PAINT_BOUNDS_KEY: &str = "bitmap.paint_bounds";
const STYLE_SOURCE_SIZE_KEY: &str = "bitmap.style_source_size";

/// The occupied rectangle in source pixels (left, top, right, bottom).
pub(crate) type PixelBounds = [u32; 4];
/// Source edges mapped onto a raster whose sampling grid may have changed.
pub(crate) type PixelEdges = [f64; 4];
type PictureKey = (usize, u32, u32);
type CachedBounds = (Weak<[u8]>, AlphaBounds<PixelBounds>);

#[derive(Clone, Copy)]
pub(crate) enum AlphaBounds<T> {
    Original,
    Empty,
    Trimmed(T),
}

impl<T> AlphaBounds<T> {
    pub(crate) fn trimmed(self) -> Option<T> {
        match self {
            Self::Trimmed(bounds) => Some(bounds),
            Self::Original | Self::Empty => None,
        }
    }
}

thread_local! {
    static PICTURE_BOUNDS: RefCell<HashMap<PictureKey, CachedBounds>> = RefCell::default();
}

pub(crate) fn occupied(pixels: &RgbaImage) -> Option<PixelBounds> {
    occupied_rgba(pixels.dimensions(), pixels.as_raw())
}

/// Find the first and last painted rows, then inspect only columns outside
/// the bounds found so far. Transparent holes inside those bounds are pickable.
pub(crate) fn occupied_rgba((w, h): (u32, u32), rgba: &[u8]) -> Option<PixelBounds> {
    let (width, height) = (w as usize, h as usize);
    if width == 0 || height == 0 {
        return None;
    }
    let pixels = rgba.as_chunks::<4>().0.get(..width.checked_mul(height)?)?;
    let painted = |pixel: &[u8; 4]| pixel[3] != 0;
    if pixels.first().is_some_and(painted) && pixels.last().is_some_and(painted) {
        return Some([0, 0, w, h]);
    }
    let rows = pixels.chunks_exact(width);
    let has_paint = |row: &[[u8; 4]]| row.iter().any(painted);
    let top = rows.clone().position(has_paint)?;
    let bottom = rows.clone().rposition(has_paint)? + 1;
    let (mut left, mut right) = (width, 0);
    for row in rows.skip(top).take(bottom - top) {
        if let Some(x) = row.get(..left)?.iter().position(painted) {
            left = x;
        }
        if let Some(x) = row.get(right..)?.iter().rposition(painted) {
            right += x + 1;
        }
        if left == 0 && right == width {
            break;
        }
    }
    Some([left as u32, top as u32, right as u32, bottom as u32])
}

pub(crate) fn classify(
    (width, height): (u32, u32),
    bounds: Option<PixelBounds>,
) -> AlphaBounds<PixelBounds> {
    match bounds {
        Some(bounds) if bounds == [0, 0, width, height] => AlphaBounds::Original,
        Some(bounds) => AlphaBounds::Trimmed(bounds),
        None => AlphaBounds::Empty,
    }
}

fn cached_bounds(
    png: &SharedBytes,
    size: (u32, u32),
    measure: impl FnOnce() -> AlphaBounds<PixelBounds>,
) -> AlphaBounds<PixelBounds> {
    let key = (png.addr(), size.0, size.1);
    PICTURE_BOUNDS.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some((_, bounds)) = cache.get(&key) {
            return *bounds;
        }
        // The weak reference prevents reuse of the key's address until removed.
        cache.retain(|_, (source, _)| source.strong_count() > 0);
        let bounds = measure();
        cache.insert(key, (Arc::downgrade(png.arc()), bounds));
        bounds
    })
}

/// Register prepared bounds on the thread that handles picking.
pub(crate) fn remember(png: &SharedBytes, size: (u32, u32), bounds: AlphaBounds<PixelBounds>) {
    cached_bounds(png, size, || bounds);
}

/// Direct PNG placement has no decoded source pixels.
pub(crate) fn remember_png(png: &SharedBytes, size: (u32, u32)) {
    cached_bounds(png, size, || decode_picture_bounds(png, size));
}

/// The occupied bounds of an imported or earlier saved plain bitmap. Keep
/// the pixel edges by immutable PNG, so a transform only maps four edges.
pub(crate) fn picture_bounds(shape: &Shape) -> AlphaBounds<Rect> {
    let ShapeKind::Bitmap {
        rect,
        width_px,
        height_px,
        png,
        fx: None,
    } = &shape.kind
    else {
        return AlphaBounds::Original;
    };
    if shape.stroke.is_some()
        || !shape.extra_strokes.is_empty()
        || !shape.extra_fills.is_empty()
        || shape.shadow.is_some()
        || shape.has_live_effects()
        || shape.raster_fx.is_some()
        || shape.data.iter().any(|(key, _)| key == BLANK_LAYER_KEY)
        || crate::bitmap_layer_locks::is_background(shape)
    {
        return AlphaBounds::Original;
    }
    let size = (*width_px, *height_px);
    let bounds = cached_bounds(png, size, || decode_picture_bounds(png, size));
    match bounds {
        AlphaBounds::Original => AlphaBounds::Original,
        AlphaBounds::Empty => AlphaBounds::Empty,
        AlphaBounds::Trimmed(bounds) => rect_from_pixels(*rect, size, bounds.map(f64::from))
            .map_or(AlphaBounds::Original, AlphaBounds::Trimmed),
    }
}

fn decode_picture_bounds(
    png: &SharedBytes,
    (width, height): (u32, u32),
) -> AlphaBounds<PixelBounds> {
    let side = width.max(height);
    let Some(pixels) = tracedraw_render::bitmap_preview_pixels(png, side, side) else {
        return AlphaBounds::Original;
    };
    if (pixels.width(), pixels.height()) != (width, height) {
        return AlphaBounds::Original;
    }
    classify(
        (width, height),
        occupied_rgba((width, height), pixels.data()),
    )
}

/// Keep the backing bitmap at its full size. The smaller stored bounds
/// follow its composited pixels for selection and transform feedback.
pub(crate) fn update_after_edit(data: &mut Vec<(String, String)>, pixels: &RgbaImage) {
    let tracked = |key: &str| key == BLANK_LAYER_KEY || key == BITMAP_PAINT_BOUNDS_KEY;
    if !data.iter().any(|(key, _)| tracked(key)) {
        return;
    }
    write_bounds(data, occupied(pixels).map(|bounds| bounds.map(f64::from)));
}

/// Resize saved source dimensions and selection edges along with the rendered bitmap.
pub(crate) fn update_after_resize(
    data: &mut Vec<(String, String)>,
    pixels: &RgbaImage,
    old: (u32, u32),
) {
    let Some((width, height)) = stored_source_size(data) else {
        update_after_edit(data, pixels);
        return;
    };
    let new = pixels.dimensions();
    let scale = |length, from: u32, to: u32| {
        (f64::from(length) / f64::from(from.max(1)) * f64::from(to)).round() as u32
    };
    let width = scale(width, old.0, new.0).max(1);
    let height = scale(height, old.1, new.1).max(1);
    write_source_size(data, (width, height));
    if let Some(bounds) = read_bounds(data).filter(|bounds| valid_edges(old, *bounds)) {
        let bounds = scale_edges(bounds, old, new);
        write_bounds(data, valid_edges(new, bounds).then_some(bounds));
    }
}

/// Report the bitmap's source size after the style renderer adds padding or changes its sample grid.
pub(crate) fn source_size(shape: &Shape) -> Option<(u32, u32)> {
    let ShapeKind::Bitmap {
        width_px,
        height_px,
        ..
    } = &shape.kind
    else {
        return None;
    };
    Some(stored_source_size(&shape.data).unwrap_or((*width_px, *height_px)))
}

pub(crate) fn stored_source_size(data: &[(String, String)]) -> Option<(u32, u32)> {
    let (_, value) = data.iter().find(|(key, _)| key == STYLE_SOURCE_SIZE_KEY)?;
    let mut values = value.split_ascii_whitespace();
    let width = values.next()?.parse().ok()?;
    let height = values.next()?.parse().ok()?;
    (width > 0 && height > 0 && values.next().is_none()).then_some((width, height))
}

fn write_source_size(data: &mut Vec<(String, String)>, (width, height): (u32, u32)) {
    data.retain(|(key, _)| key != STYLE_SOURCE_SIZE_KEY);
    data.push((STYLE_SOURCE_SIZE_KEY.into(), format!("{width} {height}")));
}

/// Store selection bounds in the styled raster's coordinates, measured before its outer style.
pub(crate) fn update_after_style(
    data: &mut Vec<(String, String)>,
    size: (u32, u32),
    bounds: Option<PixelEdges>,
) {
    write_source_size(data, (size.0.max(1), size.1.max(1)));
    write_bounds(data, bounds);
}

/// Reuse the original source edges when changing style or its render grid.
/// Interpolation and outer effects can both add alpha outside these edges.
pub(crate) fn picture_style_bounds(
    shape: &Shape,
    source: &PixelImage,
    grid: (u32, u32),
    (left, top): (i64, i64),
) -> Option<PixelEdges> {
    let source_size = source.img.dimensions();
    let bounds = stored_source_size(&shape.data)
        .and_then(|_| read_bounds(&shape.data))
        .filter(|bounds| valid_edges(source_size, *bounds))
        .or_else(|| style_source_bounds(source).map(|bounds| bounds.map(f64::from)))?;
    let [x0, y0, x1, y1] = scale_edges(bounds, source_size, grid);
    let (left, top) = (left as f64, top as f64);
    Some([x0 - left, y0 - top, x1 - left, y1 - top])
}

fn scale_edges([x0, y0, x1, y1]: PixelEdges, from: (u32, u32), to: (u32, u32)) -> PixelEdges {
    let scale = |edge, from: u32, to: u32| edge / f64::from(from.max(1)) * f64::from(to);
    [
        scale(x0, from.0, to.0),
        scale(y0, from.1, to.1),
        scale(x1, from.0, to.0),
        scale(y1, from.1, to.1),
    ]
}

pub(crate) fn style_source_bounds(pixels: &PixelImage) -> Option<PixelBounds> {
    if let [layer] = pixels.layers.as_slice() {
        if pixels.bitmap_object_style.is_none() && layer.adjust.is_none() {
            if !layer.visible || layer.opacity <= 0.0 {
                return None;
            }
            let Some((mask, properties)) = layer.mask_for_composite(true) else {
                return occupied(&pixels.img);
            };
            let mask = if properties.feather == 0 {
                Cow::Borrowed(mask)
            } else {
                Cow::Owned(crate::pixel_edit::feather(
                    mask,
                    u32::from(properties.feather),
                ))
            };
            let coverage: [u8; 256] = std::array::from_fn(|value| properties.alpha(value as u8));
            return pixels
                .img
                .enumerate_pixels()
                .filter_map(|(x, y, pixel)| {
                    let alpha = coverage[usize::from(mask.get_pixel_checked(x, y)?[0])];
                    (u16::from(pixel[3]) * u16::from(alpha) + 127 >= 255).then_some([
                        x,
                        y,
                        x + 1,
                        y + 1,
                    ])
                })
                .fold(None, |bounds, pixel| {
                    Some(crate::pixel_edit::union(bounds, pixel))
                });
        }
    }
    pixels
        .composite_bitmap_layers([0, 0, pixels.width(), pixels.height()], None)
        .as_deref()
        .and_then(occupied)
}

fn write_bounds(data: &mut Vec<(String, String)>, bounds: Option<PixelEdges>) {
    data.retain(|(key, _)| key != BLANK_LAYER_KEY && key != BITMAP_PAINT_BOUNDS_KEY);
    if let Some([x0, y0, x1, y1]) = bounds {
        data.push((
            BITMAP_PAINT_BOUNDS_KEY.into(),
            format!("{x0} {y0} {x1} {y1}"),
        ));
    } else {
        data.push((BLANK_LAYER_KEY.into(), "1".into()));
    }
}

/// The occupied rectangle in the bitmap object's local coordinates.
pub(crate) fn local_bounds(shape: &Shape) -> Option<Rect> {
    let ShapeKind::Bitmap {
        rect,
        width_px,
        height_px,
        ..
    } = &shape.kind
    else {
        return None;
    };
    let bounds = read_bounds(&shape.data)?;
    rect_from_pixels(*rect, (*width_px, *height_px), bounds)
}

fn read_bounds(data: &[(String, String)]) -> Option<PixelEdges> {
    let (_, value) = data
        .iter()
        .find(|(key, _)| key == BITMAP_PAINT_BOUNDS_KEY)?;
    let mut values = value.split_ascii_whitespace();
    let mut bounds = [0.0; 4];
    for edge in &mut bounds {
        *edge = values.next()?.parse().ok()?;
    }
    values.next().is_none().then_some(bounds)
}

fn valid_edges((width, height): (u32, u32), [x0, y0, x1, y1]: PixelEdges) -> bool {
    x0 >= 0.0
        && y0 >= 0.0
        && x0 < x1
        && y0 < y1
        && x1 <= f64::from(width)
        && y1 <= f64::from(height)
}

fn rect_from_pixels(
    rect: Rect,
    (width_px, height_px): (u32, u32),
    bounds: PixelEdges,
) -> Option<Rect> {
    if !valid_edges((width_px, height_px), bounds) {
        return None;
    }
    let [x0, y0, x1, y1] = bounds;
    let (width, height) = (rect.width(), rect.height());
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return None;
    }
    let x = |pixel| rect.x0 + pixel / f64::from(width_px) * width;
    let y = |pixel| rect.y1 - pixel / f64::from(height_px) * height;
    Some(Rect::new(x(x0), y(y1), x(x1), y(y0)))
}

/// A page-space point hits the transformed paint rectangle. Apply the
/// page's click tolerance in the object's axes, including when it turns.
pub(crate) fn hits(bounds: Rect, transform: Affine, at: Point, tolerance: f64) -> bool {
    let inverse = transform.inverse();
    if !inverse.is_finite() {
        return false;
    }
    let [a, b, c, d, _, _] = inverse.as_coeffs();
    bounds
        .inflate(tolerance * a.hypot(c), tolerance * b.hypot(d))
        .contains(inverse * at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::App, select_region::Region};
    use image::Rgba;
    use tracedraw_core::{Command, ShapeId};

    #[test]
    fn occupied_edges_include_every_nonzero_alpha_pixel() {
        for mask in 0..512_u16 {
            let mut image = RgbaImage::new(3, 3);
            let mut expected: Option<PixelBounds> = None;
            for (x, y, pixel) in image.enumerate_pixels_mut() {
                if mask & (1 << (3 * y + x)) != 0 {
                    *pixel = Rgba([0, 0, 0, 1]);
                    let bounds = expected.get_or_insert([x, y, x + 1, y + 1]);
                    bounds[0] = bounds[0].min(x);
                    bounds[1] = bounds[1].min(y);
                    bounds[2] = bounds[2].max(x + 1);
                    bounds[3] = bounds[3].max(y + 1);
                }
            }
            assert_eq!(occupied(&image), expected, "alpha mask {mask}");
        }
    }

    #[test]
    fn standalone_placement_prepares_picture_bounds_before_the_first_pick() {
        let mut app = App::headless();
        let mut image = RgbaImage::new(11, 9);
        image.put_pixel(2, 1, Rgba([1, 2, 3, 1]));
        image.put_pixel(8, 7, Rgba([9, 8, 7, 255]));
        let png = crate::bitmap_fx::encode(&image).expect("PNG");
        let cached = |shape: &Shape| {
            let ShapeKind::Bitmap {
                png,
                width_px,
                height_px,
                ..
            } = &shape.kind
            else {
                panic!("picture expected");
            };
            PICTURE_BOUNDS.with(|c| {
                c.borrow()
                    .contains_key(&(png.addr(), *width_px, *height_px))
            })
        };
        let vector = app
            .place_image(image.clone(), None)
            .expect("vector picture");
        assert!(!cached(
            app.doc().find_shape(vector).expect("vector picture")
        ));

        app.open_bitmap_editor();
        assert!(app.insert_bitmap_picture(image.clone(), None));
        let imported = app.selection[0];
        assert!(app.insert_embedded_bitmap(image, None, "Embedded".into()));
        let embedded = app.selection[0];
        let direct = app
            .place_png_at(png, 11, 9, None, None)
            .expect("direct PNG");
        for id in [imported, embedded, direct] {
            let shape = app.doc().find_shape(id).expect("bitmap picture");
            assert!(cached(shape));
            assert!(local_bounds(shape).is_none());
            let bounds = picture_bounds(shape)
                .trimmed()
                .expect("transparent margins");
            assert!(
                app.shape_hit(shape, bounds.center(), 0.0),
                "transparent hole"
            );
            let outside = Point::new(bounds.x0 - 0.01, bounds.center().y);
            assert!(!app.shape_hit(shape, outside, 0.0));
            assert!(app.shape_hit(shape, outside, 0.02), "pick tolerance");
        }
        assert!(app.insert_bitmap_picture(RgbaImage::new(11, 9), None));
        let empty = app
            .doc()
            .find_shape(app.selection[0])
            .expect("empty picture");
        assert!(cached(empty));
        assert!(matches!(picture_bounds(empty), AlphaBounds::Empty));
        assert!(!app.shape_hit(empty, app.page_rect().center(), 1.0));
    }

    #[test]
    fn bitmap_hits_and_marquees_leave_distant_picture_bounds_cold() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let layer = app.active_layer().expect("layer");
        let id = app.engine.new_shape_id();
        let mut pixels = RgbaImage::new(8, 6);
        pixels.put_pixel(3, 4, Rgba([40, 50, 60, 255]));
        let png: SharedBytes = crate::bitmap_fx::encode(&pixels).expect("PNG").into();
        let key = (png.addr(), 8, 6);
        let rect = Rect::new(50.0, 50.0, 58.0, 56.0);
        let mut shape = Shape::new(
            id,
            ShapeKind::Bitmap {
                rect,
                width_px: 8,
                height_px: 6,
                png,
                fx: None,
            },
        );
        shape.stroke = None;
        app.engine
            .run(&Command::AddShape { layer, shape })
            .expect("picture");
        let cached = || PICTURE_BOUNDS.with(|cache| cache.borrow().contains_key(&key));
        assert_eq!(app.drawing_reach_bounds(), Some(rect));
        assert!(!cached(), "drawing bounds leave the picture alpha cold");
        let distant = Rect::new(1.0, 1.0, 3.0, 3.0);
        let shape = app.doc().find_shape(id).expect("picture");
        assert!(!app.shape_hit(shape, distant.center(), 0.1));
        assert!(!cached());
        app.select_in_region(Region::Rect(distant), true, false);
        assert!(!cached());
        assert!(app.selection.is_empty());

        let shape = app.doc().find_shape(id).expect("picture");
        assert!(app.shape_hit(shape, Point::new(53.5, 51.5), 0.1));
        assert!(cached());
        app.select(vec![id]);
        assert_eq!(
            app.selection_bounds(),
            Some(Rect::new(53.0, 51.0, 54.0, 52.0))
        );
        assert_eq!(crate::export::selection_document(&app).1, rect);
    }

    #[test]
    fn only_tracked_paint_layers_record_bounds_and_erasing_restores_the_blank_mark() {
        let mut img = RgbaImage::new(10, 20);
        img.put_pixel(2, 3, Rgba([1, 2, 3, 1]));
        img.put_pixel(3, 5, Rgba([4, 5, 6, 255]));
        let mut shape = Shape::new(
            ShapeId(1),
            ShapeKind::Bitmap {
                rect: Rect::new(10.0, 20.0, 20.0, 40.0),
                width_px: 10,
                height_px: 20,
                png: Vec::new().into(),
                fx: None,
            },
        );
        update_after_edit(&mut shape.data, &img);
        assert!(shape.data.is_empty());

        shape.data.push((BLANK_LAYER_KEY.into(), "1".into()));
        update_after_edit(&mut shape.data, &img);
        assert!(!shape.data.iter().any(|(key, _)| key == BLANK_LAYER_KEY));
        assert_eq!(
            local_bounds(&shape),
            Some(Rect::new(12.0, 34.0, 14.0, 37.0))
        );

        update_after_edit(&mut shape.data, &RgbaImage::new(10, 20));
        assert_eq!(local_bounds(&shape), None);
        assert_eq!(shape.data, [(BLANK_LAYER_KEY.to_owned(), "1".to_owned())]);
    }

    #[test]
    fn invalid_saved_bounds_do_not_replace_the_bitmap_rectangle() {
        let mut shape = Shape::new(
            ShapeId(1),
            ShapeKind::Bitmap {
                rect: Rect::new(0.0, 0.0, 10.0, 20.0),
                width_px: 10,
                height_px: 20,
                png: Vec::new().into(),
                fx: None,
            },
        );
        for bad in ["0 0 11 1", "0 0 1 0", "-1 0 1 1", "0 0 1", "0 0 1 1 2"] {
            shape.data = vec![(BITMAP_PAINT_BOUNDS_KEY.into(), bad.into())];
            assert_eq!(local_bounds(&shape), None);
        }
    }
}
