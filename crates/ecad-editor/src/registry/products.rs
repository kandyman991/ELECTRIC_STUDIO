//! Product and library entries (M9): the project's products, the components libraries it uses,
//! taking and refreshing pinned copies, user-created products, verification, and product
//! replacement with explicit terminal reconciliation.
//!
//! - Taking and refreshing read the project's own libraries ([`crate::library::Context`]);
//!   no client names a folder.
//! - Verification and completion are a person's acts ([`Class::Verify`]): assistants can't,
//!   and trusted automation can't apply them with `--apply`.
//! - Replacement and terminal reconciliation ([`Class::Replace`]) are applied only after a
//!   person reviewed the terminal mapping (the app's review panel), never by automation alone.

use super::{Arg, Class, Def, Kind, opt, req, s, text};
use crate::library::Context;
use crate::script::find_device;
use ecad_model::catalogue::{refresh, take};
use ecad_model::product::{
    Choice, Clearances, Completeness, FunctionKind, Mounting, Object, Origin, ProductFunction, ProductKind, Relation,
    RelationKind, Spec, Verification, parse_spec, spec_def,
};
use ecad_model::{Command, Part, PartRef, ProductId, Project, TerminalId};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const YES_NO: Kind = Kind::OneOf(&["yes", "no"]);
const KINDS: Kind = Kind::OneOf(&["commercial", "generic", "custom"]);

pub(super) const DEFS: &[Def] = &[
    Def {
        name: "list_products",
        title: "List products",
        description: "The project's products: id, kind, complete or placeholder, the library revision each is pinned to, unverified data, warnings and the devices using it. Optionally only those matching a search.",
        class: Class::Query,
        args: &[opt("search", "Words to find in number, description, class, manufacturer or code")],
        mcp: true,
    },
    Def {
        name: "product_details",
        title: "Product details",
        description: "One of the project's products: every field with its provenance and whether a person verified it, technical data (unparsed and unknown values flagged), functions and terminals, relations, assets and their presence, its pin.",
        class: Class::Query,
        args: &[text("product", "The product: its number, code or id:<UUID>")],
        mcp: true,
    },
    Def {
        name: "unresolved_selections",
        title: "Unresolved selections",
        description: "Devices whose product is generic or a placeholder (to be selected), terminals left unmatched by a replacement, and missing objects: what blocks release.",
        class: Class::Query,
        args: &[],
        mcp: true,
    },
    Def {
        name: "library_search",
        title: "Search the libraries",
        description: "Search the project's components libraries (in order of preference) by number, alias, description, class, manufacturer or code.",
        class: Class::Query,
        args: &[text("query", "Words to find"), opt("library", "Only this library (name, id or position)")],
        mcp: true,
    },
    Def {
        name: "library_product",
        title: "Library product",
        description: "One product of the project's libraries, its current revision and whether the project has a copy (and at which revision).",
        class: Class::Query,
        args: &[text("product", "Its number, code or id:<UUID>"), opt("library", "The library (name, id or position)")],
        mcp: true,
    },
    Def {
        name: "preview_refresh",
        title: "Preview refresh",
        description: "Compare a product's project copy three ways with its library: base the pinned revision, the project's edits, the library's current revision. Fields only the library changed update; project edits are kept; both changed are conflicts to decide.",
        class: Class::Query,
        args: &[text("product", "The project's product")],
        mcp: true,
    },
    Def {
        name: "preview_replacement",
        title: "Preview replacement",
        description: "Preview replacing a device's product: the proposed terminal mapping (by designation, then function), terminals without a match (with their wires, drawings and PLC assignment), new terminals, compatibility findings and compatible alternatives.",
        class: Class::Query,
        args: &[
            text("device", "The device, like -K1"),
            text("product", "The new product: a project product, or a library product"),
            opt("from", "Which of the device's products is replaced (when it has several)"),
            opt("library", "Look the product up in this library"),
            opt("mapping", "A person's mapping: `A1=A1 13=23 21=` (empty: no match)"),
        ],
        mcp: true,
    },
    Def {
        name: "take_product",
        title: "Take product",
        description: "Copy a library product into the project, pinned to its current immutable revision (kept in the project's objects, with its assets). The project stays self-contained.",
        class: Class::Import,
        args: &[
            text("product", "The library product: number, code or id:<UUID>"),
            opt("library", "The library (name, id or position)"),
        ],
        mcp: true,
    },
    Def {
        name: "refresh_product",
        title: "Refresh product",
        description: "Update a product's project copy from its library three ways (see preview_refresh), deciding each conflict; pinned to the library's current revision. A refresh can change what devices use (terminals, classification), so a person reviews it: terminals it leaves without a match stay, flagged, until reconciled.",
        class: Class::Replace,
        args: &[
            text("product", "The project's product"),
            opt("choices", "Conflict decisions: `description=library code=project`"),
        ],
        mcp: true,
    },
    Def {
        name: "create_product",
        title: "Create product",
        description: "A user-created product in the project: generic (a maker-independent definition to design with, always a placeholder), custom (a placeholder until a person marks it complete) or commercial. Values entered are unverified until a person verifies them. Nothing is defaulted.",
        class: Class::Edit,
        args: &[
            Arg { name: "kind", kind: KINDS, required: true, description: "commercial, generic or custom" },
            opt("number", "Order number (a commercial product needs one)"),
            opt("manufacturer", "Manufacturer"),
            opt("description", "What it is"),
            opt("code", "The company's own article code (a complete custom product needs one)"),
            opt("class", "Product class, e.g. contactor, enclosure, or an ETIM class"),
            Arg { name: "mechanical", kind: YES_NO, required: false, description: "Purely mechanical (no terminals)" },
            opt("functions", "Functions and terminals: `coil:A1-A2 no:13-14 nc:21-22`"),
            opt("specs", "Technical values: `rated_current=9 A coil_voltage=24 V`"),
            opt("realises", "The generic product it realises"),
            opt("id", "Its id (a UUID); a new one if omitted"),
        ],
        mcp: true,
    },
    Def {
        name: "edit_product",
        title: "Edit product",
        description: "Change one field of a project product (number, manufacturer, description, code, class, width, height, depth, contacts, mounting, mechanical, safety, functions, clearances, cutout (`round 22.5`, `rect 45x45 holes x,y,d …`), realises, spec:<key>, relation:<kind>). The value is entered data, unverified; a verification of the old value no longer applies. Empty clears. A change to what devices use (their terminals, a used product's classification) is refused here: revise_product.",
        class: Class::Edit,
        args: &[
            text("product", "The product"),
            text("field", "The field"),
            text("value", "Its new value; empty clears it"),
        ],
        mcp: true,
    },
    Def {
        name: "revise_product",
        title: "Revise product in use",
        description: "Change a field of a product devices use where it changes what they use: its terminal pattern (functions, contacts), kind, class, safety, mechanical or realised definition. Previewed with every device it affects; terminals left without a match stay, flagged, until reconciled. A person reviews it.",
        class: Class::Replace,
        args: &[
            text("product", "The product"),
            text("field", "The field"),
            text("value", "Its new value; empty clears it"),
        ],
        mcp: true,
    },
    Def {
        name: "remove_device_product",
        title: "Remove product from device",
        description: "Remove a product from a device (or fewer of it). The device stays, with its terminals: those no product has any more stay, flagged, until reconciled. Removing the device's selected product clears its selection. A person reviews it.",
        class: Class::Replace,
        args: &[
            text("device", "The device, like -K1"),
            text("product", "The device's product"),
            Arg {
                name: "quantity",
                kind: Kind::Number,
                required: false,
                description: "How many to remove (all if omitted)",
            },
        ],
        mcp: true,
    },
    Def {
        name: "verify_product",
        title: "Verify product data",
        description: "A person's verification of a product's current values (named fields, or all): recorded with who, when and the value checked. Never an assistant's act.",
        class: Class::Verify,
        args: &[
            text("product", "The product"),
            text("fields", "Field keys separated by spaces, or `all`"),
            opt("note", "A note"),
        ],
        mcp: true,
    },
    Def {
        name: "complete_product",
        title: "Mark custom product complete",
        description: "A person marks a custom product complete (it needs its article code): it stops being a placeholder. Never an assistant's act.",
        class: Class::Verify,
        args: &[text("product", "The custom product"), opt("note", "A note")],
        mcp: true,
    },
    Def {
        name: "set_verification_policy",
        title: "Set verification policy",
        description: "Which product data a release needs a person to have verified, by origin: imported, suggested, entered (typed, or of unknown origin). Everything a safety-related device's products carry is always required, whatever the policy. A person's act.",
        class: Class::Verify,
        args: &[
            Arg { name: "imported", kind: YES_NO, required: false, description: "Imported data needs verifying" },
            Arg { name: "suggested", kind: YES_NO, required: false, description: "Suggested data needs verifying" },
            Arg { name: "entered", kind: YES_NO, required: false, description: "Entered data needs verifying" },
        ],
        mcp: false,
    },
    Def {
        name: "replace_product",
        title: "Replace product",
        description: "Select or replace a device's product, keeping the device (id, tag, section, location, drawings, wires, PLC assignments, layout). Mapped terminals keep their ids; terminals without a match stay, flagged, until reconciled. Incompatible products are refused unless accepted explicitly. Applied after a person reviews the mapping.",
        class: Class::Replace,
        args: &[
            text("device", "The device, like -K1"),
            text("product", "The new product: a project product, or a library product (taken with it)"),
            opt("from", "Which of the device's products is replaced (when it has several)"),
            opt("library", "Look the product up in this library"),
            opt("mapping", "The confirmed mapping where it differs from the proposal: `A1=A1 13=23 21=`"),
            Arg {
                name: "accept_incompatible",
                kind: YES_NO,
                required: false,
                description: "Replace despite compatibility findings",
            },
        ],
        mcp: true,
    },
    Def {
        name: "reconcile_terminal",
        title: "Reconcile terminal",
        description: "Settle a terminal a replacement left unmatched: map it to a terminal of the new product (it keeps its id, wires and drawings), or accept it as it is.",
        class: Class::Replace,
        args: &[
            text("device", "The device, like -K1"),
            text("terminal", "The terminal's designation, or id:<UUID>"),
            Arg { name: "action", kind: Kind::OneOf(&["map", "accept"]), required: true, description: "map or accept" },
            opt("to", "The new designation (for map)"),
        ],
        mcp: true,
    },
    Def {
        name: "add_device_product",
        title: "Add product to device",
        description: "Add a product to a device beside the ones it has (an accessory: an auxiliary block, a marker), or more of one it has. A device's first product is selected with replace_product; an accessory that leaves a wired terminal without a match is refused here.",
        class: Class::Edit,
        args: &[
            text("device", "The device, like -K1"),
            text("product", "The project's product"),
            Arg { name: "quantity", kind: Kind::Number, required: false, description: "How many (1 if omitted)" },
        ],
        mcp: true,
    },
    Def {
        name: "add_location_product",
        title: "Add product to location",
        description: "Put a product (an enclosure, a plate, a rail, glands) in a location: it is counted in the BOM under the location.",
        class: Class::Edit,
        args: &[
            text("location", "The location, e.g. +CAB"),
            text("product", "The project's product"),
            Arg { name: "quantity", kind: Kind::Number, required: false, description: "How many (1 if omitted)" },
        ],
        mcp: true,
    },
    Def {
        name: "link_panel_products",
        title: "Link layout items to products",
        description: "Migrate the layouts' rails and ducts from part numbers to product ids (M9): each item whose number names exactly one project product is linked to it; quantities, positions, lengths and the number kept. Refused while a number names products of two makers: link each such item with item= and product=. Items whose number names no product are listed and left.",
        class: Class::Edit,
        args: &[opt("item", "One layout item's id (with product)"), opt("product", "The product to link that item to")],
        mcp: true,
    },
    Def {
        name: "use_library",
        title: "Use library",
        description: "List a components library for the project (its folder, relative to the project or absolute), at a place in the order of preference.",
        class: Class::Edit,
        args: &[
            text("id", "The library's id"),
            text("name", "The library's name"),
            text("path", "The library's folder"),
            Arg {
                name: "position",
                kind: Kind::Number,
                required: false,
                description: "1 for the preferred; last if omitted",
            },
        ],
        mcp: false,
    },
];

pub(super) fn is_product(name: &str) -> bool {
    DEFS.iter().any(|d| d.name == name)
}

/// A product or library entry of the registry (the library panel's operations).
pub fn is_product_op(name: &str) -> bool {
    is_product(name)
}

/// The one project product a reference names (M9, F01): its id (`id:<UUID>`), number, code,
/// manufacturer-qualified label (`Example EX-CT-9`) or a number it is known by; every reading is
/// collected and an ambiguous reference refused.
pub fn find_product(p: &Project, reference: &str) -> Result<ProductId, String> {
    ecad_model::catalogue::resolve_product(p.parts.values(), reference).map_err(|e| match e {
        ecad_model::catalogue::Lookup::NotFound(m) => format!("the project: {m}"),
        ecad_model::catalogue::Lookup::Ambiguous(m) => m,
    })
}

fn summary(p: &Project, part: &Part) -> Value {
    let users: Vec<String> = p
        .devices
        .values()
        .filter(|d| d.parts.iter().any(|r| r.product == part.id))
        .map(|d| p.full_designation(d.id))
        .collect();
    json!({
        "id": part.id.0, "label": part.label(), "number": part.number, "manufacturer": part.manufacturer,
        "description": part.description, "kind": part.kind.name(),
        "complete": part.completeness() == Completeness::Complete,
        "placeholder": match part.completeness() { Completeness::Placeholder(w) => Value::String(w), Completeness::Complete => Value::Null },
        "mechanical": part.mechanical,
        "pinned": part.pin.as_ref().map(|pin| json!({ "library": pin.library.0, "library_name": pin.library_name, "revision": pin.revision })),
        "unverified": part.unverified().into_iter().map(|(f, o)| json!({ "field": f, "origin": o })).collect::<Vec<_>>(),
        "warnings": part.warnings(),
        "users": users,
    })
}

fn details(p: &Project, part: &Part) -> Value {
    let mut v = summary(p, part);
    let fields: Vec<Value> = part
        .fields()
        .into_iter()
        .map(|(k, value)| {
            json!({
                "field": k, "value": value,
                "provenance": part.provenance.get(&k),
                "verified": part.is_verified(&k).then(|| part.verified.get(&k)),
            })
        })
        .collect();
    v["fields"] = json!(fields);
    v["terminal_pattern"] = json!(part.terminal_pattern());
    v["assets"] = json!(part
        .assets
        .iter()
        .map(|a| json!({ "role": a.role, "name": a.name, "sha256": a.sha256, "present": p.objects.contains_key(&a.sha256) }))
        .collect::<Vec<_>>());
    v["completed"] = json!(part.completed);
    v
}

pub(super) fn query(ctx: &Context, p: &Project, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "list_products" => {
            let words: Vec<String> =
                s(args, "search").unwrap_or("").split_whitespace().map(str::to_lowercase).collect();
            let mut list: Vec<&Part> = p
                .parts
                .values()
                .filter(|x| {
                    let t = format!("{} {} {} {} {}", x.number, x.description, x.class, x.manufacturer, x.code)
                        .to_lowercase();
                    words.iter().all(|w| t.contains(w.as_str()))
                })
                .collect();
            list.sort_by(|a, b| a.key().cmp(&b.key()).then(a.id.cmp(&b.id)));
            Ok(
                json!({ "products": list.into_iter().map(|x| summary(p, x)).collect::<Vec<_>>(), "libraries": libraries(ctx) }),
            )
        }
        "product_details" => {
            let id = find_product(p, req(args, "product")?)?;
            let part = p.parts.get(&id).ok_or("no such product")?;
            Ok(details(p, part))
        }
        "unresolved_selections" => Ok(json!({
            "unresolved": p.unresolved_selections().into_iter().map(|u| json!({
                "device": u.designation, "device_id": u.device.0, "product": u.product.0, "why": u.why,
            })).collect::<Vec<_>>(),
            "unreconciled_terminals": p.unreconciled_terminals().into_iter().map(|(d, t, des)| json!({
                "device": d, "terminal": t.0, "designation": des,
            })).collect::<Vec<_>>(),
            "missing_objects": p.missing_objects().into_iter().map(|(prod, what)| json!({ "product": prod, "object": what })).collect::<Vec<_>>(),
            "unverified": p.unverified_required().into_iter().map(|(prod, f, o)| json!({ "product": prod, "field": f, "origin": o })).collect::<Vec<_>>(),
        })),
        "library_search" => {
            let q = req(args, "query")?;
            let libs: Vec<&ecad_project::library::Library> = match s(args, "library") {
                Some(w) => vec![ctx.library(Some(w))?],
                None => ctx.libraries.iter().collect(),
            };
            let mut hits = Vec::new();
            for (rank, lib) in libs.iter().enumerate() {
                for part in lib.catalogue.search(q, 50) {
                    let copy = p.parts.get(&part.id);
                    hits.push(json!({
                        "library": lib.manifest.name, "preference": rank + 1,
                        "id": part.id.0, "label": part.label(), "description": part.description, "kind": part.kind.name(),
                        "complete": !part.is_placeholder(),
                        "in_project": copy.is_some(),
                    }));
                }
            }
            Ok(json!({ "hits": hits, "problems": ctx.problems }))
        }
        "library_product" => {
            let (lib, id) = ctx.find(s(args, "library"), req(args, "product")?)?;
            let (part, revision) = lib.product(id)?;
            let mut v = details(p, part);
            v["library"] = json!(lib.manifest.name);
            v["revision"] = json!(revision);
            v["project_copy"] =
                json!(p.parts.get(&id).map(|c| json!({ "pinned": c.pin.as_ref().map(|x| x.revision.clone()) })));
            Ok(v)
        }
        "preview_refresh" => {
            let r = refresh_plan(ctx, p, req(args, "product")?, &BTreeMap::new())?;
            Ok(json!({
                "product": r.label, "from_revision": r.from_revision, "to_revision": r.to_revision,
                "up_to_date": r.from_revision == r.to_revision,
                "taken": r.merge.taken, "kept": r.merge.kept, "added": r.merge.added,
                "conflicts": r.merge.conflicts.iter().map(|c| json!({ "field": c.field, "base": c.base, "project": c.ours, "library": c.theirs })).collect::<Vec<_>>(),
                "unverified_after": r.unverified,
            }))
        }
        "preview_replacement" => {
            let (_, scratch, plan) = replacement(ctx, p, args)?;
            Ok(plan_json(&scratch, &plan))
        }
        other => Err(format!("unknown query `{other}`")),
    }
}

fn libraries(ctx: &Context) -> Vec<Value> {
    ctx.libraries
        .iter()
        .enumerate()
        .map(|(i, l)| json!({ "preference": i + 1, "name": l.manifest.name, "id": l.id().0, "products": l.manifest.products.len(), "generation": l.manifest.generation }))
        .collect()
}

fn plan_json(p: &Project, plan: &ecad_model::replace::ReplacementPlan) -> Value {
    let label = |id: ProductId| p.parts.get(&id).map(Part::label).unwrap_or_default();
    let requirement_issues = p.requirement_product_issues(plan.device, plan.to);
    let issues: Vec<_> = plan.issues.iter().chain(&requirement_issues).collect();
    json!({
        "device": plan.designation, "device_id": plan.device.0,
        "from": plan.from.map(label).unwrap_or_default(), "to": label(plan.to),
        "matches": plan.matches.iter().map(|m| json!({
            "terminal": m.terminal.0, "designation": m.designation, "to": m.to, "by": m.by,
            "wires": m.wires, "drawn": m.drawn, "plc": m.plc,
        })).collect::<Vec<_>>(),
        "unmatched": plan.unmatched().iter().map(|m| m.designation.clone()).collect::<Vec<_>>(),
        "new_terminals": plan.new_terminals,
        "issues": issues,
        "compatible": plan.compatible() && requirement_issues.is_empty(),
        "alternatives": plan.alternatives.iter().copied()
            .filter(|id| p.requirement_product_issues(plan.device, *id).is_empty())
            .map(label).collect::<Vec<_>>(),
        "weakens_safety": plan.weakens_safety,
    })
}

/// The commands that take a library product into `p`: its revision and assets as objects, the
/// pinned copy.
fn take_commands(
    ctx: &Context,
    p: &Project,
    library: Option<&str>,
    reference: &str,
) -> Result<(Vec<Command>, ProductId), String> {
    let (lib, id) = ctx.find(library, reference)?;
    if p.parts.contains_key(&id) {
        return Err(format!("{} is already in the project: refresh it instead", p.parts[&id].label()));
    }
    let (part, revision) = lib.product(id)?;
    let mut objects = BTreeMap::new();
    objects.insert(revision.to_owned(), Object::new(lib.object(revision).map_err(|e| e.to_string())?));
    for a in &part.assets {
        objects.insert(a.sha256.clone(), Object::new(lib.object(&a.sha256).map_err(|e| e.to_string())?));
    }
    let copy = take(&lib.catalogue, part, revision);
    Ok((vec![Command::AddObjects(objects), Command::AddPart(copy)], id))
}

fn refresh_plan(
    ctx: &Context,
    p: &Project,
    reference: &str,
    choices: &BTreeMap<String, Choice>,
) -> Result<ecad_model::catalogue::Refresh, String> {
    let id = find_product(p, reference)?;
    let ours = p.parts.get(&id).ok_or("no such product")?;
    let pin = ours.pin.as_ref().ok_or_else(|| format!("{} was not taken from a library", ours.label()))?;
    let lib = ctx.libraries.iter().find(|l| l.id() == pin.library).ok_or_else(|| {
        format!(
            "{} comes from library {}, which the project doesn't list or couldn't open",
            ours.label(),
            pin.library_name
        )
    })?;
    let base = p.pinned_revision(id)?;
    let (theirs, revision) = lib.product(id)?;
    refresh(ours, &base, theirs, revision, choices)
}

fn parse_choices(text: &str) -> Result<BTreeMap<String, Choice>, String> {
    let mut out = BTreeMap::new();
    for item in text.split_whitespace() {
        let (f, c) = item.split_once('=').ok_or_else(|| format!("`{item}`: write <field>=library|project"))?;
        let choice = match c {
            "library" | "theirs" => Choice::Theirs,
            "project" | "ours" => Choice::Ours,
            other => return Err(format!("`{other}`: library or project")),
        };
        out.insert(f.to_owned(), choice);
    }
    Ok(out)
}

/// The replacement's scratch project (with the product taken, when it came from a library),
/// its commands so far, and the plan.
fn replacement(
    ctx: &Context,
    p: &Project,
    args: &Value,
) -> Result<(Vec<Command>, Project, ecad_model::replace::ReplacementPlan), String> {
    let device = find_device(p, req(args, "device")?)?;
    let reference = req(args, "product")?;
    let mut scratch = p.clone();
    let mut cmds = Vec::new();
    // A reference the project resolves is the project's product; one it finds ambiguous is
    // refused, never looked up in a library instead (F01).
    let local = if s(args, "library").is_some() {
        Err(ecad_model::catalogue::Lookup::NotFound(String::new()))
    } else {
        ecad_model::catalogue::resolve_product(p.parts.values(), reference)
    };
    let to = match local {
        Ok(id) => id,
        Err(ecad_model::catalogue::Lookup::Ambiguous(m)) => return Err(m),
        Err(ecad_model::catalogue::Lookup::NotFound(_)) => {
            let (take, id) = take_commands(ctx, p, s(args, "library"), reference)?;
            for c in &take {
                scratch.apply(c.clone()).map_err(|e| e.to_string())?;
            }
            cmds.extend(take);
            id
        }
    };
    let from = s(args, "from").map(|f| find_product(p, f)).transpose()?;
    let mut person: BTreeMap<TerminalId, Option<String>> = BTreeMap::new();
    for item in s(args, "mapping").unwrap_or("").split_whitespace() {
        let (t, to) = item.split_once('=').ok_or_else(|| format!("`{item}`: write <terminal>=<new designation>"))?;
        let t = terminal(&scratch, device, t)?;
        person.insert(t, (!to.trim().is_empty()).then(|| to.trim().to_owned()));
    }
    let plan = scratch.plan_replacement(device, from, to, &person).map_err(|e| e.to_string())?;
    Ok((cmds, scratch, plan))
}

fn terminal(p: &Project, device: ecad_model::DeviceId, text: &str) -> Result<TerminalId, String> {
    let t = text.trim();
    if let Some(id) = t.strip_prefix("id:").and_then(|u| uuid::Uuid::parse_str(u).ok()) {
        return p
            .terminals
            .get(&TerminalId(id))
            .filter(|e| e.device == device)
            .map(|e| e.id)
            .ok_or_else(|| format!("no terminal {t} on that device"));
    }
    let hits: Vec<TerminalId> =
        p.terminals.values().filter(|e| e.device == device && e.designation == t).map(|e| e.id).collect();
    match hits.as_slice() {
        [one] => Ok(*one),
        [] => Err(format!("the device has no terminal `{t}`")),
        _ => Err(format!("the device has several terminals `{t}`: name one by id:<UUID>")),
    }
}

fn entered(ctx: &Context) -> ecad_model::product::Provenance {
    ctx.provenance(Origin::Entered, "")
}

/// `coil:A1-A2 no:13-14 nc:21-22 di:I0@iec.plc_di`
fn parse_functions(text: &str) -> Result<Vec<ProductFunction>, String> {
    text.split_whitespace()
        .map(|item| {
            let (kind, rest) = item
                .split_once(':')
                .ok_or_else(|| format!("`{item}`: write <function>:<terminals>, e.g. coil:A1-A2"))?;
            let kind = FunctionKind::parse(kind).ok_or_else(|| {
                format!("`{kind}` isn't a function (coil, no, nc, co, main, protection, di, do, supply, other)")
            })?;
            let (terminals, symbol) = match rest.split_once('@') {
                Some((t, sym)) => (t, Some(ecad_model::SymbolId::new(sym))),
                None => (rest, None),
            };
            let terminals: Vec<String> =
                terminals.split(['-', ',']).map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned).collect();
            if terminals.is_empty() {
                return Err(format!("`{item}`: no terminals"));
            }
            Ok(ProductFunction { kind, terminals, symbol, description: String::new() })
        })
        .collect()
}

fn set_spec(part: &mut Part, key: &str, raw: &str) -> Result<String, String> {
    let def = spec_def(key).ok_or_else(|| format!("`{key}` isn't a known technical value"))?;
    part.specs.retain(|s| s.name != key);
    if !raw.trim().is_empty() {
        let value = parse_spec(def, raw, ecad_model::product::Decimal::Auto);
        part.specs.push(Spec { name: key.to_owned(), unknown: false, raw: raw.trim().to_owned(), value });
        part.specs.sort_by(|a, b| a.name.cmp(&b.name));
    }
    Ok(format!("spec/{key}"))
}

fn mm(value: &str) -> Result<Option<f64>, String> {
    let v = value.trim().trim_end_matches("mm").trim();
    if v.is_empty() {
        return Ok(None);
    }
    ecad_model::product::parse_number(v, ecad_model::product::Decimal::Auto)
        .filter(|x| *x > 0.0)
        .map(Some)
        .ok_or_else(|| format!("`{value}` isn't a size in mm"))
}

/// Set one field of `part` as entered; returns the field key. `find` names the products a
/// relation or a realised definition refers to (the project's, or a library's).
fn set_field(
    find: &dyn Fn(&str) -> Result<ProductId, String>,
    part: &mut Part,
    field: &str,
    value: &str,
) -> Result<String, String> {
    let v = value.trim();
    let yes = || match v {
        "yes" | "true" => Ok(true),
        "no" | "false" | "" => Ok(false),
        other => Err(format!("`{other}`: yes or no")),
    };
    Ok(match field {
        "number" => {
            part.number = v.into();
            "number".into()
        }
        "manufacturer" => {
            part.manufacturer = v.into();
            part.manufacturer_id = None;
            "manufacturer".into()
        }
        "description" => {
            part.description = v.into();
            "description".into()
        }
        "code" => {
            part.code = v.into();
            "code".into()
        }
        "class" => {
            part.class = v.into();
            "class".into()
        }
        "width" | "height" | "depth" => {
            let x = mm(v)?;
            match field {
                "width" => part.width = x,
                "height" => part.height = x,
                _ => part.depth = x,
            }
            field.into()
        }
        "contacts" => {
            part.contacts = ecad_model::parts::parse_blocks(v).map_err(|b| format!("`{b}` isn't a contact block"))?;
            "contacts".into()
        }
        "mounting" => {
            part.mounting = Mounting::parse(v);
            "mounting".into()
        }
        "mechanical" => {
            part.mechanical = yes()?;
            "mechanical".into()
        }
        "safety" => {
            part.safety = yes()?;
            "safety".into()
        }
        "functions" => {
            part.functions = if v.is_empty() { Vec::new() } else { parse_functions(v)? };
            "functions".into()
        }
        "cutout" => {
            part.cutout = if v.is_empty() { None } else { Some(ecad_model::product::Cutout::parse(v)?) };
            "cutout".into()
        }
        "clearances" => {
            let mut c = Clearances::default();
            for item in v.split_whitespace() {
                let (side, n) = item.split_once('=').ok_or_else(|| format!("`{item}`: write top=50"))?;
                let n = mm(n)?;
                match side {
                    "top" => c.top = n,
                    "bottom" => c.bottom = n,
                    "left" => c.left = n,
                    "right" => c.right = n,
                    "front" => c.front = n,
                    other => return Err(format!("`{other}`: top, bottom, left, right or front")),
                }
            }
            part.clearances = (!v.is_empty()).then_some(c);
            "clearances".into()
        }
        "realises" => {
            part.realises = if v.is_empty() { None } else { Some(find(v)?) };
            "realises".into()
        }
        f if f.starts_with("spec:") => set_spec(part, &f[5..], v)?,
        f if f.starts_with("relation:") => {
            let kind = RelationKind::parse(&f[9..])
                .ok_or_else(|| format!("`{}`: accessory, compatible, replaces or variant", &f[9..]))?;
            part.relations.retain(|r| r.kind != kind);
            for r in v.split_whitespace() {
                part.relations.push(Relation { kind, product: find(r)? });
            }
            part.relations.sort();
            "relations".into()
        }
        other => return Err(format!("`{other}` isn't a field you can edit")),
    })
}

pub(super) fn command(ctx: &Context, p: &Project, name: &str, args: &Value) -> Result<(Vec<Command>, Value), String> {
    match name {
        "take_product" => {
            let (cmds, id) = take_commands(ctx, p, s(args, "library"), req(args, "product")?)?;
            Ok((cmds, json!({ "product": id.0 })))
        }
        "refresh_product" => {
            let choices = parse_choices(s(args, "choices").unwrap_or(""))?;
            let r = refresh_plan(ctx, p, req(args, "product")?, &choices)?;
            if r.from_revision == r.to_revision {
                return Err(format!("{} is already at its library's current revision", r.label));
            }
            let Some(result) = r.result.clone() else {
                let open: Vec<String> = r
                    .merge
                    .conflicts
                    .iter()
                    .filter(|c| !choices.contains_key(&c.field))
                    .map(|c| c.field.clone())
                    .collect();
                return Err(format!(
                    "{} conflicts to decide (choices `<field>=library|project`): {}",
                    open.len(),
                    open.join(", ")
                ));
            };
            let pin = result.pin.clone().ok_or("no pin")?;
            let lib = ctx.libraries.iter().find(|l| l.id() == pin.library).ok_or("library gone")?;
            let mut objects = BTreeMap::new();
            objects.insert(pin.revision.clone(), Object::new(lib.object(&pin.revision).map_err(|e| e.to_string())?));
            for a in &result.assets {
                if !p.objects.contains_key(&a.sha256) {
                    objects.insert(a.sha256.clone(), Object::new(lib.object(&a.sha256).map_err(|e| e.to_string())?));
                }
            }
            let cmds = vec![Command::AddObjects(objects), Command::UpdatePart(result)];
            let found = consequences(p, &cmds)?;
            Ok((
                cmds,
                json!({ "product": r.label, "taken": r.merge.taken, "kept": r.merge.kept, "unverified_after": r.unverified, "consequences": found }),
            ))
        }
        "create_product" => {
            let part = new_product(args, &|r| find_product(p, r), &entered(ctx))?;
            Ok((vec![Command::AddPart(part.clone())], json!({ "product": part.id.0, "label": part.label() })))
        }
        "edit_product" | "revise_product" => {
            let id = find_product(p, req(args, "product")?)?;
            let mut part = p.parts.get(&id).cloned().ok_or("no such product")?;
            let key = set_field(&|r| find_product(p, r), &mut part, req(args, "field")?, req(args, "value")?)?;
            part.provenance.insert(key.clone(), entered(ctx));
            part.tidy();
            let cmds = vec![Command::UpdatePart(part)];
            let found = consequences(p, &cmds)?;
            if name == "edit_product" && !found.is_empty() {
                return Err(format!("{}: revise it with revise_product, which a person reviews", found.join("; ")));
            }
            Ok((cmds, json!({ "field": key, "consequences": found })))
        }
        "remove_device_product" => {
            let device = find_device(p, req(args, "device")?)?;
            let product = find_product(p, req(args, "product")?)?;
            let d = p.device(device).map_err(|e| e.to_string())?;
            let mut parts = d.parts.clone();
            let at = parts
                .iter()
                .position(|r| r.product == product)
                .ok_or_else(|| format!("{} doesn't use that product", p.full_designation(device)))?;
            match args.get("quantity").map(|_| quantity(args)).transpose()? {
                Some(q) if q < parts[at].quantity => parts[at].quantity -= q,
                _ => {
                    parts.remove(at);
                }
            }
            let mut cmds = vec![Command::SetDeviceParts { id: device, parts: parts.clone() }];
            if d.selection.as_ref().is_some_and(|s| !parts.iter().any(|r| r.product == s.product)) {
                cmds.push(Command::SetSelection { device, selection: None });
            }
            let found = consequences(p, &cmds)?;
            Ok((cmds, json!({ "device": p.full_designation(device), "consequences": found })))
        }
        "verify_product" => {
            let id = find_product(p, req(args, "product")?)?;
            let mut part = p.parts.get(&id).cloned().ok_or("no such product")?;
            let fields =
                verify_fields(&mut part, req(args, "fields")?, s(args, "note").unwrap_or(""), &ctx.actor, &ctx.at)?;
            Ok((vec![Command::UpdatePart(part)], json!({ "verified": fields })))
        }
        "complete_product" => {
            let id = find_product(p, req(args, "product")?)?;
            let mut part = p.parts.get(&id).cloned().ok_or("no such product")?;
            if part.kind != ProductKind::Custom {
                return Err(format!("{} is not a custom product", part.label()));
            }
            if part.code.trim().is_empty() && part.number.trim().is_empty() {
                return Err(format!("{} needs its article code before it is complete", part.label()));
            }
            part.completed = Some(Verification {
                by: ctx.actor.clone(),
                on: ctx.at.clone(),
                note: s(args, "note").unwrap_or("").into(),
                // Bound to the definition as it stands: any later change makes it a
                // placeholder again (F07).
                value: part.definition_hash(),
            });
            Ok((vec![Command::UpdatePart(part)], json!({ "complete": true })))
        }
        "set_verification_policy" => {
            let flag = |k: &str| -> Result<Option<bool>, String> {
                match s(args, k) {
                    None => Ok(None),
                    Some("yes") => Ok(Some(true)),
                    Some("no") => Ok(Some(false)),
                    Some(other) => Err(format!("{k}: `{other}` (yes or no)")),
                }
            };
            let mut policy = p.verification;
            if let Some(v) = flag("imported")? {
                policy.imported = v;
            }
            if let Some(v) = flag("suggested")? {
                policy.suggested = v;
            }
            if let Some(v) = flag("entered")? {
                policy.entered = v;
            }
            Ok((
                vec![Command::SetVerificationPolicy(policy)],
                json!({ "imported": policy.imported, "suggested": policy.suggested, "entered": policy.entered, "safety": "always required" }),
            ))
        }
        "replace_product" => {
            let (mut cmds, scratch, plan) = replacement(ctx, p, args)?;
            let result = plan_json(&scratch, &plan);
            if result["compatible"] == false && s(args, "accept_incompatible") != Some("yes") {
                let issues = result["issues"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("; ");
                return Err(format!(
                    "not compatible: {}; accept explicitly (accept_incompatible) or choose another",
                    issues
                ));
            }
            if plan.from == Some(plan.to)
                && (!scratch.requirements.device_links.contains_key(&plan.device)
                    || scratch.device(plan.device).is_ok_and(|device| {
                        device.selection.as_ref().is_some_and(|selection| selection.product == plan.to)
                    }))
            {
                return Err("the device already uses that product".into());
            }
            cmds.extend(
                scratch
                    .replacement_commands(&plan, s(args, "accept_incompatible") == Some("yes"))
                    .map_err(|e| e.to_string())?,
            );
            // M15E: the device keeps its layout position; what no longer fits there is listed.
            let mut result = result;
            let notes = layout_notes(p, plan.device, &cmds);
            if !notes.is_empty() {
                result["layout"] = serde_json::json!(notes);
            }
            Ok((cmds, result))
        }
        "reconcile_terminal" => {
            let device = find_device(p, req(args, "device")?)?;
            let t = terminal(p, device, req(args, "terminal")?)?;
            let entry = p.terminals.get(&t).ok_or("no such terminal")?;
            let computed = p.unmatched_terminals(device).contains(&t);
            if !entry.unreconciled && !computed {
                return Err(format!("{} is not waiting for reconciliation", entry.designation));
            }
            let mut cmds = Vec::new();
            if req(args, "action")? == "map" {
                let to = s(args, "to").map(str::trim).filter(|t| !t.is_empty()).ok_or("map needs `to`")?;
                p.check_reconcile_target(device, t, to).map_err(|e| e.to_string())?;
                let parts = p.device(device).map_err(|e| e.to_string())?.parts.clone();
                cmds.push(Command::ReplaceDevice { id: device, parts, designations: [(t, to.to_owned())].into() });
            } else if p.terminal_in_use(t)
                && !p.device_pattern(device).is_some_and(|pattern| pattern.contains(&entry.designation))
            {
                // Accepting doesn't reconcile a wired or drawn terminal no product of the device
                // has: it stays flagged until it is mapped, a product with it is added, or its
                // wires and drawings are moved or removed (F02).
                return Err(format!(
                    "{} is wired or drawn: map it to a terminal of the product, or move or remove its wires and drawings first",
                    entry.designation
                ));
            }
            if entry.unreconciled {
                cmds.push(Command::MarkUnreconciled([(t, false)].into()));
            }
            Ok((cmds, json!({ "terminal": t.0 })))
        }
        "add_device_product" => {
            let device = find_device(p, req(args, "device")?)?;
            let product = find_product(p, req(args, "product")?)?;
            let quantity = quantity(args)?;
            let mut parts = p.device(device).map_err(|e| e.to_string())?.parts.clone();
            match parts.iter_mut().find(|r| r.product == product) {
                Some(r) => r.quantity += quantity,
                None => parts.push(PartRef::to(product, quantity)),
            }
            let cmds = vec![Command::SetDeviceParts { id: device, parts }];
            let found = consequences(p, &cmds)?;
            if !found.is_empty() {
                return Err(format!("{}: select or replace the product with replace_product", found.join("; ")));
            }
            Ok((cmds, json!({ "device": p.full_designation(device) })))
        }
        "add_location_product" => {
            let id = super::structure::find_location(p, req(args, "location")?)?;
            let product = find_product(p, req(args, "product")?)?;
            let quantity = quantity(args)?;
            let mut l = p.structure.locations.get(&id).cloned().ok_or("no such location")?;
            match l.products.iter_mut().find(|r| r.product == product) {
                Some(r) => r.quantity += quantity,
                None => l.products.push(PartRef::to(product, quantity)),
            }
            Ok((vec![Command::UpdateLocation(l)], json!({ "location": p.location_designation(id) })))
        }
        "link_panel_products" => {
            let mut cmds = Vec::new();
            if let Some(item) = s(args, "item") {
                let id = ecad_model::PanelItemId(
                    uuid::Uuid::parse_str(item.trim().trim_start_matches("id:"))
                        .map_err(|_| "item: a layout item's id")?,
                );
                let mut it = p.panel_items.get(&id).cloned().ok_or("no such layout item")?;
                let product = find_product(p, s(args, "product").ok_or("item needs product")?)?;
                it.product = Some(product);
                cmds.push(Command::UpdatePanelItem(it));
                return Ok((cmds, json!({ "linked": [id.0] })));
            }
            let (mut linked, mut unknown, mut ambiguous) = (Vec::new(), Vec::new(), Vec::new());
            for it in p.panel_items.values().filter(|i| i.product.is_none() && !i.part.trim().is_empty()) {
                let hits: Vec<&Part> = p.parts.values().filter(|x| x.number == it.part.trim()).collect();
                match hits.as_slice() {
                    [one] => {
                        linked.push(
                            json!({ "item": it.id.0, "part": it.part, "product": one.id.0, "label": one.label() }),
                        );
                        cmds.push(Command::UpdatePanelItem(ecad_model::panel::PanelItem {
                            product: Some(one.id),
                            ..it.clone()
                        }));
                    }
                    [] => unknown.push(json!({ "item": it.id.0, "part": it.part })),
                    many => ambiguous.push(format!(
                        "item {} ({}): {}",
                        it.id.0,
                        it.part,
                        many.iter().map(|x| format!("{} (id:{})", x.label(), x.id.0)).collect::<Vec<_>>().join(", ")
                    )),
                }
            }
            if !ambiguous.is_empty() {
                return Err(format!(
                    "these numbers name products of several makers: link each with item= and product=: {}",
                    ambiguous.join("; ")
                ));
            }
            Ok((cmds, json!({ "linked": linked, "unknown": unknown })))
        }
        "use_library" => {
            let id = ecad_model::product::LibraryId(uuid::Uuid::parse_str(req(args, "id")?).map_err(|_| "id: a UUID")?);
            let mut list: Vec<ecad_model::product::LibraryRef> =
                p.libraries.iter().filter(|l| l.id != id).cloned().collect();
            let entry = ecad_model::product::LibraryRef {
                id,
                name: req(args, "name")?.to_owned(),
                path: req(args, "path")?.to_owned(),
            };
            let at = match args.get("position").and_then(Value::as_f64) {
                Some(n) if n >= 1.0 => ((n as usize) - 1).min(list.len()),
                _ => list.len(),
            };
            list.insert(at, entry);
            Ok((vec![Command::SetLibraries(list)], json!({ "position": at + 1 })))
        }
        other => Err(format!("unknown operation `{other}`")),
    }
}

/// A new user-created product from `create_product`'s arguments, its values entered.
pub fn new_product(
    args: &Value,
    find: &dyn Fn(&str) -> Result<ProductId, String>,
    provenance: &ecad_model::product::Provenance,
) -> Result<Part, String> {
    let kind = ProductKind::parse(req(args, "kind")?).ok_or("kind: commercial, generic or custom")?;
    let mut part = Part::fresh(kind, s(args, "number").unwrap_or(""));
    if let Some(id) = s(args, "id") {
        part.id = ProductId(uuid::Uuid::parse_str(id).map_err(|_| format!("`{id}` is not a UUID"))?);
    }
    for f in ["manufacturer", "description", "code", "class", "functions", "realises"] {
        if let Some(v) = s(args, f).filter(|v| !v.trim().is_empty()) {
            set_field(find, &mut part, f, v)?;
        }
    }
    if s(args, "mechanical") == Some("yes") {
        part.mechanical = true;
    }
    if let Some(specs) = s(args, "specs") {
        for (key, raw) in parse_specs(specs)? {
            set_spec(&mut part, &key, &raw)?;
        }
    }
    part.stamp(provenance);
    Ok(part)
}

/// One field of `part` changed as entered (`edit_product`'s fields), its verification of the
/// old value no longer applying.
pub fn edit_field(
    part: &mut Part,
    field: &str,
    value: &str,
    find: &dyn Fn(&str) -> Result<ProductId, String>,
    provenance: &ecad_model::product::Provenance,
) -> Result<String, String> {
    let key = set_field(find, part, field, value)?;
    part.provenance.insert(key.clone(), provenance.clone());
    part.tidy();
    Ok(key)
}

/// A person's verification of `part`'s current values (`fields`: keys, or `all`).
pub fn verify_fields(part: &mut Part, fields: &str, note: &str, by: &str, on: &str) -> Result<Vec<String>, String> {
    let fields: Vec<String> = match fields.trim() {
        "all" => part.field_keys(),
        list => list.split_whitespace().map(str::to_owned).collect(),
    };
    let known = part.fields();
    for f in &fields {
        if !known.contains_key(f) {
            return Err(format!("{} has no field `{f}`", part.label()));
        }
        let v = Verification { by: by.to_owned(), on: on.to_owned(), note: note.to_owned(), value: part.field_hash(f) };
        part.verified.insert(f.clone(), v);
    }
    Ok(fields)
}

/// What `cmds` would do to product selections that only a person may settle (F03).
fn consequences(p: &Project, cmds: &[Command]) -> Result<Vec<String>, String> {
    let mut after = p.clone();
    after.apply(Command::Batch(cmds.to_vec())).map_err(|e| e.to_string())?;
    Ok(p.product_consequences(&after))
}

fn quantity(args: &Value) -> Result<u32, String> {
    match args.get("quantity").and_then(Value::as_f64) {
        None => Ok(1),
        Some(q) if q >= 1.0 && q.fract() == 0.0 && q < 1e6 => Ok(q as u32),
        Some(_) => Err("quantity: a whole number, 1 or more".into()),
    }
}

/// `rated_current=9 A coil_voltage=24 V`: a new pair starts at each word with `=`.
fn parse_specs(text: &str) -> Result<Vec<(String, String)>, String> {
    let mut out: Vec<(String, String)> = Vec::new();
    for word in text.split([' ', ';']).filter(|w| !w.is_empty()) {
        match word.split_once('=') {
            Some((k, v)) => out.push((k.trim().to_owned(), v.trim().to_owned())),
            None => match out.last_mut() {
                Some((_, v)) => {
                    v.push(' ');
                    v.push_str(word);
                }
                None => return Err(format!("`{word}`: write <key>=<value>")),
            },
        }
    }
    Ok(out)
}

/// What a replacement no longer fits on the device's layout (M15E), out of line so the project
/// copy stays off the operation's frame.
#[inline(never)]
fn layout_notes(p: &Project, device: ecad_model::DeviceId, cmds: &[Command]) -> Vec<String> {
    let mut after = Box::new(p.clone());
    if after.apply(Command::Batch(cmds.to_vec())).is_err() {
        return Vec::new();
    }
    p.replacement_layout_notes(device, &after)
}
