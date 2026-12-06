//! The layer docker of the standalone bitmap workspace.

use super::bitmap_layer_actions as actions;
use super::bitmap_layer_adjustment as adjustment;
use super::bitmap_layer_controls::{self as controls, Edit, Filter};
use super::bitmap_layer_folders::{self as folders, Placement};
use super::bitmap_layer_footer as footer;
use super::bitmap_layer_footer_effects::{self as effects, EffectRowAction};
use super::bitmap_layer_footer_mask as masks;
use super::bitmap_layer_order as order;
use super::bitmap_layer_properties as properties;
use super::bitmap_pixel_layer_list as pixel_layers;
use super::btn_icons::{draw_b, Ib, B};
use super::pixel_cmds::PixelCmd;
use crate::app::App;
use crate::bitmap_layer_appearance;
use crate::bitmap_layer_kind;
use crate::bitmap_layer_locks::{self, Lock};
use crate::i18n::tr;
use crate::object_thumbs::{ObjectThumbs, Thumb, MAX_BYTES};
use crate::pixel_channel_view::BitmapChannel;
use crate::pixel_edit::PixelTool;
use crate::pixel_edit_app::PixelEdit;
use crate::theme::Tokens;
use crate::ui::pixel_layers::{draw_icon, LayerIcon};
use crate::ui::tips::RichTip;
use egui::{pos2, vec2, Align2, Color32, Context, FontId, Id, Rect, Sense, Stroke, StrokeKind, Ui};
use tracedraw_core::{Command, Layer, LayerId, PageId, Shape, ShapeId, ShapeKind};

const THUMB: f32 = 34.0;
const ROW: f32 = THUMB + 8.0;
const PAGE_ROW: f32 = 26.0;
const PICTURE_INDENT: f32 = 12.0;
const FOLDER_INDENT: f32 = 12.0;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum PanelTab {
    #[default]
    Layers,
    Channels,
}

#[derive(Clone)]
struct LayerDrag(u64, ShapeId);

#[derive(Clone)]
struct Rename {
    id: ShapeId,
    text: String,
    focus: bool,
}

#[derive(Clone, Copy)]
struct Picture<'a> {
    layer: &'a Layer,
    shape: &'a Shape,
    page: Option<usize>,
    on_current_page: bool,
    inspected: bool,
    linked: bool,
}

struct PictureAction {
    layer: LayerId,
    shape: ShapeId,
    page: Option<usize>,
    action: RowAction,
}

enum ListAction {
    Picture(PictureAction),
    Pixels(pixel_layers::Pick),
}

#[derive(Clone, Copy)]
enum LayerRow<'a> {
    Picture(&'a Layer, &'a Shape, usize),
    Draft(&'a PixelEdit, &'a pixel_layers::LayerRow),
}

enum RowAction {
    Select { extend: bool, edit: bool },
    SelectPixels,
    SelectMask { toggle: bool },
    Properties,
    Effect(EffectRowAction),
    EditSettings,
    EditContents,
    InspectLocked,
    UnlockBackground,
    Rasterize,
    Visible(bool),
    Locked(bool),
    Move { source: ShapeId, to: Placement },
    Ungroup,
    Rename,
    CancelRename,
    SetName(String),
    Duplicate,
    Delete,
}

pub(super) fn selected_picture(app: &App) -> Option<ShapeId> {
    if let Some(pe) = app
        .pixel_edit
        .as_ref()
        .filter(|pe| pe.edits_document_picture())
    {
        return Some(pe.shape);
    }
    if let [id] = app.selection.as_slice() {
        return Some(*id);
    }
    None
}

pub(super) fn picture_selected(app: &App, id: ShapeId) -> bool {
    if app.bitmap_object_mode() {
        app.selection.contains(&id)
    } else {
        selected_picture(app) == Some(id)
    }
}

pub(super) fn command_enabled(app: &App, cmd: PixelCmd) -> bool {
    if cmd == PixelCmd::LayerNew {
        return app
            .active_layer()
            .is_some_and(|id| app.doc().layer(id).is_ok_and(|l| l.visible));
    }
    if cmd == PixelCmd::LayerDelete {
        return folders::can_delete(app, layer_selection(app));
    }
    let Some(id) = selected_picture(app) else {
        return false;
    };
    match cmd {
        PixelCmd::LayerDuplicate => actions::unlocked(app, id).is_some(),
        PixelCmd::LayerUp | PixelCmd::LayerDown => {
            let above = cmd == PixelCmd::LayerUp;
            let placement = if above {
                Placement::Above
            } else {
                Placement::Below
            };
            actions::editable(app, id).is_some()
                && order::adjacent(app, id, above)
                    .is_some_and(|target| can_reorder(app, id, target, placement))
        }
        _ => false,
    }
}

pub(super) fn run_command(app: &mut App, cmd: PixelCmd) {
    if !command_enabled(app, cmd) {
        return;
    }
    if cmd == PixelCmd::LayerNew {
        app.begin_bitmap_layer();
        return;
    }
    if cmd == PixelCmd::LayerDelete {
        let ids = layer_selection(app).to_vec();
        change_stack(app, |app, active| {
            folders::delete(app, &ids);
            active.filter(|id| app.doc().find_shape(*id).is_some())
        });
        return;
    }
    let Some(id) = selected_picture(app) else {
        return;
    };
    match cmd {
        PixelCmd::LayerDuplicate => change_picture(app, id, cmd),
        PixelCmd::LayerUp | PixelCmd::LayerDown => {
            let above = cmd == PixelCmd::LayerUp;
            if let Some(target) = order::adjacent(app, id, above) {
                reorder(
                    app,
                    id,
                    target,
                    if above {
                        Placement::Above
                    } else {
                        Placement::Below
                    },
                );
            }
        }
        _ => {}
    }
}

pub(super) fn layer_selection(app: &App) -> &[ShapeId] {
    if let Some(edit) = app
        .pixel_edit
        .as_ref()
        .filter(|pe| pe.edits_document_picture())
    {
        std::slice::from_ref(&edit.shape)
    } else {
        &app.selection
    }
}

/// Settle the current pixels before putting a new step on the document's
/// undo stack. Reopen the picture with the same tool if it is still editable.
pub(super) fn change_stack(
    app: &mut App,
    change: impl FnOnce(&mut App, Option<ShapeId>) -> Option<ShapeId>,
) {
    if app.bitmap_object_mode() {
        change(app, None);
        return;
    }
    let tool = app
        .pixel_edit
        .as_ref()
        .map_or(PixelTool::Move, |pe| pe.tool);
    let active = selected_picture(app);
    app.finish_bitmap_workspace_edit();
    let next = change(app, active);
    let status = std::mem::take(&mut app.status);
    app.ensure_bitmap_editor();
    if let Some(id) = next.filter(|id| app.can_edit_bitmap(*id)) {
        app.open_bitmap_pixel_target(id);
    }
    if tool != PixelTool::Move {
        app.choose_bitmap_tool(tool);
    }
    if !status.is_empty() {
        app.status = status;
    }
}

fn change_picture(app: &mut App, id: ShapeId, cmd: PixelCmd) {
    change_stack(app, |app, active| match cmd {
        PixelCmd::LayerDuplicate => actions::duplicate(app, id).or(active),
        PixelCmd::LayerDelete => {
            if folders::delete(app, &[id]) && active == Some(id) {
                None
            } else {
                active
            }
        }
        _ => active,
    });
}

fn can_reorder(app: &App, source: ShapeId, target: ShapeId, to: Placement) -> bool {
    if folders::uses_group_order(app, source, target) {
        folders::can_move(app, source, target, to)
    } else {
        !matches!(to, Placement::Inside)
            && order::can_move(app, source, target, matches!(to, Placement::Above))
    }
}

fn reorder(app: &mut App, source: ShapeId, target: ShapeId, to: Placement) {
    if !can_reorder(app, source, target, to) {
        return;
    }
    change_stack(app, |app, active| {
        if folders::uses_group_order(app, source, target) {
            folders::move_relative(app, source, target, to);
        } else {
            order::move_relative(app, source, target, matches!(to, Placement::Above));
        }
        active.filter(|id| app.can_edit_bitmap(*id))
    });
}

fn inspection_id(app: &App) -> Id {
    Id::new(("bitmap_layer_inspection", app.engine.instance()))
}

fn inspection(ctx: &Context, app: &App) -> Option<(PageId, ShapeId)> {
    let id = inspection_id(app);
    let inspection = ctx.data(|data| data.get_temp(id))?;
    if layer_selection(app).is_empty() && inspected_picture(app, Some(inspection)).is_some() {
        return Some(inspection);
    }
    ctx.data_mut(|data| data.remove::<(PageId, ShapeId)>(id));
    None
}

pub(super) fn properties_target(ctx: &Context, app: &App) -> Option<ShapeId> {
    let inspected = inspection(ctx, app);
    selected_picture(app).or_else(|| inspected.map(|(_, id)| id))
}

pub(super) fn canvas_pressed(ctx: &Context, app: &App) {
    ctx.data_mut(|data| data.remove::<(PageId, ShapeId)>(inspection_id(app)));
    ctx.request_repaint();
}

fn panel_tab_id(app: &App) -> Id {
    Id::new(("bitmap_layer_panel_tab", app.engine.instance()))
}

fn contents_edit(app: &App) -> Option<&PixelEdit> {
    app.pixel_edit
        .as_deref()
        .filter(|edit| edit.bitmap_contents_open())
}

pub(super) fn picture_has_contents(ctx: &Context, app: &App, id: ShapeId) -> bool {
    if let Some(edit) = app
        .pixel_edit
        .as_deref()
        .filter(|edit| edit.shape == id && edit.edits_pixels() && edit.edits_document_picture())
    {
        return edit.pi.layers.len() > 1;
    }
    // Reading the saved layer count may scan a large payload. Do it once per revision.
    let cache = Id::new(("bitmap_saved_contents", app.engine.instance(), id));
    let revision = app.engine.revision();
    if let Some((_, multiple)) = ctx
        .data(|data| data.get_temp::<(u64, bool)>(cache))
        .filter(|(known, _)| *known == revision)
    {
        return multiple;
    }
    let multiple = app
        .doc()
        .find_shape(id)
        .is_some_and(crate::pixel_keep::has_multiple_saved_layers);
    ctx.data_mut(|data| data.insert_temp(cache, (revision, multiple)));
    multiple
}

pub(super) fn open_contents(ctx: &Context, app: &mut App, id: ShapeId) -> bool {
    if app.bitmap_free_transform_active()
        || !app.can_edit_bitmap(id)
        || !picture_has_contents(ctx, app, id)
        || !app.open_bitmap_pixel_target(id)
    {
        return false;
    }
    let Some(edit) = app
        .pixel_edit
        .as_deref_mut()
        .filter(|edit| edit.pi.layers.len() > 1)
    else {
        return false;
    };
    edit.open_bitmap_contents();
    ctx.data_mut(|data| data.insert_temp(panel_tab_id(app), PanelTab::Layers));
    masks::select_pixels(app, id);
    properties::select_component(ctx, app);
    let panel = crate::app::DockerTab::PixelLayers;
    if !app.docker_shown(panel) {
        super::bitmap_workspace::open_docker(app, panel);
    }
    ctx.request_repaint();
    true
}

fn contents_panel(ui: &mut Ui, app: &mut App, picture: ShapeId) {
    let name = app.doc().find_shape(picture).map(picture_name);
    let back = ui.horizontal(|ui| {
        let back = ui.add_enabled(
            !app.bitmap_free_transform_active(),
            Ib::new("preview.back_to_page"),
        );
        if let Some(name) = name {
            ui.add(egui::Label::new(name).truncate());
        }
        back
    });
    if back.inner.clicked() {
        properties::clear_component(ui.ctx(), app);
        app.finish_bitmap_workspace_edit();
        app.ensure_bitmap_editor();
        ui.ctx().request_repaint();
        return;
    }
    if let Some(edit) = contents_edit(app) {
        let footer_h = footer::height() + 2.0 * ui.spacing().item_spacing.y + 1.0;
        let pick = egui::ScrollArea::vertical()
            .id_salt(("bitmap_contents_list", app.engine.instance()))
            .max_height((ui.available_height() - footer_h).max(ROW))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Frame::new()
                    .fill(Tokens::field())
                    .stroke(Stroke::new(1.0, Tokens::border()))
                    .inner_margin(egui::Margin::same(1))
                    .show(ui, |ui| pixel_layers::component_rows(ui, app, edit))
                    .inner
            })
            .inner;
        if let Some(pick) = pick {
            pixel_layers::apply(ui.ctx(), app, pick);
        }
    }
    ui.separator();
    footer::show(ui, app);
}

pub(super) fn show(ui: &mut Ui, app: &mut App) {
    ui.set_max_width(ui.available_width());
    let key = app.engine.instance();
    let tab_id = panel_tab_id(app);
    let tab: PanelTab = ui.data(|data| data.get_temp(tab_id)).unwrap_or_default();
    let mut next = tab;
    ui.horizontal(|ui| {
        let gap = ui.spacing().item_spacing.x;
        let width = ((ui.available_width() - gap) * 0.5).max(0.0);
        for (choice, label) in [
            (PanelTab::Layers, "pixel.section.layers"),
            (PanelTab::Channels, "bitmap.channels"),
        ] {
            let button = egui::Button::selectable(tab == choice, tr(label))
                .wrap_mode(egui::TextWrapMode::Truncate);
            if ui.add_sized([width, 24.0], button).clicked() {
                next = choice;
            }
        }
    });
    if next != tab {
        ui.data_mut(|data| data.insert_temp(tab_id, next));
    }
    ui.separator();
    if next == PanelTab::Channels {
        channels_panel(ui, app);
        return;
    }
    if app.bitmap_channel(ui.ctx()) != BitmapChannel::Rgb {
        app.set_bitmap_channel(ui.ctx(), BitmapChannel::Rgb);
    }

    if let Some(picture) = contents_edit(app).map(|edit| edit.shape) {
        contents_panel(ui, app, picture);
        return;
    }

    let inspection_id = inspection_id(app);
    let before_inspection = inspection(ui.ctx(), app);
    let mut inspection = before_inspection;
    let target = selected_picture(app).or_else(|| inspection.map(|(_, id)| id));
    let (filter, edit) = controls::show(ui, app, target);
    if let Some((id, edit)) = target.zip(edit) {
        apply_appearance(app, id, edit, &mut inspection);
        ui.ctx().request_repaint();
    }
    ui.add_space(4.0);
    let rename_id = ui.make_persistent_id(("bitmap_layer_rename", key));
    let mut rename = ui.data(|d| d.get_temp::<Rename>(rename_id));
    let footer_h = footer::height() + 2.0 * ui.spacing().item_spacing.y + 1.0;
    egui::ScrollArea::vertical()
        .id_salt(("bitmap_layer_stack", key))
        .max_height((ui.available_height() - footer_h).max(ROW))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            picture_list(ui, app, &filter, &mut rename, &mut inspection);
        });
    if inspection != before_inspection {
        ui.data_mut(|d| match inspection {
            Some(inspection) => {
                d.insert_temp(inspection_id, inspection);
            }
            None => d.remove::<(PageId, ShapeId)>(inspection_id),
        });
    }
    ui.data_mut(|d| match rename {
        Some(rename) => {
            d.insert_temp(rename_id, rename);
        }
        None => d.remove::<Rename>(rename_id),
    });
    ui.separator();
    footer::show(ui, app);
}

fn channels_panel(ui: &mut Ui, app: &App) {
    let active = app.bitmap_channel(ui.ctx());
    let thumbnails = app.bitmap_channel_thumbnails(ui.ctx(), THUMB);
    egui::ScrollArea::vertical()
        .id_salt(("bitmap_channels", app.engine.instance()))
        .show(ui, |ui| {
            for (channel, label) in [
                (BitmapChannel::Rgb, "convert_colors.rgb"),
                (BitmapChannel::Red, "color.channel_red"),
                (BitmapChannel::Green, "color.channel_green"),
                (BitmapChannel::Blue, "color.channel_blue"),
                (BitmapChannel::Alpha, "pixel.sel.alpha"),
            ] {
                let thumb_id = ui.id().with(("channel_thumbnail", channel));
                let thumb = egui::Atom::custom(thumb_id, vec2(THUMB, THUMB));
                let row = egui::Button::selectable(
                    channel == active,
                    (thumb, tr(label), egui::Atom::grow()),
                )
                .min_size(vec2(ui.available_width(), ROW))
                .truncate()
                .atom_ui(ui);
                if let Some(tile) = row.rect(thumb_id).filter(|tile| ui.is_rect_visible(*tile)) {
                    let painter = ui.painter();
                    crate::ui::before_after::checkerboard(painter, tile);
                    if let Some(thumbnails) = &thumbnails {
                        let (texture, size) = thumbnails.image(channel);
                        let fit = if size.x.max(size.y) > 0.0 {
                            size * (THUMB / size.x.max(size.y))
                        } else {
                            vec2(THUMB, THUMB)
                        };
                        painter.image(
                            texture,
                            Rect::from_center_size(tile.center(), fit),
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                    painter.rect_stroke(
                        tile,
                        0.0,
                        Stroke::new(1.0, Tokens::border()),
                        StrokeKind::Inside,
                    );
                }
                if row.response.clicked() {
                    app.set_bitmap_channel(ui.ctx(), channel);
                }
            }
        });
}

#[cfg(test)]
#[test]
fn channel_row_shows_its_thumbnail_to_the_left_and_selects_from_it() {
    let mut app = App::headless();
    app.open_bitmap_editor();
    let ctx = crate::theme::ui_context();
    let frame = |events| {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(260.0, 400.0))),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| channels_panel(ui, &app));
        let shapes = output.shapes.clone();
        output.textures_delta.clear();
        shapes
    };
    let shapes = frame(Vec::new());
    let thumbnails = app
        .bitmap_channel_thumbnails(&ctx, THUMB)
        .expect("channel row thumbnails");
    let (texture, _) = thumbnails.image(BitmapChannel::Red);
    let thumbnail = shapes
        .iter()
        .find(|shape| shape.shape.texture_id() == texture)
        .expect("red channel thumbnail")
        .shape
        .visual_bounding_rect();
    let label = tr("color.channel_red");
    let label = shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text() == label => {
                Some(text.visual_bounding_rect())
            }
            _ => None,
        })
        .expect("red channel label");
    assert!(thumbnail.right() < label.left());
    assert!(thumbnail.y_range().contains(label.center().y));

    let pos = thumbnail.center();
    for pressed in [true, false] {
        frame(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }
    assert_eq!(app.bitmap_channel(&ctx), BitmapChannel::Red);
}

/// A locked picture can be inspected in the panel while canvas selection stays clear.
fn inspected_picture(app: &App, inspection: Option<(PageId, ShapeId)>) -> Option<ShapeId> {
    let (page, id) = inspection?;
    if page != app.page {
        return None;
    }
    app.doc()
        .shape(id)
        .ok()
        .filter(|(layer, shape)| layer.locked || shape.locked)
        .map(|_| id)
}

fn apply_appearance(
    app: &mut App,
    id: ShapeId,
    edit: Edit,
    inspection: &mut Option<(PageId, ShapeId)>,
) {
    change_stack(app, |app, active| match edit {
        Edit::Appearance(change) => {
            bitmap_layer_appearance::apply(app, id, change);
            active
        }
        Edit::Lock(lock, enabled) => {
            if bitmap_layer_locks::set(app, id, lock, enabled) && lock == Lock::All {
                if enabled {
                    *inspection = Some((app.page, id));
                    deselect(app, id);
                    return active.filter(|active| *active != id);
                }
                *inspection = None;
                if app
                    .doc()
                    .shape(id)
                    .is_ok_and(|(layer, shape)| layer.visible && shape.visible)
                {
                    app.select(vec![id]);
                }
            }
            active
        }
    });
}

/// Use up to four evenly spaced samples per axis in each thumbnail pixel.
/// Every source pixel contributes when a bin is at most four pixels wide.
pub(super) fn sampled_thumbnail(
    (width, height): (u32, u32),
    side: u32,
    pixel: impl Fn(u32, u32) -> image::Rgba<u8>,
) -> image::RgbaImage {
    if width == 0 || height == 0 {
        return image::RgbaImage::new(1, 1);
    }
    let scale = (side as f32 / width.max(height) as f32).min(1.0);
    let fit = |n| ((n as f32 * scale).round() as u32).max(1);
    let (tw, th) = (fit(width), fit(height));
    let axis = |dst: u32, src: u32, size: u32| {
        let edge = |n| n * u64::from(src) / u64::from(size);
        let start = edge(u64::from(dst));
        let span = edge(u64::from(dst) + 1) - start;
        let count = span.min(4);
        (0..count).map(move |i| (start + (2 * i + 1) * span / (2 * count)) as u32)
    };
    image::RgbaImage::from_fn(tw, th, |x, y| {
        let xs = axis(x, width, tw);
        let mut sum = [0u32; 3];
        let mut alpha = 0u32;
        let mut samples = 0u32;
        for sy in axis(y, height, th) {
            for sx in xs.clone() {
                let [r, g, b, a] = pixel(sx, sy).0.map(u32::from);
                sum[0] += r * a;
                sum[1] += g * a;
                sum[2] += b * a;
                alpha += a;
                samples += 1;
            }
        }
        if alpha == 0 {
            return image::Rgba([0; 4]);
        }
        let [r, g, b] = sum.map(|v| ((v + alpha / 2) / alpha) as u8);
        image::Rgba([r, g, b, ((alpha + samples / 2) / samples) as u8])
    })
}

fn picture_list(
    ui: &mut Ui,
    app: &mut App,
    filter: &Filter,
    rename: &mut Option<Rename>,
    inspection: &mut Option<(PageId, ShapeId)>,
) {
    let inspected = inspected_picture(app, *inspection);
    let mut thumbs = std::mem::take(&mut app.object_thumbs);
    let instance = app.engine.instance();
    let current = app.page_index();
    let show_page_headings = app.doc().pages.len() > 1;
    let mut action = None;
    let mut goto = None;
    thumbs.begin_frame();
    egui::Frame::new()
        .fill(Tokens::field())
        .stroke(Stroke::new(1.0, Tokens::border()))
        .inner_margin(egui::Margin::same(1))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for index in 0..app.doc().pages.len() {
                let Some(page) = app.doc().pages.get(index) else {
                    continue;
                };
                let active = index == current;
                if show_page_headings {
                    let id = ui.make_persistent_id(("bitmap_layer_page", instance, page.id));
                    let (open, clicked) = page_heading(ui, id, &page.name, active, false);
                    if clicked && !active {
                        goto = Some(index);
                    }
                    if !open {
                        continue;
                    }
                }
                action = picture_rows(
                    ui,
                    app,
                    &mut thumbs,
                    &page.layers,
                    Some(index),
                    filter,
                    inspected,
                    rename,
                )
                .or(action.take());
            }
            let master = &app.doc().master;
            if master
                .iter()
                .any(|layer| layer.shapes.iter().any(is_picture))
            {
                let id = ui.make_persistent_id(("bitmap_layer_master", instance));
                if page_heading(ui, id, &tr("docker.master_page"), false, true).0 {
                    action = picture_rows(
                        ui,
                        app,
                        &mut thumbs,
                        master,
                        None,
                        filter,
                        inspected,
                        rename,
                    )
                    .or(action.take());
                }
            }
        });
    thumbs.trim(MAX_BYTES);
    if thumbs.waiting {
        ui.ctx().request_repaint();
    }
    app.object_thumbs = thumbs;
    match action {
        Some(ListAction::Picture(action)) => {
            apply_row_action(app, ui.ctx(), rename, inspection, action)
        }
        Some(ListAction::Pixels(pick)) => pixel_layers::apply(ui.ctx(), app, pick),
        None => {}
    }
    if let Some(index) = goto {
        app.goto_page(index);
    }
}

fn page_heading(
    ui: &mut Ui,
    id: egui::Id,
    name: &str,
    current: bool,
    master: bool,
) -> (bool, bool) {
    let (_, row) = ui.allocate_space(vec2(ui.available_width(), PAGE_ROW));
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(true);
    if !ui.is_rect_visible(row) {
        return (open, false);
    }
    let arrow_rect = Rect::from_min_max(
        row.min,
        pos2((row.left() + 22.0).min(row.right()), row.bottom()),
    );
    let name_rect = Rect::from_min_max(pos2(arrow_rect.right(), row.top()), row.max);
    let arrow = ui
        .interact(arrow_rect, id.with("arrow"), Sense::click())
        .rich_tip_with(|| crate::ui::tips::keyed("docker.expand_row"));
    let title = ui
        .interact(name_rect, id.with("name"), Sense::click())
        .rich_tip(name);
    if arrow.clicked() || (master && title.clicked()) {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    arrow.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Checkbox,
            true,
            open,
            tr("docker.expand_row"),
        )
    });
    title.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, current, name)
    });

    let painter = ui.painter();
    if current || arrow.hovered() || title.hovered() {
        let fill = if current {
            Tokens::selected_row()
        } else {
            Tokens::hovered_row()
        };
        painter.rect_filled(row, 0.0, fill);
    }
    if current || title.has_focus() || arrow.has_focus() {
        painter.rect_stroke(
            row,
            0.0,
            Stroke::new(1.0, Tokens::selected_row_line()),
            StrokeKind::Inside,
        );
    }
    let center = arrow_rect.center();
    let points = if open {
        [
            center + vec2(-3.5, -1.8),
            center + vec2(3.5, -1.8),
            center + vec2(0.0, 2.2),
        ]
    } else {
        [
            center + vec2(-1.8, -3.5),
            center + vec2(2.2, 0.0),
            center + vec2(-1.8, 3.5),
        ]
    };
    painter.add(egui::Shape::convex_polygon(
        points.to_vec(),
        Tokens::text_dim(),
        Stroke::NONE,
    ));
    let labels = painter.with_clip_rect(name_rect);
    let icon = Rect::from_center_size(
        pos2(name_rect.left() + 8.0, row.center().y),
        vec2(16.0, 16.0),
    );
    draw_b(&labels, icon, B::Page, Tokens::icon());
    labels.text(
        pos2(icon.right() + 4.0, row.center().y),
        Align2::LEFT_CENTER,
        name,
        if current {
            crate::theme::bold(13.0)
        } else {
            FontId::proportional(13.0)
        },
        Tokens::text(),
    );
    painter.hline(
        row.x_range(),
        row.bottom() - 0.5,
        Stroke::new(1.0, Tokens::border()),
    );
    (open, !master && title.clicked())
}

fn is_picture(shape: &Shape) -> bool {
    matches!(shape.kind, ShapeKind::Bitmap { .. }) || folders::is_folder(shape)
}

fn picture_rows(
    ui: &mut Ui,
    app: &App,
    thumbs: &mut ObjectThumbs,
    layers: &[Layer],
    page: Option<usize>,
    filter: &Filter,
    inspected: Option<ShapeId>,
    rename: &mut Option<Rename>,
) -> Option<ListAction> {
    let current = app.page_index();
    let folder_expanded = |id| {
        ui.data(|data| data.get_temp::<bool>(folder_state_id(app, id)))
            .unwrap_or(true)
    };
    let draft = app
        .pixel_edit
        .as_deref()
        .filter(|_| page == Some(current))
        .and_then(|edit| {
            Some((
                edit.bitmap_draft_layer()?,
                edit,
                pixel_layers::draft_entry(ui, edit)?,
            ))
        });
    let entries: Vec<_> = layers
        .iter()
        .rev()
        .flat_map(|layer| {
            let pending = draft
                .as_ref()
                .filter(|(id, edit, _)| *id == layer.id && filter.matches_draft(layer, edit));
            let pictures = folders::rows(layer, |id| filter.active() || folder_expanded(id))
                .into_iter()
                .filter(move |(shape, _)| {
                    folders::is_folder(shape) || filter.matches(app, layer, shape, inspected)
                })
                .map(move |(shape, depth)| LayerRow::Picture(layer, shape, depth));
            pending
                .into_iter()
                .map(|(_, edit, row)| LayerRow::Draft(edit, row))
                .chain(pictures)
        })
        .collect();
    let width = ui.available_width();
    if entries.is_empty() {
        let (_, row) = ui.allocate_space(vec2(width, PAGE_ROW));
        if ui.is_rect_visible(row) {
            ui.painter().with_clip_rect(row).text(
                pos2(row.left() + PICTURE_INDENT + 5.0, row.center().y),
                Align2::LEFT_CENTER,
                tr(
                    if filter.active()
                        && layers
                            .iter()
                            .any(|layer| layer.shapes.iter().any(is_picture))
                    {
                        "bitmap.filter.empty"
                    } else {
                        "bitmap.layers.empty"
                    },
                ),
                FontId::proportional(12.0),
                Tokens::text_dim(),
            );
        }
        return None;
    }

    let mut height = 0.0;
    let rows = entries
        .into_iter()
        .map(|entry| {
            let top = height;
            let style = match entry {
                LayerRow::Picture(_, shape, _)
                    if effects::effect_rows_expanded(ui, effect_rows_id(app, shape.id)) =>
                {
                    effects::layer_effects(app, shape)
                }
                _ => None,
            };
            let row_height = match entry {
                LayerRow::Draft(_, row) => row.height(),
                LayerRow::Picture(..) => {
                    ROW + style
                        .as_ref()
                        .map_or(0.0, effects::LayerEffects::rows_height)
                }
            };
            height += row_height;
            (top, entry, style, row_height)
        })
        .collect::<Vec<_>>();
    let (_, list) = ui.allocate_space(vec2(width, height));
    if !ui.is_rect_visible(list) {
        return None;
    }
    let clip = ui.clip_rect();
    let linked_layers = crate::bitmap_layer_links::linked_layers(layers);
    let mut action = None;
    for (top, entry, style, row_height) in rows {
        let y = list.top() + top;
        let end = y + row_height;
        if y > clip.bottom() {
            break;
        }
        if end < clip.top() {
            continue;
        }
        let row = Rect::from_min_size(pos2(list.left(), y), vec2(list.width(), ROW));
        let (layer, shape, depth) = match entry {
            LayerRow::Picture(layer, shape, depth) => (layer, shape, depth),
            LayerRow::Draft(edit, entry) => {
                // A pending stroke commits at the top of its own document layer.
                let rows = Rect::from_min_size(row.min, vec2(row.width(), row_height));
                action =
                    pixel_layers::draft_row(ui, app, edit, indent_row(rows, PICTURE_INDENT), entry)
                        .map(ListAction::Pixels)
                        .or(action);
                continue;
            }
        };
        let row = indent_row(row, PICTURE_INDENT + FOLDER_INDENT * depth.min(3) as f32);
        // Master pictures are shared. Pick on the current page when possible,
        // otherwise use the first page covered by the layer's scope or range.
        let page = page.or_else(|| {
            if layer.applies_to(current) {
                Some(current)
            } else {
                (0..app.doc().pages.len()).find(|index| layer.applies_to(*index))
            }
        });
        let picture = Picture {
            layer,
            shape,
            page,
            on_current_page: page == Some(current),
            inspected: inspected == Some(shape.id),
            linked: linked_layers.contains(&shape.id),
        };
        let editing = rename.as_mut().filter(|edit| edit.id == shape.id);
        let mut row_action = None;
        if ui.is_rect_visible(row) {
            let has_effects = style.is_some() || effects::has_layer_effects(app, shape);
            row_action = picture_row(ui, app, thumbs, row, picture, editing, has_effects);
            ui.painter().hline(
                row.x_range(),
                row.bottom() - 0.5,
                Stroke::new(1.0, Tokens::border()),
            );
        }
        if let Some(style) = style {
            let owner = picture.shape.id;
            let editable = picture.page.is_some() && effects::visibility_editable(app, owner);
            let effect_action =
                effects::draw_effect_rows(ui, row, effect_rows_id(app, owner), &style, editable);
            row_action = effect_action.map(RowAction::Effect).or(row_action);
        }
        if let Some(row_action) = row_action {
            action = Some(ListAction::Picture(PictureAction {
                layer: layer.id,
                shape: shape.id,
                page,
                action: row_action,
            }));
        }
    }
    action
}

fn indent_row(row: Rect, indent: f32) -> Rect {
    Rect::from_min_max(
        pos2((row.left() + indent).min(row.right()), row.top()),
        row.max,
    )
}

fn effect_rows_id(app: &App, id: ShapeId) -> egui::Id {
    egui::Id::new(("bitmap_layer_effect_rows", app.engine.instance(), id))
}

fn apply_row_action(
    app: &mut App,
    ctx: &egui::Context,
    rename: &mut Option<Rename>,
    inspection: &mut Option<(PageId, ShapeId)>,
    target: PictureAction,
) {
    let PictureAction {
        layer,
        shape: id,
        page,
        action,
    } = target;
    let changed_page = page.is_some_and(|index| index != app.page_index());
    if let Some(index) = page.filter(|_| {
        changed_page
            && matches!(
                action,
                RowAction::Rename
                    | RowAction::EditSettings
                    | RowAction::EditContents
                    | RowAction::Duplicate
                    | RowAction::Delete
                    | RowAction::InspectLocked
                    | RowAction::Ungroup
                    | RowAction::Rasterize
                    | RowAction::SelectMask { .. }
                    | RowAction::Properties
                    | RowAction::Effect(EffectRowAction::Select | EffectRowAction::Edit(_))
            )
    }) {
        app.goto_page(index);
    }
    if !matches!(
        action,
        RowAction::SelectMask { .. } | RowAction::Effect(EffectRowAction::Visibility { .. })
    ) {
        masks::clear_adjustment_target(ctx, app);
    }
    if matches!(
        action,
        RowAction::Select { .. }
            | RowAction::Properties
            | RowAction::Effect(EffectRowAction::Select | EffectRowAction::Edit(_))
            | RowAction::SelectMask { .. }
            | RowAction::SelectPixels
            | RowAction::EditSettings
    ) {
        properties::clear_component(ctx, app);
    }
    ctx.request_repaint();
    match action {
        RowAction::Effect(EffectRowAction::Visibility { effect, shown }) => {
            effects::set_effect_visible(app, ctx, id, effect, shown);
        }
        RowAction::Properties | RowAction::Effect(_) => {
            masks::select_pixels(app, id);
            *inspection = None;
            if selected_picture(app) != Some(id) {
                change_stack(app, |app, _| {
                    app.picked_layer = Some(layer);
                    app.select(vec![id]);
                    None
                });
                app.set_bitmap_pixel_tool(PixelTool::Move);
            }
            match action {
                RowAction::Effect(EffectRowAction::Edit(effect)) => {
                    effects::open_picture_style(app, ctx, id, effect);
                }
                RowAction::Properties => properties::open(app),
                _ => {}
            }
        }
        RowAction::SelectMask { toggle } => {
            if masks::select(ctx, app, id, toggle) {
                *inspection = None;
                app.picked_layer = Some(layer);
                properties::open(app);
            }
        }
        RowAction::EditContents => {
            if open_contents(ctx, app, id) {
                *inspection = None;
                app.picked_layer = Some(layer);
            }
        }
        RowAction::EditSettings => {
            *inspection = None;
            change_stack(app, |app, _| {
                app.picked_layer = Some(layer);
                app.select(vec![id]);
                None
            });
            app.set_bitmap_pixel_tool(PixelTool::Move);
            if !effects::edit_fill(app, ctx, id) {
                properties::open(app);
            }
        }
        RowAction::SelectPixels => {
            if app.bitmap_free_transform_active() {
                return;
            }
            let Some(page) = page else {
                return;
            };
            let tool = app
                .pixel_edit
                .as_ref()
                .map_or(PixelTool::Move, |pe| pe.tool);
            if changed_page {
                app.goto_page(page);
            }
            if app.open_bitmap_pixel_target(id) {
                *inspection = None;
                app.picked_layer = Some(layer);
                masks::select_pixels(app, id);
                if changed_page {
                    app.set_bitmap_pixel_tool(tool);
                }
                if let Some(edit) = app.pixel_edit.as_mut() {
                    edit.select_bitmap_alpha();
                }
            }
        }
        RowAction::Select { extend, edit } => {
            *inspection = None;
            let Some(page) = page else {
                return;
            };
            let tool = app
                .pixel_edit
                .as_ref()
                .map_or(PixelTool::Move, |pe| pe.tool);
            let paints = !matches!(tool, PixelTool::Move | PixelTool::Pan | PixelTool::Zoom);
            let shape = app.doc().find_shape(id);
            let embedded = shape.is_some_and(bitmap_layer_kind::is_embedded);
            let is_adjustment = shape.is_some_and(tracedraw_render::is_bitmap_adjustment);
            let document_only = embedded || is_adjustment;
            let edit = !document_only && (edit || !app.bitmap_object_mode() || paints);
            let changed_page = page != app.page_index();
            if changed_page {
                app.goto_page(page);
            }
            app.picked_layer = Some(layer);
            if app.doc().find_shape(id).is_some_and(folders::is_folder) {
                change_stack(app, |app, _| {
                    folders::select(app, id, extend && !changed_page);
                    None
                });
                app.set_bitmap_pixel_tool(PixelTool::Move);
                return;
            }
            if edit {
                if app.open_bitmap_pixel_target(id) {
                    masks::select_pixels(app, id);
                }
            } else {
                if document_only && !app.bitmap_object_mode() {
                    app.finish_bitmap_workspace_edit();
                    app.ensure_bitmap_editor();
                }
                let mut ids = if extend && !changed_page {
                    app.selection.clone()
                } else {
                    Vec::new()
                };
                if let Some(index) = ids.iter().position(|picked| *picked == id) {
                    ids.remove(index);
                } else {
                    ids.push(id);
                }
                app.select(ids);
            }
            if is_adjustment {
                app.set_bitmap_pixel_tool(PixelTool::Move);
            } else if changed_page || embedded {
                app.set_bitmap_pixel_tool(tool);
            }
        }
        RowAction::InspectLocked => change_stack(app, |app, _| {
            app.select(Vec::new());
            *inspection = Some((app.page, id));
            None
        }),
        RowAction::Rasterize => change_stack(app, |app, active| {
            if app.rasterize_bitmap_layer(id) && changed_page {
                app.picked_layer = Some(layer);
                app.select(vec![id]);
            }
            active
        }),
        RowAction::Visible(visible) => change_stack(app, |app, active| {
            if !folders::set_visible(app, id, visible) {
                app.run(Command::SetVisible {
                    shapes: vec![id],
                    visible,
                });
            }
            let selection = app
                .selection
                .iter()
                .copied()
                .filter(|id| app.doc().find_shape(*id).is_some_and(|shape| shape.visible))
                .collect();
            app.select(selection);
            active.filter(|id| app.can_edit_bitmap(*id))
        }),
        RowAction::Locked(locked) => {
            if page == Some(app.page_index())
                && (picture_selected(app, id) || inspected_picture(app, *inspection) == Some(id))
            {
                apply_appearance(app, id, Edit::Lock(Lock::All, locked), inspection);
            } else {
                change_stack(app, |app, active| {
                    bitmap_layer_locks::set(app, id, Lock::All, locked);
                    active
                });
            }
        }
        RowAction::UnlockBackground => change_stack(app, |app, active| {
            bitmap_layer_locks::unlock_background(app, id);
            active
        }),
        RowAction::Move { source, to } => reorder(app, source, id, to),
        RowAction::Ungroup => change_stack(app, |app, active| {
            folders::ungroup(app, id);
            active
        }),
        RowAction::Rename => {
            if let Some((_, shape)) = actions::editable(app, id).or_else(|| {
                app.doc()
                    .shape(id)
                    .ok()
                    .filter(|(layer, shape)| {
                        !layer.locked && !shape.locked && folders::is_folder(shape)
                    })
                    .map(|(layer, shape)| (layer.id, shape))
            }) {
                *rename = Some(Rename {
                    id,
                    text: picture_name(shape),
                    focus: true,
                });
            }
        }
        RowAction::CancelRename => *rename = None,
        RowAction::SetName(name) => {
            *rename = None;
            change_stack(app, |app, active| {
                if app.doc().shape(id).is_ok_and(|(layer, shape)| {
                    !layer.locked && !shape.locked && folders::is_folder(shape)
                }) {
                    let name = name.trim();
                    if !name.is_empty()
                        && app.doc().find_shape(id).and_then(|s| s.name.as_deref()) != Some(name)
                    {
                        app.run(Command::SetShapeName {
                            shape: id,
                            name: Some(name.to_owned()),
                        });
                    }
                } else {
                    actions::rename(app, id, name);
                }
                active
            });
        }
        RowAction::Duplicate => change_picture(app, id, PixelCmd::LayerDuplicate),
        RowAction::Delete => change_picture(app, id, PixelCmd::LayerDelete),
    }
}

fn deselect(app: &mut App, id: ShapeId) {
    if app.selection.contains(&id) {
        app.select(
            app.selection
                .iter()
                .copied()
                .filter(|picked| *picked != id)
                .collect(),
        );
    }
}

pub(super) fn picture_name(shape: &Shape) -> String {
    shape
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| tr("kind.bitmap_short"))
}

fn folder_state_id(app: &App, id: ShapeId) -> egui::Id {
    egui::Id::new(("bitmap_layer_folder_open", app.engine.instance(), id))
}

fn picture_row(
    ui: &mut Ui,
    app: &App,
    thumbs: &mut ObjectThumbs,
    row: Rect,
    picture: Picture<'_>,
    mut rename: Option<&mut Rename>,
    has_effects: bool,
) -> Option<RowAction> {
    let Picture {
        layer,
        shape,
        page,
        on_current_page,
        inspected,
        linked,
    } = picture;
    let folder = folders::is_folder(shape);
    let is_adjustment = tracedraw_render::is_bitmap_adjustment(shape);
    let size = if is_adjustment {
        None
    } else {
        crate::bitmap_paint_bounds::source_size(shape)
    };
    let instance = app.engine.instance();
    let id = ui.id().with(("bitmap_picture_layer", instance, shape.id));
    let visible = layer.visible && shape.visible;
    let locked = layer.locked || shape.locked;
    let background = bitmap_layer_locks::is_background(shape);
    let editable = !locked && !background && page.is_some();
    let has_settings = adjustment::has_settings(shape) || effects::has_fill_settings(shape);
    let duplicable = !folder && !locked && page.is_some();
    let selectable = (visible || folder) && !locked && page.is_some();
    let draggable = !locked && !background && on_current_page;
    let inspectable = locked && page.is_some();
    let selected = on_current_page
        && (inspected || picture_selected(app, shape.id))
        && !properties::component_selected(ui.ctx(), app);
    let painter = ui.painter().clone();
    if selected {
        painter.rect_filled(row, 0.0, Tokens::selected_row());
        painter.rect_stroke(
            row,
            0.0,
            Stroke::new(1.0, Tokens::selected_row_line()),
            StrokeKind::Inside,
        );
    } else if ui.rect_contains_pointer(row) {
        painter.rect_filled(row, 0.0, Tokens::hovered_row());
    }

    let tile = Rect::from_min_size(pos2(row.left() + 48.0, row.top() + 4.0), vec2(THUMB, THUMB));
    if folder {
        let state = folder_state_id(app, shape.id);
        let mut open = ui.data(|data| data.get_temp::<bool>(state)).unwrap_or(true);
        let expand =
            Rect::from_center_size(pos2(row.left() + 34.0, row.center().y), vec2(20.0, 20.0));
        let label = tr("docker.expand_row");
        let response = ui
            .interact(expand, id.with("expand"), Sense::click())
            .rich_tip(&label);
        if response.clicked() {
            open = !open;
            ui.data_mut(|data| data.insert_temp(state, open));
        }
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, open, &label)
        });
        crate::theme::paint_icon_button(&painter, expand, response.hovered(), false);
        let center = expand.center();
        let points = if open {
            [
                center + vec2(-3.5, -2.0),
                center + vec2(3.5, -2.0),
                center + vec2(0.0, 2.5),
            ]
        } else {
            [
                center + vec2(-2.0, -3.5),
                center + vec2(-2.0, 3.5),
                center + vec2(2.5, 0.0),
            ]
        };
        painter.add(egui::Shape::convex_polygon(
            points.to_vec(),
            Tokens::icon(),
            Stroke::NONE,
        ));
        footer::draw_folder(
            &painter,
            tile.shrink(5.0),
            if visible {
                Tokens::icon()
            } else {
                Tokens::icon_off()
            },
        );
    } else if is_adjustment {
        painter.rect_filled(tile, 0.0, Tokens::field());
        painter.rect_stroke(
            tile,
            0.0,
            Stroke::new(1.0, Tokens::border()),
            StrokeKind::Inside,
        );
        controls::draw_kind(
            &painter,
            tile.shrink(7.0),
            bitmap_layer_kind::Kind::Adjustment,
            super::propbar::icon_color(visible),
        );
    } else {
        crate::ui::before_after::checkerboard(&painter, tile);
        let px = (THUMB * ui.ctx().pixels_per_point()).round().max(4.0) as u32;
        let drawing = (instance, app.engine.revision());
        if let Thumb::Picture(texture, [w, h]) = thumbs.get(ui.ctx(), app.doc(), drawing, shape, px)
        {
            let fit = vec2(w as f32, h as f32) * (THUMB / w.max(h).max(1) as f32);
            painter.image(
                texture,
                Rect::from_center_size(tile.center(), fit),
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                if visible {
                    Color32::WHITE
                } else {
                    Color32::from_white_alpha(90)
                },
            );
        }
        painter.rect_stroke(
            tile,
            0.0,
            Stroke::new(1.0, Tokens::border()),
            StrokeKind::Inside,
        );
        let kind = bitmap_layer_kind::kind(shape);
        if kind != bitmap_layer_kind::Kind::Pixels && row.right() >= tile.right() {
            let badge =
                Rect::from_min_size(tile.right_bottom() - vec2(15.0, 15.0), vec2(15.0, 15.0));
            painter.rect_filled(badge, 0.0, Tokens::field());
            controls::draw_kind(&painter, badge.shrink(1.0), kind, Tokens::icon());
        }
    }

    let name = picture_name(shape);
    let mask_tile = Rect::from_min_size(tile.right_top() + vec2(8.0, 0.0), tile.size());
    let mask = masks::thumbnail(ui, app, shape, THUMB);
    let text_x = if mask.is_some() {
        mask_tile.right()
    } else {
        tile.right()
    } + 4.0;
    let right = row.right() - 20.0 * f32::from(u8::from(linked) + u8::from(has_effects));
    let has_name_space = right > text_x + 4.0;
    let slot = Rect::from_min_max(
        pos2((tile.left() - 2.0).min(row.right()), row.top()),
        pos2(right.max(tile.left() - 2.0).min(row.right()), row.bottom()),
    );
    let response = ui.interact(
        slot,
        id,
        if draggable {
            Sense::click_and_drag()
        } else {
            Sense::click()
        },
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            selectable || inspectable,
            selected,
            &name,
        )
    });
    let mut action = None;
    if draggable && response.drag_started_by(egui::PointerButton::Primary) && rename.is_none() {
        egui::DragAndDrop::set_payload(ui.ctx(), LayerDrag(instance, shape.id));
    }
    let drop = response
        .dnd_hover_payload::<LayerDrag>()
        .and_then(|source| {
            let y = ui.input(|i| i.pointer.interact_pos())?.y;
            let to = if folder && (y - row.center().y).abs() < ROW * 0.28 {
                Placement::Inside
            } else if y <= row.center().y {
                Placement::Above
            } else {
                Placement::Below
            };
            (source.0 == instance && can_reorder(app, source.1, shape.id, to)).then_some(to)
        });
    if let Some(to) = drop {
        let stroke = Stroke::new(2.0, Tokens::ACCENT);
        match to {
            Placement::Inside => painter.rect_stroke(row, 0.0, stroke, StrokeKind::Inside),
            Placement::Above => painter.hline(row.x_range(), row.top() + 1.0, stroke),
            Placement::Below => painter.hline(row.x_range(), row.bottom() - 1.0, stroke),
        };
        if let Some(source) = response.dnd_release_payload::<LayerDrag>() {
            action = Some(RowAction::Move {
                source: source.1,
                to,
            });
        }
    } else if response.clicked() && inspectable {
        action = Some(RowAction::InspectLocked);
    } else if response.clicked() && selectable && rename.is_none() {
        let modifiers = ui.input(|i| i.modifiers);
        let extend = app.bitmap_object_mode() && (modifiers.command || modifiers.shift);
        let pointer = response.interact_pointer_pos();
        if !folder
            && !is_adjustment
            && modifiers.command
            && !modifiers.shift
            && !modifiers.alt
            && pointer.is_some_and(|p| tile.contains(p))
        {
            action = Some(RowAction::SelectPixels);
        } else if editable
            && has_settings
            && !extend
            && response.double_clicked()
            && pointer.is_some_and(|p| tile.contains(p))
        {
            action = Some(RowAction::EditSettings);
        } else if editable
            && !pointer.is_some_and(|p| p.x < text_x)
            && !extend
            && response.double_clicked()
        {
            action = Some(RowAction::Rename);
        } else {
            action = Some(RowAction::Select {
                extend,
                edit: false,
            });
        }
    }
    egui::Popup::context_menu(&response)
        .id(id.with("menu"))
        .style(crate::ui::menus::menu_popup_style)
        .show(|ui| {
            crate::ui::menus::body(ui, |ui| {
                let embedded = bitmap_layer_kind::is_embedded(shape);
                let contents = !folder
                    && !is_adjustment
                    && !embedded
                    && picture_has_contents(ui.ctx(), app, shape.id);
                let (edit_label, edit_action) = if contents {
                    ("menu.object.clip_frame_edit", RowAction::EditContents)
                } else {
                    (
                        "menu.bitmaps.edit_inside",
                        RowAction::Select {
                            extend: false,
                            edit: true,
                        },
                    )
                };
                for (key, icon, enabled, item) in [
                    (
                        "docker.properties",
                        LayerIcon::TextLayer,
                        selectable,
                        RowAction::Properties,
                    ),
                    (
                        edit_label,
                        LayerIcon::TextLayer,
                        !folder
                            && !is_adjustment
                            && selectable
                            && !embedded
                            && !app.bitmap_free_transform_active(),
                        edit_action,
                    ),
                    (
                        "bitmap.layers.rasterize",
                        LayerIcon::Flatten,
                        page.is_some() && bitmap_layer_kind::can_rasterize(layer, shape),
                        RowAction::Rasterize,
                    ),
                    (
                        "pixel.layer.rename_cmd",
                        LayerIcon::Rename,
                        editable,
                        RowAction::Rename,
                    ),
                    (
                        "pixel.layer.duplicate",
                        LayerIcon::Duplicate,
                        duplicable,
                        RowAction::Duplicate,
                    ),
                    (
                        "pixel.layer.delete",
                        LayerIcon::Delete,
                        editable && (!folder || folders::can_delete(app, &[shape.id])),
                        RowAction::Delete,
                    ),
                    (
                        "menu.object.group_ungroup",
                        LayerIcon::Flatten,
                        editable && folders::can_delete(app, &[shape.id]),
                        RowAction::Ungroup,
                    ),
                ] {
                    if (folder && matches!(item, RowAction::Select { .. } | RowAction::Duplicate))
                        || (!folder && matches!(item, RowAction::Ungroup))
                    {
                        continue;
                    }
                    if (matches!(item, RowAction::Rasterize)
                        && !bitmap_layer_kind::is_embedded(shape))
                        || (matches!(item, RowAction::Select { edit: true, .. }) && is_adjustment)
                    {
                        continue;
                    }
                    let pic = |p: &egui::Painter, r: Rect, ink: Color32| {
                        draw_icon(p, r.expand(2.0), icon, ink)
                    };
                    if crate::ui::menus::item_drawn(ui, &tr(key), "", enabled, key, &pic) {
                        action = Some(item);
                    }
                }
            })
        });
    if let Some(mask) = mask {
        if masks::draw_thumbnail(
            ui,
            app,
            id.with("mask"),
            mask_tile,
            shape.id,
            &mask,
            selectable,
        ) {
            action = Some(RowAction::SelectMask {
                toggle: ui.input(|i| i.modifiers.shift),
            });
        }
        if selected && !masks::is_selected(ui.ctx(), app, shape.id) {
            painter.rect_stroke(
                tile,
                0.0,
                Stroke::new(1.5, Tokens::ACCENT),
                StrokeKind::Inside,
            );
        }
    }
    if has_effects {
        let badge = Rect::from_center_size(
            pos2(
                row.right() - if linked { 30.0 } else { 10.0 },
                row.center().y,
            ),
            vec2(20.0, 20.0),
        );
        effects::toggle_effect_rows(ui, badge, effect_rows_id(app, shape.id));
    }
    if has_name_space {
        if let Some(edit) = rename.as_mut() {
            let area = Rect::from_min_max(
                pos2(text_x, row.top() + 3.0),
                pos2(right - 2.0, row.bottom() - 3.0),
            );
            let field = ui.put(
                area,
                egui::TextEdit::singleline(&mut edit.text)
                    .id(id.with("rename"))
                    .desired_width(area.width()),
            );
            if edit.focus {
                field.request_focus();
                edit.focus = false;
            } else if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                field.surrender_focus();
                action = Some(RowAction::CancelRename);
            } else if !field.has_focus() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                field.surrender_focus();
                action = Some(RowAction::SetName(edit.text.clone()));
            }
        } else {
            let labels =
                painter.with_clip_rect(Rect::from_x_y_ranges(text_x..=right, row.y_range()));
            labels.text(
                pos2(
                    text_x,
                    if folder {
                        row.center().y
                    } else {
                        row.top() + 4.0
                    },
                ),
                if folder {
                    Align2::LEFT_CENTER
                } else {
                    Align2::LEFT_TOP
                },
                &name,
                FontId::proportional(13.0),
                if visible {
                    Tokens::text()
                } else {
                    Tokens::text_dim()
                },
            );
            if let Some((width, height)) = size {
                labels.text(
                    pos2(text_x, row.bottom() - 4.0),
                    Align2::LEFT_BOTTOM,
                    format!("{width} \u{00d7} {height} px"),
                    FontId::proportional(11.0),
                    Tokens::text_dim(),
                );
            }
        }
    }
    if linked {
        let badge =
            Rect::from_center_size(pos2(row.right() - 10.0, row.center().y), vec2(16.0, 16.0));
        footer::draw_link(&painter, badge, Tokens::icon());
    }
    for (index, (on, yes, no, key, clicked)) in [
        (
            folders::eye_open(shape),
            LayerIcon::Shown,
            LayerIcon::Hidden,
            "pixel.layer.visible_tip",
            RowAction::Visible(!folders::eye_open(shape)),
        ),
        (
            locked || background,
            LayerIcon::Locked,
            LayerIcon::Unlocked,
            if shape.locked || background {
                "pixel.layer.unlock_cmd"
            } else {
                "pixel.layer.lock_cmd"
            },
            if background && !shape.locked {
                RowAction::UnlockBackground
            } else {
                RowAction::Locked(!shape.locked)
            },
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let rect = Rect::from_min_size(
            pos2(
                row.left() + 2.0 + 22.0 * index as f32,
                row.center().y - 10.0,
            ),
            vec2(20.0, 20.0),
        );
        if folder && index == 1 {
            continue;
        }
        let enabled = !layer.locked && (index != 0 || layer.visible);
        let label = tr(key);
        let button = ui
            .interact(
                rect,
                id.with(index),
                if enabled {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            )
            .rich_tip(&label);
        button.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, on, &label)
        });
        crate::theme::paint_icon_button(&painter, rect, enabled && button.hovered(), false);
        let ink = if on && enabled {
            Tokens::icon()
        } else {
            Tokens::icon_off()
        };
        draw_icon(&painter, rect.shrink(2.0), if on { yes } else { no }, ink);
        if button.clicked() {
            action = Some(clicked);
        }
    }
    action
}
