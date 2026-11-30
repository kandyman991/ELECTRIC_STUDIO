//! M8 independent review (PR #52): a regression for every finding, F01–F06, and for the
//! additional robustness items, each reproducing the reported case and proving the correction.
//! For refusals: the project, the files, the approval state and the records are checked.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test-only file

use ecad_editor::change::{self, Actor, ApprovalState, Confirmations, OpCall, Status};
use ecad_editor::registry;
use ecad_editor::session::{Button, SelectionInfo, Session, UiEvent};
use ecad_model::conveyor::{conveyor, schematic_first};
use ecad_model::structure::{Location, LocationKind, Section};
use ecad_model::{Command, Device, DeviceId, LocationId, ModelError, Project, SectionId};
use ecad_project::state::{self, Quiet};
use serde_json::{Value, json};
use std::collections::BTreeMap;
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

fn assistant() -> Actor {
    Actor::Assistant { client: "test-client".into(), client_version: "1".into(), session: "s".into() }
}

fn cli() -> Actor {
    Actor::Cli { user: "ci".into(), host: "h".into(), command: "ecad".into(), version: "0".into() }
}

fn op(name: &str, args: Value) -> OpCall {
    OpCall { op: name.into(), args }
}

fn base() -> ecad_project::Revision {
    ecad_project::Revision { project: "p".into(), generation: 1, content: "c".into() }
}

fn status(s: &Session) -> String {
    s.frame(None, [0, 0, 0]).status
}

fn structure(s: &mut Session, name: &str, args: Value) {
    s.handle(UiEvent::Structure { op: name.into(), args });
}

fn section(p: &mut Project, name: &str, parent: Option<SectionId>) -> SectionId {
    let id = SectionId::new();
    p.apply(Command::AddSection(Section::new(id, name, parent))).unwrap();
    id
}

fn device(p: &mut Project, tag: &str) -> DeviceId {
    let id = DeviceId::new();
    p.apply(Command::AddDevice(Device::new(id, tag, ""))).unwrap();
    id
}

/// Click a device's main drawing in the session.
fn select(s: &mut Session, tag: &str) {
    let p = s.editor().project().clone();
    let d = p.device_by_tag(tag).unwrap().id;
    let f = p.functions_of(d).min_by_key(|f| f.id).unwrap().clone();
    s.handle(UiEvent::Resize { width: 1200.0, height: 900.0 });
    s.handle(UiEvent::ShowPage { id: f.page });
    s.handle(UiEvent::Fit);
    let (x, y) = s.view().to_screen(f.position);
    s.handle(UiEvent::PointerDown { x, y, button: Button::Primary });
    s.handle(UiEvent::PointerUp { x, y, button: Button::Primary });
    assert!(matches!(s.frame(None, [0, 0, 0]).selection, Some(SelectionInfo::Device { .. })), "{tag} selected");
}

// ---------------------------------------------------------------------------------------------
// F01: a legacy textual tag and a computed full designation can't name two devices.

#[test]
fn f01_a_legacy_tag_and_a_computed_designation_never_name_two_devices() {
    let mut p = Project::new("t");
    let a = section(&mut p, "A", None);
    let b = section(&mut p, "B", None);
    let k1 = device(&mut p, "-K1");
    p.apply(Command::AssignDevice { device: k1, section: Some(a), location: None }).unwrap();
    let before = p.clone();
    // Adding a legacy device tagged with -K1's full designation.
    let e = p.apply(Command::AddDevice(Device::new(DeviceId::new(), "=A-K1", ""))).unwrap_err();
    assert!(matches!(e, ModelError::AmbiguousDesignation(ref n, ..) if n == "=A-K1"), "{e:?}");
    assert_eq!(p, before, "refused and nothing changed");
    // The other order: the legacy device first; assigning, renaming, renaming or moving a
    // section and changing the convention are each refused when they would collide.
    let legacy = device(&mut p, "=B-K2");
    let k2 = device(&mut p, "-K2");
    let before = p.clone();
    assert!(matches!(
        p.apply(Command::AssignDevice { device: k2, section: Some(b), location: None }),
        Err(ModelError::AmbiguousDesignation(..))
    ));
    p.apply(Command::AssignDevice { device: k2, section: Some(a), location: None }).unwrap();
    let renamed_b = Section { name: "A2".into(), ..p.section(b).unwrap().clone() };
    p.apply(Command::UpdateSection(renamed_b)).unwrap();
    let renamed_a = Section { name: "B".into(), ..p.section(a).unwrap().clone() };
    assert!(matches!(p.apply(Command::UpdateSection(renamed_a)), Err(ModelError::AmbiguousDesignation(..))));
    assert!(matches!(
        p.apply(Command::RenameDevice { id: legacy, tag: "=A-K1".into() }),
        Err(ModelError::AmbiguousDesignation(..))
    ));
    // Convention: +L=A-K3 as text, and -K3 in =A at +L, function first: distinct; location
    // first: the same string, refused.
    let l = LocationId::new();
    p.apply(Command::AddLocation(Location::new(l, "L", None, LocationKind::Other))).unwrap();
    let k3 = device(&mut p, "-K3");
    p.apply(Command::AssignDevice { device: k3, section: Some(a), location: Some(l) }).unwrap();
    device(&mut p, "+L=A-K3");
    let before_convention = p.clone();
    let c =
        ecad_model::structure::Convention { order: ecad_model::structure::Order::LocationFirst, ..Default::default() };
    assert!(matches!(p.apply(Command::SetConvention(c)), Err(ModelError::AmbiguousDesignation(..))));
    assert_eq!(p, before_convention);
    // A batch with a colliding step rolls back as a whole; undo history stays clean.
    let batch = Command::Batch(vec![
        Command::RenameDevice { id: k2, tag: "-K20".into() },
        Command::RenameDevice { id: legacy, tag: "=A-K20".into() },
    ]);
    assert!(p.apply(batch).is_err());
    assert_eq!(p, before_convention);
    let _ = before;
}

#[test]
fn f01_references_queries_reports_and_files_refuse_ambiguity() {
    let p = conveyor().unwrap();
    // Through the registry, MCP's and the CLI's path: a legacy device with -K1's designation.
    let e = registry::lower(
        &p,
        "place_symbol",
        &json!({ "symbol": "iec.coil", "page": "4", "x": 220, "y": 60, "device": "-K1" }),
    );
    assert!(e.is_ok(), "-K1 itself is fine: {e:?}");
    let mut q = p.clone();
    let k99 = device(&mut q, "-K99");
    let e = registry::lower(&q, "edit_device", &json!({ "tag": "-K99", "new_tag": "=CONV.DRV+CAB.P-K1" })).unwrap_err();
    assert!(e.contains("would name two devices"), "{e}");
    let e = change::prepare(
        &q,
        base(),
        assistant(),
        "",
        "",
        vec![op("edit_device", json!({ "tag": "-K99", "new_tag": "=CONV.DRV+CAB.P-K1" }))],
    )
    .unwrap_err();
    assert!(e.contains("would name two devices"), "{e}");
    // A project damaged outside Electric Studio (made here by writing the record directly,
    // bypassing the commands): references are refused, never resolved to one device; the
    // checks and the release check report it; it can't be saved; its files can't be loaded.
    let mut damaged = q.clone();
    damaged.devices.get_mut(&k99).unwrap().tag = "=CONV.DRV+CAB.P-K1".into();
    let reference = "=CONV.DRV+CAB.P-K1";
    let e = ecad_editor::script::find_device(&damaged, reference).unwrap_err();
    assert!(e.contains("names 2 devices") && e.contains("`id:<UUID>`"), "{e}");
    let e = registry::query(&damaged, "device_details", &json!({ "tag": reference })).unwrap_err();
    assert!(e.contains("names 2 devices"), "{e}");
    let e = registry::lower(&damaged, "edit_device", &json!({ "tag": reference, "description": "x" })).unwrap_err();
    assert!(e.contains("names 2 devices"), "{e}");
    let e = ecad_editor::script::find_point(&damaged, &format!("{reference}:A1")).unwrap_err();
    assert!(e.contains("names 2 devices"), "{e}");
    let e = registry::query(&damaged, "list_wires", &json!({ "device": reference })).unwrap_err();
    assert!(e.contains("names 2 devices"), "{e}");
    // The stable selector, the id, still names each one.
    let k1 = p.device_by_tag("-K1").unwrap().id;
    assert_eq!(ecad_editor::script::find_device(&damaged, &k1.0.to_string()).unwrap(), k1);
    assert_eq!(ecad_editor::script::find_device(&damaged, &k99.0.to_string()).unwrap(), k99);
    assert!(
        ecad_rules::check(&damaged)
            .iter()
            .any(|c| c.rule == "ambiguous-designation" && c.severity == ecad_rules::Severity::Error)
    );
    assert!(!ecad_rules::release::validate(&damaged).releasable());
    let tmp = tempfile::tempdir().unwrap();
    let e = ecad_project::save(&damaged, tmp.path()).unwrap_err().to_string();
    assert!(e.contains("devices.json") && e.contains("would name two devices"), "{e}");
    // A hand-edited folder with the collision is refused at load, naming the file.
    let tmp = saved(&q);
    let path = tmp.path().join("devices.json");
    let text = std::fs::read_to_string(&path).unwrap().replace("\"-K99\"", "\"=CONV.DRV+CAB.P-K1\"");
    std::fs::write(&path, text).unwrap();
    let e = ecad_project::load(tmp.path()).unwrap_err().to_string();
    assert!(e.contains("devices.json") && e.contains("would name two devices"), "{e}");
    // A legacy project (no structure) with textual designations keeps loading and saving.
    let legacy = schematic_first().unwrap();
    let tmp = saved(&legacy);
    assert_eq!(ecad_project::load(tmp.path()).unwrap(), legacy);
}

// ---------------------------------------------------------------------------------------------
// F02: one id namespace for sections and locations, no nil ids; every committed project reopens.

#[test]
fn f02_section_and_location_ids_are_one_namespace_and_never_nil() {
    let p = conveyor().unwrap();
    let plate = p.location_by_designation("+CAB.P").unwrap();
    let drv = p.section_by_designation("=CONV.DRV").unwrap();
    // Both orders, through the registry (MCP, CLI) and the model.
    let e =
        registry::lower(&p, "add_section", &json!({ "designation": "=NEW", "id": plate.0.to_string() })).unwrap_err();
    assert!(e.contains("already used"), "{e}");
    let e =
        registry::lower(&p, "add_location", &json!({ "designation": "+NEW", "id": drv.0.to_string() })).unwrap_err();
    assert!(e.contains("already used"), "{e}");
    let e = registry::lower(
        &p,
        "add_section",
        &json!({ "designation": "=NEW", "id": "00000000-0000-0000-0000-000000000000" }),
    )
    .unwrap_err();
    assert!(e.contains("nil"), "{e}");
    let e = change::prepare(
        &p,
        base(),
        assistant(),
        "",
        "",
        vec![
            op("add_section", json!({ "designation": "=X1", "id": "6b3c2f8e-0000-4000-8000-000000000001" })),
            op("add_location", json!({ "designation": "+X1", "id": "6b3c2f8e-0000-4000-8000-000000000001" })),
        ],
    )
    .unwrap_err();
    assert!(e.contains("already used"), "one approved proposal can't add both: {e}");
    // Through MCP.
    let tmp = saved(&p);
    let mut server = ecad_mcp::Server::open(tmp.path()).unwrap();
    server.handle(
        &json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } }),
    );
    let r = server
        .handle(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "prepare_add_section", "arguments": { "designation": "=NEW", "id": plate.0.to_string() } } }))
        .unwrap();
    assert_eq!(r["result"]["isError"], true, "{r}");
    assert!(change::proposals(tmp.path()).unwrap().is_empty());
    // Persisted invalid input is refused at load (shared id across aspects, nil id).
    let text = std::fs::read_to_string(tmp.path().join("structure.json")).unwrap();
    let mut file: Value = serde_json::from_str(&text).unwrap();
    file["sections"][0]["id"] = file["locations"][0]["id"].clone();
    std::fs::write(tmp.path().join("structure.json"), serde_json::to_vec(&file).unwrap()).unwrap();
    assert!(ecad_project::load(tmp.path()).unwrap_err().to_string().contains("structure.json"));
    file = serde_json::from_str(&text).unwrap();
    file["locations"][0]["id"] = json!("00000000-0000-0000-0000-000000000000");
    std::fs::write(tmp.path().join("structure.json"), serde_json::to_vec(&file).unwrap()).unwrap();
    assert!(ecad_project::load(tmp.path()).unwrap_err().to_string().contains("nil"));
    std::fs::write(tmp.path().join("structure.json"), text).unwrap();
    assert_eq!(ecad_project::load(tmp.path()).unwrap(), p);
}

#[test]
fn f02_every_committed_project_reopens_through_edits_and_undo() {
    let p = conveyor().unwrap();
    let tmp = saved(&p);
    let dir = tmp.path();
    let mut s = Session::open(dir).unwrap();
    let steps: Vec<(&str, Value)> = vec![
        ("add_section", json!({ "designation": "=CONV.DRV.AUX" })),
        ("add_location", json!({ "designation": "+CAB.P.R1", "kind": "other" })),
        ("move_section", json!({ "section": "=CONV.DRV.AUX", "parent": "=PWR" })),
        ("rename_location", json!({ "location": "+CAB.P.R1", "name": "R2" })),
        ("remove_section", json!({ "section": "=PWR.AUX" })),
        ("remove_location", json!({ "location": "+CAB.P.R2" })),
        ("add_section", json!({ "designation": "=PWR.AUX" })),
    ];
    for (name, args) in steps {
        structure(&mut s, name, args);
        if s.frame(None, [0, 0, 0]).structure_change.is_some() {
            s.handle(UiEvent::ConfirmStructureChange);
        }
        s.handle(UiEvent::Save);
        assert_eq!(&ecad_project::load(dir).unwrap(), s.editor().project(), "after {name}");
        assert!(state::verify(dir, &Quiet).unwrap().clean());
    }
    // The re-added =PWR.AUX has a new id: the removed one's is retired.
    let q = s.editor().project();
    assert_eq!(q.structure.retired.len(), 2);
    assert!(!q.structure.retired.contains(&q.section_by_designation("=PWR.AUX").unwrap().0));
    for _ in 0..7 {
        s.handle(UiEvent::Key { key: ecad_editor::KeyName::Undo });
        s.handle(UiEvent::Save);
        assert_eq!(&ecad_project::load(dir).unwrap(), s.editor().project());
    }
    assert_eq!(s.editor().project(), &p);
    assert_eq!(files(dir), files(saved(&p).path()), "undo restores the files byte for byte");
}

// ---------------------------------------------------------------------------------------------
// F03: section safety is classified independently of what is in the sections.

#[test]
fn f03_empty_and_inherited_safety_sections_cant_be_weakened_by_assistants_or_automation() {
    let mut p = conveyor().unwrap();
    let saf = p.section_by_designation("=SAF").unwrap();
    section(&mut p, "ES", Some(saf)); // empty, safety-related through =SAF
    p.apply(Command::AddSection(Section { safety_related: true, ..Section::new(SectionId::new(), "GUARD", None) }))
        .unwrap();
    p.apply(Command::SetAutomation(ecad_model::policy::Automation {
        allowed: ecad_model::policy::AutomationClass::ALL.into(),
    }))
    .unwrap();
    let refused = |p: &Project, ops: Vec<OpCall>| {
        let e = change::prepare(p, base(), assistant(), "", "", ops).unwrap_err();
        assert!(e.contains("safety classification"), "{e}");
    };
    // Removing a marked empty section; moving an empty inherited subtree out; a transient move
    // out and back; an explicit unmark that changes nothing.
    refused(&p, vec![op("remove_section", json!({ "section": "=GUARD" }))]);
    refused(&p, vec![op("move_section", json!({ "section": "=SAF.ES", "parent": "" }))]);
    refused(
        &p,
        vec![
            op("move_section", json!({ "section": "=SAF.ES", "parent": "=CONV" })),
            op("move_section", json!({ "section": "=CONV.ES", "parent": "=SAF" })),
        ],
    );
    refused(&p, vec![op("mark_section_safety", json!({ "section": "=CONV", "related": "no" }))]);
    // A stored proposal whose commands weaken and restore within one step is refused when
    // replayed, even though its end state weakens nothing.
    let es = p.section_by_designation("=SAF.ES").unwrap();
    let out = Section { parent: None, ..p.section(es).unwrap().clone() };
    let back = p.section(es).unwrap().clone();
    let cs = change::ChangeSet {
        commands: vec![Command::Batch(vec![Command::UpdateSection(out), Command::UpdateSection(back)])],
        ..change::prepare(
            &p,
            base(),
            assistant(),
            "",
            "",
            vec![op("add_section", json!({ "designation": "=SAF.NOTE" }))],
        )
        .unwrap()
    };
    let e = change::preview(&p, &cs, &Quiet).unwrap_err();
    assert!(e.contains("=SAF.ES would no longer be safety-related"), "{e}");
    // Adding a marked empty section isn't weakening: an assistant may propose it, but it is a
    // safety change, so a person confirms it separately and automation can't apply it.
    let cs = change::prepare(
        &p,
        base(),
        assistant(),
        "",
        "",
        vec![op("add_section", json!({ "designation": "=SAF2", "safety_related": "yes" }))],
    )
    .unwrap();
    let impact = change::preview(&p, &cs, &Quiet).unwrap();
    assert!(impact.safety_direct.iter().any(|s| s == "=SAF2 (section classification changed)"), "{impact:?}");
    assert!(change::check_confirmations(&cs, &impact, Confirmations { safety: false, global: true }).is_err());
    let tmp = saved(&p);
    let dir = tmp.path();
    let before = ecad_project::load(dir).unwrap();
    for (name, args) in [
        ("add_section", json!({ "designation": "=SAF2", "safety_related": "yes" })),
        ("remove_section", json!({ "section": "=GUARD" })),
        ("move_section", json!({ "section": "=SAF.ES", "parent": "" })),
    ] {
        let e = change::automate(dir, name, &args, true, cli()).unwrap_err();
        assert!(e.contains("outside any automation scope"), "{name}: {e}");
    }
    assert_eq!(ecad_project::load(dir).unwrap(), before, "automation changed nothing");
    // A person: the desktop previews each with its safety effect and applies on confirmation.
    let mut s = Session::open(dir).unwrap();
    structure(&mut s, "remove_section", json!({ "section": "=GUARD" }));
    let preview = s.frame(None, [0, 0, 0]).structure_change.expect("previewed");
    assert!(preview.safety.iter().any(|x| x.contains("=GUARD")), "{preview:?}");
    assert!(s.editor().project().section_by_designation("=GUARD").is_some());
    s.handle(UiEvent::ConfirmStructureChange);
    assert!(s.editor().project().section_by_designation("=GUARD").is_none());
    structure(&mut s, "add_section", json!({ "designation": "=SAF2", "safety_related": "yes" }));
    assert!(s.frame(None, [0, 0, 0]).structure_change.is_some(), "a new safety section is previewed too");
}

// ---------------------------------------------------------------------------------------------
// F04: relabelling reaches indirectly safety-related devices (the conveyor's -F3).

#[test]
fn f04_relabelling_the_supply_protection_is_an_indirect_safety_impact() {
    let p = conveyor().unwrap();
    let f3 = p.device_by_tag("-F3").unwrap().id;
    assert!(!p.is_safety_related(f3));
    // Renaming =CTRL relabels -F3 with no change to its record.
    let cs = change::prepare(
        &p,
        base(),
        Actor::person(),
        "",
        "",
        vec![op("rename_section", json!({ "section": "=CTRL", "name": "CONTROL" }))],
    )
    .unwrap();
    let impact = change::preview(&p, &cs, &Quiet).unwrap();
    assert!(impact.relabelled.iter().any(|i| i.before == "=CTRL+CAB.P-F3" && i.after == "=CONTROL+CAB.P-F3"));
    assert!(
        impact.safety_indirect.iter().any(|s| s.starts_with("-F3 (shares a potential")),
        "{:?}",
        impact.safety_indirect
    );
    let f3_pages: Vec<String> = p.functions_of(f3).map(|f| p.page(f.page).unwrap().name.clone()).collect();
    assert!(f3_pages.iter().all(|pg| impact.pages.contains(pg)), "{:?} in {:?}", f3_pages, impact.pages);
    for (safety, global, ok) in [(false, true, false), (true, false, false), (true, true, true)] {
        assert_eq!(
            change::check_confirmations(&cs, &impact, Confirmations { safety, global }).is_ok(),
            ok,
            "{safety} {global}"
        );
    }
    // Isolated: -F3 alone in a location below +CAB.P, which is renamed (an ancestor relabel),
    // and a convention change; -F3's own record never changes.
    let mut q = p.clone();
    let plate = q.location_by_designation("+CAB.P").unwrap();
    let rail = LocationId::new();
    q.apply(Command::AddLocation(Location::new(rail, "R1", Some(plate), LocationKind::Other))).unwrap();
    let ctrl = q.device(f3).unwrap().section;
    q.apply(Command::AssignDevice { device: f3, section: ctrl, location: Some(rail) }).unwrap();
    for ops in [
        vec![op("rename_location", json!({ "location": "+CAB.P.R1", "name": "R9" }))],
        vec![op("set_designation_convention", json!({ "levels": "prefix" }))],
    ] {
        let cs = change::prepare(&q, base(), Actor::person(), "", "", ops).unwrap();
        let impact = change::preview(&q, &cs, &Quiet).unwrap();
        assert!(impact.devices.iter().all(|d| d.id != f3.0.to_string()), "-F3's record is unchanged");
        assert!(impact.safety_indirect.iter().any(|s| s.starts_with("-F3")), "{:?}", impact.safety_indirect);
        assert!(change::check_confirmations(&cs, &impact, Confirmations { safety: false, global: true }).is_err());
    }
    // The desktop preview shows it, and applying writes only the structure file.
    let tmp = saved(&p);
    let before = files(tmp.path());
    let mut s = Session::open(tmp.path()).unwrap();
    structure(&mut s, "rename_section", json!({ "section": "=CTRL", "name": "CONTROL" }));
    let preview = s.frame(None, [0, 0, 0]).structure_change.unwrap();
    assert!(preview.safety.iter().any(|x| x.starts_with("-F3")), "{preview:?}");
    s.handle(UiEvent::ConfirmStructureChange);
    s.handle(UiEvent::Save);
    let after = files(tmp.path());
    let changed: Vec<&String> = before.keys().filter(|k| before.get(*k) != after.get(*k)).collect();
    assert_eq!(changed, ["structure.json"]);
}

// ---------------------------------------------------------------------------------------------
// F05: references round-trip: what queries return, operations take.

#[test]
fn f05_endpoints_and_devices_returned_by_queries_round_trip_into_operations() {
    let p = conveyor().unwrap();
    let wires = registry::query(&p, "list_wires", &json!({ "device": "=CONV.DRV+CAB.P-K1" })).unwrap();
    let rows = wires["wires"].as_array().unwrap();
    assert!(!rows.is_empty());
    let mut tried = 0;
    for w in rows {
        for end in ["from", "to"] {
            let at = w[end].as_str().unwrap();
            if !at.starts_with("=CONV.DRV+CAB.P-K1:") {
                continue;
            }
            tried += 1;
            // The same point as by tag; delete_wire takes it.
            let point = at.rsplit_once(':').unwrap().1;
            let by_designation = ecad_editor::script::find_point(&p, at).unwrap();
            let by_tag = ecad_editor::script::find_point(&p, &format!("-K1:{point}")).unwrap();
            let k1 = p.device_by_tag("-K1").unwrap().id;
            let by_id = ecad_editor::script::find_point(&p, &format!("{}:{point}", k1.0)).unwrap();
            assert_eq!((&by_designation, &by_designation), (&by_tag, &by_id));
            let lowered = registry::lower(&p, "delete_wire", &json!({ "at": at })).unwrap();
            assert!(!lowered.commands.is_empty());
        }
    }
    assert!(tried > 0);
    // Devices from list_devices, by designation, into edits and placement.
    let devices = registry::query(&p, "list_devices", &json!({})).unwrap();
    for d in devices["devices"].as_array().unwrap() {
        let designation = d["designation"].as_str().unwrap();
        let details = registry::query(&p, "device_details", &json!({ "tag": designation })).unwrap();
        assert_eq!(details["tag"], d["tag"]);
        assert!(
            registry::lower(&p, "edit_device", &json!({ "tag": designation, "description": "x" })).is_ok(),
            "{designation}"
        );
    }
    let lowered =
        registry::lower(&p, "connect", &json!({ "from": "=CONV.OP+CAB.D-H1:X1", "to": "=CONV.OP+CAB.D-H2:X1" }));
    assert!(lowered.is_ok() || lowered.as_ref().unwrap_err().contains("already"), "{lowered:?}");
}

// ---------------------------------------------------------------------------------------------
// F06: a desktop device rename is a relabelling: previewed, confirmed, one undo step.

#[test]
fn f06_a_desktop_rename_is_previewed_with_full_designations_and_safety() {
    let p = conveyor().unwrap();
    let tmp = saved(&p);
    let mut s = Session::open(tmp.path()).unwrap();
    select(&mut s, "-K1");
    s.handle(UiEvent::Rename { tag: "-K9".into() });
    let preview = s.frame(None, [0, 0, 0]).structure_change.expect("previewed");
    assert_eq!(preview.relabelled, [("-K1".into(), "=CONV.DRV+CAB.P-K1".into(), "=CONV.DRV+CAB.P-K9".into())]);
    assert_eq!(s.editor().project(), &p, "nothing before confirming");
    s.handle(UiEvent::ConfirmStructureChange);
    assert!(s.editor().project().device_by_tag("-K9").is_some());
    s.handle(UiEvent::Key { key: ecad_editor::KeyName::Undo });
    assert_eq!(s.editor().project(), &p, "one undo step");
    // A safety-related device's rename shows its safety impact; a stale preview is refused.
    select(&mut s, "-K3");
    s.handle(UiEvent::Rename { tag: "-K8".into() });
    let preview = s.frame(None, [0, 0, 0]).structure_change.unwrap();
    assert!(preview.safety.iter().any(|x| x == "-K3 → -K8 (relabelled =SAF+CAB.P-K8)"), "{preview:?}");
    s.handle(UiEvent::AddPage);
    s.handle(UiEvent::ConfirmStructureChange);
    assert!(status(&s).contains("preview it again"), "{}", status(&s));
    assert!(s.editor().project().device_by_tag("-K3").is_some());
    // A clash is refused before any preview.
    select(&mut s, "-K1");
    s.handle(UiEvent::Rename { tag: "-K2".into() });
    assert!(s.frame(None, [0, 0, 0]).structure_change.is_none());
    assert!(status(&s).contains("-K2"), "{}", status(&s));
    // Renumbering shows full designations and safety: -S0 renamed -S9 first (confirmed), then
    // renumber all devices.
    select(&mut s, "-S0");
    s.handle(UiEvent::Rename { tag: "-S9".into() });
    s.handle(UiEvent::ConfirmStructureChange);
    s.handle(UiEvent::PreviewRenumbering { scope: ecad_editor::session::RenumberScope::Devices });
    let r = s.frame(None, [0, 0, 0]).renumbering.expect("renumbering previewed");
    assert!(
        r.relabelled.iter().any(|(t, a, b)| t == "-S9" && a == "=SAF+CAB.D-S9" && b.starts_with("=SAF+CAB.D-S")),
        "{r:?}"
    );
    assert!(r.safety.iter().any(|x| x.starts_with("-S9 → -S1")), "{r:?}");
}

// ---------------------------------------------------------------------------------------------
// Additional robustness.

#[test]
fn proposals_never_reuse_an_id_taken_by_a_moved_renamed_or_removed_entry() {
    let mut p = Project::new("t");
    let k1 = device(&mut p, "=A-K1");
    let proposal = p.propose_structure();
    p.apply(Command::Batch(proposal.commands)).unwrap();
    let a = p.section_by_designation("=A").unwrap();
    assert_eq!(a, SectionId::for_path(&["A".into()]));
    // =A renamed =B keeps its id; a new device tagged =A-K2 proposes a new =A with another id.
    p.apply(Command::UpdateSection(Section { name: "B".into(), ..p.section(a).unwrap().clone() })).unwrap();
    device(&mut p, "=A-K2");
    let proposal = p.propose_structure();
    p.apply(Command::Batch(proposal.commands)).unwrap();
    let new_a = p.section_by_designation("=A").unwrap();
    assert_ne!(new_a, a);
    assert_eq!(p.device(k1).unwrap().section, Some(a), "the old one's devices stay");
    // A removed section's id is retired: re-proposing its path gets another.
    let c_dev = device(&mut p, "=C-K3");
    p.apply(Command::Batch(p.propose_structure().commands)).unwrap();
    let c = p.section_by_designation("=C").unwrap();
    p.apply(Command::AssignDevice { device: c_dev, section: None, location: None }).unwrap();
    p.apply(Command::RenameDevice { id: c_dev, tag: "=C-K4".into() }).unwrap();
    p.apply(Command::RemoveSection(c)).unwrap();
    assert!(p.structure.retired.contains(&c.0));
    p.apply(Command::Batch(p.propose_structure().commands)).unwrap();
    let c2 = p.section_by_designation("=C").unwrap();
    assert_ne!(c2, c);
    // And the retired id can't be given explicitly.
    let e = p.apply(Command::AddSection(Section::new(c, "D", None))).unwrap_err();
    assert!(matches!(e, ModelError::DuplicateId(_)));
}

#[test]
fn hostile_trees_are_bounded() {
    let mut p = Project::new("t");
    let mut parent = None;
    for i in 0..ecad_model::structure::MAX_DEPTH {
        parent = Some(section(&mut p, &format!("L{i}"), parent));
    }
    let e = p.apply(Command::AddSection(Section::new(SectionId::new(), "DEEP", parent))).unwrap_err();
    assert!(matches!(e, ModelError::StructureTooDeep(16)), "{e:?}");
    // Moving a subtree under another one is bounded by the subtree's height too.
    let mut q = Project::new("t");
    let a = section(&mut q, "A", None);
    let mut at = a;
    for i in 0..10 {
        at = section(&mut q, &format!("A{i}"), Some(at));
    }
    let mut b = section(&mut q, "B", None);
    for i in 0..7 {
        b = section(&mut q, &format!("B{i}"), Some(b));
    }
    let e = q.apply(Command::UpdateSection(Section { parent: Some(b), ..q.section(a).unwrap().clone() })).unwrap_err();
    assert!(matches!(e, ModelError::StructureTooDeep(_)), "{e:?}");
    // A hand-made structure.json 1000 levels deep is refused at load, quickly; 5000 siblings
    // load.
    let tmp = saved(&Project::new("t"));
    let mut sections = Vec::new();
    let mut parent: Option<String> = None;
    for i in 0..1000 {
        let id = SectionId::new().0.to_string();
        sections.push(json!({ "id": id, "name": format!("L{i}"), "parent": parent }));
        parent = Some(id);
    }
    std::fs::write(
        tmp.path().join("structure.json"),
        serde_json::to_vec(&json!({ "sections": sections, "locations": [] })).unwrap(),
    )
    .unwrap();
    let t = std::time::Instant::now();
    let e = ecad_project::load(tmp.path()).unwrap_err().to_string();
    assert!(e.contains("deeper than 16"), "{e}");
    assert!(t.elapsed().as_secs() < 10);
    let wide: Vec<Value> =
        (0..5000).map(|i| json!({ "id": SectionId::new().0.to_string(), "name": format!("S{i}") })).collect();
    std::fs::write(
        tmp.path().join("structure.json"),
        serde_json::to_vec(&json!({ "sections": wide, "locations": [] })).unwrap(),
    )
    .unwrap();
    let t = std::time::Instant::now();
    let wide = ecad_project::load(tmp.path()).unwrap();
    assert_eq!(wide.sections_in_order().len(), 5000);
    assert!(t.elapsed().as_secs() < 30, "{:?}", t.elapsed());
}

#[test]
fn an_approval_from_before_the_impact_extension_is_revoked_for_re_review() {
    let p = conveyor().unwrap();
    let tmp = saved(&p);
    let dir = tmp.path();
    let base = change::adopt(dir, Actor::person()).unwrap();
    let cs = change::prepare(
        &p,
        base.clone(),
        cli(),
        "",
        "",
        vec![op("edit_device", json!({ "tag": "-M1", "description": "Motor" }))],
    )
    .unwrap();
    change::save_proposal(dir, &cs).unwrap();
    let approval = change::issue_cli_approval(
        dir,
        &cs.id,
        &cs.hash(),
        Confirmations { safety: true, global: true },
        Actor::person(),
    )
    .unwrap();
    // What an earlier version would have stored: the digest of an impact without the M8
    // fields.
    let impact = change::preview(&p, &cs, &Quiet).unwrap();
    let mut old = serde_json::to_value(&impact).unwrap();
    for key in ["structure", "relabelled"] {
        old.as_object_mut().unwrap().remove(key);
    }
    old["digest"] = json!("");
    let mut older = approval.clone();
    older.impact = format!("sha256:{}", state::sha256(&serde_json::to_vec(&old).unwrap()));
    assert_ne!(older.impact, approval.impact);
    state::commit_workflow(dir, vec![change::approval_file(&older)]).unwrap();
    let before = files(dir);
    let e = change::apply_approved(dir, &cs.id, &base, cli()).unwrap_err();
    assert!(e.contains("earlier version of Electric Studio") && e.contains("review it again"), "{e}");
    // Engineering content unchanged, the approval revoked, the proposal pending again, the
    // refusal recorded.
    let after = files(dir);
    for (name, bytes) in &before {
        if !name.starts_with("approvals/") && !name.starts_with("changes/") && !name.starts_with(".ecad") {
            assert_eq!(after.get(name), Some(bytes), "{name}");
        }
    }
    assert_eq!(state::committed(dir).unwrap(), base);
    let approvals = change::approvals(dir).unwrap();
    assert!(matches!(approvals.iter().find(|a| a.id == approval.id).unwrap().state, ApprovalState::Revoked { .. }));
    assert_eq!(change::status(&approvals, &change::records(dir).unwrap(), &cs.id), Status::Pending);
    // Re-reviewed and approved again, it applies.
    change::issue_cli_approval(dir, &cs.id, &cs.hash(), Confirmations { safety: true, global: true }, Actor::person())
        .unwrap();
    change::apply_approved(dir, &cs.id, &base, cli()).unwrap();
    assert_eq!(ecad_project::load(dir).unwrap().device_by_tag("-M1").unwrap().description, "Motor");
}

#[test]
fn structure_json_is_restored_from_the_retained_commit() {
    // Removed or damaged outside Electric Studio: the manifest notices, and restore brings back
    // the committed file from the retained objects.
    let p = conveyor().unwrap();
    let tmp = saved(&p);
    let dir = tmp.path();
    let committed = std::fs::read(dir.join("structure.json")).unwrap();
    std::fs::remove_file(dir.join("structure.json")).unwrap();
    let v = state::verify(dir, &Quiet).unwrap();
    assert_eq!(v.missing, ["structure.json"]);
    // Loading the files alone would silently drop the structure; the session refuses that
    // and offers the restore.
    let mut s = Session::open(dir).unwrap();
    assert!(s.frame(None, [0, 0, 0]).reconcile.is_some());
    s.handle(UiEvent::RestoreCommitted);
    assert_eq!(std::fs::read(dir.join("structure.json")).unwrap(), committed);
    assert_eq!(ecad_project::load(dir).unwrap(), p);
    std::fs::write(dir.join("structure.json"), b"{ damaged").unwrap();
    let mut s = Session::open(dir).unwrap();
    s.handle(UiEvent::RestoreCommitted);
    assert_eq!(std::fs::read(dir.join("structure.json")).unwrap(), committed);
}

// ---------------------------------------------------------------------------------------------
// F01.1 / F05.1 (focused review of 477d84e): a UUID can't shadow a tag.

/// Device B gets device A's UUID as its (legal, unassigned) tag.
fn with_uuid_tag(p: &Project, a_tag: &str) -> (Project, DeviceId, DeviceId, String) {
    let mut q = p.clone();
    let a = q.device_by_tag(a_tag).unwrap().id;
    let u = a.0.to_string();
    let b = device(&mut q, &u);
    (q, a, b, u)
}

#[test]
fn f01_1_a_device_uuid_that_is_another_device_s_tag_is_refused_never_shadowed() {
    for (label, p, a_tag) in [
        ("structured", conveyor().unwrap(), "-K1"),
        ("schematic-first", schematic_first().unwrap(), "=CONV.DRV+CAB.P-K1"),
    ] {
        let (q, a, b, u) = with_uuid_tag(&p, a_tag);
        let ambiguous = |e: &str| {
            e.contains("names 2 devices") && e.contains(&format!("id:{}", a.0)) && e.contains(&format!("id:{}", b.0))
        };
        // Queries, edits, change sets and endpoint references by that text: refused.
        let e = ecad_editor::script::find_device(&q, &u).unwrap_err();
        assert!(ambiguous(&e), "{label}: {e}");
        let e = registry::query(&q, "device_details", &json!({ "tag": u })).unwrap_err();
        assert!(ambiguous(&e), "{label}: {e}");
        let e = registry::query(&q, "list_wires", &json!({ "device": u })).unwrap_err();
        assert!(ambiguous(&e), "{label}: {e}");
        let e = registry::lower(&q, "edit_device", &json!({ "tag": u, "description": "x" })).unwrap_err();
        assert!(ambiguous(&e), "{label}: {e}");
        let e = change::prepare(&q, base(), assistant(), "", "", vec![op("delete_device", json!({ "tag": u }))])
            .unwrap_err();
        assert!(ambiguous(&e), "{label}: {e}");
        let point = q.terminals.values().find(|t| t.device == a).unwrap().designation.clone();
        let e = ecad_editor::script::find_point(&q, &format!("{u}:{point}")).unwrap_err();
        assert!(ambiguous(&e), "{label}: {e}");
        let e = registry::lower(&q, "delete_wire", &json!({ "at": format!("{u}:{point}") })).unwrap_err();
        assert!(ambiguous(&e), "{label}: {e}");
        // The explicit canonical selector names each one, devices and points alike.
        assert_eq!(ecad_editor::script::find_device(&q, &format!("id:{}", a.0)).unwrap(), a);
        assert_eq!(ecad_editor::script::find_device(&q, &format!("id:{}", b.0)).unwrap(), b);
        let by_id = ecad_editor::script::find_point(&q, &format!("id:{}:{point}", a.0)).unwrap();
        assert_eq!(by_id, ecad_editor::script::find_point(&q, &format!("{a_tag}:{point}")).unwrap());
        let d = registry::query(&q, "device_details", &json!({ "tag": format!("id:{}", a.0) })).unwrap();
        assert_eq!(d["tag"], a_tag);
        let lowered =
            registry::lower(&q, "edit_device", &json!({ "tag": format!("id:{}", b.0), "description": "B" })).unwrap();
        let mut edited = q.clone();
        edited.apply(Command::Batch(lowered.commands)).unwrap();
        assert_eq!(edited.device(b).unwrap().description, "B");
        assert_eq!(edited.device(a).unwrap(), q.device(a).unwrap(), "{label}: A untouched");
        let e = ecad_editor::script::find_device(&q, &format!("id:{}", SectionId::new().0)).unwrap_err();
        assert!(e.contains("no device has that id"), "{e}");
        // Through MCP: refused by text, answered by id; nothing stored.
        let tmp = saved(&q);
        let dir = tmp.path();
        let before = files(dir);
        let mut server = ecad_mcp::Server::open(dir).unwrap();
        server.handle(&json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } }));
        let call = |server: &mut ecad_mcp::Server, name: &str, args: Value| {
            server.handle(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } })).unwrap()
        };
        let r = call(&mut server, "device_details", json!({ "tag": u }));
        assert_eq!(r["result"]["isError"], true, "{r}");
        let r = call(&mut server, "prepare_edit_device", json!({ "tag": u, "description": "x" }));
        assert_eq!(r["result"]["isError"], true, "{r}");
        assert!(change::proposals(dir).unwrap().is_empty());
        let r = call(&mut server, "device_details", json!({ "tag": format!("id:{}", b.0) }));
        assert_eq!(r["result"]["structuredContent"]["tag"], u, "{r}");
        // Trusted automation (`ecad run … --apply`) refuses it too; the folder is unchanged.
        let mut scoped = q.clone();
        scoped
            .apply(Command::SetAutomation(ecad_model::policy::Automation {
                allowed: [ecad_model::policy::AutomationClass::Edit].into(),
            }))
            .unwrap();
        let tmp2 = saved(&scoped);
        let before2 = files(tmp2.path());
        let e = change::automate(tmp2.path(), "edit_device", &json!({ "tag": u, "description": "x" }), true, cli())
            .unwrap_err();
        assert!(ambiguous(&e), "{label}: {e}");
        assert_eq!(ecad_project::load(tmp2.path()).unwrap(), scoped);
        let after2 = files(tmp2.path());
        assert!(
            before2
                .iter()
                .all(|(n, b)| n.starts_with("changes/") || n.starts_with(".ecad") || after2.get(n) == Some(b))
        );
        // Saved and reopened: the same project, the same answers; nothing renumbered.
        drop(server);
        assert_eq!(files(dir), before);
        let reopened = ecad_project::load(dir).unwrap();
        assert_eq!(reopened, q);
        assert_eq!(reopened.device(b).unwrap().tag, u);
        assert!(ecad_editor::script::find_device(&reopened, &u).is_err());
        assert_eq!(ecad_editor::script::find_device(&reopened, &format!("id:{}", a.0)).unwrap(), a);
    }
}

#[test]
fn f01_1_references_to_one_device_by_id_and_by_text_are_not_ambiguous() {
    let p = conveyor().unwrap();
    let k1 = p.device_by_tag("-K1").unwrap().id;
    for reference in [
        "-K1".to_owned(),
        "=CONV.DRV+CAB.P-K1".to_owned(),
        k1.0.to_string(),
        format!("id:{}", k1.0),
        format!("  id:{}  ", k1.0),
    ] {
        assert_eq!(ecad_editor::script::find_device(&p, &reference).unwrap(), k1, "{reference}");
    }
    // A device whose tag is its own UUID: id and text name the same device, no ambiguity.
    let mut q = p.clone();
    let c = DeviceId::new();
    q.apply(Command::AddDevice(Device::new(c, &c.0.to_string(), ""))).unwrap();
    assert_eq!(ecad_editor::script::find_device(&q, &c.0.to_string()).unwrap(), c);
    assert_eq!(ecad_editor::script::find_device(&q, &format!("id:{}", c.0)).unwrap(), c);
    // In a structured project, the UUID-tagged device's full designation also names it alone.
    let (mut r, a, b, u) = with_uuid_tag(&p, "-K1");
    let ctrl = r.section_by_designation("=CTRL");
    r.apply(Command::AssignDevice { device: b, section: ctrl, location: None }).unwrap();
    assert_eq!(ecad_editor::script::find_device(&r, &format!("=CTRL{u}")).unwrap(), b);
    assert!(ecad_editor::script::find_device(&r, &u).is_err(), "its tag is still A's id");
    // The explicit selector can't collide silently either: a device tagged `id:<A's UUID>`
    // makes that selector ambiguous, refused.
    let mut t = p.clone();
    device(&mut t, &format!("id:{}", a.0));
    let e = ecad_editor::script::find_device(&t, &format!("id:{}", a.0)).unwrap_err();
    assert!(e.contains("names 2 devices"), "{e}");
}

#[test]
fn duplicate_product_tags_are_occupied_but_cannot_identify_a_device() {
    let mut p = Project::new("lookup");
    let first = device(&mut p, "-K1");
    let second = device(&mut p, "-K2");
    p.devices.get_mut(&second).unwrap().tag = "-K1".into();
    assert!(p.device_by_tag("-K1").is_none());
    assert!(p.in_use(&ecad_model::numbering::Identifier::Tag { tag: "-K1".into() }));
    assert_eq!(p.next_tag("-K"), "-K2");
    assert_eq!(p.device(first).unwrap().id, first);
    assert_eq!(p.device(second).unwrap().id, second);
    assert!(p.apply(Command::AddDevice(Device::new(DeviceId::new(), "-K1", ""))).is_err());
}

#[test]
fn section_policy_preserves_print_convention_and_refuses_collisions_atomically() {
    use ecad_model::numbering::TagScope;
    use ecad_model::renumber::Scope;
    let mut p = conveyor().unwrap();
    let a = p.device_by_tag("-K1").unwrap().id;
    let original = p.clone();
    let forward = p.preview_renumbering(Scope::TagScope(TagScope::Section)).unwrap();
    assert_eq!(p, original);
    let inverse = p.apply_renumbering(&forward).unwrap();
    assert_eq!(p.devices, original.devices);
    assert_eq!(p.structure, original.structure);
    let migrated = p.clone();
    let redo = p.apply(inverse).unwrap();
    assert_eq!(p, original);
    p.apply(redo).unwrap();
    assert_eq!(p, migrated);
    let b = DeviceId::new();
    let section = section(&mut p, "SECOND", None);
    let mut second = Device::new(b, "-K1", "");
    second.section = Some(section);
    second.location = p.device(a).unwrap().location;
    p.apply(Command::AddDevice(second)).unwrap();
    assert_eq!(p.device_reference(&p.full_designation(a)).unwrap(), Some(a));
    assert_eq!(p.device_reference(&p.full_designation(b)).unwrap(), Some(b));
    assert!(p.device_reference("-K1").is_err());
    assert!(registry::query(&p, "device_details", &json!({ "tag": "-K1" })).is_err());
    assert_ne!(p.device_label(a), p.device_label(b));
    let before = p.clone();
    let convention = ecad_model::structure::Convention { section: false, ..p.structure.convention.clone() };
    let error = p.apply(Command::SetConvention(convention)).unwrap_err().to_string();
    assert!(error.contains(&a.0.to_string()) && error.contains(&b.0.to_string()), "{error}");
    assert_eq!(p, before);
    assert!(p.preview_renumbering(Scope::TagScope(TagScope::Project)).is_err());
    assert_eq!(p, before);
    let dir = saved(&p);
    assert_eq!(ecad_project::format_of(dir.path()).unwrap(), 4);
    assert_eq!(ecad_project::load(dir.path()).unwrap(), p);
}

#[test]
fn conveyor_section_numbering_preserves_identity_and_distinguishes_outputs() {
    use ecad_model::numbering::{Record, TagScope};
    use ecad_model::renumber::Scope;

    let mut p = conveyor().unwrap();
    let wired = p.device_reference("-K1").unwrap().unwrap();
    let a = section(&mut p, "ALLOC_A", None);
    let b = section(&mut p, "ALLOC_B", None);
    let migration = p.preview_renumbering(Scope::TagScope(TagScope::Section)).unwrap();
    p.apply_renumbering(&migration).unwrap();
    p.apply(Command::Reserve(vec![Record::new(
        ecad_model::Identifier::SectionTag { section: Some(a), tag: "-K1".into() },
        "spare",
    )]))
    .unwrap();
    let place = |p: &mut Project, name: &str, x: i32| {
        let edit = registry::lower(
            p,
            "place_symbol",
            &json!({ "symbol": "iec.coil", "page": "4", "x": x, "y": 60, "section": name }),
        )
        .unwrap();
        p.apply(Command::Batch(edit.commands)).unwrap();
        edit.result
    };
    place(&mut p, "=ALLOC_A", 220);
    place(&mut p, "=ALLOC_B", 240);
    let retired_tag = "-K3";
    let spare = DeviceId::new();
    let mut device = Device::new(spare, retired_tag, "Spare");
    device.section = Some(a);
    p.apply(Command::AddDevice(device)).unwrap();
    let removal = p.removal(vec![Command::RemoveDevice(spare)]).unwrap();
    p.apply(Command::Batch(removal)).unwrap();
    let scoped_tag = |section| ecad_model::Identifier::SectionTag { section: Some(section), tag: retired_tag.into() };
    assert!(p.numbering.retired.contains_key(&scoped_tag(a)));
    assert!(!p.numbering.retired.contains_key(&scoped_tag(b)));
    place(&mut p, "=ALLOC_A", 280);
    assert!(p.device_reference("=ALLOC_A-K4").unwrap().is_some());

    let result = place(&mut p, "=ALLOC_B", 260);
    place(&mut p, "=ALLOC_B", 300);
    assert!(p.device_reference("=ALLOC_B-K3").unwrap().is_some());
    let first = p.device_reference("=ALLOC_A-K2").unwrap().unwrap();
    let second = p.device_reference("=ALLOC_B-K2").unwrap().unwrap();
    assert_ne!(first, second);
    assert_eq!(p.device(first).unwrap().section, Some(a));
    assert_eq!(p.device(second).unwrap().section, Some(b));
    assert!(p.device_reference("-K2").is_err());
    assert_eq!(result["tag"], "=ALLOC_B-K2");
    assert!(registry::lower(
        &p,
        "place_symbol",
        &json!({ "symbol": "iec.coil", "page": "4", "x": 280, "y": 60, "device": "=ALLOC_B-K2", "section": "=ALLOC_A" }),
    )
    .is_err());

    let wire = registry::lower(&p, "connect", &json!({ "from": "=ALLOC_A-K2:A1", "to": "=ALLOC_B-K2:A1" })).unwrap();
    p.apply(Command::Batch(wire.commands)).unwrap();
    let wire_report = ecad_reports::csv(&p, "wire-list").unwrap().unwrap();
    assert!(wire_report.lines().any(|line| line.contains("=ALLOC_A-K2") && line.contains("=ALLOC_B-K2")));
    let page = p.functions_of(first).next().unwrap().page;
    let drawing = ecad_view::page_dxf(&p, page).unwrap();
    let report = ecad_reports::csv(&p, "devices-without-parts").unwrap().unwrap();
    for label in ["=ALLOC_A-K2", "=ALLOC_B-K2"] {
        assert!(drawing.contains(label), "DXF should contain {label}");
        assert!(report.lines().any(|line| line.starts_with(&format!("{label},"))), "CSV should contain {label}");
    }

    assert!(ecad_view::page_png(&p, page, 640, 480).unwrap().starts_with(b"\x89PNG"));
    assert!(ecad_view::page_dwg(&p, page).unwrap().starts_with(b"AC10"));
    assert!(ecad_view::project_pdf(&p).unwrap().starts_with(b"%PDF-"));

    let before = p.clone();
    assert!(p.apply(Command::AssignDevice { device: first, section: Some(b), location: None }).is_err());
    assert_eq!(p, before, "a conflicting move must leave the project intact");

    let location = p.device(wired).unwrap().location;
    assert!(p.connections.values().any(|wire| {
        p.functions[&wire.from.function].device == wired || p.functions[&wire.to.function].device == wired
    }));
    let destination = section(&mut p, "MOVE", None);
    let inverse = p.apply(Command::AssignDevice { device: wired, section: Some(destination), location }).unwrap();
    let moved_label = p.full_designation(wired);
    assert!(moved_label.starts_with("=MOVE"));
    assert_eq!(p.device_reference(&moved_label).unwrap(), Some(wired));
    assert_eq!(p.connections, before.connections);
    assert_eq!(p.functions, before.functions);
    assert_eq!(p.terminals, before.terminals);
    let dir = saved(&p);
    assert_eq!(ecad_project::load(dir.path()).unwrap(), p);
    p.apply(inverse).unwrap();
    assert_eq!(p.device(wired).unwrap(), before.device(wired).unwrap());
    assert_eq!(p.connections, before.connections);
}

#[test]
fn scoped_allocation_and_renumbering_skip_designations_that_would_print_alike() {
    use ecad_model::numbering::TagScope;
    use ecad_model::renumber::Scope;

    let mut p = Project::new("hidden sections");
    let page = ecad_model::Page::new("1", 1);
    p.add_page(page);
    let a = section(&mut p, "A", None);
    let b = section(&mut p, "B", None);
    let first = device(&mut p, "-K1");
    let second = device(&mut p, "-K9");
    p.apply(Command::AssignDevice { device: first, section: Some(a), location: None }).unwrap();
    p.apply(Command::AssignDevice { device: second, section: Some(b), location: None }).unwrap();
    let convention = ecad_model::structure::Convention { section: false, ..p.structure.convention.clone() };
    p.apply(Command::SetConvention(convention)).unwrap();
    let migration = p.preview_renumbering(Scope::TagScope(TagScope::Section)).unwrap();
    p.apply_renumbering(&migration).unwrap();

    let before = p.clone();
    let preview = p.preview_renumbering(Scope::Devices).unwrap();
    let inverse = p.apply_renumbering(&preview).unwrap();
    let mut tags = [p.device(first).unwrap().tag.as_str(), p.device(second).unwrap().tag.as_str()];
    tags.sort();
    assert_eq!(tags, ["-K1", "-K2"]);
    p.apply(inverse).unwrap();
    assert_eq!(p, before);

    // With only -K1 in the other section, a new series must skip it and place -K2.
    p.apply(Command::RemoveDevice(second)).unwrap();
    for symbol in ecad_model::library::iec() {
        p.add_symbol(symbol);
    }
    let edit = registry::lower(
        &p,
        "place_symbol",
        &json!({ "symbol": "iec.coil", "page": "1", "x": 40, "y": 60, "section": "=B" }),
    )
    .unwrap();
    p.apply(Command::Batch(edit.commands)).unwrap();
    assert_eq!(edit.result["tag"], "-K2");
    assert_eq!(p.device(p.device_reference("-K2").unwrap().unwrap()).unwrap().section, Some(b));
}

#[test]
fn a_scoped_rename_previews_safety_drawing_labels_and_requires_confirmation() {
    use ecad_model::numbering::TagScope;
    use ecad_model::renumber::Scope;

    let mut p = conveyor().unwrap();
    let other = section(&mut p, "OTHER", None);
    let safety = p.device_reference("-K3").unwrap().unwrap();
    assert!(p.is_safety_related(safety));
    let full = p.full_designation(safety).replace("-K3", "-K78");
    let mut pages = p.functions_of(safety).map(|f| p.page(f.page).unwrap().name.clone()).collect::<Vec<_>>();
    let panel_page = p.panel_item_of(safety).unwrap().page;
    pages.push(p.page(panel_page).unwrap().name.clone());
    let migration = p.preview_renumbering(Scope::TagScope(TagScope::Section)).unwrap();
    p.apply_renumbering(&migration).unwrap();
    let other_device = DeviceId::new();
    p.apply(Command::AddDevice(Device { section: Some(other), ..Device::new(other_device, "-K78", "Other") })).unwrap();
    let cs = change::prepare(
        &p,
        base(),
        cli(),
        "",
        "",
        vec![op("edit_device", json!({ "tag": format!("id:{}", safety.0), "new_tag": "-K78" }))],
    )
    .unwrap();
    let impact = change::preview(&p, &cs, &Quiet).unwrap();
    assert!(impact.relabelled.iter().any(|i| i.id == safety.0.to_string() && i.after == full));
    assert!(pages.iter().all(|page| impact.pages.contains(page)), "{impact:?}");
    assert!(impact.safety_direct.iter().any(|label| label.contains(&full)), "{impact:?}");
    assert!(change::check_confirmations(&cs, &impact, Confirmations { global: false, safety: true }).is_err());
    assert!(change::check_confirmations(&cs, &impact, Confirmations { global: true, safety: false }).is_err());
    assert!(change::check_confirmations(&cs, &impact, Confirmations { global: true, safety: true }).is_ok());
    let before = p.clone();
    let redo = Command::RenameDevice { id: safety, tag: "-K78".into() };
    let undo = p.apply(redo).unwrap();
    assert_eq!(p.device_label(safety), full);
    assert_eq!(p.device_label(other_device), "-K78");
    let redo = p.apply(undo).unwrap();
    assert_eq!(p, before);
    p.apply(redo).unwrap();
    assert_eq!(p.device_label(safety), full);
}

#[test]
fn s2_retirement_rejects_invalid_section_namespaces_on_edit_and_load() {
    use ecad_model::Identifier;
    use ecad_model::numbering::{Record, TagScope};
    use ecad_model::renumber::Scope;

    let mut p = Project::new("retirement");
    let existing = section(&mut p, "A", None);
    let unknown = SectionId::new();
    let scoped = |section, tag: &str| Identifier::SectionTag { section, tag: tag.into() };
    let retire = |id| Command::Retire(vec![Record::new(id, "removed")]);
    let before = p.clone();
    assert!(p.apply(retire(scoped(Some(existing), "-K1"))).is_err());
    assert_eq!(p, before);

    let preview = p.preview_renumbering(Scope::TagScope(TagScope::Section)).unwrap();
    p.apply_renumbering(&preview).unwrap();
    let before = p.clone();
    for invalid in [scoped(Some(unknown), "-K1"), scoped(Some(existing), ""), scoped(None, " -K1")] {
        assert!(p.apply(retire(invalid)).is_err());
        assert_eq!(p, before);
    }

    p.apply(retire(scoped(Some(existing), "-K1"))).unwrap();
    p.apply(retire(scoped(None, "-K1"))).unwrap();
    let dir = saved(&p);
    assert_eq!(ecad_project::load(dir.path()).unwrap(), p);

    let mut corrupt = p.numbering.clone();
    corrupt.retired.insert(scoped(Some(unknown), "-K2"), "invalid section".into());
    std::fs::write(dir.path().join("numbering.json"), serde_json::to_vec(&corrupt).unwrap()).unwrap();
    assert!(ecad_project::load(dir.path()).is_err());
}

#[test]
fn desktop_scoped_placement_and_deletion_keep_existing_labels_through_reopen() {
    use ecad_model::numbering::TagScope;
    use ecad_model::renumber::Scope;

    let mut p = Project::new("desktop scoped numbering");
    for symbol in ecad_model::library::iec() {
        p.add_symbol(symbol);
    }
    let one = p.add_page(ecad_model::Page::new("1", 1));
    let two = p.add_page(ecad_model::Page::new("2", 2));
    let three = p.add_page(ecad_model::Page::new("3", 3));
    section(&mut p, "A", None);
    section(&mut p, "B", None);
    section(&mut p, "C", None);
    section(&mut p, "D", None);
    let edit = registry::lower(
        &p,
        "place_symbol",
        &json!({ "symbol": "iec.coil", "page": "1", "x": 40, "y": 60, "section": "=A" }),
    )
    .unwrap();
    p.apply(Command::Batch(edit.commands)).unwrap();
    let original = p.device_reference("=A-K1").unwrap().unwrap();
    let original_position = p.functions_of(original).next().unwrap().position;
    let original_dxf = ecad_view::page_dxf(&p, one).unwrap();
    let migration = p.preview_renumbering(Scope::TagScope(TagScope::Section)).unwrap();
    p.apply_renumbering(&migration).unwrap();
    assert_eq!(ecad_view::page_dxf(&p, one).unwrap(), original_dxf);
    let dir = saved(&p);
    let mut s = Session::open(dir.path()).unwrap();
    s.handle(UiEvent::Resize { width: 1200.0, height: 900.0 });
    let click = |s: &mut Session, point| {
        let (x, y) = s.view().to_screen(point);
        s.handle(UiEvent::PointerDown { x, y, button: Button::Primary });
        s.handle(UiEvent::PointerUp { x, y, button: Button::Primary });
    };
    for (page, designation, x) in [(two, "=B", 80.0), (two, "=B", 104.0), (three, "=C", 80.0)] {
        s.handle(UiEvent::ShowPage { id: page });
        s.handle(UiEvent::Fit);
        s.handle(UiEvent::PlacementSection { designation: designation.into() });
        assert_eq!(s.frame(None, [0, 0, 0]).placement_section.as_deref(), Some(designation));
        s.handle(UiEvent::Tool { tool: "iec.coil".into() });
        click(&mut s, ecad_model::Point::new(x, 60.0));
    }
    let p = s.editor().project();
    let kept = p.device_reference("=B-K1").unwrap().unwrap();
    assert!(p.device_reference("=B-K2").unwrap().is_some());
    assert!(p.device_reference("=C-K1").unwrap().is_some());
    assert_eq!(p.device_label(original), "-K1");
    assert_eq!(p.device_label(kept), "=B-K1");
    assert_eq!(ecad_view::page_dxf(p, one).unwrap(), original_dxf);
    assert!(registry::query(p, "device_details", &json!({ "tag": "-K1" })).is_err());
    let checks = ecad_rules::check(p);
    for designation in ["=A-K1", "=B-K1"] {
        assert!(checks.iter().any(|finding| finding.rule == "missing-part" && finding.message.contains(designation)));
    }
    let mcp_project = saved(p);
    let mut server = ecad_mcp::Server::open(mcp_project.path()).unwrap();
    server.handle(
        &json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } }),
    );
    let details = |server: &mut ecad_mcp::Server, tag: &str| {
        server
            .handle(&json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": { "name": "device_details", "arguments": { "tag": tag } }
            }))
            .unwrap()
    };
    assert_eq!(details(&mut server, "-K1")["result"]["isError"], true);
    assert_eq!(details(&mut server, "=B-K1")["result"]["structuredContent"]["designation"], "=B-K1");
    let kept_dxf = ecad_view::page_dxf(p, two).unwrap();
    assert!(kept_dxf.lines().any(|line| line.trim() == "=B-K1"));

    s.handle(UiEvent::DeletePage);
    assert!(!s.editor().project().pages.contains_key(&three));
    s.handle(UiEvent::ShowPage { id: one });
    s.handle(UiEvent::Fit);
    s.handle(UiEvent::Tool { tool: "select".into() });
    click(&mut s, original_position);
    s.handle(UiEvent::Key { key: ecad_editor::KeyName::Delete });
    assert!(s.editor().project().device(original).is_err());
    let after_dxf = ecad_view::page_dxf(s.editor().project(), two).unwrap();
    assert!(after_dxf.lines().any(|line| line.trim() == "=B-K1"));
    s.handle(UiEvent::Save);
    let reopened = ecad_project::load(dir.path()).unwrap();
    assert_eq!(reopened.device_label(kept), "=B-K1");
    assert_eq!(ecad_project::state::load_committed(dir.path()).unwrap(), reopened);

    structure(&mut s, "assign_device", json!({ "tag": "=B-K1", "section": "=D" }));
    let preview = s.frame(None, [0, 0, 0]).structure_change.unwrap();
    assert!(preview.relabelled.iter().any(|(_, before, after)| before == "=B-K1" && after == "=D-K1"));
    assert_eq!(s.editor().project().device_label(kept), "=B-K1");
    s.handle(UiEvent::ConfirmStructureChange);
    assert_eq!(s.editor().project().device_label(kept), "=D-K1");
}

#[test]
fn early_format_four_keeps_both_previously_qualified_drawing_labels() {
    use ecad_model::numbering::TagScope;

    let mut p = Project::new("early format four");
    let a = section(&mut p, "A", None);
    let b = section(&mut p, "B", None);
    p.apply(Command::SetTagScope(TagScope::Section)).unwrap();
    for section in [a, b] {
        let id = DeviceId::new();
        p.apply(Command::AddDevice(Device { section: Some(section), ..Device::new(id, "-K1", "") })).unwrap();
    }
    let dir = saved(&p);
    let path = dir.path().join("devices.json");
    let mut records: Vec<serde_json::Map<String, Value>> =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    for record in &mut records {
        record.remove("qualified_label");
    }
    std::fs::write(&path, serde_json::to_vec(&records).unwrap()).unwrap();
    let mut loaded = ecad_project::load(dir.path()).unwrap();
    let first = loaded.device_reference("=A-K1").unwrap().unwrap();
    let second = loaded.device_reference("=B-K1").unwrap().unwrap();
    assert_eq!(loaded.device_label(first), "=A-K1");
    assert_eq!(loaded.device_label(second), "=B-K1");
    loaded.apply(Command::RemoveDevice(first)).unwrap();
    let preview = loaded.preview_renumbering(ecad_model::renumber::Scope::TagScope(TagScope::Project)).unwrap();
    loaded.apply_renumbering(&preview).unwrap();
    assert_eq!(loaded.device_label(second), "=B-K1");
    let roundtrip = saved(&loaded);
    assert_eq!(ecad_project::format_of(roundtrip.path()).unwrap(), 4);
    assert_eq!(ecad_project::load(roundtrip.path()).unwrap(), loaded);
}
