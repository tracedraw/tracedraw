//! The commands of the image editing mode (Bitmaps > Edit Inside): each
//! with its name, shortcut and whether it can run now, run the same way
//! from its menu, the standard bar and the keys. See
//! docs/behavior/edit-inside-picture.md.

use crate::app::{App, EditorKind};
use crate::pixel_edit::{self, Tones};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PixelCmd {
    Finish,
    Cancel,
    Undo,
    Redo,
    Copy,
    Cut,
    Paste,
    CopyToLayer,
    CutToLayer,
    PasteAsLayer,
    Delete,
    Fill,
    ContentFill,
    SelectAll,
    SelectNone,
    InvertSelection,
    Feather,
    Grow,
    Border,
    Smooth,
    Shadows,
    Midtones,
    Highlights,
    QuickMask,
    SaveSelection,
    Crop,
    FlipH,
    FlipV,
    RedEye,
    LayerNew,
    LayerDuplicate,
    LayerDelete,
    LayerUp,
    LayerDown,
    MergeDown,
    Flatten,
    ZoomIn,
    ZoomOut,
    ZoomFit,
    Zoom100,
    TurnRight,
    TurnLeft,
    Turn180,
    AutoCrop,
    Grayscale,
    BlackWhite,
    CanvasSize,
    SmartResize,
    Histogram,
    Hints,
    Expand,
    Contract,
    StrokeSelection,
}

impl PixelCmd {
    /// Every command (the image bar's customize menu lists them).
    pub const ALL: [PixelCmd; 53] = [
        PixelCmd::Finish,
        PixelCmd::Cancel,
        PixelCmd::Undo,
        PixelCmd::Redo,
        PixelCmd::Copy,
        PixelCmd::Cut,
        PixelCmd::Paste,
        PixelCmd::CopyToLayer,
        PixelCmd::CutToLayer,
        PixelCmd::PasteAsLayer,
        PixelCmd::Delete,
        PixelCmd::Fill,
        PixelCmd::ContentFill,
        PixelCmd::SelectAll,
        PixelCmd::SelectNone,
        PixelCmd::InvertSelection,
        PixelCmd::Feather,
        PixelCmd::Grow,
        PixelCmd::Border,
        PixelCmd::Smooth,
        PixelCmd::Shadows,
        PixelCmd::Midtones,
        PixelCmd::Highlights,
        PixelCmd::QuickMask,
        PixelCmd::SaveSelection,
        PixelCmd::Crop,
        PixelCmd::FlipH,
        PixelCmd::FlipV,
        PixelCmd::RedEye,
        PixelCmd::LayerNew,
        PixelCmd::LayerDuplicate,
        PixelCmd::LayerDelete,
        PixelCmd::LayerUp,
        PixelCmd::LayerDown,
        PixelCmd::MergeDown,
        PixelCmd::Flatten,
        PixelCmd::ZoomIn,
        PixelCmd::ZoomOut,
        PixelCmd::ZoomFit,
        PixelCmd::Zoom100,
        PixelCmd::TurnRight,
        PixelCmd::TurnLeft,
        PixelCmd::Turn180,
        PixelCmd::AutoCrop,
        PixelCmd::Grayscale,
        PixelCmd::BlackWhite,
        PixelCmd::CanvasSize,
        PixelCmd::SmartResize,
        PixelCmd::Histogram,
        PixelCmd::Hints,
        PixelCmd::Expand,
        PixelCmd::Contract,
        PixelCmd::StrokeSelection,
    ];

    /// Its button's id on the image bar ("pixel:" and its name).
    pub fn id(self) -> String {
        format!("pixel:{self:?}")
    }

    /// The command of a button id.
    pub fn from_id(id: &str) -> Option<PixelCmd> {
        let name = id.strip_prefix("pixel:")?;
        PixelCmd::ALL.into_iter().find(|c| format!("{c:?}") == name)
    }

    /// The picture of its button, when it has one.
    pub fn action(self) -> Option<crate::ui::icons::Action> {
        use crate::ui::icons::Action as A;
        Some(match self {
            PixelCmd::Undo => A::Undo,
            PixelCmd::Redo => A::Redo,
            PixelCmd::CopyToLayer => A::Copy,
            PixelCmd::CutToLayer => A::Cut,
            PixelCmd::PasteAsLayer => A::Paste,
            PixelCmd::Delete => A::Delete,
            _ => return None,
        })
    }

    /// The i18n key of its name.
    pub fn key(self) -> &'static str {
        match self {
            PixelCmd::Finish => "pixel.finish",
            PixelCmd::Cancel => "pixel.cancel",
            PixelCmd::Undo => "pixel.undo",
            PixelCmd::Redo => "pixel.redo",
            PixelCmd::Copy => "menu.edit.copy",
            PixelCmd::Cut => "menu.edit.cut",
            PixelCmd::Paste => "menu.edit.paste",
            PixelCmd::CopyToLayer => "pixel.layer.copy_to",
            PixelCmd::CutToLayer => "pixel.layer.cut_to",
            PixelCmd::PasteAsLayer => "pixel.layer.paste",
            PixelCmd::Delete => "pixel.sel.delete",
            PixelCmd::Fill => "pixel.sel.fill",
            PixelCmd::ContentFill => "pixel.content_fill",
            PixelCmd::SelectAll => "pixel.sel.all",
            PixelCmd::SelectNone => "pixel.sel.none",
            PixelCmd::InvertSelection => "pixel.sel.invert",
            PixelCmd::Feather => "pixel.sel.feather",
            PixelCmd::Grow => "pixel.sel.grow",
            PixelCmd::Border => "pixel.sel.border",
            PixelCmd::Smooth => "pixel.sel.smooth",
            PixelCmd::Shadows => "pixel.sel.shadows",
            PixelCmd::Midtones => "pixel.sel.midtones",
            PixelCmd::Highlights => "pixel.sel.highlights",
            PixelCmd::QuickMask => "pixel.sel.quick_mask",
            PixelCmd::SaveSelection => "pixel.sel.save",
            PixelCmd::Crop => "pixel.sel.crop",
            PixelCmd::FlipH => "pixel.flip_h",
            PixelCmd::FlipV => "pixel.flip_v",
            PixelCmd::RedEye => "pixel.red_eye",
            PixelCmd::LayerNew => "pixel.layer.new",
            PixelCmd::LayerDuplicate => "pixel.layer.duplicate",
            PixelCmd::LayerDelete => "pixel.layer.delete",
            PixelCmd::LayerUp => "pixel.layer.up",
            PixelCmd::LayerDown => "pixel.layer.down",
            PixelCmd::MergeDown => "pixel.layer.merge_down",
            PixelCmd::Flatten => "pixel.layer.flatten",
            PixelCmd::ZoomIn => "menu.view.zoom_in",
            PixelCmd::ZoomOut => "menu.view.zoom_out",
            PixelCmd::ZoomFit => "pixel.zoom_fit",
            PixelCmd::Zoom100 => "pixel.zoom_100",
            PixelCmd::TurnRight => "pixel.turn_right",
            PixelCmd::TurnLeft => "pixel.turn_left",
            PixelCmd::Turn180 => "pixel.turn_180",
            PixelCmd::AutoCrop => "pixel.auto_crop",
            PixelCmd::Grayscale => "pixel.grayscale",
            PixelCmd::BlackWhite => "pixel.black_white",
            PixelCmd::CanvasSize => "pixel.canvas_size",
            PixelCmd::SmartResize => "pixel.smart_resize_cmd",
            PixelCmd::Histogram => "pixel.section.histogram",
            PixelCmd::Hints => "pixel.section.hints",
            PixelCmd::Expand => "pixel.sel.expand",
            PixelCmd::Contract => "pixel.sel.contract",
            PixelCmd::StrokeSelection => "pixel.sel.stroke",
        }
    }

    /// The picture of its menu row (see `pixel_menu_icons.rs`), when it
    /// has one.
    pub fn picture(self) -> Option<&'static str> {
        Some(match self {
            PixelCmd::TurnRight => "turn_right",
            PixelCmd::TurnLeft => "turn_left",
            PixelCmd::Turn180 => "turn_180",
            PixelCmd::AutoCrop => "auto_crop",
            PixelCmd::Grayscale => "grayscale",
            PixelCmd::BlackWhite => "black_white",
            PixelCmd::CanvasSize => "canvas_size",
            PixelCmd::SmartResize => "smart_resize",
            PixelCmd::Histogram => "histogram",
            PixelCmd::FlipH => "flip_h",
            PixelCmd::FlipV => "flip_v",
            _ => return None,
        })
    }

    /// Its keys, as the menus show them.
    pub fn shortcut(self) -> &'static str {
        match self {
            PixelCmd::Finish => "Enter",
            PixelCmd::Undo => "Ctrl+Z",
            PixelCmd::Redo => "Ctrl+Y",
            PixelCmd::Copy => "Ctrl+C",
            PixelCmd::Cut => "Ctrl+X",
            PixelCmd::Paste => "Ctrl+V",
            PixelCmd::Delete => "Del",
            PixelCmd::SelectAll => "Ctrl+A",
            PixelCmd::SelectNone => "Ctrl+D",
            PixelCmd::InvertSelection => "Ctrl+Shift+I",
            PixelCmd::QuickMask => "Shift+Q",
            PixelCmd::ZoomIn => "Ctrl++",
            PixelCmd::ZoomOut => "Ctrl+-",
            PixelCmd::ZoomFit => "Ctrl+0",
            PixelCmd::Zoom100 => "Ctrl+1",
            PixelCmd::TurnRight => "Ctrl+R",
            PixelCmd::TurnLeft => "Ctrl+Shift+R",
            _ => "",
        }
    }

    /// Whether it can run now.
    pub fn enabled(self, app: &App) -> bool {
        if app.editor == EditorKind::Bitmap {
            if app.bitmap_free_transform_active() {
                return match self {
                    Self::Undo | Self::Redo => app.can_step_bitmap_transform(self == Self::Redo),
                    Self::ZoomIn | Self::ZoomOut | Self::ZoomFit | Self::Zoom100 => true,
                    _ => false,
                };
            }
            if self.is_page_layer_command() {
                return super::bitmap_layers::command_enabled(app, self);
            }
        }
        if app.bitmap_object_mode() {
            return self.enabled_for_bitmap_objects(app);
        }
        let Some(pe) = app.pixel_edit.as_ref() else {
            return false;
        };
        if self.blocked_by_lock(|lock| pe.bitmap_locked(lock)) {
            return false;
        }
        let has = pe.pi.sel.is_some();
        let n = pe.pi.layers.len().max(1);
        let i = pe.pi.active;
        match self {
            PixelCmd::Undo => {
                pe.history.can_undo()
                    || (app.editor == EditorKind::Bitmap
                        && (pe.has_pending_bitmap_move()
                            || pe.lights.can_undo()
                            || app.undo_label().is_some()))
            }
            PixelCmd::Redo => {
                pe.history.can_redo()
                    || (app.editor == EditorKind::Bitmap && !pe.changed && app.redo_label().is_some())
            }
            PixelCmd::SelectNone
            | PixelCmd::Feather
            | PixelCmd::Grow
            | PixelCmd::Border
            | PixelCmd::Smooth
            | PixelCmd::SaveSelection
            | PixelCmd::Crop
            | PixelCmd::Expand
            | PixelCmd::Contract
            | PixelCmd::StrokeSelection
            | PixelCmd::ContentFill => has,
            PixelCmd::LayerDelete => n > 1,
            PixelCmd::LayerUp => i + 1 < n,
            PixelCmd::LayerDown | PixelCmd::MergeDown => i > 0,
            PixelCmd::Flatten => pe.pi.is_layered(),
            _ => true,
        }
    }

    fn is_page_layer_command(self) -> bool {
        matches!(
            self,
            PixelCmd::LayerNew
                | PixelCmd::LayerDuplicate
                | PixelCmd::LayerDelete
                | PixelCmd::LayerUp
                | PixelCmd::LayerDown
        )
    }

    /// Selection-only tools remain usable on a protected layer.
    fn blocked_by_lock(self, is_locked: impl Fn(crate::bitmap_layer_locks::Lock) -> bool) -> bool {
        use crate::bitmap_layer_locks::Lock;
        match self {
            Self::FlipH | Self::FlipV | Self::TurnRight | Self::TurnLeft | Self::Turn180
            | Self::Crop | Self::AutoCrop | Self::CanvasSize | Self::SmartResize => {
                is_locked(Lock::Pixels) || is_locked(Lock::Position) || is_locked(Lock::Transparency)
            }
            Self::Cut
            | Self::CopyToLayer
            | Self::CutToLayer
            | Self::Delete
            | Self::Paste
            | Self::MergeDown
            | Self::Flatten => is_locked(Lock::Pixels) || is_locked(Lock::Transparency),
            Self::Fill | Self::StrokeSelection | Self::RedEye | Self::ContentFill | Self::Grayscale
            | Self::BlackWhite => is_locked(Lock::Pixels),
            _ => false,
        }
    }

    fn enabled_for_bitmap_objects(self, app: &App) -> bool {
        if !matches!(self, Self::Cut | Self::Delete | Self::Paste)
            && self.blocked_by_lock(|lock| app.bitmap_selection_is_locked(lock))
        {
            return false;
        }
        let has_picture = || matches!(app.selection.as_slice(), [id] if app.can_edit_bitmap(*id));
        match self {
            PixelCmd::Undo => app.bitmap_object_drag_active() || app.undo_label().is_some(),
            PixelCmd::Redo => app.redo_label().is_some(),
            PixelCmd::Copy | PixelCmd::SelectNone => !app.selection.is_empty(),
            PixelCmd::Cut | PixelCmd::Delete => {
                !app.selection.is_empty()
                    && !app.bitmap_selection_has_background()
                    && app.can_delete()
            }
            PixelCmd::Paste
            | PixelCmd::PasteAsLayer
            | PixelCmd::SelectAll
            | PixelCmd::ZoomIn
            | PixelCmd::ZoomOut
            | PixelCmd::ZoomFit
            | PixelCmd::Zoom100
            | PixelCmd::Hints => true,
            PixelCmd::CopyToLayer
            | PixelCmd::CutToLayer
            | PixelCmd::Fill
            | PixelCmd::Shadows
            | PixelCmd::Midtones
            | PixelCmd::Highlights
            | PixelCmd::QuickMask
            | PixelCmd::FlipH
            | PixelCmd::FlipV
            | PixelCmd::RedEye
            | PixelCmd::TurnRight
            | PixelCmd::TurnLeft
            | PixelCmd::Turn180
            | PixelCmd::AutoCrop
            | PixelCmd::Grayscale
            | PixelCmd::BlackWhite
            | PixelCmd::CanvasSize
            | PixelCmd::SmartResize
            | PixelCmd::Histogram => has_picture(),
            // Pixel selections and their layers belong to an open picture.
            PixelCmd::Finish
            | PixelCmd::Cancel
            | PixelCmd::ContentFill
            | PixelCmd::InvertSelection
            | PixelCmd::Feather
            | PixelCmd::Grow
            | PixelCmd::Border
            | PixelCmd::Smooth
            | PixelCmd::SaveSelection
            | PixelCmd::Crop
            | PixelCmd::LayerNew
            | PixelCmd::LayerDuplicate
            | PixelCmd::LayerDelete
            | PixelCmd::LayerUp
            | PixelCmd::LayerDown
            | PixelCmd::MergeDown
            | PixelCmd::Flatten
            | PixelCmd::Expand
            | PixelCmd::Contract
            | PixelCmd::StrokeSelection => false,
        }
    }

    /// Run from a menu, it first asks for its pixels (and the fill and
    /// the stroke for their colour) in a small box (#4393).
    pub fn asks(self) -> bool {
        matches!(
            self,
            PixelCmd::Feather
                | PixelCmd::Grow
                | PixelCmd::Border
                | PixelCmd::Smooth
                | PixelCmd::Expand
                | PixelCmd::Contract
                | PixelCmd::StrokeSelection
                | PixelCmd::Fill
        )
    }

    /// The pixels it runs with when it is not asked: what it was last
    /// given.
    pub fn last_px(self, pe: &crate::pixel_edit_app::PixelEdit) -> f32 {
        match self {
            PixelCmd::Feather => pe.feather_px as f32,
            PixelCmd::Grow => pe.grow_px as f32,
            _ => pe.ask_px.get(&self).copied().unwrap_or(match self {
                PixelCmd::StrokeSelection => 3.0,
                PixelCmd::Expand | PixelCmd::Contract => 5.0,
                _ => pe.feather_px as f32,
            }),
        }
    }

    /// Open its box (`asks`), else run it.
    pub fn ask_or_run(self, app: &mut App, pos: Option<egui::Pos2>) {
        if !self.asks() {
            self.run(app);
            return;
        }
        if !self.enabled(app) || (app.bitmap_object_mode() && !app.ensure_bitmap_pixel_target()) {
            return;
        }
        if let Some(pe) = app.pixel_edit.as_mut() {
            self.open_box(pe, pos);
        }
    }

    /// Open its box (`asks`) with what it was last given.
    pub fn open_box(self, pe: &mut crate::pixel_edit_app::PixelEdit, pos: Option<egui::Pos2>) {
        let px = self.last_px(pe);
        pe.px_ask = Some(crate::pixel_edit_app::PxAsk {
            cmd: self,
            px,
            color: pe.opts.color,
            opacity: pe.opts.opacity,
            at: pe.stroke_at,
            pos,
        });
    }

    /// Whether it is on (the quick mask).
    pub fn checked(self, app: &App) -> Option<bool> {
        if self == PixelCmd::QuickMask && app.bitmap_object_mode() {
            return self.enabled(app).then_some(false);
        }
        let pe = app.pixel_edit.as_ref()?;
        match self {
            PixelCmd::QuickMask => {
                Some(pe.target == crate::pixel_edit_app::MaskTarget::QuickMask)
            }
            _ => None,
        }
    }

    /// Run it, when it can run.
    pub fn run(self, app: &mut App) {
        if !self.enabled(app) {
            return;
        }
        if app.editor == EditorKind::Bitmap {
            if self.is_page_layer_command() {
                return super::bitmap_layers::run_command(app, self);
            }
            match self {
                PixelCmd::ZoomIn | PixelCmd::ZoomOut => {
                    return app.zoom_step(self == PixelCmd::ZoomIn);
                }
                PixelCmd::ZoomFit => return app.zoom_to_page(),
                PixelCmd::Zoom100 => return app.set_zoom_percent(100.0),
                PixelCmd::PasteAsLayer => return app.pixel_paste(),
                PixelCmd::Undo | PixelCmd::Redo => {
                    let redo = self == PixelCmd::Redo;
                    if app.bitmap_free_transform_active() {
                        return app.step_bitmap_transform(redo);
                    }
                    if !app.bitmap_object_mode() {
                        if let Some(pe) = app.pixel_edit.as_mut() {
                            let canceled = pe.cancel_bitmap_move_drag();
                            if canceled && !redo {
                                return;
                            }
                            if redo && pe.history.can_redo() {
                                return pe.redo();
                            }
                            if !redo && (pe.history.can_undo() || pe.lights.can_undo()) {
                                return pe.undo();
                            }
                        }
                    }
                    return app.bitmap_document_history(redo);
                }
                _ => {}
            }
        }
        if app.bitmap_object_mode() {
            match self {
                PixelCmd::Delete if super::bitmap_layer_folders::selected_folder(app).is_some() => {
                    return super::bitmap_layers::run_command(app, PixelCmd::LayerDelete);
                }
                PixelCmd::Delete => return app.delete_selection(),
                PixelCmd::SelectAll => {
                    return app.select_all_of(|shape| !crate::bitmap_layer_locks::is_background(shape));
                }
                PixelCmd::SelectNone => return app.select(Vec::new()),
                PixelCmd::Copy | PixelCmd::Cut | PixelCmd::Paste | PixelCmd::Hints => {}
                _ => {
                    if !app.ensure_bitmap_pixel_target() {
                        return;
                    }
                }
            }
        }
        match self {
            PixelCmd::Finish => {
                match app.pixel_edit.as_mut() {
                    Some(pe) if pe.warp.is_some() => pe.apply_warp(),
                    _ => app.finish_pixel_edit(),
                }
                return;
            }
            PixelCmd::Cancel => {
                app.cancel_pixel_edit();
                return;
            }
            PixelCmd::Copy | PixelCmd::Cut => {
                app.pixel_copy(self == PixelCmd::Cut);
                return;
            }
            PixelCmd::Paste | PixelCmd::PasteAsLayer => {
                app.pixel_paste();
                return;
            }
            PixelCmd::CanvasSize | PixelCmd::SmartResize => {
                app.open_docker(crate::app::DockerTab::PixelImage);
                return;
            }
            PixelCmd::Histogram => {
                app.open_docker(crate::app::DockerTab::PixelHistogram);
                return;
            }
            PixelCmd::Hints => {
                app.open_docker(crate::app::DockerTab::PixelHints);
                return;
            }
            _ => {}
        }
        let Some(pe) = app.pixel_edit.as_mut() else {
            return;
        };
        let (w, h) = pe.pi.img.dimensions();
        let whole = |pi: &pixel_edit::PixelImage| Some([0, 0, pi.img.width(), pi.img.height()]);
        let name = crate::ui::pixel_bar::new_layer_name(pe);
        let sel_by = |pe: &mut crate::pixel_edit_app::PixelEdit,
                      f: &dyn Fn(&image::GrayImage) -> image::GrayImage| {
            if let Some(m) = pe.pi.sel.as_ref().map(f) {
                pe.set_selection(Some(m));
            }
        };
        match self {
            PixelCmd::Finish | PixelCmd::Cancel => {}
            PixelCmd::Undo => pe.undo(),
            PixelCmd::Redo => pe.redo(),
            PixelCmd::CopyToLayer | PixelCmd::CutToLayer => {
                let cut = self == PixelCmd::CutToLayer;
                pe.apply_all(true, |pi| {
                    pi.selection_to_layer(name.clone(), cut)
                        .then(|| [0, 0, pi.img.width(), pi.img.height()])
                });
            }
            PixelCmd::Copy | PixelCmd::Cut | PixelCmd::Paste | PixelCmd::PasteAsLayer => {}
            PixelCmd::Delete => {
                pe.apply(false, pixel_edit::clear_selection);
            }
            PixelCmd::Fill => {
                let (c, o) = (pe.opts.color, pe.opts.opacity);
                pe.apply(false, |pi| pixel_edit::fill_selection(pi, c, o));
            }
            PixelCmd::ContentFill => {
                pe.apply(false, pixel_edit::content_fill);
            }
            PixelCmd::SelectAll => {
                pe.set_selection(Some(image::GrayImage::from_pixel(w, h, image::Luma([255]))));
            }
            PixelCmd::SelectNone => pe.set_selection(None),
            PixelCmd::InvertSelection => {
                let inv = pixel_edit::invert(pe.pi.sel.as_ref(), w, h);
                pe.set_selection(Some(inv));
            }
            PixelCmd::Feather => {
                let r = pe.feather_px;
                sel_by(pe, &|m| pixel_edit::feather(m, r));
            }
            PixelCmd::Grow => {
                let r = pe.grow_px;
                sel_by(pe, &|m| pixel_edit::grow(m, r));
            }
            PixelCmd::Border => {
                let r = self.last_px(pe).round().max(1.0) as u32;
                sel_by(pe, &|m| pixel_edit::border(m, r));
            }
            PixelCmd::Smooth => {
                let r = self.last_px(pe).round().max(1.0) as u32;
                sel_by(pe, &|m| pixel_edit::smooth_selection(m, r));
            }
            PixelCmd::Expand | PixelCmd::Contract => {
                let r = self.last_px(pe).max(0.0);
                let by = if self == PixelCmd::Expand { r } else { -r };
                sel_by(pe, &|m| pixel_edit::expand(m, by));
            }
            PixelCmd::StrokeSelection => {
                let (c, o, at) = (pe.opts.color, pe.opts.opacity, pe.stroke_at);
                let width = self.last_px(pe);
                pe.apply(false, |pi| pixel_edit::stroke_selection(pi, c, width, at, o));
            }
            PixelCmd::Shadows | PixelCmd::Midtones | PixelCmd::Highlights => {
                let t = match self {
                    PixelCmd::Shadows => Tones::Shadows,
                    PixelCmd::Midtones => Tones::Midtones,
                    _ => Tones::Highlights,
                };
                let m = pixel_edit::tone_mask(&pe.pi.img, t);
                pe.set_selection(Some(m));
            }
            PixelCmd::QuickMask => {
                let on = pe.target != crate::pixel_edit_app::MaskTarget::QuickMask;
                pe.set_quick_mask(on);
            }
            PixelCmd::SaveSelection => {
                if let Some(m) = pe.pi.sel.clone() {
                    pe.saved_sels.push(m);
                }
            }
            PixelCmd::Crop => {
                pe.apply_picture(true, pixel_edit::crop_to_selection);
            }
            PixelCmd::FlipH | PixelCmd::FlipV => {
                let across = self == PixelCmd::FlipH;
                pe.apply_picture(true, |pi| {
                    pixel_edit::flip(pi, across);
                    whole(pi)
                });
            }
            PixelCmd::RedEye => {
                pe.apply(false, pixel_edit::red_eye_selection);
            }
            PixelCmd::LayerNew => {
                pe.apply_all(true, |pi| {
                    pi.add_layer(name.clone());
                    whole(pi)
                });
            }
            PixelCmd::LayerDuplicate => {
                pe.apply_all(true, |pi| {
                    pi.duplicate_layer(name.clone());
                    whole(pi)
                });
            }
            PixelCmd::LayerDelete => {
                pe.apply_all(true, |pi| pi.delete_layer().then(|| whole(pi)).flatten());
            }
            PixelCmd::LayerUp | PixelCmd::LayerDown => {
                let up = self == PixelCmd::LayerUp;
                pe.apply_all(true, |pi| pi.move_layer(up).then(|| whole(pi)).flatten());
            }
            PixelCmd::MergeDown => {
                pe.apply_all(true, |pi| pi.merge_down().then(|| whole(pi)).flatten());
            }
            PixelCmd::Flatten => {
                pe.apply_all(true, |pi| pi.flatten().then(|| whole(pi)).flatten());
            }
            PixelCmd::ZoomIn | PixelCmd::ZoomOut => {
                let area = pe.ws_area;
                if area.is_positive() {
                    let z = pe.ws.step(if self == PixelCmd::ZoomIn { 1 } else { -1 });
                    pe.ws.zoom_to(area, area.center(), z);
                }
            }
            PixelCmd::ZoomFit => {
                let area = pe.ws_area;
                pe.ws.fit(area, w, h, true);
            }
            PixelCmd::Zoom100 => {
                let area = pe.ws_area;
                if area.is_positive() {
                    pe.ws.zoom_to(area, area.center(), 1.0);
                }
            }
            PixelCmd::TurnRight | PixelCmd::TurnLeft | PixelCmd::Turn180 => {
                let q = match self {
                    PixelCmd::TurnRight => 1,
                    PixelCmd::Turn180 => 2,
                    _ => 3,
                };
                pe.apply_picture(true, |pi| crate::pixel_ops::turn(pi, q));
                let area = pe.ws_area;
                let (w, h) = pe.pi.img.dimensions();
                pe.ws.fit(area, w, h, false);
            }
            PixelCmd::AutoCrop => {
                pe.apply_picture(true, crate::pixel_ops::auto_crop);
            }
            PixelCmd::Grayscale => {
                pe.apply_picture(false, crate::pixel_ops::grayscale);
            }
            PixelCmd::BlackWhite => {
                pe.apply_picture(false, |pi| crate::pixel_ops::black_and_white(pi, 128));
            }
            PixelCmd::CanvasSize
            | PixelCmd::SmartResize
            | PixelCmd::Histogram
            | PixelCmd::Hints => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_image_command_has_a_name_in_english() {
        for c in PixelCmd::ALL {
            assert_ne!(crate::i18n::tr(c.key()), c.key(), "{c:?}");
        }
    }

    #[test]
    fn bitmap_object_selection_and_history_leave_the_artboard_alone() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        PixelCmd::SelectAll.run(&mut app);
        assert!(app.selection.is_empty());
        assert!(!PixelCmd::Delete.enabled(&app));
        assert!(!PixelCmd::Copy.enabled(&app));
        assert!(PixelCmd::Paste.enabled(&app));

        let img = image::RgbaImage::from_pixel(4, 3, image::Rgba([190, 60, 20, 255]));
        assert!(app.insert_bitmap_picture(img.clone(), None));
        let first = app.selection[0];
        assert!(app.insert_bitmap_picture(img, None));
        let second = app.selection[0];
        PixelCmd::SelectAll.run(&mut app);
        assert_eq!(app.selection, [first, second]);
        assert!(PixelCmd::Copy.enabled(&app));
        assert!(PixelCmd::Cut.enabled(&app));
        PixelCmd::SelectNone.run(&mut app);
        assert!(app.selection.is_empty());

        PixelCmd::SelectAll.run(&mut app);
        PixelCmd::Delete.run(&mut app);
        assert!(app.doc().find_shape(first).is_none());
        assert!(app.doc().find_shape(second).is_none());
        assert!(app.doc().all_layers().all(|layer| layer.shapes.is_empty()));
        PixelCmd::Undo.run(&mut app);
        assert!(app.doc().find_shape(first).is_some());
        assert!(app.doc().find_shape(second).is_some());
        PixelCmd::Redo.run(&mut app);
        assert!(app.doc().find_shape(first).is_none());
        assert!(app.doc().find_shape(second).is_none());
        assert!(app.bitmap_object_mode());
    }

    #[test]
    fn bitmap_pixel_commands_open_the_selected_picture_when_available() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        assert!(!PixelCmd::Grayscale.enabled(&app));
        PixelCmd::Grayscale.run(&mut app);
        assert!(app.bitmap_object_mode());

        let color = image::Rgba([200, 60, 60, 255]);
        let img = image::RgbaImage::from_pixel(4, 3, color);
        assert!(app.insert_bitmap_picture(img, None));
        let picture = app.selection[0];
        assert!(PixelCmd::LayerDelete.enabled(&app));
        assert!(app.bitmap_object_mode());

        PixelCmd::Grayscale.run(&mut app);
        let edit = app.pixel_edit.as_ref().expect("bitmap picture");
        assert_eq!(edit.shape, picture);
        let gray = *edit.pi.img.get_pixel(0, 0);
        assert_ne!(gray, color);
        assert_eq!(gray[0], gray[1]);
        assert_eq!(gray[1], gray[2]);
        app.choose_bitmap_tool(crate::pixel_edit::PixelTool::Move);
        assert!(app.bitmap_object_mode());

        PixelCmd::LayerNew.run(&mut app);
        assert!(app.bitmap_object_mode());
        let layer = app.selection[0];
        assert_ne!(layer, picture);
        assert!(app.doc().find_shape(layer).is_some());
        let original = app.doc().find_shape(picture).expect("edited picture");
        let tracedraw_core::ShapeKind::Bitmap { png, .. } = &original.kind else {
            panic!("expected bitmap picture");
        };
        let pixels = crate::bitmap_fx::decode(png).expect("edited pixels");
        assert_eq!(*pixels.get_pixel(0, 0), gray);
    }

    #[test]
    fn bitmap_new_layer_in_move_mode_is_a_selected_transparent_picture() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        assert!(PixelCmd::LayerNew.enabled(&app));

        PixelCmd::LayerNew.run(&mut app);
        assert!(app.bitmap_object_mode());
        let id = app.selection[0];
        let picture = app.doc().find_shape(id).expect("new picture");
        let tracedraw_core::ShapeKind::Bitmap { rect, png, .. } = &picture.kind else {
            panic!("expected a bitmap layer");
        };
        assert_eq!(*rect, app.page_rect());
        let rgba = crate::bitmap_fx::decode(png).expect("new pixels");
        assert!(rgba.pixels().all(|p| p[3] == 0));
        assert!(PixelCmd::LayerDelete.enabled(&app));
        PixelCmd::LayerDelete.run(&mut app);
        assert!(app.doc().find_shape(id).is_none());
        assert!(app.bitmap_object_mode());
    }

    #[test]
    fn bitmap_document_history_refreshes_a_pixel_session_and_keeps_the_tool() {
        use crate::pixel_edit::PixelTool;
        let mut app = App::headless();
        app.open_bitmap_editor();
        let image = image::RgbaImage::from_pixel(4, 3, image::Rgba([200, 60, 60, 255]));
        assert!(app.insert_bitmap_picture(image.clone(), None));
        let bottom = app.selection[0];
        assert!(app.insert_bitmap_picture(image, None));
        let top = app.selection[0];
        app.choose_bitmap_tool(PixelTool::Brush);

        assert!(PixelCmd::LayerDown.enabled(&app));
        PixelCmd::LayerDown.run(&mut app);
        assert_eq!(app.doc().locate(top).expect("top picture").1, 0);
        assert_eq!(app.doc().locate(bottom).expect("bottom picture").1, 1);
        assert!(app.open_bitmap_pixel_target(top));
        assert!(PixelCmd::Undo.enabled(&app));
        PixelCmd::Undo.run(&mut app);
        assert_eq!(app.doc().locate(top).expect("original top slot").1, 1);
        let edit = app.pixel_edit.as_ref().expect("reopened picture");
        assert_eq!(edit.shape, top);
        assert_eq!(edit.tool, PixelTool::Brush);

        assert!(PixelCmd::Redo.enabled(&app));
        PixelCmd::Redo.run(&mut app);
        assert_eq!(app.doc().locate(top).expect("reordered picture").1, 0);
        let edit = app.pixel_edit.as_ref().expect("reopened picture after redo");
        assert_eq!(edit.shape, top);
        assert_eq!(edit.tool, PixelTool::Brush);
    }

    #[test]
    fn undo_of_a_new_layer_while_the_brush_uses_it_returns_to_the_workspace() {
        use crate::pixel_edit::PixelTool;
        let mut app = App::headless();
        app.open_bitmap_editor();
        app.choose_bitmap_tool(PixelTool::Brush);
        PixelCmd::LayerNew.run(&mut app);
        let edit = app.pixel_edit.as_ref().expect("new layer");
        let id = edit.shape;
        assert_eq!(edit.tool, PixelTool::Brush);
        assert!(app.doc().find_shape(id).is_some());
        assert!(PixelCmd::Undo.enabled(&app));
        PixelCmd::Undo.run(&mut app);
        assert!(app.doc().find_shape(id).is_none());
        assert!(app.bitmap_object_mode());
        assert_eq!(app.pixel_edit.as_ref().expect("workspace").tool, PixelTool::Brush);

        assert!(PixelCmd::Redo.enabled(&app));
        PixelCmd::Redo.run(&mut app);
        assert!(app.doc().find_shape(id).is_some());
        assert_eq!(app.pixel_edit.as_ref().expect("workspace").tool, PixelTool::Brush);
    }
}
