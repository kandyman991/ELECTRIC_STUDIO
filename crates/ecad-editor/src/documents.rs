//! The documentation set (M14): every generated page's content, derived from the canonical
//! model through the existing reports, checks, TIA export and S1 change report, then placed
//! and merged by [`ecad_model::documentation::plan`].
//!
//! - [`produce`] builds every document sheet in document order: cover, contents, BOM, one
//!   terminal diagram per strip, cable list, PLC I/O list, symbol legend, engineering change
//!   report and documentation consistency report. Long tables run over several sheets, the
//!   header repeated on each. Contents and consistency depend on the final page set, so they
//!   are computed to a fixed point on a scratch copy.
//! - [`plan`] is the regeneration a person reviews (a change set operation in the registry):
//!   one command batch, one undo step; with unchanged inputs it is empty.
//! - [`status`] says which documents are current, stale, missing or orphaned; [`findings`]
//!   lists documentation inconsistencies; [`release`] is the common release gate with the
//!   documentation rules added through [`ecad_rules::release::Context`]: one policy for the
//!   app, the CLI and issued documents.
//!
//! Generated documents are a projection: nothing here changes a device, terminal, wire,
//! channel, cable or identifier. Translations ([`TranslationKey`]) only change texts.

use ecad_model::documentation::{
    self as doc, Column, Content, DocKey, DocKind, Plan, Produced, Row, Scope, TranslationKey,
};
use ecad_model::{IoKind, Project};
use ecad_project::lifecycle as lc;
use ecad_project::state::{Progress, Quiet};
use ecad_rules::release::{Blocker, Release};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

fn col(project: &Project, key: &str, english: &str, width: f64) -> Column {
    Column { key: key.into(), label: project.doc_label(english), width, pages: false }
}

fn pages_col(project: &Project, key: &str, english: &str, width: f64) -> Column {
    Column { pages: true, ..col(project, key, english, width) }
}

/// Split a table into sheets of [`doc::rows_per_sheet`] rows, the header on each; an empty
/// table is one sheet.
fn paginate(
    project: &Project,
    kind: DocKind,
    scope: &str,
    (title, heading): (String, String),
    columns: Vec<Column>,
    rows: Vec<Row>,
    notes: Vec<String>,
) -> Vec<Produced> {
    let per = doc::rows_per_sheet(&project.sheet);
    let chunks: Vec<Vec<Row>> =
        if rows.is_empty() { vec![Vec::new()] } else { rows.chunks(per).map(<[Row]>::to_vec).collect() };
    let sheets = chunks.len() as u32;
    let second = second_title(project, kind);
    chunks
        .into_iter()
        .enumerate()
        .map(|(i, rows)| {
            let sheet = i as u32 + 1;
            let shown = if sheets > 1 { format!("{title} ({sheet}/{sheets})") } else { title.clone() };
            Produced {
                key: DocKey::new(kind, scope, sheet),
                content: Content {
                    title: shown,
                    subtitle: second.clone(),
                    heading: heading.clone(),
                    columns: columns.clone(),
                    rows,
                    notes: if sheet == sheets { notes.clone() } else { Vec::new() },
                    sheets,
                },
            }
        })
        .collect()
}

/// The page title's second line: the title in the second language, when one is set.
fn second_title(project: &Project, kind: DocKind) -> String {
    let l = &project.documentation.settings.languages;
    if l.secondary.is_empty() {
        return String::new();
    }
    let mut p = project.clone();
    p.documentation.settings.languages.print = ecad_model::documentation::Print::Secondary;
    let t = p.doc_label(kind.title());
    if t == kind.title() && l.secondary != "en" { String::new() } else { t }
}

fn row(key: impl Into<String>, cells: Vec<String>) -> Row {
    Row { key: key.into(), cells }
}

/// Unique row keys: a repeated key gets `#2`, `#3`, in order.
fn unique(rows: Vec<Row>) -> Vec<Row> {
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    rows.into_iter()
        .map(|mut r| {
            let n = seen.entry(r.key.clone()).or_insert(0);
            *n += 1;
            if *n > 1 {
                r.key = format!("{}#{n}", r.key);
            }
            r
        })
        .collect()
}

/// A project without its documentation pages: what the engineering documents describe and the
/// change report compares (a change report never reports itself). The languages and
/// translations stay: they decide how the documents print.
pub fn engineering_only(project: &Project) -> Project {
    let mut p = project.clone();
    for page in project.documentation.pages.keys() {
        p.pages.remove(page);
    }
    p.documentation.pages.clear();
    p.documentation.suppressed.clear();
    p
}

fn cover(project: &Project) -> Vec<Produced> {
    let info = &project.info;
    let latest = info.revisions.last().map(|r| format!("{} {} {}", r.index, r.change, r.date).trim().to_owned());
    let l = &project.documentation.settings.languages;
    let language = if l.secondary.is_empty() { l.primary.clone() } else { format!("{} / {}", l.primary, l.secondary) };
    let pairs = [
        ("project", "Project", project.name.clone()),
        ("plant", "Plant", info.plant.clone()),
        ("customer", "Customer", info.customer.clone()),
        ("code", "Diagram code", info.code.clone()),
        ("designer", "Designer", info.designer.clone()),
        ("date", "Date", info.date.clone()),
        ("revision", "Revision", latest.unwrap_or_default()),
        ("pages", "Pages", project.pages.len().to_string()),
        ("language", "Language", language),
    ];
    let rows = pairs.into_iter().map(|(k, label, v)| row(k, vec![project.doc_label(label), v])).collect();
    let columns = vec![col(project, "field", "Field", 1.0), col(project, "value", "Value", 3.0)];
    paginate(project, DocKind::Cover, "", (project.doc_label("Cover"), project.name.clone()), columns, rows, Vec::new())
}

fn contents(project: &Project) -> Vec<Produced> {
    let rows = project
        .pages_in_order()
        .into_iter()
        .map(|p| {
            let kind = if project.documentation.pages.contains_key(&p.id) {
                "document"
            } else if project.panels.contains_key(&p.id) {
                "layout"
            } else {
                "schematic"
            };
            let title = if p.subtitle.is_empty() {
                p.description.clone()
            } else {
                format!("{} / {}", p.description, p.subtitle)
            };
            row(p.id.0.to_string(), vec![p.name.clone(), title, kind.into()])
        })
        .collect();
    let columns = vec![
        pages_col(project, "page", "Page", 1.0),
        col(project, "description", "Description", 5.0),
        col(project, "kind", "Kind", 1.5),
    ];
    let title = project.doc_label("Table of contents");
    paginate(project, DocKind::Contents, "", (title.clone(), title), columns, rows, Vec::new())
}

fn bom(project: &Project) -> Vec<Produced> {
    let rows: Vec<Row> = ecad_reports::bom(project)
        .into_iter()
        .enumerate()
        .map(|(i, r)| {
            let number = if r.number == ecad_reports::TO_BE_SELECTED {
                project.doc_label("to be selected")
            } else {
                r.number.clone()
            };
            row(
                format!("{}|{}", r.number, r.manufacturer),
                vec![
                    (i + 1).to_string(),
                    r.quantity.to_string(),
                    number,
                    r.manufacturer,
                    r.description,
                    r.code,
                    r.devices.join(", "),
                    r.pages.join(", "),
                ],
            )
        })
        .collect();
    let columns = vec![
        col(project, "item", "Item", 0.6),
        col(project, "quantity", "Quantity", 0.8),
        col(project, "number", "Order number", 2.0),
        col(project, "manufacturer", "Manufacturer", 1.5),
        col(project, "description", "Description", 3.0),
        col(project, "code", "Code", 1.0),
        col(project, "devices", "Devices", 3.0),
        pages_col(project, "pages", "Pages", 1.2),
    ];
    let title = project.doc_label("Bill of materials");
    paginate(project, DocKind::Bom, "", (title.clone(), title), columns, unique(rows), Vec::new())
}

/// One terminal diagram per strip, scoped by the strip's device id (stable across relabelling).
fn terminals(project: &Project) -> Vec<Produced> {
    let rows = ecad_reports::terminal_diagram(project);
    let mut strips: BTreeMap<String, Vec<&ecad_reports::TerminalRow>> = BTreeMap::new();
    for r in &rows {
        strips.entry(r.strip.clone()).or_default().push(r);
    }
    let mut out = Vec::new();
    for (strip, rows) in strips {
        let Some(device) = project.devices.values().find(|d| project.full_designation(d.id) == strip) else {
            continue;
        };
        let scope = device.id.0.to_string();
        let table: Vec<Row> = rows
            .iter()
            .map(|r| {
                row(
                    format!("{}|{}|{}", r.terminal, r.inside_point, r.outside_point),
                    vec![
                        r.terminal.clone(),
                        r.inside.clone(),
                        r.outside.clone(),
                        r.potential.clone(),
                        r.bridge_points.clone(),
                        r.location.clone(),
                    ],
                )
            })
            .collect();
        let columns = vec![
            col(project, "terminal", "Terminal", 0.8),
            col(project, "inside", "Inside", 2.5),
            col(project, "outside", "Outside", 2.5),
            col(project, "potential", "Potential", 1.0),
            col(project, "bridge", "Bridge", 1.2),
            col(project, "drawn", "Drawn at", 1.0),
        ];
        let label = project.doc_label("Terminal strip");
        let described = project.doc_text(TranslationKey::Device(device.id), &device.description);
        let heading =
            if described.is_empty() { format!("{label} {strip}") } else { format!("{label} {strip}: {described}") };
        out.extend(paginate(
            project,
            DocKind::Terminals,
            &scope,
            (format!("{label} {strip}"), heading),
            columns,
            unique(table),
            Vec::new(),
        ));
    }
    out
}

fn cables(project: &Project) -> Vec<Produced> {
    // M15: with a machine layout or an entered length, each cable's lengths on its first row,
    // calculated and entered apart; projects without either keep the M14 columns.
    let lengths =
        !project.cable_routes.is_empty() || project.panels.values().any(|p| p.kind == ecad_model::LayoutKind::Machine);
    let by_tag: BTreeMap<String, ecad_model::layouts::CableLength> =
        project.cable_lengths().into_iter().map(|l| (l.tag.clone(), l)).collect();
    let m = |v: Option<f64>| v.map(|v| format!("{:.2}", v / 1000.0)).unwrap_or_default();
    let mut first = BTreeSet::new();
    let rows: Vec<Row> = ecad_reports::cable_list(project)
        .into_iter()
        .map(|r| {
            let mut cells = vec![
                r.cable.clone(),
                r.kind,
                r.cores.to_string(),
                if r.shielded { "yes".into() } else { String::new() },
                r.core.clone(),
                r.wire.clone(),
                r.from,
                r.to,
            ];
            if lengths {
                match by_tag.get(&r.cable).filter(|_| first.insert(r.cable.clone())) {
                    Some(l) => cells.extend([
                        l.route.map_or_else(|| project.doc_label("unknown"), |t| m(Some(t))),
                        if l.allowance > 0.0 { m(Some(l.allowance)) } else { String::new() },
                        m(l.total),
                        m(l.installed),
                    ]),
                    None => cells.extend([String::new(), String::new(), String::new(), String::new()]),
                }
            }
            row(format!("{}|{}|{}", r.cable, r.core, r.wire), cells)
        })
        .collect();
    let mut columns = vec![
        col(project, "cable", "Cable", 1.0),
        col(project, "type", "Type", 1.6),
        col(project, "cores", "Cores", 0.6),
        col(project, "shielded", "Shielded", 0.7),
        col(project, "core", "Core", 0.6),
        col(project, "wire", "Wire", 0.8),
        col(project, "from", "From", 2.2),
        col(project, "to", "To", 2.2),
    ];
    if lengths {
        columns.extend([
            col(project, "route", "Route m (calculated)", 1.0),
            col(project, "allowance", "Allowance m", 0.8),
            col(project, "total", "Total m", 0.8),
            col(project, "installed", "Installed m (entered)", 0.9),
        ]);
    }
    let title = project.doc_label("Cable list");
    paginate(project, DocKind::Cables, "", (title.clone(), title), columns, unique(rows), Vec::new())
}

fn reserved_addresses(project: &Project) -> BTreeSet<String> {
    project
        .numbering
        .reserved
        .keys()
        .filter_map(|id| match id {
            ecad_model::Identifier::Address { address } => Some(address.clone()),
            _ => None,
        })
        .collect()
}

fn plc_io(project: &Project) -> Vec<Produced> {
    let reserved = reserved_addresses(project);
    let comments: BTreeMap<String, TranslationKey> = project
        .terminals
        .values()
        .filter_map(|t| {
            let c = t.channel.as_ref()?;
            let a = ecad_model::plc_address::canonical(&c.address).unwrap_or_else(|| c.address.clone());
            Some((a, TranslationKey::Channel(t.id)))
        })
        .collect();
    let mut used = BTreeSet::new();
    let mut rows: Vec<Row> = ecad_reports::plc_io_list(project)
        .into_iter()
        .map(|r| {
            used.insert(r.address.clone());
            let status = if reserved.contains(&r.address) {
                project.doc_label("reserved")
            } else if !r.wired_to.is_empty() || r.location != "not drawn" || !r.symbol.is_empty() {
                project.doc_label("used")
            } else {
                String::new()
            };
            let comment = comments.get(&r.address).map_or(r.comment.clone(), |k| project.doc_text(*k, &r.comment));
            row(
                format!("{}|{}|{}", r.card, r.channel, r.address),
                vec![r.card, r.channel, r.kind, r.address, r.symbol, comment, r.wired_to, r.location, status],
            )
        })
        .collect();
    // Reserved resources with no channel drawn or defined yet are listed too.
    for address in reserved.iter().filter(|a| !used.contains(*a)) {
        rows.push(row(
            format!("reserved|{address}"),
            vec![
                String::new(),
                String::new(),
                String::new(),
                address.clone(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                project.doc_label("reserved"),
            ],
        ));
    }
    let columns = vec![
        col(project, "card", "Card", 1.4),
        col(project, "channel", "Channel", 0.7),
        col(project, "kind", "Kind", 0.5),
        col(project, "address", "Address", 0.9),
        col(project, "symbol", "Symbol", 1.5),
        col(project, "comment", "Comment", 2.2),
        col(project, "wired", "Wired to", 1.6),
        col(project, "drawn", "Drawn at", 0.9),
        col(project, "status", "Status", 0.8),
    ];
    let title = project.doc_label("PLC I/O list");
    paginate(project, DocKind::PlcIo, "", (title.clone(), title), columns, unique(rows), Vec::new())
}

fn legend(project: &Project) -> Vec<Produced> {
    let mut used: BTreeMap<&ecad_model::SymbolId, (usize, Option<&str>)> = BTreeMap::new();
    let order: Vec<_> = project.pages_in_order();
    for page in &order {
        for f in project.functions_on(page.id) {
            let e = used.entry(&f.symbol).or_insert((0, Some(page.name.as_str())));
            e.0 += 1;
        }
    }
    let rows: Vec<Row> = used
        .into_iter()
        .map(|(id, (count, first))| {
            let description = project.symbols.get(id).map(|s| s.description.clone()).unwrap_or_default();
            row(id.0.clone(), vec![id.0.clone(), description, count.to_string(), first.unwrap_or_default().into()])
        })
        .collect();
    let columns = vec![
        col(project, "symbol", "Symbol", 1.6),
        col(project, "description", "Description", 3.0),
        col(project, "count", "Count", 0.6),
        pages_col(project, "page", "Page", 0.6),
    ];
    let title = project.doc_label("Symbol legend");
    paginate(project, DocKind::Legend, "", (title.clone(), title), columns, rows, Vec::new())
}

/// The baseline the change report compares with: the one the settings name, otherwise the
/// latest release (released or revision).
pub fn change_baseline(project: &Project, dir: &Path) -> Result<Option<(lc::Baseline, lc::BaselineRef)>, String> {
    let since = &project.documentation.settings.change_report_since;
    if !since.is_empty() {
        return lc::find_baseline(dir, since).map(Some).map_err(|e| e.to_string());
    }
    Ok(lc::baselines(dir).map_err(|e| e.to_string())?.into_iter().rev().find(|(b, _)| b.kind.is_release()))
}

fn change_report(project: &Project, dir: Option<&Path>, progress: &dyn Progress) -> Result<Vec<Produced>, String> {
    let title = project.doc_label("Engineering change report");
    let columns = vec![
        col(project, "section", "Section", 1.2),
        col(project, "change", "Change", 1.4),
        col(project, "what", "What", 6.0),
    ];
    let (heading, rows, notes) = match dir.map(|d| change_baseline(project, d)).transpose()?.flatten() {
        None => (
            title.clone(),
            Vec::new(),
            vec![if dir.is_some() {
                "No released baseline yet: this is the first issue.".to_owned()
            } else {
                "The project folder is needed to compare with a released baseline.".to_owned()
            }],
        ),
        Some((b, r)) => {
            let Some(dir) = dir else { return Ok(Vec::new()) };
            let (_, before) = crate::lifecycle::load_baseline(dir, &r)?;
            let after = engineering_only(project);
            let before = engineering_only(&before);
            let sources = crate::report::Sources { from: b.label(), to: "this issue".into(), ..Default::default() };
            let report = crate::report::change_report(&before, &after, &sources, progress)?;
            let mut rows = Vec::new();
            let mut lines = |section: &str, list: &[crate::report::Line]| {
                for l in list {
                    rows.push(row(
                        format!("{section}|{}|{}|{}", l.change, l.id, l.what),
                        vec![section.into(), l.change.clone(), l.what.clone()],
                    ));
                }
            };
            lines("equipment", &report.equipment);
            lines("products", &report.products);
            lines("reconciliation", &report.reconciliation);
            lines("connectivity", &report.connectivity);
            lines("physical work", &report.physical);
            for (section, list) in
                [("drawings", &report.drawings), ("reports", &report.reports), ("safety", &report.safety)]
            {
                for item in list {
                    rows.push(row(format!("{section}|{item}"), vec![section.into(), String::new(), item.clone()]));
                }
            }
            // The issued documents the change touches: those to reissue with this release.
            for item in reissue(&before, &after) {
                rows.push(row(format!("reissue|{item}"), vec!["reissue".into(), String::new(), item]));
            }
            let empty = rows.is_empty();
            (
                format!("{title}: {} → this issue", b.label()),
                unique(rows),
                if empty { vec!["No engineering changes since the baseline.".into()] } else { Vec::new() },
            )
        }
    };
    Ok(paginate(project, DocKind::ChangeReport, "", (title, heading), columns, rows, notes))
}

/// The documents an engineering change makes due for reissue: each generated document whose
/// content differs between the two states (strips by tag).
pub fn reissue(before: &Project, after: &Project) -> Vec<String> {
    let sheets = |p: &Project, f: fn(&Project) -> Vec<Produced>| -> Vec<Vec<Row>> {
        f(p).into_iter().map(|s| s.content.rows).collect()
    };
    let mut out = Vec::new();
    for (name, f) in [
        ("Bill of materials", bom as fn(&Project) -> Vec<Produced>),
        ("Cable list", cables),
        ("PLC I/O list", plc_io),
        ("Symbol legend", legend),
    ] {
        if sheets(before, f) != sheets(after, f) {
            out.push(name.to_owned());
        }
    }
    let strips = |p: &Project| -> BTreeMap<String, Vec<Row>> {
        let mut m: BTreeMap<String, Vec<Row>> = BTreeMap::new();
        for s in terminals(p) {
            let tag = p
                .devices
                .values()
                .find(|d| d.id.0.to_string() == s.key.scope)
                .map(|d| p.full_designation(d.id))
                .unwrap_or_default();
            m.entry(tag).or_default().extend(s.content.rows);
        }
        m
    };
    let (a, b) = (strips(before), strips(after));
    for tag in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
        if a.get(tag) != b.get(tag) {
            out.push(format!("Terminal strip {tag}"));
        }
    }
    out
}

/// A documentation inconsistency.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Finding {
    /// Blocks a production release (`error`) or not (`warning`).
    pub blocking: bool,
    pub rule: &'static str,
    pub message: String,
}

fn finding(blocking: bool, rule: &'static str, message: impl Into<String>) -> Finding {
    Finding { blocking, rule, message: message.into() }
}

/// Inconsistencies the model and the stored documentation show, independent of staleness:
/// what the consistency report prints and part of what the release gate blocks on.
pub fn findings(project: &Project) -> Vec<Finding> {
    let mut out = Vec::new();
    let documented = !project.documentation.pages.is_empty() || !project.documentation.settings.required.is_empty();
    // Required documents with no page.
    for kind in &project.documentation.settings.required {
        // Terminal diagrams are required only when the engineering model has a strip.
        if *kind == DocKind::Terminals
            && !project
                .connectivity()
                .terminals
                .values()
                .any(|t| matches!(t.kind, ecad_model::connectivity::TerminalKind::Strip))
        {
            continue;
        }
        if !project.documentation.pages.values().any(|d| d.key.kind == *kind) {
            let why = if project.documentation.suppressed.iter().any(|k| k.kind == *kind) {
                " (deleted by a person)"
            } else {
                ""
            };
            out.push(finding(
                true,
                "documentation-missing",
                format!("the {} is required and has no page{why}", kind.title().to_lowercase()),
            ));
        }
    }
    // Check continuation groups in proportion to the stored pages, not an untrusted
    // declared sheet count (which may be u32::MAX in a damaged project).
    let mut groups: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for d in project.documentation.pages.values() {
        groups.entry((d.key.kind, &d.key.scope)).or_default().push(d);
    }
    for sheets in groups.values() {
        let expected = sheets[0].generated.sheets;
        let numbers: BTreeSet<_> = sheets.iter().map(|d| d.key.sheet).collect();
        if numbers.len() as u64 != u64::from(expected)
            || sheets.iter().any(|d| d.generated.sheets != expected || d.key.sheet == 0 || d.key.sheet > expected)
        {
            out.push(finding(
                true,
                "page-reference",
                format!("{}: incomplete or inconsistent continuation group", sheets[0].key.label()),
            ));
        }
    }
    // Page references in generated cells.
    let names: BTreeSet<&str> = project.pages.values().map(|p| p.name.as_str()).collect();
    for (page, d) in &project.documentation.pages {
        for (c, column) in d.generated.columns.iter().enumerate().filter(|(_, c)| c.pages) {
            for r in &d.generated.rows {
                let value = d.shown(&r.key, &column.key).unwrap_or_else(|| r.cells.get(c).cloned().unwrap_or_default());
                for name in value.split(',').map(str::trim).filter(|n| !n.is_empty()) {
                    if !names.contains(name) {
                        let on = project.pages.get(page).map_or("?", |p| p.name.as_str());
                        out.push(finding(
                            true,
                            "page-reference",
                            format!("page {on} refers to page {name}, which doesn't exist"),
                        ));
                    }
                }
            }
        }
    }
    // Refinements may change prose, but must not contradict canonical engineering facts
    // in an issued document. Preserve draft overrides for resolution rather than deleting them.
    for d in project.documentation.pages.values() {
        for (cell, value) in &d.overrides {
            let Some((row, column)) = cell.split_once('\t') else { continue };
            let prose = matches!(
                (d.key.kind, column),
                (DocKind::Bom | DocKind::Contents | DocKind::Legend, "description") | (DocKind::PlcIo, "comment")
            );
            let Some(base) = d.generated.cell(row, column) else {
                out.push(finding(
                    true,
                    "documentation-orphaned",
                    format!("{}: {row}/{column} refinement has no generated cell", d.key.label()),
                ));
                continue;
            };
            if !prose && base != value {
                let rule = match d.key.kind {
                    DocKind::Bom if column == "quantity" => "bom-quantity",
                    DocKind::PlcIo => "plc-io",
                    DocKind::Terminals => "terminal-reference",
                    DocKind::Cables => "cable-reference",
                    _ => "documentation-override",
                };
                out.push(finding(true, rule, format!("{}: {row}/{column} overrides canonical data", d.key.label())));
            }
        }
    }
    // BOM quantities: every product reference counts at least one.
    for d in project.devices.values() {
        for r in &d.parts {
            if r.quantity == 0 {
                out.push(finding(
                    true,
                    "bom-quantity",
                    format!("{} lists a product with quantity 0", project.full_designation(d.id)),
                ));
            }
        }
    }
    // Terminal references: one designation per physical terminal on a strip; wires to existing ends.
    let mut by_strip: BTreeMap<ecad_model::DeviceId, BTreeMap<&str, BTreeSet<ecad_model::connectivity::GroupId>>> =
        BTreeMap::new();
    for t in project.terminals.values().filter(|t| !t.point.is_empty()) {
        by_strip.entry(t.device).or_default().entry(t.designation.as_str()).or_default().insert(t.group);
    }
    for (strip, designations) in by_strip {
        for (designation, groups) in designations {
            if groups.len() > 1 {
                out.push(finding(
                    true,
                    "terminal-reference",
                    format!(
                        "{}:{designation} names {} physical terminals",
                        project.full_designation(strip),
                        groups.len()
                    ),
                ));
            }
        }
    }
    for w in project.undrawn.values() {
        for e in [w.from, w.to] {
            if let ecad_model::Endpoint::Terminal(t) = e
                && !project.terminals.contains_key(&t)
            {
                out.push(finding(
                    true,
                    "terminal-reference",
                    format!("a wire ends on terminal {} that doesn't exist", t.0),
                ));
            }
        }
    }
    // PLC I/O: every channel is a tag of the TIA table, exactly.
    let (tags, skipped) = ecad_exchange::tia::tags(project);
    for s in &skipped {
        out.push(finding(true, "plc-io", format!("{} can't be a TIA Portal tag: {}", s.channel, s.reason)));
    }
    let channels = project.terminals.values().filter(|t| t.channel.is_some()).count();
    if tags.len() + skipped.len() != channels {
        out.push(finding(
            true,
            "plc-io",
            format!("{channels} PLC channels but {} tags and {} skipped", tags.len(), skipped.len()),
        ));
    }
    for t in project.terminals.values() {
        let Some(c) = &t.channel else { continue };
        let Some(address) = ecad_model::plc_address::canonical(&c.address) else { continue };
        let want = if matches!(c.kind, IoKind::AnalogIn | IoKind::AnalogOut) { "Int" } else { "Bool" };
        let ok = tags
            .iter()
            .any(|tag| tag.address == format!("%{address}") && tag.data_type == want && tag.comment == c.comment);
        if !ok && !skipped.iter().any(|s| s.reason.contains(&address)) {
            out.push(finding(true, "plc-io", format!("channel {address} has no matching TIA Portal tag")));
        }
    }
    // Cables: one wire per core, no more cores used than the cable has.
    for cable in project.cables.values() {
        let mut cores: BTreeMap<String, usize> = BTreeMap::new();
        let specs = project.connections.values().map(|w| &w.spec).chain(project.undrawn.values().map(|w| &w.spec));
        for c in specs.filter_map(|s| s.cable.as_ref()).filter(|c| c.cable == cable.id) {
            *cores.entry(c.core.clone()).or_insert(0) += 1;
        }
        for (core, n) in &cores {
            if !core.is_empty() && *n > 1 {
                out.push(finding(true, "cable-reference", format!("{} core {core} carries {n} wires", cable.tag)));
            }
        }
        let used = cores.keys().filter(|c| !c.is_empty()).count() as u32;
        if cable.cores > 0 && used > cable.cores {
            out.push(finding(true, "cable-reference", format!("{} uses {used} cores of {}", cable.tag, cable.cores)));
        }
    }
    let specs = project.connections.values().map(|w| &w.spec).chain(project.undrawn.values().map(|w| &w.spec));
    for w in specs.filter_map(|s| s.cable.as_ref()) {
        if !project.cables.contains_key(&w.cable) {
            out.push(finding(true, "cable-reference", format!("a wire names cable {} that doesn't exist", w.cable.0)));
        }
    }
    // Unresolved selections print as "to be selected"; the release gate blocks them already.
    for u in project.unresolved_selections() {
        out.push(finding(false, "to-be-selected", format!("{} is to be selected: {}", u.designation, u.why)));
    }
    if documented {
        for (k, what) in project.missing_translations() {
            out.push(finding(false, "translation-missing", format!("{what} has no second-language text ({k})")));
        }
        for k in project.documentation.translations.keys() {
            if !project.translation_target_exists(k) {
                out.push(finding(
                    false,
                    "translation-orphaned",
                    format!("{k} translates something that no longer exists"),
                ));
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

fn consistency(project: &Project) -> Vec<Produced> {
    let rows: Vec<Row> = findings(project)
        .into_iter()
        .map(|f| {
            row(
                format!("{}|{}", f.rule, f.message),
                vec![if f.blocking { "error".into() } else { "warning".into() }, f.rule.into(), f.message],
            )
        })
        .collect();
    let columns = vec![
        col(project, "severity", "Severity", 0.8),
        col(project, "rule", "Kind", 1.4),
        col(project, "finding", "Finding", 6.0),
    ];
    let title = project.doc_label("Documentation consistency report");
    let notes = if rows.is_empty() { vec!["No documentation inconsistencies.".to_owned()] } else { Vec::new() };
    paginate(project, DocKind::Consistency, "", (title.clone(), title), columns, rows, notes)
}

/// Every document sheet the generator produces now, in document order. Contents and
/// consistency describe the set as it will be, so they are computed to a fixed point.
pub fn produce(
    project: &Project,
    dir: Option<&Path>,
    scope: &Scope,
    progress: &dyn Progress,
) -> Result<Vec<Produced>, String> {
    let engineering = engineering_only(project);
    // The engineering documents describe the engineering model alone.
    let mut base: Vec<Produced> = Vec::new();
    base.extend(cover(project));
    base.extend(bom(&engineering));
    base.extend(terminals(&engineering));
    base.extend(cables(&engineering));
    base.extend(plc_io(&engineering));
    base.extend(legend(&engineering));
    base.extend(change_report(project, dir, progress)?);
    let order = |v: &mut Vec<Produced>| {
        v.sort_by_key(|p| (DocKind::ALL.iter().position(|k| *k == p.key.kind), p.key.scope.clone(), p.key.sheet))
    };
    let mut derived: Vec<Produced> = Vec::new();
    for _ in 0..8 {
        let mut all = base.clone();
        all.extend(derived.iter().cloned());
        order(&mut all);
        let plan = doc::plan(project, &all, scope).map_err(|e| e.to_string())?;
        let mut scratch = project.clone();
        scratch.apply(ecad_model::Command::Batch(plan.commands)).map_err(|e| e.to_string())?;
        let mut next = contents(&scratch);
        next.extend(consistency(&scratch));
        // Cover counts the pages of the set as it will be too.
        let cover_now = cover(&scratch);
        let settled = next == derived
            && base.iter().filter(|p| p.key.kind == DocKind::Cover).cloned().collect::<Vec<_>>() == cover_now;
        if settled {
            return Ok(all);
        }
        base.retain(|p| p.key.kind != DocKind::Cover);
        base.extend(cover_now);
        derived = next;
    }
    Err("the documentation set doesn't settle (contents keep changing its own length)".into())
}

/// The regeneration of the documents in `scope`: the plan a person reviews, one undo step.
/// The first generation records all applicable document kinds as required for release.
pub fn plan(project: &Project, dir: Option<&Path>, scope: &Scope, progress: &dyn Progress) -> Result<Plan, String> {
    let produced = produce(project, dir, scope, progress)?;
    let mut plan = doc::plan(project, &produced, scope).map_err(|e| e.to_string())?;
    if project.documentation.settings.required.is_empty() && !plan.added.is_empty() {
        let mut settings = project.documentation.settings.clone();
        settings.required = DocKind::ALL.into_iter().collect();
        plan.commands.insert(0, ecad_model::Command::SetDocumentationSettings(Box::new(settings)));
    }
    Ok(plan)
}

/// One document sheet's state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SheetStatus {
    pub key: String,
    pub kind: &'static str,
    pub page: Option<String>,
    /// `current`, `stale`, `missing`, `orphaned` or `deleted`.
    pub state: &'static str,
}

/// The documentation set's state against what would be generated now.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Status {
    pub sheets: Vec<SheetStatus>,
    pub findings: Vec<Finding>,
    /// Conflicts and orphans a regeneration would list.
    pub notes: Vec<String>,
    /// Every document current and no blocking finding.
    pub consistent: bool,
}

/// Which documents are current, stale, missing or orphaned.
pub fn status(project: &Project, dir: Option<&Path>, progress: &dyn Progress) -> Result<Status, String> {
    let produced = produce(project, dir, &Scope::all(), progress)?;
    let plan = doc::plan(project, &produced, &Scope::all()).map_err(|e| e.to_string())?;
    let name =
        |k: &DocKey| project.documentation.page_of(k).and_then(|p| project.pages.get(&p)).map(|p| p.name.clone());
    let mut sheets = Vec::new();
    for p in &produced {
        let state = if project.documentation.suppressed.contains(&p.key) {
            "deleted"
        } else if plan.added.contains(&p.key) {
            "missing"
        } else if plan.updated.contains(&p.key) {
            "stale"
        } else {
            "current"
        };
        sheets.push(SheetStatus { key: p.key.label(), kind: p.key.kind.name(), page: name(&p.key), state });
    }
    for d in project.documentation.pages.values() {
        if !produced.iter().any(|p| p.key == d.key) {
            sheets.push(SheetStatus {
                key: d.key.label(),
                kind: d.key.kind.name(),
                page: name(&d.key),
                state: "orphaned",
            });
        }
    }
    let findings = findings(project);
    let documented = !project.documentation.pages.is_empty() || !project.documentation.settings.required.is_empty();
    let consistent = !documented
        || (sheets
            .iter()
            .filter(|s| project.documentation.settings.required.iter().any(|k| k.name() == s.kind))
            .all(|s| s.state == "current")
            && !sheets.iter().any(|s| s.state == "orphaned")
            && !findings.iter().any(|f| f.blocking));
    Ok(Status { sheets, findings, notes: plan.notes, consistent })
}

/// The documentation release rules, with the project folder when there is one: added to the
/// common release gate, never a separate validator.
pub struct Rules<'a> {
    pub dir: Option<&'a Path>,
}

impl ecad_rules::release::Context for Rules<'_> {
    fn blockers(&self, project: &Project) -> Vec<Blocker> {
        let mut out = Vec::new();
        let documented = !project.documentation.pages.is_empty() || !project.documentation.settings.required.is_empty();
        if documented {
            match status(project, self.dir, &Quiet) {
                Ok(s) => {
                    for sheet in &s.sheets {
                        let rule: &'static str = match sheet.state {
                            "stale" => "documentation-stale",
                            "missing" | "deleted" => "documentation-missing",
                            "orphaned" => "documentation-orphaned",
                            _ => continue,
                        };
                        let required = project.documentation.settings.required.iter().any(|k| k.name() == sheet.kind);
                        if required || sheet.state == "orphaned" {
                            let on = sheet.page.as_deref().map(|p| format!(" (page {p})")).unwrap_or_default();
                            out.push(Blocker {
                                rule,
                                message: format!("{} is {}{on}: regenerate the documentation", sheet.key, sheet.state),
                            });
                        }
                    }
                    out.extend(
                        s.findings
                            .into_iter()
                            .filter(|f| f.blocking)
                            .map(|f| Blocker { rule: f.rule, message: f.message }),
                    );
                }
                Err(e) => out.push(Blocker {
                    rule: "documentation",
                    message: format!("the documentation can't be checked: {e}"),
                }),
            }
        }
        // Issued artifacts of every release: present and matching their hashes.
        if let Some(dir) = self.dir {
            // Enumeration alone cannot reveal an externally removed committed record.
            match ecad_project::state::read_manifest(dir) {
                Ok(Some(m)) => {
                    let prefix = lc::baseline_path("");
                    let prefix = prefix.strip_suffix(".json").unwrap_or(&prefix);
                    for path in m.workflow.keys().filter(|p| p.starts_with(prefix)) {
                        if let Err(e) = ecad_project::state::read_workflow(dir, path) {
                            out.push(Blocker { rule: "issued-artifact", message: format!("{path}: {e}") });
                        }
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    out.push(Blocker { rule: "issued-artifact", message: format!("cannot verify manifest: {e}") })
                }
            }
            match lc::baselines(dir) {
                Ok(all) => {
                    for (b, _) in all.iter().filter(|(b, _)| b.kind.is_release() || b.kind == lc::BaselineKind::AsBuilt)
                    {
                        match lc::verify_baseline(dir, b, false) {
                            Ok(i) if i.complete() => {}
                            Ok(i) => out.push(Blocker { rule: "issued-artifact", message: i.summary() }),
                            Err(e) => {
                                out.push(Blocker { rule: "issued-artifact", message: format!("{}: {e}", b.label()) })
                            }
                        }
                    }
                }
                Err(e) => out
                    .push(Blocker { rule: "issued-artifact", message: format!("cannot verify baseline records: {e}") }),
            }
        }
        out
    }
}

/// The common release gate with the documentation rules: what the app, `ecad check --release`,
/// `ecad export --release` and release itself run.
pub fn release(project: &Project, dir: Option<&Path>) -> Release {
    ecad_rules::release::validate_in(project, &Rules { dir })
}

/// The TIA Portal tag table as CSV (name, address, data type, comment): an issued document,
/// exactly the canonical PLC channels' tags.
pub fn tia_csv(project: &Project) -> String {
    let (tags, _) = ecad_exchange::tia::tags(project);
    let esc = |s: &str| {
        if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_owned() }
    };
    let mut out = String::from("name,address,data_type,comment\n");
    for t in tags {
        out.push_str(&format!("{},{},{},{}\n", esc(&t.name), esc(&t.address), esc(&t.data_type), esc(&t.comment)));
    }
    out
}

/// The documentation set's index: every documentation page, its document and content digest
/// (an issued structured export).
pub fn index_json(project: &Project) -> Result<Vec<u8>, String> {
    let mut entries = Vec::new();
    for page in project.pages_in_order() {
        if let Some(d) = project.documentation.pages.get(&page.id) {
            let digest =
                ecad_model::content_hash::sha256_json(&(&d.generated, &d.overrides)).map_err(|e| e.to_string())?;
            entries.push(serde_json::json!({
                "page": page.name, "title": page.description, "kind": d.key.kind.name(), "scope": d.key.scope,
                "sheet": d.key.sheet, "sheets": d.generated.sheets, "content": digest,
            }));
        }
    }
    serde_json::to_vec_pretty(&serde_json::json!({ "documents": entries })).map_err(|e| e.to_string())
}

/// One issued document of a released baseline.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct IssuedFile {
    pub name: String,
    pub sha256: String,
    pub size: u64,
}

/// A baseline's issued documents as recorded (never regenerated).
pub fn issued(dir: &Path, baseline: &str) -> Result<(String, Vec<IssuedFile>), String> {
    let (b, _) = lc::find_baseline(dir, baseline).map_err(|e| e.to_string())?;
    let files =
        b.issued.iter().map(|d| IssuedFile { name: d.name.clone(), sha256: d.sha256.clone(), size: d.size }).collect();
    Ok((b.label(), files))
}

/// Write a baseline's issued documents to `out`, byte for byte as issued, each checked against
/// its recorded hash: an old release is handed out exactly as it was, never regenerated.
/// A missing or damaged document fails the retrieval and writes nothing.
pub fn retrieve_issued(dir: &Path, baseline: &str, out: &Path) -> Result<Vec<IssuedFile>, String> {
    let (b, _) = lc::find_baseline(dir, baseline).map_err(|e| e.to_string())?;
    let mut files = Vec::new();
    for d in &b.issued {
        let bytes = lc::issued_document(dir, &b, &d.name).map_err(|e| e.to_string())?;
        if bytes.len() as u64 != d.size {
            return Err(format!("{}: issued {} size differs from its record", b.label(), d.name));
        }
        files.push((d, bytes));
    }
    for (d, bytes) in &files {
        let rel = Path::new(&d.name);
        if rel.is_absolute() || rel.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
            return Err(format!("{}: issued document name {} is not a plain relative path", b.label(), d.name));
        }
        let target = out.join(rel);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&target, bytes).map_err(|e| format!("{}: {e}", target.display()))?;
    }
    Ok(files
        .into_iter()
        .map(|(d, _)| IssuedFile { name: d.name.clone(), sha256: d.sha256.clone(), size: d.size })
        .collect())
}
