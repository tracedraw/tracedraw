//! Foreground and background colours on the standalone bitmap toolbox.

use crate::i18n::tr;
use crate::pixel_edit_app::PixelEdit;
use crate::theme::Tokens;
use egui::{Color32, Id, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2};
use tracedraw_core::Color;

use super::btn_icons::{draw_b, B};
use super::{color_picker, tips::RichTip};

pub(super) fn controls(ui: &mut Ui, edit: &mut PixelEdit, side: f32, horizontal: bool) {
    let scale = side / if horizontal { 39.0 } else { 32.0 };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(side, 39.0 * scale), Sense::hover());
    let id = ui.make_persistent_id("bitmap_color_controls");
    let left = (side - 32.0 * scale) * 0.5;
    let part = |x, y, size| {
        Rect::from_min_size(
            rect.min + Vec2::new(left + x * scale, y * scale),
            Vec2::splat(size * scale),
        )
    };

    let background = part(11.0, 21.0, 18.0);
    let foreground = part(3.0, 15.0, 18.0);
    let bg_picker = picker_id(id, "background");
    let fg_picker = picker_id(id, "foreground");

    for (kind, bounds, icon, shortcut) in [
        ("reset", part(1.0, 1.0, 14.0), B::Reset, "D"),
        ("swap", part(17.0, 1.0, 14.0), B::Swap, "X"),
    ] {
        let resp = button(ui, id, bounds, kind, Some(shortcut));
        draw_b(ui.painter(), bounds.shrink(scale), icon, Tokens::icon());
        if resp.clicked() {
            color_picker::close_picker(ui.ctx(), bg_picker);
            color_picker::close_picker(ui.ctx(), fg_picker);
            if icon == B::Swap {
                edit.swap_bitmap_colors();
            } else {
                edit.reset_bitmap_colors();
            }
        }
    }

    // Draw the background first so the foreground covers the shared corner.
    let bg = swatch(ui, id, background, "background", edit.opts.background_color);
    let fg = swatch(ui, id, foreground, "foreground", edit.opts.color);
    if bg.clicked() {
        color_picker::close_picker(ui.ctx(), fg_picker);
    }
    if fg.clicked() {
        color_picker::close_picker(ui.ctx(), bg_picker);
    }
    if let Some(color) = pick(ui, &bg, bg_picker, rect, edit.opts.background_color) {
        edit.opts.background_color = color;
    }
    if let Some(color) = pick(ui, &fg, fg_picker, rect, edit.opts.color) {
        edit.set_bitmap_foreground(color);
    }
}

fn picker_id(id: Id, kind: &str) -> Id {
    id.with(kind).with("picker")
}

fn button(ui: &mut Ui, id: Id, rect: Rect, kind: &str, shortcut: Option<&str>) -> Response {
    let label = tr(&format!("bitmap.color.{kind}"));
    let resp = ui.interact(rect, id.with(kind), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, resp.enabled(), &label)
    });
    crate::theme::paint_icon_button(ui.painter(), rect, resp.hovered(), resp.has_focus());
    let tip = if let Some(key) = shortcut {
        format!("{label} ({key})")
    } else {
        label
    };
    resp.rich_tip(tip)
}

fn swatch(ui: &mut Ui, id: Id, rect: Rect, kind: &str, rgba: [u8; 4]) -> Response {
    let resp = button(ui, id, rect, kind, None);
    let [r, g, b, a] = rgba;
    let fill = Color32::from_rgba_unmultiplied(r, g, b, a);
    if a == 255 {
        ui.painter().rect_filled(rect, 2.0, fill);
    } else {
        egui::color_picker::show_color_at(ui.painter(), fill, rect);
    }
    let border = if resp.hovered() || resp.has_focus() {
        Tokens::icon()
    } else {
        Tokens::control_border()
    };
    ui.painter()
        .rect_stroke(rect, 2.0, Stroke::new(1.0, border), StrokeKind::Inside);
    resp
}

fn pick(ui: &mut Ui, response: &Response, id: Id, cell: Rect, rgba: [u8; 4]) -> Option<[u8; 4]> {
    let [r, g, b, a] = rgba;
    let mut color = Color::rgb8(r, g, b);
    color_picker::picker_popup(ui, id, cell, &mut color, response.clicked()).then(|| {
        let [r, g, b] = color.to_rgb8();
        [r, g, b, a]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;

    #[test]
    fn standalone_bitmap_color_swatches_edit_swap_and_reset_both_colours() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.open_bitmap_editor();
        let edit = app.pixel_edit.as_deref_mut().expect("bitmap tools");
        let mut base = None;
        let mut origin = None;
        let mut frame = |edit: &mut PixelEdit, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    super::super::overflow::column(ui, "test_bitmap_color_controls", |ui| {
                        ui.vertical(|ui| {
                            base = Some(ui.make_persistent_id("bitmap_color_controls"));
                            origin = Some(ui.next_widget_position());
                            controls(ui, edit, 32.0, false);
                        });
                    });
                },
            );
            output.textures_delta.clear();
            (base.expect("control id"), origin.expect("control position"))
        };
        let (base, origin) = frame(edit, Vec::new());
        let mut click = |edit: &mut PixelEdit, x: f32, y: f32| {
            let pos = origin + Vec2::new(x, y);
            frame(edit, vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                frame(
                    edit,
                    vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
        };
        let fore = base.with("foreground").with("picker");
        let back = base.with("background").with("picker");
        click(edit, 12.0, 24.0);
        assert!(color_picker::picker_open(&ctx, fore));
        assert!(!color_picker::picker_open(&ctx, back));
        color_picker::start_pick(&ctx, fore);
        color_picker::finish_pick(&ctx, Some(Color::rgb8(54, 76, 159)));
        click(edit, 25.0, 35.0);
        assert!(!color_picker::picker_open(&ctx, fore));
        assert!(color_picker::picker_open(&ctx, back));
        color_picker::start_pick(&ctx, back);
        color_picker::finish_pick(&ctx, Some(Color::rgb8(255, 128, 0)));
        click(edit, 24.0, 7.0);
        assert_eq!(edit.opts.color, [255, 128, 0, 255]);
        assert_eq!(edit.opts.background_color, [54, 76, 159, 255]);
        assert_eq!(edit.text_opts.color, edit.opts.color);
        click(edit, 8.0, 7.0);
        assert_eq!(edit.opts.color, [0, 0, 0, 255]);
        assert_eq!(edit.opts.background_color, [255; 4]);
        assert_eq!(edit.text_opts.color, edit.opts.color);
    }
}
