//! Spoke and ring meshes: a [`Mesh`] whose grid is wound round a centre.
//!
//! Its rows are the rings, row 0 the centre (every node of it in the same
//! place) and the last row the outer ring; its columns are the spokes,
//! the last column a copy of the first, where the rings close. The copies
//! ([`Mesh::linked`]) move and take colour together, so the mesh is drawn,
//! saved and edited as any other.

use crate::color::Color;
use crate::geometry::{
    Affine, BezPath, CubicBez, ParamCurve, PathEl, Point, Rect, Shape as _, Vec2,
};
use crate::style::{Mesh, MeshHandle, MeshNode};
use std::f64::consts::{FRAC_PI_2, TAU};

/// The fewest spokes a mesh keeps.
pub const MIN_SPOKES: u32 = 3;
/// The most rings and spokes a new mesh takes.
const MAX_LINES: u32 = 50;
/// The points each arc of the outer ring is measured at.
const ARC_STEPS: usize = 16;

/// The ellipse the outer ring lies on: `centre + first cos t + second sin t`,
/// the first spoke at `t` = 0.
#[derive(Debug, Clone, Copy)]
struct Ellipse {
    centre: Point,
    first: Vec2,
    second: Vec2,
}

impl Ellipse {
    /// The ellipse inscribed in `b`, its first spoke along +y.
    fn inside(b: Rect) -> Option<Ellipse> {
        let ok =
            b.width() > 0.0 && b.height() > 0.0 && b.width().is_finite() && b.height().is_finite();
        ok.then(|| Ellipse {
            centre: b.center(),
            first: Vec2::new(0.0, b.height() / 2.0),
            second: Vec2::new(b.width() / 2.0, 0.0),
        })
    }

    fn at(&self, t: f64) -> Vec2 {
        self.first * t.cos() + self.second * t.sin()
    }

    /// Where `p` lies: its angle (0 to 1 round from the first spoke) and
    /// its distance from the centre (1 on the ellipse).
    fn place(&self, p: Point) -> Option<(f64, f64)> {
        let d = p - self.centre;
        let det = self.first.cross(self.second);
        let (x, y) = (d.cross(self.second) / det, self.first.cross(d) / det);
        (x.is_finite() && y.is_finite()).then(|| ((y.atan2(x) / TAU).rem_euclid(1.0), x.hypot(y)))
    }

    /// The ellipse grown about its centre until it holds all of `points`.
    fn holding(self, points: &[Point]) -> Ellipse {
        let k = points
            .iter()
            .filter_map(|p| self.place(*p))
            .fold(1.0f64, |k, (_, far)| k.max(far));
        Ellipse {
            first: self.first * k,
            second: self.second * k,
            ..self
        }
    }
}

/// The points of `path`, its curves flattened.
fn flat_points(path: &BezPath) -> Vec<Point> {
    let b = path.bounding_box();
    let tolerance = (b.width().max(b.height()) * 1e-4).max(1e-6);
    let mut out = Vec::new();
    crate::geometry::flatten(path, tolerance, &mut |el| match el {
        PathEl::MoveTo(p) | PathEl::LineTo(p) => out.push(p),
        _ => {}
    });
    out
}

/// The handles of `a` and `b` towards each other scaled together until
/// the curve between them passes by `through`, `t` of the way along: an
/// arc stays round when the spoke that cut it goes.
pub(crate) fn bend_through(a: &mut MeshNode, b: &mut MeshNode, through: Point, t: f64) {
    let ha = a.handle(MeshHandle::Right, b.pos) - a.pos;
    let hb = b.handle(MeshHandle::Left, a.pos) - b.pos;
    let (wa, wb) = (3.0 * (1.0 - t).powi(2) * t, 3.0 * (1.0 - t) * t * t);
    let flat = CubicBez::new(a.pos, a.pos, b.pos, b.pos).eval(t);
    let reach = ha * wa + hb * wb;
    let k = (through - flat).dot(reach) / reach.hypot2();
    if k.is_finite() && k > 0.0 {
        a.set_handle(MeshHandle::Right, a.pos + ha * k);
        b.set_handle(MeshHandle::Left, b.pos + hb * k);
    }
}

impl Mesh {
    /// A spoke and ring mesh over the object `path` (local space): `rings`
    /// rings round the middle of its box, the outer one the ellipse of the
    /// box's proportions that holds the whole object (nothing is painted
    /// outside it), crossed by `spokes` spokes, the first straight up;
    /// `base` in every node. `None` for an object without a size.
    pub fn rings_over(path: &BezPath, rings: u32, spokes: u32, base: Color) -> Option<Mesh> {
        let e = Ellipse::inside(path.bounding_box())?.holding(&flat_points(path));
        Some(Mesh::wound(e, rings, spokes, |_, _| (base, 1.0)))
    }

    /// The mesh on the ellipse `e`, each node's colour and opacity those
    /// `paint` gives for its place round (0 to 1) and out (0 to 1).
    fn wound(
        e: Ellipse,
        rings: u32,
        spokes: u32,
        paint: impl Fn(f64, f64) -> (Color, f32),
    ) -> Mesh {
        let rings = rings.clamp(1, MAX_LINES);
        let spokes = spokes.clamp(MIN_SPOKES, MAX_LINES);
        // A cubic curve's handles along an arc of one spoke's step.
        let reach = 4.0 / 3.0 * (TAU / spokes as f64 / 4.0).tan();
        let mut nodes = Vec::with_capacity(((rings + 1) * (spokes + 1)) as usize);
        for r in 0..=rings {
            let out = r as f64 / rings as f64;
            for c in 0..=spokes {
                // The last spoke is the first, to the bit.
                let round = (c % spokes) as f64 / spokes as f64;
                let t = TAU * round;
                let pos = e.centre + e.at(t) * out;
                let (color, alpha) = paint(round, out);
                let mut n = MeshNode::new(pos, color);
                n.alpha = alpha;
                if r > 0 {
                    let along = e.at(t + FRAC_PI_2) * (out * reach);
                    n.set_handle(MeshHandle::Right, pos + along);
                    n.set_handle(MeshHandle::Left, pos - along);
                }
                nodes.push(n);
            }
        }
        Mesh {
            rows: rings,
            cols: spokes,
            nodes,
            smooth: false,
            radial: true,
        }
    }

    /// Whether this is a spoke and ring mesh with all its nodes (a file
    /// may say so of a grid that cannot be one).
    pub fn is_rings(&self) -> bool {
        self.radial
            && self.rows >= 1
            && self.cols >= MIN_SPOKES
            && (self.rows as u64 + 1) * (self.cols as u64 + 1) == self.nodes.len() as u64
    }

    /// Whether node `i` is only a copy of another: the centre's nodes but
    /// the first, and the last spoke's. It is not shown or picked itself.
    pub fn is_copy(&self, i: usize) -> bool {
        let (r, c) = self.row_col(i);
        self.is_rings() && (c == self.cols as usize || (r == 0 && c > 0))
    }

    /// Node `i` and its copies: all of the centre's nodes, or a node of
    /// the first spoke and its copy in the last; `i` alone elsewhere.
    pub fn linked(&self, i: usize) -> Vec<usize> {
        let (r, c) = self.row_col(i);
        let cols = self.cols as usize;
        if !self.is_rings() || i >= self.nodes.len() {
            vec![i]
        } else if r == 0 {
            (0..=cols).collect()
        } else if c == 0 || c == cols {
            vec![r * (cols + 1), r * (cols + 1) + cols]
        } else {
            vec![i]
        }
    }

    /// `nodes` with their copies, each once.
    pub fn with_linked(&self, nodes: &[usize]) -> Vec<usize> {
        let all: std::collections::BTreeSet<usize> =
            nodes.iter().flat_map(|&i| self.linked(i)).collect();
        all.into_iter().collect()
    }

    /// The outer ring's arcs.
    pub(crate) fn outer_ring(&self) -> Vec<CubicBez> {
        (0..self.cols)
            .filter_map(|c| self.edge(self.rows, c, true))
            .collect()
    }

    /// The ellipse nearest the outer ring, moved nodes and all: the one
    /// with the ring's second moments about the centre.
    fn ellipse(&self) -> Option<Ellipse> {
        let centre = self.nodes.first()?.pos;
        let ring: Vec<Point> = self
            .outer_ring()
            .iter()
            .flat_map(|e| (0..ARC_STEPS).map(|k| e.eval(k as f64 / ARC_STEPS as f64)))
            .collect();
        let (mut area, mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0, 0.0);
        for (i, p) in ring.iter().enumerate() {
            let (p, q) = (*p - centre, ring[(i + 1) % ring.len()] - centre);
            let w = p.cross(q);
            area += w / 2.0;
            xx += w * (p.x * p.x + p.x * q.x + q.x * q.x) / 12.0;
            yy += w * (p.y * p.y + p.y * q.y + q.y * q.y) / 12.0;
            xy += w * (2.0 * p.x * p.y + p.x * q.y + q.x * p.y + 2.0 * q.x * q.y) / 24.0;
        }
        // `s` holds first first' + second second' of the ellipse.
        let (sx, sm, sy) = (4.0 * xx / area, 4.0 * xy / area, 4.0 * yy / area);
        let det = sx * sy - sm * sm;
        let d = self.node(self.rows, 0)?.pos - centre;
        let solve = |v: Vec2| Vec2::new(sy * v.x - sm * v.y, sx * v.y - sm * v.x) / det;
        let first = d / d.dot(solve(d)).sqrt();
        let side = solve(first) * det.sqrt() * area.signum();
        let second = Vec2::new(-side.y, side.x);
        let ok = det > 0.0
            && [first.x, first.y, second.x, second.y]
                .iter()
                .all(|v| v.is_finite());
        ok.then(|| {
            Ellipse {
                centre,
                first,
                second,
            }
            .holding(&ring)
        })
    }

    /// The spoke and ring mesh with other counts, on the ellipse of its
    /// outer ring, the new nodes taking the colours the old mesh has
    /// there.
    pub(crate) fn rewound(&self, rings: u32, spokes: u32) -> Mesh {
        let bounds = self.outline().bounding_box();
        let Some(e) = self.ellipse().or_else(|| Ellipse::inside(bounds)) else {
            return self.clone();
        };
        let mut out = Mesh::wound(e, rings, spokes, |round, far| self.paint_at(round, far));
        out.smooth = self.smooth;
        out
    }

    fn paint_at(&self, u: f64, v: f64) -> (Color, f32) {
        self.sample(u, v)
            .map_or((Color::WHITE, 1.0), |n| (n.color, n.alpha))
    }

    /// The mesh of the object `path` (local space) laid out the other way:
    /// as spokes and rings (`radial`) or as a grid of `rows` by `cols`,
    /// the new nodes taking the colours the mesh has where they lie.
    pub fn laid_out(&self, path: &BezPath, radial: bool, rows: u32, cols: u32) -> Option<Mesh> {
        let bounds = path.bounding_box();
        let old_box = self.outline().bounding_box();
        let old_ellipse = self.is_rings().then(|| self.ellipse()).flatten();
        let paint = |p: Point| match &old_ellipse {
            Some(e) => e.place(p).map_or((Color::WHITE, 1.0), |(round, out)| {
                self.paint_at(round, out)
            }),
            None => self.paint_at(
                (p.x - old_box.x0) / old_box.width().max(1e-9),
                (p.y - old_box.y0) / old_box.height().max(1e-9),
            ),
        };
        let mut out = if radial {
            Mesh::rings_over(path, rows, cols, Color::WHITE)?
        } else {
            if !(bounds.width() > 0.0 && bounds.height() > 0.0) {
                return None;
            }
            Mesh::new(bounds, rows.clamp(1, 50), cols.clamp(1, 50), Color::WHITE)
        };
        out.smooth = self.smooth;
        for n in &mut out.nodes {
            (n.color, n.alpha) = paint(n.pos);
        }
        Some(out)
    }

    /// A spoke and ring mesh grown about its centre until its outer ring
    /// holds all of `path`; other meshes as they are.
    pub fn grown_over(&self, path: &BezPath) -> Mesh {
        let Some(e) = self.is_rings().then(|| self.ellipse()).flatten() else {
            return self.clone();
        };
        let k = e.holding(&flat_points(path)).first.hypot() / e.first.hypot();
        if !(k.is_finite() && k > 1.0 + 1e-6) {
            return self.clone();
        }
        let c = e.centre.to_vec2();
        self.transformed(Affine::translate(c) * Affine::scale(k) * Affine::translate(-c))
    }

    /// Whether the outer ring lies round the box `b` as a new mesh's does:
    /// about its middle, from touching its sides to touching its corners.
    pub(crate) fn rings_fit(&self, b: Rect) -> bool {
        let o = self.outline().bounding_box();
        let tol = 0.01 * b.width().max(b.height());
        let side = |o: f64, b: f64| o >= b - tol && o <= b * std::f64::consts::SQRT_2 + tol;
        tol > 0.0
            && (o.center() - b.center()).hypot() <= tol
            && side(o.width(), b.width())
            && side(o.height(), b.height())
    }

    /// The first spoke moved on by one: the same mesh, its rings closing
    /// at the next spoke.
    pub(crate) fn turn_seam(&mut self) {
        if !self.is_rings() {
            return;
        }
        let cols = self.cols as usize;
        for row in self.nodes.chunks_exact_mut(cols + 1) {
            // The two copies as one node, with the handles of both sides.
            let mut seam = row[0];
            if let Some(h) = row[cols].handles {
                seam.set_handle(MeshHandle::Left, h[MeshHandle::Left as usize]);
            }
            row.copy_within(1..cols, 0);
            row[cols - 1] = seam;
            row[cols] = row[0];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn circle() -> BezPath {
        crate::geometry::Circle::new((20.0, 30.0), 10.0).to_path(1e-6)
    }

    fn area_outside(m: &Mesh, path: &BezPath) -> f64 {
        crate::shaping::overlay(path, &m.outline(), crate::shaping::Op::Trim)
            .area()
            .abs()
    }

    fn closed(m: &Mesh) {
        assert!(m.is_rings());
        for i in 0..m.nodes.len() {
            for k in m.linked(i) {
                let (a, b) = (m.nodes[i], m.nodes[k]);
                assert!((a.pos - b.pos).hypot() < 1e-9, "{i} {k}");
                assert_eq!((a.color, a.alpha), (b.color, b.alpha), "{i} {k}");
            }
        }
    }

    #[test]
    fn rings_lie_round_a_circle_and_hold_a_rectangle() {
        let m = Mesh::rings_over(&circle(), 2, 8, Color::BLACK).expect("mesh");
        assert_eq!((m.rows, m.cols, m.nodes.len()), (2, 8, 27));
        closed(&m);
        let c = Point::new(20.0, 30.0);
        for k in 0..8 {
            assert!(((m.node(2, k).unwrap().pos - c).hypot() - 10.0).abs() < 0.02);
            assert!(((m.node(1, k).unwrap().pos - c).hypot() - 5.0).abs() < 0.01);
        }
        // The first spoke is upright, on the same side as +y.
        let top = m.node(2, 0).unwrap().pos;
        assert!((top.x - 20.0).abs() < 1e-9 && top.y > 39.9);
        // Every corner of a rectangle and of a star is inside the ring.
        let rect = Rect::new(0.0, 0.0, 60.0, 10.0).to_path(0.1);
        for spokes in [3, 4, 5, 8, 50] {
            let m = Mesh::rings_over(&rect, 1, spokes, Color::BLACK).expect("mesh");
            assert!(m.covers(&rect), "{spokes}");
            assert!(m.rings_fit(rect.bounding_box()) && m.fits(rect.bounding_box()));
            let m = Mesh::rings_over(&circle(), 1, spokes, Color::BLACK).expect("mesh");
            assert!(area_outside(&m, &circle()) < 0.05, "{spokes}");
        }
        assert!(Mesh::rings_over(&BezPath::new(), 1, 8, Color::BLACK).is_none());
    }

    #[test]
    fn copies_are_the_centre_and_the_closing_spoke() {
        let m = Mesh::rings_over(&circle(), 2, 4, Color::BLACK).expect("mesh");
        assert_eq!(m.linked(3), vec![0, 1, 2, 3, 4]);
        assert_eq!(m.linked(5), vec![5, 9]);
        assert_eq!(m.linked(9), vec![5, 9]);
        assert_eq!(m.linked(6), vec![6]);
        assert_eq!(m.with_linked(&[9, 6, 5]), vec![5, 6, 9]);
        let shown = (0..m.nodes.len()).filter(|i| !m.is_copy(*i)).count();
        assert_eq!(shown, 1 + 2 * 4);
        // A grid has no copies.
        let g = Mesh::new(Rect::new(0.0, 0.0, 1.0, 1.0), 2, 4, Color::BLACK);
        assert_eq!(g.linked(0), vec![0]);
        assert!(!g.is_copy(4));
    }

    #[test]
    fn a_file_with_a_wrong_ring_mesh_is_read_as_a_grid() {
        let mut m = Mesh::rings_over(&circle(), 2, 4, Color::BLACK).expect("mesh");
        m.nodes.truncate(3);
        m.cols = 1000;
        assert!(!m.is_rings());
        assert_eq!(m.linked(1), vec![1]);
        let was = m.clone();
        m.turn_seam();
        assert_eq!(m, was);
        m.clone().remove_lines_through(1);
        m.regrid(2, 2);
        assert!(m.outline().elements().is_empty());
        // Without the mark (drawings saved before) it is a grid.
        let g = Mesh::new(Rect::new(0.0, 0.0, 1.0, 1.0), 1, 1, Color::BLACK);
        let json = serde_json::to_string(&g).expect("json");
        assert!(!json.contains("radial"), "{json}");
        assert_eq!(serde_json::from_str::<Mesh>(&json).expect("read"), g);
        let r = Mesh::rings_over(&circle(), 1, 3, Color::BLACK).expect("mesh");
        let json = serde_json::to_string(&r).expect("json");
        let read = serde_json::from_str::<Mesh>(&json).expect("read");
        closed(&read);
        assert_eq!((read.rows, read.cols), (1, 3));
    }

    #[test]
    fn other_counts_keep_the_ring_and_the_colours() {
        let red = Color::rgb8(255, 0, 0);
        let turned = Affine::rotate(0.7) * Affine::scale_non_uniform(2.0, 0.5);
        for t in [Affine::IDENTITY, turned, Affine::FLIP_X] {
            let mut m = Mesh::rings_over(&circle(), 2, 4, Color::BLACK)
                .expect("mesh")
                .transformed(t);
            for i in m.linked(0) {
                m.nodes[i].color = red;
            }
            let path = t * circle();
            let n = m.regrid(3, 9);
            closed(&n);
            assert_eq!((n.rows, n.cols), (3, 9));
            assert_eq!(n.nodes[0].color, red);
            assert_eq!(n.node(3, 4).unwrap().color.to_rgb8(), [0, 0, 0]);
            let (was, is) = (m.outline().area(), n.outline().area());
            assert!((is / was - 1.0).abs() < 0.01, "{was} {is}");
            assert!(area_outside(&n, &path) < 0.1);
            // The first spoke stays where it was.
            assert!((n.node(3, 0).unwrap().pos - m.node(2, 0).unwrap().pos).hypot() < 0.05);
        }
    }

    #[test]
    fn a_mesh_changes_between_grid_and_rings_keeping_its_colours() {
        let red = Color::rgb8(255, 0, 0);
        let rect = Rect::new(0.0, 0.0, 40.0, 40.0).to_path(0.1);
        let mut g = Mesh::new(Rect::new(0.0, 0.0, 40.0, 40.0), 2, 2, Color::BLACK);
        g.nodes[4].color = red;
        g.smooth = true;
        let m = g.laid_out(&rect, true, 2, 8).expect("rings");
        closed(&m);
        assert!(m.smooth && m.covers(&rect));
        assert_eq!(m.nodes[0].color, red);
        let back = m.laid_out(&rect, false, 2, 2).expect("grid");
        assert!(!back.radial && back.smooth);
        assert_eq!(back.nodes[4].color, red);
        assert_eq!(back.nodes[4].pos, Point::new(20.0, 20.0));
    }

    #[test]
    fn spokes_and_rings_are_added_and_removed() {
        let m = Mesh::rings_over(&circle(), 2, 4, Color::BLACK).expect("mesh");
        // Added between two spokes and two rings, the ring staying round.
        let mut more = m.clone();
        let p = Point::new(20.0, 30.0) + Vec2::new(5.3, 5.3);
        assert!(more.add_lines_at(p, 0.01));
        assert_eq!((more.rows, more.cols), (3, 5));
        closed(&more);
        assert!((more.nodes[more.nearest(p).unwrap()].pos - p).hypot() < 1e-6);
        assert!((more.outline().area() - m.outline().area()).abs() < 1e-3);
        // Every spoke can go, the one the rings close at too; the outer
        // ring still holds the circle.
        let eight = Mesh::rings_over(&circle(), 2, 8, Color::BLACK).expect("mesh");
        for c in 0..=8 {
            let mut less = eight.clone();
            assert!(less.remove_lines_through(2 * 9 + c));
            assert_eq!((less.rows, less.cols), (2, 7), "spoke {c}");
            closed(&less);
            assert!(area_outside(&less, &circle()) < 0.05, "spoke {c}");
        }
        // The centre stays, a ring's node takes its ring, and three
        // spokes are the fewest.
        let mut less = eight.clone();
        assert!(!less.remove_lines_through(3));
        assert_eq!(less, eight);
        assert!(less.remove_lines_through(9 + 2));
        assert_eq!((less.rows, less.cols), (1, 7));
        let mut three = Mesh::rings_over(&circle(), 1, 3, Color::BLACK).expect("mesh");
        assert!(!three.remove_lines_through(5));
    }

    #[test]
    fn the_closing_spoke_bends_as_one() {
        let mut m = Mesh::rings_over(&circle(), 2, 4, Color::BLACK).expect("mesh");
        for i in [5, 9] {
            let mut b = m.clone();
            assert!(b.move_handle(i, MeshHandle::Down, Vec2::new(1.0, 0.0)));
            let at = |k| b.handle_point(k, MeshHandle::Down).unwrap();
            assert!((at(5) - at(9)).hypot() < 1e-9);
        }
        // No ring runs through the centre.
        assert!(!m.move_handle(0, MeshHandle::Right, Vec2::new(1.0, 0.0)));
        assert!(m.handle_point(2, MeshHandle::Down).is_some());
    }

    #[test]
    fn a_ring_mesh_put_on_another_object_grows_to_hold_it() {
        let m = Mesh::rings_over(&circle(), 2, 8, Color::BLACK).expect("mesh");
        let square = Rect::new(10.0, 20.0, 30.0, 40.0).to_path(0.1);
        assert!(!m.covers(&square));
        assert!(m.grown_over(&square).covers(&square));
        assert_eq!(
            m.grown_over(&Rect::new(18.0, 28.0, 22.0, 32.0).to_path(0.1)),
            m
        );
    }
}
