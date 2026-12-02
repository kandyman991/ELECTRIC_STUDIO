use super::*;

const PROTECTOR: &[u8] = include_bytes!("../../../../tests/fixtures/c2/motor-protector.dxf");
const UNITLESS: &[u8] = include_bytes!("../../../../tests/fixtures/c2/unitless.dxf");
const LOOP: &[u8] = include_bytes!("../../../../tests/fixtures/c2/block-loop.dxf");
const RELAY: &[u8] = include_bytes!("../../../../tests/fixtures/c2/safety-relay.svg");
const MALICIOUS: &[u8] = include_bytes!("../../../../tests/fixtures/c2/malicious.svg");
const BOMB: &[u8] = include_bytes!("../../../../tests/fixtures/c2/entity-bomb.svg");
const PIXELS: &[u8] = include_bytes!("../../../../tests/fixtures/c2/pixels.svg");

fn p(x: f64, y: f64) -> Point {
    Point::new(x, y)
}

fn near(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() < 1e-9 && (a.y - b.y).abs() < 1e-9
}

#[test]
fn a_dxf_maps_exactly_and_reports_what_it_leaves_out() {
    let i = import(PROTECTOR, "motor-protector.dxf", None).unwrap();
    let r = &i.report;
    assert_eq!((r.format.as_str(), r.units.as_str(), r.units_known, r.mm_per_unit), ("dxf", "mm", true, 1.0));
    assert_eq!(r.sha256.len(), 64);
    assert_eq!(r.unsupported.get("Spline"), Some(&1), "{:?}", r.unsupported);
    assert_eq!(r.unsupported.get("Ellipse"), Some(&1), "a true ellipse is never approximated");
    assert!(r.lossy.iter().any(|l| l.contains("arc segments")));
    // The body, exactly.
    assert!(i.items.iter().any(|it| it.layer == "BODY"
        && it.shape
            == Shape::Polyline { points: vec![p(0.0, 0.0), p(45.0, 0.0), p(45.0, 90.0), p(0.0, 90.0)], closed: true }));
    assert!(i.items.iter().any(|it| it.shape == Shape::Circle { center: p(22.5, 55.0), radius: 15.0 }));
    assert!(i.items.iter().any(|it| matches!(it.shape, Shape::Arc { start, end, .. } if (start - 30.0).abs() < 1e-9 && (end - 150.0).abs() < 1e-9)));
    // The bulge (1.0: a half circle from (35, 20) to (35, 30)) is an exact arc.
    assert!(i.items.iter().any(|it| matches!(it.shape, Shape::Arc { center, radius, .. } if near(center, p(35.0, 25.0)) && (radius - 5.0).abs() < 1e-9)));
    // Drilling holes from block references, one turned 90° about its insertion point.
    let holes: Vec<Point> = i
        .items
        .iter()
        .filter_map(|it| match it.shape {
            Shape::Circle { center, radius } if (radius - 2.1).abs() < 1e-9 => Some(center),
            _ => None,
        })
        .collect();
    assert!(holes.iter().any(|h| near(*h, p(22.5, 5.0))) && holes.iter().any(|h| near(*h, p(22.5, 85.0))), "{holes:?}");
    assert!(
        i.items
            .iter()
            .any(|it| matches!(&it.shape, Shape::Line { a, b } if near(*a, p(22.5, 82.0)) && near(*b, p(22.5, 88.0)))),
        "the turned reference's line is vertical"
    );
    assert!(i.items.iter().any(|it| matches!(&it.shape, Shape::Text { value, .. } if value == "MP-25")));
    assert_eq!(r.layers.get("DRILL"), Some(&4));
    let (lo, hi) = r.bounds.unwrap();
    assert!(near(lo, p(0.0, 0.0)) && near(hi, p(45.0, 90.0)), "{lo:?} {hi:?}");
}

#[test]
fn units_are_never_guessed() {
    let i = import(UNITLESS, "unitless.dxf", None).unwrap();
    assert!(!i.report.units_known && i.report.units == "unitless");
    let scaled = import(UNITLESS, "unitless.dxf", Some(2.0)).unwrap();
    assert!(scaled.report.units_known);
    assert!(scaled.items.iter().any(|it| it.shape == Shape::Line { a: p(0.0, 0.0), b: p(20.0, 0.0) }));
    // An SVG in pixels is read at 96 px per inch, and its units stay unknown until scaled.
    let px = import(PIXELS, "pixels.svg", None).unwrap();
    assert!(!px.report.units_known && px.report.units.starts_with("px"), "{:?}", px.report);
    let (lo, hi) = px.report.bounds.unwrap();
    assert!((hi.x - lo.x - 100.0 * 25.4 / 96.0).abs() < 1e-6, "not 100 mm: {}", hi.x - lo.x);
}

#[test]
fn an_svg_in_millimetres_keeps_its_geometry_through_nested_transforms() {
    let i = import(RELAY, "safety-relay.svg", None).unwrap();
    assert!(i.report.units_known && i.report.units == "mm");
    let (lo, hi) = i.report.bounds.unwrap();
    assert!((hi.x - lo.x - 40.0).abs() < 1e-6 && (hi.y - lo.y - 50.0).abs() < 1e-6, "{lo:?} {hi:?}");
    assert!(i.items.iter().any(|it| matches!(it.shape, Shape::Circle { radius, .. } if (radius - 3.0).abs() < 1e-9)));
    assert!(i.report.disabled.is_empty() && i.report.lossy.is_empty(), "{:?}", i.report);
}

#[test]
fn a_hostile_svg_is_disabled_and_reported_and_its_geometry_kept() {
    let i = import(MALICIOUS, "malicious.svg", None).unwrap();
    let r = &i.report;
    let has = |list: &[String], s: &str| list.iter().any(|x| x.contains(s));
    assert!(has(&r.disabled, "scripts"), "{:?}", r.disabled);
    assert!(has(&r.disabled, "event handlers"));
    assert!(has(&r.disabled, "external images"));
    assert!(has(&r.disabled, "`file:` references"));
    assert!(has(&r.disabled, "external resources"));
    assert!(has(&r.lossy, "gradient"), "{:?}", r.lossy);
    assert!(has(&r.lossy, "text on a path"));
    assert!(has(&r.lossy, "PLAIN"), "the plain text is listed to re-enter");
    // The safe rectangles are imported.
    assert!(i.items.len() >= 2, "{:?}", i.items);
}

#[test]
fn hostile_and_malformed_files_are_refused_with_bounded_work() {
    assert!(import(BOMB, "bomb.svg", None).unwrap_err().contains("entity"));
    assert!(import(LOOP, "loop.dxf", None).unwrap_err().contains("loop"));
    assert!(import(b"AC1032\0\0binary", "x.dwg", None).is_err());
    assert!(import(b"AC1015 not really", "x.dwg", None).unwrap_err().contains("DWG"));
    assert!(import(b"<svg><g>", "broken.svg", None).is_err());
    assert!(import(b"\xff\xfe<svg/>", "utf16.svg", None).is_err());
    assert!(import(&vec![b' '; MAX_FILE + 1], "big.dxf", None).unwrap_err().contains("MB"));
    assert!(import(PROTECTOR, "x.dxf", Some(-1.0)).is_err());
    // Deep nesting and too many elements.
    let deep = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1mm\" height=\"1mm\">{}{}</svg>",
        "<g>".repeat(MAX_NESTING + 2),
        "</g>".repeat(MAX_NESTING + 2)
    );
    assert!(import(deep.as_bytes(), "deep.svg", None).unwrap_err().contains("nested"));
    let many = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1mm\" height=\"1mm\">{}</svg>",
        "<line x1=\"0\" y1=\"0\" x2=\"1\" y2=\"1\"/>".repeat(MAX_ELEMENTS + 1)
    );
    assert!(import(many.as_bytes(), "many.svg", None).is_err());
    // A malformed DXF: refused, or read leniently with nothing imported and a warning.
    match import(b"0\nSECTION\n2\nENTITIES\n0\nLINE\n10\nnot-a-number", "bad.dxf", None) {
        Err(_) => {}
        Ok(i) => assert!(i.items.is_empty() && !i.report.warnings.is_empty(), "{:?}", i.report),
    }
}

#[test]
fn the_same_file_imports_the_same_way() {
    let a = import(PROTECTOR, "motor-protector.dxf", None).unwrap();
    let b = import(PROTECTOR, "motor-protector.dxf", None).unwrap();
    assert_eq!(serde_json::to_vec(&a).unwrap(), serde_json::to_vec(&b).unwrap());
}

#[test]
fn svg_rejects_even_a_plain_doctype() {
    let svg = br#"<!DOCTYPE svg><svg xmlns="http://www.w3.org/2000/svg" width="10mm" height="10mm"/>"#;
    let err = import(svg, "plain-doctype.svg", None).unwrap_err();
    assert!(err.to_lowercase().contains("dtd"), "{err}");
}
