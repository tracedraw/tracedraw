//! Bitmaps > Edit Inside: a double click on a picture opens its pixels
//! for editing in place, as a clip frame's contents are edited. The
//! picture's pixels are worked on in memory (see `pixel_edit.rs`) and
//! drawn over the page where the picture lies; Finish puts them back in
//! the picture in one undo step, Cancel leaves it as it was. See
//! `docs/behavior/edit-inside-picture.md`.

#[path = "bitmap_writeback.rs"]
mod bitmap_writeback;
pub(crate) use bitmap_writeback::BitmapBackup;
use bitmap_writeback::SessionPixels;

#[path = "bitmap_move_preview.rs"]
mod bitmap_move_preview;
use bitmap_move_preview::BitmapMovePreview;

#[cfg(not(target_arch = "wasm32"))]
#[path = "bitmap_overlay_preview.rs"]
mod bitmap_overlay_preview;

use crate::app::App;
use crate::bitmap_layer_locks::{Lock, Locks};
use crate::bitmap_transform::TransformHistory;
use crate::i18n::tr;
use crate::pixel_channel_view::BitmapChannel;
use crate::pixel_edit::{
    self, BrushOpts, Dirty, History, MaskStroke, PixelImage, PixelTool, SelectMode, Stroke,
};

/// What the brush and the eraser paint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MaskTarget {
    /// The pixels of the layer in use.
    #[default]
    Pixels,
    /// The mask of the layer in use: the brush hides, the eraser shows.
    LayerMask,
    /// The selection, shown in red where it leaves out (quick mask): the
    /// brush selects, the eraser takes out.
    QuickMask,
}

use egui::{Modifiers, PointerButton, Response};
use std::cell::RefCell;
use std::sync::Arc;
use tracedraw_core::geometry::{Affine, Point, Rect};
use tracedraw_core::{BitmapEffect, Command, Document, ShapeId, ShapeKind};
use tracedraw_core::{LayerId, PageId};

/// The undo label of Finish.
const LABEL: &str = "Edit Picture";

/// What the screen holds of the picture being edited.
#[derive(Default)]
pub struct PixelTextures {
    pub tex: Option<egui::TextureHandle>,
    bitmap_move_preview: Option<BitmapMovePreview>,
    styled_pixels: Option<(BitmapPreviewRevision, Arc<image::RgbaImage>)>,
    /// The selection's outline: runs of pixel edges, round it clockwise
    /// (see `pixel_edit::selection_edges`).
    pub edges: Vec<[(f32, f32); 2]>,
    /// Pixels changed since the picture was last sent to the screen.
    pub dirty: Option<Dirty>,
    /// The whole picture is sent again (new size, undo, preview).
    pub full: bool,
    /// The selection outline is made again.
    pub sel_changed: bool,
    /// The red view of the mask being painted (quick mask, layer mask).
    pub overlay: Option<egui::TextureHandle>,
    /// The effect preview was shown last frame.
    pub showed_preview: bool,
    /// How long the last whole picture took to put together and send to
    /// the screen (seconds): a drag on a big picture waits for it too
    /// before it asks for another (#4631).
    pub upload_cost: f64,
    /// The Layers panel's miniatures.
    pub thumbs: crate::ui::pixel_layers::LayerThumbs,
}

/// A drag of the Move tool's box.
#[derive(Debug, Clone, Copy)]
pub struct MoveDrag {
    pub handle: crate::pixel_ops::BoxHandle,
    pub from: (f32, f32),
    pub start: crate::pixel_ops::Placement,
    pub b: Dirty,
}

/// What the Move tool's box was found for: the change, the layer in use,
/// whether there was a selection and the picture's size.
pub type PickKey = (u64, usize, bool, (u32, u32));

/// How near a handle of the Move tool's box a press must be, and how far
/// the turning handle stands over the box, in screen points.
pub const BOX_GRAB: f32 = 7.0;
pub const BOX_KNOB: f32 = 22.0;

#[derive(Clone, Copy)]
enum BitmapCanvas {
    Idle,
    Draft(LayerId),
    Picture { contents_open: bool },
}

struct PixelPicture {
    rect: Rect,
    img_to_page: Affine,
    image: image::RgbaImage,
    pixels: PixelImage,
}

/// The page on either side of the live bitmap texture. Kept for the
/// document revision, independently of strokes and of the viewport.
pub(crate) struct BitmapRenderStack {
    key: (u64, u64, PageId),
    pub below: std::sync::Arc<Document>,
    pub above: Option<std::sync::Arc<Document>>,
    pub below_raster: RefCell<crate::raster::Raster>,
    pub above_raster: RefCell<crate::raster::Raster>,
    pub preview_raster: RefCell<crate::raster::Raster>,
    pub(crate) resume_preview: std::cell::Cell<bool>,
    pub needs_full_composite: bool,
    preview_document: RefCell<Option<BitmapPreview>>,
    preview_revision: std::cell::Cell<u64>,
    #[cfg(not(target_arch = "wasm32"))]
    parked_preview: RefCell<ParkedBitmapPreview>,
    #[cfg(not(target_arch = "wasm32"))]
    overlay_preview: RefCell<bitmap_overlay_preview::OverlayPreview>,
    pub tint: egui::Color32,
}

type BitmapPreviewRevision = (u64, u64, bool);

#[derive(Clone)]
pub(crate) struct BitmapPageImage {
    pub document: Arc<Document>,
    pub revision: u64,
    pub pixels: Option<Arc<tracedraw_render::BitmapOverride>>,
}

struct BitmapPreview {
    edit_revision: BitmapPreviewRevision,
    image: BitmapPageImage,
    complete: bool,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
enum ParkedBitmapPreview {
    #[default]
    Idle,
    Running {
        revision: BitmapPreviewRevision,
        result: std::sync::mpsc::Receiver<Option<BitmapPageImage>>,
    },
    Finished(BitmapPreviewRevision),
}

impl BitmapRenderStack {
    pub(crate) fn for_picture(app: &App, shape: ShapeId) -> Option<Self> {
        Self::new(
            &app.engine.shared_document(),
            (app.engine.instance(), app.engine.revision(), app.page),
            BitmapCanvas::Picture { contents_open: false },
            shape,
        )
    }

    fn new(
        doc: &std::sync::Arc<Document>,
        key: (u64, u64, PageId),
        canvas: BitmapCanvas,
        shape: ShapeId,
    ) -> Option<Self> {
        let page = key.2;
        let (layer_id, end_below, start_above) = match canvas {
            BitmapCanvas::Picture { .. } => {
                let (layer, index) = doc.locate(shape).ok()?;
                (layer, index, index + 1)
            }
            BitmapCanvas::Draft(layer) => {
                // A draft will be appended to its own layer, below higher layers.
                let end = doc.layer(layer).ok()?.shapes.len();
                (layer, end, end)
            }
            BitmapCanvas::Idle => return None,
        };
        let layers = doc.layers_for_page(page).ok()?;
        let split = layers.iter().position(|l| l.id == layer_id)?;
        let (lower, rest) = layers.split_at(split);
        let (layer, upper) = rest.split_first()?;
        let active = layer.shapes.get(end_below);
        let above_in_layer = layer.shapes.get(start_above..)?;
        let mut visible_above = above_in_layer
            .iter()
            .filter(|s| layer.visible && s.visible)
            .chain(
                upper.iter().filter(|l| l.visible).flat_map(|l| l.shapes.iter().filter(|s| s.visible)),
            );
        let needs_full_composite = active.is_some_and(requires_full_bitmap_composite)
            || visible_above.clone().any(requires_full_bitmap_composite);
        let opacity = if layer.visible && active.is_none_or(|s| s.visible) {
            active.map_or(1.0, |shape| {
                let fill = crate::bitmap_layer_appearance::outer_fill(shape);
                (shape.opacity * fill).clamp(0.0, 1.0)
            })
        } else {
            0.0
        };
        let above = if visible_above.next().is_some() {
            let mut above = (**doc).clone();
            above.page_mut(page).ok()?.background = None;
            for l in lower {
                above.layer_mut(l.id).ok()?.shapes.clear();
            }
            drop(above.layer_mut(layer.id).ok()?.shapes.drain(..start_above));
            Some(std::sync::Arc::new(above))
        } else {
            None
        };
        let below = if active.is_none() && above.is_none() {
            doc.clone()
        } else {
            let mut below = (**doc).clone();
            below.layer_mut(layer.id).ok()?.shapes.truncate(end_below);
            for l in upper {
                below.layer_mut(l.id).ok()?.shapes.clear();
            }
            std::sync::Arc::new(below)
        };
        Some(Self::with_documents(
            key,
            below,
            above,
            needs_full_composite,
            (opacity * 255.0).round() as u8,
        ))
    }

    fn with_documents(
        key: (u64, u64, PageId),
        below: std::sync::Arc<Document>,
        above: Option<std::sync::Arc<Document>>,
        needs_full_composite: bool,
        opacity: u8,
    ) -> Self {
        Self {
            key,
            below,
            above,
            below_raster: Default::default(),
            above_raster: Default::default(),
            preview_raster: Default::default(),
            resume_preview: Default::default(),
            needs_full_composite,
            preview_document: RefCell::default(),
            preview_revision: std::cell::Cell::new(0),
            #[cfg(not(target_arch = "wasm32"))]
            parked_preview: RefCell::default(),
            #[cfg(not(target_arch = "wasm32"))]
            overlay_preview: RefCell::default(),
            tint: egui::Color32::from_white_alpha(opacity),
        }
    }

    pub(crate) fn page_revision(&self) -> u64 {
        self.key.1
    }

    pub(crate) fn uses_lifted_pixels(&self, edit: &PixelEdit) -> bool {
        self.tint == egui::Color32::WHITE && edit.bitmap_move_preview_source().is_some()
    }

    pub(crate) fn needs_composited_placement(&self, edit: &PixelEdit) -> bool {
        self.tint != egui::Color32::WHITE && edit.deferred_bitmap_placement().is_some()
    }

    pub(crate) fn preview_document(
        &self,
        ctx: &egui::Context,
        doc: Arc<Document>,
        edit: &PixelEdit,
    ) -> Option<BitmapPageImage> {
        let revision = edit.live_bitmap_revision();
        #[cfg(not(target_arch = "wasm32"))]
        self.collect_parked_preview(revision);
        if let Some(image) = self.cached_preview(Some(revision), true) {
            return Some(image);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if bitmap_preview_size(edit.pi.img.dimensions()).is_some() {
            let cached = self.cached_preview(Some(revision), false);
            let sampled = cached.is_none().then(|| edit.sampled_bitmap_preview()).flatten();
            let previous = self.cached_preview(None, true);
            if (cached.is_some() || sampled.is_some() || previous.is_some())
                && self.start_preview(ctx, doc.clone(), edit, revision)
            {
                if let Some(image) = cached {
                    return Some(image);
                }
                if let Some(image) = sampled.and_then(|pixels| {
                    edit.bitmap_preview_target().rendered(&doc, std::borrow::Cow::Owned(pixels))
                }) {
                    return Some(self.cache_preview(revision, image, false));
                }
                // Spatial layer effects need full-size pixels. Keep the
                // last complete picture while the next one is prepared.
                if let Some(image) = previous {
                    return Some(image);
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        let _ = ctx;
        let image = edit.bitmap_preview_target().rendered(&doc, edit.live_bitmap_pixels()?)?;
        Some(self.cache_preview(revision, image, true))
    }

    #[cfg(test)]
    pub(crate) fn has_full_preview(&self, edit: &PixelEdit) -> bool {
        self.cached_preview(Some(edit.live_bitmap_revision()), true).is_some()
    }

    fn cached_preview(
        &self,
        revision: Option<BitmapPreviewRevision>,
        complete: bool,
    ) -> Option<BitmapPageImage> {
        let cached = self.preview_document.borrow();
        let cached = cached.as_ref()?;
        (revision.is_none_or(|revision| cached.edit_revision == revision)
            && (!complete || cached.complete))
            .then(|| cached.image.clone())
    }

    fn cache_preview(
        &self,
        edit_revision: BitmapPreviewRevision,
        mut image: BitmapPageImage,
        complete: bool,
    ) -> BitmapPageImage {
        let revision = self.preview_revision.get().wrapping_add(1);
        self.preview_revision.set(revision);
        image.revision = revision;
        *self.preview_document.borrow_mut() = Some(BitmapPreview {
            edit_revision,
            image: image.clone(),
            complete,
        });
        image
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn collect_parked_preview(&self, revision: BitmapPreviewRevision) {
        use std::sync::mpsc::TryRecvError;

        let mut job = self.parked_preview.borrow_mut();
        let ParkedBitmapPreview::Running {
            revision: pending,
            result,
        } = &*job
        else {
            return;
        };
        let image = match result.try_recv() {
            Ok(image) => image,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => None,
        };
        let pending = *pending;
        *job = ParkedBitmapPreview::Finished(pending);
        if pending == revision && self.cached_preview(Some(revision), true).is_none() {
            if let Some(image) = image {
                self.cache_preview(revision, image, true);
            }
        }
    }

    /// Keep the last complete composite while a tiled window gets a new one.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn parked_preview_document(
        &self,
        ctx: &egui::Context,
        doc: Arc<Document>,
        edit: &PixelEdit,
    ) -> Option<BitmapPageImage> {
        let revision = edit.live_bitmap_revision();
        self.collect_parked_preview(revision);
        if self.cached_preview(Some(revision), true).is_none() {
            self.start_preview(ctx, doc, edit, revision);
        }
        self.cached_preview(None, false)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn start_preview(
        &self,
        ctx: &egui::Context,
        doc: Arc<Document>,
        edit: &PixelEdit,
        revision: BitmapPreviewRevision,
    ) -> bool {
        let mut job = self.parked_preview.borrow_mut();
        match *job {
            ParkedBitmapPreview::Running { .. } => return true,
            ParkedBitmapPreview::Finished(attempted) if attempted == revision => return false,
            _ => {}
        }

        // Each stack belongs to one drawing, page, and editing session.
        let target = edit.bitmap_preview_target();
        let pixels = edit.pi.clone();
        let active_preview = edit.active_bitmap_preview().cloned();
        let placement = edit.deferred_bitmap_placement();
        let viewport = ctx.viewport_id();
        let ctx = ctx.clone();
        let (send, result) = std::sync::mpsc::channel();
        match std::thread::Builder::new()
            .name("bitmap-window-preview".into())
            .spawn(move || {
                let image = live_placement_pixels(&pixels, active_preview.as_ref(), placement)
                    .and_then(|rgba| target.rendered(&doc, rgba));
                if send.send(image).is_ok() {
                    ctx.request_repaint_of(viewport);
                }
            })
        {
            Ok(_) => {
                *job = ParkedBitmapPreview::Running { revision, result };
                true
            }
            Err(err) => {
                log::warn!("bitmap window preview not started: {err}");
                *job = ParkedBitmapPreview::Finished(revision);
                false
            }
        }
    }
}

pub(crate) fn requires_full_bitmap_composite(shape: &tracedraw_core::Shape) -> bool {
    // Fill opacity only changes the source alpha. Effects that need
    // other layers or add pixels still go through the page renderer.
    shape.effects.iter().any(|effect| {
        !matches!(effect, tracedraw_core::live::Effect::FillOpacity { .. })
    })
        || shape.shadow.is_some()
        || shape.opacity_mask.is_some()
        || shape.overprint_fill
        || shape.overprint_outline
        || match &shape.kind {
            ShapeKind::Group { children } => children.iter().any(requires_full_bitmap_composite),
            ShapeKind::ClipFrame { frame, contents } => {
                requires_full_bitmap_composite(frame)
                    || contents.iter().any(requires_full_bitmap_composite)
            }
            _ => false,
        }
}

/// A picture being edited in place.
pub struct PixelEdit {
    pub shape: ShapeId,
    /// Standalone bitmap documents may grow their pixel canvas when a layer
    /// is moved past an edge. The original in-place editor keeps its fixed
    /// picture bounds.
    pub expand_canvas_on_move: bool,
    /// The canvas target of a standalone bitmap session.
    bitmap_canvas: Option<BitmapCanvas>,
    pub(crate) bitmap_shape: crate::bitmap_shape::ShapeOptions,
    bitmap_locks: Locks,
    /// The history step creating a standalone object while its text is typed.
    bitmap_text_step: Option<u64>,
    /// The picture's pixel space as first opened (y down) to the page.
    pub img_to_page: Affine,
    /// The bitmap's box and size when it was opened.
    pub rect: Rect,
    pub size_px: (u32, u32),
    pub(crate) pi: SessionPixels,
    pub history: History,
    pub tool: PixelTool,
    pub opts: BrushOpts,
    pub stroke: Option<Stroke>,
    /// Selections and the gradient: where the drag started and is now.
    pub drag_from: Option<(f32, f32)>,
    pub drag_to: Option<(f32, f32)>,
    pub lasso: Vec<(f32, f32)>,
    /// The pen outline being made (Pen mask), and whether a press is
    /// pulling the handles of its last point.
    pub pen: Vec<pixel_edit::PenNode>,
    pub pen_drag: bool,
    /// Move: the handle of the box being dragged, where the drag began
    /// and the placement and box it began on (#4261).
    pub move_drag: Option<MoveDrag>,
    /// A vector-style marquee started on empty space in the standalone
    /// bitmap editor.
    pub move_marquee: Option<((f32, f32), (f32, f32))>,
    /// Whether the active pixel layer is selected by the standalone Move
    /// tool and should show its handles.
    pub move_selected: bool,
    pub(crate) bitmap_free_transform: bool,
    bitmap_transform_history: TransformHistory,
    bitmap_transform_option_start: Option<crate::pixel_ops::Placement>,
    /// The placement the Move tool's preview shows, when it shows one.
    pub placed_for: Option<crate::pixel_ops::Placement>,
    /// When the Move tool's preview was last made and how long that took
    /// (seconds): on a big picture a drag makes it again only as often as
    /// that allows, so the window keeps up with the pointer (#4427).
    pub placed_at: Option<web_time::Instant>,
    pub place_cost: f64,
    /// When the effect preview was last made and how long that took: a
    /// slider dragged on a big picture asks for it only as often as that
    /// allows, the last setting once the drag stops (#4631).
    pub fx_at: Option<web_time::Instant>,
    pub fx_cost: f64,
    pub fx_due: bool,
    /// The Tone Curve's histogram of what is seen, for the change and the
    /// selection it was counted for (it was counted again every frame).
    pub hist_cache: std::cell::RefCell<Option<(u64, Option<Dirty>, [u32; 256])>>,
    /// The whole layer's pixels before the Move tool's first placement on
    /// it, the placements put in since, the layer and the change after
    /// the last: a later move works from these, so what a move took past
    /// the picture's edge comes back (#4374). Any other change ends it.
    pub move_memory: Option<MoveMemory>,
    /// Counts the changes seen on the screen, for what is kept from them
    /// (the Move tool's box, the effect preview).
    pub rev: std::cell::Cell<u64>,
    /// The Move tool's box as last found, and what it was found for.
    pub pick_cache: std::cell::Cell<Option<(PickKey, Dirty)>>,
    /// The change the effect preview was made for.
    pub preview_rev: u64,
    /// What Ctrl+C or Ctrl+X took, and where its top left lay (#4263).
    pub clip: Option<(image::RgbaImage, (u32, u32))>,
    /// The opacity slider of the layer in use is being dragged (its
    /// undo step is already remembered).
    pub layer_drag: bool,
    /// What the brush and the eraser paint, and the stroke on a mask.
    pub target: MaskTarget,
    pub mask_stroke: Option<MaskStroke>,
    /// Selections kept to be loaded again while editing.
    pub saved_sels: Vec<image::GrayImage>,
    /// Warp: the grid being dragged, the box it covers and its points
    /// across and down.
    pub warp: Option<crate::pixel_warp::Warp>,
    pub warp_box: Dirty,
    pub warp_grid: usize,
    /// Warp with pins (Puppet Warp, #4804) instead of the grid, and how
    /// the pixels between the pins give.
    pub warp_puppet: bool,
    pub warp_how: crate::pins::Stiffness,
    /// The picture as it was when the editing began (Restore paints it
    /// back).
    pub original: std::rc::Rc<image::RgbaImage>,
    /// The Liquify stroke under way.
    pub liquify: Option<crate::pixel_liquify::Liquify>,
    /// The sprayer's drag under way.
    pub spray: Option<crate::pixel_spray::Spray>,
    /// The Pick tool's numbers on the property bar (move, scale, turn,
    /// flips), put in the layer with Apply.
    pub placement: crate::pixel_ops::Placement,
    /// Smart Resize: the new width and height, percent of the picture's.
    pub smart_size: (f32, f32),
    /// A depth map of the picture (its size, 255 nearest) that stands for
    /// the one read from its light when following the surface.
    pub depth: Option<image::GrayImage>,
    /// Remove: the place painted so far (0 where painted).
    pub remove: Option<image::GrayImage>,
    /// An adjustment layer's setting is being dragged (its undo step is
    /// already remembered).
    pub adjust_drag: bool,
    /// Clone and heal: the source set with Alt+click, and the offset
    /// fixed by the first stroke after it (the source follows the brush).
    pub clone_src: Option<(f32, f32)>,
    pub clone_offset: Option<(f32, f32)>,
    pub changed: bool,
    /// The effect chosen in the panel, its settings and whether its
    /// result shows before Apply.
    pub effect: Option<BitmapEffect>,
    pub preview_on: bool,
    /// The effect's settings were applied and not changed since: Apply
    /// waits for a change, so a second click does not apply the effect
    /// again on its own result (#4376).
    pub effect_applied: bool,
    pub preview: Option<image::RgbaImage>,
    preview_generation: std::cell::Cell<u64>,
    pub feather_px: u32,
    pub grow_px: i32,
    pub view: RefCell<PixelTextures>,
    /// Where the picture lies in the image editing mode's window: its
    /// own zoom and scroll, apart from the drawing's view.
    pub ws: crate::pixel_view::PixelView,
    /// The image window's area on the screen as last drawn.
    pub ws_area: egui::Rect,
    /// The pointer over the picture, in its pixels (the brush outline).
    pub pointer_px: Option<(f32, f32)>,
    /// The dockers of the drawing and whether their column was open,
    /// kept while the image dockers show.
    pub main_dockers: Option<(crate::settings::DockerSetup, bool)>,
    /// The tool each toolbox button shows last picked from its flyout.
    pub group_pick: Vec<PixelTool>,
    /// The drawing without the picture, for the page under the edit.
    pub hidden: RefCell<Option<(u64, std::rc::Rc<Document>)>>,
    bitmap_stack: RefCell<Option<std::rc::Rc<BitmapRenderStack>>>,
    /// The Light tool's lights (see `pixel_light.rs`).
    pub lights: crate::pixel_light::Lights,
    /// Which time Edit Inside was entered since the program started: the
    /// panels key their remembered sizes by it, so an entry never starts
    /// from the sizes the last one was left at (#3852).
    pub session: u64,
    /// The text layer being typed into with the Text tool (#4370).
    pub text_edit: Option<TextEditing>,
    /// The Text tool dragging a text layer: where the press was and
    /// where the text stood then.
    pub text_drag: Option<((f32, f32), (f32, f32))>,
    /// The settings a new text layer starts with (the property bar's).
    pub text_opts: crate::pixel_text::PixelText,
    /// A change of a text layer's settings is under way, its undo step
    /// already remembered.
    pub text_undo_open: bool,
    pub(crate) bitmap_text_input: crate::bitmap_text_input::BitmapTextInput,
    /// A command waiting for its pixels (and colour) in a small box
    /// (#4393).
    pub px_ask: Option<PxAsk>,
    /// The pixels each such command was last given, and where the last
    /// stroke of the selection lay.
    pub ask_px: std::collections::HashMap<crate::ui::pixel_cmds::PixelCmd, f32>,
    pub stroke_at: crate::pixel_style::StrokeAt,
    /// A layer style setting is being dragged (its undo step is already
    /// remembered).
    pub style_drag: bool,
}

/// The text layer the Text tool types into.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextEditing {
    pub layer: usize,
    /// The typing box takes the keyboard on its next frame.
    pub focus: bool,
}

/// A selection command asking for its number of pixels first (Feather,
/// Smooth, Border, Expand, Contract, Stroke, Fill), with what it was
/// last given (#4393).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PxAsk {
    pub cmd: crate::ui::pixel_cmds::PixelCmd,
    pub px: f32,
    pub color: [u8; 4],
    pub opacity: f32,
    pub at: crate::pixel_style::StrokeAt,
    /// Where the box opens on the screen.
    pub pos: Option<egui::Pos2>,
}

fn live_bitmap_pixels<'a>(
    pixels: &'a PixelImage,
    active_preview: Option<&'a image::RgbaImage>,
) -> Option<std::borrow::Cow<'a, image::RgbaImage>> {
    use std::borrow::Cow;

    if pixels.is_bitmap_layered() {
        let (w, h) = pixels.img.dimensions();
        pixels
            .composite_bitmap_region([0, 0, w, h], active_preview)
            .map(Cow::Owned)
    } else {
        Some(Cow::Borrowed(active_preview.unwrap_or(&pixels.img)))
    }
}

fn live_placement_pixels<'a>(
    pixels: &'a PixelImage,
    active_preview: Option<&'a image::RgbaImage>,
    placement: Option<(Dirty, crate::pixel_ops::Placement)>,
) -> Option<std::borrow::Cow<'a, image::RgbaImage>> {
    if let Some((bounds, placement)) = placement {
        if let Some((placed, _)) =
            crate::pixel_ops::place_image(&pixels.img, pixels.sel.as_ref(), bounds, &placement)
        {
            return Some(std::borrow::Cow::Owned(placed));
        }
    }
    live_bitmap_pixels(pixels, active_preview)
}

/// A first frame needs only a bounded preview. Smaller pictures already fit
/// in the synchronous rendering budget.
#[cfg(not(target_arch = "wasm32"))]
fn bitmap_preview_size((width, height): (u32, u32)) -> Option<(u32, u32)> {
    const SIDE: u64 = 384;
    if u64::from(width) * u64::from(height) <= 1024 * 1024 {
        return None;
    }
    let max = u64::from(width.max(height));
    let scale = |side| ((u64::from(side) * SIDE + max / 2) / max).max(1) as u32;
    Some((scale(width), scale(height)))
}

struct BitmapPreviewTarget {
    draft: Option<LayerId>,
    shape: ShapeId,
    rect: Rect,
}

fn bitmap_picture_rect(rect: Rect, size: (u32, u32), pixels: &PixelImage) -> Rect {
    let scale_x = rect.width() / f64::from(size.0.max(1));
    let scale_y = rect.height() / f64::from(size.1.max(1));
    let x0 = rect.x0 + pixels.origin.0 as f64 * scale_x;
    let y1 = rect.y1 - pixels.origin.1 as f64 * scale_y;
    Rect::new(
        x0,
        y1 - f64::from(pixels.height()) * scale_y,
        x0 + f64::from(pixels.width()) * scale_x,
        y1,
    )
}

impl BitmapPreviewTarget {
    fn document(self, doc: &Document, pixels: &image::RgbaImage) -> Option<Document> {
        let png = crate::bitmap_fx::encode(pixels)?.into();
        self.document_with_source(doc, pixels.dimensions(), png)
    }

    fn rendered(
        self,
        doc: &Document,
        pixels: std::borrow::Cow<'_, image::RgbaImage>,
    ) -> Option<BitmapPageImage> {
        self.rendered_with_style(doc, pixels, None)
    }

    fn rendered_with_style(
        self,
        doc: &Document,
        pixels: std::borrow::Cow<'_, image::RgbaImage>,
        passes: Option<Arc<tracedraw_render::BitmapStylePasses>>,
    ) -> Option<BitmapPageImage> {
        let size = pixels.dimensions();
        let mut bytes = pixels.into_owned().into_raw();
        for rgba in bytes.chunks_exact_mut(4) {
            let [red, green, blue, alpha] = rgba else { continue };
            let alpha = u16::from(*alpha);
            if alpha != 255 {
                for channel in [red, green, blue] {
                    *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
                }
            }
        }
        let pm = tiny_skia::Pixmap::from_vec(bytes, tiny_skia::IntSize::from_wh(size.0, size.1)?)?;
        let marker = tracedraw_core::SharedBytes::default();
        let shape = self.shape;
        let document = self.document_with_source(doc, size, marker.clone())?;
        Some(BitmapPageImage {
            document: Arc::new(document),
            revision: 0,
            pixels: Some(Arc::new(
                tracedraw_render::BitmapOverride::new(shape, marker, pm).with_style_passes(passes),
            )),
        })
    }

    fn document_with_source(
        self,
        doc: &Document,
        (width_px, height_px): (u32, u32),
        png: tracedraw_core::SharedBytes,
    ) -> Option<Document> {
        let kind = ShapeKind::Bitmap {
            rect: self.rect,
            width_px,
            height_px,
            png,
            fx: None,
        };
        let mut preview = doc.clone();
        if let Some(layer) = self.draft {
            // Add the uncommitted paint at its eventual place in the stack.
            let mut shape = tracedraw_core::Shape::new(self.shape, kind);
            shape.stroke = None;
            preview.layer_mut(layer).ok()?.shapes.push(shape);
        } else {
            preview.find_shape_mut(self.shape)?.kind = kind;
        }
        Some(preview)
    }
}

impl PixelEdit {
    pub(crate) fn set_bitmap_foreground(&mut self, color: [u8; 4]) {
        self.opts.color = color;
        self.text_opts.color = color;
    }

    pub(crate) fn swap_bitmap_colors(&mut self) {
        let foreground = self.opts.color;
        self.set_bitmap_foreground(self.opts.background_color);
        self.opts.background_color = foreground;
    }

    pub(crate) fn reset_bitmap_colors(&mut self) {
        let defaults = BrushOpts::default();
        self.set_bitmap_foreground(defaults.color);
        self.opts.background_color = defaults.background_color;
    }

    fn active_bitmap_preview(&self) -> Option<&image::RgbaImage> {
        self.preview
            .as_ref()
            .filter(|image| image.dimensions() == self.pi.img.dimensions())
    }

    fn live_bitmap_revision(&self) -> BitmapPreviewRevision {
        (
            self.rev.get(),
            self.preview_generation.get(),
            self.active_bitmap_preview().is_some() || self.deferred_bitmap_placement().is_some(),
        )
    }

    pub(crate) fn bitmap_thumbnail_revision(&self) -> Option<(u64, (u64, u64, bool))> {
        if !matches!(
            self.bitmap_canvas,
            Some(BitmapCanvas::Draft(_) | BitmapCanvas::Picture { .. })
        ) {
            return None;
        }
        let revision = self.live_bitmap_revision();
        (self.changed || revision.2).then_some((self.session, revision))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn sampled_bitmap_preview(&self) -> Option<image::RgbaImage> {
        if self.deferred_bitmap_placement().is_some() {
            return None;
        }
        let (width, height) = bitmap_preview_size(self.pi.img.dimensions())?;
        self.pi.sampled_composite(width, height, self.active_bitmap_preview())
    }

    pub(crate) fn live_bitmap_pixels(&self) -> Option<std::borrow::Cow<'_, image::RgbaImage>> {
        live_placement_pixels(
            &self.pi,
            self.active_bitmap_preview(),
            self.deferred_bitmap_placement(),
        )
    }

    /// Replace the live picture for rendering, keeping its page bounds even
    /// when the preview pixels are supplied at a smaller resolution.
    pub(crate) fn document_with_live_bitmap(
        &self,
        doc: &Document,
        pixels: &image::RgbaImage,
    ) -> Option<Document> {
        self.bitmap_preview_target().document(doc, pixels)
    }

    fn bitmap_preview_target(&self) -> BitmapPreviewTarget {
        BitmapPreviewTarget {
            draft: self.bitmap_draft_layer(),
            shape: self.shape,
            rect: bitmap_picture_rect(self.rect, self.size_px, &self.pi),
        }
    }

    pub(crate) fn bitmap_draft_layer(&self) -> Option<LayerId> {
        match self.bitmap_canvas {
            Some(BitmapCanvas::Draft(layer)) => Some(layer),
            _ => None,
        }
    }

    pub(crate) fn bitmap_contents_open(&self) -> bool {
        matches!(
            self.bitmap_canvas,
            Some(BitmapCanvas::Picture { contents_open: true })
        )
    }

    pub(crate) fn open_bitmap_contents(&mut self) {
        if let Some(BitmapCanvas::Picture { contents_open }) = &mut self.bitmap_canvas {
            *contents_open = true;
        }
    }

    pub(crate) fn edits_pixels(&self) -> bool {
        matches!(
            self.bitmap_canvas,
            Some(BitmapCanvas::Draft(_) | BitmapCanvas::Picture { .. })
        )
    }

    pub(crate) fn edits_document_picture(&self) -> bool {
        matches!(self.bitmap_canvas, None | Some(BitmapCanvas::Picture { .. }))
    }

    /// A transformed picture needs the same sampling as the document render.
    /// Native, upright pixel layers can keep their fast editing texture.
    pub(crate) fn needs_bitmap_resampling(&self, dpi: f64) -> bool {
        let [xx, yx, xy, yy, _, _] = self.img_to_page.as_coeffs();
        let pixels_per_mm = dpi / 25.4;
        matches!(self.bitmap_canvas, Some(BitmapCanvas::Picture { .. }))
            && [
                xx * pixels_per_mm - 1.0,
                yx * pixels_per_mm,
                xy * pixels_per_mm,
                yy * pixels_per_mm + 1.0,
            ]
            .into_iter()
            .any(|difference| difference.abs() > 1e-6)
    }

    pub(crate) fn bitmap_locked(&self, lock: Lock) -> bool {
        self.bitmap_locks.contains(lock)
    }

    pub(crate) fn bitmap_components_locked(&self) -> bool {
        self.bitmap_locked(Lock::Pixels) || self.bitmap_locked(Lock::Transparency)
    }

    pub(crate) fn bitmap_geometry_locked(&self) -> bool {
        self.bitmap_components_locked() || self.bitmap_locked(Lock::Position)
    }

    pub(crate) fn uses_canvas_brush_press(&self) -> bool {
        self.bitmap_canvas.is_some()
            && self.tool == PixelTool::Brush
            && self.target == MaskTarget::Pixels
    }

    pub(crate) fn contains_page_point(&self, at: Point) -> bool {
        let (x, y) = self.to_px(at);
        x >= 0.0 && y >= 0.0 && x < self.pi.width() as f32 && y < self.pi.height() as f32
    }

    /// The page point `p` in the picture's pixels (as it is now).
    pub fn to_px(&self, p: Point) -> (f32, f32) {
        let q = self.img_to_page.inverse() * p;
        (
            q.x as f32 - self.pi.origin.0 as f32,
            q.y as f32 - self.pi.origin.1 as f32,
        )
    }

    /// The picture pixel (x, y) of the picture as it is now on the page.
    pub fn to_page(&self, x: f32, y: f32) -> Point {
        self.img_to_page
            * Point::new(
                (x + self.pi.origin.0 as f32) as f64,
                (y + self.pi.origin.1 as f32) as f64,
            )
    }

    /// Constrain a live stroke using its copy of the layer from before the
    /// first dab. Only the dirty rectangle needs to be visited.
    fn mark_paint(&mut self, dirty: Option<Dirty>, status: &mut String) {
        let Some(dirty) = dirty else {
            return;
        };
        let transparency_locked = self.bitmap_locked(Lock::Transparency);
        let pi = &mut *self.pi;
        let mut layer = self.bitmap_canvas.and_then(|_| pi.layers.get_mut(pi.active));
        if let Some(before) = self.history.before_edit().filter(|_| transparency_locked) {
            let pixels = &mut pi.img;
            crate::bitmap_layer_locks::keep_alpha(pixels, &before.img, dirty);
            // Keep editable layer data when all the painted pixels were protected.
            layer = layer.filter(|layer| {
                if layer.text.is_none() && !layer.bitmap_shape {
                    return false;
                }
                let [x0, y0, x1, y1] = dirty;
                let x1 = x1.min(pixels.width()).min(before.img.width());
                let y1 = y1.min(pixels.height()).min(before.img.height());
                (y0..y1)
                    .any(|y| (x0..x1).any(|x| pixels.get_pixel(x, y) != before.img.get_pixel(x, y)))
            });
        }
        if let Some(layer) = layer {
            layer.bitmap_shape = false;
            if transparency_locked && layer.text.take().is_some() {
                *status = tr("pixel.status.text_to_pixels");
            }
        }
        self.mark(Some(dirty));
    }

    fn mark(&self, b: Option<Dirty>) {
        if let Some(b) = b {
            let mut v = self.view.borrow_mut();
            v.dirty = Some(pixel_edit::union(v.dirty, b));
            self.bump();
        }
    }

    fn mark_all(&self) {
        let mut v = self.view.borrow_mut();
        v.full = true;
        v.sel_changed = true;
        self.bump();
    }

    /// A change that shows: what was kept from the pixels is found again.
    pub fn bump(&self) {
        self.rev.set(self.rev.get().wrapping_add(1));
    }

    /// The box the Move tool works on (see `pixel_ops::pick_box`), kept
    /// until the pixels, the layer in use or the selection change.
    pub fn move_box(&self) -> Dirty {
        let key = (
            self.rev.get(),
            self.pi.active,
            self.pi.sel.is_some(),
            self.pi.img.dimensions(),
        );
        if let Some((k, b)) = self.pick_cache.get() {
            if k == key {
                return b;
            }
        }
        if self.expand_canvas_on_move && !self.pi.img.pixels().any(|q| q[3] > 0) {
            let empty = [0, 0, 0, 0];
            self.pick_cache.set(Some((key, empty)));
            return empty;
        }
        let b = crate::pixel_ops::pick_box(&self.pi);
        self.pick_cache.set(Some((key, b)));
        b
    }

    fn shows_move_handles(&self, show_controls: bool) -> bool {
        !self.expand_canvas_on_move
            || self.bitmap_free_transform
            || (show_controls && (self.move_selected || self.pi.sel.is_some()))
    }

    pub(crate) fn has_pending_bitmap_move(&self) -> bool {
        self.move_drag.is_some_and(|drag| self.placement != drag.start)
    }

    /// Clear the gesture so a later release cannot apply it to another history state.
    pub(crate) fn cancel_bitmap_move_drag(&mut self) -> bool {
        let Some(drag) = self.move_drag.take() else {
            return false;
        };
        let changed = self.placement != drag.start;
        self.placement = drag.start;
        self.sync_place_preview();
        changed
    }

    fn finish_move_drag(&mut self) -> bool {
        let Some(drag) = self.move_drag.take() else {
            return false;
        };
        if self.placement == drag.start {
            return false;
        }
        if self.bitmap_free_transform {
            self.bitmap_transform_history.record(drag.start, self.placement);
            return false;
        }
        self.apply_placement(Some(drag.b));
        true
    }

    /// Keep changes from one property drag together until the widget releases it.
    pub(crate) fn record_bitmap_transform_options(
        &mut self,
        before: crate::pixel_ops::Placement,
        dragging: bool,
    ) {
        if !self.bitmap_free_transform {
            return;
        }
        if dragging {
            if self.placement != before {
                self.bitmap_transform_option_start.get_or_insert(before);
            }
        } else {
            let start = self.bitmap_transform_option_start.take().unwrap_or(before);
            self.bitmap_transform_history.record(start, self.placement);
        }
    }

    pub(crate) fn can_step_bitmap_transform(&self, redo: bool) -> bool {
        self.bitmap_free_transform
            && self.bitmap_transform_option_start.is_none()
            && self.bitmap_transform_history.can_step(self.placement, self.move_drag, redo)
    }

    pub(crate) fn step_bitmap_transform(&mut self, redo: bool) {
        if self.bitmap_free_transform
            && self.bitmap_transform_option_start.is_none()
            && self.bitmap_transform_history.step(&mut self.placement, &mut self.move_drag, redo)
        {
            self.sync_place_preview();
        }
    }

    pub(crate) fn finish_bitmap_transform(&mut self, apply: bool) {
        if !self.bitmap_free_transform {
            return;
        }
        if apply {
            self.apply_placement(self.move_drag.map(|drag| drag.b));
        } else {
            self.bitmap_free_transform = false;
            self.bitmap_transform_history = TransformHistory::default();
            self.bitmap_transform_option_start = None;
            self.placement = Default::default();
            self.move_drag = None;
            self.sync_place_preview();
        }
    }

    fn bitmap_move_preview_source(&self) -> Option<(&image::GrayImage, Dirty)> {
        let placement = self.placement;
        let selection = self.pi.sel.as_ref().filter(|_| {
            self.expand_canvas_on_move
                && self.tool == PixelTool::Move
                && !self.pi.is_bitmap_layered()
                && !self.bitmap_geometry_locked()
                && self.target == MaskTarget::Pixels
                && self.warp.is_none()
                && !placement.is_identity()
                && [placement.dx, placement.dy, placement.sx, placement.sy, placement.angle]
                    .into_iter()
                    .all(f32::is_finite)
        })?;
        let bounds = self
            .move_drag
            .map(|drag| drag.b)
            .or_else(|| self.bitmap_free_transform.then(|| self.move_box()))?;
        let [left, top, right, bottom] = bounds;
        let size = self.pi.img.dimensions();
        (selection.dimensions() == size
            && left < right
            && top < bottom
            && right <= size.0
            && bottom <= size.1)
            .then_some((selection, bounds))
    }

    /// Split textures supply the canvas. A composited page or thumbnail can
    /// request the placed pixels at the end of the gesture.
    fn deferred_bitmap_placement(&self) -> Option<(Dirty, crate::pixel_ops::Placement)> {
        let placement = self.placed_for.filter(|_| self.preview.is_none())?;
        let (_, bounds) = self.bitmap_move_preview_source()?;
        Some((bounds, placement))
    }

    /// Paint the selected pixels and what stays in the source layer.
    fn paint_bitmap_move_preview(
        &self,
        painter: &egui::Painter,
        map: &dyn Fn(f32, f32) -> egui::Pos2,
        can_draw_directly: bool,
    ) -> bool {
        let source = can_draw_directly
            .then(|| self.bitmap_move_preview_source())
            .flatten();
        let mut view = self.view.borrow_mut();
        let Some((selection, bounds)) = source else {
            if !self.bitmap_free_transform {
                view.bitmap_move_preview = None;
            }
            return false;
        };
        let key = (self.rev.get(), bounds);
        if view.bitmap_move_preview.as_ref().is_none_or(|preview| preview.key != key) {
            view.bitmap_move_preview = BitmapMovePreview::new(painter.ctx(), &self.pi.img, selection, key);
        }
        let Some(preview) = &view.bitmap_move_preview else {
            return false;
        };
        preview.paint(painter, map, &self.placement);
        true
    }

    /// The Move tool's placement shown on the layer in use while it is
    /// set (by a drag of the box or by the numbers on the property bar),
    /// and taken off once it is put in or reset.
    pub fn sync_place_preview(&mut self) {
        // The standalone canvas can display lifted pixels with cached
        // textures. Do not run a full image transform on pointer moves.
        if self.expand_canvas_on_move && self.move_drag.is_some() {
            let had_preview = self.preview.take().is_some();
            let had_placement = self.placed_for.take().is_some();
            if had_preview || had_placement {
                self.preview_generation
                    .set(self.preview_generation.get().wrapping_add(1));
            }
            if had_preview {
                self.view.borrow_mut().full = true;
            }
            self.placed_at = None;
            self.place_cost = 0.0;
            return;
        }
        let want = (self.tool == PixelTool::Move
            && !self.bitmap_geometry_locked()
            && self.warp.is_none()
            && !self.placement.is_identity())
        .then_some(self.placement);
        if want == self.placed_for {
            return;
        }
        let had = self.placed_for.is_some();
        self.placed_for = want;
        match want {
            Some(_) if self.bitmap_free_transform && self.bitmap_move_preview_source().is_some() => {
                if self.preview.take().is_some() {
                    self.view.borrow_mut().full = true;
                }
                self.preview_generation
                    .set(self.preview_generation.get().wrapping_add(1));
                self.placed_at = None;
                self.place_cost = 0.0;
            }
            Some(p) => {
                let started = web_time::Instant::now();
                let b = self.move_drag.map(|d| d.b).unwrap_or_else(|| self.move_box());
                self.preview = self.placed_layer(b, &p).or_else(|| {
                    crate::pixel_ops::place_image(&self.pi.img, self.pi.sel.as_ref(), b, &p)
                        .map(|(img, _)| img)
                });
                self.preview_generation
                    .set(self.preview_generation.get().wrapping_add(1));
                self.view.borrow_mut().full = true;
                self.place_cost = started.elapsed().as_secs_f64();
                self.placed_at = Some(web_time::Instant::now());
            }
            None if had => {
                let had_preview = self.preview.take().is_some();
                self.preview_generation
                    .set(self.preview_generation.get().wrapping_add(1));
                if had_preview || !self.expand_canvas_on_move {
                    self.view.borrow_mut().full = true;
                }
            }
            None => {}
        }
    }

    /// The Move tool's memory of the layer in use, while nothing else
    /// changed it since the last placement and nothing is selected.
    fn live_move_memory(&self) -> Option<&MoveMemory> {
        self.move_memory.as_ref().filter(|m| {
            m.layer == self.pi.active && m.rev == self.rev.get() && self.pi.sel.is_none()
        })
    }

    /// The layer in use with placement `p` about box `b` put in, from the
    /// pixels the Move tool remembers when it can (#4374).
    fn placed_layer(&self, b: Dirty, p: &crate::pixel_ops::Placement) -> Option<image::RgbaImage> {
        let m = self.live_move_memory()?;
        let mut steps = m.steps.clone();
        steps.push((b, *p));
        crate::pixel_ops::place_chain(&m.source, &steps)
    }

    /// The Move tool's placement put in the layer in use, one undo step.
    pub fn apply_placement(&mut self, b: Option<Dirty>) {
        let p = self.placement;
        self.placement = Default::default();
        self.move_drag = None;
        if std::mem::take(&mut self.bitmap_free_transform) {
            self.bitmap_transform_history = TransformHistory::default();
            self.bitmap_transform_option_start = None;
        }
        if self.bitmap_geometry_locked()
            || (self.expand_canvas_on_move && !self.move_selected && self.pi.sel.is_none())
        {
            self.sync_place_preview();
            return;
        }
        if p.is_identity() {
            self.sync_place_preview();
            return;
        }
        // A text layer moved as a whole stays text: its place changes
        // (scaled, turned or mirrored it becomes pixels) (#4370).
        let shift_only = p.sx == 1.0 && p.sy == 1.0 && p.angle == 0.0 && !p.flip_h && !p.flip_v;
        if shift_only && self.pi.sel.is_none() && self.active_text().is_some() {
            self.text_undo_open = false;
            self.change_text(|t| {
                t.at.0 += p.dx;
                t.at.1 += p.dy;
            });
            self.text_undo_open = false;
            self.preview = None;
            self.placed_for = None;
            self.view.borrow_mut().full = true;
            return;
        }
        let b = b.unwrap_or_else(|| self.move_box());
        if self.expand_canvas_on_move && (b[0] >= b[2] || b[1] >= b[3]) {
            self.placement = Default::default();
            self.sync_place_preview();
            return;
        }
        self.preview = None;
        self.placed_for = None;
        let whole_layer = self.pi.sel.is_none();
        let move_memory =
            (!self.expand_canvas_on_move && whole_layer).then(|| match self.live_move_memory() {
                Some(m) => (m.source.clone(), m.steps.clone()),
                None => (self.pi.img.clone(), Vec::new()),
            });
        let from_memory = (!self.expand_canvas_on_move)
            .then(|| self.placed_layer(b, &p))
            .flatten();
        let mut canvas_shift = (0u32, 0u32);
        let mut canvas_expanded = false;
        let done = match from_memory {
            Some(img) => self.apply(true, move |pi| {
                pi.img = img;
                Some([0, 0, pi.img.width(), pi.img.height()])
            }),
            None => {
                if self.expand_canvas_on_move {
                    self.apply(true, |pi| {
                        let corners = crate::pixel_ops::placed_corners(b, &p);
                        let min_x = corners
                            .iter()
                            .map(|q| q.0)
                            .fold(f32::INFINITY, f32::min)
                            .floor() as i64;
                        let min_y = corners
                            .iter()
                            .map(|q| q.1)
                            .fold(f32::INFINITY, f32::min)
                            .floor() as i64;
                        let max_x = corners
                            .iter()
                            .map(|q| q.0)
                            .fold(f32::NEG_INFINITY, f32::max)
                            .ceil() as i64;
                        let max_y = corners
                            .iter()
                            .map(|q| q.1)
                            .fold(f32::NEG_INFINITY, f32::max)
                            .ceil() as i64;
                        let (w, h) = pi.img.dimensions();
                        let left = min_x.min(0).unsigned_abs().min(u32::MAX as u64) as u32;
                        let top = min_y.min(0).unsigned_abs().min(u32::MAX as u64) as u32;
                        let right = max_x.saturating_sub(w as i64).clamp(0, u32::MAX as i64) as u32;
                        let bottom =
                            max_y.saturating_sub(h as i64).clamp(0, u32::MAX as i64) as u32;
                        let expands = left > 0 || top > 0 || right > 0 || bottom > 0;
                        if expands {
                            // A transformed layer can need two full intermediate images.
                            pi.expand_canvas(left, top, right, bottom, 2)?;
                        }
                        let moved_b = [
                            b[0].saturating_add(left),
                            b[1].saturating_add(top),
                            b[2].saturating_add(left),
                            b[3].saturating_add(top),
                        ];
                        let changed = crate::pixel_ops::place_in(pi, moved_b, &p)?;
                        canvas_shift = (left, top);
                        canvas_expanded = expands;
                        Some(changed)
                    })
                } else {
                    self.apply(true, |pi| crate::pixel_ops::place_in(pi, b, &p))
                }
            }
        };
        if canvas_expanded {
            self.ws.center.0 += canvas_shift.0 as f32;
            self.ws.center.1 += canvas_shift.1 as f32;
            self.ws.fitted = false;
        }
        self.move_memory = move_memory.filter(|_| done).map(|(source, mut steps)| {
            steps.push((b, p));
            MoveMemory {
                layer: self.pi.active,
                source,
                steps,
                rev: self.rev.get(),
            }
        });
        self.view.borrow_mut().full = true;
    }

    /// The effect open in the Effects panel shown again on the pixels as
    /// they are now, once a stroke or a change has ended: painting with
    /// the effect open took its preview off, and the preview did not come
    /// back until a setting was changed (#4264).
    pub fn keep_preview_current(&mut self, busy: bool) {
        if busy
            || self.effect.is_none()
            || !self.preview_on
            || self.warp.is_some()
            || self.placed_for.is_some()
            || self.stroke.is_some()
            || self.mask_stroke.is_some()
            || self.liquify.is_some()
            || self.spray.is_some()
            || self.preview_rev == self.rev.get()
        {
            return;
        }
        self.refresh_preview();
    }

    /// Remember the picture before a change made outside `apply` (the
    /// layer settings).
    pub fn remember(&mut self) {
        self.step();
    }

    /// Remember the picture before a change.
    fn step(&mut self) {
        self.lights.bake();
        self.history.push(&self.pi);
        self.changed = true;
        self.preview = None;
        self.placed_for = None;
        self.bump();
    }

    pub fn set_selection(&mut self, sel: Option<image::GrayImage>) {
        if self.bitmap_canvas.is_some() {
            if self.pi.sel == sel {
                return;
            }
            self.lights.bake();
            self.history.replace_selection(&mut self.pi, sel);
            self.preview = None;
            self.placed_for = None;
            let mut view = self.view.borrow_mut();
            view.sel_changed = true;
            view.full = self.expand_canvas_on_move || view.full;
        } else {
            self.step();
            self.pi.sel = sel;
            self.view.borrow_mut().sel_changed = true;
        }
        self.bump();
    }

    pub(crate) fn select_bitmap_alpha(&mut self) {
        let Some(mask) = live_bitmap_pixels(&self.pi, None)
            .map(|pixels| pixel_edit::channel_mask(&pixels, 3))
        else {
            return;
        };
        self.set_selection(Some(mask));
    }

    pub fn undo(&mut self) {
        // Live lights undo their strokes one by one first.
        if self.lights.is_live() && self.undo_light() {
            return;
        }
        let had_layer_mask = self.bitmap_canvas.is_some() && self.active_layer_has_mask();
        if self.history.undo(&mut self.pi) {
            if self.expand_canvas_on_move && self.history.image_unchanged() {
                self.changed = false;
            }
            self.update_bitmap_mask_after_history(had_layer_mask);
            self.mark_all();
            self.preview = None;
            self.placed_for = None;
            self.placement = Default::default();
        }
    }

    pub fn redo(&mut self) {
        self.lights.bake();
        let changes_image = self.expand_canvas_on_move && self.history.redo_changes_image();
        let had_layer_mask = self.bitmap_canvas.is_some() && self.active_layer_has_mask();
        if self.history.redo(&mut self.pi) {
            self.changed |= changes_image;
            self.update_bitmap_mask_after_history(had_layer_mask);
            self.mark_all();
            self.preview = None;
            self.placed_for = None;
            self.placement = Default::default();
        }
    }

    /// Run an operation on the pixels of the layer in use as one undo
    /// step; `full` when it may change the size or every pixel. Nothing
    /// happens on a locked layer.
    pub fn apply(&mut self, full: bool, f: impl FnOnce(&mut PixelImage) -> Option<Dirty>) -> bool {
        if self.pi.active_locked() || self.bitmap_locked(Lock::Pixels) {
            return false;
        }
        // A text layer whose pixels are changed becomes plain pixels.
        let standalone_bitmap = self.bitmap_canvas.is_some();
        let i = self.pi.active;
        self.apply_image_action(full, |pi| {
            let b = f(pi)?;
            if let Some(l) = pi.layers.get_mut(i) {
                l.text = None;
                if standalone_bitmap {
                    l.bitmap_shape = false;
                }
            }
            Some(b)
        })
    }

    /// The text layer in use, when it is one.
    pub fn active_text(&self) -> Option<&crate::pixel_text::PixelText> {
        self.pi.layers.get(self.pi.active)?.text.as_ref()
    }

    /// Layer `i`'s pixels drawn again from its text.
    pub fn render_text_layer(&mut self, i: usize) {
        let (w, h) = self.pi.img.dimensions();
        let origin = self.pi.origin;
        let Some(t) = self.pi.layers.get(i).and_then(|l| l.text.clone()) else {
            return;
        };
        let fitted = self.expand_canvas_on_move
            && self.pi.layers.len() == 1
            && !self.pi.is_bitmap_layered()
            && self.pi.sel.is_none()
            && !self.bitmap_locked(Lock::Position);
        let ink_rect = if fitted { t.ink_rect() } else { None };
        let (w, h, origin) = if let Some((ink_origin, (width, height))) = ink_rect {
            self.pi.origin = ink_origin;
            (width, height, ink_origin)
        } else {
            (w, h, origin)
        };
        let img = t.render(w, h, origin);
        if i == self.pi.active {
            self.pi.img = img;
        } else if let Some(l) = self.pi.layers.get_mut(i) {
            l.img = img;
        }
        self.changed = true;
        self.mark_all();
    }

    /// Change the text layer in use with `f` and draw it again; the first
    /// change of a run is one undo step (#4370).
    pub fn change_text(&mut self, f: impl FnOnce(&mut crate::pixel_text::PixelText)) {
        if self.bitmap_components_locked() {
            return;
        }
        if self.active_text().is_none() {
            return;
        }
        if !self.text_undo_open {
            self.remember();
            self.text_undo_open = true;
        }
        let i = self.pi.active;
        if let Some(t) = self.pi.layers.get_mut(i).and_then(|l| l.text.as_mut()) {
            f(t);
        }
        self.render_text_layer(i);
    }

    /// A new text layer with the property bar's settings, its first
    /// baseline starting at (x, y), typed into at once.
    pub fn start_text(&mut self, x: f32, y: f32) {
        if self.bitmap_components_locked() {
            return;
        }
        self.end_text();
        self.remember();
        self.text_undo_open = true;
        let mut t = self.text_opts.clone();
        t.text.clear();
        t.at = (x + self.pi.origin.0 as f32, y + self.pi.origin.1 as f32);
        if self.bitmap_text_step.is_none()
            || self.pi.layers.len() != 1
            || self.active_text().is_some()
        {
            self.pi.add_layer(tr("pixel.text.layer"));
        }
        let i = self.pi.active;
        if let Some(l) = self.pi.layers.get_mut(i) {
            l.name = tr("pixel.text.layer");
            l.text = Some(t);
        }
        self.text_edit = Some(TextEditing { layer: i, focus: true });
        self.mark_all();
    }

    /// Typing into the text layer `i` (it is used).
    pub fn edit_text(&mut self, i: usize) {
        if self.bitmap_components_locked() {
            return;
        }
        if self.pi.layers.get(i).is_none_or(|l| l.text.is_none()) {
            return;
        }
        if self.text_edit.is_some_and(|e| e.layer == i) {
            return;
        }
        self.end_text();
        self.pi.set_active(i);
        self.text_edit = Some(TextEditing { layer: i, focus: true });
        self.mark_all();
    }

    /// The typing ends: a text layer left empty goes; one still named as
    /// new takes its first words as its name.
    pub fn end_text(&mut self) {
        let Some(e) = self.text_edit.take() else {
            return;
        };
        if self.bitmap_canvas.is_some() {
            self.bitmap_text_input = Default::default();
        }
        self.text_undo_open = false;
        let Some(l) = self.pi.layers.get(e.layer) else {
            return;
        };
        let Some(t) = l.text.as_ref() else {
            return;
        };
        if t.text.trim().is_empty() {
            if self.pi.layers.len() > 1 {
                self.pi.set_active(e.layer);
                self.pi.delete_layer();
            } else if let Some(l) = self.pi.layers.get_mut(e.layer) {
                l.text = None;
            }
            self.mark_all();
            return;
        }
        if l.name == tr("pixel.text.layer") {
            let first: String = t.text.lines().next().unwrap_or("").trim().chars().take(24).collect();
            if !first.is_empty() {
                if let Some(l) = self.pi.layers.get_mut(e.layer) {
                    l.name = first;
                }
            }
        }
    }

    /// The topmost shown text layer whose letters are under (x, y), or
    /// whose box is, a few pixels round.
    pub fn text_layer_at(&self, x: f32, y: f32, slack: f32) -> Option<usize> {
        (0..self.pi.layers.len()).rev().find(|&i| {
            let Some(l) = self.pi.layers.get(i) else {
                return false;
            };
            if l.text.is_none() || !l.visible {
                return false;
            }
            let Some(px) = self.pi.layer_pixels(i) else {
                return false;
            };
            crate::pixel_text::shown_box(px).is_some_and(|b| {
                x >= b[0] as f32 - slack
                    && y >= b[1] as f32 - slack
                    && x <= b[2] as f32 + slack
                    && y <= b[3] as f32 + slack
            })
        })
    }

    /// The topmost visible pixel layer containing an opaque pixel at the
    /// pointer. Standalone bitmap documents use this for vector-like object
    /// picking before a Move drag begins.
    pub fn pixel_layer_at(&self, x: f32, y: f32) -> Option<usize> {
        if !x.is_finite() || !y.is_finite() || x < 0.0 || y < 0.0 {
            return None;
        }
        let (x, y) = (x.floor() as u32, y.floor() as u32);
        (0..self.pi.layers.len()).rev().find(|&i| {
            let Some(layer) = self.pi.layers.get(i) else {
                return false;
            };
            if !layer.visible || layer.opacity <= 0.0 {
                return false;
            }
            self.pi
                .layer_pixels(i)
                .and_then(|pixels| pixels.get_pixel_checked(x, y))
                .is_some_and(|pixel| pixel[3] > 0)
        })
    }

    fn pixel_layer_bounds(&self, i: usize) -> Option<Dirty> {
        let pixels = self.pi.layer_pixels(i)?;
        let (w, h) = pixels.dimensions();
        let mut bounds = None;
        for (x, y, pixel) in pixels.enumerate_pixels() {
            if pixel[3] > 0 {
                bounds = Some(pixel_edit::union(
                    bounds,
                    [x, y, x.saturating_add(1), y.saturating_add(1)],
                ));
            }
        }
        bounds.filter(|b| b[0] < w && b[1] < h && b[2] > b[0] && b[3] > b[1])
    }

    fn finish_move_marquee(&mut self, start: (f32, f32), end: (f32, f32)) {
        let rect = [
            start.0.min(end.0),
            start.1.min(end.1),
            start.0.max(end.0),
            start.1.max(end.1),
        ];
        if rect[2] - rect[0] < 1.0 || rect[3] - rect[1] < 1.0 {
            self.move_selected = false;
            return;
        }
        let hit = (0..self.pi.layers.len()).rev().find(|&i| {
            let Some(b) = self.pixel_layer_bounds(i) else {
                return false;
            };
            b[0] as f32 <= rect[2]
                && b[2] as f32 >= rect[0]
                && b[1] as f32 <= rect[3]
                && b[3] as f32 >= rect[1]
        });
        if let Some(i) = hit {
            if i != self.pi.active {
                self.pi.set_active(i);
            }
            self.move_selected = true;
            self.bump();
            self.view.borrow_mut().full = true;
        } else {
            self.move_selected = false;
        }
    }

    /// New selections from the selection tools: feathered by the tool's
    /// feather (#4393), joined to the one there is.
    pub fn select_new(&mut self, m: image::GrayImage, mode: SelectMode) {
        let f = self.opts.sel_feather.round() as u32;
        let m = if f > 0 { pixel_edit::feather(&m, f) } else { m };
        let sel = pixel_edit::combine(self.pi.sel.as_ref(), m, mode);
        self.set_selection(sel);
    }

    /// Run an image-wide pixel operation under the document layer's protections.
    pub(crate) fn apply_picture(
        &mut self,
        changes_geometry: bool,
        f: impl FnOnce(&mut PixelImage) -> Option<Dirty>,
    ) -> bool {
        if self.bitmap_locked(Lock::Pixels) || (changes_geometry && self.bitmap_geometry_locked()) {
            return false;
        }
        self.apply_image_action(true, f)
    }

    /// Edit the picture's internal layer stack as one undo step. Changing
    /// the stack can replace pixels or expose previously transparent areas.
    pub fn apply_all(
        &mut self,
        full: bool,
        f: impl FnOnce(&mut PixelImage) -> Option<Dirty>,
    ) -> bool {
        if self.bitmap_components_locked() {
            return false;
        }
        self.apply_image_action(full, f)
    }

    fn apply_image_action(
        &mut self,
        full: bool,
        f: impl FnOnce(&mut PixelImage) -> Option<Dirty>,
    ) -> bool {
        self.lights.bake();
        let before = self.pi.clone();
        let dims = self.pi.img.dimensions();
        match f(&mut self.pi) {
            Some(b) => {
                let moved = self.pi.img.dimensions() != dims || self.pi.origin != before.origin;
                if (moved && self.bitmap_locked(Lock::Position))
                    || (self.bitmap_locked(Lock::Transparency)
                        && !crate::bitmap_layer_locks::protect_picture(&mut self.pi, &before, b))
                {
                    self.pi = before;
                    return false;
                }
                self.history.push_owned(before.into_pixels());
                self.changed = true;
                self.preview = None;
                self.placed_for = None;
                if full || self.pi.img.dimensions() != dims {
                    self.mark_all();
                } else {
                    self.mark(Some(b));
                }
                true
            }
            None => {
                self.pi = before;
                false
            }
        }
    }

    fn install_bitmap_layer_style(
        &mut self,
        pixels: Arc<PixelImage>,
        target_layer: Option<usize>,
    ) -> bool {
        let moved = self.pi.img.dimensions() != pixels.img.dimensions()
            || self.pi.origin != pixels.origin;
        if !self.edits_pixels()
            || self.bitmap_components_locked()
            || target_layer.is_some_and(|index| {
                self.pi
                    .layers
                    .get(index)
                    .is_none_or(|layer| layer.locked || layer.adjust.is_some())
            })
            || (moved && self.bitmap_locked(Lock::Position))
        {
            return false;
        }
        self.lights.bake();
        self.pi.commit_style(pixels, &mut self.history);
        self.changed = true;
        self.preview = None;
        self.placed_for = None;
        self.mark_all();
        true
    }

    /// Quick mask on or off: the selection painted with the brush (red
    /// where it leaves out). Turned on with no selection, nothing is
    /// selected to start with; turned off with nothing painted, there is
    /// no selection.
    pub fn set_quick_mask(&mut self, on: bool) {
        if on == (self.target == MaskTarget::QuickMask) {
            return;
        }
        if on {
            if self.pi.sel.is_none() {
                let (w, h) = self.pi.img.dimensions();
                self.set_selection(Some(image::GrayImage::new(w, h)));
            }
            self.target = MaskTarget::QuickMask;
        } else {
            self.target = MaskTarget::Pixels;
            if self
                .pi
                .sel
                .as_ref()
                .is_some_and(|m| m.pixels().all(|v| v[0] == 0))
            {
                self.pi.sel = None;
            }
        }
        self.mask_stroke = None;
        self.view.borrow_mut().sel_changed = true;
    }

    pub(crate) fn bitmap_mask_properties(&self) -> Option<tracedraw_core::BitmapMaskProperties> {
        if !self.edits_pixels() {
            return None;
        }
        let layer = self.pi.layers.get(self.pi.active)?;
        layer.mask.as_ref().map(|_| layer.mask_properties)
    }

    pub(crate) fn set_bitmap_mask_properties(
        &mut self,
        properties: tracedraw_core::BitmapMaskProperties,
    ) -> bool {
        let properties = properties.normalized();
        if self.target == MaskTarget::QuickMask
            || self.bitmap_components_locked()
            || self.pi.active_lock_box()
            || self.bitmap_mask_properties().is_none_or(|current| current == properties)
        {
            return false;
        }
        self.lights.bake();
        if !self.history.set_mask_properties(&mut self.pi, properties) {
            return false;
        }
        self.changed = true;
        self.preview = None;
        self.placed_for = None;
        self.mark_all();
        true
    }

    fn active_layer_has_mask(&self) -> bool {
        self.pi
            .layers
            .get(self.pi.active)
            .is_some_and(|layer| layer.mask.is_some())
    }

    fn update_bitmap_mask_after_history(&mut self, had_layer_mask: bool) {
        if self.bitmap_canvas.is_some()
            && (self.target == MaskTarget::LayerMask
                || (self.target == MaskTarget::Pixels
                    && !had_layer_mask
                    && self.active_layer_has_mask()))
        {
            self.set_edit_layer_mask(true);
        }
    }

    /// Painting the mask of the layer in use on or off.
    pub fn set_edit_layer_mask(&mut self, on: bool) {
        self.target = if on && self.active_layer_has_mask() {
            MaskTarget::LayerMask
        } else if self.target == MaskTarget::QuickMask {
            MaskTarget::QuickMask
        } else {
            MaskTarget::Pixels
        };
        self.mask_stroke = None;
        self.view.borrow_mut().sel_changed = true;
    }

    /// The mask being painted, as it is.
    pub fn target_mask(&self) -> Option<&image::GrayImage> {
        if let Some(m) = &self.remove {
            return Some(m);
        }
        match self.target {
            MaskTarget::Pixels => None,
            MaskTarget::QuickMask => self.pi.sel.as_ref(),
            MaskTarget::LayerMask => self.pi.layers.get(self.pi.active)?.mask.as_ref(),
        }
    }

    /// The mask stroke taken to (x, y).
    fn mask_to(&mut self, x: f32, y: f32) -> Option<Dirty> {
        let ms = self.mask_stroke.as_mut()?;
        if let Some(m) = self.remove.as_mut() {
            return ms.to(m, None, x, y);
        }
        match self.target {
            MaskTarget::Pixels => None,
            MaskTarget::QuickMask => ms.to(self.pi.sel.as_mut()?, None, x, y),
            MaskTarget::LayerMask => {
                let PixelImage {
                    layers,
                    sel,
                    active,
                    ..
                } = &mut *self.pi;
                let layer = layers.get_mut(*active)?;
                let m = layer.mask.as_mut()?;
                let dirty = ms.to(m, sel.as_ref(), x, y)?;
                if self.bitmap_canvas.is_none() || !layer.mask_properties.enabled {
                    return Some(dirty);
                }
                let pad = u32::from(layer.mask_properties.feather) * 3;
                Some([
                    dirty[0].saturating_sub(pad),
                    dirty[1].saturating_sub(pad),
                    dirty[2].saturating_add(pad).min(m.width()),
                    dirty[3].saturating_add(pad).min(m.height()),
                ])
            }
        }
    }

    /// A warp grid over the layer in use: over the selection's box, else
    /// over the layer's pixels that are not clear, else the picture.
    pub fn start_warp(&mut self) {
        if self.bitmap_locked(Lock::Pixels) {
            return;
        }
        let (w, h) = self.pi.img.dimensions();
        if w == 0 || h == 0 {
            return;
        }
        let b = if self.pi.sel.is_some() {
            self.pi.sel_bounds()
        } else {
            let mut b: Option<Dirty> = None;
            for (x, y, q) in self.pi.img.enumerate_pixels() {
                if q[3] > 0 {
                    b = Some(pixel_edit::union(b, [x, y, x + 1, y + 1]));
                }
            }
            b
        }
        .unwrap_or([0, 0, w, h]);
        self.warp_box = b;
        self.warp = Some(if self.warp_puppet {
            crate::pixel_warp::Warp::new_puppet(self.pi.img.clone(), b, self.warp_how)
        } else {
            crate::pixel_warp::Warp::new(self.pi.img.clone(), b, self.warp_grid, self.warp_grid)
        });
        self.effect = None;
        self.preview = None;
        self.preview_generation
            .set(self.preview_generation.get().wrapping_add(1));
    }

    /// The warp as it is now shown in place of the layer in use.
    /// The relief of what is painted on: what is beneath the layer in
    /// use, or the layer itself when it is the bottom one.
    pub fn surface_map(&self) -> crate::pixel_surface::SurfaceMap {
        let seen = if self.pi.active == 0 {
            self.pi.composite()
        } else {
            crate::pixel_surface::seen_beneath(&self.pi)
        };
        crate::pixel_surface::SurfaceMap::new(&seen, self.depth.as_ref())
    }

    pub fn refresh_warp(&mut self) {
        if let Some(w) = &self.warp {
            let mut preview = w.render(self.warp_box);
            if self.bitmap_locked(Lock::Transparency) {
                let (width, height) = preview.dimensions();
                crate::bitmap_layer_locks::keep_alpha(
                    &mut preview,
                    &self.pi.img,
                    [0, 0, width, height],
                );
            }
            self.preview = Some(preview);
            self.preview_generation
                .set(self.preview_generation.get().wrapping_add(1));
            self.view.borrow_mut().full = true;
        }
    }

    /// The warp put into the layer's pixels, one undo step.
    pub fn apply_warp(&mut self) {
        let Some(w) = self.warp.take() else {
            return;
        };
        let out = w.render(self.warp_box);
        let b = self.warp_box;
        self.preview = None;
        self.apply(true, |pi| {
            pi.img = out;
            Some(b)
        });
        self.view.borrow_mut().full = true;
    }

    /// The warp left off; the layer as it was.
    pub fn cancel_warp(&mut self) {
        if self.warp.take().is_some() {
            self.preview = None;
            self.view.borrow_mut().full = true;
        }
    }

    /// Ctrl+C, Ctrl+X: the selected pixels of the layer in use kept to be
    /// pasted where they were, and put on the system clipboard as a
    /// picture; a cut clears them, one undo step. False when nothing that
    /// shows is selected (or the layer is locked, for a cut).
    pub fn copy_pixels(&mut self, cut: bool) -> bool {
        let Some((img, at)) = pixel_edit::copy_selection(&self.pi) else {
            return false;
        };
        if cut && self.bitmap_locked(Lock::Transparency) {
            return false;
        }
        if cut && !self.apply(false, pixel_edit::clear_selection) {
            return false;
        }
        crate::clipboard::write_image(img.clone());
        self.clip = Some((img, at));
        true
    }

    /// Ctrl+V: what Ctrl+C or Ctrl+X took, pasted as a new layer where it
    /// was taken from; a picture copied in another program goes at the
    /// selection's top left. Nothing is selected after, so the Move tool
    /// takes the pasted pixels (#4263).
    pub fn paste_pixels(&mut self, name: String) -> bool {
        let sys = crate::clipboard::read_system().image;
        let (img, at) = match (self.clip.as_ref(), sys) {
            (Some((c, at)), Some(s)) if s.dimensions() == c.dimensions() => (c.clone(), *at),
            (Some((c, at)), None) => (c.clone(), *at),
            (_, Some(s)) => {
                let at = match self.pi.sel {
                    Some(_) => self.pi.sel_bounds().map(|b| (b[0], b[1])).unwrap_or((0, 0)),
                    None => (0, 0),
                };
                (s, at)
            }
            (None, None) => return false,
        };
        self.apply_all(true, |pi| pixel_edit::paste_layer_at(pi, name, &img, at))
    }

    /// The effect being set up, run on the picture inside the selection,
    /// for the preview.
    pub fn refresh_preview(&mut self) {
        let started = web_time::Instant::now();
        self.fx_due = false;
        self.make_preview();
        self.fx_cost = started.elapsed().as_secs_f64();
        self.fx_at = Some(web_time::Instant::now());
    }

    /// The effect preview made again for a setting just changed, now when
    /// it is quick, else once the time the last one took (with sending it
    /// to the screen) has passed twice over: the slider follows the
    /// pointer meanwhile and the last setting is shown when the drag
    /// stops (#4631: a tablet stuttered on every step of a slider).
    pub fn refresh_preview_soon(&mut self, ctx: &egui::Context) {
        let since = self.fx_at.map(|t| t.elapsed().as_secs_f64());
        let cost = self.fx_cost + self.view.borrow().upload_cost;
        match place_wait(cost, since) {
            Some(wait) => {
                self.fx_due = true;
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
            }
            None => self.refresh_preview(),
        }
    }

    /// A preview held back by [`Self::refresh_preview_soon`], made once
    /// it is due.
    pub fn flush_preview(&mut self, ctx: &egui::Context) {
        if self.fx_due {
            self.refresh_preview_soon(ctx);
        }
    }

    /// The Tone Curve's histogram of the lightness seen inside the
    /// selection, counted again only after a change.
    pub fn seen_luma_histogram(&self) -> [u32; 256] {
        let key = (self.rev.get(), self.pi.sel_bounds());
        if let Some((rev, sel, h)) = *self.hist_cache.borrow() {
            if (rev, sel) == key {
                return h;
            }
        }
        let seen = if self.pi.is_layered() {
            self.pi.composite()
        } else {
            self.pi.img.clone()
        };
        let luma = crate::pixel_adjust::histogram(&seen, self.pi.sel.as_ref()).luma;
        let h: [u32; 256] = std::array::from_fn(|i| luma.get(i).copied().unwrap_or(0));
        *self.hist_cache.borrow_mut() = Some((key.0, key.1, h));
        h
    }

    fn make_preview(&mut self) {
        self.preview = None;
        self.preview_generation
            .set(self.preview_generation.get().wrapping_add(1));
        self.preview_rev = self.rev.get();
        // Just applied: the picture shows its result, not the effect run
        // on it once more (#4376).
        if !self.preview_on || self.effect_applied || self.bitmap_locked(Lock::Pixels) {
            self.view.borrow_mut().full = true;
            return;
        }
        if let Some(e) = &self.effect {
            let mut copy = (*self.pi).clone();
            if let Some(b) = pixel_edit::apply_effect(&mut copy, e) {
                if !self.bitmap_locked(Lock::Transparency)
                    || crate::bitmap_layer_locks::protect_picture(&mut copy, &self.pi, b)
                {
                    self.preview = Some(copy.img);
                }
            }
        }
        self.view.borrow_mut().full = true;
    }
}

/// What the Move tool keeps of a layer it moved (see
/// [`PixelEdit::move_memory`]).
#[derive(Clone)]
pub struct MoveMemory {
    pub layer: usize,
    pub source: image::RgbaImage,
    pub steps: Vec<(Dirty, crate::pixel_ops::Placement)>,
    pub rev: u64,
}

/// Both editors use session ids in widget and image cache keys.
static SESSIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

impl App {
    /// Copy or cut the selected pixels of the picture being edited.
    pub fn pixel_copy(&mut self, cut: bool) {
        if self.bitmap_object_mode() {
            if cut {
                self.cut();
            } else {
                self.copy_with_system();
            }
            return;
        }
        let Some(pe) = self.pixel_edit.as_mut() else {
            return;
        };
        if pe.target == MaskTarget::Pixels || !cut {
            if pe.copy_pixels(cut) {
                self.status = tr("pixel.status.copied");
                return;
            }
        }
        self.status = if cut && pe.pi.active_locked() {
            tr("pixel.status.layer_locked")
        } else {
            tr("pixel.status.nothing_to_copy")
        };
    }

    /// Paste in the page's layer stack or within explicitly opened picture contents.
    pub fn pixel_paste(&mut self) {
        if self.editor == crate::app::EditorKind::Bitmap {
            if !self.bitmap_contents_open() {
                self.paste_bitmap_workspace_layer();
                return;
            }
            #[cfg(target_arch = "wasm32")]
            if crate::web::read_clipboard(crate::clipboard::Handed::for_menu(self, None, false)) {
                return;
            }
        }
        let Some(pe) = self.pixel_edit.as_mut() else {
            return;
        };
        let name = crate::ui::pixel_bar::new_layer_name(pe);
        if !pe.paste_pixels(name) {
            self.status = tr("pixel.status.nothing_to_paste");
        }
    }

    /// Paste an independent picture into the standalone page's stack.
    pub(crate) fn paste_bitmap_workspace_layer(&mut self) {
        if self.editor != crate::app::EditorKind::Bitmap {
            return;
        }
        #[cfg(target_arch = "wasm32")]
        if crate::web::read_clipboard(crate::clipboard::Handed::for_menu(self, None, true)) {
            return;
        }
        let seq = crate::clipboard::change_count();
        if seq.is_some() && self.paste_matching_bitmap_objects(&Default::default(), seq, None) {
            return;
        }
        let content = crate::clipboard::read_system();
        self.paste_bitmap_page_content(content, crate::clipboard::change_count());
    }

    fn paste_bitmap_page_content(
        &mut self,
        content: crate::clipboard::ClipboardContent,
        seq: Option<u32>,
    ) {
        let copied_pixels = if content.image.is_none() && content.files.is_empty() {
            self.pixel_edit
                .as_deref()
                .and_then(|edit| edit.clip.as_ref())
                .map(|(image, _)| image.clone())
        } else {
            None
        };
        if content.is_empty() && seq.is_none() && copied_pixels.is_none() {
            self.status = tr("pixel.status.nothing_to_paste");
            return;
        }
        if !self.bitmap_object_mode() {
            self.finish_bitmap_workspace_edit();
        }
        self.ensure_bitmap_editor();
        if self.paste_matching_bitmap_objects(&content, seq, None) {
            return;
        }
        if let Some(img) = content.image.or(copied_pixels) {
            if !self.insert_bitmap_picture(img, None) {
                self.status = tr("pixel.status.unreadable");
            }
        } else if !content.files.is_empty() {
            for path in content.files.iter().filter(|path| Self::is_bitmap_picture(path)) {
                self.import_bitmap_picture(path, None);
            }
        } else {
            self.status = tr("pixel.status.nothing_to_paste");
        }
    }

    pub(crate) fn is_bitmap_picture(path: &std::path::Path) -> bool {
        path.extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                crate::app::PICTURE_EXTENSIONS
                    .iter()
                    .chain(&["ico"])
                    .any(|kind| ext.eq_ignore_ascii_case(kind))
            })
    }

    /// File > Import in a standalone bitmap document.
    pub(crate) fn import_bitmap_pictures(&mut self) {
        let target = (self.engine.instance(), self.page);
        crate::files::Dialog::new()
            .set_title(crate::files::Dialog::command_title("menu.file.import"))
            .add_filter(tr("file.images"), crate::app::PICTURE_EXTENSIONS)
            .pick_files(self, move |app, paths| {
                if target == (app.engine.instance(), app.page) {
                    for path in paths {
                        app.import_bitmap_picture(&path, None);
                    }
                }
            });
    }

    pub(crate) fn import_bitmap_picture(&mut self, path: &std::path::Path, at: Option<Point>) {
        match crate::files::open_image(path).and_then(crate::files::rgba8_of) {
            Ok(img) => {
                if !self.insert_bitmap_picture(img, at) {
                    self.status = tr("pixel.status.unreadable");
                }
            }
            Err(e) => self.status = crate::i18n::trf("status.import_failed", &[("e", &e)]),
        }
    }

    pub(crate) fn import_bitmap_vector(&mut self, path: &std::path::Path, at: Option<Point>) {
        if self.editor != crate::app::EditorKind::Bitmap {
            return;
        }
        let Some(layer) = self.active_layer() else {
            self.status = tr("pixel.status.layer_locked");
            return;
        };
        let (image, source_size) = match crate::bitmap_vector_import::render(self, path) {
            Ok(rendered) => rendered,
            Err(error) => {
                self.status = crate::i18n::trf(
                    "status.could_not_read",
                    &[("p", &path.display().to_string()), ("e", &error)],
                );
                return;
            }
        };
        // Use both axes so rounding to whole pixels keeps the source page size.
        let dpi = (
            f64::from(image.width) * 25.4 / source_size.width,
            f64::from(image.height) * 25.4 / source_size.height,
        );
        let center = self.bitmap_placement_center(at);
        if !self.bitmap_object_mode() {
            self.finish_bitmap_workspace_edit();
            self.ensure_bitmap_editor();
        }
        let name = path
            .file_stem()
            .map(|name| name.to_string_lossy().into_owned());
        if !self
            .place_prepared_image(image, name, Some(dpi), center, layer)
            .is_some_and(|id| self.doc().find_shape(id).is_some())
        {
            self.status = tr("pixel.status.unreadable");
        }
    }

    /// Place a page layer, or add to a picture's explicitly opened contents.
    pub(crate) fn insert_bitmap_picture(
        &mut self,
        img: image::RgbaImage,
        at: Option<Point>,
    ) -> bool {
        self.insert_bitmap_layer_image(img, at, None)
    }

    pub(crate) fn insert_embedded_bitmap(
        &mut self,
        img: image::RgbaImage,
        at: Option<Point>,
        name: String,
    ) -> bool {
        self.insert_bitmap_layer_image(img, at, Some(name))
    }

    fn insert_bitmap_layer_image(
        &mut self,
        img: image::RgbaImage,
        at: Option<Point>,
        embedded_name: Option<String>,
    ) -> bool {
        if self.editor != crate::app::EditorKind::Bitmap || img.is_empty() {
            return false;
        }
        let at = at.filter(|p| p.x.is_finite() && p.y.is_finite());
        if !self.bitmap_object_mode() {
            if embedded_name.is_none()
                && self.bitmap_contents_open()
                && self.paste_bitmap_layer(&img, at)
            {
                return true;
            }
            // A distant drop can be represented by a picture at that point
            // instead of a pixel layer covering all the space in between.
            self.finish_bitmap_workspace_edit();
            self.ensure_bitmap_editor();
        }
        let center = self.bitmap_placement_center(at);
        let Ok(prepared) = crate::ops::PreparedImage::encode_for_bitmap(img) else {
            return false;
        };
        let Some(layer) = self.active_layer() else {
            return false;
        };
        let Some(name) = embedded_name else {
            return self
                .place_prepared_image(prepared, Some(tr("kind.bitmap_short")), None, center, layer)
                .is_some_and(|id| self.doc().find_shape(id).is_some());
        };
        crate::bitmap_layer_kind::place_embedded(self, prepared, name, center, layer)
    }

    fn bitmap_placement_center(&self, at: Option<Point>) -> Point {
        if let Some(point) = at.filter(|p| p.x.is_finite() && p.y.is_finite()) {
            return point;
        }
        if !self.canvas_rect.is_positive() || self.fit_pending {
            return self.page_rect().center();
        }
        let visible = self.view.visible_page_rect(self.canvas_rect);
        if self.masks_outside_page() {
            let page = self.page_rect();
            let overlap = visible.intersect(page);
            return if overlap.area() > 0.0 {
                overlap.center()
            } else {
                page.center()
            };
        }
        visible.center()
    }

    /// Place a new layer in the picture being edited in the bitmap workspace.
    fn paste_bitmap_layer(&mut self, img: &image::RgbaImage, at: Option<Point>) -> bool {
        let Some(pe) = self.pixel_edit.as_mut() else {
            return false;
        };
        let name = crate::ui::pixel_bar::new_layer_name(pe);
        let (w, h) = pe.pi.img.dimensions();
        let (iw, ih) = img.dimensions();
        let at = if let Some(point) = at {
            let (x, y) = pe.to_px(point);
            if !x.is_finite() || !y.is_finite() {
                return false;
            }
            (
                (x - iw as f32 / 2.0).round() as i64,
                (y - ih as f32 / 2.0).round() as i64,
            )
        } else {
            (
                (i64::from(w) - i64::from(iw)) / 2,
                (i64::from(h) - i64::from(ih)) / 2,
            )
        };
        let left = u32::try_from(at.0.min(0).unsigned_abs()).ok();
        let top = u32::try_from(at.1.min(0).unsigned_abs()).ok();
        let right = u32::try_from(
            at.0.saturating_add(iw as i64)
                .saturating_sub(w as i64)
                .max(0),
        )
        .ok();
        let bottom = u32::try_from(
            at.1.saturating_add(ih as i64)
                .saturating_sub(h as i64)
                .max(0),
        )
        .ok();
        let (Some(left), Some(top), Some(right), Some(bottom)) = (left, top, right, bottom) else {
            return false;
        };
        let (Ok(x), Ok(y)) = (u32::try_from(at.0.max(0)), u32::try_from(at.1.max(0))) else {
            return false;
        };
        let expand = left != 0 || top != 0 || right != 0 || bottom != 0;
        let pasted = pe.apply_all(true, |pi| {
            if expand {
                pi.expand_canvas(left, top, right, bottom, 1)?;
            }
            pixel_edit::paste_layer_at(pi, name, img, (x, y))
        });
        if pasted {
            pe.move_selected = true;
        }
        pasted
    }

    pub(crate) fn bitmap_parameters_open(&self) -> bool {
        self.editor == crate::app::EditorKind::Bitmap
            && self
                .pixel_edit
                .as_ref()
                .is_some_and(|edit| edit.px_ask.is_some())
    }

    /// The standalone editor is arranging objects rather than editing pixels.
    pub fn bitmap_object_mode(&self) -> bool {
        self.editor == crate::app::EditorKind::Bitmap
            && self
                .pixel_edit
                .as_ref()
                .is_none_or(|pe| matches!(pe.bitmap_canvas, Some(BitmapCanvas::Idle)))
    }

    pub(crate) fn bitmap_contents_open(&self) -> bool {
        self.bitmap_contents_picture().is_some()
    }

    pub(crate) fn bitmap_contents_picture(&self) -> Option<ShapeId> {
        if self.editor != crate::app::EditorKind::Bitmap {
            return None;
        }
        self.pixel_edit
            .as_deref()
            .filter(|edit| edit.bitmap_contents_open())
            .map(|edit| edit.shape)
    }

    /// Let a pixel command use the one picture picked in the workspace.
    pub(crate) fn ensure_bitmap_pixel_target(&mut self) -> bool {
        if !self.bitmap_object_mode() {
            return self.pixel_edit.is_some();
        }
        let [id] = self.selection.as_slice() else {
            self.status = tr("aigen.select_bitmap");
            return false;
        };
        self.open_bitmap_pixel_target(*id)
    }

    pub(crate) fn bitmap_picture_mask_properties(
        &self,
        id: ShapeId,
    ) -> Option<tracedraw_core::BitmapMaskProperties> {
        if self.editor != crate::app::EditorKind::Bitmap {
            return None;
        }
        if let Some(edit) = self.pixel_edit.as_ref().filter(|edit| {
            edit.edits_document_picture() && edit.shape == id
        }) {
            return edit.bitmap_mask_properties();
        }
        let shape = self.doc().find_shape(id)?;
        if tracedraw_render::is_bitmap_adjustment(shape) {
            return tracedraw_core::BitmapMaskProperties::adjustment_from_data(&shape.data);
        }
        crate::pixel_keep::mask_properties(shape)
    }

    pub(crate) fn set_bitmap_picture_mask_properties(
        &mut self,
        id: ShapeId,
        properties: tracedraw_core::BitmapMaskProperties,
    ) -> bool {
        let properties = properties.normalized();
        if self.editor != crate::app::EditorKind::Bitmap
            || self.bitmap_free_transform_active()
            || self.bitmap_layer_is_locked(id, Lock::Pixels)
            || self.bitmap_layer_is_locked(id, Lock::Transparency)
            || self.bitmap_picture_mask_properties(id).is_none_or(|current| current == properties)
        {
            return false;
        }
        let Ok((layer, shape)) = self.doc().shape(id) else {
            return false;
        };
        if tracedraw_render::is_bitmap_adjustment(shape) {
            if layer.locked || shape.locked || !self.page_layers().iter().any(|shown| shown.id == layer.id) {
                return false;
            }
            let mut data = shape.data.clone();
            tracedraw_core::BitmapMaskProperties::update_data(&mut data, Some(properties));
            self.run(Command::SetObjectData { shape: id, data });
            return true;
        }
        self.open_bitmap_pixel_target(id)
            && self.pixel_edit.as_mut().is_some_and(|edit| edit.set_bitmap_mask_properties(properties))
    }

    pub(crate) fn set_bitmap_adjustment_mask_present(
        &mut self,
        id: ShapeId,
        present: bool,
        inverted: bool,
    ) -> bool {
        use tracedraw_core::BitmapMaskProperties;

        if self.editor != crate::app::EditorKind::Bitmap
            || self.bitmap_free_transform_active()
            || self.bitmap_layer_is_locked(id, Lock::Pixels)
            || self.bitmap_layer_is_locked(id, Lock::Transparency)
        {
            return false;
        }
        let Ok((layer, shape)) = self.doc().shape(id) else {
            return false;
        };
        if layer.locked
            || shape.locked
            || !self.page_layers().iter().any(|shown| shown.id == layer.id)
            || !tracedraw_render::is_bitmap_adjustment(shape)
            || BitmapMaskProperties::adjustment_from_data(&shape.data).is_some() == present
        {
            return false;
        }
        let mut data = shape.data.clone();
        if !present {
            BitmapMaskProperties::update_data(&mut data, None);
            self.run(Command::SetObjectData { shape: id, data });
            return true;
        }
        let ShapeKind::Bitmap { rect, .. } = shape.kind else {
            return false;
        };
        let alpha = if inverted { 0 } else { 255 };
        let mask = image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 255, 255, alpha]));
        let Some(png) = crate::bitmap_fx::encode(&mask) else {
            return false;
        };
        BitmapMaskProperties::update_data(&mut data, Some(BitmapMaskProperties::default()));
        let commands = [
            Command::SetShapeKind {
                shape: id,
                kind: ShapeKind::Bitmap { rect, width_px: 1, height_px: 1, png: png.into(), fx: None },
            },
            Command::SetObjectData { shape: id, data },
        ];
        match self.engine.run_batch("Add Layer Mask", &commands) {
            Ok(()) => true,
            Err(error) => {
                self.status = error.to_string();
                false
            }
        }
    }

    pub(crate) fn open_bitmap_pixel_target(&mut self, id: ShapeId) -> bool {
        if self.editor != crate::app::EditorKind::Bitmap {
            return false;
        }
        if !self.can_edit_bitmap(id) {
            self.status = if self
                .doc()
                .find_shape(id)
                .is_some_and(crate::bitmap_layer_kind::is_embedded)
            {
                tr("bitmap.layers.rasterize_required")
            } else {
                tr("aigen.select_bitmap")
            };
            return false;
        }
        if self
            .pixel_edit
            .as_ref()
            .is_some_and(|pe| pe.edits_document_picture() && pe.shape == id)
        {
            return true;
        }
        let tool = self
            .pixel_edit
            .as_ref()
            .map_or(PixelTool::Move, |pe| pe.tool);
        self.finish_bitmap_workspace_edit();
        let Some(picture) = self.load_bitmap_picture(id) else {
            self.ensure_bitmap_editor();
            self.set_bitmap_pixel_tool(tool);
            self.status = tr("pixel.status.unreadable");
            return false;
        };
        self.init_bitmap_session(
            id,
            picture,
            BitmapCanvas::Picture { contents_open: false },
        );
        crate::ui::bitmap_workspace::enter(self);
        self.set_bitmap_pixel_tool(tool);
        self.selection.clear();
        self.status.clear();
        true
    }

    /// Pick a tool in either image editor. Standalone Move keeps an active
    /// pixel selection or explicitly opened picture contents.
    pub fn choose_bitmap_tool(&mut self, tool: PixelTool) {
        if self.editor == crate::app::EditorKind::Bitmap {
            self.status.clear();
            if tool != PixelTool::Text {
                if let Some(pe) = self.pixel_edit.as_mut() {
                    pe.end_text();
                }
            }
            let move_pixels = tool == PixelTool::Move
                && (self.bitmap_contents_open()
                    || self.pixel_edit.as_ref().is_some_and(|edit| edit.pi.sel.is_some()));
            if (tool == PixelTool::Shape || (tool == PixelTool::Move && !move_pixels))
                && !self.bitmap_object_mode()
            {
                self.finish_bitmap_picture();
            } else if self.bitmap_object_mode()
                && !matches!(
                    tool,
                    PixelTool::Move
                        | PixelTool::Pan
                        | PixelTool::Zoom
                        | PixelTool::Text
                        | PixelTool::Shape
                )
            {
                if let &[id] = self.selection.as_slice() {
                    self.open_bitmap_pixel_target(id);
                }
            }
        }
        self.set_bitmap_pixel_tool(tool);
    }

    pub(crate) fn set_bitmap_pixel_tool(&mut self, tool: PixelTool) {
        if self.editor == crate::app::EditorKind::Bitmap {
            self.finish_bitmap_free_transform(false);
            crate::bitmap_shape::cancel(self);
        }
        if let Some(pe) = self.pixel_edit.as_mut() {
            crate::ui::pixel_mode::choose_tool(pe, tool);
            if self.editor == crate::app::EditorKind::Bitmap {
                pe.move_marquee = None;
                self.bitmap_group_pick.clone_from(&pe.group_pick);
            }
        }
    }

    pub(crate) fn can_edit_bitmap(&self, id: ShapeId) -> bool {
        let Ok((layer, shape)) = self.doc().shape(id) else {
            return false;
        };
        layer.visible
            && !layer.locked
            && shape.visible
            && !shape.locked
            && !crate::bitmap_layer_kind::is_embedded(shape)
            && !tracedraw_render::is_bitmap_adjustment(shape)
            && matches!(&shape.kind, ShapeKind::Bitmap { .. })
            && self.page_layers().iter().any(|shown| shown.id == layer.id)
    }

    pub(crate) fn finish_bitmap_text(&mut self) {
        self.finish_bitmap_picture();
        self.set_bitmap_pixel_tool(PixelTool::Text);
    }

    fn finish_bitmap_picture(&mut self) {
        if self.bitmap_object_mode() {
            self.set_bitmap_pixel_tool(PixelTool::Move);
            return;
        }
        self.finish_bitmap_workspace_edit();
        self.ensure_bitmap_editor();
    }

    /// Keep a bitmap window's pixels, tools and undo steps together. Another
    /// window on the same drawing needs the committed document when it opens.
    pub(crate) fn park_bitmap_workspace(&mut self) {
        if self.editor != crate::app::EditorKind::Bitmap || self.has_twin(self.active_doc) {
            return;
        }
        self.finish_bitmap_free_transform(false);
        let Some(edit) = self.pixel_edit.as_ref() else {
            return;
        };
        // Finish gestures that still depend on pointer release or text focus
        // through their usual writeback path before leaving this window.
        if edit.bitmap_canvas.is_none()
            || edit.stroke.is_some()
            || edit.mask_stroke.is_some()
            || edit.drag_from.is_some()
            || edit.move_drag.is_some()
            || edit.liquify.is_some()
            || edit.spray.is_some()
            || edit.warp.is_some()
            || !edit.placement.is_identity()
            || edit.text_edit.is_some()
            || edit.text_drag.is_some()
            || edit.pen_drag
        {
            return;
        }
        let Some(mut edit) = self.pixel_edit.take() else {
            return;
        };
        self.restore_pixel_session_ui(&edit);
        edit.main_dockers = None;
        edit.pointer_px = None;
        edit.move_marquee = None;
        edit.layer_drag = false;
        edit.style_drag = false;
        edit.adjust_drag = false;
        edit.lights.end_stroke();
        if let Some(stack) = edit.bitmap_stack.get_mut() {
            stack.below_raster.borrow_mut().pause();
            stack.above_raster.borrow_mut().pause();
            stack.preview_raster.borrow_mut().pause();
            stack.resume_preview.set(true);
        }
        if let Some(slot) = self.docs.get_mut(self.active_doc) {
            slot.parked_bitmap = Some(edit);
        }
    }

    /// Write an independent bitmap session back before leaving its page.
    pub(crate) fn finish_bitmap_workspace_edit(&mut self) {
        self.finish_bitmap_free_transform(false);
        crate::bitmap_shape::cancel(self);
        if let Some(pe) = self.pixel_edit.as_mut() {
            pe.end_text();
            if matches!(
                pe.bitmap_canvas,
                Some(BitmapCanvas::Draft(_) | BitmapCanvas::Picture { .. })
            ) {
                if let Some(warp) = &pe.warp {
                    let original = crate::pixel_warp::Warp::new(
                        image::RgbaImage::new(0, 0),
                        pe.warp_box,
                        warp.cols,
                        warp.rows,
                    );
                    if warp.pts != original.pts && warp.base.pixels().any(|q| q[3] > 0) {
                        pe.apply_warp();
                    } else {
                        pe.cancel_warp();
                    }
                }
                if !pe.placement.is_identity() && pe.pi.img.pixels().any(|q| q[3] > 0) {
                    pe.apply_placement(pe.move_drag.map(|drag| drag.b));
                }
            }
        }
        self.finish_pixel_edit_now();
    }

    pub(crate) fn bitmap_resolution(&self, rect: Rect) -> (u32, u32, f64) {
        crate::bitmap_paint_bounds::resolution(rect, self.document_dpi())
    }

    /// Start painting into a transparent draft using page coordinates.
    pub(crate) fn begin_bitmap_drawing(&mut self, at: Point, tool: PixelTool) -> bool {
        let page = self.page_rect();
        let visible = if self.canvas_rect.is_positive() {
            self.view.visible_page_rect(self.canvas_rect)
        } else {
            page
        };
        let area_tool = matches!(tool, PixelTool::Fill | PixelTool::Gradient);
        let rect = if self.masks_outside_page() || (area_tool && page.contains(at)) {
            page
        } else {
            visible
        };
        self.start_bitmap_draft(rect, tool)
    }

    pub(crate) fn begin_bitmap_layer(&mut self) -> bool {
        self.begin_bitmap_layer_at(false, None)
    }

    pub(crate) fn begin_bitmap_layer_at(&mut self, below: bool, name: Option<String>) -> bool {
        if self.editor != crate::app::EditorKind::Bitmap {
            return false;
        }
        let tool = self
            .pixel_edit
            .as_ref()
            .map_or(PixelTool::Move, |pe| pe.tool);
        if !self.bitmap_object_mode() {
            self.finish_bitmap_workspace_edit();
        }
        self.ensure_bitmap_editor();
        self.set_bitmap_pixel_tool(tool);
        let anchor = crate::ui::bitmap_layer_folders::selected_folder(self)
            .or_else(|| self.selection.last().copied());
        let Some(id) = crate::ui::bitmap_layer_actions::add(self, anchor, below, name) else {
            self.status = tr("pixel.status.layer_locked");
            return false;
        };
        matches!(tool, PixelTool::Move | PixelTool::Pan | PixelTool::Zoom)
            || self.open_bitmap_pixel_target(id)
    }

    /// Use document history once the active picture has no local step.
    pub(crate) fn bitmap_document_history(&mut self, redo: bool) {
        let session = self
            .pixel_edit
            .as_ref()
            .filter(|_| !self.bitmap_object_mode());
        let state = session.map(|pe| (pe.tool, pe.edits_document_picture().then_some(pe.shape)));
        if state.is_some() {
            self.finish_bitmap_workspace_edit();
        }
        if redo {
            self.redo();
        } else {
            self.undo();
        }
        if let Some((tool, target)) = state {
            let status = std::mem::take(&mut self.status);
            self.ensure_bitmap_editor();
            self.set_bitmap_pixel_tool(tool);
            if let Some(id) = target.filter(|id| self.can_edit_bitmap(*id)) {
                self.open_bitmap_pixel_target(id);
            }
            self.status = status;
        }
    }

    fn start_bitmap_draft(&mut self, rect: Rect, tool: PixelTool) -> bool {
        let Some(layer) = self.active_layer().filter(|id| {
            self.page_layers()
                .iter()
                .any(|layer| layer.id == *id && layer.visible)
        }) else {
            self.status = tr("pixel.status.layer_locked");
            return false;
        };
        self.finish_bitmap_workspace_edit();
        let id = self.engine.new_shape_id();
        let (w, h, _) = self.bitmap_resolution(rect);
        self.start_bitmap_canvas(id, rect, (w, h), BitmapCanvas::Draft(layer), tool);
        self.selection.clear();
        self.status.clear();
        true
    }

    fn start_bitmap_canvas(
        &mut self,
        id: ShapeId,
        rect: Rect,
        (w, h): (u32, u32),
        canvas: BitmapCanvas,
        tool: PixelTool,
    ) {
        let img = image::RgbaImage::new(w, h);
        let map = Affine::new([
            rect.width() / w as f64,
            0.0,
            0.0,
            -rect.height() / h as f64,
            rect.x0,
            rect.y1,
        ]);
        let picture = PixelPicture {
            rect,
            img_to_page: map,
            pixels: PixelImage::new(img.clone()),
            image: img,
        };
        self.init_bitmap_session(id, picture, canvas);
        crate::ui::bitmap_workspace::enter(self);
        self.set_bitmap_pixel_tool(tool);
    }

    /// Start editing a transparent text object at the click's baseline.
    pub(crate) fn start_bitmap_text(&mut self, at: Point) -> bool {
        let Some(opts) = self.pixel_edit.as_ref().map(|pe| pe.text_opts.clone()) else {
            return false;
        };
        self.finish_bitmap_workspace_edit();
        let (_, _, dpi) = self.bitmap_resolution(self.page_rect());
        let half = 25.4 / dpi / 2.0;
        let placed = self.active_layer().and_then(|layer| {
            let image = crate::ops::PreparedImage::encode(image::RgbaImage::new(1, 1)).ok()?;
            self.place_prepared_image(
                image,
                Some(tr("pixel.text.layer")),
                Some((dpi, dpi)),
                Point::new(at.x + half, at.y - half),
                layer,
            )
            .filter(|id| self.doc().find_shape(*id).is_some())
        });
        if let Some(id) = placed.filter(|id| self.open_bitmap_pixel_target(*id)) {
            let step = self.engine.last_step_id();
            if let Some(pe) = self.pixel_edit.as_mut() {
                debug_assert_eq!(pe.shape, id);
                crate::ui::pixel_mode::choose_tool(pe, PixelTool::Text);
                pe.text_opts = opts;
                pe.bitmap_text_step = step;
                pe.start_text(0.0, 0.0);
                return true;
            }
        }
        self.ensure_bitmap_editor();
        self.choose_bitmap_tool(PixelTool::Text);
        false
    }

    /// Start a new standalone bitmap document.
    pub fn open_bitmap_editor(&mut self) {
        self.editor = crate::app::EditorKind::Bitmap;
        self.ensure_bitmap_editor();
    }

    /// Restore the toolbar and object selection of the active bitmap page.
    pub fn ensure_bitmap_editor(&mut self) {
        if self.editor != crate::app::EditorKind::Bitmap || self.pixel_edit.is_some() {
            return;
        }
        self.vector_tools
            .get_or_insert((self.tool, self.previous_tool, self.zoom_one_shot));
        self.tool = crate::tools::Tool::Pick;
        self.previous_tool = crate::tools::Tool::Pick;
        self.zoom_one_shot = false;
        if let Some(edit) = self
            .docs
            .get_mut(self.active_doc)
            .and_then(|slot| slot.parked_bitmap.take())
        {
            self.pixel_edit = Some(edit);
            crate::ui::bitmap_workspace::enter(self);
            return;
        }
        self.start_bitmap_canvas(
            ShapeId(0),
            self.page_rect(),
            (1, 1),
            BitmapCanvas::Idle,
            PixelTool::Move,
        );
    }

    /// Open the picture `id` for editing in place (Bitmaps > Edit Inside,
    /// a double click on it). False when it is not a picture or its
    /// pixels cannot be read.
    pub fn edit_bitmap_inside(&mut self, id: ShapeId) -> bool {
        if self.editor != crate::app::EditorKind::Vector {
            return false;
        }
        if self.pixel_edit.is_some() {
            self.finish_pixel_edit_now();
        }
        let Some(s) = self.doc().find_shape(id).cloned() else {
            return false;
        };
        if s.locked {
            self.status = tr("pixel.status.locked");
            return false;
        }
        let ShapeKind::Bitmap {
            rect,
            width_px,
            height_px,
            png,
            ..
        } = &s.kind
        else {
            return false;
        };
        let Some(img) = crate::bitmap_fx::decode(png) else {
            self.status = tr("pixel.status.unreadable");
            return false;
        };
        let parent = self.doc().parent_transform(id).unwrap_or(Affine::IDENTITY);
        let (w0, h0) = ((*width_px).max(1) as f64, (*height_px).max(1) as f64);
        let img_to_page = parent
            * s.transform
            * Affine::new([
                rect.width() / w0,
                0.0,
                0.0,
                -rect.height() / h0,
                rect.x0,
                rect.y1,
            ]);
        // The decoded picture may differ from the size the object says.
        let size_px = img.dimensions();
        let img_to_page = img_to_page
            * Affine::scale_non_uniform(w0 / size_px.0.max(1) as f64, h0 / size_px.1.max(1) as f64);
        // The layers kept from the last Finish on this picture, while
        // the picture is still what they were put together into (#4112).
        let mut pi = PixelImage::new(img.clone());
        let kept = self
            .pixel_kept
            .get(id, &png[..])
            .map(|k| (k.layers.clone(), k.active))
            .or_else(|| {
                let (_, text) = s.data.iter().find(|(k, _)| k == crate::pixel_keep::DATA_KEY)?;
                crate::pixel_keep::load(text, &png[..])
            });
        if let Some((layers, active)) = kept {
            crate::pixel_keep::restore(&mut pi, layers, active);
        }
        let session = SESSIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.pixel_edit = Some(Box::new(PixelEdit {
            session,
            shape: id,
            img_to_page,
            rect: *rect,
            size_px,
            original: std::rc::Rc::new(img),
            liquify: None,
            spray: None,
            placement: Default::default(),
            smart_size: (100.0, 100.0),
            depth: None,
            remove: None,
            adjust_drag: false,
            pi: pi.into(),
            history: History::default(),
            tool: PixelTool::Brush,
            opts: self.pixel_opts,
            stroke: None,
            drag_from: None,
            drag_to: None,
            lasso: Vec::new(),
            pen: Vec::new(),
            pen_drag: false,
            move_drag: None,
            bitmap_free_transform: false,
            bitmap_transform_history: TransformHistory::default(),
            bitmap_transform_option_start: None,
            placed_for: None,
            placed_at: None,
            place_cost: 0.0,
            fx_at: None,
            fx_cost: 0.0,
            fx_due: false,
            hist_cache: Default::default(),
            move_memory: None,
            rev: Default::default(),
            pick_cache: Default::default(),
            preview_rev: 0,
            clip: None,
            layer_drag: false,
            target: MaskTarget::Pixels,
            mask_stroke: None,
            saved_sels: Vec::new(),
            warp: None,
            warp_box: [0, 0, 0, 0],
            warp_grid: 4,
            warp_puppet: false,
            warp_how: crate::pins::Stiffness::Rigid,
            clone_src: None,
            clone_offset: None,
            changed: false,
            effect: None,
            preview_on: true,
            effect_applied: false,
            preview: None,
            feather_px: 4,
            grow_px: 2,
            ws: Default::default(),
            ws_area: egui::Rect::NOTHING,
            pointer_px: None,
            main_dockers: None,
            group_pick: Vec::new(),
            view: RefCell::new(PixelTextures {
                full: true,
                sel_changed: true,
                ..Default::default()
            }),
            hidden: RefCell::new(None),
            lights: Default::default(),
            text_edit: None,
            text_drag: None,
            text_opts: crate::pixel_text::PixelText {
                color: self.pixel_opts.color,
                ..Default::default()
            },
            text_undo_open: false,
            px_ask: None,
            ask_px: Default::default(),
            stroke_at: Default::default(),
            style_drag: false,
            expand_canvas_on_move: false,
            bitmap_canvas: None,
            bitmap_shape: Default::default(),
            bitmap_locks: Locks::default(),
            bitmap_text_step: None,
            move_marquee: None,
            move_selected: false,
            preview_generation: Default::default(),
            bitmap_stack: RefCell::default(),
            bitmap_text_input: Default::default(),
        }));
        // No selection handles over the pixels being edited.
        self.selection.clear();
        self.status = tr("pixel.status.editing");
        crate::ui::pixel_mode::enter(self);
        true
    }

    /// Load the standalone canvas target with its layers and object type.
    fn load_bitmap_picture(&self, id: ShapeId) -> Option<PixelPicture> {
        Self::decode_bitmap_picture(self.doc(), &self.bitmap_kept, self.engine.instance(), id)
    }

    fn decode_bitmap_picture(
        doc: &Document,
        kept: &crate::pixel_keep::BitmapKeptLayers,
        drawing: u64,
        id: ShapeId,
    ) -> Option<PixelPicture> {
        let s = doc.find_shape(id)?;
        if s.locked {
            return None;
        }
        let ShapeKind::Bitmap {
            rect,
            width_px,
            height_px,
            png,
            ..
        } = &s.kind
        else {
            return None;
        };
        let img = crate::bitmap_fx::decode(png)?;
        let parent = doc.parent_transform(id).unwrap_or(Affine::IDENTITY);
        let (w0, h0) = ((*width_px).max(1) as f64, (*height_px).max(1) as f64);
        let img_to_page = parent
            * s.transform
            * Affine::new([
                rect.width() / w0,
                0.0,
                0.0,
                -rect.height() / h0,
                rect.x0,
                rect.y1,
            ]);
        // The decoded picture may differ from the size the object says.
        let size_px = img.dimensions();
        let img_to_page = img_to_page
            * Affine::scale_non_uniform(w0 / size_px.0.max(1) as f64, h0 / size_px.1.max(1) as f64);
        // The layers kept from the last Finish on this picture, while
        // the picture is still what they were put together into (#4112).
        let mut pi = PixelImage::new(img.clone());
        let saved = s
            .data
            .iter()
            .find(|(key, _)| key == crate::pixel_keep::DATA_KEY)
            .map(|(_, data)| data.as_str());
        let kept = saved.and_then(|saved| {
            kept.get((drawing, id), png, saved)
                .map(|entry| (entry.layers.clone(), entry.active))
                .or_else(|| crate::pixel_keep::load(saved, png))
        });
        if kept.is_some_and(|(layers, active)| crate::pixel_keep::restore(&mut pi, layers, active)) {
            pi.bitmap_object_style = crate::bitmap_layer_appearance::object_style(s);
        }
        crate::bitmap_layer_kind::restore_single_shape(s, &mut pi);
        Some(PixelPicture {
            rect: *rect,
            img_to_page,
            image: img,
            pixels: pi,
        })
    }

    fn init_bitmap_session(&mut self, id: ShapeId, picture: PixelPicture, canvas: BitmapCanvas) {
        let session = SESSIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let opts = self.bitmap_brush_opts;
        let PixelPicture {
            rect,
            img_to_page,
            image,
            pixels,
        } = picture;
        let bitmap_locks = if matches!(canvas, BitmapCanvas::Picture { .. }) {
            self.doc()
                .find_shape(id)
                .map_or_else(Locks::default, Locks::read)
        } else {
            Locks::default()
        };
        let move_selected = matches!(canvas, BitmapCanvas::Picture { .. })
            && pixels.img.pixels().any(|q| q[3] > 0);
        self.pixel_edit = Some(Box::new(PixelEdit {
            session,
            shape: id,
            expand_canvas_on_move: true,
            bitmap_canvas: Some(canvas),
            bitmap_shape: self.bitmap_shape,
            bitmap_locks,
            bitmap_text_step: None,
            img_to_page,
            rect,
            size_px: image.dimensions(),
            original: std::rc::Rc::new(image),
            liquify: None,
            spray: None,
            placement: Default::default(),
            smart_size: (100.0, 100.0),
            depth: None,
            remove: None,
            adjust_drag: false,
            pi: pixels.into(),
            history: History::default(),
            tool: PixelTool::Brush,
            opts,
            stroke: None,
            drag_from: None,
            drag_to: None,
            lasso: Vec::new(),
            pen: Vec::new(),
            pen_drag: false,
            move_drag: None,
            bitmap_free_transform: false,
            bitmap_transform_history: TransformHistory::default(),
            bitmap_transform_option_start: None,
            move_marquee: None,
            move_selected,
            placed_for: None,
            placed_at: None,
            place_cost: 0.0,
            fx_at: None,
            fx_cost: 0.0,
            fx_due: false,
            hist_cache: Default::default(),
            move_memory: None,
            rev: Default::default(),
            pick_cache: Default::default(),
            preview_rev: 0,
            clip: None,
            layer_drag: false,
            target: MaskTarget::Pixels,
            mask_stroke: None,
            saved_sels: Vec::new(),
            warp: None,
            warp_box: [0, 0, 0, 0],
            warp_grid: 4,
            warp_puppet: false,
            warp_how: crate::pins::Stiffness::Rigid,
            clone_src: None,
            clone_offset: None,
            changed: false,
            effect: None,
            preview_on: true,
            effect_applied: false,
            preview: None,
            preview_generation: std::cell::Cell::new(0),
            feather_px: 4,
            grow_px: 2,
            ws: Default::default(),
            ws_area: egui::Rect::NOTHING,
            pointer_px: None,
            main_dockers: None,
            group_pick: self.bitmap_group_pick.clone(),
            view: RefCell::new(PixelTextures {
                full: true,
                sel_changed: true,
                ..Default::default()
            }),
            hidden: RefCell::new(None),
            bitmap_stack: RefCell::new(None),
            lights: Default::default(),
            text_edit: None,
            text_drag: None,
            text_opts: crate::pixel_text::PixelText {
                color: opts.color,
                ..Default::default()
            },
            text_undo_open: false,
            bitmap_text_input: Default::default(),
            px_ask: None,
            ask_px: Default::default(),
            stroke_at: Default::default(),
            style_drag: false,
        }));
    }

    fn restore_pixel_session_ui(&mut self, pe: &PixelEdit) {
        if pe.bitmap_canvas.is_some() {
            crate::ui::bitmap_workspace::leave(self, pe);
            self.bitmap_brush_opts = pe.opts;
            self.bitmap_shape = pe.bitmap_shape;
        } else {
            crate::ui::pixel_mode::leave(self, pe);
            self.pixel_opts = pe.opts;
        }
    }

    /// Finish editing the picture: its pixels go back into it in one undo
    /// step (nothing changes when nothing was changed). When the layers
    /// would be put together for good (kept neither in memory nor in the
    /// file), ask first (#4112).
    pub fn finish_pixel_edit(&mut self) {
        // A text layer being typed into is done (an empty one goes).
        if let Some(pe) = self.pixel_edit.as_mut() {
            pe.end_text();
        }
        let Some(pe) = self.pixel_edit.as_ref() else {
            return;
        };
        if pe.changed
            && pe.pi.is_layered()
            && !self.settings.pixel_keep_layers
            && !self.settings.pixel_save_layers
            && self.settings.warnings.pixel_flatten
        {
            self.dialog = crate::ui::dialogs::Dialog::ConfirmPixelFlatten { dont_ask: false };
            return;
        }
        self.finish_pixel_edit_now();
    }

    /// [`Self::finish_pixel_edit`] without asking.
    pub fn finish_pixel_edit_now(&mut self) {
        let Some(mut pe) = self.pixel_edit.take() else {
            return;
        };
        // The undo steps, the Move tool's memory and the preview go before
        // the layers are put together and written: with them all still
        // held a tablet ran out of memory at Finish and the program was
        // closed (#4427).
        pe.history = Default::default();
        pe.move_memory = None;
        pe.preview = None;
        self.restore_pixel_session_ui(&pe);
        if let Some(canvas) = pe.bitmap_canvas {
            if matches!(canvas, BitmapCanvas::Picture { .. })
                && self.doc().find_shape(pe.shape).is_some()
            {
                self.selection = vec![pe.shape];
            }
            let backup = pe.bitmap_backup_snapshot();
            drop(pe);
            if let Some(backup) = backup {
                backup.commit(self);
            } else if matches!(canvas, BitmapCanvas::Picture { .. }) {
                self.status.clear();
            }
            return;
        }
        if self.doc().find_shape(pe.shape).is_some() {
            self.selection = vec![pe.shape];
        }
        if !pe.changed {
            self.status.clear();
            return;
        }
        let Some(s) = self.doc().find_shape(pe.shape).cloned() else {
            return;
        };
        // The layers put together: what was seen goes back in the picture.
        let pixels = if pe.pi.is_layered() {
            pe.pi.composite()
        } else {
            pe.pi.img.clone()
        };
        let Some(png) = crate::bitmap_fx::encode(&pixels) else {
            self.status = tr("pixel.status.unreadable");
            return;
        };
        // The layers kept while the drawing is open, and in its file when
        // asked; a picture of one plain layer keeps none.
        let layered = pe.pi.is_layered();
        if layered && self.settings.pixel_keep_layers {
            self.pixel_kept.keep(pe.shape, &png, &pe.pi);
        } else {
            self.pixel_kept.forget(pe.shape);
        }
        let saved = (layered && self.settings.pixel_save_layers)
            .then(|| crate::pixel_keep::save(&pe.pi, &png))
            .flatten();
        let (w, h) = pixels.dimensions();
        // The box of the pixels as they are now, in the object's own
        // space: a crop keeps the pixels where they were.
        let sx = pe.rect.width() / pe.size_px.0.max(1) as f64;
        let sy = pe.rect.height() / pe.size_px.1.max(1) as f64;
        let x0 = pe.rect.x0 + pe.pi.origin.0 as f64 * sx;
        let y1 = pe.rect.y1 - pe.pi.origin.1 as f64 * sy;
        let rect = Rect::new(x0, y1 - h as f64 * sy, x0 + w as f64 * sx, y1);
        let mut cmds = vec![Command::SetShapeKind {
            shape: pe.shape,
            kind: ShapeKind::Bitmap {
                rect,
                width_px: w,
                height_px: h,
                png: png.into(),
                fx: None,
            },
        }];
        // The inks a CMYK picture printed from no longer fit its pixels.
        if s.picture_inks.is_some() {
            cmds.push(Command::SetPictureInks {
                shape: pe.shape,
                cmyk: s.cmyk_bitmap,
                inks: None,
            });
        }
        // A linked picture would be read again from its file over the
        // edit: it stands alone now. Layers saved before give way to the
        // ones of this edit (or to none).
        let mut data = s.data.clone();
        data.retain(|(k, _)| k != "bitmap.link" && k != crate::pixel_keep::DATA_KEY);
        if let Some(text) = saved {
            data.push((crate::pixel_keep::DATA_KEY.to_string(), text));
        }
        if data != s.data {
            cmds.push(Command::SetObjectData {
                shape: pe.shape,
                data,
            });
        }
        match self.engine.run_batch(LABEL, &cmds) {
            Ok(_) => self.status = tr("pixel.status.finished"),
            Err(e) => self.status = e.to_string(),
        }
    }

    /// Leave the picture as it was.
    pub fn cancel_pixel_edit(&mut self) {
        if let Some(pe) = self.pixel_edit.take() {
            self.restore_pixel_session_ui(&pe);
            if self.doc().find_shape(pe.shape).is_some() {
                self.selection = vec![pe.shape];
            }
        }
        self.status = tr("pixel.status.cancelled");
    }

    /// The drawing with the picture being edited hidden: the page drawn
    /// under the pixels being edited. Made once per change of the drawing.
    pub fn pixel_edit_doc(&self) -> Option<std::rc::Rc<Document>> {
        let pe = self.pixel_edit.as_ref()?;
        if !pe.edits_document_picture() {
            return None;
        }
        let rev = self.engine.revision();
        if let Some((r, doc)) = pe.hidden.borrow().as_ref() {
            if *r == rev {
                return Some(doc.clone());
            }
        }
        let mut doc = self.doc().clone();
        doc.find_shape_mut(pe.shape)?.visible = false;
        let doc = std::rc::Rc::new(doc);
        *pe.hidden.borrow_mut() = Some((rev, doc.clone()));
        Some(doc)
    }

    pub(crate) fn bitmap_render_stack(
        &self,
        channel: BitmapChannel,
    ) -> Option<std::rc::Rc<BitmapRenderStack>> {
        let live = self.pixel_edit.as_ref().is_some_and(|pe| {
            pe.changed
                || pe.active_bitmap_preview().is_some()
                || pe.deferred_bitmap_placement().is_some()
        });
        self.bitmap_page_stack(channel != BitmapChannel::Rgb || live)
    }

    /// Read the page composite beneath the standalone color picker's eyedropper.
    pub(crate) fn bitmap_color_at(
        &self,
        ctx: &egui::Context,
        point: Point,
    ) -> Option<tracedraw_core::Color> {
        if self.masks_outside_page() && !self.page_rect().contains(point) {
            return None;
        }
        let live = self.bitmap_page_stack(true).and_then(|stack| {
            stack.preview_document(
                ctx,
                self.engine.shared_document(),
                self.pixel_edit.as_ref()?,
            )
        });
        let zoom = self.document_dpi().max(1.0) / 25.4;
        let options = tracedraw_render::RenderOptions {
            width: 1,
            height: 1,
            view: tracedraw_render::ViewTransform {
                zoom,
                origin_x: 0.5 - point.x * zoom,
                origin_y: 0.5 + point.y * zoom,
                stretch_y: 1.0,
            },
            bitmap_override: live.as_ref().and_then(|image| image.pixels.clone()),
            ..Default::default()
        };
        let doc = live
            .as_ref()
            .map_or_else(|| self.doc(), |image| image.document.as_ref());
        let rendered = tracedraw_render::render_page_on_one_thread(doc, self.page, &options)?;
        let color = rendered.pixel(0, 0)?.demultiply();
        (color.alpha() > 0)
            .then(|| tracedraw_core::Color::rgb8(color.red(), color.green(), color.blue()))
    }

    pub(crate) fn apply_bitmap_layer_style(
        &mut self,
        pixels: Arc<PixelImage>,
        composite: Option<Arc<image::RgbaImage>>,
        image: BitmapPageImage,
        target_layer: Option<usize>,
    ) -> bool {
        if self.editor != crate::app::EditorKind::Bitmap {
            return false;
        }
        let Some(edit) = self.pixel_edit.as_deref_mut() else {
            return false;
        };
        if !edit.install_bitmap_layer_style(pixels, target_layer) {
            return false;
        }
        let revision = edit.live_bitmap_revision();
        edit.view.borrow_mut().styled_pixels = composite.map(|pixels| (revision, pixels));
        if let Some(stack) = self.bitmap_page_stack(true) {
            #[cfg(not(target_arch = "wasm32"))]
            {
                *stack.overlay_preview.borrow_mut() = Default::default();
            }
            stack.cache_preview(revision, image, true);
        }
        true
    }

    /// Include a draft when a preview needs a complete page image.
    pub(crate) fn bitmap_page_stack(
        &self,
        include_draft: bool,
    ) -> Option<std::rc::Rc<BitmapRenderStack>> {
        if self.editor != crate::app::EditorKind::Bitmap {
            return None;
        }
        let pe = self.pixel_edit.as_ref()?;
        let canvas = match pe.bitmap_canvas? {
            BitmapCanvas::Idle => return None,
            BitmapCanvas::Draft(_) if !include_draft => return None,
            canvas => canvas,
        };
        let key = (self.engine.instance(), self.engine.revision(), self.page);
        let mut cached = pe.bitmap_stack.borrow_mut();
        if cached.as_ref().is_none_or(|stack| stack.key != key) {
            *cached = BitmapRenderStack::new(&self.engine.shared_document(), key, canvas, pe.shape)
                .map(std::rc::Rc::new);
        }
        cached.clone()
    }

    /// The pointer on the drawing while a picture is edited: the picture
    /// tools take every press. `pointer` is in page space.
    pub fn pixel_edit_input(
        &mut self,
        response: &Response,
        pointer: Option<Point>,
        mods: Modifiers,
        brush_press: Option<Point>,
    ) {
        let Some(pe) = self.pixel_edit.as_mut() else {
            return;
        };
        let px = pointer.map(|p| pe.to_px(p));
        if self.editor == crate::app::EditorKind::Bitmap {
            pe.pointer_px = px;
        }
        let s0 = self.view.to_screen(pe.to_page(0.0, 0.0));
        let s1 = self.view.to_screen(pe.to_page(1.0, 0.0));
        let brush_press = brush_press.map(|p| pe.to_px(p));
        self.pixel_px_input_with_brush(response, px, mods, (s1 - s0).length(), brush_press);
    }

    /// The pointer over the picture being edited, at (x, y) in its pixels,
    /// shown `screen_per_px` screen points to a pixel: the picture tools
    /// take every press.
    pub fn pixel_px_input(
        &mut self,
        response: &Response,
        px: Option<(f32, f32)>,
        mods: Modifiers,
        screen_per_px: f32,
    ) {
        self.pixel_px_input_with_brush(response, px, mods, screen_per_px, None);
    }

    fn pixel_px_input_with_brush(
        &mut self,
        response: &Response,
        px: Option<(f32, f32)>,
        mods: Modifiers,
        screen_per_px: f32,
        brush_press: Option<(f32, f32)>,
    ) {
        response.ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        let Some(pe) = self.pixel_edit.as_mut() else {
            return;
        };
        // The Move tool's preview goes with the tool; the effect open in
        // the Effects panel shows on the pixels as they are once nothing
        // is being dragged.
        if pe.tool != PixelTool::Move {
            pe.sync_place_preview();
        }
        let busy = response.is_pointer_button_down_on();
        pe.keep_preview_current(busy);
        // A run of changes to a text layer's settings ends once nothing
        // is held and nothing is typed into it.
        if pe.text_edit.is_none() && !response.ctx.input(|i| i.pointer.any_down()) {
            pe.text_undo_open = false;
        }
        // The typing ends when another tool is taken.
        if pe.tool != PixelTool::Text && pe.text_edit.is_some() {
            pe.end_text();
        }
        let canvas_brush = pe.uses_canvas_brush_press();
        let brush_press = brush_press.filter(|_| canvas_brush);
        let (brush_released, brush_ended) = if canvas_brush {
            response
                .ctx
                .input(|i| (i.pointer.primary_released(), !i.pointer.primary_down()))
        } else {
            (false, false)
        };
        let Some((x, y)) = px else {
            if brush_ended {
                pe.stroke = None;
            }
            if response.drag_stopped() {
                pe.lights.end_stroke();
                if pe.expand_canvas_on_move {
                    let was_moving = pe.move_drag.is_some();
                    pe.finish_move_drag();
                    if was_moving && pe.bitmap_free_transform {
                        pe.sync_place_preview();
                    }
                } else if let Some(d) = pe.move_drag.take() {
                    pe.apply_placement(Some(d.b));
                }
                if let Some((start, current)) = pe.move_marquee.take() {
                    pe.finish_move_marquee(start, current);
                }
                pixel_release(pe, mods);
            }
            return;
        };
        let started = response.drag_started_by(PointerButton::Primary);
        let dragged = response.dragged_by(PointerButton::Primary);
        let stopped = response.drag_stopped_by(PointerButton::Primary);
        let clicked = response.clicked_by(PointerButton::Primary);
        let start = if let Some(at) = brush_press {
            at
        } else if pe.expand_canvas_on_move && started {
            response
                .ctx
                .input(|i| i.pointer.press_origin())
                .map(|p| pe.to_px(self.view.to_page(p)))
                .unwrap_or((x, y))
        } else {
            (x, y)
        };
        let (w, h) = pe.pi.img.dimensions();
        let inside = x >= 0.0 && y >= 0.0 && x < w as f32 && y < h as f32;
        let mode = select_mode(pe.opts.sel_mode, mods);
        let tool = pe.tool;
        // The Text tool: a click on a text layer types into it, a drag
        // of one moves it, a click elsewhere starts a new one (#4370).
        if tool == PixelTool::Text {
            if pe.bitmap_components_locked() {
                if started || clicked {
                    self.status = tr("pixel.status.layer_locked");
                }
                return;
            }
            let slack = 4.0 / screen_per_px.max(1e-6);
            let pressed =
                response.contains_pointer() && response.ctx.input(|i| i.pointer.primary_pressed());
            if pressed {
                pe.text_drag = None;
                if let Some(i) = pe.text_layer_at(x, y, slack) {
                    let at = pe
                        .pi
                        .layers
                        .get(i)
                        .and_then(|l| l.text.as_ref())
                        .map(|t| t.at);
                    if let Some(at) = at {
                        pe.edit_text(i);
                        pe.text_drag = Some(((x, y), at));
                    }
                }
            }
            if dragged && !pe.bitmap_locked(Lock::Position) {
                if let Some(((px0, py0), at)) = pe.text_drag {
                    let (dx, dy) = (x - px0, y - py0);
                    if dx.abs() + dy.abs() > 0.5 {
                        pe.change_text(|t| t.at = (at.0 + dx, at.1 + dy));
                    }
                }
                response.ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            } else if pe.text_layer_at(x, y, slack).is_some() {
                response.ctx.set_cursor_icon(egui::CursorIcon::Move);
            } else {
                response.ctx.set_cursor_icon(egui::CursorIcon::Text);
            }
            if clicked && pe.text_drag.is_none() && inside {
                pe.start_text(x, y);
            } else if clicked {
                if let Some(e) = pe.text_edit.as_mut() {
                    e.focus = true;
                }
            }
            if stopped || clicked {
                pe.text_drag = None;
            }
            return;
        }
        // Alt+click sets the source of the clone and heal brushes.
        if matches!(tool, PixelTool::Clone | PixelTool::Heal) && mods.alt {
            if clicked || started {
                pe.clone_src = Some((x, y));
                pe.clone_offset = None;
                self.status = tr("pixel.status.source_set");
            }
            return;
        }
        // Painting a mask: the brush and the eraser only.
        if pe.target != MaskTarget::Pixels
            && (tool.is_brush()
                || matches!(
                    tool,
                    PixelTool::Fill
                        | PixelTool::Gradient
                        | PixelTool::Move
                        | PixelTool::Shape
                        | PixelTool::Sprayer
                        | PixelTool::LayerFade
                        | PixelTool::ColorToClear
                )
                || tool.is_liquify())
        {
            if !matches!(tool, PixelTool::Brush | PixelTool::Eraser) {
                if started || clicked {
                    self.status = tr("pixel.status.mask_tools");
                }
                return;
            }
            if pe.target == MaskTarget::LayerMask
                && (pe.pi.active_lock_box()
                    || pe.bitmap_locked(Lock::Pixels)
                    || pe.bitmap_locked(Lock::Transparency))
            {
                if started || clicked {
                    self.status = tr("pixel.status.layer_locked");
                }
                return;
            }
            if started || (clicked && pe.mask_stroke.is_none()) {
                let value = match (pe.target, tool) {
                    (MaskTarget::QuickMask, PixelTool::Brush) => 255,
                    (MaskTarget::QuickMask, _) => 0,
                    (_, PixelTool::Brush) => 0,
                    _ => 255,
                };
                pe.step();
                let Some(m) = pe.target_mask() else {
                    return;
                };
                pe.mask_stroke = Some(MaskStroke::new(pe.opts, m, value));
                let b = pe.mask_to(start.0, start.1);
                pe.mark(b);
                if start != (x, y) {
                    let b = pe.mask_to(x, y);
                    pe.mark(b);
                }
                if clicked {
                    pe.mask_stroke = None;
                }
            } else if dragged {
                let b = pe.mask_to(x, y);
                pe.mark(b);
            }
            if stopped {
                pe.mask_stroke = None;
                pe.view.borrow_mut().sel_changed = true;
            }
            return;
        }
        // A locked layer keeps its pixels: only the selections and the
        // eyedropper work on it.
        let paints = tool.is_brush()
            || tool == PixelTool::Light
            || matches!(
                tool,
                PixelTool::Fill
                    | PixelTool::Gradient
                    | PixelTool::Move
                    | PixelTool::Warp
                    | PixelTool::Shape
                    | PixelTool::Remove
                    | PixelTool::Sprayer
                    | PixelTool::LayerFade
                    | PixelTool::ColorToClear
            )
            || tool.is_liquify();
        let transparency_locked = pe.bitmap_locked(Lock::Transparency);
        let picture_locked = paints
            && (pe.bitmap_locked(Lock::Pixels)
                || (tool == PixelTool::Move && pe.bitmap_geometry_locked())
                || (transparency_locked
                    && matches!(
                        tool,
                        PixelTool::Eraser
                            | PixelTool::Shape
                            | PixelTool::LayerFade
                            | PixelTool::ColorToClear
                    )));
        let stand_alone_shape = tool == PixelTool::Shape && pe.bitmap_canvas.is_some();
        let active_locked = if stand_alone_shape {
            pe.pi.active_lock_box() || transparency_locked
        } else {
            pe.pi.active_locked()
        };
        // Locked strokes first preserve alpha in mark_paint. Rasterizing
        // here would discard the text even when no pixel can change.
        let rasterize_on_dab = transparency_locked
            && (tool.is_brush() || tool == PixelTool::Sprayer || tool.is_liquify());
        if paints
            && !stand_alone_shape
            && !rasterize_on_dab
            && tool != PixelTool::Move
            && (started || clicked || brush_press.is_some())
            && pe.active_text().is_some()
            && !active_locked
            && !picture_locked
        {
            pe.remember();
            let i = pe.pi.active;
            if let Some(l) = pe.pi.layers.get_mut(i) {
                l.text = None;
            }
            self.status = tr("pixel.status.text_to_pixels");
        }
        if paints && (active_locked || picture_locked) {
            if started || clicked || brush_press.is_some() {
                // An adjustment layer has no pixels to paint: say so,
                // rather than that it is locked (#4264).
                self.status = if picture_locked || pe.pi.active_lock_box() || stand_alone_shape {
                    tr("pixel.status.layer_locked")
                } else {
                    tr("pixel.status.adjust_layer")
                };
            }
            return;
        }
        if tool == PixelTool::Warp {
            let pressed =
                response.contains_pointer() && response.ctx.input(|i| i.pointer.primary_pressed());
            if pe.warp.is_none() && (pressed || started || clicked) {
                pe.start_warp();
            }
            // The nearest point within a few screen points of the press is
            // taken, where the button went down rather than where the drag
            // was first noticed, so a quick drag still takes it (#4116).
            let grab = crate::pixel_warp::GRAB_RADIUS / screen_per_px.max(1e-6);
            if let Some(w) = pe.warp.as_mut() {
                // Puppet: a press away from every pin sticks a new one;
                // Alt or a right click takes a pin out (#4804).
                let remove = w.puppet
                    && (response.secondary_clicked() || (pressed && mods.alt));
                if remove {
                    if w.remove_pin(x, y, grab) {
                        pe.refresh_warp();
                    }
                    return;
                }
                if pressed {
                    if !w.take(x, y, grab) && w.puppet {
                        w.add_pin(x, y);
                    }
                } else if dragged {
                    w.drag_to(x, y);
                }
                let cursor = if w.drag.is_some() && dragged {
                    Some(egui::CursorIcon::Grabbing)
                } else if w.pick(x, y, grab).is_some() {
                    Some(egui::CursorIcon::Grab)
                } else {
                    None
                };
                if let Some(c) = cursor {
                    response.ctx.set_cursor_icon(c);
                }
            }
            if stopped {
                if let Some(w) = pe.warp.as_mut() {
                    w.drag = None;
                }
                pe.refresh_warp();
            }
            return;
        }
        if tool == PixelTool::Move {
            if pe.expand_canvas_on_move {
                bitmap_move_input(
                    pe,
                    response,
                    (x, y),
                    mods,
                    screen_per_px,
                    self.bitmap_show_transform_controls,
                );
            } else {
                move_input(pe, response, x, y, mods, screen_per_px);
            }
            return;
        }
        if tool == PixelTool::Light {
            use crate::pixel_light::LightEvent;
            let ev = if started || (clicked && !dragged) {
                Some(if started {
                    LightEvent::Press
                } else {
                    LightEvent::Click
                })
            } else if dragged {
                Some(LightEvent::Drag)
            } else {
                None
            };
            if let Some(ev) = ev {
                pe.light_input(x, y, ev, mods.alt);
            }
            if stopped {
                pe.light_input(x, y, LightEvent::Release, mods.alt);
            }
            return;
        }
        if tool == PixelTool::Remove {
            if started || (clicked && pe.remove.is_none()) {
                let (w, h) = pe.pi.img.dimensions();
                let m = image::GrayImage::from_pixel(w, h, image::Luma([255]));
                pe.mask_stroke = Some(MaskStroke::new(pe.opts, &m, 0));
                pe.remove = Some(m);
            }
            if started || dragged || clicked {
                let b = pe.mask_to(x, y);
                pe.mark(b);
            }
            if stopped || clicked {
                pe.mask_stroke = None;
                if let Some(m) = pe.remove.take() {
                    let grow_by = pe.opts.remove_grow.max(0.0).round() as u32;
                    pe.apply(false, |pi| pixel_edit::remove_painted(pi, &m, grow_by));
                }
                pe.view.borrow_mut().sel_changed = true;
            }
            return;
        }
        // The mask brush paints the selection itself.
        if tool == PixelTool::MaskBrush {
            let take = mods.alt || mods.command || mods.ctrl || mode == SelectMode::Subtract;
            if started || (clicked && pe.mask_stroke.is_none()) {
                pe.step();
                let (w, h) = pe.pi.img.dimensions();
                if mode == SelectMode::Replace && !mods.shift && pe.pi.sel.is_some() && started {
                    // A new stroke in Normal starts a new selection.
                    pe.pi.sel = Some(image::GrayImage::new(w, h));
                }
                let m = pe.pi.sel.get_or_insert_with(|| image::GrayImage::new(w, h));
                pe.mask_stroke = Some(MaskStroke::new(pe.opts, m, if take { 0 } else { 255 }));
            }
            if started || dragged || clicked {
                if let (Some(ms), Some(m)) = (pe.mask_stroke.as_mut(), pe.pi.sel.as_mut()) {
                    ms.to(m, None, x, y);
                }
                pe.view.borrow_mut().sel_changed = true;
            }
            if stopped || clicked {
                pe.mask_stroke = None;
                pe.view.borrow_mut().sel_changed = true;
            }
            return;
        }
        if tool == PixelTool::Sprayer {
            if started || (clicked && pe.spray.is_none()) {
                pe.step();
                let mut sp = crate::pixel_spray::Spray::new(pe.opts);
                let b = sp.to(&mut pe.pi, start.0, start.1);
                pe.mark_paint(b, &mut self.status);
                if start != (x, y) {
                    let b = sp.to(&mut pe.pi, x, y);
                    pe.mark_paint(b, &mut self.status);
                }
                pe.spray = (!clicked).then_some(sp);
            } else if dragged {
                let pe = &mut **pe;
                let b = match pe.spray.as_mut() {
                    Some(sp) => sp.to(&mut pe.pi, x, y),
                    None => None,
                };
                pe.mark_paint(b, &mut self.status);
            }
            if stopped {
                pe.spray = None;
            }
            return;
        }
        if let Some(lmode) = tool.liquify_mode(pe.opts.liquify, mods.alt) {
            if started || (clicked && pe.liquify.is_none()) {
                pe.step();
                let mut lq = crate::pixel_liquify::Liquify::new(lmode, pe.opts, &pe.pi);
                let b = lq.to(&mut pe.pi, x, y);
                pe.mark_paint(b, &mut self.status);
                pe.liquify = (!clicked).then_some(lq);
            } else if dragged {
                let pe = &mut **pe;
                let b = match pe.liquify.as_mut() {
                    Some(lq) => lq.to(&mut pe.pi, x, y),
                    None => None,
                };
                pe.mark_paint(b, &mut self.status);
            }
            if stopped {
                pe.liquify = None;
            }
            return;
        }
        if tool.is_brush() {
            let started = if canvas_brush {
                brush_press.is_some() || (started && pe.stroke.is_none())
            } else {
                started
            };
            let dragged = dragged || brush_released;
            let stopped = stopped || brush_ended;
            if started || (clicked && pe.stroke.is_none()) {
                let offset = if matches!(tool, PixelTool::Clone | PixelTool::Heal) {
                    match (pe.clone_offset, pe.clone_src) {
                        (Some(o), _) => o,
                        (None, Some(src)) => {
                            let (x, y) = start;
                            let o = (src.0 - x, src.1 - y);
                            pe.clone_offset = Some(o);
                            o
                        }
                        (None, None) => {
                            self.status = tr("pixel.status.need_source");
                            return;
                        }
                    }
                } else {
                    (0.0, 0.0)
                };
                pe.step();
                let mut s = Stroke::new(tool, pe.opts, &pe.pi, offset);
                if matches!(tool, PixelTool::Clone | PixelTool::Heal) {
                    // The source turned, scaled and mirrored, from the
                    // layer or what is seen (#4394).
                    let o = pe.opts;
                    let src = pe.clone_src.unwrap_or((x + offset.0, y + offset.1));
                    let anchor = if o.clone_aligned {
                        (src.0 - offset.0, src.1 - offset.1)
                    } else {
                        start
                    };
                    let xform = pixel_edit::CloneXform {
                        anchor,
                        src,
                        angle: o.clone_angle,
                        scale: o.clone_scale,
                        flip_h: o.clone_flip_h,
                        flip_v: o.clone_flip_v,
                    };
                    let sample = match o.clone_sample {
                        pixel_edit::CloneSample::Layer => None,
                        pixel_edit::CloneSample::Below => {
                            Some(std::rc::Rc::new(pe.pi.composite_below()))
                        }
                        pixel_edit::CloneSample::All => Some(std::rc::Rc::new(pe.pi.composite())),
                    };
                    s = s.with_clone(xform, sample);
                }
                if tool == PixelTool::Restore {
                    s = s.with_original(pe.original.clone());
                }
                if pe.opts.surface && matches!(tool, PixelTool::Brush | PixelTool::Clone) {
                    s = s.with_surface(std::rc::Rc::new(pe.surface_map()));
                }
                let b = s.to(&mut pe.pi, start.0, start.1);
                pe.mark_paint(b, &mut self.status);
                if start != (x, y) {
                    let b = s.to(&mut pe.pi, x, y);
                    pe.mark_paint(b, &mut self.status);
                }
                pe.stroke = Some(s);
                if clicked {
                    pe.stroke = None;
                }
            } else if dragged {
                let pe = &mut **pe;
                let b = match pe.stroke.as_mut() {
                    Some(s) => s.to(&mut pe.pi, x, y),
                    None => None,
                };
                pe.mark_paint(b, &mut self.status);
            }
            if stopped {
                pe.stroke = None;
            }
            return;
        }
        match tool {
            PixelTool::RectSelect | PixelTool::EllipseSelect
                if clicked && pe.opts.sel_fixed && inside =>
            {
                // A box of the width and height chosen, from the click.
                let (fw, fh) = pe.opts.sel_size;
                pe.drag_from = Some((x, y));
                pe.drag_to = Some((x + fw.max(1.0), y + fh.max(1.0)));
                pixel_release(pe, mods);
            }
            PixelTool::RectSelect
            | PixelTool::EllipseSelect
            | PixelTool::Gradient
            | PixelTool::Shape
            | PixelTool::BandMask
            | PixelTool::LayerFade => {
                if started {
                    pe.drag_from = Some(start);
                    pe.drag_to = Some((x, y));
                } else if dragged {
                    pe.drag_to = Some((x, y));
                } else if clicked && tool.is_selection() && mode == SelectMode::Replace {
                    // A click with no drag: nothing selected.
                    if pe.pi.sel.is_some() {
                        pe.set_selection(None);
                    }
                }
                if stopped {
                    pe.drag_to = Some((x, y));
                    pixel_release(pe, mods);
                }
            }
            PixelTool::FreehandMask => {
                // Clicks set corners, drags draw freehand; a double
                // click, or a click on the first corner, closes it.
                let near_first = pe
                    .lasso
                    .first()
                    .is_some_and(|f| (f.0 - x).hypot(f.1 - y) * screen_per_px.max(1e-6) <= 8.0);
                if response.double_clicked() || (clicked && near_first && pe.lasso.len() > 2) {
                    close_freehand(pe, mode);
                } else if clicked
                    || started
                    || (dragged
                        && pe
                            .lasso
                            .last()
                            .is_none_or(|l| (l.0 - x).abs() + (l.1 - y).abs() > 1.0))
                {
                    pe.lasso.push((x, y));
                }
            }
            PixelTool::PenMask => {
                // A press sets a point, a drag from it pulls its handles
                // (Alt the one going on only); a double click, or a
                // press on the first point, closes it.
                let spp = screen_per_px.max(1e-6);
                let near = |p: (f32, f32), r: f32| (p.0 - x).hypot(p.1 - y) * spp <= r;
                let pressed = response.contains_pointer()
                    && response.ctx.input(|i| i.pointer.primary_pressed());
                if response.double_clicked() {
                    pe.pen_drag = false;
                    if pe.pen.len() > 2 {
                        close_pen(pe, mode);
                    }
                } else if pressed {
                    if pe.pen.len() > 2 && pe.pen.first().is_some_and(|f| near(f.p, 8.0)) {
                        pe.pen_drag = false;
                        close_pen(pe, mode);
                    } else if pe.pen.last().is_some_and(|l| near(l.p, 3.0)) {
                        // The second press of a double click.
                        pe.pen_drag = false;
                    } else {
                        pe.pen.push(pixel_edit::PenNode::corner((x, y)));
                        pe.pen_drag = true;
                    }
                } else if dragged && pe.pen_drag {
                    if let Some(l) = pe.pen.last_mut() {
                        l.out = (x - l.p.0, y - l.p.1);
                        if !mods.alt {
                            l.inn = (-l.out.0, -l.out.1);
                        }
                    }
                }
                if stopped || clicked {
                    pe.pen_drag = false;
                }
            }
            PixelTool::EdgeMask => {
                let reach = pe.opts.magnet_reach;
                if started {
                    let p = crate::pixel_ops::snap_to_edge(&pe.pi.img, x, y, reach);
                    pe.lasso = vec![p];
                } else if dragged
                    && pe
                        .lasso
                        .last()
                        .is_none_or(|l| (l.0 - x).abs() + (l.1 - y).abs() > 2.0)
                {
                    let p = crate::pixel_ops::snap_to_edge(&pe.pi.img, x, y, reach);
                    pe.lasso.push(p);
                }
                if stopped {
                    let mode_now = mode;
                    close_freehand(pe, mode_now);
                }
            }
            PixelTool::ColorToClear if clicked && inside => {
                let o = pe.opts;
                pe.apply(false, |pi| {
                    crate::pixel_ops::color_to_clear(pi, x as u32, y as u32, &o)
                });
            }
            PixelTool::Lasso => {
                if started {
                    pe.lasso = vec![start];
                    if start != (x, y) {
                        pe.lasso.push((x, y));
                    }
                } else if dragged
                    && pe
                        .lasso
                        .last()
                        .is_none_or(|l| (l.0 - x).abs() + (l.1 - y).abs() > 1.0)
                {
                    pe.lasso.push((x, y));
                }
                if stopped {
                    pixel_release(pe, mods);
                }
            }
            PixelTool::MagicWand if clicked && inside => {
                if let Some(m) = pixel_edit::similar_mask(
                    &pe.pi.img,
                    x as u32,
                    y as u32,
                    pe.opts.tolerance,
                    pe.opts.contiguous,
                ) {
                    pe.select_new(m, mode);
                }
            }
            PixelTool::Fill if clicked && inside => {
                let o = pe.opts;
                pe.apply(false, |pi| {
                    pixel_edit::bucket_fill(pi, x as u32, y as u32, &o)
                });
            }
            PixelTool::Eyedropper if clicked && inside => {
                if let Some(q) = pe.pi.seen_at(x as u32, y as u32) {
                    if pe.bitmap_canvas.is_some() {
                        pe.set_bitmap_foreground([q[0], q[1], q[2], 255]);
                    } else {
                        pe.opts.color = [q[0], q[1], q[2], 255];
                    }
                }
            }
            _ => {}
        }
    }

    /// The keys while a picture is edited. True when a key was taken.
    pub fn pixel_edit_keys(&mut self, ctx: &egui::Context) {
        use crate::ui::pixel_cmds::PixelCmd;
        use egui::Key;
        let cmd = Modifiers::COMMAND;
        let bitmap = self.editor == crate::app::EditorKind::Bitmap;
        if bitmap && self.print_preview.is_some() {
            return;
        }
        if bitmap && !self.deferred_keys.is_empty() {
            let keys = std::mem::take(&mut self.deferred_keys);
            ctx.input_mut(|i| i.events.extend(keys));
        }
        let pressed = |k: Key, m: Modifiers| ctx.input_mut(|i| i.consume_key(m, k));
        let pressed = |key: Key, mods: Modifiers| {
            // Shift may be needed to type a zoom key on some keyboards.
            if !bitmap || matches!(key, Key::Plus | Key::Equals | Key::Minus) {
                return pressed(key, mods);
            }
            ctx.input_mut(|i| {
                let before = i.events.len();
                i.events.retain(|event| {
                    !matches!(event, egui::Event::Key { key: k, pressed: true, modifiers, .. }
                        if *k == key && modifiers.matches_exact(mods))
                });
                i.events.len() != before
            })
        };
        let history_shortcut = || {
            if pressed(Key::Z, cmd | Modifiers::SHIFT) || pressed(Key::Y, cmd) {
                Some(PixelCmd::Redo)
            } else {
                pressed(Key::Z, cmd).then_some(PixelCmd::Undo)
            }
        };
        if bitmap {
            let save_as = pressed(Key::S, cmd | Modifiers::SHIFT);
            if save_as || pressed(Key::S, cmd) {
                self.save_showing_progress(save_as);
                return;
            }
            if pressed(Key::P, cmd) {
                if self.drawing_shown() {
                    self.print();
                }
                return;
            }
            let export_with_options = pressed(Key::E, cmd | Modifiers::SHIFT);
            if export_with_options || pressed(Key::E, cmd) {
                if self.drawing_shown() {
                    if export_with_options {
                        self.export_with_options();
                    } else {
                        self.export();
                    }
                }
                return;
            }
            if self.bitmap_free_transform_active() {
                if pressed(Key::Enter, Modifiers::NONE) {
                    self.finish_bitmap_free_transform(true);
                } else if pressed(Key::Escape, Modifiers::NONE) {
                    self.finish_bitmap_free_transform(false);
                } else if let Some(command) = history_shortcut() {
                    command.run(self);
                }
                return;
            }
            if pressed(Key::T, cmd) {
                self.begin_bitmap_free_transform();
                return;
            }
            if pressed(Key::N, cmd) {
                self.request_new_document();
                return;
            }
            if pressed(Key::O, cmd) {
                self.open_dialog();
                return;
            }
            if pressed(Key::I, cmd) {
                self.import_bitmap_pictures();
                return;
            }
            if pressed(Key::J, cmd) {
                self.open_options_page(crate::ui::dialogs::OptionsPage::General);
                return;
            }
            if pressed(Key::F9, Modifiers::NONE) {
                if self.drawing_shown() {
                    crate::ui::preview::begin(self, ctx, false);
                }
                return;
            }
            if pressed(Key::F4, cmd) {
                self.close_document();
                return;
            }
            if pressed(Key::F4, Modifiers::ALT) {
                self.request_exit();
                return;
            }
        }
        if pressed(Key::Enter, Modifiers::NONE) {
            // Enter closes a freehand outline, puts a warp under way in
            // the layer, else finishes.
            match self.pixel_edit.as_mut() {
                Some(pe) if pe.tool == PixelTool::FreehandMask && pe.lasso.len() > 2 => {
                    let mode = pe.opts.sel_mode;
                    close_freehand(pe, mode);
                }
                Some(pe) if pe.tool == PixelTool::PenMask && pe.pen.len() > 2 => {
                    let mode = pe.opts.sel_mode;
                    close_pen(pe, mode);
                }
                Some(pe) if pe.warp.is_some() => pe.apply_warp(),
                Some(pe) if pe.tool == PixelTool::Move && !pe.placement.is_identity() => {
                    pe.apply_placement(None)
                }
                _ if bitmap => self.finish_bitmap_picture(),
                _ => self.finish_pixel_edit(),
            }
            return;
        }
        // Copy, cut and paste: the windowing layer gives Ctrl+C, Ctrl+X
        // and Ctrl+V as copy, cut and paste events (a paste event only
        // while the system clipboard holds text), not key presses.
        let (copy_ev, cut_ev, paste_text) =
            ctx.input(|i| crate::interaction::clipboard_events(&i.events));
        let seen = &mut self.paste_seen;
        let paste_bare =
            ctx.input(|i| crate::interaction::paste_without_text(&i.events, seen).is_some());
        if pressed(Key::C, cmd) || copy_ev {
            self.pixel_copy(false);
            return;
        }
        if pressed(Key::X, cmd) || cut_ev {
            self.pixel_copy(true);
            return;
        }
        if pressed(Key::V, cmd) || paste_text.is_some() || paste_bare {
            #[cfg(target_arch = "wasm32")]
            if bitmap && crate::clipboard::handed_awaited() {
                return;
            }
            self.pixel_paste();
            return;
        }
        // The zoom of the image window.
        if pressed(Key::R, cmd | Modifiers::SHIFT) {
            PixelCmd::TurnLeft.run(self);
            return;
        }
        if pressed(Key::R, cmd) {
            PixelCmd::TurnRight.run(self);
            return;
        }
        // The adjustments with keys of their own.
        for (k, m, id) in crate::ui::pixel_mode::ADJUST_KEYS {
            let m = if m { cmd | Modifiers::SHIFT } else { cmd };
            if pressed(k, m) {
                if bitmap {
                    crate::ui::bitmap_workspace::open_effect(self, id);
                } else {
                    crate::ui::pixel_mode::open_effect(self, id);
                }
                return;
            }
        }
        for (keys, c) in [
            (&[Key::Plus, Key::Equals][..], PixelCmd::ZoomIn),
            (&[Key::Minus][..], PixelCmd::ZoomOut),
            (&[Key::Num0][..], PixelCmd::ZoomFit),
            (&[Key::Num1][..], PixelCmd::Zoom100),
        ] {
            if keys.iter().any(|k| pressed(*k, cmd)) {
                c.run(self);
                return;
            }
        }
        if let Some(command) = bitmap.then(history_shortcut).flatten() {
            command.run(self);
            return;
        }
        if self.bitmap_object_mode() {
            if pressed(Key::A, cmd) {
                PixelCmd::SelectAll.run(self);
                return;
            }
            if pressed(Key::D, cmd) || pressed(Key::Escape, Modifiers::NONE) {
                PixelCmd::SelectNone.run(self);
                self.set_bitmap_pixel_tool(PixelTool::Move);
                return;
            }
            if pressed(Key::Delete, Modifiers::NONE) || pressed(Key::Backspace, Modifiers::NONE) {
                PixelCmd::Delete.run(self);
                return;
            }
        }
        if bitmap && pressed(Key::F6, Modifiers::SHIFT) {
            self.choose_bitmap_shape(self.bitmap_shape_options().kind.next());
            return;
        }
        let Some(pe) = self.pixel_edit.as_mut() else {
            return;
        };
        if bitmap && pressed(Key::X, Modifiers::NONE) {
            pe.swap_bitmap_colors();
            return;
        }
        if bitmap && pressed(Key::D, Modifiers::NONE) {
            pe.reset_bitmap_colors();
            return;
        }
        if pressed(Key::Escape, Modifiers::NONE) {
            // Esc leaves a warp off first, then drops the selection, then
            // ends the editing (an outline being clicked goes first).
            if !pe.lasso.is_empty() || !pe.pen.is_empty() {
                pe.lasso.clear();
                pe.pen.clear();
                pe.pen_drag = false;
            } else if pe.tool == PixelTool::Move && !pe.placement.is_identity() {
                pe.placement = Default::default();
                pe.move_drag = None;
                pe.sync_place_preview();
            } else if pe.warp.is_some() {
                pe.cancel_warp();
            } else if pe.pi.sel.is_some() {
                pe.set_selection(None);
            } else {
                if bitmap {
                    self.finish_bitmap_picture();
                } else {
                    self.finish_pixel_edit();
                }
            }
            return;
        }
        if !bitmap && (pressed(Key::Z, cmd | Modifiers::SHIFT) || pressed(Key::Y, cmd)) {
            pe.redo();
        } else if !bitmap && pressed(Key::Z, cmd) {
            pe.undo();
        } else if pressed(Key::A, cmd) {
            pe.set_selection(None);
            let (w, h) = pe.pi.img.dimensions();
            pe.pi.sel = Some(image::GrayImage::from_pixel(w, h, image::Luma([255])));
        } else if pressed(Key::D, cmd) {
            pe.set_selection(None);
        } else if pressed(Key::I, cmd | Modifiers::SHIFT) {
            let (w, h) = pe.pi.img.dimensions();
            let inv = pixel_edit::invert(pe.pi.sel.as_ref(), w, h);
            pe.set_selection(Some(inv));
        } else if !pe.pen.is_empty() && pressed(Key::Backspace, Modifiers::NONE) {
            // Backspace takes the pen outline's last point back.
            pe.pen.pop();
            pe.pen_drag = false;
        } else if pressed(Key::Delete, Modifiers::NONE) || pressed(Key::Backspace, Modifiers::NONE)
        {
            pe.apply(false, pixel_edit::clear_selection);
        } else if pressed(Key::Q, Modifiers::SHIFT) {
            let on = pe.target != MaskTarget::QuickMask;
            pe.set_quick_mask(on);
        } else if pressed(Key::OpenBracket, Modifiers::NONE) {
            pe.opts.size = (pe.opts.size / 1.2).max(1.0);
        } else if pressed(Key::CloseBracket, Modifiers::NONE) {
            pe.opts.size = (pe.opts.size * 1.2).min(2000.0);
        } else {
            for (t, k, shift) in crate::ui::pixel_mode::SHORTCUTS {
                let (k, shift) = if bitmap {
                    bitmap_tool_key(t, k, shift)
                } else {
                    (k, shift)
                };
                let m = if shift {
                    Modifiers::SHIFT
                } else {
                    Modifiers::NONE
                };
                if pressed(k, m) {
                    self.choose_bitmap_tool(t);
                    break;
                }
            }
        }
    }
}

/// Keep the standalone editor's plain D and X available for the colour pair.
pub(crate) fn bitmap_tool_key(tool: PixelTool, key: egui::Key, shift: bool) -> (egui::Key, bool) {
    match tool {
        PixelTool::Warp => (egui::Key::D, true),
        PixelTool::Eraser => (egui::Key::E, true),
        _ => (key, shift),
    }
}

/// The Move tool's box round what it moves and its resize handles.
fn draw_move_box(
    pe: &PixelEdit,
    painter: &egui::Painter,
    map: &dyn Fn(f32, f32) -> egui::Pos2,
    show_controls: bool,
) {
    if pe.expand_canvas_on_move
        && (!pe.shows_move_handles(show_controls) || pe.bitmap_geometry_locked() || pe.pi.active_locked())
    {
        return;
    }
    let b = pe.move_drag.map(|d| d.b).unwrap_or_else(|| pe.move_box());
    draw_transform_box(
        painter,
        map,
        b,
        &pe.placement,
        !pe.expand_canvas_on_move,
    );
}

pub(crate) fn draw_transform_box(
    painter: &egui::Painter,
    map: &dyn Fn(f32, f32) -> egui::Pos2,
    b: Dirty,
    p: &crate::pixel_ops::Placement,
    show_rotation_knob: bool,
) {
    use crate::pixel_ops;
    if b[0] >= b[2] || b[1] >= b[3] {
        return;
    }
    let to_screen = |q: (f32, f32)| map(q.0, q.1);
    let blue = egui::Color32::from_rgb(0x1E, 0x7C, 0xE8);
    let corners = pixel_ops::placed_corners(b, p).map(to_screen);
    let mut ring = corners.to_vec();
    ring.push(corners[0]);
    painter.add(egui::Shape::line(
        ring.clone(),
        egui::Stroke::new(3.0, egui::Color32::from_white_alpha(160)),
    ));
    painter.add(egui::Shape::line(ring, egui::Stroke::new(1.0, blue)));
    if show_rotation_knob {
        let spp = map(0.0, 0.0).distance(map(1.0, 0.0)).max(1e-6);
        let (knob, top) = pixel_ops::rotate_handle(b, p, BOX_KNOB / spp);
        let (knob, top) = (to_screen(knob), to_screen(top));
        painter.line_segment([top, knob], egui::Stroke::new(1.0, blue));
        painter.circle(
            knob,
            4.5,
            egui::Color32::WHITE,
            egui::Stroke::new(1.2, blue),
        );
    }
    for (_, q) in pixel_ops::scale_handles(b, p) {
        painter.rect(
            egui::Rect::from_center_size(to_screen(q), egui::vec2(7.0, 7.0)),
            0.0,
            egui::Color32::WHITE,
            egui::Stroke::new(1.2, blue),
            egui::StrokeKind::Middle,
        );
    }
}

/// The Move tool: a box with handles round the selected pixels (the
/// layer's pixels that are not clear with nothing selected). A drag inside
/// it, or anywhere away from its handles, moves them; the corners and the
/// middles of the sides scale (a corner keeps the width to the height
/// while Keep ratio is on, Shift the other way); the round handle above
/// it, or just outside a corner, turns (Shift in steps of 15 degrees).
/// The pixels follow the drag and go into the layer on release, one undo
/// step (#4261, #4263).
fn move_input(
    pe: &mut PixelEdit,
    response: &Response,
    x: f32,
    y: f32,
    mods: Modifiers,
    screen_per_px: f32,
) {
    use crate::pixel_ops::{self, BoxHandle};
    let spp = screen_per_px.max(1e-6);
    let (grab, knob) = (BOX_GRAB / spp, BOX_KNOB / spp);
    let pressed =
        response.contains_pointer() && response.ctx.input(|i| i.pointer.primary_pressed());
    let dragged = response.dragged_by(PointerButton::Primary);
    let released = response.drag_stopped_by(PointerButton::Primary)
        || response.clicked_by(PointerButton::Primary)
        || (pe.move_drag.is_some() && !response.ctx.input(|i| i.pointer.primary_down()));
    let b = pe.move_drag.map(|d| d.b).unwrap_or_else(|| pe.move_box());
    let hover = pe
        .move_drag
        .map(|d| d.handle)
        .unwrap_or_else(|| pixel_ops::box_hit(b, &pe.placement, x, y, grab, knob));
    response.ctx.set_cursor_icon(match hover {
        BoxHandle::Move => egui::CursorIcon::Move,
        BoxHandle::Rotate => egui::CursorIcon::Alias,
        BoxHandle::RotateCorner(..) => egui::CursorIcon::Alias,
        BoxHandle::Scale(ix, iy) => {
            // The handle's direction once the box is turned.
            let a = (iy as f32).atan2(ix as f32) + pe.placement.angle.to_radians();
            let k = ((a.to_degrees().rem_euclid(180.0) + 22.5) / 45.0) as i32 % 4;
            match k {
                0 => egui::CursorIcon::ResizeHorizontal,
                1 => egui::CursorIcon::ResizeNwSe,
                2 => egui::CursorIcon::ResizeVertical,
                _ => egui::CursorIcon::ResizeNeSw,
            }
        }
    });
    if pressed && pe.move_drag.is_none() {
        pe.move_drag = Some(MoveDrag {
            handle: hover,
            from: (x, y),
            start: pe.placement,
            b,
        });
    } else if dragged {
        if let Some(d) = pe.move_drag {
            let lock = response
                .ctx
                .data(|m| m.get_temp::<bool>(egui::Id::new("pixel_place_lock")))
                .unwrap_or(true);
            pe.placement = pixel_ops::drag_box(
                d.b,
                &d.start,
                d.handle,
                d.from,
                (x, y),
                lock != mods.shift,
                mods.shift,
            );
        }
    }
    if released {
        if let Some(d) = pe.move_drag.take() {
            if pe.placement != d.start {
                pe.apply_placement(Some(d.b));
                return;
            }
        }
    }
    sync_move_drag_preview(pe, response);
}

fn sync_move_drag_preview(pe: &mut PixelEdit, response: &Response) {
    // While the box is dragged on a big picture, the preview is made
    // again only once the time it took has passed twice over; the box
    // follows the pointer meanwhile (#4427: a tablet froze on every move).
    if pe.move_drag.is_some() {
        let since = pe.placed_at.map(|t| t.elapsed().as_secs_f64());
        let cost = pe.place_cost + pe.view.borrow().upload_cost;
        if let Some(wait) = place_wait(cost, since) {
            response
                .ctx
                .request_repaint_after(std::time::Duration::from_secs_f64(wait));
            return;
        }
    }
    pe.sync_place_preview();
}

/// Move, scale, or rotate a selection on the standalone bitmap canvas.
fn bitmap_move_input(
    pe: &mut PixelEdit,
    response: &Response,
    (x, y): (f32, f32),
    mods: Modifiers,
    screen_per_px: f32,
    show_controls: bool,
) {
    use crate::pixel_ops::{self, BoxHandle};
    let spp = screen_per_px.max(1e-6);
    let grab = BOX_GRAB / spp;
    let pressed =
        response.contains_pointer() && response.ctx.input(|i| i.pointer.primary_pressed());
    let dragged = response.dragged_by(PointerButton::Primary);
    let stopped = response.drag_stopped_by(PointerButton::Primary);
    let released = stopped
        || response.clicked_by(PointerButton::Primary)
        || (pe.move_drag.is_some() && !response.ctx.input(|i| i.pointer.primary_down()));
    let mut b = pe.move_drag.map(|d| d.b).unwrap_or_else(|| pe.move_box());
    let hit = |pe: &PixelEdit, b| {
        if !pe.shows_move_handles(show_controls) {
            return Some(BoxHandle::Move);
        }
        pixel_ops::bitmap_box_hit(b, &pe.placement, (x, y), grab)
    };
    let over_handle = |pe: &PixelEdit, b| {
        matches!(
            hit(pe, b),
            Some(BoxHandle::Scale(..) | BoxHandle::Rotate | BoxHandle::RotateCorner(..))
        )
    };
    let start = pressed && pe.move_drag.is_none();
    let pick_layer = start && pe.pi.sel.is_none() && !pe.bitmap_free_transform && !over_handle(pe, b);
    if pick_layer {
        if let Some(layer) = pe.pixel_layer_at(x, y) {
            if layer != pe.pi.active {
                pe.pi.set_active(layer);
                pe.bump();
                pe.view.borrow_mut().full = true;
                b = pe.move_box();
            }
            pe.move_selected = true;
        }
    }
    if let Some((start, current)) = pe.move_marquee.as_mut() {
        if dragged {
            current.0 = x;
            current.1 = y;
        }
        if released {
            let (start, current) = (*start, *current);
            pe.move_marquee = None;
            pe.finish_move_marquee(start, current);
        } else {
            response.ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        return;
    }
    if start && !pe.bitmap_free_transform && !over_handle(pe, b) {
        let outside = b[0] >= b[2]
            || b[1] >= b[3]
            || x < b[0] as f32
            || x > b[2] as f32
            || y < b[1] as f32
            || y > b[3] as f32;
        if outside && pe.pi.sel.is_some() {
            return;
        }
        if outside && pe.pixel_layer_at(x, y).is_none() {
            pe.move_marquee = Some(((x, y), (x, y)));
            response.ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
            return;
        }
    }
    if b[0] >= b[2] || b[1] >= b[3] {
        pe.move_drag = None;
        pe.placement = Default::default();
        pe.preview = None;
        pe.placed_for = None;
        response.ctx.set_cursor_icon(egui::CursorIcon::Default);
        return;
    }
    let hover = pe.move_drag.map_or_else(|| hit(pe, b), |drag| Some(drag.handle));
    let Some(hover) = hover else {
        response.ctx.set_cursor_icon(egui::CursorIcon::Default);
        return;
    };
    if pressed && pe.move_drag.is_none() {
        pe.move_drag = Some(MoveDrag {
            handle: hover,
            from: (x, y),
            start: pe.placement,
            b,
        });
    } else if dragged || stopped {
        if let Some(d) = pe.move_drag {
            let lock = response
                .ctx
                .data(|m| m.get_temp::<bool>(egui::Id::new("pixel_place_lock")))
                .unwrap_or(true);
            pe.placement = pixel_ops::drag_box(
                d.b,
                &d.start,
                d.handle,
                d.from,
                (x, y),
                lock != mods.shift,
                mods.shift,
            );
        }
    }
    show_bitmap_transform_cursor(
        &response.ctx,
        Some(hover),
        &pe.placement,
        Some(pe.img_to_page),
        response.interact_pointer_pos().or_else(|| response.hover_pos()),
    );
    if released && pe.finish_move_drag() {
        return;
    }
    sync_move_drag_preview(pe, response);
}

pub(crate) fn show_bitmap_transform_cursor(
    ctx: &egui::Context,
    handle: Option<crate::pixel_ops::BoxHandle>,
    placement: &crate::pixel_ops::Placement,
    image_to_page: Option<Affine>,
    pointer: Option<egui::Pos2>,
) {
    use crate::pixel_ops::BoxHandle;
    use crate::ui::cursors::{self, ToolCursor};
    let cursor = match handle {
        Some(BoxHandle::RotateCorner(x, y)) => crate::bitmap_transform::bitmap_corner_cursor(
            x,
            y,
            placement.angle.to_radians(),
            image_to_page,
        ),
        Some(handle) => ToolCursor::System(move_handle_cursor(handle, placement, image_to_page)),
        None => ToolCursor::System(egui::CursorIcon::Default),
    };
    cursors::show(ctx, cursor, pointer);
}

fn move_handle_cursor(
    handle: crate::pixel_ops::BoxHandle,
    placement: &crate::pixel_ops::Placement,
    image_to_page: Option<Affine>,
) -> egui::CursorIcon {
    use crate::pixel_ops::BoxHandle;
    match handle {
        BoxHandle::Move => egui::CursorIcon::Move,
        BoxHandle::Rotate | BoxHandle::RotateCorner(..) => egui::CursorIcon::Alias,
        BoxHandle::Scale(ix, iy) => {
            let angle = (iy as f32).atan2(ix as f32) + placement.angle.to_radians();
            let screen_angle = image_to_page.map_or(angle, |map| {
                // Use the draw mapping's linear part. Screen and page Y point in opposite directions.
                let (dy, dx) = f64::from(angle).sin_cos();
                let [xx, yx, xy, yy, ..] = map.as_coeffs();
                let page_x = xx * dx + xy * dy;
                let page_y = yx * dx + yy * dy;
                (-page_y).atan2(page_x) as f32
            });
            let k = ((screen_angle.to_degrees().rem_euclid(180.0) + 22.5) / 45.0) as i32 % 4;
            match k {
                0 => egui::CursorIcon::ResizeHorizontal,
                1 => egui::CursorIcon::ResizeNwSe,
                2 => egui::CursorIcon::ResizeVertical,
                _ => egui::CursorIcon::ResizeNeSw,
            }
        }
    }
}

/// How long a drag of the Move tool's box waits before its preview is
/// made again, given what the last one cost and the time since it was
/// made (seconds); `None` when it is due. A quick one is always due.
pub(crate) fn place_wait(cost: f64, since: Option<f64>) -> Option<f64> {
    const QUICK: f64 = 0.012;
    let since = since?;
    if cost < QUICK || !cost.is_finite() {
        return None;
    }
    let wait = (cost * 2.0).min(1.0) - since;
    (wait > 0.0).then_some(wait)
}

/// How a new selection joins the one there is: Shift adds, Ctrl takes
/// away, Shift and Ctrl keep where only one is; else the mode chosen on
/// the property bar.
pub fn select_mode(chosen: SelectMode, mods: Modifiers) -> SelectMode {
    let ctrl = mods.command || mods.ctrl;
    match (mods.shift, ctrl) {
        (true, true) => SelectMode::Xor,
        (true, false) => SelectMode::Add,
        (false, true) => SelectMode::Subtract,
        _ => chosen,
    }
}

/// Close the outline of clicked corners into a selection.
pub fn close_freehand(pe: &mut PixelEdit, mode: SelectMode) {
    let pts = std::mem::take(&mut pe.lasso);
    let (w, h) = pe.pi.img.dimensions();
    if let Some(m) = pixel_edit::lasso_mask(w, h, &pts) {
        pe.select_new(m, mode);
    }
}

/// Close the pen outline into a selection.
pub fn close_pen(pe: &mut PixelEdit, mode: SelectMode) {
    let nodes = std::mem::take(&mut pe.pen);
    pe.pen_drag = false;
    let (w, h) = pe.pi.img.dimensions();
    if let Some(m) = pixel_edit::lasso_mask(w, h, &pixel_edit::pen_polygon(&nodes, true)) {
        pe.select_new(m, mode);
    }
}

/// The end of a drag of a selection tool or the gradient.
pub(crate) fn pixel_release(pe: &mut PixelEdit, mods: Modifiers) {
    let mode = select_mode(pe.opts.sel_mode, mods);
    let (w, h) = pe.pi.img.dimensions();
    let (from, to) = (pe.drag_from.take(), pe.drag_to.take());
    let lasso = std::mem::take(&mut pe.lasso);
    match pe.tool {
        PixelTool::RectSelect | PixelTool::EllipseSelect => {
            let (Some(a), Some(b)) = (from, to) else {
                return;
            };
            if (a.0 - b.0).abs() < 1.0 || (a.1 - b.1).abs() < 1.0 {
                return;
            }
            let m = if pe.tool == PixelTool::RectSelect {
                pixel_edit::rect_mask(w, h, a, b)
            } else {
                pixel_edit::ellipse_mask(w, h, a, b)
            };
            if let Some(m) = m {
                pe.select_new(m, mode);
            }
        }
        PixelTool::Lasso => {
            if let Some(m) = pixel_edit::lasso_mask(w, h, &lasso) {
                pe.select_new(m, mode);
            }
        }
        PixelTool::Gradient => {
            let (Some(a), Some(b)) = (from, to) else {
                return;
            };
            if (a.0 - b.0).abs() + (a.1 - b.1).abs() < 1.0 {
                return;
            }
            let o = pe.opts;
            pe.apply(false, |pi| pixel_edit::gradient(pi, a, b, &o));
        }
        PixelTool::LayerFade => {
            let (Some(a), Some(b)) = (from, to) else {
                return;
            };
            let o = pe.opts;
            pe.apply(false, |pi| crate::pixel_ops::layer_fade(pi, a, b, &o));
        }
        PixelTool::BandMask => {
            let (Some(a), Some(b)) = (from, to) else {
                return;
            };
            if let Some(m) = crate::pixel_ops::band_mask(w, h, a, b, pe.opts.band_soft) {
                pe.select_new(m, mode);
            }
        }
        PixelTool::Shape => {
            let (Some(a), Some(b)) = (from, to) else {
                return;
            };
            if (a.0 - b.0).abs() + (a.1 - b.1).abs() < 1.0 {
                return;
            }
            let o = pe.opts;
            if matches!(
                pe.bitmap_canvas,
                Some(BitmapCanvas::Draft(_) | BitmapCanvas::Picture { .. })
            ) {
                crate::bitmap_layer_kind::draw_shape_layer(pe, a, b, &o);
            } else {
                pe.apply(false, |pi| crate::pixel_paint::draw_shape(pi, a, b, &o));
            }
        }
        _ => {}
    }
}

/// Draw the picture being edited over the page: its pixels as they are
/// (or the effect preview), the selection outline, the drag in progress
/// and the brush under the pointer.
pub fn draw(app: &App, painter: &egui::Painter) {
    let Some(pe) = app.pixel_edit.as_ref() else {
        return;
    };
    let map = |x: f32, y: f32| app.view.to_screen(pe.to_page(x, y));
    draw_mapped_with(
        pe,
        painter,
        &map,
        app.pointer_page.map(|p| pe.to_px(p)),
        egui::Color32::WHITE,
        true,
        PixelOverlays::Editing {
            show_board: pe.bitmap_canvas.is_none()
                || (pe.tool != PixelTool::Move && pe.pi.sel.is_none()),
            show_controls: app.bitmap_show_transform_controls,
        },
        || {},
    );
}

enum PixelOverlays {
    Hidden,
    Editing {
        show_board: bool,
        show_controls: bool,
    },
}

pub(crate) fn draw_in_bitmap_stack(
    app: &App,
    painter: &egui::Painter,
    tint: egui::Color32,
    show_picture: bool,
    show_edit: bool,
    draw_above: impl FnOnce(),
) {
    let Some(pe) = app.pixel_edit.as_ref() else {
        if show_picture {
            draw_above();
        }
        return;
    };
    let map = |x: f32, y: f32| app.view.to_screen(pe.to_page(x, y));
    let moving_pixels = pe.paint_bitmap_move_preview(
        painter,
        &map,
        show_picture && show_edit && tint == egui::Color32::WHITE,
    );
    let draw_above = if moving_pixels {
        draw_above();
        None
    } else {
        Some(draw_above)
    };
    let overlays = if show_edit {
        let show_board = pe.tool != PixelTool::Move
            && pe.pi.sel.is_none()
            && app.doc().find_shape(pe.shape).is_none_or(|s| {
                crate::bitmap_paint_bounds::local_bounds(s).is_none() && !app.is_clear_bitmap_layer(s)
            });
        PixelOverlays::Editing {
            show_board,
            show_controls: app.bitmap_show_transform_controls,
        }
    } else {
        PixelOverlays::Hidden
    };
    draw_mapped_with(
        pe,
        painter,
        &map,
        app.pointer_page.map(|p| pe.to_px(p)),
        tint,
        show_picture && !moving_pixels,
        overlays,
        || {
            if let Some(draw_above) = draw_above {
                draw_above();
            }
        },
    );
}

/// Draw the picture being edited with `map` taking its pixels to the
/// screen, and the brush at `pointer` (in its pixels).
pub fn draw_mapped(
    pe: &PixelEdit,
    painter: &egui::Painter,
    map: &dyn Fn(f32, f32) -> egui::Pos2,
    pointer: Option<(f32, f32)>,
) {
    draw_mapped_with(
        pe,
        painter,
        map,
        pointer,
        egui::Color32::WHITE,
        true,
        PixelOverlays::Editing {
            show_board: pe.bitmap_canvas.is_none()
                || (pe.tool != PixelTool::Move && pe.pi.sel.is_none()),
            show_controls: false,
        },
        || {},
    );
}

fn draw_mapped_with(
    pe: &PixelEdit,
    painter: &egui::Painter,
    map: &dyn Fn(f32, f32) -> egui::Pos2,
    pointer: Option<(f32, f32)>,
    tint: egui::Color32,
    show_picture: bool,
    overlays: PixelOverlays,
    draw_above: impl FnOnce(),
) {
    let ctx = painter.ctx();
    let shown = pe.preview.as_ref().unwrap_or(&pe.pi.img);
    let (w, h) = shown.dimensions();
    if w == 0 || h == 0 {
        if show_picture {
            draw_above();
        }
        return;
    }
    let mask = pe.target_mask();
    let source_side = mask.map_or(w.max(h), |m| w.max(h).max(m.width()).max(m.height()));
    let display_side = if pe.expand_canvas_on_move {
        ctx.input(|i| i.max_texture_side.min(source_side as usize)) as u32
    } else {
        source_side
    };
    if display_side == 0 {
        if show_picture {
            draw_above();
        }
        return;
    }
    // Only the display textures shrink. The picture and mask share the
    // same scale, while both quads still cover the original pixel bounds.
    let display_size = |w: u32, h: u32| {
        if display_side == source_side {
            return [w as usize, h as usize];
        }
        let scale = |n: u32| {
            let rounded = u64::from(n) * u64::from(display_side) + u64::from(source_side / 2);
            (rounded / u64::from(source_side)).max(1) as usize
        };
        [scale(w), scale(h)]
    };
    let size = display_size(w, h);
    let scaled = size != [w as usize, h as usize];
    let mut v = pe.view.borrow_mut();
    let preview = pe.preview.is_some();
    let size_changed = v
        .tex
        .as_ref()
        .is_some_and(|t| t.size() != size);
    let opts = egui::TextureOptions::NEAREST;
    // Layers: what is seen is put together from them (only the changed
    // box while painting).
    let layered = if pe.edits_pixels() {
        pe.pi.is_bitmap_layered()
    } else {
        pe.pi.is_layered()
    };
    // For the mask view, before the picture's upload takes them.
    let (dirty_now, full_now, sel_now) = (v.dirty, v.full, v.sel_changed);
    // A preview is sent once when it is made (they all ask for `full`)
    // and once when it goes, not again every frame it shows: on a big
    // picture that froze a tablet while a layer was moved (#4427).
    let preview_changed = preview != v.showed_preview || (preview && v.dirty.is_some());
    if v.styled_pixels.as_ref().is_some_and(|(revision, _)| {
        *revision != pe.live_bitmap_revision() || preview
    }) {
        v.styled_pixels = None;
    }
    #[cfg(not(target_arch = "wasm32"))]
    let deferred = show_picture
        && v.styled_pixels.is_none()
        && pe.bitmap_stack.borrow().as_ref().is_some_and(|stack| {
            stack.overlay_preview.borrow_mut().update(pe, ctx, &mut v, size)
        });
    #[cfg(target_arch = "wasm32")]
    let deferred = false;
    if !show_picture {
        // The page composite supplies the pixels. Leave the cached texture
        // alone if it still matches; otherwise rebuild it when it is shown.
        if full_now || dirty_now.is_some() || size_changed || preview_changed {
            v.tex = None;
            v.full = false;
            v.dirty = None;
            v.thumbs.stale = true;
        }
    } else if deferred {
        // The preview worker supplies the texture until it can be patched.
    } else if v.tex.is_none()
        || full_now
        || size_changed
        || preview_changed
        || (scaled && dirty_now.is_some())
    {
        let started = web_time::Instant::now();
        let prepared = v.styled_pixels.take();
        let composed;
        let px = if let Some((_, pixels)) = &prepared {
            pixels
        } else if layered {
            let bounds = [0, 0, w, h];
            composed = if pe.edits_pixels() {
                pe.pi.composite_bitmap_region(bounds, pe.preview.as_ref())
            } else {
                pe.pi.composite_region(bounds, pe.preview.as_ref())
            };
            composed.as_ref().unwrap_or(shown)
        } else {
            shown
        };
        let small = scaled.then(|| image::imageops::thumbnail(px, size[0] as u32, size[1] as u32));
        let img =
            egui::ColorImage::from_rgba_unmultiplied(size, small.as_ref().unwrap_or(px).as_raw());
        match v.tex.as_mut() {
            Some(t) if !size_changed => t.set(img, opts),
            _ => v.tex = Some(ctx.load_texture("pixel_edit", img, opts)),
        }
        v.full = false;
        v.dirty = None;
        v.thumbs.stale = true;
        v.upload_cost = started.elapsed().as_secs_f64();
    } else if let Some(b) = v.dirty.take() {
        v.thumbs.stale = true;
        let (x0, y0) = (b[0].min(w), b[1].min(h));
        let (x1, y1) = (b[2].min(w), b[3].min(h));
        if x1 > x0 && y1 > y0 {
            let mut part = Vec::with_capacity(((x1 - x0) * (y1 - y0) * 4) as usize);
            if layered {
                let bounds = [x0, y0, x1, y1];
                let composite = if pe.edits_pixels() {
                    pe.pi.composite_bitmap_region(bounds, None)
                } else {
                    pe.pi.composite_region(bounds, None)
                };
                if let Some(m) = composite {
                    part = m.into_raw();
                }
            } else {
                for y in y0..y1 {
                    let row = (y * w + x0) as usize * 4;
                    let end = (y * w + x1) as usize * 4;
                    if let Some(px) = shown.as_raw().get(row..end) {
                        part.extend_from_slice(px);
                    }
                }
            }
            if part.len() == ((x1 - x0) * (y1 - y0) * 4) as usize {
                let img = egui::ColorImage::from_rgba_unmultiplied(
                    [(x1 - x0) as usize, (y1 - y0) as usize],
                    &part,
                );
                if let Some(t) = v.tex.as_mut() {
                    t.set_partial([x0 as usize, y0 as usize], img, opts);
                }
            }
        }
    }
    v.showed_preview = preview;
    let corners = [
        (0.0, 0.0),
        (w as f32, 0.0),
        (w as f32, h as f32),
        (0.0, h as f32),
    ]
    .map(|(x, y)| map(x, y));
    let quad = |tex: egui::TextureId, color| {
        let mut mesh = egui::Mesh::with_texture(tex);
        let uvs = [
            egui::pos2(0.0, 0.0),
            egui::pos2(1.0, 0.0),
            egui::pos2(1.0, 1.0),
            egui::pos2(0.0, 1.0),
        ];
        for (c, uv) in corners.iter().zip(uvs) {
            mesh.vertices.push(egui::epaint::Vertex {
                pos: *c,
                uv,
                color,
            });
        }
        mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
        egui::Shape::mesh(mesh)
    };
    if show_picture {
        if let Some(t) = &v.tex {
            painter.add(quad(t.id(), tint));
        }
        draw_above();
    }
    let PixelOverlays::Editing {
        show_board,
        show_controls,
    } = overlays
    else {
        // Updating the picture consumed its dirty rectangle. A mask that
        // changed with it needs a fresh upload when this window is active.
        if mask.is_some() && (full_now || dirty_now.is_some()) {
            v.overlay = None;
        }
        return;
    };
    if v.sel_changed {
        v.edges = pe
            .pi
            .sel
            .as_ref()
            .map(pixel_edit::selection_edges)
            .unwrap_or_default();
        v.sel_changed = false;
    }
    // The mask being painted, in red where it hides or leaves out.
    match mask {
        Some(m) if pe.target != MaskTarget::Pixels || pe.remove.is_some() => {
            let size = display_size(m.width(), m.height());
            let scaled = size != [m.width() as usize, m.height() as usize];
            let whole = full_now
                || sel_now
                || v.overlay.as_ref().is_none_or(|t| t.size() != size)
                || (scaled && dirty_now.is_some());
            if whole {
                let small =
                    scaled.then(|| image::imageops::thumbnail(m, size[0] as u32, size[1] as u32));
                let o = pixel_edit::mask_overlay(small.as_ref().unwrap_or(m));
                let img = egui::ColorImage::from_rgba_unmultiplied(size, o.as_raw());
                match v.overlay.as_mut() {
                    Some(t) if t.size() == size => t.set(img, opts),
                    _ => v.overlay = Some(ctx.load_texture("pixel_edit_mask", img, opts)),
                }
            } else if let Some(b) = dirty_now {
                let (x0, y0) = (b[0].min(m.width()), b[1].min(m.height()));
                let (x1, y1) = (b[2].min(m.width()), b[3].min(m.height()));
                if x1 > x0 && y1 > y0 {
                    let part = image::imageops::crop_imm(m, x0, y0, x1 - x0, y1 - y0).to_image();
                    let o = pixel_edit::mask_overlay(&part);
                    let img = egui::ColorImage::from_rgba_unmultiplied(
                        [(x1 - x0) as usize, (y1 - y0) as usize],
                        o.as_raw(),
                    );
                    if let Some(t) = v.overlay.as_mut() {
                        t.set_partial([x0 as usize, y0 as usize], img, opts);
                    }
                }
            }
        }
        _ => v.overlay = None,
    }
    if let Some(t) = &v.overlay {
        painter.add(quad(t.id(), egui::Color32::WHITE));
    }
    if pe.bitmap_canvas.is_some() {
        if pe.target != MaskTarget::QuickMask && !v.edges.is_empty() {
            draw_bitmap_selection_outline(pe, painter, &v.edges, map);
        }
    } else {
        // While the Move tool's pixels follow a drag, the box shows where
        // they go in place of the selection's outline.
        if pe.target != MaskTarget::QuickMask && !v.edges.is_empty() && pe.placed_for.is_none() {
            marching_ants(painter, &v.edges, map, false);
        }
    }
    // The picture's edge.
    let edge = egui::Stroke::new(1.0, egui::Color32::from_rgb(0x1E, 0x7C, 0xE8));
    if show_board && pe.edits_document_picture() {
        let corners = if pe.expand_canvas_on_move {
            let x0 = -(pe.pi.origin.0 as f32);
            let y0 = -(pe.pi.origin.1 as f32);
            let x1 = x0 + pe.size_px.0 as f32;
            let y1 = y0 + pe.size_px.1 as f32;
            [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| map(x, y))
        } else {
            corners
        };
        for i in 0..4 {
            painter.line_segment([corners[i], corners[(i + 1) % 4]], edge);
        }
    }
    drop(v);
    let to_screen = |p: (f32, f32)| map(p.0, p.1);
    let ink = egui::Stroke::new(1.0, egui::Color32::from_rgb(0x1E, 0x7C, 0xE8));
    if let (Some(a), Some(b)) = (pe.drag_from, pe.drag_to) {
        match pe.tool {
            PixelTool::Gradient | PixelTool::LayerFade => {
                painter.line_segment([to_screen(a), to_screen(b)], ink);
                painter.circle_filled(to_screen(a), 3.5, egui::Color32::WHITE);
                painter.circle_filled(to_screen(b), 3.5, egui::Color32::BLACK);
            }
            PixelTool::BandMask => {
                // The band's two edges, square to the drag, across the
                // picture.
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let len = dx.hypot(dy).max(1e-3);
                let (nx, ny) = (-dy / len, dx / len);
                let far = (w + h) as f32;
                for p in [a, b] {
                    painter.line_segment(
                        [
                            to_screen((p.0 - nx * far, p.1 - ny * far)),
                            to_screen((p.0 + nx * far, p.1 + ny * far)),
                        ],
                        ink,
                    );
                }
                painter.line_segment([to_screen(a), to_screen(b)], ink);
            }
            PixelTool::RectSelect => {
                let pts = [a, (b.0, a.1), b, (a.0, b.1), a].map(to_screen);
                painter.add(egui::Shape::line(pts.to_vec(), ink));
            }
            PixelTool::Shape => {
                use crate::pixel_paint::PixelShape;
                let pts: Vec<(f32, f32)> = match pe.opts.shape {
                    PixelShape::Rect => vec![a, (b.0, a.1), b, (a.0, b.1), a],
                    PixelShape::Line => vec![a, b],
                    PixelShape::Polygon => {
                        let mut p = crate::pixel_paint::polygon_points(a, b, pe.opts.sides);
                        if let Some(f) = p.first().copied() {
                            p.push(f);
                        }
                        p
                    }
                    PixelShape::Ellipse => {
                        let (cx, cy) = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
                        let (rx, ry) = ((b.0 - a.0).abs() / 2.0, (b.1 - a.1).abs() / 2.0);
                        (0..=48)
                            .map(|i| {
                                let t = i as f32 / 48.0 * std::f32::consts::TAU;
                                (cx + rx * t.cos(), cy + ry * t.sin())
                            })
                            .collect()
                    }
                };
                painter.add(egui::Shape::line(
                    pts.into_iter().map(to_screen).collect(),
                    ink,
                ));
            }
            PixelTool::EllipseSelect => {
                let (cx, cy) = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
                let (rx, ry) = ((b.0 - a.0).abs() / 2.0, (b.1 - a.1).abs() / 2.0);
                let pts: Vec<_> = (0..=48)
                    .map(|i| {
                        let t = i as f32 / 48.0 * std::f32::consts::TAU;
                        to_screen((cx + rx * t.cos(), cy + ry * t.sin()))
                    })
                    .collect();
                painter.add(egui::Shape::line(pts, ink));
            }
            _ => {}
        }
    }
    // The warp grid: its lines through the smooth surface and its points.
    if let Some(wp) = &pe.warp {
        let line = egui::Stroke::new(1.0, egui::Color32::from_rgb(0x1E, 0x7C, 0xE8));
        let steps = 16;
        for r in 0..wp.rows {
            let pts: Vec<_> = (0..=steps * (wp.cols - 1))
                .map(|i| to_screen(wp.eval(i as f32 / steps as f32, r as f32)))
                .collect();
            painter.add(egui::Shape::line(pts, line));
        }
        for c in 0..wp.cols {
            let pts: Vec<_> = (0..=steps * (wp.rows - 1))
                .map(|j| to_screen(wp.eval(c as f32, j as f32 / steps as f32)))
                .collect();
            painter.add(egui::Shape::line(pts, line));
        }
        // The point the pointer would take shows larger and filled.
        let hot = wp.drag.or_else(|| {
            let ptr = to_screen(pointer?);
            let pins: Vec<(f32, f32)> = if wp.puppet {
                wp.pins.iter().map(|p| (p.to.x as f32, p.to.y as f32)).collect()
            } else {
                wp.pts.clone()
            };
            pins.into_iter()
                .enumerate()
                .map(|(k, p)| (k, to_screen(p).distance(ptr)))
                .filter(|(_, d)| *d <= crate::pixel_warp::GRAB_RADIUS)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(k, _)| k)
        });
        let handles: Vec<(f32, f32)> = if wp.puppet {
            wp.pins.iter().map(|p| (p.to.x as f32, p.to.y as f32)).collect()
        } else {
            wp.pts.clone()
        };
        for (k, p) in handles.iter().enumerate() {
            let c = to_screen(*p);
            if hot == Some(k) {
                painter.circle(
                    c,
                    6.0,
                    line.color,
                    egui::Stroke::new(1.5, egui::Color32::WHITE),
                );
            } else {
                painter.circle(c, 4.0, egui::Color32::WHITE, line);
            }
        }
    }
    if pe.tool == PixelTool::Move && pe.warp.is_none() {
        if pe.expand_canvas_on_move {
            if let Some((a, b)) = pe.move_marquee {
                let rect = egui::Rect::from_two_pos(map(a.0, a.1), map(b.0, b.1));
                painter.rect_filled(
                    rect,
                    0.0,
                    egui::Color32::from_rgba_unmultiplied(30, 124, 232, 24),
                );
                painter.rect_stroke(
                    rect,
                    0.0,
                    egui::Stroke::new(1.0, egui::Color32::from_rgb(0x1E, 0x7C, 0xE8)),
                    egui::StrokeKind::Inside,
                );
            }
        }
        draw_move_box(pe, painter, map, show_controls);
    }
    if pe.lasso.len() > 1 {
        let pts: Vec<_> = pe.lasso.iter().map(|p| to_screen(*p)).collect();
        painter.add(egui::Shape::line(pts, ink));
    }
    // The outline of clicked corners: its corners and the line on to the
    // pointer.
    if pe.tool == PixelTool::FreehandMask && !pe.lasso.is_empty() {
        if let (Some(l), Some(p)) = (pe.lasso.last(), pointer) {
            painter.line_segment([to_screen(*l), to_screen(p)], ink);
        }
        if let Some(f) = pe.lasso.first() {
            painter.circle(to_screen(*f), 4.0, egui::Color32::WHITE, ink);
        }
    }
    // The pen outline: its curve so far, on to the pointer, its points,
    // the first one round, and the handles of the last.
    if pe.tool == PixelTool::PenMask && !pe.pen.is_empty() {
        let line: Vec<_> = pixel_edit::pen_polygon(&pe.pen, false)
            .into_iter()
            .map(to_screen)
            .collect();
        if line.len() > 1 {
            painter.add(egui::Shape::line(line, ink));
        }
        if let (Some(l), Some(p), false) = (pe.pen.last(), pointer, pe.pen_drag) {
            let next = [*l, pixel_edit::PenNode::corner(p)];
            let pts: Vec<_> = pixel_edit::pen_polygon(&next, false)
                .into_iter()
                .map(to_screen)
                .collect();
            painter.add(egui::Shape::dashed_line(&pts, ink, 4.0, 3.0));
        }
        for n in &pe.pen {
            let c = to_screen(n.p);
            painter.rect(
                egui::Rect::from_center_size(c, egui::vec2(6.0, 6.0)),
                0.0,
                egui::Color32::WHITE,
                ink,
                egui::StrokeKind::Middle,
            );
        }
        if let Some(f) = pe.pen.first() {
            painter.circle(to_screen(f.p), 4.0, egui::Color32::WHITE, ink);
        }
        if let Some(l) = pe.pen.last() {
            for h in [l.inn, l.out] {
                if h != (0.0, 0.0) {
                    let e = to_screen((l.p.0 + h.0, l.p.1 + h.1));
                    painter.line_segment([to_screen(l.p), e], ink);
                    painter.circle_filled(e, 3.0, ink.color);
                }
            }
        }
    }
    // The brush's size under the pointer, and the clone source.
    if pe.tool.is_brush()
        || pe.tool.is_liquify()
        || matches!(
            pe.tool,
            PixelTool::Light | PixelTool::MaskBrush | PixelTool::Sprayer | PixelTool::Remove
        )
    {
        if let Some((x, y)) = pointer {
            let r = pe.opts.size / 2.0;
            let pts: Vec<_> = (0..=40)
                .map(|i| {
                    let t = i as f32 / 40.0 * std::f32::consts::TAU;
                    to_screen((x + r * t.cos(), y + r * t.sin()))
                })
                .collect();
            painter.add(egui::Shape::line(
                pts.clone(),
                egui::Stroke::new(2.0, egui::Color32::from_black_alpha(140)),
            ));
            painter.add(egui::Shape::line(
                pts,
                egui::Stroke::new(1.0, egui::Color32::WHITE),
            ));
        }
        if matches!(pe.tool, PixelTool::Clone | PixelTool::Heal) {
            let src = match (pe.clone_offset, pointer, pe.stroke.is_some()) {
                (Some(o), Some((x, y)), _) => Some((x + o.0, y + o.1)),
                _ => pe.clone_src,
            };
            if let Some(s) = src {
                let c = to_screen(s);
                let st = egui::Stroke::new(1.5, egui::Color32::from_rgb(0xE8, 0x3A, 0x1E));
                painter.line_segment([c - egui::vec2(6.0, 0.0), c + egui::vec2(6.0, 0.0)], st);
                painter.line_segment([c - egui::vec2(0.0, 6.0), c + egui::vec2(0.0, 6.0)], st);
            }
        }
    }
}

/// Keep the selection outline with the pixels while a placement is previewed.
fn draw_bitmap_selection_outline(
    pe: &PixelEdit,
    painter: &egui::Painter,
    edges: &[[(f32, f32); 2]],
    map: &dyn Fn(f32, f32) -> egui::Pos2,
) {
    let bounds = pe
        .move_drag
        .map(|drag| drag.b)
        .or_else(|| pe.placed_for.map(|_| pe.move_box()));
    if let Some([left, top, right, bottom]) = bounds.filter(|bounds| {
        !pe.placement.is_identity() && bounds[0] < bounds[2] && bounds[1] < bounds[3]
    }) {
        let [origin, across, _, down] =
            crate::pixel_ops::placed_corners([left, top, right, bottom], &pe.placement)
                .map(|(x, y)| map(x, y));
        let horizontal = (across - origin) / (right - left) as f32;
        let vertical = (down - origin) / (bottom - top) as f32;
        let placed = |x: f32, y: f32| {
            let x = if pe.placement.flip_h {
                right as f32 - x
            } else {
                x - left as f32
            };
            let y = if pe.placement.flip_v {
                bottom as f32 - y
            } else {
                y - top as f32
            };
            origin + horizontal * x + vertical * y
        };
        marching_ants(painter, edges, &placed, true);
    } else {
        marching_ants(painter, edges, map, true);
    }
}

/// Dashes and gaps of the selection outline, in screen points.
const ANT: f32 = 4.0;
/// How fast the dashes march round the selection, points a second.
const ANT_SPEED: f64 = 12.0;
/// More screen points of outline than this and the dashes stand still
/// (a selection of thousands of specks), so the screen keeps up.
const ANT_MOST: f32 = 400_000.0;

/// The selection outline as marching ants: a black line with white
/// dashes on it that move round the selection, clockwise, a line one
/// screen point wide at every zoom. Only the runs on the screen are
/// drawn.
fn marching_ants(
    painter: &egui::Painter,
    edges: &[[(f32, f32); 2]],
    map: &dyn Fn(f32, f32) -> egui::Pos2,
    clip_runs: bool,
) {
    let clip = painter.clip_rect().expand(2.0);
    let shown: Vec<(egui::Pos2, egui::Pos2)> = edges
        .iter()
        .map(|e| (map(e[0].0, e[0].1), map(e[1].0, e[1].1)))
        .filter(|(a, b)| clip.intersects(egui::Rect::from_two_pos(*a, *b)))
        .filter_map(|(a, b)| {
            if clip_runs && (!clip.contains(a) || !clip.contains(b)) {
                crate::canvas::clip_segment(a, b, clip)
            } else {
                Some((a, b))
            }
        })
        .collect();
    if shown.is_empty() {
        return;
    }
    let black = egui::Stroke::new(1.0, egui::Color32::BLACK);
    let white = egui::Stroke::new(1.0, egui::Color32::WHITE);
    let mut shapes: Vec<egui::Shape> = shown
        .iter()
        .map(|(a, b)| egui::Shape::line_segment([*a, *b], black))
        .collect();
    let length: f32 = shown.iter().map(|(a, b)| (*b - *a).length()).sum();
    let moving = length <= ANT_MOST;
    let ctx = painter.ctx();
    let phase = if moving {
        (ctx.input(|i| i.time) * ANT_SPEED).rem_euclid(2.0 * ANT as f64) as f32
    } else {
        0.0
    };
    for (a, b) in shown {
        ant_dashes(a, b, phase, white, &mut shapes);
    }
    painter.extend(shapes);
    if moving {
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
    }
}

/// The white dashes on the line from `a` to `b`: laid on the line's
/// own distance along its direction less `phase`, so runs in a line
/// share one pattern and a larger phase moves them on towards `b`.
pub(crate) fn ant_dashes(
    a: egui::Pos2,
    b: egui::Pos2,
    phase: f32,
    stroke: egui::Stroke,
    out: &mut Vec<egui::Shape>,
) {
    let v = b - a;
    let len = v.length();
    if len <= 0.0 {
        return;
    }
    let u = v / len;
    let along = a.x * u.x + a.y * u.y - phase;
    let mut t = -along.rem_euclid(2.0 * ANT);
    while t < len {
        let (d0, d1) = (t.max(0.0), (t + ANT).min(len));
        if d1 > d0 {
            out.push(egui::Shape::line_segment([a + u * d0, a + u * d1], stroke));
        }
        t += 2.0 * ANT;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::pixel_cmds::PixelCmd;
    use image::{Rgba, RgbaImage};

    #[test]
    fn the_pen_closes_its_outline_into_a_selection_and_curves_through_handles() {
        let (mut app, id) = app_with_picture();
        app.edit_bitmap_inside(id);
        let pe = app.pixel_edit.as_mut().unwrap();
        pe.tool = PixelTool::PenMask;
        let c = pixel_edit::PenNode::corner;
        pe.pen = vec![c((1.0, 1.0)), c((10.0, 1.0)), c((10.0, 9.0)), c((1.0, 9.0))];
        close_pen(pe, SelectMode::Replace);
        let sel = pe.pi.sel.clone().unwrap();
        assert_eq!(sel.get_pixel(5, 5)[0], 255);
        assert_eq!(sel.get_pixel(15, 5)[0], 0);
        assert!(pe.pen.is_empty() && !pe.pen_drag);
        // The right side pulled out into a curve reaches further right.
        let mut bulge = c((10.0, 5.0));
        bulge.inn = (6.0, -3.0);
        bulge.out = (-6.0, 3.0);
        pe.pen = vec![
            c((1.0, 1.0)),
            c((10.0, 1.0)),
            bulge,
            c((10.0, 9.0)),
            c((1.0, 9.0)),
        ];
        close_pen(pe, SelectMode::Replace);
        let sel = pe.pi.sel.clone().unwrap();
        assert!(
            sel.get_pixel(11, 3)[0] >= 128,
            "the curve bulges past the corners"
        );
        assert_eq!(sel.get_pixel(15, 3)[0], 0);
    }

    /// #4427: a quick Move preview is made every frame; a slow one (a big
    /// picture on a tablet) waits twice what it took, a second at most.
    #[test]
    fn a_slow_move_preview_is_made_less_often() {
        assert_eq!(place_wait(0.005, Some(0.0)), None);
        assert_eq!(place_wait(0.2, None), None);
        let w = place_wait(0.2, Some(0.1)).expect("waits");
        assert!((w - 0.3).abs() < 1e-9, "{w}");
        assert_eq!(place_wait(0.2, Some(0.5)), None);
        assert!(place_wait(3.0, Some(0.0)).is_some_and(|w| w <= 1.0));
    }

    /// #4631: a slider dragged on a picture whose preview is slow holds
    /// the new setting back and shows it once the wait is over; a quick
    /// preview follows at once.
    #[test]
    fn a_slow_effect_preview_waits_and_shows_the_last_setting() {
        let (mut app, id) = app_with_picture();
        app.edit_bitmap_inside(id);
        let ctx = egui::Context::default();
        let pe = app.pixel_edit.as_mut().unwrap();
        pe.effect = Some(crate::fx::new_effect("gamma"));
        pe.refresh_preview();
        assert!(pe.preview.is_some() && !pe.fx_due);
        pe.fx_cost = 0.4;
        pe.fx_at = Some(web_time::Instant::now());
        pe.preview = None;
        pe.refresh_preview_soon(&ctx);
        assert!(pe.fx_due && pe.preview.is_none(), "held back");
        pe.flush_preview(&ctx);
        assert!(pe.fx_due, "not due yet");
        pe.fx_at = web_time::Instant::now().checked_sub(std::time::Duration::from_secs(2));
        pe.flush_preview(&ctx);
        assert!(!pe.fx_due && pe.preview.is_some(), "made once due");
        pe.fx_cost = 0.001;
        pe.preview = None;
        pe.refresh_preview_soon(&ctx);
        assert!(pe.preview.is_some(), "a quick one at once");
        // The Tone Curve's histogram is counted once per change.
        let h = pe.seen_luma_histogram();
        assert_eq!(h[255], 200);
        assert!(pe.hist_cache.borrow().is_some());
    }

    #[test]
    fn the_ants_dashes_march_along_the_line() {
        let dashes = |phase: f32| {
            let mut out = Vec::new();
            let st = egui::Stroke::new(1.0, egui::Color32::WHITE);
            ant_dashes(
                egui::pos2(0.0, 0.0),
                egui::pos2(16.0, 0.0),
                phase,
                st,
                &mut out,
            );
            out.iter()
                .filter_map(|s| match s {
                    egui::Shape::LineSegment { points, .. } => Some((points[0].x, points[1].x)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(dashes(0.0), vec![(0.0, 4.0), (8.0, 12.0)]);
        // Later on they have moved on along the line.
        assert_eq!(dashes(2.0), vec![(2.0, 6.0), (10.0, 14.0)]);
        assert_eq!(dashes(6.0), vec![(0.0, 2.0), (6.0, 10.0), (14.0, 16.0)]);
    }

    #[test]
    fn bitmap_ants_only_generate_dashes_in_the_visible_part_of_a_long_edge() {
        let ctx = crate::theme::ui_context();
        let viewport = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1600.0, 900.0));
        let input = egui::RawInput {
            screen_rect: Some(viewport),
            time: Some(0.0),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |_| {
            let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("bitmap_ants"));
            let painter = ctx.layer_painter(layer).with_clip_rect(viewport);
            let edges = [[(-1_999_999.0, 400.0), (2_000_001.0, 400.0)]];
            marching_ants(&painter, &edges, &egui::pos2, true);
        });
        output.textures_delta.clear();
        let dashes: Vec<_> = output
            .shapes
            .into_iter()
            .filter_map(|item| match item.shape {
                egui::Shape::LineSegment { points, stroke }
                    if stroke.color == egui::Color32::WHITE
                        && points.iter().all(|point| point.y == 400.0) =>
                {
                    Some(points)
                }
                _ => None,
            })
            .collect();
        assert!((199..=203).contains(&dashes.len()));
        assert!(dashes.iter().flatten().all(|point| viewport.expand(2.5).contains(*point)));
        assert!(dashes.iter().any(|points| points[0].x == 8.0 && points[1].x == 12.0));
    }

    /// An app with one 20 x 10 pixel picture, 40 x 20 mm at (10, 10).
    fn app_with_picture() -> (App, ShapeId) {
        let mut app = App::headless();
        let img = RgbaImage::from_pixel(20, 10, Rgba([255, 255, 255, 255]));
        let png = crate::bitmap_fx::encode(&img).unwrap();
        let id = app
            .new_shape(ShapeKind::Bitmap {
                rect: Rect::new(10.0, 10.0, 50.0, 30.0),
                width_px: 20,
                height_px: 10,
                png: png.into(),
                fx: None,
            })
            .expect("a layer");
        (app, id)
    }

    fn pixels(app: &App, id: ShapeId) -> RgbaImage {
        match &app.doc().find_shape(id).unwrap().kind {
            ShapeKind::Bitmap { png, .. } => crate::bitmap_fx::decode(png).unwrap(),
            _ => panic!("not a picture"),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_parked_bitmap_preview_replaces_only_the_revision_it_was_made_for() {
        let (mut app, id) = app_with_picture();
        app.open_bitmap_editor();
        assert!(app.open_bitmap_pixel_target(id));
        let doc = app.engine.shared_document();
        let stack = app.bitmap_page_stack(true).expect("bitmap page stack");
        let edit = app.pixel_edit.as_ref().expect("bitmap session");
        let ctx = crate::theme::ui_context();
        let cached = stack.preview_document(&ctx, doc.clone(), edit).expect("first preview");
        edit.bump();
        let outdated = edit.live_bitmap_revision();
        let (send, result) = std::sync::mpsc::channel();
        *stack.parked_preview.borrow_mut() = ParkedBitmapPreview::Running {
            revision: outdated,
            result,
        };
        edit.bump();
        let current = edit.live_bitmap_revision();
        let check_cached_frame = || {
            ctx.begin_pass(egui::RawInput::default());
            let preview = stack.parked_preview_document(&ctx, doc.clone(), edit);
            ctx.end_pass().textures_delta.clear();
            let shown = preview.expect("previous complete preview");
            assert!(Arc::ptr_eq(&shown.document, &cached.document));
            assert_eq!(shown.revision, cached.revision);
        };
        check_cached_frame();
        send.send(Some(cached.clone())).expect("deliver outdated result");
        check_cached_frame();
        assert!(matches!(
            *stack.parked_preview.borrow(),
            ParkedBitmapPreview::Running { revision, .. } if revision == current
        ));

        let (send, result) = std::sync::mpsc::channel();
        *stack.parked_preview.borrow_mut() = ParkedBitmapPreview::Running {
            revision: current,
            result,
        };
        let updated = Arc::new((*doc).clone());
        send.send(Some(BitmapPageImage { document: updated.clone(), ..cached.clone() }))
            .expect("deliver current result");
        let active = stack.preview_document(&ctx, doc, edit).expect("reused preview");
        assert!(Arc::ptr_eq(&active.document, &updated));
        assert_ne!(active.revision, cached.revision);
    }

    #[test]
    fn transparency_lock_keeps_clear_and_semitransparent_pixels_during_a_brush_drag() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let clear = Rgba([19, 23, 29, 0]);
        let translucent = Rgba([23, 51, 75, 110]);
        let mut img = RgbaImage::from_pixel(24, 12, clear);
        img.put_pixel(9, 4, translucent);
        assert!(app.insert_bitmap_picture(img, Some(app.page_rect().center())));
        let id = app.selection[0];
        assert!(crate::bitmap_layer_locks::set(
            &mut app,
            id,
            Lock::Transparency,
            true
        ));
        assert!(app.open_bitmap_pixel_target(id));
        let edit = app
            .pixel_edit
            .as_mut()
            .expect("picture selected for painting");
        let options = BrushOpts {
            color: [200, 30, 50, 255],
            size: 8.0,
            hardness: 1.0,
            opacity: 1.0,
            flow: 1.0,
            ..BrushOpts::default()
        };
        edit.step();
        let mut stroke = Stroke::new(PixelTool::Brush, options, &edit.pi, (0.0, 0.0));
        for x in [6.5, 9.5, 12.5] {
            let dirty = stroke.to(&mut edit.pi, x, 4.5);
            edit.mark_paint(dirty, &mut app.status);
        }
        assert_eq!(*edit.pi.img.get_pixel(7, 4), clear);
        assert_eq!(edit.pi.img.get_pixel(9, 4)[3], translucent[3]);
        assert_ne!(*edit.pi.img.get_pixel(9, 4), translucent);
        app.finish_bitmap_workspace_edit();
        let saved = pixels(&app, id);
        assert_eq!(*saved.get_pixel(7, 4), clear);
        assert_eq!(saved.get_pixel(9, 4)[3], translucent[3]);
    }

    #[test]
    fn transparency_locked_brush_keeps_layer_type_until_pixels_change() {
        use crate::bitmap_layer_kind::{pixel_kind, Kind};

        let clear = Rgba([19, 23, 29, 0]);
        let translucent = Rgba([23, 51, 75, 110]);
        let mut original = RgbaImage::from_pixel(24, 12, clear);
        original.put_pixel(18, 5, translucent);
        for kind in [Kind::Shape, Kind::Text] {
            let mut app = App::headless();
            app.open_bitmap_editor();
            assert!(app.insert_bitmap_picture(original.clone(), Some(app.page_rect().center())));
            let id = app.selection[0];
            assert!(crate::bitmap_layer_locks::set(
                &mut app,
                id,
                Lock::Transparency,
                true,
            ));
            assert!(app.open_bitmap_pixel_target(id));
            let edit = app.pixel_edit.as_mut().expect("paint target");
            edit.tool = PixelTool::Brush;
            edit.opts = BrushOpts {
                color: [200, 30, 50, 255],
                size: 4.0,
                hardness: 1.0,
                opacity: 1.0,
                flow: 1.0,
                ..BrushOpts::default()
            };
            let active = edit.pi.active;
            let layer = &mut edit.pi.layers[active];
            layer.bitmap_shape = kind == Kind::Shape;
            layer.text = (kind == Kind::Text).then(|| crate::pixel_text::PixelText {
                text: "Editable".into(),
                ..Default::default()
            });

            let ctx = crate::theme::ui_context();
            let dab = |app: &mut App, x| {
                let edit = app.pixel_edit.as_ref().expect("paint target");
                let point = edit.to_page(x, 5.5);
                let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                    let response =
                        ui.allocate_response(egui::vec2(60.0, 30.0), egui::Sense::click_and_drag());
                    app.pixel_edit_input(&response, Some(point), Modifiers::NONE, Some(point));
                });
                output.textures_delta.clear();
            };
            dab(&mut app, 5.5);
            let edit = app.pixel_edit.as_ref().expect("paint target");
            assert_eq!(edit.pi.img, original);
            assert_eq!(pixel_kind(&edit.pi.layers[edit.pi.active]), kind);

            dab(&mut app, 18.5);
            let edit = app.pixel_edit.as_mut().expect("paint target");
            assert_eq!(pixel_kind(&edit.pi.layers[edit.pi.active]), Kind::Pixels);
            assert_eq!(edit.pi.img.get_pixel(18, 5)[3], translucent[3]);
            assert_ne!(*edit.pi.img.get_pixel(18, 5), translucent);
            edit.undo();
            assert_eq!(edit.pi.img, original);
            assert_eq!(pixel_kind(&edit.pi.layers[edit.pi.active]), kind);
            if kind == Kind::Text {
                assert_eq!(edit.active_text().expect("restored text").text, "Editable");
            }
        }
    }

    #[test]
    fn edit_inside_brush_starts_on_click_or_drag_and_undoes_each_stroke() {
        let (mut app, picture) = app_with_picture();
        assert!(app.edit_bitmap_inside(picture));
        let edit = app.pixel_edit.as_mut().expect("edit inside");
        assert!(!edit.uses_canvas_brush_press());
        edit.ws = crate::pixel_view::PixelView {
            zoom: 8.0,
            center: (10.0, 5.0),
            fitted: false,
        };
        edit.opts.size = 2.0;
        edit.opts.flow = 1.0;
        edit.opts.hardness = 1.0;
        let original = edit.pi.img.clone();

        let ctx = crate::theme::ui_context();
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0));
        let frame = |app: &mut App, events| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(area),
                    events,
                    ..Default::default()
                },
                |ui| crate::ui::pixel_mode::canvas(app, ui, area),
            )
            .textures_delta
            .clear();
        };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        let at = |app: &App, x, y| {
            let edit = app.pixel_edit.as_ref().expect("edit inside");
            edit.ws.to_screen(edit.ws_area, x, y)
        };

        frame(&mut app, Vec::new());
        let dot = at(&app, 5.5, 3.5);
        frame(&mut app, vec![egui::Event::PointerMoved(dot)]);
        frame(&mut app, vec![button(dot, true)]);
        let edit = app.pixel_edit.as_ref().expect("edit inside");
        assert_eq!(edit.pi.img, original);
        assert!(edit.stroke.is_none());
        frame(&mut app, vec![button(dot, false)]);
        let edit = app.pixel_edit.as_ref().expect("edit inside");
        assert_eq!(*edit.pi.img.get_pixel(5, 3), Rgba([0, 0, 0, 255]));
        let clicked = edit.pi.img.clone();

        let from = at(&app, 3.5, 7.5);
        let middle = at(&app, 8.5, 7.5);
        let to = at(&app, 15.5, 7.5);
        frame(&mut app, vec![egui::Event::PointerMoved(from)]);
        frame(&mut app, vec![button(from, true)]);
        frame(&mut app, vec![egui::Event::PointerMoved(middle)]);
        let edit = app.pixel_edit.as_ref().expect("edit inside");
        assert!(edit.stroke.is_some());
        assert_eq!(*edit.pi.img.get_pixel(3, 7), *original.get_pixel(3, 7));
        assert_eq!(*edit.pi.img.get_pixel(8, 7), Rgba([0, 0, 0, 255]));
        frame(&mut app, vec![egui::Event::PointerMoved(to)]);
        frame(&mut app, vec![button(to, false)]);
        let edit = app.pixel_edit.as_mut().expect("edit inside");
        assert!(edit.stroke.is_none());
        assert_eq!(*edit.pi.img.get_pixel(15, 7), Rgba([0, 0, 0, 255]));
        edit.undo();
        assert_eq!(edit.pi.img, clicked);
        edit.undo();
        assert_eq!(edit.pi.img, original);
    }

    #[test]
    fn standalone_bitmap_keeps_brush_and_panels_separate_from_edit_inside() {
        use crate::app::{DockerTab, EditorKind};

        let (mut app, picture) = app_with_picture();
        let vector = app.active_doc;
        let main_setup = app.docker_setup();
        let main_shown = app.show_dockers;
        assert!(app.edit_bitmap_inside(picture));
        app.close_docker(DockerTab::PixelHistogram);
        app.pixel_edit.as_mut().expect("edit inside").opts.size = 17.0;
        app.finish_pixel_edit_now();
        let inside_setup = app.settings.pixel_dockers.clone();
        let inside_hints_added = app.settings.pixel_hints_added;
        assert_eq!(app.pixel_opts.size, 17.0);

        let mut state = crate::new_document::NewDocState::from_settings(
            &app.settings.new_document,
            "Bitmap canvas".into(),
        );
        state.editor = EditorKind::Bitmap;
        crate::new_document::create(&mut app, &state);
        let bitmap = app.active_doc;
        let pe = app.pixel_edit.as_mut().expect("standalone bitmap editor");
        assert_eq!(pe.opts, pixel_edit::BrushOpts::default());
        pe.opts.size = 43.0;
        assert!(app.open_dockers.contains(&DockerTab::PixelHistogram));
        app.close_docker(DockerTab::PixelEffects);
        app.show_dockers = false;
        let bitmap_setup = app.docker_setup();
        app.sync_settings();
        let json = serde_json::to_string(&app.settings).expect("serialize panel preferences");
        let persisted: crate::settings::Settings =
            serde_json::from_str(&json).expect("read panel preferences");
        assert_eq!(
            persisted.bitmap_dockers,
            Some((bitmap_setup.clone(), false))
        );
        assert_eq!(persisted.pixel_dockers, inside_setup);
        assert_eq!(persisted.pixel_hints_added, inside_hints_added);
        assert_eq!(persisted.dockers, Some(main_setup.clone()));
        assert_eq!(persisted.shown_bars.expect("main bars").dockers, main_shown);

        app.switch_document(vector);
        assert_eq!(app.docker_setup(), main_setup);
        assert_eq!(app.show_dockers, main_shown);
        assert_eq!(app.settings.pixel_dockers, inside_setup);
        assert!(app.edit_bitmap_inside(picture));
        assert!(!app.open_dockers.contains(&DockerTab::PixelHistogram));
        assert!(app.open_dockers.contains(&DockerTab::PixelEffects));
        let pe = app.pixel_edit.as_mut().expect("edit inside reopened");
        assert_eq!(pe.opts.size, 17.0);
        pe.opts.size = 29.0;
        app.cancel_pixel_edit();
        assert_eq!(app.pixel_opts.size, 29.0);
        assert_eq!(app.bitmap_brush_opts.size, 43.0);

        app.switch_document(bitmap);
        assert_eq!(app.docker_setup(), bitmap_setup);
        assert!(!app.show_dockers);
        let pe = app.pixel_edit.as_ref().expect("standalone bitmap reopened");
        assert_eq!(pe.opts.size, 43.0);
    }

    #[test]
    fn standalone_bitmap_mask_properties_undo_and_survive_writeback() {
        use image::{GrayImage, Luma, Rgba, RgbaImage};
        use tracedraw_core::BitmapMaskProperties;

        let mut app = App::headless();
        app.open_bitmap_editor();
        assert!(app.insert_bitmap_picture(RgbaImage::from_pixel(6, 4, Rgba([93, 25, 181, 255])), None));
        let id = app.selection[0];
        assert!(app.open_bitmap_pixel_target(id));
        let edit = app.pixel_edit.as_mut().expect("open bitmap");
        let mask = GrayImage::from_fn(6, 4, |x, _| Luma([if x < 3 { 255 } else { 0 }]));
        assert!(edit.apply_all(true, |picture| {
            picture.sel = Some(mask.clone());
            picture.add_layer_mask().then_some([0, 0, 6, 4])
        }));
        let properties = BitmapMaskProperties {
            density: 50,
            inverted: true,
            ..BitmapMaskProperties::default()
        };
        let coverage = |edit: &PixelEdit| {
            let result = edit.pi.composite_bitmap_region([0, 0, 6, 4], None).expect("render");
            [result.get_pixel(0, 0)[3], result.get_pixel(5, 0)[3]]
        };
        assert!(edit.set_bitmap_mask_properties(properties));
        assert_eq!(coverage(edit), [127, 255]);
        assert!(edit.set_bitmap_mask_properties(BitmapMaskProperties { enabled: false, ..properties }));
        assert_eq!(coverage(edit), [255, 255]);
        edit.undo();
        assert_eq!(coverage(edit), [127, 255]);
        edit.undo();
        assert_eq!(coverage(edit), [255, 0]);
        edit.redo();
        assert_eq!(coverage(edit), [127, 255]);
        app.finish_bitmap_workspace_edit();

        let shape = app.doc().find_shape(id).expect("saved bitmap");
        assert_eq!(app.bitmap_picture_mask_properties(id), Some(properties));
        let ShapeKind::Bitmap { png, .. } = &shape.kind else {
            panic!("expected bitmap");
        };
        let saved_pixels = crate::bitmap_fx::decode(png).expect("saved PNG");
        assert_eq!([saved_pixels.get_pixel(0, 0)[3], saved_pixels.get_pixel(5, 0)[3]], [127, 255]);
        let saved_layers = &shape.data.iter().find(|(key, _)| key == crate::pixel_keep::DATA_KEY)
            .expect("saved layer stack").1;
        assert_eq!(crate::pixel_keep::saved_bitmap_mask(saved_layers), Some(mask));

        app.bitmap_kept.clear();
        assert!(app.open_bitmap_pixel_target(id));
        let edit = app.pixel_edit.as_ref().expect("reopened bitmap");
        assert_eq!(edit.bitmap_mask_properties(), Some(properties));
        assert_eq!(coverage(edit), [127, 255]);
    }

    #[test]
    fn standalone_bitmap_mask_and_placement_are_independent_of_the_vector_setting() {
        use crate::app::EditorKind;

        let mut app = App::headless();
        let vector = app.active_doc;
        app.mask_outside_page = true;
        let mut state = crate::new_document::NewDocState::from_settings(
            &app.settings.new_document,
            "Bitmap canvas".into(),
        );
        state.editor = EditorKind::Bitmap;
        crate::new_document::create(&mut app, &state);
        let bitmap = app.active_doc;
        assert!(!app.masks_outside_page());
        assert!(app.view_prefs().mask_outside_page);

        let page = app.page_rect();
        app.canvas_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(120.0, 100.0));
        app.view = crate::view::View {
            zoom: 1.0,
            origin: egui::pos2(-(page.x1 as f32 + 20.0), 50.0),
        };
        app.fit_pending = false;
        let outside = app.view_center();
        assert!(!page.contains(outside));
        let placed_center = |app: &App| {
            app.selection
                .first()
                .and_then(|id| app.doc().find_shape(*id))
                .expect("placed picture")
                .bounds()
                .center()
        };
        let image = RgbaImage::from_pixel(8, 8, Rgba([200, 50, 20, 255]));
        assert!(app.insert_bitmap_picture(image.clone(), None));
        assert!((placed_center(&app) - outside).hypot() < 1e-6);

        app.bitmap_mask_outside_page = true;
        assert!(app.masks_outside_page());
        assert!(app.insert_bitmap_picture(image, None));
        assert!((placed_center(&app) - page.center()).hypot() < 1e-6);

        app.switch_document(vector);
        assert!(app.masks_outside_page());
        app.mask_outside_page = false;
        app.switch_document(bitmap);
        assert!(app.masks_outside_page());
        assert!(!app.view_prefs().mask_outside_page);
    }

    #[test]
    fn bitmap_style_commit_shares_undo_pixels_and_seeds_both_canvas_paths() {
        let original = Rgba([5, 25, 60, 255]);
        let applied = Rgba([200, 70, 10, 255]);
        let mut app = App::headless();
        app.open_bitmap_editor();
        assert!(app.insert_bitmap_picture(RgbaImage::from_pixel(8, 8, original), None));
        assert!(app.open_bitmap_pixel_target(app.selection[0]));
        let edit = app.pixel_edit.as_ref().expect("bitmap session");
        let backup = edit.bitmap_snapshot().expect("before applying the style");
        let mut styled = backup.pixels().clone();
        let layer = styled.layers.get_mut(styled.active).expect("active layer");
        let style = layer.style.get_or_insert_with(Default::default);
        style.color_overlay.on = true;
        style.color_overlay.opacity = 1.0;
        style.color_overlay.color = [applied[0], applied[1], applied[2]];
        let composite = Arc::new(
            styled.composite_bitmap_region([0, 0, 8, 8], None).expect("style pixels"),
        );
        assert_eq!(*composite.get_pixel(0, 0), applied);
        let page = backup
            .layer_style_preview_with_composite(app.doc(), &styled, &composite, None)
            .expect("page with styled pixels");
        let active = styled.active;
        assert!(app.apply_bitmap_layer_style(Arc::new(styled), Some(composite), page, Some(active)));

        let ctx = crate::theme::ui_context();
        let paint = |edit: &PixelEdit, show_picture| {
            ctx.run_ui(Default::default(), |ui| {
                draw_mapped_with(
                    edit,
                    ui.painter(),
                    &egui::pos2,
                    None,
                    egui::Color32::WHITE,
                    show_picture,
                    PixelOverlays::Hidden,
                    || {},
                );
            })
            .textures_delta
        };
        let edit = app.pixel_edit.as_ref().expect("styled session");
        let stack = app.bitmap_page_stack(true).expect("page stack");
        assert!(stack.has_full_preview(edit));
        assert!(std::ptr::eq(
            backup.pixels(),
            edit.history.before_edit().expect("undo step"),
        ));
        paint(edit, false).clear();
        assert!(edit.view.borrow().styled_pixels.is_some());
        let mut uploads = paint(edit, true);
        let view = edit.view.borrow();
        let color = view
            .tex
            .as_ref()
            .and_then(|texture| uploads.set.get(&texture.id()))
            .and_then(|updates| updates.last())
            .and_then(|delta| {
                let egui::ImageData::Color(image) = &delta.image;
                image.pixels.first().copied()
            });
        uploads.clear();
        assert_eq!(
            color,
            Some(egui::Color32::from_rgb(applied[0], applied[1], applied[2])),
        );
        assert!(view.styled_pixels.is_none());
        drop(view);

        app.pixel_edit.as_mut().expect("styled session").undo();
        let edit = app.pixel_edit.as_ref().expect("undone session");
        assert_eq!(*edit.pi.img.get_pixel(0, 0), original);
        assert!(!edit.pi.is_bitmap_layered());
        assert!(!stack.has_full_preview(edit));
    }

    #[test]
    fn standalone_bitmap_display_limits_large_picture_and_mask_textures() {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let (w, h) = (1280, 40);
        let picture = RgbaImage::from_pixel(w, h, Rgba([10, 40, 150, 255]));
        assert!(app.insert_bitmap_picture(picture, None));
        app.choose_bitmap_tool(PixelTool::Brush);
        let pe = app.pixel_edit.as_mut().expect("picture session");
        pe.set_quick_mask(true);

        let ctx = crate::theme::ui_context();
        let map = |x, y| egui::pos2(20.0 + x, 40.0 + y);
        let paint = |pe: &PixelEdit| {
            let input = egui::RawInput {
                max_texture_side: Some(1024),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| draw_mapped(pe, ui.painter(), &map, None));
            let updates = std::mem::take(&mut output.textures_delta.set);
            output.textures_delta.clear();
            (output.shapes, updates)
        };
        let (shapes, _) = paint(pe);
        let set = {
            let view = pe.view.borrow();
            let picture = view.tex.as_ref().expect("picture texture");
            let mask = view.overlay.as_ref().expect("mask texture");
            assert_eq!(picture.size(), [1024, 32]);
            assert_eq!(mask.size(), picture.size());
            [picture.id(), mask.id()]
        };
        let bounds = egui::Rect::from_min_max(map(0.0, 0.0), map(w as f32, h as f32));
        for id in set {
            assert!(shapes.iter().any(|clipped| {
                matches!(&clipped.shape, egui::Shape::Mesh(mesh)
                    if mesh.texture_id == id && mesh.calc_bounds() == bounds)
            }));
        }
        assert_eq!(pe.pi.img.dimensions(), (w, h));
        assert_eq!(pe.target_mask().expect("quick mask").dimensions(), (w, h));

        let (_, unchanged) = paint(pe);
        assert!(unchanged.keys().all(|id| !set.contains(id)));
        pe.pi.img.put_pixel(w - 1, h - 1, Rgba([200, 70, 20, 255]));
        pe.pi
            .sel
            .as_mut()
            .expect("quick mask")
            .put_pixel(w - 1, h - 1, image::Luma([255]));
        pe.mark(Some([w - 1, h - 1, w, h]));
        let (_, changed) = paint(pe);
        for id in set {
            let updates = changed.get(&id).expect("dirty texture renewed");
            let [update] = updates.as_slice() else {
                panic!("one texture update per changed frame");
            };
            assert!(update.is_whole());
            assert_eq!(update.image.size(), [1024, 32]);
        }
    }

    #[test]
    fn standalone_bitmap_shortcuts_match_modifiers_and_accept_shifted_plus() {
        use egui::Key;

        let (mut app, id) = app_with_picture();
        app.open_bitmap_editor();
        assert!(app.open_bitmap_pixel_target(id));
        app.canvas_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));

        let ctx = crate::theme::ui_context();
        let press = |app: &mut App, key: Key, modifiers: Modifiers| {
            let input = egui::RawInput {
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |_| app.pixel_edit_keys(&ctx));
            output.textures_delta.clear();
        };
        let tool = |app: &App| app.pixel_edit.as_ref().expect("editing").tool;
        press(&mut app, Key::W, Modifiers::NONE);
        assert_eq!(tool(&app), PixelTool::MagicWand);
        press(&mut app, Key::W, Modifiers::SHIFT);
        assert_eq!(tool(&app), PixelTool::Twirl);
        press(&mut app, Key::H, Modifiers::SHIFT);
        assert_eq!(tool(&app), PixelTool::Sharpen);

        let edit = app.pixel_edit.as_mut().expect("editing");
        let pink = [230, 63, 140, 255];
        let purple = [72, 43, 135, 255];
        edit.set_bitmap_foreground(pink);
        edit.opts.background_color = purple;
        press(&mut app, Key::X, Modifiers::NONE);
        let edit = app.pixel_edit.as_ref().expect("editing");
        assert_eq!(edit.opts.color, purple);
        assert_eq!(edit.opts.background_color, pink);
        assert_eq!(edit.text_opts.color, purple);
        assert_eq!(edit.tool, PixelTool::Sharpen);
        press(&mut app, Key::E, Modifiers::SHIFT);
        assert_eq!(tool(&app), PixelTool::Eraser);
        press(&mut app, Key::D, Modifiers::SHIFT);
        assert_eq!(tool(&app), PixelTool::Warp);

        let select = image::GrayImage::from_pixel(20, 10, image::Luma([255]));
        for command in [
            Modifiers::COMMAND | Modifiers::CTRL,
            Modifiers::COMMAND | Modifiers::MAC_CMD,
        ] {
            app.pixel_edit
                .as_mut()
                .expect("editing")
                .set_selection(Some(select.clone()));
            press(&mut app, Key::I, command | Modifiers::SHIFT);
            let session = app.pixel_edit.as_ref().expect("editing");
            let selection = session.pi.sel.as_ref().expect("selection");
            assert_eq!(selection.get_pixel(0, 0)[0], 0);
            press(&mut app, Key::D, command);
            let session = app.pixel_edit.as_ref().expect("editing");
            assert!(session.pi.sel.is_none());
            assert_eq!(session.opts.color, purple);
            let zoom = app.zoom_percent();
            press(&mut app, Key::Plus, command | Modifiers::SHIFT);
            assert!(app.zoom_percent() > zoom);
        }
        press(&mut app, Key::D, Modifiers::NONE);
        let edit = app.pixel_edit.as_ref().expect("editing");
        assert_eq!(edit.opts.color, [0, 0, 0, 255]);
        assert_eq!(edit.opts.background_color, [255; 4]);
        assert_eq!(edit.text_opts.color, edit.opts.color);
        assert_eq!(edit.tool, PixelTool::Warp);
    }

    #[test]
    fn standalone_bitmap_color_picker_samples_uncommitted_pixels() {
        let (mut app, id) = app_with_picture();
        app.open_bitmap_editor();
        assert!(app.open_bitmap_pixel_target(id));
        let ctx = crate::theme::ui_context();
        let edit = app.pixel_edit.as_ref().expect("editing");
        let point = edit.to_page(5.5, 4.5);
        assert_eq!(app.bitmap_color_at(&ctx, point), Some(tracedraw_core::Color::WHITE));

        let ink = Rgba([23, 108, 192, 255]);
        let edit = app.pixel_edit.as_mut().expect("editing");
        assert!(edit.apply(false, |image| pixel_edit::fill_selection(image, ink.0, 1.0)));
        assert_eq!(pixels(&app, id).get_pixel(5, 4).0, [255; 4]);
        assert_eq!(app.bitmap_color_at(&ctx, point), Some(tracedraw_core::Color::rgb8(23, 108, 192)));
    }

    #[test]
    fn standalone_bitmap_toolbox_picks_survive_a_picture_session() {
        let (mut app, id) = app_with_picture();
        app.open_bitmap_editor();
        app.select(vec![id]);
        app.choose_bitmap_tool(PixelTool::MagicWand);
        assert_eq!(app.pixel_edit.as_ref().expect("editing").shape, id);

        app.choose_bitmap_tool(PixelTool::Move);
        assert!(app.bitmap_object_mode());
        let group = crate::ui::pixel_mode::GROUPS
            .iter()
            .position(|tools| tools.contains(&PixelTool::MagicWand))
            .expect("selection tools group");
        let editor = app.pixel_edit.as_ref().expect("bitmap editor");
        assert_eq!(editor.tool, PixelTool::Move);
        assert_eq!(editor.group_pick.get(group), Some(&PixelTool::MagicWand));

        assert!(app.open_bitmap_pixel_target(id));
        let picture = app.pixel_edit.as_ref().expect("editing");
        assert_eq!(picture.group_pick.get(group), Some(&PixelTool::MagicWand));
    }

    /// #4376: Apply in the Effects panel runs the effect once; a second
    /// click does nothing until a setting changes or another effect is
    /// picked, and the preview stops showing the effect run once more.
    #[test]
    fn apply_in_the_effects_panel_runs_the_effect_once() {
        let (mut app, id) = app_with_picture();
        app.edit_bitmap_inside(id);
        let pe = app.pixel_edit.as_mut().unwrap();
        let before = pe.pi.img.clone();
        pe.effect = Some(crate::fx::new_effect("invert_colors"));
        pe.refresh_preview();
        assert!(pe.preview.is_some());
        crate::ui::pixel_bar::apply_panel_effect(pe);
        let once = pe.pi.img.clone();
        assert_ne!(once, before, "applied");
        assert!(pe.effect_applied && pe.preview.is_none());
        crate::ui::pixel_bar::apply_panel_effect(pe);
        assert_eq!(pe.pi.img, once, "a second Apply does nothing");
        // A change of a setting lets Apply work again.
        pe.effect_applied = false;
        crate::ui::pixel_bar::apply_panel_effect(pe);
        assert_eq!(pe.pi.img, before, "inverted back");
    }

    /// #4374: a layer moved partly past the picture's edge and moved back
    /// comes back whole; a move of its own pixels in between does not
    /// lose what went past the edge.
    #[test]
    fn a_layer_moved_past_the_edge_and_back_comes_back_whole() {
        let (mut app, id) = app_with_picture();
        app.edit_bitmap_inside(id);
        let pe = app.pixel_edit.as_mut().unwrap();
        pe.tool = PixelTool::Move;
        let (w, h) = pe.pi.img.dimensions();
        // Paint a mark in the top left corner.
        for y in 0..3 {
            for x in 0..3 {
                pe.pi.img.put_pixel(x, y, image::Rgba([255, 0, 0, 255]));
            }
        }
        pe.bump();
        let before = pe.pi.img.clone();
        let full = [0, 0, w, h];
        let mv = |dx: f32, dy: f32| crate::pixel_ops::Placement {
            dx,
            dy,
            ..Default::default()
        };
        pe.placement = mv(-5.0, -5.0);
        pe.apply_placement(Some(full));
        assert_eq!(pe.pi.img.get_pixel(0, 0)[3], before.get_pixel(5, 5)[3]);
        pe.placement = mv(2.0, 0.0);
        pe.apply_placement(Some(full));
        pe.placement = mv(3.0, 5.0);
        pe.apply_placement(Some(full));
        assert_eq!(pe.pi.img, before, "the mark came back from past the edge");
        // Undo goes back one move at a time.
        pe.undo();
        assert_eq!(*pe.pi.img.get_pixel(0, 0), *before.get_pixel(5, 5));
    }

    #[test]
    fn page_points_map_to_the_pictures_pixels() {
        let (mut app, id) = app_with_picture();
        assert!(app.edit_bitmap_inside(id));
        let pe = app.pixel_edit.as_ref().unwrap();
        // The top left corner of the picture is (10, 30) on the page.
        let (x, y) = pe.to_px(Point::new(10.0, 30.0));
        assert!(x.abs() < 1e-3 && y.abs() < 1e-3, "{x} {y}");
        let (x, y) = pe.to_px(Point::new(50.0, 10.0));
        assert!((x - 20.0).abs() < 1e-3 && (y - 10.0).abs() < 1e-3);
        let back = pe.to_page(5.0, 5.0);
        assert!((back.x - 20.0).abs() < 1e-6 && (back.y - 20.0).abs() < 1e-6);
    }

    #[test]
    fn finish_puts_the_pixels_back_in_one_undo_step() {
        let (mut app, id) = app_with_picture();
        app.edit_bitmap_inside(id);
        let pe = app.pixel_edit.as_mut().unwrap();
        pe.apply(false, |pi| {
            pixel_edit::fill_selection(pi, [255, 0, 0, 255], 1.0)
        });
        app.finish_pixel_edit();
        assert!(app.pixel_edit.is_none());
        assert_eq!(*pixels(&app, id).get_pixel(3, 3), Rgba([255, 0, 0, 255]));
        app.undo();
        assert_eq!(
            *pixels(&app, id).get_pixel(3, 3),
            Rgba([255, 255, 255, 255])
        );
    }

    #[test]
    fn cancel_and_an_unchanged_finish_leave_the_picture() {
        let (mut app, id) = app_with_picture();
        let rev = app.engine.revision();
        app.edit_bitmap_inside(id);
        app.finish_pixel_edit();
        assert_eq!(app.engine.revision(), rev);
        app.edit_bitmap_inside(id);
        let pe = app.pixel_edit.as_mut().unwrap();
        pe.apply(false, |pi| {
            pixel_edit::fill_selection(pi, [0, 0, 0, 255], 1.0)
        });
        app.cancel_pixel_edit();
        assert_eq!(app.engine.revision(), rev);
        assert_eq!(
            *pixels(&app, id).get_pixel(3, 3),
            Rgba([255, 255, 255, 255])
        );
    }

    #[test]
    fn a_crop_keeps_the_pixels_where_they_were_on_the_page() {
        let (mut app, id) = app_with_picture();
        app.edit_bitmap_inside(id);
        let pe = app.pixel_edit.as_mut().unwrap();
        pe.pi.sel = pixel_edit::rect_mask(20, 10, (10.0, 0.0), (20.0, 5.0));
        assert!(pe.apply(true, pixel_edit::crop_to_selection));
        app.finish_pixel_edit();
        match &app.doc().find_shape(id).unwrap().kind {
            ShapeKind::Bitmap {
                rect,
                width_px,
                height_px,
                ..
            } => {
                assert_eq!((*width_px, *height_px), (10, 5));
                // Right half, top half: x 30..50, y 20..30 mm.
                assert!(
                    (rect.x0 - 30.0).abs() < 1e-9 && (rect.x1 - 50.0).abs() < 1e-9,
                    "{rect:?}"
                );
                assert!(
                    (rect.y0 - 20.0).abs() < 1e-9 && (rect.y1 - 30.0).abs() < 1e-9,
                    "{rect:?}"
                );
            }
            _ => panic!(),
        }
    }

    #[test]
    fn the_page_is_drawn_without_the_picture_while_it_is_edited() {
        let (mut app, id) = app_with_picture();
        assert!(app.pixel_edit_doc().is_none());
        app.edit_bitmap_inside(id);
        let doc = app.pixel_edit_doc().unwrap();
        assert!(!doc.find_shape(id).unwrap().visible);
        assert!(app.doc().find_shape(id).unwrap().visible);
    }

    #[test]
    fn a_linked_picture_stands_alone_after_editing() {
        let (mut app, id) = app_with_picture();
        app.run(Command::SetObjectData {
            shape: id,
            data: vec![("bitmap.link".into(), "/tmp/x.png".into())],
        });
        app.edit_bitmap_inside(id);
        let pe = app.pixel_edit.as_mut().unwrap();
        pe.apply(false, |pi| {
            pixel_edit::fill_selection(pi, [0, 0, 0, 255], 1.0)
        });
        app.finish_pixel_edit();
        assert!(!app
            .doc()
            .find_shape(id)
            .unwrap()
            .data
            .iter()
            .any(|(k, _)| k == "bitmap.link"));
    }

    #[test]
    fn undo_inside_the_editing_goes_back_a_step() {
        let (mut app, id) = app_with_picture();
        app.edit_bitmap_inside(id);
        let pe = app.pixel_edit.as_mut().unwrap();
        pe.apply(false, |pi| {
            pixel_edit::fill_selection(pi, [0, 0, 0, 255], 1.0)
        });
        pe.undo();
        assert_eq!(pe.pi.img.get_pixel(0, 0)[0], 255);
        pe.redo();
        assert_eq!(pe.pi.img.get_pixel(0, 0)[0], 0);
    }

    #[test]
    fn finish_puts_the_layers_together_and_a_locked_layer_keeps_its_pixels() {
        let (mut app, id) = app_with_picture();
        app.edit_bitmap_inside(id);
        let pe = app.pixel_edit.as_mut().unwrap();
        pe.apply_all(true, |pi| {
            pi.add_layer("top");
            Some([0, 0, 20, 10])
        });
        pe.apply(false, |pi| {
            pixel_edit::fill_selection(pi, [0, 0, 255, 255], 1.0)
        });
        pe.pi.layers[1].locked = true;
        assert!(!pe.apply(false, |pi| {
            pixel_edit::fill_selection(pi, [0, 255, 0, 255], 1.0)
        }));
        pe.pi.layers[1].opacity = 0.5;
        app.finish_pixel_edit();
        let q = *pixels(&app, id).get_pixel(3, 3);
        assert!(q[2] == 255 && (120..=135).contains(&q[0]), "{q:?}");
        app.undo();
        assert_eq!(
            *pixels(&app, id).get_pixel(3, 3),
            Rgba([255, 255, 255, 255])
        );
    }

    /// A picture opened with a second layer painted blue, then finished.
    fn finish_with_two_layers(app: &mut App, id: ShapeId) {
        assert!(app.edit_bitmap_inside(id));
        let pe = app.pixel_edit.as_mut().unwrap();
        pe.apply_all(true, |pi| {
            pi.add_layer("top");
            Some([0, 0, 20, 10])
        });
        pe.apply(false, |pi| {
            pixel_edit::fill_selection(pi, [0, 0, 255, 255], 1.0)
        });
        app.finish_pixel_edit();
    }

    #[test]
    fn the_layers_open_again_after_finish_until_the_picture_changes() {
        let (mut app, id) = app_with_picture();
        assert!(app.settings.pixel_keep_layers, "on by default");
        finish_with_two_layers(&mut app, id);
        assert!(app.pixel_edit.is_none());
        assert_eq!(pixels(&app, id).get_pixel(3, 3), &Rgba([0, 0, 255, 255]));
        // Edit Inside again: both layers, the top one in use.
        assert!(app.edit_bitmap_inside(id));
        let pe = app.pixel_edit.as_ref().unwrap();
        assert_eq!(pe.pi.layers.len(), 2);
        assert_eq!(pe.pi.active, 1);
        assert_eq!(
            pe.pi.layer_pixels(0).unwrap().get_pixel(3, 3),
            &Rgba([255, 255, 255, 255])
        );
        assert_eq!(pe.pi.img.get_pixel(3, 3), &Rgba([0, 0, 255, 255]));
        app.cancel_pixel_edit();
        // The finish undone: the picture is another, the layers do not fit.
        app.undo();
        assert!(app.edit_bitmap_inside(id));
        assert_eq!(app.pixel_edit.as_ref().unwrap().pi.layers.len(), 1);
        assert!(
            app.doc().find_shape(id).unwrap().data.is_empty(),
            "nothing in the file"
        );
    }

    #[test]
    fn layers_saved_in_the_file_open_again_and_flattening_for_good_asks_first() {
        let (mut app, id) = app_with_picture();
        app.settings.pixel_keep_layers = false;
        app.settings.pixel_save_layers = true;
        finish_with_two_layers(&mut app, id);
        assert_eq!(app.pixel_kept.len(), 0);
        let data = app.doc().find_shape(id).unwrap().data.clone();
        assert!(data.iter().any(|(k, _)| k == crate::pixel_keep::DATA_KEY));
        assert!(app.edit_bitmap_inside(id));
        assert_eq!(app.pixel_edit.as_ref().unwrap().pi.layers.len(), 2);
        app.cancel_pixel_edit();
        // Kept nowhere: Finish asks, and nothing changes meanwhile.
        app.settings.pixel_save_layers = false;
        assert!(app.edit_bitmap_inside(id));
        let pe = app.pixel_edit.as_mut().unwrap();
        pe.apply(false, |pi| {
            pixel_edit::fill_selection(pi, [0, 255, 0, 255], 1.0)
        });
        app.finish_pixel_edit();
        assert!(matches!(
            app.dialog,
            crate::ui::dialogs::Dialog::ConfirmPixelFlatten { .. }
        ));
        assert!(app.pixel_edit.is_some());
        app.finish_pixel_edit_now();
        assert_eq!(pixels(&app, id).get_pixel(3, 3), &Rgba([0, 255, 0, 255]));
        assert!(
            !app.doc()
                .find_shape(id)
                .unwrap()
                .data
                .iter()
                .any(|(k, _)| k == crate::pixel_keep::DATA_KEY),
            "the old layers no longer fit and go"
        );
        // Told not to ask: it finishes at once.
        app.dialog = crate::ui::dialogs::Dialog::None;
        app.settings.warnings.pixel_flatten = false;
        finish_with_two_layers(&mut app, id);
        assert!(app.pixel_edit.is_none());
    }

    #[test]
    fn quick_mask_turns_painting_into_a_selection() {
        let (mut app, id) = app_with_picture();
        app.edit_bitmap_inside(id);
        let pe = app.pixel_edit.as_mut().unwrap();
        pe.set_quick_mask(true);
        assert_eq!(pe.target, MaskTarget::QuickMask);
        assert!(pe.pi.sel.as_ref().unwrap().pixels().all(|v| v[0] == 0));
        pe.opts.hardness = 1.0;
        pe.opts.opacity = 1.0;
        pe.opts.flow = 1.0;
        pe.opts.size = 6.0;
        let m = pe.target_mask().unwrap().clone();
        pe.mask_stroke = Some(MaskStroke::new(pe.opts, &m, 255));
        pe.mask_to(5.0, 5.0);
        assert_eq!(pe.pi.sel.as_ref().unwrap().get_pixel(5, 5)[0], 255);
        assert_eq!(pe.pi.img.get_pixel(5, 5)[0], 255, "pixels untouched");
        pe.set_quick_mask(false);
        assert_eq!(pe.target, MaskTarget::Pixels);
        assert!(pe.pi.sel.is_some());
        pe.set_quick_mask(true);
        pe.set_selection(Some(image::GrayImage::new(20, 10)));
        pe.set_quick_mask(false);
        assert!(pe.pi.sel.is_none(), "nothing painted, no selection");
    }

    #[test]
    fn an_effect_preview_does_not_change_the_picture_until_applied() {
        let (mut app, id) = app_with_picture();
        app.edit_bitmap_inside(id);
        let pe = app.pixel_edit.as_mut().unwrap();
        pe.effect = Some(crate::fx::new_effect("invert_colors"));
        pe.refresh_preview();
        assert_eq!(pe.preview.as_ref().unwrap().get_pixel(0, 0)[0], 0);
        assert_eq!(pe.pi.img.get_pixel(0, 0)[0], 255);
        let e = pe.effect.clone().unwrap();
        pe.apply(true, |pi| pixel_edit::apply_effect(pi, &e));
        assert_eq!(pe.pi.img.get_pixel(0, 0)[0], 0);
        assert!(pe.preview.is_none());
    }

    #[test]
    fn the_effect_preview_comes_back_after_painting_with_it_open() {
        // #4264: a Burn stroke with Brightness/Contrast open took the
        // preview off until a setting changed.
        let (mut app, id) = app_with_picture();
        app.edit_bitmap_inside(id);
        let pe = app.pixel_edit.as_mut().unwrap();
        pe.effect = Some(crate::fx::new_effect("invert_colors"));
        pe.refresh_preview();
        pe.tool = PixelTool::Burn;
        pe.opts.size = 4.0;
        pe.opts.hardness = 1.0;
        pe.step();
        let mut s = Stroke::new(PixelTool::Burn, pe.opts, &pe.pi, (0.0, 0.0));
        let b = s.to(&mut pe.pi, 5.0, 5.0);
        pe.mark(b);
        assert!(pe.preview.is_none(), "off while painting");
        pe.keep_preview_current(true);
        assert!(pe.preview.is_none(), "not while the button is down");
        pe.keep_preview_current(false);
        let burnt = pe.pi.img.get_pixel(5, 5)[0];
        assert!(burnt < 255);
        let shown = pe.preview.as_ref().expect("the preview is back").get_pixel(5, 5)[0];
        assert_eq!(shown, 255 - burnt, "the effect runs on the burnt pixels");
        // Nothing changed since: it is not made again.
        let rev = pe.preview_rev;
        pe.keep_preview_current(false);
        assert_eq!(pe.preview_rev, rev);
    }

    #[test]
    fn copy_paste_puts_the_pixels_back_where_they_were_and_move_takes_them() {
        // #4263: Ctrl+C, Ctrl+V, then the Move tool.
        let (mut app, id) = app_with_picture();
        app.edit_bitmap_inside(id);
        let pe = app.pixel_edit.as_mut().unwrap();
        pe.apply(false, |pi| {
            for y in 2..5 {
                for x in 3..6 {
                    pi.img.put_pixel(x, y, Rgba([200, 0, 0, 255]));
                }
            }
            Some([0, 0, 20, 10])
        });
        pe.set_selection(pixel_edit::rect_mask(20, 10, (3.0, 2.0), (6.0, 5.0)));
        assert!(pe.copy_pixels(false));
        // Pasted from what was kept (the system clipboard may hold
        // anything in a test run).
        let (img, at) = pe.clip.clone().unwrap();
        assert_eq!(at, (3, 2));
        let name = crate::ui::pixel_bar::new_layer_name(pe);
        assert!(pe.apply_all(true, |pi| pixel_edit::paste_layer_at(pi, name, &img, at)));
        assert_eq!(pe.pi.layers.len(), 2);
        assert!(pe.pi.sel.is_none());
        assert_eq!(*pe.pi.img.get_pixel(3, 2), Rgba([200, 0, 0, 255]));
        assert_eq!(pe.pi.img.get_pixel(0, 0)[3], 0);
        // The Move tool's box is the pasted pixels, not the picture.
        pe.tool = PixelTool::Move;
        assert_eq!(pe.move_box(), [3, 2, 6, 5]);
        pe.placement.dx = 10.0;
        pe.sync_place_preview();
        assert!(pe.preview.is_some(), "the pixels follow the drag");
        pe.apply_placement(None);
        assert!(pe.preview.is_none());
        assert_eq!(*pe.pi.img.get_pixel(13, 2), Rgba([200, 0, 0, 255]));
        assert_eq!(pe.pi.img.get_pixel(3, 2)[3], 0);
        assert_eq!(pe.move_box(), [13, 2, 16, 5]);
        pe.undo();
        assert_eq!(*pe.pi.img.get_pixel(3, 2), Rgba([200, 0, 0, 255]));
    }

    #[test]
    fn a_cut_clears_the_selected_pixels() {
        let (mut app, id) = app_with_picture();
        app.edit_bitmap_inside(id);
        let pe = app.pixel_edit.as_mut().unwrap();
        pe.set_selection(pixel_edit::rect_mask(20, 10, (0.0, 0.0), (4.0, 4.0)));
        assert!(pe.copy_pixels(true));
        assert_eq!(pe.pi.img.get_pixel(1, 1)[3], 0);
        assert_eq!(pe.pi.img.get_pixel(8, 8)[3], 255);
        assert_eq!(pe.clip.as_ref().unwrap().0.dimensions(), (4, 4));
    }

    #[test]
    fn the_move_tool_moves_only_the_selected_pixels_and_the_selection() {
        let (mut app, id) = app_with_picture();
        app.edit_bitmap_inside(id);
        let pe = app.pixel_edit.as_mut().unwrap();
        pe.apply(false, |pi| {
            pi.img.put_pixel(1, 1, Rgba([0, 0, 255, 255]));
            Some([0, 0, 20, 10])
        });
        pe.set_selection(pixel_edit::rect_mask(20, 10, (0.0, 0.0), (3.0, 3.0)));
        pe.tool = PixelTool::Move;
        pe.placement.dx = 5.0;
        pe.apply_placement(None);
        assert_eq!(*pe.pi.img.get_pixel(6, 1), Rgba([0, 0, 255, 255]));
        // What was selected left a clear place; the rest stayed.
        assert_eq!(pe.pi.img.get_pixel(1, 1)[3], 0);
        assert_eq!(*pe.pi.img.get_pixel(15, 8), Rgba([255, 255, 255, 255]));
        assert_eq!(pe.pi.sel_bounds(), Some([5, 0, 8, 3]));
    }

    #[test]
    fn a_warp_previews_then_applies_as_one_undo_step() {
        let (mut app, id) = app_with_picture();
        app.edit_bitmap_inside(id);
        let pe = app.pixel_edit.as_mut().unwrap();
        pe.apply(false, |pi| {
            for y in 0..10 {
                pi.img.put_pixel(4, y, Rgba([0, 0, 0, 255]));
            }
            Some([4, 0, 5, 10])
        });
        let before = pe.pi.img.clone();
        pe.warp_grid = 2;
        pe.start_warp();
        let w = pe.warp.as_mut().unwrap();
        assert_eq!(pe.warp_box, [0, 0, 20, 10]);
        // Every point of the grid moved 3 pixels right.
        for p in w.pts.iter_mut() {
            p.0 += 3.0;
        }
        pe.refresh_warp();
        assert_eq!(pe.preview.as_ref().unwrap().get_pixel(7, 5)[0], 0);
        assert_eq!(pe.pi.img, before, "only previewed");
        pe.cancel_warp();
        assert!(pe.preview.is_none() && pe.warp.is_none());
        pe.start_warp();
        for p in pe.warp.as_mut().unwrap().pts.iter_mut() {
            p.0 += 3.0;
        }
        pe.apply_warp();
        assert_eq!(pe.pi.img.get_pixel(7, 5)[0], 0);
        pe.undo();
        assert_eq!(pe.pi.img, before);
    }

    #[test]
    fn standalone_bitmap_move_grows_the_canvas_instead_of_clipping() {
        let (mut app, id) = app_with_picture();
        app.open_bitmap_editor();
        assert!(app.open_bitmap_pixel_target(id));
        let pe = app.pixel_edit.as_mut().expect("bitmap editor");
        pe.apply(false, |pi| {
            for pixel in pi.img.pixels_mut() {
                *pixel = Rgba([0, 0, 0, 0]);
            }
            pi.img.put_pixel(2, 2, Rgba([255, 0, 0, 255]));
            Some([0, 0, 20, 10])
        });
        pe.tool = PixelTool::Move;
        pe.placement.dx = 25.0;
        pe.apply_placement(None);
        assert_eq!(pe.pi.img.dimensions(), (28, 10));
        assert_eq!(*pe.pi.img.get_pixel(27, 2), Rgba([255, 0, 0, 255]));
    }

    #[test]
    fn standalone_bitmap_selected_pixels_follow_the_drag_using_cached_textures() {
        let (mut app, id) = app_with_picture();
        app.open_bitmap_editor();
        assert!(app.open_bitmap_pixel_target(id));
        let bounds = [16, 2, 20, 5];
        let pe = app.pixel_edit.as_mut().expect("bitmap editor");
        pe.set_selection(pixel_edit::rect_mask(20, 10, (16.0, 2.0), (20.0, 5.0)));
        app.begin_bitmap_free_transform();
        assert!(app.bitmap_free_transform_active());
        let pe = app.pixel_edit.as_mut().expect("bitmap editor");
        pe.move_drag = Some(MoveDrag {
            handle: crate::pixel_ops::BoxHandle::Move,
            from: (18.0, 3.0),
            start: Default::default(),
            b: bounds,
        });
        pe.placement.dx = 7.0;
        pe.sync_place_preview();

        let ctx = egui::Context::default();
        let frame = |app: &App, dx: f32| {
            let edit = app.pixel_edit.as_ref().expect("bitmap editor");
            let screen = |x, y| app.view.to_screen(edit.to_page(x, y));
            let area = egui::Rect::from_two_pos(screen(13.0, -1.0), screen(32.0, 11.0));
            let input = egui::RawInput {
                screen_rect: Some(area),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                crate::canvas::draw_canvas(app, &ui.painter().with_clip_rect(area), area);
            });
            let updates = std::mem::take(&mut out.textures_delta.set);
            out.textures_delta.clear();
            let manager = ctx.tex_manager();
            let manager = manager.read();
            let meshes: Vec<_> = out
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Mesh(mesh) => {
                        let name = manager.meta(mesh.texture_id)?.name.as_str();
                        matches!(name, "bitmap_move_stationary" | "bitmap_move_selection")
                            .then_some((mesh.texture_id, mesh.calc_bounds(), clipped.clip_rect))
                    }
                    _ => None,
                })
                .collect();
            let [(stationary, at, _), (moving, moved_to, clip)] = meshes.as_slice() else {
                panic!("expected a stationary and moving texture, got {meshes:?}");
            };
            assert_eq!(
                *at,
                egui::Rect::from_two_pos(screen(0.0, 0.0), screen(20.0, 10.0))
            );
            assert_eq!(
                *moved_to,
                egui::Rect::from_two_pos(screen(16.0 + dx, 2.0), screen(20.0 + dx, 5.0))
            );
            assert!(moved_to.left() > at.right() && clip.contains_rect(*moved_to));
            ([*stationary, *moving], updates)
        };
        let zoom_1_to_1 = (app.document_dpi() / 25.4) as f32;
        app.view.zoom = 2.0 * zoom_1_to_1;
        let (textures, first) = frame(&app, 7.0);
        assert!(textures.iter().all(|id| first.iter().any(|(loaded, _)| loaded == id)));
        app.view.zoom = 8.0 * zoom_1_to_1;
        assert!(app.show_bitmap_pixel_grid);
        let pe = app.pixel_edit.as_mut().expect("bitmap editor");
        pe.placement.dx = 9.0;
        pe.sync_place_preview();
        let (later_textures, later) = frame(&app, 9.0);
        assert_eq!(textures, later_textures);
        assert!(later.iter().all(|(loaded, _)| !textures.contains(loaded)));

        let pe = app.pixel_edit.as_mut().expect("bitmap editor");
        assert!(!pe.finish_move_drag(), "wait for confirmation after releasing the pointer");
        pe.sync_place_preview();
        assert!(pe.preview.is_none(), "releasing does not resample the image");
        let (pending_textures, pending) = frame(&app, 9.0);
        assert_eq!(textures, pending_textures);
        assert!(pending.iter().all(|(loaded, _)| !textures.contains(loaded)));

        app.step_bitmap_transform(false);
        assert!(app.pixel_edit.as_ref().expect("bitmap editor").placement.is_identity());
        ctx.run_ui(egui::RawInput::default(), |ui| {
            crate::canvas::draw_canvas(&app, ui.painter(), ui.max_rect());
        })
        .textures_delta
        .clear();
        app.step_bitmap_transform(true);
        let (redone_textures, redone) = frame(&app, 9.0);
        assert_eq!(textures, redone_textures);
        assert!(redone.iter().all(|(loaded, _)| !textures.contains(loaded)));

        let pe = app.pixel_edit.as_mut().expect("bitmap editor");
        pe.placement.dx = 8.0;
        pe.sync_place_preview();
        assert!(pe.preview.is_none(), "transform options keep the same source textures");
        let (option_textures, changes) = frame(&app, 8.0);
        assert_eq!(textures, option_textures);
        assert!(changes.iter().all(|(loaded, _)| !textures.contains(loaded)));

        let pe = app.pixel_edit.as_ref().expect("bitmap editor");
        assert_eq!(pe.pi.img.dimensions(), (20, 10));
        assert_eq!(*pe.pi.img.get_pixel(18, 3), Rgba([255; 4]));
    }

    #[test]
    fn standalone_bitmap_selection_rotation_composites_opacity_blend_and_channels() {
        use crate::bitmap_layer_appearance::{self, BlendMode, Change};

        let appearances = [
            Some(Change::Opacity(0.6)),
            Some(Change::Blend(BlendMode::Multiply)),
            None,
        ];
        for change in appearances {
            let (mut app, id) = app_with_picture();
            app.open_bitmap_editor();
            app.view.zoom = (app.document_dpi() / 50.8) as f32;
            if let Some(change) = change {
                assert!(bitmap_layer_appearance::apply(&mut app, id, change));
            }
            assert!(app.open_bitmap_pixel_target(id));
            let ctx = egui::Context::default();
            let channel = if change.is_some() {
                BitmapChannel::Rgb
            } else {
                BitmapChannel::Alpha
            };
            app.set_bitmap_channel(&ctx, channel);
            let bounds = [4, 2, 10, 5];
            let edit = app.pixel_edit.as_mut().expect("bitmap editor");
            edit.set_selection(pixel_edit::rect_mask(20, 10, (4.0, 2.0), (10.0, 5.0)));
            app.begin_bitmap_free_transform();
            let edit = app.pixel_edit.as_mut().expect("bitmap editor");
            edit.placement.angle = 73.0;
            edit.sync_place_preview();
            assert!(edit.preview.is_none());
            let (expected, _) = crate::pixel_ops::place_image(
                &edit.pi.img,
                edit.pi.sel.as_ref(),
                bounds,
                &edit.placement,
            )
            .expect("placed selection");
            assert_ne!(expected, edit.pi.img);
            assert_eq!(*edit.live_bitmap_pixels().expect("composited placement"), expected);

            let stack = app.bitmap_render_stack(channel).expect("bitmap page stack");
            let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(96.0, 96.0));
            let input = egui::RawInput {
                screen_rect: Some(area),
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                crate::canvas::draw_canvas(&app, &ui.painter().with_clip_rect(area), area);
            })
            .textures_delta
            .clear();
            let edit = app.pixel_edit.as_ref().expect("bitmap editor");
            assert!(stack.has_full_preview(edit), "the canvas requests a composited placement");

            app.finish_bitmap_free_transform(false);
            let edit = app.pixel_edit.as_ref().expect("bitmap editor");
            assert_eq!(*edit.live_bitmap_pixels().expect("original pixels"), edit.pi.img);
            assert!(!stack.has_full_preview(edit), "a cancelled preview is obsolete");
        }
    }

    #[test]
    fn standalone_bitmap_selection_moves_beyond_the_picture_without_clipping() {
        let (mut app, id) = app_with_picture();
        app.open_bitmap_editor();
        assert!(app.open_bitmap_pixel_target(id));
        let pe = app.pixel_edit.as_mut().expect("bitmap editor");
        let ink = Rgba([22, 140, 211, 255]);
        assert!(pe.apply(false, |pi| {
            pi.img.put_pixel(0, 8, ink);
            pi.img.put_pixel(1, 9, ink);
            Some([0, 8, 2, 10])
        }));
        pe.set_selection(pixel_edit::rect_mask(20, 10, (0.0, 8.0), (2.0, 10.0)));
        let destination = pe.to_page(-3.0, 12.0);
        let stationary = pe.to_page(10.0, 2.0);
        pe.tool = PixelTool::Move;
        pe.placement.dx = -3.0;
        pe.placement.dy = 4.0;
        pe.apply_placement(None);

        assert_eq!(pe.pi.img.dimensions(), (23, 14));
        assert_eq!(pe.pi.sel_bounds(), Some([0, 12, 2, 14]));
        assert_eq!(*pe.pi.img.get_pixel(0, 12), ink);
        assert_eq!(*pe.pi.img.get_pixel(1, 13), ink);
        assert_eq!(pe.pi.img.get_pixel(3, 8)[3], 0);
        assert_eq!(*pe.pi.img.get_pixel(13, 2), Rgba([255; 4]));
        assert_eq!(pe.to_page(0.0, 12.0), destination);
        assert_eq!(pe.to_page(13.0, 2.0), stationary);

        pe.undo();
        assert_eq!(pe.pi.img.dimensions(), (20, 10));
        assert_eq!(pe.pi.sel_bounds(), Some([0, 8, 2, 10]));
        assert_eq!(*pe.pi.img.get_pixel(0, 8), ink);
        pe.redo();
        assert_eq!(pe.pi.sel_bounds(), Some([0, 12, 2, 14]));

        app.choose_bitmap_tool(PixelTool::Shape);
        let image = pixels(&app, id);
        assert_eq!(image.dimensions(), (23, 14));
        assert_eq!(*image.get_pixel(0, 12), ink);
        assert_eq!(*image.get_pixel(1, 13), ink);
    }

    #[test]
    fn standalone_bitmap_move_leaves_pixels_in_place_if_expansion_is_too_large() {
        let (mut app, id) = app_with_picture();
        app.open_bitmap_editor();
        assert!(app.open_bitmap_pixel_target(id));
        let pe = app.pixel_edit.as_mut().expect("bitmap editor");
        let before = pe.pi.clone();
        let center = pe.ws.center;
        pe.tool = PixelTool::Move;
        pe.placement.dx = -1_000_000.0;
        pe.placement.dy = -1_000_000.0;
        pe.apply_placement(None);

        assert_eq!(pe.pi, before);
        assert_eq!(pe.ws.center, center);
        assert!(!pe.history.can_undo());
    }

    #[test]
    fn standalone_bitmap_switching_pictures_commits_pending_placement() {
        let (mut app, id) = app_with_picture();
        app.open_bitmap_editor();
        let image = RgbaImage::from_pixel(3, 3, Rgba([40, 50, 80, 255]));
        assert!(app.insert_bitmap_picture(image, None));
        let next = app.selection[0];
        assert!(app.open_bitmap_pixel_target(id));
        let edit = app.pixel_edit.as_mut().expect("first picture");
        edit.placement.dx = 4.0;
        let session = edit.session;

        assert!(app.open_bitmap_pixel_target(id));
        assert_eq!(
            app.pixel_edit.as_ref().expect("same picture").session,
            session
        );
        assert!(app.open_bitmap_pixel_target(next));
        assert_eq!(app.pixel_edit.as_ref().expect("next picture").shape, next);
        let moved = pixels(&app, id);
        assert_eq!(moved.dimensions(), (24, 10));
        assert_eq!(*moved.get_pixel(0, 5), Rgba([0, 0, 0, 0]));
        assert_eq!(*moved.get_pixel(23, 5), Rgba([255, 255, 255, 255]));
    }

    #[test]
    fn standalone_bitmap_finishes_a_changed_warp_without_committing_an_identity_grid() {
        let (mut app, id) = app_with_picture();
        app.open_bitmap_editor();
        assert!(app.open_bitmap_pixel_target(id));
        let revision = app.engine.revision();
        app.pixel_edit.as_mut().expect("picture edit").start_warp();
        app.finish_bitmap_workspace_edit();
        assert_eq!(app.engine.revision(), revision);

        assert!(app.open_bitmap_pixel_target(id));
        let edit = app.pixel_edit.as_mut().expect("picture edit");
        edit.start_warp();
        let warp = edit.warp.as_mut().expect("picture warp");
        for p in &mut warp.pts {
            p.0 += 3.0;
        }
        app.finish_bitmap_workspace_edit();
        assert!(app.engine.revision() > revision);
        assert_eq!(pixels(&app, id).get_pixel(0, 5)[3], 0);
    }

    #[test]
    fn standalone_bitmap_blank_layer_is_pickable_after_its_first_paint_is_stored() {
        use crate::ui::bitmap_layer_actions::BLANK_LAYER_KEY;

        let mut app = App::headless();
        app.open_bitmap_editor();
        assert!(app.insert_bitmap_picture(RgbaImage::new(4, 3), None));
        let id = app.selection[0];
        app.run(Command::SetObjectData {
            shape: id,
            data: vec![(BLANK_LAYER_KEY.into(), "1".into())],
        });
        let marked = |app: &App| {
            let shape = app.doc().find_shape(id).expect("picture");
            shape.data.iter().any(|(key, _)| key == BLANK_LAYER_KEY)
        };

        assert!(app.open_bitmap_pixel_target(id));
        let edit = app.pixel_edit.as_mut().expect("clear layer");
        edit.set_selection(pixel_edit::rect_mask(4, 3, (0.0, 0.0), (2.0, 2.0)));
        app.finish_bitmap_workspace_edit();
        assert!(marked(&app));

        assert!(app.open_bitmap_pixel_target(id));
        let edit = app.pixel_edit.as_mut().expect("clear layer");
        let ink = Rgba([100, 50, 150, 255]);
        assert!(edit.apply(false, |pi| {
            pi.img.put_pixel(0, 0, ink);
            Some([0, 0, 1, 1])
        }));
        app.finish_bitmap_workspace_edit();
        assert!(!marked(&app));
        assert_eq!(*pixels(&app, id).get_pixel(0, 0), ink);
    }

    #[test]
    fn standalone_bitmap_rejects_a_picture_on_a_hidden_locked_or_inactive_page_layer() {
        let (mut app, id) = app_with_picture();
        app.open_bitmap_editor();
        let (layer, _) = app.doc().locate(id).expect("picture layer");
        app.run(Command::SetLayerVisible {
            layer,
            visible: false,
        });
        assert!(!app.open_bitmap_pixel_target(id));
        app.run(Command::SetLayerVisible {
            layer,
            visible: true,
        });
        app.run(Command::SetLayerLocked {
            layer,
            locked: true,
        });
        assert!(!app.open_bitmap_pixel_target(id));
        app.run(Command::SetLayerLocked {
            layer,
            locked: false,
        });
        assert!(app.open_bitmap_pixel_target(id));
        app.add_page();
        assert!(!app.open_bitmap_pixel_target(id));
    }

    #[test]
    fn standalone_bitmap_drop_after_paint_adds_an_undoable_page_layer() {
        let (mut app, base) = app_with_picture();
        app.open_bitmap_editor();
        app.select(vec![base]);
        app.choose_bitmap_tool(PixelTool::Brush);
        assert!(!app.bitmap_object_mode());
        assert!(!app.bitmap_contents_open());
        let edit = app.pixel_edit.as_mut().expect("painting the page layer");
        assert_eq!(edit.shape, base);
        let ink = Rgba([9, 20, 30, 255]);
        assert!(edit.apply(false, |pi| {
            pi.img.put_pixel(0, 0, ink);
            Some([0, 0, 1, 1])
        }));
        let drop_point = edit.to_page(4.0, 5.0);
        let image = RgbaImage::from_pixel(3, 2, Rgba([0, 255, 0, 255]));

        assert!(app.insert_bitmap_picture(image.clone(), Some(drop_point)));

        assert!(app.bitmap_object_mode());
        let [placed] = app.selection.as_slice() else {
            panic!("expected the dropped layer to be selected");
        };
        let placed = *placed;
        assert_ne!(placed, base);
        let (layer, index) = app.doc().locate(base).expect("base layer order");
        assert_eq!(app.doc().locate(placed).ok(), Some((layer, index + 1)));
        assert_eq!(pixels(&app, placed), image);
        let bounds = app.selection_bounds().expect("placed layer bounds");
        assert!((bounds.center() - drop_point).hypot() < 1e-6);
        assert_eq!(*pixels(&app, base).get_pixel(0, 0), ink);

        app.undo();
        assert!(app.doc().find_shape(placed).is_none());
        assert_eq!(*pixels(&app, base).get_pixel(0, 0), ink);
        app.redo();
        assert_eq!(pixels(&app, placed), image);
        assert_eq!(app.doc().locate(placed).ok(), Some((layer, index + 1)));
    }

    #[test]
    fn standalone_bitmap_paste_after_paint_adds_a_page_layer() {
        let (mut app, base) = app_with_picture();
        app.open_bitmap_editor();
        app.select(vec![base]);
        app.choose_bitmap_tool(PixelTool::Brush);
        assert!(!app.bitmap_object_mode());
        assert!(!app.bitmap_contents_open());
        let original = pixels(&app, base);
        let image = RgbaImage::from_pixel(3, 2, Rgba([51, 127, 204, 255]));

        app.paste_bitmap_page_content(
            crate::clipboard::ClipboardContent {
                image: Some(image.clone()),
                ..Default::default()
            },
            None,
        );

        assert!(app.bitmap_object_mode());
        let [placed] = app.selection.as_slice() else {
            panic!("expected the pasted layer to be selected");
        };
        assert_ne!(*placed, base);
        assert_eq!(pixels(&app, *placed), image);
        assert_eq!(pixels(&app, base), original);
    }

    #[test]
    fn standalone_bitmap_contents_move_and_paste_keep_the_picture_open() {
        let (mut app, id) = app_with_picture();
        app.open_bitmap_editor();
        assert!(app.open_bitmap_pixel_target(id));
        let edit = app.pixel_edit.as_mut().expect("picture edit");
        edit.open_bitmap_contents();
        edit.clip = Some((
            RgbaImage::from_pixel(2, 2, Rgba([30, 100, 200, 255])),
            (0, 0),
        ));
        let before = edit.pi.layers.len();
        let revision = app.engine.revision();
        app.choose_bitmap_tool(PixelTool::Brush);
        app.choose_bitmap_tool(PixelTool::Move);
        assert_eq!(app.bitmap_contents_picture(), Some(id));
        assert_eq!(
            app.pixel_edit.as_ref().expect("picture edit").tool,
            PixelTool::Move
        );

        PixelCmd::PasteAsLayer.run(&mut app);
        assert_eq!(app.bitmap_contents_picture(), Some(id));
        assert_eq!(app.engine.revision(), revision);
        let edit = app.pixel_edit.as_ref().expect("picture edit");
        assert_eq!(edit.pi.layers.len(), before + 1);
        PixelCmd::Undo.run(&mut app);
        let edit = app.pixel_edit.as_ref().expect("picture edit");
        assert_eq!(edit.pi.layers.len(), before);
    }

    #[test]
    fn standalone_bitmap_paste_keeps_a_picture_dropped_beyond_the_edge() {
        let (mut app, id) = app_with_picture();
        app.open_bitmap_editor();
        assert!(app.open_bitmap_pixel_target(id));
        let img = RgbaImage::from_pixel(30, 20, Rgba([0, 255, 0, 255]));
        let pe = app.pixel_edit.as_mut().expect("bitmap editor");
        pe.open_bitmap_contents();
        let at = pe.to_page(5.0, 4.0);
        let before = app.engine.revision();
        assert!(app.insert_bitmap_picture(img, Some(at)));
        let pe = app.pixel_edit.as_ref().expect("bitmap editor");
        assert_eq!(pe.pi.img.dimensions(), (30, 20));
        assert_eq!(*pe.pi.img.get_pixel(0, 0), Rgba([0, 255, 0, 255]));
        assert_eq!(pe.to_page(15.0, 10.0), at);
        assert!(pe.move_selected);
        assert_eq!(pe.pixel_layer_at(4.0, 4.0), Some(pe.pi.active));
        assert!(pe.bitmap_contents_open());
        assert_eq!(pe.pi.layers.len(), 2);
        assert_eq!(app.engine.revision(), before);
    }

    #[test]
    fn standalone_bitmap_far_drop_places_an_independent_picture_at_the_pointer() {
        let (mut app, id) = app_with_picture();
        app.open_bitmap_editor();
        assert!(app.open_bitmap_pixel_target(id));
        let mut original = pixels(&app, id);
        let ink = Rgba([9, 20, 30, 255]);
        original.put_pixel(0, 0, ink);
        let pe = app.pixel_edit.as_mut().expect("bitmap editor");
        pe.open_bitmap_contents();
        assert!(pe.apply(false, |pi| {
            pi.img.put_pixel(0, 0, ink);
            Some([0, 0, 1, 1])
        }));
        let at = pe.to_page(1_000_000.0, 1_000_000.0);
        let dropped = RgbaImage::from_pixel(3, 2, Rgba([0, 255, 0, 255]));
        assert!(app.insert_bitmap_picture(dropped.clone(), Some(at)));

        assert!(app.bitmap_object_mode());
        assert_eq!(pixels(&app, id), original);
        let picture = app.selection[0];
        assert_ne!(picture, id);
        assert_eq!(pixels(&app, picture), dropped);
        let center = app.selection_bounds().expect("dropped picture").center();
        assert!((center - at).hypot() < 1e-6);
    }

    #[test]
    fn standalone_bitmap_empty_canvas_has_no_move_target() {
        let (mut app, id) = app_with_picture();
        app.open_bitmap_editor();
        assert!(app.open_bitmap_pixel_target(id));
        let pe = app.pixel_edit.as_mut().expect("bitmap editor");
        pe.apply(false, |pi| {
            for pixel in pi.img.pixels_mut() {
                *pixel = Rgba([0, 0, 0, 0]);
            }
            Some([0, 0, 20, 10])
        });
        assert_eq!(pe.move_box(), [0, 0, 0, 0]);
    }

    #[test]
    fn standalone_magic_wand_keeps_pixels_visible_when_selecting() {
        let (mut app, id) = app_with_picture();
        app.open_bitmap_editor();
        assert!(app.open_bitmap_pixel_target(id));
        let pe = app.pixel_edit.as_mut().expect("bitmap editor");
        let before = pe.pi.img.clone();
        pe.tool = PixelTool::MagicWand;
        let mask =
            pixel_edit::similar_mask(&pe.pi.img, 3, 3, pe.opts.tolerance, pe.opts.contiguous)
                .expect("wand mask");
        pe.set_selection(Some(mask));
        assert_eq!(pe.pi.img, before);
    }

    #[test]
    fn a_dragged_shape_is_drawn_as_one_undo_step() {
        let (mut app, id) = app_with_picture();
        app.edit_bitmap_inside(id);
        let pe = app.pixel_edit.as_mut().unwrap();
        pe.tool = PixelTool::Shape;
        pe.opts.color = [255, 0, 0, 255];
        pe.opts.opacity = 1.0;
        pe.drag_from = Some((2.0, 2.0));
        pe.drag_to = Some((12.0, 8.0));
        pixel_release(pe, Modifiers::NONE);
        assert_eq!(*pe.pi.img.get_pixel(6, 5), Rgba([255, 0, 0, 255]));
        assert_eq!(*pe.pi.img.get_pixel(16, 5), Rgba([255, 255, 255, 255]));
        pe.undo();
        assert_eq!(*pe.pi.img.get_pixel(6, 5), Rgba([255, 255, 255, 255]));
    }

    #[test]
    fn the_remove_brush_shows_what_is_painted_then_fills_it_as_one_step() {
        let (mut app, id) = app_with_picture();
        app.edit_bitmap_inside(id);
        let pe = app.pixel_edit.as_mut().unwrap();
        pe.pi.img.put_pixel(10, 5, Rgba([0, 0, 0, 255]));
        pe.opts.size = 4.0;
        pe.opts.hardness = 1.0;
        pe.opts.opacity = 1.0;
        pe.opts.flow = 1.0;
        let m = image::GrayImage::from_pixel(20, 10, image::Luma([255]));
        pe.mask_stroke = Some(MaskStroke::new(pe.opts, &m, 0));
        pe.remove = Some(m);
        pe.mask_to(10.5, 5.5);
        assert_eq!(
            pe.target_mask().unwrap().get_pixel(10, 5)[0],
            0,
            "shown in red"
        );
        let painted = pe.remove.take().unwrap();
        pe.mask_stroke = None;
        let grow_by = pe.opts.remove_grow as u32;
        assert!(pe.apply(false, |pi| pixel_edit::remove_painted(
            pi, &painted, grow_by
        )));
        assert_eq!(*pe.pi.img.get_pixel(10, 5), Rgba([255, 255, 255, 255]));
        assert!(pe.target_mask().is_none());
        pe.undo();
        assert_eq!(*pe.pi.img.get_pixel(10, 5), Rgba([0, 0, 0, 255]));
    }

    #[test]
    fn the_new_selection_tools_select() {
        let (mut app, id) = app_with_picture();
        app.edit_bitmap_inside(id);
        let pe = app.pixel_edit.as_mut().unwrap();
        // Band: the band dragged across.
        pe.tool = PixelTool::BandMask;
        pe.opts.band_soft = 0.0;
        pe.drag_from = Some((5.0, 5.0));
        pe.drag_to = Some((10.0, 5.0));
        pixel_release(pe, Modifiers::NONE);
        let sel = pe.pi.sel.clone().unwrap();
        assert_eq!(sel.get_pixel(7, 2)[0], 255);
        assert_eq!(sel.get_pixel(15, 2)[0], 0);
        // Freehand: clicked corners closed; Shift+Ctrl keeps where only
        // one of the two is.
        pe.tool = PixelTool::FreehandMask;
        pe.lasso = vec![(0.0, 0.0), (8.0, 0.0), (8.0, 10.0), (0.0, 10.0)];
        let m = Modifiers::SHIFT | Modifiers::CTRL;
        close_freehand(pe, select_mode(pe.opts.sel_mode, m));
        let sel = pe.pi.sel.clone().unwrap();
        assert_eq!(sel.get_pixel(2, 5)[0], 255, "only the freehand");
        assert_eq!(sel.get_pixel(7, 5)[0], 0, "both");
        assert_eq!(sel.get_pixel(9, 5)[0], 255, "only the band");
        assert!(pe.lasso.is_empty());
        // The mode on the bar when no key is held.
        pe.opts.sel_mode = SelectMode::Subtract;
        assert_eq!(
            select_mode(pe.opts.sel_mode, Modifiers::NONE),
            SelectMode::Subtract
        );
        assert_eq!(
            select_mode(pe.opts.sel_mode, Modifiers::SHIFT),
            SelectMode::Add
        );
    }

    #[test]
    fn layer_fade_fades_the_layer_in_one_step() {
        let (mut app, id) = app_with_picture();
        app.edit_bitmap_inside(id);
        let pe = app.pixel_edit.as_mut().unwrap();
        pe.tool = PixelTool::LayerFade;
        pe.drag_from = Some((0.0, 5.0));
        pe.drag_to = Some((20.0, 5.0));
        pixel_release(pe, Modifiers::NONE);
        assert!(pe.pi.img.get_pixel(19, 5)[3] < 30);
        pe.undo();
        assert_eq!(pe.pi.img.get_pixel(19, 5)[3], 255);
    }

    #[test]
    fn the_liquify_tools_each_move_the_pixels_their_way() {
        use crate::pixel_liquify::LiquifyMode as M;
        let chosen = M::Bloat;
        assert_eq!(
            PixelTool::Liquify.liquify_mode(chosen, false),
            Some(M::Bloat)
        );
        assert_eq!(PixelTool::Smear.liquify_mode(chosen, false), Some(M::Push));
        assert_eq!(
            PixelTool::Twirl.liquify_mode(chosen, false),
            Some(M::TwirlRight)
        );
        assert_eq!(
            PixelTool::Twirl.liquify_mode(chosen, true),
            Some(M::TwirlLeft)
        );
        assert_eq!(
            PixelTool::Attract.liquify_mode(chosen, false),
            Some(M::Pinch)
        );
        assert_eq!(PixelTool::Repel.liquify_mode(chosen, false), Some(M::Bloat));
        assert_eq!(PixelTool::Brush.liquify_mode(chosen, false), None);
    }

    /// #4369: a layer's style shows when the layers are put together,
    /// stays changeable (off again leaves the pixels as they were), is
    /// copied with the layer and becomes pixels on Merge Down.
    #[test]
    fn layer_styles_show_live_and_merge_down_keeps_them() {
        let (mut app, id) = app_with_picture();
        app.edit_bitmap_inside(id);
        let pe = app.pixel_edit.as_mut().unwrap();
        pe.pi.add_layer("top");
        let (w, h) = pe.pi.img.dimensions();
        pe.pi.img = RgbaImage::new(w, h);
        for y in 3..7 {
            for x in 6..12 {
                pe.pi.img.put_pixel(x, y, Rgba([255, 0, 0, 255]));
            }
        }
        let plain = pe.pi.composite();
        let mut st = crate::pixel_style::LayerStyle::default();
        st.stroke.on = true;
        st.stroke.size = 2.0;
        st.stroke.color = [0, 0, 255];
        let i = pe.pi.active;
        pe.pi.layers[i].style = Some(st);
        assert!(pe.pi.is_layered());
        let styled = pe.pi.composite();
        assert_eq!(styled.get_pixel(5, 4), &Rgba([0, 0, 255, 255]), "outline left of the red");
        assert_eq!(styled.get_pixel(8, 4), &Rgba([255, 0, 0, 255]));
        // A part of the picture is styled as the whole is.
        let part = pe.pi.composite_region([4, 2, 8, 6], None).unwrap();
        assert_eq!(part.get_pixel(1, 2), styled.get_pixel(5, 4));
        pe.pi.layers[i].style.as_mut().unwrap().on = false;
        assert_eq!(pe.pi.composite(), plain);
        pe.pi.layers[i].style.as_mut().unwrap().on = true;
        pe.pi.duplicate_layer("copy");
        assert!(pe.pi.layers[pe.pi.active].style.is_some());
        pe.pi.delete_layer();
        assert!(pe.pi.merge_down());
        assert_eq!(pe.pi.img.get_pixel(5, 4), &Rgba([0, 0, 255, 255]));
    }

    /// #4370: the Text tool's layer keeps its text: changing it draws it
    /// again, painting on it makes it pixels, an empty one goes when the
    /// typing ends, and it is saved with the layers.
    #[test]
    fn text_layers_stay_text_until_painted_and_empty_ones_go() {
        tracedraw_text::install();
        let (mut app, id) = app_with_picture();
        app.edit_bitmap_inside(id);
        let pe = app.pixel_edit.as_mut().unwrap();
        let n = pe.pi.layers.len();
        pe.tool = PixelTool::Text;
        pe.start_text(2.0, 8.0);
        assert_eq!(pe.pi.layers.len(), n + 1);
        assert!(pe.text_edit.is_some() && pe.active_text().is_some());
        // Nothing typed: the layer goes when the typing ends.
        pe.end_text();
        assert_eq!(pe.pi.layers.len(), n);
        pe.start_text(2.0, 8.0);
        pe.change_text(|t| {
            t.text = "Hi".into();
            t.size = 8.0;
        });
        pe.end_text();
        assert_eq!(pe.pi.layers.len(), n + 1);
        let i = pe.pi.active;
        assert_eq!(pe.pi.layers[i].name, "Hi");
        let text = pe.active_text().cloned().unwrap();
        let png = crate::bitmap_fx::encode(&pe.pi.composite()).unwrap();
        let saved = crate::pixel_keep::save(&pe.pi, &png).unwrap();
        let (layers, _) = crate::pixel_keep::load(&saved, &png).unwrap();
        assert_eq!(layers[i].text.as_ref(), Some(&text));
        // Moved as a whole by the Move tool: still text, further right.
        pe.placement.dx = 3.0;
        pe.apply_placement(None);
        assert_eq!(pe.active_text().unwrap().at.0, text.at.0 + 3.0);
        // An effect on its pixels makes it plain pixels.
        pe.apply(false, |pi| pixel_edit::fill_selection(pi, [0, 0, 0, 255], 1.0));
        assert!(pe.active_text().is_none());
        pe.undo();
        assert!(pe.active_text().is_some(), "undo brings the text back");
    }

    /// #4394: the clone brush copies its source mirrored when asked, and
    /// from every layer onto a clear one.
    #[test]
    fn the_clone_brush_mirrors_and_copies_from_all_layers() {
        let mut pi = PixelImage::new(RgbaImage::from_fn(40, 10, |x, _| {
            if x < 20 {
                Rgba([x as u8 * 10, 0, 0, 255])
            } else {
                Rgba([0, 0, 0, 255])
            }
        }));
        let mut opts = BrushOpts { size: 9.0, hardness: 1.0, flow: 1.0, ..Default::default() };
        opts.clone_flip_h = true;
        let xform = pixel_edit::CloneXform {
            anchor: (30.5, 5.5),
            src: (10.5, 5.5),
            angle: 0.0,
            scale: 1.0,
            flip_h: true,
            flip_v: false,
        };
        let mut s = Stroke::new(PixelTool::Clone, opts, &pi, (-20.0, 0.0)).with_clone(xform, None);
        s.to(&mut pi, 30.5, 5.5);
        // Right of the anchor comes from left of the source: mirrored.
        assert_eq!(pi.img.get_pixel(32, 5)[0], 80);
        assert_eq!(pi.img.get_pixel(28, 5)[0], 120);
        // From all layers onto a clear layer.
        pi.add_layer("clone");
        let all = std::rc::Rc::new(pi.composite());
        let plain = pixel_edit::CloneXform { flip_h: false, ..xform };
        let mut s = Stroke::new(PixelTool::Clone, opts, &pi, (-20.0, 0.0)).with_clone(plain, Some(all));
        s.to(&mut pi, 30.5, 5.5);
        assert_eq!(pi.img.get_pixel(30, 5), &Rgba([100, 0, 0, 255]));
        assert_eq!(pi.img.get_pixel(5, 5)[3], 0, "the rest stays clear");
        assert_eq!(pi.layers[0].img.get_pixel(5, 5), &Rgba([50, 0, 0, 255]), "beneath unchanged");
    }

    /// #4391 #4393: the selection's commands from the right-click menu:
    /// a stroke along its edge, expand and contract by the pixels asked,
    /// and the tool's feather on new selections.
    #[test]
    fn selection_stroke_expand_contract_and_feather() {
        let (mut app, id) = app_with_picture();
        app.edit_bitmap_inside(id);
        let pe = app.pixel_edit.as_mut().unwrap();
        let (w, h) = pe.pi.img.dimensions();
        let m = pixel_edit::rect_mask(w, h, (6.0, 3.0), (14.0, 7.0)).unwrap();
        pe.set_selection(Some(m.clone()));
        let ask = PxAsk {
            cmd: PixelCmd::StrokeSelection,
            px: 1.0,
            color: [0, 0, 0, 255],
            opacity: 1.0,
            at: crate::pixel_style::StrokeAt::Outside,
            pos: None,
        };
        crate::ui::pixel_canvas::run_asked(&mut app, ask);
        let pe = app.pixel_edit.as_mut().unwrap();
        assert_eq!(pe.pi.img.get_pixel(5, 4), &Rgba([0, 0, 0, 255]));
        assert_eq!(pe.pi.img.get_pixel(8, 4), &Rgba([255, 255, 255, 255]));
        let ask = PxAsk { cmd: PixelCmd::Expand, px: 2.0, ..ask };
        crate::ui::pixel_canvas::run_asked(&mut app, ask);
        let pe = app.pixel_edit.as_mut().unwrap();
        assert_eq!(pe.pi.sel.as_ref().unwrap().get_pixel(4, 4)[0], 255);
        let ask = PxAsk { cmd: PixelCmd::Contract, px: 3.0, ..ask };
        crate::ui::pixel_canvas::run_asked(&mut app, ask);
        let pe = app.pixel_edit.as_mut().unwrap();
        let sel = pe.pi.sel.clone().unwrap();
        assert_eq!(sel.get_pixel(6, 4)[0], 0);
        assert_eq!(sel.get_pixel(10, 5)[0], 255);
        // The tool's feather softens a new selection's edge.
        pe.set_selection(None);
        pe.opts.sel_feather = 2.0;
        pe.select_new(m, SelectMode::Replace);
        let v = pe.pi.sel.as_ref().unwrap().get_pixel(6, 5)[0];
        assert!(v > 0 && v < 255, "{v}");
    }
}
