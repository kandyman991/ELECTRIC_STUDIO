//! C0 acceptance: native CAD through the shared interfaces. MCP sees the CAD queries and
//! proposals only (never the image import, which reads a file); a person approves in the app;
//! invalid geometry and cyclic blocks are refused through every interface.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test-only file

use ecad_editor::session::{Session, UiEvent};
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn call(server: &mut ecad_mcp::Server, name: &str, arguments: Value) -> Value {
    server
        .handle(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":arguments}}))
        .unwrap()
}

#[test]
fn mcp_proposes_cad_edits_and_a_person_applies_them() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let project = ecad_model::sample::with_cad().unwrap();
    ecad_project::save(&project, root).unwrap();
    let original = ecad_project::load(root).unwrap();
    let mut server = ecad_mcp::Server::open(root).unwrap();
    server
        .handle(&json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}))
        .unwrap();
    let tools = server.handle(&json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).unwrap();
    let names: BTreeSet<&str> =
        tools["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    for tool in [
        "list_cad_layers",
        "list_cad_blocks",
        "list_annotations",
        "annotation_details",
        "prepare_add_annotation",
        "prepare_transform_annotations",
        "prepare_copy_annotations",
        "prepare_edit_annotation_grip",
        "prepare_align_annotations",
        "prepare_distribute_annotations",
        "prepare_reconcile_dimension",
        "prepare_detach_dimension",
    ] {
        assert!(names.contains(tool), "{tool}");
    }
    for never in ["add_annotation", "prepare_add_cad_image", "add_cad_image"] {
        assert!(!names.contains(never), "{never}");
    }
    let listed = call(&mut server, "list_annotations", json!({"page": "1"}));
    assert_eq!(listed["result"]["isError"], false, "{listed}");
    assert!(
        listed.to_string().contains("label") && listed.to_string().contains("80"),
        "dimension values are reported: {listed}"
    );
    // A cyclic block and invalid geometry are refused as proposals.
    let cyclic = json!({"record": {"id": ecad_model::sample::LOGO_BLOCK, "name": "Company logo",
        "items": [{"shape": {"type":"insert","block": ecad_model::sample::LOGO_BLOCK, "at":{"x":0,"y":0}}}]}});
    let r = call(&mut server, "prepare_put_cad_block", cyclic);
    assert_eq!(r["result"]["isError"], true, "{r}");
    let r = call(
        &mut server,
        "prepare_add_annotation",
        json!({"page":"1","record":{"shape":{"type":"rectangle","min":{"x":5,"y":5},"max":{"x":5,"y":9}}}}),
    );
    assert_eq!(r["result"]["isError"], true, "{r}");
    // C1 edits are proposals too: an alignment proposal changes nothing by itself.
    let ids = format!("{} {}", ecad_model::sample::CAD_FRAME.0, ecad_model::sample::LOGO_INSERT.0);
    let r = call(&mut server, "prepare_align_annotations", json!({"ids": ids, "mode": "left"}));
    assert_eq!(r["result"]["isError"], false, "{r}");
    assert!(ecad_project::load(root).unwrap() == original);
    let r = call(&mut server, "annotation_details", json!({"id": ecad_model::sample::CAD_FRAME.0.to_string()}));
    assert!(r.to_string().contains("grips"), "{r}");
    // A valid proposal changes nothing until a person approves it in the app.
    let o = project.sheet.origin;
    let r = call(
        &mut server,
        "prepare_add_annotation",
        json!({"page":"1","record":{"shape":{"type":"text","at":{"x":o.x + 20.0,"y":o.y + 60.0},"height":3.5,"value":"Proposed note"}}}),
    );
    assert_eq!(r["result"]["isError"], false, "{r}");
    let id = r["result"]["structuredContent"]["proposal"].as_str().unwrap().to_owned();
    assert!(ecad_project::load(root).unwrap() == original);
    let mut session = Session::open(root).unwrap();
    session.handle(UiEvent::ReviewProposal { id });
    let review = session.frame(None, [0; 3]).review.unwrap();
    assert!(review.other.iter().any(|o| o == "page annotations"), "{:?}", review.other);
    assert!(review.pages.contains(&"1".to_owned()));
    session.handle(UiEvent::ApproveProposal { confirm_safety: false, confirm_global: false });
    assert!(session.frame(None, [0; 3]).review.is_none(), "{}", session.frame(None, [0; 3]).status);
    let applied = ecad_project::load(root).unwrap();
    assert_eq!(applied.annotations.len(), original.annotations.len() + 1);
    assert_eq!(applied.netlist(), original.netlist());
    // The app's CAD panel lists the layers in order and toggles visibility in one step.
    let frame = session.frame(None, [0; 3]);
    let layers: Vec<&str> = frame.cad.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(layers, ["Construction", "Notes", "Logo"]);
    let mut record = frame.cad.layers[1].record.clone();
    record["visible"] = json!(false);
    session.handle(UiEvent::CadOp { op: "put_cad_layer".into(), args: json!({"record": record}) });
    assert!(!session.frame(None, [0; 3]).cad.layers[1].visible);
    session.handle(UiEvent::Key { key: ecad_editor::KeyName::Undo });
    assert!(session.frame(None, [0; 3]).cad.layers[1].visible);
    // The image import isn't an assistant's operation: it reads a file a person names.
    let def = ecad_editor::registry::find("add_cad_image").unwrap();
    assert!(!def.mcp && def.class == ecad_editor::registry::Class::Import);
}
