//! A short overlay animation over the drawing area: green characters fall
//! down the canvas, settle into a line of text, hold, then fall away.
//!
//! It only paints: the document, the selection and undo are untouched.
//! A key sequence typed over the canvas starts it; any key or click ends
//! it early. Its state lives in egui's temporary data, not in the app.

use egui::{Align2, Color32, FontId, Id, Key, LayerId, Order, Pos2, Rect, Ui};

const SEQUENCE: [Key; 10] = [
    Key::ArrowUp,
    Key::ArrowUp,
    Key::ArrowDown,
    Key::ArrowDown,
    Key::ArrowLeft,
    Key::ArrowRight,
    Key::ArrowLeft,
    Key::ArrowRight,
    Key::B,
    Key::A,
];

const LINES: [&str; 2] = ["HAPPY BIRTHDAY", "MR. TOTH"];
const GLYPHS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ@#$%&*+=<>?:";

/// Seconds: rain alone, letters settling, hold, falling away, fade.
const SETTLE_FROM: f64 = 0.8;
const SETTLE_TO: f64 = 3.6;
const HOLD_TO: f64 = 6.4;
const FALL_TO: f64 = 8.2;
const END: f64 = 9.0;

fn seq_id() -> Id {
    Id::new("canvas_rain_seq")
}
fn start_id() -> Id {
    Id::new("canvas_rain_start")
}

/// A small integer hash, the same every frame for the same input.
fn hash(a: u32, b: u32) -> u32 {
    let mut x = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77);
    x ^= x >> 15;
    x = x.wrapping_mul(0xC2B2_AE3D);
    x ^= x >> 13;
    x
}

fn unit(a: u32, b: u32) -> f32 {
    (hash(a, b) % 10_000) as f32 / 10_000.0
}

fn glyph(a: u32, b: u32) -> char {
    GLYPHS[hash(a, b) as usize % GLYPHS.len()] as char
}

/// Steps the key sequence: how many of its keys are now typed in a row.
pub(crate) fn advance(at: usize, key: Key) -> usize {
    if SEQUENCE[at] == key {
        at + 1
    } else if key == SEQUENCE[0] {
        // Up, Up, Up ... keeps the last two.
        if at >= 2 && SEQUENCE[..at].iter().all(|k| *k == Key::ArrowUp) {
            at
        } else {
            1
        }
    } else {
        0
    }
}

/// Listens for the sequence (when `listen`) and paints the running
/// animation over `canvas`.
pub(crate) fn tick(ui: &Ui, canvas: Rect, listen: bool) {
    let ctx = ui.ctx();
    let now = ui.input(|i| i.time);
    let running = ctx.data(|d| d.get_temp::<f64>(start_id()));
    let (keys, clicked) = ui.input(|i| {
        let keys: Vec<Key> = i
            .events
            .iter()
            .filter_map(|e| match e {
                egui::Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    ..
                } => Some(*key),
                _ => None,
            })
            .collect();
        (keys, i.pointer.any_pressed())
    });
    if let Some(start) = running {
        let t = now - start;
        if t >= END || ((!keys.is_empty() || clicked) && t > 0.3) {
            ctx.data_mut(|d| d.remove::<f64>(start_id()));
            ctx.request_repaint();
            return;
        }
        let painter = ctx
            .layer_painter(LayerId::new(Order::Foreground, Id::new("canvas_rain")))
            .with_clip_rect(canvas);
        paint(&painter, canvas, t as f32);
        ctx.request_repaint();
        return;
    }
    if !listen || keys.is_empty() {
        return;
    }
    let mut at = ctx.data(|d| d.get_temp::<usize>(seq_id())).unwrap_or(0);
    for k in keys {
        at = advance(at, k);
        if at == SEQUENCE.len() {
            ctx.data_mut(|d| {
                d.insert_temp(start_id(), now);
                d.insert_temp(seq_id(), 0usize);
            });
            ctx.request_repaint();
            return;
        }
    }
    ctx.data_mut(|d| d.insert_temp(seq_id(), at));
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn green(level: f32, alpha: f32) -> Color32 {
    let l = level.clamp(0.0, 1.0);
    let a = (alpha.clamp(0.0, 1.0) * 255.0) as u8;
    let g = (90.0 + 165.0 * l) as u8;
    let rb = if l > 0.92 { (200.0 * (l - 0.92) / 0.08) as u8 } else { 20 };
    Color32::from_rgba_unmultiplied(rb, g, rb, a)
}

fn paint(painter: &egui::Painter, canvas: Rect, t: f32) {
    let fade_in = smooth(0.0, 0.5, t);
    let fade_out = 1.0 - smooth(FALL_TO as f32, END as f32, t);
    let shown = fade_in * fade_out;
    painter.rect_filled(
        canvas,
        0.0,
        Color32::from_rgba_unmultiplied(0, 8, 0, (225.0 * shown) as u8),
    );

    // The rain: columns of falling characters with a bright head.
    let cell = 16.0_f32;
    let font = FontId::monospace(cell * 0.9);
    let cols = (canvas.width() / cell).ceil() as u32 + 1;
    let rows = canvas.height() / cell;
    let trail = 18.0_f32;
    // New drops stop starting once the text is held; those falling finish.
    let rain_alpha = shown * (1.0 - 0.55 * smooth(SETTLE_TO as f32, HOLD_TO as f32, t));
    for c in 0..cols {
        let speed = 14.0 + 16.0 * unit(c, 1); // rows a second
        let delay = unit(c, 2) * 1.2;
        let period = (rows + trail) / speed + 0.4 + unit(c, 3) * 1.5;
        let x = canvas.left() + c as f32 * cell + cell * 0.5;
        let local = t - delay;
        if local < 0.0 {
            continue;
        }
        let lap = (local / period).floor();
        let head = (local - lap * period) * speed;
        let flicker = (t * 9.0) as u32;
        for k in 0..trail as u32 {
            let row = head - k as f32;
            if row < -1.0 || row > rows + 1.0 {
                continue;
            }
            let r = row.floor();
            let level = if k == 0 { 1.0 } else { 0.8 - 0.75 * (k as f32 / trail) };
            let ch = glyph(c * 7919 + r as u32, flicker / (1 + k % 3));
            painter.text(
                Pos2::new(x, canvas.top() + r * cell + cell * 0.5),
                Align2::CENTER_CENTER,
                ch,
                font.clone(),
                green(level, rain_alpha * (1.0 - k as f32 / trail).powf(0.6)),
            );
        }
    }

    // The text: each letter settles from a falling character, holds, then
    // drops away below the canvas.
    let longest = LINES.iter().map(|l| l.len()).max().unwrap_or(1) as f32;
    let big = (canvas.width() * 0.8 / longest).clamp(14.0, 64.0).min(canvas.height() * 0.22);
    let big_font = FontId::monospace(big);
    let gap = big * 1.35;
    let top = canvas.center().y - gap * (LINES.len() as f32 - 1.0) * 0.5;
    for (li, line) in LINES.iter().enumerate() {
        let n = line.chars().count() as f32;
        let y_rest = top + li as f32 * gap;
        for (ci, ch) in line.chars().enumerate() {
            if ch == ' ' {
                continue;
            }
            let id = (li * 64 + ci) as u32;
            let x = canvas.center().x + (ci as f32 - (n - 1.0) * 0.5) * big * 0.78;
            let land = SETTLE_FROM as f32
                + unit(id, 11) * (SETTLE_TO - SETTLE_FROM - 0.8) as f32;
            let drop = 0.8; // seconds from the top to its place
            let leave = HOLD_TO as f32 + unit(id, 12) * 0.9;
            let (y, settled, alpha) = if t < land - drop {
                continue;
            } else if t < land {
                let f = (t - (land - drop)) / drop;
                (canvas.top() + (y_rest - canvas.top()) * f * f.sqrt(), false, f.sqrt())
            } else if t < leave {
                (y_rest, true, 1.0)
            } else {
                let f = t - leave;
                (y_rest + 0.5 * 2200.0 * f * f, false, 1.0)
            };
            let flash = 1.0 - smooth(land, land + 0.35, t);
            let shown_ch = if settled || t >= leave {
                ch
            } else {
                glyph(id, (t * 14.0) as u32)
            };
            let pos = Pos2::new(x, y);
            if settled {
                // A soft glow behind the settled letter.
                painter.text(
                    pos,
                    Align2::CENTER_CENTER,
                    shown_ch,
                    FontId::monospace(big * 1.08),
                    green(0.6, 0.35 * fade_out),
                );
            }
            painter.text(
                pos,
                Align2::CENTER_CENTER,
                shown_ch,
                big_font.clone(),
                green(if settled { 0.9 + 0.1 * flash } else { 1.0 }, alpha * fade_out),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(keys: &[Key]) -> bool {
        let mut at = 0;
        for k in keys {
            at = advance(at, *k);
            if at == SEQUENCE.len() {
                return true;
            }
        }
        false
    }

    #[test]
    fn sequence_starts_only_when_complete() {
        assert!(run(&SEQUENCE));
        assert!(!run(&SEQUENCE[..9]));
        let mut extra = vec![Key::ArrowUp];
        extra.extend_from_slice(&SEQUENCE);
        assert!(run(&extra));
        let mut noise = vec![Key::X, Key::ArrowDown];
        noise.extend_from_slice(&SEQUENCE);
        assert!(run(&noise));
        let mut broken = SEQUENCE.to_vec();
        broken[4] = Key::ArrowRight;
        assert!(!run(&broken));
    }
}
