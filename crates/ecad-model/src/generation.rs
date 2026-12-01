//! Deterministic schematic placement for pinned circuit templates.

use crate::sheet::{COLUMN_BAND, TITLE_BLOCK_HEIGHT};
use crate::templates::{Instance, TemplateError, enabled, invalid};
use crate::{
    Command, Connection, ConnectionId, ConnectionRef, Direction, Endpoint, Function, FunctionId, NodeKind, Page,
    PageId, Point, Project, Rotation, SymbolDef, SymbolId,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use uuid::Uuid;

mod device;
mod regenerate;
pub(crate) use device::validate as validate_device_schematic;
pub use device::{DeviceSchematics, plan_device_page, standalone_devices, validate_all as validate_device_schematics};
pub use regenerate::{
    OverrideTarget, RegenerationPlan, plan_device_override, plan_device_regeneration, plan_override, plan_regeneration,
};

const GRID: f64 = 4.0;
const CLEARANCE: f64 = 12.0;
const CONTINUATION: &str = "generated-continuation";
const PRODUCT_LABEL: &str = "generated-product";
const MOTOR_POWER: &str = "generated-motor-power";

/// Whether this point represents a generated continuation of an existing node.
pub fn is_continuation(function: &Function) -> bool {
    function.node.is_some() && function.properties.contains_key(CONTINUATION)
}

/// Engineering data carried by a generated equipment drawing.
pub fn device_labels(drawing: &Function) -> impl Iterator<Item = &str> {
    [PRODUCT_LABEL, MOTOR_POWER].into_iter().filter_map(|key| drawing.properties.get(key).map(String::as_str))
}

fn device_properties(project: &Project, device: crate::DeviceId, role: crate::Role) -> BTreeMap<String, String> {
    use crate::requirements::{ParameterRef, ParameterValue, RequirementKind};
    let mut properties = BTreeMap::new();
    if !matches!(role, crate::Role::Main | crate::Role::Single) {
        return properties;
    }
    let Some(owner) = project.devices.get(&device) else { return properties };
    let product = owner.selection.as_ref().map(|selection| selection.product).or(match owner.parts.as_slice() {
        [one] => Some(one.product),
        _ => None,
    });
    if let Some(part) = product.and_then(|id| project.parts.get(&id)).filter(|part| !part.is_placeholder()) {
        properties.insert(PRODUCT_LABEL.into(), part.label());
    }
    if let Some(&requirement) = project.requirements.device_links.get(&device)
        && project.requirements.items.get(&requirement).is_some_and(|item| item.kind == RequirementKind::Motor)
        && let Ok(resolved) = project.requirements.resolve(&ParameterRef { requirement, parameter: "power".into() })
        && let Some(ParameterValue::Quantity { value, unit }) = resolved.value
    {
        properties.insert(MOTOR_POWER.into(), format!("{value} {unit}"));
    }
    properties
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeneratedPage {
    pub page: Page,
    pub drawings: BTreeMap<FunctionId, Function>,
    pub wires: BTreeMap<ConnectionId, Connection>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub detached_drawings: BTreeSet<FunctionId>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub detached_wires: BTreeSet<ConnectionId>,
}

impl GeneratedPage {
    pub(crate) fn validate(&self, instance: &Instance) -> Result<(), TemplateError> {
        let wires: BTreeSet<_> = instance.template.wires.keys().map(|key| instance.wire_id(key)).collect();
        let drawings: BTreeSet<_> = instance
            .template
            .drawings
            .keys()
            .map(|key| drawing_id(instance.id, key))
            .chain(wires.iter().copied().map(continuation_id))
            .collect();
        if self.page.id != page_id(instance.id)
            || self.drawings.iter().any(|(id, f)| *id != f.id || f.page != self.page.id || !drawings.contains(id))
            || self.wires.iter().any(|(id, wire)| *id != wire.id || !wires.contains(id))
            || self.detached_drawings.iter().any(|id| !drawings.contains(id) || self.drawings.contains_key(id))
            || self.detached_wires.iter().any(|id| !wires.contains(id) || self.wires.contains_key(id))
        {
            return Err(invalid("invalid generated schematic identities"));
        }
        crate::finite::check(self).map_err(|error| invalid(format!("invalid generated schematic at {}", error.0)))
    }
}

fn page_id(instance: Uuid) -> PageId {
    PageId(Uuid::new_v5(&instance, b"schematic/page"))
}

fn drawing_id(instance: Uuid, key: &str) -> FunctionId {
    FunctionId(Uuid::new_v5(&instance, format!("schematic/drawing/{key}").as_bytes()))
}

fn continuation_id(wire: ConnectionId) -> FunctionId {
    FunctionId(Uuid::new_v5(&wire.0, b"schematic/continuation"))
}

impl Project {
    fn generated_pages(&self) -> impl Iterator<Item = &GeneratedPage> {
        self.template_instances
            .values()
            .filter_map(|instance| instance.generation.as_ref())
            .chain(self.device_schematics.values())
    }

    pub fn is_generated_drawing(&self, id: FunctionId) -> bool {
        self.generated_pages().any(|generation| generation.drawings.contains_key(&id))
    }

    pub fn is_generated_wire(&self, id: ConnectionId) -> bool {
        self.generated_pages().any(|generation| generation.wires.contains_key(&id))
    }
}

/// Last page that shows equipment assigned to the instance's section, or a generated page
/// that belongs to another instance of that section.
pub fn section_anchor(project: &Project, id: Uuid) -> Option<PageId> {
    let section = project.template_instances.get(&id)?.configuration.section?;
    section_page(project, section)
}

pub fn section_page(project: &Project, section: crate::SectionId) -> Option<PageId> {
    let mut pages: BTreeSet<_> = project
        .functions
        .values()
        .filter(|f| project.devices.get(&f.device).is_some_and(|device| device.section == Some(section)))
        .map(|f| f.page)
        .collect();
    pages.extend(
        project
            .template_instances
            .values()
            .filter(|instance| instance.configuration.section == Some(section))
            .filter_map(|instance| instance.generation.as_ref().map(|output| output.page.id)),
    );
    pages.extend(
        project
            .device_schematics
            .iter()
            .filter(|(id, _)| project.devices.get(id).is_some_and(|device| device.section == Some(section)))
            .map(|(_, record)| record.page.id),
    );
    project
        .pages_in_order()
        .into_iter()
        .rev()
        .find(|page| pages.contains(&page.id) && !project.panels.contains_key(&page.id))
        .map(|page| page.id)
}

#[derive(Debug, Default, PartialEq)]
pub struct TemplatePagePlan {
    pub commands: Vec<Command>,
    /// Template wires without a unique available drawing point at each end on the new page.
    pub undrawn_wires: Vec<ConnectionId>,
    pub notes: Vec<String>,
}

/// Draw the canonical wires whose endpoints already have available points on a chosen page.
pub fn plan_undrawn_on_page(project: &Project, page: PageId) -> Result<TemplatePagePlan, TemplateError> {
    project.page(page).map_err(|error| invalid(error.to_string()))?;
    if project.panels.contains_key(&page) {
        return Err(invalid("choose a schematic page to draw wires"));
    }
    let mut points = BTreeMap::<Endpoint, Vec<ConnectionRef>>::new();
    let mut occupied = HashSet::new();
    index_existing_points(project, project.functions_on(page), &mut points, &mut occupied)?;
    let mut plan = TemplatePagePlan::default();
    for wire in project.undrawn.values() {
        // A missing generated wire has a saved override. Restoring it is an explicit action.
        if project.is_generated_wire(wire.id) || ![wire.from, wire.to].into_iter().any(|end| points.contains_key(&end))
        {
            continue;
        }
        let (Some(from), Some(to)) = (
            available(project, &points, &occupied, wire.from, None),
            available(project, &points, &occupied, wire.to, None),
        ) else {
            plan.undrawn_wires.push(wire.id);
            continue;
        };
        plan.commands.push(Command::DrawWire { id: wire.id, from: from.clone(), to: to.clone() });
        occupied.extend([from, to]);
    }
    Ok(plan)
}

fn index_existing_points<'a>(
    project: &Project,
    drawings: impl Iterator<Item = &'a Function>,
    points: &mut BTreeMap<Endpoint, Vec<ConnectionRef>>,
    occupied: &mut HashSet<ConnectionRef>,
) -> Result<(), TemplateError> {
    let connectivity = project.connectivity();
    for drawing in drawings {
        let symbol = project.symbol(&drawing.symbol).map_err(|error| invalid(error.to_string()))?;
        for point in &symbol.connection_points {
            let reference = ConnectionRef::new(drawing.id, &point.name);
            if let Some(endpoint) = connectivity.endpoint(&reference) {
                if project.connection_at(&reference).is_some() {
                    occupied.insert(reference.clone());
                }
                points.entry(endpoint).or_default().push(reference);
            }
        }
    }
    Ok(())
}

/// Plan the first placement of one template instance on a new sheet. The caller chooses the
/// insertion point, with `None` appending. Wires can end on explicit template drawings or on
/// newly placed continuations of existing nodes. Repeating the operation produces no commands.
pub fn plan_template_page(
    project: &Project,
    instance_id: Uuid,
    after: Option<PageId>,
) -> Result<TemplatePagePlan, TemplateError> {
    let instance = project
        .template_instances
        .get(&instance_id)
        .ok_or_else(|| invalid(format!("no circuit template instance {instance_id}")))?;
    if instance.generation.is_some() {
        return Ok(TemplatePagePlan {
            undrawn_wires: instance
                .template
                .wires
                .keys()
                .map(|key| instance.wire_id(key))
                .filter(|id| project.undrawn.contains_key(id))
                .collect(),
            ..Default::default()
        });
    }
    build_template_page(project, instance, after, None)
}

fn build_template_page(
    project: &Project,
    instance: &Instance,
    after: Option<PageId>,
    reuse: Option<&GeneratedPage>,
) -> Result<TemplatePagePlan, TemplateError> {
    let instance_id = instance.id;
    let page = page_id(instance_id);
    let remaining_wires = || {
        instance.template.wires.keys().filter_map(|key| {
            let id = instance.wire_id(key);
            (project.undrawn.contains_key(&id) && !reuse.is_some_and(|record| record.detached_wires.contains(&id)))
                .then_some((key, id))
        })
    };
    if reuse.is_none() && project.pages.contains_key(&page) {
        return Err(invalid("the generated page identity is already in use"));
    }
    if after.is_some_and(|id| !project.pages.contains_key(&id)) {
        return Err(invalid("the schematic insertion point no longer exists"));
    }

    let mut drawings = Vec::new();
    let mut points = BTreeMap::<Endpoint, Vec<ConnectionRef>>::new();
    let mut occupied = HashSet::new();
    if let Some(record) = reuse {
        let detached = project.functions_on(page).filter(|drawing| record.detached_drawings.contains(&drawing.id));
        index_existing_points(project, detached, &mut points, &mut occupied)?;
    }
    let mut symbols = BTreeMap::new();
    let mut lower = Point::new(f64::INFINITY, f64::INFINITY);
    let values = &instance.configuration.parameters;
    for (key, drawing) in &instance.template.drawings {
        let id = drawing_id(instance_id, key);
        if !enabled(&drawing.option, values) || reuse.is_some_and(|record| record.detached_drawings.contains(&id)) {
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
            id,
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
        function.properties = device_properties(project, function.device, symbol.role);
        if let Some((lo, _)) = function.bounds(symbol) {
            lower = Point::new(lower.x.min(lo.x), lower.y.min(lo.y));
        }
        drawings.push(function);
    }
    if drawings.is_empty() && reuse.is_none() {
        return Ok(TemplatePagePlan {
            undrawn_wires: remaining_wires().map(|(_, id)| id).collect(),
            ..Default::default()
        });
    }

    let (lo, hi) = project.sheet.frame();
    let min = Point::new(lo.x + CLEARANCE, lo.y + TITLE_BLOCK_HEIGHT + CLEARANCE);
    let max = Point::new(hi.x - CLEARANCE, hi.y - COLUMN_BAND - CLEARANCE);
    let anchor = Point::new(
        ((min.x + CLEARANCE - lower.x) / GRID).ceil() * GRID,
        ((min.y + CLEARANCE - lower.y) / GRID).ceil() * GRID,
    );

    let new_page = Page {
        id: page,
        name: project.generated_page_name(after),
        description: instance.template.title.clone(),
        subtitle: String::new(),
        order: 0,
    };
    let mut plan = TemplatePagePlan {
        commands: if reuse.is_some() { Vec::new() } else { project.insert_page(after, new_page) },
        ..Default::default()
    };
    plan.commands.extend(symbols.into_values().map(|symbol| Command::AddSymbol(symbol.clone())));
    plan.commands.extend(drawings.into_iter().map(|mut drawing| {
        drawing.position = drawing.position.offset(anchor);
        Command::Place(drawing)
    }));
    let mut scratch = project.clone();
    scratch.apply(Command::Batch(plan.commands.clone())).map_err(|error| invalid(error.to_string()))?;

    let mut pending = Vec::new();
    for (key, id) in remaining_wires() {
        let wire = &project.undrawn[&id];
        let authored = instance
            .template
            .routes
            .get(key)
            .map(|points| points.iter().map(|point| point.offset(anchor)).collect::<Vec<_>>());
        let hint = |from: bool| {
            authored.as_deref().and_then(|points| {
                let pair = if from {
                    points.first().zip(points.get(1))
                } else {
                    points.last().zip(points.iter().rev().nth(1))
                };
                pair.map(|(&at, &toward)| (at, toward))
            })
        };
        let (Some(from), Some(to)) = (
            available(&scratch, &points, &occupied, wire.from, hint(true)),
            available(&scratch, &points, &occupied, wire.to, hint(false)),
        ) else {
            pending.push(id);
            continue;
        };
        let command = Command::DrawWire { id, from: from.clone(), to: to.clone() };
        scratch.apply(command.clone()).map_err(|error| invalid(error.to_string()))?;
        plan.commands.push(command);
        if let Some(authored) = authored.filter(|points| points.len() > 2) {
            let wire = scratch.connection(id).map_err(|error| invalid(error.to_string()))?;
            if scratch.route(wire).map_err(|error| invalid(error.to_string()))? != authored {
                if let Some(bend) = authored_bend(&scratch, wire, &authored) {
                    let command = Command::SetWireBend { id, bend: Some(bend) };
                    scratch.apply(command.clone()).map_err(|error| invalid(error.to_string()))?;
                    plan.commands.push(command);
                } else {
                    plan.notes
                        .push(format!("Wire {} has a template route that cannot be represented by one bend", id.0));
                }
            }
        }
        occupied.extend([from, to]);
    }

    let defaults = crate::library::iec();
    for id in pending {
        if reuse.is_some_and(|record| record.detached_drawings.contains(&continuation_id(id))) {
            plan.undrawn_wires.push(id);
            continue;
        }
        let wire = &project.undrawn[&id];
        let eligible =
            |endpoint| !points.get(&endpoint).is_some_and(|refs| refs.iter().any(|point| !occupied.contains(point)));
        let ends = (
            available(&scratch, &points, &occupied, wire.from, None),
            available(&scratch, &points, &occupied, wire.to, None),
        );
        let (node, terminal, node_first) = match ends {
            (None, Some(other)) if eligible(wire.from) => (wire.from, other, true),
            (Some(other), None) if eligible(wire.to) => (wire.to, other, false),
            _ => {
                plan.undrawn_wires.push(id);
                continue;
            }
        };
        let Endpoint::Node(node) = node else {
            plan.undrawn_wires.push(id);
            continue;
        };
        let Some(command_batch) = continuation(&scratch, &defaults, &terminal, node, id, node_first, (min, max))?
        else {
            plan.undrawn_wires.push(id);
            continue;
        };
        scratch.apply(Command::Batch(command_batch.clone())).map_err(|error| invalid(error.to_string()))?;
        plan.commands.extend(command_batch);
        occupied.insert(terminal);
    }

    let drawings: BTreeMap<_, _> = plan
        .commands
        .iter()
        .filter_map(|command| match command {
            Command::Place(drawing) => scratch.functions.get(&drawing.id).map(|placed| (placed.id, placed.clone())),
            _ => None,
        })
        .collect();
    let wires: BTreeMap<_, _> = plan
        .commands
        .iter()
        .filter_map(|command| match command {
            Command::DrawWire { id, .. } => scratch.connections.get(id).map(|wire| (*id, wire.clone())),
            _ => None,
        })
        .collect();
    let fits = |p: Point| p.x >= min.x && p.y >= min.y && p.x <= max.x && p.y <= max.y;
    if drawings
        .keys()
        .any(|id| scratch.function_bounds(*id).ok().flatten().is_some_and(|(lo, hi)| !fits(lo) || !fits(hi)))
        || wires.values().any(|wire| scratch.route(wire).is_ok_and(|route| route.into_iter().any(|point| !fits(point))))
    {
        return Err(invalid("the template drawing and its wires do not fit on the schematic sheet"));
    }
    let generated = GeneratedPage {
        page: match reuse {
            Some(record) => record.page.clone(),
            None => scratch.page(page).map_err(|error| invalid(error.to_string()))?.clone(),
        },
        drawings,
        wires,
        detached_drawings: reuse.map(|record| record.detached_drawings.clone()).unwrap_or_default(),
        detached_wires: reuse.map(|record| record.detached_wires.clone()).unwrap_or_default(),
    };
    plan.commands.push(Command::SetInstanceGeneration { id: instance_id, generated: Some(Box::new(generated)) });
    Ok(plan)
}

fn available(
    project: &Project,
    points: &BTreeMap<Endpoint, Vec<ConnectionRef>>,
    occupied: &HashSet<ConnectionRef>,
    endpoint: Endpoint,
    hint: Option<(Point, Point)>,
) -> Option<ConnectionRef> {
    let candidates: Vec<_> = points.get(&endpoint)?.iter().filter(|point| !occupied.contains(*point)).collect();
    if let [point] = candidates.as_slice() {
        return Some((*point).clone());
    }
    let (at, toward) = hint?;
    let mut candidates = candidates.into_iter().filter(|point| {
        project.connection_point(point).is_ok_and(|(position, direction)| {
            position == at
                && match direction {
                    Direction::Up => toward.y > at.y && toward.x == at.x,
                    Direction::Down => toward.y < at.y && toward.x == at.x,
                    Direction::Left => toward.x < at.x && toward.y == at.y,
                    Direction::Right => toward.x > at.x && toward.y == at.y,
                }
        })
    });
    let first = candidates.next()?;
    candidates.next().is_none().then(|| first.clone())
}

fn authored_bend(project: &Project, wire: &Connection, authored: &[Point]) -> Option<f64> {
    let (a, da) = project.connection_point(&wire.from).ok()?;
    let (b, db) = project.connection_point(&wire.to).ok()?;
    let run = crate::middle_run(a, da, b, db)?;
    authored
        .iter()
        .map(|point| if run.horizontal { point.y } else { point.x })
        .find(|bend| crate::route_bent(a, da, b, db, Some(*bend)) == authored)
}

fn continuation(
    project: &Project,
    defaults: &[SymbolDef],
    other: &ConnectionRef,
    node: crate::NodeId,
    wire: ConnectionId,
    node_first: bool,
    frame: (Point, Point),
) -> Result<Option<Vec<Command>>, TemplateError> {
    let Some(node_entry) = project.nodes.get(&node) else { return Ok(None) };
    let symbol = match node_entry.kind {
        NodeKind::Potential => SymbolId::new("iec.supply"),
        NodeKind::Interruption => SymbolId::new("iec.interruption"),
        NodeKind::Junction => return Ok(None),
    };
    let stored = project.symbols.get(&symbol);
    let symbol = stored.or_else(|| defaults.iter().find(|def| def.id == symbol));
    let Some(symbol) = symbol else { return Ok(None) };
    let [point] = symbol.connection_points.as_slice() else { return Ok(None) };
    if crate::connectivity::node_kind(symbol) != Some(node_entry.kind) {
        return Ok(None);
    }
    let (start, direction) = project.connection_point(other).map_err(|error| invalid(error.to_string()))?;
    let (step, facing) = match direction {
        Direction::Up => (Point::new(0.0, 1.0), Direction::Down),
        Direction::Down => (Point::new(0.0, -1.0), Direction::Up),
        Direction::Left => (Point::new(-1.0, 0.0), Direction::Right),
        Direction::Right => (Point::new(1.0, 0.0), Direction::Left),
    };
    let Some(rotation) = [Rotation::R0, Rotation::R90, Rotation::R180, Rotation::R270]
        .into_iter()
        .find(|rotation| rotation.apply_dir(point.leaves) == facing)
    else {
        return Ok(None);
    };
    let page = project.function(other.function).map_err(|error| invalid(error.to_string()))?.page;
    let offset = rotation.apply(point.at);
    let (min, max) = frame;
    let fits = |(lo, hi): (Point, Point)| lo.x >= min.x && lo.y >= min.y && hi.x <= max.x && hi.y <= max.y;
    let id = continuation_id(wire);
    let (from, to) = if node_first {
        (ConnectionRef::new(id, &point.name), other.clone())
    } else {
        (other.clone(), ConnectionRef::new(id, &point.name))
    };
    let bounds: Vec<_> = project
        .functions_on(page)
        .filter_map(|f| project.function_bounds(f.id).ok().flatten().map(|(lo, hi)| (f.id, lo, hi)))
        .collect();
    for distance in [12.0, 16.0, 20.0, 24.0] {
        let end = Point::new(start.x + distance * step.x, start.y + distance * step.y);
        let position = Point::new(end.x - offset.x, end.y - offset.y);
        let drawing = Function {
            id,
            page,
            device: crate::DeviceId::NONE,
            node: Some(node),
            symbol: symbol.id.clone(),
            position,
            rotation,
            mirrored: false,
            designations: BTreeMap::new(),
            terminals: BTreeMap::new(),
            properties: BTreeMap::from([(CONTINUATION.to_owned(), String::from("true"))]),
        };
        let Some((lo, hi)) = drawing.bounds(symbol) else { continue };
        if !fits((lo, hi))
            || bounds.iter().any(|(function, a, b)| {
                let lo_box = Point::new(a.x - 1.0, a.y - 1.0);
                let hi_box = Point::new(b.x + 1.0, b.y + 1.0);
                (lo.x <= hi_box.x && hi.x >= lo_box.x && lo.y <= hi_box.y && hi.y >= lo_box.y)
                    || (*function != other.function && crate::layout::segment_crosses_box(start, end, lo_box, hi_box))
            })
        {
            continue;
        }
        let mut commands = Vec::new();
        if stored.is_none() {
            commands.push(Command::AddSymbol(symbol.clone()));
        }
        commands.push(Command::Place(drawing));
        commands.push(Command::DrawWire { id: wire, from, to });
        return Ok(Some(commands));
    }
    Ok(None)
}
