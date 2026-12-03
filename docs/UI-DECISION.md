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
