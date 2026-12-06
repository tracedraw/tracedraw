//! Editing and previewing a standalone bitmap layer style in a single undo step.

use super::super::bitmap_layers::selected_picture;
use super::style_sampling::{self, Sampling};
use super::{editable_picture, has_fill_settings, style_listing, Effect};
use crate::app::{App, EditorKind};
use crate::bitmap_layer_appearance::{self, Appearance};
use crate::bitmap_layer_locks::Lock;
use crate::i18n::tr;
use crate::pixel_edit::{Dirty, PixelImage};
use crate::pixel_edit_app::{BitmapBackup, BitmapPageImage};
use crate::pixel_style::{BevelStyle, LayerStyle, StrokeAt};
use image::RgbaImage;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{mpsc, Mutex};
use std::task::Poll;
use tracedraw_core::{Command, Document, PageId, Shape, ShapeId};

static EDITS: AtomicU64 = AtomicU64::new(0);
static PREVIEWS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, PartialEq)]
enum Target {
    Picture(ShapeId),
    Pixels {
        session: u64,
        layer: usize,
        revision: Option<(u64, (u64, u64, bool))>,
    },
}

impl Target {
    fn current(app: &App) -> Option<Self> {
        if app.editor != EditorKind::Bitmap || app.bitmap_free_transform_active() {
            return None;
        }
        if app.bitmap_object_mode() {
            let id = selected_picture(app)?;
            return editable_picture(app, id).then_some(Self::Picture(id));
        }
        Self::pixel_layer(app, app.pixel_edit.as_deref()?.pi.active)
    }

    fn pixel_layer(app: &App, index: usize) -> Option<Self> {
        if app.editor != EditorKind::Bitmap || app.bitmap_free_transform_active() {
            return None;
        }
        let edit = app.pixel_edit.as_deref()?;
        let layer = edit.pi.layers.get(index)?;
        (edit.edits_pixels()
            && !edit.bitmap_components_locked()
            && !layer.locked
            && layer.adjust.is_none()
            && layer.visible
            && (!edit.edits_document_picture() || editable_picture(app, edit.shape)))
        .then_some(Self::Pixels {
            session: edit.session,
            layer: index,
            revision: edit.bitmap_thumbnail_revision(),
        })
    }
}

#[derive(Clone, Copy)]
struct Binding {
    drawing: u64,
    window: usize,
    page: PageId,
    revision: u64,
    target: Target,
    scope: Scope,
}

#[derive(Clone, Copy)]
enum Scope {
    Selection,
    ExplicitPicture(Option<LivePicture>),
    Visibility(Option<LivePicture>),
    PixelVisibility { active: usize },
}

#[derive(Clone, Copy, PartialEq)]
struct LivePicture {
    session: u64,
    layer: usize,
    revision: u64,
    pending: Option<(u64, u64)>,
}

impl Binding {
    fn new(app: &App) -> Option<Self> {
        Some(Self::for_target(
            app,
            Target::current(app)?,
            Scope::Selection,
        ))
    }

    fn for_target(app: &App, target: Target, scope: Scope) -> Self {
        Self {
            drawing: app.engine.instance(),
            window: app.active_doc,
            page: app.page,
            revision: app.engine.revision(),
            target,
            scope,
        }
    }

    fn reads_live_picture(self) -> bool {
        matches!(
            self.scope,
            Scope::ExplicitPicture(Some(_)) | Scope::Visibility(Some(_))
        )
    }

    fn applies_to_pixels(self) -> bool {
        matches!(self.scope, Scope::Visibility(Some(_)))
            || matches!(self.target, Target::Pixels { .. })
    }

    fn valid(self, app: &App) -> bool {
        self.drawing == app.engine.instance()
            && self.window == app.active_doc
            && self.page == app.page
            && self.revision == app.engine.revision()
            && match (self.scope, self.target) {
                (Scope::ExplicitPicture(live), Target::Picture(id)) => {
                    picture_style_enabled(app, id) && live == live_picture_target(app, id)
                }
                (Scope::Visibility(live), Target::Picture(id)) => {
                    visibility_editable(app, id) && live == live_picture_target(app, id)
                }
                (Scope::PixelVisibility { active }, Target::Pixels { layer, .. }) => {
                    app.pixel_edit
                        .as_deref()
                        .is_some_and(|edit| edit.pi.active == active)
                        && Some(self.target) == Target::pixel_layer(app, layer)
                }
                _ => Some(self.target) == Target::current(app),
            }
    }
}

pub(in crate::ui) fn picture_style_enabled(app: &App, id: ShapeId) -> bool {
    app.editor == EditorKind::Bitmap
        && !app.bitmap_free_transform_active()
        && !app.engine.in_preview()
        && selected_picture(app) == Some(id)
        && (app.bitmap_object_mode()
            || app.pixel_edit.as_deref().is_some_and(|edit| {
                edit.edits_document_picture() && edit.shape == id && picture_pixels_settled(edit)
            }))
        && editable_picture(app, id)
}

pub(in crate::ui) fn visibility_editable(app: &App, id: ShapeId) -> bool {
    app.editor == EditorKind::Bitmap
        && !app.bitmap_free_transform_active()
        && app.pixel_edit.as_deref().is_none_or(|edit| {
            !edit.edits_document_picture() || edit.shape != id || picture_pixels_settled(edit)
        })
        && app.doc().shape(id).is_ok_and(|(layer, shape)| {
            layer.visible
                && !layer.locked
                && shape.visible
                && !shape.locked
                && matches!(shape.kind, tracedraw_core::ShapeKind::Bitmap { .. })
                && !crate::bitmap_layer_kind::is_embedded(shape)
                && !tracedraw_render::is_bitmap_adjustment(shape)
        })
        && !app.bitmap_layer_is_locked(id, Lock::Pixels)
        && !app.bitmap_layer_is_locked(id, Lock::Transparency)
}

fn picture_pixels_settled(edit: &crate::pixel_edit_app::PixelEdit) -> bool {
    edit.placement.is_identity() && edit.warp.is_none()
}

fn live_picture_target(app: &App, id: ShapeId) -> Option<LivePicture> {
    let edit = app
        .pixel_edit
        .as_ref()
        .filter(|edit| edit.edits_document_picture() && edit.shape == id)?;
    Some(LivePicture {
        session: edit.session,
        layer: edit.pi.active,
        revision: edit.rev.get(),
        pending: edit.bitmap_backup_revision(),
    })
}

#[derive(Clone)]
pub(super) struct Opening {
    binding: Binding,
    ready: Option<StyleEdit>,
    #[cfg(not(target_arch = "wasm32"))]
    job: Option<Worker<StyleEdit>>,
}

impl Opening {
    pub(super) fn new(app: &App, ctx: &egui::Context) -> Option<Self> {
        Self::for_binding(app, ctx, Binding::new(app)?)
    }

    pub(super) fn for_picture(app: &App, ctx: &egui::Context, id: ShapeId) -> Option<Self> {
        let binding = Binding::for_target(
            app,
            Target::Picture(id),
            Scope::ExplicitPicture(live_picture_target(app, id)),
        );
        if !binding.valid(app) {
            return None;
        }
        Self::for_binding(app, ctx, binding)
    }

    pub(super) fn for_visibility(app: &App, ctx: &egui::Context, id: ShapeId) -> Option<Self> {
        let binding = Binding::for_target(
            app,
            Target::Picture(id),
            Scope::Visibility(live_picture_target(app, id)),
        );
        if !binding.valid(app) {
            return None;
        }
        Self::for_binding(app, ctx, binding)
    }

    pub(super) fn for_pixel_visibility(
        app: &App,
        ctx: &egui::Context,
        index: usize,
    ) -> Option<Self> {
        let target = Target::pixel_layer(app, index)?;
        let active = app.pixel_edit.as_deref()?.pi.active;
        let binding = Binding::for_target(app, target, Scope::PixelVisibility { active });
        Self::for_binding(app, ctx, binding)
    }

    fn for_binding(app: &App, ctx: &egui::Context, binding: Binding) -> Option<Self> {
        #[cfg(not(target_arch = "wasm32"))]
        if let (Target::Picture(id), false) = (binding.target, binding.reads_live_picture()) {
            let load = BitmapBackup::layer_style_picture_source(app, id);
            let doc = app.engine.shared_document();
            let dpi = app.document_dpi();
            let grow = !app.bitmap_layer_is_locked(id, Lock::Position);
            let job = start_worker(
                ctx,
                "bitmap-layer-style-source",
                &STYLE_WRITE_WORK,
                move |needed| {
                    let snapshot = load()?;
                    if !needed() {
                        return None;
                    }
                    StyleEdit::from_snapshot(binding, snapshot, &doc, id, grow, dpi)
                },
            );
            return Some(Self {
                binding,
                ready: None,
                job,
            });
        }
        #[cfg(target_arch = "wasm32")]
        let _ = ctx;
        Some(Self {
            binding,
            ready: StyleEdit::from_app(app, binding),
            #[cfg(not(target_arch = "wasm32"))]
            job: None,
        })
    }

    pub(super) fn valid(&self, app: &App) -> bool {
        self.binding.valid(app)
    }

    pub(super) fn poll(&mut self) -> Poll<Option<StyleEdit>> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(job) = &self.job {
            return poll_worker(job);
        }
        Poll::Ready(self.ready.take())
    }
}

#[derive(Clone)]
pub(super) struct StyleEdit {
    id: u64,
    binding: Binding,
    snapshot: Arc<BitmapBackup>,
    sampling: Sampling,
    repair_legacy_style: bool,
    grow: bool,
    whole_picture: bool,
    styled_fill: bool,
    configured_effects: u16,
    original_style: LayerStyle,
    original_appearance: Appearance,
    pub style: LayerStyle,
    pub appearance: Appearance,
}

impl StyleEdit {
    pub(super) fn enabled(app: &App) -> bool {
        Target::current(app).is_some()
    }

    #[cfg(test)]
    pub(super) fn new(app: &App) -> Option<Self> {
        Self::from_app(app, Binding::new(app)?)
    }

    fn from_app(app: &App, binding: Binding) -> Option<Self> {
        let (shape, grow, snapshot) = match binding.target {
            Target::Picture(id) if binding.reads_live_picture() => {
                let edit = app.pixel_edit.as_deref()?;
                let snapshot = edit.bitmap_snapshot()?;
                let snapshot = if binding.applies_to_pixels() {
                    snapshot
                } else {
                    snapshot.finish_live_text()
                };
                (id, !edit.bitmap_locked(Lock::Position), snapshot)
            }
            Target::Picture(id) => (
                id,
                !app.bitmap_layer_is_locked(id, Lock::Position),
                BitmapBackup::layer_style_picture(app, id)?,
            ),
            Target::Pixels { .. } => {
                let edit = app.pixel_edit.as_deref()?;
                (
                    edit.shape,
                    !edit.bitmap_locked(Lock::Position),
                    edit.bitmap_snapshot()?,
                )
            }
        };
        Self::from_snapshot(
            binding,
            snapshot,
            app.doc(),
            shape,
            grow,
            app.document_dpi(),
        )
    }

    fn from_snapshot(
        binding: Binding,
        snapshot: BitmapBackup,
        doc: &Document,
        shape: ShapeId,
        grow: bool,
        dpi: f64,
    ) -> Option<Self> {
        let shape = doc.find_shape(shape);
        let grow = grow && !shape.is_some_and(has_fill_settings);
        let pixels = snapshot.pixels();
        let (mut style, appearance, whole_picture, styled_fill, configured_effects) = match binding
            .target
        {
            Target::Picture(_) => {
                let shape = shape?;
                let whole_picture = pixels.layers.len() > 1 || pixels.bitmap_object_style.is_some();
                let mut appearance = bitmap_layer_appearance::appearance(shape);
                let mut configured_effects = style_listing::configured_mask(shape);
                let (style, styled_fill) = if whole_picture {
                    if let Some(style) = pixels.bitmap_object_style {
                        (style, true)
                    } else {
                        appearance.fill = bitmap_layer_appearance::outer_fill(shape);
                        (default_style(), false)
                    }
                } else {
                    let layer = pixels.layers.get(pixels.active)?;
                    configured_effects |= layer.configured_style_effects;
                    let style = layer.style.unwrap_or_else(default_style);
                    let styled_fill = bitmap_layer_appearance::styled_fill(shape).is_some();
                    if !styled_fill {
                        appearance.fill *= f64::from(style.fill_opacity);
                    }
                    (style, styled_fill)
                };
                if binding.applies_to_pixels() {
                    appearance.fill = f64::from(style.fill_opacity);
                }
                (
                    style,
                    appearance,
                    whole_picture,
                    styled_fill,
                    configured_effects,
                )
            }
            Target::Pixels { layer, .. } => {
                let layer = pixels.layers.get(layer)?;
                let style = layer.style.unwrap_or_else(default_style);
                (
                    style,
                    Appearance {
                        blend: layer.merge,
                        opacity: f64::from(layer.opacity),
                        fill: f64::from(style.fill_opacity),
                    },
                    false,
                    false,
                    layer.configured_style_effects,
                )
            }
        };
        // A live session keeps its pixel grid, selection and mask aligned.
        let picture = !binding.applies_to_pixels();
        let sampling = Sampling::new(&snapshot, dpi, picture);
        let repair_legacy_style = if picture {
            let in_document_units =
                shape.is_some_and(bitmap_layer_appearance::style_uses_document_units);
            if in_document_units {
                style = sampling.document_style(style);
            }
            !in_document_units && sampling.corrects_legacy_style(style)
        } else {
            false
        };
        Some(Self {
            id: EDITS.fetch_add(1, Ordering::Relaxed),
            binding,
            snapshot: Arc::new(snapshot),
            sampling,
            repair_legacy_style,
            grow,
            whole_picture,
            styled_fill,
            configured_effects: configured_effects | style_listing::enabled_mask(&style),
            original_style: style,
            original_appearance: appearance,
            style,
            appearance,
        })
    }

    pub(super) fn valid(&self, app: &App) -> bool {
        self.binding.valid(app)
    }

    #[cfg(test)]
    pub(super) fn apply(self, app: &mut App) {
        if self.valid(app) && self.changed() {
            let applied = self.prepare(app.engine.shared_document(), None, &|| true);
            commit(app, applied);
        }
    }

    fn prepare(
        &self,
        mut doc: Arc<Document>,
        preview: Option<&StylePreview>,
        needed: &dyn Fn() -> bool,
    ) -> Option<AppliedStyle> {
        if self.binding.applies_to_pixels() {
            let preview = match preview {
                Some(preview) => preview.clone(),
                None => self.build_preview(doc, needed)?,
            };
            let layer = match self.binding.target {
                Target::Pixels { layer, .. } => Some(layer),
                Target::Picture(_) => None,
            };
            return Some(AppliedStyle::Pixels { preview, layer });
        }
        let Target::Picture(id) = self.binding.target else {
            return None;
        };
        let live = match self.binding.scope {
            Scope::ExplicitPicture(live) => live,
            _ => None,
        };
        let mut pending_pixels = Vec::new();
        if live.is_some_and(|live| live.pending.is_some()) {
            pending_pixels = self.snapshot.edited_picture_commands(&doc)?;
            if !needed() {
                return None;
            }
            let doc = Arc::make_mut(&mut doc);
            for command in &pending_pixels {
                command.apply(doc).ok()?;
            }
        }
        let styled = preview.and_then(|preview| preview.styled.as_deref());
        Some(AppliedStyle::Picture {
            pending_pixels,
            style: self.prepare_picture(&doc, id, styled, needed)?,
            close_session: live.is_some(),
        })
    }

    pub(super) fn has_effect(&self, effect: Effect) -> bool {
        self.configured_effects & effect.bit() != 0 || effect.enabled(&self.style)
    }

    fn changed(&self) -> bool {
        self.repair_legacy_style
            || self.style != self.original_style
            || self.appearance != self.original_appearance
    }

    fn prepare_picture(
        &self,
        doc: &Document,
        id: ShapeId,
        styled: Option<&StyledPixels>,
        needed: &dyn Fn() -> bool,
    ) -> Option<Vec<Command>> {
        let shape = doc.find_shape(id)?;
        let mut commands =
            bitmap_layer_appearance::options_commands(shape, self.picture_appearance(shape));
        if self.picture_renders_style() {
            let rendered;
            let styled = match styled {
                Some(styled) => styled,
                None => {
                    rendered = self.render_pixels()?;
                    &rendered
                }
            };
            if !needed() {
                return None;
            }
            let snapshot = self.snapshot.resampled(styled.grid);
            let mut style_commands = snapshot.layer_style_commands_with_composite(
                doc,
                &styled.pixels,
                self.appearance.fill,
                styled.composite(),
                styled.passes.as_deref(),
            )?;
            let configured = self.configured_effects | style_listing::enabled_mask(&self.style);
            if configured != 0 {
                for command in &mut style_commands {
                    if let Command::SetObjectData { data, .. } = command {
                        style_listing::store_configured(data, configured);
                    }
                }
            }
            commands.extend(style_commands);
        }
        Some(commands)
    }

    fn render_pixels(&self) -> Option<StyledPixels> {
        let mut pixels = self.snapshot.pixels().clone();
        let (grid, style) = self.sampling.plan(self.style);
        style_sampling::resample(&mut pixels, grid);
        self.update_pixels(&mut pixels, style);
        let (composite, passes) = if let Some((image, passes)) = pixels.render_bitmap_style_passes()
        {
            (Some(Arc::new(image)), passes.map(Arc::new))
        } else if pixels.is_bitmap_layered() {
            let (width, height) = pixels.img.dimensions();
            (
                Some(Arc::new(
                    pixels.composite_bitmap_region([0, 0, width, height], None)?,
                )),
                None,
            )
        } else {
            (None, None)
        };
        Some(StyledPixels {
            pixels: Arc::new(pixels),
            grid,
            composite,
            passes,
        })
    }

    fn preview_key(&self) -> PreviewKey {
        PreviewKey {
            edit: self.id,
            style: self.style,
            appearance: self.appearance,
        }
    }

    fn update_pixels(&self, pixels: &mut PixelImage, mut style: LayerStyle) -> Option<Dirty> {
        style.fill_opacity = self.appearance.fill.clamp(0.0, 1.0) as f32;
        if self.whole_picture {
            if !self.repair_legacy_style && pixels.bitmap_object_style == Some(style) {
                return None;
            }
            if self.grow {
                let padding = outside_padding(style);
                if padding > 0 {
                    let bounds = pixels
                        .composite_bitmap_layers([0, 0, pixels.width(), pixels.height()], None)
                        .as_deref()
                        .and_then(crate::bitmap_paint_bounds::occupied);
                    grow_for_style(pixels, padding, bounds);
                }
            }
            pixels.bitmap_object_style = Some(style);
            return Some([0, 0, pixels.width(), pixels.height()]);
        }
        let index = match self.binding.target {
            Target::Picture(_) => pixels.active,
            Target::Pixels { layer, .. } => layer,
        };
        let layer = pixels.layers.get_mut(index)?;
        let (merge, opacity) = match self.binding.target {
            Target::Picture(_) => (layer.merge, layer.opacity),
            Target::Pixels { .. } => (
                self.appearance.blend,
                self.appearance.opacity.clamp(0.0, 1.0) as f32,
            ),
        };
        let configured = self.configured_effects | style_listing::enabled_mask(&self.style);
        let style_value =
            (configured != 0 || self.style != default_style() || style.fill_opacity != 1.0)
                .then_some(style);
        if !self.repair_legacy_style
            && layer.style == style_value
            && layer.configured_style_effects == configured
            && merge == layer.merge
            && opacity == layer.opacity
        {
            return None;
        }
        layer.style = style_value;
        layer.configured_style_effects = configured;
        layer.merge = merge;
        layer.opacity = opacity;
        let padding = outside_padding(style);
        if self.grow && padding > 0 {
            let bounds = pixels
                .layer_pixels(index)
                .and_then(crate::bitmap_paint_bounds::occupied);
            grow_for_style(pixels, padding, bounds);
        }
        Some([0, 0, pixels.width(), pixels.height()])
    }

    fn build_preview(&self, doc: Arc<Document>, needed: &dyn Fn() -> bool) -> Option<StylePreview> {
        let (mut image, styled) = if self.only_changes_picture_appearance() {
            (
                BitmapPageImage {
                    document: doc,
                    revision: 0,
                    pixels: None,
                },
                None,
            )
        } else {
            let styled = self.render_pixels()?;
            if !needed() {
                return None;
            }
            let adjusted;
            let snapshot = if self.binding.applies_to_pixels() {
                self.snapshot.as_ref()
            } else {
                adjusted = self.snapshot.resampled(styled.grid);
                &adjusted
            };
            let image = snapshot.layer_style_preview_with_composite(
                &doc,
                &styled.pixels,
                styled.composite(),
                styled.passes.clone(),
            )?;
            (image, Some(Arc::new(styled)))
        };
        if let (Target::Picture(id), false) =
            (self.binding.target, self.binding.applies_to_pixels())
        {
            let shape = image.document.find_shape(id)?;
            let commands =
                bitmap_layer_appearance::options_commands(shape, self.picture_appearance(shape));
            if !commands.is_empty() {
                let doc = Arc::make_mut(&mut image.document);
                for command in commands {
                    command.apply(doc).ok()?;
                }
            }
        }
        image.revision = (1 << 58) | PREVIEWS.fetch_add(1, Ordering::Relaxed);
        Some(StylePreview { image, styled })
    }

    fn picture_renders_style(&self) -> bool {
        self.repair_legacy_style
            || self.style != self.original_style
            || (self.appearance.fill != self.original_appearance.fill
                && (self.styled_fill || self.style != default_style()))
    }

    fn picture_appearance(&self, shape: &Shape) -> Appearance {
        let mut values = self.appearance;
        // Once the fill is baked into the styled picture, a document-level
        // fill multiplier would also fade the style and apply the fill twice.
        if self.picture_renders_style() || self.styled_fill {
            values.fill = 1.0;
        } else if values.fill == self.original_appearance.fill {
            values.fill = bitmap_layer_appearance::outer_fill(shape);
        }
        values
    }

    fn only_changes_picture_appearance(&self) -> bool {
        !self.binding.applies_to_pixels()
            && !self.binding.reads_live_picture()
            && !self.picture_renders_style()
    }

    fn large_preview(&self) -> bool {
        if self.only_changes_picture_appearance() {
            return false;
        }
        let ((width, height), sampled) = self.sampling.plan(self.style);
        let margin = u64::from(sampled.bitmap_edge_padding())
            + if self.grow {
                u64::from(outside_padding(sampled))
            } else {
                0
            };
        let expanded = |size: u32| u64::from(size) + 2 * margin;
        expanded(width).saturating_mul(expanded(height)) > 256 * 256
    }
}

enum AppliedStyle {
    Picture {
        pending_pixels: Vec<Command>,
        style: Vec<Command>,
        close_session: bool,
    },
    Pixels {
        preview: StylePreview,
        layer: Option<usize>,
    },
}

fn commit(app: &mut App, applied: Option<AppliedStyle>) {
    match applied {
        Some(AppliedStyle::Picture {
            pending_pixels,
            style,
            close_session,
        }) => {
            if let Err(error) = commit_picture(&mut app.engine, &pending_pixels, &style) {
                app.status = error.to_string();
                return;
            }
            if close_session {
                let status = std::mem::take(&mut app.status);
                app.cancel_pixel_edit();
                app.ensure_bitmap_editor();
                app.status = status;
            }
        }
        Some(AppliedStyle::Pixels { preview, layer }) => {
            if let Some(styled) = preview.styled {
                app.apply_bitmap_layer_style(
                    styled.pixels.clone(),
                    styled.composite.clone(),
                    preview.image,
                    layer,
                );
            }
        }
        None => app.status = tr("pixel.status.unreadable"),
    }
}

fn commit_picture(
    engine: &mut tracedraw_core::Engine,
    pending_pixels: &[Command],
    style: &[Command],
) -> tracedraw_core::Result<()> {
    match (pending_pixels.is_empty(), style.is_empty()) {
        (true, true) => Ok(()),
        (true, false) => engine.run_batch("Set Effects", style),
        (false, true) => engine.run_batch("Edit Picture", pending_pixels),
        (false, false) => {
            // Pixel edits made before opening the dialog keep a separate undo
            // step. The preview mark rolls both batches back on failure.
            engine.begin_preview();
            let result = engine
                .run_batch("Edit Picture", pending_pixels)
                .and_then(|()| engine.run_batch("Set Effects", style));
            if result.is_ok() {
                engine.keep_preview();
            } else {
                engine.withdraw_preview();
            }
            result
        }
    }
}

struct StyledPixels {
    pixels: Arc<PixelImage>,
    grid: (u32, u32),
    composite: Option<Arc<RgbaImage>>,
    passes: Option<Arc<tracedraw_render::BitmapStylePasses>>,
}

impl StyledPixels {
    fn composite(&self) -> &RgbaImage {
        self.composite.as_deref().unwrap_or(&self.pixels.img)
    }
}

fn default_style() -> LayerStyle {
    let mut style = LayerStyle::default();
    style.drop_shadow.opacity = 0.75;
    style.drop_shadow.distance = 5.0;
    style.drop_shadow.size = 5.0;
    style.inner_shadow = style.drop_shadow;
    style.outer_glow.color = [255; 3];
    style.outer_glow.opacity = 0.35;
    style.outer_glow.size = 7.0;
    style.inner_glow = style.outer_glow;
    style.stroke.at = StrokeAt::Inside;
    style.stroke.size = 1.0;
    style.bevel.size = 5.0;
    style.satin.angle = 90.0;
    style.satin.distance = 50.0;
    style.satin.size = 80.0;
    style.satin.invert = true;
    style.color_overlay.color = [255, 0, 0];
    style.gradient_overlay.from = [215, 215, 215, 255];
    style
}

fn grow_for_style(pixels: &mut PixelImage, padding: u32, bounds: Option<Dirty>) {
    let Some([x0, y0, x1, y1]) = bounds else {
        return;
    };
    let (width, height) = pixels.img.dimensions();
    let _ = pixels.expand_canvas(
        padding.saturating_sub(x0),
        padding.saturating_sub(y0),
        padding.saturating_sub(width - x1),
        padding.saturating_sub(height - y1),
        3,
    );
}

fn outside_padding(style: LayerStyle) -> u32 {
    if !style.on {
        return 0;
    }
    let shadow = style.drop_shadow;
    let glow = style.outer_glow;
    let stroke = style.stroke;
    let bevel = style.bevel;
    let radii = [
        (shadow.on && shadow.opacity > 0.0).then_some(shadow.distance.abs() + shadow.size),
        (glow.on && glow.opacity > 0.0).then_some(glow.size),
        (stroke.on && stroke.opacity > 0.0 && stroke.at != StrokeAt::Inside).then_some(stroke.size),
        (bevel.on && bevel.style != BevelStyle::Inner).then_some(bevel.size + bevel.soften),
    ];
    radii
        .into_iter()
        .flatten()
        .map(|radius| (radius.max(0.0).ceil() as u32).saturating_add(3))
        .max()
        .unwrap_or_default()
        .min(style.reach())
}

#[derive(Clone, Copy, PartialEq)]
struct PreviewKey {
    edit: u64,
    style: LayerStyle,
    appearance: Appearance,
}

#[derive(Clone)]
struct StylePreview {
    image: BitmapPageImage,
    styled: Option<Arc<StyledPixels>>,
}

#[derive(Clone)]
struct RenderedPreview {
    key: PreviewKey,
    preview: Option<StylePreview>,
}

#[derive(Clone, Default)]
pub(super) struct Preview {
    rendered: Option<RenderedPreview>,
    #[cfg(not(target_arch = "wasm32"))]
    job: Option<(PreviewKey, Worker<StylePreview>)>,
}

#[cfg(not(target_arch = "wasm32"))]
type Worker<T> = Arc<Mutex<mpsc::Receiver<Option<T>>>>;

// Bound the amount of abandoned work without putting confirmation behind an
// obsolete preview that is still rendering.
#[cfg(not(target_arch = "wasm32"))]
static STYLE_PREVIEW_WORK: Mutex<()> = Mutex::new(());
#[cfg(not(target_arch = "wasm32"))]
static STYLE_WRITE_WORK: Mutex<()> = Mutex::new(());

#[cfg(not(target_arch = "wasm32"))]
fn start_worker<T: Send + 'static>(
    ctx: &egui::Context,
    name: &str,
    queue: &'static Mutex<()>,
    prepare: impl FnOnce(&dyn Fn() -> bool) -> Option<T> + Send + 'static,
) -> Option<Worker<T>> {
    let (sender, receiver) = mpsc::channel();
    let worker = Arc::new(Mutex::new(receiver));
    let active = Arc::downgrade(&worker);
    let viewport = ctx.viewport_id();
    let ctx = ctx.clone();
    match std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let lock = queue.lock();
            let needed = || active.strong_count() > 0;
            if needed()
                && sender
                    .send(lock.ok().and_then(|_guard| prepare(&needed)))
                    .is_ok()
            {
                ctx.request_repaint_of(viewport);
            }
        }) {
        Ok(_) => Some(worker),
        Err(error) => {
            log::warn!("Could not start {name}: {error}");
            None
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn poll_worker<T>(worker: &Worker<T>) -> Poll<Option<T>> {
    let Ok(receiver) = worker.lock() else {
        return Poll::Ready(None);
    };
    match receiver.try_recv() {
        Ok(result) => Poll::Ready(result),
        Err(mpsc::TryRecvError::Empty) => Poll::Pending,
        Err(mpsc::TryRecvError::Disconnected) => Poll::Ready(None),
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Preview {
    fn collect(&mut self, edit: Option<&StyleEdit>, start: bool) {
        let Some((key, worker)) = &self.job else {
            return;
        };
        if !edit.is_some_and(|edit| edit.id == key.edit && (start || *key == edit.preview_key())) {
            self.job = None;
            return;
        }
        let Poll::Ready(result) = poll_worker(worker) else {
            return;
        };
        self.rendered = Some(RenderedPreview {
            key: *key,
            preview: result,
        });
        self.job = None;
    }

    fn start(&mut self, ctx: &egui::Context, app: &App, edit: &StyleEdit, key: PreviewKey) {
        if self.job.is_some() {
            return;
        }
        let doc = app.engine.shared_document();
        let edit = edit.clone();
        match start_worker(
            ctx,
            "bitmap-layer-style-preview",
            &STYLE_PREVIEW_WORK,
            move |needed| edit.build_preview(doc, needed),
        ) {
            Some(worker) => self.job = Some((key, worker)),
            None => self.rendered = Some(RenderedPreview { key, preview: None }),
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Apply {
    #[cfg(not(target_arch = "wasm32"))]
    job: Option<Worker<AppliedStyle>>,
}

impl Apply {
    /// Returns true when the dialog can close. The drawing is changed only
    /// after the requested revision and layer have been checked again.
    pub(super) fn advance(
        &mut self,
        ctx: &egui::Context,
        app: &mut App,
        edit: &StyleEdit,
        preview: &Preview,
    ) -> bool {
        if !edit.valid(app) || !edit.changed() {
            return true;
        }
        let ready = preview
            .rendered
            .as_ref()
            .filter(|rendered| rendered.key == edit.preview_key())
            .and_then(|rendered| rendered.preview.as_ref());
        #[cfg(not(target_arch = "wasm32"))]
        if edit.large_preview() && !(edit.binding.applies_to_pixels() && ready.is_some()) {
            if let Some(job) = &self.job {
                let Poll::Ready(applied) = poll_worker(job) else {
                    return false;
                };
                commit(app, applied);
                return true;
            }
            // If a matching preview is rendering, its pixels can be reused.
            if preview
                .job
                .as_ref()
                .is_some_and(|(key, _)| *key == edit.preview_key())
            {
                return false;
            }
            let doc = app.engine.shared_document();
            let ready = ready.cloned();
            let edit = edit.clone();
            self.job = start_worker(
                ctx,
                "bitmap-layer-style-apply",
                &STYLE_WRITE_WORK,
                move |needed| edit.prepare(doc, ready.as_ref(), needed),
            );
            if self.job.is_none() {
                commit(app, None);
                return true;
            }
            return false;
        }
        #[cfg(target_arch = "wasm32")]
        let _ = ctx;
        let applied = edit.prepare(app.engine.shared_document(), ready, &|| true);
        commit(app, applied);
        true
    }
}

pub(super) fn stage_preview(
    ctx: &egui::Context,
    app: &App,
    edit: Option<&StyleEdit>,
    show: bool,
    start: bool,
) -> Preview {
    let id = egui::Id::new("bitmap_layer_style_preview");
    let edit = edit.filter(|edit| edit.valid(app) && edit.changed());
    let mut preview = ctx
        .data(|data| data.get_temp::<Preview>(id))
        .unwrap_or_default();
    #[cfg(not(target_arch = "wasm32"))]
    preview.collect(edit, start);
    preview.rendered = preview
        .rendered
        .filter(|rendered| edit.is_some_and(|edit| edit.id == rendered.key.edit));
    if let Some(edit) = edit.filter(|_| show && start) {
        let key = edit.preview_key();
        if !preview
            .rendered
            .as_ref()
            .is_some_and(|rendered| rendered.key == key)
        {
            let large = edit.large_preview();
            if !large || crate::canvas::bitmap_transform_rested(ctx) {
                #[cfg(not(target_arch = "wasm32"))]
                if large {
                    preview.start(ctx, app, edit, key);
                } else {
                    preview.rendered = Some(RenderedPreview {
                        key,
                        preview: edit.build_preview(app.engine.shared_document(), &|| true),
                    });
                }
                #[cfg(target_arch = "wasm32")]
                {
                    preview.rendered = Some(RenderedPreview {
                        key,
                        preview: edit.build_preview(app.engine.shared_document(), &|| true),
                    });
                }
            }
        }
    }
    let image = preview
        .rendered
        .as_ref()
        .filter(|_| show)
        .and_then(|rendered| rendered.preview.as_ref())
        .map(|preview| preview.image.clone());
    bitmap_layer_appearance::stage_style_preview(ctx, image);
    ctx.data_mut(|data| data.insert_temp(id, preview.clone()));
    preview
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitmap_layer_appearance::BlendMode;
    use image::{GrayImage, Luma, Rgba, RgbaImage};
    use tracedraw_core::{Command, Rect, ShapeKind, Size};

    const FIRST: Rgba<u8> = Rgba([210, 35, 23, 255]);
    const SECOND: Rgba<u8> = Rgba([15, 19, 217, 255]);

    fn workspace() -> (App, ShapeId) {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let mut metadata = app.doc().metadata.clone();
        metadata.resolution_dpi = crate::image_dpi::DEFAULT_DPI;
        app.run(Command::SetMetadata { metadata });
        app.run(Command::ResizePage {
            page: app.page,
            size: Size::new(8.0, 6.0),
        });
        assert!(app.insert_bitmap_picture(RgbaImage::from_pixel(4, 4, FIRST), None));
        let id = *app.selection.first().expect("inserted picture");
        (app, id)
    }

    fn picture(app: &App, id: ShapeId) -> (&tracedraw_core::Shape, Rect, RgbaImage) {
        let shape = app.doc().find_shape(id).expect("picture layer");
        let ShapeKind::Bitmap { rect, png, .. } = &shape.kind else {
            panic!("layer should be a bitmap");
        };
        (
            shape,
            *rect,
            crate::bitmap_fx::decode(png).expect("picture pixels"),
        )
    }

    fn assert_color(actual: &Rgba<u8>, expected: Rgba<u8>) {
        for channel in 0..3 {
            assert!(
                actual[channel].abs_diff(expected[channel]) <= 1,
                "{actual:?} differs from {expected:?}"
            );
        }
        assert_eq!(actual[3], expected[3]);
    }

    fn color_overlay(edit: &mut StyleEdit) {
        edit.style.color_overlay.on = true;
        edit.style.color_overlay.color = [SECOND[0], SECOND[1], SECOND[2]];
    }

    #[test]
    fn bitmap_footer_style_renders_and_can_be_undone_in_its_pixel_session() {
        let (mut app, id) = workspace();
        assert!(app.open_bitmap_pixel_target(id));
        let pe = app.pixel_edit.as_mut().expect("edited picture");
        pe.apply_all(true, |pi| {
            pi.layers.get_mut(pi.active)?.mask = Some(GrayImage::from_pixel(4, 4, Luma([255])));
            Some([0, 0, 4, 4])
        });
        let revision = app.engine.revision();
        let mut edit = StyleEdit::new(&app).expect("pixel layer style target");
        color_overlay(&mut edit);
        edit.appearance.opacity = 0.8;
        edit.apply(&mut app);

        let pe = app.pixel_edit.as_mut().expect("edited picture");
        assert_color(pe.pi.composite().get_pixel(0, 0), Rgba([15, 19, 217, 204]));
        assert!(pe.pi.layers[pe.pi.active].mask.is_some());
        pe.undo();
        assert_color(pe.pi.composite().get_pixel(0, 0), FIRST);
        assert!(pe.pi.layers[pe.pi.active].mask.is_some());
        pe.redo();
        assert_color(pe.pi.composite().get_pixel(0, 0), Rgba([15, 19, 217, 204]));
        assert_eq!(app.engine.revision(), revision);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn bitmap_footer_confirms_large_pixel_session_style_without_a_live_preview() {
        let (mut app, _) = workspace();
        assert!(app.insert_bitmap_picture(RgbaImage::from_pixel(400, 300, FIRST), None));
        let id = app.selection[0];
        assert!(app.open_bitmap_pixel_target(id));
        let revision = app.engine.revision();
        let mut edit = StyleEdit::new(&app).expect("pixel layer style target");
        color_overlay(&mut edit);
        let ctx = egui::Context::default();
        let preview = Preview::default();
        let mut pending = Apply::default();
        assert!(!pending.advance(&ctx, &mut app, &edit, &preview));
        let deadline = web_time::Instant::now() + std::time::Duration::from_secs(15);
        while !pending.advance(&ctx, &mut app, &edit, &preview) {
            assert!(
                web_time::Instant::now() < deadline,
                "style apply did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(app.engine.revision(), revision);
        let pe = app.pixel_edit.as_deref_mut().expect("edited picture");
        assert_color(pe.pi.composite().get_pixel(0, 0), SECOND);
        pe.undo();
        assert_color(pe.pi.composite().get_pixel(0, 0), FIRST);
        pe.redo();
        assert_color(pe.pi.composite().get_pixel(0, 0), SECOND);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn bitmap_footer_confirms_new_style_while_an_obsolete_preview_is_rendering() {
        use std::time::Duration;

        let (mut app, _) = workspace();
        assert!(app.insert_bitmap_picture(RgbaImage::from_pixel(257, 257, FIRST), None));
        let id = app.selection[0];
        let ctx = egui::Context::default();
        let mut edit = StyleEdit::new(&app).expect("picture style target");
        let old_key = edit.preview_key();
        color_overlay(&mut edit);
        assert!(edit.large_preview());
        let (started, active) = mpsc::channel();
        let (release, hold) = mpsc::channel::<()>();
        let worker = start_worker(
            &ctx,
            "bitmap-style-test-preview",
            &STYLE_PREVIEW_WORK,
            move |_| {
                started.send(()).ok()?;
                hold.recv().ok()?;
                None
            },
        )
        .expect("start an obsolete preview");
        let preview = Preview {
            job: Some((old_key, worker)),
            ..Default::default()
        };
        active
            .recv_timeout(Duration::from_secs(15))
            .expect("preview started");
        let mut pending = Apply::default();
        let deadline = web_time::Instant::now() + Duration::from_secs(15);
        while !pending.advance(&ctx, &mut app, &edit, &preview) {
            assert!(
                web_time::Instant::now() < deadline,
                "confirmation waited for stale preview"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        drop(release);
        assert_color(picture(&app, id).2.get_pixel(0, 0), SECOND);
    }

    #[test]
    fn bitmap_footer_picture_style_affects_the_masked_composite_with_a_hidden_component() {
        let (mut app, id) = workspace();
        assert!(app.open_bitmap_pixel_target(id));
        let pe = app.pixel_edit.as_deref_mut().expect("edited picture");
        assert!(pe.apply_all(true, |pi| {
            pi.layers.get_mut(pi.active)?.mask = Some(GrayImage::from_fn(4, 4, |x, _| {
                Luma([if x < 2 { 255 } else { 0 }])
            }));
            pi.insert_layer("Hidden", RgbaImage::from_pixel(4, 4, SECOND));
            pi.layers.get_mut(pi.active)?.visible = false;
            Some([0, 0, 4, 4])
        }));
        app.finish_bitmap_workspace_edit();
        app.ensure_bitmap_editor();
        app.select(vec![id]);
        let before = picture(&app, id).2;
        let mut edit = StyleEdit::new(&app).expect("picture style target");
        assert!(edit.whole_picture);
        color_overlay(&mut edit);
        edit.apply(&mut app);
        let after = picture(&app, id).2;
        assert_color(after.get_pixel(0, 0), SECOND);
        assert_eq!(after.get_pixel(3, 0)[3], 0);
        assert!(
            StyleEdit::new(&app)
                .expect("reopened style")
                .style
                .color_overlay
                .on
        );
        app.undo();
        assert_eq!(picture(&app, id).2, before);
        app.redo();
        assert_eq!(picture(&app, id).2, after);
        assert!(app.open_bitmap_pixel_target(id));
        let pe = app.pixel_edit.as_deref().expect("edited picture");
        assert!(!pe.pi.layers[pe.pi.active].visible);
        assert!(pe.pi.layers[0].mask.is_some());
        assert_eq!(
            pe.pi.composite_bitmap_region([0, 0, 4, 4], None),
            Some(after)
        );
    }

    #[test]
    fn bitmap_footer_blending_and_style_are_one_document_undo() {
        let (mut app, id) = workspace();
        let before = bitmap_layer_appearance::appearance(picture(&app, id).0);
        let mut style = StyleEdit::new(&app).expect("picture style target");
        let appearance = Appearance {
            blend: BlendMode::Multiply,
            opacity: 0.65,
            fill: 0.42,
        };
        style.appearance = appearance;
        color_overlay(&mut style);
        style.apply(&mut app);

        assert!(app.bitmap_object_mode());
        assert_eq!(app.selection.as_slice(), &[id]);
        let (shape, _, pixels) = picture(&app, id);
        assert_eq!(bitmap_layer_appearance::appearance(shape), appearance);
        // A full-opacity overlay is independent of the source fill opacity.
        assert_color(pixels.get_pixel(0, 0), SECOND);
        app.undo();
        let (shape, _, pixels) = picture(&app, id);
        assert_eq!(bitmap_layer_appearance::appearance(shape), before);
        assert_eq!(*pixels.get_pixel(0, 0), FIRST);
        app.redo();
        let (shape, _, pixels) = picture(&app, id);
        assert_eq!(bitmap_layer_appearance::appearance(shape), appearance);
        assert_color(pixels.get_pixel(0, 0), SECOND);
    }

    #[test]
    fn bitmap_footer_outer_style_has_space_past_an_opaque_picture_edge() {
        let (mut app, id) = workspace();
        let (_, before, _) = picture(&app, id);
        let mut style = StyleEdit::new(&app).expect("picture style target");
        style.style.stroke.on = true;
        style.style.stroke.at = StrokeAt::Outside;
        style.style.stroke.size = 2.0;
        let preview = style
            .build_preview(app.engine.shared_document(), &|| true)
            .expect("live outer stroke");
        let shape = preview.image.document.find_shape(id).expect("live picture");
        let ShapeKind::Bitmap { rect, .. } = &shape.kind else {
            panic!("layer should be a bitmap");
        };
        assert!(rect.x0 < before.x0);
        assert!(rect.x1 > before.x1);
        let preview_rect = *rect;
        assert!(preview.image.pixels.is_some());
        assert_eq!(picture(&app, id).1, before);

        style.apply(&mut app);
        let (_, rect, pixels) = picture(&app, id);
        assert_eq!(rect, preview_rect);
        let center = (pixels.width() / 2, pixels.height() / 2);
        assert_eq!(*pixels.get_pixel(center.0, center.1), FIRST);
        assert!(pixels.get_pixel(center.0 - 3, center.1)[3] > 0);
        app.undo();
        assert_eq!(picture(&app, id).1, before);
    }

    #[test]
    fn bitmap_footer_zero_picture_fill_preserves_the_outer_style() {
        use crate::bitmap_layer_appearance::{self, Change};

        let (mut app, id) = workspace();
        let mut style = StyleEdit::new(&app).expect("picture style");
        style.style.stroke.on = true;
        style.style.stroke.at = StrokeAt::Outside;
        style.style.stroke.size = 2.0;
        style.appearance.fill = 0.0;
        style.apply(&mut app);

        let (shape, _, pixels) = picture(&app, id);
        assert_eq!(bitmap_layer_appearance::appearance(shape).fill, 0.0);
        assert_eq!(bitmap_layer_appearance::outer_fill(shape), 1.0);
        let center = (pixels.width() / 2, pixels.height() / 2);
        assert_eq!(pixels.get_pixel(center.0, center.1)[3], 0);
        assert!(pixels.get_pixel(center.0 - 3, center.1)[3] > 0);
        assert_eq!(
            StyleEdit::new(&app)
                .expect("reopened style")
                .appearance
                .fill,
            0.0
        );

        assert!(bitmap_layer_appearance::apply(
            &mut app,
            id,
            Change::Fill(1.0)
        ));
        let (_, _, pixels) = picture(&app, id);
        assert_eq!(*pixels.get_pixel(center.0, center.1), FIRST);
        assert!(pixels.get_pixel(center.0 - 3, center.1)[3] > 0);
        app.undo();
        let (_, _, pixels) = picture(&app, id);
        assert_eq!(pixels.get_pixel(center.0, center.1)[3], 0);
        assert!(pixels.get_pixel(center.0 - 3, center.1)[3] > 0);
    }

    #[test]
    fn bitmap_footer_reopens_current_style_when_the_flattened_png_is_identical() {
        let (mut app, id) = workspace();
        assert!(app.open_bitmap_pixel_target(id));
        let pixels = app.pixel_edit.as_mut().expect("edited picture");
        assert!(pixels.apply_all(true, |pi| {
            pi.layers.get_mut(pi.active)?.style = Some(LayerStyle::default());
            Some([0, 0, 4, 4])
        }));
        app.finish_bitmap_workspace_edit();
        app.ensure_bitmap_editor();
        app.select(vec![id]);
        let png = |app: &App| {
            let shape = app.doc().find_shape(id).expect("picture");
            let ShapeKind::Bitmap { png, .. } = &shape.kind else {
                panic!("expected bitmap");
            };
            png.clone()
        };
        let before = png(&app);
        let mut style = StyleEdit::new(&app).expect("picture style");
        let saved_color = style.style.color_overlay.color;
        style.style.color_overlay.color = [SECOND[0], SECOND[1], SECOND[2]];
        let color = style.style.color_overlay.color;
        style.apply(&mut app);
        assert_eq!(png(&app), before);
        assert_eq!(
            StyleEdit::new(&app)
                .expect("reopened style")
                .style
                .color_overlay
                .color,
            color
        );
        app.undo();
        assert_eq!(
            StyleEdit::new(&app)
                .expect("undone style")
                .style
                .color_overlay
                .color,
            saved_color
        );
        app.redo();
        assert_eq!(
            StyleEdit::new(&app)
                .expect("redone style")
                .style
                .color_overlay
                .color,
            color
        );
    }

    #[test]
    fn bitmap_footer_keeps_disabled_style_settings_and_preview_never_commits() {
        let (mut app, id) = workspace();
        let ctx = egui::Context::default();
        let revision = app.engine.revision();
        let mut style = StyleEdit::new(&app).expect("picture style target");
        color_overlay(&mut style);
        stage_preview(&ctx, &app, Some(&style), true, true);
        assert!(bitmap_layer_appearance::preview_document(&ctx, &app, None).is_some());
        stage_preview(&ctx, &app, None, false, false);
        assert!(bitmap_layer_appearance::preview_document(&ctx, &app, None).is_none());
        assert_eq!(app.engine.revision(), revision);
        assert_eq!(*picture(&app, id).2.get_pixel(0, 0), FIRST);

        style.style.color_overlay.on = false;
        style.apply(&mut app);
        let saved = StyleEdit::new(&app).expect("saved style target").style;
        assert!(!saved.shows());
        assert_eq!(saved.color_overlay.color, [SECOND[0], SECOND[1], SECOND[2]]);
        assert_eq!(*picture(&app, id).2.get_pixel(0, 0), FIRST);
    }
}
