//! Font Preview docker, progressive catalog rows and transient state.

use std::collections::HashSet;

/// Transient input and progressive catalog loading for Font Preview.
#[derive(Debug, Default)]
pub struct FontPreviewState {
    /// None until edited; an explicitly empty sample stays empty.
    pub sample_text: Option<String>,
    pub filter: String,
    pub loaded_all: usize,
    paging_filter: String,
    paging_scroll_armed: bool,
}

impl FontPreviewState {
    pub fn sample_text(&self) -> String {
        self.sample_text
            .clone()
            .unwrap_or_else(|| crate::i18n::tr("font_sampler.default_text"))
    }

    /// Call before loading rows after editing the filter.
    pub fn reset_paging_if_filter_changed(&mut self) {
        if self.paging_filter != self.filter {
            self.loaded_all = 0;
            self.paging_filter.clone_from(&self.filter);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FontGroups {
    pub favorites: Vec<String>,
    pub recent: Vec<String>,
    pub all: Vec<String>,
}

/// Group a filtered catalog in priority order, with at most five recents.
pub fn group_font_families(
    all: &[String],
    favorites: &[String],
    recent: &[String],
    query: &str,
) -> FontGroups {
    let query = query.to_lowercase();
    let matches = |family: &&String| family.to_lowercase().contains(&query);
    let mut seen = HashSet::new();
    let mut favorites: Vec<_> = favorites
        .iter()
        .filter(matches)
        .filter(|family| seen.insert((*family).clone()))
        .cloned()
        .collect();
    favorites.sort_unstable();
    let recent = recent
        .iter()
        .filter(matches)
        .filter(|family| seen.insert((*family).clone()))
        .take(5)
        .cloned()
        .collect();
    let mut all: Vec<_> = all
        .iter()
        .filter(matches)
        .filter(|family| seen.insert((*family).clone()))
        .cloned()
        .collect();
    all.sort_unstable();
    FontGroups {
        favorites,
        recent,
        all,
    }
}

/// Round up to fill the viewport, even when its final row is partial.
pub fn initial_batch_size(viewport_height: f32, row_height: f32) -> usize {
    if !viewport_height.is_finite() || !row_height.is_finite() || row_height <= 0.0 {
        return 1;
    }
    ((viewport_height / row_height).ceil() as usize).max(1)
}

pub fn next_batch_end(loaded: usize, total: usize, page_size: usize) -> usize {
    loaded.saturating_add(page_size).min(total)
}

fn grid_columns(columns: usize) -> usize {
    columns.clamp(1, 5)
}

fn grid_row_count(item_count: usize, columns: usize) -> usize {
    let columns = grid_columns(columns);
    item_count.div_ceil(columns)
}

fn initial_grid_batch_size(viewport_height: f32, row_height: f32, columns: usize) -> usize {
    initial_batch_size(viewport_height, row_height).saturating_mul(grid_columns(columns))
}

fn grid_item_rect(area: egui::Rect, index: usize, columns: usize, row_height: f32) -> egui::Rect {
    let columns = grid_columns(columns);
    let width = area.width() / columns as f32;
    let column = index % columns;
    let row = index / columns;
    egui::Rect::from_min_size(
        area.min + egui::vec2(column as f32 * width, row as f32 * row_height),
        egui::vec2(width, row_height),
    )
}

/// A snapshot carried from a preview row to the canvas.
#[derive(Debug, Clone)]
pub struct FontPreviewDrag {
    pub family: String,
    pub sample: String,
}

const ROW_HEIGHT: f32 = 64.0;
const PREVIEW_BUDGET: std::time::Duration = std::time::Duration::from_millis(8);

/// Compare fonts without changing the new-text defaults on an unselected click.
pub fn font_preview_docker(app: &mut crate::app::App, ui: &mut egui::Ui) {
    use crate::i18n::tr;
    let mut sample = app.font_preview.sample_text();
    ui.label(tr("font_preview.sample"));
    if ui
        .add(
            egui::TextEdit::singleline(&mut sample)
                .id(egui::Id::new("font_preview_sample"))
                .desired_width(f32::INFINITY),
        )
        .changed()
    {
        app.font_preview.sample_text = Some(sample.clone());
    }
    ui.label(tr("font_preview.search"));
    ui.add(
        egui::TextEdit::singleline(&mut app.font_preview.filter)
            .id(egui::Id::new("font_preview_filter"))
            .hint_text(tr("font_preview.search_hint"))
            .desired_width(f32::INFINITY),
    );
    app.settings.font_preview_columns = app.settings.font_preview_columns.clamp(1, 5);
    ui.horizontal(|ui| {
        ui.label(tr("font_preview.columns"));
        egui::ComboBox::from_id_salt("font_preview_columns")
            .selected_text(app.settings.font_preview_columns.to_string())
            .show_ui(ui, |ui| {
                for columns in 1..=5 {
                    ui.selectable_value(
                        &mut app.settings.font_preview_columns,
                        columns,
                        columns.to_string(),
                    );
                }
            });
    });
    let columns = usize::from(app.settings.font_preview_columns);
    app.font_previews.refresh();
    let groups = group_font_families(
        &app.font_families,
        &app.settings.font_preview_favorites,
        &app.settings.recent_fonts,
        &app.font_preview.filter,
    );
    let reset = app.font_preview.paging_filter != app.font_preview.filter;
    app.font_preview.reset_paging_if_filter_changed();
    if reset {
        app.font_preview.paging_scroll_armed = false;
    } else {
        app.font_preview.loaded_all = app.font_preview.loaded_all.min(groups.all.len());
    }
    let start = web_time::Instant::now();
    let mut apply = None;
    let mut favorite = None;
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt("font_preview_fonts")
        .auto_shrink([false, false]);
    if reset || !app.font_preview.paging_scroll_armed {
        // Ignore momentum left over from the previous filter/group layout.
        scroll = scroll.vertical_scroll_offset(0.0);
    }
    scroll.show_viewport(ui, |ui, viewport| {
        // A wheel at an exactly filled viewport must load the next batch even
        // before the scroll area has any overflow to move through.
        let scroll_forward = ui.input(|input| {
            input
                .pointer
                .hover_pos()
                .is_some_and(|p| ui.clip_rect().contains(p))
                && input.events.iter().any(|event| {
                    matches!(event,
                    egui::Event::MouseWheel { delta, modifiers, .. }
                    if delta.y < 0.0 && !modifiers.ctrl && !modifiers.command)
                })
        });
        let dragging_scroll = ui.input(|input| {
            input.pointer.primary_down()
                && input
                    .pointer
                    .hover_pos()
                    .is_some_and(|p| ui.clip_rect().expand2(egui::vec2(16.0, 0.0)).contains(p))
        });
        app.font_preview.paging_scroll_armed |= scroll_forward || dragging_scroll;
        for (key, families) in [
            ("font_preview.favorites", &groups.favorites),
            ("font_preview.recent", &groups.recent),
            ("font_preview.all", &groups.all),
        ] {
            if families.is_empty() {
                continue;
            }
            ui.label(egui::RichText::new(tr(key)).strong());
            let count = if key == "font_preview.all" {
                if app.font_preview.loaded_all == 0 {
                    app.font_preview.loaded_all = initial_grid_batch_size(
                        ui.clip_rect().bottom() - ui.cursor().top(),
                        ROW_HEIGHT,
                        columns,
                    )
                    .min(families.len());
                } else if app.font_preview.paging_scroll_armed
                    && (viewport.min.y > 0.0 || scroll_forward)
                    && ui.cursor().top()
                        + grid_row_count(app.font_preview.loaded_all, columns) as f32 * ROW_HEIGHT
                        <= ui.clip_rect().bottom() + ROW_HEIGHT
                {
                    app.font_preview.loaded_all = next_batch_end(
                        app.font_preview.loaded_all,
                        families.len(),
                        initial_grid_batch_size(viewport.height(), ROW_HEIGHT, columns),
                    );
                }
                app.font_preview.loaded_all
            } else {
                families.len()
            };
            let (area, _) = ui.allocate_exact_size(
                egui::vec2(
                    ui.available_width(),
                    grid_row_count(count, columns) as f32 * ROW_HEIGHT,
                ),
                egui::Sense::hover(),
            );
            let near = ui.clip_rect().expand(ROW_HEIGHT);
            let first_row = ((near.top() - area.top()) / ROW_HEIGHT).floor().max(0.0) as usize;
            let end_row = (((near.bottom() - area.top()) / ROW_HEIGHT).ceil().max(0.0) as usize)
                .min(grid_row_count(count, columns));
            for row_index in first_row..end_row {
                for column_index in 0..columns {
                    let index = row_index * columns + column_index;
                    let Some(family) = families.get(index).filter(|_| index < count) else {
                        continue;
                    };
                    let rect = grid_item_rect(area, index, columns, ROW_HEIGHT);
                    let star_rect = egui::Rect::from_min_max(
                        egui::pos2((rect.right() - 30.0).max(rect.left()), rect.top()),
                        rect.right_bottom(),
                    );
                    let row_rect = egui::Rect::from_min_max(
                        rect.min,
                        egui::pos2(star_rect.left(), rect.bottom()),
                    );
                    let row = ui.interact(
                        row_rect,
                        egui::Id::new(("font_preview", "row", family.as_str())),
                        egui::Sense::click_and_drag(),
                    );
                    row.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, family)
                    });
                    let payload = FontPreviewDrag {
                        family: family.clone(),
                        sample: sample.clone(),
                    };
                    if !payload.family.is_empty() && !payload.sample.trim().is_empty() {
                        row.dnd_set_drag_payload(payload);
                    }
                    if row.clicked() {
                        apply = Some(family.clone());
                    }
                    let starred = app.settings.font_preview_favorites.contains(family);
                    let star = ui.interact(
                        star_rect,
                        egui::Id::new(("font_preview", "star", family.as_str())),
                        egui::Sense::click(),
                    );
                    let star_label = tr(if starred {
                        "font_preview.remove_favorite"
                    } else {
                        "font_preview.add_favorite"
                    });
                    star.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &star_label)
                    });
                    if star.clone().on_hover_text(star_label).clicked() {
                        favorite = Some(family.clone());
                    }
                    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                    if row.hovered() || row.has_focus() {
                        painter.rect_filled(row_rect, 2.0, ui.visuals().widgets.hovered.bg_fill);
                    }
                    painter.text(
                        star_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        if starred { "★" } else { "☆" },
                        egui::FontId::proportional(19.0),
                        ui.visuals().text_color(),
                    );
                    let text_painter = painter.with_clip_rect(row_rect.intersect(ui.clip_rect()));
                    text_painter.text(
                        row_rect.min + egui::vec2(5.0, 3.0),
                        egui::Align2::LEFT_TOP,
                        family,
                        egui::FontId::proportional(11.0),
                        ui.visuals().weak_text_color(),
                    );
                    if start.elapsed() < PREVIEW_BUDGET {
                        let ppp = ui.ctx().pixels_per_point();
                        if let Some(picture) = app.font_previews.picture(
                            ui.ctx(),
                            family,
                            &sample,
                            (false, false),
                            24.0 * ppp,
                        ) {
                            let size = picture.texture.size_vec2() / ppp;
                            let image_rect = egui::Rect::from_min_size(
                                row_rect.min + egui::vec2(5.0, 22.0),
                                size,
                            );
                            text_painter.image(
                                picture.texture.id(),
                                image_rect,
                                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                                ui.visuals().text_color(),
                            );
                        } else {
                            text_painter.text(
                                row_rect.min + egui::vec2(5.0, 25.0),
                                egui::Align2::LEFT_TOP,
                                tr("font_preview.unavailable"),
                                egui::FontId::proportional(12.0),
                                ui.visuals().weak_text_color(),
                            );
                        }
                    } else {
                        ui.ctx().request_repaint();
                    }
                    row.on_hover_text(tr("font_preview.apply"));
                }
            }
        }
        if groups.favorites.is_empty() && groups.recent.is_empty() && groups.all.is_empty() {
            ui.label(tr("font_preview.no_matches"));
        }
    });
    if let Some(family) = favorite {
        if app.settings.font_preview_favorites.contains(&family) {
            app.settings.font_preview_favorites.retain(|f| f != &family);
        } else {
            app.settings.font_preview_favorites.push(family);
        }
    }
    if let Some(family) = apply {
        let selected_text = app.selection.iter().any(|id| {
            app.doc()
                .find_shape(*id)
                .is_some_and(|shape| matches!(shape.kind, tracedraw_core::ShapeKind::Text { .. }))
        });
        if selected_text {
            app.apply_text_font(&family);
            crate::ui::font_list::remember(&mut app.settings.recent_fonts, &family);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_preview_docker_opens_from_text_menu() {
        let ctx = crate::theme::ui_context();
        let mut app = crate::app::App::headless();
        panel(&ctx, &mut app, vec![]);
        assert!(crate::ui::menus::run_command(
            &mut app,
            &ctx,
            "menu.text.font_preview"
        ));
        assert_eq!(app.docker_tab.key(), "docker.font_preview");
        assert!(app.show_dockers);
    }

    fn panel(
        ctx: &egui::Context,
        app: &mut crate::app::App,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 500.0),
                )),
                events,
                ..Default::default()
            },
            |ui| font_preview_docker(app, ui),
        );
        output.textures_delta.clear();
        output
    }

    fn click_control(ctx: &egui::Context, app: &mut crate::app::App, control: &str, family: &str) {
        panel(ctx, app, vec![]);
        let at = ctx
            .read_response(egui::Id::new(("font_preview", control, family)))
            .expect("visible control")
            .rect
            .center();
        panel(ctx, app, vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            panel(
                ctx,
                app,
                vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
    }

    fn font_list_scroll_offset(ctx: &egui::Context) -> f32 {
        let id = egui::Id::new((ctx.viewport_id(), "__top_ui"))
            .with(egui::IdSalt::new("font_preview_fonts"));
        egui::containers::scroll_area::State::load(ctx, id)
            .expect("font list scroll state")
            .offset
            .y
    }

    fn assert_font_list_scroll_preserved(ctx: &egui::Context, before: f32) {
        let after = font_list_scroll_offset(ctx);
        assert!(
            after > before / 2.0 && (after - before).abs() < 32.0,
            "scroll should remain near {before}, got {after}"
        );
    }

    fn scroll_font_list(ctx: &egui::Context, app: &mut crate::app::App) {
        panel(ctx, app, vec![]);
        let at = egui::pos2(200.0, 450.0);
        for _ in 0..3 {
            panel(
                ctx,
                app,
                vec![
                    egui::Event::PointerMoved(at),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        phase: egui::TouchPhase::Move,
                        delta: egui::vec2(0.0, -80.0),
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            panel(ctx, app, vec![]);
        }
        for _ in 0..8 {
            panel(ctx, app, vec![]);
        }
        assert!(font_list_scroll_offset(ctx) > 0.0, "test scrolled the list");
    }

    #[test]
    fn favoriting_a_font_preserves_font_list_scroll_position() {
        let ctx = crate::theme::ui_context();
        let mut app = crate::app::App::headless();
        app.font_families = (0..100).map(|i| format!("Family {i:03}")).collect();
        scroll_font_list(&ctx, &mut app);
        let scroll_before = font_list_scroll_offset(&ctx);
        let loaded_before = app.font_preview.loaded_all;
        click_control(&ctx, &mut app, "star", "Family 005");
        panel(&ctx, &mut app, vec![]);
        assert_eq!(app.settings.font_preview_favorites, ["Family 005"]);
        assert_eq!(app.font_preview.loaded_all, loaded_before);
        assert_font_list_scroll_preserved(&ctx, scroll_before);
    }

    #[test]
    fn applying_a_font_preserves_font_list_scroll_position() {
        use tracedraw_core::{ParagraphStyle, ShapeKind, TextAlign, TextSpan};
        let ctx = crate::theme::ui_context();
        let mut app = crate::app::App::headless();
        app.font_families = (0..100).map(|i| format!("Family {i:03}")).collect();
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("Text", "Family 000", 24.0)],
                origin: tracedraw_core::geometry::Point::new(20.0, 20.0),
                frame: None,
                align: TextAlign::Left,
                para: ParagraphStyle::default(),
                on_path: None,
            })
            .unwrap();
        app.select(vec![id]);
        scroll_font_list(&ctx, &mut app);
        let scroll_before = font_list_scroll_offset(&ctx);
        let loaded_before = app.font_preview.loaded_all;
        click_control(&ctx, &mut app, "row", "Family 005");
        panel(&ctx, &mut app, vec![]);
        assert_eq!(
            app.settings.recent_fonts.first().map(String::as_str),
            Some("Family 005")
        );
        assert_eq!(app.font_preview.loaded_all, loaded_before);
        assert_font_list_scroll_preserved(&ctx, scroll_before);
    }

    #[test]
    fn creating_text_from_a_preview_preserves_font_list_scroll_position() {
        let ctx = crate::theme::ui_context();
        let mut app = crate::app::App::headless();
        app.font_families = (0..100).map(|i| format!("Family {i:03}")).collect();
        scroll_font_list(&ctx, &mut app);
        let scroll_before = font_list_scroll_offset(&ctx);
        let loaded_before = app.font_preview.loaded_all;
        app.create_font_preview_text(
            tracedraw_core::geometry::Point::new(25.0, 30.0),
            "Preview text",
            "Family 003",
        )
        .unwrap();
        panel(&ctx, &mut app, vec![]);
        assert_eq!(
            app.settings.recent_fonts.first().map(String::as_str),
            Some("Family 003")
        );
        assert_eq!(app.font_preview.loaded_all, loaded_before);
        assert_font_list_scroll_preserved(&ctx, scroll_before);
    }

    #[test]
    fn changing_columns_preserves_loaded_items_and_scroll_position() {
        let ctx = crate::theme::ui_context();
        let mut app = crate::app::App::headless();
        app.font_families = (0..100).map(|i| format!("Family {i:03}")).collect();
        app.settings.font_preview_columns = 1;
        scroll_font_list(&ctx, &mut app);
        let scroll_before = font_list_scroll_offset(&ctx);
        let loaded_before = app.font_preview.loaded_all;

        app.settings.font_preview_columns = 4;
        panel(&ctx, &mut app, vec![]);

        assert!(
            app.font_preview.loaded_all >= loaded_before,
            "column changes keep the loaded page and may extend it to preserve scrolling"
        );
        assert_font_list_scroll_preserved(&ctx, scroll_before);
    }

    #[test]
    fn font_preview_favorite_toggle_persists() {
        let ctx = crate::theme::ui_context();
        let mut app = crate::app::App::headless();
        app.font_families = names(&["Alpha", "Beta"]);
        click_control(&ctx, &mut app, "star", "Alpha");
        assert_eq!(app.settings.font_preview_favorites, ["Alpha"]);
        let saved = serde_json::to_string(&app.settings).unwrap();
        let restored: crate::settings::Settings = serde_json::from_str(&saved).unwrap();
        assert_eq!(restored.font_preview_favorites, ["Alpha"]);
        click_control(&ctx, &mut app, "star", "Alpha");
        assert!(app.settings.font_preview_favorites.is_empty());
    }

    #[test]
    fn font_preview_click_applies_to_selected_text() {
        use tracedraw_core::{ParagraphStyle, ShapeKind, TextAlign, TextSpan};
        let ctx = crate::theme::ui_context();
        let mut app = crate::app::App::headless();
        app.font_families = names(&["Alpha", "Beta"]);
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("Text", "Beta", 24.0)],
                origin: tracedraw_core::geometry::Point::new(20.0, 20.0),
                frame: None,
                align: TextAlign::Left,
                para: ParagraphStyle::default(),
                on_path: None,
            })
            .unwrap();
        app.select(vec![id]);
        click_control(&ctx, &mut app, "row", "Alpha");
        match &app.doc().find_shape(id).unwrap().kind {
            ShapeKind::Text { spans, .. } => assert_eq!(spans[0].font_family, "Alpha"),
            _ => panic!("text"),
        }
        assert_eq!(
            app.settings.recent_fonts.first().map(String::as_str),
            Some("Alpha")
        );
        app.undo();
        match &app.doc().find_shape(id).unwrap().kind {
            ShapeKind::Text { spans, .. } => assert_eq!(spans[0].font_family, "Beta"),
            _ => panic!("text"),
        }
    }

    #[test]
    fn font_preview_click_without_text_selection_does_not_change_document() {
        let ctx = crate::theme::ui_context();
        let mut app = crate::app::App::headless();
        app.font_families = names(&["Alpha"]);
        let before = format!("{:?}", app.doc());
        let font = app.text_font.clone();
        click_control(&ctx, &mut app, "row", "Alpha");
        assert_eq!(format!("{:?}", app.doc()), before);
        assert_eq!(app.text_font, font);
        assert!(app.settings.recent_fonts.is_empty());
    }

    #[test]
    fn font_preview_empty_favorites_and_recent_are_hidden() {
        let ctx = crate::theme::ui_context();
        let mut app = crate::app::App::headless();
        app.font_families = names(&["Alpha"]);
        let output = panel(&ctx, &mut app, vec![]);
        let labels: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text()),
                _ => None,
            })
            .collect();
        assert!(!labels.contains(&crate::i18n::tr("font_preview.favorites").as_str()));
        assert!(!labels.contains(&crate::i18n::tr("font_preview.recent").as_str()));
        assert!(labels.contains(&crate::i18n::tr("font_preview.all").as_str()));
        assert!(app.font_preview.loaded_all > 0);
    }

    #[test]
    fn font_preview_initial_batch_uses_remaining_viewport_and_sample_keeps_paging() {
        let ctx = crate::theme::ui_context();
        let mut app = crate::app::App::headless();
        app.font_families = (0..100).map(|i| format!("Family {i:03}")).collect();
        panel(&ctx, &mut app, vec![]);
        let initial = app.font_preview.loaded_all;
        assert!(
            (5..=8).contains(&initial),
            "one viewport of 64-point rows: {initial}"
        );
        assert!(
            ctx.read_response(egui::Id::new(("font_preview", "row", "Family 099")))
                .is_none(),
            "far rows are not built"
        );
        app.font_preview.sample_text = Some("A new sample".into());
        panel(&ctx, &mut app, vec![]);
        assert_eq!(app.font_preview.loaded_all, initial);
        app.settings.font_preview_favorites = names(&["Family 000", "Family 001", "Family 002"]);
        panel(&ctx, &mut app, vec![]);
        assert!(
            app.font_preview.loaded_all == initial,
            "changing groups preserves the loaded All page"
        );
    }

    #[test]
    fn font_preview_initial_batch_counts_items_across_one_to_five_columns() {
        let ctx = crate::theme::ui_context();
        for columns in 1..=5 {
            let mut app = crate::app::App::headless();
            app.font_families = (0..100).map(|i| format!("Family {i:03}")).collect();
            app.settings.font_preview_columns = columns;
            panel(&ctx, &mut app, vec![]);
            assert_eq!(
                app.font_preview.loaded_all % usize::from(columns),
                0,
                "the initial page must contain whole rows at {columns} columns"
            );
        }
    }

    #[test]
    fn font_preview_scroll_appends_and_search_resets() {
        for columns in 1u8..=5 {
            let ctx = crate::theme::ui_context();
            let mut app = crate::app::App::headless();
            app.font_families = (0..100).map(|i| format!("Family {i:03}")).collect();
            app.settings.font_preview_columns = columns;
            panel(&ctx, &mut app, vec![]);
            let initial = app.font_preview.loaded_all;
            assert_eq!(initial % usize::from(columns), 0);
            // The first batch fills the viewport and permits a near-end scroll.
            panel(
                &ctx,
                &mut app,
                vec![
                    egui::Event::PointerMoved(egui::pos2(200.0, 450.0)),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        phase: egui::TouchPhase::Move,
                        delta: egui::vec2(0.0, -8.0),
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            for _ in 0..4 {
                panel(&ctx, &mut app, vec![]);
            }
            assert!(
                app.font_preview.loaded_all > initial,
                "near-end scroll appends rows at {columns} columns"
            );
            assert_eq!(app.font_preview.loaded_all % usize::from(columns), 0);
            assert!(
                app.font_preview.loaded_all
                    <= initial + initial_grid_batch_size(500.0, ROW_HEIGHT, usize::from(columns)),
                "one viewport-sized batch at {columns} columns"
            );
            app.font_preview.filter = "Family 09".into();
            panel(&ctx, &mut app, vec![]);
            // read_response also consults the previous egui pass.
            panel(&ctx, &mut app, vec![]);
            assert!(app.font_preview.loaded_all <= initial);
            assert!(ctx
                .read_response(egui::Id::new(("font_preview", "row", "Family 090")))
                .is_some());
            assert!(ctx
                .read_response(egui::Id::new(("font_preview", "row", "Family 000")))
                .is_none());
        }
    }

    fn names(values: &[&str]) -> Vec<String> {
        values.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn font_groups_filter_sort_and_deduplicate() {
        let all = names(&[
            "Zulu", "Alpha", "Beta", "Alpha", "Delta", "Gamma", "Eta", "Theta", "Iota",
        ]);
        let favorites = names(&["Zulu", "Alpha", "Zulu"]);
        let recent = names(&[
            "Zulu", "Gamma", "Beta", "Gamma", "Delta", "Eta", "Theta", "Iota",
        ]);
        let groups = group_font_families(&all, &favorites, &recent, "");
        assert_eq!(groups.favorites, names(&["Alpha", "Zulu"]));
        assert_eq!(
            groups.recent,
            names(&["Gamma", "Beta", "Delta", "Eta", "Theta"])
        );
        assert_eq!(groups.all, names(&["Iota"]));
        let groups = group_font_families(&all, &favorites, &recent, "AL");
        assert_eq!(groups.favorites, names(&["Alpha"]));
        assert!(groups.recent.is_empty());
        assert!(groups.all.is_empty());
        let groups = group_font_families(&all, &[], &[], "a");
        assert_eq!(
            groups.all,
            names(&["Alpha", "Beta", "Delta", "Eta", "Gamma", "Iota", "Theta"])
        );
        let groups = group_font_families(&all, &favorites, &recent, "absent");
        assert!(groups.favorites.is_empty() && groups.recent.is_empty() && groups.all.is_empty());
    }

    #[test]
    fn initial_font_batch_fills_viewport() {
        assert_eq!(initial_batch_size(301.0, 30.0), 11);
        assert_eq!(initial_batch_size(300.0, 30.0), 10);
        assert_eq!(initial_batch_size(0.0, 30.0), 1);
        assert_eq!(initial_batch_size(-10.0, 30.0), 1);
        assert_eq!(initial_batch_size(300.0, 0.0), 1);
        assert_eq!(initial_batch_size(f32::NAN, 30.0), 1);
    }

    #[test]
    fn grid_geometry_and_page_size_cover_one_to_five_columns() {
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500.0, 300.0));
        for columns in 1usize..=5 {
            let cell = grid_item_rect(area, columns, columns, ROW_HEIGHT);
            assert_eq!(cell.min.x, 0.0);
            assert_eq!(cell.width(), 500.0 / columns as f32);
            assert_eq!(cell.min.y, ROW_HEIGHT);
            assert_eq!(cell.height(), ROW_HEIGHT);
            let last_first_row = grid_item_rect(area, columns - 1, columns, ROW_HEIGHT);
            assert_eq!(last_first_row.max.x, 500.0);
            assert_eq!(last_first_row.min.y, 0.0);
            assert_eq!(
                initial_grid_batch_size(129.0, ROW_HEIGHT, columns),
                3 * columns
            );
        }
    }

    #[test]
    fn scrolling_appends_one_font_batch() {
        assert_eq!(next_batch_end(0, 25, 10), 10);
        assert_eq!(next_batch_end(10, 25, 10), 20);
        assert_eq!(next_batch_end(20, 25, 10), 25);
        assert_eq!(next_batch_end(25, 25, 10), 25);
        assert_eq!(next_batch_end(0, 0, 10), 0);
        assert_eq!(next_batch_end(usize::MAX - 1, usize::MAX, 10), usize::MAX);
    }

    #[test]
    fn filter_change_resets_progressive_loading() {
        let mut state = FontPreviewState::default();
        assert_eq!(state.loaded_all, 0);
        state.loaded_all = 20;
        state.reset_paging_if_filter_changed();
        assert_eq!(state.loaded_all, 20);
        state.filter = "sans".into();
        state.reset_paging_if_filter_changed();
        assert_eq!(state.loaded_all, 0);
        state.loaded_all = 10;
        state.reset_paging_if_filter_changed();
        assert_eq!(state.loaded_all, 10);
        state.filter.clear();
        state.reset_paging_if_filter_changed();
        assert_eq!(state.loaded_all, 0);
    }

    #[test]
    fn sample_text_preserves_edits_including_empty_text() {
        let mut state = FontPreviewState::default();
        assert_eq!(
            state.sample_text(),
            crate::i18n::tr("font_sampler.default_text")
        );
        for sample in ["Custom sample", "", "   "] {
            state.sample_text = Some(sample.into());
            assert_eq!(state.sample_text(), sample);
        }
    }
}
