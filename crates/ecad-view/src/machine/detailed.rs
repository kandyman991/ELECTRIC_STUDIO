//! Terminal-level projection. Every blue route is one canonical wire. Geometry is
//! view-only; crossing lines and neighbouring pins never imply connectivity.
use super::*;
use ecad_model::machine_wiring::MachineConductor;
use ecad_model::{Direction, Endpoint, PanelItemId, TerminalId};
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
struct Pin {
    block: PanelItemId,
    at: Point,
    escape: Point,
    leaves: Direction,
    caption: String,
}

fn step(p: Point, dir: Direction, n: f64) -> Point {
    match dir {
        Direction::Left => Point::new(p.x - n, p.y),
        Direction::Right => Point::new(p.x + n, p.y),
        Direction::Up => Point::new(p.x, p.y + n),
        Direction::Down => Point::new(p.x, p.y - n),
    }
}

fn pin_caption(project: &Project, item: &PanelItem, t: &ecad_model::TerminalEntry) -> String {
    let many_devices = !matches!(item.kind, PanelItemKind::Device { .. });
    let base = if many_devices {
        format!("{}:{}", project.devices[&t.device].tag, t.designation)
    } else {
        t.designation.clone()
    };
    let display = if t.point.is_empty() { base } else { format!("{base}/{}", t.point) };
    display.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(24).collect()
}

fn visible_pins(
    project: &Project,
    page: PageId,
    groups: &BTreeMap<ecad_model::SectionId, ecad_model::panel::MachineGroup>,
) -> BTreeMap<TerminalId, Pin> {
    let mut result = BTreeMap::new();
    for (block, ids) in project.machine_terminals_by_block(page) {
        if project.machine_section(block).is_some_and(|id| groups.contains_key(&id)) {
            continue;
        }
        let item = &project.panel_items[&block];
        let (lo, hi) = project.panel_item_rect(item);
        let centre = Point::new(lo.x / 2.0 + hi.x / 2.0, lo.y / 2.0 + hi.y / 2.0);
        let half = ((hi.x - lo.x).min(hi.y - lo.y) * 0.5).clamp(0.1, 16.0);
        let symbol = graphic_symbol(project, item)
            .and_then(|def| symbol_placement(def, centre, half * 1.65).map(|(origin, scale)| (def, origin, scale)));
        let mut generic = Vec::new();
        for id in ids {
            let t = &project.terminals[&id];
            let point = symbol.and_then(|(def, origin, scale)| {
                let bound = project
                    .functions_of(t.device)
                    .filter(|f| f.symbol == def.id)
                    .find_map(|f| f.terminals.iter().find_map(|(name, terminal)| (*terminal == id).then_some(name)));
                let name =
                    bound.map(String::as_str).or_else(|| t.point.is_empty().then_some(t.designation.as_str()))?;
                let cp = def.connection_points.iter().find(|pt| pt.name == name)?;
                let at = Point::new(origin.x + cp.at.x * scale, origin.y + cp.at.y * scale);
                Some((at, cp.leaves))
            });
            if let Some((at, leaves)) = point {
                let escape = match leaves {
                    Direction::Left => Point::new(lo.x.min(at.x) - 3.0, at.y),
                    Direction::Right => Point::new(hi.x.max(at.x) + 3.0, at.y),
                    Direction::Up => Point::new(at.x, hi.y.max(at.y) + 3.0),
                    Direction::Down => Point::new(at.x, lo.y.min(at.y) - 3.0),
                };
                result.insert(id, Pin { block, at, escape, leaves, caption: pin_caption(project, item, t) });
            } else {
                generic.push(t);
            }
        }
        // Both actual sides of one terminal share a row, not a terminal identity.
        generic.sort_by(|a, b| {
            let number = |name: &str| name.parse::<u64>().unwrap_or(u64::MAX);
            a.device
                .cmp(&b.device)
                .then_with(|| number(&a.designation).cmp(&number(&b.designation)))
                .then(a.designation.cmp(&b.designation))
                .then(a.group.cmp(&b.group))
                .then(a.point.cmp(&b.point))
                .then(a.id.cmp(&b.id))
        });
        let mut rows = Vec::new();
        for t in generic {
            if rows.last().is_none_or(|(g, _): &(ecad_model::connectivity::GroupId, Vec<_>)| *g != t.group) {
                rows.push((t.group, Vec::new()));
            }
            rows.last_mut().expect("group just added").1.push(t);
        }
        let count = rows.len();
        for (i, (_, peers)) in rows.into_iter().enumerate() {
            let y = centre.y + ((count - 1) as f64 / 2.0 - i as f64) * 4.5;
            for (j, t) in peers.into_iter().enumerate() {
                let left = if t.point == "1" {
                    true
                } else if t.point == "2" {
                    false
                } else {
                    matches!(item.kind, PanelItemKind::Location { .. }) && j == 0
                };
                let delta = if t.point == "1" || t.point == "2" { 0.0 } else { j as f64 * 2.3 };
                let (x, leaves) = if left { (lo.x, Direction::Left) } else { (hi.x, Direction::Right) };
                let at = Point::new(x, y - delta);
                result.insert(
                    t.id,
                    Pin { block, at, escape: step(at, leaves, 3.0), leaves, caption: pin_caption(project, item, t) },
                );
            }
        }
    }
    result
}

fn wire_label(project: &Project, wire: &MachineConductor) -> String {
    let core =
        wire.core.as_ref().and_then(|core| project.cables.get(&core.cable).map(|c| format!("{}:{}", c.tag, core.core)));
    let number = wire.number.as_deref().filter(|n| !n.is_empty());
    let label = match (number, core) {
        (Some(n), Some(c)) => format!("{n} · {c}"),
        (Some(n), None) => n.into(),
        (None, Some(c)) => c,
        (None, None) => String::new(),
    };
    label.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(36).collect()
}

fn route(a: &Pin, b: &Pin, lane: usize, guides: &[Point]) -> Vec<Point> {
    let pitch = lane as f64 * 3.6;
    let a_exit = step(a.escape, a.leaves, pitch);
    let b_exit = step(b.escape, b.leaves, pitch);
    let mut path = vec![a.at, a_exit];
    if !guides.is_empty() {
        // Guides remain view-only. A small lane offset keeps multiple named wires readable.
        path.extend(guides.iter().map(|p| Point::new(p.x + pitch * 0.45, p.y + pitch)));
    } else if a.block == b.block {
        let y = a_exit.y.max(b_exit.y) + 7.0 + pitch;
        path.extend([Point::new(a_exit.x, y), Point::new(b_exit.x, y)]);
    } else {
        let lane_x = a.escape.x / 2.0 + b.escape.x / 2.0 + pitch;
        path.extend([Point::new(lane_x, a_exit.y), Point::new(lane_x, b_exit.y)]);
    }
    path.extend([b_exit, b.at]);
    path.dedup();
    path
}

pub(super) fn draw(
    d: &mut Drawing,
    project: &Project,
    page: PageId,
    groups: &BTreeMap<ecad_model::SectionId, ecad_model::panel::MachineGroup>,
) -> Result<()> {
    let pins = visible_pins(project, page, groups);
    let guides: BTreeMap<_, _> =
        project.planned_paths_on(page).map(|p| ((p.from.min(p.to), p.from.max(p.to)), p)).collect();
    let mut wire_ink = on("MACHINE_WIRES");
    wire_ink.color = crate::Color::True(cadcraft_doc::color::Rgb(67, 171, 209));
    let mut bridge_ink = on("MACHINE_BRIDGES");
    bridge_ink.color = crate::Color::True(cadcraft_doc::color::Rgb(205, 143, 57));
    let mut pin_ink = on("MACHINE_PINS");
    pin_ink.color = crate::Color::True(cadcraft_doc::color::Rgb(55, 176, 138));
    let mut counts = BTreeMap::new();
    for wire in project.machine_conductors() {
        let (Endpoint::Terminal(a), Endpoint::Terminal(b)) = (wire.from, wire.to) else { continue };
        let Some((from, to)) = pins.get(&a).zip(pins.get(&b)) else { continue };
        let (a, b) = (from.block, to.block);
        let pair = (a.min(b), a.max(b));
        let lane = counts.entry(pair).or_insert(0);
        let mut turns = guides.get(&pair).map(|p| p.waypoints.clone()).unwrap_or_default();
        if guides.get(&pair).is_some_and(|p| p.from != a) {
            turns.reverse();
        }
        let points = route(from, to, *lane, &turns);
        *lane += 1;
        for pair in points.windows(2) {
            add_line(d, &wire_ink, pair[0], pair[1])?;
        }
        let label = wire_label(project, &wire);
        if !label.is_empty() {
            let len = |p: &[Point]| (p[1].x - p[0].x).hypot(p[1].y - p[0].y);
            if let Some(p) = points.windows(2).max_by(|a, b| len(a).total_cmp(&len(b))) {
                let mid = Point::new(p[0].x / 2.0 + p[1].x / 2.0, p[0].y / 2.0 + p[1].y / 2.0 + 1.2);
                add_text(d, &wire_ink, justified(mid, 2.3, &label, HAlign::Center, VAlign::Bottom))?;
            }
        }
    }
    for bridge in &project.bridges {
        if let Some((a, b)) = pins.get(&bridge.a).zip(pins.get(&bridge.b))
            && a.at != b.at
        {
            add_line(d, &bridge_ink, a.at, b.at)?;
        }
    }
    for pin in pins.values() {
        add_circle(d, &pin_ink, pin.at, 0.82)?;
        let at = step(pin.at, pin.leaves, 1.45);
        let (ha, va) = match pin.leaves {
            Direction::Left => (HAlign::Right, VAlign::Bottom),
            Direction::Right => (HAlign::Left, VAlign::Bottom),
            Direction::Up => (HAlign::Center, VAlign::Bottom),
            Direction::Down => (HAlign::Center, VAlign::Top),
        };
        add_text(d, &pin_ink, justified(at, 2.25, &pin.caption, ha, va))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detail_routes_keep_the_exact_ends_even_when_a_guide_is_shared() {
        let pin = |block, x, y, leaves| Pin {
            block: PanelItemId::from_u128(block),
            at: Point::new(x, y),
            escape: step(Point::new(x, y), leaves, 3.0),
            leaves,
            caption: String::new(),
        };
        let a = pin(1, 21.0, 45.0, Direction::Up);
        let b = pin(2, 102.0, 26.0, Direction::Left);
        let c = pin(1, 26.0, 45.0, Direction::Up);
        let d = pin(2, 102.0, 30.0, Direction::Left);
        let guide = [Point::new(66.0, 60.0)];
        let first = route(&a, &b, 0, &guide);
        let second = route(&c, &d, 1, &guide);
        assert_eq!((first[0], *first.last().unwrap()), (a.at, b.at));
        assert_eq!((second[0], *second.last().unwrap()), (c.at, d.at));
        assert_ne!(first[2], second[2]);
    }
}
