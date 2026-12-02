//! Cabinet, door and machine layouts (M15): one definition for the app, the CLI and MCP.
//!
//! Layout edits are ordinary edits (one undo step each) that never change a device, terminal,
//! wire, cable identity or connectivity. Placing the "not placed yet" equipment into free space
//! is a global operation: previewed, confirmed by a person, never run by automation or as a
//! side effect of anything else. Nothing here moves an item the operation doesn't name.

use super::{Arg, Class, Def, Kind, opt, req, s, text};
use ecad_model::panel::{CableRoute, LayoutKind, Panel, PanelItem, PanelItemKind};
use ecad_model::{Command, PageId, PanelItemId, Point, Project};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const KINDS: Kind = Kind::OneOf(&["plate", "door", "machine"]);
const ROTATIONS: Kind = Kind::OneOf(&["0", "90", "180", "270"]);
const fn num(name: &'static str, description: &'static str, required: bool) -> Arg {
    Arg { name, kind: Kind::Number, required, description }
}

pub(super) const DEFS: &[Def] = &[
    Def {
        name: "layout_status",
        title: "Layout status",
        description: "Every layout (plate, door, machine) with its location, the not-placed-yet equipment and where it belongs, and the layout findings (plate-full, rail-full, overlaps, clearances, mounting, cut-outs, missing geometry, incomplete routes), blocking or not.",
        class: Class::Query,
        args: &[opt("page", "Only this layout page")],
        mcp: true,
    },
    Def {
        name: "layout_items",
        title: "Layout items",
        description: "A layout page's items: kind, what they show, outline (mm), rotation, clearances, mounting rail, cut-out.",
        class: Class::Query,
        args: &[text("page", "Layout page name")],
        mcp: true,
    },
    Def {
        name: "cable_lengths",
        title: "Cable lengths",
        description: "Every cable's length: calculated along its route when complete, the entered allowance and installed length apart, or unknown with the reason. Millimetres.",
        class: Class::Query,
        args: &[],
        mcp: true,
    },
    Def {
        name: "add_layout_page",
        title: "Add layout page",
        description: "Add a plate, door or machine layout page of a size (mm), showing a location, after a page (at the end by default). No other page changes.",
        class: Class::Edit,
        args: &[
            Arg { name: "kind", kind: KINDS, required: true, description: "plate, door or machine" },
            num("width", "Width, mm", true),
            num("height", "Height, mm", true),
            opt("location", "The location it shows, like +CAB.P"),
            num("margin", "Unusable band along the edges, mm", false),
            opt("name", "Page name (the next free L<n> by default)"),
            opt("after", "Insert after this page"),
        ],
        mcp: true,
    },
    Def {
        name: "set_layout",
        title: "Change layout",
        description: "Change a layout page's kind, size, location or margin. Items aren't moved; what no longer fits is reported.",
        class: Class::Edit,
        args: &[
            text("page", "Layout page name"),
            Arg { name: "kind", kind: KINDS, required: false, description: "plate, door or machine" },
            num("width", "Width, mm", false),
            num("height", "Height, mm", false),
            opt("location", "The location it shows (empty: none)"),
            num("margin", "Unusable band along the edges, mm", false),
        ],
        mcp: true,
    },
    Def {
        name: "place_on_layout",
        title: "Place on layout",
        description: "Place a device (by tag), a mechanical product (by number) or a location (on a machine) on a layout at x,y (lower-left, mm), turned 0/90/180/270. With snap=yes a device on a plate snaps to the 5 mm grid and onto a nearby rail. Only that item is placed.",
        class: Class::Edit,
        args: &[
            text("page", "Layout page name"),
            opt("device", "A device's tag"),
            opt("product", "A mechanical product's number"),
            opt("location", "A location, like +CAB (machine layouts)"),
            num("x", "mm from the left", true),
            num("y", "mm from the bottom", true),
            Arg { name: "rotation", kind: ROTATIONS, required: false, description: "Degrees counter-clockwise" },
            Arg {
                name: "snap",
                kind: Kind::OneOf(&["yes", "no"]),
                required: false,
                description: "Snap to grid and rail",
            },
        ],
        mcp: true,
    },
    Def {
        name: "add_rail",
        title: "Add DIN rail",
        description: "Add a TS 35 DIN rail to a plate at x,y (mm), of a length, across or up the plate, optionally with its product.",
        class: Class::Edit,
        args: &[
            text("page", "Plate page name"),
            num("x", "mm", true),
            num("y", "mm", true),
            num("length", "mm", true),
            Arg { name: "vertical", kind: Kind::OneOf(&["yes", "no"]), required: false, description: "Up the plate" },
            opt("product", "The rail's product number"),
        ],
        mcp: true,
    },
    Def {
        name: "add_duct",
        title: "Add wiring duct",
        description: "Add a wiring duct to a plate at x,y (mm): its length, width and depth, across or up the plate, optionally with its product.",
        class: Class::Edit,
        args: &[
            text("page", "Plate page name"),
            num("x", "mm", true),
            num("y", "mm", true),
            num("length", "mm", true),
            num("width", "mm", true),
            num("depth", "mm", true),
            Arg { name: "vertical", kind: Kind::OneOf(&["yes", "no"]), required: false, description: "Up the plate" },
            opt("product", "The duct's product number"),
        ],
        mcp: true,
    },
    Def {
        name: "move_layout_item",
        title: "Move layout item",
        description: "Move or turn one layout item, named by a device's tag or the item id. Nothing else moves.",
        class: Class::Edit,
        args: &[
            text("item", "A device tag or an item id"),
            opt("page", "The page (when the item is named by id and ambiguous)"),
            num("x", "mm", false),
            num("y", "mm", false),
            Arg { name: "rotation", kind: ROTATIONS, required: false, description: "Degrees counter-clockwise" },
        ],
        mcp: true,
    },
    Def {
        name: "align_layout_items",
        title: "Align layout items",
        description: "Align the named items (device tags or item ids, space-separated) on one layout to the first one's left, right, top, bottom or centre. Only those items move.",
        class: Class::Edit,
        args: &[
            text("items", "Device tags or item ids, the first is the reference"),
            Arg {
                name: "edge",
                kind: Kind::OneOf(&["left", "right", "top", "bottom", "centre-x", "centre-y"]),
                required: true,
                description: "What to align",
            },
        ],
        mcp: true,
    },
    Def {
        name: "remove_layout_item",
        title: "Remove layout item",
        description: "Take one item off its layout (a device goes back to not placed yet). Nothing else moves.",
        class: Class::Edit,
        args: &[text("item", "A device tag or an item id")],
        mcp: true,
    },
    Def {
        name: "set_cable_route",
        title: "Set cable route",
        description: "Draw a cable's route on a machine layout as points `x,y x,y …` (mm). Its length is calculated from them; entered allowance and installed length are kept. Never changes a wire or core. Empty points clear the route.",
        class: Class::Edit,
        args: &[text("cable", "Cable tag"), opt("page", "Machine layout page"), opt("points", "x,y x,y …")],
        mcp: true,
    },
    Def {
        name: "set_cable_lengths",
        title: "Enter cable lengths",
        description: "Enter a cable's allowance (added to the calculated route length) and/or installed length (measured or specified), mm. Shown apart from the calculated length. Empty clears.",
        class: Class::Edit,
        args: &[text("cable", "Cable tag"), opt("allowance", "mm"), opt("installed", "mm")],
        mcp: true,
    },
    Def {
        name: "place_unplaced",
        title: "Place not-placed equipment",
        description: "Layout optimisation, explicit and global: preview placing the not-placed-yet rail-mounted equipment of a plate (or all plates) into the first free rail positions, left to right, rails top to bottom, keeping clearances. Nothing already placed moves; what doesn't fit is listed. A person confirms it.",
        class: Class::Global,
        args: &[opt("page", "Only this plate")],
        mcp: true,
    },
];

pub(super) fn contains(name: &str) -> bool {
    DEFS.iter().any(|d| d.name == name)
}

fn f(args: &Value, key: &str) -> Result<Option<f64>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(t)) if t.trim().is_empty() => Ok(None),
        Some(v) => {
            let n = v.as_f64().or_else(|| v.as_str().and_then(|t| t.trim().replace(',', ".").parse().ok()));
            match n {
                Some(n) if n.is_finite() => Ok(Some(n)),
                _ => Err(format!("`{key}` must be a number of mm")),
            }
        }
    }
}

fn need(args: &Value, key: &str) -> Result<f64, String> {
    f(args, key)?.ok_or_else(|| format!("`{key}` is needed"))
}

fn page(p: &Project, name: &str) -> Result<PageId, String> {
    let page = p.pages.values().find(|pg| pg.name == name).ok_or_else(|| format!("no page `{name}`"))?;
    if !p.panels.contains_key(&page.id) {
        return Err(format!("page `{name}` is not a layout page"));
    }
    Ok(page.id)
}

fn location(p: &Project, text: &str) -> Result<ecad_model::LocationId, String> {
    p.location_by_designation(text).ok_or_else(|| format!("no location `{text}`"))
}

fn product(p: &Project, number: &str) -> Result<ecad_model::ProductId, String> {
    let mut found = p.parts.values().filter(|x| x.number == number.trim());
    match (found.next(), found.next()) {
        (Some(x), None) => Ok(x.id),
        (Some(_), Some(_)) => Err(format!("`{number}` names two products: use the product id")),
        _ => Err(format!("no product `{number}`")),
    }
}

/// An item by device tag or id.
fn item<'a>(p: &'a Project, name: &str) -> Result<&'a PanelItem, String> {
    if let Ok(u) = uuid::Uuid::parse_str(name.trim()) {
        return p.panel_items.get(&PanelItemId(u)).ok_or_else(|| format!("no layout item {name}"));
    }
    let device = crate::script::find_device(p, name)?;
    p.panel_item_of(device).ok_or_else(|| format!("{name} is not on a layout"))
}

fn rotation(args: &Value) -> Result<Option<(bool, bool)>, String> {
    Ok(match s(args, "rotation") {
        None | Some("") => None,
        Some("0") => Some((false, false)),
        Some("90") => Some((true, false)),
        Some("180") => Some((false, true)),
        Some("270") => Some((true, true)),
        Some(o) => return Err(format!("`{o}`: 0, 90, 180 or 270")),
    })
}

fn yes(args: &Value, key: &str) -> bool {
    s(args, key) == Some("yes")
}

fn new_item(page: PageId, kind: PanelItemKind, at: Point) -> PanelItem {
    PanelItem {
        id: PanelItemId::new(),
        page,
        kind,
        at,
        length: 0.0,
        vertical: false,
        turned: false,
        part: String::new(),
        product: None,
    }
}

fn findings_json(p: &Project, only: Option<PageId>) -> Vec<Value> {
    p.layout_findings()
        .into_iter()
        .filter(|x| only.is_none_or(|o| o == x.page))
        .map(|x| {
            json!({
                "rule": x.rule, "blocking": x.blocking,
                "page": p.pages.get(&x.page).map(|pg| pg.name.clone()), "message": x.message,
                "devices": x.devices.iter().map(|d| p.full_designation(*d)).collect::<Vec<_>>(),
            })
        })
        .collect()
}

pub(super) fn query(p: &Project, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "layout_status" => {
            let only = s(args, "page").filter(|x| !x.is_empty()).map(|n| page(p, n)).transpose()?;
            let layouts: Vec<Value> = p
                .pages_in_order()
                .into_iter()
                .filter(|pg| p.panels.contains_key(&pg.id) && only.is_none_or(|o| o == pg.id))
                .map(|pg| {
                    let l = p.panels[&pg.id];
                    json!({
                        "page": pg.name, "kind": l.kind.name(), "width": l.width, "height": l.height, "margin": l.margin,
                        "location": l.location.map(|x| p.location_designation(x)),
                        "items": p.panel_items_on(pg.id).len(),
                    })
                })
                .collect();
            let not_placed: Vec<Value> = p
                .not_placed()
                .into_iter()
                .filter(|(_, t)| only.is_none() || *t == only)
                .map(|(d, t)| {
                    json!({ "device": p.full_designation(d), "layout": t.and_then(|t| p.pages.get(&t)).map(|pg| pg.name.clone()) })
                })
                .collect();
            let findings = findings_json(p, only);
            let blocking = findings.iter().filter(|x| x["blocking"] == true).count();
            Ok(json!({ "layouts": layouts, "not_placed": not_placed, "findings": findings, "blocking": blocking }))
        }
        "layout_items" => {
            let pg = page(p, req(args, "page")?)?;
            let items: Vec<Value> = p
                .panel_items_on(pg)
                .into_iter()
                .map(|i| {
                    let r = p.layout_rect(i);
                    let c = p.layout_clearances(i);
                    let (kind, what) = match &i.kind {
                        PanelItemKind::Rail => ("rail", String::new()),
                        PanelItemKind::Duct { width, depth } => ("duct", format!("{width} x {depth}")),
                        PanelItemKind::Device { device } => ("device", p.full_designation(*device)),
                        PanelItemKind::Product { product } => {
                            ("component", p.parts.get(product).map(|x| x.number.clone()).unwrap_or_default())
                        }
                        PanelItemKind::Location { location } => ("location", p.location_designation(*location)),
                    };
                    let cutout = match i.kind {
                        PanelItemKind::Device { device } => p.device_cutout(device).map(|c| {
                            let r = p.cutout_rect(i, c);
                            json!({ "shape": c.describe(), "min": [r.min.x, r.min.y], "max": [r.max.x, r.max.y] })
                        }),
                        _ => None,
                    };
                    json!({
                        "id": i.id.0, "kind": kind, "what": what, "min": [r.min.x, r.min.y], "max": [r.max.x, r.max.y],
                        "rotation": i.rotation(), "size_known": p.layout_item_size(i).is_some(),
                        "clearances": { "top": c.top, "bottom": c.bottom, "left": c.left, "right": c.right },
                        "rail": p.mounting_rail(i).map(|r| r.id.0), "cutout": cutout,
                    })
                })
                .collect();
            Ok(json!({ "page": req(args, "page")?, "items": items }))
        }
        "cable_lengths" => {
            let rows: Vec<Value> = p
                .cable_lengths()
                .into_iter()
                .map(|l| {
                    json!({
                        "cable": l.tag, "state": l.state, "route_mm": l.route, "allowance_mm": l.allowance,
                        "total_mm": l.total, "installed_mm": l.installed, "note": l.why,
                    })
                })
                .collect();
            Ok(json!({ "cables": rows, "unit": "mm" }))
        }
        _ => Err(format!("unknown query `{name}`")),
    }
}

fn panel_kind(args: &Value) -> Result<Option<LayoutKind>, String> {
    s(args, "kind")
        .filter(|k| !k.is_empty())
        .map(|k| LayoutKind::parse(k).ok_or_else(|| format!("`{k}`: plate, door or machine")))
        .transpose()
}

pub(super) fn lower(p: &Project, name: &str, args: &Value) -> Result<(Vec<Command>, Value), String> {
    match name {
        "add_layout_page" => {
            let kind = panel_kind(args)?.unwrap_or_default();
            let mut panel = Panel { kind, ..Panel::new(need(args, "width")?, need(args, "height")?) };
            panel.margin = f(args, "margin")?.unwrap_or(0.0);
            panel.location = s(args, "location").filter(|x| !x.is_empty()).map(|l| location(p, l)).transpose()?;
            let pname = match s(args, "name").filter(|x| !x.is_empty()) {
                Some(n) => n.to_owned(),
                None => (1..)
                    .map(|n| format!("L{n}"))
                    .find(|n| {
                        !p.pages.values().any(|pg| &pg.name == n)
                            && p.available(&ecad_model::Identifier::Page { name: n.clone() })
                    })
                    .unwrap_or_default(),
            };
            let after = match s(args, "after").filter(|x| !x.is_empty()) {
                Some(a) => Some(p.pages.values().find(|pg| pg.name == a).ok_or_else(|| format!("no page `{a}`"))?.id),
                None => p.pages_in_order().iter().rev().find(|pg| !p.is_document_page(pg.id)).map(|pg| pg.id),
            };
            let mut pg = ecad_model::Page::new(&pname, 0);
            pg.description = match kind {
                LayoutKind::Plate => "Cabinet layout",
                LayoutKind::Door => "Door layout",
                LayoutKind::Machine => "Machine layout",
            }
            .into();
            let id = pg.id;
            let mut cmds = p.insert_page(after, pg);
            cmds.push(Command::SetPanel { page: id, panel: Some(panel) });
            Ok((cmds, json!({ "page": pname, "id": id.0 })))
        }
        "set_layout" => {
            let pg = page(p, req(args, "page")?)?;
            let mut l = p.panels[&pg];
            if let Some(k) = panel_kind(args)? {
                l.kind = k;
            }
            if let Some(w) = f(args, "width")? {
                l.width = w;
            }
            if let Some(h) = f(args, "height")? {
                l.height = h;
            }
            if let Some(m) = f(args, "margin")? {
                l.margin = m;
            }
            if let Some(loc) = s(args, "location") {
                l.location = if loc.is_empty() { None } else { Some(location(p, loc)?) };
            }
            Ok((vec![Command::SetPanel { page: pg, panel: Some(l) }], json!({})))
        }
        "place_on_layout" => {
            let pg = page(p, req(args, "page")?)?;
            let picked = [s(args, "device"), s(args, "product"), s(args, "location")]
                .iter()
                .filter(|x| x.is_some_and(|v| !v.is_empty()))
                .count();
            if picked != 1 {
                return Err("name exactly one of device, product or location".into());
            }
            let kind = if let Some(d) = s(args, "device").filter(|x| !x.is_empty()) {
                PanelItemKind::Device { device: crate::script::find_device(p, d)? }
            } else if let Some(n) = s(args, "product").filter(|x| !x.is_empty()) {
                PanelItemKind::Product { product: product(p, n)? }
            } else {
                PanelItemKind::Location { location: location(p, req(args, "location")?)? }
            };
            let mut it = new_item(pg, kind, Point::new(need(args, "x")?, need(args, "y")?));
            if let Some((v, t)) = rotation(args)? {
                (it.vertical, it.turned) = (v, t);
            }
            if yes(args, "snap")
                && p.panels[&pg].kind == LayoutKind::Plate
                && let PanelItemKind::Device { device } = it.kind
            {
                it.at = p.snap_on_panel(pg, device, it.at, it.vertical);
            }
            let at = it.at;
            Ok((vec![Command::AddPanelItem(it.clone())], json!({ "item": it.id.0, "at": [at.x, at.y] })))
        }
        "add_rail" | "add_duct" => {
            let pg = page(p, req(args, "page")?)?;
            let kind = if name == "add_rail" {
                PanelItemKind::Rail
            } else {
                PanelItemKind::Duct { width: need(args, "width")?, depth: need(args, "depth")? }
            };
            let mut it = new_item(pg, kind, Point::new(need(args, "x")?, need(args, "y")?));
            it.length = need(args, "length")?;
            it.vertical = yes(args, "vertical");
            if let Some(n) = s(args, "product").filter(|x| !x.is_empty()) {
                let id = product(p, n)?;
                it.product = Some(id);
                it.part = p.parts.get(&id).map(|x| x.number.clone()).unwrap_or_default();
            }
            Ok((vec![Command::AddPanelItem(it.clone())], json!({ "item": it.id.0 })))
        }
        "move_layout_item" => {
            let mut it = item(p, req(args, "item")?)?.clone();
            if let Some(x) = f(args, "x")? {
                it.at.x = x;
            }
            if let Some(y) = f(args, "y")? {
                it.at.y = y;
            }
            if let Some((v, t)) = rotation(args)? {
                (it.vertical, it.turned) = (v, t);
            }
            Ok((vec![Command::UpdatePanelItem(it)], json!({})))
        }
        "align_layout_items" => {
            let names: Vec<&str> = req(args, "items")?.split_whitespace().collect();
            if names.len() < 2 {
                return Err("name two items or more".into());
            }
            let items: Vec<PanelItem> = names.iter().map(|n| item(p, n).cloned()).collect::<Result<_, _>>()?;
            if items.iter().any(|i| i.page != items[0].page) {
                return Err("align items of one layout".into());
            }
            let reference = p.layout_rect(&items[0]);
            let edge = req(args, "edge")?;
            let mut cmds = Vec::new();
            for it in &items[1..] {
                let r = p.layout_rect(it);
                let (dx, dy) = match edge {
                    "left" => (reference.min.x - r.min.x, 0.0),
                    "right" => (reference.max.x - r.max.x, 0.0),
                    "bottom" => (0.0, reference.min.y - r.min.y),
                    "top" => (0.0, reference.max.y - r.max.y),
                    "centre-x" => (reference.centre().x - r.centre().x, 0.0),
                    "centre-y" => (0.0, reference.centre().y - r.centre().y),
                    o => return Err(format!("`{o}`: left, right, top, bottom, centre-x or centre-y")),
                };
                if dx != 0.0 || dy != 0.0 {
                    cmds.push(Command::UpdatePanelItem(PanelItem {
                        at: Point::new(it.at.x + dx, it.at.y + dy),
                        ..it.clone()
                    }));
                }
            }
            let moved = cmds.len();
            Ok((cmds, json!({ "moved": moved })))
        }
        "remove_layout_item" => {
            let it = item(p, req(args, "item")?)?;
            Ok((vec![Command::RemovePanelItem(it.id)], json!({})))
        }
        "set_cable_route" | "set_cable_lengths" => {
            let tag = req(args, "cable")?;
            let cable = p.cables.values().find(|c| c.tag == tag).ok_or_else(|| format!("no cable `{tag}`"))?.id;
            let mut route = p.cable_routes.get(&cable).cloned().unwrap_or(CableRoute {
                cable,
                page: None,
                points: Vec::new(),
                allowance: 0.0,
                installed: None,
            });
            if name == "set_cable_route" {
                let points = parse_points(s(args, "points").unwrap_or(""))?;
                if points.is_empty() {
                    route.page = None;
                    route.points.clear();
                } else {
                    route.page = Some(page(p, req(args, "page")?)?);
                    route.points = points;
                }
            } else {
                if args.get("allowance").is_some() {
                    route.allowance = f(args, "allowance")?.unwrap_or(0.0);
                }
                if args.get("installed").is_some() {
                    route.installed = f(args, "installed")?;
                }
            }
            let empty = route.page.is_none() && route.allowance == 0.0 && route.installed.is_none();
            let set = if empty { None } else { Some(Box::new(route)) };
            Ok((vec![Command::SetCableRoute { cable, route: set }], json!({})))
        }
        "place_unplaced" => {
            let only = s(args, "page").filter(|x| !x.is_empty()).map(|n| page(p, n)).transpose()?;
            let pages: Option<BTreeSet<PageId>> = only.map(|o| [o].into());
            let (plan, refused) = p.placement_plan(pages.as_ref());
            if plan.is_empty() {
                let why: Vec<String> =
                    refused.iter().map(|(d, _, w)| format!("{}: {w}", p.full_designation(*d))).collect();
                return Err(if why.is_empty() {
                    "Place not-placed equipment: nothing to place".into()
                } else {
                    format!("Place not-placed equipment: nothing fits ({})", why.join("; "))
                });
            }
            let placed: Vec<Value> = plan
                .iter()
                .map(|x| json!({ "device": p.full_designation(x.device), "page": p.pages.get(&x.page).map(|pg| pg.name.clone()), "at": [x.at.x, x.at.y] }))
                .collect();
            let notes: Vec<String> =
                refused.iter().map(|(d, _, w)| format!("not placed: {}: {w}", p.full_designation(*d))).collect();
            Ok((p.placement_commands(&plan), json!({ "placed": placed, "notes": notes })))
        }
        _ => Err(format!("unknown operation `{name}`")),
    }
}

/// `x,y x,y …` in mm.
pub fn parse_points(text: &str) -> Result<Vec<Point>, String> {
    text.split_whitespace()
        .map(|pair| {
            let (x, y) = pair.split_once(',').ok_or_else(|| format!("`{pair}`: a point is x,y"))?;
            let n = |v: &str| {
                v.trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| format!("`{v}` isn't a number of mm"))
            };
            Ok(Point::new(n(x)?, n(y)?))
        })
        .collect()
}
