use super::{
    CLEARANCE, GRID, GeneratedPage, TemplatePagePlan, available, continuation, continuation_id, index_existing_points,
};
use crate::product::{ProductFunction, class_defaults};
use crate::sheet::{COLUMN_BAND, TITLE_BLOCK_HEIGHT};
use crate::templates::{TemplateError, invalid};
use crate::{
    Command, ConnectionRef, Device, DeviceId, Endpoint, Function, FunctionId, Page, PageId, Point, Project, Rotation,
};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use uuid::Uuid;

pub type DeviceSchematics = BTreeMap<DeviceId, GeneratedPage>;

pub fn validate_all(records: &DeviceSchematics) -> Result<(), TemplateError> {
    for (device, record) in records {
        validate(*device, record)?;
    }
    Ok(())
}

fn page_id(device: DeviceId) -> PageId {
    PageId(Uuid::new_v5(&device.0, b"schematic/device-page"))
}

pub(crate) fn validate(device: DeviceId, snapshot: &GeneratedPage) -> Result<(), TemplateError> {
    let continuations: BTreeSet<_> =
        snapshot.wires.keys().chain(&snapshot.detached_wires).copied().map(continuation_id).collect();
    if device.is_none()
        || snapshot.page.id != page_id(device)
        || snapshot.drawings.iter().any(|(id, f)| {
            *id != f.id || f.page != snapshot.page.id || (f.device != device && !continuations.contains(id))
        })
        || snapshot.wires.iter().any(|(id, wire)| *id != wire.id)
        || snapshot.detached_drawings.iter().any(|id| snapshot.drawings.contains_key(id))
        || snapshot.detached_wires.iter().any(|id| snapshot.wires.contains_key(id))
    {
        return Err(invalid("invalid generated device schematic"));
    }
    crate::finite::check(snapshot).map_err(|error| invalid(format!("invalid generated schematic at {}", error.0)))
}

fn product_functions(project: &Project, device: &Device) -> Result<Vec<ProductFunction>, TemplateError> {
    let candidate = |part: &crate::Part| {
        if part.functions.is_empty() { class_defaults(&part.class) } else { Some(part.functions.clone()) }
    };
    if let Some(selection) = &device.selection {
        if let Some(functions) = project.parts.get(&selection.product).and_then(candidate) {
            return Ok(functions);
        }
        if let Some(functions) = selection.definition.and_then(|id| project.parts.get(&id)).and_then(candidate) {
            return Ok(functions);
        }
    } else {
        let products: BTreeSet<_> = device.parts.iter().map(|reference| reference.product).collect();
        let mut mappings = products.iter().filter_map(|id| project.parts.get(id).and_then(candidate));
        if let Some(functions) = mappings.next() {
            if mappings.next().is_none() {
                return Ok(functions);
            }
            return Err(invalid(format!(
                "{} has more than one product with a drawing mapping",
                project.device_selector(device.id)
            )));
        }
    }
    Err(invalid(format!("{} has no product or class symbol mapping", project.device_selector(device.id))))
}

pub fn standalone_devices(project: &Project) -> impl Iterator<Item = &Device> {
    let represented: BTreeSet<_> = project
        .functions
        .values()
        .map(|drawing| drawing.device)
        .chain(
            project
                .template_instances
                .values()
                .flat_map(|instance| instance.template.devices.keys().map(|key| instance.device_id(key))),
        )
        .collect();
    project.devices.values().filter(move |device| {
        project.device_schematics.contains_key(&device.id)
            || (!represented.contains(&device.id) && product_functions(project, device).is_ok())
    })
}

/// Generate a page using the product's mapped symbols and the existing physical terminals.
pub fn plan_device_page(
    project: &Project,
    id: DeviceId,
    after: Option<PageId>,
) -> Result<TemplatePagePlan, TemplateError> {
    let device = project.device(id).map_err(|error| invalid(error.to_string()))?;
    if project.device_schematics.contains_key(&id) || project.functions_of(id).next().is_some() {
        return Ok(TemplatePagePlan::default());
    }
    if project
        .template_instances
        .values()
        .any(|instance| instance.template.devices.keys().any(|key| instance.device_id(key) == id))
    {
        return Err(invalid("generate the device through its circuit template instance"));
    }
    build_device_page(project, device, after, None)
}

pub(super) fn build_device_page(
    project: &Project,
    device: &Device,
    after: Option<PageId>,
    previous: Option<&GeneratedPage>,
) -> Result<TemplatePagePlan, TemplateError> {
    let id = device.id;
    let page = page_id(id);
    if previous.is_none() && project.pages.contains_key(&page) {
        return Err(invalid("the generated page identity is already in use"));
    }
    if after.is_some_and(|id| !project.pages.contains_key(&id)) {
        return Err(invalid("the schematic insertion point no longer exists"));
    }
    let defaults = crate::library::iec();
    let mut scratch = project.clone();
    let title = project.device_selector(id);
    let mut commands = if previous.is_some() {
        Vec::new()
    } else {
        let new_page = Page {
            id: page,
            name: project.generated_page_name(after),
            description: title.clone(),
            subtitle: String::new(),
            order: 0,
        };
        project.insert_page(after, new_page)
    };
    scratch.apply(Command::Batch(commands.clone())).map_err(|error| invalid(error.to_string()))?;
    let (lo, hi) = project.sheet.frame();
    let min = Point::new(lo.x + CLEARANCE, lo.y + TITLE_BLOCK_HEIGHT + CLEARANCE);
    let max = Point::new(hi.x - CLEARANCE, hi.y - COLUMN_BAND - CLEARANCE);
    let fits = |p: Point| p.x >= min.x && p.y >= min.y && p.x <= max.x && p.y <= max.y;

    let mut drawings = BTreeMap::new();
    let mut points = BTreeMap::<Endpoint, Vec<ConnectionRef>>::new();
    let mut occupied = HashSet::new();
    if let Some(record) = previous {
        let detached = project.functions_on(page).filter(|drawing| record.detached_drawings.contains(&drawing.id));
        index_existing_points(project, detached, &mut points, &mut occupied)?;
    }
    let mut left = min.x + CLEARANCE;
    for (index, mapping) in product_functions(project, device)?.into_iter().enumerate() {
        let function = FunctionId(Uuid::new_v5(&id.0, format!("schematic/product-function/{index}").as_bytes()));
        if previous.is_some_and(|record| record.detached_drawings.contains(&function)) {
            continue;
        }
        let symbol_id =
            mapping.symbol.ok_or_else(|| invalid(format!("function {} on {title} has no symbol", index + 1)))?;
        let existing = scratch.symbol(&symbol_id).ok();
        let symbol = existing
            .or_else(|| defaults.iter().find(|symbol| symbol.id == symbol_id))
            .ok_or_else(|| invalid(format!("symbol {} is unavailable for {title}", symbol_id.0)))?
            .clone();
        if symbol.connection_points.len() != mapping.terminals.len()
            || crate::connectivity::node_kind(&symbol).is_some()
        {
            return Err(invalid(format!("symbol {} does not match the terminal pattern of {title}", symbol_id.0)));
        }
        let mut terminals = BTreeMap::new();
        for (point, designation) in symbol.connection_points.iter().zip(&mapping.terminals) {
            let mut matching = project
                .terminals
                .values()
                .filter(|terminal| terminal.device == id && terminal.designation.eq_ignore_ascii_case(designation));
            let one = matching
                .next()
                .filter(|_| matching.next().is_none())
                .ok_or_else(|| invalid(format!("{title} has no unique terminal {designation}")))?;
            terminals.insert(point.name.clone(), one.id);
            points.entry(Endpoint::Terminal(one.id)).or_default().push(ConnectionRef::new(function, &point.name));
        }
        let (lo, hi) = symbol.bounds().ok_or_else(|| invalid(format!("symbol {} has no geometry", symbol_id.0)))?;
        let position =
            Point::new(((left - lo.x) / GRID).ceil() * GRID, ((min.y + CLEARANCE - lo.y) / GRID).ceil() * GRID);
        let drawing = Function {
            id: function,
            device: id,
            node: None,
            symbol: symbol_id,
            page,
            position,
            rotation: Rotation::R0,
            mirrored: false,
            designations: BTreeMap::new(),
            terminals,
            properties: super::device_properties(project, id, symbol.role),
        };
        if !fits(drawing.to_page(hi)) {
            return Err(invalid(format!("the mapped drawings of {title} do not fit on the schematic sheet")));
        }
        left = drawing.to_page(hi).x + 2.0 * CLEARANCE;
        if existing.is_none() {
            apply(&mut scratch, &mut commands, Command::AddSymbol(symbol))?;
        }
        apply(&mut scratch, &mut commands, Command::Place(drawing.clone()))?;
        drawings.insert(function, drawing);
    }

    let mut notes = Vec::new();
    let mut wires = BTreeMap::new();
    let mut undrawn_wires = Vec::new();
    for (&wire_id, wire) in &project.undrawn {
        if (project.is_generated_wire(wire_id) && !previous.is_some_and(|record| record.wires.contains_key(&wire_id)))
            || previous.is_some_and(|record| record.detached_wires.contains(&wire_id))
            || ![wire.from, wire.to].into_iter().any(|end| points.contains_key(&end))
        {
            continue;
        }
        let from = available(&scratch, &points, &occupied, wire.from, None);
        let to = available(&scratch, &points, &occupied, wire.to, None);
        let (batch, refs) = match (from, to, wire.from, wire.to) {
            (Some(from), Some(to), _, _) => {
                let batch = vec![Command::DrawWire { id: wire_id, from: from.clone(), to: to.clone() }];
                (Some(batch), vec![from, to])
            }
            (Some(reference), None, _, Endpoint::Node(node)) | (None, Some(reference), Endpoint::Node(node), _) => {
                let node_first = matches!(wire.from, Endpoint::Node(_));
                let batch =
                    if previous.is_some_and(|record| record.detached_drawings.contains(&continuation_id(wire_id))) {
                        None
                    } else {
                        continuation(&scratch, &defaults, &reference, node, wire_id, node_first, (min, max))?
                    };
                (batch, vec![reference])
            }
            _ => (None, Vec::new()),
        };
        let Some(batch) = batch else {
            undrawn_wires.push(wire_id);
            continue;
        };
        match scratch.apply(Command::Batch(batch.clone())) {
            Ok(_) => {}
            Err(error) => {
                notes.push(format!("Wire {} remains undrawn: {error}", wire_id.0));
                undrawn_wires.push(wire_id);
                continue;
            }
        }
        for command in &batch {
            if let Command::Place(drawing) = command {
                drawings.insert(drawing.id, drawing.clone());
            }
        }
        occupied.extend(refs);
        commands.extend(batch);
        wires.insert(wire_id, scratch.connection(wire_id).map_err(|error| invalid(error.to_string()))?.clone());
    }
    if wires.values().any(|wire| scratch.route(wire).is_ok_and(|route| route.into_iter().any(|point| !fits(point)))) {
        return Err(invalid(format!("the mapped wires of {title} do not fit on the schematic sheet")));
    }
    let generated = GeneratedPage {
        page: match previous {
            Some(record) => record.page.clone(),
            None => scratch.page(page).map_err(|error| invalid(error.to_string()))?.clone(),
        },
        drawings,
        wires,
        detached_drawings: previous.map(|record| record.detached_drawings.clone()).unwrap_or_default(),
        detached_wires: previous.map(|record| record.detached_wires.clone()).unwrap_or_default(),
    };
    commands.push(Command::SetDeviceGeneration { id, generated: Some(Box::new(generated)) });
    Ok(TemplatePagePlan { commands, undrawn_wires, notes })
}

fn apply(project: &mut Project, commands: &mut Vec<Command>, command: Command) -> Result<(), TemplateError> {
    project.apply(command.clone()).map_err(|error| invalid(error.to_string()))?;
    commands.push(command);
    Ok(())
}
