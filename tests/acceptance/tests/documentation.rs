//! M14: the documentation set's model, persistence, languages, pagination and interfaces.
//! The cumulative retrofit scenario is in `lifecycle/documentation.rs`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test-only file

use ecad_editor::documents;
use ecad_editor::registry;
use ecad_editor::session::{Session, UiEvent};
use ecad_model::documentation::{DocKind, Print, Scope, TranslationKey};
use ecad_model::{Command, Project};
use ecad_project::state::Quiet;
use serde_json::json;
use std::path::Path;

fn generated(p: &Project) -> Project {
    let mut p = p.clone();
    let plan = documents::plan(&p, None, &Scope::all(), &Quiet).unwrap();
    p.apply(Command::Batch(plan.commands)).unwrap();
    p
}

fn conveyor() -> Project {
    ecad_model::conveyor::conveyor().unwrap()
}

#[test]
fn legacy_projects_stay_compatible_and_the_first_set_upgrades_the_format() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let p = conveyor();
    ecad_project::save(&p, root).unwrap();
    let legacy = ecad_project::format_of(root).unwrap();
    assert!(legacy < ecad_project::FORMAT_DOCUMENTATION);
    assert!(!root.join("documentation.json").exists());
    // A project without documentation loads, saves and releases exactly as before.
    let loaded = ecad_project::load(root).unwrap();
    assert!(loaded.documentation.is_empty());
    ecad_project::save(&loaded, root).unwrap();
    assert_eq!(ecad_project::format_of(root).unwrap(), legacy);
    assert_eq!(documents::release(&loaded, Some(root)), ecad_rules::release::validate(&loaded));
    assert!(
        ecad_editor::report::issue_documents(&loaded).unwrap().iter().all(|(n, _, _)| !n.starts_with("documentation/"))
    );

    // The first documentation set writes format 7, keeping the previous files as a backup.
    let mut docs = loaded.clone();
    let plan = documents::plan(&docs, Some(root), &Scope::all(), &Quiet).unwrap();
    docs.apply(Command::Batch(plan.commands)).unwrap();
    ecad_project::save(&docs, root).unwrap();
    assert_eq!(ecad_project::format_of(root).unwrap(), ecad_project::FORMAT_DOCUMENTATION);
    assert!(root.join("documentation.json").is_file());
    assert!(root.join(".ecad/backup-before-format-7/project.json").is_file());
    let reopened = ecad_project::load(root).unwrap();
    assert_eq!(reopened, docs, "save and load keep every page, id, content and setting");
    // Stable identities across save/load: a repeated generation is an empty plan.
    assert!(documents::plan(&reopened, Some(root), &Scope::all(), &Quiet).unwrap().is_empty());
    let mut session = Session::open(root).unwrap();
    session.handle(UiEvent::GenerateDocumentation { kinds: String::new(), strip: String::new() });
    assert!(session.frame(None, [0; 3]).status.contains("nothing to change"), "{}", session.frame(None, [0; 3]).status);

    // documentation.json in a folder of an older format is refused, not silently read.
    let old = tempfile::tempdir().unwrap();
    ecad_project::save(&loaded, old.path()).unwrap();
    std::fs::copy(root.join("documentation.json"), old.path().join("documentation.json")).unwrap();
    assert!(ecad_project::load(old.path()).is_err());
}

#[test]
fn generation_undo_redo_and_save_keep_identities_and_never_touch_engineering() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    ecad_project::save(&conveyor(), root).unwrap();
    let mut session = Session::open(root).unwrap();
    let before = session.editor().project().clone();
    session.handle(UiEvent::GenerateDocumentation { kinds: String::new(), strip: String::new() });
    let frame = session.frame(None, [0; 3]);
    assert!(frame.structure_change.is_some(), "generation is previewed first: {}", frame.status);
    assert_eq!(session.editor().project(), &before, "nothing changes before confirmation");
    session.handle(UiEvent::ConfirmStructureChange);
    let after = session.editor().project().clone();
    assert!(!after.documentation.pages.is_empty());
    assert_eq!(after.netlist(), before.netlist());
    assert_eq!(after.devices, before.devices);
    let ids: Vec<_> = after.documentation.pages.keys().copied().collect();
    session.handle(UiEvent::Key { key: ecad_editor::KeyName::Undo });
    assert_eq!(session.editor().project(), &before, "one undo step");
    session.handle(UiEvent::Key { key: ecad_editor::KeyName::Redo });
    assert_eq!(session.editor().project(), &after);
    session.handle(UiEvent::Save);
    let loaded = ecad_project::load(root).unwrap();
    assert_eq!(loaded.documentation.pages.keys().copied().collect::<Vec<_>>(), ids);
    // The window lists the pages and their state.
    session.handle(UiEvent::RefreshDocumentation);
    let frame = session.frame(None, [0; 3]);
    let status = frame.documentation.status.as_ref().unwrap();
    assert!(status.sheets.iter().all(|(_, _, state)| state == "current"), "{:?}", status.sheets);
    assert_eq!(frame.documentation.pages.len(), ids.len());
    // A documentation page shows like any page; nothing can be drawn on it.
    let page = frame.documentation.pages[0].id;
    session.handle(UiEvent::ShowPage { id: page });
    assert_eq!(session.frame(None, [0; 3]).page, page);
    let mut p = loaded.clone();
    let symbol = p.symbols.keys().next().unwrap().0.clone();
    let placed = registry::lower(
        &p,
        "place_symbol",
        &json!({"symbol": symbol, "page": p.pages[&page].name, "x": "20", "y": "20"}),
    );
    assert!(placed.is_err(), "nothing is drawn on a documentation page");
    assert_eq!(p, loaded);
    // Deleting a schematic page is unaffected; deleting a documentation page goes through its operation.
    assert!(p.apply(Command::RemovePage(page)).is_err());
    let deleted = registry::lower(&p, "remove_document_page", &json!({"page": p.pages[&page].name})).unwrap();
    p.apply(Command::Batch(deleted.commands)).unwrap();
    assert!(!p.pages.contains_key(&page));
    let plan = documents::plan(&p, None, &Scope::all(), &Quiet).unwrap();
    assert!(plan.added.is_empty(), "a deleted document isn't recreated");
    let restore =
        registry::lower(&p, "restore_document", &json!({"kind": loaded.documentation.pages[&page].key.kind.name()}))
            .unwrap();
    p.apply(Command::Batch(restore.commands)).unwrap();
    let plan = documents::plan(&p, None, &Scope::all(), &Quiet).unwrap();
    assert_eq!(plan.added.len(), 1, "restored, then regenerated with the same identity");
    p.apply(Command::Batch(plan.commands)).unwrap();
    assert!(p.pages.contains_key(&page));
}

#[test]
fn refinements_survive_regeneration_and_conflicts_are_reported() {
    let p = generated(&conveyor());
    let bom = p.documentation.pages.iter().find(|(_, d)| d.key.kind == DocKind::Bom).map(|(id, _)| *id).unwrap();
    let row = p.documentation.pages[&bom].generated.rows[0].key.clone();
    let mut q = p.clone();
    let l = registry::lower(
        &q,
        "set_document_cell",
        &json!({"page": q.pages[&bom].name, "row": row, "column": "description", "text": "Hand-written"}),
    )
    .unwrap();
    q.apply(Command::Batch(l.commands)).unwrap();
    assert!(documents::plan(&q, None, &Scope::all(), &Quiet).unwrap().is_empty(), "a refinement isn't staleness");
    // The generated description changes: the refinement stays and the conflict is listed.
    let number = p.documentation.pages[&bom].generated.rows[0].cells[2].clone();
    let product = q.parts.values().find(|x| x.number == number).unwrap().id;
    let mut part = q.parts[&product].clone();
    part.description = format!("{} (revised)", part.description);
    q.apply(Command::UpdatePart(part)).unwrap();
    let plan = documents::plan(&q, None, &Scope::all(), &Quiet).unwrap();
    assert!(plan.updated.iter().any(|k| k.kind == DocKind::Bom), "{:?}", plan.updated);
    assert!(plan.notes.iter().any(|n| n.contains("kept")), "the conflict is reported: {:?}", plan.notes);
    q.apply(Command::Batch(plan.commands.clone())).unwrap();
    assert_eq!(q.documentation.pages[&bom].shown(&row, "description").as_deref(), Some("Hand-written"));
    // Regeneration scoped to one kind leaves the others alone.
    let scope = registry::documentation::scope(&q, Some("legend"), None).unwrap();
    let plan = documents::plan(&q, None, &scope, &Quiet).unwrap();
    assert!(plan.updated.iter().chain(&plan.added).all(|k| k.kind == DocKind::Legend));
}

#[test]
fn second_language_never_translates_identifiers_and_falls_back_when_missing() {
    let mut p = conveyor();
    let motor = p.device_by_tag("-M1").unwrap().id;
    let channel = p.terminals.values().find(|t| t.channel.is_some()).unwrap().clone();
    let address = channel.channel.as_ref().unwrap().address.clone();
    let mut settings = p.documentation.settings.clone();
    settings.languages.secondary = "de".into();
    settings.languages.print = Print::Secondary;
    p.apply(Command::SetDocumentationSettings(Box::new(settings))).unwrap();
    // Missing translation: the primary text prints, and it's listed.
    assert_eq!(p.doc_text(TranslationKey::Device(motor), "Conveyor motor"), "Conveyor motor");
    assert!(p.missing_translations().iter().any(|(k, _)| *k == TranslationKey::Device(motor)));
    let before = p.clone();
    p.apply(Command::SetTranslation { key: TranslationKey::Device(motor), text: Some("Förderbandmotor".into()) })
        .unwrap();
    p.apply(Command::SetTranslation { key: TranslationKey::Channel(channel.id), text: Some("Kanal".into()) }).unwrap();
    assert_eq!(p.netlist(), before.netlist(), "a translation never alters connectivity");
    assert_eq!(p.devices, before.devices);
    assert_eq!(p.terminals, before.terminals);
    let docs = generated(&p);
    let plc: Vec<Vec<String>> = docs
        .documentation
        .pages
        .values()
        .filter(|d| d.key.kind == DocKind::PlcIo)
        .flat_map(|d| d.generated.rows.iter().map(|r| r.cells.clone()))
        .collect();
    let canonical = ecad_model::plc_address::canonical(&address).unwrap_or(address.clone());
    let row = plc.iter().find(|r| r[3] == canonical).unwrap();
    assert_eq!(row[5], "Kanal", "the comment prints in the second language");
    assert_eq!(row[3], canonical, "the address is never translated");
    // Column headings follow the built-in tables; tags and order numbers stay as they are.
    let bom = docs.documentation.pages.values().find(|d| d.key.kind == DocKind::Bom).unwrap();
    assert_eq!(bom.generated.columns[2].label, "Bestellnummer");
    let numbers: Vec<_> =
        ecad_reports::bom(&documents::engineering_only(&docs)).into_iter().map(|r| r.number).collect();
    for r in &bom.generated.rows {
        assert!(numbers.contains(&r.cells[2]) || r.cells[2] == docs.doc_label("to be selected"));
    }
    // Both languages: "primary / second". Deterministic: the same inputs, the same set.
    let mut both = p.clone();
    let mut settings = both.documentation.settings.clone();
    settings.languages.print = Print::Both;
    both.apply(Command::SetDocumentationSettings(Box::new(settings))).unwrap();
    assert_eq!(both.doc_text(TranslationKey::Device(motor), "Conveyor motor"), "Conveyor motor / Förderbandmotor");
    assert_eq!(generated(&both), generated(&both));
    // Translations can't name what doesn't exist or carry control characters.
    let mut bad = p.clone();
    assert!(
        bad.apply(Command::SetTranslation {
            key: TranslationKey::Device(ecad_model::DeviceId::new()),
            text: Some("x".into())
        })
        .is_err()
    );
    assert!(
        bad.apply(Command::SetTranslation { key: TranslationKey::Device(motor), text: Some("a\u{7}b".into()) })
            .is_err()
    );
}

#[test]
fn long_tables_paginate_with_repeated_headers_and_resolved_continuations() {
    let mut p = conveyor();
    // Many distinct products: the BOM runs over several sheets.
    let template = p.parts.values().next().unwrap().clone();
    let device = *p.devices.keys().next().unwrap();
    let mut parts = p.devices[&device].parts.clone();
    for n in 0..120 {
        let mut part = template.clone();
        part.id = ecad_model::ProductId::new();
        part.number = format!("EX-PAGINATE-{n:03}");
        p.apply(Command::AddPart(part.clone())).unwrap();
        let mut r = parts[0].clone();
        r.product = part.id;
        parts.push(r);
    }
    p.apply(Command::SetDeviceParts { id: device, parts }).unwrap();
    let docs = generated(&p);
    let mut sheets: Vec<_> = docs.documentation.pages.values().filter(|d| d.key.kind == DocKind::Bom).collect();
    sheets.sort_by_key(|d| d.key.sheet);
    assert!(sheets.len() >= 2, "{} BOM sheets", sheets.len());
    let per = ecad_model::documentation::rows_per_sheet(&docs.sheet);
    for (i, d) in sheets.iter().enumerate() {
        assert_eq!(d.generated.sheets as usize, sheets.len());
        assert_eq!(d.generated.columns, sheets[0].generated.columns, "the header repeats on every sheet");
        assert!(d.generated.rows.len() <= per);
        assert_eq!(d.key.sheet as usize, i + 1);
    }
    let rows: usize = sheets.iter().map(|d| d.generated.rows.len()).sum();
    assert_eq!(rows, ecad_reports::bom(&documents::engineering_only(&docs)).len(), "no row lost or repeated");
    // Continuation sheets follow one another and every page reference resolves.
    let names: Vec<_> = docs.pages_in_order().iter().map(|p| p.id).collect();
    let at: Vec<usize> = sheets.iter().map(|d| names.iter().position(|id| *id == d.key.page_id()).unwrap()).collect();
    assert!(at.windows(2).all(|w| w[1] == w[0] + 1), "{at:?}");
    assert!(documents::findings(&docs).iter().all(|f| f.rule != "page-reference"));
    // The rendering prints every sheet (one renderer, the drawing pipeline).
    for d in &sheets {
        let dxf = ecad_view::page_dxf(&docs, d.key.page_id()).unwrap();
        assert!(dxf.contains(&d.generated.columns[2].label));
        assert!(dxf.contains(&format!("Sheet {} of {}", d.key.sheet, sheets.len())));
    }
    // Shrinking the set removes the surplus sheets that nobody refined.
    let docs2 = generated(&docs);
    assert_eq!(docs2, docs, "repeatable");
}

fn mcp(server: &mut ecad_mcp::Server, id: u64, method: &str, params: serde_json::Value) -> serde_json::Value {
    server.handle(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})).unwrap()
}

#[test]
fn assistants_propose_documentation_and_never_bypass_approval_or_release() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    ecad_project::save(&conveyor(), root).unwrap();
    let original = ecad_project::load(root).unwrap();
    let mut server = ecad_mcp::Server::open(root).unwrap();
    mcp(&mut server, 0, "initialize", json!({"protocolVersion":"2025-06-18"}));
    server.handle(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    let tools = mcp(&mut server, 1, "tools/list", json!({}));
    let names: Vec<&str> =
        tools["result"]["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
    for name in ["documentation_status", "preview_document", "issued_documents", "prepare_generate_documentation"] {
        assert!(names.contains(&name), "{name}: {names:?}");
    }
    let status = mcp(&mut server, 2, "tools/call", json!({"name":"documentation_status","arguments":{}}));
    assert_eq!(status["result"]["isError"], false, "{status}");
    let proposal = mcp(&mut server, 3, "tools/call", json!({"name":"prepare_generate_documentation","arguments":{}}));
    assert_eq!(proposal["result"]["isError"], false, "{proposal}");
    let id = proposal["result"]["structuredContent"]["proposal"].as_str().unwrap().to_owned();
    assert_eq!(ecad_project::load(root).unwrap(), original, "an assistant only proposes");
    // A global operation needs the person's explicit confirmation in the app.
    let mut session = Session::open(root).unwrap();
    session.handle(UiEvent::ReviewProposal { id });
    session.handle(UiEvent::ApproveProposal { confirm_safety: false, confirm_global: false });
    assert!(session.frame(None, [0; 3]).review.is_some(), "refused without the global confirmation");
    session.handle(UiEvent::ApproveProposal { confirm_safety: false, confirm_global: true });
    let frame = session.frame(None, [0; 3]);
    assert!(frame.review.is_none(), "{}", frame.status);
    assert!(!ecad_project::load(root).unwrap().documentation.is_empty());
    // Trusted automation can't apply it either: generation is outside every automation scope.
    let refused = ecad_editor::change::automate(
        root,
        "generate_documentation",
        &json!({}),
        true,
        ecad_editor::change::Actor::Cli {
            user: "ci".into(),
            host: "h".into(),
            command: "ecad".into(),
            version: "0".into(),
        },
    );
    assert!(refused.is_err());
    // The release check MCP reports is the common gate with the documentation rules.
    let mut server = ecad_mcp::Server::open(root).unwrap();
    mcp(&mut server, 0, "initialize", json!({"protocolVersion":"2025-06-18"}));
    let check = mcp(&mut server, 4, "tools/call", json!({"name":"release_check","arguments":{}}));
    let loaded = ecad_project::load(root).unwrap();
    assert_eq!(
        check["result"]["structuredContent"]["releasable"].as_bool().unwrap(),
        documents::release(&loaded, Some(root)).releasable()
    );
    // Issued documents of a baseline that doesn't exist: an error, not a regeneration.
    let issued = mcp(&mut server, 5, "tools/call", json!({"name":"issued_documents","arguments":{"baseline":"nope"}}));
    assert_eq!(issued["result"]["isError"], true, "{issued}");
}

#[test]
fn the_cli_reports_status_and_previews_without_applying() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    ecad_project::save(&conveyor(), root).unwrap();
    let ctx = ecad_editor::library::Context::load(root, &conveyor(), &ecad_editor::change::Actor::person());
    let s = registry::query_with(&ctx, &ecad_project::load(root).unwrap(), "documentation_status", &json!({})).unwrap();
    assert_eq!(s["consistent"], true, "a project without documentation requires none");
    assert!(s["sheets"].as_array().unwrap().iter().all(|x| x["state"] == "missing"));
    // A dry run changes nothing.
    let done = ecad_editor::change::automate(
        root,
        "generate_documentation",
        &json!({}),
        false,
        ecad_editor::change::Actor::Cli {
            user: "ci".into(),
            host: "h".into(),
            command: "ecad".into(),
            version: "0".into(),
        },
    )
    .unwrap();
    assert!(done.record.is_none());
    assert!(ecad_project::load(root).unwrap().documentation.is_empty());
    let _ = Path::new(".");
}

#[test]
fn required_continuation_and_canonical_overrides_block_release() {
    let mut p = conveyor();
    let template = p.parts.values().next().unwrap().clone();
    let device = *p.devices.keys().next().unwrap();
    let mut parts = p.devices[&device].parts.clone();
    for n in 0..120 {
        let mut part = template.clone();
        part.id = ecad_model::ProductId::new();
        part.number = format!("EX-REQUIRED-{n:03}");
        p.apply(Command::AddPart(part.clone())).unwrap();
        let mut r = parts[0].clone();
        r.product = part.id;
        parts.push(r);
    }
    p.apply(Command::SetDeviceParts { id: device, parts }).unwrap();
    let docs = generated(&p);
    let mut missing = docs.clone();
    let continuation =
        docs.documentation.pages.iter().find(|(_, d)| d.key.kind == DocKind::Bom && d.key.sheet == 2).unwrap();
    let cmds = ecad_model::documentation::delete_page(&missing, *continuation.0).unwrap();
    missing.apply(Command::Batch(cmds)).unwrap();
    missing = generated(&missing);
    assert!(!documents::status(&missing, None, &Quiet).unwrap().consistent);
    assert!(documents::release(&missing, None).blocking.iter().any(|b| b.rule == "documentation-missing"));

    for (kind, column, value, rule) in [
        (DocKind::Bom, "quantity", "999999", "bom-quantity"),
        (DocKind::PlcIo, "address", "I999.0", "plc-io"),
        (DocKind::Terminals, "inside", "wrong destination", "terminal-reference"),
    ] {
        let mut edited = docs.clone();
        let (page, d) =
            docs.documentation.pages.iter().find(|(_, d)| d.key.kind == kind && !d.generated.rows.is_empty()).unwrap();
        let cell = ecad_model::documentation::cell_key(&d.generated.rows[0].key, column);
        edited.apply(Command::SetDocumentCell { page: *page, cell, text: Some(value.into()) }).unwrap();
        edited = generated(&edited);
        assert!(documents::release(&edited, None).blocking.iter().any(|b| b.rule == rule), "{kind:?}");
    }
}

#[test]
fn issued_tag_csv_quotes_carriage_returns() {
    let mut p = conveyor();
    let terminal = p.terminals.values_mut().find(|t| t.channel.is_some()).unwrap();
    terminal.channel.as_mut().unwrap().comment = "first\rsecond".into();
    assert!(documents::tia_csv(&p).contains("\"first\rsecond\""));
}

#[test]
fn documentation_integrity_handles_untrusted_counts_and_future_strips() {
    let plain = ecad_model::sample::start_circuit().unwrap();
    let docs = generated(&plain);
    assert!(docs.documentation.settings.required.contains(&DocKind::Terminals));
    assert!(!documents::findings(&docs).iter().any(|f| f.rule == "documentation-missing"));
    let mut later = ecad_model::sample::with_terminals().unwrap();
    later.documentation.settings = docs.documentation.settings.clone();
    assert!(
        documents::release(&later, None)
            .blocking
            .iter()
            .any(|b| b.rule == "documentation-missing" && b.message.contains("terminal"))
    );

    let mut damaged = docs.clone();
    let d = damaged.documentation.pages.values_mut().next().unwrap();
    d.generated.sheets = u32::MAX;
    assert!(documents::findings(&damaged).iter().any(|f| f.rule == "page-reference"));
    let (page, d) = docs.documentation.pages.iter().next().unwrap();
    let mut bad = d.clone();
    bad.key.sheet = 2;
    bad.generated.sheets = 2;
    assert!(damaged.apply(Command::PutDocumentPage { page: *page, document: Some(Box::new(bad)) }).is_err());

    let mut orphan = docs.clone();
    let (page, d) = orphan.documentation.pages.iter_mut().find(|(_, d)| d.key.kind == DocKind::Contents).unwrap();
    let cell = ecad_model::documentation::cell_key("removed-row", "description");
    d.overrides.insert(cell.clone(), "Preserve my description".into());
    let page = *page;
    assert!(documents::findings(&orphan).iter().any(|f| f.rule == "documentation-orphaned"));
    orphan.apply(Command::SetDocumentCell { page, cell, text: None }).unwrap();
    assert!(!documents::findings(&orphan).iter().any(|f| f.rule == "documentation-orphaned"));
}
