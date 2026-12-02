//! Editing symbol definitions (C2): the one geometry model for symbols, its checks, and the
//! explicit, previewed change of a symbol already used in the project.
//!
//! **Geometry ownership.** A symbol's [`SymbolDef::graphics`] stays its authoritative geometry
//! (persisted as before; new primitives are new [`Graphic`] variants). The symbol editor works on
//! native CAD shapes through the lossless mapping [`to_shape`] / [`from_shape`], so the C1 tools
//! edit symbols without a second stored representation.
//!
//! **Connection points** are identified by their name: that is the key every drawing's
//! terminal mapping, every wire end and every stored generated drawing uses. Moving, turning,
//! adding, removing or renaming a point of a symbol in use changes what drawings show, so it is
//! never a side effect of editing lines: [`impact`] lists everything affected (drawings, pages,
//! terminal mappings, wires and nodes, displacements, safety), refuses what can't be resolved
//! automatically (a removed point still in use, an ambiguous or colliding rename, a change of
//! electrical semantics), and [`crate::Command::UpdateSymbol`] applies an accepted change in one
//! step with its exact inverse. Identities of devices, terminals, wires and nodes never change.

use crate::cad::{Fill, LineStyle, Shape, Style};
use crate::geometry::{Direction, Point};
use crate::symbol::{ConnectionPointDef, FIELDS, Graphic, Role, SymbolDef};
use crate::{FunctionId, Project};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// A native CAD shape for a symbol graphic, and whether it is dashed (its line style).
pub fn to_shape(g: &Graphic) -> (Shape, bool) {
    let text = |at: Point, height: f64, value: String| Shape::Text {
        at,
        height,
        value,
        rotation: 0.0,
        align: crate::cad::Align::Left,
    };
    match g {
        Graphic::Line { a, b } => (Shape::Line { a: *a, b: *b }, false),
        Graphic::Dashed { a, b } => (Shape::Line { a: *a, b: *b }, true),
        Graphic::Circle { center, radius } => (Shape::Circle { center: *center, radius: *radius }, false),
        Graphic::Text { at, height, value } => (text(*at, *height, value.clone()), false),
        Graphic::Arc { center, radius, start, end } => {
            (Shape::Arc { center: *center, radius: *radius, start: *start, end: *end }, false)
        }
        Graphic::Polyline { points, closed } => (Shape::Polyline { points: points.clone(), closed: *closed }, false),
        Graphic::Rectangle { min, max } => (Shape::Rectangle { min: *min, max: *max }, false),
        Graphic::Filled { points } => (Shape::Hatch { boundary: points.clone(), fill: Fill::Solid }, false),
        Graphic::Field { at, height, field } => (text(*at, *height, format!("{{{field}}}")), false),
    }
}

/// The symbol graphic for a native CAD shape: exact, or refused (with why) when a symbol can't
/// hold it as it is (a block insert, an image, a dimension, turned or aligned text, a patterned
/// hatch, a dashed curve).
pub fn from_shape(shape: &Shape, dashed: bool) -> Result<Graphic, String> {
    shape.validate().map_err(|e| e.to_string())?;
    if dashed && !matches!(shape, Shape::Line { .. }) {
        return Err(format!("a symbol's {} can't be dashed (only lines can)", shape.kind_name()));
    }
    Ok(match shape {
        Shape::Line { a, b } if dashed => Graphic::Dashed { a: *a, b: *b },
        Shape::Line { a, b } => Graphic::Line { a: *a, b: *b },
        Shape::Circle { center, radius } => Graphic::Circle { center: *center, radius: *radius },
        Shape::Arc { center, radius, start, end } => {
            Graphic::Arc { center: *center, radius: *radius, start: *start, end: *end }
        }
        Shape::Polyline { points, closed } => Graphic::Polyline { points: points.clone(), closed: *closed },
        Shape::Rectangle { min, max } => Graphic::Rectangle { min: *min, max: *max },
        Shape::Hatch { boundary, fill: Fill::Solid } => Graphic::Filled { points: boundary.clone() },
        Shape::Hatch { .. } => return Err("a symbol's fill must be solid".into()),
        Shape::Text { at, height, value, rotation, align } => {
            if *rotation != 0.0 || *align != crate::cad::Align::Left {
                return Err(format!("symbol text `{value}` must be upright and left-aligned"));
            }
            match value.strip_prefix('{').and_then(|v| v.strip_suffix('}')) {
                Some(field) if FIELDS.contains(&field) => {
                    Graphic::Field { at: *at, height: *height, field: field.into() }
                }
                Some(field) if !field.contains(['{', '}']) => {
                    return Err(format!("`{{{field}}}` isn't a symbol field ({})", FIELDS.join(", ")));
                }
                _ => Graphic::Text { at: *at, height: *height, value: value.clone() },
            }
        }
        Shape::Image { .. } | Shape::Dimension(_) | Shape::Insert { .. } => {
            return Err(format!("a symbol can't hold a {}", shape.kind_name()));
        }
    })
}

/// A graphic mirrored left to right (x → −x), as a mirrored drawing shows it: arcs keep their
/// counter-clockwise sense.
pub fn mirrored(g: &Graphic) -> Graphic {
    let m = |p: Point| Point::new(-p.x, p.y);
    match g.clone() {
        Graphic::Line { a, b } => Graphic::Line { a: m(a), b: m(b) },
        Graphic::Dashed { a, b } => Graphic::Dashed { a: m(a), b: m(b) },
        Graphic::Circle { center, radius } => Graphic::Circle { center: m(center), radius },
        Graphic::Text { at, height, value } => Graphic::Text { at: m(at), height, value },
        Graphic::Arc { center, radius, start, end } => Graphic::Arc {
            center: m(center),
            radius,
            start: (180.0 - end).rem_euclid(360.0),
            end: (180.0 - start).rem_euclid(360.0),
        },
        Graphic::Polyline { points, closed } => {
            Graphic::Polyline { points: points.into_iter().map(m).collect(), closed }
        }
        Graphic::Rectangle { min, max } => {
            Graphic::Rectangle { min: Point::new(-max.x, min.y), max: Point::new(-min.x, max.y) }
        }
        Graphic::Filled { points } => Graphic::Filled { points: points.into_iter().map(m).collect() },
        Graphic::Field { at, height, field } => Graphic::Field { at: m(at), height, field },
    }
}

/// The style a graphic is shown with in the editor: dashed lines carry the dashed line style.
pub fn style_of(dashed: bool) -> Style {
    Style { line_style: dashed.then_some(LineStyle::Dashed), ..Style::default() }
}

/// A problem with a symbol definition.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Issue {
    /// An error refuses saving; a warning is shown.
    pub error: bool,
    pub message: String,
}

fn closed_enough(points: &[Point], at: Point) -> bool {
    points.iter().any(|p| (p.x - at.x).abs() <= 1e-6 && (p.y - at.y).abs() <= 1e-6)
}

impl SymbolDef {
    /// What is incomplete or inconsistent: errors refuse a save; warnings don't.
    pub fn check(&self) -> Vec<Issue> {
        let mut out = Vec::new();
        let mut err = |m: String| out.push(Issue { error: true, message: m });
        let id = self.id.0.trim();
        if id.is_empty() || id.len() > 120 || id.chars().any(|c| c.is_whitespace() || c == '/' || c == '\\') {
            err(format!("the symbol id `{}` must be 1–120 characters with no spaces or slashes", self.id.0));
        }
        if self.graphics.is_empty() && self.connection_points.is_empty() {
            err("the symbol is empty".into());
        }
        if self.graphics.len() > 2_000 || self.connection_points.len() > 512 {
            err("too large: at most 2 000 graphics and 512 connection points".into());
        }
        for g in &self.graphics {
            let (shape, dashed) = to_shape(g);
            if let Err(e) = from_shape(&shape, dashed) {
                err(e);
            }
            if let Graphic::Field { field, .. } = g
                && !FIELDS.contains(&field.as_str())
            {
                err(format!("`{field}` isn't a symbol field"));
            }
        }
        let mut names = BTreeSet::new();
        for cp in &self.connection_points {
            let n = cp.name.trim();
            if n.is_empty() || n != cp.name || n.len() > 32 {
                err(format!("connection point `{}`: a name of 1–32 characters without spaces around it", cp.name));
            }
            if !names.insert(cp.name.clone()) {
                err(format!("two connection points are named `{}`", cp.name));
            }
            if !(cp.at.x.is_finite() && cp.at.y.is_finite()) || cp.at.x.abs() > 1_000.0 || cp.at.y.abs() > 1_000.0 {
                err(format!("connection point `{}` is outside the symbol's range", cp.name));
            }
        }
        for (i, a) in self.connection_points.iter().enumerate() {
            for b in &self.connection_points[i + 1..] {
                // Points at one place are one electrical point (a junction's four directions)
                // only when the symbol joins them; otherwise a wire would land on both.
                let joined = self.bridged || self.bridges.iter().any(|g| g.contains(&a.name) && g.contains(&b.name));
                if !joined && (a.at.x - b.at.x).abs() <= 1e-6 && (a.at.y - b.at.y).abs() <= 1e-6 {
                    err(format!(
                        "connection points `{}` and `{}` are at the same place but not bridged",
                        a.name, b.name
                    ));
                }
            }
        }
        for group in &self.bridges {
            for name in group {
                if !names.contains(name) {
                    err(format!("the bridge names `{name}`, which isn't a connection point"));
                }
            }
        }
        let wanted = match self.role {
            Role::Contact { .. } => 2,
            Role::Main | Role::Terminal | Role::PlcChannel { .. } => 1,
            _ => 0,
        };
        if self.connection_points.len() < wanted {
            err(format!("a {:?} symbol needs at least {wanted} connection point(s)", self.role));
        }
        // Warnings: things that may be intended.
        let ends: Vec<Point> = self
            .graphics
            .iter()
            .flat_map(|g| match g {
                Graphic::Line { a, b } | Graphic::Dashed { a, b } => vec![*a, *b],
                Graphic::Polyline { points, .. } | Graphic::Filled { points } => points.clone(),
                Graphic::Rectangle { min, max } => {
                    vec![*min, *max, Point::new(min.x, max.y), Point::new(max.x, min.y)]
                }
                _ => Vec::new(),
            })
            .collect();
        for cp in &self.connection_points {
            if !self.graphics.is_empty() && !closed_enough(&ends, cp.at) {
                out.push(Issue {
                    error: false,
                    message: format!("connection point `{}` isn't at the end of a line", cp.name),
                });
            }
        }
        if self.tag_prefix.is_empty() && !self.hide_tag && !matches!(self.role, Role::Potential | Role::Interruption) {
            out.push(Issue { error: false, message: "no tag prefix: new devices get none".into() });
        }
        out
    }

    /// The symbol moved so that `origin` (in its current coordinates) becomes its insertion
    /// point (0, 0): geometry and connection points together.
    pub fn with_origin(&self, origin: Point) -> SymbolDef {
        let m = |p: Point| Point::new(p.x - origin.x, p.y - origin.y);
        let mut s = self.clone();
        for g in &mut s.graphics {
            *g = match g.clone() {
                Graphic::Line { a, b } => Graphic::Line { a: m(a), b: m(b) },
                Graphic::Dashed { a, b } => Graphic::Dashed { a: m(a), b: m(b) },
                Graphic::Circle { center, radius } => Graphic::Circle { center: m(center), radius },
                Graphic::Text { at, height, value } => Graphic::Text { at: m(at), height, value },
                Graphic::Arc { center, radius, start, end } => Graphic::Arc { center: m(center), radius, start, end },
                Graphic::Polyline { points, closed } => {
                    Graphic::Polyline { points: points.into_iter().map(m).collect(), closed }
                }
                Graphic::Rectangle { min, max } => Graphic::Rectangle { min: m(min), max: m(max) },
                Graphic::Filled { points } => Graphic::Filled { points: points.into_iter().map(m).collect() },
                Graphic::Field { at, height, field } => Graphic::Field { at: m(at), height, field },
            };
        }
        for cp in &mut s.connection_points {
            cp.at = m(cp.at);
        }
        s
    }
}

/// A connection point that moves on a drawing.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Displacement {
    pub point: String,
    /// Its name after the change (a rename).
    pub becomes: String,
    pub from: Point,
    pub to: Point,
    pub leaves_from: Direction,
    pub leaves_to: Direction,
}

/// A terminal mapping a drawing has at a point.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Mapping {
    pub point: String,
    pub becomes: Option<String>,
    pub terminal: String,
    pub designation: String,
}

/// A wire ending on an affected point.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WireEnd {
    pub wire: String,
    pub number: Option<String>,
    pub point: String,
}

/// One drawing of the symbol and how the change affects it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DrawingImpact {
    pub function: FunctionId,
    pub device: String,
    pub page: String,
    pub displaced: Vec<Displacement>,
    pub mappings: Vec<Mapping>,
    pub wires: Vec<WireEnd>,
    /// Nodes (junctions, potentials, interruptions) this drawing shows or its wires reach.
    pub nodes: Vec<String>,
    pub safety: bool,
}

/// The impact of replacing a symbol definition (C2.2), as previewed before anything changes.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct SymbolImpact {
    pub symbol: String,
    /// Whether any drawing (live or stored generated) uses it.
    pub in_use: bool,
    /// Only geometry, text or display settings change: no connection point and no electrical
    /// semantics.
    pub graphical_only: bool,
    /// In use and not graphical only: applying needs explicit confirmation of this impact.
    pub consequential: bool,
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub renamed: Vec<(String, String)>,
    /// Points kept whose position or wire direction changes.
    pub moved: Vec<String>,
    pub drawings: Vec<DrawingImpact>,
    pub pages: Vec<String>,
    /// Stored generated drawings (M13, M12) that reference the symbol.
    pub generated: usize,
    /// Stored generated pages whose drawings use this symbol.
    pub generated_pages: Vec<String>,
    /// Safety-related devices among the drawings.
    pub safety: Vec<String>,
    /// What can't be resolved automatically: applying is refused while any remain.
    pub unresolved: Vec<String>,
    pub warnings: Vec<String>,
    /// SHA-256 of the displayed impact, complete edit and (when consequential) the project content.
    pub digest: String,
}

impl SymbolImpact {
    pub fn summary(&self) -> String {
        if !self.in_use {
            return format!("symbol {}: not used by any drawing", self.symbol);
        }
        if self.graphical_only {
            return format!(
                "symbol {}: graphics only, {} drawing(s) redrawn, no connection changes",
                self.symbol,
                self.drawings.len()
            );
        }
        format!(
            "symbol {}: {} drawing(s) on {} page(s); points added {}, removed {}, renamed {}, moved {}; {} unresolved",
            self.symbol,
            self.drawings.len(),
            self.pages.len(),
            self.added.len(),
            self.removed.len(),
            self.renamed.len(),
            self.moved.len(),
            self.unresolved.len()
        )
    }
}

fn semantics(a: &SymbolDef, b: &SymbolDef) -> Vec<String> {
    let mut out = Vec::new();
    if a.role != b.role {
        out.push(format!("its role changes ({:?} → {:?})", a.role, b.role));
    }
    if a.bridged != b.bridged {
        out.push("whether all its points are joined inside changes".into());
    }
    let norm = |v: &Vec<Vec<String>>| {
        let mut v: Vec<Vec<String>> = v
            .iter()
            .map(|g| {
                let mut g = g.clone();
                g.sort();
                g
            })
            .collect();
        v.sort();
        v
    };
    if norm(&a.bridges) != norm(&b.bridges) {
        out.push("its internal bridges change".into());
    }
    out
}

fn points(s: &SymbolDef) -> BTreeMap<&str, &ConnectionPointDef> {
    s.connection_points.iter().map(|c| (c.name.as_str(), c)).collect()
}

/// The points each drawing of `symbol` has in use (a terminal mapping or a wire end), live and
/// in stored generated drawings.
fn used_points(p: &Project, symbol: &crate::SymbolId) -> (BTreeMap<FunctionId, BTreeSet<String>>, usize) {
    let mut used: BTreeMap<FunctionId, BTreeSet<String>> = BTreeMap::new();
    for f in p.functions.values().filter(|f| &f.symbol == symbol) {
        let set = used.entry(f.id).or_default();
        set.extend(f.terminals.keys().cloned());
        set.extend(f.designations.keys().cloned());
    }
    for c in p.connections.values() {
        for end in [&c.from, &c.to] {
            if let Some(set) = used.get_mut(&end.function) {
                set.insert(end.point.clone());
            }
        }
    }
    let mut generated = 0;
    for g in stored(p) {
        for f in g.drawings.values().filter(|f| &f.symbol == symbol) {
            generated += 1;
            let set = used.entry(f.id).or_default();
            set.extend(f.terminals.keys().cloned());
            set.extend(f.designations.keys().cloned());
            for c in g.wires.values() {
                for end in [&c.from, &c.to] {
                    if end.function == f.id {
                        set.insert(end.point.clone());
                    }
                }
            }
        }
    }
    (used, generated)
}

fn stored(p: &Project) -> impl Iterator<Item = &crate::generation::GeneratedPage> {
    p.device_schematics.values().chain(p.template_instances.values().filter_map(|i| i.generation.as_ref()))
}

/// The impact of replacing `new.id`'s definition with `new`, renaming points by `remap` (old
/// name → new name). Nothing is changed.
pub fn impact(p: &Project, new: &SymbolDef, remap: &BTreeMap<String, String>) -> SymbolImpact {
    let mut out = SymbolImpact { symbol: new.id.0.clone(), ..SymbolImpact::default() };
    for issue in new.check() {
        if issue.error {
            out.unresolved.push(issue.message);
        } else {
            out.warnings.push(issue.message);
        }
    }
    let Some(old) = p.symbols.get(&new.id) else {
        out.unresolved.push(format!("no symbol {} in the project (add it instead)", new.id.0));
        return finish(out, p, new, remap);
    };
    let (op, np) = (points(old), points(new));
    // The rename map: sources must exist before, targets after, one to one.
    let mut targets = BTreeSet::new();
    for (from, to) in remap {
        if !op.contains_key(from.as_str()) {
            out.unresolved.push(format!("rename from `{from}`: the symbol has no such point"));
        }
        if !np.contains_key(to.as_str()) {
            out.unresolved.push(format!("rename `{from}` → `{to}`: the new symbol has no point `{to}`"));
        }
        if !targets.insert(to.clone()) {
            out.unresolved.push(format!("ambiguous: two points are renamed to `{to}`"));
        }
        if from != to && op.contains_key(to.as_str()) && !remap.contains_key(to) {
            out.unresolved
                .push(format!("renaming `{from}` → `{to}` collides with an existing point that is not renamed away"));
        }
        if from != to && np.contains_key(from.as_str()) && !remap.values().any(|t| t == from) {
            out.unresolved.push(format!(
                "ambiguous: `{from}` is renamed to `{to}` but the new symbol still has a point `{from}`"
            ));
        }
        if from != to {
            out.renamed.push((from.clone(), to.clone()));
        }
    }
    let after = |name: &str| remap.get(name).cloned().unwrap_or_else(|| name.to_owned());
    for name in op.keys() {
        if !remap.contains_key(*name) && !np.contains_key(name) {
            out.removed.push((*name).to_owned());
        }
    }
    let renamed_to: BTreeSet<&String> = remap.values().collect();
    for name in np.keys() {
        if !op.contains_key(name) && !renamed_to.contains(&(*name).to_owned()) {
            out.added.push((*name).to_owned());
        }
    }
    for (name, cp) in &op {
        if let Some(n) = np.get(after(name).as_str())
            && (n.at != cp.at || n.leaves != cp.leaves)
        {
            out.moved.push((*name).to_owned());
        }
    }
    let sem = semantics(old, new);
    let points_change =
        !(out.added.is_empty() && out.removed.is_empty() && out.renamed.is_empty() && out.moved.is_empty());
    out.graphical_only = !points_change && sem.is_empty();
    let (used, generated) = used_points(p, &new.id);
    out.generated = generated;
    out.generated_pages = stored(p)
        .filter(|g| g.drawings.values().any(|f| f.symbol == new.id))
        .map(|g| g.page.name.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    out.in_use = !used.is_empty();
    if out.in_use {
        for s in &sem {
            out.unresolved.push(format!(
                "{s}: that changes the electrical meaning of drawings in use; make a new symbol and replace drawings explicitly"
            ));
        }
    }
    // Every point in use must survive (kept or renamed) and not land on a point already used.
    for (f, set) in &used {
        for name in set {
            if !remap.contains_key(name) && !np.contains_key(name.as_str()) {
                let what =
                    p.function(*f).ok().map(|f| p.drawing_label(f)).unwrap_or_else(|| "a generated drawing".into());
                out.unresolved.push(format!(
                    "`{name}` is removed but {what} uses it (a terminal mapping or a wire): rename it to a new point or disconnect it first"
                ));
            }
        }
        for (from, to) in remap {
            if from != to && set.contains(to) && !remap.contains_key(to) && set.contains(from) {
                out.unresolved.push(format!("renaming `{from}` → `{to}` collides: a drawing already uses `{to}`"));
            }
        }
    }
    let mut pages = BTreeSet::new();
    for f in p.functions.values().filter(|f| f.symbol == new.id) {
        let device = p.device(f.device).ok();
        let page = p.page(f.page).map(|pg| pg.name.clone()).unwrap_or_default();
        pages.insert(page.clone());
        let mut d = DrawingImpact {
            function: f.id,
            device: p.drawing_label(f),
            page,
            displaced: Vec::new(),
            mappings: Vec::new(),
            wires: Vec::new(),
            nodes: Vec::new(),
            safety: device.is_some_and(|dv| p.is_safety_related(dv.id)),
        };
        let affected: BTreeSet<&str> = out
            .moved
            .iter()
            .chain(out.removed.iter())
            .chain(out.renamed.iter().map(|(a, _)| a))
            .map(String::as_str)
            .collect();
        for (name, cp) in &op {
            let becomes = after(name);
            if let Some(n) = np.get(becomes.as_str())
                && (n.at != cp.at || n.leaves != cp.leaves || becomes != *name)
            {
                d.displaced.push(Displacement {
                    point: (*name).to_owned(),
                    becomes: becomes.clone(),
                    from: f.to_page(cp.at),
                    to: f.to_page(n.at),
                    leaves_from: f.to_page_dir(cp.leaves),
                    leaves_to: f.to_page_dir(n.leaves),
                });
            }
        }
        for (name, t) in &f.terminals {
            d.mappings.push(Mapping {
                point: name.clone(),
                becomes: remap
                    .get(name)
                    .cloned()
                    .or_else(|| (!np.contains_key(name.as_str())).then_some(String::new())),
                terminal: t.0.to_string(),
                designation: p.designation(f, name).to_owned(),
            });
        }
        for c in p.connections.values() {
            for end in [&c.from, &c.to] {
                if end.function == f.id && affected.contains(end.point.as_str()) {
                    d.wires.push(WireEnd {
                        wire: c.id.0.to_string(),
                        number: c.wire_number.clone(),
                        point: end.point.clone(),
                    });
                }
            }
        }
        if let Some(n) = f.node.and_then(|n| p.nodes.get(&n)) {
            d.nodes.push(n.name.clone());
        }
        if d.safety {
            out.safety.push(d.device.clone());
        }
        out.drawings.push(d);
    }
    out.pages = pages.into_iter().collect();
    out.consequential = out.in_use && !out.graphical_only;
    if out.in_use && !out.safety.is_empty() && !out.graphical_only {
        out.warnings.push(format!("safety-related devices are affected: {}", out.safety.join(", ")));
    }
    finish(out, p, new, remap)
}

fn finish(mut out: SymbolImpact, project: &Project, new: &SymbolDef, remap: &BTreeMap<String, String>) -> SymbolImpact {
    out.unresolved.sort();
    out.unresolved.dedup();
    if out.unresolved.is_empty() {
        let digest = (|| {
            let base = if out.consequential { Some(project.content_hash()?) } else { None };
            crate::content_hash::sha256_json(&("ecad/symbol-impact/2", &out, base, new, remap))
        })();
        match digest {
            Ok(digest) => out.digest = digest,
            Err(e) => out.unresolved.push(format!("cannot identify this symbol change: {e}")),
        }
    }
    out
}

/// Rename points of drawings of `symbol` in a stored generated page.
fn rename_generated(
    g: &mut crate::generation::GeneratedPage,
    symbol: &crate::SymbolId,
    remap: &BTreeMap<String, String>,
) {
    let ids: BTreeSet<FunctionId> = g.drawings.values().filter(|f| &f.symbol == symbol).map(|f| f.id).collect();
    for f in g.drawings.values_mut().filter(|f| ids.contains(&f.id)) {
        rename_keys(&mut f.terminals, remap);
        rename_keys(&mut f.designations, remap);
    }
    for c in g.wires.values_mut() {
        for end in [&mut c.from, &mut c.to] {
            if ids.contains(&end.function)
                && let Some(to) = remap.get(&end.point)
            {
                end.point = to.clone();
            }
        }
    }
}

fn rename_keys<V>(map: &mut BTreeMap<String, V>, remap: &BTreeMap<String, String>) {
    let old = std::mem::take(map);
    for (k, v) in old {
        let k = remap.get(&k).cloned().unwrap_or(k);
        map.insert(k, v);
    }
}

impl Project {
    /// Replace a symbol's definition, renaming points by `remap` in every drawing (live and
    /// stored generated); refused while [`impact`] has anything unresolved. Returns the inverse.
    pub(crate) fn update_symbol(
        &mut self,
        symbol: SymbolDef,
        remap: BTreeMap<String, String>,
    ) -> crate::Result<crate::Command> {
        let found = impact(self, &symbol, &remap);
        if !found.unresolved.is_empty() {
            return Err(crate::ModelError::SymbolChange(symbol.id.0.clone(), found.unresolved.join("; ")));
        }
        let remap: BTreeMap<String, String> = remap.into_iter().filter(|(a, b)| a != b).collect();
        let id = symbol.id.clone();
        let old = self.symbols.insert(id.clone(), symbol).ok_or_else(|| crate::ModelError::NoSymbol(id.clone()))?;
        if !remap.is_empty() {
            let ids: BTreeSet<FunctionId> = self.functions.values().filter(|f| f.symbol == id).map(|f| f.id).collect();
            for f in self.functions.values_mut().filter(|f| ids.contains(&f.id)) {
                rename_keys(&mut f.terminals, &remap);
                rename_keys(&mut f.designations, &remap);
            }
            for c in self.connections.values_mut() {
                for end in [&mut c.from, &mut c.to] {
                    if ids.contains(&end.function)
                        && let Some(to) = remap.get(&end.point)
                    {
                        end.point = to.clone();
                    }
                }
            }
            for g in self.device_schematics.values_mut() {
                rename_generated(g, &id, &remap);
            }
            for i in self.template_instances.values_mut() {
                if let Some(g) = i.generation.as_mut() {
                    rename_generated(g, &id, &remap);
                }
            }
        }
        let inverse: BTreeMap<String, String> = remap.into_iter().map(|(a, b)| (b, a)).collect();
        Ok(crate::Command::UpdateSymbol { symbol: old, remap: inverse })
    }
}

#[cfg(test)]
mod tests;
