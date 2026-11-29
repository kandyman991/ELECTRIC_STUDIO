//! Components libraries on disk (M9, sections 4.7 and 5.1): a folder with a transactional
//! manifest and durable, content-addressed objects.
//!
//! ```text
//! my-library/
//!   library.json      format, id, name, generation; manufacturers; each product's current
//!                     revision and its earlier ones; each source's saved import profile, keys
//!                     and last-import snapshots; import reports; the change log
//!   objects/<sha256>  immutable objects: product revisions, source snapshots, import reports,
//!                     assets (data sheets, outlines). Never pruned (see [`crate::objects`])
//!   .ecad-lock        the single-writer lock, released by the OS
//! ```
//!
//! A change ([`Change`]) is one transaction under the lock: it is refused unless the library is
//! still at the generation it was prepared against (stale protection), writes its objects
//! first, then publishes the new manifest by one rename. A crash before the rename leaves the
//! library as it was (unreferenced objects at most, listed by [`verify`]); after it, the new
//! generation. Identities are ids, never names: renaming a manufacturer or the library moves
//! nothing on disk.

use crate::objects;
use crate::{ProjectError, Result, io};
use ecad_model::catalogue::{Catalogue, SourceState, snapshot_from};
use ecad_model::product::{LibraryId, Manufacturer, revision_bytes, revision_from, sha256_hex};
use ecad_model::{Part, ProductId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const MANIFEST: &str = "library.json";
pub const FORMAT: &str = "electric-studio-library";
pub const VERSION: u32 = 1;
/// Largest manifest read.
pub const MAX_MANIFEST: usize = 256 << 20;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProductEntry {
    /// The current revision's object.
    pub revision: String,
    /// Earlier revisions, oldest first: kept and never deleted (projects may pin them).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<String>,
}

/// A kept import report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportEntry {
    pub id: String,
    pub at: String,
    pub by: String,
    pub source: String,
    pub file: String,
    pub sha256: String,
    /// The report's object.
    pub object: String,
    pub summary: String,
}

/// One committed change, appended to the library's log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeEntry {
    pub generation: u64,
    pub at: String,
    pub by: String,
    /// `create`, `import`, `package`, `edit`, `verify`, `rename`.
    pub kind: String,
    pub summary: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: String,
    pub version: u32,
    pub id: LibraryId,
    pub name: String,
    pub generation: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub manufacturers: Vec<Manufacturer>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub products: BTreeMap<ProductId, ProductEntry>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sources: BTreeMap<String, SourceState>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reports: Vec<ReportEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub log: Vec<ChangeEntry>,
}

/// A library as loaded: its manifest, its contents, and what couldn't be read.
#[derive(Clone, Debug)]
pub struct Library {
    pub dir: PathBuf,
    pub manifest: Manifest,
    pub catalogue: Catalogue,
    /// Objects referenced and missing or damaged: what depends on them is refused.
    pub problems: Vec<String>,
}

impl Library {
    pub fn id(&self) -> LibraryId {
        self.manifest.id
    }

    /// A product's current revision, refused while its object is missing or damaged.
    pub fn product(&self, id: ProductId) -> std::result::Result<(&Part, &str), String> {
        let entry = self.manifest.products.get(&id).ok_or_else(|| format!("the library has no product {}", id.0))?;
        let part = self.catalogue.products.get(&id).ok_or_else(|| {
            format!("product {}: its revision {} is missing or damaged", id.0, short(&entry.revision))
        })?;
        Ok((part, entry.revision.as_str()))
    }

    /// An object's bytes, checked.
    pub fn object(&self, name: &str) -> Result<Vec<u8>> {
        objects::read(&self.dir, name)?.ok_or_else(|| ProjectError::Library {
            dir: self.dir.clone(),
            reason: format!("object {} is missing", short(name)),
        })
    }

    /// A product by id, number (one match), or `id:<uuid>`.
    pub fn find(&self, reference: &str) -> std::result::Result<ProductId, String> {
        let r = reference.trim();
        let id_text = r.strip_prefix("id:").unwrap_or(r);
        if let Ok(u) = uuid::Uuid::parse_str(id_text)
            && self.manifest.products.contains_key(&ProductId(u))
        {
            return Ok(ProductId(u));
        }
        let hits: Vec<&Part> = self.catalogue.products.values().filter(|p| p.number == r || p.code == r).collect();
        match hits.as_slice() {
            [one] => Ok(one.id),
            [] => Err(format!("the library has no product `{r}`")),
            many => {
                let list: Vec<String> = many.iter().map(|p| format!("{} (id:{})", p.label(), p.id.0)).collect();
                Err(format!("`{r}` names {} products: {}; name one by id", many.len(), list.join(", ")))
            }
        }
    }
}

fn short(hash: &str) -> &str {
    hash.get(..12).unwrap_or(hash)
}

fn lib_err(dir: &Path, reason: impl Into<String>) -> ProjectError {
    ProjectError::Library { dir: dir.to_owned(), reason: reason.into() }
}

fn check_dir(dir: &Path) -> Result<()> {
    if std::fs::symlink_metadata(dir).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(lib_err(dir, "a library folder can't be a symbolic link"));
    }
    if dir.join("project.json").exists() {
        return Err(lib_err(dir, "this is a project folder, not a library"));
    }
    Ok(())
}

fn now() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    format!("unix:{secs}")
}

/// Create an empty library in `dir` (missing or empty): never over an existing one.
pub fn create(dir: &Path, name: &str, by: &str) -> Result<Library> {
    check_dir(dir)?;
    if name.trim().is_empty() {
        return Err(lib_err(dir, "a library needs a name"));
    }
    std::fs::create_dir_all(dir).map_err(io(dir))?;
    let _lock = crate::store::Lock::take(dir)?;
    let visible = std::fs::read_dir(dir)
        .map_err(io(dir))?
        .filter_map(|e| e.ok())
        .any(|e| !e.file_name().to_string_lossy().starts_with('.'));
    if visible {
        return Err(lib_err(dir, "the folder isn't empty: a library is created in a new or empty folder"));
    }
    let manifest = Manifest {
        format: FORMAT.into(),
        version: VERSION,
        id: LibraryId::new(),
        name: name.trim().into(),
        generation: 1,
        manufacturers: Vec::new(),
        products: BTreeMap::new(),
        sources: BTreeMap::new(),
        reports: Vec::new(),
        log: vec![ChangeEntry {
            generation: 1,
            at: now(),
            by: by.into(),
            kind: "create".into(),
            summary: format!("library {name} created"),
        }],
    };
    publish(dir, &manifest)?;
    drop(_lock);
    open(dir)
}

fn read_manifest(dir: &Path) -> Result<Manifest> {
    let path = dir.join(MANIFEST);
    let bytes = crate::read_bounded(&path, MAX_MANIFEST)?;
    let m: Manifest =
        serde_json::from_slice(&bytes).map_err(|source| ProjectError::Json { path: path.clone(), source })?;
    if m.format != FORMAT {
        return Err(lib_err(dir, format!("not an Electric Studio library ({})", m.format)));
    }
    if m.version > VERSION {
        return Err(lib_err(
            dir,
            format!("library version {} is newer than this program understands ({VERSION})", m.version),
        ));
    }
    Ok(m)
}

/// Remove what an interrupted change left unpublished (the staged manifest, staged objects).
fn recover(dir: &Path) -> Result<()> {
    let staged = dir.join(format!("{MANIFEST}.ecad-new"));
    if staged.exists() {
        std::fs::remove_file(&staged).map_err(io(&staged))?;
    }
    if let Ok(entries) = std::fs::read_dir(dir.join(objects::DIR)) {
        for e in entries.flatten() {
            if e.file_name().to_string_lossy().ends_with(".ecad-new") {
                let p = e.path();
                std::fs::remove_file(&p).map_err(io(&p))?;
            }
        }
    }
    Ok(())
}

/// Open a library: the manifest, every current revision and source snapshot read and checked.
/// Missing or damaged objects are listed in [`Library::problems`], not guessed.
pub fn open(dir: &Path) -> Result<Library> {
    check_dir(dir)?;
    if dir.join(format!("{MANIFEST}.ecad-new")).exists() {
        let _lock = crate::store::Lock::take(dir)?;
        recover(dir)?;
    }
    let manifest = read_manifest(dir)?;
    let mut cat = Catalogue {
        id: manifest.id,
        name: manifest.name.clone(),
        generation: manifest.generation,
        manufacturers: manifest.manufacturers.iter().map(|m| (m.id, m.clone())).collect(),
        products: BTreeMap::new(),
        sources: manifest.sources.clone(),
        snapshots: BTreeMap::new(),
    };
    let mut problems = Vec::new();
    for (id, entry) in &manifest.products {
        match objects::read(dir, &entry.revision) {
            Ok(Some(bytes)) => match revision_from(&bytes) {
                Ok(p) if p.id == *id => {
                    cat.products.insert(*id, p);
                }
                Ok(_) => problems.push(format!("product {}: its revision is of another product", id.0)),
                Err(e) => problems.push(format!("product {}: {e}", id.0)),
            },
            Ok(None) => problems.push(format!("product {}: revision {} is missing", id.0, short(&entry.revision))),
            Err(_) => problems.push(format!("product {}: revision {} is damaged", id.0, short(&entry.revision))),
        }
    }
    for (source, state) in &manifest.sources {
        for (product, name) in &state.imported {
            match objects::read(dir, name).ok().flatten().map(|b| snapshot_from(&b)) {
                Some(Ok(fields)) => {
                    cat.snapshots.insert(name.clone(), fields);
                }
                _ => problems.push(format!(
                    "source {source}: the last import of product {} ({}) is missing or damaged: its next import has no base",
                    product.0,
                    short(name)
                )),
            }
        }
    }
    Ok(Library { dir: dir.to_owned(), manifest, catalogue: cat, problems })
}

/// Everything the manifest reaches: revisions (current and earlier), their assets, source
/// snapshots, reports, each with what needs it. Revisions that can't be read contribute none
/// of their assets (reported as missing or damaged themselves).
pub fn references(lib: &Library) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (id, entry) in &lib.manifest.products {
        for (i, rev) in entry.history.iter().chain(std::iter::once(&entry.revision)).enumerate() {
            let what = if i == entry.history.len() { "current revision" } else { "earlier revision" };
            out.insert(rev.clone(), format!("product {} {what}", id.0));
            if let Ok(Some(bytes)) = objects::read(&lib.dir, rev)
                && let Ok(p) = revision_from(&bytes)
            {
                for a in &p.assets {
                    out.entry(a.sha256.clone()).or_insert_with(|| format!("{} `{}` of {}", a.role, a.name, p.label()));
                }
            }
        }
    }
    for (source, state) in &lib.manifest.sources {
        for name in state.imported.values() {
            out.entry(name.clone()).or_insert_with(|| format!("source {source} snapshot"));
        }
    }
    for r in &lib.manifest.reports {
        out.entry(r.object.clone()).or_insert_with(|| format!("import report {}", r.id));
    }
    out
}

/// Check every object the library reaches; list unreferenced ones (kept). With `repair`,
/// damaged objects are moved to `objects/damaged/`.
pub fn verify(dir: &Path, repair: bool) -> Result<objects::Report> {
    let lib = open(dir)?;
    let _lock = if repair { Some(crate::store::Lock::take(dir)?) } else { None };
    objects::verify(dir, &references(&lib), repair)
}

/// One transaction on a library.
#[derive(Clone, Debug, Default)]
pub struct Change {
    /// The generation it was prepared against: refused if the library moved on.
    pub base_generation: u64,
    pub by: String,
    pub kind: String,
    pub summary: String,
    /// Manufacturers added or updated, by id.
    pub manufacturers: Vec<Manufacturer>,
    /// New revisions of products (new or existing).
    pub products: Vec<Part>,
    /// Asset bytes the revisions name (each checked against the names).
    pub assets: Vec<Vec<u8>>,
    pub sources: Vec<(String, SourceState)>,
    /// Source snapshot objects.
    pub snapshots: Vec<Vec<u8>>,
    /// An import report: its entry (object filled in) and bytes.
    pub report: Option<(ReportEntry, Vec<u8>)>,
    /// A new name for the library.
    pub rename: Option<String>,
}

/// Commit `change` (see the module documentation). Returns the library as committed.
pub fn commit(dir: &Path, change: Change) -> Result<Library> {
    check_dir(dir)?;
    let _lock = crate::store::Lock::take(dir)?;
    recover(dir)?;
    let mut m = read_manifest(dir)?;
    if m.generation != change.base_generation {
        return Err(ProjectError::StaleLibrary {
            dir: dir.to_owned(),
            expected: change.base_generation,
            found: m.generation,
        });
    }
    // Objects first: assets, revisions, snapshots, report.
    let assets: std::collections::BTreeSet<String> =
        objects::write_all(dir, change.assets.iter().map(Vec::as_slice))?.into_iter().collect();
    for p in &change.products {
        for a in &p.assets {
            let present = assets.contains(&a.sha256) || objects::read(dir, &a.sha256).ok().flatten().is_some();
            if !present {
                return Err(lib_err(
                    dir,
                    format!("{}: asset `{}` ({}) is not in the library", p.label(), a.name, short(&a.sha256)),
                ));
            }
        }
    }
    let revision_bytes: Vec<Vec<u8>> =
        change.products.iter().map(|p| revision_bytes(p).map_err(|e| lib_err(dir, e))).collect::<Result<_>>()?;
    let names = objects::write_all(dir, revision_bytes.iter().map(Vec::as_slice))?;
    let revisions: Vec<(ProductId, String)> = change.products.iter().map(|p| p.id).zip(names).collect();
    objects::write_all(dir, change.snapshots.iter().map(Vec::as_slice))?;
    let generation = m.generation + 1;
    if let Some((mut entry, bytes)) = change.report.clone() {
        entry.object = objects::write(dir, &bytes)?;
        m.reports.push(entry);
    }
    for maker in change.manufacturers {
        match m.manufacturers.iter_mut().find(|x| x.id == maker.id) {
            Some(slot) => *slot = maker,
            None => m.manufacturers.push(maker),
        }
    }
    m.manufacturers.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
    for (id, rev) in revisions {
        let entry = m.products.entry(id).or_default();
        if entry.revision != rev {
            if !entry.revision.is_empty() {
                let old = std::mem::take(&mut entry.revision);
                entry.history.push(old);
            }
            entry.revision = rev;
        }
    }
    for (name, state) in change.sources {
        m.sources.insert(name, state);
    }
    if let Some(name) = change.rename {
        m.name = name;
    }
    m.generation = generation;
    m.log.push(ChangeEntry { generation, at: now(), by: change.by, kind: change.kind, summary: change.summary });
    publish(dir, &m)?;
    drop(_lock);
    open(dir)
}

/// Publish a manifest: staged, synced, injected faults honoured, one rename.
fn publish(dir: &Path, m: &Manifest) -> Result<()> {
    let path = dir.join(MANIFEST);
    let mut bytes = serde_json::to_vec_pretty(m).map_err(|source| ProjectError::Json { path: path.clone(), source })?;
    bytes.push(b'\n');
    let staged = dir.join(format!("{MANIFEST}.ecad-new"));
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&staged).map_err(io(&staged))?;
        f.write_all(&bytes).map_err(io(&staged))?;
        f.sync_all().map_err(io(&staged))?;
    }
    objects::injected_fault(&path)?;
    std::fs::rename(&staged, &path).map_err(io(&path))?;
    crate::store::sync_dir(dir);
    Ok(())
}

/// The hash of a revision as the library would store it.
pub fn revision_name(p: &Part) -> std::result::Result<String, String> {
    Ok(sha256_hex(&revision_bytes(p)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn product(number: &str) -> Part {
        Part { description: "Contactor".into(), ..Part::fresh(ecad_model::product::ProductKind::Commercial, number) }
    }

    fn change(lib: &Library, products: Vec<Part>) -> Change {
        Change {
            base_generation: lib.manifest.generation,
            by: "test".into(),
            kind: "edit".into(),
            products,
            ..Change::default()
        }
    }

    #[test]
    fn a_library_commits_revisions_keeps_history_and_refuses_stale_changes() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("lib");
        let lib = create(&dir, "Company", "test").unwrap();
        assert!(create(&dir, "Again", "test").is_err(), "never over an existing library");
        let p = product("EX-1");
        let lib2 = commit(&dir, change(&lib, vec![p.clone()])).unwrap();
        let first = lib2.manifest.products[&p.id].revision.clone();
        assert_eq!(lib2.product(p.id).unwrap().0, &p);
        let edited = Part { description: "Edited".into(), ..p.clone() };
        let lib3 = commit(&dir, change(&lib2, vec![edited.clone()])).unwrap();
        assert_eq!(lib3.manifest.products[&p.id].history, std::slice::from_ref(&first));
        assert!(lib3.object(&first).is_ok(), "earlier revisions stay");
        // Prepared against generation 2: refused now.
        assert!(matches!(commit(&dir, change(&lib2, vec![p.clone()])), Err(ProjectError::StaleLibrary { .. })));
        // A fault before the manifest is published: the library is unchanged.
        let other = product("EX-2");
        objects::fail_write_at(Some(1));
        assert!(commit(&dir, change(&lib3, vec![other.clone()])).is_err());
        objects::fail_write_at(None);
        let after = open(&dir).unwrap();
        assert_eq!(after.manifest, lib3.manifest);
        assert!(!after.manifest.products.contains_key(&other.id));
        // The orphan object is listed, kept.
        let report = verify(&dir, false).unwrap();
        assert!(report.intact());
        assert_eq!(report.unreferenced.len(), 1);
        // A damaged revision is reported, blocks that product, and is quarantined on repair.
        let current = after.manifest.products[&p.id].revision.clone();
        std::fs::write(dir.join(objects::DIR).join(&current), b"tampered").unwrap();
        let broken = open(&dir).unwrap();
        assert_eq!(broken.problems.len(), 1);
        assert!(broken.product(p.id).is_err());
        let r = verify(&dir, true).unwrap();
        assert_eq!(r.damaged.len(), 1);
        assert!(dir.join(objects::DAMAGED).join(&current).exists());
    }

    #[test]
    fn a_held_lock_refuses_a_second_writer() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("lib");
        let lib = create(&dir, "Company", "test").unwrap();
        let _held = crate::store::Lock::take(&dir).unwrap();
        assert!(matches!(commit(&dir, change(&lib, vec![product("A")])), Err(ProjectError::Busy(_))));
    }
}
