//! File > New: the Create a New Document dialog and the settings it keeps
//! for the next drawing (see docs/behavior/new-document.md).
//!
//! Layout: a General section (name,
//! destination preset with a menu to save or delete presets, number of
//! pages, primary colour mode), a Dimensions section (page size, width
//! with the drawing units, height with the orientation buttons,
//! resolution) and a collapsed Color settings section (profiles and
//! rendering intent). Under them a help button, "Do not show this dialog
//! again", OK and Cancel.

use crate::app::{App, Units};
use crate::color_policy::{FoundProfile, Space};
use crate::i18n::tr;
use crate::theme::Tokens;
use crate::ui::tips::RichTip;
use egui::{Context, Ui};
use serde::{Deserialize, Serialize};
use tracedraw_core::geometry::Size;
use tracedraw_core::{Command, Document, Engine, Rect, SharedBytes, Shape, ShapeKind};

/// Built-in destination presets, in the order of the Preset list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Destination {
    Default,
    Cmyk,
    Rgb,
    Web,
}

impl Destination {
    pub const ALL: [Destination; 4] = [
        Destination::Default,
        Destination::Cmyk,
        Destination::Rgb,
        Destination::Web,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Destination::Default => "default",
            Destination::Cmyk => "cmyk",
            Destination::Rgb => "rgb",
            Destination::Web => "web",
        }
    }

    pub fn label(self) -> String {
        tr(match self {
            Destination::Default => "newdoc.preset_default",
            Destination::Cmyk => "newdoc.preset_cmyk",
            Destination::Rgb => "newdoc.preset_rgb",
            Destination::Web => "newdoc.preset_web",
        })
    }

    /// The settings a preset stands for.
    pub fn values(self) -> PresetValues {
        let a4 = tracedraw_core::document::paper::A4;
        match self {
            Destination::Default | Destination::Cmyk => PresetValues {
                rgb: false,
                page_size: "A4".into(),
                width_mm: a4.width,
                height_mm: a4.height,
                units: "mm".into(),
                dpi: 300.0,
            },
            Destination::Rgb => PresetValues {
                rgb: true,
                page_size: "A4".into(),
                width_mm: a4.width,
                height_mm: a4.height,
                units: "mm".into(),
                dpi: 300.0,
            },
            Destination::Web => PresetValues {
                rgb: true,
                page_size: CUSTOM.into(),
                width_mm: 1920.0 * 25.4 / 72.0,
                height_mm: 1080.0 * 25.4 / 72.0,
                units: "px".into(),
                dpi: 72.0,
            },
        }
    }
}

/// Name used for a page size or preset that matches no list entry.
pub const CUSTOM: &str = "Custom";

/// What a destination preset sets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PresetValues {
    pub rgb: bool,
    pub page_size: String,
    pub width_mm: f64,
    pub height_mm: f64,
    pub units: String,
    pub dpi: f64,
}

impl Default for PresetValues {
    fn default() -> Self {
        Destination::Default.values()
    }
}

/// A preset saved by the user from the dialog.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SavedPreset {
    pub name: String,
    pub values: PresetValues,
}

/// The dialog's last used settings, kept in the settings file so the next
/// drawing (with or without the dialog) starts from them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NewDocSettings {
    /// A built-in preset id, a saved preset's name, or [`CUSTOM`].
    pub preset: String,
    pub pages: u32,
    pub values: PresetValues,
    pub rgb_profile: String,
    pub cmyk_profile: String,
    pub gray_profile: String,
    pub intent: String,
    pub saved_presets: Vec<SavedPreset>,
    /// Color settings was left open: the next dialog shows it open (#4058).
    pub color_settings_open: bool,
}

impl Default for NewDocSettings {
    fn default() -> Self {
        NewDocSettings {
            preset: Destination::Default.id().into(),
            pages: 1,
            values: PresetValues::default(),
            rgb_profile: "sRGB IEC61966-2.1".into(),
            cmyk_profile: "Generic CMYK (open)".into(),
            gray_profile: GRAY_PROFILES[0].into(),
            intent: INTENTS[1].into(),
            saved_presets: Vec::new(),
            color_settings_open: false,
        }
    }
}

/// The built-in grayscale profiles: the dot gains a press may need
/// (#4561) and plain gamma.
pub const GRAY_PROFILES: [&str; 6] = [
    "Dot Gain 20%",
    "Dot Gain 10%",
    "Dot Gain 15%",
    "Dot Gain 25%",
    "Dot Gain 30%",
    "Gray Gamma 2.2",
];
const INTENTS: [&str; 4] = [
    "Perceptual",
    "Relative colorimetric",
    "Saturation",
    "Absolute colorimetric",
];
const RESOLUTIONS: [f64; 9] = [
    72.0, 96.0, 150.0, 200.0, 300.0, 400.0, 600.0, 1200.0, 2400.0,
];

impl NewDocSettings {
    /// A drawing with these settings.
    pub fn build(&self, name: String) -> Document {
        let size = Size::new(
            self.values.width_mm.max(1.0),
            self.values.height_mm.max(1.0),
        );
        let mut doc = App::localized_document(name, size);
        let extra = self.pages.clamp(1, 999) - 1;
        for _ in 0..extra {
            let n = doc.pages.len() + 1;
            let add = tracedraw_core::Command::AddPage {
                name: Some(crate::i18n::trf("doc.page_n", &[("n", &n.to_string())])),
                size,
                layer: None,
            };
            if add.apply(&mut doc).is_err() {
                break;
            }
            if let Some(p) = doc.pages.last_mut() {
                for (k, l) in p.layers.iter_mut().enumerate() {
                    l.name = crate::i18n::trf("docker.layer_n", &[("n", &(k + 1).to_string())]);
                }
            }
        }
        // The master page's desktop layer: objects put on it, beside the
        // pages or on them, show and can be picked from every page
        // (#1161, #1775). New objects still go to the page's own layer.
        let id = doc.ids_mut().layer();
        let mut desktop = tracedraw_core::Layer::master(
            id,
            crate::i18n::tr("docker.desktop_layer"),
            tracedraw_core::MasterScope::All,
        );
        desktop.desktop = true;
        doc.master.push(desktop);
        let m = &mut doc.metadata;
        m.resolution_dpi = self.values.dpi;
        m.rgb_profile = self.rgb_profile.clone();
        m.cmyk_profile = self.cmyk_profile.clone();
        m.gray_profile = self.gray_profile.clone();
        m.primary_color_mode = if self.values.rgb {
            tracedraw_core::document::PrimaryColorMode::Rgb
        } else {
            tracedraw_core::document::PrimaryColorMode::Cmyk
        };
        doc
    }

    /// The values a preset name stands for, if it names one.
    fn preset_values(&self, name: &str) -> Option<PresetValues> {
        Destination::ALL
            .iter()
            .find(|d| d.id() == name)
            .map(|d| d.values())
            .or_else(|| {
                self.saved_presets
                    .iter()
                    .find(|p| p.name == name)
                    .map(|p| p.values.clone())
            })
    }

    fn preset_label(&self, name: &str) -> String {
        Destination::ALL
            .iter()
            .find(|d| d.id() == name)
            .map(|d| d.label())
            .unwrap_or_else(|| {
                if name == CUSTOM {
                    tr("newdoc.preset_custom")
                } else {
                    name.to_string()
                }
            })
    }

    /// After an edit: the preset still applies only if every value matches.
    fn refresh_preset(&mut self) {
        if self.preset_values(&self.preset).as_ref() != Some(&self.values) {
            self.preset = CUSTOM.into();
        }
    }
}

/// The open dialog.
#[derive(Debug, Clone, PartialEq)]
pub struct NewDocState {
    pub name: String,
    pub settings: NewDocSettings,
    /// The editor opened for this new canvas.
    pub editor: crate::app::EditorKind,
    /// New bitmap documents start with a white background unless set to transparent.
    pub bitmap_white_background: bool,
    pub dont_show: bool,
    pub color_settings_open: bool,
    /// Typing a name for Save Preset (Some while the field is shown).
    pub saving_preset: Option<String>,
    /// The ICC profiles installed on this computer, looked up once the
    /// colour settings are first shown (#1033).
    pub found: Option<Vec<FoundProfile>>,
    /// The Width box takes the keyboard when the dialog shows (#3886).
    pub focus_width: bool,
}

impl NewDocState {
    pub fn from_settings(settings: &NewDocSettings, name: String) -> Self {
        NewDocState {
            name,
            settings: settings.clone(),
            editor: crate::app::EditorKind::Vector,
            bitmap_white_background: true,
            dont_show: false,
            color_settings_open: settings.color_settings_open,
            saving_preset: None,
            found: None,
            focus_width: true,
        }
    }

    fn units(&self) -> Units {
        Units::from_id(&self.settings.values.units)
    }

    fn set_page_size(&mut self, name: &str, size: Size) {
        let v = &mut self.settings.values;
        let landscape = v.width_mm > v.height_mm;
        v.page_size = name.to_string();
        // A new paper size keeps the chosen orientation.
        let (w, h) = (size.width.min(size.height), size.width.max(size.height));
        (v.width_mm, v.height_mm) = if landscape { (h, w) } else { (w, h) };
        self.settings.refresh_preset();
    }

    /// After a typed width or height: the page size name that matches, in
    /// either orientation, or Custom.
    fn match_page_size(&mut self, saved: &[crate::settings::PageSizePreset]) {
        let v = &mut self.settings.values;
        v.page_size = crate::ui::dialogs::paper_name(Size::new(v.width_mm, v.height_mm), saved)
            .unwrap_or_else(|| CUSTOM.into());
        self.settings.refresh_preset();
    }

    fn apply_preset(&mut self, name: &str) {
        if let Some(values) = self.settings.preset_values(name) {
            self.settings.values = values;
        }
        self.settings.preset = name.to_string();
    }
}

/// Dialog geometry, in pixels from the dialog's left edge and from the
/// top of its body (under the title bar): labels end at 190, fields
/// start at 195, rows 33 px apart.
const DIALOG_W: f32 = 480.0;
const LABEL_RIGHT: f32 = 190.0;
const FIELD_X: f32 = 195.0;
const WIDE: f32 = 231.0;
const NUMBER_W: f32 = 100.0;
const BODY_COLLAPSED: f32 = 507.0;
const COLOR_ROWS: f32 = 4.0;

/// Draw the dialog; `close` is set when it should go away.
pub fn new_document_dialog(app: &mut App, ctx: &Context, st: &mut NewDocState, close: &mut bool) {
    use crate::ui::chrome::{self, FIELD_H, ROW_PITCH};
    // Pixel sizes in the dialog are at the dialog's resolution.
    let outer_dpi = crate::app::pixel_dpi();
    crate::app::set_pixel_dpi(st.settings.values.dpi);
    let mut ok = false;
    let saved_sizes = app.settings.page_sizes.clone();
    let extra = if st.color_settings_open {
        COLOR_ROWS * ROW_PITCH
    } else {
        0.0
    };
    // Saving a preset adds the name row under the preset.
    let saving = if st.saving_preset.is_some() {
        ROW_PITCH
    } else {
        0.0
    };
    let bitmap = st.editor == crate::app::EditorKind::Bitmap;
    let background = if bitmap { ROW_PITCH } else { 0.0 };
    let height = chrome::TITLE_BAR + BODY_COLLAPSED + extra + saving + background;
    let x_closed = chrome::dialog(
        ctx,
        "new_document_dialog",
        &tr("dialog.create_new_document"),
        egui::vec2(DIALOG_W, height),
        |ui| {
            let body = ui.max_rect();
            let at = |x: f32, y: f32| body.min + egui::vec2(x, y);
            let field = |x: f32, y: f32, w: f32| {
                egui::Rect::from_min_size(at(x, y), egui::vec2(w, FIELD_H))
            };
            let mut y = 39.0;
            chrome::heading(ui, at(14.0, 23.0), &tr("newdoc.general"));
            // Editor type.
            chrome::label_right(
                ui,
                body.left() + LABEL_RIGHT,
                at(0.0, y + 14.0).y,
                &tr("newdoc.editor"),
            );
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(field(FIELD_X, y, WIDE)),
                |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.spacing_mut().item_spacing.x = 16.0;
                        ui.radio_value(
                            &mut st.editor,
                            crate::app::EditorKind::Vector,
                            tr("newdoc.vector_editor"),
                        )
                        .rich_tip(tr("newdoc.vector_editor"));
                        ui.radio_value(
                            &mut st.editor,
                            crate::app::EditorKind::Bitmap,
                            tr("newdoc.bitmap_editor"),
                        )
                        .rich_tip(tr("newdoc.bitmap_editor"));
                    });
                },
            );
            y += ROW_PITCH;
            // Name.
            chrome::label_right(
                ui,
                body.left() + LABEL_RIGHT,
                at(0.0, y + 14.0).y,
                &tr("dialog.name"),
            );
            // A Hebrew or Arabic name reads right to left (#3885).
            crate::ui::save_as::name_edit_at(
                ui,
                field(FIELD_X, y, WIDE),
                &mut st.name,
                egui::Id::new("newdoc_name_field"),
            );
            tip(
                ui,
                field(FIELD_X, y, WIDE),
                "newdoc_name",
                &crate::ui::tips::pair("dialog.name", "newdoc.name_desc"),
            );
            y += ROW_PITCH;
            // Preset and its menu.
            chrome::label_right(
                ui,
                body.left() + LABEL_RIGHT,
                at(0.0, y + 14.0).y,
                &tr("newdoc.preset"),
            );
            preset_row(ui, st, field(FIELD_X, y, WIDE), at(FIELD_X + WIDE + 8.0, y));
            y += ROW_PITCH;
            if st.saving_preset.is_some() {
                chrome::label_right(
                    ui,
                    body.left() + LABEL_RIGHT,
                    at(0.0, y + 14.0).y,
                    &tr("newdoc.preset_name"),
                );
                let mut done = None;
                if let Some(name) = &mut st.saving_preset {
                    chrome::text_field(ui, field(FIELD_X, y, 160.0), name);
                    tip(
                        ui,
                        field(FIELD_X, y, 160.0),
                        "newdoc_preset_name",
                        &crate::ui::tips::keyed("newdoc.preset_name"),
                    );
                    if chrome::button_at(ui, field(FIELD_X + 166.0, y, 65.0), &tr("dialog.ok"))
                        .clicked()
                        && !name.trim().is_empty()
                    {
                        done = Some(name.trim().to_string());
                    }
                }
                if let Some(n) = done {
                    let values = st.settings.values.clone();
                    st.settings.saved_presets.retain(|p| p.name != n);
                    st.settings.saved_presets.push(SavedPreset {
                        name: n.clone(),
                        values,
                    });
                    st.settings.preset = n;
                    st.saving_preset = None;
                }
                y += ROW_PITCH;
            }
            // Number of pages.
            chrome::label_right(
                ui,
                body.left() + LABEL_RIGHT,
                at(0.0, y + 14.0).y,
                &tr("newdoc.pages"),
            );
            if let Some(v) = chrome::spin_field(
                ui,
                "newdoc_pages",
                field(FIELD_X, y, 62.0),
                st.settings.pages as f64,
                0,
                "",
                1.0,
                1.0..=999.0,
            ) {
                st.settings.pages = v.round() as u32;
            }
            tip(
                ui,
                field(FIELD_X, y, 62.0),
                "newdoc_pages",
                &crate::ui::tips::keyed("newdoc.pages"),
            );
            y += ROW_PITCH;
            // Primary colour mode.
            chrome::label_right(
                ui,
                body.left() + LABEL_RIGHT,
                at(0.0, y + 14.0).y,
                &tr("newdoc.color_mode"),
            );
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(field(FIELD_X, y, WIDE)),
                |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.spacing_mut().item_spacing.x = 16.0;
                        let v = &mut st.settings.values;
                        let mut rgb = v.rgb;
                        ui.radio_value(&mut rgb, false, "CMYK")
                            .rich_tip(crate::ui::tips::pair("newdoc.cmyk_tip", "newdoc.cmyk_desc"));
                        ui.radio_value(&mut rgb, true, "RGB")
                            .rich_tip(crate::ui::tips::pair("newdoc.rgb_tip", "newdoc.rgb_desc"));
                        if rgb != v.rgb {
                            v.rgb = rgb;
                            st.settings.refresh_preset();
                        }
                    });
                },
            );
            y += ROW_PITCH;
            if bitmap {
                chrome::label_right(
                    ui,
                    body.left() + LABEL_RIGHT,
                    at(0.0, y + 14.0).y,
                    &tr("pixel.layer.background"),
                );
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(field(FIELD_X, y, WIDE)),
                    |ui| {
                        ui.horizontal_centered(|ui| {
                            ui.spacing_mut().item_spacing.x = 16.0;
                            ui.radio_value(
                                &mut st.bitmap_white_background,
                                false,
                                tr("fxo.transparent"),
                            )
                            .rich_tip(tr("fxo.transparent"));
                            ui.radio_value(&mut st.bitmap_white_background, true, tr("fxo.white"))
                                .rich_tip(tr("fxo.white"));
                        });
                    },
                );
                y += ROW_PITCH;
            }
            y += 42.0;
            chrome::heading(ui, at(14.0, y - 16.0), &tr("newdoc.dimensions"));
            dimensions(ui, st, body, y, &saved_sizes);
            y += 5.0 * ROW_PITCH + 26.0;
            // Colour settings: a bold header with a triangle; open, the
            // profiles and the intent.
            let header = egui::Rect::from_min_size(at(14.0, y - 10.0), egui::vec2(200.0, 22.0));
            let resp = ui.interact(
                header,
                egui::Id::new("newdoc_color_header"),
                egui::Sense::click(),
            );
            let tri = at(29.0, y + 1.0);
            let pts = if st.color_settings_open {
                vec![
                    tri + egui::vec2(-4.0, -2.0),
                    tri + egui::vec2(4.0, -2.0),
                    tri + egui::vec2(0.0, 3.0),
                ]
            } else {
                vec![
                    tri + egui::vec2(-2.0, -4.0),
                    tri + egui::vec2(3.0, 0.0),
                    tri + egui::vec2(-2.0, 4.0),
                ]
            };
            ui.painter().add(egui::epaint::PathShape::convex_polygon(
                pts,
                Tokens::text_dim(),
                egui::Stroke::NONE,
            ));
            chrome::heading(ui, at(45.0, y + 1.0), &tr("newdoc.color_settings"));
            if resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .rich_tip(crate::ui::tips::keyed("newdoc.color_settings"))
                .clicked()
            {
                st.color_settings_open = !st.color_settings_open;
                // Remembered at once, OK or Cancel (#4058).
                st.settings.color_settings_open = st.color_settings_open;
                app.settings.new_document.color_settings_open = st.color_settings_open;
            }
            y += 29.0;
            if st.color_settings_open {
                color_settings(ui, st, body, y);
                y += COLOR_ROWS * ROW_PITCH;
            }
            // The bottom row.
            let help = egui::Rect::from_min_size(at(14.0, y), egui::vec2(FIELD_H, FIELD_H));
            if chrome::button_at(ui, help, "?")
                .rich_tip(tr("menu.help.product_help"))
                .clicked()
            {
                app.open_dialog_help();
            }
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(
                    at(46.0, y),
                    egui::vec2(210.0, FIELD_H),
                )),
                |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.checkbox(&mut st.dont_show, tr("newdoc.dont_show"))
                            .rich_tip(crate::ui::tips::keyed("newdoc.dont_show"));
                    });
                },
            );
            if chrome::button_at(ui, field(263.0, y, 100.0), &tr("dialog.ok")).clicked() {
                ok = true;
            }
            if chrome::button_at(ui, field(366.0, y, 100.0), &tr("dialog.cancel")).clicked() {
                *close = true;
            }
            if crate::ui::dialogs::enter_pressed(ui) && st.saving_preset.is_none() {
                ok = true;
            }
        },
    );
    if x_closed {
        *close = true;
    }
    crate::app::set_pixel_dpi(outer_dpi);
    if ok {
        *close = true;
        create(app, st);
        app.save_settings();
    }
}

/// OK: open the drawing and keep the settings for next time (the caller
/// writes them to disk).
pub fn create(app: &mut App, st: &NewDocState) {
    let name = if st.name.trim().is_empty() {
        app.peek_untitled_name()
    } else {
        st.name.trim().to_string()
    };
    let mut doc = st.settings.build(name);
    // A CMYK profile installed here goes with the drawing, so its colours
    // show through it (a built-in name only names the formulas).
    let found = st.found.clone().unwrap_or_else(|| {
        if st.settings.cmyk_profile == NewDocSettings::default().cmyk_profile {
            Vec::new()
        } else {
            crate::color_policy::system_profiles()
        }
    });
    doc.cmyk_profile = cmyk_profile_file(&st.settings.cmyk_profile, &found);
    app.settings.document_defaults.apply(&mut doc);
    crate::styles::start_with_library(&mut doc, &app.settings.object_style_library);
    if st.editor == crate::app::EditorKind::Bitmap {
        let (key, value) = crate::documents::BITMAP_EDITOR_DATA;
        doc.data.push((key.into(), value.into()));
        if st.bitmap_white_background {
            doc = with_bitmap_backgrounds(doc, app.settings.default_dpi);
        }
    }
    // The name shown was the next Untitled-N: use it up.
    app.untitled_counter += 1;
    app.open_document(doc, None);
    app.units = Units::from_id(&st.settings.values.units);
    app.settings.new_document = st.settings.clone();
    if st.dont_show {
        app.settings.show_new_document_dialog = false;
    }
}

fn with_bitmap_backgrounds(doc: Document, default_dpi: f64) -> Document {
    let Some(page) = doc.pages.first() else {
        return doc;
    };
    // The new document dialog creates all pages at the same size.
    let rect = Rect::from_origin_size((0.0, 0.0), page.size);
    let dpi = if doc.metadata.resolution_dpi > 0.0 {
        doc.metadata.resolution_dpi
    } else {
        default_dpi.max(1.0)
    };
    let (width_px, height_px, _) = crate::bitmap_paint_bounds::resolution(rect, dpi);
    // Share one PNG across the pages and their cached renders.
    let white = image::RgbaImage::from_pixel(width_px, height_px, image::Rgba([255; 4]));
    let Some(png) = crate::bitmap_fx::encode(&white).map(SharedBytes::from) else {
        log::warn!("Could not encode the new bitmap document background");
        return doc;
    };
    let layers: Vec<_> = doc
        .pages
        .iter()
        .filter_map(|page| page.layers.first().map(|layer| layer.id))
        .collect();
    let name = tr("pixel.layer.background");
    let mut engine = Engine::new(doc);
    let commands: Vec<_> = layers
        .into_iter()
        .map(|layer| {
            let mut shape = Shape::new(
                engine.new_shape_id(),
                ShapeKind::Bitmap {
                    rect,
                    width_px,
                    height_px,
                    png: png.clone(),
                    fx: None,
                },
            );
            shape.stroke = None;
            shape.name = Some(name.clone());
            crate::bitmap_layer_locks::mark_background(&mut shape);
            Command::AddShape { layer, shape }
        })
        .collect();
    if let Err(error) = engine.run_batch("Create Object", &commands) {
        log::warn!("Could not add the new bitmap document background: {error}");
    }
    // Seed the document before opening its tab, without an undo step.
    engine.document().clone()
}

fn preset_row(ui: &mut Ui, st: &mut NewDocState, rect: egui::Rect, menu_at: egui::Pos2) {
    let current = st.settings.preset_label(&st.settings.preset);
    let mut chosen = None;
    let combo_rect = rect;
    crate::ui::chrome::combo(ui, "newdoc_preset", rect, current, |ui| {
        for d in Destination::ALL {
            if ui
                .selectable_label(st.settings.preset == d.id(), d.label())
                .clicked()
            {
                chosen = Some(d.id().to_string());
            }
        }
        for p in &st.settings.saved_presets {
            if ui
                .selectable_label(st.settings.preset == p.name, &p.name)
                .clicked()
            {
                chosen = Some(p.name.clone());
            }
        }
        ui.add_enabled(
            false,
            crate::ui::btn_icons::Ib::selectable(st.settings.preset == CUSTOM, "newdoc.preset_custom"),
        );
    });
    if let Some(name) = chosen {
        st.apply_preset(&name);
    }
    tip(
        ui,
        combo_rect,
        "newdoc_preset",
        &crate::ui::tips::keyed("newdoc.preset"),
    );
    // The preset menu: three bold dots.
    let r = egui::Rect::from_min_size(menu_at, egui::vec2(24.0, crate::ui::chrome::FIELD_H));
    let resp = ui
        .interact(r, egui::Id::new("newdoc_preset_menu"), egui::Sense::click())
        .rich_tip(crate::ui::tips::keyed("newdoc.preset_menu"));
    if resp.hovered() {
        ui.painter()
            .rect_filled(r, 0.0, crate::theme::Tokens::tool_hover());
    }
    for i in -1..=1 {
        ui.painter().circle_filled(
            r.center() + egui::vec2(i as f32 * 6.0, 0.0),
            2.0,
            egui::Color32::from_gray(40),
        );
    }
    egui::Popup::menu(&resp)
        .id(egui::Id::new("newdoc_preset_menu_popup"))
        .style(crate::ui::menus::menu_popup_style)
        .show(|ui| {
            crate::ui::menus::body(ui, |ui| {
                if crate::ui::menus::item(ui, "newdoc.save_preset", "", true) {
                    st.saving_preset = Some(String::new());
                }
                let saved = st
                    .settings
                    .saved_presets
                    .iter()
                    .any(|p| p.name == st.settings.preset);
                if crate::ui::menus::item(ui, "newdoc.delete_preset", "", saved) {
                    let name = st.settings.preset.clone();
                    st.settings.saved_presets.retain(|p| p.name != name);
                    st.settings.preset = CUSTOM.into();
                }
            })
        });
}

fn dimensions(
    ui: &mut Ui,
    st: &mut NewDocState,
    body: egui::Rect,
    top: f32,
    saved: &[crate::settings::PageSizePreset],
) {
    use crate::ui::chrome::{self, FIELD_H, ROW_PITCH};
    let units = st.units();
    let at = |x: f32, y: f32| body.min + egui::vec2(x, y);
    let field =
        |x: f32, y: f32, w: f32| egui::Rect::from_min_size(at(x, y), egui::vec2(w, FIELD_H));
    let label = |ui: &mut Ui, y: f32, key: &str| {
        chrome::label_right(ui, body.left() + LABEL_RIGHT, at(0.0, y + 14.0).y, &tr(key));
    };
    let mut y = top;
    // Page size.
    label(ui, y, "newdoc.page_size");
    let mut pick = None;
    let shown = if st.settings.values.page_size == CUSTOM {
        tr("newdoc.preset_custom")
    } else {
        st.settings.values.page_size.clone()
    };
    chrome::combo(
        ui,
        "newdoc_page_size",
        field(FIELD_X, y, WIDE),
        shown,
        |ui| {
            pick = crate::ui::dialogs::paper_preset_menu(ui, &st.settings.values.page_size, saved);
        },
    );
    if let Some((n, s)) = pick {
        st.set_page_size(&n, s);
    }
    tip(
        ui,
        field(FIELD_X, y, WIDE),
        "newdoc_page_size",
        &crate::ui::tips::keyed("newdoc.page_size"),
    );
    y += ROW_PITCH;
    // The dialog opens with Width taking the keyboard, and Tab goes from
    // Width straight to Height (Shift+Tab back), past the units, so a
    // page size is typed without the mouse (#3886).
    let (width_box, height_box) = (
        chrome::number_edit_id("newdoc_width"),
        chrome::number_edit_id("newdoc_height"),
    );
    // Asked for until it holds: a window's first frame only measures it.
    if st.focus_width {
        if ui.memory(|m| m.has_focus(width_box)) {
            st.focus_width = false;
        } else {
            ui.memory_mut(|m| m.request_focus(width_box));
        }
    }
    // The key's own modifiers, as egui moves the focus by them.
    let (tab, shift_tab) = ui.input(|i| {
        i.events.iter().fold((false, false), |(t, st), e| match e {
            egui::Event::Key {
                key: egui::Key::Tab,
                pressed: true,
                modifiers,
                ..
            } => (t || !modifiers.any(), st || modifiers.shift_only()),
            _ => (t, st),
        })
    });
    ui.memory_mut(|m| {
        let to = if tab && m.has_focus(width_box) {
            Some(height_box)
        } else if shift_tab && m.has_focus(height_box) {
            Some(width_box)
        } else {
            None
        };
        if let Some(to) = to {
            m.move_focus(egui::FocusDirection::None);
            m.request_focus(to);
        }
    });
    // Width and the units.
    label(ui, y, "newdoc.width");
    if length(
        ui,
        "newdoc_width",
        field(FIELD_X, y, NUMBER_W),
        &mut st.settings.values.width_mm,
        units,
    ) {
        st.match_page_size(saved);
    }
    tip(
        ui,
        field(FIELD_X, y, NUMBER_W),
        "newdoc_width",
        &crate::ui::tips::keyed("newdoc.width"),
    );
    let mut u = units;
    chrome::combo(
        ui,
        "newdoc_units",
        field(300.0, y, 123.0),
        u.label(),
        |ui| {
            for x in Units::ALL {
                ui.selectable_value(&mut u, x, x.label());
            }
        },
    );
    tip(
        ui,
        field(300.0, y, 123.0),
        "newdoc_units",
        &crate::ui::tips::keyed("newdoc.units"),
    );
    if u != units {
        st.settings.values.units = u.id().into();
        st.settings.refresh_preset();
    }
    y += ROW_PITCH;
    // Height.
    label(ui, y, "newdoc.height");
    if length(
        ui,
        "newdoc_height",
        field(FIELD_X, y, NUMBER_W),
        &mut st.settings.values.height_mm,
        units,
    ) {
        st.match_page_size(saved);
    }
    tip(
        ui,
        field(FIELD_X, y, NUMBER_W),
        "newdoc_height",
        &crate::ui::tips::keyed("newdoc.height"),
    );
    y += ROW_PITCH;
    // Orientation.
    label(ui, y, "newdoc.orientation");
    let v = &mut st.settings.values;
    let landscape = v.width_mm > v.height_mm;
    if orientation_button(ui, field(FIELD_X, y, FIELD_H), false, !landscape)
        .rich_tip(tr("dialog.portrait"))
        .clicked()
        && landscape
    {
        std::mem::swap(&mut v.width_mm, &mut v.height_mm);
        st.settings.refresh_preset();
    }
    let v = &mut st.settings.values;
    if orientation_button(ui, field(FIELD_X + 33.0, y, FIELD_H), true, landscape)
        .rich_tip(tr("dialog.landscape"))
        .clicked()
        && !landscape
    {
        std::mem::swap(&mut v.width_mm, &mut v.height_mm);
        st.settings.refresh_preset();
    }
    y += ROW_PITCH;
    // Resolution: a list of the usual ones that also takes a typed value.
    label(ui, y, "newdoc.resolution");
    let v = &mut st.settings.values;
    let mut dpi = v.dpi;
    if let Some(d) = chrome::number_field(
        ui,
        "newdoc_dpi",
        field(FIELD_X, y, NUMBER_W - 22.0),
        dpi,
        0,
        "",
        36.0..=10000.0,
    ) {
        dpi = d;
    }
    chrome::combo(
        ui,
        "newdoc_dpi_list",
        field(FIELD_X + NUMBER_W - 23.0, y, 23.0),
        "",
        |ui| {
            for r in RESOLUTIONS {
                ui.selectable_value(&mut dpi, r, format!("{}", r as i64));
            }
        },
    );
    tip(
        ui,
        field(FIELD_X, y, NUMBER_W),
        "newdoc_dpi",
        &crate::ui::tips::keyed("newdoc.resolution"),
    );
    chrome::label_at(
        ui,
        at(FIELD_X + NUMBER_W + 6.0, y + 14.0),
        &tr("newdoc.dpi"),
    );
    if dpi != v.dpi && dpi > 0.0 {
        // In pixels the page keeps its pixel size at the new resolution.
        if units == Units::Pixels {
            v.width_mm *= v.dpi / dpi;
            v.height_mm *= v.dpi / dpi;
        }
        v.dpi = dpi;
        crate::app::set_pixel_dpi(dpi);
        st.settings.refresh_preset();
    }
}

/// The file of the CMYK profile `name` when it is installed here.
fn cmyk_profile_file(
    name: &str,
    found: &[FoundProfile],
) -> Option<tracedraw_core::DocumentProfile> {
    let p = found
        .iter()
        .find(|p| p.space == Space::Cmyk && p.name == name)?;
    let data = crate::files::read(std::path::Path::new(&p.path)).ok()?;
    tracedraw_core::icc::Profile::parse(&data).ok()?;
    Some(tracedraw_core::DocumentProfile::new(name.to_string(), data))
}

/// The choices of a profile list: the current one, the built-in ones,
/// then those of `space` installed on this computer.
fn profile_choices(
    current: &str,
    builtin: &[&str],
    found: &[FoundProfile],
    space: Space,
) -> Vec<String> {
    std::iter::once(current)
        .chain(builtin.iter().copied())
        .chain(
            found
                .iter()
                .filter(|p| p.space == space)
                .map(|p| p.name.as_str()),
        )
        .map(String::from)
        .collect()
}

fn color_settings(ui: &mut Ui, st: &mut NewDocState, body: egui::Rect, top: f32) {
    use crate::ui::chrome::{self, FIELD_H, ROW_PITCH};
    let at = |x: f32, y: f32| body.min + egui::vec2(x, y);
    let found = st
        .found
        .get_or_insert_with(crate::color_policy::system_profiles);
    let s = &mut st.settings;
    let rgb = profile_choices(&s.rgb_profile, &["sRGB IEC61966-2.1"], found, Space::Rgb);
    let cmyk = profile_choices(
        &s.cmyk_profile,
        &["Generic CMYK (open)"],
        found,
        Space::Cmyk,
    );
    let gray = profile_choices(&s.gray_profile, &GRAY_PROFILES, found, Space::Gray);
    let intents = INTENTS.map(String::from);
    let rows: [(&str, &str, &mut String, &[String]); 4] = [
        ("newdoc_rgb", "newdoc.rgb_profile", &mut s.rgb_profile, &rgb),
        (
            "newdoc_cmyk",
            "newdoc.cmyk_profile",
            &mut s.cmyk_profile,
            &cmyk,
        ),
        (
            "newdoc_gray",
            "newdoc.gray_profile",
            &mut s.gray_profile,
            &gray,
        ),
        ("newdoc_intent", "newdoc.intent", &mut s.intent, &intents),
    ];
    for (i, (id, key, value, options)) in rows.into_iter().enumerate() {
        let y = top + i as f32 * ROW_PITCH;
        chrome::label_right(ui, body.left() + LABEL_RIGHT, at(0.0, y + 14.0).y, &tr(key));
        let rect = egui::Rect::from_min_size(at(FIELD_X, y), egui::vec2(WIDE, FIELD_H));
        chrome::combo(ui, id, rect, value.clone(), |ui| {
            let mut seen: Vec<&String> = Vec::new();
            for o in options {
                if seen.contains(&o) {
                    continue;
                }
                seen.push(o);
                ui.selectable_value(value, o.clone(), o);
            }
        });
        tip(ui, rect, id, &crate::ui::tips::keyed(key));
    }
}

/// The tip over a field drawn at `rect` (its box, arrows and list).
fn tip(ui: &mut Ui, rect: egui::Rect, id: &str, tip: &str) {
    crate::ui::tips::cover(ui, rect, egui::Id::new((id, "tip")), tip);
}

/// A length field in the drawing units with its spin arrows; true when
/// edited.
fn length(ui: &mut Ui, id: &str, rect: egui::Rect, mm: &mut f64, units: Units) -> bool {
    let v = units.from_mm(*mm);
    let decimals = if units == Units::Pixels { 0 } else { 1 };
    let step = if units == Units::Pixels { 1.0 } else { 0.1 };
    match crate::ui::chrome::spin_field(
        ui,
        id,
        rect,
        v,
        decimals,
        units.short(),
        step,
        0.001..=1.0e7,
    ) {
        Some(nv) => {
            *mm = units.to_mm(nv).max(0.01);
            true
        }
        None => false,
    }
}

/// Portrait or landscape button: a small page outline, framed when it is
/// the page's orientation.
fn orientation_button(
    ui: &mut Ui,
    rect: egui::Rect,
    landscape: bool,
    selected: bool,
) -> egui::Response {
    let id = egui::Id::new(("newdoc_orientation", landscape));
    let resp = ui.interact(rect, id, egui::Sense::click());
    let painter = ui.painter();
    if let Some((fill, stroke)) = Tokens::icon_button(resp.hovered(), selected) {
        painter.rect(rect, 0.0, fill, stroke, egui::StrokeKind::Inside);
    }
    let size = if landscape {
        egui::vec2(16.0, 12.0)
    } else {
        egui::vec2(10.0, 16.0)
    };
    let page = egui::Rect::from_center_size(rect.center(), size);
    painter.rect_stroke(
        page,
        0.0,
        egui::Stroke::new(1.0, Tokens::icon()),
        egui::StrokeKind::Inside,
    );
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_document_orientation_icons_follow_the_theme() {
        use crate::theme::{set_theme, Theme};

        for theme in [Theme::Light, Theme::Dark] {
            set_theme(theme);
            let ctx = Context::default();
            let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
                let rect = egui::Rect::from_min_size(ui.max_rect().min, egui::Vec2::splat(28.0));
                orientation_button(ui, rect, false, true);
                orientation_button(ui, rect.translate(egui::vec2(33.0, 0.0)), true, false);
            });
            frame.textures_delta.clear();
            let outlines: Vec<_> = frame
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Rect(rect)
                        if rect.fill == egui::Color32::TRANSPARENT
                            && rect.stroke.color == Tokens::icon() =>
                    {
                        Some(rect.rect.size())
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(outlines, [egui::vec2(10.0, 16.0), egui::vec2(16.0, 12.0)]);
        }
    }

    #[test]
    fn bitmap_new_document_editor_and_background_controls_have_tips() {
        use crate::ui::tips;

        let mut app = App::headless();
        let mut st = NewDocState::from_settings(&NewDocSettings::default(), "Untitled".into());
        st.editor = crate::app::EditorKind::Bitmap;
        for language in ["en", "zh-CN"] {
            crate::i18n::with_thread_language(language, || {
                let ctx = crate::theme::ui_context();
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1400.0, 900.0),
                    )),
                    ..Default::default()
                };
                let mut close = false;
                tips::start_recording();
                let mut out = ctx.run_ui(input, |ui| {
                    new_document_dialog(&mut app, &ui.ctx().clone(), &mut st, &mut close)
                });
                out.textures_delta.clear();
                let recorded = tips::recorded();
                for key in [
                    "newdoc.vector_editor",
                    "newdoc.bitmap_editor",
                    "fxo.transparent",
                    "fxo.white",
                ] {
                    assert!(recorded.contains(&tr(key)), "missing {key} in {language}");
                }
            });
        }
    }

    /// Color settings opens as it was left, and the choice survives the
    /// settings file (#4058).
    #[test]
    fn color_settings_open_is_remembered() {
        let st = NewDocState::from_settings(&NewDocSettings::default(), "A".into());
        assert!(!st.color_settings_open);
        let saved = NewDocSettings {
            color_settings_open: true,
            ..NewDocSettings::default()
        };
        let back: NewDocSettings =
            serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        let st = NewDocState::from_settings(&back, "B".into());
        assert!(st.color_settings_open);
    }

    /// The dialog opens with Width taking the keyboard, its number
    /// selected; Tab goes straight to Height, its number selected too,
    /// so a page size is typed without the mouse (#3886).
    #[test]
    fn tab_goes_from_width_straight_to_height() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        let mut st = NewDocState::from_settings(&NewDocSettings::default(), "Untitled".into());
        st.settings.values.units = Units::Millimeters.id().into();
        let mut close = false;
        let tab = |modifiers| egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let mut frame = |app: &mut App, st: &mut NewDocState, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 900.0),
                )),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                new_document_dialog(app, &ui.ctx().clone(), st, &mut close)
            });
            out.textures_delta.clear();
        };
        let width_box = crate::ui::chrome::number_edit_id("newdoc_width");
        let height_box = crate::ui::chrome::number_edit_id("newdoc_height");
        frame(&mut app, &mut st, Vec::new());
        frame(&mut app, &mut st, Vec::new());
        assert!(
            ctx.memory(|m| m.has_focus(width_box)),
            "Width has the keyboard"
        );
        frame(&mut app, &mut st, vec![egui::Event::Text("200".into())]);
        frame(&mut app, &mut st, vec![tab(egui::Modifiers::NONE)]);
        frame(&mut app, &mut st, Vec::new());
        assert!(ctx.memory(|m| m.has_focus(height_box)), "one Tab: Height");
        let width = st.settings.values.width_mm;
        assert!((width - 200.0).abs() < 1e-6, "{width}");
        frame(&mut app, &mut st, vec![egui::Event::Text("400".into())]);
        frame(&mut app, &mut st, vec![tab(egui::Modifiers::SHIFT)]);
        frame(&mut app, &mut st, Vec::new());
        assert!(
            ctx.memory(|m| m.has_focus(width_box)),
            "Shift+Tab: back to Width"
        );
        let height = st.settings.values.height_mm;
        assert!((height - 400.0).abs() < 1e-6, "{height}");
    }

    #[test]
    fn build_makes_the_pages_size_resolution_and_colour_mode() {
        let mut s = NewDocSettings {
            pages: 3,
            ..Default::default()
        };
        s.values.rgb = true;
        s.values.dpi = 150.0;
        let doc = s.build("Poster".into());
        assert_eq!(doc.title, "Poster");
        assert_eq!(doc.pages.len(), 3);
        assert!((doc.pages[2].size.width - 210.0).abs() < 1e-9);
        assert_eq!(doc.metadata.resolution_dpi, 150.0);
        assert_eq!(
            doc.metadata.primary_color_mode,
            tracedraw_core::document::PrimaryColorMode::Rgb
        );
    }

    #[test]
    fn the_profile_lists_offer_the_installed_profiles() {
        // #1033: profiles installed here are listed by their colour space.
        let found = vec![
            FoundProfile {
                name: "Coated FOGRA39".into(),
                path: "fogra39.icc".into(),
                space: Space::Cmyk,
            },
            FoundProfile {
                name: "Adobe RGB (1998)".into(),
                path: "adobergb.icc".into(),
                space: Space::Rgb,
            },
        ];
        let cmyk = profile_choices(
            "Generic CMYK (open)",
            &["Generic CMYK (open)"],
            &found,
            Space::Cmyk,
        );
        assert!(cmyk.iter().any(|n| n == "Coated FOGRA39"), "{cmyk:?}");
        assert!(!cmyk.iter().any(|n| n == "Adobe RGB (1998)"), "{cmyk:?}");
        let rgb = profile_choices(
            "sRGB IEC61966-2.1",
            &["sRGB IEC61966-2.1"],
            &found,
            Space::Rgb,
        );
        assert!(rgb.iter().any(|n| n == "Adobe RGB (1998)"), "{rgb:?}");
        // A profile that is not installed carries no file.
        assert!(cmyk_profile_file("Coated FOGRA39", &[]).is_none());
    }

    #[test]
    fn build_names_the_chosen_profiles() {
        let s = NewDocSettings {
            gray_profile: "Gray Gamma 2.2".into(),
            ..Default::default()
        };
        let doc = s.build("U".into());
        assert_eq!(doc.metadata.gray_profile, "Gray Gamma 2.2");
        assert_eq!(doc.metadata.cmyk_profile, "Generic CMYK (open)");
    }

    #[test]
    fn editing_a_value_turns_the_preset_into_custom() {
        let mut st = NewDocState::from_settings(&NewDocSettings::default(), "Untitled-1".into());
        assert_eq!(st.settings.preset, "default");
        st.settings.values.dpi = 600.0;
        st.settings.refresh_preset();
        assert_eq!(st.settings.preset, CUSTOM);
        st.apply_preset("web");
        assert_eq!(st.settings.values.units, "px");
        assert!(st.settings.values.rgb);
        assert_eq!(st.settings.values.dpi, 72.0);
        st.settings.refresh_preset();
        assert_eq!(st.settings.preset, "web");
    }

    #[test]
    fn page_sizes_keep_the_orientation_and_typed_sizes_find_their_name() {
        let mut st = NewDocState::from_settings(&NewDocSettings::default(), "U".into());
        let v = &mut st.settings.values;
        std::mem::swap(&mut v.width_mm, &mut v.height_mm);
        st.set_page_size("A3", tracedraw_core::document::paper::A3);
        assert!((st.settings.values.width_mm - 420.0).abs() < 1e-9);
        st.settings.values.width_mm = 279.4;
        st.settings.values.height_mm = 215.9;
        st.match_page_size(&[]);
        assert_eq!(st.settings.values.page_size, "Letter");
        st.settings.values.width_mm = 100.0;
        st.match_page_size(&[]);
        assert_eq!(st.settings.values.page_size, CUSTOM);
    }

    #[test]
    fn ok_opens_a_new_tab_and_remembers_the_settings() {
        let mut app = App::headless();
        let before = app.docs.len();
        let mut st =
            NewDocState::from_settings(&app.settings.new_document, app.peek_untitled_name());
        st.apply_preset("web");
        st.dont_show = true;
        create(&mut app, &st);
        assert_eq!(app.docs.len(), before + 1);
        assert_eq!(app.units, Units::Pixels);
        assert_eq!(app.settings.new_document.preset, "web");
        assert!(!app.settings.show_new_document_dialog);
        // With the dialog off, New uses the remembered settings at once.
        app.request_new_document();
        assert_eq!(app.docs.len(), before + 2);
        assert!((app.page_size().width - 1920.0 * 25.4 / 72.0).abs() < 1e-6);
    }

    #[test]
    fn new_canvas_defaults_to_the_vector_editor() {
        let mut app = App::headless();
        let state = NewDocState::from_settings(
            &app.settings.new_document,
            app.peek_untitled_name(),
        );
        assert_eq!(state.editor, crate::app::EditorKind::Vector);
        create(&mut app, &state);
        assert!(app.doc().all_layers().all(|layer| layer.shapes.is_empty()));
    }

    #[test]
    fn transparent_bitmap_canvas_opens_the_standalone_editor_in_a_new_tab() {
        let mut app = App::headless();
        let before = app.docs.len();
        let mut state = NewDocState::from_settings(
            &app.settings.new_document,
            app.peek_untitled_name(),
        );
        state.editor = crate::app::EditorKind::Bitmap;
        state.bitmap_white_background = false;
        create(&mut app, &state);
        assert_eq!(app.docs.len(), before + 1);
        assert_eq!(app.editor, crate::app::EditorKind::Bitmap);
        assert!(app
            .pixel_edit
            .as_ref()
            .is_some_and(|pe| pe.tool == crate::pixel_edit::PixelTool::Move));
        assert!(app.bitmap_object_mode());
        assert_eq!(app.tool, crate::tools::Tool::Pick);
        assert!(app.selection.is_empty());
        assert_eq!(app.pick_at(app.page_rect().center()), None);
        assert!(app.engine.undo_label().is_none());
        assert!(!app.engine.is_dirty());
        assert!(app.doc().all_layers().all(|layer| layer.shapes.is_empty()));
        assert_eq!(app.hit_test_to_read(app.page_rect().center()), None);
    }

    #[test]
    fn new_bitmap_pages_share_default_white_background_pixels_and_save_their_locks() {
        use crate::bitmap_layer_locks::{self as locks, Lock};

        let mut app = App::headless();
        let mut state = NewDocState::from_settings(&app.settings.new_document, "Layers".into());
        state.editor = crate::app::EditorKind::Bitmap;
        state.settings.pages = 3;
        state.settings.values.width_mm = 20.0;
        state.settings.values.height_mm = 30.0;
        state.settings.values.dpi = 254.0;
        create(&mut app, &state);
        let (ids, pngs): (Vec<_>, Vec<_>) = app
            .doc()
            .pages
            .iter()
            .map(|page| {
                let shapes: Vec<_> = page.layers.iter().flat_map(|layer| &layer.shapes).collect();
                let [background] = shapes.as_slice() else {
                    panic!("one initial background per page");
                };
                assert_eq!(
                    background.name.as_deref(),
                    Some(tr("pixel.layer.background").as_str())
                );
                assert!(locks::is_background(background));
                assert!(locks::is_set(background, Lock::Position));
                assert!(locks::is_set(background, Lock::Transparency));
                assert!(!locks::is_set(background, Lock::Pixels));
                let ShapeKind::Bitmap {
                    rect,
                    width_px,
                    height_px,
                    png,
                    ..
                } = &background.kind
                else {
                    panic!("background contains pixels");
                };
                assert_eq!(*rect, Rect::from_origin_size((0.0, 0.0), page.size));
                assert_eq!((*width_px, *height_px), (200, 300));
                (background.id, png.clone())
            })
            .unzip();
        assert_eq!(ids.len(), 3);
        assert_eq!(app.pick_at(app.page_rect().center()), None);
        assert_eq!(app.hit_test_to_read(app.page_rect().center()), Some(ids[0]));
        assert!(pngs
            .windows(2)
            .all(|pair| SharedBytes::ptr_eq(&pair[0], &pair[1])));
        let pixels = crate::bitmap_fx::decode(&pngs[0]).expect("white background pixels");
        assert_eq!(pixels.dimensions(), (200, 300));
        assert!(pixels.pixels().all(|pixel| pixel.0 == [255; 4]));

        let mut bytes = Vec::new();
        app.doc()
            .write_tdraw_version(&mut bytes, tracedraw_core::document::TDRAW_FORMAT_VERSION)
            .expect("save a new bitmap document");
        app.open_document(
            Document::from_tdraw_bytes(&bytes).expect("load background layers"),
            None,
        );
        assert_eq!(
            app.doc()
                .all_layers()
                .flat_map(|layer| &layer.shapes)
                .count(),
            3
        );
        for id in ids {
            let background = app.doc().find_shape(id).expect("existing background");
            assert!(locks::is_background(background));
            assert!(locks::is_set(background, Lock::Transparency));
            assert!(locks::is_set(background, Lock::Position));
        }
    }

    #[test]
    fn new_bitmap_background_can_be_painted_and_unlocked_without_moving_the_page() {
        use crate::bitmap_layer_locks::{self as locks, Lock};

        let mut app = App::headless();
        let mut state = NewDocState::from_settings(&app.settings.new_document, "Layers".into());
        state.editor = crate::app::EditorKind::Bitmap;
        state.bitmap_white_background = true;
        state.settings.values.width_mm = 20.0;
        state.settings.values.height_mm = 30.0;
        state.settings.values.dpi = 72.0;
        create(&mut app, &state);
        let id = app.doc().pages[0].layers[0].shapes[0].id;
        app.select(vec![id]);
        app.nudge(tracedraw_core::Vec2::new(3.0, 3.0));
        app.delete_selection();
        let background = app
            .doc()
            .find_shape(id)
            .expect("background cannot be deleted");
        assert_eq!(background.transform, tracedraw_core::Affine::IDENTITY);

        assert!(app.open_bitmap_pixel_target(id));
        let edit = app.pixel_edit.as_mut().expect("background can be painted");
        assert!(edit.apply(false, |pixels| {
            pixels.img.put_pixel(1, 1, image::Rgba([81, 90, 72, 40]));
            Some([1, 1, 2, 2])
        }));
        assert_eq!(edit.pi.img.get_pixel(1, 1).0, [81, 90, 72, 255]);
        app.finish_bitmap_workspace_edit();
        assert_eq!(app.pick_at(app.page_rect().center()), None);
        assert!(locks::unlock_background(&mut app, id));
        let shape = app.doc().find_shape(id).expect("unlocked layer");
        assert!(!locks::is_background(shape));
        assert!(!locks::is_set(shape, Lock::Position));
        assert!(!locks::is_set(shape, Lock::Transparency));
        assert_eq!(app.pick_at(app.page_rect().center()), Some(id));
        app.undo();
        assert!(app.doc().find_shape(id).is_some_and(locks::is_background));
    }

    #[test]
    fn bitmap_background_copies_are_ordinary_layers() {
        use crate::bitmap_layer_locks::{self as locks, Lock};
        use crate::ui::pixel_cmds::PixelCmd;

        let mut app = App::headless();
        let mut state = NewDocState::from_settings(&app.settings.new_document, "Layers".into());
        state.editor = crate::app::EditorKind::Bitmap;
        state.bitmap_white_background = true;
        state.settings.values.width_mm = 20.0;
        state.settings.values.height_mm = 30.0;
        state.settings.values.dpi = 72.0;
        create(&mut app, &state);
        let layer = app.active_layer().expect("page layer");
        let background = app.doc().layer(layer).expect("page layer").shapes[0].id;
        assert!(locks::set(&mut app, background, Lock::Pixels, true));
        app.select(vec![background]);
        assert!(PixelCmd::LayerDuplicate.enabled(&app));
        assert!(!PixelCmd::LayerDelete.enabled(&app));
        PixelCmd::LayerDuplicate.run(&mut app);
        let [duplicate] = app.selection.as_slice() else {
            panic!("selected duplicate");
        };
        let duplicate = *duplicate;

        app.select(vec![background]);
        app.copy();
        app.paste();
        let [pasted] = app.selection.as_slice() else {
            panic!("selected pasted layer");
        };
        let pasted = *pasted;
        let original = app
            .doc()
            .find_shape(background)
            .expect("original background");
        assert!(locks::is_background(original));
        assert!(locks::is_set(original, Lock::Position));
        assert!(locks::is_set(original, Lock::Transparency));
        assert_eq!(
            app.doc().locate(background).expect("background slot"),
            (layer, 0)
        );
        for (offset, id) in [duplicate, pasted].into_iter().enumerate() {
            let copy = app.doc().find_shape(id).expect("ordinary copy");
            assert_eq!(copy.kind, original.kind);
            assert!(!locks::is_background(copy));
            assert!(!locks::is_set(copy, Lock::Position));
            assert!(!locks::is_set(copy, Lock::Transparency));
            assert!(locks::is_set(copy, Lock::Pixels));
            assert_eq!(
                app.doc().locate(id).expect("copy slot"),
                (layer, offset + 1)
            );
        }
        assert_eq!(app.pick_at(app.page_rect().center()), Some(pasted));
        app.nudge(tracedraw_core::Vec2::new(2.0, 1.0));
        let moved = app.doc().find_shape(pasted).expect("moved pasted layer");
        assert_eq!(
            moved.transform,
            tracedraw_core::Affine::translate((2.0, 1.0))
        );

        assert!(locks::set(&mut app, duplicate, Lock::Position, true));
        assert!(locks::set(&mut app, duplicate, Lock::Transparency, true));
        app.select(vec![duplicate]);
        app.copy();
        app.paste();
        let ordinary = app
            .doc()
            .find_shape(app.selection[0])
            .expect("ordinary layer copy");
        assert!(locks::is_set(ordinary, Lock::Position));
        assert!(locks::is_set(ordinary, Lock::Transparency));
    }

    #[test]
    fn switching_tabs_restores_the_bitmap_editor_mode() {
        let mut app = App::headless();
        let vector = app.active_doc;
        let mut state = NewDocState::from_settings(
            &app.settings.new_document,
            app.peek_untitled_name(),
        );
        state.editor = crate::app::EditorKind::Bitmap;
        create(&mut app, &state);
        let bitmap = app.active_doc;
        app.switch_document(vector);
        assert_eq!(app.editor, crate::app::EditorKind::Vector);
        assert!(app.pixel_edit.is_none());
        app.switch_document(bitmap);
        assert_eq!(app.editor, crate::app::EditorKind::Bitmap);
        assert!(app.pixel_edit.is_some());
    }
}
