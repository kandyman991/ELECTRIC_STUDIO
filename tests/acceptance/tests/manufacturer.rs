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
    assert_eq!(new.count(Action::Add), 0);
    assert!(new.rejected.iter().any(|r| r.row == 1 && r.why.contains("alias")));
    let l = apply(&l, &new);
    assert_eq!(l.catalogue.products[&id], *revised);
    assert!(library::verify(&l.dir, false).unwrap().intact());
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

#[test]
fn explicit_same_cannot_redirect_exact_identity_or_cross_manufacturers() {
    if !worker_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let actor = Actor::person();
    let l = library::create(dir.path(), "Manufacturers", &actor.label()).unwrap();
    let feed = workflow::profile_for(&l, "Test feed", |_| {});
    let original = plan(&l, "source.xml", XML, &feed, &Decisions::default());
    let first = original.entries[0].product;
    let second = original.entries[1].product;
    let l = apply(&l, &original);
    let cross = Decisions { same: [(1, second)].into(), ..Decisions::default() };
    let refused = plan(&l, "source.xml", XML, &feed, &cross);
    assert!(refused.rejected.iter().any(|r| r.row == 1));
    assert!(refused.entries.iter().all(|e| e.row != 1));
    // A second product from the same maker must not capture an exact existing identity.
    let new = XML.replace("Second Manufacturer", "Demo Manufacturer").replace("00018", "00019");
    let new_plan = plan(&l, "new.xml", &new, &feed, &Decisions::default());
    let other = new_plan.entries[1].product;
    let l = apply(&l, &new_plan);
    let redirect = Decisions { same: [(1, other)].into(), ..Decisions::default() };
    let refused = plan(&l, "source.xml", XML, &feed, &redirect);
    assert!(refused.rejected.iter().any(|r| r.row == 1));
    // The original number appears later in the same full catalogue. The new
    // number may not claim that existing identity ahead of its exact row.
    let both =
        XML.replace("00017", "00020").replace("00018", "00017").replace("Second Manufacturer", "Demo Manufacturer");
    let redirect = Decisions { same: [(1, first)].into(), ..Decisions::default() };
    let refused = plan(&l, "both.xml", &both, &feed, &redirect);
    assert!(refused.rejected.iter().any(|r| r.row == 1));
    assert_eq!(refused.entries.iter().find(|e| e.row == 2).unwrap().product, first);
    let renumber = XML.replace("00017", "00020");
    let keep = Decisions { same: [(1, first)].into(), choices: [(format!("{}/number", first.0), Choice::Ours)].into() };
    // Use a separate source so differing numbers require an explicit field decision.
    let independent = workflow::profile_for(&l, "Renumber feed", |_| {});
    let kept = plan(&l, "renumber.xml", &renumber, &independent, &keep);
    let entry = kept.entries.iter().find(|e| e.row == 1).unwrap();
    assert_eq!(entry.result.number, "00017");
    assert!(entry.renumbered.is_none());
    assert!(!entry.result.aliases.iter().any(|a| a.kind == AliasKind::OldNumber && a.value == "00017"));
}

#[test]
fn manufacturer_catalogues_cannot_use_noncommercial_table_profiles() {
    if !worker_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let actor = Actor::person();
    let l = library::create(dir.path(), "Manufacturers", &actor.label()).unwrap();
    for kind in [ecad_model::product::ProductKind::Generic, ecad_model::product::ProductKind::Custom] {
        let profile = workflow::profile_for(&l, "Test feed", |p| p.kind = kind);
        for (name, bytes) in [("catalogue.xml", XML), ("catalogue.json", JSON)] {
            let error = workflow::prepare_import(&l, name, bytes.as_bytes(), &profile, &Decisions::default(), &actor)
                .unwrap_err();
            assert!(error.contains("commercial"));
        }
    }
    assert_eq!(library::open(&l.dir).unwrap().manifest, l.manifest);
}

#[test]
fn catalogue_updates_preserve_authored_c2_geometry_and_pinned_bytes() {
    use ecad_model::cad::{Item, Shape, Style};
    use ecad_model::component::{self, ComponentGeometry, View};
    use ecad_model::product::{Asset, LibraryRef, sha256_hex};
    use ecad_model::{Command, Point, Project};
    if !worker_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let actor = Actor::person();
    let l = library::create(&dir.path().join("library"), "Manufacturers", &actor.label()).unwrap();
    let feed = workflow::profile_for(&l, "Test feed", |_| {});
    let l = apply(&l, &plan(&l, "source.xml", XML, &feed, &Decisions::default()));
    let mut part = l.catalogue.products.values().find(|p| p.number == "00017").unwrap().clone();
    let id = part.id;
    let geometry = ComponentGeometry {
        footprint: View {
            items: vec![Item {
                shape: Shape::Rectangle { min: Point::ZERO, max: Point::new(22.0, 40.0) },
                style: Style::default(),
            }],
        },
        ..ComponentGeometry::default()
    };
    let bytes = geometry.to_bytes().unwrap();
    let asset = Asset {
        role: component::ROLE.into(),
        name: "authored.geometry.json".into(),
        sha256: sha256_hex(&bytes),
        size: bytes.len() as u64,
    };
    part.assets.push(asset.clone());
    let l =
        library::commit(&l.dir, library::Change { products: vec![part], assets: vec![bytes.clone()], ..l.change() })
            .unwrap();
    let project_dir = dir.path().join("project");
    let mut project = Project::new("Pinned geometry");
    project
        .apply(Command::SetLibraries(vec![LibraryRef {
            id: l.id(),
            name: l.manifest.name.clone(),
            path: l.dir.to_string_lossy().into_owned(),
        }]))
        .unwrap();
    let context = workflow::Context::load(&project_dir, &project, &actor);
    let args = serde_json::json!({"product": format!("id:{}", id.0)});
    let take = ecad_editor::registry::lower_with(&context, &project, "take_product", &args).unwrap();
    project.apply(Command::Batch(take.commands)).unwrap();
    ecad_project::save(&project, &project_dir).unwrap();
    assert_eq!(project.product_geometry(id).unwrap(), Some(geometry.clone()));

    let update = XML.replace("<FVALUE>16</FVALUE>", "<FVALUE>20</FVALUE>");
    let incoming = plan(&l, "next.xml", &update, &feed, &Decisions::default());
    assert_eq!(incoming.count(Action::Update), 1);
    let l = apply(&l, &incoming);
    assert_eq!(l.catalogue.products[&id].geometry_asset(), Some(&asset));
    assert_eq!(l.object(&asset.sha256).unwrap(), bytes);
    let loaded = ecad_project::load(&project_dir).unwrap();
    assert_eq!(loaded.parts[&id], project.parts[&id]);
    assert_eq!(loaded.product_geometry(id).unwrap(), Some(geometry));
    assert!(library::verify(&l.dir, false).unwrap().intact());
}
