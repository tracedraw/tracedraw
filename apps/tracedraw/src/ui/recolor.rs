//! Tools > Recolor: every colour of the selected objects turned round
//! the hue circle, made more or less saturated, lighter or darker, or
//! tinted with one colour, each colour keeping its lightness next to the
//! others so the drawing's shading stays (`Command::Recolor`, see
//! `tracedraw_core::recolor`). The change shows on the drawing while the
//! dialog is open; OK keeps it as one undo step, Cancel takes it back.
//! Each colour of the selection is listed with the colour it becomes, so
//! any of them can be swapped for another one by one (#3609).
//! See docs/behavior/recolor.md.

use crate::ui::btn_icons::IconUi;
use crate::app::App;
use crate::i18n::{tr, trf};
use crate::ui::dialogs::window;
use crate::ui::tips::RichTip;
use egui::{Context, RichText};
use tracedraw_core::recolor::{recolor_document, Recolor};
use tracedraw_core::{Color, Command, ShapeId};

/// The dialog's values.
#[derive(Debug, Clone, PartialEq)]
pub struct RecolorState {
    pub recolor: Recolor,
    /// Tint on, with the colour in `tint_color`.
    pub tint_on: bool,
    pub tint_color: Color,
    /// The objects it works on (the selection when it opened).
    pub shapes: Vec<ShapeId>,
    /// Each colour of those objects and the colour it becomes (the same
    /// colour until one is picked for it).
    pub colors: Vec<(Color, Color)>,
    /// The colours picked in the list, to change together (D#4203).
    pub picked: Vec<bool>,
    /// The colour Replace Picked gives the picked colours.
    pub replace_with: Color,
    /// How close (0 to 100) Pick Similar takes colours to the first one
    /// picked.
    pub similar: f32,
    /// The colour wheel's markers move together, keeping the colours'
    /// harmony (#5582); off, each marker moves its colour alone.
    pub linked: bool,
    /// The harmony rule Apply Harmony turns the colours' hues to.
    pub harmony: crate::palette_gen::Rule,
    /// How many colours Reduce Colors leaves.
    pub reduce_to: usize,
    /// The marker being dragged on the wheel and its last place (hue,
    /// saturation).
    drag: Option<(usize, f64, f64)>,
    /// What the drawing shows now.
    shown: Option<Recolor>,
}

impl RecolorState {
    pub fn new(shapes: Vec<ShapeId>) -> Self {
        RecolorState {
            recolor: Recolor::default(),
            tint_on: false,
            tint_color: Color::rgb8(30, 110, 220),
            shapes,
            colors: Vec::new(),
            picked: Vec::new(),
            replace_with: Color::rgb8(220, 40, 40),
            similar: 15.0,
            linked: true,
            harmony: crate::palette_gen::Rule::Complementary,
            reduce_to: 3,
            drag: None,
            shown: None,
        }
    }

    /// What the values ask for.
    pub fn asked(&self) -> Recolor {
        Recolor {
            tint: self.tint_on.then_some(self.tint_color),
            swaps: self
                .colors
                .iter()
                .filter(|(from, to)| from != to)
                .copied()
                .collect(),
            ..self.recolor.clone()
        }
    }
}

impl RecolorState {
    /// Every picked colour becomes `to` (D#4203).
    pub fn replace_picked(&mut self, to: Color) {
        for (i, (_, t)) in self.colors.iter_mut().enumerate() {
            if self.picked.get(i).copied().unwrap_or(false) {
                *t = to;
            }
        }
    }

    /// Pick every colour within `similar` (0 to 100, as far as black is
    /// from white) of the first one picked, or of the first colour.
    pub fn pick_similar(&mut self) {
        self.picked.resize(self.colors.len(), false);
        let Some(first) = self
            .picked
            .iter()
            .position(|p| *p)
            .or((!self.colors.is_empty()).then_some(0))
        else {
            return;
        };
        let rgb = |c: Color| c.to_rgb_f32();
        let base = rgb(self.colors[first].0);
        let reach = self.similar.clamp(0.0, 100.0) / 100.0 * 3f32.sqrt();
        for (i, (c, _)) in self.colors.iter().enumerate() {
            let v = rgb(*c);
            let d = ((v[0] - base[0]).powi(2) + (v[1] - base[1]).powi(2) + (v[2] - base[2]).powi(2)).sqrt();
            if d <= reach + 1e-6 {
                self.picked[i] = true;
            }
        }
    }
}

impl RecolorState {
    /// The colour the wheel's harmony goes from: the first picked, else
    /// the first colour.
    pub fn base_index(&self) -> usize {
        self.picked.iter().position(|p| *p).unwrap_or(0)
    }

    /// Marker `i` dragged on the wheel to hue `h` and saturation `s`
    /// (#5582): its colour takes them, keeping its lightness; linked,
    /// every colour turns by the same hue and its saturation scales
    /// alike, so the colours keep their harmony.
    pub fn move_marker(&mut self, i: usize, h: f64, s: f64) {
        use crate::palette_gen::{from_hsl, to_hsl};
        let Some(&(_, to)) = self.colors.get(i) else { return };
        let (h0, s0, _) = to_hsl(to);
        let s = s.clamp(0.0, 1.0);
        if !self.linked {
            let (_, _, l) = to_hsl(to);
            self.colors[i].1 = from_hsl(h, s, l);
            return;
        }
        let dh = h - h0;
        let ratio = if s0 > 1e-3 { s / s0 } else { 1.0 };
        for (k, (_, t)) in self.colors.iter_mut().enumerate() {
            let (hk, sk, lk) = to_hsl(*t);
            let sk2 = if k == i { s } else { (sk * ratio).clamp(0.0, 1.0) };
            *t = from_hsl(hk + dh, sk2, lk);
        }
    }

    /// Apply Harmony (#5582): the colours' hues turned to the rule's,
    /// from the base colour's hue, each keeping its saturation and
    /// lightness so the shading stays. Greys stay grey.
    pub fn apply_harmony(&mut self) {
        use crate::palette_gen::{from_hsl, to_hsl};
        if self.colors.is_empty() {
            return;
        }
        let base = self.base_index().min(self.colors.len() - 1);
        let (hb, _, _) = to_hsl(self.colors[base].1);
        let hues = self.harmony.hues();
        // The colours by how far round the wheel they are from the base,
        // so neighbours keep to one hue of the rule.
        let mut order: Vec<usize> = (0..self.colors.len()).collect();
        order.sort_by(|a, b| {
            let d = |k: usize| (to_hsl(self.colors[k].1).0 - hb).rem_euclid(360.0);
            d(*a).total_cmp(&d(*b))
        });
        let n = order.len();
        for (rank, k) in order.into_iter().enumerate() {
            let (_, sk, lk) = to_hsl(self.colors[k].1);
            if sk < 0.02 {
                continue;
            }
            let slot = (rank * hues.len() / n.max(1)).min(hues.len() - 1);
            let h = if k == base { hb } else { hb + hues[slot] };
            self.colors[k].1 = from_hsl(h, sk, lk);
        }
    }

    /// Reduce Colors (#5582): the colours become at most `n`, the two
    /// closest (as the eye sees them) merged again and again into the
    /// one used first.
    pub fn reduce_colors(&mut self, n: usize) {
        let n = n.max(1);
        loop {
            let mut distinct: Vec<Color> = Vec::new();
            for (_, t) in &self.colors {
                if !distinct.contains(t) {
                    distinct.push(*t);
                }
            }
            if distinct.len() <= n {
                return;
            }
            let mut best = (0, 1, f32::INFINITY);
            for a in 0..distinct.len() {
                for b in a + 1..distinct.len() {
                    let d = distinct[a].delta_e2000(distinct[b]);
                    if d < best.2 {
                        best = (a, b, d);
                    }
                }
            }
            let (keep, gone) = (distinct[best.0], distinct[best.1]);
            for (_, t) in self.colors.iter_mut() {
                if *t == gone {
                    *t = keep;
                }
            }
        }
    }
}

/// The colour wheel (#5582): hue round it, saturation out from the
/// middle, a marker on each colour as it will be (the base colour's
/// larger); a drag on a marker moves its colour, linked colours moving
/// with it. True when a colour changed.
fn color_wheel(ui: &mut egui::Ui, st: &mut RecolorState, size: f32) -> bool {
    use crate::palette_gen::to_hsl;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click_and_drag());
    let c = rect.center();
    let r = size / 2.0 - 6.0;
    let painter = ui.painter_at(rect.expand(2.0));
    // The wheel: rings of segments, each its hue and saturation, at the
    // middle lightness.
    let mut mesh = egui::Mesh::default();
    let (rings, segs) = (8, 48);
    let col = |h: f64, s: f64| {
        let [cr, cg, cb] = crate::palette_gen::from_hsl(h, s, 0.5).to_rgb8();
        egui::Color32::from_rgb(cr, cg, cb)
    };
    let at = |h: f64, s: f64| {
        let a = (h as f32).to_radians();
        egui::pos2(c.x + a.cos() * r * s as f32, c.y - a.sin() * r * s as f32)
    };
    for ring in 0..rings {
        let (s0, s1) = (ring as f64 / rings as f64, (ring + 1) as f64 / rings as f64);
        for seg in 0..segs {
            let (h0, h1) = (seg as f64 * 360.0 / segs as f64, (seg + 1) as f64 * 360.0 / segs as f64);
            let base = mesh.vertices.len() as u32;
            for (h, s) in [(h0, s0), (h1, s0), (h1, s1), (h0, s1)] {
                mesh.colored_vertex(at(h, s), col(h, s));
            }
            mesh.add_triangle(base, base + 1, base + 2);
            mesh.add_triangle(base, base + 2, base + 3);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
    painter.circle_stroke(c, r, egui::Stroke::new(1.0, crate::theme::Tokens::control_border()));
    let base = st.base_index();
    let marks: Vec<(egui::Pos2, f64, f64)> = st
        .colors
        .iter()
        .map(|(_, t)| {
            let (h, s, _) = to_hsl(*t);
            (at(h, s), h, s)
        })
        .collect();
    // Linked colours: a line from the middle to each.
    if st.linked {
        for (p, _, _) in &marks {
            painter.line_segment([c, *p], egui::Stroke::new(1.0, egui::Color32::from_white_alpha(170)));
        }
    }
    let to_hs = |p: egui::Pos2| {
        let v = p - c;
        let h = f64::from((-v.y).atan2(v.x).to_degrees()).rem_euclid(360.0);
        let s = f64::from(v.length() / r).clamp(0.0, 1.0);
        (h, s)
    };
    let mut changed = false;
    if resp.drag_started() {
        if let Some(p) = resp.interact_pointer_pos() {
            st.drag = marks
                .iter()
                .enumerate()
                .map(|(i, (m, h, s))| (i, m.distance(p), *h, *s))
                .filter(|(_, d, _, _)| *d <= 10.0)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _, h, s)| (i, h, s));
        }
    }
    if let (Some((i, _, _)), Some(p)) = (st.drag, resp.interact_pointer_pos()) {
        if resp.dragged() {
            let (h, s) = to_hs(p);
            st.move_marker(i, h, s);
            st.drag = Some((i, h, s));
            changed = true;
        }
    }
    if resp.drag_stopped() {
        st.drag = None;
    }
    for (i, ((p, _, _), (_, t))) in marks.iter().zip(&st.colors).enumerate() {
        let [cr, cg, cb] = t.to_rgb8();
        let rad = if i == base { 7.5 } else { 5.5 };
        painter.circle(
            *p,
            rad,
            egui::Color32::from_rgb(cr, cg, cb),
            egui::Stroke::new(if i == base { 2.5 } else { 1.5 }, egui::Color32::WHITE),
        );
        painter.circle_stroke(*p, rad + 1.0, egui::Stroke::new(1.0, egui::Color32::BLACK));
    }
    let _ = resp.rich_tip(crate::ui::tips::pair("recolor.wheel", "recolor.wheel_desc"));
    changed
}

/// Every colour of `shapes` (and what they hold), each once, in the order
/// met; registration colour left out.
pub fn colors_of(doc: &tracedraw_core::Document, shapes: &[ShapeId]) -> Vec<Color> {
    let seen = std::cell::RefCell::new(Vec::<Color>::new());
    for id in shapes {
        if let Some(s) = doc.find_shape(*id) {
            let mut s = s.clone();
            tracedraw_core::color_convert::map_shape_colors(&mut s, &|c| {
                let mut seen = seen.borrow_mut();
                if !matches!(c, Color::Registration) && !seen.contains(&c) {
                    seen.push(c);
                }
                c
            });
        }
    }
    seen.into_inner()
}

impl App {
    /// Tools > Recolor: its dialog, for the selected objects.
    pub fn recolor_dialog(&mut self) {
        if self.selection.is_empty() {
            self.status = tr("recolor.nothing_selected");
            return;
        }
        let mut st = RecolorState::new(self.selection.clone());
        st.colors = colors_of(self.doc(), &st.shapes)
            .into_iter()
            .map(|c| (c, c))
            .collect();
        self.dialog = crate::ui::dialogs::Dialog::Recolor(st);
    }

    /// Recolour `shapes` by `r` as one undo step; the status line says how
    /// many colours changed. False when none did.
    pub fn recolor_shapes(&mut self, shapes: Vec<ShapeId>, r: Recolor) -> bool {
        if shapes.is_empty() || r.is_identity() {
            return false;
        }
        // How many colours change, on a copy (the drawing's data is shared).
        let mut copy = self.doc().clone();
        let n = recolor_document(&mut copy, &shapes, &r);
        if n == 0 {
            self.status = tr("recolor.none");
            return false;
        }
        self.run(Command::Recolor { shapes, recolor: r });
        self.status = trf("recolor.done", &[("n", &n.to_string())]);
        true
    }

    /// Show the dialog's values on the drawing: taken back and made anew
    /// only when a value changes.
    pub fn preview_recolor(&mut self, st: &mut RecolorState) {
        let now = st.asked();
        if st.shown.as_ref() == Some(&now) && self.recolor_preview != now.is_identity() {
            return;
        }
        self.end_recolor_preview();
        if !now.is_identity() {
            self.engine.begin_preview();
            self.recolor_preview = true;
            let _ = self.engine.run(&Command::Recolor {
                shapes: st.shapes.clone(),
                recolor: now.clone(),
            });
        }
        st.shown = Some(now);
    }

    /// Take back what the Recolor dialog shows on the drawing.
    pub fn end_recolor_preview(&mut self) {
        if std::mem::take(&mut self.recolor_preview) {
            self.engine.withdraw_preview();
        }
    }
}

/// A swatch of `c` (not clickable), with its values as the tip.
fn color_chip(ui: &mut egui::Ui, c: Color) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::Vec2::new(18.0, 18.0), egui::Sense::click());
    let [r, g, b] = c.to_rgb8();
    ui.painter()
        .rect_filled(rect, 2.0, egui::Color32::from_rgb(r, g, b));
    ui.painter().rect_stroke(
        rect,
        2.0,
        egui::Stroke::new(1.0, crate::theme::Tokens::control_border()),
        egui::StrokeKind::Inside,
    );
    resp.on_hover_text(crate::ui::palette::swatch_tip("", c))
}

/// A slider row: label, slider, value.
fn slider(ui: &mut egui::Ui, key: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>) {
    ui.label(tr(key));
    ui.add(
        egui::Slider::new(v, range)
            .step_by(1.0)
            .suffix(if key == "recolor.hue" { "°" } else { "%" }),
    );
    ui.end_row();
}

pub fn dialog(app: &mut App, ctx: &Context, st: &mut RecolorState, close: &mut bool) {
    let mut help = false;
    let mut ok = false;
    let mut reset = false;
    window(ctx, tr("recolor.title")).show(ctx, |ui| {
        ui.set_width(400.0);
        egui::Grid::new("recolor_grid")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut st.tint_on, tr("recolor.tint"));
                });
                ui.add_enabled_ui(st.tint_on, |ui| {
                    crate::ui::color_picker::color_button(ui, &mut st.tint_color);
                });
                ui.end_row();
                slider(ui, "recolor.hue", &mut st.recolor.hue, -180.0..=180.0);
                slider(
                    ui,
                    "recolor.saturation",
                    &mut st.recolor.saturation,
                    -100.0..=100.0,
                );
                slider(
                    ui,
                    "recolor.lightness",
                    &mut st.recolor.lightness,
                    -100.0..=100.0,
                );
            });
        // The colours on a wheel, harmony and reduction (#5582).
        if !st.colors.is_empty() {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                color_wheel(ui, st, 170.0);
                ui.vertical(|ui| {
                    ui.toggle_value(&mut st.linked, tr("recolor.link"))
                        .rich_tip(crate::ui::tips::pair("recolor.link", "recolor.link_desc"));
                    ui.add_space(4.0);
                    egui::ComboBox::from_id_salt("recolor_harmony")
                        .selected_text(tr(st.harmony.key()))
                        .width(150.0)
                        .show_ui(ui, |ui| {
                            for r in crate::palette_gen::Rule::ALL {
                                ui.selectable_value(&mut st.harmony, r, tr(r.key()));
                            }
                        })
                        .response
                        .rich_tip(crate::ui::tips::pair("recolor.harmony", "recolor.harmony_desc"));
                    if ui
                        .ibutton("recolor.apply_harmony")
                        .rich_tip(crate::ui::tips::pair("recolor.apply_harmony", "recolor.harmony_desc"))
                        .clicked()
                    {
                        st.apply_harmony();
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let mut n = st.reduce_to as f64;
                        if ui
                            .add(crate::ui::field::NumField::new(&mut n).range(1.0..=64.0).max_decimals(0).width(44.0))
                            .rich_tip(crate::ui::tips::pair("recolor.reduce", "recolor.reduce_desc"))
                            .changed()
                        {
                            st.reduce_to = n as usize;
                        }
                        if ui
                            .ibutton("recolor.reduce")
                            .rich_tip(crate::ui::tips::pair("recolor.reduce", "recolor.reduce_desc"))
                            .clicked()
                        {
                            st.reduce_colors(st.reduce_to);
                        }
                    });
                });
            });
        }
        // Each colour of the selection and the one it becomes (#3609).
        if !st.colors.is_empty() {
            ui.add_space(6.0);
            ui.strong(tr("recolor.colors"));
            st.picked.resize(st.colors.len(), false);
            egui::ScrollArea::vertical()
                .max_height(150.0)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (i, (from, to)) in st.colors.iter_mut().enumerate() {
                            ui.push_id(("recolor_swap", i), |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 2.0;
                                    // A click on the colour picks it to
                                    // change with others (D#4203).
                                    let picked = &mut st.picked[i];
                                    let r = color_chip(ui, *from);
                                    if r.clicked() {
                                        *picked = !*picked;
                                    }
                                    if *picked {
                                        ui.painter().rect_stroke(
                                            r.rect.expand(2.0),
                                            3.0,
                                            egui::Stroke::new(2.0, crate::theme::Tokens::ACCENT),
                                            egui::StrokeKind::Outside,
                                        );
                                    }
                                    ui.label(">");
                                    crate::ui::color_picker::color_button(ui, to);
                                });
                            });
                        }
                    });
                });
            ui.label(RichText::new(tr("recolor.colors_note")).weak());
            // Several colours at once (D#4203): pick them (a click on
            // each, all, or those close to the first), then give them all
            // one colour.
            ui.horizontal_wrapped(|ui| {
                if ui.ibutton("recolor.pick_all").clicked() {
                    st.picked.iter_mut().for_each(|p| *p = true);
                }
                if ui.ibutton("recolor.pick_none").clicked() {
                    st.picked.iter_mut().for_each(|p| *p = false);
                }
                if ui
                    .ibutton("recolor.pick_similar")
                    .on_hover_text(tr("recolor.pick_similar_tip"))
                    .clicked()
                {
                    st.pick_similar();
                }
                ui.add(
                    egui::Slider::new(&mut st.similar, 0.0..=100.0)
                        .suffix(" %")
                        .fixed_decimals(0),
                );
            });
            let any = st.picked.iter().any(|p| *p);
            ui.horizontal(|ui| {
                ui.add_enabled_ui(any, |ui| {
                    let mut to = st.replace_with;
                    crate::ui::color_picker::color_button(ui, &mut to);
                    st.replace_with = to;
                    if ui.ibutton("recolor.replace_picked").clicked() {
                        st.replace_picked(to);
                    }
                });
            });
        }
        ui.add_space(4.0);
        ui.checkbox(&mut st.recolor.spots, tr("recolor.spots"));
        ui.add_space(4.0);
        ui.label(RichText::new(tr("recolor.note")).weak());
        ui.add_space(4.0);
        reset = ui.ibutton("recolor.reset").clicked();
        let (o, h) = crate::ui::dialogs::help_ok_cancel(ui, close);
        ok = o;
        help = h;
    });
    if reset {
        st.recolor = Recolor {
            spots: st.recolor.spots,
            ..Recolor::default()
        };
        st.tint_on = false;
        for (from, to) in st.colors.iter_mut() {
            *to = *from;
        }
    }
    if help {
        app.open_dialog_help();
    }
    if ok {
        app.end_recolor_preview();
        let shapes = st.shapes.clone();
        app.recolor_shapes(shapes, st.asked());
    } else if *close {
        app.end_recolor_preview();
    } else {
        app.preview_recolor(st);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::dialogs::Dialog;
    use tracedraw_core::{Fill, ShapeKind};

    fn rect(app: &mut App, c: Color) -> ShapeId {
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.run(Command::SetFill {
            shapes: vec![id],
            fill: Fill::Solid(c),
        });
        id
    }

    fn fill_of(app: &App, id: ShapeId) -> Option<Fill> {
        app.doc().find_shape(id).map(|s| s.fill.clone())
    }

    /// The dialog shows the change while open, Cancel takes it back with
    /// no step left, OK keeps it as one step that Undo takes back.
    #[test]
    fn preview_cancel_and_ok_as_one_step() {
        let mut app = App::headless();
        app.show_welcome = false;
        let red = Color::rgb8(200, 40, 40);
        let a = rect(&mut app, red);
        let b = rect(&mut app, red);
        app.select(vec![a]);
        app.recolor_dialog();
        let Dialog::Recolor(st) = &app.dialog else {
            panic!("open");
        };
        let mut st = st.clone();
        let steps = app.engine.history_labels().0.len();
        st.recolor.hue = 120.0;
        app.preview_recolor(&mut st);
        assert_ne!(fill_of(&app, a), Some(Fill::Solid(red)), "shown");
        assert_eq!(
            fill_of(&app, b),
            Some(Fill::Solid(red)),
            "only the selection"
        );
        app.end_recolor_preview();
        assert_eq!(fill_of(&app, a), Some(Fill::Solid(red)), "cancel");
        assert_eq!(app.engine.history_labels().0.len(), steps);
        st.shown = None;
        app.preview_recolor(&mut st);
        app.end_recolor_preview();
        assert!(app.recolor_shapes(st.shapes.clone(), st.asked()));
        let turned = fill_of(&app, a);
        assert_ne!(turned, Some(Fill::Solid(red)));
        assert_eq!(app.engine.history_labels().0.len(), steps + 1);
        app.undo();
        assert_eq!(fill_of(&app, a), Some(Fill::Solid(red)));
    }

    /// D#4203: several colours picked (close reds by Pick Similar) all
    /// take one colour at once; the far one stays.
    #[test]
    fn several_picked_colours_take_one_colour() {
        let mut app = App::headless();
        app.show_welcome = false;
        let red = Color::rgb8(200, 40, 40);
        let red2 = Color::rgb8(210, 50, 45);
        let blue = Color::rgb8(40, 40, 200);
        let ids = vec![rect(&mut app, red), rect(&mut app, red2), rect(&mut app, blue)];
        app.select(ids.clone());
        app.recolor_dialog();
        let Dialog::Recolor(st) = &app.dialog else {
            panic!("open");
        };
        let mut st = st.clone();
        let at = |c: Color| st.colors.iter().position(|(f, _)| *f == c).expect("listed");
        let (ir, ir2, ib) = (at(red), at(red2), at(blue));
        st.picked = vec![false; st.colors.len()];
        st.picked[ir] = true;
        st.similar = 10.0;
        st.pick_similar();
        assert!(st.picked[ir] && st.picked[ir2] && !st.picked[ib], "{:?}", st.picked);
        let green = Color::rgb8(40, 160, 40);
        st.replace_picked(green);
        app.end_recolor_preview();
        assert!(app.recolor_shapes(st.shapes.clone(), st.asked()));
        assert_eq!(fill_of(&app, ids[0]), Some(Fill::Solid(green)));
        assert_eq!(fill_of(&app, ids[1]), Some(Fill::Solid(green)));
        assert_eq!(fill_of(&app, ids[2]), Some(Fill::Solid(blue)));
    }

    /// The dialog lists each colour of the selection; one swapped for
    /// another changes only where that colour is, in the selection, as
    /// one step; Reset takes the swaps back (#3609).
    #[test]
    fn each_colour_of_the_selection_can_be_swapped() {
        let mut app = App::headless();
        app.show_welcome = false;
        let red = Color::rgb8(200, 40, 40);
        let blue = Color::rgb8(40, 40, 200);
        let green = Color::rgb8(40, 160, 40);
        let a = rect(&mut app, red);
        let b = rect(&mut app, blue);
        let c = rect(&mut app, red);
        for id in [a, b, c] {
            app.run(Command::SetStroke {
                shapes: vec![id],
                stroke: None,
            });
        }
        app.select(vec![a, b]);
        app.recolor_dialog();
        let Dialog::Recolor(st) = &app.dialog else {
            panic!("open");
        };
        let mut st = st.clone();
        assert_eq!(st.colors, vec![(red, red), (blue, blue)]);
        assert!(st.asked().is_identity());
        st.colors[0].1 = green;
        app.preview_recolor(&mut st);
        assert_eq!(fill_of(&app, a), Some(Fill::Solid(green)), "shown");
        app.end_recolor_preview();
        let steps = app.engine.history_labels().0.len();
        assert!(app.recolor_shapes(st.shapes.clone(), st.asked()));
        assert_eq!(fill_of(&app, a), Some(Fill::Solid(green)));
        assert_eq!(fill_of(&app, b), Some(Fill::Solid(blue)), "not swapped");
        assert_eq!(fill_of(&app, c), Some(Fill::Solid(red)), "not selected");
        assert_eq!(app.engine.history_labels().0.len(), steps + 1);
        app.undo();
        assert_eq!(fill_of(&app, a), Some(Fill::Solid(red)));
    }

    #[test]
    fn nothing_selected_opens_nothing() {
        let mut app = App::headless();
        app.show_welcome = false;
        app.recolor_dialog();
        assert!(!matches!(app.dialog, Dialog::Recolor(_)));
    }

    /// #5582: a marker moved on the wheel moves its colour alone, or with
    /// the colours linked all of them by the same turn.
    #[test]
    fn wheel_markers_move_one_colour_or_all_linked() {
        use crate::palette_gen::to_hsl;
        let mut st = RecolorState::new(Vec::new());
        let red = Color::rgb8(200, 40, 40);
        let blue = Color::rgb8(40, 40, 200);
        st.colors = vec![(red, red), (blue, blue)];
        st.linked = false;
        st.move_marker(0, 120.0, 0.5);
        let (h, s, l) = to_hsl(st.colors[0].1);
        assert!((h - 120.0).abs() < 1.0 && (s - 0.5).abs() < 0.02);
        assert!((l - to_hsl(red).2).abs() < 0.01, "lightness kept");
        assert_eq!(st.colors[1].1, blue, "the other stays");
        st.colors = vec![(red, red), (blue, blue)];
        st.linked = true;
        let hb = to_hsl(blue).0;
        st.move_marker(0, 30.0, to_hsl(red).1);
        let turned = to_hsl(st.colors[1].1).0;
        let d = (turned - (hb + 30.0)).rem_euclid(360.0);
        assert!(d.min(360.0 - d) < 1.5, "{turned}");
    }

    #[test]
    fn harmony_and_reduction_change_the_targets() {
        use crate::palette_gen::to_hsl;
        let mut st = RecolorState::new(Vec::new());
        let cs = [
            Color::rgb8(200, 40, 40),
            Color::rgb8(205, 45, 42),
            Color::rgb8(40, 200, 40),
            Color::rgb8(128, 128, 128),
        ];
        st.colors = cs.iter().map(|c| (*c, *c)).collect();
        st.harmony = crate::palette_gen::Rule::Complementary;
        st.apply_harmony();
        let hues: Vec<f64> = st.colors.iter().map(|(_, t)| to_hsl(*t).0).collect();
        assert!(hues[0].abs() < 1.0 || (hues[0] - 360.0).abs() < 1.0);
        let opposite = |h: f64| {
            let d = (h - 180.0).rem_euclid(360.0);
            d.min(360.0 - d) < 2.0
        };
        assert!(opposite(hues[2]), "{hues:?}");
        assert_eq!(st.colors[3].1, cs[3], "grey stays grey");
        let mut st = RecolorState::new(Vec::new());
        st.colors = cs.iter().map(|c| (*c, *c)).collect();
        st.reduce_colors(3);
        assert_eq!(st.colors[1].1, cs[0], "the two near reds merge");
        st.reduce_colors(1);
        assert!(st.colors.iter().all(|(_, t)| *t == st.colors[0].1));
    }
}
