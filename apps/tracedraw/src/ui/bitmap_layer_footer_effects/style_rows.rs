//! Effect rows shared by the standalone bitmap layer lists.

use super::{Effect, LayerEffects};
use crate::i18n::tr;
use crate::theme::Tokens;
use crate::ui::pixel_layers::{draw_icon, LayerIcon};
use crate::ui::tips::RichTip;
use egui::{pos2, vec2, Align2, FontId, Id, Rect, Sense, Stroke, Ui};

const EFFECT_ROW: f32 = 22.0;

pub(in crate::ui) enum EffectRowAction {
    Select,
    Edit(Option<Effect>),
    Visibility { effect: Option<Effect>, shown: bool },
}

impl LayerEffects {
    pub(in crate::ui) fn rows_height(&self) -> f32 {
        (1 + self.items.len()) as f32 * EFFECT_ROW
    }
}

pub(in crate::ui) fn effect_rows_expanded(ui: &Ui, id: Id) -> bool {
    ui.data(|data| data.get_temp(id)).unwrap_or(true)
}

pub(in crate::ui) fn toggle_effect_rows(ui: &mut Ui, rect: Rect, id: Id) {
    let expanded = effect_rows_expanded(ui, id);
    let label = tr("pixel.section.effects");
    let button = ui
        .interact(rect, id.with("disclosure"), Sense::click())
        .rich_tip(&label);
    button.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Checkbox,
            button.enabled(),
            expanded,
            &label,
        )
    });
    let painter = ui.painter();
    crate::theme::paint_icon_button(painter, rect, button.hovered() || button.has_focus(), false);
    let icon = Rect::from_center_size(rect.center() - vec2(3.5, 0.0), vec2(12.0, 12.0));
    super::super::bitmap_layer_footer::draw_effects(painter, icon, Tokens::icon());
    let center = rect.center() + vec2(6.5, 0.0);
    let points = if expanded {
        [vec2(-2.5, -1.5), vec2(0.0, 1.0), vec2(2.5, -1.5)]
    } else {
        [vec2(-1.5, -2.5), vec2(1.0, 0.0), vec2(-1.5, 2.5)]
    };
    let stroke = Stroke::new(1.0, Tokens::icon());
    for pair in points.windows(2) {
        painter.line_segment([center + pair[0], center + pair[1]], stroke);
    }
    if button.clicked() {
        ui.data_mut(|data| data.insert_temp(id, !expanded));
    }
}

fn indent_row(row: Rect, indent: f32) -> Rect {
    Rect::from_min_max(
        pos2((row.left() + indent).min(row.right()), row.top()),
        row.max,
    )
}

pub(in crate::ui) fn draw_effect_rows(
    ui: &mut Ui,
    parent: Rect,
    id: Id,
    style: &LayerEffects,
    editable: bool,
) -> Option<EffectRowAction> {
    let mut action = None;
    let children = indent_row(parent, 22.0);
    let rows = std::iter::once((None, style.shown)).chain(
        style
            .items
            .iter()
            .map(|&(effect, shown)| (Some(effect), shown)),
    );
    for (index, (effect, shown)) in rows.enumerate() {
        let row = Rect::from_min_size(
            children.left_bottom() + vec2(0.0, index as f32 * EFFECT_ROW),
            vec2(children.width(), EFFECT_ROW),
        );
        if !ui.is_rect_visible(row) {
            continue;
        }
        let painter = ui.painter().with_clip_rect(row);
        let eye = Rect::from_min_size(row.left_top() + vec2(2.0, 1.0), vec2(20.0, 20.0));
        let label = tr(effect.map_or("pixel.section.effects", Effect::key));
        let body = Rect::from_min_max(pos2(eye.right() + 2.0, row.top()), row.max);
        let response = ui.interact(
            body,
            id.with(("row", effect.map(Effect::bit))),
            Sense::click(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::SelectableLabel,
                ui.is_enabled(),
                false,
                &label,
            )
        });
        if response.hovered() {
            painter.rect_filled(row, 0.0, Tokens::hovered_row());
        }
        if editable && response.double_clicked() {
            let target = effect.or_else(|| style.items.first().map(|&(first, _)| first));
            action = Some(EffectRowAction::Edit(target));
        } else if response.clicked() {
            action = Some(EffectRowAction::Select);
        }
        let eye_label = tr("bitmap.properties.effect_visible");
        let response = ui.interact(
            eye,
            id.with(("visible", effect.map(Effect::bit))),
            if editable {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Checkbox, editable, shown, &eye_label)
        });
        let response = response.rich_tip(&eye_label);
        crate::theme::paint_icon_button(&painter, eye, editable && response.hovered(), false);
        draw_icon(
            &painter,
            eye.shrink(3.0),
            if shown {
                LayerIcon::Shown
            } else {
                LayerIcon::Hidden
            },
            if shown {
                Tokens::icon()
            } else {
                Tokens::icon_off()
            },
        );
        if response.clicked() {
            action = Some(EffectRowAction::Visibility {
                effect,
                shown: !shown,
            });
        }
        let text_left = if effect.is_some() {
            body.left() + 30.0
        } else {
            let icon =
                Rect::from_center_size(pos2(body.left() + 8.0, row.center().y), vec2(14.0, 14.0));
            super::super::bitmap_layer_footer::draw_effects(&painter, icon, Tokens::icon());
            body.left() + 19.0
        };
        painter.text(
            pos2(text_left, row.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(12.0),
            if shown {
                Tokens::text()
            } else {
                Tokens::text_dim()
            },
        );
    }
    action
}
