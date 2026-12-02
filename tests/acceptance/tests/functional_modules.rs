//! M16 acceptance: the conveyor rebuilt from one reusable "conveyor zone" functional module plus
//! supply and control, electrically equivalent to the accepted M12 conveyor; a second zone added
//! without touching the first; the module library, persistence, interfaces and refusals.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test-only file

use ecad_editor::change::Actor;
use ecad_editor::session::{KeyName, Session, UiEvent};
use ecad_editor::{archive, lifecycle, registry};
use ecad_model::modules::{Binding, Resolved};
use ecad_model::templates::{End, Template};
use ecad_model::{Command, DeviceId, Endpoint, Project};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use uuid::Uuid;

#[path = "support/conveyor_zone.rs"]
mod conveyor_zone;

#[path = "support/conveyor_requirements.rs"]
mod conveyor_requirements;

type Nets = Vec<(Vec<String>, Vec<String>)>;

fn model_name(project: &Project, device: DeviceId) -> String {
    project.devices[&device].tag.rsplit('-').next().unwrap().to_owned()
}

/// Every net as its names and `device:designation:point` terminals, sorted.
fn nets(project: &Project, device_name: impl Fn(DeviceId) -> String) -> Nets {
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

/// A project built from circuits and modules, with every device's template key.
struct Built {
    project: Project,
    names: BTreeMap<DeviceId, String>,
    /// Template endpoint keys (`node_17`, `A1_t07`) of the supply and control circuits and zone 1.
    endpoints: BTreeMap<String, Endpoint>,
}

impl Built {
    fn new(name: &str) -> Self {
        Built { project: Project::new(name), names: BTreeMap::new(), endpoints: BTreeMap::new() }
    }

    fn apply(&mut self, op: &str, args: Value) -> Value {
        let lowered = registry::lower(&self.project, op, &args).unwrap_or_else(|e| panic!("{op}: {e}"));
        let undo = self.project.apply(Command::Batch(lowered.commands)).unwrap();
        let after = self.project.clone();
        let redo = self.project.apply(undo).unwrap();
        self.project.apply(redo).unwrap();
        assert_eq!(self.project, after, "{op}: byte-exact undo and redo");
        lowered.result
    }

    fn record(&mut self, instance: Uuid) {
        let instance = self.project.template_instances[&instance].clone();
        for (key, device) in &instance.template.devices {
            self.names.insert(instance.device_id(key), key.clone());
            for terminal in device.terminals.keys() {
                self.endpoints
                    .entry(format!("{key}_{terminal}"))
                    .or_insert(Endpoint::Terminal(instance.terminal_id(key, terminal)));
            }
        }
        for key in instance.template.nodes.keys() {
            self.endpoints.entry(key.clone()).or_insert(Endpoint::Node(instance.node_id(key)));
        }
    }

    fn circuit(&mut self, template: &Template, id: u128) {
        let ports: BTreeMap<_, _> = template.ports.keys().map(|k| (k.clone(), self.endpoints[k])).collect();
        let id = Uuid::from_u128(id);
        self.apply(
            "instantiate_circuit",
            json!({"record": {"template": template, "id": id, "configuration": {"ports": ports}}}),
        );
        self.record(id);
    }

    fn zone(&mut self, zone: &Resolved, id: Uuid, designation: &str, bindings: &BTreeMap<String, Endpoint>) -> Value {
        let result = self.apply(
            "instantiate_module",
            json!({"record": {"module": zone, "id": id, "configuration": {"designation": designation, "bindings": bindings}}}),
        );
        let instance = self.project.module_instances[&id].clone();
        for key in instance.definition.circuits.keys() {
            self.record(instance.circuit_id(key));
        }
        result
    }
}

/// The zone's interface bindings in the reference: each interface to the endpoint its circuit
/// port had in the accepted conveyor (the port keys are the accepted endpoint keys).
fn reference_bindings(zone: &Resolved, endpoints: &BTreeMap<String, Endpoint>) -> BTreeMap<String, Endpoint> {
    let mut bindings = BTreeMap::new();
    for circuit in zone.definition.circuits.values() {
        for (port, binding) in &circuit.ports {
            if let Binding::Interface { name } = binding {
                let endpoint = endpoints[port];
                assert!(bindings.insert(name.clone(), endpoint).is_none_or(|e| e == endpoint), "{name}");
            }
        }
    }
    bindings
}

const ZONE_1: Uuid = Uuid::from_u128(0x1610);
const ZONE_2: Uuid = Uuid::from_u128(0x1620);

fn conveyor_from_zone(zone: &Resolved, rest: &[Template]) -> Built {
    let mut built = Built::new("Conveyor from a zone module");
    for (index, template) in rest[..4].iter().enumerate() {
        built.circuit(template, 0x1601 + index as u128);
    }
    let bindings = reference_bindings(zone, &built.endpoints);
    built.zone(zone, ZONE_1, "Z1", &bindings);
    built.circuit(&rest[4], 0x1605);
    built
}

/// The accepted M12 build: the seven pinned circuits, instantiated directly.
fn m12(circuits: &[Template]) -> Built {
    let mut built = Built::new("Conveyor built from circuits");
    for (index, template) in circuits.iter().enumerate() {
        built.circuit(template, index as u128 + 1);
    }
    built
}

fn cable_cores(project: &Project) -> BTreeSet<(String, String, u32, bool, String, String)> {
    project
        .undrawn
        .values()
        .filter_map(|w| {
            let a = w.spec.cable.as_ref()?;
            let c = &project.cables[&a.cable];
            Some((c.tag.clone(), c.kind.clone(), c.cores, c.shielded, a.core.clone(), w.spec.cross_section.clone()))
        })
        .collect()
}

fn source_cable_cores(project: &Project) -> BTreeSet<(String, String, u32, bool, String, String)> {
    project
        .connections
        .values()
        .filter_map(|w| {
            let a = w.spec.cable.as_ref()?;
            let c = &project.cables[&a.cable];
            Some((c.tag.clone(), c.kind.clone(), c.cores, c.shielded, a.core.clone(), w.spec.cross_section.clone()))
        })
        .collect()
}

/// Terminal mappings per device: `key -> {designation:point}`.
fn terminal_map(project: &Project, name: impl Fn(DeviceId) -> String) -> BTreeMap<String, BTreeSet<String>> {
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for t in project.terminals.values() {
        out.entry(name(t.device)).or_default().insert(format!("{}:{}", t.designation, t.point));
    }
    out
}

/// PLC allocations: `device key: designation -> kind address symbol`.
fn plc(project: &Project, name: impl Fn(DeviceId) -> String) -> BTreeSet<String> {
    project
        .terminals
        .values()
        .filter_map(|t| {
            let c = t.channel.as_ref()?;
            Some(format!("{}:{} {:?} {} {}", name(t.device), t.designation, c.kind, c.address, c.symbol))
        })
        .collect()
}

#[test]
fn the_zone_module_is_derived_from_the_accepted_circuits_without_new_data() {
    let (zone, rest) = conveyor_zone::fixture();
    zone.validate().unwrap();
    let by_name: BTreeMap<String, Template> =
        conveyor_zone::circuits().into_iter().map(|t| (t.name.clone(), t)).collect();
    let [junctions, signals, supply, control] = conveyor_zone::partition();
    // Distribution = supply + zone junctions; interconnections = zone signals + operator signals.
    let distribution = &by_name["example.conveyor_distribution"];
    let mut nodes = supply.nodes.clone();
    nodes.extend(junctions.nodes.clone());
    assert_eq!(nodes, distribution.nodes);
    let mut drawings = supply.drawings.clone();
    drawings.extend(junctions.drawings.clone());
    assert_eq!(drawings, distribution.drawings);
    assert_eq!(
        (supply.devices.clone(), supply.wires.clone()),
        (distribution.devices.clone(), distribution.wires.clone())
    );
    let interconnections = &by_name["example.conveyor_interconnections"];
    let mut wires = signals.wires.clone();
    wires.extend(control.wires.clone());
    assert_eq!(wires, interconnections.wires);
    assert!(signals.wires.keys().all(|w| !control.wires.contains_key(w)));
    for t in [&junctions, &signals, &control] {
        assert!(t.devices.is_empty(), "{}: no equipment is added", t.name);
    }
    // The drive and sensors are pinned unchanged.
    assert_eq!(zone.templates["example.conveyor_drive@1"], by_name["example.conveyor_drive"]);
    assert_eq!(zone.templates["example.conveyor_sensors@1"], by_name["example.conveyor_sensors"]);
    assert_eq!(
        rest[1..4],
        [
            by_name["example.conveyor_control"].clone(),
            by_name["example.conveyor_safety"].clone(),
            by_name["example.conveyor_operator"].clone()
        ]
    );
    // Every zone port bound to a junction is a junction the zone owns; nothing else is.
    for (port, binding) in &zone.definition.circuits["drive"].ports {
        let owned = conveyor_zone::ZONE_JUNCTIONS.contains(&port.as_str());
        assert_eq!(matches!(binding, Binding::Node { .. }), owned, "{port}");
    }
    let _ = End::Node { key: String::new() };
}

#[test]
fn the_conveyor_from_one_zone_module_is_electrically_the_accepted_conveyor() {
    let (zone, rest) = conveyor_zone::fixture();
    let source = ecad_model::conveyor::schematic_first().unwrap();
    let reference = m12(&conveyor_zone::circuits());
    let built = conveyor_from_zone(&zone, &rest);
    let p = &built.project;
    let name = |id: DeviceId| built.names[&id].clone();
    // Semantic connectivity: the same nets, net names and terminals as the accepted conveyor
    // and its M12 circuit build.
    assert_eq!(nets(p, name), nets(&source, |id| model_name(&source, id)));
    assert_eq!(nets(p, name), nets(&reference.project, |id| reference.names[&id].clone()));
    assert_eq!(p.devices.len(), source.devices.len());
    assert_eq!(p.terminals.len(), source.terminals.len());
    assert_eq!(p.bridges.len(), source.bridges.len());
    assert_eq!(p.undrawn.len(), source.connections.len());
    assert_eq!(p.nodes.len(), reference.project.nodes.len());
    // Terminal mappings, cable/core assignments and PLC allocations.
    assert_eq!(terminal_map(p, name), terminal_map(&source, |id| model_name(&source, id)));
    assert_eq!(cable_cores(p), source_cable_cores(&source), "cable tags, kinds, cores and conductors");
    assert_eq!(plc(p, name), plc(&source, |id| model_name(&source, id)));
    // Requirements R4–R7 of the accepted conveyor, reproduced by the zone's declarations.
    let instance = &p.module_instances[&ZONE_1];
    let engineering = conveyor_requirements::engineering();
    for (key, number) in [("motor", 4), ("motor_protection", 5), ("sensor_b1", 6), ("sensor_b2", 7)] {
        let ours = &p.requirements.items[&instance.requirement_id(key)];
        let (_, tag, kind, parameters) = engineering.iter().find(|e| e.0 == number).unwrap();
        assert_eq!(serde_json::to_value(ours.kind).unwrap(), json!(kind), "{key}");
        let ours_json = serde_json::to_value(&ours.parameters).unwrap();
        for (parameter, expected) in parameters.as_object().unwrap() {
            if let Some(value) = expected.get("value") {
                assert_eq!(&ours_json[parameter]["value"], value, "{key}.{parameter}");
            } else {
                assert_eq!(ours_json[parameter]["derived_from"]["parameter"], expected["derived_from"]["parameter"]);
                assert_eq!(
                    ours_json[parameter]["derived_from"]["requirement"],
                    json!(instance.requirement_id("motor"))
                );
            }
        }
        assert_eq!(ours_json.as_object().unwrap().len(), parameters.as_object().unwrap().len(), "{key}");
        // Linked to the device realising it, as the accepted conveyor links R4–R7.
        let device = p.requirements.device_links.iter().find(|(_, r)| **r == ours.id).unwrap().0;
        assert_eq!(format!("-{}", name(*device)), *tag);
    }
    // Expected identity differences: device, terminal, wire and node UUIDs derive from the
    // module's circuit instances; device tags come from the project's numbering in
    // instantiation order (so the zone's contactors are -K2/-K3 behind -K1 of safety); the
    // zone's devices are in =Z1.DRV and =Z1.SNS.
    let drive = &p.template_instances[&instance.circuit_id("drive")];
    assert_eq!(p.devices[&drive.device_id("K1")].tag, "-K2");
    assert_eq!(p.full_designation(drive.device_id("M1")), "=Z1.DRV-M1");
    let sensors = &p.template_instances[&instance.circuit_id("sensors")];
    assert_eq!(p.full_designation(sensors.device_id("B1")), "=Z1.SNS-B1");

    // M13: generation from the zone's pinned drawings, by section; connectivity unchanged.
    let mut generated = Built { project: p.clone(), names: built.names.clone(), endpoints: built.endpoints.clone() };
    // The accepted circuits' drawings keep their authored coordinates, laid out over the five
    // A3 sheets of the original side by side (the drive spans all of them, x 40–2096): this
    // build draws them on one strip sheet as wide as those five.
    let sheet = ecad_model::Sheet { width: 2200.0, height: 297.0, columns: 50, ..generated.project.sheet };
    generated.project.apply(Command::SetSheet(sheet)).unwrap();
    let netlist = generated.project.netlist();
    let result = generated.apply("generate_circuit_schematic", json!({"section":"=Z1"}));
    assert!(generated.project.pages.len() >= 2, "{result}");
    assert_eq!(generated.project.netlist(), netlist, "generation never changes connectivity");
    for key in ["junctions", "drive", "sensors"] {
        assert!(
            generated.project.template_instances[&instance.circuit_id(key)].generation.is_some(),
            "{key}: {result}"
        );
    }
}

use conveyor_zone::io_card;

#[test]
fn a_second_zone_changes_nothing_in_the_first() {
    let (zone, rest) = conveyor_zone::fixture();
    let mut built = conveyor_from_zone(&zone, &rest);
    let before = built.project.clone();
    let before_nets = nets(&before, |id| built.names[&id].clone());
    built.circuit(&io_card(), 0x1606);
    let card = before.template_instances.len();
    let io = built.project.template_instances[&Uuid::from_u128(0x1606)].clone();
    let mut bindings = reference_bindings(&zone, &built.endpoints);
    for (interface, n) in
        [("plc_forward_on", 1), ("plc_reverse_on", 2), ("plc_protector_ok", 3), ("plc_infeed", 4), ("plc_outfeed", 5)]
    {
        bindings.insert(interface.into(), Endpoint::Terminal(io.terminal_id("A", &format!("t{n:02}"))));
    }
    let result = built.zone(&zone, ZONE_2, "Z2", &bindings);
    let p = &built.project;
    assert_eq!(result["designation"], "Z2");
    // Nothing that existed changed: devices (tags, sections, products), terminals (designations,
    // PLC addresses), wires (numbers), nodes, cables (tags), requirements, sections, circuits.
    for (id, d) in &before.devices {
        assert_eq!(&p.devices[id], d);
    }
    for (id, t) in &before.terminals {
        assert_eq!(&p.terminals[id], t);
    }
    for (id, w) in &before.undrawn {
        assert_eq!(&p.undrawn[id], w);
    }
    for (id, n) in &before.nodes {
        assert_eq!(&p.nodes[id], n);
    }
    for (id, c) in &before.cables {
        assert_eq!(&p.cables[id], c);
    }
    for (id, r) in &before.requirements.items {
        assert_eq!(&p.requirements.items[id], r);
    }
    for (id, s) in &before.structure.sections {
        assert_eq!(&p.structure.sections[id], s);
    }
    for (id, i) in &before.template_instances {
        assert_eq!(&p.template_instances[id], i);
    }
    assert_eq!(p.module_instances[&ZONE_1], before.module_instances[&ZONE_1]);
    assert_eq!(p.template_instances.len(), card + 1 + 4);
    // The first zone's nets keep every terminal they had; the shared supply nets gain the
    // second zone's terminals, and no other net of the first zone does.
    let after: Nets = nets(p, |id| built.names.get(&id).cloned().unwrap_or_else(|| "new".into()));
    for (names, terminals) in &before_nets {
        assert!(after.iter().any(|(_, t)| terminals.iter().all(|x| t.contains(x))), "{names:?} kept");
    }
    // New identifiers continue the numbering: new tags, cables -W4..-W6, new PLC addresses.
    let new_cables: BTreeSet<&str> =
        p.cables.values().filter(|c| !before.cables.contains_key(&c.id)).map(|c| c.tag.as_str()).collect();
    assert_eq!(new_cables, ["-W4", "-W5", "-W6"].into());
    let old_addresses: BTreeSet<String> =
        before.terminals.values().filter_map(|t| Some(t.channel.as_ref()?.address.clone())).collect();
    let new_addresses: Vec<String> = io.template.devices["A"]
        .terminals
        .keys()
        .map(|t| p.terminals[&io.terminal_id("A", t)].channel.as_ref().unwrap().address.clone())
        .collect();
    assert!(new_addresses.iter().all(|a| !a.is_empty() && !old_addresses.contains(a)), "{new_addresses:?}");
    let second = &p.module_instances[&ZONE_2];
    let drive = &p.template_instances[&second.circuit_id("drive")];
    assert_eq!(p.full_designation(drive.device_id("M1")), "=Z2.DRV-M2");
    // Section-scoped numbering: the second zone numbers in its own sections.
    let mut scoped = conveyor_from_zone(&zone, &rest);
    let preview = scoped
        .project
        .preview_renumbering(ecad_model::renumber::Scope::TagScope(ecad_model::numbering::TagScope::Section));
    let preview = preview.unwrap();
    scoped.project.apply_renumbering(&preview).unwrap_or_else(|e| panic!("{e}"));
    let before_scoped = scoped.project.clone();
    scoped.circuit(&io_card(), 0x1606);
    let io = scoped.project.template_instances[&Uuid::from_u128(0x1606)].clone();
    for (interface, n) in
        [("plc_forward_on", 1), ("plc_reverse_on", 2), ("plc_protector_ok", 3), ("plc_infeed", 4), ("plc_outfeed", 5)]
    {
        bindings.insert(interface.into(), Endpoint::Terminal(io.terminal_id("A", &format!("t{n:02}"))));
    }
    scoped.zone(&zone, ZONE_2, "Z2", &bindings);
    let q = &scoped.project;
    let one = &q.module_instances[&ZONE_1];
    let two = &q.module_instances[&ZONE_2];
    let tag = |instance: &ecad_model::modules::Instance, circuit: &str, device: &str| {
        q.full_designation(q.template_instances[&instance.circuit_id(circuit)].device_id(device))
    };
    assert_eq!(tag(two, "drive", "M1"), "=Z2.DRV-M1", "section-scoped numbering");
    assert_eq!(
        tag(one, "drive", "M1"),
        before_scoped.full_designation(before_scoped.template_instances[&one.circuit_id("drive")].device_id("M1"))
    );
}

#[test]
fn invalid_module_operations_are_refused_and_change_nothing() {
    let (zone, rest) = conveyor_zone::fixture();
    let built = conveyor_from_zone(&zone, &rest);
    let p = &built.project;
    let bindings = reference_bindings(&zone, &built.endpoints);
    let refused = |record: Value| {
        let before = p.clone();
        let e = registry::lower(p, "instantiate_module", &json!({"record": record})).map(|_| ()).unwrap_err();
        assert_eq!(*p, before);
        e
    };
    let config = |designation: &str, b: &BTreeMap<String, Endpoint>| json!({"designation": designation, "bindings": b});
    // Duplicate identity and designation.
    assert!(
        refused(json!({"module": zone, "id": ZONE_1, "configuration": config("Z9", &bindings)})).contains("duplicate")
    );
    assert!(
        refused(json!({"module": zone, "id": ZONE_2, "configuration": config("Z1", &bindings)}))
            .contains("already exists")
    );
    // Missing and wrong bindings.
    let mut missing = bindings.clone();
    missing.remove("pe");
    assert!(refused(json!({"module": zone, "configuration": config("Z2", &missing)})).contains("binding"));
    let mut wrong = bindings.clone();
    wrong.insert("pe".into(), bindings["l2"]);
    assert!(refused(json!({"module": zone, "configuration": config("Z2", &wrong)})).contains("wrong kind"));
    // Invalid parameter type, unit and value.
    for (value, what) in [
        (json!({"type":"count","value":3}), "type"),
        (json!({"type":"quantity","value":0.55,"unit":"A"}), "unit"),
        (json!({"type":"quantity","value":-1.0,"unit":"kW"}), "value"),
    ] {
        let mut c = config("Z2", &bindings);
        c["parameters"] = json!({"motor_power": value});
        assert!(refused(json!({"module": zone, "configuration": c})).contains("motor_power"), "{what}");
    }
    // Missing, incompatible and ambiguous dependencies.
    let mut missing = zone.clone();
    missing.templates.remove("example.conveyor_sensors@1");
    assert!(
        refused(json!({"module": missing, "configuration": config("Z2", &bindings)})).contains("missing dependency")
    );
    let mut incompatible = zone.clone();
    incompatible.templates.get_mut("example.conveyor_sensors@1").unwrap().title = "Altered".into();
    assert!(
        refused(json!({"module": incompatible, "configuration": config("Z2", &bindings)})).contains("incompatible")
    );
    let mut ambiguous = zone.clone();
    ambiguous.definition.title = "Another zone with the same revision".into();
    assert!(refused(json!({"module": ambiguous, "configuration": config("Z2", &bindings)})).contains("conflicting"));
    // A retained definition is used by name and revision; an unknown one is refused.
    assert!(
        refused(json!({"retained": "example.conveyor_zone@2", "configuration": config("Z2", &bindings)}))
            .contains("retains no")
    );
    let check = registry::query(p, "validate_module_parameters", &json!({"record": {"retained": "example.conveyor_zone@1", "parameters": {"motor_power": {"type":"quantity","value":750.0,"unit":"W"}}}})).unwrap();
    assert_eq!(check["parameters"]["motor_power"], json!({"type":"quantity","value":750.0,"unit":"W"}));
    // Updates and removals that would destroy work are refused with the conflicts.
    let e = registry::lower(p, "update_module", &json!({"id": ZONE_1, "record": {"parameters": {}}}))
        .map(|_| ())
        .unwrap_err();
    assert!(e.contains("already has"), "{e}");
    // Nothing was built on the zone yet: removal is supported and restores the project as it
    // was before the zone (bar the retired section identities).
    let preview = registry::query(p, "preview_module_change", &json!({"id": ZONE_1, "change": "remove"})).unwrap();
    assert_eq!(preview["conflicts"], json!([]), "{preview}");
    let removal = registry::lower(p, "remove_module", &json!({"id": ZONE_1})).unwrap();
    let mut without = p.clone();
    without.apply(Command::Batch(removal.commands)).unwrap();
    assert!(without.module_instances.is_empty());
    assert_eq!(without.devices.len(), p.devices.len() - 8, "drive and sensors");
    // Once a person wires into the zone, removal would destroy that work: refused.
    let mut wired = p.clone();
    let k1 = wired.template_instances[&wired.module_instances[&ZONE_1].circuit_id("drive")].terminal_id("K1", "t08");
    let wire = ecad_model::Wire {
        id: ecad_model::ConnectionId::new(),
        from: Endpoint::Terminal(k1),
        to: built.endpoints["node_17"],
        wire_number: None,
        spec: Default::default(),
    };
    wired.apply(Command::AddWire(wire)).unwrap();
    let e = registry::lower(&wired, "remove_module", &json!({"id": ZONE_1})).map(|_| ()).unwrap_err();
    assert!(e.contains("engineering decision") && e.contains("from outside"), "{e}");
    // A parameter change that only affects the zone's own requirements is applied as is.
    let update = registry::lower(
        p,
        "update_module",
        &json!({"id": ZONE_1, "record": {"parameters": {"motor_power": {"type":"quantity","value":0.75,"unit":"kW"}}}}),
    )
    .unwrap();
    let mut q = p.clone();
    q.apply(Command::Batch(update.commands)).unwrap();
    let motor = q.module_instances[&ZONE_1].requirement_id("motor");
    assert_eq!(
        serde_json::to_value(&q.requirements.items[&motor].parameters["power"].value).unwrap(),
        json!({"type":"quantity","value":0.75,"unit":"kW"})
    );
    assert_eq!(
        (q.devices.clone(), q.undrawn.clone(), q.template_instances.clone()),
        (p.devices.clone(), p.undrawn.clone(), p.template_instances.clone())
    );
    assert!(registry::find("update_module").unwrap().class == registry::Class::Global);
    assert!(registry::find("remove_module").unwrap().class == registry::Class::Global);
}

fn mcp(server: &mut ecad_mcp::Server, name: &str, arguments: Value) -> Value {
    server
        .handle(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":arguments}}))
        .unwrap()
}

#[test]
fn modules_persist_and_go_through_mcp_proposals_and_explicit_approval() {
    let (zone, rest) = conveyor_zone::fixture();
    let mut base = Built::new("Conveyor supply and control");
    base.project.apply(Command::AddPage(ecad_model::Page::new("1", 0))).unwrap();
    for (index, template) in rest[..4].iter().enumerate() {
        base.circuit(template, 0x1601 + index as u128);
    }
    let bindings = reference_bindings(&zone, &base.endpoints);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    ecad_project::save(&base.project, &root).unwrap();
    let original = ecad_project::load(&root).unwrap();

    // MCP: queries and a proposal only; the project is unchanged until a person approves.
    let mut server = ecad_mcp::Server::open(&root).unwrap();
    server
        .handle(&json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}))
        .unwrap();
    let tools = server.handle(&json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).unwrap();
    let names: BTreeSet<&str> =
        tools["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    for tool in ["list_module_definitions", "get_module_instance", "module_dependencies", "prepare_instantiate_module"]
    {
        assert!(names.contains(tool), "{tool}");
    }
    assert!(!names.contains("instantiate_module"), "MCP never applies");
    let arguments =
        json!({"record": {"module": zone, "id": ZONE_1, "configuration": {"designation":"Z1","bindings":bindings}}});
    let result = mcp(&mut server, "prepare_instantiate_module", arguments.clone());
    assert_eq!(result["result"]["isError"], false, "{result}");
    let first = result["result"]["structuredContent"]["proposal"].as_str().unwrap().to_owned();
    assert_eq!(ecad_project::load(&root).unwrap(), original);

    // A stale approval is refused: the project changed after the proposal was prepared.
    let mut edited = original.clone();
    edited.apply(Command::SetProjectInfo { name: "Conveyor".into(), info: Default::default() }).ok();
    if edited == original {
        edited.apply(Command::AddPage(ecad_model::Page::new("note", 0))).unwrap();
    }
    let mut session = Session::open(&root).unwrap();
    session.handle(UiEvent::Save);
    drop(session);
    ecad_project::save(&edited, &root).unwrap();
    let mut session = Session::open(&root).unwrap();
    session.handle(UiEvent::ReviewProposal { id: first.clone() });
    let frame = session.frame(None, [0; 3]);
    assert!(frame.review.as_ref().is_some_and(|r| r.stale.is_some()), "{}", frame.status);
    session.handle(UiEvent::ApproveProposal { confirm_safety: false, confirm_global: false });
    assert!(ecad_project::load(&root).unwrap().module_instances.is_empty(), "a stale proposal is never applied");
    drop(session);

    // Prepared again at the current revision. A person reviewing it sees the impact, but an
    // assistant's proposal that adds check errors is never applied as it is: the zone's
    // requirements have no selected products yet (M11), so it is refused, not weakened.
    let mut server = ecad_mcp::Server::open(&root).unwrap();
    server
        .handle(&json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}))
        .unwrap();
    let result = mcp(&mut server, "prepare_instantiate_module", arguments);
    let second = result["result"]["structuredContent"]["proposal"].as_str().unwrap().to_owned();
    let mut session = Session::open(&root).unwrap();
    session.handle(UiEvent::ReviewProposal { id: second });
    let review = session.frame(None, [0; 3]).review.unwrap();
    assert!(review.stale.is_none() && review.other.iter().any(|o| o == "functional module instances"));
    session.handle(UiEvent::ApproveProposal { confirm_safety: true, confirm_global: false });
    let status = session.frame(None, [0; 3]).status;
    assert!(status.contains("adds check errors"), "{status}");
    assert!(ecad_project::load(&root).unwrap().module_instances.is_empty());
    session.handle(UiEvent::CloseReview);

    // The person's own module tool in the app: open the library, pick the zone, bind its
    // interfaces, preview the impact, confirm explicitly.
    let library = dir.path().join("modules");
    ecad_project::module_library::publish(&library, &zone).unwrap();
    session.handle(UiEvent::OpenModuleLibrary { path: library });
    let frame = session.frame(None, [0; 3]);
    let entry = frame.modules.definitions.iter().find(|d| d.key == "example.conveyor_zone@1").unwrap();
    assert_eq!((entry.origin.as_str(), entry.interfaces.len(), entry.parameters.len()), ("library", 17, 4));
    let named: BTreeMap<String, String> = bindings
        .iter()
        .map(|(k, e)| {
            let text = match e {
                Endpoint::Node(id) => {
                    let n = &edited.nodes[id];
                    if edited.nodes.values().filter(|m| m.name == n.name).count() == 1 {
                        format!("node:{}", n.name)
                    } else {
                        serde_json::to_string(e).unwrap()
                    }
                }
                Endpoint::Terminal(id) => {
                    let t = &edited.terminals[id];
                    format!("terminal:{}:{}", edited.devices[&t.device].tag, t.designation)
                }
            };
            (k.clone(), text)
        })
        .collect();
    let named: serde_json::Map<String, Value> =
        named.into_iter().map(|(k, v)| (k, serde_json::from_str(&v).unwrap_or(Value::String(v)))).collect();
    session.handle(UiEvent::ModuleOp {
        op: "instantiate_module".into(),
        args: json!({"record": {"library": "example.conveyor_zone@1", "id": ZONE_1, "configuration": {"designation":"Z1","bindings":named}}}),
    });
    let frame = session.frame(None, [0; 3]);
    let preview = frame.structure_change.as_ref().unwrap_or_else(|| panic!("{}", frame.status));
    assert!(preview.notes.iter().any(|n| n.starts_with("circuit drive")), "{:?}", preview.notes);
    assert!(!preview.safety.is_empty(), "the safety-switched commands are shown");
    assert!(ecad_project::load(&root).unwrap().module_instances.is_empty(), "nothing before confirmation");
    session.handle(UiEvent::ConfirmStructureChange);
    session.save();
    let applied = ecad_project::load(&root).unwrap();
    assert_eq!(applied.module_instances.len(), 1);
    assert_eq!(ecad_project::format_of(&root).unwrap(), ecad_project::FORMAT_MODULES);
    assert!(root.join("modules.json").is_file() && root.join(".ecad/backup-before-format-9/project.json").is_file());
    let listed = mcp(&mut server, "list_module_instances", json!({}));
    assert_eq!(listed["result"]["isError"], false, "{listed}");
    let deps = registry::query(&applied, "module_dependencies", &json!({})).unwrap();
    assert_eq!(deps["conflicts"], json!([]));
    assert!(deps["dependencies"].as_array().unwrap().iter().all(|d| d["present"] == true));

    // Byte-exact undo and redo in the app, then deterministic save and reopen.
    let files = |root: &Path| -> BTreeMap<String, Vec<u8>> {
        ecad_project::store::project_files(root)
            .unwrap()
            .into_iter()
            .map(|f| (f.clone(), std::fs::read(root.join(&f)).unwrap()))
            .collect()
    };
    let with_module = files(&root);
    session.handle(UiEvent::Key { key: KeyName::Undo });
    session.save();
    assert!(ecad_project::load(&root).unwrap().module_instances.is_empty());
    session.handle(UiEvent::Key { key: KeyName::Redo });
    session.save();
    assert_eq!(files(&root), with_module, "undo and redo restore the bytes");
    drop(session);
    let copy = dir.path().join("copy");
    ecad_project::save(&applied, &copy).unwrap();
    let again = dir.path().join("again");
    ecad_project::save(&ecad_project::load(&copy).unwrap(), &again).unwrap();
    assert_eq!(files(&copy), files(&again), "deterministic");
    assert_eq!(ecad_project::load(&copy).unwrap(), applied);

    // Pinned dependencies travel with the project: archive, restore and baselines.
    let actor = Actor::Person { user: "engineer".into() };
    let (_, at_build) = lifecycle::create_baseline(&root, &actor, &Default::default()).unwrap();
    assert_eq!(lifecycle::load_baseline(&root, &at_build).unwrap().1.module_instances, applied.module_instances);
    let zip = dir.path().join("project.zip");
    let restored = dir.path().join("restored");
    archive::archive(&root, &zip).unwrap();
    archive::restore(&zip, &restored).unwrap();
    let back = ecad_project::load(&restored).unwrap();
    assert_eq!(back.module_instances, applied.module_instances);
    assert_eq!(back.module_instances[&ZONE_1].templates, zone.templates, "self-contained without the library");

    // A tampered modules.json is refused on load, not repaired.
    let tampered = dir.path().join("tampered");
    ecad_project::save(&applied, &tampered).unwrap();
    let text = std::fs::read_to_string(tampered.join("modules.json")).unwrap();
    std::fs::write(tampered.join("modules.json"), text.replace("Conveyor zone", "Conveyor zone (edited)")).unwrap();
    assert!(ecad_project::load(&tampered).is_err());
}

#[test]
fn the_module_library_admits_lists_and_resolves_pinned_revisions() {
    use ecad_project::{circuit_library, module_library};
    let (zone, _) = conveyor_zone::fixture();
    let dir = tempfile::tempdir().unwrap();
    let circuits = dir.path().join("circuits");
    let modules = dir.path().join("modules");
    // Assembly from a circuit library: missing, then incompatible, then complete.
    let e = module_library::assemble(zone.definition.clone(), &circuits).unwrap_err();
    assert!(e.contains("missing dependency"), "{e}");
    for template in zone.templates.values() {
        let mut altered = template.clone();
        if template.name == "example.conveyor_sensors" {
            altered.title = "Altered sensors".into();
        }
        circuit_library::publish(&circuits, &altered).unwrap();
    }
    let e = module_library::assemble(zone.definition.clone(), &circuits).unwrap_err();
    assert!(e.contains("incompatible dependency"), "{e}");
    let exact = dir.path().join("exact");
    for template in zone.templates.values() {
        circuit_library::publish(&exact, template).unwrap();
    }
    let assembled = module_library::assemble(zone.definition.clone(), &exact).unwrap();
    assert_eq!(assembled, zone);
    // Publish, refuse a replacement, list and load.
    module_library::publish(&modules, &zone).unwrap();
    let mut other = zone.clone();
    other.definition.title = "Changed".into();
    assert!(module_library::publish(&modules, &other).is_err(), "an existing revision is immutable");
    let mut next = other.clone();
    next.definition.revision = 2;
    module_library::publish(&modules, &next).unwrap();
    std::fs::write(modules.join("example.broken@1.json"), "{}").unwrap();
    let (entries, rejected) = module_library::list(&modules).unwrap();
    assert_eq!(
        entries.iter().map(|e| (e.name.as_str(), e.revision)).collect::<Vec<_>>(),
        [("example.conveyor_zone", 1), ("example.conveyor_zone", 2)]
    );
    assert_eq!(rejected.len(), 1, "an invalid entry is reported, not skipped");
    assert_eq!(module_library::load(&modules, "example.conveyor_zone", 1).unwrap(), zone);
    // A revision update is planned against the instance, never applied by itself: revision 2
    // changes only the title, so the update is supported and nothing else changes.
    let (_, rest) = conveyor_zone::fixture();
    let built = conveyor_from_zone(&zone, &rest);
    let plan = registry::query(
        &built.project,
        "preview_module_change",
        &json!({"id": ZONE_1, "change": "update", "record": {"module": next}}),
    )
    .unwrap();
    assert_eq!(plan["conflicts"], json!([]), "{plan}");
    let mut updated = built.project.clone();
    let lowered =
        registry::lower(&built.project, "update_module", &json!({"id": ZONE_1, "record": {"module": next}})).unwrap();
    updated.apply(Command::Batch(lowered.commands)).unwrap();
    assert_eq!(updated.module_instances[&ZONE_1].definition.revision, 2);
    assert_eq!(updated.devices, built.project.devices);
}
