//! M14 acceptance: the documentation set on the M13 generated conveyor and its retrofit,
//! through issue, retrofit, reissue, archive and recovery (ROADMAP M14, cumulative scenario
//! steps 1–16), with the negative cases: inconsistent or incomplete documentation blocks
//! release and never blocks draft work.

use super::*;
use ecad_editor::documents;
use ecad_model::documentation::{DocKind, Scope};
use std::collections::BTreeMap;

fn sha(bytes: &[u8]) -> String {
    state::sha256(bytes)
}

fn page_bytes(root: &Path, p: &Project) -> BTreeMap<ecad_model::PageId, Vec<u8>> {
    p.pages.keys().map(|id| (*id, std::fs::read(root.join(format!("pages/{}.json", id.0))).unwrap())).collect()
}

fn generate(root: &Path) -> Value {
    edit(root, &[("generate_documentation", json!({}))]).unwrap().remove(0)
}

fn status(root: &Path) -> documents::Status {
    documents::status(&ecad_project::load(root).unwrap(), Some(root), &Quiet).unwrap()
}

fn rules(r: &ecad_rules::release::Release) -> BTreeSet<&'static str> {
    r.blocking.iter().map(|b| b.rule).collect()
}

/// Every issued document of `b`, retrieved into a fresh folder: name → SHA-256 of the bytes
/// written, checked against the record.
fn retrieve(root: &Path, b: &lc::BaselineRef) -> BTreeMap<String, String> {
    let out = tempfile::tempdir().unwrap();
    let files = documents::retrieve_issued(root, &b.id, out.path()).unwrap();
    let mut got = BTreeMap::new();
    for f in files {
        let bytes = std::fs::read(out.path().join(&f.name)).unwrap();
        assert_eq!(sha(&bytes), f.sha256, "{} retrieved byte for byte", f.name);
        got.insert(f.name, f.sha256);
    }
    got
}

fn doc_rows(p: &Project, kind: DocKind) -> Vec<Vec<String>> {
    p.pages_in_order()
        .into_iter()
        .filter_map(|page| p.documentation.pages.get(&page.id))
        .filter(|d| d.key.kind == kind)
        .flat_map(|d| d.generated.rows.iter().map(|r| r.cells.clone()))
        .collect()
}

/// Both interruption states of a real save (staged files only; journal written and one file
/// renamed): reopening recovers exactly the committed or the new documentation set.
pub(super) fn interrupted_save(
    before: &[(PathBuf, Vec<u8>)],
    after: &[(PathBuf, Vec<u8>)],
    old: &Project,
    new: &Project,
) {
    interrupted_save_of(before, after, old, new, "documentation.json");
}

/// [`interrupted_save`] for a save that rewrites `rewritten` (M15: `cable-routes.json`).
pub(super) fn interrupted_save_of(
    before: &[(PathBuf, Vec<u8>)],
    after: &[(PathBuf, Vec<u8>)],
    old: &Project,
    new: &Project,
    rewritten: &str,
) {
    let was: BTreeMap<_, _> = before.iter().map(|(p, b)| (p, b)).collect();
    let now: BTreeMap<_, _> = after.iter().map(|(p, b)| (p, b)).collect();
    let object = |p: &Path| p.starts_with(".ecad/objects") || p.starts_with("objects");
    let replace: Vec<_> =
        now.iter().filter(|(p, b)| !object(p) && was.get(*p) != Some(*b)).map(|(p, _)| (*p).clone()).collect();
    let delete: Vec<_> = was.keys().filter(|p| !object(p) && !now.contains_key(*p)).map(|p| (*p).clone()).collect();
    assert!(replace.iter().any(|p| p.ends_with(rewritten)), "{rewritten} is rewritten: {replace:?}");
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
        for (path, bytes) in after.iter().filter(|(p, _)| object(p)) {
            write(&root.join(path), bytes);
        }
        for path in &replace {
            write(&root.join(format!("{}{}", path.to_string_lossy(), ecad_project::store::STAGED)), now[path]);
        }
        if publish {
            let names =
                |paths: &[PathBuf]| paths.iter().map(|p| p.to_string_lossy().replace('\\', "/")).collect::<Vec<_>>();
            write(
                &root.join(ecad_project::store::JOURNAL),
                &serde_json::to_vec(&json!({"replace":names(&replace),"delete":names(&delete)})).unwrap(),
            );
            let first = &replace[0];
            if root.join(first).exists() {
                std::fs::remove_file(root.join(first)).unwrap();
            }
            std::fs::rename(
                root.join(format!("{}{}", first.to_string_lossy(), ecad_project::store::STAGED)),
                root.join(first),
            )
            .unwrap();
        }
        let recovered = ecad_project::load(root).unwrap();
        assert_eq!(&recovered, if publish { new } else { old }, "recovery publish={publish}");
        assert!(state::verify(root, &Quiet).unwrap().clean());
        assert!(!ecad_project::store::has_staged(root).unwrap());
    }
}

#[test]
fn the_documentation_set_is_issued_reissued_and_preserved_through_the_retrofit() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    prepared_retrofit_original(root);
    let engineering = ecad_project::load(root).unwrap();
    let schematic_bytes = page_bytes(root, &engineering);
    let schematic_names: Vec<String> = engineering.pages_in_order().iter().map(|p| p.name.clone()).collect();
    assert!(engineering.documentation.is_empty(), "a project that never generated documentation has none");
    // A project without documentation requires none: the gate is unchanged for it.
    assert!(documents::release(&engineering, Some(root)).releasable());

    // 1. Generate the original documentation set (a person's reviewed edit).
    let result = generate(root);
    let generated = ecad_project::load(root).unwrap();
    let added = result["added"].as_array().unwrap().len();
    assert_eq!(generated.documentation.pages.len(), added);
    assert!(result["updated"].as_array().unwrap().is_empty() && result["removed"].as_array().unwrap().is_empty());
    for kind in DocKind::ALL {
        assert!(generated.documentation.pages.values().any(|d| d.key.kind == kind), "{} generated", kind.name());
        assert!(generated.documentation.settings.required.contains(&kind), "{} required from now on", kind.name());
    }
    let names: Vec<String> = generated.pages_in_order().iter().map(|p| p.name.clone()).collect();
    assert!(names[0].starts_with('D'), "front matter first: {names:?}");
    let schematics_in_order: Vec<String> = names.iter().filter(|n| schematic_names.contains(n)).cloned().collect();
    assert_eq!(schematics_in_order, schematic_names, "no schematic renamed or reordered");
    assert_eq!(generated.netlist(), engineering.netlist(), "generation never alters connectivity");
    let ids = |p: &Project| (p.devices.clone(), p.terminals.clone(), p.connections.clone(), p.cables.clone());
    assert!(ids(&generated) == ids(&engineering), "no device, terminal, wire or cable changed");
    for (id, bytes) in &schematic_bytes {
        let now = std::fs::read(root.join(format!("pages/{}.json", id.0))).unwrap();
        // The page record may only get a respaced sort key when front matter goes first.
        let (a, b): (Value, Value) = (serde_json::from_slice(bytes).unwrap(), serde_json::from_slice(&now).unwrap());
        let strip = |mut v: Value| {
            v.as_object_mut().map(|o| o.remove("order"));
            v
        };
        assert_eq!(strip(a), strip(b), "schematic page {} unchanged", id.0);
    }
    // The schematic drawings differ only in the title block's page count and next page (as
    // for any added page, M13): every other line of their DXF is the same.
    for id in engineering.pages.keys() {
        let (a, b) = (ecad_view::page_dxf(&generated, *id).unwrap(), ecad_view::page_dxf(&engineering, *id).unwrap());
        let (a, b): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
        assert_eq!(a.len(), b.len(), "page {} draws the same entities", id.0);
        let differing = a.iter().zip(&b).filter(|(x, y)| x != y).count();
        assert!(differing <= 4, "page {}: {differing} DXF lines differ", id.0);
    }
    // Repeated generation with unchanged inputs is an empty plan.
    let again = registry::lower_with(
        &ecad_editor::library::Context::load(root, &generated, &person()),
        &generated,
        "generate_documentation",
        &json!({}),
    );
    assert!(again.unwrap_err().contains("nothing to change"));

    // 2. Verify the set against the model.
    let s = status(root);
    assert!(s.consistent, "{:?}", s);
    assert!(s.sheets.iter().all(|x| x.state == "current"), "{:?}", s.sheets);
    let bom = doc_rows(&generated, DocKind::Bom);
    let reported = ecad_reports::bom(&documents::engineering_only(&generated));
    assert_eq!(bom.len(), reported.len());
    for (row, r) in bom.iter().zip(&reported) {
        assert_eq!(row[1], r.quantity.to_string(), "BOM quantity of {}", r.number);
    }
    let plc = doc_rows(&generated, DocKind::PlcIo);
    let channels = generated.terminals.values().filter(|t| t.channel.is_some()).count();
    for address in retrofit::ADDRESSES {
        let row = plc.iter().find(|r| r[3] == address).unwrap_or_else(|| panic!("{address} listed"));
        assert_eq!(row[8], "reserved", "{address} is a reserved resource");
    }
    let (tags, skipped) = ecad_exchange::tia::tags(&generated);
    assert!(skipped.is_empty());
    assert_eq!(tags.len(), channels, "the TIA tag table corresponds exactly to the PLC channels");
    let strips = generated.documentation.pages.values().filter(|d| d.key.kind == DocKind::Terminals).count();
    assert!(strips >= 2, "one terminal diagram per strip");
    // Every page reference resolves, including continuation sheets.
    assert!(!documents::findings(&generated).iter().any(|f| f.rule == "page-reference"));

    // 3. Approve, release and store the issued documents.
    let (release0, as_built) = initial_as_built(root);
    let (b0, _) = lc::read_baseline(root, &release0.id).unwrap();
    let issued0: BTreeMap<String, String> = b0.issued.iter().map(|d| (d.name.clone(), d.sha256.clone())).collect();
    for name in ["documentation/index.json", "documentation/tia-tags.csv", "drawings/drawings.pdf", "reports/bom.csv"] {
        assert!(issued0.contains_key(name), "{name} issued: {:?}", issued0.keys());
    }
    let tia = ecad_project::objects::read(root, &issued0["documentation/tia-tags.csv"]).unwrap().unwrap();
    assert_eq!(String::from_utf8(tia).unwrap().lines().count(), channels + 1, "one tag per channel");

    // 4. Save, close and reopen.
    let reopened = ecad_project::load(root).unwrap();
    assert_eq!(reopened, generated);
    let mut session = ecad_editor::session::Session::open(root).unwrap();
    session.handle(ecad_editor::session::UiEvent::RefreshDocumentation);
    let frame = session.frame(None, [0; 3]);
    assert_eq!(frame.documentation.pages.len(), generated.documentation.pages.len());
    drop(session);

    // 5. Retrieve the issued documents: byte-identical hashes.
    assert_eq!(retrieve(root, &release0), issued0);

    // 6. Open a package and add the second conveyor through the M13 workflow.
    lifecycle::open_package(root, &person(), "Second drive and sensors", "Retrofit").unwrap();
    let before = ecad_project::load(root).unwrap();
    let before_pages = page_bytes(root, &before);
    let mut scratch = before.clone();
    let mut ops = Vec::new();
    let [drive, first, second] = retrofit::extension(&mut scratch, &mut ops);
    ops.push(OpCall { op: "generate_circuit_schematic".into(), args: json!({"section":"=CONV2"}) });
    let calls: Vec<(&str, Value)> = ops.iter().map(|c| (c.op.as_str(), c.args.clone())).collect();
    edit(root, &calls).unwrap();
    let extended = ecad_project::load(root).unwrap();
    for instance in [&drive, &first, &second] {
        assert!(extended.template_instances[&instance.id].generation.is_some());
    }
    let stale = status(root);
    assert!(!stale.consistent);
    let release_now = documents::release(&extended, Some(root));
    assert!(rules(&release_now).contains("documentation-stale"), "{}", release_now.summary());

    // 7. Regenerate only the affected documents.
    let result = generate(root);
    let regenerated = ecad_project::load(root).unwrap();
    let updated: BTreeSet<String> =
        result["updated"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect();
    for kind in ["bom", "plc-io", "cables", "change-report"] {
        assert!(updated.iter().any(|u| u.starts_with(kind)), "{kind} regenerated: {updated:?}");
    }
    let mut untouched = 0;
    for (page, d) in &before.documentation.pages {
        let now = &regenerated.documentation.pages[page];
        if now.generated == d.generated {
            untouched += 1;
            assert!(!updated.contains(&d.key.label()));
            assert_eq!(
                std::fs::read(root.join(format!("pages/{}.json", page.0))).unwrap(),
                before_pages[page],
                "unaffected document page {} unchanged",
                d.key.label()
            );
        } else {
            assert!(updated.contains(&d.key.label()), "{} changed without being listed", d.key.label());
        }
    }
    assert!(untouched > 0, "an unaffected document keeps its page byte for byte");
    assert!(status(root).consistent);

    // 8. The BOM, terminal, cable and PLC additions.
    let bom = doc_rows(&regenerated, DocKind::Bom);
    for number in ["EX-MOTOR-055", "EX-PROTECTOR-16", "EX-CONTACTOR-R", "EX-PHOTOELECTRIC-R", "EX-PHOTOELECTRIC-R2"] {
        assert!(bom.iter().any(|r| r[2] == number && r[1] != "0"), "{number} on the BOM");
    }
    let plc = doc_rows(&regenerated, DocKind::PlcIo);
    for address in retrofit::ADDRESSES {
        let row = plc.iter().find(|r| r[3] == address).unwrap();
        assert_eq!(row[8], "used", "{address} now used by the extension");
    }
    let cables = doc_rows(&regenerated, DocKind::Cables);
    let cable_tags = |p: &Project| p.cables.values().map(|c| c.tag.clone()).collect::<BTreeSet<_>>();
    for tag in cable_tags(&regenerated).difference(&cable_tags(&before)) {
        assert!(cables.iter().any(|r| r[0] == *tag), "new cable {tag} listed");
    }
    let terminals = doc_rows(&regenerated, DocKind::Terminals);
    let before_terminals = doc_rows(&before, DocKind::Terminals);
    assert!(terminals.len() >= before_terminals.len() + 3, "the new terminals are documented");
    let (tags, _) = ecad_exchange::tia::tags(&regenerated);
    assert_eq!(tags.len(), regenerated.terminals.values().filter(|t| t.channel.is_some()).count());

    // 9. The change report lists the physical additions and the documents to reissue.
    let change = doc_rows(&regenerated, DocKind::ChangeReport);
    assert!(change.iter().any(|r| r[0] == "physical work" && r[1] == "install"), "{change:?}");
    for document in ["Bill of materials", "PLC I/O list", "Cable list"] {
        assert!(change.iter().any(|r| r[0] == "reissue" && r[2] == document), "{document} to reissue");
    }
    assert!(change.iter().any(|r| r[0] == "reissue" && r[2].starts_with("Terminal strip")));

    // 10. The original schematic pages and identifiers are unchanged.
    for (id, bytes) in &before_pages {
        if !before.documentation.pages.contains_key(id) {
            assert_eq!(&std::fs::read(root.join(format!("pages/{}.json", id.0))).unwrap(), bytes);
        }
    }
    for (id, device) in &before.devices {
        assert_eq!(regenerated.devices[id].tag, device.tag);
    }

    // 11. The previous release stays immutable.
    assert!(lc::verify_baseline(root, &b0, false).unwrap().complete());
    assert_eq!(retrieve(root, &release0), issued0);
    assert_eq!(lifecycle::load_baseline(root, &release0).unwrap().1.documentation, generated.documentation);

    // 12. Release a new baseline (after the new requirements and selections are verified by a
    // person, as the M13 original's were).
    let section = ecad_model::SectionId::from_u128(0x130);
    let mut verification = ecad_editor::session::Session::open(root).unwrap();
    let verify: Vec<_> = regenerated
        .requirements
        .items
        .values()
        .filter(|r| r.section == section)
        .flat_map(|r| r.parameters.keys().map(move |k| (r.id, k.clone())))
        .collect();
    for (id, key) in verify {
        verification.handle(ecad_editor::session::UiEvent::Product {
            op: "verify_requirement".into(),
            args: json!({"requirement":id,"parameter":key}),
        });
        if verification.frame(None, [0; 3]).product_change.is_some() {
            verification.handle(ecad_editor::session::UiEvent::ConfirmProductChange { confirm_safety: true });
        }
    }
    verification.save();
    drop(verification);
    let regenerated = ecad_project::load(root).unwrap();
    let gate = documents::release(&regenerated, Some(root));
    let unverified: BTreeSet<String> = gate
        .blocking
        .iter()
        .filter(|b| b.rule == "unverified-data")
        .map(|b| b.message.split(':').next().unwrap().to_owned())
        .collect();
    let verify: Vec<(&str, Value)> =
        unverified.iter().map(|p| ("verify_product", json!({"product": p, "fields": "all"}))).collect();
    if !verify.is_empty() {
        edit(root, &verify).unwrap();
    }
    let ready = ecad_project::load(root).unwrap();
    let gate = documents::release(&ready, Some(root));
    assert!(gate.releasable(), "{}", gate.summary());
    let release1 = approve_and_release(root);
    let (b1, _) = lc::read_baseline(root, &release1.id).unwrap();
    assert_eq!(b1.kind, BaselineKind::Revision);
    let issued1: BTreeMap<String, String> = b1.issued.iter().map(|d| (d.name.clone(), d.sha256.clone())).collect();
    assert_ne!(issued1["documentation/index.json"], issued0["documentation/index.json"]);

    // 13. Retrieve both releases.
    assert_eq!(retrieve(root, &release0), issued0);
    assert_eq!(retrieve(root, &release1), issued1);
    // Working-project changes never alter issued documents.
    lifecycle::open_package(root, &person(), "Translations", "Second language").unwrap();
    edit(root, &[("set_documentation_language", json!({"secondary":"de","print":"both"}))]).unwrap();
    assert_eq!(retrieve(root, &release1), issued1);

    // 14. Archive and restore with the issued documents.
    let out = tempfile::tempdir().unwrap();
    let file = out.path().join("conveyor.ecad.zip");
    ecad_editor::archive::archive(root, &file).unwrap();
    let restored = out.path().join("restored");
    ecad_editor::archive::restore(&file, &restored).unwrap();
    assert_eq!(retrieve(&restored, &release0), issued0);
    assert_eq!(retrieve(&restored, &release1), issued1);
    assert_eq!(ecad_project::load(&restored).unwrap(), ecad_project::load(root).unwrap());

    // 15. Interrupted save and interrupted release recovery.
    let committed = ecad_project::load(root).unwrap();
    let mut changed = committed.clone();
    let plan = documents::plan(&changed, Some(root), &Scope::all(), &Quiet).unwrap();
    changed.apply(ecad_model::Command::Batch(plan.commands)).unwrap();
    let before_save = files(root);
    ecad_project::save(&changed, root).unwrap();
    interrupted_save(&before_save, &files(root), &committed, &changed);
    // Both languages printed: regenerating changes the documents' texts, nothing else.
    assert!(status(root).consistent, "{:?}", status(root));
    let (_, comparison) = lifecycle::package_report(root, &Quiet).unwrap();
    lifecycle::approve_package(root, &person(), &reviewed(root), &comparison.impact.digest).unwrap();
    let count = lc::baselines(root).unwrap().len();
    ecad_project::objects::fail_write_at(Some(1));
    let crashed = lifecycle::release(root, &person(), &reviewed(root), &BaselineOptions::default());
    ecad_project::objects::fail_write_at(None);
    assert!(crashed.is_err(), "the release was interrupted");
    assert_eq!(lc::baselines(root).unwrap().len(), count, "no apparently valid partial release");
    assert!(state::verify(root, &Quiet).unwrap().clean());
    let release2 = lifecycle::release(root, &person(), &reviewed(root), &BaselineOptions::default()).unwrap().1;
    let issued2 = retrieve(root, &release2);
    assert!(issued2.contains_key("documentation/index.json"));

    // 16. Inconsistent or incomplete documentation blocks release, never draft work.
    lifecycle::open_package(root, &person(), "Negative cases", "M14 F").unwrap();
    // After a release the change report compares with it: the next issue's report is due.
    let due = documents::release(&ecad_project::load(root).unwrap(), Some(root));
    assert_eq!(rules(&due), ["documentation-stale"].into(), "{}", due.summary());
    let result = generate(root);
    assert_eq!(result["updated"], json!(["change-report sheet 1"]), "only the change report");
    let base = ecad_project::load(root).unwrap();
    assert!(documents::release(&base, Some(root)).releasable(), "{}", documents::release(&base, Some(root)).summary());
    // Stale: an engineering edit after generation.
    let motor = base.device_by_tag("-M1").unwrap().id;
    edit(root, &[("edit_device", json!({"tag":"-M1","description":"Conveyor motor, revised"}))]).unwrap();
    let p = ecad_project::load(root).unwrap();
    assert_eq!(p.devices[&motor].description, "Conveyor motor, revised", "draft work goes on");
    let blocked = documents::release(&p, Some(root));
    assert!(rules(&blocked).contains("documentation-stale"), "{}", blocked.summary());
    // Drafts, previews and working exports never need release approval.
    let draft =
        lifecycle::create_baseline(root, &person(), &BaselineOptions { name: "Draft".into(), ..Default::default() });
    assert!(draft.is_ok(), "{draft:?}");
    let preview = registry::lower_with(
        &ecad_editor::library::Context::load(root, &p, &person()),
        &p,
        "generate_documentation",
        &json!({}),
    )
    .unwrap();
    assert!(!preview.commands.is_empty());
    assert!(ecad_editor::report::issue_documents(&p).is_ok());
    // The release itself is refused by the common gate.
    let (_, comparison) = lifecycle::package_report(root, &Quiet).unwrap();
    lifecycle::approve_package(root, &person(), &reviewed(root), &comparison.impact.digest).unwrap();
    let refused = lifecycle::release(root, &person(), &reviewed(root), &BaselineOptions::default()).unwrap_err();
    assert!(refused.contains("documentation-stale"), "{refused}");
    // Missing required documentation: a deleted BOM page.
    let mut q = p.clone();
    let plan = documents::plan(&q, Some(root), &Scope::all(), &Quiet).unwrap();
    q.apply(ecad_model::Command::Batch(plan.commands)).unwrap();
    assert!(documents::release(&q, Some(root)).releasable(), "{}", documents::release(&q, Some(root)).summary());
    let bom_pages: Vec<_> =
        q.documentation.pages.iter().filter(|(_, d)| d.key.kind == DocKind::Bom).map(|(id, _)| *id).collect();
    let mut missing = q.clone();
    for page in &bom_pages {
        let cmds = ecad_model::documentation::delete_page(&missing, *page).unwrap();
        missing.apply(ecad_model::Command::Batch(cmds)).unwrap();
    }
    assert!(rules(&documents::release(&missing, Some(root))).contains("documentation-missing"));
    // Broken page reference: a refinement naming a page that doesn't exist.
    let contents = q.documentation.pages.iter().find(|(_, d)| d.key.kind == DocKind::Contents).unwrap();
    let row = contents.1.generated.rows[0].key.clone();
    let mut broken = q.clone();
    broken
        .apply(ecad_model::Command::SetDocumentCell {
            page: *contents.0,
            cell: ecad_model::documentation::cell_key(&row, "page"),
            text: Some("Z99".into()),
        })
        .unwrap();
    assert!(rules(&documents::release(&broken, Some(root))).contains("page-reference"));
    // Inconsistent BOM quantity, cable and terminal references, PLC I/O mismatch.
    let mut zero = q.clone();
    let mut device = zero.devices[&motor].clone();
    device.parts[0].quantity = 0;
    zero.devices.insert(motor, device);
    assert!(rules(&documents::release(&zero, Some(root))).contains("bom-quantity"));
    let mut cable = q.clone();
    let cored: Vec<_> = cable.connections.values().filter(|w| w.spec.cable.is_some()).map(|w| w.id).take(2).collect();
    assert_eq!(cored.len(), 2);
    let core = cable.connections[&cored[0]].spec.cable.clone();
    cable.connections.get_mut(&cored[1]).unwrap().spec.cable = core;
    assert!(rules(&documents::release(&cable, Some(root))).contains("cable-reference"));
    let mut terminal = q.clone();
    let strip_terminals: Vec<_> = terminal.terminals.values().filter(|t| !t.point.is_empty()).map(|t| t.id).collect();
    let (a, b) = (
        strip_terminals[0],
        strip_terminals.iter().copied().find(|t| {
            let (x, y) = (&terminal.terminals[&strip_terminals[0]], &terminal.terminals[t]);
            x.device == y.device && x.group != y.group
        }),
    );
    let b = b.expect("a strip with two terminals");
    let name = terminal.terminals[&a].designation.clone();
    terminal.terminals.get_mut(&b).unwrap().designation = name;
    assert!(rules(&documents::release(&terminal, Some(root))).contains("terminal-reference"));
    let mut plc = q.clone();
    let channel = plc.terminals.values().find(|t| t.channel.is_some()).unwrap().id;
    plc.terminals.get_mut(&channel).unwrap().channel.as_mut().unwrap().address = "not an address".into();
    assert!(rules(&documents::release(&plc, Some(root))).contains("plc-io"));
    // Unresolved selections show "to be selected" and block through the common gate.
    let mut tbs = q.clone();
    let mut placeholder = tbs.parts[&tbs.devices[&motor].parts[0].product].clone();
    placeholder.id = ecad_model::ProductId::new();
    placeholder.kind = ecad_model::product::ProductKind::Generic;
    tbs.parts.insert(placeholder.id, placeholder.clone());
    tbs.devices.get_mut(&motor).unwrap().parts[0].product = placeholder.id;
    let r = documents::release(&tbs, Some(root));
    assert!(rules(&r).contains("unresolved-selection"), "{}", r.summary());
    let bom = documents::produce(&tbs, Some(root), &Scope::all(), &Quiet).unwrap();
    let to_be_selected = tbs.doc_label("to be selected");
    assert!(
        bom.iter()
            .filter(|s| s.key.kind == DocKind::Bom)
            .flat_map(|s| &s.content.rows)
            .any(|r| r.cells[2] == to_be_selected),
        "an unresolved selection prints as to be selected"
    );
    // A missing or corrupt committed baseline record fails closed, including on the
    // model-only legacy path where the change report cannot discover the corruption.
    let record = root.join(lc::baseline_path(&release0.id));
    let bytes = std::fs::read(&record).unwrap();
    let mut legacy = q.clone();
    legacy.documentation = Default::default();
    std::fs::write(&record, b"corrupted").unwrap();
    assert!(rules(&documents::release(&legacy, Some(root))).contains("issued-artifact"));
    std::fs::remove_file(&record).unwrap();
    assert!(rules(&documents::release(&legacy, Some(root))).contains("issued-artifact"));
    std::fs::write(&record, bytes).unwrap();
    // A missing or damaged issued artifact is detected.
    let victim = b1.issued.iter().find(|d| d.name == "documentation/index.json").unwrap().sha256.clone();
    let path = root.join("objects").join(&victim);
    let path = if path.exists() { path } else { root.join(".ecad/objects").join(&victim) };
    let saved = std::fs::read(&path).unwrap();
    std::fs::write(&path, b"corrupted").unwrap();
    assert!(rules(&documents::release(&q, Some(root))).contains("issued-artifact"));
    assert!(documents::retrieve_issued(root, &release1.id, out.path().join("bad").as_path()).is_err());
    std::fs::write(&path, &saved).unwrap();
    assert_eq!(retrieve(root, &release1), issued1);
    // A translation changes texts only: connectivity and identities stay.
    let mut translated = q.clone();
    translated
        .apply(ecad_model::Command::SetTranslation {
            key: ecad_model::documentation::TranslationKey::Device(motor),
            text: Some("Förderbandmotor".into()),
        })
        .unwrap();
    assert_eq!(translated.netlist(), q.netlist());
    assert!(ids(&translated) == ids(&q));
    assert!(as_built.id != release1.id);
}
