# Native CAD geometry (C0)

Electric Studio's pages can carry native 2D CAD geometry next to the electrical drawing:
notes, frames, hatched areas, dimensions, a company logo, a picture. This is the shared
foundation the later CAD milestones build on (C1 drawing tools, grips and snapping; C2 symbol
and component geometry editors, DXF and SVG import).

Generated documentation pages remain owned by the M14 document generator. C0 annotations may be
placed on schematic and layout pages, not generated documentation pages.

CAD geometry is **graphics only**. It is never connectivity: a line drawn over a connection
point, or a block moved onto one, connects nothing; deleting geometry never deletes a terminal,
node or wire; no CAD edit changes a device, terminal, PLC address, wire number or any other
identifier.

## What there is

| Entity | What it is |
|---|---|
| Line | Two points. A dashed or dotted line is a line with a dashed or dotted line style. |
| Polyline | Two or more points, open or closed. |
| Arc | Centre, radius, start and end angles (degrees, counter-clockwise). |
| Circle | Centre and radius. |
| Rectangle | Lower-left and upper-right corners (axis-aligned). |
| Text | Position, height, value (several lines allowed), rotation, left/centre/right. |
| Hatch | A closed boundary, filled solid or with parallel lines (angle, spacing). |
| Image | A PNG from the project's object store, its lower-left corner and size in mm. |
| Dimension | Horizontal, vertical, aligned, radius, diameter or angle, from definition points. |
| Block insert | A reusable block placed, turned and scaled, with attribute values. |

All coordinates are page millimetres with y up, like the rest of the page. Values must be finite
and within ±1 km; sizes must be positive; a polyline or hatch has at most 10 000 points; a text
at most 4 096 characters. Anything else is refused before it is stored.

### Layers

A layer has a name, visibility, a lock, a colour, a line style (continuous, dashed, dotted,
dash-dot), an ISO 128 line weight (0.13–2.0 mm) and a rendering order. An annotation on a layer
takes the layer's colour, line style and weight unless it sets its own; one on no layer uses
black (shown white on a dark screen), continuous, 0.25 mm. Pages draw annotations by layer order,
then by their own order, then by identity, always the same way.

- A **hidden** layer isn't drawn on screen, in PNG, SVG or PDF; DXF and DWG keep it, switched off.
- A **locked** layer refuses adding, changing or removing annotations on it.
- A layer in use can't be removed. Names are unique; the names the drawing itself uses
  (`SYMBOLS`, `WIRES`, `TAGS`, `FRAME` …) are reserved.

### Blocks and attributes

A block is reusable geometry around its base point (the origin), with attribute definitions
(`COMPANY`, `DRAWN` …: position, height, default value, prompt, visibility). An insert places it
with a rotation and a uniform scale and gives attribute values; attributes without a value show
their default. Blocks may insert other blocks. Refused: a block that inserts itself directly or
through others, nesting deeper than 8, a block that would expand to more than one million
primitives, an insert of a missing block or with a value for an attribute the block doesn't
define, removing a block that is inserted, and removing attributes still used by direct or
nested inserts. Bounds include visible instance attribute values, not just their defaults.

### Dimensions

A dimension's value is computed from its definition points, never from the drawing's zoom or
resolution: millimetres for distances, degrees for angles, at 0–6 decimals with a decimal comma,
with `R`, `Ø` or `°` (`80`, `R8`, `Ø16`, `90°`). An override text may contain `<>` for the
measured value. A dimension may name the non-dimension annotation it measures on the same
page (which must exist, and can't be removed or moved to another page while measured); there is no constraint solving: moving the geometry doesn't move the
dimension.

### Images

Images are PNG files copied into the project's object store (named by their SHA-256, like
product assets): never a link to a file elsewhere, never a download. At most 8 192 pixels a
side and 16 MB. A missing image object is reported by the checks and blocks release, as for a
product asset.

### Transformations

Annotations can be moved, turned and scaled about a point as one step. Arcs, circles, texts,
hatches, dimensions and inserts keep their kind; a rectangle turned by other than a right angle
becomes a closed polyline; horizontal and vertical dimensions may only be rotated by multiples
of 90 degrees (preserving the measurement axis and offset side). Other rotations are refused
rather than changing a projected measurement into an aligned distance. Images move and scale but
don't turn on their own (inside a turned block they turn with it).

## In the app

**CAD** in the toolbar opens the layers and blocks window: each layer's visibility and lock,
a new layer, and the blocks with how often they are inserted. Each change is one undo step.
Drawing tools, grips and snapping come with C1; until then annotations are made through the
registry (CLI, MCP proposals, scripts). The canvas shows an image as its frame; the PNG, SVG,
DXF and DWG outputs carry its pixels.

## From the command line and MCP

| Operation | Class | What it does |
|---|---|---|
| `list_cad_layers`, `list_cad_blocks`, `list_annotations page=…` | query | layers, blocks, a page's annotations with bounds and dimension values |
| `put_cad_layer`, `remove_cad_layer` | edit | a layer |
| `put_cad_block`, `remove_cad_block` | edit | a block definition |
| `add_annotation page=…`, `update_annotation`, `remove_annotations ids=…` | edit | annotations |
| `transform_annotations ids=… dx dy rotation scale x y` | edit | move, turn, scale as one step |
| `add_cad_image page file x y width [layer]` | import | copy a PNG into the store and place it |

```sh
ecad query proj list_annotations page=1
ecad run proj add_annotation page=1 'record={"shape":{"type":"circle","center":{"x":120,"y":80},"radius":5},"style":{"layer":"…"}}'
ecad run proj transform_annotations ids="…" dx=10 rotation=90 x=120 y=80 --apply
ecad export proj out --only svg,pdf,dxf
```

Edits are ordinary engineering edits: previewed, preparable as change sets, applicable by
trusted automation within a person's automation scope. MCP offers the queries and the
`prepare_*` proposals only; a person approves them in the app. The image import reads a file a
person names: it is an import, never offered to assistants.

## Exports

| Output | Native CAD |
|---|---|
| Screen, PNG | Everything visible; the canvas shows images as frames, PNG with pixels |
| PDF | Everything visible at 1:1 on the sheet; images as their frame (see below) |
| DXF, DWG | Layers (hidden ones off), blocks with attribute definitions, inserts with values, dimensions, hatches; images as IMAGE entities referencing `images/<sha256>.png`, written beside them |
| SVG | One file per page at the sheet's physical size (`width="420mm"`), the `viewBox` in mm; images embedded as PNG data; text as outlines, as in the PDF |

What an output can't carry exactly is listed in `export-report.txt` (and by
`ecad_view::export_notes`), never dropped silently. Today that is images in the PDF: CADCraft's
PDF writer embeds no raster images, so the PDF shows the image's frame. Hidden nested images
are not rendered, but their DXF/DWG sidecar assets are retained. Before rendering a page, the
adapter rejects combined block expansion above one million primitives. Decoded images are limited
to 64 Mi pixels per page and SVG embedded image data to 64 MiB per page; invalid PNG decoding
is refused. These are development-stage safeguards, not a qualified performance guarantee.

## Files

`cad.json` holds the layers and blocks; each page file holds its annotations; images are in
`objects/`. A project gets format 10 with its first CAD layer, block or annotation (the previous
files are kept in `.ecad/backup-before-format-10`); every other project keeps its format. A
format 9 or older folder with CAD data is refused rather than read partially.

## For developers

- **Model** (`ecad_model::cad`): `Shape`, `Layer`, `Style` (attributes after inheritance:
  `Cad::resolve`), `Block`, `AttributeDef`, `Annotation`, `Dimension` (`measurement`, `label`),
  `Transform`, `Cad::bounds`, `Cad::expansion` (cycles, depth and expansion limits),
  `limits`, `png_size`. Commands `PutCadLayer`, `RemoveCadLayer`, `PutCadBlock`,
  `RemoveCadBlock`, `AddAnnotation`, `UpdateAnnotation`, `RemoveAnnotation`, `SetCad`, applied
  out of line in `Project::apply_cad`; each returns its exact inverse. No rendering or UI
  dependency.
- **Adapter** (`ecad_view::cad`): the one mapping onto CADCraft entities (layers, linetypes,
  lineweights, blocks with `AttDef`, inserts with `Attrib`, dimensions with the model's text,
  hatches, IMAGE entities with pixels from CADCraft's hardened decoder). `page_svg`,
  `export_notes`, `placed_images`. Every output goes through `page_drawing`.
- **Persistence** (`ecad_project`): `FORMAT_CAD = 10`, `cad.json`, page files' `annotations`,
  `load_cad` (validated with `SetCad`, then the image objects).
- **Registry** (`registry/cad.rs`), **session** (`session/cad.rs`, `UiEvent::CadOp`), **app**
  (`apps/ecad-app/src/cad.rs`).
- **Tests**: `ecad_model::cad::tests`, `crates/ecad-view/tests/cad.rs`, the golden
  `with_cad_page1.{dxf,png,svg}`, `ecad_project` format 10 test,
  `tests/acceptance/tests/native_cad.rs`, cumulative `tests/acceptance/tests/lifecycle/cad.rs`,
  CLI test, benchmark project `cad`.
