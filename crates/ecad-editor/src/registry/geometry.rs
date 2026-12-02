//! Symbol and component geometry (C2) in the registry: the one implementation the symbol and
//! component workspaces, the CLI and MCP share.
//!
//! - A new symbol is `add_symbol_definition` (or `duplicate_symbol`), checked by the symbol
//!   editor's rules.
//! - Changing an existing symbol is `update_symbol`: previewed by `symbol_impact` (every drawing,
//!   page, mapping, wire and node it touches), refused while anything is unresolved, and — when
//!   the symbol is in use and its connection points change — applied only with the impact's
//!   digest as `confirm`, so a person confirms exactly what they saw. Point identities (names)
//!   are kept; renames are explicit (`remap`), never guessed. A person reviews it (Replace).
//! - A product's component geometry is `set_product_geometry`: an immutable object attached to
//!   the product as its `geometry` asset, versioned and pinned with the product by the M9 library
//!   and refreshed only explicitly. Product fields (size, clearances, cut-out, mounting) change
//!   only when asked (`fields: yes`) and only where the geometry states them.
//! - Reading a DXF or SVG file runs in the contained worker (`preview_geometry_import`); imports
//!   go into a workspace a person adapts before saving, so they are never offered to assistants.

use super::{Arg, Class, Def, Kind, opt, req, s, text};
use crate::library::Context;
use ecad_model::component::{self, ComponentGeometry};
use ecad_model::product::{Asset, Object, Origin};
use ecad_model::symbol_edit::{SymbolImpact, impact};
use ecad_model::{Command, Project, SymbolDef, SymbolId};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const REMAP: &str = r#"{"type":"object","additionalProperties":{"type":"string"}}"#;
const GEOMETRY: &str =
    r#"{"type":"object","properties":{"schema":{"type":"string"}},"required":["schema"],"additionalProperties":{}}"#;
const YES_NO: Kind = Kind::OneOf(&["yes", "no"]);

const fn symbol_record(description: &'static str) -> Arg {
    Arg { name: "record", kind: Kind::Structured(super::records::SYMBOL_SCHEMA), required: true, description }
}
const fn remap() -> Arg {
    Arg {
        name: "remap",
        kind: Kind::Structured(REMAP),
        required: false,
        description: "Connection points renamed: old name → new name. Never inferred.",
    }
}

pub(super) const DEFS: &[Def] = &[
    Def {
        name: "symbol_details",
        title: "Symbol details",
        description: "A symbol definition: graphics, fields, connection points with directions, role and bridges, the symbol editor's checks, and the drawings that use it.",
        class: Class::Query,
        args: &[text("symbol", "The symbol id")],
        mcp: true,
    },
    Def {
        name: "symbol_impact",
        title: "Preview a symbol change",
        description: "What replacing a symbol's definition would do, changing nothing: whether it is graphical only, points added, removed, renamed or moved, every drawing, page, terminal mapping, wire and node affected with displacements, safety-related devices, unresolved problems and the digest a confirmation names.",
        class: Class::Query,
        args: &[symbol_record("The new definition, same id"), remap()],
        mcp: true,
    },
    Def {
        name: "product_geometry",
        title: "Product geometry",
        description: "A product's component geometry (mm): footprint, front view, mounting (kind, DIN rail axis, holes), door cut-outs and drilling, clearance envelope, depth, allowed rotations; what is unresolved; and the product fields it states.",
        class: Class::Query,
        args: &[text("product", "The product")],
        mcp: true,
    },
    Def {
        name: "preview_geometry_import",
        title: "Preview a DXF or SVG import",
        description: "Read a DXF or SVG file in the contained worker and report: digest, units, scale, bounds, layers, supported and unsupported entities, what is lossy, what was disabled (scripts, external references) and warnings. Changes nothing.",
        class: Class::Query,
        args: &[
            text("file", "The .dxf or .svg file"),
            Arg {
                name: "scale",
                kind: Kind::Number,
                required: false,
                description: "A factor on the units as read (mm, inch …; unitless DXF as 1 mm, SVG px at 96 per inch): needed when the units are unknown",
            },
        ],
        mcp: false,
    },
    Def {
        name: "duplicate_symbol",
        title: "Duplicate symbol",
        description: "Add a copy of a symbol under a new id, to edit without touching drawings that use the original.",
        class: Class::Global,
        args: &[text("symbol", "The symbol to copy"), text("id", "The new symbol's id")],
        mcp: true,
    },
    Def {
        name: "update_symbol",
        title: "Change symbol definition",
        description: "Replace a symbol's definition. Graphical changes apply directly; when drawings use it and its connection points change, preview with symbol_impact and pass its digest as `confirm`. Removing a used point, ambiguous or colliding renames and changes of role or bridges on a used symbol are refused. A person reviews it.",
        class: Class::Replace,
        args: &[
            symbol_record("The new definition, same id"),
            remap(),
            opt("confirm", "The symbol_impact digest being confirmed"),
        ],
        mcp: true,
    },
    Def {
        name: "set_product_geometry",
        title: "Set product geometry",
        description: "Attach component geometry (mm, schema ecad.component-geometry/1) to a product as its geometry asset, replacing the previous one. With fields: yes, the product's width, height, depth, clearances, cut-out and mounting are set where the geometry states them; nothing missing is invented. Installed equipment keeps its position.",
        class: Class::Edit,
        args: &[
            text("product", "The product"),
            Arg {
                name: "record",
                kind: Kind::Structured(GEOMETRY),
                required: true,
                description: "The component geometry",
            },
            Arg {
                name: "fields",
                kind: YES_NO,
                required: false,
                description: "Also set the product fields it states (default no)",
            },
        ],
        mcp: true,
    },
];

pub(super) fn contains(name: &str) -> bool {
    DEFS.iter().any(|d| d.name == name)
}

fn decode<T: serde::de::DeserializeOwned>(args: &Value, key: &str) -> Result<T, String> {
    serde_json::from_value(args.get(key).cloned().unwrap_or(Value::Null)).map_err(|e| format!("invalid {key}: {e}"))
}

fn remap_of(args: &Value) -> Result<BTreeMap<String, String>, String> {
    match args.get("remap") {
        None => Ok(BTreeMap::new()),
        Some(_) => decode(args, "remap"),
    }
}

fn symbol<'a>(p: &'a Project, id: &str) -> Result<&'a SymbolDef, String> {
    p.symbol(&SymbolId::new(id)).map_err(|e| e.to_string())
}

/// Which drawings use a symbol (live functions; stored generated pages are in the impact).
fn users(p: &Project, id: &SymbolId) -> Vec<Value> {
    let mut v: Vec<Value> = p
        .functions
        .values()
        .filter(|f| &f.symbol == id)
        .map(|f| {
            let page = p.pages.get(&f.page).map(|pg| pg.name.clone()).unwrap_or_default();
            let device = p.full_designation(f.device);
            json!({ "function": f.id, "device": device, "page": page })
        })
        .collect();
    v.sort_by_key(|x| (x["page"].as_str().unwrap_or("").to_owned(), x["device"].as_str().unwrap_or("").to_owned()));
    v
}

/// A warning when applying would invalidate an approved open modification package.
pub(super) fn approval_warning(ctx: &Context) -> Option<String> {
    let dir = ctx.dir.as_deref()?;
    let packages = ecad_project::lifecycle::packages(dir).ok()?;
    let open = packages.iter().find(|p| p.status.is_open())?;
    (open.status == ecad_project::lifecycle::PackageStatus::Approved && open.approval.is_some()).then(|| {
        format!(
            "applying changes the engineering state: the approval of package {} ({}) no longer applies",
            open.id, open.title
        )
    })
}

fn impact_json(i: &SymbolImpact, ctx: &Context) -> Value {
    let mut v = serde_json::to_value(i).unwrap_or(Value::Null);
    v["summary"] = json!(i.summary());
    if let (Some(w), true) = (approval_warning(ctx), i.in_use)
        && let Some(a) = v["warnings"].as_array_mut()
    {
        a.push(json!(w));
    }
    v
}

pub(super) fn query(ctx: &Context, p: &Project, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "symbol_details" => {
            let def = symbol(p, req(args, "symbol")?)?;
            Ok(json!({
                "symbol": def,
                "checks": def.check(),
                "used_by": users(p, &def.id),
            }))
        }
        "symbol_impact" => {
            let def: SymbolDef = decode(args, "record")?;
            Ok(impact_json(&impact(p, &def, &remap_of(args)?), ctx))
        }
        "product_geometry" => {
            let id = super::products::find_product(p, req(args, "product")?)?;
            let part = p.parts.get(&id).ok_or("no such product")?;
            let g = p.product_geometry(id)?;
            Ok(json!({
                "product": part.label(),
                "asset": part.geometry_asset(),
                "geometry": g,
                "unresolved": g.as_ref().map_or_else(|| vec!["no component geometry".to_owned()], ComponentGeometry::unresolved),
                "fields": g.as_ref().map(ComponentGeometry::product_fields),
            }))
        }
        "preview_geometry_import" => {
            let file = req(args, "file")?;
            let bytes = read_file(file)?;
            let scale = args.get("scale").and_then(Value::as_f64);
            let imported = crate::geometry_import::import(&bytes, &file_name(file), scale)?;
            Ok(
                json!({ "report": imported.report, "summary": imported.report.summary(), "shapes": imported.items.len() }),
            )
        }
        other => Err(format!("unknown query `{other}`")),
    }
}

fn file_name(path: &str) -> String {
    std::path::Path::new(path).file_name().map_or_else(|| path.to_owned(), |n| n.to_string_lossy().into_owned())
}

/// A file a person named, refused above the importer's size limit before reading it all.
pub(crate) fn read_file(path: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let limit = ecad_view::import::MAX_FILE as u64;
    let over_limit = |size| format!("{path}: {size} bytes, over the {limit} byte limit");
    let inspect = |meta: std::fs::Metadata| {
        if !meta.is_file() {
            Err(format!("{path}: not a file"))
        } else if meta.len() > limit {
            Err(over_limit(meta.len()))
        } else {
            Ok(())
        }
    };
    let io = |e| format!("{path}: {e}");
    inspect(std::fs::metadata(path).map_err(io)?)?;
    let file = std::fs::File::open(path).map_err(io)?;
    inspect(file.metadata().map_err(io)?)?;
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).map_err(io)?;
    if bytes.len() as u64 > limit {
        return Err(over_limit(bytes.len() as u64));
    }
    Ok(bytes)
}

pub(super) fn lower(ctx: &Context, p: &Project, name: &str, args: &Value) -> Result<(Vec<Command>, Value), String> {
    match name {
        "duplicate_symbol" => {
            let mut def = symbol(p, req(args, "symbol")?)?.clone();
            def.id = SymbolId::new(req(args, "id")?);
            super::records::check_new_symbol(p, &def)?;
            Ok((vec![Command::AddSymbol(def.clone())], json!({ "symbol": def.id.0 })))
        }
        "update_symbol" => {
            let def: SymbolDef = decode(args, "record")?;
            let remap = remap_of(args)?;
            let i = impact(p, &def, &remap);
            if !i.unresolved.is_empty() {
                return Err(format!("{}: {}", i.summary(), i.unresolved.join("; ")));
            }
            if i.consequential && s(args, "confirm") != Some(i.digest.as_str()) {
                return Err(format!(
                    "{}: it changes connection points drawings use; preview it with symbol_impact and confirm digest {}",
                    i.summary(),
                    i.digest
                ));
            }
            let v = impact_json(&i, ctx);
            Ok((vec![Command::UpdateSymbol { symbol: def, remap }], v))
        }
        "set_product_geometry" => {
            let id = super::products::find_product(p, req(args, "product")?)?;
            let mut part = p.parts.get(&id).cloned().ok_or("no such product")?;
            let record = args.get("record").ok_or("`record` is needed")?;
            let bytes = serde_json::to_vec(record).map_err(|e| e.to_string())?;
            let g = ComponentGeometry::from_bytes(&bytes)?;
            g.validate()?;
            let canonical = g.to_bytes()?;
            let object = Object::new(canonical.clone());
            let provenance = ctx.provenance(Origin::Entered, "");
            part.assets.retain(|a| a.role != component::ROLE);
            part.assets.push(Asset {
                role: component::ROLE.into(),
                name: format!("{}.geometry.json", part.id.0),
                sha256: object.name(),
                size: canonical.len() as u64,
            });
            part.provenance.insert("assets".into(), provenance.clone());
            let fields = g.product_fields();
            let mut set = Vec::new();
            if s(args, "fields") == Some("yes") {
                let mut put = |key: &str, changed: bool| {
                    if changed {
                        set.push(key.to_owned());
                    }
                };
                if let Some(w) = fields.width {
                    put("width", part.width != Some(w));
                    part.width = Some(w);
                }
                if let Some(h) = fields.height {
                    put("height", part.height != Some(h));
                    part.height = Some(h);
                }
                if let Some(d) = fields.depth {
                    put("depth", part.depth != Some(d));
                    part.depth = Some(d);
                }
                if let Some(c) = fields.clearances {
                    put("clearances", part.clearances.as_ref() != Some(&c));
                    part.clearances = Some(c);
                }
                if let Some(c) = fields.cutout.clone() {
                    put("cutout", part.cutout.as_ref() != Some(&c));
                    part.cutout = Some(c);
                }
                if let Some(m) = fields.mounting.clone() {
                    put("mounting", part.mounting.as_ref() != Some(&m));
                    part.mounting = Some(m);
                }
                for key in &set {
                    part.provenance.insert(key.clone(), provenance.clone());
                }
            }
            part.tidy();
            let cmds = vec![Command::AddObjects(BTreeMap::from([(object.name(), object)])), Command::UpdatePart(part)];
            let mut after = Box::new(p.clone());
            after.apply(Command::Batch(cmds.clone())).map_err(|e| e.to_string())?;
            let consequences = p.product_consequences(&after);
            if !consequences.is_empty() {
                return Err(format!(
                    "{}: revise it with revise_product, which a person reviews",
                    consequences.join("; ")
                ));
            }
            let mut layout = Vec::new();
            for d in p.devices.values().filter(|d| d.parts.iter().any(|r| r.product == id)) {
                layout.extend(p.replacement_layout_notes(d.id, &after));
            }
            let mut warnings = fields.notes.clone();
            warnings.extend(approval_warning(ctx));
            Ok((
                cmds,
                json!({
                    "product": p.parts[&id].label(),
                    "sha256": component_digest(&canonical),
                    "fields_set": set,
                    "unresolved": g.unresolved(),
                    "layout": layout,
                    "warnings": warnings,
                }),
            ))
        }
        other => Err(format!("unknown operation `{other}`")),
    }
}

fn component_digest(bytes: &[u8]) -> String {
    Object::new(bytes.to_vec()).name()
}

#[cfg(test)]
mod tests;
