use super::*;
use crate::sample::{K1_COIL, start_circuit, with_power};
use crate::{Command, Netlist};

fn coil(p: &Project) -> SymbolDef {
    let f = p.function(K1_COIL).unwrap();
    p.symbol(&f.symbol).unwrap().clone()
}

fn netlist(p: &Project) -> Netlist {
    p.netlist()
}

#[test]
fn graphics_map_to_shapes_and_back_exactly() {
    let graphics = vec![
        Graphic::Line { a: Point::new(0.0, 0.0), b: Point::new(5.0, 0.0) },
        Graphic::Dashed { a: Point::new(0.0, 1.0), b: Point::new(5.0, 1.0) },
        Graphic::Circle { center: Point::new(1.0, 1.0), radius: 2.0 },
        Graphic::Text { at: Point::new(0.0, 3.0), height: 2.5, value: "K".into() },
        Graphic::Arc { center: Point::ZERO, radius: 3.0, start: 0.0, end: 90.0 },
        Graphic::Polyline { points: vec![Point::ZERO, Point::new(1.0, 1.0), Point::new(2.0, 0.0)], closed: true },
        Graphic::Rectangle { min: Point::new(-5.0, -3.0), max: Point::new(5.0, 3.0) },
        Graphic::Filled { points: vec![Point::ZERO, Point::new(1.0, 0.0), Point::new(0.5, 1.0)] },
        Graphic::Field { at: Point::new(6.0, 0.0), height: 2.5, field: "tag".into() },
    ];
    for g in graphics {
        let (shape, dashed) = to_shape(&g);
        assert_eq!(from_shape(&shape, dashed).unwrap(), g);
    }
    // What a symbol can't hold is refused, never approximated.
    assert!(from_shape(&Shape::Circle { center: Point::ZERO, radius: 1.0 }, true).is_err());
    let turned =
        Shape::Text { at: Point::ZERO, height: 2.0, value: "x".into(), rotation: 90.0, align: crate::cad::Align::Left };
    assert!(from_shape(&turned, false).is_err());
    let unknown = Shape::Text {
        at: Point::ZERO,
        height: 2.0,
        value: "{colour}".into(),
        rotation: 0.0,
        align: crate::cad::Align::Left,
    };
    assert!(from_shape(&unknown, false).unwrap_err().contains("isn't a symbol field"));
}

#[test]
fn checks_find_incomplete_and_inconsistent_definitions() {
    let mut s = SymbolDef {
        id: crate::SymbolId::new("custom.relay"),
        description: String::new(),
        tag_prefix: String::new(),
        role: Role::Main,
        bridged: false,
        bridges: vec![vec!["A1".into(), "Z9".into()]],
        hide_tag: false,
        hide_point_labels: false,
        category: String::new(),
        graphics: vec![Graphic::Rectangle { min: Point::new(-5.0, -5.0), max: Point::new(5.0, 5.0) }],
        connection_points: vec![
            ConnectionPointDef { name: "A1".into(), at: Point::new(-5.0, 5.0), leaves: Direction::Up },
            ConnectionPointDef { name: "A1".into(), at: Point::new(5.0, 5.0), leaves: Direction::Up },
            ConnectionPointDef { name: "A2".into(), at: Point::new(0.0, 0.0), leaves: Direction::Down },
        ],
    };
    let issues = s.check();
    let errors: Vec<&str> = issues.iter().filter(|i| i.error).map(|i| i.message.as_str()).collect();
    assert!(errors.iter().any(|m| m.contains("two connection points are named `A1`")), "{errors:?}");
    assert!(errors.iter().any(|m| m.contains("`Z9`")), "{errors:?}");
    assert!(issues.iter().any(|i| !i.error && i.message.contains("`A2` isn't at the end of a line")));
    s.connection_points.remove(1);
    s.bridges.clear();
    s.tag_prefix = "-K".into();
    assert!(s.check().iter().all(|i| !i.error));
    // A new origin moves everything together.
    let moved = s.with_origin(Point::new(-5.0, -5.0));
    assert_eq!(moved.connection_points[0].at, Point::new(0.0, 10.0));
    assert_eq!(moved.graphics[0], Graphic::Rectangle { min: Point::ZERO, max: Point::new(10.0, 10.0) });
}

#[test]
fn graphical_changes_of_a_used_symbol_need_no_confirmation_and_keep_the_netlist() {
    let mut p = start_circuit().unwrap();
    let before = netlist(&p);
    let mut s = coil(&p);
    s.graphics.push(Graphic::Circle { center: Point::ZERO, radius: 1.0 });
    let i = impact(&p, &s, &BTreeMap::new());
    assert!(i.in_use && i.graphical_only && !i.consequential, "{i:?}");
    assert!(i.unresolved.is_empty());
    let undo = p.apply(Command::UpdateSymbol { symbol: s.clone(), remap: BTreeMap::new() }).unwrap();
    assert_eq!(netlist(&p), before);
    p.apply(undo).unwrap();
    assert_eq!(p, start_circuit().unwrap());
}

#[test]
fn moving_a_used_connection_point_is_previewed_and_applied_exactly_with_identities_kept() {
    let mut p = start_circuit().unwrap();
    let before = p.clone();
    let wired = netlist(&p);
    let mut s = coil(&p);
    let name = s.connection_points[0].name.clone();
    s.connection_points[0].at = Point::new(s.connection_points[0].at.x + 4.0, s.connection_points[0].at.y);
    let i = impact(&p, &s, &BTreeMap::new());
    assert!(i.consequential && !i.graphical_only);
    assert_eq!(i.moved, vec![name.clone()]);
    let d = i.drawings.iter().find(|d| d.function == K1_COIL).unwrap();
    assert_eq!(d.displaced.len(), 1);
    assert_eq!(d.displaced[0].to.x - d.displaced[0].from.x, 4.0);
    assert!(!d.mappings.is_empty() && !d.wires.is_empty(), "{d:?}");
    // Deterministic digest: the same preview twice is the same digest.
    assert_eq!(impact(&p, &s, &BTreeMap::new()).digest, i.digest);
    let terminals = p.functions[&K1_COIL].terminals.clone();
    let undo = p.apply(Command::UpdateSymbol { symbol: s, remap: BTreeMap::new() }).unwrap();
    assert_eq!(netlist(&p), wired, "a moved point keeps its wires and terminal");
    assert_eq!(p.functions[&K1_COIL].terminals, terminals);
    p.apply(undo).unwrap();
    assert_eq!(p, before);
}

#[test]
fn renaming_a_used_point_remaps_mappings_and_wires_and_undo_restores() {
    let mut p = start_circuit().unwrap();
    let before = p.clone();
    let wired = netlist(&p);
    let mut s = coil(&p);
    let old = s.connection_points[0].name.clone();
    s.connection_points[0].name = "X1".into();
    // Without a rename the removed point is still in use: refused.
    let i = impact(&p, &s, &BTreeMap::new());
    assert!(i.unresolved.iter().any(|u| u.contains("is removed but")), "{:?}", i.unresolved);
    assert!(p.apply(Command::UpdateSymbol { symbol: s.clone(), remap: BTreeMap::new() }).is_err());
    assert_eq!(p, before, "a refused change changes nothing");
    let remap = BTreeMap::from([(old.clone(), "X1".to_owned())]);
    let i = impact(&p, &s, &remap);
    assert!(i.unresolved.is_empty(), "{:?}", i.unresolved);
    assert_eq!(i.renamed, vec![(old.clone(), "X1".to_owned())]);
    let t = p.functions[&K1_COIL].terminals[&old];
    let undo = p.apply(Command::UpdateSymbol { symbol: s, remap }).unwrap();
    assert_eq!(p.functions[&K1_COIL].terminals["X1"], t, "same terminal identity under the new name");
    assert!(
        p.connections.values().any(|c| (c.from.function == K1_COIL && c.from.point == "X1")
            || (c.to.function == K1_COIL && c.to.point == "X1"))
    );
    assert_eq!(netlist(&p).nets.len(), wired.nets.len());
    p.apply(undo).unwrap();
    assert_eq!(p, before);
}

#[test]
fn ambiguous_colliding_and_semantic_changes_are_refused() {
    let p = with_power().unwrap();
    let mut s = coil(&p);
    let (a, b) = (s.connection_points[0].name.clone(), s.connection_points[1].name.clone());
    // Two points renamed onto one.
    s.connection_points[0].name = "X1".into();
    s.connection_points[1].name = "X2".into();
    let both = BTreeMap::from([(a.clone(), "X1".to_owned()), (b.clone(), "X1".to_owned())]);
    assert!(impact(&p, &s, &both).unresolved.iter().any(|u| u.contains("ambiguous")));
    // A rename onto a point that is still there under its own name.
    let s2 = coil(&p);
    let onto = BTreeMap::from([(a.clone(), b.clone())]);
    assert!(!impact(&p, &s2, &onto).unresolved.is_empty());
    // A role change of a symbol in use.
    let mut s3 = coil(&p);
    s3.role = Role::Single;
    assert!(impact(&p, &s3, &BTreeMap::new()).unresolved.iter().any(|u| u.contains("role changes")));
    // Internal bridges of a symbol in use.
    let mut s4 = coil(&p);
    s4.bridges = vec![vec![a, b]];
    assert!(impact(&p, &s4, &BTreeMap::new()).unresolved.iter().any(|u| u.contains("bridges")));
}

#[test]
fn every_built_in_symbol_passes_the_editor_checks() {
    for def in crate::library::iec() {
        let errors: Vec<_> = def.check().into_iter().filter(|i| i.error).collect();
        assert!(errors.is_empty(), "{}: {errors:?}", def.id.0);
    }
}
