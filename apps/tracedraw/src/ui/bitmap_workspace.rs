//! Standalone bitmap workspace panels, tool properties, and effect previews.

use crate::app::{App, DockerPlace, DockerTab, EditorKind, Units};
use crate::bitmap_layer_locks::Lock;
use crate::bitmap_shape::BitmapShape;
use crate::i18n::tr;
use crate::pixel_edit::PixelTool;
use crate::pixel_edit_app::{MaskTarget, PixelEdit};
use crate::settings::{DockerSetup, StackSetup};
use crate::theme::Tokens;
use egui::{Color32, Rect, RichText, Sense, Ui, Vec2, WidgetInfo, WidgetType};
use tracedraw_core::geometry::Size;

use super::bitmap_layer_adjustment as adjustment;
use super::btn_icons::{Ib, IconUi};
use super::pixel_bar;
use super::propbar::{self, Pic};
use super::tips::RichTip;

const DEFAULT_PROPERTIES_SPLIT: f32 = 0.34;

/// The dockers available in a standalone bitmap document, in menu order.
pub(super) fn docker_tabs() -> impl Iterator<Item = DockerTab> {
    [DockerTab::Properties, DockerTab::PixelLayers]
        .into_iter()
        .chain(
            DockerTab::PIXEL
                .into_iter()
                .filter(|tab| *tab != DockerTab::PixelLayers),
        )
}

/// Properties above the bitmap tools, with Layers in front below it.
pub(super) fn default_dockers() -> DockerSetup {
    let key = |tab: DockerTab| tab.key().to_owned();
    DockerSetup {
        open: docker_tabs().map(key).collect(),
        front: key(DockerTab::Properties),
        stacks: vec![StackSetup {
            column: "right".to_owned(),
            tab: key(DockerTab::PixelLayers),
            split: DEFAULT_PROPERTIES_SPLIT,
            group: docker_tabs().skip(1).map(key).collect(),
        }],
        ..Default::default()
    }
}

/// Show the standalone bitmap editor's own panels.
pub(crate) fn enter(app: &mut App) {
    let main = (app.docker_setup(), app.show_dockers);
    let (mut setup, shown) = app
        .settings
        .bitmap_dockers
        .clone()
        .unwrap_or_else(|| (default_dockers(), true));
    if !app.settings.bitmap_properties_added {
        migrate_dockers(&mut setup);
        app.settings.bitmap_properties_added = true;
        app.settings.bitmap_dockers = Some((setup.clone(), shown));
    }
    app.set_docker_setup(&setup);
    app.show_dockers = shown && !app.open_dockers.is_empty();
    if let Some(pe) = app.pixel_edit.as_mut() {
        pe.main_dockers = Some(main);
    }
}

/// Add Properties to an older layout, stacking it over the usual Layers panel.
fn migrate_dockers(setup: &mut DockerSetup) {
    let properties = DockerTab::Properties.key();
    let layers = DockerTab::PixelLayers.key();
    if setup.open.is_empty()
        || [&setup.open, &setup.left, &setup.inner, &setup.left_inner]
            .into_iter()
            .flatten()
            .any(|key| key == properties)
        || setup.floating.iter().any(|window| window.tab == properties)
    {
        return;
    }
    if setup.front == layers
        && setup.open.iter().any(|key| key == layers)
        && !setup.locked.iter().any(|key| key == layers)
        && !setup.stacks.iter().any(|stack| stack.column == "right")
    {
        setup.stacks.push(StackSetup {
            column: "right".to_owned(),
            tab: layers.to_owned(),
            split: DEFAULT_PROPERTIES_SPLIT,
            group: setup.open.clone(),
        });
        setup.open.insert(0, properties.to_owned());
        setup.front = properties.to_owned();
    } else {
        setup.open.push(properties.to_owned());
    }
}

/// Open a bitmap docker from the menu. Rejoin Layers and Properties when
/// reopening one next to the other in their usual right column.
pub(super) fn open_docker(app: &mut App, tab: DockerTab) {
    let place = DockerPlace::Right;
    let properties = DockerTab::Properties;
    let layers = DockerTab::PixelLayers;
    let restore_stack = !app.docker_open(tab)
        && matches!(
            (tab, app.docker_tab),
            (DockerTab::Properties, DockerTab::PixelLayers)
                | (DockerTab::PixelLayers, DockerTab::Properties)
        )
        && app.docker_place(app.docker_tab) == Some(place)
        && !app.docker_locked(layers);
    app.open_docker(tab);
    if restore_stack && app.docker_place(tab) == Some(place) {
        app.set_docker_column(place, true, Some(properties));
        app.stack_docker_at(layers, place, 0);
    }
}

/// Keep a standalone arrangement even while its session is open.
pub(crate) fn store_dockers(app: &mut App) {
    if app.editor == EditorKind::Bitmap && app.pixel_edit.is_some() {
        app.settings.bitmap_dockers = Some((app.docker_setup(), app.show_dockers));
    }
}

/// Store the bitmap panels when leaving their session and restore the drawing's panels.
pub(crate) fn leave(app: &mut App, pe: &PixelEdit) {
    if let Some((main, shown)) = &pe.main_dockers {
        app.settings.bitmap_dockers = Some((app.docker_setup(), app.show_dockers));
        app.set_docker_setup(main);
        app.show_dockers = *shown;
    }
}

/// Maintain a bitmap session when an edited image is removed.
pub(super) fn maintain_session(app: &mut App, ctx: &egui::Context) {
    super::bitmap_layer_footer_effects::show_dialog(app, ctx);
    super::bitmap_layer_adjustment::show_dialog(app, ctx);
    let Some(edit) = app.pixel_edit.as_ref() else {
        return;
    };
    if edit.edits_document_picture() && app.doc().find_shape(edit.shape).is_none() {
        app.cancel_pixel_edit();
        app.ensure_bitmap_editor();
    } else if let Some(edit) = app.pixel_edit.as_mut() {
        if edit.tool != PixelTool::Light {
            edit.lights.bake();
        }
    }
}

/// Show the current bitmap tool's settings in the property bar.
pub(super) fn property_bar(app: &mut App, ui: &mut Ui) {
    let show_page_controls = app.bitmap_object_mode()
        && app
            .pixel_edit
            .as_ref()
            .is_some_and(|pe| pe.tool == PixelTool::Move);
    let content = |ui: &mut Ui| {
        let Some(pe) = app.pixel_edit.as_mut() else {
            return;
        };
        let side = Tokens::prop_button();
        let (r, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
        let icon = Rect::from_center_size(r.center(), Vec2::splat(Tokens::prop_icon()));
        let key = if pe.tool == PixelTool::Shape {
            super::bitmap_tools::draw_shape_icon(ui.painter(), icon, pe.bitmap_shape.kind);
            pe.bitmap_shape.kind.key()
        } else {
            crate::ui::pixel_icons::draw(ui.painter(), icon, pe.tool, Tokens::icon());
            pe.tool.key()
        };
        ui.label(egui::RichText::new(tr(key)).strong());
        ui.separator();
        if pe.tool == PixelTool::Text {
            let locked = pe.bitmap_components_locked() && pe.active_text().is_some();
            lockable_section(ui, locked, |ui| text_options(ui, pe));
        } else if pe.tool == PixelTool::Shape {
            shape_options(ui, pe);
        } else if pe.tool == PixelTool::Move {
            if show_page_controls {
                page_controls(app, ui);
                propbar::sep(ui);
            }
            ui.checkbox(
                &mut app.bitmap_show_transform_controls,
                tr("bitmap.move.transform_controls"),
            );
            if let Some(pe) = app.pixel_edit.as_mut().filter(|pe| pe.edits_pixels()) {
                let before = pe.placement;
                pixel_bar::tool_options(ui, pe);
                pe.record_bitmap_transform_options(before, ui.ctx().dragged_id().is_some());
            }
        } else {
            let color = pe.opts.color;
            pixel_bar::tool_options(ui, pe);
            if pe.opts.color != color {
                pe.set_bitmap_foreground(pe.opts.color);
            }
        }
    };
    if show_page_controls {
        super::toolbar::bar_row(ui, content);
    } else {
        ui.horizontal(content);
    }
}

/// Artboard controls for the active bitmap page in the Move tool.
fn page_controls(app: &mut App, ui: &mut Ui) {
    let size = app.page_size();
    let can_resize = !app.bitmap_free_transform_active();
    let mut new_size = None;
    ui.scope(|ui| {
        if !can_resize {
            ui.disable();
        }
        let current = super::dialogs::paper_name(size, &app.settings.page_sizes)
            .unwrap_or_else(|| tr("toolbar.custom"));
        let response = super::keynav::ComboBox::from_id_salt("bitmap_page_size")
            .selected_text(&current)
            .width(144.0)
            .height(400.0)
            .show_ui(ui, |ui| {
                if let Some((_, preset)) =
                    super::dialogs::paper_preset_menu(ui, &current, &app.settings.page_sizes)
                {
                    let short = preset.width.min(preset.height);
                    let long = preset.width.max(preset.height);
                    new_size = Some(if size.width > size.height {
                        Size::new(long, short)
                    } else {
                        Size::new(short, long)
                    });
                    ui.close();
                }
            })
            .response;
        let label = tr("toolbar.page_size");
        response
            .widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, response.enabled(), &label));
        response.rich_tip(super::tips::keyed("toolbar.page_size"));
        propbar::stacked(ui, |ui| {
            propbar::tip_row(ui, Pic::PageWidth, "toolbar.page_width", |ui| {
                if let Some(width) = propbar::paper_distance(ui, app, size.width, 92.0, Some(1.0)) {
                    new_size = Some(Size::new(width, size.height));
                }
            });
            propbar::tip_row(ui, Pic::PageHeight, "toolbar.page_height", |ui| {
                if let Some(height) = propbar::paper_distance(ui, app, size.height, 92.0, Some(1.0))
                {
                    new_size = Some(Size::new(size.width, height));
                }
            });
        });
        propbar::sep(ui);
        let portrait = size.height >= size.width;
        for (icon, key, active) in [
            (Pic::Portrait, "dialog.portrait", portrait),
            (Pic::Landscape, "dialog.landscape", !portrait),
        ] {
            let label = tr(key);
            let response = propbar::pic_button(ui, icon, &label, can_resize, active);
            response.widget_info(|| {
                WidgetInfo::selected(WidgetType::Button, response.enabled(), active, &label)
            });
            if response.clicked() && !active {
                new_size = Some(Size::new(size.height, size.width));
            }
        }
    });
    if let Some(size) = new_size.filter(|size| {
        size.width.is_finite() && size.height.is_finite() && size.width > 0.0 && size.height > 0.0
    }) {
        app.keeping_page_centre(|app| {
            app.resize_pages_about_centre(&[app.page], size, "Page Size");
        });
    }
    propbar::sep(ui);
    ui.label(tr("toolbar.units_label"));
    let mut units = app.units;
    let response = super::keynav::ComboBox::from_id_salt("bitmap_page_units")
        .selected_text(units.label())
        .width(96.0)
        .height(400.0)
        .show_ui(ui, |ui| {
            for unit in Units::ALL {
                ui.selectable_value(&mut units, unit, unit.label());
            }
        })
        .response;
    let label = tr("toolbar.units");
    response.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, response.enabled(), &label));
    response.rich_tip(super::tips::keyed("toolbar.units"));
    app.units = units;
}

/// The current shape's appearance. The toolbox chooses the shape itself.
fn shape_options(ui: &mut Ui, pe: &mut PixelEdit) {
    use crate::common_shapes::CommonShape as Preset;
    let shape = &mut pe.bitmap_shape;
    if shape.kind == BitmapShape::Custom {
        egui::ComboBox::from_id_salt("bitmap_shape_preset")
            .selected_text(shape.preset.name())
            .show_ui(ui, |ui| {
                for preset in [
                    Preset::Heart,
                    Preset::Diamond,
                    Preset::Cross,
                    Preset::RightArrow,
                    Preset::Ring,
                    Preset::CloudCallout,
                ] {
                    ui.selectable_value(&mut shape.preset, preset, preset.name());
                }
            });
    }
    let o = &mut pe.opts;
    let line = shape.kind == BitmapShape::Line;
    let mut foreground = o.color;
    let label = tr("pixel.opt.color");
    ui.label(label);
    let color_changed = shape_color(ui, &mut foreground);
    let mut opacity = (100.0 * o.opacity).round();
    if ui
        .add(
            egui::Slider::new(&mut opacity, 0.0..=100.0)
                .suffix(" %")
                .text(tr("pixel.opt.opacity")),
        )
        .changed()
    {
        o.opacity = opacity / 100.0;
    }
    if matches!(shape.kind, BitmapShape::Polygon | BitmapShape::Star) {
        ui.add(egui::Slider::new(&mut o.sides, 3..=24).text(tr("pixel.opt.sides")));
    }
    if !line {
        ui.checkbox(&mut o.shape_fill, tr("pixel.opt.fill"));
        ui.checkbox(&mut o.shape_outline, tr("pixel.opt.outline"));
    }
    if line || o.shape_outline {
        ui.add(
            egui::Slider::new(&mut o.line_width, 0.5..=200.0)
                .logarithmic(true)
                .suffix(" px")
                .text(tr("pixel.opt.width")),
        );
    }
    if !line && o.shape_outline {
        ui.label(tr("pixel.opt.outline_color"));
        shape_color(ui, &mut o.outline_color);
    }
    if color_changed {
        pe.set_bitmap_foreground(foreground);
    }
}

fn shape_color(ui: &mut Ui, rgba: &mut [u8; 4]) -> bool {
    let [r, g, b, a] = *rgba;
    let mut color = Color32::from_rgba_unmultiplied(r, g, b, a);
    let changed = egui::color_picker::color_edit_button_srgba(
        ui,
        &mut color,
        egui::color_picker::Alpha::OnlyBlend,
    )
    .changed();
    if changed {
        *rgba = color.to_srgba_unmultiplied();
    }
    changed
}

/// The Text tool's settings: those of the text layer in use when it is
/// one (changed at once), else those a new text layer starts with
/// (#4370).
fn text_options(ui: &mut egui::Ui, pe: &mut PixelEdit) {
    use crate::pixel_text::Align;
    use crate::ui::pixel_canvas::{align_picture, drawn_button, letter_picture};
    let mut t = pe
        .active_text()
        .cloned()
        .unwrap_or_else(|| pe.text_opts.clone());
    let before = t.clone();
    egui::ComboBox::from_id_salt("bitmap_text_font")
        .width(170.0)
        .selected_text(t.font.clone())
        .show_ui(ui, |ui| {
            for f in tracedraw_text::fonts().available_families() {
                let on = f == t.font;
                if ui.selectable_label(on, &f).clicked() {
                    t.font = f;
                }
            }
        })
        .response
        .rich_tip(tr("pixel.text.font"));
    ui.add(
        egui::DragValue::new(&mut t.size)
            .range(1.0..=2000.0)
            .speed(0.5)
            .max_decimals(1)
            .suffix(" px"),
    )
    .rich_tip(tr("pixel.text.size"));
    for (which, key) in [
        ('B', "pixel.text.bold"),
        ('I', "pixel.text.italic"),
        ('U', "pixel.text.underline"),
        ('S', "pixel.text.strike"),
    ] {
        let on = match which {
            'B' => t.bold,
            'I' => t.italic,
            'U' => t.underline,
            _ => t.strike,
        };
        if drawn_button(ui, on, &tr(key), |p, r, ink| {
            letter_picture(p, r, ink, which)
        })
        .clicked()
        {
            match which {
                'B' => t.bold = !t.bold,
                'I' => t.italic = !t.italic,
                'U' => t.underline = !t.underline,
                _ => t.strike = !t.strike,
            }
        }
    }
    ui.separator();
    for a in Align::ALL {
        if drawn_button(ui, t.align == a, &tr(a.key()), |p, r, ink| {
            align_picture(p, r, ink, a)
        })
        .clicked()
        {
            t.align = a;
        }
    }
    ui.separator();
    let mut c = Color32::from_rgba_unmultiplied(t.color[0], t.color[1], t.color[2], t.color[3]);
    ui.label(tr("pixel.opt.color"));
    if egui::color_picker::color_edit_button_srgba(ui, &mut c, egui::color_picker::Alpha::OnlyBlend)
        .changed()
    {
        t.color = c.to_srgba_unmultiplied();
    }
    ui.label(tr("pixel.text.leading"));
    ui.add(
        egui::DragValue::new(&mut t.leading)
            .range(10.0..=1000.0)
            .speed(1.0)
            .suffix(" %"),
    )
    .rich_tip(tr("pixel.text.leading_tip"));
    ui.label(tr("pixel.text.tracking"));
    ui.add(
        egui::DragValue::new(&mut t.tracking)
            .range(-50.0..=500.0)
            .speed(0.5)
            .suffix(" %"),
    )
    .rich_tip(tr("pixel.text.tracking_tip"));
    let is_text = pe.active_text().is_some();
    if is_text {
        ui.separator();
        if ui
            .ibutton("pixel.text.to_pixels")
            .rich_tip(tr("pixel.text.to_pixels_tip"))
            .clicked()
        {
            pe.end_text();
            pe.remember();
            let i = pe.pi.active;
            if let Some(l) = pe.pi.layers.get_mut(i) {
                l.text = None;
            }
            return;
        }
    }
    if t != before {
        // The look (not the text or its place) is what a new text layer
        // starts with next.
        pe.text_opts = crate::pixel_text::PixelText {
            text: String::new(),
            at: (0.0, 0.0),
            ..t.clone()
        };
        if is_text {
            pe.change_text(|x| {
                let (text, at) = (std::mem::take(&mut x.text), x.at);
                *x = crate::pixel_text::PixelText { text, at, ..t };
            });
        }
    }
    ui.label(
        RichText::new(text_tool_hint(ui.ctx()))
            .color(Tokens::text_dim())
            .small(),
    );
}

fn text_tool_hint(ctx: &egui::Context) -> String {
    let finish = ctx.format_shortcut(&egui::KeyboardShortcut::new(
        egui::Modifiers::COMMAND,
        egui::Key::Enter,
    ));
    crate::i18n::trf(
        "bitmap.text.tool_hint",
        &[("move", &tr(PixelTool::Move.key())), ("finish", &finish)],
    )
}

/// Show an effect for the bitmap picture selected for editing.
pub(crate) fn open_effect(app: &mut App, id: &str) {
    if app.bitmap_object_mode() && effect_target_locked(app) {
        app.status = tr("pixel.status.layer_locked");
        return;
    }
    if app.ensure_bitmap_pixel_target() {
        if let Some(pe) = app.pixel_edit.as_mut() {
            if effect_layer_locked(pe) {
                app.status = tr("pixel.status.layer_locked");
                return;
            }
            if adjustment::component_effect(pe).is_some() {
                app.status = tr("pixel.status.adjust_layer");
            } else {
                pe.effect = Some(crate::fx::new_effect(id));
                pe.effect_applied = false;
                pe.refresh_preview();
            }
        }
    } else {
        app.status = tr("pixel.panel_idle");
    }
    app.open_docker(DockerTab::PixelEffects);
}

fn effect_layer_locked(pe: &PixelEdit) -> bool {
    let editing_adjustment = adjustment::component_effect(pe).is_some();
    pe.bitmap_locked(Lock::Pixels)
        || pe.pi.active_lock_box()
        || (editing_adjustment && pe.bitmap_locked(Lock::Transparency))
}

pub(super) fn effect_target_locked(app: &App) -> bool {
    if app.bitmap_object_mode() {
        return matches!(
            app.selection.as_slice(),
            [id] if app.bitmap_layer_is_locked(*id, Lock::Pixels)
        );
    }
    app.pixel_edit.as_deref().is_some_and(|edit| {
        effect_layer_locked(edit) || adjustment::component_effect(edit).is_some()
    })
}

fn effect_picker(ui: &mut egui::Ui) -> Option<&'static str> {
    let mut chosen = None;
    egui::ComboBox::from_id_salt("bitmap_effect")
        .width(220.0)
        .selected_text(tr("pixel.choose_effect"))
        .show_ui(ui, |ui| {
            for (group, list) in crate::fx::groups() {
                ui.label(RichText::new(tr(group)).strong());
                for spec in list.iter() {
                    if ui
                        .selectable_label(false, format!("   {}", tr(&format!("fx.{}", spec.id))))
                        .clicked()
                    {
                        chosen = Some(spec.id);
                    }
                }
            }
        });
    chosen
}

/// Show the bitmap tool hint, pixel details and view controls.
pub(super) fn status_bar(app: &mut App, ui: &mut Ui) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.add_space(6.0);
        let size = Vec2::splat(26.0);
        status_theme_button(app, ui, size);
        if app.drawing_shown() {
            let key = "menu.view.mask_outside_page";
            let masked = app.bitmap_mask_outside_page;
            let mask = crate::ui::btn_icons::with_icons_only(true, || {
                ui.add(crate::ui::btn_icons::Ib::selectable(masked, key).min_size(size))
            });
            mask.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::Checkbox,
                    mask.enabled(),
                    masked,
                    tr(key),
                )
            });
            if mask.clicked() {
                app.bitmap_mask_outside_page = !masked;
            }
        }
        ui.separator();
        let percent = app.zoom_percent().round() as u32;
        ui.label(format!("{percent} %"));

        let Some(pe) = app.pixel_edit.as_ref() else {
            return;
        };
        if !app.bitmap_object_mode() {
            let (w, h) = pe.pi.img.dimensions();
            ui.separator();
            if let Some(layer) = pe.pi.layers.get(pe.pi.active) {
                let label = pixel_bar::layer_label(pe.pi.active, &layer.name);
                ui.add(egui::Label::new(label).truncate());
                ui.separator();
            }
            ui.label(format!("{w} × {h} px"));
            if let Some((x, y)) = pe.pointer_px {
                if x >= 0.0 && y >= 0.0 && x < w as f32 && y < h as f32 {
                    ui.separator();
                    ui.label(format!("{}, {} px", x.floor(), y.floor()));
                }
            }
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(tr(pe.tool.key())).strong());
            let hint = if !app.status.is_empty() {
                app.status.clone()
            } else if pe.tool == PixelTool::Text {
                text_tool_hint(ui.ctx())
            } else {
                tr(&format!("{}_hint", pe.tool.key()))
            };
            ui.add(egui::Label::new(dim_text(hint)).truncate());
        });
    });
}

fn status_theme_button(app: &mut App, ui: &mut Ui, size: Vec2) {
    let current = crate::theme::theme();
    let dark = current.is_dark();
    let label = tr(if dark {
        "status.theme_to_light"
    } else {
        "status.theme_to_dark"
    });
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, response.enabled(), &label)
    });
    let response = response.rich_tip(label);
    let behind = if response.hovered() {
        let fill = Tokens::tool_hover();
        ui.painter().rect_filled(rect, 2.0, fill);
        fill
    } else {
        Tokens::panel()
    };
    super::status::theme_icon(ui.painter(), rect.shrink(5.0), dark, behind);
    if response.clicked() {
        app.settings.theme = crate::theme::toggled(current).id().to_string();
    }
}

/// Draw a panel of the bitmap workspace.
pub(super) fn docker_body(app: &mut App, ui: &mut Ui, tab: DockerTab) {
    use crate::ui::pixel_bar as b;
    if tab == DockerTab::PixelEffects && app.bitmap_object_mode() {
        if matches!(app.selection.as_slice(), [id] if app.can_edit_bitmap(*id)) {
            if let Some(id) = lockable_section(ui, effect_target_locked(app), effect_picker) {
                open_effect(app, id);
            }
        } else {
            ui.label(dim_text(tr("pixel.panel_idle")));
        }
        return;
    }
    if app.bitmap_object_mode() && !matches!(tab, DockerTab::PixelLayers | DockerTab::PixelHints) {
        if matches!(app.selection.as_slice(), [id] if app.can_edit_bitmap(*id)) {
            if ui.ibutton("menu.bitmaps.edit_inside").clicked() {
                app.ensure_bitmap_pixel_target();
            }
        } else {
            ui.label(dim_text(tr("aigen.select_bitmap")));
        }
        return;
    }
    if tab == DockerTab::PixelSelection {
        super::bitmap_selection::show(ui, app);
        return;
    }
    let transforming = tab == DockerTab::PixelEffects && app.bitmap_free_transform_active();
    let Some(pe) = app.pixel_edit.as_mut() else {
        ui.label(dim_text(tr("pixel.panel_idle")));
        return;
    };
    match tab {
        DockerTab::PixelRetouch => lockable_section(ui, pe.bitmap_locked(Lock::Pixels), |ui| {
            b::retouch_section(ui, pe);
        }),
        DockerTab::PixelDistort => lockable_section(ui, pe.bitmap_components_locked(), |ui| {
            b::distort_section(ui, pe);
        }),
        DockerTab::PixelEffects => {
            let locked = effect_layer_locked(pe);
            if let Some(effect) = adjustment::component_effect(pe) {
                ui.label(RichText::new(adjustment::adjustment_label(&effect.id)).strong());
                lockable_section(ui, locked, |ui| {
                    adjustment::component_settings(ui, pe, !locked && !transforming);
                });
                return;
            }
            let added = lockable_section(ui, locked, |ui| {
                b::effects_section(ui, pe);
                let enabled = !transforming
                    && pe.edits_pixels()
                    && !pe.bitmap_components_locked()
                    && pe.target == MaskTarget::Pixels
                    && !pe.effect_applied;
                pe.effect.is_some()
                    && ui
                        .add_enabled(enabled, Ib::new("pixel.layer.adjustment"))
                        .rich_tip_with(|| {
                            super::tips::pair(
                                "pixel.layer.adjustment",
                                "pixel.layer.adjustment_tip",
                            )
                        })
                        .clicked()
                    && add_preview_adjustment(pe)
            });
            if added {
                let picture = pe.edits_document_picture().then_some(pe.shape);
                if !picture.is_some_and(|id| super::bitmap_layers::open_contents(ui.ctx(), app, id))
                {
                    app.open_docker(DockerTab::PixelLayers);
                    super::bitmap_layer_properties::select_component(ui.ctx(), app);
                }
            }
        }
        DockerTab::PixelImage => lockable_section(ui, pe.bitmap_geometry_locked(), |ui| {
            bitmap_picture_section(ui, pe);
        }),
        DockerTab::PixelHistogram => b::histogram_section(ui, pe),
        DockerTab::PixelHints => hints(ui, pe),
        _ => {}
    }
}

/// Keep the pending effect above the active component without changing its pixels.
fn add_preview_adjustment(pe: &mut PixelEdit) -> bool {
    let Some(effect) = pe.effect.clone() else {
        return false;
    };
    let name = tr(&format!("fx.{}", effect.id));
    if !pe.apply_all(true, |picture| {
        picture.add_adjustment_layer(name, effect);
        if picture.sel.is_some() {
            picture.add_layer_mask();
        }
        Some([0, 0, picture.width(), picture.height()])
    }) {
        return false;
    }
    pe.effect = None;
    pe.refresh_preview();
    true
}

/// Image operations owned by the standalone bitmap workspace.
fn bitmap_picture_section(ui: &mut Ui, pe: &mut PixelEdit) {
    ui.horizontal_wrapped(|ui| {
        if ui.ibutton("pixel.flip_h").clicked() {
            pe.apply_picture(true, |pi| {
                crate::pixel_edit::flip(pi, true);
                Some([0, 0, pi.img.width(), pi.img.height()])
            });
        }
        if ui.ibutton("pixel.flip_v").clicked() {
            pe.apply_picture(true, |pi| {
                crate::pixel_edit::flip(pi, false);
                Some([0, 0, pi.img.width(), pi.img.height()])
            });
        }
    });

    let (width, height) = pe.pi.img.dimensions();
    ui.label(
        RichText::new(format!("{width} × {height} px"))
            .small()
            .color(Tokens::text_dim()),
    );
    bitmap_canvas_size_rows(ui, pe);
    ui.separator();
    ui.label(tr("pixel.smart_resize"))
        .rich_tip(tr("pixel.smart_resize_tip"));
    ui.add(
        egui::Slider::new(&mut pe.smart_size.0, 10.0..=300.0)
            .suffix(" %")
            .text(tr("pixel.smart.width")),
    );
    ui.add(
        egui::Slider::new(&mut pe.smart_size.1, 10.0..=300.0)
            .suffix(" %")
            .text(tr("pixel.smart.height")),
    );

    let new_width = ((width as f32 * pe.smart_size.0 / 100.0).round() as u32).max(1);
    let new_height = ((height as f32 * pe.smart_size.1 / 100.0).round() as u32).max(1);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("{new_width} × {new_height} px"))
                .small()
                .color(Tokens::text_dim()),
        );
        if ui
            .add_enabled(
                (new_width, new_height) != (width, height),
                crate::ui::btn_icons::Ib::new("pixel.apply"),
            )
            .clicked()
        {
            pe.apply_picture(true, |pi| {
                crate::pixel_liquify::smart_resize(pi, new_width, new_height)
            });
            pe.smart_size = (100.0, 100.0);
        }
    });
}

/// Resize the standalone bitmap and choose where its existing pixels sit.
fn bitmap_canvas_size_rows(ui: &mut Ui, pe: &mut PixelEdit) {
    let (width, height) = pe.pi.img.dimensions();
    let id = egui::Id::new(("bitmap_workspace_canvas_size", pe.shape, width, height));
    let (mut new_width, mut new_height, mut anchor): (u32, u32, usize) = ui
        .ctx()
        .data(|data| data.get_temp(id))
        .unwrap_or((width, height, 4));

    ui.label(RichText::new(tr("pixel.canvas_size")).strong())
        .rich_tip(tr("pixel.canvas_size_tip"));
    ui.horizontal(|ui| {
        ui.label(tr("pixel.opt.w"));
        ui.add(
            egui::DragValue::new(&mut new_width)
                .range(1..=30000)
                .suffix(" px"),
        );
        ui.label(tr("pixel.opt.h"));
        ui.add(
            egui::DragValue::new(&mut new_height)
                .range(1..=30000)
                .suffix(" px"),
        );
    });
    ui.horizontal(|ui| {
        ui.label(tr("pixel.opt.anchor"));
        egui::Grid::new(("bitmap_workspace_canvas_anchor", pe.shape))
            .spacing(egui::vec2(1.0, 1.0))
            .show(ui, |ui| {
                for index in 0..9 {
                    let selected = anchor == index;
                    let (rect, response) =
                        ui.allocate_exact_size(egui::Vec2::splat(14.0), egui::Sense::click());
                    crate::theme::paint_icon_button(
                        ui.painter(),
                        rect,
                        response.hovered(),
                        selected,
                    );
                    ui.painter().rect_filled(
                        rect.shrink(if selected { 3.0 } else { 5.0 }),
                        0.0,
                        if selected {
                            Tokens::icon()
                        } else {
                            Tokens::text_dim()
                        },
                    );
                    if response.clicked() {
                        anchor = index;
                    }
                    if index % 3 == 2 {
                        ui.end_row();
                    }
                }
            });
    });

    if ui
        .add_enabled(
            (new_width, new_height) != (width, height),
            crate::ui::btn_icons::Ib::new("pixel.apply"),
        )
        .clicked()
    {
        let offset = ((anchor % 3) as f32 / 2.0, (anchor / 3) as f32 / 2.0);
        pe.apply_picture(true, |pi| {
            crate::pixel_ops::canvas_size(pi, new_width, new_height, offset)
        });
        let area = pe.ws_area;
        pe.ws.fit(area, new_width, new_height, false);
        ui.ctx()
            .data_mut(|data| data.remove::<(u32, u32, usize)>(id));
    } else {
        ui.ctx()
            .data_mut(|data| data.insert_temp(id, (new_width, new_height, anchor)));
    }
}

/// The Hints panel: the tool in use, what it does, how to use it, its
/// key and the keys that change it, and the keys of the window.
fn hints(ui: &mut Ui, pe: &PixelEdit) {
    let t = pe.tool;
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
        crate::ui::pixel_icons::draw(ui.painter(), r, t, Tokens::icon());
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(tr(t.key())).strong().size(16.0));
            let k = super::bitmap_tools::shortcut(t);
            if !k.is_empty() {
                ui.label(dim_text(format!("{} {k}", tr("pixel.hints.key"))));
            }
        });
    });
    ui.add_space(4.0);
    ui.label(tr(&format!("{}_tip", t.key())));
    ui.add_space(4.0);
    let bullet = |ui: &mut Ui, s: String| {
        ui.horizontal_wrapped(|ui| {
            ui.label("\u{2022}");
            ui.label(s);
        });
    };
    let hint = if t == PixelTool::Text {
        text_tool_hint(ui.ctx())
    } else {
        tr(&format!("{}_hint", t.key()))
    };
    bullet(ui, hint);
    if t.is_selection() {
        bullet(ui, tr("pixel.hints.sel_keys"));
    }
    if t.is_brush() || t.is_liquify() || matches!(t, PixelTool::MaskBrush | PixelTool::Sprayer) {
        bullet(ui, tr("pixel.hints.brush_keys"));
    }
    if matches!(t, PixelTool::Clone | PixelTool::Heal) {
        bullet(ui, tr("pixel.status.need_source"));
    }
    bullet(ui, tr("pixel.hints.right_click"));
    ui.add_space(8.0);
    ui.separator();
    ui.label(egui::RichText::new(tr("pixel.hints.window")).strong());
    for key in ["pixel.hints.view_keys", "pixel.hints.undo_keys"] {
        bullet(ui, tr(key));
    }
}

fn dim_text(s: String) -> egui::RichText {
    egui::RichText::new(s).color(Tokens::text_dim())
}

/// Keep a standalone panel's settings visible while its document layer is locked.
pub(super) fn lockable_section<R>(
    ui: &mut Ui,
    locked: bool,
    contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    if locked {
        ui.label(dim_text(tr("pixel.status.layer_locked")));
        ui.add_enabled_ui(false, contents).inner
    } else {
        contents(ui)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::accesskit::{Node, Role};
    use egui::{Context, Event, FullOutput, Modifiers, PointerButton, Pos2, RawInput};
    use image::{Rgba, RgbaImage};
    use tracedraw_core::ShapeId;

    #[test]
    fn bitmap_dockers_reopen_above_and_below_each_other() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let properties = DockerTab::Properties;
        let layers = DockerTab::PixelLayers;
        let place = DockerPlace::Right;
        assert_eq!(app.docker_tab, properties);
        assert_eq!(app.docker_below(place), Some(layers));

        for (closing, remaining) in [(properties, layers), (layers, properties)] {
            app.close_docker(closing);
            assert!(!app.docker_open(closing));
            assert!(app.docker_shown(remaining));
            open_docker(&mut app, closing);
            assert_eq!(app.docker_tab, properties);
            assert_eq!(app.docker_below(place), Some(layers));
            assert!(app.docker_shown(layers) && app.docker_shown(properties));
        }
    }

    #[test]
    fn legacy_bitmap_dockers_migrate_once_and_keep_the_vector_layout() {
        let mut app = App::headless();
        let vector = app.active_doc;
        let original = (app.docker_setup(), app.show_dockers);
        let legacy = super::super::pixel_mode::default_dockers();
        app.settings.bitmap_dockers = Some((legacy, false));
        let mut state = crate::new_document::NewDocState::from_settings(
            &app.settings.new_document,
            "Bitmap".into(),
        );
        state.editor = EditorKind::Bitmap;
        crate::new_document::create(&mut app, &state);
        let bitmap = app.active_doc;
        let properties = DockerTab::Properties;
        let layers = DockerTab::PixelLayers;
        let place = DockerPlace::Right;
        assert!(!app.show_dockers);
        assert_eq!(app.docker_tab, properties);
        assert_eq!(app.docker_below(place), Some(layers));

        app.set_docker_column(place, true, None);
        app.docker_stacks[0].split = 0.48;
        app.close_docker(properties);
        let customized = (app.docker_setup(), app.show_dockers);
        app.switch_document(vector);
        assert_eq!((app.docker_setup(), app.show_dockers), original);
        app.switch_document(bitmap);
        assert_eq!((app.docker_setup(), app.show_dockers), customized);
        assert!(!app.docker_open(properties));
    }

    #[test]
    fn bitmap_dockers_show_both_panes_on_a_phone() {
        let ctx = crate::theme::ui_context();
        ctx.enable_accesskit();
        let mut app = App::headless();
        app.open_bitmap_editor();
        let empty = tr("bitmap.properties.empty");
        let channels = tr("bitmap.channels");
        for (width, height) in [(400.0, 780.0), (780.0, 400.0)] {
            let mut render = || {
                let mut output = ctx.run_ui(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            egui::vec2(width, height),
                        )),
                        ..Default::default()
                    },
                    |ui| super::super::root(&mut app, ui),
                );
                output.textures_delta.clear();
                output
            };
            render();
            let frame = render();
            assert!(super::super::phone::phone());
            let (properties, _) =
                drawer_widget(&frame, |node| node.value() == Some(empty.as_str()));
            let (tab, _) = drawer_widget(&frame, |node| node.label() == Some(channels.as_str()));
            assert!(properties.y < tab.y && tab.y < height);
        }
    }

    fn bitmap_with_picture() -> (App, ShapeId) {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let pixels = RgbaImage::from_fn(16, 16, |x, _| Rgba([x as u8 * 10, 40, 90, 160]));
        assert!(app.insert_bitmap_picture(pixels, None));
        let id = *app.selection.first().expect("inserted picture is selected");
        (app, id)
    }

    fn drawer_frame(ctx: &Context, app: &mut App, events: Vec<Event>) -> FullOutput {
        let mut frame = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1600.0, 1600.0))),
                events,
                ..Default::default()
            },
            |ui| super::super::root(app, ui),
        );
        frame.textures_delta.clear();
        frame
    }

    fn drawer_widget(frame: &FullOutput, matches: impl Fn(&Node) -> bool) -> (Pos2, bool) {
        frame
            .platform_output
            .accesskit_update
            .as_ref()
            .expect("accessible drawer")
            .nodes
            .iter()
            .find_map(|(_, node)| {
                let bounds = node.bounds()?;
                matches(node).then(|| {
                    let x = ((bounds.x0 + bounds.x1) * 0.5) as f32;
                    let y = ((bounds.y0 + bounds.y1) * 0.5) as f32;
                    (egui::pos2(x, y), node.is_disabled())
                })
            })
            .expect("drawer widget")
    }

    fn click_drawer(ctx: &Context, app: &mut App, pos: Pos2) {
        drawer_frame(ctx, app, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            drawer_frame(
                ctx,
                app,
                vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
    }

    #[test]
    fn bitmap_component_locks_make_inner_layer_appearance_read_only() {
        use crate::bitmap_layer_locks::set;
        use crate::pixel_style::LayerStyle;

        let (mut app, id) = bitmap_with_picture();
        assert!(app.open_bitmap_pixel_target(id));
        let style = LayerStyle {
            fill_opacity: 0.6,
            ..LayerStyle::default()
        };
        let edit = app.pixel_edit.as_mut().expect("open picture");
        assert!(edit.apply_all(true, |pi| {
            let (w, h) = pi.img.dimensions();
            pi.insert_layer(
                "Upper",
                RgbaImage::from_pixel(w, h, Rgba([20, 30, 80, 160])),
            );
            let upper = pi.layers.get_mut(pi.active)?;
            upper.style = Some(style);
            upper.merge = crate::pixel_edit::MergeMode::Multiply;
            upper.mask = Some(image::GrayImage::from_pixel(w, h, image::Luma([192])));
            Some([0, 0, w, h])
        }));
        app.finish_bitmap_workspace_edit();
        app.ensure_bitmap_editor();
        app.open_docker(DockerTab::PixelLayers);

        let ctx = crate::theme::ui_context();
        ctx.enable_accesskit();
        let blend_label = tr("bitmap.layer.blend");
        let multiply = tr("docker.mockup_blend_multiply");
        let style_label = tr("bitmap.layers.style_title");
        let opacity_label = tr("pixel.opt.opacity");
        let mask_thumbnail = tr("pixel.mask.edit");
        let mask_enabled = tr("bitmap.properties.mask_enabled");
        for lock in [Lock::Pixels, Lock::Transparency] {
            assert!(set(&mut app, id, lock, true));
            assert!(super::super::bitmap_layers::open_contents(
                &ctx, &mut app, id
            ));
            let before = app
                .pixel_edit
                .as_ref()
                .expect("locked picture")
                .pi
                .composite();
            drawer_frame(&ctx, &mut app, Vec::new());
            let frame = drawer_frame(&ctx, &mut app, Vec::new());
            let (row, disabled) = drawer_widget(&frame, |node| {
                node.role() == Role::Button && node.label() == Some("Upper")
            });
            assert!(!disabled, "{lock:?} allows inspecting the component");
            click_drawer(&ctx, &mut app, row);
            assert!(super::super::bitmap_layer_properties::component_selected(
                &ctx, &app
            ));
            let frame = drawer_frame(&ctx, &mut app, Vec::new());
            let (blend, blend_disabled) = drawer_widget(&frame, |node| {
                node.role() == Role::ComboBox
                    && node.label() == Some(blend_label.as_str())
                    && node.value() == Some(multiply.as_str())
            });
            let (opacity, opacity_disabled) = drawer_widget(&frame, |node| {
                node.role() == Role::Slider && node.label() == Some(opacity_label.as_str())
            });
            let is_style_button = |node: &Node| {
                node.role() == Role::Button && node.label() == Some(style_label.as_str())
            };
            let (style, style_disabled) = drawer_widget(&frame, |node| {
                is_style_button(node)
                    && node
                        .bounds()
                        .is_some_and(|bounds| bounds.y1 < f64::from(row.y))
            });
            let (_, footer_style_disabled) = drawer_widget(&frame, |node| {
                is_style_button(node)
                    && node
                        .bounds()
                        .is_some_and(|bounds| bounds.y0 > f64::from(row.y))
            });
            assert!(
                blend_disabled && opacity_disabled && style_disabled && footer_style_disabled,
                "{lock:?}"
            );
            assert!(blend.y < row.y && opacity.y < row.y && style.y < row.y);
            for at in [blend, opacity, style] {
                click_drawer(&ctx, &mut app, at);
            }
            let frame = drawer_frame(&ctx, &mut app, Vec::new());
            let (mask, disabled) = drawer_widget(&frame, |node| {
                node.role() == Role::Button && node.label() == Some(mask_thumbnail.as_str())
            });
            assert!(!disabled, "{lock:?} allows inspecting the mask");
            click_drawer(&ctx, &mut app, mask);
            let frame = drawer_frame(&ctx, &mut app, Vec::new());
            let (enabled, disabled) = drawer_widget(&frame, |node| {
                node.role() == Role::CheckBox && node.label() == Some(mask_enabled.as_str())
            });
            assert!(disabled, "{lock:?} disables the mask properties");
            click_drawer(&ctx, &mut app, enabled);
            let edit = app.pixel_edit.as_ref().expect("locked picture stays open");
            assert_eq!(edit.target, MaskTarget::LayerMask);
            assert!(edit.pi.layers[edit.pi.active].mask_properties.enabled);
            assert_eq!(edit.pi.composite(), before);
            assert!(!edit.changed, "{lock:?} prevents inner layer edits");
            app.finish_bitmap_workspace_edit();
            app.ensure_bitmap_editor();
            assert!(set(&mut app, id, lock, false));
        }
    }

    #[test]
    fn bitmap_selection_drawer_keeps_selection_available_under_layer_locks() {
        use crate::bitmap_layer_locks::set;
        use crate::ui::pixel_cmds::PixelCmd;

        let (mut app, id) = bitmap_with_picture();
        app.open_docker(DockerTab::PixelSelection);
        let ctx = crate::theme::ui_context();
        ctx.enable_accesskit();
        let widget = |frame: &FullOutput, cmd: PixelCmd| {
            let label = tr(cmd.key());
            drawer_widget(frame, |node| {
                node.role() == Role::Button && node.label() == Some(label.as_str())
            })
        };

        for (lock, blocked) in [
            (Lock::Pixels, [true, true, true]),
            (Lock::Transparency, [true, false, true]),
            (Lock::Position, [false, false, true]),
        ] {
            assert!(set(&mut app, id, lock, true));
            assert!(app.open_bitmap_pixel_target(id));
            let original = app.pixel_edit.as_ref().expect("picture").pi.img.clone();
            drawer_frame(&ctx, &mut app, Vec::new());
            let frame = drawer_frame(&ctx, &mut app, Vec::new());
            let (select_all, disabled) = widget(&frame, PixelCmd::SelectAll);
            assert!(!disabled);
            click_drawer(&ctx, &mut app, select_all);
            let selection = app
                .pixel_edit
                .as_ref()
                .and_then(|pe| pe.pi.sel.as_ref())
                .expect("Select All works on a locked picture");
            assert!(selection.pixels().all(|pixel| pixel[0] == 255));
            let revision = app.pixel_edit.as_ref().expect("picture").rev.get();

            let frame = drawer_frame(&ctx, &mut app, Vec::new());
            for (cmd, blocked) in [PixelCmd::Delete, PixelCmd::Fill, PixelCmd::Crop]
                .into_iter()
                .zip(blocked)
            {
                let (at, disabled) = widget(&frame, cmd);
                assert_eq!(disabled, blocked, "{lock:?}: {cmd:?}");
                if blocked {
                    click_drawer(&ctx, &mut app, at);
                }
            }
            let edit = app.pixel_edit.as_ref().expect("picture stays open");
            assert_eq!(edit.pi.img, original);
            assert_eq!(edit.rev.get(), revision);
            app.finish_bitmap_workspace_edit();
            app.ensure_bitmap_editor();
            assert!(set(&mut app, id, lock, false));
        }
        assert!(app.open_bitmap_pixel_target(id));
        let edit = app.pixel_edit.as_mut().expect("unlocked picture");
        edit.set_selection(Some(image::GrayImage::from_fn(16, 16, |x, y| {
            image::Luma([if x < 4 && y < 6 { 255 } else { 0 }])
        })));
        drawer_frame(&ctx, &mut app, Vec::new());
        let frame = drawer_frame(&ctx, &mut app, Vec::new());
        let (crop, disabled) = widget(&frame, PixelCmd::Crop);
        assert!(!disabled);
        click_drawer(&ctx, &mut app, crop);
        let edit = app.pixel_edit.as_ref().expect("cropped picture");
        assert_eq!(edit.pi.img.dimensions(), (4, 6));
        assert!(edit.changed);
    }

    #[test]
    fn bitmap_image_drawer_disables_flips_until_position_is_unlocked() {
        use crate::bitmap_layer_locks::set;

        let (mut app, id) = bitmap_with_picture();
        app.open_docker(DockerTab::PixelImage);
        let ctx = crate::theme::ui_context();
        ctx.enable_accesskit();
        let flip = tr("pixel.flip_h");
        assert!(set(&mut app, id, Lock::Position, true));
        for locked in [true, false] {
            assert!(app.open_bitmap_pixel_target(id));
            let original = app.pixel_edit.as_ref().expect("picture").pi.img.clone();
            drawer_frame(&ctx, &mut app, Vec::new());
            let frame = drawer_frame(&ctx, &mut app, Vec::new());
            let (at, disabled) = drawer_widget(&frame, |node| {
                node.role() == Role::Button && node.label() == Some(flip.as_str())
            });
            assert_eq!(disabled, locked);
            click_drawer(&ctx, &mut app, at);
            let edit = app.pixel_edit.as_ref().expect("picture stays open");
            if locked {
                assert_eq!(edit.pi.img, original);
                app.finish_bitmap_workspace_edit();
                app.ensure_bitmap_editor();
                assert!(set(&mut app, id, Lock::Position, false));
            } else {
                assert_eq!(edit.pi.img, image::imageops::flip_horizontal(&original));
            }
        }
    }

    #[test]
    fn bitmap_text_hint_describes_selection_and_names_the_move_tool() {
        let ctx = egui::Context::default();
        ctx.set_os(egui::os::OperatingSystem::Windows);
        for (language, select) in [
            ("en", "Drag to select text"),
            ("zh-CN", "拖动可选择文字"),
            ("zh-TW", "拖曳可選取文字"),
        ] {
            crate::i18n::with_thread_language(language, || {
                let hint = text_tool_hint(&ctx);
                assert!(hint.contains(select), "{language}: {hint}");
                assert!(hint.contains(&tr(PixelTool::Move.key())));
                assert!(hint.contains("Ctrl+Enter"));
            });
        }
    }

    #[test]
    fn standalone_bitmap_effect_previews_and_edits_the_selected_picture() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        app.choose_bitmap_tool(PixelTool::MagicWand);
        let original = image::Rgba([200, 60, 60, 255]);
        let picture = image::RgbaImage::from_pixel(4, 3, original);
        assert!(app.insert_bitmap_picture(picture, None));
        let id = app.selection[0];
        assert!(app.bitmap_object_mode());

        open_effect(&mut app, "invert_colors");
        let edit = app
            .pixel_edit
            .as_mut()
            .expect("selected picture entered pixel editing");
        assert_eq!(edit.shape, id);
        assert_eq!(edit.tool, PixelTool::MagicWand);
        assert_eq!(*edit.pi.img.get_pixel(0, 0), original);
        let preview = *edit
            .preview
            .as_ref()
            .expect("effect preview")
            .get_pixel(0, 0);
        assert_ne!(preview, original);

        crate::ui::pixel_bar::apply_panel_effect(edit);
        assert_eq!(*edit.pi.img.get_pixel(0, 0), preview);
        edit.undo();
        assert_eq!(*edit.pi.img.get_pixel(0, 0), original);
    }

    #[test]
    fn bitmap_effect_drawer_can_keep_the_preview_as_an_adjustment_layer() {
        let (mut app, id) = bitmap_with_picture();
        open_effect(&mut app, "invert_colors");
        let edit = app.pixel_edit.as_mut().expect("picture edit");
        let original = edit.pi.img.clone();
        let (width, height) = original.dimensions();
        let mask = image::GrayImage::from_fn(width, height, |x, _| {
            image::Luma([if x < width / 2 { 96 } else { 0 }])
        });
        edit.set_selection(Some(mask.clone()));
        let effect = edit.effect.clone();
        assert!(effect.is_some());

        let ctx = crate::theme::ui_context();
        ctx.enable_accesskit();
        drawer_frame(&ctx, &mut app, Vec::new());
        let frame = drawer_frame(&ctx, &mut app, Vec::new());
        let label = tr("pixel.layer.adjustment");
        let (button, disabled) = drawer_widget(&frame, |node| {
            node.role() == Role::Button && node.label() == Some(label.as_str())
        });
        assert!(!disabled);
        click_drawer(&ctx, &mut app, button);

        assert!(app.docker_shown(DockerTab::PixelLayers));
        assert!(app.docker_shown(DockerTab::Properties));
        assert!(app.bitmap_contents_open());
        assert!(super::super::bitmap_layer_properties::component_selected(
            &ctx, &app
        ));
        let edit = app.pixel_edit.as_mut().expect("picture stays open");
        assert_eq!(edit.shape, id);
        assert!(edit.effect.is_none() && edit.preview.is_none());
        assert_eq!(edit.pi.layers.len(), 2);
        assert_eq!(edit.pi.layer_pixels(0), Some(&original));
        let layer = edit
            .pi
            .layers
            .get(edit.pi.active)
            .expect("adjustment layer");
        assert_eq!(layer.adjust, effect);
        assert_eq!(layer.mask.as_ref(), Some(&mask));
        assert_eq!(edit.pi.sel.as_ref(), Some(&mask));

        edit.undo();
        assert_eq!(edit.pi.layers.len(), 1);
        assert_eq!(edit.pi.img, original);
        assert_eq!(edit.pi.sel.as_ref(), Some(&mask));
    }

    #[test]
    fn standalone_bitmap_effect_without_a_picture_leaves_the_artboard_alone() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let artboard = app.pixel_edit.as_ref().expect("bitmap tools").shape;

        open_effect(&mut app, "invert_colors");
        assert!(app.bitmap_object_mode());
        assert!(app.open_dockers.contains(&DockerTab::PixelEffects));
        assert_eq!(app.status, tr("pixel.panel_idle"));
        let edit = app.pixel_edit.as_ref().expect("bitmap tools");
        assert_eq!(edit.shape, artboard);
        assert!(edit.effect.is_none());
        assert!(!edit.changed);
    }
}
