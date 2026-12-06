use crate::app::{App, EditorKind};
use crate::pixel_edit_app::PixelEdit;
use egui::{Color32, ColorImage, Context, TextureHandle};
use image::{Rgba, RgbaImage};
use std::borrow::Cow;
use std::sync::Arc;
use tracedraw_core::{Document, PageId};
use tracedraw_render::{RenderOptions, ViewTransform};

/// The channel shown by the standalone bitmap editor's canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) enum BitmapChannel {
    /// The normal full-colour composite.
    #[default]
    Rgb,
    Red,
    Green,
    Blue,
    Alpha,
}

impl BitmapChannel {
    const ALL: [Self; 5] = [Self::Rgb, Self::Red, Self::Green, Self::Blue, Self::Alpha];

    /// Convert premultiplied display pixels after compositing the layers.
    pub(crate) fn apply(self, pixels: &mut [Color32]) {
        if self == Self::Rgb {
            return;
        }
        for pixel in pixels {
            let [r, g, b, a] = pixel.to_array();
            *pixel = match self {
                Self::Rgb => *pixel,
                Self::Red => Color32::from_rgba_premultiplied(r, r, r, a),
                Self::Green => Color32::from_rgba_premultiplied(g, g, g, a),
                Self::Blue => Color32::from_rgba_premultiplied(b, b, b, a),
                // The page supplies black at zero coverage. Leave the
                // empty pasteboard around it visible.
                Self::Alpha if a == 0 => Color32::TRANSPARENT,
                Self::Alpha => Color32::from_gray(a),
            };
        }
    }
}

const STATE_KEY: &str = "bitmap_channel";
const THUMBNAIL_KEY: &str = "bitmap_channel_thumbnails";

#[derive(Clone, Copy, PartialEq, Eq)]
struct ThumbnailKey {
    instance: u64,
    page: PageId,
    revision: u64,
    live_revision: Option<(u64, (u64, u64, bool))>,
    px: u32,
}

#[derive(Clone)]
struct CachedThumbnails {
    key: ThumbnailKey,
    thumbnails: Option<Arc<ChannelThumbnails>>,
}

/// Five views of the same page composite, holding their textures while the
/// channels panel draws its rows.
pub(crate) struct ChannelThumbnails([TextureHandle; BitmapChannel::ALL.len()]);

impl ChannelThumbnails {
    pub(crate) fn image(&self, channel: BitmapChannel) -> (egui::TextureId, egui::Vec2) {
        let index = match channel {
            BitmapChannel::Rgb => 0,
            BitmapChannel::Red => 1,
            BitmapChannel::Green => 2,
            BitmapChannel::Blue => 3,
            BitmapChannel::Alpha => 4,
        };
        let texture = &self.0[index];
        (texture.id(), texture.size_vec2())
    }
}

fn thumbnail_options(doc: &Document, page: PageId, px: u32) -> Option<RenderOptions> {
    let size = doc.page(page).ok()?.size;
    if ![size.width, size.height]
        .into_iter()
        .all(|side| side.is_finite() && side > 0.0)
    {
        return None;
    }
    let zoom = f64::from(px) / size.width.max(size.height);
    if !zoom.is_finite() {
        return None;
    }
    let (width, height, view) = ViewTransform::whole_page(size.width, size.height, zoom);
    Some(RenderOptions {
        width,
        height,
        view,
        draft: true,
        ..RenderOptions::default()
    })
}

/// Box downsampling in premultiplied alpha. Each source pixel contributes to
/// one box, and straight colour is recovered only for the small output.
fn downsample(source: &RgbaImage, width: u32, height: u32) -> Option<RgbaImage> {
    let (source_width, source_height) = source.dimensions();
    let source = source.as_raw().as_chunks::<4>().0;
    let span = |at: usize, source: u32, target: u32| {
        let edge = |n: usize| (n as u64 * u64::from(source) / u64::from(target)) as usize;
        edge(at)..edge(at + 1)
    };
    let mut small = RgbaImage::new(width, height);
    for (y, row) in small.rows_mut().enumerate() {
        let ys = span(y, source_height, height);
        for (x, pixel) in row.enumerate() {
            let xs = span(x, source_width, width);
            let mut alpha = 0_u64;
            let mut colour = [0_u64; 3];
            for sy in ys.clone() {
                let offset = sy * source_width as usize;
                let row = source.get((offset + xs.start)..(offset + xs.end))?;
                for &[r, g, b, a] in row {
                    let a = u64::from(a);
                    if a != 0 {
                        alpha += a;
                        colour[0] += u64::from(r) * a;
                        colour[1] += u64::from(g) * a;
                        colour[2] += u64::from(b) * a;
                    }
                }
            }
            if alpha != 0 {
                let [r, g, b] = colour.map(|sum| ((sum + alpha / 2) / alpha) as u8);
                let area = xs.len() as u64 * ys.len() as u64;
                *pixel = Rgba([r, g, b, ((alpha + area / 2) / area) as u8]);
            }
        }
    }
    Some(small)
}

/// For large layer stacks, composite up to four samples per axis of each
/// thumbnail pixel. A single layer already exposes its pixels by reference.
fn thumbnail_pixels(edit: &PixelEdit, size: (u32, u32), limit: u32) -> Option<Cow<'_, RgbaImage>> {
    let source = edit.pi.img.dimensions();
    let sample_axis = |target: u32, source: u32| target.saturating_mul(4).min(limit).min(source);
    let samples = (sample_axis(size.0, source.0), sample_axis(size.1, source.1));
    let sampled = if edit.pi.is_layered() && samples != source {
        edit.pi
            .sampled_composite(samples.0, samples.1, edit.preview.as_ref())
    } else {
        None
    };
    let pixels = match sampled {
        Some(sampled) => Cow::Owned(sampled),
        None => edit.live_bitmap_pixels()?,
    };
    if pixels.dimensions() == size {
        Some(pixels)
    } else {
        downsample(&pixels, size.0, size.1).map(Cow::Owned)
    }
}

fn thumbnail_document(
    doc: &Document,
    edit: &PixelEdit,
    options: &RenderOptions,
) -> Option<Document> {
    let (width, height) = edit.pi.img.dimensions();
    if width == 0 || height == 0 {
        return None;
    }
    // A rotated picture needs enough samples along both of its axes. Limit
    // the proxy size for pictures extending far beyond the thumbnail page.
    let [xx, xy, yx, yy, _, _] = (options.view.affine() * edit.img_to_page).as_coeffs();
    let limit = options.width.max(options.height) * 4;
    let reduced = |size: u32, scale: f64| {
        let pixels = f64::from(size) * scale;
        pixels
            .is_finite()
            .then(|| (pixels.ceil() as u32).clamp(1, size.min(limit)))
    };
    let small = (
        reduced(width, xx.hypot(xy))?,
        reduced(height, yx.hypot(yy))?,
    );
    let pixels = thumbnail_pixels(edit, small, limit)?;
    edit.document_with_live_bitmap(doc, &pixels)
}

fn thumbnail_images(
    doc: &Document,
    page: PageId,
    options: &RenderOptions,
) -> Option<[ColorImage; BitmapChannel::ALL.len()]> {
    let pixmap = tracedraw_render::render_page_on_one_thread(doc, page, options)?;
    let composite = ColorImage::from_rgba_premultiplied(
        [pixmap.width() as usize, pixmap.height() as usize],
        pixmap.data(),
    );
    Some(BitmapChannel::ALL.map(|channel| {
        let mut image = composite.clone();
        channel.apply(&mut image.pixels);
        if channel == BitmapChannel::Alpha {
            // Unlike the canvas, the thumbnail is entirely within the page.
            // Its zero-coverage areas should be black as well.
            for pixel in &mut image.pixels {
                if *pixel == Color32::TRANSPARENT {
                    *pixel = Color32::BLACK;
                }
            }
        }
        image
    }))
}

fn state_id(app: &App) -> egui::Id {
    egui::Id::new((STATE_KEY, app.engine.instance(), app.page))
}

impl App {
    /// The selected display channel for the standalone bitmap editor.
    ///
    /// The state is UI-only and keyed by document instance and page, so it
    /// cannot leak between document tabs or pages.
    pub(crate) fn bitmap_channel(&self, ctx: &Context) -> BitmapChannel {
        if self.editor != EditorKind::Bitmap {
            return BitmapChannel::Rgb;
        }
        ctx.data(|data| data.get_temp::<BitmapChannel>(state_id(self)))
            .unwrap_or_default()
    }

    /// Changes the standalone bitmap editor's display channel without
    /// modifying pixels, selections, or the document revision.
    pub(crate) fn set_bitmap_channel(&self, ctx: &Context, channel: BitmapChannel) {
        if self.editor != EditorKind::Bitmap {
            return;
        }
        ctx.data_mut(|data| data.insert_temp(state_id(self), channel));
        ctx.request_repaint();
    }

    /// A single cached composite supplies all the channel thumbnails on the
    /// current page. Keep it while dragging so live pixel edits are only
    /// composited once the pointer is released.
    pub(crate) fn bitmap_channel_thumbnails(
        &self,
        ctx: &Context,
        side: f32,
    ) -> Option<Arc<ChannelThumbnails>> {
        if self.editor != EditorKind::Bitmap {
            return None;
        }
        let id = egui::Id::new(THUMBNAIL_KEY);
        let cached = ctx.data(|data| data.get_temp::<CachedThumbnails>(id));
        let instance = self.engine.instance();
        let page = self.page;
        let px = (side * ctx.pixels_per_point()).round().clamp(8.0, 128.0) as u32;
        if ctx.input(|input| input.pointer.any_down()) {
            return cached
                .filter(|cached| cached.key.instance == instance && cached.key.page == page)
                .and_then(|cached| cached.thumbnails);
        }
        let key = ThumbnailKey {
            instance,
            page,
            revision: self.engine.revision(),
            live_revision: self
                .pixel_edit
                .as_ref()
                .and_then(|edit| edit.bitmap_thumbnail_revision()),
            px,
        };
        if let Some(cached) = cached.filter(|cached| cached.key == key) {
            return cached.thumbnails;
        }
        let options = thumbnail_options(self.doc(), page, px)?;
        let live = self
            .pixel_edit
            .as_ref()
            .filter(|_| key.live_revision.is_some())
            .and_then(|edit| thumbnail_document(self.doc(), edit, &options));
        let doc = live.as_ref().unwrap_or_else(|| self.doc());
        let thumbnails = thumbnail_images(doc, page, &options).map(|images| {
            Arc::new(ChannelThumbnails(images.map(|image| {
                ctx.load_texture(THUMBNAIL_KEY, image, egui::TextureOptions::LINEAR)
            })))
        });
        ctx.data_mut(|data| {
            data.insert_temp(
                id,
                CachedThumbnails {
                    key,
                    thumbnails: thumbnails.clone(),
                },
            );
        });
        thumbnails
    }
}

#[cfg(test)]
mod tests {
    use super::{
        downsample, thumbnail_document, thumbnail_images, thumbnail_options, thumbnail_pixels, App,
        BitmapChannel,
    };
    use egui::Color32;
    use image::{Rgba, RgbaImage};
    use tracedraw_core::{
        geometry::{Affine, Size},
        Color, Command, Document, Fill, Rect, Shape, ShapeId, ShapeKind,
    };

    fn bitmap_app(image: RgbaImage) -> (App, ShapeId) {
        let mut app = App::headless();
        app.open_bitmap_editor();
        assert!(app.insert_bitmap_picture(image, Some(app.page_rect().center())));
        let id = *app.selection.first().expect("inserted picture");
        (app, id)
    }

    #[test]
    fn channel_previews_keep_colour_alpha_and_make_alpha_opaque() {
        let source = [
            Color32::from_rgba_premultiplied(100, 20, 45, 128),
            Color32::TRANSPARENT,
        ];
        let expected = [
            (BitmapChannel::Red, [100, 100, 100, 128]),
            (BitmapChannel::Green, [20, 20, 20, 128]),
            (BitmapChannel::Blue, [45, 45, 45, 128]),
            (BitmapChannel::Alpha, [128, 128, 128, 255]),
        ];
        for (channel, pixel) in expected {
            let mut preview = source;
            channel.apply(&mut preview);
            assert_eq!(preview[0].to_array(), pixel);
            assert_eq!(preview[1], Color32::TRANSPARENT);
        }
    }

    #[test]
    fn rgb_preview_is_lossless() {
        let source = [Color32::from_rgba_premultiplied(100, 20, 45, 128)];
        let mut preview = source;
        BitmapChannel::Rgb.apply(&mut preview);
        assert_eq!(preview, source);
    }

    #[test]
    fn channel_thumbnails_use_the_page_composite() {
        let mut doc = Document::new("Channels", Size::new(20.0, 10.0));
        let page = doc.pages[0].id;
        let mut shape = Shape::new(
            doc.ids_mut().shape(),
            ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            },
        );
        shape.fill = Fill::Solid(Color::rgb8(200, 40, 90));
        shape.stroke = None;
        shape.opacity = 0.5;
        doc.pages[0].layers[0].shapes.push(shape);
        let options = thumbnail_options(&doc, page, 40).expect("thumbnail size");
        let images = thumbnail_images(&doc, page, &options).expect("page thumbnails");
        let expected = [
            [100, 20, 45, 128],
            [100, 100, 100, 128],
            [20, 20, 20, 128],
            [45, 45, 45, 128],
            [128, 128, 128, 255],
        ];
        for ((channel, image), pixel) in BitmapChannel::ALL.into_iter().zip(images).zip(expected) {
            assert_eq!(image.size, [40, 20]);
            assert_eq!(image[(10, 10)].to_array(), pixel);
            let blank = if channel == BitmapChannel::Alpha {
                Color32::BLACK
            } else {
                Color32::TRANSPARENT
            };
            assert_eq!(image[(30, 10)], blank);
        }
    }

    #[test]
    fn thumbnails_refresh_for_page_switches_and_document_edits() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let ctx = egui::Context::default();
        let page_thumb = |app: &App| {
            app.bitmap_channel_thumbnails(&ctx, 34.0)
                .expect("page thumbnails")
                .image(BitmapChannel::Rgb)
                .0
        };
        let first_page = app.page;
        let original = page_thumb(&app);
        assert_eq!(page_thumb(&app), original);
        app.run(Command::SetPageBackground {
            page: first_page,
            background: Some(Fill::Solid(Color::BLACK)),
        });
        let edited = page_thumb(&app);
        assert_ne!(edited, original);
        app.add_page();
        let second_page = page_thumb(&app);
        assert_ne!(second_page, edited);
        let revision = app.engine.revision();
        app.goto_page(0);
        assert_eq!(app.page, first_page);
        assert_eq!(app.engine.revision(), revision);
        assert_ne!(page_thumb(&app), second_page);
    }

    #[test]
    fn thumbnail_downsampling_keeps_transparent_edges_free_of_hidden_colour() {
        let source = RgbaImage::from_fn(4, 1, |x, _| {
            Rgba(if x == 0 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 0]
            })
        });
        let small = downsample(&source, 2, 1).expect("small image");
        assert_eq!(small.get_pixel(0, 0).0, [255, 0, 0, 128]);
        assert_eq!(small.get_pixel(1, 0).0, [0, 0, 0, 0]);
    }

    #[test]
    fn layered_thumbnail_averages_live_colour_mask_and_opacity_together() {
        let (mut app, id) = bitmap_app(RgbaImage::from_pixel(256, 128, Rgba([30, 90, 120, 128])));
        assert!(app.open_bitmap_pixel_target(id));
        let edit = app.pixel_edit.as_mut().expect("open picture");
        edit.pi.add_layer("ink");
        edit.pi.layers[1].merge = crate::pixel_edit::MergeMode::Multiply;
        edit.pi.layers[1].clip = true;
        edit.pi.layers[1].opacity = 0.75;
        edit.pi.layers[1].mask = Some(image::GrayImage::from_fn(256, 128, |_, y| {
            image::Luma([if y % 32 < 16 { 255 } else { 40 }])
        }));
        edit.preview = Some(RgbaImage::from_fn(256, 128, |x, _| {
            Rgba(if x % 32 < 16 {
                [180, 50, 80, 200]
            } else {
                [0, 255, 0, 0]
            })
        }));
        let expected = downsample(&edit.live_bitmap_pixels().expect("full composite"), 8, 4)
            .expect("box average");
        let thumbnail = thumbnail_pixels(edit, (8, 4), 32).expect("sampled thumbnail");
        assert_eq!(*thumbnail, expected);
        assert_ne!(thumbnail.get_pixel(0, 0).0, [30, 90, 120, 128]);
    }

    #[test]
    fn thumbnails_average_the_full_image_when_layer_effects_need_neighbours() {
        let (mut app, id) = bitmap_app(RgbaImage::from_fn(256, 128, |x, _| {
            Rgba(if x % 32 == 1 {
                [240, 40, 10, 255]
            } else {
                [0; 4]
            })
        }));
        assert!(app.open_bitmap_pixel_target(id));
        let edit = app.pixel_edit.as_mut().expect("open picture");
        edit.pi
            .add_adjustment_layer("blur", crate::fx::new_effect("gaussian_blur"));
        let expected = downsample(&edit.live_bitmap_pixels().expect("full effect"), 8, 4)
            .expect("box average");
        let thumbnail = thumbnail_pixels(edit, (8, 4), 32).expect("effect thumbnail");
        assert_eq!(*thumbnail, expected);
        assert!(thumbnail.pixels().any(|pixel| pixel[3] > 0));
    }

    #[test]
    fn live_thumbnail_uses_a_small_png_and_preserves_the_expanded_picture_position() {
        let colour = Rgba([36, 72, 108, 255]);
        let (mut app, id) = bitmap_app(RgbaImage::from_pixel(384, 192, colour));
        let center = app.page_rect().center();
        let transform = Affine::rotate_about(0.3, center);
        app.run(Command::TransformShapes {
            shapes: vec![id],
            transform,
        });
        assert!(app.open_bitmap_pixel_target(id));
        let edit = app.pixel_edit.as_mut().expect("open picture");
        assert!(edit.apply(true, |pixels| pixels.expand_canvas(32, 16, 0, 0, 0)));
        let edit = app.pixel_edit.as_ref().expect("open picture");
        let options = thumbnail_options(app.doc(), app.page, 64).expect("thumbnail size");
        let full = edit
            .document_with_live_bitmap(app.doc(), &edit.live_bitmap_pixels().expect("live pixels"))
            .expect("full preview");
        let small = thumbnail_document(app.doc(), edit, &options).expect("small preview");
        let full = full.find_shape(id).expect("full preview bitmap");
        let shape = small.find_shape(id).expect("small preview bitmap");
        let ShapeKind::Bitmap {
            rect,
            width_px,
            height_px,
            png,
            ..
        } = &shape.kind
        else {
            panic!("small preview bitmap");
        };
        let ShapeKind::Bitmap {
            rect: full_rect, ..
        } = &full.kind
        else {
            panic!("full preview bitmap");
        };
        assert_eq!(rect, full_rect);
        assert_eq!(shape.transform, full.transform);
        assert_eq!(shape.transform, transform);
        assert!(*width_px <= 64 && *height_px <= 64);
        assert_eq!(
            crate::bitmap_fx::decode(png)
                .expect("small PNG")
                .dimensions(),
            (*width_px, *height_px)
        );
        let images = thumbnail_images(&small, app.page, &options).expect("thumbnails");
        let center = options.view.affine() * center;
        let point = (center.x as usize, center.y as usize);
        assert_eq!(images[0][point].to_array(), colour.0);
        assert_eq!(images[1][point].to_array(), [36, 36, 36, 255]);
    }

    #[test]
    fn thumbnails_refresh_for_uncommitted_pixels_and_preview_visibility() {
        let (mut app, id) = bitmap_app(RgbaImage::from_pixel(32, 32, Rgba([200, 30, 0, 255])));
        assert!(app.open_bitmap_pixel_target(id));
        let ctx = egui::Context::default();
        let thumb = |app: &App| {
            app.bitmap_channel_thumbnails(&ctx, 34.0)
                .expect("page thumbnails")
                .image(BitmapChannel::Rgb)
                .0
        };
        let original = thumb(&app);
        let revision = app.engine.revision();
        assert!(app
            .pixel_edit
            .as_mut()
            .expect("open picture")
            .apply(false, |pixels| {
                pixels.img.put_pixel(0, 0, Rgba([0, 0, 200, 255]));
                Some([0, 0, 1, 1])
            }));
        let painted = thumb(&app);
        assert_ne!(painted, original);
        assert_eq!(thumb(&app), painted);
        let edit = app.pixel_edit.as_mut().expect("open picture");
        edit.preview = Some(RgbaImage::from_pixel(32, 32, Rgba([0, 200, 20, 255])));
        let preview = thumb(&app);
        assert_ne!(preview, painted);
        app.pixel_edit.as_mut().expect("open picture").preview = None;
        assert_ne!(thumb(&app), preview);
        assert_eq!(app.engine.revision(), revision);
    }

    #[test]
    #[ignore = "manual performance measurement"]
    fn frame_times_of_compositing_a_layered_4k_channel_thumbnail() {
        let (mut app, id) = bitmap_app(RgbaImage::from_pixel(3840, 2160, Rgba([30, 90, 120, 255])));
        assert!(app.open_bitmap_pixel_target(id));
        let edit = app.pixel_edit.as_mut().expect("open picture");
        edit.pi.insert_layer(
            "ink",
            RgbaImage::from_fn(3840, 2160, |x, y| {
                Rgba([(x / 16) as u8, (y / 12) as u8, 160, 180])
            }),
        );
        edit.pi.layers[1].merge = crate::pixel_edit::MergeMode::Multiply;
        let mut full = Vec::new();
        let mut sampled = Vec::new();
        for _ in 0..7 {
            let start = web_time::Instant::now();
            let original = downsample(&edit.live_bitmap_pixels().expect("full composite"), 34, 19)
                .expect("full box average");
            std::hint::black_box(original);
            full.push(start.elapsed().as_secs_f64() * 1000.0);
            let start = web_time::Instant::now();
            std::hint::black_box(thumbnail_pixels(edit, (34, 19), 136).expect("sampled thumbnail"));
            sampled.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        full.sort_by(f64::total_cmp);
        sampled.sort_by(f64::total_cmp);
        eprintln!("4K two-layer channel thumbnail: full composite {:.3} ms, sampled composite {:.3} ms (median)", full[3], sampled[3]);
    }

    #[test]
    #[ignore = "manual performance measurement"]
    fn frame_times_of_refreshing_4k_channel_thumbnails() {
        for (label, source) in [
            (
                "opaque noise",
                RgbaImage::from_fn(3840, 2160, |x, y| {
                    let mut n = (y * 3840 + x).wrapping_mul(0x9e3779b9);
                    n ^= n >> 16;
                    n = n.wrapping_mul(0x85ebca6b);
                    let [r, g, b, _] = n.to_le_bytes();
                    Rgba([r, g, b, 255])
                }),
            ),
            (
                "sparse paint",
                RgbaImage::from_fn(3840, 2160, |x, y| {
                    Rgba(if (1000..1100).contains(&x) && (600..700).contains(&y) {
                        [230, 60, 20, 255]
                    } else {
                        [0, 0, 0, 0]
                    })
                }),
            ),
        ] {
            let (mut app, id) = bitmap_app(source);
            assert!(app.open_bitmap_pixel_target(id));
            let ctx = egui::Context::default();
            let options = thumbnail_options(app.doc(), app.page, 34).expect("thumbnail size");
            let mut before = Vec::new();
            let mut after = Vec::new();
            for n in 0..7_u8 {
                let edit = app.pixel_edit.as_mut().expect("open picture");
                edit.pi.img.put_pixel(0, 0, Rgba([n, 100, 100, 255]));
                edit.changed = true;
                edit.rev.set(u64::from(n));
                let edit = app.pixel_edit.as_ref().expect("open picture");
                let start = web_time::Instant::now();
                let doc = edit
                    .document_with_live_bitmap(
                        app.doc(),
                        &edit.live_bitmap_pixels().expect("live pixels"),
                    )
                    .expect("original full preview");
                let thumbnails = thumbnail_images(&doc, app.page, &options).expect("thumbnails");
                let _textures = thumbnails
                    .map(|image| ctx.load_texture("baseline", image, egui::TextureOptions::LINEAR));
                before.push(start.elapsed().as_secs_f64() * 1000.0);
                let start = web_time::Instant::now();
                let _thumbnails = app
                    .bitmap_channel_thumbnails(&ctx, 34.0)
                    .expect("thumbnails");
                after.push(start.elapsed().as_secs_f64() * 1000.0);
            }
            before.sort_by(f64::total_cmp);
            after.sort_by(f64::total_cmp);
            eprintln!(
                "{label}: 4K channel thumbnail refresh {:.2} ms before, {:.2} ms after (median)",
                before[3], after[3]
            );
        }
    }
}
