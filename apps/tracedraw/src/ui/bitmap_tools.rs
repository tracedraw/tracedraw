//! The tool buttons and tool groups of the standalone bitmap editor.

use crate::app::App;
use crate::bitmap_shape::BitmapShape;
use crate::i18n::tr;
use crate::pixel_edit::PixelTool;
use crate::theme::Tokens;
use egui::{Painter, Rect, Sense, Stroke, Ui, Vec2};

use super::bars::{Bar, Dock};
use super::pixel_mode::{GROUPS, SHORTCUTS};
use super::tips::RichTip;

const BREAKS: [usize; 4] = [1, 2, 5, 9];

pub(super) fn shortcut(tool: PixelTool) -> String {
    let Some((_, key, shift)) = SHORTCUTS.iter().find(|(kind, _, _)| *kind == tool) else {
        return String::new();
    };
    let (key, shift) = crate::pixel_edit_app::bitmap_tool_key(tool, *key, *shift);
    let name = key.symbol_or_name();
    if shift {
        format!("Shift+{name}")
    } else {
        name.to_string()
    }
}

pub(super) fn named(tool: PixelTool) -> String {
    let label = tr(tool.key());
    let key = shortcut(tool);
    if key.is_empty() {
        label
    } else {
        format!("{label} ({key})")
    }
}

#[derive(Clone, Copy)]
enum Choice {
    Tool(PixelTool),
    Shape(BitmapShape),
}

impl Choice {
    fn key(self) -> &'static str {
        match self {
            Self::Tool(tool) => tool.key(),
            Self::Shape(shape) => shape.key(),
        }
    }

    fn tip(self) -> String {
        let tool = match self {
            Self::Tool(tool) => tool,
            Self::Shape(_) => PixelTool::Shape,
        };
        tr(&format!("{}_tip", tool.key()))
    }

    fn shortcut(self) -> String {
        match self {
            Self::Tool(tool) => shortcut(tool),
            Self::Shape(_) => "Shift+F6".into(),
        }
    }

    fn choose(self, app: &mut App) {
        match self {
            Self::Tool(tool) => app.choose_bitmap_tool(tool),
            Self::Shape(shape) => app.choose_bitmap_shape(shape),
        }
    }

    fn draw(self, painter: &Painter, rect: Rect) {
        match self {
            Self::Tool(tool) => super::pixel_icons::draw(painter, rect, tool, Tokens::icon()),
            Self::Shape(shape) => draw_shape_icon(painter, rect, shape),
        }
    }
}

pub(super) fn draw_shape_icon(painter: &Painter, rect: Rect, shape: BitmapShape) {
    use super::icon_paint::Pen;
    let ink = Tokens::icon();
    let pen = Pen::new(painter, rect, ink, super::icons::accent(), Tokens::panel());
    let path = match shape {
        BitmapShape::Rect => "M4 5H20V19H4Z",
        BitmapShape::Ellipse => "M20.5 12a8.5 7 0 1 1 -17 0a8.5 7 0 1 1 17 0Z",
        BitmapShape::Triangle => "M12 4L21 19H3Z",
        BitmapShape::Polygon => "M12 3L21 9.5L17.5 20H6.5L3 9.5Z",
        BitmapShape::Star => {
            "M12 3L14.7 8.8L21 9.6L16.4 14L17.6 20.4L12 17.4L6.4 20.4L7.6 14L3 9.6L9.3 8.8Z"
        }
        BitmapShape::Line => "M4 20L20 4",
        BitmapShape::Custom => {
            "M12 20C10 18 3 14 3 9.5C3 4 9 3 12 7C15 3 21 4 21 9.5C21 14 14 18 12 20Z"
        }
    };
    pen.line(path, ink);
}

/// The tool a group's button shows.
fn shown_tool(pe: &crate::pixel_edit_app::PixelEdit, g: usize) -> PixelTool {
    let group = GROUPS[g];
    if group.contains(&pe.tool) {
        return pe.tool;
    }
    pe.group_pick
        .get(g)
        .copied()
        .filter(|t| group.contains(t))
        .unwrap_or(group[0])
}

/// The bitmap tools in the toolbox, docked at `dock`.
pub(super) fn toolbox(app: &mut App, ui: &mut Ui, dock: Dock) {
    crate::ui::bars::background(app, ui, Bar::Toolbox);
    let horizontal = dock.horizontal();
    let side = Tokens::tool_button();
    let mut body = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing = if horizontal {
            Vec2::new(1.0, 0.0)
        } else {
            Vec2::new(0.0, 1.0)
        };
        if dock != Dock::Floating {
            crate::ui::bars::grip(app, ui, Bar::Toolbox, horizontal);
        }
        for g in 0..GROUPS.len() {
            tool_button(app, ui, g, side, horizontal);
            if BREAKS.contains(&g) && dock != Dock::Floating {
                let (r, _) = if horizontal {
                    ui.allocate_exact_size(Vec2::new(5.0, side), Sense::hover())
                } else {
                    ui.allocate_exact_size(Vec2::new(side, 5.0), Sense::hover())
                };
                let st = Stroke::new(1.0, Tokens::border());
                if horizontal {
                    ui.painter()
                        .vline(r.center().x, r.y_range().shrink(4.0), st);
                } else {
                    ui.painter()
                        .hline(r.x_range().shrink(4.0), r.center().y, st);
                }
            }
        }
        if let Some(edit) = app.pixel_edit.as_deref_mut() {
            super::bitmap_colors::controls(ui, edit, side, horizontal);
        }
    };
    match dock {
        Dock::Top | Dock::Bottom => {
            crate::ui::overflow::row(ui, "bitmap_toolbox_row", |ui| {
                ui.horizontal(|ui| body(ui));
            });
        }
        Dock::Floating => {
            ui.horizontal_wrapped(|ui| body(ui));
        }
        Dock::Left | Dock::Right => {
            crate::ui::overflow::column(ui, "bitmap_toolbox_column", |ui| {
                ui.vertical(|ui| body(ui));
            });
        }
    }
}

pub(super) fn flyout_id() -> egui::Id {
    egui::Id::new("bitmap_toolbox_flyout")
}

pub(super) fn tool_button_id(group_root: PixelTool) -> egui::Id {
    egui::Id::new(("bitmap_toolbox_button", group_root.key()))
}

fn tool_button(app: &mut App, ui: &mut Ui, g: usize, side: f32, horizontal: bool) {
    let Some(pe) = app.pixel_edit.as_mut() else {
        return;
    };
    let group = GROUPS[g];
    let shown = shown_tool(pe, g);
    let active = group.contains(&pe.tool);
    let shape_group = shown == PixelTool::Shape;
    let choice = if shape_group {
        Choice::Shape(pe.bitmap_shape.kind)
    } else {
        Choice::Tool(shown)
    };
    let (_, layout_rect) = ui.allocate_space(Vec2::splat(side));
    let rect = Rect::from_center_size(layout_rect.center(), Vec2::splat(side));
    let resp = ui.interact(rect, tool_button_id(group[0]), Sense::click_and_drag());
    let name = tr(choice.key());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, active, &name));
    crate::theme::paint_icon_button(
        ui.painter(),
        rect,
        resp.hovered() || resp.has_focus(),
        active,
    );
    let icon = crate::theme::icon_in(side, Tokens::tool_button(), Tokens::tool_icon());
    choice.draw(
        ui.painter(),
        Rect::from_center_size(rect.center(), Vec2::splat(icon)),
    );
    let flyout = shape_group || group.len() > 1;
    if flyout {
        let p = rect.right_bottom() - Vec2::new(2.0, 2.0);
        ui.painter().add(egui::epaint::PathShape::convex_polygon(
            vec![p, p - Vec2::new(5.0, 0.0), p - Vec2::new(0.0, 5.0)],
            Tokens::icon(),
            Stroke::NONE,
        ));
    }
    let open: Option<usize> = ui.ctx().data(|d| d.get_temp(flyout_id())).flatten();
    let resp = if open.is_none() {
        let shortcut = choice.shortcut();
        let title = if shortcut.is_empty() {
            name
        } else {
            format!("{name} ({shortcut})")
        };
        resp.rich_tip(format!("{title}\n{}", choice.tip()))
    } else {
        resp
    };
    let arrow = Rect::from_min_max(rect.right_bottom() - Vec2::splat(10.0), rect.max);
    let on_arrow = resp
        .interact_pointer_pos()
        .is_some_and(|p| arrow.contains(p));
    let held = resp.is_pointer_button_down_on()
        && ui.input(|i| i.time - i.pointer.press_start_time().unwrap_or(i.time) >= 0.4);
    if resp.is_pointer_button_down_on() && !held {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
    }
    if flyout && ((resp.clicked() && on_arrow) || held || resp.secondary_clicked()) {
        ui.ctx().data_mut(|d| d.insert_temp(flyout_id(), Some(g)));
    } else if resp.clicked() && open != Some(g) {
        ui.ctx()
            .data_mut(|d| d.insert_temp::<Option<usize>>(flyout_id(), None));
        choice.choose(app);
    }
    if open == Some(g) {
        flyout_list(app, ui, g, rect, horizontal);
    }
}

pub(super) fn flyout_item_id(key: &str) -> egui::Id {
    egui::Id::new(("bitmap_tool_flyout_item", key))
}

/// A group's tools in a list beside its button: a click picks one.
fn flyout_list(app: &mut App, ui: &mut Ui, g: usize, button: Rect, horizontal: bool) {
    let at = if horizontal {
        button.left_bottom() + Vec2::new(0.0, 2.0)
    } else {
        button.right_top() + Vec2::new(2.0, 0.0)
    };
    let mut chosen = None;
    let shape_group = GROUPS[g] == [PixelTool::Shape];
    let shapes = BitmapShape::ALL
        .into_iter()
        .filter(|_| shape_group)
        .map(Choice::Shape);
    let tools = GROUPS[g]
        .iter()
        .copied()
        .filter(|_| !shape_group)
        .map(Choice::Tool);
    let current = app.pixel_edit.as_ref().map(|edit| edit.tool);
    let area = egui::Area::new(egui::Id::new(("bitmap_tool_flyout", g)))
        .fixed_pos(at)
        .order(egui::Order::Foreground)
        .fade_in(false)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                const NAME_LEFT: f32 = 34.0;
                const SHORTCUT_GAP: f32 = 14.0;
                const RIGHT_PAD: f32 = 10.0;
                ui.spacing_mut().item_spacing.y = 1.0;
                let painter = ui.painter();
                let rows = shapes
                    .chain(tools)
                    .map(|choice| {
                        let name = painter.layout_no_wrap(
                            tr(choice.key()),
                            egui::FontId::proportional(13.0),
                            Tokens::text(),
                        );
                        let shortcut = painter.layout_no_wrap(
                            choice.shortcut(),
                            egui::FontId::proportional(12.0),
                            Tokens::text_dim(),
                        );
                        (choice, name, shortcut)
                    })
                    .collect::<Vec<_>>();
                let (name_width, shortcut_width) = rows.iter().fold(
                    (0.0_f32, 0.0_f32),
                    |(name_width, shortcut_width), (_, name, shortcut)| {
                        (
                            name_width.max(name.size().x),
                            shortcut_width.max(shortcut.size().x),
                        )
                    },
                );
                let gap = if shortcut_width > 0.0 {
                    SHORTCUT_GAP
                } else {
                    0.0
                };
                let width = (NAME_LEFT + name_width + gap + shortcut_width + RIGHT_PAD).ceil();
                for (choice, name, shortcut) in rows {
                    let (_, r) = ui.allocate_space(Vec2::new(width, 28.0));
                    let resp = ui.interact(r, flyout_item_id(choice.key()), Sense::click());
                    let on = match choice {
                        Choice::Tool(tool) => current == Some(tool),
                        Choice::Shape(shape) => app.bitmap_shape_options().kind == shape,
                    };
                    resp.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::SelectableLabel,
                            true,
                            on,
                            name.text(),
                        )
                    });
                    crate::theme::paint_icon_button(
                        ui.painter(),
                        r,
                        resp.hovered() || resp.has_focus(),
                        on,
                    );
                    choice.draw(
                        ui.painter(),
                        Rect::from_center_size(
                            egui::pos2(r.left() + 16.0, r.center().y),
                            Vec2::splat(20.0),
                        ),
                    );
                    let name_pos = egui::Align2::LEFT_CENTER
                        .anchor_size(egui::pos2(r.left() + NAME_LEFT, r.center().y), name.size())
                        .min;
                    let shortcut_pos = egui::Align2::RIGHT_CENTER
                        .anchor_size(
                            egui::pos2(r.right() - RIGHT_PAD, r.center().y),
                            shortcut.size(),
                        )
                        .min;
                    ui.painter().galley(name_pos, name, Tokens::text());
                    ui.painter()
                        .galley(shortcut_pos, shortcut, Tokens::text_dim());
                    let resp = resp.rich_tip(choice.tip());
                    if resp.clicked() {
                        chosen = Some(choice);
                    }
                }
            });
        });
    let pressed_away = ui.input(|i| i.pointer.any_pressed())
        && ui
            .input(|i| i.pointer.interact_pos())
            .is_some_and(|p| !area.response.rect.contains(p) && !button.contains(p));
    if chosen.is_some() || pressed_away || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        ui.ctx()
            .data_mut(|d| d.insert_temp::<Option<usize>>(flyout_id(), None));
    }
    if let Some(choice) = chosen {
        choice.choose(app);
    }
}
