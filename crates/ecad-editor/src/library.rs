//! Components libraries in engineering work (M9): the libraries a project uses, and the
//! library-side operations shared by the app, the CLI and MCP.
//!
//! - [`Context`]: the project's libraries ([`ecad_model::Project::libraries`]), loaded in order
//!   of preference, for the registry's library queries and the operations that take and
//!   refresh products. Trusted code loads it from the project's own list: no client names an
//!   arbitrary folder.
//! - **Library changes** follow the same rules as project change sets: prepared (a plan, never
//!   a write), previewed, then applied as one transaction against the exact generation and plan
//!   hash a person or trusted automation reviewed ([`apply_import`]); stale or modified plans
//!   are refused. Assistants preview, never apply. Every import leaves a report in the library.

use crate::change::Actor;
use ecad_model::Project;
use ecad_model::catalogue::{Admitted, Decisions, ImportPlan, ImportProfile, admit, plan_import, plan_package};
use ecad_model::product::{Origin, Provenance, sha256_hex};
use ecad_project::library::{self, Change, Library, ReportEntry};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The libraries an operation may read, with who is acting.
#[derive(Clone, Debug, Default)]
pub struct Context {
    pub libraries: Vec<Library>,
    /// Libraries listed and not loaded, and their objects missing or damaged.
    pub problems: Vec<String>,
    /// The actor as trusted code names it, for provenance and verification.
    pub actor: String,
    pub(crate) person: bool,
    pub at: String,
    /// Listed libraries that could not be opened (or hold another library).
    pub unavailable: usize,
    /// The project folder, for queries that read its baselines and packages (S1).
    pub dir: Option<PathBuf>,
}

/// A library-qualified product reference: `lib:<library>/<reference>`.
pub const LIBRARY_SELECTOR: &str = "lib:";

/// A listed library's folder: relative paths are relative to the project folder.
pub fn library_dir(project_dir: &Path, path: &str) -> PathBuf {
    let p = Path::new(path);
    if p.is_absolute() { p.to_owned() } else { project_dir.join(p) }
}

impl Context {
    /// The project's libraries, from its own list, each checked against the id it was listed
    /// with.
    pub fn load(project_dir: &Path, project: &Project, actor: &Actor) -> Context {
        Self::load_using(project_dir, project, actor, library::open)
    }

    /// Read the listed libraries without running transaction recovery.
    pub fn load_read_only(project_dir: &Path, project: &Project, actor: &Actor) -> Context {
        Self::load_using(project_dir, project, actor, library::open_read_only)
    }

    fn load_using(
        project_dir: &Path,
        project: &Project,
        actor: &Actor,
        open: impl Fn(&Path) -> ecad_project::Result<Library>,
    ) -> Context {
        let mut ctx = Context {
            actor: actor.label(),
            person: matches!(actor, Actor::Person { .. }),
            at: crate::change::now(),
            dir: Some(project_dir.to_owned()),
            ..Context::default()
        };
        for r in &project.libraries {
            match open(&library_dir(project_dir, &r.path)) {
                Ok(lib) if lib.id() == r.id => {
                    ctx.problems.extend(lib.problems.iter().map(|p| format!("library {}: {p}", r.name)));
                    ctx.libraries.push(lib);
                }
                Ok(lib) => {
                    ctx.unavailable += 1;
                    ctx.problems.push(format!(
                        "library {} ({}): the folder holds another library ({})",
                        r.name, r.path, lib.manifest.name
                    ))
                }
                Err(e) => {
                    ctx.unavailable += 1;
                    ctx.problems.push(format!("library {} ({}): {e}", r.name, r.path))
                }
            }
        }
        ctx
    }

    /// A context with these libraries (tests, the app's open libraries).
    pub fn with(libraries: Vec<Library>, actor: &Actor) -> Context {
        Context {
            libraries,
            actor: actor.label(),
            person: matches!(actor, Actor::Person { .. }),
            at: crate::change::now(),
            ..Context::default()
        }
    }

    /// A library by id, name or position (`1` the preferred), or the preferred when `None`.
    /// A name two listed libraries share is refused (F01): name it by id or position.
    pub fn library(&self, which: Option<&str>) -> Result<&Library, String> {
        let Some(w) = which.map(str::trim).filter(|w| !w.is_empty()) else {
            return self.libraries.first().ok_or_else(|| self.none());
        };
        if let Ok(n) = w.parse::<usize>()
            && n >= 1
            && n <= self.libraries.len()
        {
            return Ok(&self.libraries[n - 1]);
        }
        let hits: Vec<&Library> = self
            .libraries
            .iter()
            .filter(|l| l.id().0.to_string() == w || l.manifest.name.eq_ignore_ascii_case(w))
            .collect();
        match hits.as_slice() {
            [one] => Ok(one),
            [] => Err(format!("no library `{w}` among the project's ({})", self.names())),
            many => Err(format!(
                "`{w}` names {} of the project's libraries: name one by id or position ({})",
                many.len(),
                many.iter().map(|l| l.id().0.to_string()).collect::<Vec<_>>().join(", ")
            )),
        }
    }

    fn names(&self) -> String {
        if self.libraries.is_empty() {
            return "none".into();
        }
        self.libraries.iter().map(|l| l.manifest.name.clone()).collect::<Vec<_>>().join(", ")
    }

    fn none(&self) -> String {
        let mut m = "the project uses no components library (add one with `ecad library use`)".to_owned();
        if !self.problems.is_empty() {
            m += &format!("; {}", self.problems.join("; "));
        }
        m
    }

    /// The library product a reference names (F01): in `which` (or a library-qualified
    /// reference `lib:<library>/<reference>`), else the first library in order of preference
    /// that has it. A reference ambiguous in a library stops the search there: a less preferred
    /// library is never used for it. While a listed library could not be opened, an unqualified
    /// reference is refused too: the preferred source may be the one missing.
    pub fn find(&self, which: Option<&str>, reference: &str) -> Result<(&Library, ecad_model::ProductId), String> {
        use ecad_model::catalogue::Lookup;
        let (which, reference) = match reference.trim().strip_prefix(LIBRARY_SELECTOR) {
            Some(rest) => {
                let (l, r) = rest
                    .split_once('/')
                    .ok_or_else(|| format!("`{reference}`: write {LIBRARY_SELECTOR}<library>/<product>"))?;
                if which.is_some_and(|w| !w.trim().is_empty()) {
                    return Err(format!("`{reference}` names its library; don't name another"));
                }
                (Some(l), r)
            }
            None => (which, reference),
        };
        if which.is_some_and(|w| !w.trim().is_empty()) {
            let lib = self.library(which)?;
            return lib.find(reference).map(|id| (lib, id)).map_err(|e| format!("library {}: {e}", lib.manifest.name));
        }
        if self.libraries.is_empty() {
            return Err(self.none());
        }
        if self.unavailable > 0 {
            return Err(format!(
                "{} of the project's libraries could not be opened ({}): name the library for `{reference}`",
                self.unavailable,
                self.problems.join("; ")
            ));
        }
        let mut first = None;
        for lib in &self.libraries {
            match lib.find(reference) {
                Ok(id) => return Ok((lib, id)),
                Err(Lookup::Ambiguous(m)) => return Err(format!("library {}: {m}", lib.manifest.name)),
                Err(Lookup::NotFound(m)) => {
                    first.get_or_insert(m);
                }
            }
        }
        Err(format!("no listed library has `{}` ({})", reference.trim(), first.unwrap_or_default()))
    }

    pub fn provenance(&self, origin: Origin, source: &str) -> Provenance {
        Provenance::new(origin, &self.actor, source, &self.at)
    }
}

/// Read `bytes` (named `file_name`) with `profile` and plan its import into `lib`: nothing is
/// written. The profile defaults to the source's saved one.
pub fn prepare_import(
    lib: &Library,
    file_name: &str,
    bytes: &[u8],
    profile: &ImportProfile,
    decisions: &Decisions,
    actor: &Actor,
) -> Result<ImportPlan, String> {
    if profile.source.trim().is_empty() {
        return Err("an import needs a source name (--source): each source keeps its own profile and base".into());
    }
    let parsed = ecad_exchange::products::read(bytes, file_name, profile).map_err(|e| format!("{file_name}: {e}"))?;
    let hash = sha256_hex(bytes);
    // No time in a plan: the plan a person reviewed is the plan applied, byte for byte; the
    // time is stamped when it is applied.
    let prov = Provenance::new(Origin::Imported, &actor.label(), &format!("{file_name} (sha256:{})", &hash[..16]), "");
    Ok(plan_import(&lib.catalogue, profile, &parsed, file_name, &hash, decisions, &prov))
}

/// A source's saved profile, with what this run changes over it.
pub fn profile_for(lib: &Library, source: &str, overrides: impl FnOnce(&mut ImportProfile)) -> ImportProfile {
    let mut p = lib
        .catalogue
        .sources
        .get(source.trim())
        .map(|s| s.profile.clone())
        .unwrap_or_else(|| ImportProfile { source: source.trim().to_owned(), ..ImportProfile::default() });
    overrides(&mut p);
    p.source = source.trim().to_owned();
    p
}

/// Read and verify a package, and plan its import into `lib` (its source is the package's
/// library). Nothing is written.
pub fn prepare_package(
    lib: &Library,
    file_name: &str,
    bytes: &[u8],
    decisions: &Decisions,
    actor: &Actor,
) -> Result<(ImportPlan, ecad_exchange::package::Package), String> {
    let pkg = ecad_exchange::package::read(bytes).map_err(|e| format!("{file_name}: {e}"))?;
    let hash = sha256_hex(bytes);
    let source = format!("package {} ({})", pkg.manifest.name, pkg.manifest.library.0);
    let prov = Provenance::new(Origin::Imported, &actor.label(), &format!("{file_name} (sha256:{})", &hash[..16]), "");
    let products: Vec<ecad_model::Part> = pkg.products.iter().map(|(p, _)| p.clone()).collect();
    let plan = plan_package(
        &lib.catalogue,
        &source,
        (file_name, &hash),
        &pkg.manifest.manufacturers,
        &products,
        decisions,
        &prov,
    );
    Ok((plan, pkg))
}

/// The persistent report of an import (section 5.1): what was read, done, refused, and why.
pub fn report(plan: &ImportPlan, actor: &Actor, at: &str) -> Value {
    let entries: Vec<Value> = plan
        .entries
        .iter()
        .map(|e| {
            json!({
                "row": e.row, "product": e.product.0, "label": e.label, "action": e.action,
                "taken": e.taken, "kept": e.kept, "added": e.added,
                "conflicts": e.conflicts.iter().map(|c| json!({
                    "field": c.field, "base": c.base, "library": c.ours, "incoming": c.theirs,
                    "decision": e.decided.get(&c.field),
                })).collect::<Vec<_>>(),
                "renumbered": e.renumbered,
            })
        })
        .collect();
    json!({
        "kind": "import-report",
        "at": at,
        "by": actor.label(),
        "library": plan.library.0,
        "base_generation": plan.base_generation,
        "plan": plan.hash(),
        "source": plan.source,
        "file": { "name": plan.file_name, "sha256": plan.file_sha256 },
        "profile": plan.profile,
        "summary": plan.summary(),
        "rows_read": plan.rows_read,
        "added": plan.count(ecad_model::catalogue::Action::Add),
        "updated": plan.count(ecad_model::catalogue::Action::Update),
        "unchanged": plan.count(ecad_model::catalogue::Action::Unchanged),
        "rejected": plan.rejected,
        "likely_duplicates": plan.likely_duplicates,
        "new_manufacturers": plan.new_manufacturers,
        "columns": plan.columns,
        "unparsed": plan.unparsed,
        "warnings": plan.warnings,
        "entries": entries,
    })
}

/// Apply a reviewed import plan to the library at `dir`: refused unless the plan's hash is
/// `expect` (exactly what was reviewed), every conflict is decided and the library is still at
/// the plan's generation. One transaction, with the report. Assistants never apply.
pub fn apply_import(
    dir: &Path,
    plan: &ImportPlan,
    expect: &str,
    actor: &Actor,
    assets: Vec<Vec<u8>>,
) -> Result<(Library, String), String> {
    if actor.is_assistant() {
        return Err("an assistant can preview a library import, never apply it".into());
    }
    let hash = plan.hash();
    if expect.trim() != hash {
        return Err(format!("the plan is not the one reviewed: expected {}, this plan is {hash}", expect.trim()));
    }
    let lib = library::open(dir).map_err(|e| e.to_string())?;
    let Admitted { manufacturers, mut products, snapshots, source } = admit(&lib.catalogue, plan)?;
    let at = crate::change::now();
    for p in &mut products {
        for prov in p.provenance.values_mut().filter(|v| v.at.is_empty()) {
            prov.at = at.clone();
        }
    }
    let report_value = report(plan, actor, &at);
    let mut report_bytes = serde_json::to_vec_pretty(&report_value).map_err(|e| e.to_string())?;
    report_bytes.push(b'\n');
    let id = crate::change::new_id();
    let entry = ReportEntry {
        id: id.clone(),
        at,
        by: actor.label(),
        source: plan.source.clone(),
        file: plan.file_name.clone(),
        sha256: plan.file_sha256.clone(),
        object: String::new(),
        summary: plan.summary(),
    };
    let change = Change {
        library: plan.library,
        base_generation: plan.base_generation,
        base_digest: plan.base_digest.clone(),
        by: actor.label(),
        kind: "import".into(),
        summary: format!("{}: {}", plan.file_name, plan.summary()),
        manufacturers,
        products,
        assets,
        sources: vec![(plan.source.clone(), source)],
        snapshots: snapshots.into_iter().map(|(_, b)| b).collect(),
        report: Some((entry, report_bytes)),
        rename: None,
    };
    let lib = library::commit(dir, change).map_err(|e| e.to_string())?;
    Ok((lib, id))
}

/// A person's change to library products (a user-created product, an edit, a verification):
/// one transaction against `base_generation`.
pub fn commit_products(
    dir: &Path,
    base: &Library,
    products: Vec<ecad_model::Part>,
    manufacturers: Vec<ecad_model::product::Manufacturer>,
    kind: &str,
    summary: &str,
    actor: &Actor,
) -> Result<Library, String> {
    if actor.is_assistant() {
        return Err("an assistant can't change a library".into());
    }
    let change = Change {
        by: actor.label(),
        kind: kind.into(),
        summary: summary.into(),
        manufacturers,
        products,
        ..base.change()
    };
    library::commit(dir, change).map_err(|e| e.to_string())
}

/// A package of `lib`'s products (`selection` by reference; all when empty).
pub fn export_package(lib: &Library, selection: &[String]) -> Result<Vec<u8>, String> {
    let ids: Vec<ecad_model::ProductId> = if selection.is_empty() {
        lib.manifest.products.keys().copied().collect()
    } else {
        selection.iter().map(|r| lib.find(r).map_err(|e| e.to_string())).collect::<Result<_, _>>()?
    };
    let products: Vec<ecad_model::Part> =
        ids.iter().map(|id| lib.product(*id).map(|(p, _)| p.clone())).collect::<Result<_, _>>()?;
    ecad_exchange::package::write(lib.id(), &lib.manifest.name, &lib.manifest.manufacturers, &products, &|name| {
        lib.object(name).ok()
    })
}
