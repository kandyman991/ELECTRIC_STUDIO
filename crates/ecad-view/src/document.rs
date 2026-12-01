//! Documentation pages (M14) drawn in the project's frame: a heading, a table with its header
//! repeated on every sheet, the notes, and the continuation references, through the same
//! drawing (and so the same PDF, DXF, DWG, PNG and screen output) as every other page.
//!
//! What is drawn is the stored content (with a person's cell overrides): the generator, not
//! the renderer, decides what a page says, so a page prints the same until it is regenerated,
//! and an issued copy never depends on the renderer that hands it out later.

use crate::{Result, add_line, add_text, justified, on};
use cadcraft_doc::color::Color;
use cadcraft_doc::{Common, Drawing, HAlign, Text, VAlign};
use ecad_model::documentation::{DocKey, DocPage, HEADING_HEIGHT, MARGIN, ROW_HEIGHT};
use ecad_model::sheet::{COLUMN_BAND, TITLE_BLOCK_HEIGHT};
use ecad_model::{PageId, Point, Project};

pub(crate) const LAYER_DOCUMENT: &str = "DOCUMENT";

/// Text that fits its cell: shrunk to the width, never wrapped or cut.
fn fitted(at: Point, height: f64, value: &str, width: f64, align: HAlign) -> Text {
    let fit = width / (value.chars().count().max(1) as f64 * 0.85);
    justified(at, height.min(fit).max(0.6), value, align, VAlign::Middle)
}

pub(crate) fn draw(d: &mut Drawing, project: &Project, page: PageId, doc: &DocPage) -> Result<()> {
    let lines = Common { color: Color::from_aci(8), ..on(LAYER_DOCUMENT) };
    let words = on(LAYER_DOCUMENT);
    let (lo, hi) = project.sheet.frame();
    let left = lo.x + MARGIN;
    let right = hi.x - MARGIN;
    let top = hi.y - COLUMN_BAND - MARGIN;
    let content = &doc.generated;

    // Heading.
    let heading = if content.heading.is_empty() { &content.title } else { &content.heading };
    add_text(
        d,
        &words,
        fitted(Point::new(left, top - HEADING_HEIGHT / 2.0), 6.0, heading, right - left, HAlign::Left),
    )?;

    // Columns, by relative width.
    let total: f64 = content.columns.iter().map(|c| c.width.max(0.1)).sum::<f64>().max(0.1);
    let mut edges = vec![left];
    for c in &content.columns {
        let last = edges.last().copied().unwrap_or(left);
        edges.push(last + (right - left) * c.width.max(0.1) / total);
    }
    let table_top = top - HEADING_HEIGHT;
    let rows = content.rows.len();
    let table_bottom = table_top - ROW_HEIGHT * (rows as f64 + 1.0);
    if !content.columns.is_empty() {
        // Header row, repeated on every sheet of the document.
        add_line(d, &lines, Point::new(left, table_top), Point::new(right, table_top))?;
        add_line(d, &lines, Point::new(left, table_top - ROW_HEIGHT), Point::new(right, table_top - ROW_HEIGHT))?;
        for (i, c) in content.columns.iter().enumerate() {
            let w = edges[i + 1] - edges[i];
            let at = Point::new(edges[i] + 1.0, table_top - ROW_HEIGHT / 2.0);
            add_text(d, &words, fitted(at, 2.5, &c.label, w - 2.0, HAlign::Left))?;
        }
        for (r, row) in content.rows.iter().enumerate() {
            let y = table_top - ROW_HEIGHT * (r as f64 + 1.0);
            for (i, c) in content.columns.iter().enumerate() {
                let value = doc.shown(&row.key, &c.key).unwrap_or_default();
                if value.is_empty() {
                    continue;
                }
                let w = edges[i + 1] - edges[i];
                let at = Point::new(edges[i] + 1.0, y - ROW_HEIGHT / 2.0);
                add_text(d, &words, fitted(at, 2.2, &value, w - 2.0, HAlign::Left))?;
            }
            add_line(d, &lines, Point::new(left, y - ROW_HEIGHT), Point::new(right, y - ROW_HEIGHT))?;
        }
        for &x in &edges {
            add_line(d, &lines, Point::new(x, table_top), Point::new(x, table_bottom))?;
        }
    }

    // Notes, then the continuation references, resolved to today's page numbers.
    let mut notes: Vec<String> = content.notes.clone();
    if content.sheets > 1 {
        let sheet = doc.key.sheet;
        notes.push(format!("{} {sheet} {} {}", project.doc_label("Sheet"), project.doc_label("of"), content.sheets));
        let name_of = |n: u32| {
            let key = DocKey { sheet: n, ..doc.key.clone() };
            project
                .documentation
                .page_of(&key)
                .and_then(|p| project.pages.get(&p))
                .map_or_else(|| "?".to_owned(), |p| p.name.clone())
        };
        if sheet > 1 {
            notes.push(format!("{} {}", project.doc_label("Continued from page"), name_of(sheet - 1)));
        }
        if sheet < content.sheets {
            notes.push(format!("{} {}", project.doc_label("Continued on page"), name_of(sheet + 1)));
        }
    }
    let floor = lo.y + TITLE_BLOCK_HEIGHT + MARGIN;
    let mut y = (table_bottom - ROW_HEIGHT).max(floor + ROW_HEIGHT * notes.len() as f64);
    for n in &notes {
        add_text(d, &words, fitted(Point::new(left, y), 2.2, n, right - left, HAlign::Left))?;
        y -= ROW_HEIGHT * 0.8;
    }
    let _ = page;
    Ok(())
}
