//! Baselines, engineering states and modification packages in the registry (S1f): the same
//! entries for the app, the CLI and MCP.
//!
//! - **Queries** read the project folder's states: baselines and their integrity, packages,
//!   change reports, installation status, objects. They are offered to MCP clients.
//! - **Lifecycle operations** ([`Class::Lifecycle`]) are never lowered into change sets and
//!   never offered to MCP: they run through [`crate::lifecycle`] with the actor trusted code
//!   assigns, which refuses an assistant everything and CLI automation all but draft
//!   baselines, opening a package, archiving and verifying (D18, D29, D40).

use super::{Arg, Class, Def, Kind, opt, text};
use crate::change::{Actor, OpCall};
use crate::lifecycle::{self, BaselineOptions, Target};
use ecad_project::lifecycle as lc;
use ecad_project::state::Quiet;
use serde_json::{Value, json};
use std::path::Path;

const YES_NO: Kind = Kind::OneOf(&["yes", "no"]);

pub(super) const DEFS: &[Def] = &[
    Def {
        name: "lifecycle_status",
        title: "Engineering states",
        description: "Baselines (draft, released, as-built, revision), modification packages and their status, the open package, the latest as-built, releases awaiting installation, and whether engineering changes need an open package.",
        class: Class::Query,
        args: &[],
        mcp: true,
    },
    Def {
        name: "baseline_details",
        title: "Baseline details",
        description: "One baseline: kind, provenance, files, referenced objects, issued documents, the release it was installed from and its deviations, and its integrity (every object present and intact).",
        class: Class::Query,
        args: &[text("baseline", "The baseline's id, an id prefix or its name")],
        mcp: true,
    },
    Def {
        name: "change_report",
        title: "Change report",
        description: "A baseline compared with the working project (or another baseline) by engineering meaning: equipment added, removed, replaced and modified, products, terminal reconciliation, connectivity, drawings, reports, physical work, safety, pending installation and issued documents to reissue.",
        class: Class::Query,
        args: &[
            text("since", "The baseline to compare from"),
            opt("to", "Another baseline to compare with (the working project if omitted)"),
        ],
        mcp: true,
    },
    Def {
        name: "package_report",
        title: "Package comparison",
        description: "The open modification package compared with the baseline it started from: what a person reviews before approving it.",
        class: Class::Query,
        args: &[],
        mcp: true,
    },
    Def {
        name: "installation_status",
        title: "Installation status",
        description: "Against the latest as-built baseline: devices and wires not installed yet, installed with a modification pending, or installed and to be removed; or one device's status.",
        class: Class::Query,
        args: &[opt("tag", "Only this device, like -K1")],
        mcp: true,
    },
    Def {
        name: "verify_objects",
        title: "Verify objects",
        description: "Every durable object the project, its baselines and issued documents need: missing and damaged ones with what needs them, and unreferenced ones (listed, never deleted).",
        class: Class::Query,
        args: &[],
        mcp: true,
    },
    // Lifecycle operations: a person's in the app; CLI automation only where noted.
    Def {
        name: "create_baseline",
        title: "Create a draft baseline",
        description: "An immutable draft baseline of the committed project: complete content, created as one transaction. Person or trusted CLI.",
        class: Class::Lifecycle,
        args: &[
            opt("name", "Its name"),
            opt("note", "A note"),
            opt("index", "The title block's revision index it matches"),
            Arg { name: "issue", kind: YES_NO, required: false, description: "Store the reports and drawings with it" },
        ],
        mcp: false,
    },
    Def {
        name: "open_package",
        title: "Open a modification package",
        description: "Open the one modification package, from the baseline the project holds. Needed for engineering changes once an as-built baseline exists. Person or trusted CLI.",
        class: Class::Lifecycle,
        args: &[text("title", "What the modification is"), opt("reason", "Why")],
        mcp: false,
    },
    Def {
        name: "approve_package",
        title: "Approve the package",
        description: "A person approves the open package at the exact revision and comparison reviewed. Any later engineering change returns it to proposed.",
        class: Class::Lifecycle,
        args: &[
            text("revision", "The revision reviewed"),
            text("workflow", "The reviewed lifecycle workflow digest"),
            text("impact", "The comparison's digest, as reviewed"),
        ],
        mcp: false,
    },
    Def {
        name: "release",
        title: "Release",
        description: "Release the approved package as a revision baseline, or (before any as-built) the project as a released baseline: needs a valid approval and the release gate; issued documents are stored. Never marks anything installed.",
        class: Class::Lifecycle,
        args: &[
            text("revision", "The revision reviewed"),
            text("workflow", "The reviewed lifecycle workflow digest"),
            opt("name", "Its name"),
            opt("index", "The revision index"),
        ],
        mcp: false,
    },
    Def {
        name: "confirm_installation",
        title: "Confirm installation",
        description: "A person confirms the exact released baseline was installed, with reviewed commissioning deviations: the new as-built baseline is that release plus those deviations, never the working project.",
        class: Class::Lifecycle,
        args: &[
            text("baseline", "The released baseline's id"),
            text("hash", "Its record's hash, as reviewed"),
            text("revision", "The working revision reviewed"),
            text("workflow", "The reviewed lifecycle workflow digest"),
            opt("name", "The as-built baseline's name"),
        ],
        mcp: false,
    },
    Def {
        name: "cancel_package",
        title: "Cancel the package",
        description: "Discard the open package's changes: the project returns to the package's base baseline; the package is kept, cancelled, with a snapshot for reopening.",
        class: Class::Lifecycle,
        args: &[text("revision", "The revision reviewed"), text("workflow", "The reviewed lifecycle workflow digest")],
        mcp: false,
    },
    Def {
        name: "reopen_package",
        title: "Reopen a package",
        description: "Reopen a cancelled package (its changes reapplied; refused on conflicts) or a released one not installed yet.",
        class: Class::Lifecycle,
        args: &[
            text("package", "The package's id"),
            text("revision", "The revision reviewed"),
            text("workflow", "The reviewed lifecycle workflow digest"),
        ],
        mcp: false,
    },
];

fn s<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str).filter(|v| !v.is_empty())
}
fn req<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    s(args, key).ok_or_else(|| format!("`{key}` is needed"))
}

pub fn is_lifecycle(name: &str) -> bool {
    DEFS.iter().any(|d| d.name == name)
}

/// Answer a lifecycle query about the folder `dir`.
pub fn query(dir: &Path, p: &ecad_model::Project, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "lifecycle_status" => serde_json::to_value(lifecycle::status(dir)?).map_err(|e| e.to_string()),
        "baseline_details" => {
            let (b, r) = lc::find_baseline(dir, req(args, "baseline")?).map_err(|e| e.to_string())?;
            let integrity = lc::verify_baseline(dir, &b, false).map_err(|e| e.to_string())?;
            Ok(json!({
                "id": b.id, "hash": r.hash, "name": b.name, "kind": b.kind.label(), "created": b.created, "by": b.by,
                "note": b.note, "index": b.index, "source": b.source.to_string(), "content": b.content,
                "files": b.files.len(), "objects": b.objects, "issued": b.issued, "package": b.package,
                "installed_from": b.installed_from.as_ref().map(ToString::to_string), "deviations": b.deviations,
                "approval": b.approval, "complete": integrity.complete(), "integrity": integrity.summary(),
                "missing": integrity.missing, "damaged": integrity.damaged,
            }))
        }
        "change_report" => {
            let to = match s(args, "to") {
                Some(b) => Target::Baseline(b),
                None => Target::Working,
            };
            let r = lifecycle::change_report_since(dir, req(args, "since")?, to, &Quiet)?;
            serde_json::to_value(r).map_err(|e| e.to_string())
        }
        "package_report" => {
            let token = lifecycle::review_token(dir)?;
            let (p, r) = lifecycle::package_report(dir, &Quiet)?;
            if lifecycle::review_token(dir)? != token {
                return Err("the lifecycle state changed: refresh the comparison".into());
            }
            Ok(json!({
                "package": p.label(), "status": p.status.label(), "revision": token.revision.to_string(),
                "workflow": token.workflow, "report": r,
            }))
        }
        "installation_status" => {
            let built = match lc::latest_as_built(dir).map_err(|e| e.to_string())? {
                Some((_, r)) => Some(lifecycle::load_baseline(dir, &r)?.1),
                None => None,
            };
            match s(args, "tag") {
                Some(tag) => {
                    let id = crate::script::find_device(p, tag)?;
                    Ok(json!({ "tag": tag, "status": crate::report::device_status(built.as_ref(), p, id) }))
                }
                None => match &built {
                    Some(b) => Ok(json!({ "pending": crate::report::pending(b, p) })),
                    None => Ok(json!({ "pending": [], "note": "no as-built baseline yet" })),
                },
            }
        }
        "verify_objects" => {
            let r = crate::archive::verify_objects(dir, false)?;
            Ok(
                json!({ "intact": r.intact(), "missing": r.missing, "damaged": r.damaged, "unreferenced": r.unreferenced, "summary": r.summary() }),
            )
        }
        other => Err(format!("unknown query `{other}`")),
    }
}

fn revision(args: &Value) -> Result<lifecycle::ReviewToken, String> {
    Ok(lifecycle::ReviewToken {
        revision: req(args, "revision")?.parse()?,
        workflow: req(args, "workflow")?.to_owned(),
    })
}

/// Run a lifecycle operation on the folder `dir` as `actor` (assigned by trusted code).
pub fn run(dir: &Path, actor: &Actor, name: &str, args: &Value) -> Result<Value, String> {
    let def = super::find(name)
        .filter(|d| d.class == Class::Lifecycle)
        .ok_or_else(|| format!("unknown lifecycle operation `{name}`"))?;
    super::validate(def, args)?;
    match name {
        "create_baseline" => {
            let opts = BaselineOptions {
                name: s(args, "name").unwrap_or_default().to_owned(),
                note: s(args, "note").unwrap_or_default().to_owned(),
                index: s(args, "index").map(str::to_owned),
                issue: s(args, "issue") == Some("yes"),
            };
            let (b, r) = lifecycle::create_baseline(dir, actor, &opts)?;
            Ok(json!({ "baseline": b.id, "hash": r.hash, "kind": b.kind.label(), "name": b.name }))
        }
        "open_package" => {
            let p = lifecycle::open_package(dir, actor, req(args, "title")?, s(args, "reason").unwrap_or_default())?;
            Ok(json!({ "package": p.id, "status": p.status.label(), "base": p.base.to_string() }))
        }
        "approve_package" => {
            let p = lifecycle::approve_package(dir, actor, &revision(args)?, req(args, "impact")?)?;
            Ok(json!({ "package": p.id, "status": p.status.label() }))
        }
        "release" => {
            let opts = BaselineOptions {
                name: s(args, "name").unwrap_or_default().to_owned(),
                index: s(args, "index").map(str::to_owned),
                ..Default::default()
            };
            let (b, r) = lifecycle::release(dir, actor, &revision(args)?, &opts)?;
            Ok(json!({ "baseline": b.id, "hash": r.hash, "kind": b.kind.label(), "issued": b.issued.len() }))
        }
        "confirm_installation" => {
            let released =
                lc::BaselineRef { id: req(args, "baseline")?.to_owned(), hash: req(args, "hash")?.to_owned() };
            let done = lifecycle::confirm_installation(
                dir,
                actor,
                &released,
                None,
                &revision(args)?,
                s(args, "name").unwrap_or_default(),
            )?;
            Ok(json!({ "as_built": done.reference.id, "hash": done.reference.hash, "unreconciled": done.unreconciled }))
        }
        "cancel_package" => {
            let p = lifecycle::cancel_package(dir, actor, &revision(args)?)?;
            Ok(json!({ "package": p.id, "status": p.status.label() }))
        }
        "reopen_package" => {
            let p = lifecycle::reopen_package(dir, actor, req(args, "package")?, &revision(args)?)?;
            Ok(json!({ "package": p.id, "status": p.status.label() }))
        }
        other => Err(format!("unknown lifecycle operation `{other}`")),
    }
}

/// Commissioning deviations as operations, for confirm_installation with deviations (the app).
pub fn deviation_ops(args: &[Value]) -> Result<Vec<OpCall>, String> {
    args.iter()
        .map(|o| {
            let op = o["op"].as_str().ok_or("each deviation needs `op`")?.to_owned();
            Ok(OpCall { op, args: o.get("args").cloned().unwrap_or(json!({})) })
        })
        .collect()
}
