#![allow(clippy::unwrap_used)]

use ecad_model::generation::plan_template_page;
use ecad_model::templates::{Configuration, Instance, instantiate, standard};
use ecad_model::{Command, Endpoint, History, NodeEntry, NodeId, NodeKind, Page, Point, Project, Sheet};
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
    assert_eq!(plan.undrawn_wires.len(), 6);

    let mut history = History::new();
    history.execute(&mut project, "Place circuit", Command::Batch(plan.commands)).unwrap();
    assert_eq!(project.pages_in_order().iter().map(|page| page.name.as_str()).collect::<Vec<_>>(), ["7", "7a", "8"]);
    assert_eq!(project.pages[&existing.id], existing);
    assert_eq!(project.pages[&next.id], next);
    assert_eq!(project.functions.len(), 4);
    assert_eq!(project.connections.len(), 6);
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
    let (mut project, _, existing, _) = starter();
    for symbol in ecad_model::library::iec() {
        project.apply(Command::AddSymbol(symbol)).unwrap();
    }
    let plan = plan_template_page(&project, INSTANCE, Some(existing.id)).unwrap();
    assert!(plan.commands.iter().all(|command| !matches!(command, Command::AddSymbol(_))));
}
