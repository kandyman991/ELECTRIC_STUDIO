//! Symbol and component geometry workspaces (C2.1, C2.3).
//!
//! A workspace is a scratch project edited with the ordinary [`Editor`] — every C1 tool,
//! snapping, grips, typed coordinates, undo and redo — and converted, losslessly, from and to
//! the one authoritative definition: a [`SymbolDef`] (its [`Graphic`]s and connection points) or
//! a product's [`ComponentGeometry`]. Nothing in the real project changes until the workspace is
//! saved, and then through the registry operations every interface uses (`update_symbol`,
//! `create_symbol`, `set_product_geometry`), so the desktop, CLI and MCP share one
//! implementation of the engineering edit. Cancelling discards the scratch project.
//!
//! **Symbols.** Graphics sit on the `Graphics` layer (dashed lines keep the dashed line style),
//! fields as `{tag}`, `{description}` or `{product}` texts; each connection point is an insert of
//! the `Connection point` block whose `NAME` attribute is its name and whose rotation (0, 90,
//! 180, 270) is the direction its wire leaves. The origin (insertion point) is marked on a
//! locked layer; [`Workspace::set_origin`] moves everything so a picked point becomes it.
//!
//! **Components.** The `Footprint` page holds the body (what occupies the plate), `Mounting`
//! (one horizontal line: the DIN rail's axis), `Drilling` (circles: screw holes) and `Clearance`
//! (one rectangle: the envelope); the `Front` page the front view, `Cut-out` (closed outlines)
//! and `Door drilling` (circles). These are kept apart and never derived from each other.

use crate::Editor;
use ecad_model::cad::{
    Annotation, AnnotationId, AttributeDef, Block, BlockId, Cad, Item, Layer, LayerId, LineStyle, Shape, Style,
};
use ecad_model::component::{ComponentGeometry, Drill, Envelope, MountingGeometry};
use ecad_model::symbol_edit::{from_shape, to_shape};
use ecad_model::{Command, Direction, Graphic, Page, PageId, Point, ProductId, Project, SymbolDef};
use std::collections::BTreeMap;

const fn page(n: u128) -> PageId {
    PageId::from_u128(0xC2_0000 + n)
}
const fn layer(n: u128) -> LayerId {
    LayerId::from_u128(0xC2_1000 + n)
}

pub const SYMBOL_PAGE: PageId = page(1);
pub const FOOTPRINT_PAGE: PageId = page(2);
pub const FRONT_PAGE: PageId = page(3);

pub const GRAPHICS: LayerId = layer(1);
pub const FIELDS: LayerId = layer(2);
pub const POINTS: LayerId = layer(3);
pub const ORIGIN: LayerId = layer(4);
pub const BODY: LayerId = layer(10);
pub const MOUNTING: LayerId = layer(11);
pub const DRILLING: LayerId = layer(12);
pub const CLEARANCE: LayerId = layer(13);
pub const FRONT: LayerId = layer(20);
pub const CUTOUT: LayerId = layer(21);
pub const DOOR_DRILLING: LayerId = layer(22);

/// The connection-point block.
pub const POINT_BLOCK: BlockId = BlockId::from_u128(0xC2_2001);
/// Its attribute carrying the point's name.
pub const NAME: &str = "NAME";

/// What a workspace edits.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Target {
    /// A symbol: an existing one (`new: false`) or one to create.
    Symbol { id: String, new: bool },
    /// A product's component geometry.
    Component { product: ProductId },
}

/// A symbol's non-geometric definition, edited in the workspace's properties.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SymbolMeta {
    pub id: String,
    pub description: String,
    pub tag_prefix: String,
    pub role: ecad_model::Role,
    pub bridged: bool,
    pub bridges: Vec<Vec<String>>,
    pub hide_tag: bool,
    pub hide_point_labels: bool,
    pub category: String,
}

/// A component's non-geometric data, edited in the workspace's properties.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ComponentMeta {
    pub mounting: Option<ecad_model::product::Mounting>,
    pub depth: Option<f64>,
    pub rotations: Vec<u16>,
    pub notes: Vec<String>,
}

/// An open workspace.
#[derive(Debug)]
pub struct Workspace {
    pub target: Target,
    pub editor: Editor,
    pub symbol: Option<SymbolMeta>,
    pub component: Option<ComponentMeta>,
    /// The last import's report, if any.
    pub imported: Option<ecad_view::import::Report>,
}

fn cad_layer(id: LayerId, name: &str, color: [u8; 3], order: u64) -> Layer {
    Layer { color, order, ..Layer::new(id, name) }
}

/// Lock the origin marks once drawn (a locked layer takes no new content).
fn lock_origin(p: &mut Project) -> Result<(), String> {
    let mut l = p.cad.layers.get(&ORIGIN).cloned().ok_or("no origin layer")?;
    l.locked = true;
    p.apply(Command::PutCadLayer(Box::new(l))).map(|_| ()).map_err(|e| e.to_string())
}

fn point_block() -> Block {
    let item = |shape| Item { shape, style: Style::default() };
    Block {
        id: POINT_BLOCK,
        name: "Connection point".into(),
        description: "An electrical connection point: NAME is its name, the rotation the direction its wire leaves"
            .into(),
        items: vec![
            item(Shape::Circle { center: Point::ZERO, radius: 0.5 }),
            item(Shape::Line { a: Point::ZERO, b: Point::new(2.5, 0.0) }),
        ],
        attributes: BTreeMap::from([(
            NAME.to_owned(),
            AttributeDef {
                default: "1".into(),
                at: Point::new(0.8, 0.8),
                height: 1.5,
                visible: true,
                align: ecad_model::cad::Align::Left,
                prompt: "Name".into(),
            },
        )]),
    }
}

fn scratch(name: &str, pages: &[(PageId, &str)], layers: Vec<Layer>, blocks: Vec<Block>) -> Result<Project, String> {
    let mut p = Project::new(name);
    for (i, (id, name)) in pages.iter().enumerate() {
        p.add_page(Page {
            id: *id,
            name: (*name).into(),
            description: String::new(),
            subtitle: String::new(),
            order: i as u64,
        });
    }
    let mut cmds: Vec<Command> = layers.into_iter().map(|l| Command::PutCadLayer(Box::new(l))).collect();
    cmds.extend(blocks.into_iter().map(|b| Command::PutCadBlock(Box::new(b))));
    p.apply(Command::Batch(cmds)).map_err(|e| e.to_string())?;
    Ok(p)
}

fn annotation(page: PageId, shape: Shape, style: Style, order: u64) -> Command {
    Command::AddAnnotation(Box::new(Annotation { id: AnnotationId::new(), page, shape, style, order }))
}

fn origin_marks(page: PageId, order: &mut u64) -> Vec<Command> {
    let style = Style { layer: Some(ORIGIN), ..Style::default() };
    let mut out = Vec::new();
    for (a, b) in [((-2.0, 0.0), (2.0, 0.0)), ((0.0, -2.0), (0.0, 2.0))] {
        *order += 1;
        out.push(annotation(
            page,
            Shape::Line { a: Point::new(a.0, a.1), b: Point::new(b.0, b.1) },
            style.clone(),
            *order,
        ));
    }
    out
}

fn rotation_of(d: Direction) -> f64 {
    match d {
        Direction::Right => 0.0,
        Direction::Up => 90.0,
        Direction::Left => 180.0,
        Direction::Down => 270.0,
    }
}

fn direction_of(rotation: f64) -> Option<Direction> {
    let r = rotation.rem_euclid(360.0);
    [(0.0, Direction::Right), (90.0, Direction::Up), (180.0, Direction::Left), (270.0, Direction::Down)]
        .into_iter()
        .find(|(a, _)| *a == r)
        .map(|(_, d)| d)
}

fn sorted(p: &Project, page: PageId) -> Vec<&Annotation> {
    let mut v: Vec<&Annotation> = p.annotations.values().filter(|a| a.page == page).collect();
    v.sort_by_key(|a| (a.order, a.id));
    v
}

fn dashed(cad: &Cad, a: &Annotation) -> bool {
    cad.resolve(&a.style).line_style == LineStyle::Dashed
}

impl Workspace {
    /// A workspace on an existing symbol, or a new empty one called `id` (`new`).
    pub fn symbol(project: &Project, id: &str, new: bool) -> Result<Workspace, String> {
        let def = if new {
            if project.symbols.contains_key(&ecad_model::SymbolId::new(id)) {
                return Err(format!("symbol {id} already exists"));
            }
            SymbolDef {
                id: ecad_model::SymbolId::new(id),
                description: String::new(),
                tag_prefix: String::new(),
                role: ecad_model::Role::Single,
                bridged: false,
                bridges: Vec::new(),
                hide_tag: false,
                hide_point_labels: false,
                category: String::new(),
                graphics: Vec::new(),
                connection_points: Vec::new(),
            }
        } else {
            project.symbol(&ecad_model::SymbolId::new(id)).map_err(|e| e.to_string())?.clone()
        };
        Self::from_symbol(&def, new)
    }

    /// A workspace holding `def`.
    pub fn from_symbol(def: &SymbolDef, new: bool) -> Result<Workspace, String> {
        let mut p = scratch(
            &format!("Symbol {}", def.id.0),
            &[(SYMBOL_PAGE, "Symbol")],
            vec![
                cad_layer(GRAPHICS, "Graphics", [0, 0, 0], 10),
                cad_layer(FIELDS, "Fields", [0, 90, 200], 20),
                cad_layer(POINTS, "Connection points", [200, 40, 40], 30),
                cad_layer(ORIGIN, "Origin", [120, 120, 120], 0),
            ],
            vec![point_block()],
        )?;
        let mut order = 0u64;
        let mut cmds = Vec::new();
        for g in &def.graphics {
            let (shape, dash) = to_shape(g);
            let layer = if matches!(g, Graphic::Field { .. }) { FIELDS } else { GRAPHICS };
            order += 10;
            let style = Style { layer: Some(layer), line_style: dash.then_some(LineStyle::Dashed), ..Style::default() };
            cmds.push(annotation(SYMBOL_PAGE, shape, style, order));
        }
        for cp in &def.connection_points {
            order += 10;
            cmds.push(annotation(
                SYMBOL_PAGE,
                Shape::Insert {
                    block: POINT_BLOCK,
                    at: cp.at,
                    rotation: rotation_of(cp.leaves),
                    scale: 1.0,
                    values: BTreeMap::from([(NAME.to_owned(), cp.name.clone())]),
                },
                Style { layer: Some(POINTS), ..Style::default() },
                order,
            ));
        }
        let mut origin_order = 1_000_000_000;
        cmds.extend(origin_marks(SYMBOL_PAGE, &mut origin_order));
        p.apply(Command::Batch(cmds)).map_err(|e| e.to_string())?;
        lock_origin(&mut p)?;
        let mut editor = Editor::new(p, SYMBOL_PAGE).map_err(|e| e.to_string())?;
        editor.grid = 0.5;
        let mut settings = editor.cad_settings().clone();
        settings.layer = Some(GRAPHICS);
        editor.set_cad_settings(settings)?;
        Ok(Workspace {
            target: Target::Symbol { id: def.id.0.clone(), new },
            editor,
            symbol: Some(SymbolMeta {
                id: def.id.0.clone(),
                description: def.description.clone(),
                tag_prefix: def.tag_prefix.clone(),
                role: def.role,
                bridged: def.bridged,
                bridges: def.bridges.clone(),
                hide_tag: def.hide_tag,
                hide_point_labels: def.hide_point_labels,
                category: def.category.clone(),
            }),
            component: None,
            imported: None,
        })
    }

    /// The symbol as drawn: graphics (in drawing order) and connection points. Refused when
    /// something can't be part of a symbol (a block other than the connection point, an image,
    /// turned text, a point turned other than by quarters).
    pub fn to_symbol(&self) -> Result<SymbolDef, String> {
        symbol_of(self.editor.project(), self.symbol.as_ref().ok_or("not a symbol workspace")?)
    }

    /// Add a connection point (a person names it and chooses where its wire leaves).
    pub fn add_point(&mut self, name: &str, at: Point, leaves: Direction) -> Result<(), String> {
        let order = crate::cad::edit::next_order(self.editor.project(), self.editor.page());
        let cmd = annotation(
            self.editor.page(),
            Shape::Insert {
                block: POINT_BLOCK,
                at,
                rotation: rotation_of(leaves),
                scale: 1.0,
                values: BTreeMap::from([(NAME.to_owned(), name.to_owned())]),
            },
            Style { layer: Some(POINTS), ..Style::default() },
            order,
        );
        self.editor.run(&format!("Add connection point {name}"), vec![cmd]).map_err(|e| e.to_string())
    }

    /// Move everything on the shown page so that `origin` becomes the insertion point (0, 0).
    pub fn set_origin(&mut self, origin: Point) -> Result<(), String> {
        let page = self.editor.page();
        let ids: Vec<AnnotationId> = self
            .editor
            .project()
            .annotations
            .values()
            .filter(|a| a.page == page && a.style.layer != Some(ORIGIN))
            .map(|a| a.id)
            .collect();
        let t = ecad_model::cad::Transform { offset: Point::new(-origin.x, -origin.y), rotation: 0.0, scale: 1.0 };
        let e = crate::cad::edit::transform(self.editor.project(), &ids, t)?;
        self.editor.run("Set the origin", e.commands).map_err(|e| e.to_string())
    }

    /// A workspace on a product's component geometry (empty when it has none yet).
    pub fn component(project: &Project, product: ProductId) -> Result<Workspace, String> {
        let part = project.parts.get(&product).ok_or("no such product")?;
        let g = project.product_geometry(product)?.unwrap_or_default();
        let mut p = scratch(
            &format!("Component {}", part.label()),
            &[(FOOTPRINT_PAGE, "Footprint"), (FRONT_PAGE, "Front")],
            vec![
                cad_layer(BODY, "Body", [0, 0, 0], 10),
                cad_layer(MOUNTING, "Mounting", [0, 140, 0], 20),
                cad_layer(DRILLING, "Drilling", [200, 40, 40], 30),
                cad_layer(CLEARANCE, "Clearance", [120, 120, 200], 5),
                cad_layer(FRONT, "Front view", [0, 0, 0], 40),
                cad_layer(CUTOUT, "Cut-out", [200, 120, 0], 50),
                cad_layer(DOOR_DRILLING, "Door drilling", [200, 40, 40], 60),
                cad_layer(ORIGIN, "Origin", [120, 120, 120], 0),
            ],
            Vec::new(),
        )?;
        let mut order = 0u64;
        let mut next = || {
            order += 10;
            order
        };
        let on = |l: LayerId, s: &Style| Style { layer: Some(l), ..s.clone() };
        let mut cmds = Vec::new();
        for i in &g.footprint.items {
            cmds.push(annotation(FOOTPRINT_PAGE, i.shape.clone(), on(BODY, &i.style), next()));
        }
        if let Some(y) = g.mounting.rail_axis {
            let (lo, hi) = g.body().map_or((-20.0, 20.0), |(lo, hi)| (lo.x - 5.0, hi.x + 5.0));
            let shape = Shape::Line { a: Point::new(lo, y), b: Point::new(hi, y) };
            cmds.push(annotation(FOOTPRINT_PAGE, shape, on(MOUNTING, &Style::default()), next()));
        }
        for h in &g.mounting.holes {
            cmds.push(annotation(
                FOOTPRINT_PAGE,
                Shape::Circle { center: h.at, radius: h.diameter / 2.0 },
                on(DRILLING, &Style::default()),
                next(),
            ));
        }
        if let Some(e) = g.clearance {
            cmds.push(annotation(
                FOOTPRINT_PAGE,
                Shape::Rectangle { min: e.min, max: e.max },
                on(CLEARANCE, &Style::default()),
                next(),
            ));
        }
        for i in &g.front.items {
            cmds.push(annotation(FRONT_PAGE, i.shape.clone(), on(FRONT, &i.style), next()));
        }
        for c in &g.cutouts {
            cmds.push(annotation(FRONT_PAGE, c.clone(), on(CUTOUT, &Style::default()), next()));
        }
        for h in &g.door_holes {
            cmds.push(annotation(
                FRONT_PAGE,
                Shape::Circle { center: h.at, radius: h.diameter / 2.0 },
                on(DOOR_DRILLING, &Style::default()),
                next(),
            ));
        }
        let mut origin_order = 1_000_000_000;
        cmds.extend(origin_marks(FOOTPRINT_PAGE, &mut origin_order));
        cmds.extend(origin_marks(FRONT_PAGE, &mut origin_order));
        p.apply(Command::Batch(cmds)).map_err(|e| e.to_string())?;
        lock_origin(&mut p)?;
        let mut editor = Editor::new(p, FOOTPRINT_PAGE).map_err(|e| e.to_string())?;
        editor.grid = 0.5;
        let mut settings = editor.cad_settings().clone();
        settings.layer = Some(BODY);
        editor.set_cad_settings(settings)?;
        Ok(Workspace {
            target: Target::Component { product },
            editor,
            symbol: None,
            component: Some(ComponentMeta {
                mounting: g.mounting.kind.clone().or_else(|| part.mounting.clone()),
                depth: g.depth.or(part.depth),
                rotations: g.rotations.clone(),
                notes: g.notes.clone(),
            }),
            imported: None,
        })
    }

    /// The component geometry as drawn: each layer's shapes in its role. Refused when a role
    /// gets what it can't hold (a non-circle hole, two clearance rectangles, a slanted rail).
    pub fn to_component(&self) -> Result<ComponentGeometry, String> {
        component_of(self.editor.project(), self.component.as_ref().ok_or("not a component workspace")?)
    }

    /// Put imported shapes on the shown page, each source layer mapped by `layers` (source
    /// name → workspace layer id) or onto a new layer named after it. Refused without known
    /// units: a person gives the scale first. One undo step in the workspace.
    pub fn import(
        &mut self,
        imported: &ecad_view::import::Imported,
        layers: &BTreeMap<String, LayerId>,
    ) -> Result<usize, String> {
        if !imported.report.units_known {
            return Err(format!(
                "{}: the units are unknown ({}); import it again with a scale",
                imported.report.file, imported.report.units
            ));
        }
        let page = self.editor.page();
        let mut cmds = Vec::new();
        let mut created: BTreeMap<String, LayerId> = BTreeMap::new();
        let existing = self.editor.project().cad.layers.clone();
        let mut order = crate::cad::edit::next_order(self.editor.project(), page);
        let mut layer_order = existing.values().map(|l| l.order).max().unwrap_or(0);
        for item in &imported.items {
            let layer = match layers.get(&item.layer) {
                Some(l) => *l,
                None => match created.get(&item.layer) {
                    Some(l) => *l,
                    None => {
                        let name = format!("Import {}", item.layer);
                        let id = existing.values().find(|l| l.name == name).map(|l| l.id).unwrap_or_else(LayerId::new);
                        if !existing.contains_key(&id) {
                            layer_order += 10;
                            cmds.push(Command::PutCadLayer(Box::new(Layer {
                                order: layer_order,
                                ..Layer::new(id, &name)
                            })));
                        }
                        created.insert(item.layer.clone(), id);
                        id
                    }
                },
            };
            order += 10;
            let style =
                Style { layer: Some(layer), line_style: item.dashed.then_some(LineStyle::Dashed), ..Style::default() };
            cmds.push(annotation(page, item.shape.clone(), style, order));
        }
        let n = imported.items.len();
        let label = format!("Import {} ({n} shapes)", imported.report.file);
        self.editor.run(&label, cmds).map_err(|e| e.to_string())?;
        self.imported = Some(imported.report.clone());
        Ok(n)
    }

    /// The workspace's layer called `name` (case ignored).
    pub fn layer(&self, name: &str) -> Option<LayerId> {
        self.editor.project().cad.layers.values().find(|l| l.name.eq_ignore_ascii_case(name)).map(|l| l.id)
    }

    /// Whether anything was edited since the workspace opened.
    pub fn changed(&self) -> bool {
        self.editor.undo_label().is_some()
    }
}

/// The symbol drawn in a symbol workspace's project (see [`Workspace::to_symbol`]).
pub fn symbol_of(p: &Project, meta: &SymbolMeta) -> Result<SymbolDef, String> {
    let mut graphics = Vec::new();
    let mut points = Vec::new();
    let mut problems = Vec::new();
    for a in sorted(p, SYMBOL_PAGE) {
        if a.style.layer == Some(ORIGIN) {
            continue;
        }
        match &a.shape {
            Shape::Insert { block, at, rotation, values, scale } if *block == POINT_BLOCK => {
                let name = values.get(NAME).cloned().unwrap_or_else(|| "1".into());
                match direction_of(*rotation) {
                    Some(leaves) if *scale == 1.0 => {
                        points.push(ecad_model::ConnectionPointDef { name, at: *at, leaves })
                    }
                    _ => problems.push(format!("connection point `{name}`: turn it by quarter turns only, at scale 1")),
                }
            }
            shape => match from_shape(shape, dashed(&p.cad, a)) {
                Ok(g) => graphics.push(g),
                Err(e) => problems.push(e),
            },
        }
    }
    if !problems.is_empty() {
        return Err(problems.join("; "));
    }
    Ok(SymbolDef {
        id: ecad_model::SymbolId::new(&meta.id),
        description: meta.description.clone(),
        tag_prefix: meta.tag_prefix.clone(),
        role: meta.role,
        bridged: meta.bridged,
        bridges: meta.bridges.clone(),
        hide_tag: meta.hide_tag,
        hide_point_labels: meta.hide_point_labels,
        category: meta.category.clone(),
        graphics,
        connection_points: points,
    })
}

/// The component geometry drawn in a component workspace's project (see
/// [`Workspace::to_component`]).
pub fn component_of(p: &Project, meta: &ComponentMeta) -> Result<ComponentGeometry, String> {
    let mut g = ComponentGeometry {
        mounting: MountingGeometry { kind: meta.mounting.clone(), ..MountingGeometry::default() },
        depth: meta.depth,
        rotations: if meta.rotations.is_empty() { vec![0] } else { meta.rotations.clone() },
        notes: meta.notes.clone(),
        ..ComponentGeometry::default()
    };
    let mut problems = Vec::new();
    let circle = |a: &Annotation| match a.shape {
        Shape::Circle { center, radius } => Some(Drill { at: center, diameter: radius * 2.0 }),
        _ => None,
    };
    let item = |a: &Annotation| Item { shape: a.shape.clone(), style: Style { layer: None, ..a.style.clone() } };
    for (page, view) in [(FOOTPRINT_PAGE, true), (FRONT_PAGE, false)] {
        for a in sorted(p, page) {
            match (view, a.style.layer) {
                (_, Some(ORIGIN)) => {}
                (true, Some(DRILLING)) => match circle(a) {
                    Some(h) => g.mounting.holes.push(h),
                    None => problems.push(format!("Drilling holds a {}: only circles are holes", a.shape.kind_name())),
                },
                (true, Some(CLEARANCE)) => match (&a.shape, g.clearance) {
                    (Shape::Rectangle { min, max }, None) => g.clearance = Some(Envelope { min: *min, max: *max }),
                    (Shape::Rectangle { .. }, Some(_)) => {
                        problems.push("Clearance holds more than one rectangle".into())
                    }
                    (s, _) => problems.push(format!("Clearance holds a {}: only one rectangle", s.kind_name())),
                },
                (true, Some(MOUNTING)) => match (&a.shape, g.mounting.rail_axis) {
                    (Shape::Line { a: s, b: e }, None) if s.y == e.y => g.mounting.rail_axis = Some(s.y),
                    (Shape::Line { a: s, b: e }, None) if s.y != e.y => {
                        problems.push("the rail axis on Mounting must be horizontal".into());
                    }
                    _ => problems.push("Mounting holds one horizontal line: the DIN rail's axis".into()),
                },
                (true, _) => g.footprint.items.push(item(a)),
                (false, Some(CUTOUT)) => g.cutouts.push(a.shape.clone()),
                (false, Some(DOOR_DRILLING)) => match circle(a) {
                    Some(h) => g.door_holes.push(h),
                    None => {
                        problems.push(format!("Door drilling holds a {}: only circles are holes", a.shape.kind_name()))
                    }
                },
                (false, _) => g.front.items.push(item(a)),
            }
        }
    }
    if !problems.is_empty() {
        return Err(problems.join("; "));
    }
    g.validate()?;
    Ok(g)
}

#[cfg(test)]
mod tests;
