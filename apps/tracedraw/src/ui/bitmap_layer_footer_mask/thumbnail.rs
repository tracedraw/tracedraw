//! Visible mask thumbnails for the standalone bitmap layer list.

use super::{is_selected, live_edit};
use crate::app::App;
use crate::i18n::tr;
use crate::theme::Tokens;
use crate::ui::bitmap_layers::sampled_thumbnail;
use crate::ui::tips::RichTip;
use egui::cache::{ComputerMut, FrameCache};
use egui::{pos2, Color32, ColorImage, Id, Rect, Sense, Stroke, StrokeKind, TextureHandle, Ui};
use image::Rgba;
use std::sync::{Arc, OnceLock};
use tracedraw_core::{BitmapMaskProperties, Shape, ShapeId, ShapeKind};

#[derive(Clone, Copy, Hash)]
enum Revision {
    Saved(u64),
    Live(u64, u64),
}

#[derive(Clone, Copy, Hash)]
struct Key {
    document: u64,
    shape: ShapeId,
    revision: Revision,
    side: u32,
}

#[derive(Default)]
struct MakeSlot;

impl ComputerMut<Key, Arc<OnceLock<Option<Thumbnail>>>> for MakeSlot {
    fn compute(&mut self, _: Key) -> Arc<OnceLock<Option<Thumbnail>>> {
        Arc::new(OnceLock::new())
    }
}

type Cache = FrameCache<Arc<OnceLock<Option<Thumbnail>>>, MakeSlot>;

#[derive(Clone)]
pub(in crate::ui) struct Thumbnail {
    texture: Option<TextureHandle>,
    enabled: bool,
}

pub(in crate::ui) fn thumbnail(
    ui: &Ui,
    app: &App,
    shape: &Shape,
    extent: f32,
) -> Option<Thumbnail> {
    let live =
        live_edit(app).filter(|edit| edit.edits_document_picture() && edit.shape == shape.id);
    let side = (extent * ui.ctx().pixels_per_point()).round().max(1.0) as u32;
    let key = Key {
        document: app.engine.instance(),
        shape: shape.id,
        revision: live.map_or(Revision::Saved(app.engine.revision()), |edit| {
            Revision::Live(edit.session, edit.rev.get())
        }),
        side,
    };
    let slot = ui.memory_mut(|mem| Arc::clone(mem.caches.cache::<Cache>().get(key)));
    slot.get_or_init(|| {
        let make = |(width, height), pixel: &dyn Fn(u32, u32) -> u8| {
            let pixels = sampled_thumbnail((width, height), side, |x, y| {
                let value = pixel(x, y);
                Rgba([value, value, value, 255])
            });
            ui.ctx().load_texture(
                "bitmap_layer_mask",
                ColorImage::from_rgba_unmultiplied(
                    [pixels.width() as usize, pixels.height() as usize],
                    pixels.as_raw(),
                ),
                egui::TextureOptions::LINEAR,
            )
        };
        let (properties, texture) = if let Some(edit) = live {
            let [layer] = edit.pi.layers.as_slice() else {
                return None;
            };
            let mask = layer.mask.as_ref()?;
            (
                layer.mask_properties,
                Some(make(mask.dimensions(), &|x, y| mask.get_pixel(x, y)[0])),
            )
        } else if tracedraw_render::is_bitmap_adjustment(shape) {
            let properties = BitmapMaskProperties::adjustment_from_data(&shape.data)?;
            let ShapeKind::Bitmap { png, .. } = &shape.kind else {
                return None;
            };
            let texture = crate::bitmap_fx::decode(png)
                .map(|pixels| make(pixels.dimensions(), &|x, y| pixels.get_pixel(x, y)[3]));
            (properties, texture)
        } else {
            let properties = crate::pixel_keep::mask_properties(shape)?;
            let texture = shape
                .data
                .iter()
                .find(|(key, _)| key == crate::pixel_keep::DATA_KEY)
                .and_then(|(_, saved)| crate::pixel_keep::saved_bitmap_mask(saved))
                .map(|mask| make(mask.dimensions(), &|x, y| mask.get_pixel(x, y)[0]));
            (properties, texture)
        };
        Some(Thumbnail {
            texture,
            enabled: properties.enabled,
        })
    })
    .clone()
}

pub(in crate::ui) fn draw_thumbnail(
    ui: &Ui,
    app: &App,
    id: Id,
    rect: Rect,
    shape: ShapeId,
    mask: &Thumbnail,
    selectable: bool,
) -> bool {
    let sense = if selectable {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui
        .interact(rect, id, sense)
        .rich_tip(tr("pixel.mask.title"));
    let selected = is_selected(ui.ctx(), app, shape);
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            selectable,
            selected,
            tr("pixel.mask.title"),
        )
    });
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, Tokens::field());
    if let Some(texture) = &mask.texture {
        let size = texture.size_vec2();
        let fit = size * (rect.width() / size.x.max(size.y));
        painter.image(
            texture.id(),
            Rect::from_center_size(rect.center(), fit),
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    if !mask.enabled {
        let mark = rect.shrink(6.0);
        let stroke = Stroke::new(2.0, ui.visuals().error_fg_color);
        painter.line_segment([mark.left_top(), mark.right_bottom()], stroke);
        painter.line_segment([mark.left_bottom(), mark.right_top()], stroke);
    }
    let stroke = if selected || (selectable && response.hovered()) {
        Stroke::new(1.5, Tokens::ACCENT)
    } else {
        Stroke::new(1.0, Tokens::border())
    };
    painter.rect_stroke(rect, 0.0, stroke, StrokeKind::Inside);
    response.clicked()
}
