//! Layout pages: the mounting plate, door or machine at a standard scale, with its ducts, rails,
//! device footprints or front views, mechanical components, locations and the tags written on
//! them; on a door the cut-outs, mounting holes and their dimensions, on a machine the cable
//! routes with their lengths (M15).

use crate::{LAYER_PANEL, LAYER_TAGS, Result, add_circle, add_line, add_rect, add_text, dash_pattern, justified, on};
use cadcraft_doc::{Drawing, HAlign, VAlign};
use ecad_model::LayoutKind;
use ecad_model::product::CutoutShape;
use ecad_model::{PageId, Panel, PanelItemKind, Point, Project};
use std::f64::consts::FRAC_PI_2;

/// Character width of the stroke font as a fraction of the text height, with its spacing.
const CHAR_WIDTH: f64 = 0.9;
/// Footprints narrower than this on paper (mm) get their tag above, with their neighbours'.
const NARROW: f64 = 1.6;

pub(crate) fn draw(d: &mut Drawing, project: &Project, page: PageId, panel: Panel) -> Result<()> {
    let Some(frame) = project.panel_frame(page) else { return Ok(()) };
    let s = frame.scale;
    let origin = frame.origin;
    let (w, h) = (panel.width / s, panel.height / s);
    let map = |p: Point| frame.to_paper(p);
    let layer = on(LAYER_PANEL);
    let tags = on(LAYER_TAGS);
    add_rect(d, &layer, origin, Point::new(origin.x + w, origin.y + h))?;

    let has_plans = project.planned_paths_on(page).next().is_some();
    let paths = project.planned_paths_on(page);
    for path in paths {
        let Some(points) = project.planned_path_points(path) else { continue };
        let paper: Vec<_> = points.into_iter().map(map).collect();
        let length = |pair: &[Point]| (pair[1].x - pair[0].x).hypot(pair[1].y - pair[0].y);
        for pair in paper.windows(2) {
            let span = length(pair);
            if span.is_finite() {
                let period = 4.9_f64.max(span / 128.0);
                for (p, q) in dash_pattern(pair[0], pair[1], period * 0.65, period) {
                    add_line(d, &layer, p, q)?;
                }
            }
        }
        if let Some(pair) =
            paper.windows(2).filter(|pair| length(pair).is_finite()).max_by(|a, b| length(a).total_cmp(&length(b)))
            && length(pair) >= 15.0
        {
            let at = Point::new(pair[0].x / 2.0 + pair[1].x / 2.0, pair[0].y / 2.0 + pair[1].y / 2.0 + 1.0);
            add_text(d, &tags, justified(at, 2.4, "Planned", HAlign::Center, VAlign::Bottom))?;
        }
    }

    // Device footprints on paper: rails are hidden behind them.
    let devices: Vec<(ecad_model::DeviceId, Point, Point)> = project
        .panel_items_on(page)
        .into_iter()
        .filter_map(|i| match i.kind {
            PanelItemKind::Device { device } => {
                let (lo, hi) = project.panel_item_rect(i);
                Some((device, map(lo), map(hi)))
            }
            _ => None,
        })
        .collect();
    let narrow = |lo: Point, hi: Point| hi.x - lo.x < NARROW;

    for item in project.panel_items_on(page) {
        let (lo, hi) = project.panel_item_rect(item);
        let (lo, hi) = (map(lo), map(hi));
        let (pw, ph) = (hi.x - lo.x, hi.y - lo.y);
        let mid = Point::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0);
        match &item.kind {
            PanelItemKind::Duct { width, depth } => {
                add_rect(d, &layer, lo, hi)?;
                let label = format!("{} x {}", fmt(*width), fmt(*depth));
                label_in(d, &tags, mid, pw, ph, &label, 2.0)?;
            }
            PanelItemKind::Rail => {
                // Its edges and a dash-dot centre line, where no device covers it.
                let rects: Vec<(Point, Point)> = devices.iter().map(|(_, a, b)| (*a, *b)).collect();
                let along = |p: Point| if item.vertical { p.y } else { p.x };
                let across = |p: Point| if item.vertical { p.x } else { p.y };
                let point = |a: f64, c: f64| if item.vertical { Point::new(c, a) } else { Point::new(a, c) };
                let covered: Vec<(f64, f64)> = rects
                    .iter()
                    .filter(|(a, b)| across(*a) < across(hi) && across(lo) < across(*b))
                    .map(|(a, b)| (along(*a), along(*b)))
                    .collect();
                let free = uncovered((along(lo), along(hi)), &covered);
                for (a, b) in &free {
                    for c in [across(lo), across(hi)] {
                        add_line(d, &layer, point(*a, c), point(*b, c))?;
                    }
                    for (p, q) in dash_pattern(point(*a, across(mid)), point(*b, across(mid)), 4.0, 6.0) {
                        add_line(d, &layer, p, q)?;
                    }
                }
                for end in [along(lo), along(hi)] {
                    if free.iter().any(|(a, b)| *a <= end + 0.01 && end - 0.01 <= *b) {
                        add_line(d, &layer, point(end, across(lo)), point(end, across(hi)))?;
                    }
                }
            }
            PanelItemKind::Device { device } => {
                if project.layout_item_size(item).is_none() {
                    // Unknown dimensions are never replaced with a guessed size.
                    dashed_rect(d, &layer, lo, hi)?;
                } else {
                    let door = panel.kind == LayoutKind::Door;
                    let geometry = layout_geometry(project, *device, door);
                    let centre = project.layout_rect(item).centre();
                    if !geometry
                        .as_ref()
                        .is_some_and(|g| if door { g.front_extent().is_some() } else { g.body().is_some() })
                    {
                        add_rect(d, &layer, lo, hi)?;
                    }
                    if let Some(g) = &geometry {
                        draw_geometry(d, &layer, g, panel.kind, centre, item.rotation(), &map, s)?;
                    }
                    // Front-view artwork alone must not hide an existing, specified cut-out.
                    if door
                        && geometry.as_ref().is_none_or(|g| g.cutouts.is_empty())
                        && let Some(c) = project.device_cutout(*device)
                    {
                        let centre = map(centre);
                        match c.shape {
                            CutoutShape::Round { diameter } => {
                                dashed_circle(d, &layer, centre, diameter / 2.0 / s)?;
                            }
                            CutoutShape::Rectangle { width, height } => {
                                let (w, h) = if item.vertical { (height, width) } else { (width, height) };
                                let half = Point::new(w / 2.0 / s, h / 2.0 / s);
                                dashed_rect(
                                    d,
                                    &layer,
                                    Point::new(centre.x - half.x, centre.y - half.y),
                                    Point::new(centre.x + half.x, centre.y + half.y),
                                )?;
                            }
                        }
                        if geometry.as_ref().is_none_or(|g| g.door_holes.is_empty()) {
                            for hole in &c.holes {
                                let (hx, hy) = rotate((hole.x, hole.y), item.rotation());
                                add_circle(
                                    d,
                                    &layer,
                                    Point::new(centre.x + hx / s, centre.y + hy / s),
                                    hole.diameter / 2.0 / s,
                                )?;
                            }
                        }
                    }
                }
                // A device too narrow to write in is labelled with its neighbours, above them.
                if !narrow(lo, hi) {
                    let tag = project.device_label(*device);
                    label_in(d, &tags, mid, pw, ph, &tag, 2.0)?;
                }
                if has_plans
                    && let Some(row) =
                        project.requirements.device_links.get(device).and_then(|id| project.requirements.items.get(id))
                {
                    let kind = format!("{:?}", row.kind);
                    let label = if row.description.is_empty() { &kind } else { &row.description };
                    let label: String = label.chars().take(40).collect();
                    add_text(
                        d,
                        &tags,
                        justified(Point::new(mid.x, hi.y + 1.0), 3.1, &label, HAlign::Center, VAlign::Bottom),
                    )?;
                }
            }
            PanelItemKind::Product { product } => {
                if project.layout_item_size(item).is_some() {
                    add_rect(d, &layer, lo, hi)?;
                } else {
                    dashed_rect(d, &layer, lo, hi)?;
                }
                let label = project.parts.get(product).map(|p| p.number.clone()).unwrap_or_default();
                label_in(d, &tags, mid, pw, ph, &label, 1.8)?;
            }
            PanelItemKind::Location { location } => {
                if project.layout_item_size(item).is_some() {
                    add_rect(d, &layer, lo, hi)?;
                    let inset = 0.6_f64.min(pw / 4.0).min(ph / 4.0);
                    add_rect(
                        d,
                        &layer,
                        Point::new(lo.x + inset, lo.y + inset),
                        Point::new(hi.x - inset, hi.y - inset),
                    )?;
                } else {
                    dashed_rect(d, &layer, lo, hi)?;
                }
                label_in(d, &tags, mid, pw, ph, &project.location_designation(*location), 2.5)?;
                if has_plans && let Some(entry) = project.structure.locations.get(location) {
                    let kind = match entry.kind {
                        ecad_model::structure::LocationKind::Cabinet => "Cabinet",
                        ecad_model::structure::LocationKind::JunctionBox => "Junction box",
                        _ => "",
                    };
                    if !kind.is_empty() {
                        add_text(
                            d,
                            &tags,
                            justified(Point::new(mid.x, hi.y + 1.0), 3.1, kind, HAlign::Center, VAlign::Bottom),
                        )?;
                    }
                }
            }
        }
    }
    if panel.kind == LayoutKind::Door {
        door_dimensions(d, project, page, panel, &frame)?;
    }
    if panel.kind == LayoutKind::Machine {
        routes(d, project, page, &frame)?;
    }

    // Runs of narrow devices side by side share one label above them: `A3KA1 A3KA2`.
    let mut run: Vec<&(ecad_model::DeviceId, Point, Point)> = Vec::new();
    let mut sorted: Vec<&(ecad_model::DeviceId, Point, Point)> =
        devices.iter().filter(|(_, a, b)| narrow(*a, *b)).collect();
    sorted.sort_by(|a, b| (-a.1.y, a.1.x).partial_cmp(&(-b.1.y, b.1.x)).unwrap_or(std::cmp::Ordering::Equal));
    let flush = |d: &mut Drawing, run: &mut Vec<&(ecad_model::DeviceId, Point, Point)>| -> Result<()> {
        if let Some(first) = run.first() {
            let top = run.iter().map(|r| r.2.y).fold(f64::MIN, f64::max);
            let names: Vec<String> =
                run.iter().filter_map(|r| project.device(r.0).ok().map(|d| project.device_label(d.id))).collect();
            add_text(
                d,
                &tags,
                justified(Point::new(first.1.x, top + 0.5), 1.4, &shared_label(&names), HAlign::Left, VAlign::Bottom),
            )?;
        }
        run.clear();
        Ok(())
    };
    for dev in sorted {
        let joins = run.last().is_some_and(|last| (dev.1.x - last.2.x).abs() < 1.0 && (dev.1.y - last.1.y).abs() < 1.0);
        if !joins {
            flush(d, &mut run)?;
        }
        run.push(dev);
    }
    flush(d, &mut run)?;

    let what = match panel.kind {
        LayoutKind::Plate => "Plate",
        LayoutKind::Door => "Door",
        LayoutKind::Machine => "Machine",
    };
    let mut note = format!("{what} {} x {} mm, scale 1:{}", fmt(panel.width), fmt(panel.height), fmt(s));
    if let Some(l) = panel.location {
        note = format!("{note}, {}", project.location_designation(l));
    }
    add_text(d, &tags, justified(Point::new(origin.x, origin.y - 3.0), 2.5, &note, HAlign::Left, VAlign::Top))
}

/// A door's authored geometry belongs to the same part as its specified cut-out.
fn layout_geometry(
    project: &Project,
    device: ecad_model::DeviceId,
    door: bool,
) -> Option<ecad_model::component::ComponentGeometry> {
    if door { project.door_component_geometry(device) } else { project.device_geometry(device) }
}

/// A component's authored geometry in a layout item (C2): on a plate (or machine layout) its
/// footprint, mounting holes and dashed clearance envelope; on a door its front view, dashed
/// cut-outs and door holes. Centred on the item as placed and turned with it.
#[allow(clippy::too_many_arguments)]
fn draw_geometry(
    d: &mut Drawing,
    layer: &cadcraft_doc::Common,
    g: &ecad_model::component::ComponentGeometry,
    kind: LayoutKind,
    centre: Point,
    rotation: u16,
    map: &dyn Fn(Point) -> Point,
    s: f64,
) -> Result<()> {
    use ecad_model::cad::geometry::{Curve, geometry};
    let door = kind == LayoutKind::Door;
    let local = if door {
        g.door_origin()
    } else {
        g.body().map_or(Point::ZERO, |(lo, hi)| Point::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0))
    };
    let place = |p: Point| {
        let (x, y) = rotate((p.x - local.x, p.y - local.y), rotation);
        map(Point::new(centre.x + x, centre.y + y))
    };
    let cad = ecad_model::cad::Cad::default();
    let curves = |d: &mut Drawing, shape: &ecad_model::cad::Shape, dashed: bool| -> Result<()> {
        for c in geometry(&cad, shape, &ecad_model::cad::Transform::IDENTITY).curves {
            match c {
                Curve::Segment { a, b } if dashed => {
                    for (p, q) in dash_pattern(place(a), place(b), 1.5, 2.5) {
                        add_line(d, layer, p, q)?;
                    }
                }
                Curve::Segment { a, b } => add_line(d, layer, place(a), place(b))?,
                Curve::Circle { center, radius } if dashed => dashed_circle(d, layer, place(center), radius / s)?,
                Curve::Circle { center, radius } => add_circle(d, layer, place(center), radius / s)?,
                Curve::Arc { center, radius, start, end } => {
                    let sweep = (end - start).rem_euclid(360.0);
                    let center = place(center);
                    let radius = radius / s;
                    if sweep == 0.0 {
                        if dashed {
                            dashed_circle(d, layer, center, radius)?;
                        } else {
                            add_circle(d, layer, center, radius)?;
                        }
                    } else {
                        // Keep the true curve in the layout and CAD export; do not facet it.
                        let start = (start + f64::from(rotation)).rem_euclid(360.0);
                        let shape = ecad_model::cad::Shape::Arc { center, radius, start, end: start + sweep };
                        for entity in crate::cad::kinds(&shape) {
                            d.add(&cadcraft_doc::Space::Model, layer.clone(), entity)
                                .map_err(|e| crate::ViewError::Drawing(e.to_string()))?;
                        }
                    }
                }
            }
        }
        Ok(())
    };
    if door {
        for i in &g.front.items {
            curves(d, &i.shape, false)?;
        }
        for c in &g.cutouts {
            curves(d, c, true)?;
        }
        for h in &g.door_holes {
            add_circle(d, layer, place(h.at), h.diameter / 2.0 / s)?;
        }
    } else {
        for i in &g.footprint.items {
            curves(d, &i.shape, false)?;
        }
        for h in &g.mounting.holes {
            add_circle(d, layer, place(h.at), h.diameter / 2.0 / s)?;
        }
        if let Some(e) = g.clearance {
            curves(d, &ecad_model::cad::Shape::Rectangle { min: e.min, max: e.max }, true)?;
        }
    }
    Ok(())
}

/// Tags written together, their common start once: `O3KA0/1/5/6`, `A3KA1/2`; tags with no
/// common start side by side.
fn shared_label(tags: &[String]) -> String {
    let Some(first) = tags.first() else { return String::new() };
    let mut common = first.len();
    for t in &tags[1..] {
        common = common.min(first.bytes().zip(t.bytes()).take_while(|(a, b)| a == b).count());
    }
    // Cut before the numbers, so each tag keeps its whole number: O3KA|0, O3KA|1.
    while common > 0 && first.as_bytes()[common - 1].is_ascii_digit() {
        common -= 1;
    }
    if tags.len() < 2 || common == 0 || !first.is_char_boundary(common) {
        return tags.join(" ");
    }
    let rest: Vec<&str> = tags.iter().map(|t| t.get(common..).unwrap_or("")).collect();
    format!("{}{}", &first[..common], rest.join("/"))
}

/// The parts of `span` that none of `covered` covers.
fn uncovered(span: (f64, f64), covered: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut cuts: Vec<(f64, f64)> = covered.iter().map(|(a, b)| (a.min(*b), a.max(*b))).collect();
    cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    let mut at = span.0;
    for (a, b) in cuts {
        if a > at {
            out.push((at, a.min(span.1)));
        }
        at = at.max(b);
        if at >= span.1 {
            break;
        }
    }
    if at < span.1 {
        out.push((at, span.1));
    }
    out.retain(|(a, b)| b - a > 0.05);
    out
}

/// A label centred in a box `w` × `h` (paper mm): across if it fits, else reading upwards,
/// shrunk down to 1.2 mm high if it must.
fn label_in(
    d: &mut Drawing,
    layer: &cadcraft_doc::Common,
    at: Point,
    w: f64,
    h: f64,
    text: &str,
    height: f64,
) -> Result<()> {
    if text.is_empty() {
        return Ok(());
    }
    let n = text.chars().count() as f64;
    let fits = |room: f64, other: f64| (room / (n * CHAR_WIDTH)).min(other * 0.8).min(height);
    let (across, upright) = (fits(w - 0.6, h), fits(h - 0.6, w));
    let (size, rotate) = if across >= upright.min(height) { (across, false) } else { (upright, true) };
    let size = size.max(1.2);
    let mut t = justified(at, size, text, HAlign::Center, VAlign::Middle);
    if rotate {
        t.rotation = FRAC_PI_2;
    }
    add_text(d, layer, t)
}

/// A length without needless decimals, with a decimal comma: `60`, `2,5`.
fn fmt(v: f64) -> String {
    let s = format!("{}", (v * 100.0).round() / 100.0);
    s.replace('.', ",")
}

fn dashed_rect(d: &mut Drawing, layer: &cadcraft_doc::Common, lo: Point, hi: Point) -> Result<()> {
    let corners = [lo, Point::new(hi.x, lo.y), hi, Point::new(lo.x, hi.y), lo];
    for side in corners.windows(2) {
        for (a, b) in dash_pattern(side[0], side[1], 1.0, 1.8) {
            add_line(d, layer, a, b)?;
        }
    }
    Ok(())
}

/// A dashed circle as 24 short arcs drawn as chords, every other one.
fn dashed_circle(d: &mut Drawing, layer: &cadcraft_doc::Common, c: Point, r: f64) -> Result<()> {
    let n = 24;
    for k in (0..n).step_by(2) {
        let a = |k: usize| std::f64::consts::TAU * k as f64 / n as f64;
        add_line(
            d,
            layer,
            Point::new(c.x + r * a(k).cos(), c.y + r * a(k).sin()),
            Point::new(c.x + r * a(k + 1).cos(), c.y + r * a(k + 1).sin()),
        )?;
    }
    Ok(())
}

fn rotate((x, y): (f64, f64), degrees: u16) -> (f64, f64) {
    match degrees % 360 {
        90 => (-y, x),
        180 => (-x, -y),
        270 => (y, -x),
        _ => (x, y),
    }
}

/// A door's manufacturing dimensions: overall width and height, and ordinate dimensions of
/// every cut-out centre from the door's lower-left corner (values in mm, on the door), with each
/// cut-out's size beside it.
fn door_dimensions(
    d: &mut Drawing,
    project: &Project,
    page: PageId,
    panel: Panel,
    frame: &ecad_model::panel::PanelFrame,
) -> Result<()> {
    let layer = on(crate::LAYER_TAGS);
    let s = frame.scale;
    let o = frame.origin;
    let (w, h) = (panel.width / s, panel.height / s);
    // Overall sizes: below and to the left.
    let y = o.y - 9.0;
    add_line(d, &layer, Point::new(o.x, y), Point::new(o.x + w, y))?;
    for x in [o.x, o.x + w] {
        add_line(d, &layer, Point::new(x, y - 1.0), Point::new(x, y + 1.0))?;
    }
    add_text(
        d,
        &layer,
        justified(Point::new(o.x + w / 2.0, y - 0.6), 1.8, &fmt(panel.width), HAlign::Center, VAlign::Top),
    )?;
    let x = o.x - 9.0;
    add_line(d, &layer, Point::new(x, o.y), Point::new(x, o.y + h))?;
    for yy in [o.y, o.y + h] {
        add_line(d, &layer, Point::new(x - 1.0, yy), Point::new(x + 1.0, yy))?;
    }
    let mut t = justified(Point::new(x - 0.6, o.y + h / 2.0), 1.8, &fmt(panel.height), HAlign::Center, VAlign::Bottom);
    t.rotation = FRAC_PI_2;
    add_text(d, &layer, t)?;
    // Ordinates of the cut-out centres.
    let mut xs: Vec<f64> = Vec::new();
    let mut ys: Vec<f64> = Vec::new();
    for item in project.panel_items_on(page) {
        let PanelItemKind::Device { device } = item.kind else { continue };
        if project.layout_item_size(item).is_none() {
            continue;
        }
        let centre = project.layout_rect(item).centre();
        if let Some(g) = layout_geometry(project, device, true)
            && !g.cutouts.is_empty()
        {
            // Dimension the geometry actually drawn, never a conflicting old product cut-out.
            let origin = g.door_origin();
            let cad = ecad_model::cad::Cad::default();
            let place = |p: Point| {
                let (x, y) = rotate((p.x - origin.x, p.y - origin.y), item.rotation());
                Point::new(centre.x + x, centre.y + y)
            };
            for cutout in &g.cutouts {
                let Some((lo, hi)) = cad.bounds(cutout, &ecad_model::cad::Transform::IDENTITY) else { continue };
                let (a, b) = (place(lo), place(hi));
                let at = Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
                xs.push((at.x * 10.0).round() / 10.0);
                ys.push((at.y * 10.0).round() / 10.0);
                let width = (a.x - b.x).abs();
                let height = (a.y - b.y).abs();
                let size = match cutout {
                    ecad_model::cad::Shape::Circle { radius, .. } => format!("Ø{}", fmt(radius * 2.0)),
                    ecad_model::cad::Shape::Rectangle { .. } => format!("{}x{}", fmt(width), fmt(height)),
                    _ => format!("Bounds {}x{}", fmt(width), fmt(height)),
                };
                let p = frame.to_paper(Point::new(a.x.max(b.x), a.y.min(b.y)));
                add_text(
                    d,
                    &layer,
                    justified(Point::new(p.x + 0.4, p.y - 0.4), 1.2, &size, HAlign::Left, VAlign::Top),
                )?;
            }
            continue;
        }
        let Some(c) = project.device_cutout(device) else { continue };
        xs.push((centre.x * 10.0).round() / 10.0);
        ys.push((centre.y * 10.0).round() / 10.0);
        let size = match c.shape {
            CutoutShape::Round { diameter } => format!("Ø{}", fmt(diameter)),
            CutoutShape::Rectangle { width, height } => format!("{}x{}", fmt(width), fmt(height)),
        };
        let r = project.cutout_rect(item, c);
        let p = frame.to_paper(Point::new(r.max.x, r.min.y));
        add_text(d, &layer, justified(Point::new(p.x + 0.4, p.y - 0.4), 1.2, &size, HAlign::Left, VAlign::Top))?;
    }
    xs.sort_by(f64::total_cmp);
    xs.dedup();
    ys.sort_by(f64::total_cmp);
    ys.dedup();
    let y = o.y - 3.0;
    for vx in xs {
        let px = o.x + vx / s;
        add_line(d, &layer, Point::new(px, o.y), Point::new(px, y))?;
        let mut t = justified(Point::new(px, y - 0.4), 1.4, &fmt(vx), HAlign::Right, VAlign::Middle);
        t.rotation = FRAC_PI_2;
        add_text(d, &layer, t)?;
    }
    let x = o.x - 3.0;
    for vy in ys {
        let py = o.y + vy / s;
        add_line(d, &layer, Point::new(o.x, py), Point::new(x, py))?;
        add_text(d, &layer, justified(Point::new(x - 0.4, py), 1.4, &fmt(vy), HAlign::Right, VAlign::Middle))?;
    }
    Ok(())
}

/// Cable routes on a machine layout: each a polyline labelled with its tag and length (metres,
/// calculated) or "length unknown".
fn routes(d: &mut Drawing, project: &Project, page: PageId, frame: &ecad_model::panel::PanelFrame) -> Result<()> {
    let layer = on(LAYER_PANEL);
    let tags = on(crate::LAYER_TAGS);
    for (cable, r) in project.cable_routes.iter().filter(|(_, r)| r.page == Some(page)) {
        let pts: Vec<Point> = r.points.iter().map(|p| frame.to_paper(*p)).collect();
        for w in pts.windows(2) {
            add_line(d, &layer, w[0], w[1])?;
        }
        let Some(seg) = pts.windows(2).max_by(|a, b| {
            let l = |w: &[Point]| (w[1].x - w[0].x).hypot(w[1].y - w[0].y);
            l(a).total_cmp(&l(b))
        }) else {
            continue;
        };
        let mid = Point::new((seg[0].x + seg[1].x) / 2.0, (seg[0].y + seg[1].y) / 2.0);
        let l = project.cable_length(*cable);
        let text = match l.total {
            Some(t) => format!("{} {} m", l.tag, fmt(t / 1000.0)),
            None => format!("{} length unknown", l.tag),
        };
        add_text(d, &tags, justified(Point::new(mid.x, mid.y + 0.6), 1.6, &text, HAlign::Center, VAlign::Bottom))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authored_arc_stays_a_native_scaled_rotated_arc() {
        use cadcraft_doc::{EntityKind, Space};
        use ecad_model::{
            cad::{Item, Shape},
            component::ComponentGeometry,
        };
        let mut d = Drawing::new_metric();
        let mut g = ComponentGeometry::default();
        g.footprint.items.push(Item {
            shape: Shape::Arc { center: Point::ZERO, radius: 8.0, start: 5.0, end: 65.0 },
            style: Default::default(),
        });
        draw_geometry(
            &mut d,
            &on("0"),
            &g,
            LayoutKind::Plate,
            Point::ZERO,
            90,
            &|p| Point::new(p.x / 2.0, p.y / 2.0),
            2.0,
        )
        .unwrap();
        let mut items = d.space(&Space::Model).unwrap().iter();
        let Some(entity) = items.next() else { panic!("expected native arc") };
        let EntityKind::Arc(arc) = &entity.kind else { panic!("component curve was not a native arc") };
        assert_eq!(arc.radius, 4.0);
        assert!((arc.start.to_degrees() - 95.0).abs() < 1e-8);
        assert!((arc.end.to_degrees() - 155.0).abs() < 1e-8);
        assert!(items.next().is_none());
    }

    #[test]
    fn narrow_devices_share_a_label_and_rails_hide_behind_devices() {
        let tags = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(shared_label(&tags(&["O3KA0", "O3KA1", "O3KA5", "O3KA6"])), "O3KA0/1/5/6");
        assert_eq!(shared_label(&tags(&["A3KA1", "A3KA12"])), "A3KA1/12", "the number stays whole");
        assert_eq!(shared_label(&tags(&["-K1", "X2"])), "-K1 X2");
        assert_eq!(uncovered((0.0, 100.0), &[(10.0, 20.0), (15.0, 30.0), (90.0, 120.0)]), [(0.0, 10.0), (30.0, 90.0)]);
    }
}
