//! Machine overview and detailed wiring in layout coordinates.
use crate::{
    Block, Circle, Drawing, Entity, EntityKind, HAlign, Insert, LAYER_PANEL, LAYER_TAGS, Line, Result, Space, VAlign,
    Vec3, ViewError, add_circle, add_line, add_rect, add_text, cad, dash_pattern, justified, on, text, v,
};
use ecad_model::requirements::RequirementKind;
use ecad_model::requirements::field_devices::{FieldDevice, FieldGlyph};
mod detailed;
mod field_glyphs;
use ecad_model::structure::LocationKind;
use ecad_model::{Graphic, LayoutKind, PageId, PanelItem, PanelItemKind, Point, Project, Role, SymbolDef};
use std::sync::Arc;

pub(super) fn draw(
    d: &mut Drawing,
    project: &Project,
    page: PageId,
    groups: &std::collections::BTreeMap<ecad_model::SectionId, ecad_model::panel::MachineGroup>,
    wiring: bool,
) -> Result<()> {
    if project.panels.get(&page).map(|p| p.kind) != Some(LayoutKind::Machine) {
        return Ok(());
    }
    let ink = on(LAYER_PANEL);
    let labels = on(LAYER_TAGS);
    let bundles = if wiring { wire_bundles(project, page) } else { Default::default() };
    for path in project.planned_paths_on(page) {
        if bundles.contains_key(&(path.from.min(path.to), path.from.max(path.to))) {
            continue;
        }
        let Some(points) = project.workspace_path_points(path, groups) else { continue };
        let length = |pair: &[Point]| (pair[1].x - pair[0].x).hypot(pair[1].y - pair[0].y);
        for pair in points.windows(2) {
            let span = length(pair);
            if span.is_finite() {
                let period = 5.2_f64.max(span / 96.0);
                for (a, b) in dash_pattern(pair[0], pair[1], period * 0.67, period) {
                    add_line(d, &ink, a, b)?;
                }
            }
        }
        if let Some(pair) =
            points.windows(2).filter(|p| length(p).is_finite()).max_by(|a, b| length(a).total_cmp(&length(b)))
        {
            let mid = Point::new(pair[0].x / 2.0 + pair[1].x / 2.0, pair[0].y / 2.0 + pair[1].y / 2.0 + 2.0);
            let mut label = path.spec.cable_type.chars().take(36).collect::<String>();
            if let Some(n) = path.spec.cores {
                if !label.is_empty() {
                    label.push_str(" · ");
                }
                label.push_str(&format!("{n} cores"));
            }
            if label.is_empty() {
                label = "Planned".into();
            }
            add_text(d, &labels, justified(mid, 3.2, &label, HAlign::Center, VAlign::Bottom))?;
        }
    }

    if wiring {
        // A collapsed zone is an overview proxy, not a physical terminal.
        let collapsed = |item| project.machine_section(item).is_some_and(|id| groups.contains_key(&id));
        draw_wires(
            d,
            project,
            page,
            groups,
            bundles.into_iter().filter(|((a, b), _)| collapsed(*a) || collapsed(*b)).collect(),
        )?;
    }
    for (id, group) in groups {
        add_rect(d, &ink, group.min, group.max)?;
        let mid = Point::new(group.min.x / 2.0 + group.max.x / 2.0, group.min.y / 2.0 + group.max.y / 2.0);
        let title: String = project.section_designation(*id).chars().take(20).collect();
        add_text(d, &labels, justified(Point::new(mid.x, mid.y + 2.0), 3.9, &title, HAlign::Center, VAlign::Bottom))?;
        let detail = format!("{} equipment", group.count);
        add_text(d, &labels, justified(Point::new(mid.x, mid.y - 1.0), 3.0, &detail, HAlign::Center, VAlign::Top))?;
    }
    for item in project.panel_items_on(page) {
        if project.machine_section(item.id).is_some_and(|id| groups.contains_key(&id)) {
            continue;
        }
        let Some((lo, hi)) = project.planned_path_anchor(page, item.id) else { continue };
        let centre = Point::new(lo.x / 2.0 + hi.x / 2.0, lo.y / 2.0 + hi.y / 2.0);
        let half = ((hi.x - lo.x).min(hi.y - lo.y) * 0.5).clamp(0.1, 16.0);
        let point = |x: f64, y: f64| Point::new(centre.x + x * half, centre.y + y * half);
        let (zone_kind, planned_kind, label, caption) = match item.kind {
            PanelItemKind::Device { device } => {
                let Some(dev) = project.devices.get(&device) else { continue };
                let planned =
                    project.requirements.device_links.get(&device).and_then(|id| project.requirements.items.get(id));
                let caption = project.machine_device_caption(device).unwrap_or_else(|| dev.description.clone());
                (None, planned.map(|r| r.kind), project.device_selector(device), caption)
            }
            PanelItemKind::Location { location } => {
                let Some(loc) = project.structure.locations.get(&location) else { continue };
                let label = match loc.kind {
                    LocationKind::Cabinet => "Cabinet",
                    LocationKind::JunctionBox => "Junction box",
                    _ => "Location",
                };
                (
                    Some(loc.kind),
                    None,
                    project.location_designation(location),
                    if loc.description.is_empty() { label.into() } else { loc.description.clone() },
                )
            }
            _ => continue,
        };
        // A faint/dashed placement envelope preserves a visible boundary for route attachment.
        for pair in [lo, Point::new(hi.x, lo.y), hi, Point::new(lo.x, hi.y), lo].windows(2) {
            let span = (pair[1].x - pair[0].x).hypot(pair[1].y - pair[0].y);
            if span.is_finite() {
                let period = 3.2_f64.max(span / 48.0);
                for (a, b) in dash_pattern(pair[0], pair[1], period * 0.35, period) {
                    add_line(d, &ink, a, b)?;
                }
            }
        }
        if let Some(def) = graphic_symbol(project, item) {
            insert_symbol(d, def, centre, half * 1.65)?;
        } else if let PanelItemKind::Device { device } = item.kind
            && let Some(field) = FieldDevice::for_device(project, device)
        {
            field_glyphs::draw(d, centre, half, field.preset().glyph)?;
        } else {
            // These are view glyphs, not an inferred device type or a real size.
            match (zone_kind, planned_kind) {
                (Some(LocationKind::Cabinet), _) => {
                    add_rect(d, &ink, point(-0.67, -0.85), point(0.67, 0.85))?;
                    add_line(d, &ink, point(0.0, -0.84), point(0.0, 0.84))?;
                    add_line(d, &ink, point(0.22, -0.16), point(0.22, 0.16))?;
                    add_line(d, &ink, point(-0.22, -0.16), point(-0.22, 0.16))?;
                }
                (Some(LocationKind::JunctionBox), _) => {
                    add_rect(d, &ink, point(-0.68, -0.55), point(0.68, 0.55))?;
                    add_line(d, &ink, point(-0.88, 0.0), point(0.88, 0.0))?;
                    add_line(d, &ink, point(0.0, 0.0), point(0.0, -0.78))?;
                    add_circle(d, &ink, centre, half * 0.13)?;
                }
                (None, Some(RequirementKind::Motor)) => {
                    add_circle(d, &ink, centre, half * 0.72)?;
                    add_text(d, &ink, justified(centre, half * 0.85, "M", HAlign::Center, VAlign::Middle))?;
                }
                (None, Some(RequirementKind::Sensor)) => {
                    add_rect(d, &ink, point(-0.74, -0.46), point(0.20, 0.46))?;
                    add_line(d, &ink, point(-0.62, -0.32), point(-0.18, 0.32))?;
                    add_line(d, &ink, point(0.36, -0.34), point(0.61, 0.0))?;
                    add_line(d, &ink, point(0.61, 0.0), point(0.36, 0.34))?;
                    add_line(d, &ink, point(0.58, -0.50), point(0.94, 0.0))?;
                    add_line(d, &ink, point(0.94, 0.0), point(0.58, 0.50))?;
                }
                (None, Some(RequirementKind::Actuator)) => {
                    add_rect(d, &ink, point(-0.86, -0.43), point(0.34, 0.43))?;
                    add_line(d, &ink, point(-0.05, -0.43), point(-0.05, 0.43))?;
                    add_line(d, &ink, point(-0.05, 0.0), point(0.91, 0.0))?;
                }
                _ => {
                    add_circle(d, &ink, centre, half * 0.62)?;
                    add_line(d, &ink, point(-0.45, -0.45), point(0.45, 0.45))?;
                }
            }
        }
        add_text(d, &labels, justified(Point::new(centre.x, lo.y - 1.8), 3.5, &label, HAlign::Center, VAlign::Top))?;
        let caption: String = caption.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(40).collect();
        if !caption.is_empty() {
            add_text(
                d,
                &labels,
                if wiring {
                    justified(Point::new(centre.x, lo.y - 7.3), 3.2, &caption, HAlign::Center, VAlign::Top)
                } else {
                    justified(Point::new(centre.x, hi.y + 1.8), 3.5, &caption, HAlign::Center, VAlign::Bottom)
                },
            )?;
        }
    }
    if wiring {
        detailed::draw(d, project, page, groups)?;
    }
    Ok(())
}

fn graphic_symbol<'a>(project: &'a Project, item: &PanelItem) -> Option<&'a SymbolDef> {
    if let Some(id) = project.layout_symbols.get(&item.id) {
        return project.symbol(id).ok();
    }
    let PanelItemKind::Device { device } = item.kind else { return None };
    project
        .functions_of(device)
        .filter_map(|f| project.symbol(&f.symbol).ok())
        .find(|def| matches!(def.role, Role::Main | Role::Single) && !def.graphics.is_empty())
}

fn symbol_placement(symbol: &SymbolDef, centre: Point, size: f64) -> Option<(Point, f64)> {
    let (lo, hi) = symbol.bounds()?;
    let scale = size / (hi.x - lo.x).max(hi.y - lo.y).max(1.0);
    if scale <= 0.0 || !scale.is_finite() {
        return None;
    }
    let at = Point::new(centre.x - (lo.x / 2.0 + hi.x / 2.0) * scale, centre.y - (lo.y / 2.0 + hi.y / 2.0) * scale);
    Some((at, scale))
}

fn insert_symbol(d: &mut Drawing, symbol: &SymbolDef, centre: Point, size: f64) -> Result<()> {
    let Some((at, scale)) = symbol_placement(symbol, centre, size) else { return Ok(()) };

    let block = format!("workspace-{}", symbol.id.0);
    if !d.blocks.contains_key(&block) {
        let mut b = Block::new(&block);
        for graphic in &symbol.graphics {
            let kinds = match graphic {
                Graphic::Line { a, b } => vec![EntityKind::Line(Line { a: v(*a), b: v(*b) })],
                Graphic::Dashed { a, b } => crate::dashes(*a, *b)
                    .into_iter()
                    .map(|(a, b)| EntityKind::Line(Line { a: v(a), b: v(b) }))
                    .collect(),
                Graphic::Circle { center, radius } => {
                    vec![EntityKind::Circle(Circle { center: v(*center), radius: *radius })]
                }
                Graphic::Text { at, height, value } => vec![EntityKind::Text(text(*at, *height, value))],
                Graphic::Field { .. } => Vec::new(),
                other => cad::kinds(&ecad_model::symbol_edit::to_shape(other).0),
            };
            for kind in kinds {
                b.entities.push(Entity::new(d.new_handle(), kind));
            }
        }
        d.blocks.insert(block.clone(), Arc::new(b));
    }
    d.add(
        &Space::Model,
        on(LAYER_PANEL),
        EntityKind::Insert(Insert { block, insert: v(at), scale: Vec3::new(scale, scale, 1.0), ..Insert::default() }),
    )
    .map(|_| ())
    .map_err(|e| ViewError::Drawing(e.to_string()))
}

type WireBundles = std::collections::BTreeMap<
    (ecad_model::PanelItemId, ecad_model::PanelItemId),
    Vec<ecad_model::machine_wiring::MachineConductor>,
>;

fn wire_bundles(project: &Project, page: PageId) -> WireBundles {
    use ecad_model::Endpoint::Terminal;
    let lookup: std::collections::BTreeMap<_, _> = project
        .machine_terminals_by_block(page)
        .into_iter()
        .flat_map(|(block, ids)| ids.into_iter().map(move |id| (id, block)))
        .collect();
    let mut bundles = WireBundles::new();
    for wire in project.machine_conductors() {
        let (Terminal(from), Terminal(to)) = (wire.from, wire.to) else { continue };
        let Some((&a, &b)) = lookup.get(&from).zip(lookup.get(&to)) else { continue };
        if a != b {
            bundles.entry((a.min(b), a.max(b))).or_default().push(wire);
        }
    }
    bundles
}

fn draw_wires(
    d: &mut Drawing,
    project: &Project,
    page: PageId,
    groups: &std::collections::BTreeMap<ecad_model::SectionId, ecad_model::panel::MachineGroup>,
    bundles: WireBundles,
) -> Result<()> {
    let guides: std::collections::BTreeMap<_, _> =
        project.planned_paths_on(page).map(|p| ((p.from.min(p.to), p.from.max(p.to)), p)).collect();
    let mut ink = on("MACHINE_WIRES");
    ink.color = crate::Color::True(cadcraft_doc::color::Rgb(67, 171, 209));
    for ((a, b), mut wires) in bundles {
        let path = ecad_model::PlannedCablePath {
            id: ecad_model::PlannedPathId::from_u128(0),
            page,
            from: a,
            to: b,
            waypoints: guides
                .get(&(a, b))
                .map(|p| if p.from == a { p.waypoints.clone() } else { p.waypoints.iter().rev().copied().collect() })
                .unwrap_or_default(),
            spec: Default::default(),
        };
        let Some(points) = project.workspace_path_points(&path, groups) else { continue };
        let (Some(first), Some(last)) = (points.first(), points.last()) else { continue };
        let (dx, dy) = (last.x - first.x, last.y - first.y);
        let span = dx.hypot(dy);
        if !span.is_finite() || span <= 0.001 {
            continue;
        }
        wires.sort_by_key(|w| w.id);
        let count = wires.len() as f64;
        let step = 3.7_f64.min(19.0 / count);
        let mid = points
            .windows(2)
            .max_by(|a, b| {
                let len = |p: &[Point]| (p[1].x - p[0].x).hypot(p[1].y - p[0].y);
                len(a).total_cmp(&len(b))
            })
            .map(|p| Point::new(p[0].x / 2.0 + p[1].x / 2.0, p[0].y / 2.0 + p[1].y / 2.0));
        for (i, wire) in wires.into_iter().enumerate() {
            let offset = (i as f64 - (count - 1.0) / 2.0) * step;
            let shift = |p: Point| Point::new(p.x - dy / span * offset, p.y + dx / span * offset);
            for pair in points.windows(2) {
                add_line(d, &ink, shift(pair[0]), shift(pair[1]))?;
            }
            if count <= 4.0
                && let Some(at) = mid
            {
                let name = wire
                    .core
                    .as_ref()
                    .and_then(|c| project.cables.get(&c.cable).map(|k| format!("{}:{}", k.tag, c.core)))
                    .or(wire.number)
                    .unwrap_or_default();
                if !name.is_empty() {
                    let at = shift(at);
                    let label: String = name.chars().take(32).collect();
                    add_text(
                        d,
                        &ink,
                        justified(Point::new(at.x, at.y + 0.5), 2.7, &label, HAlign::Center, VAlign::Bottom),
                    )?;
                }
            }
        }
        if count > 4.0
            && let Some(at) = mid
        {
            add_text(
                d,
                &ink,
                justified(Point::new(at.x, at.y + 8.0), 3.3, &format!("{count} wires"), HAlign::Center, VAlign::Bottom),
            )?;
        }
    }
    Ok(())
}
