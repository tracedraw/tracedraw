//! Settings and commands for the standalone bitmap layer footer.

use super::menus::{item_label_keyed, sep};
use crate::app::{App, EditorKind};
use crate::bitmap_layer_locks::Lock;
use crate::i18n::tr;
use crate::pixel_edit::{BrushOpts, PixelImage};
use crate::pixel_keep;
use crate::pixel_paint::{gradient_t, GradientKind};
use crate::pixel_style::{self, LayerStyle};
use egui::{Context, Id, Ui};
use image::{GrayImage, Luma, Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use tracedraw_core::{Command, LayerId, PageId, Point, Shape, ShapeId, ShapeKind};

mod style_dialog;
mod style_edit;
mod style_fields;
mod style_listing;
#[cfg(test)]
mod style_output_tests;
mod style_rows;
mod style_sampling;

pub(super) use style_dialog::{
    discard_inactive_style, open_picture_style, open_pixel_layer_style, open_style,
    set_effect_visible, set_pixel_layer_effect_visible, show_style, style_enabled,
    style_holds_focus,
};
pub(super) use style_edit::{picture_style_enabled, visibility_editable};
pub(super) use style_listing::{
    has_layer_effects, layer_effects, pixel_layer_effects, LayerEffects,
};
pub(super) use style_rows::{
    draw_effect_rows, effect_rows_expanded, toggle_effect_rows, EffectRowAction,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Effect {
    // These indices are stored in the standalone picture's effect list.
    Bevel = 0,
    Stroke = 1,
    InnerShadow = 2,
    InnerGlow = 3,
    Satin = 4,
    ColorOverlay = 5,
    GradientOverlay = 6,
    PatternOverlay = 7,
    OuterGlow = 8,
    DropShadow = 9,
}

impl Effect {
    const ALL: [Self; 10] = [
        Self::Bevel,
        Self::Stroke,
        Self::InnerShadow,
        Self::InnerGlow,
        Self::Satin,
        Self::ColorOverlay,
        Self::GradientOverlay,
        Self::PatternOverlay,
        Self::OuterGlow,
        Self::DropShadow,
    ];

    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Bevel => "bitmap.layers.style_bevel",
            Self::Stroke => "bitmap.layers.style_stroke",
            Self::InnerShadow => "effect.inner_shadow",
            Self::InnerGlow => "effect.inner_glow",
            Self::Satin => "bitmap.layers.style_satin",
            Self::ColorOverlay => "effect.color_overlay",
            Self::GradientOverlay => "effect.gradient_overlay",
            Self::PatternOverlay => "bitmap.layers.style_pattern_overlay",
            Self::OuterGlow => "effect.outer_glow",
            Self::DropShadow => "bitmap.layers.style_drop_shadow",
        }
    }

    fn enabled(self, style: &LayerStyle) -> bool {
        match self {
            Self::Bevel => style.bevel.on,
            Self::Stroke => style.stroke.on,
            Self::InnerShadow => style.inner_shadow.on,
            Self::InnerGlow => style.inner_glow.on,
            Self::Satin => style.satin.on,
            Self::ColorOverlay => style.color_overlay.on,
            Self::GradientOverlay => style.gradient_overlay.on,
            Self::PatternOverlay => style.pattern_overlay.on,
            Self::OuterGlow => style.outer_glow.on,
            Self::DropShadow => style.drop_shadow.on,
        }
    }

    fn bit(self) -> u16 {
        1 << self as u16
    }

    fn check(self, style: &mut LayerStyle) -> &mut bool {
        match self {
            Self::Bevel => &mut style.bevel.on,
            Self::Stroke => &mut style.stroke.on,
            Self::InnerShadow => &mut style.inner_shadow.on,
            Self::InnerGlow => &mut style.inner_glow.on,
            Self::Satin => &mut style.satin.on,
            Self::ColorOverlay => &mut style.color_overlay.on,
            Self::GradientOverlay => &mut style.gradient_overlay.on,
            Self::PatternOverlay => &mut style.pattern_overlay.on,
            Self::OuterGlow => &mut style.outer_glow.on,
            Self::DropShadow => &mut style.drop_shadow.on,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum FillKind {
    Solid,
    Gradient,
    Pattern,
}

impl FillKind {
    const ALL: [Self; 3] = [Self::Solid, Self::Gradient, Self::Pattern];

    fn key(self) -> &'static str {
        match self {
            Self::Solid => "bitmap.layers.fill_solid",
            Self::Gradient => "bitmap.layers.fill_gradient",
            Self::Pattern => "bitmap.layers.fill_pattern",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Fill {
    kind: FillKind,
    first: [u8; 4],
    second: [u8; 4],
    angle: f32,
    #[serde(with = "gradient_setting")]
    gradient: GradientKind,
    tile: u32,
}

mod gradient_setting {
    use super::GradientKind;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(
        gradient: &GradientKind,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(gradient.key())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<GradientKind, D::Error> {
        let key = String::deserialize(deserializer)?;
        GradientKind::ALL
            .into_iter()
            .find(|kind| kind.key() == key)
            .ok_or_else(|| serde::de::Error::custom("Unknown fill gradient"))
    }
}

const FILL_DATA: &str = "bitmap.fill_settings";

impl Fill {
    fn new(kind: FillKind, opts: &BrushOpts) -> Self {
        Self {
            kind,
            first: opts.color,
            second: opts.background_color,
            angle: 0.0,
            gradient: opts.gradient,
            tile: 32,
        }
    }

    fn options(&mut self, ui: &mut Ui) {
        match self.kind {
            FillKind::Solid => rgba(ui, "pixel.opt.color", &mut self.first),
            FillKind::Gradient => {
                rgba(ui, "docker.from", &mut self.first);
                rgba(ui, "docker.to", &mut self.second);
                egui::ComboBox::from_id_salt("bitmap_fill_gradient")
                    .selected_text(tr(self.gradient.key()))
                    .show_ui(ui, |ui| {
                        for gradient in GradientKind::ALL {
                            ui.selectable_value(&mut self.gradient, gradient, tr(gradient.key()));
                        }
                    });
                angle(ui, &mut self.angle);
            }
            FillKind::Pattern => {
                checker_options(ui, &mut self.first, &mut self.second, &mut self.tile)
            }
        }
    }

    fn image(self, width: u32, height: u32) -> RgbaImage {
        match self.kind {
            FillKind::Solid => RgbaImage::from_pixel(width, height, Rgba(self.first)),
            FillKind::Pattern => RgbaImage::from_fn(width, height, |x, y| {
                Rgba(pixel_style::checker_color(
                    x,
                    y,
                    self.tile,
                    self.first,
                    self.second,
                ))
            }),
            FillKind::Gradient => {
                let center = (width as f32 * 0.5, height as f32 * 0.5);
                let (sin, cos) = self.angle.to_radians().sin_cos();
                let limit = center.0 * cos.abs() + center.1 * sin.abs();
                let end = (center.0 + cos * limit, center.1 - sin * limit);
                let start = if matches!(self.gradient, GradientKind::Linear) {
                    (center.0 - cos * limit, center.1 + sin * limit)
                } else {
                    center
                };
                RgbaImage::from_fn(width, height, |x, y| {
                    let t = gradient_t(self.gradient, start, end, x as f32 + 0.5, y as f32 + 0.5);
                    Rgba(std::array::from_fn(|channel| {
                        let a = f32::from(self.first[channel]);
                        let b = f32::from(self.second[channel]);
                        (a + t * (b - a)).round() as u8
                    }))
                })
            }
        }
    }

    fn saved(shape: &Shape) -> Option<Self> {
        let data = shape.data.iter().find(|(key, _)| key == FILL_DATA)?;
        serde_json::from_str(&data.1).ok()
    }

    fn save(self) -> Option<(String, String)> {
        Some((FILL_DATA.to_owned(), serde_json::to_string(&self).ok()?))
    }
}

#[derive(Clone, Copy)]
enum FillTarget {
    New(LayerId, Option<ShapeId>),
    Picture(ShapeId),
}

#[derive(Clone)]
struct Dialog {
    drawing: u64,
    page: PageId,
    target: FillTarget,
    fill: Fill,
}

const DIALOG: &str = "bitmap_layer_footer_effect_dialog";

fn open_fill(ctx: &Context, app: &App, target: FillTarget, fill: Fill) {
    let dialog = Dialog {
        drawing: app.engine.instance(),
        page: app.page,
        target,
        fill,
    };
    ctx.data_mut(|data| data.insert_temp(Id::new(DIALOG), dialog));
}

fn editable_picture(app: &App, id: ShapeId) -> bool {
    app.can_edit_bitmap(id)
        && !app.bitmap_layer_is_locked(id, Lock::Pixels)
        && !app.bitmap_layer_is_locked(id, Lock::Transparency)
}

fn fill_layer(app: &App) -> Option<LayerId> {
    let layer = app.active_layer()?;
    let data = app.doc().layer(layer).ok()?;
    (app.editor == EditorKind::Bitmap
        && !app.bitmap_free_transform_active()
        && data.visible
        && !data.locked)
        .then_some(layer)
}

pub(super) fn fill_enabled(app: &App) -> bool {
    fill_layer(app).is_some()
}

fn fill_anchor(app: &App) -> Option<ShapeId> {
    super::bitmap_layer_folders::selected_folder(app)
        .or_else(|| super::bitmap_layers::layer_selection(app).last().copied())
}

pub(super) fn fill_menu(ui: &mut Ui, app: &mut App) {
    super::bitmap_layer_adjustment::items(app, ui);
    sep(ui);
    let layer = fill_layer(app);
    for kind in FillKind::ALL {
        let key = kind.key();
        if item_label_keyed(ui, key, &format!("{}…", tr(key)), "", layer.is_some()) {
            if let Some(layer) = layer {
                let opts = app
                    .pixel_edit
                    .as_ref()
                    .map(|pe| pe.opts)
                    .unwrap_or_default();
                open_fill(
                    ui.ctx(),
                    app,
                    FillTarget::New(layer, fill_anchor(app)),
                    Fill::new(kind, &opts),
                );
            }
            ui.close();
        }
    }
}

fn editable_fill(app: &App, id: ShapeId) -> Option<Fill> {
    if app.editor != EditorKind::Bitmap
        || app.bitmap_free_transform_active()
        || !editable_picture(app, id)
    {
        return None;
    }
    Fill::saved(app.doc().find_shape(id)?)
}

pub(super) fn has_fill_settings(shape: &Shape) -> bool {
    shape.data.iter().any(|(key, _)| key == FILL_DATA)
}

pub(super) fn edit_fill(app: &App, ctx: &Context, id: ShapeId) -> bool {
    let Some(fill) = editable_fill(app, id) else {
        return false;
    };
    open_fill(ctx, app, FillTarget::Picture(id), fill);
    true
}

pub(super) fn show_dialog(app: &mut App, ctx: &Context) {
    let id = Id::new(DIALOG);
    let Some(mut dialog) = ctx.data_mut(|data| {
        let dialog = data.get_temp::<Dialog>(id);
        data.remove::<Dialog>(id);
        dialog
    }) else {
        return;
    };
    if app.editor != EditorKind::Bitmap
        || dialog.drawing != app.engine.instance()
        || dialog.page != app.page
        || app.bitmap_free_transform_active()
    {
        return;
    }
    let modal = egui::Modal::new(id.with("modal")).show(ctx, |ui| {
        ui.set_width(310.0);
        ui.heading(tr(dialog.fill.kind.key()));
        ui.add_space(4.0);
        dialog.fill.options(ui);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let ok = ui.button(tr("dialog.ok")).clicked();
            let cancel = ui.button(tr("dialog.cancel")).clicked();
            (ok, cancel)
        })
        .inner
    });
    let (ok, cancel) = modal.inner;
    if ok {
        match dialog.target {
            FillTarget::New(layer, above) => {
                insert_fill(app, layer, above, dialog.fill);
            }
            FillTarget::Picture(id) => {
                replace_fill(app, id, dialog.fill);
            }
        }
    } else if !cancel && !modal.should_close() {
        ctx.data_mut(|data| data.insert_temp(id, dialog));
    }
}

pub(super) fn selection_mask(app: &App, width: u32, height: u32) -> Option<GrayImage> {
    let pe = app.pixel_edit.as_deref().filter(|pe| pe.edits_pixels())?;
    let select = pe.pi.sel.as_ref()?;
    let rect = app.page_rect();
    let sx = rect.width() / f64::from(width);
    let sy = rect.height() / f64::from(height);
    Some(GrayImage::from_fn(width, height, |x, y| {
        let point = Point::new(
            rect.x0 + (f64::from(x) + 0.5) * sx,
            rect.y1 - (f64::from(y) + 0.5) * sy,
        );
        let (x, y) = pe.to_px(point);
        if x >= 0.0 && y >= 0.0 {
            select
                .get_pixel_checked(x as u32, y as u32)
                .copied()
                .unwrap_or(Luma([0]))
        } else {
            Luma([0])
        }
    }))
}

fn insert_fill(
    app: &mut App,
    layer: LayerId,
    above: Option<ShapeId>,
    fill: Fill,
) -> Option<ShapeId> {
    if fill_layer(app) != Some(layer) {
        return None;
    }
    let rect = app.page_rect();
    let (width, height, _) = app.bitmap_resolution(rect);
    let mut pixels = fill.image(width, height);
    let editable = if let Some(mask) = selection_mask(app, width, height) {
        let mut image = PixelImage::new(pixels.clone());
        crate::pixel_edit::apply_mask_to(&mut pixels, &mask);
        image.layers.first_mut()?.mask = Some(mask);
        Some(image)
    } else {
        None
    };
    let png = crate::bitmap_fx::encode(&pixels)?;
    let preserved = editable.as_ref().map(|image| pixel_keep::save(image, &png));
    if !app.bitmap_object_mode() {
        app.finish_bitmap_workspace_edit();
        app.ensure_bitmap_editor();
    }
    let id = app.engine.new_shape_id();
    let mut shape = Shape::new(
        id,
        ShapeKind::Bitmap {
            rect,
            width_px: width,
            height_px: height,
            png: png.into(),
            fx: None,
        },
    );
    shape.stroke = None;
    shape.name = Some(tr(fill.kind.key()));
    shape.data.push(fill.save()?);
    if let Some(layers) = preserved {
        shape.data.push((pixel_keep::DATA_KEY.into(), layers?));
    }
    super::bitmap_layer_actions::insert(app, layer, shape, above, false)
}

fn replace_fill(app: &mut App, id: ShapeId, fill: Fill) -> Option<()> {
    if editable_fill(app, id)? == fill {
        return Some(());
    }
    if !app.bitmap_object_mode() {
        app.finish_bitmap_workspace_edit();
        app.ensure_bitmap_editor();
    }
    let shape = app.doc().find_shape(id)?;
    let ShapeKind::Bitmap {
        rect,
        width_px,
        height_px,
        png,
        fx,
    } = &shape.kind
    else {
        return None;
    };

    let saved = shape
        .data
        .iter()
        .find(|(key, _)| key == pixel_keep::DATA_KEY);
    let (result_png, layers) = if let Some((_, data)) = saved {
        let (mut layers, active) = pixel_keep::load(data, png)?;
        let base = layers.first_mut()?;
        let size = base.img.dimensions();
        if size != (*width_px, *height_px) {
            return None;
        }
        let previous = std::mem::replace(&mut base.img, fill.image(size.0, size.1));
        let mut image = PixelImage::new(previous);
        if !pixel_keep::restore(&mut image, layers, active) {
            return None;
        }
        image.bitmap_object_style = crate::bitmap_layer_appearance::object_style(shape);
        let (pixels, passes) = match image.render_bitmap_style_passes() {
            Some(rendered) => rendered,
            None => (
                image.composite_bitmap_region([0, 0, size.0, size.1], None)?,
                None,
            ),
        };
        let mut png = crate::bitmap_fx::encode(&pixels)?;
        if let Some(passes) = passes {
            png = crate::bitmap_fx::store_bitmap_style_passes(png, &passes)?;
        }
        let data = pixel_keep::save(&image, &png)?;
        (png, Some(data))
    } else {
        let size = crate::bitmap_fx::decode(png)?.dimensions();
        if size != (*width_px, *height_px) {
            return None;
        }
        (crate::bitmap_fx::encode(&fill.image(size.0, size.1))?, None)
    };

    let mut data = shape.data.clone();
    data.retain(|(key, _)| key != FILL_DATA && key != pixel_keep::DATA_KEY);
    data.push(fill.save()?);
    if let Some(layers) = layers {
        data.push((pixel_keep::DATA_KEY.into(), layers));
    }
    let commands = [
        Command::SetShapeKind {
            shape: id,
            kind: ShapeKind::Bitmap {
                rect: *rect,
                width_px: *width_px,
                height_px: *height_px,
                png: result_png.into(),
                fx: fx.clone(),
            },
        },
        Command::SetObjectData { shape: id, data },
    ];
    if let Err(error) = app.engine.run_batch("Edit Object", &commands) {
        app.status = error.to_string();
        return None;
    }
    Some(())
}

fn slider(
    ui: &mut Ui,
    key: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
) {
    ui.add(egui::Slider::new(value, range).suffix(suffix).text(tr(key)));
}

fn angle(ui: &mut Ui, value: &mut f32) {
    slider(ui, "pixel.opt.angle", value, -180.0..=180.0, "°");
}

fn rgba(ui: &mut Ui, key: &str, value: &mut [u8; 4]) {
    ui.horizontal(|ui| {
        ui.label(tr(key));
        ui.color_edit_button_srgba_unmultiplied(value);
    });
}

fn checker_options(ui: &mut Ui, first: &mut [u8; 4], second: &mut [u8; 4], tile: &mut u32) {
    rgba(ui, "docker.colour_a", first);
    rgba(ui, "docker.colour_b", second);
    ui.add(
        egui::Slider::new(tile, 1..=512)
            .suffix(" px")
            .text(tr("docker.tile_size")),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitmap_layer_appearance::{self, Appearance, BlendMode};
    use crate::pixel_edit::PixelTool;
    use crate::ui::bitmap_layer_folders;
    use tracedraw_core::{Affine, Size, Vec2};

    const FIRST: Rgba<u8> = Rgba([217, 19, 15, 255]);
    const SECOND: Rgba<u8> = Rgba([15, 19, 217, 255]);

    fn workspace() -> App {
        let mut app = App::headless();
        app.open_bitmap_editor();
        app.run(Command::ResizePage {
            page: app.page,
            size: Size::new(8.0, 6.0),
        });
        app
    }

    fn picture(app: &mut App) -> ShapeId {
        assert!(app.insert_bitmap_picture(RgbaImage::from_pixel(4, 4, FIRST), None));
        *app.selection.first().expect("inserted picture")
    }

    fn fill(kind: FillKind) -> Fill {
        Fill {
            first: FIRST.0,
            second: SECOND.0,
            tile: 2,
            ..Fill::new(kind, &BrushOpts::default())
        }
    }

    fn saved_picture(app: &App, id: ShapeId) -> (&Shape, &[u8]) {
        let shape = app.doc().find_shape(id).expect("picture");
        let ShapeKind::Bitmap { png, .. } = &shape.kind else {
            panic!("layer should be a bitmap")
        };
        (shape, png)
    }

    #[test]
    fn bitmap_footer_fill_kinds_render_solid_gradient_and_pattern() {
        let solid = fill(FillKind::Solid).image(8, 4);
        assert!(solid.pixels().all(|pixel| *pixel == FIRST));
        let gradient = fill(FillKind::Gradient).image(8, 4);
        assert!(gradient.get_pixel(0, 2)[0] > gradient.get_pixel(7, 2)[0]);
        assert!(gradient.get_pixel(0, 2)[2] < gradient.get_pixel(7, 2)[2]);
        let pattern = fill(FillKind::Pattern).image(8, 4);
        assert_eq!(*pattern.get_pixel(0, 0), FIRST);
        assert_eq!(*pattern.get_pixel(2, 0), SECOND);
        assert_eq!(*pattern.get_pixel(2, 2), FIRST);
    }

    #[test]
    fn bitmap_footer_fill_orders_above_picture_or_inside_group_with_one_undo() {
        let mut app = workspace();
        let base = picture(&mut app);
        let top = picture(&mut app);
        app.select(vec![base]);
        let layer = fill_layer(&app).expect("drawing layer");
        let id = insert_fill(&mut app, layer, Some(base), fill(FillKind::Solid))
            .expect("fill above picture");
        let (_, base_index) = app.doc().locate(base).expect("base layer");
        assert_eq!(
            app.doc().locate(id).expect("fill slot"),
            (layer, base_index + 1)
        );
        assert_eq!(
            app.doc().locate(top).expect("top slot"),
            (layer, base_index + 2)
        );
        assert_eq!(app.selection, [id]);
        app.undo();
        assert!(app.doc().find_shape(id).is_none());

        let group = bitmap_layer_folders::create(&mut app, Some(top), false).expect("folder");
        let id = insert_fill(&mut app, layer, Some(group), fill(FillKind::Gradient))
            .expect("fill inside folder");
        let rows = bitmap_layer_folders::rows(app.doc().layer(layer).expect("layer"), |_| true);
        assert!(rows.windows(2).any(|pair| {
            matches!(pair, [(folder, 0), (child, 1)] if folder.id == group && child.id == id)
        }));
        app.undo();
        assert!(app.doc().find_shape(id).is_none());
        assert!(app.doc().find_shape(group).is_some());
    }

    #[test]
    fn bitmap_footer_fill_inserts_above_the_last_selected_picture() {
        let mut app = workspace();
        let base = picture(&mut app);
        let active = picture(&mut app);
        let top = picture(&mut app);
        app.select(vec![base, active]);
        let layer = fill_layer(&app).expect("drawing layer");
        let anchor = fill_anchor(&app);
        let id = insert_fill(&mut app, layer, anchor, fill(FillKind::Solid)).expect("new fill");
        let (_, active_index) = app.doc().locate(active).expect("active layer");
        assert_eq!(
            app.doc().locate(id).expect("fill slot"),
            (layer, active_index + 1)
        );
        assert_eq!(
            app.doc().locate(top).expect("top slot"),
            (layer, active_index + 2)
        );
    }

    #[test]
    fn bitmap_footer_replacing_fill_reapplies_the_whole_picture_style() {
        use crate::pixel_edit_app::BitmapBackup;
        use tracedraw_core::{document::TDRAW_FORMAT_VERSION, Document};

        let mut app = workspace();
        let layer = fill_layer(&app).expect("drawing layer");
        let initial = fill(FillKind::Solid);
        let id = insert_fill(&mut app, layer, None, initial).expect("fill");
        let backup = BitmapBackup::layer_style_picture(&app, id).expect("fill picture");
        let mut source = backup.pixels().clone();
        source.add_layer("Hidden");
        source.layers[1].visible = false;
        let mut style = LayerStyle::default();
        style.color_overlay.on = true;
        style.color_overlay.color = [0, 170, 0];
        source.bitmap_object_style = Some(style);
        let commands = backup
            .layer_style_commands(app.doc(), &source, 1.0)
            .expect("write styled picture");
        app.engine
            .run_batch("Set Effects", &commands)
            .expect("style");

        let updated = Fill {
            first: SECOND.0,
            ..initial
        };
        assert!(replace_fill(&mut app, id, updated).is_some());
        let mut bytes = Vec::new();
        app.doc()
            .write_tdraw_version(&mut bytes, TDRAW_FORMAT_VERSION)
            .expect("save drawing");
        let restored = Document::from_tdraw_bytes(&bytes).expect("load drawing");
        let mut reopened = workspace();
        reopened.open_document(restored, None);
        let (shape, png) = saved_picture(&reopened, id);
        let flattened = crate::bitmap_fx::decode(png).expect("styled PNG");
        assert_eq!(*flattened.get_pixel(0, 0), Rgba([0, 170, 0, 255]));
        assert_eq!(Fill::saved(shape), Some(updated));
        let backup = BitmapBackup::layer_style_picture(&reopened, id).expect("reopen fill");
        let restored = backup.pixels();
        assert_eq!(restored.bitmap_object_style, Some(style));
        assert_eq!(restored.active, 1);
        assert!(!restored.layers[1].visible);
        assert_eq!(*restored.layers[0].img.get_pixel(0, 0), SECOND);
    }

    #[test]
    fn bitmap_footer_recoloring_fill_preserves_shadow_blending() {
        use crate::pixel_edit_app::BitmapBackup;
        use tracedraw_render::{render_page_on_one_thread, RenderOptions, ViewTransform};

        let mut app = workspace();
        let layer = fill_layer(&app).expect("drawing layer");
        let initial = fill(FillKind::Solid);
        let background = Fill {
            first: [80, 160, 200, 255],
            ..initial
        };
        let lower = insert_fill(&mut app, layer, None, background).expect("background fill");
        let id = insert_fill(&mut app, layer, Some(lower), initial).expect("upper fill");
        let backup = BitmapBackup::layer_style_picture(&app, id).expect("upper fill picture");
        let mut source = backup.pixels().clone();
        let (width, height) = source.img.dimensions();
        source.layers[0].mask = Some(GrayImage::from_fn(width, height, |x, _| {
            Luma([if x < width / 2 { 255 } else { 0 }])
        }));
        let mut style = LayerStyle::default();
        style.drop_shadow.on = true;
        style.drop_shadow.opacity = 1.0;
        style.drop_shadow.angle = 180.0;
        style.drop_shadow.distance = 5.0;
        style.drop_shadow.size = 0.0;
        style.drop_shadow.color = [200, 100, 50];
        style.drop_shadow.merge = BlendMode::Multiply;
        source.bitmap_object_style = Some(style);
        let commands = backup
            .layer_style_commands(app.doc(), &source, 1.0)
            .expect("write styled fill");
        app.engine
            .run_batch("Set Effects", &commands)
            .expect("style");

        let page = app.page_rect();
        let zoom = f64::from(width) / page.width();
        let options = RenderOptions {
            width,
            height,
            view: ViewTransform {
                zoom,
                origin_x: 0.0,
                origin_y: f64::from(height),
                stretch_y: f64::from(height) / page.height() / zoom,
            },
            ..Default::default()
        };
        let render = |app: &App| {
            render_page_on_one_thread(app.doc(), app.page, &options).expect("render styled fill")
        };
        let rgba = |pixels: &tiny_skia::Pixmap, x| {
            let pixel = pixels.pixel(x, height / 2).expect("pixel in fill bounds");
            [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()]
        };
        let before = render(&app);
        let shadow = rgba(&before, width / 2 + 2);
        for (actual, expected) in shadow.into_iter().zip([63, 63, 39, 255]) {
            assert!(actual.abs_diff(expected) <= 1, "{shadow:?}");
        }
        assert_eq!(rgba(&before, width / 4), FIRST.0);

        let updated = Fill {
            first: SECOND.0,
            ..initial
        };
        let history = app.engine.history_labels().0.len();
        replace_fill(&mut app, id, updated).expect("recolor the styled fill");
        let after = render(&app);
        assert_eq!(rgba(&after, width / 4), SECOND.0);
        assert_eq!(rgba(&after, width / 2 + 2), shadow);
        assert_eq!(app.engine.history_labels().0.len(), history + 1);
        app.undo();
        assert_eq!(render(&app).data(), before.data());
        app.redo();
        assert_eq!(render(&app).data(), after.data());
    }

    #[test]
    fn bitmap_footer_fill_edit_keeps_selection_mask_and_document_appearance() {
        let mut app = workspace();
        let page = app.page_rect();
        assert!(app.begin_bitmap_drawing(page.center(), PixelTool::Fill));
        let pe = app.pixel_edit.as_mut().expect("pixel session");
        let (width, height) = pe.pi.img.dimensions();
        pe.set_selection(Some(GrayImage::from_fn(width, height, |x, _| {
            Luma([if x < width / 2 { 255 } else { 0 }])
        })));
        let layer = fill_layer(&app).expect("drawing layer");
        let initial = fill(FillKind::Solid);
        let id = insert_fill(&mut app, layer, None, initial).expect("masked fill");
        let appearance = Appearance {
            blend: BlendMode::Multiply,
            opacity: 0.7,
            fill: 0.6,
        };
        assert!(bitmap_layer_appearance::apply_options(
            &mut app, id, appearance
        ));
        let transform = Affine::translate(Vec2::new(2.0, 3.0));
        app.run(Command::TransformShapes {
            shapes: vec![id],
            transform,
        });

        let ctx = Context::default();
        assert!(edit_fill(&app, &ctx, id));
        assert!(ctx.data(|data| matches!(
            data.get_temp::<Dialog>(Id::new(DIALOG)),
            Some(Dialog { target: FillTarget::Picture(target), fill, .. })
                if target == id && fill == initial
        )));
        let updated = Fill {
            first: SECOND.0,
            ..initial
        };
        assert!(replace_fill(&mut app, id, updated).is_some());

        let (shape, png) = saved_picture(&app, id);
        assert!(has_fill_settings(shape));
        assert_eq!(Fill::saved(shape), Some(updated));
        assert_eq!(shape.transform, transform);
        assert_eq!(bitmap_layer_appearance::appearance(shape), appearance);
        let pixels = crate::bitmap_fx::decode(png).expect("filled pixels");
        assert_eq!(*pixels.get_pixel(0, 0), SECOND);
        assert_eq!(pixels.get_pixel(pixels.width() - 1, 0)[3], 0);
        let data = &shape
            .data
            .iter()
            .find(|(key, _)| key == pixel_keep::DATA_KEY)
            .expect("preserved mask data")
            .1;
        let (layers, _) = pixel_keep::load(data, png).expect("saved layers");
        assert!(layers[0].mask.is_some());
        app.undo();
        let (shape, png) = saved_picture(&app, id);
        assert_eq!(Fill::saved(shape), Some(initial));
        assert_eq!(
            *crate::bitmap_fx::decode(png).unwrap().get_pixel(0, 0),
            FIRST
        );
        app.run(Command::SetLocked {
            shapes: vec![id],
            locked: true,
        });
        assert!(!edit_fill(&app, &ctx, id));
        assert!(replace_fill(&mut app, id, updated).is_none());
    }
}
