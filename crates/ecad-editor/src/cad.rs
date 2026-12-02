//! Interactive native CAD tools (C1): drawing tools, selection and grips, object snapping,
//! precise coordinate entry, move, copy, rotate, scale, alignment and dimension editing, all
//! on the accepted C0 model.
//!
//! Interaction state (the tool's points, the drag, the selection, snap settings) lives here, in
//! the editor; nothing reaches the project until a gesture is committed, and then as one
//! transaction and one undo step through [`Editor`]'s command path. Previews are overlays.
//! Graphics never connect anything: snapping to an electrical connection point only borrows its
//! position.

pub mod edit;
pub mod snap;

use crate::{Editor, Hit, Key, Overlay, Tool};
use ecad_model::cad::geometry::{self, Curve};
use ecad_model::cad::{
    Align, Annotation, AnnotationId, BlockId, Dimension, DimensionKind, Fill, LayerId, Shape, Style, Transform,
};
use ecad_model::{Command, Point};
use serde::{Deserialize, Serialize};
use snap::{Index, Kind, Snap, Work};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// A CAD tool.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CadTool {
    Line,
    Polyline,
    Rectangle,
    Circle,
    /// Centre, start, end (counter-clockwise).
    Arc,
    Text,
    Hatch,
    Dimension(DimensionKind),
    Insert(BlockId),
    /// A PNG file placed through the human-controlled image import.
    Image,
    Move,
    Copy,
    Rotate,
    Scale,
}

impl CadTool {
    /// The tool's name for [`crate::session::UiEvent::Tool`]: `cad:line`, `cad:dimension:radius`,
    /// `cad:insert:<block uuid>` …
    pub fn name(&self) -> String {
        let simple = match self {
            CadTool::Line => "line",
            CadTool::Polyline => "polyline",
            CadTool::Rectangle => "rectangle",
            CadTool::Circle => "circle",
            CadTool::Arc => "arc",
            CadTool::Text => "text",
            CadTool::Hatch => "hatch",
            CadTool::Image => "image",
            CadTool::Move => "move",
            CadTool::Copy => "copy",
            CadTool::Rotate => "rotate",
            CadTool::Scale => "scale",
            CadTool::Dimension(k) => return format!("cad:dimension:{}", dimension_name(*k)),
            CadTool::Insert(b) => return format!("cad:insert:{}", b.0),
        };
        format!("cad:{simple}")
    }

    /// The tool a name stands for (blocks by UUID or name).
    pub fn parse(name: &str, p: &ecad_model::Project) -> Option<CadTool> {
        let rest = name.strip_prefix("cad:")?;
        Some(match rest {
            "line" => CadTool::Line,
            "polyline" => CadTool::Polyline,
            "rectangle" => CadTool::Rectangle,
            "circle" => CadTool::Circle,
            "arc" => CadTool::Arc,
            "text" => CadTool::Text,
            "hatch" => CadTool::Hatch,
            "image" => CadTool::Image,
            "move" => CadTool::Move,
            "copy" => CadTool::Copy,
            "rotate" => CadTool::Rotate,
            "scale" => CadTool::Scale,
            r if r.starts_with("dimension:") => CadTool::Dimension(match &r["dimension:".len()..] {
                "horizontal" => DimensionKind::Horizontal,
                "vertical" => DimensionKind::Vertical,
                "aligned" => DimensionKind::Aligned,
                "radius" => DimensionKind::Radius,
                "diameter" => DimensionKind::Diameter,
                "angle" => DimensionKind::Angle,
                _ => return None,
            }),
            r if r.starts_with("insert:") => {
                let reference = &r["insert:".len()..];
                let id = uuid::Uuid::parse_str(reference).ok().map(BlockId);
                let block =
                    p.cad.blocks.values().find(|b| Some(b.id) == id || b.name.eq_ignore_ascii_case(reference))?;
                CadTool::Insert(block.id)
            }
            _ => return None,
        })
    }

    /// Whether the tool works on the selection.
    pub fn modifies_selection(&self) -> bool {
        matches!(self, CadTool::Move | CadTool::Copy | CadTool::Rotate | CadTool::Scale)
    }
}

fn dimension_name(k: DimensionKind) -> &'static str {
    match k {
        DimensionKind::Horizontal => "horizontal",
        DimensionKind::Vertical => "vertical",
        DimensionKind::Aligned => "aligned",
        DimensionKind::Radius => "radius",
        DimensionKind::Diameter => "diameter",
        DimensionKind::Angle => "angle",
    }
}

/// The CAD tools' settings: snaps, ortho, the active layer and what new geometry gets.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub snap: snap::Modes,
    /// The snap and pick tolerance in screen pixels (the same at every zoom).
    pub aperture: f64,
    /// Points after the first are kept horizontal or vertical from the previous one.
    pub ortho: bool,
    /// The active layer new geometry goes on (`None`: no layer).
    pub layer: Option<LayerId>,
    pub text: String,
    pub text_height: f64,
    pub text_align: Align,
    pub hatch: Fill,
    pub dimension_text_height: f64,
    pub precision: u8,
    pub block_rotation: f64,
    pub block_scale: f64,
    /// The PNG the image tool places (chosen by a person).
    pub image: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            snap: snap::Modes::default(),
            aperture: 10.0,
            ortho: false,
            layer: None,
            text: "Text".into(),
            text_height: 3.5,
            text_align: Align::Left,
            hatch: Fill::Lines { angle: 45.0, spacing: 2.0 },
            dimension_text_height: 2.5,
            precision: 0,
            block_rotation: 0.0,
            block_scale: 1.0,
            image: None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Drag {
    Grip {
        id: AnnotationId,
        index: usize,
        start: Point,
        origin: Point,
        to: Point,
        moved: bool,
    },
    /// Moving (or with the command key, copying) the selection.
    Body {
        start: Point,
        grab: Point,
        to: Point,
        copy: bool,
        moved: bool,
    },
    Window {
        start: Point,
        to: Point,
    },
}

/// A stale dimension: its id, page and why.
pub type Stale = (AnnotationId, ecad_model::PageId, String);

/// The editor's CAD interaction state.
#[derive(Default)]
pub struct State {
    settings: Settings,
    pub(crate) selection: BTreeSet<AnnotationId>,
    /// Gesture points with every coincident source of each point's winning snap kind.
    points: Vec<(Point, BTreeSet<AnnotationId>)>,
    drag: Option<Drag>,
    snap: Option<Snap>,
    hover: Option<AnnotationId>,
    /// The last click on annotations, for picking the next of overlapping ones.
    last_click: Option<(Point, Vec<AnnotationId>, usize)>,
    shift: bool,
    command: bool,
    index: std::cell::RefCell<Index>,
    work: std::cell::Cell<Work>,
    /// Stale dimensions, computed once per revision.
    stale: std::cell::RefCell<Option<(u64, Vec<Stale>)>>,
    /// Millimetres per pixel of the aperture, set from the zoom.
    pub mm_per_pixel: f64,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("cad::State").field("selection", &self.selection).field("points", &self.points).finish()
    }
}

/// Polylines to draw a geometry with (arcs and circles in short chords).
pub fn polylines(g: &geometry::Geometry) -> Vec<Vec<Point>> {
    let mut out: Vec<Vec<Point>> = g.curves.iter().map(chords).collect();
    out.extend(g.areas.iter().map(|a| {
        let mut v = a.clone();
        v.extend(a.first().copied());
        v
    }));
    out
}

fn chords(c: &Curve) -> Vec<Point> {
    match *c {
        Curve::Segment { a, b } => vec![a, b],
        Curve::Circle { center, radius } => {
            (0..=72).map(|i| geometry::on_circle(center, radius, i as f64 * 5.0)).collect()
        }
        Curve::Arc { center, radius, start, end } => {
            let sweep = {
                let s = (end - start).rem_euclid(360.0);
                if s == 0.0 { 360.0 } else { s }
            };
            let n = ((sweep / 5.0).ceil() as usize).max(2);
            (0..=n).map(|i| geometry::on_circle(center, radius, start + sweep * i as f64 / n as f64)).collect()
        }
    }
}

/// A typed coordinate or value: `x;y`, `@dx;dy`, `@distance<angle`, or a number; a comma is a
/// decimal separator (`7,5` is 7.5).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Typed {
    Absolute(Point),
    Relative(Point),
    Polar { distance: f64, angle: f64 },
    Number(f64),
}

fn number(s: &str) -> Option<f64> {
    s.trim().replace(',', ".").parse::<f64>().ok().filter(|n| n.is_finite())
}

/// Parse a typed entry.
pub fn parse_typed(text: &str) -> Option<Typed> {
    let t = text.trim();
    let (relative, body) = match t.strip_prefix('@') {
        Some(rest) => (true, rest),
        None => (false, t),
    };
    if let Some((d, a)) = body.split_once('<') {
        let (distance, angle) = (number(d)?, number(a)?);
        return Some(Typed::Polar { distance, angle });
    }
    // `;` separates coordinates; a comma is a decimal separator (as the drawings print numbers).
    let pair = body.split_once(';');
    if let Some((x, y)) = pair {
        let p = Point::new(number(x)?, number(y)?);
        return Some(if relative { Typed::Relative(p) } else { Typed::Absolute(p) });
    }
    if relative {
        return None;
    }
    number(body).map(Typed::Number)
}

impl Editor {
    // ---- state for the shell ----

    pub fn cad_settings(&self) -> &Settings {
        &self.cad.settings
    }

    /// Change the CAD settings; an unknown layer or a non-positive size is refused.
    pub fn set_cad_settings(&mut self, settings: Settings) -> Result<(), String> {
        if settings.layer.is_some_and(|l| !self.project.cad.layers.contains_key(&l)) {
            return Err("no such layer".into());
        }
        let sizes = [settings.text_height, settings.dimension_text_height, settings.block_scale, settings.aperture];
        if sizes.iter().any(|v| !v.is_finite() || *v <= 0.0) || !settings.block_rotation.is_finite() {
            return Err("sizes must be positive numbers".into());
        }
        if settings.precision > 6 {
            return Err("at most 6 decimals".into());
        }
        self.cad.settings = Settings { aperture: settings.aperture.clamp(2.0, 50.0), ..settings };
        Ok(())
    }

    /// Millimetres per screen pixel at the current zoom: the snap aperture's scale.
    pub fn set_pixel_size(&mut self, mm: f64) {
        if mm.is_finite() && mm > 0.0 {
            self.cad.mm_per_pixel = mm;
        }
    }

    /// The selected annotations.
    pub fn cad_selection(&self) -> &BTreeSet<AnnotationId> {
        &self.cad.selection
    }

    /// Select these annotations (visible and unlocked ones on the shown page).
    pub fn select_annotations(&mut self, ids: &[AnnotationId]) {
        let index = self.index();
        let keep: BTreeSet<AnnotationId> =
            ids.iter().copied().filter(|id| index.geometry(*id).is_some() && !index.locked(*id)).collect();
        drop(index);
        self.cad.selection = keep;
        if !self.cad.selection.is_empty() {
            self.selection = None;
        }
    }

    /// The keyboard modifiers held (shift adds to a selection, the command key copies a drag).
    pub fn set_modifiers(&mut self, shift: bool, command: bool) {
        self.cad.shift = shift;
        self.cad.command = command;
    }

    /// The pointer's snapped position, when a CAD tool or drag is active.
    pub fn cad_snap(&self) -> Option<Snap> {
        self.cad.snap
    }

    /// How much the last snap query examined.
    pub fn cad_work(&self) -> Work {
        self.cad.work.get()
    }

    /// The CAD tool in use.
    pub fn cad_tool(&self) -> Option<&CadTool> {
        match &self.tool {
            Tool::Cad(t) => Some(t),
            _ => None,
        }
    }

    /// What the tool asks for next.
    pub fn cad_prompt(&self) -> String {
        let n = self.cad.points.len();
        let Some(tool) = self.cad_tool() else {
            return match self.cad.selection.len() {
                0 => String::new(),
                1 => "Drag a grip to edit, drag the annotation to move it (Ctrl: copy), Delete removes it".into(),
                k => format!("{k} annotations selected: drag to move (Ctrl: copy), align, distribute or Delete"),
            };
        };
        let s = match (tool, n) {
            (CadTool::Line, 0) => "Line: first point",
            (CadTool::Line, _) => "Line: next point (Enter or Esc ends)",
            (CadTool::Polyline | CadTool::Hatch, 0) => "First point",
            (CadTool::Polyline | CadTool::Hatch, _) => "Next point; click the first point to close, Enter to finish",
            (CadTool::Rectangle, 0) => "Rectangle: first corner",
            (CadTool::Rectangle, _) => "Rectangle: opposite corner",
            (CadTool::Circle, 0) => "Circle: centre",
            (CadTool::Circle, _) => "Circle: a point on it, or type the radius",
            (CadTool::Arc, 0) => "Arc: centre",
            (CadTool::Arc, 1) => "Arc: start point (or type the radius)",
            (CadTool::Arc, _) => "Arc: end point, counter-clockwise (or type the end angle)",
            (CadTool::Text, _) => "Text: insertion point",
            (CadTool::Dimension(DimensionKind::Radius | DimensionKind::Diameter), _) => "Pick a circle or arc",
            (CadTool::Dimension(DimensionKind::Angle), 0) => "Angle: vertex",
            (CadTool::Dimension(DimensionKind::Angle), 1) => "Angle: first leg",
            (CadTool::Dimension(DimensionKind::Angle), _) => "Angle: second leg (counter-clockwise)",
            (CadTool::Dimension(_), 0) => "Dimension: first point",
            (CadTool::Dimension(_), 1) => "Dimension: second point",
            (CadTool::Dimension(_), _) => "Dimension: place the dimension line",
            (CadTool::Insert(_), _) => "Block: insertion point",
            (CadTool::Image, 0) => "Image: lower-left corner",
            (CadTool::Image, _) => "Image: second corner (sets the width)",
            (CadTool::Move | CadTool::Copy, 0) => "Base point",
            (CadTool::Move | CadTool::Copy, _) => "Destination point, or type @dx;dy",
            (CadTool::Rotate, 0) => "Rotate: centre",
            (CadTool::Rotate, _) => "Rotate: angle point, or type the angle in degrees",
            (CadTool::Scale, 0) => "Scale: base point",
            (CadTool::Scale, 1) => "Scale: reference point, or type the factor",
            (CadTool::Scale, _) => "Scale: new point, or type the factor",
        };
        s.into()
    }

    /// The shown page's snap and selection index, rebuilt after a change or a page switch.
    pub(crate) fn index(&self) -> std::cell::Ref<'_, Index> {
        let stale = {
            let i = self.cad.index.borrow();
            i.scene != self.scene || i.page != Some(self.page)
        };
        if stale {
            *self.cad.index.borrow_mut() = Index::build(&self.project, self.page, self.scene);
        }
        self.cad.index.borrow()
    }

    fn tolerance(&self) -> f64 {
        let per = if self.cad.mm_per_pixel > 0.0 { self.cad.mm_per_pixel } else { self.hit_tolerance / 6.0 };
        self.cad.settings.aperture * per
    }

    fn connection_points(&self) -> Vec<Point> {
        if self.on_layout_page() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for f in self.project.functions_on(self.page) {
            let Ok(sym) = self.project.symbol(&f.symbol) else { continue };
            out.extend(sym.connection_points.iter().map(|cp| f.to_page(cp.at)));
        }
        out
    }

    /// Snap `p`, from `base` (the previous point), leaving out `exclude`; ortho applies to a
    /// point that didn't snap to an object.
    fn snap_point(&self, p: Point, base: Option<Point>, exclude: &BTreeSet<AnnotationId>) -> Snap {
        self.snap_point_with_sources(p, base, exclude).0
    }

    fn snap_point_with_sources(
        &self,
        p: Point,
        base: Option<Point>,
        exclude: &BTreeSet<AnnotationId>,
    ) -> (Snap, BTreeSet<AnnotationId>) {
        let index = self.index();
        let connections = self.connection_points();
        let s = &self.cad.settings;
        let query = snap::Query {
            at: p,
            tolerance: self.tolerance(),
            modes: s.snap,
            grid: self.grid,
            base,
            connections: &connections,
            exclude,
        };
        let (mut found, work, sources) = snap::snap_with_sources(&index, &query);
        self.cad.work.set(work);
        if s.ortho
            && let Some(b) = base
            && matches!(found.kind, Kind::Grid | Kind::Free)
        {
            let raw = if found.kind == Kind::Grid { found.at } else { p };
            found.at = if (raw.x - b.x).abs() >= (raw.y - b.y).abs() {
                Point::new(raw.x, b.y)
            } else {
                Point::new(b.x, raw.y)
            };
        }
        (found, sources)
    }

    fn gesture_base(&self) -> Option<Point> {
        self.cad.points.last().map(|(p, _)| *p)
    }

    fn new_style(&self) -> Style {
        Style { layer: self.cad.settings.layer, ..Style::default() }
    }

    /// Commit an edit as one undo step.
    fn commit_edit(&mut self, label: &str, edit: Result<edit::Edit, String>) -> bool {
        match edit {
            Ok(e) if e.commands.is_empty() => {
                self.status = "Nothing to change".into();
                false
            }
            Ok(e) => match self.execute(label, Command::Batch(e.commands)) {
                Ok(()) => {
                    if e.stale > 0 {
                        self.status = format!(
                            "{label}: {} dimension(s) measuring it could not follow and are now stale (reconcile or detach them)",
                            e.stale
                        );
                    }
                    true
                }
                Err(err) => {
                    self.status = err.to_string();
                    false
                }
            },
            Err(err) => {
                self.status = err;
                false
            }
        }
    }

    fn add_shape(&mut self, label: &str, shape: Shape) -> bool {
        let a = Annotation {
            id: AnnotationId::new(),
            page: self.page,
            shape,
            style: self.new_style(),
            order: edit::next_order(&self.project, self.page),
        };
        let ok =
            self.commit_edit(label, Ok(edit::Edit { commands: vec![Command::AddAnnotation(Box::new(a))], stale: 0 }));
        if ok {
            self.status = format!("{label}: done");
        }
        ok
    }

    fn selected_ids(&self) -> Vec<AnnotationId> {
        self.cad.selection.iter().copied().collect()
    }

    /// The shape the tool would make with the points so far and `cursor` as the next one.
    fn tool_shape(&self, tool: &CadTool, cursor: Point) -> Option<Shape> {
        let pts: Vec<Point> = self.cad.points.iter().map(|(p, _)| *p).chain([cursor]).collect();
        let s = &self.cad.settings;
        let shape = match (tool, pts.as_slice()) {
            (CadTool::Line, [a, b]) if geometry::distance(*a, *b) > geometry::EPSILON => Shape::Line { a: *a, b: *b },
            (CadTool::Polyline, v) if v.len() >= 2 => Shape::Polyline { points: v.to_vec(), closed: false },
            (CadTool::Hatch, v) if v.len() >= 3 => Shape::Hatch { boundary: v.to_vec(), fill: s.hatch },
            (CadTool::Hatch, [a, b]) => Shape::Line { a: *a, b: *b },
            (CadTool::Rectangle, [a, b]) => {
                let (lo, hi) = (Point::new(a.x.min(b.x), a.y.min(b.y)), Point::new(a.x.max(b.x), a.y.max(b.y)));
                Shape::Rectangle { min: lo, max: hi }
            }
            (CadTool::Circle, [c, p]) => Shape::Circle { center: *c, radius: geometry::distance(*c, *p) },
            (CadTool::Arc, [c, p]) => Shape::Circle { center: *c, radius: geometry::distance(*c, *p) },
            (CadTool::Arc, [c, a, b]) if geometry::distance(*c, *b) > geometry::EPSILON => Shape::Arc {
                center: *c,
                radius: geometry::distance(*c, *a),
                start: geometry::direction(*c, *a),
                end: geometry::direction(*c, *b),
            },
            (CadTool::Text, [at]) => Shape::Text {
                at: *at,
                height: s.text_height,
                value: s.text.clone(),
                rotation: 0.0,
                align: s.text_align,
            },
            (CadTool::Insert(block), [at]) => Shape::Insert {
                block: *block,
                at: *at,
                rotation: s.block_rotation,
                scale: s.block_scale,
                values: Default::default(),
            },
            (CadTool::Image, [a, b]) => {
                let (lo, hi) = (Point::new(a.x.min(b.x), a.y.min(b.y)), Point::new(a.x.max(b.x), a.y.max(b.y)));
                Shape::Rectangle { min: lo, max: hi }
            }
            (CadTool::Dimension(DimensionKind::Angle), [a, b]) => Shape::Line { a: *a, b: *b },
            (CadTool::Dimension(DimensionKind::Angle), [a, b, c]) => {
                Shape::Dimension(self.dimension(DimensionKind::Angle, *a, *b, Some(*c), 0.0))
            }
            (CadTool::Dimension(_), [a, b]) => Shape::Line { a: *a, b: *b },
            (CadTool::Dimension(kind), [a, b, place]) => {
                let d = self.dimension(*kind, *a, *b, None, 0.0);
                let Shape::Dimension(d) = geometry::with_grip(&Shape::Dimension(d.clone()), 2, *place).ok()? else {
                    return None;
                };
                Shape::Dimension(d)
            }
            _ => return None,
        };
        shape.validate().ok()?;
        Some(shape)
    }

    fn dimension(&self, kind: DimensionKind, a: Point, b: Point, c: Option<Point>, offset: f64) -> Dimension {
        Dimension {
            kind,
            a,
            b,
            c,
            offset,
            text_height: self.cad.settings.dimension_text_height,
            precision: self.cad.settings.precision,
            text: None,
            measures: None,
        }
    }

    /// Associate only when all definition points identify exactly one eligible common object.
    /// A shared corner is not resolved by a random UUID or drawing order; the other points
    /// can disambiguate it. If they cannot, the dimension remains free.
    fn measured(&self, points: &[(Point, BTreeSet<AnnotationId>)], dimension: &Dimension) -> Option<AnnotationId> {
        let mut common = points.first()?.1.iter().copied().filter(|id| {
            points.iter().all(|(_, sources)| sources.contains(id))
                && self
                    .project
                    .annotations
                    .get(id)
                    .is_some_and(|target| target.page == self.page && !matches!(target.shape, Shape::Dimension(_)))
        });
        let id = common.next()?;
        if common.next().is_some() {
            return None;
        }
        let target = self.project.annotations.get(&id)?;
        // A newly associated dimension must already be current under the model's definition.
        matches!(
            geometry::dimension_status(&self.project.cad, dimension, Some(target)),
            geometry::DimensionStatus::Current
        )
        .then_some(id)
    }

    /// The transform the selection tools would apply with `cursor` as the next point.
    fn tool_transform(&self, tool: &CadTool, cursor: Point) -> Option<Transform> {
        let pts: Vec<Point> = self.cad.points.iter().map(|(p, _)| *p).collect();
        match (tool, pts.as_slice()) {
            (CadTool::Move | CadTool::Copy, [base]) => {
                Some(Transform { offset: Point::new(cursor.x - base.x, cursor.y - base.y), rotation: 0.0, scale: 1.0 })
            }
            (CadTool::Rotate, [base]) if geometry::distance(*base, cursor) > 0.0 => {
                Some(edit::about(*base, geometry::direction(*base, cursor), 1.0, Point::ZERO))
            }
            (CadTool::Scale, [base, reference]) => {
                let r0 = geometry::distance(*base, *reference);
                let r1 = geometry::distance(*base, cursor);
                (r0 > 0.0 && r1 > 0.0).then(|| edit::about(*base, 0.0, r1 / r0, Point::ZERO))
            }
            _ => None,
        }
    }

    /// Apply a transform tool to the selection.
    fn commit_transform(&mut self, tool: &CadTool, t: Transform) -> bool {
        let ids = self.selected_ids();
        let n = ids.len();
        match tool {
            CadTool::Copy => match edit::copy(&self.project, &ids, t.offset) {
                Ok((e, _)) => self.commit_edit(&format!("Copy {n} annotation(s)"), Ok(e)),
                Err(e) => self.commit_edit("Copy", Err(e)),
            },
            CadTool::Move => {
                let e = edit::transform(&self.project, &ids, t);
                self.commit_edit(&format!("Move {n} annotation(s)"), e)
            }
            CadTool::Rotate => {
                let e = edit::transform(&self.project, &ids, t);
                self.commit_edit(&format!("Rotate {n} annotation(s) by {}°", t.rotation), e)
            }
            _ => {
                let e = edit::transform(&self.project, &ids, t);
                self.commit_edit(&format!("Scale {n} annotation(s) by {}", t.scale), e)
            }
        }
    }

    /// A point for the active tool: commit when the gesture is complete.
    fn cad_click(&mut self, tool: CadTool, at: Point, sources: BTreeSet<AnnotationId>) {
        let label = |what: &str| format!("Draw {what}");
        let n = self.cad.points.len();
        // Closing a polyline or hatch on its first point.
        if matches!(tool, CadTool::Polyline | CadTool::Hatch)
            && n >= 2
            && self.cad.points.first().is_some_and(|(p, _)| geometry::distance(*p, at) <= geometry::EPSILON)
        {
            self.finish_path(&tool, true);
            return;
        }
        if tool.modifies_selection() && self.cad.selection.is_empty() {
            self.status = "Select annotations first".into();
            return;
        }
        if matches!(tool, CadTool::Rotate) && n == 1 {
            if let Some(t) = self.tool_transform(&tool, at) {
                self.commit_transform(&tool, t);
                self.cad.points.clear();
            }
            return;
        }
        if matches!(tool, CadTool::Move | CadTool::Copy) && n == 1 {
            if let Some(t) = self.tool_transform(&tool, at) {
                let done = self.commit_transform(&tool, t);
                // Copy goes on from the same base; move is finished.
                if !(done && tool == CadTool::Copy) {
                    self.cad.points.clear();
                }
            }
            return;
        }
        if matches!(tool, CadTool::Scale) && n == 2 {
            match self.tool_transform(&tool, at) {
                Some(t) => {
                    self.commit_transform(&tool, t);
                    self.cad.points.clear();
                }
                None => self.status = "The scale points must differ from the base point".into(),
            }
            return;
        }
        let complete = match &tool {
            CadTool::Line | CadTool::Rectangle | CadTool::Circle | CadTool::Image => n == 1,
            CadTool::Arc => n == 2,
            CadTool::Text | CadTool::Insert(_) => n == 0,
            CadTool::Dimension(_) => n == 2,
            CadTool::Polyline | CadTool::Hatch | CadTool::Move | CadTool::Copy | CadTool::Rotate | CadTool::Scale => {
                false
            }
        };
        if !complete {
            if matches!(tool, CadTool::Polyline | CadTool::Hatch | CadTool::Arc)
                && self.cad.points.last().is_some_and(|(p, _)| geometry::distance(*p, at) <= geometry::EPSILON)
            {
                self.status = "Pick a distinct point".into();
                return;
            }
            self.cad.points.push((at, sources));
            return;
        }
        if tool == CadTool::Image {
            self.place_image(at);
            return;
        }
        let Some(shape) = self.tool_shape(&tool, at) else {
            self.status = "That would make degenerate geometry: pick another point".into();
            return;
        };
        let shape = match (tool.clone(), shape) {
            (CadTool::Dimension(_), Shape::Dimension(mut d)) => {
                let mut pts = self.cad.points.clone();
                if d.kind == DimensionKind::Angle {
                    pts.push((at, sources.clone()));
                }
                d.measures = self.measured(&pts, &d);
                Shape::Dimension(d)
            }
            (_, s) => s,
        };
        let what = match &tool {
            CadTool::Dimension(k) => format!("{} dimension", dimension_name(*k)),
            CadTool::Insert(b) => format!("block {}", self.project.cad.blocks.get(b).map_or("", |b| b.name.as_str())),
            other => other.name().trim_start_matches("cad:").to_owned(),
        };
        if self.add_shape(&label(&what), shape) {
            // A line goes on from where it ended.
            self.cad.points.clear();
            if tool == CadTool::Line {
                self.cad.points.push((at, sources));
            }
        }
    }

    fn finish_path(&mut self, tool: &CadTool, closed: bool) {
        let pts: Vec<Point> = self.cad.points.iter().map(|(p, _)| *p).collect();
        let shape = match tool {
            CadTool::Hatch => Shape::Hatch { boundary: pts, fill: self.cad.settings.hatch },
            _ => Shape::Polyline { points: pts, closed },
        };
        if shape.validate().is_err() {
            self.status = "Not enough points".into();
            return;
        }
        let what = if *tool == CadTool::Hatch { "hatch" } else { "polyline" };
        if self.add_shape(&format!("Draw {what}"), shape) {
            self.cad.points.clear();
        }
    }

    fn place_image(&mut self, at: Point) {
        let Some(a) = self.cad.points.first().map(|(p, _)| *p) else { return };
        let Some(file) = self.cad.settings.image.clone() else {
            self.status = "Choose the PNG file to place first".into();
            self.cad.points.clear();
            return;
        };
        let width = (at.x - a.x).abs();
        let mut args = serde_json::json!({
            "page": self.project.page(self.page).map(|p| p.name.clone()).unwrap_or_default(),
            "file": file.display().to_string(),
            "x": a.x.min(at.x).to_string(),
            "y": a.y.min(at.y).to_string(),
            "width": width.to_string(),
        });
        if let Some(l) = self.cad.settings.layer {
            args["layer"] = serde_json::json!(l.0.to_string());
        }
        match crate::registry::lower(&self.project, "add_cad_image", &args) {
            Ok(l) => {
                let r = self.run(&l.label, l.commands);
                match r {
                    Ok(()) => {
                        self.status = "Image placed".into();
                        self.cad.points.clear();
                    }
                    Err(e) => self.status = e.to_string(),
                }
            }
            Err(e) => self.status = e,
        }
    }

    /// Radius and diameter dimensions pick their circle or arc.
    fn pick_circle(&mut self, kind: DimensionKind, p: Point) {
        let tol = self.tolerance();
        let found = {
            let index = self.index();
            index.hits(p, tol, true).into_iter().find_map(|id| {
                let a = self.project.annotations.get(&id)?;
                matches!(a.shape, Shape::Circle { .. } | Shape::Arc { .. }).then_some(id)
            })
        };
        let Some(id) = found else {
            self.status = "Pick a circle or an arc".into();
            return;
        };
        let (center, radius) = match self.project.annotations.get(&id).map(|a| &a.shape) {
            Some(Shape::Circle { center, radius } | Shape::Arc { center, radius, .. }) => (*center, *radius),
            _ => return,
        };
        let angle = if geometry::distance(center, p) == 0.0 { 45.0 } else { geometry::direction(center, p) };
        let mut d = self.dimension(kind, center, geometry::on_circle(center, radius, angle), None, 0.0);
        d.measures = Some(id);
        self.add_shape(&format!("Draw {} dimension", dimension_name(kind)), Shape::Dimension(d));
    }

    /// Pointer down for CAD: a tool's point, a grip, an annotation, or a window. `true` when
    /// handled here.
    pub(crate) fn cad_pointer_down(&mut self, p: Point, hit: &Option<Hit>) -> bool {
        match self.tool.clone() {
            Tool::Cad(tool) => {
                self.selection = None;
                if let CadTool::Dimension(k @ (DimensionKind::Radius | DimensionKind::Diameter)) = tool {
                    self.pick_circle(k, p);
                    return true;
                }
                let exclude = if tool.modifies_selection() { self.cad.selection.clone() } else { BTreeSet::new() };
                let (s, sources) = self.snap_point_with_sources(p, self.gesture_base(), &exclude);
                self.cad.snap = Some(s);
                self.cad_click(tool, s.at, sources);
                true
            }
            Tool::Select => {
                if hit.is_some() {
                    if !self.cad.shift {
                        self.cad.selection.clear();
                    }
                    return false;
                }
                let tol = self.tolerance();
                // A grip of a selected annotation first.
                if self.cad.selection.len() <= 64 {
                    let grip = self.cad.selection.iter().find_map(|id| {
                        let a = self.project.annotations.get(id)?;
                        geometry::grips(&a.shape)
                            .into_iter()
                            .find(|g| geometry::distance(g.at, p) <= tol)
                            .map(|g| (*id, g.index, g.at))
                    });
                    if let Some((id, index, at)) = grip {
                        self.cad.drag = Some(Drag::Grip { id, index, start: p, origin: at, to: at, moved: false });
                        return true;
                    }
                }
                let hits = self.index().hits(p, tol, false);
                self.selection = None;
                if hits.is_empty() {
                    if !self.cad.shift {
                        self.cad.selection.clear();
                    }
                    self.cad.drag = Some(Drag::Window { start: p, to: p });
                    self.cad.last_click = None;
                    return true;
                }
                // Clicking again on the same spot picks the next of overlapping annotations.
                let k = match &self.cad.last_click {
                    Some((at, prev, k)) if geometry::distance(*at, p) <= tol && *prev == hits => (k + 1) % hits.len(),
                    _ => 0,
                };
                let id = hits[k];
                if self.cad.shift {
                    if !self.cad.selection.remove(&id) {
                        self.cad.selection.insert(id);
                    }
                } else {
                    if k != 0 || !self.cad.selection.contains(&id) {
                        self.cad.selection = BTreeSet::from([id]);
                    }
                    let grab = self.snap_point(p, None, &BTreeSet::new()).at;
                    self.cad.drag = Some(Drag::Body { start: p, grab, to: grab, copy: self.cad.command, moved: false });
                }
                self.cad.last_click = Some((p, hits, k));
                true
            }
            _ => false,
        }
    }

    /// Pointer movement for CAD; `true` when it belongs to a CAD gesture.
    pub(crate) fn cad_pointer_move(&mut self, p: Point) -> bool {
        let tol = self.tolerance();
        match self.cad.drag {
            Some(Drag::Grip { id, index, start, origin, .. }) => {
                let moved = geometry::distance(p, start) > geometry::EPSILON;
                let wanted = Point::new(origin.x + p.x - start.x, origin.y + p.y - start.y);
                let to = if moved {
                    let s = self.snap_point(wanted, None, &BTreeSet::from([id]));
                    self.cad.snap = Some(s);
                    s.at
                } else {
                    self.cad.snap = None;
                    origin
                };
                self.cad.drag = Some(Drag::Grip { id, index, start, origin, to, moved: to != origin });
                true
            }
            Some(Drag::Body { start, grab, copy, .. }) => {
                let moved = geometry::distance(p, start) > tol / 2.0;
                let wanted = Point::new(grab.x + p.x - start.x, grab.y + p.y - start.y);
                let to = if moved {
                    let exclude = self.cad.selection.clone();
                    let s = self.snap_point(wanted, Some(grab), &exclude);
                    self.cad.snap = Some(s);
                    s.at
                } else {
                    self.cad.snap = None;
                    grab
                };
                self.cad.drag = Some(Drag::Body { start, grab, to, copy, moved });
                true
            }
            Some(Drag::Window { start, .. }) => {
                self.cad.drag = Some(Drag::Window { start, to: p });
                true
            }
            None => {
                if let Tool::Cad(tool) = &self.tool {
                    let exclude = if tool.modifies_selection() { self.cad.selection.clone() } else { BTreeSet::new() };
                    self.cad.snap = Some(self.snap_point(p, self.gesture_base(), &exclude));
                    self.cad.hover = None;
                    return false;
                }
                self.cad.snap = None;
                self.cad.hover = if matches!(self.tool, Tool::Select) && self.hover.is_none() {
                    self.index().hits(p, tol, false).first().copied()
                } else {
                    None
                };
                false
            }
        }
    }

    /// Pointer up: finish a grip edit, a move or copy, or a window selection.
    pub(crate) fn cad_pointer_up(&mut self, p: Point) -> bool {
        if self.cad.drag.is_none() {
            return false;
        }
        // Release coordinates are authoritative even if the shell coalesced the last move.
        self.cad_pointer_move(p);
        let Some(drag) = self.cad.drag.take() else { return false };
        match drag {
            Drag::Grip { id, index, to, moved, .. } => {
                if moved {
                    let kind = self.project.annotations.get(&id).map_or("annotation", |a| a.shape.kind_name());
                    let e = edit::grip(&self.project, id, index, to);
                    self.commit_edit(&format!("Edit {kind}"), e);
                }
            }
            Drag::Body { grab, to, copy, moved, .. } => {
                if moved && geometry::distance(grab, to) > 0.0 {
                    let by = Point::new(to.x - grab.x, to.y - grab.y);
                    let ids = self.selected_ids();
                    let n = ids.len();
                    if copy {
                        match edit::copy(&self.project, &ids, by) {
                            Ok((e, new)) => {
                                if self.commit_edit(&format!("Copy {n} annotation(s)"), Ok(e)) {
                                    self.cad.selection = new.into_iter().collect();
                                }
                            }
                            Err(e) => self.status = e,
                        }
                    } else {
                        let e =
                            edit::transform(&self.project, &ids, Transform { offset: by, rotation: 0.0, scale: 1.0 });
                        self.commit_edit(&format!("Move {n} annotation(s)"), e);
                    }
                    self.cad.last_click = None;
                }
            }
            Drag::Window { start, .. } => {
                let tol = self.tolerance();
                if geometry::distance(start, p) > tol {
                    let lo = Point::new(start.x.min(p.x), start.y.min(p.y));
                    let hi = Point::new(start.x.max(p.x), start.y.max(p.y));
                    // Dragged right to left: crossing; left to right: window.
                    let found = self.index().window(lo, hi, p.x < start.x);
                    self.cad.selection.extend(found);
                }
            }
        }
        self.cad.snap = None;
        true
    }

    /// Keys for CAD; `true` when handled here.
    pub(crate) fn cad_key(&mut self, key: Key) -> bool {
        match key {
            Key::Escape => {
                if self.cad.drag.take().is_some() {
                    self.status = "Cancelled".into();
                    return true;
                }
                if !self.cad.points.is_empty() {
                    self.cad.points.clear();
                    self.status = "Cancelled".into();
                    return true;
                }
                if matches!(self.tool, Tool::Cad(_)) {
                    self.tool = Tool::Select;
                    self.cad.snap = None;
                    return true;
                }
                if !self.cad.selection.is_empty() {
                    self.cad.selection.clear();
                    return true;
                }
                false
            }
            Key::Enter => {
                if let Tool::Cad(tool) = self.tool.clone() {
                    match tool {
                        CadTool::Polyline | CadTool::Hatch => self.finish_path(&tool, false),
                        _ => self.cad.points.clear(),
                    }
                    return true;
                }
                false
            }
            Key::Delete if !self.cad.selection.is_empty() && !matches!(self.tool, Tool::Cad(_)) => {
                let ids = self.selected_ids();
                let n = ids.len();
                let e = edit::remove(&self.project, &ids);
                if self.commit_edit(&format!("Delete {n} annotation(s)"), e) {
                    self.cad.selection.clear();
                }
                true
            }
            Key::Rotate if !self.cad.selection.is_empty() => {
                self.set_tool(Tool::Cad(CadTool::Rotate));
                true
            }
            Key::Mirror if !self.cad.selection.is_empty() => {
                // Mirroring isn't a transform the model has (uniform scale only): refused
                // rather than approximated.
                self.status = "Annotations can't be mirrored (only moved, turned and scaled uniformly)".into();
                true
            }
            _ => false,
        }
    }

    /// A typed coordinate or value for the active tool (see [`parse_typed`]).
    pub fn cad_input(&mut self, text: &str) {
        let Tool::Cad(tool) = self.tool.clone() else {
            self.status = "Choose a CAD tool first".into();
            return;
        };
        let Some(typed) = parse_typed(text) else {
            self.status =
                format!("Not a coordinate or number: `{}` (x;y, @dx;dy, @distance<angle, or a value)", text.trim());
            return;
        };
        let n = self.cad.points.len();
        let base = self.gesture_base();
        let point = match (typed, &tool, n) {
            (Typed::Number(angle), CadTool::Rotate, 1) => {
                if let Some(b) = base {
                    self.commit_transform(&tool, edit::about(b, angle, 1.0, Point::ZERO));
                    self.cad.points.clear();
                }
                return;
            }
            (Typed::Number(f), CadTool::Scale, 1 | 2) => {
                if f <= 0.0 {
                    self.status = "The factor must be greater than 0".into();
                    return;
                }
                if let Some(b) = self.cad.points.first().map(|(p, _)| *p) {
                    self.commit_transform(&tool, edit::about(b, 0.0, f, Point::ZERO));
                    self.cad.points.clear();
                }
                return;
            }
            (Typed::Number(r), CadTool::Circle | CadTool::Arc, 1) => {
                let Some(c) = base else { return };
                Point::new(c.x + r, c.y)
            }
            (Typed::Number(angle), CadTool::Arc, 2) => {
                let Some(c) = self.cad.points.first().map(|(p, _)| *p) else { return };
                let r = base.map_or(0.0, |s| geometry::distance(c, s));
                geometry::on_circle(c, r, angle)
            }
            (Typed::Absolute(p), ..) => p,
            (Typed::Relative(d), ..) => {
                let Some(b) = base else {
                    self.status = "A relative point needs a previous point".into();
                    return;
                };
                Point::new(b.x + d.x, b.y + d.y)
            }
            (Typed::Polar { distance, angle }, ..) => {
                let Some(b) = base else {
                    self.status = "A relative point needs a previous point".into();
                    return;
                };
                geometry::on_circle(b, distance, angle)
            }
            (Typed::Number(d), ..) => {
                // A distance along the pointer's direction (kept square with ortho).
                let Some(b) = base else {
                    self.status = "Type x;y for the first point".into();
                    return;
                };
                let toward = self.cad.snap.map_or(self.cursor, |s| s.at);
                let angle = if geometry::distance(b, toward) == 0.0 { 0.0 } else { geometry::direction(b, toward) };
                let angle = if self.cad.settings.ortho { (angle / 90.0).round() * 90.0 } else { angle };
                geometry::on_circle(b, d, angle)
            }
        };
        if let CadTool::Dimension(k @ (DimensionKind::Radius | DimensionKind::Diameter)) = tool {
            self.pick_circle(k, point);
            return;
        }
        self.cad_click(tool, point, BTreeSet::new());
    }

    /// Forget CAD state that no longer applies (after a change, an undo or a page switch).
    pub(crate) fn cad_forget(&mut self) {
        let page = self.page;
        let project = &self.project;
        self.cad.selection.retain(|id| {
            project.annotations.get(id).is_some_and(|a| {
                a.page == page
                    && project.cad.resolve(&a.style).visible
                    && !a.style.layer.and_then(|l| project.cad.layers.get(&l)).is_some_and(|l| l.locked)
            })
        });
        if self.cad.settings.layer.is_some_and(|l| !project.cad.layers.contains_key(&l)) {
            self.cad.settings.layer = None;
        }
        if let Tool::Cad(CadTool::Insert(b)) = self.tool
            && !project.cad.blocks.contains_key(&b)
        {
            self.tool = Tool::Select;
        }
        self.cad.hover = None;
    }

    /// Reset the gesture (a new tool or page).
    pub(crate) fn cad_reset(&mut self) {
        self.cad.points.clear();
        self.cad.drag = None;
        self.cad.snap = None;
        self.cad.last_click = None;
    }

    /// Align the selection (registry operation `align_annotations`).
    pub fn align_selection(&mut self, mode: edit::AlignMode) {
        let ids = self.selected_ids();
        let e = edit::align(&self.project, &ids, mode);
        self.commit_edit("Align annotations", e);
    }

    /// Distribute the selection evenly (registry operation `distribute_annotations`).
    pub fn distribute_selection(&mut self, vertical: bool) {
        let ids = self.selected_ids();
        let e = edit::distribute(&self.project, &ids, vertical);
        self.commit_edit("Distribute annotations", e);
    }

    /// The overlays of the CAD tools: selection, grips, previews, the snap marker, the
    /// selection window and stale dimensions.
    pub(crate) fn cad_overlays(&self, out: &mut Vec<Overlay>) {
        let index = self.index();
        let preview = |shape: &Shape| polylines(&geometry::geometry(&self.project.cad, shape, &Transform::IDENTITY));
        if let Some(id) = self.cad.hover.filter(|h| !self.cad.selection.contains(h))
            && let Some(g) = index.geometry(id)
        {
            out.push(Overlay::CadShape { lines: polylines(g), mark: Mark::Hover });
        }
        for id in &self.cad.selection {
            if let Some(g) = index.geometry(*id) {
                out.push(Overlay::CadShape { lines: polylines(g), mark: Mark::Selected });
            }
        }
        let cursor = self.cad.snap.map_or(self.cursor, |s| s.at);
        // The gesture's preview.
        match (&self.tool, self.cad.drag) {
            (_, Some(Drag::Grip { id, index: i, to, .. })) => {
                if let Some(a) = self.project.annotations.get(&id)
                    && let Ok(shape) = geometry::with_grip(&a.shape, i, to)
                {
                    out.push(Overlay::CadShape { lines: preview(&shape), mark: Mark::Preview });
                }
            }
            (_, Some(Drag::Body { grab, to, moved: true, .. })) => {
                let t = Transform { offset: Point::new(to.x - grab.x, to.y - grab.y), rotation: 0.0, scale: 1.0 };
                for id in &self.cad.selection {
                    if let Some(a) = self.project.annotations.get(id)
                        && let Ok(shape) = a.shape.transformed(&t)
                    {
                        out.push(Overlay::CadShape { lines: preview(&shape), mark: Mark::Preview });
                    }
                }
            }
            (_, Some(Drag::Window { start, to })) => {
                out.push(Overlay::Window {
                    min: Point::new(start.x.min(to.x), start.y.min(to.y)),
                    max: Point::new(start.x.max(to.x), start.y.max(to.y)),
                    crossing: to.x < start.x,
                });
            }
            (Tool::Cad(tool), None) => {
                if tool.modifies_selection() {
                    if let Some(t) = self.tool_transform(tool, cursor) {
                        for id in &self.cad.selection {
                            if let Some(a) = self.project.annotations.get(id)
                                && let Ok(shape) = a.shape.transformed(&t)
                            {
                                out.push(Overlay::CadShape { lines: preview(&shape), mark: Mark::Preview });
                            }
                        }
                    }
                    if let Some(b) = self.gesture_base() {
                        out.push(Overlay::RubberBand { points: vec![b, cursor] });
                    }
                } else if let Some(shape) = self.tool_shape(tool, cursor) {
                    out.push(Overlay::CadShape { lines: preview(&shape), mark: Mark::Preview });
                }
            }
            _ => {}
        }
        // Grips of the selection (not while a tool draws).
        if !matches!(self.tool, Tool::Cad(_)) && self.cad.selection.len() <= 64 {
            for id in &self.cad.selection {
                if let Some(a) = self.project.annotations.get(id) {
                    for g in geometry::grips(&a.shape) {
                        let hot = matches!(self.cad.drag, Some(Drag::Grip { id: d, index, .. }) if d == *id && index == g.index);
                        out.push(Overlay::Grip { at: g.at, kind: g.kind, hot });
                    }
                }
            }
        }
        if let Some(s) = self.cad.snap
            && s.kind != Kind::Free
        {
            out.push(Overlay::Snap { at: s.at, kind: s.kind });
        }
        for (id, page, reason) in self.stale_dimensions() {
            if page != self.page {
                continue;
            }
            if let Some(Shape::Dimension(d)) = self.project.annotations.get(&id).map(|a| &a.shape) {
                out.push(Overlay::Stale { at: geometry::dimension_parts(d).1, message: reason });
            }
        }
    }

    /// The project's stale dimensions (id, page, why), computed once per change.
    pub fn stale_dimensions(&self) -> Vec<Stale> {
        let mut cache = self.cad.stale.borrow_mut();
        if cache.as_ref().is_none_or(|(rev, _)| *rev != self.revision) {
            *cache = Some((self.revision, self.project.stale_dimensions()));
        }
        cache.as_ref().map(|(_, v)| v.clone()).unwrap_or_default()
    }

    /// The number of annotations the shown page's snap index holds, and how many were cut short.
    pub fn cad_index_size(&self) -> (usize, usize) {
        let i = self.index();
        (i.len(), i.truncated)
    }
}

/// How a CAD shape overlay is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mark {
    Hover,
    Selected,
    /// What a gesture would make, not in the project yet.
    Preview,
}

#[cfg(test)]
mod tests;
