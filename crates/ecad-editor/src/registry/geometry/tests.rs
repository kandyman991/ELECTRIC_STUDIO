use super::super::{find, lower_with, query_with};
use super::*;
use ecad_model::conveyor::conveyor;
use ecad_model::{Graphic, Point};

fn ctx() -> Context {
    Context::default()
}

fn apply(p: &mut Project, name: &str, args: Value) -> Result<Value, String> {
    let l = lower_with(&ctx(), p, name, &args)?;
    p.apply(Command::Batch(l.commands)).map_err(|e| e.to_string())?;
    Ok(l.result)
}

/// A symbol drawings use, with a point to move.
fn used(p: &Project) -> SymbolDef {
    let mut counts: BTreeMap<&SymbolId, usize> = BTreeMap::new();
    for f in p.functions.values() {
        *counts.entry(&f.symbol).or_default() += 1;
    }
    let id = counts
        .iter()
        .filter(|(id, _)| p.symbols[*id].connection_points.len() >= 2 && !p.symbols[*id].bridged)
        .max_by_key(|(_, n)| **n)
        .unwrap()
        .0;
    p.symbols[*id].clone()
}

#[test]
fn classes_and_assistant_exposure_are_as_designed() {
    assert_eq!(find("update_symbol").unwrap().class, Class::Replace);
    assert_eq!(find("duplicate_symbol").unwrap().class, Class::Global);
    assert_eq!(find("set_product_geometry").unwrap().class, Class::Edit);
    assert!(!find("preview_geometry_import").unwrap().mcp, "file reading is a person's act");
}

#[test]
fn a_graphical_change_of_a_used_symbol_applies_directly_and_keeps_connectivity() {
    let mut p = conveyor().unwrap();
    let before = p.netlist();
    let mut def = used(&p);
    def.graphics.push(Graphic::Rectangle { min: Point::new(-1.0, -1.0), max: Point::new(1.0, 1.0) });
    let preview = query_with(&ctx(), &p, "symbol_impact", &json!({ "record": def })).unwrap();
    assert_eq!(preview["graphical_only"], json!(true));
    apply(&mut p, "update_symbol", json!({ "record": def })).unwrap();
    assert_eq!(p.symbols[&def.id], def);
    assert_eq!(p.netlist(), before);
}

#[test]
fn moving_a_used_point_needs_the_previewed_digest_and_keeps_identities() {
    let mut p = conveyor().unwrap();
    let before = p.clone();
    let mut def = used(&p);
    def.connection_points[0].at.x += 2.5;
    let args = json!({ "record": def });
    let e = lower_with(&ctx(), &p, "update_symbol", &args).unwrap_err();
    assert!(e.contains("confirm digest"), "{e}");
    let preview = query_with(&ctx(), &p, "symbol_impact", &args).unwrap();
    assert_eq!(preview["consequential"], json!(true));
    assert!(!preview["drawings"].as_array().unwrap().is_empty());
    assert_eq!(p, before, "nothing changes before confirmation");
    let wrong = json!({ "record": def, "confirm": "0".repeat(64) });
    assert!(lower_with(&ctx(), &p, "update_symbol", &wrong).is_err());
    let digest = preview["digest"].as_str().unwrap();
    let mut changed_edit = def.clone();
    changed_edit.description.push_str(" (changed after review)");
    assert!(lower_with(&ctx(), &p, "update_symbol", &json!({ "record": changed_edit, "confirm": digest })).is_err());
    let mut changed_project = p.clone();
    let mut other = changed_project.symbols.values().find(|s| s.id != def.id).unwrap().clone();
    other.description.push_str(" (unrelated project edit)");
    changed_project.symbols.insert(other.id.clone(), other);
    assert!(
        lower_with(&ctx(), &changed_project, "update_symbol", &json!({ "record": def, "confirm": digest })).is_err()
    );
    let names: Vec<_> = p.connections.values().map(|c| (c.from.clone(), c.to.clone())).collect();
    apply(&mut p, "update_symbol", json!({ "record": def, "confirm": digest })).unwrap();
    let after: Vec<_> = p.connections.values().map(|c| (c.from.clone(), c.to.clone())).collect();
    assert_eq!(names, after, "connections keep their point identities");
}

#[test]
fn removed_used_points_and_ambiguous_renames_are_refused() {
    let p = conveyor().unwrap();
    let def = used(&p);
    let mut removed = def.clone();
    removed.connection_points.remove(0);
    let e = lower_with(&ctx(), &p, "update_symbol", &json!({ "record": removed })).unwrap_err();
    assert!(e.contains("unresolved") || e.contains("in use") || e.contains("removed"), "{e}");
    if def.connection_points.len() >= 2 {
        let (a, b) = (def.connection_points[0].name.clone(), def.connection_points[1].name.clone());
        let mut renamed = def.clone();
        renamed.connection_points[0].name = "X".into();
        renamed.connection_points[1].name = "Y".into();
        let both = json!({ "record": renamed, "remap": { a.clone(): "X", b: "X" } });
        assert!(lower_with(&ctx(), &p, "update_symbol", &both).is_err());
    }
}

#[test]
fn duplicating_a_symbol_adds_an_independent_copy() {
    let mut p = conveyor().unwrap();
    let def = used(&p);
    apply(&mut p, "duplicate_symbol", json!({ "symbol": def.id.0, "id": "COPY-1" })).unwrap();
    assert_eq!(p.symbols[&SymbolId::new("COPY-1")].graphics, def.graphics);
    assert!(lower_with(&ctx(), &p, "duplicate_symbol", &json!({ "symbol": def.id.0, "id": "copy-1" })).is_err());
    assert!(lower_with(&ctx(), &p, "duplicate_symbol", &json!({ "symbol": def.id.0, "id": "../x" })).is_err());
}

#[test]
fn product_geometry_is_an_asset_and_fields_change_only_when_asked() {
    let mut p = conveyor().unwrap();
    let id = *p.parts.keys().next().unwrap();
    let before = p.parts[&id].clone();
    let items: Vec<_> = p.panel_items.values().map(|i| (i.id, i.at)).collect();
    let g = ComponentGeometry {
        footprint: component::View {
            items: vec![ecad_model::cad::Item {
                shape: ecad_model::cad::Shape::Rectangle { min: Point::ZERO, max: Point::new(45.0, 90.0) },
                style: ecad_model::cad::Style::default(),
            }],
        },
        mounting: component::MountingGeometry {
            kind: Some(ecad_model::product::Mounting::DinRail35),
            rail_axis: Some(45.0),
            holes: Vec::new(),
        },
        depth: Some(75.0),
        ..ComponentGeometry::default()
    };
    let g = serde_json::to_value(&g).unwrap();
    let r = apply(&mut p, "set_product_geometry", json!({ "product": id.0.to_string(), "record": g })).unwrap();
    let part = &p.parts[&id];
    assert_eq!((part.width, part.height, part.depth), (before.width, before.height, before.depth), "fields unchanged");
    assert_eq!(part.geometry_asset().unwrap().sha256, r["sha256"].as_str().unwrap());
    assert!(p.product_geometry(id).unwrap().is_some());
    assert!(r["unresolved"].as_array().unwrap().iter().any(|u| u.as_str().unwrap().contains("clearance")));
    apply(&mut p, "set_product_geometry", json!({ "product": id.0.to_string(), "record": g, "fields": "yes" }))
        .unwrap();
    let part = &p.parts[&id];
    assert_eq!((part.width, part.height, part.depth), (Some(45.0), Some(90.0), Some(75.0)));
    assert_eq!(part.clearances, before.clearances, "not stated, not invented");
    assert_eq!(part.assets.iter().filter(|a| a.role == component::ROLE).count(), 1);
    let after: Vec<_> = p.panel_items.values().map(|i| (i.id, i.at)).collect();
    assert_eq!(items, after, "installed equipment keeps its position");
    let bad = json!({ "schema": "other/1" });
    assert!(
        lower_with(&ctx(), &p, "set_product_geometry", &json!({ "product": id.0.to_string(), "record": bad })).is_err()
    );
}
