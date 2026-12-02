//! Native CAD geometry (C0) as CADCraft entities: layers become drawing layers with their
//! colour, linetype, lineweight and visibility; blocks become CADCraft blocks with attribute
//! definitions; inserts carry their attribute values; dimensions are CADCraft dimensions whose
//! text is the model's measurement; images are IMAGE entities whose pixels come from the
//! project's object store. Rendering, PDF, DXF, DWG and SVG all go through this one mapping.

use super::{Result, ViewError, v};
use cadcraft_doc::{
    Arc, Attrib, Block, Circle, Common, DimKind, Dimension, Drawing, Entity, EntityKind, HAlign, Hatch, HatchLoop,
    Image, Insert, Layer, Line, Lineweight, LwPolyline, Space, Text, VAlign,
    color::{Color, Rgb},
    geom::{PolyVertex, Vec2, Vec3},
};
use ecad_model::cad::{self, Align, AnnotationId, BlockId, Fill, LineStyle, Shape, Style, Transform};
use ecad_model::{PageId, Point, Project};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc as Shared;

/// Dashes at a schematic scale: the metric standard linetypes (DASHED 12.7 mm on) times this.
const LINETYPE_SCALE: f64 = 0.25;

/// Where images are written beside a DXF or DWG that references them.
pub const IMAGE_DIR: &str = "images";

/// The path a DXF/DWG IMAGE entity refers to: inside the export's own folder, never outside.
pub fn image_path(object: &str) -> String {
    format!("{IMAGE_DIR}/{object}.png")
}

fn linetype(style: LineStyle) -> &'static str {
    match style {
        LineStyle::Continuous => "Continuous",
        LineStyle::Dashed => "DASHED",
        LineStyle::Dotted => "DOT",
        LineStyle::DashDot => "DASHDOT",
    }
}

/// A model colour: pure black is the drawing's foreground (colour 7), so it prints black and
/// shows white on a dark screen, like the rest of the page.
fn color(rgb: [u8; 3]) -> Color {
    if rgb == [0, 0, 0] { Color::Index(7) } else { Color::True(Rgb(rgb[0], rgb[1], rgb[2])) }
}

fn lineweight(w: u16) -> Lineweight {
    if w == 0 { Lineweight::Default } else { Lineweight::Mm100(w) }
}

/// A layer's CADCraft name.
fn layer_name(project: &Project, layer: Option<cad::LayerId>) -> String {
    layer.and_then(|l| project.cad.layers.get(&l)).map_or_else(|| "0".to_owned(), |l| l.name.clone())
}

/// A block's CADCraft name: its name with anything a DXF name can't hold replaced, made unique
/// in identity order (`Logo`, `Logo~2`).
pub fn block_names(project: &Project) -> BTreeMap<BlockId, String> {
    let mut out = BTreeMap::new();
    // Reserve electrical symbol names project-wide, including mirrored variants.
    // DXF block names are case-insensitive.
    let mut taken: BTreeSet<String> = project
        .symbols
        .keys()
        .flat_map(|id| [super::block_name(id, false), super::block_name(id, true)])
        .map(|name| name.to_ascii_lowercase())
        .collect();
    for b in project.cad.blocks.values() {
        let clean: String =
            b.name.chars().map(|c| if c.is_alphanumeric() || "-_".contains(c) { c } else { '_' }).collect();
        let mut name = format!("CAD_{clean}");
        let mut n = 2;
        while !taken.insert(name.to_ascii_lowercase()) {
            name = format!("CAD_{clean}~{n}");
            n += 1;
        }
        out.insert(b.id, name);
    }
    out
}

/// Common properties of an annotation (or a block item: `in_block`, where unset ones follow
/// the insert, as layer-0 items do in DXF).
fn common(project: &Project, style: &Style, in_block: bool) -> Common {
    let layer = layer_name(project, style.layer);
    let mut c = Common { layer, ..Common::default() };
    let resolved = project.cad.resolve(style);
    c.color = match style.color {
        Some(rgb) => color(rgb),
        None if style.layer.is_some() => Color::ByLayer,
        None if in_block => Color::ByBlock,
        None => color(resolved.color),
    };
    c.linetype = match style.line_style {
        Some(s) => linetype(s).into(),
        None if style.layer.is_some() => "ByLayer".into(),
        None if in_block => "ByBlock".into(),
        None => linetype(resolved.line_style).into(),
    };
    c.lineweight = match style.line_weight {
        Some(w) => lineweight(w),
        None if style.layer.is_some() => Lineweight::ByLayer,
        None if in_block => Lineweight::ByBlock,
        None => lineweight(resolved.line_weight),
    };
    c.ltscale = LINETYPE_SCALE;
    c
}

fn text(at: Point, height: f64, value: &str, rotation_deg: f64, align: Align) -> Text {
    let halign = match align {
        Align::Left => HAlign::Left,
        Align::Center => HAlign::Center,
        Align::Right => HAlign::Right,
    };
    let mut t = super::justified(at, height, value, halign, VAlign::Baseline);
    t.rotation = rotation_deg.to_radians();
    t
}

fn polyline(points: &[Point], closed: bool) -> EntityKind {
    EntityKind::LwPolyline(LwPolyline {
        vertices: points
            .iter()
            .map(|p| PolyVertex { p: Vec2::new(p.x, p.y), bulge: 0.0, start_width: 0.0, end_width: 0.0 })
            .collect(),
        closed,
        const_width: 0.0,
        elevation: 0.0,
        plinegen: true,
    })
}

fn dimension(d: &cad::Dimension) -> EntityKind {
    let (a, b) = (d.a, d.b);
    let p3 = |p: Point| Vec3::new(p.x, p.y, 0.0);
    let mut dim = Dimension {
        kind: DimKind::Aligned,
        defpt: p3(b),
        text_mid: p3(Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0)),
        p13: p3(a),
        p14: p3(b),
        p15: Vec3::ZERO,
        p16: Vec3::ZERO,
        text: d.label(),
        style: "ISO-25".into(),
        measurement: d.measurement(),
        text_rotation: 0.0,
        user_text_pos: false,
        block: None,
        insertion_point: Vec3::ZERO,
        overrides: serde_json::Map::new(),
        assoc: Vec::new(),
        marks: Default::default(),
    };
    dim.overrides.insert("textHeight".into(), serde_json::json!(d.text_height));
    dim.overrides.insert("arrowSize".into(), serde_json::json!(d.text_height));
    match d.kind {
        cad::DimensionKind::Horizontal => {
            dim.kind = DimKind::Linear { rotation: 0.0 };
            dim.defpt = p3(Point::new(b.x, a.y + d.offset));
            dim.text_mid = p3(Point::new((a.x + b.x) / 2.0, a.y + d.offset));
        }
        cad::DimensionKind::Vertical => {
            dim.kind = DimKind::Linear { rotation: std::f64::consts::FRAC_PI_2 };
            dim.defpt = p3(Point::new(a.x + d.offset, b.y));
            dim.text_mid = p3(Point::new(a.x + d.offset, (a.y + b.y) / 2.0));
        }
        cad::DimensionKind::Aligned => {
            let len = (b.x - a.x).hypot(b.y - a.y);
            let n = Point::new(-(b.y - a.y) / len, (b.x - a.x) / len);
            dim.defpt = p3(Point::new(b.x + n.x * d.offset, b.y + n.y * d.offset));
            dim.text_mid = p3(Point::new((a.x + b.x) / 2.0 + n.x * d.offset, (a.y + b.y) / 2.0 + n.y * d.offset));
        }
        cad::DimensionKind::Radius => {
            dim.kind = DimKind::Radius;
            dim.defpt = p3(a);
            dim.p15 = p3(b);
            dim.text_mid = p3(b);
        }
        cad::DimensionKind::Diameter => {
            dim.kind = DimKind::Diameter;
            dim.defpt = p3(Point::new(2.0 * a.x - b.x, 2.0 * a.y - b.y));
            dim.p15 = p3(b);
            dim.text_mid = p3(a);
        }
        cad::DimensionKind::Angle => {
            let c = d.c.unwrap_or(b);
            dim.kind = DimKind::Angular3P;
            dim.p13 = p3(b);
            dim.p14 = p3(c);
            dim.p15 = p3(a);
            let start = (b.y - a.y).atan2(b.x - a.x);
            let mid = start + d.measurement().to_radians() / 2.0;
            let r = if d.offset.abs() > 1e-9 { d.offset.abs() } else { (b.x - a.x).hypot(b.y - a.y) };
            dim.defpt = p3(Point::new(a.x + r * mid.cos(), a.y + r * mid.sin()));
            dim.text_mid = dim.defpt;
        }
    }
    EntityKind::Dimension(dim)
}

/// The CADCraft entities of a shape (not inserts or attributes: those need the block names).
pub(crate) fn kinds(shape: &Shape) -> Vec<EntityKind> {
    match shape {
        Shape::Line { a, b } => vec![EntityKind::Line(Line { a: v(*a), b: v(*b) })],
        Shape::Polyline { points, closed } => vec![polyline(points, *closed)],
        Shape::Arc { center, radius, start, end } => vec![EntityKind::Arc(Arc {
            center: v(*center),
            radius: *radius,
            start: start.to_radians(),
            end: end.to_radians(),
        })],
        Shape::Circle { center, radius } => vec![EntityKind::Circle(Circle { center: v(*center), radius: *radius })],
        Shape::Rectangle { min, max } => {
            vec![polyline(&[*min, Point::new(max.x, min.y), *max, Point::new(min.x, max.y)], true)]
        }
        Shape::Text { at, height, value, rotation, align } => {
            vec![EntityKind::Text(text(*at, *height, value, *rotation, *align))]
        }
        Shape::Hatch { boundary, fill } => {
            let vertices = boundary
                .iter()
                .map(|p| PolyVertex { p: Vec2::new(p.x, p.y), bulge: 0.0, start_width: 0.0, end_width: 0.0 })
                .collect();
            let mut h = Hatch {
                pattern: "SOLID".into(),
                solid: true,
                loops: vec![HatchLoop { vertices, outer: true, boundary_flags: None, sources: Vec::new() }],
                scale: 1.0,
                angle: 0.0,
                associative: false,
                style: 0,
                elevation: 0.0,
                gradient: None,
                origin: Vec2::ZERO,
                background: None,
                pattern_lines: Vec::new(),
            };
            if let Fill::Lines { angle, spacing } = fill {
                h.pattern = "_USER".into();
                h.solid = false;
                h.angle = angle.to_radians();
                h.pattern_lines = vec![cadcraft_doc::library::PatternLine {
                    angle: angle.to_radians(),
                    origin: (0.0, 0.0),
                    delta: (0.0, *spacing),
                    dashes: Vec::new(),
                }];
            }
            // The outline too, so the boundary prints in every output.
            vec![EntityKind::Hatch(h), polyline(boundary, true)]
        }
        Shape::Image { min, width, height, object, pixels } => vec![EntityKind::Image(Image {
            insert: v(*min),
            u: Vec3::new(width / f64::from(pixels[0]), 0.0, 0.0),
            v: Vec3::new(0.0, height / f64::from(pixels[1]), 0.0),
            size: Vec2::new(f64::from(pixels[0]), f64::from(pixels[1])),
            path: image_path(object),
            name: object.clone(),
            ..Image::default()
        })],
        Shape::Dimension(d) => vec![dimension(d)],
        Shape::Insert { .. } => Vec::new(),
    }
}

/// An insert with its attribute values placed in drawing coordinates.
fn insert(project: &Project, names: &BTreeMap<BlockId, String>, shape: &Shape, place: &Transform) -> Option<Insert> {
    let Shape::Insert { block, at, rotation, scale, values } = shape else { return None };
    let def = project.cad.blocks.get(block)?;
    let own = place.then(&Transform { offset: *at, rotation: *rotation, scale: *scale });
    let attribs = def
        .attributes
        .iter()
        .map(|(tag, a)| Attrib {
            tag: tag.clone(),
            text: text(
                own.apply(a.at),
                a.height * own.scale,
                values.get(tag).unwrap_or(&a.default),
                own.rotation,
                a.align,
            ),
            invisible: !a.visible,
            constant: false,
            prompt: a.prompt.clone(),
            props: Default::default(),
            multiline: None,
            modes: Default::default(),
        })
        .collect();
    Some(Insert {
        block: names.get(block)?.clone(),
        insert: v(*at),
        rotation: rotation.to_radians(),
        scale: Vec3::new(*scale, *scale, 1.0),
        attribs,
        ..Insert::default()
    })
}

/// Add the project's CAD layers and the blocks a page needs, then its annotations, in
/// rendering order. Images get their pixels from the object store.
pub(crate) fn draw(d: &mut Drawing, project: &Project, page: PageId) -> Result<()> {
    check_page_expansion(project, page)?;
    let annotations = project.annotations_on(page);
    if annotations.is_empty() {
        return Ok(());
    }
    let err = |e: cadcraft_doc::DocError| ViewError::Drawing(e.to_string());
    // Linetypes the layers and annotations use, scaled for a metric drawing.
    let standard = cadcraft_doc::library::standard_linetypes_for(d);
    for name in ["DASHED", "DOT", "DASHDOT"] {
        if !d.linetypes.iter().any(|l| l.name == name)
            && let Some(lt) = standard.iter().find(|l| l.name == name)
        {
            d.linetypes.push(lt.clone());
        }
    }
    let mut layers: Vec<&cad::Layer> = project.cad.layers.values().collect();
    layers.sort_by_key(|l| (l.order, l.id));
    for l in layers {
        if !d.layers.iter().any(|x| x.name == l.name) {
            d.layers.push(Layer {
                name: l.name.clone(),
                color: color(l.color),
                linetype: linetype(l.line_style).into(),
                lineweight: lineweight(l.line_weight),
                on: l.visible,
                locked: l.locked,
                ..Layer::default()
            });
        }
    }
    let names = block_names(project);
    // Blocks used on the page, nested ones included, each once.
    let mut needed: Vec<BlockId> = Vec::new();
    let mut stack: Vec<BlockId> = annotations
        .iter()
        .filter_map(|a| match &a.shape {
            Shape::Insert { block, .. } => Some(*block),
            _ => None,
        })
        .collect();
    while let Some(id) = stack.pop() {
        if needed.contains(&id) {
            continue;
        }
        needed.push(id);
        if let Some(b) = project.cad.blocks.get(&id) {
            stack.extend(b.items.iter().filter_map(|i| match &i.shape {
                Shape::Insert { block, .. } => Some(*block),
                _ => None,
            }));
        }
    }
    needed.sort();
    for id in &needed {
        let def = project.cad.blocks.get(id).ok_or_else(|| ViewError::Drawing(format!("missing block {}", id.0)))?;
        let name = &names[id];
        let mut block = Block::new(name);
        block.description = def.description.clone();
        for item in &def.items {
            let common = common(project, &item.style, true);
            let kinds = match &item.shape {
                s @ Shape::Insert { .. } => {
                    insert(project, &names, s, &Transform::IDENTITY).map(EntityKind::Insert).into_iter().collect()
                }
                s => kinds(s),
            };
            for kind in kinds {
                let mut e = Entity::new(d.new_handle(), kind);
                e.common = common.clone();
                block.entities.push(e);
            }
        }
        for (tag, a) in &def.attributes {
            let kind = EntityKind::AttDef(Attrib {
                tag: tag.clone(),
                text: text(a.at, a.height, &a.default, 0.0, a.align),
                invisible: !a.visible,
                constant: false,
                prompt: a.prompt.clone(),
                props: Default::default(),
                multiline: None,
                modes: Default::default(),
            });
            block.entities.push(Entity::new(d.new_handle(), kind));
        }
        d.blocks.insert(name.clone(), Shared::new(block));
    }
    for a in annotations {
        let common = common(project, &a.style, false);
        let kinds = match &a.shape {
            s @ Shape::Insert { .. } => {
                insert(project, &names, s, &Transform::IDENTITY).map(EntityKind::Insert).into_iter().collect()
            }
            s => kinds(s),
        };
        for kind in kinds {
            d.add(&Space::Model, common.clone(), kind).map_err(err)?;
        }
    }
    load_images(d, project, page)
}

/// Decode the page's images (bounded by the model's limits) into the drawing's rasters, so the
/// screen and PNG renderers draw their pixels.
fn load_images(d: &mut Drawing, project: &Project, page: PageId) -> Result<()> {
    let mut decoded_pixels = 0u64;
    for (_, shape, _) in placed_images(project, page)? {
        let Shape::Image { object, pixels, .. } = shape else { continue };
        let path = image_path(&object);
        if d.rasters.get(&path).is_some() {
            continue;
        }
        let Some(bytes) = project.objects.get(&object) else { continue };
        decoded_pixels += u64::from(pixels[0]) * u64::from(pixels[1]);
        if decoded_pixels > 64 * 1024 * 1024 {
            return Err(ViewError::Drawing("CAD page exceeds the decoded image pixel budget".into()));
        }
        let raster = decode_png(bytes.bytes(), pixels)
            .ok_or_else(|| ViewError::Drawing(format!("invalid CAD PNG object {object}")))?;
        d.rasters.insert(&path, Shared::new(raster));
    }
    Ok(())
}

/// A PNG's pixels through CADCraft's hardened decoder, refused beyond the model's limits or if
/// it isn't the size it claims.
pub fn decode_png(bytes: &[u8], pixels: [u32; 2]) -> Option<cadcraft_doc::Raster> {
    if bytes.len() > cad::limits::IMAGE_BYTES || cad::png_size(bytes) != Some(pixels) {
        return None;
    }
    let raster = cadcraft_io::raster::decode(bytes).ok()?;
    ([raster.width(), raster.height()] == pixels).then_some(raster)
}

/// Every image a page shows, blocks expanded: the annotation, the image shape in page
/// coordinates (before the insert's rotation) and the placement that turns it.
pub fn placed_images(project: &Project, page: PageId) -> Result<Vec<(AnnotationId, Shape, Transform)>> {
    check_page_expansion(project, page)?;
    fn walk(project: &Project, shape: &Shape, place: &Transform, depth: usize, out: &mut Vec<(Shape, Transform)>) {
        match shape {
            Shape::Image { .. } => out.push((shape.clone(), *place)),
            Shape::Insert { block, at, rotation, scale, .. } if depth < cad::limits::BLOCK_DEPTH => {
                let inner = place.then(&Transform { offset: *at, rotation: *rotation, scale: *scale });
                if let Some(b) = project.cad.blocks.get(block) {
                    for item in &b.items {
                        if project.cad.resolve(&item.style).visible {
                            walk(project, &item.shape, &inner, depth + 1, out);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for a in project.annotations_on(page) {
        if !project.cad.resolve(&a.style).visible {
            continue;
        }
        let mut found = Vec::new();
        walk(project, &a.shape, &Transform::IDENTITY, 0, &mut found);
        out.extend(found.into_iter().map(|(s, t)| (a.id, s, t)));
    }
    Ok(out)
}

/// A page can contain many individually valid inserts. Bound their combined expansion
/// before CADCraft or the image traversal materialises the display list.
fn check_page_expansion(project: &Project, page: PageId) -> Result<()> {
    let mut cached = BTreeMap::new();
    let mut total = 0u64;
    for a in project.annotations.values().filter(|a| a.page == page) {
        let cost = if let Shape::Insert { block, .. } = &a.shape {
            if let Some(cost) = cached.get(block) {
                *cost
            } else {
                let cost = project.cad.expansion(*block).map_err(|e| ViewError::Drawing(e.to_string()))?;
                cached.insert(*block, cost);
                cost
            }
        } else {
            1
        };
        total = total.saturating_add(cost);
        if total > cad::limits::EXPANSION {
            return Err(ViewError::Drawing("CAD page expands to too many primitives".into()));
        }
    }
    Ok(())
}

/// All referenced assets in exported DXF/DWG definitions, including hidden layers.
/// Walk each block definition once; do not expand individual placements.
pub(crate) fn referenced_images_on(project: &Project, page: PageId) -> BTreeSet<String> {
    let mut images = BTreeSet::new();
    let mut visited = BTreeSet::new();
    let mut stack: Vec<&Shape> = project.annotations.values().filter(|a| a.page == page).map(|a| &a.shape).collect();
    while let Some(shape) = stack.pop() {
        match shape {
            Shape::Image { object, .. } => {
                images.insert(object.clone());
            }
            Shape::Insert { block, .. } if visited.insert(*block) => {
                if let Some(b) = project.cad.blocks.get(block) {
                    stack.extend(b.items.iter().map(|item| &item.shape));
                }
            }
            _ => {}
        }
    }
    images
}
