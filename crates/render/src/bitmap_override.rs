//! The live pixels of one bitmap in a temporary rendering of a document.

use crate::bitmap_style_passes::BitmapStylePasses;
use crate::image_cache::{decode_level, halve, MAX_LEVEL};
use std::sync::{Arc, OnceLock};
use tiny_skia::Pixmap;
use tracedraw_core::live::Effect;
use tracedraw_core::{Document, Shape, ShapeId, ShapeKind, SharedBytes};

/// Pixels for an interactive preview, taken from the same reduced images
/// that the page renderer caches. The texture must fit the device's limit.
pub fn bitmap_preview_pixels(png: &[u8], source_side: u32, max_side: u32) -> Option<Arc<Pixmap>> {
    let mut side = source_side;
    let mut level = 0;
    while side > max_side && level < MAX_LEVEL {
        side = side.div_ceil(2);
        level += 1;
    }
    let image = decode_level(png, level)?;
    (image.width().max(image.height()) <= max_side).then_some(image)
}

/// A picture being edited, shared by the page's bands and nested renderers.
#[derive(Debug)]
pub struct BitmapOverride {
    shape: ShapeId,
    marker: SharedBytes,
    original: Arc<Pixmap>,
    /// Only geometry effects that inspect encoded pixels ask for these bytes.
    encoded: OnceLock<Option<SharedBytes>>,
    style_passes: Option<Arc<BitmapStylePasses>>,
    /// Each slot is half the size of the level before it. Bands share the
    /// result when several ask for the same level of a large picture.
    smaller: [OnceLock<Option<Arc<Pixmap>>>; MAX_LEVEL as usize],
}

impl BitmapOverride {
    /// Use `pixels` for the bitmap whose `png` shares the `marker` allocation
    /// and whose ID is `shape`. The marker can be empty. Keep the bitmap's
    /// declared width and height equal to the dimensions of `pixels`.
    pub fn new(shape: ShapeId, marker: SharedBytes, pixels: Pixmap) -> Self {
        Self {
            shape,
            marker,
            original: Arc::new(pixels),
            encoded: Default::default(),
            style_passes: None,
            smaller: Default::default(),
        }
    }

    /// Set the live passes of a styled bitmap without encoding the preview.
    pub fn with_style_passes(mut self, passes: Option<Arc<BitmapStylePasses>>) -> Self {
        self.style_passes = passes;
        self
    }

    pub(super) fn style_passes(
        &self,
        shape: ShapeId,
        png: &SharedBytes,
    ) -> Option<&BitmapStylePasses> {
        self.style_passes
            .as_deref()
            .filter(|_| self.matches(shape, png))
    }

    pub(super) fn matches(&self, shape: ShapeId, png: &SharedBytes) -> bool {
        self.shape == shape && SharedBytes::ptr_eq(&self.marker, png)
    }

    /// Geometry effects such as perspective and contour read the bitmap in the
    /// document while working out its bounds and the objects they produce.
    /// Give them actual bytes before the page is measured or divided into bands.
    pub(super) fn document_for_geometry(&self, doc: &Document) -> Option<Document> {
        let top = doc.top_level_of(self.shape)?;
        let (_, root) = doc.shape(top).ok()?;
        if !self.needs_geometry_source(root, false) {
            return None;
        }
        let encoded = self
            .encoded
            .get_or_init(|| self.original.encode_png().ok().map(Into::into))
            .as_ref()?;
        let mut drawing = doc.clone();
        let ShapeKind::Bitmap { png, .. } = &mut drawing.find_shape_mut(self.shape)?.kind else {
            return None;
        };
        *png = encoded.clone();
        Some(drawing)
    }

    fn needs_geometry_source(&self, shape: &Shape, inherited: bool) -> bool {
        let geometry = inherited
            || shape.effects.iter().any(|effect| {
                !effect.drawn_by_renderer()
                    && !matches!(effect, Effect::FillOpacity { .. } | Effect::Feather { .. })
            });
        match &shape.kind {
            ShapeKind::Bitmap { png, .. } => geometry && self.matches(shape.id, png),
            ShapeKind::Group { children } => children
                .iter()
                .any(|s| self.needs_geometry_source(s, geometry)),
            ShapeKind::ClipFrame { frame, contents } => {
                self.needs_geometry_source(frame, geometry)
                    || contents
                        .iter()
                        .any(|s| self.needs_geometry_source(s, geometry))
            }
            _ => false,
        }
    }

    pub(super) fn level(&self, level: u32) -> Option<Arc<Pixmap>> {
        let level = level.min(MAX_LEVEL);
        if level == 0 {
            return Some(self.original.clone());
        }
        self.smaller[(level - 1) as usize]
            .get_or_init(|| {
                let previous = self.level(level - 1)?;
                if previous.width() == 1 && previous.height() == 1 {
                    return Some(previous);
                }
                halve(&previous).map(Arc::new)
            })
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{render_page_on_one_thread, RenderOptions, ViewTransform};
    use tracedraw_core::geometry::{Point, Rect, Size};
    use tracedraw_core::{Color, Fill, PageId};

    fn pixels() -> Pixmap {
        let mut image = Pixmap::new(97, 65).unwrap();
        for (index, p) in image.pixels_mut().iter_mut().enumerate() {
            let (x, y) = (index % 97, index / 97);
            let alpha = if (x / 8 + y / 5) % 3 == 0 { 0 } else { 189 };
            *p = tiny_skia::ColorU8::from_rgba((2 * x) as u8, (3 * y) as u8, 89, alpha)
                .premultiply();
        }
        image
    }

    fn picture(png: SharedBytes, effect: Option<Effect>, alpha_fill: bool) -> (Document, PageId) {
        let mut doc = Document::new("T", Size::new(64.0, 64.0));
        let page = doc.pages[0].id;
        let mut paper = Shape::new(
            ShapeId(1),
            ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 64.0, 64.0),
                radius: 0.0,
                corners: None,
            },
        );
        paper.fill = Fill::Solid(Color::rgb8(51, 165, 231));
        paper.stroke = None;
        let mut image = Shape::new(
            ShapeId(2),
            ShapeKind::Bitmap {
                rect: Rect::new(10.0, 27.0, 44.0, 49.0),
                width_px: 97,
                height_px: 65,
                png,
                fx: None,
            },
        );
        image.fill = if alpha_fill {
            Fill::Solid(Color::rgb8(208, 19, 60))
        } else {
            Fill::None
        };
        image.bitmap_alpha_fill = alpha_fill;
        image.stroke = None;
        image.shadow = Some(tracedraw_core::Shadow {
            offset: tracedraw_core::geometry::Vec2::new(4.0, -5.0),
            blur: 0.0,
            ..Default::default()
        });
        image.effects.extend(effect);
        let mut group = Shape::new(
            ShapeId(3),
            ShapeKind::Group {
                children: vec![image],
            },
        );
        group.opacity = 0.8;
        doc.pages[0].layers[0].shapes = vec![paper, group];
        (doc, page)
    }

    #[test]
    fn bitmap_override_matches_the_encoded_pixels_in_nested_page_renders() {
        let image = pixels();
        let png: SharedBytes = image.encode_png().unwrap().into();
        let marker: SharedBytes = Vec::new().into();
        let live = Arc::new(BitmapOverride::new(ShapeId(2), marker.clone(), image));
        let multiply = Effect::Transparency {
            mask: Fill::None,
            merge: tracedraw_core::live::MergeMode::Multiply,
            target: 2,
        };
        let warp = Effect::Perspective {
            corners: [
                Point::new(10.0, 27.0),
                Point::new(44.0, 27.0),
                Point::new(39.0, 54.0),
                Point::new(19.0, 50.0),
            ],
        };
        for (case, effect, alpha_fill, wireframe) in [
            ("ordinary", None, false, false),
            ("wireframe", None, false, true),
            ("alpha fill", None, true, false),
            ("multiply", Some(multiply), false, false),
            ("perspective", Some(warp), false, false),
        ] {
            let (encoded, page) = picture(png.clone(), effect.clone(), alpha_fill);
            let (transient, _) = picture(marker.clone(), effect, alpha_fill);
            let options = RenderOptions {
                width: 64,
                height: 64,
                wireframe,
                view: ViewTransform {
                    zoom: 1.0,
                    origin_x: 0.0,
                    origin_y: 64.0,
                    stretch_y: 1.0,
                },
                ..Default::default()
            };
            let expected = render_page_on_one_thread(&encoded, page, &options).unwrap();
            let missing = render_page_on_one_thread(&transient, page, &options).unwrap();
            assert!(
                missing.data() != expected.data(),
                "the image must be visible in {case}"
            );
            let options = RenderOptions {
                bitmap_override: Some(live.clone()),
                ..options
            };
            let drawn = render_page_on_one_thread(&transient, page, &options).unwrap();
            assert!(drawn.data() == expected.data(), "{case}");
            assert_eq!(
                live.encoded.get().is_some(),
                case == "perspective",
                "{case}"
            );
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn bitmap_override_renders_in_every_progressive_band() {
        let image = pixels();
        let marker: SharedBytes = Vec::new().into();
        let (encoded, page) = picture(image.encode_png().unwrap().into(), None, false);
        let (transient, _) = picture(marker.clone(), None, false);
        let options = RenderOptions {
            width: 512,
            height: 512,
            view: ViewTransform {
                zoom: 8.0,
                origin_x: 0.0,
                origin_y: 512.0,
                stretch_y: 1.0,
            },
            ..Default::default()
        };
        let render = |document: &Document, options: &RenderOptions| {
            crate::render_page_progressive(document, page, options, &false.into(), 256, &|_, _| {})
                .unwrap()
        };
        // Band boundaries can change the rounding of edge pixels. Compare
        // the encoded and live sources through the same rendering path.
        let expected = render(&encoded, &options);
        let missing = render(&transient, &options);
        assert!(expected.data() != missing.data());
        let live = RenderOptions {
            bitmap_override: Some(Arc::new(BitmapOverride::new(ShapeId(2), marker, image))),
            ..options
        };
        let result = render(&transient, &live);
        assert!(expected.data() == result.data());
    }

    #[test]
    fn bitmap_override_shares_reduced_levels_only_for_its_marked_picture() {
        let image = pixels();
        let expected = halve(&halve(&image).unwrap()).unwrap();
        let marker = SharedBytes::from(vec![1]);
        let live = BitmapOverride::new(ShapeId(2), marker.clone(), image);
        assert!(live.matches(ShapeId(2), &marker));
        assert!(!live.matches(ShapeId(3), &marker));
        assert!(!live.matches(ShapeId(2), &SharedBytes::from(vec![1])));
        let reduced = live.level(2).unwrap();
        assert_eq!(reduced.data(), expected.data());
        assert!(Arc::ptr_eq(&reduced, &live.level(2).unwrap()));
        assert!(Arc::ptr_eq(
            &live.level(10).unwrap(),
            &live.level(u32::MAX).unwrap()
        ));
    }
}
