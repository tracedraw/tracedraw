//! Compositing controls for layers in the standalone bitmap workspace.

use crate::app::{App, EditorKind};
use crate::pixel_edit_app::{BitmapBackup, BitmapPageImage, BitmapRenderStack};
use std::sync::Arc;
pub(crate) use tracedraw_core::live::MergeMode as BlendMode;
use tracedraw_core::live::{Effect, Lens};
use tracedraw_core::{BitmapEffect, Command, Fill, PageId, Shape, ShapeId, ShapeKind};

/// Blend modes offered by the bitmap workspace.
pub(crate) const BLEND_MODES: [BlendMode; 16] = [
    BlendMode::Normal,
    BlendMode::IfDarker,
    BlendMode::Multiply,
    BlendMode::ColorBurn,
    BlendMode::IfLighter,
    BlendMode::Screen,
    BlendMode::ColorDodge,
    BlendMode::Overlay,
    BlendMode::SoftLight,
    BlendMode::HardLight,
    BlendMode::Difference,
    BlendMode::Exclusion,
    BlendMode::Hue,
    BlendMode::Saturation,
    BlendMode::Color,
    BlendMode::Lightness,
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Appearance {
    pub blend: BlendMode,
    pub opacity: f64,
    pub fill: f64,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            blend: BlendMode::Normal,
            opacity: 1.0,
            fill: 1.0,
        }
    }
}

const STYLE_FILL_DATA: &str = "bitmap.style_fill";
const OBJECT_STYLE_DATA: &str = "bitmap.object_style";

const DOCUMENT_STYLE_UNITS: &str = "bitmap.style_document_units";

pub(crate) fn style_uses_document_units(shape: &Shape) -> bool {
    shape
        .data
        .iter()
        .any(|(key, _)| key == DOCUMENT_STYLE_UNITS)
}

pub(crate) fn mark_document_style_units(data: &mut Vec<(String, String)>) {
    if !data.iter().any(|(key, _)| key == DOCUMENT_STYLE_UNITS) {
        data.push((DOCUMENT_STYLE_UNITS.into(), "1".into()));
    }
}

pub(crate) fn object_style(shape: &Shape) -> Option<crate::pixel_style::LayerStyle> {
    let (_, value) = shape
        .data
        .iter()
        .find(|(key, _)| key == OBJECT_STYLE_DATA)?;
    serde_json::from_str(value).ok()
}

pub(crate) fn write_object_style(
    data: &mut Vec<(String, String)>,
    style: Option<crate::pixel_style::LayerStyle>,
) -> Option<()> {
    data.retain(|(key, _)| key != OBJECT_STYLE_DATA);
    if let Some(style) = style {
        data.push((
            OBJECT_STYLE_DATA.into(),
            serde_json::to_string(&style).ok()?,
        ));
        set_styled_fill(data, f64::from(style.fill_opacity));
    }
    Some(())
}

pub(crate) fn styled_fill(shape: &Shape) -> Option<f64> {
    shape
        .data
        .iter()
        .find(|(key, _)| key == STYLE_FILL_DATA)
        .and_then(|(_, value)| value.parse::<f64>().ok())
        .filter(|value| (0.0..=1.0).contains(value))
}

pub(crate) fn set_styled_fill(data: &mut Vec<(String, String)>, value: f64) {
    if let Some((_, saved)) = data.iter_mut().find(|(key, _)| key == STYLE_FILL_DATA) {
        *saved = value.to_string();
    } else {
        data.push((STYLE_FILL_DATA.into(), value.to_string()));
    }
}

pub(crate) fn appearance(shape: &Shape) -> Appearance {
    let blend = shape
        .effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Transparency { merge, .. } => Some(*merge),
            _ => None,
        })
        .unwrap_or_default();
    Appearance {
        blend,
        opacity: shape.opacity,
        fill: styled_fill(shape).unwrap_or_else(|| outer_fill(shape)),
    }
}

pub(crate) fn outer_fill(shape: &Shape) -> f64 {
    let mut fill = 1.0;
    for effect in &shape.effects {
        if let Effect::FillOpacity { opacity } = effect {
            if opacity.is_finite() {
                fill *= opacity.clamp(0.0, 1.0);
            }
        }
    }
    fill
}

fn editable(app: &App, id: ShapeId) -> Option<&Shape> {
    if app.editor != EditorKind::Bitmap {
        return None;
    }
    let (layer, index) = app.doc().locate(id).ok()?;
    let layer = app
        .page_layers()
        .into_iter()
        .find(|l| l.id == layer && !l.locked)?;
    let shape = layer.shapes.get(index)?;
    (!shape.locked && matches!(shape.kind, ShapeKind::Bitmap { .. })).then_some(shape)
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Change {
    Blend(BlendMode),
    Opacity(f64),
    Fill(f64),
}

impl Change {
    fn command(self, shape: &Shape) -> Option<Command> {
        match self {
            Self::Blend(blend) => Some(Command::SetEffects {
                shape: shape.id,
                effects: blend_effects(shape, blend)?,
            }),
            Self::Opacity(opacity) if opacity.is_finite() => {
                let opacity = opacity.clamp(0.0, 1.0);
                (shape.opacity != opacity).then(|| Command::SetOpacity {
                    shapes: vec![shape.id],
                    opacity,
                })
            }
            Self::Fill(fill) => Some(Command::SetEffects {
                shape: shape.id,
                effects: fill_effects(shape, fill)?,
            }),
            _ => None,
        }
    }
}

fn blend_effects(shape: &Shape, blend: BlendMode) -> Option<Vec<Effect>> {
    if appearance(shape).blend == blend || !BLEND_MODES.contains(&blend) {
        return None;
    }
    let mut effects = shape.effects.clone();
    let current = effects
        .iter()
        .position(|effect| matches!(effect, Effect::Transparency { .. }));
    match current.and_then(|i| effects.get_mut(i)) {
        Some(Effect::Transparency { merge, .. }) => *merge = blend,
        _ => effects.push(Effect::Transparency {
            mask: Fill::None,
            merge: blend,
            target: 2,
        }),
    }
    effects.retain(|effect| {
        !matches!(
            effect,
            Effect::Transparency {
                mask: Fill::None,
                merge: BlendMode::Normal,
                target: 2
            }
        )
    });
    Some(effects)
}

fn fill_effects(shape: &Shape, fill: f64) -> Option<Vec<Effect>> {
    if !fill.is_finite() {
        return None;
    }
    let fill = fill.clamp(0.0, 1.0);
    if outer_fill(shape) == fill {
        return None;
    }
    let mut effects = shape.effects.clone();
    effects.retain(|effect| !matches!(effect, Effect::FillOpacity { .. }));
    if fill < 1.0 {
        effects.push(Effect::FillOpacity { opacity: fill });
    }
    Some(effects)
}

pub(crate) fn options_commands(shape: &Shape, values: Appearance) -> Vec<Command> {
    let mut candidate = shape.clone();
    let mut commands = Vec::new();
    if let Some(effects) = blend_effects(&candidate, values.blend) {
        candidate.effects = effects;
    }
    if let Some(effects) = fill_effects(&candidate, values.fill) {
        candidate.effects = effects;
    }
    if candidate.effects != shape.effects {
        commands.push(Command::SetEffects {
            shape: shape.id,
            effects: candidate.effects,
        });
    }
    commands.extend(Change::Opacity(values.opacity).command(shape));
    commands
}

#[cfg(test)]
pub(crate) fn apply_options(app: &mut App, id: ShapeId, values: Appearance) -> bool {
    let Some(shape) = editable(app, id) else {
        return false;
    };
    let commands = options_commands(shape, values);
    if commands.is_empty() {
        return false;
    }
    if let Err(error) = app.engine.run_batch("Set Effects", &commands) {
        app.status = error.to_string();
        return false;
    }
    true
}

pub(crate) fn apply(app: &mut App, id: ShapeId, change: Change) -> bool {
    let Some(shape) = editable(app, id) else {
        return false;
    };
    if let Change::Fill(fill) = change {
        if let Some(old) = styled_fill(shape) {
            if !fill.is_finite() {
                return false;
            }
            let fill = fill.clamp(0.0, 1.0);
            if old == fill {
                return false;
            }
            return apply_styled_fill(app, id, fill);
        }
    }
    let Some(cmd) = change.command(shape) else {
        return false;
    };
    app.run(cmd);
    true
}

fn apply_styled_fill(app: &mut App, id: ShapeId, fill: f64) -> bool {
    let commands = BitmapBackup::layer_style_picture(app, id).and_then(|backup| {
        let pixels = backup.styled_fill_pixels(fill)?;
        backup.layer_style_commands(app.doc(), &pixels, fill)
    });
    let Some(commands) = commands else {
        app.status = crate::i18n::tr("pixel.status.unreadable");
        return false;
    };
    if let Err(error) = app.engine.run_batch("Set Effects", &commands) {
        app.status = error.to_string();
        return false;
    }
    true
}

pub(crate) fn adjustment_command(shape: &Shape, effect: BitmapEffect) -> Option<Command> {
    let mut effects = shape.effects.clone();
    let current = effects.iter_mut().find_map(|effect| match effect {
        Effect::Lens(Lens::Effects { effects }) => effects.first_mut(),
        _ => None,
    })?;
    *current = effect;
    Some(Command::SetEffects {
        shape: shape.id,
        effects,
    })
}

#[derive(Clone, PartialEq)]
enum PreviewChange {
    Appearance(Change),
    Adjustment(BitmapEffect),
}

#[derive(Clone, PartialEq)]
struct PreviewKey {
    instance: u64,
    page: PageId,
    revision: u64,
    shape: ShapeId,
    change: PreviewChange,
}

impl PreviewKey {
    fn matches_drawing(&self, app: &App) -> bool {
        self.instance == app.engine.instance()
            && self.page == app.page
            && self.revision == app.engine.revision()
    }
}

#[derive(Clone)]
struct Preview {
    key: PreviewKey,
    pass: u64,
    rendered: Option<(Option<u64>, BitmapPageImage)>,
}

const PREVIEW_ID: &str = "bitmap_layer_appearance_preview";
const ADJUSTMENT_PREVIEW_ID: &str = "bitmap_layer_adjustment_preview";
const STYLE_PREVIEW_ID: &str = "bitmap_layer_style_page";

pub(crate) fn stage_style_preview(ctx: &egui::Context, image: Option<BitmapPageImage>) {
    let id = egui::Id::new(STYLE_PREVIEW_ID);
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| match image {
        Some(image) => {
            data.insert_temp(id, (pass, image));
        }
        None => data.remove::<(u64, BitmapPageImage)>(id),
    });
}

pub(crate) fn adjustment_draft(
    ctx: &egui::Context,
    app: &App,
    shape: ShapeId,
) -> Option<BitmapEffect> {
    let id = egui::Id::new(ADJUSTMENT_PREVIEW_ID);
    let preview = ctx.data(|data| data.get_temp::<Preview>(id))?;
    if preview.key.shape != shape
        || !preview.key.matches_drawing(app)
        || ctx.cumulative_pass_nr().saturating_sub(preview.pass) > 1
    {
        return None;
    }
    match preview.key.change {
        PreviewChange::Adjustment(effect) => Some(effect),
        PreviewChange::Appearance(_) => None,
    }
}

pub(crate) fn stage_adjustment_preview(
    ctx: &egui::Context,
    app: &App,
    target: Option<(ShapeId, BitmapEffect)>,
) {
    stage_change(
        ctx,
        app,
        ADJUSTMENT_PREVIEW_ID,
        target.map(|(shape, effect)| (shape, PreviewChange::Adjustment(effect))),
    );
}

pub(crate) fn stage_preview(ctx: &egui::Context, app: &App, target: Option<(ShapeId, Change)>) {
    stage_change(
        ctx,
        app,
        PREVIEW_ID,
        target.map(|(shape, change)| (shape, PreviewChange::Appearance(change))),
    );
}

fn stage_change(
    ctx: &egui::Context,
    app: &App,
    key: &str,
    target: Option<(ShapeId, PreviewChange)>,
) {
    let id = egui::Id::new(key);
    let Some((shape, change)) = target else {
        ctx.data_mut(|data| data.remove::<Preview>(id));
        return;
    };
    let key = PreviewKey {
        instance: app.engine.instance(),
        page: app.page,
        revision: app.engine.revision(),
        shape,
        change,
    };
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| {
        let previous = data.get_temp::<Preview>(id).filter(|p| p.key == key);
        data.insert_temp(
            id,
            Preview {
                key,
                pass,
                rendered: previous.and_then(|p| p.rendered),
            },
        );
    });
}

/// Apply the same command as the panel would commit, on a drawing used only
/// for the canvas. Cache it until either the control or the live pixels change.
pub(crate) fn preview_document(
    ctx: &egui::Context,
    app: &App,
    stack: Option<&BitmapRenderStack>,
) -> Option<BitmapPageImage> {
    if app.editor != EditorKind::Bitmap {
        return None;
    }
    let style =
        ctx.data(|data| data.get_temp::<(u64, BitmapPageImage)>(egui::Id::new(STYLE_PREVIEW_ID)));
    if let Some((pass, image)) = style {
        if pass == ctx.cumulative_pass_nr() {
            return Some(image);
        }
    }
    let (id, mut preview) = [ADJUSTMENT_PREVIEW_ID, PREVIEW_ID]
        .into_iter()
        .find_map(|key| {
            let id = egui::Id::new(key);
            let preview = ctx.data(|data| data.get_temp::<Preview>(id))?;
            if preview.pass == ctx.cumulative_pass_nr() && preview.key.matches_drawing(app) {
                Some((id, preview))
            } else {
                ctx.data_mut(|data| data.remove::<Preview>(id));
                None
            }
        })?;
    let key = &preview.key;
    let live = stack
        .zip(app.pixel_edit.as_ref())
        .and_then(|(stack, edit)| stack.preview_document(ctx, app.engine.shared_document(), edit));
    let live_revision = live.as_ref().map(|image| image.revision);
    if let Some((previous, image)) = &preview.rendered {
        if *previous == live_revision {
            return Some(image.clone());
        }
    }
    let shape = editable(app, key.shape)?;
    let fill = match &key.change {
        PreviewChange::Appearance(Change::Fill(fill)) if styled_fill(shape).is_some() => {
            Some(*fill)
        }
        _ => None,
    };
    let mut image = if let Some(fill) = fill {
        let ShapeKind::Bitmap {
            width_px,
            height_px,
            ..
        } = &shape.kind
        else {
            return None;
        };
        if u64::from(*width_px) * u64::from(*height_px) > 512 * 512
            && !crate::canvas::bitmap_transform_rested(ctx)
        {
            return None;
        }
        let backup = app
            .pixel_edit
            .as_ref()
            .filter(|edit| edit.shape == key.shape)
            .and_then(|edit| edit.bitmap_snapshot())
            .or_else(|| BitmapBackup::layer_style_picture(app, key.shape))?;
        let pixels = backup.styled_fill_pixels(fill)?;
        backup.layer_style_preview(app.doc(), &pixels)?
    } else {
        let cmd = match &key.change {
            PreviewChange::Appearance(change) => change.command(shape),
            PreviewChange::Adjustment(effect) => adjustment_command(shape, effect.clone()),
        }?;
        let mut doc = live
            .as_ref()
            .map_or_else(|| app.doc().clone(), |image| (*image.document).clone());
        cmd.apply(&mut doc).ok()?;
        BitmapPageImage {
            document: Arc::new(doc),
            revision: 0,
            pixels: live.and_then(|image| image.pixels),
        }
    };
    // The raster's other revisions belong either to the engine or to a
    // pixel session. A separate range prevents reusing either picture here.
    image.revision = (1 << 59) | preview.pass;
    preview.rendered = Some((live_revision, image.clone()));
    ctx.data_mut(|data| data.insert_temp(id, preview));
    Some(image)
}

#[cfg(test)]
pub(crate) fn set_blend(app: &mut App, id: ShapeId, blend: BlendMode) -> bool {
    apply(app, id, Change::Blend(blend))
}

#[cfg(test)]
fn set_fill(app: &mut App, id: ShapeId, fill: f64) -> bool {
    apply(app, id, Change::Fill(fill))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn bitmap_picture() -> (App, ShapeId) {
        let mut app = App::headless();
        app.open_bitmap_editor();
        let image = RgbaImage::from_pixel(8, 8, Rgba([30, 90, 150, 200]));
        assert!(app.insert_bitmap_picture(image, Some(app.page_rect().center())));
        let &[id] = app.selection.as_slice() else {
            panic!("one imported picture");
        };
        (app, id)
    }

    fn picture_shape(app: &App, id: ShapeId) -> &Shape {
        app.doc().find_shape(id).expect("picture layer")
    }

    #[test]
    fn blend_mode_round_trips_and_is_undoable() {
        let (mut app, id) = bitmap_picture();
        let before = app.engine.revision();
        assert!(set_blend(&mut app, id, BlendMode::Multiply));
        assert_ne!(app.engine.revision(), before);
        assert_eq!(
            appearance(picture_shape(&app, id)).blend,
            BlendMode::Multiply
        );

        app.undo();
        assert_eq!(appearance(picture_shape(&app, id)).blend, BlendMode::Normal);
        app.redo();
        assert_eq!(
            appearance(picture_shape(&app, id)).blend,
            BlendMode::Multiply
        );
    }

    #[test]
    fn blend_mode_ignores_unsupported_and_unchanged_values() {
        let (mut app, id) = bitmap_picture();
        let before = app.engine.revision();
        assert!(!set_blend(&mut app, id, BlendMode::Add));
        assert!(!set_blend(&mut app, id, BlendMode::Normal));
        assert_eq!(app.engine.revision(), before);
        assert_eq!(appearance(picture_shape(&app, id)).blend, BlendMode::Normal);
    }

    #[test]
    fn fill_opacity_round_trips_and_is_undoable() {
        let (mut app, id) = bitmap_picture();
        assert!(set_blend(&mut app, id, BlendMode::Multiply));
        assert!(set_fill(&mut app, id, 0.35));
        let current = appearance(picture_shape(&app, id));
        assert_eq!(current.blend, BlendMode::Multiply);
        assert!((current.fill - 0.35).abs() < f64::EPSILON);

        app.undo();
        let undone = appearance(picture_shape(&app, id));
        assert_eq!(undone.blend, BlendMode::Multiply);
        assert_eq!(undone.fill, 1.0);
        app.redo();
        assert!((appearance(picture_shape(&app, id)).fill - 0.35).abs() < f64::EPSILON);
    }

    #[test]
    fn fill_opacity_rejects_non_finite_and_unchanged_values_and_clamps_finite_values() {
        let (mut app, id) = bitmap_picture();
        let before = app.engine.revision();
        assert!(!set_fill(&mut app, id, f64::NAN));
        assert!(!set_fill(&mut app, id, f64::INFINITY));
        assert!(!set_fill(&mut app, id, 1.5));
        assert!(!set_fill(&mut app, id, 1.0));
        assert_eq!(app.engine.revision(), before);

        assert!(set_fill(&mut app, id, -0.5));
        assert_eq!(appearance(picture_shape(&app, id)).fill, 0.0);
        assert!(set_fill(&mut app, id, 1.5));
        assert_eq!(appearance(picture_shape(&app, id)).fill, 1.0);
    }

    #[test]
    fn appearance_changes_are_isolated_from_the_vector_picture_editor() {
        let (mut app, id) = bitmap_picture();
        let (key, _) = crate::documents::BITMAP_EDITOR_DATA;
        let mut doc = app.doc().clone();
        doc.data.retain(|(data_key, _)| data_key != key);
        app.open_document(doc, None);
        assert_eq!(app.editor, EditorKind::Vector);
        assert!(app.edit_bitmap_inside(id));

        let before_shape = picture_shape(&app, id).clone();
        let before_revision = app.engine.revision();
        assert!(!set_blend(&mut app, id, BlendMode::Multiply));
        assert!(!set_fill(&mut app, id, 0.35));
        assert_eq!(app.engine.revision(), before_revision);
        assert_eq!(picture_shape(&app, id).effects, before_shape.effects);
        assert_eq!(
            appearance(picture_shape(&app, id)),
            appearance(&before_shape)
        );
    }
}
