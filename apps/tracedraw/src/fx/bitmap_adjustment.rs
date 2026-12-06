//! Adjustments offered by the standalone bitmap layer panel.

use image::{Rgba, RgbaImage};
use std::collections::BTreeMap;

use super::util::{clamp8, luma, map_lut, map_px};
use super::{no_reach, range, EffectSpec, P};

const EFFECTS: [EffectSpec; 3] = [
    EffectSpec {
        id: "bitmap_exposure",
        params: &[
            range("exposure", -20.0, 20.0, 0.0, 0.01),
            range("offset", -0.5, 0.5, 0.0, 0.001),
            range("gamma", 0.01, 9.99, 1.0, 0.01),
        ],
        apply: exposure,
        reach: no_reach,
    },
    EffectSpec {
        id: "bitmap_vibrance",
        params: &[
            range("vibrance", -100.0, 100.0, 0.0, 1.0),
            range("saturation", -100.0, 100.0, 0.0, 1.0),
        ],
        apply: vibrance,
        reach: no_reach,
    },
    EffectSpec {
        id: "bitmap_threshold",
        params: &[range("threshold", 0.0, 255.0, 128.0, 1.0)],
        apply: threshold,
        reach: no_reach,
    },
];

pub(super) fn spec(id: &str) -> Option<&'static EffectSpec> {
    EFFECTS.iter().find(|effect| effect.id == id)
}

fn exposure(img: &RgbaImage, p: &P) -> RgbaImage {
    let gain = p.f32("exposure").exp2();
    let offset = p.f32("offset");
    let gamma = p.f32("gamma").recip();
    // The transfer is the same on all three channels, so compute it once
    // for each possible input value and use the table for the whole layer.
    let mut lut = [0; 256];
    for (input, output) in lut.iter_mut().enumerate() {
        let encoded = input as f32 / 255.0;
        let linear = if encoded <= 0.04045 {
            encoded / 12.92
        } else {
            ((encoded + 0.055) / 1.055).powf(2.4)
        };
        let adjusted = (linear * gain + offset).max(0.0).powf(gamma);
        let encoded = if adjusted <= 0.003_130_8 {
            adjusted * 12.92
        } else {
            1.055 * adjusted.powf(1.0 / 2.4) - 0.055
        };
        *output = clamp8(encoded * 255.0);
    }
    map_lut(img, &lut)
}

fn vibrance(img: &RgbaImage, p: &P) -> RgbaImage {
    let Some(spec) = super::spec("image_adjustments") else {
        return img.clone();
    };
    let values = BTreeMap::from([
        ("vibrance".into(), p.f("vibrance")),
        ("saturation".into(), p.f("saturation")),
    ]);
    (spec.apply)(
        img,
        &P {
            spec,
            values: &values,
        },
    )
}

fn threshold(img: &RgbaImage, p: &P) -> RgbaImage {
    let level = p.f32("threshold");
    map_px(img, |_, _, pixel| {
        let tone = if luma(pixel).round() >= level { 255 } else { 0 };
        Rgba([tone, tone, tone, pixel[3]])
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fx::{bitmap_adjustment_effects, lens_effects, new_effect};

    fn run(id: &str, pixels: &[[u8; 4]], values: &[(&str, f64)]) -> Vec<u8> {
        let mut effect = new_effect(id);
        effect
            .params
            .extend(values.iter().map(|(key, value)| ((*key).into(), *value)));
        let mut rgba = pixels.iter().flatten().copied().collect();
        bitmap_adjustment_effects(&[effect], pixels.len() as u32, 1, &mut rgba);
        rgba
    }

    #[test]
    fn bitmap_adjustment_exposure_uses_stops_offset_and_gamma() {
        let input = [[128, 64, 0, 177]];
        assert_eq!(run("bitmap_exposure", &input, &[]), input.concat());
        let brighter = run("bitmap_exposure", &input, &[("exposure", 1.0)]);
        assert!((174..=176).contains(&brighter[0]));
        assert!(brighter[1] > 64);
        assert_eq!(brighter[2..], [0, 177]);
        assert!(run("bitmap_exposure", &input, &[("offset", 0.1)])[2] > 0);
        assert!(run("bitmap_exposure", &input, &[("gamma", 2.0)])[0] > 128);
    }

    #[test]
    fn bitmap_adjustment_vibrance_spares_saturated_colors_and_preserves_alpha() {
        let input = [[120, 100, 80, 149], [255, 0, 0, 222], [100, 100, 100, 33]];
        assert_eq!(run("bitmap_vibrance", &input, &[]), input.concat());
        let boosted = run("bitmap_vibrance", &input, &[("vibrance", 100.0)]);
        assert!(boosted[0] > 120 && boosted[2] < 80);
        assert_eq!(boosted[3], 149);
        assert_eq!(boosted[4..], input[1..].concat());
        let gray = run("bitmap_vibrance", &input, &[("saturation", -100.0)]);
        assert!(gray[..3].iter().all(|&channel| channel == gray[0]));
        assert_eq!(gray[3], 149);
    }

    #[test]
    fn bitmap_adjustment_threshold_classifies_both_sides_and_the_boundary() {
        let input = [[127, 127, 127, 0], [128, 128, 128, 91], [0, 255, 0, 173]];
        assert_eq!(
            run("bitmap_threshold", &input, &[]),
            [0, 0, 0, 0, 255, 255, 255, 91, 255, 255, 255, 173],
        );
        assert_eq!(
            run("bitmap_threshold", &input, &[("threshold", 200.0)]),
            [0, 0, 0, 0, 0, 0, 0, 91, 0, 0, 0, 173],
        );
    }

    #[test]
    fn bitmap_adjustment_callback_is_separate_from_lenses_and_keeps_the_effect_order() {
        let mut threshold = new_effect("bitmap_threshold");
        threshold.params.insert("threshold".into(), 192.0);
        let mut effects = [threshold, new_effect("invert_colors")];
        let input = vec![100, 100, 100, 91];

        let mut lens = input.clone();
        lens_effects(&effects, 1, 1, &mut lens);
        assert_eq!(lens, [155, 155, 155, 91]);

        let mut bitmap = input.clone();
        bitmap_adjustment_effects(&effects, 1, 1, &mut bitmap);
        assert_eq!(bitmap, [255, 255, 255, 91]);

        let mut reversed = input;
        effects.reverse();
        bitmap_adjustment_effects(&effects, 1, 1, &mut reversed);
        assert_eq!(reversed, [0, 0, 0, 91]);
    }

    #[test]
    fn bitmap_adjustment_specs_stay_out_of_the_effect_catalog() {
        for effect in &EFFECTS {
            assert!(super::super::spec(effect.id).is_none());
            assert!(super::super::bitmap_adjustment_spec(effect.id).is_some());
        }
    }
}
