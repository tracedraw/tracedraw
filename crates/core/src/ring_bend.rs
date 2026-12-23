//! An object bent by the outer ring of its spoke and ring mesh: when the
//! ring's nodes or handles move, the object's outline goes with them.

use crate::geometry::{BezPath, CubicBez, ParamCurve, PathEl, Point, Rect, Shape as _, Vec2};
use crate::shaping::{overlay, Op};
use crate::style::Mesh;

/// How far into a piece of outline, of its length, the bend's slope at
/// its ends is read.
const STEP: f64 = 1e-3;
/// The most places a curve of the outline is looked at for grid lines.
const MOST_LOOKS: usize = 24;

/// A point of the outline and where it lies in the mesh: the cell and the
/// place in it, and the patch's point there. `None` outside the mesh.
type Place = Option<(u32, u32, f64, f64, Point)>;

/// A piece of a curve between two grid lines, from `t0` to `t1` of it:
/// the places of its ends and of points a [`STEP`] in from them.
struct Piece {
    t0: f64,
    t1: f64,
    places: [Place; 4],
}

enum Part {
    Move(Point, Place),
    Curve {
        curve: CubicBez,
        line: bool,
        pieces: Vec<Piece>,
    },
    Close,
}

/// An object's outline tied to its mesh, both as they were before a drag.
pub struct RingBend {
    mesh: Mesh,
    /// The outline is the outer ring itself (a circle's, an ellipse's).
    on_ring: bool,
    parts: Vec<Part>,
}

/// The mesh's cells with the boxes of their sides, to find points in.
struct Cells<'a> {
    mesh: &'a Mesh,
    boxes: Vec<(u32, u32, Rect)>,
}

impl Cells<'_> {
    fn new(mesh: &Mesh) -> Cells<'_> {
        let cells = (0..mesh.rows).flat_map(|r| (0..mesh.cols).map(move |c| (r, c)));
        let boxes = cells
            .filter_map(|(r, c)| {
                let b = [
                    (r, c, true),
                    (r + 1, c, true),
                    (r, c, false),
                    (r, c + 1, false),
                ]
                .into_iter()
                .filter_map(|(r, c, across)| mesh.edge(r, c, across))
                .map(|e| e.bounding_box())
                .reduce(|a, b| a.union(b))?;
                let grow = 0.1 * b.width().max(b.height());
                Some((r, c, b.inflate(grow, grow)))
            })
            .collect();
        Cells { mesh, boxes }
    }

    fn place(&self, p: Point) -> Place {
        let centre = self.mesh.nodes.first()?.pos;
        // A point on the outer ring may lie a hair outside it.
        [0.0, 1e-5, 1e-4, 1e-3, 1e-2].into_iter().find_map(|k| {
            let q = p.lerp(centre, k);
            self.boxes
                .iter()
                .filter(|(_, _, b)| b.contains(q))
                .find_map(|&(r, c, _)| {
                    let (u, v) = self.mesh.locate_in(r, c, q)?;
                    Some((r, c, u, v, self.mesh.patch_point(r, c, u, v)?))
                })
        })
    }

    fn pieces(&self, curve: CubicBez, reach: f64) -> Vec<Piece> {
        let length = (curve.p1 - curve.p0).hypot()
            + (curve.p2 - curve.p1).hypot()
            + (curve.p3 - curve.p2).hypot();
        let looks = ((length / reach * 16.0).ceil() as usize).clamp(1, MOST_LOOKS);
        let cell = |t: f64| self.place(curve.eval(t)).map(|(r, c, ..)| (r, c));
        let mut cuts = vec![0.0];
        let mut was = cell(0.0);
        for k in 1..=looks {
            let (mut a, mut b) = ((k - 1) as f64 / looks as f64, k as f64 / looks as f64);
            let now = cell(b);
            if now != was {
                for _ in 0..24 {
                    let mid = (a + b) / 2.0;
                    if cell(mid) == was {
                        a = mid;
                    } else {
                        b = mid;
                    }
                }
                // Not at a node that is there already.
                if b > 1e-3 && b < 1.0 - 1e-3 {
                    cuts.push(b);
                }
            }
            was = now;
        }
        cuts.push(1.0);
        cuts.windows(2)
            .map(|w| {
                let at = |k: f64| self.place(curve.eval(w[0] + (w[1] - w[0]) * k));
                Piece {
                    t0: w[0],
                    t1: w[1],
                    places: [at(0.0), at(STEP), at(1.0 - STEP), at(1.0)],
                }
            })
            .collect()
    }
}

/// How far the point at `place` goes when its mesh becomes `to`.
fn shift(place: &Place, to: &Mesh) -> Vec2 {
    place
        .and_then(|(r, c, u, v, was)| Some(to.patch_point(r, c, u, v)? - was))
        .filter(|d| d.x.is_finite() && d.y.is_finite())
        .unwrap_or(Vec2::ZERO)
}

impl RingBend {
    /// The outline `path` tied to `mesh` (both in local space); `None` for
    /// a mesh that is not spokes and rings, or an empty outline.
    pub fn new(mesh: &Mesh, path: &BezPath) -> Option<RingBend> {
        if !mesh.is_rings() || path.elements().is_empty() {
            return None;
        }
        let ring = mesh.outline();
        let closed = path.elements().contains(&PathEl::ClosePath);
        let size = ring.area().abs();
        let apart = |a: &BezPath, b: &BezPath| overlay(a, b, Op::Trim).area().abs();
        let on_ring = closed && apart(path, &ring) + apart(&ring, path) <= size * 5e-3;
        let mut bend = RingBend {
            mesh: mesh.clone(),
            on_ring,
            parts: Vec::new(),
        };
        if on_ring {
            return Some(bend);
        }
        let cells = Cells::new(mesh);
        let b = ring.bounding_box();
        let reach = b.width().max(b.height()).max(1e-9);
        let (mut start, mut last) = (Point::ZERO, Point::ZERO);
        let add = |parts: &mut Vec<Part>, curve: CubicBez, line: bool| {
            let pieces = cells.pieces(curve, reach);
            parts.push(Part::Curve {
                curve,
                line,
                pieces,
            });
        };
        let straight =
            |a: Point, b: Point| CubicBez::new(a, a.lerp(b, 1.0 / 3.0), a.lerp(b, 2.0 / 3.0), b);
        for el in path.elements() {
            match *el {
                PathEl::MoveTo(p) => {
                    bend.parts.push(Part::Move(p, cells.place(p)));
                    (start, last) = (p, p);
                }
                PathEl::LineTo(p) => {
                    add(&mut bend.parts, straight(last, p), true);
                    last = p;
                }
                PathEl::QuadTo(q, p) => {
                    let c = CubicBez::new(last, last.lerp(q, 2.0 / 3.0), p.lerp(q, 2.0 / 3.0), p);
                    add(&mut bend.parts, c, false);
                    last = p;
                }
                PathEl::CurveTo(a, b, p) => {
                    add(&mut bend.parts, CubicBez::new(last, a, b, p), false);
                    last = p;
                }
                PathEl::ClosePath => {
                    if (last - start).hypot() > 1e-9 {
                        add(&mut bend.parts, straight(last, start), true);
                    }
                    bend.parts.push(Part::Close);
                    last = start;
                }
            }
        }
        Some(bend)
    }

    /// Whether the outline is the mesh's outer ring itself.
    pub fn on_ring(&self) -> bool {
        self.on_ring
    }

    /// The outline once the mesh has become `to`, the same mesh with nodes
    /// or handles moved; `None` while its outer ring is where it was. An
    /// outline that is the ring stays the ring; any other goes with the
    /// cells it runs through, cut where it crosses the grid lines, the
    /// parts nothing moves left as they are.
    pub fn outline(&self, to: &Mesh) -> Option<BezPath> {
        let same = (to.rows, to.cols) == (self.mesh.rows, self.mesh.cols) && to.is_rings();
        if !same || to.outer_ring() == self.mesh.outer_ring() {
            return None;
        }
        if self.on_ring {
            return Some(to.outline());
        }
        let mut out = BezPath::new();
        for part in &self.parts {
            match part {
                Part::Move(p, place) => out.move_to(*p + shift(place, to)),
                Part::Close => out.close_path(),
                Part::Curve {
                    curve,
                    line,
                    pieces,
                } => {
                    // The start of the run nothing has moved so far.
                    let mut still: Option<f64> = None;
                    let keep = |out: &mut BezPath, from: f64, end: f64| {
                        let c = curve.subsegment(from..end);
                        if *line {
                            out.line_to(c.p3);
                        } else {
                            out.curve_to(c.p1, c.p2, c.p3);
                        }
                    };
                    for piece in pieces {
                        let d = [0, 1, 2, 3].map(|k| shift(&piece.places[k], to));
                        if d.iter().all(|d| d.hypot() < 1e-9) {
                            still.get_or_insert(piece.t0);
                            continue;
                        }
                        if let Some(from) = still.take() {
                            keep(&mut out, from, piece.t0);
                        }
                        let c = curve.subsegment(piece.t0..piece.t1);
                        out.curve_to(
                            c.p1 + d[0] + (d[1] - d[0]) / (3.0 * STEP),
                            c.p2 + d[3] + (d[2] - d[3]) / (3.0 * STEP),
                            c.p3 + d[3],
                        );
                    }
                    if let Some(from) = still {
                        keep(&mut out, from, 1.0);
                    }
                }
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Color;
    use crate::style::MeshHandle;

    fn apart(a: &BezPath, b: &BezPath) -> f64 {
        overlay(a, b, Op::Trim).area().abs() + overlay(b, a, Op::Trim).area().abs()
    }

    fn moved(m: &Mesh, i: usize, d: Vec2) -> Mesh {
        let mut to = m.clone();
        for k in m.linked(i) {
            to.nodes[k].translate(d);
        }
        to
    }

    #[test]
    fn a_circle_takes_the_shape_of_its_outer_ring() {
        let circle = crate::geometry::ellipse_path(Rect::new(0.0, 0.0, 40.0, 30.0));
        let m = Mesh::rings_over(&circle, 2, 8, Color::BLACK).expect("mesh");
        let bend = RingBend::new(&m, &circle).expect("bend");
        assert!(bend.on_ring());
        // A node inside moves no outline.
        assert!(bend.outline(&moved(&m, 0, Vec2::new(3.0, 1.0))).is_none());
        assert!(bend.outline(&moved(&m, 10, Vec2::new(3.0, 1.0))).is_none());
        // The top node pulled up, the one the rings close at.
        let to = moved(&m, 18, Vec2::new(0.0, 15.0));
        let out = bend.outline(&to).expect("bent");
        assert!(
            (out.bounding_box().y1 - 45.0).abs() < 0.01,
            "{:?}",
            out.bounding_box()
        );
        assert!(to.covers(&out));
        // Bent again from there, and by a handle.
        let again = RingBend::new(&to, &out).expect("bend");
        assert!(again.on_ring());
        let mut bent = to.clone();
        assert!(bent.move_handle(20, MeshHandle::Right, Vec2::new(8.0, 0.0)));
        let out = again.outline(&bent).expect("bent");
        assert!(out.bounding_box().x1 > 41.0);
    }

    #[test]
    fn another_shape_goes_with_the_cells_it_runs_through() {
        let rect = Rect::new(0.0, 0.0, 40.0, 40.0).to_path(0.1);
        let m = Mesh::rings_over(&rect, 2, 8, Color::BLACK).expect("mesh");
        let bend = RingBend::new(&m, &rect).expect("bend");
        assert!(!bend.on_ring());
        assert!(bend.outline(&m).is_none());
        let to = moved(&m, 18, Vec2::new(0.0, 12.0));
        let out = bend.outline(&to).expect("bent");
        let b = out.bounding_box();
        // The top side bulges up, the others stay where they were.
        assert!(b.y1 > 43.0 && b.y1 < 52.0, "{b:?}");
        assert!(b.x0.abs() < 1e-6 && b.y0.abs() < 1e-6 && (b.x1 - 40.0).abs() < 1e-6);
        assert!(to.covers(&out));
        assert!(
            out.elements()
                .contains(&PathEl::LineTo(Point::new(0.0, 0.0)))
                || out.elements().first() == Some(&PathEl::MoveTo(Point::new(0.0, 0.0)))
        );
        // The bent side lies where the mesh takes its points.
        let cells = Cells::new(&m);
        for x in [6.0, 14.0, 20.0, 27.0] {
            let p = Point::new(x, 40.0);
            let q = p + shift(&cells.place(p), &to);
            let mut near = f64::MAX;
            for s in out.segments() {
                for k in 0..=200 {
                    near = near.min((s.eval(k as f64 / 200.0) - q).hypot());
                }
            }
            assert!(near < 0.3, "{x}: {near}");
        }
        // The whole ring moved takes the whole shape along.
        let mut all = m.clone();
        for n in &mut all.nodes {
            n.translate(Vec2::new(5.0, -3.0));
        }
        let out = bend.outline(&all).expect("moved");
        let want = Rect::new(5.0, -3.0, 45.0, 37.0).to_path(0.1);
        assert!(apart(&out, &want) < 0.01);
    }

    #[test]
    fn what_cannot_bend_is_left_alone() {
        let rect = Rect::new(0.0, 0.0, 40.0, 40.0).to_path(0.1);
        let grid = Mesh::new(Rect::new(0.0, 0.0, 40.0, 40.0), 2, 2, Color::BLACK);
        assert!(RingBend::new(&grid, &rect).is_none());
        let m = Mesh::rings_over(&rect, 2, 8, Color::BLACK).expect("mesh");
        assert!(RingBend::new(&m, &BezPath::new()).is_none());
        let bend = RingBend::new(&m, &rect).expect("bend");
        assert!(bend.outline(&m.regrid(2, 9)).is_none());
        // An outline far outside the mesh stays put.
        let far = Rect::new(100.0, 0.0, 140.0, 40.0).to_path(0.1);
        let bend = RingBend::new(&m, &far).expect("bend");
        let out = bend.outline(&moved(&m, 18, Vec2::new(0.0, 9.0)));
        assert!(apart(&out.expect("kept"), &far) < 1e-6);
    }
}
