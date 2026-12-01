//! Deterministic schematic placement for pinned circuit templates.

use crate::sheet::{COLUMN_BAND, TITLE_BLOCK_HEIGHT};
use crate::templates::{TemplateError, enabled, invalid};
use crate::{Command, ConnectionId, ConnectionRef, Endpoint, Function, FunctionId, Page, PageId, Point, Project};
use std::collections::{BTreeMap, HashSet};
use uuid::Uuid;

const GRID: f64 = 4.0;
const CLEARANCE: f64 = 12.0;

#[derive(Debug, Default, PartialEq)]
pub struct TemplatePagePlan {
    pub commands: Vec<Command>,
    /// Template wires without a unique available drawing point at each end on the new page.
    pub undrawn_wires: Vec<ConnectionId>,
}

/// Plan the first placement of one template instance on a new sheet. The caller chooses the
/// insertion point, with `None` appending. Only explicit template drawings and wires between
/// those drawings are considered. A second run for the same page identity produces no commands.
pub fn plan_template_page(
    project: &Project,
    instance_id: Uuid,
    after: Option<PageId>,
) -> Result<TemplatePagePlan, TemplateError> {
    let instance = project
        .template_instances
        .get(&instance_id)
        .ok_or_else(|| invalid(format!("no circuit template instance {instance_id}")))?;
    let page = PageId(Uuid::new_v5(&instance_id, b"schematic/page"));
    let remaining_wires = || {
        instance.template.wires.keys().map(|key| instance.wire_id(key)).filter(|id| project.undrawn.contains_key(id))
    };
    if project.pages.contains_key(&page) {
        return Ok(TemplatePagePlan { commands: Vec::new(), undrawn_wires: remaining_wires().collect() });
    }
    if after.is_some_and(|id| !project.pages.contains_key(&id)) {
        return Err(invalid("the schematic insertion point no longer exists"));
    }

    let mut drawings = Vec::new();
    let mut points = BTreeMap::<Endpoint, Vec<ConnectionRef>>::new();
    let mut symbols = BTreeMap::new();
    let mut lower = Point::new(f64::INFINITY, f64::INFINITY);
    let values = &instance.configuration.parameters;
    for (key, drawing) in &instance.template.drawings {
        if !enabled(&drawing.option, values) {
            continue;
        }
        let symbol = instance
            .template
            .symbols
            .get(&drawing.symbol.0)
            .ok_or_else(|| invalid(format!("drawing {key} has no pinned symbol definition")))?;
        match project.symbols.get(&symbol.id) {
            Some(existing) if existing != symbol => {
                return Err(invalid(format!("symbol {} differs from the pinned template definition", symbol.id.0)));
            }
            None => {
                symbols.insert(symbol.id.clone(), symbol);
            }
            _ => {}
        }

        let mut function = Function {
            id: FunctionId(Uuid::new_v5(&instance_id, format!("schematic/drawing/{key}").as_bytes())),
            page,
            device: crate::DeviceId::NONE,
            node: None,
            symbol: symbol.id.clone(),
            position: drawing.at,
            rotation: drawing.rotation,
            mirrored: drawing.mirrored,
            designations: BTreeMap::new(),
            terminals: BTreeMap::new(),
            properties: BTreeMap::new(),
        };
        for (point, end) in &drawing.points {
            let endpoint = instance.endpoint(end)?;
            match endpoint {
                Endpoint::Terminal(id) => {
                    let terminal = project
                        .terminals
                        .get(&id)
                        .ok_or_else(|| invalid(format!("drawing {key} refers to missing terminal {}", id.0)))?;
                    if !function.device.is_none() && function.device != terminal.device {
                        return Err(invalid(format!("drawing {key} now refers to more than one device")));
                    }
                    function.device = terminal.device;
                    function.terminals.insert(point.clone(), id);
                }
                Endpoint::Node(id) => function.node = Some(id),
            }
            points.entry(endpoint).or_default().push(ConnectionRef::new(function.id, point));
        }
        // Quarter turns and mirroring map opposite box corners to opposite corners.
        if let Some((lo, hi)) = symbol.bounds() {
            for corner in [function.to_page(lo), function.to_page(hi)] {
                lower = Point::new(lower.x.min(corner.x), lower.y.min(corner.y));
            }
        }
        drawings.push(function);
    }
    if drawings.is_empty() {
        return Ok(TemplatePagePlan { commands: Vec::new(), undrawn_wires: remaining_wires().collect() });
    }

    let (lo, hi) = project.sheet.frame();
    let min = Point::new(lo.x + CLEARANCE, lo.y + TITLE_BLOCK_HEIGHT + CLEARANCE);
    let max = Point::new(hi.x - CLEARANCE, hi.y - COLUMN_BAND - CLEARANCE);
    let anchor = Point::new(((min.x - lower.x) / GRID).ceil() * GRID, ((min.y - lower.y) / GRID).ceil() * GRID);

    let new_page = Page {
        id: page,
        name: String::new(),
        description: instance.template.title.clone(),
        subtitle: String::new(),
        order: 0,
    };
    let mut plan = TemplatePagePlan { commands: project.insert_page(after, new_page), undrawn_wires: Vec::new() };
    if plan.commands.len() != 1 {
        return Err(invalid("there is no page order key available at the requested insertion point"));
    }
    plan.commands.extend(symbols.into_values().map(|symbol| Command::AddSymbol(symbol.clone())));
    plan.commands.extend(drawings.into_iter().map(|mut drawing| {
        drawing.position = drawing.position.offset(anchor);
        Command::Place(drawing)
    }));
    let mut scratch = project.clone();
    scratch.apply(Command::Batch(plan.commands.clone())).map_err(|error| invalid(error.to_string()))?;

    let mut occupied = HashSet::new();
    for id in remaining_wires() {
        let wire = &project.undrawn[&id];
        let available = |endpoint| {
            let mut candidates = points.get(&endpoint).into_iter().flatten().filter(|point| !occupied.contains(*point));
            let first = candidates.next()?.clone();
            candidates.next().is_none().then_some(first)
        };
        let (Some(from), Some(to)) = (available(wire.from), available(wire.to)) else {
            plan.undrawn_wires.push(id);
            continue;
        };
        let command = Command::DrawWire { id, from: from.clone(), to: to.clone() };
        scratch.apply(command.clone()).map_err(|error| invalid(error.to_string()))?;
        plan.commands.push(command);
        occupied.extend([from, to]);
    }

    if scratch.content_bounds(page).is_some_and(|(lo, hi)| lo.x < min.x || lo.y < min.y || hi.x > max.x || hi.y > max.y)
    {
        return Err(invalid("the template drawing and its wires do not fit on the schematic sheet"));
    }
    Ok(plan)
}
