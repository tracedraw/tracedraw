//! Image Size fields and modal for the standalone bitmap workspace.

use egui::{Context, Ui};
use tracedraw_core::Size;

use crate::{
    app::{App, Units},
    bitmap_size_pixels::Sampling,
    i18n::{tr, trf},
};

use super::{
    bitmap_size_fields::{bytes_readout, pixel_dimension},
    chrome, dialogs,
    field::NumField,
};

const MM_PER_INCH: f64 = 25.4;
const MIN_DPI: f64 = 36.0;
const MAX_DPI: f64 = 10_000.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ImageSizeRequest {
    pub(crate) size_mm: Size,
    pub(crate) dpi: f64,
    pub(crate) sample: Option<Sampling>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImageSize {
    original_size: Size,
    original_dpi: f64,
    size_mm: Size,
    dpi: f64,
    dimension_unit: DimensionUnit,
    print_unit: Units,
    resolution_unit: ResolutionUnit,
    keep_aspect: bool,
    resample: bool,
    method: Sampling,
    multiple_pages: bool,
    pending: bool,
    error: Option<&'static str>,
    field_scope: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DimensionUnit {
    Pixels,
    Percent,
    Physical(Units),
}

impl DimensionUnit {
    const PHYSICAL: [Units; 5] = [
        Units::Inches,
        Units::Centimeters,
        Units::Millimeters,
        Units::Points,
        Units::Picas,
    ];

    fn label(self) -> String {
        match self {
            Self::Pixels => Units::Pixels.label(),
            Self::Percent => tr("bitmap.size.percent"),
            Self::Physical(unit) => unit.label(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResolutionUnit {
    PerInch,
    PerCentimeter,
}

impl ResolutionUnit {
    const ALL: [Self; 2] = [Self::PerInch, Self::PerCentimeter];

    fn key(self) -> &'static str {
        match self {
            Self::PerInch => "bitmap.size.ppi",
            Self::PerCentimeter => "bitmap.size.ppcm",
        }
    }

    fn ppi_per_unit(self) -> f64 {
        match self {
            Self::PerInch => 1.0,
            Self::PerCentimeter => MM_PER_INCH / Units::Centimeters.mm(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Axis {
    Width,
    Height,
}

impl Axis {
    const ALL: [Self; 2] = [Self::Width, Self::Height];

    fn label(self) -> &'static str {
        match self {
            Self::Width => "dialog.width",
            Self::Height => "dialog.height",
        }
    }

    fn dimension(self, size: Size) -> f64 {
        match self {
            Self::Width => size.width,
            Self::Height => size.height,
        }
    }
}

impl ImageSize {
    pub(crate) fn new(page: Size, dpi: f64, multiple_pages: bool) -> Self {
        Self {
            original_size: page,
            original_dpi: dpi,
            size_mm: page,
            dpi,
            dimension_unit: DimensionUnit::Pixels,
            print_unit: Units::Millimeters,
            resolution_unit: ResolutionUnit::PerInch,
            keep_aspect: true,
            resample: true,
            method: Sampling::default(),
            multiple_pages,
            pending: false,
            error: None,
            field_scope: None,
        }
    }

    pub(crate) fn with_units(mut self, units: Units) -> Self {
        if DimensionUnit::PHYSICAL.contains(&units) {
            self.print_unit = units;
        }
        self
    }

    fn reset(&mut self) {
        *self = Self::new(self.original_size, self.original_dpi, self.multiple_pages)
            .with_units(self.print_unit);
    }

    fn request(&self) -> ImageSizeRequest {
        ImageSizeRequest {
            size_mm: self.size_mm,
            dpi: self.dpi,
            sample: self.resample.then_some(self.method),
        }
    }

    fn original_pixels(&self, axis: Axis) -> u32 {
        pixel_dimension(axis.dimension(self.original_size), self.original_dpi)
    }

    fn pixels(&self, axis: Axis) -> u32 {
        if self.resample {
            pixel_dimension(axis.dimension(self.size_mm), self.dpi)
        } else {
            self.original_pixels(axis)
        }
    }

    fn set_resample(&mut self, enabled: bool) {
        self.resample = enabled;
        if !enabled {
            self.keep_original_pixels();
            if !matches!(self.dimension_unit, DimensionUnit::Physical(_)) {
                self.dimension_unit = DimensionUnit::Physical(self.print_unit);
            }
        }
    }

    fn set_physical(&mut self, axis: Axis, mm: f64) {
        if !mm.is_finite() || mm <= 0.0 {
            return;
        }
        if self.resample {
            // A newly locked ratio follows the edited dimensions, even when
            // width and height were changed independently before it was locked.
            let ratio = self.size_mm.width / self.size_mm.height;
            match axis {
                Axis::Width => {
                    self.size_mm.width = mm;
                    if self.keep_aspect {
                        self.size_mm.height = mm / ratio;
                    }
                }
                Axis::Height => {
                    self.size_mm.height = mm;
                    if self.keep_aspect {
                        self.size_mm.width = mm * ratio;
                    }
                }
            }
        } else {
            let dpi = self.original_dpi * (axis.dimension(self.original_size) / mm);
            self.set_dpi(dpi.clamp(
                self.original_dpi.min(MIN_DPI),
                self.original_dpi.max(MAX_DPI),
            ));
        }
    }

    fn set_dpi(&mut self, dpi: f64) {
        let previous = self.dpi;
        self.dpi = dpi;
        if !self.resample {
            self.keep_original_pixels();
        } else if !matches!(self.dimension_unit, DimensionUnit::Physical(_)) {
            let scale = previous / dpi;
            self.size_mm.width *= scale;
            self.size_mm.height *= scale;
        }
    }

    fn keep_original_pixels(&mut self) {
        // Keep the unrounded pixel extent so turning resampling off at the
        // original resolution also preserves the exact physical page size.
        let scale = self.original_dpi / self.dpi;
        self.size_mm = Size::new(
            self.original_size.width * scale,
            self.original_size.height * scale,
        );
    }

    fn dimension_scale(&self, axis: Axis) -> f64 {
        match self.dimension_unit {
            DimensionUnit::Pixels => MM_PER_INCH / self.dpi,
            DimensionUnit::Percent => {
                axis.dimension(self.original_size) * (self.original_dpi / self.dpi) / 100.0
            }
            DimensionUnit::Physical(unit) => unit.mm(),
        }
    }

    fn new_value(&mut self, ui: &Ui) {
        self.error = None;
        ui.ctx().request_repaint();
    }

    fn dimension_row(&mut self, ui: &mut Ui, axis: Axis) -> egui::Rect {
        let label = ui.label(tr(axis.label()));
        let scale = self.dimension_scale(axis);
        let mut value = axis.dimension(self.size_mm) / scale;
        let units = ui.horizontal(|ui| {
            if self.dimension_unit == DimensionUnit::Pixels {
                let mut pixels = self.pixels(axis);
                if ui
                    .add(
                        NumField::new(&mut pixels)
                            .range(1..=u32::MAX)
                            .width(FIELD_WIDTH),
                    )
                    .labelled_by(label.id)
                    .changed()
                {
                    self.set_physical(axis, f64::from(pixels) * scale);
                    self.new_value(ui);
                }
            } else {
                let field = NumField::new(&mut value)
                    .range((0.000_1 / scale)..=(f64::MAX / scale.max(1.0)))
                    .width(FIELD_WIDTH)
                    .max_decimals(6);
                let field = match self.dimension_unit {
                    DimensionUnit::Physical(_) => field.unit_mm(scale),
                    _ => field,
                };
                if ui.add(field).labelled_by(label.id).changed() {
                    self.set_physical(axis, value * scale);
                    self.new_value(ui);
                }
            }
            let mut unit = self.dimension_unit;
            let combo = egui::ComboBox::from_id_salt(("bitmap_image_dimension_unit", axis))
                .width(UNIT_WIDTH)
                .selected_text(unit.label())
                .show_ui(ui, |ui| {
                    if self.resample {
                        for choice in [DimensionUnit::Pixels, DimensionUnit::Percent] {
                            ui.selectable_value(&mut unit, choice, choice.label());
                        }
                    }
                    for units in DimensionUnit::PHYSICAL {
                        let choice = DimensionUnit::Physical(units);
                        ui.selectable_value(&mut unit, choice, choice.label());
                    }
                })
                .response
                .labelled_by(label.id);
            if unit != self.dimension_unit {
                self.dimension_unit = unit;
                ui.ctx().request_repaint();
            }
            let (link, _) =
                ui.allocate_exact_size(egui::vec2(28.0, combo.rect.height()), egui::Sense::hover());
            link
        });
        ui.end_row();
        units.inner
    }

    fn resolution_row(&mut self, ui: &mut Ui) {
        let label = ui.label(tr("dialog.resolution"));
        ui.horizontal(|ui| {
            let scale = self.resolution_unit.ppi_per_unit();
            let mut value = self.dpi / scale;
            if ui
                .add(
                    NumField::new(&mut value)
                        .range(
                            (self.original_dpi.min(MIN_DPI) / scale)
                                ..=(self.original_dpi.max(MAX_DPI) / scale),
                        )
                        .width(FIELD_WIDTH)
                        .max_decimals(3),
                )
                .labelled_by(label.id)
                .changed()
            {
                self.set_dpi(value * scale);
                self.new_value(ui);
            }
            egui::ComboBox::from_id_salt("bitmap_image_resolution_unit")
                .width(UNIT_WIDTH)
                .selected_text(tr(self.resolution_unit.key()))
                .show_ui(ui, |ui| {
                    for unit in ResolutionUnit::ALL {
                        ui.selectable_value(&mut self.resolution_unit, unit, tr(unit.key()));
                    }
                })
                .response
                .labelled_by(label.id);
        });
        ui.end_row();
    }

    fn resample_row(&mut self, ui: &mut Ui) {
        ui.label("");
        ui.horizontal(|ui| {
            let mut resample = self.resample;
            let checkbox = ui.checkbox(&mut resample, tr("dialog.resample"));
            if checkbox.changed() {
                self.set_resample(resample);
                self.new_value(ui);
            }
            ui.add_enabled_ui(self.resample, |ui| {
                let mut method = self.method;
                egui::ComboBox::from_id_salt("bitmap_image_size_method")
                    .width(156.0)
                    .selected_text(tr(method_key(method)))
                    .show_ui(ui, |ui| {
                        for choice in Sampling::ALL {
                            ui.selectable_value(&mut method, choice, tr(method_key(choice)));
                        }
                    })
                    .response
                    .labelled_by(checkbox.id)
                    .on_hover_text(tr("fxo.interpolation"));
                if method != self.method {
                    self.method = method;
                    self.new_value(ui);
                }
            });
        });
        ui.end_row();
    }

    fn fields(&mut self, ui: &mut Ui) {
        let [width, height] = Axis::ALL.map(|axis| self.pixels(axis));
        let [old_width, old_height] = Axis::ALL.map(|axis| self.original_pixels(axis));
        let link = egui::Grid::new("bitmap_image_size_fields")
            .min_col_width(76.0)
            .spacing(egui::vec2(12.0, 7.0))
            .show(ui, |ui| {
                ui.label(tr("bitmap.size.memory"));
                ui.horizontal(|ui| {
                    ui.label(bytes_readout(width, height));
                    let original = bytes_readout(old_width, old_height);
                    ui.weak(trf("bitmap.size.previous", &[("size", &original)]));
                });
                ui.end_row();
                ui.label(tr("bitmap.size.dimensions"));
                ui.label(format!("{width} px × {height} px"));
                ui.end_row();
                let [width, height] = Axis::ALL.map(|axis| self.dimension_row(ui, axis));
                self.resolution_row(ui);
                self.resample_row(ui);
                width.union(height)
            })
            .inner;
        ui.add_enabled_ui(self.resample, |ui| self.aspect_link(ui, link));
    }

    fn aspect_link(&mut self, ui: &mut Ui, rect: egui::Rect) {
        use super::propbar::Pic;

        let response = ui.interact(
            rect,
            ui.make_persistent_id("bitmap_image_size_link"),
            egui::Sense::click(),
        );
        let selected = !self.resample || self.keep_aspect;
        let label = tr("dialog.maintain_aspect");
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::Checkbox,
                response.enabled(),
                selected,
                &label,
            )
        });
        let visual = ui.style().interact(&response);
        let center = rect.center();
        let stroke = visual.fg_stroke;
        let painter = ui.painter();
        let icon = egui::Rect::from_center_size(center, egui::Vec2::splat(16.0));
        if response.hovered() || response.has_focus() {
            painter.rect_filled(icon.expand(3.0), 3.0, visual.weak_bg_fill);
        }
        let bracket_x = rect.left() + 2.0;
        for direction in [-1.0, 1.0] {
            let outer_y = center.y + (rect.height() * 0.5 - 6.0) * direction;
            let inner_y = center.y + 9.0 * direction;
            painter.line_segment(
                [
                    egui::pos2(bracket_x, inner_y),
                    egui::pos2(bracket_x, outer_y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(bracket_x - 4.0, outer_y),
                    egui::pos2(bracket_x, outer_y),
                ],
                stroke,
            );
        }
        let pic = if selected {
            Pic::UpdateLink
        } else {
            Pic::BreakLink
        };
        super::menu_pics::draw(painter, icon, pic, stroke.color);
        if response.on_hover_text(label).clicked() {
            self.keep_aspect = !self.keep_aspect;
        }
    }
}

const FIELD_WIDTH: f32 = 100.0;
const UNIT_WIDTH: f32 = 132.0;

fn method_key(method: Sampling) -> &'static str {
    match method {
        Sampling::Automatic => "bitmap.size.auto",
        Sampling::PreserveDetails => "bitmap.image_size.detail",
        Sampling::BicubicSmoother => "bitmap.image_size.bicubic_smoother",
        Sampling::BicubicSharper => "bitmap.image_size.bicubic_sharper",
        Sampling::Bicubic => "bitmap.image_size.bicubic",
        Sampling::Nearest => "bitmap.image_size.nearest",
        Sampling::Bilinear => "bitmap.image_size.bilinear",
        Sampling::Lanczos => "bitmap.image_size.lanczos",
    }
}

pub(super) fn dialog(app: &mut App, ctx: &Context, state: &mut ImageSize, close: &mut bool) {
    let mut apply = false;
    let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape));
    let popup_was_open = egui::Popup::is_any_open(ctx);
    let close_on_escape = escape && !popup_was_open;
    let ok = tr("dialog.ok");
    let reset = tr("dialog.reset");
    // Use a fresh widget scope so canceled numeric text cannot leak across openings.
    let field_scope = *state
        .field_scope
        .get_or_insert_with(|| ctx.cumulative_frame_nr());
    dialogs::window(ctx, tr("bitmap.image_size.title")).show(ctx, |ui| {
        ui.push_id(field_scope, |ui| {
            ui.add_enabled_ui(!state.pending, |ui| state.fields(ui));
        });
        if state.multiple_pages {
            ui.label(tr("bitmap.image_size.all_pages"));
        }
        if let Some(error) = state.error {
            ui.colored_label(ui.visuals().error_fg_color, tr(error));
        }
        ui.add_space(4.0);
        if state.pending {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(tr("bitmap.image_size.working"));
            });
            *close = chrome::button_row(ui, &[&tr("dialog.cancel")], false).is_some();
        } else {
            let action = chrome::button_row(ui, &[&ok, &reset], false);
            if popup_was_open || egui::Popup::is_any_open(ctx) {
                return;
            }
            match action {
                Some(0) => apply = true,
                Some(1) if !escape => {
                    state.reset();
                    ctx.request_repaint();
                }
                None => apply = dialogs::enter_pressed(ui),
                _ => {}
            }
        }
    });

    // Cancel takes precedence over OK if a native close request was received
    // in the same frame, so background preparation can never apply on cancel.
    if chrome::take_close_request(ctx) || close_on_escape {
        *close = true;
        apply = false;
    }
    if apply {
        state.error = None;
        match app.begin_bitmap_image_size(state.request(), ctx) {
            Ok(pending) => {
                state.pending = pending;
                *close = !pending;
            }
            Err(error) => {
                state.error = Some(error);
                *close = false;
            }
        }
        ctx.request_repaint();
    } else if state.pending {
        if *close {
            app.cancel_bitmap_image_size();
        } else if let Some(result) = app.poll_bitmap_image_size() {
            state.pending = false;
            match result {
                Ok(()) => *close = true,
                Err(error) => state.error = Some(error),
            }
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_size_defaults_keep_the_original_document_size() {
        let original = Size::new(210.0, 297.0);
        let state = ImageSize::new(original, 300.0, false);
        assert_eq!(state.pixels(Axis::Width), 2480);
        assert_eq!(state.pixels(Axis::Height), 3508);
        assert_eq!(state.request().size_mm, original);
        assert_eq!(state.request().dpi, 300.0);
        assert_eq!(state.request().sample, Some(Sampling::Automatic));
        assert_eq!(method_key(state.method), "bitmap.size.auto");
        assert_eq!(state.dimension_unit, DimensionUnit::Pixels);
    }

    #[test]
    fn image_size_without_resampling_keeps_pixels_at_a_new_print_size() {
        let original = Size::new(254.0, 127.0);
        let mut state = ImageSize::new(original, 300.0, false).with_units(Units::Inches);
        state.set_resample(false);
        assert_eq!(state.dimension_unit, DimensionUnit::Physical(Units::Inches));
        state.set_dpi(150.0);
        assert_eq!(state.pixels(Axis::Width), 3000);
        assert_eq!(state.pixels(Axis::Height), 1500);
        assert_eq!(state.request().size_mm, Size::new(508.0, 254.0));
        assert_eq!(state.request().sample, None);
        state.set_physical(Axis::Height, 63.5);
        assert_eq!(state.request().dpi, 600.0);
        assert_eq!(state.request().size_mm, Size::new(127.0, 63.5));
        assert_eq!(state.pixels(Axis::Height), 1500);
    }

    #[test]
    fn image_size_resampling_links_pixels_print_size_and_dpi() {
        let mut state = ImageSize::new(Size::new(254.0, 127.0), 300.0, true);
        state.set_physical(Axis::Width, 1500.0 * state.dimension_scale(Axis::Width));
        assert_eq!(state.pixels(Axis::Height), 750);
        assert!((state.request().size_mm.width - 127.0).abs() < 1e-10);
        assert!((state.request().size_mm.height - 63.5).abs() < 1e-10);
        assert_eq!(state.request().sample, Some(Sampling::Automatic));
        state.dimension_unit = DimensionUnit::Physical(Units::Millimeters);
        state.set_dpi(600.0);
        assert_eq!(state.pixels(Axis::Width), 3000);
        assert_eq!(state.pixels(Axis::Height), 1500);
        assert!((state.request().size_mm.width - 127.0).abs() < 1e-10);
        assert!((state.request().size_mm.height - 63.5).abs() < 1e-10);

        state.keep_aspect = false;
        state.set_physical(Axis::Height, 127.0);
        assert_eq!(state.pixels(Axis::Width), 3000);
        assert_eq!(state.pixels(Axis::Height), 3000);
        state.keep_aspect = true;
        state.set_physical(Axis::Height, 6000.0 / 600.0 * MM_PER_INCH);
        assert_eq!(state.pixels(Axis::Width), 6000);
        assert_eq!(state.request().sample, Some(Sampling::Automatic));
        state.method = Sampling::Nearest;
        assert_eq!(state.request().sample, Some(Sampling::Nearest));
    }

    #[test]
    fn image_size_restores_original_pixels_after_turning_resampling_off() {
        let original = Size::new(210.0, 297.0);
        let mut state = ImageSize::new(original, 300.0, true);
        state.set_physical(Axis::Width, 1250.0 * state.dimension_scale(Axis::Width));
        state.set_resample(false);
        assert_eq!(state.pixels(Axis::Width), 2480);
        assert_eq!(state.pixels(Axis::Height), 3508);
        assert_eq!(state.request().size_mm, original);
    }

    #[test]
    fn image_size_preserves_pixel_dimensions_when_changing_resolution_in_pixels_or_percent() {
        let original = Size::new(254.0, 127.0);
        let mut state = ImageSize::new(original, 300.0, false);
        state.set_dpi(150.0);
        assert_eq!(state.request().size_mm, Size::new(508.0, 254.0));
        assert_eq!(state.pixels(Axis::Width), 3000);
        state.dimension_unit = DimensionUnit::Percent;
        state.set_physical(Axis::Width, 25.0 * state.dimension_scale(Axis::Width));
        state.set_dpi(300.0);
        assert_eq!(state.pixels(Axis::Width), 750);
        assert_eq!(state.pixels(Axis::Height), 375);
        assert_eq!(state.request().size_mm, Size::new(63.5, 31.75));
    }

    #[test]
    fn image_size_reset_restores_the_opening_values() {
        let mut state =
            ImageSize::new(Size::new(254.0, 127.0), 300.0, true).with_units(Units::Inches);
        let original = state.clone();
        state.dimension_unit = DimensionUnit::Physical(Units::Centimeters);
        state.resolution_unit = ResolutionUnit::PerCentimeter;
        let scale = state.resolution_unit.ppi_per_unit();
        state.set_dpi(100.0 * scale);
        assert_eq!(state.request().dpi, 254.0);
        state.keep_aspect = false;
        state.method = Sampling::BicubicSharper;
        state.set_resample(false);
        state.error = Some("bitmap.image_size.failed");
        state.reset();
        assert_eq!(state, original);
    }
}
