//! Baselines and modification packages on disk (S1, sections 4.6, 4.7, 12.4 and 12.7; D26, D27,
//! D29, D36, D38, D40, D43).
//!
//! - **Baselines** are immutable snapshots: a record `baselines/<id>.json` (name, kind,
//!   provenance, the SHA-256 and size of every engineering file, every durable object the
//!   engineering content references, and the documents issued with it), and their contents in
//!   the durable object store `objects/<sha256>` ([`crate::objects`]), shared between
//!   baselines and with library revisions. Creation writes every object first (synced), then
//!   commits the record through the store's journal with the manifest: a crash leaves no
//!   baseline (at most unreferenced objects, listed, never deleted) or a complete one.
//! - **Modification packages** are records `modifications/<id>.json` with their status
//!   (proposed, approved, released, installed, cancelled), the baseline they started from, the
//!   exact revision a person approved, the revision baseline they were released as, the
//!   installation confirmation and an event history. One is open (proposed or approved) at a
//!   time (D36). Every transition is one journalled commit with a change record.
//! - **The gate** ([`gate`]) runs inside every commit that changes engineering content: once
//!   an as-built baseline exists, the change needs an open package (D40), and a change while
//!   the open package is approved returns it to proposed in the same transaction (12.7).
//!   Viewing, searching, printing, exporting and preferences never commit engineering content,
//!   so they never meet it. Lifecycle transitions themselves (cancel, reopen, installation,
//!   restoring a baseline in a package) are marked and pass.
//!
//! Both kinds of record are workflow files: listed with their hashes in the committed manifest
//! (D43), retained, verified at open, and refused when changed outside Electric Studio. A
//! baseline's reference ([`BaselineRef`]) carries its record's hash, so an approval or an
//! installation confirmation names exactly the content it covered.

use crate::state::{self, Entry, Revision};
use crate::{ProjectError, Result, io, objects, store};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// Baseline records, inside the project folder.
pub const BASELINES: &str = "baselines";
/// Modification package records.
pub const MODIFICATIONS: &str = "modifications";

/// The time, UTC, as `2026-11-28T09:35:00Z`.
pub fn now() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (days, rem) = (secs / 86_400, secs % 86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// What stage of the machine's life a baseline records (12.4, 12.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BaselineKind {
    /// Any time, for comparison.
    Draft,
    /// The first release for manufacturing.
    Released,
    /// What is physically installed, confirmed by a person.
    AsBuilt,
    /// A modification package released to be carried out.
    Revision,
    /// A cancelled package's working state, kept so the package can be reopened.
    Package,
}

impl BaselineKind {
    pub fn label(self) -> &'static str {
        match self {
            BaselineKind::Draft => "draft",
            BaselineKind::Released => "released",
            BaselineKind::AsBuilt => "as-built",
            BaselineKind::Revision => "revision",
            BaselineKind::Package => "package snapshot",
        }
    }
    /// A release for manufacturing or for a modification: what installation confirms.
    pub fn is_release(self) -> bool {
        matches!(self, BaselineKind::Released | BaselineKind::Revision)
    }
}

impl std::str::FromStr for BaselineKind {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, String> {
        Ok(match s {
            "draft" => BaselineKind::Draft,
            "released" => BaselineKind::Released,
            "as-built" | "asBuilt" | "as_built" => BaselineKind::AsBuilt,
            "revision" => BaselineKind::Revision,
            "package" => BaselineKind::Package,
            other => return Err(format!("unknown baseline kind `{other}` (draft, released, as-built, revision)")),
        })
    }
}

/// A document issued with a baseline (an export, a report), stored as an object so it can be
/// handed out again exactly as issued (D27).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issued {
    /// Its file name, like `bom.csv` or `drawings.pdf`.
    pub name: String,
    /// How to regenerate it for comparison: `report:<name>`, `pdf`, `tia`.
    pub kind: String,
    pub sha256: String,
    pub size: u64,
}

/// A baseline named with its record's exact content.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BaselineRef {
    pub id: String,
    /// SHA-256 of the baseline's record file, as the manifest lists it.
    pub hash: String,
}

impl std::fmt::Display for BaselineRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}#{}", self.id, self.hash.get(..12).unwrap_or(&self.hash))
    }
}

/// An immutable snapshot of the project's complete engineering state (12.4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Baseline {
    pub format: u32,
    pub id: String,
    /// Order of creation in this project: the latest as-built is the highest.
    pub sequence: u64,
    pub name: String,
    pub kind: BaselineKind,
    /// The title block's revision index it matches, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<String>,
    pub created: String,
    /// Who made it, as trusted code names them.
    pub by: String,
    #[serde(default)]
    pub note: String,
    /// The project format of its files, and the program that made it.
    pub project_format: u32,
    pub program: String,
    /// The committed revision of the working project it was taken from (for an as-built
    /// baseline: the working revision when installation was confirmed; its content comes from
    /// the released baseline, never from the working project).
    pub source: Revision,
    /// The engineering content digest of its files ([`state::digest`]).
    pub content: String,
    /// Every engineering file, by path inside the project folder.
    pub files: BTreeMap<String, Entry>,
    /// Durable objects its content references (library revisions, assets), with what needs each.
    #[serde(default)]
    pub objects: BTreeMap<String, String>,
    /// Documents issued with it.
    #[serde(default)]
    pub issued: Vec<Issued>,
    /// The modification package it belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
    /// For an as-built baseline: the released baseline whose installation was confirmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_from: Option<BaselineRef>,
    /// For an as-built baseline: the commissioning deviations a person reviewed and confirmed
    /// (their change set's hash and a line per operation).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deviations: Option<Deviations>,
    /// For a release: the package approval it was released under (the reviewed revision).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<PackageApproval>,
}

/// Commissioning deviations included in an as-built baseline (D40).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deviations {
    /// SHA-256 of the reviewed deviation change set.
    pub hash: String,
    /// What each operation did, as reviewed.
    pub lines: Vec<String>,
}

impl Baseline {
    pub fn path(&self) -> String {
        baseline_path(&self.id)
    }
    pub fn file(&self) -> Result<(String, Vec<u8>)> {
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|source| ProjectError::Json { path: self.path().into(), source })?;
        Ok((self.path(), bytes))
    }
    pub fn label(&self) -> String {
        format!("{} {} ({})", self.kind.label(), self.name, self.id.get(..8).unwrap_or(&self.id))
    }
    /// Every object it needs, with what needs it: its files, its referenced objects, its
    /// issued documents.
    pub fn needs(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        let me = self.label();
        for (path, e) in &self.files {
            out.entry(e.sha256.clone()).or_insert_with(|| format!("{me}: {path}"));
        }
        for (name, what) in &self.objects {
            out.entry(name.clone()).or_insert_with(|| format!("{me}: {what}"));
        }
        for d in &self.issued {
            out.entry(d.sha256.clone()).or_insert_with(|| format!("{me}: issued {}", d.name));
        }
        out
    }
}

pub fn baseline_path(id: &str) -> String {
    format!("{BASELINES}/{id}.json")
}
pub fn package_path(id: &str) -> String {
    format!("{MODIFICATIONS}/{id}.json")
}

/// A modification package's status (12.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PackageStatus {
    /// Open: being designed (and after any change following approval).
    Proposed,
    /// Open: approved by a person at an exact revision.
    Approved,
    /// Released as a revision baseline; not installed yet.
    Released,
    /// Confirmed installed by a person; an as-built baseline records it.
    Installed,
    /// Discarded; its changes kept in a package snapshot for reopening.
    Cancelled,
}

impl PackageStatus {
    pub fn label(self) -> &'static str {
        match self {
            PackageStatus::Proposed => "proposed",
            PackageStatus::Approved => "approved",
            PackageStatus::Released => "released (not installed)",
            PackageStatus::Installed => "installed",
            PackageStatus::Cancelled => "cancelled",
        }
    }
    /// Open: engineering changes go into it (D40).
    pub fn is_open(self) -> bool {
        matches!(self, PackageStatus::Proposed | PackageStatus::Approved)
    }
}

/// A person's approval of a package: the exact revision and comparison they reviewed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageApproval {
    pub by: String,
    pub at: String,
    /// The committed revision reviewed: any later engineering change invalidates it.
    pub revision: Revision,
    /// The digest of the comparison with the package's base, as reviewed.
    pub impact: String,
}

/// The installation confirmation of a package's release (D40).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Installation {
    pub by: String,
    pub at: String,
    /// The released baseline confirmed installed.
    pub released: BaselineRef,
    /// The as-built baseline made from it.
    pub as_built: BaselineRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deviations: Option<Deviations>,
}

/// One step of a package's history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub at: String,
    pub by: String,
    pub what: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

/// A modification package (12.7, D36).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Package {
    pub format: u32,
    pub id: String,
    /// Order of opening.
    pub sequence: u64,
    pub title: String,
    #[serde(default)]
    pub reason: String,
    pub opened: String,
    pub opened_by: String,
    /// The baseline the working project held when the package opened (the latest as-built,
    /// or a released revision not installed yet): what cancel returns to. Rebased onto the
    /// new as-built when that release's installation is confirmed.
    pub base: BaselineRef,
    /// The as-built baseline current when it opened (the comparison D36 names).
    pub as_built: BaselineRef,
    pub status: PackageStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<PackageApproval>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<BaselineRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installation: Option<Installation>,
    /// When cancelled: its working state, for reopening.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<BaselineRef>,
    #[serde(default)]
    pub events: Vec<Event>,
}

impl Package {
    pub fn path(&self) -> String {
        package_path(&self.id)
    }
    pub fn file(&self) -> Result<(String, Vec<u8>)> {
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|source| ProjectError::Json { path: self.path().into(), source })?;
        Ok((self.path(), bytes))
    }
    pub fn label(&self) -> String {
        format!("{} ({}, {})", self.title, self.id.get(..8).unwrap_or(&self.id), self.status.label())
    }
    pub fn event(&mut self, by: &str, what: &str, detail: impl Into<String>) {
        self.events.push(Event { at: now(), by: by.to_owned(), what: what.to_owned(), detail: detail.into() });
    }
}

fn ids_in(dir: &Path, folder: &str) -> Result<Vec<String>> {
    Ok(state::workflow_files(dir)?
        .into_iter()
        .filter_map(|p| p.strip_prefix(&format!("{folder}/")).and_then(|f| f.strip_suffix(".json")).map(str::to_owned))
        .collect())
}

fn check_id(id: &str) -> Result<()> {
    if id.is_empty() || id.len() > 80 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(ProjectError::Lifecycle { dir: Default::default(), reason: format!("`{id}` is not an id") });
    }
    Ok(())
}

/// A baseline record, checked against the committed manifest, with its reference.
pub fn read_baseline(dir: &Path, id: &str) -> Result<(Baseline, BaselineRef)> {
    check_id(id)?;
    let path = baseline_path(id);
    let bytes = state::read_workflow(dir, &path)?;
    let b: Baseline =
        serde_json::from_slice(&bytes).map_err(|source| ProjectError::Json { path: dir.join(&path), source })?;
    if b.id != id || b.format != 1 {
        return Err(ProjectError::Canonical { path: dir.join(&path), reason: "its id doesn't match its name".into() });
    }
    for p in b.files.keys() {
        state::check_path(p).map_err(|reason| ProjectError::Canonical { path: dir.join(&path), reason })?;
    }
    for name in b.needs().keys() {
        if !ecad_model::product::is_sha256(name) {
            return Err(ProjectError::Canonical {
                path: dir.join(&path),
                reason: format!("`{name}` is not an object"),
            });
        }
    }
    Ok((b, BaselineRef { id: id.to_owned(), hash: state::sha256(&bytes) }))
}

/// Every baseline, in order of creation.
pub fn baselines(dir: &Path) -> Result<Vec<(Baseline, BaselineRef)>> {
    let mut out = Vec::new();
    for id in ids_in(dir, BASELINES)? {
        out.push(read_baseline(dir, &id)?);
    }
    out.sort_by_key(|(b, _)| b.sequence);
    Ok(out)
}

/// A baseline by id, an unambiguous id prefix, or name (the latest with it).
pub fn find_baseline(dir: &Path, which: &str) -> Result<(Baseline, BaselineRef)> {
    let all = baselines(dir)?;
    let w = which.trim();
    if let Some(found) = all.iter().find(|(b, _)| b.id == w) {
        return Ok(found.clone());
    }
    let by_prefix: Vec<_> = all.iter().filter(|(b, _)| w.len() >= 4 && b.id.starts_with(w)).collect();
    if by_prefix.len() == 1 {
        return Ok(by_prefix[0].clone());
    }
    if by_prefix.len() > 1 {
        return Err(ProjectError::Lifecycle { dir: dir.to_owned(), reason: format!("`{w}` names several baselines") });
    }
    all.iter()
        .rev()
        .find(|(b, _)| b.name == w)
        .cloned()
        .ok_or_else(|| ProjectError::Lifecycle { dir: dir.to_owned(), reason: format!("no baseline `{w}`") })
}

/// The latest as-built baseline: the machine's current physical state.
pub fn latest_as_built(dir: &Path) -> Result<Option<(Baseline, BaselineRef)>> {
    Ok(baselines(dir)?.into_iter().rev().find(|(b, _)| b.kind == BaselineKind::AsBuilt))
}

pub fn read_package(dir: &Path, id: &str) -> Result<Package> {
    check_id(id)?;
    let path = package_path(id);
    let bytes = state::read_workflow(dir, &path)?;
    let p: Package =
        serde_json::from_slice(&bytes).map_err(|source| ProjectError::Json { path: dir.join(&path), source })?;
    if p.id != id || p.format != 1 {
        return Err(ProjectError::Canonical { path: dir.join(&path), reason: "its id doesn't match its name".into() });
    }
    Ok(p)
}

/// Every package, in order of opening.
pub fn packages(dir: &Path) -> Result<Vec<Package>> {
    let mut out = Vec::new();
    for id in ids_in(dir, MODIFICATIONS)? {
        out.push(read_package(dir, &id)?);
    }
    out.sort_by_key(|p| p.sequence);
    Ok(out)
}

/// The open package (proposed or approved), if any. More than one is a damaged folder.
pub fn open_package(dir: &Path) -> Result<Option<Package>> {
    let mut open: Vec<Package> = packages(dir)?.into_iter().filter(|p| p.status.is_open()).collect();
    if open.len() > 1 {
        return Err(ProjectError::Lifecycle {
            dir: dir.to_owned(),
            reason: "more than one modification package is open (D36): the folder's records are inconsistent".into(),
        });
    }
    Ok(open.pop())
}

/// The next creation sequence number for baselines or packages.
pub fn next_sequence(dir: &Path, folder: &str) -> Result<u64> {
    Ok(match folder {
        BASELINES => baselines(dir)?.last().map(|(b, _)| b.sequence).unwrap_or(0) + 1,
        _ => packages(dir)?.last().map(|p| p.sequence).unwrap_or(0) + 1,
    })
}

/// What [`gate`] decided for a commit that changes engineering content.
/// `manifest` is the committed manifest the commit verified the folder against: a project
/// with no baseline record in it has no as-built, and the gate costs nothing.
pub(crate) fn gate(dir: &Path, extras: &state::Extras, manifest: &state::Manifest) -> Result<Vec<(String, Vec<u8>)>> {
    if extras.lifecycle || !manifest.workflow.keys().any(|k| k.starts_with("baselines/")) {
        return Ok(Vec::new());
    }
    if latest_as_built(dir)?.is_none() {
        return Ok(Vec::new());
    }
    let Some(mut package) = open_package(dir)? else {
        return Err(ProjectError::PackageRequired(dir.to_owned()));
    };
    if package.status != PackageStatus::Approved {
        return Ok(Vec::new());
    }
    // An engineering change after approval invalidates it (12.7): back to proposed, naming
    // the change (its change records in this same commit).
    let records: Vec<&str> =
        extras.workflow.iter().map(|(p, _)| p.as_str()).filter(|p| p.starts_with("changes/")).collect();
    let reviewed = package.approval.as_ref().map(|a| a.revision.to_string()).unwrap_or_default();
    package.status = PackageStatus::Proposed;
    package.approval = None;
    let detail = format!(
        "engineering changed after the approval at {reviewed}; change: {}",
        if records.is_empty() { "unrecorded commit".to_owned() } else { records.join(", ") }
    );
    package.event("system", "approval invalidated", detail);
    Ok(vec![package.file()?])
}

/// Files by path inside the project folder, with their bytes.
pub type Files = Vec<(String, Vec<u8>)>;

/// Every engineering file of the committed generation, with the manifest's entries, for a
/// baseline of the working project. The caller holds the lock and verified the folder clean.
pub fn committed_engineering(dir: &Path) -> Result<(Revision, Files)> {
    let m = state::read_manifest(dir)?.ok_or_else(|| ProjectError::Lifecycle {
        dir: dir.to_owned(),
        reason: "no committed manifest yet: save the project once".into(),
    })?;
    let mut files = Vec::new();
    for (path, entry) in &m.files {
        state::check_on_disk(dir, path).map_err(|reason| ProjectError::Canonical { path: dir.join(path), reason })?;
        let bytes = std::fs::read(dir.join(path)).map_err(io(&dir.join(path)))?;
        if state::sha256(&bytes) != entry.sha256 {
            return Err(ProjectError::External { dir: dir.to_owned(), summary: format!("{path} changed") });
        }
        files.push((path.clone(), bytes));
    }
    Ok((m.revision(), files))
}

/// What to put in a new baseline.
pub struct NewBaseline<'a> {
    pub id: String,
    pub name: String,
    pub kind: BaselineKind,
    pub index: Option<String>,
    pub by: String,
    pub note: String,
    pub source: Revision,
    /// The engineering files (rendered canonically).
    pub files: &'a [(String, Vec<u8>)],
    /// The project the files render, for its referenced durable objects.
    pub project: &'a ecad_model::Project,
    /// Documents to issue with it: name, kind, bytes.
    pub issued: Vec<(String, String, Vec<u8>)>,
    pub package: Option<String>,
    pub installed_from: Option<BaselineRef>,
    pub deviations: Option<Deviations>,
    pub approval: Option<PackageApproval>,
}

/// Stage a baseline: every object its content needs is checked present, then its files and
/// issued documents are written as durable objects (synced) before anything names them.
/// Returns the record to commit; nothing references the objects until it is committed. The
/// caller holds the lock.
pub fn stage_baseline(dir: &Path, new: NewBaseline<'_>) -> Result<Baseline> {
    check_id(&new.id)?;
    // Complete content (D27): every object the engineering content references must be there
    // and intact; an incomplete baseline is refused, never made.
    let mut referenced = BTreeMap::new();
    for name in new.project.referenced_objects() {
        referenced.insert(name, "a product revision or asset".to_owned());
    }
    let report = objects::verify(dir, &referenced, false)?;
    if !report.intact() {
        return Err(ProjectError::Lifecycle {
            dir: dir.to_owned(),
            reason: format!(
                "the project's referenced objects are incomplete, so no baseline was made: {}",
                report.summary()
            ),
        });
    }
    let mut files = BTreeMap::new();
    for (path, bytes) in new.files {
        state::check_path(path).map_err(|reason| ProjectError::Canonical { path: dir.join(path), reason })?;
        files.insert(path.clone(), Entry { sha256: state::sha256(bytes), size: bytes.len() as u64 });
    }
    let content = state::digest(files.iter().map(|(p, e)| (p.as_str(), e.sha256.as_str())));
    let mut issued = Vec::new();
    for (name, kind, bytes) in &new.issued {
        state::check_path(name).map_err(|reason| ProjectError::Canonical { path: dir.join(name), reason })?;
        issued.push(Issued {
            name: name.clone(),
            kind: kind.clone(),
            sha256: state::sha256(bytes),
            size: bytes.len() as u64,
        });
    }
    let written = objects::write_all(
        dir,
        new.files.iter().map(|(_, b)| b.as_slice()).chain(new.issued.iter().map(|(_, _, b)| b.as_slice())),
    )?;
    let expected = new.files.iter().map(|(_, b)| b).chain(new.issued.iter().map(|(_, _, b)| b));
    if written.iter().zip(expected).any(|(n, b)| *n != state::sha256(b)) {
        return Err(ProjectError::Lifecycle {
            dir: dir.to_owned(),
            reason: "an object was written under another name".into(),
        });
    }
    let format = new
        .files
        .iter()
        .find(|(p, _)| p == "project.json")
        .and_then(|(_, b)| serde_json::from_slice::<serde_json::Value>(b).ok())
        .and_then(|v| v.get("format").and_then(serde_json::Value::as_u64))
        .unwrap_or(0) as u32;
    let baseline = Baseline {
        format: 1,
        id: new.id,
        sequence: next_sequence(dir, BASELINES)?,
        name: new.name,
        kind: new.kind,
        index: new.index,
        created: now(),
        by: new.by,
        note: new.note,
        project_format: format,
        program: env!("CARGO_PKG_VERSION").to_owned(),
        source: new.source,
        content,
        files,
        objects: referenced,
        issued,
        package: new.package,
        installed_from: new.installed_from,
        deviations: new.deviations,
        approval: new.approval,
    };
    let integrity = verify_baseline(dir, &baseline, false)?;
    if !integrity.complete() {
        return Err(ProjectError::Lifecycle { dir: dir.to_owned(), reason: integrity.summary() });
    }
    Ok(baseline)
}

thread_local! {
    /// Fault injection for tests: fail the next lifecycle commit just before its journal.
    static FAIL_COMMIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// For fault-injection tests: make this thread's next lifecycle commit fail as a crash would
/// just before its journal is written (everything staged, nothing published).
pub fn fail_next_commit(on: bool) {
    FAIL_COMMIT.with(|f| f.set(on));
}

fn injected(dir: &Path) -> Result<()> {
    if FAIL_COMMIT.with(|f| f.replace(false)) {
        return Err(ProjectError::Io { path: dir.to_owned(), source: std::io::Error::other("injected fault") });
    }
    Ok(())
}

/// Commit workflow records only (a baseline, a package transition, a change record), as one
/// transaction with the manifest. The caller holds the lock; the folder must be verified
/// clean and at `expect` when given.
pub fn commit_records(dir: &Path, expect: Option<&Revision>, workflow: Vec<(String, Vec<u8>)>) -> Result<Revision> {
    let current = state::committed(dir)?;
    if let Some(expect) = expect
        && *expect != current
    {
        return Err(ProjectError::Lifecycle {
            dir: dir.to_owned(),
            reason: format!("the project is at {current}, not {expect} as reviewed; review it again"),
        });
    }
    injected(dir)?;
    state::commit_workflow_locked(dir, workflow)
}

/// Commit `project` as the working engineering content in a lifecycle transition (cancel,
/// reopen, installation deviations, restoring a baseline), with `workflow` records, as one
/// transaction. The caller holds the lock; the folder must be clean and at `expect`.
pub fn commit_transition(
    dir: &Path,
    expect: &Revision,
    project: &ecad_model::Project,
    workflow: Vec<(String, Vec<u8>)>,
) -> Result<Revision> {
    let current = state::committed(dir)?;
    if *expect != current {
        return Err(ProjectError::Lifecycle {
            dir: dir.to_owned(),
            reason: format!("the project is at {current}, not {expect} as reviewed; review it again"),
        });
    }
    injected(dir)?;
    let extras = state::Extras { workflow, lifecycle: true };
    crate::save_locked(project, dir, extras).map(|(_, r)| r)
}

/// The files a project renders to in this folder's format (for a baseline of a project that
/// isn't the working one: an as-built made from a release plus deviations).
pub fn render_for(project: &ecad_model::Project, dir: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    crate::render(project, crate::written_format(project, dir))
}

/// A baseline's integrity (D26, D43): every file, referenced object and issued document
/// present and matching its hash, and the files' digest matching the recorded content.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Integrity {
    pub baseline: String,
    /// Missing objects, with what needs each.
    pub missing: Vec<(String, String)>,
    /// Damaged objects (quarantined when repairing), with what needs each.
    pub damaged: Vec<(String, String)>,
    /// The record's own inconsistencies (its content digest).
    pub record: Vec<String>,
}

impl Integrity {
    pub fn complete(&self) -> bool {
        self.missing.is_empty() && self.damaged.is_empty() && self.record.is_empty()
    }
    pub fn summary(&self) -> String {
        if self.complete() {
            return format!("{}: complete, every object present and intact", self.baseline);
        }
        let mut parts = Vec::new();
        let short = |l: &[(String, String)]| {
            l.iter().map(|(n, w)| format!("{} ({w})", n.get(..12).unwrap_or(n))).collect::<Vec<_>>().join(", ")
        };
        if !self.missing.is_empty() {
            parts.push(format!("missing: {}", short(&self.missing)));
        }
        if !self.damaged.is_empty() {
            parts.push(format!("damaged: {}", short(&self.damaged)));
        }
        parts.extend(self.record.iter().cloned());
        format!("{}: incomplete: {}", self.baseline, parts.join("; "))
    }
}

/// Verify a baseline. With `repair`, damaged objects move to `objects/damaged/` (never deleted).
pub fn verify_baseline(dir: &Path, b: &Baseline, repair: bool) -> Result<Integrity> {
    let report = objects::verify(dir, &b.needs(), repair)?;
    let mut out =
        Integrity { baseline: b.label(), missing: report.missing, damaged: report.damaged, record: Vec::new() };
    let digest = state::digest(b.files.iter().map(|(p, e)| (p.as_str(), e.sha256.as_str())));
    if digest != b.content {
        out.record.push("its file list doesn't match its recorded content".into());
    }
    // The record is not an authority for its own dependency closure. Decode its
    // engineering files and discover the pinned product revisions and their assets.
    let unavailable = |name: &str| {
        out.missing.iter().chain(&out.damaged).any(|(hash, _)| hash == name)
    };
    for document in &b.issued {
        if !unavailable(&document.sha256)
            && objects::read(dir, &document.sha256)?.is_some_and(|bytes| bytes.len() as u64 != document.size)
        {
            out.record.push(format!("issued {} size differs from its record", document.name));
        }
    }
    if !b.files.values().any(|entry| unavailable(&entry.sha256)) {
        match snapshot_project(dir, b) {
            Ok(project) => {
                for (product, problem) in project.missing_objects() {
                    out.record.push(format!("{product}: {problem}"));
                }
                let roots = project.referenced_objects();
                for name in roots.iter().filter(|name| !b.objects.contains_key(*name)) {
                    out.record.push(format!("undeclared required object {name}"));
                }
                let required: BTreeMap<_, _> =
                    roots.into_iter().map(|name| (name, format!("{}: engineering dependency", b.label()))).collect();
                let extra = objects::verify(dir, &required, repair)?;
                for missing in extra.missing {
                    if !out.missing.iter().any(|(name, _)| name == &missing.0) {
                        out.missing.push(missing);
                    }
                }
                for damaged in extra.damaged {
                    if !out.damaged.iter().any(|(name, _)| name == &damaged.0) {
                        out.damaged.push(damaged);
                    }
                }
            }
            Err(e) => out.record.push(format!("invalid engineering snapshot: {e}")),
        }
    }
    Ok(out)
}

/// A baseline's engineering files, each read from the object store and checked against its
/// hash. An incomplete or damaged baseline is refused, naming what is missing.
pub fn baseline_files(dir: &Path, b: &Baseline) -> Result<Vec<(String, Vec<u8>)>> {
    let integrity = verify_baseline(dir, b, false)?;
    if !integrity.complete() {
        return Err(ProjectError::Lifecycle { dir: dir.to_owned(), reason: integrity.summary() });
    }
    snapshot_files(dir, b)
}

fn snapshot_files(dir: &Path, b: &Baseline) -> Result<Files> {
    if b.format != 1 || state::digest(b.files.iter().map(|(p, e)| (p.as_str(), e.sha256.as_str()))) != b.content {
        return Err(ProjectError::Lifecycle {
            dir: dir.to_owned(),
            reason: format!("{}: invalid baseline format or content digest", b.label()),
        });
    }
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for (path, e) in &b.files {
        let valid = match path.split_once('/') {
            None => !path.starts_with('.') && path.ends_with(".json"),
            Some((folder, file)) => {
                ["pages", "symbols", "underlays"].contains(&folder)
                    && !file.starts_with('.')
                    && !file.contains('/')
                    && file.ends_with(".json")
            }
        };
        if !valid || state::check_path(path).is_err() || !seen.insert(path.to_lowercase()) {
            return Err(ProjectError::Lifecycle {
                dir: dir.to_owned(),
                reason: format!("{}: invalid or colliding engineering path {path}", b.label()),
            });
        }
        let bytes = objects::read(dir, &e.sha256)?.ok_or_else(|| ProjectError::Lifecycle {
            dir: dir.to_owned(),
            reason: format!("{}: {path} is missing", b.label()),
        })?;
        if bytes.len() as u64 != e.size {
            return Err(ProjectError::Lifecycle {
                dir: dir.to_owned(),
                reason: format!("{}: {path} size differs from its record", b.label()),
            });
        }
        out.push((path.clone(), bytes));
    }
    Ok(out)
}

/// A baseline's issued document, as issued, checked against its hash.
pub fn issued_document(dir: &Path, b: &Baseline, name: &str) -> Result<Vec<u8>> {
    let d = b.issued.iter().find(|d| d.name == name).ok_or_else(|| ProjectError::Lifecycle {
        dir: dir.to_owned(),
        reason: format!("{} has no issued document `{name}`", b.label()),
    })?;
    objects::read(dir, &d.sha256)?.ok_or_else(|| ProjectError::Lifecycle {
        dir: dir.to_owned(),
        reason: format!("{}: issued {name} is missing", b.label()),
    })
}

/// Open a baseline as a read-only project (the same loader, the format readers of its
/// version), refused when incomplete or damaged.
pub fn load_baseline(dir: &Path, b: &Baseline) -> Result<ecad_model::Project> {
    let integrity = verify_baseline(dir, b, false)?;
    if !integrity.complete() {
        return Err(ProjectError::Lifecycle { dir: dir.to_owned(), reason: integrity.summary() });
    }
    snapshot_project(dir, b)
}

fn snapshot_project(dir: &Path, b: &Baseline) -> Result<ecad_model::Project> {
    let files = snapshot_files(dir, b)?;
    let tmp = tempfile::tempdir().map_err(io(&std::env::temp_dir()))?;
    for folder in ["pages", "symbols", "underlays"] {
        let path = tmp.path().join(folder);
        std::fs::create_dir(&path).map_err(io(&path))?;
    }
    for (path, bytes) in &files {
        let target = tmp.path().join(path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(io(parent))?;
        }
        std::fs::write(&target, bytes).map_err(io(&target))?;
    }
    if crate::format_of(tmp.path())? != b.project_format {
        return Err(ProjectError::Lifecycle {
            dir: dir.to_owned(),
            reason: format!("{}: project format differs from its record", b.label()),
        });
    }
    let mut project = crate::load(tmp.path())?;
    crate::load_closure(dir, &mut project)?;
    Ok(project)
}

/// Validate lifecycle links independently of the manifest's byte-level integrity.
/// Historical releases may remain after withdrawal; only the package's current release is active.
pub fn validate_references(dir: &Path) -> Result<()> {
    let all = baselines(dir)?;
    let packages = packages(dir)?;
    let invalid = |reason: String| ProjectError::Lifecycle { dir: dir.to_owned(), reason };
    let resolve = |reference: &BaselineRef| {
        all.iter()
            .find(|(_, r)| r == reference)
            .map(|(b, _)| b)
            .ok_or_else(|| invalid(format!("missing or changed baseline reference {reference}")))
    };
    let mut sequences = std::collections::BTreeSet::new();
    for (b, _) in &all {
        if b.sequence == 0 || !sequences.insert(b.sequence) {
            return Err(invalid(format!("invalid baseline sequence for {}", b.label())));
        }
        if let Some(id) = &b.package
            && !packages.iter().any(|p| &p.id == id)
        {
            return Err(invalid(format!("{} names a missing package {id}", b.label())));
        }
        match (&b.installed_from, b.kind) {
            (Some(reference), BaselineKind::AsBuilt) => {
                let source = resolve(reference)?;
                if !source.kind.is_release() || source.sequence >= b.sequence || source.package != b.package {
                    return Err(invalid(format!("{} has an invalid installed release", b.label())));
                }
            }
            (None, BaselineKind::AsBuilt) | (Some(_), _) => {
                return Err(invalid(format!("{} has an invalid installation reference", b.label())));
            }
            _ => {}
        }
    }
    sequences.clear();
    let mut open = 0;
    let revision = state::committed(dir)?;
    for p in &packages {
        if p.sequence == 0 || !sequences.insert(p.sequence) {
            return Err(invalid(format!("invalid package sequence for {}", p.label())));
        }
        let base = resolve(&p.base)?;
        let built = resolve(&p.as_built)?;
        if !(base.kind.is_release() || base.kind == BaselineKind::AsBuilt) || built.kind != BaselineKind::AsBuilt {
            return Err(invalid(format!("{} has an invalid base or as-built reference", p.label())));
        }
        if let Some(reference) = &p.release {
            let released = resolve(reference)?;
            if released.kind != BaselineKind::Revision || released.package.as_ref() != Some(&p.id) {
                return Err(invalid(format!("{} has an invalid release reference", p.label())));
            }
        }
        if let Some(reference) = &p.snapshot {
            let snapshot = resolve(reference)?;
            if snapshot.kind != BaselineKind::Package || snapshot.package.as_ref() != Some(&p.id) {
                return Err(invalid(format!("{} has an invalid snapshot reference", p.label())));
            }
        }
        if let Some(i) = &p.installation {
            let installed = resolve(&i.as_built)?;
            let released = resolve(&i.released)?;
            if p.release.as_ref() != Some(&i.released)
                || installed.kind != BaselineKind::AsBuilt
                || installed.installed_from.as_ref() != Some(&i.released)
                || released.package.as_ref() != Some(&p.id)
            {
                return Err(invalid(format!("{} has an invalid installation", p.label())));
            }
        }
        let valid = match p.status {
            PackageStatus::Proposed => p.approval.is_none() && p.release.is_none() && p.installation.is_none(),
            PackageStatus::Approved => {
                p.approval.as_ref().is_some_and(|a| a.revision == revision)
                    && p.release.is_none()
                    && p.installation.is_none()
            }
            PackageStatus::Released => p.approval.is_some() && p.release.is_some() && p.installation.is_none(),
            PackageStatus::Installed => p.approval.is_some() && p.release.is_some() && p.installation.is_some(),
            PackageStatus::Cancelled => p.approval.is_none() && p.snapshot.is_some() && p.installation.is_none(),
        };
        if !valid {
            return Err(invalid(format!("{} has inconsistent lifecycle state", p.label())));
        }
        if p.status.is_open() {
            open += 1;
        }
    }
    if open > 1 {
        return Err(invalid("more than one modification package is open".into()));
    }
    Ok(())
}

/// Every durable object something in the folder needs, with what needs it (D38's roots): the
/// working project's references, every baseline's files, objects and issued documents. (The
/// last committed generation lives in `.ecad/objects`, a separate store; change records,
/// approvals and packages name baselines, which are roots themselves.) Damaged or unreadable
/// records make this an error: cleanup never guesses.
pub fn roots(dir: &Path) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    let mut project = crate::load(dir)?;
    crate::load_closure(dir, &mut project)?;
    let required = project.referenced_objects();
    let problems = project.missing_objects();
    if required.iter().all(|n| project.objects.contains_key(n)) && !problems.is_empty() {
        return Err(ProjectError::Lifecycle {
            dir: dir.to_owned(),
            reason: format!("invalid working project dependencies: {problems:?}"),
        });
    }
    for name in required {
        out.insert(name, "the working project".to_owned());
    }
    for (b, _) in baselines(dir)? {
        let project = snapshot_project(dir, &b)?;
        let required = project.referenced_objects();
        let problems = project.missing_objects();
        if required.iter().all(|n| project.objects.contains_key(n)) && !problems.is_empty() {
            return Err(ProjectError::Lifecycle {
                dir: dir.to_owned(),
                reason: format!("{}: invalid dependencies: {problems:?}", b.label()),
            });
        }
        for name in required {
            if !b.objects.contains_key(&name) {
                return Err(ProjectError::Lifecycle {
                    dir: dir.to_owned(),
                    reason: format!("{}: undeclared required object {name}", b.label()),
                });
            }
        }
        for (name, what) in b.needs() {
            out.entry(name).or_insert(what);
        }
    }
    // Libraries' own objects live in their folders; a project's pinned copies are among the
    // working project's or a baseline's references.
    Ok(out)
}

/// An object cleanup's plan: unreferenced objects, with their age, and which may go.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Cleanup {
    /// Referenced objects (never deleted).
    pub referenced: usize,
    /// Unreferenced objects old enough to delete.
    pub removable: Vec<String>,
    /// Unreferenced objects younger than the grace period: kept.
    pub recent: Vec<String>,
    /// Referenced objects missing or damaged.
    pub problems: objects::Report,
}

/// Plan a cleanup: mark everything reachable from the roots; offer only objects no root
/// reaches and older than `grace`.
pub fn plan_cleanup(dir: &Path, grace: std::time::Duration) -> Result<Cleanup> {
    let roots = roots(dir)?;
    let report = objects::verify(dir, &roots, false)?;
    let mut out = Cleanup { referenced: roots.len(), ..Default::default() };
    let now = std::time::SystemTime::now();
    for name in &report.unreferenced {
        let path = dir.join(objects::DIR).join(name);
        let age = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| now.duration_since(t).ok())
            .unwrap_or_default();
        if age >= grace { out.removable.push(name.clone()) } else { out.recent.push(name.clone()) }
    }
    out.problems = report;
    Ok(out)
}

/// Carry out a reviewed cleanup: under the lock, recompute the plan and delete only objects
/// that are in both the reviewed plan and the fresh one (anything newly referenced is kept).
/// Returns what was deleted.
pub fn cleanup(dir: &Path, reviewed: &Cleanup, grace: std::time::Duration) -> Result<Vec<String>> {
    let _lock = store::Lock::take(dir)?;
    store::recover(dir)?;
    let v = state::verify(dir, &state::Quiet)?;
    if v.committed.is_some() && !v.clean() {
        return Err(ProjectError::External { dir: dir.to_owned(), summary: v.summary() });
    }
    validate_references(dir)?;
    let fresh = plan_cleanup(dir, grace)?;
    if !fresh.problems.intact() {
        return Err(ProjectError::Lifecycle { dir: dir.to_owned(), reason: fresh.problems.summary() });
    }
    let roots = roots(dir)?;
    let mut deleted = Vec::new();
    for name in reviewed.removable.iter().filter(|n| fresh.removable.contains(n)) {
        if roots.contains_key(name) || !ecad_model::product::is_sha256(name) {
            continue;
        }
        let rel = format!("{}/{name}", objects::DIR);
        state::check_on_disk(dir, &rel).map_err(|reason| ProjectError::Canonical { path: dir.join(&rel), reason })?;
        let path = dir.join(&rel);
        if std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file()) {
            std::fs::remove_file(&path).map_err(io(&path))?;
            deleted.push(name.clone());
        }
    }
    store::sync_dir(&dir.join(objects::DIR));
    Ok(deleted)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_baseline<'a>(dir: &Path, files: &'a [(String, Vec<u8>)], p: &'a ecad_model::Project, id: &str) -> Baseline {
        stage_baseline(
            dir,
            NewBaseline {
                id: id.to_owned(),
                name: "B".into(),
                kind: BaselineKind::AsBuilt,
                index: None,
                by: "test".into(),
                note: String::new(),
                source: state::committed(dir).unwrap(),
                files,
                project: p,
                issued: vec![("reports/x.csv".into(), "report:bom".into(), b"a,b\n".to_vec())],
                package: None,
                installed_from: None,
                deviations: None,
                approval: None,
            },
        )
        .unwrap()
    }

    #[test]
    fn a_baseline_interrupted_at_any_step_is_absent_or_complete_and_the_gate_follows_it() {
        let p = ecad_model::sample::start_circuit().unwrap();
        let mut saw = (false, false);
        for n in 0.. {
            let dir = tempfile::tempdir().unwrap();
            crate::save(&p, dir.path()).unwrap();
            let _lock = store::Lock::take(dir.path()).unwrap();
            let (_, files) = committed_engineering(dir.path()).unwrap();
            let b = new_baseline(dir.path(), &files, &p, "b0");
            store::FAIL_AT.with(|f| f.set(Some(n)));
            let result = commit_records(dir.path(), None, vec![b.file().unwrap()]);
            store::FAIL_AT.with(|f| f.set(None));
            store::recover(dir.path()).unwrap();
            assert!(state::verify(dir.path(), &state::Quiet).unwrap().clean(), "step {n}");
            match baselines(dir.path()).unwrap().as_slice() {
                [] => saw.0 = true,
                [(found, _)] => {
                    saw.1 = true;
                    assert!(verify_baseline(dir.path(), found, false).unwrap().complete(), "step {n}");
                    assert_eq!(found, &b);
                }
                more => panic!("step {n}: {} baselines", more.len()),
            }
            // The gate follows what was committed: with the as-built, a change needs a package.
            drop(_lock);
            let mut q = p.clone();
            q.name = "changed".into();
            let gated = crate::save(&q, dir.path());
            assert_eq!(gated.is_err(), latest_as_built(dir.path()).unwrap().is_some(), "step {n}");
            if result.is_ok() {
                break;
            }
        }
        assert!(saw.0 && saw.1, "both outcomes were exercised");
    }

    #[test]
    fn an_approved_package_is_invalidated_in_the_same_commit_as_the_change() {
        let p = ecad_model::sample::start_circuit().unwrap();
        let dir = tempfile::tempdir().unwrap();
        crate::save(&p, dir.path()).unwrap();
        let lock = store::Lock::take(dir.path()).unwrap();
        let (revision, files) = committed_engineering(dir.path()).unwrap();
        let b = new_baseline(dir.path(), &files, &p, "b0");
        let (path, bytes) = b.file().unwrap();
        let r = BaselineRef { id: b.id.clone(), hash: state::sha256(&bytes) };
        commit_records(dir.path(), None, vec![(path, bytes)]).unwrap();
        let mut pkg = Package {
            format: 1,
            id: "p1".into(),
            sequence: 1,
            title: "P".into(),
            reason: String::new(),
            opened: now(),
            opened_by: "test".into(),
            base: r.clone(),
            as_built: r,
            status: PackageStatus::Approved,
            approval: Some(PackageApproval { by: "test".into(), at: now(), revision, impact: "x".into() }),
            release: None,
            installation: None,
            snapshot: None,
            events: Vec::new(),
        };
        commit_records(dir.path(), None, vec![pkg.file().unwrap()]).unwrap();
        drop(lock);
        let mut q = p.clone();
        q.name = "changed".into();
        let record = ("changes/r1.json".to_owned(), b"{}".to_vec());
        crate::save_with(&q, dir.path(), None, state::Extras { workflow: vec![record], ..Default::default() }).unwrap();
        let now_pkg = read_package(dir.path(), "p1").unwrap();
        assert_eq!(now_pkg.status, PackageStatus::Proposed);
        assert!(now_pkg.approval.is_none());
        assert!(now_pkg.events.last().unwrap().detail.contains("changes/r1.json"));
        // A workflow-only commit (a record) changes no engineering content: no invalidation.
        pkg = now_pkg;
        pkg.status = PackageStatus::Approved;
        state::commit_workflow(dir.path(), vec![pkg.file().unwrap()]).unwrap();
        state::commit_workflow(dir.path(), vec![("changes/r2.json".into(), b"{}".to_vec())]).unwrap();
        assert_eq!(read_package(dir.path(), "p1").unwrap().status, PackageStatus::Approved);
    }
}
