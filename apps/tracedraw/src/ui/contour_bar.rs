//! The Contour tool's property bar and the controls it shares with the
//! Contour panel: To centre, Inside, Outside; steps and offset; the
//! corners; the colour direction and the last step's fill and outline
//! colours; the object and colour accelerations. They show the selected
//! contour and edit the selected contours live.

use crate::app::App;
use crate::contour_tool::{ContourDirection, ContourSettings, blend_key, join_key};
use crate::i18n::tr;
use crate::theme::Tokens;
use crate::ui::btn_icons::IconUi;
use crate::ui::field::NumField;
use crate::ui::fill_tool_bars::color_pick;
use crate::ui::propbar::sep;
use crate::ui::tips::RichTip;
use egui::Ui;
use tracedraw_core::shaping::Join;

fn dim(ui: &mut Ui, text: String) {
    ui.label(
        egui::RichText::new(text)
            .color(Tokens::text_dim())
            .size(11.0),
    );
}

/// An acceleration slider, -100 to 100 %.
fn accel(ui: &mut Ui, key: &str, v: &mut f64) -> bool {
    let mut p = (*v * 100.0).round() as i32;
    let r = crate::ui::toolbar::dim_labelled(ui, key, |ui| {
        ui.add(crate::ui::Slider::new(&mut p, -100..=100).suffix(" %"))
    });
    if r.changed() {
        *v = p as f64 / 100.0;
    }
    r.changed()
}

/// The controls, a group to a row.
pub fn contour_controls(app: &mut App, ui: &mut Ui) {
    contour_controls_in(app, ui, false);
}

/// A row of the controls: in the docker (`wrap`) it breaks onto further
/// lines when the panel is narrowed, as the Properties docker's rows do,
/// instead of running past the panel's edge (#4148); in the bar it stays
/// one line.
fn group_row<R>(ui: &mut Ui, wrap: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    if wrap {
        ui.horizontal_wrapped(add).inner
    } else {
        ui.horizontal(add).inner
    }
}

/// [`contour_controls`], its rows wrapped when `wrap` (the docker).
pub fn contour_controls_in(app: &mut App, ui: &mut Ui, wrap: bool) {
    app.sync_contour_settings();
    // A box of these controls typed into and left with Enter: the focus
    // it held before them is gone after them.
    let focus_before = ui.memory(|m| m.focused());
    let palette = app.palette.clone();
    let mut s = app.contour;
    let mut changed = false;
    if wrap {
        use crate::ui::docker_form::section;

        section(ui, Some(&tr("docker.contour_alignment")));
        ui.add_space(4.0);
        group_row(ui, true, |ui| {
            changed |= direction_controls(ui, &mut s, true)
        });
        group_row(ui, true, |ui| changed |= steps_control(ui, &mut s));
        group_row(ui, true, |ui| changed |= offset_control(app, ui, &mut s));

        ui.add_space(6.0);
        section(ui, Some(&tr("contour.corners")));
        group_row(ui, true, |ui| changed |= corner_control(ui, &mut s, true));

        section(ui, Some(&tr("docker.color_blend")));
        group_row(ui, true, |ui| changed |= blend_control(ui, &mut s, true));
        group_row(ui, true, |ui| {
            changed |= color_controls(ui, &palette, &mut s)
        });

        ui.add_space(6.0);
        section(ui, Some(&tr("docker.blend_acceleration")));
        group_row(ui, true, |ui| {
            changed |= accel(ui, "docker.object_acceleration", &mut s.accel_objects);
        });
        group_row(ui, true, |ui| {
            changed |= accel(ui, "docker.color_acceleration", &mut s.accel_colors);
        });
    } else {
        group_row(ui, false, |ui| {
            changed |= direction_controls(ui, &mut s, false)
        });
        group_row(ui, false, |ui| {
            changed |= steps_control(ui, &mut s);
            changed |= offset_control(app, ui, &mut s);
            changed |= corner_control(ui, &mut s, false);
        });
        group_row(ui, false, |ui| {
            changed |= blend_control(ui, &mut s, false);
            changed |= color_controls(ui, &palette, &mut s);
        });
        group_row(ui, false, |ui| {
            changed |= accel(ui, "docker.object_acceleration", &mut s.accel_objects);
            changed |= accel(ui, "docker.color_acceleration", &mut s.accel_colors);
        });
    }
    if changed {
        app.contour = s;
        app.apply_contour_settings();
    }
    let entered = focus_before.is_some()
        && ui.memory(|m| m.focused()).is_none()
        && ui.input(|i| i.key_pressed(egui::Key::Enter));
    if entered {
        apply_on_enter(app);
    }
}

fn direction_controls(ui: &mut Ui, s: &mut ContourSettings, icons: bool) -> bool {
    let mut changed = false;
    for d in ContourDirection::ALL {
        let clicked = if icons {
            fixed_icon_choice(
                ui,
                s.direction == d,
                crate::ui::tips::keyed(d.key()),
                |p, r, c| {
                    crate::ui::btn_icons::draw(p, r, d.key(), c);
                },
            )
        } else {
            ui.iselectable(s.direction == d, d.key())
                .rich_tip(crate::ui::tips::keyed(d.key()))
                .clicked()
        };
        if clicked && s.direction != d {
            s.direction = d;
            changed = true;
        }
    }
    changed
}

fn steps_control(ui: &mut Ui, s: &mut ContourSettings) -> bool {
    let mut changed = false;
    crate::ui::toolbar::dim_labelled_as(ui, "docker.steps", "contour.steps_desc", |ui| {
        // A slider (with its number box), stepped on a logarithmic
        // scale so the first steps are easy to pick (#1265).
        ui.add_enabled_ui(s.direction != ContourDirection::ToCenter, |ui| {
            changed |= ui
                .add(
                    crate::ui::Slider::new(&mut s.steps, 1..=999)
                        .logarithmic(true)
                        .width(120.0),
                )
                .changed();
        });
    });
    changed
}

fn offset_control(app: &App, ui: &mut Ui, s: &mut ContourSettings) -> bool {
    let mut o = app.units.world_from_mm(s.offset);
    if crate::ui::toolbar::dim_labelled_as(ui, "docker.offset", "contour.offset_desc", |ui| {
        ui.add(
            NumField::new(&mut o)
                .range(0.0..=app.units.world_from_mm(1000.0))
                .length_decimals(app.settings.precision.min(10) as usize)
                .unit_mm(app.units.world_to_mm(1.0))
                .suffix(format!(" {}", app.units.short()))
                .width(76.0),
        )
    })
    .changed()
    {
        s.offset = app.units.world_to_mm(o);
        true
    } else {
        false
    }
}

fn corner_control(ui: &mut Ui, s: &mut ContourSettings, icons: bool) -> bool {
    let mut changed = false;
    if !icons {
        crate::ui::keynav::ComboBox::from_id_salt("contour_corners")
            .selected_text(tr(join_key(s.corners)))
            .width(80.0)
            .show_ui(ui, |ui| {
                for j in [Join::Miter, Join::Round, Join::Bevel] {
                    if ui
                        .selectable_label(s.corners == j, tr(join_key(j)))
                        .clicked()
                        && s.corners != j
                    {
                        s.corners = j;
                        changed = true;
                    }
                }
            })
            .response
            .rich_tip(tr("contour.corners"));
        return changed;
    }
    for (j, pic, desc_key) in [
        (
            Join::Miter,
            crate::ui::outline_pen::Pic::JoinMiter,
            "docker.join_miter_desc",
        ),
        (
            Join::Round,
            crate::ui::outline_pen::Pic::JoinRound,
            "docker.join_round_desc",
        ),
        (
            Join::Bevel,
            crate::ui::outline_pen::Pic::JoinBevel,
            "docker.join_bevel_desc",
        ),
    ] {
        let tip = format!("{}\n{}", tr(join_key(j)), tr(desc_key));
        if crate::ui::outline_pen::pic_button_tipped(ui, pic, s.corners == j, true, &tip)
            && s.corners != j
        {
            s.corners = j;
            changed = true;
        }
    }
    changed
}

fn blend_control(ui: &mut Ui, s: &mut ContourSettings, icons: bool) -> bool {
    let mut changed = false;
    if !icons {
        crate::ui::keynav::ComboBox::from_id_salt("contour_blend")
            .selected_text(tr(blend_key(s.color_blend)))
            .width(110.0)
            .show_ui(ui, |ui| {
                for b in 0..3u8 {
                    if ui
                        .selectable_label(s.color_blend == b, tr(blend_key(b)))
                        .clicked()
                        && s.color_blend != b
                    {
                        s.color_blend = b;
                        changed = true;
                    }
                }
            })
            .response
            .rich_tip(tr("docker.color_blend"));
        return changed;
    }
    for b in 0..3u8 {
        let key = blend_key(b);
        if fixed_icon_choice(
            ui,
            s.color_blend == b,
            crate::ui::tips::keyed(key),
            |p, r, c| {
                draw_blend_icon(p, r, b, c);
            },
        ) && s.color_blend != b
        {
            s.color_blend = b;
            changed = true;
        }
    }
    changed
}

fn fixed_icon_choice(
    ui: &mut Ui,
    selected: bool,
    tip: String,
    draw: impl FnOnce(&egui::Painter, egui::Rect, egui::Color32),
) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(28.0, 24.0), egui::Sense::click());
    let response = response.rich_tip(tip);
    crate::theme::paint_icon_button(ui.painter(), rect, response.hovered(), selected);
    draw(
        ui.painter(),
        rect.shrink(4.0),
        crate::ui::propbar::icon_color(response.enabled()),
    );
    response.clicked()
}

fn draw_blend_icon(p: &egui::Painter, r: egui::Rect, blend: u8, color: egui::Color32) {
    let stroke = egui::Stroke::new(1.3, color);
    if blend == 0 {
        p.line_segment([r.left_bottom(), r.right_top()], stroke);
        return;
    }
    let center = r.center();
    let radius = r.width().min(r.height()) / 2.0;
    let point = |k: usize| {
        let angle = std::f32::consts::PI * (0.15 + 1.4 * k as f32 / 12.0);
        let angle = if blend == 1 { -angle } else { angle };
        center + egui::vec2(angle.cos(), angle.sin()) * radius
    };
    for k in 0..12 {
        p.line_segment([point(k), point(k + 1)], stroke);
    }
    p.circle_filled(point(12), 2.2, color);
}

fn color_controls(
    ui: &mut Ui,
    palette: &[(String, tracedraw_core::Color)],
    s: &mut ContourSettings,
) -> bool {
    let mut changed = color_pick(
        ui,
        palette,
        "contour_fill_to",
        &mut s.fill_to,
        &tr("docker.fill_color"),
        true,
    );
    changed |= color_pick(
        ui,
        palette,
        "contour_outline_to",
        &mut s.outline_to,
        &tr("docker.outline_color"),
        true,
    );
    // The end of a fountain fill (#1265): only fountain-filled
    // objects use it, their steps keeping the fountain.
    changed |= color_pick(
        ui,
        palette,
        "contour_fill_end_to",
        &mut s.fill_end_to,
        &format!(
            "{}\n{}",
            tr("contour.last_fill_color"),
            tr("contour.last_fill_color_desc")
        ),
        true,
    );
    changed
}

/// Enter in a box of the controls applies them as the Apply button does:
/// objects with no contour get one (d#2945; a contour already there
/// follows every change).
fn apply_on_enter(app: &mut App) {
    if app.selected_contour().is_none() && has_bare(app) {
        app.add_contour();
    }
}

/// Selected objects that can take a contour and have none: a group too,
/// drawn round its objects (#3245); Apply was not offered for one, so a
/// selected group seemed unable to take a contour (#3667).
fn has_bare(app: &App) -> bool {
    app.selected_shapes().iter().any(|s| {
        !s.effects
            .iter()
            .any(|e| matches!(e, tracedraw_core::live::Effect::Contour { .. }))
            && !matches!(s.kind, tracedraw_core::ShapeKind::Bitmap { .. })
    })
}

/// Copy Contour From: the next object clicked gives the selected objects
/// its contour, as Object > Copy Effect > Contour From does (#3667).
fn start_copy_contour(app: &mut App) {
    app.pending_copy_effect = Some(crate::copy_effect::CopyKind::Contour);
    app.status = tr("status.click_source_object");
}

/// Apply (for selected objects with no contour), Clear Contour, Break
/// Apart and Copy Contour From.
pub fn contour_actions(app: &mut App, ui: &mut Ui) {
    contour_actions_in(app, ui, false);
}

/// [`contour_actions`], the buttons wrapped when `wrap` (the docker).
pub fn contour_actions_in(app: &mut App, ui: &mut Ui, wrap: bool) {
    let has = app.selected_contour().is_some();
    let bare = has_bare(app);
    if wrap {
        if bare {
            let width = ui.available_width();
            if ui
                .add_sized(
                    egui::vec2(width, 26.0),
                    crate::ui::btn_icons::Ib::new("docker.apply"),
                )
                .rich_tip(crate::ui::tips::pair("docker.apply", "contour.apply_desc"))
                .clicked()
            {
                app.add_contour();
            }
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    has,
                    crate::ui::btn_icons::Ib::with_text("contour.clear", "")
                        .min_size(egui::vec2(28.0, 24.0)),
                )
                .rich_tip(crate::ui::tips::keyed("contour.clear"))
                .clicked()
            {
                app.clear_contour();
            }
            if ui
                .add_enabled(
                    has,
                    crate::ui::btn_icons::Ib::with_text("docker.break_apart", "")
                        .min_size(egui::vec2(28.0, 24.0)),
                )
                .rich_tip(crate::ui::tips::pair(
                    "docker.break_apart",
                    "toolbar.effect_break_apart_desc",
                ))
                .clicked()
            {
                app.break_effect_groups();
            }
            if ui
                .add_enabled(
                    !app.selection.is_empty(),
                    crate::ui::btn_icons::Ib::with_text("contour.copy_from", "")
                        .min_size(egui::vec2(28.0, 24.0)),
                )
                .rich_tip(crate::ui::tips::pair(
                    "contour.copy_from",
                    "contour.copy_from_desc",
                ))
                .clicked()
            {
                start_copy_contour(app);
            }
        });
    } else {
        group_row(ui, false, |ui| {
            if bare
                && ui
                    .ibutton("docker.apply")
                    .rich_tip(crate::ui::tips::pair("docker.apply", "contour.apply_desc"))
                    .clicked()
            {
                app.add_contour();
            }
            if ui
                .add_enabled(has, crate::ui::btn_icons::Ib::new("contour.clear"))
                .rich_tip(crate::ui::tips::keyed("contour.clear"))
                .clicked()
            {
                app.clear_contour();
            }
            if ui
                .add_enabled(has, crate::ui::btn_icons::Ib::new("docker.break_apart"))
                .rich_tip(crate::ui::tips::pair(
                    "docker.break_apart",
                    "toolbar.effect_break_apart_desc",
                ))
                .clicked()
            {
                app.break_effect_groups();
            }
            if ui
                .add_enabled(
                    !app.selection.is_empty(),
                    crate::ui::btn_icons::Ib::new("contour.copy_from"),
                )
                .rich_tip(crate::ui::tips::pair(
                    "contour.copy_from",
                    "contour.copy_from_desc",
                ))
                .clicked()
            {
                start_copy_contour(app);
            }
        });
    }
}

/// The bar.
pub fn contour_bar(app: &mut App, ui: &mut Ui) {
    contour_controls(app, ui);
    sep(ui);
    contour_actions(app, ui);
    if app.selection.is_empty() {
        sep(ui);
        crate::ui::propbar::bar_hint(ui, tr("toolbar.contour_hint"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::{ShapeKind, geometry::Rect};

    #[test]
    fn the_bar_and_the_panel_draw() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.tool = crate::tools::Tool::Contour;
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                radius: 0.0,
                corners: None,
            })
            .expect("square");
        let frame = |app: &mut App, panel: bool| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600.0, 400.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                if panel {
                    ui.vertical(|ui| {
                        contour_controls(app, ui);
                        contour_actions(app, ui);
                    });
                } else {
                    ui.horizontal(|ui| contour_bar(app, ui));
                }
            });
            out.textures_delta.clear();
        };
        for d in ContourDirection::ALL {
            app.contour.direction = d;
            frame(&mut app, false);
        }
        app.select(vec![id]);
        app.contour.direction = ContourDirection::Inside;
        app.add_contour();
        app.contour.direction = ContourDirection::Outside;
        frame(&mut app, true);
        assert_eq!(app.contour.direction, ContourDirection::Inside);
    }

    /// A selected group is offered Apply, and Copy Contour From gives
    /// the selection the contour of the object clicked next (#3667).
    #[test]
    fn a_group_is_offered_apply_and_a_contour_can_be_copied() {
        let mut app = App::headless();
        app.tool = crate::tools::Tool::Contour;
        let square = |app: &mut App, x: f64| {
            app.new_shape(ShapeKind::Rect {
                rect: Rect::new(x, 0.0, x + 20.0, 20.0),
                radius: 0.0,
                corners: None,
            })
            .expect("square")
        };
        let (a, b) = (square(&mut app, 0.0), square(&mut app, 30.0));
        app.select(vec![a, b]);
        app.group_selection();
        let g = app.selection[0];
        assert!(has_bare(&app), "a group without a contour is offered Apply");
        // The source: a third object with a contour of 4 steps.
        let src = square(&mut app, 100.0);
        app.select(vec![src]);
        app.contour.steps = 4;
        app.add_contour();
        let contour = |app: &App, id| {
            app.doc().find_shape(id).and_then(|s| {
                s.effects
                    .iter()
                    .find(|e| matches!(e, tracedraw_core::live::Effect::Contour { .. }))
                    .cloned()
            })
        };
        let want = contour(&app, src).expect("the source has a contour");
        app.select(vec![g]);
        start_copy_contour(&mut app);
        assert_eq!(
            app.pending_copy_effect,
            Some(crate::copy_effect::CopyKind::Contour)
        );
        let kind = app.pending_copy_effect.take().expect("waiting");
        app.copy_effect_from(src, kind);
        assert_eq!(contour(&app, g), Some(want));
    }

    #[test]
    fn enter_in_a_box_of_the_panel_applies_the_contour() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.tool = crate::tools::Tool::Contour;
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                radius: 0.0,
                corners: None,
            })
            .expect("square");
        app.select(vec![id]);
        let key = |key: egui::Key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        };
        let frame = |app: &mut App, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 800.0),
                )),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                ui.vertical(|ui| {
                    contour_controls(app, ui);
                    contour_actions(app, ui);
                });
            });
            out.textures_delta.clear();
        };
        frame(&mut app, Vec::new());
        // Tab to the first number box (a text field) of the panel.
        let mut in_box = false;
        for _ in 0..40 {
            frame(&mut app, vec![key(egui::Key::Tab)]);
            frame(&mut app, Vec::new());
            let focused = ctx.memory(|m| m.focused());
            if focused.is_some_and(|f| egui::TextEdit::load_state(&ctx, f).is_some()) {
                in_box = true;
                break;
            }
        }
        assert!(in_box, "a number box takes the focus");
        assert!(app.selected_contour().is_none());
        frame(&mut app, vec![key(egui::Key::Enter)]);
        assert!(
            app.selected_contour().is_some(),
            "Enter applied the contour as Apply does"
        );
        // Enter again does not stack a second contour.
        let effects = |app: &App| app.selected_shapes()[0].effects.len();
        let n = effects(&app);
        apply_on_enter(&mut app);
        assert_eq!(effects(&app), n);
    }
}
