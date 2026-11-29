//! M8 acceptance: the conveyor's machine structure (docs/ROADMAP.md): sections and locations
//! as the roadmap lists them, every device assigned, full designations in reports, location
//! boxes linked, renaming `=CONV.DRV` previewed and changing nothing until confirmed, and a
//! proposal from tag prefixes on the schematic-first version giving the same tree. Then the
//! regressions: identity, save, reopen and undo, projects without structure, relabelling and
//! reassignment impact, safety classification and bypass attempts, invalid trees, unrelated
//! files kept, and the same answers from the desktop session, the CLI, MCP and the reports.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test-only file

use ecad_editor::change::{self, Actor, Confirmations, OpCall};
use ecad_editor::registry;
use ecad_editor::session::{Session, UiEvent};
use ecad_model::conveyor::{ASSIGNMENTS, LOCATIONS, SECTIONS, conveyor, schematic_first};
use ecad_model::{Command, Project};
use ecad_project::state::{self, Quiet};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

fn saved(p: &Project) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    ecad_project::save(p, tmp.path()).unwrap();
    tmp
}

fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    ecad_project::store::project_files(dir)
        .unwrap()
        .into_iter()
        .map(|n| {
            let b = std::fs::read(dir.join(&n)).unwrap();
            (n, b)
        })
        .collect()
}

fn changed(a: &BTreeMap<String, Vec<u8>>, b: &BTreeMap<String, Vec<u8>>) -> Vec<String> {
    let names: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    names.into_iter().filter(|n| a.get(*n) != b.get(*n)).cloned().collect()
}

fn assistant() -> Actor {
    Actor::Assistant { client: "test-client".into(), client_version: "1".into(), session: "s".into() }
}

fn op(name: &str, args: Value) -> OpCall {
    OpCall { op: name.into(), args }
}

fn status(s: &Session) -> String {
    s.frame(None, [0, 0, 0]).status
}

fn structure(s: &mut Session, name: &str, args: Value) {
    s.handle(UiEvent::Structure { op: name.into(), args });
}

/// Sections and locations as designations, and each device's (tag, section, location).
type Tree = (Vec<String>, Vec<String>, Vec<(String, String, String)>);

/// The tree as designation paths, and each device's (tag, section, location) by designation.
fn tree(p: &Project) -> Tree {
    let sections = p.sections_in_order().iter().map(|(_, s)| p.section_designation(s.id)).collect();
    let locations = p.locations_in_order().iter().map(|(_, l)| p.location_designation(l.id)).collect();
    let mut devices: Vec<(String, String, String)> = p
        .devices
        .values()
        .map(|d| {
            (
                d.tag.clone(),
                d.section.map(|s| p.section_designation(s)).unwrap_or_default(),
                d.location.map(|l| p.location_designation(l)).unwrap_or_default(),
            )
        })
        .collect();
    devices.sort();
    (sections, locations, devices)
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

/// The checks' findings, but for the one the conveyor has on purpose (M9, F07): its legacy
/// safety products' data, never verified by a person.
fn findings(p: &ecad_model::Project) -> Vec<String> {
    ecad_rules::check(p)
        .into_iter()
        .filter(|c| {
            !(c.rule == "unverified-data"
                && (c.message.contains("Example EX-ES-2NC") || c.message.contains("Example EX-SR-2CH")))
        })
        .map(|c| c.message)
        .collect()
}

#[test]
fn the_conveyor_has_the_roadmap_structure_and_every_device_is_assigned() {
    let p = conveyor().unwrap();
    let (sections, locations, devices) = tree(&p);
    assert_eq!(sections, SECTIONS.iter().map(|(d, ..)| format!("={d}")).collect::<Vec<_>>());
    assert_eq!(locations, LOCATIONS.iter().map(|(d, ..)| format!("+{d}")).collect::<Vec<_>>());
    assert_eq!(devices.len(), 20);
    for (tag, section, location) in &devices {
        let want = ASSIGNMENTS.iter().find(|(t, ..)| t == tag).unwrap_or_else(|| panic!("{tag} not in the roadmap"));
        assert_eq!((section.as_str(), location.as_str()), (&*format!("={}", want.1), &*format!("+{}", want.2)));
    }
    let k1 = p.device_by_tag("-K1").unwrap().id;
    assert_eq!(p.full_designation(k1), "=CONV.DRV+CAB.P-K1");
    // =SAF is safety-related, so its devices are, with no marking of their own.
    let saf = p.section_by_designation("=SAF").unwrap();
    assert!(p.section(saf).unwrap().safety_related);
    assert!(p.safety_related.is_empty());
    let safe: Vec<String> = p.safety_devices().iter().map(|d| p.device(*d).unwrap().tag.clone()).collect();
    assert_eq!(sorted(safe), ["-K3", "-S0"]);
    // Location boxes refer to locations: each box with a `+` label is linked to it.
    assert!(!p.boxes.is_empty());
    for b in p.boxes.values() {
        let l = b.location.unwrap_or_else(|| panic!("box {} not linked", b.label));
        assert_eq!(p.location_designation(l), b.label);
        assert_eq!(p.box_label(b), b.label);
    }
    // Clean: no device outside its box's location, none unassigned.
    let checks = findings(&p);
    assert!(checks.is_empty(), "{checks:?}");
    // Reports print full designations.
    let bom = ecad_reports::csv(&p, "bom").unwrap().unwrap();
    assert!(bom.contains("=CONV.DRV+CAB.P-K1 =CONV.DRV+CAB.P-K2"), "{bom}");
    let wires = ecad_reports::wire_list(&p).unwrap();
    assert!(wires.iter().any(|w| w.from_tag == "=CONV.DRV+CAB.P-K1" || w.to_tag == "=CONV.DRV+CAB.P-K1"));
    assert!(ecad_reports::plc_io_list(&p).iter().all(|r| r.card == "=CTRL+CAB.P-A1"));
}

#[test]
fn renaming_conv_drv_previews_the_relabelling_and_changes_nothing_until_confirmed() {
    let p = conveyor().unwrap();
    let tmp = saved(&p);
    let dir = tmp.path();
    let before_files = files(dir);
    let mut s = Session::open(dir).unwrap();
    structure(&mut s, "rename_section", json!({ "section": "=CONV.DRV", "name": "DRIVE" }));
    let preview = s.frame(None, [0, 0, 0]).structure_change.expect("previewed");
    let relabelled: Vec<(String, String, String)> = preview.relabelled.clone();
    let want: Vec<&str> = ["-K1", "-K2", "-M1", "-Q1", "-X2"].to_vec();
    assert_eq!(sorted(relabelled.iter().map(|r| r.0.clone()).collect()), want);
    assert!(relabelled.contains(&("-K1".into(), "=CONV.DRV+CAB.P-K1".into(), "=CONV.DRIVE+CAB.P-K1".into())));
    assert!(relabelled.contains(&("-M1".into(), "=CONV.DRV+CONV.DRV-M1".into(), "=CONV.DRIVE+CONV.DRV-M1".into())));
    assert!(preview.structure.contains(&("renamed".into(), "=CONV.DRV".into(), "=CONV.DRIVE".into())));
    // Nothing changed: the project, the undo history and the folder.
    assert_eq!(s.editor().project(), &p);
    assert_eq!(s.editor().undo_label(), None);
    s.handle(UiEvent::CancelStructureChange);
    assert!(s.frame(None, [0, 0, 0]).structure_change.is_none());
    assert_eq!(s.editor().project(), &p);
    s.handle(UiEvent::Save);
    assert_eq!(files(dir), before_files);
    // Confirmed: one undo step; identities, wires, drawings and other devices as they were.
    structure(&mut s, "rename_section", json!({ "section": "=CONV.DRV", "name": "DRIVE" }));
    s.handle(UiEvent::ConfirmStructureChange);
    assert_eq!(status(&s), "Rename section: 5 devices relabelled");
    let q = s.editor().project().clone();
    let drv = p.section_by_designation("=CONV.DRV").unwrap();
    assert_eq!(q.section_by_designation("=CONV.DRIVE"), Some(drv), "same identity");
    assert_eq!(
        (&q.devices, &q.functions, &q.connections, &q.terminals),
        (&p.devices, &p.functions, &p.connections, &p.terminals)
    );
    assert_eq!(q.full_designation(q.device_by_tag("-K1").unwrap().id), "=CONV.DRIVE+CAB.P-K1");
    assert_eq!(q.full_designation(q.device_by_tag("-K3").unwrap().id), "=SAF+CAB.P-K3", "unrelated");
    s.handle(UiEvent::Save);
    assert_eq!(changed(&before_files, &files(dir)), ["structure.json"], "only the structure file");
    for page in p.pages_in_order() {
        assert_eq!(
            ecad_view::page_dxf(&p, page.id).unwrap(),
            ecad_view::page_dxf(&q, page.id).unwrap(),
            "page {}",
            page.name
        );
    }
    assert_eq!(ecad_project::load(dir).unwrap(), q, "reopens the same");
    s.handle(UiEvent::Key { key: ecad_editor::KeyName::Undo });
    assert_eq!(s.editor().project(), &p);
    s.handle(UiEvent::Save);
    assert_eq!(files(dir), before_files, "undo restores the files byte for byte");
    // A preview made stale by another edit is refused.
    structure(&mut s, "rename_section", json!({ "section": "=CONV.DRV", "name": "DRIVE" }));
    structure(&mut s, "edit_section", json!({ "section": "=PWR", "description": "Supply" }));
    assert!(s.frame(None, [0, 0, 0]).structure_change.is_none(), "a new edit replaces the preview");
    structure(&mut s, "rename_section", json!({ "section": "=CONV.DRV", "name": "DRIVE" }));
    s.handle(UiEvent::AddPage);
    s.handle(UiEvent::ConfirmStructureChange);
    assert!(status(&s).contains("preview it again"), "{}", status(&s));
    assert_eq!(s.editor().project().section(drv).unwrap().name, "DRV");
}

#[test]
fn a_proposal_from_tag_prefixes_on_the_schematic_first_conveyor_gives_the_same_tree() {
    let machine = conveyor().unwrap();
    let hand = schematic_first().unwrap();
    assert!(hand.structure.is_empty());
    assert_eq!(hand.device_by_tag("=CONV.DRV+CAB.P-K1").map(|d| d.id), machine.device_by_tag("-K1").map(|d| d.id));
    let printed = |p: &Project| -> BTreeMap<ecad_model::DeviceId, String> {
        p.devices.keys().map(|d| (*d, p.full_designation(*d))).collect()
    };
    assert_eq!(printed(&hand), printed(&machine), "the same printed designations, as text");
    // The model's proposal.
    let proposal = hand.propose_structure();
    assert!(proposal.skipped.is_empty(), "{:?}", proposal.skipped);
    let mut built = hand.clone();
    built.apply(Command::Batch(proposal.commands.clone())).unwrap();
    assert_eq!(sorted(tree(&built).0), sorted(tree(&machine).0));
    assert_eq!(sorted(tree(&built).1), sorted(tree(&machine).1));
    assert_eq!(tree(&built).2, tree(&machine).2, "every device in the same section and location, same tag");
    assert_eq!(printed(&built), printed(&hand), "no printed designation changes");
    // Through the desktop session: previewed, then confirmed.
    let tmp = saved(&hand);
    let mut s = Session::open(tmp.path()).unwrap();
    structure(&mut s, "propose_structure", json!({}));
    let preview = s.frame(None, [0, 0, 0]).structure_change.unwrap();
    assert!(preview.relabelled.is_empty());
    assert_eq!(preview.renamed.len(), 20);
    assert!(preview.renamed.contains(&("=SAF+CAB.D-S0".into(), "-S0".into())));
    assert_eq!(s.editor().project(), &hand, "nothing until confirmed");
    s.handle(UiEvent::ConfirmStructureChange);
    assert_eq!(tree(s.editor().project()), tree(&built));
    // Through MCP: a proposal with the same result.
    let tmp = saved(&hand);
    let mut server = ecad_mcp::Server::open(tmp.path()).unwrap();
    server.handle(
        &json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } }),
    );
    let reply = server
        .handle(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "prepare_propose_structure", "arguments": {} } }))
        .unwrap();
    assert_eq!(reply["result"]["isError"], false, "{reply}");
    assert!(reply["result"]["structuredContent"]["impact"]["relabelled"].as_array().unwrap().is_empty());
}

#[test]
fn every_interface_gives_the_same_designations() {
    let p = conveyor().unwrap();
    let tmp = saved(&p);
    let dir = tmp.path();
    // The registry (MCP's and the CLI's tools).
    let d = registry::query(&p, "device_details", &json!({ "tag": "-K1" })).unwrap();
    assert_eq!(
        (d["designation"].as_str(), d["section"].as_str(), d["location"].as_str()),
        (Some("=CONV.DRV+CAB.P-K1"), Some("=CONV.DRV"), Some("+CAB.P"))
    );
    let by_designation = registry::query(&p, "device_details", &json!({ "tag": "=CONV.DRV+CAB.P-K1" })).unwrap();
    assert_eq!(by_designation["tag"], "-K1");
    let list = registry::query(&p, "list_structure", &json!({})).unwrap();
    let drv = list["sections"].as_array().unwrap().iter().find(|s| s["designation"] == "=CONV.DRV").unwrap();
    assert_eq!(drv["devices"], json!(["-K1", "-K2", "-M1", "-Q1", "-X2"]));
    let saf = list["sections"].as_array().unwrap().iter().find(|s| s["designation"] == "=SAF").unwrap();
    assert_eq!((saf["safety_related"].as_bool(), saf["marked_safety_related"].as_bool()), (Some(true), Some(true)));
    // MCP.
    let mut server = ecad_mcp::Server::open(dir).unwrap();
    server.handle(
        &json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } }),
    );
    let call = |server: &mut ecad_mcp::Server, name: &str, args: Value| {
        server.handle(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } })).unwrap()
    };
    let r = call(&mut server, "device_details", json!({ "tag": "-K1" }));
    assert_eq!(r["result"]["structuredContent"]["designation"], "=CONV.DRV+CAB.P-K1", "{r}");
    let r = call(&mut server, "list_structure", json!({}));
    assert_eq!(r["result"]["structuredContent"], list);
    // Reports, as the CLI prints them.
    let bom = ecad_reports::csv(&p, "bom").unwrap().unwrap();
    assert!(bom.contains("=SAF+CAB.D-S0"));
    // The desktop session: the inspector shows the designation of the selected drawing.
    let mut s = Session::open(dir).unwrap();
    s.handle(UiEvent::Resize { width: 1200.0, height: 900.0 });
    let k1 = p.device_by_tag("-K1").unwrap().id;
    let coil = p.functions_of(k1).find(|f| matches!(p.role(f.id), Ok(ecad_model::Role::Main))).unwrap();
    s.handle(UiEvent::ShowPage { id: coil.page });
    s.handle(UiEvent::Fit);
    let (x, y) = s.view().to_screen(coil.position);
    s.handle(UiEvent::PointerDown { x, y, button: ecad_editor::session::Button::Primary });
    s.handle(UiEvent::PointerUp { x, y, button: ecad_editor::session::Button::Primary });
    let Some(ecad_editor::session::SelectionInfo::Device {
        designation,
        section,
        installed_at,
        section_safety_related,
        ..
    }) = s.frame(None, [0, 0, 0]).selection
    else {
        panic!("the coil is selected")
    };
    assert_eq!(
        (designation.as_str(), section.as_str(), installed_at.as_str()),
        ("=CONV.DRV+CAB.P-K1", "=CONV.DRV", "+CAB.P")
    );
    assert!(!section_safety_related);
    let frame = s.frame(None, [0, 0, 0]);
    assert_eq!(frame.structure.sections.len(), 7);
    assert_eq!(frame.structure.locations.iter().find(|l| l.designation == "+CAB.D").unwrap().kind, "door");
}

#[test]
fn reassigning_a_device_is_a_relabelling_and_keeps_everything_else() {
    let p = conveyor().unwrap();
    let tmp = saved(&p);
    let dir = tmp.path();
    let before_files = files(dir);
    let mut s = Session::open(dir).unwrap();
    // Moving -Q1 to the door: previewed (its printed designation changes), then applied.
    structure(&mut s, "assign_device", json!({ "tag": "-Q1", "location": "+CAB.D" }));
    let preview = s.frame(None, [0, 0, 0]).structure_change.unwrap();
    assert_eq!(preview.relabelled, [("-Q1".into(), "=CONV.DRV+CAB.P-Q1".into(), "=CONV.DRV+CAB.D-Q1".into())]);
    s.handle(UiEvent::ConfirmStructureChange);
    let q = s.editor().project().clone();
    let q1 = p.device_by_tag("-Q1").unwrap().id;
    assert_eq!(q.device(q1).unwrap().location, q.location_by_designation("+CAB.D"));
    for (id, d) in &p.devices {
        if *id != q1 {
            assert_eq!(q.devices.get(id), Some(d), "{}", d.tag);
        }
    }
    assert_eq!(
        (&q.functions, &q.connections, &q.terminals, &q.boxes),
        (&p.functions, &p.connections, &p.terminals, &p.boxes)
    );
    // Drawn inside the plate's box? It isn't: -Q1 is on page 1 outside any box; the checks
    // stay clean. Moving -M1 out of its box's location is reported.
    assert!(findings(&q).is_empty(), "{:?}", findings(&q));
    s.handle(UiEvent::Save);
    assert_eq!(changed(&before_files, &files(dir)), ["devices.json"]);
    structure(&mut s, "assign_device", json!({ "tag": "-M1", "location": "+CAB.P" }));
    s.handle(UiEvent::ConfirmStructureChange);
    let checks = ecad_rules::check(s.editor().project());
    assert!(
        checks
            .iter()
            .any(|c| c.rule == "location-box-mismatch"
                && c.message == "-M1 is drawn in +CONV.DRV but installed at +CAB.P")
    );
    // A new section with nothing in it relabels nothing: no preview, one undo step.
    structure(&mut s, "add_section", json!({ "designation": "=CONV.DRV.AUX", "description": "Auxiliaries" }));
    assert!(s.frame(None, [0, 0, 0]).structure_change.is_none());
    assert_eq!(s.editor().undo_label(), Some("Add section"));
    assert!(s.editor().project().section_by_designation("=CONV.DRV.AUX").is_some());
}

#[test]
fn renaming_a_location_relabels_its_devices_and_its_boxes() {
    let p = conveyor().unwrap();
    let mut s = Session::open(saved(&p).path()).unwrap();
    structure(&mut s, "rename_location", json!({ "location": "+CAB.D", "name": "DOOR" }));
    let preview = s.frame(None, [0, 0, 0]).structure_change.unwrap();
    assert_eq!(preview.relabelled.len(), 6, "{:?}", preview.relabelled);
    // Pages 3, 4 and 5 have boxes showing +CAB.D: their drawings change.
    assert_eq!(preview.pages, ["3", "4", "5"]);
    s.handle(UiEvent::ConfirmStructureChange);
    let q = s.editor().project();
    let page3 = p.pages_in_order()[2].id;
    let dxf = ecad_view::page_dxf(q, page3).unwrap();
    assert!(dxf.contains("+CAB.DOOR"), "the box shows the location's new designation");
    assert!(q.boxes.values().all(|b| b.label != "+CAB.DOOR"), "the stored label is untouched: the box refers by id");
    // Unlinking keeps the box and its own text.
    let b = q.boxes.values().find(|b| b.page == page3).unwrap().clone();
    structure(&mut s, "link_location_box", json!({ "box": b.id.0.to_string(), "location": "" }));
    let q = s.editor().project();
    assert_eq!(q.box_label(&q.boxes[&b.id]), "+CAB.D");
    assert!(findings(q).is_empty(), "{:?}", findings(q));
}

#[test]
fn renaming_through_mcp_needs_the_relabelling_authorised_in_the_app() {
    let p = conveyor().unwrap();
    let tmp = saved(&p);
    let dir = tmp.path();
    let project = ecad_project::load(dir).unwrap();
    let base = change::adopt(dir, Actor::person()).unwrap();
    let cs = change::prepare(
        &project,
        base,
        assistant(),
        "",
        "",
        vec![op("rename_section", json!({ "section": "=CONV.DRV", "name": "DRIVE" }))],
    )
    .unwrap();
    change::save_proposal(dir, &cs).unwrap();
    let impact = change::preview(&project, &cs, &Quiet).unwrap();
    assert!(impact.relabelling() && impact.relabelled.len() == 5);
    assert!(change::check_confirmations(&cs, &impact, Confirmations { safety: true, global: false }).is_err());
    let mut s = Session::open(dir).unwrap();
    s.handle(UiEvent::ReviewProposal { id: cs.id.clone() });
    let review = s.frame(None, [0, 0, 0]).review.unwrap();
    assert!(review.needs_global_confirmation);
    assert!(review.affected.iter().any(|(what, before, after)| what.starts_with("designation")
        && before == "=CONV.DRV+CAB.P-K1"
        && after == "=CONV.DRIVE+CAB.P-K1"));
    s.handle(UiEvent::ApproveProposal { confirm_safety: true, confirm_global: false });
    assert!(status(&s).starts_with("Not applied"), "{}", status(&s));
    assert_eq!(ecad_project::load(dir).unwrap(), p);
    s.handle(UiEvent::ReviewProposal { id: cs.id.clone() });
    s.handle(UiEvent::ApproveProposal { confirm_safety: true, confirm_global: true });
    assert!(status(&s).starts_with("Applied"), "{}", status(&s));
    assert!(ecad_project::load(dir).unwrap().section_by_designation("=CONV.DRIVE").is_some());
    // An assistant's assignment that relabels needs it too.
    let project = ecad_project::load(dir).unwrap();
    let base = state::committed(dir).unwrap();
    let cs = change::prepare(
        &project,
        base,
        assistant(),
        "",
        "",
        vec![op("assign_device", json!({ "tag": "-K1", "section": "=CONV.OP" }))],
    )
    .unwrap();
    let impact = change::preview(&project, &cs, &Quiet).unwrap();
    assert!(!cs.scope.global() && impact.relabelling());
    assert!(
        change::check_confirmations(&cs, &impact, Confirmations { safety: true, global: false })
            .unwrap_err()
            .contains("relabels 1")
    );
}

#[test]
fn trusted_automation_never_relabels_or_weakens_safety() {
    let mut p = conveyor().unwrap();
    p.apply(Command::SetAutomation(ecad_model::policy::Automation {
        allowed: [ecad_model::policy::AutomationClass::Edit].into(),
    }))
    .unwrap();
    let tmp = saved(&p);
    let dir = tmp.path();
    let cli = Actor::Cli { user: "ci".into(), host: "h".into(), command: "ecad run".into(), version: "0".into() };
    let before = files(dir);
    for (name, args) in [
        ("rename_section", json!({ "section": "=CONV.DRV", "name": "DRIVE" })),
        ("assign_device", json!({ "tag": "-K1", "location": "+CAB.D" })),
        ("set_designation_convention", json!({ "order": "location-first" })),
        ("mark_section_safety", json!({ "section": "=SAF", "related": "no" })),
        ("assign_device", json!({ "tag": "-K3", "section": "=CTRL" })),
    ] {
        let e = change::automate(dir, name, &args, true, cli.clone()).unwrap_err();
        assert!(e.contains("outside any automation scope"), "{name}: {e}");
    }
    assert!(
        changed(&before, &files(dir)).iter().all(|f| f.starts_with("changes/") || f.starts_with(".ecad")),
        "refusals only"
    );
    assert_eq!(ecad_project::load(dir).unwrap(), p);
    // An edit that relabels nothing is within the Edit scope.
    let done =
        change::automate(dir, "add_location", &json!({ "designation": "+CAB.JB", "kind": "junction-box" }), true, cli)
            .unwrap();
    assert!(done.record.is_some());
    assert!(ecad_project::load(dir).unwrap().location_by_designation("+CAB.JB").is_some());
}

#[test]
fn an_assistant_cant_take_anything_out_of_safety_by_structure() {
    let p = conveyor().unwrap();
    let base = ecad_project::Revision { project: "p".into(), generation: 1, content: "c".into() };
    let refused = |ops: Vec<OpCall>| {
        let e = change::prepare(&p, base.clone(), assistant(), "", "", ops).unwrap_err();
        assert!(e.contains("safety classification"), "{e}");
    };
    // Moving a safety-related device out of =SAF, or into no section.
    refused(vec![op("assign_device", json!({ "tag": "-S0", "section": "=CONV.OP" }))]);
    refused(vec![op("assign_device", json!({ "tag": "-K3", "section": "" }))]);
    // Unmarking the section, directly or as a later step of the same change set.
    refused(vec![op("mark_section_safety", json!({ "section": "=SAF", "related": "no" }))]);
    refused(vec![
        op("add_section", json!({ "designation": "=SAF.ES" })),
        op("mark_section_safety", json!({ "section": "=SAF", "related": "no" })),
    ]);
    // Moving a sub-section out from under =SAF.
    let mut q = p.clone();
    let saf = q.section_by_designation("=SAF").unwrap();
    q.apply(Command::AddSection(ecad_model::structure::Section::new(ecad_model::SectionId::new(), "ES", Some(saf))))
        .unwrap();
    let es = q.section_by_designation("=SAF.ES").unwrap();
    let s0 = q.device_by_tag("-S0").unwrap().id;
    let at = q.device(s0).unwrap().location;
    q.apply(Command::AssignDevice { device: s0, section: Some(es), location: at }).unwrap();
    assert!(q.is_safety_related(s0));
    let e = change::prepare(
        &q,
        base.clone(),
        assistant(),
        "",
        "",
        vec![op("move_section", json!({ "section": "=SAF.ES", "parent": "=CONV" }))],
    )
    .unwrap_err();
    assert!(e.contains("-S0 would no longer be safety-related"), "{e}");
    // Removing a device safety-related through its section.
    refused(vec![op("delete_device", json!({ "tag": "-K3" }))]);
    // Moving into =SAF, marking a section and renaming =SAF don't weaken anything: allowed,
    // each a reviewed proposal with a safety impact.
    for ops in [
        vec![op("assign_device", json!({ "tag": "-Q0", "section": "=SAF" }))],
        vec![op("mark_section_safety", json!({ "section": "=CONV.DRV", "related": "yes" }))],
        vec![op("rename_section", json!({ "section": "=SAF", "name": "ESTOP" }))],
    ] {
        let cs = change::prepare(&p, base.clone(), assistant(), "", "", ops).unwrap();
        let impact = change::preview(&p, &cs, &Quiet).unwrap();
        assert!(impact.safety(), "{impact:?}");
    }
    // A person can unmark it, explicitly, after a preview that says what loses its
    // classification.
    let mut s = Session::open(saved(&p).path()).unwrap();
    structure(&mut s, "mark_section_safety", json!({ "section": "=SAF", "related": "no" }));
    let preview = s.frame(None, [0, 0, 0]).structure_change.unwrap();
    assert!(preview.notes.iter().any(|n| n.contains("-K3, -S0 would no longer be safety-related")), "{preview:?}");
    assert!(preview.safety.iter().any(|x| x.contains("=SAF")));
    assert!(s.editor().project().is_safety_related(s0));
    s.handle(UiEvent::ConfirmStructureChange);
    assert!(!s.editor().project().is_safety_related(s0));
}

#[test]
fn invalid_trees_circular_references_and_duplicates_are_refused_everywhere() {
    let p = conveyor().unwrap();
    let base = ecad_project::Revision { project: "p".into(), generation: 1, content: "c".into() };
    for (name, args, why) in [
        ("move_section", json!({ "section": "=CONV", "parent": "=CONV.DRV" }), "inside itself"),
        ("move_location", json!({ "location": "+CAB", "parent": "+CAB" }), "inside itself"),
        ("add_section", json!({ "designation": "=conv.drv" }), "already exists"),
        ("rename_section", json!({ "section": "=CONV.SEN", "name": "DRV" }), "already exists"),
        ("add_location", json!({ "designation": "+CAB.P" }), "already exists"),
        ("add_section", json!({ "designation": "=NOPE.X" }), "no section"),
        ("add_section", json!({ "designation": "=BAD NAME" }), "can't name"),
        ("remove_section", json!({ "section": "=CONV" }), "in use"),
        ("remove_section", json!({ "section": "=SAF" }), "in use"),
        ("remove_location", json!({ "location": "+CAB.D" }), "in use"),
        ("assign_device", json!({ "tag": "-K1", "section": "=NOPE" }), "no section"),
    ] {
        let e = registry::lower(&p, name, &args).unwrap_err();
        assert!(e.contains(why), "{name}: {e}");
        let e = change::prepare(&p, base.clone(), assistant(), "", "", vec![op(name, args.clone())]).unwrap_err();
        assert!(e.contains(why), "{name}: {e}");
    }
    let mut s = Session::open(saved(&p).path()).unwrap();
    structure(&mut s, "move_section", json!({ "section": "=CONV", "parent": "=CONV.DRV" }));
    assert!(status(&s).contains("inside itself"), "{}", status(&s));
    assert_eq!(s.editor().project(), &p);
    // Hand-edited files: a cycle, a duplicate designation, a missing parent, a device in a
    // section that doesn't exist. Each is refused with the file named.
    let tmp = saved(&p);
    let dir = tmp.path();
    let text = std::fs::read_to_string(dir.join("structure.json")).unwrap();
    let mut file: Value = serde_json::from_str(&text).unwrap();
    let conv = file["sections"].as_array().unwrap().iter().position(|s| s["name"] == "CONV").unwrap();
    let drv = file["sections"][3]["id"].clone();
    for (label, edit) in [
        ("cycle", Box::new(|f: &mut Value| f["sections"][conv]["parent"] = drv.clone()) as Box<dyn Fn(&mut Value)>),
        ("duplicate", Box::new(|f: &mut Value| f["sections"][1]["name"] = json!("pwr"))),
        (
            "missing parent",
            Box::new(|f: &mut Value| f["sections"][3]["parent"] = json!(ecad_model::SectionId::new().0.to_string())),
        ),
        ("bad name", Box::new(|f: &mut Value| f["locations"][0]["name"] = json!("C+B"))),
        ("duplicate id", Box::new(|f: &mut Value| f["locations"][1]["id"] = f["locations"][0]["id"].clone())),
    ] {
        let mut bad = file.clone();
        edit(&mut bad);
        std::fs::write(dir.join("structure.json"), serde_json::to_vec_pretty(&bad).unwrap()).unwrap();
        let e = ecad_project::load(dir).unwrap_err().to_string();
        assert!(e.contains("structure.json"), "{label}: {e}");
    }
    file["sections"].as_array_mut().unwrap().retain(|s| s["name"] != "OP");
    std::fs::write(dir.join("structure.json"), serde_json::to_vec_pretty(&file).unwrap()).unwrap();
    let e = ecad_project::load(dir).unwrap_err().to_string();
    assert!(e.contains("devices.json") && e.contains("no such section"), "{e}");
    std::fs::write(dir.join("structure.json"), text).unwrap();
    assert_eq!(ecad_project::load(dir).unwrap(), p);
}

#[test]
fn a_project_without_structure_saves_and_prints_as_before() {
    let p = ecad_model::sample::with_plc().unwrap();
    assert!(p.structure.is_empty());
    let tmp = saved(&p);
    let dir = tmp.path();
    assert!(!dir.join("structure.json").exists());
    let devices = std::fs::read_to_string(dir.join("devices.json")).unwrap();
    assert!(!devices.contains("\"section\"") && !devices.contains("\"location\""));
    for d in p.devices.values() {
        assert_eq!(p.full_designation(d.id), d.tag);
    }
    assert!(ecad_rules::check(&p).iter().all(|c| !matches!(c.rule, "unassigned-device" | "location-box-mismatch")));
    // The format 1 conveyor (saved by M7) loads with no structure.
    let f1 = ecad_project::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("conveyor/format1")).unwrap();
    assert!(f1.structure.is_empty() && f1.devices.values().all(|d| d.section.is_none() && d.location.is_none()));
    // A section appears with its file. Removing it keeps its id retired (never given again),
    // so the file stays with that id only; undoing both takes the file away again, byte for
    // byte, through the journal and the manifest.
    let before = files(dir);
    let mut s = Session::open(dir).unwrap();
    structure(&mut s, "add_section", json!({ "designation": "=A" }));
    s.handle(UiEvent::Save);
    assert_eq!(changed(&before, &files(dir)), ["structure.json"]);
    let id = s.editor().project().section_by_designation("=A").unwrap();
    structure(&mut s, "remove_section", json!({ "section": "=A" }));
    s.handle(UiEvent::Save);
    let left: Value = serde_json::from_slice(&std::fs::read(dir.join("structure.json")).unwrap()).unwrap();
    assert_eq!(left, json!({ "sections": [], "locations": [], "retired": [id.0.to_string()] }));
    s.handle(UiEvent::Key { key: ecad_editor::KeyName::Undo });
    s.handle(UiEvent::Key { key: ecad_editor::KeyName::Undo });
    s.handle(UiEvent::Save);
    assert_eq!(files(dir), before);
    assert!(state::verify(dir, &Quiet).unwrap().clean());
}

#[test]
fn identity_survives_rename_move_save_reopen_and_undo() {
    let p = conveyor().unwrap();
    let tmp = saved(&p);
    let dir = tmp.path();
    let mut s = Session::open(dir).unwrap();
    let sen = p.section_by_designation("=CONV.SEN").unwrap();
    structure(&mut s, "move_section", json!({ "section": "=CONV.SEN", "parent": "" }));
    s.handle(UiEvent::ConfirmStructureChange);
    structure(&mut s, "rename_section", json!({ "section": "=SEN", "name": "DETECT" }));
    s.handle(UiEvent::ConfirmStructureChange);
    let q = s.editor().project().clone();
    assert_eq!(q.section_by_designation("=DETECT"), Some(sen));
    let b1 = q.device_by_tag("-B1").unwrap().id;
    assert_eq!(q.full_designation(b1), "=DETECT+CONV.IN-B1");
    s.handle(UiEvent::Save);
    let reopened = ecad_project::load(dir).unwrap();
    assert_eq!(reopened, q);
    assert_eq!(reopened.content_hash().unwrap(), q.content_hash().unwrap());
    s.handle(UiEvent::Key { key: ecad_editor::KeyName::Undo });
    s.handle(UiEvent::Key { key: ecad_editor::KeyName::Undo });
    assert_eq!(s.editor().project(), &p);
    assert_eq!(s.editor().project().content_hash().unwrap(), p.content_hash().unwrap());
    s.handle(UiEvent::Key { key: ecad_editor::KeyName::Redo });
    assert_eq!(s.editor().project().full_designation(b1), "=SEN+CONV.IN-B1");
}

#[test]
fn adding_a_device_in_a_section_renumbers_reconnects_and_moves_nothing_else() {
    // S0's stability guarantee with structure: a new device in =CONV.DRV gets the next free
    // tag and its section; nothing existing changes.
    let p = conveyor().unwrap();
    let tmp = saved(&p);
    let dir = tmp.path();
    let before_files = files(dir);
    let base = change::adopt(dir, Actor::person()).unwrap();
    let ops = vec![
        op("place_symbol", json!({ "symbol": "iec.coil", "page": "4", "x": 220, "y": 60 })),
        op("assign_device", json!({ "tag": "-K4", "section": "=CONV.DRV", "location": "+CAB.P" })),
    ];
    let cs = change::prepare(&p, base, Actor::person(), "", "", ops).unwrap();
    let impact = change::preview(&p, &cs, &Quiet).unwrap();
    assert!(impact.relabelled.is_empty(), "a new device isn't a relabelling: {:?}", impact.relabelled);
    let mut q = p.clone();
    q.apply(Command::Batch(cs.commands.clone())).unwrap();
    let k4 = q.device_by_tag("-K4").unwrap().id;
    assert_eq!(q.full_designation(k4), "=CONV.DRV+CAB.P-K4");
    for (id, d) in &p.devices {
        assert_eq!(q.devices.get(id), Some(d));
    }
    assert!(p.functions.iter().all(|(id, f)| q.functions.get(id) == Some(f)));
    assert_eq!(q.connections, p.connections);
    assert_eq!(q.structure, p.structure);
    ecad_project::save(&q, dir).unwrap();
    let after = files(dir);
    let changed = changed(&before_files, &after);
    assert!(
        changed.iter().all(|f| f == "devices.json" || f == "terminals.json" || f.starts_with("pages/")),
        "{changed:?}"
    );
    assert_eq!(changed.iter().filter(|f| f.starts_with("pages/")).count(), 1, "one page");
}
