//! Cached textures for transforming pixels in the standalone bitmap workspace.

use crate::pixel_edit::Dirty;
use crate::pixel_ops::{self, Placement};
use egui::{Color32, ColorImage, Context, Mesh, Painter, Pos2, TextureHandle, TextureOptions};
use image::{GrayImage, RgbaImage};

pub(super) struct BitmapMovePreview {
    pub(super) key: (u64, Dirty),
    size: (u32, u32),
    stationary: TextureHandle,
    moving: TextureHandle,
}

impl BitmapMovePreview {
    pub(super) fn new(
        ctx: &Context,
        image: &RgbaImage,
        selection: &GrayImage,
        key: (u64, Dirty),
    ) -> Option<Self> {
        let size = image.dimensions();
        let (_, bounds) = key;
        let [left, top, right, bottom] = bounds;
        if selection.dimensions() != size
            || left >= right
            || top >= bottom
            || right > size.0
            || bottom > size.1
        {
            return None;
        }
        // Two textures are uploaded once per drag. Limit the initial
        // sampling work even when the source is a very large bitmap.
        let limit = ctx.input(|input| input.max_texture_side.min(2048)) as u32;
        if limit == 0 {
            return None;
        }
        let texture = |name, [x0, y0, x1, y1]: Dirty, moving| {
            let (width, height) = (x1 - x0, y1 - y0);
            let longest = width.max(height);
            let scale = |side| {
                let capped = u64::from(longest.min(limit));
                ((u64::from(side) * capped + u64::from(longest / 2)) / u64::from(longest)).max(1)
                    as u32
            };
            let (w, h) = (scale(width), scale(height));
            let sample = |i, dest, source| {
                ((u64::from(i) * 2 + 1) * u64::from(source) / (2 * u64::from(dest))) as u32
            };
            let mut colors = Vec::with_capacity((w * h) as usize);
            for i in 0..h {
                let y = y0 + sample(i, h, height);
                for j in 0..w {
                    let x = x0 + sample(j, w, width);
                    let [r, g, b, a] = image.get_pixel(x, y).0;
                    let selected = selection.get_pixel(x, y)[0];
                    let weight = if moving { selected } else { 255 - selected };
                    let alpha = (u16::from(a) * u16::from(weight) + 127) / 255;
                    colors.push(Color32::from_rgba_unmultiplied(r, g, b, alpha as u8));
                }
            }
            let color_image = ColorImage::new([w as usize, h as usize], colors);
            ctx.load_texture(name, color_image, TextureOptions::NEAREST)
        };
        Some(Self {
            key,
            size,
            stationary: texture("bitmap_move_stationary", [0, 0, size.0, size.1], false),
            moving: texture("bitmap_move_selection", bounds, true),
        })
    }

    pub(super) fn paint(
        &self,
        painter: &Painter,
        map: &dyn Fn(f32, f32) -> Pos2,
        placement: &Placement,
    ) {
        let draw = |texture: &TextureHandle, corners: [(f32, f32); 4], flip_x, flip_y| {
            let mut mesh = Mesh::with_texture(texture.id());
            let uvs = [
                Pos2::ZERO,
                egui::pos2(1.0, 0.0),
                egui::pos2(1.0, 1.0),
                egui::pos2(0.0, 1.0),
            ];
            for ((x, y), mut uv) in corners.into_iter().zip(uvs) {
                if flip_x {
                    uv.x = 1.0 - uv.x;
                }
                if flip_y {
                    uv.y = 1.0 - uv.y;
                }
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: map(x, y),
                    uv,
                    color: Color32::WHITE,
                });
            }
            mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
            painter.add(egui::Shape::mesh(mesh));
        };
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        draw(
            &self.stationary,
            [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)],
            false,
            false,
        );
        draw(
            &self.moving,
            pixel_ops::placed_corners(self.key.1, placement),
            placement.sx.is_sign_negative() != placement.flip_h,
            placement.sy.is_sign_negative() != placement.flip_v,
        );
    }
}
