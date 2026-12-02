# Cabinet and machine layouts (M15)

A layout page shows a cabinet mounting plate, a cabinet door or a machine at scale. The
devices on it are the project's devices, not copies; the sizes come from their products; the
layout never changes a tag, terminal, wire, cable or connection.

## Layouts and locations

| Kind | Shows | Holds |
|---|---|---|
| Plate | A mounting plate (`+CAB.P`) | DIN rails, wiring ducts, device footprints, mechanical components (end stops, brackets) |
| Door | A cabinet door (`+CAB.D`) | Device front views with their cut-outs and mounting holes; dimensions are drawn |
| Machine | The machine (`+CONV`), optionally over an underlay of its mechanical drawing | Field devices, junction boxes and cabinets as locations, cable routes |

A layout names the **location** it shows and may have a **margin**: the band along every edge
that can't take equipment or cut-outs. The usable area is the outline less the margin.

Create one with `add_layout_page kind=door width=600 height=800 location=+CAB.D margin=30`
(app, CLI `ecad run`, MCP `prepare_add_layout_page`); change it with `set_layout`. Layouts made
before M15 are plates without a location and stay exactly as they were.

## Where equipment belongs: "not placed yet"

A device belongs on the layout showing its location, or the nearest parent location that has
one; when a cabinet has a plate and a door, door-mounted devices (product mounting `door` or a
cut-out) belong on the door. The **not placed yet** list is every device that has a product and
is on no layout, each with the layout it belongs on. It is computed from the model, so it is the
same after saving, reopening, undo or restoring a baseline.

New equipment (a retrofit, a template instance, generated devices) always arrives in this list.
Nothing is placed automatically.

## Placing and editing

- `place_on_layout page=L1 device=-K1 x=50 y=80 rotation=90 snap=yes` places one device (or a
  mechanical `product=`, or a `location=` on a machine) with its lower-left corner at x,y (mm).
  On a plate `snap=yes` snaps to the 5 mm grid and onto a nearby rail, as the app does when you
  click a device in the side list and then the plate.
- `add_rail`, `add_duct` add rails (TS 35) and ducts with their length (and a duct's width and
  depth), optionally with their product for the cut list.
- `move_layout_item item=-K1 x=… y=… rotation=…`, `align_layout_items items="-K1 -K2 -K3"
  edge=bottom` and `remove_layout_item` move, align or remove only the items they name.
- Rotation is 0, 90, 180 or 270 degrees counter-clockwise. The outline swaps width and height
  on a quarter turn; product clearances turn with the item.
- Every edit is one undo step and saves deterministically.

**Placing the not-placed equipment** (`place_unplaced`, the app's *Place not-placed equipment…*)
is the only layout optimisation. It is a global operation: previewed, confirmed by a person,
never run by automation or by any other operation. It puts each not-placed rail-mounted device
with a known size into the first free rail position on its plate (rails top to bottom, left to
right, whole millimetres, keeping product clearances) and lists what doesn't fit and why. It
never moves anything already placed.

## Geometry from products

- **Footprint** (plate, machine): the device's products' widths side by side (a terminal strip's
  terminals counted as the BOM counts them), as high as the highest.
- **Front view** (door): the size of the device's door product (the one with a cut-out or door
  mounting).
- **Clearances**: each product's minimum free space per side (`clearances` field:
  `top=30 bottom=30 right=10`), the widest per side over the device's products.
- **Cut-out and mounting holes**: the product's `cutout` field, e.g. `round 22.5` or
  `rect 92x92 holes 40,40,4 -40,-40,4` (holes as x,y,diameter from the cut-out's centre).
- **Mounting**: `din rail`, `screw`, `door` or other.

**Component geometry (C2).** When a device's product has component geometry (drawn in the
component editor, [NATIVE-CAD.md](NATIVE-CAD.md#symbol-and-component-geometry-editors-c2)), plate and
machine layouts draw its footprint, mounting holes and dashed clearance envelope, and door
layouts its front view, dashed cut-outs and door holes, centred on the placed item and turned
with it. Setting geometry never moves an installed device; an outline change is reported.

Product data is entered or imported like any other field and verified by a person. **A missing
size or cut-out is reported, never invented**: the device is drawn with a dashed one-module
placeholder and the `missing-geometry` check names it.

## Doors and manufacturing drawings

A door layout draws each front view, its cut-out (dashed) and its mounting holes, and the
door's dimensions: the overall width and height, the ordinates of every cut-out centre from the
door's lower-left corner, and each cut-out's size. The drawing goes through the existing export
(PDF, DXF, DWG, PNG).

## Machine layouts and cable routes

A cabinet or junction box is shown on a machine layout as a **location item** sized by its
enclosure product (a product of that location). A cable's route is a polyline on the machine
layout (`set_cable_route cable=-W1 page=M1 points="800,1300 4000,1300 4000,2200"`).

- The **route length** is calculated along the points (mm; reports print metres) and only when
  the route is **complete**: it runs from the outline at one end to the outline at the other,
  and every device the cable's wires reach is at one of those two places (on the layout itself
  or inside a location item).
- The **allowance** (terminations, loops, rises inside the cabinet) and the **installed length**
  (measured or specified on site) are entered by a person (`set_cable_lengths`) and always
  reported apart from the calculated length. The total is route plus allowance.
- A missing or incomplete route leaves the length **unknown** with the reason
  (`route-incomplete`); nothing is estimated.
- Editing a route never changes a wire, a core, a cable or the connectivity.

`cable-lengths.csv` (and `ecad report <dir> cable-lengths`) lists every cable's state, route,
allowance, total and installed length. With a machine layout or an entered length, the M14 cable
list document gains the same columns.

## Checks

| Rule | Severity | Means |
|---|---|---|
| `plate-full` | error (blocks release) | Not-placed equipment for a plate fits in no free rail position without moving what is placed |
| `rail-full` | error | The devices on a rail need more length than it has, or extend past its ends |
| `invalid-mounting` | error | A DIN-rail device on no rail, a door device on a plate, a plate device on a door, cabinet equipment on a machine |
| `invalid-cutout` | error | A cut-out leaves the usable door area, overlaps another, or is larger than its front |
| `layout-clearance` | warning | A device or component lies inside another's product clearance |
| `panel-overlap` | warning | Two outlines overlap (M5 rule, now also components and locations) |
| `panel-off-plate` | warning | An item sticks out of the layout or into its margin (M5 rule) |
| `missing-geometry` | warning | A placed item has no product size, or a door device no cut-out (was `panel-no-size`) |
| `unplaced` | warning | Equipment that belongs on a layout is not placed yet |
| `route-incomplete` | warning | A cable to equipment on a machine layout has no complete route |
| `mechanical-not-in-bom` | warning | A layout shows more mechanical components of a product than its location and ancestors list in the BOM |
| `layout-location` | warning | A door or machine layout names no location |

The checks are deterministic and part of the common checks: the app's checks panel and the
layout side panel, `ecad check`, `ecad layout` and the release gate show the same findings.
Errors block a production release; drafts, layout editing and working exports never need
release approval. Mechanical quantities are reconciled per layout page (not summed across
multiple views of the same location). The checks report; they never rearrange.

## Incremental changes

When an existing machine is modified:

- existing positions, rotations, routes, tags, terminals, addresses, cable identifiers and
  drawings stay as they are;
- new equipment goes to "not placed yet"; if it can't fit, `plate-full` says so;
- removing equipment removes its layout item and nothing else moves;
- replacing a product keeps the device's position; the preview lists a changed outline or
  mounting and any new overlap, clearance or mounting finding (`layout` notes);
- a person resolves placement problems explicitly (adding a rail, moving the new equipment,
  enlarging the layout), or with the explicit `place_unplaced`.

The engineering change report lists *place* lines (mount on a plate, cut out the door, set on
the machine) and *route* / *re-route* lines with the cable's length.

## Interfaces

- **App:** layout pages show the side panel with the layout's kind and location, its checks,
  cable lengths, the not-placed list (with where each belongs) and *Place not-placed
  equipment…*. A selected device has *Show on layout*; a selected layout device has *Show in
  schematic* (cross-probing).
- **CLI:** `ecad layout <dir> [--json]` (exit 1 with a blocking finding); edits through
  `ecad run <dir> <operation> key=value …` (dry run, or `--apply` within the automation scope;
  `place_unplaced` is never applied by automation).
- **MCP:** queries `layout_status`, `layout_items`, `cable_lengths`; every edit as a
  `prepare_…` proposal approved in the app.

## Persistence

Projects using door or machine layouts, layout locations, margins, turned items, mechanical or
location items, cable routes or product cut-outs are saved as format 8 (`cable-routes.json`,
the other fields in the page and product files); the previous files are kept in
`.ecad/backup-before-format-8`. Other projects keep their format. A format 8 file in an older
folder is refused, not ignored.

## Not in M15

General CAD tools and geometry editors, DXF/SVG import of manufacturer geometry (since provided by C1 and C2), 3D,
automatic engineering design and general-purpose layout optimisation.
