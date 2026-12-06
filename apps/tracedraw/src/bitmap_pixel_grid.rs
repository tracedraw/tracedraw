use crate::ui::rulers::Pixels;
use egui::{pos2, vec2, Color32, ColorImage, Painter, Rect};

/// Show grid lines once a document pixel exceeds this many device pixels.
pub(crate) const MIN_DEVICE_ZOOM: f64 = 5.0;
const MAX_SEGMENTS: usize = 60_000;
const LINE_STRENGTH: f32 = 0.25;
const BLACK_SCALE: f32 = 0.64;

struct Segment {
    start: [usize; 2],
    end: [usize; 2],
    color: Color32,
}

/// Grid edges in the document-pixel coordinates of the displayed composite.
pub(crate) struct PixelGrid {
    size: [usize; 2],
    segments: Vec<Segment>,
}

impl PixelGrid {
    pub(crate) fn from_image(image: &ColorImage, paper: Color32) -> Self {
        let [width, height] = image.size;
        let mut grid = Self {
            size: image.size,
            segments: Vec::new(),
        };
        if width == 0 || height == 0 || width.checked_mul(height) != Some(image.pixels.len()) {
            return grid;
        }
        let paper_luma = luminance(paper);
        let colors: Vec<_> = image
            .pixels
            .iter()
            .map(|&pixel| line_color(pixel, paper_luma))
            .collect();
        let color = |[x, y]: [usize; 2]| colors.get(y * width + x).copied();
        // A cell owns its left and top edges. Scan along each axis to merge
        // neighboring edges of the same color into a single segment.
        for (lines, samples, vertical) in [(width, height, true), (height, width, false)] {
            for line in 0..lines {
                let point = |along| {
                    if vertical {
                        [line, along]
                    } else {
                        [along, line]
                    }
                };
                let mut run = None;
                for along in 0..=samples {
                    // The final sample closes an open run at the texture edge.
                    let current = (along < samples).then(|| color(point(along))).flatten();
                    if let Some((start, previous)) = run {
                        if current == Some(previous) {
                            continue;
                        }
                        grid.segments.push(Segment {
                            start: point(start),
                            end: point(along),
                            color: previous,
                        });
                        if grid.segments.len() == MAX_SEGMENTS {
                            // Let the canvas paint a uniform grid rather than partial edges.
                            grid.segments.clear();
                            return grid;
                        }
                    }
                    run = current.map(|color| (along, color));
                }
            }
        }
        grid
    }

    pub(crate) fn paint(&self, painter: &Painter, at: Rect) -> bool {
        if self.segments.is_empty() || !at.intersect(painter.clip_rect()).is_positive() {
            return false;
        }
        let [width, height] = self.size;
        let step = vec2(at.width() / width as f32, at.height() / height as f32);
        let scale = painter.ctx().pixels_per_point();
        let thickness = scale.recip();
        let point = |[x, y]: [usize; 2]| {
            pos2(
                snap_edge((x as f32).mul_add(step.x, at.left()), scale),
                snap_edge((y as f32).mul_add(step.y, at.top()), scale),
            )
        };
        let clip = painter.clip_rect();
        let mut pixels = Pixels::default();
        for segment in &self.segments {
            let normal = if segment.start[0] == segment.end[0] {
                vec2(thickness, 0.0)
            } else {
                vec2(0.0, thickness)
            };
            let bounds = Rect::from_min_max(point(segment.start), point(segment.end) + normal);
            if bounds.intersects(clip) {
                pixels.rect(bounds, segment.color);
            }
        }
        pixels.paint(painter);
        true
    }
}

/// Grid over the visible artboard while its document-pixel composite is unavailable.
pub(crate) fn paint_paper(painter: &Painter, origin: egui::Pos2, step: f64, paper: Color32) {
    let clip = painter.clip_rect();
    let scale = painter.ctx().pixels_per_point();
    let thickness = scale.recip();
    let color = line_color(Color32::TRANSPARENT, luminance(paper));
    let mut pixels = Pixels::default();
    for x in crate::canvas::grid_positions(
        clip.left().into(),
        clip.right().into(),
        origin.x.into(),
        step,
    ) {
        let x = snap_edge(x as f32, scale);
        pixels.rect(
            Rect::from_x_y_ranges(x..=x + thickness, clip.y_range()),
            color,
        );
    }
    for y in crate::canvas::grid_positions(
        clip.top().into(),
        clip.bottom().into(),
        origin.y.into(),
        step,
    ) {
        let y = snap_edge(y as f32, scale);
        pixels.rect(
            Rect::from_x_y_ranges(clip.x_range(), y..=y + thickness),
            color,
        );
    }
    pixels.paint(painter);
}

// The first device pixel whose center samples the new cell.
fn snap_edge(edge: f32, scale: f32) -> f32 {
    (edge * scale - 0.5).ceil() / scale
}

fn luminance(pixel: Color32) -> f32 {
    let [r, g, b, _] = pixel.to_array().map(|v| f32::from(v) / 255.0);
    0.299 * r + 0.587 * g + 0.114 * b
}

fn line_color(pixel: Color32, paper_luma: f32) -> Color32 {
    // The composite is premultiplied. Its remaining coverage shows the paper.
    let alpha = f32::from(pixel.a()) / 255.0;
    let shown = luminance(pixel) + paper_luma * (1.0 - alpha);
    let t = ((shown - 0.35) / (0.75 - 0.35)).clamp(0.0, 1.0);
    let black_share = (t * t * (3.0 - 2.0 * t) * 8.0).round() / 8.0;
    let white = LINE_STRENGTH * (1.0 - black_share);
    let black = LINE_STRENGTH * BLACK_SCALE * black_share;
    let strength = white + black;
    let coverage = (strength * 255.0).round() as u8;
    let grey = (white / strength * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(grey, grey, grey, coverage)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitmap_pixel_grid_colors_follow_the_composite_over_paper() {
        let white_grid = Color32::from_black_alpha(41);
        let black_grid = Color32::from_white_alpha(64);
        assert_eq!(line_color(Color32::TRANSPARENT, 1.0), white_grid);
        assert_eq!(line_color(Color32::TRANSPARENT, 0.0), black_grid);
        assert_eq!(line_color(Color32::WHITE, 0.0), white_grid);
        assert_eq!(line_color(Color32::BLACK, 1.0), black_grid);
        assert_eq!(line_color(Color32::from_white_alpha(128), 1.0), white_grid);
        let middle = line_color(Color32::from_black_alpha(128), 1.0);
        let [grey, _, _, alpha] = middle.to_srgba_unmultiplied();
        assert!(grey > 0 && grey < 255 && alpha > 41 && alpha < 64);
    }

    #[test]
    fn bitmap_pixel_grid_merges_edges_of_pixels_and_paper() {
        let image = ColorImage::new(
            [2, 3],
            vec![
                Color32::WHITE,
                Color32::BLACK,
                Color32::WHITE,
                Color32::TRANSPARENT,
                Color32::BLACK,
                Color32::TRANSPARENT,
            ],
        );
        let grid = PixelGrid::from_image(&image, Color32::WHITE);
        let spans: Vec<_> = grid
            .segments
            .iter()
            .map(|segment| (segment.start, segment.end))
            .collect();
        assert_eq!(
            spans,
            [
                ([0, 0], [0, 2]),
                ([0, 2], [0, 3]),
                ([1, 0], [1, 1]),
                ([1, 1], [1, 3]),
                ([0, 0], [1, 0]),
                ([1, 0], [2, 0]),
                ([0, 1], [2, 1]),
                ([0, 2], [1, 2]),
                ([1, 2], [2, 2]),
            ]
        );
    }
}
