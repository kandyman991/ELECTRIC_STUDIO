//! The documentation set's queries and operations (M14): one definition for the app, the CLI
//! and MCP. Generation is a global operation (a reviewed change set, never automation, never an
//! assistant applying it); language, translations and cell refinements are ordinary edits that
//! change texts only. Issued documents are retrieved through the lifecycle queries (S1).

use super::{Arg, Class, Def, Kind, opt, req, s, text};
use crate::documents;
use ecad_model::documentation::{self as doc, DocKey, DocKind, Print, Scope, TranslationKey};
use ecad_model::{Command, PageId, Project};
use ecad_project::state::Quiet;
use serde_json::{Value, json};
use std::path::Path;

pub(super) const DEFS: &[Def] = &[
    Def {
        name: "documentation_status",
        title: "Documentation status",
        description: "List every document sheet as current, stale, missing, orphaned or deleted, with the documentation findings.",
        class: Class::Query,
        args: &[],
        mcp: true,
    },
    Def {
        name: "preview_document",
        title: "Preview a document page",
        description: "Read a documentation page's title, columns and rows as printed (refinements applied).",
        class: Class::Query,
        args: &[text("page", "Documentation page name, e.g. D3")],
        mcp: true,
    },
    Def {
        name: "issued_documents",
        title: "List issued documents",
        description: "List a released baseline's issued documents with their SHA-256 and size, as recorded (never regenerated).",
        class: Class::Query,
        args: &[text("baseline", "Baseline label or id")],
        mcp: true,
    },
    Def {
        name: "generate_documentation",
        title: "Generate the documentation set",
        description: "Preview generating or regenerating documents from the model. Scope it with kinds (comma-separated: cover, contents, bom, terminals, cables, plc-io, legend, change-report, consistency) and a terminal strip.",
        class: Class::Global,
        args: &[
            opt("kinds", "Comma-separated document kinds; all when empty"),
            opt("strip", "Only this terminal strip's diagram"),
        ],
        mcp: true,
    },
    Def {
        name: "set_documentation_language",
        title: "Set documentation languages",
        description: "Set the primary and second language codes and which one prints (primary, secondary, both).",
        class: Class::Edit,
        args: &[
            opt("primary", "Language code of texts as entered, e.g. en"),
            opt("secondary", "Second language code, e.g. de; empty for none"),
            Arg {
                name: "print",
                kind: Kind::OneOf(&["primary", "secondary", "both"]),
                required: false,
                description: "Which language prints",
            },
            Arg {
                name: "device_data",
                kind: Kind::OneOf(&["on", "off"]),
                required: false,
                description: "Show device descriptions and products on schematics",
            },
        ],
        mcp: true,
    },
    Def {
        name: "set_translation",
        title: "Set a second-language text",
        description: "Set or clear the second-language text of a device, PLC channel, section, location or cable description. Identifiers, addresses and codes are never translated.",
        class: Class::Edit,
        args: &[
            text(
                "key",
                "device:<tag or id>, channel:<address or terminal id>, section:<id>, location:<id> or cable:<tag or id>",
            ),
            opt("text", "The translation; omit to clear"),
        ],
        mcp: true,
    },
    Def {
        name: "set_document_cell",
        title: "Refine a document cell",
        description: "Set or clear a person's text in a generated document cell; regeneration keeps it and reports conflicts.",
        class: Class::Edit,
        args: &[
            text("page", "Documentation page name"),
            text("row", "Row key"),
            text("column", "Column key"),
            opt("text", "The text; omit to restore the generated value"),
        ],
        mcp: true,
    },
    Def {
        name: "remove_document_page",
        title: "Delete a document page",
        description: "Delete a generated document page; regeneration doesn't recreate it until restored.",
        class: Class::Edit,
        args: &[text("page", "Documentation page name")],
        mcp: true,
    },
    Def {
        name: "restore_document",
        title: "Restore a deleted document",
        description: "Allow regeneration to recreate a deleted document sheet.",
        class: Class::Edit,
        args: &[
            text("kind", "Document kind"),
            opt("strip", "Terminal strip tag"),
            opt("sheet", "Sheet number, default 1"),
        ],
        mcp: true,
    },
];

pub(super) fn contains(name: &str) -> bool {
    DEFS.iter().any(|d| d.name == name)
}

fn document_page(p: &Project, name: &str) -> Result<PageId, String> {
    let page = p.pages.values().find(|page| page.name == name).ok_or_else(|| format!("no page `{name}`"))?;
    if !p.documentation.pages.contains_key(&page.id) {
        return Err(format!("page `{name}` is not a documentation page"));
    }
    Ok(page.id)
}

fn strip_scope(p: &Project, strip: &str) -> Result<String, String> {
    let id = crate::script::find_device(p, strip)?;
    Ok(id.0.to_string())
}

/// The documentation scope an operation names.
pub fn scope(p: &Project, kinds: Option<&str>, strip: Option<&str>) -> Result<Scope, String> {
    let mut scope = Scope::all();
    for k in kinds.unwrap_or("").split(',').map(str::trim).filter(|k| !k.is_empty()) {
        scope.kinds.insert(DocKind::parse(k).ok_or_else(|| format!("unknown document kind `{k}`"))?);
    }
    if let Some(strip) = strip.filter(|s| !s.is_empty()) {
        scope.only = Some(strip_scope(p, strip)?);
        if scope.kinds.is_empty() {
            scope.kinds.insert(DocKind::Terminals);
        }
    }
    Ok(scope)
}

fn translation_key(p: &Project, spec: &str) -> Result<TranslationKey, String> {
    if let Ok(k) = spec.parse::<TranslationKey>() {
        return Ok(k);
    }
    let (kind, value) = spec.split_once(':').ok_or_else(|| format!("`{spec}`: write kind:value, e.g. device:-K1"))?;
    match kind {
        "device" => Ok(TranslationKey::Device(crate::script::find_device(p, value)?)),
        "cable" => p
            .cables
            .values()
            .find(|c| c.tag == value)
            .map(|c| TranslationKey::Cable(c.id))
            .ok_or_else(|| format!("no cable `{value}`")),
        "channel" => {
            let want = ecad_model::plc_address::canonical(value).unwrap_or_else(|| value.to_owned());
            p.terminals
                .values()
                .find(|t| {
                    t.channel.as_ref().is_some_and(|c| {
                        ecad_model::plc_address::canonical(&c.address).unwrap_or_else(|| c.address.clone()) == want
                    })
                })
                .map(|t| TranslationKey::Channel(t.id))
                .ok_or_else(|| format!("no PLC channel `{value}`"))
        }
        _ => Err(format!("`{spec}`: unknown translation kind `{kind}`")),
    }
}

pub(super) fn query(dir: Option<&Path>, p: &Project, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "documentation_status" => {
            let s = documents::status(p, dir, &Quiet)?;
            serde_json::to_value(&s).map_err(|e| e.to_string())
        }
        "preview_document" => {
            let page = document_page(p, req(args, "page")?)?;
            let d = &p.documentation.pages[&page];
            let columns: Vec<Value> =
                d.generated.columns.iter().map(|c| json!({ "key": c.key, "label": c.label })).collect();
            let rows: Vec<Value> = d
                .generated
                .rows
                .iter()
                .map(|r| {
                    let cells: Vec<String> = d
                        .generated
                        .columns
                        .iter()
                        .enumerate()
                        .map(|(i, c)| {
                            d.shown(&r.key, &c.key).unwrap_or_else(|| r.cells.get(i).cloned().unwrap_or_default())
                        })
                        .collect();
                    json!({ "key": r.key, "cells": cells })
                })
                .collect();
            Ok(json!({
                "document": d.key.label(), "title": p.pages[&page].description, "heading": d.generated.heading,
                "sheet": d.key.sheet, "sheets": d.generated.sheets, "columns": columns, "rows": rows,
                "notes": d.generated.notes, "refined": d.overrides.len(),
            }))
        }
        "issued_documents" => {
            let dir = dir.ok_or("this query reads the project folder's baselines: open a project folder")?;
            let (label, files) = documents::issued(dir, req(args, "baseline")?)?;
            Ok(json!({ "baseline": label, "documents": files }))
        }
        _ => Err(format!("unknown query `{name}`")),
    }
}

/// Lower a documentation operation to its commands: what a change set holds.
pub(super) fn lower(
    dir: Option<&Path>,
    p: &Project,
    name: &str,
    args: &Value,
) -> Result<(Vec<Command>, Value), String> {
    match name {
        "generate_documentation" => {
            let scope = scope(p, s(args, "kinds"), s(args, "strip"))?;
            let plan = documents::plan(p, dir, &scope, &Quiet)?;
            if plan.is_empty() {
                return Err("Generate the documentation set: the documents are current; nothing to change".into());
            }
            let labels = |keys: &[DocKey]| keys.iter().map(DocKey::label).collect::<Vec<_>>();
            Ok((
                plan.commands,
                json!({ "added": labels(&plan.added), "updated": labels(&plan.updated), "removed": labels(&plan.removed), "notes": plan.notes }),
            ))
        }
        "set_documentation_language" => {
            let mut settings = p.documentation.settings.clone();
            if let Some(v) = s(args, "primary") {
                settings.languages.primary = v.trim().to_owned();
            }
            if let Some(v) = s(args, "secondary") {
                settings.languages.secondary = v.trim().to_owned();
            }
            if let Some(v) = s(args, "print") {
                settings.languages.print = match v {
                    "secondary" => Print::Secondary,
                    "both" => Print::Both,
                    _ => Print::Primary,
                };
            }
            if let Some(v) = s(args, "device_data") {
                settings.device_data = v == "on";
            }
            Ok((vec![Command::SetDocumentationSettings(Box::new(settings))], json!({})))
        }
        "set_translation" => {
            let key = translation_key(p, req(args, "key")?)?;
            let text = s(args, "text").map(str::to_owned).filter(|t| !t.is_empty());
            Ok((vec![Command::SetTranslation { key, text }], json!({ "key": key.to_string() })))
        }
        "set_document_cell" => {
            let page = document_page(p, req(args, "page")?)?;
            let cell = doc::cell_key(req(args, "row")?, req(args, "column")?);
            let text = s(args, "text").map(str::to_owned);
            Ok((vec![Command::SetDocumentCell { page, cell, text }], json!({})))
        }
        "remove_document_page" => {
            let page = document_page(p, req(args, "page")?)?;
            Ok((doc::delete_page(p, page).map_err(|e| e.to_string())?, json!({})))
        }
        "restore_document" => {
            let kind = DocKind::parse(req(args, "kind")?).ok_or("unknown document kind")?;
            let scope = s(args, "strip").map(|t| strip_scope(p, t)).transpose()?.unwrap_or_default();
            let sheet = s(args, "sheet")
                .map(|n| n.parse::<u32>().map_err(|_| "sheet must be a number"))
                .transpose()?
                .unwrap_or(1);
            let key = DocKey::new(kind, &scope, sheet);
            if !p.documentation.suppressed.contains(&key) {
                return Err(format!("{} was not deleted", key.label()));
            }
            Ok((vec![Command::SuppressDocument { key, suppressed: false }], json!({})))
        }
        _ => Err(format!("unknown operation `{name}`")),
    }
}
