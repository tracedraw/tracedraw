//! The standalone bitmap editor's selection drawer.

use crate::app::App;
use crate::i18n::tr;
use crate::pixel_edit;
use crate::pixel_edit_app::{MaskTarget, PixelEdit};
use egui::{DragValue, Ui, WidgetInfo, WidgetType};

use super::btn_icons::{Ib, IconUi};
use super::pixel_cmds::PixelCmd;
use super::tips::RichTip;

pub(super) fn show(ui: &mut Ui, app: &mut App) {
    use PixelCmd as Cmd;

    ui.horizontal_wrapped(|ui| {
        for command in [Cmd::SelectAll, Cmd::SelectNone, Cmd::InvertSelection] {
            command_button(ui, app, command, None);
        }
    });
    ui.horizontal(|ui| {
        if let Some(pe) = app.pixel_edit.as_mut() {
            ui.add(
                DragValue::new(&mut pe.feather_px)
                    .range(1..=200)
                    .suffix(" px"),
            );
        }
        command_button(ui, app, Cmd::Feather, None);
    });
    ui.horizontal(|ui| {
        if let Some(pe) = app.pixel_edit.as_mut() {
            ui.add(
                DragValue::new(&mut pe.grow_px)
                    .range(-200..=200)
                    .suffix(" px"),
            );
        }
        command_button(ui, app, Cmd::Grow, None);
    });
    ui.horizontal_wrapped(|ui| {
        command_button(ui, app, Cmd::Delete, Some("pixel.sel.delete_tip"));
        command_button(ui, app, Cmd::Fill, None);
        command_button(ui, app, Cmd::Crop, None);
    });

    if let Some(pe) = app.pixel_edit.as_mut() {
        let mut quick = pe.target == MaskTarget::QuickMask;
        if ui
            .itoggle(&mut quick, "pixel.sel.quick_mask")
            .rich_tip(tr("pixel.sel.quick_mask_tip"))
            .changed()
        {
            pe.set_quick_mask(quick);
        }
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(tr("pixel.sel.by_tone"));
        for command in [Cmd::Shadows, Cmd::Midtones, Cmd::Highlights] {
            command_button(ui, app, command, None);
        }
    });
    let Some(pe) = app.pixel_edit.as_mut() else {
        return;
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(tr("pixel.sel.by_channel"));
        for (channel, key) in [
            "pixel.sel.red",
            "pixel.sel.green",
            "pixel.sel.blue",
            "pixel.sel.alpha",
        ]
        .into_iter()
        .enumerate()
        {
            if ui.ibutton(key).clicked() {
                pe.set_selection(Some(pixel_edit::channel_mask(&pe.pi.img, channel)));
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        let has = pe.pi.sel.is_some();
        if ui
            .add_enabled(has, Ib::new("pixel.sel.border"))
            .rich_tip(tr("pixel.sel.border_tip"))
            .clicked()
        {
            let selection = pe
                .pi
                .sel
                .as_ref()
                .map(|mask| pixel_edit::border(mask, pe.feather_px));
            pe.set_selection(selection);
        }
        if ui
            .add_enabled(has, Ib::new("pixel.sel.smooth"))
            .rich_tip(tr("pixel.sel.smooth_tip"))
            .clicked()
        {
            let selection = pe
                .pi
                .sel
                .as_ref()
                .map(|mask| pixel_edit::smooth_selection(mask, pe.feather_px));
            pe.set_selection(selection);
        }
        if ui
            .add_enabled(has, Ib::new("pixel.sel.save"))
            .rich_tip(tr("pixel.sel.save_tip"))
            .clicked()
        {
            if let Some(mask) = pe.pi.sel.clone() {
                pe.saved_sels.push(mask);
            }
        }
    });
    saved_selections(ui, pe);
}

fn command_button(ui: &mut Ui, app: &mut App, command: PixelCmd, tip: Option<&str>) {
    let enabled = command.enabled(app);
    let mut button = ui.add_enabled(enabled, Ib::new(command.key()));
    if let Some(tip) = tip {
        button = button.rich_tip(tr(tip));
    }
    button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, tr(command.key())));
    if button.clicked() {
        command.run(app);
    }
}

fn saved_selections(ui: &mut Ui, pe: &mut PixelEdit) {
    let mut load = None;
    let mut remove = None;
    for (index, mask) in pe.saved_sels.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(format!("{} {}", tr("pixel.sel.saved"), index + 1));
            let fits = mask.dimensions() == pe.pi.img.dimensions();
            if ui
                .add_enabled(fits, Ib::new("pixel.sel.load").small())
                .clicked()
            {
                load = Some(mask.clone());
            }
            if ui.add(Ib::new("menu.edit.delete").small()).clicked() {
                remove = Some(index);
            }
        });
    }
    if let Some(mask) = load {
        pe.set_selection(Some(mask));
    }
    if let Some(index) = remove {
        pe.saved_sels.remove(index);
    }
}
