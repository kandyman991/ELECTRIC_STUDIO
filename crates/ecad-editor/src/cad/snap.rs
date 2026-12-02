//! Object snapping (C1.3): endpoints, midpoints, centres, quadrants, insertion points,
//! intersections, perpendicular feet, electrical connection points and the grid.
//!
//! The page's visible annotations are indexed once per change (a uniform grid of their
//! boxes); a pointer movement only looks at the cells around the pointer, at most
//! [`MAX_ENTRIES`] annotations and [`MAX_CURVES`] curves for geometric evaluation.
//! Candidate discovery still depends on occupied cells and their density. The tolerance is in
//! screen pixels, converted to millimetres by the zoom, so snapping feels the same at every zoom.
//!
//! Choosing between candidates is deterministic: the nearest wins; at the same distance the
//! kind's priority decides (connection point, endpoint, intersection, centre, quadrant,
//! midpoint, insertion, perpendicular), then the coordinates. Coincident candidates count once,
//! with the highest-priority kind. A snap to a connection point is geometry only: it connects
//! nothing.

use ecad_model::cad::geometry::{self, Curve, Geometry, KeyKind};
use ecad_model::cad::{AnnotationId, Transform};
use ecad_model::{PageId, Point, Project};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Annotations examined per query, nearest boxes first.
pub const MAX_ENTRIES: usize = 64;
/// Curves examined per query (intersections are pairs of these).
pub const MAX_CURVES: usize = 48;

/// Which snaps are on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Modes {
    pub endpoint: bool,
    pub midpoint: bool,
    pub center: bool,
    pub quadrant: bool,
    pub insertion: bool,
    pub intersection: bool,
    pub perpendicular: bool,
    /// Electrical connection points, as geometry only.
    pub connection: bool,
    pub grid: bool,
}

impl Default for Modes {
    fn default() -> Self {
        Modes {
            endpoint: true,
            midpoint: true,
            center: true,
            quadrant: true,
            insertion: true,
            intersection: true,
            perpendicular: true,
            connection: true,
            grid: true,
        }
    }
}

impl Modes {
    /// Whether any object snap is enabled (independent of the grid).
    pub fn any_object(self) -> bool {
        self.endpoint
            || self.midpoint
            || self.center
            || self.quadrant
            || self.insertion
            || self.intersection
            || self.perpendicular
            || self.connection
    }

    /// Every object snap off (the grid may stay).
    pub fn objects_off(self) -> Modes {
        Modes { grid: self.grid, ..NONE }
    }
}

pub const NONE: Modes = Modes {
    endpoint: false,
    midpoint: false,
    center: false,
    quadrant: false,
    insertion: false,
    intersection: false,
    perpendicular: false,
    connection: false,
    grid: false,
};

/// What a snapped point is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Connection,
    Endpoint,
    Intersection,
    Center,
    Quadrant,
    Midpoint,
    Insertion,
    Perpendicular,
    Grid,
    /// The pointer as it is.
    Free,
}

/// A snapped point.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Snap {
    pub at: Point,
    pub kind: Kind,
    /// The unique annotation at the chosen snap, or None for an ambiguous or non-object snap.
    pub source: Option<AnnotationId>,
}

/// How much one query examined.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Work {
    pub entries: usize,
    pub curves: usize,
    pub pairs: usize,
}

struct Entry {
    id: AnnotationId,
    lo: Point,
    hi: Point,
    geometry: Geometry,
    locked: bool,
}

/// The page's visible annotations, indexed for one revision.
#[derive(Default)]
pub struct Index {
    pub scene: u64,
    pub page: Option<PageId>,
    entries: Vec<Entry>,
    cell: f64,
    cells: BTreeMap<(i64, i64), Vec<usize>>,
    /// Annotations whose expansion went over the geometry budget.
    pub truncated: usize,
}

impl Index {
    /// Index the visible annotations of `page`.
    pub fn build(p: &Project, page: PageId, scene: u64) -> Index {
        let mut entries = Vec::new();
        let mut truncated = 0;
        for a in p.annotations_on(page) {
            let resolved = p.cad.resolve(&a.style);
            if !resolved.visible {
                continue;
            }
            let g = geometry::geometry(&p.cad, &a.shape, &Transform::IDENTITY);
            truncated += usize::from(g.truncated);
            let Some((lo, hi)) = g.extent() else { continue };
            let locked = a.style.layer.and_then(|l| p.cad.layers.get(&l)).is_some_and(|l| l.locked);
            entries.push(Entry { id: a.id, lo, hi, geometry: g, locked });
        }
        // About 64 cells across the drawing's extent, never finer than 1 mm.
        let (lo, hi) = entries.iter().fold(
            (Point::new(f64::INFINITY, f64::INFINITY), Point::new(f64::NEG_INFINITY, f64::NEG_INFINITY)),
            |(l, h), e| (Point::new(l.x.min(e.lo.x), l.y.min(e.lo.y)), Point::new(h.x.max(e.hi.x), h.y.max(e.hi.y))),
        );
        let span = if entries.is_empty() { 1.0 } else { (hi.x - lo.x).max(hi.y - lo.y) };
        let cell = (span / 64.0).max(1.0);
        let mut cells: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
        for (i, e) in entries.iter().enumerate() {
            let (a, b) = (key(e.lo, cell), key(e.hi, cell));
            // A huge box (spanning many cells) is kept in a few: its own corners' cells, and
            // the cells along its edges are found through the scan below by box distance.
            if (b.0 - a.0 + 1) * (b.1 - a.1 + 1) > 4_096 {
                cells.entry((i64::MIN, i64::MIN)).or_default().push(i);
                continue;
            }
            for x in a.0..=b.0 {
                for y in a.1..=b.1 {
                    cells.entry((x, y)).or_default().push(i);
                }
            }
        }
        Index { scene, page: Some(page), entries, cell, cells, truncated }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entries whose boxes come within `tol` of `p`, nearest first, at most `limit`.
    fn near(&self, p: Point, tol: f64, limit: usize, exclude: &BTreeSet<AnnotationId>) -> Vec<usize> {
        if self.entries.is_empty() || !p.x.is_finite() || !p.y.is_finite() || !tol.is_finite() || tol < 0.0 {
            return Vec::new();
        }
        let (a, b) =
            (key(Point::new(p.x - tol, p.y - tol), self.cell), key(Point::new(p.x + tol, p.y + tol), self.cell));
        let mut found = BTreeSet::new();
        // Visit occupied cells only, including the entire aperture at low zoom. An arbitrary
        // prefix of the rectangle can omit even the cell containing the pointer.
        for (&(_, y), list) in self.cells.range((a.0, i64::MIN)..=(b.0, i64::MAX)) {
            if y >= a.1 && y <= b.1 {
                found.extend(list.iter().copied());
            }
        }
        if let Some(list) = self.cells.get(&(i64::MIN, i64::MIN)) {
            found.extend(list.iter().copied());
        }
        let mut near: Vec<(f64, usize)> = found
            .into_iter()
            .filter_map(|i| {
                let e = &self.entries[i];
                if exclude.contains(&e.id) {
                    return None;
                }
                let dx = (e.lo.x - p.x).max(p.x - e.hi.x).max(0.0);
                let dy = (e.lo.y - p.y).max(p.y - e.hi.y).max(0.0);
                let d = dx.hypot(dy);
                (d <= tol).then_some((d, i))
            })
            .collect();
        let cmp = |a: &(f64, usize), b: &(f64, usize)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
        if limit == 0 {
            return Vec::new();
        }
        if near.len() > limit {
            near.select_nth_unstable_by(limit, cmp);
            near.truncate(limit);
        }
        near.sort_by(cmp);
        near.into_iter().map(|(_, i)| i).collect()
    }

    /// The annotations under `p` (within `tol` of their geometry), topmost first; locked ones
    /// left out unless `locked`.
    pub fn hits(&self, p: Point, tol: f64, locked: bool) -> Vec<AnnotationId> {
        let mut v: Vec<usize> = self
            .near(p, tol, usize::MAX, &BTreeSet::new())
            .into_iter()
            .filter(|i| self.entries[*i].geometry.hit(p, tol))
            .collect();
        v.retain(|i| locked || !self.entries[*i].locked);
        // Rendering order is the entries' order: the last drawn is on top.
        v.sort_unstable_by(|a, b| b.cmp(a));
        v.into_iter().map(|i| self.entries[i].id).collect()
    }

    /// The unlocked annotations a window selects: fully inside it, or (crossing) touching it.
    pub fn window(&self, lo: Point, hi: Point, crossing: bool) -> Vec<AnnotationId> {
        self.entries
            .iter()
            .filter(|e| !e.locked)
            .filter(|e| {
                if crossing {
                    e.hi.x >= lo.x && e.lo.x <= hi.x && e.hi.y >= lo.y && e.lo.y <= hi.y && e.geometry.touches(lo, hi)
                } else {
                    e.lo.x >= lo.x && e.hi.x <= hi.x && e.lo.y >= lo.y && e.hi.y <= hi.y
                }
            })
            .map(|e| e.id)
            .collect()
    }

    /// An annotation's indexed geometry (visible ones only).
    pub fn geometry(&self, id: AnnotationId) -> Option<&Geometry> {
        self.entries.iter().find(|e| e.id == id).map(|e| &e.geometry)
    }

    /// Whether an annotation is on a locked layer.
    pub fn locked(&self, id: AnnotationId) -> bool {
        self.entries.iter().any(|e| e.id == id && e.locked)
    }
}

fn key(p: Point, cell: f64) -> (i64, i64) {
    ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64)
}

fn key_kind(k: KeyKind) -> Kind {
    match k {
        KeyKind::Endpoint => Kind::Endpoint,
        KeyKind::Midpoint => Kind::Midpoint,
        KeyKind::Center => Kind::Center,
        KeyKind::Quadrant => Kind::Quadrant,
        KeyKind::Insertion => Kind::Insertion,
    }
}

fn wanted(m: &Modes, k: Kind) -> bool {
    match k {
        Kind::Connection => m.connection,
        Kind::Endpoint => m.endpoint,
        Kind::Intersection => m.intersection,
        Kind::Center => m.center,
        Kind::Quadrant => m.quadrant,
        Kind::Midpoint => m.midpoint,
        Kind::Insertion => m.insertion,
        Kind::Perpendicular => m.perpendicular,
        Kind::Grid => m.grid,
        Kind::Free => true,
    }
}

/// Round to the grid.
pub fn to_grid(p: Point, grid: f64) -> Point {
    if grid <= 0.0 { p } else { Point::new((p.x / grid).round() * grid, (p.y / grid).round() * grid) }
}

/// What to snap to.
pub struct Query<'a> {
    pub at: Point,
    /// Millimetres (the pixel tolerance divided by the zoom).
    pub tolerance: f64,
    pub modes: Modes,
    pub grid: f64,
    /// The previous point of the gesture, for perpendicular snaps.
    pub base: Option<Point>,
    /// Electrical connection points on the page.
    pub connections: &'a [Point],
    /// Annotations not to snap to (the ones being moved).
    pub exclude: &'a BTreeSet<AnnotationId>,
}

/// The snapped point for `q`, and the work it took.
pub fn snap(index: &Index, q: &Query) -> (Snap, Work) {
    let (snap, work, _) = snap_with_sources(index, q);
    (snap, work)
}

/// Preserve all coincident sources of the winning snap kind for a dimension gesture.
/// A shared point alone is ambiguous; multiple definition points can disambiguate it.
pub(super) fn snap_with_sources(index: &Index, q: &Query) -> (Snap, Work, BTreeSet<AnnotationId>) {
    let mut work = Work::default();
    let mut cands: Vec<(Kind, Point, Option<AnnotationId>)> = Vec::new();
    let near = |a: Point| geometry::distance(a, q.at) <= q.tolerance;
    if q.modes.connection {
        cands.extend(q.connections.iter().filter(|c| near(**c)).map(|c| (Kind::Connection, *c, None)));
    }
    let entries: Vec<usize> = index.near(q.at, q.tolerance, MAX_ENTRIES, q.exclude);
    work.entries = entries.len();
    let mut curves: Vec<(f64, Curve, AnnotationId)> = Vec::new();
    for i in &entries {
        let e = &index.entries[*i];
        for (k, p) in &e.geometry.points {
            let kind = key_kind(*k);
            if wanted(&q.modes, kind) && near(*p) {
                cands.push((kind, *p, Some(e.id)));
            }
        }
        for c in &e.geometry.curves {
            let d = geometry::curve_distance(c, q.at);
            if d <= q.tolerance {
                curves.push((d, *c, e.id));
            }
        }
    }
    curves.sort_by(|a, b| a.0.total_cmp(&b.0));
    curves.truncate(MAX_CURVES);
    work.curves = curves.len();
    if q.modes.intersection {
        for i in 0..curves.len() {
            for j in i + 1..curves.len() {
                work.pairs += 1;
                for p in geometry::intersections(&curves[i].1, &curves[j].1) {
                    if near(p) {
                        cands.push((Kind::Intersection, p, (curves[i].2 == curves[j].2).then_some(curves[i].2)));
                    }
                }
            }
        }
    }
    if q.modes.perpendicular
        && let Some(base) = q.base
    {
        for (_, c, id) in &curves {
            if let Some(p) = geometry::perpendicular(c, base, q.at)
                && near(p)
            {
                cands.push((Kind::Perpendicular, p, Some(*id)));
            }
        }
    }
    // Compare every candidate against the actual nearest distance. Pairwise fuzzy comparisons
    // are non-transitive; selecting a kind separately from its source can invent associations.
    let nearest = cands.iter().map(|c| geometry::distance(c.1, q.at)).min_by(f64::total_cmp);
    if let Some(nearest) = nearest
        && let Some((kind, at, _)) =
            cands.iter().filter(|c| geometry::distance(c.1, q.at) <= nearest + geometry::EPSILON).min_by(|a, b| {
                a.0.cmp(&b.0)
                    .then(geometry::distance(a.1, q.at).total_cmp(&geometry::distance(b.1, q.at)))
                    .then(a.1.x.total_cmp(&b.1.x))
                    .then(a.1.y.total_cmp(&b.1.y))
            })
    {
        let mut sources = BTreeSet::new();
        for (_, _, source) in
            cands.iter().filter(|(k, p, _)| *k == *kind && geometry::distance(*p, *at) <= geometry::EPSILON)
        {
            match source {
                Some(id) => {
                    sources.insert(*id);
                }
                // Connection points and intersections between different annotations do not
                // identify a unique measured object, even if another candidate is coincident.
                None => {
                    sources.clear();
                    break;
                }
            }
        }
        let source = if sources.len() == 1 { sources.first().copied() } else { None };
        return (Snap { at: *at, kind: *kind, source }, work, sources);
    }
    if q.modes.grid && q.grid > 0.0 {
        return (Snap { at: to_grid(q.at, q.grid), kind: Kind::Grid, source: None }, work, BTreeSet::new());
    }
    (Snap { at: q.at, kind: Kind::Free, source: None }, work, BTreeSet::new())
}

#[cfg(test)]
mod review_tests {
    use super::*;
    use ecad_model::cad::{Annotation, Shape, Style};

    #[test]
    fn wide_aperture_and_excluded_entries_do_not_hide_eligible_snaps() {
        let mut p = ecad_model::sample::with_cad().unwrap();
        p.annotations.clear();
        let page = ecad_model::sample::PAGE_1;
        let target = AnnotationId::from_u128(10_000);
        for i in 0..=MAX_ENTRIES {
            let id = if i == MAX_ENTRIES { target } else { AnnotationId::from_u128(i as u128 + 1) };
            p.annotations.insert(
                id,
                Annotation {
                    id,
                    page,
                    shape: Shape::Line { a: Point::new(100., 100.), b: Point::new(110., 100.) },
                    style: Style::default(),
                    order: i as u64,
                },
            );
        }
        let index = Index::build(&p, page, 0);
        let exclude = p.annotations.keys().copied().filter(|id| *id != target).collect();
        for tolerance in [1., 10_000.] {
            let (s, work) = snap(
                &index,
                &Query {
                    at: Point::new(100., 100.),
                    tolerance,
                    modes: Modes { endpoint: true, ..NONE },
                    grid: 1.,
                    base: None,
                    connections: &[],
                    exclude: &exclude,
                },
            );
            assert_eq!((s.kind, s.source), (Kind::Endpoint, Some(target)));
            assert_eq!(work.entries, 1);
        }
    }

    #[test]
    fn cross_annotation_intersection_does_not_invent_unique_identity() {
        let mut p = ecad_model::sample::with_cad().unwrap();
        p.annotations.clear();
        let page = ecad_model::sample::PAGE_1;
        for (i, (a, b)) in [(Point::new(-10., 0.), Point::new(10., 0.)), (Point::new(0., -10.), Point::new(0., 10.))]
            .into_iter()
            .enumerate()
        {
            let id = AnnotationId::from_u128(i as u128 + 1);
            p.annotations.insert(
                id,
                Annotation { id, page, shape: Shape::Line { a, b }, style: Style::default(), order: i as u64 },
            );
        }
        let index = Index::build(&p, page, 0);
        let (s, _) = snap(
            &index,
            &Query {
                at: Point::ZERO,
                tolerance: 1.,
                modes: Modes { intersection: true, ..NONE },
                grid: 1.,
                base: None,
                connections: &[],
                exclude: &BTreeSet::new(),
            },
        );
        assert_eq!((s.kind, s.source), (Kind::Intersection, None));
    }
}
