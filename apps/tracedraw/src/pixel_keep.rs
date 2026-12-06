//! A picture's layers kept after Bitmaps > Edit Inside's Finish (#4112).
//!
//! Finish puts the layers together into the picture on the page. The
//! layers can also stay: while the drawing is open (kept in memory, on
//! by default) and, when asked, in the drawing's file (as the picture's
//! object data `pixel.layers`, hidden from the Object Data panel by its
//! dotted name). Either way they carry the fingerprint of the picture
//! they were put together into: when the picture changed since (an undo,
//! another edit, a picture swapped), the layers no longer fit it and the
//! picture opens as it is.

use crate::pixel_edit::{MergeMode, PixelImage, PixelLayer};
use base64::Engine as _;
use image::{GrayImage, RgbaImage};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tracedraw_core::{BitmapMaskProperties, Shape, ShapeId, ShapeKind};

/// The object data name of layers saved in the drawing's file.
pub const DATA_KEY: &str = "pixel.layers";

/// Check for a compound picture without decoding its saved layer pixels.
pub(crate) fn has_multiple_saved_layers(shape: &Shape) -> bool {
    #[derive(Deserialize)]
    struct SavedLayerCount<'a> {
        #[serde(borrow)]
        check: &'a str,
        layers: Vec<serde::de::IgnoredAny>,
    }

    let ShapeKind::Bitmap { png, .. } = &shape.kind else {
        return false;
    };
    let Some((_, saved)) = shape.data.iter().find(|(key, _)| key == DATA_KEY) else {
        return false;
    };
    serde_json::from_str::<SavedLayerCount<'_>>(saved).is_ok_and(|saved| {
        saved.layers.len() > 1
            && u64::from_str_radix(saved.check, 16).is_ok_and(|check| check == fingerprint(png))
    })
}

#[derive(Deserialize)]
struct SavedMaskLayer<'a> {
    #[serde(default, borrow)]
    mask: Option<&'a str>,
    #[serde(default)]
    mask_properties: BitmapMaskProperties,
}

fn saved_mask_layer(saved: &str) -> Option<SavedMaskLayer<'_>> {
    #[derive(Deserialize)]
    struct MaskLayers<'a> {
        active: usize,
        #[serde(borrow)]
        layers: Vec<SavedMaskLayer<'a>>,
    }

    let saved: MaskLayers<'_> = serde_json::from_str(saved).ok()?;
    let [layer] = <[_; 1]>::try_from(saved.layers).ok()?;
    (saved.active == 0 && layer.mask.is_some()).then_some(layer)
}

/// Read mask properties without decoding its PNG or source pixels.
pub(crate) fn mask_properties(shape: &Shape) -> Option<BitmapMaskProperties> {
    if let Some(properties) = BitmapMaskProperties::from_data(&shape.data) {
        return properties;
    }
    let (_, saved) = shape.data.iter().find(|(key, _)| key == DATA_KEY)?;
    Some(saved_mask_layer(saved)?.mask_properties.normalized())
}

/// Decode only the saved active mask for its layer row preview.
pub(crate) fn saved_bitmap_mask(saved: &str) -> Option<GrayImage> {
    gray_png_from_base64(saved_mask_layer(saved)?.mask?)
}

pub(crate) fn update_mask_properties(data: &mut Vec<(String, String)>, pi: &PixelImage) {
    let properties = match (pi.active, pi.layers.as_slice()) {
        (0, [layer]) if layer.mask.is_some() => Some(layer.mask_properties),
        _ => None,
    };
    BitmapMaskProperties::update_data(data, properties);
}

/// Pictures whose layers are kept in memory at most: the oldest goes.
const MOST: usize = 8;

/// A fingerprint of a picture's PNG bytes (FNV-1a).
pub fn fingerprint(png: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in png {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h ^ png.len() as u64
}

/// The layers of a picture kept in memory.
#[derive(Debug, Clone, PartialEq)]
pub struct Kept {
    pub shape: ShapeId,
    /// The fingerprint of the picture they were put together into.
    pub check: u64,
    /// Every layer with its own pixels, bottom first.
    pub layers: Vec<PixelLayer>,
    pub active: usize,
}

/// The pictures' layers kept while the drawings are open, newest last.
#[derive(Debug, Clone, Default)]
pub struct KeptLayers {
    list: Vec<Kept>,
}

impl KeptLayers {
    /// Keep `pi`'s layers for the picture `shape`, put together into the
    /// PNG `png`.
    pub fn keep(&mut self, shape: ShapeId, png: &[u8], pi: &PixelImage) {
        self.forget(shape);
        self.list.push(Kept {
            shape,
            check: fingerprint(png),
            layers: whole_layers(pi),
            active: pi.active,
        });
        if self.list.len() > MOST {
            self.list.remove(0);
        }
    }

    pub fn forget(&mut self, shape: ShapeId) {
        self.list.retain(|k| k.shape != shape);
    }

    pub fn clear(&mut self) {
        self.list.clear();
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    /// The layers kept for `shape`, when its picture is still `png`.
    pub fn get(&self, shape: ShapeId, png: &[u8]) -> Option<&Kept> {
        let check = fingerprint(png);
        self.list
            .iter()
            .find(|k| k.shape == shape && k.check == check)
    }
}

#[derive(Debug)]
pub(crate) struct BitmapKept {
    key: (u64, ShapeId),
    png_fingerprint: u64,
    saved_fingerprint: u64,
    pub(crate) layers: Vec<PixelLayer>,
    pub(crate) active: usize,
}

/// Decoded layers that standalone bitmap sessions have written to the document.
/// Background style rendering can borrow a snapshot without copying pixel buffers.
#[derive(Debug, Clone, Default)]
pub(crate) struct BitmapKeptLayers {
    list: Vec<Arc<BitmapKept>>,
}

impl BitmapKeptLayers {
    pub(crate) fn keep(&mut self, key: (u64, ShapeId), png: &[u8], saved: &str, mut pi: PixelImage) {
        if let Some(layer) = pi.layers.get_mut(pi.active) {
            layer.img = pi.img;
        }
        for layer in &mut pi.layers {
            if let Some(text) = &mut layer.text {
                shift_text(text, pi.origin);
            }
        }
        self.forget(key);
        self.list.push(Arc::new(BitmapKept {
            key,
            png_fingerprint: fingerprint(png),
            saved_fingerprint: fingerprint(saved.as_bytes()),
            layers: pi.layers,
            active: pi.active,
        }));
        if self.list.len() > MOST {
            self.list.remove(0);
        }
    }

    pub(crate) fn forget(&mut self, key: (u64, ShapeId)) {
        self.list.retain(|kept| kept.key != key);
    }

    pub(crate) fn clear(&mut self) {
        self.list.clear();
    }

    pub(crate) fn get(&self, key: (u64, ShapeId), png: &[u8], saved: &str) -> Option<&BitmapKept> {
        let kept = self.list.iter().find(|kept| kept.key == key)?;
        // Undo can change a layer's settings while leaving the composited PNG unchanged.
        (kept.png_fingerprint == fingerprint(png)
            && kept.saved_fingerprint == fingerprint(saved.as_bytes()))
        .then_some(kept.as_ref())
    }
}

/// `pi`'s layers, the one in use with its pixels.
pub fn whole_layers(pi: &PixelImage) -> Vec<PixelLayer> {
    let mut layers = pi.layers.clone();
    if let Some(l) = layers.get_mut(pi.active) {
        l.img = pi.img.clone();
    }
    layers
}

/// Put `layers` (each with its own pixels) in `pi` in place of its one
/// layer, `active` in use. False, and `pi` unchanged, when they do not
/// fit its size.
pub fn restore(pi: &mut PixelImage, mut layers: Vec<PixelLayer>, active: usize) -> bool {
    let size = pi.img.dimensions();
    let fits = !layers.is_empty()
        && active < layers.len()
        && layers.iter().all(|l| {
            l.img.dimensions() == size && l.mask.as_ref().is_none_or(|m| m.dimensions() == size)
        });
    if !fits {
        return false;
    }
    pi.img = std::mem::replace(&mut layers[active].img, RgbaImage::new(0, 0));
    pi.layers = layers;
    pi.active = active;
    true
}

#[derive(Serialize, Deserialize)]
struct SavedLayer {
    name: String,
    opacity: f32,
    merge: MergeMode,
    visible: bool,
    locked: bool,
    clip: bool,
    #[serde(default)]
    adjust: Option<tracedraw_core::BitmapEffect>,
    /// The pixels as base64 PNG.
    img: String,
    #[serde(default)]
    mask: Option<String>,
    #[serde(default, skip_serializing_if = "tracedraw_core::BitmapMaskProperties::is_default")]
    mask_properties: tracedraw_core::BitmapMaskProperties,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    style: Option<crate::pixel_style::LayerStyle>,
    #[serde(default, skip_serializing_if = "zero_effects")]
    configured_style_effects: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<crate::pixel_text::PixelText>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    bitmap_shape: bool,
}

fn zero_effects(mask: &u16) -> bool {
    *mask == 0
}

#[derive(Serialize, Deserialize)]
struct Saved {
    /// The fingerprint of the picture they were put together into, in
    /// hex (a JSON number would lose bits).
    check: String,
    active: usize,
    layers: Vec<SavedLayer>,
}

/// The kinds in older saved layer stacks, without decoding pixel payloads.
pub(crate) fn saved_kinds(text: &str) -> Option<u8> {
    #[derive(Deserialize)]
    struct Flags {
        layers: Vec<FlagsPerLayer>,
    }

    #[derive(Deserialize)]
    struct FlagsPerLayer {
        adjust: Option<serde::de::IgnoredAny>,
        text: Option<serde::de::IgnoredAny>,
        #[serde(default)]
        bitmap_shape: bool,
    }

    let flags: Flags = serde_json::from_str(text).ok()?;
    Some(flags.layers.into_iter().fold(0, |mask, layer| {
        use crate::bitmap_layer_kind::Kind;
        let kind = if layer.adjust.is_some() {
            Kind::Adjustment
        } else if layer.text.is_some() {
            Kind::Text
        } else if layer.bitmap_shape {
            Kind::Shape
        } else {
            Kind::Pixels
        };
        mask | kind.bit()
    }))
}

fn png_rgba(img: &RgbaImage) -> Option<String> {
    let png = crate::bitmap_fx::encode(img)?;
    Some(base64::engine::general_purpose::STANDARD.encode(png))
}

fn png_gray(m: &GrayImage) -> Option<String> {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    use image::ImageEncoder;
    let mut buf = Vec::new();
    PngEncoder::new_with_quality(&mut buf, CompressionType::Fast, FilterType::Sub)
        .write_image(m.as_raw(), m.width(), m.height(), image::ExtendedColorType::L8)
        .ok()?;
    Some(base64::engine::general_purpose::STANDARD.encode(buf))
}

fn unbase64(s: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(s).ok()
}

fn gray_png_from_base64(s: &str) -> Option<GrayImage> {
    Some(
        image::load_from_memory_with_format(&unbase64(s)?, image::ImageFormat::Png)
            .ok()?
            .into_luma8(),
    )
}

/// `pi`'s layers as object data text, for the picture put together into
/// the PNG `png`.
pub fn save(pi: &PixelImage, png: &[u8]) -> Option<String> {
    save_at_origin(pi, png, (0, 0))
}

fn shift_text(text: &mut crate::pixel_text::PixelText, origin: (i64, i64)) {
    text.at.0 -= origin.0 as f32;
    text.at.1 -= origin.1 as f32;
}

/// Save layer pixels in place and express text relative to the saved image's top left.
pub(crate) fn save_at_origin(pi: &PixelImage, png: &[u8], origin: (i64, i64)) -> Option<String> {
    let layers = pi.layers.iter().enumerate()
        .map(|(index, l)| {
            Some(SavedLayer {
                name: l.name.clone(),
                opacity: l.opacity,
                merge: l.merge,
                visible: l.visible,
                locked: l.locked,
                clip: l.clip,
                adjust: l.adjust.clone(),
                img: png_rgba(pi.layer_pixels(index)?)?,
                mask: match &l.mask {
                    Some(m) => Some(png_gray(m)?),
                    None => None,
                },
                mask_properties: l.mask_properties,
                style: l.style,
                configured_style_effects: l.configured_style_effects,
                text: l.text.clone().map(|mut text| {
                    shift_text(&mut text, origin);
                    text
                }),
                bitmap_shape: l.bitmap_shape,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    serde_json::to_string(&Saved {
        check: format!("{:016x}", fingerprint(png)),
        active: pi.active,
        layers,
    })
    .ok()
}

/// The layers saved in `text`, when they were put together into the
/// picture `png`; the layer in use.
pub fn load(text: &str, png: &[u8]) -> Option<(Vec<PixelLayer>, usize)> {
    let saved: Saved = serde_json::from_str(text).ok()?;
    if u64::from_str_radix(&saved.check, 16).ok()? != fingerprint(png) {
        return None;
    }
    let layers = saved
        .layers
        .into_iter()
        .map(|s| {
            let img = crate::bitmap_fx::decode(&unbase64(&s.img)?)?;
            let mask = match s.mask {
                Some(mask) => Some(gray_png_from_base64(&mask)?),
                None => None,
            };
            Some(PixelLayer {
                name: s.name,
                img,
                opacity: s.opacity.clamp(0.0, 1.0),
                merge: s.merge,
                visible: s.visible,
                locked: s.locked,
                mask,
                mask_properties: s.mask_properties.normalized(),
                clip: s.clip,
                adjust: s.adjust,
                style: s.style,
                configured_style_effects: s.configured_style_effects,
                text: s.text,
                bitmap_shape: s.bitmap_shape,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some((layers, saved.active))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Luma, Rgba};

    fn layered() -> PixelImage {
        let mut pi = PixelImage::new(RgbaImage::from_pixel(6, 4, Rgba([200, 10, 10, 255])));
        pi.add_layer("Top".to_string());
        pi.img.put_pixel(1, 1, Rgba([0, 0, 255, 255]));
        assert!(pi.add_layer_mask());
        if let Some(m) = pi.layers[pi.active].mask.as_mut() {
            m.put_pixel(2, 2, Luma([0]));
        }
        pi.layers[pi.active].opacity = 0.5;
        pi
    }

    #[test]
    fn layers_saved_as_text_come_back_only_for_the_same_picture() {
        let pi = layered();
        let png = b"picture as put together";
        let text = save(&pi, png).expect("saved");
        let (layers, active) = load(&text, png).expect("loaded");
        assert_eq!(active, pi.active);
        assert_eq!(layers, whole_layers(&pi));
        assert!(load(&text, b"another picture").is_none());
        let mut back = PixelImage::new(RgbaImage::new(6, 4));
        assert!(restore(&mut back, layers, active));
        assert_eq!(back.img, pi.img);
        assert_eq!(back.layers[0].img, pi.layers[0].img);
        assert!(back.layers[back.active].img.width() == 0);
        // Layers of another size never go in.
        let mut small = PixelImage::new(RgbaImage::new(3, 3));
        assert!(!restore(&mut small, whole_layers(&pi), 1));
        assert_eq!(small.layers.len(), 1);
    }

    #[test]
    fn bitmap_mask_properties_round_trip_without_replacing_the_editable_mask() {
        use tracedraw_core::BitmapMaskProperties;

        let mut pi = layered();
        let png = b"flattened picture";
        let old_text = save(&pi, png).expect("old format without mask metadata");
        assert!(!old_text.contains("mask_properties"));
        let (legacy, active) = load(&old_text, png).expect("load old mask");
        let original = legacy[active].mask.clone();
        assert_eq!(legacy[active].mask_properties, BitmapMaskProperties::default());
        let values = BitmapMaskProperties { enabled: false, density: 47, feather: 5, inverted: true };
        pi.layers[active].mask_properties = values;

        let saved = save(&pi, png).expect("save mask settings");
        let (layers, active) = load(&saved, png).expect("reopen mask settings");
        assert_eq!(layers[active].mask_properties, values);
        assert_eq!(layers[active].mask, original);
        assert!(saved_bitmap_mask(&saved).is_none());

        pi.layers.remove(0);
        pi.active = 0;
        let saved = save(&pi, png).expect("save a single masked layer");
        assert_eq!(saved_bitmap_mask(&saved), original);
    }

    #[test]
    fn standalone_kept_layers_match_the_document_and_picture() {
        let mut first = layered();
        first.layers[0].name = "First drawing".into();
        let mut second = first.clone();
        second.layers[0].name = "Second drawing".into();
        let shape = ShapeId(1);
        let png = b"same picture";
        let first_saved = save(&first, png).expect("first layer stack");
        let second_saved = save(&second, png).expect("second layer stack");
        let mut kept = BitmapKeptLayers::default();
        kept.keep((1, shape), png, &first_saved, first);
        kept.keep((2, shape), png, &second_saved, second);
        for (drawing, name, saved) in [
            (1, "First drawing", &first_saved),
            (2, "Second drawing", &second_saved),
        ] {
            let entry = kept.get((drawing, shape), png, saved).expect("layers");
            assert_eq!(entry.layers[0].name, name);
            assert_eq!(entry.layers[entry.active].img.get_pixel(1, 1).0, [0, 0, 255, 255]);
        }
        assert!(kept.get((1, shape), png, &second_saved).is_none());
        assert!(kept.get((1, shape), b"different picture", &first_saved).is_none());
        kept.forget((2, shape));
        assert!(kept.get((2, shape), png, &second_saved).is_none());
        assert!(kept.get((1, shape), png, &first_saved).is_some());
    }

    #[test]
    fn kept_layers_go_with_their_picture_and_the_oldest_goes_first() {
        let pi = layered();
        let mut kept = KeptLayers::default();
        let id = |n: u64| ShapeId(n);
        kept.keep(id(1), b"a", &pi);
        assert!(kept.get(id(1), b"a").is_some());
        assert!(kept.get(id(1), b"b").is_none(), "the picture changed");
        assert!(kept.get(id(2), b"a").is_none());
        kept.keep(id(1), b"b", &pi);
        assert_eq!(kept.len(), 1, "one entry a picture");
        for n in 2..=MOST as u64 + 1 {
            kept.keep(id(n), b"a", &pi);
        }
        assert_eq!(kept.len(), MOST);
        assert!(kept.get(id(1), b"b").is_none(), "the oldest went");
    }
}
