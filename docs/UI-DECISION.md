# M1b: choosing the editor's UI technology

**Decision (25 Nov 2026, owner): egui.** The canvas is where users spend their time, and egui
draws it in the same process as the model with nothing to serialise or send, so it stays fluid
on dense pages without extra engineering. Accepted cost: forms and tables (properties, parts,
reports) are plainer and take more work than HTML would. The Tauri shell was removed after
the decision; the comparison below is kept as the record of why.

---

Both shells are thin layers over the same `ecad_editor::Session`: they forward input and paint
the `Frame` they get back. Tools, snapping, hit-testing, undo, pan/zoom and saving are shared
code, so the two behave identically. The choice is only about the window around the editor.

![The same editing session in both shells](images/m1b-egui-vs-tauri.png)

*Same scripted session in each: place -K2 and -S2, wire them (W4), drag -K1 (its wires reroute
live), switch to the Wire tool.*

## Try it

```sh
cargo run -p ecad-app -- ~/ElectricStudio/Sample
```

Without a folder argument it opens `~/ElectricStudio/Sample`, creating the sample project there
if needed.

| Action | Input |
| --- | --- |
| Select, move | Click, drag (snaps to the 4 mm grid) |
| Rotate, delete | R, Delete |
| Place a symbol | Toolbar symbol button, then click |
| Draw a wire | W (or Wire), click a connection point, then another |
| Undo, redo, save | Ctrl+Z, Ctrl+Y (or Ctrl+Shift+Z), Ctrl+S |
| New, open project | Ctrl+N, Ctrl+O (or the File menu); asks before discarding changes |
| Pages | Left panel: click to show, Add, Delete, ▲ ▼ to reorder; PageUp / PageDown |
| Apply page details | Edit the page number or title lines in the left panel, then click Apply page details (or press Enter). One Undo reverses the edit; Save writes it to disk. |
| Schematic quick commands | In Select mode, right-click a symbol or wire for its own commands and Edit properties. |
| Contacts of a coil | Select the coil, "Add normally open/closed contact" in the right panel, then click on any page; click a listed contact to jump to it |
| Move a contact to a coil | Select the contact, type the coil's tag in "Belongs to device" |
| Potentials | Select a wire: its potential is highlighted on the page and named in the right panel |
| Same potential or interruption point on another page | Select it, "Add another point", click on any page |
| Parts catalogue | Toolbar "Parts": edit in place, ✕ to remove, add a row, Import CSV (`,` or `;`) |
| Parts of a device | Select it: "Add part…" in the right panel, quantity, ✕ to remove |
| Terminals | Toolbar "Terminal" starts a strip at 1; select a terminal: "Add terminal" (next number, any page), edit its number, links to the strip's other terminals |
| Reports | File → Export reports… (wire list, BOM, terminal diagram, devices without parts) |
| Pan, zoom, fit | Middle-drag, wheel, F |
| Edit tag, description, wire number | Select, edit in the right panel; applied when the field loses focus (Enter, Tab or a click) |

## Comparison

| | egui | Tauri |
| --- | --- | --- |
| How it draws | In-process, every frame from the Rust data | Page sent to a web view as JSON, drawn on a canvas |
| Data per page change | None (same process) | ~10 KB for the sample page; a dense page will be hundreds of KB per drag step, so it will need incremental or binary updates |
| Panels, forms, tables (properties, parts, reports) | Workable, plainer look, all in Rust | HTML/CSS: richer and faster to style; fits the HTML prototypes already made for HMI Studio |
| Code in a second language | None | HTML/CSS/JS (or TypeScript/React later) |
| Linux runtime needs | OpenGL | WebKitGTK (on Ubuntu desktop by default) |
| Windows runtime needs | OpenGL | WebView2 (built into Windows 10/11) |
| Same stack as HMI Studio | No | Yes (Tauri 2) |
| Cold build on CI | Smaller | Larger (WebKitGTK headers, more crates) |

## Recommendation made before the decision

**Tauri**, with one condition. Most of the product's remaining screens are forms and tables:
properties, parts catalogue, reports, terminal plans, project structure. HTML does those
better and faster, and it matches HMI Studio's stack and the HTML prototypes you already
like. The cost is the canvas data path: before large pages, the page must move to the web view
incrementally (only what changed) or in a binary form. That's planned work for M1c.

Choose **egui** instead if you'd rather keep the whole product in Rust and value the canvas
being in-process over richer panels.

Both shells looked and behaved the same on the sample page. Asked which would be more fluid,
the answer was egui (no per-change transfer; WebKitGTK on Linux is also slower than WebView2),
and egui was chosen.

## Equipment planning, first desktop slice

**Equipment** shows the existing M11 requirements as a grid, including linked devices and
how many are on a layout. Enter the type, description and quantity, and optionally choose
a section. Unassigned rows use `=EQUIPMENT`; the app creates that section when needed.
The advanced requirements editor is still available from the grid.

Use **Add machine layout** in Pages, then choose **+ Motor**, **+ Sensor** or **+ Actuator**
and click inside the outline. The device, its equipment row and its placement are one undo
step. To work list-first instead, choose **Place** on an existing row and click the layout.
A linked unplaced device is reused; where there are several, choose the exact device under
**Not placed yet**. When the planned quantity is reached, placement cannot add duplicates.
Removing a placement keeps the row and its device link. The app does not infer a product,
terminals, ratings or circuit connections. A dedicated motor-ratings editor is outside this slice.

## Cabinet, junction-box and cable-path planning

On a machine layout, **+ Cabinet** and **+ Junction box** add typed installation locations
and place their blocks in one undo step. **Place existing location** uses a location already
in Structure instead of making another. These enclosure blocks identify places, not
electrical devices or parts; adding one does not add a BOM item or an equipment row.

**Plan cable path**: click a start block, any optional corners in blank space, then a different
destination block. Esc cancels an unfinished path. A motor can go straight to the cabinet;
a sensor can go to a junction box with a separate path from the box to the cabinet. A path
follows its blocks when they move; its manually placed corners stay fixed. Remove an
individual path through **Planned paths**. Removing a block removes its attached planned
paths in the same undo step without deleting its location or linked equipment.

Dashed planned paths have no cable tag, core assignment, wire or electrical length, and never
change the netlist or cable reports. They require project format 11. Projects without planned
paths are not upgraded solely by opening them or adding enclosure blocks. When a project
first saves paths, the existing transactional format-upgrade mechanism keeps the old files
in `.ecad/backup-before-format-11`.

## Machine workspace

**Machine** opens the planning workspace directly from the toolbar (creating a layout if
there isn't one). **Open machine workspace** switches a particular layout out of its paper view
into the zoomable planning canvas using the same stable item identities and routes. The permitted area grows as
new blocks are placed beyond the original upper or right edge, so the sheet size does not
limit the plan. **Back to sheets** returns to the drawing view. Use the minimap to pan, **Fit**
to find the whole plan, or expand a functional zone in the navigator and click a device to
focus it. A functional section can collapse on the canvas to one overview block. Internal paths
are hidden in the overview and cross-zone paths lead to that summary until expanded. This
projection changes no device, path or connection record.

The workspace shows existing schematic symbols when available and uses neutral planning glyphs
for motors, sensors, actuators, cabinets and junction boxes otherwise. Select a block to choose a different library symbol. This changes only
the workspace drawing and never adds or modifies schematic terminals. Click a dashed path, or
its entry under **Planned paths**, to set its cable type, core count, conductor area and shield
status. Any value can be left unknown. These details belong to the individual planned segment,
not the electrical cable schedule. Save, undo and redo keep the same path and block identities.

Projects use format 12 only when saving symbol overrides or planned cable details, with the
usual recoverable pre-upgrade backup. Pan and zoom to a section, then choose
**Export visible area PDF** to print just that workspace view. The generated plan PDF is
separate from schematic and physical layout sheet exports.

## Real wiring and the enclosure terminal diagram

In **Machine → Terminals & wiring**, select a cabinet or junction box to add a terminal
strip. An explicitly added feed-through joins only its two sides; separate terminal
groups are not bridged automatically. Use **Wire from here** and **Wire to here** to
connect actual terminals, then choose a real cable and core if needed. These are canonical
wires shared with schematic representations and reports. Dashed planning paths alone
create no electrical connectivity.

Select **Terminal diagram** for a graphical view of the enclosure. Each physical terminal
group is drawn once with its sides and wire destinations. Blue stubs mean a wire is
actually connected; an open circle means no wire on that side. Amber links show only
explicit internal bridges. Inter-terminal jumpers are listed beneath their strip. Click a
side to inspect all of its connections, prepare a wire, or stage a label change. Changing
a label preserves the terminal IDs and wire endpoints. The diagram is electrical, not
a physical-scale rendering of the enclosure, and adds no project format.

### Field devices in the Machine workspace

**+ Field device…** groups the first batch of planning types by function: motors
and motion, detection, actuators, operator stations, and field wiring. Each
uses an overview pictogram, not a standardized schematic symbol or a product
footprint. Existing manual symbol selections take precedence. Placement and
the **Equipment list** share a requirement and a linked device; a placed
passive junction box remains a location and is listed without inventing a
second device or requirement.

Selecting a device in **Terminals & wiring** shows its real pins and
connections. Where available, **Start with …** offers editable *functional*
labels before adding pins. Pin numbers, ratings, internal contacts, and
mating links are never inferred; use the actual manufacturer's drawings to
enter them. Blank/manual setup supports custom connectors, operator boxes,
distribution boxes, and other variants. A listed emergency stop is a
planning device, not a validated safety function.

Use **Cables** to give a real cable its type, core count, common conductor
size and shield flag. Connect a named/numbered core between two specific
pins or feed-through sides; it uses the cable size by default, with an
optional per-wire override. Changing the cable default never rewrites
existing assignments. Projects that save a physical cable's common size
use format 13 and retain the previous project files in an upgrade backup. Planning path metadata is independent and does not create a cable
or wiring. The terminal diagram shows only real connections.

The second batch adds **Process instruments**, **Machine safety**, and
**Auxiliary equipment** to the same picker. RTD, load cell, weighing
transmitter, and light curtain offer alternate editable label sets. Each
preset describes only a planning block: no electrical ratings or wiring
are implied, and the safety entries do not approve a safety function or
declare a product compatible. The preset name is excluded from product
compatibility inputs. Batch-two presets need no new file format.

Right-click a Machine component, cabinet, or junction box and choose **Edit
name, tag and size…**. Name changes update the underlying device or enclosure;
if several units share a row, their individual names do not overwrite that
shared equipment name. Tag changes keep their existing impact review. A custom
outline changes the drawing, hit target and route endpoints without changing
catalogue dimensions or electrical connections. Turning the override off
restores the automatic outline. Saving a custom outline uses format 14 and
keeps the previous files in an upgrade backup.

Right-click a motor in Machine or on a schematic and choose **Motor ratings…**.
The Equipment list links to the same editor for each placed or linked motor.
Enter power in kW and as many paired nameplate rows as needed (V, A, Star/Delta
or unspecified, optional cos φ, Hz and rpm). Choose the whole operating row,
or leave it unselected. The choice is separate from the nameplate and does
not change terminal bridges, wiring, catalogue verification, or the shared
requirement row. Editing these values does not establish that a rating is
suitable for the actual installation. The nameplate is stored on the device
and first saving it uses project format 15 with a recoverable backup.

To create a wire without opening the inspector first, right-click one block
and choose **Connect from here…**, then pick its pin. Right-click the destination
and choose **Connect to here…**. Select the destination pin or exact side of a
feed-through, optionally choose a real cable and its core, then connect.
The menus use the same pin identities, cable-core checks, and undoable
wire records as **Terminals & wiring**. **Cancel connection** clears the
armed source. Components with no pins need pins or a terminal strip first.
This shortcut does not add a new file format or turn a planned path into a wire.

The Machine workspace now opens in **Detailed wiring**. **+ Library motor…**
places an IEC motor symbol and the independent pins defined in that symbol.
It does not select a manufacturer's part or assume an actual motor's ratings.
Enter ratings from the motor's context menu and use **Connect from here…** /
**Connect to here…** to connect each pin. The canvas draws individual real
conductors to the actual labelled pin positions. Terminal bridge lines refer
only to explicit bridges; crossings of blue lines do not form junctions.
The planning overview is still available and collapsed zones still use their
overview links. Displayed paths are automatic; they don't change the stored
electrical connectivity and aren't fabrication cable-length measurements.
