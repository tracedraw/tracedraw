//! Layer masks in the standalone bitmap workspace.

use super::bitmap_layer_properties as properties;
use super::bitmap_layers::{change_stack, selected_picture};
use super::btn_icons::IconUi;
use super::slider::{Settled, Slider};
use super::tips::{pair, RichTip};
use crate::app::{App, EditorKind};
use crate::bitmap_layer_locks::Lock;
use crate::i18n::tr;
use crate::pixel_edit_app::{MaskTarget, PixelEdit};
use egui::{Context, Id, Ui};
use tracedraw_core::{BitmapMaskProperties, ShapeId};

mod thumbnail;
pub(super) use thumbnail::{draw_thumbnail, thumbnail};

fn live_edit(app: &App) -> Option<&PixelEdit> {
    app.pixel_edit.as_deref().filter(|edit| edit.edits_pixels())
}

fn can_edit_mask(edit: &PixelEdit) -> bool {
    !edit.bitmap_components_locked()
        && edit.target != MaskTarget::QuickMask
        && edit
            .pi
            .layers
            .get(edit.pi.active)
            .is_some_and(|layer| !layer.locked)
}

fn adjustment(app: &App, id: ShapeId) -> bool {
    app.doc()
        .find_shape(id)
        .is_some_and(tracedraw_render::is_bitmap_adjustment)
}

fn unlocked(app: &App, id: ShapeId) -> bool {
    !app.bitmap_layer_is_locked(id, Lock::Pixels)
        && !app.bitmap_layer_is_locked(id, Lock::Transparency)
}

fn adjustment_target_id(app: &App) -> Id {
    Id::new((
        "bitmap_adjustment_mask_target",
        app.engine.instance(),
        app.page,
    ))
}

pub(super) fn clear_adjustment_target(ctx: &Context, app: &App) {
    ctx.data_mut(|data| data.remove::<ShapeId>(adjustment_target_id(app)));
}

pub(super) fn selected_adjustment(ctx: &Context, app: &App) -> Option<ShapeId> {
    let id: ShapeId = ctx.data(|data| data.get_temp(adjustment_target_id(app)))?;
    if selected_picture(app) == Some(id) && adjustment(app, id) {
        return app.bitmap_picture_mask_properties(id).map(|_| id);
    }
    clear_adjustment_target(ctx, app);
    None
}

pub(super) fn is_selected(ctx: &Context, app: &App, id: ShapeId) -> bool {
    live_edit(app).is_some_and(|edit| {
        edit.shape == id && edit.target == MaskTarget::LayerMask && edit.pi.layers.len() == 1
    }) || selected_adjustment(ctx, app) == Some(id)
}

pub(super) fn select(ctx: &Context, app: &mut App, id: ShapeId, toggle: bool) -> bool {
    if app.bitmap_free_transform_active() || !unlocked(app, id) {
        return false;
    }
    let Some(mut properties) = app.bitmap_picture_mask_properties(id) else {
        return false;
    };
    clear_adjustment_target(ctx, app);
    if adjustment(app, id) {
        change_stack(app, |app, _| {
            app.select(vec![id]);
            None
        });
        app.set_bitmap_pixel_tool(crate::pixel_edit::PixelTool::Move);
        ctx.data_mut(|data| data.insert_temp(adjustment_target_id(app), id));
    } else {
        if !app.open_bitmap_pixel_target(id) {
            return false;
        }
        let Some(edit) = app.pixel_edit.as_mut().filter(|edit| can_edit_mask(edit)) else {
            return false;
        };
        edit.set_edit_layer_mask(true);
    }
    if toggle {
        properties.enabled = !properties.enabled;
        app.set_bitmap_picture_mask_properties(id, properties);
    }
    true
}

pub(super) fn select_pixels(app: &mut App, id: ShapeId) {
    if let Some(edit) = app.pixel_edit.as_mut().filter(|edit| edit.shape == id) {
        if edit.target == MaskTarget::LayerMask {
            edit.set_edit_layer_mask(false);
        }
    }
}

fn can_add_mask(edit: &PixelEdit, component_selected: bool) -> bool {
    can_edit_mask(edit)
        && (!edit.edits_document_picture() || edit.pi.layers.len() == 1 || component_selected)
}

pub(super) fn enabled(ctx: &Context, app: &App) -> bool {
    if app.editor != EditorKind::Bitmap || app.bitmap_free_transform_active() {
        return false;
    }
    if let Some(edit) = live_edit(app) {
        return can_add_mask(edit, properties::component_selected(ctx, app));
    }
    selected_picture(app).is_some_and(|id| {
        unlocked(app, id)
            && (adjustment(app, id)
                || (app.can_edit_bitmap(id)
                    && !super::bitmap_layers::picture_has_contents(ctx, app, id)))
    })
}

pub(super) fn add_from_footer(ctx: &Context, app: &mut App, invert: bool) {
    if !enabled(ctx, app) {
        return;
    }
    if let Some(id) = selected_picture(app).filter(|&id| adjustment(app, id)) {
        if app.bitmap_picture_mask_properties(id).is_none() {
            app.set_bitmap_adjustment_mask_present(id, true, invert);
        }
        if select(ctx, app, id, false) {
            properties::clear_component(ctx, app);
            ctx.request_repaint();
        }
        return;
    }
    if !app.ensure_bitmap_pixel_target() {
        return;
    }
    let component_selected = properties::component_selected(ctx, app);
    let Some(edit) = app
        .pixel_edit
        .as_mut()
        .filter(|edit| can_add_mask(edit, component_selected))
    else {
        return;
    };
    add(edit, invert);
    if targeted(app) {
        properties::select_component(ctx, app);
        ctx.request_repaint();
    }
}

fn add(edit: &mut PixelEdit, invert: bool) {
    if edit
        .pi
        .layers
        .get(edit.pi.active)
        .is_some_and(|layer| layer.mask.is_some())
    {
        edit.set_edit_layer_mask(true);
        return;
    }
    if edit.apply_all(true, |picture| {
        if !picture.add_layer_mask() {
            return None;
        }
        if invert {
            picture.invert_layer_mask();
        }
        picture.sel = None;
        Some([0, 0, picture.width(), picture.height()])
    }) {
        edit.view.borrow_mut().thumbs.stale = true;
        edit.set_edit_layer_mask(true);
    }
}

pub(super) fn active_mask_edit(app: &App) -> Option<&PixelEdit> {
    live_edit(app)
        .filter(|edit| edit.target == MaskTarget::LayerMask && edit.target_mask().is_some())
}

pub(super) fn targeted(app: &App) -> bool {
    app.editor == EditorKind::Bitmap
        && !app.bitmap_free_transform_active()
        && active_mask_edit(app).is_some_and(can_edit_mask)
}

pub(super) fn delete(app: &mut App) {
    if !targeted(app) {
        return;
    }
    let Some(edit) = app.pixel_edit.as_mut() else {
        return;
    };
    if edit.apply_all(true, |picture| {
        picture
            .delete_layer_mask()
            .then(|| [0, 0, picture.width(), picture.height()])
    }) {
        edit.view.borrow_mut().thumbs.stale = true;
        edit.set_edit_layer_mask(false);
    }
}

pub(super) fn show_properties(ui: &mut Ui, app: &mut App) -> bool {
    let adjustment = selected_adjustment(ui.ctx(), app);
    let mask_edit = active_mask_edit(app);
    let values = adjustment
        .and_then(|id| app.bitmap_picture_mask_properties(id))
        .or_else(|| mask_edit.and_then(PixelEdit::bitmap_mask_properties));
    let Some(mut values) = values else {
        return false;
    };
    let before = values;
    let scope = adjustment
        .map(Id::new)
        .or_else(|| live_edit(app).map(|edit| Id::new((edit.session, edit.pi.active))));
    let editable = !app.bitmap_free_transform_active()
        && adjustment.map_or_else(
            || mask_edit.is_some_and(can_edit_mask),
            |id| unlocked(app, id),
        );
    let can_apply = adjustment.is_none()
        && mask_edit
            .and_then(|edit| edit.pi.layers.get(edit.pi.active))
            .is_some_and(|layer| layer.adjust.is_none());
    let mut remove = false;
    let mut apply = false;
    ui.push_id(scope, |ui| {
        ui.add_enabled_ui(editable, |ui| {
            ui.checkbox(&mut values.enabled, tr("bitmap.properties.mask_enabled"));
            let mut density = f32::from(values.density);
            let mut feather = f32::from(values.feather);
            if slider(ui, &mut density, 100.0, "fxp.density", " %", false) {
                values.density = density.round() as u8;
            }
            if slider(
                ui,
                &mut feather,
                f32::from(BitmapMaskProperties::MAX_FEATHER),
                "pixel.sel.feather",
                " px",
                true,
            ) {
                values.feather = feather.round() as u16;
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .ibutton("pixel.mask.invert")
                    .rich_tip_with(|| pair("pixel.mask.invert", "pixel.mask.invert_tip"))
                    .clicked()
                {
                    values.inverted = !values.inverted;
                }
                if can_apply {
                    apply = ui
                        .ibutton("pixel.mask.apply")
                        .rich_tip_with(|| pair("pixel.mask.apply", "pixel.mask.apply_tip"))
                        .clicked();
                }
                remove = ui
                    .ibutton("pixel.mask.delete")
                    .rich_tip_with(|| pair("pixel.mask.delete", "pixel.mask.delete_tip"))
                    .clicked();
            });
        });
    });
    if remove {
        delete_target(ui.ctx(), app);
    } else if apply {
        apply_mask(app);
    } else if values != before {
        if let Some(id) = adjustment {
            app.set_bitmap_picture_mask_properties(id, values);
        } else if let Some(edit) = app.pixel_edit.as_mut() {
            edit.set_bitmap_mask_properties(values);
        }
    }
    true
}

fn slider(
    ui: &mut Ui,
    value: &mut f32,
    max: f32,
    label: &str,
    suffix: &str,
    feather: bool,
) -> bool {
    let id = ui.make_persistent_id(label);
    let staged = ui.data(|data| data.get_temp::<f32>(id));
    let mut draft = staged.unwrap_or(*value);
    let response = ui.add(
        Slider::new(&mut draft, 0.0..=max)
            .label(tr(label))
            .suffix(suffix)
            .integer()
            .ticks(false)
            .logarithmic(feather)
            .width((ui.available_width() - super::field::DEFAULT_WIDTH - 6.0).max(32.0)),
    );
    if response.is_pointer_button_down_on() {
        ui.data_mut(|data| data.insert_temp(id, draft));
        return false;
    }
    ui.data_mut(|data| data.remove::<f32>(id));
    if (response.settled() || staged.is_some() && ui.input(|i| i.pointer.primary_released()))
        && draft != *value
    {
        *value = draft;
        return true;
    }
    false
}

pub(super) fn delete_target(ctx: &Context, app: &mut App) {
    if let Some(id) = selected_adjustment(ctx, app) {
        if app.set_bitmap_adjustment_mask_present(id, false, false) {
            clear_adjustment_target(ctx, app);
        }
    } else {
        delete(app);
    }
}

fn apply_mask(app: &mut App) {
    if !targeted(app) {
        return;
    }
    let Some(edit) = app
        .pixel_edit
        .as_mut()
        .filter(|edit| !edit.pi.active_locked())
    else {
        return;
    };
    if edit.apply_all(true, |picture| {
        picture
            .apply_bitmap_layer_mask()
            .then(|| [0, 0, picture.width(), picture.height()])
    }) {
        edit.view.borrow_mut().thumbs.stale = true;
        edit.set_edit_layer_mask(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitmap_layer_locks;
    use crate::ui::pixel_cmds::PixelCmd;
    use image::{GrayImage, Luma, Rgba, RgbaImage};
    use tracedraw_core::{ShapeId, ShapeKind};

    const INK: Rgba<u8> = Rgba([60, 40, 180, 255]);

    fn picture() -> (App, ShapeId) {
        let mut app = App::headless();
        app.open_bitmap_editor();
        assert!(app.insert_bitmap_picture(RgbaImage::from_pixel(3, 2, INK), None));
        let id = selected_picture(&app).expect("selected picture");
        (app, id)
    }

    fn mask(app: &App) -> Option<&GrayImage> {
        let edit = live_edit(app)?;
        edit.pi.layers.get(edit.pi.active)?.mask.as_ref()
    }

    #[test]
    fn footer_mask_opens_the_selected_picture_and_respects_locks() {
        let ctx = Context::default();
        let (mut app, id) = picture();
        assert!(app.bitmap_object_mode());
        for lock in [Lock::Pixels, Lock::Transparency, Lock::All] {
            assert!(bitmap_layer_locks::set(&mut app, id, lock, true));
            assert!(!enabled(&ctx, &app));
            add_from_footer(&ctx, &mut app, false);
            assert!(app.bitmap_object_mode());
            assert!(bitmap_layer_locks::set(&mut app, id, lock, false));
            app.select(vec![id]);
        }
        assert!(bitmap_layer_locks::set(&mut app, id, Lock::Position, true));
        assert!(enabled(&ctx, &app));
        add_from_footer(&ctx, &mut app, false);
        assert_eq!(mask(&app), Some(&GrayImage::from_pixel(3, 2, Luma([255]))));
        assert!(targeted(&app));
    }

    #[test]
    fn footer_mask_requires_a_component_in_a_composite_picture() {
        let ctx = Context::default();
        let (mut app, id) = picture();
        assert!(app.open_bitmap_pixel_target(id));
        let edit = app.pixel_edit.as_mut().expect("open picture");
        assert!(edit.apply_all(true, |pi| {
            pi.insert_layer("Overlay", RgbaImage::from_pixel(3, 2, INK));
            Some([0, 0, 3, 2])
        }));
        assert!(!enabled(&ctx, &app));
        add_from_footer(&ctx, &mut app, false);
        assert!(mask(&app).is_none());

        properties::select_component(&ctx, &app);
        assert!(enabled(&ctx, &app));
        add_from_footer(&ctx, &mut app, true);
        let hidden = GrayImage::from_pixel(3, 2, Luma([0]));
        assert_eq!(mask(&app), Some(&hidden));

        app.finish_bitmap_workspace_edit();
        app.bitmap_kept.clear();
        app.select(vec![id]);
        assert!(!enabled(&ctx, &app));
        add_from_footer(&ctx, &mut app, false);
        assert!(app.bitmap_object_mode());
        assert!(app.open_bitmap_pixel_target(id));
        let edit = live_edit(&app).expect("reopened picture");
        assert!(edit.pi.layers[0].mask.is_none());
        assert_eq!(edit.pi.layers[1].mask.as_ref(), Some(&hidden));
    }

    #[test]
    fn footer_mask_preserves_selection_edges_and_undoes_with_the_selection() {
        let ctx = Context::default();
        for invert in [false, true] {
            let (mut app, id) = picture();
            assert!(app.open_bitmap_pixel_target(id));
            let selection = GrayImage::from_fn(3, 2, |x, _| Luma([x as u8 * 78]));
            app.pixel_edit
                .as_mut()
                .expect("open picture")
                .set_selection(Some(selection.clone()));
            add_from_footer(&ctx, &mut app, invert);
            let mut wanted = selection.clone();
            if invert {
                image::imageops::invert(&mut wanted);
            }
            assert_eq!(mask(&app), Some(&wanted));
            let edit = live_edit(&app).expect("masked picture");
            assert!(edit.pi.sel.is_none());
            assert_eq!(
                edit.pi.composite().get_pixel(1, 1)[3],
                wanted.get_pixel(1, 1)[0]
            );
            add_from_footer(&ctx, &mut app, !invert);
            assert_eq!(mask(&app), Some(&wanted));
            PixelCmd::Undo.run(&mut app);
            assert!(mask(&app).is_none());
            assert_eq!(
                live_edit(&app).expect("picture").pi.sel.as_ref(),
                Some(&selection)
            );
            PixelCmd::Redo.run(&mut app);
            assert_eq!(mask(&app), Some(&wanted));
            assert!(targeted(&app));
            app.finish_bitmap_workspace_edit();
            let shape = app.doc().find_shape(id).expect("picture");
            let ShapeKind::Bitmap { png, .. } = &shape.kind else {
                panic!("expected bitmap");
            };
            assert_eq!(
                crate::bitmap_fx::decode(png)
                    .expect("saved pixels")
                    .get_pixel(1, 1)[3],
                wanted.get_pixel(1, 1)[0]
            );
            app.bitmap_kept.clear();
            assert!(app.open_bitmap_pixel_target(id));
            assert_eq!(mask(&app), Some(&wanted));
        }
    }

    #[test]
    fn component_adjustment_mask_properties_preserve_the_composite_and_undo() {
        let ctx = Context::default();
        let (mut app, id) = picture();
        assert!(app.open_bitmap_pixel_target(id));
        let edit = app.pixel_edit.as_mut().expect("open picture");
        assert!(edit.apply_all(true, |picture| {
            picture.add_adjustment_layer("Threshold", crate::fx::new_effect("bitmap_threshold"));
            Some([0, 0, 3, 2])
        }));
        let coverage = GrayImage::from_fn(3, 2, |x, _| Luma([if x == 0 { 255 } else { 0 }]));
        edit.set_selection(Some(coverage.clone()));
        let composed_edges = |app: &App| {
            let pixels = live_edit(app)
                .expect("picture components")
                .pi
                .composite_bitmap_region([0, 0, 3, 2], None)
                .expect("composite");
            [*pixels.get_pixel(0, 0), *pixels.get_pixel(2, 0)]
        };
        let dark = Rgba([0, 0, 0, 255]);
        assert_eq!(composed_edges(&app), [dark, dark]);
        properties::select_component(&ctx, &app);
        add_from_footer(&ctx, &mut app, false);
        assert!(targeted(&app));
        assert_eq!(mask(&app), Some(&coverage));
        assert_eq!(composed_edges(&app), [dark, INK]);

        let edit = app.pixel_edit.as_mut().expect("adjustment mask");
        assert!(edit.set_bitmap_mask_properties(BitmapMaskProperties {
            enabled: false,
            ..BitmapMaskProperties::default()
        }));
        assert_eq!(composed_edges(&app), [dark, dark]);
        PixelCmd::Undo.run(&mut app);
        assert_eq!(composed_edges(&app), [dark, INK]);

        apply_mask(&mut app);
        assert!(targeted(&app));
        assert_eq!(mask(&app), Some(&coverage));
        assert_eq!(composed_edges(&app), [dark, INK]);
    }

    #[test]
    fn deleting_the_targeted_mask_keeps_the_layer_and_its_pixels() {
        let ctx = Context::default();
        let (mut app, id) = picture();
        add_from_footer(&ctx, &mut app, true);
        assert!(targeted(&app));
        assert_eq!(
            live_edit(&app)
                .expect("masked picture")
                .pi
                .composite()
                .get_pixel(1, 1)[3],
            0
        );
        delete(&mut app);
        assert!(!targeted(&app));
        assert_eq!(
            *live_edit(&app)
                .expect("picture")
                .pi
                .composite()
                .get_pixel(1, 1),
            INK
        );
        assert!(app.doc().find_shape(id).is_some());
        PixelCmd::Undo.run(&mut app);
        assert!(mask(&app).is_some());
        assert!(targeted(&app));
        PixelCmd::Redo.run(&mut app);
        assert!(mask(&app).is_none());
        assert!(!targeted(&app));
        PixelCmd::Undo.run(&mut app);
        assert!(targeted(&app));
        delete(&mut app);
        assert!(mask(&app).is_none());
        assert!(app.doc().find_shape(id).is_some());
    }
}
