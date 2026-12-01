//! S1 acceptance: baselines, engineering states, modification packages, change impact,
//! archive and restore, on the conveyor (ROADMAP S1 criteria, the retrofit scenario's states).
//!
//! Every engineering change goes through the registry's operations as a person's edits in the
//! app would (`edit`), so the modification-package gate, the approval invalidation and the
//! stability guarantees are exercised on the one commit path every interface uses. Lifecycle
//! transitions go through `ecad_editor::lifecycle` with the actor trusted code assigns.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test-only file

use ecad_editor::change::{Actor, ChangeRecord, OpCall, RecordKind};
use ecad_editor::lifecycle::{self, BaselineOptions, Target};
use ecad_editor::registry;
use ecad_model::Project;
use ecad_project::lifecycle::{self as lc, BaselineKind, PackageStatus};
use ecad_project::state::{self, Quiet};
use ecad_project::{ProjectError, Revision};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn person() -> Actor {
    Actor::Person { user: "engineer".into() }
}
fn assistant() -> Actor {
    Actor::Assistant { client: "test-client".into(), client_version: "1".into(), session: "s".into() }
}
fn cli() -> Actor {
    Actor::Cli { user: "ci".into(), host: "h".into(), command: "ecad".into(), version: "0".into() }
}

fn rev(dir: &Path) -> Revision {
    state::committed(dir).unwrap()
}

fn reviewed(dir: &Path) -> lifecycle::ReviewToken {
    lifecycle::review_token(dir).unwrap()
}

/// A person's edits in the app: registry operations applied in order and saved as one commit
/// with an Edits record, through the one commit path (the gate included).
fn edit(dir: &Path, ops: &[(&str, Value)]) -> Result<Vec<Value>, ProjectError> {
    let mut p = ecad_project::load(dir)?;
    let ctx = ecad_editor::library::Context::load(dir, &p, &person());
    let mut results = Vec::new();
    for (name, args) in ops {
        let l = registry::lower_with(&ctx, &p, name, args).unwrap_or_else(|e| panic!("{name}: {e}"));
        p.apply(ecad_model::Command::Batch(l.commands)).unwrap();
        results.push(l.result);
    }
    let mut r = ChangeRecord::new(person(), RecordKind::Edits, "Edits in the app", "applied");
    r.steps = ops.iter().map(|(n, _)| (*n).to_owned()).collect();
    let extras = state::Extras { workflow: vec![r.file()], ..Default::default() };
    ecad_project::save_with(&p, dir, None, extras)?;
    Ok(results)
}

fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let e = e.unwrap();
            let name = e.file_name().to_string_lossy().into_owned();
            if name == ".ecad-lock" {
                continue;
            }
            if e.file_type().unwrap().is_dir() {
                stack.push(e.path());
            } else {
                out.push((e.path().strip_prefix(dir).unwrap().to_owned(), std::fs::read(e.path()).unwrap()));
            }
        }
    }
    out.sort();
    out
}

/// The conveyor, saved, with its safety products verified by a person so the release gate
/// can pass (the conveyor ships them unverified on purpose, M9 F07).
fn releasable_conveyor(dir: &Path) {
    let p = ecad_model::conveyor::conveyor().unwrap();
    ecad_project::save(&p, dir).unwrap();
    edit(
        dir,
        &[
            ("verify_product", json!({ "product": "EX-ES-2NC", "fields": "all" })),
            ("verify_product", json!({ "product": "EX-SR-2CH", "fields": "all" })),
        ],
    )
    .unwrap();
    let p = ecad_project::load(dir).unwrap();
    let gate = ecad_rules::release::validate(&p);
    assert!(gate.releasable(), "{}", gate.summary());
}

/// Release the working project and confirm it installed as is: the first as-built.
fn initial_as_built(dir: &Path) -> (lc::BaselineRef, lc::BaselineRef) {
    let (released, r) = lifecycle::release(dir, &person(), &reviewed(dir), &BaselineOptions::default()).unwrap();
    assert_eq!(released.kind, BaselineKind::Released);
    assert!(lc::latest_as_built(dir).unwrap().is_none(), "release never marks anything installed");
    let installed = lifecycle::confirm_installation(dir, &person(), &r, None, &reviewed(dir), "As built").unwrap();
    (r, installed.reference)
}

fn tags(p: &Project) -> BTreeSet<String> {
    p.devices.values().map(|d| d.tag.clone()).collect()
}

#[test]
fn a_standalone_device_uses_its_class_mapping_and_keeps_engineering_data() {
    use ecad_model::connectivity::GroupId;
    use ecad_model::{
        Command, ConnectionId, Device, DeviceId, Endpoint, NodeEntry, NodeId, NodeKind, Part, PartRef, TerminalEntry,
        TerminalId, Wire,
    };

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut project = Project::new("Standalone lamp");
    let page = ecad_model::Page::new("1", ecad_model::PAGE_STEP);
    let part = Part { class: "pilot light".into(), ..Part::new("EX-INDICATOR") };
    let id = DeviceId::from_u128(42);
    let device = Device { parts: vec![PartRef::to(part.id, 1)], ..Device::new(id, "-H1", "Indicator") };
    let endpoints = [TerminalId(DeviceId::from_u128(43).0), TerminalId(DeviceId::from_u128(44).0)];
    let node = NodeId::new();
    let wire = ConnectionId::new();
    project
        .apply(Command::Batch(vec![
            Command::AddPage(page),
            Command::AddPart(part),
            Command::AddDevice(device),
            Command::AddNode(NodeEntry::new(node, NodeKind::Potential, "L+")),
        ]))
        .unwrap();
    for (endpoint, name) in endpoints.into_iter().zip(["X1", "X2"]) {
        project
            .apply(Command::AddTerminal(TerminalEntry {
                id: endpoint,
                device: id,
                group: GroupId(endpoint.0),
                designation: name.to_owned(),
                point: name.to_owned(),
                channel: None,
                unreconciled: false,
            }))
            .unwrap();
    }
    project
        .apply(Command::AddWire(Wire {
            id: wire,
            from: Endpoint::Node(node),
            to: Endpoint::Terminal(endpoints[0]),
            wire_number: Some("W1".to_owned()),
            spec: Default::default(),
        }))
        .unwrap();
    let original = project.clone();
    let generate = registry::lower(&project, "generate_circuit_schematic", &json!({"device": "-H1"})).unwrap();
    project.apply(Command::Batch(generate.commands)).unwrap();
    assert_eq!(project.terminals, original.terminals);
    assert_eq!(project.netlist(), original.netlist());
    assert_eq!(project.connections[&wire].wire_number.as_deref(), Some("W1"));
    let drawing = project.functions_of(id).next().unwrap();
    assert_eq!(drawing.symbol.0, "iec.lamp");
    assert_eq!(drawing.terminals["X1"], endpoints[0]);
    assert!(project.is_generated_drawing(drawing.id));
    ecad_project::save(&project, root).unwrap();
    let reopened = ecad_project::load(root).unwrap();
    assert_eq!(reopened, project);
    assert!(ecad_model::generation::plan_device_regeneration(&reopened, id).unwrap().commands.is_empty());

    // A standalone node wire has a generated continuation. Its provenance must
    // survive deletion and be valid throughout the reviewed restore operation.
    let mut reopened = reopened;
    let continuation = reopened.connections[&wire].from.function;
    assert!(ecad_model::generation::is_continuation(&reopened.functions[&continuation]));
    let original = reopened.clone();
    reopened.apply(Command::UndrawWire(wire)).unwrap();
    let deleted = reopened.clone();
    ecad_project::save(&reopened, root).unwrap();
    reopened = ecad_project::load(root).unwrap();
    assert_eq!(reopened, deleted);
    let unchanged = ecad_model::generation::plan_device_regeneration(&reopened, id).unwrap();
    assert!(unchanged.commands.is_empty());
    let restored = registry::lower(
        &reopened,
        "edit_schematic_override",
        &json!({"device": "-H1", "kind": "wire", "item": wire.0, "action": "restore"}),
    )
    .unwrap();
    let inverse = reopened.apply(Command::Batch(restored.commands)).unwrap();
    assert_eq!(reopened, original);
    reopened.apply(inverse).unwrap();
    assert_eq!(reopened, deleted);

    // Manual wires incident to a generated drawing must stay manual across
    // regeneration; the planner must not adopt them or their endpoint drawings.
    let mut manual = original;
    let lamp = manual.functions_of(id).next().unwrap().clone();
    let potential = NodeId::new();
    let potential_drawing = ecad_model::FunctionId::new();
    let manual_wire = ConnectionId::new();
    manual
        .apply(Command::Batch(vec![
            Command::AddNode(NodeEntry::new(potential, NodeKind::Potential, "M")),
            Command::Place(ecad_model::Function {
                id: potential_drawing,
                device: DeviceId::NONE,
                node: Some(potential),
                symbol: ecad_model::SymbolId::new("iec.supply"),
                page: lamp.page,
                position: ecad_model::Point::new(120.0, 100.0),
                rotation: ecad_model::Rotation::R0,
                mirrored: false,
                designations: Default::default(),
                terminals: Default::default(),
                properties: Default::default(),
            }),
            Command::AddWire(Wire {
                id: manual_wire,
                from: Endpoint::Terminal(endpoints[1]),
                to: Endpoint::Node(potential),
                wire_number: Some("W2".into()),
                spec: Default::default(),
            }),
            Command::DrawWire {
                id: manual_wire,
                from: ecad_model::ConnectionRef::new(lamp.id, "X2"),
                to: ecad_model::ConnectionRef::new(
                    potential_drawing,
                    &manual.symbols[&ecad_model::SymbolId::new("iec.supply")].connection_points[0].name,
                ),
            },
        ]))
        .unwrap();
    let before = manual.clone();
    let regeneration = ecad_model::generation::plan_device_regeneration(&manual, id).unwrap();
    manual.apply(Command::Batch(regeneration.commands)).unwrap();
    assert_eq!(manual, before);
    assert!(!manual.is_generated_wire(manual_wire));
}

#[path = "lifecycle/retrofit.rs"]
mod retrofit;

#[path = "lifecycle/generated_original.rs"]
mod generated_original;

/// Reconstruct both interruption states from the exact real approval transaction
/// (engineering files, revision manifest, approval and history). This exercises
/// the production recovery path rather than just saving an equivalent project.
fn recover_retrofit(
    before: &[(PathBuf, Vec<u8>)],
    after: &[(PathBuf, Vec<u8>)],
    original: &Project,
    generated: &Project,
) {
    use std::collections::BTreeMap;
    let old: BTreeMap<_, _> = before.iter().map(|(p, b)| (p, b)).collect();
    let new: BTreeMap<_, _> = after.iter().map(|(p, b)| (p, b)).collect();
    // Immutable objects are written before the journal and may remain
    // unreferenced after an interrupted transaction. They are never journal targets.
    let object = |p: &Path| p.starts_with(".ecad/objects");
    let replace: Vec<_> =
        new.iter().filter(|(p, b)| !object(p) && old.get(*p) != Some(*b)).map(|(p, _)| (*p).clone()).collect();
    let delete: Vec<_> = old.keys().filter(|p| !object(p) && !new.contains_key(*p)).map(|p| (*p).clone()).collect();
    let objects: Vec<_> =
        new.iter().filter(|(p, _)| object(p) && !old.contains_key(*p)).map(|(p, b)| (*p, *b)).collect();
    assert!(replace.iter().any(|p| p.starts_with("approvals")));
    assert!(replace.iter().any(|p| p.starts_with("changes")));
    assert!(replace.iter().any(|p| p.starts_with("pages")));
    for publish in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let write = |path: &Path, bytes: &[u8]| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        };
        for (path, bytes) in before {
            write(&root.join(path), bytes);
        }
        for (path, bytes) in &objects {
            write(&root.join(path), bytes);
        }
        for path in &replace {
            let staged = root.join(format!("{}{}", path.to_string_lossy(), ecad_project::store::STAGED));
            write(&staged, new[path]);
        }
        if publish {
            let names =
                |paths: &[PathBuf]| paths.iter().map(|p| p.to_string_lossy().replace('\\', "/")).collect::<Vec<_>>();
            write(
                &root.join(ecad_project::store::JOURNAL),
                &serde_json::to_vec(&json!({"replace":names(&replace),"delete":names(&delete)})).unwrap(),
            );
            // Interrupt after one rename, leaving the rest staged.
            let first = &replace[0];
            let stage = root.join(format!("{}{}", first.to_string_lossy(), ecad_project::store::STAGED));
            if root.join(first).exists() {
                std::fs::remove_file(root.join(first)).unwrap();
            }
            std::fs::rename(stage, root.join(first)).unwrap();
        }
        let recovered = ecad_project::load(root).unwrap();
        assert_eq!(&recovered, if publish { generated } else { original });
        assert!(state::verify(root, &Quiet).unwrap().clean());
        assert!(!ecad_project::store::has_staged(root).unwrap());
        assert!(!root.join(ecad_project::store::JOURNAL).exists());
        let actual = files(root);
        let expected = if publish { after } else { before };

        let actual: BTreeMap<_, _> = actual.iter().map(|(p, b)| (p, state::sha256(b))).collect();
        let mut expected: BTreeMap<_, _> = expected.iter().map(|(p, b)| (p, state::sha256(b))).collect();
        // A crash before post-commit pruning also retains superseded objects.
        expected.extend(old.iter().filter(|(p, _)| object(p)).map(|(p, b)| (*p, state::sha256(b))));
        expected.extend(objects.iter().map(|(p, b)| (*p, state::sha256(b))));
        let differing: Vec<_> =
            actual.keys().chain(expected.keys()).filter(|p| actual.get(*p) != expected.get(*p)).collect();
        assert!(differing.is_empty(), "recovery publish={publish} differing files {differing:?}");
    }
}

#[test]
fn the_generated_retrofit_preserves_installed_equipment_and_manual_refinements() {
    use ecad_editor::session::{KeyName, Session, UiEvent};
    use ecad_model::generation::{device_labels, plan_regeneration};
    use ecad_model::product::{ProductKind, Spec, SpecValue};
    use ecad_model::requirements::{ParameterValue, RequirementId};
    use ecad_model::{Command, Point, ProductId};

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut original = generated_original::build();
    assert_eq!(original.requirements.items.len(), 14);
    for id in [1, 2, 3, 4, 5, 6, 7, 81, 82, 83, 91, 92, 101, 102] {
        assert!(original.requirements.device_links.values().any(|r| *r == RequirementId::from_u128(id)));
    }
    // Install a hand-refined drawing, not only the pristine generated pages.
    let refined_wire = *original.connections.keys().next().unwrap();
    original.apply(Command::SetWireNumber { id: refined_wire, number: Some("W902".into()) }).unwrap();
    ecad_project::save(&original, root).unwrap();
    edit(
        root,
        &[
            ("verify_product", json!({"product":"EX-ES-2NC","fields":"all"})),
            ("verify_product", json!({"product":"EX-SR-2CH","fields":"all"})),
        ],
    )
    .unwrap();
    let mut verification = Session::open(root).unwrap();
    let verify: Vec<_> = verification
        .editor()
        .project()
        .requirements
        .items
        .values()
        .flat_map(|requirement| {
            requirement
                .parameters
                .keys()
                .filter(|key| {
                    requirement.id == RequirementId::from_u128(5) && key.as_str() == "motor_current"
                        || requirement.kind == ecad_model::requirements::RequirementKind::SafetyEquipment
                })
                .map(|key| (requirement.id, key.clone()))
        })
        .collect();
    for (id, key) in verify {
        verification.handle(UiEvent::Product {
            op: "verify_requirement".into(),
            args: json!({"requirement":id,"parameter":key}),
        });
        let frame = verification.frame(None, [0; 3]);
        assert!(frame.product_change.is_some(), "{}", frame.status);
        verification.handle(UiEvent::ConfirmProductChange { confirm_safety: true });
    }
    verification.save();
    let gate = ecad_rules::release::validate(&ecad_project::load(root).unwrap());
    assert!(gate.releasable(), "{}", gate.summary());
    let mut reserved = ecad_project::load(root).unwrap();
    reserved.apply(Command::Reserve(retrofit::reservations())).unwrap();
    ecad_project::save(&reserved, root).unwrap();
    let (release, as_built) = initial_as_built(root);
    let original = ecad_project::load(root).unwrap();
    let (baseline, _) = lc::read_baseline(root, &as_built.id).unwrap();
    assert!(lc::verify_baseline(root, &baseline, false).unwrap().complete());
    let bytes = |page: ecad_model::PageId| std::fs::read(root.join(format!("pages/{}.json", page.0))).unwrap();
    let baseline_pages: Vec<_> = original.pages.keys().map(|id| (*id, bytes(*id))).collect();
    lifecycle::open_package(root, &person(), "Second drive and sensors", "Retrofit").unwrap();
    let before = ecad_project::load(root).unwrap();
    let canonical = |root: &Path| {
        ecad_project::store::project_files(root)
            .unwrap()
            .into_iter()
            .map(|name| {
                let data = std::fs::read(root.join(&name)).unwrap();
                (name, ecad_project::state::sha256(&data))
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let before_bytes = canonical(root);
    let mut project = before.clone();
    let mut ops = Vec::new();
    let section = ecad_model::SectionId::from_u128(0x130);
    retrofit::operation(&mut project, &mut ops, "add_section", json!({"designation":"=CONV2","id":section}));
    let plc_requirement = &project.requirements.items[&RequirementId::from_u128(3)];
    let mut updated = serde_json::to_value(plc_requirement).unwrap();
    // Only the remaining spare counts change; the original hardware stays untouched.
    updated["parameters"]["reserved_inputs"]["value"] = json!({"type":"count","value":2});
    updated["parameters"]["reserved_outputs"]["value"] = json!({"type":"count","value":1});
    for parameter in updated["parameters"].as_object_mut().unwrap().values_mut() {
        let p = parameter.as_object_mut().unwrap();
        p.remove("provenance");
        p.remove("verification");
    }
    retrofit::operation(&mut project, &mut ops, "put_requirement", json!({"record":updated}));
    retrofit::operation(
        &mut project,
        &mut ops,
        "reserve_requirement_io",
        json!({"device":"-A1","digital_inputs":2,"digital_outputs":1}),
    );
    let [drive, first_sensor, second_sensor] = retrofit::equip(&mut project, &mut ops, section);
    let motor = drive.device_id("motor");
    let protector = drive.device_id("protector");
    let motor_requirement = project.requirements.device_links[&motor];
    let protection_requirement = RequirementId::from_u128(112);
    retrofit::operation(
        &mut project,
        &mut ops,
        "put_requirement",
        json!({"record":{
            "id":protection_requirement,"kind":"protectionDevice","section":section,
            "description":"Second conveyor motor protection","quantity":1,
            "parameters":{
                "motor_current":{"derived_from":{"requirement":motor_requirement,"parameter":"rated_current"}},
                "auxiliary_contact":{"value":{"type":"boolean","value":true}}
            }
        }}),
    );
    retrofit::operation(
        &mut project,
        &mut ops,
        "link_requirement",
        json!({
            "device":format!("id:{}",protector.0),"requirement":protection_requirement
        }),
    );
    let select = |project: &mut Project, device, number: &str, specs: &[(&str, f64, &str)]| {
        let old = project.devices[&device].parts[0].product;
        let mut part = project.parts[&old].clone();
        part.id = ProductId::new();
        part.kind = ProductKind::Commercial;
        part.relations
            .push(ecad_model::product::Relation { kind: ecad_model::product::RelationKind::Replaces, product: old });
        part.realises = project.devices[&device].selection.as_ref().and_then(|selection| selection.definition);
        part.manufacturer = "Example".into();
        part.number = number.into();
        part.specs = specs
            .iter()
            .map(|&(name, value, unit)| Spec {
                name: name.into(),
                raw: String::new(),
                unknown: false,
                value: Some(SpecValue::Quantity { value, unit: unit.into() }),
            })
            .collect();
        if let Some(requirement) = project.requirements.device_links.get(&device) {
            for (name, parameter) in &project.requirements.items[requirement].parameters {
                if part.spec(name).is_some() {
                    continue;
                }
                let Some(value) = parameter.value.as_ref() else { continue };
                let value = match value {
                    ParameterValue::Quantity { value, unit } => {
                        SpecValue::Quantity { value: *value, unit: unit.clone() }
                    }
                    ParameterValue::Count { value } => {
                        SpecValue::Quantity { value: f64::from(*value), unit: "1".into() }
                    }
                    ParameterValue::Boolean { value } => SpecValue::Text { text: value.to_string() },
                    ParameterValue::Text { text } => SpecValue::Text { text: text.clone() },
                };
                part.specs.push(Spec { name: name.clone(), raw: String::new(), unknown: false, value: Some(value) });
            }
        }
        let new = part.id;
        project.apply(Command::AddPart(part)).unwrap();
        let plan = project.plan_replacement(device, Some(old), new, &Default::default()).unwrap();
        let commands = project.replacement_commands(&plan, false).unwrap();
        project.apply(Command::Batch(commands)).unwrap();
    };
    retrofit::select(
        &mut project,
        &mut ops,
        motor,
        "EX-MOTOR-055",
        "power=0.55 kW rated_voltage=400 V rated_current=1.5 A current_type=AC phases=3 poles=4 reversing=false starting=direct_on_line",
        0x1600,
    );
    retrofit::select(
        &mut project,
        &mut ops,
        protector,
        "EX-PROTECTOR-16",
        "trip_min=1.1 A trip_max=1.6 A auxiliary_contact=true",
        0x1601,
    );
    retrofit::select(&mut project, &mut ops, drive.device_id("forward"), "EX-CONTACTOR-R", "", 0x1602);
    let sensor_specs = "sensing_method=photoelectric output_type=PNP contact=NO supply_voltage=24 V supply_current_type=DC connector=M12";
    retrofit::select(
        &mut project,
        &mut ops,
        first_sensor.device_id("sensor"),
        "EX-PHOTOELECTRIC-R",
        sensor_specs,
        0x1603,
    );
    retrofit::select(
        &mut project,
        &mut ops,
        second_sensor.device_id("sensor"),
        "EX-PHOTOELECTRIC-R2",
        sensor_specs,
        0x1604,
    );
    let undrawn_netlist = project.netlist();
    ops.push(OpCall { op: "generate_circuit_schematic".into(), args: json!({"section":"=CONV2"}) });
    let proposal =
        ecad_editor::change::prepare(&before, rev(root), person(), "Add conveyor extension", "Reviewed retrofit", ops)
            .unwrap();
    assert_eq!(canonical(root), before_bytes);
    assert!(proposal.notes.is_empty(), "{:?}", proposal.notes);
    let impact = ecad_editor::change::preview(&before, &proposal, &Quiet).unwrap();
    assert!(ecad_editor::change::check_confirmations(&proposal, &impact, Default::default()).is_err());
    ecad_editor::change::save_proposal(root, &proposal).unwrap();
    let pending_files = files(root);
    let mut session = Session::open(root).unwrap();
    session.handle(UiEvent::ReviewProposal { id: proposal.id });
    let frame = session.frame(None, [0; 3]);
    assert!(frame.review.is_some(), "{}", frame.status);
    assert_eq!(session.editor().project(), &before);
    session.handle(UiEvent::ApproveProposal { confirm_safety: true, confirm_global: true });
    let generated = session.editor().project().clone();
    assert_eq!(
        generated.pages_in_order().iter().map(|page| page.name.as_str()).collect::<Vec<_>>(),
        ["1", "2", "3", "4", "5", "5a", "5b", "5c", "L1"]
    );
    for (instance, count) in [(&drive, 13), (&first_sensor, 4), (&second_sensor, 4)] {
        let record = generated.template_instances[&instance.id].generation.as_ref().unwrap();
        assert_eq!(record.wires.len(), count);
    }
    assert_eq!(generated.netlist(), undrawn_netlist);
    assert_eq!(generated.cables.len(), original.cables.len() + 3);
    for address in retrofit::ADDRESSES {
        assert!(original.numbering.reserved.contains_key(&ecad_model::Identifier::Address { address: address.into() }));
        assert!(
            !generated.numbering.reserved.contains_key(&ecad_model::Identifier::Address { address: address.into() })
        );
        assert_eq!(
            generated
                .terminals
                .values()
                .filter(|terminal| { terminal.channel.as_ref().is_some_and(|channel| channel.address == address) })
                .count(),
            1
        );
    }
    assert_eq!(generated.panel_items, original.panel_items);
    for (terminal, value) in &original.terminals {
        assert_eq!(&generated.terminals[terminal], value);
    }
    for (device, value) in &original.devices {
        assert_eq!(&generated.devices[device], value);
    }
    for (wire, value) in &original.connections {
        assert_eq!(&generated.connections[wire], value);
    }
    let assert_no_errors = |project: &Project| {
        let errors: Vec<_> = ecad_rules::check(project)
            .into_iter()
            .filter(|check| check.severity == ecad_rules::Severity::Error)
            .map(|check| check.message)
            .collect();
        assert!(errors.is_empty(), "{errors:?}");
    };
    assert_no_errors(&generated);

    recover_retrofit(&pending_files, &files(root), &before, &generated);
    let applied_bytes = canonical(root);
    let applied = rev(root);
    let history = ecad_editor::change::records(root).unwrap();
    session.handle(UiEvent::Key { key: KeyName::Undo });
    assert_eq!(session.editor().project(), &before);
    session.handle(UiEvent::Save);
    let undone = rev(root);
    assert!(undone.generation > applied.generation);
    assert_eq!(ecad_project::load(root).unwrap(), before);
    assert_eq!(canonical(root), before_bytes);
    let after_undo = ecad_editor::change::records(root).unwrap();
    assert!(after_undo.len() > history.len() && history.iter().all(|record| after_undo.contains(record)));
    session.handle(UiEvent::Key { key: KeyName::Redo });
    assert_eq!(session.editor().project(), &generated);
    session.handle(UiEvent::Save);
    assert!(rev(root).generation > undone.generation);
    assert_eq!(canonical(root), applied_bytes);
    let mut loaded = ecad_project::load(root).unwrap();
    assert_eq!(loaded.content_hash().unwrap(), generated.content_hash().unwrap());
    let canonical_before = files(root).into_iter().filter(|(path, _)| !path.starts_with(".ecad")).collect::<Vec<_>>();
    let repeated = registry::lower(&loaded, "generate_circuit_schematic", &json!({"section":"=CONV2"})).unwrap();
    assert!(repeated.commands.is_empty());
    loaded.apply(Command::Batch(repeated.commands)).unwrap();
    ecad_project::save(&loaded, root).unwrap();
    let canonical_after = files(root).into_iter().filter(|(path, _)| !path.starts_with(".ecad")).collect::<Vec<_>>();
    assert_eq!(canonical_before, canonical_after);
    for (page, baseline) in baseline_pages {
        assert_eq!(bytes(page), baseline);
    }
    let report = lifecycle::change_report_since(root, &as_built.id, Target::Working, &Quiet).unwrap();
    assert!(report.physical.iter().any(|entry| entry.change == "new wiring"));
    assert!(!report.physical.iter().any(|entry| matches!(entry.change.as_str(), "rewire" | "relocate" | "relabel")));
    let reservations: BTreeSet<_> = report
        .connectivity
        .iter()
        .filter(|entry| entry.change == "reserved PLC address used")
        .map(|entry| entry.what.split_whitespace().next().unwrap())
        .collect();
    assert_eq!(reservations, retrofit::ADDRESSES.into());
    assert_eq!(report.connectivity.iter().filter(|entry| entry.change == "cable added").count(), 3);
    for (strip, count) in [("-X2:", 1), ("-X3:", 2)] {
        assert_eq!(
            report
                .connectivity
                .iter()
                .filter(|entry| { entry.change == "terminal added" && entry.what.contains(strip) })
                .count(),
            count
        );
    }
    let issued = lifecycle::change_report_since(root, &release.id, Target::Working, &Quiet).unwrap();
    for name in ["bom.csv", "plc-io-list.csv", "terminal-diagram.csv"] {
        assert!(report.reports.iter().any(|file| file == name), "{name}");
        assert!(issued.reissue.iter().any(|file| file.contains(name)), "{}\n{}", name, issued.text());
    }
    assert_eq!(lifecycle::load_baseline(root, &as_built).unwrap().1, original);

    let motor_drawing = loaded.functions_of(motor).next().unwrap().id;
    let protector_drawing = loaded.functions_of(protector).next().unwrap();
    let protector_id = protector_drawing.id;
    let mut manual_labels = protector_drawing.properties.clone();
    let product_key = manual_labels.iter().find(|(_, value)| value.contains("EX-PROTECTOR-16")).unwrap().0.clone();
    manual_labels.insert(product_key, "Manual protector label".into());
    let coil = loaded.main_function(drive.device_id("forward")).unwrap();
    let pinned = coil.position.offset(Point::new(4.0, 0.0));
    let coil_id = coil.id;
    let wire = drive.wire_id("w005");
    loaded
        .apply(Command::Batch(vec![
            Command::Move { id: coil_id, to: pinned },
            Command::SetWireNumber { id: wire, number: Some("W900".into()) },
            Command::SetProperties { id: protector_id, properties: manual_labels },
        ]))
        .unwrap();
    let mut requirement = loaded.requirements.items[&loaded.requirements.device_links[&motor]].clone();
    requirement.parameters.get_mut("power").unwrap().value =
        Some(ParameterValue::Quantity { value: 0.75, unit: "kW".into() });
    requirement.parameters.get_mut("rated_current").unwrap().value =
        Some(ParameterValue::Quantity { value: 1.8, unit: "A".into() });
    loaded.apply(Command::PutRequirement(requirement)).unwrap();
    assert!(
        ecad_rules::check(&loaded)
            .iter()
            .any(|check| { check.rule == "requirement-selection" && check.message.contains("motor_current") })
    );
    select(&mut loaded, motor, "EX-MOTOR-075", &[("power", 0.75, "kW")]);
    select(&mut loaded, protector, "EX-PROTECTOR-24", &[("trip_min", 1.6, "A"), ("trip_max", 2.4, "A")]);

    let regeneration = plan_regeneration(&loaded, drive.id).unwrap();
    let conflict = format!("Drawing {} has a content conflict in generated-product", protector_id.0);
    let mut expected = vec![conflict];
    expected.extend(
        loaded
            .connections
            .values()
            .filter(|wire| wire.from.function == protector_id || wire.to.function == protector_id)
            .map(|wire| format!("Wire {} follows a retained drawing with a conflict", wire.id.0)),
    );
    assert_eq!(regeneration.notes, expected);
    loaded.apply(Command::Batch(regeneration.commands)).unwrap();
    assert_eq!(loaded.functions[&coil_id].position, pinned);
    assert_eq!(loaded.connections[&wire].wire_number.as_deref(), Some("W900"));
    let motor_drawing = loaded.functions[&motor_drawing].clone();
    assert_eq!(device_labels(&motor_drawing).collect::<Vec<_>>(), ["Example EX-MOTOR-075", "0.75 kW"]);
    assert_eq!(device_labels(&loaded.functions[&protector_id]).collect::<Vec<_>>(), ["Manual protector label"]);
    assert!(ecad_view::page_dxf(&loaded, motor_drawing.page).unwrap().contains("0.75 kW"));
    assert_no_errors(&loaded);

    let before_deletion = loaded.clone();
    loaded.apply(Command::UnplaceRepresentation(motor_drawing.id)).unwrap();
    ecad_project::save(&loaded, root).unwrap();
    let mut reopened = ecad_project::load(root).unwrap();
    let plan = plan_regeneration(&reopened, drive.id).unwrap();
    assert!(
        plan.notes.iter().any(|note| note.contains(&format!("Drawing {} has a deletion override", motor_drawing.id.0)))
    );
    reopened.apply(Command::Batch(plan.commands)).unwrap();
    assert!(!reopened.functions.contains_key(&motor_drawing.id));

    loaded = before_deletion;
    // The roadmap also names the ORIGINAL R4 drive, not merely the new one.
    let original_motor = loaded.device_by_tag("-M1").unwrap().id;
    let original_protector = loaded.device_by_tag("-Q1").unwrap().id;
    let original_contactor = loaded.device_by_tag("-K1").unwrap().id;
    let original_motor_drawing = loaded.functions_of(original_motor).next().unwrap().clone();
    let original_protector_drawing = loaded.main_function(original_protector).unwrap().clone();
    let original_coil =
        loaded.functions_of(original_contactor).find(|f| f.page == original_motor_drawing.page).unwrap().clone();
    let original_instance = loaded
        .template_instances
        .values()
        .find(|instance| {
            instance.generation.as_ref().is_some_and(|generation| generation.page.id == original_motor_drawing.page)
        })
        .unwrap()
        .id;
    let original_wire = loaded
        .connections
        .values()
        .find(|wire| wire.from.function == original_coil.id || wire.to.function == original_coil.id)
        .unwrap()
        .id;
    let pinned = original_coil.position.offset(Point::new(4.0, 0.0));
    loaded
        .apply(Command::Batch(vec![
            Command::Move { id: original_coil.id, to: pinned },
            Command::SetWireNumber { id: original_wire, number: Some("W901".into()) },
        ]))
        .unwrap();
    let mut r4 = loaded.requirements.items[&RequirementId::from_u128(4)].clone();
    r4.parameters.get_mut("power").unwrap().value = Some(ParameterValue::Quantity { value: 0.75, unit: "kW".into() });
    r4.parameters.get_mut("rated_current").unwrap().value =
        Some(ParameterValue::Quantity { value: 1.8, unit: "A".into() });
    loaded.apply(Command::PutRequirement(r4)).unwrap();
    assert!(
        ecad_rules::check(&loaded)
            .iter()
            .any(|check| check.rule == "requirement-selection" && check.message.contains("motor_current"))
    );
    select(&mut loaded, original_motor, "EX-ORIGINAL-MOTOR-075", &[("power", 0.75, "kW")]);
    select(
        &mut loaded,
        original_protector,
        "EX-ORIGINAL-PROTECTOR-24",
        &[("trip_min", 1.6, "A"), ("trip_max", 2.4, "A")],
    );
    let regeneration = plan_regeneration(&loaded, original_instance).unwrap();
    assert!(regeneration.notes.is_empty(), "{:?}", regeneration.notes);
    loaded.apply(Command::Batch(regeneration.commands)).unwrap();
    assert_eq!(loaded.functions[&original_coil.id].position, pinned);
    assert_eq!(loaded.connections[&original_wire].wire_number.as_deref(), Some("W901"));
    assert_eq!(
        device_labels(&loaded.functions[&original_motor_drawing.id]).collect::<Vec<_>>(),
        ["Example EX-ORIGINAL-MOTOR-075", "0.75 kW"]
    );
    assert_eq!(
        device_labels(&loaded.functions[&original_protector_drawing.id]).collect::<Vec<_>>(),
        ["Example EX-ORIGINAL-PROTECTOR-24"]
    );
    assert_no_errors(&loaded);
}

#[test]
fn the_cumulative_retrofit_lifecycle() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    releasable_conveyor(dir);
    let original = ecad_project::load(dir).unwrap();

    // 1. Initial released and as-built installation.
    let (release0, as_built0) = initial_as_built(dir);
    let status = lifecycle::status(dir).unwrap();
    assert!(status.package_required);
    assert!(status.awaiting_installation.is_empty(), "{:?}", status.awaiting_installation);
    let (released0, _) = lc::read_baseline(dir, &release0.id).unwrap();
    assert!(released0.issued.iter().any(|d| d.name == "reports/bom.csv"), "issued documents stored");
    assert!(released0.issued.iter().any(|d| d.name == "drawings/drawings.pdf"));

    // Save, close and reopen: the baseline verifies its hashes.
    let (b0, _) = lc::read_baseline(dir, &as_built0.id).unwrap();
    assert!(lc::verify_baseline(dir, &b0, false).unwrap().complete());
    assert_eq!(lifecycle::load_baseline(dir, &as_built0).unwrap().1, original);

    // A change with no package open after as-built is refused, and changes nothing.
    let before = files(dir);
    let refused = edit(dir, &[("edit_device", json!({ "tag": "-M1", "description": "x" }))]).unwrap_err();
    assert!(matches!(refused, ProjectError::PackageRequired(_)), "{refused}");
    assert_eq!(files(dir), before);
    // Viewing, searching, checking, reporting and exporting need no package.
    let p = ecad_project::load(dir).unwrap();
    registry::query(&p, "list_devices", &json!({})).unwrap();
    registry::query(&p, "run_checks", &json!({})).unwrap();
    ecad_reports::all_csv(&p).unwrap();
    assert_eq!(files(dir), before);

    // 2. Open a modification package, in one step.
    assert!(lifecycle::open_package(dir, &assistant(), "x", "").is_err(), "an assistant can't open one");
    let pkg = lifecycle::open_package(dir, &person(), "Retrofit: indicator", "customer request").unwrap();
    assert_eq!(pkg.base, as_built0);
    assert!(lifecycle::open_package(dir, &person(), "Second", "").unwrap_err().contains("one modification package"));

    // 3–4. Add equipment with stable numbering; nothing unrelated changes.
    let before = ecad_project::load(dir).unwrap();
    edit(
        dir,
        &[
            ("add_page", json!({})),
            ("place_symbol", json!({ "symbol": "iec.lamp", "page": "#7", "x": 100, "y": 150 })),
            ("place_symbol", json!({ "symbol": "iec.pushbutton_no", "page": "#7", "x": 100, "y": 220 })),
        ],
    )
    .unwrap();
    let after = ecad_project::load(dir).unwrap();
    let new_tags: BTreeSet<String> = tags(&after).difference(&tags(&before)).cloned().collect();
    assert_eq!(new_tags.len(), 2, "{new_tags:?}");
    for (id, d) in &before.devices {
        assert_eq!(after.devices.get(id), Some(d), "unrelated device {} unchanged", d.tag);
    }
    for (id, f) in &before.functions {
        assert_eq!(after.functions.get(id), Some(f), "unrelated drawing unchanged");
    }
    for (id, c) in &before.connections {
        assert_eq!(after.connections.get(id), Some(c), "unrelated wire unchanged");
    }
    for (id, t) in &before.terminals {
        assert_eq!(after.terminals.get(id), Some(t), "unrelated terminal unchanged");
    }
    for (id, pg) in &before.pages {
        assert_eq!(after.pages.get(id), Some(pg), "unrelated page unchanged");
    }
    assert_eq!(before.panel_items, after.panel_items, "layout unchanged");
    let lamp = new_tags.iter().find(|t| t.starts_with("-P") || t.starts_with("-H")).unwrap().clone();
    let button = new_tags.iter().find(|t| t.starts_with("-S")).unwrap().clone();
    assert!(!original.devices.values().any(|d| d.tag == lamp || d.tag == button));
    let lamp_points = registry::query(&after, "device_details", &json!({ "tag": lamp })).unwrap();
    let points: Vec<String> = lamp_points["drawings"][0]["points"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["point"].as_str().unwrap().to_owned())
        .collect();
    let button_points = registry::query(&after, "device_details", &json!({ "tag": button })).unwrap();
    let bpoint = button_points["drawings"][0]["points"][0]["point"].as_str().unwrap().to_owned();
    edit(dir, &[("connect", json!({ "from": format!("{lamp}:{}", points[0]), "to": format!("{button}:{bpoint}") }))])
        .unwrap();

    // 5. Replace -Q1 with a compatible product: same id, tag, terminals, drawings, wires.
    let q1 = original.device_by_tag("-Q1").unwrap().clone();
    let before = ecad_project::load(dir).unwrap();
    edit(
        dir,
        &[
            (
                "create_product",
                json!({ "kind": "commercial", "number": "EX-MPCB-1.6B", "manufacturer": "Example",
                        "description": "Motor protection 1.1-1.6 A, 1 NO, range B", "class": "motor protection",
                        "functions": "main:1-2 main:3-4 main:5-6 no:13-14" }),
            ),
            (
                "edit_product",
                json!({ "product": "EX-MPCB-1.6B", "field": "relation:replaces", "value": "EX-MPCB-1.6" }),
            ),
            ("replace_product", json!({ "device": "-Q1", "product": "EX-MPCB-1.6B" })),
        ],
    )
    .unwrap();
    let after = ecad_project::load(dir).unwrap();
    let q1_after = after.device(q1.id).unwrap();
    assert_eq!(q1_after.tag, "-Q1");
    assert_ne!(q1_after.parts, q1.parts);
    for (id, t) in before.terminals.iter().filter(|(_, t)| t.device == q1.id) {
        assert_eq!(after.terminals.get(id), Some(t), "-Q1 terminals keep their ids and designations");
    }
    for (id, f) in before.functions.iter().filter(|(_, f)| f.device == q1.id) {
        assert_eq!(after.functions.get(id), Some(f), "-Q1 drawings unchanged");
    }
    assert_eq!(before.connections, after.connections, "no wire changed by the replacement");
    assert_eq!(before.panel_items, after.panel_items, "-Q1 keeps its position");

    // 7. The change-impact report against the as-built baseline.
    let report = lifecycle::change_report_since(dir, &as_built0.id, Target::Working, &Quiet).unwrap();
    let text = report.text();
    let change_of = |tag: &str| {
        report.equipment.iter().filter(|l| l.what.starts_with(tag)).map(|l| l.change.clone()).collect::<Vec<_>>()
    };
    assert_eq!(change_of("-Q1"), ["replaced"], "{text}");
    assert_eq!(change_of(&lamp), ["added"], "{text}");
    assert!(report.connectivity.iter().any(|l| l.change == "wire added"), "{text}");
    assert!(report.physical.iter().any(|l| l.change == "replace" && l.what.contains("-Q1")), "{text}");
    assert!(report.physical.iter().any(|l| l.change == "new wiring"), "{text}");
    assert!(!report.physical.iter().any(|l| l.change == "rewire" || l.change == "relocate"), "{text}");
    assert!(report.pending.iter().any(|l| l.change == "not installed yet" && l.what == lamp), "{text}");
    assert!(report.pending.iter().any(|l| l.change == "installed, modification pending" && l.what.starts_with("-Q1")));
    assert!(!report.drawings.is_empty());
    assert!(report.reports.iter().any(|r| r == "bom.csv"), "{text}");
    assert!(report.csv().starts_with("section,change,id,what\n"));
    // Unrelated equipment appears in no category.
    for tag in ["-M1", "-S0", "-T1", "-B1"] {
        assert!(change_of(tag).is_empty(), "{tag} unrelated: {text}");
    }

    // 8–10. Approve, change again (invalidated, back to proposed), reapprove, release.
    let (_, review) = lifecycle::package_report(dir, &Quiet).unwrap();
    assert!(lifecycle::approve_package(dir, &cli(), &reviewed(dir), &review.impact.digest).is_err(), "app only");
    assert!(lifecycle::approve_package(dir, &assistant(), &reviewed(dir), &review.impact.digest).is_err());
    lifecycle::approve_package(dir, &person(), &reviewed(dir), &review.impact.digest).unwrap();
    assert!(lifecycle::status(dir).unwrap().approval_valid);
    // One more wire after approval invalidates it.
    let bpoint2 = button_points["drawings"][0]["points"][1]["point"].as_str().unwrap().to_owned();
    edit(dir, &[("connect", json!({ "from": format!("{lamp}:{}", points[1]), "to": format!("{button}:{bpoint2}") }))])
        .unwrap();
    let p = lc::open_package(dir).unwrap().unwrap();
    assert_eq!(p.status, PackageStatus::Proposed, "a change after approval invalidates it");
    let ev = p.events.last().unwrap();
    assert_eq!(ev.what, "approval invalidated");
    assert!(ev.detail.contains("changes/"), "names the change: {}", ev.detail);
    assert!(
        lifecycle::release(dir, &person(), &reviewed(dir), &BaselineOptions::default())
            .unwrap_err()
            .contains("valid approval")
    );
    // A stale review is refused.
    let stale = review.impact.digest.clone();
    assert!(lifecycle::approve_package(dir, &person(), &reviewed(dir), &stale).is_err(), "stale comparison");
    let (_, review) = lifecycle::package_report(dir, &Quiet).unwrap();
    lifecycle::approve_package(dir, &person(), &reviewed(dir), &review.impact.digest).unwrap();
    let (rev_a, ref_a) = lifecycle::release(
        dir,
        &person(),
        &reviewed(dir),
        &BaselineOptions { name: "Rev A".into(), ..Default::default() },
    )
    .unwrap();
    assert_eq!(rev_a.kind, BaselineKind::Revision);
    assert_eq!(lc::latest_as_built(dir).unwrap().unwrap().1, as_built0, "release doesn't mark anything installed");
    let status = lifecycle::status(dir).unwrap();
    assert!(status.open.is_none());
    assert_eq!(status.awaiting_installation.len(), 1);

    // 11–12. Work on revision B while A awaits installation; confirm A with a reviewed
    // deviation: the as-built is A plus the deviation, never B.
    let pkg_b = lifecycle::open_package(dir, &person(), "Rev B", "next change").unwrap();
    assert_eq!(pkg_b.base, ref_a, "B starts from release A");
    edit(dir, &[("place_symbol", json!({ "symbol": "iec.coil", "page": "#7", "x": 200, "y": 150 }))]).unwrap();
    let working_b = ecad_project::load(dir).unwrap();
    let released_a = lifecycle::load_baseline(dir, &ref_a).unwrap().1;
    let b_tag = tags(&working_b).difference(&tags(&released_a)).next().unwrap().clone();
    let deviation = lifecycle::prepare_deviations(
        dir,
        &person(),
        &ref_a,
        vec![OpCall {
            op: "edit_device".into(),
            args: json!({ "tag": "-M1", "description": "Motor as commissioned" }),
        }],
    )
    .unwrap();
    assert!(
        lifecycle::confirm_installation(dir, &assistant(), &ref_a, Some(&deviation), &reviewed(dir), "").is_err(),
        "an assistant never confirms installation"
    );
    assert!(lifecycle::confirm_installation(dir, &cli(), &ref_a, Some(&deviation), &reviewed(dir), "").is_err());
    let wrong = lc::BaselineRef { id: ref_a.id.clone(), hash: "0".repeat(64) };
    assert!(lifecycle::confirm_installation(dir, &person(), &wrong, Some(&deviation), &reviewed(dir), "").is_err());
    let installed =
        lifecycle::confirm_installation(dir, &person(), &ref_a, Some(&deviation), &reviewed(dir), "As built A")
            .unwrap();
    assert!(installed.unreconciled.is_none());
    let (_, built_a) = lifecycle::load_baseline(dir, &installed.reference).unwrap();
    assert!(built_a.device_by_tag(&lamp).is_some(), "A's equipment is installed");
    assert!(built_a.device_by_tag(&b_tag).is_none(), "B's uninstalled change is not in the as-built");
    assert_eq!(built_a.device_by_tag("-M1").unwrap().description, "Motor as commissioned");
    let working = ecad_project::load(dir).unwrap();
    assert!(working.device_by_tag(&b_tag).is_some(), "B stays pending in the working project");
    assert_eq!(working.device_by_tag("-M1").unwrap().description, "Motor as commissioned");
    let b_now = lc::open_package(dir).unwrap().unwrap();
    assert_eq!(b_now.base, installed.reference, "B rebased onto the new as-built");
    let report = lifecycle::change_report_since(dir, &installed.reference.id, Target::Working, &Quiet).unwrap();
    assert!(report.pending.iter().any(|l| l.change == "not installed yet" && l.what == b_tag), "{}", report.text());
    let pkg_a = lc::read_package(dir, &pkg.id).unwrap();
    assert_eq!(pkg_a.status, PackageStatus::Installed);
    assert_eq!(pkg_a.installation.as_ref().unwrap().released, ref_a);

    // 13. Cancel B (back to as-built A, package kept) and reopen it (changes reapplied).
    let cancelled = lifecycle::cancel_package(dir, &person(), &reviewed(dir)).unwrap();
    assert_eq!(cancelled.status, PackageStatus::Cancelled);
    let working = ecad_project::load(dir).unwrap();
    assert!(working.device_by_tag(&b_tag).is_none());
    assert_eq!(
        state::committed(dir).unwrap().content,
        lc::read_baseline(dir, &installed.reference.id).unwrap().0.content
    );
    assert!(lc::read_package(dir, &pkg_b.id).unwrap().snapshot.is_some(), "history kept");
    let reopened = lifecycle::reopen_package(dir, &person(), &pkg_b.id, &reviewed(dir)).unwrap();
    assert_eq!(reopened.status, PackageStatus::Proposed);
    assert!(ecad_project::load(dir).unwrap().device_by_tag(&b_tag).is_some(), "changes reapplied");

    // 14. Interrupted persistence: an approval interrupted before its journal leaves the
    // package proposed and the folder consistent; the open package survives reopening.
    let (_, review) = lifecycle::package_report(dir, &Quiet).unwrap();
    lc::fail_next_commit(true);
    assert!(lifecycle::approve_package(dir, &person(), &reviewed(dir), &review.impact.digest).is_err());
    assert!(state::verify(dir, &Quiet).unwrap().clean());
    let open = lc::open_package(dir).unwrap().unwrap();
    assert_eq!((open.id.clone(), open.status), (pkg_b.id.clone(), PackageStatus::Proposed));
    // A crash during baseline creation (an object write fails) leaves no baseline.
    let count = lc::baselines(dir).unwrap().len();
    // Objects staged, the record never committed: unreferenced objects at most.
    lc::fail_next_commit(true);
    let crashed = lifecycle::create_baseline(dir, &person(), &BaselineOptions { issue: true, ..Default::default() });
    assert!(crashed.is_err());
    // An object write failing part way: nothing referenced either.
    edit(dir, &[("edit_device", json!({ "tag": &b_tag, "description": "new content for new objects" }))]).unwrap();
    ecad_project::objects::fail_write_at(Some(1));
    let crashed = lifecycle::create_baseline(dir, &person(), &BaselineOptions { issue: true, ..Default::default() });
    ecad_project::objects::fail_write_at(None);
    assert!(crashed.is_err());
    assert_eq!(lc::baselines(dir).unwrap().len(), count, "no baseline");
    assert!(state::verify(dir, &Quiet).unwrap().clean());
    let draft =
        lifecycle::create_baseline(dir, &cli(), &BaselineOptions { name: "Draft B".into(), ..Default::default() })
            .unwrap();
    assert!(lc::verify_baseline(dir, &draft.0, false).unwrap().complete(), "or a complete one");

    // 15. Archive and restore the complete project: identical, every object verified.
    let out = tempfile::tempdir().unwrap();
    let file = out.path().join("conveyor.ecad.zip");
    let summary = ecad_editor::archive::archive(dir, &file).unwrap();
    assert!(summary.objects > 0 && summary.baselines >= 4, "{summary:?}");
    let restored = out.path().join("restored");
    ecad_editor::archive::restore(&file, &restored).unwrap();
    // Everything but unreferenced objects and the pre-format-3 convenience backup (neither is
    // part of the committed project nor referenced by it).
    let ours: Vec<_> = files(dir)
        .into_iter()
        .filter(|(p, _)| {
            (!p.starts_with("objects") || is_root(dir, p)) && !p.starts_with(".ecad/backup-before-format-3")
        })
        .collect();
    let theirs = files(&restored);
    let names = |v: &[(PathBuf, Vec<u8>)]| v.iter().map(|(p, _)| p.clone()).collect::<BTreeSet<_>>();
    let (a, b) = (names(&ours), names(&theirs));
    assert!(
        a == b,
        "only ours: {:?}; only restored: {:?}",
        a.difference(&b).collect::<Vec<_>>(),
        b.difference(&a).collect::<Vec<_>>()
    );
    assert!(ours == theirs, "restored byte for byte");
    assert!(ecad_editor::archive::restore(&file, &restored).unwrap_err().contains("not empty"));

    // 16. Object integrity, retention and safe cleanup.
    let orphan = ecad_project::objects::write(dir, b"left by an interrupted import").unwrap();
    // Listed, never deleted automatically; a grace period keeps recent ones.
    let recent = lc::plan_cleanup(dir, std::time::Duration::from_secs(3600)).unwrap();
    assert!(recent.removable.is_empty() && recent.recent.contains(&orphan));
    let plan = lc::plan_cleanup(dir, std::time::Duration::ZERO).unwrap();
    let roots = lc::roots(dir).unwrap();
    assert!(plan.removable.contains(&orphan), "the orphan (and the interrupted baseline's staged objects)");
    assert!(plan.removable.iter().all(|n| !roots.contains_key(n)));
    // A forged plan naming referenced objects deletes none of them.
    let mut forged = plan.clone();
    forged.removable.extend(roots.keys().cloned());
    let deleted = lc::cleanup(dir, &forged, std::time::Duration::ZERO).unwrap();
    assert_eq!(deleted, plan.removable);
    assert!(!dir.join("objects").join(&orphan).exists());
    assert!(ecad_editor::archive::verify_objects(dir, false).unwrap().intact(), "every referenced object kept");
    // A removed object is reported missing with what needs it; a corrupted one quarantined.
    let (b, _) = lc::read_baseline(dir, &release0.id).unwrap();
    let victim = b.issued.iter().find(|d| d.name == "reports/bom.csv").unwrap().sha256.clone();
    assert!(roots.contains_key(&victim));
    let path = dir.join("objects").join(&victim);
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let integrity = lc::verify_baseline(dir, &b, false).unwrap();
    assert!(!integrity.complete());
    assert!(integrity.missing.iter().any(|(n, what)| *n == victim && what.contains(&b.name)), "{integrity:?}");
    assert!(lifecycle::load_baseline(dir, &release0).is_err(), "an incomplete baseline is never opened");
    assert!(ecad_editor::archive::archive(dir, &out.path().join("x.zip")).unwrap_err().contains("missing"));
    std::fs::write(&path, b"corrupted").unwrap();
    let report = ecad_editor::archive::verify_objects(dir, true).unwrap();
    assert!(report.damaged.iter().any(|(n, _)| *n == victim));
    assert!(dir.join("objects/damaged").join(&victim).exists(), "quarantined, not deleted");
    ecad_project::objects::write(dir, &bytes).unwrap();
    assert!(lc::verify_baseline(dir, &b, false).unwrap().complete(), "restored from a copy that has it");
}

fn is_root(dir: &Path, rel: &Path) -> bool {
    let name = rel.file_name().unwrap().to_string_lossy().into_owned();
    rel.parent() == Some(Path::new("objects")) && lc::roots(dir).unwrap().contains_key(&name)
}

#[test]
fn an_incompatible_replacement_keeps_unmatched_terminals_until_a_person_decides() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    releasable_conveyor(dir);
    let original = ecad_project::load(dir).unwrap();
    let (_, as_built) = initial_as_built(dir);
    lifecycle::open_package(dir, &person(), "Protector without auxiliary", "obsolete range").unwrap();
    let before = ecad_project::load(dir).unwrap();
    let q1 = original.device_by_tag("-Q1").unwrap().clone();
    edit(
        dir,
        &[
            (
                "create_product",
                json!({ "kind": "commercial", "number": "EX-MPCB-1.6-NOAUX", "manufacturer": "Example",
                        "description": "Motor protection 1.1-1.6 A, no auxiliary contact", "class": "motor protection",
                        "functions": "main:1-2 main:3-4 main:5-6" }),
            ),
            (
                "replace_product",
                json!({ "device": "-Q1", "product": "EX-MPCB-1.6-NOAUX", "accept_incompatible": "yes" }),
            ),
        ],
    )
    .unwrap();
    let after = ecad_project::load(dir).unwrap();
    // Nothing dropped or disconnected: the same terminals, wires and drawings.
    for (id, t) in before.terminals.iter().filter(|(_, t)| t.device == q1.id) {
        let now = after.terminals.get(id).unwrap();
        assert_eq!((now.designation.as_str(), now.group, now.device), (t.designation.as_str(), t.group, t.device));
    }
    assert!(after.terminals.values().any(|t| t.device == q1.id && t.unreconciled), "flagged until reconciled");
    assert_eq!(before.connections, after.connections);
    assert_eq!(before.undrawn, after.undrawn);
    for (id, f) in before.functions.iter().filter(|(_, f)| f.device == q1.id) {
        assert_eq!(after.functions.get(id), Some(f));
    }
    // Reported as a replacement with the reconciliation it needs, never as removal plus addition.
    let report = lifecycle::change_report_since(dir, &as_built.id, Target::Working, &Quiet).unwrap();
    let text = report.text();
    let q1_lines: Vec<&str> =
        report.equipment.iter().filter(|l| l.what.starts_with("-Q1")).map(|l| l.change.as_str()).collect();
    assert_eq!(q1_lines, ["replaced"], "{text}");
    let unmatched: Vec<&String> = report
        .reconciliation
        .iter()
        .filter(|l| l.change == "unmatched" && l.what.starts_with("-Q1:"))
        .map(|l| &l.what)
        .collect();
    assert!(!unmatched.is_empty(), "{text}");
    assert!(unmatched.iter().any(|w| w.contains("kept with its wires")), "{text}");
    // A wired unmatched terminal can't be accepted away: a person rewires or maps it.
    let p = ecad_project::load(dir).unwrap();
    let ctx = ecad_editor::library::Context::load(dir, &p, &person());
    let t = unmatched
        .iter()
        .find(|w| w.contains("kept with its wires"))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .trim_start_matches("-Q1:")
        .to_owned();
    let refused = registry::lower_with(
        &ctx,
        &p,
        "reconcile_terminal",
        &json!({ "device": "-Q1", "terminal": t, "action": "accept" }),
    )
    .unwrap_err();
    assert!(refused.contains("wired or drawn"), "{refused}");
    // Until a person reconciles it, release is refused by the shared gate.
    let (_, review) = lifecycle::package_report(dir, &Quiet).unwrap();
    lifecycle::approve_package(dir, &person(), &reviewed(dir), &review.impact.digest).unwrap();
    let gate = lifecycle::release(dir, &person(), &reviewed(dir), &BaselineOptions::default()).unwrap_err();
    assert!(gate.contains("release gate"), "{gate}");
    // Removing -S5 and adding a new device is reported as removal plus addition, new tag.
    lifecycle::cancel_package(dir, &person(), &reviewed(dir)).unwrap();
    lifecycle::open_package(dir, &person(), "Swap", "").unwrap();
    let b2 = ecad_project::load(dir).unwrap().device_by_tag("-B2").unwrap().id;
    edit(dir, &[("delete_device", json!({ "tag": "-B2" }))]).unwrap();
    edit(dir, &[("place_symbol", json!({ "symbol": "iec.pushbutton_no", "page": "#1", "x": 300, "y": 40 }))]).unwrap();
    let report = lifecycle::change_report_since(dir, &as_built.id, Target::Working, &Quiet).unwrap();
    let text = report.text();
    assert!(report.equipment.iter().any(|l| l.change == "removed" && l.id == b2.0.to_string()), "{text}");
    assert!(report.equipment.iter().any(|l| l.change == "added" && !l.what.starts_with("-B2")), "{text}");
    assert!(!report.equipment.iter().any(|l| l.change == "replaced"), "{text}");
    assert!(report.physical.iter().any(|l| l.change == "remove wiring"), "{text}");
}

fn mcp(server: &mut ecad_mcp::Server, method: &str, params: Value) -> Value {
    server.handle(&json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })).unwrap()
}

fn tool(server: &mut ecad_mcp::Server, name: &str, arguments: Value) -> Value {
    mcp(server, "tools/call", json!({ "name": name, "arguments": arguments }))
}

#[test]
fn every_interface_shares_the_registry_and_keeps_person_controlled_authority() {
    use ecad_editor::session::{Session, UiEvent};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    releasable_conveyor(dir);
    let (_, as_built) = initial_as_built(dir);

    // Registry: lifecycle operations are never lowered into change sets.
    let p = ecad_project::load(dir).unwrap();
    for op in ["open_package", "approve_package", "release", "confirm_installation", "cancel_package", "reopen_package"]
    {
        let def = registry::find(op).unwrap();
        assert_eq!(def.class, registry::Class::Lifecycle);
        assert!(!def.mcp, "{op} is not offered to assistants");
        assert!(registry::lower(&p, op, &json!({})).is_err());
    }
    // The registry's run refuses an assistant and the CLI where a person must act.
    let r = rev(dir).to_string();
    let refused = registry::lifecycle::run(dir, &assistant(), "open_package", &json!({ "title": "x" })).unwrap_err();
    assert!(refused.contains("assistant"), "{refused}");
    assert!(
        registry::lifecycle::run(dir, &cli(), "release", &json!({ "revision": r, "workflow": reviewed(dir).workflow }))
            .unwrap_err()
            .contains("person")
    );

    // MCP: the queries, and no lifecycle operation.
    let mut server = ecad_mcp::Server::open(dir).unwrap();
    mcp(
        &mut server,
        "initialize",
        json!({ "protocolVersion": "2025-06-18", "clientInfo": { "name": "c", "version": "1" } }),
    );
    let tools = mcp(&mut server, "tools/list", json!({}));
    let names: BTreeSet<String> =
        tools["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_owned()).collect();
    for q in [
        "lifecycle_status",
        "baseline_details",
        "change_report",
        "package_report",
        "installation_status",
        "verify_objects",
    ] {
        assert!(names.contains(q), "{q}");
    }
    for op in ["open_package", "prepare_open_package", "prepare_release", "release", "prepare_confirm_installation"] {
        assert!(!names.contains(op), "{op}");
    }
    let status = tool(&mut server, "lifecycle_status", json!({}));
    assert_eq!(status["result"]["structuredContent"]["package_required"], true, "{status}");
    let report = tool(&mut server, "change_report", json!({ "since": as_built.id }));
    assert_eq!(report["result"]["isError"], false, "{report}");
    let release =
        tool(&mut server, "prepare_change", json!({ "title": "x", "operations": [{ "op": "release", "args": {} }] }));
    assert_eq!(release["result"]["isError"], true, "{release}");
    // An assistant prepares an ordinary change set; nothing changes.
    let before = files(dir);
    let prepared =
        tool(&mut server, "prepare_edit_device", json!({ "tag": "-M1", "description": "from the assistant" }));
    assert_eq!(prepared["result"]["isError"], false, "{prepared}");
    let id = prepared["result"]["structuredContent"]["proposal"].as_str().unwrap().to_owned();
    assert_eq!(
        files(dir)
            .into_iter()
            .filter(|(p, _)| !p.starts_with("proposals") && !p.starts_with(".ecad"))
            .collect::<Vec<_>>(),
        before.into_iter().filter(|(p, _)| !p.starts_with("proposals") && !p.starts_with(".ecad")).collect::<Vec<_>>()
    );

    // The app: engineering edits are closed until a package is open; viewing isn't.
    let mut s = Session::open(dir).unwrap();
    let f = s.frame(None, [0, 0, 0]);
    let why = f.lifecycle.needs_package.clone().expect("edits closed after as-built");
    s.handle(UiEvent::Fit);
    s.handle(UiEvent::ReleaseCheck);
    s.handle(UiEvent::SetAutomation { classes: vec![] });
    assert_eq!(s.frame(None, [0, 0, 0]).status, why, "an attempted edit says why and changes nothing");
    assert!(!s.editor().is_dirty());
    // The assistant's proposal can't be applied while no package is open.
    s.handle(UiEvent::ReviewProposal { id: id.clone() });
    s.handle(UiEvent::ApproveProposal { confirm_safety: false, confirm_global: false });
    assert!(s.frame(None, [0, 0, 0]).status.contains("modification package"), "{}", s.frame(None, [0, 0, 0]).status);
    // One step opens it, then the person approves and applies the proposal.
    s.handle(UiEvent::OpenPackage { title: "Motor description".into(), reason: "documentation".into() });
    assert!(s.frame(None, [0, 0, 0]).lifecycle.needs_package.is_none());
    s.handle(UiEvent::ReviewProposal { id });
    s.handle(UiEvent::ApproveProposal { confirm_safety: false, confirm_global: false });
    assert!(s.frame(None, [0, 0, 0]).status.starts_with("Applied"), "{}", s.frame(None, [0, 0, 0]).status);
    // Inside the package, one undo restores and redo reapplies, as everywhere (AI0).
    let applied = s.editor().project().clone();
    s.handle(UiEvent::Key { key: ecad_editor::KeyName::Undo });
    assert_eq!(
        s.editor().project().device_by_tag("-M1").unwrap().description,
        p.device_by_tag("-M1").unwrap().description
    );
    s.handle(UiEvent::Key { key: ecad_editor::KeyName::Redo });
    assert_eq!(s.editor().project(), &applied);
    s.handle(UiEvent::Save);
    // Review and approve the package in the app; a later saved edit invalidates it.
    s.handle(UiEvent::ReviewPackage);
    let review = s.frame(None, [0, 0, 0]).lifecycle.review.unwrap();
    assert_eq!(review.action, "approve");
    assert!(review.lines.iter().any(|l| l.contains("-M1")), "{:?}", review.lines);
    s.handle(UiEvent::ConfirmLifecycle);
    assert_eq!(lc::open_package(dir).unwrap().unwrap().status, PackageStatus::Approved);
    s.handle(UiEvent::Structure { op: "add_section".into(), args: json!({ "designation": "=NEW" }) });
    s.handle(UiEvent::Save);
    assert_eq!(lc::open_package(dir).unwrap().unwrap().status, PackageStatus::Proposed, "invalidated");
    // The change report from the app.
    s.handle(UiEvent::ShowChangeReport { since: as_built.id.clone() });
    assert!(s.frame(None, [0, 0, 0]).lifecycle.report.unwrap().contains("-M1"));
}

#[test]
fn tampered_records_stale_reviews_conflicts_and_interruptions_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    releasable_conveyor(dir);
    let (release0, as_built) = initial_as_built(dir);

    // A stale review: approving at an older revision is refused.
    lifecycle::open_package(dir, &person(), "B", "").unwrap();
    edit(dir, &[("edit_device", json!({ "tag": "-M1", "description": "B" }))]).unwrap();
    let old = reviewed(dir);
    let (_, review) = lifecycle::package_report(dir, &Quiet).unwrap();
    edit(dir, &[("edit_device", json!({ "tag": "-M1", "description": "B2" }))]).unwrap();
    assert!(
        lifecycle::approve_package(dir, &person(), &old, &review.impact.digest)
            .unwrap_err()
            .contains("review it again")
    );

    // An interrupted cancel leaves the package open and the project as it was.
    let before = files(dir);
    lc::fail_next_commit(true);
    assert!(lifecycle::cancel_package(dir, &person(), &reviewed(dir)).is_err());
    assert!(state::verify(dir, &Quiet).unwrap().clean());
    assert_eq!(lc::open_package(dir).unwrap().unwrap().status, PackageStatus::Proposed);
    let after: Vec<_> = files(dir).into_iter().filter(|(p, _)| !p.starts_with("objects")).collect();
    let before: Vec<_> = before.into_iter().filter(|(p, _)| !p.starts_with("objects")).collect();
    assert_eq!(after, before, "nothing published");
    let b = lifecycle::cancel_package(dir, &person(), &reviewed(dir)).unwrap();

    // Conflicting changes: C changes the same device differently, is released and installed;
    // reopening B then reports the conflict and is refused.
    lifecycle::open_package(dir, &person(), "C", "").unwrap();
    edit(dir, &[("edit_device", json!({ "tag": "-M1", "description": "C" }))]).unwrap();
    let (_, review) = lifecycle::package_report(dir, &Quiet).unwrap();
    lifecycle::approve_package(dir, &person(), &reviewed(dir), &review.impact.digest).unwrap();
    let (_, c_release) = lifecycle::release(dir, &person(), &reviewed(dir), &BaselineOptions::default()).unwrap();
    // An interrupted installation: no as-built, the release still awaits installation.
    lc::fail_next_commit(true);
    assert!(lifecycle::confirm_installation(dir, &person(), &c_release, None, &reviewed(dir), "").is_err());
    assert_eq!(lc::latest_as_built(dir).unwrap().unwrap().1, as_built);
    assert_eq!(lifecycle::status(dir).unwrap().awaiting_installation.len(), 1);
    lifecycle::confirm_installation(dir, &person(), &c_release, None, &reviewed(dir), "").unwrap();
    assert!(
        lifecycle::confirm_installation(dir, &person(), &c_release, None, &reviewed(dir), "").is_err(),
        "installed once"
    );
    let plan = lifecycle::preview_reopen(dir, &b.id).unwrap();
    assert!(plan.conflicts.iter().any(|c| c.contains("-M1")), "{:?}", plan.conflicts);
    let refused = lifecycle::reopen_package(dir, &person(), &b.id, &reviewed(dir)).unwrap_err();
    assert!(refused.contains("conflicts"), "{refused}");
    assert_eq!(lc::read_package(dir, &b.id).unwrap().status, PackageStatus::Cancelled);

    // A baseline record changed outside Electric Studio is refused wherever it is read.
    let path = dir.join(lc::baseline_path(&release0.id));
    let original = std::fs::read(&path).unwrap();
    let forged = String::from_utf8(original.clone()).unwrap().replace("\"name\": \"Release\"", "\"name\": \"Forged\"");
    std::fs::write(&path, forged).unwrap();
    assert!(matches!(lc::read_baseline(dir, &release0.id), Err(ProjectError::External { .. })));
    assert!(lifecycle::status(dir).is_err());
    assert!(lifecycle::open_package(dir, &person(), "x", "").is_err(), "nothing proceeds over a tampered record");
    std::fs::write(&path, &original).unwrap();
    assert!(lifecycle::status(dir).is_ok());

    // A damaged baseline is never restored or opened.
    let (b0, _) = lc::read_baseline(dir, &as_built.id).unwrap();
    let victim = &b0.files["devices.json"].sha256;
    let object = dir.join("objects").join(victim);
    let good = std::fs::read(&object).unwrap();
    std::fs::write(&object, b"tampered").unwrap();
    lifecycle::open_package(dir, &person(), "Restore", "").unwrap();
    let refused = lifecycle::restore_baseline(dir, &person(), &as_built, &reviewed(dir)).unwrap_err();
    assert!(refused.contains("incomplete") || refused.contains("damaged"), "{refused}");
    std::fs::write(&object, &good).unwrap();
    assert!(lifecycle::restore_baseline(dir, &cli(), &as_built, &reviewed(dir)).is_err(), "a person's act");
    lifecycle::restore_baseline(dir, &person(), &as_built, &reviewed(dir)).unwrap();
    assert_eq!(rev(dir).content, b0.content);

    // A hostile archive is refused with nothing written.
    let out = tempfile::tempdir().unwrap();
    let hostile = out.path().join("hostile.zip");
    {
        use std::io::Write;
        let mut w = zip::ZipWriter::new(std::fs::File::create(&hostile).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        w.start_file("ecad-archive.json", o).unwrap();
        w.write_all(br#"{"format":"electric-studio-archive","version":1,"program":"x","created":"x","revision":"x","entries":{}}"#).unwrap();
        w.start_file("../escape.json", o).unwrap();
        w.write_all(b"{}").unwrap();
        w.finish().unwrap();
    }
    let target = out.path().join("target");
    assert!(ecad_editor::archive::restore(&hostile, &target).is_err());
    assert!(!target.exists() && !out.path().join("escape.json").exists());
    // An archive missing an object its baselines need is refused on restore, nothing left.
    let file = out.path().join("good.zip");
    ecad_editor::archive::archive(dir, &file).unwrap();
    let a = ecad_exchange::archive::read(&std::fs::read(&file).unwrap()).unwrap();
    let missing = format!("objects/{victim}");
    let mut kept: Vec<(String, Vec<u8>)> = a.files.into_iter().filter(|(n, _)| *n != missing).collect();
    kept.sort();
    let partial = out.path().join("partial.zip");
    std::fs::write(&partial, ecad_exchange::archive::write(&kept, &a.manifest.revision, "now").unwrap()).unwrap();
    let refused = ecad_editor::archive::restore(&partial, &out.path().join("partial")).unwrap_err();
    assert!(refused.contains("missing") || refused.contains("incomplete"), "{refused}");
    assert!(!out.path().join("partial").exists());
}

fn approve_and_release(dir: &Path) -> lc::BaselineRef {
    let (_, comparison) = lifecycle::package_report(dir, &Quiet).unwrap();
    lifecycle::approve_package(dir, &person(), &reviewed(dir), &comparison.impact.digest).unwrap();
    lifecycle::release(dir, &person(), &reviewed(dir), &BaselineOptions::default()).unwrap().1
}

#[test]
fn s1_f01_f04_commissioning_conflicts_keep_pending_edits_and_invalidate_approval() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    releasable_conveyor(dir);
    initial_as_built(dir);
    lifecycle::open_package(dir, &person(), "A", "").unwrap();
    edit(dir, &[("edit_device", json!({ "tag": "-M1", "description": "Released A" }))]).unwrap();
    let a = approve_and_release(dir);
    lifecycle::open_package(dir, &person(), "B", "").unwrap();
    edit(dir, &[("edit_device", json!({ "tag": "-M1", "description": "Pending B" }))]).unwrap();
    let (_, comparison) = lifecycle::package_report(dir, &Quiet).unwrap();
    lifecycle::approve_package(dir, &person(), &reviewed(dir), &comparison.impact.digest).unwrap();
    let before = ecad_project::load(dir).unwrap();
    let deviations = lifecycle::prepare_deviations(
        dir,
        &person(),
        &a,
        vec![OpCall { op: "edit_device".into(), args: json!({ "tag": "-M1", "description": "Commissioned A" }) }],
    )
    .unwrap();
    let installed = lifecycle::confirm_installation(dir, &person(), &a, Some(&deviations), &reviewed(dir), "").unwrap();
    assert!(installed.unreconciled.as_deref().is_some_and(|s| s.contains("conflict")));
    assert_eq!(ecad_project::load(dir).unwrap(), before, "pending engineering must not be overwritten");
    let built = lifecycle::load_baseline(dir, &installed.reference).unwrap().1;
    assert_eq!(built.device_by_tag("-M1").unwrap().description, "Commissioned A");
    let package = lc::open_package(dir).unwrap().unwrap();
    assert_eq!(package.status, PackageStatus::Proposed);
    assert!(package.approval.is_none());
    assert_eq!(package.base, installed.reference);
    assert!(state::verify(dir, &Quiet).unwrap().clean());
}

#[test]
fn s1_f02_f05_withdrawn_and_superseded_releases_never_install() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    releasable_conveyor(dir);
    initial_as_built(dir);
    let p = lifecycle::open_package(dir, &person(), "A", "").unwrap();
    edit(dir, &[("edit_device", json!({ "tag": "-M1", "description": "A1" }))]).unwrap();
    let a1 = approve_and_release(dir);
    lifecycle::reopen_package(dir, &person(), &p.id, &reviewed(dir)).unwrap();
    edit(dir, &[("edit_device", json!({ "tag": "-M1", "description": "A2" }))]).unwrap();
    let a2 = approve_and_release(dir);
    assert!(lifecycle::confirm_installation(dir, &person(), &a1, None, &reviewed(dir), "").is_err());
    lifecycle::open_package(dir, &person(), "B", "").unwrap();
    edit(dir, &[("edit_device", json!({ "tag": "-M1", "description": "B" }))]).unwrap();
    let b = approve_and_release(dir);
    let installed = lifecycle::confirm_installation(dir, &person(), &b, None, &reviewed(dir), "").unwrap();
    assert!(lifecycle::confirm_installation(dir, &person(), &a2, None, &reviewed(dir), "").is_err());
    assert_eq!(lc::latest_as_built(dir).unwrap().unwrap().1, installed.reference);
    assert!(lifecycle::status(dir).unwrap().awaiting_installation.is_empty());
}

#[test]
fn s1_f03_cancel_review_cannot_target_another_package_at_same_engineering_revision() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    releasable_conveyor(dir);
    initial_as_built(dir);
    lifecycle::open_package(dir, &person(), "A", "").unwrap();
    let old = reviewed(dir);
    lifecycle::cancel_package(dir, &person(), &reviewed(dir)).unwrap();
    let next = lifecycle::open_package(dir, &person(), "B", "").unwrap();
    assert_eq!(old.revision, rev(dir));
    assert!(lifecycle::cancel_package(dir, &person(), &old).unwrap_err().contains("review it again"));
    assert_eq!(lc::open_package(dir).unwrap().unwrap().id, next.id);
}

#[test]
fn s1_f06_archive_never_truncates_a_preexisting_temporary_file_or_destination() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("project");
    std::fs::create_dir(&dir).unwrap();
    releasable_conveyor(&dir);
    initial_as_built(&dir);
    let archive = tmp.path().join("snapshot.zip");
    let old_temp = archive.with_extension("ecad-archive-new");
    std::fs::write(&old_temp, b"sentinel").unwrap();
    ecad_editor::archive::archive(&dir, &archive).unwrap();
    assert_eq!(std::fs::read(&old_temp).unwrap(), b"sentinel");
    let original = std::fs::read(&archive).unwrap();
    assert!(ecad_editor::archive::archive(&dir, &archive).is_err());
    assert_eq!(std::fs::read(&archive).unwrap(), original);
    #[cfg(unix)]
    {
        let target = tmp.path().join("linked");
        let empty = tmp.path().join("empty");
        std::fs::create_dir(&empty).unwrap();
        std::os::unix::fs::symlink(&empty, &target).unwrap();
        assert!(ecad_editor::archive::restore(&archive, &target).is_err());
        assert_eq!(std::fs::read_dir(empty).unwrap().count(), 0);
    }
}

#[test]
fn s1_f07_baseline_dependencies_are_derived_from_pinned_revision_not_inventory() {
    use ecad_model::product::{Asset, LibraryId, Object, Pin, revision_bytes};
    use ecad_model::{Command, Part};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut p = ecad_model::conveyor::conveyor().unwrap();
    let asset = Object::new(b"historical datasheet".to_vec());
    let asset_hash = asset.name();
    let mut product = Part::new("HISTORICAL-PART");
    product.assets.push(Asset {
        role: "datasheet".into(),
        name: "history.pdf".into(),
        sha256: asset_hash.clone(),
        size: asset.bytes().len() as u64,
    });
    let pinned = Object::new(revision_bytes(&product).unwrap());
    let pin_hash = pinned.name();
    product.assets.clear();
    product.pin = Some(Pin { library: LibraryId::new(), library_name: "Fixture".into(), revision: pin_hash.clone() });
    let id = product.id;
    p.apply(Command::AddPart(product)).unwrap();
    p.apply(Command::AddObjects([(asset_hash.clone(), asset), (pin_hash, pinned)].into_iter().collect())).unwrap();
    ecad_project::save(&p, dir).unwrap();
    let (mut baseline, _) = lifecycle::create_baseline(dir, &person(), &BaselineOptions::default()).unwrap();
    assert!(baseline.objects.contains_key(&asset_hash), "the asset is referenced only by the pinned revision");
    p.apply(Command::RemovePart(id)).unwrap();
    ecad_project::save(&p, dir).unwrap();
    assert!(baseline.objects.remove(&asset_hash).is_some());
    let integrity = lc::verify_baseline(dir, &baseline, false).unwrap();
    assert!(!integrity.complete());
    assert!(integrity.record.iter().any(|s| s.contains("undeclared required object")));
    // Model a self-consistent manifest whose baseline inventory omits a real dependency.
    state::commit_workflow(dir, vec![baseline.file().unwrap()]).unwrap();
    assert!(state::verify(dir, &Quiet).unwrap().clean());
    assert!(lc::roots(dir).is_err(), "cleanup must not trust the omitted dependency");
    assert!(dir.join("objects").join(&asset_hash).exists());
    // Repack the forged committed folder with valid outer hashes but without the omitted asset.
    let mut entries: Vec<(String, Vec<u8>)> = files(dir)
        .into_iter()
        .map(|(path, bytes)| (path.to_string_lossy().replace('\\', "/"), bytes))
        .filter(|(path, _)| ecad_exchange::archive::allowed(path) && path != &format!("objects/{asset_hash}"))
        .collect();
    entries.sort();
    let output = tempfile::tempdir().unwrap();
    let archive = output.path().join("forged.zip");
    let bytes = ecad_exchange::archive::write(&entries, &rev(dir).to_string(), "now").unwrap();
    std::fs::write(&archive, bytes).unwrap();
    let target = output.path().join("restored");
    assert!(ecad_editor::archive::restore(&archive, &target).is_err());
    assert!(!target.exists());
}

#[test]
fn s1_f08_underlay_three_way_conflicts_never_overwrite_pending_geometry() {
    use ecad_model::underlay::{Underlay, UnderlayShapes, Units, UnitsFrom};
    use ecad_model::{Command, Point};
    let mut base = ecad_model::sample::start_circuit().unwrap();
    let page = *base.pages.keys().next().unwrap();
    let underlay = Underlay {
        source: "base.dxf".into(),
        shapes: std::sync::Arc::new(UnderlayShapes::default()),
        at: Point::new(0.0, 0.0),
        scale: 1.0,
        visible: true,
        units: Units::Millimetres,
        units_from: UnitsFrom::Assumed,
    };
    base.apply(Command::SetUnderlay { page, underlay: Some(Box::new(underlay.clone())) }).unwrap();
    let mut ours = base.clone();
    let mut theirs = base.clone();
    let mut modified = underlay;
    modified.source = "pending.dxf".into();
    ours.apply(Command::SetUnderlay { page, underlay: Some(Box::new(modified)) }).unwrap();
    theirs.apply(Command::SetUnderlay { page, underlay: None }).unwrap();
    let (result, conflicts) = lifecycle::merge3(&base, &ours, &theirs).unwrap();
    assert_eq!(result, ours);
    assert!(conflicts.iter().any(|c| c.contains("underlay")));
}

#[test]
fn s1_f09_dirty_editor_cannot_confirm_a_lifecycle_transition() {
    use ecad_editor::session::{Session, UiEvent};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    releasable_conveyor(dir);
    initial_as_built(dir);
    lifecycle::open_package(dir, &person(), "A", "").unwrap();
    let mut s = Session::open(dir).unwrap();
    s.handle(UiEvent::ReviewCancelPackage);
    assert!(s.frame(None, [0, 0, 0]).lifecycle.review.is_some());
    s.handle(UiEvent::Structure { op: "add_section".into(), args: json!({ "designation": "=PENDING" }) });
    assert!(s.editor().is_dirty());
    let pending = s.editor().project().clone();
    s.handle(UiEvent::ConfirmLifecycle);
    assert!(s.editor().is_dirty());
    assert_eq!(s.editor().project(), &pending);
    assert!(lc::open_package(dir).unwrap().is_some());
}

#[test]
fn scoped_numbering_requires_an_open_package_and_invalidates_approval() {
    use ecad_model::numbering::TagScope;
    use ecad_model::renumber::Scope;

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    releasable_conveyor(dir);
    let (released, installed) = initial_as_built(dir);
    let original = ecad_project::load(dir).unwrap();
    let migrate = |mut project: Project| {
        let preview = project.preview_renumbering(Scope::TagScope(TagScope::Section)).unwrap();
        project.apply_renumbering(&preview).unwrap();
        project
    };
    let before = files(dir);
    assert!(matches!(ecad_project::save(&migrate(original.clone()), dir), Err(ProjectError::PackageRequired(_))));
    assert_eq!(files(dir), before);

    lifecycle::open_package(dir, &person(), "Number by section", "").unwrap();
    edit(dir, &[("edit_device", json!({ "tag": "-M1", "description": "Updated motor" }))]).unwrap();
    let (_, review) = lifecycle::package_report(dir, &Quiet).unwrap();
    lifecycle::approve_package(dir, &person(), &reviewed(dir), &review.impact.digest).unwrap();
    let legacy_format = ecad_project::format_of(dir).unwrap();
    let pre_migration = ecad_project::load(dir).unwrap();
    let migrated = migrate(pre_migration.clone());
    ecad_project::save(&migrated, dir).unwrap();
    assert_eq!(ecad_project::format_of(dir).unwrap(), 4);
    let backup = dir.join(".ecad/backup-before-format-4");
    assert_eq!(ecad_project::format_of(&backup).unwrap(), legacy_format);
    assert_eq!(ecad_project::load(&backup).unwrap(), pre_migration);
    assert_eq!(lc::open_package(dir).unwrap().unwrap().status, PackageStatus::Proposed);
    assert_eq!(lifecycle::load_baseline(dir, &installed).unwrap().1, original);
    let (record, _) = lc::read_baseline(dir, &released.id).unwrap();
    assert!(lc::verify_baseline(dir, &record, false).unwrap().complete());

    let restored = tempfile::tempdir().unwrap();
    let archive = restored.path().join("project.zip");
    let target = restored.path().join("project");
    ecad_editor::archive::archive(dir, &archive).unwrap();
    ecad_editor::archive::restore(&archive, &target).unwrap();
    assert_eq!(ecad_project::load(&target).unwrap(), migrated);
    assert_eq!(lifecycle::load_baseline(&target, &installed).unwrap().1, original);
}
