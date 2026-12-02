//! Native CAD geometry (C0) in the registry: layers, blocks and page annotations, the same
//! operations for the app, the CLI and MCP. Every edit is an ordinary engineering edit lowered
//! to canonical commands (one undo step); none of them reads or changes connectivity, devices,
//! terminals, wires or numbering. Images come only from a file a person names (an import, not
//! offered to assistants) and are copied into the project's object store.

use super::{Arg, Class, Def, Kind, opt, req, s, text};
use ecad_model::cad::{Annotation, AnnotationId, Block, BlockId, Layer, LayerId, Shape, Style, Transform};
use ecad_model::{Command, PageId, Point, Project};
use serde_json::{Value, json};

const RECORD: &str = r#"{"type": "object", "additionalProperties": {}}"#;

const fn record(description: &'static str) -> Arg {
    Arg { name: "record", kind: Kind::Structured(RECORD), required: true, description }
}

pub(super) const DEFS: &[Def] = &[
    Def {
        name: "list_cad_layers",
        title: "List CAD layers",
        description: "The graphical layers: id, name, visibility, lock, colour, line style and weight, rendering order, and how many annotations use each.",
        class: Class::Query,
        args: &[],
        mcp: true,
    },
    Def {
        name: "list_cad_blocks",
        title: "List CAD blocks",
        description: "The graphical block definitions: id, name, items, attribute definitions and how many inserts use each.",
        class: Class::Query,
        args: &[],
        mcp: true,
    },
    Def {
        name: "list_annotations",
        title: "List page annotations",
        description: "A page's graphical annotations in rendering order, with their geometry, style, bounding box and, for dimensions, the measured value.",
        class: Class::Query,
        args: &[text("page", "The page")],
        mcp: true,
    },
    Def {
        name: "put_cad_layer",
        title: "Create or change a CAD layer",
        description: "A graphical layer: name, visible, locked, color [r,g,b], line_style (continuous, dashed, dotted, dashDot), line_weight (ISO 128, hundredths of mm), order. Graphics only.",
        class: Class::Edit,
        args: &[record("The layer; `id` optional for a new layer")],
        mcp: true,
    },
    Def {
        name: "remove_cad_layer",
        title: "Remove a CAD layer",
        description: "Remove a layer nothing is on.",
        class: Class::Edit,
        args: &[text("layer", "Layer name or UUID")],
        mcp: true,
    },
    Def {
        name: "put_cad_block",
        title: "Create or change a CAD block",
        description: "A reusable graphical block: name, items (shape and style, block coordinates around its base point), attributes by TAG. Cycles, missing blocks and excessive nesting are refused.",
        class: Class::Edit,
        args: &[record("The block; `id` optional for a new block")],
        mcp: true,
    },
    Def {
        name: "remove_cad_block",
        title: "Remove a CAD block",
        description: "Remove a block nothing inserts.",
        class: Class::Edit,
        args: &[text("block", "Block name or UUID")],
        mcp: true,
    },
    Def {
        name: "add_annotation",
        title: "Add a page annotation",
        description: "Draw native geometry on a page: a shape (line, polyline, arc, circle, rectangle, text, hatch, dimension, insert) with an optional style. Connects nothing.",
        class: Class::Edit,
        args: &[text("page", "The page"), record("`shape`, optional `style`, `id` and `order`")],
        mcp: true,
    },
    Def {
        name: "update_annotation",
        title: "Change a page annotation",
        description: "Replace an annotation's geometry, style, page or order (the complete annotation record).",
        class: Class::Edit,
        args: &[record("The complete annotation")],
        mcp: true,
    },
    Def {
        name: "remove_annotations",
        title: "Remove page annotations",
        description: "Remove annotations by UUID. Deleting geometry never deletes a terminal, node or wire.",
        class: Class::Edit,
        args: &[text("ids", "Space-separated annotation UUIDs")],
        mcp: true,
    },
    Def {
        name: "transform_annotations",
        title: "Move, turn or scale annotations",
        description: "Move by (dx, dy), turn by `rotation` degrees and scale by `scale` about (x, y), as one step; dimensions measuring them follow where they can (otherwise they become stale and are reported). Never connects or disconnects anything.",
        class: Class::Edit,
        args: &[
            text("ids", "Space-separated annotation UUIDs"),
            opt("dx", "Move right, mm"),
            opt("dy", "Move up, mm"),
            opt("rotation", "Turn counter-clockwise, degrees"),
            opt("scale", "Scale factor (> 0)"),
            opt("x", "Turn and scale about this x, mm (default 0)"),
            opt("y", "Turn and scale about this y, mm (default 0)"),
        ],
        mcp: true,
    },
    Def {
        name: "annotation_details",
        title: "Show an annotation's editing geometry",
        description: "An annotation's grips (index, position, kind), snap points (endpoints, midpoints, centres…), bounding box and, for a dimension, its value and whether it is current, free or stale.",
        class: Class::Query,
        args: &[text("id", "Annotation UUID")],
        mcp: true,
    },
    Def {
        name: "copy_annotations",
        title: "Copy annotations",
        description: "Copies moved by (dx, dy): new identities, drawn on top. A copied dimension measures the copy of its geometry when that is copied too. Graphics only.",
        class: Class::Edit,
        args: &[text("ids", "Space-separated annotation UUIDs"), opt("dx", "Move right, mm"), opt("dy", "Move up, mm")],
        mcp: true,
    },
    Def {
        name: "edit_annotation_grip",
        title: "Drag an annotation's grip",
        description: "Move grip `grip` (from annotation_details) to (x, y): same identity, same kind; degenerate results are refused. Dimensions measuring it follow where they can.",
        class: Class::Edit,
        args: &[
            text("id", "Annotation UUID"),
            text("grip", "Grip index"),
            text("x", "New position x, mm"),
            text("y", "New position y, mm"),
        ],
        mcp: true,
    },
    Def {
        name: "align_annotations",
        title: "Align annotations",
        description: "Align bounding boxes on the selection's left, right, top or bottom edge, or its horizontal (centerX) or vertical (centerY) centre. One step.",
        class: Class::Edit,
        args: &[
            text("ids", "Space-separated annotation UUIDs"),
            text("mode", "left, right, centerX, top, bottom or centerY"),
        ],
        mcp: true,
    },
    Def {
        name: "distribute_annotations",
        title: "Distribute annotations",
        description: "Space centres evenly between the outermost two, horizontally or vertically. One step.",
        class: Class::Edit,
        args: &[
            text("ids", "Space-separated annotation UUIDs (three or more)"),
            text("axis", "horizontal or vertical"),
        ],
        mcp: true,
    },
    Def {
        name: "reconcile_dimension",
        title: "Fit a stale dimension again",
        description: "Fit a dimension to the geometry it measures again (radius and diameter to the circle or arc, other kinds to the nearest key points). Refused when nothing fits.",
        class: Class::Edit,
        args: &[text("id", "Dimension UUID")],
        mcp: true,
    },
    Def {
        name: "detach_dimension",
        title: "Make a dimension free",
        description: "A dimension stops referring to geometry: it keeps its points and shows their distance (it can no longer be stale).",
        class: Class::Edit,
        args: &[text("id", "Dimension UUID")],
        mcp: true,
    },
    Def {
        name: "add_cad_image",
        title: "Place an image",
        description: "Copy a PNG file into the project's object store and place it on a page: lower-left corner at (x, y), `width` mm wide, its height from the image's proportions.",
        class: Class::Import,
        args: &[
            text("page", "The page"),
            text("file", "The PNG file"),
            text("x", "Lower-left corner, mm"),
            text("y", "Lower-left corner, mm"),
            text("width", "Width, mm"),
            opt("layer", "Layer name or UUID"),
        ],
        mcp: false,
    },
];

pub(super) fn contains(name: &str) -> bool {
    DEFS.iter().any(|d| d.name == name)
}

fn number(args: &Value, key: &str, default: f64) -> Result<f64, String> {
    match s(args, key) {
        None | Some("") => Ok(default),
        Some(v) => v
            .trim()
            .replace(',', ".")
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .ok_or_else(|| format!("`{key}` must be a number")),
    }
}

fn layer(p: &Project, reference: &str) -> Result<LayerId, String> {
    if let Ok(id) = uuid::Uuid::parse_str(reference.trim_start_matches("id:")) {
        let id = LayerId(id);
        return p.cad.layers.contains_key(&id).then_some(id).ok_or_else(|| format!("no layer {reference}"));
    }
    p.cad
        .layers
        .values()
        .find(|l| l.name.eq_ignore_ascii_case(reference))
        .map(|l| l.id)
        .ok_or_else(|| format!("no layer `{reference}`"))
}

fn block(p: &Project, reference: &str) -> Result<BlockId, String> {
    if let Ok(id) = uuid::Uuid::parse_str(reference.trim_start_matches("id:")) {
        let id = BlockId(id);
        return p.cad.blocks.contains_key(&id).then_some(id).ok_or_else(|| format!("no block {reference}"));
    }
    p.cad
        .blocks
        .values()
        .find(|b| b.name.eq_ignore_ascii_case(reference))
        .map(|b| b.id)
        .ok_or_else(|| format!("no block `{reference}`"))
}

fn ids(args: &Value) -> Result<Vec<AnnotationId>, String> {
    let list: Vec<AnnotationId> = req(args, "ids")?
        .split_whitespace()
        .map(|t| uuid::Uuid::parse_str(t).map(AnnotationId).map_err(|e| format!("`{t}`: {e}")))
        .collect::<Result<_, _>>()?;
    if list.is_empty() {
        return Err("name at least one annotation".into());
    }
    if list.iter().copied().collect::<std::collections::BTreeSet<_>>().len() != list.len() {
        return Err("annotation IDs must be unique".into());
    }
    Ok(list)
}

fn one(args: &Value, key: &str) -> Result<AnnotationId, String> {
    let t = req(args, key)?.trim();
    uuid::Uuid::parse_str(t).map(AnnotationId).map_err(|e| format!("`{t}`: {e}"))
}

fn edited(e: crate::cad::edit::Edit) -> (Vec<Command>, Value) {
    (e.commands, json!({"stale": e.stale}))
}

fn with_id(record: &Value) -> Value {
    let mut r = record.clone();
    if r.get("id").is_none() {
        r["id"] = json!(uuid::Uuid::new_v4());
    }
    r
}

fn summary(p: &Project, a: &Annotation) -> Value {
    let bounds = p.cad.bounds(&a.shape, &Transform::IDENTITY).map(|(lo, hi)| json!([[lo.x, lo.y], [hi.x, hi.y]]));
    let mut v = json!({
        "id": a.id,
        "kind": a.shape.kind_name(),
        "shape": a.shape,
        "style": a.style,
        "order": a.order,
        "layer": a.style.layer.and_then(|l| p.cad.layers.get(&l)).map(|l| l.name.clone()),
        "bounds": bounds,
    });
    if let Shape::Dimension(d) = &a.shape {
        v["measurement"] = json!(d.measurement());
        v["label"] = json!(d.label());
    }
    v
}

pub(super) fn query(p: &Project, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "list_cad_layers" => {
            let mut layers: Vec<&Layer> = p.cad.layers.values().collect();
            layers.sort_by_key(|l| (l.order, l.id));
            Ok(json!(
                layers
                    .iter()
                    .map(|l| {
                        let used = p.annotations.values().filter(|a| a.style.layer == Some(l.id)).count();
                        json!({"layer": l, "annotations": used})
                    })
                    .collect::<Vec<_>>()
            ))
        }
        "list_cad_blocks" => Ok(json!(
            p.cad
                .blocks
                .values()
                .map(|b| {
                    let used = p
                        .annotations
                        .values()
                        .filter(|a| matches!(a.shape, Shape::Insert { block, .. } if block == b.id))
                        .count();
                    json!({"block": b, "inserts": used, "expansion": p.cad.expansion(b.id).ok()})
                })
                .collect::<Vec<_>>()
        )),
        "annotation_details" => {
            use ecad_model::cad::geometry;
            let id = one(args, "id")?;
            let a = p.annotations.get(&id).ok_or_else(|| format!("no annotation {}", id.0))?;
            let g = geometry::geometry(&p.cad, &a.shape, &Transform::IDENTITY);
            let mut v = summary(p, a);
            v["grips"] = json!(geometry::grips(&a.shape));
            v["points"] = json!(g.points.iter().map(|(k, q)| json!({"kind": k, "at": q})).collect::<Vec<_>>());
            v["truncated"] = json!(g.truncated);
            if let Some(status) = p.dimension_status(id) {
                v["status"] = json!(status);
            }
            v["measuredBy"] = json!(p.dimensions_of(id).iter().map(|d| d.id).collect::<Vec<_>>());
            Ok(v)
        }
        "list_annotations" => {
            let page = crate::script::find_page(p, req(args, "page")?)?;
            Ok(json!(p.annotations_on(page).into_iter().map(|a| summary(p, a)).collect::<Vec<_>>()))
        }
        _ => Err(format!("unknown CAD query {name}")),
    }
}

fn next_order(p: &Project, page: PageId) -> u64 {
    crate::cad::edit::next_order(p, page)
}

pub(super) fn lower(p: &Project, name: &str, args: &Value) -> Result<(Vec<Command>, Value), String> {
    match name {
        "put_cad_layer" => {
            let layer: Layer = serde_json::from_value(with_id(&args["record"])).map_err(|e| format!("layer: {e}"))?;
            let id = layer.id;
            Ok((vec![Command::PutCadLayer(Box::new(layer))], json!({"layer": id})))
        }
        "remove_cad_layer" => Ok((vec![Command::RemoveCadLayer(layer(p, req(args, "layer")?)?)], json!({}))),
        "put_cad_block" => {
            let block: Block = serde_json::from_value(with_id(&args["record"])).map_err(|e| format!("block: {e}"))?;
            let id = block.id;
            Ok((vec![Command::PutCadBlock(Box::new(block))], json!({"block": id})))
        }
        "remove_cad_block" => Ok((vec![Command::RemoveCadBlock(block(p, req(args, "block")?)?)], json!({}))),
        "add_annotation" => {
            let page = crate::script::find_page(p, req(args, "page")?)?;
            let mut record = with_id(&args["record"]);
            record["page"] = json!(page);
            if record.get("order").is_none() {
                record["order"] = json!(next_order(p, page));
            }
            let a: Annotation = serde_json::from_value(record).map_err(|e| format!("annotation: {e}"))?;
            let id = a.id;
            Ok((vec![Command::AddAnnotation(Box::new(a))], json!({"annotation": id})))
        }
        "update_annotation" => {
            let a: Annotation =
                serde_json::from_value(args["record"].clone()).map_err(|e| format!("annotation: {e}"))?;
            Ok((vec![Command::UpdateAnnotation(Box::new(a))], json!({})))
        }
        "remove_annotations" => Ok(edited(crate::cad::edit::remove(p, &ids(args)?)?)),
        "transform_annotations" => {
            let (dx, dy) = (number(args, "dx", 0.0)?, number(args, "dy", 0.0)?);
            let (rotation, scale) = (number(args, "rotation", 0.0)?, number(args, "scale", 1.0)?);
            if scale <= 0.0 {
                return Err("`scale` must be greater than 0".into());
            }
            let about = Point::new(number(args, "x", 0.0)?, number(args, "y", 0.0)?);
            let t = crate::cad::edit::about(about, rotation, scale, Point::new(dx, dy));
            Ok(edited(crate::cad::edit::transform(p, &ids(args)?, t)?))
        }
        "copy_annotations" => {
            let by = Point::new(number(args, "dx", 0.0)?, number(args, "dy", 0.0)?);
            let (e, new) = crate::cad::edit::copy(p, &ids(args)?, by)?;
            Ok((e.commands, json!({"annotations": new})))
        }
        "edit_annotation_grip" => {
            let grip = req(args, "grip")?.trim().parse::<usize>().map_err(|_| "`grip` must be an index".to_owned())?;
            let to = Point::new(number(args, "x", f64::NAN)?, number(args, "y", f64::NAN)?);
            Ok(edited(crate::cad::edit::grip(p, one(args, "id")?, grip, to)?))
        }
        "align_annotations" => {
            let mode: crate::cad::edit::AlignMode =
                serde_json::from_value(json!(req(args, "mode")?.trim())).map_err(|_| "unknown `mode`".to_owned())?;
            Ok(edited(crate::cad::edit::align(p, &ids(args)?, mode)?))
        }
        "distribute_annotations" => {
            let vertical = match req(args, "axis")?.trim() {
                "horizontal" => false,
                "vertical" => true,
                other => return Err(format!("unknown axis `{other}`")),
            };
            Ok(edited(crate::cad::edit::distribute(p, &ids(args)?, vertical)?))
        }
        "reconcile_dimension" => Ok(edited(crate::cad::edit::reconcile(p, one(args, "id")?)?)),
        "detach_dimension" => Ok(edited(crate::cad::edit::detach(p, one(args, "id")?)?)),
        "add_cad_image" => {
            let page = crate::script::find_page(p, req(args, "page")?)?;
            let path = std::path::Path::new(req(args, "file")?);
            let bytes = read_image(path)?;
            let pixels = ecad_model::cad::png_size(&bytes).ok_or("only PNG images can be placed")?;
            if ecad_view::cad::decode_png(&bytes, pixels).is_none() {
                return Err(format!("{}: not a valid PNG within the limits", path.display()));
            }
            let (x, y, width) =
                (number(args, "x", f64::NAN)?, number(args, "y", f64::NAN)?, number(args, "width", f64::NAN)?);
            let height = width * f64::from(pixels[1]) / f64::from(pixels[0]);
            let object = ecad_model::product::Object::new(bytes);
            let sha = object.name();
            let style = Style { layer: s(args, "layer").map(|l| layer(p, l)).transpose()?, ..Style::default() };
            let a = Annotation {
                id: AnnotationId::new(),
                page,
                shape: Shape::Image { min: Point::new(x, y), width, height, object: sha.clone(), pixels },
                style,
                order: next_order(p, page),
            };
            let id = a.id;
            let mut commands = Vec::new();
            if !p.objects.contains_key(&sha) {
                commands.push(Command::AddObjects([(sha.clone(), object)].into()));
            }
            commands.push(Command::AddAnnotation(Box::new(a)));
            Ok((commands, json!({"annotation": id, "object": sha, "pixels": pixels})))
        }
        _ => Err(format!("unknown CAD operation {name}")),
    }
}

/// An image file, read with the model's size limit (a larger one is refused before it is held).
fn read_image(path: &std::path::Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let meta = std::fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("{} is not a regular file", path.display()));
    }
    let limit = ecad_model::cad::limits::IMAGE_BYTES as u64;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(limit + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() as u64 > limit {
        return Err(format!("{} is larger than {} MB", path.display(), limit >> 20));
    }
    Ok(bytes)
}
