//! The standalone bitmap layer list's action bar.

use super::bitmap_layer_actions;
use super::bitmap_layer_folders as folders;
use super::bitmap_layer_footer_effects as effects;
use super::bitmap_layer_footer_mask as mask;
use super::bitmap_layer_properties as properties;
use super::bitmap_layers;
use super::bitmap_pixel_layer_list as pixel_layers;
use super::dialogs::Dialog;
use super::icon_paint::{Pen, LINE, THIN};
use super::menus;
use super::pixel_cmds::PixelCmd;
use super::tips::RichTip;
use crate::app::App;
use crate::bitmap_layer_links as links;
use crate::i18n::tr;
use crate::theme::{paint_icon_button, Tokens};
use egui::{pos2, vec2, Color32, Painter, Popup, Rect, Sense, Ui, WidgetInfo, WidgetType};

#[derive(Clone, Copy)]
enum Action {
    Link,
    Style,
    Mask,
    Fill,
    Folder,
    New,
    Delete,
}

const ACTIONS: [Action; 7] = [
    Action::Link,
    Action::Style,
    Action::Mask,
    Action::Fill,
    Action::Folder,
    Action::New,
    Action::Delete,
];

pub(super) fn height() -> f32 {
    Tokens::prop_button()
}

pub(super) fn show(ui: &mut Ui, app: &mut App) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), height()), Sense::hover());
    let transform = app.bitmap_free_transform_active();
    let adjustment_mask_selected = mask::selected_adjustment(ui.ctx(), app).is_some();
    let mask_selected = adjustment_mask_selected || mask::active_mask_edit(app).is_some();
    let contents_open = app.bitmap_contents_open();
    let component_selected = contents_open || properties::component_selected(ui.ctx(), app);
    let picture_style = app
        .pixel_edit
        .as_deref()
        .filter(|edit| {
            !component_selected
                && edit.edits_pixels()
                && edit.edits_document_picture()
                && edit.pi.layers.len() > 1
        })
        .map(|edit| edit.shape);
    let (link_enabled, linked) = links::state(app);
    for (index, (action, rect)) in ACTIONS.into_iter().zip(button_rects(row)).enumerate() {
        let (key, enabled) = match action {
            Action::Link if contents_open => ("bitmap.layers.link", false),
            Action::Link if linked => ("bitmap.layers.unlink", link_enabled),
            Action::Link => ("bitmap.layers.link", link_enabled),
            Action::Style => (
                "bitmap.layers.style_title",
                picture_style.map_or_else(
                    || effects::style_enabled(app),
                    |id| effects::picture_style_enabled(app, id),
                ),
            ),
            Action::Mask => ("pixel.mask.add", mask::enabled(ui.ctx(), app)),
            Action::Fill => (
                "bitmap.layers.fill_adjustment",
                !contents_open && effects::fill_enabled(app),
            ),
            Action::Folder => (
                "bitmap.layers.new_group",
                !contents_open && folders::can_create(app),
            ),
            Action::New if contents_open => (
                "docker.new_layer",
                app.pixel_edit.as_deref().is_some_and(pixel_layers::can_add),
            ),
            Action::New => ("docker.new_layer", PixelCmd::LayerNew.enabled(app)),
            Action::Delete if mask_selected => (
                "pixel.mask.delete",
                adjustment_mask_selected || mask::targeted(app),
            ),
            Action::Delete if component_selected => (
                "docker.delete_layer",
                app.pixel_edit
                    .as_deref()
                    .is_some_and(pixel_layers::can_delete),
            ),
            Action::Delete => ("docker.delete_layer", PixelCmd::LayerDelete.enabled(app)),
        };
        let enabled = enabled && !transform;
        let label = tr(key);
        let response = ui
            .interact(
                rect,
                ui.id().with(("bitmap_layer_footer", index)),
                if enabled {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            )
            .rich_tip_always(&label);
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, &label));
        let popup = Popup::menu(&response).style(menus::menu_popup_style);
        let open = matches!(action, Action::Fill) && popup.is_open();
        paint_icon_button(
            ui.painter(),
            rect,
            enabled && response.hovered(),
            enabled && open,
        );
        let side = Tokens::prop_icon().min(rect.width());
        draw(
            ui.painter(),
            Rect::from_center_size(rect.center(), vec2(side, side)),
            action,
            super::propbar::icon_color(enabled),
        );
        if !enabled {
            continue;
        }
        match action {
            Action::Fill => {
                popup.show(|ui| menus::compact_body(ui, |ui| effects::fill_menu(ui, app)));
            }
            _ if !response.clicked() => {}
            Action::Style => match picture_style {
                Some(id) => effects::open_picture_style(app, ui.ctx(), id, None),
                None => effects::open_style(app, ui.ctx()),
            },
            Action::Link => bitmap_layers::change_stack(app, |app, active| {
                links::toggle(app, active);
                active
            }),
            Action::Mask => {
                mask::add_from_footer(ui.ctx(), app, ui.input(|input| input.modifiers.alt))
            }
            Action::New if contents_open => {
                if let Some(edit) = app.pixel_edit.as_deref_mut() {
                    pixel_layers::add(edit);
                    ui.ctx().request_repaint();
                }
            }
            Action::Folder | Action::New => {
                let modifiers = ui.input(|input| input.modifiers);
                let group = matches!(action, Action::Folder);
                if modifiers.alt {
                    let name = if group {
                        let Some(layer) =
                            app.active_layer().and_then(|id| app.doc().layer(id).ok())
                        else {
                            continue;
                        };
                        folders::default_name(layer)
                    } else {
                        bitmap_layer_actions::default_name(app)
                    };
                    app.dialog = Dialog::BitmapLayerNew {
                        drawing: app.engine.instance(),
                        page: app.page,
                        group,
                        name,
                    };
                } else if group {
                    bitmap_layers::change_stack(app, |app, active| {
                        folders::create(app, active, modifiers.command);
                        None
                    });
                } else {
                    app.begin_bitmap_layer_at(modifiers.command, None);
                }
            }
            Action::Delete if mask_selected => mask::delete_target(ui.ctx(), app),
            Action::Delete if component_selected => {
                if let Some(edit) = app.pixel_edit.as_deref_mut() {
                    pixel_layers::delete_active(edit);
                    ui.ctx().request_repaint();
                }
            }
            Action::Delete if ui.input(|input| input.modifiers.alt) => {
                PixelCmd::LayerDelete.run(app);
            }
            Action::Delete => {
                app.dialog = Dialog::BitmapLayerDelete {
                    drawing: app.engine.instance(),
                    page: app.page,
                    layers: bitmap_layers::layer_selection(app).to_vec(),
                };
            }
        }
    }
}

fn button_rects(row: Rect) -> impl Iterator<Item = Rect> {
    let count = ACTIONS.len() as f32;
    let pitch = (height() + 2.0).min((row.width() / count).max(0.0));
    let start = row.right() - pitch * count;
    let size = vec2(pitch.min(height()), row.height());
    (0..ACTIONS.len()).map(move |index| {
        Rect::from_center_size(
            pos2(start + (index as f32 + 0.5) * pitch, row.center().y),
            size,
        )
    })
}

pub(super) fn draw_link(painter: &Painter, rect: Rect, ink: Color32) {
    draw(painter, rect, Action::Link, ink);
}

pub(super) fn draw_effects(painter: &Painter, rect: Rect, ink: Color32) {
    let pen = Pen::new(painter, rect, ink, ink, Tokens::panel());
    pen.stroke(
        "M10 3C7 2 6 4 5.5 7L3 19M1.5 8h7M11 10l6 9M18.5 9l-9 10",
        2.0,
        ink,
    );
}

pub(super) fn draw_folder(painter: &Painter, rect: Rect, ink: Color32) {
    draw(painter, rect, Action::Folder, ink);
}

fn draw(painter: &Painter, rect: Rect, action: Action, ink: Color32) {
    let pen = Pen::new(painter, rect, ink, ink, Tokens::panel());
    let clear = Color32::TRANSPARENT;
    let menu_arrow = || pen.stroke("M18 20l2.5 2.5L23 20", THIN, ink);
    match action {
        Action::Link => {
            pen.line("M9 7H6a4 4 0 0 0 0 8h3M15 7h3a4 4 0 0 1 0 8h-3M8 11h8", ink);
        }
        Action::Style => {
            draw_effects(painter, rect, ink);
            menu_arrow();
        }
        Action::Mask => {
            pen.rect(3.0, 5.0, 18.0, 14.0, 1.5, clear, LINE, ink);
            pen.circle(12.0, 12.0, 4.0, ink, 0.0, ink);
        }
        Action::Fill => {
            pen.fill("M12 3a8 8 0 1 0 0 16z", ink, false);
            pen.circle(12.0, 11.0, 8.0, clear, LINE, ink);
            menu_arrow();
        }
        Action::Folder => {
            pen.line(
                "M4 19h16a1 1 0 0 0 1-1V8a1 1 0 0 0-1-1h-8L9 5H4a1 1 0 0 0-1 1v12a1 1 0 0 0 1 1z",
                ink,
            );
        }
        Action::New => {
            pen.rect(4.0, 4.0, 16.0, 16.0, 1.5, clear, LINE, ink);
            pen.line("M8.5 12h7M12 8.5v7", ink);
        }
        Action::Delete => {
            pen.line(
                "M3.5 6.5h17M9 6.5V3.5h6v3M6 6.5l1 14h10l1-14M10 10v7M14 10v7",
                ink,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitmap_footer_keeps_all_buttons_in_one_right_aligned_row() {
        for width in [151.0, 245.0, 340.0] {
            let row = Rect::from_min_size(pos2(10.0, 20.0), vec2(width, height()));
            let buttons: Vec<_> = button_rects(row).collect();
            assert_eq!(buttons.len(), 7);
            for button in &buttons {
                assert!(row.expand(0.001).contains_rect(*button));
                assert_eq!(row.center().y, button.center().y);
            }
            for pair in buttons.windows(2) {
                assert!(pair[0].right() <= pair[1].left() + 0.001);
            }
            assert!(row.right() - buttons.last().unwrap().right() <= 1.01);
        }
    }
}
