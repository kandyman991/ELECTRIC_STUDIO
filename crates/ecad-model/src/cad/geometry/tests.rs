use super::*;
use crate::cad::{Align, Block, Item, Layer, LayerId, Style};
use std::collections::BTreeMap;

fn p(x: f64, y: f64) -> Point {
    Point::new(x, y)
}

fn close(a: Point, b: Point) -> bool {
    distance(a, b) <= 1e-9
}

#[test]
fn key_points_are_deterministic_and_exact() {
    let cad = Cad::default();
    let g = geometry(&cad, &Shape::Rectangle { min: p(0.0, 0.0), max: p(40.0, 20.0) }, &Transform::IDENTITY);
    assert_eq!(g.curves.len(), 4);
    let ends: Vec<Point> = g.points.iter().filter(|(k, _)| *k == KeyKind::Endpoint).map(|(_, q)| *q).collect();
    assert_eq!(ends, vec![p(0.0, 0.0), p(40.0, 0.0), p(40.0, 20.0), p(0.0, 20.0)]);
    assert!(g.points.contains(&(KeyKind::Midpoint, p(20.0, 0.0))));
    assert!(g.points.contains(&(KeyKind::Center, p(20.0, 10.0))));
    // A quarter turn moves points exactly.
    let t = Transform { offset: p(100.0, 0.0), rotation: 90.0, scale: 2.0 };
    let g = geometry(&cad, &Shape::Line { a: p(0.0, 0.0), b: p(10.0, 0.0) }, &t);
    assert_eq!(g.points[1], (KeyKind::Endpoint, p(100.0, 20.0)));
    let arc =
        geometry(&cad, &Shape::Arc { center: p(0.0, 0.0), radius: 10.0, start: 0.0, end: 90.0 }, &Transform::IDENTITY);
    assert_eq!(arc.points[0].1, p(10.0, 0.0));
    assert_eq!(arc.points[1].1, p(0.0, 10.0));
    assert_eq!(arc.points[3], (KeyKind::Center, p(0.0, 0.0)));
}

#[test]
fn intersections_of_lines_arcs_and_circles() {
    let s = |a, b| Curve::Segment { a, b };
    assert_eq!(intersections(&s(p(0.0, 5.0), p(10.0, 5.0)), &s(p(3.0, 0.0), p(3.0, 10.0))), vec![p(3.0, 5.0)]);
    assert!(intersections(&s(p(0.0, 0.0), p(10.0, 0.0)), &s(p(0.0, 1.0), p(10.0, 1.0))).is_empty());
    assert!(intersections(&s(p(0.0, 0.0), p(1.0, 0.0)), &s(p(3.0, -1.0), p(3.0, 1.0))).is_empty(), "beyond the ends");
    let circle = Curve::Circle { center: p(0.0, 0.0), radius: 5.0 };
    let hits = intersections(&s(p(-10.0, 0.0), p(10.0, 0.0)), &circle);
    assert_eq!(hits.len(), 2);
    assert!(hits.iter().any(|h| close(*h, p(-5.0, 0.0))) && hits.iter().any(|h| close(*h, p(5.0, 0.0))));
    // Only the arc's own sweep.
    let arc = Curve::Arc { center: p(0.0, 0.0), radius: 5.0, start: 0.0, end: 90.0 };
    let hits = intersections(&s(p(-10.0, 0.0), p(10.0, 0.0)), &arc);
    assert_eq!(hits.len(), 1);
    assert!(close(hits[0], p(5.0, 0.0)));
    // Two circles, tangent circles.
    let other = Curve::Circle { center: p(8.0, 0.0), radius: 5.0 };
    let hits = intersections(&circle, &other);
    assert_eq!(hits.len(), 2);
    assert!(hits.iter().all(|h| (h.x - 4.0).abs() < 1e-9 && (h.y.abs() - 3.0).abs() < 1e-9));
    let tangent = Curve::Circle { center: p(10.0, 0.0), radius: 5.0 };
    assert_eq!(intersections(&circle, &tangent).len(), 1);
    // Degenerate: concentric, zero-length.
    assert!(intersections(&circle, &Curve::Circle { center: p(0.0, 0.0), radius: 3.0 }).is_empty());
    assert!(intersections(&s(p(1.0, 1.0), p(1.0, 1.0)), &circle).is_empty());
}

#[test]
fn perpendicular_feet() {
    let line = Curve::Segment { a: p(0.0, 0.0), b: p(10.0, 0.0) };
    assert_eq!(perpendicular(&line, p(4.0, 7.0), p(4.0, 0.0)), Some(p(4.0, 0.0)));
    assert_eq!(perpendicular(&line, p(14.0, 7.0), p(4.0, 0.0)), None, "outside the segment");
    let circle = Curve::Circle { center: p(0.0, 0.0), radius: 5.0 };
    assert_eq!(perpendicular(&circle, p(10.0, 0.0), p(6.0, 0.0)), Some(p(5.0, 0.0)));
    assert_eq!(perpendicular(&circle, p(10.0, 0.0), p(-6.0, 0.0)), Some(p(-5.0, 0.0)));
    assert_eq!(perpendicular(&circle, p(0.0, 0.0), p(1.0, 0.0)), None, "from the centre");
}

#[test]
fn grips_keep_the_kind_and_refuse_degenerate_results() {
    let rect = Shape::Rectangle { min: p(0.0, 0.0), max: p(40.0, 20.0) };
    assert_eq!(with_grip(&rect, 2, p(50.0, 30.0)).unwrap(), Shape::Rectangle { min: p(0.0, 0.0), max: p(50.0, 30.0) });
    assert_eq!(with_grip(&rect, 4, p(7.0, -5.0)).unwrap(), Shape::Rectangle { min: p(0.0, -5.0), max: p(40.0, 20.0) });
    assert_eq!(with_grip(&rect, 8, p(30.0, 10.0)).unwrap(), Shape::Rectangle { min: p(10.0, 0.0), max: p(50.0, 20.0) });
    assert!(with_grip(&rect, 4, p(0.0, 20.0)).is_err(), "an empty rectangle");
    assert!(with_grip(&rect, 2, p(-10.0, 30.0)).is_err(), "crossing would reassign corner identities");
    let circle = Shape::Circle { center: p(0.0, 0.0), radius: 5.0 };
    assert_eq!(with_grip(&circle, 1, p(8.0, 0.0)).unwrap(), Shape::Circle { center: p(0.0, 0.0), radius: 8.0 });
    assert!(with_grip(&circle, 1, p(0.0, 0.0)).is_err(), "zero radius");
    let arc = Shape::Arc { center: p(0.0, 0.0), radius: 5.0, start: 0.0, end: 90.0 };
    assert_eq!(
        with_grip(&arc, 2, p(-3.0, 0.0)).unwrap(),
        Shape::Arc { center: p(0.0, 0.0), radius: 5.0, start: 0.0, end: 180.0 }
    );
    let line = Shape::Line { a: p(0.0, 0.0), b: p(10.0, 0.0) };
    assert_eq!(with_grip(&line, 1, p(10.0, 5.0)).unwrap(), Shape::Line { a: p(0.0, 0.0), b: p(10.0, 5.0) });
    assert!(with_grip(&line, 9, p(0.0, 0.0)).is_err());
    let dim = Shape::Dimension(Dimension {
        kind: DimensionKind::Horizontal,
        a: p(0.0, 0.0),
        b: p(40.0, 0.0),
        c: None,
        offset: -8.0,
        text_height: 2.5,
        precision: 0,
        text: None,
        measures: None,
    });
    let Shape::Dimension(d) = with_grip(&dim, 2, p(20.0, 12.0)).unwrap() else { panic!() };
    assert_eq!(d.offset, 12.0);
}

#[test]
fn hit_testing_and_crossing_selection_follow_the_geometry() {
    let cad = Cad::default();
    let g = geometry(&cad, &Shape::Circle { center: p(0.0, 0.0), radius: 10.0 }, &Transform::IDENTITY);
    assert!(g.hit(p(10.5, 0.0), 1.0));
    assert!(!g.hit(p(0.0, 0.0), 1.0), "a circle is hit on its curve, not its inside");
    assert!(g.touches(p(9.0, -1.0), p(11.0, 1.0)));
    assert!(!g.touches(p(-2.0, -2.0), p(2.0, 2.0)), "a window inside the circle doesn't cross it");
    let text = Shape::Text { at: p(0.0, 0.0), height: 3.5, value: "Note".into(), rotation: 0.0, align: Align::Left };
    assert!(geometry(&cad, &text, &Transform::IDENTITY).hit(p(2.0, 1.0), 0.1), "inside a text");
}

#[test]
fn blocks_expand_without_hidden_items_and_within_the_budget() {
    let mut cad = Cad::default();
    let mut hidden = Layer::new(LayerId::from_u128(1), "Hidden");
    hidden.visible = false;
    cad.layers.insert(hidden.id, hidden.clone());
    let block = Block {
        id: crate::cad::BlockId::from_u128(2),
        name: "B".into(),
        description: String::new(),
        items: vec![
            Item { shape: Shape::Line { a: p(0.0, 0.0), b: p(10.0, 0.0) }, style: Style::default() },
            Item {
                shape: Shape::Line { a: p(0.0, 5.0), b: p(10.0, 5.0) },
                style: Style { layer: Some(hidden.id), ..Style::default() },
            },
        ],
        attributes: BTreeMap::new(),
    };
    cad.blocks.insert(block.id, block.clone());
    let insert =
        Shape::Insert { block: block.id, at: p(100.0, 0.0), rotation: 90.0, scale: 1.0, values: BTreeMap::new() };
    let g = geometry(&cad, &insert, &Transform::IDENTITY);
    assert_eq!(g.curves, vec![Curve::Segment { a: p(100.0, 0.0), b: p(100.0, 10.0) }]);
    assert_eq!(g.points[0], (KeyKind::Insertion, p(100.0, 0.0)));
    // A block of many items is cut short, never unbounded.
    let many = Block {
        id: crate::cad::BlockId::from_u128(3),
        items: (0..5_000)
            .map(|i| Item { shape: Shape::Line { a: p(0.0, i as f64), b: p(1.0, i as f64) }, style: Style::default() })
            .collect(),
        name: "Many".into(),
        ..block
    };
    cad.blocks.insert(many.id, many.clone());
    let g = geometry(
        &cad,
        &Shape::Insert { block: many.id, at: p(0.0, 0.0), rotation: 0.0, scale: 1.0, values: BTreeMap::new() },
        &Transform::IDENTITY,
    );
    assert!(g.truncated);
    assert!(g.curves.len() + g.points.len() + g.areas.len() <= BUDGET);
}

#[test]
fn dimensions_are_current_stale_follow_and_reconcile() {
    let cad = Cad::default();
    let page = crate::PageId::from_u128(1);
    let rect = Annotation {
        id: AnnotationId::from_u128(10),
        page,
        shape: Shape::Rectangle { min: p(0.0, 0.0), max: p(80.0, 50.0) },
        style: Style::default(),
        order: 0,
    };
    let d = Dimension {
        kind: DimensionKind::Horizontal,
        a: p(0.0, 0.0),
        b: p(80.0, 0.0),
        c: None,
        offset: -10.0,
        text_height: 2.5,
        precision: 0,
        text: None,
        measures: Some(rect.id),
    };
    assert_eq!(dimension_status(&cad, &d, Some(&rect)), DimensionStatus::Current);
    // The rectangle grows: the dimension's points are no longer its corners.
    let grown = Shape::Rectangle { min: p(0.0, 0.0), max: p(100.0, 50.0) };
    let changed = Annotation { shape: grown.clone(), ..rect.clone() };
    assert!(matches!(dimension_status(&cad, &d, Some(&changed)), DimensionStatus::Stale { .. }));
    // Following the grip edit carries the points along.
    let followed = follow(&cad, &d, &rect.shape, &grown, None).unwrap();
    assert_eq!((followed.a, followed.b), (p(0.0, 0.0), p(100.0, 0.0)));
    assert_eq!(dimension_status(&cad, &followed, Some(&changed)), DimensionStatus::Current);
    // A move takes it along as well.
    let t = Transform { offset: p(5.0, 5.0), rotation: 0.0, scale: 1.0 };
    let moved = follow(&cad, &d, &rect.shape, &rect.shape.transformed(&t).unwrap(), Some(&t)).unwrap();
    assert_eq!(moved.a, p(5.0, 5.0));
    // A projected dimension can't turn 45 degrees: it doesn't follow.
    let turn = Transform { offset: p(0.0, 0.0), rotation: 45.0, scale: 1.0 };
    assert!(follow(&cad, &d, &rect.shape, &rect.shape.transformed(&turn).unwrap(), Some(&turn)).is_none());
    // Reconciled to the nearest corners.
    let fitted = reconcile(&cad, &d, &changed).unwrap();
    assert_eq!((fitted.a, fitted.b), (p(0.0, 0.0), p(100.0, 0.0)));
    // A radius fitted to its circle.
    let circle = Annotation { shape: Shape::Circle { center: p(3.0, 4.0), radius: 6.0 }, ..rect.clone() };
    let r = Dimension { kind: DimensionKind::Radius, a: p(0.0, 0.0), b: p(5.0, 0.0), offset: 0.0, ..d.clone() };
    assert!(matches!(dimension_status(&cad, &r, Some(&circle)), DimensionStatus::Stale { .. }));
    let r = reconcile(&cad, &r, &circle).unwrap();
    assert_eq!((r.a, r.b), (p(3.0, 4.0), p(9.0, 4.0)));
    assert_eq!(dimension_status(&cad, &r, Some(&circle)), DimensionStatus::Current);
    // A free dimension is never stale.
    assert_eq!(dimension_status(&cad, &Dimension { measures: None, ..d }, None), DimensionStatus::Free);
}
