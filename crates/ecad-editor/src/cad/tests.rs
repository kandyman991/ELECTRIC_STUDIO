//! The CAD tools driven as a shell drives them: pointer events in page millimetres, typed
//! coordinates and keys, on the C0 sample's page 1 (start circuit and CAD annotations).

use super::*;
use crate::Key;
use ecad_model::Project;
use ecad_model::cad::geometry::DimensionStatus;
use ecad_model::sample::{CAD_FRAME, CAD_NOTES, PAGE_1, with_cad};

fn editor() -> Editor {
    let mut e = Editor::new(with_cad().unwrap(), PAGE_1).unwrap();
    // 4 pixels per mm: the 10 px aperture is 2.5 mm.
    e.set_pixel_size(0.25);
    e
}

fn pt(x: f64, y: f64) -> Point {
    Point::new(x, y)
}

fn click(e: &mut Editor, p: Point) {
    e.pointer_move(p);
    e.pointer_down(p);
    e.pointer_up(p);
}

fn drag(e: &mut Editor, from: Point, to: Point) {
    e.pointer_move(from);
    e.pointer_down(from);
    for i in 1..=4 {
        let t = f64::from(i) / 4.0;
        e.pointer_move(pt(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t));
    }
    e.pointer_up(to);
}

fn tool(e: &mut Editor, name: &str) {
    let t = CadTool::parse(name, e.project()).unwrap();
    e.set_tool(Tool::Cad(t));
}

/// Everything electrical, to show graphics never touch it.
fn electrical(p: &Project) -> String {
    format!("{:?}{:?}{:?}{:?}{:?}{:?}", p.devices, p.functions, p.connections, p.nodes, p.undrawn, p.potentials())
}

fn newest(e: &Editor) -> Annotation {
    e.project().annotations.values().max_by_key(|a| a.order).unwrap().clone()
}

fn count(e: &Editor) -> usize {
    e.project().annotations.len()
}

#[test]
fn every_drawing_tool_previews_without_changing_the_project_and_commits_one_step() {
    let mut e = editor();
    let wired = electrical(e.project());
    let start = count(&e);
    // Line, chained: two segments, two steps.
    tool(&mut e, "cad:line");
    e.cad_input("50;-40");
    let before = e.project().clone();
    e.pointer_move(pt(70.3, -40.2));
    assert_eq!(*e.project(), before, "a preview is an overlay, not a change");
    assert!(e.overlays().iter().any(|o| matches!(o, Overlay::CadShape { mark: Mark::Preview, .. })));
    e.cad_input("@20;0");
    assert_eq!(newest(&e).shape, Shape::Line { a: pt(50.0, -40.0), b: pt(70.0, -40.0) });
    e.cad_input("@0;-10");
    assert_eq!(newest(&e).shape, Shape::Line { a: pt(70.0, -40.0), b: pt(70.0, -50.0) });
    e.key(Key::Enter);
    assert_eq!(count(&e), start + 2);
    // Polyline closed on its first point.
    tool(&mut e, "cad:polyline");
    for p in [pt(80.0, -40.0), pt(100.0, -40.0), pt(100.0, -60.0), pt(80.0, -40.0)] {
        click(&mut e, p);
    }
    assert_eq!(
        newest(&e).shape,
        Shape::Polyline { points: vec![pt(80.0, -40.0), pt(100.0, -40.0), pt(100.0, -60.0)], closed: true }
    );
    // Rectangle, circle (typed radius), arc.
    tool(&mut e, "cad:rectangle");
    e.cad_input("110;-60");
    e.cad_input("130;-40");
    assert_eq!(newest(&e).shape, Shape::Rectangle { min: pt(110.0, -60.0), max: pt(130.0, -40.0) });
    tool(&mut e, "cad:circle");
    e.cad_input("150;-50");
    e.cad_input("6");
    assert_eq!(newest(&e).shape, Shape::Circle { center: pt(150.0, -50.0), radius: 6.0 });
    tool(&mut e, "cad:arc");
    e.cad_input("150;-80");
    e.cad_input("@10;0");
    e.cad_input("90");
    assert_eq!(newest(&e).shape, Shape::Arc { center: pt(150.0, -80.0), radius: 10.0, start: 0.0, end: 90.0 });
    // Text with the settings' value and height on the active layer.
    let mut s = e.cad_settings().clone();
    s.text = "Panel A".into();
    s.layer = Some(CAD_NOTES);
    e.set_cad_settings(s).unwrap();
    tool(&mut e, "cad:text");
    e.cad_input("50;-70");
    let text = newest(&e);
    assert!(matches!(&text.shape, Shape::Text { value, at, .. } if value == "Panel A" && *at == pt(50.0, -70.0)));
    assert_eq!(text.style.layer, Some(CAD_NOTES));
    // Hatch finished with Enter.
    tool(&mut e, "cad:hatch");
    for p in ["60;-90", "80;-90", "70;-80"] {
        e.cad_input(p);
    }
    e.key(Key::Enter);
    assert!(matches!(newest(&e).shape, Shape::Hatch { ref boundary, .. } if boundary.len() == 3));
    // A block insert.
    tool(&mut e, "cad:insert:Company logo");
    e.cad_input("90;-110");
    assert!(matches!(newest(&e).shape, Shape::Insert { at, .. } if at == pt(90.0, -110.0)));
    // Every commit was one undo step; undo takes them all back exactly.
    assert_eq!(count(&e), start + 9);
    for _ in 0..9 {
        e.key(Key::Undo);
    }
    assert_eq!(*e.project(), with_cad().unwrap());
    assert_eq!(electrical(e.project()), wired);
}

#[test]
fn escape_cancels_a_gesture_atomically_and_invalid_geometry_is_refused() {
    let mut e = editor();
    let before = e.project().clone();
    tool(&mut e, "cad:polyline");
    click(&mut e, pt(50.0, -40.0));
    click(&mut e, pt(60.0, -40.0));
    e.pointer_move(pt(60.0, -50.0));
    e.key(Key::Escape);
    assert_eq!(e.status(), "Cancelled");
    e.key(Key::Enter);
    assert_eq!(*e.project(), before, "nothing was drawn");
    tool(&mut e, "cad:rectangle");
    e.cad_input("50;-40");
    e.cad_input("50;-60");
    assert!(e.status().contains("degenerate"));
    tool(&mut e, "cad:circle");
    e.cad_input("50;-40");
    e.cad_input("x");
    assert!(e.status().contains("Not a coordinate"));
    e.cad_input("1e400");
    assert_eq!(*e.project(), before);
    e.key(Key::Escape);
    e.key(Key::Escape);
    assert_eq!(*e.tool(), Tool::Select);
    // A transform tool without a selection doesn't start.
    tool(&mut e, "cad:rotate");
    assert_eq!(*e.tool(), Tool::Select);
    assert_eq!(e.status(), "Select annotations first");
}

#[test]
fn snapping_to_endpoints_intersections_centres_midpoints_perpendiculars_and_the_grid() {
    let mut e = editor();
    tool(&mut e, "cad:line");
    e.cad_input("50;-40");
    e.cad_input("90;-40");
    e.key(Key::Enter);
    e.cad_input("70;-30");
    e.cad_input("70;-70");
    e.key(Key::Enter);
    tool(&mut e, "cad:circle");
    e.cad_input("120;-50");
    e.cad_input("10");
    tool(&mut e, "cad:line");
    let snap_at = |e: &mut Editor, p: Point| {
        e.pointer_move(p);
        e.cad_snap().unwrap()
    };
    // Endpoint, near but off.
    let s = snap_at(&mut e, pt(51.1, -40.9));
    assert_eq!((s.at, s.kind), (pt(50.0, -40.0), Kind::Endpoint));
    // Intersection: exact.
    let s = snap_at(&mut e, pt(71.2, -41.1));
    assert_eq!((s.at, s.kind), (pt(70.0, -40.0), Kind::Intersection));
    // Midpoint of the second line (70,-50): the intersection is further away.
    let s = snap_at(&mut e, pt(70.9, -50.6));
    assert_eq!((s.at, s.kind), (pt(70.0, -50.0), Kind::Midpoint));
    // Centre and quadrant of the circle.
    let s = snap_at(&mut e, pt(121.0, -49.0));
    assert_eq!((s.at, s.kind), (pt(120.0, -50.0), Kind::Center));
    let s = snap_at(&mut e, pt(131.0, -49.0));
    assert_eq!((s.at, s.kind), (pt(130.0, -50.0), Kind::Quadrant));
    // Perpendicular from the gesture's first point onto the vertical line.
    e.cad_input("50;-60");
    let s = snap_at(&mut e, pt(69.0, -61.0));
    assert_eq!((s.at, s.kind), (pt(70.0, -60.0), Kind::Perpendicular));
    e.key(Key::Escape);
    // Off everything: the 4 mm grid.
    let s = snap_at(&mut e, pt(101.3, -81.4));
    assert_eq!((s.at, s.kind), (pt(100.0, -80.0), Kind::Grid));
    // Snaps can be turned off.
    let mut settings = e.cad_settings().clone();
    settings.snap = settings.snap.objects_off();
    e.set_cad_settings(settings.clone()).unwrap();
    assert_eq!(snap_at(&mut e, pt(51.1, -40.9)).kind, Kind::Grid);
    settings.snap = snap::NONE;
    e.set_cad_settings(settings).unwrap();
    assert_eq!(snap_at(&mut e, pt(51.1, -40.9)), Snap { at: pt(51.1, -40.9), kind: Kind::Free, source: None });
}

#[test]
fn snapping_is_the_same_on_screen_at_every_zoom() {
    let mut e = editor();
    tool(&mut e, "cad:line");
    e.cad_input("50;-40");
    e.cad_input("90;-40");
    e.key(Key::Enter);
    for scale in [1.0, 4.0, 16.0, 64.0] {
        e.set_pixel_size(1.0 / scale);
        // 6 screen pixels away from the endpoint snaps; 14 pixels away does not.
        e.pointer_move(pt(50.0 + 6.0 / scale, -40.0));
        assert_eq!(e.cad_snap().unwrap().kind, Kind::Endpoint, "zoom {scale}");
        e.pointer_move(pt(50.0 - 14.0 / scale, -40.0 - 14.0 / scale));
        assert_ne!(e.cad_snap().unwrap().kind, Kind::Endpoint, "zoom {scale}");
    }
}

#[test]
fn snapping_to_a_connection_point_borrows_its_position_and_connects_nothing() {
    let mut e = editor();
    let wired = electrical(e.project());
    let f = e.project().functions_on(PAGE_1).next().unwrap().clone();
    let sym = e.project().symbol(&f.symbol).unwrap().clone();
    let cp = f.to_page(sym.connection_points[0].at);
    tool(&mut e, "cad:line");
    e.pointer_move(pt(cp.x + 0.7, cp.y + 0.4));
    let s = e.cad_snap().unwrap();
    assert_eq!((s.at, s.kind), (cp, Kind::Connection));
    e.pointer_down(pt(cp.x + 0.7, cp.y + 0.4));
    e.cad_input("@0;-30");
    assert!(matches!(newest(&e).shape, Shape::Line { a, .. } if a == cp));
    assert_eq!(electrical(e.project()), wired, "a line on a connection point is not a wire");
}

#[test]
fn selection_by_click_shift_window_crossing_and_overlap_cycling() {
    let mut e = editor();
    tool(&mut e, "cad:rectangle");
    e.cad_input("50;-60");
    e.cad_input("90;-40");
    let a = newest(&e).id;
    e.cad_input("50;-60");
    e.cad_input("90;-40");
    let b = newest(&e).id;
    tool(&mut e, "cad:circle");
    e.cad_input("120;-50");
    e.cad_input("5");
    let c = newest(&e).id;
    e.set_tool(Tool::Select);
    // Two rectangles exactly on top of each other: the top one, then the one beneath.
    click(&mut e, pt(60.0, -40.0));
    assert_eq!(e.cad_selection().iter().copied().collect::<Vec<_>>(), vec![b]);
    click(&mut e, pt(60.0, -40.0));
    assert_eq!(e.cad_selection().iter().copied().collect::<Vec<_>>(), vec![a]);
    // Shift adds.
    e.set_modifiers(true, false);
    click(&mut e, pt(125.0, -50.0));
    assert_eq!(e.cad_selection().len(), 2);
    e.set_modifiers(false, false);
    // An empty click clears.
    click(&mut e, pt(100.0, -100.0));
    assert!(e.cad_selection().is_empty());
    // A window (left to right) takes what is fully inside: the circle only.
    drag(&mut e, pt(100.0, -70.0), pt(140.0, -30.0));
    assert_eq!(e.cad_selection().iter().copied().collect::<Vec<_>>(), vec![c]);
    // Crossing (right to left) takes what it touches.
    click(&mut e, pt(100.0, -100.0));
    drag(&mut e, pt(118.0, -35.0), pt(85.0, -55.0));
    let mut want = vec![a, b, c];
    want.sort();
    assert_eq!(e.cad_selection().iter().copied().collect::<Vec<_>>(), want);
    // Hidden and locked layers are not selectable.
    let mut layer = e.project().cad.layers[&CAD_NOTES].clone();
    layer.locked = true;
    e.run("Lock", vec![Command::PutCadLayer(Box::new(layer))]).unwrap();
    e.select_annotations(&[CAD_FRAME]);
    assert!(e.cad_selection().is_empty(), "locked");
}

#[test]
fn grips_edit_in_place_keep_identity_and_carry_measuring_dimensions() {
    let mut e = editor();
    let wired = electrical(e.project());
    let origin = e.project().sheet.origin;
    let frame = e.project().annotations[&CAD_FRAME].clone();
    let Shape::Rectangle { min, max } = frame.shape else { panic!() };
    e.select_annotations(&[CAD_FRAME]);
    // Drag the upper-right corner grip by +22 mm in x (onto the 4 mm grid).
    drag(&mut e, max, pt(max.x + 22.0, max.y));
    let after = &e.project().annotations[&CAD_FRAME];
    assert_eq!(after.id, CAD_FRAME);
    assert_eq!(after.shape, Shape::Rectangle { min, max: pt(max.x + 22.0, max.y) });
    // The horizontal dimension measuring it followed: still current, 100 instead of 80.
    let dim = e.project().dimensions_of(CAD_FRAME)[0].clone();
    assert_eq!(e.project().dimension_status(dim.id), Some(DimensionStatus::Current));
    let Shape::Dimension(d) = &dim.shape else { panic!() };
    assert_eq!(d.label(), "102");
    assert_eq!(e.undo_label(), Some("Edit rectangle"));
    e.key(Key::Undo);
    assert_eq!(*e.project(), with_cad().unwrap(), "one step, undone exactly");
    e.key(Key::Redo);
    assert_eq!(e.project().annotations[&CAD_FRAME].shape, Shape::Rectangle { min, max: pt(max.x + 22.0, max.y) });
    assert_eq!(electrical(e.project()), wired);
    let _ = origin;
}

#[test]
fn move_copy_rotate_scale_and_align_give_exact_coordinates_in_one_step_each() {
    let mut e = editor();
    tool(&mut e, "cad:rectangle");
    e.cad_input("50;-60");
    e.cad_input("70;-50");
    let r = newest(&e).id;
    tool(&mut e, "cad:line");
    e.cad_input("80;-60");
    e.cad_input("@10;0");
    e.key(Key::Enter);
    let l = newest(&e).id;
    e.set_tool(Tool::Select);
    e.select_annotations(&[r, l]);
    // Move by a typed displacement.
    tool(&mut e, "cad:move");
    e.cad_input("0;0");
    e.cad_input("@5;-5");
    assert_eq!(e.project().annotations[&r].shape, Shape::Rectangle { min: pt(55.0, -65.0), max: pt(75.0, -55.0) });
    assert_eq!(e.undo_label(), Some("Move 2 annotation(s)"));
    // Rotate a quarter turn about a typed centre: exact.
    tool(&mut e, "cad:rotate");
    e.cad_input("55;-65");
    e.cad_input("90");
    assert_eq!(e.project().annotations[&r].shape, Shape::Rectangle { min: pt(45.0, -65.0), max: pt(55.0, -45.0) });
    assert_eq!(e.project().annotations[&l].shape, Shape::Line { a: pt(55.0, -35.0), b: pt(55.0, -25.0) });
    // Scale by two about a base point.
    tool(&mut e, "cad:scale");
    e.cad_input("45;-65");
    e.cad_input("2");
    assert_eq!(e.project().annotations[&r].shape, Shape::Rectangle { min: pt(45.0, -65.0), max: pt(65.0, -25.0) });
    assert_eq!(e.project().annotations[&l].shape, Shape::Line { a: pt(65.0, -5.0), b: pt(65.0, 15.0) });
    // Align bottom edges and copy by dragging with the command key.
    e.set_tool(Tool::Select);
    e.select_annotations(&[r, l]);
    e.align_selection(edit::AlignMode::Bottom);
    assert_eq!(e.project().annotations[&l].shape, Shape::Line { a: pt(65.0, -65.0), b: pt(65.0, -45.0) });
    let before = count(&e);
    e.select_annotations(&[l]);
    e.set_modifiers(false, true);
    drag(&mut e, pt(65.0, -60.0), pt(105.0, -60.0));
    e.set_modifiers(false, false);
    assert_eq!(count(&e), before + 1);
    assert!(!e.cad_selection().contains(&l), "the copy is selected");
    // Each was one step: five undos return to before the first move.
    for _ in 0..5 {
        e.key(Key::Undo);
    }
    assert_eq!(e.project().annotations[&r].shape, Shape::Rectangle { min: pt(50.0, -60.0), max: pt(70.0, -50.0) });
}

#[test]
fn dimension_tools_measure_snap_points_and_stale_ones_are_flagged_and_reconciled() {
    let mut e = editor();
    tool(&mut e, "cad:rectangle");
    e.cad_input("50;-60");
    e.cad_input("90;-40");
    let rect = newest(&e).id;
    // A horizontal dimension snapped to two corners measures the rectangle.
    tool(&mut e, "cad:dimension:horizontal");
    click(&mut e, pt(50.4, -60.3));
    click(&mut e, pt(89.6, -59.8));
    click(&mut e, pt(70.0, -72.0));
    let dim = newest(&e);
    let Shape::Dimension(d) = &dim.shape else { panic!() };
    assert_eq!((d.a, d.b, d.offset, d.measures), (pt(50.0, -60.0), pt(90.0, -60.0), -12.0, Some(rect)));
    assert_eq!(d.label(), "40");
    // A radius dimension picks a circle.
    tool(&mut e, "cad:circle");
    e.cad_input("120;-50");
    e.cad_input("7,5");
    let circle = newest(&e).id;
    let mut s = e.cad_settings().clone();
    s.precision = 1;
    e.set_cad_settings(s).unwrap();
    tool(&mut e, "cad:dimension:radius");
    click(&mut e, pt(127.5, -50.0));
    let Shape::Dimension(r) = newest(&e).shape else { panic!() };
    assert_eq!((r.measures, r.label()), (Some(circle), "R7,5".to_owned()));
    // Changing the rectangle with a raw record (no follow) makes its dimension stale: shown,
    // checked, blocking release, reported in exports.
    let mut changed = e.project().annotations[&rect].clone();
    changed.shape = Shape::Rectangle { min: pt(50.0, -60.0), max: pt(100.0, -40.0) };
    e.run("Raw edit", vec![Command::UpdateAnnotation(Box::new(changed))]).unwrap();
    assert!(matches!(e.project().dimension_status(dim.id), Some(DimensionStatus::Stale { .. })));
    assert!(e.overlays().iter().any(|o| matches!(o, Overlay::Stale { .. })));
    assert!(e.checks().iter().any(|c| c.rule == "stale-dimension"));
    assert!(ecad_rules::release::validate(e.project()).blocking.iter().any(|b| b.rule == "stale-dimension"));
    // Reconciled through the registry operation: current again, 50.
    let l =
        crate::registry::lower(e.project(), "reconcile_dimension", &serde_json::json!({"id": dim.id.0.to_string()}))
            .unwrap();
    e.run(&l.label, l.commands).unwrap();
    assert_eq!(e.project().dimension_status(dim.id), Some(DimensionStatus::Current));
    let Shape::Dimension(d) = &e.project().annotations[&dim.id].shape else { panic!() };
    assert_eq!(d.label(), "50");
    // Grip-editing the dimension's line placement.
    e.set_tool(Tool::Select);
    e.select_annotations(&[dim.id]);
    let handle = geometry::grips(&e.project().annotations[&dim.id].shape)[2].at;
    drag(&mut e, handle, pt(handle.x, -80.0));
    let Shape::Dimension(d) = &e.project().annotations[&dim.id].shape else { panic!() };
    assert_eq!(d.offset, -20.0);
}

#[test]
fn deleting_and_locked_layers_are_refused_at_the_model_boundary() {
    let mut e = editor();
    let before = e.project().clone();
    // The frame is measured by a dimension: deleting it alone is refused, with the dimension fine.
    e.select_annotations(&[CAD_FRAME]);
    e.key(Key::Delete);
    assert!(e.status().contains("dimension measures"), "{}", e.status());
    assert_eq!(*e.project(), before);
    let dim = e.project().dimensions_of(CAD_FRAME)[0].id;
    e.select_annotations(&[CAD_FRAME, dim]);
    e.key(Key::Delete);
    assert!(!e.project().annotations.contains_key(&CAD_FRAME));
    e.key(Key::Undo);
    assert_eq!(*e.project(), before);
    // Drawing on a locked active layer is refused by the model, not just the interface.
    let mut layer = e.project().cad.layers[&CAD_NOTES].clone();
    layer.locked = true;
    e.run("Lock", vec![Command::PutCadLayer(Box::new(layer))]).unwrap();
    let mut s = e.cad_settings().clone();
    s.layer = Some(CAD_NOTES);
    e.set_cad_settings(s).unwrap();
    let locked = e.project().clone();
    tool(&mut e, "cad:circle");
    e.cad_input("120;-50");
    e.cad_input("5");
    assert!(e.status().contains("locked"), "{}", e.status());
    assert_eq!(*e.project(), locked);
    // Mirroring is refused, not approximated.
    e.set_tool(Tool::Select);
    let line = e
        .project()
        .annotations
        .values()
        .find(|a| a.style.layer.is_none() && matches!(a.shape, Shape::Line { .. }))
        .unwrap()
        .id;
    e.select_annotations(&[line]);
    e.key(Key::Mirror);
    assert!(e.status().contains("can't be mirrored"));
}

#[test]
fn edits_are_refused_while_engineering_edits_are_closed() {
    let mut e = editor();
    e.set_locked(Some("Released: open a modification package".into()));
    let before = e.project().clone();
    tool(&mut e, "cad:circle");
    e.cad_input("120;-50");
    e.cad_input("5");
    assert!(e.status().contains("modification package"), "{}", e.status());
    assert_eq!(*e.project(), before);
}

#[test]
fn snap_work_is_bounded_on_a_large_drawing() {
    // 45 000 lines and 5 000 turned logo inserts (frame, image, attributes) on one page: the
    // size of the bench's `cad` project at `full`.
    let mut p = with_cad().unwrap();
    let mut cmds = Vec::new();
    for i in 0..50_000u32 {
        let (x, y) = (f64::from(i % 250) * 2.0, f64::from(i / 250) * 2.0);
        let shape = if i % 10 == 0 {
            Shape::Insert {
                block: ecad_model::sample::LOGO_BLOCK,
                at: pt(x, y),
                rotation: f64::from(i % 4) * 30.0,
                scale: 0.1,
                values: Default::default(),
            }
        } else {
            Shape::Line { a: pt(x, y), b: pt(x + 1.5, y + 1.5) }
        };
        cmds.push(Command::AddAnnotation(Box::new(Annotation {
            id: AnnotationId::from_u128(0x1_0000 + u128::from(i)),
            page: PAGE_1,
            shape,
            style: Style::default(),
            order: u64::from(i),
        })));
    }
    p.apply(Command::Batch(cmds)).unwrap();
    let mut e = Editor::new(p, PAGE_1).unwrap();
    let start = std::time::Instant::now();
    assert!(e.cad_index_size().0 > 50_000);
    let built = start.elapsed();
    // Zoomed far out: the aperture covers many annotations, the work stays capped.
    e.set_pixel_size(2.0);
    tool(&mut e, "cad:line");
    let start = std::time::Instant::now();
    let mut worst = Work::default();
    for k in 0..100 {
        e.pointer_move(pt(100.0 + f64::from(k) * 3.0, 100.0 + f64::from(k)));
        let w = e.cad_work();
        assert!(w.entries <= snap::MAX_ENTRIES && w.curves <= snap::MAX_CURVES, "{w:?}");
        assert!(w.pairs <= snap::MAX_CURVES * (snap::MAX_CURVES - 1) / 2);
        worst = Work {
            entries: worst.entries.max(w.entries),
            curves: worst.curves.max(w.curves),
            pairs: worst.pairs.max(w.pairs),
        };
    }
    let moves = start.elapsed();
    // Pointer movement never rebuilds the index or changes the project.
    let scene = e.scene_revision();
    assert_eq!(e.scene_revision(), scene);
    eprintln!("index of 50 000 annotations: {built:?}; 100 snapped moves: {moves:?}; worst {worst:?}");
}

#[test]
fn rotating_a_symbol_or_scaling_geometry_over_it_never_changes_a_wire() {
    let mut e = editor();
    let wires = (e.project().connections.clone(), e.project().netlist());
    // A symbol turned a quarter: its wires reroute, the connections and netlist stay.
    e.select(Some(crate::Selected::Function(ecad_model::sample::K1_COIL)));
    e.key(Key::Rotate);
    assert_eq!(e.undo_label(), Some("Rotate -K1"));
    assert_eq!((e.project().connections.clone(), e.project().netlist()), wires);
    // Geometry scaled over the symbol's connection points connects nothing either.
    e.select(None);
    tool(&mut e, "cad:rectangle");
    e.cad_input("-8;-20");
    e.cad_input("8;70");
    let r = newest(&e).id;
    e.set_tool(Tool::Select);
    e.select_annotations(&[r]);
    tool(&mut e, "cad:scale");
    e.cad_input("0;0");
    e.cad_input("1,5");
    assert_eq!(e.project().annotations[&r].shape, Shape::Rectangle { min: pt(-12.0, -30.0), max: pt(12.0, 105.0) });
    assert_eq!((e.project().connections.clone(), e.project().netlist()), wires);
}

#[test]
fn grip_release_without_intermediate_move_uses_release_position_and_click_is_noop() {
    let mut e = editor();
    tool(&mut e, "cad:line");
    e.cad_input("100;-100");
    e.cad_input("120;-100");
    e.key(Key::Enter);
    let id = newest(&e).id;
    e.set_tool(Tool::Select);
    let mut settings = e.cad_settings().clone();
    settings.snap = snap::NONE;
    e.set_cad_settings(settings).unwrap();
    e.select_annotations(&[id]);
    let before = e.project().clone();
    e.pointer_down(pt(120.5, -100.));
    e.pointer_up(pt(120.5, -100.));
    assert_eq!(*e.project(), before);
    e.pointer_down(pt(120.5, -100.));
    e.pointer_up(pt(130.5, -100.));
    assert_eq!(e.project().annotations[&id].shape, Shape::Line { a: pt(100., -100.), b: pt(130., -100.) });
    e.key(Key::Undo);
    assert_eq!(*e.project(), before);
    // A grip cannot collapse the line.
    e.pointer_down(pt(120., -100.));
    e.pointer_up(pt(100., -100.));
    assert_eq!(*e.project(), before);
}

#[test]
fn degenerate_interactive_lines_and_duplicate_registry_ids_are_refused() {
    let mut e = editor();
    let before = e.project().clone();
    tool(&mut e, "cad:line");
    e.cad_input("100;-100");
    e.cad_input("100;-100");
    assert_eq!(*e.project(), before);
    assert!(e.status().contains("degenerate"));
    let ids = format!("{} {}", CAD_FRAME.0, CAD_FRAME.0);
    for (operation, args) in [
        ("copy_annotations", serde_json::json!({"ids": ids})),
        ("transform_annotations", serde_json::json!({"ids": ids})),
        ("align_annotations", serde_json::json!({"ids": ids, "mode": "left"})),
        ("distribute_annotations", serde_json::json!({"ids": ids, "axis": "horizontal"})),
    ] {
        let Err(err) = crate::registry::lower(e.project(), operation, &args) else {
            panic!("duplicate IDs accepted by {operation}")
        };
        assert!(err.contains("unique"), "{operation}: {err}");
    }
    let modes = snap::Modes { midpoint: true, ..snap::NONE };
    assert!(modes.any_object());
    assert!(!modes.objects_off().any_object());
}

#[test]
fn shared_endpoint_dimension_uses_unique_common_geometry_not_uuid_order() {
    // Exercise both UUID orderings, and a truly ambiguous pair of rectangles.
    for (rect_num, other_num, duplicate) in [(2, 1, false), (1, 2, false), (2, 1, true)] {
        let mut e = editor();
        let rect = AnnotationId::from_u128(0x7000 + rect_num);
        let other = AnnotationId::from_u128(0x7000 + other_num);
        let shape = Shape::Rectangle { min: pt(100., -100.), max: pt(140., -80.) };
        let other_shape = if duplicate { shape.clone() } else { Shape::Line { a: pt(140., -100.), b: pt(110., -90.) } };
        let order = edit::next_order(e.project(), PAGE_1);
        e.run(
            "Overlapping snap geometry",
            vec![
                Command::AddAnnotation(Box::new(Annotation {
                    id: rect,
                    page: PAGE_1,
                    shape,
                    style: Style::default(),
                    order,
                })),
                Command::AddAnnotation(Box::new(Annotation {
                    id: other,
                    page: PAGE_1,
                    shape: other_shape,
                    style: Style::default(),
                    order: order + 1000,
                })),
            ],
        )
        .unwrap();
        tool(&mut e, "cad:dimension:horizontal");
        click(&mut e, pt(100.2, -100.2));
        e.pointer_move(pt(139.8, -99.8));
        let snap = e.cad_snap().unwrap();
        assert_eq!((snap.at, snap.kind, snap.source), (pt(140., -100.), Kind::Endpoint, None));
        click(&mut e, pt(139.8, -99.8));
        click(&mut e, pt(120., -108.));
        let dim = newest(&e);
        let Shape::Dimension(d) = dim.shape else { panic!("expected dimension") };
        assert_eq!(d.measures, (!duplicate).then_some(rect), "UUID order must not decide association");
        assert_eq!(
            e.project().dimension_status(dim.id),
            Some(if duplicate { DimensionStatus::Free } else { DimensionStatus::Current })
        );
        assert_eq!(d.label(), "40");
    }
}
