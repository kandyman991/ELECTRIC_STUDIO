//! The geometry of annotations for interactive editing (C1): the curves and key points of a
//! shape (blocks expanded, hidden layers left out), distances and hit tests, intersections and
//! perpendicular feet for snapping, editing grips, and the status of non-associative
//! dimensions. Small pure functions of the model, used by the editor's tools, the registry and
//! the checks (D30); no UI and no CADCraft.
//!
//! Everything is deterministic: the same shape always gives the same curves and points in the
//! same order, so snapping and grip indices are stable.

use super::{
    Annotation, AnnotationId, Cad, CadError, Dimension, DimensionKind, Shape, Transform, extent, invalid, limits,
    on_sweep, sin_cos, text_box,
};
use crate::geometry::Point;
use serde::Serialize;

type Result<T> = std::result::Result<T, CadError>;

/// Points closer than this (mm) are the same point.
pub const EPSILON: f64 = 1e-6;

/// The most curves and key points one annotation contributes (nested blocks included) to
/// snapping, hit testing and dimension checks. A larger expansion is cut short and marked
/// [`Geometry::truncated`]: it still renders and exports in full, but the editor only offers
/// what fits (bounded work per pointer movement).
pub const BUDGET: usize = 4_096;

/// A drawn curve in page millimetres.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Curve {
    Segment {
        a: Point,
        b: Point,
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
}

/// What a key point of a shape is, for snapping.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum KeyKind {
    /// An end of a line or arc, a vertex, a corner, a definition point.
    Endpoint,
    Midpoint,
    /// The centre of a circle, an arc, a rectangle or an image.
    Center,
    /// A circle's leftmost, rightmost, top or bottom point.
    Quadrant,
    /// Where a text or a block insert is placed.
    Insertion,
}

/// A shape's interactive geometry.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Geometry {
    pub curves: Vec<Curve>,
    pub points: Vec<(KeyKind, Point)>,
    /// Closed outlines a click inside selects (texts, images, hatches, attribute values).
    pub areas: Vec<Vec<Point>>,
    /// The expansion went over [`BUDGET`] and was cut short.
    pub truncated: bool,
}

impl Geometry {
    fn room(&mut self) -> bool {
        if self.curves.len() + self.points.len() + self.areas.len() >= BUDGET {
            self.truncated = true;
            return false;
        }
        true
    }
    fn curve(&mut self, c: Curve) {
        if self.room() {
            self.curves.push(c);
        }
    }
    fn point(&mut self, kind: KeyKind, p: Point) {
        if self.room() {
            self.points.push((kind, p));
        }
    }
    fn area(&mut self, outline: Vec<Point>) {
        if self.room() {
            self.areas.push(outline);
        }
    }
    fn segments(&mut self, points: &[Point], closed: bool) {
        let n = points.len();
        let count = if closed { n } else { n.saturating_sub(1) };
        for i in 0..count {
            let (a, b) = (points[i], points[(i + 1) % n]);
            if distance(a, b) > 0.0 {
                self.curve(Curve::Segment { a, b });
            }
        }
        for p in points {
            self.point(KeyKind::Endpoint, *p);
        }
        for i in 0..count {
            self.point(KeyKind::Midpoint, mid(points[i], points[(i + 1) % n]));
        }
    }
}

fn mid(a: Point, b: Point) -> Point {
    Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0)
}

/// Distance between two points.
pub fn distance(a: Point, b: Point) -> f64 {
    (b.x - a.x).hypot(b.y - a.y)
}

/// The point at `degrees` on a circle.
pub fn on_circle(center: Point, radius: f64, degrees: f64) -> Point {
    let (s, c) = sin_cos(degrees);
    Point::new(center.x + radius * c, center.y + radius * s)
}

/// The direction from `from` to `to`, degrees in [0, 360).
pub fn direction(from: Point, to: Point) -> f64 {
    let d = (to.y - from.y).atan2(to.x - from.x).to_degrees().rem_euclid(360.0);
    // Exact for the axis directions, so a quarter turn stays exact.
    if to.y == from.y && to.x < from.x {
        180.0
    } else if to.x == from.x && to.y > from.y {
        90.0
    } else if to.x == from.x && to.y < from.y {
        270.0
    } else if to.y == from.y || d == 360.0 {
        0.0
    } else {
        d
    }
}

fn sweep(start: f64, end: f64) -> f64 {
    let s = (end - start).rem_euclid(360.0);
    if s == 0.0 { 360.0 } else { s }
}

/// A curve placed by `t`.
pub fn place(c: &Curve, t: &Transform) -> Curve {
    match *c {
        Curve::Segment { a, b } => Curve::Segment { a: t.apply(a), b: t.apply(b) },
        Curve::Arc { center, radius, start, end } => Curve::Arc {
            center: t.apply(center),
            radius: radius * t.scale,
            start: (start + t.rotation).rem_euclid(360.0),
            end: (end + t.rotation).rem_euclid(360.0),
        },
        Curve::Circle { center, radius } => Curve::Circle { center: t.apply(center), radius: radius * t.scale },
    }
}

/// The parts of a dimension as drawn: its lines and arcs, and where its text sits.
pub fn dimension_parts(d: &Dimension) -> (Vec<Curve>, Point) {
    let (a, b) = (d.a, d.b);
    let seg = |a: Point, b: Point| Curve::Segment { a, b };
    let mut out = Vec::new();
    let text = match d.kind {
        DimensionKind::Horizontal => {
            let y = a.y + d.offset;
            let (p, q) = (Point::new(a.x, y), Point::new(b.x, y));
            out.extend([seg(a, p), seg(b, q), seg(p, q)]);
            mid(p, q)
        }
        DimensionKind::Vertical => {
            let x = a.x + d.offset;
            let (p, q) = (Point::new(x, a.y), Point::new(x, b.y));
            out.extend([seg(a, p), seg(b, q), seg(p, q)]);
            mid(p, q)
        }
        DimensionKind::Aligned => {
            let len = distance(a, b).max(f64::MIN_POSITIVE);
            let n = Point::new(-(b.y - a.y) / len, (b.x - a.x) / len);
            let (p, q) = (
                Point::new(a.x + n.x * d.offset, a.y + n.y * d.offset),
                Point::new(b.x + n.x * d.offset, b.y + n.y * d.offset),
            );
            out.extend([seg(a, p), seg(b, q), seg(p, q)]);
            mid(p, q)
        }
        DimensionKind::Radius => {
            out.push(seg(a, b));
            b
        }
        DimensionKind::Diameter => {
            out.push(seg(Point::new(2.0 * a.x - b.x, 2.0 * a.y - b.y), b));
            a
        }
        DimensionKind::Angle => {
            let c = d.c.unwrap_or(b);
            let r = if d.offset.abs() > 1e-9 { d.offset.abs() } else { distance(a, b) };
            let (start, end) = (direction(a, b), direction(a, c));
            out.extend([seg(a, b), seg(a, c), Curve::Arc { center: a, radius: r, start, end }]);
            on_circle(a, r, start + sweep(start, end) / 2.0)
        }
    };
    out.retain(|c| !matches!(c, Curve::Segment { a, b } if distance(*a, *b) == 0.0));
    (out, text)
}

/// The interactive geometry of `shape` placed by `t`, blocks expanded (items on hidden layers
/// left out), within [`BUDGET`].
pub fn geometry(cad: &Cad, shape: &Shape, t: &Transform) -> Geometry {
    let mut g = Geometry::default();
    add(cad, shape, t, 0, &mut g);
    g
}

fn add(cad: &Cad, shape: &Shape, t: &Transform, depth: usize, g: &mut Geometry) {
    let p = |q: Point| t.apply(q);
    match shape {
        Shape::Line { a, b } => g.segments(&[p(*a), p(*b)], false),
        Shape::Polyline { points, closed } => {
            let pts: Vec<Point> = points.iter().map(|q| p(*q)).collect();
            g.segments(&pts, *closed);
        }
        Shape::Arc { center, radius, start, end } => {
            if let Curve::Arc { center, radius, start, end } =
                place(&Curve::Arc { center: *center, radius: *radius, start: *start, end: *end }, t)
            {
                g.curve(Curve::Arc { center, radius, start, end });
                g.point(KeyKind::Endpoint, on_circle(center, radius, start));
                g.point(KeyKind::Endpoint, on_circle(center, radius, end));
                g.point(KeyKind::Midpoint, on_circle(center, radius, start + sweep(start, end) / 2.0));
                g.point(KeyKind::Center, center);
            }
        }
        Shape::Circle { center, radius } => {
            let (c, r) = (p(*center), radius * t.scale);
            g.curve(Curve::Circle { center: c, radius: r });
            g.point(KeyKind::Center, c);
            for q in [0.0, 90.0, 180.0, 270.0] {
                g.point(KeyKind::Quadrant, on_circle(c, r, q));
            }
        }
        Shape::Rectangle { min, max } => {
            let corners = [*min, Point::new(max.x, min.y), *max, Point::new(min.x, max.y)].map(p);
            g.segments(&corners, true);
            g.point(KeyKind::Center, p(mid(*min, *max)));
        }
        Shape::Text { at, height, value, rotation, align } => {
            g.point(KeyKind::Insertion, p(*at));
            g.area(text_box(*at, *height, value, *rotation, *align).iter().map(|q| p(*q)).collect());
        }
        Shape::Hatch { boundary, .. } => {
            let pts: Vec<Point> = boundary.iter().map(|q| p(*q)).collect();
            g.segments(&pts, true);
            g.area(pts);
        }
        Shape::Image { min, width, height, .. } => {
            let corners = [
                *min,
                Point::new(min.x + width, min.y),
                Point::new(min.x + width, min.y + height),
                Point::new(min.x, min.y + height),
            ]
            .map(p);
            g.segments(&corners, true);
            g.point(KeyKind::Center, p(Point::new(min.x + width / 2.0, min.y + height / 2.0)));
            g.area(corners.to_vec());
        }
        Shape::Dimension(d) => {
            let (curves, text) = dimension_parts(d);
            for c in &curves {
                g.curve(place(c, t));
            }
            g.point(KeyKind::Endpoint, p(d.a));
            g.point(KeyKind::Endpoint, p(d.b));
            if let Some(c) = d.c {
                g.point(KeyKind::Endpoint, p(c));
            }
            g.point(KeyKind::Insertion, p(text));
            let half = d.text_height * 0.85 * d.label().chars().count() as f64 / 2.0;
            let h = d.text_height;
            g.area(
                [
                    Point::new(text.x - half, text.y - h / 2.0),
                    Point::new(text.x + half, text.y - h / 2.0),
                    Point::new(text.x + half, text.y + h * 1.5),
                    Point::new(text.x - half, text.y + h * 1.5),
                ]
                .iter()
                .map(|q| p(*q))
                .collect(),
            );
        }
        Shape::Insert { block, at, rotation, scale, values } => {
            g.point(KeyKind::Insertion, p(*at));
            if depth >= limits::BLOCK_DEPTH {
                return;
            }
            let Some(def) = cad.blocks.get(block) else { return };
            let place_t = t.then(&Transform { offset: *at, rotation: *rotation, scale: *scale });
            for item in &def.items {
                // An item on its own hidden layer isn't shown; one on no layer follows the insert.
                if item.style.layer.is_some() && !cad.resolve(&item.style).visible {
                    continue;
                }
                if g.truncated {
                    return;
                }
                add(cad, &item.shape, &place_t, depth + 1, g);
            }
            for (tag, a) in &def.attributes {
                let value = values.get(tag).unwrap_or(&a.default);
                if a.visible && !value.is_empty() {
                    g.area(text_box(a.at, a.height, value, 0.0, a.align).iter().map(|q| place_t.apply(*q)).collect());
                }
            }
        }
    }
}

/// The point of `c` nearest to `p`.
pub fn nearest(c: &Curve, p: Point) -> Point {
    match *c {
        Curve::Segment { a, b } => {
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let len2 = dx * dx + dy * dy;
            let t = if len2 == 0.0 { 0.0 } else { (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0) };
            Point::new(a.x + t * dx, a.y + t * dy)
        }
        Curve::Circle { center, radius } => {
            if distance(center, p) == 0.0 {
                on_circle(center, radius, 0.0)
            } else {
                on_circle(center, radius, direction(center, p))
            }
        }
        Curve::Arc { center, radius, start, end } => {
            let to = if distance(center, p) == 0.0 { start } else { direction(center, p) };
            if on_sweep(to, start, end) {
                on_circle(center, radius, to)
            } else {
                let (s, e) = (on_circle(center, radius, start), on_circle(center, radius, end));
                if distance(s, p) <= distance(e, p) { s } else { e }
            }
        }
    }
}

/// Distance from `p` to the curve.
pub fn curve_distance(c: &Curve, p: Point) -> f64 {
    distance(nearest(c, p), p)
}

/// Whether `p` is inside the closed outline (even-odd).
pub fn inside(outline: &[Point], p: Point) -> bool {
    let n = outline.len();
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (outline[i], outline[(i + n - 1) % n]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
    }
    inside
}

impl Geometry {
    /// Distance from `p` to the nearest curve or area outline (0 inside an area).
    pub fn distance_to(&self, p: Point) -> f64 {
        let curves = self.curves.iter().map(|c| curve_distance(c, p));
        let areas = self.areas.iter().map(|a| {
            if inside(a, p) {
                0.0
            } else {
                (0..a.len())
                    .map(|i| curve_distance(&Curve::Segment { a: a[i], b: a[(i + 1) % a.len()] }, p))
                    .fold(f64::INFINITY, f64::min)
            }
        });
        // Key points count only for geometry that is nothing else (an empty insert).
        let bare = self.curves.is_empty() && self.areas.is_empty();
        let points = self.points.iter().filter(|_| bare).map(|(_, q)| distance(*q, p));
        curves.chain(areas).chain(points).fold(f64::INFINITY, f64::min)
    }

    /// Whether the geometry is within `tolerance` of `p`.
    pub fn hit(&self, p: Point, tolerance: f64) -> bool {
        self.distance_to(p) <= tolerance
    }

    /// The box around everything.
    pub fn extent(&self) -> Option<(Point, Point)> {
        let mut pts: Vec<Point> = self.points.iter().map(|(_, p)| *p).collect();
        for c in &self.curves {
            match *c {
                Curve::Segment { a, b } => pts.extend([a, b]),
                Curve::Circle { center, radius } | Curve::Arc { center, radius, .. } => pts.extend([
                    Point::new(center.x - radius, center.y - radius),
                    Point::new(center.x + radius, center.y + radius),
                ]),
            }
        }
        pts.extend(self.areas.iter().flatten());
        (!pts.is_empty()).then(|| extent(pts.into_iter()))
    }

    /// Whether anything of the geometry lies in or crosses the box (crossing selection).
    pub fn touches(&self, lo: Point, hi: Point) -> bool {
        let within = |p: &Point| p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y;
        let bare = self.curves.is_empty() && self.areas.is_empty();
        if (bare && self.points.iter().any(|(_, p)| within(p))) || self.areas.iter().flatten().any(within) {
            return true;
        }
        let edges = [
            Curve::Segment { a: lo, b: Point::new(hi.x, lo.y) },
            Curve::Segment { a: Point::new(hi.x, lo.y), b: hi },
            Curve::Segment { a: hi, b: Point::new(lo.x, hi.y) },
            Curve::Segment { a: Point::new(lo.x, hi.y), b: lo },
        ];
        let centre = mid(lo, hi);
        for c in &self.curves {
            let start = match *c {
                Curve::Segment { a, .. } => a,
                Curve::Arc { center, radius, start, .. } => on_circle(center, radius, start),
                Curve::Circle { center, radius } => on_circle(center, radius, 0.0),
            };
            if within(&start) || within(&nearest(c, centre)) || edges.iter().any(|e| !intersections(c, e).is_empty()) {
                return true;
            }
        }
        // A box inside an area (a click-sized window over a hatch or a text).
        self.areas.iter().any(|a| inside(a, centre))
    }
}

/// Where two curves meet (at most two points per pair, in a deterministic order).
pub fn intersections(c1: &Curve, c2: &Curve) -> Vec<Point> {
    fn on_segment(a: Point, b: Point, p: Point) -> bool {
        let len = distance(a, b);
        len > 0.0 && (distance(a, p) + distance(p, b) - len).abs() <= EPSILON
    }
    fn on_curve(c: &Curve, p: Point) -> bool {
        match *c {
            Curve::Segment { a, b } => on_segment(a, b, p),
            Curve::Circle { .. } => true,
            Curve::Arc { center, start, end, .. } => {
                // Exactly at an end counts (rounding in the angle must not lose it).
                on_sweep(direction(center, p), start, end) || curve_distance(c, p) <= EPSILON
            }
        }
    }
    fn circle(c: &Curve) -> Option<(Point, f64)> {
        match *c {
            Curve::Circle { center, radius } | Curve::Arc { center, radius, .. } => Some((center, radius)),
            Curve::Segment { .. } => None,
        }
    }
    let raw: Vec<Point> = match (c1, c2) {
        (Curve::Segment { a, b }, Curve::Segment { a: c, b: d }) => {
            let (r, s) = (Point::new(b.x - a.x, b.y - a.y), Point::new(d.x - c.x, d.y - c.y));
            let denom = r.x * s.y - r.y * s.x;
            if denom.abs() <= f64::EPSILON * r.x.hypot(r.y) * s.x.hypot(s.y) {
                // Parallel (or overlapping): their shared ends, if any.
                [*a, *b]
                    .into_iter()
                    .filter(|p| on_segment(*c, *d, *p))
                    .chain([*c, *d].into_iter().filter(|p| on_segment(*a, *b, *p)))
                    .collect()
            } else {
                let t = ((c.x - a.x) * s.y - (c.y - a.y) * s.x) / denom;
                let u = ((c.x - a.x) * r.y - (c.y - a.y) * r.x) / denom;
                let tol = 1e-12;
                if (-tol..=1.0 + tol).contains(&t) && (-tol..=1.0 + tol).contains(&u) {
                    // Exact where both segments are axis-aligned.
                    let p = if a.x == b.x && c.y == d.y {
                        Point::new(a.x, c.y)
                    } else if a.y == b.y && c.x == d.x {
                        Point::new(c.x, a.y)
                    } else {
                        Point::new(a.x + t * r.x, a.y + t * r.y)
                    };
                    vec![p]
                } else {
                    Vec::new()
                }
            }
        }
        (Curve::Segment { a, b }, other) | (other, Curve::Segment { a, b }) => {
            let Some((c, r)) = circle(other) else { return Vec::new() };
            let (d, f) = (Point::new(b.x - a.x, b.y - a.y), Point::new(a.x - c.x, a.y - c.y));
            let qa = d.x * d.x + d.y * d.y;
            if qa == 0.0 {
                return Vec::new();
            }
            let qb = 2.0 * (f.x * d.x + f.y * d.y);
            let qc = f.x * f.x + f.y * f.y - r * r;
            let disc = qb * qb - 4.0 * qa * qc;
            if disc < -EPSILON * qa {
                return Vec::new();
            }
            let root = disc.max(0.0).sqrt();
            let mut v = vec![(-qb - root) / (2.0 * qa)];
            if root > 0.0 {
                v.push((-qb + root) / (2.0 * qa));
            }
            v.into_iter()
                .filter(|t| (-1e-12..=1.0 + 1e-12).contains(t))
                .map(|t| Point::new(a.x + t * d.x, a.y + t * d.y))
                .collect()
        }
        _ => {
            let (Some((c1c, r1)), Some((c2c, r2))) = (circle(c1), circle(c2)) else { return Vec::new() };
            let dist = distance(c1c, c2c);
            if dist == 0.0 || dist > r1 + r2 + EPSILON || dist < (r1 - r2).abs() - EPSILON {
                return Vec::new();
            }
            let along = (r1 * r1 - r2 * r2 + dist * dist) / (2.0 * dist);
            let h = (r1 * r1 - along * along).max(0.0).sqrt();
            let (ux, uy) = ((c2c.x - c1c.x) / dist, (c2c.y - c1c.y) / dist);
            let base = Point::new(c1c.x + along * ux, c1c.y + along * uy);
            if h <= EPSILON {
                vec![base]
            } else {
                vec![Point::new(base.x - h * uy, base.y + h * ux), Point::new(base.x + h * uy, base.y - h * ux)]
            }
        }
    };
    let mut out: Vec<Point> = Vec::new();
    for p in raw {
        if on_curve(c1, p) && on_curve(c2, p) && !out.iter().any(|q| distance(*q, p) <= EPSILON) {
            out.push(p);
        }
    }
    out
}

/// The foot of the perpendicular from `from` onto the curve: on a segment's own extent, or the
/// point of a circle or arc on the line through its centre (the one nearer `near`).
pub fn perpendicular(c: &Curve, from: Point, near: Point) -> Option<Point> {
    match *c {
        Curve::Segment { a, b } => {
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let len2 = dx * dx + dy * dy;
            if len2 == 0.0 {
                return None;
            }
            let t = ((from.x - a.x) * dx + (from.y - a.y) * dy) / len2;
            (0.0..=1.0).contains(&t).then(|| {
                if dx == 0.0 {
                    Point::new(a.x, from.y)
                } else if dy == 0.0 {
                    Point::new(from.x, a.y)
                } else {
                    Point::new(a.x + t * dx, a.y + t * dy)
                }
            })
        }
        Curve::Circle { center, radius } | Curve::Arc { center, radius, .. } => {
            if distance(center, from) == 0.0 {
                return None;
            }
            let angle = direction(center, from);
            let candidates = [on_circle(center, radius, angle), on_circle(center, radius, angle + 180.0)];
            let ok = |p: &Point| match *c {
                Curve::Arc { start, end, .. } => on_sweep(direction(center, *p), start, end),
                _ => true,
            };
            candidates.into_iter().filter(ok).min_by(|p, q| distance(*p, near).total_cmp(&distance(*q, near)))
        }
    }
}

/// What a grip does when dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GripKind {
    /// Moves one vertex or end.
    Vertex,
    /// Moves the whole shape.
    Move,
    /// Changes a radius.
    Radius,
    /// Moves a corner; the opposite one stays.
    Corner,
    /// Moves one edge.
    Edge,
    /// Moves a dimension line or its text.
    Offset,
}

/// An editing handle of a shape. Its index is stable for the shape's kind.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Grip {
    pub index: usize,
    pub at: Point,
    pub kind: GripKind,
}

fn offset_handle(d: &Dimension) -> Option<Point> {
    match d.kind {
        DimensionKind::Radius | DimensionKind::Diameter => None,
        _ => Some(dimension_parts(d).1),
    }
}

/// The grips of a shape, in page millimetres.
pub fn grips(shape: &Shape) -> Vec<Grip> {
    let g = |index, at, kind| Grip { index, at, kind };
    match shape {
        Shape::Line { a, b } => {
            vec![g(0, *a, GripKind::Vertex), g(1, *b, GripKind::Vertex), g(2, mid(*a, *b), GripKind::Move)]
        }
        Shape::Polyline { points, .. } => points.iter().enumerate().map(|(i, p)| g(i, *p, GripKind::Vertex)).collect(),
        Shape::Hatch { boundary, .. } => boundary.iter().enumerate().map(|(i, p)| g(i, *p, GripKind::Vertex)).collect(),
        Shape::Arc { center, radius, start, end } => vec![
            g(0, *center, GripKind::Move),
            g(1, on_circle(*center, *radius, *start), GripKind::Vertex),
            g(2, on_circle(*center, *radius, *end), GripKind::Vertex),
            g(3, on_circle(*center, *radius, start + sweep(*start, *end) / 2.0), GripKind::Radius),
        ],
        Shape::Circle { center, radius } => {
            let mut v = vec![g(0, *center, GripKind::Move)];
            for (i, q) in [0.0, 90.0, 180.0, 270.0].into_iter().enumerate() {
                v.push(g(i + 1, on_circle(*center, *radius, q), GripKind::Radius));
            }
            v
        }
        Shape::Rectangle { min, max } => {
            let corners = [*min, Point::new(max.x, min.y), *max, Point::new(min.x, max.y)];
            let mut v: Vec<Grip> = corners.iter().enumerate().map(|(i, p)| g(i, *p, GripKind::Corner)).collect();
            for i in 0..4 {
                v.push(g(4 + i, mid(corners[i], corners[(i + 1) % 4]), GripKind::Edge));
            }
            v.push(g(8, mid(*min, *max), GripKind::Move));
            v
        }
        Shape::Text { at, .. } | Shape::Insert { at, .. } => vec![g(0, *at, GripKind::Move)],
        Shape::Image { min, width, height, .. } => {
            vec![g(0, *min, GripKind::Move), g(1, Point::new(min.x + width, min.y + height), GripKind::Corner)]
        }
        Shape::Dimension(d) => {
            let mut v = vec![g(0, d.a, GripKind::Vertex), g(1, d.b, GripKind::Vertex)];
            if let Some(h) = offset_handle(d) {
                v.push(g(2, h, GripKind::Offset));
            }
            if let Some(c) = d.c {
                v.push(g(3, c, GripKind::Vertex));
            }
            v
        }
    }
}

fn moved(shape: &Shape, from: Point, to: Point) -> Result<Shape> {
    shape.transformed(&Transform { offset: Point::new(to.x - from.x, to.y - from.y), rotation: 0.0, scale: 1.0 })
}

/// The shape with grip `index` dragged to `to`. The kind never changes: a drag that would
/// make the shape degenerate (a zero radius, an empty rectangle) is refused.
pub fn with_grip(shape: &Shape, index: usize, to: Point) -> Result<Shape> {
    let grip =
        grips(shape).into_iter().find(|g| g.index == index).ok_or_else(|| invalid(format!("no grip {index}")))?;
    let out = match (shape, grip.kind) {
        (_, GripKind::Move) => return moved(shape, grip.at, to),
        (Shape::Line { a, b }, _) => {
            if index == 0 {
                Shape::Line { a: to, b: *b }
            } else {
                Shape::Line { a: *a, b: to }
            }
        }
        (Shape::Polyline { points, closed }, _) => {
            let mut points = points.clone();
            points[index] = to;
            Shape::Polyline { points, closed: *closed }
        }
        (Shape::Hatch { boundary, fill }, _) => {
            let mut boundary = boundary.clone();
            boundary[index] = to;
            Shape::Hatch { boundary, fill: *fill }
        }
        (Shape::Arc { center, radius, start, end }, _) => {
            let angle = if distance(*center, to) == 0.0 { None } else { Some(direction(*center, to)) };
            match (index, angle) {
                (1, Some(a)) => Shape::Arc { center: *center, radius: *radius, start: a, end: *end },
                (2, Some(a)) => Shape::Arc { center: *center, radius: *radius, start: *start, end: a },
                (3, _) => Shape::Arc { center: *center, radius: distance(*center, to), start: *start, end: *end },
                _ => return Err(invalid("an arc's end can't be at its centre")),
            }
        }
        (Shape::Circle { center, .. }, _) => Shape::Circle { center: *center, radius: distance(*center, to) },
        (Shape::Rectangle { min, max }, GripKind::Corner) => {
            let corners = [*min, Point::new(max.x, min.y), *max, Point::new(min.x, max.y)];
            let fixed = corners[(index + 2) % 4];
            let original = corners[index];
            if (to.x - fixed.x) * (original.x - fixed.x) <= 0.0 || (to.y - fixed.y) * (original.y - fixed.y) <= 0.0 {
                return Err(invalid("a rectangle grip cannot cross its opposite corner"));
            }
            let (lo, hi) = extent([fixed, to].into_iter());
            Shape::Rectangle { min: lo, max: hi }
        }
        (Shape::Rectangle { min, max }, _) => {
            let (mut lo, mut hi) = (*min, *max);
            match index {
                4 => lo.y = to.y,
                5 => hi.x = to.x,
                6 => hi.y = to.y,
                _ => lo.x = to.x,
            }
            Shape::Rectangle { min: lo, max: hi }
        }
        (Shape::Image { min, width, height, object, pixels }, _) => {
            let w = to.x - min.x;
            Shape::Image { min: *min, width: w, height: w * height / width, object: object.clone(), pixels: *pixels }
        }
        (Shape::Dimension(d), _) => {
            let mut d = d.clone();
            match index {
                0 => d.a = to,
                1 => d.b = to,
                3 => d.c = Some(to),
                _ => {
                    d.offset = match d.kind {
                        DimensionKind::Horizontal => to.y - d.a.y,
                        DimensionKind::Vertical => to.x - d.a.x,
                        DimensionKind::Aligned => {
                            let len = distance(d.a, d.b);
                            let n = Point::new(-(d.b.y - d.a.y) / len, (d.b.x - d.a.x) / len);
                            (to.x - d.a.x) * n.x + (to.y - d.a.y) * n.y
                        }
                        _ => distance(d.a, to),
                    }
                }
            }
            Shape::Dimension(d)
        }
        _ => return Err(invalid("this grip can't be dragged")),
    };
    // C0 accepts zero-length line records for compatibility, but an interactive grip
    // must not collapse a non-degenerate line or a neighbouring polyline segment.
    match &out {
        Shape::Line { a, b } if distance(*a, *b) <= EPSILON => return Err(invalid("degenerate line")),
        Shape::Polyline { points, closed }
            if points.windows(2).any(|w| distance(w[0], w[1]) <= EPSILON)
                || (*closed && distance(points[0], points[points.len() - 1]) <= EPSILON) =>
        {
            return Err(invalid("degenerate polyline segment"));
        }
        _ => {}
    }
    out.validate()?;
    Ok(out)
}

/// Whether a dimension still measures what it refers to.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum DimensionStatus {
    /// It refers to nothing: it shows the distance between its own points.
    Free,
    /// Its definition points lie on the geometry it measures.
    Current,
    /// The measured geometry changed since: the value shown is not the geometry's.
    Stale { reason: String },
}

fn key_point(g: &Geometry, p: Point) -> Option<usize> {
    g.points.iter().position(|(_, q)| distance(*q, p) <= EPSILON)
}

fn curve_of(g: &Geometry, p: Point) -> Option<usize> {
    g.curves.iter().position(|c| curve_distance(c, p) <= EPSILON)
}

/// The status of dimension `d` measuring `target`.
pub fn dimension_status(cad: &Cad, d: &Dimension, target: Option<&Annotation>) -> DimensionStatus {
    let Some(target) = target else {
        return if d.measures.is_some() {
            DimensionStatus::Stale { reason: "the measured annotation is missing".into() }
        } else {
            DimensionStatus::Free
        };
    };
    let g = geometry(cad, &target.shape, &Transform::IDENTITY);
    let ok = match d.kind {
        DimensionKind::Radius | DimensionKind::Diameter => g.curves.iter().any(|c| match *c {
            Curve::Circle { center, radius } | Curve::Arc { center, radius, .. } => {
                distance(center, d.a) <= EPSILON && (distance(d.a, d.b) - radius).abs() <= EPSILON
            }
            Curve::Segment { .. } => false,
        }),
        DimensionKind::Angle => {
            key_point(&g, d.a).is_some()
                && [Some(d.b), d.c]
                    .into_iter()
                    .flatten()
                    .all(|p| key_point(&g, p).is_some() || curve_of(&g, p).is_some())
        }
        _ => key_point(&g, d.a).is_some() && key_point(&g, d.b).is_some(),
    };
    if ok {
        DimensionStatus::Current
    } else {
        let reason = format!(
            "the measured {} has changed: the dimension shows {} for points no longer on it",
            target.shape.kind_name(),
            d.label()
        );
        DimensionStatus::Stale { reason }
    }
}

fn carry(before: &Geometry, after: &Geometry, p: Point) -> Option<Point> {
    if let Some(i) = key_point(before, p) {
        return after.points.get(i).map(|(_, q)| *q);
    }
    let i = curve_of(before, p)?;
    match (before.curves.get(i)?, after.curves.get(i)?) {
        (Curve::Segment { a, b }, Curve::Segment { a: c, b: d }) => {
            let len = distance(*a, *b);
            let t = if len == 0.0 { 0.0 } else { distance(*a, p) / len };
            Some(Point::new(c.x + t * (d.x - c.x), c.y + t * (d.y - c.y)))
        }
        (
            Curve::Circle { center, .. } | Curve::Arc { center, .. },
            Curve::Circle { center: c2, radius: r2 } | Curve::Arc { center: c2, radius: r2, .. },
        ) => Some(on_circle(*c2, *r2, direction(*center, p))),
        _ => None,
    }
}

/// The dimension carried along when the geometry it measures changes from `before` to
/// `after` (its definition points follow the key points or curves they were on), or `None`
/// when that isn't possible (then it stays where it is and becomes stale). With a transform `t`
/// (a move, turn or scale of both), the dimension is transformed the same way.
pub fn follow(cad: &Cad, d: &Dimension, before: &Shape, after: &Shape, t: Option<&Transform>) -> Option<Dimension> {
    if let Some(t) = t {
        return match Shape::Dimension(d.clone()).transformed(t) {
            Ok(Shape::Dimension(nd)) => Some(nd),
            _ => None,
        };
    }
    let (gb, ga) = (geometry(cad, before, &Transform::IDENTITY), geometry(cad, after, &Transform::IDENTITY));
    if gb.points.len() != ga.points.len() || gb.curves.len() != ga.curves.len() || gb.truncated || ga.truncated {
        return None;
    }
    let mut nd = d.clone();
    nd.a = carry(&gb, &ga, d.a)?;
    nd.b = carry(&gb, &ga, d.b)?;
    if let Some(c) = d.c {
        nd.c = Some(carry(&gb, &ga, c)?);
    }
    Shape::Dimension(nd.clone()).validate().ok()?;
    Some(nd)
}

/// The dimension fitted again to the geometry it measures: a radius or diameter to the circle
/// or arc nearest its centre; other kinds by moving each definition point to the nearest key
/// point (an angle's legs to the nearest point on the curves). Refused when nothing fits.
pub fn reconcile(cad: &Cad, d: &Dimension, target: &Annotation) -> Result<Dimension> {
    let g = geometry(cad, &target.shape, &Transform::IDENTITY);
    let mut nd = d.clone();
    match d.kind {
        DimensionKind::Radius | DimensionKind::Diameter => {
            let (center, radius) = g
                .curves
                .iter()
                .filter_map(|c| match *c {
                    Curve::Circle { center, radius } | Curve::Arc { center, radius, .. } => Some((center, radius)),
                    Curve::Segment { .. } => None,
                })
                .min_by(|p, q| distance(p.0, d.a).total_cmp(&distance(q.0, d.a)))
                .ok_or_else(|| invalid(format!("the measured {} has no circle or arc", target.shape.kind_name())))?;
            let angle = if distance(d.a, d.b) == 0.0 { 0.0 } else { direction(d.a, d.b) };
            nd.a = center;
            nd.b = on_circle(center, radius, angle);
        }
        _ => {
            let nearest_key = |p: Point| {
                g.points.iter().map(|(_, q)| *q).min_by(|q, r| distance(*q, p).total_cmp(&distance(*r, p))).ok_or_else(
                    || invalid(format!("the measured {} has no points to measure", target.shape.kind_name())),
                )
            };
            let nearest_on = |p: Point| {
                let on_curve = g.curves.iter().map(|c| nearest(c, p));
                g.points
                    .iter()
                    .map(|(_, q)| *q)
                    .chain(on_curve)
                    .min_by(|q, r| distance(*q, p).total_cmp(&distance(*r, p)))
            };
            nd.a = nearest_key(d.a)?;
            if d.kind == DimensionKind::Angle {
                nd.b = nearest_on(d.b).ok_or_else(|| invalid("nothing to measure"))?;
                nd.c = d.c.and_then(nearest_on);
            } else {
                nd.b = nearest_key(d.b)?;
            }
        }
    }
    Shape::Dimension(nd.clone())
        .validate()
        .map_err(|_| invalid("the dimension can't be fitted to the measured geometry"))?;
    Ok(nd)
}

impl crate::Project {
    /// The status of a dimension annotation; `None` for anything else.
    pub fn dimension_status(&self, id: AnnotationId) -> Option<DimensionStatus> {
        let a = self.annotations.get(&id)?;
        let Shape::Dimension(d) = &a.shape else { return None };
        Some(dimension_status(&self.cad, d, d.measures.and_then(|m| self.annotations.get(&m))))
    }

    /// Every stale dimension: id, page and why.
    pub fn stale_dimensions(&self) -> Vec<(AnnotationId, crate::PageId, String)> {
        self.annotations
            .values()
            .filter_map(|a| match self.dimension_status(a.id)? {
                DimensionStatus::Stale { reason } => Some((a.id, a.page, reason)),
                _ => None,
            })
            .collect()
    }

    /// The dimensions measuring `id`.
    pub fn dimensions_of(&self, id: AnnotationId) -> Vec<&Annotation> {
        self.annotations
            .values()
            .filter(|a| matches!(&a.shape, Shape::Dimension(Dimension { measures: Some(m), .. }) if *m == id))
            .collect()
    }
}

#[cfg(test)]
mod tests;
