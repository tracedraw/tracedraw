//! Tests of the requests of 11/12: Shift keeps the curve tools' segments
//! straight (#5774), misspelled words underlined in every text (#5822),
//! layer colours in wireframe (#5799) and Collapse Layer (#5800).

use crate::app::{App, CurveInProgress};
use tracedraw_core::geometry::Point;

#[test]
fn shift_keeps_segments_straight_and_ctrl_waits_for_a_base_line() {
    let mut app = App::headless();
    let shift = egui::Modifiers { shift: true, ..Default::default() };
    let ctrl = egui::Modifiers { ctrl: true, ..Default::default() };
    app.curve = Some(CurveInProgress {
        nodes: vec![(Point::new(0.0, 0.0), None)],
        ..Default::default()
    });
    // Off: the constrain key (Ctrl) holds the first segment, Shift not.
    assert!(app.constrain_held(&ctrl));
    assert!(!app.constrain_held(&shift));
    app.settings.curves.shift_straight = true;
    // On: Shift holds it level, upright or at 45 degrees.
    assert!(app.constrain_held(&shift));
    assert_eq!(app.constrain_step(), 45.0);
    let q = app.curve_point(Point::new(10.0, 1.0), true);
    assert!(q.y.abs() < 1e-9, "{q:?}");
    // Ctrl waits for a base line: none yet with one node.
    assert!(!app.constrain_held(&ctrl));
    if let Some(c) = app.curve.as_mut() {
        c.nodes.push((Point::new(10.0, 0.0), None));
    }
    assert!(app.constrain_held(&ctrl));
    assert_eq!(app.constrain_step(), app.settings.constrain_angle);
}

#[test]
fn every_text_underline_is_off_at_first() {
    let app = App::headless();
    assert!(!app.settings.spelling.underline_every_text);
    assert!(app.page_misspelled_marks().is_empty());
}

#[test]
fn a_layer_keeps_its_wireframe_colour_with_undo() {
    use tracedraw_core::{Color, Command};
    let mut app = App::headless();
    let layer = app.doc().pages[0].layers[0].id;
    assert_eq!(app.doc().layer_color(layer), None);
    assert!(!app.settings.wire_layer_colors);
    let red = Color::rgb8(255, 0, 0);
    app.run(Command::SetLayerColor { layer, color: Some(red) });
    assert_eq!(app.doc().layer_color(layer), Some(red));
    app.undo();
    assert_eq!(app.doc().layer_color(layer), None);
}

#[test]
fn collapse_layer_folds_the_layer_of_the_selection() {
    use tracedraw_core::{geometry::Rect, ShapeKind};
    let mut app = App::headless();
    let id = app
        .new_shape(ShapeKind::Rect {
            rect: Rect::new(0.0, 0.0, 10.0, 10.0),
            radius: 0.0,
            corners: None,
        })
        .expect("box");
    app.selection = vec![id];
    let (layer, _) = app.doc().locate(id).expect("on a layer");
    app.collapse_selection_layers();
    assert!(app.objects_collapsed.contains(&layer));
    assert!(!app.settings.objects_layers_only);
    assert!(!app.settings.guides_grouped);
    assert!(!app.settings.progress_every_file);
}
