//! DXF and SVG import into editable native geometry (C2.4, C2.5).
//!
//! An outside drawing is untrusted. This module reads it with CADCraft's readers (the same as
//! underlays and SVG export use) and maps what it supports onto native CAD shapes exactly; it
//! runs in the contained geometry worker ([`crate::worker`]), never in the editor's process.
//!
//! **Exact or reported.** Lines, arcs, circles, polylines (bulges become exact arcs), solid
//! hatches, single-line text and block references (uniform scale, any rotation, mirrored by an
//! extrusion) map exactly. Nothing is approximated silently: an ellipse, spline, dimension,
//! raster image, external reference, patterned hatch, styled or curved SVG content, text on a
//! path or a gradient is counted as unsupported or listed as lossy in the [`Report`]; scripts,
//! event handlers, external resources and `file:` references are disabled and listed; XML entity
//! declarations are refused outright (no expansion, no external entity).
//!
//! **Units.** A DXF's `$INSUNITS` and an SVG's absolute `width`/`height` units give millimetres.
//! A unitless DXF, or an SVG in pixels or without units, has *unknown* units: it is read at one
//! unit per millimetre (DXF) or CADCraft's 96 px per inch (SVG), and the report says so; committing
//! it needs an explicit scale from a person ([`Report::units_known`]).

use cadcraft_doc::geom::{Vec2, bulge_to_arc};
use cadcraft_doc::{Drawing, EntityKind, Space};
use ecad_model::cad::{Align, Fill, Shape};
use ecad_model::geometry::Point;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The largest file imported.
pub const MAX_FILE: usize = 16 << 20;
/// The most shapes one import gives.
pub const MAX_SHAPES: usize = 50_000;
/// Block references nested deeper than this are refused.
pub const MAX_DEPTH: usize = 8;
/// Entities visited, block references expanded, in all.
pub const MAX_VISITS: usize = 500_000;
/// SVG elements, and their nesting.
pub const MAX_ELEMENTS: usize = 200_000;
pub const MAX_NESTING: usize = 64;

/// A shape read, with the layer it was on and whether it was dashed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub layer: String,
    pub shape: Shape,
    #[serde(default)]
    pub dashed: bool,
}

/// What an import found, before anything is committed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub file: String,
    pub sha256: String,
    pub size: u64,
    /// `dxf` or `svg`.
    pub format: String,
    /// The units as the file gives them (`mm`, `in`, `px`, `unitless`…).
    pub units: String,
    /// Whether the units are known (or a scale was given): needed to commit.
    pub units_known: bool,
    /// Millimetres per drawing unit as read, before the person's scale.
    pub mm_per_unit: f64,
    /// The person's scale, applied on top.
    pub scale: f64,
    /// The extent of what was read, mm (after scaling).
    pub bounds: Option<(Point, Point)>,
    /// Shapes per source layer.
    pub layers: BTreeMap<String, usize>,
    /// Converted, by source kind.
    pub supported: BTreeMap<String, usize>,
    /// Left out, by source kind (never approximated).
    pub unsupported: BTreeMap<String, usize>,
    /// Converted with a loss (what was lost).
    pub lossy: Vec<String>,
    /// Unsafe content disabled (scripts, handlers, external and `file:` references).
    pub disabled: Vec<String>,
    pub warnings: Vec<String>,
}

impl Report {
    pub fn summary(&self) -> String {
        let n: usize = self.supported.values().sum();
        let u: usize = self.unsupported.values().sum();
        format!(
            "{} ({}, {} bytes): {n} shapes from {} layer(s), {u} left out, {} lossy, {} disabled; units {}{}",
            self.file,
            self.format,
            self.size,
            self.layers.len(),
            self.lossy.len(),
            self.disabled.len(),
            self.units,
            if self.units_known { "" } else { " (unknown: give a scale)" }
        )
    }
}

/// An import: the report and the shapes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Imported {
    pub report: Report,
    pub items: Vec<Item>,
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn is_svg(bytes: &[u8], name: &str) -> bool {
    let lower = name.to_lowercase();
    if lower.ends_with(".svg") {
        return true;
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).to_lowercase();
    head.trim_start().starts_with("<?xml") || head.contains("<svg")
}

/// Read `bytes` (a DXF or SVG file called `name`), scaled by `scale` (a person's choice; `None`
/// keeps the file's own units). Refused: other formats, oversized or hostile files.
pub fn import(bytes: &[u8], name: &str, scale: Option<f64>) -> Result<Imported, String> {
    if bytes.len() > MAX_FILE {
        return Err(format!("{name}: over {} MB", MAX_FILE >> 20));
    }
    if let Some(s) = scale
        && !(s.is_finite() && s > 0.0 && s <= 1e4)
    {
        return Err("the scale must be a positive number".into());
    }
    if bytes.starts_with(b"AC10") {
        return Err(format!("{name}: a DWG file; save it as DXF to import its geometry"));
    }
    let mut report = Report {
        file: name.to_owned(),
        sha256: sha256(bytes),
        size: bytes.len() as u64,
        scale: scale.unwrap_or(1.0),
        ..Report::default()
    };
    let svg = is_svg(bytes, name);
    let drawing = if svg {
        report.format = "svg".into();
        prescan_svg(bytes, &mut report)?;
        cadcraft_io::read(bytes, "import.svg").map_err(|e| format!("{name}: {e}"))?
    } else {
        report.format = "dxf".into();
        let d = cadcraft_io::read(bytes, "import.dxf").map_err(|e| format!("{name}: {e}"))?;
        let (units, mm) = dxf_units(&d);
        report.units = units.into();
        report.mm_per_unit = mm.unwrap_or(1.0);
        report.units_known = mm.is_some();
        d
    };
    if scale.is_some() {
        report.units_known = true;
    }
    for note in &drawing.read_notes {
        report.lossy.push(format!("reader: {note}"));
    }
    let factor = report.mm_per_unit * report.scale;
    let mut m = Mapper { d: &drawing, report: &mut report, items: Vec::new(), visits: 0, open: Vec::new() };
    let space = drawing.space(&Space::Model).ok_or_else(|| format!("{name}: no model space"))?;
    let base = Affine::scale(factor);
    for e in space.iter() {
        m.entity(e, &base, 0)?;
    }
    // (SVG units are applied by the reader: its coordinates are already millimetres.)
    let mut items = std::mem::take(&mut m.items);
    // Validate every shape as the model will: degenerate ones are counted and dropped.
    let before = items.len();
    items.retain(|i| i.shape.validate().is_ok() && !degenerate(&i.shape));
    if items.len() < before {
        report.warnings.push(format!("{} degenerate shape(s) (zero length or radius) left out", before - items.len()));
    }
    for i in &items {
        *report.layers.entry(i.layer.clone()).or_default() += 1;
    }
    let cad = ecad_model::cad::Cad::default();
    report.bounds = items
        .iter()
        .filter_map(|i| cad.bounds(&i.shape, &ecad_model::cad::Transform::IDENTITY))
        .reduce(|(a, b), (c, e)| (Point::new(a.x.min(c.x), a.y.min(c.y)), Point::new(b.x.max(e.x), b.y.max(e.y))));
    if let Some((lo, hi)) = report.bounds
        && (lo.x.abs().max(hi.x.abs()).max(lo.y.abs()).max(hi.y.abs())) > ecad_model::cad::limits::COORDINATE
    {
        return Err(format!(
            "{name}: the geometry reaches beyond {} mm at this scale",
            ecad_model::cad::limits::COORDINATE
        ));
    }
    if items.is_empty() {
        report.warnings.push("nothing in the file could be imported".into());
    }
    Ok(Imported { report, items })
}

/// A shape with no extent (a zero-length line, a polyline on one point).
fn degenerate(shape: &Shape) -> bool {
    match shape {
        Shape::Line { a, b } => a == b,
        Shape::Polyline { points, .. } | Shape::Hatch { boundary: points, .. } => {
            points.windows(2).all(|w| w[0] == w[1])
        }
        _ => false,
    }
}

fn dxf_units(d: &Drawing) -> (&'static str, Option<f64>) {
    match d.header.get("INSUNITS").and_then(cadcraft_doc::HVal::as_i64) {
        Some(1) => ("in", Some(25.4)),
        Some(2) => ("ft", Some(304.8)),
        Some(4) => ("mm", Some(1.0)),
        Some(5) => ("cm", Some(10.0)),
        Some(6) => ("m", Some(1000.0)),
        Some(8) => ("µin", Some(25.4e-6)),
        Some(9) => ("mil", Some(0.0254)),
        Some(13) => ("µm", Some(0.001)),
        Some(14) => ("dm", Some(100.0)),
        _ => ("unitless", None),
    }
}

/// A similarity transform: rotation, uniform scale, an optional mirror, a move.
#[derive(Clone, Copy, Debug)]
struct Affine {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

impl Affine {
    fn scale(s: f64) -> Affine {
        Affine { a: s, b: 0.0, c: 0.0, d: s, e: 0.0, f: 0.0 }
    }
    fn apply(&self, p: Vec2) -> Point {
        Point::new(self.a * p.x + self.c * p.y + self.e, self.b * p.x + self.d * p.y + self.f)
    }
    /// `self` after `inner` (inner first).
    fn then(&self, inner: &Affine) -> Affine {
        Affine {
            a: self.a * inner.a + self.c * inner.b,
            b: self.b * inner.a + self.d * inner.b,
            c: self.a * inner.c + self.c * inner.d,
            d: self.b * inner.c + self.d * inner.d,
            e: self.a * inner.e + self.c * inner.f + self.e,
            f: self.b * inner.e + self.d * inner.f + self.f,
        }
    }
    fn det(&self) -> f64 {
        self.a * self.d - self.b * self.c
    }
    fn scale_factor(&self) -> f64 {
        self.det().abs().sqrt()
    }
    /// Its rotation, degrees (of the unmirrored part).
    fn rotation(&self) -> f64 {
        self.b.atan2(self.a).to_degrees()
    }
    fn mirrored(&self) -> bool {
        self.det() < 0.0
    }
    /// An arc's angles (degrees) through this transform, counter-clockwise kept.
    fn arc(&self, start: f64, end: f64) -> (f64, f64) {
        let dir = |deg: f64| {
            let (s, c) = deg.to_radians().sin_cos();
            let (x, y) = (self.a * c + self.c * s, self.b * c + self.d * s);
            y.atan2(x).to_degrees().rem_euclid(360.0)
        };
        if self.mirrored() { (dir(end), dir(start)) } else { (dir(start), dir(end)) }
    }
}

struct Mapper<'a> {
    d: &'a Drawing,
    report: &'a mut Report,
    items: Vec<Item>,
    visits: usize,
    open: Vec<String>,
}

fn clean(deg: f64) -> f64 {
    let r = (deg * 1e9).round() / 1e9;
    r.rem_euclid(360.0)
}

impl Mapper<'_> {
    fn push(&mut self, kind: &str, layer: &str, shape: Shape, dashed: bool) -> Result<(), String> {
        if self.items.len() >= MAX_SHAPES {
            return Err(format!("over {MAX_SHAPES} shapes: too large to import"));
        }
        *self.report.supported.entry(kind.to_owned()).or_default() += 1;
        self.items.push(Item { layer: layer.to_owned(), shape, dashed });
        Ok(())
    }

    fn skip(&mut self, kind: &str) {
        *self.report.unsupported.entry(kind.to_owned()).or_default() += 1;
    }

    fn lossy(&mut self, what: String) {
        if !self.report.lossy.contains(&what) {
            self.report.lossy.push(what);
        }
    }

    fn entity(&mut self, e: &cadcraft_doc::Entity, t: &Affine, depth: usize) -> Result<(), String> {
        self.visits += 1;
        if self.visits > MAX_VISITS {
            return Err(format!("over {MAX_VISITS} objects once blocks are expanded: refused"));
        }
        if !e.common.visible {
            return Ok(());
        }
        // An object on a tilted plane: only the flipped (0, 0, −1) one maps exactly.
        let z = e.common.extrusion;
        let t = if z.x.abs() > 1e-9 || z.y.abs() > 1e-9 {
            self.skip(&format!("{} on a tilted plane", e.kind.type_name()));
            return Ok(());
        } else if z.z < 0.0 {
            t.then(&Affine { a: -1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 })
        } else {
            *t
        };
        let layer = e.common.layer.clone();
        let dashed = {
            let l = e.common.linetype.to_uppercase();
            l.contains("DASH") || l.contains("HIDDEN")
        };
        let s = t.scale_factor();
        match &e.kind {
            EntityKind::Line(l) => {
                self.push("line", &layer, Shape::Line { a: t.apply(l.a.xy()), b: t.apply(l.b.xy()) }, dashed)?;
            }
            EntityKind::Circle(c) => {
                self.push(
                    "circle",
                    &layer,
                    Shape::Circle { center: t.apply(c.center.xy()), radius: c.radius * s },
                    false,
                )?;
            }
            EntityKind::Arc(a) => {
                let (start, end) = t.arc(a.start.to_degrees(), a.end.to_degrees());
                self.push(
                    "arc",
                    &layer,
                    Shape::Arc {
                        center: t.apply(a.center.xy()),
                        radius: a.radius * s,
                        start: clean(start),
                        end: clean(end),
                    },
                    false,
                )?;
            }
            EntityKind::Ellipse(el) if (el.ratio - 1.0).abs() < 1e-9 => {
                let r = el.major.xy().len();
                let rot = el.major.y.atan2(el.major.x).to_degrees();
                let full = (el.end - el.start).abs() >= std::f64::consts::TAU - 1e-9;
                let center = t.apply(el.center.xy());
                if full {
                    self.push("ellipse (a circle)", &layer, Shape::Circle { center, radius: r * s }, false)?;
                } else {
                    let (start, end) = t.arc(el.start.to_degrees() + rot, el.end.to_degrees() + rot);
                    self.push(
                        "ellipse (an arc)",
                        &layer,
                        Shape::Arc { center, radius: r * s, start: clean(start), end: clean(end) },
                        false,
                    )?;
                }
            }
            EntityKind::LwPolyline(p) => {
                if p.const_width != 0.0 || p.vertices.iter().any(|v| v.start_width != 0.0 || v.end_width != 0.0) {
                    self.lossy("polyline widths are not imported (centre lines only)".into());
                }
                self.polyline(&layer, &p.vertices, p.closed, &t, dashed)?;
            }
            EntityKind::Polyline3d(p) if p.points.iter().all(|q| q.z.abs() < 1e-9) => {
                let pts: Vec<Point> = p.points.iter().map(|q| t.apply(q.xy())).collect();
                self.push("polyline", &layer, Shape::Polyline { points: pts, closed: p.closed }, dashed)?;
            }
            EntityKind::Text(tx) => self.text(&layer, tx, &t)?,
            EntityKind::MText(mt) => {
                let value = plain_mtext(&mt.contents);
                self.lossy("multiline text formatting is not imported (plain text kept)".into());
                if !value.trim().is_empty() {
                    let rotation = clean(mt.rotation.to_degrees() + t.rotation());
                    let shape = Shape::Text {
                        at: t.apply(mt.insert.xy()),
                        height: mt.height * s,
                        value,
                        rotation,
                        align: Align::Left,
                    };
                    self.push("multiline text", &layer, shape, false)?;
                }
            }
            EntityKind::Hatch(h) => self.hatch(&layer, h, &t)?,
            EntityKind::Insert(ins) => self.insert(&layer, ins, &t, depth)?,
            EntityKind::AttDef(_) => {}
            EntityKind::Image(_) => {
                self.skip("raster image");
                self.disabled("raster image reference not followed (only geometry is imported)".into());
            }
            other => self.skip(other.type_name()),
        }
        Ok(())
    }

    fn disabled(&mut self, what: String) {
        if !self.report.disabled.contains(&what) {
            self.report.disabled.push(what);
        }
    }

    fn polyline(
        &mut self,
        layer: &str,
        vs: &[cadcraft_doc::geom::PolyVertex],
        closed: bool,
        t: &Affine,
        dashed: bool,
    ) -> Result<(), String> {
        if vs.len() < 2 {
            self.skip("polyline with fewer than two vertices");
            return Ok(());
        }
        if vs.iter().all(|v| v.bulge.abs() < 1e-12) {
            let pts: Vec<Point> = vs.iter().map(|v| t.apply(v.p)).collect();
            return self.push("polyline", layer, Shape::Polyline { points: pts, closed }, dashed);
        }
        // With arc segments: each straight run a polyline, each bulge an exact arc.
        self.lossy("polylines with arc segments become separate lines and arcs (geometry exact)".into());
        let n = vs.len();
        let count = if closed { n } else { n - 1 };
        let mut run: Vec<Point> = Vec::new();
        for i in 0..count {
            let (a, b) = (vs[i], vs[(i + 1) % n]);
            match bulge_to_arc(a.p, b.p, a.bulge) {
                Some((arc, _)) => {
                    if run.len() >= 2 {
                        self.push(
                            "polyline",
                            layer,
                            Shape::Polyline { points: std::mem::take(&mut run), closed: false },
                            dashed,
                        )?;
                    }
                    run.clear();
                    let (start, end) = t.arc(arc.start.to_degrees(), arc.end.to_degrees());
                    self.push(
                        "polyline arc",
                        layer,
                        Shape::Arc {
                            center: t.apply(arc.center),
                            radius: arc.radius * t.scale_factor(),
                            start: clean(start),
                            end: clean(end),
                        },
                        false,
                    )?;
                }
                None => {
                    if run.is_empty() {
                        run.push(t.apply(a.p));
                    }
                    run.push(t.apply(b.p));
                }
            }
        }
        if run.len() >= 2 {
            self.push("polyline", layer, Shape::Polyline { points: run, closed: false }, dashed)?;
        }
        Ok(())
    }

    fn text(&mut self, layer: &str, tx: &cadcraft_doc::Text, t: &Affine) -> Result<(), String> {
        if tx.align_pt.is_some() {
            self.lossy("text alignment is simplified to left-aligned at the insertion point".into());
        }
        if tx.width_factor != 1.0 || tx.oblique != 0.0 {
            self.lossy("text width factors and obliquing are not imported".into());
        }
        let value: String = tx.value.chars().filter(|c| !c.is_control()).collect();
        if value.trim().is_empty() {
            return Ok(());
        }
        let shape = Shape::Text {
            at: t.apply(tx.insert.xy()),
            height: tx.height * t.scale_factor(),
            value,
            rotation: clean(tx.rotation.to_degrees() + t.rotation()),
            align: Align::Left,
        };
        self.push("text", layer, shape, false)
    }

    fn hatch(&mut self, layer: &str, h: &cadcraft_doc::Hatch, t: &Affine) -> Result<(), String> {
        let outer = h.loops.iter().find(|l| l.outer).or_else(|| h.loops.first());
        let Some(outer) = outer else {
            self.skip("hatch without a boundary");
            return Ok(());
        };
        if outer.vertices.iter().any(|v| v.bulge.abs() > 1e-12) {
            self.skip("hatch with a curved boundary");
            return Ok(());
        }
        if h.loops.len() > 1 {
            self.lossy("hatch islands (inner loops) are not imported".into());
        }
        if h.gradient.is_some() {
            self.lossy("gradient fills are imported as solid fills".into());
        }
        let fill = if h.solid || h.gradient.is_some() {
            Fill::Solid
        } else {
            self.lossy(format!("hatch pattern `{}` is shown as parallel lines", h.pattern));
            Fill::Lines {
                angle: clean(h.angle.to_degrees() + t.rotation()).rem_euclid(180.0),
                spacing: (2.0 * h.scale * t.scale_factor()).clamp(0.1, 100.0),
            }
        };
        let boundary: Vec<Point> = outer.vertices.iter().map(|v| t.apply(v.p)).collect();
        self.push("hatch", layer, Shape::Hatch { boundary, fill }, false)
    }

    fn insert(&mut self, layer: &str, ins: &cadcraft_doc::Insert, t: &Affine, depth: usize) -> Result<(), String> {
        if depth >= MAX_DEPTH || self.open.iter().any(|n| n == &ins.block) {
            return Err(format!("blocks nested over {MAX_DEPTH} deep or in a loop (at `{}`): refused", ins.block));
        }
        let Some(block) = self.d.blocks.get(&ins.block) else {
            self.skip("reference to a missing block");
            return Ok(());
        };
        if block.xref_path.is_some() {
            self.skip("external reference");
            self.disabled(format!("external reference `{}` not followed", ins.block));
            return Ok(());
        }
        if ins.cols > 1 || ins.rows > 1 {
            self.skip("block array");
            return Ok(());
        }
        let (sx, sy) = (ins.scale.x, ins.scale.y);
        if !(sx.is_finite() && sy.is_finite()) || sx == 0.0 || (sx.abs() - sy.abs()).abs() > 1e-9 * sx.abs().max(1.0) {
            self.skip("block reference with non-uniform scale");
            return Ok(());
        }
        let (sin, cos) = ins.rotation.sin_cos();
        let k = sx.abs();
        // Mirror (one negative scale), rotate, scale, move; the block's base point first.
        let base = Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: -block.base.x, f: -block.base.y };
        let flip = Affine { a: sx.signum() * k, b: 0.0, c: 0.0, d: sy.signum() * k, e: 0.0, f: 0.0 };
        let turn = Affine { a: cos, b: sin, c: -sin, d: cos, e: ins.insert.x, f: ins.insert.y };
        let local = turn.then(&flip).then(&base);
        let place = t.then(&local);
        self.open.push(ins.block.clone());
        for e in block.entities.iter() {
            self.entity(e, &place, depth + 1)?;
        }
        self.open.pop();
        for a in &ins.attribs {
            if !a.invisible {
                self.text(layer, &a.text, t)?;
            }
        }
        Ok(())
    }
}

/// MTEXT contents without formatting codes: `\P` is a new line; `{\fArial|b1;…}`, `\H2.5;`,
/// `\S1/2;` and the like are dropped.
fn plain_mtext(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('P') | Some('p') => out.push('\n'),
                Some('~') => out.push(' '),
                Some('\\') => out.push('\\'),
                Some('{') => out.push('{'),
                Some('}') => out.push('}'),
                Some(_) => {
                    // A code up to its `;` (or one letter).
                    for d in chars.by_ref() {
                        if d == ';' {
                            break;
                        }
                    }
                }
                None => {}
            },
            '{' | '}' => {}
            c if c.is_control() && c != '\n' => {}
            c => out.push(c),
        }
    }
    out
}

/// The SVG security pre-scan and loss report (C2.5), before CADCraft reads the geometry.
fn prescan_svg(bytes: &[u8], report: &mut Report) -> Result<(), String> {
    let plain = if bytes.starts_with(&[0x1f, 0x8b]) {
        return Err("compressed SVG (SVGZ) is not imported: save it as plain SVG".into());
    } else {
        bytes
    };
    let text = std::str::from_utf8(plain).map_err(|_| "an SVG file must be UTF-8".to_owned())?;
    // No XML entities: no expansion (billion laughs), no external entity (XXE), at all.
    if text.to_ascii_uppercase().contains("<!ENTITY") {
        return Err("XML entity declarations are refused (no entity expansion or external entities)".into());
    }
    // Reject DTDs entirely; this is only an SVG geometry document, with no external resolver.
    let opts =
        roxmltree::ParsingOptions { allow_dtd: false, nodes_limit: MAX_ELEMENTS as u32 * 4, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(text, opts).map_err(|e| format!("SVG: {e}"))?;
    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        return Err("not an SVG document".into());
    }
    // Units of the root's size.
    let unit = |v: Option<&str>| -> Option<(&'static str, Option<f64>)> {
        let v = v?.trim();
        let n = v.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%');
        let u = &v[n.len()..];
        Some(match u {
            "mm" => ("mm", Some(1.0)),
            "cm" => ("cm", Some(10.0)),
            "in" => ("in", Some(25.4)),
            "pt" => ("pt", Some(25.4 / 72.0)),
            "pc" => ("pc", Some(25.4 / 6.0)),
            "q" | "Q" => ("Q", Some(0.25)),
            "%" => ("%", None),
            "" | "px" => ("px", None),
            _ => ("unknown", None),
        })
    };
    match (unit(root.attribute("width")), unit(root.attribute("height"))) {
        (Some((u, Some(_))), Some((_, Some(_)))) => {
            report.units = u.into();
            report.units_known = true;
        }
        (w, _) => {
            let u = w.map_or("none", |(u, _)| u);
            report.units = format!("{u} (read at 96 px per inch, 0.2646 mm per px)");
            report.units_known = false;
            report.warnings.push(
                "the SVG gives no absolute units (pixels or none): its size in millimetres is a guess until a person sets the scale"
                    .into(),
            );
        }
    }
    report.mm_per_unit = 1.0;
    let mut elements = 0usize;
    let mut texts: Vec<String> = Vec::new();
    let add = |list: &mut Vec<String>, what: String| {
        if !list.contains(&what) {
            list.push(what);
        }
    };
    let external = |v: &str| {
        let v = v.trim();
        !(v.is_empty() || v.starts_with('#'))
    };
    for node in root.descendants().filter(|n| n.is_element()) {
        elements += 1;
        if elements > MAX_ELEMENTS {
            return Err(format!("over {MAX_ELEMENTS} SVG elements: refused"));
        }
        if node.ancestors().count() > MAX_NESTING + 1 {
            return Err(format!("SVG elements nested over {MAX_NESTING} deep: refused"));
        }
        let name = node.tag_name().name();
        match name {
            "script" => add(&mut report.disabled, "scripts are disabled and not imported".into()),
            "foreignObject" => add(&mut report.disabled, "foreign (HTML) content is disabled and not imported".into()),
            "animate" | "animateTransform" | "animateMotion" | "set" => {
                add(&mut report.disabled, "animations are disabled and not imported".into())
            }
            "linearGradient" | "radialGradient" | "meshgradient" => {
                add(&mut report.lossy, "gradients are not imported (no fills)".into())
            }
            "pattern" => add(&mut report.lossy, "patterns are not imported".into()),
            "filter" => add(&mut report.lossy, "filters are not imported".into()),
            "mask" | "clipPath" => add(&mut report.lossy, "masks and clipping paths are not applied".into()),
            "textPath" => add(&mut report.lossy, "text on a path is not imported".into()),
            "text" => {
                let t: String = node.descendants().filter_map(|n| n.text()).collect::<Vec<_>>().join(" ");
                texts.push(t.split_whitespace().collect::<Vec<_>>().join(" "));
            }
            "image" => {
                let href = node
                    .attribute(("http://www.w3.org/1999/xlink", "href"))
                    .or_else(|| node.attribute("href"))
                    .unwrap_or("");
                if href.trim_start().starts_with("data:") {
                    add(&mut report.lossy, "embedded raster images are not imported".into());
                } else {
                    add(&mut report.disabled, "external images are disabled and not loaded".into());
                }
            }
            "style" => {
                let css: String = node.descendants().filter_map(|n| n.text()).collect();
                if css.contains("@import") || css.contains("url(") && !css.contains("url(#") {
                    add(&mut report.disabled, "external style sheets and resources are disabled".into());
                }
                add(&mut report.lossy, "style sheets (CSS classes) are not applied".into());
            }
            _ => {}
        }
        for a in node.attributes() {
            let (an, av) = (a.name(), a.value());
            if an.len() > 2 && an.to_ascii_lowercase().starts_with("on") {
                add(&mut report.disabled, "event handlers (onload, onclick…) are disabled".into());
            }
            if an == "href" && name != "image" && external(av) {
                let t = av.trim().to_ascii_lowercase();
                if t.starts_with("file:") {
                    add(&mut report.disabled, "`file:` references are disabled (no file is read)".into());
                } else {
                    add(&mut report.disabled, "external references are disabled (nothing is fetched)".into());
                }
            }
            if name == "image" && an == "href" && av.trim().to_ascii_lowercase().starts_with("file:") {
                add(&mut report.disabled, "`file:` references are disabled (no file is read)".into());
            }
            if av.contains("url(") {
                let inner = av.split("url(").nth(1).unwrap_or("").trim_start_matches(['\'', '"', ' ']);
                if !inner.starts_with('#') {
                    if inner.to_ascii_lowercase().starts_with("file:") {
                        add(&mut report.disabled, "`file:` references are disabled (no file is read)".into());
                    } else {
                        add(&mut report.disabled, "external resources are disabled (nothing is fetched)".into());
                    }
                } else if an == "fill" || an == "stroke" || an == "style" {
                    add(&mut report.lossy, "gradient and pattern paints are not imported".into());
                }
            }
            if name == "use" && an == "href" {
                add(&mut report.lossy, "`<use>` copies are not imported".into());
            }
        }
    }
    if !texts.is_empty() {
        add(&mut report.lossy, format!("SVG text is not imported (re-enter it as native text): {}", texts.join(" | ")));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
