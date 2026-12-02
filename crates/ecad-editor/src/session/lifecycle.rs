//! The app's engineering states panel (S1f): baselines, the modification package, approval,
//! release, installation, cancel and reopen, change reports, archive and restore.
//!
//! Every action is the person's, through [`crate::lifecycle`] and [`crate::archive`] with
//! [`Actor::person`]: the same operations the CLI and MCP reach through the registry. Actions
//! that bind to the reviewed state (approve, release, confirm installation, cancel, reopen)
//! are two steps: a review that shows what will be bound (the revision, the comparison, the
//! released baseline and its deviations, the conflicts), then the confirmation. Once an
//! as-built baseline exists and no package is open, the editor's engineering edits are closed
//! (D40): an attempted edit says so, and opening a package (title and reason, one step) opens
//! them; viewing, selecting, zooming, exporting and checking never need it.

use super::{Session, load_editor_checked};
use crate::change::Actor;
use crate::lifecycle::{self, BaselineOptions, DeviationSet, ReviewToken, Target};
use crate::report::ChangeReport;
use ecad_project::lifecycle::{self as lc, BaselineRef};
use ecad_project::state::{self, Quiet};
use serde::{Deserialize, Serialize};

/// What the panel shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LifecycleInfo {
    /// Baselines, packages and the open package, as `lifecycle_status` reports them (JSON).
    pub status: serde_json::Value,
    /// Engineering edits are closed until a package is opened: the reason.
    pub needs_package: Option<String>,
    /// A review waiting for its confirmation: what will be bound, and the comparison.
    pub review: Option<LifecycleReview>,
    /// The last change report, as text.
    pub report: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LifecycleReview {
    /// `approve`, `release`, `install`, `cancel` or `reopen`.
    pub action: String,
    pub title: String,
    /// The revision it binds to.
    pub revision: String,
    /// Lines to read before confirming (the comparison, the deviations, the conflicts).
    pub lines: Vec<String>,
    /// It can't be confirmed (conflicts, nothing to approve).
    pub blocked: bool,
}

/// A review waiting for confirmation.
#[derive(Clone, Debug)]
pub(super) enum Pending {
    Approve { revision: ReviewToken, impact: String },
    Release { revision: ReviewToken, name: String },
    Install { revision: ReviewToken, released: BaselineRef, deviations: Option<Box<DeviationSet>>, name: String },
    Cancel { revision: ReviewToken },
    Reopen { revision: ReviewToken, package: String },
}

#[derive(Debug, Default)]
pub(super) struct State {
    pub(super) status: Option<lifecycle::Status>,
    pub(super) pending: Option<Pending>,
    pub(super) review: Option<LifecycleReview>,
    pub(super) report: Option<String>,
    review_editor_revision: Option<u64>,
}

fn report_lines(r: &ChangeReport) -> Vec<String> {
    r.text().lines().map(str::to_owned).collect()
}

impl Session {
    /// Read the folder's states again, and close or open engineering edits (D40).
    pub(super) fn refresh_lifecycle(&mut self) {
        match lifecycle::status(&self.dir) {
            Ok(s) => {
                let closed = s.package_required && s.open.is_none();
                self.project_editor_mut().set_locked(closed.then(|| {
                    "An as-built baseline exists: engineering changes belong to a modification package. Open one (title and reason) in Engineering states, then make the change".to_owned()
                }));
                self.lifecycle.status = Some(s);
            }
            Err(e) => {
                self.lifecycle.status = None;
                self.project_editor_mut()
                    .set_locked(Some("Engineering states cannot be read; resolve the error before editing".into()));
                self.message = Some(format!("Engineering states can't be read: {e}"));
            }
        }
    }

    fn saved_first(&mut self) -> bool {
        if self.editor.is_dirty() {
            self.message = Some("Save first: engineering states are taken from the saved project".into());
            return false;
        }
        true
    }

    fn lifecycle_review_token(&mut self) -> Option<ReviewToken> {
        self.lifecycle.pending = None;
        self.lifecycle.review = None;
        self.lifecycle.review_editor_revision = None;
        match lifecycle::review_token(&self.dir) {
            Ok(token) if token.revision == self.committed => {
                self.lifecycle.review_editor_revision = Some(self.editor.revision());
                Some(token)
            }
            Ok(_) => {
                self.message = Some("The committed project changed: reopen it before review".into());
                None
            }
            Err(e) => {
                self.message = Some(e);
                None
            }
        }
    }

    /// Reload the project after a transition that changed the working content.
    fn reload_after_transition(&mut self) {
        match load_editor_checked(&self.dir) {
            Ok((editor, seen)) => {
                let message = self.message.take();
                let dir = self.dir.clone();
                self.replace(editor, dir, seen);
                self.message = message;
            }
            Err(e) => self.message = Some(format!("Reopen the project: {e}")),
        }
    }

    fn lifecycle_done(&mut self, r: Result<String, String>) {
        self.lifecycle.pending = None;
        self.lifecycle.review = None;
        self.message = Some(match r {
            Ok(m) => m,
            Err(e) => format!("Not done: {e}"),
        });
        self.committed = state::committed(&self.dir).unwrap_or_else(|_| self.committed.clone());
        self.refresh_lifecycle();
    }

    pub(super) fn open_package(&mut self, title: &str, reason: &str) {
        let r = lifecycle::open_package(&self.dir, &Actor::person(), title, reason)
            .map(|p| format!("Package opened: {}. Engineering changes go into it", p.title));
        self.lifecycle_done(r);
    }

    pub(super) fn create_baseline(&mut self, name: &str, issue: bool) {
        if !self.saved_first() {
            return;
        }
        let opts = BaselineOptions { name: name.to_owned(), issue, ..Default::default() };
        let r = lifecycle::create_baseline(&self.dir, &Actor::person(), &opts)
            .map(|(b, _)| format!("Baseline created: {}", b.label()));
        self.lifecycle_done(r);
    }

    pub(super) fn review_package(&mut self) {
        if !self.saved_first() {
            return;
        }
        let Some(revision) = self.lifecycle_review_token() else {
            return;
        };
        match lifecycle::package_report(&self.dir, &Quiet) {
            Ok((p, r)) => {
                let blocked = r.is_empty() || p.status != lc::PackageStatus::Proposed;
                self.lifecycle.review = Some(LifecycleReview {
                    action: "approve".into(),
                    title: format!("Approve {}", p.title),
                    revision: revision.revision.to_string(),
                    lines: report_lines(&r),
                    blocked,
                });
                self.lifecycle.pending = Some(Pending::Approve { revision, impact: r.impact.digest });
            }
            Err(e) => self.message = Some(e),
        }
    }

    pub(super) fn review_release(&mut self, name: &str) {
        if !self.saved_first() {
            return;
        }
        let Some(revision) = self.lifecycle_review_token() else {
            return;
        };
        let gate = crate::documents::release(self.editor.project(), Some(&self.dir));
        let mut lines = vec![gate.summary(), ecad_rules::release::NOTE.to_owned()];
        if let Some(open) = self.lifecycle.status.as_ref().and_then(|s| s.open.clone()) {
            lines.push(format!("Releases package {} ({})", open.title, open.status));
        }
        lines.push("Release stores the issued documents and never marks anything installed.".into());
        self.lifecycle.review = Some(LifecycleReview {
            action: "release".into(),
            title: "Release".into(),
            revision: revision.revision.to_string(),
            lines,
            blocked: !gate.releasable(),
        });
        self.lifecycle.pending = Some(Pending::Release { revision, name: name.to_owned() });
    }

    /// Review installation of a released baseline, with commissioning deviations given as a
    /// JSON array of `{"op": …, "args": {…}}` (empty: none).
    pub(super) fn review_installation(&mut self, baseline: &str, deviations: &str, name: &str) {
        if !self.saved_first() {
            return;
        }
        let Some(revision) = self.lifecycle_review_token() else {
            return;
        };
        let found = lc::find_baseline(&self.dir, baseline).map_err(|e| e.to_string());
        let (b, released) = match found {
            Ok(x) => x,
            Err(e) => {
                self.message = Some(e);
                return;
            }
        };
        let deviations = if deviations.trim().is_empty() {
            None
        } else {
            let parsed: Result<Vec<serde_json::Value>, String> =
                serde_json::from_str(deviations).map_err(|e| format!("deviations: {e}"));
            let ops = parsed.and_then(|v| crate::registry::lifecycle::deviation_ops(&v));
            match ops.and_then(|ops| lifecycle::prepare_deviations(&self.dir, &Actor::person(), &released, ops)) {
                Ok(d) => Some(d),
                Err(e) => {
                    self.message = Some(format!("Deviations: {e}"));
                    return;
                }
            }
        };
        let mut lines = vec![
            format!("Released baseline {} (record {})", b.label(), released.hash),
            "The as-built baseline is that release plus the deviations below, never the working project.".into(),
        ];
        match &deviations {
            Some(d) => lines.extend(d.lines.iter().map(|l| format!("Deviation: {l}"))),
            None => lines.push("No commissioning deviations".into()),
        }
        self.lifecycle.review = Some(LifecycleReview {
            action: "install".into(),
            title: format!("Confirm installation of {}", b.name),
            revision: revision.revision.to_string(),
            lines,
            blocked: !b.kind.is_release(),
        });
        self.lifecycle.pending =
            Some(Pending::Install { revision, released, deviations: deviations.map(Box::new), name: name.to_owned() });
    }

    pub(super) fn review_cancel(&mut self) {
        if !self.saved_first() {
            return;
        }
        let Some(revision) = self.lifecycle_review_token() else {
            return;
        };
        match lifecycle::package_report(&self.dir, &Quiet) {
            Ok((p, r)) => {
                let mut lines = vec![format!(
                    "The project returns to {}; the package is kept, cancelled, and can be reopened.",
                    p.base
                )];
                lines.push("These changes are discarded from the working project:".into());
                lines.extend(report_lines(&r));
                self.lifecycle.review = Some(LifecycleReview {
                    action: "cancel".into(),
                    title: format!("Cancel {}", p.title),
                    revision: revision.revision.to_string(),
                    lines,
                    blocked: false,
                });
                self.lifecycle.pending = Some(Pending::Cancel { revision });
            }
            Err(e) => self.message = Some(e),
        }
    }

    pub(super) fn review_reopen(&mut self, package: &str) {
        if !self.saved_first() {
            return;
        }
        let Some(revision) = self.lifecycle_review_token() else {
            return;
        };
        match lifecycle::preview_reopen(&self.dir, package) {
            Ok(plan) => {
                let mut lines: Vec<String> = plan.conflicts.iter().map(|c| format!("Conflict: {c}")).collect();
                lines.extend(report_lines(&plan.report));
                self.lifecycle.review = Some(LifecycleReview {
                    action: "reopen".into(),
                    title: format!("Reopen {}", plan.package.title),
                    revision: revision.revision.to_string(),
                    lines,
                    blocked: !plan.conflicts.is_empty(),
                });
                self.lifecycle.pending = Some(Pending::Reopen { revision, package: package.to_owned() });
            }
            Err(e) => self.message = Some(e),
        }
    }

    /// Confirm the review waiting.
    pub(super) fn confirm_lifecycle(&mut self) {
        if !self.saved_first() {
            self.dismiss_lifecycle();
            return;
        }
        if self.lifecycle.review_editor_revision != Some(self.editor.revision()) {
            self.dismiss_lifecycle();
            self.message = Some("The editor changed: review the lifecycle action again".into());
            return;
        }
        let Some(pending) = self.lifecycle.pending.take() else {
            self.message = Some("Nothing to confirm".into());
            return;
        };
        if self.lifecycle.review.as_ref().is_some_and(|r| r.blocked) {
            self.lifecycle.pending = Some(pending);
            self.message = Some("This can't be confirmed as reviewed".into());
            return;
        }
        let person = Actor::person();
        let dir = self.dir.clone();
        let (result, reload) = match pending {
            Pending::Approve { revision, impact } => (
                lifecycle::approve_package(&dir, &person, &revision, &impact).map(|p| format!("Approved {}", p.title)),
                false,
            ),
            Pending::Release { revision, name } => {
                let opts = BaselineOptions { name, ..Default::default() };
                (
                    lifecycle::release(&dir, &person, &revision, &opts)
                        .map(|(b, _)| format!("Released {}: not installed until confirmed", b.label())),
                    false,
                )
            }
            Pending::Install { revision, released, deviations, name } => (
                lifecycle::confirm_installation(&dir, &person, &released, deviations.as_deref(), &revision, &name).map(
                    |i| match i.unreconciled {
                        Some(u) => format!("Installed: {}. {u}", i.as_built.label()),
                        None => format!("Installed: {}", i.as_built.label()),
                    },
                ),
                true,
            ),
            Pending::Cancel { revision } => (
                lifecycle::cancel_package(&dir, &person, &revision)
                    .map(|p| format!("Cancelled {}; the project is back at its base", p.title)),
                true,
            ),
            Pending::Reopen { revision, package } => (
                lifecycle::reopen_package(&dir, &person, &package, &revision).map(|p| format!("Reopened {}", p.title)),
                true,
            ),
        };
        let ok = result.is_ok();
        self.lifecycle_done(result);
        if ok && reload {
            self.reload_after_transition();
        }
    }

    pub(super) fn dismiss_lifecycle(&mut self) {
        self.lifecycle.pending = None;
        self.lifecycle.review = None;
        self.lifecycle.report = None;
    }

    pub(super) fn show_change_report(&mut self, since: &str) {
        match lifecycle::change_report_since(&self.dir, since, Target::Working, &Quiet) {
            Ok(r) => self.lifecycle.report = Some(r.text()),
            Err(e) => self.message = Some(e),
        }
    }

    pub(super) fn archive_project(&mut self, file: &str) {
        if !self.saved_first() {
            return;
        }
        self.message = Some(match crate::archive::archive(&self.dir, std::path::Path::new(file)) {
            Ok(s) => format!("Archived to {file}: {} files, {} objects, {} baselines", s.files, s.objects, s.baselines),
            Err(e) => format!("Not archived: {e}"),
        });
    }

    pub(super) fn restore_archive(&mut self, file: &str, folder: &str) {
        self.message = Some(match crate::archive::restore(std::path::Path::new(file), std::path::Path::new(folder)) {
            Ok(s) => format!(
                "Restored into {folder} and verified: {} files, {} objects, {} baselines; open it to work on it",
                s.files, s.objects, s.baselines
            ),
            Err(e) => e,
        });
    }

    pub(super) fn verify_objects(&mut self, repair: bool) {
        self.message = Some(match crate::archive::verify_objects(&self.dir, repair) {
            Ok(r) if repair && !r.damaged.is_empty() => {
                format!("{} (damaged objects moved to objects/damaged/)", r.summary())
            }
            Ok(r) => r.summary(),
            Err(e) => e,
        });
    }

    pub(super) fn lifecycle_info(&self) -> LifecycleInfo {
        LifecycleInfo {
            status: self.lifecycle.status.as_ref().and_then(|s| serde_json::to_value(s).ok()).unwrap_or_default(),
            needs_package: self.editor.locked().map(str::to_owned),
            review: self.lifecycle.review.clone(),
            report: self.lifecycle.report.clone(),
        }
    }
}
