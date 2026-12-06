//! Layer styles of the image editing mode (Bitmaps > Edit Inside, #4369):
//! effects worked out from a layer's see-through edge each time the
//! picture is put together, so they stay changeable until the layers are
//! flattened or the editing is finished. A drop shadow and an outer glow
//! behind the layer; a colour overlay, a gradient overlay, an inner
//! glow, an inner shadow, a bevel and an outline on it.
//!
//! The pure parts (distances, blurs, the effects) are here; the Layers
//! panel shows the settings (`ui/pixel_layers.rs`) and
//! `PixelImage::composite_region` runs them.

use image::{Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use tracedraw_core::live::MergeMode;

/// A shadow cast by the layer (behind it) or into it (inside its edge).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shadow {
    pub on: bool,
    pub color: [u8; 3],
    /// 0 to 1.
    pub opacity: f32,
    pub merge: MergeMode,
    /// Where the light comes from, degrees counter-clockwise from the
    /// right: the shadow falls the other way.
    pub angle: f32,
    /// How far the shadow falls, pixels.
    pub distance: f32,
    /// How far its edge is blurred, pixels.
    pub size: f32,
    /// How much of the size is solid before the blur starts, 0 to 1.
    pub spread: f32,
}

impl Shadow {
    fn drop() -> Self {
        Shadow {
            on: false,
            color: [0, 0, 0],
            opacity: 0.6,
            merge: MergeMode::Multiply,
            angle: 120.0,
            distance: 8.0,
            size: 10.0,
            spread: 0.0,
        }
    }
}

impl Default for Shadow {
    fn default() -> Self {
        Shadow::drop()
    }
}

/// Where a glow starts inside the layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum GlowSource {
    /// From the edge in.
    #[default]
    Edge,
    /// From the middle out.
    Center,
}

/// A soft glow round the layer's edge (outside or inside).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Glow {
    pub on: bool,
    pub color: [u8; 3],
    pub opacity: f32,
    pub merge: MergeMode,
    pub size: f32,
    pub spread: f32,
    /// The inner glow only.
    pub source: GlowSource,
}

impl Default for Glow {
    fn default() -> Self {
        Glow {
            on: false,
            color: [255, 240, 170],
            opacity: 0.75,
            merge: MergeMode::Screen,
            size: 12.0,
            spread: 0.0,
            source: GlowSource::Edge,
        }
    }
}

/// How the bevel stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum BevelStyle {
    /// Raised inside the layer's edge.
    #[default]
    Inner,
    /// Raised round the outside of the edge.
    Outer,
    /// Raised from the picture, inside and out.
    Emboss,
    /// Sunk round the edge, as if pressed in.
    Pillow,
}

impl BevelStyle {
    pub const ALL: [BevelStyle; 4] = [
        BevelStyle::Inner,
        BevelStyle::Outer,
        BevelStyle::Emboss,
        BevelStyle::Pillow,
    ];

    pub fn key(self) -> &'static str {
        match self {
            BevelStyle::Inner => "pixel.style.bevel_inner",
            BevelStyle::Outer => "pixel.style.bevel_outer",
            BevelStyle::Emboss => "pixel.style.bevel_emboss",
            BevelStyle::Pillow => "pixel.style.bevel_pillow",
        }
    }
}

/// The layer made to stand out of the picture: lit on one side, shaded
/// on the other.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bevel {
    pub on: bool,
    pub style: BevelStyle,
    /// How steep, 0.1 to 10 (1 as drawn).
    pub depth: f32,
    /// How wide the slope is, pixels.
    pub size: f32,
    /// How rounded the slope is, pixels of blur.
    pub soften: f32,
    /// Where the light comes from (degrees, as the shadows) and how high
    /// it stands (degrees over the picture).
    pub angle: f32,
    pub altitude: f32,
    /// Sunk in rather than raised.
    pub down: bool,
    pub highlight: [u8; 3],
    pub highlight_opacity: f32,
    pub shadow: [u8; 3],
    pub shadow_opacity: f32,
}

impl Default for Bevel {
    fn default() -> Self {
        Bevel {
            on: false,
            style: BevelStyle::Inner,
            depth: 1.0,
            size: 6.0,
            soften: 0.0,
            angle: 120.0,
            altitude: 30.0,
            down: false,
            highlight: [255, 255, 255],
            highlight_opacity: 0.75,
            shadow: [0, 0, 0],
            shadow_opacity: 0.75,
        }
    }
}

/// Where the outline lies on the layer's edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum StrokeAt {
    #[default]
    Outside,
    Inside,
    Center,
}

impl StrokeAt {
    pub const ALL: [StrokeAt; 3] = [StrokeAt::Outside, StrokeAt::Inside, StrokeAt::Center];

    pub fn key(self) -> &'static str {
        match self {
            StrokeAt::Outside => "pixel.style.stroke_outside",
            StrokeAt::Inside => "pixel.style.stroke_inside",
            StrokeAt::Center => "pixel.style.stroke_center",
        }
    }
}

/// An outline round the layer's edge.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Outline {
    pub on: bool,
    pub color: [u8; 3],
    pub opacity: f32,
    pub merge: MergeMode,
    pub size: f32,
    pub at: StrokeAt,
}

impl Default for Outline {
    fn default() -> Self {
        Outline {
            on: false,
            color: [0, 0, 0],
            opacity: 1.0,
            merge: MergeMode::Normal,
            size: 3.0,
            at: StrokeAt::Outside,
        }
    }
}

/// The layer's pixels coloured over, keeping their see-through.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorOverlay {
    pub on: bool,
    pub color: [u8; 3],
    pub opacity: f32,
    pub merge: MergeMode,
}

impl Default for ColorOverlay {
    fn default() -> Self {
        ColorOverlay {
            on: false,
            color: [230, 40, 40],
            opacity: 1.0,
            merge: MergeMode::Normal,
        }
    }
}

/// The layer's pixels coloured over with a gradient.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GradientOverlay {
    pub on: bool,
    pub from: [u8; 4],
    pub to: [u8; 4],
    pub opacity: f32,
    pub merge: MergeMode,
    /// Degrees counter-clockwise from the right, the way `from` to `to`.
    pub angle: f32,
    /// Round from the middle rather than straight across.
    pub radial: bool,
    /// The gradient's length as a share of the layer's box, 0.1 to 1.5.
    pub scale: f32,
    pub reverse: bool,
}

impl Default for GradientOverlay {
    fn default() -> Self {
        GradientOverlay {
            on: false,
            from: [0, 0, 0, 255],
            to: [255, 255, 255, 255],
            opacity: 1.0,
            merge: MergeMode::Normal,
            angle: 90.0,
            radial: false,
            scale: 1.0,
            reverse: false,
        }
    }
}

/// Soft bands made by comparing opposite shifts of the layer's alpha.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Satin {
    pub on: bool,
    pub color: [u8; 3],
    pub opacity: f32,
    pub merge: MergeMode,
    pub angle: f32,
    pub distance: f32,
    pub size: f32,
    pub invert: bool,
}

impl Default for Satin {
    fn default() -> Self {
        Self {
            on: false,
            color: [0, 0, 0],
            opacity: 0.5,
            merge: MergeMode::Multiply,
            angle: 30.0,
            distance: 11.0,
            size: 14.0,
            invert: false,
        }
    }
}

/// A two-color checker pattern anchored to the picture's pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PatternOverlay {
    pub on: bool,
    pub first: [u8; 4],
    pub second: [u8; 4],
    pub tile: u32,
    pub opacity: f32,
    pub merge: MergeMode,
}

impl Default for PatternOverlay {
    fn default() -> Self {
        Self {
            on: false,
            first: [64, 64, 64, 255],
            second: [224, 224, 224, 255],
            tile: 32,
            opacity: 1.0,
            merge: MergeMode::Normal,
        }
    }
}

pub(crate) fn checker_color(x: u32, y: u32, tile: u32, first: [u8; 4], second: [u8; 4]) -> [u8; 4] {
    let tile = tile.max(1);
    if (x / tile).is_multiple_of(2) == (y / tile).is_multiple_of(2) {
        first
    } else {
        second
    }
}

/// A layer's styles. All off by default.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayerStyle {
    /// The effects shown (off hides them all, keeping their settings).
    pub on: bool,
    /// How much of the layer's own pixels show, 0 to 1, its effects
    /// staying as they are (0 leaves only the effects).
    pub fill_opacity: f32,
    pub drop_shadow: Shadow,
    pub outer_glow: Glow,
    pub color_overlay: ColorOverlay,
    pub gradient_overlay: GradientOverlay,
    pub pattern_overlay: PatternOverlay,
    pub inner_glow: Glow,
    pub inner_shadow: Shadow,
    pub satin: Satin,
    pub bevel: Bevel,
    pub stroke: Outline,
}

impl Default for LayerStyle {
    fn default() -> Self {
        let mut inner_shadow = Shadow::drop();
        inner_shadow.distance = 5.0;
        inner_shadow.size = 6.0;
        let inner_glow = Glow {
            merge: MergeMode::Screen,
            size: 8.0,
            ..Glow::default()
        };
        LayerStyle {
            on: true,
            fill_opacity: 1.0,
            drop_shadow: Shadow::drop(),
            outer_glow: Glow::default(),
            color_overlay: ColorOverlay::default(),
            gradient_overlay: GradientOverlay::default(),
            pattern_overlay: PatternOverlay::default(),
            inner_glow,
            inner_shadow,
            satin: Satin::default(),
            bevel: Bevel::default(),
            stroke: Outline::default(),
        }
    }
}

impl LayerStyle {
    /// Something shows: an effect is on, or the fill is not whole.
    pub fn shows(&self) -> bool {
        self.on
            && (self.drop_shadow.on
                || self.outer_glow.on
                || self.color_overlay.on
                || self.gradient_overlay.on
                || self.pattern_overlay.on
                || self.inner_glow.on
                || self.inner_shadow.on
                || self.satin.on
                || self.bevel.on
                || self.stroke.on
                || self.fill_opacity < 1.0)
    }

    /// How many effects are on (the Layers panel's row shows it).
    pub fn count(&self) -> usize {
        [
            self.drop_shadow.on,
            self.outer_glow.on,
            self.color_overlay.on,
            self.gradient_overlay.on,
            self.pattern_overlay.on,
            self.inner_glow.on,
            self.inner_shadow.on,
            self.satin.on,
            self.bevel.on,
            self.stroke.on,
        ]
        .iter()
        .filter(|b| **b)
        .count()
    }

    /// How far round the layer's pixels the effects reach, pixels: the
    /// room a part of the picture needs round it to be styled right.
    pub fn reach(&self) -> u32 {
        let mut r: f32 = 0.0;
        if self.drop_shadow.on {
            r = r.max(self.drop_shadow.distance.abs() + self.drop_shadow.size);
        }
        if self.inner_shadow.on {
            r = r.max(self.inner_shadow.distance.abs() + self.inner_shadow.size);
        }
        if self.outer_glow.on {
            r = r.max(self.outer_glow.size);
        }
        if self.inner_glow.on {
            r = r.max(self.inner_glow.size);
        }
        if self.satin.on {
            r = r.max(satin_distance(self.satin) + satin_size(self.satin));
        }
        if self.bevel.on {
            r = r.max(self.bevel.size + self.bevel.soften);
        }
        if self.stroke.on {
            r = r.max(self.stroke.size);
        }
        (r.max(0.0).ceil() as u32).saturating_add(3).min(2000)
    }

    /// Whether a rear effect needs to see the lower layers to show its blend mode.
    pub(crate) fn has_bitmap_rear_blends(&self) -> bool {
        let mixes = |color: [u8; 3], merge| {
            merge != MergeMode::Normal
                && (merge != MergeMode::Multiply || color != [0; 3])
                && (merge != MergeMode::Screen || color != [255; 3])
        };
        let shadow = self.drop_shadow;
        let glow = self.outer_glow;
        let stroke = self.stroke;
        let bevel = self.bevel;
        self.on
            && ((shadow.on && shadow.opacity > 0.0 && mixes(shadow.color, shadow.merge))
                || (glow.on && glow.opacity > 0.0 && mixes(glow.color, glow.merge))
                || (stroke.on
                    && stroke.opacity > 0.0
                    && stroke.size > 0.0
                    && stroke.at != StrokeAt::Inside
                    && mixes(stroke.color, stroke.merge))
                || (bevel.on
                    && bevel.style != BevelStyle::Inner
                    && ((bevel.shadow_opacity > 0.0 && bevel.shadow != [0; 3])
                        || (bevel.highlight_opacity > 0.0 && bevel.highlight != [255; 3]))))
    }

    /// Transparent padding used by inner effects at the picture boundary.
    pub(crate) fn bitmap_edge_padding(&self) -> u32 {
        let inner = self.inner_shadow.on
            || self.inner_glow.on
            || self.bevel.on
            || (self.stroke.on && self.stroke.at != StrokeAt::Outside);
        if self.on && inner {
            self.reach()
        } else {
            0
        }
    }
}

// ---------------------------------------------------------------------
// Distances and blurs on planes of f32 (0 to 1)
// ---------------------------------------------------------------------

/// One row of the squared distance transform (Felzenszwalb and
/// Huttenlocher): `f` in, the squared distances out.
fn dt_1d(f: &[f64], out: &mut [f64], v: &mut [usize], z: &mut [f64]) {
    let n = f.len();
    if n == 0 {
        return;
    }
    let mut k = 0usize;
    v[0] = 0;
    z[0] = f64::NEG_INFINITY;
    z[1] = f64::INFINITY;
    let sect = |q: usize, p: usize| {
        let (qf, pf) = (q as f64, p as f64);
        ((f[q] + qf * qf) - (f[p] + pf * pf)) / (2.0 * (qf - pf))
    };
    for q in 1..n {
        let mut s = sect(q, v[k]);
        while s <= z[k] && k > 0 {
            k -= 1;
            s = sect(q, v[k]);
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = f64::INFINITY;
    }
    k = 0;
    for (q, o) in out.iter_mut().enumerate().take(n) {
        while z[k + 1] < q as f64 {
            k += 1;
        }
        let d = q as f64 - v[k] as f64;
        *o = d * d + f[v[k]];
    }
}

/// The distance (pixels) from each pixel to the nearest one where `inside`
/// holds; 0 on those. Far when none holds.
pub fn distance_to(w: usize, h: usize, inside: impl Fn(usize) -> bool) -> Vec<f32> {
    const FAR: f64 = 1e10;
    let n = w * h;
    let mut g: Vec<f64> = (0..n).map(|i| if inside(i) { 0.0 } else { FAR }).collect();
    let longest = w.max(h).max(1);
    let mut f = vec![0.0f64; longest];
    let mut out = vec![0.0f64; longest];
    let mut v = vec![0usize; longest];
    let mut z = vec![0.0f64; longest + 1];
    // Down the columns, then along the rows.
    for x in 0..w {
        for y in 0..h {
            f[y] = g[y * w + x];
        }
        dt_1d(&f[..h], &mut out[..h], &mut v, &mut z);
        for y in 0..h {
            g[y * w + x] = out[y];
        }
    }
    let mut res = vec![0.0f32; n];
    for y in 0..h {
        f[..w].copy_from_slice(&g[y * w..y * w + w]);
        dt_1d(&f[..w], &mut out[..w], &mut v, &mut z);
        for x in 0..w {
            res[y * w + x] = out[x].sqrt() as f32;
        }
    }
    res
}

fn box_line(src: &[f32], out: &mut [f32], r: usize) {
    let n = src.len();
    if n == 0 {
        return;
    }
    let at = |i: isize| src[i.clamp(0, n as isize - 1) as usize];
    let r = r as isize;
    let mut acc: f32 = (-r..=r).map(at).sum();
    let k = (2 * r + 1) as f32;
    for (i, o) in out.iter_mut().enumerate().take(n) {
        *o = acc / k;
        acc += at(i as isize + r + 1) - at(i as isize - r);
    }
}

/// Blur the supplied plane in place, extending its edges in each box pass.
fn blur<const BITMAP: bool>(mut plane: Vec<f32>, w: usize, h: usize, size: f32) -> Vec<f32> {
    let radii = if BITMAP {
        // Distribute the integral radius so every pixel of reach is accounted for.
        let radius = size.clamp(0.0, 2000.0).round() as usize;
        [radius / 3, (radius + 1) / 3, radius.div_ceil(3)]
    } else {
        [(size / 3.0).round() as usize; 3]
    };
    if radii[2] == 0 || w == 0 || h == 0 {
        return plane;
    }
    let mut line = vec![0.0f32; w.max(h)];
    let mut out = vec![0.0f32; w.max(h)];
    for r in radii.into_iter().filter(|&radius| radius > 0) {
        for row in plane.chunks_exact_mut(w) {
            box_line(row, &mut out[..w], r);
            row.copy_from_slice(&out[..w]);
        }
        for x in 0..w {
            for y in 0..h {
                line[y] = plane[y * w + x];
            }
            box_line(&line[..h], &mut out[..h], r);
            for y in 0..h {
                plane[y * w + x] = out[y];
            }
        }
    }
    plane
}

/// Two separable box passes with fractional weights at the ends of each box.
fn bitmap_smooth(mut plane: Vec<f32>, width: usize, height: usize, size: f32) -> Vec<f32> {
    let size = size.clamp(0.0, 2000.0);
    // A one-pixel glow still reaches its nearest neighbors.
    let radius = if size < 2.0 {
        size * 0.25
    } else {
        (size - 1.0) * 0.5
    };
    if radius == 0.0 || width == 0 || height == 0 {
        return plane;
    }
    let whole = radius.floor() as isize;
    let tail = radius.fract();
    let scale = (2.0 * radius + 1.0).recip();
    let mut sums = vec![0.0; width];
    let mut rows = vec![0.0; plane.len()];
    let clamp_y = |y: isize| y.clamp(0, height as isize - 1) as usize * width;
    for _ in 0..2 {
        for (src, dst) in plane.chunks_exact(width).zip(rows.chunks_exact_mut(width)) {
            let at = |x: isize| src[x.clamp(0, width as isize - 1) as usize];
            let mut sum: f32 = (-whole..=whole).map(at).sum();
            for (x, value) in dst.iter_mut().enumerate() {
                let x = x as isize;
                let next = at(x + whole + 1);
                *value = (sum + tail * (at(x - whole - 1) + next)) * scale;
                sum += next - at(x - whole);
            }
        }
        sums.fill(0.0);
        for y in -whole..=whole {
            let start = clamp_y(y);
            for (sum, value) in sums.iter_mut().zip(&rows[start..start + width]) {
                *sum += value;
            }
        }
        for (y, dst) in plane.chunks_exact_mut(width).enumerate() {
            let y = y as isize;
            let before = clamp_y(y - whole - 1);
            let remove = clamp_y(y - whole);
            let add = clamp_y(y + whole + 1);
            for (x, (value, sum)) in dst.iter_mut().zip(&mut sums).enumerate() {
                let next = rows[add + x];
                *value = (*sum + tail * (rows[before + x] + next)) * scale;
                *sum += next - rows[remove + x];
            }
        }
    }
    plane
}

/// The plane grown by `by` pixels (round), soft at its new edge.
fn spread<const BITMAP: bool>(mut alpha: Vec<f32>, w: usize, h: usize, by: f32) -> Vec<f32> {
    if by > 0.0 {
        let distance = distance_to(w, h, |i| {
            if BITMAP {
                alpha[i] > 0.0
            } else {
                alpha[i] >= 0.5
            }
        });
        for (value, distance) in alpha.iter_mut().zip(distance) {
            *value = value.max((by + 1.0 - distance).clamp(0.0, 1.0));
        }
    }
    alpha
}

fn bitmap_glow(alpha: Vec<f32>, w: usize, h: usize, glow: Glow) -> Vec<f32> {
    let solid = (glow.size * glow.spread.clamp(0.0, 1.0)).round();
    let extended = spread::<true>(alpha, w, h, solid);
    bitmap_smooth(extended, w, h, glow.size - solid)
}

/// The plane moved by (dx, dy) pixels (whole pixels), clear where it
/// comes in.
fn shifted(p: &[f32], w: usize, h: usize, dx: i64, dy: i64, fill: f32) -> Vec<f32> {
    let mut out = vec![fill; p.len()];
    if dx.unsigned_abs() >= w as u64 || dy.unsigned_abs() >= h as u64 {
        return out;
    }
    let shift_x = dx.unsigned_abs() as usize;
    let shift_y = dy.unsigned_abs() as usize;
    let (from_x, to_x) = if dx < 0 { (shift_x, 0) } else { (0, shift_x) };
    let (from_y, to_y) = if dy < 0 { (shift_y, 0) } else { (0, shift_y) };
    let count = w - shift_x;
    for y in 0..h - shift_y {
        let from = (from_y + y) * w + from_x;
        let to = (to_y + y) * w + to_x;
        out[to..to + count].copy_from_slice(&p[from..from + count]);
    }
    out
}

/// The way a shadow falls for light from `angle` degrees, `d` pixels.
fn fall(angle: f32, d: f32) -> (i64, i64) {
    let (s, c) = angle.to_radians().sin_cos();
    ((-c * d).round() as i64, (s * d).round() as i64)
}

/// A shadow's or glow's soft shape from `alpha`: spread solid, then the
/// rest of the size blurred.
fn soft<const BITMAP: bool>(
    alpha: Vec<f32>,
    w: usize,
    h: usize,
    size: f32,
    spread_share: f32,
) -> Vec<f32> {
    let s = spread_share.clamp(0.0, 1.0);
    blur::<BITMAP>(
        spread::<BITMAP>(alpha, w, h, size * s),
        w,
        h,
        size * (1.0 - s),
    )
}

// ---------------------------------------------------------------------
// Putting the effects together
// ---------------------------------------------------------------------

/// A colour with a coverage plane as a picture.
fn colored(w: usize, h: usize, rgb: [u8; 3], cover: &[f32], opacity: f32) -> RgbaImage {
    let mut img = RgbaImage::new(w as u32, h as u32);
    for (q, c) in img.pixels_mut().zip(cover) {
        let a = (c * opacity).clamp(0.0, 1.0);
        *q = Rgba([rgb[0], rgb[1], rgb[2], (a * 255.0).round() as u8]);
    }
    img
}

fn to_pixmap(img: &RgbaImage) -> Option<tiny_skia::Pixmap> {
    crate::pixel_edit::rgba_to_pixmap(img, 1.0)
}

fn from_pixmap(pm: &tiny_skia::Pixmap) -> RgbaImage {
    crate::pixel_edit::pixmap_to_rgba(pm, pm.width(), pm.height())
        .unwrap_or_else(|| RgbaImage::new(pm.width(), pm.height()))
}

fn put(target: &mut tiny_skia::Pixmap, img: &RgbaImage, merge: MergeMode) {
    if let Some(layer) = to_pixmap(img) {
        tracedraw_render::composite_layer(target, &layer, (0, 0), merge);
    }
}

/// The layer's pixels with `style` run on them: a picture of the same
/// size. The parts of the effects that would fall outside it are lost,
/// so pass a part with [`LayerStyle::reach`] pixels of room round what
/// is to be seen.
pub fn render(src: &RgbaImage, style: &LayerStyle) -> RgbaImage {
    render_at(src, style, (0, 0))
}

/// Render a region at its offset within the picture so patterns stay aligned.
pub(crate) fn render_at(src: &RgbaImage, style: &LayerStyle, origin: (u32, u32)) -> RgbaImage {
    render_legacy(src, style, origin, (0, 0))
}

pub(crate) type BitmapStylePasses = (Vec<(MergeMode, tiny_skia::Pixmap)>, tiny_skia::Pixmap);

/// Render a whole bitmap and retain its rear effects when they blend with lower layers.
pub(crate) fn render_bitmap_with_passes(
    src: &RgbaImage,
    style: &LayerStyle,
) -> (RgbaImage, Option<BitmapStylePasses>) {
    let (width, height) = src.dimensions();
    if !style.shows() {
        return (src.clone(), None);
    }
    if !style.has_bitmap_rear_blends() {
        let (styled, (left, top)) = render_bitmap_at(src, style, (0, 0), (width, height));
        let image = if styled.dimensions() == (width, height) {
            styled
        } else {
            image::imageops::crop_imm(&styled, left, top, width, height).to_image()
        };
        return (image, None);
    }
    let (pixels, (left, top)) = bitmap_source_with_padding(src, style, (0, 0), (width, height));
    let (Some(rect), Some(mut out)) = (
        tiny_skia::IntRect::from_xywh(left as i32, top as i32, width, height),
        tiny_skia::Pixmap::new(width, height),
    ) else {
        return (src.clone(), None);
    };
    let mut behind = Vec::new();
    let Some(content) = render_bitmap_parts(
        &pixels,
        style,
        (0, 0),
        (left, top),
        &mut BitmapRear::Capture(&mut behind),
    ) else {
        return (src.clone(), None);
    };
    let crop = |pixmap: tiny_skia::Pixmap| {
        if pixmap.width() == width && pixmap.height() == height {
            Some(pixmap)
        } else {
            pixmap.clone_rect(rect)
        }
    };
    let Some(content) = crop(content) else {
        return (src.clone(), None);
    };
    let behind: Vec<_> = behind
        .into_iter()
        .filter_map(|(merge, pixels)| crop(pixels).map(|pixels| (merge, pixels)))
        .collect();
    for (merge, pixels) in &behind {
        tracedraw_render::composite_layer(&mut out, pixels, (0, 0), *merge);
    }
    tracedraw_render::composite_layer(&mut out, &content, (0, 0), MergeMode::Normal);
    let passes = (!behind.is_empty()).then_some((behind, content));
    (from_pixmap(&out), passes)
}

pub(crate) fn render_bitmap_at(
    src: &RgbaImage,
    style: &LayerStyle,
    origin: (u32, u32),
    image_size: (u32, u32),
) -> (RgbaImage, (u32, u32)) {
    let (src, offset) = bitmap_source_with_padding(src, style, origin, image_size);
    if !style.shows() {
        return (src.into_owned(), offset);
    }
    let Some(mut out) = tiny_skia::Pixmap::new(src.width(), src.height()) else {
        return (src.into_owned(), offset);
    };
    let Some(front) = render_bitmap_parts(
        &src,
        style,
        origin,
        offset,
        &mut BitmapRear::Flatten(&mut out),
    ) else {
        return (src.into_owned(), offset);
    };
    tracedraw_render::composite_layer(&mut out, &front, (0, 0), MergeMode::Normal);
    (from_pixmap(&out), offset)
}

/// Give inner effects a transparent border at the actual image edges, even when
/// the bitmap is fully opaque. Rectangles cut from the interior need no border.
fn bitmap_source_with_padding<'a>(
    src: &'a RgbaImage,
    style: &LayerStyle,
    origin: (u32, u32),
    image_size: (u32, u32),
) -> (Cow<'a, RgbaImage>, (u32, u32)) {
    let pad = style.bitmap_edge_padding();
    if pad == 0 {
        return (Cow::Borrowed(src), (0, 0));
    }
    let (width, height) = src.dimensions();
    let edge = |at_edge| if at_edge { pad } else { 0 };
    let left = edge(origin.0 == 0);
    let top = edge(origin.1 == 0);
    let right = edge(origin.0 + width == image_size.0);
    let bottom = edge(origin.1 + height == image_size.1);
    if left + top + right + bottom == 0 {
        return (Cow::Borrowed(src), (0, 0));
    }
    let mut padded = RgbaImage::new(width + left + right, height + top + bottom);
    image::imageops::replace(&mut padded, src, i64::from(left), i64::from(top));
    (Cow::Owned(padded), (left, top))
}

enum BitmapRear<'a> {
    Flatten(&'a mut tiny_skia::Pixmap),
    Capture(&'a mut Vec<(MergeMode, tiny_skia::Pixmap)>),
}

impl BitmapRear<'_> {
    fn paint(&mut self, layer: Option<tiny_skia::Pixmap>, merge: MergeMode) {
        let Some(layer) = layer else { return };
        match self {
            Self::Flatten(target) => {
                tracedraw_render::composite_layer(target, &layer, (0, 0), merge)
            }
            Self::Capture(passes) => passes.push((merge, layer)),
        }
    }
}

fn render_legacy(
    src: &RgbaImage,
    style: &LayerStyle,
    origin: (u32, u32),
    padding: (u32, u32),
) -> RgbaImage {
    if !style.shows() {
        return src.clone();
    }
    let (wu, hu) = src.dimensions();
    let (w, h) = (wu as usize, hu as usize);
    if w == 0 || h == 0 {
        return src.clone();
    }
    let Some(mut out) = tiny_skia::Pixmap::new(wu, hu) else {
        return src.clone();
    };
    let alpha: Vec<f32> = src.pixels().map(|q| q[3] as f32 / 255.0).collect();
    // Behind the layer.
    let ds = style.drop_shadow;
    if ds.on && ds.opacity > 0.0 {
        let (dx, dy) = fall(ds.angle, ds.distance);
        let s = soft::<false>(shifted(&alpha, w, h, dx, dy, 0.0), w, h, ds.size, ds.spread);
        put(&mut out, &colored(w, h, ds.color, &s, ds.opacity), ds.merge);
    }
    let og = style.outer_glow;
    if og.on && og.opacity > 0.0 {
        let s = soft::<false>(alpha.clone(), w, h, og.size, og.spread);
        put(&mut out, &colored(w, h, og.color, &s, og.opacity), og.merge);
    }
    // The layer's own pixels, coloured over by the overlays.
    let mut content = src.clone();
    let co = style.color_overlay;
    let go = style.gradient_overlay;
    let po = style.pattern_overlay;
    let satin = style.satin;
    if co.on || go.on || po.on || satin.on {
        if let Some(mut pm) = to_pixmap(src) {
            if satin.on && satin.opacity > 0.0 {
                let cover = satin_cover::<false>(&alpha, w, h, satin);
                put(
                    &mut pm,
                    &colored(w, h, satin.color, &cover, satin.opacity),
                    satin.merge,
                );
            }
            if go.on {
                let g = gradient_picture::<false>(src, &go);
                put(&mut pm, &g, go.merge);
            }
            if co.on {
                let mut c =
                    RgbaImage::from_pixel(wu, hu, Rgba([co.color[0], co.color[1], co.color[2], 0]));
                for (q, a) in c.pixels_mut().zip(&alpha) {
                    q[3] = (a * co.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
                }
                put(&mut pm, &c, co.merge);
            }
            if po.on && po.opacity > 0.0 {
                let pattern = pattern_picture::<false>(src, po, origin, padding);
                put(&mut pm, &pattern, po.merge);
            }
            content = from_pixmap(&pm);
            // The overlays keep the layer's see-through as it was.
            for (q, s) in content.pixels_mut().zip(src.pixels()) {
                q[3] = s[3];
            }
        }
    }
    let fill = style.fill_opacity.clamp(0.0, 1.0);
    if fill < 1.0 {
        for q in content.pixels_mut() {
            q[3] = (q[3] as f32 * fill).round() as u8;
        }
    }
    put(&mut out, &content, MergeMode::Normal);
    // On the layer, inside its edge.
    let ig = style.inner_glow;
    if ig.on && ig.opacity > 0.0 {
        let outside: Vec<f32> = alpha.iter().map(|a| 1.0 - a).collect();
        let edge = soft::<false>(outside, w, h, ig.size, ig.spread);
        let cover: Vec<f32> = match ig.source {
            GlowSource::Edge => edge.iter().zip(&alpha).map(|(e, a)| e * a).collect(),
            GlowSource::Center => edge
                .iter()
                .zip(&alpha)
                .map(|(e, a)| (1.0 - e) * a)
                .collect(),
        };
        put(
            &mut out,
            &colored(w, h, ig.color, &cover, ig.opacity),
            ig.merge,
        );
    }
    let is = style.inner_shadow;
    if is.on && is.opacity > 0.0 {
        let (dx, dy) = fall(is.angle, is.distance);
        let outside: Vec<f32> = alpha.iter().map(|a| 1.0 - a).collect();
        let s = soft::<false>(
            shifted(&outside, w, h, dx, dy, 1.0),
            w,
            h,
            is.size,
            is.spread,
        );
        let cover: Vec<f32> = s.iter().zip(&alpha).map(|(s, a)| s * a).collect();
        put(
            &mut out,
            &colored(w, h, is.color, &cover, is.opacity),
            is.merge,
        );
    }
    if style.bevel.on {
        let (light, dark) = bevel_shading::<false>(&alpha, w, h, &style.bevel);
        let b = style.bevel;
        put(
            &mut out,
            &colored(w, h, b.shadow, &dark, b.shadow_opacity),
            MergeMode::Multiply,
        );
        put(
            &mut out,
            &colored(w, h, b.highlight, &light, b.highlight_opacity),
            MergeMode::Screen,
        );
    }
    let st = style.stroke;
    if st.on && st.size > 0.0 && st.opacity > 0.0 {
        let cover = stroke_cover(&alpha, w, h, st.size, st.at);
        put(
            &mut out,
            &colored(w, h, st.color, &cover, st.opacity),
            st.merge,
        );
    }
    from_pixmap(&out)
}

/// When Fill fades, knock the exterior effect out of the content's shape.
fn exterior_cover(coverage: Vec<f32>, alpha: &[f32], fill: f32) -> impl Iterator<Item = f32> + '_ {
    let faded = 1.0 - fill.clamp(0.0, 1.0);
    coverage
        .into_iter()
        .zip(alpha)
        .map(move |(cover, a)| cover * (1.0 - a * faded))
}

/// Paint one color through a coverage plane into a premultiplied bitmap.
fn bitmap_color(
    (width, height): (u32, u32),
    rgb: [u8; 3],
    cover: impl IntoIterator<Item = f32>,
    opacity: f32,
) -> Option<tiny_skia::Pixmap> {
    if opacity <= 0.0 {
        return None;
    }
    let mut layer = tiny_skia::Pixmap::new(width, height)?;
    let colors: [_; 256] = std::array::from_fn(|alpha| {
        tiny_skia::ColorU8::from_rgba(rgb[0], rgb[1], rgb[2], alpha as u8).premultiply()
    });
    for (pixel, coverage) in layer.pixels_mut().iter_mut().zip(cover) {
        let alpha = ((coverage * opacity).clamp(0.0, 1.0) * 255.0).round() as u8;
        *pixel = colors[usize::from(alpha)];
    }
    Some(layer)
}

fn put_bitmap_color(
    target: &mut tiny_skia::Pixmap,
    rgb: [u8; 3],
    cover: impl IntoIterator<Item = f32>,
    opacity: f32,
    merge: MergeMode,
) {
    let dimensions = (target.width(), target.height());
    BitmapRear::Flatten(target).paint(bitmap_color(dimensions, rgb, cover, opacity), merge);
}

fn put_bitmap_side(
    target: &mut tiny_skia::Pixmap,
    rgb: [u8; 3],
    cover: &[f32],
    silhouette: &[f32],
    inside: bool,
    opacity: f32,
    merge: MergeMode,
) {
    put_bitmap_color(
        target,
        rgb,
        bitmap_side(cover, silhouette, inside),
        opacity,
        merge,
    );
}

fn bitmap_side<'a>(
    cover: &'a [f32],
    silhouette: &'a [f32],
    inside: bool,
) -> impl Iterator<Item = f32> + 'a {
    cover.iter().zip(silhouette).map(
        move |(&value, &a)| {
            if (a > 0.0) == inside {
                value
            } else {
                0.0
            }
        },
    )
}

fn render_bitmap_parts(
    src: &RgbaImage,
    style: &LayerStyle,
    origin: (u32, u32),
    padding: (u32, u32),
    rear: &mut BitmapRear<'_>,
) -> Option<tiny_skia::Pixmap> {
    let dimensions = src.dimensions();
    let (w, h) = (dimensions.0 as usize, dimensions.1 as usize);
    if w == 0 || h == 0 {
        return None;
    }
    let mut silhouette: Vec<f32> = src.pixels().map(|q| q[3] as f32 / 255.0).collect();
    let shadow = style.drop_shadow;
    if shadow.on && shadow.opacity > 0.0 {
        let (dx, dy) = fall(shadow.angle, shadow.distance);
        let shade = soft::<true>(
            shifted(&silhouette, w, h, dx, dy, 0.0),
            w,
            h,
            shadow.size,
            shadow.spread,
        );
        let cover = exterior_cover(shade, &silhouette, style.fill_opacity);
        rear.paint(
            bitmap_color(dimensions, shadow.color, cover, shadow.opacity),
            shadow.merge,
        );
    }
    let glow = style.outer_glow;
    if glow.on && glow.opacity > 0.0 {
        let shade = bitmap_glow(silhouette.clone(), w, h, glow);
        let cover = shade.into_iter().zip(&silhouette).map(|(cover, alpha)| {
            if *alpha == 0.0 {
                (cover * 2.0).clamp(0.0, 1.0)
            } else {
                0.0
            }
        });
        rear.paint(
            bitmap_color(dimensions, glow.color, cover, glow.opacity),
            glow.merge,
        );
    }

    // Measure the shape independently of its opacity and apply the actual
    // alpha to the finished interior once. This preserves soft pixels while
    // letting fill opacity hide the fill without hiding its effects.
    let stroke = style.stroke;
    let bevel = style.bevel;
    let fill = style.fill_opacity.clamp(0.0, 1.0);
    let has_stroke = stroke.on && stroke.size > 0.0 && stroke.opacity > 0.0;
    let has_bevel = bevel.on && (bevel.shadow_opacity > 0.0 || bevel.highlight_opacity > 0.0);
    let has_interior = (style.satin.on && style.satin.opacity > 0.0)
        || (style.gradient_overlay.on && style.gradient_overlay.opacity > 0.0)
        || (style.color_overlay.on && style.color_overlay.opacity > 0.0)
        || (style.pattern_overlay.on && style.pattern_overlay.opacity > 0.0)
        || (style.inner_glow.on && style.inner_glow.opacity > 0.0)
        || (style.inner_shadow.on && style.inner_shadow.opacity > 0.0)
        || (has_bevel && bevel.style != BevelStyle::Outer)
        || (has_stroke && stroke.at != StrokeAt::Outside);
    if has_stroke || has_bevel || has_interior {
        for coverage in &mut silhouette {
            *coverage = f32::from(u8::from(*coverage > 0.0));
        }
    }
    let bevel_cover = has_bevel.then(|| bitmap_bevel_shading(&silhouette, w, h, &bevel));
    let stroke_cover = has_stroke.then(|| stroke_cover(&silhouette, w, h, stroke.size, stroke.at));
    if let Some(cover) = stroke_cover
        .as_ref()
        .filter(|_| stroke.at != StrokeAt::Inside)
    {
        let outside = bitmap_side(cover, &silhouette, false);
        rear.paint(
            bitmap_color(dimensions, stroke.color, outside, stroke.opacity),
            stroke.merge,
        );
    }
    if let Some((light, dark)) = bevel_cover
        .as_ref()
        .filter(|_| bevel.style != BevelStyle::Inner)
    {
        let dark = bitmap_side(dark, &silhouette, false);
        let light = bitmap_side(light, &silhouette, false);
        rear.paint(
            bitmap_color(dimensions, bevel.shadow, dark, bevel.shadow_opacity),
            MergeMode::Multiply,
        );
        rear.paint(
            bitmap_color(dimensions, bevel.highlight, light, bevel.highlight_opacity),
            MergeMode::Screen,
        );
    }
    if has_interior {
        let mut content = tiny_skia::Pixmap::new(src.width(), src.height())?;
        let fill_alpha = (fill * 255.0).round() as u8;
        for (pixel, source) in content.pixels_mut().iter_mut().zip(src.pixels()) {
            *pixel = tiny_skia::ColorU8::from_rgba(source[0], source[1], source[2], fill_alpha)
                .premultiply();
        }
        put_bitmap_interior(&mut content, src, style, &silhouette, origin, padding);
        if let Some(cover) = stroke_cover
            .as_ref()
            .filter(|_| stroke.at != StrokeAt::Outside)
        {
            put_bitmap_side(
                &mut content,
                stroke.color,
                cover,
                &silhouette,
                true,
                stroke.opacity,
                stroke.merge,
            );
        }
        if let Some((light, dark)) = bevel_cover
            .as_ref()
            .filter(|_| bevel.style != BevelStyle::Outer)
        {
            put_bitmap_bevel(&mut content, [light, dark], &silhouette, true, bevel);
        }
        for (pixel, source) in content.data_mut().chunks_exact_mut(4).zip(src.pixels()) {
            let alpha = u16::from(source[3]);
            if alpha != 255 {
                for channel in pixel {
                    *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
                }
            }
        }
        Some(content)
    } else {
        crate::pixel_edit::rgba_to_pixmap(src, fill)
    }
}

fn put_bitmap_bevel(
    target: &mut tiny_skia::Pixmap,
    [light, dark]: [&[f32]; 2],
    silhouette: &[f32],
    inside: bool,
    bevel: Bevel,
) {
    put_bitmap_side(
        target,
        bevel.shadow,
        dark,
        silhouette,
        inside,
        bevel.shadow_opacity,
        MergeMode::Multiply,
    );
    put_bitmap_side(
        target,
        bevel.highlight,
        light,
        silhouette,
        inside,
        bevel.highlight_opacity,
        MergeMode::Screen,
    );
}

fn put_bitmap_interior(
    content: &mut tiny_skia::Pixmap,
    src: &RgbaImage,
    style: &LayerStyle,
    silhouette: &[f32],
    origin: (u32, u32),
    padding: (u32, u32),
) {
    let (w, h) = (src.width() as usize, src.height() as usize);
    let pattern = style.pattern_overlay;
    if pattern.on && pattern.opacity > 0.0 {
        put(
            content,
            &pattern_picture::<true>(src, pattern, origin, padding),
            pattern.merge,
        );
    }
    let gradient = style.gradient_overlay;
    if gradient.on && gradient.opacity > 0.0 {
        put(
            content,
            &gradient_picture::<true>(src, &gradient),
            gradient.merge,
        );
    }
    let color = style.color_overlay;
    if color.on && color.opacity > 0.0 {
        put_bitmap_color(
            content,
            color.color,
            silhouette.iter().copied(),
            color.opacity.clamp(0.0, 1.0),
            color.merge,
        );
    }
    let satin = style.satin;
    if satin.on && satin.opacity > 0.0 {
        let cover = satin_cover::<true>(silhouette, w, h, satin);
        put_bitmap_color(content, satin.color, cover, satin.opacity, satin.merge);
    }
    let glow = style.inner_glow;
    if glow.on && glow.opacity > 0.0 {
        let outside = silhouette.iter().map(|a| 1.0 - a).collect();
        let edge = bitmap_glow(outside, w, h, glow);
        let cover = edge.into_iter().map(|value| {
            let intensity = match glow.source {
                GlowSource::Edge => value,
                GlowSource::Center => 1.0 - value,
            };
            (intensity * 2.0).clamp(0.0, 1.0)
        });
        put_bitmap_color(content, glow.color, cover, glow.opacity, glow.merge);
    }
    let shadow = style.inner_shadow;
    if shadow.on && shadow.opacity > 0.0 {
        let (dx, dy) = fall(shadow.angle, shadow.distance);
        let outside: Vec<f32> = silhouette.iter().map(|a| 1.0 - a).collect();
        let cover = soft::<true>(
            shifted(&outside, w, h, dx, dy, 1.0),
            w,
            h,
            shadow.size,
            shadow.spread,
        );
        put_bitmap_color(content, shadow.color, cover, shadow.opacity, shadow.merge);
    }
}

fn satin_distance(style: Satin) -> f32 {
    style.distance.abs().min(250.0)
}

fn satin_size(style: Satin) -> f32 {
    style.size.clamp(0.0, 250.0)
}

fn satin_cover<const BITMAP: bool>(
    alpha: &[f32],
    width: usize,
    height: usize,
    style: Satin,
) -> Vec<f32> {
    let (dx, dy) = fall(style.angle, satin_distance(style));
    let mut difference = shifted(alpha, width, height, dx, dy, 0.0);
    let opposite = shifted(alpha, width, height, -dx, -dy, 0.0);
    for (value, opposite) in difference.iter_mut().zip(opposite) {
        *value = (*value - opposite).abs();
    }
    let mut cover = blur::<BITMAP>(difference, width, height, satin_size(style));
    for (value, alpha) in cover.iter_mut().zip(alpha) {
        let shade = if style.invert { 1.0 - *value } else { *value };
        *value = shade * alpha;
    }
    cover
}

/// How much an outline `size` pixels wide at `at` covers each pixel of a
/// layer of see-through `alpha` (0 to 1).
pub fn stroke_cover(alpha: &[f32], w: usize, h: usize, size: f32, at: StrokeAt) -> Vec<f32> {
    let band = |d: f32, wide: f32| (wide + 1.0 - d).clamp(0.0, 1.0);
    let mut coverage = match at {
        StrokeAt::Inside => distance_to(w, h, |i| alpha[i] < 0.5),
        StrokeAt::Outside | StrokeAt::Center => distance_to(w, h, |i| alpha[i] >= 0.5),
    };
    match at {
        StrokeAt::Outside => {
            // Outside the edge only: as much as the layer leaves see-through.
            for (value, &a) in coverage.iter_mut().zip(alpha) {
                *value = if a >= 0.5 {
                    1.0 - a
                } else {
                    band(*value, size)
                };
            }
        }
        StrokeAt::Inside => {
            for (value, &a) in coverage.iter_mut().zip(alpha) {
                *value = if a >= 0.5 {
                    band(*value, size) * a
                } else {
                    0.0
                };
            }
        }
        StrokeAt::Center => {
            let d_in = distance_to(w, h, |i| alpha[i] < 0.5);
            for ((value, &a), inside) in coverage.iter_mut().zip(alpha).zip(d_in) {
                *value = band(if a >= 0.5 { inside } else { *value }, size / 2.0);
            }
        }
    }
    coverage
}

/// The light and the shade of a bevel on a layer of see-through `alpha`.
fn bevel_shading<const BITMAP: bool>(
    alpha: &[f32],
    w: usize,
    h: usize,
    b: &Bevel,
) -> (Vec<f32>, Vec<f32>) {
    let size = b.size.max(1.0);
    // The height: how far inside the edge each pixel is, up to the size
    // (outside the edge for an outer bevel), rounded by the softening.
    let d_in = distance_to(w, h, |i| alpha[i] < 0.5);
    let d_out = distance_to(w, h, |i| alpha[i] >= 0.5);
    let height: Vec<f32> = (0..w * h)
        .map(|i| {
            let inside = (d_in[i] / size).min(1.0);
            let outside = (d_out[i] / size).min(1.0);
            match b.style {
                BevelStyle::Inner => inside,
                BevelStyle::Outer => {
                    if alpha[i] >= 0.5 {
                        1.0
                    } else {
                        1.0 - outside
                    }
                }
                BevelStyle::Emboss => 0.5 + 0.5 * inside - 0.5 * outside,
                BevelStyle::Pillow => {
                    if alpha[i] >= 0.5 {
                        inside
                    } else {
                        outside
                    }
                }
            }
        })
        .collect();
    let soften = if BITMAP { b.soften } else { b.soften.max(1.0) };
    let height = blur::<BITMAP>(height, w, h, soften);
    // Where the bevel shows.
    let shows = |i: usize| -> f32 {
        match b.style {
            BevelStyle::Inner => alpha[i],
            BevelStyle::Outer => {
                if d_out[i] <= size {
                    1.0 - alpha[i]
                } else {
                    0.0
                }
            }
            BevelStyle::Emboss | BevelStyle::Pillow => {
                if d_out[i] <= size {
                    1.0
                } else {
                    0.0
                }
            }
        }
    };
    let (ls, lc) = b.angle.to_radians().sin_cos();
    let alt = b.altitude.clamp(0.0, 90.0).to_radians();
    // The light, y down on the picture.
    let light = [lc * alt.cos(), -ls * alt.cos(), alt.sin()];
    let flat = light[2];
    let k = b.depth.clamp(0.1, 10.0) * size * if b.down { -1.0 } else { 1.0 };
    let mut lit = vec![0.0f32; w * h];
    let mut dark = vec![0.0f32; w * h];
    let at = |x: i64, y: i64| {
        height[(y.clamp(0, h as i64 - 1) as usize) * w + x.clamp(0, w as i64 - 1) as usize]
    };
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let m = shows(i);
            if m <= 0.0 {
                continue;
            }
            let (xi, yi) = (x as i64, y as i64);
            let gx = (at(xi + 1, yi) - at(xi - 1, yi)) * 0.5 * k;
            let gy = (at(xi, yi + 1) - at(xi, yi - 1)) * 0.5 * k;
            // The slope's normal: up, tipped against the rise.
            let n = [-gx, -gy, 1.0];
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            let dot = (n[0] * light[0] + n[1] * light[1] + n[2] * light[2]) / len;
            let v = dot - flat;
            if v > 0.0 {
                lit[i] = (v / (1.0 - flat).max(0.05)).min(1.0) * m;
            } else {
                dark[i] = (-v / flat.max(0.05)).min(1.0) * m;
            }
        }
    }
    (lit, dark)
}

/// Light the slope of a smoothed silhouette on each side of its edge.
fn bitmap_bevel_shading(alpha: &[f32], w: usize, h: usize, bevel: &Bevel) -> (Vec<f32>, Vec<f32>) {
    let two_sides = matches!(bevel.style, BevelStyle::Emboss | BevelStyle::Pillow);
    let size = bevel.size.max(1.0) * if two_sides { 0.5 } else { 1.0 };
    let height = bitmap_smooth(alpha.to_vec(), w, h, size + bevel.soften.max(0.0));
    let (sin, cos) = bevel.angle.to_radians().sin_cos();
    let (flat, sideways) = bevel.altitude.clamp(0.0, 90.0).to_radians().sin_cos();
    let (lx, ly) = (cos * sideways, -sin * sideways);
    let steepness = bevel.depth.clamp(0.1, 10.0) * size;
    let highlight = (1.0 - flat).max(0.05).recip();
    let shadow = flat.max(0.05).recip();
    let mut lit = vec![0.0; alpha.len()];
    let mut dark = vec![0.0; alpha.len()];
    for (y, row) in height.chunks_exact(w).enumerate() {
        let above = y.saturating_sub(1) * w;
        let below = (y + 1).min(h - 1) * w;
        for (x, _) in row.iter().enumerate() {
            let index = y * w + x;
            let inside = alpha[index] > 0.0;
            let shows = match bevel.style {
                BevelStyle::Inner => inside,
                BevelStyle::Outer => !inside,
                BevelStyle::Emboss | BevelStyle::Pillow => true,
            };
            if !shows {
                continue;
            }
            let dx = row[(x + 1).min(w - 1)] - row[x.saturating_sub(1)];
            let dy = height[below + x] - height[above + x];
            if dx.abs() + dy.abs() < 1e-6 {
                continue;
            }
            let pillow_outside = bevel.style == BevelStyle::Pillow && !inside;
            let scale = if bevel.down ^ pillow_outside {
                -steepness
            } else {
                steepness
            };
            let (nx, ny) = (-dx * scale, -dy * scale);
            let dot = (nx * lx + ny * ly + flat) / (nx * nx + ny * ny + 1.0).sqrt();
            lit[index] = ((dot - flat) * highlight).clamp(0.0, 1.0);
            dark[index] = ((flat - dot) * shadow).clamp(0.0, 1.0);
        }
    }
    (lit, dark)
}

fn pattern_picture<const BITMAP: bool>(
    src: &RgbaImage,
    po: PatternOverlay,
    origin: (u32, u32),
    padding: (u32, u32),
) -> RgbaImage {
    let opacity = po.opacity.clamp(0.0, 1.0);
    RgbaImage::from_fn(src.width(), src.height(), |x, y| {
        let mut color = checker_color(
            origin.0 + x.saturating_sub(padding.0),
            origin.1 + y.saturating_sub(padding.1),
            po.tile,
            po.first,
            po.second,
        );
        let coverage = if BITMAP {
            1.0
        } else {
            f32::from(src.get_pixel(x, y)[3]) / 255.0
        };
        color[3] = (f32::from(color[3]) * opacity * coverage).round() as u8;
        Rgba(color)
    })
}

/// The gradient overlay over the box of the layer's pixels.
fn gradient_picture<const BITMAP: bool>(src: &RgbaImage, g: &GradientOverlay) -> RgbaImage {
    let (w, h) = src.dimensions();
    // The box of what shows.
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0u32, 0u32);
    for (x, y, q) in src.enumerate_pixels() {
        if q[3] > 0 {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x + 1);
            y1 = y1.max(y + 1);
        }
    }
    if x1 <= x0 || y1 <= y0 {
        return RgbaImage::new(w, h);
    }
    let (cx, cy) = ((x0 + x1) as f32 / 2.0, (y0 + y1) as f32 / 2.0);
    let (bw, bh) = ((x1 - x0) as f32, (y1 - y0) as f32);
    let (s, c) = g.angle.to_radians().sin_cos();
    let (dx, dy) = (c, -s);
    // Half the box's extent along the direction.
    let half = (bw * dx.abs() + bh * dy.abs()) / 2.0 * g.scale.clamp(0.1, 1.5);
    let scale = g.scale.clamp(0.1, 1.5);
    let radius = if BITMAP {
        ((bw * dx).hypot(bh * dy) * scale / 2.0).max(f32::EPSILON)
    } else {
        (bw.hypot(bh) / 2.0 * scale).max(1.0)
    };
    let linear = (BITMAP && !g.radial).then(|| {
        // The centerline reaches the bounds on whichever axis it meets first.
        let span = (bw / dx.abs().max(1e-6)).min(bh / dy.abs().max(1e-6)) * scale;
        let (ex, ey) = (dx * span / 2.0, dy * span / 2.0);
        let snap = |p: f32| (p + 1e-4).floor();
        let start = (snap(cx - ex), snap(cy - ey));
        let (vx, vy) = (snap(cx + ex) - start.0, snap(cy + ey) - start.1);
        let len_squared = vx * vx + vy * vy;
        if len_squared > 0.0 {
            (start, (vx / len_squared, vy / len_squared))
        } else {
            ((cx - ex, cy - ey), (dx / span, dy / span))
        }
    });
    let (a, b) = if g.reverse {
        (g.to, g.from)
    } else {
        (g.from, g.to)
    };
    let mut out = RgbaImage::new(w, h);
    let op = g.opacity.clamp(0.0, 1.0);
    for (x, y, q) in out.enumerate_pixels_mut() {
        let sa = src.get_pixel(x, y)[3];
        if sa == 0 {
            continue;
        }
        let (px, py) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
        let t = if g.radial {
            (px.hypot(py) / radius).clamp(0.0, 1.0)
        } else if let Some(((ox, oy), (vx, vy))) = linear {
            ((x as f32 - ox) * vx + (y as f32 - oy) * vy).clamp(0.0, 1.0)
        } else {
            ((px * dx + py * dy) / (2.0 * half.max(1.0)) + 0.5).clamp(0.0, 1.0)
        };
        let ch = |i: usize| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8;
        let coverage = if BITMAP { 255 } else { sa };
        let alpha = (ch(3) as f32 * op * coverage as f32 / 255.0).round() as u8;
        *q = Rgba([ch(0), ch(1), ch(2), alpha]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(side: u32, from: u32, to: u32) -> RgbaImage {
        RgbaImage::from_fn(side, side, |x, y| {
            if (from..to).contains(&x) && (from..to).contains(&y) {
                Rgba([200, 30, 30, 255])
            } else {
                Rgba([0, 0, 0, 0])
            }
        })
    }

    #[test]
    fn distances_are_round_and_exact() {
        let (w, h) = (21, 21);
        let d = distance_to(w, h, |i| i == 10 * w + 10);
        assert_eq!(d[10 * w + 10], 0.0);
        assert!((d[10 * w + 13] - 3.0).abs() < 1e-4);
        assert!((d[13 * w + 14] - 5.0).abs() < 1e-4);
        assert!((d[0] - (200.0f32).sqrt()).abs() < 1e-3);
    }

    #[test]
    fn stroke_positions_preserve_soft_edge_coverage() {
        let alpha = [0.0, 0.25, 0.5, 1.0, 1.0, 0.75, 0.0, 0.0];
        for (position, expected) in [
            (StrokeAt::Outside, [0.5, 1.0, 0.5, 0.0, 0.0, 0.25, 1.0, 0.5]),
            (StrokeAt::Inside, [0.0, 0.0, 0.5, 0.5, 0.5, 0.75, 0.0, 0.0]),
            (
                StrokeAt::Center,
                [0.0, 0.75, 0.75, 0.0, 0.0, 0.75, 0.75, 0.0],
            ),
        ] {
            assert_eq!(
                stroke_cover(&alpha, alpha.len(), 1, 1.5, position),
                expected
            );
        }
    }

    #[test]
    fn shifts_fill_uncovered_edges_and_copy_the_overlap() {
        let plane = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        let fill = -1.0;
        assert_eq!(
            shifted(&plane, 3, 2, 1, -1, fill),
            [fill, 4.0, 5.0, fill, fill, fill]
        );
        assert_eq!(
            shifted(&plane, 3, 2, -1, 1, fill),
            [fill, fill, fill, 2.0, 3.0, fill]
        );
        assert_eq!(shifted(&plane, 3, 2, 0, 0, fill), plane);
        assert_eq!(shifted(&plane, 3, 2, 3, 0, fill), [fill; 6]);
    }

    #[test]
    fn nothing_on_leaves_the_pixels_as_they_are() {
        let src = square(40, 10, 30);
        let style = LayerStyle::default();
        assert!(!style.shows());
        assert_eq!(render(&src, &style), src);
    }

    #[test]
    fn a_drop_shadow_falls_away_from_the_light_behind_the_layer() {
        let src = square(60, 20, 40);
        let mut style = LayerStyle::default();
        style.drop_shadow.on = true;
        style.drop_shadow.merge = MergeMode::Normal;
        style.drop_shadow.angle = 135.0; // light from the top left
        style.drop_shadow.distance = 8.0;
        style.drop_shadow.size = 0.0;
        let out = render(&src, &style);
        // Down and right of the square: shadow; up and left: nothing.
        assert!(out.get_pixel(45, 45)[3] > 100);
        assert_eq!(out.get_pixel(15, 15)[3], 0);
        // The layer itself stays on top.
        assert_eq!(out.get_pixel(30, 30), &Rgba([200, 30, 30, 255]));
        assert!(style.reach() >= 8);
    }

    #[test]
    fn an_outside_outline_rings_the_layer_only_outside() {
        let src = square(40, 10, 30);
        let mut style = LayerStyle::default();
        style.stroke.on = true;
        style.stroke.size = 3.0;
        style.stroke.color = [0, 0, 255];
        let out = render(&src, &style);
        assert_eq!(out.get_pixel(8, 20), &Rgba([0, 0, 255, 255]));
        assert_eq!(out.get_pixel(20, 20), &Rgba([200, 30, 30, 255]));
        assert_eq!(out.get_pixel(3, 20)[3], 0);
        // Inside: within the edge.
        style.stroke.at = StrokeAt::Inside;
        let out = render(&src, &style);
        assert_eq!(out.get_pixel(11, 20), &Rgba([0, 0, 255, 255]));
        assert_eq!(out.get_pixel(8, 20)[3], 0);
        assert_eq!(out.get_pixel(20, 20), &Rgba([200, 30, 30, 255]));
    }

    #[test]
    fn overlays_colour_the_layer_keeping_its_see_through() {
        let src = square(30, 5, 25);
        let mut style = LayerStyle::default();
        style.color_overlay.on = true;
        style.color_overlay.color = [0, 255, 0];
        let out = render(&src, &style);
        assert_eq!(out.get_pixel(15, 15), &Rgba([0, 255, 0, 255]));
        assert_eq!(out.get_pixel(2, 2)[3], 0);
        let mut style = LayerStyle::default();
        style.gradient_overlay.on = true;
        style.gradient_overlay.angle = 0.0; // black on the left, white on the right
        let out = render(&src, &style);
        assert!(out.get_pixel(6, 15)[0] < 40);
        assert!(out.get_pixel(23, 15)[0] > 215);
    }

    #[test]
    fn glows_bevels_and_inner_shadows_change_the_pixels_where_they_belong() {
        let src = square(60, 20, 40);
        let mut style = LayerStyle::default();
        style.outer_glow.on = true;
        let out = render(&src, &style);
        assert!(out.get_pixel(17, 30)[3] > 0, "outer glow outside the edge");
        let mut style = LayerStyle::default();
        style.inner_glow.on = true;
        style.inner_glow.merge = MergeMode::Normal;
        let out = render(&src, &style);
        assert_ne!(out.get_pixel(21, 30), src.get_pixel(21, 30));
        assert_eq!(out.get_pixel(10, 10)[3], 0, "nothing outside");
        let mut style = LayerStyle::default();
        style.bevel.on = true;
        let out = render(&src, &style);
        // Light from the top left: the top left slope lighter than the
        // bottom right one.
        let lum = |p: &Rgba<u8>| p[0] as u32 + p[1] as u32 + p[2] as u32;
        assert!(lum(out.get_pixel(22, 30)) > lum(out.get_pixel(37, 30)));
        let mut style = LayerStyle::default();
        style.inner_shadow.on = true;
        style.inner_shadow.merge = MergeMode::Normal;
        style.inner_shadow.size = 0.0;
        let out = render(&src, &style);
        // The shadow inside the top left edge (it falls down and right).
        assert!(lum(out.get_pixel(22, 22)) < lum(src.get_pixel(22, 22)));
        assert_eq!(out.get_pixel(37, 37), src.get_pixel(37, 37));
    }

    #[test]
    fn fill_opacity_hides_the_pixels_but_keeps_the_effects() {
        let src = square(40, 10, 30);
        let mut style = LayerStyle::default();
        style.fill_opacity = 0.0;
        style.stroke.on = true;
        style.stroke.color = [0, 0, 0];
        let out = render(&src, &style);
        assert_eq!(out.get_pixel(20, 20)[3], 0);
        assert_eq!(out.get_pixel(8, 20)[3], 255);
    }

    fn render_bitmap(src: &RgbaImage, style: &LayerStyle) -> RgbaImage {
        let (image, (x, y)) = render_bitmap_at(src, style, (0, 0), src.dimensions());
        image::imageops::crop_imm(&image, x, y, src.width(), src.height()).to_image()
    }

    fn translucent_square(alpha: u8) -> RgbaImage {
        let mut image = square(64, 16, 48);
        for pixel in image.pixels_mut().filter(|pixel| pixel[3] > 0) {
            pixel[3] = alpha;
        }
        image
    }

    #[test]
    fn bitmap_interior_effects_preserve_alpha_and_change_the_edge() {
        let glow = LayerStyle {
            inner_glow: Glow {
                on: true,
                ..LayerStyle::default().inner_glow
            },
            ..LayerStyle::default()
        };
        let shadow = LayerStyle {
            inner_shadow: Shadow {
                on: true,
                ..LayerStyle::default().inner_shadow
            },
            ..LayerStyle::default()
        };
        let bevel = LayerStyle {
            bevel: Bevel {
                on: true,
                ..Bevel::default()
            },
            ..LayerStyle::default()
        };
        for alpha in [127, 128] {
            let src = translucent_square(alpha);
            let mut base = LayerStyle::default();
            base.color_overlay.on = true;
            base.color_overlay.opacity = 0.0;
            let plain = render_bitmap(&src, &base);
            for style in [glow, shadow, bevel] {
                let out = render_bitmap(&src, &style);
                assert_eq!(out.get_pixel(32, 32), plain.get_pixel(32, 32));
                assert_ne!(out.get_pixel(17, 32), plain.get_pixel(17, 32));
                assert!(out
                    .pixels()
                    .zip(src.pixels())
                    .all(|(result, input)| result[3] == input[3]));
            }
        }
    }

    #[test]
    fn bitmap_outside_effects_do_not_cover_translucent_interiors() {
        let mut stroke = LayerStyle::default();
        stroke.stroke.on = true;
        stroke.stroke.size = 4.0;
        let mut glow = LayerStyle::default();
        glow.outer_glow.on = true;
        glow.outer_glow.size = 5.0;
        glow.outer_glow.spread = 1.0;
        for style in [stroke, glow] {
            for alpha in [127, 128] {
                let src = translucent_square(alpha);
                let out = render_bitmap(&src, &style);
                assert!(out.get_pixel(13, 32)[3] > 0);
                assert_eq!(out.get_pixel(16, 32)[3], alpha);
                assert_eq!(out.get_pixel(32, 32)[3], alpha);
            }
        }
    }

    #[test]
    fn bitmap_color_overlay_keeps_soft_alpha_when_the_fill_is_hidden() {
        let src = translucent_square(80);
        let mut style = LayerStyle::default();
        style.color_overlay.on = true;
        style.color_overlay.color = [0, 255, 0];
        let shown = render_bitmap(&src, &style);
        style.fill_opacity = 0.0;
        let hidden = render_bitmap(&src, &style);
        assert_eq!(shown, hidden);
        assert_eq!(*hidden.get_pixel(32, 32), Rgba([0, 255, 0, 80]));
        assert_eq!(hidden.get_pixel(10, 32)[3], 0);
    }

    #[test]
    fn bitmap_glow_size_and_source_change_which_pixels_are_lit() {
        let src = square(64, 16, 48);
        let mut style = LayerStyle::default();
        style.outer_glow.on = true;
        style.outer_glow.size = 1.0;
        style.outer_glow.opacity = 1.0;
        let near = render_bitmap(&src, &style);
        assert!(near.get_pixel(15, 32)[3] > 0);
        assert_eq!(near.get_pixel(12, 32)[3], 0);
        style.outer_glow.size = 8.0;
        let wide = render_bitmap(&src, &style);
        assert!(wide.get_pixel(12, 32)[3] > 0);

        style.outer_glow.on = false;
        style.inner_glow.on = true;
        style.inner_glow.color = [0, 255, 0];
        style.inner_glow.opacity = 1.0;
        style.inner_glow.merge = MergeMode::Normal;
        let edge = render_bitmap(&src, &style);
        style.inner_glow.source = GlowSource::Center;
        let center = render_bitmap(&src, &style);
        assert_ne!(edge.get_pixel(16, 32), src.get_pixel(16, 32));
        assert_eq!(edge.get_pixel(32, 32), src.get_pixel(32, 32));
        assert_eq!(*center.get_pixel(32, 32), Rgba([0, 255, 0, 255]));
    }

    #[test]
    fn bitmap_pillow_bevel_reverses_the_light_on_the_outer_slope() {
        let src = square(64, 16, 48);
        let alpha: Vec<_> = src.pixels().map(|p| f32::from(p[3]) / 255.0).collect();
        let mut bevel = Bevel {
            style: BevelStyle::Emboss,
            angle: 0.0,
            size: 8.0,
            ..Bevel::default()
        };
        let (raised_light, raised_dark) = bitmap_bevel_shading(&alpha, 64, 64, &bevel);
        bevel.style = BevelStyle::Pillow;
        let (pressed_light, pressed_dark) = bitmap_bevel_shading(&alpha, 64, 64, &bevel);
        let inside = 32 * 64 + 16;
        let outside = 32 * 64 + 14;
        assert_eq!(raised_dark[inside], pressed_dark[inside]);
        assert!(raised_dark[outside] > 0.0);
        assert_eq!(raised_light[outside], 0.0);
        assert_eq!(pressed_dark[outside], 0.0);
        assert!(pressed_light[outside] > 0.0);
    }

    #[test]
    fn bitmap_effect_passes_blend_against_the_lower_layers() {
        let src = square(64, 16, 48);
        let mut style = LayerStyle::default();
        style.drop_shadow.on = true;
        style.drop_shadow.angle = 0.0;
        style.drop_shadow.distance = 4.0;
        style.drop_shadow.size = 0.0;
        style.drop_shadow.color = [210, 39, 81];
        style.drop_shadow.opacity = 1.0;
        style.drop_shadow.merge = MergeMode::Multiply;
        style.inner_glow.on = true;
        let (flat, passes) = render_bitmap_with_passes(&src, &style);
        let (behind, content) = passes.expect("colored drop shadow has its own pass");
        assert_eq!(behind.len(), 1);
        assert_eq!(behind[0].0, MergeMode::Multiply);
        assert_eq!(content.width(), src.width());
        assert_eq!(content.height(), src.height());
        assert_eq!(flat, render_bitmap(&src, &style));

        let mut isolated = tiny_skia::Pixmap::new(64, 64).unwrap();
        let mut blended = tiny_skia::Pixmap::new(64, 64).unwrap();
        blended.fill(tiny_skia::Color::from_rgba8(47, 124, 169, 255));
        for target in [&mut isolated, &mut blended] {
            for (mode, pass) in &behind {
                tracedraw_render::composite_layer(target, pass, (0, 0), *mode);
            }
            tracedraw_render::composite_layer(target, &content, (0, 0), MergeMode::Normal);
        }
        assert_eq!(from_pixmap(&isolated), flat);
        assert_eq!(*flat.get_pixel(13, 32), Rgba([210, 39, 81, 255]));
        let pixel = *from_pixmap(&blended).get_pixel(13, 32);
        assert!((37..=40).contains(&pixel[0]));
        assert!((18..=20).contains(&pixel[1]));
        assert!((53..=55).contains(&pixel[2]));
    }

    #[test]
    fn bitmap_gradient_uses_the_centerline_in_the_selected_direction() {
        let src = RgbaImage::from_pixel(240, 32, Rgba([180, 40, 60, 255]));
        let mut style = LayerStyle::default();
        style.gradient_overlay.on = true;
        style.gradient_overlay.angle = 45.0;
        let linear = render_bitmap(&src, &style);
        assert_eq!(linear.get_pixel(104, 31)[0], 4);
        assert_eq!(linear.get_pixel(136, 0)[0], 255);
        style.gradient_overlay.radial = true;
        style.gradient_overlay.angle = 90.0;
        let radial = render_bitmap(&src, &style);
        assert_eq!(radial.get_pixel(119, 0)[0], 247);
    }

    #[test]
    fn bitmap_shadow_blur_respects_each_pixel_of_radius() {
        let src = square(64, 16, 48);
        let mut style = LayerStyle::default();
        style.drop_shadow.on = true;
        style.drop_shadow.distance = 0.0;
        style.drop_shadow.opacity = 1.0;
        style.drop_shadow.size = 2.0;
        let narrow = render_bitmap(&src, &style);
        style.drop_shadow.size = 4.0;
        let wide = render_bitmap(&src, &style);
        assert!(narrow.get_pixel(14, 32)[3] > 0);
        assert_eq!(narrow.get_pixel(13, 32)[3], 0);
        assert!(wide.get_pixel(12, 32)[3] > 0);
        assert_eq!(wide.get_pixel(11, 32)[3], 0);
    }
}
