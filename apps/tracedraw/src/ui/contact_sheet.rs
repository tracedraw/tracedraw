//! File > Import as Contact Sheet (#4977): many files, pictures or
//! drawings, brought in at once and laid out in a grid on the page, each
//! fitted in its cell with its proportions kept, optionally with its file
//! name under it. For contact sheets, catalogues and proof pages.

use crate::app::App;
use crate::i18n::tr;
use crate::ui::dialogs::{ok_cancel, window};
use crate::ui::field::NumField;
use crate::ui::tips::RichTip;
use egui::Context;
use tracedraw_core::document::{Shape, ShapeKind};
use tracedraw_core::geometry::{Point, Rect};
use tracedraw_core::style::Fill;
use tracedraw_core::{Color, Command, TextAlign, TextSpan};

/// The dialog's settings, kept for the next sheet. Lengths in mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContactSheet {
    /// Cells across; the rows follow from the number of files.
    pub columns: u32,
    /// Room between neighbouring cells.
    pub gap: f64,
    /// Room kept clear along the page's edges.
    pub margin: f64,
    /// Each file's name under its picture.
    pub captions: bool,
    /// Size of the names, points.
    pub caption_pt: f64,
}

impl Default for ContactSheet {
    fn default() -> Self {
        ContactSheet {
            columns: 4,
            gap: 5.0,
            margin: 10.0,
            captions: true,
            caption_pt: 8.0,
        }
    }
}

/// Most cells across.
pub const MAX_COLUMNS: u32 = 50;

impl ContactSheet {
    /// For `n` files on a page of bounds `page`: the box each picture is
    /// fitted in and the point its name is centred on (top row first,
    /// left to right; page space has y up).
    pub fn cells(&self, n: usize, page: Rect) -> Vec<(Rect, Point)> {
        if n == 0 {
            return Vec::new();
        }
        let cols = (self.columns.clamp(1, MAX_COLUMNS) as usize).min(n);
        let rows = n.div_ceil(cols);
        let fin = |v: f64| if v.is_finite() { v.max(0.0) } else { 0.0 };
        let (gap, margin) = (fin(self.gap), fin(self.margin));
        let area = Rect::new(
            page.x0 + margin,
            page.y0 + margin,
            (page.x1 - margin).max(page.x0 + margin + 1.0),
            (page.y1 - margin).max(page.y0 + margin + 1.0),
        );
        let w = ((area.width() - gap * (cols - 1) as f64) / cols as f64).max(0.1);
        let h = ((area.height() - gap * (rows - 1) as f64) / rows as f64).max(0.1);
        // A line of the name's size and a little room above it.
        let band = if self.captions {
            (fin(self.caption_pt) * 25.4 / 72.0 * 1.6).min(h * 0.5)
        } else {
            0.0
        };
        (0..n)
            .map(|i| {
                let (row, col) = (i / cols, i % cols);
                let x = area.x0 + col as f64 * (w + gap);
                let top = area.y1 - row as f64 * (h + gap);
                let pic = Rect::new(x, top - h + band, x + w, top);
                // The name's baseline a fifth of the band above the cell's
                // foot.
                let at = Point::new(x + w / 2.0, top - h + band * 0.3);
                (pic, at)
            })
            .collect()
    }
}

/// `path`'s file name without its folders, for the caption.
fn file_name(path: &std::path::Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl App {
    pub fn open_contact_sheet_dialog(&mut self) {
        self.dialog = crate::ui::dialogs::Dialog::ContactSheet(self.last_contact_sheet);
    }

    /// Choose the files, then lay them out with `cs`.
    pub fn pick_contact_sheet_files(&mut self, cs: ContactSheet) {
        crate::files::Dialog::new()
            .add_filter(tr("file.all_importable"), crate::app::IMPORT_EXTENSIONS)
            .add_filter(
                tr("file.images"),
                &[
                    "png", "jpg", "jpeg", "bmp", "gif", "webp", "tif", "tiff", "jxl",
                ],
            )
            .set_title(crate::files::Dialog::command_title("menu.file.import_contact_sheet"))
            .pick_files(self, move |app, paths| {
                app.import_contact_sheet(&cs, paths);
            });
    }

    /// Bring `paths` in on the current page in a grid as `cs` says: the
    /// names first, as one undo step, then each file fitted in its cell,
    /// one after the other as File > Import brings several files. All the
    /// files' objects are selected at the end. The number of files.
    pub fn import_contact_sheet(&mut self, cs: &ContactSheet, paths: Vec<std::path::PathBuf>) -> usize {
        self.last_contact_sheet = *cs;
        let Some(layer) = self.active_layer() else {
            return 0;
        };
        let cells = cs.cells(paths.len(), self.page_rect());
        if cells.is_empty() {
            return 0;
        }
        if cs.captions {
            let pt = cs.caption_pt.clamp(2.0, 72.0);
            let cmds: Vec<Command> = paths
                .iter()
                .zip(&cells)
                .map(|(p, (_, at))| {
                    let mut s = Shape::new(
                        self.engine.new_shape_id(),
                        ShapeKind::Text {
                            spans: vec![TextSpan::new(&file_name(p), self.text_font.clone(), pt)],
                            origin: *at,
                            frame: None,
                            align: TextAlign::Center,
                            para: Default::default(),
                            on_path: None,
                        },
                    );
                    s.fill = Fill::Solid(Color::BLACK);
                    s.stroke = None;
                    Command::AddShape { layer, shape: s }
                })
                .collect();
            if let Err(e) = self.engine.run_batch("Import as Contact Sheet", &cmds) {
                self.status = e.to_string();
            }
        }
        let n = paths.len();
        self.import_cells = cells.into_iter().map(|(r, _)| r).collect();
        self.import_picked_many(paths);
        n
    }
}

pub fn dialog(app: &mut App, ctx: &Context, st: &mut ContactSheet, close: &mut bool) {
    let units = app.units;
    window(ctx, tr("contact_sheet.title")).show(ctx, |ui| {
        ui.set_width(300.0);
        let length = |ui: &mut egui::Ui, v: &mut f64, key: &str| {
            let mut u = units.from_mm(*v);
            if ui
                .add(
                    NumField::new(&mut u)
                        .range(0.0..=units.from_mm(1000.0))
                        .speed(0.2)
                        .suffix(format!(" {}", units.short())),
                )
                .rich_tip(crate::ui::tips::keyed(key))
                .changed()
            {
                *v = units.to_mm(u);
            }
        };
        egui::Grid::new("contact_sheet").num_columns(2).show(ui, |ui| {
            ui.label(tr("contact_sheet.columns"));
            let mut n = f64::from(st.columns);
            if ui
                .add(
                    NumField::new(&mut n)
                        .range(1.0..=f64::from(MAX_COLUMNS))
                        .speed(1.0)
                        .max_decimals(0),
                )
                .rich_tip(crate::ui::tips::keyed("contact_sheet.columns"))
                .changed()
            {
                st.columns = n.round().clamp(1.0, f64::from(MAX_COLUMNS)) as u32;
            }
            ui.end_row();
            ui.label(tr("contact_sheet.gap"));
            length(ui, &mut st.gap, "contact_sheet.gap");
            ui.end_row();
            ui.label(tr("contact_sheet.margin"));
            length(ui, &mut st.margin, "contact_sheet.margin");
            ui.end_row();
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut st.captions, tr("contact_sheet.captions"))
                .rich_tip(crate::ui::tips::keyed("contact_sheet.captions"));
            if st.captions {
                ui.add(
                    NumField::new(&mut st.caption_pt)
                        .range(2.0..=72.0)
                        .speed(0.2)
                        .suffix(" pt"),
                )
                .rich_tip(crate::ui::tips::keyed("contact_sheet.caption_size"));
            }
        });
        ui.add_space(4.0);
        ui.weak(tr("contact_sheet.hint"));
        ui.add_space(6.0);
        if ok_cancel(ui, close) {
            let st = *st;
            app.last_contact_sheet = st;
            app.pick_contact_sheet_files(st);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cells_fill_the_page_inside_the_margin_in_reading_order() {
        let cs = ContactSheet {
            columns: 3,
            gap: 10.0,
            margin: 10.0,
            captions: false,
            caption_pt: 8.0,
        };
        let page = Rect::new(0.0, 0.0, 210.0, 297.0);
        let cells = cs.cells(7, page);
        assert_eq!(cells.len(), 7);
        // Three across, three rows: (210 - 20 - 20) / 3 wide.
        let (first, _) = cells[0];
        assert!((first.width() - 170.0 / 3.0).abs() < 1e-9, "{first:?}");
        assert!((first.x0 - 10.0).abs() < 1e-9 && (first.y1 - 287.0).abs() < 1e-9);
        let (third, _) = cells[2];
        assert!((third.x1 - 200.0).abs() < 1e-9, "{third:?}");
        // The fourth starts the second row, under the first.
        let (fourth, _) = cells[3];
        assert!((fourth.x0 - first.x0).abs() < 1e-9 && fourth.y1 < first.y0);
        let (last, _) = cells[6];
        assert!((last.y0 - 10.0).abs() < 1e-9, "{last:?}");
        // Fewer files than columns: as many columns as files.
        let two = cs.cells(2, page);
        assert!((two[1].0.x1 - 200.0).abs() < 1e-9);
        assert!(cs.cells(0, page).is_empty());
    }

    #[test]
    fn captions_take_a_band_under_each_picture() {
        let cs = ContactSheet::default();
        let page = Rect::new(0.0, 0.0, 210.0, 297.0);
        let with = cs.cells(4, page);
        let without = ContactSheet { captions: false, ..cs }.cells(4, page);
        let (pic, at) = with[0];
        let (bare, _) = without[0];
        assert!(pic.height() < bare.height());
        assert!((pic.y1 - bare.y1).abs() < 1e-9);
        assert!(at.y < pic.y0 && at.y > bare.y0, "{at:?} {pic:?}");
        assert!((at.x - pic.center().x).abs() < 1e-9);
    }

    #[test]
    fn a_contact_sheet_brings_every_file_into_its_cell_with_its_name() {
        let dir = std::env::temp_dir().join(format!("tracedraw-contact-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let mut paths = Vec::new();
        for (i, (w, h)) in [(40u32, 20u32), (10, 30), (25, 25)].into_iter().enumerate() {
            let p = dir.join(format!("photo-{i}.png"));
            image::RgbaImage::from_pixel(w, h, image::Rgba([200, 30, 30, 255]))
                .save(&p)
                .expect("png");
            paths.push(p);
        }
        let mut app = App::headless();
        app.settings.formats.import_with_cursor = false;
        let cs = ContactSheet {
            columns: 2,
            ..Default::default()
        };
        let cells = cs.cells(3, app.page_rect());
        assert_eq!(app.import_contact_sheet(&cs, paths), 3);
        for _ in 0..10 {
            app.advance_import_queue();
        }
        assert!(app.import_cells.is_empty());
        // Three names and three pictures; each picture inside its cell.
        let layer = app.active_layer().expect("layer");
        let shapes: Vec<Shape> = app
            .doc()
            .pages
            .iter()
            .flat_map(|p| p.layers.iter())
            .filter(|l| l.id == layer)
            .flat_map(|l| l.shapes.iter().cloned())
            .collect();
        let names: Vec<String> = shapes
            .iter()
            .filter_map(|s| match &s.kind {
                ShapeKind::Text { spans, .. } => Some(spans[0].text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(names, ["photo-0.png", "photo-1.png", "photo-2.png"]);
        assert_eq!(app.selection.len(), 3, "the pictures end up selected");
        for (id, (cell, _)) in app.selection.clone().into_iter().zip(&cells) {
            let b = app.doc().shape_on_page(id).expect("picture").bounds();
            let grown = Rect::new(cell.x0 - 1e-6, cell.y0 - 1e-6, cell.x1 + 1e-6, cell.y1 + 1e-6);
            assert!(grown.union(b) == grown, "{b:?} in {cell:?}");
        }
        assert_eq!(app.last_contact_sheet, cs);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
