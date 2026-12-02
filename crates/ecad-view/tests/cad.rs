//! C0: native CAD geometry through the adapter: the CADCraft drawing, DXF, DWG, PDF and SVG
//! keep physical dimensions, transformations, layers, text, blocks, attributes, hatching and
//! images; what an output can't carry is reported, never silently dropped.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test-only file

use cadcraft_doc::{EntityKind, Space};
use ecad_model::cad::{AnnotationId, Shape, Transform};
use ecad_model::sample::{CAD_HIDDEN, LOGO_INSERT, PAGE_1, with_cad};
use ecad_model::{Command, Point};

fn kinds(d: &cadcraft_doc::Drawing, layer: &str) -> Vec<&'static str> {
    let mut v: Vec<&'static str> =
        d.model.iter().filter(|e| e.common.layer == layer).map(|e| e.kind.type_name()).collect();
    v.sort_unstable();
    v
}

#[test]
fn every_entity_maps_onto_its_layer_with_attributes_and_blocks() {
    let p = with_cad().unwrap();
    let d = ecad_view::page_drawing(&p, PAGE_1).unwrap();
    let notes = kinds(&d, "Notes");
    for k in ["Arc", "Circle", "Dimension", "Hatch", "Polyline", "Text"] {
        assert!(notes.contains(&k), "{k} on Notes: {notes:?}");
    }
    let layer = d.layers.iter().find(|l| l.name == "Notes").unwrap();
    assert_eq!(layer.linetype, "DASHED");
    assert!(d.layers.iter().find(|l| l.name == "Construction").is_some_and(|l| !l.on), "hidden layer kept, off");
    // The logo: a block with its frame, image and attribute definitions; the insert carries
    // the instance value and the default for the other attribute.
    let block = &d.blocks["CAD_Company_logo"];
    let block_kinds: Vec<&str> = block.entities.iter().map(|e| e.kind.type_name()).collect();
    for k in ["Polyline", "Raster Image", "Attribute Definition"] {
        assert!(block_kinds.contains(&k), "{k}: {block_kinds:?}");
    }
    let insert = d
        .model
        .iter()
        .find_map(|e| match &e.kind {
            EntityKind::Insert(i) if i.block == "CAD_Company_logo" => Some(i),
            _ => None,
        })
        .unwrap();
    let values: Vec<(String, String)> = insert.attribs.iter().map(|a| (a.tag.clone(), a.text.value.clone())).collect();
    assert_eq!(values, [("COMPANY".into(), "Example".into()), ("DRAWN".into(), "Engineer".into())]);
    assert!(
        d.rasters.get(&ecad_view::cad::image_path(&p.objects.keys().next().unwrap().clone())).is_some(),
        "pixels loaded"
    );
    // The dimension prints the model's measurement.
    let dims: Vec<String> = d
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Dimension(x) => Some(x.text.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(dims, ["80", "R8"]);
}

#[test]
fn dxf_and_dwg_keep_layers_blocks_attributes_dimensions_and_image_references() {
    let p = with_cad().unwrap();
    let dxf = ecad_view::page_dxf(&p, PAGE_1).unwrap();
    let back = cadcraft_io::read_dxf(dxf.as_bytes()).unwrap();
    let dwg = ecad_view::page_dwg(&p, PAGE_1).unwrap();
    let back_dwg = cadcraft_io::read(&dwg, "page.dwg").unwrap();
    for (what, d) in [("DXF", &back), ("DWG", &back_dwg)] {
        let notes = d.layers.iter().find(|l| l.name == "Notes").unwrap_or_else(|| panic!("{what}: Notes"));
        assert_eq!(notes.color, cadcraft_doc::color::Color::True(cadcraft_doc::color::Rgb(200, 30, 30)), "{what}");
        assert!(d.layers.iter().any(|l| l.name == "Construction" && !l.on), "{what}: hidden layer");
        let values: Vec<String> = d
            .model
            .iter()
            .filter_map(|e| match &e.kind {
                EntityKind::Insert(i) if i.block.starts_with("CAD_") => {
                    Some(i.attribs.iter().map(|a| format!("{}={}", a.tag, a.text.value)).collect::<Vec<_>>().join(" "))
                }
                _ => None,
            })
            .collect();
        assert_eq!(values, ["COMPANY=Example DRAWN=Engineer"], "{what}");
        // The rectangle's corners, in millimetres, exactly.
        let corners = d.model.iter().find_map(|e| match &e.kind {
            EntityKind::LwPolyline(l) if e.common.layer == "Notes" && l.closed && l.vertices.len() == 4 => {
                Some(l.vertices.iter().map(|v| (v.p.x, v.p.y)).collect::<Vec<_>>())
            }
            _ => None,
        });
        let o = p.sheet.origin;
        let want: Vec<(f64, f64)> = [(250.0, 150.0), (330.0, 150.0), (330.0, 200.0), (250.0, 200.0)]
            .iter()
            .map(|(x, y)| (o.x + x, o.y + y))
            .collect();
        assert_eq!(corners.unwrap(), want, "{what}");
        assert!(
            d.model.iter().any(
                |e| matches!(&e.kind, EntityKind::Dimension(x) if (x.measurement - 80.0).abs() < 1e-9 || x.text == "80")
            ),
            "{what}: dimension"
        );
        let images: Vec<String> = d
            .blocks
            .values()
            .flat_map(|b| b.entities.iter())
            .filter_map(|e| match &e.kind {
                EntityKind::Image(i) => Some(i.path.clone()),
                _ => None,
            })
            .collect();
        assert!(images.iter().all(|i| i.starts_with("images/") && i.ends_with(".png")), "{what}: {images:?}");
        assert_eq!(images.len(), 1, "{what}");
    }
}

/// Polyline vertex lists of an SVG, as numbers.
fn svg_polylines(svg: &str) -> Vec<Vec<(f64, f64)>> {
    svg.split("<polyline")
        .skip(1)
        .filter_map(|s| {
            let pts = s.split("points=\"").nth(1)?.split('"').next()?;
            Some(
                pts.split_whitespace()
                    .filter_map(|xy| {
                        let (x, y) = xy.split_once(',')?;
                        Some((x.parse().ok()?, y.parse().ok()?))
                    })
                    .collect(),
            )
        })
        .collect()
}

#[test]
fn svg_is_physical_size_keeps_coordinates_and_embeds_images() {
    let p = with_cad().unwrap();
    let svg = ecad_view::page_svg(&p, PAGE_1).unwrap();
    assert!(svg.contains("width=\"420mm\"") && svg.contains("height=\"297mm\""), "{}", &svg[..300]);
    assert!(svg.contains("viewBox=\"0 0 420"), "{}", &svg[..300]);
    // The plain line from (250, 140) to (330, 140): y down from the top of the 297 mm sheet.
    let lines = svg_polylines(&svg);
    assert!(
        lines.iter().any(|l| l.len() == 2
            && (l[0].0 - 250.0).abs() < 1e-6
            && (l[0].1 - 157.0).abs() < 1e-6
            && (l[1].0 - 330.0).abs() < 1e-6),
        "the line at its place"
    );
    // The image is embedded, never linked; no script, no external reference.
    assert_eq!(svg.matches("data:image/png;base64,").count(), 1);
    for forbidden in ["<script", "http://", "https://", "file:", "xlink:href=\"images/"] {
        assert!(!svg.replace("http://www.w3.org", "").contains(forbidden), "{forbidden}");
    }
    // Hidden layers aren't drawn: the construction line from (20, 20) to (400, 280).
    assert!(!lines.iter().any(|l| l.len() == 2 && (l[0].0 - 20.0).abs() < 1e-6 && (l[0].1 - 277.0).abs() < 1e-6));
    assert_eq!(ecad_view::page_svg(&p, PAGE_1).unwrap(), svg, "deterministic");
}

#[test]
fn the_pdf_keeps_physical_coordinates_and_reports_its_image_limitation() {
    use cadcraft_io::pdf_read::{PdfImportOptions, read};
    let p = with_cad().unwrap();
    let pdf = ecad_view::project_pdf(&p).unwrap();
    let (d, _) = read(&pdf, &PdfImportOptions { page: 1, ..PdfImportOptions::default() }).unwrap();
    let b = d.extents(&Space::Model);
    let size = b.max - b.min;
    assert!((size.x - 420.0).abs() < 1.0 && (size.y - 297.0).abs() < 1.0);
    // The line 250..330 at y = 140: 80 mm long on paper.
    let has = d.model.iter().any(|e| match &e.kind {
        EntityKind::Line(l) => {
            ((l.b.x - l.a.x).abs() - 80.0).abs() < 0.05
                && (l.a.y - l.b.y).abs() < 0.05
                && ((l.a.y - b.min.y) - 140.0).abs() < 0.1
        }
        EntityKind::LwPolyline(l) => {
            l.vertices.len() == 2
                && ((l.vertices[1].p.x - l.vertices[0].p.x).abs() - 80.0).abs() < 0.05
                && ((l.vertices[0].p.y - b.min.y) - 140.0).abs() < 0.1
        }
        _ => false,
    });
    assert!(has, "an 80 mm line at y 140 mm on the page");
    let notes = ecad_view::export_notes(&p, ecad_view::Formats::ALL).unwrap();
    assert!(notes.iter().any(|n| n.contains("drawn as their frame in drawings.pdf")), "{notes:?}");
    assert!(notes.iter().any(|n| n.contains("images/<sha256>.png")), "{notes:?}");
    let files = ecad_view::drawing_files(&p, ecad_view::Formats::ALL).unwrap();
    let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&"export-report.txt") && names.iter().any(|n| n.starts_with("images/")), "{names:?}");
    // A project without CAD geometry reports nothing and writes no extra files.
    let plain = ecad_model::sample::start_circuit().unwrap();
    assert!(ecad_view::export_notes(&plain, ecad_view::Formats::ALL).unwrap().is_empty());
}

#[test]
fn moved_turned_and_scaled_blocks_render_where_the_model_puts_them() {
    let mut p = with_cad().unwrap();
    let a = p.annotations[&LOGO_INSERT].clone();
    let t = Transform { offset: Point::new(-100.0, -60.0), rotation: 90.0, scale: 0.5 };
    let moved = ecad_model::cad::Annotation { shape: a.shape.transformed(&t).unwrap(), ..a };
    p.apply(Command::UpdateAnnotation(Box::new(moved.clone()))).unwrap();
    let d = ecad_view::page_drawing(&p, PAGE_1).unwrap();
    let insert = d
        .model
        .iter()
        .find_map(|e| match &e.kind {
            EntityKind::Insert(i) if i.block.starts_with("CAD_") => Some(i.clone()),
            _ => None,
        })
        .unwrap();
    let Shape::Insert { at, .. } = moved.shape else { unreachable!() };
    assert!((insert.insert.x - at.x).abs() < 1e-9 && (insert.insert.y - at.y).abs() < 1e-9);
    assert!((insert.rotation - std::f64::consts::FRAC_PI_2).abs() < 1e-9 && (insert.scale.x - 0.5).abs() < 1e-12);
    // The attribute text sits where the model's transform puts the definition's point.
    let company = insert.attribs.iter().find(|a| a.tag == "COMPANY").unwrap();
    let want = Transform { offset: at, rotation: 90.0, scale: 0.5 }.apply(Point::new(36.0, 12.0));
    let got = company.text.align_pt.unwrap_or(company.text.insert);
    assert!((got.x - want.x).abs() < 1e-9 && (got.y - want.y).abs() < 1e-9, "{got:?} {want:?}");
    // In the SVG the image follows the turned block: its matrix turns a quarter.
    let svg = ecad_view::page_svg(&p, PAGE_1).unwrap();
    let matrix = svg.split("transform=\"matrix(").nth(1).unwrap().split(')').next().unwrap().to_owned();
    let m: Vec<f64> = matrix.split_whitespace().map(|x| x.parse().unwrap()).collect();
    assert!(m[0].abs() < 1e-9 && (m[1] + 16.0).abs() < 1e-6, "turned and halved: {m:?}");
    let _ = (CAD_HIDDEN, AnnotationId::from_u128(0));
}

#[test]
fn nested_hidden_image_is_not_drawn_but_dxf_keeps_its_asset() {
    use ecad_model::sample::LOGO_BLOCK;
    let mut p = with_cad().unwrap();
    let mut b = p.cad.blocks[&LOGO_BLOCK].clone();
    for item in &mut b.items {
        if matches!(item.shape, Shape::Image { .. }) {
            item.style.layer = Some(CAD_HIDDEN);
        }
    }
    p.apply(Command::PutCadBlock(Box::new(b))).unwrap();
    assert!(ecad_view::cad::placed_images(&p, PAGE_1).unwrap().is_empty());
    assert!(!ecad_view::page_svg(&p, PAGE_1).unwrap().contains("data:image/png;base64,"));
    assert!(
        !ecad_view::export_notes(&p, ecad_view::Formats::ALL)
            .unwrap()
            .iter()
            .any(|n| n.contains("drawn as their frame"))
    );
    let files = ecad_view::drawing_files(&p, ecad_view::Formats { dxf: true, ..ecad_view::Formats::NONE }).unwrap();
    assert!(files.iter().any(|(name, _)| name.starts_with("images/")));
}

#[test]
fn aggregate_page_expansion_is_refused_before_rendering() {
    use ecad_model::cad::{Annotation, Block, BlockId, Item, Style};
    let mut p = ecad_model::sample::start_circuit().unwrap();
    let leaf = BlockId::from_u128(123);
    let parent = BlockId::from_u128(124);
    let line = Item { shape: Shape::Line { a: Point::ZERO, b: Point::new(1.0, 0.0) }, style: Style::default() };
    let insert =
        |block| Shape::Insert { block, at: Point::ZERO, rotation: 0.0, scale: 1.0, values: Default::default() };
    p.apply(Command::PutCadBlock(Box::new(Block {
        id: leaf,
        name: "Leaf".into(),
        description: String::new(),
        items: vec![line; 1000],
        attributes: Default::default(),
    })))
    .unwrap();
    p.apply(Command::PutCadBlock(Box::new(Block {
        id: parent,
        name: "Parent".into(),
        description: String::new(),
        items: vec![Item { shape: insert(leaf), style: Style::default() }; 1000],
        attributes: Default::default(),
    })))
    .unwrap();
    for n in 1..=2 {
        p.apply(Command::AddAnnotation(Box::new(Annotation {
            id: AnnotationId::from_u128(n),
            page: PAGE_1,
            shape: insert(parent),
            style: Style::default(),
            order: n as u64,
        })))
        .unwrap();
    }
    assert!(ecad_view::page_svg(&p, PAGE_1).unwrap_err().to_string().contains("too many primitives"));
    assert!(ecad_view::drawing_files(&p, ecad_view::Formats::ALL).is_err());
}

#[test]
fn cad_block_names_cannot_replace_electrical_symbols() {
    let mut p = with_cad().unwrap();
    let f = p.functions.values().find(|f| f.page == PAGE_1).unwrap().clone();
    let mut symbol = p.symbols[&f.symbol].clone();
    symbol.id = ecad_model::SymbolId("CAD_Company_logo".into());
    let id = symbol.id.clone();
    p.apply(Command::AddSymbol(symbol)).unwrap();
    p.functions.get_mut(&f.id).unwrap().symbol = id;
    let d = ecad_view::page_drawing(&p, PAGE_1).unwrap();
    assert!(d.blocks.contains_key("CAD_Company_logo"));
    assert!(d.blocks.contains_key("CAD_Company_logo~2"));
    assert!(!d.blocks["CAD_Company_logo"].entities.iter().any(|e| matches!(e.kind, EntityKind::Image(_))));
    assert!(d.blocks["CAD_Company_logo~2"].entities.iter().any(|e| matches!(e.kind, EntityKind::Image(_))));
}

#[test]
fn off_sheet_geometry_cannot_leak_into_another_pdf_page() {
    use cadcraft_io::pdf_read::{PdfImportOptions, read};
    use ecad_model::cad::{Annotation, Style};
    let mut p = ecad_model::sample::with_contacts().unwrap();
    let (lo, hi) = p.sheet.bounds();
    let step = hi.x - lo.x + 50.0;
    for (n, page, x, length) in
        [(1, PAGE_1, lo.x + step + 35.0, 17.123), (2, ecad_model::sample::PAGE_2, lo.x + 35.0, 23.456)]
    {
        p.apply(Command::AddAnnotation(Box::new(Annotation {
            id: AnnotationId::from_u128(n),
            page,
            shape: Shape::Line { a: Point::new(x, lo.y + 113.0), b: Point::new(x + length, lo.y + 113.0) },
            style: Style::default(),
            order: n as u64,
        })))
        .unwrap();
    }
    let pdf = ecad_view::project_pdf(&p).unwrap();
    let (d, _) = read(&pdf, &PdfImportOptions { page: 2, ..PdfImportOptions::default() }).unwrap();
    let has = |length: f64| {
        d.model.iter().any(|e| match &e.kind {
            EntityKind::Line(l) => ((l.b.x - l.a.x).abs() - length).abs() < 0.02 && (l.a.y - l.b.y).abs() < 0.02,
            EntityKind::LwPolyline(l) => {
                l.vertices.len() == 2
                    && ((l.vertices[1].p.x - l.vertices[0].p.x).abs() - length).abs() < 0.02
                    && (l.vertices[1].p.y - l.vertices[0].p.y).abs() < 0.02
            }
            _ => false,
        })
    };
    assert!(has(23.456), "page two's geometry must be printed");
    assert!(!has(17.123), "page one's off-sheet geometry must not be printed on page two");
}
