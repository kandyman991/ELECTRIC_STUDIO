use super::*;
use crate::{Command, Page, PageId, Project};

fn page() -> (Project, PageId) {
    let mut p = Project::new("CAD");
    let page = PageId::from_u128(1);
    p.apply(Command::AddPage(Page { id: page, ..Page::new("1", 0) })).unwrap();
    (p, page)
}

fn note(page: PageId, n: u128, shape: Shape) -> Annotation {
    Annotation { id: AnnotationId::from_u128(n), page, shape, style: Style::default(), order: n as u64 }
}

/// Header bytes of a PNG of the given size (enough for the model's size check).
fn png_header(w: u32, h: u32) -> Vec<u8> {
    let mut b = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13];
    b.extend_from_slice(b"IHDR");
    b.extend_from_slice(&w.to_be_bytes());
    b.extend_from_slice(&h.to_be_bytes());
    b.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
    b
}

fn all_shapes(image: &str) -> Vec<Shape> {
    let p = Point::new;
    vec![
        Shape::Line { a: p(10.0, 10.0), b: p(50.0, 10.0) },
        Shape::Polyline { points: vec![p(0.0, 0.0), p(10.0, 0.0), p(10.0, 10.0)], closed: true },
        Shape::Arc { center: p(20.0, 20.0), radius: 5.0, start: 0.0, end: 90.0 },
        Shape::Circle { center: p(30.0, 30.0), radius: 2.5 },
        Shape::Rectangle { min: p(1.0, 2.0), max: p(41.0, 22.0) },
        Shape::Text { at: p(5.0, 5.0), height: 3.5, value: "Note".into(), rotation: 0.0, align: Align::Left },
        Shape::Hatch {
            boundary: vec![p(0.0, 0.0), p(10.0, 0.0), p(10.0, 5.0)],
            fill: Fill::Lines { angle: 45.0, spacing: 2.0 },
        },
        Shape::Image { min: p(100.0, 100.0), width: 40.0, height: 20.0, object: image.into(), pixels: [64, 32] },
        Shape::Dimension(Dimension {
            kind: DimensionKind::Horizontal,
            a: p(1.0, 2.0),
            b: p(41.0, 2.0),
            c: None,
            offset: -8.0,
            text_height: 2.5,
            precision: 1,
            text: None,
            measures: None,
        }),
    ]
}

#[test]
fn every_entity_is_validated_stored_and_undone_exactly() {
    let (mut p, page) = page();
    let png = png_header(64, 32);
    let object = crate::product::Object::new(png);
    let name = object.name();
    p.apply(Command::AddObjects([(name.clone(), object)].into())).unwrap();
    let before = p.clone();
    let mut undo = Vec::new();
    for (n, shape) in all_shapes(&name).into_iter().enumerate() {
        undo.push(p.apply(Command::AddAnnotation(Box::new(note(page, n as u128 + 1, shape)))).unwrap());
    }
    let after = p.clone();
    assert_eq!(p.annotations_on(page).len(), 9);
    assert!(p.referenced_objects().contains(&name), "images are in the object closure");
    // JSON round trip is lossless.
    let text = serde_json::to_string(&p.annotations).unwrap();
    assert_eq!(serde_json::from_str::<BTreeMap<AnnotationId, Annotation>>(&text).unwrap(), p.annotations);
    // Removing the image object while it is used is refused.
    assert!(p.apply(Command::RemoveObjects(vec![name.clone()])).is_err());
    for u in undo.into_iter().rev() {
        p.apply(u).unwrap();
    }
    assert_eq!(p, before);
    let mut redo = before.clone();
    redo.apply(Command::SetCad { cad: Box::new(after.cad.clone()), annotations: after.annotations.clone() }).unwrap();
    assert_eq!(redo, after);
}

#[test]
fn invalid_geometry_and_excessive_resources_are_refused() {
    let (mut p, page) = page();
    let p0 = Point::new;
    let bad = [
        Shape::Line { a: p0(f64::NAN, 0.0), b: p0(1.0, 1.0) },
        Shape::Line { a: p0(1.0e9, 0.0), b: p0(1.0, 1.0) },
        Shape::Polyline { points: vec![p0(0.0, 0.0)], closed: false },
        Shape::Polyline { points: vec![p0(0.0, 0.0); limits::POINTS + 1], closed: false },
        Shape::Circle { center: p0(0.0, 0.0), radius: 0.0 },
        Shape::Circle { center: p0(0.0, 0.0), radius: f64::INFINITY },
        Shape::Arc { center: p0(0.0, 0.0), radius: -1.0, start: 0.0, end: 90.0 },
        Shape::Rectangle { min: p0(5.0, 5.0), max: p0(5.0, 9.0) },
        Shape::Text { at: p0(0.0, 0.0), height: 0.0, value: "x".into(), rotation: 0.0, align: Align::Left },
        Shape::Text { at: p0(0.0, 0.0), height: 2.0, value: " ".into(), rotation: 0.0, align: Align::Left },
        Shape::Text {
            at: p0(0.0, 0.0),
            height: 2.0,
            value: "x".repeat(limits::TEXT + 1),
            rotation: 0.0,
            align: Align::Left,
        },
        Shape::Hatch { boundary: vec![p0(0.0, 0.0), p0(1.0, 1.0), p0(2.0, 2.0)], fill: Fill::Solid },
        Shape::Hatch {
            boundary: vec![p0(0.0, 0.0), p0(1.0, 0.0), p0(0.0, 1.0)],
            fill: Fill::Lines { angle: 0.0, spacing: 0.0 },
        },
        Shape::Image { min: p0(0.0, 0.0), width: 1.0, height: 1.0, object: "0".repeat(64), pixels: [1, 1] },
        Shape::Image { min: p0(0.0, 0.0), width: 1.0, height: 1.0, object: "../etc/passwd".into(), pixels: [1, 1] },
        Shape::Insert {
            block: BlockId::from_u128(9),
            at: p0(0.0, 0.0),
            rotation: 0.0,
            scale: 1.0,
            values: BTreeMap::new(),
        },
        Shape::Insert {
            block: BlockId::from_u128(9),
            at: p0(0.0, 0.0),
            rotation: 0.0,
            scale: 0.0,
            values: BTreeMap::new(),
        },
    ];
    let before = p.clone();
    for (n, shape) in bad.into_iter().enumerate() {
        let kind = shape.kind_name();
        assert!(p.apply(Command::AddAnnotation(Box::new(note(page, n as u128 + 1, shape)))).is_err(), "{n} {kind}");
    }
    // A missing page, an unknown layer and a dimension measuring nothing.
    let mut on_nothing = note(PageId::from_u128(77), 1, Shape::Line { a: p0(0.0, 0.0), b: p0(1.0, 0.0) });
    assert!(p.apply(Command::AddAnnotation(Box::new(on_nothing.clone()))).is_err());
    on_nothing.page = page;
    on_nothing.style.layer = Some(LayerId::from_u128(5));
    assert!(p.apply(Command::AddAnnotation(Box::new(on_nothing))).is_err());
    let mut dim = match &all_shapes(&"0".repeat(64))[8] {
        Shape::Dimension(d) => d.clone(),
        _ => unreachable!(),
    };
    dim.measures = Some(AnnotationId::from_u128(404));
    assert!(p.apply(Command::AddAnnotation(Box::new(note(page, 50, Shape::Dimension(dim))))).is_err());
    assert_eq!(p, before, "a refused edit changes nothing");
}

fn block(id: u128, name: &str, items: Vec<Shape>) -> Block {
    Block {
        id: BlockId::from_u128(id),
        name: name.into(),
        description: String::new(),
        items: items.into_iter().map(|shape| Item { shape, style: Style::default() }).collect(),
        attributes: BTreeMap::new(),
    }
}

fn insert(id: u128) -> Shape {
    Shape::Insert { block: BlockId::from_u128(id), at: Point::ZERO, rotation: 0.0, scale: 1.0, values: BTreeMap::new() }
}

#[test]
fn blocks_resolve_deterministically_and_refuse_cycles_depth_and_expansion() {
    let (mut p, page) = page();
    let line = Shape::Line { a: Point::new(0.0, 0.0), b: Point::new(10.0, 0.0) };
    let mut logo = block(1, "Logo", vec![line.clone(), Shape::Circle { center: Point::new(5.0, 5.0), radius: 2.0 }]);
    logo.attributes.insert(
        "COMPANY".into(),
        AttributeDef {
            at: Point::new(0.0, -4.0),
            height: 2.5,
            default: "Example".into(),
            prompt: "Company".into(),
            visible: true,
            align: Align::Left,
        },
    );
    p.apply(Command::PutCadBlock(Box::new(logo.clone()))).unwrap();
    // An insert with a value for an unknown attribute is refused; a known one is kept.
    let mut values = BTreeMap::from([("OTHER".to_owned(), "x".to_owned())]);
    let placed = |values: &BTreeMap<String, String>| Shape::Insert {
        block: logo.id,
        at: Point::new(100.0, 50.0),
        rotation: 90.0,
        scale: 2.0,
        values: values.clone(),
    };
    assert!(p.apply(Command::AddAnnotation(Box::new(note(page, 1, placed(&values))))).is_err());
    values = BTreeMap::from([("COMPANY".to_owned(), "ACME".to_owned())]);
    p.apply(Command::AddAnnotation(Box::new(note(page, 1, placed(&values))))).unwrap();
    // Bounds: the block turned a quarter and doubled, at (100, 50): the circle reaches
    // x = 86, the turned attribute text (4 characters, 2.5 high, doubled) y = 50 + 20 (line extends beyond text).
    let (lo, hi) = p.cad.bounds(&placed(&values), &Transform::IDENTITY).unwrap();
    assert!((lo.x - 86.0).abs() < 1e-9 && (hi.y - 70.0).abs() < 1e-9, "{lo:?} {hi:?}");
    assert!(p.apply(Command::RemoveCadBlock(logo.id)).is_err(), "an inserted block can't be removed");
    // Cycles: A inserts B; B inserting A is refused, so is a block inserting itself.
    p.apply(Command::PutCadBlock(Box::new(block(2, "A", vec![line.clone()])))).unwrap();
    p.apply(Command::PutCadBlock(Box::new(block(3, "B", vec![insert(2)])))).unwrap();
    assert!(
        p.apply(Command::PutCadBlock(Box::new(block(2, "A", vec![insert(3)]))))
            .unwrap_err()
            .to_string()
            .contains("cycle")
    );
    assert!(p.apply(Command::PutCadBlock(Box::new(block(4, "Self", vec![insert(4)])))).is_err());
    // Depth.
    p.apply(Command::PutCadBlock(Box::new(block(10, "D0", vec![line.clone()])))).unwrap();
    let mut refused = None;
    for d in 1..=limits::BLOCK_DEPTH as u128 {
        if let Err(e) =
            p.apply(Command::PutCadBlock(Box::new(block(10 + d, &format!("D{d}"), vec![insert(10 + d - 1)]))))
        {
            refused = Some(e.to_string());
            break;
        }
    }
    assert!(refused.unwrap().contains("deeply"));
    // Expansion: 100 inserts of a 100-insert block of 100 lines is 10^6 + ... : refused.
    p.apply(Command::PutCadBlock(Box::new(block(30, "L100", vec![line.clone(); 100])))).unwrap();
    p.apply(Command::PutCadBlock(Box::new(block(31, "L10k", (0..100).map(|_| insert(30)).collect())))).unwrap();
    let e =
        p.apply(Command::PutCadBlock(Box::new(block(32, "L1M", (0..101).map(|_| insert(31)).collect())))).unwrap_err();
    assert!(e.to_string().contains("too many primitives"), "{e}");
    assert_eq!(p.cad.expansion(BlockId::from_u128(31)).unwrap(), 10_000);
}

#[test]
fn layers_inherit_lock_and_order_deterministically() {
    let (mut p, page) = page();
    let mut low = Layer::new(LayerId::from_u128(1), "Notes");
    low.color = [200, 0, 0];
    low.line_style = LineStyle::Dashed;
    low.order = 10;
    let mut high = Layer::new(LayerId::from_u128(2), "Logo");
    high.order = 5;
    for l in [&low, &high] {
        p.apply(Command::PutCadLayer(Box::new(l.clone()))).unwrap();
    }
    assert!(
        p.apply(Command::PutCadLayer(Box::new(Layer::new(LayerId::from_u128(3), "notes")))).is_err(),
        "duplicate name"
    );
    assert!(p.apply(Command::PutCadLayer(Box::new(Layer::new(LayerId::from_u128(3), "WIRES")))).is_err(), "reserved");
    let mut bad = Layer::new(LayerId::from_u128(3), "X");
    bad.line_weight = 33;
    assert!(p.apply(Command::PutCadLayer(Box::new(bad))).is_err(), "not an ISO weight");
    let line = Shape::Line { a: Point::new(0.0, 0.0), b: Point::new(1.0, 0.0) };
    let mut on_low = note(page, 1, line.clone());
    on_low.style = Style { layer: Some(low.id), line_weight: Some(50), ..Style::default() };
    let mut on_high = note(page, 2, line.clone());
    on_high.style.layer = Some(high.id);
    p.apply(Command::AddAnnotation(Box::new(on_low.clone()))).unwrap();
    p.apply(Command::AddAnnotation(Box::new(on_high.clone()))).unwrap();
    let order: Vec<AnnotationId> = p.annotations_on(page).iter().map(|a| a.id).collect();
    assert_eq!(order, [on_high.id, on_low.id], "layer order first");
    let r = p.cad.resolve(&on_low.style);
    assert_eq!((r.color, r.line_style, r.line_weight), ([200, 0, 0], LineStyle::Dashed, 50));
    assert_eq!(p.cad.resolve(&Style::default()), DEFAULT_ATTRIBUTES);
    // Locking refuses edits on the layer, and an in-use layer can't be removed.
    let mut locked = low.clone();
    locked.locked = true;
    p.apply(Command::PutCadLayer(Box::new(locked))).unwrap();
    assert!(p.apply(Command::RemoveAnnotation(on_low.id)).is_err());
    let mut moved = on_low.clone();
    moved.shape = line.transformed(&Transform { offset: Point::new(5.0, 0.0), ..Transform::IDENTITY }).unwrap();
    assert!(p.apply(Command::UpdateAnnotation(Box::new(moved))).is_err());
    let mut onto = note(page, 3, line);
    onto.style.layer = Some(low.id);
    assert!(p.apply(Command::AddAnnotation(Box::new(onto))).is_err());
    assert!(p.apply(Command::RemoveCadLayer(high.id)).is_err());
}

#[test]
fn transforms_and_dimensions_are_exact() {
    let t = Transform { offset: Point::new(10.0, 0.0), rotation: 90.0, scale: 2.0 };
    let q = t.apply(Point::new(1.0, 0.0));
    assert!((q.x - 10.0).abs() < 1e-12 && (q.y - 2.0).abs() < 1e-12);
    let rect = Shape::Rectangle { min: Point::new(0.0, 0.0), max: Point::new(4.0, 2.0) };
    match rect.transformed(&t).unwrap() {
        Shape::Rectangle { min, max } => {
            assert!((min.x - 6.0).abs() < 1e-9 && (max.x - 10.0).abs() < 1e-9 && (max.y - 8.0).abs() < 1e-9);
        }
        s => panic!("{s:?}"),
    }
    assert!(matches!(
        rect.transformed(&Transform { rotation: 30.0, ..t }).unwrap(),
        Shape::Polyline { closed: true, .. }
    ));
    let image = Shape::Image { min: Point::ZERO, width: 1.0, height: 1.0, object: "a".repeat(64), pixels: [1, 1] };
    assert!(image.transformed(&t).is_err(), "images aren't rotated");
    let arc = Shape::Arc { center: Point::ZERO, radius: 10.0, start: 350.0, end: 10.0 };
    let cad = Cad::default();
    let (lo, hi) = cad.bounds(&arc, &Transform::IDENTITY).unwrap();
    assert!((hi.x - 10.0).abs() < 1e-9 && (lo.x - 10.0 * 10f64.to_radians().cos()).abs() < 1e-9, "{lo:?} {hi:?}");
    let dim = |kind, b: Point, c: Option<Point>| Dimension {
        kind,
        a: Point::ZERO,
        b,
        c,
        offset: 5.0,
        text_height: 2.5,
        precision: 2,
        text: None,
        measures: None,
    };
    assert_eq!(dim(DimensionKind::Horizontal, Point::new(30.0, 40.0), None).label(), "30,00");
    assert_eq!(dim(DimensionKind::Vertical, Point::new(30.0, 40.0), None).label(), "40,00");
    assert_eq!(dim(DimensionKind::Aligned, Point::new(30.0, 40.0), None).label(), "50,00");
    assert_eq!(dim(DimensionKind::Radius, Point::new(3.0, 4.0), None).label(), "R5,00");
    assert_eq!(dim(DimensionKind::Diameter, Point::new(3.0, 4.0), None).label(), "Ø10,00");
    assert_eq!(dim(DimensionKind::Angle, Point::new(1.0, 0.0), Some(Point::new(0.0, 1.0))).label(), "90,00°");
    let mut over = dim(DimensionKind::Aligned, Point::new(30.0, 40.0), None);
    over.text = Some("<> mm".into());
    assert_eq!(over.label(), "50,00 mm");
    // A horizontal dimension turned a quarter measures the same distance, vertically.
    let d = Shape::Dimension(dim(DimensionKind::Horizontal, Point::new(30.0, 40.0), None));
    match d.transformed(&Transform { rotation: 90.0, ..Transform::IDENTITY }).unwrap() {
        Shape::Dimension(d) => assert_eq!((d.kind, d.label()), (DimensionKind::Vertical, "30,00".into())),
        s => panic!("{s:?}"),
    }
}

#[test]
fn geometry_never_touches_connectivity() {
    let mut p = crate::sample::start_circuit().unwrap();
    let page = p.pages_in_order()[0].id;
    let netlist = p.netlist();
    let (devices, terminals, nodes, wires) =
        (p.devices.clone(), p.terminals.clone(), p.nodes.clone(), p.connections.clone());
    // A line and a block drawn exactly over every connection point.
    let points: Vec<Point> = p
        .functions_on(page)
        .flat_map(|f| {
            let sym = p.symbol(&f.symbol).unwrap().clone();
            sym.connection_points
                .iter()
                .map(|cp| p.connection_point(&crate::ConnectionRef::new(f.id, &cp.name)).unwrap().0)
                .collect::<Vec<_>>()
        })
        .collect();
    p.apply(Command::PutCadBlock(Box::new(block(1, "Mark", vec![Shape::Circle { center: Point::ZERO, radius: 1.0 }]))))
        .unwrap();
    for (n, at) in points.iter().enumerate() {
        let n = n as u128 * 2;
        p.apply(Command::AddAnnotation(Box::new(note(
            page,
            n + 1,
            Shape::Line { a: *at, b: Point::new(at.x + 20.0, at.y) },
        ))))
        .unwrap();
        let mark =
            Shape::Insert { block: BlockId::from_u128(1), at: *at, rotation: 0.0, scale: 1.0, values: BTreeMap::new() };
        p.apply(Command::AddAnnotation(Box::new(note(page, n + 2, mark)))).unwrap();
    }
    assert!(!points.is_empty());
    assert_eq!(p.netlist(), netlist);
    assert_eq!(
        (p.devices.clone(), p.terminals.clone(), p.nodes.clone(), p.connections.clone()),
        (devices, terminals, nodes, wires)
    );
    // And removing the page's geometry removes nothing electrical; a page with annotations
    // can't be removed with them.
    assert!(p.apply(Command::RemovePage(page)).is_err());
}

#[test]
fn shared_block_depth_and_attribute_removal_are_refused() {
    let (mut p, page) = page();
    let line = Shape::Line { a: Point::ZERO, b: Point::new(1.0, 0.0) };
    let mut leaf = block(100, "Leaf", vec![line.clone()]);
    leaf.attributes.insert(
        "TAG".into(),
        AttributeDef {
            at: Point::ZERO,
            height: 2.0,
            default: "default".into(),
            prompt: String::new(),
            visible: true,
            align: Align::Left,
        },
    );
    p.apply(Command::PutCadBlock(Box::new(leaf.clone()))).unwrap();
    let mut placed = insert(100);
    if let Shape::Insert { values, .. } = &mut placed {
        values.insert("TAG".into(), "retained".into());
    }
    p.apply(Command::AddAnnotation(Box::new(note(page, 101, placed.clone())))).unwrap();
    let before = p.clone();
    let mut removed = leaf.clone();
    removed.attributes.clear();
    assert!(p.apply(Command::PutCadBlock(Box::new(removed.clone()))).is_err());
    assert_eq!(p, before);
    p.apply(Command::RemoveAnnotation(AnnotationId::from_u128(101))).unwrap();
    p.apply(Command::PutCadBlock(Box::new(block(101, "Nested", vec![placed])))).unwrap();
    let before = p.clone();
    assert!(p.apply(Command::PutCadBlock(Box::new(removed))).is_err());
    assert_eq!(p, before);
    // A shallow reference caches the leaf before a deeper path reaches it.
    for i in 102..=107 {
        p.apply(Command::PutCadBlock(Box::new(block(i, &format!("Depth{i}"), vec![insert(i - 1)])))).unwrap();
    }
    let before = p.clone();
    assert!(p.apply(Command::PutCadBlock(Box::new(block(108, "Too deep", vec![insert(100), insert(107)])))).is_err());
    assert_eq!(p, before);
}

#[test]
fn projected_dimension_rotation_preserves_measurement_and_side_or_refuses() {
    let d = Shape::Dimension(Dimension {
        kind: DimensionKind::Horizontal,
        a: Point::ZERO,
        b: Point::new(30.0, 40.0),
        c: None,
        offset: 5.0,
        text_height: 2.5,
        precision: 2,
        text: None,
        measures: None,
    });
    assert!(d.transformed(&Transform { rotation: 30.0, ..Transform::IDENTITY }).is_err());
    let Shape::Dimension(turn) = d.transformed(&Transform { rotation: 90.0, ..Transform::IDENTITY }).unwrap() else {
        panic!("dimension")
    };
    assert_eq!(turn.kind, DimensionKind::Vertical);
    assert!((turn.measurement() - 30.0).abs() < 1e-9);
    assert_eq!(turn.offset, -5.0);
    let Shape::Dimension(turn) = d.transformed(&Transform { rotation: 180.0, ..Transform::IDENTITY }).unwrap() else {
        panic!("dimension")
    };
    assert_eq!(turn.offset, -5.0);
}

#[test]
fn dimensions_cannot_refer_to_themselves_other_dimensions_or_other_pages() {
    let (mut p, page) = page();
    let second = PageId::from_u128(2);
    p.apply(Command::AddPage(Page { id: second, ..Page::new("2", 1) })).unwrap();
    let line = note(page, 100, Shape::Line { a: Point::ZERO, b: Point::new(10.0, 0.0) });
    p.apply(Command::AddAnnotation(Box::new(line.clone()))).unwrap();
    let d = Dimension {
        kind: DimensionKind::Horizontal,
        a: Point::ZERO,
        b: Point::new(10.0, 0.0),
        c: None,
        offset: 2.0,
        text_height: 2.5,
        precision: 1,
        text: None,
        measures: Some(line.id),
    };
    let dim = note(page, 101, Shape::Dimension(d.clone()));
    p.apply(Command::AddAnnotation(Box::new(dim.clone()))).unwrap();
    let before = p.clone();
    let moved = Annotation { page: second, ..line };
    assert!(p.apply(Command::UpdateAnnotation(Box::new(moved))).is_err());
    let cross_page = note(second, 102, Shape::Dimension(d.clone()));
    assert!(p.apply(Command::AddAnnotation(Box::new(cross_page))).is_err());
    let nested = note(page, 103, Shape::Dimension(Dimension { measures: Some(dim.id), ..d.clone() }));
    assert!(p.apply(Command::AddAnnotation(Box::new(nested))).is_err());
    let self_ref = Annotation { shape: Shape::Dimension(Dimension { measures: Some(dim.id), ..d }), ..dim };
    assert!(p.apply(Command::UpdateAnnotation(Box::new(self_ref))).is_err());
    assert_eq!(p, before);
}
