//! Engineering states and modification packages (S1: sections 12.4 and 12.7; D26–D29, D36,
//! D40), as operations shared by the app, the CLI and MCP.
//!
//! | Operation | Who | What |
//! | --- | --- | --- |
//! | [`create_baseline`] (draft) | person, trusted CLI | a draft baseline of the committed project |
//! | [`release`] | person | the first release, or an approved package's revision baseline; the shared release gate; issued documents stored |
//! | [`open_package`] | person, trusted CLI | the one open package, from the baseline the working project holds |
//! | [`approve_package`] | person | bound to the exact revision and comparison reviewed |
//! | [`confirm_installation`] | person | an exact released baseline plus reviewed commissioning deviations become the new as-built |
//! | [`cancel_package`] | person | the working project returns to the package's base; the package is kept, cancelled, with a snapshot |
//! | [`reopen_package`] | person | a cancelled package's changes reapplied (three-way, conflicts refused), or a released one reopened |
//!
//! Assistants (MCP) read every state and prepare ordinary change sets; they never create
//! baselines, open, approve, release, cancel or reopen packages, or confirm installation.
//! Every transition is one journalled transaction with a change record (D17); records are
//! never rewritten except a package's own status file, whose history is kept in its events and
//! in the append-only change records.

use crate::change::{self, Actor, ChangeRecord, OpCall, RecordKind};
use crate::report::{self, ChangeReport, Sources};
use ecad_model::Project;
use ecad_project::lifecycle::{
    self as lc, Baseline, BaselineKind, BaselineRef, Deviations, Installation, NewBaseline, Package, PackageApproval,
    PackageStatus,
};
use ecad_project::state::{self, Progress, Quiet};
use ecad_project::{ProjectError, Revision, store};
use serde::Serialize;
use serde_json::Value;
use std::path::Path;

fn err(e: ProjectError) -> String {
    e.to_string()
}

/// Who may do what (D18, D29, D42): a person anything; trusted CLI automation draft baselines
/// and opening a package; an assistant or an outside change nothing.
fn allowed(actor: &Actor, what: &str, cli: bool) -> Result<(), String> {
    match actor {
        Actor::Person { .. } => Ok(()),
        Actor::Cli { .. } if cli => Ok(()),
        Actor::Cli { .. } => Err(format!("{what} is a person's act in the app, not available to CLI automation")),
        Actor::Assistant { .. } => {
            Err(format!("an assistant can't {what}: it may inspect states and prepare proposals"))
        }
        Actor::External => Err(format!("{what} can't be done by an outside change")),
    }
}

/// Take the lock, recover, and check the folder clean and committed.
fn locked(dir: &Path) -> Result<store::Lock, String> {
    let lock = store::Lock::take(dir).map_err(err)?;
    store::recover(dir).map_err(err)?;
    let v = state::verify(dir, &Quiet).map_err(err)?;
    if v.committed.is_none() {
        return Err("the project has no committed manifest yet: save it once in this version".into());
    }
    if !v.clean() {
        return Err(ProjectError::External { dir: dir.to_owned(), summary: v.summary() }.to_string());
    }
    lc::validate_references(dir).map_err(err)?;
    Ok(lock)
}

/// Exact engineering and lifecycle workflow state shown during a person's review.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewToken {
    pub revision: Revision,
    pub workflow: String,
}

pub fn review_token(dir: &Path) -> Result<ReviewToken, String> {
    let manifest = state::read_manifest(dir).map_err(err)?.ok_or("no committed manifest")?;
    let records: Vec<_> = manifest
        .workflow
        .iter()
        .filter(|(path, _)| path.starts_with("baselines/") || path.starts_with("modifications/"))
        .collect();
    let bytes = serde_json::to_vec(&records).map_err(|e| e.to_string())?;
    Ok(ReviewToken { revision: manifest.revision(), workflow: state::sha256(&bytes) })
}

fn check_review(dir: &Path, reviewed: &ReviewToken) -> Result<(), String> {
    if review_token(dir)? != *reviewed {
        return Err("the engineering or lifecycle state changed: review it again".into());
    }
    Ok(())
}

fn record(actor: &Actor, kind: RecordKind, title: &str, outcome: &str, base: &Revision) -> ChangeRecord {
    let mut r = ChangeRecord::new(actor.clone(), kind, title, outcome);
    r.base = Some(base.clone());
    r
}

/// Everything about a folder's states, for the app's panel, the CLI and MCP.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Status {
    pub revision: String,
    /// Digest of the lifecycle records accompanying this revision.
    pub workflow: String,
    pub baselines: Vec<BaselineRow>,
    pub packages: Vec<PackageRow>,
    /// The open package, if any.
    pub open: Option<PackageRow>,
    /// The latest as-built baseline.
    pub as_built: Option<BaselineRow>,
    /// Released baselines not confirmed installed yet.
    pub awaiting_installation: Vec<BaselineRow>,
    /// Engineering changes need an open package (an as-built exists).
    pub package_required: bool,
    /// The approval of the open package is valid at the current revision.
    pub approval_valid: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct BaselineRow {
    pub id: String,
    pub hash: String,
    pub name: String,
    pub kind: String,
    pub created: String,
    pub by: String,
    pub package: Option<String>,
    pub issued: usize,
}

impl BaselineRow {
    fn of(b: &Baseline, r: &BaselineRef) -> BaselineRow {
        BaselineRow {
            id: b.id.clone(),
            hash: r.hash.clone(),
            name: b.name.clone(),
            kind: b.kind.label().into(),
            created: b.created.clone(),
            by: b.by.clone(),
            package: b.package.clone(),
            issued: b.issued.len(),
        }
    }
    pub fn reference(&self) -> BaselineRef {
        BaselineRef { id: self.id.clone(), hash: self.hash.clone() }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct PackageRow {
    pub id: String,
    pub title: String,
    pub reason: String,
    pub status: String,
    pub base: String,
    pub approved_at: Option<String>,
    pub release: Option<String>,
    pub events: Vec<String>,
}

impl PackageRow {
    fn of(p: &Package) -> PackageRow {
        PackageRow {
            id: p.id.clone(),
            title: p.title.clone(),
            reason: p.reason.clone(),
            status: p.status.label().into(),
            base: p.base.to_string(),
            approved_at: p.approval.as_ref().map(|a| a.revision.to_string()),
            release: p.release.as_ref().map(ToString::to_string),
            events: p
                .events
                .iter()
                .map(|e| format!("{} {} by {}: {} {}", e.at, e.what, e.by, e.detail, "").trim().to_owned())
                .collect(),
        }
    }
}

/// Released baselines whose installation hasn't been confirmed: a release with no as-built
/// made from it, and (for a package's) the package still released.
fn awaiting(all: &[(Baseline, BaselineRef)], packages: &[Package]) -> Vec<(Baseline, BaselineRef)> {
    all.iter()
        .filter(|(b, _)| b.kind.is_release())
        .filter(|(b, _)| !all.iter().any(|(x, _)| x.installed_from.as_ref().is_some_and(|f| f.id == b.id)))
        .filter(|(b, reference)| match &b.package {
            Some(id) => packages
                .iter()
                .any(|p| p.id == *id && p.status == PackageStatus::Released && p.release.as_ref() == Some(reference)),
            None => true,
        })
        // A later installed release supersedes older releases, regardless of package.
        .filter(|(b, _)| {
            !all.iter().filter(|(x, _)| x.kind == BaselineKind::AsBuilt).any(|(x, _)| {
                x.installed_from.as_ref().is_some_and(|source| {
                    all.iter().any(|(release, reference)| reference == source && release.sequence > b.sequence)
                })
            })
        })
        .cloned()
        .collect()
}

/// The folder's states.
pub fn status(dir: &Path) -> Result<Status, String> {
    let revision = state::committed(dir).map_err(err)?;
    let token = if revision.project.is_empty() { None } else { Some(review_token(dir)?) };
    let all = lc::baselines(dir).map_err(err)?;
    let packages = lc::packages(dir).map_err(err)?;
    if let Some(reviewed) = &token {
        check_review(dir, reviewed)?;
        if reviewed.revision != revision {
            return Err("the engineering state changed: refresh it".into());
        }
    }
    let open = packages.iter().find(|p| p.status.is_open());
    let as_built = all.iter().rev().find(|(b, _)| b.kind == BaselineKind::AsBuilt);
    Ok(Status {
        revision: revision.to_string(),
        workflow: token.map(|r| r.workflow).unwrap_or_default(),
        baselines: all.iter().map(|(b, r)| BaselineRow::of(b, r)).collect(),
        packages: packages.iter().map(PackageRow::of).collect(),
        open: open.map(PackageRow::of),
        as_built: as_built.map(|(b, r)| BaselineRow::of(b, r)),
        awaiting_installation: awaiting(&all, &packages).iter().map(|(b, r)| BaselineRow::of(b, r)).collect(),
        package_required: as_built.is_some(),
        approval_valid: open
            .and_then(|p| p.approval.as_ref())
            .is_some_and(|a| p_status(open) == Some(PackageStatus::Approved) && a.revision == revision),
    })
}

fn p_status(p: Option<&Package>) -> Option<PackageStatus> {
    p.map(|p| p.status)
}

/// What to create a baseline with.
#[derive(Clone, Debug, Default)]
pub struct BaselineOptions {
    pub name: String,
    pub note: String,
    pub index: Option<String>,
    /// Store the issued documents (reports and drawings) with it.
    pub issue: bool,
}

/// A draft baseline of the committed working project (D26): complete content, transactional.
pub fn create_baseline(dir: &Path, actor: &Actor, opts: &BaselineOptions) -> Result<(Baseline, BaselineRef), String> {
    allowed(actor, "create a baseline", true)?;
    let _lock = locked(dir)?;
    let (revision, files) = lc::committed_engineering(dir).map_err(err)?;
    let project = ecad_project::load(dir).map_err(err)?;
    let issued = if opts.issue { report::issue_documents(&project)? } else { Vec::new() };
    let b = lc::stage_baseline(
        dir,
        NewBaseline {
            id: change::new_id(),
            name: if opts.name.is_empty() { "Draft".into() } else { opts.name.clone() },
            kind: BaselineKind::Draft,
            index: opts.index.clone(),
            by: actor.label(),
            note: opts.note.clone(),
            source: revision.clone(),
            files: &files,
            project: &project,
            issued,
            package: None,
            installed_from: None,
            deviations: None,
            approval: None,
        },
    )
    .map_err(err)?;
    let r = record(actor, RecordKind::Baseline, &format!("Baseline {}", b.label()), "created", &revision);
    lc::commit_records(dir, Some(&revision), vec![b.file().map_err(err)?, r.file()]).map_err(err)?;
    let (b, reference) = lc::read_baseline(dir, &b.id).map_err(err)?;
    Ok((b, reference))
}

/// The baseline the committed working project holds exactly: a pending release, or the latest
/// as-built. `None` when it matches none.
fn holding(dir: &Path, revision: &Revision) -> Result<Option<(Baseline, BaselineRef)>, String> {
    let all = lc::baselines(dir).map_err(err)?;
    let packages = lc::packages(dir).map_err(err)?;
    let mut candidates = awaiting(&all, &packages);
    if let Some(latest) = all.iter().rev().find(|(b, _)| b.kind == BaselineKind::AsBuilt) {
        candidates.push(latest.clone());
    }
    candidates.sort_by_key(|(b, _)| std::cmp::Reverse(b.sequence));
    Ok(candidates.into_iter().find(|(b, _)| b.content == revision.content))
}

/// Open the one modification package (D36, D40): title and reason; nothing else changes.
pub fn open_package(dir: &Path, actor: &Actor, title: &str, reason: &str) -> Result<Package, String> {
    allowed(actor, "open a modification package", true)?;
    if title.trim().is_empty() {
        return Err("a package needs a title".into());
    }
    let _lock = locked(dir)?;
    let revision = state::committed(dir).map_err(err)?;
    let Some((_, as_built)) = lc::latest_as_built(dir).map_err(err)? else {
        return Err("no as-built baseline yet: until the machine is confirmed built, the project is worked on directly and released as a whole".into());
    };
    if let Some(open) = lc::open_package(dir).map_err(err)? {
        return Err(format!("{} is already open; only one modification package is open at a time (D36)", open.label()));
    }
    let base = match holding(dir, &revision)? {
        Some((_, r)) => r,
        None => as_built.clone(),
    };
    let mut p = Package {
        format: 1,
        id: change::new_id(),
        sequence: lc::next_sequence(dir, lc::MODIFICATIONS).map_err(err)?,
        title: title.trim().to_owned(),
        reason: reason.trim().to_owned(),
        opened: change::now(),
        opened_by: actor.label(),
        base: base.clone(),
        as_built,
        status: PackageStatus::Proposed,
        approval: None,
        release: None,
        installation: None,
        snapshot: None,
        events: Vec::new(),
    };
    p.event(&actor.label(), "opened", format!("from {base}"));
    let r = record(actor, RecordKind::Package, &format!("Package opened: {}", p.title), "opened", &revision);
    lc::commit_records(dir, Some(&revision), vec![p.file().map_err(err)?, r.file()]).map_err(err)?;
    Ok(p)
}

/// A baseline, checked complete, as a project.
pub fn load_baseline(dir: &Path, which: &BaselineRef) -> Result<(Baseline, Project), String> {
    let (b, r) = lc::read_baseline(dir, &which.id).map_err(err)?;
    if r.hash != which.hash {
        return Err(format!("{} is not the baseline reviewed: its record differs", b.label()));
    }
    let p = lc::load_baseline(dir, &b).map_err(err)?;
    Ok((b, p))
}

/// The working project as committed.
fn working(dir: &Path) -> Result<Project, String> {
    ecad_project::load_read_only(dir).map_err(err)
}

/// Issued documents of a baseline, as issued (for reissue detection).
fn issued_of(dir: &Path, b: &Baseline) -> Vec<(String, String, Vec<u8>)> {
    b.issued
        .iter()
        .filter_map(|d| lc::issued_document(dir, b, &d.name).ok().map(|bytes| (d.name.clone(), d.kind.clone(), bytes)))
        .collect()
}

/// What `to` is compared with.
pub enum Target<'a> {
    Working,
    Baseline(&'a str),
}

/// `ecad change-report --since <baseline>`: a baseline compared with the working project or
/// another baseline, with pending installation against the latest as-built and the
/// documents issued with `since` that need reissuing.
pub fn change_report_since(
    dir: &Path,
    since: &str,
    to: Target<'_>,
    progress: &dyn Progress,
) -> Result<ChangeReport, String> {
    let (from_b, from_r) = lc::find_baseline(dir, since).map_err(err)?;
    let (_, before) = load_baseline(dir, &from_r)?;
    let (after, to_label) = match to {
        Target::Working => (working(dir)?, format!("working project {}", state::committed(dir).map_err(err)?)),
        Target::Baseline(w) => {
            let (b, r) = lc::find_baseline(dir, w).map_err(err)?;
            (load_baseline(dir, &r)?.1, b.label())
        }
    };
    let built = match lc::latest_as_built(dir).map_err(err)? {
        Some((_, r)) => Some(load_baseline(dir, &r)?.1),
        None => None,
    };
    let sources =
        Sources { from: from_b.label(), to: to_label, as_built: built.as_ref(), issued: issued_of(dir, &from_b) };
    report::change_report(&before, &after, &sources, progress)
}

/// The open package compared with its base (what a person reviews before approving).
pub fn package_report(dir: &Path, progress: &dyn Progress) -> Result<(Package, ChangeReport), String> {
    let p = lc::open_package(dir).map_err(err)?.ok_or("no modification package is open")?;
    let (base_b, before) = load_baseline(dir, &p.base)?;
    let after = working(dir)?;
    let built = Some(load_baseline(dir, &p.as_built)?.1);
    let latest = match lc::latest_as_built(dir).map_err(err)? {
        Some((_, r)) if r != p.as_built => Some(load_baseline(dir, &r)?.1),
        _ => built,
    };
    let sources = Sources {
        from: base_b.label(),
        to: format!("package {} (working {})", p.title, state::committed(dir).map_err(err)?),
        as_built: latest.as_ref(),
        issued: issued_of(dir, &base_b),
    };
    let r = report::change_report(&before, &after, &sources, progress)?;
    Ok((p, r))
}

/// Approve the open package (12.7): a person, at the exact revision and comparison reviewed.
/// Any later engineering change returns it to proposed.
pub fn approve_package(dir: &Path, actor: &Actor, reviewed: &ReviewToken, impact: &str) -> Result<Package, String> {
    allowed(actor, "approve a modification package", false)?;
    let _lock = locked(dir)?;
    let revision = state::committed(dir).map_err(err)?;
    check_review(dir, reviewed)?;
    let (mut p, report) = package_report(dir, &Quiet)?;
    if p.status != PackageStatus::Proposed {
        return Err(format!("{} is not waiting for approval", p.label()));
    }
    if report.impact.digest != impact {
        return Err("the comparison differs from the one reviewed: review it again".into());
    }
    if report.is_empty() {
        return Err(format!("{} changes nothing yet", p.label()));
    }
    p.status = PackageStatus::Approved;
    p.approval = Some(PackageApproval {
        by: actor.label(),
        at: change::now(),
        revision: revision.clone(),
        impact: impact.to_owned(),
    });
    p.event(&actor.label(), "approved", format!("at {revision}"));
    let mut r = record(actor, RecordKind::Package, &format!("Package approved: {}", p.title), "approved", &revision);
    r.impact = Some(report.impact.clone());
    lc::commit_records(dir, Some(&revision), vec![p.file().map_err(err)?, r.file()]).map_err(err)?;
    Ok(p)
}

/// Release (12.4, 12.7): with an open package, it needs a valid approval at the exact current
/// revision and makes a Revision baseline; without one and before any as-built, it is the
/// first release (a Released baseline). Either way the shared release gate must pass, and the
/// issued documents are stored with it. Release never marks anything installed.
pub fn release(
    dir: &Path,
    actor: &Actor,
    reviewed: &ReviewToken,
    opts: &BaselineOptions,
) -> Result<(Baseline, BaselineRef), String> {
    allowed(actor, "release", false)?;
    let _lock = locked(dir)?;
    let (revision, files) = lc::committed_engineering(dir).map_err(err)?;
    check_review(dir, reviewed)?;
    let project = working(dir)?;
    let open = lc::open_package(dir).map_err(err)?;
    let as_built = lc::latest_as_built(dir).map_err(err)?;
    let (kind, package) = match (&open, &as_built) {
        (Some(p), _) => {
            let (_, report) = package_report(dir, &Quiet)?;
            let valid = p.status == PackageStatus::Approved
                && p.approval.as_ref().is_some_and(|a| a.revision == revision && a.impact == report.impact.digest);
            if !valid {
                return Err(format!(
                    "{} needs a valid approval at the current revision {revision} before release",
                    p.label()
                ));
            }
            (BaselineKind::Revision, Some(p.clone()))
        }
        (None, None) => (BaselineKind::Released, None),
        (None, Some(_)) => {
            return Err(
                "an as-built baseline exists: a release is a modification package's; open, approve and release one"
                    .into(),
            );
        }
    };
    // The shared release gate (AI0): the same policy as `ecad check --release` and the app.
    let gate = crate::documents::release(&project, Some(dir));
    if !gate.releasable() {
        return Err(format!("release refused by the release gate: {}", gate.summary()));
    }
    let issued = report::issue_documents(&project)?;
    let b = lc::stage_baseline(
        dir,
        NewBaseline {
            id: change::new_id(),
            name: if opts.name.is_empty() {
                package.as_ref().map(|p| p.title.clone()).unwrap_or_else(|| "Release".into())
            } else {
                opts.name.clone()
            },
            kind,
            index: opts.index.clone(),
            by: actor.label(),
            note: opts.note.clone(),
            source: revision.clone(),
            files: &files,
            project: &project,
            issued,
            package: package.as_ref().map(|p| p.id.clone()),
            installed_from: None,
            deviations: None,
            approval: package.as_ref().and_then(|p| p.approval.clone()),
        },
    )
    .map_err(err)?;
    let (path, bytes) = b.file().map_err(err)?;
    let reference = BaselineRef { id: b.id.clone(), hash: state::sha256(&bytes) };
    let mut workflow = vec![(path, bytes)];
    if let Some(mut p) = package {
        p.status = PackageStatus::Released;
        p.release = Some(reference.clone());
        p.event(&actor.label(), "released", format!("as {reference}; not installed until a person confirms it"));
        workflow.push(p.file().map_err(err)?);
    }
    let r = record(actor, RecordKind::Baseline, &format!("Released {}", b.label()), "released", &revision);
    workflow.push(r.file());
    lc::commit_records(dir, Some(&revision), workflow).map_err(err)?;
    Ok((b, reference))
}

/// Commissioning deviations, as reviewed: operations lowered against the released content.
#[derive(Clone, Debug)]
pub struct DeviationSet {
    pub change_set: change::ChangeSet,
    pub lines: Vec<String>,
}

impl DeviationSet {
    pub fn hash(&self) -> String {
        self.change_set.hash()
    }
}

/// Prepare commissioning deviations against a released baseline, for a person to review.
pub fn prepare_deviations(
    dir: &Path,
    actor: &Actor,
    released: &BaselineRef,
    ops: Vec<OpCall>,
) -> Result<DeviationSet, String> {
    let (b, project) = load_baseline(dir, released)?;
    let base = Revision { project: String::new(), generation: 0, content: b.content.clone() };
    let lines: Vec<String> = ops.iter().map(|o| format!("{} {}", o.op, o.args)).collect();
    let cs = change::prepare(&project, base, actor.clone(), "Commissioning deviations", &b.label(), ops)?;
    Ok(DeviationSet { change_set: cs, lines })
}

/// What confirming installation did.
#[derive(Clone, Debug)]
pub struct Installed {
    pub as_built: Baseline,
    pub reference: BaselineRef,
    /// Deviations that couldn't be applied to the working project (a later revision being
    /// edited changed the same items): to reconcile in the open package.
    pub unreconciled: Option<String>,
}

/// Confirm installation (D40): a person names the exact released baseline (id and record
/// hash) and the commissioning deviations they reviewed. The new as-built baseline is that
/// released content plus those deviations, never the working project. A later revision being
/// edited keeps its pending changes; the deviations are applied to the working project too
/// when they apply, otherwise reported for reconciliation. One transaction.
pub fn confirm_installation(
    dir: &Path,
    actor: &Actor,
    released: &BaselineRef,
    deviations: Option<&DeviationSet>,
    reviewed: &ReviewToken,
    name: &str,
) -> Result<Installed, String> {
    allowed(actor, "confirm physical installation", false)?;
    let _lock = locked(dir)?;
    let revision = state::committed(dir).map_err(err)?;
    check_review(dir, reviewed)?;
    let all = lc::baselines(dir).map_err(err)?;
    let packages = lc::packages(dir).map_err(err)?;
    let (rb, rref) =
        all.iter().find(|(b, _)| b.id == released.id).cloned().ok_or_else(|| format!("no baseline {}", released.id))?;
    if rref.hash != released.hash {
        return Err(format!("{} is not the released baseline reviewed: its record differs", rb.label()));
    }
    if !rb.kind.is_release() {
        return Err(format!("{} is not a release: only a released baseline is installed", rb.label()));
    }
    if !awaiting(&all, &packages).iter().any(|(b, _)| b.id == rb.id) {
        return Err(format!("{} is not awaiting installation (already installed, superseded or reopened)", rb.label()));
    }
    let (_, released_project) = load_baseline(dir, &rref)?;
    let mut built = released_project.clone();
    let mut dev_record = None;
    if let Some(d) = deviations {
        // The deviations must be exactly those reviewed, lowered against this release.
        let base = Revision { project: String::new(), generation: 0, content: rb.content.clone() };
        if d.change_set.base != base {
            return Err("the deviations were prepared against another baseline".into());
        }
        let again = change::prepare(
            &built,
            base,
            d.change_set.actor.clone(),
            &d.change_set.title,
            &d.change_set.rationale,
            d.change_set.operations.clone(),
        )?;
        if again.commands != d.change_set.commands {
            return Err("the deviations no longer lower to what was reviewed: review them again".into());
        }
        built
            .apply(ecad_model::Command::Batch(d.change_set.commands.clone()))
            .map_err(|e| format!("a deviation doesn't apply to the release: {e}"))?;
        dev_record = Some(Deviations { hash: d.hash(), lines: d.lines.clone() });
    }
    let files = lc::render_for(&built, dir).map_err(err)?;
    let installed_package = rb.package.as_ref().and_then(|id| packages.iter().find(|p| p.id == *id).cloned());
    let b = lc::stage_baseline(
        dir,
        NewBaseline {
            id: change::new_id(),
            name: if name.is_empty() { format!("As built: {}", rb.name) } else { name.to_owned() },
            kind: BaselineKind::AsBuilt,
            index: rb.index.clone(),
            by: actor.label(),
            note: format!("installation of {} confirmed", rb.label()),
            source: revision.clone(),
            files: &files,
            project: &built,
            issued: Vec::new(),
            package: rb.package.clone(),
            installed_from: Some(rref.clone()),
            deviations: dev_record.clone(),
            approval: None,
        },
    )
    .map_err(err)?;
    let (path, bytes) = b.file().map_err(err)?;
    let reference = BaselineRef { id: b.id.clone(), hash: state::sha256(&bytes) };
    let mut workflow = vec![(path, bytes)];
    if let Some(d) = deviations {
        workflow.push((
            change::proposal_path(&d.change_set.id),
            serde_json::to_vec_pretty(&d.change_set).unwrap_or_default(),
        ));
    }
    if let Some(mut p) = installed_package {
        p.status = PackageStatus::Installed;
        p.installation = Some(Installation {
            by: actor.label(),
            at: change::now(),
            released: rref.clone(),
            as_built: reference.clone(),
            deviations: dev_record.clone(),
        });
        p.event(&actor.label(), "installed", format!("{rref} confirmed installed as {reference}"));
        workflow.push(p.file().map_err(err)?);
    }
    // The working project: deviations applied too when they apply; a later revision's
    // pending changes are kept, and its package rebased onto the new as-built.
    let mut work = working(dir)?;
    let mut unreconciled = None;
    let mut work_changed = false;
    if deviations.is_some() {
        match merge3(&released_project, &work, &built) {
            Ok((merged, conflicts)) if conflicts.is_empty() => {
                work_changed = merged != work;
                work = merged;
            }
            Ok((_, conflicts)) => {
                unreconciled = Some(format!(
                    "commissioning conflicts: {}; working project unchanged; reconcile deviations with pending work",
                    conflicts.join("; ")
                ));
            }
            Err(e) => {
                unreconciled = Some(format!("commissioning reconciliation failed: {e}; reconcile pending work"));
            }
        }
    }
    if let Some(mut open) = lc::open_package(dir).map_err(err)? {
        let rebase = open.base == rref;
        open.as_built = reference.clone();
        if open.status == PackageStatus::Approved {
            open.status = PackageStatus::Proposed;
            open.approval = None;
            open.event("system", "approval invalidated", "installation changed the as-built comparison");
        }
        if rebase {
            open.base = reference.clone();
        }
        let detail = match (&unreconciled, rebase) {
            (Some(u), _) => format!("as-built is now {reference}; pending changes kept; {u}"),
            (None, true) => {
                format!("rebased onto as-built {reference}; its pending changes are kept and not installed")
            }
            (None, false) => format!("as-built is now {reference}; pending changes kept"),
        };
        open.event(&actor.label(), "as-built advanced", detail);
        workflow.push(open.file().map_err(err)?);
    }
    let mut r = record(
        actor,
        RecordKind::Installation,
        &format!("Installation confirmed: {}", rb.label()),
        "installed",
        &revision,
    );
    r.steps = dev_record.as_ref().map(|d| d.lines.clone()).unwrap_or_default();
    if let Some(u) = &unreconciled {
        r.steps.push(u.clone());
    }
    workflow.push(r.file());
    if work_changed {
        lc::commit_transition(dir, &revision, &work, workflow).map_err(err)?;
    } else {
        lc::commit_records(dir, Some(&revision), workflow).map_err(err)?;
    }
    Ok(Installed { as_built: b, reference, unreconciled })
}

/// Cancel the open package (D36): an explicit global operation. The working project returns
/// to the package's base baseline; the package is kept, cancelled, with a snapshot of its
/// working state for reopening.
pub fn cancel_package(dir: &Path, actor: &Actor, reviewed: &ReviewToken) -> Result<Package, String> {
    allowed(actor, "cancel a modification package", false)?;
    let _lock = locked(dir)?;
    let (revision, files) = lc::committed_engineering(dir).map_err(err)?;
    check_review(dir, reviewed)?;
    let mut p = lc::open_package(dir).map_err(err)?.ok_or("no modification package is open")?;
    let (_, base) = load_baseline(dir, &p.base)?;
    let current = working(dir)?;
    let snap = lc::stage_baseline(
        dir,
        NewBaseline {
            id: change::new_id(),
            name: format!("Package snapshot: {}", p.title),
            kind: BaselineKind::Package,
            index: None,
            by: actor.label(),
            note: "the package's working state when it was cancelled".into(),
            source: revision.clone(),
            files: &files,
            project: &current,
            issued: Vec::new(),
            package: Some(p.id.clone()),
            installed_from: None,
            deviations: None,
            approval: None,
        },
    )
    .map_err(err)?;
    let (path, bytes) = snap.file().map_err(err)?;
    let snapshot = BaselineRef { id: snap.id.clone(), hash: state::sha256(&bytes) };
    p.status = PackageStatus::Cancelled;
    p.approval = None;
    p.snapshot = Some(snapshot.clone());
    p.event(&actor.label(), "cancelled", format!("working project returned to {}; changes kept in {snapshot}", p.base));
    let r = record(actor, RecordKind::Package, &format!("Package cancelled: {}", p.title), "cancelled", &revision);
    let workflow = vec![(path, bytes), p.file().map_err(err)?, r.file()];
    lc::commit_transition(dir, &revision, &base, workflow).map_err(err)?;
    Ok(p)
}

/// What reopening a package would do.
#[derive(Clone, Debug)]
pub struct ReopenPlan {
    pub package: Package,
    /// The working project after reopening.
    pub result: Project,
    /// Changes since that conflict with the package's: reopening is refused while any remain.
    pub conflicts: Vec<String>,
    /// What reapplying changes in the working project.
    pub report: ChangeReport,
}

/// Preview reopening `id`: a cancelled package's changes reapplied three-way onto the current
/// working project (from its base to its snapshot), or a released one simply reopened.
pub fn preview_reopen(dir: &Path, id: &str) -> Result<ReopenPlan, String> {
    let p = lc::read_package(dir, id).map_err(err)?;
    let current = working(dir)?;
    let (result, conflicts) = match p.status {
        PackageStatus::Cancelled => {
            let snap = p.snapshot.clone().ok_or("the cancelled package has no snapshot")?;
            let (_, base) = load_baseline(dir, &p.base)?;
            let (_, theirs) = load_baseline(dir, &snap)?;
            merge3(&base, &current, &theirs)?
        }
        PackageStatus::Released => {
            let reference = p.release.as_ref().ok_or("the released package has no release")?;
            let all = lc::baselines(dir).map_err(err)?;
            let packages = lc::packages(dir).map_err(err)?;
            let pending = awaiting(&all, &packages);
            let (released, _) =
                pending.iter().find(|(_, r)| r == reference).ok_or("the release no longer awaits installation")?;
            if pending.iter().any(|(b, _)| b.sequence > released.sequence) {
                return Err("a newer release awaits installation; reopen it before withdrawing its predecessor".into());
            }
            (current.clone(), Vec::new())
        }
        other => return Err(format!("{} can't be reopened: it is {}", p.label(), other.label())),
    };
    let sources = Sources { from: "working project".into(), to: format!("reopened {}", p.title), ..Default::default() };
    let report = report::change_report(&current, &result, &sources, &Quiet)?;
    Ok(ReopenPlan { package: p, result, conflicts, report })
}

/// Reopen a cancelled package (its changes reapplied as one change, refused on any conflict)
/// or a released one not installed yet (back to proposed; its release no longer awaits
/// installation). Only when no other package is open.
pub fn reopen_package(dir: &Path, actor: &Actor, id: &str, reviewed: &ReviewToken) -> Result<Package, String> {
    allowed(actor, "reopen a modification package", false)?;
    let _lock = locked(dir)?;
    let revision = state::committed(dir).map_err(err)?;
    check_review(dir, reviewed)?;
    if let Some(open) = lc::open_package(dir).map_err(err)? {
        return Err(format!("{} is open; only one modification package is open at a time (D36)", open.label()));
    }
    let plan = preview_reopen(dir, id)?;
    if !plan.conflicts.is_empty() {
        return Err(format!("reopening conflicts with changes made since: {}", plan.conflicts.join("; ")));
    }
    let mut p = plan.package;
    let was = p.status;
    let base = match holding(dir, &revision)? {
        Some((_, r)) => r,
        None => lc::latest_as_built(dir).map_err(err)?.map(|(_, r)| r).ok_or("no as-built baseline")?,
    };
    if let Some((_, as_built)) = lc::latest_as_built(dir).map_err(err)? {
        p.as_built = as_built;
    }
    p.status = PackageStatus::Proposed;
    p.approval = None;
    let r = record(actor, RecordKind::Package, &format!("Package reopened: {}", p.title), "reopened", &revision);
    if was == PackageStatus::Released {
        if let Some((built, reference)) = lc::latest_as_built(dir).map_err(err)?
            && built.installed_from.as_ref() == Some(&p.base)
        {
            p.base = reference;
        }
        let release = p.release.take().map(|r| r.to_string()).unwrap_or_default();
        p.event(
            &actor.label(),
            "reopened",
            format!("release {release} withdrawn before installation; back to proposed"),
        );
        lc::commit_records(dir, Some(&revision), vec![p.file().map_err(err)?, r.file()]).map_err(err)?;
    } else {
        p.base = base.clone();
        p.event(&actor.label(), "reopened", format!("changes reapplied onto {base}"));
        lc::commit_transition(dir, &revision, &plan.result, vec![p.file().map_err(err)?, r.file()]).map_err(err)?;
    }
    Ok(p)
}

/// Restore a baseline's content as the working project (an explicit global operation): with
/// an as-built, inside the open package.
pub fn restore_baseline(
    dir: &Path,
    actor: &Actor,
    which: &BaselineRef,
    reviewed: &ReviewToken,
) -> Result<Revision, String> {
    allowed(actor, "restore a baseline", false)?;
    let _lock = locked(dir)?;
    let revision = state::committed(dir).map_err(err)?;
    check_review(dir, reviewed)?;
    let (b, project) = load_baseline(dir, which)?;
    let mut workflow = Vec::new();
    if lc::latest_as_built(dir).map_err(err)?.is_some() {
        let mut open = lc::open_package(dir)
            .map_err(err)?
            .ok_or_else(|| ProjectError::PackageRequired(dir.to_owned()).to_string())?;
        if open.status == PackageStatus::Approved {
            open.status = PackageStatus::Proposed;
            open.approval = None;
            open.event(&actor.label(), "approval invalidated", format!("{} restored", b.label()));
        }
        open.event(&actor.label(), "baseline restored", b.label());
        workflow.push(open.file().map_err(err)?);
    }
    let r = record(actor, RecordKind::Baseline, &format!("Restored {}", b.label()), "restored", &revision);
    workflow.push(r.file());
    lc::commit_transition(dir, &revision, &project, workflow).map_err(err)
}

/// Three-way merge of whole projects by stable id: changes from `base` to `theirs` applied to
/// `ours` where `ours` left them as in `base`; where both changed the same entity differently,
/// a conflict. The result is validated by the project loader.
pub fn merge3(base: &Project, ours: &Project, theirs: &Project) -> Result<(Project, Vec<String>), String> {
    let (b, o, t) = (to_value(base)?, to_value(ours)?, to_value(theirs)?);
    let mut conflicts = Vec::new();
    let merged = merge_value(&b, &o, &t, "", &mut conflicts);
    let names = |path: &str| describe(ours, theirs, path);
    let mut conflicts: Vec<String> = conflicts.iter().map(|p| names(p)).collect();
    let mut project: Project =
        serde_json::from_value(merged).map_err(|e| format!("the merged project isn't valid: {e}"))?;
    // Not serialized: underlays by page, objects by hash (immutable, so the union).
    project.underlays = ours.underlays.clone();
    let pages: std::collections::BTreeSet<_> =
        base.underlays.keys().chain(ours.underlays.keys()).chain(theirs.underlays.keys()).copied().collect();
    for page in pages {
        let (b, o, t) = (base.underlays.get(&page), ours.underlays.get(&page), theirs.underlays.get(&page));
        if t == b || o == t {
            continue;
        }
        if o != b {
            conflicts.push(format!("underlay {page:?} changed both ways"));
        } else if let Some(u) = t {
            project.underlays.insert(page, u.clone());
        } else {
            project.underlays.remove(&page);
        }
    }
    project.objects = ours.objects.clone();
    project.objects.extend(theirs.objects.iter().map(|(k, v)| (k.clone(), v.clone())));
    if !conflicts.is_empty() {
        return Ok((ours.clone(), conflicts));
    }
    // Validate through the loader: a merge must be a project the program would load.
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    ecad_project::save(&project, tmp.path()).map_err(|e| format!("the merged project can't be saved: {e}"))?;
    let mut loaded = ecad_project::load(tmp.path()).map_err(|e| format!("the merged project doesn't load: {e}"))?;
    loaded.objects = project.objects.clone();
    loaded.underlays = project.underlays.clone();
    Ok((loaded, Vec::new()))
}

fn to_value(p: &Project) -> Result<Value, String> {
    let mut value = serde_json::to_value(p).map_err(|e| e.to_string())?;
    // Keep the merge roots present even when a snapshot predates M11 or has no requirements.
    // Independent additions can then merge by id instead of conflicting on a missing object.
    value["requirements"] = serde_json::json!({
        "items": p.requirements.items,
        "device_links": p.requirements.device_links,
        "plc_reservations": p.requirements.plc_reservations,
    });
    value["template_instances"] = serde_json::to_value(&p.template_instances).map_err(|e| e.to_string())?;
    value["module_instances"] = serde_json::to_value(&p.module_instances).map_err(|e| e.to_string())?;
    value["annotations"] = serde_json::to_value(&p.annotations).map_err(|e| e.to_string())?;
    value["cad"] = serde_json::to_value(&p.cad).map_err(|e| e.to_string())?;
    value["device_schematics"] = serde_json::to_value(&p.device_schematics).map_err(|e| e.to_string())?;
    Ok(value)
}

fn merge_value(b: &Value, o: &Value, t: &Value, path: &str, conflicts: &mut Vec<String>) -> Value {
    if t == b || o == t {
        return o.clone();
    }
    if o == b {
        return t.clone();
    }
    match (b, o, t) {
        (Value::Object(bm), Value::Object(om), Value::Object(tm)) => {
            let mut out = serde_json::Map::new();
            let keys: std::collections::BTreeSet<&String> = bm.keys().chain(om.keys()).chain(tm.keys()).collect();
            let null = Value::Null;
            for k in keys {
                let (bv, ov, tv) = (bm.get(k).unwrap_or(&null), om.get(k).unwrap_or(&null), tm.get(k).unwrap_or(&null));
                let v = merge_value(bv, ov, tv, &format!("{path}/{k}"), conflicts);
                if !v.is_null() || (om.contains_key(k) && ov.is_null()) {
                    out.insert(k.clone(), v);
                }
            }
            Value::Object(out)
        }
        _ => {
            conflicts.push(path.to_owned());
            o.clone()
        }
    }
}

/// A conflict's JSON path, named by what it is about (a device's tag, a wire's number).
fn describe(ours: &Project, theirs: &Project, path: &str) -> String {
    let mut seg = path.trim_start_matches('/').split('/');
    let (collection, id) = (seg.next().unwrap_or_default(), seg.next().unwrap_or_default());
    let field: Vec<&str> = seg.collect();
    let uuid = uuid::Uuid::parse_str(id).ok();
    let name = match (collection, uuid) {
        ("devices", Some(u)) => ours
            .devices
            .get(&ecad_model::DeviceId(u))
            .or_else(|| theirs.devices.get(&ecad_model::DeviceId(u)))
            .map(|d| format!("device {}", d.tag)),
        ("connections", Some(u)) | ("undrawn", Some(u)) => {
            Some(format!("wire {}", u.to_string().get(..8).unwrap_or("")))
        }
        _ => None,
    };
    match name {
        Some(n) if field.is_empty() => format!("{n} changed both ways"),
        Some(n) => format!("{n}: {} changed both ways", field.join(".")),
        None => format!("{} changed both ways", path.trim_start_matches('/')),
    }
}
