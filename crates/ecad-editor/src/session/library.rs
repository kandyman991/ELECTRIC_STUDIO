//! Library authoring in the desktop session (M9, F09): create a library and list it for the
//! project, create and edit its products, import lists into it with conflicts decided, verify
//! its data. Every change is previewed, then committed as one library revision against the
//! exact generation and manifest digest previewed ([`crate::library::commit_products`],
//! [`crate::library::apply_import`]): the canonical schema and the same transactions as the
//! command line. No layout or CAD editing (C2). Refreshing project copies is
//! `refresh_product`, a person-reviewed product operation.

use super::Session;
use super::products::{Pending, ProductChangeInfo};
use crate::change::Actor;
use crate::library as lib;
use crate::registry::products::{edit_field, new_product, verify_fields};
use ecad_model::catalogue::{Action, Decisions, ImportPlan};
use ecad_model::product::{Choice, Origin};
use ecad_project::library::{self, Library};
use std::path::{Path, PathBuf};

/// A library change previewed: the products as they would be committed, bound to the library
/// as previewed.
#[derive(Debug)]
pub(super) struct LibraryChange {
    pub(super) base: Library,
    pub(super) products: Vec<ecad_model::Part>,
    pub(super) kind: String,
    pub(super) summary: String,
    pub(super) info: ProductChangeInfo,
}

/// A library import previewed: the exact plan applied.
#[derive(Debug)]
pub(super) struct LibraryImport {
    pub(super) dir: PathBuf,
    pub(super) name: String,
    pub(super) bytes: Vec<u8>,
    pub(super) plan: ImportPlan,
    pub(super) info: ProductChangeInfo,
}

impl Session {
    fn library_named(&mut self, which: &str) -> Option<Library> {
        let ctx = self.context();
        self.library_problems = ctx.problems.clone();
        match ctx.library(Some(which)) {
            Ok(l) => Some(l.clone()),
            Err(e) => {
                self.message = Some(e);
                None
            }
        }
    }

    /// Create a components library at `path` and list it for the project, last in preference.
    pub(super) fn create_library(&mut self, path: &Path, name: &str) {
        let l = match library::create(path, name, &Actor::person().label()) {
            Ok(l) => l,
            Err(e) => {
                self.message = Some(format!("Library not created: {e}"));
                return;
            }
        };
        let path_text = pathdiff(&self.dir, path);
        self.product_operation(
            "use_library",
            &serde_json::json!({ "id": l.id().0.to_string(), "name": l.manifest.name, "path": path_text }),
        );
        if self.editor.project().libraries.iter().any(|r| r.id == l.id()) {
            self.message = Some(format!("Created library {} and listed it for the project", l.manifest.name));
        }
    }

    /// Preview a library product change: `create` (create_product's arguments), `edit`
    /// (`product`, `field`, `value`) or `verify` (`product`, `fields`, `note`).
    pub(super) fn library_product(&mut self, which: &str, op: &str, args: &serde_json::Value) {
        self.product_change = None;
        let Some(base) = self.library_named(which) else { return };
        let actor = Actor::person();
        let prov = ecad_model::product::Provenance::new(Origin::Entered, &actor.label(), "", &crate::change::now());
        let find = |r: &str| base.find(r).map_err(|e| e.to_string());
        let arg = |k: &str| args.get(k).and_then(|v| v.as_str()).unwrap_or("").to_owned();
        let result: Result<(ecad_model::Part, String, String), String> = match op {
            "create" => new_product(args, &find, &prov).map(|p| {
                let s = format!("{} created", p.label());
                (p, "create".into(), s)
            }),
            "edit" | "verify" => (|| {
                let id = base.find(&arg("product")).map_err(|e| e.to_string())?;
                let (part, _) = base.product(id)?;
                let mut part = part.clone();
                if op == "edit" {
                    let key = edit_field(&mut part, &arg("field"), &arg("value"), &find, &prov)?;
                    let s = format!("{} {key} edited", part.label());
                    Ok((part, "edit".into(), s))
                } else {
                    let fields =
                        verify_fields(&mut part, &arg("fields"), &arg("note"), &actor.label(), &crate::change::now())?;
                    let s = format!("{} verified: {}", part.label(), fields.join(", "));
                    Ok((part, "verify".into(), s))
                }
            })(),
            other => Err(format!("`{other}`: create, edit or verify")),
        };
        let (part, kind, summary) = match result {
            Ok(r) => r,
            Err(e) => {
                self.message = Some(e);
                return;
            }
        };
        if base.catalogue.products.get(&part.id) == Some(&part) {
            self.message = Some("Nothing to change".into());
            return;
        }
        let mut notes: Vec<String> = Vec::new();
        if let Some(old) = base.catalogue.products.get(&part.id) {
            let (a, b) = (old.fields(), part.fields());
            for k in a.keys().chain(b.keys()).collect::<std::collections::BTreeSet<_>>() {
                if a.get(k) != b.get(k) {
                    notes.push(format!("{k}: {} → {}", show(a.get(k)), show(b.get(k))));
                }
            }
        }
        notes.extend(part.warnings());
        let info = ProductChangeInfo {
            title: format!("Library {}: {summary}", base.manifest.name),
            summary: format!(
                "one new revision of {} in {} at generation {}; projects keep their pinned copies until refreshed",
                part.label(),
                base.manifest.name,
                base.manifest.generation
            ),
            mapping: Vec::new(),
            issues: Vec::new(),
            conflicts: Vec::new(),
            notes,
            safety: if part.safety { vec![format!("{} is a safety component", part.label())] } else { Vec::new() },
            ready: true,
        };
        self.message = Some(format!("{}: review and confirm to apply", info.title));
        self.product_change =
            Some(Pending::Library(Box::new(LibraryChange { base, products: vec![part], kind, summary, info })));
    }

    /// Preview importing a list into a library with its source's saved profile.
    pub(super) fn library_import(&mut self, which: &str, path: &Path, source: &str) {
        self.product_change = None;
        let Some(l) = self.library_named(which) else { return };
        let bytes = match ecad_project::read_bounded(path, ecad_exchange::products::MAX_FILE) {
            Ok(b) => b,
            Err(e) => {
                self.message = Some(format!("Import failed: {e}"));
                return;
            }
        };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.plan_library_import(&l, name, bytes, source, Decisions::default());
    }

    fn plan_library_import(&mut self, l: &Library, name: String, bytes: Vec<u8>, source: &str, decisions: Decisions) {
        let profile = lib::profile_for(l, source, |_| {});
        let plan = match lib::prepare_import(l, &name, &bytes, &profile, &decisions, &Actor::person()) {
            Ok(p) => p,
            Err(e) => {
                self.message = Some(format!("Import failed: {e}"));
                return;
            }
        };
        let mut info = self.import_info(&plan);
        info.title = format!("Import {name} into library {}", l.manifest.name);
        self.message = Some(format!("Library import preview: {}; confirm to apply", plan.summary()));
        if plan.count(Action::Add) + plan.count(Action::Update) == 0 && plan.open_conflicts().is_empty() {
            self.message = Some(format!("Nothing new for library {}: {}", l.manifest.name, plan.summary()));
        }
        self.product_change =
            Some(Pending::LibraryImport(Box::new(LibraryImport { dir: l.dir.clone(), name, bytes, plan, info })));
    }

    /// Decide a library import conflict and plan again against the library as it is now; a
    /// library changed since the preview is refused when the import is applied.
    pub(super) fn decide_library_import(&mut self, review: Box<LibraryImport>, key: &str, choice: Choice) {
        let l = match library::open(&review.dir) {
            Ok(l) => l,
            Err(e) => {
                self.message = Some(e.to_string());
                return;
            }
        };
        if l.manifest.generation != review.plan.base_generation || l.catalogue.digest != review.plan.base_digest {
            self.message = Some("The library changed since this import was previewed: import the list again".into());
            return;
        }
        let LibraryImport { name, bytes, mut plan, .. } = *review;
        plan.decisions.choices.insert(key.to_owned(), choice);
        let source = plan.source.clone();
        self.plan_library_import(&l, name, bytes, &source, plan.decisions);
    }

    pub(super) fn confirm_library(&mut self, pending: Pending) {
        let actor = Actor::person();
        match pending {
            Pending::Library(c) => {
                let LibraryChange { base, products, kind, summary, .. } = *c;
                let dir = base.dir.clone();
                match lib::commit_products(&dir, &base, products, Vec::new(), &kind, &summary, &actor) {
                    Ok(l) => {
                        self.message = Some(format!(
                            "Library {} at generation {}: {summary}",
                            l.manifest.name, l.manifest.generation
                        ))
                    }
                    Err(e) => self.message = Some(format!("Not applied: {e}")),
                }
            }
            Pending::LibraryImport(r) => {
                if !r.plan.open_conflicts().is_empty() {
                    self.message = Some("Decide every conflict first".into());
                    self.product_change = Some(Pending::LibraryImport(r));
                    return;
                }
                match lib::apply_import(&r.dir, &r.plan, &r.plan.hash(), &actor, Vec::new()) {
                    Ok((l, report)) => {
                        self.message = Some(format!(
                            "Imported {} into library {} (generation {}, report {report})",
                            r.name, l.manifest.name, l.manifest.generation
                        ))
                    }
                    Err(e) => self.message = Some(format!("Not applied: {e}")),
                }
            }
            other => self.product_change = Some(other),
        }
    }
}

fn show(v: Option<&serde_json::Value>) -> String {
    v.map_or("(none)".to_owned(), |v| v.to_string())
}

/// `path` relative to the project folder when it is inside it, else as given.
fn pathdiff(project: &Path, path: &Path) -> String {
    path.strip_prefix(project).map(|p| p.display().to_string()).unwrap_or_else(|_| path.display().to_string())
}
