//! Native 2D CAD geometry (C0, D11, D30): graphical annotations on pages, layers with their
//! graphical attributes, reusable blocks with attributes, and dimensions.
//!
//! The model owns the geometry, in page millimetres (y up), like everything else on a page.
//! Rendering and export are `ecad-view`'s (CADCraft behind the adapter); this module has no
//! rendering or UI dependency. CAD geometry is **independent of electrical connectivity**: it
//! has no terminals, nodes or wires, and no command here reads or changes devices, terminals,
//! nodes, wires, PLC channels or numbering. A line drawn over a connection point, or a block
//! moved onto one, connects nothing.
//!
//! Every edit is a [`crate::Command`] (`PutCadLayer`, `PutCadBlock`, `AddAnnotation` …) with its
//! exact inverse, so undo and redo restore the project byte for byte.

use crate::geometry::Point;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

macro_rules! cad_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub Uuid);

        impl $name {
            pub fn new() -> Self {
                $name(Uuid::new_v4())
            }
            pub const fn from_u128(v: u128) -> Self {
                $name(Uuid::from_u128(v))
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }
    };
}

cad_id!(
    /// A graphical layer.
    LayerId
);
cad_id!(
    /// A reusable graphical block definition.
    BlockId
);
cad_id!(
    /// One graphical annotation on a page.
    AnnotationId
);

/// Resource limits: a drawing or a block that exceeds them is refused, never truncated.
pub mod limits {
    /// Points of one polyline or hatch boundary.
    pub const POINTS: usize = 10_000;
    /// Characters of one text or attribute value.
    pub const TEXT: usize = 4_096;
    /// Annotations in a project.
    pub const ANNOTATIONS: usize = 200_000;
    /// Layers in a project.
    pub const LAYERS: usize = 1_000;
    /// Block definitions in a project.
    pub const BLOCKS: usize = 10_000;
    /// Items of one block definition.
    pub const BLOCK_ITEMS: usize = 10_000;
    /// Attribute definitions of one block.
    pub const ATTRIBUTES: usize = 256;
    /// Nesting depth of blocks inside blocks.
    pub const BLOCK_DEPTH: usize = 8;
    /// Primitives one insert may expand to, nested blocks included.
    pub const EXPANSION: u64 = 1_000_000;
    /// Largest coordinate magnitude, in mm (1 km).
    pub const COORDINATE: f64 = 1.0e6;
    /// Image side, in pixels.
    pub const IMAGE_PIXELS: u32 = 8_192;
    /// Image file size, in bytes.
    pub const IMAGE_BYTES: usize = 16 * 1024 * 1024;
}

#[derive(Debug, PartialEq, thiserror::Error)]
#[error("{0}")]
pub struct CadError(pub String);

fn invalid(reason: impl Into<String>) -> CadError {
    CadError(reason.into())
}

type Result<T> = std::result::Result<T, CadError>;

/// How lines are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LineStyle {
    #[default]
    Continuous,
    Dashed,
    Dotted,
    DashDot,
}

/// ISO 128 line weights, in hundredths of a millimetre.
pub const LINE_WEIGHTS: [u16; 10] = [13, 18, 25, 35, 50, 70, 100, 140, 200, 0];

/// A graphical layer. Its colour, line style and weight are what an annotation on it uses for
/// what it doesn't set itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    pub id: LayerId,
    pub name: String,
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub visible: bool,
    /// Annotations on a locked layer can't be added, changed or removed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    pub color: [u8; 3],
    #[serde(default)]
    pub line_style: LineStyle,
    /// Hundredths of a millimetre, one of [`LINE_WEIGHTS`] (0: the thinnest the output has).
    pub line_weight: u16,
    /// Rendering order: lower first (underneath), then by id.
    #[serde(default)]
    pub order: u64,
}

fn yes() -> bool {
    true
}

fn is_yes(v: &bool) -> bool {
    *v
}

impl Layer {
    pub fn new(id: LayerId, name: &str) -> Self {
        Layer {
            id,
            name: name.to_owned(),
            visible: true,
            locked: false,
            color: [0, 0, 0],
            line_style: LineStyle::Continuous,
            line_weight: 25,
            order: 0,
        }
    }
}

/// An annotation's own attributes; each one unset follows its layer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Style {
    /// `None`: the project's default annotation layer (attributes below or the defaults).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<LayerId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_style: Option<LineStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_weight: Option<u16>,
}

/// Attributes after inheritance: the annotation's own, else its layer's, else the defaults.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Resolved {
    pub color: [u8; 3],
    pub line_style: LineStyle,
    pub line_weight: u16,
    pub visible: bool,
}

/// What an annotation on no layer uses.
pub const DEFAULT_ATTRIBUTES: Resolved =
    Resolved { color: [0, 0, 0], line_style: LineStyle::Continuous, line_weight: 25, visible: true };

/// Text anchoring.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Align {
    /// Left end of the baseline.
    #[default]
    Left,
    Center,
    Right,
}

/// A hatch's fill.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum Fill {
    Solid,
    /// Parallel lines `spacing` mm apart at `angle` degrees.
    Lines {
        angle: f64,
        spacing: f64,
    },
}

/// What a dimension measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DimensionKind {
    /// The horizontal distance between `a` and `b`.
    Horizontal,
    /// The vertical distance between `a` and `b`.
    Vertical,
    /// The true distance between `a` and `b`.
    Aligned,
    /// The radius of the circle or arc centred at `a` through `b`.
    Radius,
    /// Its diameter.
    Diameter,
    /// The angle at `a` from `b` to `c`, counter-clockwise, in degrees.
    Angle,
}

/// A dimension: definition points in page millimetres, the dimension line's offset, and
/// optionally the annotation it measures (an explicit reference that must exist). The value is
/// computed from the definition points ([`Dimension::measurement`]): it never depends on zoom or
/// rendering resolution. No constraint solving: moving the measured geometry doesn't move the
/// dimension.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dimension {
    pub kind: DimensionKind,
    pub a: Point,
    pub b: Point,
    /// The angle's second leg (angle dimensions only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub c: Option<Point>,
    /// Distance of the dimension line from the measured points (linear) or of the text from the
    /// arc (radius, diameter, angle), in mm.
    #[serde(default)]
    pub offset: f64,
    pub text_height: f64,
    /// Decimals shown.
    #[serde(default)]
    pub precision: u8,
    /// Replaces the measured text (`<>` stands for the measurement).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measures: Option<AnnotationId>,
}

impl Dimension {
    /// The measured value: millimetres, or degrees for an angle.
    pub fn measurement(&self) -> f64 {
        let (a, b) = (self.a, self.b);
        match self.kind {
            DimensionKind::Horizontal => (b.x - a.x).abs(),
            DimensionKind::Vertical => (b.y - a.y).abs(),
            DimensionKind::Aligned | DimensionKind::Radius => (b.x - a.x).hypot(b.y - a.y),
            DimensionKind::Diameter => 2.0 * (b.x - a.x).hypot(b.y - a.y),
            DimensionKind::Angle => {
                let c = self.c.unwrap_or(b);
                let start = (b.y - a.y).atan2(b.x - a.x);
                let end = (c.y - a.y).atan2(c.x - a.x);
                (end - start).to_degrees().rem_euclid(360.0)
            }
        }
    }

    /// The text printed: the measurement at its precision (decimal comma, as the drawings
    /// print numbers), with `R`, `Ø` or `°`, or the override with `<>` replaced.
    pub fn label(&self) -> String {
        let decimals = usize::from(self.precision.min(6));
        let value = format!("{:.decimals$}", self.measurement()).replace('.', ",");
        let measured = match self.kind {
            DimensionKind::Radius => format!("R{value}"),
            DimensionKind::Diameter => format!("Ø{value}"),
            DimensionKind::Angle => format!("{value}°"),
            _ => value,
        };
        match &self.text {
            Some(t) => t.replace("<>", &measured),
            None => measured,
        }
    }
}

/// The geometry of an annotation or block item, in page (or block-local) millimetres.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum Shape {
    Line {
        a: Point,
        b: Point,
    },
    Polyline {
        points: Vec<Point>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        closed: bool,
    },
    /// Counter-clockwise from `start` to `end` degrees.
    Arc {
        center: Point,
        radius: f64,
        start: f64,
        end: f64,
    },
    Circle {
        center: Point,
        radius: f64,
    },
    Rectangle {
        min: Point,
        max: Point,
    },
    Text {
        at: Point,
        height: f64,
        value: String,
        #[serde(default)]
        rotation: f64,
        #[serde(default)]
        align: Align,
    },
    /// A filled closed boundary.
    Hatch {
        boundary: Vec<Point>,
        fill: Fill,
    },
    /// A raster image from the project's object store (its SHA-256), placed with its lower-left
    /// corner at `min`, `width` by `height` mm. Never a path outside the project.
    Image {
        min: Point,
        width: f64,
        height: f64,
        object: String,
        /// The image's pixel size, as its file states it.
        pixels: [u32; 2],
    },
    Dimension(Dimension),
    /// A reference to a block definition, placed at `at`, turned `rotation` degrees
    /// counter-clockwise and scaled uniformly, with attribute values by tag.
    Insert {
        block: BlockId,
        at: Point,
        #[serde(default)]
        rotation: f64,
        #[serde(default = "one")]
        scale: f64,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        values: BTreeMap<String, String>,
    },
}

fn one() -> f64 {
    1.0
}

/// A placement: rotate about the origin, scale uniformly, then move.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub offset: Point,
    /// Degrees, counter-clockwise.
    pub rotation: f64,
    pub scale: f64,
}

impl Transform {
    pub const IDENTITY: Transform = Transform { offset: Point::ZERO, rotation: 0.0, scale: 1.0 };

    pub fn apply(&self, p: Point) -> Point {
        let (s, c) = sin_cos(self.rotation);
        let (x, y) = (p.x * self.scale, p.y * self.scale);
        Point::new(x * c - y * s + self.offset.x, x * s + y * c + self.offset.y)
    }

    /// `self` after `inner`: a point placed by `inner`, then by `self`.
    pub fn then(&self, inner: &Transform) -> Transform {
        Transform {
            offset: self.apply(inner.offset),
            rotation: (self.rotation + inner.rotation).rem_euclid(360.0),
            scale: self.scale * inner.scale,
        }
    }
}

/// Sine and cosine of an angle in degrees, exact for multiples of 90 degrees (so a quarter
/// turn moves coordinates without rounding noise).
pub fn sin_cos(degrees: f64) -> (f64, f64) {
    let r = degrees.rem_euclid(360.0);
    if r == 0.0 {
        (0.0, 1.0)
    } else if r == 90.0 {
        (1.0, 0.0)
    } else if r == 180.0 {
        (0.0, -1.0)
    } else if r == 270.0 {
        (-1.0, 0.0)
    } else {
        r.to_radians().sin_cos()
    }
}

fn finite(p: Point) -> bool {
    p.x.is_finite() && p.y.is_finite() && p.x.abs() <= limits::COORDINATE && p.y.abs() <= limits::COORDINATE
}

fn positive(v: f64) -> bool {
    v.is_finite() && v > 0.0 && v <= limits::COORDINATE
}

fn angle(v: f64) -> bool {
    v.is_finite() && v.abs() <= 1.0e6
}

fn text_ok(s: &str) -> bool {
    s.chars().count() <= limits::TEXT && !s.chars().any(|c| c.is_control() && c != '\n')
}

impl Shape {
    /// The shape's own validity: finite coordinates within the limits, positive sizes, enough
    /// points, bounded text. References (layers, blocks, images, measured annotations) are
    /// checked against the project by [`Cad::check_shape`].
    pub fn validate(&self) -> Result<()> {
        let ok = match self {
            Shape::Line { a, b } => finite(*a) && finite(*b),
            Shape::Polyline { points, closed } => {
                points.len() >= if *closed { 3 } else { 2 }
                    && points.len() <= limits::POINTS
                    && points.iter().all(|p| finite(*p))
            }
            Shape::Arc { center, radius, start, end } => {
                finite(*center) && positive(*radius) && angle(*start) && angle(*end)
            }
            Shape::Circle { center, radius } => finite(*center) && positive(*radius),
            Shape::Rectangle { min, max } => finite(*min) && finite(*max) && max.x > min.x && max.y > min.y,
            Shape::Text { at, height, value, rotation, .. } => {
                finite(*at) && positive(*height) && !value.trim().is_empty() && text_ok(value) && angle(*rotation)
            }
            Shape::Hatch { boundary, fill } => {
                let fill_ok = match fill {
                    Fill::Solid => true,
                    Fill::Lines { angle: a, spacing } => angle(*a) && positive(*spacing) && *spacing >= 0.1,
                };
                boundary.len() >= 3
                    && boundary.len() <= limits::POINTS
                    && boundary.iter().all(|p| finite(*p))
                    && polygon_area(boundary).abs() > 1e-9
                    && fill_ok
            }
            Shape::Image { min, width, height, object, pixels } => {
                finite(*min)
                    && positive(*width)
                    && positive(*height)
                    && object.len() == 64
                    && object.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
                    && pixels.iter().all(|p| (1..=limits::IMAGE_PIXELS).contains(p))
            }
            Shape::Dimension(d) => {
                let leg = match d.kind {
                    DimensionKind::Angle => d.c.is_some_and(|c| finite(c) && (c.x - d.a.x).hypot(c.y - d.a.y) > 1e-9),
                    _ => d.c.is_none(),
                };
                finite(d.a)
                    && finite(d.b)
                    && leg
                    && (d.b.x - d.a.x).hypot(d.b.y - d.a.y) > 1e-9
                    && d.measurement() > 1e-9
                    && d.offset.is_finite()
                    && d.offset.abs() <= limits::COORDINATE
                    && positive(d.text_height)
                    && d.precision <= 6
                    && d.text.as_deref().is_none_or(|t| !t.trim().is_empty() && text_ok(t))
            }
            Shape::Insert { at, rotation, scale, values, .. } => {
                finite(*at)
                    && angle(*rotation)
                    && scale.is_finite()
                    && *scale > 1e-6
                    && *scale <= 1e6
                    && values.len() <= limits::ATTRIBUTES
                    && values.iter().all(|(k, v)| attribute_tag(k) && text_ok(v))
            }
        };
        if ok { Ok(()) } else { Err(invalid(format!("invalid {} geometry", self.kind_name()))) }
    }

    pub fn kind_name(&self) -> &'static str {
        match self {
            Shape::Line { .. } => "line",
            Shape::Polyline { .. } => "polyline",
            Shape::Arc { .. } => "arc",
            Shape::Circle { .. } => "circle",
            Shape::Rectangle { .. } => "rectangle",
            Shape::Text { .. } => "text",
            Shape::Hatch { .. } => "hatch",
            Shape::Image { .. } => "image",
            Shape::Dimension(_) => "dimension",
            Shape::Insert { .. } => "block insert",
        }
    }

    /// The shape moved by `t`. Arcs, circles and texts keep their kind; a rectangle that is no
    /// longer axis-aligned becomes a closed polyline; an image or a rectangle turned by a right
    /// angle stays a rectangle or image; an image may only be moved and scaled.
    pub fn transformed(&self, t: &Transform) -> Result<Shape> {
        let p = |q: &Point| t.apply(*q);
        let remainder = t.rotation.rem_euclid(90.0);
        let right_angle = remainder.min(90.0 - remainder) < 1e-9;
        let shape = match self {
            Shape::Line { a, b } => Shape::Line { a: p(a), b: p(b) },
            Shape::Polyline { points, closed } => {
                Shape::Polyline { points: points.iter().map(p).collect(), closed: *closed }
            }
            Shape::Arc { center, radius, start, end } => Shape::Arc {
                center: p(center),
                radius: radius * t.scale,
                start: (start + t.rotation).rem_euclid(360.0),
                end: (end + t.rotation).rem_euclid(360.0),
            },
            Shape::Circle { center, radius } => Shape::Circle { center: p(center), radius: radius * t.scale },
            Shape::Rectangle { min, max } => {
                let corners = [*min, Point::new(max.x, min.y), *max, Point::new(min.x, max.y)].map(|c| t.apply(c));
                if right_angle {
                    let (lo, hi) = extent(corners.iter().copied());
                    Shape::Rectangle { min: lo, max: hi }
                } else {
                    Shape::Polyline { points: corners.to_vec(), closed: true }
                }
            }
            Shape::Text { at, height, value, rotation, align } => Shape::Text {
                at: p(at),
                height: height * t.scale,
                value: value.clone(),
                rotation: (rotation + t.rotation).rem_euclid(360.0),
                align: *align,
            },
            Shape::Hatch { boundary, fill } => {
                let fill = match fill {
                    Fill::Solid => Fill::Solid,
                    Fill::Lines { angle, spacing } => {
                        Fill::Lines { angle: (angle + t.rotation).rem_euclid(180.0), spacing: spacing * t.scale }
                    }
                };
                Shape::Hatch { boundary: boundary.iter().map(p).collect(), fill }
            }
            Shape::Image { min, width, height, object, pixels } => {
                if t.rotation.rem_euclid(360.0).abs() > 1e-9 {
                    return Err(invalid("an image can be moved and scaled, not rotated"));
                }
                Shape::Image {
                    min: p(min),
                    width: width * t.scale,
                    height: height * t.scale,
                    object: object.clone(),
                    pixels: *pixels,
                }
            }
            Shape::Dimension(d) => {
                let mut kind = d.kind;
                let mut offset = d.offset * t.scale;
                if matches!(kind, DimensionKind::Horizontal | DimensionKind::Vertical) {
                    if !right_angle {
                        return Err(invalid("a projected dimension can only be turned by a multiple of 90 degrees"));
                    }
                    let normal =
                        if kind == DimensionKind::Horizontal { Point::new(0.0, 1.0) } else { Point::new(1.0, 0.0) };
                    let rotated = Transform { offset: Point::ZERO, rotation: t.rotation, scale: 1.0 }.apply(normal);
                    if rotated.x.abs() > rotated.y.abs() {
                        kind = DimensionKind::Vertical;
                        offset *= rotated.x.signum();
                    } else {
                        kind = DimensionKind::Horizontal;
                        offset *= rotated.y.signum();
                    }
                }
                Shape::Dimension(Dimension {
                    a: p(&d.a),
                    b: p(&d.b),
                    c: d.c.as_ref().map(p),
                    offset,
                    text_height: d.text_height * t.scale,
                    kind,
                    ..d.clone()
                })
            }
            Shape::Insert { block, at, rotation, scale, values } => Shape::Insert {
                block: *block,
                at: p(at),
                rotation: (rotation + t.rotation).rem_euclid(360.0),
                scale: scale * t.scale,
                values: values.clone(),
            },
        };
        shape.validate()?;
        Ok(shape)
    }
}

fn attribute_tag(tag: &str) -> bool {
    !tag.is_empty() && tag.len() <= 64 && tag.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_')
}

/// Twice the signed area of a polygon (positive counter-clockwise).
pub fn polygon_area(points: &[Point]) -> f64 {
    let n = points.len();
    (0..n)
        .map(|i| {
            let (p, q) = (points[i], points[(i + 1) % n]);
            p.x * q.y - q.x * p.y
        })
        .sum::<f64>()
        / 2.0
}

pub(crate) fn extent(points: impl Iterator<Item = Point>) -> (Point, Point) {
    points.fold(
        (Point::new(f64::INFINITY, f64::INFINITY), Point::new(f64::NEG_INFINITY, f64::NEG_INFINITY)),
        |(lo, hi), p| (Point::new(lo.x.min(p.x), lo.y.min(p.y)), Point::new(hi.x.max(p.x), hi.y.max(p.y))),
    )
}

/// Whether `a` (degrees) lies on the counter-clockwise sweep from `start` to `end`.
pub(crate) fn on_sweep(a: f64, start: f64, end: f64) -> bool {
    let sweep = (end - start).rem_euclid(360.0);
    let sweep = if sweep == 0.0 { 360.0 } else { sweep };
    (a - start).rem_euclid(360.0) <= sweep
}

/// The box a text occupies (an estimate from its character count and height), corners
/// counter-clockwise from the lower left before turning.
pub fn text_box(at: Point, height: f64, value: &str, rotation: f64, align: Align) -> [Point; 4] {
    let width = value.lines().map(|l| l.chars().count()).max().unwrap_or(0) as f64 * height * 0.85;
    let lines = value.lines().count().max(1) as f64;
    let dx = match align {
        Align::Left => 0.0,
        Align::Center => -width / 2.0,
        Align::Right => -width,
    };
    let local = [
        Point::new(dx, -height * (lines - 1.0) * 1.6),
        Point::new(dx + width, -height * (lines - 1.0) * 1.6),
        Point::new(dx + width, height),
        Point::new(dx, height),
    ];
    let place = Transform { offset: at, rotation, scale: 1.0 };
    local.map(|p| place.apply(p))
}

/// An attribute a block defines: where its value is printed and what it holds by default.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttributeDef {
    pub at: Point,
    pub height: f64,
    #[serde(default)]
    pub default: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prompt: String,
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub visible: bool,
    #[serde(default)]
    pub align: Align,
}

/// One item of a block: its shape in block coordinates and its own attributes. An item on no
/// layer follows the insert's layer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub shape: Shape,
    #[serde(default)]
    pub style: Style,
}

/// A reusable graphical block: geometry around its base point (the origin) and attributes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Block {
    pub id: BlockId,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub items: Vec<Item>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attributes: BTreeMap<String, AttributeDef>,
}

/// A graphical annotation on a page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Annotation {
    pub id: AnnotationId,
    pub page: crate::PageId,
    pub shape: Shape,
    #[serde(default)]
    pub style: Style,
    /// Drawing order within its layer: lower first, then by id.
    #[serde(default)]
    pub order: u64,
}

/// The project's layers and block definitions (`cad.json`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cad {
    #[serde(default)]
    pub layers: BTreeMap<LayerId, Layer>,
    #[serde(default)]
    pub blocks: BTreeMap<BlockId, Block>,
}

fn name_ok(name: &str) -> bool {
    let n = name.trim();
    !n.is_empty()
        && n == name
        && n.len() <= 64
        && n.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ' ' | '.'))
}

/// Layer names the adapter uses for its own drawing (sheet, symbols, wires…): a CAD layer
/// can't take them.
pub const RESERVED_LAYERS: [&str; 10] =
    ["0", "DEFPOINTS", "SYMBOLS", "WIRES", "TAGS", "FRAME", "XREF", "BOXES", "PANEL", "UNDERLAY"];

impl Cad {
    pub fn is_empty(&self) -> bool {
        self.layers.is_empty() && self.blocks.is_empty()
    }

    pub fn check_layer(&self, layer: &Layer) -> Result<()> {
        if !name_ok(&layer.name) || RESERVED_LAYERS.iter().any(|r| r.eq_ignore_ascii_case(&layer.name)) {
            return Err(invalid(format!("invalid or reserved layer name `{}`", layer.name)));
        }
        if !LINE_WEIGHTS.contains(&layer.line_weight) {
            return Err(invalid("a line weight is one of the ISO 128 weights"));
        }
        if self.layers.values().any(|l| l.id != layer.id && l.name.eq_ignore_ascii_case(&layer.name)) {
            return Err(invalid(format!("a layer `{}` exists", layer.name)));
        }
        if !self.layers.contains_key(&layer.id) && self.layers.len() >= limits::LAYERS {
            return Err(invalid("too many layers"));
        }
        Ok(())
    }

    fn check_style(&self, style: &Style) -> Result<()> {
        if style.layer.is_some_and(|l| !self.layers.contains_key(&l)) {
            return Err(invalid("unknown layer"));
        }
        if style.line_weight.is_some_and(|w| !LINE_WEIGHTS.contains(&w)) {
            return Err(invalid("a line weight is one of the ISO 128 weights"));
        }
        Ok(())
    }

    /// What one insert of `block` expands to, nested blocks included; `None` for a missing
    /// block, a cycle, a nesting deeper than [`limits::BLOCK_DEPTH`] or more than
    /// [`limits::EXPANSION`] primitives.
    pub fn expansion(&self, block: BlockId) -> Result<u64> {
        fn cost(
            cad: &Cad,
            id: BlockId,
            path: &mut Vec<BlockId>,
            memo: &mut BTreeMap<(BlockId, usize), u64>,
        ) -> Result<u64> {
            if path.contains(&id) {
                return Err(invalid("blocks insert each other in a cycle"));
            }
            if path.len() >= limits::BLOCK_DEPTH {
                return Err(invalid("blocks are nested too deeply"));
            }
            let key = (id, path.len());
            if let Some(c) = memo.get(&key) {
                return Ok(*c);
            }
            let block = cad.blocks.get(&id).ok_or_else(|| invalid(format!("missing block {}", id.0)))?;
            path.push(id);
            let mut total: u64 = block.attributes.len() as u64;
            for item in &block.items {
                total = total.saturating_add(match &item.shape {
                    Shape::Insert { block: inner, .. } => cost(cad, *inner, path, memo)?,
                    _ => 1,
                });
                if total > limits::EXPANSION {
                    path.pop();
                    return Err(invalid("a block expands to too many primitives"));
                }
            }
            path.pop();
            memo.insert(key, total);
            Ok(total)
        }
        cost(self, block, &mut Vec::new(), &mut BTreeMap::new())
    }

    /// A block definition is valid with the other definitions (`self`, with it replaced).
    pub fn check_block(&self, block: &Block, objects: Option<&BTreeMap<String, crate::product::Object>>) -> Result<()> {
        if !name_ok(&block.name) || block.description.chars().count() > limits::TEXT {
            return Err(invalid(format!("invalid block name `{}`", block.name)));
        }
        if self.blocks.values().any(|b| b.id != block.id && b.name.eq_ignore_ascii_case(&block.name)) {
            return Err(invalid(format!("a block `{}` exists", block.name)));
        }
        if !self.blocks.contains_key(&block.id) && self.blocks.len() >= limits::BLOCKS {
            return Err(invalid("too many blocks"));
        }
        if block.items.is_empty() && block.attributes.is_empty() {
            return Err(invalid("a block needs geometry or attributes"));
        }
        if block.items.len() > limits::BLOCK_ITEMS || block.attributes.len() > limits::ATTRIBUTES {
            return Err(invalid("a block has too many items or attributes"));
        }
        for (tag, a) in &block.attributes {
            if !attribute_tag(tag)
                || !finite(a.at)
                || !positive(a.height)
                || !text_ok(&a.default)
                || !text_ok(&a.prompt)
            {
                return Err(invalid(format!("invalid attribute {tag}")));
            }
        }
        let mut with = self.clone();
        with.blocks.insert(block.id, block.clone());
        for item in &block.items {
            if matches!(item.shape, Shape::Dimension(Dimension { measures: Some(_), .. })) {
                return Err(invalid("a dimension in a block can't refer to an annotation"));
            }
            with.check_shape(&item.shape, objects, None)?;
            with.check_style(&item.style)?;
        }
        with.expansion(block.id)?;
        // Every block that inserts this one must stay within the limits too.
        for other in with.blocks.values() {
            if other.id != block.id {
                with.expansion(other.id)?;
                for item in &other.items {
                    if matches!(&item.shape, Shape::Insert { block: id, .. } if *id == block.id) {
                        with.check_shape(&item.shape, objects, None)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// A shape is valid against the project: its own geometry, and its references (blocks,
    /// image objects, measured annotations) exist.
    pub fn check_shape(
        &self,
        shape: &Shape,
        objects: Option<&BTreeMap<String, crate::product::Object>>,
        annotations: Option<&BTreeMap<AnnotationId, Annotation>>,
    ) -> Result<()> {
        shape.validate()?;
        match shape {
            Shape::Insert { block, values, .. } => {
                let def = self
                    .blocks
                    .get(block)
                    .ok_or_else(|| invalid(format!("the inserted block {} is missing", block.0)))?;
                if let Some(tag) = values.keys().find(|t| !def.attributes.contains_key(*t)) {
                    return Err(invalid(format!("block `{}` has no attribute {tag}", def.name)));
                }
                self.expansion(*block)?;
            }
            Shape::Image { object, pixels, .. } if objects.is_some() => {
                let bytes = objects
                    .and_then(|o| o.get(object))
                    .ok_or_else(|| invalid(format!("image {object} is not in the project's object store")))?;
                if png_size(bytes.bytes()) != Some(*pixels) {
                    return Err(invalid("an image must be a PNG of the stated pixel size"));
                }
            }
            Shape::Dimension(Dimension { measures: Some(id), .. })
                if !annotations.is_some_and(|a| a.contains_key(id)) =>
            {
                return Err(invalid(format!("the measured annotation {} is missing", id.0)));
            }
            _ => {}
        }
        Ok(())
    }

    /// An annotation's attributes after inheritance.
    pub fn resolve(&self, style: &Style) -> Resolved {
        let layer = style.layer.and_then(|l| self.layers.get(&l));
        let base = layer.map_or(DEFAULT_ATTRIBUTES, |l| Resolved {
            color: l.color,
            line_style: l.line_style,
            line_weight: l.line_weight,
            visible: l.visible,
        });
        Resolved {
            color: style.color.unwrap_or(base.color),
            line_style: style.line_style.unwrap_or(base.line_style),
            line_weight: style.line_weight.unwrap_or(base.line_weight),
            visible: base.visible,
        }
    }

    /// The layer's place in the rendering order.
    pub fn layer_rank(&self, layer: Option<LayerId>) -> (u64, Option<LayerId>) {
        (layer.and_then(|l| self.layers.get(&l)).map_or(0, |l| l.order), layer)
    }

    /// The bounding box of a shape placed by `t` (blocks expanded), or `None` for a block whose
    /// items have none.
    pub fn bounds(&self, shape: &Shape, t: &Transform) -> Option<(Point, Point)> {
        self.bounds_at(shape, t, 0)
    }

    fn bounds_at(&self, shape: &Shape, t: &Transform, depth: usize) -> Option<(Point, Point)> {
        let pts: Vec<Point> = match shape {
            Shape::Line { a, b } => vec![*a, *b],
            Shape::Polyline { points, .. } => points.clone(),
            Shape::Hatch { boundary, .. } => boundary.clone(),
            Shape::Rectangle { min, max } => vec![*min, Point::new(max.x, min.y), *max, Point::new(min.x, max.y)],
            Shape::Image { min, width, height, .. } => {
                vec![
                    *min,
                    Point::new(min.x + width, min.y + height),
                    Point::new(min.x + width, min.y),
                    Point::new(min.x, min.y + height),
                ]
            }
            Shape::Circle { center, radius } => {
                // A turned or moved circle is still a circle.
                let (c, r) = (t.apply(*center), radius * t.scale);
                return Some((Point::new(c.x - r, c.y - r), Point::new(c.x + r, c.y + r)));
            }
            Shape::Arc { center, radius, start, end } => {
                let at = |a: f64| {
                    let (s, c) = sin_cos(a);
                    Point::new(center.x + radius * c, center.y + radius * s)
                };
                let mut v = vec![at(*start), at(*end)];
                for q in [0.0, 90.0, 180.0, 270.0] {
                    // Extremes in page directions: the arc's own angle that maps to them.
                    let local = (q - t.rotation).rem_euclid(360.0);
                    if on_sweep(local, *start, *end) {
                        v.push(at(local));
                    }
                }
                v
            }
            Shape::Text { at, height, value, rotation, align } => {
                text_box(*at, *height, value, *rotation, *align).to_vec()
            }
            Shape::Dimension(d) => {
                let mut v = vec![d.a, d.b];
                v.extend(d.c);
                let (lo, hi) = extent(v.iter().copied());
                let pad = d.offset.abs() + d.text_height * 2.0;
                vec![Point::new(lo.x - pad, lo.y - pad), Point::new(hi.x + pad, hi.y + pad)]
            }
            Shape::Insert { block, at, rotation, scale, values } => {
                if depth >= limits::BLOCK_DEPTH {
                    return None;
                }
                let def = self.blocks.get(block)?;
                let place = t.then(&Transform { offset: *at, rotation: *rotation, scale: *scale });
                let mut boxes: Vec<(Point, Point)> =
                    def.items.iter().filter_map(|i| self.bounds_at(&i.shape, &place, depth + 1)).collect();
                for (tag, a) in &def.attributes {
                    if !a.visible {
                        continue;
                    }
                    let value = values.get(tag).unwrap_or(&a.default);
                    if value.is_empty() {
                        continue;
                    }
                    let text =
                        Shape::Text { at: a.at, height: a.height, value: value.clone(), rotation: 0.0, align: a.align };
                    boxes.extend(self.bounds_at(&text, &place, depth + 1));
                }
                if boxes.is_empty() {
                    return None;
                }
                return Some(extent(boxes.iter().flat_map(|(lo, hi)| [*lo, *hi])));
            }
        };
        Some(extent(pts.iter().map(|p| t.apply(*p))))
    }

    /// The image objects every annotation and block references.
    pub fn image_objects(&self, annotations: &BTreeMap<AnnotationId, Annotation>) -> BTreeSet<String> {
        let shapes = annotations
            .values()
            .map(|a| &a.shape)
            .chain(self.blocks.values().flat_map(|b| b.items.iter().map(|i| &i.shape)));
        shapes
            .filter_map(|s| match s {
                Shape::Image { object, .. } => Some(object.clone()),
                _ => None,
            })
            .collect()
    }
}

/// A PNG's pixel size from its header, or `None` if the bytes aren't a PNG.
pub fn png_size(bytes: &[u8]) -> Option<[u32; 2]> {
    const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    if bytes.len() < 33
        || bytes.len() > limits::IMAGE_BYTES
        || bytes[..8] != SIGNATURE
        || bytes[8..12] != [0, 0, 0, 13]
        || &bytes[12..16] != b"IHDR"
    {
        return None;
    }
    let word = |i: usize| u32::from_be_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
    let size = [word(16), word(20)];
    size.iter().all(|p| (1..=limits::IMAGE_PIXELS).contains(p)).then_some(size)
}

impl crate::Project {
    /// The annotations on a page in rendering order: by layer order, then their own order,
    /// then id.
    pub fn annotations_on(&self, page: crate::PageId) -> Vec<&Annotation> {
        let mut out: Vec<&Annotation> = self.annotations.values().filter(|a| a.page == page).collect();
        out.sort_by(|a, b| {
            (self.cad.layer_rank(a.style.layer), a.order, a.id).cmp(&(
                self.cad.layer_rank(b.style.layer),
                b.order,
                b.id,
            ))
        });
        out
    }

    /// Whether every annotation, layer and block is consistent: references resolve, nothing
    /// exceeds the limits (after loading). An image whose object is missing from the store is
    /// not refused here: like a product's asset (M9), it is reported by
    /// [`crate::Project::missing_objects`] and blocks release.
    pub fn validate_cad(&self) -> Result<()> {
        if self.annotations.len() > limits::ANNOTATIONS {
            return Err(invalid("too many annotations"));
        }
        if self.cad.layers.len() > limits::LAYERS || self.cad.blocks.len() > limits::BLOCKS {
            return Err(invalid("too many CAD layers or blocks"));
        }
        for (id, layer) in &self.cad.layers {
            if *id != layer.id {
                return Err(invalid("layer key does not match its identity"));
            }
            self.cad.check_layer(layer)?;
        }
        for (id, block) in &self.cad.blocks {
            if *id != block.id {
                return Err(invalid("block key does not match its identity"));
            }
            self.cad.check_block(block, None)?;
        }
        for (id, a) in &self.annotations {
            if *id != a.id || !self.pages.contains_key(&a.page) {
                return Err(invalid(format!("annotation {} is on no page", id.0)));
            }
            self.cad.check_style(&a.style)?;
            self.cad.check_shape(&a.shape, None, Some(&self.annotations))?;
            self.check_dimension_reference(a)?;
        }
        Ok(())
    }

    /// The non-associative reference must still identify geometry on the same page.
    fn check_dimension_reference(&self, a: &Annotation) -> Result<()> {
        if let Shape::Dimension(Dimension { measures: Some(id), .. }) = &a.shape {
            let target = self.annotations.get(id).ok_or_else(|| invalid("measured annotation is missing"))?;
            if *id == a.id || target.page != a.page || matches!(target.shape, Shape::Dimension(_)) {
                return Err(invalid("a dimension must measure non-dimension geometry on its own page"));
            }
        }
        Ok(())
    }

    fn locked(&self, style: &Style) -> bool {
        style.layer.and_then(|l| self.cad.layers.get(&l)).is_some_and(|l| l.locked)
    }

    /// The CAD commands; out of line to keep the dispatch frame small.
    #[inline(never)]
    pub(crate) fn apply_cad(&mut self, cmd: crate::Command) -> std::result::Result<crate::Command, crate::ModelError> {
        use crate::Command;
        match cmd {
            Command::PutCadLayer(layer) => {
                self.cad.check_layer(&layer)?;
                let old = self.cad.layers.insert(layer.id, *layer.clone());
                Ok(match old {
                    Some(old) => Command::PutCadLayer(Box::new(old)),
                    None => Command::RemoveCadLayer(layer.id),
                })
            }
            Command::RemoveCadLayer(id) => {
                let used = self
                    .annotations
                    .values()
                    .map(|a| a.style.layer)
                    .chain(self.cad.blocks.values().flat_map(|b| b.items.iter().map(|i| i.style.layer)));
                if used.into_iter().any(|l| l == Some(id)) {
                    return Err(invalid("the layer is in use: move or remove its annotations first").into());
                }
                let old = self.cad.layers.remove(&id).ok_or_else(|| invalid(format!("unknown layer {}", id.0)))?;
                Ok(Command::PutCadLayer(Box::new(old)))
            }
            Command::PutCadBlock(block) => {
                self.cad.check_block(&block, Some(&self.objects))?;
                for a in self.annotations.values() {
                    if let Shape::Insert { block: id, values, .. } = &a.shape
                        && *id == block.id
                        && values.keys().any(|tag| !block.attributes.contains_key(tag))
                    {
                        return Err(invalid("a placed insert uses an attribute removed from the block").into());
                    }
                }
                let old = self.cad.blocks.insert(block.id, *block.clone());
                Ok(match old {
                    Some(old) => Command::PutCadBlock(Box::new(old)),
                    None => Command::RemoveCadBlock(block.id),
                })
            }
            Command::RemoveCadBlock(id) => {
                let inserts = |s: &Shape| matches!(s, Shape::Insert { block, .. } if *block == id);
                if self.annotations.values().any(|a| inserts(&a.shape))
                    || self.cad.blocks.values().any(|b| b.id != id && b.items.iter().any(|i| inserts(&i.shape)))
                {
                    return Err(invalid("the block is inserted: remove its inserts first").into());
                }
                let old = self.cad.blocks.remove(&id).ok_or_else(|| invalid(format!("unknown block {}", id.0)))?;
                Ok(Command::PutCadBlock(Box::new(old)))
            }
            Command::AddAnnotation(a) => {
                if self.annotations.contains_key(&a.id) {
                    return Err(crate::ModelError::DuplicateId(a.id.0));
                }
                if self.annotations.len() >= limits::ANNOTATIONS {
                    return Err(invalid("too many annotations").into());
                }
                self.page(a.page)?;
                self.cad.check_style(&a.style)?;
                if self.locked(&a.style) {
                    return Err(invalid("the layer is locked").into());
                }
                self.cad.check_shape(&a.shape, Some(&self.objects), Some(&self.annotations))?;
                self.check_dimension_reference(&a)?;
                let id = a.id;
                self.annotations.insert(id, *a);
                Ok(Command::RemoveAnnotation(id))
            }
            Command::UpdateAnnotation(a) => {
                let old =
                    self.annotations.get(&a.id).ok_or_else(|| invalid(format!("unknown annotation {}", a.id.0)))?;
                if self.locked(&old.style) || self.locked(&a.style) {
                    return Err(invalid("the layer is locked").into());
                }
                self.page(a.page)?;
                self.cad.check_style(&a.style)?;
                self.cad.check_shape(&a.shape, Some(&self.objects), Some(&self.annotations))?;
                self.check_dimension_reference(&a)?;
                if self.annotations.values().any(|o| {
                    matches!(&o.shape, Shape::Dimension(Dimension { measures: Some(m), .. }) if *m == a.id)
                        && (o.page != a.page || matches!(a.shape, Shape::Dimension(_)))
                }) {
                    return Err(invalid("the edit would invalidate a dimension reference").into());
                }
                let old = self.annotations.insert(a.id, *a).ok_or_else(|| invalid("unknown annotation"))?;
                Ok(Command::UpdateAnnotation(Box::new(old)))
            }
            Command::RemoveAnnotation(id) => {
                let a = self.annotations.get(&id).ok_or_else(|| invalid(format!("unknown annotation {}", id.0)))?;
                if self.locked(&a.style) {
                    return Err(invalid("the layer is locked").into());
                }
                if self
                    .annotations
                    .values()
                    .any(|o| matches!(&o.shape, Shape::Dimension(Dimension { measures: Some(m), .. }) if *m == id))
                {
                    return Err(invalid("a dimension measures this annotation: remove the dimension first").into());
                }
                let a = self.annotations.remove(&id).ok_or_else(|| invalid("unknown annotation"))?;
                Ok(Command::AddAnnotation(Box::new(a)))
            }
            Command::SetCad { cad, annotations } => {
                let old_cad = std::mem::replace(&mut self.cad, *cad);
                let old_annotations = std::mem::replace(&mut self.annotations, annotations);
                if let Err(e) = self.validate_cad() {
                    self.cad = old_cad;
                    self.annotations = old_annotations;
                    return Err(e.into());
                }
                Ok(Command::SetCad { cad: Box::new(old_cad), annotations: old_annotations })
            }
            _ => Err(invalid("not a CAD command").into()),
        }
    }
}

pub mod geometry;

#[cfg(test)]
mod tests;
