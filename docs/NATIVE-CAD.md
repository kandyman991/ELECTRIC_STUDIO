# Native CAD geometry (C0), interactive CAD tools (C1) and geometry editors (C2)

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

The **CAD icon strip** above the drawing starts common tools directly. Hover for names and
shortcuts; the active tool is highlighted. The **CAD** menu button opens the full CAD window
(C1) for advanced tools and settings. Every committed gesture is one undo step; pointer
movements, previews and unfinished gestures change nothing.

**Tools.** Select, Line (L), Polyline (P), Rectangle, Circle (C), Arc, Text (T), Hatch, Image,
the six dimensions (D for aligned), Insert block, and with a selection Move (M), Copy, Rotate (R)
and Scale. The status bar says what the tool needs next and shows the snapped pointer position.

| Tool | Points |
|---|---|
| Line | first point, then next points (a chain); Enter or Esc ends |
| Polyline, Hatch | points; click the first point to close, Enter to finish |
| Rectangle | two corners |
| Circle | centre, then a point or a typed radius |
| Arc | centre, start (or a typed radius), end counter-clockwise (or a typed end angle) |
| Text | the insertion point; text, height and alignment from the window's settings |
| Horizontal, vertical, aligned dimension | two points, then where the dimension line goes |
| Radius, diameter dimension | click the circle or arc |
| Angle dimension | vertex, first leg, second leg (counter-clockwise) |
| Insert block | the insertion point; rotation and scale from the settings |
| Image | choose a PNG (the file picker), then the lower-left corner and a second corner for the width |
| Move, Copy | base point, then destination (Copy repeats) |
| Rotate | centre, then a point (its direction is the angle) or a typed angle |
| Scale | base point, then a typed factor, or a reference point and a new point |

New geometry goes on the **active layer** (the radio in the layer table).

**Typing coordinates.** The window's *Type* field takes `x;y` (absolute mm), `@dx;dy`
(relative to the last point), `@distance<angle`, or a number: a distance along the pointer's
direction, a radius, an angle or a factor, depending on the step. A comma is a decimal
separator: `7,5`.

**Snapping.** End (also vertices and corners), mid, centre, quadrant, insertion, intersection,
perpendicular (from the previous point), electrical connection points and the grid, each
switchable; F3 toggles the object snaps, F8 ortho. The aperture is in screen pixels (10 by
default), so snapping feels the same at every zoom. The nearest candidate wins; at the same
spot the kind decides (connection point, end, intersection, centre, quadrant, mid, insertion,
perpendicular). Hidden layers aren't snapped to. **Snapping to a connection point borrows its
position only: it connects nothing.**

**Selecting and editing.** Click an annotation (electrical items are picked first); Shift adds
or removes; drag left to right for a window (fully inside), right to left for a crossing
selection. Clicking again on the same spot picks the next of overlapping annotations. Grips
appear on the selection: ends and vertices, centres (move), radius points, rectangle corners and
edges, a dimension's points and its line. Dragging a grip edits the shape in place (same
identity, same kind; a degenerate result is refused). Dragging the selection moves it; with Ctrl
it copies. Delete removes it (a dimension and what it measures can go together; geometry another
dimension still measures can't). Locked layers' annotations can't be picked, and the model
refuses any change to them whatever the interface.

**Precision.** Alignment of two or more (left, horizontal centre, right, top, vertical centre,
bottom of their boxes) and distribution of three or more (centres evenly spaced) are buttons in
the window. Quarter turns are exact. Horizontal and vertical dimensions turn only by multiples of
90°, images don't turn on their own, and mirroring isn't available: such edits are refused,
never approximated.

**Properties.** For each selected annotation: its layer, its own colour, line style and weight
or "by layer" (showing what it inherits), a text's value and height, a dimension's decimals,
text height and override text (`<>` is the value).

**Dimension association.** A shared snap point may belong to several annotations. The
dimension is linked only if its definition points identify one common eligible object
among the evaluated snap candidates and its initial measurement is current. Otherwise
it is a free dimension, measuring its own points rather than following an annotation.

**Stale dimensions.** A dimension that measures an annotation follows edits of it made with the
tools or the registry. When it can't (or the geometry changed another way), it is **stale**: the
canvas marks it, the window lists it with *Reconcile* (fit it to the geometry again) and
*Detach* (measure nothing, keep its points), the checks report `stale-dimension`, release is
blocked, and exports list it in `export-report.txt`.

**Images** show their pixels on the canvas inside their frames.

## From the command line and MCP

| Operation | Class | What it does |
|---|---|---|
| `list_cad_layers`, `list_cad_blocks`, `list_annotations page=…` | query | layers, blocks, a page's annotations with bounds and dimension values |
| `put_cad_layer`, `remove_cad_layer` | edit | a layer |
| `put_cad_block`, `remove_cad_block` | edit | a block definition |
| `add_annotation page=…`, `update_annotation`, `remove_annotations ids=…` | edit | annotations |
| `transform_annotations ids=… dx dy rotation scale x y` | edit | move, turn, scale as one step; measuring dimensions follow (C1) |
| `annotation_details id=…` | query | grips, snap points, bounds, a dimension's status and value (C1) |
| `copy_annotations ids=… dx dy` | edit | copies with new identities (C1) |
| `edit_annotation_grip id grip x y` | edit | drag one grip (C1) |
| `align_annotations ids mode`, `distribute_annotations ids axis` | edit | alignment and distribution (C1) |
| `reconcile_dimension id`, `detach_dimension id` | edit | stale dimensions (C1) |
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
`ecad_view::export_notes`), never dropped silently. Today that is images in the PDF and any stale dimension (C1), exported as drawn but listed: CADCraft's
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

## Symbol and component geometry editors (C2)

*Implemented, awaiting independent review ([evidence](C2_REVIEW.md)).*

**Symbols** (the **Symbols** button): *Edit* an existing symbol, *Copy* one under a new id, or
type an id and press *New*. The editor opens on a scratch page with the CAD window: draw with
the ordinary tools on the **Graphics** layer; write `{tag}`, `{description}` or `{product}` as
text on the **Fields** layer where a drawing should print that field; add **connection points**
with a name and the direction their wire leaves (up, down, left, right). *Set origin* moves
everything so a point becomes the insertion point. Description, tag prefix, category, role and
the hide and bridge options are the symbol's properties; the role is chosen by you, never
guessed from the drawing. Errors (empty symbol, duplicate or coincident unbridged points, a role
without enough points) block saving; warnings don't. **Save** adds or changes the symbol in one
undo step; **Cancel** changes nothing. While the editor is open the project itself can't be
edited or saved.

**Changing a symbol drawings use.** Graphics, text and display options save directly. Moving,
adding or renaming connection points is previewed first: **Preview** lists every drawing and
page, how far each point moves, the terminal mappings, wires and nodes involved, safety-related
devices and anything unresolved. Tick *I reviewed this impact* and save; the confirmation is
bound to exactly that impact. Renamed points are given as `old=new`; nothing is renamed or
reassigned by guess. Removing a point a drawing uses, or changing the role or bridges of a used
symbol, is refused: draw a new symbol and replace the devices instead.

**Component geometry** (*Geometry…* next to a product): the **Footprint** page holds the body
(**Body**), the DIN rail's axis (**Mounting**, one horizontal line), screw holes (**Drilling**,
circles) and the free space it needs (**Clearance**, one rectangle); the **Front** page the
front view, door cut-outs (**Cut-out**) and door holes (**Door drilling**). All in mm around the
component's origin. Mounting kind, depth and allowed rotations are properties. Anything not
drawn stays *unresolved*, never invented. **Save** attaches it to the product as its geometry
(an immutable, versioned asset); tick *Also set the product's size…* to copy the sizes,
clearances, cut-out and mounting it states into the product fields. Layouts then draw it at
each placed device, which keeps its position.

**Importing DXF and SVG** (in either editor): *Choose file…*, then **Read and report** shows the
file's digest, units, extent, layers, what was converted, left out, converted with a loss and
disabled (scripts, event handlers, external and `file:` references are never run or fetched).
Map source layers to the editor's layers (`BODY=Body; DRILL=Drilling`), give a **scale** when
the units are unknown (unitless DXF is read as mm, SVG pixels at 96 per inch, and either needs
your scale factor before placing), then **Place it**. The shapes land in the editor only — adapt
them before saving. Files are read in a separate contained worker; a file it can't read safely
is refused. See [C2_REVIEW.md §5](C2_REVIEW.md) for what each format keeps and loses.

From the command line, `ecad import-geometry <file> [--scale f] [--json]` prints the same report;
`ecad query <dir> symbol_impact record=@new.json` previews a change and `ecad run <dir>
update_symbol record=@new.json confirm=<digest>` prepares it (a person reviews it). Assistants
(MCP) can read symbols, impacts and product geometry and propose changes; they never import
files.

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

### Interactive tools (C1)

- `ecad_model::cad::geometry`: curves, key points and click areas of a shape (blocks expanded,
  hidden items left out, at most `BUDGET` = 4 096 elements per annotation), intersections,
  perpendicular feet, grips (`grips`, `with_grip`: stable indices, kind kept), dimension status
  (`dimension_status`, `follow`, `reconcile`); `Project::stale_dimensions`.
- `ecad_editor::cad`: `CadTool`, `Settings`, the interaction state inside `Editor`; `cad::snap`
  (a per-revision grid index of the page's visible annotations; at most 64 annotations and 48
  curves per query); `cad::edit` (edits shared with the registry, each a list of commands for
  one transaction).
- Session: `UiEvent::Tool { tool: "cad:line" | "cad:dimension:radius" | "cad:insert:<block>" … }`,
  `CadSettings`, `CadInput`, `CadSelect`, `Modifiers`, `KeyName::Enter`; `Frame.cad` (tool,
  prompt, snapped cursor, settings, selection rows, stale list), `Frame.images` and
  `Session::image_rgba` for the canvas.
- Overlays: `CadShape { mark: hover | selected | preview }`, `Grip`, `Snap`, `Window`, `Stale`.
- Evidence and decisions: [C1_REVIEW.md](C1_REVIEW.md).
