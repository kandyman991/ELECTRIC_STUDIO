#![allow(clippy::unwrap_used)]

use ecad_model::generation::{
    OverrideTarget, plan_override, plan_regeneration, plan_template_page, plan_undrawn_on_page,
};
use ecad_model::templates::{Configuration, Instance, instantiate, standard};
use ecad_model::{
    Command, DeviceId, Endpoint, Function, FunctionId, History, NodeEntry, NodeId, NodeKind, Page, Point, Project,
    Rotation, Sheet, SymbolId,
};
use std::collections::BTreeMap;
use uuid::Uuid;

const INSTANCE: Uuid = Uuid::from_u128(41);

fn starter() -> (Project, Instance, Page, Page) {
    let mut project = Project::new("Generation");
    let existing = Page::new("7", ecad_model::PAGE_STEP);
    let next = Page::new("8", 2 * ecad_model::PAGE_STEP);
    for page in [&existing, &next] {
        project.apply(Command::AddPage(page.clone())).unwrap();
    }
    let template = standard::get("iec.dol", 1).unwrap();
    let mut configuration = Configuration::default();
    for (index, port) in template.ports.keys().enumerate() {
        let id = NodeId(Uuid::from_u128(index as u128 + 1));
        project.apply(Command::AddNode(NodeEntry::new(id, NodeKind::Potential, port))).unwrap();
        configuration.ports.insert(port.clone(), Endpoint::Node(id));
    }
    let (command, instance) = instantiate(&project, template, INSTANCE, configuration).unwrap();
    project.apply(command).unwrap();
    (project, instance, existing, next)
}

#[test]
fn template_placement_is_deterministic_incremental_and_undoable() {
    let (mut project, instance, existing, next) = starter();
    let before = project.content_hash().unwrap();
    let netlist = project.netlist();
    let number = project.undrawn[&instance.wire_id("w005")].wire_number.clone();
    let plan = plan_template_page(&project, INSTANCE, Some(existing.id)).unwrap();
    assert_eq!(plan, plan_template_page(&project, INSTANCE, Some(existing.id)).unwrap());
    assert!(plan.undrawn_wires.is_empty(), "{:?}", plan.undrawn_wires);

    let mut history = History::new();
    history.execute(&mut project, "Place circuit", Command::Batch(plan.commands)).unwrap();
    assert_eq!(project.pages_in_order().iter().map(|page| page.name.as_str()).collect::<Vec<_>>(), ["7", "7a", "8"]);
    assert_eq!(project.pages[&existing.id], existing);
    assert_eq!(project.pages[&next.id], next);
    assert_eq!(project.functions.len(), 10);
    assert_eq!(project.connections.len(), 12);
    assert_eq!(project.connections[&instance.wire_id("w005")].wire_number, number);
    assert_eq!(project.netlist(), netlist);
    assert!(plan_template_page(&project, INSTANCE, Some(existing.id)).unwrap().commands.is_empty());

    let generated = project.content_hash().unwrap();
    history.undo(&mut project).unwrap();
    assert_eq!(project.content_hash().unwrap(), before);
    history.redo(&mut project).unwrap();
    assert_eq!(project.content_hash().unwrap(), generated);

    let id = *project.functions.keys().next().unwrap();
    let position = Point::new(220.0, 110.0);
    project.apply(Command::Move { id, to: position }).unwrap();
    assert!(plan_template_page(&project, INSTANCE, Some(existing.id)).unwrap().commands.is_empty());
    assert_eq!(project.functions[&id].position, position);
}

#[test]
fn generation_reports_space_and_missing_terminals_without_changing_the_project() {
    let (mut project, instance, existing, _) = starter();
    project.apply(Command::SetSheet(Sheet { width: 120.0, ..project.sheet })).unwrap();
    let before = project.content_hash().unwrap();
    let error = plan_template_page(&project, INSTANCE, Some(existing.id)).unwrap_err();
    assert!(error.to_string().contains("do not fit"), "{error}");
    assert_eq!(project.content_hash().unwrap(), before);

    let (mut project, _, existing, _) = starter();
    project.apply(Command::RemoveWire(instance.wire_id("w005"))).unwrap();
    project.apply(Command::RemoveTerminal(instance.terminal_id("forward", "t1"))).unwrap();
    let before = project.content_hash().unwrap();
    let error = plan_template_page(&project, INSTANCE, Some(existing.id)).unwrap_err();
    assert!(error.to_string().contains("missing terminal"), "{error}");
    assert_eq!(project.content_hash().unwrap(), before);
}

#[test]
fn generation_reuses_matching_library_symbols() {
    let (mut project, instance, existing, _) = starter();
    for symbol in ecad_model::library::iec() {
        project.apply(Command::AddSymbol(symbol)).unwrap();
    }
    let Endpoint::Node(node) = instance.configuration.ports["L1"] else { unreachable!() };
    let prior = Function {
        id: FunctionId::new(),
        device: DeviceId::NONE,
        node: Some(node),
        symbol: SymbolId::new("iec.supply"),
        page: existing.id,
        position: Point::new(72.0, 100.0),
        rotation: Rotation::R0,
        mirrored: false,
        designations: BTreeMap::new(),
        terminals: BTreeMap::new(),
        properties: BTreeMap::new(),
    };
    project.apply(Command::Place(prior.clone())).unwrap();
    let plan = plan_template_page(&project, INSTANCE, Some(existing.id)).unwrap();
    assert!(plan.commands.iter().all(|command| !matches!(command, Command::AddSymbol(_))));
    project.apply(Command::Batch(plan.commands)).unwrap();
    assert_eq!(project.functions_on(existing.id).collect::<Vec<_>>(), vec![&prior]);
    let continuation =
        project.drawings_of_node(node).find(|drawing| ecad_model::generation::is_continuation(drawing)).unwrap();
    assert_ne!(continuation.page, prior.page);
    let wire = &project.connections[&instance.wire_id("w004")];
    assert_eq!(wire.from.function, continuation.id);
    assert_eq!(project.functions[&wire.to.function].page, continuation.page);
}

#[test]
fn scoped_regeneration_preserves_a_move_a_wire_number_and_a_deleted_representation() {
    let (mut project, instance, existing, _) = starter();
    let plan = plan_template_page(&project, INSTANCE, Some(existing.id)).unwrap();
    project.apply(Command::Batch(plan.commands)).unwrap();
    assert!(plan_regeneration(&project, INSTANCE).unwrap().commands.is_empty());

    let drawing_of = |p: &Project, device| p.functions_of(device).next().unwrap().id;
    let motor = drawing_of(&project, instance.device_id("motor"));
    let protector = drawing_of(&project, instance.device_id("protector"));
    let wire = instance.wire_id("w005");
    let number = "W100".to_owned();
    let pinned = Point::new(220.0, 110.0);
    let original_protector = project.functions[&protector].position;
    let sheet = Sheet { origin: Point::new(4.0, 0.0), ..project.sheet };
    project
        .apply(Command::Batch(vec![
            Command::Move { id: motor, to: pinned },
            Command::SetWireNumber { id: wire, number: Some(number.clone()) },
            Command::SetSheet(sheet),
        ]))
        .unwrap();
    let plan = plan_regeneration(&project, INSTANCE).unwrap();
    assert!(plan.notes.is_empty(), "{:?}", plan.notes);
    project.apply(Command::Batch(plan.commands)).unwrap();
    assert_eq!(project.functions[&motor].position, pinned);
    assert_eq!(project.functions[&protector].position, original_protector.offset(Point::new(4.0, 0.0)));
    assert_eq!(project.connections[&wire].wire_number.as_deref(), Some(number.as_str()));

    let nets = project.netlist();
    project.apply(Command::UnplaceRepresentation(motor)).unwrap();
    assert_eq!(project.netlist(), nets);
    assert!(project.devices.contains_key(&instance.device_id("motor")));
    let loaded: Project = serde_json::from_slice(&serde_json::to_vec(&project).unwrap()).unwrap();
    let plan = plan_regeneration(&loaded, INSTANCE).unwrap();
    assert!(plan.notes.contains(&format!("Drawing {} has a deletion override", motor.0)));
    project.apply(Command::Batch(plan.commands)).unwrap();
    assert!(!project.functions.contains_key(&motor));
    assert_eq!(project.netlist(), nets);

    let restored = plan_override(&project, INSTANCE, OverrideTarget::Drawing(motor), false).unwrap();
    project.apply(Command::Batch(restored.commands)).unwrap();
    assert!(project.functions.contains_key(&motor));
    let affected_wire = instance.wire_id("w006");
    let restored = plan_override(&project, INSTANCE, OverrideTarget::Wire(affected_wire), false).unwrap();
    project.apply(Command::Batch(restored.commands)).unwrap();
    assert!(project.connections.contains_key(&affected_wire));
    assert_eq!(project.netlist(), nets);

    let detached = plan_override(&project, INSTANCE, OverrideTarget::Drawing(motor), true).unwrap();
    project.apply(Command::Batch(detached.commands)).unwrap();
    assert!(!project.is_generated_drawing(motor));
    let manual = project.functions[&motor].clone();
    let refreshed = plan_regeneration(&project, INSTANCE).unwrap();
    project.apply(Command::Batch(refreshed.commands)).unwrap();
    assert_eq!(project.functions[&motor], manual);
    assert_eq!(project.netlist(), nets);
}

#[test]
fn a_page_preview_draws_existing_wires_by_endpoint_and_keeps_their_ids() {
    let mut project = ecad_model::sample::start_circuit().unwrap();
    let page = ecad_model::sample::PAGE_1;
    let wire = project.connections_on(page).next().unwrap().clone();
    let netlist = project.netlist();
    project.apply(Command::UndrawWire(wire.id)).unwrap();
    let plan = plan_undrawn_on_page(&project, page).unwrap();
    assert_eq!(plan.commands.len(), 1);
    project.apply(Command::Batch(plan.commands)).unwrap();
    assert_eq!(project.netlist(), netlist);
    assert_eq!(project.connections[&wire.id].wire_number, wire.wire_number);
    assert!(plan_undrawn_on_page(&project, page).unwrap().commands.is_empty());
}
