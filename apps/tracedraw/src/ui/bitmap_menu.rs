//! The menus and document commands of the standalone bitmap editor.

use crate::app::App;
use crate::i18n::tr;
use egui::{Rect, Ui};

use super::bars::Bar;
use super::bitmap_workspace::{self, effect_target_locked, open_effect};
use super::menus::{self, check, check_pic, item, item_label, sep, sub_compact};
use super::pixel_cmds::PixelCmd;

/// The menus of a standalone bitmap document.
pub(super) fn menu_bar(app: &mut App, ui: &mut Ui) {
    let mut titles: Vec<Rect> = Vec::new();
    egui::MenuBar::new()
        .style(menus::menu_bar_style)
        .config(egui::containers::menu::MenuConfig::new().style(menus::menu_popup_style))
        .ui(ui, |ui| {
            let mut menu = |ui: &mut Ui, key: &str, f: &mut dyn FnMut(&mut Ui)| {
                let r = ui.menu_button(tr(key), |ui| {
                    ui.set_min_width(250.0);
                    menus::body(ui, |ui| f(ui));
                });
                titles.push(r.response.rect);
            };
            menu(ui, "menu.file", &mut |ui| {
                file_menu(app, ui);
            });
            menu(ui, "menu.edit", &mut |ui| {
                cmd(app, ui, PixelCmd::Undo);
                cmd(app, ui, PixelCmd::Redo);
                sep(ui);
                cmd(app, ui, PixelCmd::Cut);
                cmd(app, ui, PixelCmd::Copy);
                cmd(app, ui, PixelCmd::Paste);
                sep(ui);
                cmd(app, ui, PixelCmd::CopyToLayer);
                cmd(app, ui, PixelCmd::CutToLayer);
                cmd(app, ui, PixelCmd::PasteAsLayer);
                sep(ui);
                cmd(app, ui, PixelCmd::Delete);
                cmd(app, ui, PixelCmd::Fill);
                cmd(app, ui, PixelCmd::ContentFill);
            });
            menu(ui, "menu.view", &mut |ui| {
                cmd(app, ui, PixelCmd::ZoomIn);
                cmd(app, ui, PixelCmd::ZoomOut);
                cmd(app, ui, PixelCmd::ZoomFit);
                cmd(app, ui, PixelCmd::Zoom100);
                sep(ui);
                if check(ui, "menu.view.pixel_grid", "", app.show_bitmap_pixel_grid) {
                    app.show_bitmap_pixel_grid = !app.show_bitmap_pixel_grid;
                }
                if item(
                    ui,
                    "menu.view.fullscreen_preview",
                    "F9",
                    app.drawing_shown(),
                ) {
                    super::preview::begin(app, ui.ctx(), false);
                }
                let dark = crate::theme::theme().is_dark();
                let label = if dark {
                    "options.theme_light"
                } else {
                    "options.theme_dark"
                };
                if item(ui, label, "", true) {
                    app.settings.theme = crate::theme::toggled(crate::theme::theme()).id().into();
                    ui.ctx().request_repaint();
                }
            });
            menu(ui, "pixel.menu.image", &mut |ui| image_menu(app, ui));
            menu(ui, "menu.effects.adjust", &mut |ui| adjust_menu(app, ui));
            menu(ui, "menu.effects", &mut |ui| {
                for (group, list) in crate::fx::groups() {
                    if group == "menu.effects.adjust" {
                        continue;
                    }
                    sub_compact(ui, group, |ui| effect_items(app, ui, list));
                }
            });
            menu(ui, "pixel.section.selection", &mut |ui| {
                cmd(app, ui, PixelCmd::SelectAll);
                cmd(app, ui, PixelCmd::SelectNone);
                cmd(app, ui, PixelCmd::InvertSelection);
                sep(ui);
                cmd(app, ui, PixelCmd::Feather);
                cmd(app, ui, PixelCmd::Grow);
                cmd(app, ui, PixelCmd::Border);
                cmd(app, ui, PixelCmd::Smooth);
                sep(ui);
                sub_compact(ui, "pixel.sel.by_tone", |ui| {
                    cmd(app, ui, PixelCmd::Shadows);
                    cmd(app, ui, PixelCmd::Midtones);
                    cmd(app, ui, PixelCmd::Highlights);
                });
                cmd(app, ui, PixelCmd::QuickMask);
                cmd(app, ui, PixelCmd::SaveSelection);
            });
            menu(ui, "pixel.section.layers", &mut |ui| layer_menu(app, ui));
            menu(ui, "menu.window", &mut |ui| window_menu(app, ui));
            menu(ui, "menu.help", &mut |ui| {
                if item(ui, "menu.help.product_help", "F1", true) {
                    app.open_help("bitmaps/resample-and-straighten#other");
                }
            });
        });
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(menus::MENU_BAR_LAYOUT), (titles, 0usize)));
}

fn layer_menu(app: &mut App, ui: &mut Ui) {
    if app.bitmap_contents_open() {
        app.bitmap_contents_layer_menu(ui);
        return;
    }
    cmd(app, ui, PixelCmd::LayerNew);
    ui.add_enabled_ui(super::bitmap_layer_adjustment::enabled(app), |ui| {
        sub_compact(ui, "pixel.layer.adjustment", |ui| {
            super::bitmap_layer_adjustment::items(app, ui);
        });
    });
    let selected = super::bitmap_layers::selected_picture(app);
    let rasterize = !app.bitmap_free_transform_active()
        && selected.is_some_and(|id| app.can_rasterize_bitmap_layer(id));
    if item(ui, "bitmap.layers.rasterize", "", rasterize) {
        if let Some(id) = selected {
            app.rasterize_bitmap_layer(id);
        }
    }
    cmd(app, ui, PixelCmd::LayerDuplicate);
    cmd(app, ui, PixelCmd::LayerDelete);
    sep(ui);
    cmd(app, ui, PixelCmd::LayerUp);
    cmd(app, ui, PixelCmd::LayerDown);
    sep(ui);
    item(ui, PixelCmd::MergeDown.key(), "", false);
    item(ui, PixelCmd::Flatten.key(), "", false);
}

/// A command as a menu item (ticked when it is a toggle), with its
/// picture.
fn cmd(app: &mut App, ui: &mut Ui, c: PixelCmd) {
    let text = crate::bitmap_text_input::toolbar_command_enabled(app, c);
    let enabled = text.unwrap_or_else(|| c.enabled(app));
    let hit = match (c.checked(app), c.picture(), c.action()) {
        (Some(on), _, _) => check(ui, c.key(), c.shortcut(), on),
        (None, Some(pic), _) => menus::item_drawn(
            ui,
            &tr(c.key()),
            c.shortcut(),
            enabled,
            c.key(),
            &|p, r, ink| crate::ui::pixel_menu_icons::image(p, r, pic, ink),
        ),
        (None, None, Some(a)) => {
            menus::item_text(ui, &tr(c.key()), c.shortcut(), enabled, Some(a), c.key())
        }
        (None, None, None) => item(ui, c.key(), c.shortcut(), enabled),
    };
    if hit {
        if text.is_some() {
            crate::bitmap_text_input::run_toolbar_command(app, ui.ctx(), c);
        } else {
            c.ask_or_run(app, None);
        }
    }
}

/// The effects of a group: one chosen shows in the Effects panel with
/// its settings and a preview, for Apply.
fn effect_items(app: &mut App, ui: &mut Ui, list: &[crate::fx::EffectSpec]) {
    let enabled = !effect_target_locked(app);
    for spec in list {
        if item_label(ui, &tr(&format!("fx.{}", spec.id)), "", enabled) {
            open_effect(app, spec.id);
        }
    }
}

fn file_menu(app: &mut App, ui: &mut Ui) {
    if item(ui, "menu.file.new", "Ctrl+N", true) {
        app.request_new_document();
    }
    if item(ui, "menu.file.open", "Ctrl+O", true) {
        app.open_dialog();
    }
    if item(ui, "menu.file.import", "Ctrl+I", true) {
        app.import_bitmap_pictures();
    }
    if item(ui, "bitmap.layers.place_embedded", "", true) {
        app.import_embedded_bitmaps();
    }
    sep(ui);
    if item(ui, "menu.file.save", "Ctrl+S", true) {
        app.save_showing_progress(false);
    }
    if item(ui, "menu.file.save_as", "Ctrl+Shift+S", true) {
        app.save_showing_progress(true);
    }
    sep(ui);
    let doc = app.drawing_shown();
    if item(ui, "menu.file.export", "Ctrl+E", doc) {
        app.export();
    }
    if item(ui, "menu.file.export_with_options", "Ctrl+Shift+E", doc) {
        app.export_with_options();
    }
    if item(ui, "menu.file.publish_to_pdf", "", doc) {
        app.publish_pdf();
    }
    sep(ui);
    if item(ui, "menu.file.print", "Ctrl+P", doc) {
        app.print();
    }
    if item(ui, "menu.file.print_preview", "", doc) {
        app.print_preview(None);
    }
    sep(ui);
    if item(ui, "menu.file.close", "Ctrl+F4", true) {
        app.close_document();
    }
    if item(ui, "menu.file.exit", "Alt+F4", true) {
        app.request_exit();
    }
}

fn adjust_shortcut(id: &str) -> String {
    super::pixel_mode::ADJUST_KEYS
        .iter()
        .find(|k| k.2 == id)
        .map(|(k, shift, _)| {
            let s = if *shift { "Shift+" } else { "" };
            format!("Ctrl+{s}{}", k.symbol_or_name())
        })
        .unwrap_or_default()
}

/// The Adjust menu's rows, in groups with a line between them; the
/// adjustments not named here follow at the end.
const ADJUST_ORDER: [&[&str]; 6] = [
    &["auto_adjust", "image_adjustments"],
    &["contrast_enhancement", "local_equalization"],
    &["target_balance", "tone_curve"],
    &["brightness_contrast_intensity", "gamma"],
    &[
        "hue_saturation_lightness",
        "desaturate",
        "selective_color",
        "replace_colors",
    ],
    &["channel_mixer", "color_balance"],
];

/// Adjust: the colour and tone corrections with their pictures and keys,
/// then greys and black and white.
fn adjust_menu(app: &mut App, ui: &mut Ui) {
    let list = crate::fx::adjust::EFFECTS;
    let enabled = !effect_target_locked(app);
    let row = |app: &mut App, ui: &mut Ui, id: &str| {
        let key = format!("fx.{id}");
        if menus::item_drawn(
            ui,
            &format!("{}...", tr(&key)),
            &adjust_shortcut(id),
            enabled,
            &key,
            &|p, r, ink| crate::ui::pixel_menu_icons::adjust(p, r, id, ink),
        ) {
            open_effect(app, id);
        }
    };
    for group in ADJUST_ORDER {
        for id in group {
            if list.iter().any(|e| e.id == *id) {
                row(app, ui, id);
            }
        }
        if group.contains(&"desaturate") {
            cmd(app, ui, PixelCmd::Grayscale);
        }
        sep(ui);
    }
    for e in list {
        if !ADJUST_ORDER.iter().any(|g| g.contains(&e.id)) {
            row(app, ui, e.id);
        }
    }
}

/// Image: crop, the conversions, mirror and turn, the sizes and the
/// histogram.
fn image_menu(app: &mut App, ui: &mut Ui) {
    cmd(app, ui, PixelCmd::Crop);
    cmd(app, ui, PixelCmd::AutoCrop);
    sep(ui);
    cmd(app, ui, PixelCmd::Grayscale);
    cmd(app, ui, PixelCmd::BlackWhite);
    sep(ui);
    sub_compact(ui, "pixel.menu.mirror", |ui| {
        cmd(app, ui, PixelCmd::FlipH);
        cmd(app, ui, PixelCmd::FlipV);
    });
    sub_compact(ui, "pixel.menu.rotate", |ui| {
        cmd(app, ui, PixelCmd::TurnRight);
        cmd(app, ui, PixelCmd::TurnLeft);
        cmd(app, ui, PixelCmd::Turn180);
    });
    sep(ui);
    if item(ui, "bitmap.image_size.title", "", app.drawing_shown()) {
        app.open_bitmap_image_size();
    }
    if item(
        ui,
        "menu.layout.page_size",
        "",
        app.bitmap_canvas_size_target().is_some(),
    ) {
        app.open_bitmap_canvas_size();
    }
    cmd(app, ui, PixelCmd::SmartResize);
    sep(ui);
    cmd(app, ui, PixelCmd::RedEye);
    cmd(app, ui, PixelCmd::Histogram);
}

fn window_menu(app: &mut App, ui: &mut Ui) {
    sub_compact(ui, "menu.window.toolbars", |ui| {
        for (key, bar) in [
            ("menu.window.toolbar_standard", Bar::Standard),
            ("menu.window.toolbar_property_bar", Bar::Property),
            ("menu.window.toolbar_toolbox", Bar::Toolbox),
            ("bars.palette", Bar::Palette),
            ("menu.window.toolbar_status_bar", Bar::Status),
        ] {
            let on = bar.visible(app);
            if check(ui, key, "", on) {
                bar.set_visible(app, !on);
            }
        }
        sep(ui);
        if item(ui, "bars.customize_options", "", true) {
            app.open_options_page(super::options::OptionsPage::CommandBars);
        }
    });
    sub_compact(ui, "menu.window.dockers", |ui| {
        for tab in bitmap_workspace::docker_tabs() {
            let pic = crate::ui::dockers::tab_icon(tab);
            let pic = pic
                .as_ref()
                .map(|f| f as &dyn Fn(&egui::Painter, egui::Rect));
            let on = app.docker_shown(tab);
            if check_pic(ui, tab.key(), "", on, pic) {
                bitmap_workspace::open_docker(app, tab);
            }
        }
    });
    cmd(app, ui, PixelCmd::Hints);
    sep(ui);
    if item(ui, "pixel.reset_panels", "", true) {
        app.set_docker_setup(&bitmap_workspace::default_dockers());
        app.show_dockers = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitmap_layer_locks::{self, Lock};
    use menus::replay;

    fn replay_layer_menu(
        ctx: &egui::Context,
        app: &mut App,
        row: usize,
    ) -> (Option<String>, usize) {
        replay::start(row);
        let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| layer_menu(app, ui));
        frame.textures_delta.clear();
        replay::finish()
    }

    #[test]
    fn bitmap_layer_menu_merges_the_active_component_with_its_mask() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        let image = image::RgbaImage::from_pixel(2, 2, image::Rgba([50, 90, 150, 255]));
        let id = app.place_image(image.clone(), None).expect("vector image");
        assert!(app.edit_bitmap_inside(id));
        let edit = app.pixel_edit.as_mut().expect("embedded editor");
        edit.pi.insert_layer("Vector", image.clone());
        let (_, count) = replay_layer_menu(&ctx, &mut app, usize::MAX);
        let (hit, _) = replay_layer_menu(&ctx, &mut app, count - 2);
        assert!(hit.is_none());
        assert_eq!(
            app.pixel_edit
                .as_ref()
                .expect("embedded editor")
                .pi
                .layers
                .len(),
            2
        );
        app.cancel_pixel_edit();

        app.open_bitmap_editor();
        assert!(app.insert_bitmap_picture(image.clone(), None));
        let id = app.selection[0];
        assert!(app.open_bitmap_pixel_target(id));
        let edit = app.pixel_edit.as_mut().expect("standalone editor");
        edit.pi.insert_layer(
            "Hidden",
            image::RgbaImage::from_pixel(2, 2, image::Rgba([200, 30, 20, 255])),
        );
        assert!(edit.pi.add_layer_mask());
        edit.pi.layers[1].mask_properties.inverted = true;
        assert!(super::super::bitmap_layers::open_contents(
            &ctx, &mut app, id
        ));
        let edit = app.pixel_edit.as_mut().expect("standalone editor");
        edit.set_edit_layer_mask(true);
        let (_, count) = replay_layer_menu(&ctx, &mut app, usize::MAX);
        let (hit, _) = replay_layer_menu(&ctx, &mut app, count - 2);
        assert_eq!(hit.as_deref(), Some(PixelCmd::MergeDown.key()));
        let edit = app.pixel_edit.as_ref().expect("standalone editor");
        assert_eq!(edit.target, crate::pixel_edit_app::MaskTarget::Pixels);
        assert_eq!(edit.pi.layers.len(), 1);
        assert_eq!(edit.pi.img, image);
    }

    #[test]
    fn bitmap_layer_menu_delete_changes_only_the_open_picture_contents() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.open_bitmap_editor();
        let base = image::RgbaImage::from_pixel(2, 2, image::Rgba([50, 90, 150, 255]));
        assert!(app.insert_bitmap_picture(base.clone(), None));
        let neighbor = app.selection[0];
        assert!(app.insert_bitmap_picture(base.clone(), None));
        let id = app.selection[0];
        assert!(app.open_bitmap_pixel_target(id));
        let edit = app.pixel_edit.as_mut().expect("open picture");
        assert!(edit.apply_all(true, |pi| {
            pi.insert_layer(
                "Top",
                image::RgbaImage::from_pixel(2, 2, image::Rgba([200, 30, 20, 255])),
            );
            pi.layers.get_mut(pi.active)?.locked = true;
            Some([0, 0, 2, 2])
        }));
        app.finish_bitmap_workspace_edit();
        app.ensure_bitmap_editor();
        assert!(super::super::bitmap_layers::open_contents(
            &ctx, &mut app, id
        ));
        let revision = app.engine.revision();
        const DELETE_ROW: usize = 3;
        let (hit, _) = replay_layer_menu(&ctx, &mut app, DELETE_ROW);
        assert!(hit.is_none());
        let edit = app.pixel_edit.as_mut().expect("open picture");
        assert_eq!(edit.pi.layers.len(), 2);
        let active = edit.pi.active;
        edit.pi.layers.get_mut(active).expect("top layer").locked = false;

        let (hit, _) = replay_layer_menu(&ctx, &mut app, DELETE_ROW);
        assert_eq!(hit.as_deref(), Some(PixelCmd::LayerDelete.key()));
        assert_eq!(app.engine.revision(), revision);
        let edit = app.pixel_edit.as_mut().expect("picture stays open");
        assert_eq!(edit.pi.layers.len(), 1);
        assert_eq!(edit.pi.img, base);
        edit.undo();
        assert_eq!(edit.pi.layers.len(), 2);

        assert!(app.doc().find_shape(id).is_some());
        assert!(app.doc().find_shape(neighbor).is_some());
        assert!(app.bitmap_contents_open());
    }

    #[test]
    fn both_bitmap_effect_menus_respect_the_pixel_lock() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.open_bitmap_editor();
        let pixels = image::RgbaImage::from_pixel(8, 8, image::Rgba([50, 90, 150, 160]));
        assert!(app.insert_bitmap_picture(pixels, None));
        let id = *app.selection.first().expect("selected picture");

        let first_choice = |app: &mut App, adjustment_menu| {
            replay::start(0);
            let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
                if adjustment_menu {
                    adjust_menu(app, ui);
                } else {
                    effect_items(app, ui, crate::fx::adjust::EFFECTS);
                }
            });
            frame.textures_delta.clear();
            replay::finish().0
        };

        assert!(bitmap_layer_locks::set(&mut app, id, Lock::Pixels, true));
        for adjustment_menu in [true, false] {
            assert!(first_choice(&mut app, adjustment_menu).is_none());
        }
        assert!(app.bitmap_object_mode());
        assert_eq!(app.selection, [id]);

        assert!(app.open_bitmap_pixel_target(id));
        for adjustment_menu in [true, false] {
            assert!(first_choice(&mut app, adjustment_menu).is_none());
        }
        open_effect(&mut app, "auto_adjust");
        assert_eq!(app.status, tr("pixel.status.layer_locked"));
        assert!(app
            .pixel_edit
            .as_ref()
            .expect("picture edit")
            .effect
            .is_none());

        app.finish_bitmap_workspace_edit();
        app.ensure_bitmap_editor();
        assert!(bitmap_layer_locks::set(&mut app, id, Lock::Pixels, false));
        assert!(bitmap_layer_locks::set(
            &mut app,
            id,
            Lock::Transparency,
            true
        ));
        app.select(vec![id]);
        for adjustment_menu in [true, false] {
            assert!(first_choice(&mut app, adjustment_menu).is_some());
            let edit = app.pixel_edit.as_ref().expect("picture edit");
            assert_eq!(
                edit.effect.as_ref().map(|effect| effect.id.as_str()),
                Some("auto_adjust")
            );
        }
    }
}
