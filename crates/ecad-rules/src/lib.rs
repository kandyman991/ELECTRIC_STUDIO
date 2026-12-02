//! Checks on the electrical model. They run on every change in the editor and with
//! `ecad check` in the CLI, and only read the model: fixing what they find is up to the user.
//!
//! Some mistakes never reach here because the model refuses them outright: duplicate device
//! tags, wire numbers, terminal and channel numbers, PLC addresses and symbols, wires to a point
//! that is already wired.

pub mod release;
use ecad_model::{ConnectionId, ConnectionRef, FunctionId, PageId, Point, Project, Role};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// The drawing is wrong: fix before building.
    Error,
    /// Probably unfinished or worth a second look.
    Warning,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        }
    }
}

/// What a check points at, so the editor can show and select it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "id", rename_all = "camelCase")]
pub enum Target {
    Function(FunctionId),
    Connection(ConnectionId),
    /// A rail, duct or device footprint on a layout page.
    PanelItem(ecad_model::PanelItemId),
    Requirement(ecad_model::requirements::RequirementId),
    /// A layout page as a whole (M15: `plate-full`, not placed yet, incomplete routes).
    Page(PageId),
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Check {
    /// Stable rule name, e.g. `unconnected-point`. See [`RULES`].
    pub rule: &'static str,
    pub severity: Severity,
    pub message: String,
    pub target: Target,
    pub page: PageId,
    /// Page and column, e.g. `2.4`.
    pub location: String,
}

/// Every rule, with its severity and what it looks for.
pub const RULES: &[(&str, Severity, &str)] = &[
    ("requirement-input", Severity::Error, "Equipment requirement data is missing, invalid or unresolved"),
    ("requirement-verification", Severity::Warning, "Equipment requirement data needs current person verification"),
    ("requirement-selection", Severity::Error, "Equipment requirement has missing or incompatible product selections"),
    ("potential-clash", Severity::Error, "Differently named potentials (L+ and M) are connected"),
    (
        "wire-end-missing",
        Severity::Error,
        "A wire ends on a connection point its symbol no longer has: the netlist is incomplete",
    ),
    ("wire-number-shared", Severity::Error, "One wire number is used on two different potentials"),
    (
        "wire-numbers-differ",
        Severity::Warning,
        "With one number per potential: a potential's wires carry different numbers",
    ),
    ("unconnected-point", Severity::Warning, "A connection point has no wire"),
    ("junction-unused", Severity::Warning, "A junction joins fewer than three wires"),
    (
        "shared-designation",
        Severity::Warning,
        "Two drawn points of one device print the same designation (drawn twice, or numbered twice?); they are kept apart until reconciled",
    ),
    (
        "junction-drawn-twice",
        Severity::Warning,
        "A junction is drawn more than once (only possible behind the commands' back)",
    ),
    (
        "mixed-logical-roles",
        Severity::Warning,
        "A node is drawn with a symbol of another kind (only possible behind the commands' back)",
    ),
    ("lonely-interruption", Severity::Warning, "An interruption point has no partner with the same name"),
    ("wire-unnumbered", Severity::Warning, "A wire has no number"),
    ("missing-part", Severity::Warning, "A device has no catalogue part, so it is missing from the BOM"),
    (
        "unresolved-selection",
        Severity::Warning,
        "A device uses a generic or placeholder product: the BOM shows it to be selected and release is blocked",
    ),
    (
        "unreconciled-terminal",
        Severity::Warning,
        "A terminal a product replacement left unmatched: map, accept or remove it explicitly",
    ),
    (
        "stale-dimension",
        Severity::Warning,
        "A dimension's measured geometry changed since it was placed: it shows a value for points no longer on that geometry (reconcile, detach or edit it); release is blocked",
    ),
    ("missing-object", Severity::Error, "A product's pinned library revision or asset is missing or damaged"),
    (
        "incompatible-selection",
        Severity::Warning,
        "A device's selected product isn't compatible with its design definition (or a draft accepted findings): release is blocked",
    ),
    (
        "unverified-data",
        Severity::Warning,
        "Product data that needs a person's verification (imported, suggested, or on a safety-related device) has none",
    ),
    ("plc-no-address", Severity::Warning, "A PLC channel has no address"),
    (
        "contact-not-on-part",
        Severity::Warning,
        "A contact's numbers aren't on any contact block of its device's parts (too many contacts drawn?)",
    ),
    ("cable-cores", Severity::Warning, "A cable carries more wires than it has cores"),
    ("overlap", Severity::Warning, "Two symbols overlap on a page"),
    (
        "wire-overlap",
        Severity::Warning,
        "Two wires run on top of each other, side by side too close, or line up end to end",
    ),
    ("wire-through-symbol", Severity::Warning, "A wire runs through or along a symbol it isn't connected to"),
    // M15 layout rules (ecad_model::layouts::RULES): blocking ones are errors, so the common
    // release gate blocks on them; the others are warnings.
    ("plate-full", Severity::Error, "Equipment for a plate fits nowhere on it without moving what is placed"),
    ("rail-full", Severity::Error, "The devices on a DIN rail need more length than the rail has"),
    ("panel-overlap", Severity::Warning, "Two devices, components or locations overlap on a layout"),
    ("panel-off-plate", Severity::Warning, "Something sticks out of its layout or into its margin"),
    ("layout-clearance", Severity::Warning, "A device or component lies inside another's product clearance"),
    (
        "invalid-mounting",
        Severity::Error,
        "A device is mounted in a way its product doesn't allow (off a rail, a door device on a plate)",
    ),
    (
        "invalid-cutout",
        Severity::Error,
        "A door cut-out leaves the usable door area, overlaps another or is larger than its front",
    ),
    (
        "missing-geometry",
        Severity::Warning,
        "A placed device, component or location has no product size (or a door device no cut-out)",
    ),
    ("unplaced", Severity::Warning, "Equipment that belongs on a layout is not placed yet"),
    (
        "route-incomplete",
        Severity::Warning,
        "A cable to equipment on a machine layout has no complete route: its length is unknown",
    ),
    (
        "mechanical-not-in-bom",
        Severity::Warning,
        "A mechanical component on a layout is not among its location's products",
    ),
    ("layout-location", Severity::Warning, "A layout or a location item names no location, or one that doesn't fit"),
    ("wire-not-drawn", Severity::Warning, "A wire joins two ends but isn't drawn on any page yet"),
    (
        "location-box-mismatch",
        Severity::Warning,
        "A device is drawn in a location box but installed somewhere else, or nowhere (M8)",
    ),
    ("unassigned-device", Severity::Warning, "The project has sections or locations, but a drawn device is in none"),
    (
        "ambiguous-designation",
        Severity::Error,
        "Two devices are named alike by tag or full designation (only in a project damaged outside Electric Studio)",
    ),
    (
        "tag-embeds-structure",
        Severity::Warning,
        "A device in a section or location also carries `=` or `+` in its tag, so its designation prints them twice",
    ),
];

fn severity(rule: &str) -> Severity {
    RULES.iter().find(|(r, ..)| *r == rule).map_or(Severity::Warning, |(_, s, _)| *s)
}

struct Out<'a> {
    project: &'a Project,
    checks: Vec<Check>,
}

impl Out<'_> {
    fn at_function(&mut self, rule: &'static str, f: FunctionId, message: String) {
        let Ok(func) = self.project.function(f) else { return };
        let location = self.project.function_location(f).unwrap_or_default();
        let page = func.page;
        self.checks.push(Check {
            rule,
            severity: severity(rule),
            message,
            target: Target::Function(f),
            page,
            location,
        });
    }

    fn at_connection(&mut self, rule: &'static str, c: ConnectionId, message: String) {
        let project = self.project;
        let (page, location) = if let Ok(conn) = project.connection(c) {
            let Ok(from) = project.function(conn.from.function) else { return };
            (from.page, project.location(from.page, from.position).unwrap_or_default())
        } else if let Some(w) = project.undrawn.get(&c) {
            let connectivity = project.connectivity();
            let page = [w.from, w.to]
                .iter()
                .find_map(|e| {
                    connectivity.drawings(*e).first().and_then(|r| project.function(r.function).ok()).map(|f| f.page)
                })
                .or_else(|| project.pages_in_order().first().map(|p| p.id))
                .unwrap_or_else(|| PageId::from_u128(0));
            (page, String::new())
        } else {
            return;
        };
        self.checks.push(Check {
            rule,
            severity: severity(rule),
            message,
            target: Target::Connection(c),
            page,
            location,
        });
    }
}

/// The component-library checks (M9): unresolved selections, unreconciled terminals, missing
/// objects, unverified data. Each at the device's first drawing; release validation lists
/// undrawn ones too.
fn products(out: &mut Out) {
    let p = out.project;
    // Each device's first drawing, found once.
    let mut firsts: std::collections::BTreeMap<ecad_model::DeviceId, ecad_model::FunctionId> =
        std::collections::BTreeMap::new();
    for f in p.functions.values() {
        let e = firsts.entry(f.device).or_insert(f.id);
        if f.id < *e {
            *e = f.id;
        }
    }
    let first = |d: ecad_model::DeviceId| firsts.get(&d).copied();
    for u in p.unresolved_selections() {
        if let Some(f) = first(u.device) {
            out.at_function("unresolved-selection", f, format!("{} is to be selected: {}", u.designation, u.why));
        }
    }
    for (name, id, designation) in p.unreconciled_terminals() {
        let Some(t) = p.terminals.get(&id) else { continue };
        let drawn = p.functions.values().filter(|f| f.terminals.values().any(|x| *x == id)).map(|f| f.id).min();
        if let Some(f) = drawn.or_else(|| first(t.device)) {
            out.at_function("unreconciled-terminal", f, format!("{name}:{designation} has no terminal of its product"));
        }
    }
    for d in p.devices.values() {
        let issues = p.selection_issues(d.id);
        if let (false, Some(f)) = (issues.is_empty(), first(d.id)) {
            out.at_function(
                "incompatible-selection",
                f,
                format!("{}: {}", p.full_designation(d.id), issues.join("; ")),
            );
        }
    }
    let missing = p.missing_objects();
    let unverified = p.unverified_required();
    for d in p.devices.values() {
        let Some(f) = first(d.id) else { continue };
        for r in &d.parts {
            let Some(part) = p.parts.get(&r.product) else { continue };
            let label = part.label();
            for (_, what) in missing.iter().filter(|(l, _)| *l == label) {
                let tag = p.device_selector(d.id);
                out.at_function("missing-object", f, format!("{tag}: {label}'s {what} is missing or damaged"));
            }
            let fields: Vec<&str> =
                unverified.iter().filter(|(l, _, _)| *l == label).map(|(_, f, _)| f.as_str()).collect();
            if !fields.is_empty() {
                out.at_function(
                    "unverified-data",
                    f,
                    format!("{}: {label} has unverified {}", p.device_selector(d.id), fields.join(", ")),
                );
            }
        }
    }
}

impl Out<'_> {
    /// A layout page as a whole, located by its name.
    fn at_page(&mut self, rule: &'static str, page: PageId, message: String) {
        let location = self.project.page(page).map(|p| p.name.clone()).unwrap_or_default();
        self.checks.push(Check { rule, severity: severity(rule), message, target: Target::Page(page), page, location });
    }

    /// Located by the layout page's name.
    fn at_panel(&mut self, rule: &'static str, id: ecad_model::PanelItemId, message: String) {
        let Some(item) = self.project.panel_items.get(&id) else { return };
        let location = self.project.page(item.page).map(|p| p.name.clone()).unwrap_or_default();
        self.checks.push(Check {
            rule,
            severity: severity(rule),
            message,
            target: Target::PanelItem(id),
            page: item.page,
            location,
        });
    }
}

fn point(project: &Project, r: &ConnectionRef) -> String {
    project.describe(r).map(|(tag, p)| if p.is_empty() { tag } else { format!("{tag}:{p}") }).unwrap_or_default()
}

/// A junction: a bridged symbol whose points all sit in one place.
fn is_junction(project: &Project, f: FunctionId) -> bool {
    project
        .function(f)
        .and_then(|f| project.symbol(&f.symbol))
        .is_ok_and(|s| s.bridged && s.connection_points.len() > 2)
}

/// What the derived connectivity couldn't decide (`ecad_model::connectivity`), at the first
/// drawing of each point involved after the first.
fn ambiguities(out: &mut Out) {
    use ecad_model::connectivity::Ambiguity;
    let c = out.project.connectivity();
    for a in &c.ambiguities {
        match a {
            Ambiguity::SharedDesignation { device, designation, terminals, .. } => {
                let tag = out.project.device_selector(*device);
                let places: Vec<String> = terminals
                    .iter()
                    .filter_map(|t| c.terminals.get(t)?.drawings.first())
                    .map(|r| out.project.function_location(r.function).unwrap_or_default())
                    .collect();
                let message = format!("{tag}:{designation} is drawn at {} as different points", places.join(", "));
                let firsts: Vec<FunctionId> = terminals
                    .iter()
                    .skip(1)
                    .filter_map(|t| c.terminals.get(t)?.drawings.first())
                    .map(|r| r.function)
                    .collect();
                for f in firsts {
                    out.at_function("shared-designation", f, message.clone());
                }
            }
            Ambiguity::MixedLogicalRoles { node } => {
                let tag = c.nodes.get(node).map(|n| n.name.clone()).unwrap_or_default();
                let message = format!("{tag} is drawn with a symbol of another kind of node");
                if let Some(r) = c.nodes.get(node).and_then(|n| n.drawings.first()) {
                    out.at_function("mixed-logical-roles", r.function, message);
                }
            }
            Ambiguity::JunctionDrawnTwice { drawings, .. } => {
                let message = format!("A junction is drawn {} times", drawings.len());
                for f in drawings.iter().skip(1) {
                    out.at_function("junction-drawn-twice", *f, message.clone());
                }
            }
        }
    }
}

/// Machine structure (M8): devices against the boxes they are drawn in, and against the tree.
fn structure(out: &mut Out) {
    let p = out.project;
    if let Err(ecad_model::ModelError::AmbiguousDesignation(name, a, b)) = p.check_designations() {
        // Reported at the first drawing of either device.
        let at = [b, a].into_iter().find_map(|id| p.functions_of(id).min_by_key(|f| f.id));
        if let Some(f) = at {
            let id = f.id;
            out.at_function("ambiguous-designation", id, format!("`{name}` names two devices"));
        }
    }
    let mut devices: Vec<&ecad_model::Device> = p.devices.values().collect();
    devices.sort_by(|a, b| a.tag.cmp(&b.tag));
    for d in devices {
        let Some(first) = p.functions_of(d.id).min_by_key(|f| f.id) else { continue };
        let first = first.id;
        // A tag that writes its structure as text (`=M2-K1`) says where it belongs: a
        // proposal from tags assigns it; it isn't reported as unassigned.
        let textual = d.tag.starts_with(['=', '+']);
        let tag = p.device_selector(d.id);
        if !p.structure.sections.is_empty() && d.section.is_none() && !textual {
            out.at_function("unassigned-device", first, format!("{tag} is in no section"));
        }
        if !p.structure.locations.is_empty() && d.location.is_none() && !textual {
            out.at_function("unassigned-device", first, format!("{tag} has no location"));
        }
        if (d.section.is_some() && d.tag.contains('=')) || (d.location.is_some() && d.tag.contains('+')) {
            let message = format!("{tag} carries its structure in its tag too: {}", p.full_designation(d.id));
            out.at_function("tag-embeds-structure", first, message);
        }
        let mut drawings: Vec<&ecad_model::Function> = p.functions_of(d.id).collect();
        drawings.sort_by_key(|f| f.id);
        for f in drawings {
            let linked = p.boxes_on(f.page).filter(|b| b.contains(f.position)).filter_map(|b| b.location);
            for l in linked {
                if d.location.is_some_and(|at| p.location_within(at, l)) {
                    continue;
                }
                let at = d.location.map(|l| p.location_designation(l));
                let message = match at {
                    Some(at) => format!("{tag} is drawn in {} but installed at {at}", p.location_designation(l)),
                    None => format!("{tag} is drawn in {} but has no location", p.location_designation(l)),
                };
                out.at_function("location-box-mismatch", f.id, message);
            }
        }
    }
}

/// Wires whose ends the netlist couldn't resolve.
fn unresolved_ends(out: &mut Out) {
    for u in out.project.netlist().unresolved {
        let tag = out.project.function(u.end.function).ok().map(|f| out.project.drawing_selector(f));
        let message =
            format!("A wire ends on {}:{}, which its symbol no longer has", tag.unwrap_or_default(), u.end.point);
        out.at_connection("wire-end-missing", u.wire, message);
    }
}

fn requirements(out: &mut Out) {
    use ecad_model::requirements::{ParameterRef, RequirementId};
    let project = out.project;
    let mut add = |id, rule, location: &str, message: String| {
        out.checks.push(Check {
            rule,
            severity: severity(rule),
            message,
            target: Target::Requirement(id),
            page: PageId::from_u128(0),
            location: location.to_owned(),
        });
    };
    if let Err(error) = project.requirements.validate(project) {
        add(RequirementId::from_u128(0), "requirement-input", "Equipment requirements", error.to_string());
        return;
    }
    let mut links = std::collections::BTreeMap::<_, Vec<_>>::new();
    let safety = project.safety_requirements();
    for (&device, &requirement) in &project.requirements.device_links {
        links.entry(requirement).or_default().push(device);
    }
    for requirement in project.requirements.items.values() {
        let id = requirement.id;
        let location = format!("{} · {}", project.section_designation(requirement.section), id.0);
        for issue in project.requirement_input_issues(requirement) {
            add(id, "requirement-input", &location, issue);
        }
        for (key, parameter) in &requirement.parameters {
            let reference = ParameterRef { requirement: id, parameter: key.clone() };
            if parameter.needs_verification(&project.verification, safety.contains(&id))
                && !project.requirements.verification_matches(&reference).unwrap_or(false)
            {
                add(id, "requirement-verification", &location, format!("{key} needs current person verification"));
            }
        }
        let devices = links.get(&id).map(Vec::as_slice).unwrap_or_default();
        if devices.len() != requirement.quantity as usize {
            add(
                id,
                "requirement-selection",
                &location,
                format!("{} equipment devices required, {} linked", requirement.quantity, devices.len()),
            );
        }
        for device in devices {
            let Ok(entry) = project.device(*device) else { continue };
            let label = project.device_selector(*device);
            let Some(selected) =
                entry.selection.as_ref().filter(|s| entry.parts.iter().any(|r| r.product == s.product))
            else {
                add(id, "requirement-selection", &location, format!("{label} needs an explicit product selection"));
                continue;
            };
            for issue in project.requirement_product_issues(*device, selected.product) {
                add(id, "requirement-selection", &location, format!("{label}: {issue}"));
            }
        }
    }
}

/// Run every check, errors first, then by page and column.
pub fn check(project: &Project) -> Vec<Check> {
    let mut out = Out { project, checks: Vec::new() };
    potential_clashes(&mut out);
    wire_numbers(&mut out);
    unconnected(&mut out);
    lonely_interruptions(&mut out);
    undrawn_wires(&mut out);
    ambiguities(&mut out);
    unresolved_ends(&mut out);
    for (_, page, reason) in project.stale_dimensions() {
        out.at_page("stale-dimension", page, format!("A dimension is stale: {reason}"));
    }
    for c in project.connections.values() {
        if c.wire_number.is_none() {
            let message = format!("Wire {} – {} has no number", point(project, &c.from), point(project, &c.to));
            out.at_connection("wire-unnumbered", c.id, message);
        }
    }
    for d in project.devices.values() {
        if d.parts.is_empty()
            && project.needs_part(d.id)
            && let Some(f) = project.functions_of(d.id).next()
        {
            let tag = project.device_selector(d.id);
            out.at_function("missing-part", f.id, format!("{tag} has no part"));
        }
    }
    for f in project.functions.values() {
        if matches!(project.role(f.id), Ok(Role::PlcChannel { .. }))
            && project.property(f, ecad_model::ADDRESS).is_empty()
        {
            let n = project.drawing_number(f.id).unwrap_or_default();
            let tag = project.drawing_selector(f);
            out.at_function("plc-no-address", f.id, format!("{tag}:{n} has no PLC address"));
        }
    }
    structure(&mut out);
    products(&mut out);
    requirements(&mut out);
    overlaps(&mut out);
    wire_layout(&mut out);
    contacts_on_parts(&mut out);
    panels(&mut out);
    for cable in project.cables.values() {
        let wires: Vec<ConnectionId> = project
            .connections
            .values()
            .filter(|c| c.spec.cable.as_ref().is_some_and(|k| k.cable == cable.id))
            .map(|c| c.id)
            .chain(
                project
                    .undrawn
                    .values()
                    .filter(|w| w.spec.cable.as_ref().is_some_and(|k| k.cable == cable.id))
                    .map(|w| w.id),
            )
            .collect();
        if cable.cores > 0
            && wires.len() > cable.cores as usize
            && let Some(w) = wires.first()
        {
            let message = format!("Cable {} has {} cores but carries {} wires", cable.tag, cable.cores, wires.len());
            out.at_connection("cable-cores", *w, message);
        }
    }

    let order: BTreeMap<PageId, usize> = project.pages_in_order().iter().enumerate().map(|(i, p)| (p.id, i)).collect();
    // Sorted by where they are: column, then row, as a reader scans a page.
    let place = |c: &Check| {
        let f = match c.target {
            Target::Function(f) => Some(f),
            Target::Connection(id) => project.connection(id).ok().map(|c| c.from.function),
            Target::PanelItem(_) | Target::Requirement(_) | Target::Page(_) => None,
        };
        let at = f.and_then(|f| project.function(f).ok()).map_or(Point::ZERO, |f| f.position);
        (project.sheet.column_of(at), project.sheet.row_of(at).unwrap_or(0))
    };
    let mut checks = out.checks;
    checks.sort_by(|a, b| {
        (a.severity, order.get(&a.page), place(a), &a.message).cmp(&(
            b.severity,
            order.get(&b.page),
            place(b),
            &b.message,
        ))
    });
    checks
}

fn wire_numbers(out: &mut Out) {
    let project = out.project;
    let potentials = project.potentials();
    let mut owner: BTreeMap<&str, (usize, ConnectionId)> = BTreeMap::new();
    let mut reported = BTreeSet::new();
    for (i, p) in potentials.iter().enumerate() {
        let mut numbers: Vec<(&str, ConnectionId)> =
            p.connections.iter().filter_map(|c| project.wire_number(*c).map(|n| (n, *c))).collect();
        numbers.sort();
        let distinct: BTreeSet<&str> = numbers.iter().map(|(n, _)| *n).collect();
        if project.naming.wire_numbering == ecad_model::WireNumbering::PerPotential && distinct.len() > 1 {
            let list = distinct.iter().copied().collect::<Vec<_>>().join(", ");
            if let Some((_, c)) = numbers.first() {
                out.at_connection("wire-numbers-differ", *c, format!("One potential carries wire numbers {list}"));
            }
        }
        for (n, c) in numbers {
            match owner.get(n) {
                None => {
                    owner.insert(n, (i, c));
                }
                Some((j, _)) if *j != i && reported.insert(n) => {
                    out.at_connection("wire-number-shared", c, format!("Wire number {n} is used on two potentials"));
                }
                _ => {}
            }
        }
    }
}

fn potential_clashes(out: &mut Out) {
    for p in out.project.potentials() {
        let Some(message) = p.conflict() else { continue };
        let message = format!("Potentials {message}");
        if let Some(c) = p.connections.first() {
            out.at_connection("potential-clash", *c, message);
        } else if let Some(r) = p.points.first() {
            out.at_function("potential-clash", r.function, message);
        }
    }
}

fn unconnected(out: &mut Out) {
    let project = out.project;
    let mut wired: BTreeMap<FunctionId, BTreeSet<&str>> = BTreeMap::new();
    for c in project.connections.values() {
        for r in [&c.from, &c.to] {
            wired.entry(r.function).or_default().insert(r.point.as_str());
        }
    }
    for f in project.functions.values() {
        let Ok(sym) = project.symbol(&f.symbol) else { continue };
        let used = wired.get(&f.id);
        let count = used.map_or(0, BTreeSet::len);
        if is_junction(project, f.id) {
            if count < 3 {
                let tag = project.drawing_selector(f);
                let message = format!("Junction {tag} joins {count} wire{}", if count == 1 { "" } else { "s" });
                out.at_function("junction-unused", f.id, message);
            }
            continue;
        }
        for cp in &sym.connection_points {
            if !used.is_some_and(|u| u.contains(cp.name.as_str())) {
                let message = format!("{} is not connected", point(project, &ConnectionRef::new(f.id, &cp.name)));
                out.at_function("unconnected-point", f.id, message);
            }
        }
    }
}

/// Wires not drawn yet (D1): listed, at the first page one of their ends is drawn on.
fn undrawn_wires(out: &mut Out) {
    let project = out.project;
    for w in project.undrawn.values() {
        let end = |e| {
            let (tag, d) = project.describe_end(e);
            if d.is_empty() { tag } else { format!("{tag}:{d}") }
        };
        let name = w.wire_number.clone().unwrap_or_else(|| "A wire".into());
        out.at_connection(
            "wire-not-drawn",
            w.id,
            format!("{name} from {} to {} is not drawn yet", end(&w.from), end(&w.to)),
        );
        if w.wire_number.is_none() {
            out.at_connection("wire-unnumbered", w.id, format!("Wire {} – {} has no number", end(&w.from), end(&w.to)));
        }
    }
}

fn lonely_interruptions(out: &mut Out) {
    let project = out.project;
    // An interruption node's drawings (D1): bound by id, not by name.
    let mut drawings: BTreeMap<ecad_model::NodeId, Vec<FunctionId>> = BTreeMap::new();
    for f in project.functions.values() {
        if project.role(f.id) == Ok(Role::Interruption)
            && let Some(n) = f.node
        {
            drawings.entry(n).or_default().push(f.id);
        }
    }
    for fs in drawings.values() {
        if let [only] = fs.as_slice() {
            let tag = project.function(*only).map(|f| project.drawing_selector(f)).unwrap_or_default();
            out.at_function("lonely-interruption", *only, format!("Interruption point {tag} has no partner"));
        }
    }
}

/// Layout pages: footprints that overlap or leave the plate, and devices drawn at a guessed size.
/// The M15 layout findings (ecad_model::layouts), each at its first item or its page.
fn panels(out: &mut Out) {
    for f in out.project.layout_findings() {
        match f.items.first() {
            Some(id) => out.at_panel(f.rule, *id, f.message),
            None => out.at_page(f.rule, f.page, f.message),
        }
    }
}

/// Contacts drawn for a device whose parts list contact blocks must be one of those blocks (or
/// one side of a changeover block).
fn contacts_on_parts(out: &mut Out) {
    let project = out.project;
    for d in project.devices.values() {
        let blocks = project.contact_blocks_of(d.id);
        if blocks.is_empty() {
            continue;
        }
        for f in project.functions_of(d.id) {
            let Ok(Role::Contact { kind }) = project.role(f.id) else { continue };
            if kind == ecad_model::ContactKind::Power {
                continue;
            }
            let Ok(sym) = project.symbol(&f.symbol) else { continue };
            let numbers: Vec<&str> = sym.connection_points.iter().map(|cp| project.designation(f, &cp.name)).collect();
            let fits = blocks.iter().any(|b| {
                let b: Vec<&str> = b.iter().map(String::as_str).collect();
                numbers == b || matches!(b.as_slice(), [c, nc, no] if numbers == [*c, *no] || numbers == [*c, *nc])
            });
            if !fits {
                let list = blocks.iter().map(|b| b.join("-")).collect::<Vec<_>>().join(" ");
                let tag = project.device_selector(d.id);
                let message = format!("{tag} contact {} isn't on its parts ({list})", numbers.join("-"));
                out.at_function("contact-not-on-part", f.id, message);
            }
        }
    }
}

/// Wires that a reader could take for one another or for part of a symbol ("Tidy wires" in the
/// editor fixes most).
fn wire_layout(out: &mut Out) {
    let project = out.project;
    let wire = |c: ConnectionId| {
        project.connections.get(&c).map_or_else(String::new, |w| match &w.wire_number {
            Some(n) => n.clone(),
            None => format!("{} – {}", point(project, &w.from), point(project, &w.to)),
        })
    };
    for page in project.pages.keys() {
        for clash in project.wire_clashes(*page) {
            match clash {
                ecad_model::layout::WireClash::Overlap { a, b, .. } => {
                    let message = format!("Wire {} runs on or close to wire {}", wire(a), wire(b));
                    out.at_connection("wire-overlap", a, message);
                }
                ecad_model::layout::WireClash::ThroughSymbol { wire: w, function, .. } => {
                    let tag = project.function(function).map(|f| project.drawing_selector(f)).unwrap_or_default();
                    out.at_connection("wire-through-symbol", w, format!("Wire {} runs through {tag}", wire(w)));
                }
            }
        }
    }
}

fn overlaps(out: &mut Out) {
    let project = out.project;
    // Symbols may touch (a contact's stub on a terminal's) but not cross.
    const SLACK: f64 = 0.5;
    for page in project.pages.keys() {
        let boxes: Vec<(FunctionId, Point, Point)> = project
            .functions_on(*page)
            .filter(|f| !is_junction(project, f.id))
            .filter_map(|f| {
                let (lo, hi) = project.function_bounds(f.id).ok()??;
                Some((f.id, Point::new(lo.x + SLACK, lo.y + SLACK), Point::new(hi.x - SLACK, hi.y - SLACK)))
            })
            .collect();
        for (i, (a, alo, ahi)) in boxes.iter().enumerate() {
            for (b, blo, bhi) in &boxes[i + 1..] {
                if alo.x < bhi.x && blo.x < ahi.x && alo.y < bhi.y && blo.y < ahi.y {
                    let tag = |f: &FunctionId| {
                        let n = project.drawing_number(*f).map(|n| format!(":{n}")).unwrap_or_default();
                        project.function(*f).map(|f| format!("{}{n}", project.drawing_selector(f))).unwrap_or_default()
                    };
                    out.at_function("overlap", *a, format!("{} overlaps {}", tag(a), tag(b)));
                }
            }
        }
    }
}

/// `error 1.3  -K1:A1 is not connected`, one line per check.
pub fn summary(checks: &[Check]) -> String {
    checks.iter().map(|c| format!("{:<7} {:<6} {}\n", c.severity.as_str(), c.location, c.message)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ecad_model::{Command, Connection, sample};

    fn rules(checks: &[Check]) -> Vec<String> {
        checks.iter().map(|c| format!("{} {} {}", c.rule, c.location, c.message)).collect()
    }

    #[test]
    fn the_finished_start_circuit_is_clean() {
        let p = sample::start_circuit().unwrap();
        assert_eq!(rules(&check(&p)), Vec::<String>::new());
    }

    #[test]
    fn structure_checks_compare_devices_with_boxes_and_the_tree() {
        use ecad_model::structure::{Location, LocationKind, Section};
        use ecad_model::{LocationId, SectionId};
        let mut p = sample::start_circuit().unwrap();
        assert!(check(&p).iter().all(|c| !matches!(c.rule, "unassigned-device" | "location-box-mismatch")));
        let (sec, cab, door) = (SectionId::new(), LocationId::new(), LocationId::new());
        p.apply(Command::AddSection(Section::new(sec, "CONV", None))).unwrap();
        p.apply(Command::AddLocation(Location::new(cab, "CAB", None, LocationKind::Cabinet))).unwrap();
        p.apply(Command::AddLocation(Location::new(door, "D", Some(cab), LocationKind::Door))).unwrap();
        let k1 = p.function(sample::K1_COIL).unwrap().clone();
        let at = k1.position;
        let b = ecad_model::LocationBox {
            id: ecad_model::BoxId::new(),
            page: k1.page,
            min: ecad_model::Point::new(at.x - 10.0, at.y - 10.0),
            max: ecad_model::Point::new(at.x + 10.0, at.y + 10.0),
            label: String::new(),
            location: Some(door),
        };
        p.apply(Command::AddBox(b)).unwrap();
        let found = |p: &Project, rule: &str, text: &str| {
            check(p).iter().any(|c| c.rule == rule && c.message.contains(text) && c.severity == Severity::Warning)
        };
        assert!(found(&p, "unassigned-device", "-K1 is in no section"));
        assert!(found(&p, "location-box-mismatch", "-K1 is drawn in +CAB.D but has no location"));
        p.apply(Command::AssignDevice { device: k1.device, section: Some(sec), location: Some(cab) }).unwrap();
        assert!(found(&p, "location-box-mismatch", "-K1 is drawn in +CAB.D but installed at +CAB"));
        p.apply(Command::AssignDevice { device: k1.device, section: Some(sec), location: Some(door) }).unwrap();
        assert!(!found(&p, "location-box-mismatch", "-K1"));
        assert!(!found(&p, "unassigned-device", "-K1"));
        p.apply(Command::RenameDevice { id: k1.device, tag: "=X-K1".into() }).unwrap();
        assert!(found(&p, "tag-embeds-structure", "=CONV+CAB.D=X-K1"));
    }

    #[test]
    fn finds_each_kind_of_problem() {
        let mut p = sample::with_plc().unwrap();
        // Connect L+ to M through a new wire: a clash.
        let w1 = p.connections.values().find(|c| c.wire_number.as_deref() == Some("W1")).unwrap().clone();
        p.apply(Command::Disconnect(w1.id)).unwrap();
        let m = ConnectionRef::new(ecad_model::FunctionId::from_u128(0x204), "1");
        p.apply(Command::Disconnect(p.connection_at(&m).unwrap().id)).unwrap();
        p.apply(Command::Connect(Connection {
            bend: None,
            id: ConnectionId::new(),
            from: w1.from.clone(),
            to: m,
            wire_number: None,
            spec: Default::default(),
        }))
        .unwrap();
        // An analog channel without an address.
        let ai = ecad_model::FunctionId::from_u128(0x216);
        p.apply(Command::SetProperties { id: ai, properties: Default::default() }).unwrap();
        let checks = check(&p);
        let found: BTreeSet<&str> = checks.iter().map(|c| c.rule).collect();
        for (rule, ..) in RULES {
            // Covered by their own tests.
            let elsewhere = [
                "lonely-interruption",
                "overlap",
                "wire-number-shared",
                "wire-numbers-differ",
                "cable-cores",
                "contact-not-on-part",
                "panel-overlap",
                "panel-off-plate",
                "panel-no-size",
                "shared-designation",
                "junction-drawn-twice",
                "mixed-logical-roles",
                "wire-end-missing",
                "wire-not-drawn",
                "location-box-mismatch",
                "unassigned-device",
                "ambiguous-designation",
                "tag-embeds-structure",
                // M9: the_component_library_checks_and_release_blockers.
                "unresolved-selection",
                "unreconciled-terminal",
                "missing-object",
                "unverified-data",
                "incompatible-selection",
                // M11: the conveyor requirements acceptance in ecad-acceptance.
                "requirement-input",
                "requirement-selection",
                "requirement-verification",
                // M15: ecad_model::layouts tests and the layout acceptance in ecad-acceptance.
                "plate-full",
                "rail-full",
                "layout-clearance",
                "invalid-mounting",
                "invalid-cutout",
                "missing-geometry",
                "unplaced",
                "route-incomplete",
                "mechanical-not-in-bom",
                "layout-location",
                // C1: ecad-editor's CAD tool tests and the C1 acceptance in ecad-acceptance.
                "stale-dimension",
            ];
            if !elsewhere.contains(rule) {
                assert!(found.contains(rule), "{rule} missing from {:#?}", rules(&checks));
            }
        }
        assert_eq!(checks[0].rule, "potential-clash", "errors first");
        assert_eq!(checks[0].message, "Potentials L+ and M are connected to each other");
        assert!(
            rules(&checks).contains(&"unconnected-point 1.1 -X2:1 is not connected".to_owned())
                || rules(&checks).iter().any(|r| r.ends_with("-X2:1 is not connected")),
            "{:#?}",
            rules(&checks)
        );
        assert!(rules(&checks).iter().any(|r| r.contains("-KF1:3 is not connected")));
        assert!(!rules(&checks).iter().any(|r| r.contains("I1")), "I1 has two drawings");
    }

    #[test]
    fn wire_numbers_shared_between_potentials_or_mixed_on_one() {
        let mut p = sample::start_circuit().unwrap();
        p.apply(Command::SetNaming(ecad_model::Naming::by_page())).unwrap();
        let wire =
            |p: &Project, n: &str| p.connections.values().find(|c| c.wire_number.as_deref() == Some(n)).unwrap().id;
        // W1 (L+ to -S1) and W2 (-S1 to -K1) are different potentials: give W2 the number W1.
        let w2 = wire(&p, "W2");
        p.apply(Command::SetWireNumber { id: w2, number: Some("W1".into()) }).unwrap();
        let r = rules(&check(&p));
        assert!(r.iter().any(|r| r.contains("Wire number W1 is used on two potentials")), "{r:#?}");
        // The sample's per-wire numbers are fine per potential: each potential has one wire.
        assert!(!r.iter().any(|r| r.starts_with("wire-numbers-differ")), "{r:#?}");
    }

    #[test]
    fn wires_on_top_of_each_other_are_reported() {
        let mut p = sample::start_circuit().unwrap();
        // Move the coil right so W2 and W3 bend, then put W2's middle run on W3's.
        p.apply(Command::Move { id: sample::K1_COIL, to: Point::new(16.0, 12.0) }).unwrap();
        assert!(!rules(&check(&p)).iter().any(|r| r.starts_with("wire-")), "tidy before");
        let w = |n: &str| p.connections.values().find(|c| c.wire_number.as_deref() == Some(n)).unwrap().id;
        let (w2, w3) = (w("W2"), w("W3"));
        let route3 = p.route(p.connection(w3).unwrap()).unwrap();
        let y = route3.windows(2).find(|s| s[0].y == s[1].y).unwrap()[0].y;
        p.apply(Command::SetWireBend { id: w2, bend: Some(y) }).unwrap();
        let r = rules(&check(&p));
        assert!(r.iter().any(|r| r.starts_with("wire-overlap") && r.contains("W2") && r.contains("W3")), "{r:#?}");
    }

    #[test]
    fn the_component_library_checks_and_release_blockers() {
        use ecad_model::product::{Asset, Origin, ProductKind, Provenance};
        let mut p = sample::with_contacts().unwrap();
        let k1 = p.function(sample::K1_COIL).unwrap().device;
        let generic = ecad_model::Part {
            description: "contactor 9 A".into(),
            ..ecad_model::Part::fresh(ProductKind::Generic, "")
        };
        p.apply(Command::AddPart(generic.clone())).unwrap();
        p.apply(Command::SetDeviceParts { id: k1, parts: vec![ecad_model::PartRef::to(generic.id, 1)] }).unwrap();
        let found = rules(&check(&p));
        assert!(
            found.iter().any(|r| r.starts_with("unresolved-selection") && r.contains("-K1 is to be selected")),
            "{found:#?}"
        );
        let release = crate::release::validate(&p);
        assert!(release.blocking.iter().any(|b| b.rule == "unresolved-selection"), "{}", release.summary());
        // An imported, unverified value and an asset that's missing.
        let mut commercial = ecad_model::Part::fresh(ProductKind::Commercial, "EX-9");
        commercial.description = "Contactor".into();
        commercial.provenance.insert("description".into(), Provenance::new(Origin::Imported, "import", "list.csv", ""));
        commercial.assets.push(Asset {
            role: "datasheet".into(),
            name: "x.pdf".into(),
            sha256: "a".repeat(64),
            size: 1,
        });
        p.apply(Command::AddPart(commercial.clone())).unwrap();
        p.apply(Command::SetDeviceParts { id: k1, parts: vec![ecad_model::PartRef::to(commercial.id, 1)] }).unwrap();
        let found = rules(&check(&p));
        assert!(found.iter().any(|r| r.starts_with("missing-object")), "{found:#?}");
        assert!(found.iter().any(|r| r.starts_with("unverified-data") && r.contains("description")), "{found:#?}");
        let release = crate::release::validate(&p);
        let blocking: Vec<&str> = release.blocking.iter().map(|b| b.rule).collect();
        assert!(blocking.contains(&"missing-object") && blocking.contains(&"unverified-data"), "{blocking:?}");
        assert!(!blocking.contains(&"unresolved-selection"));
        // A terminal a replacement left unmatched.
        let t = *p.function(sample::K1_COIL).unwrap().terminals.values().next().unwrap();
        p.apply(Command::MarkUnreconciled([(t, true)].into())).unwrap();
        assert!(rules(&check(&p)).iter().any(|r| r.starts_with("unreconciled-terminal")));
        assert!(crate::release::validate(&p).blocking.iter().any(|b| b.rule == "unreconciled-terminal"));
    }

    #[test]
    fn a_contact_the_parts_dont_have_is_reported() {
        let mut p = sample::with_contacts().unwrap();
        let k1 = p.function(sample::K1_COIL).unwrap().device;
        assert!(!rules(&check(&p)).iter().any(|r| r.starts_with("contact-not-on-part")), "no blocks, no check");
        p.apply(Command::AddPart(ecad_model::Part {
            contacts: vec!["13-14".into()],
            ..ecad_model::Part::new("CT-1NO")
        }))
        .unwrap();
        p.apply(Command::SetDeviceParts { id: k1, parts: vec![ecad_model::PartRef::new("CT-1NO", 1)] }).unwrap();
        let r: Vec<String> = rules(&check(&p)).into_iter().filter(|r| r.starts_with("contact-not-on-part")).collect();
        assert_eq!(r.len(), 1, "{r:#?}");
        assert!(r[0].ends_with("-K1 contact 21-22 isn't on its parts (13-14)"), "{r:#?}");
    }

    #[test]
    fn devices_overlapping_or_off_the_plate_are_reported() {
        let mut p = ecad_model::reference::reference_project().unwrap();
        assert!(!rules(&check(&p)).iter().any(|r| r.starts_with("panel-")), "the reference layout is clean");
        let find = |p: &ecad_model::Project, tag: &str| {
            let d = p.device_by_tag(tag).unwrap().id;
            p.panel_item_of(d).unwrap().clone()
        };
        // -P2QF3 onto -P2QF1, -X0 off the plate's left edge.
        let qf1 = find(&p, "P2QF1");
        let qf3 = find(&p, "P2QF3");
        p.apply(Command::UpdatePanelItem(ecad_model::PanelItem { at: qf1.at, ..qf3 })).unwrap();
        let x0 = find(&p, "X0");
        p.apply(Command::UpdatePanelItem(ecad_model::PanelItem { at: Point::new(-10.0, x0.at.y), ..x0 })).unwrap();
        let r = rules(&check(&p));
        assert!(
            r.iter()
                .any(|r| r == "panel-overlap L7 P2QF1 overlaps P2QF3" || r == "panel-overlap L7 P2QF3 overlaps P2QF1"),
            "{r:#?}"
        );
        assert!(r.iter().any(|r| r == "panel-off-plate L7 X0 sticks out of the plate"), "{r:#?}");
        // The thermostat's part loses its size: its footprint is unknown, never guessed (M15
        // renames `panel-no-size` to `missing-geometry`, still a warning).
        let mut tmf = p.part_by_number("TMF").unwrap().clone();
        (tmf.width, tmf.height) = (None, None);
        p.apply(Command::UpdatePart(tmf)).unwrap();
        let checks = check(&p);
        let r = rules(&checks);
        assert!(r.iter().any(|r| r == "missing-geometry L7 P3S1 has no product size"), "{r:#?}");
        assert!(checks.iter().any(|c| c.rule == "missing-geometry" && c.severity == Severity::Warning));
    }

    #[test]
    fn lonely_interruptions_junctions_and_overlaps() {
        let mut p = sample::with_potentials().unwrap();
        // Remove I1's drawing on page 1 (and its wire): the one on page 2 is left alone.
        let i1 = ecad_model::FunctionId::from_u128(0x209);
        let w6 = p.connection_at(&ConnectionRef::new(i1, "1")).unwrap().id;
        p.apply(Command::Disconnect(w6)).unwrap();
        p.apply(Command::Unplace(i1)).unwrap();
        // Move -K2 onto -K1.
        let k2 = ecad_model::FunctionId::from_u128(0x20a);
        p.apply(Command::Move { id: k2, to: Point::new(2.0, 12.0) }).unwrap();
        let r = rules(&check(&p));
        assert!(r.iter().any(|r| r.starts_with("lonely-interruption 2.") && r.ends_with("Interruption point I1 has no partner")), "{r:#?}");
        assert!(r.iter().any(|r| r.contains("-K1 overlaps -K2") || r.contains("-K2 overlaps -K1")), "{r:#?}");
        // The junction still joins three wires: W3, W7 and W8.
        assert!(!r.iter().any(|r| r.starts_with("junction-unused")), "{r:#?}");
    }

    #[test]
    fn a_designation_drawn_twice_is_reported_not_merged() {
        let mut p = sample::with_contacts().unwrap();
        let k1 = ecad_model::DeviceId::from_u128(0x103);
        let f = ecad_model::Function {
            node: None,
            terminals: Default::default(),
            id: FunctionId::new(),
            device: k1,
            symbol: ecad_model::SymbolId::new("iec.coil"),
            page: sample::PAGE_1,
            position: Point::new(60.0, 90.0),
            rotation: Default::default(),
            mirrored: false,
            designations: Default::default(),
            properties: Default::default(),
        };
        p.place(f).unwrap();
        let r = rules(&check(&p));
        let shared: Vec<&String> = r.iter().filter(|r| r.starts_with("shared-designation")).collect();
        assert_eq!(shared.len(), 2, "A1 and A2: {r:#?}");
        assert!(shared[0].contains("-K1:A") && shared[0].contains("as different points"), "{shared:?}");

        // A junction drawn a second time: refused by the commands, reported if it gets in.
        let mut p = sample::with_potentials().unwrap();
        let j = p.function(sample::JUNCTION_1).unwrap().clone();
        let again = ecad_model::Function { id: FunctionId::new(), position: Point::new(120.0, -8.0), ..j };
        assert_eq!(p.place(again.clone()).unwrap_err(), ecad_model::ModelError::JunctionDrawnTwice);
        p.functions.insert(again.id, again);
        let r = rules(&check(&p));
        assert!(r.iter().any(|r| r.starts_with("junction-drawn-twice") && r.contains("drawn 2 times")), "{r:#?}");
    }
    #[test]
    fn a_wire_not_drawn_yet_is_listed() {
        let mut p = sample::start_circuit().unwrap();
        let c = p.connectivity();
        let k1 = |pt: &str| c.endpoint(&ConnectionRef::new(sample::K1_COIL, pt)).unwrap();
        let s1 = c.endpoint(&ConnectionRef::new(ecad_model::FunctionId::from_u128(0x202), "13")).unwrap();
        let w = ecad_model::Wire {
            id: ConnectionId::new(),
            from: s1,
            to: k1("A2"),
            wire_number: Some("W9".into()),
            spec: Default::default(),
        };
        p.apply(Command::AddWire(w)).unwrap();
        let checks = check(&p);
        let found: Vec<&Check> = checks.iter().filter(|c| c.rule == "wire-not-drawn").collect();
        assert_eq!(found.len(), 1, "{:#?}", rules(&checks));
        assert_eq!(found[0].message, "W9 from -S1:13 to -K1:A2 is not drawn yet");
        assert_eq!(found[0].page, sample::PAGE_1);
    }

    #[test]
    fn a_wire_end_its_symbol_lost_is_an_error() {
        let mut p = sample::start_circuit().unwrap();
        let mut coil = p.symbol(&ecad_model::SymbolId::new("iec.coil")).unwrap().clone();
        coil.connection_points.retain(|cp| cp.name != "A2");
        p.add_symbol(coil);
        let checks = check(&p);
        let missing: Vec<&Check> = checks.iter().filter(|c| c.rule == "wire-end-missing").collect();
        assert_eq!(missing.len(), 1, "{:#?}", rules(&checks));
        assert_eq!(missing[0].severity, Severity::Error);
        assert!(missing[0].message.contains("-K1:A2"), "{}", missing[0].message);
    }

    #[test]
    fn a_node_drawn_with_a_symbol_of_another_kind_is_refused_or_reported() {
        let mut p = sample::start_circuit().unwrap();
        let l_plus = p.node_by_name(ecad_model::NodeKind::Potential, "L+", ecad_model::PROJECT_SCOPE).unwrap().id;
        let f = ecad_model::Function {
            node: Some(l_plus),
            terminals: Default::default(),
            id: FunctionId::new(),
            device: ecad_model::DeviceId::NONE,
            symbol: ecad_model::SymbolId::new("iec.interruption"),
            page: sample::PAGE_1,
            position: Point::new(100.0, 90.0),
            rotation: Default::default(),
            mirrored: false,
            designations: Default::default(),
            properties: Default::default(),
        };
        assert!(p.place(f.clone()).is_err());
        p.functions.insert(f.id, f);
        let r = rules(&check(&p));
        assert!(r.iter().any(|r| r.starts_with("mixed-logical-roles") && r.contains("L+ is drawn with")), "{r:#?}");
    }
}
