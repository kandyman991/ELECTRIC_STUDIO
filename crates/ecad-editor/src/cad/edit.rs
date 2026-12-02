//! CAD edits shared by the interactive tools and the registry (C1): transforms that carry the
//! dimensions measuring what moves, grip edits, copies, alignment and distribution. Each one
//! lowers to canonical commands applied as one transaction; none reads or changes devices,
//! terminals, nodes, wires or numbering.

use ecad_model::cad::geometry::{self, follow};
use ecad_model::cad::{Annotation, AnnotationId, Dimension, Shape, Transform};
use ecad_model::{Command, PageId, Point, Project};
use std::collections::BTreeMap;

/// What an edit does: its commands, and how many dimensions measuring the edited geometry
/// could not follow it (they stay where they are and show as stale).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edit {
    pub commands: Vec<Command>,
    pub stale: usize,
}

/// The order after every annotation on the page: a new one draws on top within its layer.
pub fn next_order(p: &Project, page: PageId) -> u64 {
    p.annotations.values().filter(|a| a.page == page).map(|a| a.order).max().map_or(1_000, |o| o.saturating_add(1_000))
}

fn annotation(p: &Project, id: AnnotationId) -> Result<&Annotation, String> {
    p.annotations.get(&id).ok_or_else(|| format!("no annotation {}", id.0))
}

/// New shapes for some annotations, with the dimensions measuring them carried along (when
/// they aren't edited themselves). `how` gives each one's transform, if it is one.
fn with_followers(p: &Project, changed: Vec<(Annotation, Option<Transform>)>) -> Edit {
    let edited: BTreeMap<AnnotationId, _> = changed.iter().map(|entry| (entry.0.id, entry)).collect();
    let mut edit = Edit::default();
    let mut follows = Vec::new();
    // Scan dimensions once, not every annotation once per selected object (quadratic on
    // a large multi-object move). Each dimension references at most one non-dimension.
    for dim in p.annotations.values() {
        let Shape::Dimension(d) = &dim.shape else { continue };
        if edited.contains_key(&dim.id) {
            continue;
        }
        let Some((after, t)) = d.measures.and_then(|m| edited.get(&m).copied()) else { continue };
        let Some(before) = p.annotations.get(&after.id) else { continue };
        match follow(&p.cad, d, &before.shape, &after.shape, t.as_ref()) {
            Some(nd) => {
                if nd != *d {
                    follows.push(Annotation { shape: Shape::Dimension(nd.clone()), ..dim.clone() });
                }
                if matches!(
                    geometry::dimension_status(&p.cad, &nd, Some(after)),
                    geometry::DimensionStatus::Stale { .. }
                ) {
                    edit.stale += 1;
                }
            }
            None => {
                if matches!(geometry::dimension_status(&p.cad, d, Some(after)), geometry::DimensionStatus::Stale { .. })
                {
                    edit.stale += 1;
                }
            }
        }
    }
    edit.commands = changed.into_iter().map(|(a, _)| Command::UpdateAnnotation(Box::new(a))).collect();
    edit.commands.extend(follows.into_iter().map(|a| Command::UpdateAnnotation(Box::new(a))));
    edit
}

/// Transform annotations, each by its own transform, as one edit.
pub fn transform_each(p: &Project, items: &[(AnnotationId, Transform)]) -> Result<Edit, String> {
    let mut changed = Vec::new();
    for (id, t) in items {
        let a = annotation(p, *id)?;
        let shape = a.shape.transformed(t).map_err(|e| format!("{} {}: {e}", a.shape.kind_name(), id.0))?;
        changed.push((Annotation { shape, ..a.clone() }, Some(*t)));
    }
    Ok(with_followers(p, changed))
}

/// Transform annotations by one transform.
pub fn transform(p: &Project, ids: &[AnnotationId], t: Transform) -> Result<Edit, String> {
    transform_each(p, &ids.iter().map(|id| (*id, t)).collect::<Vec<_>>())
}

/// Turn by `rotation` degrees and scale by `scale` about `about`, then move by `by`.
pub fn about(about: Point, rotation: f64, scale: f64, by: Point) -> Transform {
    let turn = Transform { offset: Point::ZERO, rotation, scale };
    let pivot = turn.apply(about);
    Transform { offset: Point::new(about.x + by.x - pivot.x, about.y + by.y - pivot.y), rotation, scale }
}

/// Drag grip `index` of an annotation to `to`: same identity, same kind.
pub fn grip(p: &Project, id: AnnotationId, index: usize, to: Point) -> Result<Edit, String> {
    let a = annotation(p, id)?;
    let shape = geometry::with_grip(&a.shape, index, to).map_err(|e| e.to_string())?;
    // A grip that moves the whole shape is a move: dimensions follow as for a move.
    let moved = geometry::grips(&a.shape)
        .into_iter()
        .find(|g| g.index == index && g.kind == geometry::GripKind::Move)
        .map(|g| Transform { offset: Point::new(to.x - g.at.x, to.y - g.at.y), rotation: 0.0, scale: 1.0 });
    Ok(with_followers(p, vec![(Annotation { shape, ..a.clone() }, moved)]))
}

/// Copies of annotations moved by `by`: new identities, drawn on top. A copied dimension
/// measures the copy of its geometry when that is copied too, otherwise nothing (it would be
/// stale at once).
pub fn copy(p: &Project, ids: &[AnnotationId], by: Point) -> Result<(Edit, Vec<AnnotationId>), String> {
    let t = Transform { offset: by, rotation: 0.0, scale: 1.0 };
    let mut sorted: Vec<&Annotation> = ids.iter().map(|id| annotation(p, *id)).collect::<Result<_, _>>()?;
    sorted.sort_by_key(|a| (a.page, a.order, a.id));
    let fresh: BTreeMap<AnnotationId, AnnotationId> = sorted.iter().map(|a| (a.id, AnnotationId::new())).collect();
    let mut order = BTreeMap::<PageId, u64>::new();
    let mut commands = Vec::new();
    // Geometry first, so a copied dimension's reference exists when it is added.
    sorted.sort_by_key(|a| (matches!(a.shape, Shape::Dimension(_)), a.page, a.order, a.id));
    for a in sorted {
        let mut shape = a.shape.transformed(&t).map_err(|e| e.to_string())?;
        if let Shape::Dimension(d) = &mut shape {
            d.measures = d.measures.and_then(|m| fresh.get(&m).copied());
        }
        let next = order.entry(a.page).or_insert_with(|| next_order(p, a.page));
        let id = fresh.get(&a.id).copied().unwrap_or_default();
        let copy = Annotation { id, page: a.page, shape, style: a.style.clone(), order: *next };
        *next = next.saturating_add(1_000);
        commands.push(Command::AddAnnotation(Box::new(copy)));
    }
    let new = ids.iter().filter_map(|id| fresh.get(id).copied()).collect();
    Ok((Edit { commands, stale: 0 }, new))
}

/// How to align.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AlignMode {
    Left,
    Right,
    /// Horizontal centres on the selection's centre.
    CenterX,
    Top,
    Bottom,
    CenterY,
}

fn bounds(p: &Project, a: &Annotation) -> Result<(Point, Point), String> {
    p.cad.bounds(&a.shape, &Transform::IDENTITY).ok_or_else(|| format!("annotation {} has no extent", a.id.0))
}

fn same_page(p: &Project, ids: &[AnnotationId]) -> Result<(), String> {
    let first = annotation(p, ids[0])?.page;
    for id in &ids[1..] {
        if annotation(p, *id)?.page != first {
            return Err("alignment and distribution require annotations on one page".into());
        }
    }
    Ok(())
}

/// Align annotations' bounding boxes on the selection's left, right or top… edge or centre.
pub fn align(p: &Project, ids: &[AnnotationId], mode: AlignMode) -> Result<Edit, String> {
    if ids.len() < 2 {
        return Err("align needs two or more annotations".into());
    }
    same_page(p, ids)?;
    let boxes: Vec<(AnnotationId, (Point, Point))> =
        ids.iter().map(|id| Ok((*id, bounds(p, annotation(p, *id)?)?))).collect::<Result<_, String>>()?;
    let lo = boxes
        .iter()
        .fold(Point::new(f64::INFINITY, f64::INFINITY), |m, (_, (l, _))| Point::new(m.x.min(l.x), m.y.min(l.y)));
    let hi = boxes.iter().fold(Point::new(f64::NEG_INFINITY, f64::NEG_INFINITY), |m, (_, (_, h))| {
        Point::new(m.x.max(h.x), m.y.max(h.y))
    });
    let items: Vec<(AnnotationId, Transform)> = boxes
        .iter()
        .map(|(id, (l, h))| {
            let by = match mode {
                AlignMode::Left => Point::new(lo.x - l.x, 0.0),
                AlignMode::Right => Point::new(hi.x - h.x, 0.0),
                AlignMode::CenterX => Point::new((lo.x + hi.x) / 2.0 - (l.x + h.x) / 2.0, 0.0),
                AlignMode::Bottom => Point::new(0.0, lo.y - l.y),
                AlignMode::Top => Point::new(0.0, hi.y - h.y),
                AlignMode::CenterY => Point::new(0.0, (lo.y + hi.y) / 2.0 - (l.y + h.y) / 2.0),
            };
            (*id, Transform { offset: by, rotation: 0.0, scale: 1.0 })
        })
        .filter(|(_, t)| t.offset != Point::ZERO)
        .collect();
    transform_each(p, &items)
}

/// Space annotations' centres evenly between the outermost two, horizontally or vertically
/// (ties in position by identity, so the result is deterministic).
pub fn distribute(p: &Project, ids: &[AnnotationId], vertical: bool) -> Result<Edit, String> {
    if ids.len() < 3 {
        return Err("distribute needs three or more annotations".into());
    }
    same_page(p, ids)?;
    let mut centres: Vec<(f64, AnnotationId)> = ids
        .iter()
        .map(|id| {
            let (l, h) = bounds(p, annotation(p, *id)?)?;
            Ok((if vertical { (l.y + h.y) / 2.0 } else { (l.x + h.x) / 2.0 }, *id))
        })
        .collect::<Result<_, String>>()?;
    centres.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let (first, last) = (centres[0].0, centres[centres.len() - 1].0);
    let step = (last - first) / (centres.len() - 1) as f64;
    let items: Vec<(AnnotationId, Transform)> = centres
        .iter()
        .enumerate()
        .map(|(i, (c, id))| {
            let d = first + step * i as f64 - c;
            let offset = if vertical { Point::new(0.0, d) } else { Point::new(d, 0.0) };
            (*id, Transform { offset, rotation: 0.0, scale: 1.0 })
        })
        .filter(|(_, t)| t.offset != Point::ZERO)
        .collect();
    transform_each(p, &items)
}

/// Remove annotations; the dimensions among them first, so a selection holding a dimension and
/// what it measures can go together. Removing geometry another dimension still measures is
/// refused by the model.
pub fn remove(p: &Project, ids: &[AnnotationId]) -> Result<Edit, String> {
    let mut list: Vec<&Annotation> = ids.iter().map(|id| annotation(p, *id)).collect::<Result<_, _>>()?;
    list.sort_by_key(|a| (!matches!(a.shape, Shape::Dimension(_)), a.id));
    Ok(Edit { commands: list.into_iter().map(|a| Command::RemoveAnnotation(a.id)).collect(), stale: 0 })
}

/// A dimension fitted again to what it measures.
pub fn reconcile(p: &Project, id: AnnotationId) -> Result<Edit, String> {
    let a = annotation(p, id)?;
    let Shape::Dimension(d) = &a.shape else { return Err("not a dimension".into()) };
    let target = d.measures.and_then(|m| p.annotations.get(&m)).ok_or("the dimension measures nothing")?;
    let nd = geometry::reconcile(&p.cad, d, target).map_err(|e| e.to_string())?;
    Ok(Edit {
        commands: vec![Command::UpdateAnnotation(Box::new(Annotation { shape: Shape::Dimension(nd), ..a.clone() }))],
        stale: 0,
    })
}

/// A dimension made free: it keeps its points and measures nothing (it can't be stale).
pub fn detach(p: &Project, id: AnnotationId) -> Result<Edit, String> {
    let a = annotation(p, id)?;
    let Shape::Dimension(d) = &a.shape else { return Err("not a dimension".into()) };
    let shape = Shape::Dimension(Dimension { measures: None, ..d.clone() });
    Ok(Edit { commands: vec![Command::UpdateAnnotation(Box::new(Annotation { shape, ..a.clone() }))], stale: 0 })
}
