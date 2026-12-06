use crate::app::App;
use crate::bitmap_paint_bounds;
use crate::ops::PreparedImage;
use std::path::Path;
use tracedraw_core::document::{Document, Shape, ShapeKind};
use tracedraw_core::geometry::Size;
use tracedraw_core::id::IdSource;
use tracedraw_render::{RenderOptions, ViewTransform};

/// Vector formats that can be placed into the standalone bitmap workspace.
/// Raster image formats use the ordinary bitmap drop path.
const EXTENSIONS: &[&str] = &[
    "svg", "svgz", "tdraw", "cdr", "cdt", "cdrt", "cmx", "pdf", "ai", "eps", "ps", "prn", "emf",
    "wmf", "dxf", "plt", "hpgl", "hgl",
];

#[cfg(not(target_arch = "wasm32"))]
const MAX_PIXELS: u64 = 64_000_000;
#[cfg(target_arch = "wasm32")]
const MAX_PIXELS: u64 = 16_000_000;
const MAX_SIDE: u32 = 16_384;
const MIN_DPI: f64 = 36.0;
const MAX_DPI: f64 = 600.0;

pub(crate) fn supports(path: &Path) -> bool {
    path.extension()
        .and_then(|value| value.to_str())
        .is_some_and(|extension| {
            EXTENSIONS
                .iter()
                .any(|supported| supported.eq_ignore_ascii_case(extension))
        })
}

/// Read a vector file into a temporary document and rasterise its first page.
/// The active document is only used for its output resolution and font state.
pub(crate) fn render(app: &mut App, path: &Path) -> Result<(PreparedImage, Size), String> {
    let ext = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !EXTENSIONS.contains(&ext.as_str()) {
        return Err("unsupported vector format".into());
    }

    let source = read_document(app, path, &ext)?;
    app.add_carried_fonts(&source.fonts);
    rasterise(&source, app.document_dpi())
}

fn rasterise(document: &Document, dpi: f64) -> Result<(PreparedImage, Size), String> {
    let page = document.pages.first().ok_or("the drawing has no page")?;
    let options = raster_options(page.size, dpi)?;
    let pixmap = tracedraw_render::render_page(document, page.id, &options)
        .ok_or("the drawing could not be rasterised")?;
    let size = (pixmap.width(), pixmap.height());
    let bounds = bitmap_paint_bounds::occupied_rgba(size, pixmap.data())
        .ok_or("the drawing has no visible content on its page")?;
    let png = pixmap
        .encode_png()
        .map_err(|error| error.to_string())?
        .into();
    Ok((
        PreparedImage {
            png,
            width: options.width,
            height: options.height,
            paint_bounds: Some(bitmap_paint_bounds::classify(size, Some(bounds))),
        },
        page.size,
    ))
}

fn read_document(app: &mut App, path: &Path, ext: &str) -> Result<Document, String> {
    match ext {
        "svg" | "svgz" => read_svg(path).and_then(|text| {
            let imported = tracedraw_io::svg_import::parse(&text, &mut IdSource::default())?;
            document_from_shapes(imported.size, imported.shapes)
        }),
        "tdraw" => {
            app.load_package_fonts(path);
            let bytes = crate::files::read(path).map_err(|error| error.to_string())?;
            let json =
                tracedraw_core::document::tdraw_text(&bytes).map_err(|error| error.to_string())?;
            Document::from_json(&json).map_err(|error| error.to_string())
        }
        "cdr" | "cdt" | "cdrt" | "cmx" => App::open_cdr(path).map(|(document, _)| document),
        "pdf" | "ai" | "eps" | "ps" | "prn" => {
            let bytes = crate::files::read(path).map_err(|error| error.to_string())?;
            let head = &bytes[..bytes.len().min(1024)];
            if crate::app::is_pdf_head(head) {
                read_pdf(app, &bytes)
            } else {
                read_postscript(&bytes)
            }
        }
        "emf" | "wmf" => read_metafile(path),
        "dxf" => read_dxf(path),
        "plt" | "hpgl" | "hgl" => read_plotter(path),
        _ => Err("unsupported vector format".into()),
    }
}

fn read_svg(path: &Path) -> Result<String, String> {
    let bytes = crate::files::read(path).map_err(|error| error.to_string())?;
    if bytes.starts_with(&[0x1f, 0x8b]) {
        use std::io::Read;
        let mut text = String::new();
        flate2::read::GzDecoder::new(bytes.as_slice())
            .read_to_string(&mut text)
            .map_err(|error| error.to_string())?;
        return Ok(text);
    }
    String::from_utf8(bytes).map_err(|error| error.to_string())
}

fn read_pdf(app: &App, bytes: &[u8]) -> Result<Document, String> {
    let mut options = app.pdf_options();
    options.text_as_curves = true;
    let imported =
        tracedraw_io::pdf_import::parse_with_options(bytes, &mut IdSource::default(), "", options)
            .map_err(|error| error.to_string())?;
    let mut page = imported
        .pages
        .into_iter()
        .next()
        .ok_or("the file has no page")?;
    crate::ui::pdf_import_dialog::remaining_text_to_curves(std::slice::from_mut(&mut page));
    let mut document = document_from_shapes(page.size, page.shapes)?;
    document.inks = imported.inks;
    Ok(document)
}

fn read_postscript(bytes: &[u8]) -> Result<Document, String> {
    let imported = tracedraw_io::eps_import::parse(bytes, &mut IdSource::default())?;
    document_from_shapes(imported.size, imported.shapes)
}

fn read_metafile(path: &Path) -> Result<Document, String> {
    let bytes = crate::files::read(path).map_err(|error| error.to_string())?;
    let imported = tracedraw_io::emf::parse(&bytes, &mut IdSource::default())?;
    document_from_shapes(imported.size, imported.shapes)
}

fn read_dxf(path: &Path) -> Result<Document, String> {
    let bytes = crate::files::read(path).map_err(|error| error.to_string())?;
    let text = String::from_utf8_lossy(&bytes);
    let imported = tracedraw_io::dxf::parse(&text, &mut IdSource::default())?;
    document_from_shapes(imported.size, imported.shapes)
}

fn read_plotter(path: &Path) -> Result<Document, String> {
    let bytes = crate::files::read(path).map_err(|error| error.to_string())?;
    let imported = tracedraw_io::plt::parse(&bytes, &mut IdSource::default())?;
    document_from_shapes(imported.size, imported.shapes)
}

fn document_from_shapes(size: Size, shapes: Vec<Shape>) -> Result<Document, String> {
    if shapes.is_empty() {
        return Err("the drawing has no visible content".into());
    }
    let mut document = Document::new("", size);
    let mut ids = document.ids().clone();
    let Some(layer) = document
        .pages
        .first_mut()
        .and_then(|page| page.layers.first_mut())
    else {
        return Err("the drawing has no layer".into());
    };
    layer.shapes = shapes;
    for shape in &mut layer.shapes {
        reid_shape(shape, &mut ids);
    }
    document.set_ids(ids);
    Ok(document)
}

fn reid_shape(shape: &mut Shape, ids: &mut IdSource) {
    shape.id = ids.shape();
    crate::textflow::without_links(&mut shape.data);
    match &mut shape.kind {
        ShapeKind::Group { children } => {
            for child in children {
                reid_shape(child, ids);
            }
        }
        ShapeKind::ClipFrame { frame, contents } => {
            reid_shape(frame, ids);
            for child in contents {
                reid_shape(child, ids);
            }
        }
        _ => {}
    }
}

/// Choose a resolution whose actual whole-page raster fits both limits.
fn raster_options(size: Size, requested: f64) -> Result<RenderOptions, String> {
    if !size.width.is_finite()
        || !size.height.is_finite()
        || size.width <= 0.0
        || size.height <= 0.0
    {
        return Err("the drawing has an invalid page size".into());
    }
    let dpi = if requested.is_finite() {
        requested.clamp(MIN_DPI, MAX_DPI)
    } else {
        MIN_DPI
    };
    // Each side can round up by one pixel. Reserve that room before
    // computing the resolution, then verify the actual pixel dimensions.
    let side = f64::from(MAX_SIDE - 1);
    let area = (MAX_PIXELS - 2 * u64::from(MAX_SIDE) - 1) as f64;
    let zoom = (dpi / 25.4)
        .min(side / size.width.max(size.height))
        .min(area.sqrt() / size.width.sqrt() / size.height.sqrt());
    if !(zoom.is_finite() && zoom > 0.0) {
        return Err("the drawing page is too large to rasterise".into());
    }
    let (width, height, view) = ViewTransform::whole_page(size.width, size.height, zoom);
    if width.max(height) > MAX_SIDE || u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err("the drawing page is too large to rasterise".into());
    }
    // Placement stores its physical size as a separate DPI for each axis.
    let dpi_x = f64::from(width) * 25.4 / size.width;
    let dpi_y = f64::from(height) * 25.4 / size.height;
    if !(dpi_x.is_finite() && dpi_x > 0.0)
        || !(dpi_y.is_finite() && dpi_y > 0.0)
        || !view.stretch_y.is_finite()
    {
        return Err("the drawing page has an unsupported scale".into());
    }
    Ok(RenderOptions {
        width,
        height,
        view,
        ..RenderOptions::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::{Color, Fill, ShapeId};

    fn document() -> Document {
        Document::new("Vector", Size::new(100.0, 100.0))
    }

    #[test]
    fn raster_size_caps_actual_dimensions() {
        for size in [
            Size::new(500_000.0, 500_000.0),
            Size::new(500_000.0, 1.0),
            Size::new(10_000.0, 20_000.0),
        ] {
            let options = raster_options(size, 600.0).expect("large page fits at reduced DPI");
            assert!(options.view.zoom < 600.0 / 25.4);
            assert!(options.width.max(options.height) <= MAX_SIDE);
            assert!(u64::from(options.width) * u64::from(options.height) <= MAX_PIXELS);
        }
    }

    #[test]
    fn raster_size_rejects_invalid_page_dimensions() {
        assert!(raster_options(Size::new(0.0, 100.0), 96.0).is_err());
        assert!(raster_options(Size::new(100.0, -1.0), 96.0).is_err());
        assert!(raster_options(Size::new(f64::NAN, 100.0), 96.0).is_err());
        assert!(raster_options(Size::new(f64::INFINITY, 100.0), 96.0).is_err());
    }

    #[test]
    fn visible_page_background_is_rasterised() {
        let mut document = document();
        document.pages[0].background = Some(Fill::Solid(Color::WHITE));

        let (image, size) = rasterise(&document, 36.0).expect("background raster");
        let pixels = crate::bitmap_fx::decode(&image.png).expect("raster PNG");
        assert_eq!(size, document.pages[0].size);
        assert_eq!(pixels.get_pixel(0, 0).0, [255; 4]);
    }

    #[test]
    fn off_page_objects_do_not_count_as_visible_content() {
        let mut document = document();
        let layer = &mut document.pages[0].layers[0];
        let mut shape = Shape::new(
            ShapeId(3),
            ShapeKind::Rect {
                rect: tracedraw_core::Rect::new(200.0, 200.0, 220.0, 220.0),
                radius: 0.0,
                corners: None,
            },
        );
        shape.fill = Fill::Solid(Color::BLACK);
        layer.shapes.push(shape);

        assert!(rasterise(&document, 36.0).is_err());
    }
}
