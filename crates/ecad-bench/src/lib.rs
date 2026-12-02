//! Benchmark harness: representative projects, the workloads run on them, and what a run
//! measures.
//!
//! Every run reports **deterministic counts** (what the workload produced: devices, nets,
//! findings, the content hash...) that must be identical on every machine, and **measurements**
//! (wall time per iteration, peak resident memory) that are only comparable on one machine
//! under recorded conditions. CI checks the counts on every PR and runs the smoke size as a
//! performance smoke test; baselines for time and memory come from the controlled run
//! (`bench/run-controlled.sh`). See `bench/README.md`.

use ecad_model::underlay::{Underlay, UnderlayShapes, Units, UnitsFrom};
use ecad_model::{
    ADDRESS, BoxId, CableCore, CableId, Command, ConnectionId, DeviceId, FunctionId, PageId, PanelItemId,
    PanelItemKind, Point, Project, SYMBOL,
};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;
use uuid::Uuid;

/// Errors are reported as text: the harness only prints them.
pub type Result<T> = std::result::Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// The representative projects.
pub const PROJECTS: [&str; 4] = ["conveyor", "reference", "synthetic", "cad"];

/// The workloads, each run in a process of its own.
pub const WORKLOADS: [&str; 8] = ["open", "save", "edit", "check", "netlist", "hash", "render", "pdf"];

/// How big a run is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Size {
    /// Small enough for every PR.
    Smoke,
    /// The controlled run: the large synthetic project, more iterations.
    Full,
}

impl Size {
    pub fn parse(s: &str) -> Result<Size> {
        match s {
            "smoke" => Ok(Size::Smoke),
            "full" => Ok(Size::Full),
            _ => Err(format!("unknown size `{s}` (smoke or full)")),
        }
    }

    /// Copies of the conveyor in the synthetic project: about 50 devices each.
    pub fn copies(self) -> usize {
        match self {
            Size::Smoke => 4,
            Size::Full => 40,
        }
    }

    /// Annotations and logo inserts in the `cad` project's large drawing (C0).
    pub fn cad(self) -> (usize, usize) {
        match self {
            Size::Smoke => (2_000, 200),
            Size::Full => (50_000, 5_000),
        }
    }

    /// Points in the synthetic project's generated underlay.
    pub fn underlay_points(self) -> usize {
        match self {
            Size::Smoke => 20_000,
            Size::Full => 400_000,
        }
    }

    pub fn iterations(self) -> usize {
        match self {
            Size::Smoke => 3,
            Size::Full => 10,
        }
    }
}

/// Build a representative project. `underlay` replaces the synthetic project's generated
/// underlay with a real drawing (a local DXF or DWG; never committed).
pub fn project(name: &str, size: Size, underlay: Option<&Path>) -> Result<Project> {
    match name {
        "conveyor" => ecad_model::conveyor::conveyor().map_err(err),
        "reference" => ecad_model::reference::reference_project().map_err(err),
        "scoped" => synthetic_project(size.copies(), true),
        "cad" => cad_drawing(size),
        "synthetic" => {
            let mut p = synthetic(size.copies())?;
            let shapes = match underlay {
                Some(path) => {
                    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    ecad_view::underlay::import(&bytes, &name).map_err(err)?.shapes
                }
                None => generated_underlay(size.underlay_points()),
            };
            put_underlay(&mut p, shapes)?;
            Ok(p)
        }
        _ => Err(format!("unknown project `{name}` ({})", PROJECTS.join(", "))),
    }
}

/// A large native CAD drawing (C0): the CAD sample with `n` mixed annotations (lines,
/// polylines, circles, texts, hatches, dimensions) and `m` inserts of the logo block (a frame,
/// an image and two attributes each) in a grid, all on page 1. Deterministic ids.
pub fn cad_drawing(size: Size) -> Result<Project> {
    use ecad_model::cad::{Annotation, AnnotationId, Dimension, DimensionKind, Fill, Shape, Style};
    let (n, m) = size.cad();
    let mut p = ecad_model::sample::with_cad().map_err(err)?;
    let page = ecad_model::sample::PAGE_1;
    let o = p.sheet.origin;
    let mut commands = Vec::with_capacity(n + m);
    for i in 0..n {
        let x = o.x + 20.0 + (i % 100) as f64 * 3.8;
        let y = o.y + 40.0 + ((i / 100) % 60) as f64 * 3.5;
        let at = Point::new(x, y);
        let shape = match i % 6 {
            0 => Shape::Line { a: at, b: Point::new(x + 3.0, y + 2.0) },
            1 => Shape::Polyline {
                points: vec![at, Point::new(x + 1.0, y + 2.0), Point::new(x + 3.0, y)],
                closed: false,
            },
            2 => Shape::Circle { center: at, radius: 1.2 },
            3 => Shape::Text { at, height: 1.8, value: format!("N{i}"), rotation: 0.0, align: Default::default() },
            4 => Shape::Hatch {
                boundary: vec![at, Point::new(x + 3.0, y), Point::new(x + 3.0, y + 2.0)],
                fill: if i % 12 == 4 { Fill::Solid } else { Fill::Lines { angle: 45.0, spacing: 0.5 } },
            },
            _ => Shape::Dimension(Dimension {
                kind: DimensionKind::Aligned,
                a: at,
                b: Point::new(x + 3.0, y + 1.0),
                c: None,
                offset: 1.0,
                text_height: 1.0,
                precision: 1,
                text: None,
                measures: None,
            }),
        };
        let id = AnnotationId(Uuid::from_u128(0xca_0000_0000 + i as u128));
        commands.push(Command::AddAnnotation(Box::new(Annotation {
            id,
            page,
            shape,
            style: Style::default(),
            order: i as u64,
        })));
    }
    for j in 0..m {
        let at = Point::new(o.x + 10.0 + (j % 20) as f64 * 20.0, o.y + 30.0 + (j / 20 % 25) as f64 * 10.0);
        let shape = Shape::Insert {
            block: ecad_model::sample::LOGO_BLOCK,
            at,
            rotation: (j % 4) as f64 * 90.0,
            scale: 0.25,
            values: BTreeMap::from([("DRAWN".to_owned(), format!("E{j}"))]),
        };
        let id = AnnotationId(Uuid::from_u128(0xcb_0000_0000 + j as u128));
        commands.push(Command::AddAnnotation(Box::new(Annotation {
            id,
            page,
            shape,
            style: Style { layer: Some(ecad_model::sample::CAD_LOGO), ..Style::default() },
            order: (n + j) as u64,
        })));
    }
    p.apply(Command::Batch(commands)).map_err(err)?;
    Ok(p)
}

/// The conveyor `copies` times over, as one project: a line of identical machines. Copy `k`
/// (from 1) gets new ids, tags prefixed `=M<k+1>` (no section or location of its own: the
/// copies are schematic-first, the first machine has the conveyor's structure), its pages numbered `<k+1>.<page>`, its wire
/// numbers prefixed, its PLC addresses moved up by two bytes per copy and its PLC symbols
/// suffixed. Built through commands, so it is as valid as the conveyor.
pub fn synthetic(copies: usize) -> Result<Project> {
    synthetic_project(copies, false)
}

fn synthetic_project(copies: usize, scoped: bool) -> Result<Project> {
    let base = ecad_model::conveyor::conveyor().map_err(err)?;
    let mut p = base.clone();
    if scoped {
        p.apply(Command::SetTagScope(ecad_model::numbering::TagScope::Section)).map_err(err)?;
    }
    for k in 1..copies {
        let section = if scoped {
            let id = ecad_model::SectionId(remap(k, Uuid::nil()));
            p.apply(Command::AddSection(ecad_model::structure::Section::new(id, &format!("M{}", k + 1), None)))
                .map_err(err)?;
            Some(id)
        } else {
            None
        };
        for cmd in copy_commands(&base, k, section)? {
            p.apply(cmd).map_err(err)?;
        }
    }
    Ok(p)
}

const NAMESPACE: Uuid = Uuid::from_u128(0x6563_6164_2d62_656e_6368_2d63_6f70_7900);

fn remap(k: usize, id: Uuid) -> Uuid {
    Uuid::new_v5(&NAMESPACE, format!("{k}/{id}").as_bytes())
}

/// `I0.3` moved up by `bytes` bytes: `I8.3`.
fn shift_address(address: &str, bytes: u32) -> String {
    let (area, rest) = address.split_at(address.find(|c: char| c.is_ascii_digit()).unwrap_or(address.len()));
    match rest.split_once('.').and_then(|(b, bit)| b.parse::<u32>().ok().map(|b| (b, bit))) {
        Some((byte, bit)) => format!("{area}{}.{bit}", byte + bytes),
        None => address.to_owned(),
    }
}

fn copy_commands(base: &Project, k: usize, section: Option<ecad_model::SectionId>) -> Result<Vec<Command>> {
    let machine = format!("=M{}", k + 1);
    let page_id = |id: PageId| PageId(remap(k, id.0));
    let device_id = |id: DeviceId| DeviceId(remap(k, id.0));
    let cable_id = |id: CableId| CableId(remap(k, id.0));
    let pages_per_copy = u32::try_from(base.pages.len()).map_err(err)?;
    let k32 = u32::try_from(k).map_err(err)?;
    let mut out = Vec::new();
    for page in base.pages.values() {
        let mut page = page.clone();
        page.id = page_id(page.id);
        page.name = format!("{}.{}", k + 1, page.name);
        page.order += u64::from(k32 * pages_per_copy) * ecad_model::PAGE_STEP;
        out.push(Command::AddPage(page));
    }
    for d in base.devices.values() {
        let mut d = d.clone();
        d.id = device_id(d.id);
        // The default fixture encodes the machine in the tag. Scoped copies share product
        // tags and distinguish the machines using their section.
        if section.is_none() {
            d.tag = format!("{machine}{}", d.tag);
        }
        (d.section, d.location) = (section, None);
        out.push(Command::AddDevice(d));
    }
    // Each machine's potentials keep their names in a scope of their own (D33): one line of
    // machines, independent networks with the same labels.
    for n in base.nodes.values() {
        let mut n = n.clone();
        n.id = ecad_model::NodeId(remap(k, n.id.0));
        if n.kind != ecad_model::NodeKind::Junction {
            n.scope = machine.clone();
        }
        out.push(Command::AddNode(n));
    }
    for f in base.functions.values() {
        let mut f = f.clone();
        f.id = FunctionId(remap(k, f.id.0));
        if !f.device.is_none() {
            f.device = device_id(f.device);
        }
        f.node = f.node.map(|n| ecad_model::NodeId(remap(k, n.0)));
        f.page = page_id(f.page);
        // New terminals for the copy, with the same designations and channel data.
        f.designations = base.designations_of(&f);
        f.properties = base.properties_of(&f);
        f.terminals.clear();
        if let Some(a) = f.properties.get_mut(ADDRESS) {
            *a = shift_address(a, 2 * k32);
        }
        if let Some(s) = f.properties.get_mut(SYMBOL).filter(|s| !s.is_empty()) {
            *s = format!("{s}_M{}", k + 1);
        }
        out.push(Command::Place(f));
    }
    for c in base.cables.values() {
        let mut c = c.clone();
        c.id = cable_id(c.id);
        c.tag = format!("{machine}{}", c.tag);
        out.push(Command::AddCable(c));
    }
    for c in base.connections.values() {
        let mut c = c.clone();
        c.id = ConnectionId(remap(k, c.id.0));
        c.from.function = FunctionId(remap(k, c.from.function.0));
        c.to.function = FunctionId(remap(k, c.to.function.0));
        c.wire_number = c.wire_number.map(|n| format!("M{}.{n}", k + 1));
        c.spec.cable = c.spec.cable.map(|cc| CableCore { cable: cable_id(cc.cable), core: cc.core });
        out.push(Command::Connect(c));
    }
    for b in base.boxes.values() {
        let mut b = b.clone();
        b.id = BoxId(remap(k, b.id.0));
        b.page = page_id(b.page);
        b.location = None;
        out.push(Command::AddBox(b));
    }
    for (page, panel) in &base.panels {
        out.push(Command::SetPanel { page: page_id(*page), panel: Some(*panel) });
    }
    for item in base.panel_items.values() {
        let mut item = item.clone();
        item.id = PanelItemId(remap(k, item.id.0));
        item.page = page_id(item.page);
        if let PanelItemKind::Device { device } = &mut item.kind {
            *device = device_id(*device);
        }
        out.push(Command::AddPanelItem(item));
    }
    Ok(out)
}

/// A deterministic drawing of about `points` points: a building plan of rooms, walls and
/// cable routes, the kind of DWG a retrofit starts from.
pub fn generated_underlay(points: usize) -> UnderlayShapes {
    let (width, height) = (400.0, 270.0);
    let mut seed: u64 = 0x5eed;
    let mut next = move || {
        // xorshift64*: deterministic on every platform.
        seed ^= seed >> 12;
        seed ^= seed << 25;
        seed ^= seed >> 27;
        (seed.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut lines = Vec::new();
    let mut total = 0;
    while total < points {
        // A closed room outline, then a route of a few segments.
        let (x, y) = (next() * (width - 20.0), next() * (height - 20.0));
        let (w, h) = (2.0 + next() * 18.0, 2.0 + next() * 18.0);
        lines.push(vec![
            Point::new(x, y),
            Point::new(x + w, y),
            Point::new(x + w, y + h),
            Point::new(x, y + h),
            Point::new(x, y),
        ]);
        let mut route = vec![Point::new(x + w / 2.0, y + h / 2.0)];
        for _ in 0..5 {
            let last = route[route.len() - 1];
            let step = (next() - 0.5) * 30.0;
            let p = if route.len() % 2 == 0 {
                Point::new(last.x, (last.y + step).clamp(0.0, height))
            } else {
                Point::new((last.x + step).clamp(0.0, width), last.y)
            };
            route.push(p);
        }
        total += 5 + route.len();
        lines.push(route);
    }
    UnderlayShapes { lines, fills: Vec::new(), width, height }
}

/// Put `shapes` behind the first page, placed as an import places it.
fn put_underlay(p: &mut Project, shapes: UnderlayShapes) -> Result<()> {
    let page = p.pages_in_order().first().map(|pg| pg.id).ok_or("no pages")?;
    let (lo, hi) = p.sheet.frame();
    let (at, scale, _) = Underlay::placement(&shapes, Point::new(0.0, 0.0), Units::Millimetres, lo, hi);
    let underlay = Underlay {
        source: "generated".into(),
        shapes: Arc::new(shapes),
        at,
        scale,
        visible: true,
        units: Units::Millimetres,
        units_from: UnitsFrom::Assumed,
    };
    p.apply(Command::SetUnderlay { page, underlay: Some(Box::new(underlay)) }).map(drop).map_err(err)
}

/// The deterministic description of a project.
pub fn project_counts(p: &Project) -> Result<BTreeMap<String, serde_json::Value>> {
    let c = p.connectivity();
    let n = p.netlist();
    let underlay_points: usize = p.underlays.values().map(|u| u.shapes.points()).sum();
    Ok([
        ("pages", p.pages.len().into()),
        ("devices", p.devices.len().into()),
        ("drawings", p.functions.len().into()),
        ("wires", p.connections.len().into()),
        ("terminals", c.terminals.len().into()),
        ("nodes", c.nodes.len().into()),
        ("nets", n.nets.len().into()),
        ("underlayPoints", underlay_points.into()),
        ("contentHash", p.content_hash().map_err(err)?.into()),
    ]
    .into_iter()
    .chain((!p.annotations.is_empty()).then(|| ("annotations", p.annotations.len().into())))
    .map(|(k, v): (&str, serde_json::Value)| (k.to_owned(), v))
    .collect())
}

/// One workload's result.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub project: String,
    pub workload: String,
    pub size: Size,
    /// The project's deterministic description, then what the workload produced.
    pub counts: BTreeMap<String, serde_json::Value>,
    pub iterations: usize,
    /// Wall time of each iteration, ns. The first is process-first, after setup; later iterations are warm.
    pub times_ns: Vec<u64>,
    /// Peak resident memory while building the project, KiB (Linux; `null` elsewhere).
    pub setup_peak_kib: Option<u64>,
    /// Peak resident memory during the iterations, KiB, after resetting the peak (Linux).
    pub peak_kib: Option<u64>,
}

/// The peak resident set size of this process, KiB (`VmHWM`), on Linux.
pub fn peak_rss_kib() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with("VmHWM:"))?;
    line.split_whitespace().nth(1)?.parse().ok()
}

/// Reset the peak resident set size to the current one, on Linux; `false` where not possible.
fn reset_peak_rss() -> bool {
    std::fs::write("/proc/self/clear_refs", "5").is_ok()
}

/// Build the project and run one workload `iterations` times (0: build only, to measure the
/// setup alone).
pub fn run(project_name: &str, workload: &str, size: Size, iterations: usize, underlay: Option<&Path>) -> Result<Run> {
    if !WORKLOADS.contains(&workload) {
        return Err(format!("unknown workload `{workload}` ({})", WORKLOADS.join(", ")));
    }
    let mut p = project(project_name, size, underlay)?;
    let mut counts = project_counts(&p)?;
    let tmp = tempfile::tempdir().map_err(err)?;
    let dir = tmp.path().join("project");
    if workload == "open" {
        ecad_project::save(&p, &dir).map_err(err)?;
    }
    let pages: Vec<PageId> = p.pages_in_order().iter().map(|pg| pg.id).collect();
    // The edit: move one drawing back and forth, then run the checks, as the editor does.
    let moved = p.functions.values().next().map(|f| (f.id, f.position)).ok_or("no drawings")?;
    let setup_peak_kib = peak_rss_kib();
    let reset = reset_peak_rss();

    let mut times_ns = Vec::with_capacity(iterations);
    let mut produced: BTreeMap<String, serde_json::Value> = BTreeMap::new();
    for i in 0..iterations {
        let start = Instant::now();
        let out: Vec<(&str, serde_json::Value)> = match workload {
            "open" => {
                let q = ecad_project::load(&dir).map_err(err)?;
                vec![("loadedDevices", q.devices.len().into())]
            }
            "save" => {
                ecad_project::save(&p, &dir).map_err(err)?;
                vec![("saved", true.into())]
            }
            "edit" => {
                let (id, at) = moved;
                let dx = if i % 2 == 0 { 4.0 } else { 0.0 };
                p.apply(Command::Move { id, to: Point::new(at.x + dx, at.y) }).map_err(err)?;
                let findings = ecad_rules::check(&p);
                vec![("findings", findings.len().into())]
            }
            "check" => {
                let findings = ecad_rules::check(&p);
                let errors = findings.iter().filter(|c| c.severity == ecad_rules::Severity::Error).count();
                vec![("findings", findings.len().into()), ("errors", errors.into())]
            }
            "netlist" => {
                let n = p.netlist();
                vec![("nets", n.nets.len().into()), ("unresolved", n.unresolved.len().into())]
            }
            "hash" => vec![("hash", p.content_hash().map_err(err)?.into())],
            "render" => {
                let mut primitives = 0;
                for page in &pages {
                    primitives += ecad_view::page_primitives(&p, *page, [0, 0, 0]).map_err(err)?.len();
                }
                vec![("primitives", primitives.into())]
            }
            "pdf" => {
                let bytes = ecad_view::project_pdf(&p).map_err(err)?;
                vec![("pdfNonEmpty", (!bytes.is_empty()).into())]
            }
            _ => Vec::new(),
        };
        times_ns.push(u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX));
        produced = out.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
    }
    counts.extend(produced);
    Ok(Run {
        project: project_name.to_owned(),
        workload: workload.to_owned(),
        size,
        counts,
        iterations,
        times_ns,
        setup_peak_kib,
        peak_kib: if reset { peak_rss_kib() } else { None },
    })
}

/// Prepare an on-disk fixture before any filesystem cache eviction.
pub fn prepare_open(project_name: &str, size: Size, underlay: Option<&Path>, dir: &Path) -> Result<()> {
    let p = project(project_name, size, underlay)?;
    ecad_project::save(&p, dir).map_err(err)?;
    Ok(())
}

/// Measure an existing fixture without reading or writing it before the first timed load.
/// Cache eviction, when requested, must be performed by the controlled-run caller.
pub fn measure_open(project_name: &str, size: Size, dir: &Path) -> Result<Run> {
    if !PROJECTS.contains(&project_name) {
        return Err(format!("unknown project {project_name}"));
    }
    let iterations = size.iterations();
    let setup_peak_kib = peak_rss_kib();
    let reset = reset_peak_rss();
    let mut times_ns = Vec::with_capacity(iterations);
    let mut last = None;
    for _ in 0..iterations {
        drop(last.take());
        let start = Instant::now();
        let p = ecad_project::load(dir).map_err(err)?;
        times_ns.push(u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX));
        last = Some(p);
    }
    let peak_kib = if reset { peak_rss_kib() } else { None };
    let p = last.ok_or("no loads measured")?;
    let mut counts = project_counts(&p)?;
    counts.insert("loadedDevices".into(), p.devices.len().into());
    Ok(Run {
        project: project_name.to_owned(),
        workload: "open".into(),
        size,
        counts,
        iterations,
        times_ns,
        setup_peak_kib,
        peak_kib,
    })
}

/// Products in the synthetic catalogue (M9): a manufacturer price list of this many rows.
pub fn catalogue_rows(size: Size) -> usize {
    match size {
        Size::Smoke => 2_000,
        Size::Full => 50_000,
    }
}

/// A synthetic manufacturer list: `rows` products from 20 makers (the same numbers repeat across
/// makers), classes, typed values, an unknown column and a value that can't be read.
pub fn catalogue_csv(rows: usize) -> String {
    let mut out =
        String::from("Order number;Manufacturer;Description;Class;Rated current;Width;Height;Article ID;Prezzo\n");
    for i in 0..rows {
        let maker = i % 20;
        let class = if i % 10 == 0 { "contactor" } else { "terminal" };
        let current = if i % 97 == 0 { "about 9".to_owned() } else { format!("{} A", 1 + i % 40) };
        out += &format!(
            "EX-{:06};Maker {maker:02};Product {i} of maker {maker};{class};{current};{};90;K{i};{},{:02}\n",
            i / 20,
            5 + i % 40,
            i % 300,
            i % 100
        );
    }
    out
}

/// The large-catalogue workload (M9): import a synthetic list into a new library (plan and
/// one transaction), reopen it, plan the same list again (all unchanged), search it, take one
/// product into the conveyor and save. Deterministic counts beside wall times and peak memory.
pub fn catalogue(size: Size) -> Result<serde_json::Value> {
    use ecad_model::catalogue::{Action, Decisions, ImportProfile, Parsed, plan_import};
    use ecad_model::product::{Origin, Provenance, sha256_hex};
    let rows = catalogue_rows(size);
    let csv = catalogue_csv(rows);
    let tmp = tempfile::tempdir().map_err(err)?;
    let dir = tmp.path().join("library");
    let lib = ecad_project::library::create(&dir, "Synthetic", "bench").map_err(err)?;
    let profile = ImportProfile { source: "Synthetic list".into(), ..ImportProfile::default() };
    let prov = Provenance::new(Origin::Imported, "bench", "synthetic.csv", "");
    let hash = sha256_hex(csv.as_bytes());
    let setup_peak_kib = peak_rss_kib();
    let mut times = BTreeMap::new();
    let mut time = |name: &str, start: Instant| {
        times.insert(name.to_owned(), start.elapsed().as_nanos() as u64);
    };
    // Parsing: the same reader the importer uses, with its bounds.
    let start = Instant::now();
    let parsed: Parsed = parse_catalogue(&csv, &profile)?;
    time("parse", start);
    let start = Instant::now();
    let plan = plan_import(&lib.catalogue, &profile, &parsed, "synthetic.csv", &hash, &Decisions::default(), &prov);
    time("plan", start);
    let added = plan.count(Action::Add);
    let (unparsed, suggested) = (plan.unparsed.len(), plan.warnings.iter().filter(|w| w.contains("suggested")).count());
    let admitted = ecad_model::catalogue::admit(&lib.catalogue, &plan)?;
    let change = ecad_project::library::Change {
        library: plan.library,
        base_generation: plan.base_generation,
        base_digest: plan.base_digest.clone(),
        by: "bench".into(),
        kind: "import".into(),
        summary: plan.summary(),
        manufacturers: admitted.manufacturers,
        products: admitted.products,
        sources: vec![(plan.source.clone(), admitted.source)],
        snapshots: admitted.snapshots.into_iter().map(|(_, b)| b).collect(),
        ..ecad_project::library::Change::default()
    };
    drop(plan);
    drop(lib);
    let start = Instant::now();
    ecad_project::library::commit(&dir, change).map_err(err)?;
    time("commit", start);
    let start = Instant::now();
    let lib = ecad_project::library::open(&dir).map_err(err)?;
    time("open", start);
    let start = Instant::now();
    let again = plan_import(&lib.catalogue, &profile, &parsed, "synthetic.csv", &hash, &Decisions::default(), &prov);
    time("replan", start);
    let (unchanged, conflicts) =
        (again.count(Action::Unchanged), again.entries.iter().map(|e| e.conflicts.len()).sum::<usize>());
    drop(again);
    let start = Instant::now();
    let hits = lib.catalogue.search("contactor maker 07", 1000).len();
    time("search", start);
    let start = Instant::now();
    let report = ecad_project::library::verify(&dir, false).map_err(err)?;
    time("verify", start);
    let mut p = ecad_model::conveyor::conveyor().map_err(err)?;
    let first = lib.catalogue.products.values().next().ok_or("empty library")?.clone();
    let rev = lib.manifest.products.get(&first.id).ok_or("no revision")?.revision.clone();
    let bytes = lib.object(&rev).map_err(err)?;
    let start = Instant::now();
    p.apply(Command::AddObjects([(rev.clone(), ecad_model::product::Object::new(bytes))].into())).map_err(err)?;
    p.apply(Command::AddPart(ecad_model::catalogue::take(&lib.catalogue, &first, &rev))).map_err(err)?;
    ecad_project::save(&p, &tmp.path().join("project")).map_err(err)?;
    time("take_and_save", start);
    let objects = std::fs::read_dir(dir.join("objects")).map_err(err)?.count();
    Ok(serde_json::json!({
        "workload": "catalogue",
        "size": size,
        "counts": {
            "rows": rows,
            "candidates": parsed.candidates.len(),
            "added": added,
            "manufacturers": lib.manifest.manufacturers.len(),
            "products": lib.catalogue.products.len(),
            "unchanged": unchanged,
            "conflicts": conflicts,
            "unparsed": unparsed,
            "suggested": suggested,
            "searchHits": hits,
            "objects": objects,
            "intact": report.intact(),
            "problems": lib.problems.len(),
        },
        "timesNs": times,
        "setupPeakKib": setup_peak_kib,
        "peakKib": peak_rss_kib(),
    }))
}

fn parse_catalogue(csv: &str, profile: &ecad_model::catalogue::ImportProfile) -> Result<ecad_model::catalogue::Parsed> {
    // The bench has no dependency on the exchange crate's file readers; parse the simple
    // synthetic layout the same way: header, `;`, typed values, unknown columns kept.
    use ecad_model::catalogue::{Candidate, Parsed};
    use ecad_model::product::{Decimal, Spec, parse_spec, spec_def};
    let mut lines = csv.lines();
    let header: Vec<&str> = lines.next().ok_or("empty")?.split(';').collect();
    let mut parsed = Parsed { header_row: 1, ..Parsed::default() };
    parsed.columns = header.iter().map(|h| ((*h).to_owned(), String::new())).collect();
    let current = spec_def("rated_current").ok_or("spec")?;
    for (i, line) in lines.enumerate() {
        let f: Vec<&str> = line.split(';').collect();
        let mut c =
            Candidate { row: i + 2, manufacturer: f[1].into(), source_key: f[7].into(), ..Candidate::default() };
        c.fields.insert("number".into(), serde_json::json!(f[0]));
        c.fields.insert("description".into(), serde_json::json!(f[2]));
        c.fields.insert("class".into(), serde_json::json!(f[3]));
        let value = parse_spec(current, f[4], Decimal::Auto);
        if value.is_none() {
            c.unparsed.push(format!("rated_current: `{}`", f[4]));
        }
        let spec = Spec { name: "rated_current".into(), unknown: false, raw: f[4].into(), value };
        c.fields.insert("spec/rated_current".into(), serde_json::to_value(spec).map_err(err)?);
        c.fields.insert("width".into(), serde_json::json!(f[5].parse::<f64>().map_err(err)?));
        c.fields.insert("height".into(), serde_json::json!(f[6].parse::<f64>().map_err(err)?));
        let price = Spec { name: "Prezzo".into(), unknown: true, raw: f[8].into(), value: None };
        c.fields.insert("spec/Prezzo".into(), serde_json::to_value(price).map_err(err)?);
        parsed.candidates.push(c);
        parsed.rows_read += 1;
    }
    let _ = profile;
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_move_up_by_whole_bytes() {
        assert_eq!(shift_address("I0.3", 4), "I4.3");
        assert_eq!(shift_address("Q12.7", 2), "Q14.7");
        assert_eq!(shift_address("%I1.0", 2), "%I3.0");
        assert_eq!(shift_address("nonsense", 2), "nonsense");
    }

    #[test]
    fn the_synthetic_line_is_valid_and_deterministic() {
        let p = synthetic(3).unwrap();
        let base = ecad_model::conveyor::conveyor().unwrap();
        assert_eq!(p.devices.len(), 3 * base.devices.len());
        assert_eq!(p.connections.len(), 3 * base.connections.len());
        let errors: Vec<_> =
            ecad_rules::check(&p).into_iter().filter(|c| c.severity == ecad_rules::Severity::Error).collect();
        assert!(errors.is_empty(), "{errors:#?}");
        assert!(p.connectivity().ambiguities.is_empty());
        assert_eq!(p.netlist().nets.len(), 3 * base.netlist().nets.len(), "copies are separate machines");
        assert_eq!(synthetic(3).unwrap().content_hash().unwrap(), p.content_hash().unwrap());
    }

    #[test]
    fn the_generated_underlay_is_valid_and_deterministic() {
        let a = generated_underlay(5_000);
        assert!(a.points() >= 5_000);
        assert!(a.is_valid());
        assert_eq!(a, generated_underlay(5_000));
    }

    #[test]
    fn prepared_open_matches_regular_open_counts() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("project");
        assert!(measure_open("conveyor", Size::Smoke, &dir).is_err());
        prepare_open("conveyor", Size::Smoke, None, &dir).unwrap();
        let measured = measure_open("conveyor", Size::Smoke, &dir).unwrap();
        let regular = run("conveyor", "open", Size::Smoke, 1, None).unwrap();
        assert_eq!(measured.counts, regular.counts);
        assert_eq!(measured.times_ns.len(), Size::Smoke.iterations());
    }

    #[test]
    fn every_workload_runs_on_the_conveyor() {
        for w in WORKLOADS {
            let r = run("conveyor", w, Size::Smoke, 1, None).unwrap();
            assert_eq!(r.times_ns.len(), 1, "{w}");
            assert_eq!(r.counts["wires"], ecad_model::conveyor::conveyor().unwrap().connections.len());
        }
    }
}
