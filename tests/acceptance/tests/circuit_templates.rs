//! M12 replays stored template definitions and compares against the schematic-first conveyor.

#![allow(clippy::unwrap_used)]

use ecad_editor::change::Actor;
use ecad_editor::session::{Session, UiEvent};
use ecad_editor::{archive, lifecycle, registry};
use ecad_model::templates::{Configuration, Template, standard};
use ecad_model::{Command, DeviceId, Endpoint, NodeEntry, NodeId, NodeKind, Project};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

fn circuits() -> Vec<Template> {
    serde_json::from_str(include_str!("../fixtures/conveyor-circuits.json")).unwrap()
}

fn model_name(project: &Project, device: DeviceId) -> String {
    project.devices[&device].tag.rsplit('-').next().unwrap().to_owned()
}

fn nets(project: &Project, device_name: impl Fn(DeviceId) -> String) -> Vec<(Vec<String>, Vec<String>)> {
    let netlist = project.netlist();
    assert!(netlist.is_complete());
    let mut nets: Vec<_> = netlist
        .nets
        .into_iter()
        .map(|net| {
            let mut terminals: Vec<_> = net
                .endpoints
                .into_iter()
                .filter_map(|endpoint| match endpoint {
                    Endpoint::Terminal(id) => {
                        let t = &project.terminals[&id];
                        Some(format!("{}:{}:{}", device_name(t.device), t.designation, t.point))
                    }
                    Endpoint::Node(_) => None,
                })
                .collect();
            terminals.sort();
            (net.names, terminals)
        })
        .collect();
    nets.sort();
    nets
}

#[test]
fn conveyor_instantiated_from_pinned_circuits_matches_schematic_connectivity() {
    let source = ecad_model::conveyor::schematic_first().unwrap();
    let mut project = Project::new("Conveyor built from circuits");
    let mut endpoints = BTreeMap::new();
    let mut devices = BTreeMap::new();
    for (index, template) in circuits().into_iter().enumerate() {
        let ports: BTreeMap<_, _> = template.ports.keys().map(|key| (key.clone(), endpoints[key])).collect();
        let id = DeviceId::from_u128(index as u128 + 1).0;
        let record = json!({"template": template, "id": id, "configuration": {"ports": ports}});
        let lowered = registry::lower(&project, "instantiate_circuit", &json!({"record": record})).unwrap();
        let undo = project.apply(Command::Batch(lowered.commands)).unwrap();
        let after = project.clone();
        let redo = project.apply(undo).unwrap();
        assert!(!project.template_instances.contains_key(&id));
        project.apply(redo).unwrap();
        assert_eq!(project, after);
        let instance = project.template_instances[&id].clone();
        for (key, device) in &instance.template.devices {
            devices.insert(instance.device_id(key), key.clone());
            for terminal in device.terminals.keys() {
                endpoints.insert(format!("{key}_{terminal}"), Endpoint::Terminal(instance.terminal_id(key, terminal)));
            }
        }
        for key in instance.template.nodes.keys() {
            endpoints.insert(key.clone(), Endpoint::Node(instance.node_id(key)));
        }
    }
    assert!(project.functions.is_empty() && project.connections.is_empty());
    assert_eq!(project.devices.len(), source.devices.len());
    assert_eq!(project.terminals.len(), source.terminals.len());
    assert_eq!(project.bridges.len(), source.bridges.len());
    assert_eq!(project.undrawn.len(), source.connections.len());
    assert_eq!(project.netlist().nets.len(), source.netlist().nets.len());
    assert_eq!(nets(&project, |id| devices[&id].clone()), nets(&source, |id| model_name(&source, id)));
    let cable_cores = |project: &Project, specs: Vec<&ecad_model::WireSpec>| {
        specs
            .into_iter()
            .filter_map(|spec| {
                let assignment = spec.cable.as_ref()?;
                let cable = &project.cables[&assignment.cable];
                Some((
                    cable.tag.clone(),
                    cable.kind.clone(),
                    cable.cores,
                    cable.shielded,
                    assignment.core.clone(),
                    spec.cross_section.clone(),
                ))
            })
            .collect::<BTreeSet<_>>()
    };
    assert_eq!(project.cables.len(), source.cables.len());
    assert_eq!(
        cable_cores(&project, project.undrawn.values().map(|w| &w.spec).collect()),
        cable_cores(&source, source.connections.values().map(|w| &w.spec).collect())
    );

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    ecad_project::save(&project, &root).unwrap();
    assert_eq!(ecad_project::format_of(&root).unwrap(), 6);
    let unchanged = ecad_project::load(&root).unwrap();
    assert_eq!(unchanged.template_instances, project.template_instances);
    assert_eq!(unchanged.content_hash().unwrap(), project.content_hash().unwrap());
    assert_eq!(nets(&unchanged, |id| devices[&id].clone()), nets(&source, |id| model_name(&source, id)));

    let actor = Actor::Person { user: "engineer".into() };
    let (_, at_build) = lifecycle::create_baseline(&root, &actor, &Default::default()).unwrap();
    assert_eq!(lifecycle::load_baseline(&root, &at_build).unwrap().1.template_instances, project.template_instances);
    let zip = dir.path().join("project.zip");
    let restored = dir.path().join("restored");
    archive::archive(&root, &zip).unwrap();
    archive::restore(&zip, &restored).unwrap();
    assert_eq!(ecad_project::load(&restored).unwrap().template_instances, project.template_instances);
    assert_eq!(project.template_instances.len(), 7);
}

fn supply_ports(project: &mut Project, template: &Template) -> Configuration {
    let ports = template
        .ports
        .keys()
        .enumerate()
        .map(|(index, key)| {
            let id = NodeId::new();
            let name = format!("test_{index}_{key}");
            project.apply(Command::AddNode(NodeEntry::new(id, NodeKind::Potential, &name))).unwrap();
            (key.clone(), Endpoint::Node(id))
        })
        .collect();
    Configuration { ports, ..Default::default() }
}

#[test]
fn safety_template_uses_mcp_proposal_and_explicit_desktop_confirmation() {
    let t = standard::get("iec.safety_relay", 1).unwrap();
    let mut project = Project::new("Safety circuit");
    project.apply(Command::AddPage(ecad_model::Page::new("1", 0))).unwrap();
    for symbol in ecad_model::library::iec() {
        project.apply(Command::AddSymbol(symbol)).unwrap();
    }
    let config = supply_ports(&mut project, &t);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    ecad_project::save(&project, root).unwrap();
    let original = ecad_project::load(root).unwrap();
    let mut server = ecad_mcp::Server::open(root).unwrap();
    let init = server
        .handle(&json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}))
        .unwrap();
    assert!(init["result"].is_object(), "{init}");
    assert!(server.handle(&json!({"jsonrpc":"2.0","method":"notifications/initialized"})).is_none());
    let call = |server: &mut ecad_mcp::Server, name, args| {
        server
            .handle(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}}))
            .unwrap()
    };
    let result = call(
        &mut server,
        "prepare_instantiate_circuit",
        json!({"record": {
            "builtin": t.name, "revision": 1, "configuration": config,
        }}),
    );
    assert_eq!(result["result"]["isError"], false, "{result}");
    let id = result["result"]["structuredContent"]["proposal"].as_str().unwrap();
    assert_eq!(ecad_project::load(root).unwrap(), original);
    let mut session = Session::open(root).unwrap();
    session.handle(UiEvent::ReviewProposal { id: id.into() });
    session.handle(UiEvent::ApproveProposal { confirm_safety: false, confirm_global: false });
    assert!(session.frame(None, [0; 3]).review.is_some());
    session.handle(UiEvent::ApproveProposal { confirm_safety: true, confirm_global: false });
    assert!(session.frame(None, [0; 3]).review.is_none(), "{}", session.frame(None, [0; 3]).status);
    let applied = ecad_project::load(root).unwrap();
    assert_eq!(applied.template_instances.len(), 1);
    assert_eq!(applied.safety_devices().len(), 2);
    assert!(!ecad_rules::release::validate(&applied).releasable());
    assert!(root.join(".ecad/backup-before-format-6/project.json").is_file());
    session.handle(UiEvent::Key { key: ecad_editor::KeyName::Undo });
    session.save();
    assert_eq!(ecad_project::load(root).unwrap(), original);
    assert_eq!(ecad_project::format_of(root).unwrap(), 6);
}

#[test]
fn library_revisions_and_saved_snapshots_are_independent() {
    let mut t = standard::get("iec.lamp", 1).unwrap();
    t.name = "example.lamp".into();
    let dir = tempfile::tempdir().unwrap();
    let library = dir.path().join("library");
    let file = ecad_project::circuit_library::publish(&library, &t).unwrap();
    assert!(ecad_project::circuit_library::publish(&library, &t).is_err());
    let mut second = t.clone();
    second.revision = 2;
    second.title = "Signal lamp, revision 2".into();
    ecad_project::circuit_library::publish(&library, &second).unwrap();
    assert_eq!(ecad_project::circuit_library::load(&library, &t.name, 1).unwrap(), t);

    let mut project = Project::new("Lamp circuit");
    let config = supply_ports(&mut project, &t);
    let id = DeviceId::from_u128(203).0;
    let (command, pinned) = ecad_model::templates::instantiate(&project, t.clone(), id, config.clone()).unwrap();
    project.apply(command).unwrap();
    let mut conflicting = t;
    conflicting.title = "An altered revision 1".into();
    let message = ecad_model::templates::instantiate(&project, conflicting, DeviceId::from_u128(204).0, config)
        .unwrap_err()
        .to_string();
    assert!(message.contains("conflicting definitions for example.lamp@1"), "{message}");
    std::fs::remove_file(file).unwrap();
    let root = dir.path().join("project");
    ecad_project::save(&project, &root).unwrap();
    assert_eq!(ecad_project::load(&root).unwrap().template_instances[&id], pinned);

    let path = root.join("circuit-templates.json");
    std::fs::remove_file(path).unwrap();
    assert!(ecad_project::load(&root).is_err());
}
