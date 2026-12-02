//! Product lists from manufacturers and spreadsheets (M9; the reading part of draft #32,
//! reconciled): CSV and Excel `.xlsx`/`.xlsm` into neutral [`Candidate`]s for an import plan.
//!
//! - Columns are found by their titles in English, Italian, German or French (`Order number`,
//!   `Codice articolo`, `Bestellnummer`, `Référence`, `Corrente nominale`...), or named by the
//!   import profile's map. The header needn't be the first row: a price list's title rows above
//!   it are skipped. A workbook's sheet is chosen by the profile or found.
//! - Each value keeps its row; known technical values are typed with units, the raw text kept;
//!   values that can't be read stay as written and are flagged; columns nothing maps are kept
//!   as unknown properties under their own titles (unless the profile drops them).
//! - Nothing here gives ids or decides identity: [`ecad_model::catalogue::plan_import`] does.
//! - A blank cell is absent, never a request to erase.
//! - Excel cells are read as their stored (cached) values: no formula is evaluated, no macro
//!   run, no external link followed. A number in an identifier column is noted (leading zeros
//!   and precision may already be lost in the file).
//!
//! Workbooks are admitted first ([`admit_workbook`]: actual unpacked sizes, entries, XML
//! without DTDs, sheet dimensions) and parsed in the worker process when one is set
//! ([`crate::worker`]). Legacy binary formats (`.xls`, `.xlsb`) and `.ods` are refused: save as
//! `.xlsx` or `.csv`.

use crate::csv;
use ecad_model::catalogue::{Candidate, ImportProfile, Parsed, Rejected, Target, normalise_title};
use ecad_model::product::{Decimal, Mounting, ProductKind, SPECS, Spec, parse_spec, spec_def};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Largest list read: a full manufacturer price list with technical data.
pub const MAX_FILE: usize = 64 << 20;
/// What a workbook may unpack to, in all and per entry.
pub const MAX_UNPACKED: u64 = 256 << 20;
pub const MAX_ENTRY: u64 = 128 << 20;
pub const MAX_ROWS: usize = 200_000;
pub const MAX_COLUMNS: usize = 1000;
pub const MAX_CELLS: usize = 5_000_000;
/// How far down a header row is looked for.
pub const HEADER_SEARCH: usize = 30;

pub const WORKBOOK: crate::zipsafe::Limits = crate::zipsafe::Limits {
    max_file: MAX_FILE,
    max_entries: 4096,
    max_entry: MAX_ENTRY,
    max_total: MAX_UNPACKED,
    max_ratio: 250,
};

/// One cell as read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    pub text: String,
    /// Stored as a number (Excel).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub numeric: bool,
    /// An error value (`#N/A`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub error: bool,
}

impl Cell {
    pub fn text(t: &str) -> Cell {
        Cell { text: t.to_owned(), ..Cell::default() }
    }
}

/// One worksheet (or a CSV file) as rows of cells, with the row numbers the source shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sheet {
    pub name: String,
    pub rows: Vec<(usize, Vec<Cell>)>,
}

/// Column titles that mean a product field or a control column, normalised.
fn titles(key: &str) -> &'static [&'static str] {
    match key {
        "number" => &[
            "part number",
            "number",
            "order number",
            "order no",
            "order code",
            "ordering code",
            "article",
            "article number",
            "article no",
            "part",
            "part no",
            "product number",
            "product code",
            "catalogue number",
            "catalog number",
            "cat no",
            "codice articolo",
            "codice prodotto",
            "codice costruttore",
            "cod articolo",
            "articolo",
            "riferimento",
            "bestellnummer",
            "bestell nr",
            "best nr",
            "artikelnummer",
            "artikel nr",
            "référence",
            "reference",
            "référence commerciale",
        ],
        "manufacturer" => &[
            "manufacturer",
            "maker",
            "brand",
            "vendor",
            "supplier",
            "costruttore",
            "produttore",
            "marca",
            "fornitore",
            "hersteller",
            "marke",
            "fabricant",
            "marque",
        ],
        "description" => &[
            "description",
            "desc",
            "text",
            "name",
            "short description",
            "product description",
            "designation",
            "descrizione",
            "descrizione articolo",
            "beschreibung",
            "bezeichnung",
            "kurzbeschreibung",
            "artikelbezeichnung",
            "désignation",
            "libellé",
        ],
        "code" => &[
            "code",
            "internal code",
            "article code",
            "item code",
            "our code",
            "codice",
            "codice interno",
            "nostro codice",
            "interne nummer",
        ],
        "contacts" => &["contacts", "contact blocks", "auxiliary contacts", "contatti", "kontakte"],
        "width" => &["width", "width mm", "larghezza", "larghezza mm", "breite", "breite mm", "largeur"],
        "height" => &["height", "height mm", "altezza", "altezza mm", "höhe", "höhe mm", "hauteur"],
        "depth" => {
            &["depth", "depth mm", "profondita", "profondità", "profondità mm", "tiefe", "tiefe mm", "profondeur"]
        }
        "size" => &["size", "dimensions", "dimensioni", "abmessungen", "maße"],
        "class" => &[
            "class",
            "classification",
            "etim class",
            "etim",
            "eclass",
            "ecl@ss",
            "classe",
            "classe etim",
            "klasse",
            "etim klasse",
            "product class",
        ],
        "kind" => &["kind", "product kind", "tipo prodotto"],
        "mounting" => &["mounting", "montaggio", "befestigung", "montage"],
        "mechanical" => &["mechanical", "meccanico", "mechanisch"],
        "safety" => &["safety", "safety component", "sicurezza", "sicherheit"],
        "source key" => &["article id", "item id", "id articolo", "artikel id", "source key"],
        "old number" => {
            &["old number", "previous number", "replaces number", "vecchio codice", "alte nummer", "ancienne référence"]
        }
        "order alias" => &["ean", "gtin", "ean code", "codice ean"],
        _ => &[],
    }
}

/// What a column of `title` means: the profile's map first, then the titles recognised.
fn target_of(title: &str, profile: &ImportProfile) -> Option<Target> {
    let t = normalise_title(title);
    if t.is_empty() {
        return None;
    }
    if let Some(target) = profile.map.get(&t) {
        return Some(target.clone());
    }
    let mapped = |target: &Target| profile.map.values().any(|v| v == target);
    for f in ecad_model::catalogue::FIELDS {
        let target = Target::Field(f.to_owned());
        if !mapped(&target) && titles(f).contains(&t.as_str()) {
            return Some(target);
        }
    }
    for (key, target) in
        [("source key", Target::SourceKey), ("old number", Target::OldNumber), ("order alias", Target::OrderNumber)]
    {
        if !mapped(&target) && titles(key).contains(&t.as_str()) {
            return Some(target);
        }
    }
    for d in SPECS {
        let target = Target::Spec(d.key.to_owned());
        if !mapped(&target) && d.titles.contains(&t.as_str()) {
            return Some(target);
        }
    }
    None
}

struct Header {
    at: usize,
    targets: Vec<Option<Target>>,
}

fn find_header(rows: &[(usize, Vec<Cell>)], profile: &ImportProfile) -> Result<Header, String> {
    let candidates: Vec<usize> = match profile.header_row {
        Some(n) => vec![
            rows.iter().position(|(line, _)| *line == n).ok_or_else(|| format!("row {n} is empty or past the end"))?,
        ],
        None => (0..rows.len().min(HEADER_SEARCH)).collect(),
    };
    let number = Target::Field("number".into());
    let code = Target::Field("code".into());
    // A list with a code column but no order-number column (an Italian price list's `Codice`) is
    // the manufacturer's own list: its code is the order number, unless the map says otherwise.
    let code_is_number = !profile.map.values().any(|t| *t == number || *t == code);
    let needs_number = profile.kind.is_commercial();
    for i in candidates {
        let mut targets: Vec<Option<Target>> = rows[i].1.iter().map(|c| target_of(&c.text, profile)).collect();
        if code_is_number
            && !targets.contains(&Some(number.clone()))
            && let Some(c) = targets.iter().position(|t| *t == Some(code.clone()))
        {
            targets[c] = Some(number.clone());
        }
        let has_identity = targets.contains(&Some(number.clone()))
            || (!needs_number
                && (targets.contains(&Some(code.clone()))
                    || targets.contains(&Some(Target::Field("description".into())))));
        if has_identity {
            // Each target from its first column only; a second `Description` is unknown data.
            let mut seen = Vec::new();
            let targets = targets
                .into_iter()
                .map(|t| match t {
                    Some(t) if t != Target::Ignore && seen.contains(&t) => None,
                    Some(t) => {
                        seen.push(t.clone());
                        Some(t)
                    }
                    None => None,
                })
                .collect();
            return Ok(Header { at: i, targets });
        }
    }
    let place = match profile.header_row {
        Some(n) => format!("in row {n}"),
        None => format!("in the first {HEADER_SEARCH} rows"),
    };
    Err(format!(
        "no order-number column (a title like `Order number`, `Codice articolo` or `Bestellnummer`) {place}; map one with --map \"<title>=number\""
    ))
}

/// A size in mm: `45`, `45 mm`, `73,5`, `4,5 cm`.
fn size(text: &str, decimal: Decimal) -> Result<f64, String> {
    let def = ecad_model::product::SpecDef { key: "size", unit: "mm", titles: &[] };
    match parse_spec(&def, text, decimal) {
        Some(ecad_model::product::SpecValue::Quantity { value, .. }) if value > 0.0 => Ok(value),
        _ => Err(format!("`{}` isn't a size in mm", text.trim())),
    }
}

fn flag(text: &str) -> Option<bool> {
    match text.trim().to_lowercase().as_str() {
        "yes" | "y" | "true" | "1" | "x" | "si" | "sì" | "ja" | "oui" => Some(true),
        "no" | "n" | "false" | "0" | "nein" | "non" => Some(false),
        _ => None,
    }
}

/// Rows into candidates with `profile`.
pub fn from_rows(
    rows: &[(usize, Vec<Cell>)],
    profile: &ImportProfile,
    sheet: Option<String>,
    notes: Vec<String>,
) -> Result<Parsed, String> {
    if rows.is_empty() {
        return Err("the list is empty".into());
    }
    let header = find_header(rows, profile)?;
    let titles = &rows[header.at].1;
    if titles.len() > MAX_COLUMNS {
        return Err(format!("over {MAX_COLUMNS} columns"));
    }
    let mut columns = Vec::new();
    let mut unknown: Vec<(usize, String)> = Vec::new();
    for (i, cell) in titles.iter().enumerate() {
        let title = cell.text.trim().to_owned();
        if title.is_empty() {
            continue;
        }
        let what = match header.targets.get(i).cloned().flatten() {
            Some(Target::Field(f)) => f,
            Some(Target::Spec(k)) => format!("spec:{k}"),
            Some(Target::SourceKey) => "source key".into(),
            Some(Target::OldNumber) => "old number".into(),
            Some(Target::OrderNumber) => "order number alias".into(),
            Some(Target::Ignore) => "ignored".into(),
            None if profile.drop_unknown => "ignored".into(),
            None => {
                let mut name = title.clone();
                let mut n = 2;
                while unknown.iter().any(|(_, u)| u.eq_ignore_ascii_case(&name)) {
                    name = format!("{title} ({n})");
                    n += 1;
                }
                unknown.push((i, name));
                "unknown (kept)".into()
            }
        };
        columns.push((title, what));
    }
    let mut parsed = Parsed { columns, sheet, header_row: rows[header.at].0, notes, ..Parsed::default() };
    for (line, r) in &rows[header.at + 1..] {
        parsed.rows_read += 1;
        match row(*line, r, &header, &unknown, profile) {
            Ok(None) => {}
            Ok(Some(c)) => parsed.candidates.push(c),
            Err(why) => parsed.rejected.push(Rejected { row: *line, why }),
        }
    }
    Ok(parsed)
}

fn row(
    line: usize,
    r: &[Cell],
    header: &Header,
    unknown: &[(usize, String)],
    profile: &ImportProfile,
) -> Result<Option<Candidate>, String> {
    let mut c = Candidate { row: line, ..Candidate::default() };
    let decimal = profile.decimal;
    let mut anything = false;
    let mut specs: Vec<Spec> = Vec::new();
    for (i, target) in header.targets.iter().enumerate() {
        let Some(target) = target else { continue };
        let Some(cell) = r.get(i) else { continue };
        let text = cell.text.trim();
        if text.is_empty() || *target == Target::Ignore {
            continue;
        }
        anything = true;
        if cell.error {
            c.unparsed.push(format!("an error cell `{text}`, left out"));
            continue;
        }
        let identifier = matches!(target, Target::SourceKey | Target::OldNumber | Target::OrderNumber)
            || matches!(target, Target::Field(f) if f == "number" || f == "code");
        if identifier && cell.numeric {
            c.notes.push(format!("`{text}` read from a numeric cell: check for lost leading zeros or digits"));
        }
        match target {
            Target::SourceKey => c.source_key = text.to_owned(),
            Target::OldNumber => {
                c.old_numbers.extend(text.split([',', ';']).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned))
            }
            Target::OrderNumber => c.order_numbers.push(text.to_owned()),
            Target::Ignore => {}
            Target::Spec(key) => {
                let def = spec_def(key).ok_or_else(|| format!("unknown technical value `{key}` in the profile"))?;
                let value = parse_spec(def, text, decimal);
                if value.is_none() {
                    c.unparsed.push(format!("{key}: `{text}` kept as written"));
                }
                specs.push(Spec { name: key.clone(), unknown: false, raw: text.to_owned(), value });
            }
            Target::Field(f) => match f.as_str() {
                "manufacturer" => c.manufacturer = text.to_owned(),
                "number" | "description" | "code" | "class" => {
                    c.fields.insert(f.clone(), json!(text));
                }
                "contacts" => {
                    let blocks = ecad_model::parts::parse_blocks(text)
                        .map_err(|bad| format!("`{bad}` isn't a contact block (write 13-14, 21-22 or 11-12-14)"))?;
                    c.fields.insert("contacts".into(), json!(blocks));
                }
                "width" | "height" | "depth" => {
                    c.fields.insert(f.clone(), json!(size(text, decimal)?));
                }
                "size" => {
                    let cleaned = text.replace("mm", "").replace(',', ".");
                    let (w, h, d) = ecad_model::parts::parse_size(&cleaned)
                        .map_err(|t| format!("`{t}` isn't a size like 45 x 90 x 75"))?;
                    for (k, v) in [("width", w), ("height", h), ("depth", d)] {
                        if let Some(v) = v {
                            c.fields.entry(k.to_owned()).or_insert(json!(v));
                        }
                    }
                }
                "kind" => {
                    let kind = ProductKind::parse(text)
                        .ok_or_else(|| format!("`{text}` isn't a kind (commercial, generic, custom)"))?;
                    c.fields.insert("kind".into(), json!(kind));
                }
                "mounting" => {
                    if let Some(m) = Mounting::parse(text) {
                        c.fields.insert("mounting".into(), serde_json::to_value(m).unwrap_or(Value::Null));
                    }
                }
                "mechanical" | "safety" => match flag(text) {
                    Some(v) => {
                        c.fields.insert(f.clone(), json!(v));
                    }
                    None => c.unparsed.push(format!("{f}: `{text}` isn't yes or no, left out")),
                },
                other => return Err(format!("unknown field `{other}` in the profile")),
            },
        }
    }
    for (i, name) in unknown {
        if let Some(cell) = r.get(*i)
            && !cell.text.trim().is_empty()
        {
            anything = true;
            specs.push(Spec { name: name.clone(), unknown: true, raw: cell.text.trim().to_owned(), value: None });
        }
    }
    if !anything {
        return Ok(None);
    }
    for s in specs {
        c.fields.insert(format!("spec/{}", s.name), serde_json::to_value(&s).unwrap_or(Value::Null));
    }
    if profile.kind.is_commercial() && c.number().is_empty() {
        return Err("no order number, left out".into());
    }
    Ok(Some(c))
}

/// What kind of file a name is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Csv,
    Workbook,
    Bmecat,
    XChange,
}

pub fn format_of(file_name: &str) -> Result<Format, String> {
    let ext =
        std::path::Path::new(file_name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "csv" | "txt" | "tsv" => Ok(Format::Csv),
        "xlsx" | "xlsm" => Ok(Format::Workbook),
        "xml" => Ok(Format::Bmecat),
        "json" => Ok(Format::XChange),
        "xls" | "xlsb" | "ods" => Err(format!(
            "`.{ext}` files aren't read (binary and other workbook formats stay out of the import path): save it as .xlsx or .csv"
        )),
        _ => {
            Err(format!("`{file_name}`: use a .csv, .txt, .tsv, .xlsx, .xlsm, BMEcat .xml or ETIM xChange .json file"))
        }
    }
}

/// Read a list (`file_name` decides the format) with `profile`.
pub fn read(bytes: &[u8], file_name: &str, profile: &ImportProfile) -> Result<Parsed, String> {
    match format_of(file_name)? {
        format @ (Format::Bmecat | Format::XChange) => {
            if !profile.kind.is_commercial() {
                return Err("manufacturer catalogues require a commercial product import profile".into());
            }
            if !profile.kind.is_commercial() {
                return Err("manufacturer catalogues require a commercial product import profile".into());
            }
            crate::worker::read_catalogue(bytes, format, None)
        }
        Format::Csv => {
            let (text, notes) = csv::decode(bytes, &csv::LIMITS).map_err(|e| e.to_string())?;
            let rows = csv::records(&text, csv::detect_separator(&text), &csv::LIMITS).map_err(|e| e.to_string())?;
            let rows: Vec<(usize, Vec<Cell>)> =
                rows.into_iter().map(|(l, r)| (l, r.iter().map(|t| Cell::text(t)).collect())).collect();
            from_rows(&rows, profile, None, notes)
        }
        Format::Workbook => {
            let notes = precheck_workbook(bytes)?;
            let sheets = crate::worker::read_workbook(bytes)?;
            let wanted: Vec<&Sheet> = match &profile.sheet {
                Some(s) => {
                    let names: Vec<&str> = sheets.iter().map(|x| x.name.as_str()).collect();
                    vec![
                        sheets
                            .iter()
                            .find(|x| x.name.trim().eq_ignore_ascii_case(s.trim()))
                            .ok_or_else(|| format!("no sheet `{s}` (the sheets are: {})", names.join(", ")))?,
                    ]
                }
                None => sheets.iter().collect(),
            };
            let mut first_error = None;
            for sheet in wanted {
                match from_rows(&sheet.rows, profile, Some(sheet.name.clone()), notes.clone()) {
                    Ok(p) => return Ok(p),
                    Err(e) if profile.sheet.is_none() => {
                        first_error.get_or_insert(e);
                    }
                    Err(e) => return Err(e),
                }
            }
            Err(first_error.unwrap_or_else(|| "the workbook has no sheets".into()))
        }
    }
}

/// The highest row and column a worksheet's XML names (cell references and `dimension`), and
/// how many cells it declares.
fn sheet_extent(xml: &[u8]) -> (u64, u64, u64) {
    let (mut rows, mut cols, mut cells) = (0u64, 0u64, 0u64);
    let mut i = 0;
    while i + 3 < xml.len() {
        if xml[i] == b'<' && xml[i + 1] == b'c' && (xml[i + 2] == b' ' || xml[i + 2] == b'>' || xml[i + 2] == b'/') {
            cells += 1;
        }
        // ` r="A12"`, ` ref="A1:XFD1048576"`
        let is_ref = xml[i] == b' ' && xml[i + 1] == b'r' && (xml[i + 2] == b'=' || xml[i + 2..].starts_with(b"ef="));
        if is_ref {
            let start = i + if xml[i + 2] == b'=' { 4 } else { 6 };
            let end = xml[start.min(xml.len())..].iter().position(|b| *b == b'"').map_or(start, |p| start + p);
            for part in xml[start.min(end)..end].split(|b| *b == b':') {
                let letters = part.iter().take_while(|b| b.is_ascii_alphabetic()).count();
                let col = part[..letters].iter().fold(0u64, |n, b| {
                    n.saturating_mul(26).saturating_add(u64::from(b.to_ascii_uppercase() - b'A' + 1))
                });
                let row = part[letters..]
                    .iter()
                    .take_while(|b| b.is_ascii_digit())
                    .fold(0u64, |n, b| n.saturating_mul(10).saturating_add(u64::from(b - b'0')));
                cols = cols.max(col);
                rows = rows.max(row);
            }
            i = end;
        }
        i += 1;
    }
    (rows, cols, cells)
}

/// Admit a workbook before any parser reads it: a real ZIP within the unpacked limits, no
/// DTDs or entities in its XML, every sheet within the row, column and cell bounds (a sparse
/// sheet naming a far-away cell is refused before anything allocates for it). Returns notes
/// (macros and external links present: ignored, never run or followed).
pub fn admit_workbook(bytes: &[u8]) -> Result<Vec<String>, String> {
    if bytes.starts_with(&[0xd0, 0xcf, 0x11, 0xe0]) {
        return Err("a legacy binary workbook (.xls): save it as .xlsx or .csv".into());
    }
    let archive = crate::zipsafe::admit(bytes, &WORKBOOK)?;
    let mut notes = Vec::new();
    let mut cells = 0u64;
    for (name, data) in &archive.entries {
        let lower = name.to_lowercase();
        if lower.starts_with("xl/worksheets/") && lower.ends_with(".xml") {
            let (rows, cols, n) = sheet_extent(data);
            if rows > (MAX_ROWS + HEADER_SEARCH) as u64 {
                return Err(format!("`{name}` reaches row {rows}: over {MAX_ROWS} rows"));
            }
            if cols > MAX_COLUMNS as u64 {
                return Err(format!("`{name}` reaches column {cols}: over {MAX_COLUMNS} columns"));
            }
            cells += n;
        }
        if lower.ends_with("vbaproject.bin") {
            notes.push("the workbook has macros: ignored, never run".into());
        }
        if lower.starts_with("xl/externallinks/") {
            notes.push(format!("external link `{name}` ignored, never followed"));
        }
        if lower.ends_with(".bin") && lower.starts_with("xl/worksheets/") {
            return Err("binary worksheets (.xlsb) aren't read: save as .xlsx".into());
        }
    }
    if cells > MAX_CELLS as u64 {
        return Err(format!("over {MAX_CELLS} cells"));
    }
    if archive.get("[Content_Types].xml").is_none() || !archive.entries.iter().any(|(n, _)| n.starts_with("xl/")) {
        return Err("not an Excel workbook".into());
    }
    notes.sort();
    notes.dedup();
    Ok(notes)
}

/// What the parent checks before it hands a workbook to the worker (F04): the archive
/// admitted by streaming ([`crate::zipsafe::scan`]: sizes, names, links, DTDs; nothing kept),
/// the workbook's shape by its entry names. The worker admits it again in full (sheet extents
/// included) before parsing. Returns notes.
pub fn precheck_workbook(bytes: &[u8]) -> Result<Vec<String>, String> {
    if bytes.starts_with(&[0xd0, 0xcf, 0x11, 0xe0]) {
        return Err("a legacy binary workbook (.xls): save it as .xlsx or .csv".into());
    }
    let names = crate::zipsafe::scan(bytes, &WORKBOOK)?;
    let mut notes = Vec::new();
    for name in &names {
        let lower = name.to_lowercase();
        if lower.ends_with("vbaproject.bin") {
            notes.push("the workbook has macros: ignored, never run".into());
        }
        if lower.starts_with("xl/externallinks/") {
            notes.push(format!("external link `{name}` ignored, never followed"));
        }
        if lower.ends_with(".bin") && lower.starts_with("xl/worksheets/") {
            return Err("binary worksheets (.xlsb) aren't read: save as .xlsx".into());
        }
    }
    if !names.iter().any(|n| n == "[Content_Types].xml") || !names.iter().any(|n| n.starts_with("xl/")) {
        return Err("not an Excel workbook".into());
    }
    notes.sort();
    notes.dedup();
    Ok(notes)
}

/// Parse a workbook already admitted, in this process: every sheet's used cells as rows.
pub fn parse_workbook(bytes: &[u8]) -> Result<Vec<Sheet>, String> {
    use calamine::{Data, Reader, Xlsx};
    let mut book: Xlsx<_> = Xlsx::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for name in book.sheet_names() {
        let range = book.worksheet_range(&name).map_err(|e| e.to_string())?;
        if range.height() > MAX_ROWS + HEADER_SEARCH || range.width() > MAX_COLUMNS {
            return Err(format!("sheet `{name}` is over the row or column bounds"));
        }
        let top = range.start().map_or(0, |(r, _)| r as usize);
        let left = range.start().map_or(0, |(_, c)| c as usize);
        let mut rows = Vec::new();
        for (i, r) in range.rows().enumerate() {
            let mut cells = vec![Cell::default(); left];
            for d in r {
                cells.push(match d {
                    Data::Float(f) if f.is_finite() && f.fract() == 0.0 && f.abs() < 1e15 => {
                        Cell { text: format!("{}", *f as i64), numeric: true, error: false }
                    }
                    Data::Float(f) => {
                        let s = format!("{f:.9}");
                        Cell {
                            text: s.trim_end_matches('0').trim_end_matches('.').to_owned(),
                            numeric: true,
                            error: false,
                        }
                    }
                    Data::Int(n) => Cell { text: n.to_string(), numeric: true, error: false },
                    Data::Error(e) => Cell { text: format!("{e:?}"), numeric: false, error: true },
                    other => Cell::text(other.to_string().trim()),
                });
            }
            if cells.iter().any(|c| !c.text.trim().is_empty()) {
                rows.push((top + i + 1, cells));
            }
        }
        out.push(Sheet { name, rows });
    }
    Ok(out)
}

/// A column title map from `title=target` lines (`Codice=number`, `Ie=spec:rated_current`,
/// `Art. ID=source-key`, `Old=old-number`, `EAN=order-number`, `Notes=ignore`).
pub fn parse_map(lines: &[String]) -> Result<BTreeMap<String, Target>, String> {
    let mut out = BTreeMap::new();
    for line in lines {
        let (title, target) = line.rsplit_once('=').ok_or_else(|| format!("`{line}`: write <column title>=<field>"))?;
        let t = target.trim().to_lowercase();
        let target = if let Some(k) = t.strip_prefix("spec:") {
            spec_def(k).ok_or_else(|| format!("`{k}` isn't a known technical value"))?;
            Target::Spec(k.to_owned())
        } else {
            match t.as_str() {
                "source-key" | "source key" | "key" => Target::SourceKey,
                "old-number" | "old number" => Target::OldNumber,
                "order-number" | "alias" => Target::OrderNumber,
                "ignore" | "-" => Target::Ignore,
                f if ecad_model::catalogue::FIELDS.contains(&f) => Target::Field(f.to_owned()),
                other => {
                    let known: Vec<&str> = ecad_model::catalogue::FIELDS.to_vec();
                    return Err(format!(
                        "`{other}`: a field ({}), spec:<key>, source-key, old-number, order-number or ignore",
                        known.join(", ")
                    ));
                }
            }
        };
        out.insert(normalise_title(title), target);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn csv(text: &str, profile: &ImportProfile) -> Parsed {
        read(text.as_bytes(), "list.csv", profile).unwrap()
    }

    fn p() -> ImportProfile {
        ImportProfile { source: "list".into(), ..ImportProfile::default() }
    }

    #[test]
    fn an_italian_price_list_with_title_rows_units_and_unknown_columns() {
        let text = "Listino prezzi 2026;;;;\nValido dal 1 gennaio;;;;\n\
                    Codice articolo;Descrizione;Corrente nominale;Classe ETIM;Prezzo\n\
                    EX-CT-9;Contattore 4 kW;9 A;EC000066;12,50\n\
                    ;Gruppo: relè;;;\n\
                    EX-RL-1;Relè 24 V;circa 6;EC001437;\n";
        let list = csv(text, &ImportProfile { manufacturer: Some("Example".into()), ..p() });
        assert_eq!(list.header_row, 3);
        assert_eq!(list.candidates.len(), 2);
        let k = &list.candidates[0];
        assert_eq!(k.fields["class"], json!("EC000066"));
        assert_eq!(k.fields["spec/rated_current"]["value"]["value"], json!(9.0));
        assert_eq!(k.fields["spec/Prezzo"]["unknown"], json!(true), "unknown columns survive");
        assert_eq!(k.fields["spec/Prezzo"]["raw"], json!("12,50"));
        // The group heading has text but no number: rejected, listed.
        assert_eq!(list.rejected, [Rejected { row: 5, why: "no order number, left out".into() }]);
        // `circa 6` can't be read: kept as written and flagged.
        let r = &list.candidates[1];
        assert_eq!(r.fields["spec/rated_current"]["raw"], json!("circa 6"));
        assert!(r.fields["spec/rated_current"].get("value").is_none());
        assert_eq!(r.unparsed.len(), 1);
    }

    #[test]
    fn mapped_columns_source_keys_and_blank_cells() {
        let text = "Art.;Testo;Id;Prezzo\nA1;Morsetto;77;0,50\nA2;;78;\n";
        assert!(read(text.as_bytes(), "x.csv", &p()).unwrap_err().contains("--map"));
        let map = parse_map(&[
            "Art.=number".into(),
            "testo=description".into(),
            "Id=source-key".into(),
            "Prezzo=ignore".into(),
        ])
        .unwrap();
        let list = csv(text, &ImportProfile { map, ..p() });
        assert_eq!(list.candidates[0].source_key, "77");
        assert_eq!(list.candidates[0].fields["description"], json!("Morsetto"));
        assert!(!list.candidates[1].fields.contains_key("description"), "a blank cell is absent");
        assert!(list.candidates[0].fields.keys().all(|k| !k.contains("Prezzo")));
    }

    #[test]
    fn rows_that_cant_be_read_are_listed_and_the_rest_imports() {
        let text = "number,width,contacts\nA,45,13-14\nB,wide,\nC,,13-15\n";
        let list = csv(text, &p());
        assert_eq!(list.candidates.len(), 1);
        assert_eq!(list.rejected.len(), 2);
        assert!(format_of("x.xls").unwrap_err().contains(".xlsx"));
        assert!(format_of("x.pdf").is_err());
    }

    #[test]
    fn hostile_workbooks_are_refused_before_parsing() {
        use crate::zipsafe::tests::zip_of;
        let types = b"<Types/>";
        // A sparse sheet naming a far-away cell.
        let far = b"<worksheet><dimension ref=\"A1:XFD1048576\"/><sheetData><row r=\"1\"><c r=\"A1\"/></row></sheetData></worksheet>";
        let wb = zip_of(&[("[Content_Types].xml", types), ("xl/worksheets/sheet1.xml", far)], true);
        assert!(admit_workbook(&wb).unwrap_err().contains("row 1048576"));
        let xxe = b"<!DOCTYPE x [<!ENTITY e SYSTEM \"file:///etc/passwd\">]><sst>&e;</sst>";
        let wb = zip_of(&[("[Content_Types].xml", types), ("xl/sharedStrings.xml", xxe)], false);
        assert!(admit_workbook(&wb).unwrap_err().contains("XXE"));
        assert!(admit_workbook(&[0xd0, 0xcf, 0x11, 0xe0, 0, 0]).unwrap_err().contains(".xls"));
        assert!(admit_workbook(b"PK\x03\x04garbage").is_err());
    }

    #[test]
    fn an_excel_list_on_a_later_sheet_with_numbers() {
        let mut book = rust_xlsxwriter::Workbook::new();
        let notes = book.add_worksheet();
        notes.set_name("Notes").unwrap();
        notes.write(0, 0, "Prices without VAT").unwrap();
        let s = book.add_worksheet();
        s.set_name("Articoli").unwrap();
        for (c, t) in ["", "Bestellnummer", "Bezeichnung", "Breite", "Bemessungsstrom"].iter().enumerate() {
            s.write(3, c as u16, *t).unwrap();
        }
        s.write(4, 1, "EX-MCB-C16").unwrap();
        s.write(4, 2, "Leitungsschutzschalter C16").unwrap();
        s.write(4, 3, 17.5).unwrap();
        s.write(4, 4, 16).unwrap();
        s.write(5, 1, 12345).unwrap();
        let bytes = book.save_to_buffer().unwrap();
        let profile = ImportProfile { manufacturer: Some("Example".into()), ..p() };
        let list = read(&bytes, "list.xlsx", &profile).unwrap();
        assert_eq!((list.sheet.as_deref(), list.header_row), (Some("Articoli"), 4));
        let c = &list.candidates[0];
        assert_eq!(c.fields["width"], json!(17.5));
        assert_eq!(c.fields["spec/rated_current"]["value"]["value"], json!(16.0));
        assert_eq!(list.candidates[1].number(), "12345", "a number cell reads without .0");
        assert!(list.candidates[1].notes[0].contains("numeric cell"));
        let wrong = ImportProfile { sheet: Some("Missing".into()), ..p() };
        assert!(read(&bytes, "list.xlsx", &wrong).unwrap_err().contains("Notes, Articoli"));
    }
}
