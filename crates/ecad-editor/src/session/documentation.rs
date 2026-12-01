//! The app's documentation window (M14): the documentation set's state, generation and
//! regeneration (previewed, then applied as one undo step), page preview (the documentation
//! pages are ordinary pages: showing one draws it), languages and translations, working
//! export and retrieval of issued documents.
//!
//! Everything goes through the registry ([`crate::registry::documentation`]) and
//! [`crate::documents`]: the same operations and the same release policy as the CLI and MCP.
//! Drafts, previews and working exports never need release approval; issued documents are
//! retrieved exactly as issued, never regenerated.

use super::Session;
use crate::documents::{self, IssuedFile, Status};
use crate::registry;
use ecad_project::state::Quiet;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// What the documentation window shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DocumentationInfo {
    /// Every documentation page: its name, document and refinements count, in page order.
    pub pages: Vec<DocumentPageRow>,
    /// The last status (stale, missing, orphaned documents and findings), when computed:
    /// computed on request, not every frame.
    #[serde(skip_deserializing)]
    pub status: Option<StatusView>,
    pub primary: String,
    pub secondary: String,
    /// `primary`, `secondary` or `both`.
    pub print: String,
    pub device_data: bool,
    /// Texts without a second-language translation, when a second language is set.
    pub missing_translations: Vec<(String, String)>,
    /// The issued documents last listed, and their baseline.
    pub issued: Option<(String, Vec<IssuedRow>)>,
}

/// An issued document: name, SHA-256, size.
pub type IssuedRow = (String, String, u64);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DocumentPageRow {
    pub page: String,
    pub id: ecad_model::PageId,
    pub document: String,
    pub refined: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StatusView {
    /// (document, page, state)
    pub sheets: Vec<(String, String, String)>,
    /// (severity, rule, message)
    pub findings: Vec<(String, String, String)>,
    pub notes: Vec<String>,
    pub consistent: bool,
    /// The editor revision it was computed at: older than the project means it may be out of date.
    pub at: u64,
}

fn view(s: Status, at: u64) -> StatusView {
    StatusView {
        sheets: s.sheets.into_iter().map(|x| (x.key, x.page.unwrap_or_default(), x.state.to_owned())).collect(),
        findings: s
            .findings
            .into_iter()
            .map(|f| ((if f.blocking { "error" } else { "warning" }).to_owned(), f.rule.to_owned(), f.message))
            .collect(),
        notes: s.notes,
        consistent: s.consistent,
        at,
    }
}

#[derive(Debug, Default)]
pub(super) struct State {
    pub(super) status: Option<StatusView>,
    pub(super) issued: Option<(String, Vec<IssuedFile>)>,
}

impl Session {
    pub(super) fn documentation_info(&self) -> DocumentationInfo {
        let p = self.editor.project();
        let l = &p.documentation.settings.languages;
        DocumentationInfo {
            pages: p
                .pages_in_order()
                .into_iter()
                .filter_map(|page| {
                    let d = p.documentation.pages.get(&page.id)?;
                    Some(DocumentPageRow {
                        page: page.name.clone(),
                        id: page.id,
                        document: d.key.label(),
                        refined: d.overrides.len(),
                    })
                })
                .collect(),
            status: self.documentation.status.clone(),
            primary: l.primary.clone(),
            secondary: l.secondary.clone(),
            print: match l.print {
                ecad_model::documentation::Print::Primary => "primary",
                ecad_model::documentation::Print::Secondary => "secondary",
                ecad_model::documentation::Print::Both => "both",
            }
            .into(),
            device_data: p.documentation.settings.device_data,
            missing_translations: if l.secondary.is_empty() {
                Vec::new()
            } else {
                p.missing_translations().into_iter().map(|(k, what)| (k.to_string(), what)).collect()
            },
            issued: self.documentation.issued.as_ref().map(|(label, files)| {
                (label.clone(), files.iter().map(|f| (f.name.clone(), f.sha256.clone(), f.size)).collect())
            }),
        }
    }

    /// Work out which documents are current, stale, missing or orphaned.
    pub(super) fn refresh_documentation(&mut self) {
        match documents::status(self.editor.project(), Some(&self.dir), &Quiet) {
            Ok(s) => {
                let consistent = s.consistent;
                let stale = s.sheets.iter().filter(|x| x.state != "current" && x.state != "deleted").count();
                self.documentation.status = Some(view(s, self.editor.revision()));
                self.message = Some(if consistent {
                    "Documentation: every document current, no blocking finding".into()
                } else {
                    format!("Documentation: {stale} documents to generate or regenerate, or findings to resolve")
                });
            }
            Err(e) => self.message = Some(format!("Documentation can't be checked: {e}")),
        }
    }

    /// Preview generating or regenerating the documents in scope; confirming applies it as one
    /// undo step (the structure-change preview the app already has).
    pub(super) fn generate_documentation(&mut self, kinds: &str, strip: &str) {
        let args = serde_json::json!({ "kinds": kinds, "strip": strip });
        let ctx = self.context();
        let lowered = match registry::lower_with(&ctx, self.editor.project(), "generate_documentation", &args) {
            Ok(l) => l,
            Err(e) => {
                self.message = Some(e);
                return;
            }
        };
        let mut notes = Vec::new();
        for (what, key) in [("adds", "added"), ("regenerates", "updated"), ("removes", "removed")] {
            let list: Vec<&str> =
                lowered.result[key].as_array().into_iter().flatten().filter_map(|v| v.as_str()).collect();
            if !list.is_empty() {
                notes.push(format!("{what} {}", list.join(", ")));
            }
        }
        notes.extend(crate::change::operation_notes(&lowered.result));
        self.stage_edit(&lowered.label, lowered.commands, notes, true);
        self.documentation.status = None;
    }

    /// A documentation edit (languages, translations, a cell refinement, deleting or restoring
    /// a document): texts only, one undo step.
    pub(super) fn documentation_edit(&mut self, op: &str, args: &serde_json::Value) {
        if !matches!(
            op,
            "set_documentation_language"
                | "set_translation"
                | "set_document_cell"
                | "remove_document_page"
                | "restore_document"
        ) {
            self.message = Some(format!("`{op}` is not a documentation edit"));
            return;
        }
        let args = if args.is_null() { serde_json::json!({}) } else { args.clone() };
        match registry::lower(self.editor.project(), op, &args) {
            Ok(l) => {
                let r = self.editor.run(&l.label, l.commands);
                self.report(r);
                if self.message.is_none() {
                    self.message = Some(l.label);
                }
                self.documentation.status = None;
            }
            Err(e) => self.message = Some(e),
        }
    }

    /// Export the working documentation (a draft, not issued): drawings PDF with every page,
    /// the documentation index and the TIA tag table.
    pub(super) fn export_documentation(&mut self, out: &Path) {
        let r = (|| -> Result<usize, String> {
            let files = crate::report::issue_documents(self.editor.project())?;
            for (name, _, bytes) in &files {
                let target = out.join(name);
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
                }
                std::fs::write(&target, bytes).map_err(|e| format!("{}: {e}", target.display()))?;
            }
            Ok(files.len())
        })();
        self.message = Some(match r {
            Ok(n) => format!("Exported {n} working documents to {} (a draft: not issued)", out.display()),
            Err(e) => format!("Not exported: {e}"),
        });
    }

    /// List a baseline's issued documents, or write them to `out` exactly as issued.
    pub(super) fn issued_documents(&mut self, baseline: &str, out: Option<&Path>) {
        let r = match out {
            Some(out) => documents::retrieve_issued(&self.dir, baseline, out).and_then(|files| {
                let (label, _) = documents::issued(&self.dir, baseline)?;
                Ok((label, files))
            }),
            None => documents::issued(&self.dir, baseline),
        };
        match r {
            Ok((label, files)) => {
                self.message = Some(match out {
                    Some(out) => {
                        format!("{label}: {} issued documents written to {}, as issued", files.len(), out.display())
                    }
                    None => format!("{label}: {} issued documents", files.len()),
                });
                self.documentation.issued = Some((label, files));
            }
            Err(e) => self.message = Some(format!("Issued documents: {e}")),
        }
    }
}
