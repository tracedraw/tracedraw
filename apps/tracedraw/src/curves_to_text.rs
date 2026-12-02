//! Text > Curves to Text (#4712): a row of capitals and figures drawn as
//! curves (a logo's lettering converted or traced) read back as editable
//! text in the font that draws it, compared with the letters of the free
//! fonts that come with TraceDraw and the fonts installed (see
//! `trace_text::read_curves`). No text recognition model, no network.

use crate::app::App;
use crate::i18n::{tr, trf};
use tracedraw_core::{
    document::{Shape, ShapeKind},
    geometry::{Point, Rect, Shape as _},
    Command, TextSpan,
};

/// The size the text is first laid out at, before it is fitted to the
/// curves.
const FIRST_SIZE: f64 = 24.0;

impl App {
    /// The one curve selected, which Curves to Text reads.
    fn curve_to_read(&self) -> Option<Shape> {
        let sel = self.selected_shapes();
        match sel.as_slice() {
            [s] if matches!(s.kind, ShapeKind::Path { .. }) && !s.locked => Some(s.clone()),
            _ => None,
        }
    }

    /// Whether Text > Curves to Text can run: one curve selected.
    pub fn curves_to_text_ready(&self) -> bool {
        self.curve_to_read().is_some()
    }

    /// Text > Curves to Text: the selected curve, read as a row of
    /// capitals and figures, becomes artistic text in the font that
    /// draws it, at its place and size with its fill and outline, in one
    /// undo step. When the font is not installed, or no font draws it,
    /// the curve stays and the status line says why.
    pub fn curves_to_text(&mut self) {
        let Some(s) = self.curve_to_read() else {
            self.status = tr("text.curves_need_one");
            return;
        };
        let ShapeKind::Path { path, .. } = &s.kind else {
            return;
        };
        let Some(read) = crate::trace_text::read_curves(path) else {
            self.status = tr("text.curves_not_read");
            return;
        };
        let bold = read.weight >= 600;
        let shown = format!("{} {}", read.family, read.weight);
        let installed = tracedraw_text::fonts()
            .families()
            .iter()
            .any(|f| f.eq_ignore_ascii_case(&read.family));
        if !installed {
            self.status = trf(
                "text.curves_font_missing",
                &[("text", &read.text), ("font", &shown)],
            );
            return;
        }
        let target = path.bounding_box();
        let kind = |size: f64, origin: Point| {
            let mut span = TextSpan::new(read.text.clone(), read.family.clone(), size);
            span.bold = bold;
            ShapeKind::Text {
                spans: vec![span],
                origin,
                frame: None,
                align: Default::default(),
                para: Default::default(),
                on_path: None,
            }
        };
        let bounds = |k: ShapeKind| -> Option<Rect> {
            let b = Shape { kind: k, ..s.clone() }.local_path().bounding_box();
            (b.is_finite() && b.height() > 0.0).then_some(b)
        };
        // Laid out once, then sized so its letters are as tall as the
        // curves and moved onto them.
        let Some(first) = bounds(kind(FIRST_SIZE, Point::ZERO)) else {
            self.status = tr("text.curves_not_read");
            return;
        };
        let size = FIRST_SIZE * target.height() / first.height();
        let Some(laid) = bounds(kind(size, Point::ZERO)) else {
            self.status = tr("text.curves_not_read");
            return;
        };
        let origin = Point::new(target.x0 - laid.x0, target.y0 - laid.y0);
        let cmds = vec![Command::SetShapeKind {
            shape: s.id,
            kind: kind(size, origin),
        }];
        if let Err(e) = self.engine.run_batch("Curves to Text", &cmds) {
            self.status = e.to_string();
            return;
        }
        self.select(vec![s.id]);
        self.status = trf(
            "text.curves_read",
            &[("text", &read.text), ("font", &shown)],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::BezPath;

    fn ready() -> App {
        tracedraw_text::install();
        App::headless()
    }

    /// Letters of `family` drawn as one curve, capitals 20 units tall.
    fn lettering(text: &str, family: &str, bold: bool) -> Option<BezPath> {
        let mut span = TextSpan::new(text, family, 28.0);
        span.bold = bold;
        let s = Shape::new(tracedraw_core::ShapeId(u64::MAX), ShapeKind::Text {
            spans: vec![span],
            origin: Point::new(40.0, 300.0),
            frame: None,
            align: Default::default(),
            para: Default::default(),
            on_path: None,
        });
        let p = s.local_path();
        (!p.elements().is_empty()).then_some(p)
    }

    #[test]
    fn a_curve_of_capitals_becomes_text_in_its_font() {
        let mut app = ready();
        let families = tracedraw_text::fonts().families();
        // A family installed for the tests that a bundled face also draws
        // is not guaranteed; use whichever installed family reads back.
        let mut done = false;
        for family in families.iter().take(12) {
            let Some(path) = lettering("SALE 2026", family, false) else {
                continue;
            };
            let target = path.bounding_box();
            let id = app
                .new_shape(ShapeKind::Path { path, closed: true })
                .expect("curve");
            app.select(vec![id]);
            assert!(app.curves_to_text_ready());
            app.curves_to_text();
            let s = app.doc().find_shape(id).expect("shape").clone();
            let ShapeKind::Text { spans, .. } = &s.kind else {
                // Not read in this family: the curve stays as it was.
                assert!(matches!(s.kind, ShapeKind::Path { .. }));
                continue;
            };
            assert_eq!(spans[0].text.replace(' ', ""), "SALE2026");
            let b = s.local_path().bounding_box();
            assert!((b.height() - target.height()).abs() < 0.08 * target.height(), "{b:?} {target:?}");
            assert!((b.x0 - target.x0).abs() < 0.08 * target.height());
            app.undo();
            assert!(matches!(
                app.doc().find_shape(id).expect("shape").kind,
                ShapeKind::Path { .. }
            ));
            done = true;
            break;
        }
        if families.is_empty() {
            return;
        }
        assert!(done, "no installed family read back: {families:?}");
    }

    #[test]
    fn what_is_no_lettering_stays_a_curve() {
        let mut app = ready();
        let mut blob = BezPath::new();
        blob.move_to((0.0, 0.0));
        blob.curve_to((40.0, 30.0), (10.0, 60.0), (70.0, 20.0));
        blob.close_path();
        let id = app
            .new_shape(ShapeKind::Path { path: blob, closed: true })
            .expect("curve");
        app.select(vec![id]);
        app.curves_to_text();
        assert!(matches!(
            app.doc().find_shape(id).expect("shape").kind,
            ShapeKind::Path { .. }
        ));
        assert_eq!(app.status, tr("text.curves_not_read"));
        app.select(vec![]);
        assert!(!app.curves_to_text_ready());
        app.curves_to_text();
        assert_eq!(app.status, tr("text.curves_need_one"));
    }
}
