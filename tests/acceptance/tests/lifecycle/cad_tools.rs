//! C1 acceptance in the cumulative conveyor scenario: interactive CAD tools on the installed
//! conveyor with its C0 annotations, inside a modification package, driven exactly as the app
//! drives the session (screen pixels, typed coordinates, keys). Drawing, snapping at several
//! zoom levels, grips, selection, transforms, dimensions and stale dimensions, layers,
//! cancellation and refusals; byte-exact undo; save, reopen and archive; approval invalidation
//! and edits closed outside a package. The netlist, terminals, devices and wires never change.

use super::*;
use ecad_editor::cad::snap::Kind;
use ecad_editor::session::{Button, Session, UiEvent};
use ecad_model::cad::Shape;
use ecad_model::cad::geometry::{self, DimensionStatus};
use ecad_model::{PageId, Point};
use std::collections::BTreeMap;

fn engineering_files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    files(root).into_iter().filter(|(p, _)| !p.starts_with(".ecad")).collect()
}

fn graphics_files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    engineering_files(root).into_iter().filter(|(f, _)| f.starts_with("pages") || f.ends_with("cad.json")).collect()
}

/// The electrical identity of a project: netlist, devices, terminals, wires, nodes, numbering.
fn electrical(p: &Project) -> String {
    format!(
        "{:?}{:?}{:?}{:?}{:?}{:?}{:?}{:?}",
        p.netlist(),
        p.devices,
        p.terminals,
        p.connections,
        p.undrawn,
        p.nodes,
        p.numbering,
        p.functions
    )
}

struct App {
    s: Session,
}

impl App {
    fn open(root: &Path, page: PageId) -> App {
        let mut s = Session::open(root).unwrap();
        s.handle(UiEvent::Resize { width: 1600.0, height: 1000.0 });
        s.handle(UiEvent::ShowPage { id: page });
        App { s }
    }
    fn screen(&self, p: Point) -> (f64, f64) {
        self.s.view().to_screen(p)
    }
    fn hover(&mut self, p: Point) {
        let (x, y) = self.screen(p);
        self.s.handle(UiEvent::PointerMove { x, y });
    }
    /// A click `dx`, `dy` pixels off a page point.
    fn click_near(&mut self, p: Point, dx: f64, dy: f64) {
        let (x, y) = self.screen(p);
        let (x, y) = (x + dx, y + dy);
        self.s.handle(UiEvent::PointerMove { x, y });
        self.s.handle(UiEvent::PointerDown { x, y, button: Button::Primary });
        self.s.handle(UiEvent::PointerUp { x, y, button: Button::Primary });
    }
    fn click(&mut self, p: Point) {
        self.click_near(p, 0.0, 0.0);
    }
    fn drag(&mut self, from: Point, to: Point) {
        let (a, b) = (self.screen(from), self.screen(to));
        self.s.handle(UiEvent::PointerMove { x: a.0, y: a.1 });
        self.s.handle(UiEvent::PointerDown { x: a.0, y: a.1, button: Button::Primary });
        for i in 1..=5 {
            let t = f64::from(i) / 5.0;
            self.s.handle(UiEvent::PointerMove { x: a.0 + (b.0 - a.0) * t, y: a.1 + (b.1 - a.1) * t });
        }
        self.s.handle(UiEvent::PointerUp { x: b.0, y: b.1, button: Button::Primary });
    }
    fn tool(&mut self, t: &str) {
        self.s.handle(UiEvent::Tool { tool: t.into() });
    }
    fn typed(&mut self, t: &str) {
        self.s.handle(UiEvent::CadInput { text: t.into() });
    }
    fn key(&mut self, key: ecad_editor::KeyName) {
        self.s.handle(UiEvent::Key { key });
    }
    fn project(&self) -> &Project {
        self.s.editor().project()
    }
    fn newest(&self) -> ecad_model::cad::Annotation {
        self.project().annotations.values().max_by_key(|a| a.order).unwrap().clone()
    }
    fn frame(&self) -> ecad_editor::session::Frame {
        self.s.frame(None, [0; 3])
    }
    fn snapped(&self) -> (Point, Kind) {
        self.frame().cad.cursor.unwrap()
    }
    fn status(&self) -> String {
        self.frame().status
    }
}

#[test]
fn interactive_cad_tools_on_the_installed_conveyor() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    prepared_retrofit_original(root);
    edit(root, &[("generate_documentation", json!({}))]).unwrap();
    let (release0, _) = initial_as_built(root);
    let installed = ecad_project::load(root).unwrap();
    let wired = electrical(&installed);
    let page = installed
        .pages_in_order()
        .into_iter()
        .find(|pg| !installed.panels.contains_key(&pg.id) && !installed.is_document_page(pg.id))
        .unwrap()
        .id;
    let doc_page = installed.pages_in_order().into_iter().find(|pg| installed.is_document_page(pg.id)).unwrap().id;
    let o = installed.sheet.origin;
    // A free area of the sheet (top right, inside the frame), on the 4 mm grid.
    let base = Point::new(((o.x + 420.0) / 4.0).round() * 4.0, ((o.y + 300.0) / 4.0).round() * 4.0);
    let at = |x: f64, y: f64| Point::new(base.x + x, base.y + y);
    for f in installed.functions_on(page) {
        assert!(f.position.x < base.x - 10.0 || f.position.y < base.y - 10.0, "the area is free of symbols");
    }

    // 0. Edits are closed outside a modification package: the tools refuse to commit.
    let mut app = App::open(root, page);
    app.tool("cad:rectangle");
    app.typed(&format!("{};{}", base.x, base.y));
    app.typed("@40;20");
    assert!(app.project().annotations.is_empty(), "{}", app.status());
    drop(app);

    // C0 setup: layers, the logo block and a notes frame through the registry.
    lifecycle::open_package(root, &person(), "Interactive drawing", "Panel notes and dimensions").unwrap();
    let r = edit(
        root,
        &[
            ("put_cad_layer", json!({"record":{"name":"Notes","color":[200,30,30],"line_weight":25,"order":10}})),
            (
                "put_cad_layer",
                json!({"record":{"name":"Hidden","color":[0,0,0],"line_weight":25,"order":5,"visible":false}}),
            ),
            (
                "put_cad_block",
                json!({"record":{"name":"Marker","items":[
                {"shape":{"type":"circle","center":{"x":0,"y":0},"radius":2.0}},
                {"shape":{"type":"line","a":{"x":-3,"y":0},"b":{"x":3,"y":0}}}]}}),
            ),
        ],
    )
    .unwrap();
    let marker = r[2]["block"].as_str().unwrap().to_owned();
    let annotated = ecad_project::load(root).unwrap();
    let notes = annotated.cad.layers.values().find(|l| l.name == "Notes").unwrap().id;
    let hidden = annotated.cad.layers.values().find(|l| l.name == "Hidden").unwrap().id;
    edit(
        root,
        &[(
            "add_annotation",
            json!({"page": annotated.page(page).unwrap().name, "record": {"shape": {"type":"line","a":at(-10.0, 30.0),"b":at(150.0, 30.0)}, "style": {"layer": hidden}}}),
        )],
    )
    .unwrap();
    let before_c1 = graphics_files(root);
    let mut app = App::open(root, page);
    // Zoom so the 10 px aperture is about 2 mm.
    let (cx, cy) = app.screen(at(40.0, 10.0));
    app.s.handle(UiEvent::Wheel { x: cx, y: cy, delta: 6.0 });
    let scale = app.s.view().scale;
    assert!(scale > 4.0, "{scale}");

    // 1. Interactive creation: a rectangle by clicks on grid points, a line crossing it, a
    // circle with a typed radius, text, a block insert and an image.
    app.tool("cad:rectangle");
    app.click(at(0.0, 0.0));
    app.hover(at(40.0, 20.0));
    assert!(app.frame().overlays.iter().any(|o| matches!(o, ecad_editor::Overlay::CadShape { .. })));
    assert_eq!(
        app.project().annotations.len(),
        ecad_project::load(root).unwrap().annotations.len(),
        "previews change nothing"
    );
    app.click(at(40.0, 20.0));
    let rect = app.newest();
    assert_eq!(rect.shape, Shape::Rectangle { min: at(0.0, 0.0), max: at(40.0, 20.0) });
    assert_eq!(app.s.editor().undo_label(), Some("Draw rectangle"));
    app.tool("cad:line");
    app.typed(&format!("{};{}", base.x - 8.0, base.y + 10.0));
    app.typed("@60;0");
    app.key(ecad_editor::KeyName::Enter);
    let line = app.newest();
    app.tool("cad:circle");
    app.typed(&format!("{};{}", base.x + 80.0, base.y + 10.0));
    app.typed("8");
    let circle = app.newest();
    assert_eq!(circle.shape, Shape::Circle { center: at(80.0, 10.0), radius: 8.0 });

    // 2. Exact endpoint and intersection snapping, a few pixels off.
    app.tool("cad:line");
    app.hover(at(0.0, 0.0));
    app.click_near(at(40.0, 0.0), 4.0, -3.0);
    assert_eq!(app.snapped(), (at(40.0, 0.0), Kind::Endpoint));
    app.click_near(at(0.0, 10.0), -3.0, 4.0);
    app.key(ecad_editor::KeyName::Enter);
    let diagonal = app.newest();
    assert_eq!(diagonal.shape, Shape::Line { a: at(40.0, 0.0), b: at(0.0, 10.0) }, "corner and intersection, exact");

    // 3. Centre, midpoint, perpendicular and grid snapping.
    app.tool("cad:line");
    app.hover(at(80.6, 10.4));
    assert_eq!(app.snapped(), (at(80.0, 10.0), Kind::Center));
    app.hover(at(20.5, 20.4));
    assert_eq!(app.snapped(), (at(20.0, 20.0), Kind::Midpoint));
    app.typed(&format!("{};{}", base.x + 30.0, base.y + 40.0));
    app.hover(at(30.4, 20.3));
    assert_eq!(app.snapped(), (at(30.0, 20.0), Kind::Perpendicular), "from (30, 40) onto the rectangle's top");
    app.key(ecad_editor::KeyName::Escape);
    app.hover(at(100.7, 49.2));
    let (g, kind) = app.snapped();
    assert_eq!(kind, Kind::Grid);
    assert_eq!((g.x % 4.0, g.y % 4.0), (0.0, 0.0));

    // 4. The same pixels snap at another zoom.
    for delta in [-4.0, 4.0] {
        app.s.handle(UiEvent::Wheel { x: cx, y: cy, delta });
        let s = app.s.view().scale;
        let (x, y) = app.screen(at(40.0, 0.0));
        app.s.handle(UiEvent::PointerMove { x: x + 6.0, y: y - 5.0 });
        assert_eq!(app.snapped(), (at(40.0, 0.0), Kind::Endpoint), "scale {s}");
        app.s.handle(UiEvent::PointerMove { x: x + 30.0, y: y + 30.0 });
        assert_ne!(app.snapped().1, Kind::Endpoint, "scale {s}");
    }
    app.key(ecad_editor::KeyName::Escape);

    // 5. A dimension snapped to the rectangle's corners measures it; a radius dimension
    // picks the circle.
    app.tool("cad:dimension:horizontal");
    app.click_near(at(0.0, 0.0), 3.0, 3.0);
    app.click_near(at(40.0, 0.0), -3.0, 2.0);
    app.click(at(20.0, -8.0));
    let dim = app.newest();
    let Shape::Dimension(d) = &dim.shape else { panic!("{:?}", dim.shape) };
    assert_eq!((d.a, d.b, d.offset, d.measures), (at(0.0, 0.0), at(40.0, 0.0), -8.0, Some(rect.id)));
    assert_eq!(d.label(), "40");
    app.tool("cad:dimension:radius");
    app.click(at(88.0, 10.0));
    let Shape::Dimension(r) = app.newest().shape else { panic!() };
    assert_eq!((r.measures, r.label()), (Some(circle.id), "R8".to_owned()));

    // 6. Grip editing keeps identity and kind; the dimension follows and stays current.
    app.tool("select");
    app.s.handle(UiEvent::CadSelect { ids: vec![rect.id.0] });
    app.drag(at(40.0, 20.0), at(48.0, 20.0));
    let edited = app.project().annotations[&rect.id].clone();
    assert_eq!(edited.shape, Shape::Rectangle { min: at(0.0, 0.0), max: at(48.0, 20.0) });
    assert_eq!(app.project().dimension_status(dim.id), Some(DimensionStatus::Current));
    let Shape::Dimension(d) = &app.project().annotations[&dim.id].shape else { panic!() };
    assert_eq!(d.label(), "48");

    // 7. Window selection and multi-object transforms with exact coordinates, one step each.
    app.key(ecad_editor::KeyName::Escape);
    app.drag(at(-12.0, -2.0), at(58.0, 24.0));
    let selected = app.frame().cad.selected;
    assert!(selected >= 3, "rectangle, crossing line, diagonal: {selected}");
    app.s.handle(UiEvent::CadSelect { ids: vec![rect.id.0, line.id.0] });
    app.tool("cad:rotate");
    app.typed(&format!("{};{}", base.x, base.y));
    app.typed("90");
    assert_eq!(
        app.project().annotations[&rect.id].shape,
        Shape::Rectangle { min: at(-20.0, 0.0), max: at(0.0, 48.0) },
        "a quarter turn is exact"
    );
    assert_eq!(app.project().annotations[&line.id].shape, Shape::Line { a: at(-10.0, -8.0), b: at(-10.0, 52.0) });
    // The projected dimension measuring the rectangle turns with it as a vertical one.
    let Shape::Dimension(d) = &app.project().annotations[&dim.id].shape else { panic!() };
    assert_eq!(d.kind, ecad_model::cad::DimensionKind::Vertical);
    assert_eq!(app.project().dimension_status(dim.id), Some(DimensionStatus::Current));
    app.tool("cad:scale");
    app.typed(&format!("{};{}", base.x, base.y));
    app.typed("0,5");
    assert_eq!(app.project().annotations[&rect.id].shape, Shape::Rectangle { min: at(-10.0, 0.0), max: at(0.0, 24.0) });
    app.s.handle(UiEvent::CadOp {
        op: "align_annotations".into(),
        args: json!({"ids": format!("{} {}", rect.id.0, circle.id.0), "mode": "bottom"}),
    });
    assert_eq!(app.project().annotations[&circle.id].shape, Shape::Circle { center: at(80.0, 8.0), radius: 8.0 });
    // A 45 degree turn of a projected dimension is refused rather than approximated.
    let held = app.project().clone();
    app.s.handle(UiEvent::CadSelect { ids: vec![dim.id.0] });
    app.tool("cad:rotate");
    app.typed(&format!("{};{}", base.x, base.y));
    app.typed("45");
    assert!(app.status().contains("multiple of 90"), "{}", app.status());
    assert_eq!(*app.project(), held);

    // 8. Dimension editing: the line's placement by its grip; a stale dimension is shown,
    // checked, blocks release, is reported in exports, and is reconciled.
    app.key(ecad_editor::KeyName::Escape);
    app.tool("select");
    app.s.handle(UiEvent::CadSelect { ids: vec![circle.id.0] });
    let mut moved = app.project().annotations[&circle.id].clone();
    moved.shape = Shape::Circle { center: at(80.0, 8.0), radius: 12.0 };
    app.s.handle(UiEvent::CadOp { op: "update_annotation".into(), args: json!({"record": moved}) });
    let radius_dim = app.project().dimensions_of(circle.id)[0].id;
    assert!(matches!(app.project().dimension_status(radius_dim), Some(DimensionStatus::Stale { .. })));
    let frame = app.frame();
    assert_eq!(frame.cad.stale.len(), 1);
    assert!(frame.overlays.iter().any(|o| matches!(o, ecad_editor::Overlay::Stale { .. })));
    assert!(frame.checks.iter().any(|c| c.rule == "stale-dimension"));
    assert!(
        ecad_view::export_notes(app.project(), ecad_view::Formats::ALL)
            .unwrap()
            .iter()
            .any(|n| n.contains("stale dimension"))
    );
    app.s.handle(UiEvent::CadOp { op: "reconcile_dimension".into(), args: json!({"id": radius_dim.0.to_string()}) });
    assert_eq!(app.project().dimension_status(radius_dim), Some(DimensionStatus::Current));
    let Shape::Dimension(r) = &app.project().annotations[&radius_dim].shape else { panic!() };
    assert_eq!(r.label(), "R12");

    // 9. Locked and hidden layers: the hidden line can't be selected or snapped to; a locked
    // active layer refuses new geometry at the model boundary.
    app.key(ecad_editor::KeyName::Escape);
    app.drag(at(-14.0, 28.0), at(152.0, 32.0));
    assert!(app.frame().cad.selection.iter().all(|r| r.layer.as_deref() != Some("Hidden")));
    let mut settings = app.s.editor().cad_settings().clone();
    settings.layer = Some(notes);
    app.s.handle(UiEvent::CadSettings { settings });
    let row = app.frame().cad.layers.iter().find(|l| l.name == "Notes").unwrap().record.clone();
    let mut locked = row.clone();
    locked["locked"] = json!(true);
    app.s.handle(UiEvent::CadOp { op: "put_cad_layer".into(), args: json!({"record": locked}) });
    let held = app.project().clone();
    app.tool("cad:circle");
    app.typed(&format!("{};{}", base.x + 120.0, base.y + 10.0));
    app.typed("4");
    assert!(app.status().contains("locked"), "{}", app.status());
    assert_eq!(*app.project(), held);
    app.s.handle(UiEvent::CadOp { op: "put_cad_layer".into(), args: json!({"record": row}) });

    // 10. Cancellation is atomic; invalid input is refused; a block insert and text commit.
    app.tool("cad:polyline");
    app.click(at(100.0, 40.0));
    app.click(at(120.0, 40.0));
    app.key(ecad_editor::KeyName::Escape);
    app.key(ecad_editor::KeyName::Enter);
    app.tool("cad:rectangle");
    app.typed(&format!("{};{}", base.x + 100.0, base.y));
    app.typed("@0;10");
    assert!(app.status().contains("degenerate"));
    app.key(ecad_editor::KeyName::Escape);
    app.typed("nonsense");
    app.typed("1e999;0");
    app.tool(&format!("cad:insert:{marker}"));
    app.typed(&format!("{};{}", base.x + 120.0, base.y + 40.0));
    app.tool("cad:text");
    app.typed(&format!("{};{}", base.x + 100.0, base.y - 10.0));
    let notes_on_layer = app.project().annotations.values().filter(|a| a.style.layer == Some(notes)).count();
    assert_eq!(notes_on_layer, 2, "insert and text on the active layer");
    assert!(
        app.project()
            .annotations
            .values()
            .any(|a| matches!(&a.shape, Shape::Insert { at: p, .. } if *p == at(120.0, 40.0)))
    );

    // An image through the person's import, on the active layer.
    let outside = tempfile::tempdir().unwrap();
    let png = outside.path().join("logo.png");
    std::fs::write(&png, ecad_model::sample::LOGO_PNG).unwrap();
    let mut settings = app.s.editor().cad_settings().clone();
    settings.image = Some(png);
    app.s.handle(UiEvent::CadSettings { settings });
    app.tool("cad:image");
    app.typed(&format!("{};{}", base.x + 100.0, base.y + 60.0));
    app.typed("@32;0");
    let image = app.newest();
    assert!(
        matches!(&image.shape, Shape::Image { width, height, .. } if *width == 32.0 && *height == 16.0),
        "{}",
        app.status()
    );
    assert_eq!(app.frame().images.unwrap().len(), 1, "the canvas draws the image's pixels");
    let Shape::Image { object, pixels, .. } = &image.shape else { panic!() };
    let (w, h, rgba) = app.s.image_rgba(object, *pixels).unwrap();
    assert_eq!((w, h, rgba.len()), (8, 4, 8 * 4 * 4));

    // 11. Graphics only: the electrical identity is unchanged after all of it.
    assert_eq!(electrical(app.project()), wired);
    // CAD tools can't draw on a generated documentation page (M14 ownership).
    app.s.handle(UiEvent::ShowPage { id: doc_page });
    app.tool("cad:line");
    app.typed("0;0");
    app.typed("@10;0");
    assert!(app.project().annotations.values().all(|a| a.page != doc_page), "{}", app.status());
    app.s.handle(UiEvent::ShowPage { id: page });

    // 12. Byte-exact undo of every C1 step, then redo; save, reopen and archive equivalence.
    app.s.handle(UiEvent::Save);
    let drawn = graphics_files(root);
    let drawn_project = ecad_project::load(root).unwrap();
    let mut steps = 0;
    while app.s.editor().undo_label().is_some() {
        app.key(ecad_editor::KeyName::Undo);
        steps += 1;
    }
    app.s.handle(UiEvent::Save);
    assert_eq!(graphics_files(root), before_c1, "{steps} undo steps restore the bytes");
    for _ in 0..steps {
        app.key(ecad_editor::KeyName::Redo);
    }
    app.s.handle(UiEvent::Save);
    assert_eq!(graphics_files(root), drawn, "redo restores the bytes");
    drop(app);
    let reopened = ecad_project::load(root).unwrap();
    assert_eq!(reopened, drawn_project);
    let zip = outside.path().join("conveyor.zip");
    let restored = outside.path().join("restored");
    ecad_editor::archive::archive(root, &zip).unwrap();
    ecad_editor::archive::restore(&zip, &restored).unwrap();
    let back = ecad_project::load(&restored).unwrap();
    assert_eq!((back.annotations.clone(), back.cad.clone()), (reopened.annotations.clone(), reopened.cad.clone()));
    assert!(back.missing_objects().is_empty());
    assert_eq!(ecad_project::format_of(root).unwrap(), ecad_project::FORMAT_CAD, "no new project format");

    // 13. Engineering states: an approved package is invalidated by a CAD edit; release works
    // once current; the original baseline has none of it.
    let (_, review) = lifecycle::package_report(root, &Quiet).unwrap();
    lifecycle::approve_package(root, &person(), &reviewed(root), &review.impact.digest).unwrap();
    assert_eq!(lc::open_package(root).unwrap().unwrap().status, PackageStatus::Approved);
    let mut app = App::open(root, page);
    app.tool("cad:circle");
    app.typed(&format!("{};{}", base.x + 140.0, base.y + 10.0));
    app.typed("3");
    app.s.handle(UiEvent::Save);
    drop(app);
    assert_eq!(lc::open_package(root).unwrap().unwrap().status, PackageStatus::Proposed, "approval invalidated");
    let impact = ecad_editor::change::compare(&installed, &ecad_project::load(root).unwrap(), &Quiet).unwrap();
    assert!(impact.devices.is_empty() && impact.wires.is_empty(), "graphics have no electrical impact");
    edit(root, &[("generate_documentation", json!({}))]).unwrap();
    let released = approve_and_release(root);
    let (_, released_project) = lifecycle::load_baseline(root, &released).unwrap();
    assert_eq!(electrical(&released_project), wired);
    assert!(released_project.stale_dimensions().is_empty());
    let (_, original) = lifecycle::load_baseline(root, &release0).unwrap();
    assert!(original.annotations.is_empty());
    let _ = geometry::EPSILON;
}

/// A stale dimension blocks release through the common gate until it is reconciled.
#[test]
fn a_stale_dimension_blocks_release_until_reconciled() {
    let mut p = ecad_model::sample::with_cad().unwrap();
    let mut frame = p.annotations[&ecad_model::sample::CAD_FRAME].clone();
    let Shape::Rectangle { min, max } = frame.shape else { panic!() };
    frame.shape = Shape::Rectangle { min, max: Point::new(max.x + 10.0, max.y) };
    p.apply(ecad_model::Command::UpdateAnnotation(Box::new(frame))).unwrap();
    let release = ecad_rules::release::validate(&p);
    assert!(release.blocking.iter().any(|b| b.rule == "stale-dimension"), "{}", release.summary());
    let dim = p.dimensions_of(ecad_model::sample::CAD_FRAME)[0].id;
    let l = registry::lower(&p, "reconcile_dimension", &json!({"id": dim.0.to_string()})).unwrap();
    p.apply(ecad_model::Command::Batch(l.commands)).unwrap();
    assert!(!ecad_rules::release::validate(&p).blocking.iter().any(|b| b.rule == "stale-dimension"));
    // Detaching makes a dimension free instead.
    let mut q = ecad_model::sample::with_cad().unwrap();
    let mut frame = q.annotations[&ecad_model::sample::CAD_FRAME].clone();
    frame.shape = Shape::Rectangle { min, max: Point::new(max.x + 10.0, max.y) };
    q.apply(ecad_model::Command::UpdateAnnotation(Box::new(frame))).unwrap();
    let l = registry::lower(&q, "detach_dimension", &json!({"id": dim.0.to_string()})).unwrap();
    q.apply(ecad_model::Command::Batch(l.commands)).unwrap();
    assert_eq!(q.dimension_status(dim), Some(DimensionStatus::Free));
}
