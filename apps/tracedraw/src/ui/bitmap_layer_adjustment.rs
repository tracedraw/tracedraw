//! Non-destructive page and component adjustments in the standalone bitmap workspace.

use super::bitmap_layer_actions;
use super::bitmap_layer_footer_effects::selection_mask;
use super::bitmap_layers;
use super::btn_icons::Ib;
use crate::app::{App, EditorKind};
use crate::bitmap_layer_appearance as appearance;
use crate::fx;
use crate::i18n::tr;
use crate::pixel_edit::PixelTool;
use crate::pixel_edit_app::PixelEdit;
use egui::{Context, Id, Ui};
use image::{Rgba, RgbaImage};
use tracedraw_core::live::{Effect, Lens};
use tracedraw_core::{BitmapEffect, Command, LayerId, PageId, Shape, ShapeId, ShapeKind};
use tracedraw_render::color_lookup as lookup;

const ADJUSTMENTS: &[&str] = &[
    "brightness_contrast_intensity",
    "contrast_enhancement",
    "tone_curve",
    "bitmap_exposure",
    "bitmap_vibrance",
    "hue_saturation_lightness",
    "color_balance",
    "desaturate",
    "photo_filter",
    "channel_mixer",
    "invert_colors",
    "posterize",
    "bitmap_threshold",
    "gradient_map",
    "selective_color",
    lookup::EFFECT_ID,
];
const DIALOG: &str = "bitmap_adjustment_layer_dialog";

#[derive(Clone)]
struct Dialog {
    drawing: u64,
    page: PageId,
    effect: BitmapEffect,
}

fn ready(app: &App) -> bool {
    app.editor == EditorKind::Bitmap && !app.bitmap_free_transform_active()
}

pub(super) fn enabled(app: &App) -> bool {
    active_layer(app).is_some()
}

fn active_layer(app: &App) -> Option<LayerId> {
    let id = app.active_layer()?;
    let layer = app.doc().layer(id).ok()?;
    (ready(app) && layer.visible && !layer.locked).then_some(id)
}

fn effect(shape: &Shape) -> Option<&BitmapEffect> {
    if !tracedraw_render::is_bitmap_adjustment(shape) {
        return None;
    }
    shape.effects.iter().find_map(|effect| match effect {
        Effect::Lens(Lens::Effects { effects }) => effects.first(),
        _ => None,
    })
}

pub(super) fn adjustment_label(id: &str) -> String {
    match id {
        "bitmap_exposure" => tr("fxp.exposure"),
        "bitmap_vibrance" => tr("fxp.vibrance"),
        "bitmap_threshold" => tr("fxp.threshold"),
        lookup::EFFECT_ID => tr("bitmap.layers.color_lookup"),
        _ => tr(&format!("fx.{id}")),
    }
}

pub(super) fn component_effect(edit: &PixelEdit) -> Option<&BitmapEffect> {
    edit.pi.layers.get(edit.pi.active)?.adjust.as_ref()
}

/// Edit the active adjustment inside a picture. Keep one undo step per
/// pointer gesture and invalidate the live composition on every value change.
pub(super) fn component_settings(ui: &mut Ui, edit: &mut PixelEdit, editable: bool) {
    let Some(effect) = component_effect(edit) else {
        return;
    };
    let mut draft = effect.clone();
    let scope = ui.make_persistent_id((edit.session, edit.pi.active));
    let curve_id = format!("bitmap_component_adjustment_{}", scope.value());
    ui.push_id(scope, |ui| {
        ui.add_enabled_ui(editable, |ui| settings(ui, &curve_id, &mut draft));
    });
    let changed = editable && draft.params != effect.params;
    let (pressed, down, released) = ui.input(|input| {
        (
            input.pointer.primary_pressed(),
            input.pointer.primary_down(),
            input.pointer.primary_released(),
        )
    });
    let gesture = scope.with("editing_adjustment");
    let was_dragging = ui
        .data(|data| data.get_temp::<bool>(gesture))
        .unwrap_or(false);
    let dragging = was_dragging && !pressed && (down || released);
    let keep_dragging = editable && down && (changed || dragging);
    if keep_dragging != was_dragging {
        ui.data_mut(|data| data.insert_temp(gesture, keep_dragging));
    }
    if changed {
        if dragging {
            edit.bump();
        } else {
            edit.remember();
        }
        let index = edit.pi.active;
        if let Some(layer) = edit.pi.layers.get_mut(index) {
            layer.adjust = Some(draft);
        }
        edit.view.borrow_mut().full = true;
        ui.ctx().request_repaint();
    }
}

pub(super) fn settings(ui: &mut Ui, curve_id: &str, effect: &mut BitmapEffect) {
    let Some(spec) = fx::bitmap_adjustment_spec(&effect.id) else {
        return;
    };
    if spec.id == "tone_curve" {
        super::effect_dialog::tone_curve_compact(ui, curve_id, &mut effect.params, None);
    }
    for param in spec.params {
        super::effect_dialog::param_stacked(ui, param, &mut effect.params, None);
    }
}

pub(super) fn items(app: &mut App, ui: &mut Ui) {
    let enabled = active_layer(app).is_some();
    for id in ADJUSTMENTS {
        if super::menus::item_label_keyed(ui, id, &adjustment_label(id), "", enabled) {
            let adjustment = fx::new_effect(id);
            if *id == lookup::EFFECT_ID {
                choose_lookup(app, None);
            } else if has_options(&adjustment) {
                open(app, ui.ctx(), adjustment);
            } else {
                insert(app, adjustment, None);
            }
            ui.close();
        }
    }
}

pub(super) fn has_settings(shape: &Shape) -> bool {
    effect(shape).is_some_and(|effect| effect.id == lookup::EFFECT_ID || has_options(effect))
}

pub(super) fn has_options(effect: &BitmapEffect) -> bool {
    effect.id == "tone_curve"
        || fx::bitmap_adjustment_spec(&effect.id).is_some_and(|s| !s.params.is_empty())
}

/// Show the selected page adjustment in the Properties panel.
pub(super) fn properties(ui: &mut Ui, app: &mut App, id: ShapeId) -> bool {
    let Some(effect) = app.doc().find_shape(id).and_then(effect) else {
        return false;
    };
    let editable = editable_effect(app, id).is_some();
    if effect.id == lookup::EFFECT_ID {
        if ui
            .add_enabled(editable, Ib::new("bitmap.properties.edit"))
            .clicked()
        {
            choose_lookup(app, Some(id));
        }
    } else if has_options(effect) {
        let (pressed, down, released, cancel) = ui.input(|input| {
            (
                input.pointer.primary_pressed(),
                input.pointer.primary_down(),
                input.pointer.primary_released(),
                input.key_pressed(egui::Key::Escape),
            )
        });
        let previous = (editable && !pressed)
            .then(|| appearance::adjustment_draft(ui.ctx(), app, id))
            .flatten();
        let was_dragging = previous.is_some();
        if cancel && was_dragging {
            ui.ctx().stop_dragging();
        }
        let mut draft = previous.unwrap_or_else(|| effect.clone());
        let scope = ui.make_persistent_id((app.engine.instance(), id, &effect.id));
        let curve_id = format!("bitmap_page_adjustment_{}", scope.value());
        ui.push_id(scope, |ui| {
            ui.add_enabled_ui(editable, |ui| settings(ui, &curve_id, &mut draft));
        });
        let changed = editable && !cancel && draft != *effect;
        if changed && down {
            appearance::stage_adjustment_preview(ui.ctx(), app, Some((id, draft)));
        } else {
            appearance::stage_adjustment_preview(ui.ctx(), app, None);
            if changed && (released || !was_dragging) {
                replace_effect(app, id, draft);
            }
        }
    }
    true
}

fn choose_lookup(app: &mut App, target: Option<ShapeId>) {
    let drawing = (app.engine.instance(), app.page);
    let title = adjustment_label(lookup::EFFECT_ID);
    crate::files::Dialog::new()
        .set_title(title.clone())
        .add_filter(title, &["cube"])
        .pick_file(app, move |app, path| {
            if !ready(app) || drawing != (app.engine.instance(), app.page) {
                return;
            }
            let bytes = crate::files::head(&path, lookup::MAX_CUBE_BYTES + 1);
            let Ok(data) = lookup::encode_cube(&bytes) else {
                app.status = tr("bitmap.layers.color_lookup_invalid");
                return;
            };
            if let Some(id) = target {
                replace_lookup(app, id, data);
            } else {
                insert(app, fx::new_effect(lookup::EFFECT_ID), Some(data));
            }
        });
}

fn replace_lookup(app: &mut App, id: ShapeId, lookup_data: String) {
    if !editable_effect(app, id).is_some_and(|effect| effect.id == lookup::EFFECT_ID) {
        return;
    }
    let Some(shape) = app.doc().find_shape(id) else {
        return;
    };
    let mut data = shape.data.clone();
    if let Some((_, current)) = data.iter_mut().find(|(key, _)| key == lookup::DATA_KEY) {
        if *current == lookup_data {
            return;
        }
        *current = lookup_data;
    } else {
        data.push((lookup::DATA_KEY.into(), lookup_data));
    }
    app.run(Command::SetObjectData { shape: id, data });
}

fn editable_effect(app: &App, id: ShapeId) -> Option<&BitmapEffect> {
    if !ready(app) {
        return None;
    }
    let (_, shape) = bitmap_layer_actions::editable(app, id)?;
    effect(shape)
}

fn open(app: &App, ctx: &Context, effect: BitmapEffect) {
    ctx.data_mut(|data| {
        data.insert_temp(
            Id::new(DIALOG),
            Dialog {
                drawing: app.engine.instance(),
                page: app.page,
                effect,
            },
        );
    });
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
    if !ready(app) || dialog.drawing != app.engine.instance() || dialog.page != app.page {
        return;
    }
    let Some(spec) = fx::bitmap_adjustment_spec(&dialog.effect.id) else {
        return;
    };
    let modal = egui::Modal::new(id).show(ctx, |ui| {
        ui.set_width(310.0);
        ui.heading(adjustment_label(spec.id));
        egui::ScrollArea::vertical()
            .max_height((ctx.content_rect().height() - 130.0).max(60.0))
            .show(ui, |ui| settings(ui, DIALOG, &mut dialog.effect));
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
        insert(app, dialog.effect, None);
        ctx.request_repaint();
    } else if !cancel && !modal.should_close() {
        ctx.data_mut(|data| data.insert_temp(id, dialog));
    }
}

fn replace_effect(app: &mut App, id: ShapeId, effect: BitmapEffect) -> bool {
    if editable_effect(app, id).is_none_or(|old| old == &effect) {
        return false;
    }
    let Some(command) = app
        .doc()
        .find_shape(id)
        .and_then(|shape| appearance::adjustment_command(shape, effect))
    else {
        return false;
    };
    let revision = app.engine.revision();
    app.run(command);
    app.engine.revision() != revision
}

fn insert(app: &mut App, effect: BitmapEffect, lookup_data: Option<String>) -> Option<ShapeId> {
    let layer = active_layer(app)?;
    let rect = app.page_rect();
    let (width, height, _) = app.bitmap_resolution(rect);
    let pixels = selection_mask(app, width, height).map_or_else(
        || RgbaImage::from_pixel(1, 1, Rgba([255; 4])),
        |mask| {
            RgbaImage::from_fn(width, height, |x, y| {
                Rgba([255, 255, 255, mask.get_pixel(x, y)[0]])
            })
        },
    );
    let png = crate::bitmap_fx::encode(&pixels)?;
    let id = app.engine.new_shape_id();
    let mut shape = Shape::new(
        id,
        ShapeKind::Bitmap {
            rect,
            width_px: pixels.width(),
            height_px: pixels.height(),
            png: png.into(),
            fx: None,
        },
    );
    shape.stroke = None;
    shape.name = Some(adjustment_label(&effect.id));
    shape
        .data
        .push((tracedraw_render::BITMAP_ADJUSTMENT_KEY.into(), "1".into()));
    if let Some(data) = lookup_data {
        shape.data.push((lookup::DATA_KEY.into(), data));
    }
    shape.effects.push(Effect::Lens(Lens::Effects {
        effects: vec![effect],
    }));
    let mut added = false;
    bitmap_layers::change_stack(app, |app, active| {
        let anchor = super::bitmap_layer_folders::selected_folder(app)
            .or(active)
            .or_else(|| app.selection.last().copied());
        added = bitmap_layer_actions::insert(app, layer, shape, anchor, false).is_some();
        if added {
            None
        } else {
            active
        }
    });
    if added {
        app.set_bitmap_pixel_tool(PixelTool::Move);
    }
    added.then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitmap_layer_kind::{self, Kind};
    use image::{GrayImage, Luma};
    use tracedraw_core::engine::Engine;
    use tracedraw_core::{Point, Size};

    #[test]
    fn bitmap_mask_properties_add_an_inverted_adjustment_mask_in_one_step() {
        use crate::new_document::{self, NewDocState};
        use tracedraw_core::BitmapMaskProperties;

        let mut app = App::headless();
        let mut state = NewDocState::from_settings(&app.settings.new_document, "Bitmap".into());
        state.editor = EditorKind::Bitmap;
        state.bitmap_white_background = false;
        new_document::create(&mut app, &state);
        let id = insert(&mut app, fx::new_effect("invert_colors"), None).expect("adjustment layer");
        assert!(app.set_bitmap_adjustment_mask_present(id, false, false));
        assert_eq!(app.bitmap_picture_mask_properties(id), None);

        let check_mask = |app: &App| {
            assert_eq!(
                app.bitmap_picture_mask_properties(id),
                Some(BitmapMaskProperties::default())
            );
            let shape = app.doc().find_shape(id).expect("adjustment layer");
            let ShapeKind::Bitmap { png, .. } = &shape.kind else {
                panic!("expected the adjustment mask source");
            };
            let pixels = crate::bitmap_fx::decode(png).expect("adjustment mask PNG");
            assert_eq!(pixels.get_pixel(0, 0)[3], 0);
        };
        assert!(app.set_bitmap_adjustment_mask_present(id, true, true));
        check_mask(&app);
        app.undo();
        assert_eq!(app.bitmap_picture_mask_properties(id), None);
        app.redo();
        check_mask(&app);

        let mut saved = Vec::new();
        app.doc()
            .write_tdraw_version(&mut saved, tracedraw_core::document::TDRAW_FORMAT_VERSION)
            .expect("save adjustment mask");
        let document =
            tracedraw_core::Document::from_tdraw_bytes(&saved).expect("reopen adjustment");
        let mut reopened = App::headless();
        reopened.open_document(document, None);
        check_mask(&reopened);
    }

    #[test]
    fn bitmap_layer_adjustment_is_independent_and_its_parameters_are_undoable() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        assert!(
            app.insert_bitmap_picture(RgbaImage::from_pixel(8, 8, Rgba([70, 90, 120, 255])), None)
        );
        let picture = app.selection[0];
        let original = app.doc().find_shape(picture).unwrap().clone();
        let initial = fx::new_effect("gamma");
        let id = insert(&mut app, initial.clone(), None).expect("adjustment layer");
        assert_eq!(app.selection, vec![id]);
        assert!(app.bitmap_object_mode());
        assert_eq!(app.doc().find_shape(picture), Some(&original));
        let (layer, index) = app.doc().locate(id).unwrap();
        assert_eq!(app.doc().locate(picture).unwrap(), (layer, index - 1));
        assert!(bitmap_layer_kind::matches(
            app.doc().find_shape(id).unwrap(),
            Kind::Adjustment
        ));
        let mut revised = initial.clone();
        revised.params.insert("gamma".into(), 1.8);
        assert!(replace_effect(&mut app, id, revised.clone()));
        app.undo();
        assert_eq!(app.doc().find_shape(id).and_then(effect), Some(&initial));
        app.redo();
        assert_eq!(app.doc().find_shape(id).and_then(effect), Some(&revised));
        let bytes = serde_json::to_vec(app.doc()).unwrap();
        let restored = serde_json::from_slice(&bytes).unwrap();
        let engine = Engine::new(restored);
        assert_eq!(
            engine.document().find_shape(id).and_then(effect),
            Some(&revised)
        );
    }

    #[test]
    fn bitmap_layer_adjustment_uses_the_live_selection_at_its_page_position() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        app.run(Command::ResizePage {
            page: app.page,
            size: Size::new(10.0, 8.0),
        });
        let page = app.page_rect();
        let original = RgbaImage::from_pixel(8, 8, Rgba([70, 90, 120, 255]));
        assert!(app.insert_bitmap_picture(original.clone(), Some(Point::new(3.0, 5.0))));
        let picture = *app.selection.first().expect("selected picture");
        assert!(app.insert_bitmap_picture(original, Some(Point::new(8.0, 4.0))));
        let upper = *app.selection.first().expect("upper picture");
        assert!(app.open_bitmap_pixel_target(picture));

        let samples = {
            let edit = app.pixel_edit.as_mut().expect("live picture");
            let (width, height) = edit.pi.img.dimensions();
            edit.set_selection(Some(GrayImage::from_fn(width, height, |x, _| {
                Luma([if x < width / 2 { 96 } else { 255 }])
            })));
            [
                (edit.to_page(1.5, 3.5), 96),
                (edit.to_page(6.5, 3.5), 255),
                (Point::new(8.0, 4.0), 0),
            ]
        };

        let id = insert(&mut app, fx::new_effect("invert_colors"), None).expect("adjustment layer");
        let (layer, index) = app.doc().locate(id).expect("adjustment position");
        assert_eq!(
            app.doc().locate(picture).expect("picture position"),
            (layer, index - 1)
        );
        assert_eq!(
            app.doc().locate(upper).expect("upper picture position"),
            (layer, index + 1)
        );
        assert!(app.bitmap_object_mode());
        let shape = app.doc().find_shape(id).expect("adjustment layer");
        let ShapeKind::Bitmap { png, .. } = &shape.kind else {
            panic!("adjustment should have a bitmap mask");
        };
        let mask = crate::bitmap_fx::decode(png).expect("adjustment mask");
        assert_eq!(
            app.bitmap_picture_mask_properties(id),
            Some(Default::default())
        );
        for (point, alpha) in samples {
            let x = ((point.x - page.x0) / page.width() * f64::from(mask.width())) as u32;
            let y = ((page.y1 - point.y) / page.height() * f64::from(mask.height())) as u32;
            assert_eq!(mask.get_pixel(x, y)[3], alpha);
        }
        app.undo();
        assert!(app.doc().find_shape(id).is_none());
        assert_eq!(
            app.doc().locate(upper).expect("restored upper picture"),
            (layer, index)
        );
    }
}
