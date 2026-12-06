//! List editable effects without reading or allocating their saved pixel buffers.

use super::Effect;
use crate::app::App;
use crate::bitmap_layer_appearance;
use crate::pixel_edit::PixelLayer;
use crate::pixel_keep;
use crate::pixel_style::LayerStyle;
use serde::Deserialize;
use std::cell::RefCell;
use std::collections::HashMap;
use tracedraw_core::{Shape, ShapeId, ShapeKind};

const CONFIGURED_EFFECTS: &str = "bitmap.style_effects";

pub(in crate::ui) struct LayerEffects {
    pub shown: bool,
    pub items: Vec<(Effect, bool)>,
}

#[derive(Clone, Copy)]
struct Summary {
    shown: bool,
    active: u16,
    configured: u16,
}

impl Summary {
    fn new(style: LayerStyle, configured: u16) -> Option<Self> {
        let active = enabled_mask(&style);
        let configured = configured | active;
        (configured != 0).then_some(Self {
            shown: style.on,
            active,
            configured,
        })
    }

    fn items(self) -> LayerEffects {
        LayerEffects {
            shown: self.shown,
            items: Effect::ALL
                .into_iter()
                .filter(|effect| self.configured & effect.bit() != 0)
                .map(|effect| (effect, self.active & effect.bit() != 0))
                .collect(),
        }
    }
}

#[derive(Default)]
struct Cache {
    document: (u64, u64),
    summaries: HashMap<ShapeId, Option<Summary>>,
}

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::new(Cache::default());
}

pub(in crate::ui) fn has_layer_effects(app: &App, shape: &Shape) -> bool {
    summary(app, shape).is_some()
}

pub(in crate::ui) fn layer_effects(app: &App, shape: &Shape) -> Option<LayerEffects> {
    summary(app, shape).map(Summary::items)
}

pub(in crate::ui) fn pixel_layer_effects(layer: &PixelLayer) -> Option<LayerEffects> {
    Summary::new(layer.style?, layer.configured_style_effects).map(Summary::items)
}

fn summary(app: &App, shape: &Shape) -> Option<Summary> {
    if !matches!(&shape.kind, ShapeKind::Bitmap { .. }) {
        return None;
    }
    let configured = configured_mask(shape);
    if let Some(edit) = app
        .pixel_edit
        .as_ref()
        .filter(|edit| edit.edits_document_picture() && edit.shape == shape.id)
    {
        if let Some(style) = edit.pi.bitmap_object_style {
            return Summary::new(style, configured);
        }
        let [layer] = edit.pi.layers.as_slice() else {
            return None;
        };
        return Summary::new(layer.style?, configured | layer.configured_style_effects);
    }
    CACHE.with_borrow_mut(|cache| {
        let document = (app.engine.instance(), app.engine.revision());
        if cache.document != document {
            cache.document = document;
            cache.summaries.clear();
        }
        *cache.summaries.entry(shape.id).or_insert_with(|| {
            let (style, layer_effects) = saved_style(shape)?;
            Summary::new(style, configured | layer_effects)
        })
    })
}

fn saved_style(shape: &Shape) -> Option<(LayerStyle, u16)> {
    if let Some(style) = bitmap_layer_appearance::object_style(shape) {
        return Some((style, 0));
    }
    let ShapeKind::Bitmap { png, .. } = &shape.kind else {
        return None;
    };
    let (_, saved) = shape
        .data
        .iter()
        .find(|(key, _)| key == pixel_keep::DATA_KEY)?;
    #[derive(Deserialize)]
    struct Saved {
        check: String,
        active: usize,
        layers: Vec<SavedLayer>,
    }
    #[derive(Deserialize)]
    struct SavedLayer {
        style: Option<LayerStyle>,
        #[serde(default)]
        configured_style_effects: u16,
    }
    let saved: Saved = serde_json::from_str(saved).ok()?;
    let [layer] = saved.layers.as_slice() else {
        // A compound picture has its own effect stack. Its components are
        // listed separately while editing the picture's pixels.
        return None;
    };
    let style = layer.style?;
    if saved.active != 0
        || u64::from_str_radix(&saved.check, 16).ok()? != pixel_keep::fingerprint(png)
    {
        return None;
    }
    Some((style, layer.configured_style_effects))
}

pub(super) fn configured_mask(shape: &Shape) -> u16 {
    shape
        .data
        .iter()
        .find(|(key, _)| key == CONFIGURED_EFFECTS)
        .and_then(|(_, value)| value.parse().ok())
        .unwrap_or_default()
}

pub(super) fn enabled_mask(style: &LayerStyle) -> u16 {
    Effect::ALL
        .into_iter()
        .filter(|effect| effect.enabled(style))
        .map(Effect::bit)
        .fold(0, |mask, bit| mask | bit)
}

pub(super) fn store_configured(data: &mut Vec<(String, String)>, mask: u16) {
    if let Some((_, value)) = data.iter_mut().find(|(key, _)| key == CONFIGURED_EFFECTS) {
        *value = mask.to_string();
    } else if mask != 0 {
        data.push((CONFIGURED_EFFECTS.into(), mask.to_string()));
    }
}
