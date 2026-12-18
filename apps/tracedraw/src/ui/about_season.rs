//! A greeting for the About banner on one day of the year: a small figure
//! in a red coat and hat with a white beard, a few falling flakes and the
//! words of the day. Only paints over the banner; nothing else changes.

use egui::{Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2};

/// The local date the greeting shows on (month, day).
const DAY: (i8, i8) = (12, 25);

/// Whether `(month, day)` is the greeting's day.
fn is_the_day(month: i8, day: i8) -> bool {
    (month, day) == DAY
}

/// Whether today, by the computer's own clock and time zone, is the day.
pub(crate) fn today() -> bool {
    let d = jiff::Zoned::now().date();
    is_the_day(d.month(), d.day())
}

const RED: Color32 = Color32::from_rgb(0xD6, 0x2A, 0x2A);
const RED_DARK: Color32 = Color32::from_rgb(0xA8, 0x1C, 0x22);
const FUR: Color32 = Color32::from_rgb(0xF7, 0xF7, 0xF4);
const FUR_SHADE: Color32 = Color32::from_rgb(0xDD, 0xE3, 0xEA);
const SKIN: Color32 = Color32::from_rgb(0xF6, 0xC9, 0xA6);
const CHEEK: Color32 = Color32::from_rgba_premultiplied(0x58, 0x23, 0x23, 0x70);
const NOSE: Color32 = Color32::from_rgb(0xE8, 0x8A, 0x7A);
const INK: Color32 = Color32::from_rgb(0x22, 0x1E, 0x26);
const GOLD: Color32 = Color32::from_rgb(0xE3, 0xB3, 0x41);

/// The text of the greeting.
pub(crate) const TEXT: &str = "Merry Christmas!";

/// Paint the greeting into the banner `rect`.
pub(crate) fn paint(painter: &Painter, rect: Rect) {
    flakes(painter, rect);
    let k = rect.height() / 136.0;
    let feet = Pos2::new(rect.left() + rect.width() * 0.80, rect.bottom() - 6.0 * k);
    figure(painter, feet, k);
    let words = painter.layout_no_wrap(
        TEXT.to_owned(),
        FontId::proportional(16.0 * k),
        Color32::WHITE,
    );
    let at = Pos2::new(
        rect.left() + rect.width() * 0.735 - words.size().x / 2.0,
        rect.top() + 9.0 * k,
    );
    painter.galley(
        at + Vec2::new(1.0, 1.0),
        words.clone(),
        Color32::from_black_alpha(90),
    );
    painter.galley(at, words, Color32::WHITE);
}

/// A few soft flakes over the right half of the banner, always in the
/// same places.
fn flakes(painter: &Painter, rect: Rect) {
    const AT: [(f32, f32, f32); 14] = [
        (0.47, 0.30, 1.6),
        (0.52, 0.72, 1.2),
        (0.56, 0.48, 2.0),
        (0.60, 0.86, 1.4),
        (0.63, 0.62, 1.1),
        (0.67, 0.38, 1.5),
        (0.70, 0.78, 2.1),
        (0.73, 0.18, 1.2),
        (0.88, 0.55, 1.7),
        (0.92, 0.82, 1.3),
        (0.95, 0.36, 2.0),
        (0.97, 0.66, 1.1),
        (0.78, 0.10, 1.4),
        (0.84, 0.92, 1.0),
    ];
    for (x, y, r) in AT {
        let c = Pos2::new(
            rect.left() + rect.width() * x,
            rect.top() + rect.height() * y,
        );
        painter.circle_filled(c, r * 2.2, Color32::from_white_alpha(18));
        painter.circle_filled(c, r, Color32::from_white_alpha(200));
    }
}

/// The figure standing with its boots at `feet`, `k` times the base size
/// (about 92 points tall at 1).
fn figure(painter: &Painter, feet: Pos2, k: f32) {
    let p = |x: f32, y: f32| Pos2::new(feet.x + x * k, feet.y + y * k);
    let v = |x: f32, y: f32| Vec2::new(x * k, y * k);
    let ellipse = |c: Pos2, r: Vec2, fill: Color32| Shape::ellipse_filled(c, r, fill);
    let mut s: Vec<Shape> = Vec::new();

    // Shadow on the ground.
    s.push(ellipse(
        p(0.0, 1.0),
        v(24.0, 3.5),
        Color32::from_black_alpha(70),
    ));
    // Boots.
    for side in [-1.0f32, 1.0] {
        s.push(Shape::rect_filled(
            Rect::from_center_size(p(side * 8.5, -4.0), v(13.0, 8.0)),
            egui::CornerRadius::same((3.0 * k) as u8),
            INK,
        ));
    }
    // Arms behind the coat: one down at the side, one raised in a wave,
    // with white cuffs and dark mittens.
    let arm = |a: Pos2, b: Pos2| Shape::line_segment([a, b], Stroke::new(11.0 * k, RED));
    s.push(arm(p(-14.0, -38.0), p(-22.0, -21.0)));
    s.push(Shape::circle_filled(p(-14.0, -38.0), 5.5 * k, RED));
    s.push(Shape::circle_filled(p(-22.0, -21.0), 5.5 * k, RED));
    s.push(arm(p(13.0, -38.0), p(27.0, -58.0)));
    s.push(Shape::circle_filled(p(13.0, -38.0), 5.5 * k, RED));
    s.push(Shape::circle_filled(p(27.0, -58.0), 5.5 * k, RED));
    s.push(ellipse(p(-22.5, -17.5), v(6.2, 2.8), FUR));
    s.push(Shape::circle_filled(p(-22.5, -13.0), 4.3 * k, INK));
    s.push(ellipse(p(28.0, -61.5), v(6.2, 2.8), FUR));
    s.push(Shape::circle_filled(p(28.5, -66.5), 4.3 * k, INK));
    // Coat: a round body, darker on its right, with white fur down the
    // front and along the hem.
    s.push(ellipse(p(0.0, -26.0), v(22.0, 21.0), RED));
    s.push(ellipse(
        p(5.0, -24.0),
        v(15.0, 18.0),
        RED_DARK.gamma_multiply(0.35),
    ));
    s.push(Shape::rect_filled(
        Rect::from_center_size(p(0.0, -10.5), v(40.0, 7.0)),
        egui::CornerRadius::same((3.5 * k) as u8),
        FUR,
    ));
    s.push(Shape::rect_filled(
        Rect::from_center_size(p(0.0, -27.0), v(6.0, 30.0)),
        egui::CornerRadius::same((2.0 * k) as u8),
        FUR,
    ));
    // Belt and buckle.
    s.push(Shape::rect_filled(
        Rect::from_center_size(p(0.0, -24.0), v(43.0, 6.0)),
        egui::CornerRadius::same((1.0 * k) as u8),
        INK,
    ));
    s.push(Shape::rect_stroke(
        Rect::from_center_size(p(0.0, -24.0), v(9.0, 7.5)),
        egui::CornerRadius::same((1.0 * k) as u8),
        Stroke::new(1.8 * k, GOLD),
        egui::StrokeKind::Middle,
    ));
    // Beard behind the face's lower half.
    s.push(ellipse(p(0.0, -46.0), v(15.5, 15.0), FUR_SHADE));
    s.push(ellipse(p(0.0, -47.5), v(14.5, 14.0), FUR));
    // Face.
    s.push(Shape::circle_filled(p(0.0, -60.0), 11.0 * k, SKIN));
    s.push(Shape::circle_filled(p(-6.5, -56.5), 2.8 * k, CHEEK));
    s.push(Shape::circle_filled(p(6.5, -56.5), 2.8 * k, CHEEK));
    s.push(Shape::circle_filled(p(-4.0, -61.5), 1.5 * k, INK));
    s.push(Shape::circle_filled(p(4.0, -61.5), 1.5 * k, INK));
    // Moustache under the nose.
    s.push(ellipse(p(-4.2, -54.0), v(5.0, 2.6), FUR));
    s.push(ellipse(p(4.2, -54.0), v(5.0, 2.6), FUR));
    s.push(Shape::circle_filled(p(0.0, -56.5), 2.5 * k, NOSE));
    // Hat: a red cone bending to the right, a white band and a white bobble.
    s.push(Shape::convex_polygon(
        vec![
            p(-12.0, -67.0),
            p(-6.0, -80.0),
            p(5.0, -86.0),
            p(12.0, -67.0),
        ],
        RED,
        Stroke::NONE,
    ));
    s.push(Shape::convex_polygon(
        vec![
            p(-6.0, -80.0),
            p(5.0, -86.0),
            p(17.0, -82.0),
            p(16.0, -78.0),
        ],
        RED_DARK,
        Stroke::NONE,
    ));
    s.push(Shape::rect_filled(
        Rect::from_center_size(p(0.0, -68.5), v(28.0, 7.0)),
        egui::CornerRadius::same((3.5 * k) as u8),
        FUR,
    ));
    s.push(Shape::circle_filled(p(18.0, -79.0), 4.2 * k, FUR));
    painter.extend(s);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_greeting_shows_only_on_the_twenty_fifth_of_december() {
        assert!(is_the_day(12, 25));
        for (m, d) in [
            (12, 24),
            (12, 26),
            (12, 4),
            (1, 1),
            (11, 25),
            (1, 25),
            (6, 15),
        ] {
            assert!(!is_the_day(m, d), "{m}/{d}");
        }
        let mut count = 0;
        let mut date = jiff::civil::date(2027, 1, 1);
        while date.year() == 2027 {
            if is_the_day(date.month(), date.day()) {
                count += 1;
            }
            date = date.tomorrow().unwrap();
        }
        assert_eq!(count, 1);
    }

    #[test]
    fn the_greeting_paints() {
        let ctx = crate::theme::ui_context();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 400.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let rect = Rect::from_min_size(Pos2::new(10.0, 10.0), egui::vec2(510.0, 136.0));
            paint(ui.painter(), rect);
        });
        out.textures_delta.clear();
        assert!(!out.shapes.is_empty());
    }
}
