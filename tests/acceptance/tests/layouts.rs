//! M15: layout persistence and compatibility, invalid input, transaction integrity, the explicit
//! global placement and its authorization, MCP and the CLI. The cumulative retrofit scenario is
//! in `lifecycle/layouts.rs`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test-only file

use ecad_editor::registry;
use ecad_editor::session::{Session, UiEvent};
use ecad_model::panel::{LayoutKind, PanelItemKind};
use ecad_model::{Command, Project};
use serde_json::{Value, json};
use std::path::Path;

fn conveyor() -> Project {
    ecad_model::conveyor::conveyor().unwrap()
}

fn apply(p: &mut Project, op: &str, args: Value) -> Value {
    let l = registry::lower(p, op, &args).unwrap_or_else(|e| panic!("{op}: {e}"));
    p.apply(Command::Batch(l.commands)).unwrap();
    l.result
}

/// The conveyor with a machine layout, the cabinet on it, the motor placed and -W1 routed.
fn routed() -> Project {
    let mut p = conveyor();
    apply(
        &mut p,
        "add_layout_page",
        json!({"kind":"machine","width":6000,"height":3000,"location":"+CONV","name":"M1"}),
    );
    apply(
        &mut p,
        "create_product",
        json!({"kind":"commercial","number":"EX-ENC","manufacturer":"Example","mechanical":"yes"}),
    );
    apply(&mut p, "edit_product", json!({"product":"EX-ENC","field":"width","value":"600"}));
    apply(&mut p, "edit_product", json!({"product":"EX-ENC","field":"height","value":"800"}));
    apply(&mut p, "add_location_product", json!({"location":"+CAB","product":"EX-ENC"}));
    let motor = p.parts[&p.device_by_tag("-M1").unwrap().parts[0].product].number.clone();
    apply(&mut p, "edit_product", json!({"product":motor,"field":"width","value":"250"}));
    apply(&mut p, "edit_product", json!({"product":motor,"field":"height","value":"200"}));
    apply(&mut p, "place_on_layout", json!({"page":"M1","location":"+CAB","x":100,"y":100}));
    apply(&mut p, "place_on_layout", json!({"page":"M1","device":"-M1","x":5000,"y":1000,"rotation":"90"}));
    apply(
        &mut p,
        "set_cable_route",
        json!({"cable":"-W1","page":"M1","points":"700,500 3000,500 3000,1100 5000,1100"}),
    );
    apply(&mut p, "set_cable_lengths", json!({"cable":"-W1","allowance":"500"}));
    p
}

#[test]
fn layouts_persist_as_format_8_and_older_projects_are_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let legacy = conveyor();
    ecad_project::save(&legacy, root).unwrap();
    let format = ecad_project::format_of(root).unwrap();
    assert!(format < ecad_project::FORMAT_LAYOUTS, "a plate-only project keeps its format");
    assert!(!root.join("cable-routes.json").exists());
    let before = std::fs::read_dir(root.join("pages")).unwrap().count();
    let loaded = ecad_project::load(root).unwrap();
    assert_eq!(loaded, legacy);
    ecad_project::save(&loaded, root).unwrap();
    assert_eq!(ecad_project::format_of(root).unwrap(), format);
    assert_eq!(std::fs::read_dir(root.join("pages")).unwrap().count(), before);

    let p = routed();
    ecad_project::save(&p, root).unwrap();
    assert_eq!(ecad_project::format_of(root).unwrap(), ecad_project::FORMAT_LAYOUTS);
    assert!(root.join(".ecad/backup-before-format-8").is_dir());
    let reopened = ecad_project::load(root).unwrap();
    assert_eq!(reopened, p, "layouts, items, rotation, routes and lengths round-trip");
    let w1 = p.cables.values().find(|c| c.tag == "-W1").unwrap().id;
    let l = reopened.cable_length(w1);
    assert_eq!(l.state, "calculated", "{}", l.why);
    assert!((l.route.unwrap() - (2300.0 + 600.0 + 2000.0)).abs() < 1e-9 && (l.total.unwrap() - 5400.0).abs() < 1e-9);
    // Saving again writes the same bytes.
    let first = std::fs::read(root.join("cable-routes.json")).unwrap();
    ecad_project::save(&reopened, root).unwrap();
    assert_eq!(std::fs::read(root.join("cable-routes.json")).unwrap(), first);

    // A layout file in a folder of an older format is refused, never silently dropped.
    let old = tempfile::tempdir().unwrap();
    ecad_project::save(&legacy, old.path()).unwrap();
    std::fs::copy(root.join("cable-routes.json"), old.path().join("cable-routes.json")).unwrap();
    assert!(ecad_project::load(old.path()).is_err());
    // A hand-edited route naming a missing page is refused with its file.
    let text = String::from_utf8(first).unwrap();
    let page = p.cable_routes[&w1].page.unwrap().0.to_string();
    std::fs::write(root.join("cable-routes.json"), text.replace(&page, "00000000-0000-0000-0000-00000000dead"))
        .unwrap();
    let err = ecad_project::load(root);
    assert!(err.is_err(), "a route to a missing page is refused");
}

#[test]
fn invalid_layout_input_is_refused_and_changes_nothing() {
    let p = routed();
    for (op, args) in [
        ("add_layout_page", json!({"kind":"machine","width":-1,"height":100})),
        ("add_layout_page", json!({"kind":"door","width":100,"height":100,"margin":60})),
        ("add_layout_page", json!({"kind":"box","width":100,"height":100})),
        ("set_layout", json!({"page":"M1","kind":"plate","location":"+NOWHERE"})),
        ("place_on_layout", json!({"page":"M1","device":"-NOPE","x":1,"y":1})),
        ("place_on_layout", json!({"page":"M1","device":"-B1","product":"EX-ENC","x":1,"y":1})),
        ("place_on_layout", json!({"page":"M1","device":"-B1","x":"NaN","y":1})),
        ("place_on_layout", json!({"page":"M1","device":"-B1","x":1,"y":1,"rotation":"45"})),
        ("place_on_layout", json!({"page":"M1","location":"+CAB","x":1,"y":1})),
        ("add_rail", json!({"page":"M1","x":1,"y":1,"length":100})),
        ("add_rail", json!({"page":"L1","x":1,"y":1,"length":0})),
        ("set_cable_route", json!({"cable":"-W1","page":"M1","points":"1,1"})),
        ("set_cable_route", json!({"cable":"-W1","page":"M1","points":"1,1 9000,1"})),
        ("set_cable_route", json!({"cable":"-W1","page":"L1","points":"1,1 2,2"})),
        ("set_cable_route", json!({"cable":"-W1","page":"M1","points":"1;1 2,2"})),
        ("set_cable_lengths", json!({"cable":"-W1","allowance":"-5"})),
        ("set_cable_lengths", json!({"cable":"-W99","allowance":"5"})),
        ("place_on_layout", json!({"page":"L1","product":"EX-MS-16","x":1,"y":1})),
        ("align_layout_items", json!({"items":"-M1","edge":"left"})),
        ("move_layout_item", json!({"item":"-B1","x":1})),
    ] {
        let mut q = p.clone();
        let r =
            registry::lower(&q, op, &args).and_then(|l| q.apply(Command::Batch(l.commands)).map_err(|e| e.to_string()));
        assert!(r.is_err(), "{op} {args} was accepted");
        assert_eq!(q, p, "{op}: a refused edit changes nothing");
    }
    // A cable with a route can't be removed until the route is cleared; a location shown on a
    // layout can't be removed.
    let mut q = p.clone();
    let w1 = q.cables.values().find(|c| c.tag == "-W1").unwrap().id;
    assert!(q.apply(Command::RemoveCable(w1)).is_err());
    let cab = q.location_by_designation("+CAB").unwrap();
    assert!(q.apply(Command::RemoveLocation(cab)).is_err());
    // Turning a machine layout with a location item into a plate is refused.
    assert!(
        registry::lower(&q, "set_layout", &json!({"page":"M1","kind":"plate"}))
            .and_then(|l| q.apply(Command::Batch(l.commands)).map_err(|e| e.to_string()))
            .is_err()
    );
    assert_eq!(q, p);
}

#[test]
fn layout_edits_are_one_undo_step_and_never_touch_connectivity() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    ecad_project::save(&routed(), root).unwrap();
    let mut session = Session::open(root).unwrap();
    let before = session.editor().project().clone();
    session.handle(UiEvent::LayoutOp {
        op: "set_cable_route".into(),
        args: json!({"cable":"-W1","page":"M1","points":"700,500 5000,500 5000,1000"}),
    });
    session.handle(UiEvent::LayoutOp { op: "move_layout_item".into(), args: json!({"item":"-M1","rotation":"0"}) });
    let after = session.editor().project().clone();
    assert_ne!(after, before);
    assert_eq!(after.netlist(), before.netlist());
    assert_eq!(after.cables, before.cables);
    assert_eq!(after.devices, before.devices);
    session.handle(UiEvent::Key { key: ecad_editor::KeyName::Undo });
    session.handle(UiEvent::Key { key: ecad_editor::KeyName::Undo });
    assert_eq!(session.editor().project(), &before, "each edit one undo step");
    session.handle(UiEvent::Key { key: ecad_editor::KeyName::Redo });
    session.handle(UiEvent::Key { key: ecad_editor::KeyName::Redo });
    assert_eq!(session.editor().project(), &after);
    // Not a layout edit: refused by the app's layout channel.
    session.handle(UiEvent::LayoutOp { op: "remove_device".into(), args: json!({"tag":"-M1"}) });
    assert_eq!(session.editor().project(), &after);
    // Cross-probing: from the motor's drawing to its place on the machine, and back.
    let m1 = after.device_by_tag("-M1").unwrap().id;
    session.handle(UiEvent::ShowOnLayout { device: m1 });
    let frame = session.frame(None, [0; 3]);
    assert_eq!(after.pages[&frame.page].name, "M1");
    let layout = frame.layout.as_ref().unwrap();
    assert_eq!(layout.kind, "machine");
    assert!(layout.cables.iter().any(|c| c.starts_with("-W1 ")), "{:?}", layout.cables);
    session.handle(UiEvent::ShowInSchematic { device: m1 });
    let frame = session.frame(None, [0; 3]);
    assert!(!after.panels.contains_key(&frame.page), "a schematic page");
    assert!(after.functions_of(m1).any(|f| f.page == frame.page));
}

#[test]
fn placing_not_placed_equipment_is_global_previewed_and_never_automatic() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut p = conveyor();
    apply(&mut p, "set_layout", json!({"page":"L1","location":"+CAB.P"}));
    apply(&mut p, "create_product", json!({"kind":"commercial","number":"EX-RELAY","manufacturer":"Example"}));
    apply(&mut p, "edit_product", json!({"product":"EX-RELAY","field":"width","value":"18"}));
    apply(&mut p, "edit_product", json!({"product":"EX-RELAY","field":"height","value":"80"}));
    // A device that belongs on the plate, by its location.
    let id = ecad_model::DeviceId::new();
    let product = p.parts.values().find(|x| x.number == "EX-RELAY").unwrap().id;
    let device = ecad_model::Device {
        location: p.location_by_designation("+CAB.P"),
        parts: vec![ecad_model::PartRef::to(product, 1)],
        ..ecad_model::Device::new(id, "-K20", "Spare relay")
    };
    p.apply(Command::AddDevice(device)).unwrap();
    ecad_project::save(&p, root).unwrap();
    assert!(p.not_placed().iter().any(|(d, page)| *d == id && page.is_some()));
    let before = p.panel_items.clone();
    // Opening the project, checking it, or regenerating never places anything.
    let reopened = ecad_project::load(root).unwrap();
    let _ = ecad_rules::check(&reopened);
    assert_eq!(reopened.panel_items, before);
    // Trusted automation can't apply it; a dry run changes nothing.
    assert_eq!(registry::find("place_unplaced").unwrap().class.automation(), None);
    let cli = ecad_editor::change::Actor::Cli {
        user: "ci".into(),
        host: "h".into(),
        command: "ecad".into(),
        version: "0".into(),
    };
    assert!(ecad_editor::change::automate(root, "place_unplaced", &json!({}), true, cli.clone()).is_err());
    let dry = ecad_editor::change::automate(root, "place_unplaced", &json!({}), false, cli).unwrap();
    assert!(dry.record.is_none());
    assert_eq!(ecad_project::load(root).unwrap().panel_items, before);
    // The app previews it; confirming places only the new device, nothing else moves.
    let mut session = Session::open(root).unwrap();
    session.handle(UiEvent::LayoutOp { op: "place_unplaced".into(), args: json!({"page":"L1"}) });
    let frame = session.frame(None, [0; 3]);
    let preview = frame.structure_change.as_ref().unwrap_or_else(|| panic!("previewed: {}", frame.status));
    assert!(format!("{preview:?}").contains("-K20"), "{preview:?}");
    assert_eq!(session.editor().project().panel_items, before, "nothing before confirmation");
    session.handle(UiEvent::ConfirmStructureChange);
    let placed = session.editor().project().clone();
    assert!(placed.panel_item_of(id).is_some());
    for (k, item) in &before {
        assert_eq!(&placed.panel_items[k], item, "no existing item moved");
    }
    let item = placed.panel_item_of(id).unwrap();
    assert!(placed.mounting_rail(item).is_some());
    assert!(!placed.layout_findings().iter().any(|f| f.blocking || f.rule == "layout-clearance"));
}

fn mcp(server: &mut ecad_mcp::Server, id: u64, method: &str, params: Value) -> Value {
    server.handle(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})).unwrap()
}

#[test]
fn assistants_read_layouts_and_only_propose_changes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    ecad_project::save(&routed(), root).unwrap();
    let original = ecad_project::load(root).unwrap();
    let mut server = ecad_mcp::Server::open(root).unwrap();
    mcp(&mut server, 0, "initialize", json!({"protocolVersion":"2025-06-18"}));
    server.handle(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    let tools = mcp(&mut server, 1, "tools/list", json!({}));
    let names: Vec<&str> =
        tools["result"]["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
    for name in [
        "layout_status",
        "layout_items",
        "cable_lengths",
        "prepare_place_on_layout",
        "prepare_place_unplaced",
        "prepare_set_cable_route",
    ] {
        assert!(names.contains(&name), "{name}");
    }
    let status = mcp(&mut server, 2, "tools/call", json!({"name":"cable_lengths","arguments":{}}));
    assert_eq!(status["result"]["isError"], false, "{status}");
    let text = status["result"]["structuredContent"].to_string();
    assert!(text.contains("\"-W1\"") && text.contains("calculated"), "{text}");
    let proposal = mcp(
        &mut server,
        3,
        "tools/call",
        json!({"name":"prepare_set_cable_route","arguments":{"cable":"-W1","page":"M1","points":"700,500 5000,500 5000,1000"}}),
    );
    assert_eq!(proposal["result"]["isError"], false, "{proposal}");
    assert_eq!(ecad_project::load(root).unwrap(), original, "an assistant only proposes");
    let global = mcp(&mut server, 4, "tools/call", json!({"name":"prepare_place_unplaced","arguments":{}}));
    // Nothing to place on the conveyor: refused with the reason, nothing stored.
    assert_eq!(global["result"]["isError"], true, "{global}");
    assert_eq!(ecad_project::load(root).unwrap(), original);
}

#[test]
fn the_cli_reports_layouts_and_previews_without_applying() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    ecad_project::save(&routed(), root).unwrap();
    let p = ecad_project::load(root).unwrap();
    let s = registry::query(&p, "layout_status", &json!({})).unwrap();
    assert!(
        s["layouts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["page"] == "M1" && l["kind"] == "machine" && l["location"] == "+CONV")
    );
    let items = registry::query(&p, "layout_items", &json!({"page":"M1"})).unwrap();
    let motor = items["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["what"].as_str().is_some_and(|w| w.ends_with("-M1")))
        .unwrap();
    assert_eq!(motor["rotation"], 90);
    assert_eq!(motor["min"], json!([5000.0, 1000.0]));
    assert_eq!(motor["max"], json!([5200.0, 1250.0]), "a quarter turn swaps 250 x 200");
    let cli = ecad_editor::change::Actor::Cli {
        user: "ci".into(),
        host: "h".into(),
        command: "ecad".into(),
        version: "0".into(),
    };
    let done =
        ecad_editor::change::automate(root, "move_layout_item", &json!({"item":"-M1","x":4000}), false, cli).unwrap();
    assert!(done.record.is_none(), "a dry run");
    assert_eq!(ecad_project::load(root).unwrap(), p);
    let _ = (LayoutKind::Plate, PanelItemKind::Rail, Path::new("."));
}
