use super::*;
use crate::cad::Style;

fn item(shape: Shape) -> Item {
    Item { shape, style: Style::default() }
}

/// A motor protector: 45 × 90 mm body on a DIN rail, a round front, a 22.5 mm door cut-out.
pub(crate) fn protector() -> ComponentGeometry {
    ComponentGeometry {
        footprint: View {
            items: vec![item(Shape::Rectangle { min: Point::new(0.0, 0.0), max: Point::new(45.0, 90.0) })],
        },
        front: View { items: vec![item(Shape::Circle { center: Point::new(0.0, 0.0), radius: 15.0 })] },
        mounting: MountingGeometry { kind: Some(Mounting::DinRail35), rail_axis: Some(45.0), holes: Vec::new() },
        cutouts: vec![Shape::Circle { center: Point::new(0.0, 0.0), radius: 11.25 }],
        door_holes: vec![Drill { at: Point::new(0.0, 20.0), diameter: 3.2 }],
        clearance: Some(Envelope { min: Point::new(-5.0, -30.0), max: Point::new(50.0, 120.0) }),
        depth: Some(75.0),
        ..ComponentGeometry::default()
    }
}

#[test]
fn geometry_round_trips_canonically_and_maps_to_product_fields_explicitly() {
    let g = protector();
    let bytes = g.to_bytes().unwrap();
    assert_eq!(ComponentGeometry::from_bytes(&bytes).unwrap(), g);
    assert_eq!(ComponentGeometry::from_bytes(&bytes).unwrap().to_bytes().unwrap(), bytes, "canonical");
    let f = g.product_fields();
    assert_eq!((f.width, f.height, f.depth), (Some(45.0), Some(90.0), Some(75.0)));
    let c = f.clearances.unwrap();
    assert_eq!((c.left, c.right, c.bottom, c.top), (Some(5.0), Some(5.0), Some(30.0), Some(30.0)));
    let cut = f.cutout.unwrap();
    assert_eq!(cut.shape, CutoutShape::Round { diameter: 22.5 });
    assert_eq!((cut.holes[0].x, cut.holes[0].y), (0.0, 20.0));
    assert!(g.unresolved().is_empty(), "{:?}", g.unresolved());
}

#[test]
fn nothing_missing_is_invented_and_invalid_geometry_is_refused() {
    let empty = ComponentGeometry::default();
    let f = empty.product_fields();
    assert_eq!((f.width, f.height, f.clearances.is_none(), f.cutout.is_none()), (None, None, true, true));
    let missing = empty.unresolved();
    assert!(missing.iter().any(|m| m.contains("no footprint")) && missing.iter().any(|m| m.contains("clearance")));
    let mut g = protector();
    g.clearance = Some(Envelope { min: Point::new(1.0, 1.0), max: Point::new(40.0, 80.0) });
    assert!(g.validate().unwrap_err().contains("contain the footprint"));
    let mut g = protector();
    g.cutouts = vec![Shape::Line { a: Point::ZERO, b: Point::new(1.0, 0.0) }];
    assert!(g.validate().unwrap_err().contains("closed outline"));
    let mut g = protector();
    g.door_holes[0].diameter = 0.0;
    assert!(g.validate().is_err());
    let mut g = protector();
    g.mounting.holes.push(Drill { at: Point::new(f64::NAN, 0.0), diameter: 4.0 });
    assert!(g.validate().is_err());
    let mut g = protector();
    g.rotations = vec![45];
    assert!(g.validate().is_err());
    assert!(ComponentGeometry::from_bytes(br#"{"schema":"other/9"}"#).is_err());
    // A polygonal cut-out keeps the product field unchanged, with why.
    let mut g = protector();
    g.cutouts =
        vec![Shape::Polyline { points: vec![Point::ZERO, Point::new(10.0, 0.0), Point::new(5.0, 8.0)], closed: true }];
    let f = g.product_fields();
    assert!(f.cutout.is_none() && f.notes.iter().any(|n| n.contains("not a rectangle or circle")));
}
