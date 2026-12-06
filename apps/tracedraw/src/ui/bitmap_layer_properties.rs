//! The Properties docker for the standalone bitmap editor.

use super::bitmap_layer_adjustment as adjustment;
use super::bitmap_layer_controls::mode_key;
use super::bitmap_layer_footer_effects as effects;
use super::bitmap_layer_footer_mask as masks;
use super::bitmap_layers::{picture_name, properties_target};
use super::btn_icons::{Ib, IconUi};
use super::keynav::ComboBox;
use super::slider::{Settled, Slider};
use crate::app::{App, DockerTab};
use crate::bitmap_layer_appearance::BlendMode;
use crate::i18n::tr;
use crate::pixel_edit_app::PixelEdit;
use crate::theme::Tokens;
use crate::ui::pixel_bar::layer_label;
use egui::{Context, Id, Key, RichText, TextEdit, Ui};
use tracedraw_core::ShapeId;

fn panel_id(app: &App) -> Id {
    Id::new(("bitmap_layer_properties", app.engine.instance()))
}

pub(super) fn open(app: &mut App) {
    if !app.docker_shown(DockerTab::Properties) {
        super::bitmap_workspace::open_docker(app, DockerTab::Properties);
    }
}

fn component_id(app: &App) -> Id {
    panel_id(app).with("component")
}

pub(super) fn select_component(ctx: &Context, app: &App) {
    let Some(edit) = component_edit(app) else {
        return;
    };
    masks::clear_adjustment_target(ctx, app);
    ctx.data_mut(|data| data.insert_temp(component_id(app), edit.session));
    ctx.request_repaint();
}

pub(super) fn clear_component(ctx: &Context, app: &App) {
    ctx.data_mut(|data| data.remove::<u64>(component_id(app)));
}

pub(super) fn component_selected(ctx: &Context, app: &App) -> bool {
    component_edit(app)
        .is_some_and(|edit| ctx.data(|data| data.get_temp(component_id(app))) == Some(edit.session))
}

fn component_edit(app: &App) -> Option<&PixelEdit> {
    app.pixel_edit.as_deref().filter(|edit| {
        edit.edits_pixels()
            && edit.pi.layers.get(edit.pi.active).is_some()
            && (!edit.edits_document_picture()
                || edit.pi.layers.len() > 1
                || edit.bitmap_contents_open())
    })
}

pub(super) fn show(ui: &mut Ui, app: &mut App) {
    let target = properties_target(ui.ctx(), app);

    let id = panel_id(app);
    egui::ScrollArea::vertical()
        .id_salt(id.with(target))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width());
            body(ui, app, target);
        });
}

fn body(ui: &mut Ui, app: &mut App, target: Option<ShapeId>) {
    if component_selected(ui.ctx(), app) && component_body(ui, app) {
        return;
    }
    if target.is_none() && masks::show_properties(ui, app) {
        return;
    }
    let Some((id, shape)) = target.and_then(|id| app.doc().find_shape(id).map(|shape| (id, shape)))
    else {
        ui.label(RichText::new(tr("bitmap.properties.empty")).color(Tokens::text_dim()));
        return;
    };
    let name = picture_name(shape);
    title(ui, &name);
    if masks::show_properties(ui, app) {
        return;
    }

    if adjustment::properties(ui, app, id) {
        return;
    }
    let Some(shape) = app.doc().find_shape(id) else {
        return;
    };
    if let Some((width, height)) = crate::bitmap_paint_bounds::source_size(shape) {
        ui.label(RichText::new(format!("{width} × {height} px")).color(Tokens::text_dim()));
    }
    let has_settings = effects::has_fill_settings(shape);
    let can_edit = app
        .doc()
        .shape(id)
        .is_ok_and(|(layer, shape)| !layer.locked && !shape.locked);
    if app.can_edit_bitmap(id)
        && !app.bitmap_free_transform_active()
        && super::bitmap_layers::picture_has_contents(ui.ctx(), app, id)
        && ui.ibutton("menu.object.clip_frame_edit").clicked()
        && super::bitmap_layers::open_contents(ui.ctx(), app, id)
    {
        return;
    }
    if has_settings {
        if ui
            .add_enabled(can_edit, Ib::new("bitmap.properties.edit"))
            .clicked()
        {
            effects::edit_fill(app, ui.ctx(), id);
        }
    } else if effects::picture_style_enabled(app, id)
        && ui.ibutton("bitmap.layers.style_title").clicked()
    {
        effects::open_picture_style(app, ui.ctx(), id, None);
    }
}

fn title(ui: &mut Ui, name: &str) {
    let title = format!("{} · {name}", tr("pixel.layer.name"));
    ui.add(egui::Label::new(RichText::new(title).strong()).truncate());
}

fn component_body(ui: &mut Ui, app: &mut App) -> bool {
    let Some(edit) = component_edit(app) else {
        return false;
    };
    let index = edit.pi.active;
    let Some(layer) = edit.pi.layers.get(index) else {
        return false;
    };
    let scope = (edit.session, index);
    let editable =
        !app.bitmap_free_transform_active() && !edit.bitmap_components_locked() && !layer.locked;
    let name = layer_label(index, &layer.name);
    let is_adjustment = layer.adjust.is_some();
    let adjustment_settings = layer.adjust.as_ref().is_some_and(adjustment::has_options);
    let before = (layer.opacity, layer.merge, layer.clip);
    let (mut opacity, mut blend, mut clip) = before;
    title(ui, &name);
    if masks::show_properties(ui, app) {
        return true;
    }

    if adjustment_settings {
        if let Some(edit) = app.pixel_edit.as_deref_mut() {
            adjustment::component_settings(ui, edit, editable);
            ui.separator();
        }
    }
    let mut renamed = None;
    let mut edit_style = false;
    ui.push_id(scope, |ui| {
        ui.add_enabled_ui(editable, |ui| {
            renamed = rename_field(ui, &name);
            super::docker_form::row(ui, &tr("bitmap.layer.blend"), |ui| {
                let shown = blend_label(blend);
                let response = ComboBox::from_id_salt("blend")
                    .width(ui.available_width())
                    .truncate()
                    .height(320.0)
                    .selected_text(&shown)
                    .show_ui(ui, |ui| {
                        for mode in BlendMode::ALL {
                            ui.selectable_value(&mut blend, mode, blend_label(mode));
                        }
                    })
                    .response;
                response.widget_info(|| {
                    let mut info = egui::WidgetInfo::labeled(
                        egui::WidgetType::ComboBox,
                        response.enabled(),
                        tr("bitmap.layer.blend"),
                    );
                    info.current_text_value = Some(shown.clone());
                    info
                });
            });
            component_opacity(ui, &mut opacity);
            ui.horizontal_wrapped(|ui| {
                ui.add_enabled(
                    index > 0,
                    egui::Checkbox::new(&mut clip, tr("pixel.layer.clip")),
                );
                if !is_adjustment {
                    edit_style = ui
                        .add_enabled(
                            effects::style_enabled(app),
                            Ib::new("bitmap.layers.style_title"),
                        )
                        .clicked();
                }
            });
        });
    });
    if editable && (renamed.is_some() || (opacity, blend, clip) != before) {
        if let Some(edit) = app.pixel_edit.as_mut() {
            edit.apply_all(true, |pi| {
                let layer = pi.layers.get_mut(index)?;
                if let Some(name) = renamed {
                    layer.name = name;
                }
                layer.opacity = opacity;
                layer.merge = blend;
                layer.clip = clip;
                Some([0, 0, pi.width(), pi.height()])
            });
        }
    }
    if edit_style {
        effects::open_style(app, ui.ctx());
    }
    true
}

fn rename_field(ui: &mut Ui, name: &str) -> Option<String> {
    let id = ui.make_persistent_id("name");
    let staged = ui.data(|data| data.get_temp::<String>(id));
    let mut draft = staged.as_deref().unwrap_or(name).to_owned();
    let label_width = super::docker_form::label_w(ui);
    let response = ui
        .horizontal(|ui| {
            let label = ui.add_sized(
                [label_width, super::docker_form::ROW_H],
                egui::Label::new(tr("pixel.layer.rename")).truncate(),
            );
            ui.add(
                TextEdit::singleline(&mut draft)
                    .id(id)
                    .desired_width(ui.available_width()),
            )
            .labelled_by(label.id)
        })
        .inner;
    let editing = response.has_focus() || response.lost_focus();
    if editing && ui.input(|input| input.key_pressed(Key::Escape)) {
        response.surrender_focus();
    } else if response.has_focus() {
        ui.data_mut(|data| data.insert_temp(id, draft));
        return None;
    } else if staged.is_some() && response.lost_focus() {
        ui.data_mut(|data| data.remove::<String>(id));
        let draft = draft.trim();
        return (draft != name).then(|| draft.to_owned());
    }
    ui.data_mut(|data| data.remove::<String>(id));
    None
}

fn component_opacity(ui: &mut Ui, opacity: &mut f32) {
    let id = ui.make_persistent_id("opacity");
    let staged = ui.data(|data| data.get_temp::<f32>(id));
    let mut value = staged.unwrap_or(*opacity * 100.0);
    let response = ui.add(
        Slider::new(&mut value, 0.0..=100.0)
            .label(tr("pixel.opt.opacity"))
            .suffix(" %")
            .integer()
            .ticks(false)
            .width((ui.available_width() - super::field::DEFAULT_WIDTH - 6.0).max(32.0)),
    );
    if response.is_pointer_button_down_on() {
        ui.data_mut(|data| data.insert_temp(id, value));
    } else {
        ui.data_mut(|data| data.remove::<f32>(id));
        let released = staged.is_some() && ui.input(|input| input.pointer.primary_released());
        if response.settled() || released {
            *opacity = value / 100.0;
        }
    }
}

fn blend_label(mode: BlendMode) -> String {
    let key = match mode {
        BlendMode::Add => "pixel.sel_mode.add",
        BlendMode::Subtract => "pixel.sel_mode.subtract",
        BlendMode::Divide => "bitmap.blend.divide",
        BlendMode::Texturize => "transparency.texture",
        BlendMode::Invert => "dialog.invert",
        BlendMode::And => "bitmap.blend.and",
        BlendMode::Or => "bitmap.blend.or",
        BlendMode::Xor => "pixel.sel_mode.xor",
        BlendMode::Red => "color.channel_red",
        BlendMode::Green => "color.channel_green",
        BlendMode::Blue => "color.channel_blue",
        BlendMode::Behind => "bitmap.blend.behind",
        _ => mode_key(mode),
    };
    tr(key)
}
