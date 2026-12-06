//! Direct canvas text editing in standalone bitmap documents.

use crate::app::{App, EditorKind};
use crate::bitmap_layer_locks::{Lock, Locks};
use crate::pixel_edit::PixelTool;
use crate::pixel_edit_app::PixelEdit;
use crate::pixel_text::PixelText;
use crate::text_editing::{
    caret_geometry_sized, unify_line_ends, word_end_after, word_start_before,
};
use crate::theme::Tokens;
use crate::ui::pixel_cmds::PixelCmd;
use egui::text::CharIndex;
use egui::{
    Context, Event, Id, ImeEvent, Key, Modifiers, PointerButton, Rect, Response, TextBuffer, Ui,
};
use tracedraw_core::geometry::{Affine, Point};
use tracedraw_core::{ShapeId, ShapeKind};

#[derive(Default)]
pub(crate) struct BitmapTextInput {
    caret: usize,
    anchor: usize,
    goal_x: Option<f64>,
    dragging: bool,
    preedit: String,
    undo: egui::util::undoer::Undoer<String>,
}

impl BitmapTextInput {
    fn selection(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    fn move_to(&mut self, index: usize, extend: bool) {
        self.caret = index;
        if !extend {
            self.anchor = index;
        }
    }

    fn replace(&mut self, text: &mut String, (start, end): (usize, usize), with: &str) {
        if start == end && with.is_empty() {
            return;
        }
        self.undo.add_undo(text);
        text.delete_char_range(CharIndex(start)..CharIndex(end));
        let count = text.insert_text(with, CharIndex(start));
        self.move_to(start + count, false);
        self.goal_x = None;
    }

    fn clipboard(&mut self, ctx: &Context, text: &mut String, event: Event) {
        let selection = self.selection();
        match event {
            Event::Paste(pasted) if !pasted.is_empty() => {
                self.replace(text, selection, &unify_line_ends(&pasted));
            }
            Event::Copy | Event::Cut if selection.0 != selection.1 => {
                ctx.copy_text(
                    text.char_range(CharIndex(selection.0)..CharIndex(selection.1))
                        .to_owned(),
                );
                if matches!(event, Event::Cut) {
                    self.replace(text, selection, "");
                }
            }
            _ => {}
        }
    }

    fn restore(&mut self, text: &mut String, redo: bool) {
        let restored = if redo {
            self.undo.redo(text)
        } else {
            self.undo.undo(text)
        };
        if let Some(restored) = restored {
            text.clone_from(restored);
            self.move_to(text.chars().count(), false);
            self.goal_x = None;
        }
    }

    fn delete_range(&self, text: &str, backwards: bool, word: bool) -> (usize, usize) {
        let (start, end) = self.selection();
        if start != end {
            (start, end)
        } else if word {
            let chars: Vec<_> = text.chars().collect();
            if backwards {
                (word_start_before(&chars, start), end)
            } else {
                (start, word_end_after(&chars, end))
            }
        } else if backwards {
            (start.saturating_sub(1), end)
        } else {
            (start, (end + 1).min(text.chars().count()))
        }
    }
}

fn input_id(pe: &PixelEdit) -> Option<Id> {
    let edit = pe.text_edit?;
    Some(Id::new(("bitmap_text_input", pe.session, edit.layer)))
}

fn editable_text(pe: &PixelEdit) -> Option<&PixelText> {
    let index = pe.text_edit?.layer;
    let layer = pe.pi.layers.get(index)?;
    if index != pe.pi.active || !layer.visible || layer.locked {
        return None;
    }
    layer.text.as_ref()
}

/// A command handled by the canvas text session, with its enabled state.
pub(crate) fn toolbar_command_enabled(app: &App, command: PixelCmd) -> Option<bool> {
    if app.editor != EditorKind::Bitmap {
        return None;
    }
    let pe = app
        .pixel_edit
        .as_ref()
        .filter(|pe| pe.tool == PixelTool::Text)?;
    let text = &editable_text(pe)?.text;
    let input = &pe.bitmap_text_input;
    Some(match command {
        PixelCmd::Cut | PixelCmd::Copy => input.caret != input.anchor,
        PixelCmd::Paste => cfg!(not(any(target_arch = "wasm32", target_os = "android"))),
        PixelCmd::Delete => input.caret != input.anchor || input.caret < text.chars().count(),
        PixelCmd::Undo => input.undo.has_undo(text),
        PixelCmd::Redo => input.undo.has_redo(text),
        _ => return None,
    })
}

/// Run a text command while its canvas edit remains active.
pub(crate) fn run_toolbar_command(app: &mut App, ctx: &Context, command: PixelCmd) {
    if toolbar_command_enabled(app, command) != Some(true) {
        return;
    }
    interrupt_preedit(app, ctx);
    let Some(pe) = app.pixel_edit.as_mut() else {
        return;
    };
    let Some(original) = editable_text(pe) else {
        return;
    };
    let mut text = original.text.clone();
    let input = &mut pe.bitmap_text_input;
    match command {
        PixelCmd::Cut => input.clipboard(ctx, &mut text, Event::Cut),
        PixelCmd::Copy => input.clipboard(ctx, &mut text, Event::Copy),
        #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
        PixelCmd::Paste => {
            if crate::clipboard::paste_may_read_text() {
                let pasted =
                    crate::clipboard::with_system_clipboard(|cb| cb.get_text().ok()).flatten();
                if let Some(pasted) = pasted {
                    input.clipboard(ctx, &mut text, Event::Paste(pasted));
                }
            }
        }
        PixelCmd::Delete => {
            let range = input.delete_range(&text, false, false);
            input.replace(&mut text, range, "");
        }
        PixelCmd::Undo | PixelCmd::Redo => input.restore(&mut text, command == PixelCmd::Redo),
        _ => return,
    }
    if editable_text(pe).is_some_and(|edited| edited.text != text) {
        pe.change_text(|edited| edited.text = text);
    }
    if let Some(id) = input_id(pe) {
        ctx.memory_mut(|memory| memory.request_focus(id));
    }
}

/// Hit the text's line boxes, including the spaces between the letters.
fn layer_at(
    layers: &[crate::pixel_edit::PixelLayer],
    img_to_page: Affine,
    at: Point,
    zoom: f32,
) -> Option<usize> {
    let origin = img_to_page * Point::ZERO;
    let step = img_to_page * Point::new(1.0, 0.0) - origin;
    let slack = 4.0 / (step.hypot() * f64::from(zoom)).max(1e-6);
    layers.iter().enumerate().rev().find_map(|(i, layer)| {
        let text = layer
            .text
            .as_ref()
            .filter(|_| layer.visible && !layer.locked)?;
        let (layout, to_page) = text.canvas_layout(img_to_page)?;
        let local = to_page.inverse() * at;
        let hit = if text.text.is_empty() {
            local.x.abs() <= slack
                && local.y >= -0.2 * f64::from(text.size) - slack
                && local.y <= 0.8 * f64::from(text.size) + slack
        } else {
            layout.lines.iter().any(|line| {
                let (left, right) = line.x_range();
                local.x >= left - slack
                    && local.x <= right + slack
                    && local.y >= line.baseline - line.descent - slack
                    && local.y <= line.baseline + line.ascent + slack
            })
        };
        hit.then_some(i)
    })
}

/// Inspect saved text without replacing the live picture. A picture may
/// have kept layers that contain no text at the pointer.
fn saved_target_at(app: &App, at: Point) -> Option<(ShapeId, usize)> {
    let id = app.pick_at(at).filter(|id| app.can_edit_bitmap(*id))?;
    if app.pixel_edit.as_ref().is_some_and(|pe| pe.shape == id) {
        return None;
    }
    let shape = app.doc().find_shape(id)?;
    let locks = Locks::read(shape);
    if locks.contains(Lock::Pixels) || locks.contains(Lock::Transparency) {
        return None;
    }
    let ShapeKind::Bitmap {
        rect,
        width_px,
        height_px,
        png,
        ..
    } = &shape.kind
    else {
        return None;
    };
    let (_, saved) = shape
        .data
        .iter()
        .find(|(key, _)| key == crate::pixel_keep::DATA_KEY)?;
    let map = app.doc().parent_transform(id).unwrap_or(Affine::IDENTITY)
        * shape.transform
        * Affine::new([
            rect.width() / f64::from((*width_px).max(1)),
            0.0,
            0.0,
            -rect.height() / f64::from((*height_px).max(1)),
            rect.x0,
            rect.y1,
        ]);
    let hit = |layers| layer_at(layers, map, at, app.view.zoom).map(|layer| (id, layer));
    if let Some(kept) = app.bitmap_kept.get((app.engine.instance(), id), png, saved) {
        return hit(&kept.layers);
    }
    let (layers, _) = crate::pixel_keep::load(saved, png)?;
    hit(&layers)
}

fn point_to_caret(pe: &mut PixelEdit, at: Point, extend: bool) {
    let Some(text) = editable_text(pe) else {
        return;
    };
    let Some((layout, to_page)) = text.canvas_layout(pe.img_to_page) else {
        return;
    };
    let index = layout.hit_char(to_page.inverse() * at).unwrap_or(0);
    pe.bitmap_text_input
        .move_to(index.min(text.text.chars().count()), extend);
    pe.bitmap_text_input.goal_x = None;
}

fn interrupt_preedit(app: &mut App, ctx: &Context) {
    if let Some(pe) = app.pixel_edit.as_mut() {
        if !std::mem::take(&mut pe.bitmap_text_input.preedit).is_empty() {
            ctx.memory_mut(|m| m.interrupt_ime());
        }
    }
}

/// Start editing an existing text layer at the character under the pointer.
pub(crate) fn edit_at(app: &mut App, ctx: &Context, at: Point, extend: bool) -> bool {
    let current = app.pixel_edit.as_ref().and_then(|pe| {
        layer_at(&pe.pi.layers, pe.img_to_page, at, app.view.zoom).map(|layer| (pe.shape, layer))
    });
    if current.is_some()
        && app
            .pixel_edit
            .as_ref()
            .is_some_and(|edit| edit.bitmap_components_locked())
    {
        return false;
    }
    let Some((id, layer)) = current.or_else(|| saved_target_at(app, at)) else {
        return false;
    };
    interrupt_preedit(app, ctx);
    if current.is_none() && !app.open_bitmap_pixel_target(id) {
        return false;
    }
    if app
        .pixel_edit
        .as_ref()
        .is_some_and(|pe| pe.tool != PixelTool::Text)
    {
        app.choose_bitmap_tool(PixelTool::Text);
    }
    let Some(pe) = app.pixel_edit.as_mut() else {
        return false;
    };
    let same_layer = pe.text_edit.is_some_and(|edit| edit.layer == layer);
    pe.edit_text(layer);
    let Some(edit) = pe.text_edit.as_mut().filter(|edit| edit.layer == layer) else {
        return false;
    };
    edit.focus = true;
    point_to_caret(pe, at, extend && same_layer);
    true
}

pub(crate) fn pointer(app: &mut App, response: &Response, at: Option<Point>, extend: bool) {
    if response.hovered() {
        response.ctx.set_cursor_icon(egui::CursorIcon::Text);
    }
    let pressed =
        response.is_pointer_button_down_on() && response.ctx.input(|i| i.pointer.primary_pressed());
    let clicked = response.clicked_by(PointerButton::Primary);
    let dragged = response.dragged_by(PointerButton::Primary);
    let stopped = response.drag_stopped_by(PointerButton::Primary);
    let selecting = app
        .pixel_edit
        .as_ref()
        .is_some_and(|pe| pe.bitmap_text_input.dragging);
    if selecting && (dragged || stopped || clicked) {
        if let Some(pe) = app.pixel_edit.as_mut() {
            if let Some(at) = at.filter(|_| dragged || stopped) {
                point_to_caret(pe, at, true);
            }
            pe.bitmap_text_input.dragging = dragged && !stopped;
            // The canvas receives the pointer release, and egui can drop
            // focus from the separate keyboard widget on that click.
            if clicked {
                if let Some(edit) = pe.text_edit.as_mut() {
                    edit.focus = true;
                }
            }
        }
        return;
    }
    let Some(at) = at.filter(|_| pressed || clicked) else {
        if !response.ctx.input(|i| i.pointer.primary_down()) {
            if let Some(pe) = app.pixel_edit.as_mut() {
                pe.bitmap_text_input.dragging = false;
            }
        }
        return;
    };

    if edit_at(app, &response.ctx, at, extend) {
        if let Some(pe) = app.pixel_edit.as_mut() {
            pe.bitmap_text_input.dragging = pressed;
        }
    } else if clicked {
        interrupt_preedit(app, &response.ctx);
        app.start_bitmap_text(at);
    }
}

fn navigation(
    state: &mut BitmapTextInput,
    text: &PixelText,
    transform: Affine,
    key: Key,
    extend: bool,
    word: bool,
) {
    let len = text.text.chars().count();
    let (start, end) = state.selection();
    let caret = state.caret;
    let mut goal_x = None;
    let next = match key {
        Key::ArrowLeft if word => word_start_before(&text.text.chars().collect::<Vec<_>>(), caret),
        Key::ArrowRight if word => word_end_after(&text.text.chars().collect::<Vec<_>>(), caret),
        Key::ArrowLeft if start != end && !extend => start,
        Key::ArrowRight if start != end && !extend => end,
        Key::ArrowLeft => caret.saturating_sub(1),
        Key::ArrowRight => caret.saturating_add(1),
        Key::Home if word => 0,
        Key::End if word => len,
        Key::Home | Key::End | Key::ArrowUp | Key::ArrowDown => {
            let Some((layout, _)) = text.canvas_layout(transform) else {
                return;
            };
            let Some(line) = layout.line_of(caret) else {
                return;
            };
            match key {
                Key::Home => layout.lines.get(line).map_or(0, |line| line.start_char),
                Key::End => layout.lines.get(line).map_or(len, |line| line.end_char),
                _ => {
                    let x = state.goal_x.or_else(|| layout.caret(caret).map(|c| c.0));
                    let row = if key == Key::ArrowUp {
                        line.checked_sub(1)
                    } else {
                        Some(line + 1)
                    };
                    let Some((x, row)) = x.zip(row.and_then(|row| layout.lines.get(row))) else {
                        return;
                    };
                    goal_x = Some(x);
                    layout
                        .hit_char(Point::new(x, row.baseline))
                        .unwrap_or(caret)
                }
            }
        }
        _ => return,
    };
    state.move_to(next.min(len), extend);
    state.goal_x = goal_x;
}

fn handles_document_key(event: &Event) -> bool {
    let Event::Key {
        key,
        pressed: true,
        modifiers,
        ..
    } = event
    else {
        return false;
    };
    let cmd = Modifiers::COMMAND;
    match key {
        Key::E | Key::S => {
            modifiers.matches_exact(cmd) || modifiers.matches_exact(cmd | Modifiers::SHIFT)
        }
        Key::N | Key::O | Key::I | Key::P | Key::J | Key::Num0 | Key::Num1 => {
            modifiers.matches_exact(cmd)
        }
        Key::F4 => modifiers.matches_exact(cmd) || modifiers.matches_exact(Modifiers::ALT),
        Key::F9 => modifiers.matches_exact(Modifiers::NONE),
        Key::Plus | Key::Equals | Key::Minus => modifiers.matches_logically(cmd),
        _ => false,
    }
}

/// Route keys to the canvas editor before bitmap tool and clipboard shortcuts.
pub(crate) fn keyboard(app: &mut App, ctx: &Context) -> bool {
    if app.editor != EditorKind::Bitmap {
        return false;
    }
    let Some(pe) = app
        .pixel_edit
        .as_mut()
        .filter(|pe| pe.tool == PixelTool::Text)
    else {
        return false;
    };
    let Some(id) = input_id(pe).filter(|id| ctx.memory(|m| m.has_focus(*id))) else {
        return false;
    };
    let Some(edited) = editable_text(pe) else {
        ctx.memory_mut(|m| m.surrender_focus(id));
        return false;
    };
    let mut events = ctx.input_mut(|i| {
        i.events
            .extract_if(.., |event| {
                matches!(
                    event,
                    Event::Text(_)
                        | Event::Ime(_)
                        | Event::Paste(_)
                        | Event::Copy
                        | Event::Cut
                        | Event::Key { pressed: true, .. }
                )
            })
            .collect::<Vec<_>>()
    });
    if events.is_empty() {
        return true;
    }
    let document_key = events.iter().position(handles_document_key).map(|index| {
        let key = events.remove(index);
        events.truncate(index);
        key
    });
    let mut edited = edited.clone();
    let mut done = false;
    let input = &mut pe.bitmap_text_input;
    let mut composing = !input.preedit.is_empty();
    for event in events {
        let selection = input.selection();
        match event {
            Event::Ime(ImeEvent::Preedit { text, .. }) => {
                composing |= !text.is_empty();
                input.preedit = text;
            }
            Event::Ime(ImeEvent::Commit(text)) => {
                input.preedit.clear();
                if !text.is_empty() && text != "\n" && text != "\r" {
                    composing = true;
                    input.replace(&mut edited.text, selection, &text);
                }
            }
            Event::Ime(ImeEvent::DeleteSurrounding {
                before_chars,
                after_chars,
            }) => {
                let first = selection.0.saturating_sub(before_chars);
                let last = selection
                    .1
                    .saturating_add(after_chars)
                    .min(edited.text.chars().count());
                input.replace(&mut edited.text, (first, last), "");
            }
            Event::Text(text)
                if !text.is_empty() && !matches!(text.as_str(), "\n" | "\r" | "\t") =>
            {
                input.replace(&mut edited.text, selection, &text);
            }
            Event::Paste(_) | Event::Copy | Event::Cut => {
                input.clipboard(ctx, &mut edited.text, event);
            }
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                let command = modifiers.command && !modifiers.alt;
                if key == Key::Escape && modifiers.is_none() && composing {
                    input.preedit.clear();
                    ctx.memory_mut(|m| m.interrupt_ime());
                    continue;
                }
                if composing {
                    continue;
                }
                match key {
                    Key::Escape if modifiers.is_none() => done = true,
                    Key::Enter if command => done = true,
                    Key::Enter | Key::Tab if !modifiers.any() || modifiers.shift_only() => {
                        let text = if key == Key::Enter { "\n" } else { "\t" };
                        input.replace(&mut edited.text, selection, text);
                    }
                    Key::A if command => {
                        input.anchor = 0;
                        input.move_to(edited.text.chars().count(), true);
                        input.goal_x = None;
                    }
                    Key::Z | Key::Y if command => {
                        let redo = key == Key::Y || modifiers.shift;
                        input.restore(&mut edited.text, redo);
                    }
                    Key::Backspace | Key::Delete if !modifiers.alt => {
                        let range =
                            input.delete_range(&edited.text, key == Key::Backspace, command);
                        input.replace(&mut edited.text, range, "");
                    }
                    Key::ArrowLeft
                    | Key::ArrowRight
                    | Key::ArrowUp
                    | Key::ArrowDown
                    | Key::Home
                    | Key::End => {
                        navigation(
                            input,
                            &edited,
                            pe.img_to_page,
                            key,
                            modifiers.shift,
                            command || modifiers.alt,
                        );
                    }
                    _ => {}
                }
                if done {
                    break;
                }
            }
            _ => {}
        }
    }
    if editable_text(pe).is_some_and(|t| t.text != edited.text) {
        pe.change_text(|t| t.text = edited.text);
    }
    if done {
        ctx.memory_mut(|m| m.surrender_focus(id));
        app.finish_bitmap_text();
    }
    if let Some(key) = document_key {
        // Pass just the shortcut through the established document handler.
        // Text events preceding it have already updated the active layer.
        ctx.input_mut(|i| i.events.push(key));
        app.pixel_edit_keys(ctx);
    }
    true
}

pub(crate) fn draw(app: &mut App, ui: &Ui, area: Rect) {
    let Some(pe) = app
        .pixel_edit
        .as_mut()
        .filter(|pe| pe.tool == PixelTool::Text)
    else {
        return;
    };
    let Some(id) = input_id(pe) else {
        return;
    };
    if editable_text(pe).is_none() {
        ui.memory_mut(|m| m.surrender_focus(id));
        return;
    }
    let response = ui.interact(area, id, egui::Sense::focusable_noninteractive());
    if pe.text_edit.is_some_and(|edit| edit.focus) {
        if !ui.memory(|m| m.has_focus(id)) {
            response.request_focus();
        }
        if let Some(edit) = pe.text_edit.as_mut() {
            edit.focus = false;
        }
    }
    if !response.has_focus() {
        pe.bitmap_text_input.preedit.clear();
        return;
    }
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            id,
            egui::EventFilter {
                tab: true,
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: true,
            },
        )
    });
    let Some(text) = editable_text(pe) else {
        return;
    };
    response.widget_info(|| {
        egui::WidgetInfo::text_edit(
            true,
            &text.text,
            &text.text,
            crate::i18n::tr("pixel.text.type_here"),
        )
    });
    let Some((layout, to_page)) = text.canvas_layout(pe.img_to_page) else {
        return;
    };
    let input = &pe.bitmap_text_input;
    let preedit = &input.preedit;
    let (start, _) = input.selection();
    let index = if preedit.is_empty() {
        input.caret
    } else {
        start
    };
    let Some((top, bottom, quads)) =
        caret_geometry_sized(&layout, &to_page, index, input.selection(), text.size_pt())
    else {
        return;
    };
    let painter = ui.painter_at(area);
    for quad in quads {
        painter.add(egui::Shape::convex_polygon(
            quad.map(|p| app.view.to_screen(p)).to_vec(),
            crate::canvas::TEXT_SELECTION,
            egui::Stroke::NONE,
        ));
    }
    let top = app.view.to_screen(top);
    let bottom = app.view.to_screen(bottom);
    if !top.is_finite() || !bottom.is_finite() {
        return;
    }
    crate::canvas::draw_text_caret(&painter, top, bottom);
    let caret = Rect::from_two_pos(top, bottom).expand2(egui::vec2(1.0, 0.0));
    // Keep the text agent active while panning, with the OS candidate
    // anchor clamped to the visible canvas.
    let ime_caret = if area.intersects(caret) {
        caret.intersect(area)
    } else {
        Rect::from_center_size(
            caret.center().clamp(area.min, area.max),
            egui::Vec2::splat(1.0),
        )
    };
    ui.output_mut(|o| {
        o.ime = Some(egui::output::IMEOutput {
            purpose: egui::IMEPurpose::Normal,
            rect: ime_caret,
            cursor_rect: ime_caret,
            should_interrupt_composition: false,
        })
    });
    if !preedit.is_empty() && area.intersects(caret) {
        let size = ((bottom - top).length() * 0.8).clamp(10.0, 72.0);
        let galley = painter.layout_no_wrap(
            preedit.clone(),
            egui::FontId::proportional(size),
            Tokens::text(),
        );
        let at = egui::pos2(bottom.x + 2.0, bottom.y - galley.size().y);
        let bounds = Rect::from_min_size(at, galley.size());
        painter.rect_filled(bounds, 0.0, Tokens::field());
        painter.galley(at, galley, Tokens::text());
        painter.line_segment(
            [bounds.left_bottom(), bounds.right_bottom()],
            egui::Stroke::new(1.0, Tokens::text()),
        );
    }
}
