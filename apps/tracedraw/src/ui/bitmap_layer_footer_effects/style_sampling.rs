//! Convert document pixels to the sampling grid of a standalone picture.

use crate::bitmap_size_pixels::scale_style_lengths;
use crate::pixel_edit::PixelImage;
use crate::pixel_edit_app::BitmapBackup;
use crate::pixel_style::LayerStyle;

#[derive(Clone, Copy)]
pub(super) struct Sampling {
    native: ((u32, u32), f32),
    refined: ((u32, u32), f32),
}

impl Sampling {
    pub(super) fn new(snapshot: &BitmapBackup, dpi: f64, picture: bool) -> Self {
        let size = snapshot.pixels().img.dimensions();
        let native = (size, 1.0);
        let unchanged = Self {
            native,
            refined: native,
        };
        if !picture || size.0 == 0 || size.1 == 0 {
            return unchanged;
        }
        let [a, b, c, d, _, _] = snapshot.image_to_page().as_coeffs();
        let pixels_per_mm = dpi / 25.4;
        let x = a.hypot(b) * pixels_per_mm;
        let y = c.hypot(d) * pixels_per_mm;
        let native_gain = 1.0 / (x.sqrt() * y.sqrt());
        if !native_gain.is_finite() || native_gain <= 0.0 {
            return unchanged;
        }
        let native = (size, native_gain as f32);
        // Raise sampling density for a stretched image so a small radius or
        // offset can still be drawn. Keep at least the original resolution.
        let density = (1.0 / x.min(y)).max(1.0);
        let width = (f64::from(size.0) * x * density).round();
        let height = (f64::from(size.1) * y * density).round();
        let buffers = snapshot.pixels().layers.len().max(1) as f64;
        let budget = if cfg!(target_arch = "wasm32") {
            1_000_000.0
        } else {
            4_000_000.0
        };
        let refined = if width * height * buffers <= budget && width.max(height) <= 16_384.0 {
            let grid = (width as u32, height as u32);
            let scale_x = width / f64::from(size.0);
            let scale_y = height / f64::from(size.1);
            (grid, (native_gain * (scale_x * scale_y).sqrt()) as f32)
        } else {
            native
        };
        Self { native, refined }
    }

    pub(super) fn document_style(self, mut style: LayerStyle) -> LayerStyle {
        scale_style_lengths(&mut style, 1.0 / self.native.1);
        style
    }

    pub(super) fn corrects_legacy_style(self, style: LayerStyle) -> bool {
        (self.native.1 - 1.0).abs() > 0.001 && spatial(style)
    }

    pub(super) fn plan(self, mut style: LayerStyle) -> ((u32, u32), LayerStyle) {
        let (grid, gain) = if spatial(style) {
            self.refined
        } else {
            self.native
        };
        scale_style_lengths(&mut style, gain);
        (grid, style)
    }
}

fn spatial(style: LayerStyle) -> bool {
    style.on
        && (style.drop_shadow.on
            || style.inner_shadow.on
            || style.outer_glow.on
            || style.inner_glow.on
            || style.bevel.on
            || style.satin.on
            || style.stroke.on
            || style.pattern_overlay.on)
}

pub(super) fn resample(pixels: &mut PixelImage, grid: (u32, u32)) {
    if pixels.img.dimensions() != grid {
        crate::bitmap_size_pixels::resample_style_pixels(pixels, grid);
    }
}
