use super::*;
use crate::connectivity::GroupId;
use crate::numbering::TagScope;
use crate::templates::standard;
use crate::{Device, DeviceId, NodeEntry, NodeId, NodeKind, TerminalEntry, TerminalId};
use serde_json::json;

/// A small relay circuit: a command terminal port and a node port, no requirement draft.
fn relay() -> Template {
    serde_json::from_value(json!({
        "name": "test.relay", "revision": 1, "title": "Relay",
        "parameters": {"label": {"default": {"type": "text", "value": "Relay"}}},
        "devices": {"K": {
            "role": "relay", "tag_prefix": "-K", "product_class": "relay", "description": "${label}",
            "terminals": {"A1": {"designation": "A1"}, "A2": {"designation": "A2"}, "13": {"designation": "13"}, "14": {"designation": "14"}}
        }},
        "ports": {"cmd": {"kind": "terminal"}, "m": {"kind": "node"}, "feed": {"kind": "node"}},
        "wires": {
            "w1": {"from": {"type": "port", "key": "cmd"}, "to": {"type": "terminal", "device": "K", "terminal": "A1"}},
            "w2": {"from": {"type": "terminal", "device": "K", "terminal": "A2"}, "to": {"type": "port", "key": "m"}},
            "w3": {"from": {"type": "port", "key": "feed"}, "to": {"type": "terminal", "device": "K", "terminal": "13"}}
        }
    }))
    .unwrap()
}

fn lamp() -> Template {
    standard::get("iec.lamp", 1).unwrap()
}

fn definition(relay: &Template, lamp: &Template) -> Definition {
    serde_json::from_value(json!({
        "name": "test.unit", "revision": 1, "title": "Signal unit",
        "parameters": {
            "voltage": {"default": {"type": "quantity", "value": 24.0, "unit": "V"}, "minimum": 0.0, "maximum": 48.0},
            "label": {"default": {"type": "text", "value": "Run relay"}},
            "colour": {"default": {"type": "choice", "value": "green"}, "choices": ["green", "red"]}
        },
        "interfaces": {
            "command": {"kind": "terminal", "description": "PLC output"},
            "m": {"kind": "node", "description": "0 V"},
            "feed": {"kind": "node", "description": "24 V"}
        },
        "sections": {"ctl": {"name": "CTL", "description": "Control"}, "sig": {"name": "SIG", "parent": "ctl"}},
        "requirements": {
            "lamp": {"kind": "operatorDevice", "section": "sig", "description": "Run lamp", "parameters": {
                "role": {"type": "fixed", "value": {"type": "text", "text": "indicator"}},
                "color": {"type": "parameter", "name": "colour"},
                "supply_voltage": {"type": "parameter", "name": "voltage"}
            }},
            "spare": {"kind": "generic", "description": "Spare", "parameters": {
                "voltage": {"type": "derived", "requirement": "lamp", "parameter": "supply_voltage"}
            }}
        },
        "circuits": {
            "relay": {"template": TemplateRef::to(relay).unwrap(), "section": "ctl",
                "parameters": {"label": {"type": "parameter", "name": "label"}},
                "ports": {"cmd": {"type": "interface", "name": "command"}, "m": {"type": "interface", "name": "m"},
                          "feed": {"type": "interface", "name": "feed"}}},
            "lamp": {"template": TemplateRef::to(lamp).unwrap(), "section": "sig",
                "ports": {"command": {"type": "terminal", "circuit": "relay", "device": "K", "terminal": "14"},
                          "M": {"type": "interface", "name": "m"}},
                "requirements": {"lamp": "lamp"}}
        }
    }))
    .unwrap()
}

fn resolved() -> Resolved {
    let (relay, lamp) = (relay(), lamp());
    let definition = definition(&relay, &lamp);
    let templates = [relay, lamp].into_iter().map(|t| (format!("{}@{}", t.name, t.revision), t)).collect();
    Resolved { definition, templates }
}

struct Site {
    project: Project,
    command: TerminalId,
    m: NodeId,
    feed: NodeId,
}

fn site() -> Site {
    let mut project = Project::new("Module test");
    let (m, feed) = (NodeId::new(), NodeId::new());
    project.apply(Command::AddNode(NodeEntry::new(m, NodeKind::Potential, "M"))).unwrap();
    project.apply(Command::AddNode(NodeEntry::new(feed, NodeKind::Potential, "L+"))).unwrap();
    let plc = DeviceId::new();
    project.apply(Command::AddDevice(Device::new(plc, "-A1", "PLC"))).unwrap();
    let command = TerminalId(Uuid::new_v4());
    let terminal = TerminalEntry {
        id: command,
        device: plc,
        group: GroupId(Uuid::new_v4()),
        point: String::new(),
        designation: "Q0.0".into(),
        channel: None,
        unreconciled: false,
    };
    project.apply(Command::AddTerminal(terminal)).unwrap();
    project.apply(Command::AddSection(Section::new(SectionId::from_u128(1), "CONV", None))).unwrap();
    Site { project, command, m, feed }
}

fn configuration(site: &Site, designation: &str) -> Configuration {
    Configuration {
        parent: Some(SectionId::from_u128(1)),
        designation: designation.into(),
        bindings: [
            ("command".to_owned(), Endpoint::Terminal(site.command)),
            ("m".to_owned(), Endpoint::Node(site.m)),
            ("feed".to_owned(), Endpoint::Node(site.feed)),
        ]
        .into(),
        ..Default::default()
    }
}

fn id(n: u128) -> Uuid {
    Uuid::from_u128(0x16_0000 + n)
}

#[test]
fn instantiation_is_one_undoable_step_with_derived_identities() {
    let mut site = site();
    let before = site.project.clone();
    let (command, instance) = instantiate(&site.project, resolved(), id(1), configuration(&site, "Z1")).unwrap();
    let (again, _) = instantiate(&site.project, resolved(), id(1), configuration(&site, "Z1")).unwrap();
    assert_eq!(command, again, "deterministic planning");
    let undo = site.project.apply(command).unwrap();
    let after = site.project.clone();
    // Sections, requirements, circuits and the instance record, in the target sections.
    assert_eq!(site.project.section_path(instance.section_id("sig")), ["CONV", "Z1", "CTL", "SIG"]);
    assert_eq!(site.project.module_instances[&id(1)], instance);
    let relay = &site.project.template_instances[&instance.circuit_id("relay")];
    let k = &site.project.devices[&relay.device_id("K")];
    assert_eq!((k.tag.as_str(), k.description.as_str()), ("-K1", "Run relay"));
    assert_eq!(k.section, Some(instance.section_id("ctl")));
    let lamp = &site.project.template_instances[&instance.circuit_id("lamp")];
    let h = lamp.device_id("lamp");
    assert_eq!(site.project.requirements.device_links[&h], instance.requirement_id("lamp"));
    let requirement = &site.project.requirements.items[&instance.requirement_id("lamp")];
    assert_eq!(
        requirement.parameters["supply_voltage"].value,
        Some(ParameterValue::Quantity { value: 24.0, unit: "V".into() })
    );
    assert_eq!(requirement.parameters["color"].value, Some(ParameterValue::Text { text: "green".into() }));
    assert_eq!(requirement.parameters["role"].provenance.as_ref().unwrap().origin, Origin::Suggested);
    let spare = &site.project.requirements.items[&instance.requirement_id("spare")];
    assert!(spare.parameters["voltage"].value.is_none() && spare.parameters["voltage"].derived_from.is_some());
    assert_eq!(spare.section, instance.root_section());
    // The lamp's command is the relay's contact: an internal binding, not an interface.
    let net = site.project.netlist();
    assert!(net.nets.iter().any(|n| n.endpoints.contains(&Endpoint::Terminal(relay.terminal_id("K", "14")))
        && n.endpoints.contains(&Endpoint::Terminal(lamp.terminal_id("lamp", "tX1")))));
    // Byte-exact undo and redo.
    let redo = site.project.apply(undo).unwrap();
    assert_eq!(site.project, before);
    site.project.apply(redo).unwrap();
    assert_eq!(site.project, after);
}

#[test]
fn invalid_parameters_bindings_and_dependencies_are_refused_before_planning() {
    let site = site();
    let try_with = |change: &dyn Fn(&mut Resolved, &mut Configuration)| {
        let mut module = resolved();
        let mut config = configuration(&site, "Z1");
        change(&mut module, &mut config);
        instantiate(&site.project, module, id(1), config).map(|_| ()).unwrap_err().to_string()
    };
    let quantity = |v: f64, unit: &str| Value::Quantity { value: v, unit: unit.into() };
    assert!(
        try_with(&|_, c| {
            c.parameters.insert("voltage".into(), quantity(60.0, "V"));
        })
        .contains("voltage")
    );
    assert!(
        try_with(&|_, c| {
            c.parameters.insert("voltage".into(), quantity(2.0, "A"));
        })
        .contains("voltage"),
        "wrong unit dimension"
    );
    assert!(
        try_with(&|_, c| {
            c.parameters.insert("voltage".into(), Value::Count { value: 2 });
        })
        .contains("voltage"),
        "wrong type"
    );
    assert!(
        try_with(&|_, c| {
            c.parameters.insert("colour".into(), Value::Choice { value: "blue".into() });
        })
        .contains("colour")
    );
    assert!(
        try_with(&|_, c| {
            c.parameters.insert("speed".into(), Value::Count { value: 2 });
        })
        .contains("unknown module parameter")
    );
    // A unit conversion is accepted: 12000 mV is within 0–48 V.
    let mut config = configuration(&site, "Z1");
    config.parameters.insert("voltage".into(), quantity(12000.0, "mV"));
    assert!(instantiate(&site.project, resolved(), id(1), config).is_ok());
    assert!(
        try_with(&|_, c| {
            c.bindings.remove("m");
        })
        .contains("binding")
    );
    assert!(
        try_with(&|_, c| {
            c.bindings.insert("m".into(), Endpoint::Terminal(site.command));
        })
        .contains("wrong kind")
    );
    assert!(
        try_with(&|_, c| {
            c.bindings.insert("feed".into(), Endpoint::Node(NodeId::new()));
        })
        .contains("existing")
    );
    assert!(
        try_with(&|m, _| {
            m.templates.remove("iec.lamp@1");
        })
        .contains("missing dependency")
    );
    assert!(
        try_with(&|m, _| {
            m.templates.get_mut("test.relay@1").unwrap().title = "Changed".into();
        })
        .contains("incompatible dependency")
    );
    assert!(
        try_with(&|m, _| {
            let mut extra = relay();
            extra.revision = 2;
            m.templates.insert("test.relay@2".into(), extra);
        })
        .contains("not used")
    );
    assert!(
        try_with(&|m, c| {
            m.definition.interfaces.remove("command");
            c.bindings.remove("command");
            m.definition.circuits.get_mut("relay").unwrap().ports.insert(
                "cmd".into(),
                Binding::Terminal { circuit: "lamp".into(), device: "lamp".into(), terminal: "tX2".into() },
            );
        })
        .contains("cycle")
    );
    assert!(
        try_with(&|m, _| {
            m.definition.circuits.get_mut("lamp").unwrap().ports.remove("M");
        })
        .contains("not bound")
    );
    assert!(try_with(&|_, c| c.designation = "Z 1".into()).contains("designation"));
    assert!(try_with(&|m, _| m.definition.name = "iec.unit".into()).contains("reserved"));
}

#[test]
fn a_second_instance_changes_nothing_existing_and_numbers_in_its_scope() {
    for scope in [TagScope::Project, TagScope::Section] {
        let mut site = site();
        site.project.apply(Command::SetTagScope(scope)).unwrap();
        let (first, one) = instantiate(&site.project, resolved(), id(1), configuration(&site, "Z1")).unwrap();
        site.project.apply(first).unwrap();
        let before = site.project.clone();
        assert!(instantiate(&site.project, resolved(), id(1), configuration(&site, "Z2")).is_err(), "duplicate id");
        assert!(
            instantiate(&site.project, resolved(), id(2), configuration(&site, "Z1"))
                .unwrap_err()
                .to_string()
                .contains("already exists"),
            "duplicate designation"
        );
        let (second, two) = instantiate(&site.project, resolved(), id(2), configuration(&site, "Z2")).unwrap();
        site.project.apply(second).unwrap();
        for (id, d) in &before.devices {
            assert_eq!(&site.project.devices[id], d);
        }
        for (id, t) in &before.terminals {
            assert_eq!(&site.project.terminals[id], t);
        }
        for (id, w) in &before.undrawn {
            assert_eq!(&site.project.undrawn[id], w);
        }
        assert_eq!(before.template_instances.len() + 2, site.project.template_instances.len());
        let k = |instance: &Instance| {
            let relay = &site.project.template_instances[&instance.circuit_id("relay")];
            site.project.devices[&relay.device_id("K")].tag.clone()
        };
        match scope {
            TagScope::Section => assert_eq!((k(&one), k(&two)), ("-K1".into(), "-K1".into()), "section-scoped"),
            TagScope::Project => assert_eq!((k(&one), k(&two)), ("-K1".into(), "-K2".into()), "project-wide"),
        }
        // A different definition with the same name and revision is ambiguous.
        let mut other = resolved();
        other.definition.title = "Other".into();
        assert!(
            instantiate(&site.project, other, id(3), configuration(&site, "Z3"))
                .unwrap_err()
                .to_string()
                .contains("conflicting")
        );
    }
}

#[test]
fn updates_change_only_what_the_module_still_owns_and_report_conflicts() {
    let mut site = site();
    let (command, instance) = instantiate(&site.project, resolved(), id(1), configuration(&site, "Z1")).unwrap();
    site.project.apply(command).unwrap();
    let mut values = instance.configuration.parameters.clone();
    values.insert("voltage".into(), Value::Quantity { value: 12.0, unit: "V".into() });
    let plan = plan_update(&site.project, id(1), resolved(), &values, Refined::Conflict).unwrap();
    assert!(plan.conflicts.is_empty(), "{:?}", plan.conflicts);
    let mut updated = site.project.clone();
    updated.apply(Command::Batch(plan.commands.clone())).unwrap();
    let requirement = &updated.requirements.items[&instance.requirement_id("lamp")];
    assert_eq!(
        requirement.parameters["supply_voltage"].value,
        Some(ParameterValue::Quantity { value: 12.0, unit: "V".into() })
    );
    assert_eq!(updated.devices, site.project.devices, "no device changed");
    assert_eq!(updated.template_instances, site.project.template_instances, "no circuit regenerated");
    // A circuit parameter would regenerate the relay: a conflict, nothing planned.
    let mut relabel = values.clone();
    relabel.insert("label".into(), Value::Text { value: "Other".into() });
    let plan = plan_update(&site.project, id(1), resolved(), &relabel, Refined::Conflict).unwrap();
    assert!(plan.commands.is_empty() && plan.conflicts.iter().any(|c| c.contains("circuit relay")), "{plan:?}");
    // A person refined the requirement: the module never overwrites it unless told to keep it.
    let mut refined = site.project.requirements.items[&instance.requirement_id("lamp")].clone();
    refined.description = "Run lamp, refined".into();
    site.project.apply(Command::PutRequirement(refined.clone())).unwrap();
    let plan = plan_update(&site.project, id(1), resolved(), &values, Refined::Conflict).unwrap();
    assert!(plan.commands.is_empty() && plan.conflicts.iter().any(|c| c.contains("requirement lamp")), "{plan:?}");
    let plan = plan_update(&site.project, id(1), resolved(), &values, Refined::Keep).unwrap();
    assert!(plan.conflicts.is_empty() && plan.notes.iter().any(|n| n.contains("keeps")));
    let mut kept = site.project.clone();
    kept.apply(Command::Batch(plan.commands)).unwrap();
    assert_eq!(kept.requirements.items[&refined.id], refined);
    assert_eq!(kept.module_instances[&id(1)].configuration.parameters["voltage"], values["voltage"]);
    // Nothing to do is refused; an update that changes the template revision conflicts.
    assert!(plan_update(&site.project, id(1), resolved(), &instance.configuration.parameters, Refined::Keep).is_err());
    let mut revised = resolved();
    revised.definition.revision = 2;
    let mut relay2 = relay();
    relay2.revision = 2;
    revised.templates.remove("test.relay@1");
    revised.definition.circuits.get_mut("relay").unwrap().template = TemplateRef::to(&relay2).unwrap();
    revised.templates.insert("test.relay@2".into(), relay2);
    let plan = plan_update(&site.project, id(1), revised, &values, Refined::Keep).unwrap();
    assert!(plan.conflicts.iter().any(|c| c.contains("test.relay@1 would change to test.relay@2")), "{plan:?}");
}

#[test]
fn removal_restores_the_project_or_reports_what_was_built_on_it() {
    let mut site = site();
    let before = site.project.clone();
    let (command, instance) = instantiate(&site.project, resolved(), id(1), configuration(&site, "Z1")).unwrap();
    site.project.apply(command).unwrap();
    let plan = plan_removal(&site.project, id(1)).unwrap();
    assert!(plan.conflicts.is_empty(), "{:?}", plan.conflicts);
    let mut removed = site.project.clone();
    let undo = removed.apply(Command::Batch(plan.commands)).unwrap();
    assert_eq!(removed.devices, before.devices);
    assert_eq!(removed.terminals, before.terminals);
    assert_eq!(removed.undrawn, before.undrawn);
    assert_eq!(removed.nodes, before.nodes);
    assert_eq!(removed.parts, before.parts);
    assert_eq!(removed.requirements, before.requirements);
    assert_eq!(removed.template_instances, before.template_instances);
    assert_eq!(removed.structure.sections, before.structure.sections);
    assert!(removed.module_instances.is_empty());
    removed.apply(undo).unwrap();
    assert_eq!(removed, site.project, "removal is one undo step");
    // A wire from outside to the module's relay is someone else's work: removal refuses.
    let relay = &site.project.template_instances[&instance.circuit_id("relay")];
    let wire = crate::Wire {
        id: crate::ConnectionId::new(),
        from: Endpoint::Terminal(relay.terminal_id("K", "13")),
        to: Endpoint::Node(site.m),
        wire_number: None,
        spec: Default::default(),
    };
    site.project.apply(Command::AddWire(wire)).unwrap();
    let plan = plan_removal(&site.project, id(1)).unwrap();
    assert!(plan.commands.is_empty() && plan.conflicts.iter().any(|c| c.contains("from outside")), "{plan:?}");
}

#[test]
fn instances_round_trip_and_tampering_is_refused() {
    let site = site();
    let (_, instance) = instantiate(&site.project, resolved(), id(1), configuration(&site, "Z1")).unwrap();
    let text = serde_json::to_string(&instance).unwrap();
    let back: Instance = serde_json::from_str(&text).unwrap();
    assert_eq!(back, instance);
    let mut tampered = instance.clone();
    tampered.definition.title = "Tampered".into();
    assert!(tampered.validate().is_err(), "digest no longer matches");
    let mut tampered = instance.clone();
    tampered.configuration.parameters.remove("voltage");
    assert!(tampered.validate().is_err(), "effective parameters are complete");
    let instances: Instances = [(id(2), instance.clone())].into();
    assert!(validate_instances(&instances).is_err(), "key must be the identity");
}

#[test]
fn missing_internal_dependencies_and_duplicate_section_names_are_refused() {
    let mut module = resolved();
    // Lamp is visited before relay in key order and binds its internal terminal.
    module.templates.remove("test.relay@1");
    assert!(module.validate().unwrap_err().to_string().contains("missing dependency"));

    let mut module = resolved();
    let mut section = module.definition.sections["ctl"].clone();
    section.name = "ctl".into();
    module.definition.sections.insert("other".into(), section);
    assert!(module.validate().unwrap_err().to_string().contains("used twice"));
}

#[test]
fn dependency_order_handles_deep_untrusted_graphs_without_recursion() {
    let count = 20_000usize;
    let keys = (0..count).map(|i| i.to_string());
    let order = ordered(
        keys,
        |key| {
            let i: usize = key.parse().unwrap();
            if i + 1 == count { vec![] } else { vec![(i + 1).to_string()] }
        },
        "test",
    )
    .unwrap();
    assert_eq!(order.len(), count);
    assert_eq!(order[0], (count - 1).to_string());
    assert_eq!(order[count - 1], "0");
}

#[test]
fn revisions_are_immutable_and_successive_updates_keep_ownership() {
    let mut site = site();
    let (cmd, instance) = instantiate(&site.project, resolved(), id(1), configuration(&site, "Z1")).unwrap();
    site.project.apply(cmd).unwrap();
    let mut revised = resolved();
    revised.definition.title = "Renamed unit".into();
    assert!(
        plan_update(&site.project, id(1), revised.clone(), &instance.configuration.parameters, Refined::Conflict)
            .unwrap_err()
            .to_string()
            .contains("immutable")
    );
    revised.definition.revision = 2;
    let plan =
        plan_update(&site.project, id(1), revised.clone(), &instance.configuration.parameters, Refined::Conflict)
            .unwrap();
    assert!(plan.conflicts.is_empty());
    let before = site.project.clone();
    let undo = site.project.apply(Command::Batch(plan.commands)).unwrap();
    let after = site.project.clone();
    let redo = site.project.apply(undo).unwrap();
    assert_eq!(site.project, before);
    site.project.apply(redo).unwrap();
    assert_eq!(site.project, after);
    let mut values = instance.configuration.parameters.clone();
    values.insert("voltage".into(), Value::Quantity { value: 12.0, unit: "V".into() });
    let plan = plan_update(&site.project, id(1), revised, &values, Refined::Conflict).unwrap();
    assert!(plan.conflicts.is_empty(), "{:?}", plan.conflicts);
    site.project.apply(Command::Batch(plan.commands)).unwrap();
    assert_eq!(
        site.project.requirements.items[&instance.requirement_id("lamp")].parameters["supply_voltage"].value,
        Some(ParameterValue::Quantity { value: 12.0, unit: "V".into() })
    );
    assert!(plan_removal(&site.project, id(1)).unwrap().conflicts.is_empty());
}

#[test]
fn owned_circuit_records_cannot_be_removed_or_substituted() {
    let mut site = site();
    let (cmd, instance) = instantiate(&site.project, resolved(), id(1), configuration(&site, "Z1")).unwrap();
    site.project.apply(cmd).unwrap();
    let circuit = instance.circuit_id("relay");
    let before = site.project.clone();
    assert!(site.project.apply(Command::RemoveTemplateInstance(circuit)).is_err());
    assert_eq!(site.project, before);
    // A forged mismatching but internally valid template record must not survive persistence.
    let mut broken = site.project.clone();
    let record = broken.template_instances.get_mut(&circuit).unwrap();
    record.template.title = "Different template".into();
    record.digest = record.template.digest().unwrap();
    assert!(check_project(&broken).unwrap_err().to_string().contains("different pinned template"));
    // A section belonging to the module cannot be removed, even after its content is emptied.
    let mut broken = site.project.clone();
    let section = instance.section_id("sig");
    broken.devices.retain(|_, d| d.section != Some(section));
    broken.requirements.items.retain(|_, r| r.section != section);
    assert!(broken.apply(Command::RemoveSection(section)).unwrap_err().to_string().contains("functional module"));
}

#[test]
fn removal_refuses_a_rewired_module_wire() {
    let mut site = site();
    let (cmd, instance) = instantiate(&site.project, resolved(), id(1), configuration(&site, "Z1")).unwrap();
    site.project.apply(cmd).unwrap();
    let circuit = &site.project.template_instances[&instance.circuit_id("relay")];
    let wire = circuit.wire_id("w1");
    let mut changed = site.project.undrawn[&wire].clone();
    changed.from = Endpoint::Node(site.feed);
    site.project.apply(Command::RemoveWire(wire)).unwrap();
    site.project.apply(Command::AddWire(changed)).unwrap();
    let before = site.project.clone();
    let plan = plan_removal(&site.project, id(1)).unwrap();
    assert!(plan.commands.is_empty() && plan.conflicts.iter().any(|c| c.contains("rewired")));
    assert_eq!(site.project, before);
}

#[test]
fn missing_cross_circuit_dependency_is_rejected_without_panicking() {
    let mut module = resolved();
    // "lamp" sorts before "relay" and binds to relay's terminal.
    module.templates.remove("test.relay@1");
    assert!(module.validate().unwrap_err().to_string().contains("missing dependency"));
}

#[test]
fn revisions_are_immutable_and_new_requirements_cannot_overwrite_existing_ids() {
    let mut site = site();
    let (command, instance) = instantiate(&site.project, resolved(), id(1), configuration(&site, "Z1")).unwrap();
    site.project.apply(command).unwrap();
    let mut mutated = resolved();
    mutated.definition.title = "Mutated revision".into();
    assert!(
        plan_update(&site.project, id(1), mutated, &instance.configuration.parameters, Refined::Conflict)
            .unwrap_err()
            .to_string()
            .contains("immutable")
    );
    let mut revised = resolved();
    revised.definition.revision = 2;
    let new_key = "additional";
    let declaration = revised.definition.requirements["spare"].clone();
    revised.definition.requirements.insert(new_key.into(), declaration);
    let mut occupied = instance.expected_requirement("spare");
    occupied.id = instance.requirement_id(new_key);
    site.project.apply(Command::PutRequirement(occupied)).unwrap();
    let before = site.project.clone();
    let plan =
        plan_update(&site.project, id(1), revised, &instance.configuration.parameters, Refined::Conflict).unwrap();
    assert!(plan.commands.is_empty() && plan.conflicts.iter().any(|c| c.contains("identity is already in use")));
    assert_eq!(site.project, before);
}

#[test]
fn successive_revision_updates_and_removal_do_not_conflict_with_own_provenance() {
    let mut site = site();
    let (command, instance) = instantiate(&site.project, resolved(), id(1), configuration(&site, "Z1")).unwrap();
    site.project.apply(command).unwrap();
    let mut revised = resolved();
    revised.definition.revision = 2;
    let plan =
        plan_update(&site.project, id(1), revised.clone(), &instance.configuration.parameters, Refined::Conflict)
            .unwrap();
    assert!(plan.conflicts.is_empty(), "{:?}", plan.conflicts);
    let before = site.project.clone();
    let undo = site.project.apply(Command::Batch(plan.commands)).unwrap();
    let after = site.project.clone();
    let redo = site.project.apply(undo).unwrap();
    assert_eq!(site.project, before);
    site.project.apply(redo).unwrap();
    assert_eq!(site.project, after);
    let mut values = instance.configuration.parameters.clone();
    values.insert("voltage".into(), Value::Quantity { value: 12.0, unit: "V".into() });
    let plan = plan_update(&site.project, id(1), revised, &values, Refined::Conflict).unwrap();
    assert!(plan.conflicts.is_empty(), "{:?}", plan.conflicts);
    site.project.apply(Command::Batch(plan.commands)).unwrap();
    let removal = plan_removal(&site.project, id(1)).unwrap();
    assert!(removal.conflicts.is_empty(), "{:?}", removal.conflicts);
}

#[test]
fn module_ownership_refuses_direct_circuit_removal_and_mismatched_pin() {
    let mut site = site();
    let (command, instance) = instantiate(&site.project, resolved(), id(1), configuration(&site, "Z1")).unwrap();
    site.project.apply(command).unwrap();
    let before = site.project.clone();
    let circuit = instance.circuit_id("relay");
    assert!(site.project.apply(Command::RemoveTemplateInstance(circuit)).is_err());
    assert_eq!(site.project, before);
    site.project.template_instances.get_mut(&circuit).unwrap().digest = "0".repeat(64);
    assert!(check_project(&site.project).is_err());
}

#[test]
fn required_ports_and_pinned_configuration_are_validated() {
    let mut module = resolved();
    // The shared M interface is still used by the lamp, but the relay is missing a required port.
    module.definition.circuits.get_mut("relay").unwrap().ports.remove("m");
    assert!(module.validate().unwrap_err().to_string().contains("required port m"));
    let mut site = site();
    let (cmd, instance) = instantiate(&site.project, resolved(), id(1), configuration(&site, "Z1")).unwrap();
    site.project.apply(cmd).unwrap();
    let circuit = instance.circuit_id("relay");
    let mut broken = site.project.clone();
    broken
        .template_instances
        .get_mut(&circuit)
        .unwrap()
        .configuration
        .ports
        .insert("feed".into(), Endpoint::Node(site.m));
    assert!(check_project(&broken).unwrap_err().to_string().contains("different pinned bindings"));
    let mut broken = site.project.clone();
    broken
        .template_instances
        .get_mut(&circuit)
        .unwrap()
        .configuration
        .parameters
        .insert("label".into(), Value::Text { value: "Altered".into() });
    assert!(check_project(&broken).unwrap_err().to_string().contains("different pinned configuration"));
}
