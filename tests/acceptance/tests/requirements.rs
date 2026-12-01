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
    use ecad_model::product::{FunctionKind, ProductFunction};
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

    // Independent synthetic library: values are authored here, not copied from the requirements.
    // Reuse only the existing terminal pattern as this is a compatible mechanical replacement.
    let library_dir = tempfile::tempdir().unwrap();
    let library = ecad_project::library::create(library_dir.path(), "M11 synthetic catalogue", "fixture").unwrap();
    let candidate = |tag: &str, number: &str, specs: Vec<ecad_model::product::Spec>| {
        let device = project.device_by_tag(tag).unwrap();
        let mut part = project.parts[&device.parts[0].product].clone();
        let predecessor = part.id;
        part.id = ecad_model::ProductId::new();
        part.relations.push(ecad_model::product::Relation {
            kind: ecad_model::product::RelationKind::Replaces,
            product: predecessor,
        });
        part.number = number.into();
        part.description = format!("Independent synthetic fixture {number}");
        part.specs = specs;
        part.pin = None;
        part.verified.clear();
        part.provenance.clear();
        part.stamp(&ecad_model::catalogue::entered("fixture engineer", "2026-12-01"));
        part
    };
    let q = |key, value, unit: &str| spec(key, &ParameterValue::Quantity { value, unit: unit.into() });
    let n = |key, value| spec(key, &ParameterValue::Count { value });
    let t = |key, value: &str| spec(key, &ParameterValue::Text { text: value.into() });
    let f = |key, value| spec(key, &ParameterValue::Boolean { value });
    let motor_candidate = candidate(
        "-M1",
        "FIX-MOTOR-1100",
        vec![
            q("power", 1100.0, "W"),
            q("rated_voltage", 400.0, "V"),
            t("current_type", "AC"),
            n("phases", 3),
            q("rated_current", 2.6, "A"),
            n("poles", 4),
            f("reversing", true),
            t("starting", "direct_on_line"),
        ],
    );
    let good = candidate(
        "-Q1",
        "FIX-PROTECTOR-3A",
        vec![q("trip_min", 2.0, "A"), q("trip_max", 3.0, "A"), f("auxiliary_contact", true)],
    );
    let bad = candidate(
        "-Q1",
        "FIX-PROTECTOR-2A",
        vec![q("trip_min", 1.0, "A"), q("trip_max", 2.0, "A"), f("auxiliary_contact", true)],
    );
    ecad_editor::library::commit_products(
        library_dir.path(),
        &library,
        vec![motor_candidate, good, bad],
        vec![],
        "edit",
        "Independent M11 fixtures",
        &person,
    )
    .unwrap();
    project
        .apply(Command::SetLibraries(vec![ecad_model::product::LibraryRef {
            id: library.id(),
            name: library.manifest.name.clone(),
            path: library_dir.path().to_str().unwrap().into(),
        }]))
        .unwrap();
    ecad_project::save(&project, dir.path()).unwrap();
    let before = project.clone();
    let (_, original) = ecad_project::lifecycle::committed_engineering(dir.path()).unwrap();
    let root = dir.path();
    let reviewed = || lifecycle::review_token(root).unwrap();
    let (_, baseline) = lifecycle::release(root, &person, &reviewed(), &Default::default()).unwrap();
    let installed =
        lifecycle::confirm_installation(root, &person, &baseline, None, &reviewed(), "Original motor").unwrap();

    let mut motor = project.requirements.items[&r4].clone();
    motor.parameters.get_mut("power").unwrap().value = Some(ParameterValue::Quantity { value: 1.1, unit: "kW".into() });
    motor.parameters.get_mut("rated_current").unwrap().value =
        Some(ParameterValue::Quantity { value: 2.6, unit: "A".into() });
    let args = json!({"record": editable_record(&motor)});
    let mut session = ecad_editor::session::Session::open(root).unwrap();
    session.handle(ecad_editor::session::UiEvent::Product { op: "put_requirement".into(), args: args.clone() });
    session.handle(ecad_editor::session::UiEvent::ConfirmProductChange { confirm_safety: true });
    let status_before_save = session.frame(None, [0; 3]).status;
    session.save();
    assert_eq!(
        ecad_project::load(root).unwrap(),
        before,
        "edit: {status_before_save}; save: {}",
        session.frame(None, [0; 3]).status
    );
    let mut attempted = before.clone();
    attempted.apply(Command::PutRequirement(motor.clone())).unwrap();
    assert!(matches!(ecad_project::save(&attempted, root), Err(ecad_project::ProjectError::PackageRequired(_))));
    lifecycle::open_package(root, &person, "Motor upgrade", "Fixture retrofit").unwrap();

    // A genuine CLI proposal receives desktop approval, then becomes stale after the motor edit.
    let mut stale_record = before.requirements.items[&r4].clone();
    stale_record.description = "Pending stale description".into();
    let cli = Actor::cli(&[]);
    let stale = change::prepare(
        &before,
        ecad_project::state::committed(root).unwrap(),
        cli.clone(),
        "stale requirement edit",
        "",
        vec![change::OpCall { op: "put_requirement".into(), args: json!({"record":editable_record(&stale_record)}) }],
    )
    .unwrap();
    change::save_proposal(root, &stale).unwrap();
    let mut session = ecad_editor::session::Session::open(root).unwrap();
    session.handle(ecad_editor::session::UiEvent::ReviewProposal { id: stale.id.clone() });
    session.handle(ecad_editor::session::UiEvent::ApproveForCli { confirm_safety: true, confirm_global: false });
    assert!(
        session.frame(None, [0; 3]).status.contains("Approved for the CLI"),
        "{}",
        session.frame(None, [0; 3]).status
    );
    session.handle(ecad_editor::session::UiEvent::Product { op: "put_requirement".into(), args });
    session.handle(ecad_editor::session::UiEvent::ConfirmProductChange { confirm_safety: true });
    session.save();
    assert!(session.frame(None, [0; 3]).status.starts_with("Saved"), "{}", session.frame(None, [0; 3]).status);
    project = ecad_project::load(root).unwrap();
    assert_ne!(before.requirements, project.requirements);
    assert!(change::apply_approved(root, &stale.id, &stale.base, cli).is_err());
    assert_eq!(ecad_project::load(root).unwrap(), project);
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
    let (_, report) = lifecycle::package_report(root, &Quiet).unwrap();
    lifecycle::approve_package(root, &person, &reviewed(), &report.impact.digest).unwrap();
    let blocked = lifecycle::release(root, &person, &reviewed(), &Default::default()).unwrap_err();
    assert!(blocked.contains("requirement-selection") && blocked.contains("requirement-verification"), "{blocked}");

    // Real MCP proposal preparation cannot apply or verify. A bad library candidate is
    // incompatible; good candidates are taken from the library and confirmed in the app.
    let mut server = mcp_open(root);
    let bad = mcp_call(&mut server, "preview_replacement", json!({"device":"-Q1","product":"FIX-PROTECTOR-2A"}));
    assert_eq!(bad["result"]["structuredContent"]["compatible"], false, "{bad}");
    let refused = mcp_call(
        &mut server,
        "prepare_change",
        json!({"operations":[{"op":"verify_requirement","args":{"requirement":r5,"parameter":"motor_current"}}]}),
    );
    assert_eq!(refused["result"]["isError"], true, "{refused}");
    let refused =
        mcp_call(&mut server, "prepare_replace_product", json!({"device":"-Q1","product":"FIX-PROTECTOR-2A"}));
    assert_eq!(refused["result"]["isError"], true, "{refused}");
    for (tag, number) in [("-M1", "FIX-MOTOR-1100"), ("-Q1", "FIX-PROTECTOR-3A")] {
        let mut server = mcp_open(root);
        let preview = mcp_call(&mut server, "preview_replacement", json!({"device":tag,"product":number}));
        assert_eq!(preview["result"]["structuredContent"]["compatible"], true, "{preview}");
        let snapshot = ecad_project::load(root).unwrap();
        let proposal = mcp_call(&mut server, "prepare_replace_product", json!({"device":tag,"product":number}));
        assert_eq!(proposal["result"]["isError"], false, "{proposal}");
        let id = proposal["result"]["structuredContent"]["proposal"].as_str().unwrap();
        assert_eq!(ecad_project::load(root).unwrap(), snapshot);
        let mut session = ecad_editor::session::Session::open(root).unwrap();
        session.handle(ecad_editor::session::UiEvent::ReviewProposal { id: id.into() });
        session.handle(ecad_editor::session::UiEvent::ApproveProposal { confirm_safety: true, confirm_global: false });
        assert!(session.frame(None, [0; 3]).review.is_none(), "{}", session.frame(None, [0; 3]).status);
        let selected = ecad_project::load(root).unwrap();
        assert_ne!(selected, snapshot);
        // Keep the original one-step undo evidence on the actual editor path.
        session.handle(ecad_editor::session::UiEvent::Key { key: ecad_editor::KeyName::Undo });
        session.save();
        assert_eq!(ecad_project::load(root).unwrap(), snapshot);
        session.handle(ecad_editor::session::UiEvent::Key { key: ecad_editor::KeyName::Redo });
        session.save();
        assert_eq!(ecad_project::load(root).unwrap(), selected);
    }
    let mut session = ecad_editor::session::Session::open(root).unwrap();
    session.handle(ecad_editor::session::UiEvent::Product {
        op: "verify_requirement".into(),
        args: json!({"requirement":r5,"parameter":"motor_current"}),
    });
    session.handle(ecad_editor::session::UiEvent::ConfirmProductChange { confirm_safety: true });
    session.save();
    project = ecad_project::load(root).unwrap();
    assert_eq!(lifecycle::load_baseline(root, &installed.reference).unwrap().1, before);
    assert_eq!(
        ecad_project::lifecycle::open_package(root).unwrap().unwrap().status,
        ecad_project::lifecycle::PackageStatus::Proposed
    );
    let (_, report) = lifecycle::package_report(root, &Quiet).unwrap();
    lifecycle::approve_package(root, &person, &reviewed(), &report.impact.digest).unwrap();
    lifecycle::release(root, &person, &reviewed(), &Default::default()).unwrap();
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
    let (_, updated) = ecad_project::lifecycle::committed_engineering(dir.path()).unwrap();
    let files = updated.into_iter().collect::<std::collections::BTreeMap<_, _>>();
    for (name, contents) in original {
        if !matches!(name.as_str(), "requirements.json" | "devices.json" | "products.json") {
            assert_eq!(files[&name], contents, "unrelated engineering file {name} changed");
        }
    }
}

#[test]
fn f01_requirements_use_the_effective_verification_policy() {
    use ecad_model::product::{Origin, Provenance, VerificationPolicy};
    let root = tempfile::tempdir().unwrap();
    let mut p = Project::new("Verification policy");
    let section = SectionId::new();
    p.apply(Command::AddSection(ecad_model::structure::Section::new(section, "CTRL", None))).unwrap();
    let id = RequirementId::from_u128(111);
    let mut record = requirement(111, section, RequirementKind::Generic, "Equipment");
    record
        .parameters
        .insert("voltage".into(), parameter(Some(ParameterValue::Quantity { value: 24.0, unit: "V".into() }), None));
    p.apply(Command::PutRequirement(record)).unwrap();
    let reference = ParameterRef { requirement: id, parameter: "voltage".into() };
    let required =
        |p: &Project| ecad_rules::release::validate(p).blocking.iter().any(|b| b.rule == "requirement-verification");
    for origin in [None, Some(Origin::Entered), Some(Origin::Suggested), Some(Origin::Imported), Some(Origin::Derived)]
    {
        let mut r = p.requirements.items[&id].clone();
        r.parameters.get_mut("voltage").unwrap().provenance =
            origin.map(|o| Provenance::new(o, "fixture", "", "today"));
        p.apply(Command::PutRequirement(r)).unwrap();
        for policy in [
            VerificationPolicy { entered: false, suggested: false, imported: false },
            VerificationPolicy { entered: true, suggested: false, imported: false },
            VerificationPolicy::default(),
            VerificationPolicy { entered: true, suggested: true, imported: true },
        ] {
            p.verification = policy;
            let expected = match origin {
                Some(Origin::Suggested) => policy.suggested,
                Some(Origin::Imported) => policy.imported,
                Some(Origin::Derived) => true,
                _ => policy.entered,
            };
            assert_eq!(required(&p), expected, "{origin:?}, {policy:?}");
        }
    }
    let ctx = ecad_editor::library::Context::load(root.path(), &p, &Actor::person());
    apply_operation(&mut p, &ctx, "verify_requirement", json!({"requirement":id,"parameter":"voltage"}));
    assert!(p.requirements.verification_matches(&reference).unwrap());
    assert!(!required(&p));
    let mut r = p.requirements.items[&id].clone();
    r.parameters.get_mut("voltage").unwrap().value = Some(ParameterValue::Quantity { value: 48.0, unit: "V".into() });
    p.apply(Command::PutRequirement(r)).unwrap();
    assert!(required(&p));
    assert!(!p.requirements.verification_matches(&reference).unwrap());
    p.verification = VerificationPolicy { entered: false, suggested: false, imported: false };
    let mut r = p.requirements.items[&id].clone();
    r.parameters.get_mut("voltage").unwrap().provenance = None;
    r.kind = RequirementKind::SafetyEquipment;
    p.apply(Command::PutRequirement(r)).unwrap();
    assert!(required(&p), "safety verification is not optional");
}

#[test]
fn f02_isolated_upstream_device_links_and_product_edits_need_safety_review() {
    use ecad_model::{Device, DeviceId, Part, PartRef};
    let dir = tempfile::tempdir().unwrap();
    let mut p = ecad_model::sample::start_circuit().unwrap();
    let section = SectionId::new();
    p.apply(Command::AddSection(ecad_model::structure::Section::new(section, "CTRL", None))).unwrap();
    let upstream = RequirementId::from_u128(121);
    let mut a = requirement(121, section, RequirementKind::Generic, "Upstream");
    a.parameters
        .insert("voltage".into(), parameter(Some(ParameterValue::Quantity { value: 24.0, unit: "V".into() }), None));
    let mut b = requirement(122, section, RequirementKind::SafetyEquipment, "Safety relay");
    b.parameters.insert(
        "supply_voltage".into(),
        parameter(None, Some(ParameterRef { requirement: upstream, parameter: "voltage".into() })),
    );
    p.apply(Command::PutRequirement(a)).unwrap();
    p.apply(Command::PutRequirement(b)).unwrap();
    let device = DeviceId::new();
    let unrelated = DeviceId::new();
    p.apply(Command::AddDevice(Device::new(device, "-T1", "Upstream supply"))).unwrap();
    p.apply(Command::AddDevice(Device::new(unrelated, "-T2", "Unrelated"))).unwrap();
    p.automation.allowed.insert(ecad_model::policy::AutomationClass::Edit);
    ecad_project::save(&p, dir.path()).unwrap();
    let assistant = Actor::Assistant { client: "test".into(), client_version: "1".into(), session: "f02".into() };
    let cli = Actor::cli(&[]);
    let check = |p: &Project, args: serde_json::Value| {
        let cs = change::prepare(
            p,
            ecad_project::state::committed(dir.path()).unwrap(),
            assistant.clone(),
            "",
            "",
            vec![change::OpCall { op: "link_requirement".into(), args }],
        )
        .unwrap();
        let impact = change::preview(p, &cs, &Quiet).unwrap();
        assert!(
            impact.safety_indirect.iter().any(|line| line.contains("linked to a safety requirement input")),
            "{impact:?}"
        );
        assert!(change::check_confirmations(&cs, &impact, Default::default()).is_err());
    };
    check(&p, json!({"device":"-T1","requirement":upstream}));
    let mut server = mcp_open(dir.path());
    let proposal = mcp_call(&mut server, "prepare_link_requirement", json!({"device":"-T1","requirement":upstream}));
    assert_eq!(proposal["result"]["isError"], false, "{proposal}");
    assert!(
        proposal["result"]["structuredContent"]["impact"]["safety_indirect"]
            .to_string()
            .contains("linked to a safety requirement input"),
        "{proposal}"
    );
    assert_eq!(ecad_project::load(dir.path()).unwrap(), p);

    assert!(
        change::automate(
            dir.path(),
            "link_requirement",
            &json!({"device":"-T1","requirement":upstream}),
            true,
            cli.clone()
        )
        .unwrap_err()
        .contains("safety")
    );
    assert_eq!(ecad_project::load(dir.path()).unwrap(), p);
    let mut session = ecad_editor::session::Session::open(dir.path()).unwrap();
    session.handle(ecad_editor::session::UiEvent::Product {
        op: "link_requirement".into(),
        args: json!({"device":"-T1","requirement":upstream}),
    });
    assert!(session.frame(None, [0; 3]).product_change.is_some());
    session.handle(ecad_editor::session::UiEvent::ConfirmProductChange { confirm_safety: false });
    assert!(session.frame(None, [0; 3]).product_change.is_some());
    assert!(!session.frame(None, [0; 3]).dirty);
    session.handle(ecad_editor::session::UiEvent::ConfirmProductChange { confirm_safety: true });
    session.save();
    p = ecad_project::load(dir.path()).unwrap();
    assert_eq!(p.requirements.device_links.get(&device), Some(&upstream));
    assert!(!p.is_safety_related(device), "indirect impact is not a direct classification");
    check(&p, json!({"device":"-T1"}));
    assert!(
        change::automate(dir.path(), "link_requirement", &json!({"device":"-T1"}), true, cli)
            .unwrap_err()
            .contains("safety")
    );
    let mut part = Part::new("UPSTREAM");
    p.apply(Command::AddPart(part.clone())).unwrap();
    p.apply(Command::SetDeviceParts { id: device, parts: vec![PartRef::to(part.id, 1)] }).unwrap();
    let mut after = p.clone();
    part.description = "Revised supply".into();
    after.apply(Command::UpdatePart(part)).unwrap();
    assert!(
        change::compare(&p, &after, &Quiet)
            .unwrap()
            .safety_indirect
            .iter()
            .any(|s| s.contains("linked to a safety requirement input"))
    );
    let mut after = p.clone();
    apply_operation(
        &mut after,
        &ecad_editor::library::Context::load(dir.path(), &p, &Actor::person()),
        "edit_device",
        json!({"tag": unrelated.0.to_string(), "description":"Unrelated change"}),
    );
    assert!(!change::compare(&p, &after, &Quiet).unwrap().safety());
}

#[test]
fn f03_invalid_motor_counts_and_configuration_cannot_match_catalogue() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = ecad_model::conveyor::conveyor().unwrap();
    let device = p.device_by_tag("-M1").unwrap().clone();
    let id = RequirementId::from_u128(131);
    let ctx = ecad_editor::library::Context::load(dir.path(), &p, &Actor::person());
    let record = json!({"id":id,"kind":"motor","section":device.section.unwrap(),"quantity":1,"parameters":{
        "power":quantity(0.55,"kW"),"rated_voltage":quantity(400.0,"V"),"current_type":text("AC"),
        "phases":count(3),"rated_current":quantity(1.5,"A"),"poles":count(4),"reversing":flag(true),"starting":text("direct_on_line")
    }});
    apply_operation(&mut p, &ctx, "put_requirement", json!({"record":record}));
    apply_operation(&mut p, &ctx, "link_requirement", json!({"device":"-M1","requirement":id}));
    let valid = p.requirements.items[&id].clone();
    let product = device.parts[0].product;
    for (key, value, expected) in [
        ("phases", ParameterValue::Count { value: 0 }, "phases"),
        ("poles", ParameterValue::Count { value: 0 }, "poles"),
        ("poles", ParameterValue::Count { value: 3 }, "poles"),
        ("current_type", ParameterValue::Text { text: "DC".into() }, "DC motor"),
    ] {
        let mut r = valid.clone();
        r.parameters.get_mut(key).unwrap().value = Some(value);
        p.apply(Command::PutRequirement(r.clone())).unwrap();
        let mut part = p.parts[&product].clone();
        part.specs = r.parameters.iter().map(|(key, p)| spec(key, p.value.as_ref().unwrap())).collect();
        p.apply(Command::UpdatePart(part)).unwrap();
        assert!(p.requirement_product_issues(device.id, product).iter().any(|s| s.contains(expected)));
    }
    p.apply(Command::PutRequirement(valid.clone())).unwrap();
    assert!(p.requirement_input_issues(&valid).is_empty());
}

fn editable_record(requirement: &Requirement) -> serde_json::Value {
    let mut record = requirement.clone();
    for parameter in record.parameters.values_mut() {
        parameter.provenance = None;
        parameter.verification = None;
    }
    json!(record)
}

fn mcp_open(root: &std::path::Path) -> ecad_mcp::Server {
    let mut server = ecad_mcp::Server::open(root).unwrap();
    let init = server
        .handle(&json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}))
        .unwrap();
    assert!(init["result"].is_object(), "{init}");
    assert!(server.handle(&json!({"jsonrpc":"2.0","method":"notifications/initialized"})).is_none());
    server
}

fn mcp_call(server: &mut ecad_mcp::Server, name: &str, args: serde_json::Value) -> serde_json::Value {
    server
        .handle(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}}))
        .unwrap()
}
