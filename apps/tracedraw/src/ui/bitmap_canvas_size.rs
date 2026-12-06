//! Page Size dialog for the standalone bitmap workspace.

use egui::{Context, Ui};
use tracedraw_core::{BitmapCanvasAnchor, BitmapCanvasExtension, Color, Command, PageId, Size};

use crate::{
    app::{App, EditorKind, Units},
    bitmap_layer_locks,
    i18n::tr,
};

use super::{
    bitmap_size_fields::{bytes_readout, pixel_dimension},
    chrome, dialogs,
    field::NumField,
};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CanvasSizeRequest {
    pub(crate) size_mm: Size,
    pub(crate) anchor: BitmapCanvasAnchor,
    pub(crate) extension: Option<BitmapCanvasExtension>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SizeUnit {
    Measure(Units),
    Percent,
}

impl SizeUnit {
    fn label(self) -> String {
        match self {
            Self::Measure(unit) => unit.label(),
            Self::Percent => tr("bitmap.size.percent"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Dimension {
    original: f64,
    proposed: f64,
}

impl Dimension {
    fn new(mm: f64) -> Self {
        Self {
            original: mm,
            proposed: mm,
        }
    }

    fn origin(self, relative: bool) -> f64 {
        if relative {
            self.original
        } else {
            0.0
        }
    }

    fn scale(self, unit: SizeUnit, dpi: f64) -> f64 {
        match unit {
            SizeUnit::Measure(Units::Pixels) => mm_per_pixel(dpi),
            SizeUnit::Measure(unit) => unit.mm(),
            SizeUnit::Percent => self.original / 100.0,
        }
    }

    fn value(self, unit: SizeUnit, dpi: f64, relative: bool) -> f64 {
        let value = (self.proposed - self.origin(relative)) / self.scale(unit, dpi);
        if unit == SizeUnit::Measure(Units::Pixels) {
            if relative {
                value.round()
            } else {
                value.round().max(1.0)
            }
        } else {
            value
        }
    }

    fn set_value(&mut self, value: f64, unit: SizeUnit, dpi: f64, relative: bool) {
        let scale = self.scale(unit, dpi);
        let (value, minimum) = if unit == SizeUnit::Measure(Units::Pixels) {
            (value.round(), scale)
        } else {
            (value, 0.000_1)
        };
        if relative && value == 0.0 {
            self.proposed = self.original;
            return;
        }
        let mm = scale.mul_add(value, self.origin(relative)).max(minimum);
        if mm.is_finite() {
            self.proposed = mm;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Extension {
    Foreground,
    Background,
    White,
    Black,
    Gray,
    Custom,
    Transparent,
}

impl Extension {
    const ALL: [Self; 7] = [
        Self::Foreground,
        Self::Background,
        Self::White,
        Self::Black,
        Self::Gray,
        Self::Custom,
        Self::Transparent,
    ];

    fn label(self) -> String {
        tr(match self {
            Self::Foreground => "docker.foreground",
            Self::Background => "docker.background",
            Self::White => "fxo.white",
            Self::Black => "fxo.black",
            Self::Gray => "fxo.gray",
            Self::Custom => "fxo.other",
            Self::Transparent => "fxo.transparent",
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CanvasSize {
    width: Dimension,
    height: Dimension,
    dpi: f64,
    unit: SizeUnit,
    relative: bool,
    anchor: BitmapCanvasAnchor,
    extension: Extension,
    swatches: Option<[Color; 2]>,
    custom: [u8; 3],
    field_scope: Option<u64>,
}

impl CanvasSize {
    pub(crate) fn new(page: Size, dpi: f64) -> Self {
        Self {
            width: Dimension::new(page.width),
            height: Dimension::new(page.height),
            dpi,
            unit: SizeUnit::Measure(Units::Pixels),
            relative: false,
            anchor: BitmapCanvasAnchor::default(),
            extension: Extension::Transparent,
            swatches: None,
            custom: [255; 3],
            field_scope: None,
        }
    }

    fn with_background(mut self, swatches: [Color; 2]) -> Self {
        self.swatches = Some(swatches);
        self.extension = Extension::Background;
        self.custom = swatches[1].to_rgb8();
        self
    }

    fn reset(&mut self) {
        let original = Size::new(self.width.original, self.height.original);
        let state = Self::new(original, self.dpi);
        *self = match self.swatches {
            Some(swatches) => state.with_background(swatches),
            None => state,
        };
    }

    fn request(&self) -> CanvasSizeRequest {
        let extension = self.swatches.and_then(|[foreground, background]| {
            let color = match self.extension {
                Extension::Foreground => foreground,
                Extension::Background => background,
                Extension::White => Color::WHITE,
                Extension::Black => Color::BLACK,
                Extension::Gray => Color::rgb8(128, 128, 128),
                Extension::Custom => {
                    let [r, g, b] = self.custom;
                    Color::rgb8(r, g, b)
                }
                Extension::Transparent => return None,
            };
            Some(BitmapCanvasExtension {
                color,
                name: tr("bitmap.page_size.extension_layer"),
            })
        });
        CanvasSizeRequest {
            size_mm: Size::new(self.width.proposed, self.height.proposed),
            anchor: self.anchor,
            extension,
        }
    }

    fn fields(&mut self, ui: &mut Ui) {
        let original_width = pixel_dimension(self.width.original, self.dpi);
        let original_height = pixel_dimension(self.height.original, self.dpi);
        ui.strong(tr("bitmap.page_size.current"));
        egui::Grid::new("bitmap_page_size_original")
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                for (key, value) in [
                    (
                        "dialog.size",
                        bytes_readout(original_width, original_height),
                    ),
                    ("dialog.width", format!("{original_width} px")),
                    ("dialog.height", format!("{original_height} px")),
                ] {
                    field_label(ui, key);
                    ui.label(value);
                    ui.end_row();
                }
            });
        ui.separator();

        let width = pixel_dimension(self.width.proposed, self.dpi);
        let height = pixel_dimension(self.height.proposed, self.dpi);
        ui.horizontal(|ui| {
            ui.strong(tr("bitmap.page_size.new"));
            ui.label(bytes_readout(width, height));
        });
        egui::Grid::new("bitmap_page_size_fields")
            .num_columns(3)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                size_field(
                    ui,
                    "dialog.width",
                    &mut self.width,
                    &mut self.unit,
                    self.dpi,
                    self.relative,
                );
                size_field(
                    ui,
                    "dialog.height",
                    &mut self.height,
                    &mut self.unit,
                    self.dpi,
                    self.relative,
                );

                ui.label("");
                if ui
                    .checkbox(&mut self.relative, tr("bitmap.page_size.relative"))
                    .changed()
                {
                    ui.ctx().request_repaint();
                }
                ui.end_row();

                field_label(ui, "pixel.opt.anchor");
                let shrinks = [
                    self.width.proposed < self.width.original,
                    self.height.proposed < self.height.original,
                ];
                anchor_picker(ui, &mut self.anchor, shrinks);
                ui.end_row();
            });

        ui.add_enabled_ui(self.swatches.is_some(), |ui| {
            ui.horizontal_wrapped(|ui| {
                let label = ui.label(tr("bitmap.page_size.extension_color"));
                egui::ComboBox::from_id_salt("bitmap_page_size_extension")
                    .width(122.0)
                    .selected_text(self.extension.label())
                    .show_ui(ui, |ui| {
                        for choice in Extension::ALL {
                            ui.selectable_value(&mut self.extension, choice, choice.label());
                        }
                    })
                    .response
                    .labelled_by(label.id);
                if self.extension == Extension::Custom {
                    ui.color_edit_button_srgb(&mut self.custom)
                        .labelled_by(label.id);
                }
            });
        });
    }
}

fn mm_per_pixel(dpi: f64) -> f64 {
    Units::Inches.mm() / dpi
}

fn field_label(ui: &mut Ui, key: &str) -> egui::Response {
    ui.add_sized([88.0, 18.0], egui::Label::new(tr(key)))
}

fn size_field(
    ui: &mut Ui,
    key: &str,
    axis: &mut Dimension,
    unit: &mut SizeUnit,
    dpi: f64,
    relative: bool,
) {
    let label = field_label(ui, key);
    let scale = axis.scale(*unit, dpi);
    let origin = axis.origin(relative);
    let mut value = axis.value(*unit, dpi, relative);
    let mut lower = (0.000_1 - origin) / scale;
    let upper = ((f64::from(u32::MAX) * mm_per_pixel(dpi) - origin) / scale).max(value);
    let pixels = *unit == SizeUnit::Measure(Units::Pixels);
    if pixels {
        lower = 1.0 - (origin / scale).round();
    }
    let range = lower.min(value)..=upper;
    let num = NumField::new(&mut value)
        .range(range)
        .width(100.0)
        .max_decimals(8);
    let num = match *unit {
        SizeUnit::Measure(Units::Pixels) => num.fixed_decimals(0),
        SizeUnit::Measure(_) => num.unit_mm(scale),
        SizeUnit::Percent => num,
    };
    if ui.add(num).labelled_by(label.id).changed() {
        axis.set_value(value, *unit, dpi, relative);
        ui.ctx().request_repaint();
    }
    egui::ComboBox::from_id_salt(("bitmap_page_size_unit", key))
        .width(100.0)
        .selected_text(unit.label())
        .show_ui(ui, |ui| {
            for choice in [
                SizeUnit::Measure(Units::Pixels),
                SizeUnit::Percent,
                SizeUnit::Measure(Units::Inches),
                SizeUnit::Measure(Units::Centimeters),
                SizeUnit::Measure(Units::Millimeters),
                SizeUnit::Measure(Units::Points),
                SizeUnit::Measure(Units::Picas),
            ] {
                if ui.selectable_value(unit, choice, choice.label()).changed() {
                    ui.ctx().request_repaint();
                }
            }
        })
        .response
        .labelled_by(label.id);
    ui.end_row();
}

fn anchor_key(anchor: BitmapCanvasAnchor) -> &'static str {
    match anchor {
        BitmapCanvasAnchor::TopLeft => "fxo.top_left",
        BitmapCanvasAnchor::Top => "dialog.pos_top_center",
        BitmapCanvasAnchor::TopRight => "fxo.top_right",
        BitmapCanvasAnchor::Left => "dialog.captions_left",
        BitmapCanvasAnchor::Center => "snap.center",
        BitmapCanvasAnchor::Right => "dialog.captions_right",
        BitmapCanvasAnchor::BottomLeft => "fxo.bottom_left",
        BitmapCanvasAnchor::Bottom => "dialog.pos_bottom_center",
        BitmapCanvasAnchor::BottomRight => "fxo.bottom_right",
    }
}

fn anchor_picker(ui: &mut Ui, anchor: &mut BitmapCanvasAnchor, shrinks: [bool; 2]) {
    let selected = *anchor;
    let index_of = |choice| {
        BitmapCanvasAnchor::ALL
            .iter()
            .position(|&cell| cell == choice)
            .unwrap_or(4)
    };
    let cell = |index| egui::vec2((index % 3) as f32, (index / 3) as f32);
    let origin = cell(index_of(selected));
    let [dx, dy] = shrinks.map(|shrinks| if shrinks { -1.0 } else { 1.0 });
    egui::Grid::new("bitmap_page_size_anchor")
        .min_col_width(27.0)
        .spacing(egui::vec2(2.0, 2.0))
        .show(ui, |ui| {
            for (index, choice) in BitmapCanvasAnchor::ALL.into_iter().enumerate() {
                let selected = selected == choice;
                let label = tr(anchor_key(choice));
                let response = ui.add_sized([27.0, 27.0], egui::Button::new("").selected(selected));
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::RadioButton,
                        response.enabled(),
                        selected,
                        &label,
                    )
                });
                let center = response.rect.center();
                if selected {
                    ui.painter().rect_filled(
                        egui::Rect::from_center_size(center, egui::Vec2::splat(8.0)),
                        1.0,
                        ui.visuals().selection.stroke.color,
                    );
                } else {
                    let offset = cell(index) - origin;
                    let direction = egui::vec2(offset.x * dx, offset.y * dy).normalized();
                    let stroke = ui.style().interact(&response).fg_stroke;
                    ui.painter()
                        .arrow(center - direction * 5.0, direction * 10.0, stroke);
                }
                if response.on_hover_text(label).clicked() {
                    *anchor = choice;
                }
                if index % 3 == 2 {
                    ui.end_row();
                }
            }
        });
}

pub(super) fn dialog(
    ctx: &Context,
    state: &mut CanvasSize,
    close: &mut bool,
) -> Option<CanvasSizeRequest> {
    let mut apply = false;
    let popup_was_open = egui::Popup::is_any_open(ctx);
    let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape));
    // Use a fresh widget scope so canceled numeric text cannot leak across openings.
    let field_scope = *state
        .field_scope
        .get_or_insert_with(|| ctx.cumulative_frame_nr());
    dialogs::window(ctx, tr("dialog.page_size")).show(ctx, |ui| {
        ui.push_id(field_scope, |ui| state.fields(ui));
        let ok = tr("dialog.ok");
        let reset = tr("dialog.reset");
        let action = chrome::button_row(ui, &[&ok, &reset], false);
        if escape || popup_was_open || egui::Popup::is_any_open(ui.ctx()) {
            return;
        }
        match action {
            Some(0) => apply = true,
            Some(1) => {
                state.reset();
                ui.ctx().request_repaint();
            }
            _ => apply = dialogs::enter_pressed(ui),
        }
        *close |= apply;
    });
    if chrome::take_close_request(ctx) || (escape && !popup_was_open) {
        *close = true;
        return None;
    }
    apply.then(|| state.request())
}

impl App {
    pub(crate) fn bitmap_canvas_size_target(&self) -> Option<(u64, PageId)> {
        (self.editor == EditorKind::Bitmap
            && self.drawing_shown()
            && !self.bitmap_free_transform_active())
        .then(|| (self.engine.instance(), self.page))
    }

    pub(crate) fn open_bitmap_canvas_size(&mut self) {
        if let Some(target) = self.bitmap_canvas_size_target() {
            let mut state = CanvasSize::new(self.page_size(), self.document_dpi());
            if self.doc().page(self.page).is_ok_and(|page| {
                page.layers
                    .iter()
                    .filter(|layer| layer.visible)
                    .flat_map(|layer| &layer.shapes)
                    .any(|shape| shape.visible && bitmap_layer_locks::is_background(shape))
            }) {
                let opts = self
                    .pixel_edit
                    .as_ref()
                    .map_or(&self.bitmap_brush_opts, |edit| &edit.opts);
                let color = |[r, g, b, _]: [u8; 4]| Color::rgb8(r, g, b);
                state = state.with_background([color(opts.color), color(opts.background_color)]);
            }
            self.dialog = dialogs::Dialog::BitmapCanvasSize { target, state };
        }
    }

    pub(super) fn apply_bitmap_canvas_size(&mut self, request: CanvasSizeRequest) {
        if request.size_mm == self.page_size() {
            return;
        }
        self.finish_text();
        self.commit_bitmap_workspace_for_file();
        self.keeping_page_centre(|app| {
            app.run(Command::ResizeBitmapCanvas {
                page: app.page,
                size: request.size_mm,
                anchor: request.anchor,
                extension: request.extension,
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_size_opens_with_the_current_size_and_center_anchor() {
        let size = Size::new(210.0, 297.0);
        let state = CanvasSize::new(size, 300.0);
        assert_eq!(state.request().size_mm, size);
        assert_eq!(state.request().anchor, BitmapCanvasAnchor::Center);

        let pixels = CanvasSize::new(size, 300.0);
        assert_eq!(pixels.request().size_mm, size);
    }

    #[test]
    fn page_size_uses_the_documents_resolution_for_pixel_dimensions() {
        assert_eq!(300.0 * mm_per_pixel(300.0), Units::Inches.mm());
        assert_eq!(600.0 * mm_per_pixel(600.0), Units::Inches.mm());
    }

    #[test]
    fn page_size_relative_dimensions_use_the_opening_size_in_each_unit() {
        let dpi = 100.0;
        let mut state = CanvasSize::new(Size::new(101.6, 76.2), dpi);
        state.relative = true;
        assert_eq!(state.width.value(state.unit, dpi, true), 0.0);
        state.width.set_value(-100.0, state.unit, dpi, true);
        assert_eq!(pixel_dimension(state.request().size_mm.width, dpi), 300);
        state.unit = SizeUnit::Percent;
        assert!((state.width.value(state.unit, dpi, true) + 25.0).abs() < 1e-10);
        state.width.set_value(50.0, state.unit, dpi, true);
        assert_eq!(pixel_dimension(state.request().size_mm.width, dpi), 600);
        state.unit = SizeUnit::Measure(Units::Centimeters);
        assert!((state.width.value(state.unit, dpi, true) - 5.08).abs() < 1e-10);
        state.width.set_value(0.0, state.unit, dpi, true);
        assert_eq!(state.request().size_mm, Size::new(101.6, 76.2));
        assert_eq!(state.width.value(state.unit, dpi, false), 10.16);

        let mut subpixel = Dimension::new(0.2);
        subpixel.set_value(1.0, SizeUnit::Measure(Units::Pixels), dpi, true);
        subpixel.set_value(0.0, SizeUnit::Measure(Units::Pixels), dpi, true);
        assert_eq!(subpixel.proposed, 0.2);
    }

    #[test]
    fn page_size_reset_restores_units_relative_anchor_and_extension() {
        let foreground = Color::rgb8(12, 34, 56);
        let background = Color::rgb8(78, 90, 12);
        let original = CanvasSize::new(Size::new(101.6, 76.2), 100.0)
            .with_background([foreground, background]);
        let mut state = original.clone();
        state.unit = SizeUnit::Percent;
        state.width.set_value(25.0, state.unit, state.dpi, false);
        state.unit = SizeUnit::Measure(Units::Inches);
        state.relative = true;
        state.anchor = BitmapCanvasAnchor::TopLeft;
        state.extension = Extension::Custom;
        state.custom = [21, 43, 65];
        assert_eq!(
            state.request().extension.map(|fill| fill.color),
            Some(Color::rgb8(21, 43, 65))
        );
        state.extension = Extension::Foreground;
        assert_eq!(
            state.request().extension.map(|fill| fill.color),
            Some(foreground)
        );
        state.extension = Extension::Transparent;
        assert_eq!(state.request().extension, None);
        state.reset();
        assert_eq!(state, original);
        assert_eq!(
            state.request().extension.map(|fill| fill.color),
            Some(background)
        );

        let mut transparent = CanvasSize::new(Size::new(101.6, 76.2), 100.0);
        transparent.extension = Extension::White;
        assert_eq!(transparent.request().extension, None);
        transparent.reset();
        assert_eq!(transparent.extension, Extension::Transparent);
    }

    #[test]
    fn page_size_anchor_picker_accepts_accessible_clicks() {
        use egui::accesskit::{Action, ActionRequest, Role, Toggled, TreeId};

        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut anchor = BitmapCanvasAnchor::Center;
        let mut frame = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| anchor_picker(ui, &mut anchor, [false; 2]),
            );
            output.textures_delta.clear();
            output
        };
        let output = frame(Vec::new());
        let tree = output
            .platform_output
            .accesskit_update
            .expect("anchor controls");
        let corner_label = tr("fxo.top_right");
        let (corner, control) = tree
            .nodes
            .iter()
            .find(|(_, node)| {
                node.role() == Role::RadioButton && node.label() == Some(&corner_label)
            })
            .expect("top-right anchor");
        assert_eq!(control.toggled(), Some(Toggled::False));

        frame(vec![egui::Event::AccessKitActionRequest(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: *corner,
            data: None,
        })]);
        assert_eq!(anchor, BitmapCanvasAnchor::TopRight);
    }
}
