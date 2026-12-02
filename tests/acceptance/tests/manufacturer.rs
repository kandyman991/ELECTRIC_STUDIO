//! Exercise both manufacturer formats through the contained worker and M9 library transaction.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test-only file

use ecad_editor::change::Actor;
use ecad_editor::library as workflow;
use ecad_exchange::{products::Format, worker};
use ecad_model::catalogue::{Action, Decisions, ImportPlan, ImportProfile};
use ecad_model::product::{Alias, AliasKind, Choice, SpecValue, Verification};
use ecad_project::{library, objects};
use std::sync::{Arc, atomic::AtomicBool};

const XML: &str = include_str!("../../../crates/ecad-exchange/tests/fixtures/manufacturer/bmecat.xml");
const JSON: &str = include_str!("../../../crates/ecad-exchange/tests/fixtures/manufacturer/xchange.json");

fn worker_available() -> bool {
    worker::use_worker(Some(env!("CARGO_BIN_EXE_table-worker").into()));
    worker::supported()
}

fn plan(l: &library::Library, name: &str, bytes: &str, p: &ImportProfile, d: &Decisions) -> ImportPlan {
    workflow::prepare_import(l, name, bytes.as_bytes(), p, d, &Actor::person()).unwrap()
}

fn apply(l: &library::Library, plan: &ImportPlan) -> library::Library {
    workflow::apply_import(&l.dir, plan, &plan.hash(), &Actor::person(), vec![]).unwrap().0
}

#[test]
fn formats_share_exact_identity_revisions_and_verified_field_conflicts() {
    if !worker_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let actor = Actor::person();
    let l = library::create(&dir.path().join("library"), "Manufacturers", &actor.label()).unwrap();
    let feed = workflow::profile_for(&l, "BMEcat example", |_| {});
    let incoming = plan(&l, "first.xml", XML, &feed, &Decisions::default());
    assert_eq!(incoming.count(Action::Add), 2);
    let assistant =
        Actor::Assistant { client: "test".into(), client_version: "1".into(), session: "test-session".into() };
    assert!(
        workflow::apply_import(&l.dir, &incoming, &incoming.hash(), &assistant, vec![])
            .unwrap_err()
            .contains("preview")
    );
    let id = incoming.entries[0].product;
    let l = apply(&l, &incoming);
    let current = &l.catalogue.products[&id];
    assert!(current.verified.is_empty());
    assert!(current.unverified().iter().any(|(key, _)| key == "spec/rated_current"));
    let first_revision = l.manifest.products[&id].revision.clone();
    let pinned = ecad_model::catalogue::take(&l.catalogue, current, &first_revision);
    use ecad_editor::{lifecycle, registry};
    use ecad_model::{Command, Page, Project, product::LibraryRef};
    let project_dir = dir.path().join("project");
    let mut project = Project::new("Pinned catalogue review");
    project.apply(Command::AddPage(Page::new("1", ecad_model::PAGE_STEP))).unwrap();
    project
        .apply(Command::SetLibraries(vec![LibraryRef {
            id: l.id(),
            name: "Manufacturers".into(),
            path: l.dir.to_string_lossy().into_owned(),
        }]))
        .unwrap();
    let context = workflow::Context::load(&project_dir, &project, &actor);
    let args = serde_json::json!({"product": format!("id:{}", id.0)});
    let take = registry::lower_with(&context, &project, "take_product", &args).unwrap();
    project.apply(Command::Batch(take.commands)).unwrap();
    ecad_project::save(&project, &project_dir).unwrap();
    let reviewed = lifecycle::review_token(&project_dir).unwrap();
    let (_, released) =
        lifecycle::release(&project_dir, &actor, &reviewed, &lifecycle::BaselineOptions::default()).unwrap();
    let released_review = lifecycle::review_token(&project_dir).unwrap();
    assert_eq!(workflow::profile_for(&l, &feed.source, |_| {}), feed);
    let again = plan(&l, "first.xml", XML, &feed, &Decisions::default());
    assert_eq!(again.count(Action::Unchanged), 2);
    let l = apply(&l, &again);
    assert_eq!(l.manifest.products[&id].revision, first_revision);
    assert!(l.manifest.products[&id].history.is_empty());

    let xprofile = workflow::profile_for(&l, "xChange example", |_| {});
    let other_format = plan(&l, "catalogue.json", JSON, &xprofile, &Decisions::default());
    assert_eq!(other_format.count(Action::Add), 0);
    assert_eq!(other_format.entries[0].product, id);
    assert!(other_format.open_conflicts().is_empty());

    // Keep an unrelated alias identical to a maker number carried by the next source.
    let mut existing = l.catalogue.products[&id].clone();
    existing.aliases.push(Alias { kind: AliasKind::OrderNumber, value: "00099".into(), source: "legacy GTIN".into() });
    existing.description = "Engineering label".into();
    let key = "spec/rated_current";
    existing.verified.insert(
        key.into(),
        Verification {
            by: "Engineer".into(),
            on: "2026-12-01".into(),
            note: String::new(),
            value: existing.field_hash(key),
        },
    );
    let l = workflow::commit_products(&l.dir, &l, vec![existing], vec![], "verify", "reviewed rating", &actor).unwrap();

    let update = XML
        .replace("<FVALUE>16</FVALUE>", "<FVALUE>20</FVALUE>")
        .replace("<FVALUE>230</FVALUE>", "<FVALUE>-</FVALUE>")
        .replace("Example breaker", "Updated manufacturer description");
    let proposed = plan(&l, "next.xml", &update, &feed, &Decisions::default());
    assert_eq!(proposed.hash(), plan(&l, "next.xml", &update, &feed, &Decisions::default()).hash());
    assert_eq!(proposed.open_conflicts(), [format!("{}/description", id.0), format!("{}/{key}", id.0)]);
    assert!(workflow::apply_import(&l.dir, &proposed, &proposed.hash(), &actor, vec![]).is_err());
    let decisions = Decisions {
        choices: [(format!("{}/{key}", id.0), Choice::Theirs), (format!("{}/description", id.0), Choice::Ours)].into(),
        ..Decisions::default()
    };
    let update = plan(&l, "next.xml", &update, &feed, &decisions);
    let l = apply(&l, &update);
    let revised = &l.catalogue.products[&id];
    assert_eq!(revised.description, "Engineering label");
    assert!(!revised.is_verified(key));
    assert_eq!(revised.spec("rated_voltage").unwrap().value, pinned.spec("rated_voltage").unwrap().value);
    assert_eq!(
        revised.spec("rated_current").unwrap().value,
        Some(SpecValue::Quantity { value: 20.0, unit: "A".into() })
    );
    assert_eq!(
        pinned.spec("rated_current").unwrap().value,
        Some(SpecValue::Quantity { value: 16.0, unit: "A".into() })
    );
    assert!(l.manifest.products[&id].history.contains(&first_revision));
    assert_eq!(lifecycle::review_token(&project_dir).unwrap(), released_review);
    assert_eq!(ecad_project::load(&project_dir).unwrap().parts[&id], project.parts[&id]);
    let (_, loaded_release) = lifecycle::load_baseline(&project_dir, &released).unwrap();
    assert_eq!(loaded_release.parts[&id], project.parts[&id]);

    let supplier_reused = XML.replace("00017", "00099");
    let new = plan(&l, "new.xml", &supplier_reused, &feed, &Decisions::default());
    assert_eq!(new.count(Action::Add), 1);
    assert_ne!(new.entries[0].product, id);
}

#[test]
fn cancelled_refused_and_interrupted_imports_cannot_publish() {
    if !worker_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let actor = Actor::person();
    let l = library::create(dir.path(), "Manufacturers", &actor.label()).unwrap();
    let feed = workflow::profile_for(&l, "Test feed", |_| {});
    let cancelled = worker::read_catalogue(XML.as_bytes(), Format::Bmecat, Some(Arc::new(AtomicBool::new(true))));
    assert!(cancelled.unwrap_err().contains("cancelled"));
    let oversize = vec![b' '; ecad_exchange::products::MAX_FILE + 1];
    assert!(worker::read_catalogue(&oversize, Format::XChange, None).unwrap_err().contains("MiB"));
    let malformed = XML.replace("<BMECAT", "<!DOCTYPE BMECAT SYSTEM \"file:///secret\"><BMECAT");
    assert!(
        workflow::prepare_import(&l, "bad.xml", malformed.as_bytes(), &feed, &Decisions::default(), &actor)
            .unwrap_err()
            .contains("DTD")
    );
    let plan = plan(&l, "source.json", JSON, &feed, &Decisions::default());
    objects::fail_write_at(Some(1));
    let interrupted = workflow::apply_import(&l.dir, &plan, &plan.hash(), &actor, vec![]);
    objects::fail_write_at(None);
    assert!(interrupted.is_err());
    assert_eq!(library::open(&l.dir).unwrap().manifest, l.manifest);
    let recovered = apply(&l, &plan);
    assert_eq!(recovered.manifest.reports.len(), 1);
    assert_eq!(recovered.manifest.products.len(), 1);
    assert!(library::verify(&l.dir, false).unwrap().intact());
}

#[test]
fn desktop_preview_and_project_release_use_existing_engineering_gates() {
    use ecad_editor::session::{Session, UiEvent};
    use ecad_model::{Command, PartRef};
    if !worker_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let project_dir = dir.path().join("project");
    let library_dir = dir.path().join("catalogue");
    let file = dir.path().join("source.xml");
    std::fs::write(&file, XML).unwrap();
    let mut project = ecad_model::sample::with_contacts().unwrap();
    ecad_project::save(&project, &project_dir).unwrap();
    let mut desktop = Session::open(&project_dir).unwrap();
    desktop.handle(UiEvent::CreateLibrary { path: library_dir.clone(), name: "Manufacturer library".into() });
    desktop.handle(UiEvent::LibraryImport {
        library: "Manufacturer library".into(),
        path: file,
        source: "Demo feed".into(),
    });
    let preview = desktop.frame(None, [0, 0, 0]);
    assert!(preview.product_change.is_some(), "{}", preview.status);
    assert!(library::open(&library_dir).unwrap().catalogue.products.is_empty());
    desktop.handle(UiEvent::ConfirmProductChange { confirm_safety: false });

    let l = library::open(&library_dir).unwrap();
    let imported = l.catalogue.products.values().find(|p| p.number == "00017").unwrap();
    let device = project.function(ecad_model::sample::K1_COIL).unwrap().device;
    project.apply(Command::AddPart(imported.clone())).unwrap();
    project.apply(Command::SetDeviceParts { id: device, parts: vec![PartRef::to(imported.id, 1)] }).unwrap();
    let release = ecad_rules::release::validate(&project);
    assert!(!release.releasable());
    assert!(release.blocking.iter().any(|b| b.rule == "unverified-data" && b.message.contains("rated_current")));
}
