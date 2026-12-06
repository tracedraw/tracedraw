//! The standalone bitmap canvas transforms a picture over cached page layers.

use crate::app::{App, EditorKind};
use crate::bitmap_layer_links;
use crate::pixel_channel_view::BitmapChannel;
use crate::pixel_edit_app::BitmapRenderStack;
use egui::{Color32, ColorImage, Context, Mesh, Painter, Pos2, TextureHandle, TextureOptions};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use tracedraw_core::{Affine, PageId, Point, Rect, Shape, ShapeId, ShapeKind, SharedBytes};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    engine: u64,
    revision: u64,
    page: PageId,
    shape: ShapeId,
}

impl Key {
    fn selected(app: &App) -> Option<Self> {
        let [shape] = app.selection.as_slice() else {
            return None;
        };
        if bitmap_layer_links::transform_ids(app, &app.selection).len() != 1 {
            return None;
        }
        Some(Self {
            engine: app.engine.instance(),
            revision: app.engine.revision(),
            page: app.page,
            shape: *shape,
        })
    }
}

#[derive(Default)]
pub(crate) struct PreviewCache {
    entry: Option<(Key, Option<Rc<PicturePreview>>)>,
    page: Option<CachedPage>,
    background: Option<BackgroundSample>,
    #[cfg(test)]
    force_page: Option<Key>,
    committed: Option<(Key, Rc<PicturePreview>, Affine)>,
}

struct BackgroundSample {
    png: SharedBytes,
    color: Option<Color32>,
}

pub(crate) struct PicturePreview {
    pub stack: BitmapRenderStack,
    image: PictureQuad,
    original_transform: Affine,
}

struct PictureQuad {
    corners: [Point; 4],
    tint: Color32,
    texture: TextureHandle,
}

/// The source and on-screen resolution of one plain bitmap. Identical pixels
/// can share a texture across moves, visibility changes and undo steps.
struct PictureSource<'a> {
    png: &'a SharedBytes,
    size: [u32; 2],
    original_side: u32,
    solid: Option<Color32>,
    corners: [Point; 4],
    tint: Color32,
}

impl<'a> PictureSource<'a> {
    fn new(shape: &'a Shape, device_zoom: f64, limit: u32) -> Option<Self> {
        let ShapeKind::Bitmap {
            rect,
            width_px,
            height_px,
            png,
            fx: None,
        } = &shape.kind
        else {
            return None;
        };
        if shape.bitmap_alpha_fill
            || shape.stroke.is_some()
            || !shape.extra_strokes.is_empty()
            || !shape.extra_fills.is_empty()
            || shape.fill_looks.is_some()
            || shape.picture_inks.is_some()
            || shape.raster_fx.is_some()
            || shape.wrap_text
            || !rect.is_finite()
            || rect.area() <= 0.0
            || crate::pixel_edit_app::requires_full_bitmap_composite(shape)
        {
            return None;
        }
        let corners = [
            Point::new(rect.x0, rect.y1),
            Point::new(rect.x1, rect.y1),
            Point::new(rect.x1, rect.y0),
            Point::new(rect.x0, rect.y0),
        ]
        .map(|p| shape.transform * p);
        if !corners.iter().all(|point| point.is_finite()) {
            return None;
        }
        let drawn_side = (corners[1] - corners[0])
            .hypot()
            .max((corners[3] - corners[0]).hypot())
            * device_zoom;
        if !drawn_side.is_finite() || limit == 0 || *width_px == 0 || *height_px == 0 {
            return None;
        }
        let cap = (drawn_side.ceil().clamp(256.0, 2048.0) as u32)
            .next_power_of_two()
            .min(limit);
        let mut size = [*width_px, *height_px];
        while size[0].max(size[1]) > cap {
            size = size.map(|side| side.div_ceil(2));
        }
        let fill = crate::bitmap_layer_appearance::outer_fill(shape);
        let tint = Color32::from_white_alpha(
            ((fill * shape.opacity).clamp(0.0, 1.0) * 255.0).round() as u8,
        );
        Some(Self {
            png,
            size,
            original_side: (*width_px).max(*height_px),
            solid: None,
            corners,
            tint,
        })
    }

    fn bounds(&self) -> Rect {
        let [a, b, c, d] = self.corners;
        Rect::from_points(a, c).union(Rect::from_points(b, d))
    }

    /// Upright pictures at native document resolution can use their own texels.
    /// A uniform opaque background gives the same colour at any sampling scale.
    fn use_document_pixels(
        &mut self,
        grid: Affine,
        background: bool,
        cached: &mut Option<BackgroundSample>,
    ) -> Option<()> {
        let [a, b, _, d] = self.corners.map(|p| grid * p);
        if a.y != b.y || a.x != d.x || b.x <= a.x || d.y <= a.y {
            return None;
        }
        let w = f64::from(self.size[0]);
        let h = f64::from(self.size[1]);
        if self.original_side == self.size[0].max(self.size[1])
            && (b.x - a.x - w).abs() < 1e-6
            && (d.y - a.y - h).abs() < 1e-6
            && b.x.round() - a.x.round() == w
            && d.y.round() - a.y.round() == h
        {
            return Some(());
        }
        if !background {
            return None;
        }
        self.solid = Some(self.background_color(cached)?);
        self.size = [1, 1];
        Some(())
    }

    fn background_color(&self, cached: &mut Option<BackgroundSample>) -> Option<Color32> {
        if let Some(sample) = cached
            .as_ref()
            .filter(|s| SharedBytes::ptr_eq(&s.png, self.png))
        {
            return sample.color;
        }
        // Inspect every original texel: an edited background may differ in
        // a single pixel, which can disappear in a reduced preview.
        let color = tracedraw_render::bitmap_preview_pixels(
            self.png,
            self.original_side,
            self.original_side,
        )
        .and_then(|picture| {
            let (pixels, _) = picture.data().as_chunks::<4>();
            let first = pixels.first()?;
            (first[3] == 255 && pixels.iter().all(|p| p == first))
                .then(|| Color32::from_rgb(first[0], first[1], first[2]))
        });
        *cached = Some(BackgroundSample {
            png: self.png.clone(),
            color,
        });
        color
    }

    fn upload(&self, ctx: &Context, sampling: TextureOptions) -> Option<TextureHandle> {
        let image = if let Some(color) = self.solid {
            ColorImage::filled([1, 1], color)
        } else {
            let pixels = tracedraw_render::bitmap_preview_pixels(
                self.png,
                self.original_side,
                self.size[0].max(self.size[1]),
            )?;
            if [pixels.width(), pixels.height()] != self.size {
                return None;
            }
            ColorImage::from_rgba_premultiplied(self.size.map(|s| s as usize), pixels.data())
        };
        Some(ctx.load_texture("bitmap_object_preview", image, sampling))
    }

    fn quad(&self, texture: TextureHandle) -> PictureQuad {
        PictureQuad {
            corners: self.corners,
            tint: self.tint,
            texture,
        }
    }
}

impl PictureQuad {
    fn paint(&self, app: &App, painter: &Painter, affine: Affine, document_pixels: Option<Affine>) {
        let mut mesh = Mesh::with_texture(self.texture.id());
        let uv = [
            Pos2::ZERO,
            Pos2::new(1.0, 0.0),
            Pos2::new(1.0, 1.0),
            Pos2::new(0.0, 1.0),
        ];
        let mut corners = self.corners.map(|p| affine * p);
        if let Some(grid) = document_pixels {
            // Round after applying the drag, at the same pixel edges as the
            // next page render, including pictures starting between pixels.
            let to_page = grid.inverse();
            corners = corners.map(|p| to_page * (grid * p).round());
        }
        for (at, uv) in corners.into_iter().zip(uv) {
            mesh.vertices.push(egui::epaint::Vertex {
                pos: app.view.to_screen(at),
                uv,
                color: self.tint,
            });
        }
        mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
        painter.add(egui::Shape::mesh(mesh));
    }
}

#[derive(Clone, Copy, PartialEq)]
struct PageKey {
    engine: u64,
    revision: u64,
    page: PageId,
    device_zoom: f32,
    document_pixels: Option<Affine>,
    texture_limit: u32,
}

struct CachedPage {
    key: PageKey,
    coverage: Rect,
    selection: Vec<ShapeId>,
    layers: Option<Rc<PictureLayers>>,
}

impl CachedPage {
    fn covers(&self, key: PageKey, visible: Rect, selection: &[ShapeId]) -> bool {
        self.key == key
            && self.coverage.contains_rect(visible)
            && match &self.layers {
                // Selecting a picture already on screen costs nothing. Include any
                // selected offscreen pictures too: a group can drag them into view.
                Some(layers) => !selection.iter().any(|id| layers.skipped.contains(id)),
                None => self.selection == selection,
            }
    }
}

/// Pictures in drawing order, ready before the Move tool needs a specific
/// layer. The pixel allocation and resolution identify reusable textures.
#[derive(Default)]
pub(crate) struct PictureLayers {
    objects: Vec<(ShapeId, PictureQuad)>,
    skipped: HashSet<ShapeId>,
    document_pixels: Option<Affine>,
    sampling: TextureOptions,
    textures: HashMap<(usize, [u32; 2]), (SharedBytes, TextureHandle)>,
}

impl PictureLayers {
    fn new(
        app: &App,
        ctx: &Context,
        key: PageKey,
        coverage: Rect,
        selection: &[ShapeId],
        previous: Option<&Self>,
        background: &mut Option<BackgroundSample>,
    ) -> Option<Self> {
        // For larger stacks keep using the renderer's bounded page surfaces.
        const MAX_BYTES: usize = 32 * 1024 * 1024;
        let page = app.doc().page(key.page).ok()?;
        if page.background.is_some() {
            return None;
        }
        let mut sources = Vec::new();
        let mut bytes = 0usize;
        let mut seen = HashSet::new();
        let sampling = if key.document_pixels.is_some() {
            TextureOptions::NEAREST
        } else {
            TextureOptions::LINEAR
        };
        let previous = previous.filter(|layers| layers.sampling == sampling);
        let mut layers = Self {
            document_pixels: key.document_pixels,
            sampling,
            ..Self::default()
        };
        for layer in app
            .doc()
            .layers_for_page(key.page)
            .ok()?
            .into_iter()
            .filter(|l| l.visible)
        {
            for shape in layer.shapes.iter().filter(|s| s.visible) {
                if crate::ui::bitmap_layer_folders::is_folder(shape) {
                    continue;
                }
                let mut source =
                    PictureSource::new(shape, f64::from(key.device_zoom), key.texture_limit)?;
                if !coverage.overlaps(source.bounds()) && !selection.contains(&shape.id) {
                    layers.skipped.insert(shape.id);
                    continue;
                }
                if let Some(grid) = key.document_pixels {
                    source.use_document_pixels(
                        grid,
                        crate::bitmap_layer_locks::is_background(shape),
                        background,
                    )?;
                }
                let texture_key = (source.png.addr(), source.size);
                if seen.insert(texture_key) {
                    bytes += source.size[0] as usize * source.size[1] as usize * 4;
                    if bytes > MAX_BYTES {
                        return None;
                    }
                }
                sources.push((shape.id, source, texture_key));
            }
        }
        // An empty viewport is a valid transparent stack. Panning into new
        // content or selecting a skipped picture will refresh it.
        for (id, source, texture_key) in sources {
            let entry = match layers.textures.entry(texture_key) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    let texture = match previous.and_then(|p| p.textures.get(&texture_key)) {
                        Some((_, texture)) => texture.clone(),
                        None => source.upload(ctx, sampling)?,
                    };
                    entry.insert((source.png.clone(), texture))
                }
            };
            layers.objects.push((id, source.quad(entry.1.clone())));
        }
        Some(layers)
    }

    pub(crate) fn paint(&self, app: &App, painter: &Painter, movement: Option<Affine>) {
        let moving = movement.map(|affine| {
            (
                affine,
                bitmap_layer_links::transform_ids(app, &app.selection),
            )
        });
        for (id, image) in &self.objects {
            let affine = moving
                .as_ref()
                .filter(|(_, ids)| ids.contains(id))
                .map(|(affine, _)| *affine)
                .unwrap_or(Affine::IDENTITY);
            // A held transform handle can move a fraction of a document pixel.
            // Keep the other pictures snapped to their document-pixel edges.
            let grid = self
                .document_pixels
                .filter(|_| app.bitmap_object_transform.is_none() || affine == Affine::IDENTITY);
            image.paint(app, painter, affine, grid);
        }
    }
}

impl PicturePreview {
    fn new(app: &App, ctx: &Context, id: ShapeId) -> Option<Self> {
        let (layer, _) = app.doc().locate(id).ok()?;
        let shape = app.doc().find_shape(id)?;
        if !shape.visible || !app.doc().layer(layer).ok()?.visible {
            return None;
        }
        let stack = BitmapRenderStack::for_picture(app, id)?;
        if stack.needs_full_composite {
            return None;
        }
        let device_zoom = f64::from(app.view.zoom * ctx.pixels_per_point());
        let limit = ctx.input(|i| i.max_texture_side) as u32;
        let source = PictureSource::new(shape, device_zoom, limit)?;
        let texture = source.upload(ctx, TextureOptions::LINEAR)?;
        Some(Self {
            stack,
            image: source.quad(texture),
            original_transform: shape.transform,
        })
    }

    pub(crate) fn paint(&self, app: &App, painter: &Painter, affine: Affine) {
        self.image.paint(app, painter, affine, None);
    }
}

impl App {
    fn uses_bitmap_picture_preview(&self, channel: BitmapChannel) -> bool {
        self.bitmap_object_mode()
            && channel == BitmapChannel::Rgb
            && !self.wireframe
            && !self.proof_colors
            && self.view_plate.is_none()
            && self.render_focus().is_none()
            && !self.multipage
            && self.doc().facing().is_none()
    }

    pub(crate) fn bitmap_move_layers(
        &self,
        ctx: &Context,
        channel: BitmapChannel,
        viewport: egui::Rect,
    ) -> Option<Rc<PictureLayers>> {
        if !self.uses_bitmap_picture_preview(channel) {
            return None;
        }
        let ppp = ctx.pixels_per_point();
        let key = PageKey {
            engine: self.engine.instance(),
            revision: self.engine.revision(),
            page: self.page,
            device_zoom: self.view.zoom * ppp,
            document_pixels: crate::raster::bitmap_pixel_transform(
                &self.view,
                viewport,
                self.document_dpi(),
                ppp,
                self.page_size().height,
            ),
            texture_limit: ctx.input(|i| i.max_texture_side) as u32,
        };
        let visible = self.view.visible_page_rect(viewport);
        let mut cache = self.bitmap_object_preview.borrow_mut();
        let selection = bitmap_layer_links::transform_ids(self, &self.selection);
        #[cfg(test)]
        if cache.force_page.is_some() && cache.force_page == Key::selected(self) {
            return None;
        }
        if let Some(page) = &cache.page {
            if page.covers(key, visible, &selection) {
                return page.layers.clone();
            }
        }
        // Keep a margin so a small pan only repositions the prepared pictures.
        let coverage = self.view.visible_page_rect(viewport.expand(96.0));
        let PreviewCache {
            page, background, ..
        } = &mut *cache;
        let previous = page.as_ref().and_then(|p| p.layers.as_deref());
        let layers = PictureLayers::new(self, ctx, key, coverage, &selection, previous, background)
            .map(Rc::new);
        *page = Some(CachedPage {
            key,
            coverage,
            selection: selection.into_owned(),
            layers: layers.clone(),
        });
        layers
    }

    pub(crate) fn preview_bitmap_object(
        &self,
        ctx: &Context,
        channel: BitmapChannel,
        active: bool,
    ) -> Option<Rc<PicturePreview>> {
        if self.editor != EditorKind::Bitmap {
            return None;
        }
        let mut cache = self.bitmap_object_preview.borrow_mut();
        if !active || !self.uses_bitmap_picture_preview(channel) {
            cache.entry = None;
            return None;
        }
        let Some(key) = Key::selected(self) else {
            cache.entry = None;
            return None;
        };
        if let Some((cached, preview)) = &cache.entry {
            if *cached == key {
                return preview.clone();
            }
        }
        let preview = PicturePreview::new(self, ctx, key.shape).map(Rc::new);
        cache.entry = Some((key, preview.clone()));
        preview
    }

    #[cfg(test)]
    pub(crate) fn use_page_render_for_selected_picture(&self) {
        let key = Key::selected(self);
        let mut cache = self.bitmap_object_preview.borrow_mut();
        cache.force_page = key;
        cache.entry = key.map(|key| (key, None));
    }

    pub(crate) fn commit_bitmap_object_transform(&mut self, affine: Affine) {
        let preview = self
            .bitmap_object_preview
            .get_mut()
            .entry
            .take()
            .and_then(|(key, picture)| picture.map(|picture| (key, picture)))
            .filter(|(key, _)| {
                key.engine == self.engine.instance()
                    && key.revision == self.engine.revision()
                    && key.page == self.page
                    && self.selection.as_slice() == [key.shape]
            });
        self.transform_selection(affine);
        if let Some((mut key, picture)) = preview {
            // The cached layers still match after a plain transform of
            // this picture. Let the new full page render replace them.
            if self.engine.revision() == key.revision + 1
                && self
                    .doc()
                    .find_shape(key.shape)
                    .is_some_and(|shape| shape.transform == affine * picture.original_transform)
            {
                key.revision = self.engine.revision();
                self.bitmap_object_preview.get_mut().committed = Some((key, picture, affine));
            }
        }
    }

    pub(crate) fn committed_bitmap_object_preview(
        &self,
        channel: BitmapChannel,
        displayed_current_page: bool,
    ) -> Option<(Rc<PicturePreview>, Affine)> {
        let mut cache = self.bitmap_object_preview.borrow_mut();
        let (key, picture, affine) = cache.committed.as_ref()?;
        if key.engine != self.engine.instance()
            || key.revision != self.engine.revision()
            || key.page != self.page
            || displayed_current_page
            || !self.uses_bitmap_picture_preview(channel)
        {
            cache.committed = None;
            return None;
        }
        Some((picture.clone(), *affine))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};
    use tracedraw_core::{Command, Vec2};

    #[test]
    fn bitmap_move_layers_prepare_visible_images_and_selected_offscreen_images() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        app.view.zoom = (app.document_dpi() / 25.4 * 0.5) as f32;
        let ctx = Context::default();
        ctx.run_ui(Default::default(), |_| {})
            .textures_delta
            .clear();
        let center = Point::new(60.0, 60.0);
        let far = center + Vec2::new(5000.0, 0.0);
        let place = |app: &mut App, at| {
            let image = RgbaImage::from_pixel(12, 16, Rgba([12, 45, 67, 255]));
            assert!(app.insert_bitmap_picture(image, Some(at)));
            app.selection[0]
        };
        let here = place(&mut app, center);
        let distant = place(&mut app, far);
        // Each would use 16 MiB of the 32 MiB budget if its reported size
        // counted offscreen. The invalid source must never be decoded there.
        for index in 0..3 {
            let id = app.engine.new_shape_id();
            let at = far + Vec2::new(0.0, 5000.0);
            let mut shape = Shape::new(
                id,
                ShapeKind::Bitmap {
                    rect: Rect::from_center_size(at, (2048.0, 2048.0)),
                    width_px: 2048,
                    height_px: 2048,
                    png: vec![index].into(),
                    fx: None,
                },
            );
            shape.stroke = None;
            let layer = app.active_layer().expect("active layer");
            app.engine
                .run(&Command::AddShape { layer, shape })
                .expect("offscreen picture");
        }
        let viewport =
            egui::Rect::from_center_size(app.view.to_screen(center), egui::vec2(128.0, 128.0));
        let stack = |app: &App, viewport| {
            app.bitmap_move_layers(&ctx, BitmapChannel::Rgb, viewport)
                .expect("visible layers")
        };
        app.select(Vec::new());
        let idle = stack(&app, viewport);
        assert_eq!(idle.objects.len(), 1);
        assert_eq!(idle.objects[0].0, here);
        assert_eq!(idle.skipped.len(), 4);
        let here_texture = idle.objects[0].1.texture.id();

        app.select(vec![here]);
        app.view.pan(egui::vec2(12.0, 18.0));
        assert!(Rc::ptr_eq(&idle, &stack(&app, viewport)));
        app.select(vec![here, distant]);
        let selected = stack(&app, viewport);
        assert_eq!(
            selected
                .objects
                .iter()
                .map(|(id, _)| *id)
                .collect::<Vec<_>>(),
            [here, distant]
        );
        assert_eq!(selected.objects[0].1.texture.id(), here_texture);
        assert!(Rc::ptr_eq(&selected, &stack(&app, viewport)));

        app.select(Vec::new());
        let distant_view = egui::Rect::from_center_size(app.view.to_screen(far), viewport.size());
        let panned = stack(&app, distant_view);
        assert_eq!(panned.objects.len(), 1);
        assert_eq!(panned.objects[0].0, distant);
        assert_eq!(
            panned.objects[0].1.texture.id(),
            selected.objects[1].1.texture.id()
        );
    }

    #[test]
    fn resampled_background_uses_a_solid_texel_only_when_all_original_pixels_match() {
        let mut app = App::headless();
        let id = app.engine.new_shape_id();
        let color = [40, 80, 120, 255];
        let grid = Affine::scale_non_uniform(1.0, -1.0);
        let mut cached = None;
        for (pixel, expected) in [
            (color, Some(Color32::from_rgb(40, 80, 120))),
            ([40, 81, 120, 255], None),
            ([40, 80, 120, 254], None),
        ] {
            let mut image = RgbaImage::from_pixel(512, 512, Rgba(color));
            image.put_pixel(511, 511, Rgba(pixel));
            let png = crate::bitmap_fx::encode(&image)
                .expect("background pixels")
                .into();
            let mut shape = Shape::new(
                id,
                ShapeKind::Bitmap {
                    rect: Rect::new(0.0, 0.0, 1024.0, 1024.0),
                    width_px: 512,
                    height_px: 512,
                    png,
                    fx: None,
                },
            );
            shape.stroke = None;
            crate::bitmap_layer_locks::mark_background(&mut shape);
            let mut source = PictureSource::new(&shape, 1.0, 256).expect("picture");
            assert_eq!(source.size, [256, 256]);
            assert_eq!(
                source
                    .use_document_pixels(grid, true, &mut cached)
                    .is_some(),
                expected.is_some()
            );
            assert_eq!(source.solid, expected);
            assert!(cached
                .as_ref()
                .is_some_and(|sample| SharedBytes::ptr_eq(&sample.png, source.png)
                    && sample.color == expected));
        }
    }

    #[test]
    fn bitmap_move_preview_keeps_the_stroke_at_zero_fill() {
        use crate::pixel_edit_app::BitmapBackup;
        use crate::pixel_style::LayerStyle;
        use crate::soft_canvas::{rasterise, Canvas, Textures};

        let mut app = App::headless();
        app.open_bitmap_editor();
        let pixel = 25.4 / app.document_dpi();
        app.view.zoom = (0.5 / pixel) as f32;
        app.view.origin = Pos2::new(8.0, 80.0);
        let center = Point::new(48.0 * pixel, 64.0 * pixel);
        let source = RgbaImage::from_fn(16, 16, |x, y| {
            if (4..12).contains(&x) && (4..12).contains(&y) {
                Rgba([200, 90, 40, 255])
            } else {
                Rgba([0; 4])
            }
        });
        assert!(app.insert_bitmap_picture(source, Some(center)));
        let id = app.selection[0];
        let backup = BitmapBackup::layer_style_picture(&app, id).expect("selected picture");
        let mut pixels = backup.pixels().clone();
        let mut style = LayerStyle {
            fill_opacity: 0.0,
            ..Default::default()
        };
        style.stroke.on = true;
        style.stroke.color = [25, 180, 90];
        pixels.bitmap_object_style = Some(style);
        let commands = backup
            .layer_style_commands(app.doc(), &pixels, 0.0)
            .expect("stroke pixels");
        app.engine
            .run_batch("Set Effects", &commands)
            .expect("apply layer style");

        let ctx = crate::theme::ui_context();
        let mut textures = Textures::default();
        let mut frame = |movement| {
            rasterise(&ctx, &mut textures, 100, 100, 1.0, |painter| {
                let layers = app
                    .bitmap_move_layers(&ctx, BitmapChannel::Rgb, painter.clip_rect())
                    .expect("drawable object textures");
                layers.paint(&app, painter, movement);
            })
        };
        let at = app.view.to_screen(center);
        let row = |canvas: &Canvas| {
            let y = at.y.round() as usize;
            (0..canvas.w)
                .filter(|x| canvas.px[y * canvas.w + x][1] > 0.5)
                .collect::<Vec<_>>()
        };
        let before = frame(None);
        let stroke = row(&before);
        assert!(stroke.len() >= 2, "the border has visible pixels");
        assert_eq!(
            before.px[at.y.round() as usize * before.w + at.x.round() as usize][3],
            0.0
        );
        let moved = frame(Some(Affine::translate(Vec2::new(20.0 * pixel, 0.0))));
        assert_eq!(
            row(&moved),
            stroke.iter().map(|x| x + 10).collect::<Vec<_>>()
        );
    }

    #[test]
    fn magnified_document_pixels_stay_sharp_while_another_picture_moves() {
        use crate::app::Drag;
        use crate::soft_canvas::{rasterise, Canvas, Textures};

        let mut app = App::headless();
        let mut state = crate::new_document::NewDocState::from_settings(
            &app.settings.new_document,
            "Artwork".into(),
        );
        state.editor = EditorKind::Bitmap;
        state.settings.values.width_mm = 210.0;
        state.settings.values.height_mm = 297.0;
        state.settings.values.dpi = 300.0;
        crate::new_document::create(&mut app, &state);
        let background = app.doc().pages[0]
            .layers
            .iter()
            .flat_map(|layer| &layer.shapes)
            .find(|shape| crate::bitmap_layer_locks::is_background(shape))
            .expect("default background");
        assert!(matches!(
            background.kind,
            ShapeKind::Bitmap {
                height_px: 2048,
                ..
            }
        ));
        let background_id = background.id;
        let dpi = app.document_dpi();
        let pixel = 25.4 / dpi;
        app.view.zoom = (3.0 / pixel) as f32;
        app.view.origin = Pos2::new(8.0, 84.0);
        let area = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(180.0, 90.0));
        let layer = app.active_layer().expect("active layer");
        let stripes = RgbaImage::from_fn(16, 8, |x, _| {
            let shade = if x % 2 == 0 { 0 } else { 255 };
            Rgba([shade, shade, shade, 255])
        });
        for (image, x) in [
            (stripes, 12.0),
            (RgbaImage::from_pixel(6, 6, Rgba([60, 120, 80, 255])), 36.4),
        ] {
            let source = crate::ops::PreparedImage::encode_for_bitmap(image).expect("picture");
            app.place_prepared_image(
                source,
                None,
                Some((dpi, dpi)),
                Point::new(x * pixel, 12.0 * pixel),
                layer,
            )
            .expect("placed picture");
        }
        let moving = app.selection[0];
        app.select(Vec::new());
        let ctx = crate::theme::ui_context();
        let mut textures = Textures::default();
        let mut draw = |app: &App| {
            rasterise(&ctx, &mut textures, 180, 90, 1.0, |painter| {
                crate::canvas::draw_canvas(app, painter, area);
            })
        };
        let row = |frame: &Canvas| {
            (22..65)
                .map(|x| (frame.px[48 * frame.w + x][0] * 255.0).round() as u8)
                .collect::<Vec<_>>()
        };
        let picture_row = |frame: &Canvas| {
            (90..145)
                .filter(|x| {
                    frame.px[48 * frame.w + x].map(|c| (c * 255.0).round() as u8)
                        == [60, 120, 80, 255]
                })
                .collect::<Vec<_>>()
        };
        let before = draw(&app);
        let cells = row(&before);
        assert!(cells.windows(2).any(|pair| pair[0].abs_diff(pair[1]) > 200));
        let original = picture_row(&before);
        assert!(!original.is_empty());
        let ready = app
            .bitmap_move_layers(&ctx, BitmapChannel::Rgb, area)
            .expect("native pixels prepared before picking a layer");
        assert_eq!(ready.sampling, TextureOptions::NEAREST);
        let (_, paper) = ready
            .objects
            .iter()
            .find(|(id, _)| *id == background_id)
            .expect("white background");
        assert_eq!(paper.texture.size(), [1, 1]);
        let renders = app.raster.borrow().render_count();
        app.select(vec![moving]);
        let start_bounds = app.selection_bounds().expect("moving picture");
        let start = start_bounds.center();
        let drag = |app: &mut App, dx| {
            let total = Vec2::new(dx, 0.0);
            app.drag = Drag::Move {
                start,
                last: start + total,
                total,
                start_bounds,
                source: None,
                start_geometry: None,
            };
            total
        };
        // The left edge begins at document pixel 33.4. It should stay on
        // 33 until the mouse crosses 33.5, then move three screen pixels.
        drag(&mut app, pixel / 12.0);
        assert_eq!(picture_row(&draw(&app)), original);
        let total = drag(&mut app, pixel / 3.0);
        let first = draw(&app);
        let moved: Vec<_> = original.iter().map(|x| x + 3).collect();
        assert_eq!(row(&first), cells);
        assert_eq!(picture_row(&first), moved);
        assert_eq!(app.raster.borrow().render_count(), renders);
        assert!(app.bitmap_object_preview.borrow().entry.is_none());
        assert!(Rc::ptr_eq(
            &ready,
            &app.bitmap_move_layers(&ctx, BitmapChannel::Rgb, area)
                .expect("same textures")
        ));

        app.drag = Drag::None;
        app.finish_transform(Affine::translate(total));
        assert_eq!(picture_row(&draw(&app)), moved);
        // A fresh raster renders this small pixel window synchronously, so
        // this also compares against the actual committed page texture.
        app.raster.replace(crate::raster::Raster::default());
        let settled = draw(&app);
        assert_eq!(
            app.raster.borrow().shown_revision(),
            Some(app.engine.revision())
        );
        assert_eq!(row(&settled), cells);
        assert_eq!(picture_row(&settled), moved);

        app.transform_selection(Affine::scale(1.5));
        assert!(
            app.bitmap_move_layers(&ctx, BitmapChannel::Rgb, area)
                .is_none(),
            "resized source pixels require document sampling"
        );
    }
}
