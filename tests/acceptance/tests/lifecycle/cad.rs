//! C0 acceptance in the cumulative conveyor scenario: native CAD geometry on the released and
//! installed M13/M14 conveyor, inside a modification package. Layers, a company logo block with
//! an image and attributes on every schematic page, notes, a hatch and dimensions, all through
//! the registry. Nothing electrical, no identifier, layout, documentation page or numbering
//! changes; the geometry survives save, reopen, archive, restore, baselines and release; undo
//! and redo are byte-exact; failure paths change nothing.

use super::*;
use ecad_model::PageId;
use ecad_model::cad::Shape;
use std::collections::BTreeMap;

fn engineering_files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    files(root).into_iter().filter(|(p, _)| !p.starts_with(".ecad")).collect()
}

/// A page file without its annotations: what C0 must leave byte-identical in meaning.
fn without_annotations(bytes: &[u8]) -> serde_json::Value {
    let mut v: Value = serde_json::from_slice(bytes).unwrap();
    if let Some(map) = v.as_object_mut() {
        map.remove("annotations");
    }
    v
}

fn schematic_pages(p: &Project) -> Vec<PageId> {
    p.pages_in_order()
        .into_iter()
        .filter(|pg| !p.panels.contains_key(&pg.id) && !p.is_document_page(pg.id))
        .map(|pg| pg.id)
        .collect()
}

#[test]
fn native_cad_geometry_on_the_installed_conveyor_changes_nothing_electrical() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    prepared_retrofit_original(root);
    edit(root, &[("generate_documentation", json!({}))]).unwrap();
    let (release0, _) = initial_as_built(root);
    let installed = ecad_project::load(root).unwrap();
    let installed_files = engineering_files(root);
    lifecycle::open_package(root, &person(), "Drawing annotations", "Company logo and notes").unwrap();

    // 1. Layers and the company logo block (image, frame, attributes), then the logo on every
    // schematic page and notes, a hatch and dimensions on the first one.
    let outside = tempfile::tempdir().unwrap();
    let logo_png = outside.path().join("logo.png");
    std::fs::write(&logo_png, ecad_model::sample::LOGO_PNG).unwrap();
    let pages = schematic_pages(&installed);
    let first = installed.page(pages[0]).unwrap().name.clone();
    let o = installed.sheet.origin;
    let at = |x: f64, y: f64| json!({"x": o.x + x, "y": o.y + y});
    let results = edit(
        root,
        &[
            ("put_cad_layer", json!({"record":{"name":"Logo","color":[20,40,140],"line_weight":35,"order":20}})),
            ("put_cad_layer", json!({"record":{"name":"Notes","color":[200,30,30],"line_style":"dashed","line_weight":25,"order":10}})),
            ("add_cad_image", json!({"page": first, "file": logo_png.to_str().unwrap(), "x": "0", "y": "0", "width": "32"})),
        ],
    )
    .unwrap();
    let image_annotation = results[2]["annotation"].as_str().unwrap().to_owned();
    let object = results[2]["object"].as_str().unwrap().to_owned();
    // The image was placed to copy it into the store; the block uses it, then the placement
    // goes (the object stays because the block references it).
    let logo = json!({
        "name": "Company logo",
        "items": [
            {"shape": {"type":"rectangle","min":{"x":0.0,"y":0.0},"max":{"x":60.0,"y":20.0}}},
            {"shape": {"type":"image","min":{"x":2.0,"y":2.0},"width":32.0,"height":16.0,"object":object,"pixels":[8,4]}}
        ],
        "attributes": {
            "COMPANY": {"at":{"x":36.0,"y":12.0},"height":3.5,"default":"Example","prompt":"Company"},
            "DRAWN": {"at":{"x":36.0,"y":5.0},"height":2.5,"default":"","prompt":"Drawn by"}
        }
    });
    let results = edit(root, &[("put_cad_block", json!({"record": logo}))]).unwrap();
    let block = results[0]["block"].as_str().unwrap().to_owned();
    let p = ecad_project::load(root).unwrap();
    let layer = |name: &str| p.cad.layers.values().find(|l| l.name == name).unwrap().id;
    let (logo_layer, notes) = (layer("Logo"), layer("Notes"));
    let mut ops: Vec<(&str, Value)> = vec![("remove_annotations", json!({"ids": image_annotation}))];
    for page in &pages {
        let name = p.page(*page).unwrap().name.clone();
        ops.push((
            "add_annotation",
            json!({"page": name, "record": {"shape": {"type":"insert","block":block,"at":at(345.0, 25.0),
                "values":{"DRAWN":"Engineer"}}, "style": {"layer": logo_layer}}}),
        ));
    }
    let note = |shape: Value| {
        ("add_annotation", json!({"page": first, "record": {"shape": shape, "style": {"layer": notes}}}))
    };
    ops.push(note(json!({"type":"rectangle","min":at(300.0, 200.0),"max":at(380.0, 240.0)})));
    ops.push(note(json!({"type":"text","at":at(300.0, 245.0),"height":3.5,"value":"Retrofit area"})));
    ops.push(note(json!({"type":"hatch","boundary":[at(305.0,205.0),at(325.0,205.0),at(325.0,215.0),at(305.0,215.0)],"fill":{"type":"lines","angle":45.0,"spacing":2.0}})));
    ops.push(note(json!({"type":"dimension","kind":"horizontal","a":at(300.0, 200.0),"b":at(380.0, 200.0),"offset":-8.0,"text_height":2.5})));
    ops.push(note(json!({"type":"circle","center":at(360.0, 225.0),"radius":6.0})));
    ops.push(note(json!({"type":"arc","center":at(340.0, 225.0),"radius":6.0,"start":0.0,"end":180.0})));
    ops.push(note(json!({"type":"polyline","points":[at(300.0,250.0),at(310.0,255.0),at(320.0,250.0)]})));
    ops.push(note(json!({"type":"line","a":at(300.0,195.0),"b":at(380.0,195.0)})));
    edit(root, &ops).unwrap();
    let annotated = ecad_project::load(root).unwrap();
    assert_eq!(annotated.annotations.len(), pages.len() + 8);
    assert_eq!(ecad_project::format_of(root).unwrap(), ecad_project::FORMAT_CAD);

    // 2. Nothing electrical, no identifier, layout, documentation page or numbering changed.
    assert_eq!(annotated.netlist(), installed.netlist());
    assert_eq!(annotated.devices, installed.devices);
    assert_eq!(annotated.terminals, installed.terminals);
    assert_eq!(annotated.nodes, installed.nodes);
    assert_eq!(annotated.connections, installed.connections);
    assert_eq!(annotated.undrawn, installed.undrawn);
    assert_eq!(annotated.cables, installed.cables);
    assert_eq!(annotated.numbering, installed.numbering);
    assert_eq!(annotated.panel_items, installed.panel_items);
    assert_eq!(annotated.requirements, installed.requirements);
    assert_eq!(annotated.template_instances, installed.template_instances);
    assert_eq!(annotated.documentation.pages, installed.documentation.pages);
    let now = engineering_files(root);
    for (file, bytes) in &installed_files {
        if file.starts_with("pages") {
            assert_eq!(without_annotations(&now[file]), without_annotations(bytes), "{file:?}: only annotations added");
        } else if !["project.json", "cad.json"].iter().any(|f| file.ends_with(f)) && !file.starts_with("objects") {
            assert_eq!(&now[file], bytes, "{file:?} unchanged");
        }
    }

    // 3. Moving the logo block exactly onto a connection point connects nothing.
    let f = annotated.functions_on(pages[0]).next().unwrap();
    let cp = annotated.symbol(&f.symbol).unwrap().connection_points[0].name.clone();
    let (point, _) = annotated.connection_point(&ecad_model::ConnectionRef::new(f.id, &cp)).unwrap();
    let insert = annotated
        .annotations_on(pages[0])
        .into_iter()
        .find(|a| matches!(a.shape, Shape::Insert { .. }))
        .unwrap()
        .clone();
    let Shape::Insert { at: from, .. } = insert.shape else { unreachable!() };
    edit(
        root,
        &[(
            "transform_annotations",
            json!({"ids": insert.id.0.to_string(), "dx": (point.x - from.x).to_string(), "dy": (point.y - from.y).to_string()}),
        )],
    )
    .unwrap();
    let moved = ecad_project::load(root).unwrap();
    assert_eq!(moved.netlist(), installed.netlist(), "a block over a connection point connects nothing");
    assert_eq!(
        (moved.connections.clone(), moved.undrawn.clone()),
        (installed.connections.clone(), installed.undrawn.clone())
    );

    // 4. Failure paths: each refused before anything is planned; the project unchanged.
    let before = ecad_project::load(root).unwrap();
    let refused = |ops: &[(&str, Value)]| {
        let p = ecad_project::load(root).unwrap();
        for (op, args) in ops {
            assert!(registry::lower(&p, op, args).is_err(), "{op} {args}");
        }
    };
    let cyclic = json!({"record": {"id": block, "name": "Company logo", "items": [{"shape": {"type":"insert","block":block,"at":{"x":0,"y":0}}}]}});
    refused(&[
        ("put_cad_block", cyclic),
        (
            "add_annotation",
            json!({"page": first, "record": {"shape": {"type":"circle","center":{"x":0,"y":0},"radius":-1.0}}}),
        ),
        (
            "add_annotation",
            json!({"page": first, "record": {"shape": {"type":"line","a":{"x":1e12,"y":0},"b":{"x":0,"y":0}}}}),
        ),
        (
            "add_annotation",
            json!({"page": first, "record": {"shape": {"type":"image","min":{"x":0,"y":0},"width":10,"height":10,"object":"0".repeat(64),"pixels":[8,4]}}}),
        ),
        ("remove_cad_block", json!({"block": "Company logo"})),
        ("remove_cad_layer", json!({"layer": "Notes"})),
    ]);
    let mut huge = Vec::new();
    for i in 0..(ecad_model::cad::limits::POINTS + 1) {
        huge.push(json!({"x": i as f64 * 0.01, "y": 0.0}));
    }
    refused(&[("add_annotation", json!({"page": first, "record": {"shape": {"type":"polyline","points":huge}}}))]);
    let not_png = outside.path().join("not-an-image.png");
    std::fs::write(&not_png, b"not a png").unwrap();
    refused(&[(
        "add_cad_image",
        json!({"page": first, "file": not_png.to_str().unwrap(), "x":"0","y":"0","width":"10"}),
    )]);
    // A locked layer refuses edits on it.
    edit(root, &[("put_cad_layer", json!({"record": {"id": notes, "name":"Notes","color":[200,30,30],"line_style":"dashed","line_weight":25,"order":10,"locked":true}}))]).unwrap();
    let locked = ecad_project::load(root).unwrap();
    let on_notes: Vec<String> =
        locked.annotations.values().filter(|a| a.style.layer == Some(notes)).map(|a| a.id.0.to_string()).collect();
    assert!(registry::lower(&locked, "remove_annotations", &json!({"ids": on_notes.join(" ")})).is_err());
    let after_lock = ecad_project::load(root).unwrap();
    assert_eq!(after_lock.annotations, before.annotations, "refused operations changed nothing");
    assert!(after_lock.cad.blocks == before.cad.blocks && after_lock.devices == before.devices);

    // 5. Exports keep the geometry; nothing engineering-relevant is silently dropped.
    let p = ecad_project::load(root).unwrap();
    let svg = ecad_view::page_svg(&p, pages[0]).unwrap();
    // At the sheet's physical size (the conveyor's sheets are A2).
    let (lo, hi) = p.sheet.bounds();
    assert!(svg.contains(&format!("width=\"{}mm\" height=\"{}mm\"", hi.x - lo.x, hi.y - lo.y)), "{}", &svg[..300]);
    assert_eq!(svg.matches("data:image/png;base64,").count(), 1);
    let dxf = ecad_view::page_dxf(&p, pages[0]).unwrap();
    let back = cadcraft_free::read(&dxf);
    assert!(back.contains("CAD_Company_logo") && back.contains("Engineer") && back.contains("Notes"));
    let notes_out = ecad_view::export_notes(&p, ecad_view::Formats::ALL).unwrap();
    assert!(notes_out.iter().any(|n| n.contains("frame in drawings.pdf")), "{notes_out:?}");

    // 6. Byte-exact undo and redo of a CAD edit in the app.
    let before_undo = engineering_files(root);
    let mut session = ecad_editor::session::Session::open(root).unwrap();
    session.handle(ecad_editor::session::UiEvent::CadOp {
        op: "add_annotation".into(),
        args: json!({"page": first, "record": {"shape": {"type":"text","at":at(20.0, 40.0),"height":3.5,"value":"Undo me"}}}),
    });
    session.handle(ecad_editor::session::UiEvent::Save);
    assert_ne!(engineering_files(root), before_undo);
    session.handle(ecad_editor::session::UiEvent::Key { key: ecad_editor::KeyName::Undo });
    session.handle(ecad_editor::session::UiEvent::Save);
    let filter = |m: BTreeMap<PathBuf, Vec<u8>>| -> BTreeMap<PathBuf, Vec<u8>> {
        m.into_iter().filter(|(f, _)| f.starts_with("pages") || f.ends_with("cad.json")).collect()
    };
    assert_eq!(filter(engineering_files(root)), filter(before_undo.clone()), "undo restores the bytes");
    session.handle(ecad_editor::session::UiEvent::Key { key: ecad_editor::KeyName::Redo });
    session.handle(ecad_editor::session::UiEvent::Save);
    assert_eq!(ecad_project::load(root).unwrap().annotations.len(), p.annotations.len() + 1);
    session.handle(ecad_editor::session::UiEvent::Key { key: ecad_editor::KeyName::Undo });
    session.handle(ecad_editor::session::UiEvent::Save);
    drop(session);

    // 7. Deterministic save and reopen, archive and restore with the image object, the change
    // report (graphics only), release, and the original baseline without any of it.
    let p = ecad_project::load(root).unwrap();
    let copy = tempfile::tempdir().unwrap();
    ecad_project::save(&p, copy.path()).unwrap();
    let again = tempfile::tempdir().unwrap();
    ecad_project::save(&ecad_project::load(copy.path()).unwrap(), again.path()).unwrap();
    for f in ecad_project::store::project_files(copy.path()).unwrap() {
        assert_eq!(std::fs::read(copy.path().join(&f)).unwrap(), std::fs::read(again.path().join(&f)).unwrap(), "{f}");
    }
    let zip = outside.path().join("conveyor.zip");
    let restored = outside.path().join("restored");
    ecad_editor::archive::archive(root, &zip).unwrap();
    ecad_editor::archive::restore(&zip, &restored).unwrap();
    let back = ecad_project::load(&restored).unwrap();
    assert_eq!((back.annotations.clone(), back.cad.clone()), (p.annotations.clone(), p.cad.clone()));
    assert!(back.objects.contains_key(&object) && back.missing_objects().is_empty());
    let (_, baseline) = lifecycle::load_baseline(root, &release0).unwrap();
    assert!(baseline.annotations.is_empty() && baseline.cad.is_empty());
    let sources =
        ecad_editor::report::Sources { from: "installed".into(), to: "annotated".into(), ..Default::default() };
    let report = ecad_editor::report::change_report(&baseline, &p, &sources, &Quiet).unwrap();
    assert!(report.physical.is_empty(), "graphics need no physical work: {:?}", report.physical);
    let impact = ecad_editor::change::compare(&baseline, &p, &Quiet).unwrap();
    assert!(impact.devices.is_empty() && impact.wires.is_empty(), "no electrical impact");
    assert!(impact.other.iter().any(|o| o == "page annotations") && impact.pages.len() >= pages.len());
    assert_ne!(p.content_hash().unwrap(), baseline.content_hash().unwrap(), "annotations are content");
    // The change report document lists the drawing changes: it is the one document to
    // regenerate (M14 keeps the others byte for byte).
    let regenerated = edit(root, &[("generate_documentation", json!({}))]).unwrap().remove(0);
    let updated: Vec<&str> = regenerated["updated"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert!(
        updated.iter().all(|u| u.starts_with("change-report")
            || u.starts_with("consistency")
            || u.starts_with("contents")
            || u.starts_with("cover")),
        "{updated:?}"
    );
    let released = approve_and_release(root);
    let (_, released_project) = lifecycle::load_baseline(root, &released).unwrap();
    assert_eq!(released_project.annotations, p.annotations, "released baselines carry the geometry");
    assert!(released_project.objects.contains_key(&object));
}

/// DXF text, for substring checks (no CADCraft types in the acceptance tests).
mod cadcraft_free {
    pub fn read(dxf: &str) -> String {
        dxf.to_owned()
    }
}
