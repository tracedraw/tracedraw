//! Small previews of a standalone bitmap, sampled at the same source positions on every layer.

use crate::pixel_edit::{PixelImage, PixelLayer};
use image::{ImageBuffer, Pixel, RgbaImage};

impl PixelImage {
    /// Compose the pixels at the centres of the requested output cells. Pointwise
    /// layer operations then give the same colour as the full drawing at each
    /// sample. Effects depending on the surrounding picture need the full render.
    pub(crate) fn sampled_composite(
        &self,
        width: u32,
        height: u32,
        active_preview: Option<&RgbaImage>,
    ) -> Option<RgbaImage> {
        let size = self.img.dimensions();
        if width == 0 || height == 0 || width > size.0 || height > size.1 {
            return None;
        }
        if self.shown_bitmap_object_style().is_some()
            || self.layers.iter().any(|layer| {
                layer.visible
                    && layer.opacity > 0.0
                    && (layer.adjust.is_some()
                        || layer.shown_style().is_some()
                        || layer
                            .mask_for_composite(true)
                            .is_some_and(|(_, properties)| properties.feather > 0))
            })
        {
            return None;
        }
        let columns = centres(size.0, width);
        let rows = centres(size.1, height);
        let active = active_preview
            .filter(|picture| picture.dimensions() == size)
            .unwrap_or(&self.img);
        let active = sample(active, &columns, &rows)?;
        if !self.is_layered() {
            return Some(active);
        }
        let mut small = PixelImage::new(active);
        small.active = self.active;
        small.layers.clear();
        for (index, original) in self.layers.iter().enumerate() {
            let mut layer = PixelLayer::new(String::new());
            layer.visible = original.visible;
            layer.opacity = original.opacity;
            layer.merge = original.merge;
            layer.clip = original.clip;
            // A hidden adjustment layer does not become a clipping base.
            layer.adjust = original.adjust.clone();
            if layer.visible && layer.opacity > 0.0 {
                if index != self.active && original.img.dimensions() == size {
                    layer.img = sample(&original.img, &columns, &rows)?;
                }
                if let Some((mask, properties)) = original.mask_for_composite(true) {
                    if mask.dimensions() != size {
                        return None;
                    }
                    let mut coverage = sample(mask, &columns, &rows)?;
                    if !properties.is_default() {
                        for level in coverage.pixels_mut() {
                            level[0] = properties.alpha(level[0]);
                        }
                    }
                    layer.mask = Some(coverage);
                }
            }
            small.layers.push(layer);
        }
        small.composite_region([0, 0, width, height], None)
    }
}

fn centres(source: u32, target: u32) -> Vec<u32> {
    (0..target)
        .map(|at| {
            ((u64::from(at) * u64::from(source) + u64::from(source / 2)) / u64::from(target)) as u32
        })
        .collect()
}

fn sample<P: Pixel<Subpixel = u8> + 'static>(
    image: &ImageBuffer<P, Vec<u8>>,
    columns: &[u32],
    rows: &[u32],
) -> Option<ImageBuffer<P, Vec<u8>>> {
    let mut small = ImageBuffer::new(columns.len() as u32, rows.len() as u32);
    for (row, &y) in small.rows_mut().zip(rows) {
        for (pixel, &x) in row.zip(columns) {
            *pixel = *image.get_pixel_checked(x, y)?;
        }
    }
    Some(small)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixel_edit::MergeMode;
    use image::{GrayImage, Luma, Rgba};

    #[test]
    fn sampled_layers_match_full_composite_at_the_same_pixels() {
        let base = RgbaImage::from_fn(17, 11, |x, y| {
            Rgba([150, (x * 13) as u8, 91, (y * 21) as u8])
        });
        let mut picture = PixelImage::new(base);
        let ink = RgbaImage::from_fn(17, 11, |x, _| Rgba([(x * 11) as u8, 91, 42, 163]));
        picture.insert_layer("ink", ink);
        picture.layers[1].clip = true;
        picture.layers[1].opacity = 0.8;
        picture.layers[1].mask = Some(GrayImage::from_fn(17, 11, |x, y| {
            Luma([((x + y) * 9) as u8])
        }));
        let preview = RgbaImage::from_pixel(17, 11, Rgba([39, 173, 61, 199]));
        for mode in [MergeMode::Normal, MergeMode::Multiply, MergeMode::Screen] {
            picture.layers[1].merge = mode;
            let full = picture
                .composite_region([0, 0, 17, 11], Some(&preview))
                .unwrap();
            let small = picture.sampled_composite(4, 3, Some(&preview)).unwrap();
            for (y, source_y) in [1, 5, 9].into_iter().enumerate() {
                for (x, source_x) in [2, 6, 10, 14].into_iter().enumerate() {
                    assert_eq!(
                        small.get_pixel(x as u32, y as u32),
                        full.get_pixel(source_x, source_y)
                    );
                }
            }
        }
    }

    #[test]
    fn sampled_composites_leave_spatial_effects_to_the_full_render() {
        let mut picture = PixelImage::new(RgbaImage::from_pixel(17, 11, Rgba([10, 20, 30, 128])));
        picture.layers[0].adjust = Some(crate::fx::new_effect("gaussian_blur"));
        assert!(picture.sampled_composite(4, 3, None).is_none());
        picture.layers[0].visible = false;
        let hidden = picture.sampled_composite(4, 3, None).unwrap();
        assert!(hidden.pixels().all(|p| p[3] == 0));
        picture.layers[0].adjust = None;
        picture.layers[0].visible = true;
        let mut style = crate::pixel_style::LayerStyle::default();
        style.gradient_overlay.on = true;
        picture.layers[0].style = Some(style);
        assert!(picture.sampled_composite(4, 3, None).is_none());
        picture.layers[0].style = None;
        picture.bitmap_object_style = Some(style);
        assert!(picture.sampled_composite(4, 3, None).is_none());
        assert!(picture.sampled_composite(0, 3, None).is_none());
        assert!(picture.sampled_composite(18, 3, None).is_none());
    }
}
