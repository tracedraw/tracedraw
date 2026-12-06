//! Pixel preparation for the standalone bitmap workspace's Image Size command.

use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};

use image::imageops::{self, FilterType};
use image::{GrayImage, ImageFormat, ImageReader, Rgba, Rgba32FImage, RgbaImage};
use serde::Deserialize;
use tracedraw_core::command::BitmapResize;
use tracedraw_core::{Affine, Document, Shape, ShapeKind, SharedBytes};

use crate::bitmap_file;
use crate::bitmap_fx;
use crate::bitmap_layer_appearance;
use crate::pixel_edit::PixelImage;
use crate::pixel_keep;
use crate::pixel_style::LayerStyle;

const TOO_LARGE: &str = "bitmap.image_size.too_large";
const READ_FAILED: &str = "bitmap.image_size.read_failed";
const CANCELLED: &str = "bitmap.image_size.failed";
// The largest side accepted by the existing resampler.
const MAX_SIDE: u32 = 20_000;
#[cfg(not(target_arch = "wasm32"))]
const PIXEL_MEMORY: u64 = 512 << 20;
#[cfg(target_arch = "wasm32")]
const PIXEL_MEMORY: u64 = 128 << 20;

type Dimensions = (u32, u32);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Sampling {
    #[default]
    Automatic,
    PreserveDetails,
    BicubicSmoother,
    BicubicSharper,
    Bicubic,
    Nearest,
    Bilinear,
    Lanczos,
}

impl Sampling {
    pub(crate) const ALL: [Self; 8] = [
        Self::Automatic,
        Self::PreserveDetails,
        Self::BicubicSmoother,
        Self::BicubicSharper,
        Self::Bicubic,
        Self::Nearest,
        Self::Bilinear,
        Self::Lanczos,
    ];

    fn for_size(self, from: Dimensions, to: Dimensions) -> Self {
        if self != Self::Automatic {
            return self;
        }
        if to.0 > from.0 || to.1 > from.1 {
            Self::PreserveDetails
        } else if to != from {
            Self::BicubicSharper
        } else {
            Self::Lanczos
        }
    }

    fn filter(self) -> FilterType {
        match self {
            Self::Nearest => FilterType::Nearest,
            Self::Bilinear => FilterType::Triangle,
            Self::Bicubic | Self::BicubicSmoother | Self::BicubicSharper => FilterType::CatmullRom,
            Self::Automatic | Self::PreserveDetails | Self::Lanczos => FilterType::Lanczos3,
        }
    }
}

/// Read the existing drawing and build all replacements before the command is applied.
pub(crate) fn prepare(
    doc: &Document,
    scale: (f64, f64),
    method: Sampling,
    cancelled: &AtomicBool,
) -> Result<Vec<BitmapResize>, &'static str> {
    check_cancelled(cancelled)?;
    let mut replacements = Vec::new();
    let mut saved_bytes = 0;
    let layers = doc
        .master
        .iter()
        .chain(doc.pages.iter().flat_map(|page| &page.layers));
    for layer in layers {
        check_cancelled(cancelled)?;
        for shape in &layer.shapes {
            prepare_shape(
                shape,
                Affine::IDENTITY,
                scale,
                method,
                &mut replacements,
                &mut saved_bytes,
                cancelled,
            )?;
        }
    }
    check_cancelled(cancelled)?;
    Ok(replacements)
}

fn check_cancelled(cancelled: &AtomicBool) -> Result<(), &'static str> {
    if cancelled.load(Ordering::Relaxed) {
        return Err(CANCELLED);
    }
    Ok(())
}

fn prepare_shape(
    shape: &Shape,
    parent: Affine,
    scale: (f64, f64),
    method: Sampling,
    out: &mut Vec<BitmapResize>,
    saved_bytes: &mut u64,
    cancelled: &AtomicBool,
) -> Result<(), &'static str> {
    check_cancelled(cancelled)?;
    let transform = parent * shape.transform;
    let mut visit =
        |child: &Shape| prepare_shape(child, transform, scale, method, out, saved_bytes, cancelled);
    match &shape.kind {
        ShapeKind::Group { children } => children.iter().try_for_each(&mut visit),
        ShapeKind::ClipFrame { frame, contents } => {
            visit(frame.as_ref())?;
            contents.iter().try_for_each(visit)
        }
        ShapeKind::Bitmap { .. }
            if !crate::bitmap_layer_kind::is_embedded(shape)
                && !shape.data.iter().any(|(key, _)| key == "bitmap.link") =>
        {
            if let Some(replacement) = prepare_bitmap(
                shape,
                local_scale(transform, scale),
                method,
                saved_bytes,
                cancelled,
            )? {
                out.push(replacement);
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Picture pixels follow the local axes, including rotated pictures inside a group.
fn local_scale(transform: Affine, (sx, sy): (f64, f64)) -> (f64, f64) {
    let [a, b, c, d, _, _] = transform.as_coeffs();
    let along = |x: f64, y: f64, fallback| {
        let length = x.hypot(y);
        if length.is_finite() && length > 0.0 {
            (x / length * sx).hypot(y / length * sy)
        } else {
            fallback
        }
    };
    (along(a, b, sx), along(c, d, sy))
}

/// Only count fields that affect the allocation before decoding a saved stack.
#[derive(Deserialize)]
struct StackFootprint {
    check: String,
    layers: Vec<LayerFootprint>,
}

#[derive(Deserialize)]
struct LayerFootprint {
    mask: Option<serde::de::IgnoredAny>,
    text: Option<serde::de::IgnoredAny>,
}

fn prepare_bitmap(
    shape: &Shape,
    mut scale: (f64, f64),
    method: Sampling,
    saved_bytes: &mut u64,
    cancelled: &AtomicBool,
) -> Result<Option<BitmapResize>, &'static str> {
    let ShapeKind::Bitmap { rect, png, fx, .. } = &shape.kind else {
        return Ok(None);
    };
    let original = png_size(png)?;
    let stack = shape
        .data
        .iter()
        .find(|(key, _)| key == pixel_keep::DATA_KEY)
        .map(|(_, data)| serde_json::from_str::<StackFootprint>(data).map_err(|_| READ_FAILED))
        .transpose()?
        // Other picture operations can leave a stale cached stack. The picture
        // editor already opens the current PNG alone when its fingerprint changed.
        .filter(|stack| {
            u64::from_str_radix(&stack.check, 16).ok() == Some(pixel_keep::fingerprint(png))
        });
    let stack_buffers = stack.as_ref().map_or(0, |stack| {
        if stack.layers.iter().any(|layer| layer.text.is_some()) {
            // Editable text has one pixel scale for the font. The layer's
            // page transform carries any non-uniform stretch.
            let uniform = scale.0.sqrt() * scale.1.sqrt();
            scale = (uniform, uniform);
        }
        stack
            .layers
            .iter()
            .map(|layer| 4 + u64::from(layer.mask.is_some()))
            .sum()
    });
    let size = target_size(original, scale)?;
    let fx_size = fx
        .as_ref()
        .map(|fx| -> Result<_, &'static str> {
            let original = png_size(&fx.png)?;
            let size = target_size(original, scale)?;
            Ok((original, size))
        })
        .transpose()?;
    if size == original && fx_size.is_none_or(|(from, to)| from == to) {
        return Ok(None);
    }
    check_memory(original, size, method, stack_buffers, *saved_bytes)?;
    let mut fx = fx.clone();
    if let (Some((from, to)), Some(source)) = (fx_size.filter(|(from, to)| from != to), fx.as_mut())
    {
        check_cancelled(cancelled)?;
        check_memory(from, to, method, 0, *saved_bytes)?;
        let resized = resize_png(&source.png, to, method)?;
        source.png = resized.1;
        (source.width_px, source.height_px) = to;
        *saved_bytes += source.png.len() as u64;
    }

    let mut data = shape.data.clone();
    let png = if size == original {
        png.clone()
    } else {
        check_cancelled(cancelled)?;
        let (pixels, encoded) = resize_png(png, size, method)?;
        crate::bitmap_paint_bounds::update_after_resize(&mut data, &pixels, original);
        if stack.is_some() {
            let (_, saved) = data
                .iter_mut()
                .find(|(key, _)| key == pixel_keep::DATA_KEY)
                .ok_or(READ_FAILED)?;
            *saved = resize_stack(saved, png, &encoded, original, size, method, cancelled)?;
            if let Some(mut style) = bitmap_layer_appearance::object_style(shape) {
                rescale_style(&mut style, pixel_scale(original, size));
                bitmap_layer_appearance::write_object_style(&mut data, Some(style))
                    .ok_or(READ_FAILED)?;
            }
        }
        *saved_bytes += encoded.len() as u64;
        encoded
    };
    *saved_bytes += data
        .iter()
        .map(|(key, value)| (key.len() + value.len()) as u64)
        .sum::<u64>();
    if *saved_bytes > PIXEL_MEMORY {
        return Err(TOO_LARGE);
    }
    Ok(Some(BitmapResize {
        shape: shape.id,
        kind: ShapeKind::Bitmap {
            rect: *rect,
            width_px: size.0,
            height_px: size.1,
            png,
            fx,
        },
        data,
    }))
}

fn png_size(png: &[u8]) -> Result<Dimensions, &'static str> {
    ImageReader::with_format(Cursor::new(png), ImageFormat::Png)
        .into_dimensions()
        .map_err(|_| READ_FAILED)
}

fn target_size((w, h): Dimensions, (sx, sy): (f64, f64)) -> Result<Dimensions, &'static str> {
    fn axis(count: u32, scale: f64) -> Result<u32, &'static str> {
        let next = (f64::from(count) * scale).round();
        if !next.is_finite() || next > f64::from(MAX_SIDE) || scale <= 0.0 {
            return Err(TOO_LARGE);
        }
        Ok((next as u32).max(1))
    }
    Ok((axis(w, sx)?, axis(h, sy)?))
}

fn check_memory(
    from: Dimensions,
    to: Dimensions,
    method: Sampling,
    stack_buffers: u64,
    saved: u64,
) -> Result<(), &'static str> {
    let area = |(w, h)| u64::from(w) * u64::from(h);
    // The filters use RGBA32F input and a vertical pass before the final image.
    // The smoothing and sharpening passes can hold two more floating-point buffers.
    let input = area(from).saturating_mul(20 + stack_buffers);
    let output = area(to).saturating_mul(24 + stack_buffers);
    let intermediate = 16 * area((from.0, to.1));
    let detail = if matches!(
        method.for_size(from, to),
        Sampling::PreserveDetails | Sampling::BicubicSmoother | Sampling::BicubicSharper
    ) {
        area(to) * 32
    } else {
        0
    };
    if input
        .saturating_add(output)
        .saturating_add(intermediate)
        .saturating_add(detail)
        .saturating_add(saved)
        > PIXEL_MEMORY
    {
        Err(TOO_LARGE)
    } else {
        Ok(())
    }
}

fn resize_png(
    png: &[u8],
    size: Dimensions,
    method: Sampling,
) -> Result<(RgbaImage, SharedBytes), &'static str> {
    let pixels = bitmap_fx::decode(png).ok_or(READ_FAILED)?;
    let pixels = resize_rgba(pixels, size, method);
    let encoded =
        bitmap_file::encode_as(&pixels, bitmap_file::file_mode(png)).ok_or(READ_FAILED)?;
    Ok((pixels, encoded.into()))
}

const SMOOTHER_SIGMA: f32 = 0.65;
const SHARPER_SIGMA: f32 = 0.75;

fn resize_rgba(pixels: RgbaImage, (w, h): Dimensions, method: Sampling) -> RgbaImage {
    let from = pixels.dimensions();
    let to = (w, h);
    if to == from {
        return pixels;
    }
    let method = method.for_size(from, to);
    let filter = method.filter();
    let resized = if method == Sampling::Nearest || pixels.pixels().all(|q| q[3] == 255) {
        imageops::resize(&pixels, w, h, filter)
    } else {
        resize_premultiplied(&pixels, to, filter)
    };
    match method {
        Sampling::BicubicSmoother => crate::fx::util::gaussian(&resized, SMOOTHER_SIGMA),
        Sampling::BicubicSharper => {
            crate::fx::noise::unsharp(&resized, SHARPER_SIGMA, 0.55, 2.0, true)
        }
        Sampling::PreserveDetails => {
            let growth = (w as f32 / from.0 as f32).max(h as f32 / from.1 as f32);
            if growth <= 1.05 {
                return resized;
            }
            let sigma = (0.6 * growth).clamp(0.6, 4.0);
            let amount = (0.35 + 0.25 * growth.ln()).clamp(0.35, 1.2);
            crate::fx::noise::unsharp(&resized, sigma, amount, 2.0, true)
        }
        _ => resized,
    }
}

fn resize_premultiplied(pixels: &RgbaImage, (w, h): Dimensions, filter: FilterType) -> RgbaImage {
    // Interpolating straight RGBA would mix hidden colours into the edges.
    let premultiplied = Rgba32FImage::from_fn(pixels.width(), pixels.height(), |x, y| {
        let [r, g, b, alpha] = pixels.get_pixel(x, y).0;
        let a = f32::from(alpha) / 255.0;
        Rgba([
            f32::from(r) * a / 255.0,
            f32::from(g) * a / 255.0,
            f32::from(b) * a / 255.0,
            a,
        ])
    });
    let resized = imageops::resize(&premultiplied, w, h, filter);
    RgbaImage::from_fn(w, h, |x, y| {
        let [r, g, b, a] = resized.get_pixel(x, y).0;
        if a <= 0.0 {
            return Rgba([0; 4]);
        }
        let byte = |channel: f32| (channel.clamp(0.0, 1.0) * 255.0).round() as u8;
        Rgba([byte(r / a), byte(g / a), byte(b / a), byte(a)])
    })
}

fn resize_mask(mask: &GrayImage, (w, h): Dimensions, method: Sampling) -> GrayImage {
    let method = method.for_size(mask.dimensions(), (w, h));
    let resized = imageops::resize(mask, w, h, method.filter());
    match method {
        Sampling::BicubicSmoother => imageops::blur(&resized, SMOOTHER_SIGMA),
        Sampling::BicubicSharper => imageops::unsharpen(&resized, SHARPER_SIGMA, 2),
        _ => resized,
    }
}

fn pixel_scale(from: Dimensions, to: Dimensions) -> (f32, f32) {
    (to.0 as f32 / from.0 as f32, to.1 as f32 / from.1 as f32)
}

fn rescale_style(style: &mut LayerStyle, (sx, sy): (f32, f32)) {
    scale_style_lengths(style, (sx * sy).sqrt());
}

pub(crate) fn scale_style_lengths(style: &mut LayerStyle, gain: f32) {
    style.drop_shadow.distance *= gain;
    style.drop_shadow.size *= gain;
    style.inner_shadow.distance *= gain;
    style.inner_shadow.size *= gain;
    style.outer_glow.size *= gain;
    style.inner_glow.size *= gain;
    style.bevel.size *= gain;
    style.bevel.soften *= gain;
    style.satin.distance *= gain;
    style.satin.size *= gain;
    style.stroke.size *= gain;
    style.pattern_overlay.tile = (style.pattern_overlay.tile as f32 * gain).round().max(1.0) as u32;
}

/// Sample a standalone picture's editable layers on the style render grid.
/// The picture's document rectangle is kept by the caller.
pub(crate) fn resample_style_pixels(pixels: &mut PixelImage, size: Dimensions) {
    let from = pixels.img.dimensions();
    let (sx, sy) = pixel_scale(from, size);
    let method = Sampling::Bilinear;
    pixels.img = resize_rgba(std::mem::take(&mut pixels.img), size, method);
    for layer in &mut pixels.layers {
        if layer.img.dimensions() == from {
            layer.img = resize_rgba(std::mem::take(&mut layer.img), size, method);
        }
        if let Some(mask) = &mut layer.mask {
            *mask = resize_mask(mask, size, method);
        }
        if let Some(text) = &mut layer.text {
            text.at.0 *= sx;
            text.at.1 *= sy;
            text.size *= sy;
        }
        if let Some(style) = &mut layer.style {
            rescale_style(style, (sx, sy));
        }
    }
}

fn resize_stack(
    stack: &str,
    source: &[u8],
    result: &[u8],
    from: Dimensions,
    to: Dimensions,
    method: Sampling,
    cancelled: &AtomicBool,
) -> Result<String, &'static str> {
    check_cancelled(cancelled)?;
    let (mut layers, active) = pixel_keep::load(stack, source).ok_or(READ_FAILED)?;
    let (sx, sy) = pixel_scale(from, to);
    for layer in &mut layers {
        check_cancelled(cancelled)?;
        if layer.img.dimensions() != from
            || layer
                .mask
                .as_ref()
                .is_some_and(|mask| mask.dimensions() != from)
        {
            return Err(READ_FAILED);
        }
        let pixels = std::mem::take(&mut layer.img);
        layer.img = resize_rgba(pixels, to, method);
        if let Some(mask) = &mut layer.mask {
            *mask = resize_mask(mask, to, method);
        }
        if let Some(text) = &mut layer.text {
            text.at.0 *= sx;
            text.at.1 *= sy;
            text.size *= sy;
        }
        if let Some(style) = &mut layer.style {
            rescale_style(style, (sx, sy));
        }
    }
    check_cancelled(cancelled)?;
    let img = std::mem::take(&mut layers.get_mut(active).ok_or(READ_FAILED)?.img);
    let image = PixelImage {
        img,
        sel: None,
        origin: (0, 0),
        layers,
        active,
        bitmap_object_style: None,
    };
    pixel_keep::save(&image, result).ok_or(READ_FAILED)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Luma;
    use tracedraw_core::{BitmapFxStack, Rect, ShapeId};

    fn picture(id: u64, pixels: &RgbaImage, data: Vec<(String, String)>) -> Shape {
        let mut shape = Shape::new(
            ShapeId(id),
            ShapeKind::Bitmap {
                rect: Rect::new(-3.0, -4.0, 9.0, 7.0),
                width_px: pixels.width(),
                height_px: pixels.height(),
                png: bitmap_fx::encode(pixels).expect("picture PNG").into(),
                fx: None,
            },
        );
        shape.data = data;
        shape
    }

    fn drawing(shapes: Vec<Shape>) -> Document {
        let mut doc = Document::default();
        let page = doc.pages.first_mut().expect("page");
        page.layers.first_mut().expect("layer").shapes = shapes;
        doc
    }

    #[test]
    fn resampling_keeps_saved_layers_masks_text_and_effect_source_editable() {
        let red = Rgba([210, 50, 10, 255]);
        let original = RgbaImage::from_pixel(4, 2, red);
        let mut stack = PixelImage::new(original.clone());
        stack.layers[0].locked = true;
        stack.add_layer("Words");
        stack.img.put_pixel(1, 0, Rgba([30, 20, 160, 255]));
        let active = &mut stack.layers[1];
        active.opacity = 0.7;
        active.visible = false;
        active.mask = Some(GrayImage::from_fn(4, 2, |x, _| {
            Luma([if x == 0 { 0 } else { 255 }])
        }));
        active.text = Some(crate::pixel_text::PixelText {
            text: "Editable".into(),
            size: 15.0,
            at: (1.0, 2.0),
            ..Default::default()
        });
        let mut style = crate::pixel_style::LayerStyle::default();
        style.drop_shadow.on = true;
        style.drop_shadow.distance = 3.0;
        active.style = Some(style);
        let mut object_style = LayerStyle::default();
        object_style.stroke.on = true;
        object_style.stroke.size = 4.0;
        object_style.fill_opacity = 0.5;
        let mut shape = picture(101, &original, Vec::new());
        bitmap_layer_appearance::write_object_style(&mut shape.data, Some(object_style))
            .expect("object style data");
        let ShapeKind::Bitmap { rect, png, fx, .. } = &mut shape.kind else {
            unreachable!();
        };
        shape.data.push((
            pixel_keep::DATA_KEY.into(),
            pixel_keep::save(&stack, png).expect("saved stack"),
        ));
        *fx = Some(Box::new(BitmapFxStack {
            rect: *rect,
            width_px: 2,
            height_px: 1,
            png: bitmap_fx::encode(&RgbaImage::from_pixel(2, 1, red))
                .expect("original effect pixels")
                .into(),
            effects: Vec::new(),
        }));
        let doc = drawing(vec![shape]);
        let replacements = prepare(&doc, (2.0, 2.0), Sampling::Nearest, &AtomicBool::new(false))
            .expect("resampled");
        let [changed] = replacements.as_slice() else {
            panic!("one picture");
        };
        let ShapeKind::Bitmap {
            width_px,
            height_px,
            png,
            fx: Some(fx),
            ..
        } = &changed.kind
        else {
            panic!("bitmap with original effect source");
        };
        assert_eq!((*width_px, *height_px), (8, 4));
        assert_eq!((fx.width_px, fx.height_px), (4, 2));
        assert_eq!(png_size(&fx.png), Ok((4, 2)));
        let saved = &changed
            .data
            .iter()
            .find(|field| field.0 == pixel_keep::DATA_KEY)
            .expect("saved editable layers")
            .1;
        let (layers, selected) = pixel_keep::load(saved, png).expect("resized saved layers");
        let [bottom, top] = layers.as_slice() else {
            panic!("two editable layers");
        };
        assert_eq!(selected, 1);
        assert_eq!(bottom.img, RgbaImage::from_pixel(8, 4, red));
        assert!(bottom.locked);
        assert_eq!(top.img.dimensions(), (8, 4));
        assert_eq!(top.opacity, 0.7);
        assert!(!top.visible);
        assert_eq!(top.name, "Words");
        let mask = top.mask.as_ref().expect("resized mask");
        assert_eq!(mask.dimensions(), (8, 4));
        assert_eq!((mask.get_pixel(1, 0)[0], mask.get_pixel(2, 0)[0]), (0, 255));
        let text = top.text.as_ref().expect("editable text");
        assert_eq!(text.text, "Editable");
        assert_eq!(text.size, 30.0);
        assert_eq!(text.at, (2.0, 4.0));
        let style = top.style.expect("editable style");
        assert!(style.drop_shadow.on);
        assert_eq!(style.drop_shadow.distance, 6.0);
        let mut shape = Shape::new(changed.shape, changed.kind.clone());
        shape.data = changed.data.clone();
        let style = bitmap_layer_appearance::object_style(&shape).expect("editable object style");
        assert!(style.stroke.on);
        assert_eq!(style.stroke.size, 8.0);
        assert_eq!(bitmap_layer_appearance::styled_fill(&shape), Some(0.5));
    }

    #[test]
    fn resampling_uses_rotated_axes_and_leaves_embedded_or_linked_sources() {
        let image = RgbaImage::from_pixel(4, 2, Rgba([1, 2, 3, 255]));
        let child = picture(101, &image, Vec::new());
        let mut rotated = Shape::new(
            ShapeId(103),
            ShapeKind::Group {
                children: vec![child],
            },
        );
        rotated.transform = Affine::rotate(std::f64::consts::FRAC_PI_2);
        let embedded = picture(104, &image, vec![("bitmap.embedded".into(), "1".into())]);
        let linked = picture(
            105,
            &image,
            vec![("bitmap.link".into(), "source.png".into())],
        );
        let doc = drawing(vec![rotated, embedded, linked]);
        let changed = prepare(&doc, (3.0, 2.0), Sampling::Nearest, &AtomicBool::new(false))
            .expect("resampled");
        let [child] = changed.as_slice() else {
            panic!("one editable picture");
        };
        assert_eq!(child.shape, ShapeId(101));
        assert!(matches!(
            child.kind,
            ShapeKind::Bitmap {
                width_px: 8,
                height_px: 6,
                ..
            }
        ));
    }

    #[test]
    fn resampling_keeps_hidden_colors_out_of_transparent_edges() {
        let input = RgbaImage::from_fn(2, 1, |x, _| {
            if x == 0 {
                Rgba([255, 0, 0, 255])
            } else {
                Rgba([0, 0, 255, 0])
            }
        });
        let resized = resize_rgba(input, (3, 1), Sampling::Lanczos);
        let [r, g, b, a] = resized.get_pixel(1, 0).0;
        assert_eq!((r, g, b), (255, 0, 0));
        assert!((126..=129).contains(&a));
    }

    #[test]
    fn resampling_methods_produce_distinct_results_and_preserve_transparent_edge_colors() {
        let gray = RgbaImage::from_fn(5, 3, |x, _| {
            let value = if x < 2 { 65 } else { 180 };
            Rgba([value, value, value, 255])
        });
        let methods = [
            Sampling::BicubicSmoother,
            Sampling::BicubicSharper,
            Sampling::Bicubic,
            Sampling::Bilinear,
            Sampling::Nearest,
            Sampling::Lanczos,
        ];
        let resized = methods.map(|method| resize_rgba(gray.clone(), (17, 9), method));
        for pair in resized.windows(2) {
            assert_ne!(pair.first(), pair.last());
        }
        assert_eq!(
            resize_rgba(gray.clone(), (17, 9), Sampling::Automatic),
            resize_rgba(gray.clone(), (17, 9), Sampling::PreserveDetails)
        );
        assert_eq!(
            resize_rgba(gray.clone(), (3, 2), Sampling::Automatic),
            resize_rgba(gray, (3, 2), Sampling::BicubicSharper)
        );

        let edge = RgbaImage::from_fn(3, 2, |x, _| {
            if x < 2 {
                Rgba([255, 0, 0, 255])
            } else {
                Rgba([0, 0, 255, 0])
            }
        });
        for method in Sampling::ALL
            .into_iter()
            .filter(|m| *m != Sampling::Nearest)
        {
            let result = resize_rgba(edge.clone(), (13, 5), method);
            assert!(
                result.pixels().any(|q| (1..255).contains(&q[3])),
                "{method:?}"
            );
            assert!(
                result.pixels().filter(|q| q[3] > 0).all(|q| q[2] == 0),
                "{method:?}"
            );
        }
    }

    #[test]
    fn resampling_rejects_excessive_sizes_and_invalid_pngs_before_returning_updates() {
        let image = RgbaImage::from_pixel(4, 2, Rgba([1, 2, 3, 255]));
        let good = picture(101, &image, Vec::new());
        let doc = drawing(vec![good.clone()]);
        let cancelled = AtomicBool::new(false);
        assert_eq!(
            prepare(&doc, (6000.0, 2.0), Sampling::Nearest, &cancelled),
            Err(TOO_LARGE)
        );
        assert_eq!(
            prepare(&doc, (4000.0, 4000.0), Sampling::Lanczos, &cancelled),
            Err(TOO_LARGE)
        );
        let mut bad = picture(102, &image, Vec::new());
        if let ShapeKind::Bitmap { png, .. } = &mut bad.kind {
            *png = SharedBytes::from(vec![0, 1, 2]);
        }
        let doc = drawing(vec![good, bad]);
        assert_eq!(
            prepare(&doc, (2.0, 2.0), Sampling::Nearest, &cancelled),
            Err(READ_FAILED)
        );
    }

    #[test]
    fn resampling_stops_before_reading_a_picture_when_cancelled() {
        let image = RgbaImage::new(1, 1);
        let mut bad = picture(101, &image, Vec::new());
        if let ShapeKind::Bitmap { png, .. } = &mut bad.kind {
            *png = SharedBytes::from(vec![0, 1, 2]);
        }
        let doc = drawing(vec![bad]);
        let cancelled = AtomicBool::new(true);
        assert_eq!(
            prepare(&doc, (2.0, 2.0), Sampling::Nearest, &cancelled),
            Err(CANCELLED)
        );
    }
}
