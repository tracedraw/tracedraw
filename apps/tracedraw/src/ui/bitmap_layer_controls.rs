use super::btn_icons::{draw_b, B};
use super::keynav::ComboBox;
use super::pixel_layers::{draw_icon, LayerIcon};
use super::slider::{Settled, Slider};
use crate::app::App;
use crate::bitmap_layer_appearance::{self, appearance, BlendMode, Change, BLEND_MODES};
use crate::bitmap_layer_kind::{self, Kind};
use crate::bitmap_layer_locks::{self, Lock};
use crate::i18n::tr;
use crate::pixel_edit_app::PixelEdit;
use crate::theme::{paint_icon_button, Tokens};
use crate::ui::tips::RichTip;
use egui::{Color32, Painter, Rect, Sense, Ui, Vec2};
use tracedraw_core::{Layer, Shape, ShapeId, ShapeKind};

const KINDS: [(Kind, &str); 5] = [
    (Kind::Pixels, "bitmap.filter.pixels"),
    (Kind::Adjustment, "bitmap.filter.adjustment"),
    (Kind::Text, "tool.text"),
    (Kind::Shape, "bitmap.filter.shape"),
    (Kind::Embedded, "bitmap.filter.embedded"),
];

const LOCKS: [(Lock, &str); 5] = [
    (Lock::Transparency, "bitmap.lock.transparency"),
    (Lock::Pixels, "bitmap.lock.pixels"),
    (Lock::Position, "bitmap.lock.position"),
    (Lock::Page, "bitmap.lock.page"),
    (Lock::All, "bitmap.lock.all"),
];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum FilterBy {
    #[default]
    Kind,
    Name,
    Mode,
    Attribute,
    Selected,
}

impl FilterBy {
    const ALL: [Self; 5] = [
        Self::Kind,
        Self::Name,
        Self::Mode,
        Self::Attribute,
        Self::Selected,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Kind => "bitmap.filter.kind",
            Self::Name => "pixel.layer.rename",
            Self::Mode => "bitmap.layer.blend",
            Self::Attribute => "bitmap.filter.attribute",
            Self::Selected => "bitmap.filter.selected",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Attribute {
    Visible,
    Hidden,
    Locked,
    Unlocked,
}

impl Attribute {
    const ALL: [Self; 4] = [Self::Visible, Self::Hidden, Self::Locked, Self::Unlocked];

    fn key(self) -> &'static str {
        match self {
            Self::Visible => "bitmap.filter.visible",
            Self::Hidden => "pixel.layer.hidden",
            Self::Locked => "bitmap.filter.locked",
            Self::Unlocked => "bitmap.filter.unlocked",
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Filter {
    by: FilterBy,
    kinds: [bool; KINDS.len()],
    name: String,
    mode: Option<BlendMode>,
    attribute: Option<Attribute>,
    paused: bool,
}

impl Filter {
    pub(super) fn active(&self) -> bool {
        !self.paused && self.has_condition()
    }

    fn has_condition(&self) -> bool {
        match self.by {
            FilterBy::Kind => self.kinds.contains(&true),
            FilterBy::Name => !self.name.trim().is_empty(),
            FilterBy::Mode => self.mode.is_some(),
            FilterBy::Attribute => self.attribute.is_some(),
            FilterBy::Selected => true,
        }
    }

    fn clear(&mut self) {
        let by = if self.by == FilterBy::Selected {
            FilterBy::Kind
        } else {
            self.by
        };
        *self = Self {
            by,
            ..Self::default()
        };
    }

    fn show(ui: &mut Ui, instance: u64) -> Self {
        let id = ui.make_persistent_id(("bitmap_layer_filter", instance));
        let mut filter = ui.data(|d| d.get_temp::<Self>(id)).unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let title = tr("bitmap.filter.title");
            let shown = tr(filter.by.key());
            let width = if filter.by == FilterBy::Kind {
                let buttons = (KINDS.len() + 2) as f32 * (Tokens::prop_button() + 2.0);
                (ui.available_width() - buttons).clamp(68.0, 96.0)
            } else {
                96.0
            };
            let response = ComboBox::from_id_salt(id.with("by"))
                .width(width)
                .truncate()
                .selected_text(&shown)
                .show_ui(ui, |ui| {
                    for by in FilterBy::ALL {
                        ui.selectable_value(&mut filter.by, by, tr(by.key()));
                    }
                })
                .response
                .rich_tip(&title);
            label_combo(&response, &title, &shown);
            match filter.by {
                FilterBy::Kind => {
                    for ((kind, key), on) in KINDS.into_iter().zip(&mut filter.kinds) {
                        let label = format!("{} {}", tr("bitmap.filter.by_kind"), tr(key));
                        if toggle(ui, id.with(key), &label, true, *on, |p, r, ink| {
                            draw_kind(p, r, kind, ink);
                        }) {
                            *on = !*on;
                        }
                    }
                }
                FilterBy::Name => {
                    ui.add(
                        egui::TextEdit::singleline(&mut filter.name)
                            .id(id.with("name"))
                            .desired_width(108.0)
                            .hint_text(tr("bitmap.filter.name_hint")),
                    );
                }
                FilterBy::Mode => {
                    blend_combo(ui, id.with("mode"), &mut filter.mode, 116.0, true);
                }
                FilterBy::Attribute => {
                    let shown = tr(filter.attribute.map_or("bitmap.filter.any", Attribute::key));
                    let response = ComboBox::from_id_salt(id.with("attribute"))
                        .width(100.0)
                        .truncate()
                        .selected_text(&shown)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut filter.attribute,
                                None,
                                tr("bitmap.filter.any"),
                            );
                            for value in Attribute::ALL {
                                ui.selectable_value(
                                    &mut filter.attribute,
                                    Some(value),
                                    tr(value.key()),
                                );
                            }
                        })
                        .response;
                    label_combo(&response, &tr(FilterBy::Attribute.key()), &shown);
                }
                FilterBy::Selected => {}
            }
            let (key, icon) = if filter.paused {
                ("bitmap.filter.resume", B::Play)
            } else {
                ("bitmap.filter.pause", B::Pause)
            };
            if toggle(
                ui,
                id.with("pause"),
                &tr(key),
                filter.has_condition() || filter.paused,
                filter.paused,
                |p, r, ink| draw_b(p, r, icon, ink),
            ) {
                filter.paused = !filter.paused;
            }
            let label = tr("font_list.filter_clear");
            if toggle(
                ui,
                id.with("clear"),
                &label,
                filter.has_condition() || filter.paused,
                false,
                |p, r, ink| {
                    draw_b(p, r, B::Clear, ink);
                },
            ) {
                filter.clear();
            }
        });
        ui.data_mut(|d| d.insert_temp(id, filter.clone()));
        filter
    }

    fn matches_name(&self, name: &str) -> bool {
        name.to_lowercase()
            .contains(&self.name.trim().to_lowercase())
    }

    fn matches_attribute(&self, visible: bool, locked: impl FnOnce() -> bool) -> bool {
        match self.attribute {
            Some(Attribute::Visible) => visible,
            Some(Attribute::Hidden) => !visible,
            Some(Attribute::Locked) => locked(),
            Some(Attribute::Unlocked) => !locked(),
            None => true,
        }
    }

    pub(super) fn matches_draft(&self, layer: &Layer, edit: &PixelEdit) -> bool {
        if !self.active() {
            return true;
        }
        let Some(component) = edit.pi.layers.get(edit.pi.active) else {
            return false;
        };
        match self.by {
            FilterBy::Kind => KINDS
                .into_iter()
                .zip(self.kinds)
                .any(|((kind, _), on)| on && bitmap_layer_kind::matches_image(&edit.pi, kind)),
            FilterBy::Name => {
                self.matches_name(&super::bitmap_pixel_layer_list::draft_name(component))
            }
            FilterBy::Mode => self.mode.is_none_or(|mode| component.merge == mode),
            FilterBy::Attribute => self
                .matches_attribute(layer.visible && component.visible, || {
                    layer.locked || component.locked
                }),
            FilterBy::Selected => true,
        }
    }

    pub(super) fn matches(
        &self,
        app: &App,
        layer: &Layer,
        shape: &Shape,
        inspected: Option<ShapeId>,
    ) -> bool {
        if !self.active() {
            return true;
        }
        match self.by {
            FilterBy::Kind => KINDS.into_iter().zip(self.kinds).any(|((kind, _), on)| {
                if !on {
                    return false;
                }
                let live = app
                    .pixel_edit
                    .as_ref()
                    .filter(|edit| edit.edits_document_picture() && edit.shape == shape.id);
                live.map_or_else(
                    || bitmap_layer_kind::matches(shape, kind),
                    |edit| bitmap_layer_kind::matches_image(&edit.pi, kind),
                )
            }),
            FilterBy::Name => self.matches_name(&super::bitmap_layers::picture_name(shape)),
            FilterBy::Mode => self.mode.is_none_or(|mode| appearance(shape).blend == mode),
            FilterBy::Attribute => self.matches_attribute(layer.visible && shape.visible, || {
                layer.locked
                    || LOCKS
                        .into_iter()
                        .any(|(lock, _)| bitmap_layer_locks::is_set(shape, lock))
            }),
            FilterBy::Selected => {
                inspected == Some(shape.id) || super::bitmap_layers::picture_selected(app, shape.id)
            }
        }
    }
}

pub(super) enum Edit {
    Appearance(Change),
    Lock(Lock, bool),
}

enum Adjustment {
    Preview(Change),
    Commit(Change),
}

pub(super) fn show(ui: &mut Ui, app: &App, selected: Option<ShapeId>) -> (Filter, Option<Edit>) {
    let filter = Filter::show(ui, app.engine.instance());
    ui.add_space(2.0);
    let target = selected
        .and_then(|id| app.doc().shape(id).ok())
        .filter(|(_, shape)| matches!(shape.kind, ShapeKind::Bitmap { .. }));
    let picture_selected = !super::bitmap_layer_properties::component_selected(ui.ctx(), app);
    let editable =
        picture_selected && target.is_some_and(|(layer, shape)| !layer.locked && !shape.locked);
    let values = target.map_or_else(Default::default, |(_, shape)| appearance(shape));
    let id = ui.make_persistent_id(("bitmap_layer_appearance", app.engine.instance(), selected));
    let mode_control = |ui: &mut Ui| {
        ui.add_enabled_ui(editable, |ui| {
            let mut value = Some(values.blend);
            let hovered = blend_combo(
                ui,
                id.with("blend"),
                &mut value,
                ui.available_width().min(132.0),
                false,
            );
            if let Some(mode) = value.filter(|mode| *mode != values.blend) {
                Some(Adjustment::Commit(Change::Blend(mode)))
            } else {
                hovered
                    .filter(|mode| editable && *mode != values.blend)
                    .map(|mode| Adjustment::Preview(Change::Blend(mode)))
            }
        })
        .inner
    };
    let side = Tokens::prop_button();
    let lock_width = side * LOCKS.len() as f32 + 2.0 * (LOCKS.len() - 1) as f32;
    let (blend, opacity) = appearance_row(ui, lock_width, mode_control, |ui| {
        percent(
            ui,
            editable,
            id.with("opacity"),
            "pixel.opt.opacity",
            values.opacity,
            Change::Opacity,
        )
    });
    let (lock, fill) = appearance_row(
        ui,
        lock_width,
        |ui| locks(ui, id, target, picture_selected),
        |ui| {
            percent(
                ui,
                editable,
                id.with("fill"),
                "effect.fill_opacity",
                values.fill,
                Change::Fill,
            )
        },
    );
    let (preview, edit) = match blend.or(opacity).or(fill) {
        Some(Adjustment::Preview(change)) => (selected.map(|id| (id, change)), None),
        Some(Adjustment::Commit(change)) => (None, Some(Edit::Appearance(change))),
        None => (None, None),
    };
    bitmap_layer_appearance::stage_preview(ui.ctx(), app, preview);
    (filter, lock.or(edit))
}

fn appearance_row<L, R>(
    ui: &mut Ui,
    left_width: f32,
    left: impl FnOnce(&mut Ui) -> L,
    right: impl FnOnce(&mut Ui) -> R,
) -> (L, R) {
    if ui.available_width() < left_width + 120.0 {
        return (left(ui), right(ui));
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let left = ui.allocate_ui_with_layout(
            egui::vec2(left_width, Tokens::prop_button() + 8.0),
            egui::Layout::left_to_right(egui::Align::Center),
            left,
        );
        (left.inner, right(ui))
    })
    .inner
}

fn blend_combo(
    ui: &mut Ui,
    id: egui::Id,
    value: &mut Option<BlendMode>,
    width: f32,
    any: bool,
) -> Option<BlendMode> {
    let title = tr("bitmap.layer.blend");
    let shown = tr(value.map_or("bitmap.filter.any", mode_key));
    let mut hovered = None;
    let response = ComboBox::from_id_salt(id)
        .width(width)
        .truncate()
        .height(320.0)
        .selected_text(&shown)
        .show_ui(ui, |ui| {
            ui.set_min_width(134.0);
            if any {
                ui.selectable_value(value, None, tr("bitmap.filter.any"));
            }
            for mode in BLEND_MODES {
                let row = ui.selectable_value(value, Some(mode), tr(mode_key(mode)));
                if !any && row.hovered() {
                    hovered = Some(mode);
                }
            }
        })
        .response
        .rich_tip(&title);
    label_combo(&response, &title, &shown);
    hovered
}

fn label_combo(response: &egui::Response, title: &str, shown: &str) {
    response.widget_info(|| {
        let mut info =
            egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, response.enabled(), title);
        info.current_text_value = Some(shown.to_owned());
        info
    });
}

pub(super) fn mode_key(mode: BlendMode) -> &'static str {
    match mode {
        BlendMode::Normal => "docker.mockup_blend_normal",
        BlendMode::IfDarker => "bitmap.blend.darken",
        BlendMode::Multiply => "docker.mockup_blend_multiply",
        BlendMode::ColorBurn => "bitmap.blend.color_burn",
        BlendMode::IfLighter => "bitmap.blend.lighten",
        BlendMode::Screen => "bitmap.blend.screen",
        BlendMode::ColorDodge => "bitmap.blend.color_dodge",
        BlendMode::Overlay => "bitmap.blend.overlay",
        BlendMode::SoftLight => "bitmap.blend.soft_light",
        BlendMode::HardLight => "bitmap.blend.hard_light",
        BlendMode::Difference => "bitmap.blend.difference",
        BlendMode::Exclusion => "bitmap.blend.exclusion",
        BlendMode::Hue => "fxp.hue",
        BlendMode::Saturation => "fxp.saturation",
        BlendMode::Color => "docker.color",
        BlendMode::Lightness => "fxp.lightness",
        _ => "docker.mockup_blend_normal",
    }
}

fn percent(
    ui: &mut Ui,
    enabled: bool,
    id: egui::Id,
    key: &str,
    old: f64,
    change: impl FnOnce(f64) -> Change,
) -> Option<Adjustment> {
    let staged = ui.data(|d| d.get_temp::<f32>(id));
    let mut value = staged.unwrap_or((old * 100.0) as f32);
    let width = super::docker_form::fit_w(ui, f32::INFINITY);
    let slider = Slider::new(&mut value, 0.0..=100.0)
        .label(tr(key))
        .suffix(" %")
        .integer()
        .ticks(false)
        .width((width - super::field::DEFAULT_WIDTH - 6.0).max(32.0));
    let response = ui.push_id(id, |ui| ui.add_enabled(enabled, slider)).inner;
    let fraction = f64::from(value) / 100.0;
    let changed = (fraction - old).abs() > 1e-4;
    if enabled && response.is_pointer_button_down_on() {
        ui.data_mut(|d| d.insert_temp(id, value));
        return changed.then(|| Adjustment::Preview(change(fraction)));
    }
    ui.data_mut(|d| d.remove::<f32>(id));
    let released = staged.is_some() && ui.input(|i| i.pointer.primary_released());
    (enabled && (released || response.settled()) && changed)
        .then(|| Adjustment::Commit(change(fraction)))
}

fn locks(
    ui: &mut Ui,
    id: egui::Id,
    target: Option<(&Layer, &Shape)>,
    picture_selected: bool,
) -> Option<Edit> {
    let mut change = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (lock, key) in LOCKS {
            let enabled = picture_selected
                && target.is_some_and(|(layer, shape)| {
                    !layer.locked
                        && (lock == Lock::All || !shape.locked)
                        && !(bitmap_layer_locks::is_background(shape)
                            && bitmap_layer_locks::protects_background(lock))
                });
            let on = target.is_some_and(|(_, shape)| bitmap_layer_locks::is_set(shape, lock));
            if toggle(ui, id.with(key), &tr(key), enabled, on, |p, r, ink| {
                draw_lock(p, r, lock, ink);
            }) {
                change = Some(Edit::Lock(lock, !on));
            }
        }
    });
    change
}

pub(super) fn draw_kind(p: &Painter, r: Rect, kind: Kind, ink: Color32) {
    match kind {
        Kind::Pixels => draw_b(p, r, B::Picture, ink),
        Kind::Adjustment => draw_icon(p, r, LayerIcon::Adjustment, ink),
        Kind::Text => draw_icon(p, r, LayerIcon::TextLayer, ink),
        Kind::Shape => draw_b(p, r, B::Border, ink),
        Kind::Embedded => draw_b(p, r, B::Field, ink),
    }
}

fn draw_lock(p: &Painter, r: Rect, lock: Lock, ink: Color32) {
    match lock {
        Lock::Transparency => draw_b(p, r, B::Cells, ink),
        Lock::Pixels => draw_b(p, r, B::Pencil, ink),
        Lock::Position => super::pixel_icons::draw(p, r, crate::pixel_edit::PixelTool::Move, ink),
        Lock::Page => draw_b(p, r, B::Page, ink),
        Lock::All => draw_icon(p, r, LayerIcon::Locked, ink),
    }
}

fn toggle(
    ui: &mut Ui,
    id: egui::Id,
    label: &str,
    enabled: bool,
    on: bool,
    draw: impl FnOnce(&Painter, Rect, Color32),
) -> bool {
    let (_, r) = ui.allocate_space(Vec2::splat(Tokens::prop_button()));
    let button = ui
        .interact(
            r,
            id,
            if enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        )
        .rich_tip_always(label);
    button
        .widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, on, label));
    let painter = ui.painter();
    paint_icon_button(painter, r, enabled && button.hovered(), on);
    if button.has_focus() {
        painter.rect_stroke(
            r,
            0.0,
            egui::Stroke::new(1.0, Tokens::selected_row_line()),
            egui::StrokeKind::Inside,
        );
    }
    draw(
        painter,
        Rect::from_center_size(r.center(), Vec2::splat(Tokens::prop_icon())),
        super::propbar::icon_color(enabled),
    );
    enabled && button.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitmap_layer_appearance;
    use image::{Rgba, RgbaImage};
    use tracedraw_core::Command;

    fn add_picture(app: &mut App, name: &str) -> ShapeId {
        let image = RgbaImage::from_pixel(8, 8, Rgba([36, 72, 108, 255]));
        assert!(app.insert_bitmap_picture(image, Some(app.page_rect().center())));
        let Some(id) = app.selection.first().copied() else {
            panic!("the inserted picture is selected");
        };
        app.run(Command::SetShapeName {
            shape: id,
            name: Some(name.into()),
        });
        id
    }

    fn add_embedded_picture(app: &mut App, name: &str) -> ShapeId {
        let image = RgbaImage::from_pixel(8, 8, Rgba([120, 80, 40, 255]));
        assert!(app.insert_embedded_bitmap(image, Some(app.page_rect().center()), name.into(),));
        app.selection
            .first()
            .copied()
            .unwrap_or_else(|| panic!("the inserted embedded picture is selected"))
    }

    fn matches(app: &App, filter: &Filter, id: ShapeId, inspected: Option<ShapeId>) -> bool {
        let (layer, shape) = app.doc().shape(id).expect("picture is in the document");
        filter.matches(app, layer, shape, inspected)
    }

    #[test]
    fn appearance_controls_are_disabled_without_a_bitmap_row() {
        use egui::accesskit::Role;
        use tracedraw_core::Rect;

        let mut app = App::headless();
        app.open_bitmap_editor();
        let layer = app.active_layer().expect("current drawing layer");
        let id = app.engine.new_shape_id();
        app.run(Command::AddShape {
            layer,
            shape: Shape::new(
                id,
                ShapeKind::Rect {
                    rect: Rect::new(10.0, 10.0, 20.0, 20.0),
                    radius: 0.0,
                    corners: None,
                },
            ),
        });
        let ctx = crate::theme::ui_context();
        ctx.enable_accesskit();
        let label = tr("bitmap.layer.blend");
        for selected in [Some(id), None] {
            let mut group = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(360.0, 300.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    group = Some(ui.make_persistent_id((
                        "bitmap_layer_appearance",
                        app.engine.instance(),
                        selected,
                    )));
                    assert!(show(ui, &app, selected).1.is_none());
                },
            );
            output.textures_delta.clear();
            let group = group.expect("layer controls drawn");
            for (_, key) in LOCKS {
                assert!(ctx
                    .read_response(group.with(key))
                    .is_some_and(|response| { !response.sense.senses_click() }));
            }
            let nodes = output
                .platform_output
                .accesskit_update
                .expect("accessible controls")
                .nodes;
            let combo = nodes.iter().find(|(_, node)| {
                node.role() == Role::ComboBox && node.label() == Some(label.as_str())
            });
            assert!(combo.is_some_and(|(_, node)| node.is_disabled()));
        }
    }

    #[test]
    fn lock_buttons_emit_their_own_toggle_and_only_full_lock_can_be_cleared_while_locked() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let picture = add_picture(&mut app, "Indigo");
        let ctx = crate::theme::ui_context();
        let frame = |app: &App, events| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(360.0, 300.0),
                )),
                events,
                ..Default::default()
            };
            let mut result = None;
            let mut output = ctx.run_ui(input, |ui| {
                let id = ui.make_persistent_id((
                    "bitmap_layer_appearance",
                    app.engine.instance(),
                    Some(picture),
                ));
                result = Some((id, show(ui, app, Some(picture)).1));
            });
            output.textures_delta.clear();
            result.expect("layer controls drawn")
        };
        let click = |app: &App, key: &str| {
            let (group, _) = frame(app, Vec::new());
            let pos = ctx.read_response(group.with(key)).expect(key).rect.center();
            let pointer = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(app, vec![egui::Event::PointerMoved(pos), pointer(true)]);
            frame(app, vec![pointer(false)]).1
        };
        for (lock, key) in LOCKS {
            assert!(matches!(click(&app, key), Some(Edit::Lock(picked, true)) if picked == lock));
            assert!(bitmap_layer_locks::set(&mut app, picture, lock, true));
        }
        for (_, key) in LOCKS.into_iter().filter(|(lock, _)| *lock != Lock::All) {
            assert!(click(&app, key).is_none());
        }
        for (lock, key) in LOCKS.into_iter().rev() {
            assert!(matches!(click(&app, key), Some(Edit::Lock(picked, false)) if picked == lock));
            assert!(bitmap_layer_locks::set(&mut app, picture, lock, false));
        }
    }

    #[test]
    fn layer_filters_match_kind_name_blend_visibility_and_selection() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let pixels = add_picture(&mut app, "Indigo");
        let embedded = add_embedded_picture(&mut app, "Jade");

        let all = Filter::default();
        assert!(matches(&app, &all, pixels, None));
        assert!(matches(&app, &all, embedded, None));

        let mut kind = Filter::default();
        kind.kinds[4] = true;
        assert!(!matches(&app, &kind, pixels, None));
        assert!(matches(&app, &kind, embedded, None));

        let name = Filter {
            by: FilterBy::Name,
            name: " jade ".into(),
            ..Filter::default()
        };
        assert!(!matches(&app, &name, pixels, None));
        assert!(matches(&app, &name, embedded, None));

        assert!(bitmap_layer_appearance::set_blend(
            &mut app,
            pixels,
            BlendMode::Multiply,
        ));
        let blend = Filter {
            by: FilterBy::Mode,
            mode: Some(BlendMode::Multiply),
            ..Filter::default()
        };
        assert!(matches(&app, &blend, pixels, None));
        assert!(!matches(&app, &blend, embedded, None));

        app.run(Command::SetVisible {
            shapes: vec![embedded],
            visible: false,
        });
        let hidden = Filter {
            by: FilterBy::Attribute,
            attribute: Some(Attribute::Hidden),
            ..Filter::default()
        };
        assert!(!matches(&app, &hidden, pixels, None));
        assert!(matches(&app, &hidden, embedded, None));

        app.select(vec![pixels]);
        let selected = Filter {
            by: FilterBy::Selected,
            ..Filter::default()
        };
        assert!(matches(&app, &selected, pixels, None));
        assert!(!matches(&app, &selected, embedded, None));
    }
}
