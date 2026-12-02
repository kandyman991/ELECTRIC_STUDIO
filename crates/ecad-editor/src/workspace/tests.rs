use super::*;
use ecad_model::conveyor::conveyor;

fn draw(ws: &mut Workspace, page: PageId, layer: LayerId, shape: Shape) {
    let order = crate::cad::edit::next_order(ws.editor.project(), page);
    let style = Style { layer: Some(layer), ..Style::default() };
    ws.editor.run("draw", vec![annotation(page, shape, style, order)]).unwrap();
}

#[test]
fn every_symbol_of_the_reference_project_round_trips_through_the_workspace_exactly() {
    let p = conveyor().unwrap();
    assert!(!p.symbols.is_empty());
    for def in p.symbols.values() {
        let ws = Workspace::from_symbol(def, false).unwrap();
        assert_eq!(&ws.to_symbol().unwrap(), def, "{}", def.id.0);
        assert!(!ws.changed());
    }
}

#[test]
fn a_black_box_symbol_is_drawn_with_points_fields_and_a_chosen_origin() {
    let p = conveyor().unwrap();
    let mut ws = Workspace::symbol(&p, "SAFETY-RELAY", true).unwrap();
    assert!(Workspace::symbol(&p, p.symbols.keys().next().unwrap().0.as_str(), true).is_err(), "exists");
    let page = ws.editor.page();
    draw(&mut ws, page, GRAPHICS, Shape::Rectangle { min: Point::new(10.0, 10.0), max: Point::new(40.0, 50.0) });
    draw(
        &mut ws,
        page,
        FIELDS,
        Shape::Text {
            at: Point::new(42.0, 48.0),
            value: "{tag}".into(),
            height: 2.5,
            rotation: 0.0,
            align: ecad_model::cad::Align::Left,
        },
    );
    for (i, name) in ["A1", "A2", "13", "14"].iter().enumerate() {
        let x = 15.0 + 7.0 * i as f64;
        let (y, d) = if i % 2 == 0 { (50.0, Direction::Up) } else { (10.0, Direction::Down) };
        ws.add_point(name, Point::new(x, y), d).unwrap();
    }
    ws.set_origin(Point::new(10.0, 10.0)).unwrap();
    let meta = ws.symbol.as_mut().unwrap();
    meta.tag_prefix = "K".into();
    meta.description = "Safety relay (black box)".into();
    let def = ws.to_symbol().unwrap();
    assert_eq!(def.connection_points.len(), 4);
    assert_eq!(def.connection_points[1].at, Point::new(12.0, 0.0));
    assert_eq!(def.connection_points[1].leaves, Direction::Down);
    assert!(matches!(def.graphics[0], Graphic::Rectangle { min, .. } if min == Point::ZERO));
    assert!(matches!(&def.graphics[1], Graphic::Field { field, .. } if field == "tag"));
    assert!(def.check().iter().all(|i| !i.error), "{:?}", def.check());
    // Undo in the workspace is exact.
    let before = ws.to_symbol().unwrap();
    ws.editor.undo().unwrap();
    ws.editor.redo().unwrap();
    assert_eq!(ws.to_symbol().unwrap(), before);
}

#[test]
fn what_a_symbol_cannot_hold_is_refused_not_dropped() {
    let p = conveyor().unwrap();
    let mut ws = Workspace::symbol(&p, "X", true).unwrap();
    let page = ws.editor.page();
    ws.add_point("1", Point::ZERO, Direction::Left).unwrap();
    let id = *ws
        .editor
        .project()
        .annotations
        .keys()
        .find(
            |k| matches!(ws.editor.project().annotations[k].shape, Shape::Insert { block, .. } if block == POINT_BLOCK),
        )
        .unwrap();
    let mut a = ws.editor.project().annotations[&id].clone();
    if let Shape::Insert { rotation, .. } = &mut a.shape {
        *rotation = 45.0;
    }
    ws.editor.run("turn", vec![Command::UpdateAnnotation(Box::new(a))]).unwrap();
    assert!(ws.to_symbol().unwrap_err().contains("quarter turns"));
    ws.editor.undo().unwrap();
    draw(
        &mut ws,
        page,
        GRAPHICS,
        Shape::Text {
            at: Point::ZERO,
            value: "x".into(),
            height: 2.5,
            rotation: 30.0,
            align: ecad_model::cad::Align::Left,
        },
    );
    assert!(ws.to_symbol().is_err());
}

#[test]
fn component_geometry_keeps_its_roles_apart_and_round_trips() {
    let p = conveyor().unwrap();
    let product = *p.parts.keys().next().unwrap();
    let mut ws = Workspace::component(&p, product).unwrap();
    assert!(ws.to_component().unwrap().footprint.items.is_empty(), "nothing invented");
    draw(&mut ws, FOOTPRINT_PAGE, BODY, Shape::Rectangle { min: Point::new(0.0, 0.0), max: Point::new(45.0, 90.0) });
    draw(&mut ws, FOOTPRINT_PAGE, MOUNTING, Shape::Line { a: Point::new(-5.0, 45.0), b: Point::new(50.0, 45.0) });
    draw(&mut ws, FOOTPRINT_PAGE, DRILLING, Shape::Circle { center: Point::new(5.0, 5.0), radius: 2.0 });
    draw(
        &mut ws,
        FOOTPRINT_PAGE,
        CLEARANCE,
        Shape::Rectangle { min: Point::new(-5.0, -30.0), max: Point::new(50.0, 120.0) },
    );
    draw(&mut ws, FRONT_PAGE, FRONT, Shape::Circle { center: Point::ZERO, radius: 15.0 });
    draw(&mut ws, FRONT_PAGE, CUTOUT, Shape::Circle { center: Point::ZERO, radius: 11.25 });
    draw(&mut ws, FRONT_PAGE, DOOR_DRILLING, Shape::Circle { center: Point::new(0.0, 20.0), radius: 1.6 });
    let meta = ws.component.as_mut().unwrap();
    meta.depth = Some(75.0);
    meta.mounting = Some(ecad_model::product::Mounting::DinRail35);
    let g = ws.to_component().unwrap();
    assert_eq!(g.mounting.rail_axis, Some(45.0));
    assert_eq!(g.mounting.holes, vec![Drill { at: Point::new(5.0, 5.0), diameter: 4.0 }]);
    assert_eq!(g.clearance, Some(Envelope { min: Point::new(-5.0, -30.0), max: Point::new(50.0, 120.0) }));
    assert_eq!((g.footprint.items.len(), g.front.items.len(), g.cutouts.len(), g.door_holes.len()), (1, 1, 1, 1));
    assert!(g.unresolved().is_empty(), "{:?}", g.unresolved());

    // Reopened from the stored geometry it reads back the same.
    let mut q = p.clone();
    let bytes = g.to_bytes().unwrap();
    let object = ecad_model::product::Object::new(bytes.clone());
    let mut part = q.parts[&product].clone();
    part.assets.push(ecad_model::product::Asset {
        role: ecad_model::component::ROLE.into(),
        name: "geometry.json".into(),
        sha256: object.name(),
        size: bytes.len() as u64,
    });
    q.objects.insert(object.name(), object);
    q.parts.insert(product, part);
    assert_eq!(Workspace::component(&q, product).unwrap().to_component().unwrap(), g);

    // A role given the wrong kind of shape is refused, not reinterpreted.
    draw(&mut ws, FOOTPRINT_PAGE, DRILLING, Shape::Rectangle { min: Point::ZERO, max: Point::new(1.0, 1.0) });
    draw(&mut ws, FOOTPRINT_PAGE, CLEARANCE, Shape::Rectangle { min: Point::ZERO, max: Point::new(1.0, 1.0) });
    let e = ws.to_component().unwrap_err();
    assert!(e.contains("only circles") && e.contains("more than one rectangle"), "{e}");
}

#[test]
fn imports_need_known_units_and_land_as_one_undoable_step_on_mapped_layers() {
    let p = conveyor().unwrap();
    let mut ws = Workspace::symbol(&p, "IMPORTED", true).unwrap();
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="10mm" viewBox="0 0 20 10">
        <g id="Body"><rect x="1" y="1" width="18" height="8"/></g><line x1="0" y1="5" x2="1" y2="5"/></svg>"#;
    let unknown = ecad_view::import::import(
        br#"<svg xmlns="http://www.w3.org/2000/svg"><line x1="0" y1="0" x2="5" y2="0"/></svg>"#,
        "u.svg",
        None,
    )
    .unwrap();
    assert!(ws.import(&unknown, &BTreeMap::new()).unwrap_err().contains("units are unknown"));
    let imported = ecad_view::import::import(svg, "r.svg", None).unwrap();
    assert!(imported.report.units_known);
    let layers: BTreeMap<String, LayerId> = imported.items.iter().map(|i| (i.layer.clone(), GRAPHICS)).collect();
    let before = ws.editor.project().clone();
    let n = ws.import(&imported, &layers).unwrap();
    assert!(n >= 2);
    let def = ws.to_symbol().unwrap();
    assert_eq!(def.graphics.len(), n);
    ws.editor.undo().unwrap();
    assert_eq!(ws.editor.project(), &before, "one exact undo step");
}
