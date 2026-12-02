//! M16 acceptance in the cumulative conveyor scenario: the released and installed M13/M14/M15
//! conveyor gets a second conveyor zone from the reusable zone module, inside a modification
//! package; products are selected for it, its schematics generated, the documentation
//! regenerated and its equipment offered for placement. Nothing installed is renumbered,
//! moved, relabelled or rewired, and the original baseline still restores.

use super::*;
use ecad_editor::change::OpCall;
use ecad_model::{DeviceId, Endpoint};
use std::collections::BTreeMap;

#[path = "../support/conveyor_zone.rs"]
mod conveyor_zone;

const ZONE: uuid::Uuid = uuid::Uuid::from_u128(0x1630);

fn node(p: &Project, name: &str) -> Endpoint {
    let found: Vec<_> = p.nodes.values().filter(|n| n.name == name).collect();
    assert_eq!(found.len(), 1, "{name}");
    Endpoint::Node(found[0].id)
}

fn terminal(p: &Project, tag: &str, designation: &str) -> Endpoint {
    let device = p.device_by_tag(tag).unwrap().id;
    let t = p.terminals.values().find(|t| t.device == device && t.designation == designation).unwrap();
    Endpoint::Terminal(t.id)
}

fn engineering_files(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    files(root).into_iter().filter(|(p, _)| !p.starts_with(".ecad")).collect()
}

#[test]
fn a_second_zone_from_the_module_retrofits_the_installed_conveyor_without_touching_it() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    // 1. The M13 generated, verified conveyor with its documentation set, released and installed.
    prepared_retrofit_original(root);
    edit(root, &[("generate_documentation", json!({}))]).unwrap();
    let (release0, _) = initial_as_built(root);
    let installed = ecad_project::load(root).unwrap();
    let installed_files: BTreeMap<PathBuf, Vec<u8>> = engineering_files(root).into_iter().collect();

    // 2. A package, then the zone: five spare PLC inputs allocated, the module instantiated with
    // its interfaces bound to the installed supply, safety commands and those inputs.
    lifecycle::open_package(root, &person(), "Second conveyor zone", "Retrofit from the zone module").unwrap();
    let (zone, _) = conveyor_zone::fixture();
    let mut scratch = ecad_project::load(root).unwrap();
    let mut calls: Vec<OpCall> = Vec::new();
    // The PLC has no spare inputs beyond those reserved for M13's extension: the zone gets its
    // own (synthetic, generic) input card, whose channels take the next free addresses.
    let card = uuid::Uuid::from_u128(0x1640);
    let mut card_template = conveyor_zone::io_card();
    card_template.devices.get_mut("A").unwrap().description = "Zone 2 inputs".into();
    retrofit::operation(
        &mut scratch,
        &mut calls,
        "instantiate_circuit",
        json!({"record":{"template":card_template,"id":card,"configuration":{}}}),
    );
    retrofit::operation(&mut scratch, &mut calls, "generate_circuit_schematic", json!({"instance":card}));
    let io = scratch.template_instances[&card].clone();
    let inputs: Vec<(&str, Endpoint)> =
        ["plc_forward_on", "plc_reverse_on", "plc_protector_ok", "plc_infeed", "plc_outfeed"]
            .into_iter()
            .enumerate()
            .map(|(n, i)| (i, Endpoint::Terminal(io.terminal_id("A", &format!("t{:02}", n + 1)))))
            .collect();
    let bindings: BTreeMap<&str, Endpoint> = [
        ("l1", node(&scratch, "J12582928")),
        ("l2", terminal(&scratch, "-Q0", "4")),
        ("l3", terminal(&scratch, "-Q0", "6")),
        ("pe", node(&scratch, "PE")),
        ("m", node(&scratch, "M")),
        ("l_plus_protector", node(&scratch, "J12583092")),
        ("l_plus_contactors", node(&scratch, "J12583095")),
        ("l_plus_sensors_1", node(&scratch, "J12583086")),
        ("l_plus_sensors_2", node(&scratch, "J12583089")),
        ("m_sensors", node(&scratch, "J12583125")),
        ("q_fwd_safe", node(&scratch, "Q-FWD-SAFE")),
        ("q_rev_safe", node(&scratch, "Q-REV-SAFE")),
    ]
    .into_iter()
    .chain(inputs)
    .collect();
    let result = retrofit::operation(
        &mut scratch,
        &mut calls,
        "instantiate_module",
        json!({"record":{"module":zone,"id":ZONE,"configuration":{"designation":"ZONE2","bindings":bindings}}}),
    );
    assert_eq!(result["designation"], "ZONE2");
    let instance = scratch.module_instances[&ZONE].clone();
    let circuit = |key: &str| scratch.template_instances[&instance.circuit_id(key)].clone();
    let (drive, sensors) = (circuit("drive"), circuit("sensors"));
    // 3. Products: the zone's devices get the same verified products as the installed zone.
    // Each module instance has its own generic definitions (M12), which those products don't
    // declare they realise: a person accepts each selection explicitly (owner decision D-M16-3
    // in docs/M16_REVIEW.md). The field devices are then assigned to their places.
    let mut zone_devices = Vec::new();
    for (instance, local, original) in [
        (&drive, "K1", "-K1"),
        (&drive, "K2", "-K2"),
        (&drive, "M1", "-M1"),
        (&drive, "Q1", "-Q1"),
        (&drive, "X2", "-X2"),
        (&sensors, "B1", "-B1"),
        (&sensors, "B2", "-B2"),
        (&sensors, "X3", "-X3"),
    ] {
        let device = instance.device_id(local);
        zone_devices.push(device);
        let product = &installed.parts[&installed.device_by_tag(original).unwrap().parts[0].product];
        retrofit::operation(
            &mut scratch,
            &mut calls,
            "replace_product",
            json!({
                "device":format!("id:{}",device.0),"product":product.number,
                "from":format!("id:{}",instance.definition_id(local).0),"accept_incompatible":"yes"
            }),
        );
    }
    for (device, location) in [
        (drive.device_id("M1"), "+CONV.DRV"),
        (sensors.device_id("B1"), "+CONV.IN"),
        (sensors.device_id("B2"), "+CONV.OUT"),
    ] {
        retrofit::operation(
            &mut scratch,
            &mut calls,
            "assign_device",
            json!({"tag":format!("id:{}",device.0),"location":location}),
        );
    }
    for device in [
        drive.device_id("K1"),
        drive.device_id("K2"),
        drive.device_id("Q1"),
        drive.device_id("X2"),
        sensors.device_id("X3"),
    ] {
        retrofit::operation(
            &mut scratch,
            &mut calls,
            "assign_device",
            json!({"tag":format!("id:{}",device.0),"location":"+CAB.P"}),
        );
    }
    // 4. M13: generate the zone's schematics by section.
    let generated =
        retrofit::operation(&mut scratch, &mut calls, "generate_circuit_schematic", json!({"section":"=ZONE2"}));
    let ops: Vec<(&str, Value)> = calls.iter().map(|c| (c.op.as_str(), c.args.clone())).collect();
    edit(root, &ops).unwrap();
    let extended = ecad_project::load(root).unwrap();
    assert_eq!(extended.module_instances[&ZONE], instance);
    for key in ["junctions", "sensors"] {
        assert!(extended.template_instances[&instance.circuit_id(key)].generation.is_some(), "{key}: {generated}");
    }
    // The accepted drive circuit's authored drawing spans the five A3 sheets of the original:
    // it can't be generated on one A3 page, and that is reported, not forced (its connectivity
    // stays undrawn; limitation L3 in docs/M16_REVIEW.md).
    assert!(extended.template_instances[&instance.circuit_id("drive")].generation.is_none());
    assert!(
        generated["notes"].as_array().unwrap().iter().any(|n| n.as_str().unwrap().contains("do not fit")),
        "{generated}"
    );

    // 5. Nothing installed changed: identifiers, PLC addresses, wire numbers, cables, products,
    // layout positions, schematic pages and connectivity.
    for (id, d) in &installed.devices {
        assert_eq!(&extended.devices[id], d, "{}", d.tag);
    }
    for (id, t) in &installed.terminals {
        assert_eq!(&extended.terminals[id], t);
    }
    for (id, w) in &installed.connections {
        assert_eq!(&extended.connections[id], w);
    }
    for (id, w) in &installed.undrawn {
        assert_eq!(&extended.undrawn[id], w);
    }
    for (id, c) in &installed.cables {
        assert_eq!(&extended.cables[id], c);
    }
    for (id, i) in &installed.panel_items {
        assert_eq!(&extended.panel_items[id], i, "layout item kept in place");
    }
    for (id, r) in &installed.requirements.items {
        assert_eq!(&extended.requirements.items[id], r);
    }
    for (id, i) in &installed.template_instances {
        assert_eq!(&extended.template_instances[id], i);
    }
    for (file, bytes) in &installed_files {
        let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let page = installed.pages.keys().find(|id| id.0.to_string() == stem);
        if file.starts_with("pages") && page.is_some_and(|id| !installed.documentation.pages.contains_key(id)) {
            assert_eq!(&std::fs::read(root.join(file)).unwrap(), bytes, "schematic or layout page {file:?} unchanged");
        }
    }
    for net in &installed.netlist().nets {
        assert!(
            extended.netlist().nets.iter().any(|n| net.endpoints.iter().all(|e| n.endpoints.contains(e))),
            "original connectivity kept"
        );
    }
    // The zone's own identifiers continue the numbering; its products are the selected ones.
    for device in &zone_devices {
        let d = &extended.devices[device];
        assert!(!installed.devices.values().any(|o| o.tag == d.tag && o.section == d.section), "{}", d.tag);
        assert!(extended.parts[&d.parts[0].product].kind != ecad_model::product::ProductKind::Generic, "{}", d.tag);
    }
    assert_eq!(extended.full_designation(drive.device_id("M1")), "=ZONE2.DRV+CONV.DRV-M2");

    // 6. M15: the zone's cabinet and field equipment waits in "not placed yet"; nothing placed
    // moved. M14: the documentation is stale until regenerated; then consistent.
    let not_placed: BTreeMap<DeviceId, Option<ecad_model::PageId>> = extended.not_placed().into_iter().collect();
    for device in [drive.device_id("K1"), drive.device_id("Q1")] {
        assert!(not_placed.contains_key(&device), "{}", extended.full_designation(device));
    }
    let stale = ecad_editor::documents::status(&extended, Some(root), &Quiet).unwrap();
    assert!(!stale.consistent);
    let regenerated = edit(root, &[("generate_documentation", json!({}))]).unwrap().remove(0);
    let documented = ecad_project::load(root).unwrap();
    let status = ecad_editor::documents::status(&documented, Some(root), &Quiet).unwrap();
    assert!(status.consistent, "{regenerated} {status:#?}");
    let bom = ecad_reports::bom(&documented);
    let motor = &installed.parts[&installed.device_by_tag("-M1").unwrap().parts[0].product].number;
    assert!(bom.iter().any(|r| &r.number == motor && r.quantity == 2), "two motors on the BOM");

    // 7. The change report shows additions only; the original baseline restores the installed
    // project; deterministic save and reopen with the module.
    let (_, baseline) = lifecycle::load_baseline(root, &release0).unwrap();
    assert!(baseline.module_instances.is_empty());
    assert_eq!(baseline.devices, installed.devices);
    let sources = ecad_editor::report::Sources { from: "installed".into(), to: "zone 2".into(), ..Default::default() };
    let report = ecad_editor::report::change_report(&baseline, &documented, &sources, &Quiet).unwrap();
    let physical: Vec<String> = report.physical.iter().map(|l| l.what.clone()).collect();
    assert!(!physical.iter().any(|w| w.starts_with("move ") || w.starts_with("remove ")), "{physical:#?}");
    assert_eq!(ecad_project::format_of(root).unwrap(), ecad_project::FORMAT_MODULES);
    assert_eq!(ecad_project::load(root).unwrap(), documented);
    let copy = tempfile::tempdir().unwrap();
    ecad_project::save(&documented, copy.path()).unwrap();
    assert_eq!(
        std::fs::read(copy.path().join("modules.json")).unwrap(),
        std::fs::read(root.join("modules.json")).unwrap()
    );

    // 8. Removing the zone now would destroy engineering built on it (products, drawings):
    // refused with the reasons; a parameter-only update of its requirements is still planned.
    let preview =
        registry::query(&documented, "preview_module_change", &json!({"id": ZONE, "change": "remove"})).unwrap();
    let conflicts: Vec<&str> = preview["conflicts"].as_array().unwrap().iter().map(|c| c.as_str().unwrap()).collect();
    assert!(conflicts.iter().any(|c| c.contains("selected product")), "{conflicts:?}");
    assert!(conflicts.iter().any(|c| c.contains("generated schematic")), "{conflicts:?}");
}
