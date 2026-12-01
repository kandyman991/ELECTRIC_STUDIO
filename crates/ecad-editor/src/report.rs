//! Engineering change reports (S1d, section 12.5, D28): AI0's impact engine
//! ([`crate::change::compare`]) read as engineering meaning, between any two states of a
//! project: a baseline and the working project, two baselines, a package's base and its
//! working state.
//!
//! The report is built on the impact (`impact`, the same comparison every change-set preview
//! uses) and adds what a person carrying the change out needs:
//!
//! - **equipment:** devices added, removed, **replaced** (same id and tag, another product:
//!   12.6), modified and relabelled. Removing a device and adding another is reported as a
//!   removal and an addition, never as a replacement (D23);
//! - **products** added, changed or removed;
//! - **terminal reconciliation:** for every replaced device, the terminals left without a
//!   terminal of the new product and the wires on them, kept until a person decides;
//! - **connectivity:** wires added, removed and rewired (an end moved), potentials joined or
//!   split;
//! - **drawings** whose content changes, and **reports** whose content changes;
//! - **physical work:** new wiring, wiring removed, rewiring, relabelling, relocation,
//!   replacement, equipment to install and to remove;
//! - **safety:** directly and indirectly affected safety-related items (D19);
//! - **pending installation:** against the latest as-built baseline, what is not installed yet,
//!   installed with a modification pending, or to be removed;
//! - **issued documentation** to reissue: documents issued with the `from` baseline whose
//!   regenerated content differs now (D28).

use crate::change::{Impact, compare};
use ecad_model::{DeviceId, Endpoint, Identifier, Project};
use ecad_project::state::Progress;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// One line of a report section.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Line {
    /// The stable id of what it is about (a device, a wire, a product), when there is one.
    pub id: String,
    pub change: String,
    pub what: String,
}

fn line(id: impl ToString, change: &str, what: impl Into<String>) -> Line {
    Line { id: id.to_string(), change: change.to_owned(), what: what.into() }
}

/// An engineering change report.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ChangeReport {
    pub from: String,
    pub to: String,
    pub equipment: Vec<Line>,
    pub products: Vec<Line>,
    pub reconciliation: Vec<Line>,
    pub connectivity: Vec<Line>,
    pub drawings: Vec<String>,
    pub reports: Vec<String>,
    pub physical: Vec<Line>,
    pub safety: Vec<String>,
    pub pending: Vec<Line>,
    pub reissue: Vec<String>,
    pub checks: Vec<String>,
    /// The comparison it is built on.
    pub impact: Impact,
}

impl ChangeReport {
    /// Nothing changed.
    pub fn is_empty(&self) -> bool {
        self.equipment.is_empty()
            && self.products.is_empty()
            && self.connectivity.is_empty()
            && self.drawings.is_empty()
            && self.impact.other.is_empty()
            && self.impact.terminals.is_empty()
            && self.impact.structure.is_empty()
            && self.impact.requirements.is_empty()
    }

    /// The report as CSV: `section,change,id,what`, one row per line.
    pub fn csv(&self) -> String {
        let mut out = String::from("section,change,id,what\n");
        let esc = |s: &str| {
            if s.contains([',', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_owned() }
        };
        let mut row = |section: &str, change: &str, id: &str, what: &str| {
            out.push_str(&format!("{},{},{},{}\n", esc(section), esc(change), esc(id), esc(what)));
        };
        row("compared", "from", "", &self.from);
        row("compared", "to", "", &self.to);
        for (section, lines) in [
            ("equipment", &self.equipment),
            ("products", &self.products),
            ("terminal reconciliation", &self.reconciliation),
            ("connectivity", &self.connectivity),
            ("physical work", &self.physical),
            ("pending installation", &self.pending),
        ] {
            for l in lines {
                row(section, &l.change, &l.id, &l.what);
            }
        }
        for (section, items) in [
            ("drawings", &self.drawings),
            ("reports", &self.reports),
            ("safety", &self.safety),
            ("reissue", &self.reissue),
            ("checks", &self.checks),
        ] {
            for i in items {
                row(section, "", "", i);
            }
        }
        for o in &self.impact.other {
            row("other", "changed", "", o);
        }
        for item in &self.impact.requirements {
            row("equipment requirements", &item.change, &item.id, &requirement_change(item));
        }
        out
    }

    /// A readable summary, one section per line.
    pub fn text(&self) -> String {
        let mut out = format!("Change report: {} → {}\n", self.from, self.to);
        let mut section = |title: &str, lines: Vec<String>| {
            if !lines.is_empty() {
                out.push_str(&format!("{title}:\n"));
                for l in lines {
                    out.push_str(&format!("  {l}\n"));
                }
            }
        };
        let show = |v: &[Line]| v.iter().map(|l| format!("{}: {}", l.change, l.what)).collect::<Vec<_>>();
        section("Equipment", show(&self.equipment));
        section("Products", show(&self.products));
        section(
            "Equipment requirements",
            self.impact
                .requirements
                .iter()
                .map(|item| format!("{} · {}", item.change, requirement_change(item)))
                .collect(),
        );
        section("Terminal reconciliation", show(&self.reconciliation));
        section("Connectivity", show(&self.connectivity));
        section("Drawings", self.drawings.clone());
        section("Reports", self.reports.clone());
        section("Physical work", show(&self.physical));
        section("Safety", self.safety.clone());
        section("Pending installation", show(&self.pending));
        section("Issued documents to reissue", self.reissue.clone());
        section("Checks", self.checks.clone());
        section("Other", self.impact.other.clone());
        if self.is_empty() {
            out.push_str("No engineering changes.\n");
        }
        out
    }
}

fn requirement_change(item: &crate::change::Item) -> String {
    match (item.before.as_str(), item.after.as_str()) {
        (before, after) if before == after && before.is_empty() => item.id.clone(),
        (before, after) if before == after || after.is_empty() => before.to_owned(),
        ("", after) => after.to_owned(),
        (before, after) => format!("{before} → {after}"),
    }
}

fn endpoint_label(p: &Project, e: &Endpoint) -> String {
    match e {
        Endpoint::Terminal(t) => p
            .terminals
            .get(t)
            .map(|t| format!("{}:{}", p.device(t.device).map(|d| d.tag.clone()).unwrap_or_default(), t.designation))
            .unwrap_or_else(|| "?".into()),
        Endpoint::Node(n) => p.nodes.get(n).map(|n| n.name.clone()).unwrap_or_else(|| "?".into()),
    }
}

/// Every wire's two ends, drawn or not, as endpoints.
fn wire_ends(p: &Project) -> BTreeMap<ecad_model::ConnectionId, (Option<Endpoint>, Option<Endpoint>, String)> {
    let c = p.connectivity();
    let mut out = BTreeMap::new();
    for w in p.connections.values() {
        out.insert(w.id, (c.endpoint(&w.from), c.endpoint(&w.to), w.wire_number.clone().unwrap_or_default()));
    }
    for w in p.undrawn.values() {
        out.insert(w.id, (Some(w.from), Some(w.to), w.wire_number.clone().unwrap_or_default()));
    }
    out
}

fn ends_key(a: Option<Endpoint>, b: Option<Endpoint>) -> BTreeSet<Option<Endpoint>> {
    [a, b].into_iter().collect()
}

fn product_labels(p: &Project, d: &ecad_model::Device) -> String {
    let labels: Vec<String> =
        d.parts.iter().map(|r| p.parts.get(&r.product).map(ecad_model::Part::label).unwrap_or_default()).collect();
    if labels.is_empty() { "no product".into() } else { labels.join(" + ") }
}

fn device_location(p: &Project, d: &ecad_model::Device) -> String {
    d.location.map(|l| p.location_designation(l)).unwrap_or_default()
}

/// What changed physically about a device between two states, for pending-installation and
/// physical work: `None` when it is the same equipment as installed.
fn device_differs(a: &Project, b: &Project, id: DeviceId) -> Option<Vec<&'static str>> {
    let (x, y) = (a.devices.get(&id)?, b.devices.get(&id)?);
    let mut out = Vec::new();
    if x.parts != y.parts {
        out.push("product");
    }
    if x.tag != y.tag {
        out.push("tag");
    }
    if x.location != y.location || x.section != y.section {
        out.push("location");
    }
    let terms = |p: &Project| {
        p.terminals.values().filter(|t| t.device == id).map(|t| (t.id, t.designation.clone())).collect::<Vec<_>>()
    };
    if terms(a) != terms(b) {
        out.push("terminals");
    }
    let wired = |p: &Project| {
        wire_ends(p)
            .into_iter()
            .filter(|(_, (f, t, _))| {
                [f, t].into_iter().flatten().any(
                    |e| matches!(e, Endpoint::Terminal(tid) if p.terminals.get(tid).is_some_and(|t| t.device == id)),
                )
            })
            .collect::<BTreeMap<_, _>>()
    };
    if wired(a) != wired(b) {
        out.push("wiring");
    }
    let placed = |p: &Project| {
        p.panel_items
            .values()
            .filter(|i| matches!(i.kind, ecad_model::PanelItemKind::Device { device } if device == id))
            .map(|i| (i.page, i.at.x.to_bits(), i.at.y.to_bits()))
            .collect::<Vec<_>>()
    };
    if placed(a) != placed(b) {
        out.push("position");
    }
    if x != y && out.is_empty() {
        out.push("data");
    }
    (!out.is_empty()).then_some(out)
}

/// Where the report's two states come from, and what else it can use.
#[derive(Default)]
pub struct Sources<'a> {
    pub from: String,
    pub to: String,
    /// The latest as-built baseline's project, for pending installation.
    pub as_built: Option<&'a Project>,
    /// Documents issued with the `from` baseline: name, kind, bytes as issued.
    pub issued: Vec<(String, String, Vec<u8>)>,
}

/// Regenerate a document of `kind` from `project`, for comparison with an issued one.
pub fn regenerate(project: &Project, kind: &str) -> Option<Vec<u8>> {
    if let Some(name) = kind.strip_prefix("report:") {
        return ecad_reports::csv(project, name).ok().flatten().map(String::into_bytes);
    }
    if let Some(name) = kind.strip_prefix("drawings:") {
        let formats = ecad_view::Formats { pdf: name.ends_with(".pdf"), dxf: false, dwg: false, png: false };
        return ecad_view::drawing_files(project, formats).ok()?.into_iter().find(|(n, _)| n == name).map(|(_, b)| b);
    }
    match kind {
        "documentation:index" => crate::documents::index_json(project).ok(),
        "documentation:tia-tags" => Some(crate::documents::tia_csv(project).into_bytes()),
        _ => None,
    }
}

/// The documents issued with a released baseline: every report and the drawings as PDF, plus
/// the documentation index and TIA tag table when the project has a documentation set.
pub fn issue_documents(project: &Project) -> Result<Vec<(String, String, Vec<u8>)>, String> {
    let mut out = Vec::new();
    for (name, csv) in ecad_reports::all_csv(project).map_err(|e| e.to_string())? {
        let stem = name.trim_end_matches(".csv");
        out.push((format!("reports/{name}"), format!("report:{stem}"), csv.into_bytes()));
    }
    let formats = ecad_view::Formats { pdf: true, dxf: false, dwg: false, png: false };
    for (name, bytes) in ecad_view::drawing_files(project, formats).map_err(|e| e.to_string())? {
        out.push((format!("drawings/{name}"), format!("drawings:{name}"), bytes));
    }
    // M14: a project with a documentation set issues its index and the TIA Portal tag table
    // (the drawings above already hold every documentation page). Projects without one issue
    // exactly what they did before.
    if !project.documentation.is_empty() {
        out.push((
            "documentation/index.json".into(),
            "documentation:index".into(),
            crate::documents::index_json(project)?,
        ));
        out.push((
            "documentation/tia-tags.csv".into(),
            "documentation:tia-tags".into(),
            crate::documents::tia_csv(project).into_bytes(),
        ));
    }
    Ok(out)
}

/// Compare `before` with `after` and report it by engineering meaning.
pub fn change_report(
    before: &Project,
    after: &Project,
    sources: &Sources<'_>,
    progress: &dyn Progress,
) -> Result<ChangeReport, String> {
    let impact = compare(before, after, progress)?;
    let mut r = ChangeReport { from: sources.from.clone(), to: sources.to.clone(), ..Default::default() };

    // Equipment.
    let ids: BTreeSet<DeviceId> = before.devices.keys().chain(after.devices.keys()).copied().collect();
    let relabelled: BTreeMap<&str, &crate::change::Item> =
        impact.relabelled.iter().map(|i| (i.id.as_str(), i)).collect();
    for id in &ids {
        match (before.devices.get(id), after.devices.get(id)) {
            (None, Some(d)) => {
                r.equipment.push(line(id.0, "added", format!("{} ({})", d.tag, product_labels(after, d))));
                r.physical.push(line(id.0, "install", format!("install {} ({})", d.tag, product_labels(after, d))));
            }
            (Some(d), None) => {
                r.equipment.push(line(id.0, "removed", format!("{} ({})", d.tag, product_labels(before, d))));
                r.physical.push(line(id.0, "remove", format!("remove {}", d.tag)));
            }
            (Some(a), Some(b)) => {
                if a.parts != b.parts && !a.parts.is_empty() && !b.parts.is_empty() {
                    r.equipment.push(line(
                        id.0,
                        "replaced",
                        format!(
                            "{}: {} → {} (same device, tag, terminals and wiring)",
                            b.tag,
                            product_labels(before, a),
                            product_labels(after, b)
                        ),
                    ));
                    r.physical.push(line(
                        id.0,
                        "replace",
                        format!("replace {} with {}", b.tag, product_labels(after, b)),
                    ));
                } else if a.tag != b.tag {
                    r.equipment.push(line(id.0, "relabelled", format!("{} → {}", a.tag, b.tag)));
                } else if a != b {
                    let what = if a.parts != b.parts {
                        format!("{}: products {} → {}", b.tag, product_labels(before, a), product_labels(after, b))
                    } else {
                        format!("{}: data", b.tag)
                    };
                    r.equipment.push(line(id.0, "modified", what));
                }
                if a.tag != b.tag {
                    r.physical.push(line(id.0, "relabel", format!("relabel {} as {}", a.tag, b.tag)));
                }
                let (la, lb) = (device_location(before, a), device_location(after, b));
                if la != lb {
                    r.physical.push(line(id.0, "relocate", format!("move {} from {la} to {lb}", b.tag)));
                }
            }
            (None, None) => {}
        }
        if let Some(item) = relabelled.get(id.0.to_string().as_str())
            && before
                .devices
                .get(id)
                .is_some_and(|d| d.tag == after.devices.get(id).map(|x| x.tag.clone()).unwrap_or_default())
        {
            r.physical.push(line(id.0, "relabel", format!("relabel {} as {}", item.before, item.after)));
        }
    }
    // Layout positions moved.
    for (id, item) in &after.panel_items {
        if let (Some(old), ecad_model::PanelItemKind::Device { device }) = (before.panel_items.get(id), &item.kind)
            && (old.at != item.at || old.page != item.page)
            && before.devices.contains_key(device)
        {
            let tag = after.devices.get(device).map(|d| d.tag.clone()).unwrap_or_default();
            r.physical.push(line(device.0, "relocate", format!("move {tag} on the plate")));
        }
    }
    // M15: equipment placed on a layout (mounted, cut out on the door, set on the machine), and
    // cables routed or re-routed.
    for (id, item) in &after.panel_items {
        if before.panel_items.contains_key(id) {
            continue;
        }
        if let ecad_model::PanelItemKind::Device { device } = &item.kind {
            let tag = after.full_designation(*device);
            let page = after.pages.get(&item.page).map(|p| p.name.clone()).unwrap_or_default();
            let what = match after.panels.get(&item.page).map(|l| l.kind).unwrap_or_default() {
                ecad_model::LayoutKind::Plate => format!("mount {tag} on plate {page}"),
                ecad_model::LayoutKind::Door => format!("cut out the door for {tag} ({page})"),
                ecad_model::LayoutKind::Machine => format!("set {tag} on the machine ({page})"),
            };
            r.physical.push(line(device.0, "place", what));
        }
    }
    for (cable, route) in &after.cable_routes {
        if before.cable_routes.get(cable).map(|r| (&r.page, &r.points)) != Some((&route.page, &route.points))
            && route.page.is_some()
        {
            let l = after.cable_length(*cable);
            let length = l.total.map_or_else(|| "length unknown".to_owned(), |t| format!("{:.2} m", t / 1000.0));
            let verb =
                if before.cable_routes.get(cable).is_some_and(|r| r.page.is_some()) { "re-route" } else { "route" };
            r.physical.push(line(cable.0, verb, format!("{verb} cable {} ({length})", l.tag)));
        }
    }

    // Products.
    for p in &impact.products {
        let what = if p.after.is_empty() { p.before.clone() } else { p.after.clone() };
        r.products.push(line(&p.id, &p.change, what));
    }

    // Terminal reconciliation for replaced devices: terminals without a terminal of the new
    // products, with their wires, and every selection finding.
    let replaced: BTreeSet<DeviceId> = ids
        .iter()
        .filter(
            |id| matches!((before.devices.get(id), after.devices.get(id)), (Some(a), Some(b)) if a.parts != b.parts),
        )
        .copied()
        .collect();
    let after_ends = wire_ends(after);
    for id in &replaced {
        let Some(d) = after.devices.get(id) else { continue };
        let pattern: BTreeSet<String> =
            d.parts.iter().filter_map(|r| after.parts.get(&r.product)).flat_map(|p| p.terminal_pattern()).collect();
        if pattern.is_empty() {
            continue;
        }
        for t in after.terminals.values().filter(|t| t.device == *id) {
            if pattern.contains(&t.designation) && !t.unreconciled {
                continue;
            }
            let wires: Vec<String> = after_ends
                .iter()
                .filter(|(_, (f, to, _))| [f, to].into_iter().flatten().any(|e| *e == Endpoint::Terminal(t.id)))
                .map(|(w, (_, _, n))| if n.is_empty() { w.0.to_string() } else { n.clone() })
                .collect();
            let what = if wires.is_empty() {
                format!("{}:{} has no terminal on the new product", d.tag, t.designation)
            } else {
                format!(
                    "{}:{} has no terminal on the new product; kept with its wires ({}) until a person rewires or removes it",
                    d.tag,
                    t.designation,
                    wires.join(", ")
                )
            };
            r.reconciliation.push(line(t.id.0, "unmatched", what));
        }
        for issue in after.selection_issues(*id) {
            r.reconciliation.push(line(id.0, "selection", issue));
        }
    }
    for c in &impact.consequences {
        r.reconciliation.push(line("", "needs a person", c.clone()));
    }

    // Connectivity.
    let before_groups: BTreeSet<_> = before.terminals.values().map(|t| (t.device, t.group)).collect();
    let mut added_groups = BTreeSet::new();
    for terminal in after.terminals.values() {
        let group = (terminal.device, terminal.group);
        if before_groups.contains(&group) || !added_groups.insert(group) {
            continue;
        }
        let designation = format!("{}:{}", after.device_selector(terminal.device), terminal.designation);
        if let Some(channel) = &terminal.channel {
            let address =
                ecad_model::plc_address::canonical(&channel.address).unwrap_or_else(|| channel.address.clone());
            let key = Identifier::Address { address: address.clone() };
            let used_reservation =
                before.numbering.reserved.contains_key(&key) && !after.numbering.reserved.contains_key(&key);
            r.connectivity.push(line(
                terminal.id.0,
                "PLC channel added",
                format!("{designation} {address}").trim_end(),
            ));
            if used_reservation {
                r.connectivity.push(line(
                    terminal.id.0,
                    "reserved PLC address used",
                    format!("{address} on {designation}"),
                ));
            }
        } else {
            r.connectivity.push(line(terminal.group.0, "terminal added", designation));
        }
    }
    for cable in after.cables.values().filter(|cable| !before.cables.contains_key(&cable.id)) {
        r.connectivity.push(line(cable.id.0, "cable added", format!("{} ({} cores)", cable.tag, cable.cores)));
    }
    let before_ends = wire_ends(before);
    let wids: BTreeSet<_> = before_ends.keys().chain(after_ends.keys()).copied().collect();
    for w in wids {
        match (before_ends.get(&w), after_ends.get(&w)) {
            (None, Some((f, t, n))) => {
                let ends = format!(
                    "{} – {}",
                    f.map(|e| endpoint_label(after, &e)).unwrap_or_default(),
                    t.map(|e| endpoint_label(after, &e)).unwrap_or_default()
                );
                r.connectivity.push(line(w.0, "wire added", format!("{n} {ends}").trim().to_owned()));
                r.physical.push(line(w.0, "new wiring", format!("wire {n} {ends}").replace("  ", " ")));
            }
            (Some((f, t, n)), None) => {
                let ends = format!(
                    "{} – {}",
                    f.map(|e| endpoint_label(before, &e)).unwrap_or_default(),
                    t.map(|e| endpoint_label(before, &e)).unwrap_or_default()
                );
                r.connectivity.push(line(w.0, "wire removed", format!("{n} {ends}").trim().to_owned()));
                r.physical.push(line(w.0, "remove wiring", format!("wire {n} {ends}").replace("  ", " ")));
            }
            (Some((fa, ta, na)), Some((fb, tb, nb))) => {
                if ends_key(*fa, *ta) != ends_key(*fb, *tb) {
                    let show = |p: &Project, f: &Option<Endpoint>, t: &Option<Endpoint>| {
                        format!(
                            "{} – {}",
                            f.map(|e| endpoint_label(p, &e)).unwrap_or_default(),
                            t.map(|e| endpoint_label(p, &e)).unwrap_or_default()
                        )
                    };
                    let what = format!("{nb}: {} → {}", show(before, fa, ta), show(after, fb, tb));
                    r.connectivity.push(line(w.0, "rewired", what.clone()));
                    r.physical.push(line(w.0, "rewire", what));
                }
                if na != nb && !na.is_empty() {
                    r.physical.push(line(w.0, "relabel", format!("wire number {na} → {nb}")));
                }
            }
            (None, None) => {}
        }
    }
    // Potentials joined or split: nets compared by their wires.
    let nets = |p: &Project| {
        p.netlist()
            .nets
            .into_iter()
            .filter(|n| !n.wires.is_empty())
            .map(|n| (n.wires.iter().copied().collect::<BTreeSet<_>>(), n.names.clone()))
            .collect::<Vec<_>>()
    };
    let (nb, na) = (nets(before), nets(after));
    for (wires, names) in &na {
        let from: Vec<&(BTreeSet<_>, Vec<String>)> =
            nb.iter().filter(|(w, _)| w.intersection(wires).next().is_some()).collect();
        if from.len() > 1 {
            let labels: Vec<String> = from.iter().map(|(_, n)| n.join("/")).collect();
            r.connectivity.push(line(
                "",
                "potentials joined",
                format!("{} now one potential ({})", labels.join(" + "), names.join("/")),
            ));
        }
    }
    for (wires, names) in &nb {
        let into = na.iter().filter(|(w, _)| w.intersection(wires).next().is_some()).count();
        if into > 1 {
            r.connectivity.push(line("", "potential split", format!("{} split into {into}", names.join("/"))));
        }
    }
    for t in &impact.terminals {
        if t.change != "changed" {
            continue;
        }
        if !t.before.is_empty() && !t.after.is_empty() && t.before != t.after {
            r.physical.push(line(&t.id, "relabel", format!("terminal {} → {}", t.before, t.after)));
        }
    }

    // Drawings and reports.
    r.drawings = impact.pages.iter().map(|p| format!("page {p}")).collect();
    let reports_before: BTreeMap<&str, String> =
        ecad_reports::all_csv(before).map_err(|e| e.to_string())?.into_iter().collect();
    let reports_after: BTreeMap<&str, String> =
        ecad_reports::all_csv(after).map_err(|e| e.to_string())?.into_iter().collect();
    for name in reports_before.keys().chain(reports_after.keys()).collect::<BTreeSet<_>>() {
        if reports_before.get(name) != reports_after.get(name) {
            r.reports.push((*name).to_owned());
        }
    }

    // Safety.
    r.safety.extend(impact.safety_direct.iter().map(|s| format!("directly: {s}")));
    r.safety.extend(impact.safety_indirect.iter().map(|s| format!("indirectly: {s}")));

    // Checks.
    r.checks.extend(impact.checks.new_errors.iter().map(|c| format!("new error: {c}")));
    r.checks.extend(
        impact.checks.new.iter().filter(|c| !impact.checks.new_errors.contains(c)).map(|c| format!("new warning: {c}")),
    );
    r.checks.extend(impact.checks.resolved.iter().map(|c| format!("resolved: {c}")));

    // Pending installation, against the latest as-built.
    if let Some(built) = sources.as_built {
        r.pending = pending(built, after);
    }

    // Issued documents to reissue (D28).
    for (name, kind, bytes) in &sources.issued {
        match regenerate(after, kind) {
            Some(now) if now == *bytes => {}
            Some(_) => r.reissue.push(format!("{name} (its content would now differ)")),
            None => {
                if !matches!(kind.as_str(), k if k.starts_with("report:") || k.starts_with("drawings:")) {
                    r.reissue.push(format!("{name} (can't be regenerated to compare: review it)"));
                } else {
                    r.reissue.push(format!("{name} (no longer produced)"));
                }
            }
        }
    }
    r.impact = impact;
    Ok(r)
}

/// Each object's physical status against the latest as-built baseline (12.7): devices and
/// wires not installed yet, installed with a modification pending, or installed and to be
/// removed. Derived, never stored.
pub fn pending(as_built: &Project, working: &Project) -> Vec<Line> {
    let mut out = Vec::new();
    let ids: BTreeSet<DeviceId> = as_built.devices.keys().chain(working.devices.keys()).copied().collect();
    for id in ids {
        match (as_built.devices.get(&id), working.devices.get(&id)) {
            (None, Some(d)) => out.push(line(id.0, "not installed yet", d.tag.clone())),
            (Some(d), None) => out.push(line(id.0, "installed, removal pending", d.tag.clone())),
            (Some(_), Some(d)) => {
                if let Some(what) = device_differs(as_built, working, id) {
                    out.push(line(id.0, "installed, modification pending", format!("{} ({})", d.tag, what.join(", "))));
                }
            }
            (None, None) => {}
        }
    }
    let (eb, ew) = (wire_ends(as_built), wire_ends(working));
    for (w, (f, t, n)) in &ew {
        match eb.get(w) {
            None => out.push(line(w.0, "not installed yet", format!("wire {n} {}", ends_text(working, f, t)))),
            Some((fa, ta, _)) if ends_key(*fa, *ta) != ends_key(*f, *t) => {
                out.push(line(w.0, "installed, modification pending", format!("wire {n} rewired")))
            }
            _ => {}
        }
    }
    for (w, (f, t, n)) in &eb {
        if !ew.contains_key(w) {
            out.push(line(w.0, "installed, removal pending", format!("wire {n} {}", ends_text(as_built, f, t))));
        }
    }
    out
}

fn ends_text(p: &Project, f: &Option<Endpoint>, t: &Option<Endpoint>) -> String {
    format!(
        "{} – {}",
        f.map(|e| endpoint_label(p, &e)).unwrap_or_default(),
        t.map(|e| endpoint_label(p, &e)).unwrap_or_default()
    )
}

/// One device's physical status against the latest as-built baseline, for the inspector.
pub fn device_status(as_built: Option<&Project>, working: &Project, id: DeviceId) -> &'static str {
    let Some(built) = as_built else { return "no as-built baseline yet" };
    match (built.devices.contains_key(&id), working.devices.contains_key(&id)) {
        (false, true) => "not installed yet",
        (true, false) => "installed, removal pending",
        (true, true) if device_differs(built, working, id).is_some() => "installed, modification pending",
        (true, true) => "installed",
        (false, false) => "unknown",
    }
}
