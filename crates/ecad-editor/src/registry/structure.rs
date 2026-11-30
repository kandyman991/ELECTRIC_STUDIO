//! Machine structure operations (M8): sections, locations, assignments, location boxes and the
//! designation convention, named by designation (`=CONV.DRV`, `+CAB.P`) and device tag.
//!
//! Renaming or moving a section or location, and changing the convention, relabel installed
//! equipment: they are global operations. Any other operation that changes a device's printed
//! designation (an assignment) is detected from its preview and needs the same separate
//! authorisation (D3). Unmarking a section is a safety operation, never an assistant's.

use super::{Arg, Class, Def, Kind, num_opt, opt, req, s, text};
use ecad_model::structure::{Convention, Levels, Location, LocationKind, Order, Section};
use ecad_model::{Command, LocationId, Project, SectionId};
use serde_json::{Value, json};

const YES_NO: Kind = Kind::OneOf(&["yes", "no"]);

pub(super) const DEFS: &[Def] = &[
    Def {
        name: "list_structure",
        title: "Machine structure",
        description: "Sections (=) and locations (+) as trees, with their designations, safety marking, devices and boxes; the designation convention; devices in neither.",
        class: Class::Query,
        args: &[],
        mcp: true,
    },
    Def {
        name: "add_section",
        title: "Add section",
        description: "Add a functional section (=). Its parent, named in the designation, must exist: `=CONV.DRV` goes under `=CONV`. Nothing is put in it.",
        class: Class::Edit,
        args: &[
            text("designation", "The new section's designation, e.g. =CONV.DRV"),
            opt("description", "What it does"),
            Arg {
                name: "safety_related",
                kind: YES_NO,
                required: false,
                description: "Everything in it is safety-related",
            },
            Arg { name: "order", kind: Kind::Number, required: false, description: "Sort key among its siblings" },
            opt("id", "Its id (a UUID); a new one if omitted"),
        ],
        mcp: true,
    },
    Def {
        name: "edit_section",
        title: "Describe section",
        description: "Change a section's description or sort key; its designation stays.",
        class: Class::Edit,
        args: &[
            text("section", "The section, e.g. =CONV.DRV"),
            opt("description", "What it does"),
            Arg { name: "order", kind: Kind::Number, required: false, description: "Sort key among its siblings" },
        ],
        mcp: true,
    },
    Def {
        name: "rename_section",
        title: "Rename section",
        description: "Give a section another name: it and everything below it keep their identity, and every device in them is relabelled (previewed, confirmed separately).",
        class: Class::Global,
        args: &[text("section", "The section, e.g. =CONV.DRV"), text("name", "Its new name (one level), e.g. DRIVE")],
        mcp: true,
    },
    Def {
        name: "move_section",
        title: "Move section",
        description: "Put a section under another one (or at the top): every device in it is relabelled (previewed, confirmed separately).",
        class: Class::Global,
        args: &[text("section", "The section"), text("parent", "The new parent section, or empty for the top")],
        mcp: true,
    },
    Def {
        name: "remove_section",
        title: "Remove section",
        description: "Remove a section with no sections or devices in it.",
        class: Class::Edit,
        args: &[text("section", "The section")],
        mcp: true,
    },
    Def {
        name: "mark_section_safety",
        title: "Mark section safety-related",
        description: "Mark a section safety-related, so everything in it is (or unmark it: a person's act, never an assistant's).",
        class: Class::Safety,
        args: &[
            text("section", "The section, e.g. =SAF"),
            Arg { name: "related", kind: YES_NO, required: true, description: "yes or no" },
        ],
        mcp: true,
    },
    Def {
        name: "add_location",
        title: "Add location",
        description: "Add an installation location (+). Its parent, named in the designation, must exist: `+CAB.P` goes under `+CAB`.",
        class: Class::Edit,
        args: &[
            text("designation", "The new location's designation, e.g. +CAB.P"),
            Arg {
                name: "kind",
                kind: Kind::OneOf(&LocationKind::NAMES),
                required: false,
                description: "What kind of place it is",
            },
            opt("description", "What it is"),
            Arg { name: "order", kind: Kind::Number, required: false, description: "Sort key among its siblings" },
            opt("id", "Its id (a UUID); a new one if omitted"),
        ],
        mcp: true,
    },
    Def {
        name: "edit_location",
        title: "Describe location",
        description: "Change a location's description, kind or sort key; its designation stays.",
        class: Class::Edit,
        args: &[
            text("location", "The location, e.g. +CAB.P"),
            opt("description", "What it is"),
            Arg {
                name: "kind",
                kind: Kind::OneOf(&LocationKind::NAMES),
                required: false,
                description: "What kind of place it is",
            },
            Arg { name: "order", kind: Kind::Number, required: false, description: "Sort key among its siblings" },
        ],
        mcp: true,
    },
    Def {
        name: "rename_location",
        title: "Rename location",
        description: "Give a location another name: every device in it, and the boxes showing it, are relabelled (previewed, confirmed separately).",
        class: Class::Global,
        args: &[text("location", "The location, e.g. +CAB.P"), text("name", "Its new name (one level)")],
        mcp: true,
    },
    Def {
        name: "move_location",
        title: "Move location",
        description: "Put a location inside another one (or at the top): everything in it is relabelled (previewed, confirmed separately).",
        class: Class::Global,
        args: &[text("location", "The location"), text("parent", "The new parent location, or empty for the top")],
        mcp: true,
    },
    Def {
        name: "remove_location",
        title: "Remove location",
        description: "Remove a location with nothing in it and no box showing it.",
        class: Class::Edit,
        args: &[text("location", "The location")],
        mcp: true,
    },
    Def {
        name: "assign_device",
        title: "Assign device",
        description: "Put a device in a section and/or a location (empty: in none; omitted: unchanged). Its tag, terminals, wires and drawings stay; if its printed designation changes, the relabelling is confirmed separately.",
        class: Class::Edit,
        args: &[
            text("tag", "The device"),
            opt("section", "Its section, e.g. =CONV.DRV; empty for none"),
            opt("location", "Its location, e.g. +CAB.P; empty for none"),
        ],
        mcp: true,
    },
    Def {
        name: "link_location_box",
        title: "Link location box",
        description: "Make a location box show a location (labelled with its designation from then on), or unlink it (empty).",
        class: Class::Edit,
        args: &[text("box", "The box's id"), text("location", "The location, e.g. +CAB.D; empty to unlink")],
        mcp: true,
    },
    Def {
        name: "set_designation_convention",
        title: "Set designation convention",
        description: "How full designations are written (D4): relabels every assigned device (previewed, confirmed separately).",
        class: Class::Global,
        args: &[
            Arg {
                name: "levels",
                kind: Kind::OneOf(&["dot", "prefix"]),
                required: false,
                description: "dot: =CONV.DRV; prefix: =CONV=DRV",
            },
            Arg {
                name: "order",
                kind: Kind::OneOf(&["function-first", "location-first"]),
                required: false,
                description: "=…+…-K1 or +…=…-K1",
            },
            Arg { name: "section", kind: YES_NO, required: false, description: "Print the function aspect" },
            Arg { name: "location", kind: YES_NO, required: false, description: "Print the location aspect" },
        ],
        mcp: true,
    },
    Def {
        name: "propose_structure",
        title: "Structure from tags",
        description: "Make sections, locations and assignments from tags that embed = and + (`=CONV.DRV+CAB.P-K1` becomes -K1 in =CONV.DRV at +CAB.P): no printed designation changes. Devices already assigned, unreadable tags and clashes are left as they are.",
        class: Class::Edit,
        args: &[],
        mcp: true,
    },
];

pub(super) fn find_section(p: &Project, text: &str) -> Result<SectionId, String> {
    p.section_by_designation(text).ok_or_else(|| format!("no section `{text}`"))
}

pub(crate) fn find_location(p: &Project, text: &str) -> Result<LocationId, String> {
    p.location_by_designation(text).ok_or_else(|| format!("no location `{text}`"))
}

/// The last level and the parent, from a designation of a new entry.
fn split(text: &str, sign: char) -> Result<(Vec<String>, String), String> {
    let t = text.trim();
    let body = t.strip_prefix(sign).unwrap_or(t);
    let mut levels: Vec<String> = body.split(['.', sign]).map(str::to_owned).collect();
    let name = levels.pop().filter(|n| !n.is_empty()).ok_or_else(|| format!("`{text}` names nothing"))?;
    Ok((levels, name))
}

fn parse_id(args: &Value) -> Result<Option<uuid::Uuid>, String> {
    s(args, "id").map(|t| uuid::Uuid::parse_str(t.trim()).map_err(|e| format!("`id`: {e}"))).transpose()
}

fn yes(args: &Value, key: &str) -> Option<bool> {
    s(args, key).map(|v| v == "yes")
}

/// Lower a structure operation to its command, against `p`.
pub(super) fn command(p: &Project, name: &str, args: &Value) -> Result<(Command, Value), String> {
    match name {
        "add_section" => {
            let (parents, leaf) = split(req(args, "designation")?, '=')?;
            let parent = if parents.is_empty() { None } else { Some(find_section(p, &parents.join("."))?) };
            let id = parse_id(args)?.map_or_else(SectionId::new, SectionId);
            let section = Section {
                description: s(args, "description").unwrap_or_default().to_owned(),
                safety_related: yes(args, "safety_related").unwrap_or(false),
                order: num_opt(args, "order")?.unwrap_or(0),
                ..Section::new(id, &leaf, parent)
            };
            let mut after = p.clone();
            after.apply(Command::AddSection(section.clone())).map_err(|e| e.to_string())?;
            Ok((
                Command::AddSection(section),
                json!({ "section": after.section_designation(id), "id": id.0.to_string() }),
            ))
        }
        "edit_section" | "rename_section" | "move_section" | "mark_section_safety" => {
            let id = find_section(p, req(args, "section")?)?;
            let mut s2 = p.section(id).map_err(|e| e.to_string())?.clone();
            match name {
                "edit_section" => {
                    if let Some(d) = s(args, "description") {
                        s2.description = d.to_owned();
                    }
                    if let Some(o) = num_opt(args, "order")? {
                        s2.order = o;
                    }
                }
                "rename_section" => s2.name = req(args, "name")?.to_owned(),
                "move_section" => {
                    let parent = req(args, "parent")?;
                    s2.parent = if parent.trim().is_empty() { None } else { Some(find_section(p, parent)?) };
                }
                _ => s2.safety_related = req(args, "related")? == "yes",
            }
            let mut after = p.clone();
            after.apply(Command::UpdateSection(s2.clone())).map_err(|e| e.to_string())?;
            Ok((Command::UpdateSection(s2), json!({ "section": after.section_designation(id) })))
        }
        "remove_section" => {
            let id = find_section(p, req(args, "section")?)?;
            Ok((Command::RemoveSection(id), json!({ "removed": p.section_designation(id) })))
        }
        "add_location" => {
            let (parents, leaf) = split(req(args, "designation")?, '+')?;
            let parent = if parents.is_empty() { None } else { Some(find_location(p, &parents.join("."))?) };
            let id = parse_id(args)?.map_or_else(LocationId::new, LocationId);
            let kind = s(args, "kind").and_then(LocationKind::parse).unwrap_or_default();
            let location = Location {
                description: s(args, "description").unwrap_or_default().to_owned(),
                order: num_opt(args, "order")?.unwrap_or(0),
                ..Location::new(id, &leaf, parent, kind)
            };
            let mut after = p.clone();
            after.apply(Command::AddLocation(location.clone())).map_err(|e| e.to_string())?;
            Ok((
                Command::AddLocation(location),
                json!({ "location": after.location_designation(id), "id": id.0.to_string() }),
            ))
        }
        "edit_location" | "rename_location" | "move_location" => {
            let id = find_location(p, req(args, "location")?)?;
            let mut l = p.location_entry(id).map_err(|e| e.to_string())?.clone();
            match name {
                "edit_location" => {
                    if let Some(d) = s(args, "description") {
                        l.description = d.to_owned();
                    }
                    if let Some(k) = s(args, "kind").and_then(LocationKind::parse) {
                        l.kind = k;
                    }
                    if let Some(o) = num_opt(args, "order")? {
                        l.order = o;
                    }
                }
                "rename_location" => l.name = req(args, "name")?.to_owned(),
                _ => {
                    let parent = req(args, "parent")?;
                    l.parent = if parent.trim().is_empty() { None } else { Some(find_location(p, parent)?) };
                }
            }
            let mut after = p.clone();
            after.apply(Command::UpdateLocation(l.clone())).map_err(|e| e.to_string())?;
            Ok((Command::UpdateLocation(l), json!({ "location": after.location_designation(id) })))
        }
        "remove_location" => {
            let id = find_location(p, req(args, "location")?)?;
            Ok((Command::RemoveLocation(id), json!({ "removed": p.location_designation(id) })))
        }
        "assign_device" => {
            let device = crate::script::find_device(p, req(args, "tag")?)?;
            let d = p.device(device).map_err(|e| e.to_string())?;
            let section = match s(args, "section") {
                None => d.section,
                Some(t) if t.trim().is_empty() => None,
                Some(t) => Some(find_section(p, t)?),
            };
            let location = match s(args, "location") {
                None => d.location,
                Some(t) if t.trim().is_empty() => None,
                Some(t) => Some(find_location(p, t)?),
            };
            let cmd = Command::AssignDevice { device, section, location };
            let mut after = p.clone();
            after.apply(cmd.clone()).map_err(|e| e.to_string())?;
            Ok((cmd, json!({ "tag": d.tag, "designation": after.full_designation(device) })))
        }
        "link_location_box" => {
            let id = uuid::Uuid::parse_str(req(args, "box")?.trim()).map_err(|e| format!("`box`: {e}"))?;
            let b = p.boxes.get(&ecad_model::BoxId(id)).ok_or("no such location box")?;
            let location = req(args, "location")?;
            let location = if location.trim().is_empty() { None } else { Some(find_location(p, location)?) };
            let updated = ecad_model::LocationBox { location, ..b.clone() };
            let cmd = Command::UpdateBox(updated.clone());
            let mut after = p.clone();
            after.apply(cmd.clone()).map_err(|e| e.to_string())?;
            Ok((cmd, json!({ "box": id.to_string(), "label": after.box_label(&updated) })))
        }
        "set_designation_convention" => {
            let mut c: Convention = p.structure.convention.clone();
            match s(args, "levels") {
                Some("prefix") => c.levels = Levels::Prefix,
                Some("dot") => c.levels = Levels::Dot,
                _ => {}
            }
            match s(args, "order") {
                Some("location-first") => c.order = Order::LocationFirst,
                Some("function-first") => c.order = Order::FunctionFirst,
                _ => {}
            }
            if let Some(v) = yes(args, "section") {
                c.section = v;
            }
            if let Some(v) = yes(args, "location") {
                c.location = v;
            }
            Ok((Command::SetConvention(c), json!({})))
        }
        "propose_structure" => {
            let proposal = p.propose_structure();
            let assigned: Vec<Value> = proposal
                .assignments
                .iter()
                .map(|(from, to, section, location)| json!({ "from": from, "tag": to, "section": section, "location": location }))
                .collect();
            Ok((Command::Batch(proposal.commands), json!({ "assigned": assigned, "skipped": proposal.skipped })))
        }
        other => Err(format!("unknown structure operation `{other}`")),
    }
}

/// The `list_structure` query: both trees with what is in them, and the convention.
pub(super) fn list(p: &Project) -> Value {
    let devices_in = |pred: &dyn Fn(&ecad_model::Device) -> bool| -> Vec<String> {
        let mut v: Vec<String> = p.devices.values().filter(|d| pred(d)).map(|d| p.device_selector(d.id)).collect();
        v.sort();
        v
    };
    let sections: Vec<Value> = p
        .sections_in_order()
        .into_iter()
        .map(|(depth, s)| {
            json!({
                "id": s.id.0.to_string(),
                "designation": p.section_designation(s.id),
                "name": s.name,
                "description": s.description,
                "depth": depth,
                "marked_safety_related": s.safety_related,
                "safety_related": p.section_safety_related(s.id),
                "devices": devices_in(&|d| d.section == Some(s.id)),
            })
        })
        .collect();
    let locations: Vec<Value> = p
        .locations_in_order()
        .into_iter()
        .map(|(depth, l)| {
            let boxes: Vec<String> =
                p.boxes.values().filter(|b| b.location == Some(l.id)).map(|b| b.id.0.to_string()).collect();
            json!({
                "id": l.id.0.to_string(),
                "designation": p.location_designation(l.id),
                "name": l.name,
                "description": l.description,
                "kind": l.kind.label(),
                "depth": depth,
                "devices": devices_in(&|d| d.location == Some(l.id)),
                "boxes": boxes,
            })
        })
        .collect();
    let c = &p.structure.convention;
    json!({
        "sections": sections,
        "locations": locations,
        "convention": {
            "levels": if c.levels == Levels::Dot { "dot" } else { "prefix" },
            "order": if c.order == Order::FunctionFirst { "function-first" } else { "location-first" },
            "section": c.section,
            "location": c.location,
        },
        "unassigned": devices_in(&|d| d.section.is_none() && d.location.is_none()),
    })
}
