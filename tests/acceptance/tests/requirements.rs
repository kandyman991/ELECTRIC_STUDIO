//! M11 requirements in project revisions, draft baselines and engineering reports.

#![allow(clippy::unwrap_used)]

use ecad_editor::change::{self, Actor};
use ecad_editor::{archive, lifecycle, registry, report};
use ecad_model::requirements::{Parameter, ParameterRef, ParameterValue, Requirement, RequirementId, RequirementKind};
use ecad_model::{Command, Project, SectionId};
use ecad_project::state::Quiet;
use serde_json::json;

fn requirement(id: u128, section: SectionId, kind: RequirementKind, description: &str) -> Requirement {
    Requirement {
        id: RequirementId::from_u128(id),
        kind,
        section,
        location: None,
        description: description.into(),
        quantity: 1,
        etim_class: None,
        parameters: Default::default(),
    }
}

fn parameter(value: Option<ParameterValue>, derived_from: Option<ParameterRef>) -> Parameter {
    Parameter { value, derived_from, etim_feature: None, provenance: None, verification: None }
}

#[test]
fn requirement_edits_survive_baselines_and_archives_and_reach_safety_dependents() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    let mut project = Project::new("Requirements");
    let section = SectionId::new();
    project.apply(Command::AddSection(ecad_model::structure::Section::new(section, "CTRL", None))).unwrap();

    let mut motor = requirement(1, section, RequirementKind::Motor, "Motor");
    let current = |value| ParameterValue::Quantity { value, unit: "A".into() };
    motor.parameters.insert("rated_current".into(), parameter(Some(current(1.5)), None));
    let mut relay = requirement(2, section, RequirementKind::SafetyEquipment, "Safety equipment");
    relay.parameters.insert(
        "motor_current".into(),
        parameter(None, Some(ParameterRef { requirement: motor.id, parameter: "rated_current".into() })),
    );
    let mut requirements = project.requirements.clone();
    requirements.items.extend([(motor.id, motor.clone()), (relay.id, relay.clone())]);
    project.apply(Command::SetRequirements(requirements)).unwrap();
    ecad_project::save(&project, &root).unwrap();
    let actor = Actor::Person { user: "engineer".into() };
    let (_, baseline) = lifecycle::create_baseline(&root, &actor, &Default::default()).unwrap();

    let before = project.clone();
    let mut requirements = project.requirements.clone();
    requirements.items.get_mut(&motor.id).unwrap().parameters.get_mut("rated_current").unwrap().value =
        Some(current(2.6));
    project.apply(Command::SetRequirements(requirements)).unwrap();
    ecad_project::save(&project, &root).unwrap();

    let (_, snapshot) = lifecycle::load_baseline(&root, &baseline).unwrap();
    assert_eq!(snapshot, before);
    let impact = change::compare(&snapshot, &project, &Quiet).unwrap();
    assert_eq!(impact.requirements.len(), 1);
    assert!(impact.safety_indirect.iter().any(|message| message.contains(&relay.id.0.to_string())));
    assert!(impact.devices.is_empty() && impact.terminals.is_empty() && impact.wires.is_empty());
    let report = report::change_report(&snapshot, &project, &Default::default(), &Quiet).unwrap();
    assert!(!report.is_empty());
    assert!(report.text().contains("Equipment requirements"));
    assert!(report.csv().contains("equipment requirements,changed"));
    assert!(ecad_rules::release::validate(&project).blocking.iter().any(|b| b.rule == "requirement-input"));

    let listed =
        registry::query(&project, "list_requirements", &json!({ "section": "=CTRL", "after": motor.id })).unwrap();
    assert_eq!(listed["requirements"][0]["requirement"]["id"], json!(relay.id));
    assert_eq!(listed["requirements"].as_array().unwrap().len(), 1);
    assert!(listed["next"].is_null());

    let exported = dir.path().join("requirements.zip");
    archive::archive(&root, &exported).unwrap();
    let restored = dir.path().join("restored");
    archive::restore(&exported, &restored).unwrap();
    assert_eq!(ecad_project::load(&restored).unwrap(), project);
    assert_eq!(lifecycle::load_baseline(&restored, &baseline).unwrap().1, before);
}

#[test]
fn independently_added_requirements_merge_by_id() {
    let mut base = Project::new("Requirements");
    let section = SectionId::new();
    base.apply(Command::AddSection(ecad_model::structure::Section::new(section, "CTRL", None))).unwrap();
    let add = |id, description| {
        let mut project = base.clone();
        let requirement = requirement(id, section, RequirementKind::Generic, description);
        let mut requirements = project.requirements.clone();
        requirements.items.insert(requirement.id, requirement);
        project.apply(Command::SetRequirements(requirements)).unwrap();
        project
    };
    let (merged, conflicts) = lifecycle::merge3(&base, &add(1, "First"), &add(2, "Second")).unwrap();
    assert!(conflicts.is_empty());
    assert_eq!(merged.requirements.items.len(), 2);
}

fn quantity(value: f64, unit: &str) -> serde_json::Value {
    json!({ "value": {"type": "quantity", "value": value, "unit": unit} })
}

fn count(value: u32) -> serde_json::Value {
    json!({ "value": {"type": "count", "value": value} })
}

fn text(text: &str) -> serde_json::Value {
    json!({ "value": {"type": "text", "text": text} })
}

fn flag(value: bool) -> serde_json::Value {
    json!({ "value": {"type": "boolean", "value": value} })
}

fn apply_operation(
    project: &mut Project,
    ctx: &ecad_editor::library::Context,
    name: &str,
    args: serde_json::Value,
) -> Command {
    let commands = registry::lower_with(ctx, project, name, &args).unwrap().commands;
    project.apply(Command::Batch(commands)).unwrap()
}

fn spec(name: &str, value: &ParameterValue) -> ecad_model::product::Spec {
    use ecad_model::product::{Spec, SpecValue};
    let value = match value {
        ParameterValue::Quantity { value, unit } => SpecValue::Quantity { value: *value, unit: unit.clone() },
        ParameterValue::Count { value } => SpecValue::Quantity { value: f64::from(*value), unit: "1".into() },
        ParameterValue::Boolean { value } => SpecValue::Text { text: value.to_string() },
        ParameterValue::Text { text } => SpecValue::Text { text: text.clone() },
    };
    Spec { name: name.into(), raw: String::new(), unknown: false, value: Some(value) }
}

#[test]
fn conveyor_equipment_selects_rechecks_and_reselects_without_rewiring() {
    use ecad_model::product::{FunctionKind, ProductFunction, Relation, RelationKind};
    let dir = tempfile::tempdir().unwrap();
    let mut project = ecad_model::conveyor::conveyor().unwrap();
    let person = Actor::Person { user: "engineer".into() };
    let ctx = ecad_editor::library::Context::load(dir.path(), &project, &person);
    let r4 = RequirementId::from_u128(4);
    let r5 = RequirementId::from_u128(5);
    let sensor = json!({
        "sensing_method": text("photoelectric"), "output_type": text("PNP"), "contact": text("NO"),
        "supply_voltage": quantity(24.0, "V"), "supply_current_type": text("DC"), "connector": text("M12")
    });
    let pb = |color: &str, contact: &str| json!({"role": text("pushbutton"), "color": text(color), "contact": text(contact)});
    let lamp = |color: &str| {
        json!({
            "role": text("indicator"), "color": text(color), "supply_voltage": quantity(24.0, "V"),
            "supply_current_type": text("DC")
        })
    };
    let engineering = [
        (
            1,
            "-Q0",
            "protectionDevice",
            json!({
                "role": text("main_switch"), "line_voltage": quantity(400.0, "V"), "phase_voltage": quantity(230.0, "V"),
                "frequency": quantity(50.0, "Hz"), "phases": count(3), "current_type": text("AC"), "neutral": flag(true),
                "protective_earth": flag(true), "lockable": flag(true), "rated_current": quantity(16.0, "A")
            }),
        ),
        (
            2,
            "-T1",
            "powerSupply",
            json!({
                "input_voltage": quantity(230.0, "V"), "input_current_type": text("AC"),
                "output_voltage": quantity(24.0, "V"), "output_current_type": text("DC"),
                "output_current": quantity(5.0, "A"), "input_protected": flag(true), "output_protected": flag(true)
            }),
        ),
        (
            3,
            "-A1",
            "plc",
            json!({
                "supply_voltage": quantity(24.0, "V"), "supply_current_type": text("DC"),
                "digital_inputs": count(8), "digital_outputs": count(6), "reserved_inputs": count(4), "reserved_outputs": count(2)
            }),
        ),
        (
            4,
            "-M1",
            "motor",
            json!({
                "power": quantity(0.55, "kW"), "rated_voltage": quantity(400.0, "V"), "current_type": text("AC"), "phases": count(3),
                "rated_current": quantity(1.5, "A"), "poles": count(4), "reversing": flag(true), "starting": text("direct_on_line")
            }),
        ),
        (
            5,
            "-Q1",
            "protectionDevice",
            json!({
                "motor_current": {"derived_from": {"requirement": r4, "parameter": "rated_current"}},
                "auxiliary_contact": flag(true)
            }),
        ),
        (6, "-B1", "sensor", sensor.clone()),
        (7, "-B2", "sensor", sensor),
        (81, "-S1", "operatorDevice", pb("green", "NO")),
        (82, "-S2", "operatorDevice", pb("red", "NC")),
        (83, "-S3", "operatorDevice", pb("black", "NO")),
        (91, "-H1", "operatorDevice", lamp("green")),
        (92, "-H2", "operatorDevice", lamp("red")),
        (101, "-S0", "safetyEquipment", json!({"role": text("emergency_stop"), "nc_contacts": count(2)})),
        (
            102,
            "-K3",
            "safetyEquipment",
            json!({"role": text("safety_relay"), "input_channels": count(2),
                "contactor_outputs": count(2), "supply_voltage": quantity(24.0, "V"), "supply_current_type": text("DC")
            }),
        ),
    ];
    let mut verify = Vec::new();
    for (number, tag, kind, params) in engineering {
        let device = project.device_by_tag(tag).unwrap().clone();
        let id = RequirementId::from_u128(number);
        let mut record = json!({
            "id": id, "kind": kind, "section": device.section.unwrap(), "location": device.location.unwrap(),
            "description": tag, "quantity": 1, "parameters": params,
        });
        if number == 1 {
            record["location"] = json!(project.location_by_designation("+CAB").unwrap());
        }
        apply_operation(&mut project, &ctx, "put_requirement", json!({"record": record}));
        apply_operation(&mut project, &ctx, "link_requirement", json!({"device": tag, "requirement": id}));
        let primary = device.parts[0].product;
        let mut product = project.parts[&primary].clone();
        let requirement = &project.requirements.items[&id];
        product.specs = requirement
            .parameters
            .iter()
            .filter_map(|(name, param)| {
                if matches!(name.as_str(), "reserved_inputs" | "reserved_outputs") {
                    return None;
                }
                param.value.as_ref().map(|value| spec(name, value))
            })
            .collect();
        if number == 3 {
            product.specs.retain(|entry| !matches!(entry.name.as_str(), "digital_inputs" | "digital_outputs"));
            product.specs.push(spec("digital_inputs", &ParameterValue::Count { value: 13 }));
            product.specs.push(spec("digital_outputs", &ParameterValue::Count { value: 8 }));
            apply_operation(
                &mut project,
                &ctx,
                "reserve_requirement_io",
                json!({"device": tag, "digital_inputs": 4, "digital_outputs": 2}),
            );
        }
        if number == 5 {
            for (key, value) in [("trip_min", 1.1), ("trip_max", 1.6)] {
                product.specs.push(spec(key, &ParameterValue::Quantity { value, unit: "A".into() }));
            }
            verify.push((id, "motor_current".to_owned()));
        } else if kind == "safetyEquipment" {
            product.safety = true;
            verify.extend(project.requirements.items[&id].parameters.keys().map(|key| (id, key.clone())));
        }
        let terminals: std::collections::BTreeSet<_> = project
            .terminals
            .values()
            .filter(|terminal| terminal.device == device.id)
            .map(|terminal| terminal.designation.clone())
            .collect();
        product.functions = vec![ProductFunction {
            kind: FunctionKind::Other,
            terminals: terminals.into_iter().collect(),
            symbol: None,
            description: String::new(),
        }];
        project.apply(Command::UpdatePart(product.clone())).unwrap();
        apply_operation(
            &mut project,
            &ctx,
            "replace_product",
            json!({"device": tag, "product": product.number, "from": product.number}),
        );
        if kind == "safetyEquipment" {
            apply_operation(&mut project, &ctx, "verify_product", json!({"product": product.number, "fields": "all"}));
        }
    }

    ecad_project::save(&project, dir.path()).unwrap();
    let assistant = Actor::Assistant { client: "test".into(), client_version: "1".into(), session: "m11".into() };
    let committed = ecad_project::state::committed(dir.path()).unwrap();
    let refusal = change::prepare(
        &project,
        committed.clone(),
        assistant.clone(),
        "",
        "",
        vec![change::OpCall {
            op: "verify_requirement".into(),
            args: json!({"requirement": r5, "parameter": "motor_current"}),
        }],
    )
    .unwrap_err();
    assert!(refusal.contains("only a person"));
    let safety_edit = change::prepare(
        &project,
        committed.clone(),
        assistant.clone(),
        "",
        "",
        vec![change::OpCall { op: "link_requirement".into(), args: json!({"device": "-K3"}) }],
    )
    .unwrap();
    let safety_impact = change::preview(&project, &safety_edit, &Quiet).unwrap();
    assert!(change::check_confirmations(&safety_edit, &safety_impact, Default::default()).is_err());
    let refusal = change::prepare(
        &project,
        committed.clone(),
        assistant.clone(),
        "",
        "",
        vec![
            change::OpCall { op: "link_requirement".into(), args: json!({"device": "-K3"}) },
            change::OpCall {
                op: "remove_requirement".into(),
                args: json!({"requirement": RequirementId::from_u128(102)}),
            },
        ],
    )
    .unwrap_err();
    assert!(refusal.contains("safety"), "{refusal}");
    let pending = change::prepare(
        &project,
        committed,
        assistant,
        "",
        "",
        vec![change::OpCall {
            op: "reserve_requirement_io".into(),
            args: json!({"device": "-A1", "digital_inputs": 3, "digital_outputs": 2}),
        }],
    )
    .unwrap();
    let impact = change::preview(&project, &pending, &Quiet).unwrap();
    assert!(impact.checks.new_errors.iter().any(|message| message.contains("4 DI reservations required")));

    let mut session = ecad_editor::session::Session::open(dir.path()).unwrap();
    for (id, key) in verify {
        session.handle(ecad_editor::session::UiEvent::Product {
            op: "verify_requirement".into(),
            args: json!({"requirement": id, "parameter": key}),
        });
        let frame = session.frame(None, [0; 3]);
        assert!(frame.product_change.is_some(), "{}", frame.status);
        session.handle(ecad_editor::session::UiEvent::ConfirmProductChange { confirm_safety: true });
    }
    session.save();
    project = ecad_project::load(dir.path()).unwrap();
    let released = ecad_rules::release::validate(&project);
    assert!(released.releasable(), "{}", released.summary());

    let protector = &project.requirements.items[&r5];
    let proposal = change::prepare(
        &project,
        ecad_project::state::committed(dir.path()).unwrap(),
        Actor::Assistant { client: "test".into(), client_version: "1".into(), session: "m11".into() },
        "",
        "",
        vec![change::OpCall {
            op: "put_requirement".into(),
            args: json!({"record": {
                "id": r5, "kind": "protectionDevice", "section": protector.section,
                "quantity": protector.quantity, "parameters": {
                    "motor_current": {"derived_from": {"requirement": r4, "parameter": "rated_current"},
                        "etim_feature": "EF-rated-current"},
                    "auxiliary_contact": flag(true)
                }
            }}),
        }],
    )
    .unwrap();
    let review = change::preview(&project, &proposal, &Quiet).unwrap();
    assert!(review.checks.new_errors.is_empty());
    assert!(review.checks.new.iter().any(|message| message.contains("needs current person verification")));

    let plc = project.device_by_tag("-A1").unwrap().id;
    let mut next_channel = project
        .terminals
        .values()
        .find(|t| {
            t.device == plc && t.channel.as_ref().is_some_and(|channel| channel.kind == ecad_model::IoKind::DigitalIn)
        })
        .unwrap()
        .clone();
    next_channel.id = ecad_model::TerminalId(ecad_model::DeviceId::new().0);
    next_channel.group = ecad_model::connectivity::GroupId(ecad_model::DeviceId::new().0);
    next_channel.designation = "25".into();
    next_channel.channel.as_mut().unwrap().address.clear();
    next_channel.channel.as_mut().unwrap().symbol.clear();
    assert!(project.apply(Command::AddTerminal(next_channel)).unwrap_err().to_string().contains("no unreserved DI"));

    let before = project.clone();
    let mut motor = project.requirements.items[&r4].clone();
    motor.parameters.get_mut("power").unwrap().value = Some(ParameterValue::Quantity { value: 1.1, unit: "kW".into() });
    motor.parameters.get_mut("rated_current").unwrap().value =
        Some(ParameterValue::Quantity { value: 2.6, unit: "A".into() });
    project.apply(Command::PutRequirement(motor)).unwrap();
    let old =
        registry::query(&project, "preview_replacement", &json!({"device": "-Q1", "product": "EX-MPCB-1.6"})).unwrap();
    assert_eq!(old["compatible"], false);
    assert!(old["issues"].to_string().contains("motor_current"));
    let blocked = ecad_rules::release::validate(&project);
    assert!(
        blocked
            .blocking
            .iter()
            .any(|blocker| blocker.rule == "requirement-selection" && blocker.message.contains("motor_current"))
    );
    assert!(
        blocked
            .blocking
            .iter()
            .any(|blocker| blocker.rule == "requirement-verification" && blocker.message.contains("motor_current"))
    );

    let mut candidates = Vec::new();
    for tag in ["-M1", "-Q1"] {
        let device = project.device_by_tag(tag).unwrap();
        let mut part = project.parts[&device.parts[0].product].clone();
        let previous = part.id;
        part.id = ecad_model::ProductId::new();
        part.number = format!("{}-RESELECTED", part.number);
        part.relations.push(Relation { kind: RelationKind::Replaces, product: previous });
        for entry in &mut part.specs {
            let new = match entry.name.as_str() {
                "power" => Some((1.1, "kW")),
                "rated_current" => Some((2.6, "A")),
                "trip_min" => Some((2.0, "A")),
                "trip_max" => Some((3.0, "A")),
                _ => None,
            };
            if let Some((value, unit)) = new {
                *entry = spec(&entry.name, &ParameterValue::Quantity { value, unit: unit.into() });
            }
        }
        candidates.push((tag, part.number.clone()));
        project.apply(Command::AddPart(part)).unwrap();
    }
    for (tag, number) in candidates {
        let preview =
            registry::query(&project, "preview_replacement", &json!({"device": tag, "product": number})).unwrap();
        assert_eq!(preview["compatible"], true, "{preview}");
        let snapshot = project.clone();
        let undo = apply_operation(&mut project, &ctx, "replace_product", json!({"device": tag, "product": number}));
        let selected = project.clone();
        project.apply(undo).unwrap();
        assert_eq!(project, snapshot);
        project = selected;
    }
    apply_operation(&mut project, &ctx, "verify_requirement", json!({"requirement": r5, "parameter": "motor_current"}));
    let released = ecad_rules::release::validate(&project);
    assert!(released.releasable(), "{}", released.summary());
    assert_eq!(project.functions, before.functions);
    assert_eq!(project.connections, before.connections);
    assert_eq!(project.terminals, before.terminals);
    assert_eq!(project.panel_items, before.panel_items);
    for (id, device) in &before.devices {
        let after = project.device(*id).unwrap();
        assert_eq!(device.tag, after.tag);
        assert_eq!(before.full_designation(*id), project.full_designation(*id));
    }
    let (_, original) = ecad_project::lifecycle::committed_engineering(dir.path()).unwrap();
    ecad_project::save(&project, dir.path()).unwrap();
    let (_, updated) = ecad_project::lifecycle::committed_engineering(dir.path()).unwrap();
    let files = updated.into_iter().collect::<std::collections::BTreeMap<_, _>>();
    for (name, contents) in original {
        if !matches!(name.as_str(), "requirements.json" | "devices.json" | "products.json") {
            assert_eq!(files[&name], contents, "unrelated engineering file {name} changed");
        }
    }
}
