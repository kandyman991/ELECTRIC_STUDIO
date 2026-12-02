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
use ecad_model::catalogue::{Action, Catalogue, Decisions, ImportPlan, ImportProfile, Parsed, plan_import};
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
    /// `base`: the engineering content hash it was previewed against.
    Change {
        title: String,
        commands: Vec<Command>,
        revision: u64,
        base: String,
        info: Box<ProductChangeInfo>,
    },
    Import(Box<ImportReview>),
    /// A library product change (create, edit, verify), F09.
    Library(Box<super::library::LibraryChange>),
    /// A list imported into a library, F09.
    LibraryImport(Box<super::library::LibraryImport>),
}

/// A direct import as previewed (F06): the rows read, the exact plan and the exact commands it
/// applies, bound to the project state and the source's digest. Confirming applies these
/// commands, never a plan made again.
#[derive(Debug)]
pub(super) struct ImportReview {
    name: String,
    /// The source's SHA-256.
    source: String,
    parsed: Parsed,
    plan: ImportPlan,
    plan_hash: String,
    revision: u64,
    base: String,
    commands: Vec<Command>,
    counts: (usize, usize),
    impact: change::Impact,
    info: ProductChangeInfo,
}

impl Pending {
    fn info(&self) -> &ProductChangeInfo {
        match self {
            Pending::Change { info, .. } => info,
            Pending::Import(review) => &review.info,
            Pending::Library(c) => &c.info,
            Pending::LibraryImport(r) => &r.info,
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
    pub(super) fn context(&self) -> Context {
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
        let Some(def) = registry::find(op).filter(|d| {
            d.class != Class::Query && (registry::products::is_product_op(op) || registry::requirement_operation(op))
        }) else {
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
        // The layout migration is previewed too: it changes what the BOM and cut list order.
        let always = matches!(def.class, Class::Replace | Class::Verify | Class::Import) || op == "link_panel_products";
        self.product_commands(def.title, lowered.commands, always, &lowered.result);
    }

    /// Apply a person's product commands — a registry product operation or one of the app's
    /// part controls — or, when they have consequences, stage them for review (F03): the same
    /// impact, product consequences and safety test whatever the control. Ordinary accessory,
    /// quantity and data edits apply at once; terminal-pattern, classification, first-selection
    /// and removal consequences, and anything touching safety, are previewed with the mapping,
    /// the findings and the safety impact, and change nothing until confirmed (a safety
    /// consequence with an explicit safety confirmation).
    pub(super) fn product_commands(
        &mut self,
        title: &str,
        commands: Vec<Command>,
        always: bool,
        r: &serde_json::Value,
    ) {
        self.product_change = None;
        let project = self.editor.project();
        let mut after = project.clone();
        if let Err(e) = after.apply(Command::Batch(commands.clone())) {
            self.message = Some(e.to_string());
            return;
        }
        if after == *project {
            self.message = Some(format!("{title}: nothing to change"));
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
        if !(always || impact.safety() || weakened.is_some() || !impact.consequences.is_empty()) {
            let r = self.editor.run(title, commands);
            self.report(r);
            if self.message.is_none() {
                self.message = Some(title.to_owned());
            }
            return;
        }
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
        notes.extend(impact.requirements.iter().map(|item| {
            format!("Equipment requirement {} ({}): {} → {}", item.id, item.change, item.before, item.after)
        }));
        notes.extend(
            strings(&r["unmatched"]).into_iter().map(|t| format!("{t} has no match: kept, flagged until reconciled")),
        );
        if let Some(w) = &weakened {
            notes.push(format!("Safety: {w}"));
        }
        let mut issues = strings(&r["issues"]);
        for c in &impact.consequences {
            if !issues.contains(c) {
                issues.push(c.clone());
            }
        }
        let mut safety: Vec<String> = impact.safety_direct.iter().chain(&impact.safety_indirect).cloned().collect();
        if let Some(w) = weakened {
            safety.push(w);
        }
        let info = ProductChangeInfo {
            title: title.to_owned(),
            summary: impact.summary(),
            mapping,
            issues,
            conflicts: Vec::new(),
            notes,
            safety,
            ready: true,
        };
        self.message = Some(format!(
            "{title}: review and confirm to apply{}",
            if info.safety.is_empty() { "" } else { " (it touches safety: confirm that too)" }
        ));
        self.product_change = Some(Pending::Change {
            title: title.to_owned(),
            commands,
            revision: self.editor.revision(),
            base: impact_base(project),
            info: Box::new(info),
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
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if matches!(
            ecad_exchange::products::format_of(&name),
            Ok(ecad_exchange::products::Format::Bmecat | ecad_exchange::products::Format::XChange)
        ) {
            self.message =
                Some("Import manufacturer catalogues through Component library and review the products there".into());
            return;
        }
        let profile = ImportProfile { source: name.clone(), ..ImportProfile::default() };
        let parsed = match ecad_exchange::products::read(&bytes, &name, &profile) {
            Ok(p) => p,
            Err(e) => {
                self.message = Some(format!("Import failed: {}: {e}", path.display()));
                self.import_record(&name, &sha256_hex(&bytes), "refused", vec![format!("unreadable: {e}")], None);
                return;
            }
        };
        self.plan_parts_import(name, sha256_hex(&bytes), parsed, Decisions::default());
    }

    /// Plan the import against the project as it is now: the exact commands it would apply,
    /// their impact, product consequences and safety findings, kept for confirmation (F06).
    fn plan_parts_import(&mut self, name: String, source: String, parsed: Parsed, decisions: Decisions) {
        let project = self.editor.project();
        let profile = ImportProfile { source: name.clone(), ..ImportProfile::default() };
        let (cat, synthetic) = project_catalogue(project);
        let prov = Provenance::new(
            Origin::Imported,
            &Actor::person().label(),
            &format!("{name} (sha256:{})", &source[..16.min(source.len())]),
            &change::now(),
        );
        let plan = plan_import(&cat, &profile, &parsed, &name, &source, &decisions, &prov);
        let mut cmds = Vec::new();
        let (mut added, mut updated) = (0, 0);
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
            // A list never brings a person's verification or completion (F07).
            if let Some(old) = project.parts.get(&part.id) {
                part.verified.retain(|k, v| old.verified.get(k) == Some(v));
                part.completed = old.completed.clone();
                if *old == part {
                    continue;
                }
                updated += 1;
                cmds.push(Command::UpdatePart(part));
            } else {
                part.verified.clear();
                part.completed = None;
                added += 1;
                cmds.push(Command::AddPart(part));
            }
        }
        let open = plan.open_conflicts();
        if cmds.is_empty() && open.is_empty() {
            self.message = Some("Nothing new to import: the catalogue already has these parts".into());
            self.import_record(&name, &source, "unchanged", plan_steps(&plan), None);
            return;
        }
        let mut after = project.clone();
        let impact = match after
            .apply(Command::Batch(cmds.clone()))
            .map_err(|e| e.to_string())
            .and_then(|_| change::compare(project, &after, &Quiet))
        {
            Ok(i) => i,
            Err(e) => {
                self.message = Some(format!("Import failed: {e}"));
                self.import_record(&name, &source, "refused", vec![e], None);
                return;
            }
        };
        let mut info = self.import_info(&plan);
        info.summary = format!("{}; {}", plan.summary(), impact.summary());
        info.issues = impact.consequences.clone();
        info.safety = impact.safety_direct.iter().chain(&impact.safety_indirect).cloned().collect();
        if let Some(w) = change::weakened(project, &after) {
            info.safety.push(w);
        }
        self.message = Some(format!("Import preview: {}; confirm to apply", plan.summary()));
        let base = impact_base(project);
        self.product_change = Some(Pending::Import(Box::new(ImportReview {
            name,
            source,
            parsed,
            plan_hash: plan.hash(),
            plan,
            revision: self.editor.revision(),
            base,
            commands: cmds,
            counts: (added, updated),
            impact,
            info,
        })));
    }

    pub(super) fn import_info(&self, plan: &ImportPlan) -> ProductChangeInfo {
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

    /// Decide an import conflict (`<product>/<field>`) and plan again from the rows read, if
    /// the project is still the one previewed: a decision made on an older state is refused.
    pub(super) fn decide_import(&mut self, key: &str, choice: Choice) {
        let review = match self.product_change.take() {
            Some(Pending::Import(review)) => review,
            Some(Pending::LibraryImport(r)) => return self.decide_library_import(r, key, choice),
            other => {
                self.product_change = other;
                return;
            }
        };
        if review.revision != self.editor.revision() || review.base != impact_base(self.editor.project()) {
            self.message = Some("The project changed since this import was previewed: import the list again".into());
            self.import_record(&review.name, &review.source, "refused: stale decision", plan_steps(&review.plan), None);
            return;
        }
        if !review
            .plan
            .entries
            .iter()
            .any(|e| e.conflicts.iter().any(|c| format!("{}/{}", e.product.0, c.field) == key))
        {
            self.message = Some(format!("`{key}` is not a conflict of this import"));
            self.product_change = Some(Pending::Import(review));
            return;
        }
        let ImportReview { name, source, parsed, mut plan, .. } = *review;
        plan.decisions.choices.insert(key.to_owned(), choice);
        self.plan_parts_import(name, source, parsed, plan.decisions);
    }

    /// Cancel the previewed change; a cancelled import is reported (F06).
    pub(super) fn cancel_product_change(&mut self) {
        if let Some(Pending::Import(review)) = self.product_change.take() {
            self.import_record(&review.name, &review.source, "cancelled", plan_steps(&review.plan), None);
            self.message = Some("Import cancelled".into());
        }
    }

    /// Apply the previewed product change or import, exactly as previewed, as one undo step, if
    /// nothing changed since; a change touching safety needs `confirm_safety`.
    pub(super) fn confirm_product_change(&mut self, confirm_safety: bool) {
        let Some(pending) = self.product_change.take() else { return };
        let fresh = |revision: u64, base: &str, s: &Self| {
            revision == s.editor.revision() && base == impact_base(s.editor.project())
        };
        match pending {
            Pending::Change { title, commands, revision, base, info } => {
                if !fresh(revision, &base, self) {
                    self.message = Some("The project changed since this was previewed: preview it again".into());
                    return;
                }
                if !info.safety.is_empty() && !confirm_safety {
                    self.message = Some(format!("{title} touches safety: confirm the safety impact too"));
                    self.product_change = Some(Pending::Change { title, commands, revision, base, info });
                    return;
                }
                let r = self.editor.run(&title, commands);
                self.report(r);
                if self.message.is_none() {
                    self.message = Some(title);
                }
            }
            other @ (Pending::Library(_) | Pending::LibraryImport(_)) => {
                if !other.info().safety.is_empty() && !confirm_safety {
                    self.message = Some("It touches safety: confirm the safety impact too".into());
                    self.product_change = Some(other);
                    return;
                }
                self.confirm_library(other);
            }
            Pending::Import(review) => {
                if !fresh(review.revision, &review.base, self) {
                    self.message =
                        Some("The project changed since this import was previewed: import the list again".into());
                    self.import_record(&review.name, &review.source, "refused: stale", plan_steps(&review.plan), None);
                    return;
                }
                if review.plan.hash() != review.plan_hash
                    || !review.plan.open_conflicts().is_empty()
                    || !review.info.ready
                {
                    self.message = Some("Decide every conflict first".into());
                    self.product_change = Some(Pending::Import(review));
                    return;
                }
                if !review.info.safety.is_empty() && !confirm_safety {
                    self.message = Some("The import touches safety: confirm the safety impact too".into());
                    self.product_change = Some(Pending::Import(review));
                    return;
                }
                let ImportReview { name, source, plan, commands, counts: (added, updated), impact, .. } = *review;
                if commands.is_empty() {
                    self.message = Some("Nothing new to import: the catalogue already has these parts".into());
                    self.import_record(&name, &source, "unchanged", plan_steps(&plan), None);
                    return;
                }
                let r = self.editor.run(&format!("Import {} parts", added + updated), vec![Command::Batch(commands)]);
                let failed = r.is_err();
                self.report(r);
                if failed {
                    self.import_record(&name, &source, "refused: not applied", plan_steps(&plan), None);
                    return;
                }
                self.import_record(&name, &source, "applied", plan_steps(&plan), Some(impact));
                if self.message.is_none() {
                    self.message = Some(format!("Imported {added} new parts, updated {updated}"));
                }
            }
        }
    }

    /// Queue an import report: written with the engineering files in the next save, as one
    /// transaction (F06).
    fn import_record(
        &mut self,
        name: &str,
        source: &str,
        outcome: &str,
        mut steps: Vec<String>,
        impact: Option<change::Impact>,
    ) {
        let mut r =
            change::ChangeRecord::new(Actor::person(), change::RecordKind::Import, &format!("Import {name}"), outcome);
        steps.insert(0, format!("source {name} sha256:{source}"));
        r.steps = steps;
        r.result = impact.as_ref().map(|i| i.result.clone());
        r.impact = impact;
        r.base = Some(self.committed.clone());
        self.records.push(r);
    }
}

/// The engineering content an import or a product change was previewed against.
fn impact_base(p: &ecad_model::Project) -> String {
    p.content_hash().unwrap_or_default()
}

/// What an import report lists: the plan (hash, decisions) and each row's outcome.
fn plan_steps(plan: &ImportPlan) -> Vec<String> {
    let mut out = vec![format!("plan {}", plan.hash()), plan.summary()];
    for (k, c) in &plan.decisions.choices {
        out.push(format!("decided {k}: {c:?}"));
    }
    for e in &plan.entries {
        out.push(format!("{:?} {} (id:{})", e.action, e.result.label(), e.product.0));
    }
    for r in &plan.rejected {
        out.push(format!("rejected row {}: {}", r.row, r.why));
    }
    out
}
