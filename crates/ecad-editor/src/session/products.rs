//! Products and libraries in the desktop session (M9): the library panel's data, a person's
//! product operations through the shared registry, and imports into the project's catalogue.
//!
//! - Taking, refreshing, replacing, reconciling and verifying are previewed (impact, terminal
//!   mapping, conflicts) and change nothing until confirmed; then they apply as one undo step.
//!   Ordinary product edits apply at once unless they touch safety.
//! - An import of a list straight into the project's catalogue is planned like a library
//!   import: matched by manufacturer and number, nothing invented, a missing value never
//!   erases. The project keeps no last-import base, so any difference from an existing product
//!   is a conflict for a person to decide (fail closed); repeated imports with bases belong in
//!   a library. Confirmed, it is one undo step. There is no other import path.

use super::Session;
use crate::change::{self, Actor};
use crate::library::Context;
use crate::registry::{self, Class};
use ecad_model::Command;
use ecad_model::catalogue::{Action, Catalogue, Decisions, ImportPlan, ImportProfile, plan_import};
use ecad_model::product::{Choice, Manufacturer, ManufacturerId, Origin, Provenance, normalise_maker, sha256_hex};
use ecad_project::state::Quiet;
use serde::Serialize;
use std::path::Path;

/// One product in the library panel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProductRow {
    pub id: String,
    pub label: String,
    pub description: String,
    pub kind: String,
    pub placeholder: Option<String>,
    /// The library it is pinned to, if it was taken from one.
    pub library: String,
    pub unverified: usize,
    pub users: Vec<String>,
}

/// A library search hit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LibraryHit {
    pub library: String,
    pub id: String,
    pub label: String,
    pub description: String,
    pub in_project: bool,
}

/// A product change previewed and waiting for a person's confirmation.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProductChangeInfo {
    pub title: String,
    pub summary: String,
    /// A replacement's terminal mapping: designation, new designation (empty: no match), how,
    /// wires, drawn.
    pub mapping: Vec<(String, String, String, usize, bool)>,
    pub issues: Vec<String>,
    /// An import's conflicts: key (`<product>/<field>`), project value, incoming value, decision.
    pub conflicts: Vec<(String, String, String, Option<String>)>,
    pub notes: Vec<String>,
    pub safety: Vec<String>,
    /// Whether it can be confirmed now (no open conflicts).
    pub ready: bool,
}

/// The library panel.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct LibraryInfo {
    pub libraries: Vec<String>,
    pub problems: Vec<String>,
    pub products: Vec<ProductRow>,
    pub hits: Vec<LibraryHit>,
    pub unresolved: usize,
    pub unreconciled: usize,
}

#[derive(Debug)]
pub(super) enum Pending {
    Change { title: String, commands: Vec<Command>, revision: u64, info: ProductChangeInfo },
    Import { path: std::path::PathBuf, bytes: Vec<u8>, decisions: Decisions, revision: u64, info: ProductChangeInfo },
}

impl Pending {
    fn info(&self) -> &ProductChangeInfo {
        match self {
            Pending::Change { info, .. } | Pending::Import { info, .. } => info,
        }
    }
}

/// The project's catalogue seen as a library (for a direct import): manufacturers by name.
fn project_catalogue(p: &ecad_model::Project) -> (Catalogue, std::collections::BTreeMap<ManufacturerId, bool>) {
    const NS: uuid::Uuid = uuid::Uuid::from_u128(0x6563_6164_2d70_726f_6a2d_6d61_6b65_7200);
    let mut cat = Catalogue { name: p.name.clone(), ..Catalogue::default() };
    let mut synthetic = std::collections::BTreeMap::new();
    for part in p.parts.values() {
        let mut view = part.clone();
        if view.manufacturer_id.is_none() && !view.manufacturer.trim().is_empty() {
            let id = ManufacturerId(uuid::Uuid::new_v5(&NS, normalise_maker(&view.manufacturer).as_bytes()));
            cat.manufacturers.entry(id).or_insert_with(|| Manufacturer {
                id,
                name: view.manufacturer.clone(),
                aliases: Vec::new(),
            });
            synthetic.insert(id, true);
            view.manufacturer_id = Some(id);
        }
        cat.products.insert(view.id, view);
    }
    (cat, synthetic)
}

impl Session {
    fn context(&self) -> Context {
        Context::load(&self.dir, self.editor.project(), &Actor::person())
    }

    pub(super) fn library_info(&self) -> LibraryInfo {
        let p = self.editor.project();
        let mut products: Vec<ProductRow> = p
            .parts
            .values()
            .map(|x| ProductRow {
                id: x.id.0.to_string(),
                label: x.label(),
                description: x.description.clone(),
                kind: x.kind.name().into(),
                placeholder: match x.completeness() {
                    ecad_model::product::Completeness::Placeholder(w) => Some(w),
                    ecad_model::product::Completeness::Complete => None,
                },
                library: x.pin.as_ref().map(|pin| pin.library_name.clone()).unwrap_or_default(),
                unverified: x.unverified().len(),
                users: p
                    .devices
                    .values()
                    .filter(|d| d.parts.iter().any(|r| r.product == x.id))
                    .map(|d| d.tag.clone())
                    .collect(),
            })
            .collect();
        products.sort_by(|a, b| a.label.cmp(&b.label));
        LibraryInfo {
            libraries: p.libraries.iter().map(|l| l.name.clone()).collect(),
            problems: self.library_problems.clone(),
            products,
            hits: self.library_hits.clone(),
            unresolved: p.unresolved_selections().len(),
            unreconciled: p.unreconciled_terminals().len(),
        }
    }

    pub(super) fn product_change_info(&self) -> Option<ProductChangeInfo> {
        self.product_change.as_ref().map(|p| p.info().clone())
    }

    pub(super) fn library_search(&mut self, query: &str) {
        let ctx = self.context();
        self.library_problems = ctx.problems.clone();
        match registry::query_with(
            &ctx,
            self.editor.project(),
            "library_search",
            &serde_json::json!({ "query": query }),
        ) {
            Ok(v) => {
                self.library_hits = v["hits"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|h| LibraryHit {
                        library: h["library"].as_str().unwrap_or_default().into(),
                        id: h["id"].as_str().unwrap_or_default().into(),
                        label: h["label"].as_str().unwrap_or_default().into(),
                        description: h["description"].as_str().unwrap_or_default().into(),
                        in_project: h["in_project"].as_bool().unwrap_or(false),
                    })
                    .collect();
                self.message = Some(format!("{} found", self.library_hits.len()));
            }
            Err(e) => self.message = Some(e),
        }
    }

    /// A person's product operation (`take_product`, `replace_product`, `verify_product`, …).
    pub(super) fn product_operation(&mut self, op: &str, args: &serde_json::Value) {
        self.product_change = None;
        let Some(def) = registry::find(op).filter(|d| d.class != Class::Query && registry::products::is_product_op(op))
        else {
            self.message = Some(format!("`{op}` is not a product operation"));
            return;
        };
        let ctx = self.context();
        self.library_problems = ctx.problems.clone();
        let lowered = match registry::lower_with(&ctx, self.editor.project(), op, args) {
            Ok(l) => l,
            Err(e) => {
                self.message = Some(e);
                return;
            }
        };
        let project = self.editor.project();
        let mut after = project.clone();
        if let Err(e) = after.apply(Command::Batch(lowered.commands.clone())) {
            self.message = Some(e.to_string());
            return;
        }
        let impact = match change::compare(project, &after, &Quiet) {
            Ok(i) => i,
            Err(e) => {
                self.message = Some(e);
                return;
            }
        };
        let weakened = change::weakened(project, &after);
        let always = matches!(def.class, Class::Replace | Class::Verify | Class::Import);
        if !(always || impact.safety() || weakened.is_some()) {
            let r = self.editor.run(def.title, lowered.commands);
            self.report(r);
            if self.message.is_none() {
                self.message = Some(def.title.to_owned());
            }
            return;
        }
        let r = &lowered.result;
        let mapping = r["matches"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|m| {
                (
                    m["designation"].as_str().unwrap_or_default().to_owned(),
                    m["to"].as_str().unwrap_or_default().to_owned(),
                    m["by"].as_str().unwrap_or_default().to_owned(),
                    m["wires"].as_u64().unwrap_or(0) as usize,
                    m["drawn"].as_bool().unwrap_or(false),
                )
            })
            .collect();
        let strings = |v: &serde_json::Value| -> Vec<String> {
            v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_owned)).collect()
        };
        let mut notes: Vec<String> =
            strings(&r["new_terminals"]).into_iter().map(|t| format!("New terminal {t}: not drawn yet")).collect();
        notes.extend(
            strings(&r["unmatched"]).into_iter().map(|t| format!("{t} has no match: kept, flagged until reconciled")),
        );
        if let Some(w) = weakened {
            notes.push(format!("Safety: {w}"));
        }
        let info = ProductChangeInfo {
            title: def.title.to_owned(),
            summary: impact.summary(),
            mapping,
            issues: strings(&r["issues"]),
            conflicts: Vec::new(),
            notes,
            safety: impact.safety_direct.iter().chain(&impact.safety_indirect).cloned().collect(),
            ready: true,
        };
        self.message = Some(format!("{}: review and confirm to apply", def.title));
        self.product_change = Some(Pending::Change {
            title: def.title.to_owned(),
            commands: lowered.commands,
            revision: self.editor.revision(),
            info,
        });
    }

    /// Plan an import of a list into the project's catalogue and show it for confirmation.
    pub(super) fn import_parts(&mut self, path: &Path) {
        self.product_change = None;
        let bytes = match ecad_project::read_bounded(path, ecad_exchange::products::MAX_FILE) {
            Ok(b) => b,
            Err(e) => {
                self.message = Some(format!("Import failed: {e}"));
                return;
            }
        };
        self.plan_parts_import(path.to_owned(), bytes, Decisions::default());
    }

    fn plan_parts_import(&mut self, path: std::path::PathBuf, bytes: Vec<u8>, decisions: Decisions) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let profile = ImportProfile { source: name.clone(), ..ImportProfile::default() };
        let parsed = match ecad_exchange::products::read(&bytes, &name, &profile) {
            Ok(p) => p,
            Err(e) => {
                self.message = Some(format!("Import failed: {}: {e}", path.display()));
                return;
            }
        };
        let (cat, _) = project_catalogue(self.editor.project());
        let hash = sha256_hex(&bytes);
        let prov = Provenance::new(
            Origin::Imported,
            &Actor::person().label(),
            &format!("{name} (sha256:{})", &hash[..16]),
            &change::now(),
        );
        let plan = plan_import(&cat, &profile, &parsed, &name, &hash, &decisions, &prov);
        let info = self.import_info(&plan);
        self.message =
            Some(if plan.count(Action::Add) + plan.count(Action::Update) == 0 && plan.open_conflicts().is_empty() {
                "Nothing new to import: the catalogue already has these parts".into()
            } else {
                format!("Import preview: {}; confirm to apply", plan.summary())
            });
        if plan.count(Action::Add) + plan.count(Action::Update) > 0 || !plan.open_conflicts().is_empty() {
            self.product_change =
                Some(Pending::Import { path, bytes, decisions, revision: self.editor.revision(), info });
        }
    }

    fn import_info(&self, plan: &ImportPlan) -> ProductChangeInfo {
        let show = |v: &Option<serde_json::Value>| v.as_ref().map_or("(absent)".to_owned(), |v| v.to_string());
        let conflicts = plan
            .entries
            .iter()
            .flat_map(|e| {
                e.conflicts.iter().map(move |c| {
                    (
                        format!("{}/{}", e.product.0, c.field),
                        show(&c.ours),
                        show(&c.theirs),
                        e.decided.get(&c.field).map(|d| format!("{d:?}")),
                    )
                })
            })
            .collect();
        let mut notes: Vec<String> = plan.rejected.iter().map(|r| format!("Row {}: {}", r.row, r.why)).collect();
        notes.extend(
            plan.likely_duplicates
                .iter()
                .map(|d| format!("Row {}: `{}` looks like `{}`: kept separate", d.row, d.number, d.existing_number)),
        );
        notes.extend(plan.unparsed.iter().cloned());
        notes.extend(plan.warnings.iter().cloned());
        ProductChangeInfo {
            title: format!("Import {}", plan.file_name),
            summary: plan.summary(),
            mapping: Vec::new(),
            issues: Vec::new(),
            conflicts,
            notes,
            safety: Vec::new(),
            ready: plan.open_conflicts().is_empty(),
        }
    }

    /// Decide an import conflict (`<product>/<field>`) and plan again.
    pub(super) fn decide_import(&mut self, key: &str, choice: Choice) {
        let Some(Pending::Import { path, bytes, mut decisions, .. }) = self.product_change.take() else { return };
        decisions.choices.insert(key.to_owned(), choice);
        self.plan_parts_import(path, bytes, decisions);
    }

    /// Apply the previewed product change or import, as one undo step, if nothing changed since.
    pub(super) fn confirm_product_change(&mut self) {
        let Some(pending) = self.product_change.take() else { return };
        match pending {
            Pending::Change { title, commands, revision, .. } => {
                if revision != self.editor.revision() {
                    self.message = Some("The project changed since this was previewed: preview it again".into());
                    return;
                }
                let r = self.editor.run(&title, commands);
                self.report(r);
                if self.message.is_none() {
                    self.message = Some(title);
                }
            }
            Pending::Import { path, bytes, decisions, revision, info } => {
                if revision != self.editor.revision() {
                    self.message = Some("The project changed since this was previewed: preview it again".into());
                    return;
                }
                if !info.ready {
                    self.product_change = Some(Pending::Import { path, bytes, decisions, revision, info });
                    self.message = Some("Decide every conflict first".into());
                    return;
                }
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let profile = ImportProfile { source: name.clone(), ..ImportProfile::default() };
                let Ok(parsed) = ecad_exchange::products::read(&bytes, &name, &profile) else { return };
                let project = self.editor.project();
                let (cat, synthetic) = project_catalogue(project);
                let hash = sha256_hex(&bytes);
                let prov = Provenance::new(
                    Origin::Imported,
                    &Actor::person().label(),
                    &format!("{name} (sha256:{})", &hash[..16]),
                    &change::now(),
                );
                let plan = plan_import(&cat, &profile, &parsed, &name, &hash, &decisions, &prov);
                let (mut added, mut updated) = (0, 0);
                let mut cmds = Vec::new();
                for e in plan.entries.iter().filter(|e| e.action != Action::Unchanged) {
                    let mut part = e.result.clone();
                    // The project has no manufacturer registry: names stay names.
                    if part
                        .manufacturer_id
                        .is_some_and(|m| synthetic.contains_key(&m) || plan.new_manufacturers.iter().any(|n| n.id == m))
                    {
                        part.manufacturer_id = None;
                        part.provenance.remove("manufacturer_id");
                    }
                    if let Some(old) = project.parts.get(&part.id) {
                        if *old == part {
                            continue;
                        }
                        updated += 1;
                        cmds.push(Command::UpdatePart(part));
                    } else {
                        added += 1;
                        cmds.push(Command::AddPart(part));
                    }
                }
                if cmds.is_empty() {
                    self.message = Some("Nothing new to import: the catalogue already has these parts".into());
                    return;
                }
                let r = self.editor.run(&format!("Import {} parts", added + updated), vec![Command::Batch(cmds)]);
                self.report(r);
                if self.message.is_none() {
                    self.message = Some(format!("Imported {added} new parts, updated {updated}"));
                }
            }
        }
    }
}
