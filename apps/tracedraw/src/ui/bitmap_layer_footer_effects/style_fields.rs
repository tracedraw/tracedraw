//! Parameter pages for the standalone bitmap layer style dialog.

use super::super::bitmap_layer_controls::mode_key;
use super::super::{before_after, field as number_field, form_grid, slider::Slider};
use super::Effect;
use crate::bitmap_layer_appearance::{Appearance, BlendMode, BLEND_MODES};
use crate::i18n::tr;
use crate::pixel_style::{
    BevelStyle, Glow, GlowSource, GradientOverlay, LayerStyle, Shadow, StrokeAt,
};
use crate::theme::Tokens;
use egui::emath::Numeric;
use egui::{
    vec2, Color32, ComboBox, Mesh, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, WidgetType,
};
use std::ops::RangeInclusive;

pub(super) fn blending(ui: &mut Ui, appearance: &mut Appearance) {
    blend_mode(ui, &mut appearance.blend);
    opacity(ui, "pixel.opt.opacity", &mut appearance.opacity);
    opacity(ui, "effect.fill_opacity", &mut appearance.fill);
}

pub(super) fn effect(ui: &mut Ui, effect: Effect, style: &mut LayerStyle) {
    match effect {
        Effect::Bevel => {
            let bevel = &mut style.bevel;
            field(ui, "fxp.style", |ui| {
                ComboBox::from_id_salt("bevel_profile")
                    .selected_text(tr(bevel_profile_key(bevel.style)))
                    .show_ui(ui, |ui| {
                        for profile in BevelStyle::ALL {
                            ui.selectable_value(
                                &mut bevel.style,
                                profile,
                                tr(bevel_profile_key(profile)),
                            );
                        }
                    });
            });
            checkbox(ui, &mut bevel.down, "bitmap.layers.style_bevel_down");
            slider(ui, "fxp.depth", &mut bevel.depth, 0.1..=10.0, "");
            size(ui, &mut bevel.size);
            slider(
                ui,
                "bitmap.layers.style_soften",
                &mut bevel.soften,
                0.0..=250.0,
                " px",
            );
            angle(ui, &mut bevel.angle);
            slider(
                ui,
                "docker.shape3d_light_height",
                &mut bevel.altitude,
                0.0..=90.0,
                "°",
            );
            ui.separator();
            ui.strong(tr("fxp.highlight"));
            rgb(ui, "pixel.opt.color", &mut bevel.highlight);
            percent(ui, "pixel.opt.opacity", &mut bevel.highlight_opacity);
            ui.strong(tr("collage.shadow"));
            rgb(ui, "pixel.opt.color", &mut bevel.shadow);
            percent(ui, "pixel.opt.opacity", &mut bevel.shadow_opacity);
        }
        Effect::Stroke => {
            let stroke = &mut style.stroke;
            size(ui, &mut stroke.size);
            field(ui, "docker.position", |ui| {
                ComboBox::from_id_salt("stroke_position")
                    .selected_text(tr(stroke_position_key(stroke.at)))
                    .show_ui(ui, |ui| {
                        for position in StrokeAt::ALL {
                            ui.selectable_value(
                                &mut stroke.at,
                                position,
                                tr(stroke_position_key(position)),
                            );
                        }
                    });
            });
            effect_color(
                ui,
                &mut stroke.color,
                &mut stroke.merge,
                &mut stroke.opacity,
            );
        }
        Effect::InnerShadow => shadow(ui, &mut style.inner_shadow),
        Effect::DropShadow => shadow(ui, &mut style.drop_shadow),
        Effect::InnerGlow => glow(ui, &mut style.inner_glow, true),
        Effect::OuterGlow => glow(ui, &mut style.outer_glow, false),
        Effect::Satin => {
            let satin = &mut style.satin;
            effect_color(ui, &mut satin.color, &mut satin.merge, &mut satin.opacity);
            angle(ui, &mut satin.angle);
            distance(ui, &mut satin.distance);
            size(ui, &mut satin.size);
            checkbox(ui, &mut satin.invert, "dialog.invert");
        }
        Effect::ColorOverlay => {
            let overlay = &mut style.color_overlay;
            effect_color(
                ui,
                &mut overlay.color,
                &mut overlay.merge,
                &mut overlay.opacity,
            );
        }
        Effect::GradientOverlay => gradient(ui, &mut style.gradient_overlay),
        Effect::PatternOverlay => {
            let pattern = &mut style.pattern_overlay;
            checker_options(
                ui,
                &mut pattern.first,
                &mut pattern.second,
                &mut pattern.tile,
            );
            blend_mode(ui, &mut pattern.merge);
            percent(ui, "pixel.opt.opacity", &mut pattern.opacity);
        }
    }
}

fn field<R>(ui: &mut Ui, key: &str, control: impl FnOnce(&mut Ui) -> R) -> R {
    form_grid::row(ui, |row| {
        row.label(4, key);
        row.col(8, control)
    })
}

fn checkbox(ui: &mut Ui, value: &mut bool, key: &str) {
    if ui.available_width() < form_grid::STACK_BELOW {
        ui.checkbox(value, tr(key));
        return;
    }
    form_grid::row(ui, |row| {
        row.skip(4);
        row.col(8, |ui| ui.checkbox(value, tr(key)));
    });
}

fn slider<N: Numeric>(
    ui: &mut Ui,
    key: &str,
    value: &mut N,
    range: RangeInclusive<N>,
    suffix: &str,
) -> bool {
    field(ui, key, |ui| {
        let width = (ui.available_width() - number_field::DEFAULT_WIDTH - 6.0).max(20.0);
        let response = ui.add(
            Slider::new(value, range)
                .width(width)
                .suffix(suffix)
                .max_decimals(2)
                .ticks(false),
        );
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_label(tr(key));
        });
        response.changed()
    })
}

fn size(ui: &mut Ui, value: &mut f32) {
    slider(ui, "pixel.opt.size", value, 0.0..=250.0, " px");
}

fn distance(ui: &mut Ui, value: &mut f32) {
    slider(ui, "fxp.distance", value, 0.0..=250.0, " px");
}

pub(super) fn angle(ui: &mut Ui, value: &mut f32) {
    slider(ui, "pixel.opt.angle", value, -180.0..=180.0, "°");
}

fn opacity(ui: &mut Ui, key: &str, value: &mut f64) -> bool {
    let mut percent = *value * 100.0;
    let changed = slider(ui, key, &mut percent, 0.0..=100.0, " %");
    if changed {
        *value = percent / 100.0;
    }
    changed
}

fn percent(ui: &mut Ui, key: &str, value: &mut f32) {
    let mut next = f64::from(*value);
    if opacity(ui, key, &mut next) {
        *value = next as f32;
    }
}

fn blend_mode(ui: &mut Ui, value: &mut BlendMode) {
    field(ui, "bitmap.layer.blend", |ui| {
        ComboBox::from_id_salt("blend_mode")
            .selected_text(tr(mode_key(*value)))
            .show_ui(ui, |ui| {
                for mode in BLEND_MODES {
                    ui.selectable_value(value, mode, tr(mode_key(mode)));
                }
            });
    });
}

fn rgb(ui: &mut Ui, key: &str, value: &mut [u8; 3]) {
    field(ui, key, |ui| {
        swatch(ui, key, |ui| ui.color_edit_button_srgb(value));
    });
}

fn rgba(ui: &mut Ui, key: &str, value: &mut [u8; 4]) {
    field(ui, key, |ui| {
        swatch(ui, key, |ui| ui.color_edit_button_srgba_unmultiplied(value));
    });
}

fn swatch(ui: &mut Ui, key: &str, control: impl FnOnce(&mut Ui) -> Response) {
    let response = ui
        .scope(|ui| {
            ui.spacing_mut().interact_size.x = 40.0;
            control(ui)
        })
        .inner;
    let border = if response.hovered() || response.has_focus() {
        Tokens::ACCENT
    } else {
        Tokens::control_border()
    };
    ui.painter().rect_stroke(
        response.rect,
        2.0,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    response
        .widget_info(|| WidgetInfo::labeled(WidgetType::ColorButton, ui.is_enabled(), tr(key)));
}

fn checker_options(ui: &mut Ui, first: &mut [u8; 4], second: &mut [u8; 4], tile: &mut u32) {
    rgba(ui, "docker.colour_a", first);
    rgba(ui, "docker.colour_b", second);
    slider(ui, "docker.tile_size", tile, 1..=512, " px");
}

fn effect_color(ui: &mut Ui, color: &mut [u8; 3], mode: &mut BlendMode, opacity: &mut f32) {
    blend_mode(ui, mode);
    rgb(ui, "pixel.opt.color", color);
    percent(ui, "pixel.opt.opacity", opacity);
}

fn shadow(ui: &mut Ui, shadow: &mut Shadow) {
    effect_color(
        ui,
        &mut shadow.color,
        &mut shadow.merge,
        &mut shadow.opacity,
    );
    angle(ui, &mut shadow.angle);
    distance(ui, &mut shadow.distance);
    size(ui, &mut shadow.size);
    percent(ui, "bitmap.layers.style_spread", &mut shadow.spread);
}

fn glow(ui: &mut Ui, glow: &mut Glow, inner: bool) {
    effect_color(ui, &mut glow.color, &mut glow.merge, &mut glow.opacity);
    if inner {
        field(ui, "border_grommet.source", |ui| {
            ComboBox::from_id_salt("glow_source")
                .selected_text(tr(glow_source_key(glow.source)))
                .show_ui(ui, |ui| {
                    for source in [GlowSource::Edge, GlowSource::Center] {
                        ui.selectable_value(&mut glow.source, source, tr(glow_source_key(source)));
                    }
                });
        });
    }
    size(ui, &mut glow.size);
    percent(ui, "bitmap.layers.style_spread", &mut glow.spread);
}

fn gradient(ui: &mut Ui, gradient: &mut GradientOverlay) {
    blend_mode(ui, &mut gradient.merge);
    percent(ui, "pixel.opt.opacity", &mut gradient.opacity);
    field(ui, "fxp.gradient_preset", |ui| gradient_strip(ui, gradient));
    form_grid::row(ui, |row| {
        row.label(4, "docker.from");
        row.col(3, |ui| {
            swatch(ui, "docker.from", |ui| {
                ui.color_edit_button_srgba_unmultiplied(&mut gradient.from)
            });
        });
        row.label(2, "docker.to");
        row.col(3, |ui| {
            swatch(ui, "docker.to", |ui| {
                ui.color_edit_button_srgba_unmultiplied(&mut gradient.to)
            });
        });
    });
    field(ui, "fxp.style", |ui| {
        ComboBox::from_id_salt("gradient_shape")
            .selected_text(tr(if gradient.radial {
                "pixel.gradient.radial"
            } else {
                "pixel.gradient.linear"
            }))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut gradient.radial, false, tr("pixel.gradient.linear"));
                ui.selectable_value(&mut gradient.radial, true, tr("pixel.gradient.radial"));
            });
    });
    checkbox(ui, &mut gradient.reverse, "fxp.reverse");
    ui.add_enabled_ui(!gradient.radial, |ui| angle(ui, &mut gradient.angle));
    slider(ui, "fxp.scale", &mut gradient.scale, 0.1..=1.5, "×");
}

fn gradient_strip(ui: &mut Ui, gradient: &GradientOverlay) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
    let painter = ui.painter();
    let [left, right] = gradient_colors(gradient);
    if !left.is_opaque() || !right.is_opaque() {
        before_after::checkerboard(painter, rect);
    }
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), left);
    mesh.colored_vertex(rect.right_top(), right);
    mesh.colored_vertex(rect.right_bottom(), right);
    mesh.colored_vertex(rect.left_bottom(), left);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(mesh);
    painter.rect_stroke(
        rect,
        0.0,
        Stroke::new(1.0, Tokens::control_border()),
        StrokeKind::Inside,
    );
}

fn gradient_colors(gradient: &GradientOverlay) -> [Color32; 2] {
    let mut stops = [gradient.from, gradient.to];
    if gradient.reverse {
        stops.swap(0, 1);
    }
    stops.map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a))
}

fn bevel_profile_key(profile: BevelStyle) -> &'static str {
    match profile {
        BevelStyle::Inner => "bitmap.layers.style_bevel_inner",
        BevelStyle::Outer => "bitmap.layers.style_bevel_outer",
        BevelStyle::Emboss => "bitmap.layers.style_bevel",
        BevelStyle::Pillow => "bitmap.layers.style_bevel_pillow",
    }
}

fn stroke_position_key(position: StrokeAt) -> &'static str {
    match position {
        StrokeAt::Outside => "docker.position_outside",
        StrokeAt::Inside => "docker.position_inside",
        StrokeAt::Center => "docker.position_center",
    }
}

fn glow_source_key(source: GlowSource) -> &'static str {
    match source {
        GlowSource::Edge => "bitmap.layers.style_from_edge",
        GlowSource::Center => "bitmap.layers.style_from_center",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitmap_footer_gradient_strip_tracks_stops_and_reverse() {
        let mut gradient = GradientOverlay {
            from: [255, 0, 0, 255],
            to: [0, 0, 255, 80],
            ..GradientOverlay::default()
        };
        let [left, right] = gradient_colors(&gradient);
        assert_eq!(left, Color32::RED);
        assert_eq!(right.a(), 80);
        gradient.reverse = true;
        assert_eq!(gradient_colors(&gradient), [right, left]);
    }
}
