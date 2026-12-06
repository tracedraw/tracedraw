//! The standalone bitmap workspace's layer style dialog.

use super::style_edit::{self, Apply, Opening, Preview, StyleEdit};
use super::{style_fields, Effect};
use crate::app::{App, EditorKind};
use crate::bitmap_layer_appearance::Appearance;
use crate::i18n::tr;
use crate::pixel_edit::PixelImage;
use crate::pixel_style::LayerStyle;
use crate::theme::Tokens;
use egui::{
    vec2, Align, Button, Color32, ColorImage, Context, Frame, Id, Label, Layout, Modal, RichText,
    ScrollArea, TextureHandle, TextureOptions, Ui, WidgetInfo, WidgetType,
};
use image::{Rgba, RgbaImage};
use std::task::Poll;
use tracedraw_core::ShapeId;

const DIALOG: &str = "bitmap_layer_style_dialog";
const WIDTH: f32 = 746.0;
const BODY_HEIGHT: f32 = 360.0;
const GUTTER: f32 = 12.0;
const PANEL_MARGIN: i8 = 10;
const SAMPLE_SIZE: u32 = 110;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Blend,
    Effect(Effect),
}

impl Page {
    fn key(self) -> &'static str {
        match self {
            Self::Blend => "bitmap.layers.blending_options",
            Self::Effect(effect) => effect.key(),
        }
    }
}

#[derive(Clone)]
struct Dialog {
    edit: StyleEdit,
    original: (LayerStyle, Appearance),
    page: Page,
    toggled_effects: u16,
    preview: bool,
    sample: Option<Sample>,
    apply: Option<Apply>,
}

#[derive(Clone, Copy)]
enum Intent {
    Edit(Page),
    Visibility { effect: Option<Effect>, shown: bool },
}

#[derive(Clone)]
enum StyleWindow {
    Opening(Box<Opening>, Intent),
    Editing(Box<Dialog>),
    Applying(Box<StyleEdit>, Apply),
}

impl StyleWindow {
    fn is_current(&self, app: &App) -> bool {
        app.has_document()
            && !app.show_welcome
            && !app.fullscreen_preview
            && app.print_preview.is_none()
            && (!app.page_sorter || app.multipage)
            && matches!(app.dialog, crate::ui::dialogs::Dialog::None)
            && match self {
                Self::Opening(opening, _) => opening.valid(app),
                Self::Editing(dialog) => dialog.edit.valid(app),
                Self::Applying(edit, _) => edit.valid(app),
            }
    }
}

impl Dialog {
    fn new(edit: StyleEdit, page: Page) -> Self {
        Self {
            original: (edit.style, edit.appearance),
            edit,
            page,
            toggled_effects: 0,
            preview: true,
            sample: None,
            apply: None,
        }
    }

    fn select_page(&mut self, page: Page) {
        self.page = page;
        if let Page::Effect(effect) = page {
            if self.toggled_effects & effect.bit() == 0 && !self.edit.has_effect(effect) {
                *effect.check(&mut self.edit.style) = true;
            }
        }
    }
}

#[derive(Clone)]
struct Sample {
    values: (LayerStyle, Appearance),
    background: [Color32; 2],
    texture: TextureHandle,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    KeepOpen,
    Apply,
    Cancel,
}

pub(in crate::ui) fn style_enabled(app: &App) -> bool {
    StyleEdit::enabled(app)
}

pub(in crate::ui) fn open_style(app: &App, ctx: &Context) {
    open_dialog(app, ctx, Page::Blend);
}

/// Edit the composite style of a selected layer in the standalone bitmap
/// workspace, independently of any open component-pixel session.
pub(in crate::ui) fn open_picture_style(
    app: &App,
    ctx: &Context,
    id: ShapeId,
    effect: Option<Effect>,
) {
    open_picture(app, ctx, id, effect.map_or(Page::Blend, Page::Effect));
}

pub(in crate::ui) fn open_pixel_layer_style(app: &App, ctx: &Context, effect: Option<Effect>) {
    open_dialog(app, ctx, effect.map_or(Page::Blend, Page::Effect));
}

pub(in crate::ui) fn set_pixel_layer_effect_visible(
    app: &App,
    ctx: &Context,
    index: usize,
    effect: Option<Effect>,
    shown: bool,
) {
    if !style_holds_focus(app, ctx) {
        if let Some(opening) = Opening::for_pixel_visibility(app, ctx, index) {
            store(
                ctx,
                StyleWindow::Opening(Box::new(opening), Intent::Visibility { effect, shown }),
            );
        }
    }
}

fn open_dialog(app: &App, ctx: &Context, page: Page) {
    if style_holds_focus(app, ctx) {
        return;
    }
    if let Some(opening) = Opening::new(app, ctx) {
        store(
            ctx,
            StyleWindow::Opening(Box::new(opening), Intent::Edit(page)),
        );
    }
}

pub(in crate::ui) fn set_effect_visible(
    app: &mut App,
    ctx: &Context,
    id: ShapeId,
    effect: Option<Effect>,
    shown: bool,
) {
    if style_holds_focus(app, ctx) {
        return;
    }
    if let Some(opening) = Opening::for_visibility(app, ctx, id) {
        store(
            ctx,
            StyleWindow::Opening(Box::new(opening), Intent::Visibility { effect, shown }),
        );
    }
}

fn open_picture(app: &App, ctx: &Context, id: ShapeId, page: Page) {
    if !style_holds_focus(app, ctx) {
        if let Some(opening) = Opening::for_picture(app, ctx, id) {
            store(
                ctx,
                StyleWindow::Opening(Box::new(opening), Intent::Edit(page)),
            );
        }
    }
}

fn store(ctx: &Context, window: StyleWindow) {
    ctx.data_mut(|data| data.insert_temp(Id::new(DIALOG), window));
    ctx.request_repaint();
}

pub(in crate::ui) fn style_holds_focus(app: &App, ctx: &Context) -> bool {
    app.editor == EditorKind::Bitmap
        && ctx
            .data(|data| data.get_temp::<StyleWindow>(Id::new(DIALOG)))
            .is_some_and(|dialog| dialog.is_current(app))
}

// The active drawing can change in a frame with no bitmap canvas to draw.
pub(in crate::ui) fn discard_inactive_style(app: &App, ctx: &Context) {
    let id = Id::new(DIALOG);
    let inactive = ctx
        .data(|data| data.get_temp::<StyleWindow>(id))
        .is_some_and(|dialog| !dialog.is_current(app));
    if inactive {
        ctx.data_mut(|data| data.remove::<StyleWindow>(id));
        style_edit::stage_preview(ctx, app, None, false, false);
    }
}

pub(in crate::ui) fn show_style(app: &mut App, ctx: &Context) {
    let id = Id::new(DIALOG);
    let Some(window) = ctx.data_mut(|data| {
        let dialog = data.get_temp::<StyleWindow>(id);
        data.remove::<StyleWindow>(id);
        dialog
    }) else {
        return;
    };
    if !window.is_current(app) {
        style_edit::stage_preview(ctx, app, None, false, false);
        return;
    }

    let mut dialog = match window {
        StyleWindow::Opening(mut opening, intent) => match opening.poll() {
            Poll::Ready(Some(mut edit)) => match intent {
                Intent::Edit(page) => Box::new(Dialog::new(edit, page)),
                Intent::Visibility { effect, shown } => {
                    set_visibility(&mut edit.style, effect, shown);
                    advance_visibility(app, ctx, Box::new(edit), Apply::default());
                    return;
                }
            },
            Poll::Ready(None) => {
                app.status = tr("pixel.status.unreadable");
                return;
            }
            Poll::Pending => {
                if !matches!(intent, Intent::Edit(_)) || !cancel_while_opening(ctx, id) {
                    ctx.data_mut(|data| {
                        data.insert_temp(id, StyleWindow::Opening(opening, intent));
                    });
                }
                return;
            }
        },
        StyleWindow::Editing(dialog) => dialog,
        StyleWindow::Applying(edit, apply) => {
            advance_visibility(app, ctx, edit, apply);
            return;
        }
    };

    let screen = ctx.content_rect().size();
    let width = (screen.x - 40.0).clamp(100.0, WIDTH);
    let modal = Modal::new(id.with("modal"))
        .backdrop_color(Color32::from_black_alpha(56))
        .show(ctx, |ui| {
            ui.set_width(width);
            let close = header(ui);
            ui.add_space(5.0);
            let action = if width >= 620.0 {
                let height = (screen.y - 100.0).clamp(100.0, BODY_HEIGHT);
                columns(ui, &mut dialog, width, height)
            } else {
                let height = (screen.y - 175.0).clamp(70.0, BODY_HEIGHT);
                compact(ui, &mut dialog, height)
            };
            if close {
                Action::Cancel
            } else {
                action
            }
        });
    crate::ui::chrome::keep_tab_in(ctx, modal.response.layer_id);

    if modal.inner == Action::Cancel || (modal.inner == Action::KeepOpen && modal.should_close()) {
        style_edit::stage_preview(ctx, app, None, false, false);
        return;
    }
    if modal.inner == Action::Apply {
        dialog.apply = Some(Apply::default());
    }
    let preview = style_edit::stage_preview(
        ctx,
        app,
        Some(&dialog.edit),
        dialog.preview,
        dialog.apply.is_none(),
    );
    if dialog
        .apply
        .as_mut()
        .is_some_and(|apply| apply.advance(ctx, app, &dialog.edit, &preview))
    {
        style_edit::stage_preview(ctx, app, None, false, false);
    } else {
        ctx.data_mut(|data| data.insert_temp(id, StyleWindow::Editing(dialog)));
    }
}

fn set_visibility(style: &mut LayerStyle, effect: Option<Effect>, shown: bool) {
    if let Some(effect) = effect {
        *effect.check(style) = shown;
    } else {
        style.on = shown;
    }
}

fn advance_visibility(app: &mut App, ctx: &Context, edit: Box<StyleEdit>, mut apply: Apply) {
    if !apply.advance(ctx, app, &edit, &Preview::default()) {
        ctx.data_mut(|data| data.insert_temp(Id::new(DIALOG), StyleWindow::Applying(edit, apply)));
    }
}

fn cancel_while_opening(ctx: &Context, id: Id) -> bool {
    let modal = Modal::new(id.with("modal"))
        .backdrop_color(Color32::from_black_alpha(56))
        .show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 40.0).clamp(100.0, 300.0));
            let close = header(ui);
            let cancel = ui
                .horizontal(|ui| {
                    ui.spinner();
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.button(tr("dialog.cancel")).clicked()
                    })
                    .inner
                })
                .inner;
            close || cancel
        });
    crate::ui::chrome::keep_tab_in(ctx, modal.response.layer_id);
    modal.inner || modal.should_close()
}

fn header(ui: &mut Ui) -> bool {
    let close = ui
        .horizontal(|ui| {
            ui.heading(tr("bitmap.layers.style_title"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = tr("dialog.close");
                let button =
                    ui.add_sized([26.0, 24.0], Button::new("×").frame_when_inactive(false));
                button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
                button.on_hover_text(label).clicked()
            })
            .inner
        })
        .inner;
    ui.separator();
    close
}

fn columns(ui: &mut Ui, dialog: &mut Dialog, width: f32, height: f32) -> Action {
    let sidebar = (width * 0.25).min(178.0);
    let actions = 124.0;
    let form_width = width - sidebar - actions - GUTTER * 2.0;
    let applying = dialog.apply.is_some();
    ui.spacing_mut().item_spacing.x = GUTTER;
    ui.horizontal_top(|ui| {
        panel(ui, "effects", sidebar, height, Tokens::panel(), |ui| {
            ui.add_enabled_ui(!applying, |ui| navigation(ui, dialog));
        });
        panel(ui, "fields", form_width, height, Tokens::field(), |ui| {
            ui.add_enabled_ui(!applying, |ui| fields(ui, dialog));
        });
        ui.vertical(|ui| {
            ui.set_width(actions);
            ui.spacing_mut().item_spacing.y = 8.0;
            let action = confirm(ui, actions, 30.0, applying);
            let cancel = ui
                .add_sized([actions, 30.0], Button::new(tr("dialog.cancel")))
                .clicked();
            ui.add_space(4.0);
            ui.add_enabled_ui(!applying, |ui| {
                ui.checkbox(&mut dialog.preview, tr("dialog.preview"))
            });
            if height >= 237.0 {
                ui.vertical_centered(|ui| {
                    sample(ui, dialog, SAMPLE_SIZE as f32);
                });
            }
            if cancel {
                Action::Cancel
            } else {
                action
            }
        })
        .inner
    })
    .inner
}

fn panel(
    ui: &mut Ui,
    id: &'static str,
    width: f32,
    height: f32,
    fill: Color32,
    contents: impl FnOnce(&mut Ui),
) {
    let inset = f32::from(PANEL_MARGIN) * 2.0 + 2.0;
    Frame::new()
        .fill(fill)
        .stroke((1.0, Tokens::border()))
        .corner_radius(5)
        .inner_margin(PANEL_MARGIN)
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(width - inset);
                ui.set_min_height(height - inset);
                ScrollArea::vertical()
                    .id_salt(id)
                    .max_height(height - inset)
                    .auto_shrink([false, true])
                    .show(ui, contents);
            });
        });
}

fn navigation(ui: &mut Ui, dialog: &mut Dialog) {
    ui.spacing_mut().item_spacing.y = 3.0;
    ui.spacing_mut().item_spacing.x = 4.0;
    for page in std::iter::once(Page::Blend).chain(Effect::ALL.map(Page::Effect)) {
        ui.push_id(page.key(), |ui| {
            ui.horizontal(|ui| {
                ui.add_space(2.0);
                let name = tr(page.key());
                if let Page::Effect(effect) = page {
                    let checked = effect.check(&mut dialog.edit.style);
                    let check = ui.add_sized([20.0, 24.0], egui::Checkbox::without_text(checked));
                    check.widget_info(|| {
                        WidgetInfo::selected(WidgetType::Checkbox, true, *checked, &name)
                    });
                    if check.changed() {
                        dialog.toggled_effects |= effect.bit();
                        dialog.page = page;
                    }
                } else {
                    ui.allocate_space(vec2(20.0, 24.0));
                }
                let row =
                    Button::selectable(dialog.page == page, (name.as_str(), egui::Atom::grow()))
                        .min_size(vec2(ui.available_width(), 24.0))
                        .truncate();
                if ui.add(row).on_hover_text(name).clicked() {
                    dialog.select_page(page);
                }
            });
        });
    }
}

fn fields(ui: &mut Ui, dialog: &mut Dialog) {
    ui.push_id(dialog.page.key(), |ui| {
        ui.label(RichText::new(tr(dialog.page.key())).strong());
        ui.add_space(2.0);
        ui.separator();
        ui.add_space(4.0);
        ui.spacing_mut().item_spacing.y = 6.0;
        match dialog.page {
            Page::Blend => style_fields::blending(ui, &mut dialog.edit.appearance),
            Page::Effect(effect) => {
                style_fields::effect(ui, effect, &mut dialog.edit.style);
            }
        }
    });
}

fn compact(ui: &mut Ui, dialog: &mut Dialog, height: f32) -> Action {
    let applying = dialog.apply.is_some();
    ui.add_enabled_ui(!applying, |ui| {
        ui.horizontal_wrapped(|ui| {
            let mut page = dialog.page;
            egui::ComboBox::from_id_salt("effect_page")
                .selected_text(tr(dialog.page.key()))
                .width(ui.available_width().clamp(96.0, 180.0))
                .show_ui(ui, |ui| {
                    for option in std::iter::once(Page::Blend).chain(Effect::ALL.map(Page::Effect))
                    {
                        ui.selectable_value(&mut page, option, tr(option.key()));
                    }
                });
            if page != dialog.page {
                dialog.select_page(page);
            }
            if let Page::Effect(effect) = dialog.page {
                let checked = effect.check(&mut dialog.edit.style);
                if ui.checkbox(checked, tr(effect.key())).changed() {
                    dialog.toggled_effects |= effect.bit();
                }
            }
        });
    });
    ui.add_space(4.0);
    panel(
        ui,
        "fields_compact",
        ui.available_width(),
        height,
        Tokens::field(),
        |ui| {
            ui.add_enabled_ui(!applying, |ui| fields(ui, dialog));
        },
    );
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        if ui.available_width() >= 380.0 {
            sample(ui, dialog, 42.0);
        }
        ui.add_enabled_ui(!applying, |ui| {
            ui.checkbox(&mut dialog.preview, tr("dialog.preview"))
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let action = confirm(ui, 100.0, 28.0, applying);
            if ui
                .add_sized([82.0, 28.0], Button::new(tr("dialog.cancel")))
                .clicked()
            {
                Action::Cancel
            } else {
                action
            }
        })
        .inner
    })
    .inner
}

fn confirm(ui: &mut Ui, width: f32, height: f32, applying: bool) -> Action {
    if applying {
        ui.allocate_ui_with_layout(
            vec2(width, height),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spinner();
                ui.add(Label::new(tr("bitmap.layers.style_applying")).truncate());
            },
        );
        return Action::KeepOpen;
    }
    let ok = Button::new(
        RichText::new(tr("dialog.ok"))
            .color(Color32::WHITE)
            .strong(),
    )
    .fill(Tokens::ACCENT);
    if ui.add_sized([width, height], ok).clicked() {
        Action::Apply
    } else {
        Action::KeepOpen
    }
}

fn sample(ui: &mut Ui, dialog: &mut Dialog, size: f32) {
    let values = if dialog.preview {
        (dialog.edit.style, dialog.edit.appearance)
    } else {
        dialog.original
    };
    let background = [Tokens::field(), Tokens::panel_dark()];
    let texture = match &mut dialog.sample {
        Some(sample) => {
            if sample.values != values || sample.background != background {
                sample
                    .texture
                    .set(render_sample(values, background), TextureOptions::LINEAR);
                sample.values = values;
                sample.background = background;
            }
            &sample.texture
        }
        slot => {
            let texture = ui.ctx().load_texture(
                "bitmap_layer_style_sample",
                render_sample(values, background),
                TextureOptions::LINEAR,
            );
            &slot
                .insert(Sample {
                    values,
                    background,
                    texture,
                })
                .texture
        }
    };
    Frame::new().stroke((1.0, Tokens::border())).show(ui, |ui| {
        ui.image((texture.id(), vec2(size, size)));
    });
}

fn render_sample(
    (mut style, appearance): (LayerStyle, Appearance),
    background: [Color32; 2],
) -> ColorImage {
    let tiles = RgbaImage::from_fn(SAMPLE_SIZE, SAMPLE_SIZE, |x, y| {
        let [light, dark] = background;
        Rgba(if (x / 11 + y / 11) % 2 == 0 {
            light.to_array()
        } else {
            dark.to_array()
        })
    });
    let swatch = RgbaImage::from_fn(SAMPLE_SIZE, SAMPLE_SIZE, |x, y| {
        let center = (SAMPLE_SIZE as f32 - 1.0) / 2.0;
        let dx = ((x as f32 - center).abs() - 21.0).max(0.0);
        let dy = ((y as f32 - center).abs() - 21.0).max(0.0);
        let coverage = (10.5 - dx.hypot(dy)).clamp(0.0, 1.0);
        Rgba([144, 153, 166, (255.0 * coverage).round() as u8])
    });
    let mut image = PixelImage::new(tiles);
    image.insert_layer(String::new(), swatch);
    if let Some(layer) = image.layers.get_mut(image.active) {
        style.fill_opacity = appearance.fill as f32;
        layer.opacity = appearance.opacity as f32;
        layer.merge = appearance.blend;
        layer.style = Some(style);
    }
    let pixels = image
        .composite_bitmap_region([0, 0, SAMPLE_SIZE, SAMPLE_SIZE], None)
        .unwrap_or_else(|| RgbaImage::new(SAMPLE_SIZE, SAMPLE_SIZE));
    ColorImage::from_rgba_unmultiplied([SAMPLE_SIZE as usize; 2], pixels.as_raw())
}

#[cfg(test)]
mod tests {
    use super::super::style_listing;
    use super::*;
    use crate::bitmap_layer_appearance;
    use egui::{Pos2, RawInput, Rect};

    #[test]
    fn bitmap_layer_footer_toggles_only_the_intended_effect_and_layer() {
        let mut app = App::headless();
        let mut state = crate::new_document::NewDocState::from_settings(
            &app.settings.new_document,
            app.peek_untitled_name(),
        );
        state.editor = EditorKind::Bitmap;
        state.bitmap_white_background = false;
        crate::new_document::create(&mut app, &state);
        let ctx = crate::theme::ui_context();
        let image = RgbaImage::from_pixel(12, 12, Rgba([20, 110, 190, 255]));
        assert!(app.insert_bitmap_picture(image.clone(), None));
        let picture = app.selection[0];
        let mut edit = StyleEdit::new(&app).expect("selected picture");
        edit.style.stroke.on = true;
        edit.style.color_overlay.on = true;
        edit.apply(&mut app);
        assert!(app.insert_bitmap_picture(image, None));
        let selected = app.selection[0];
        let original = picture_pixels(&app, picture);

        apply_visibility(&mut app, &ctx, picture, Some(Effect::ColorOverlay), false);
        assert_eq!(app.selection, [selected]);
        assert!(style_listing::layer_effects(
            &app,
            app.doc().find_shape(selected).expect("other picture")
        )
        .is_none());
        assert_eq!(
            layer_effect_items(&app, picture),
            vec![(Effect::Stroke, true), (Effect::ColorOverlay, false)]
        );
        assert_ne!(picture_pixels(&app, picture), original);
        app.select(vec![picture]);
        let revision = app.engine.revision();
        open_picture_style(&app, &ctx, picture, Some(Effect::ColorOverlay));
        let dialog = finish_opening(&mut app, &ctx);
        assert!(dialog.page == Page::Effect(Effect::ColorOverlay));
        assert!(!dialog.edit.style.color_overlay.on);
        let mut apply = Apply::default();
        assert!(apply.advance(&ctx, &mut app, &dialog.edit, &Preview::default()));
        assert_eq!(app.engine.revision(), revision);
        ctx.data_mut(|data| data.remove::<StyleWindow>(Id::new(DIALOG)));

        app.undo();
        assert_eq!(picture_pixels(&app, picture), original);
        assert_eq!(
            layer_effect_items(&app, picture),
            vec![(Effect::Stroke, true), (Effect::ColorOverlay, true)]
        );
        app.redo();
        assert_eq!(
            layer_effect_items(&app, picture),
            vec![(Effect::Stroke, true), (Effect::ColorOverlay, false)]
        );
        let before_hiding = picture_pixels(&app, picture);
        apply_visibility(&mut app, &ctx, picture, None, false);
        assert_eq!(
            layer_effect_items(&app, picture),
            vec![(Effect::Stroke, true), (Effect::ColorOverlay, false)]
        );
        let hidden = picture_pixels(&app, picture);
        assert_ne!(hidden, before_hiding);
        apply_visibility(&mut app, &ctx, picture, Some(Effect::ColorOverlay), true);
        assert_eq!(picture_pixels(&app, picture), hidden);
        apply_visibility(&mut app, &ctx, picture, Some(Effect::ColorOverlay), false);
        apply_visibility(&mut app, &ctx, picture, None, true);
        assert_eq!(
            layer_effect_items(&app, picture),
            vec![(Effect::Stroke, true), (Effect::ColorOverlay, false)]
        );
        apply_visibility(&mut app, &ctx, picture, Some(Effect::ColorOverlay), true);
        assert_eq!(picture_pixels(&app, picture), original);
    }

    fn finish_opening(app: &mut App, ctx: &Context) -> Box<Dialog> {
        let start = std::time::Instant::now();
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0))),
            ..Default::default()
        };
        loop {
            assert!(start.elapsed() < std::time::Duration::from_secs(5));
            let mut output = ctx.run_ui(input.clone(), |_| show_style(app, ctx));
            output.textures_delta.clear();
            match ctx.data(|data| data.get_temp::<StyleWindow>(Id::new(DIALOG))) {
                Some(StyleWindow::Opening(_, _)) => {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                Some(StyleWindow::Editing(dialog)) => return dialog,
                _ => panic!("expected settings dialog"),
            }
        }
    }

    fn layer_effect_items(app: &App, id: ShapeId) -> Vec<(Effect, bool)> {
        style_listing::layer_effects(app, app.doc().find_shape(id).expect("styled picture"))
            .expect("picture's effects")
            .items
    }

    fn picture_pixels(app: &App, id: ShapeId) -> RgbaImage {
        let shape = app.doc().find_shape(id).expect("picture");
        let tracedraw_core::ShapeKind::Bitmap { png, .. } = &shape.kind else {
            panic!("expected bitmap picture");
        };
        crate::bitmap_fx::decode(png).expect("picture pixels")
    }

    fn apply_visibility(
        app: &mut App,
        ctx: &Context,
        id: ShapeId,
        effect: Option<Effect>,
        shown: bool,
    ) {
        set_effect_visible(app, ctx, id, effect, shown);
        assert!(style_holds_focus(app, ctx));
        let start = std::time::Instant::now();
        while style_holds_focus(app, ctx) {
            assert!(start.elapsed() < std::time::Duration::from_secs(5));
            show_style(app, ctx);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    #[test]
    fn bitmap_layer_footer_discards_draft_and_preview_when_switching_documents() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        let vector = app.active_doc;
        let mut state = crate::new_document::NewDocState::from_settings(
            &app.settings.new_document,
            app.peek_untitled_name(),
        );
        state.editor = EditorKind::Bitmap;
        state.bitmap_white_background = false;
        crate::new_document::create(&mut app, &state);
        let other_bitmap = app.active_doc;
        crate::new_document::create(&mut app, &state);
        let bitmap = app.active_doc;
        assert!(
            app.insert_bitmap_picture(RgbaImage::from_pixel(4, 4, Rgba([220, 0, 0, 255])), None)
        );
        let picture = app.selection[0];
        let revision = app.engine.revision();
        let id = Id::new(DIALOG);

        for destination in [vector, other_bitmap] {
            app.switch_document(bitmap);
            app.select(vec![picture]);
            let mut switch = true;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0))),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                if std::mem::take(&mut switch) {
                    open_style(&app, &ctx);
                    assert!(matches!(
                        ctx.data(|data| data.get_temp::<StyleWindow>(id)),
                        Some(StyleWindow::Opening(_, _))
                    ));
                    let mut draft =
                        Dialog::new(StyleEdit::new(&app).expect("open layer style"), Page::Blend);
                    draft.edit.appearance.opacity = 0.5;
                    style_edit::stage_preview(&ctx, &app, Some(&draft.edit), true, true);
                    let preview = bitmap_layer_appearance::preview_document(&ctx, &app, None)
                        .expect("staged opacity preview");
                    assert_eq!(
                        preview
                            .document
                            .find_shape(picture)
                            .expect("previewed picture")
                            .opacity,
                        0.5
                    );
                    ctx.data_mut(|data| {
                        data.insert_temp(id, StyleWindow::Editing(Box::new(draft)))
                    });
                    app.switch_document(destination);
                }

                crate::ui::root(&mut app, ui);
                assert!(ctx.data(|data| data.get_temp::<StyleWindow>(id)).is_none());
                assert!(bitmap_layer_appearance::preview_document(&ctx, &app, None).is_none());
            });
            output.textures_delta.clear();
        }

        app.switch_document(bitmap);
        assert!(!style_holds_focus(&app, &ctx));
        assert_eq!(app.engine.revision(), revision);
        assert_eq!(
            app.doc()
                .find_shape(picture)
                .expect("original picture")
                .opacity,
            1.0
        );
    }
}
