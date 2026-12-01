//! Reuse the pinned M12 design, partitioning its authored coordinates by sheet.
//! No original schematic functions or connections are copied into the generated project.
use ecad_model::generation::plan_template_page;
use ecad_model::panel::PanelItemKind;
use ecad_model::templates::{Configuration, End, Port, PortKind, Template, instantiate};
use ecad_model::{Command, DeviceId, Endpoint, Project};
use serde_json::json;
use std::collections::BTreeMap;

fn empty(name: &str, title: &str) -> Template {
    serde_json::from_value(json!({"name":name,"title":title,"revision":1})).unwrap()
}

fn port(template: &mut Template, end: &End) -> End {
    let key = match end {
        End::Terminal { device, terminal } => format!("{device}_{terminal}"),
        End::Node { key } | End::Port { key } => key.clone(),
    };
    let kind = if key.starts_with("node_") { PortKind::Node } else { PortKind::Terminal };
    template.ports.insert(key.clone(), Port { kind, option: None });
    End::Port { key }
}

#[path = "../support/conveyor_requirements.rs"]
mod conveyor_requirements;

fn original_requirements(project: &mut Project) {
    use ecad_model::product::{FunctionKind, ProductFunction, Spec, SpecValue};
    use ecad_model::requirements::{ParameterValue, Requirement, RequirementId};
    for (number, tag, kind, parameters) in conveyor_requirements::engineering() {
        let id = RequirementId::from_u128(number);
        let device = project.device_by_tag(tag).unwrap().clone();
        let location = if number == 1 { project.location_by_designation("+CAB") } else { device.location };
        let requirement: Requirement = serde_json::from_value(json!({
            "id":id,"kind":kind,"section":device.section.unwrap(),"location":location,
            "description":tag,"quantity":1,"parameters":parameters
        }))
        .unwrap();
        let mut part = project.parts[&device.parts[0].product].clone();
        part.specs = requirement
            .parameters
            .iter()
            .filter_map(|(name, param)| {
                if matches!(name.as_str(), "reserved_inputs" | "reserved_outputs") {
                    return None;
                }
                let value = match param.value.as_ref()? {
                    ParameterValue::Quantity { value, unit } => {
                        SpecValue::Quantity { value: *value, unit: unit.clone() }
                    }
                    ParameterValue::Count { value } => {
                        SpecValue::Quantity { value: f64::from(*value), unit: "1".into() }
                    }
                    ParameterValue::Boolean { value } => SpecValue::Text { text: value.to_string() },
                    ParameterValue::Text { text } => SpecValue::Text { text: text.clone() },
                };
                Some(Spec { name: name.clone(), raw: String::new(), unknown: false, value: Some(value) })
            })
            .collect();
        if number == 3 {
            part.specs.retain(|entry| !matches!(entry.name.as_str(), "digital_inputs" | "digital_outputs"));
            for (name, value) in [("digital_inputs", 13.0), ("digital_outputs", 8.0)] {
                part.specs.push(Spec {
                    name: name.into(),
                    raw: String::new(),
                    unknown: false,
                    value: Some(SpecValue::Quantity { value, unit: "1".into() }),
                });
            }
        }
        if kind == "safetyEquipment" {
            part.safety = true;
        }
        if number == 5 {
            for (name, value) in [("trip_min", 1.1), ("trip_max", 1.6)] {
                part.specs.push(Spec {
                    name: name.into(),
                    raw: String::new(),
                    unknown: false,
                    value: Some(SpecValue::Quantity { value, unit: "A".into() }),
                });
            }
        }
        let mut terminals: std::collections::BTreeSet<_> = project
            .terminals
            .values()
            .filter(|terminal| terminal.device == device.id)
            .map(|terminal| terminal.designation.clone())
            .collect();
        if number == 3 {
            // The synthetic catalogue describes the full physical PLC, not just
            // the channels currently drawn. Retain all original terminal names.
            terminals.extend((0..21).map(|slot| slot.to_string()));
        }
        part.functions = vec![ProductFunction {
            kind: FunctionKind::Other,
            terminals: terminals.into_iter().collect(),
            symbol: None,
            description: String::new(),
        }];
        project
            .apply(Command::Batch(vec![
                Command::PutRequirement(requirement),
                Command::LinkRequirement { device: device.id, requirement: Some(id) },
                Command::UpdatePart(part),
            ]))
            .unwrap();
        if number == 3 {
            project
                .apply(Command::ReserveRequirementIo {
                    device: device.id,
                    slots: Some(ecad_model::requirements::PlcReservations { digital_inputs: 4, digital_outputs: 2 }),
                })
                .unwrap();
        }
        let product = device.parts[0].product;
        let plan = project.plan_replacement(device.id, Some(product), product, &Default::default()).unwrap();
        project.apply(Command::Batch(project.replacement_commands(&plan, false).unwrap())).unwrap();
    }
}

pub fn build() -> Project {
    let circuits: Vec<Template> = serde_json::from_str(include_str!("../../fixtures/conveyor-circuits.json")).unwrap();
    let source = ecad_model::conveyor::conveyor().unwrap();
    let mut foundation = empty("example.conveyor_equipment", "Conveyor equipment");
    let mut sheets: Vec<_> =
        (1..=5).map(|i| empty(&format!("example.conveyor_sheet_{i}"), &format!("Conveyor sheet {i}"))).collect();
    for circuit in circuits {
        assert!(circuit.parameters.is_empty());
        foundation.devices.extend(circuit.devices);
        foundation.nodes.extend(circuit.nodes);
        for (key, mut drawing) in circuit.drawings {
            let index = (drawing.at.x / 432.0).floor() as usize;
            let sheet = &mut sheets[index];
            drawing.at.x -= index as f64 * 432.0;
            for end in drawing.points.values_mut() {
                *end = port(sheet, end);
            }
            sheet.symbols.insert(drawing.symbol.0.clone(), circuit.symbols[&drawing.symbol.0].clone());
            assert!(sheet.drawings.insert(key, drawing).is_none());
        }
        for (key, mut wire) in circuit.wires {
            let mut route = circuit.routes[&key].clone();
            let index = (route[0].x / 432.0).floor() as usize;
            for point in &mut route {
                assert_eq!((point.x / 432.0).floor() as usize, index);
                point.x -= index as f64 * 432.0;
            }
            let sheet = &mut sheets[index];
            wire.from = port(sheet, &wire.from);
            wire.to = port(sheet, &wire.to);
            if let Some(core) = &wire.cable_core {
                sheet.cables.insert(core.cable.clone(), circuit.cables[&core.cable].clone());
            }
            assert!(sheet.routes.insert(key.clone(), route).is_none());
            assert!(sheet.wires.insert(key, wire).is_none());
        }
    }
    let mut project = Project::new(&source.name);
    for symbol in ecad_model::library::iec() {
        project.apply(Command::AddSymbol(symbol)).unwrap();
    }
    // Use A2 sheets for the generated baseline: the original A3 artwork is too
    // dense for M13's additional routing and title-block clearance. No scale
    // change to symbols or reduction in the generator's safety margins.
    project.apply(Command::SetSheet(ecad_model::Sheet { width: 594.0, height: 420.0, ..source.sheet })).unwrap();
    for (_, section) in source.sections_in_order() {
        project.apply(Command::AddSection(section.clone())).unwrap();
    }
    for (_, location) in source.locations_in_order() {
        project.apply(Command::AddLocation(location.clone())).unwrap();
    }
    for part in source.parts.values() {
        project.apply(Command::AddPart(part.clone())).unwrap();
    }
    let (commands, foundation) =
        instantiate(&project, foundation, DeviceId::from_u128(0x1300).0, Configuration::default()).unwrap();
    project.apply(commands).unwrap();
    let mut endpoints = BTreeMap::new();
    for (index, key) in foundation.template.devices.keys().enumerate() {
        project
            .apply(Command::RenameDevice { id: foundation.device_id(key), tag: format!("-TMP{}", index + 1) })
            .unwrap();
    }
    for (key, equipment) in &foundation.template.devices {
        let id = foundation.device_id(key);
        let tag = format!("-{key}");
        let old = source.devices.values().find(|d| d.tag == tag).unwrap();
        project
            .apply(Command::Batch(vec![
                Command::RenameDevice { id, tag },
                Command::AssignDevice { device: id, section: old.section, location: old.location },
                Command::SetDeviceParts { id, parts: old.parts.clone() },
                Command::SetSelection { device: id, selection: None },
            ]))
            .unwrap();
        if let Some(capacity) = source.numbering.capacities.get(&old.id) {
            project.apply(Command::SetCapacity { device: id, capacity: Some(*capacity) }).unwrap();
        }
        for terminal in equipment.terminals.keys() {
            endpoints.insert(format!("{key}_{terminal}"), Endpoint::Terminal(foundation.terminal_id(key, terminal)));
        }
    }
    for key in foundation.template.nodes.keys() {
        endpoints.insert(key.clone(), Endpoint::Node(foundation.node_id(key)));
    }
    assert!(project.pages.is_empty() && project.functions.is_empty());
    let mut instances = Vec::new();
    for (index, sheet) in sheets.into_iter().enumerate() {
        let ports = sheet.ports.keys().map(|key| (key.clone(), endpoints[key])).collect();
        let id = DeviceId::from_u128(0x1301 + index as u128).0;
        let (commands, _) = instantiate(&project, sheet, id, Configuration { ports, ..Default::default() }).unwrap();
        project.apply(commands).unwrap();
        instances.push(id);
    }
    original_requirements(&mut project);
    let normalized_nets = |project: &Project| {
        let mut nets: Vec<_> = project
            .netlist()
            .nets
            .into_iter()
            .map(|net| {
                let mut terminals: Vec<_> = net
                    .endpoints
                    .into_iter()
                    .filter_map(|endpoint| match endpoint {
                        Endpoint::Terminal(id) => {
                            let terminal = &project.terminals[&id];
                            Some(format!(
                                "{}:{}:{}",
                                project.devices[&terminal.device].tag, terminal.designation, terminal.point
                            ))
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
    };
    assert_eq!(normalized_nets(&project), normalized_nets(&source));
    let netlist = project.netlist();
    assert!(netlist.is_complete());
    assert_eq!(project.undrawn.len(), source.connections.len());
    for id in &instances {
        let plan = plan_template_page(&project, *id, None).unwrap();
        assert!(plan.undrawn_wires.is_empty(), "sheet {id}: {:?}", plan.notes);
        project.apply(Command::Batch(plan.commands)).unwrap();
    }
    assert_eq!(project.netlist(), netlist);
    assert_eq!(project.connections.len(), source.connections.len());
    assert!(project.undrawn.is_empty());
    for id in instances {
        assert!(plan_template_page(&project, id, None).unwrap().commands.is_empty());
    }
    for (id, panel) in &source.panels {
        project.apply(Command::AddPage(source.pages[id].clone())).unwrap();
        project.apply(Command::SetPanel { page: *id, panel: Some(*panel) }).unwrap();
    }
    for item in source.panel_items.values() {
        let mut item = item.clone();
        if let PanelItemKind::Device { device } = item.kind {
            let key = source.devices[&device].tag.trim_start_matches('-');
            item.kind = PanelItemKind::Device { device: foundation.device_id(key) };
        }
        project.apply(Command::AddPanelItem(item)).unwrap();
    }
    project
}
