//! One release-validation policy (AI0, F08): the same blocking reasons for every release path —
//! the app's release check, `ecad check --release`, `ecad export --release` and, later,
//! baseline release creation and issued documents (S1). Draft exports stay available and are
//! labelled unreleased.
//!
//! Today it blocks on what the model and the checks can tell: check errors (integrity and
//! electrical rules), devices whose product is not in the project's catalogue, and
//! safety-related devices whose classification is dangling. Later milestones add their reasons
//! through [`EXTENSIONS`] without another code path. M9 adds unresolved product selections,
//! unreconciled terminals, missing or damaged objects and required verifications.

use crate::Severity;
use ecad_model::Project;

/// What passing means, said wherever the result is shown.
pub const NOTE: &str = "Release validation checks software consistency and the configured engineering checks; it is not electrical or functional safety certification.";

/// One reason a release is blocked.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Blocker {
    pub rule: &'static str,
    pub message: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Release {
    pub blocking: Vec<Blocker>,
}

impl Release {
    pub fn releasable(&self) -> bool {
        self.blocking.is_empty()
    }
    pub fn summary(&self) -> String {
        if self.releasable() {
            return format!("releasable. {NOTE}");
        }
        let list: Vec<String> = self.blocking.iter().map(|b| format!("{}: {}", b.rule, b.message)).collect();
        format!("not releasable ({} blocking): {}", self.blocking.len(), list.join("; "))
    }
}

/// A release rule: the blocking reasons it finds.
pub type Rule = fn(&Project) -> Vec<Blocker>;

fn check_errors(p: &Project) -> Vec<Blocker> {
    crate::check(p)
        .into_iter()
        // A proposal can leave verification for the engineer after applying a draft.
        .filter(|c| c.severity == Severity::Error || c.rule == "requirement-verification")
        .map(|c| Blocker { rule: c.rule, message: format!("{} ({})", c.message, c.location) })
        .collect()
}

fn unresolved_products(p: &Project) -> Vec<Blocker> {
    p.devices
        .values()
        .flat_map(|d| d.parts.iter().filter(|r| !p.parts.contains_key(&r.product)).map(move |r| (d, r)))
        .map(|(d, r)| Blocker {
            rule: "unresolved-product",
            message: format!(
                "{} refers to product {} that the catalogue doesn't have",
                p.device_selector(d.id),
                r.product.0
            ),
        })
        .collect()
}

fn safety_classification(p: &Project) -> Vec<Blocker> {
    p.safety_related
        .iter()
        .filter(|d| p.device(**d).is_err())
        .map(|d| Blocker {
            rule: "safety-classification",
            message: format!("a safety-related marking names no device ({})", d.0),
        })
        .collect()
}

/// M9: devices with a generic or placeholder product (D39), drawn or not.
fn unresolved_selections(p: &Project) -> Vec<Blocker> {
    p.unresolved_selections()
        .into_iter()
        .map(|u| Blocker {
            rule: "unresolved-selection",
            message: format!("{} is to be selected: {}", u.designation, u.why),
        })
        .collect()
}

/// M9: terminals a replacement left unmatched (12.6).
fn unreconciled_terminals(p: &Project) -> Vec<Blocker> {
    p.unreconciled_terminals()
        .into_iter()
        .map(|(device, _, designation)| Blocker {
            rule: "unreconciled-terminal",
            message: format!("{device}:{designation} is wired or drawn and has no terminal of its product"),
        })
        .collect()
}

/// M9 (F02): selections incompatible with their design definition, evaluated again now, and
/// drafts accepted with findings: never releasable by the acceptance.
fn incompatible_selections(p: &Project) -> Vec<Blocker> {
    p.devices
        .values()
        .flat_map(|d| {
            let issues = p.selection_issues(d.id);
            (!issues.is_empty()).then(|| Blocker {
                rule: "incompatible-selection",
                message: format!("{}: {}", p.full_designation(d.id), issues.join("; ")),
            })
        })
        .collect()
}

/// M9: pinned revisions and assets the project needs and doesn't have intact (4.7).
fn missing_objects(p: &Project) -> Vec<Blocker> {
    p.missing_objects()
        .into_iter()
        .map(|(product, what)| Blocker {
            rule: "missing-object",
            message: format!("{product}: {what} is missing or damaged"),
        })
        .collect()
}

/// M9 (F08): verification the effective policy requires, by default imported and suggested
/// product data and everything on a safety-related device; that part can't be disabled.
fn unverified(p: &Project) -> Vec<Blocker> {
    p.unverified_required()
        .into_iter()
        .map(|(product, field, origin)| Blocker {
            rule: "unverified-data",
            message: format!("{product}: {field} ({origin:?}) is not verified by a person"),
        })
        .collect()
}

/// A dimension that no longer matches the geometry it measures (C1, #61): never released as
/// if current.
fn stale_dimensions(p: &Project) -> Vec<Blocker> {
    p.stale_dimensions()
        .into_iter()
        .map(|(id, page, reason)| Blocker {
            rule: "stale-dimension",
            message: format!(
                "dimension {} on page {}: {reason}",
                id.0,
                p.page(page).map(|pg| pg.name.clone()).unwrap_or_default()
            ),
        })
        .collect()
}

/// The rules every release path runs, in order. Later milestones add theirs here.
pub const EXTENSIONS: &[Rule] = &[
    check_errors,
    unresolved_products,
    safety_classification,
    unresolved_selections,
    unreconciled_terminals,
    incompatible_selections,
    missing_objects,
    unverified,
    stale_dimensions,
];

/// Validate `project` for release.
pub fn validate(project: &Project) -> Release {
    Release { blocking: EXTENSIONS.iter().flat_map(|rule| rule(project)).collect() }
}

/// Rules that need more than the model (M14): the project folder's issued documents and
/// baselines, the documentation generator. Implemented outside this crate and added to the
/// same gate, never run as a separate validator.
pub trait Context {
    fn blockers(&self, project: &Project) -> Vec<Blocker>;
}

/// [`validate`] plus the rules of `context`: the common release gate with every rule.
pub fn validate_in(project: &Project, context: &dyn Context) -> Release {
    let mut release = validate(project);
    release.blocking.extend(context.blockers(project));
    release
}
