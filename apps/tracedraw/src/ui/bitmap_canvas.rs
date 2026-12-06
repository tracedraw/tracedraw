//! Canvas menus and selection parameters in the standalone bitmap editor.

use crate::app::App;
use crate::i18n::tr;
use crate::pixel_edit::PixelTool;
use crate::pixel_edit_app::PixelEdit;
use egui::{Color32, Pos2, Rect, Response, Ui, Vec2};

use super::menus::{self, check, item, sep, sub_compact};
use super::pixel_cmds::PixelCmd;

pub(super) fn extras(app: &mut App, ui: &mut Ui, response: &Response, area: Rect) {
    if app
        .pixel_edit
        .as_ref()
        .is_some_and(|edit| edit.tool != PixelTool::Zoom && edit.px_ask.is_none())
    {
        let at = response.interact_pointer_pos();
        egui::Popup::context_menu(response)
            .id(response.id.with("bitmap_canvas_menu"))
            .style(menus::menu_popup_style)
            .show(|ui| menus::body(ui, |ui| canvas_menu(app, ui, at)));
    }
    crate::bitmap_text_input::draw(app, ui, area);
    ask_box(app, ui.ctx());
}

/// A tool that paints with a round brush: its right-click menu sets the
/// brush.
fn brushes(t: PixelTool) -> bool {
    t.is_brush()
        || t.is_liquify()
        || matches!(
            t,
            PixelTool::MaskBrush | PixelTool::Remove | PixelTool::Sprayer | PixelTool::Light
        )
}

/// The right-click menu over the picture.
fn canvas_menu(app: &mut App, ui: &mut Ui, at: Option<Pos2>) {
    let Some(tool) = app.pixel_edit.as_ref().map(|pe| pe.tool) else {
        return;
    };
    if brushes(tool) {
        if let Some(pe) = app.pixel_edit.as_mut() {
            brush_menu(ui, pe);
        }
        let has = app
            .pixel_edit
            .as_ref()
            .is_some_and(|pe| pe.pi.sel.is_some());
        if has {
            sep(ui);
            cmd(app, ui, PixelCmd::SelectNone, at);
            cmd(app, ui, PixelCmd::InvertSelection, at);
        }
        return;
    }
    selection_menu(app, ui, at);
}

fn cmd(app: &mut App, ui: &mut Ui, c: PixelCmd, at: Option<Pos2>) {
    let label = if c.asks() {
        format!("{}\u{2026}", tr(c.key()))
    } else {
        tr(c.key())
    };
    let text = crate::bitmap_text_input::toolbar_command_enabled(app, c);
    let enabled = text.unwrap_or_else(|| c.enabled(app));
    if menus::item_label_keyed(ui, c.key(), &label, c.shortcut(), enabled) {
        if text.is_some() {
            crate::bitmap_text_input::run_toolbar_command(app, ui.ctx(), c);
        } else {
            c.ask_or_run(app, at);
        }
        ui.close();
    }
}

/// The selection's commands (#4391 #4393).
fn selection_menu(app: &mut App, ui: &mut Ui, at: Option<Pos2>) {
    cmd(app, ui, PixelCmd::SelectNone, at);
    cmd(app, ui, PixelCmd::SelectAll, at);
    cmd(app, ui, PixelCmd::InvertSelection, at);
    sep(ui);
    cmd(app, ui, PixelCmd::Feather, at);
    sub_compact(ui, "pixel.sel.modify", |ui| {
        cmd(app, ui, PixelCmd::Border, at);
        cmd(app, ui, PixelCmd::Smooth, at);
        cmd(app, ui, PixelCmd::Expand, at);
        cmd(app, ui, PixelCmd::Contract, at);
    });
    if item(
        ui,
        "bitmap.move.free_transform",
        "Ctrl+T",
        app.can_transform_bitmap(),
    ) {
        app.begin_bitmap_free_transform();
        ui.close();
    }
    sep(ui);
    cmd(app, ui, PixelCmd::CopyToLayer, at);
    cmd(app, ui, PixelCmd::CutToLayer, at);
    cmd(app, ui, PixelCmd::Cut, at);
    cmd(app, ui, PixelCmd::Copy, at);
    cmd(app, ui, PixelCmd::Paste, at);
    sep(ui);
    cmd(app, ui, PixelCmd::Fill, at);
    cmd(app, ui, PixelCmd::StrokeSelection, at);
    cmd(app, ui, PixelCmd::ContentFill, at);
    cmd(app, ui, PixelCmd::Delete, at);
    sep(ui);
    cmd(app, ui, PixelCmd::Crop, at);
    cmd(app, ui, PixelCmd::SaveSelection, at);
    let quick = app
        .pixel_edit
        .as_ref()
        .is_some_and(|pe| pe.target == crate::pixel_edit_app::MaskTarget::QuickMask);
    if check(
        ui,
        PixelCmd::QuickMask.key(),
        PixelCmd::QuickMask.shortcut(),
        quick,
    ) {
        PixelCmd::QuickMask.run(app);
    }
}

fn percent(ui: &mut Ui, key: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>) {
    let mut p = (*v * 100.0).round();
    if ui
        .add(egui::Slider::new(&mut p, range).suffix(" %").text(tr(key)))
        .changed()
    {
        *v = p / 100.0;
    }
}

/// The brush's size and look, and the clone brush's source (#4394).
fn brush_menu(ui: &mut Ui, pe: &mut PixelEdit) {
    let t = pe.tool;
    ui.set_min_width(260.0);
    ui.label(egui::RichText::new(super::bitmap_tools::named(t)).strong());
    let o = &mut pe.opts;
    ui.add(
        egui::Slider::new(&mut o.size, 1.0..=1000.0)
            .logarithmic(true)
            .suffix(" px")
            .text(tr("pixel.opt.size")),
    );
    if t != PixelTool::Sprayer {
        percent(ui, "pixel.opt.hardness", &mut o.hardness, 0.0..=100.0);
    }
    if t.is_brush() {
        percent(ui, "pixel.opt.opacity", &mut o.opacity, 0.0..=100.0);
        if t != PixelTool::Smudge {
            percent(ui, "pixel.opt.flow", &mut o.flow, 1.0..=100.0);
        }
        ui.add(
            egui::Slider::new(&mut o.angle, 0.0..=180.0)
                .suffix("\u{b0}")
                .text(tr("pixel.opt.angle")),
        );
        percent(ui, "pixel.opt.roundness", &mut o.roundness, 5.0..=100.0);
    }
    if t.is_liquify() {
        percent(ui, "pixel.opt.strength", &mut o.flow, 1.0..=100.0);
    }
    if matches!(t, PixelTool::Clone | PixelTool::Heal) {
        ui.separator();
        super::pixel_canvas::clone_source_options(ui, o);
    }
}

/// Edit the parameters of a bitmap selection command.
fn ask_box(app: &mut App, ctx: &egui::Context) {
    let Some(mut ask) = app.pixel_edit.as_ref().and_then(|pe| pe.px_ask) else {
        return;
    };
    let (mut ok, mut cancel) = ctx.input(|i| {
        (
            i.key_pressed(egui::Key::Enter),
            i.key_pressed(egui::Key::Escape),
        )
    });
    let mut window = egui::Window::new(tr(ask.cmd.key()))
        .id(egui::Id::new("bitmap_selection_parameters"))
        .collapsible(false)
        .resizable(false);
    if let Some(p) = ask.pos {
        window = window.default_pos(p + Vec2::new(12.0, 12.0));
    }
    window.show(ctx, |ui| {
        let fill = ask.cmd == PixelCmd::Fill;
        let stroke = ask.cmd == PixelCmd::StrokeSelection;
        if !fill {
            ui.horizontal(|ui| {
                ui.label(tr(if stroke {
                    "pixel.ask.width"
                } else {
                    "pixel.ask.radius"
                }));
                let r = ui.add(
                    egui::DragValue::new(&mut ask.px)
                        .range(if stroke { 1.0..=500.0 } else { 0.0..=500.0 })
                        .speed(0.25)
                        .max_decimals(1)
                        .suffix(" px"),
                );
                if ui.memory(|m| m.focused().is_none()) {
                    r.request_focus();
                }
            });
        }
        if fill || stroke {
            ui.horizontal(|ui| {
                ui.label(tr("pixel.opt.color"));
                let [r, g, b, a] = ask.color;
                let mut c = Color32::from_rgba_unmultiplied(r, g, b, a);
                if egui::color_picker::color_edit_button_srgba(
                    ui,
                    &mut c,
                    egui::color_picker::Alpha::OnlyBlend,
                )
                .changed()
                {
                    ask.color = c.to_srgba_unmultiplied();
                }
            });
            let mut p = (ask.opacity * 100.0).round();
            if ui
                .add(
                    egui::Slider::new(&mut p, 1.0..=100.0)
                        .suffix(" %")
                        .text(tr("pixel.opt.opacity")),
                )
                .changed()
            {
                ask.opacity = p / 100.0;
            }
        }
        if stroke {
            ui.horizontal(|ui| {
                ui.label(tr("pixel.ask.position"));
                for at in crate::pixel_style::StrokeAt::ALL {
                    ui.radio_value(&mut ask.at, at, tr(at.key()));
                }
            });
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button(tr("dialog.ok")).clicked() {
                ok = true;
            }
            if ui.button(tr("dialog.cancel")).clicked() {
                cancel = true;
            }
        });
    });
    let Some(pe) = app.pixel_edit.as_mut() else {
        return;
    };
    pe.px_ask = (!cancel && !ok).then_some(ask);
    if ok && !cancel {
        super::pixel_canvas::run_asked(app, ask);
    }
}
