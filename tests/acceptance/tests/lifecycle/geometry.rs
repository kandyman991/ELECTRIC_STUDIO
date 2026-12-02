//! C2 acceptance in the cumulative conveyor scenario: the symbol and component geometry
//! editors on the installed conveyor, inside a modification package, driven exactly as the app
//! drives the session. A black-box safety relay symbol drawn with the C1 tools and reused; the
//! motor protector's footprint from a DXF and the E-stop's door front, used by the plate and door
//! layouts; SVG imports, malicious content disabled and reported; a graphical-only edit of a used
//! symbol; a used connection point moved only after its impact was previewed and confirmed;
//! ambiguous and incompatible changes refused; installed equipment kept in place; byte-exact undo
//! and redo; save, reopen, archive and interrupted-save recovery; baselines unchanged, approval
//! invalidated, release restricted until approved again. Imports run in the contained worker.

use super::*;
use ecad_editor::session::{Button, Session, UiEvent};
use ecad_model::{Direction, PageId, Point, SymbolId};
use std::collections::BTreeMap;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/c2");

fn fixture(name: &str) -> String {
    format!("{FIXTURES}/{name}")
}

fn worker() {
    ecad_view::worker::use_worker(env!("CARGO_BIN_EXE_geometry-worker").into());
}

fn engineering_files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    files(root).into_iter().filter(|(p, _)| !p.starts_with(".ecad")).collect()
}

/// The electrical identity of a project: netlist, devices, terminals, wires, nodes, numbering.
fn electrical(p: &Project) -> String {
    format!(
        "{:?}{:?}{:?}{:?}{:?}{:?}{:?}{:?}",
        p.netlist(),
        p.devices,
        p.terminals,
        p.connections,
        p.undrawn,
        p.nodes,
        p.numbering,
        p.functions
    )
}

/// The engineering definition: without workflow records (one per save, by design) and durable
/// objects (never deleted automatically, M9: an undone asset leaves its object unreferenced).
fn definition_files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    engineering_files(root)
        .into_iter()
        .filter(|(p, _)| !p.starts_with("changes") && !p.starts_with("objects"))
        .collect()
}

fn objects(root: &Path) -> BTreeSet<String> {
    engineering_files(root)
        .into_keys()
        .filter(|p| p.starts_with("objects"))
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect()
}

/// Regenerate the documentation set when anything in it is stale.
fn regenerate(root: &Path) {
    let p = ecad_project::load(root).unwrap();
    let ctx = ecad_editor::library::Context::load(root, &p, &person());
    if registry::lower_with(&ctx, &p, "generate_documentation", &json!({})).is_ok() {
        edit(root, &[("generate_documentation", json!({}))]).unwrap();
    }
}

/// The paths whose bytes differ.
fn differing(a: &BTreeMap<PathBuf, Vec<u8>>, b: &BTreeMap<PathBuf, Vec<u8>>) -> Vec<PathBuf> {
    a.keys().chain(b.keys()).filter(|k| a.get(*k) != b.get(*k)).cloned().collect::<BTreeSet<_>>().into_iter().collect()
}

fn placements(p: &Project) -> Vec<(String, Point, bool)> {
    let mut v: Vec<_> = p.panel_items.values().map(|i| (i.id.0.to_string(), i.at, i.vertical)).collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

fn page(p: &Project, name: &str) -> PageId {
    p.pages.values().find(|pg| pg.name == name).unwrap().id
}

struct App {
    s: Session,
}

impl App {
    fn open(root: &Path) -> App {
        let mut s = Session::open(root).unwrap();
        s.handle(UiEvent::Resize { width: 1600.0, height: 1000.0 });
        App { s }
    }
    fn ev(&mut self, e: UiEvent) {
        self.s.handle(e);
    }
    fn frame(&self) -> ecad_editor::session::Frame {
        self.s.frame(None, [255; 3])
    }
    fn status(&self) -> String {
        self.frame().status
    }
    fn ws(&self) -> ecad_editor::session::WorkspaceInfo {
        let f = self.frame();
        f.workspace.unwrap_or_else(|| panic!("no editor open: {}", f.status))
    }
    /// The project as the editor sees it (the scratch project while an editor is open).
    fn project(&self) -> &Project {
        self.s.editor().project()
    }
    fn layer(&self, name: &str) -> String {
        self.project()
            .cad
            .layers
            .values()
            .find(|l| l.name == name)
            .unwrap_or_else(|| panic!("no layer {name}"))
            .id
            .0
            .to_string()
    }
    fn page_name(&self) -> String {
        self.project().pages[&self.s.editor().page()].name.clone()
    }
    fn add(&mut self, layer: &str, shape: Value) {
        let (page, layer) = (self.page_name(), self.layer(layer));
        let before = self.project().annotations.len();
        self.ev(UiEvent::CadOp {
            op: "add_annotation".into(),
            args: json!({"page": page, "record": {"shape": shape, "style": {"layer": layer}}}),
        });
        assert_eq!(self.project().annotations.len(), before + 1, "{}", self.status());
    }
    /// The C1 rectangle tool with typed coordinates, on `layer` made active.
    fn rectangle(&mut self, layer: &str, from: (f64, f64), size: (f64, f64)) {
        let mut settings = self.frame().cad.settings;
        settings.layer = Some(ecad_model::cad::LayerId(self.layer(layer).parse().unwrap()));
        self.ev(UiEvent::CadSettings { settings });
        self.ev(UiEvent::Tool { tool: "cad:rectangle".into() });
        let before = self.project().annotations.len();
        self.ev(UiEvent::CadInput { text: format!("{};{}", from.0, from.1) });
        self.ev(UiEvent::CadInput { text: format!("@{};{}", size.0, size.1) });
        self.ev(UiEvent::Key { key: ecad_editor::KeyName::Escape });
        self.ev(UiEvent::Tool { tool: "select".into() });
        assert_eq!(self.project().annotations.len(), before + 1, "{}", self.status());
    }
    fn on_layer(&self, layer: &str) -> Vec<String> {
        let id = self.layer(layer);
        let mut v: Vec<String> = self
            .project()
            .annotations
            .values()
            .filter(|a| a.style.layer.is_some_and(|l| l.0.to_string() == id))
            .map(|a| a.id.0.to_string())
            .collect();
        v.sort();
        v
    }
    fn remove(&mut self, ids: &[String]) {
        if ids.is_empty() {
            return;
        }
        self.ev(UiEvent::CadOp { op: "remove_annotations".into(), args: json!({"ids": ids.join(" ")}) });
    }
    /// The connection point insert called `name`.
    fn point(&self, name: &str) -> String {
        self.project()
            .annotations
            .values()
            .find(|a| matches!(&a.shape, ecad_model::cad::Shape::Insert { block, values, .. }
                if *block == ecad_editor::workspace::POINT_BLOCK && values.get("NAME").map(String::as_str) == Some(name)))
            .unwrap_or_else(|| panic!("no point {name}"))
            .id
            .0
            .to_string()
    }
    fn import(&mut self, file: &str, scale: Option<f64>, preview: bool, layers: &[(&str, &str)]) {
        let layers = layers.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect();
        self.ev(UiEvent::WorkspaceImport { file: fixture(file), scale, preview, layers });
    }
    fn save(&mut self, confirm: Option<String>, fields: bool) {
        self.ev(UiEvent::WorkspaceSave { remap: BTreeMap::new(), confirm, fields });
    }
    fn undo_all(&mut self) -> usize {
        let mut n = 0;
        while self.s.editor().undo_label().is_some() {
            self.ev(UiEvent::Key { key: ecad_editor::KeyName::Undo });
            n += 1;
        }
        n
    }
}

/// An interrupted save of `after` over `before` recovers to one of them exactly, never a mix.
fn interrupted_save_recovers(
    before: &[(PathBuf, Vec<u8>)],
    after: &[(PathBuf, Vec<u8>)],
    old: &Project,
    new: &Project,
) {
    let a: BTreeMap<_, _> = before.iter().map(|(p, b)| (p.clone(), b.clone())).collect();
    let b: BTreeMap<_, _> = after.iter().map(|(p, b)| (p.clone(), b.clone())).collect();
    let object = |p: &Path| p.starts_with(".ecad/objects");
    let replace: Vec<PathBuf> =
        b.iter().filter(|(p, v)| !object(p) && a.get(*p) != Some(*v)).map(|(p, _)| p.clone()).collect();
    let delete: Vec<PathBuf> = a.keys().filter(|p| !object(p) && !b.contains_key(*p)).cloned().collect();
    assert!(replace.iter().any(|p| p.starts_with("symbols")), "{replace:?}");
    for publish in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let write = |path: &Path, bytes: &[u8]| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        };
        for (path, bytes) in &a {
            write(&root.join(path), bytes);
        }
        for (path, bytes) in b.iter().filter(|(p, _)| object(p) && !a.contains_key(*p)) {
            write(&root.join(path), bytes);
        }
        for path in &replace {
            write(&root.join(format!("{}{}", path.to_string_lossy(), ecad_project::store::STAGED)), &b[path]);
        }
        if publish {
            let names = |ps: &[PathBuf]| ps.iter().map(|p| p.to_string_lossy().replace('\\', "/")).collect::<Vec<_>>();
            write(
                &root.join(ecad_project::store::JOURNAL),
                &serde_json::to_vec(&json!({"replace": names(&replace), "delete": names(&delete)})).unwrap(),
            );
            let first = &replace[0];
            let staged = root.join(format!("{}{}", first.to_string_lossy(), ecad_project::store::STAGED));
            if root.join(first).exists() {
                std::fs::remove_file(root.join(first)).unwrap();
            }
            std::fs::rename(staged, root.join(first)).unwrap();
        }
        let recovered = ecad_project::load(root).unwrap();
        assert!(&recovered == if publish { new } else { old }, "recovery publish={publish}");
        assert!(state::verify(root, &Quiet).unwrap().clean());
        assert!(!ecad_project::store::has_staged(root).unwrap());
    }
}

#[test]
fn symbol_and_component_geometry_on_the_installed_conveyor() {
    worker();
    let tmp = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = tmp.path();
    prepared_retrofit_original(root);
    edit(root, &[("generate_documentation", json!({}))]).unwrap();
    let (release0, _) = initial_as_built(root);
    let installed = ecad_project::load(root).unwrap();
    let wired = electrical(&installed);
    let installed_files = engineering_files(root);

    // 0. Outside a modification package an editor opens and draws on its scratch pages, but
    //    saving is refused and the editor stays open with the work; cancelling changes nothing.
    let mut app = App::open(root);
    app.ev(UiEvent::OpenSymbolEditor { symbol: String::new(), mode: "new".into(), id: "es.safety_relay_2ch".into() });
    app.rectangle("Graphics", (0.0, 0.0), (40.0, 60.0));
    app.save(None, false);
    assert!(app.status().contains("modification package"), "{}", app.status());
    assert!(app.frame().workspace.is_some(), "the work stays open");
    app.ev(UiEvent::Save);
    assert!(app.status().contains("save or cancel"), "the project is out of reach: {}", app.status());
    app.ev(UiEvent::WorkspaceCancel);
    assert!(app.frame().workspace.is_none());
    drop(app);
    assert_eq!(differing(&engineering_files(root), &installed_files), Vec::<PathBuf>::new());

    // The package, and a door layout for the E-stop (M15) before any geometry exists.
    lifecycle::open_package(
        root,
        &person(),
        "Symbols and geometry",
        "Safety relay symbol; protector and E-stop geometry",
    )
    .unwrap();
    let mut ops: Vec<(&str, Value)> = [
        ("width", "60"),
        ("height", "60"),
        ("depth", "45"),
        ("mounting", "door"),
        ("cutout", "round 22.5 holes 0,-24,3.2"),
    ]
    .into_iter()
    .map(|(field, value)| ("edit_product", json!({"product": "EX-ES-2NC", "field": field, "value": value})))
    .collect();
    ops.push(("add_layout_page", json!({"kind": "door", "width": 600, "height": 800, "location": "+CAB.D", "margin": 30, "name": "L2", "after": "L1"})));
    ops.push(("place_on_layout", json!({"page": "L2", "device": "-S0", "x": 300, "y": 500})));
    edit(root, &ops).unwrap();
    let start = ecad_project::load(root).unwrap();
    let start_files = engineering_files(root);
    // The door layout needs the layouts format (M15); C2 adds none of its own.
    let format = ecad_project::format_of(root).unwrap();
    let laid_out = placements(&start);
    let (l1, l2) = (page(&start, "L1"), page(&start, "L2"));
    let (svg_l1, svg_l2) = (ecad_view::page_svg(&start, l1).unwrap(), ecad_view::page_svg(&start, l2).unwrap());
    let annotations = start.annotations.len();

    let mut app = App::open(root);

    // 1–3. A black-box safety relay symbol: body drawn with the C1 rectangle tool, the tag and
    //      product fields, six named connection points with their wire directions, its
    //      properties, the origin moved to the body's centre; checked, saved, one undo step.
    app.ev(UiEvent::OpenSymbolEditor { symbol: String::new(), mode: "new".into(), id: "es.safety_relay_2ch".into() });
    app.rectangle("Graphics", (0.0, 0.0), (40.0, 60.0));
    app.add("Fields", json!({"type":"text","at":{"x":42,"y":56},"height":2.5,"value":"{tag}"}));
    app.add("Fields", json!({"type":"text","at":{"x":42,"y":51},"height":2.5,"value":"{product}"}));
    for (name, x, y, leaves) in [
        ("A1", 5.0, 60.0, Direction::Up),
        ("S11", 15.0, 60.0, Direction::Up),
        ("13", 30.0, 60.0, Direction::Up),
        ("A2", 5.0, 0.0, Direction::Down),
        ("S12", 15.0, 0.0, Direction::Down),
        ("14", 30.0, 0.0, Direction::Down),
    ] {
        app.ev(UiEvent::WorkspaceAddPoint { name: name.into(), x, y, leaves });
    }
    let mut meta = app.ws().symbol.unwrap();
    meta.description = "Safety relay, two channels (black box)".into();
    meta.tag_prefix = "K".into();
    meta.category = "Safety".into();
    app.ev(UiEvent::WorkspaceMeta { record: json!(meta) });
    app.ev(UiEvent::WorkspaceSetOrigin { x: 20.0, y: 30.0 });
    let info = app.ws();
    assert!(info.problems.is_empty() && info.issues.iter().all(|(e, _)| !e), "{info:?}");
    let drawn: ecad_model::SymbolDef = serde_json::from_value(info.record.unwrap()).unwrap();
    assert_eq!(drawn.connection_points[0].at, Point::new(-15.0, 30.0), "the origin moved everything");
    assert!(drawn.graphics.iter().any(|g| matches!(g, ecad_model::Graphic::Field { field, .. } if field == "tag")));
    app.save(None, false);
    assert!(app.frame().workspace.is_none(), "{}", app.status());
    let relay = app.project().symbols[&SymbolId::new("es.safety_relay_2ch")].clone();
    assert_eq!(relay.connection_points.len(), 6);
    assert_eq!(relay.role, ecad_model::Role::Single, "no electrical behaviour inferred from graphics");
    //    Reused: placed on a schematic page it offers its six points; the placement is then
    //    taken back so the electrical identity checks below stay exact.
    let schematic = start
        .pages_in_order()
        .into_iter()
        .find(|pg| !start.panels.contains_key(&pg.id) && !start.is_document_page(pg.id))
        .unwrap()
        .id;
    app.ev(UiEvent::ShowPage { id: schematic });
    let o = start.sheet.origin;
    let at = Point::new(((o.x + 440.0) / 4.0).round() * 4.0, ((o.y + 320.0) / 4.0).round() * 4.0);
    app.ev(UiEvent::Tool { tool: "es.safety_relay_2ch".into() });
    let (x, y) = app.s.view().to_screen(at);
    app.ev(UiEvent::PointerMove { x, y });
    app.ev(UiEvent::PointerDown { x, y, button: Button::Primary });
    app.ev(UiEvent::PointerUp { x, y, button: Button::Primary });
    app.ev(UiEvent::Tool { tool: "select".into() });
    let placed: Vec<_> = app.project().functions.values().filter(|f| f.symbol == relay.id).collect();
    assert_eq!(placed.len(), 1, "{}", app.status());
    for cp in &relay.connection_points {
        let r = ecad_model::ConnectionRef { function: placed[0].id, point: cp.name.clone() };
        assert!(app.project().connection_point(&r).is_ok(), "{}", cp.name);
    }
    app.ev(UiEvent::Key { key: ecad_editor::KeyName::Undo });
    assert!(app.project().functions.values().all(|f| f.symbol != relay.id));

    // 4–5. The motor protector's footprint from a DXF: read and reported first (digest, units,
    //      bounds, what is left out and lossy), then placed with its layers mapped and adapted
    //      (the front and text taken off the footprint, non-circles taken off the drilling); the
    //      rail axis and clearance drawn; saved to the product with the fields it states.
    app.ev(UiEvent::OpenComponentEditor { product: "EX-MPCB-1.6".into() });
    assert!(app.ws().unresolved.iter().any(|u| u.contains("footprint")), "nothing invented: {:?}", app.ws().unresolved);
    let before = app.project().annotations.len();
    app.import("motor-protector.dxf", None, true, &[]);
    let report = app.ws().import_preview.unwrap();
    assert_eq!(app.project().annotations.len(), before, "a preview places nothing");
    assert_eq!((report.format.as_str(), report.units.as_str(), report.units_known), ("dxf", "mm", true));
    assert_eq!(report.sha256.len(), 64);
    assert_eq!(report.unsupported.get("Spline"), Some(&1), "{report:?}");
    assert_eq!(report.unsupported.get("Ellipse"), Some(&1));
    assert!(!report.lossy.is_empty());
    let (lo, hi) = report.bounds.unwrap();
    assert_eq!((lo, hi), (Point::new(0.0, 0.0), Point::new(45.0, 90.0)));
    app.import("motor-protector.dxf", None, false, &[("BODY", "Body"), ("DRILL", "Drilling")]);
    assert!(app.status().starts_with("Imported"), "{}", app.status());
    assert!(!app.ws().problems.is_empty(), "the drilling layer holds non-circles until adapted");
    let front: Vec<String> = [app.on_layer("Import FRONT"), app.on_layer("Import TEXT")].concat();
    app.remove(&front);
    let crosses: Vec<String> = app
        .on_layer("Drilling")
        .into_iter()
        .filter(|id| {
            !matches!(
                app.project().annotations[&ecad_model::cad::AnnotationId(id.parse().unwrap())].shape,
                ecad_model::cad::Shape::Circle { .. }
            )
        })
        .collect();
    app.remove(&crosses);
    app.add("Mounting", json!({"type":"line","a":{"x":-5,"y":45},"b":{"x":50,"y":45}}));
    app.add("Clearance", json!({"type":"rectangle","min":{"x":-5,"y":-30},"max":{"x":50,"y":120}}));
    let mut meta = app.ws().component.unwrap();
    meta.mounting = Some(ecad_model::product::Mounting::DinRail35);
    meta.depth = Some(97.0);
    app.ev(UiEvent::WorkspaceMeta { record: json!(meta) });
    let info = app.ws();
    assert!(info.problems.is_empty(), "{:?}", info.problems);
    let geometry: ecad_model::component::ComponentGeometry = serde_json::from_value(info.record.unwrap()).unwrap();
    assert_eq!(geometry.mounting.rail_axis, Some(45.0));
    assert!(!geometry.mounting.holes.is_empty() && geometry.footprint.items.len() == 1);
    app.save(None, true);
    assert!(app.frame().workspace.is_none(), "{}", app.status());
    assert!(app.status().contains("keeps its position"), "the outline change is reported: {}", app.status());
    let protector = app.project().parts.values().find(|p| p.number == "EX-MPCB-1.6").unwrap().clone();
    assert!(protector.geometry_asset().is_some());
    assert_eq!((protector.width, protector.height, protector.depth), (Some(45.0), Some(90.0), Some(97.0)));
    assert_eq!(protector.manufacturer, start.parts[&protector.id].manufacturer, "identity kept");
    assert_eq!(protector.number, start.parts[&protector.id].number);

    //      The E-stop's door front: the front view, the cut-out and the door drilling on the
    //      Front page, the body on the footprint; its clearance is left unresolved, not invented.
    app.ev(UiEvent::OpenComponentEditor { product: "EX-ES-2NC".into() });
    app.rectangle("Body", (-30.0, -30.0), (60.0, 60.0));
    let front_page = app.project().pages.values().find(|p| p.name == "Front").unwrap().id;
    app.ev(UiEvent::ShowPage { id: front_page });
    app.add("Front view", json!({"type":"circle","center":{"x":0,"y":0},"radius":20}));
    app.add("Cut-out", json!({"type":"circle","center":{"x":0,"y":0},"radius":11.25}));
    app.add("Door drilling", json!({"type":"circle","center":{"x":0,"y":-24},"radius":1.6}));
    let mut meta = app.ws().component.unwrap();
    meta.mounting = Some(ecad_model::product::Mounting::DoorCutout);
    app.ev(UiEvent::WorkspaceMeta { record: json!(meta) });
    assert!(app.ws().unresolved.iter().any(|u| u.contains("clearance")), "{:?}", app.ws().unresolved);
    app.save(None, false);
    assert!(app.frame().workspace.is_none(), "{}", app.status());

    // 8. The plate and door layouts draw the authored geometry; installed equipment keeps its place.
    app.ev(UiEvent::Save);
    let saved = ecad_project::load(root).unwrap();
    assert_ne!(ecad_view::page_svg(&saved, l1).unwrap(), svg_l1, "the protector's footprint is drawn on the plate");
    assert_ne!(ecad_view::page_svg(&saved, l2).unwrap(), svg_l2, "the E-stop's front is drawn on the door");
    assert_eq!(placements(&saved), laid_out);

    // 6–7. SVG imports into a new symbol: the safety relay outline in millimetres (nested
    //      transforms), adapted and saved; a malicious file is reported first — scripts,
    //      handlers, external and `file:` references disabled, gradients and text on a path lossy
    //      — and placing it brings only the safe geometry; an entity bomb is refused; pixels are
    //      never taken as millimetres.
    app.ev(UiEvent::OpenSymbolEditor { symbol: String::new(), mode: "new".into(), id: "es.relay_outline".into() });
    app.import("safety-relay.svg", None, true, &[]);
    let r = app.ws().import_preview.unwrap();
    assert_eq!(
        (r.units.as_str(), r.bounds),
        ("mm", Some((Point::new(0.0, 5.0), Point::new(40.0, 55.0)))),
        "the drawn extent: {r:?}"
    );
    let layers: Vec<(String, String)> = r.layers.keys().map(|l| (l.clone(), "Graphics".to_owned())).collect();
    let layers: Vec<(&str, &str)> = layers.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let before = app.project().annotations.len();
    app.import("safety-relay.svg", None, false, &layers);
    let outline = app.project().annotations.len() - before;
    assert!(outline >= 6, "{}", app.status());
    app.import("malicious.svg", None, true, &[]);
    let bad = app.ws().import_preview.unwrap();
    for what in ["scripts", "event handlers", "external images", "`file:`"] {
        assert!(bad.disabled.iter().any(|d| d.contains(what)), "{what}: {:?}", bad.disabled);
    }
    assert!(
        bad.lossy.iter().any(|l| l.contains("gradient")) && bad.lossy.iter().any(|l| l.contains("text on a path")),
        "{:?}",
        bad.lossy
    );
    assert_eq!(app.project().annotations.len(), before + outline);
    app.import("malicious.svg", None, false, &[]);
    assert_eq!(app.project().annotations.len(), before + outline + 2, "only the safe shapes: {}", app.status());
    app.ev(UiEvent::Key { key: ecad_editor::KeyName::Undo });
    app.import("entity-bomb.svg", None, true, &[]);
    assert!(app.status().contains("entity"), "{}", app.status());
    app.import("pixels.svg", None, true, &[]);
    app.import("pixels.svg", None, false, &[]);
    assert!(app.status().contains("units are unknown"), "{}", app.status());
    assert_eq!(app.project().annotations.len(), before + outline, "refusals change nothing");
    app.ev(UiEvent::WorkspaceAddPoint { name: "1".into(), x: 0.0, y: 15.0, leaves: Direction::Left });
    app.ev(UiEvent::WorkspaceAddPoint { name: "2".into(), x: 40.0, y: 15.0, leaves: Direction::Right });
    app.ev(UiEvent::WorkspaceSetOrigin { x: 20.0, y: 30.0 });
    app.save(None, false);
    assert!(app.frame().workspace.is_none(), "{}", app.status());
    assert_eq!(app.project().symbols[&SymbolId::new("es.relay_outline")].connection_points.len(), 2);

    // 20. Bounded failures: a self-inserting block, a malformed file, an oversized file (refused
    //     before it is read), a crashing and a slow worker — each refused, the editor unchanged.
    app.ev(UiEvent::OpenSymbolEditor { symbol: "es.relay_outline".into(), mode: "edit".into(), id: String::new() });
    let unchanged = app.project().clone();
    app.import("block-loop.dxf", None, true, &[]);
    assert!(app.status().to_lowercase().contains("block"), "{}", app.status());
    let junk = outside.path().join("junk.dxf");
    std::fs::write(&junk, b"0\nSECTION\n2\nENTITIES\n0\nLINE\n10\nnot-a-number\n").unwrap();
    app.ev(UiEvent::WorkspaceImport {
        file: junk.display().to_string(),
        scale: Some(1.0),
        preview: true,
        layers: BTreeMap::new(),
    });
    let huge = outside.path().join("huge.svg");
    std::fs::write(&huge, vec![b' '; ecad_view::import::MAX_FILE + 1]).unwrap();
    app.ev(UiEvent::WorkspaceImport {
        file: huge.display().to_string(),
        scale: None,
        preview: true,
        layers: BTreeMap::new(),
    });
    assert!(app.status().contains("limit"), "{}", app.status());
    assert_eq!(app.project(), &unchanged);
    let svg = std::fs::read(fixture("safety-relay.svg")).unwrap();
    let crash = ecad_editor::geometry_import::import(&svg, ecad_view::worker::CRASH_FOR_TEST, None).unwrap_err();
    assert!(crash.contains("failed") || crash.contains("didn't"), "{crash}");
    let slow = ecad_editor::geometry_import::import_with(
        &svg,
        "slow.svg",
        None,
        std::time::Duration::from_millis(1),
        Vec::new(),
    );
    let slow = slow.unwrap_err();
    assert!(slow.contains("took over"), "the deadline stops the worker: {slow}");
    app.ev(UiEvent::WorkspaceCancel);

    // 9. A graphical-only edit of a symbol drawings use: saved without confirmation, the
    //    connectivity unchanged.
    let coil = SymbolId::new("iec.coil");
    app.ev(UiEvent::OpenSymbolEditor { symbol: coil.0.clone(), mode: "edit".into(), id: String::new() });
    app.add("Graphics", json!({"type":"line","a":{"x":-1,"y":0},"b":{"x":1,"y":0}}));
    app.ev(UiEvent::WorkspacePreview { remap: BTreeMap::new() });
    let impact = app.ws().impact.unwrap();
    assert_eq!((impact["graphical_only"].as_bool(), impact["in_use"].as_bool()), (Some(true), Some(true)), "{impact}");
    app.save(None, false);
    assert!(app.frame().workspace.is_none(), "{}", app.status());
    assert_eq!(electrical(app.project()), wired);
    assert_ne!(app.project().symbols[&coil], installed.symbols[&coil]);

    // 10–12. Moving a used connection point: refused without confirmation and nothing changes;
    //        the preview names the drawings, pages, displacement and wires; confirmed, it
    //        applies with every connection keeping its point identities.
    let lamp = SymbolId::new("iec.lamp");
    let lamp_point = installed.symbols[&lamp].connection_points[1].name.clone();
    app.ev(UiEvent::OpenSymbolEditor { symbol: lamp.0.clone(), mode: "edit".into(), id: String::new() });
    let id = app.point(&lamp_point);
    app.ev(UiEvent::CadOp { op: "transform_annotations".into(), args: json!({"ids": id, "dx": "2.5"}) });
    app.save(None, false);
    assert!(app.status().contains("confirm"), "{}", app.status());
    assert!(app.frame().workspace.is_some());
    app.ev(UiEvent::WorkspacePreview { remap: BTreeMap::new() });
    let impact = app.ws().impact.unwrap();
    assert_eq!(impact["consequential"], json!(true), "{impact}");
    assert_eq!(impact["moved"], json!([lamp_point]));
    let drawings = impact["drawings"].as_array().unwrap();
    assert_eq!(drawings.len(), 2, "-H1 and -H2: {impact}");
    assert!(
        drawings
            .iter()
            .all(|d| !d["displaced"].as_array().unwrap().is_empty() && !d["page"].as_str().unwrap().is_empty())
    );
    assert!(drawings.iter().any(|d| !d["wires"].as_array().unwrap().is_empty()));
    assert_eq!(impact["unresolved"], json!([]));
    let digest = impact["digest"].as_str().unwrap().to_owned();
    app.save(Some("0".repeat(64)), false);
    assert!(app.frame().workspace.is_some(), "a stale or wrong confirmation is refused: {}", app.status());
    app.save(Some(digest), false);
    assert!(app.frame().workspace.is_none(), "{}", app.status());
    let p = app.project();
    let ends = |p: &Project| p.connections.values().map(|c| (c.id, c.from.clone(), c.to.clone())).collect::<Vec<_>>();
    assert_eq!(ends(p), ends(&installed), "identities kept");
    assert_eq!(p.netlist(), installed.netlist());

    // 13. An ambiguous rename and removing a used point are refused, never reassigned.
    let contact = SymbolId::new("iec.contact_no");
    let names: Vec<String> = installed.symbols[&contact].connection_points.iter().map(|c| c.name.clone()).collect();
    app.ev(UiEvent::OpenSymbolEditor { symbol: contact.0.clone(), mode: "edit".into(), id: String::new() });
    let first = app.point(&names[0]);
    app.remove(&[first]);
    app.save(None, false);
    assert!(app.frame().workspace.is_some() && app.status().contains(&names[0]), "{}", app.status());
    app.ev(UiEvent::Key { key: ecad_editor::KeyName::Undo });
    let remap: BTreeMap<String, String> = names.iter().map(|n| (n.clone(), "X".to_owned())).collect();
    app.ev(UiEvent::WorkspaceSave { remap, confirm: None, fields: false });
    assert!(app.frame().workspace.is_some(), "{}", app.status());
    app.ev(UiEvent::WorkspaceCancel);
    assert_eq!(app.project().symbols[&contact], installed.symbols[&contact]);

    // 14. Installed equipment and placements are untouched by all of it.
    app.ev(UiEvent::Save);
    let drawn_project = ecad_project::load(root).unwrap();
    assert_eq!(placements(&drawn_project), laid_out);
    assert_eq!(drawn_project.devices, start.devices);
    assert_eq!(electrical(&drawn_project), wired);
    assert_eq!(drawn_project.annotations.len(), annotations, "C0 annotations untouched");

    // 15. Byte-exact undo of every C2 step and redo; 16. save, reopen, archive and an
    //     interrupted save recover exactly.
    let drawn = definition_files(root);
    let after_files = files(root);
    let geometry_objects: BTreeSet<String> =
        drawn_project.parts.values().filter_map(|p| p.geometry_asset()).map(|a| a.sha256.clone()).collect();
    assert_eq!(geometry_objects.len(), 2);
    let steps = app.undo_all();
    app.ev(UiEvent::Save);
    let start_definition: BTreeMap<_, _> = start_files
        .iter()
        .filter(|(p, _)| !p.starts_with("changes") && !p.starts_with("objects"))
        .map(|(p, b)| (p.clone(), b.clone()))
        .collect();
    assert_eq!(
        differing(&definition_files(root), &start_definition),
        Vec::<PathBuf>::new(),
        "{steps} undo steps restore the bytes"
    );
    assert_eq!(ecad_project::load(root).unwrap(), start);
    let start_objects: BTreeSet<String> = start_files
        .keys()
        .filter(|p| p.starts_with("objects"))
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect();
    let left: BTreeSet<String> = objects(root).difference(&start_objects).cloned().collect();
    assert_eq!(left, geometry_objects, "only the undone geometry objects remain, unreferenced and kept");
    let before_files = files(root);
    let undone = ecad_project::load(root).unwrap();
    for _ in 0..steps {
        app.ev(UiEvent::Key { key: ecad_editor::KeyName::Redo });
    }
    app.ev(UiEvent::Save);
    assert_eq!(differing(&definition_files(root), &drawn), Vec::<PathBuf>::new(), "redo restores the bytes");
    drop(app);
    let reopened = ecad_project::load(root).unwrap();
    assert_eq!(reopened, drawn_project);
    interrupted_save_recovers(&before_files, &files(root), &undone, &reopened);
    let _ = after_files;
    let zip = outside.path().join("conveyor.zip");
    let restored = outside.path().join("restored");
    ecad_editor::archive::archive(root, &zip).unwrap();
    ecad_editor::archive::restore(&zip, &restored).unwrap();
    let back = ecad_project::load(&restored).unwrap();
    assert_eq!((&back.symbols, &back.parts), (&reopened.symbols, &reopened.parts));
    assert!(back.missing_objects().is_empty());
    assert!(back.product_geometry(protector.id).unwrap().is_some());
    assert_eq!(ecad_project::format_of(root).unwrap(), format, "C2 needs no new project format");

    // 17. The released baseline is unchanged; 18. an approved package is invalidated by a
    //     symbol edit, release is refused until it is approved again, and the release carries
    //     the new definitions with the electrical identity intact.
    let (_, original) = lifecycle::load_baseline(root, &release0).unwrap();
    assert_eq!(original.symbols, installed.symbols);
    assert!(original.parts.values().all(|p| p.geometry_asset().is_none()));
    edit(root, &[("verify_product", json!({"product": "EX-ES-2NC", "fields": "all"}))]).unwrap();
    regenerate(root);
    let (_, review) = lifecycle::package_report(root, &Quiet).unwrap();
    lifecycle::approve_package(root, &person(), &reviewed(root), &review.impact.digest).unwrap();
    assert_eq!(lc::open_package(root).unwrap().unwrap().status, PackageStatus::Approved);
    let mut app = App::open(root);
    app.ev(UiEvent::OpenSymbolEditor { symbol: "es.relay_outline".into(), mode: "edit".into(), id: String::new() });
    app.add("Graphics", json!({"type":"circle","center":{"x":0,"y":0},"radius":2}));
    app.ev(UiEvent::WorkspacePreview { remap: BTreeMap::new() });
    app.save(None, false);
    app.ev(UiEvent::Save);
    drop(app);
    assert_eq!(lc::open_package(root).unwrap().unwrap().status, PackageStatus::Proposed, "approval invalidated");
    assert!(
        lifecycle::release(root, &person(), &reviewed(root), &BaselineOptions::default()).is_err(),
        "release restricted"
    );
    regenerate(root);
    let released = approve_and_release(root);
    let (_, released_project) = lifecycle::load_baseline(root, &released).unwrap();
    assert!(released_project.symbols.contains_key(&SymbolId::new("es.safety_relay_2ch")));
    assert!(released_project.product_geometry(protector.id).unwrap().is_some());
    assert_eq!(electrical(&released_project), wired);
}

/// Assistants see the symbol and geometry queries and propose changes only; nothing changes
/// until a person approves; file imports are never offered to them.
#[test]
fn assistants_propose_symbol_and_geometry_changes_only() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let project = ecad_model::conveyor::conveyor().unwrap();
    ecad_project::save(&project, root).unwrap();
    let original = ecad_project::load(root).unwrap();
    let mut server = ecad_mcp::Server::open(root).unwrap();
    mcp(&mut server, "initialize", json!({"protocolVersion": "2025-06-18"}));
    let tools = mcp(&mut server, "tools/list", json!({}));
    let names: BTreeSet<&str> =
        tools["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    for t in [
        "symbol_details",
        "symbol_impact",
        "product_geometry",
        "prepare_update_symbol",
        "prepare_duplicate_symbol",
        "prepare_set_product_geometry",
    ] {
        assert!(names.contains(t), "{t}");
    }
    for never in ["preview_geometry_import", "update_symbol", "set_product_geometry", "prepare_preview_geometry_import"]
    {
        assert!(!names.contains(never), "{never}");
    }
    let lamp = &original.symbols[&SymbolId::new("iec.lamp")];
    let mut moved = lamp.clone();
    moved.connection_points[1].at.x += 2.5;
    let r = tool(&mut server, "symbol_impact", json!({"record": moved}));
    assert_eq!(r["result"]["isError"], false, "{r}");
    let impact = &r["result"]["structuredContent"];
    let digest = impact["digest"].as_str().unwrap_or_else(|| panic!("{r}")).to_owned();
    let r = tool(&mut server, "prepare_update_symbol", json!({"record": moved}));
    assert_eq!(r["result"]["isError"], true, "unconfirmed: {r}");
    let r = tool(&mut server, "prepare_update_symbol", json!({"record": moved, "confirm": digest}));
    assert_eq!(r["result"]["isError"], false, "{r}");
    assert!(ecad_project::load(root).unwrap() == original, "a proposal changes nothing");
    let d = registry::find("update_symbol").unwrap();
    assert_eq!(d.class, registry::Class::Replace, "a person reviews it");
}
