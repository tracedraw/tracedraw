//! Pixel layer rows for the standalone bitmap editor.

mod menu;

use super::bitmap_layer_footer_effects as effects;
use super::bitmap_layer_properties as properties;
use super::bitmap_layers::sampled_thumbnail;
use super::pixel_bar::layer_label;
use super::pixel_layers::{draw_icon, LayerIcon};
use super::tips::RichTip;
use crate::app::App;
use crate::i18n::tr;
use crate::pixel_edit::{channel_mask, PixelLayer};
use crate::pixel_edit_app::{MaskTarget, PixelEdit};
use crate::theme::Tokens;
use egui::{pos2, vec2, Align2, Color32, Context, FontId, Id, Rect, Sense, Stroke, StrokeKind, Ui};

const THUMB: f32 = 34.0;
const ROW: f32 = THUMB + 8.0;

#[derive(Clone)]
struct Rename {
    index: usize,
    text: String,
    focus: bool,
}

pub(super) struct Pick {
    session: u64,
    index: usize,
    action: Action,
}

enum Action {
    Select { mask: bool, use_alpha: bool },
    Visibility,
    Effect(effects::EffectRowAction),
    StartRename,
    Rename(String),
    Menu(menu::Action),
}

fn list_id(edit: &PixelEdit) -> Id {
    Id::new(("bitmap_pixel_layers", edit.session))
}

fn effect_rows_id(edit: &PixelEdit, index: usize) -> Id {
    list_id(edit).with(index).with("effects")
}

fn effect_editable(edit: &PixelEdit, layer: &PixelLayer) -> bool {
    !edit.bitmap_components_locked() && layer.visible && !layer.locked && layer.adjust.is_none()
}

pub(super) struct LayerRow {
    index: usize,
    top: f32,
    has_effects: bool,
    expanded: Option<effects::LayerEffects>,
}

impl LayerRow {
    fn new(ui: &Ui, edit: &PixelEdit, index: usize, top: f32, layer: &PixelLayer) -> Self {
        let style = effects::pixel_layer_effects(layer);
        Self {
            index,
            top,
            has_effects: style.is_some(),
            expanded: style
                .filter(|_| effects::effect_rows_expanded(ui, effect_rows_id(edit, index))),
        }
    }

    pub(super) fn height(&self) -> f32 {
        ROW + self
            .expanded
            .as_ref()
            .map_or(0.0, effects::LayerEffects::rows_height)
    }
}

pub(super) fn draft_name(layer: &PixelLayer) -> String {
    if layer.name.is_empty() {
        tr("kind.bitmap_short")
    } else {
        layer.name.clone()
    }
}

pub(super) fn draft_entry(ui: &Ui, edit: &PixelEdit) -> Option<LayerRow> {
    let index = edit.pi.active;
    let layer = edit.pi.layers.get(index)?;
    Some(LayerRow::new(ui, edit, index, 0.0, layer))
}

pub(super) fn draft_row(
    ui: &mut Ui,
    app: &App,
    edit: &PixelEdit,
    row: Rect,
    entry: &LayerRow,
) -> Option<Pick> {
    show_rows(ui, app, edit, row, std::iter::once(entry), true)
}

pub(super) fn component_rows(ui: &mut Ui, app: &App, edit: &PixelEdit) -> Option<Pick> {
    let mut height = 0.0;
    let entries = edit
        .pi
        .layers
        .iter()
        .enumerate()
        .rev()
        .map(|(index, layer)| {
            let entry = LayerRow::new(ui, edit, index, height, layer);
            height += entry.height();
            entry
        })
        .collect::<Vec<_>>();
    let (_, rows) = ui.allocate_space(vec2(ui.available_width(), height));
    show_rows(ui, app, edit, rows, entries.iter(), false)
}

fn show_rows<'a>(
    ui: &mut Ui,
    app: &App,
    edit: &PixelEdit,
    rows: Rect,
    entries: impl Iterator<Item = &'a LayerRow>,
    draft: bool,
) -> Option<Pick> {
    if !ui.is_rect_visible(rows) {
        return None;
    }
    refresh_layer_thumbnails(ui, edit);
    let picked = draft || properties::component_selected(ui.ctx(), app);
    let enabled = !app.bitmap_free_transform_active();
    let rename_id = list_id(edit).with("rename");
    let mut rename: Option<Rename> = ui.data(|data| data.get_temp(rename_id));
    let clip = ui.clip_rect();
    let mut action = None;
    for entry in entries {
        let index = entry.index;
        let top = rows.top() + entry.top;
        if top > clip.bottom() {
            break;
        }
        if top + entry.height() < clip.top() {
            continue;
        }
        let row = Rect::from_min_size(pos2(rows.left(), top), vec2(rows.width(), ROW));
        let row_action = ui.add_enabled_ui(enabled, |ui| {
            let layer_action = if ui.is_rect_visible(row) {
                let active = picked && edit.pi.active == index;
                let renaming = rename.as_mut().filter(|rename| rename.index == index);
                draw_row(ui, edit, entry, row, active, renaming, draft)
            } else {
                None
            };
            let effect_action = entry.expanded.as_ref().and_then(|style| {
                let layer = edit.pi.layers.get(index)?;
                effects::draw_effect_rows(
                    ui,
                    row,
                    effect_rows_id(edit, index),
                    style,
                    effect_editable(edit, layer),
                )
                .map(Action::Effect)
            });
            effect_action.or(layer_action)
        });
        if let Some(row_action) = row_action.inner {
            action = Some(Pick {
                session: edit.session,
                index,
                action: row_action,
            });
        }
    }
    ui.data_mut(|data| {
        if let Some(rename) = rename {
            data.insert_temp(rename_id, rename);
        }
    });
    action
}

fn draw_row(
    ui: &mut Ui,
    edit: &PixelEdit,
    entry: &LayerRow,
    row: Rect,
    active: bool,
    rename: Option<&mut Rename>,
    draft: bool,
) -> Option<Action> {
    let index = entry.index;
    let layer = edit.pi.layers.get(index)?;
    let id = list_id(edit).with(index);
    let label = if draft {
        draft_name(layer)
    } else {
        layer_label(index, &layer.name)
    };
    let painter = ui.painter().with_clip_rect(row);
    if active {
        painter.rect_filled(row, 0.0, Tokens::selected_row());
    } else if ui.rect_contains_pointer(row) {
        painter.rect_filled(row, 0.0, Tokens::hovered_row());
    }
    painter.hline(
        row.x_range(),
        row.bottom() - 0.5,
        Stroke::new(1.0, Tokens::border()),
    );

    let icon_at =
        |x| Rect::from_center_size(pos2(row.left() + x, row.center().y), vec2(20.0, 20.0));
    let eye = icon_at(12.0);
    let eye_label = tr("pixel.layer.visible_tip");
    let editable = !edit.bitmap_components_locked();
    let eye_button = ui
        .add_enabled_ui(editable, |ui| {
            ui.interact(eye, id.with("eye"), Sense::click())
                .rich_tip(&eye_label)
        })
        .inner;
    eye_button.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Checkbox,
            eye_button.enabled(),
            layer.visible,
            &eye_label,
        )
    });
    crate::theme::paint_icon_button(&painter, eye, eye_button.hovered(), false);
    let ink = |on| {
        if on {
            Tokens::icon()
        } else {
            Tokens::icon_off()
        }
    };
    let visibility = if layer.visible {
        LayerIcon::Shown
    } else {
        LayerIcon::Hidden
    };
    draw_icon(&painter, eye.shrink(2.0), visibility, ink(layer.visible));
    if layer.locked || layer.clip {
        let marker = if layer.locked {
            LayerIcon::Locked
        } else {
            LayerIcon::Clip
        };
        draw_icon(&painter, icon_at(32.0).shrink(2.0), marker, Tokens::icon());
    }

    let badge = (entry.has_effects && row.width() >= 24.0).then(|| icon_at(row.width() - 12.0));
    let content_right = badge.map_or(row.right(), |badge| badge.left());
    let tile = Rect::from_min_size(row.left_top() + vec2(44.0, 4.0), vec2(THUMB, THUMB));
    let content = Rect::from_min_max(
        pos2(tile.left().min(content_right), row.top()),
        pos2(content_right, row.bottom()),
    );
    let button = ui.interact(content, id, Sense::click()).rich_tip(&label);
    button.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            active,
            &label,
        )
    });
    if active || button.has_focus() || eye_button.has_focus() {
        painter.rect_stroke(
            row,
            0.0,
            Stroke::new(1.0, Tokens::selected_row_line()),
            StrokeKind::Inside,
        );
    }

    let view = edit.view.borrow();
    let thumbs = view.thumbs.pics.get(index);
    let mask_active = active && edit.target == MaskTarget::LayerMask;
    if layer.adjust.is_some() {
        painter.rect_filled(tile, 0.0, Tokens::field());
        draw_icon(
            &painter,
            tile.shrink(6.0),
            LayerIcon::Adjustment,
            ink(layer.visible),
        );
    } else {
        super::before_after::checkerboard(&painter, tile);
        if let Some((pixels, _)) = thumbs {
            draw_thumb(&painter, tile, pixels, layer.visible);
        }
    }
    outline_thumb(&painter, tile, active && !mask_active);
    let mut text_left = tile.right() + 5.0;
    let mut action = eye_button.clicked().then_some(Action::Visibility);
    let mut menu_target = button.clone();
    if layer.mask.is_some() {
        let mask_tile = tile.translate(vec2(THUMB + 6.0, 0.0));
        painter.rect_filled(mask_tile, 0.0, Tokens::field());
        if let Some((_, Some(texture))) = thumbs {
            draw_thumb(&painter, mask_tile, texture, layer.mask_properties.enabled);
        }
        let mask_label = tr("pixel.mask.edit");
        let mask_button = ui
            .interact(
                mask_tile.intersect(content),
                id.with("mask"),
                Sense::click(),
            )
            .rich_tip(&mask_label);
        mask_button.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::SelectableLabel,
                ui.is_enabled(),
                mask_active,
                &mask_label,
            )
        });
        outline_thumb(&painter, mask_tile, mask_active || mask_button.has_focus());
        if mask_button.clicked() {
            action = Some(Action::Select {
                mask: true,
                use_alpha: false,
            });
        }
        menu_target = menu_target.union(mask_button);
        text_left = mask_tile.right() + 5.0;
    }
    drop(view);

    let text_right = content_right - 3.0;
    if let Some(badge) = badge {
        effects::toggle_effect_rows(ui, badge, effect_rows_id(edit, index));
    }
    let name = Rect::from_min_max(
        pos2(text_left.min(text_right), row.top() + 3.0),
        pos2(text_right, row.bottom() - 3.0),
    );
    if let Some(rename) = rename.filter(|_| name.width() > 0.0) {
        let field = ui.put(
            name,
            egui::TextEdit::singleline(&mut rename.text)
                .id(id.with("name"))
                .desired_width(name.width()),
        );
        if rename.focus {
            field.request_focus();
            rename.focus = false;
        } else if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            field.surrender_focus();
            action = Some(Action::Rename(layer.name.clone()));
        } else if !field.has_focus() || ui.input(|input| input.key_pressed(egui::Key::Enter)) {
            field.surrender_focus();
            action = Some(Action::Rename(rename.text.trim().to_owned()));
        }
    } else {
        painter.with_clip_rect(name).text(
            pos2(text_left, name.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(13.0),
            if layer.visible {
                Tokens::text()
            } else {
                Tokens::text_dim()
            },
        );
        if action.is_none() && button.clicked() {
            let pointer = button.interact_pointer_pos();
            let use_alpha = ui.input(|input| {
                input.modifiers.command && !input.modifiers.shift && !input.modifiers.alt
            }) && pointer.is_some_and(|pos| tile.contains(pos));
            if !draft
                && editable
                && button.double_clicked()
                && pointer.is_some_and(|pos| name.contains(pos))
            {
                action = Some(Action::StartRename);
            } else {
                action = Some(Action::Select {
                    mask: false,
                    use_alpha,
                });
            }
        }
    }
    if draft {
        action
    } else {
        menu::show(&menu_target, edit, index)
            .map(Action::Menu)
            .or(action)
    }
}

fn draw_thumb(painter: &egui::Painter, tile: Rect, texture: &egui::TextureHandle, visible: bool) {
    let [w, h] = texture.size();
    let size = vec2(w as f32, h as f32) * (tile.width() / w.max(h).max(1) as f32);
    painter.image(
        texture.id(),
        Rect::from_center_size(tile.center(), size),
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        if visible {
            Color32::WHITE
        } else {
            Color32::from_white_alpha(100)
        },
    );
}

fn outline_thumb(painter: &egui::Painter, tile: Rect, active: bool) {
    let stroke = if active {
        Stroke::new(2.0, Tokens::ACCENT)
    } else {
        Stroke::new(1.0, Tokens::border())
    };
    painter.rect_stroke(tile, 0.0, stroke, StrokeKind::Inside);
}

pub(super) fn apply(ctx: &Context, app: &mut App, pick: Pick) {
    if app.bitmap_free_transform_active() {
        return;
    }
    let Some(edit) = app
        .pixel_edit
        .as_deref_mut()
        .filter(|edit| edit.session == pick.session)
    else {
        return;
    };
    let Some(layer) = edit.pi.layers.get(pick.index) else {
        return;
    };
    if edit.bitmap_components_locked()
        && !matches!(
            pick.action,
            Action::Select { .. }
                | Action::Effect(effects::EffectRowAction::Select)
                | Action::Menu(menu::Action::Properties)
        )
    {
        return;
    }
    if matches!(
        pick.action,
        Action::Effect(
            effects::EffectRowAction::Edit(_) | effects::EffectRowAction::Visibility { .. }
        )
    ) && !effect_editable(edit, layer)
    {
        return;
    }
    let rename_id = list_id(edit).with("rename");
    match pick.action {
        Action::Effect(effects::EffectRowAction::Visibility { effect, shown }) => {
            effects::set_pixel_layer_effect_visible(app, ctx, pick.index, effect, shown);
            return;
        }
        Action::Visibility | Action::Menu(menu::Action::Visibility) => {
            edit.apply_all(true, |picture| {
                let layer = picture.layers.get_mut(pick.index)?;
                layer.visible = !layer.visible;
                Some([0, 0, picture.width(), picture.height()])
            });
            ctx.request_repaint();
            return;
        }
        Action::Rename(name) => {
            ctx.data_mut(|data| data.remove::<Rename>(rename_id));
            if name != layer.name && !name.is_empty() {
                edit.apply_all(false, |picture| {
                    picture.layers.get_mut(pick.index)?.name = name;
                    Some([0, 0, 0, 0])
                });
            }
            return;
        }
        _ => {}
    }
    let mut index = pick.index;
    if let Some(typing) = edit.text_edit.filter(|typing| typing.layer != index) {
        let count = edit.pi.layers.len();
        edit.end_text();
        if edit.pi.layers.len() < count && typing.layer < index {
            index -= 1;
        }
    }
    let changed_layer = index != edit.pi.active;
    if changed_layer {
        // Picking a component swaps the active pixel buffer and leaves the composited pixels intact.
        edit.pi.set_active(index);
        edit.placement = Default::default();
        edit.placed_for = None;
        edit.preview = None;
        edit.move_memory = None;
        edit.bump();
        edit.view.borrow_mut().full = true;
    }
    let Some(layer) = edit.pi.layers.get(index) else {
        return;
    };
    let has_mask = layer.mask.is_some();
    match pick.action {
        Action::Select { mask, use_alpha } => {
            edit.set_edit_layer_mask(mask && has_mask && edit.target != MaskTarget::QuickMask);
            if use_alpha {
                edit.set_selection(
                    edit.pi
                        .layer_pixels(index)
                        .map(|pixels| channel_mask(pixels, 3)),
                );
            }
        }
        Action::Effect(action) => {
            edit.set_edit_layer_mask(false);
            properties::select_component(ctx, app);
            if let effects::EffectRowAction::Edit(effect) = action {
                effects::open_pixel_layer_style(app, ctx, effect);
            }
            return;
        }
        Action::StartRename | Action::Menu(menu::Action::Rename) => {
            ctx.data_mut(|data| {
                data.insert_temp(
                    rename_id,
                    Rename {
                        index,
                        text: layer.name.clone(),
                        focus: true,
                    },
                )
            });
            edit.set_edit_layer_mask(false);
        }
        Action::Menu(action) => {
            edit.set_edit_layer_mask(false);
            menu::run(edit, action);
        }
        _ => return,
    }
    properties::select_component(ctx, app);
    ctx.request_repaint();
}

pub(super) fn can_delete(edit: &PixelEdit) -> bool {
    menu::Action::Delete.enabled(edit, edit.pi.active)
}

pub(super) fn can_add(edit: &PixelEdit) -> bool {
    menu::Action::New.enabled(edit, edit.pi.active)
}

pub(super) fn add(edit: &mut PixelEdit) {
    menu::run(edit, menu::Action::New);
}

pub(super) fn delete_active(edit: &mut PixelEdit) {
    menu::run(edit, menu::Action::Delete);
}

fn refresh_layer_thumbnails(ui: &Ui, edit: &PixelEdit) {
    const INTERVAL: f64 = 0.5;
    let now = ui.input(|i| i.time);
    let count = edit.pi.layers.len();
    let mut view = edit.view.borrow_mut();
    let thumbnails = &mut view.thumbs;
    let structure_changed = thumbnails.pics.len() != count
        || thumbnails
            .pics
            .iter()
            .zip(&edit.pi.layers)
            .any(|((_, mask), layer)| mask.is_some() != layer.mask.is_some());
    if !structure_changed {
        if !thumbnails.stale || edit.stroke.is_some() {
            return;
        }
        let wait = INTERVAL - (now - thumbnails.made_at);
        if wait > 0.0 {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(wait));
            return;
        }
    }
    let side = (THUMB * ui.ctx().pixels_per_point()).round() as u32;
    let texture = |name, image: image::RgbaImage| {
        let size = [image.width() as usize, image.height() as usize];
        let pixels = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
        ui.ctx()
            .load_texture(name, pixels, egui::TextureOptions::LINEAR)
    };
    thumbnails.pics = edit
        .pi
        .layers
        .iter()
        .enumerate()
        .map(|(index, layer)| {
            let pixels = edit.pi.layer_pixels(index).map_or_else(
                || image::RgbaImage::new(1, 1),
                |img| sampled_thumbnail(img.dimensions(), side, |x, y| *img.get_pixel(x, y)),
            );
            let mask = layer.mask.as_ref().map(|mask| {
                let image = sampled_thumbnail(mask.dimensions(), side, |x, y| {
                    let value = mask.get_pixel(x, y)[0];
                    image::Rgba([value, value, value, 255])
                });
                texture("bitmap_layer_mask", image)
            });
            (texture("bitmap_layer", pixels), mask)
        })
        .collect();
    thumbnails.stale = false;
    thumbnails.made_at = now;
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GrayImage, Luma, Rgba, RgbaImage};

    #[test]
    fn bitmap_component_effect_eye_keeps_the_active_mask_and_saves_the_disabled_effect() {
        let mut app = App::headless();
        let ctx = egui::Context::default();
        app.open_bitmap_editor();
        let original = Rgba([210, 35, 23, 255]);
        let overlaid = Rgba([15, 19, 217, 255]);
        assert!(app.insert_bitmap_picture(RgbaImage::from_pixel(4, 4, original), None));
        let id = app.selection[0];
        assert!(app.open_bitmap_pixel_target(id));
        let edit = app.pixel_edit.as_deref_mut().expect("bitmap session");
        edit.open_bitmap_contents();
        let color = [overlaid[0], overlaid[1], overlaid[2]];
        let effect = effects::Effect::ColorOverlay;
        assert!(edit.apply_all(true, |picture| {
            picture.add_layer("Top");
            picture.layers.get_mut(picture.active)?.mask =
                Some(GrayImage::from_pixel(4, 4, Luma([255])));
            let style = picture
                .layers
                .first_mut()?
                .style
                .get_or_insert_with(Default::default);
            style.color_overlay.on = true;
            style.color_overlay.opacity = 1.0;
            style.color_overlay.color = color;
            Some([0, 0, 4, 4])
        }));
        edit.set_edit_layer_mask(true);
        assert_eq!(edit.target, MaskTarget::LayerMask);
        assert_eq!(*edit.pi.composite().get_pixel(0, 0), overlaid);
        let revision = app.engine.revision();
        let session = app.pixel_edit.as_deref().expect("bitmap session").session;

        apply(
            &ctx,
            &mut app,
            Pick {
                session,
                index: 0,
                action: Action::Effect(effects::EffectRowAction::Visibility {
                    effect: Some(effect),
                    shown: false,
                }),
            },
        );
        assert!(effects::style_holds_focus(&app, &ctx));
        effects::show_style(&mut app, &ctx);
        assert!(!effects::style_holds_focus(&app, &ctx));
        assert_eq!(app.engine.revision(), revision);

        let edit = app.pixel_edit.as_deref_mut().expect("same bitmap session");
        assert_eq!(edit.pi.active, 1);
        assert_eq!(edit.target, MaskTarget::LayerMask);
        let listed = effects::pixel_layer_effects(&edit.pi.layers[0]).expect("disabled effect row");
        assert!(listed.shown);
        assert_eq!(listed.items, vec![(effect, false)]);
        assert_eq!(*edit.pi.composite().get_pixel(0, 0), original);
        edit.undo();
        assert_eq!(edit.pi.active, 1);
        assert_eq!(edit.target, MaskTarget::LayerMask);
        assert_eq!(*edit.pi.composite().get_pixel(0, 0), overlaid);
        edit.redo();
        assert_eq!(edit.pi.active, 1);
        assert_eq!(edit.target, MaskTarget::LayerMask);
        assert_eq!(*edit.pi.composite().get_pixel(0, 0), original);

        app.finish_pixel_edit_now();
        let shape = app.doc().find_shape(id).expect("saved bitmap picture");
        let tracedraw_core::ShapeKind::Bitmap { png, .. } = &shape.kind else {
            panic!("saved bitmap picture should have pixel data");
        };
        let (_, data) = shape
            .data
            .iter()
            .find(|(key, _)| key == crate::pixel_keep::DATA_KEY)
            .expect("saved bitmap components");
        let (layers, active) = crate::pixel_keep::load(data, png).expect("saved components reload");
        assert_eq!(active, 1);
        let listed = effects::pixel_layer_effects(&layers[0]).expect("reopened disabled effect");
        assert_eq!(listed.items, vec![(effect, false)]);
        assert_eq!(
            layers[0]
                .style
                .expect("retained parameters")
                .color_overlay
                .color,
            color
        );
    }
}
