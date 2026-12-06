mod bitmap_composite_transform_tests;
mod bitmap_free_transform_tests;

use crate::app::{App, DockerTab};
use crate::pixel_channel_view::BitmapChannel;
use crate::pixel_edit::{BrushOpts, PixelTool};
use crate::soft_canvas::{Canvas, Textures};
use crate::ui::pixel_cmds::PixelCmd;
use egui::{epaint::ClippedShape, Event, Key, Modifiers, PointerButton, Pos2, RawInput};
use image::{Rgba, RgbaImage};
use tracedraw_core::document::MasterScope;
use tracedraw_core::{Command, LayerId, Point, ShapeId, ShapeKind};

const TRANSFORM_BLUE: egui::Color32 = egui::Color32::from_rgb(0x1E, 0x7C, 0xE8);
const REDO_SHORTCUT: Modifiers = Modifiers {
    shift: true,
    ..Modifiers::COMMAND
};

#[test]
fn bitmap_layer_footer_routes_clicks_in_display_order() {
    use crate::i18n::{tr, with_thread_language};
    use egui::accesskit::Role;

    with_thread_language("en", || {
        let screenshots = std::env::var_os("TRACEDRAW_BITMAP_FOOTER_SCREENSHOTS");
        let mut ui = Workspace::open(screenshots.as_ref().map(|_| Textures::default()));
        let center = ui.app.page_rect().center();
        let first = ui.place(FIRST, Point::new(center.x - 24.0, center.y), FIRST_COLOR);
        let second = ui.place(SECOND, Point::new(center.x + 24.0, center.y), INK);
        ui.app.select(vec![first, second]);
        let labels = [
            "bitmap.layers.link",
            "bitmap.layers.style_title",
            "pixel.mask.add",
            "bitmap.layers.fill_adjustment",
            "bitmap.layers.new_group",
            "docker.new_layer",
            "docker.delete_layer",
        ];
        let buttons = labels.map(|key| ui.widget(Role::Button, &tr(key)));
        for pair in buttons.windows(2) {
            assert!(pair[0].x < pair[1].x);
            assert_eq!(pair[0].y, pair[1].y);
        }
        if let Some(dir) = &screenshots {
            ui.app.select(vec![second]);
            for theme in ["light", "dark"] {
                ui.app.settings.theme = theme.to_owned();
                super::apply_theme(&ui.ctx, theme);
                let file = std::path::Path::new(&dir).join(format!("bitmap-layers-{theme}.png"));
                capture_size_screenshot(&mut ui, file.as_os_str());
            }
            ui.app.select(vec![first, second]);
        }

        ui.click(buttons[0]);
        assert_eq!(crate::bitmap_layer_links::state(&ui.app), (true, true));
        ui.click(buttons[4]);
        let group = super::bitmap_layer_folders::selected_folder(&ui.app).expect("new group");
        ui.click(buttons[5]);
        let new = ui.app.selection[0];
        assert_ne!(group, new);
        assert!(![first, second].contains(&new));
        ui.click(buttons[6]);
        assert!(ui.app.doc().find_shape(new).is_some());
        ui.click_row_label(&tr("docker.delete"));
        assert!(ui.app.doc().find_shape(new).is_none());
        assert!(ui.app.doc().find_shape(group).is_some());
        ui.undo();
        assert!(ui.app.doc().find_shape(new).is_some());

        ui.app.select(vec![second]);
        ui.click(buttons[2]);
        assert!(super::bitmap_layer_footer_mask::targeted(&ui.app));
        ui.click(buttons[6]);
        assert!(!super::bitmap_layer_footer_mask::targeted(&ui.app));
        assert!(ui.app.doc().find_shape(second).is_some());

        ui.click(buttons[1]);
        wait_for_style_dialog(&mut ui);
        capture_layer_style_screenshot(
            &mut ui,
            screenshots.as_deref(),
            "bitmap-layer-style-footer-en",
        );
        let shadow = tr("bitmap.layers.style_drop_shadow");
        let checkbox = style_checkbox(&mut ui, &shadow, false);
        ui.click(checkbox);
        style_checkbox(&mut ui, &shadow, true);
        let session = ui
            .app
            .pixel_edit
            .as_ref()
            .expect("open picture after removing its mask")
            .session;
        ui.click_widget(Role::Button, &tr("dialog.ok"));
        wait_for_style_job(
            &mut ui,
            "style was not applied to the open picture",
            |ui, _| {
                ui.app.pixel_edit.as_ref().is_some_and(|edit| {
                    edit.session == session
                        && edit.shape == second
                        && edit.pi.layers[edit.pi.active]
                            .style
                            .is_some_and(|style| style.drop_shadow.on)
                })
            },
        );
        ui.app.finish_bitmap_workspace_edit();
        ui.app.bitmap_kept.clear();
        assert!(ui.app.open_bitmap_pixel_target(second));
        let edit = ui.app.pixel_edit.as_ref().expect("layer style editing");
        assert!(edit.pi.layers[edit.pi.active]
            .style
            .is_some_and(|style| style.drop_shadow.on));

        ui.click(buttons[3]);
        let text = format!("{}…", tr("bitmap.layers.fill_solid"));
        let frame = ui.frame(Vec::new());
        ui.click(row_label(&frame, &text));
        ui.click_widget(Role::Button, &tr("dialog.ok"));
        let fill = ui.app.selection[0];
        assert!(![first, second, new, group].contains(&fill));
        let name = tr("bitmap.layers.fill_solid");
        assert_eq!(
            ui.app
                .doc()
                .find_shape(fill)
                .and_then(|shape| shape.name.as_deref()),
            Some(name.as_str())
        );
    });
}

fn style_page_label(frame: &[ClippedShape], name: &str) -> Pos2 {
    visible_labels(frame, name)
        .min_by(|first, second| first.x.total_cmp(&second.x))
        .unwrap_or_else(|| panic!("missing layer style page: {name}"))
}

#[test]
fn bitmap_layer_masks_open_properties_and_effects_open_the_style_dialog() {
    use crate::i18n::{tr, with_thread_language};
    use crate::ui::bitmap_layer_footer_effects::{layer_effects, Effect};
    use crate::ui::bitmap_layer_footer_mask as masks;
    use egui::accesskit::Role;

    with_thread_language("zh-CN", || {
        let screenshots = std::env::var_os("TRACEDRAW_BITMAP_PROPERTIES_SCREENSHOTS");
        let mut ui = Workspace::open(screenshots.as_ref().map(|_| Textures::default()));
        let center = ui.app.page_rect().center();
        let first = ui.place(FIRST, Point::new(center.x - 28.0, center.y), FIRST_COLOR);
        let second = ui.place(SECOND, Point::new(center.x + 28.0, center.y), SECOND_COLOR);
        ui.app.select(vec![first]);
        ui.click_widget(Role::Button, &tr("pixel.mask.add"));
        assert!(masks::is_selected(&ui.ctx, &ui.app, first));
        assert!(ui.app.bitmap_picture_mask_properties(second).is_none());
        let properties_tab = tr("docker.properties");
        let layers_tab = tr("pixel.section.layers");
        let frame = ui.frame(Vec::new());
        let properties_y = visible_labels(&frame, &properties_tab)
            .map(|pos| pos.y)
            .min_by(f32::total_cmp)
            .expect("properties header");
        assert!(visible_labels(&frame, &layers_tab).any(|pos| pos.y > properties_y));
        assert!(visible_labels(&frame, &tr("bitmap.layers.pixels"))
            .next()
            .is_none());
        let enable = tr("bitmap.properties.mask_enabled");
        let mask_toggle = ui.icon(&enable);
        let channels_y = row_label(&frame, &tr("bitmap.channels")).y;
        assert!(
            properties_y < mask_toggle.y && mask_toggle.y < channels_y,
            "properties at {properties_y}, mask control at {}, channel tab at {channels_y}",
            mask_toggle.y,
        );
        ui.click(mask_toggle);
        assert!(
            !ui.app
                .bitmap_picture_mask_properties(first)
                .unwrap()
                .enabled
        );
        ui.undo();
        assert!(
            ui.app
                .bitmap_picture_mask_properties(first)
                .unwrap()
                .enabled
        );
        for theme in ["light", "dark"] {
            ui.app.settings.theme = theme.into();
            super::apply_theme(&ui.ctx, theme);
            capture_layer_style_screenshot(
                &mut ui,
                screenshots.as_deref(),
                &format!("bitmap-mask-properties-{theme}"),
            );
        }

        ui.click_row_label(SECOND);
        assert!(!masks::is_selected(&ui.ctx, &ui.app, first));
        ui.app.close_docker(DockerTab::Properties);
        assert!(!ui.app.docker_shown(DockerTab::Properties));
        ui.click_widget(Role::Button, &tr("pixel.mask.title"));
        assert!(masks::is_selected(&ui.ctx, &ui.app, first));
        assert!(ui.app.docker_shown(DockerTab::Properties));
        ui.click_row_label(SECOND);
        ui.click_widget(Role::Button, &tr("bitmap.layers.style_title"));
        wait_for_style_dialog(&mut ui);
        let shadow = tr(Effect::DropShadow.key());
        let checkbox = style_checkbox(&mut ui, &shadow, false);
        ui.click(checkbox);
        ui.click_widget(Role::Button, &tr("dialog.ok"));
        wait_for_style_job(
            &mut ui,
            "effect did not attach to the chosen layer",
            |ui, _| {
                ui.app.doc().find_shape(second).is_some_and(|shape| {
                    layer_effects(&ui.app, shape)
                        .is_some_and(|style| style.items.contains(&(Effect::DropShadow, true)))
                })
            },
        );
        assert!(layer_effects(&ui.app, ui.app.doc().find_shape(first).unwrap()).is_none());
        ui.app.close_docker(DockerTab::Properties);
        assert!(!ui.app.docker_shown(DockerTab::Properties));
        ui.click_row_label(FIRST);
        ui.click_row_label(&shadow);
        assert_eq!(
            super::bitmap_layers::selected_picture(&ui.app),
            Some(second)
        );
        assert!(!ui.app.docker_shown(DockerTab::Properties));
        let frame = ui.frame(Vec::new());
        assert!(visible_labels(&frame, &tr("dialog.ok")).next().is_none());
        ui.double_click(row_label(&frame, &shadow));
        wait_for_style_dialog(&mut ui);
        style_checkbox(&mut ui, &shadow, true);
        capture_layer_style_screenshot(&mut ui, screenshots.as_deref(), "bitmap-effect-style-dark");
        ui.click_widget(Role::Button, &tr("dialog.cancel"));
        let frame = ui.settled_frame();
        ui.ctrl_click(picture_thumbnail(&ui, &frame, SECOND, second));
        let edit = ui.app.pixel_edit.as_ref().expect("selected picture pixels");
        assert_eq!(edit.shape, second);
        assert!(edit.pi.sel.is_some());

        ui.click_row_label(FIRST);
        ui.click_widget(Role::Button, &tr("pixel.mask.title"));
        assert!(masks::is_selected(&ui.ctx, &ui.app, first));
        let frame = ui.settled_frame();
        ui.ctrl_click(picture_thumbnail(&ui, &frame, FIRST, first));
        assert!(!masks::is_selected(&ui.ctx, &ui.app, first));
        let edit = ui.app.pixel_edit.as_ref().expect("picture pixels");
        assert_eq!(edit.target, crate::pixel_edit_app::MaskTarget::Pixels);
        assert!(edit.pi.sel.is_some());
    });
}

#[test]
fn bitmap_properties_follow_the_picked_component_thumbnails() {
    use crate::i18n::{tr, with_thread_language};
    use crate::pixel_edit_app::MaskTarget;
    use crate::pixel_style::LayerStyle;
    use crate::ui::bitmap_layer_footer_effects::Effect;
    use crate::ui::bitmap_layer_properties as properties;
    use egui::accesskit::Role;
    use image::{GrayImage, Luma};

    let screenshots = std::env::var_os("TRACEDRAW_BITMAP_PROPERTIES_SCREENSHOTS");
    let (language, picture_name, base_name, overlay_name) = if screenshots.is_some() {
        ("zh-CN", "示例图片", "底部像素层", "上部像素层")
    } else {
        ("en", FIRST, "Masked base", "Masked overlay")
    };
    with_thread_language(language, || {
        let mut ui = Workspace::open(screenshots.as_ref().map(|_| Textures::default()));
        let picture = ui.place(picture_name, ui.app.page_rect().center(), FIRST_COLOR);

        assert!(ui.app.open_bitmap_pixel_target(picture));
        let edit = ui.app.pixel_edit.as_mut().expect("picture components");
        let (width, height) = edit.pi.img.dimensions();
        let mut style = LayerStyle::default();
        style.drop_shadow.on = true;
        assert!(edit.apply_all(true, |pi| {
            let base = pi.layers.first_mut()?;
            base.name = base_name.to_owned();
            base.mask = Some(GrayImage::from_pixel(width, height, Luma([64])));
            pi.insert_layer(
                overlay_name,
                RgbaImage::from_pixel(width, height, SECOND_COLOR),
            );
            pi.layers.get_mut(pi.active)?.mask =
                Some(GrayImage::from_pixel(width, height, Luma([192])));
            pi.bitmap_object_style = Some(style);
            Some([0, 0, width, height])
        }));
        assert_eq!(edit.pi.layers.len(), 2);
        assert_eq!(edit.pi.active, 1);
        let session = edit.session;

        let effect_label = tr(Effect::DropShadow.key());
        ui.click_row_label(&effect_label);
        assert_eq!(
            super::bitmap_layers::selected_picture(&ui.app),
            Some(picture)
        );
        let frame = ui.frame(Vec::new());
        assert!(
            visible_labels(&frame, &tr("bitmap.properties.effect_visible"))
                .next()
                .is_none()
        );

        let opacity_label = format!("{}:", tr("pixel.opt.opacity"));
        let normal_label = tr("docker.mockup_blend_normal");
        assert_eq!(visible_labels(&frame, &opacity_label).count(), 1);
        assert_eq!(visible_labels(&frame, &normal_label).count(), 1);
        if normal_label != "Normal" {
            assert!(visible_labels(&frame, "Normal").next().is_none());
        }
        assert!(visible_labels(&frame, &tr("dialog.ok")).next().is_none());

        assert!(super::bitmap_layers::open_contents(
            &ui.ctx,
            &mut ui.app,
            picture
        ));
        let (_, mask) = component_thumbnails(&mut ui, 0);
        ui.click(mask);
        assert!(properties::component_selected(&ui.ctx, &ui.app));
        let edit = ui.app.pixel_edit.as_ref().expect("same picture components");
        assert_eq!(edit.session, session);
        assert_eq!(edit.pi.active, 0);
        assert_eq!(edit.target, MaskTarget::LayerMask);
        let layer_title = format!("{} · {base_name}", tr("pixel.layer.name"));
        let frame = ui.frame(Vec::new());
        assert!(visible_labels(&frame, &layer_title).next().is_some());
        let mask_enabled = tr("bitmap.properties.mask_enabled");
        for theme in ["light", "dark"] {
            ui.app.settings.theme = theme.into();
            super::apply_theme(&ui.ctx, theme);
            capture_layer_style_screenshot(
                &mut ui,
                screenshots.as_deref(),
                &format!("bitmap-component-mask-properties-{theme}"),
            );
        }
        ui.click_icon(&mask_enabled);
        let edit = ui.app.pixel_edit.as_ref().expect("edited mask");
        let base = &edit.pi.layers[0];
        let overlay = &edit.pi.layers[1];
        assert!(!base.mask_properties.enabled);
        assert!(overlay.mask_properties.enabled);
        assert_eq!(base.mask.as_ref().unwrap().get_pixel(0, 0).0, [64]);
        assert_eq!(overlay.mask.as_ref().unwrap().get_pixel(0, 0).0, [192]);

        let (_, mask) = component_thumbnails(&mut ui, 0);
        ui.click(mask);
        ui.icon(&mask_enabled);

        let (pixels, _) = component_thumbnails(&mut ui, 0);
        ui.click(pixels);
        let edit = ui.app.pixel_edit.as_ref().expect("edited pixels");
        assert_eq!(edit.session, session);
        assert_eq!(edit.pi.active, 0);
        assert_eq!(edit.target, MaskTarget::Pixels);
        let frame = ui.frame(Vec::new());
        assert!(visible_labels(&frame, &mask_enabled).next().is_none());
        assert!(visible_labels(&frame, &layer_title).next().is_some());

        ui.click_widget(Role::Button, &tr("preview.back_to_page"));
        assert!(ui.app.bitmap_object_mode());
        ui.click_row_label(&effect_label);
        assert_eq!(
            super::bitmap_layers::selected_picture(&ui.app),
            Some(picture)
        );
        assert!(super::bitmap_layers::open_contents(
            &ui.ctx,
            &mut ui.app,
            picture
        ));
        let edit = ui.app.pixel_edit.as_ref().expect("reopened picture pixels");
        let reopened = edit.session;
        assert_ne!(reopened, session);
        assert_eq!(edit.shape, picture);
        assert!(!edit.pi.layers[0].mask_properties.enabled);
        let (pixels, _) = component_thumbnails(&mut ui, 0);
        ui.click(pixels);
        assert!(properties::component_selected(&ui.ctx, &ui.app));
        let edit = ui
            .app
            .pixel_edit
            .as_ref()
            .expect("same reopened picture pixels");
        assert_eq!(edit.session, reopened);
        assert_eq!(edit.pi.active, 0);
        assert_eq!(edit.target, MaskTarget::Pixels);
    });
}

#[test]
fn bitmap_properties_edit_the_selected_component_adjustment() {
    use crate::i18n::{tr, with_thread_language};
    use crate::ui::bitmap_layer_properties as properties;
    use egui::accesskit::Role;

    with_thread_language("en", || {
        let mut ui = Workspace::open(Some(Textures::default()));
        ui.app.proof_colors = false;
        ui.app.show_grid = false;
        let center = ui.app.page_rect().center();
        let picture = ui.place(FIRST, center, Rgba([96, 96, 96, 255]));
        assert!(ui.app.open_bitmap_pixel_target(picture));
        let adjustment_name = "Threshold adjustment";
        let effect = crate::fx::new_effect("bitmap_threshold");
        let edit = ui.app.pixel_edit.as_mut().expect("picture components");
        assert!(edit.apply_all(true, |pi| {
            pi.add_adjustment_layer(adjustment_name, effect.clone());
            Some([0, 0, pi.width(), pi.height()])
        }));
        let session = edit.session;
        assert!(super::bitmap_layers::open_contents(
            &ui.ctx,
            &mut ui.app,
            picture
        ));
        ui.click_widget(Role::Button, adjustment_name);
        assert!(properties::component_selected(&ui.ctx, &ui.app));

        let frame = ui.frame(Vec::new());
        let threshold = row_label(&frame, &format!("{}:", tr("fxp.threshold")));
        let channels = row_label(&frame, &tr("bitmap.channels"));
        let slider = ui.widget_matching("Threshold slider", |node| {
            node.role() == Role::Slider && node.numeric_value() == Some(128.0)
        });
        assert!(threshold.y < slider.y && slider.y < channels.y);
        let black = [0, 0, 0, 255];
        let white = [255; 4];
        ui.assert_canvas_pixels(&[(center, black)]);
        ui.press_at(slider);
        let first = slider - egui::vec2(45.0, 0.0);
        let last = slider - egui::vec2(75.0, 0.0);
        ui.frame(vec![Event::PointerMoved(first)]);
        let threshold_during_drag = |ui: &Workspace| {
            let edit = ui.app.pixel_edit.as_ref().expect("active picture");
            let adjustment = edit.pi.layers[1]
                .adjust
                .as_ref()
                .expect("active adjustment");
            adjustment.params["threshold"]
        };
        let middle = threshold_during_drag(&ui);
        assert!(middle < 96.0);
        ui.assert_canvas_pixels(&[(center, white)]);
        ui.frame(vec![Event::PointerMoved(last)]);
        ui.frame(vec![pointer(last, false)]);
        assert!(threshold_during_drag(&ui) < middle);

        let edit = ui.app.pixel_edit.as_ref().expect("same picture edit");
        assert_eq!(edit.session, session);
        assert_eq!(edit.pi.layers[0].adjust, None);
        let adjusted = edit.pi.layers[1]
            .adjust
            .as_ref()
            .expect("active adjustment");
        assert_ne!(adjusted.params, effect.params);
        ui.undo();
        let edit = ui.app.pixel_edit.as_ref().expect("picture after undo");
        assert_eq!(edit.pi.layers[1].adjust.as_ref(), Some(&effect));
        ui.assert_canvas_pixels(&[(center, black)]);
        ui.key(Key::Z, REDO_SHORTCUT);
        ui.assert_canvas_pixels(&[(center, white)]);
    });
}

#[test]
fn bitmap_footer_deletes_the_targeted_component_or_mask() {
    use crate::i18n::{tr, with_thread_language};
    use crate::pixel_edit_app::MaskTarget;
    use crate::ui::bitmap_layer_properties as properties;
    use egui::accesskit::Role;

    with_thread_language("en", || {
        let mut ui = Workspace::new();
        let picture = ui.place(FIRST, ui.app.page_rect().center(), FIRST_COLOR);
        assert!(ui.app.open_bitmap_pixel_target(picture));
        let edit = ui.app.pixel_edit.as_mut().expect("picture components");
        let (width, height) = edit.pi.img.dimensions();
        assert!(edit.apply_all(true, |pi| {
            pi.insert_layer(SECOND, RgbaImage::from_pixel(width, height, SECOND_COLOR));
            Some([0, 0, width, height])
        }));
        let session = edit.session;
        let revision = ui.app.engine.revision();
        assert!(super::bitmap_layers::open_contents(
            &ui.ctx,
            &mut ui.app,
            picture
        ));
        ui.click_widget(Role::Button, SECOND);
        assert!(properties::component_selected(&ui.ctx, &ui.app));
        ui.click_widget(Role::Button, &tr("pixel.mask.add"));
        let edit = ui.app.pixel_edit.as_ref().expect("mask session");
        assert_eq!(edit.target, MaskTarget::LayerMask);
        assert!(edit.pi.layers[1].mask.is_some());
        assert!(edit.pi.layers[0].mask.is_none());
        assert!(properties::component_selected(&ui.ctx, &ui.app));
        ui.icon(&tr("bitmap.properties.mask_enabled"));
        ui.click_widget(Role::Button, &tr("pixel.mask.delete"));
        let edit = ui.app.pixel_edit.as_ref().expect("pixel session");
        assert_eq!(edit.pi.layers.len(), 2);
        assert!(edit.pi.layers[1].mask.is_none());
        ui.undo();

        let (pixels, _) = component_thumbnails(&mut ui, 1);
        ui.click(pixels);
        let delete = ui.widget(Role::Button, &tr("docker.delete_layer"));
        ui.app.pixel_edit.as_mut().unwrap().pi.layers[1].locked = true;
        ui.click(delete);
        assert_eq!(ui.app.pixel_edit.as_ref().unwrap().pi.layers.len(), 2);
        ui.app.pixel_edit.as_mut().unwrap().pi.layers[1].locked = false;
        ui.click(delete);
        let edit = ui.app.pixel_edit.as_ref().expect("picture after deletion");
        assert_eq!(edit.pi.layers.len(), 1);
        assert_eq!(edit.session, session);
        assert_eq!(ui.app.engine.revision(), revision);
        assert!(ui.app.doc().find_shape(picture).is_some());

        ui.undo();
        let edit = ui.app.pixel_edit.as_ref().expect("picture after undo");
        assert_eq!(edit.pi.layers.len(), 2);
        assert_eq!(edit.pi.layers[1].name, SECOND);
        assert!(edit.pi.layers[1].mask.is_some());
    });
}

#[test]
fn bitmap_properties_style_keeps_picture_edits_in_a_separate_undo_step() {
    use crate::bitmap_layer_appearance::object_style;
    use crate::i18n::{tr, with_thread_language};
    use crate::ui::bitmap_layer_footer_effects::{layer_effects, Effect};
    use egui::accesskit::Role;
    use image::{GrayImage, Luma};

    with_thread_language("en", || {
        let mut ui = Workspace::new();
        let center = ui.app.page_rect().center();
        let picture = ui.place(FIRST, center, FIRST_COLOR);
        let original = ui.app.doc().find_shape(picture).unwrap().clone();
        assert!(ui.app.open_bitmap_pixel_target(picture));
        let changed_pixel = Rgba([230, 30, 20, 255]);
        let edit = ui.app.pixel_edit.as_mut().expect("open picture");
        let (width, height) = edit.pi.img.dimensions();
        let mut mask = GrayImage::from_pixel(width, height, Luma([255]));
        mask.put_pixel(0, 0, Luma([0]));
        assert!(edit.apply_all(true, |pi| {
            pi.insert_layer(SECOND, RgbaImage::from_pixel(width, height, SECOND_COLOR));
            pi.layers.get_mut(pi.active)?.mask = Some(mask.clone());
            Some([0, 0, width, height])
        }));
        assert!(edit.apply(false, |pi| {
            pi.img.put_pixel(3, 4, changed_pixel);
            Some([3, 4, 4, 5])
        }));
        let selection = GrayImage::from_pixel(width, height, Luma([127]));
        edit.set_selection(Some(selection.clone()));
        let session = edit.session;
        let revision = ui.app.engine.revision();
        let undo_steps = ui.app.engine.history_labels().0.len();
        let label = tr("bitmap.layers.style_title");
        let properties_style = ui.widget(Role::Button, &label);
        let effect = Effect::ColorOverlay;
        let overlay = tr(effect.key());

        ui.click(properties_style);
        wait_for_style_dialog(&mut ui);
        let checkbox = style_checkbox(&mut ui, &overlay, false);
        ui.click(checkbox);
        ui.click_widget(Role::Button, &tr("dialog.cancel"));
        assert_eq!(ui.app.engine.revision(), revision);
        assert_eq!(ui.app.doc().find_shape(picture), Some(&original));
        let edit = ui
            .app
            .pixel_edit
            .as_deref_mut()
            .expect("same picture session");
        assert_eq!(edit.session, session);
        assert_eq!(edit.pi.sel.as_ref(), Some(&selection));
        assert_eq!(*edit.pi.img.get_pixel(3, 4), changed_pixel);
        assert_eq!(edit.pi.layers[edit.pi.active].mask.as_ref(), Some(&mask));
        edit.undo();
        assert!(edit.pi.sel.is_none());
        edit.undo();
        assert_eq!(*edit.pi.img.get_pixel(3, 4), SECOND_COLOR);
        edit.redo();
        edit.redo();

        ui.click(properties_style);
        wait_for_style_dialog(&mut ui);
        let checkbox = style_checkbox(&mut ui, &overlay, false);
        ui.click(checkbox);
        ui.click_widget(Role::Button, &tr("dialog.ok"));
        wait_for_style_apply(&mut ui, revision);

        let assert_saved_components = |app: &App| {
            let shape = app.doc().find_shape(picture).unwrap();
            let ShapeKind::Bitmap { png, .. } = &shape.kind else {
                panic!("expected a picture");
            };
            let (_, data) = shape
                .data
                .iter()
                .find(|(key, _)| key == crate::pixel_keep::DATA_KEY)
                .expect("saved component layers");
            let (layers, active) = crate::pixel_keep::load(data, png).unwrap();
            assert_eq!(layers.len(), 2);
            assert_eq!(active, 1);
            assert_eq!(*layers[0].img.get_pixel(3, 4), FIRST_COLOR);
            assert_eq!(*layers[1].img.get_pixel(3, 4), changed_pixel);
            assert_eq!(layers[1].mask.as_ref(), Some(&mask));
            assert!(layers.iter().all(|layer| layer.style.is_none()));
        };
        assert!(ui.app.bitmap_object_mode());
        assert_eq!(ui.app.engine.history_labels().0.len(), undo_steps + 2);
        let styled = ui.app.doc().find_shape(picture).unwrap().clone();
        assert!(object_style(&styled).is_some_and(|style| style.color_overlay.on));
        assert_eq!(
            *picture_pixels(&ui.app, picture).get_pixel(3, 4),
            Rgba([255, 0, 0, 255])
        );
        assert_saved_components(&ui.app);

        ui.undo();
        assert_eq!(ui.app.engine.history_labels().0.len(), undo_steps + 1);
        assert!(object_style(ui.app.doc().find_shape(picture).unwrap()).is_none());
        assert_saved_components(&ui.app);
        assert_eq!(
            *picture_pixels(&ui.app, picture).get_pixel(3, 4),
            changed_pixel
        );
        ui.undo();
        assert_eq!(ui.app.doc().find_shape(picture), Some(&original));
        ui.key(Key::Z, REDO_SHORTCUT);
        assert_saved_components(&ui.app);
        ui.key(Key::Z, REDO_SHORTCUT);
        assert_eq!(ui.app.doc().find_shape(picture), Some(&styled));

        assert!(ui.app.open_bitmap_pixel_target(picture));
        let edit = ui.app.pixel_edit.as_deref_mut().expect("reopened picture");
        let session = edit.session;
        assert!(edit.apply_all(true, |pi| {
            pi.layers.get_mut(pi.active)?.locked = true;
            Some([0, 0, width, height])
        }));
        click_layer_effect_eye(&mut ui, effect);
        wait_for_style_job(&mut ui, "the parent effect should be hidden", |ui, _| {
            ui.app.doc().find_shape(picture).is_some_and(|shape| {
                layer_effects(&ui.app, shape).is_some_and(|style| style.items == [(effect, false)])
            })
        });
        let edit = ui
            .app
            .pixel_edit
            .as_deref()
            .expect("the picture remains open");
        assert_eq!(edit.session, session);
        assert!(edit.pi.active_locked());
        assert_eq!(edit.pi.layers[edit.pi.active].mask.as_ref(), Some(&mask));
        assert_eq!(*edit.pi.img.get_pixel(3, 4), changed_pixel);
    });
}

fn toggle_layer_effect_rows(ui: &mut Workspace, layer: &str) {
    let row = row_label(&ui.frame(Vec::new()), layer);
    let label = crate::i18n::tr("pixel.section.effects");
    let badge = ui.widget_matching("effects badge on the chosen layer", |node| {
        node.role() == egui::accesskit::Role::CheckBox
            && node.label() == Some(&label)
            && node.bounds().is_some_and(|bounds| {
                bounds.x0 > f64::from(row.x) && (bounds.y0..=bounds.y1).contains(&f64::from(row.y))
            })
    });
    ui.click(badge);
}

fn click_layer_effect_eye(
    ui: &mut Workspace,
    effect: crate::ui::bitmap_layer_footer_effects::Effect,
) {
    use egui::accesskit::Role;

    let name = crate::i18n::tr(effect.key());
    let eye_label = crate::i18n::tr("bitmap.properties.effect_visible");
    let row = row_label(&ui.frame(Vec::new()), &name);
    let eye = ui.widget_matching("eye on the chosen effect row", |node| {
        node.role() == Role::CheckBox
            && node.label() == Some(&eye_label)
            && node.bounds().is_some_and(|bounds| {
                bounds.x1 < f64::from(row.x) && (bounds.y0..=bounds.y1).contains(&f64::from(row.y))
            })
    });
    ui.click(eye);
}

#[test]
fn bitmap_layer_effect_visibility_preserves_the_page_and_live_mask() {
    use crate::i18n::tr;
    use crate::pixel_edit_app::MaskTarget;
    use crate::ui::bitmap_layer_footer_effects::{layer_effects, Effect};
    use egui::accesskit::Role;

    for other_page in [false, true] {
        let mut ui = Workspace::new();
        let center = ui.app.page_rect().center();
        let first = ui.place(FIRST, center, FIRST_COLOR);
        let page = ui.app.page;
        if other_page {
            ui.app.add_page();
        }
        let styled = ui.place(SECOND, center, SECOND_COLOR);
        ui.app.select(vec![styled]);
        ui.click_widget(Role::Button, &tr("bitmap.layers.style_title"));
        wait_for_style_dialog(&mut ui);
        let effect = Effect::ColorOverlay;
        let checkbox = style_checkbox(&mut ui, &tr(effect.key()), false);
        ui.click(checkbox);
        let revision = ui.app.engine.revision();
        ui.click_widget(Role::Button, &tr("dialog.ok"));
        wait_for_style_apply(&mut ui, revision);
        let original = ui.app.doc().find_shape(styled).unwrap().kind.clone();

        if other_page {
            ui.app.goto_page(0);
        }
        ui.app.select(vec![first]);
        if other_page {
            // Visibility and document history can change a hidden page without visiting it.
            let revision = ui.app.engine.revision();
            click_layer_effect_eye(&mut ui, effect);
            wait_for_style_apply(&mut ui, revision);
            assert_eq!(ui.app.page, page);
            assert_eq!(ui.app.selection, [first]);
            assert_ne!(ui.app.doc().find_shape(styled).unwrap().kind, original);
            ui.undo();
            assert_eq!(ui.app.page, page);
            assert_eq!(ui.app.selection, [first]);
            assert_eq!(ui.app.doc().find_shape(styled).unwrap().kind, original);
            ui.key(Key::Y, Modifiers::COMMAND);
            assert_eq!(ui.app.page, page);
            assert_eq!(ui.app.selection, [first]);
            assert_ne!(ui.app.doc().find_shape(styled).unwrap().kind, original);
            ui.undo();
        }

        let committed_mask_owner = ui.app.doc().find_shape(first).unwrap().clone();
        ui.click_widget(Role::Button, &tr("pixel.mask.add"));
        let edit = ui
            .app
            .pixel_edit
            .as_deref_mut()
            .expect("working on the first mask");
        let selection =
            image::GrayImage::from_pixel(edit.pi.width(), edit.pi.height(), image::Luma([127]));
        edit.set_selection(Some(selection.clone()));
        let session = edit.session;
        let tool = edit.tool;
        let mask = edit.target_mask().expect("uncommitted mask").clone();
        let revision = ui.app.engine.revision();
        click_layer_effect_eye(&mut ui, effect);
        wait_for_style_apply(&mut ui, revision);
        assert_eq!(ui.app.page, page);
        let edit = ui
            .app
            .pixel_edit
            .as_deref()
            .expect("mask editor remains open");
        assert_eq!(edit.session, session);
        assert_eq!(edit.shape, first);
        assert_eq!(edit.tool, tool);
        assert!(edit.target == MaskTarget::LayerMask);
        assert_eq!(edit.target_mask(), Some(&mask));
        assert_eq!(edit.pi.sel, Some(selection));
        assert_eq!(ui.app.doc().find_shape(first), Some(&committed_mask_owner));
        let shape = ui.app.doc().find_shape(styled).unwrap();
        assert_eq!(
            layer_effects(&ui.app, shape).unwrap().items,
            [(effect, false)]
        );
        assert_ne!(shape.kind, original);
    }
}

fn style_checkbox(ui: &mut Workspace, name: &str, on: bool) -> Pos2 {
    use egui::accesskit::{Action, Role, Toggled};

    let state = if on { Toggled::True } else { Toggled::False };
    ui.widget_matching(&format!("checkbox for {name} ({state:?})"), |node| {
        node.role() == Role::CheckBox
            && node.label() == Some(name)
            && node.toggled() == Some(state)
            && node.supports_action(Action::Click)
            && !node.is_disabled()
    })
}

fn wait_for_style_dialog(ui: &mut Workspace) {
    let confirm = crate::i18n::tr("dialog.ok");
    wait_for_style_job(ui, "style dialog did not open", |_, frame| {
        visible_labels(frame, &confirm).next().is_some()
    });
}

fn wait_for_style_apply(ui: &mut Workspace, revision: u64) {
    wait_for_style_job(ui, "style apply did not finish", |ui, _| {
        ui.app.engine.revision() != revision
    });
}

fn wait_for_style_job(
    ui: &mut Workspace,
    error: &str,
    complete: impl Fn(&Workspace, &[ClippedShape]) -> bool,
) {
    use std::time::Duration;

    let deadline = web_time::Instant::now() + Duration::from_secs(20);
    loop {
        let frame = ui.frame(Vec::new());
        if complete(ui, &frame) {
            return;
        }
        assert!(web_time::Instant::now() < deadline, "{error}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn capture_layer_style_screenshot(ui: &mut Workspace, dir: Option<&std::ffi::OsStr>, name: &str) {
    if let Some(dir) = dir {
        let file = std::path::Path::new(dir).join(format!("{name}.png"));
        capture_size_screenshot(ui, file.as_os_str());
    }
}

#[test]
fn bitmap_layer_footer_opens_the_chinese_style_dialog() {
    use crate::i18n::with_thread_language;
    use egui::accesskit::Role;

    with_thread_language("zh-CN", || {
        let screenshots = std::env::var_os("TRACEDRAW_BITMAP_FOOTER_SCREENSHOTS");
        let mut ui = Workspace::open(screenshots.as_ref().map(|_| Textures::default()));
        let picture = ui.place(FIRST, ui.app.page_rect().center(), FIRST_COLOR);
        ui.app.select(vec![picture]);
        ui.click_widget(Role::Button, "图层样式");
        wait_for_style_dialog(&mut ui);
        capture_layer_style_screenshot(
            &mut ui,
            screenshots.as_deref(),
            "bitmap-layer-style-dialog-zh-CN",
        );

        let dialog = ui.frame(Vec::new());
        row_label(&dialog, "图层样式");
        row_label(&dialog, "预览");
        let items = [
            "混合选项",
            "斜面和浮雕",
            "描边",
            "内阴影",
            "内发光",
            "光泽",
            "颜色叠加",
            "渐变叠加",
            "图案叠加",
            "外发光",
            "投影",
        ];
        let rows = items.map(|name| style_page_label(&dialog, name));
        assert!(
            rows.windows(2).all(|pair| pair[0].y < pair[1].y),
            "{rows:?}"
        );

        ui.click_widget(Role::Button, "投影");
        capture_layer_style_screenshot(
            &mut ui,
            screenshots.as_deref(),
            "bitmap-layer-style-shadow-zh-CN",
        );
        style_checkbox(&mut ui, "投影", true);
        let dialog = ui.frame(Vec::new());
        let label = style_page_label(&dialog, "投影");
        for name in ["角度", "距离", "大小", "扩展", "不透明度"] {
            assert!(
                visible_labels(&dialog, name).any(|field| field.x > label.x),
                "missing Chinese drop shadow setting: {name}"
            );
        }
        ui.widget(Role::Button, "确定");
        ui.click_widget(Role::Button, "取消");
    });
}

#[test]
fn bitmap_layer_footer_gradient_settings_fit_a_narrow_window() {
    use crate::i18n::with_thread_language;
    use egui::accesskit::Role;

    with_thread_language("zh-CN", || {
        let screenshots = std::env::var_os("TRACEDRAW_BITMAP_FOOTER_SCREENSHOTS");
        let mut ui = Workspace::open(screenshots.as_ref().map(|_| Textures::default()));
        ui.window_size = [760, 620];
        let picture = ui.place(FIRST, ui.app.page_rect().center(), FIRST_COLOR);
        ui.app.select(vec![picture]);
        ui.click_widget(Role::Button, "图层样式");
        wait_for_style_dialog(&mut ui);
        ui.click_widget(Role::Button, "渐变叠加");
        capture_layer_style_screenshot(
            &mut ui,
            screenshots.as_deref(),
            "bitmap-layer-style-gradient-initial-zh-CN",
        );
        style_checkbox(&mut ui, "渐变叠加", true);
        let reverse = style_checkbox(&mut ui, "反向", false);
        ui.click(reverse);
        style_checkbox(&mut ui, "反向", true);
        style_checkbox(&mut ui, "渐变叠加", true);

        for theme in ["light", "dark"] {
            ui.app.settings.theme = theme.to_owned();
            super::apply_theme(&ui.ctx, theme);
            capture_layer_style_screenshot(
                &mut ui,
                screenshots.as_deref(),
                &format!("bitmap-layer-style-gradient-{theme}-zh-CN"),
            );
            let dialog = ui.frame(Vec::new());
            let page = style_page_label(&dialog, "渐变叠加");
            let field = |name: &str| {
                visible_labels(&dialog, name)
                    .find(|at| at.x > page.x && at.x < ui.window_size[0] as f32)
                    .unwrap_or_else(|| panic!("missing Chinese gradient setting: {name}"))
            };
            let from = field("从");
            let to = field("到");
            assert!(from.x < to.x && (from.y - to.y).abs() <= 1.0);
            for name in [
                "混合模式",
                "不透明度",
                "样式",
                "线性",
                "反向",
                "角度",
                "缩放",
                "预览",
            ] {
                field(name);
            }
        }

        let from = ui.widget(Role::ColorWell, "从");
        let to = ui.widget(Role::ColorWell, "到");
        assert!(from.x < to.x && (from.y - to.y).abs() <= 1.0);
        ui.click(from);
        assert!(egui::Popup::is_any_open(&ui.ctx));
        ui.click(from);
        assert!(!egui::Popup::is_any_open(&ui.ctx));
        ui.click_widget(Role::Slider, "缩放");
        let revision = ui.app.engine.revision();
        ui.click_widget(Role::Button, "确定");
        wait_for_style_apply(&mut ui, revision);
        assert!(ui.app.bitmap_object_mode());
        assert_eq!(ui.app.selection, [picture]);
        let gradient = saved_layer_style(&ui.app, picture)
            .expect("saved gradient style")
            .gradient_overlay;
        assert!(gradient.on && gradient.reverse);
        assert!((gradient.scale - 0.8).abs() < 0.05, "{gradient:?}");
    });
}

#[test]
fn bitmap_layer_footer_switches_styles_in_a_compact_window() {
    use crate::i18n::with_thread_language;
    use egui::accesskit::Role;

    with_thread_language("zh-CN", || {
        let screenshots = std::env::var_os("TRACEDRAW_BITMAP_FOOTER_SCREENSHOTS");
        let mut ui = Workspace::open(screenshots.as_ref().map(|_| Textures::default()));
        ui.window_size = [600, 620];
        let picture = ui.place(FIRST, ui.app.page_rect().center(), FIRST_COLOR);
        ui.app.select(vec![picture]);
        ui.click_widget(Role::Button, "图层样式");
        wait_for_style_dialog(&mut ui);
        let select_page = |ui: &mut Workspace, from, to| {
            let menu = ui.widget_matching("layer style page selector", |node| {
                node.role() == Role::ComboBox && node.value() == Some(from)
            });
            ui.click(menu);
            ui.click_widget(Role::Button, to);
        };
        select_page(&mut ui, "混合选项", "渐变叠加");
        style_checkbox(&mut ui, "渐变叠加", true);
        capture_layer_style_screenshot(
            &mut ui,
            screenshots.as_deref(),
            "bitmap-layer-style-gradient-compact-zh-CN",
        );
        let checkbox = style_checkbox(&mut ui, "渐变叠加", true);
        ui.click(checkbox);
        select_page(&mut ui, "渐变叠加", "混合选项");
        select_page(&mut ui, "混合选项", "渐变叠加");
        let checkbox = style_checkbox(&mut ui, "渐变叠加", false);
        ui.click(checkbox);
        let dialog = ui.frame(Vec::new());
        for label in ["从", "到", "角度", "缩放", "预览"] {
            row_label(&dialog, label);
        }
        let revision = ui.app.engine.revision();
        ui.click_widget(Role::Button, "确定");
        wait_for_style_apply(&mut ui, revision);
        assert!(ui.app.bitmap_object_mode());
        assert_eq!(ui.app.selection, [picture]);
        assert!(saved_layer_style(&ui.app, picture).is_some_and(|style| style.gradient_overlay.on));
    });
}

fn saved_layer_style(app: &App, picture: ShapeId) -> Option<crate::pixel_style::LayerStyle> {
    let shape = app.doc().find_shape(picture).expect("styled picture");
    let ShapeKind::Bitmap { png, .. } = &shape.kind else {
        panic!("expected styled bitmap");
    };
    let (_, data) = shape
        .data
        .iter()
        .find(|(key, _)| key == crate::pixel_keep::DATA_KEY)?;
    let (layers, active) = crate::pixel_keep::load(data, png).expect("saved picture layers");
    layers[active].style
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn bitmap_layer_footer_applies_large_picture_styles_in_the_background() {
    use crate::i18n::with_thread_language;
    use egui::accesskit::Role;

    with_thread_language("zh-CN", || {
        let screenshots = std::env::var_os("TRACEDRAW_BITMAP_FOOTER_SCREENSHOTS");
        let mut ui = Workspace::open(screenshots.as_ref().map(|_| Textures::default()));
        let source = RgbaImage::from_fn(1920, 1080, |x, y| {
            Rgba([135, (x % 200) as u8, (y % 200) as u8, 255])
        });
        assert!(ui.app.insert_bitmap_picture(source, None));
        let picture = ui.app.selection[0];
        let revision = ui.app.engine.revision();
        let before = picture_pixels(&ui.app, picture);
        let undo_steps = ui.app.engine.history_labels().0.len();

        let open = ui.widget(Role::Button, "图层样式");
        let opened = web_time::Instant::now();
        ui.click_release_frame(open);
        let open_frame = opened.elapsed();
        wait_for_style_dialog(&mut ui);
        ui.click_widget(Role::Button, "描边");
        ui.click_widget(Role::Button, "投影");
        let confirm = ui.widget(Role::Button, "确定");
        let started = web_time::Instant::now();
        ui.click_release_frame(confirm);
        let confirmation_time = started.elapsed();
        assert_eq!(ui.app.engine.revision(), revision);

        let busy = ui.frame(Vec::new());
        row_label(&busy, "正在应用…");
        ui.click_widget(Role::Button, "取消");
        assert_eq!(ui.app.engine.revision(), revision);
        assert!(saved_layer_style(&ui.app, picture).is_none());

        ui.click_widget(Role::Button, "图层样式");
        wait_for_style_dialog(&mut ui);
        ui.click_widget(Role::Button, "描边");
        ui.click_widget(Role::Button, "投影");
        let started = web_time::Instant::now();
        ui.click_widget(Role::Button, "确定");
        capture_layer_style_screenshot(
            &mut ui,
            screenshots.as_deref(),
            "bitmap-layer-style-applying-zh-CN",
        );
        wait_for_style_apply(&mut ui, revision);
        println!(
            "1920 × 1080, two layer effects: open frame {open_frame:?}, confirm frame {confirmation_time:?}, applied in {:?}",
            started.elapsed()
        );
        assert_eq!(ui.app.engine.history_labels().0.len(), undo_steps + 1);
        assert_ne!(picture_pixels(&ui.app, picture), before);
        assert!(saved_layer_style(&ui.app, picture)
            .is_some_and(|style| style.stroke.on && style.drop_shadow.on));
        ui.undo();
        assert_eq!(picture_pixels(&ui.app, picture), before);
    });
}

#[test]
fn bitmap_layer_footer_cancels_or_applies_multiple_styles_together() {
    use crate::i18n::{tr, with_thread_language};
    use egui::accesskit::Role;

    with_thread_language("en", || {
        let screenshots = std::env::var_os("TRACEDRAW_BITMAP_FOOTER_SCREENSHOTS");
        let mut ui = Workspace::open(screenshots.as_ref().map(|_| Textures::default()));
        let picture = ui.place(FIRST, ui.app.page_rect().center(), FIRST_COLOR);
        ui.app.select(vec![picture]);
        let revision = ui.app.engine.revision();
        let undo_steps = ui.app.engine.history_labels().0.len();
        let title = tr("bitmap.layers.style_title");
        let stroke = tr("bitmap.layers.style_stroke");
        let shadow = tr("bitmap.layers.style_drop_shadow");
        for apply in [false, true] {
            ui.click_widget(Role::Button, &title);
            wait_for_style_dialog(&mut ui);
            for effect in [&stroke, &shadow] {
                let checkbox = style_checkbox(&mut ui, effect, false);
                ui.click(checkbox);
                style_checkbox(&mut ui, effect, true);
            }
            if !apply {
                capture_layer_style_screenshot(
                    &mut ui,
                    screenshots.as_deref(),
                    "bitmap-layer-style-combined-en",
                );
            }
            let checkbox = style_checkbox(&mut ui, &stroke, true);
            ui.click(checkbox);
            ui.click_widget(Role::Button, &shadow);
            ui.click_widget(Role::Button, &stroke);
            let checkbox = style_checkbox(&mut ui, &stroke, false);
            ui.click(checkbox);
            ui.click_widget(Role::Button, &shadow);
            let dialog = ui.frame(Vec::new());
            row_label(&dialog, &tr("bitmap.layers.style_spread"));
            let action = if apply { "dialog.ok" } else { "dialog.cancel" };
            ui.click_widget(Role::Button, &tr(action));
            if apply {
                wait_for_style_apply(&mut ui, revision);
            }
            assert!(ui.app.bitmap_object_mode());
            assert_eq!(ui.app.selection, [picture]);
            let style = saved_layer_style(&ui.app, picture);
            if apply {
                assert!(style.is_some_and(|style| style.stroke.on && style.drop_shadow.on));
                assert_eq!(ui.app.engine.history_labels().0.len(), undo_steps + 1);
            } else {
                assert!(style.is_none());
                assert_eq!(ui.app.engine.revision(), revision);
            }
        }
        ui.undo();
        assert!(saved_layer_style(&ui.app, picture).is_none());
    });
}

#[test]
fn bitmap_layer_effect_rows_expand_and_reopen_the_saved_style() {
    use crate::i18n::{tr, with_thread_language};
    use crate::ui::bitmap_layer_footer_effects::Effect;
    use egui::accesskit::Role;

    let screenshots = std::env::var_os("TRACEDRAW_BITMAP_PROPERTIES_SCREENSHOTS");
    let (language, lower, upper) = if screenshots.is_some() {
        ("zh-CN", "底图", "带样式的图层")
    } else {
        ("en", FIRST, SECOND)
    };
    with_thread_language(language, || {
        let mut ui = Workspace::open(screenshots.as_ref().map(|_| Textures::default()));
        let center = ui.app.page_rect().center();
        ui.place(lower, center, FIRST_COLOR);
        let picture = ui.place(upper, center, SECOND_COLOR);
        ui.app.select(vec![picture]);

        let stroke = tr(Effect::Stroke.key());
        let shadow = tr(Effect::DropShadow.key());
        ui.click_widget(Role::Button, &tr("bitmap.layers.style_title"));
        wait_for_style_dialog(&mut ui);
        ui.click_widget(Role::Button, &stroke);
        ui.click_widget(Role::Button, &shadow);
        let (distance, initial_distance) = style_distance_slider(&mut ui);
        ui.click(distance);
        let (_, applied_distance) = style_distance_slider(&mut ui);
        assert_ne!(applied_distance, initial_distance);
        let revision = ui.app.engine.revision();
        ui.click_widget(Role::Button, &tr("dialog.ok"));
        wait_for_style_apply(&mut ui, revision);
        let style = saved_layer_style(&ui.app, picture).expect("applied layer style");
        assert!(style.stroke.on && style.drop_shadow.on);

        let frame = ui.frame(Vec::new());
        let owner = row_label(&frame, upper);
        let next = row_label(&frame, lower);
        let effects = visible_labels(&frame, &tr("pixel.section.effects"))
            .filter(|row| owner.y < row.y && row.y < next.y)
            .min_by(|a, b| a.x.total_cmp(&b.x))
            .expect("effects heading under its owner");
        for effect in [&stroke, &shadow] {
            let row = row_label(&frame, effect);
            assert!(effects.y < row.y && row.y < next.y);
        }
        capture_layer_style_screenshot(
            &mut ui,
            screenshots.as_deref(),
            "bitmap-effects-list-zh-CN",
        );

        toggle_layer_effect_rows(&mut ui, upper);
        let frame = ui.frame(Vec::new());
        assert!(visible_labels(&frame, &stroke).next().is_none());
        assert!(visible_labels(&frame, &shadow).next().is_none());
        toggle_layer_effect_rows(&mut ui, upper);
        let frame = ui.frame(Vec::new());
        ui.double_click(row_label(&frame, &shadow));
        wait_for_style_dialog(&mut ui);
        let (_, reopened_distance) = style_distance_slider(&mut ui);
        assert!((reopened_distance - applied_distance).abs() < 0.001);
        style_checkbox(&mut ui, &stroke, true);
        style_checkbox(&mut ui, &shadow, true);
        capture_layer_style_screenshot(
            &mut ui,
            screenshots.as_deref(),
            "bitmap-effects-style-dialog-zh-CN",
        );
        ui.click_widget(Role::Button, &tr("dialog.cancel"));

        let frame = ui.frame(Vec::new());
        let owner = row_label(&frame, upper);
        let stroke_row = row_label(&frame, &stroke);
        let heading = tr("pixel.section.effects");
        let row = ui.widget_matching("effects heading under its owner", |node| {
            node.role() == Role::Button
                && node.label() == Some(&heading)
                && node.bounds().is_some_and(|bounds| {
                    let y = (bounds.y0 + bounds.y1) * 0.5;
                    f64::from(owner.y) < y
                        && y < f64::from(stroke_row.y)
                        && bounds.x0 < f64::from(stroke_row.x)
                })
        });
        ui.double_click(row);
        wait_for_style_dialog(&mut ui);
        ui.widget(Role::Slider, &tr("pixel.opt.size"));
        style_checkbox(&mut ui, &stroke, true);
    });
}

#[test]
fn bitmap_component_effect_rows_edit_their_owner_and_keep_local_undo() {
    use crate::i18n::{tr, with_thread_language};
    use crate::pixel_style::LayerStyle;
    use crate::ui::bitmap_layer_footer_effects::Effect;
    use egui::accesskit::Role;

    with_thread_language("en", || {
        let mut ui = Workspace::new();
        let center = ui.app.page_rect().center();
        let picture = ui.place(FIRST, center, FIRST_COLOR);
        let base = "Base pixels";
        let styled = "Styled pixels";
        assert!(ui.app.open_bitmap_pixel_target(picture));
        let edit = ui.app.pixel_edit.as_mut().expect("open picture");
        let (width, height) = edit.pi.img.dimensions();
        let initial_distance = 29.0;
        let mut style = LayerStyle::default();
        style.drop_shadow.on = true;
        style.drop_shadow.distance = initial_distance;
        assert!(edit.apply_all(true, |pi| {
            pi.layers.first_mut()?.name = base.to_owned();
            pi.insert_layer(styled, RgbaImage::from_pixel(width, height, SECOND_COLOR));
            pi.layers.get_mut(pi.active)?.style = Some(style);
            Some([0, 0, width, height])
        }));
        let session = edit.session;
        let revision = ui.app.engine.revision();
        assert!(super::bitmap_layers::open_contents(
            &ui.ctx,
            &mut ui.app,
            picture
        ));
        ui.click_row_label(base);
        assert_eq!(ui.app.pixel_edit.as_ref().unwrap().pi.active, 0);

        let effect = Effect::DropShadow;
        let shadow = tr(effect.key());
        let frame = ui.frame(Vec::new());
        let row = row_label(&frame, &shadow);
        assert!(row_label(&frame, styled).y < row.y && row.y < row_label(&frame, base).y);
        ui.double_click(row);
        wait_for_style_dialog(&mut ui);
        let (distance, reopened_distance) = style_distance_slider(&mut ui);
        assert_eq!(reopened_distance, f64::from(initial_distance));
        ui.click(distance);
        ui.click_widget(Role::Button, &tr("dialog.ok"));
        wait_for_style_job(&mut ui, "the component style should change", |ui, _| {
            ui.app.pixel_edit.as_ref().is_some_and(|edit| {
                edit.pi.layers[1]
                    .style
                    .as_ref()
                    .is_some_and(|style| style.drop_shadow.distance != initial_distance)
            })
        });

        let edit = ui.app.pixel_edit.as_ref().expect("same picture components");
        assert_eq!(edit.session, session);
        assert_eq!(edit.pi.active, 1);
        assert!(edit.pi.layers[0].style.is_none());
        assert_eq!(ui.app.engine.revision(), revision);
        let edited_style = edit.pi.layers[1]
            .style
            .as_ref()
            .expect("edited layer style");
        let edited_distance = edited_style.drop_shadow.distance;
        click_layer_effect_eye(&mut ui, effect);
        wait_for_style_job(&mut ui, "the component effect should be hidden", |ui, _| {
            ui.app.pixel_edit.as_ref().is_some_and(|edit| {
                edit.pi.layers[1]
                    .style
                    .as_ref()
                    .is_some_and(|style| !style.drop_shadow.on)
            })
        });
        let frame = ui.frame(Vec::new());
        ui.double_click(row_label(&frame, &shadow));
        wait_for_style_dialog(&mut ui);
        style_checkbox(&mut ui, &shadow, false);
        let (_, hidden_distance) = style_distance_slider(&mut ui);
        assert_eq!(hidden_distance, f64::from(edited_distance));
        ui.click_widget(Role::Button, &tr("dialog.cancel"));
        ui.undo();
        let edit = ui.app.pixel_edit.as_ref().expect("picture remains open");
        assert!(edit.pi.layers[1].style.as_ref().unwrap().drop_shadow.on);
        ui.undo();
        let edit = ui.app.pixel_edit.as_ref().expect("picture remains open");
        let style = edit.pi.layers[1].style.as_ref().expect("original effect");
        assert_eq!(style.drop_shadow.distance, initial_distance);
        assert!(edit.pi.layers[0].style.is_none());
        assert_eq!(ui.app.engine.revision(), revision);
    });
}

fn style_distance_slider(ui: &mut Workspace) -> (Pos2, f64) {
    use egui::accesskit::Role;
    use std::cell::Cell;

    let label = crate::i18n::tr("fxp.distance");
    let value = Cell::default();
    let rail = ui.widget_matching(&label, |node| {
        if node.role() == Role::Slider && node.label() == Some(&label) {
            value.set(node.numeric_value());
            true
        } else {
            false
        }
    });
    (rail, value.get().expect("slider distance"))
}

#[test]
fn bitmap_layer_footer_alt_names_layers_and_groups_and_bypasses_delete_confirmation() {
    use crate::i18n::{tr, with_thread_language};
    use egui::accesskit::Role;

    with_thread_language("en", || {
        let mut ui = Workspace::new();
        let first = ui.place(FIRST, ui.app.page_rect().center(), FIRST_COLOR);
        ui.app.select(vec![first]);
        let add = ui.widget(Role::Button, &tr("docker.new_layer"));
        ui.modified_click(add, Modifiers::ALT);
        assert_eq!(ui.app.selection, [first]);
        assert!(matches!(
            ui.app.dialog,
            super::dialogs::Dialog::BitmapLayerNew { group: false, .. }
        ));
        ui.frame(vec![Event::Text("  Sketches  ".into())]);
        ui.click_widget(Role::Button, &tr("dialog.ok"));
        let created = ui.app.selection[0];
        assert_ne!(created, first);
        let name = |app: &App, id| {
            app.doc()
                .find_shape(id)
                .and_then(|shape| shape.name.clone())
        };
        assert_eq!(name(&ui.app, created).as_deref(), Some("Sketches"));
        ui.undo();
        assert!(ui.app.doc().find_shape(created).is_none());

        ui.app.select(vec![first]);
        let group = ui.widget(Role::Button, &tr("bitmap.layers.new_group"));
        ui.modified_click(group, Modifiers::ALT);
        assert!(matches!(
            ui.app.dialog,
            super::dialogs::Dialog::BitmapLayerNew { group: true, .. }
        ));
        ui.frame(vec![Event::Text("Pictures".into())]);
        ui.click_widget(Role::Button, &tr("dialog.ok"));
        let folder = super::bitmap_layer_folders::selected_folder(&ui.app).expect("named group");
        assert_eq!(name(&ui.app, folder).as_deref(), Some("Pictures"));
        let layer = ui
            .app
            .doc()
            .layer(ui.app.active_layer().expect("active layer"))
            .expect("layer");
        let rows = super::bitmap_layer_folders::rows(layer, |_| true);
        assert!(rows
            .iter()
            .any(|(shape, depth)| shape.id == first && *depth == 1));

        let trash = ui.widget(Role::Button, &tr("docker.delete_layer"));
        ui.click(trash);
        assert!(matches!(
            ui.app.dialog,
            super::dialogs::Dialog::BitmapLayerDelete { .. }
        ));
        ui.key(Key::Delete, Modifiers::NONE);
        assert!(ui.app.doc().find_shape(folder).is_some());
        ui.click_widget(Role::Button, &tr("dialog.cancel"));
        assert!(ui.app.doc().find_shape(folder).is_some());
        ui.modified_click(trash, Modifiers::ALT);
        assert!(matches!(ui.app.dialog, super::dialogs::Dialog::None));
        assert!(ui.app.doc().find_shape(folder).is_none());
        assert!(ui.app.doc().find_shape(first).is_none());
        ui.undo();
        assert!(ui.app.doc().find_shape(folder).is_some());
        assert!(ui.app.doc().find_shape(first).is_some());
    });
}

#[test]
fn bitmap_layer_footer_creates_an_adjustment_editable_in_properties() {
    use crate::i18n::{tr, with_thread_language};
    use egui::accesskit::Role;

    with_thread_language("en", || {
        let mut ui = Workspace::open(Some(Textures::default()));
        ui.app.proof_colors = false;
        ui.app.show_grid = false;
        let center = ui.app.page_rect().center();
        let picture = ui.place(FIRST, center, Rgba([96, 96, 96, 255]));
        ui.app.select(vec![picture]);
        ui.click_widget(Role::Button, &tr("bitmap.layers.fill_adjustment"));
        let threshold = tr("fxp.threshold");
        ui.click_row_label(&threshold);
        ui.click_widget(Role::Button, &tr("dialog.ok"));

        let id = ui.app.selection[0];
        assert_ne!(id, picture);
        assert!(ui
            .app
            .doc()
            .find_shape(id)
            .is_some_and(tracedraw_render::is_bitmap_adjustment));
        let frame = ui.frame(Vec::new());
        let label = row_label(&frame, &threshold);
        let at = frame
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Rect(rect)
                    if (rect.rect.width() - 34.0).abs() < 0.1
                        && (rect.rect.height() - 34.0).abs() < 0.1
                        && rect.rect.right() < label.x
                        && rect.rect.y_range().contains(label.y)
                        && rect.rect.left() > ui.app.canvas_rect.right() =>
                {
                    Some(rect.rect.center())
                }
                _ => None,
            })
            .expect("adjustment layer thumbnail");
        let time = ui.ctx.input(|input| input.time) + 1.0;
        let _ = ui.run_frame_at(
            vec![
                Event::PointerMoved(at),
                pointer(at, true),
                pointer(at, false),
                pointer(at, true),
                pointer(at, false),
            ],
            Some(time),
        );
        let frame = ui.frame(Vec::new());
        let control = row_label(&frame, &format!("{threshold}:"));
        let channels = row_label(&frame, &tr("bitmap.channels"));
        let slider = ui.widget_matching("Threshold slider", |node| {
            node.role() == Role::Slider && node.numeric_value() == Some(128.0)
        });
        assert!(control.y < slider.y && slider.y < channels.y);
        assert_eq!(ui.app.selection, vec![id]);
        assert!(ui.app.bitmap_object_mode());

        let black = [0, 0, 0, 255];
        let white = [255; 4];
        ui.assert_canvas_pixels(&[(center, black)]);
        let saved_effects = |ui: &Workspace| {
            ui.app
                .doc()
                .find_shape(id)
                .expect("adjustment layer")
                .effects
                .clone()
        };
        let original_effects = saved_effects(&ui);
        let original_revision = ui.app.engine.revision();
        let original_step = ui.app.engine.last_step_id();
        let first = slider - egui::vec2(65.0, 0.0);
        let last = slider - egui::vec2(85.0, 0.0);

        ui.press_at(slider);
        ui.frame(vec![Event::PointerMoved(first)]);
        let preview = crate::bitmap_layer_appearance::adjustment_draft(&ui.ctx, &ui.app, id)
            .expect("first drag frame stages the adjustment");
        assert!(preview.params["threshold"] < 96.0);
        // The draft is ready on the input frame. The page raster may finish
        // on its worker, so check the pixels while the button is still down.
        ui.assert_canvas_pixels(&[(center, white)]);
        ui.key(Key::Escape, Modifiers::NONE);
        assert_eq!(ui.app.selection, vec![id]);
        assert!(crate::bitmap_layer_appearance::adjustment_draft(&ui.ctx, &ui.app, id).is_none());
        ui.frame(vec![Event::PointerMoved(last)]);
        ui.assert_canvas_pixels(&[(center, black)]);
        ui.frame(vec![pointer(last, false)]);
        assert_eq!(ui.app.selection, vec![id]);
        assert_eq!(ui.app.engine.revision(), original_revision);
        assert_eq!(ui.app.engine.last_step_id(), original_step);
        assert_eq!(saved_effects(&ui), original_effects);
        ui.assert_canvas_pixels(&[(center, black)]);

        ui.press_at(slider);
        ui.frame(vec![Event::PointerMoved(first)]);
        assert_eq!(ui.app.engine.revision(), original_revision);
        assert_eq!(saved_effects(&ui), original_effects);
        ui.assert_canvas_pixels(&[(center, white)]);
        ui.frame(vec![Event::PointerMoved(last)]);
        assert_eq!(ui.app.engine.revision(), original_revision);
        ui.frame(vec![pointer(last, false)]);
        assert_ne!(ui.app.engine.revision(), original_revision);
        assert_ne!(saved_effects(&ui), original_effects);
        assert_ne!(ui.app.engine.last_step_id(), original_step);
        ui.undo();
        assert_eq!(ui.app.engine.last_step_id(), original_step);
        ui.assert_canvas_pixels(&[(center, black)]);
        ui.key(Key::Z, REDO_SHORTCUT);
        ui.assert_canvas_pixels(&[(center, white)]);
    });
}

#[test]
fn bitmap_layer_footer_adjustment_paste_leaves_vector_document_alone() {
    use crate::app::EditorKind;
    use crate::i18n::{tr, with_thread_language};
    use egui::accesskit::Role;

    with_thread_language("en", || {
        let mut ui = Workspace::new();
        let bitmap_tab = ui.app.active_doc;
        let size = ui.app.page_size();
        ui.app
            .open_document(tracedraw_core::Document::new("Vector", size), None);
        let vector_tab = ui.app.active_doc;
        assert_eq!(ui.app.editor, EditorKind::Vector);
        ui.app.switch_document(bitmap_tab);
        let picture = ui.place(FIRST, ui.app.page_rect().center(), INK);
        ui.click_widget(Role::Button, &tr("bitmap.layers.fill_adjustment"));
        ui.click_row_label(&tr("fxp.threshold"));
        ui.click_widget(Role::Button, &tr("dialog.ok"));
        let adjustment = ui.app.selection[0];
        ui.app.select(vec![picture, adjustment]);
        ui.app.copy();

        ui.app.switch_document(vector_tab);
        assert_eq!(ui.app.editor, EditorKind::Vector);
        let revision = ui.app.engine.revision();
        ui.app.paste_from(Default::default());
        assert_eq!(ui.app.engine.revision(), revision);
        assert_eq!(ui.app.status, tr("bitmap.layers.paste_adjustment"));

        ui.app.switch_document(bitmap_tab);
        ui.app.paste();
        assert_eq!(ui.app.selection.len(), 2);
        assert!(ui.app.selection.iter().any(|id| *id != adjustment
            && ui
                .app
                .doc()
                .find_shape(*id)
                .is_some_and(tracedraw_render::is_bitmap_adjustment)));

        ui.app.select(vec![picture]);
        ui.app.copy();
        ui.app.switch_document(vector_tab);
        ui.app.paste_from(Default::default());
        assert_eq!(ui.app.selection.len(), 1);
        assert!(matches!(
            ui.app
                .doc()
                .find_shape(ui.app.selection[0])
                .map(|shape| &shape.kind),
            Some(ShapeKind::Bitmap { .. })
        ));
    });
}

fn bitmap_transform_handles(shapes: &[ClippedShape], bounds: egui::Rect) -> (usize, bool) {
    let top = bounds.center_top();
    let knob = top - egui::vec2(0.0, crate::pixel_edit_app::BOX_KNOB);
    let squares = shapes
        .iter()
        .filter(|clipped| {
            matches!(&clipped.shape, egui::Shape::Rect(rect)
                if rect.stroke.color == TRANSFORM_BLUE && rect.fill == egui::Color32::WHITE
                    && (rect.rect.width() - 7.0).abs() < 0.1
                    && bounds.expand(1.0).contains(rect.rect.center()))
        })
        .count();
    let protrudes = shapes.iter().any(|clipped| match &clipped.shape {
        egui::Shape::Circle(circle) => {
            circle.stroke.color == TRANSFORM_BLUE && circle.center.distance(knob) < 1.0
        }
        egui::Shape::LineSegment { points, stroke } => {
            stroke.color == TRANSFORM_BLUE
                && points[0].distance(top) < 1.0
                && points[1].distance(knob) < 1.0
        }
        _ => false,
    });
    (squares, protrudes)
}

#[test]
fn vector_picture_popup_keeps_its_rotation_handle() {
    let mut ui = Workspace::new();
    let page_size = tracedraw_core::Size::new(210.0, 297.0);
    ui.app
        .open_document(tracedraw_core::Document::new("Vector", page_size), None);
    assert_eq!(ui.app.editor, crate::app::EditorKind::Vector);
    let center = ui.app.page_rect().center();
    let picture = ui
        .app
        .place_image(RgbaImage::from_pixel(240, 180, INK), None)
        .expect("vector picture");
    ui.app.select(Vec::new());
    ui.frame(Vec::new());
    // After the first click, the centre mark is a vector transform control.
    let point = Point::new(center.x + 10.0, center.y + 10.0);
    assert_eq!(ui.app.hit_test(point), Some(picture));
    let at = ui.app.view.to_screen(point);
    ui.frame(vec![Event::PointerMoved(at)]);
    let time = ui.ctx.input(|input| input.time);
    for (offset, pressed) in [(0.02, true), (0.04, false), (0.08, true), (0.10, false)] {
        ui.run_frame_at(vec![pointer(at, pressed)], Some(time + offset));
    }
    assert_eq!(
        ui.app.pixel_edit.as_ref().map(|edit| edit.shape),
        Some(picture)
    );
    ui.app.choose_bitmap_tool(PixelTool::Move);
    ui.frame(Vec::new());
    let frame = ui.frame(Vec::new());
    let edit = ui.app.pixel_edit.as_ref().expect("Edit Inside popup");
    let [left, top, right, bottom] = edit.move_box().map(|edge| edge as f32);
    let bounds = egui::Rect::from_two_pos(
        edit.ws.to_screen(edit.ws_area, left, top),
        edit.ws.to_screen(edit.ws_area, right, bottom),
    );
    assert_eq!(bitmap_transform_handles(&frame, bounds), (8, true));
}

fn set_size_screenshot_theme(ui: &mut Workspace, screenshot: Option<&std::ffi::OsStr>) {
    if let (Some(_), Ok(theme)) = (
        screenshot,
        std::env::var("TRACEDRAW_BITMAP_SIZE_DIALOG_THEME"),
    ) {
        ui.app.settings.theme = theme;
    }
}

fn capture_size_screenshot(ui: &mut Workspace, path: &std::ffi::OsStr) {
    let time = ui.ctx.input(|input| input.time) + 1.0;
    let shapes = ui.run_frame_at(Vec::new(), Some(time)).shapes;
    let scale = ui.ctx.pixels_per_point();
    let [width, height] = ui.window_size;
    let mut frame = Canvas::new(width, height);
    frame.paint(
        ui.textures.as_ref().expect("captured textures"),
        &ui.ctx.tessellate(shapes, scale),
    );
    frame.save(std::path::Path::new(path), (0, 0, frame.w, frame.h));
}

#[test]
fn bitmap_image_size_menu_applies_the_entered_print_resolution() {
    use crate::i18n::{tr, with_thread_language};
    use egui::accesskit::Role;
    use tracedraw_core::Size;

    with_thread_language("zh-CN", || {
        let screenshot = std::env::var_os("TRACEDRAW_BITMAP_IMAGE_SIZE_SHOT");
        let mut ui = Workspace::open(screenshot.as_ref().map(|_| Textures::default()));
        set_size_screenshot_theme(&mut ui, screenshot.as_deref());
        let page = ui.app.page;
        let original = Size::new(254.0, 127.0);
        ui.app
            .resize_pages_about_centre(&[page], original, "Page Size");
        let mut metadata = ui.app.doc().metadata.clone();
        metadata.resolution_dpi = 300.0;
        ui.app.run(Command::SetMetadata { metadata });

        let open = |ui: &mut Workspace| {
            ui.click_row_label(&tr("pixel.menu.image"));
            ui.click_row_label(&tr("bitmap.image_size.title"));
            assert!(matches!(
                ui.app.dialog,
                super::dialogs::Dialog::BitmapImageSize { .. }
            ));
        };
        open(&mut ui);
        let shapes = ui.frame(Vec::new());
        for key in [
            "units.pixels",
            "bitmap.size.dimensions",
            "bitmap.size.ppi",
            "dialog.resample",
        ] {
            row_label(&shapes, &tr(key));
        }
        if let Some(path) = screenshot {
            capture_size_screenshot(&mut ui, &path);
        }

        let resolution_label = tr("dialog.resolution");
        let enter_resolution = |ui: &mut Workspace, value: &str| {
            let dpi = ui.numeric_input(&resolution_label, "300");
            ui.click(dpi);
            ui.key(Key::A, Modifiers::COMMAND);
            ui.frame(vec![Event::Text(value.into())]);
        };
        let step = ui.app.engine.last_step_id();
        enter_resolution(&mut ui, "200");
        ui.key(Key::Escape, Modifiers::NONE);
        assert!(matches!(ui.app.dialog, super::dialogs::Dialog::None));
        assert_eq!(ui.app.document_dpi(), 300.0);
        assert_eq!(ui.app.engine.last_step_id(), step);
        open(&mut ui);

        enter_resolution(&mut ui, "200");
        ui.click_widget(Role::Button, &tr("dialog.reset"));
        ui.numeric_input(&resolution_label, "300");
        assert_eq!(ui.app.engine.last_step_id(), step);

        ui.click_widget(Role::CheckBox, &tr("dialog.resample"));
        let apply = ui.widget(Role::Button, &tr("dialog.ok"));
        enter_resolution(&mut ui, "150");
        ui.click(apply);
        assert!(matches!(ui.app.dialog, super::dialogs::Dialog::None));
        assert_eq!(ui.app.document_dpi(), 150.0);
        assert_eq!(ui.app.page_size(), Size::new(508.0, 254.0));
        ui.undo();
        assert_eq!(ui.app.document_dpi(), 300.0);
        assert_eq!(ui.app.page_size(), original);
    });
}

#[test]
fn bitmap_canvas_size_menu_changes_only_the_current_page_and_undoes_once() {
    use crate::app::{EditorKind, Units};
    use crate::bitmap_layer_locks::{self, Lock};
    use crate::i18n::{tr, with_thread_language};
    use crate::new_document::{self, NewDocState};
    use egui::accesskit::Role;
    use tracedraw_core::Size;

    with_thread_language("zh-CN", || {
        let screenshot = std::env::var_os("TRACEDRAW_BITMAP_PAGE_SIZE_SHOT");
        let mut ui = Workspace::open(screenshot.as_ref().map(|_| Textures::default()));
        set_size_screenshot_theme(&mut ui, screenshot.as_deref());
        let mut state = NewDocState::from_settings(&ui.app.settings.new_document, "Artwork".into());
        state.editor = EditorKind::Bitmap;
        let original = Size::new(101.6, 76.2);
        state.settings.values.width_mm = original.width;
        state.settings.values.height_mm = original.height;
        state.settings.values.dpi = 100.0;
        new_document::create(&mut ui.app, &state);
        let first = ui.app.page;
        let background = ui
            .app
            .doc()
            .page(first)
            .expect("first page")
            .layers
            .iter()
            .flat_map(|layer| &layer.shapes)
            .find(|shape| bitmap_layer_locks::is_background(shape))
            .expect("locked background")
            .id;
        let outside = ui.place(FIRST, Point::new(-8.0, -8.0), FIRST_COLOR);
        ui.app.add_page();
        let second = ui.app.page;
        let other = ui.place(SECOND, ui.app.page_rect().center(), SECOND_COLOR);
        ui.app.goto_page(0);
        ui.app.select(Vec::new());
        ui.app.units = Units::Pixels;
        ui.app.settings.page_size_all = true;
        ui.frame(Vec::new());

        let shape = |app: &App, id| app.doc().find_shape(id).expect("page artwork").clone();
        let background_before = shape(&ui.app, background);
        let outside_before = shape(&ui.app, outside);
        let other_before = shape(&ui.app, other);
        let open = |ui: &mut Workspace| {
            ui.click_row_label(&tr("pixel.menu.image"));
            ui.click_row_label(&tr("menu.layout.page_size"));
            assert!(matches!(
                ui.app.dialog,
                super::dialogs::Dialog::BitmapCanvasSize { .. }
            ));
        };
        let width_label = tr("dialog.width");
        let enter_width = |ui: &mut Workspace, previous: &str, value: &str| {
            let width = ui.numeric_input(&width_label, previous);
            ui.click(width);
            ui.key(Key::A, Modifiers::COMMAND);
            ui.frame(vec![Event::Text(value.into())]);
        };

        let step = ui.app.engine.last_step_id();
        open(&mut ui);
        if let Some(path) = screenshot {
            capture_size_screenshot(&mut ui, &path);
        }
        enter_width(&mut ui, "400", "200");
        ui.key(Key::Escape, Modifiers::NONE);
        assert!(matches!(ui.app.dialog, super::dialogs::Dialog::None));
        assert_eq!(ui.app.page_size(), original);
        assert_eq!(ui.app.engine.last_step_id(), step);

        open(&mut ui);
        enter_width(&mut ui, "400", "200");
        ui.click_widget(Role::Button, &tr("dialog.ok"));
        assert!(matches!(ui.app.dialog, super::dialogs::Dialog::None));
        assert!((ui.app.page_size().width - 50.8).abs() < 1e-9);
        assert_eq!(ui.app.page_size().height, original.height);
        assert_eq!(ui.app.document_dpi(), 100.0);
        assert_eq!(
            ui.app.doc().page(second).expect("second page").size,
            original
        );
        assert_eq!(shape(&ui.app, other), other_before);
        let resized_background = shape(&ui.app, background);
        assert_eq!(resized_background.kind, background_before.kind);
        assert!(bitmap_layer_locks::is_set(
            &resized_background,
            Lock::Position
        ));
        let resized_outside = shape(&ui.app, outside);
        assert_eq!(resized_outside.kind, outside_before.kind);
        let shift = tracedraw_core::Vec2::new(-25.4, 0.0);
        let expected = tracedraw_core::Affine::translate(shift) * outside_before.transform;
        assert_eq!(resized_outside.transform, expected);
        assert_eq!(ui.app.engine.undo_label(), Some("Page Size"));

        ui.undo();
        assert_eq!(ui.app.page_size(), original);
        assert_eq!(shape(&ui.app, outside), outside_before);
        assert_eq!(shape(&ui.app, background), background_before);
        assert_eq!(ui.app.engine.last_step_id(), step);
        ui.key(Key::Z, REDO_SHORTCUT);
        assert_eq!(shape(&ui.app, outside), resized_outside);

        ui.undo();
        open(&mut ui);
        ui.click_widget(Role::CheckBox, &tr("bitmap.page_size.relative"));
        enter_width(&mut ui, "0", "80");
        ui.click_widget(Role::Button, &tr("dialog.reset"));
        ui.numeric_input(&width_label, "400");
        assert_eq!(ui.app.engine.last_step_id(), step);
        assert_eq!(ui.app.page_size(), original);

        ui.click_widget(Role::CheckBox, &tr("bitmap.page_size.relative"));
        enter_width(&mut ui, "0", "80");
        ui.click_widget(Role::RadioButton, &tr("fxo.top_left"));
        ui.click_widget(Role::Button, &tr("dialog.ok"));
        assert!((ui.app.page_size().width - 121.92).abs() < 1e-9);
        assert_eq!(ui.app.page_size().height, original.height);
        assert_eq!(shape(&ui.app, outside), outside_before);
        let page = ui.app.doc().page(first).expect("first page");
        assert_eq!(page.layers[0].name, tr("bitmap.page_size.extension_layer"));
        assert_eq!(
            page.layers[0].shapes[0].fill,
            tracedraw_core::Fill::Solid(tracedraw_core::Color::WHITE)
        );
        ui.undo();
        assert_eq!(ui.app.engine.last_step_id(), step);
        assert_eq!(ui.app.page_size(), original);

        let layer_count = ui.app.doc().page(first).expect("first page").layers.len();
        ui.app.run(Command::SetVisible {
            shapes: vec![background],
            visible: false,
        });
        open(&mut ui);
        enter_width(&mut ui, "400", "480");
        ui.click_widget(Role::Button, &tr("dialog.ok"));
        assert!((ui.app.page_size().width - 121.92).abs() < 1e-9);
        assert_eq!(
            ui.app.doc().page(first).expect("first page").layers.len(),
            layer_count
        );
    });
}

#[test]
fn bitmap_move_bar_resizes_only_the_active_artboard_and_undoes_each_change() {
    use crate::app::Units;
    use crate::i18n::tr;
    use egui::accesskit::Role;
    use tracedraw_core::Size;

    let screenshot = std::env::var_os("TRACEDRAW_BITMAP_ARTBOARD_SHOT");
    let mut ui = Workspace::open(screenshot.as_ref().map(|_| Textures::default()));
    let original = Size::new(210.0, 297.0);
    let first = ui.app.page;
    ui.app
        .resize_pages_about_centre(&[first], original, "Page Size");
    let dpi = 300.0;
    let mut metadata = ui.app.doc().metadata.clone();
    metadata.resolution_dpi = dpi;
    ui.app.run(Command::SetMetadata { metadata });
    let first_picture = ui.place(FIRST, ui.app.page_rect().center(), FIRST_COLOR);
    let picture_transform = |app: &App| {
        app.doc()
            .find_shape(first_picture)
            .expect("first page picture")
            .transform
    };
    let first_transform = picture_transform(&ui.app);
    ui.app.add_page();
    let active = ui.app.page;
    assert_ne!(active, first);
    ui.app.units = Units::Millimeters;
    ui.app.settings.page_size_all = true;
    let assert_size = |app: &App, size: Size| {
        assert_eq!(app.page, active);
        assert!((app.page_size().width - size.width).abs() < 1e-9);
        assert_eq!(app.page_size().height, size.height);
        assert_eq!(app.doc().page(first).expect("first page").size, original);
        assert_eq!(picture_transform(app), first_transform);
    };

    ui.click_widget(Role::ComboBox, &tr("toolbar.page_size"));
    ui.click_row_label("A5");
    let preset = Size::new(148.0, 210.0);
    assert_size(&ui.app, preset);

    let width = ui.widget_matching("artboard width in mm", |node| {
        node.role() == Role::TextInput
            && node
                .value()
                .and_then(|value| value.strip_suffix(" mm"))
                .and_then(|value| value.parse::<f64>().ok())
                == Some(preset.width)
    });
    ui.click(width);
    ui.key(Key::A, Modifiers::COMMAND);
    ui.frame(vec![Event::Text("160".into())]);
    ui.key(Key::Enter, Modifiers::NONE);
    let custom = Size::new(160.0, 210.0);
    assert_size(&ui.app, custom);

    ui.click_widget(Role::Button, &tr("dialog.landscape"));
    let landscape = Size::new(custom.height, custom.width);
    assert_size(&ui.app, landscape);
    if let Some(path) = screenshot {
        let shapes = ui.frame(Vec::new());
        let scale = ui.ctx.pixels_per_point();
        let mut frame = Canvas::new(WINDOW[0], WINDOW[1]);
        frame.paint(
            ui.textures.as_ref().expect("captured textures"),
            &ui.ctx.tessellate(shapes, scale),
        );
        frame.save(std::path::Path::new(&path), (0, 0, frame.w, frame.h));
    }

    let revision = ui.app.engine.revision();
    let step = ui.app.engine.last_step_id();
    ui.click_widget(Role::ComboBox, &tr("toolbar.units"));
    ui.click_row_label(&Units::Pixels.label());
    assert_eq!(ui.app.units, Units::Pixels);
    assert_eq!(ui.app.engine.revision(), revision);
    assert_eq!(ui.app.engine.last_step_id(), step);
    assert_size(&ui.app, landscape);

    let width_px = landscape.width * dpi / 25.4;
    let width = ui.widget_matching("artboard width in px", |node| {
        node.role() == Role::TextInput
            && node
                .value()
                .and_then(|value| value.strip_suffix(" px"))
                .and_then(|value| value.parse::<f64>().ok())
                .is_some_and(|value| (value - width_px).abs() <= 0.5)
    });
    ui.click(width);
    ui.key(Key::A, Modifiers::COMMAND);
    ui.frame(vec![Event::Text("1 px".into())]);
    ui.key(Key::Enter, Modifiers::NONE);
    assert_size(&ui.app, Size::new(25.4 / dpi, landscape.height));

    for size in [landscape, custom, preset, original] {
        ui.undo();
        assert_size(&ui.app, size);
    }
}

#[test]
fn bitmap_transform_controls_and_shortcut_work_independently() {
    let mut ui = Workspace::new();
    let at = ui.app.page_rect().center();
    assert!(ui
        .app
        .insert_bitmap_picture(RgbaImage::from_pixel(240, 180, INK), Some(at)));
    let [id] = ui.app.selection.as_slice() else {
        panic!("expected the imported bitmap to be selected");
    };
    let id = *id;
    let original = ui.app.doc().find_shape(id).expect("bitmap").transform;
    let bounds = ui.app.selection_bounds().expect("selected bitmap bounds");
    let frame = ui.app.view.rect_to_screen(bounds);
    let corner = frame.left_top();
    let center = frame.center();
    assert_eq!(
        bitmap_transform_handles(&ui.frame(Vec::new()), frame),
        (0, false)
    );

    let label = crate::i18n::tr("bitmap.move.transform_controls");
    let toggle = ui.widget(egui::accesskit::Role::CheckBox, &label);
    ui.click(toggle);
    assert!(ui.app.bitmap_show_transform_controls);
    assert_eq!(
        bitmap_transform_handles(&ui.frame(Vec::new()), frame),
        (8, false)
    );
    ui.click(toggle);
    assert!(!ui.app.bitmap_show_transform_controls);
    assert_eq!(
        bitmap_transform_handles(&ui.frame(Vec::new()), frame),
        (0, false)
    );

    ui.key(Key::T, Modifiers::COMMAND);
    assert!(ui.app.bitmap_free_transform_active());
    assert!(!ui.app.bitmap_show_transform_controls);
    assert_eq!(
        bitmap_transform_handles(&ui.frame(Vec::new()), frame),
        (8, false)
    );
    ui.drag(center, center + egui::vec2(28.0, 14.0));
    assert!(ui.app.bitmap_object_transform_preview().is_some());
    assert_eq!(
        ui.app.doc().find_shape(id).expect("bitmap").transform,
        original
    );
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(!ui.app.bitmap_free_transform_active());
    assert_eq!(ui.app.selection, vec![id]);
    assert_eq!(
        ui.app.doc().find_shape(id).expect("bitmap").transform,
        original
    );

    ui.key(Key::T, Modifiers::COMMAND);
    ui.drag(corner, corner + egui::vec2(-20.0, -15.0));
    assert!(ui.app.bitmap_object_transform_preview().is_some());
    ui.key(Key::Enter, Modifiers::NONE);
    assert!(!ui.app.bitmap_free_transform_active());
    assert!(!ui.app.bitmap_show_transform_controls);
    assert!(ui.app.selection_bounds().expect("resized bitmap").width() > bounds.width());
    ui.undo();
    assert_eq!(
        ui.app.doc().find_shape(id).expect("bitmap").transform,
        original
    );
}

#[test]
fn undo_cancels_an_unfinished_bitmap_object_transform_before_stepping_history() {
    use crate::app::Drag;
    use tracedraw_core::Affine;

    let mut ui = Workspace::new();
    ui.app.settings.undo_selects_changed = true;
    let center = ui.app.page_rect().center();
    let first = ui.place(FIRST, center, FIRST_COLOR);
    let second = ui.place(SECOND, Point::new(center.x + 85.0, center.y), SECOND_COLOR);
    let transform = |ui: &Workspace, id| ui.app.doc().find_shape(id).expect("bitmap").transform;
    let first_original = transform(&ui, first);
    let second_original = transform(&ui, second);
    ui.app.select(vec![second]);
    ui.app.transform_selection(Affine::translate((10.0, -4.0)));
    let second_moved = transform(&ui, second);
    assert_ne!(second_moved, second_original);
    ui.app.select(vec![first]);
    let checkbox = crate::i18n::tr("bitmap.move.transform_controls");
    ui.click_widget(egui::accesskit::Role::CheckBox, &checkbox);
    let bounds = ui.app.selection_bounds().expect("selected layer bounds");
    let frame = ui.app.view.rect_to_screen(bounds);
    let center = frame.center();
    let right = frame.right_center();
    let outside_corner = frame.right_top() + egui::vec2(10.0, -10.0);
    let offset = outside_corner - center;
    let rotated = center + egui::vec2(-offset.y, offset.x);
    let revision = ui.app.engine.revision();

    for (expected, from, to) in [
        ("move", center, center + egui::vec2(28.0, 14.0)),
        ("scale", right, right + egui::vec2(24.0, 0.0)),
        ("rotate", outside_corner, rotated),
    ] {
        ui.press_at(from);
        ui.frame(vec![Event::PointerMoved(from.lerp(to, 0.5))]);
        ui.frame(vec![Event::PointerMoved(to)]);
        let actual = match ui.app.drag {
            Drag::Move { total, .. } if total.hypot() > 0.0 => "move",
            Drag::Scale { .. } => "scale",
            Drag::Rotate { .. } => "rotate",
            _ => "none",
        };
        assert_eq!(actual, expected);
        assert!(PixelCmd::Undo.enabled(&ui.app));

        ui.undo();
        assert!(matches!(ui.app.drag, Drag::None));
        assert_eq!(ui.app.selection, vec![first]);
        let release = to + egui::vec2(8.0, 5.0);
        ui.frame(vec![Event::PointerMoved(release)]);
        ui.frame(vec![pointer(release, false)]);
        assert!(matches!(ui.app.drag, Drag::None));
        assert_eq!(ui.app.selection, vec![first]);
        assert_eq!(ui.app.engine.revision(), revision);
        assert_eq!(transform(&ui, first), first_original);
        assert_eq!(transform(&ui, second), second_moved);
    }

    ui.undo();
    assert_eq!(ui.app.selection, vec![second]);
    assert_eq!(transform(&ui, first), first_original);
    assert_eq!(transform(&ui, second), second_original);
}

#[test]
fn bitmap_move_controls_make_one_history_step_per_drag() {
    let mut ui = Workspace::new();
    let at = ui.app.page_rect().center();
    assert!(ui
        .app
        .insert_bitmap_picture(RgbaImage::from_pixel(240, 180, INK), Some(at)));
    let id = ui.app.selection[0];
    let transform = |ui: &Workspace| ui.app.doc().find_shape(id).expect("bitmap").transform;
    let frame = |ui: &Workspace| {
        ui.app
            .view
            .rect_to_screen(ui.app.selection_bounds().expect("bounds"))
    };
    let original = transform(&ui);
    let initial = frame(&ui);
    let checkbox = crate::i18n::tr("bitmap.move.transform_controls");
    ui.click_widget(egui::accesskit::Role::CheckBox, &checkbox);

    let right = initial.right_center();
    let to = right + egui::vec2(24.0, 0.0);
    ui.press_at(right);
    let shapes = ui.frame(vec![Event::PointerMoved(to)]);
    let preview = egui::Rect::from_min_max(initial.min, initial.max + egui::vec2(24.0, 0.0));
    assert_eq!(bitmap_transform_handles(&shapes, preview), (8, false));
    assert_eq!(transform(&ui), original);
    ui.frame(vec![pointer(to, false)]);
    let scaled = transform(&ui);
    let resized = frame(&ui);
    assert!(resized.width() > initial.width());
    let outside_corner = resized.right_top() + egui::vec2(10.0, -10.0);
    let offset = outside_corner - resized.center();
    ui.drag(
        outside_corner,
        resized.center() + egui::vec2(-offset.y, offset.x),
    );
    let rotated = transform(&ui);
    assert_ne!(rotated, scaled);
    assert!(!ui.app.bitmap_free_transform_active());

    ui.undo();
    assert_eq!(transform(&ui), scaled);
    ui.undo();
    assert_eq!(transform(&ui), original);
    ui.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(transform(&ui), scaled);
    ui.key(Key::Z, REDO_SHORTCUT);
    assert_eq!(transform(&ui), rotated);
}

#[test]
fn bitmap_object_free_transform_undo_and_redo_stay_in_the_session() {
    let mut ui = Workspace::new();
    let at = ui.app.page_rect().center();
    assert!(ui
        .app
        .insert_bitmap_picture(RgbaImage::from_pixel(240, 180, INK), Some(at)));
    let id = ui.app.selection[0];
    let transform = |ui: &Workspace| ui.app.doc().find_shape(id).expect("bitmap").transform;
    let original = transform(&ui);
    let bounds = ui.app.selection_bounds().expect("selected bitmap bounds");
    let center = ui.app.view.to_screen(bounds.center());
    let moved = center + egui::vec2(28.0, 14.0);

    ui.key(Key::T, Modifiers::COMMAND);
    ui.drag(center, moved);
    let first_step = ui
        .app
        .bitmap_object_transform_preview()
        .expect("first transform");
    ui.drag(moved, moved + egui::vec2(-13.0, 23.0));
    let second_step = ui
        .app
        .bitmap_object_transform_preview()
        .expect("second transform");
    assert_ne!(first_step, second_step);
    assert_eq!(transform(&ui), original);

    ui.undo();
    assert!(ui.app.bitmap_free_transform_active());
    assert_eq!(ui.app.bitmap_object_transform_preview(), Some(first_step));
    assert_eq!(transform(&ui), original);
    ui.key(Key::Z, REDO_SHORTCUT);
    assert!(ui.app.bitmap_free_transform_active());
    assert_eq!(ui.app.bitmap_object_transform_preview(), Some(second_step));
    assert_eq!(transform(&ui), original);

    ui.key(Key::Enter, Modifiers::NONE);
    assert!(!ui.app.bitmap_free_transform_active());
    assert_eq!(transform(&ui), second_step * original);
    ui.undo();
    assert_eq!(transform(&ui), original);
}

#[test]
fn bitmap_pixel_free_transform_waits_for_confirmation() {
    let mut ui = Workspace::new();
    let at = ui.app.page_rect().center();
    assert!(ui
        .app
        .insert_bitmap_picture(RgbaImage::from_pixel(160, 120, INK), Some(at)));
    let [id] = ui.app.selection.as_slice() else {
        panic!("expected the imported bitmap to be selected");
    };
    assert!(ui.app.open_bitmap_pixel_target(*id));
    let edit = ui.app.pixel_edit.as_mut().expect("pixel editor");
    edit.select_bitmap_alpha();
    let original = edit.pi.img.clone();
    let center = ui.app.view.to_screen(edit.to_page(80.0, 60.0));
    let right = ui.app.view.to_screen(edit.to_page(160.0, 60.0));
    ui.frame(Vec::new());

    ui.key(Key::T, Modifiers::COMMAND);
    assert!(ui.app.bitmap_free_transform_active());
    assert!(!ui.app.bitmap_show_transform_controls);
    ui.drag(right, right + egui::vec2(20.0, 0.0));
    let edit = ui.app.pixel_edit.as_ref().expect("pixel editor");
    assert!(edit.placement.sx > 1.0);
    assert_eq!(edit.pi.img, original);
    ui.key(Key::Escape, Modifiers::NONE);
    let edit = ui.app.pixel_edit.as_ref().expect("pixel editor");
    assert!(edit.placement.is_identity());
    assert_eq!(edit.pi.img, original);
    assert!(edit.pi.sel.is_some());

    ui.key(Key::T, Modifiers::COMMAND);
    ui.drag(right, right + egui::vec2(20.0, 0.0));
    let scaled = ui.app.pixel_edit.as_ref().expect("pixel editor").placement;
    ui.drag(center, center + egui::vec2(15.0, 10.0));
    let moved = ui.app.pixel_edit.as_ref().expect("pixel editor").placement;
    assert_ne!(moved, scaled);
    ui.undo();
    assert!(ui.app.bitmap_free_transform_active());
    let edit = ui.app.pixel_edit.as_ref().expect("pixel editor");
    assert_eq!(edit.placement, scaled);
    assert_eq!(edit.pi.img, original);
    ui.key(Key::Z, REDO_SHORTCUT);
    assert!(ui.app.bitmap_free_transform_active());
    let edit = ui.app.pixel_edit.as_ref().expect("pixel editor");
    assert_eq!(edit.placement, moved);
    assert_eq!(edit.pi.img, original);

    ui.key(Key::Enter, Modifiers::NONE);
    let edit = ui.app.pixel_edit.as_ref().expect("pixel editor");
    assert!(!ui.app.bitmap_free_transform_active());
    assert!(edit.placement.is_identity());
    assert!(edit.pi.img.width() > original.width());
    assert!(edit.pi.sel.is_some());
    ui.undo();
    let edit = ui.app.pixel_edit.as_ref().expect("pixel editor");
    assert_eq!(edit.pi.img, original);
}

#[test]
fn bitmap_pixel_free_transform_keeps_its_selection_when_ctrl_clicking_a_thumbnail() {
    let mut ui = Workspace::new();
    let at = ui.app.page_rect().center();
    let id = ui.place(FIRST, at, INK);
    assert!(ui.app.open_bitmap_pixel_target(id));
    let edit = ui.app.pixel_edit.as_mut().expect("pixel editor");
    let mask = crate::pixel_edit::rect_mask(64, 64, (0.0, 16.0), (20.0, 48.0));
    edit.set_selection(mask.clone());
    let source = edit.to_page(10.5, 32.5);
    let destination = edit.to_page(-17.5, 32.5);
    let stationary = edit.to_page(48.5, 32.5);
    let from = ui.app.view.to_screen(source);
    let to = ui.app.view.to_screen(destination);
    ui.frame(Vec::new());

    ui.key(Key::T, Modifiers::COMMAND);
    ui.drag(from, to);
    let moved = ui.app.pixel_edit.as_ref().expect("pixel editor").placement;
    assert!(moved.dx < -20.0);
    let frame = ui.frame(Vec::new());
    ui.ctrl_click(picture_thumbnail(&ui, &frame, FIRST, id));
    let edit = ui.app.pixel_edit.as_ref().expect("pixel editor");
    assert!(ui.app.bitmap_free_transform_active());
    assert_eq!(edit.placement, moved);
    assert_eq!(edit.pi.sel, mask);

    ui.key(Key::Enter, Modifiers::NONE);
    assert!(!ui.app.bitmap_free_transform_active());
    let edit = ui.app.pixel_edit.as_ref().expect("pixel editor");
    let pixel_at = |point| {
        let (x, y) = edit.to_px(point);
        *edit.pi.img.get_pixel(x.floor() as u32, y.floor() as u32)
    };
    assert!(edit.pi.img.width() > 64);
    assert_eq!(pixel_at(destination), INK);
    assert_eq!(pixel_at(source)[3], 0);
    assert_eq!(pixel_at(stationary), INK);
}

#[test]
fn bitmap_file_output_applies_the_free_transform_preview() {
    use crate::ui::dialogs::Dialog;

    let mut ui = Workspace::new();
    ui.app.settings.system_save_dialog = false;
    let (_printers, receiver) = std::sync::mpsc::channel();
    ui.app.printer_fetch = Some(receiver);
    let at = ui.app.page_rect().center();
    assert!(ui
        .app
        .insert_bitmap_picture(RgbaImage::from_pixel(240, 180, INK), Some(at)));
    let id = ui.app.selection[0];
    let transform = |ui: &Workspace| ui.app.doc().find_shape(id).expect("bitmap").transform;
    let original = transform(&ui);
    let center = ui.app.view.to_screen(at);

    ui.key(Key::T, Modifiers::COMMAND);
    ui.drag(center, center + egui::vec2(28.0, 14.0));
    let preview = ui.app.bitmap_object_transform_preview().expect("preview");
    ui.key(Key::S, Modifiers::COMMAND);
    assert!(matches!(ui.app.dialog, Dialog::SaveAs(_)));
    assert!(!ui.app.bitmap_free_transform_active());
    assert_eq!(transform(&ui), preview * original);
    ui.app.dialog = Dialog::None;
    ui.undo();
    assert_eq!(transform(&ui), original);

    assert!(ui.app.open_bitmap_pixel_target(id));
    let edit = ui.app.pixel_edit.as_mut().expect("pixel editor");
    edit.select_bitmap_alpha();
    let bounds = ui.app.view.to_screen(edit.to_page(240.0, 90.0));
    ui.frame(Vec::new());
    ui.key(Key::T, Modifiers::COMMAND);
    ui.drag(bounds, bounds + egui::vec2(24.0, 0.0));
    assert!(
        ui.app
            .pixel_edit
            .as_ref()
            .expect("pixel editor")
            .placement
            .sx
            > 1.0
    );
    ui.key(Key::P, Modifiers::COMMAND);
    assert!(matches!(ui.app.dialog, Dialog::Print(_)));
    assert!(!ui.app.bitmap_free_transform_active());
    let shape = ui.app.doc().find_shape(id).expect("transformed bitmap");
    assert!(matches!(shape.kind, ShapeKind::Bitmap { width_px, .. } if width_px > 240));
}

#[test]
fn bitmap_pixel_transform_property_drag_and_reset_join_preview_history() {
    let mut ui = Workspace::new();
    ui.app.settings.bars.property_icons = false;
    let at = ui.app.page_rect().center();
    assert!(ui
        .app
        .insert_bitmap_picture(RgbaImage::from_pixel(160, 120, INK), Some(at)));
    let id = ui.app.selection[0];
    assert!(ui.app.open_bitmap_pixel_target(id));
    let edit = ui.app.pixel_edit.as_mut().expect("pixel editor");
    edit.select_bitmap_alpha();
    let original = edit.pi.img.clone();
    let session = |ui: &Workspace| ui.app.pixel_edit.as_ref().expect("pixel editor").placement;
    let document_history = ui.app.engine.history_labels();
    assert!(!document_history.0.is_empty());
    ui.frame(Vec::new());

    ui.key(Key::T, Modifiers::COMMAND);
    assert!(ui.app.bitmap_free_transform_active());
    assert!(!PixelCmd::Undo.enabled(&ui.app));
    ui.undo();
    assert_eq!(ui.app.engine.history_labels(), document_history);
    assert!(ui
        .app
        .pixel_edit
        .as_ref()
        .expect("pixel editor")
        .pi
        .sel
        .is_some());

    let rotation = ui.widget_matching("rotation value", |node| {
        node.role() == egui::accesskit::Role::SpinButton
            && node.value().is_some_and(|value| value.ends_with('\u{b0}'))
    });
    ui.drag(rotation, rotation + egui::vec2(36.0, 0.0));
    let rotated = session(&ui);
    assert!(rotated.angle > 0.0);
    ui.undo();
    assert!(session(&ui).is_identity(), "one step for the entire drag");
    assert!(!PixelCmd::Undo.enabled(&ui.app));
    ui.undo();
    assert_eq!(ui.app.engine.history_labels(), document_history);
    ui.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(session(&ui), rotated);

    let reset = crate::i18n::tr("pixel.opt.reset");
    ui.click_widget(egui::accesskit::Role::Button, &reset);
    assert!(session(&ui).is_identity());
    ui.undo();
    assert_eq!(session(&ui), rotated);
    ui.key(Key::Z, REDO_SHORTCUT);
    assert!(session(&ui).is_identity());
    assert!(ui.app.bitmap_free_transform_active());
    assert_eq!(ui.app.engine.history_labels(), document_history);
    assert_eq!(
        ui.app.pixel_edit.as_ref().expect("pixel editor").pi.img,
        original
    );
}

#[test]
fn ordinary_bitmap_move_rotates_just_outside_a_visible_corner() {
    use egui::CursorIcon as C;

    let mut ui = Workspace::new();
    ui.app.settings.crosshair_cursor = false;
    let at = ui.app.page_rect().center();
    assert!(ui
        .app
        .insert_bitmap_picture(RgbaImage::from_pixel(360, 280, INK), Some(at)));
    let [id] = ui.app.selection.as_slice() else {
        panic!("expected the imported bitmap to be selected");
    };
    let id = *id;
    let transform = |app: &App| app.doc().find_shape(id).expect("bitmap layer").transform;
    let original = transform(&ui.app);
    let bounds = ui.app.selection_bounds().expect("selected bitmap bounds");
    let center = ui.app.view.to_screen(bounds.center());
    let controls = crate::i18n::tr("bitmap.move.transform_controls");
    ui.click_widget(egui::accesskit::Role::CheckBox, &controls);
    assert!(ui.app.bitmap_show_transform_controls);

    let frame = ui.app.view.rect_to_screen(bounds);
    let corner = frame.right_top();
    let above = frame.center_top() - egui::vec2(0.0, crate::pixel_edit_app::BOX_KNOB);
    let output = ui.hover_cursor(above);
    assert_eq!(output.cursor_icon, C::Default);
    assert!(output.cursor_image.is_none());
    assert_eq!(ui.hover_cursor(corner).cursor_icon, C::ResizeNeSw);
    assert_eq!(
        ui.hover_cursor(frame.right_center()).cursor_icon,
        C::ResizeHorizontal
    );

    let outside = corner + egui::vec2(10.0, -10.0);
    assert_rotate_cursor(&ui.hover_cursor(outside), ui.ctx.pixels_per_point(), 14);
    let offset = outside - center;
    let release = center + egui::vec2(-offset.y, offset.x);
    ui.press_at(outside);
    assert_rotate_cursor(&ui.hover_cursor(release), ui.ctx.pixels_per_point(), 2);
    assert_eq!(transform(&ui.app), original);
    ui.frame(vec![pointer(release, false)]);

    let probe = original.inverse() * Point::new(bounds.x1, bounds.center().y);
    let turned = transform(&ui.app) * probe;
    let expected = Point::new(bounds.center().x, bounds.center().y - bounds.width() / 2.0);
    assert!(
        (turned - expected).hypot() < 0.02,
        "turned point at {turned:?}"
    );
    ui.undo();
    assert_eq!(transform(&ui.app), original);

    ui.click_widget(egui::accesskit::Role::CheckBox, &controls);
    assert!(!ui.app.bitmap_show_transform_controls);
    let output = ui.hover_cursor(outside);
    assert_eq!(output.cursor_icon, C::Default);
    assert!(output.cursor_image.is_none());
}

#[test]
fn bitmap_object_rotation_reuses_the_layers_and_shows_each_angle() {
    use tracedraw_core::Vec2;

    let mut ui = Workspace::open(Some(Textures::default()));
    let center = ui.app.page_rect().center();
    let lower_color = FIRST_COLOR.0;
    let upper_color = SECOND_COLOR.0;
    let picture_color = Rgba([170, 110, 40, 255]);
    ui.place("Lower", center + Vec2::new(26.0, 4.0), FIRST_COLOR);
    let image = RgbaImage::from_fn(320, 120, |x, y| {
        if (266..294).contains(&x) && (45..75).contains(&y) {
            INK
        } else {
            picture_color
        }
    });
    let prepared = crate::ops::PreparedImage::encode(image).expect("rotation test picture");
    let layer = ui.app.active_layer().expect("picture layer");
    let picture = ui
        .app
        .place_prepared_image(prepared, None, Some((100.0, 100.0)), center, layer)
        .expect("moving picture");
    let upper = ui.place("Upper", center, SECOND_COLOR);
    ui.app.select(vec![picture]);
    let bounds = ui.app.selection_bounds().expect("moving picture bounds");
    let original_ink = center + Vec2::new(30.48, 0.0);
    let lower_sample = center + Vec2::new(28.0, 10.0);
    let original = [
        (original_ink, INK.0),
        (lower_sample, picture_color.0),
        (center, upper_color),
    ];
    ui.assert_canvas_pixels(&original);

    let original_revision = ui.app.engine.revision();
    let cached = ui
        .app
        .bitmap_move_layers(&ui.ctx, BitmapChannel::Rgb, ui.app.canvas_rect)
        .expect("picture layers prepared before Free Transform");
    let regular_renders = ui.app.raster.borrow().render_count();
    ui.key(Key::T, Modifiers::COMMAND);
    let frame = ui.app.bitmap_object_handle_rect(bounds);
    let start = frame.right_top() + egui::vec2(10.0, -10.0);
    let offset = start - frame.center();
    ui.press_at(start);
    let right_angle = frame.center() + egui::vec2(-offset.y, offset.x);
    let first_frame = ui.frame(vec![Event::PointerMoved(right_angle)]);
    let first_ink = center + Vec2::new(0.0, -30.48);
    ui.assert_canvas_pixels_in_frame(
        first_frame,
        &[
            (first_ink, INK.0),
            (original_ink, lower_color),
            (lower_sample, lower_color),
            (center, upper_color),
        ],
    );
    assert_eq!(ui.app.raster.borrow().render_count(), regular_renders);

    let (sin, cos) = std::f32::consts::FRAC_PI_3.sin_cos();
    let next = frame.center()
        + egui::vec2(
            offset.x * cos - offset.y * sin,
            offset.x * sin + offset.y * cos,
        );
    let next_frame = ui.frame(vec![Event::PointerMoved(next)]);
    let second_ink = center + Vec2::new(30.48 * f64::from(cos), -30.48 * f64::from(sin));
    ui.assert_canvas_pixels_in_frame(
        next_frame,
        &[
            (second_ink, INK.0),
            (original_ink, lower_color),
            (lower_sample, lower_color),
            (center, upper_color),
        ],
    );
    let current = ui
        .app
        .bitmap_move_layers(&ui.ctx, BitmapChannel::Rgb, ui.app.canvas_rect)
        .expect("cached preview at the next angle");
    assert!(std::rc::Rc::ptr_eq(&current, &cached));
    assert_eq!(ui.app.raster.borrow().render_count(), regular_renders);
    assert_eq!(ui.app.engine.revision(), original_revision);

    ui.frame(vec![pointer(next, false)]);
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(!ui.app.bitmap_free_transform_active());
    assert_eq!(ui.app.engine.revision(), original_revision);
    ui.assert_canvas_pixels(&original);

    // Keep the old page texture on screen in the renderer after Enter.
    // The canvas must show the committed angle while that render waits.
    #[cfg(not(target_arch = "wasm32"))]
    {
        let hold = std::sync::Arc::new(std::sync::Mutex::new(()));
        let held = hold.lock().expect("hold background render");
        ui.app.raster.borrow_mut().hold_renders(hold.clone());
        let regular_renders = ui.app.raster.borrow().render_count();
        ui.key(Key::T, Modifiers::COMMAND);
        ui.drag(start, next);
        assert_eq!(ui.app.raster.borrow().render_count(), regular_renders);
        let committed = ui.frame(vec![Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        assert!(!ui.app.bitmap_free_transform_active());
        assert_eq!(
            ui.app.raster.borrow().shown_revision(),
            Some(original_revision)
        );
        let rotated = [
            (second_ink, INK.0),
            (original_ink, lower_color),
            (lower_sample, lower_color),
            (center, upper_color),
        ];
        ui.assert_canvas_pixels_in_frame(committed, &rotated);

        // A drag on the top picture takes over immediately, even while the
        // renderer still holds the page from before the rotation.
        ui.app.select(Vec::new());
        ui.app.snap.off = true;
        let destination = center + Vec2::new(29.0, 0.0);
        let from = ui.app.view.to_screen(center);
        let to = ui.app.view.to_screen(destination);
        ui.press_at(from);
        let dragging = ui.frame(vec![Event::PointerMoved(to)]);
        assert_eq!(ui.app.selection, [upper]);
        let delta = ui.app.view.to_page(to) - ui.app.view.to_page(from);
        assert!(matches!(ui.app.drag, crate::app::Drag::Move { total, .. }
            if (total - delta).hypot() < 1e-5));
        // Sample the paint away from the selection's centre handle.
        let sample = Vec2::new(-6.0, 5.0);
        ui.assert_canvas_pixels_in_frame(
            dragging,
            &[
                (center + sample, picture_color.0),
                (destination + sample, upper_color),
            ],
        );
        ui.frame(vec![pointer(to, false)]);
        drop(held);
        ui.undo();
        ui.assert_canvas_pixels(&rotated);
        assert_eq!(
            ui.app.raster.borrow().shown_revision(),
            Some(ui.app.engine.revision())
        );
        ui.undo();
        ui.assert_canvas_pixels(&original);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn magnified_bitmap_rotation_follows_the_first_motion_then_resamples_document_pixels() {
    use std::sync::{Arc, Mutex};
    use tracedraw_core::Vec2;

    for (zoom, finish) in [(1.0, Key::Enter), (6.0, Key::Escape)] {
        let mut ui = Workspace::open(Some(Textures::default()));
        let dpi = ui.app.document_dpi();
        let unit = 25.4 / dpi;
        let page = ui.app.page_rect();
        let center = page.center();
        let center = Point::new(
            (center.x / unit).round() * unit,
            page.y1 - ((page.y1 - center.y) / unit).round() * unit,
        );
        let image = RgbaImage::from_fn(72, 48, |x, y| {
            if (48..64).contains(&x) && (12..26).contains(&y) {
                INK
            } else if x < 24 && (x / 4) % 2 == 0 {
                SECOND_COLOR
            } else {
                FIRST_COLOR
            }
        });
        let source = crate::ops::PreparedImage::encode_for_bitmap(image).expect("striped picture");
        let layer = ui.app.active_layer().expect("bitmap layer");
        let id = ui
            .app
            .place_prepared_image(source, None, Some((dpi, dpi)), center, layer)
            .expect("selected picture");
        let view = ui.app.view;
        ui.app
            .view
            .zoom_at(view.to_screen(center), zoom / (unit as f32 * view.zoom));
        ui.app.show_bitmap_pixel_grid = true;
        let marker = Vec2::new(18.5, 3.5) * unit;
        let stripe = Vec2::new(-26.5, 3.5) * unit;
        let clockwise = |offset: Vec2| center + Vec2::new(offset.y, -offset.x);
        let original = [(center + marker, INK.0), (center + stripe, SECOND_COLOR.0)];
        let rotated = [
            (clockwise(marker), INK.0),
            (clockwise(stripe), SECOND_COLOR.0),
            (center + marker, FIRST_COLOR.0),
        ];
        ui.assert_canvas_pixels(&original);
        ui.key(Key::T, Modifiers::COMMAND);
        let outline = ui
            .app
            .bitmap_object_handle_rect(ui.app.selection_bounds().expect("bounds"));
        let start = outline.right_top() + egui::vec2(10.0, -10.0);
        let offset = start - outline.center();
        let end = outline.center() + egui::vec2(-offset.y, offset.x);
        ui.press_at(start);
        let completed = ui.app.raster.borrow().render_count();
        let held = Arc::new(Mutex::new(()));
        let lock = (zoom == 1.0).then(|| held.lock().expect("block the large document render"));
        if lock.is_some() {
            ui.app.raster.borrow_mut().hold_renders(held.clone());
        }
        let first = ui.frame(vec![Event::PointerMoved(end)]);
        ui.assert_canvas_pixels_in_frame(first, &rotated);
        assert_eq!(ui.app.raster.borrow().render_count(), completed);
        let affine = ui.app.bitmap_object_transform_preview().expect("rotation");
        let exact = |ui: &Workspace| {
            ui.app.raster.borrow().shows_preview(
                ui.app.page,
                ui.app.engine.revision(),
                &[id],
                affine,
            )
        };
        let released = ui.frame(vec![pointer(end, false)]);
        ui.assert_canvas_pixels_in_frame(released, &rotated);
        if lock.is_some() {
            assert!(
                !exact(&ui),
                "the cached layer is still showing the new angle"
            );
        }
        drop(lock);
        ui.assert_canvas_pixels(&rotated);
        assert!(
            exact(&ui),
            "the exact document pixels replaced the cached layer"
        );
        ui.key(finish, Modifiers::NONE);
        if finish == Key::Enter {
            ui.assert_canvas_pixels(&rotated);
            ui.undo();
        }
        ui.assert_canvas_pixels(&original);
    }
}

#[test]
fn bitmap_rotation_reuses_the_preview_with_fill_opacity() {
    use crate::bitmap_layer_appearance::{self, Change};
    use tracedraw_core::Vec2;

    let mut ui = Workspace::open(Some(Textures::default()));
    let center = ui.app.page_rect().center();
    let backdrop = ui.place("Backdrop", center, SECOND_COLOR);
    // A blend under the active picture requires the split page surfaces.
    assert!(bitmap_layer_appearance::apply(
        &mut ui.app,
        backdrop,
        Change::Blend(bitmap_layer_appearance::BlendMode::Multiply)
    ));
    let image = RgbaImage::from_fn(128, 32, |x, _| {
        if (96..112).contains(&x) {
            INK
        } else {
            FIRST_COLOR
        }
    });
    let prepared = crate::ops::PreparedImage::encode(image).expect("rotation test picture");
    let layer = ui.app.active_layer().expect("active picture layer");
    let picture = ui
        .app
        .place_prepared_image(prepared, None, Some((128.0, 128.0)), center, layer)
        .expect("placed picture");
    assert!(bitmap_layer_appearance::apply(
        &mut ui.app,
        picture,
        Change::Fill(0.5)
    ));
    assert!(bitmap_layer_appearance::apply(
        &mut ui.app,
        picture,
        Change::Opacity(0.8)
    ));

    let distance = 25.4 * (104.0 / 128.0 - 0.5);
    let probe = center + Vec2::new(distance, 0.0);
    let turned_probe = center + Vec2::new(0.0, -distance);
    let blended_ink = [102, 104, 58, 255];
    ui.assert_canvas_pixels(&[(probe, blended_ink), (turned_probe, SECOND_COLOR.0)]);

    let bounds = ui.app.selection_bounds().expect("picture bounds");
    ui.key(Key::T, Modifiers::COMMAND);
    let frame = ui.app.bitmap_object_handle_rect(bounds);
    let start = frame.right_top() + egui::vec2(10.0, -10.0);
    let offset = start - frame.center();
    ui.press_at(start);
    let cached = ui
        .app
        .preview_bitmap_object(&ui.ctx, BitmapChannel::Rgb, true)
        .expect("cached picture with fill opacity");
    let before = cached.stack.below_raster.borrow().render_count();
    assert!(
        before > 0,
        "backdrop already prepared when the handles appear"
    );
    let end = frame.center() + egui::vec2(-offset.y, offset.x);
    let shapes = ui.frame(vec![Event::PointerMoved(end)]);
    assert_eq!(cached.stack.below_raster.borrow().render_count(), before);
    ui.assert_canvas_pixels_in_frame(
        shapes,
        &[(turned_probe, blended_ink), (probe, SECOND_COLOR.0)],
    );
    let next = ui
        .app
        .preview_bitmap_object(&ui.ctx, BitmapChannel::Rgb, true);
    assert!(next.is_some_and(|next| std::rc::Rc::ptr_eq(&cached, &next)));

    ui.frame(vec![pointer(end, false)]);
    ui.key(Key::Enter, Modifiers::NONE);
    ui.assert_canvas_pixels(&[(turned_probe, blended_ink), (probe, SECOND_COLOR.0)]);
    ui.undo();
    ui.assert_canvas_pixels(&[(probe, blended_ink), (turned_probe, SECOND_COLOR.0)]);
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
fn bitmap_picture_moves_on_the_first_drag_frame_and_stays_at_release() {
    use tracedraw_core::Vec2;

    let mut ui = Workspace::open(Some(Textures::default()));
    let center = ui.app.page_rect().center();
    let origin = center - Vec2::new(25.0, 0.0);
    let last_motion = center + Vec2::new(10.0, 0.0);
    let target = center + Vec2::new(25.0, 0.0);
    let ground = Rgba([232, 220, 201, 255]);
    assert!(ui
        .app
        .insert_bitmap_picture(RgbaImage::from_pixel(300, 120, ground), Some(center)));
    let image = RgbaImage::from_fn(100, 90, |x, y| {
        if (16..84).contains(&x) && (25..75).contains(&y) {
            Rgba([0, 0, 0, 255])
        } else {
            Rgba([0; 4])
        }
    });
    let offset_in_image = Vec2::new(0.0, -5.0 * 25.4 / crate::image_dpi::DEFAULT_DPI);
    assert!(ui
        .app
        .insert_bitmap_picture(image, Some(origin - offset_in_image)));
    let [picture] = ui.app.selection.as_slice() else {
        panic!("one selected picture");
    };
    let picture = *picture;
    ui.app.snap.off = true;
    assert!(!ui.app.settings.live_transform_preview);
    assert!(!ui.app.bitmap_show_transform_controls);
    // Sample inside the image, clear of the pointer and snapping overlays.
    let offset = Vec2::new(0.0, 4.0);
    let black = [0, 0, 0, 255];
    let original = [(origin + offset, black), (target + offset, ground.0)];
    let moving = [
        (origin + offset, ground.0),
        (last_motion + offset, black),
        (target + offset, ground.0),
    ];
    let moved = [
        (origin + offset, ground.0),
        (last_motion + offset, ground.0),
        (target + offset, black),
    ];
    ui.assert_canvas_pixels(&original);

    let revision = ui.app.engine.revision();
    let previous_step = ui.app.engine.last_step_id();
    let shape = ui.app.doc().find_shape(picture).expect("original picture");
    let ShapeKind::Bitmap { rect, .. } = &shape.kind else {
        panic!("picture bitmap");
    };
    let original_transform = shape.transform;
    let screen_bounds = ui
        .app
        .view
        .rect_to_screen(original_transform.transform_rect_bbox(*rect));
    let from = ui.app.view.to_screen(origin);
    ui.app.select(Vec::new());
    ui.click(from);
    assert!(matches!(ui.app.drag, crate::app::Drag::None));
    assert_eq!(ui.app.selection, vec![picture]);
    assert_eq!(ui.app.engine.last_step_id(), previous_step);
    ui.app.select(Vec::new());

    let hold = std::sync::Arc::new(std::sync::Mutex::new(()));
    let held = hold.lock().expect("hold regular page renders");
    ui.app.raster.borrow_mut().hold_renders(hold.clone());
    ui.press_at(from);
    let small_motion = egui::vec2(2.0, 0.0);
    let first = from + small_motion;
    let expected_delta = ui.app.view.to_page(first) - ui.app.view.to_page(from);
    let dragging = ui.frame(vec![Event::PointerMoved(first)]);
    assert!(matches!(ui.app.drag, crate::app::Drag::Move { total, .. }
        if (total - expected_delta).hypot() < 1e-6));
    assert_eq!(ui.app.selection, vec![picture]);
    assert!(ui.app.bitmap_object_mode());
    assert_eq!(ui.app.engine.revision(), revision);
    let expected_bounds = screen_bounds.translate(small_motion);
    assert!(
        dragging.iter().any(|clipped| {
            matches!(&clipped.shape, egui::Shape::Mesh(mesh) if {
                let bounds = mesh.calc_bounds();
                bounds.min.distance(expected_bounds.min) < 0.01
                    && bounds.max.distance(expected_bounds.max) < 0.01
            })
        }),
        "the picture preview follows the initial two points of motion"
    );
    let outline = crate::theme::Tokens::DRAG_OUTLINE;
    assert!(dragging.iter().all(|clipped| match &clipped.shape {
        egui::Shape::Path(path) => path.stroke.color != egui::epaint::ColorMode::Solid(outline),
        egui::Shape::LineSegment { stroke, .. } => stroke.color != outline,
        _ => true,
    }));

    let dragging = ui.frame(vec![Event::PointerMoved(
        ui.app.view.to_screen(last_motion),
    )]);
    ui.assert_canvas_pixels_in_frame(dragging, &moving);
    assert_eq!(ui.app.engine.last_step_id(), previous_step);

    // This release carries the new position on its own, without a move event.
    // Defer the regular page render including its small-region redraw path.
    let to = ui.app.view.to_screen(target);
    ui.app.raster.borrow_mut().defer = true;
    let released = ui.frame(vec![pointer(to, false)]);
    ui.app.raster.borrow_mut().defer = false;
    assert!(matches!(ui.app.drag, crate::app::Drag::None));
    let move_step = ui.app.engine.last_step_id().expect("committed move");
    assert_eq!(ui.app.engine.step_below(move_step), previous_step);
    let expected_delta = ui.app.view.to_page(to) - ui.app.view.to_page(from);
    let shape = ui.app.doc().find_shape(picture).expect("moved picture");
    assert_eq!(
        shape.transform,
        tracedraw_core::Affine::translate(expected_delta) * original_transform
    );
    assert_eq!(ui.app.raster.borrow().shown_revision(), Some(revision));
    ui.assert_canvas_pixels_in_frame(released, &moved);
    drop(held);
    ui.assert_canvas_pixels(&moved);
    ui.undo();
    assert_eq!(ui.app.engine.last_step_id(), previous_step);
    ui.assert_canvas_pixels(&original);

    ui.key(Key::T, Modifiers::COMMAND);
    let content_size = Vec2::new(68.0, 50.0) * (25.4 / crate::image_dpi::DEFAULT_DPI);
    let content_bounds =
        tracedraw_core::Rect::from_center_size(origin, (content_size.x, content_size.y));
    let expected = ui.app.view.rect_to_screen(content_bounds);
    let controls = ui.frame(Vec::new());
    assert_eq!(bitmap_transform_handles(&controls, expected), (8, false));
    if let Some(path) = std::env::var_os("TRACEDRAW_BITMAP_TRANSFORM_SHOT") {
        let scale = ui.ctx.pixels_per_point();
        let mut frame = Canvas::new(WINDOW[0], WINDOW[1]);
        frame.paint(
            ui.textures.as_ref().expect("captured textures"),
            &ui.ctx.tessellate(controls, scale),
        );
        frame.save(std::path::Path::new(&path), (0, 0, frame.w, frame.h));
    }
}

#[test]
fn bitmap_picture_moves_when_the_first_motion_and_release_share_a_frame() {
    let mut ui = Workspace::new();
    let center = ui.app.page_rect().center();
    assert!(ui
        .app
        .insert_bitmap_picture(RgbaImage::from_pixel(80, 80, INK), Some(center)));
    let [picture] = ui.app.selection.as_slice() else {
        panic!("one selected picture");
    };
    let picture = *picture;
    let position = |ui: &Workspace| ui.app.doc().find_shape(picture).expect("picture").transform;
    let initial = position(&ui);
    let previous = ui.app.engine.last_step_id();
    ui.app.snap.off = true;
    let from = ui.app.view.to_screen(center);
    let to = from + egui::vec2(3.0, 2.0);
    let delta = ui.app.view.to_page(to) - ui.app.view.to_page(from);
    for batch_press in [false, true] {
        ui.app.select(Vec::new());
        ui.frame(vec![Event::PointerMoved(from)]);
        let mut events = Vec::new();
        if batch_press {
            events.push(pointer(from, true));
        } else {
            ui.frame(vec![pointer(from, true)]);
        }
        events.extend([Event::PointerMoved(from.lerp(to, 0.5)), pointer(to, false)]);
        ui.frame(events);
        assert_eq!(ui.app.selection, vec![picture]);
        assert!(matches!(ui.app.drag, crate::app::Drag::None));
        assert_eq!(
            position(&ui),
            tracedraw_core::Affine::translate(delta) * initial
        );
        let moved = ui.app.engine.last_step_id().expect("committed move");
        assert_eq!(ui.app.engine.step_below(moved), previous);
        ui.undo();
        assert_eq!(position(&ui), initial);
    }
}

fn centered_bitmap_rectangle(device_scale: f32) -> (Workspace, ShapeId, Point) {
    use crate::app::EditorKind;
    use crate::bitmap_layer_locks::{self, Lock};
    use crate::new_document::{self, NewDocState};
    use tracedraw_core::Vec2;

    let mut ui = Workspace::open(Some(Textures::default()));
    ui.native_pixels_per_point = Some(device_scale);
    let mut state = NewDocState::from_settings(&ui.app.settings.new_document, "Artwork".into());
    state.editor = EditorKind::Bitmap;
    state.settings.values.width_mm = 127.0;
    state.settings.values.height_mm = 101.6;
    state.settings.values.dpi = 72.0;
    new_document::create(&mut ui.app, &state);
    ui.frame(Vec::new());
    ui.app.zoom_to_page();
    ui.frame(Vec::new());
    assert_eq!(ui.ctx.pixels_per_point(), device_scale);
    let background = ui.app.doc().pages[0]
        .layers
        .iter()
        .flat_map(|layer| &layer.shapes)
        .find(|shape| bitmap_layer_locks::is_background(shape))
        .expect("default white bitmap background");
    assert!(bitmap_layer_locks::is_set(background, Lock::Position));

    let ink = [0, 0, 0, 255];
    ui.app.choose_bitmap_tool(PixelTool::Shape);
    ui.app
        .pixel_edit
        .as_mut()
        .expect("shape tool settings")
        .set_bitmap_foreground(ink);
    ui.frame(Vec::new());
    let center = ui.app.page_rect().center();
    let pixel = 25.4 / ui.app.document_dpi();
    let half_size = Vec2::new(18.0, 14.0) * pixel;
    let view = ui.app.view;
    assert!(
        f64::from(view.zoom * device_scale) * pixel < crate::bitmap_pixel_grid::MIN_DEVICE_ZOOM
    );
    ui.drag(
        view.to_screen(center - half_size),
        view.to_screen(center + half_size),
    );
    let [rectangle] = ui.app.selection.as_slice() else {
        panic!("one new rectangle");
    };
    let rectangle = *rectangle;
    ui.app.choose_bitmap_tool(PixelTool::Move);
    ui.app.select(Vec::new());
    ui.assert_canvas_pixels(&[(center, ink), (center + half_size * 2.0, [255; 4])]);
    (ui, rectangle, center)
}

#[test]
fn an_unselected_bitmap_rectangle_follows_the_first_pixel_of_motion() {
    use tracedraw_core::Affine;

    let device_scale = 1.25;
    let (mut ui, rectangle, center) = centered_bitmap_rectangle(device_scale);
    let view = ui.app.view;
    let screen = view.to_screen(center);
    let device_x = (screen.x * device_scale).round() as i32;
    let y = (screen.y * device_scale).round() / device_scale;
    let (from, first_pixel) = (device_x - 2..=device_x + 2)
        .find_map(|x| {
            let from = Pos2::new(x as f32 / device_scale, y);
            let to = Pos2::new((x + 1) as f32 / device_scale, y);
            // Both positions are whole device pixels. At 125% the rounded
            // points can subtract to barely less than one device pixel.
            (from.distance_sq(to) * device_scale.powi(2) < 1.0).then_some((from, to))
        })
        .expect("one device pixel with a rounded down distance");
    let position = |ui: &Workspace| {
        ui.app
            .doc()
            .find_shape(rectangle)
            .expect("rectangle")
            .transform
    };
    let initial = position(&ui);
    let previous_step = ui.app.engine.last_step_id();

    ui.click(from);
    assert_eq!(ui.app.selection, vec![rectangle]);
    assert_eq!(ui.app.engine.last_step_id(), previous_step);

    assert!(ui.app.snap_enabled() && ui.app.snap.page);
    ui.app.select(Vec::new());
    ui.press_at(from);
    ui.frame(vec![Event::PointerMoved(first_pixel)]);
    let delta = view.to_page(first_pixel) - view.to_page(from);
    assert_eq!(ui.app.selection, vec![rectangle]);
    assert!(
        matches!(ui.app.drag, crate::app::Drag::Move { total, .. }
            if (total - delta).hypot() < 1e-6),
        "first motion: {:?}",
        ui.app.drag,
    );
    assert_eq!(ui.app.engine.last_step_id(), previous_step);
    ui.frame(vec![pointer(first_pixel, false)]);
    assert_eq!(position(&ui), Affine::translate(delta) * initial);
    let moved = ui.app.engine.last_step_id().expect("committed move");
    assert_eq!(ui.app.engine.step_below(moved), previous_step);
    ui.undo();
    assert_eq!(position(&ui), initial);
    assert_eq!(ui.app.engine.last_step_id(), previous_step);

    ui.app.select(Vec::new());
    ui.press_at(from);
    let radius = ui.app.snap_tolerance();
    let away = from + egui::vec2(radius as f32 * view.zoom + 12.0, 0.0);
    ui.frame(vec![Event::PointerMoved(away)]);
    assert!(matches!(ui.app.drag, crate::app::Drag::Move { total, .. } if total.x > radius));
    ui.frame(vec![Event::PointerMoved(first_pixel)]);
    assert!(matches!(ui.app.drag, crate::app::Drag::Move { total, .. } if total.x.abs() < 1e-6));
    ui.frame(vec![pointer(first_pixel, false)]);
    assert_eq!(position(&ui), initial);
    assert_eq!(ui.app.engine.last_step_id(), previous_step);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn switching_bitmap_pages_shows_the_current_page_while_its_render_waits() {
    let mut ui = Workspace::open(Some(Textures::default()));
    let center = ui.app.page_rect().center();
    ui.place(FIRST, center, FIRST_COLOR);
    ui.app.add_page();
    ui.place(SECOND, center, SECOND_COLOR);
    ui.app.goto_page(0);
    ui.assert_canvas_pixels(&[(center, FIRST_COLOR.0)]);
    let revision = ui.app.engine.revision();
    let hold = std::sync::Arc::new(std::sync::Mutex::new(()));
    let held = hold.lock().expect("hold page render");
    ui.app.raster.borrow_mut().hold_renders(hold.clone());
    ui.app.goto_page(1);
    assert_eq!(ui.app.engine.revision(), revision);
    let switched = ui.frame(Vec::new());
    ui.assert_canvas_pixels_in_frame(switched, &[(center, SECOND_COLOR.0)]);
    drop(held);
}

#[test]
fn moving_an_unselected_picture_reuses_its_layers_on_the_first_frame() {
    use crate::new_document::{self, NewDocState};
    use tracedraw_core::Vec2;

    let mut ui = Workspace::open(Some(Textures::default()));
    let mut state = NewDocState::from_settings(&ui.app.settings.new_document, "Artwork".into());
    state.editor = crate::app::EditorKind::Bitmap;
    state.settings.values.width_mm = 240.0;
    state.settings.values.height_mm = 180.0;
    state.settings.values.dpi = 150.0;
    new_document::create(&mut ui.app, &state);
    ui.frame(Vec::new());
    ui.app.zoom_to_page();
    ui.frame(Vec::new());
    let center = ui.app.page_rect().center();
    let image = RgbaImage::from_fn(256, 192, |x, y| {
        if (32..224).contains(&x) && (32..160).contains(&y) {
            INK
        } else {
            Rgba([0; 4])
        }
    });
    assert!(ui
        .app
        .insert_bitmap_picture(RgbaImage::from_pixel(600, 480, FIRST_COLOR), Some(center)));
    assert!(ui.app.insert_bitmap_picture(image, Some(center)));
    let picture = ui.app.selection[0];
    let bounds = ui.app.selection_bounds().expect("visible image bounds");
    ui.place("Upper", center, SECOND_COLOR);
    ui.app.select(Vec::new());
    let probe = center + Vec2::new(bounds.width() * 0.35, 0.0);
    ui.assert_canvas_pixels(&[(center, SECOND_COLOR.0), (probe, INK.0)]);
    let renders = ui.app.raster.borrow().render_count();
    let previous_textures = ui
        .textures
        .as_ref()
        .expect("screen textures")
        .0
        .keys()
        .copied()
        .collect::<std::collections::HashSet<_>>();
    let from = ui.app.view.to_screen(probe);
    let to = from + egui::vec2(1.0, 0.0);
    // The window can coalesce the press and the first physical pixel into one frame.
    let input = Workspace::input(vec![pointer(from, true), Event::PointerMoved(to)], None);
    let output = ui.ctx.run_ui(input, |root| super::root(&mut ui.app, root));
    assert_eq!(ui.app.selection, [picture]);
    assert!(
        output.textures_delta.set.iter().all(|(id, delta)| {
            previous_textures.contains(id)
                || delta
                    .iter()
                    .all(|part| part.image.width().max(part.image.height()) < 128)
        }),
        "first motion uploaded a new picture or page texture"
    );
    let first = ui.capture_frame(output).shapes;
    let original = ui.app.doc().find_shape(picture).expect("picture");
    let ShapeKind::Bitmap { rect, .. } = original.kind else {
        panic!("bitmap")
    };
    let expected = ui
        .app
        .view
        .rect_to_screen(original.transform.transform_rect_bbox(rect))
        .translate(to - from);
    assert!(first.iter().any(|s| matches!(&s.shape, egui::Shape::Mesh(m) if
        previous_textures.contains(&m.texture_id) && m.calc_bounds().min.distance(expected.min) < 0.01
        && m.calc_bounds().max.distance(expected.max) < 0.01)));
    let end = from + egui::vec2(ui.app.view.zoom * bounds.width() as f32, 0.0);
    let moving = ui.frame(vec![Event::PointerMoved(end)]);
    let crate::app::Drag::Move { total, .. } = ui.app.drag else {
        panic!("moving picture")
    };
    // Sample inside the moved image, clear of the pointer and its tool overlay.
    let moved_ink = center + total + Vec2::new(-5.0, 6.0);
    ui.assert_canvas_pixels_in_frame(
        moving,
        &[
            (center, SECOND_COLOR.0),
            (probe, FIRST_COLOR.0),
            (moved_ink, INK.0),
        ],
    );
    assert_eq!(ui.app.raster.borrow().render_count(), renders);
}

#[test]
fn bitmap_picture_press_keeps_a_multiple_selection_together() {
    use tracedraw_core::{Affine, Vec2};

    let mut ui = Workspace::new();
    ui.app.snap.off = true;
    let center = ui.app.page_rect().center();
    let view = ui.app.view;
    let positions = [center - Vec2::new(20.0, 0.0), center + Vec2::new(20.0, 0.0)];
    let ids = positions.map(|at| {
        assert!(ui
            .app
            .insert_bitmap_picture(RgbaImage::from_pixel(100, 100, INK), Some(at)));
        ui.app.selection[0]
    });
    ui.app.select(ids.to_vec());
    let transforms =
        |ui: &Workspace| ids.map(|id| ui.app.doc().find_shape(id).expect("picture").transform);
    let before = transforms(&ui);
    let previous = ui.app.engine.last_step_id();
    let from = view.to_screen(positions[0]);
    ui.press_at(from);
    let to = from + egui::vec2(1.0, 0.0);
    ui.frame(vec![Event::PointerMoved(to)]);
    let delta = view.to_page(to) - view.to_page(from);
    assert!(
        matches!(ui.app.drag, crate::app::Drag::Move { total, .. } if (total - delta).hypot() < 1e-6)
    );
    assert_eq!(ui.app.selection, ids);
    ui.frame(vec![pointer(to, false)]);
    assert_eq!(
        transforms(&ui),
        before.map(|t| Affine::translate(delta) * t)
    );
    let step = ui.app.engine.last_step_id().expect("moved pictures");
    assert_eq!(ui.app.engine.step_below(step), previous);
    ui.undo();
    assert_eq!(transforms(&ui), before);
}

#[test]
fn bitmap_picture_leaves_a_nearby_page_alignment_one_axis_at_a_time() {
    use tracedraw_core::Vec2;

    let mut ui = Workspace::new();
    let view = ui.app.view;
    let page_center = ui.app.page_rect().center();
    let center_on_screen = view.to_screen(page_center) + egui::vec2(3.0, 4.0);
    let center = view.to_page(center_on_screen);
    assert!(ui
        .app
        .insert_bitmap_picture(RgbaImage::from_pixel(230, 180, INK), Some(center)));
    let id = ui.app.selection[0];
    let bounds = ui.app.selection_bounds().expect("imported picture bounds");
    // Grab its interior, away from the centre handle which snaps to its own start.
    let grab = center + Vec2::new(bounds.width() * 0.24, bounds.height() * 0.22);
    let from = view.to_screen(grab);
    assert!(ui.app.selection_snap_source(grab).is_none());
    let original = ui
        .app
        .doc()
        .find_shape(id)
        .expect("imported picture")
        .transform;
    assert!(ui.app.snap_enabled() && ui.app.snap.page);
    let standard_snap = ui.app.snap_move_from(None, bounds, Vec2::ZERO, None);
    assert!((standard_snap - (page_center - center)).hypot() < 1e-5);
    assert!(standard_snap.x.abs() * f64::from(view.zoom) > 1.0);
    let previous = ui.app.engine.last_step_id();
    ui.app.select(Vec::new());
    ui.press_at(from);

    let move_to = |ui: &mut Workspace, offset: egui::Vec2| {
        let at = from + offset;
        ui.frame(vec![Event::PointerMoved(at)]);
        let crate::app::Drag::Move { total, .. } = ui.app.drag else {
            panic!("active picture drag");
        };
        (total, view.to_page(at) - view.to_page(from))
    };
    for x in [1.0, 2.0, 3.0] {
        let (shown, pointer) = move_to(&mut ui, egui::vec2(x, x));
        assert!((shown - pointer).hypot() < 1e-6);
    }
    assert_eq!(ui.app.selection, [id]);
    let leave = (ui.app.snap_tolerance() * f64::from(view.zoom)) as f32 + 8.0;
    move_to(&mut ui, egui::vec2(leave, 2.0));
    let (shown, raw_delta) = move_to(&mut ui, egui::vec2(-2.0, 2.0));
    assert!((shown.x - standard_snap.x).abs() < 1e-6);
    assert!((shown.y - raw_delta.y).abs() < 1e-6);
    move_to(&mut ui, egui::vec2(-2.0, leave));
    let (shown, _) = move_to(&mut ui, egui::vec2(-2.0, -2.0));
    assert!((shown - standard_snap).hypot() < 1e-6);
    ui.frame(vec![pointer(from + egui::vec2(-2.0, -2.0), false)]);
    let moved = ui.app.engine.last_step_id().expect("committed move");
    assert_eq!(ui.app.engine.step_below(moved), previous);
    ui.undo();
    assert_eq!(
        ui.app
            .doc()
            .find_shape(id)
            .expect("restored picture")
            .transform,
        original
    );
}

#[test]
fn an_unselected_bitmap_rectangle_follows_a_same_frame_motion_outside_the_canvas() {
    use tracedraw_core::Affine;

    let (mut ui, rectangle, center) = centered_bitmap_rectangle(1.25);
    ui.app.snap.off = true;
    ui.app.settings.auto_pan = false;
    let view = ui.app.view;
    let from = view.to_screen(center);
    let canvas = ui.app.canvas_rect;
    let outside = Pos2::new(canvas.left() - 6.0, from.y);
    assert!(!canvas.contains(outside));
    let position = |ui: &Workspace| {
        ui.app
            .doc()
            .find_shape(rectangle)
            .expect("rectangle")
            .transform
    };
    let initial = position(&ui);
    let previous_step = ui.app.engine.last_step_id();

    ui.frame(vec![Event::PointerMoved(from)]);
    let first = ui.frame(vec![pointer(from, true), Event::PointerMoved(outside)]);
    let delta = view.to_page(outside) - view.to_page(from);
    assert_eq!(ui.app.selection, vec![rectangle]);
    assert!(matches!(ui.app.drag, crate::app::Drag::Move { total, .. }
        if (total - delta).hypot() < 1e-6));
    assert_eq!(ui.app.engine.last_step_id(), previous_step);
    let visible = view.to_page(Pos2::new(canvas.left() + 8.0, from.y));
    ui.assert_canvas_pixels_in_frame(first, &[(center, [255; 4]), (visible, [0, 0, 0, 255])]);

    ui.frame(vec![pointer(outside, false)]);
    assert!(matches!(ui.app.drag, crate::app::Drag::None));
    assert_eq!(position(&ui), Affine::translate(delta) * initial);
    let moved = ui.app.engine.last_step_id().expect("committed move");
    assert_eq!(ui.app.engine.step_below(moved), previous_step);
    ui.undo();
    assert_eq!(position(&ui), initial);
    assert_eq!(ui.app.engine.last_step_id(), previous_step);
}

#[test]
fn bitmap_object_free_transform_cursor_matches_the_handle() {
    use egui::CursorIcon as C;

    let mut ui = Workspace::new();
    ui.app.settings.crosshair_cursor = false;
    let at = ui.app.page_rect().center();
    assert!(ui
        .app
        .insert_bitmap_picture(RgbaImage::from_pixel(360, 280, INK), Some(at)));
    let bounds = ui.app.selection_bounds().expect("selected bitmap bounds");
    let view = &ui.app.view;
    let screen = egui::Rect::from_two_pos(
        view.to_screen(Point::new(bounds.x0, bounds.y1)),
        view.to_screen(Point::new(bounds.x1, bounds.y0)),
    );
    assert_eq!(ui.hover_cursor(screen.center()).cursor_icon, C::Move);

    ui.key(Key::T, Modifiers::COMMAND);
    assert!(ui.app.bitmap_free_transform_active());
    assert!(!ui.app.bitmap_show_transform_controls);
    for (at, icon) in [
        (screen.right_center(), C::ResizeHorizontal),
        (screen.center_top(), C::ResizeVertical),
        (
            screen.center_top() - egui::vec2(0.0, crate::pixel_edit_app::BOX_KNOB),
            C::Default,
        ),
        (screen.left_top(), C::ResizeNwSe),
        (screen.right_top(), C::ResizeNeSw),
        (screen.center(), C::Move),
        (screen.left_top() - egui::vec2(36.0, 36.0), C::Default),
    ] {
        let output = ui.hover_cursor(at);
        assert_eq!(output.cursor_icon, icon, "cursor at {at:?}");
        assert!(output.cursor_image.is_none());
    }
    for (corner, x, y, direction) in [
        (screen.left_top(), -10.0, -10.0, 10),
        (screen.right_top(), 10.0, -10.0, 14),
        (screen.right_bottom(), 10.0, 10.0, 2),
        (screen.left_bottom(), -10.0, 10.0, 6),
    ] {
        let outside = corner + egui::vec2(x, y);
        assert_rotate_cursor(
            &ui.hover_cursor(outside),
            ui.ctx.pixels_per_point(),
            direction,
        );
    }

    let handle = screen.right_center();
    let pointer_away_from_handle = handle + egui::vec2(27.0, 41.0);
    ui.press_at(handle);
    let output = ui.hover_cursor(pointer_away_from_handle);
    assert_eq!(output.cursor_icon, C::ResizeHorizontal);
    assert!(ui.app.bitmap_object_transform_preview().is_some());
    ui.frame(vec![pointer(pointer_away_from_handle, false)]);
    ui.key(Key::Escape, Modifiers::NONE);
}

#[test]
fn bitmap_pixel_free_transform_cursor_follows_the_rotated_box() {
    use egui::CursorIcon as C;

    let mut ui = Workspace::new();
    let at = ui.app.page_rect().center();
    assert!(ui
        .app
        .insert_bitmap_picture(RgbaImage::from_pixel(320, 240, INK), Some(at)));
    let [id] = ui.app.selection.as_slice() else {
        panic!("expected the imported bitmap to be selected");
    };
    assert!(ui.app.open_bitmap_pixel_target(*id));
    let edit = ui.app.pixel_edit.as_mut().expect("pixel editor");
    edit.select_bitmap_alpha();
    let map = |x, y| ui.app.view.to_screen(edit.to_page(x, y));
    let center = map(160.0, 120.0);
    let right = map(320.0, 120.0);
    let bounds = egui::Rect::from_two_pos(map(0.0, 0.0), map(320.0, 240.0));
    let outside_corner = bounds.right_top() + egui::vec2(10.0, -10.0);
    let offset = outside_corner - center;
    let rotate_to = center + egui::vec2(-offset.y, offset.x);
    let above = bounds.center_top() - egui::vec2(0.0, crate::pixel_edit_app::BOX_KNOB);
    ui.frame(Vec::new());

    let controls = crate::i18n::tr("bitmap.move.transform_controls");
    ui.click_widget(egui::accesskit::Role::CheckBox, &controls);
    assert!(ui.app.bitmap_show_transform_controls);
    assert_eq!(
        bitmap_transform_handles(&ui.frame(Vec::new()), bounds),
        (8, false)
    );
    let output = ui.hover_cursor(above);
    assert_eq!(output.cursor_icon, C::Default);
    assert!(output.cursor_image.is_none());
    assert_rotate_cursor(
        &ui.hover_cursor(outside_corner),
        ui.ctx.pixels_per_point(),
        14,
    );
    ui.click_widget(egui::accesskit::Role::CheckBox, &controls);

    ui.key(Key::T, Modifiers::COMMAND);
    assert!(ui.app.bitmap_free_transform_active());
    assert!(!ui.app.bitmap_show_transform_controls);
    assert_eq!(
        bitmap_transform_handles(&ui.frame(Vec::new()), bounds),
        (8, false)
    );
    assert_eq!(ui.hover_cursor(right).cursor_icon, C::ResizeHorizontal);
    let output = ui.hover_cursor(above);
    assert_eq!(output.cursor_icon, C::Default);
    assert!(output.cursor_image.is_none());
    assert_rotate_cursor(
        &ui.hover_cursor(outside_corner),
        ui.ctx.pixels_per_point(),
        14,
    );
    ui.press_at(outside_corner);
    assert_rotate_cursor(&ui.hover_cursor(rotate_to), ui.ctx.pixels_per_point(), 2);
    ui.frame(vec![pointer(rotate_to, false)]);
    let edit = ui.app.pixel_edit.as_ref().expect("pixel editor");
    assert!((edit.placement.angle - 90.0).abs() < 0.01);
    let rotated_right = center + egui::vec2(0.0, right.x - center.x);
    assert_eq!(
        ui.hover_cursor(rotated_right).cursor_icon,
        C::ResizeVertical
    );
}

#[test]
fn bitmap_pixel_resize_cursors_follow_a_rotated_layer() {
    use egui::CursorIcon as C;
    use tracedraw_core::Affine;

    let mut ui = Workspace::new();
    let at = ui.app.page_rect().center();
    assert!(ui
        .app
        .insert_bitmap_picture(RgbaImage::from_pixel(320, 240, INK), Some(at)));
    let id = ui.app.selection.first().copied().expect("imported bitmap");
    ui.app
        .transform_selection(Affine::rotate_about(std::f64::consts::FRAC_PI_2, at));
    assert!(ui.app.open_bitmap_pixel_target(id));
    let edit = ui.app.pixel_edit.as_mut().expect("pixel editor");
    edit.select_bitmap_alpha();
    let map = |x, y| ui.app.view.to_screen(edit.to_page(x, y));
    let handles = [
        (map(320.0, 120.0), C::ResizeVertical),
        (map(160.0, 0.0), C::ResizeHorizontal),
        (map(0.0, 0.0), C::ResizeNeSw),
    ];
    ui.frame(Vec::new());

    let controls = crate::i18n::tr("bitmap.move.transform_controls");
    ui.click_widget(egui::accesskit::Role::CheckBox, &controls);
    assert!(ui.app.bitmap_show_transform_controls);
    for (at, expected) in handles {
        assert_eq!(ui.hover_cursor(at).cursor_icon, expected, "move at {at:?}");
    }

    ui.click_widget(egui::accesskit::Role::CheckBox, &controls);
    ui.key(Key::T, Modifiers::COMMAND);
    assert!(ui.app.bitmap_free_transform_active());
    assert!(!ui.app.bitmap_show_transform_controls);
    for (at, expected) in handles {
        assert_eq!(
            ui.hover_cursor(at).cursor_icon,
            expected,
            "transform at {at:?}"
        );
    }
}

fn assert_rotate_cursor(output: &egui::PlatformOutput, pixels_per_point: f32, direction: u8) {
    use super::cursors::{self, ToolCursor};

    assert_eq!(output.cursor_icon, egui::CursorIcon::AllScroll);
    let expected = cursors::bitmap(ToolCursor::BitmapRotate(direction), pixels_per_point)
        .expect("rotation cursor reference image");
    let drawn = output.cursor_image.as_ref().expect("drawn rotation cursor");
    assert_eq!(drawn.size, expected.size);
    assert_eq!(drawn.hotspot, expected.hotspot);
    assert_eq!(drawn.rgba, expected.rgba);
}

const INK: Rgba<u8> = Rgba([210, 35, 55, 255]);
const FIRST_COLOR: Rgba<u8> = Rgba([25, 45, 170, 255]);
const SECOND_COLOR: Rgba<u8> = Rgba([30, 150, 60, 255]);
const FIRST: &str = "Indigo";
const SECOND: &str = "Jade";
const WINDOW: [usize; 2] = [1600, 1000];

struct Workspace {
    ctx: egui::Context,
    window_size: [usize; 2],
    native_pixels_per_point: Option<f32>,
    app: App,
    textures: Option<Textures>,
    free_after_paint: Vec<egui::TextureId>,
}

impl Workspace {
    fn new() -> Self {
        Self::open(None)
    }

    fn open(textures: Option<Textures>) -> Self {
        let mut app = App::headless();
        app.bitmap_brush_opts = BrushOpts {
            color: INK.0,
            size: 16.0,
            hardness: 1.0,
            flow: 1.0,
            ..BrushOpts::default()
        };
        app.open_bitmap_editor();
        app.bitmap_mask_outside_page = false;
        let mut workspace = Self {
            ctx: crate::theme::ui_context(),
            window_size: WINDOW,
            native_pixels_per_point: None,
            app,
            textures,
            free_after_paint: Vec::new(),
        };
        workspace.frame(Vec::new());
        workspace.app.zoom_to_page();
        workspace.frame(Vec::new());
        workspace
    }

    fn run_frame(&mut self, events: Vec<Event>) -> egui::FullOutput {
        self.run_frame_at(events, None)
    }

    fn input(events: Vec<Event>, time: Option<f64>) -> RawInput {
        Self::window_input(WINDOW, events, time)
    }

    fn window_input(
        [width, height]: [usize; 2],
        events: Vec<Event>,
        time: Option<f64>,
    ) -> RawInput {
        RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                Pos2::ZERO,
                egui::vec2(width as f32, height as f32),
            )),
            time,
            events,
            ..Default::default()
        }
    }

    fn run_frame_at(&mut self, events: Vec<Event>, time: Option<f64>) -> egui::FullOutput {
        let mut input = Self::window_input(self.window_size, events, time);
        if let Some(scale) = self.native_pixels_per_point {
            input
                .viewports
                .entry(input.viewport_id)
                .or_default()
                .native_pixels_per_point = Some(scale);
        }
        self.run_input(input)
    }

    fn run_input(&mut self, input: RawInput) -> egui::FullOutput {
        let out = self.ctx.run_ui(input, |ui| super::root(&mut self.app, ui));
        self.capture_frame(out)
    }

    fn capture_frame(&mut self, mut out: egui::FullOutput) -> egui::FullOutput {
        if let Some(textures) = &mut self.textures {
            for id in self.free_after_paint.drain(..) {
                textures.0.remove(&id);
            }
            textures.apply(&out.textures_delta);
            self.free_after_paint
                .extend(out.textures_delta.free.drain());
        }
        out.textures_delta.clear();
        out
    }

    fn frame(&mut self, events: Vec<Event>) -> Vec<ClippedShape> {
        self.run_frame(events).shapes
    }

    fn hover_cursor(&mut self, at: Pos2) -> egui::PlatformOutput {
        super::cursors::set_test_bitmap_pointers(true);
        let input = Self::input(vec![Event::PointerMoved(at)], None);
        let out = self.ctx.run_ui(input, |ui| {
            super::root(&mut self.app, ui);
            super::cursors::finish_frame(ui.ctx());
        });
        super::cursors::set_test_bitmap_pointers(false);
        self.capture_frame(out).platform_output
    }

    fn settled_frame(&mut self) -> Vec<ClippedShape> {
        use std::time::Duration;

        let deadline = web_time::Instant::now() + Duration::from_secs(5);
        loop {
            let shapes = self.frame(Vec::new());
            let channel = self.app.bitmap_channel(&self.ctx);
            let drawing = match self.app.bitmap_render_stack(channel) {
                Some(stack) if stack.needs_full_composite || channel != BitmapChannel::Rgb => {
                    stack.preview_raster.borrow().drawing()
                }
                Some(stack) => {
                    stack.below_raster.borrow().drawing() || stack.above_raster.borrow().drawing()
                }
                None => self.app.raster.borrow().drawing(),
            };
            if !drawing && !self.app.object_thumbs.waiting {
                return shapes;
            }
            assert!(web_time::Instant::now() < deadline, "canvas did not settle");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn assert_canvas_pixels(&mut self, samples: &[(Point, [u8; 4])]) {
        let shapes = self.settled_frame();
        self.assert_canvas_pixels_in_frame(shapes, samples);
    }

    fn assert_canvas_pixels_in_frame(
        &self,
        shapes: Vec<ClippedShape>,
        samples: &[(Point, [u8; 4])],
    ) {
        if let Some((at, shown, expected)) = self.pixel_mismatch(shapes, samples) {
            panic!("pixel at {at:?}: {shown:?} vs {expected:?}");
        }
    }

    fn pixel_mismatch(
        &self,
        shapes: Vec<ClippedShape>,
        samples: &[(Point, [u8; 4])],
    ) -> Option<(Point, [u8; 4], [u8; 4])> {
        let ppp = self.ctx.pixels_per_point();
        let mut primitives = self.ctx.tessellate(shapes, ppp);
        let textures = self.textures.as_ref().expect("captured workspace textures");
        let device_pos = |pos: Pos2| (pos.to_vec2() * ppp).to_pos2();
        let positions: Vec<_> = samples
            .iter()
            .map(|&(at, _)| {
                let pos = self.app.view.to_screen(at);
                assert!(self.app.canvas_rect.contains(pos));
                device_pos(pos).floor()
            })
            .collect();
        // Rasterise just the sampled area. A large software framebuffer would
        // delay the next UI frame in the time-to-correct-pixels measurement.
        let bounds = egui::Rect::from_points(&positions);
        let offset = bounds.min.to_vec2();
        for primitive in &mut primitives {
            let clip = primitive.clip_rect.intersect(self.app.canvas_rect);
            primitive.clip_rect = egui::Rect::from_min_max(
                device_pos(clip.min) - offset,
                device_pos(clip.max) - offset,
            );
            if let egui::epaint::Primitive::Mesh(mesh) = &mut primitive.primitive {
                for vertex in &mut mesh.vertices {
                    vertex.pos = device_pos(vertex.pos) - offset;
                }
            }
        }
        let mut canvas = Canvas::new(bounds.width() as usize + 1, bounds.height() as usize + 1);
        canvas.paint(textures, &primitives);
        for (pos, &(at, expected)) in positions.into_iter().zip(samples) {
            let pixel = pos - bounds.min;
            let shown = canvas.px[pixel.y as usize * canvas.w + pixel.x as usize]
                .map(|channel| (channel * 255.0).round() as u8);
            if shown
                .into_iter()
                .zip(expected)
                .any(|(a, b)| a.abs_diff(b) > 2)
            {
                return Some((at, shown, expected));
            }
        }
        None
    }

    fn widget(&mut self, role: egui::accesskit::Role, label: &str) -> Pos2 {
        self.widget_matching(&format!("{role:?} {label}"), |node| {
            node.role() == role && node.label().or_else(|| node.placeholder()) == Some(label)
        })
    }

    fn widget_matching(
        &mut self,
        description: &str,
        matches: impl Fn(&egui::accesskit::Node) -> bool,
    ) -> Pos2 {
        self.widget_matching_with_label(description, None, matches)
    }

    fn numeric_input(&mut self, label: &str, value: &str) -> Pos2 {
        self.widget_matching_with_label(&format!("{label} {value}"), Some(label), |node| {
            node.role() == egui::accesskit::Role::TextInput && node.value() == Some(value)
        })
    }

    fn widget_matching_with_label(
        &mut self,
        description: &str,
        label: Option<&str>,
        matches: impl Fn(&egui::accesskit::Node) -> bool,
    ) -> Pos2 {
        self.ctx.enable_accesskit();
        let out = self.run_frame(Vec::new());
        let update = out
            .platform_output
            .accesskit_update
            .expect("accessible widgets");
        update
            .nodes
            .iter()
            .find_map(|(_, node)| {
                let bounds = node.bounds()?;
                (matches(node)
                    && label.is_none_or(|label| {
                        update.nodes.iter().any(|(id, candidate)| {
                            node.labelled_by().contains(id) && candidate.value() == Some(label)
                        })
                    }))
                .then(|| {
                    egui::pos2(
                        ((bounds.x0 + bounds.x1) * 0.5) as f32,
                        ((bounds.y0 + bounds.y1) * 0.5) as f32,
                    )
                })
            })
            .unwrap_or_else(|| panic!("missing accessible widget: {description}"))
    }

    fn icon(&mut self, label: &str) -> Pos2 {
        self.widget(egui::accesskit::Role::CheckBox, label)
    }

    fn click_icon(&mut self, label: &str) {
        let at = self.icon(label);
        self.click(at);
    }

    fn click_widget(&mut self, role: egui::accesskit::Role, label: &str) {
        let at = self.widget(role, label);
        self.click(at);
    }

    fn click_row_label(&mut self, label: &str) {
        let frame = self.frame(Vec::new());
        let at = row_label(&frame, label);
        self.click(at);
    }

    fn click(&mut self, pos: Pos2) {
        self.click_release_frame(pos);
        self.frame(Vec::new());
    }

    fn double_click(&mut self, pos: Pos2) {
        let time = self.ctx.input(|input| input.time) + 1.0;
        self.run_frame_at(vec![Event::PointerMoved(pos)], Some(time));
        for (offset, pressed) in [(0.02, true), (0.04, false), (0.08, true), (0.10, false)] {
            self.run_frame_at(vec![pointer(pos, pressed)], Some(time + offset));
        }
    }

    fn ctrl_click(&mut self, pos: Pos2) {
        self.modified_click(pos, Modifiers::CTRL | Modifiers::COMMAND);
    }

    fn modified_click(&mut self, pos: Pos2, modifiers: Modifiers) {
        self.frame(vec![
            Event::ModifiersChanged(modifiers),
            Event::PointerMoved(pos),
        ]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers,
            }]);
        }
        self.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    }

    fn click_release_frame(&mut self, pos: Pos2) -> Vec<ClippedShape> {
        self.press_at(pos);
        self.frame(vec![pointer(pos, false)])
    }

    fn press_at(&mut self, pos: Pos2) {
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![pointer(pos, true)]);
    }

    fn tab_position(&self, target: usize) -> Pos2 {
        let response = self
            .ctx
            .read_response(super::tabs::doc_tab_id(target))
            .expect("visible document tab");
        let at = response.rect.center();
        assert!(
            response.interact_rect.contains(at),
            "the target tab is visible"
        );
        at
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.frame(vec![Event::PointerMoved(from)]);
        self.frame(vec![pointer(from, true)]);
        for i in 1..=3 {
            self.frame(vec![Event::PointerMoved(from.lerp(to, i as f32 / 3.0))]);
        }
        self.frame(vec![pointer(to, false)]);
        self.frame(Vec::new());
    }

    fn undo(&mut self) {
        self.key(Key::Z, Modifiers::COMMAND);
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.frame(vec![
            Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            },
            Event::Key {
                key,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: Modifiers::NONE,
            },
        ]);
    }

    fn place(&mut self, name: &str, at: Point, color: Rgba<u8>) -> ShapeId {
        let layer = self.app.active_layer().expect("picture layer");
        self.place_on_layer(name, at, color, layer)
    }

    fn place_on_layer(
        &mut self,
        name: &str,
        at: Point,
        color: Rgba<u8>,
        layer: LayerId,
    ) -> ShapeId {
        let rgba = RgbaImage::from_pixel(64, 64, color);
        let prepared = crate::ops::PreparedImage::encode(rgba).expect("test picture");
        self.app
            .place_prepared_image(prepared, Some(name.into()), Some((64.0, 64.0)), at, layer)
            .expect("placed picture")
    }
}

fn pointer(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn visible_labels<'a>(frame: &'a [ClippedShape], name: &'a str) -> impl Iterator<Item = Pos2> + 'a {
    frame
        .iter()
        .filter_map(move |clipped| match &clipped.shape {
            egui::Shape::Text(text) if text.galley.text() == name => {
                let at = text.visual_bounding_rect().center();
                clipped.clip_rect.contains(at).then_some(at)
            }
            _ => None,
        })
}

fn row_label(frame: &[ClippedShape], name: &str) -> Pos2 {
    visible_labels(frame, name)
        .next()
        .unwrap_or_else(|| panic!("missing visible picture row: {name}"))
}

fn picture_thumbnail(ui: &Workspace, frame: &[ClippedShape], name: &str, id: ShapeId) -> Pos2 {
    let label = row_label(frame, name);
    let texture_name = format!("object-thumb:{}:{}", ui.app.engine.instance(), id.raw());
    let texture = ui
        .ctx
        .tex_manager()
        .read()
        .allocated()
        .find_map(|(id, meta)| (meta.name == texture_name).then_some(*id))
        .expect("picture thumbnail texture");
    visible_thumbnail(frame, texture, Some(label))
}

fn component_thumbnails(ui: &mut Workspace, index: usize) -> (Pos2, Pos2) {
    let frame = ui.frame(Vec::new());
    let edit = ui.app.pixel_edit.as_ref().expect("picture components");
    let view = edit.view.borrow();
    let (pixels, mask) = &view.thumbs.pics[index];
    let mask = mask.as_ref().expect("component mask");
    (
        visible_thumbnail(&frame, pixels.id(), None),
        visible_thumbnail(&frame, mask.id(), None),
    )
}

fn visible_thumbnail(
    frame: &[ClippedShape],
    texture: egui::TextureId,
    label: Option<Pos2>,
) -> Pos2 {
    frame
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Mesh(mesh) if mesh.texture_id == texture => {
                let bounds = mesh.calc_bounds();
                let center = bounds.center();
                (clipped.clip_rect.contains(center)
                    && label.is_none_or(|label| {
                        bounds.right() < label.x && bounds.y_range().contains(label.y)
                    }))
                .then_some(center)
            }
            _ => None,
        })
        .expect("visible thumbnail in the picture row")
}

fn page_heading(app: &App, frame: &[ClippedShape], index: usize) -> Pos2 {
    let name = &app.doc().pages[index].name;
    let tab = app
        .page_tab_rects
        .iter()
        .find(|(page, _)| *page == index)
        .map(|(_, rect)| *rect)
        .expect("page tab");
    assert!(visible_labels(frame, name).any(|at| tab.contains(at)));
    visible_labels(frame, name)
        .find(|at| at.x > app.canvas_rect.right())
        .unwrap_or_else(|| panic!("missing page heading in layer panel: {name}"))
}

fn picture_pixels(app: &App, id: ShapeId) -> RgbaImage {
    let shape = app.doc().find_shape(id).expect("picture in the document");
    let ShapeKind::Bitmap { png, .. } = &shape.kind else {
        panic!("expected a picture");
    };
    crate::bitmap_fx::decode(png).expect("stored picture pixels")
}

#[test]
fn switching_tabs_displays_the_live_bitmap_in_the_click_release_frame() {
    use crate::app::EditorKind;
    use tracedraw_core::{Color, Document, Fill, Rect, Size};

    let mut ui = Workspace::open(Some(Textures::default()));
    ui.app.proof_colors = false;
    ui.app.show_grid = false;
    ui.app.show_baseline_grid = false;
    let bitmap = ui.app.active_doc;
    let bitmap_center = ui.app.page_rect().center();
    let picture = ui.place(FIRST, bitmap_center, FIRST_COLOR);

    ui.app
        .open_document(Document::new("Vector", Size::new(210.0, 297.0)), None);
    let vector = ui.app.active_doc;
    let center = ui.app.page_rect().center();
    let rect = Rect::new(
        center.x - 20.0,
        center.y - 20.0,
        center.x + 20.0,
        center.y + 20.0,
    );
    let [r, g, b, _] = SECOND_COLOR.0;
    ui.app
        .new_shape_styled(
            ShapeKind::Rect {
                rect,
                radius: 0.0,
                corners: None,
            },
            |shape| {
                shape.fill = Fill::Solid(Color::rgb8(r, g, b));
                shape.stroke = None;
            },
        )
        .expect("vector rectangle");
    ui.assert_canvas_pixels(&[(center, SECOND_COLOR.0)]);
    ui.app.switch_document(bitmap);
    assert_eq!(ui.app.editor, EditorKind::Bitmap);
    assert!(ui.app.open_bitmap_pixel_target(picture));
    ui.app.choose_bitmap_tool(PixelTool::Brush);
    ui.frame(Vec::new());

    let [from, ink, to, untouched] = {
        let edit = ui.app.pixel_edit.as_ref().expect("active brush target");
        [(8.5, 20.5), (30.5, 20.5), (52.5, 20.5), (30.5, 44.5)].map(|(x, y)| edit.to_page(x, y))
    };
    let revision = ui.app.engine.revision();
    ui.drag(ui.app.view.to_screen(from), ui.app.view.to_screen(to));
    assert!(
        ui.app
            .pixel_edit
            .as_ref()
            .expect("live brush stroke")
            .changed
    );
    assert_eq!(ui.app.engine.revision(), revision);

    let release = ui.click_release_frame(ui.tab_position(vector));
    assert_eq!(ui.app.active_doc, vector);
    assert_eq!(ui.app.editor, EditorKind::Vector);
    ui.assert_canvas_pixels_in_frame(release, &[(center, SECOND_COLOR.0)]);

    let release = ui.click_release_frame(ui.tab_position(bitmap));
    assert_eq!(ui.app.active_doc, bitmap);
    assert_eq!(ui.app.editor, EditorKind::Bitmap);
    assert_eq!(
        ui.app.engine.revision(),
        revision,
        "the stroke stays in the session"
    );
    ui.assert_canvas_pixels_in_frame(release, &[(ink, INK.0), (untouched, FIRST_COLOR.0)]);
}

const TRANSLUCENT_BASE: Rgba<u8> = Rgba([25, 45, 170, 128]);

#[derive(Clone, Copy, Debug)]
struct ColdTabCase {
    multiply: bool,
    channel: BitmapChannel,
    // Painted and unpainted regions after compositing with the backdrop and paper.
    expected: [[u8; 4]; 2],
}

const COLD_TAB_CASES: [ColdTabCase; 4] = [
    ColdTabCase {
        multiply: false,
        channel: BitmapChannel::Rgb,
        expected: [INK.0, [140, 150, 212, 255]],
    },
    ColdTabCase {
        multiply: true,
        channel: BitmapChannel::Rgb,
        expected: [[25, 21, 13, 255], [16, 88, 50, 255]],
    },
    ColdTabCase {
        multiply: false,
        channel: BitmapChannel::Red,
        expected: [[210, 210, 210, 255], [140, 140, 140, 255]],
    },
    ColdTabCase {
        multiply: false,
        channel: BitmapChannel::Alpha,
        expected: [[255; 4], [128, 128, 128, 255]],
    },
];

fn cold_bitmap_tabs(channel: BitmapChannel) -> (Workspace, usize, usize) {
    use tracedraw_core::{Document, Rect, Size};

    let mut ui = Workspace::open(Some(Textures::default()));
    ui.app.proof_colors = false;
    ui.app.show_grid = false;
    ui.app.show_baseline_grid = false;
    let bitmap = ui.app.active_doc;
    ui.app
        .open_document(Document::new("Vector", Size::new(210.0, 297.0)), None);
    let vector = ui.app.active_doc;
    ui.app
        .new_shape(ShapeKind::Rect {
            rect: Rect::new(75.0, 100.0, 135.0, 170.0),
            radius: 0.0,
            corners: None,
        })
        .expect("vector rectangle");
    ui.settled_frame();
    ui.app.switch_document(bitmap);
    if channel != BitmapChannel::Rgb {
        let frame = ui.frame(Vec::new());
        ui.click(row_label(&frame, &crate::i18n::tr("bitmap.channels")));
        ui.app.set_bitmap_channel(&ui.ctx, channel);
    }
    (ui, bitmap, vector)
}

#[test]
fn cold_bitmap_tab_release_shows_the_live_layers_in_the_selected_channel() {
    use crate::app::EditorKind;
    use crate::bitmap_layer_appearance::{set_blend, BlendMode};
    use std::time::Duration;

    for case in COLD_TAB_CASES {
        let (mut ui, bitmap, vector) = cold_bitmap_tabs(case.channel);
        let center = ui.app.page_rect().center();
        if case.multiply {
            ui.place("Backdrop", center, SECOND_COLOR);
        }
        let pixels = RgbaImage::from_pixel(2048, 1024, TRANSLUCENT_BASE);
        let image = crate::ops::PreparedImage::encode(pixels).expect("test picture");
        let layer = ui.app.active_layer().expect("picture layer");
        let picture = ui
            .app
            .place_prepared_image(image, None, Some((101.6, 101.6)), center, layer)
            .expect("placed picture");
        if case.multiply {
            assert!(set_blend(&mut ui.app, picture, BlendMode::Multiply));
        }
        // Four screen points per source pixel keep the two-pixel stripes distinct.
        let anchor = ui.app.view.to_screen(center);
        ui.app.view.zoom_at(anchor, 16.0 / ui.app.view.zoom);
        assert!(ui.app.open_bitmap_pixel_target(picture));
        ui.app.choose_bitmap_tool(PixelTool::Brush);
        let revision = ui.app.engine.revision();
        let draw = |paint: &mut RgbaImage, second: bool| {
            let patch = if second { 1040..1112 } else { 920..1008 };
            for y in 448..576 {
                for x in 920..1112 {
                    let stripe = (1016..1032).contains(&x) && (x % 4 < 2) != second;
                    let ink = if patch.contains(&x) || stripe {
                        INK
                    } else {
                        Rgba([0; 4])
                    };
                    paint.put_pixel(x, y, ink);
                }
            }
            [920, 448, 1112, 576]
        };
        let edit = ui.app.pixel_edit.as_mut().expect("open picture");
        assert!(edit.apply_all(true, |pi| {
            let mut paint = RgbaImage::new(2048, 1024);
            let bounds = draw(&mut paint, false);
            pi.insert_layer("Paint", paint);
            Some(bounds)
        }));
        let samples = |x1, x2| {
            [
                (edit.to_page(x1, 498.5), case.expected[0]),
                (edit.to_page(x2, 498.5), case.expected[1]),
            ]
        };
        let patches = samples(981.5, 1060.5);
        let stripes = samples(1021.0, 1023.0);
        // Park before egui paints the edited pixels. The previous full-size
        // preview can still be rendering when the next stroke is parked.
        let return_to_bitmap = |ui: &mut Workspace| {
            ui.app.switch_document(vector);
            ui.frame(Vec::new());
            let release = ui.click_release_frame(ui.tab_position(bitmap));
            assert_eq!(
                (ui.app.active_doc, ui.app.editor),
                (bitmap, EditorKind::Bitmap)
            );
            assert_eq!(ui.app.bitmap_channel(&ui.ctx), case.channel);
            release
        };
        let release = return_to_bitmap(&mut ui);
        let mismatch = ui.pixel_mismatch(release, &patches);
        assert!(
            mismatch.is_none(),
            "{case:?}, release pixel (point, shown, expected): {mismatch:?}"
        );

        let edit = ui.app.pixel_edit.as_mut().expect("resumed picture");
        assert!(edit.apply(false, |pi| Some(draw(&mut pi.img, true))));
        let patches = [
            (patches[1].0, case.expected[0]),
            (patches[0].0, case.expected[1]),
        ];
        let stripes = [
            (stripes[1].0, case.expected[0]),
            (stripes[0].0, case.expected[1]),
        ];
        let release = return_to_bitmap(&mut ui);
        let stale = ui.pixel_mismatch(release, &patches);
        assert!(
            stale.is_none(),
            "{case:?}, second release (point, shown, expected): {stale:?}"
        );

        // The broad patches can already be correct in a reduced preview. At
        // this zoom both adjacent stripes must eventually resolve, too.
        let deadline = web_time::Instant::now() + Duration::from_secs(10);
        loop {
            let frame = ui.frame(Vec::new());
            let Some(mismatch) = ui.pixel_mismatch(frame, &stripes) else {
                break;
            };
            assert!(
                web_time::Instant::now() < deadline,
                "{case:?}, stripe (point, shown, expected): {mismatch:?}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        ui.assert_canvas_pixels(&[patches[0], patches[1], stripes[0], stripes[1]]);
        assert_eq!(ui.app.engine.revision(), revision);
    }
}

/// Times egui producing the release frame in a 1600 by 1000 window, and the
/// first frame with both reference pixels. GPU upload and presentation follow
/// `run_ui`; when polling later frames the clock includes software sampling.
#[cfg(all(not(debug_assertions), not(target_arch = "wasm32")))]
#[test]
#[ignore = "measures 4096 by 4096 bitmap tab click frames in an optimized build"]
fn frame_times_for_bitmap_tab_click_release() {
    use crate::app::EditorKind;
    use crate::bitmap_layer_appearance::{set_blend, BlendMode};
    use std::time::{Duration, Instant};

    let timed_frame = |ui: &mut Workspace, events| {
        let input = Workspace::input(events, None);
        let started = Instant::now();
        let out = ui.ctx.run_ui(input, |root| super::root(&mut ui.app, root));
        let ready = Instant::now();
        (started, ready, ui.capture_frame(out).shapes)
    };
    let click = |ui: &mut Workspace, target, editor| {
        let at = ui.tab_position(target);
        ui.press_at(at);
        assert_ne!(ui.app.active_doc, target);
        let frame = timed_frame(ui, vec![pointer(at, false)]);
        assert!(!frame.2.is_empty());
        assert_eq!((ui.app.active_doc, ui.app.editor), (target, editor));
        frame
    };
    let pixels = |layer: u32| {
        RgbaImage::from_fn(4096, 4096, |x, y| {
            // A uniform control patch stays legible at the fitted page zoom.
            if (2160..2288).contains(&x) && (1984..2112).contains(&y) {
                return if layer == 0 {
                    TRANSLUCENT_BASE
                } else {
                    Rgba([0; 4])
                };
            }
            Rgba([
                (x / 16) as u8,
                (y / 16) as u8,
                ((x ^ y) / 32 + layer * 17) as u8,
                if layer == 0 { 255 } else { 128 },
            ])
        })
    };
    let cases = std::iter::once((1, COLD_TAB_CASES[0]))
        .chain(COLD_TAB_CASES.into_iter().map(|case| (3, case)));
    let mut late_previews = Vec::new();
    for (layers, case) in cases {
        let (mut ui, bitmap, vector) = cold_bitmap_tabs(case.channel);
        let center = ui.app.page_rect().center();
        if case.multiply {
            ui.place("Backdrop", center, SECOND_COLOR);
        }
        let image = crate::ops::PreparedImage::encode(pixels(0)).expect("4K picture");
        let layer = ui.app.active_layer().expect("picture layer");
        let picture = ui
            .app
            .place_prepared_image(image, None, Some((600.0, 600.0)), center, layer)
            .expect("placed picture");
        if case.multiply {
            assert!(set_blend(&mut ui.app, picture, BlendMode::Multiply));
        }
        assert!(ui.app.open_bitmap_pixel_target(picture));
        ui.app.choose_bitmap_tool(PixelTool::Brush);
        let edit = ui.app.pixel_edit.as_mut().expect("picture in use");
        for layer in 1..layers {
            edit.pi
                .insert_layer(format!("Layer {layer}"), pixels(layer));
        }
        assert!(edit.apply(false, |pi| {
            for y in 1984..2112 {
                for x in 1984..2112 {
                    pi.img.put_pixel(x, y, INK);
                }
            }
            Some([1984, 1984, 2112, 2112])
        }));
        let samples = [
            (edit.to_page(2024.0, 2008.0), case.expected[0]),
            (edit.to_page(2224.0, 2024.0), case.expected[1]),
        ];
        let revision = ui.app.engine.revision();
        // Park before the first paint of these pixels to measure a cold return.
        ui.app.switch_document(vector);
        ui.settled_frame();
        let (started, released, mut shapes) = click(&mut ui, bitmap, EditorKind::Bitmap);
        let release_ms = (released - started).as_secs_f64() * 1000.0;
        let mut ready = released;
        let mut frames = 1;
        while let Some(mismatch) = ui.pixel_mismatch(shapes, &samples) {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "{case:?} still shows {mismatch:?}"
            );
            std::thread::sleep(Duration::from_millis(1));
            (_, ready, shapes) = timed_frame(&mut ui, Vec::new());
            frames += 1;
        }
        let correct_ms = (ready - started).as_secs_f64() * 1000.0;
        if frames > 1 {
            late_previews.push((layers, case, frames));
        }
        ui.assert_canvas_pixels(&samples);
        let stack = ui.app.bitmap_render_stack(case.channel).expect("live page");
        assert_eq!(stack.needs_full_composite, case.multiply);
        let click_ms = |ui: &mut Workspace, target, editor| {
            let (started, ready, _) = click(ui, target, editor);
            (ready - started).as_secs_f64() * 1000.0
        };
        let samples: [[f64; 2]; 9] = std::array::from_fn(|_| {
            [
                click_ms(&mut ui, vector, EditorKind::Vector),
                click_ms(&mut ui, bitmap, EditorKind::Bitmap),
            ]
        });
        assert_eq!(ui.app.engine.revision(), revision);
        let edit = ui.app.pixel_edit.as_ref().expect("restored session");
        assert!(edit.changed);
        assert_eq!(edit.pi.layers.len(), layers as usize);
        assert_eq!(edit.pi.img.get_pixel(2048, 2048), &INK);
        let mode = if case.multiply { "Multiply" } else { "Normal" };
        let channel = case.channel;
        eprintln!("4K {layers} layer(s) {mode} {channel:?}, first vector to bitmap {release_ms:.3} ms, correct pixels {correct_ms:.3} ms (frame {frames})");
        for (direction, label) in ["bitmap to vector", "vector to bitmap"]
            .into_iter()
            .enumerate()
        {
            let mut times = samples.map(|pair| pair[direction]);
            times.sort_by(f64::total_cmp);
            eprintln!("4K {layers} layer(s) {mode} {channel:?}, warm {label} median {:.3} ms, max {:.3} ms (9 clicks)", times[4], times[8]);
        }
    }
    assert!(
        late_previews.is_empty(),
        "4K previews that missed the release frame: {late_previews:?}"
    );
}

#[test]
fn the_bitmap_status_bar_keeps_the_view_toggles_at_the_bottom_right() {
    use crate::i18n::tr;
    use egui::accesskit::Role;

    let mut ui = Workspace::new();
    ui.app.status = "Long bitmap status message. ".repeat(80);
    let current = crate::theme::theme();
    let theme_label = tr(if current.is_dark() {
        "status.theme_to_light"
    } else {
        "status.theme_to_dark"
    });
    let theme = ui.widget(Role::Button, &theme_label);
    let mask = ui.icon(&tr("menu.view.mask_outside_page"));
    for at in [theme, mask] {
        assert!(at.x > WINDOW[0] as f32 - 100.0, "{at:?}");
        assert!(at.y > WINDOW[1] as f32 - 42.0, "{at:?}");
    }
    assert!(mask.x < theme.x);
    assert!(!ui.app.bitmap_mask_outside_page);
    ui.click(mask);
    assert!(ui.app.bitmap_mask_outside_page);
    ui.click(theme);
    assert_eq!(ui.app.settings.theme, crate::theme::toggled(current).id());
}

#[test]
fn clicking_all_kind_filters_changes_the_list_and_can_be_cleared() {
    use crate::i18n::tr;

    const EMBEDDED: &str = "Embedded picture";
    let mut ui = Workspace::new();
    let center = ui.app.page_rect().center();
    let pixels = ui.place(FIRST, center, FIRST_COLOR);
    let compound = ui.place(SECOND, Point::new(center.x + 20.0, center.y), SECOND_COLOR);
    assert!(ui.app.insert_embedded_bitmap(
        RgbaImage::from_pixel(64, 64, FIRST_COLOR),
        Some(center),
        EMBEDDED.into(),
    ));

    ui.app.select(vec![compound]);
    assert!(ui.app.add_bitmap_adjustment("gamma"));
    let edit = ui.app.pixel_edit.as_mut().expect("live compound picture");
    edit.tool = PixelTool::Shape;
    edit.drag_from = Some((1.0, 1.0));
    edit.drag_to = Some((12.0, 12.0));
    crate::pixel_edit_app::pixel_release(edit, Modifiers::NONE);
    edit.start_text(10.0, 20.0);
    edit.change_text(|text| text.text = "Words".into());
    edit.end_text();
    ui.app.open_docker(DockerTab::PixelLayers);
    ui.frame(Vec::new());
    let revision = ui.app.engine.revision();

    let filter_label = |key| format!("{} {}", tr("bitmap.filter.by_kind"), tr(key));
    let details = tr("bitmap.layers.pixels");
    for (key, expected) in [
        ("bitmap.filter.pixels", [true, true, false]),
        ("bitmap.filter.adjustment", [false, true, false]),
        ("tool.text", [false, true, false]),
        ("bitmap.filter.shape", [false, true, false]),
        ("bitmap.filter.embedded", [false, false, true]),
    ] {
        let button = ui.icon(&filter_label(key));
        ui.click(button);
        let frame = ui.frame(Vec::new());
        for (name, show) in [FIRST, SECOND, EMBEDDED].into_iter().zip(expected) {
            assert_eq!(
                visible_labels(&frame, name).next().is_some(),
                show,
                "{key}: {name}"
            );
        }
        assert!(visible_labels(&frame, &details).next().is_none());
        assert_eq!(ui.app.engine.revision(), revision);
        assert!(
            ui.app
                .doc()
                .find_shape(pixels)
                .expect("pixel picture")
                .visible
        );

        let clear = ui.icon(&tr("font_list.filter_clear"));
        ui.click(clear);
        let frame = ui.frame(Vec::new());
        for name in [FIRST, SECOND, EMBEDDED] {
            row_label(&frame, name);
        }
    }

    let pixels = ui.icon(&filter_label("bitmap.filter.pixels"));
    ui.click(pixels);
    let embedded = ui.icon(&filter_label("bitmap.filter.embedded"));
    ui.click(embedded);
    let frame = ui.frame(Vec::new());
    for name in [FIRST, SECOND, EMBEDDED] {
        row_label(&frame, name);
    }
}

#[test]
fn pausing_the_layer_filter_preserves_its_conditions_and_selection() {
    use crate::i18n::tr;

    let mut ui = Workspace::new();
    let center = ui.app.page_rect().center();
    let picked = ui.place(FIRST, center, FIRST_COLOR);
    assert!(ui.app.insert_embedded_bitmap(
        RgbaImage::from_pixel(64, 64, SECOND_COLOR),
        Some(center),
        SECOND.into(),
    ));
    ui.app.select(vec![picked]);
    let revision = ui.app.engine.revision();
    let filter = format!(
        "{} {}",
        tr("bitmap.filter.by_kind"),
        tr("bitmap.filter.embedded")
    );
    ui.click_icon(&filter);
    let frame = ui.frame(Vec::new());
    assert!(visible_labels(&frame, FIRST).next().is_none());
    row_label(&frame, SECOND);

    ui.click_icon(&tr("bitmap.filter.pause"));
    let frame = ui.frame(Vec::new());
    row_label(&frame, FIRST);
    row_label(&frame, SECOND);

    ui.click_icon(&tr("bitmap.filter.resume"));
    let frame = ui.frame(Vec::new());
    assert!(visible_labels(&frame, FIRST).next().is_none());
    row_label(&frame, SECOND);
    assert_eq!(ui.app.selection, vec![picked]);
    assert_eq!(ui.app.engine.revision(), revision);
}

#[test]
fn name_attribute_mode_and_selected_filters_change_the_layer_list() {
    use crate::bitmap_layer_appearance::{self, BlendMode};
    use crate::i18n::tr;
    use egui::accesskit::Role;
    use tracedraw_core::Command;

    let mut ui = Workspace::new();
    let center = ui.app.page_rect().center();
    let first = ui.place(FIRST, Point::new(center.x - 30.0, center.y), FIRST_COLOR);
    let second = ui.place(SECOND, Point::new(center.x + 30.0, center.y), SECOND_COLOR);
    ui.frame(Vec::new());
    let filter_label = tr("bitmap.filter.title");
    let clear_label = tr("font_list.filter_clear");

    ui.click_widget(Role::ComboBox, &filter_label);
    ui.click_row_label(&tr("pixel.layer.rename"));
    let name = ui.widget(Role::TextInput, &tr("bitmap.filter.name_hint"));
    ui.click(name);
    ui.frame(vec![Event::Text("  jaDE  ".into())]);
    let frame = ui.frame(Vec::new());
    row_label(&frame, SECOND);
    assert!(visible_labels(&frame, FIRST).next().is_none());
    ui.click_icon(&clear_label);
    let frame = ui.frame(Vec::new());
    row_label(&frame, FIRST);
    row_label(&frame, SECOND);

    assert!(bitmap_layer_appearance::set_blend(
        &mut ui.app,
        first,
        BlendMode::Multiply
    ));
    ui.frame(Vec::new());
    ui.click_widget(Role::ComboBox, &filter_label);
    ui.click_row_label(&tr("bitmap.layer.blend"));
    ui.click_row_label(&tr("bitmap.filter.any"));
    ui.click_row_label(&tr("docker.mockup_blend_multiply"));
    let frame = ui.frame(Vec::new());
    row_label(&frame, FIRST);
    assert!(visible_labels(&frame, SECOND).next().is_none());
    ui.click_icon(&clear_label);
    let frame = ui.frame(Vec::new());
    row_label(&frame, FIRST);
    row_label(&frame, SECOND);

    ui.app.run(Command::SetVisible {
        shapes: vec![second],
        visible: false,
    });
    ui.click_widget(Role::ComboBox, &filter_label);
    let attribute = tr("bitmap.filter.attribute");
    let options = ui.frame(Vec::new());
    ui.click(
        visible_labels(&options, &attribute)
            .last()
            .expect("attribute filter option"),
    );
    ui.click_widget(Role::ComboBox, &attribute);
    ui.click_row_label(&tr("pixel.layer.hidden"));
    let frame = ui.frame(Vec::new());
    assert!(visible_labels(&frame, FIRST).next().is_none());
    row_label(&frame, SECOND);
    ui.click_icon(&clear_label);
    let frame = ui.frame(Vec::new());
    row_label(&frame, FIRST);
    row_label(&frame, SECOND);

    ui.app.select(vec![first]);
    ui.frame(Vec::new());
    ui.click_widget(Role::ComboBox, &filter_label);
    ui.click_row_label(&tr("bitmap.filter.selected"));
    let frame = ui.frame(Vec::new());
    row_label(&frame, FIRST);
    assert!(visible_labels(&frame, SECOND).next().is_none());
    assert!(ui.app.doc().find_shape(first).is_some());
    ui.click_icon(&clear_label);
    let frame = ui.frame(Vec::new());
    row_label(&frame, FIRST);
    row_label(&frame, SECOND);
}

#[test]
fn the_layer_panel_lists_single_page_pictures_without_a_heading() {
    let mut ui = Workspace::new();
    let first_page = ui.app.page;
    let first_name = ui.app.doc().pages[0].name.clone();
    let center = ui.app.page_rect().center();
    ui.place(FIRST, center, FIRST_COLOR);
    let has_first_heading = |app: &App, frame: &[ClippedShape]| {
        visible_labels(frame, &first_name).any(|at| at.x > app.canvas_rect.right())
    };

    let frame = ui.frame(Vec::new());
    assert!(!has_first_heading(&ui.app, &frame));
    row_label(&frame, FIRST);

    ui.app.add_page();
    let second_page = ui.app.page;
    let frame = ui.frame(Vec::new());
    let first_heading = page_heading(&ui.app, &frame, 0);
    let second_heading = page_heading(&ui.app, &frame, 1);
    let first_row = row_label(&frame, FIRST);
    assert!(first_heading.y < first_row.y && first_row.y < second_heading.y);

    // The disclosure arrow is 31 points left of the page title text.
    let title_left = frame
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(text)
                if text.galley.text() == first_name
                    && clipped.clip_rect.contains(first_heading) =>
            {
                Some(text.visual_bounding_rect().left())
            }
            _ => None,
        })
        .expect("first page heading text");
    ui.click(egui::pos2(title_left - 31.0, first_heading.y));
    let frame = ui.frame(Vec::new());
    assert!(visible_labels(&frame, FIRST).next().is_none());
    assert_eq!(ui.app.page, second_page);

    ui.app.delete_page();
    assert_eq!(ui.app.page, first_page);
    assert_eq!(ui.app.doc().pages.len(), 1);
    let frame = ui.frame(Vec::new());
    assert!(!has_first_heading(&ui.app, &frame));
    row_label(&frame, FIRST);
}

#[test]
fn bitmap_contents_are_opened_explicitly_and_keep_the_saved_layers() {
    use crate::i18n::{tr, with_thread_language};
    use crate::ui::bitmap_layer_properties as properties;
    use egui::accesskit::Role;

    with_thread_language("en", || {
        let mut ui = Workspace::new();
        let center = ui.app.page_rect().center();
        let picture = ui.place(FIRST, center, FIRST_COLOR);
        let sibling = ui.place(SECOND, Point::new(center.x + 20.0, center.y), SECOND_COLOR);
        let base = "Internal base";
        let overlay = "Internal overlay";
        assert!(ui.app.open_bitmap_pixel_target(picture));
        let edit = ui.app.pixel_edit.as_mut().expect("picture contents");
        let (width, height) = edit.pi.img.dimensions();
        assert!(edit.apply_all(true, |pi| {
            pi.layers.first_mut()?.name = base.into();
            pi.insert_layer(overlay, RgbaImage::from_pixel(width, height, SECOND_COLOR));
            Some([0, 0, width, height])
        }));
        ui.app.finish_bitmap_workspace_edit();
        ui.app.ensure_bitmap_editor();
        let saved = ui
            .app
            .doc()
            .find_shape(picture)
            .expect("saved picture")
            .clone();
        assert!(saved
            .data
            .iter()
            .any(|(key, _)| key == crate::pixel_keep::DATA_KEY));
        let revision = ui.app.engine.revision();

        let edit_contents = tr("menu.object.clip_frame_edit");
        let back = tr("preview.back_to_page");
        let assert_page_rows = |ui: &mut Workspace| {
            ui.ctx.enable_accesskit();
            let layout = ui
                .run_frame(Vec::new())
                .platform_output
                .accesskit_update
                .expect("accessible layer rows");
            for (name, expected) in [(FIRST, 1), (SECOND, 1), (base, 0), (overlay, 0)] {
                let rows = layout
                    .nodes
                    .iter()
                    .filter(|(_, node)| node.role() == Role::Button && node.label() == Some(name))
                    .count();
                assert_eq!(rows, expected, "page layer rows named {name}");
            }
        };
        let assert_contents = |ui: &mut Workspace| {
            let overlay_row = ui.widget(Role::Button, overlay);
            let base_row = ui.widget(Role::Button, base);
            assert!(overlay_row.y < base_row.y);
            assert!(visible_labels(&ui.frame(Vec::new()), SECOND)
                .next()
                .is_none());
        };

        ui.app.select(vec![sibling]);
        let frame = ui.frame(Vec::new());
        assert!(visible_labels(&frame, &edit_contents).next().is_none());
        ui.click_row_label(FIRST);
        assert_eq!(ui.app.selection, [picture]);
        assert!(ui.app.bitmap_object_mode());
        assert_page_rows(&mut ui);
        ui.click_widget(Role::Button, &edit_contents);
        assert_contents(&mut ui);
        ui.click_widget(Role::Button, base);
        assert!(properties::component_selected(&ui.ctx, &ui.app));
        ui.click_widget(Role::Button, &back);
        assert!(!properties::component_selected(&ui.ctx, &ui.app));
        assert!(ui.app.bitmap_object_mode());
        assert_eq!(ui.app.selection, [picture]);
        assert_page_rows(&mut ui);
        assert_eq!(ui.app.doc().find_shape(picture), Some(&saved));

        assert!(ui.app.open_bitmap_pixel_target(picture));
        assert_page_rows(&mut ui);
        ui.app.close_docker(crate::app::DockerTab::Properties);
        let at = row_label(&ui.frame(Vec::new()), FIRST);
        ui.frame(vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            ui.frame(vec![Event::PointerButton {
                pos: at,
                button: PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
        let menu = row_label(&ui.frame(Vec::new()), &edit_contents);
        ui.click(menu);
        assert_contents(&mut ui);
        ui.click_widget(Role::Button, &back);
        assert_page_rows(&mut ui);
        assert_eq!(ui.app.engine.revision(), revision);
        assert_eq!(ui.app.doc().find_shape(picture), Some(&saved));
    });
}

#[test]
fn pending_bitmap_stroke_is_a_single_row_in_paint_order() {
    use crate::i18n::{tr, with_thread_language};

    with_thread_language("en", || {
        let mut ui = Workspace::new();
        let lower = ui.app.active_layer().expect("lower layer");
        ui.app
            .engine
            .run(&Command::AddLayer {
                page: ui.app.page,
                name: "Upper layer".into(),
            })
            .expect("add upper layer");
        let upper = ui.app.doc().pages[0].layers.last().expect("upper layer").id;
        let center = ui.app.page_rect().center();
        ui.place_on_layer(
            FIRST,
            Point::new(center.x - 30.0, center.y),
            FIRST_COLOR,
            upper,
        );
        ui.place_on_layer(
            SECOND,
            Point::new(center.x + 30.0, center.y),
            SECOND_COLOR,
            lower,
        );
        ui.app.select(Vec::new());
        ui.app.picked_layer = Some(lower);
        ui.app.choose_bitmap_tool(PixelTool::Brush);
        let from = ui.app.view.to_screen(center);
        let to = ui
            .app
            .view
            .to_screen(Point::new(center.x + 5.0, center.y - 5.0));
        ui.drag(from, to);
        let draft = ui.app.pixel_edit.as_deref().expect("stroke draft");
        assert_eq!(draft.bitmap_draft_layer(), Some(lower));
        let id = draft.shape;
        assert!(ui.app.doc().find_shape(id).is_none());

        let assert_order = |ui: &mut Workspace| {
            let frame = ui.frame(Vec::new());
            let label = tr("kind.bitmap_short");
            let pending = row_label(&frame, &label);
            assert_eq!(visible_labels(&frame, &label).count(), 1);
            assert!(row_label(&frame, FIRST).y < pending.y);
            assert!(pending.y < row_label(&frame, SECOND).y);
            assert!(visible_labels(&frame, &tr("bitmap.layers.pixels"))
                .next()
                .is_none());
        };
        assert_order(&mut ui);
        let kind_filter = |key| format!("{} {}", tr("bitmap.filter.by_kind"), tr(key));
        let pixels = ui.icon(&kind_filter("bitmap.filter.pixels"));
        ui.click(pixels);
        assert_order(&mut ui);
        ui.click(pixels);
        let text = ui.icon(&kind_filter("tool.text"));
        ui.click(text);
        let frame = ui.frame(Vec::new());
        assert!(visible_labels(&frame, &tr("kind.bitmap_short"))
            .next()
            .is_none());
        ui.click(text);

        ui.app.choose_bitmap_tool(PixelTool::Move);
        assert!(ui.app.doc().find_shape(id).is_some());
        assert_order(&mut ui);
    });
}

#[test]
fn bitmap_draft_stroke_effect_rows_reopen_the_saved_style() {
    use crate::i18n::{tr, with_thread_language};
    use crate::ui::bitmap_layer_footer_effects::Effect;
    use egui::accesskit::Role;

    with_thread_language("en", || {
        let mut ui = Workspace::new();
        let center = ui.app.page_rect().center();
        ui.app.select(Vec::new());
        ui.app.choose_bitmap_tool(PixelTool::Brush);
        let from = ui.app.view.to_screen(center);
        let to = ui
            .app
            .view
            .to_screen(Point::new(center.x + 5.0, center.y - 5.0));
        ui.drag(from, to);
        let draft = ui.app.pixel_edit.as_deref().expect("stroke draft");
        assert!(draft.bitmap_draft_layer().is_some());
        let id = draft.shape;
        assert!(ui.app.doc().find_shape(id).is_none());

        let shadow = tr(Effect::DropShadow.key());
        ui.click_widget(Role::Button, &tr("bitmap.layers.style_title"));
        wait_for_style_dialog(&mut ui);
        ui.click_widget(Role::Button, &shadow);
        let (distance, initial_distance) = style_distance_slider(&mut ui);
        ui.click(distance);
        let (_, applied_distance) = style_distance_slider(&mut ui);
        assert_ne!(applied_distance, initial_distance);
        ui.click_widget(Role::Button, &tr("dialog.ok"));
        wait_for_style_job(&mut ui, "the draft effect should be applied", |ui, _| {
            ui.app.pixel_edit.as_ref().is_some_and(|edit| {
                edit.pi.layers[edit.pi.active]
                    .style
                    .as_ref()
                    .is_some_and(|style| style.drop_shadow.on)
            })
        });

        let frame = ui.frame(Vec::new());
        let effect = row_label(&frame, &shadow);
        assert!(row_label(&frame, &tr("kind.bitmap_short")).y < effect.y);
        ui.double_click(effect);
        wait_for_style_dialog(&mut ui);
        let (_, reopened_distance) = style_distance_slider(&mut ui);
        assert_eq!(reopened_distance, applied_distance);
        ui.click_widget(Role::Button, &tr("dialog.cancel"));
        assert!(ui.app.doc().find_shape(id).is_none());
        assert_eq!(ui.app.pixel_edit.as_deref().unwrap().shape, id);
    });
}

#[test]
fn double_clicking_a_picture_thumbnail_keeps_it_selected_without_opening_pixel_edit() {
    let mut ui = Workspace::new();
    let center = ui.app.page_rect().center();
    let id = ui.place(FIRST, center, FIRST_COLOR);
    ui.app.select(Vec::new());

    let frame = ui.frame(Vec::new());
    let thumbnail = picture_thumbnail(&ui, &frame, FIRST, id);

    ui.ctx
        .options_mut(|options| options.max_passes = std::num::NonZeroUsize::MIN);
    let time = ui.ctx.input(|input| input.time) + 0.02;
    let step = |ui: &mut Workspace, offset, event| {
        let _ = ui.run_frame_at(vec![event], Some(time + offset));
    };
    step(&mut ui, 0.00, Event::PointerMoved(thumbnail));
    step(&mut ui, 0.02, pointer(thumbnail, true));
    step(&mut ui, 0.04, pointer(thumbnail, false));
    assert_eq!(ui.app.selection, vec![id]);
    step(&mut ui, 0.08, pointer(thumbnail, true));
    step(&mut ui, 0.10, pointer(thumbnail, false));
    assert!(ui
        .ctx
        .input(|input| input.pointer.button_double_clicked(PointerButton::Primary)));
    assert_eq!(ui.app.selection, vec![id]);
    assert!(ui.app.bitmap_object_mode());

    // Both clicks can arrive in the same frame after the previous gesture.
    ui.app.select(Vec::new());
    assert!(ui.app.selection.is_empty());
    let _ = ui.run_frame_at(
        vec![
            pointer(thumbnail, true),
            pointer(thumbnail, false),
            pointer(thumbnail, true),
            pointer(thumbnail, false),
        ],
        Some(time + 1.0),
    );
    assert!(ui
        .ctx
        .input(|input| input.pointer.button_double_clicked(PointerButton::Primary)));
    assert_eq!(ui.app.selection, vec![id]);
    assert!(ui.app.bitmap_object_mode());
}

#[test]
fn ctrl_clicking_a_picture_thumbnail_loads_its_alpha_as_an_undoable_selection() {
    let mut ui = Workspace::new();
    let bitmap = ui.app.active_doc;
    let center = ui.app.page_rect().center();
    let first = ui.place(FIRST, center, FIRST_COLOR);
    ui.app.add_page();
    let page = ui.app.page;
    let center = ui.app.page_rect().center();
    let layer = ui.app.active_layer().expect("picture layer");
    let expected = image::GrayImage::from_fn(64, 64, |x, _| {
        image::Luma([match x {
            0..=15 => 0,
            16..=31 => 96,
            _ => 255,
        }])
    });
    let rgba = RgbaImage::from_fn(64, 64, |x, y| {
        Rgba([30, 150, 60, expected.get_pixel(x, y)[0]])
    });
    let prepared = crate::ops::PreparedImage::encode(rgba).expect("test picture");
    let second = ui
        .app
        .place_prepared_image(
            prepared,
            Some(SECOND.into()),
            Some((64.0, 64.0)),
            center,
            layer,
        )
        .expect("placed picture");
    ui.app.goto_page(0);
    ui.app.select(vec![first]);
    let revision = ui.app.engine.revision();

    let frame = ui.settled_frame();
    ui.ctrl_click(picture_thumbnail(&ui, &frame, SECOND, second));
    assert_eq!(ui.app.active_doc, bitmap);
    assert_eq!(ui.app.page, page);
    let edit = ui.app.pixel_edit.as_ref().expect("open picture");
    assert_eq!(edit.shape, second);
    assert_eq!(edit.pi.sel.as_ref(), Some(&expected));
    assert_eq!(edit.tool, PixelTool::Move);

    let map = |x, y| ui.app.view.to_screen(edit.to_page(x, y));
    let edge = egui::Rect::from_two_pos(map(32.0, 0.0), map(32.0, 64.0)).expand(0.5);
    let frame = ui.frame(Vec::new());
    for color in [egui::Color32::BLACK, egui::Color32::WHITE] {
        assert!(
            frame.iter().any(|item| {
                matches!(&item.shape, egui::Shape::LineSegment { points, stroke }
                if stroke.color == color && stroke.width == 1.0
                    && points.iter().all(|point| edge.contains(*point))
                    && points[0].distance(points[1]) >= 1.0)
            }),
            "missing {color:?} on the selection edge"
        );
    }

    PixelCmd::SelectAll.run(&mut ui.app);
    let frame = ui.settled_frame();
    ui.ctrl_click(picture_thumbnail(&ui, &frame, SECOND, second));
    let edit = ui.app.pixel_edit.as_ref().expect("open picture");
    assert_eq!(edit.pi.sel.as_ref(), Some(&expected));

    ui.undo();
    let edit = ui.app.pixel_edit.as_ref().expect("open picture");
    let previous = image::GrayImage::from_pixel(64, 64, image::Luma([255]));
    assert_eq!(edit.pi.sel.as_ref(), Some(&previous));

    PixelCmd::Redo.run(&mut ui.app);
    let edit = ui.app.pixel_edit.as_ref().expect("open picture");
    assert_eq!(edit.pi.sel.as_ref(), Some(&expected));
    PixelCmd::SelectNone.run(&mut ui.app);
    ui.app.goto_page(0);
    assert_eq!(ui.app.engine.revision(), revision);
}

#[test]
fn rectangular_bitmap_selection_stays_active_and_moves_past_the_layer_edge() {
    let mut ui = Workspace::new();
    let id = ui.place(FIRST, ui.app.page_rect().center(), FIRST_COLOR);
    ui.app.select(vec![id]);
    ui.app.choose_bitmap_tool(PixelTool::RectSelect);
    ui.frame(Vec::new());

    let screen = |ui: &Workspace, x, y| {
        let edit = ui.app.pixel_edit.as_ref().expect("open picture");
        ui.app.view.to_screen(edit.to_page(x, y))
    };
    let a = screen(&ui, 28.25, 20.25);
    let b = screen(&ui, 49.75, 43.75);
    ui.drag(a, b);

    ui.app.choose_bitmap_tool(PixelTool::Move);
    ui.frame(Vec::new());
    let edit = ui
        .app
        .pixel_edit
        .as_ref()
        .expect("pixel selection stays open");
    assert_eq!(edit.shape, id);
    assert_eq!(edit.pi.sel_bounds(), Some([28, 20, 50, 44]));
    let from = screen(&ui, 39.5, 32.5);
    let during = screen(&ui, 60.5, 37.5);
    let at_release = screen(&ui, 73.5, 40.5);
    ui.frame(vec![Event::PointerMoved(from)]);
    ui.frame(vec![pointer(from, true)]);
    ui.frame(vec![Event::PointerMoved(during)]);
    ui.frame(vec![
        Event::PointerMoved(at_release),
        pointer(at_release, false),
    ]);

    let edit = ui.app.pixel_edit.as_ref().expect("open picture after move");
    assert_eq!(edit.pi.sel_bounds(), Some([62, 28, 84, 52]));
    assert_eq!(*edit.pi.img.get_pixel(75, 39), FIRST_COLOR);
    assert_eq!(edit.pi.img.get_pixel(39, 31)[3], 0);
    assert_eq!(*edit.pi.img.get_pixel(18, 15), FIRST_COLOR);
    assert_eq!(screen(&ui, 73.5, 40.5).distance(at_release), 0.0);
    assert_eq!(ui.app.doc().pages.len(), 1);
}

#[test]
fn undo_cancels_an_unfinished_bitmap_pixel_move_before_stepping_history() {
    let mut ui = Workspace::new();
    let id = ui.place(FIRST, ui.app.page_rect().center(), FIRST_COLOR);
    ui.app.select(vec![id]);
    ui.app.choose_bitmap_tool(PixelTool::RectSelect);
    ui.frame(Vec::new());

    let screen = |ui: &Workspace, x, y| {
        let edit = ui.app.pixel_edit.as_ref().expect("open picture");
        ui.app.view.to_screen(edit.to_page(x, y))
    };
    let picture = |ui: &Workspace| ui.app.pixel_edit.as_ref().expect("open picture").pi.clone();
    ui.drag(screen(&ui, 28.25, 20.25), screen(&ui, 49.75, 43.75));
    ui.app.choose_bitmap_tool(PixelTool::Move);
    ui.frame(Vec::new());
    let before = picture(&ui);
    assert_eq!(before.sel_bounds(), Some([28, 20, 50, 44]));

    let from = screen(&ui, 39.5, 32.5);
    let first = screen(&ui, 47.5, 37.5);
    ui.drag(from, first);
    let after = picture(&ui);
    assert_eq!(after.sel_bounds(), Some([36, 25, 58, 49]));

    let during = screen(&ui, 67.5, 43.5);
    let at_release = screen(&ui, 77.5, 47.5);
    ui.press_at(first);
    ui.frame(vec![Event::PointerMoved(during)]);
    let edit = ui.app.pixel_edit.as_ref().expect("open picture");
    assert!(!edit.placement.is_identity());

    ui.undo();
    let edit = ui.app.pixel_edit.as_ref().expect("open picture");
    assert!(edit.placement.is_identity());
    assert!(edit.move_drag.is_none());
    assert_eq!(picture(&ui), after);

    ui.frame(vec![Event::PointerMoved(at_release)]);
    ui.frame(vec![pointer(at_release, false)]);
    assert_eq!(picture(&ui), after);

    ui.undo();
    assert_eq!(picture(&ui), before);
    ui.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(picture(&ui), after);
}

#[test]
fn ctrl_clicking_a_picture_name_toggles_object_selection() {
    let mut ui = Workspace::new();
    let center = ui.app.page_rect().center();
    let first = ui.place(FIRST, center, FIRST_COLOR);
    let second = ui.place(SECOND, center, SECOND_COLOR);
    ui.app.select(vec![first]);

    let frame = ui.frame(Vec::new());
    ui.ctrl_click(row_label(&frame, SECOND));
    assert!(ui.app.bitmap_object_mode());
    assert_eq!(ui.app.selection, vec![first, second]);

    let frame = ui.frame(Vec::new());
    ui.ctrl_click(row_label(&frame, SECOND));
    assert!(ui.app.bitmap_object_mode());
    assert_eq!(ui.app.selection, vec![first]);
}

fn place_bitmap_caption(ui: &mut Workspace, text: &str) -> (ShapeId, Point) {
    tracedraw_text::install();
    ui.app.choose_bitmap_tool(PixelTool::Text);
    ui.frame(Vec::new());
    let baseline = ui.app.view.to_screen(ui.app.page_rect().center());
    ui.click(baseline);
    ui.frame(vec![Event::Text(text.into())]);

    let edit = ui.app.pixel_edit.as_ref().expect("editing caption");
    let pixels = edit
        .pi
        .layer_pixels(edit.pi.active)
        .expect("caption pixels");
    let [x0, y0, x1, y1] = crate::pixel_text::shown_box(pixels).expect("visible caption");
    let hit = edit.to_page((x0 + x1) as f32 * 0.5, (y0 + y1) as f32 * 0.5);
    let id = edit.shape;
    ui.app.choose_bitmap_tool(PixelTool::Move);
    (id, hit)
}

#[test]
fn a_small_bitmap_text_drag_still_requires_two_clicks_to_edit() {
    let mut ui = Workspace::new();
    let (id, hit) = place_bitmap_caption(&mut ui, "Caption");
    assert_eq!(ui.app.pick_at(hit), Some(id));
    ui.app.snap.off = true;
    ui.ctx
        .options_mut(|options| options.max_passes = std::num::NonZeroUsize::MIN);
    let time = ui.ctx.input(|input| input.time) + 1.0;
    ui.run_frame_at(Vec::new(), Some(time));

    let from = ui.app.view.to_screen(hit);
    let to = from + egui::vec2(2.0, 0.0);
    let previous_step = ui.app.engine.last_step_id();
    ui.press_at(from);
    ui.frame(vec![Event::PointerMoved(to)]);
    assert!(matches!(ui.app.drag, crate::app::Drag::Move { total, .. } if total.hypot() > 0.0));
    ui.frame(vec![pointer(to, false)]);
    let moved = ui
        .app
        .engine
        .last_step_id()
        .expect("committed caption move");
    assert_ne!(Some(moved), previous_step);
    assert!(ui.app.bitmap_object_mode());

    ui.click(to);
    assert!(ui.app.bitmap_object_mode());
    assert_eq!(ui.app.selection, vec![id]);
    ui.click(to);
    let edit = ui
        .app
        .pixel_edit
        .as_ref()
        .expect("double-click edits the caption");
    assert_eq!(edit.tool, PixelTool::Text);
    assert_eq!(edit.shape, id);
    assert_eq!(
        edit.active_text().expect("editable caption").text,
        "Caption"
    );
    assert_eq!(ui.app.engine.last_step_id(), Some(moved));
}

#[test]
fn double_clicking_locked_bitmap_text_keeps_the_move_tool() {
    use crate::bitmap_layer_locks::{self, Lock};

    for lock in [Lock::Pixels, Lock::Transparency] {
        let mut ui = Workspace::new();
        let (id, hit) = place_bitmap_caption(&mut ui, "Caption");
        assert!(bitmap_layer_locks::set(&mut ui.app, id, lock, true));
        assert_eq!(ui.app.pick_at(hit), Some(id));

        ui.ctx
            .options_mut(|options| options.max_passes = std::num::NonZeroUsize::MIN);
        let time = ui.ctx.input(|input| input.time) + 1.0;
        let _ = ui.run_frame_at(Vec::new(), Some(time));
        let at = ui.app.view.to_screen(hit);
        ui.click(at);
        let revision = ui.app.engine.revision();
        ui.frame(vec![pointer(at, true)]);
        ui.frame(vec![pointer(at, false)]);
        assert!(ui
            .ctx
            .input(|input| input.pointer.button_double_clicked(PointerButton::Primary)));
        assert!(ui.app.bitmap_object_mode(), "{lock:?}");
        assert_eq!(ui.app.selection, vec![id]);
        assert_eq!(ui.app.engine.revision(), revision);
        assert_eq!(
            ui.app.pixel_edit.as_ref().map(|edit| edit.tool),
            Some(PixelTool::Move)
        );
    }
}

#[test]
fn the_layer_panel_lists_all_pages_and_goes_to_the_picked_picture() {
    tracedraw_text::install();
    let mut ui = Workspace::new();
    let first_page = ui.app.page;
    let center = ui.app.page_rect().center();
    ui.place(FIRST, center, FIRST_COLOR);
    ui.app.add_page();
    let second_page = ui.app.page;
    ui.app.run(Command::RenamePage {
        page: second_page,
        name: "Composition".into(),
    });
    let second = ui.place(SECOND, center, SECOND_COLOR);

    ui.app.choose_bitmap_tool(PixelTool::Text);
    ui.frame(Vec::new());
    let caption_at = ui.app.view.to_screen(Point::new(center.x + 40.0, center.y));
    ui.click(caption_at);
    ui.frame(vec![Event::Text("Caption".into())]);
    let text = ui.app.pixel_edit.as_ref().expect("caption edit").shape;
    ui.app.choose_bitmap_tool(PixelTool::Move);
    ui.app.run(Command::SetShapeName {
        shape: text,
        name: Some("Caption".into()),
    });
    ui.app.add_page();
    let empty_page = ui.app.page;
    ui.app.goto_page(0);

    let frame = ui.frame(Vec::new());
    let first_heading = page_heading(&ui.app, &frame, 0);
    let second_heading = page_heading(&ui.app, &frame, 1);
    let empty_heading = page_heading(&ui.app, &frame, 2);
    let first_row = row_label(&frame, FIRST);
    let second_row = row_label(&frame, SECOND);
    let caption_row = row_label(&frame, "Caption");
    assert!(first_heading.y < first_row.y && first_row.y < second_heading.y);
    assert!(second_heading.y < caption_row.y && caption_row.y < second_row.y);
    assert!(second_row.y < empty_heading.y);

    let revision = ui.app.engine.revision();
    ui.drag(first_row, second_row);
    assert_eq!(ui.app.page, first_page);
    assert_eq!(ui.app.engine.revision(), revision);

    ui.click(second_row);
    assert_eq!(ui.app.page, second_page);
    assert_eq!(ui.app.selection, vec![second]);

    let frame = ui.frame(Vec::new());
    let empty_heading = page_heading(&ui.app, &frame, 2);
    ui.click(empty_heading);
    assert_eq!(ui.app.page, empty_page);
    assert!(ui.app.selection.is_empty());
    let frame = ui.frame(Vec::new());
    assert!(row_label(&frame, FIRST).y < row_label(&frame, SECOND).y);
}

#[test]
fn the_layer_panel_lists_shared_pictures_once_and_uses_an_applicable_page() {
    let mut ui = Workspace::new();
    let first_page = ui.app.page;
    ui.app.add_page();
    let second_page = ui.app.page;
    let at = ui.app.page_rect().center();

    ui.app.run(Command::AddMasterLayer {
        name: "All pages".into(),
        scope: MasterScope::All,
    });
    let all_layer = ui.app.doc().master.last().expect("shared layer").id;
    let all = ui.place_on_layer("Emblem", at, FIRST_COLOR, all_layer);
    ui.app.run(Command::AddMasterLayer {
        name: "Even pages".into(),
        scope: MasterScope::Even,
    });
    let even_layer = ui.app.doc().master.last().expect("shared layer").id;
    let even = ui.place_on_layer("Watermark", at, SECOND_COLOR, even_layer);
    ui.app.goto_page(0);
    assert_eq!(ui.app.page, first_page);

    let group = crate::i18n::tr("docker.master_page");
    let frame = ui.frame(Vec::new());
    let heading = row_label(&frame, &group);
    assert_eq!(visible_labels(&frame, "Emblem").count(), 1);
    assert_eq!(visible_labels(&frame, "Watermark").count(), 1);
    assert!(heading.y < row_label(&frame, "Emblem").y);
    let even_row = row_label(&frame, "Watermark");
    assert!(heading.y < even_row.y);
    ui.click(even_row);
    assert_eq!(ui.app.page, second_page);
    assert_eq!(ui.app.selection, vec![even]);

    let frame = ui.frame(Vec::new());
    assert_eq!(visible_labels(&frame, "Emblem").count(), 1);
    assert_eq!(visible_labels(&frame, "Watermark").count(), 1);
    ui.click(row_label(&frame, "Emblem"));
    assert_eq!(ui.app.page, second_page);
    assert_eq!(ui.app.selection, vec![all]);
}

#[test]
fn picking_a_picture_on_another_page_commits_the_previous_pages_pixels() {
    let mut ui = Workspace::new();
    let center = ui.app.page_rect().center();
    let first = ui.place(FIRST, center, FIRST_COLOR);
    ui.app.add_page();
    let second_page = ui.app.page;
    let second = ui.place(SECOND, center, SECOND_COLOR);
    ui.app.goto_page(0);
    ui.app.select(vec![first]);
    ui.app.choose_bitmap_tool(PixelTool::Brush);
    ui.frame(Vec::new());
    let first_screen = ui.app.view.to_screen(center);
    ui.click(first_screen);

    let edit = ui.app.pixel_edit.as_ref().expect("first picture edit");
    assert_eq!(edit.shape, first);
    assert_eq!(edit.pi.seen_at(32, 32), Some(INK));
    assert_eq!(
        *picture_pixels(&ui.app, first).get_pixel(32, 32),
        FIRST_COLOR
    );

    let frame = ui.frame(Vec::new());
    ui.click(row_label(&frame, SECOND));
    assert_eq!(ui.app.page, second_page);
    assert_eq!(*picture_pixels(&ui.app, first).get_pixel(32, 32), INK);

    let edit = ui.app.pixel_edit.as_ref().expect("second picture edit");
    assert_eq!(edit.shape, second);
    assert_eq!(edit.tool, PixelTool::Brush);
    assert_eq!(edit.pi.seen_at(32, 32), Some(SECOND_COLOR));
}

#[test]
fn clicking_another_picture_row_keeps_the_brush_and_commits_its_previous_work() {
    let mut ui = Workspace::new();
    let center = ui.app.page_rect().center();
    let first_at = Point::new(center.x - 25.0, center.y);
    let second_at = Point::new(center.x + 25.0, center.y);
    let first = ui.place(FIRST, first_at, FIRST_COLOR);
    let second = ui.place(SECOND, second_at, SECOND_COLOR);
    ui.app.select(vec![first]);
    ui.app.choose_bitmap_tool(PixelTool::Brush);
    ui.frame(Vec::new());
    let first_screen = ui.app.view.to_screen(first_at);
    ui.click(first_screen);

    let edit = ui.app.pixel_edit.as_ref().expect("first picture edit");
    assert_eq!(edit.shape, first);
    assert_eq!(edit.pi.seen_at(32, 32), Some(INK));
    assert_eq!(
        *picture_pixels(&ui.app, first).get_pixel(32, 32),
        FIRST_COLOR
    );

    let frame = ui.frame(Vec::new());
    let first_row = row_label(&frame, FIRST);
    let second_row = row_label(&frame, SECOND);
    assert!(!ui.app.canvas_rect.contains(first_row) && !ui.app.canvas_rect.contains(second_row));
    ui.click(second_row);

    let edit = ui.app.pixel_edit.as_ref().expect("second picture edit");
    assert_eq!(edit.shape, second);
    assert_eq!(edit.tool, PixelTool::Brush);
    assert_eq!(*picture_pixels(&ui.app, first).get_pixel(32, 32), INK);
    assert_eq!(edit.pi.seen_at(32, 32), Some(SECOND_COLOR));
    let second_screen = ui.app.view.to_screen(second_at);
    ui.click(second_screen);
    let edit = ui.app.pixel_edit.as_ref().expect("second picture edit");
    assert_eq!(edit.pi.seen_at(32, 32), Some(INK));
}

#[test]
fn selecting_an_embedded_picture_finishes_paint_and_targets_its_appearance() {
    let mut ui = Workspace::new();
    let center = ui.app.page_rect().center();
    let first_at = Point::new(center.x - 25.0, center.y);
    let embedded_at = Point::new(center.x + 25.0, center.y);
    let first = ui.place(FIRST, first_at, FIRST_COLOR);
    assert!(ui.app.insert_embedded_bitmap(
        RgbaImage::from_pixel(64, 64, SECOND_COLOR),
        Some(embedded_at),
        "Embedded".into(),
    ));
    let embedded = *ui.app.selection.first().expect("inserted embedded picture");

    ui.app.select(vec![first]);
    ui.app.choose_bitmap_tool(PixelTool::Brush);
    ui.frame(Vec::new());
    let first_screen = ui.app.view.to_screen(first_at);
    ui.click(first_screen);
    assert_eq!(
        *picture_pixels(&ui.app, first).get_pixel(32, 32),
        FIRST_COLOR,
        "the active brush edit remains staged before switching rows"
    );

    let frame = ui.frame(Vec::new());
    ui.click(row_label(&frame, "Embedded"));

    assert_eq!(ui.app.selection, vec![embedded]);
    assert!(ui.app.bitmap_object_mode());
    assert_eq!(
        ui.app.pixel_edit.as_ref().expect("bitmap canvas").tool,
        PixelTool::Brush
    );
    assert_eq!(*picture_pixels(&ui.app, first).get_pixel(32, 32), INK);

    let rail = super::slider::rail_rect(&ui.ctx, &crate::i18n::tr("pixel.opt.opacity"))
        .expect("the embedded picture's opacity rail");
    let at = |fraction| egui::pos2(rail.left() + fraction * rail.width(), rail.center().y);
    ui.drag(at(0.75), at(0.4));

    let first_opacity = ui
        .app
        .doc()
        .find_shape(first)
        .expect("first picture")
        .opacity;
    let embedded_opacity = ui
        .app
        .doc()
        .find_shape(embedded)
        .expect("embedded picture")
        .opacity;
    assert_eq!(first_opacity, 1.0, "the previous picture stays unchanged");
    assert!((0.35..=0.45).contains(&embedded_opacity));
}

#[test]
fn rasterizing_another_pages_embedded_image_from_its_row_opens_that_page() {
    use crate::bitmap_layer_kind::is_embedded;
    use crate::bitmap_layer_locks::{self, Lock};
    use crate::i18n::tr;

    let mut ui = Workspace::new();
    ui.app.add_page();
    assert_eq!(ui.app.page_index(), 1);
    let pixels = RgbaImage::from_pixel(8, 8, SECOND_COLOR);
    let name = "Embedded on second page";
    assert!(ui
        .app
        .insert_embedded_bitmap(pixels.clone(), None, name.into()));
    let id = *ui.app.selection.first().expect("inserted embedded picture");
    ui.app.goto_page(0);
    let rasterize = tr("bitmap.layers.rasterize");
    let context_menu = |ui: &mut Workspace| {
        let at = row_label(&ui.frame(Vec::new()), name);
        ui.frame(vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            ui.frame(vec![Event::PointerButton {
                pos: at,
                button: PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
        let menu = row_label(&ui.frame(Vec::new()), &rasterize);
        ui.click(menu);
    };

    assert!(bitmap_layer_locks::set(&mut ui.app, id, Lock::Pixels, true));
    context_menu(&mut ui);
    assert_eq!(ui.app.page_index(), 0);
    assert!(is_embedded(
        ui.app.doc().find_shape(id).expect("still embedded")
    ));
    ui.key(Key::Escape, Modifiers::NONE);

    assert!(bitmap_layer_locks::set(
        &mut ui.app,
        id,
        Lock::Pixels,
        false
    ));
    context_menu(&mut ui);
    assert_eq!(ui.app.page_index(), 1);
    assert_eq!(ui.app.selection, [id]);
    assert!(ui.app.can_edit_bitmap(id));
    assert_eq!(picture_pixels(&ui.app, id), pixels);
    ui.undo();
    assert!(is_embedded(
        ui.app
            .doc()
            .find_shape(id)
            .expect("restored embedded image")
    ));
}

#[test]
fn dragging_picture_rows_reorders_the_canvas_and_undo_restores_it() {
    let mut ui = Workspace::new();
    let center = ui.app.page_rect().center();
    let first = ui.place(FIRST, center, FIRST_COLOR);
    let second = ui.place(SECOND, center, SECOND_COLOR);
    ui.app.select(Vec::new());
    assert_eq!(ui.app.pick_at(center), Some(second));

    let rows = ui.frame(Vec::new());
    let lower = row_label(&rows, FIRST);
    let upper = row_label(&rows, SECOND);
    assert!(upper.y < lower.y);
    ui.drag(lower, upper);
    assert_eq!(ui.app.pick_at(center), Some(first));
    let rows = ui.frame(Vec::new());
    assert!(row_label(&rows, FIRST).y < row_label(&rows, SECOND).y);
    ui.undo();
    assert_eq!(ui.app.pick_at(center), Some(second));

    let rows = ui.frame(Vec::new());
    let lower = row_label(&rows, FIRST);
    let upper = row_label(&rows, SECOND);
    let lower_edge = lower + egui::vec2(0.0, (lower.y - upper.y) / 2.0);
    ui.drag(upper, lower_edge);
    assert_eq!(ui.app.pick_at(center), Some(first));
    ui.undo();
    assert_eq!(ui.app.pick_at(center), Some(second));

    let rows = ui.frame(Vec::new());
    let rev = ui.app.engine.revision();
    let off_panel = ui.app.view.to_screen(center);
    ui.drag(row_label(&rows, FIRST), off_panel);
    assert_eq!(ui.app.engine.revision(), rev);
    assert_eq!(ui.app.pick_at(center), Some(second));
}

#[test]
fn new_bitmap_background_and_drawn_rectangles_are_separate_visible_layers() {
    use crate::app::EditorKind;
    use crate::bitmap_layer_locks::{self, Lock};
    use crate::new_document::{self, NewDocState};

    let mut ui = Workspace::new();
    let mut state = NewDocState::from_settings(&ui.app.settings.new_document, "Artwork".into());
    state.editor = EditorKind::Bitmap;
    state.settings.values.width_mm = 80.0;
    state.settings.values.height_mm = 60.0;
    state.settings.values.dpi = 72.0;
    new_document::create(&mut ui.app, &state);
    ui.frame(Vec::new());
    ui.app.zoom_to_page();
    ui.frame(Vec::new());

    let background_name = crate::i18n::tr("pixel.layer.background");
    let background = ui.app.doc().pages[0]
        .layers
        .iter()
        .flat_map(|layer| &layer.shapes)
        .find(|shape| shape.name.as_deref() == Some(background_name.as_str()))
        .expect("new document background");
    assert!(bitmap_layer_locks::is_set(background, Lock::Position));
    assert!(bitmap_layer_locks::is_set(background, Lock::Transparency));
    let background = background.id;
    assert!(ui.app.engine.undo_label().is_none());
    row_label(&ui.frame(Vec::new()), &background_name);

    ui.app.choose_bitmap_tool(PixelTool::Shape);
    ui.frame(Vec::new());
    let center = ui.app.page_rect().center();
    let position = |x, y| Point::new(center.x + x, center.y + y);
    let first_from = ui.app.view.to_screen(position(-28.0, -15.0));
    let first_to = ui.app.view.to_screen(position(-3.0, 8.0));
    ui.drag(first_from, first_to);
    let [first] = ui.app.selection.as_slice() else {
        panic!("rectangle should be selected on release");
    };
    let first = *first;
    assert_ne!(first, background);

    // Start the next gesture over the first rectangle and leave both on the page.
    let second_from = ui.app.view.to_screen(position(-8.0, -2.0));
    let second_to = ui.app.view.to_screen(position(21.0, 18.0));
    ui.drag(second_from, second_to);
    let [second] = ui.app.selection.as_slice() else {
        panic!("next rectangle should be selected on release");
    };
    let second = *second;
    assert_ne!(second, first);
    assert_ne!(second, background);
    let names = [first, second].map(|id| {
        let shape = ui.app.doc().find_shape(id).expect("separate rectangle");
        assert_eq!(
            crate::bitmap_layer_kind::kind(shape),
            crate::bitmap_layer_kind::Kind::Shape
        );
        shape.name.clone().expect("rectangle layer name")
    });
    let rows = ui.frame(Vec::new());
    let bottom = row_label(&rows, &background_name);
    if names[0] == names[1] {
        let rectangles: Vec<_> = visible_labels(&rows, &names[0])
            .filter(|row| row.x > ui.app.canvas_rect.right())
            .collect();
        assert_eq!(rectangles.len(), 2);
        assert!(rectangles.iter().all(|row| row.y < bottom.y));
    } else {
        assert!(row_label(&rows, &names[1]).y < row_label(&rows, &names[0]).y);
        assert!(row_label(&rows, &names[0]).y < bottom.y);
    }

    ui.app.choose_bitmap_tool(PixelTool::Move);
    ui.frame(Vec::new());
    let first_at = position(-21.0, -6.0);
    let second_at = position(9.0, 12.0);
    assert_eq!(ui.app.pick_at(first_at), Some(first));
    assert_eq!(ui.app.pick_at(second_at), Some(second));
    let second_before = ui
        .app
        .doc()
        .find_shape(second)
        .expect("second rectangle")
        .transform;
    let moved_to = position(-21.0, 13.0);
    ui.drag(
        ui.app.view.to_screen(first_at),
        ui.app.view.to_screen(moved_to),
    );
    assert_eq!(ui.app.pick_at(moved_to), Some(first));
    assert_eq!(
        ui.app
            .doc()
            .find_shape(second)
            .expect("second rectangle")
            .transform,
        second_before
    );
    ui.undo();
    assert_eq!(ui.app.pick_at(first_at), Some(first));
    ui.undo();
    assert!(ui.app.doc().find_shape(second).is_none());
    assert!(ui.app.doc().find_shape(background).is_some());
    ui.app.redo();
    assert_eq!(ui.app.pick_at(second_at), Some(second));
}

#[test]
fn bitmap_tool_flyouts_fit_localized_names_and_shortcuts() {
    use super::bitmap_tools::{flyout_item_id, shortcut, tool_button_id};
    use super::pixel_mode::GROUPS;
    use crate::bitmap_shape::BitmapShape;
    use crate::i18n::{tr, with_thread_language};

    let screenshot = std::env::var_os("TRACEDRAW_BITMAP_FLYOUT_SHOT");
    for language in ["en", "zh-CN"] {
        with_thread_language(language, || {
            let mut ui = Workspace::open(screenshot.as_ref().map(|_| Textures::default()));
            for group in GROUPS {
                let shape_group = group == [PixelTool::Shape];
                if group.len() == 1 && !shape_group {
                    continue;
                }
                let root = group[0];
                let before = ui.app.engine.last_step_id();
                let button = ui
                    .ctx
                    .read_response(tool_button_id(root))
                    .expect("tool button");
                ui.click(button.rect.right_bottom() - egui::Vec2::splat(4.0));
                let frame = ui.frame(Vec::new());
                let items = if shape_group {
                    BitmapShape::ALL
                        .into_iter()
                        .map(|shape| (shape.key(), "Shift+F6".to_owned()))
                        .collect::<Vec<_>>()
                } else {
                    group
                        .iter()
                        .map(|tool| (tool.key(), shortcut(*tool)))
                        .collect()
                };
                let mut widest_name_right = f32::NEG_INFINITY;
                let mut widest_shortcut_left = f32::INFINITY;
                for (key, shortcut) in items {
                    let row = ui.ctx.read_response(flyout_item_id(key)).expect(key).rect;
                    let text_rect = |label: &str| {
                        frame
                            .iter()
                            .find_map(|shape| {
                                let egui::Shape::Text(text) = &shape.shape else {
                                    return None;
                                };
                                let rect = egui::Rect::from_min_size(text.pos, text.galley.size());
                                (text.galley.text() == label && row.contains(rect.center()))
                                    .then_some(rect)
                            })
                            .unwrap_or_else(|| panic!("{language} {root:?}: missing {label:?}"))
                    };
                    let name = text_rect(&tr(key));
                    assert!(row.contains_rect(name));
                    widest_name_right = widest_name_right.max(name.right());
                    if !shortcut.is_empty() {
                        let key = text_rect(&shortcut);
                        assert!(row.contains_rect(key));
                        assert!((row.right() - key.right() - 10.0).abs() < 1.0);
                        widest_shortcut_left = widest_shortcut_left.min(key.left());
                    }
                }
                let gap = widest_shortcut_left - widest_name_right;
                assert!((13.0..=16.0).contains(&gap), "{language} {root:?}: {gap}");

                if let Some(path) = screenshot
                    .as_ref()
                    .filter(|_| language == "zh-CN" && shape_group)
                {
                    let scale = ui.ctx.pixels_per_point();
                    let mut shot = Canvas::new(WINDOW[0], WINDOW[1]);
                    shot.paint(
                        ui.textures.as_ref().expect("captured textures"),
                        &ui.ctx.tessellate(frame, scale),
                    );
                    shot.save(std::path::Path::new(path), (0, 0, 640, 600));
                }
                ui.key(Key::Escape, Modifiers::NONE);
                assert_eq!(ui.app.engine.last_step_id(), before);
            }
        });
    }
}

#[test]
fn bitmap_shape_flyout_selects_a_tool_without_drawing_on_the_canvas() {
    use crate::bitmap_shape::BitmapShape;
    use crate::i18n::tr;

    let mut ui = Workspace::new();
    let before = ui.app.engine.last_step_id();
    let button_id = super::bitmap_tools::tool_button_id(PixelTool::Shape);
    for shape in BitmapShape::ALL
        .into_iter()
        .rev()
        .chain([BitmapShape::Ellipse])
    {
        let button = ui
            .ctx
            .read_response(button_id)
            .expect("shape toolbox button");
        let arrow = button.rect.right_bottom() - egui::Vec2::splat(4.0);
        assert!(button.interact_rect.contains(arrow));
        ui.click(arrow);
        ui.frame(Vec::new());
        let row = ui.ctx.read_response(super::bitmap_tools::flyout_item_id(shape.key()))
            .unwrap_or_else(|| {
                let flyout = ui.ctx.data(|d| {
                    d.get_temp::<Option<usize>>(super::bitmap_tools::flyout_id())
                        .flatten()
                });
                let layer = ui.ctx.layer_id_at(arrow);
                panic!("{shape:?} menu row, flyout {flyout:?}, arrow {arrow:?} on {layer:?}, expected {:?}", button.layer_id);
            });
        let point = row.rect.center();
        assert_eq!(ui.ctx.layer_id_at(point), Some(row.layer_id), "{shape:?}");
        ui.click(point);
        assert_eq!(ui.app.bitmap_shape_options().kind, shape);
        assert_eq!(ui.app.engine.last_step_id(), before);
        assert!(ui.app.bitmap_object_mode());
    }
    let ellipse = tr(BitmapShape::Ellipse.key());
    ui.widget(egui::accesskit::Role::Button, &ellipse);

    let center = ui.app.view.to_screen(ui.app.page_rect().center());
    ui.drag(
        center - egui::vec2(45.0, 30.0),
        center + egui::vec2(45.0, 30.0),
    );
    let [id] = ui.app.selection.as_slice() else {
        panic!("one ellipse layer is selected");
    };
    let id = *id;
    let layer = ui.app.doc().find_shape(id).expect("ellipse layer");
    assert_eq!(layer.name.as_deref(), Some(ellipse.as_str()));
    let pixels = picture_pixels(&ui.app, id);
    assert_eq!(pixels.get_pixel(0, 0).0[3], 0);
    assert_eq!(
        *pixels.get_pixel(pixels.width() / 2, pixels.height() / 2),
        INK
    );
    ui.undo();
    assert!(ui.app.doc().find_shape(id).is_none());
    ui.key(Key::F6, Modifiers::NONE);
    assert_eq!(ui.app.bitmap_shape_options().kind, BitmapShape::Ellipse);
    ui.key(Key::F6, Modifiers::SHIFT);
    assert_eq!(ui.app.bitmap_shape_options().kind, BitmapShape::Triangle);
}

#[test]
fn fast_bitmap_rectangle_drags_commit_new_layers_at_the_release_position() {
    let mut ui = Workspace::new();
    ui.app.choose_bitmap_tool(PixelTool::Shape);
    ui.frame(Vec::new());
    let center = ui.app.page_rect().center();
    let view = ui.app.view;
    let at = |dx, dy| view.to_screen(Point::new(center.x + dx, center.y + dy));
    ui.drag(at(-25.0, -18.0), at(15.0, 14.0));
    let [first] = ui.app.selection.as_slice() else {
        panic!("first rectangle should be selected");
    };
    let first = *first;
    let first_before = ui
        .app
        .doc()
        .find_shape(first)
        .expect("first rectangle")
        .bounds();
    let start = at(0.0, 0.0);
    let mut rectangles = vec![first];
    let check_layer = |ui: &Workspace, rectangles: &mut Vec<ShapeId>, from, release| {
        let [id] = ui.app.selection.as_slice() else {
            panic!("new rectangle should be selected");
        };
        assert!(!rectangles.contains(id));
        rectangles.push(*id);
        let new_rectangle = ui.app.doc().find_shape(*id).expect("new rectangle layer");
        let expected =
            crate::bitmap_shape::bounds(&ui.app, view.to_page(from), view.to_page(release))
                .expect("pixel-aligned bounds");
        assert_eq!(new_rectangle.bounds(), expected);
        assert_eq!(
            ui.app
                .doc()
                .find_shape(first)
                .expect("first rectangle")
                .bounds(),
            first_before
        );
    };

    for (same_frame, release) in [(false, at(26.0, 22.0)), (true, at(-37.0, -28.0))] {
        ui.app.select(vec![first]);
        ui.frame(vec![Event::PointerMoved(start)]);
        let mut events = vec![pointer(start, true)];
        if !same_frame {
            ui.frame(std::mem::take(&mut events));
        }
        events.extend([
            Event::PointerMoved(start.lerp(release, 0.6)),
            pointer(release, false),
            Event::PointerGone,
        ]);
        ui.frame(events);

        check_layer(&ui, &mut rectangles, start, release);
        assert!(matches!(ui.app.drag, crate::app::Drag::None));
    }

    let release = at(32.0, -22.0);
    let next_start = at(-7.0, 8.0);
    let next_release = at(-31.0, 25.0);
    ui.frame(vec![Event::PointerMoved(start)]);
    ui.frame(vec![pointer(start, true)]);
    ui.frame(vec![
        pointer(release, false),
        Event::PointerMoved(next_start),
        pointer(next_start, true),
    ]);
    check_layer(&ui, &mut rectangles, start, release);
    assert!(matches!(ui.app.drag, crate::app::Drag::BitmapShape { .. }));
    ui.frame(vec![pointer(next_release, false), Event::PointerGone]);
    check_layer(&ui, &mut rectangles, next_start, next_release);
    assert!(matches!(ui.app.drag, crate::app::Drag::None));

    let step = ui.app.engine.last_step_id();
    let selection = ui.app.selection.clone();
    ui.frame(vec![Event::PointerMoved(start)]);
    ui.frame(vec![pointer(start, true), pointer(start, false)]);
    assert_eq!(ui.app.engine.last_step_id(), step);
    assert_eq!(ui.app.selection, selection);
    for id in rectangles {
        assert!(ui.app.doc().find_shape(id).is_some());
    }
}

#[test]
fn brush_gestures_keep_the_lower_picture_and_paint_through_the_release_point() {
    let mut ui = Workspace::new();
    let center = ui.app.page_rect().center();
    let first = ui.place(FIRST, center, FIRST_COLOR);
    let second_at = Point::new(center.x + 16.0, center.y);
    let second = ui.place(SECOND, second_at, SECOND_COLOR);
    let first_row = row_label(&ui.frame(Vec::new()), FIRST);
    ui.click(first_row);
    ui.app.choose_bitmap_tool(PixelTool::Brush);
    ui.frame(Vec::new());
    let [quick_from, quick_to, from, middle, to] = {
        let edit = ui.app.pixel_edit.as_ref().expect("active brush target");
        assert_eq!(edit.shape, first);
        [
            (8.5, 20.5),
            (52.5, 20.5),
            (8.5, 44.5),
            (24.5, 44.5),
            (52.5, 44.5),
        ]
        .map(|(x, y)| ui.app.view.to_screen(edit.to_page(x, y)))
    };
    assert!(ui.app.canvas_rect.contains(quick_from));
    assert!(ui.app.canvas_rect.contains(quick_to));
    assert_eq!(ui.app.pick_at(ui.app.view.to_page(quick_to)), Some(second));

    ui.frame(vec![Event::PointerMoved(quick_from)]);
    ui.frame(vec![
        pointer(quick_from, true),
        Event::PointerMoved(quick_to),
        pointer(quick_to, false),
    ]);

    ui.frame(vec![Event::PointerMoved(from)]);
    ui.frame(vec![pointer(from, true)]);
    ui.frame(vec![Event::PointerMoved(middle)]);
    ui.frame(vec![Event::PointerMoved(to), pointer(to, false)]);
    ui.app.choose_bitmap_tool(PixelTool::Move);

    let lower = picture_pixels(&ui.app, first);
    for (x, y) in [(8, 20), (30, 20), (52, 20), (8, 44), (52, 44)] {
        assert_eq!(*lower.get_pixel(x, y), INK, "brush pixel at {x}, {y}");
    }
    assert!(picture_pixels(&ui.app, second)
        .pixels()
        .all(|px| *px == SECOND_COLOR));
}

#[test]
fn new_bitmap_layer_can_hold_paint_with_an_existing_picture_on_the_page() {
    let mut ui = Workspace::new();
    let center = ui.app.page_rect().center();
    let first_at = Point::new(center.x - 25.0, center.y);
    let first = ui.place(FIRST, first_at, FIRST_COLOR);
    ui.app.select(Vec::new());
    ui.app.choose_bitmap_tool(PixelTool::Brush);
    assert!(PixelCmd::LayerNew.enabled(&ui.app));
    PixelCmd::LayerNew.run(&mut ui.app);
    assert!(!ui.app.bitmap_object_mode());
    let next = ui.app.pixel_edit.as_ref().expect("new paint layer").shape;
    assert_ne!(next, first);
    row_label(&ui.frame(Vec::new()), FIRST);

    let screen = ui.app.view.to_screen(center);
    ui.click(screen);
    ui.app.choose_bitmap_tool(PixelTool::Move);
    assert_eq!(ui.app.pick_at(center), Some(next));
    assert_eq!(ui.app.pick_at(first_at), Some(first));
    assert!(picture_pixels(&ui.app, next)
        .pixels()
        .any(|pixel| *pixel == INK));
    assert_eq!(
        *picture_pixels(&ui.app, first).get_pixel(32, 32),
        FIRST_COLOR
    );
}

#[test]
fn renaming_a_picture_and_dragging_its_opacity_are_separate_undo_steps() {
    let mut ui = Workspace::new();
    let center = ui.app.page_rect().center();
    let id = ui.place(FIRST, center, FIRST_COLOR);
    let label = row_label(&ui.frame(Vec::new()), FIRST);
    ui.click(label);
    ui.click(label);
    assert!(
        ui.ctx.egui_wants_keyboard_input(),
        "the name field has focus"
    );
    ui.key(Key::A, Modifiers::COMMAND);
    ui.frame(vec![Event::Text("Copper".into())]);
    ui.key(Key::Enter, Modifiers::NONE);
    row_label(&ui.frame(Vec::new()), "Copper");
    assert!(ui.app.bitmap_object_mode());

    let opacity = |app: &App| app.doc().find_shape(id).expect("picture").opacity;
    let renamed = ui.app.engine.last_step_id();
    let rail = super::slider::rail_rect(&ui.ctx, &crate::i18n::tr("pixel.opt.opacity"))
        .expect("the picture's opacity rail");
    let at = |fraction| egui::pos2(rail.left() + fraction * rail.width(), rail.center().y);
    let from = at(0.70);
    ui.frame(vec![Event::PointerMoved(from)]);
    ui.frame(vec![pointer(from, true)]);
    assert_eq!(opacity(&ui.app), 1.0, "a press starts staging the value");
    for fraction in [0.6, 0.5, 0.4] {
        ui.frame(vec![Event::PointerMoved(at(fraction))]);
        assert_eq!(ui.app.engine.last_step_id(), renamed);
    }
    ui.frame(vec![pointer(at(0.4), false)]);
    assert!((0.3..0.5).contains(&opacity(&ui.app)));
    assert_ne!(ui.app.engine.last_step_id(), renamed);

    ui.undo();
    assert_eq!(opacity(&ui.app), 1.0);
    assert_eq!(ui.app.engine.last_step_id(), renamed);
    row_label(&ui.frame(Vec::new()), "Copper");
    ui.undo();
    row_label(&ui.frame(Vec::new()), FIRST);
}

#[test]
fn layer_appearance_controls_apply_blend_and_fill_opacity() {
    use crate::bitmap_layer_appearance::{self, BlendMode};

    let mut ui = Workspace::new();
    let center = ui.app.page_rect().center();
    let id = ui.place(FIRST, center, FIRST_COLOR);
    let frame = ui.frame(Vec::new());
    let normal = crate::i18n::tr("docker.mockup_blend_normal");
    let normal_at = visible_labels(&frame, &normal)
        .next()
        .expect("the selected picture blend control");
    ui.click(normal_at);

    let frame = ui.frame(Vec::new());
    let multiply = crate::i18n::tr("docker.mockup_blend_multiply");
    let multiply_at = visible_labels(&frame, &multiply)
        .next()
        .expect("the blend menu option");
    ui.click(multiply_at);
    assert_eq!(
        bitmap_layer_appearance::appearance(ui.app.doc().find_shape(id).expect("picture")).blend,
        BlendMode::Multiply
    );

    let label = crate::i18n::tr("effect.fill_opacity");
    let rail = super::slider::rail_rect(&ui.ctx, &label).expect("fill opacity rail");
    let at = |fraction| egui::pos2(rail.left() + fraction * rail.width(), rail.center().y);
    ui.drag(at(0.75), at(0.4));
    let fill =
        bitmap_layer_appearance::appearance(ui.app.doc().find_shape(id).expect("picture")).fill;
    assert!((0.35..=0.45).contains(&fill), "fill opacity was {fill}");
}

#[test]
fn opacity_and_fill_preview_before_committing_one_step_each() {
    use crate::bitmap_layer_appearance::appearance;
    use crate::i18n::tr;

    let mut ui = Workspace::open(Some(Textures::default()));
    let center = ui.app.page_rect().center();
    ui.place(FIRST, center, FIRST_COLOR);
    let picture = ui.place(SECOND, center, SECOND_COLOR);
    let sample = Point::new(center.x + 4.0, center.y + 4.0);
    ui.assert_canvas_pixels(&[(sample, SECOND_COLOR.0)]);
    let before = ui.app.engine.last_step_id();
    for (key, is_fill) in [("pixel.opt.opacity", false), ("effect.fill_opacity", true)] {
        let rail = super::slider::rail_rect(&ui.ctx, &tr(key)).expect("percentage rail");
        let from = egui::pos2(rail.left() + rail.width() * 0.7, rail.center().y);
        let to = rail.center();
        ui.frame(vec![Event::PointerMoved(from)]);
        ui.frame(vec![pointer(from, true)]);
        ui.frame(vec![Event::PointerMoved(to)]);
        ui.assert_canvas_pixels(&[(sample, [28, 98, 115, 255])]);
        assert_eq!(ui.app.engine.last_step_id(), before);
        let document = appearance(ui.app.doc().find_shape(picture).expect("picture"));
        assert_eq!(document.opacity, 1.0);
        assert_eq!(document.fill, 1.0);

        ui.frame(vec![pointer(to, false)]);
        let committed = appearance(ui.app.doc().find_shape(picture).expect("picture"));
        assert_eq!(committed.opacity, if is_fill { 1.0 } else { 0.5 });
        assert_eq!(committed.fill, if is_fill { 0.5 } else { 1.0 });
        assert_ne!(ui.app.engine.last_step_id(), before);
        ui.undo();
        assert_eq!(ui.app.engine.last_step_id(), before);
        ui.assert_canvas_pixels(&[(sample, SECOND_COLOR.0)]);
    }
}

#[test]
fn layer_drawer_thumbnails_keep_transparent_colours_out_and_show_the_mask() {
    let mut ui = Workspace::new();
    let center = ui.app.page_rect().center();
    let side = (34.0 * ui.ctx.pixels_per_point()).round() as u32;
    let (w, h) = (side * 32, (side / 2).max(1) * 32);
    let base = crate::ops::PreparedImage::encode(RgbaImage::from_pixel(w, h, FIRST_COLOR))
        .expect("base picture");
    let layer = ui.app.active_layer().expect("picture layer");
    let picture = ui
        .app
        .place_prepared_image(base, None, None, center, layer)
        .expect("placed picture");
    assert!(ui.app.open_bitmap_pixel_target(picture));
    ui.app.choose_bitmap_tool(PixelTool::Brush);
    let edit = ui.app.pixel_edit.as_mut().expect("picture in use");
    assert!(edit.apply_all(true, |pi| {
        let pixels = RgbaImage::from_fn(w, h, |x, _| {
            if x % 32 < 16 {
                Rgba([200, 0, 20, 255])
            } else {
                Rgba([0, 240, 0, 0])
            }
        });
        pi.insert_layer("Stripes", pixels);
        pi.layers.get_mut(pi.active)?.mask = Some(image::GrayImage::from_fn(w, h, |_, y| {
            image::Luma([if y % 32 < 16 { 0 } else { 160 }])
        }));
        Some([0, 0, w, h])
    }));
    assert!(super::bitmap_layers::open_contents(
        &ui.ctx,
        &mut ui.app,
        picture
    ));
    let input = Workspace::input(Vec::new(), None);
    let mut out = ui.ctx.run_ui(input, |root| super::root(&mut ui.app, root));
    let view = ui
        .app
        .pixel_edit
        .as_ref()
        .expect("layer panel")
        .view
        .borrow();
    assert_eq!(view.thumbs.pics.len(), 2);
    let image = |handle: &egui::TextureHandle| {
        let delta = out
            .textures_delta
            .set
            .get(&handle.id())
            .expect("thumbnail upload");
        let egui::ImageData::Color(img) = &delta.first().expect("thumbnail texture").image;
        assert_eq!(img.size, [side as usize, (h / 32) as usize]);
        img.pixels[0].to_array()
    };
    assert_eq!(image(&view.thumbs.pics[0].0), FIRST_COLOR.0);
    let (colour, mask) = &view.thumbs.pics[1];
    assert_eq!(
        image(colour),
        egui::Color32::from_rgba_unmultiplied(200, 0, 20, 128).to_array()
    );
    assert_eq!(image(mask.as_ref().expect("layer mask")), [80, 80, 80, 255]);
    out.textures_delta.clear();
}

#[test]
fn the_layer_drawer_switches_between_layers_and_channel_previews() {
    use crate::i18n::tr;

    let mut ui = Workspace::open(Some(Textures::default()));
    let center = ui.app.page_rect().center();
    let first = ui.place(FIRST, center, FIRST_COLOR);
    ui.place(SECOND, Point::new(center.x + 40.0, center.y), SECOND_COLOR);
    let frame = ui.frame(Vec::new());
    ui.click(row_label(&frame, FIRST));
    assert_eq!(ui.app.selection, vec![first]);
    let revision = ui.app.engine.revision();
    let frame = ui.frame(Vec::new());
    assert!(visible_labels(&frame, &tr("convert_colors.rgb"))
        .next()
        .is_none());
    ui.click(row_label(&frame, &tr("bitmap.channels")));

    let frame = ui.frame(Vec::new());
    assert!(visible_labels(&frame, FIRST).next().is_none());
    for (key, channel) in [
        ("color.channel_red", BitmapChannel::Red),
        ("color.channel_green", BitmapChannel::Green),
        ("color.channel_blue", BitmapChannel::Blue),
        ("pixel.sel.alpha", BitmapChannel::Alpha),
        ("convert_colors.rgb", BitmapChannel::Rgb),
    ] {
        let frame = ui.frame(Vec::new());
        ui.click(row_label(&frame, &tr(key)));
        assert_eq!(ui.app.bitmap_channel(&ui.ctx), channel);
        assert_eq!(ui.app.selection, vec![first]);
        assert_eq!(ui.app.engine.revision(), revision);
    }

    let sample = Point::new(center.x + 4.0, center.y + 4.0);
    ui.assert_canvas_pixels(&[(sample, FIRST_COLOR.0)]);
    let frame = ui.frame(Vec::new());
    ui.click(row_label(&frame, &tr("color.channel_red")));
    ui.assert_canvas_pixels(&[(sample, [25, 25, 25, 255])]);

    let frame = ui.frame(Vec::new());
    let channel_tab = row_label(&frame, &tr("bitmap.channels"));
    let layers = tr("pixel.section.layers");
    let layers_tab = visible_labels(&frame, &layers)
        .find(|at| (at.y - channel_tab.y).abs() < 4.0)
        .expect("layers tab next to channels");
    ui.click(layers_tab);
    let frame = ui.frame(Vec::new());
    row_label(&frame, FIRST);
    row_label(&frame, SECOND);
    assert!(visible_labels(&frame, &tr("color.channel_red"))
        .next()
        .is_none());
    assert_eq!(ui.app.selection, vec![first]);
    assert_eq!(ui.app.engine.revision(), revision);
    ui.assert_canvas_pixels(&[(sample, FIRST_COLOR.0)]);

    ui.click_icon(&tr("bitmap.lock.all"));
    assert!(ui
        .app
        .doc()
        .find_shape(first)
        .is_some_and(|shape| shape.locked));
    ui.click_row_label(FIRST);
    assert!(ui.app.selection.is_empty());
    let properties_title = format!("{} \u{b7} {FIRST}", tr("pixel.layer.name"));
    row_label(&ui.frame(Vec::new()), &properties_title);

    ui.click_row_label(&tr("bitmap.channels"));
    row_label(&ui.frame(Vec::new()), &properties_title);
    let revision = ui.app.engine.revision();
    let blank = Point::new(center.x, center.y + 42.0);
    assert!(ui.app.pick_at(blank).is_none());
    let blank = ui.app.view.to_screen(blank);
    assert!(ui.app.canvas_rect.contains(blank));
    ui.click(blank);
    let frame = ui.frame(Vec::new());
    row_label(&frame, &tr("color.channel_red"));
    row_label(&frame, &tr("bitmap.properties.empty"));
    assert!(visible_labels(&frame, &properties_title).next().is_none());
    assert_eq!(ui.app.engine.revision(), revision);
}

#[test]
fn bitmap_alpha_channel_includes_the_uncommitted_brush_stroke() {
    use crate::i18n::tr;

    let mut ui = Workspace::open(Some(Textures::default()));
    let center = ui.app.page_rect().center();
    ui.place(FIRST, center, Rgba([25, 45, 170, 128]));
    ui.app.select(Vec::new());
    let frame = ui.frame(Vec::new());
    ui.click(row_label(&frame, &tr("bitmap.channels")));
    let frame = ui.frame(Vec::new());
    ui.click(row_label(&frame, &tr("pixel.sel.alpha")));
    ui.app.choose_bitmap_tool(PixelTool::Brush);
    ui.app.pixel_edit.as_mut().expect("brush").opts.opacity = 0.5;
    let revision = ui.app.engine.revision();
    let step = ui.app.engine.last_step_id();

    let at = |x, y| Point::new(center.x + x, center.y + y);
    let from = ui.app.view.to_screen(at(-25.0, -4.0));
    let to = ui.app.view.to_screen(at(8.0, -4.0));
    ui.drag(from, to);
    let draft = ui.app.pixel_edit.as_ref().expect("draft after release");
    assert!(!draft.edits_document_picture());
    assert!(draft.stroke.is_none());
    assert!(ui.app.doc().find_shape(draft.shape).is_none());
    let draft_alpha_at = |point| {
        let (x, y) = draft.to_px(point);
        draft.pi.img.get_pixel(x.floor() as u32, y.floor() as u32)[3]
    };
    let outside = at(-20.0, -4.0);
    let overlap = at(-3.0, -4.0);
    let outside_alpha = draft_alpha_at(outside);
    let overlap_alpha = draft_alpha_at(overlap);
    assert!((1..255).contains(&outside_alpha));
    assert!((1..255).contains(&overlap_alpha));
    let blended_alpha = ((u16::from(overlap_alpha) * 127 + 127) / 255 + 128) as u8;
    let gray = |a| [a, a, a, 255];
    let samples = [
        (outside, gray(outside_alpha)),
        (overlap, gray(blended_alpha)),
        (at(8.0, 8.0), gray(128)),
        (at(32.0, 8.0), gray(0)),
    ];
    ui.assert_canvas_pixels(&samples);
    let ctx = ui.ctx.clone();
    let preview = |app: &App| {
        let stack = app
            .bitmap_render_stack(BitmapChannel::Alpha)
            .expect("draft stack");
        let edit = app.pixel_edit.as_ref().expect("live draft");
        let image = stack
            .preview_document(&ctx, app.engine.shared_document(), edit)
            .expect("draft preview");
        (image, stack.has_full_preview(edit))
    };
    // The viewport may change independently of the edit. Establish a complete
    // render first so promotion from sampled pixels cannot mask a cache miss.
    let deadline = web_time::Instant::now() + std::time::Duration::from_secs(10);
    let before = loop {
        let (image, complete) = preview(&ui.app);
        if complete {
            break image;
        }
        assert!(
            web_time::Instant::now() < deadline,
            "draft preview did not finish"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    ui.app.view.origin += egui::vec2(32.0, 10.0);
    ui.assert_canvas_pixels(&samples);
    let (after, complete) = preview(&ui.app);
    assert!(complete);
    assert!(std::sync::Arc::ptr_eq(&before.document, &after.document));
    assert_eq!(before.revision, after.revision);
    assert_eq!(ui.app.engine.revision(), revision);
    assert_eq!(ui.app.engine.last_step_id(), step);
}

#[test]
fn choosing_multiply_in_the_drawer_updates_only_the_picked_picture_and_undoes() {
    use crate::bitmap_layer_appearance::{appearance, BlendMode};
    use crate::i18n::tr;

    let mut ui = Workspace::open(Some(Textures::default()));
    ui.app.rasterize_complex_effects = false;
    let center = ui.app.page_rect().center();
    let lower = ui.place(FIRST, Point::new(center.x - 12.0, center.y), FIRST_COLOR);
    let upper = ui.place(SECOND, center, SECOND_COLOR);
    let frame = ui.frame(Vec::new());
    ui.click(row_label(&frame, FIRST));
    assert_eq!(ui.app.selection, vec![lower]);
    let frame = ui.frame(Vec::new());
    ui.click(row_label(&frame, SECOND));
    assert_eq!(ui.app.selection, vec![upper]);

    let overlap = Point::new(center.x - 4.0, center.y + 4.0);
    let lower_only = Point::new(center.x - 18.0, center.y + 4.0);
    let upper_only = Point::new(center.x + 7.0, center.y + 4.0);
    let normal = [
        (overlap, SECOND_COLOR.0),
        (lower_only, FIRST_COLOR.0),
        (upper_only, SECOND_COLOR.0),
    ];
    let multiplied = [
        (overlap, [3, 26, 40, 255]),
        (lower_only, FIRST_COLOR.0),
        (upper_only, SECOND_COLOR.0),
    ];
    ui.assert_canvas_pixels(&normal);
    let step = ui.app.engine.last_step_id();
    let frame = ui.frame(Vec::new());
    ui.click(row_label(&frame, &tr("docker.mockup_blend_normal")));
    let frame = ui.frame(Vec::new());
    let row = row_label(&frame, &tr("docker.mockup_blend_multiply"));
    ui.frame(vec![Event::PointerMoved(row)]);
    ui.assert_canvas_pixels(&multiplied);
    assert_eq!(ui.app.engine.last_step_id(), step);
    assert_eq!(
        appearance(ui.app.doc().find_shape(upper).expect("picture")).blend,
        BlendMode::Normal
    );
    ui.key(Key::Escape, Modifiers::NONE);
    ui.assert_canvas_pixels(&normal);
    assert_eq!(ui.app.engine.last_step_id(), step);

    ui.click_row_label(&tr("docker.mockup_blend_normal"));
    ui.click_row_label(&tr("docker.mockup_blend_multiply"));

    let mode = |app: &App, id| appearance(app.doc().find_shape(id).expect("picture")).blend;
    assert_eq!(mode(&ui.app, upper), BlendMode::Multiply);
    assert_eq!(mode(&ui.app, lower), BlendMode::Normal);
    assert_ne!(ui.app.engine.last_step_id(), step);
    ui.assert_canvas_pixels(&multiplied);

    ui.undo();
    assert_eq!(ui.app.engine.last_step_id(), step);
    assert_eq!(mode(&ui.app, upper), BlendMode::Normal);
    ui.assert_canvas_pixels(&normal);
}

#[test]
fn pixel_layer_blend_control_refreshes_the_live_page_composite() {
    use crate::bitmap_layer_appearance::{self, BlendMode};
    use crate::i18n::tr;
    use egui::accesskit::Role;

    let mut ui = Workspace::new();
    let id = ui.place(FIRST, ui.app.page_rect().center(), FIRST_COLOR);
    assert!(bitmap_layer_appearance::set_blend(
        &mut ui.app,
        id,
        BlendMode::Screen,
    ));
    assert!(ui.app.open_bitmap_pixel_target(id));
    let pe = ui.app.pixel_edit.as_mut().expect("active picture");
    assert!(pe.apply_all(true, |pi| {
        let (width, height) = pi.img.dimensions();
        let upper = RgbaImage::from_pixel(width, height, SECOND_COLOR);
        pi.insert_layer(SECOND, upper);
        Some([0, 0, width, height])
    }));

    let stack = ui
        .app
        .bitmap_render_stack(BitmapChannel::Rgb)
        .expect("live picture");
    assert!(stack.needs_full_composite);
    let ctx = ui.ctx.clone();
    let preview = |app: &App| {
        let edit = app.pixel_edit.as_ref().expect("active picture");
        let image = stack
            .preview_document(&ctx, app.engine.shared_document(), edit)
            .expect("live document");
        let point = edit.to_page(32.5, 32.5);
        let pixels = tracedraw_render::render_page_on_one_thread(
            &image.document,
            app.page,
            &tracedraw_render::RenderOptions {
                view: tracedraw_render::ViewTransform {
                    zoom: 1.0,
                    origin_x: 0.5 - point.x,
                    origin_y: 0.5 + point.y,
                    stretch_y: 1.0,
                },
                bitmap_override: image.pixels,
                ..Default::default()
            },
        )
        .expect("live picture pixels");
        let color = pixels.pixel(0, 0).expect("rendered pixel");
        (
            image.revision,
            Rgba([color.red(), color.green(), color.blue(), color.alpha()]),
        )
    };
    let (before, normal_pixel) = preview(&ui.app);
    assert_eq!(normal_pixel, SECOND_COLOR);

    assert!(super::bitmap_layers::open_contents(
        &ui.ctx,
        &mut ui.app,
        id
    ));
    ui.click_widget(Role::Button, SECOND);
    assert!(super::bitmap_layer_properties::component_selected(
        &ui.ctx, &ui.app,
    ));
    let blend_label = tr("bitmap.layer.blend");
    assert!(
        visible_labels(&ui.frame(Vec::new()), &tr("bitmap.blend.screen"))
            .next()
            .is_none()
    );
    let component_blend = ui.widget_matching("component blend mode", |node| {
        node.role() == Role::ComboBox
            && node.label() == Some(blend_label.as_str())
            && !node.is_disabled()
    });
    ui.click(component_blend);
    ui.click_row_label(&tr("docker.mockup_blend_multiply"));
    let edit = ui.app.pixel_edit.as_ref().expect("active picture");
    assert_eq!(edit.pi.layers[edit.pi.active].merge, BlendMode::Multiply);
    assert_eq!(edit.pi.layers[0].merge, BlendMode::Normal);
    assert_eq!(
        bitmap_layer_appearance::appearance(ui.app.doc().find_shape(id).expect("picture")).blend,
        BlendMode::Screen,
    );
    let (after, multiplied) = preview(&ui.app);
    assert_ne!(after, before);
    assert_eq!(multiplied, Rgba([3, 26, 40, 255]));

    let opacity_label = tr("pixel.opt.opacity");
    let opacity = ui.widget_matching("component opacity", |node| {
        node.role() == Role::Slider
            && node.label() == Some(opacity_label.as_str())
            && !node.is_disabled()
    });
    ui.click(opacity);
    let edit = ui.app.pixel_edit.as_ref().expect("active picture");
    assert_eq!(edit.pi.layers[1].opacity, 0.5);
    assert_eq!(edit.pi.layers[0].opacity, 1.0);
    assert_eq!(
        bitmap_layer_appearance::appearance(ui.app.doc().find_shape(id).unwrap()).opacity,
        1.0,
    );
    let (_, partial_opacity) = preview(&ui.app);
    assert_ne!(partial_opacity, multiplied);
    ui.undo();
    assert_eq!(preview(&ui.app).1, multiplied);
    ui.undo();
    assert_eq!(preview(&ui.app).1, normal_pixel);
}

#[test]
fn full_lock_button_commits_the_picture_and_lets_it_be_unlocked_and_painted_again() {
    use crate::i18n::tr;

    let mut ui = Workspace::new();
    let at = ui.app.page_rect().center();
    let id = ui.place(FIRST, at, FIRST_COLOR);
    ui.app.select(vec![id]);
    ui.app.choose_bitmap_tool(PixelTool::Brush);
    ui.frame(Vec::new());
    let first_ink = ui.app.view.to_screen(at);
    ui.click(first_ink);
    assert_eq!(*picture_pixels(&ui.app, id).get_pixel(32, 32), FIRST_COLOR);

    let label = tr("bitmap.lock.all");
    let icon = ui.icon(&label);
    ui.click(icon);
    assert!(ui.app.doc().find_shape(id).expect("locked picture").locked);
    assert!(ui.app.selection.is_empty());
    assert!(ui.app.bitmap_object_mode());
    assert_eq!(*picture_pixels(&ui.app, id).get_pixel(32, 32), INK);

    let icon = ui.icon(&label);
    ui.click(icon);
    assert!(
        !ui.app
            .doc()
            .find_shape(id)
            .expect("unlocked picture")
            .locked
    );
    ui.app.select(vec![id]);
    ui.app.choose_bitmap_tool(PixelTool::Brush);
    ui.frame(Vec::new());
    let edit = ui
        .app
        .pixel_edit
        .as_ref()
        .expect("unlocked picture is editable");
    assert_eq!(edit.shape, id);
    let next_ink = ui.app.view.to_screen(edit.to_page(46.5, 32.5));
    ui.click(next_ink);
    let edit = ui
        .app
        .pixel_edit
        .as_ref()
        .expect("active brush on unlocked picture");
    assert_eq!(edit.pi.seen_at(46, 32), Some(INK));
}

/// Measures how often the bitmap reaches the current pointer angle on the
/// same egui frame, along with the time the UI thread spends making it.
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "measures 4096 by 2048 bitmap rotation frames"]
fn frame_times_of_bitmap_rotation() {
    use std::time::{Duration, Instant};
    use tracedraw_core::Vec2;

    let image = RgbaImage::from_fn(4096, 2048, |x, y| {
        if (3136..3392).contains(&x) && (896..1152).contains(&y) {
            INK
        } else {
            FIRST_COLOR
        }
    });
    use crate::ops::PreparedImage;

    let prepared = PreparedImage::encode_for_bitmap(image).expect("rotation test picture");
    for (label, textured) in [("Page rendering", false), ("Cached textures", true)] {
        let prepared = prepared.clone();
        let mut ui = Workspace::open(Some(Textures::default()));
        let center = ui.app.page_rect().center();
        let layer = ui.app.active_layer().expect("active layer");
        assert!(ui
            .app
            .place_prepared_image(prepared, None, Some((512.0, 512.0)), center, layer)
            .is_some());
        ui.app.settings.live_transform_preview = true;
        ui.app.raster.borrow_mut().hold_renders(Default::default());
        let bounds = ui.app.selection_bounds().expect("picture bounds");
        let probe = center + Vec2::new(bounds.width() * (3264.0 / 4096.0 - 0.5), 0.0);
        ui.assert_canvas_pixels(&[(probe, INK.0)]);
        if !textured {
            ui.app.use_page_render_for_selected_picture();
        }
        ui.key(Key::T, Modifiers::COMMAND);
        assert!(ui.app.bitmap_free_transform_active());
        let frame = ui.app.bitmap_object_handle_rect(bounds);
        let from = frame.right_top() + egui::vec2(10.0, -10.0);
        ui.press_at(from);
        let offset = from - frame.center();
        let mut correct = 0;
        let mut times = Vec::new();
        for i in 0..90 {
            let theta = 0.3 + (i as f32 * 0.38).sin() + 0.5;
            let (sin, cos) = theta.sin_cos();
            let pos = frame.center()
                + egui::vec2(
                    offset.x * cos - offset.y * sin,
                    offset.x * sin + offset.y * cos,
                );
            let input = Workspace::input(vec![Event::PointerMoved(pos)], None);
            let started = Instant::now();
            let output = ui.ctx.run_ui(input, |root| super::root(&mut ui.app, root));
            times.push(started.elapsed());
            let shapes = ui.capture_frame(output).shapes;
            let affine = ui
                .app
                .bitmap_object_transform_preview()
                .expect("rotating picture");
            correct += usize::from(
                ui.pixel_mismatch(shapes, &[(affine * probe, INK.0)])
                    .is_none(),
            );
            std::thread::sleep(Duration::from_micros(16_667).saturating_sub(started.elapsed()));
        }
        times.sort_unstable();
        let ms = |at: usize| times[at].as_secs_f64() * 1_000.0;
        eprintln!(
            "{label}: {correct}/{} current frames, CPU p50 {:.2} ms, p95 {:.2} ms, max {:.2} ms",
            times.len(),
            ms(45),
            ms(85),
            ms(89),
        );
    }
}

/// Measures first feedback and sustained dragging without including test rasterisation.
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "measures the first and sustained drag frames of a 4096 by 2048 picture"]
fn frame_times_of_bitmap_move() {
    use crate::ops::PreparedImage;
    use std::time::{Duration, Instant};
    use tracedraw_core::Vec2;

    let image = RgbaImage::from_fn(4096, 2048, |x, y| {
        if (2016..2080).contains(&x) && (992..1056).contains(&y) {
            INK
        } else {
            FIRST_COLOR
        }
    });
    let prepared = PreparedImage::encode_for_bitmap(image).expect("move test picture");
    let mut ui = Workspace::open(Some(Textures::default()));
    ui.app.snap.off = true;
    let center = ui.app.page_rect().center();
    let layer = ui.app.active_layer().expect("active bitmap layer");
    assert!(ui
        .app
        .place_prepared_image(prepared, None, Some((512.0, 512.0)), center, layer)
        .is_some());
    let from = ui.app.view.to_screen(center + Vec2::new(0.0, -12.0));
    ui.app.select(Vec::new());
    ui.assert_canvas_pixels(&[(center, INK.0)]);
    ui.press_at(from);

    let mut correct = 0;
    let mut first = Duration::ZERO;
    let mut times = Vec::new();
    for i in 0..90 {
        let mouse = from + egui::vec2(2.0 + (i % 30) as f32 * 2.0, 0.0);
        let input = Workspace::input(vec![Event::PointerMoved(mouse)], None);
        let started = Instant::now();
        let output = ui.ctx.run_ui(input, |root| super::root(&mut ui.app, root));
        let elapsed = started.elapsed();
        if i == 0 {
            first = elapsed;
        } else {
            times.push(elapsed);
        }
        let shapes = ui.capture_frame(output).shapes;
        let delta = ui.app.view.to_page(mouse) - ui.app.view.to_page(from);
        let has_current_position = matches!(ui.app.drag, crate::app::Drag::Move { total, .. }
            if (total - delta).hypot() < 1e-6);
        correct += usize::from(
            has_current_position
                && ui
                    .pixel_mismatch(shapes, &[(center + delta, INK.0)])
                    .is_none(),
        );
        std::thread::sleep(Duration::from_micros(16_667).saturating_sub(started.elapsed()));
    }
    times.sort_unstable();
    let ms = |time: Duration| time.as_secs_f64() * 1_000.0;
    eprintln!(
        "Bitmap move: {correct}/90 current frames, first {:.2} ms, sustained CPU p50 {:.2} ms and p95 {:.2} ms",
        ms(first),
        ms(times[44]),
        ms(times[84]),
    );
    assert_eq!(correct, 90);
}

#[test]
fn bitmap_move_refreshes_the_press_target_after_a_same_page_edit() {
    use tracedraw_core::Affine;

    for release_with_motion in [false, true] {
        let mut ui = Workspace::new();
        ui.app.snap.off = true;
        let center = ui.app.page_rect().center();
        assert!(ui
            .app
            .insert_bitmap_picture(RgbaImage::from_pixel(96, 96, INK), Some(center)));
        let lower = ui.app.selection[0];
        assert!(ui
            .app
            .insert_bitmap_picture(RgbaImage::from_pixel(64, 64, FIRST_COLOR), Some(center),));
        let upper = ui.app.selection[0];
        ui.app.select(Vec::new());
        let from = ui.app.view.to_screen(center);
        ui.press_at(from);
        let pressed_revision = ui.app.engine.revision();
        ui.app.run(Command::SetVisible {
            shapes: vec![upper],
            visible: false,
        });
        assert_ne!(ui.app.engine.revision(), pressed_revision);
        let before_move = ui.app.engine.last_step_id();
        let initial = ui
            .app
            .doc()
            .find_shape(lower)
            .expect("lower picture")
            .transform;
        let to = from + egui::vec2(3.0, 2.0);
        let delta = ui.app.view.to_page(to) - ui.app.view.to_page(from);
        if release_with_motion {
            ui.frame(vec![
                Event::PointerMoved(from.lerp(to, 0.5)),
                pointer(to, false),
            ]);
        } else {
            ui.frame(vec![Event::PointerMoved(to)]);
            assert!(matches!(ui.app.drag, crate::app::Drag::Move { total, .. }
                if (total - delta).hypot() < 1e-6));
            ui.frame(vec![pointer(to, false)]);
        }
        assert_eq!(ui.app.selection, vec![lower]);
        assert_eq!(
            ui.app
                .doc()
                .find_shape(lower)
                .expect("moved picture")
                .transform,
            Affine::translate(delta) * initial,
        );
        let moved = ui.app.engine.last_step_id().expect("committed move");
        assert_eq!(ui.app.engine.step_below(moved), before_move);
    }
}
