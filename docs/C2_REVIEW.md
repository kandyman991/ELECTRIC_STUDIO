# C2 symbol and component geometry editors: review evidence

Status: **implemented, awaiting independent review.** Not accepted; nothing here authorizes a
later milestone or waives a production gate.

- Branch `c2-geometry-editors`, from main `6efd0f7` (C1 accepted: PR #66 merged at `781e410`;
  D-C1-1/2 approved; the Windows manual checklist deferred to #61).
- PR #65 (manufacturer data) is untouched and separate; MD4 and AI1 are not started.
- Production gates [#39](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/39),
  [#51](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/51),
  [#61](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/61) and
  [#63](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/63) stay open. C2 does not make the
  product production-ready.
- Exact head, local results at that head and the hosted check links are recorded in the PR
  conversation (the head can't name itself).

Guides: [NATIVE-CAD.md](NATIVE-CAD.md) (symbol editor, imports), [LIBRARY.md](LIBRARY.md)
(component geometry as a product asset), [LAYOUTS.md](LAYOUTS.md) (layouts drawing it).

Legend: **Implemented**, **Auto** (an automated test validates it), **Manual** (a person at the
Windows desktop; not done), **Deferred**, **Owner** (needs an owner decision).

## Independent review corrections on PR #67

- **F01 — Import admission:** Place only the contained worker output actually previewed for the selected file and scale. Do not reread or reparse it on placement. Cap the parent file read, and refuse all SVG DTDs. Regression coverage exercises placing without a preview, changed file and scale, and a plain DTD.
- **F02 — Symbol confirmation and reversibility:** Bind consequential confirmation to the full edit and project content. Keep the workspace open until the edit is successfully applied. Reject remaps that overwrite an existing point identity, count stored designations as uses, and expose more impact details in the editor. Regression coverage checks an edited proposal and a changed project invalidate the old confirmation.
- **F03 — Layout rendering:** Keep existing product cut-outs when an asset only supplies front artwork. Draw, dimension and check authored cut-outs using the same product and placement transform. Preserve native arcs rather than replacing them with chords. Regression coverage checks a scaled/rotated arc and catches a drill hole outside the door despite valid old product fields. These are engineering drawing corrections, not production qualification; #61 remains open.
- **F04 — Desktop forms:** Propagate symbol metadata as typed, retain the component depth draft, and clear the confirmation checkbox when the preview changes. The Windows manual checklist remains outstanding.

## 1. Reuse and architecture audit

| Need | Existing before C2 | C2 decision |
|---|---|---|
| Symbol geometry | `SymbolDef.graphics: Vec<Graphic>` (line, dashed line, circle, text), rendered by `ecad_view` | **Kept as the one authoritative symbol geometry.** Five additive variants (arc, polyline, rectangle, filled outline, field) — see D-C2-1. No second symbol geometry model |
| Drawing tools, snapping, grips, typed input, layers, undo | C1 `Editor`/`cad` on `Project` annotations | **Reused unchanged.** A workspace is a scratch `Project` with its own `Editor`; its annotations convert losslessly to and from `Graphic`s (`symbol_edit::{to_shape, from_shape}`) |
| Connection points and their users | names keyed in `Function.terminals/designations`, `Connection.from/to`, stored generated pages | **Name is the identity.** Renames only through an explicit remap; `Project::update_symbol` rewrites every key atomically and returns the exact inverse |
| Commands, transactions, undo | `Command`, `Batch`, `History` | One new command, `Command::UpdateSymbol { symbol, remap }` (inverse: the old definition and the inverted remap). Adding a symbol reuses `AddSymbol` |
| Products, assets, objects, revisions, pins, refresh | M9 `Part.assets`, immutable `objects/<sha256>`, library revisions and three-way refresh | **Reused.** Component geometry is an immutable object attached as the product asset with role `geometry` (D-C2-2). Publishing, taking, pinning and refreshing carry it like a data sheet |
| Layouts | M15 plate, door and machine pages drawing product outlines | **Reused**; the panel renderer draws a device's component geometry, centred and rotated with the placed item; positions are never changed |
| Untrusted file parsing | `ecad_isolation` (D48), `ecad_exchange::worker` supervised exchange, `ecad_view::worker` | **Reused.** The geometry worker is the program itself (`--geometry-worker`), contained by `ecad_isolation::contain_self` before reading input, supervised by `exchange_as` (deadline, reply cap, kill, reap) |
| DXF/SVG reading | CADCraft `cadcraft_io::read` (pinned `0d4b100`) | **Reused through the adapter** (`ecad_view::import`); only `ecad-view` touches CADCraft (AGENTS rule 3). SVG is pre-scanned with `roxmltree` (already in the lock graph) for DTDs, nesting, size and unsafe features |
| Registry, CLI, MCP, authorization | registry classes, generated MCP `prepare_*` proposals | **Reused**: 4 queries, 3 operations (§2). No bypass of validation, states or approval |
| Engineering states, approval invalidation, change reports, archive, recovery | S1, M14 | **Reused unchanged.** Symbol and geometry saves are ordinary engineering edits |

No new crate dependency (`roxmltree` and `sha2` were already resolved in `Cargo.lock`; the lock
change only records edges: `ecad-view` → `ecad-isolation`, `roxmltree`, `sha2`; `ecad-editor` →
`ecad-isolation`). No CADCraft upgrade. **No project format change**: the acceptance scenario
asserts the format is unchanged across all C2 edits.

## 2. Architecture

- `ecad_model::symbol` — new `Graphic` variants; `FIELDS` (`tag`, `description`, `product`).
- `ecad_model::symbol_edit` — lossless `Graphic` ↔ `cad::Shape` mapping; `SymbolDef::check`
  (errors refuse a save, warnings don't); `SymbolDef::with_origin`; `impact()` →
  `SymbolImpact` (graphical-only or consequential; points added, removed, renamed, moved; every
  drawing with displacements, terminal mappings, wire ends and nodes; pages; stored generated
  drawings; safety-related devices; unresolved problems; SHA-256 digest); `Project::update_symbol`.
- `ecad_model::component` — `ComponentGeometry` (schema `ecad.component-geometry/1`):
  footprint view, front view, mounting (kind, DIN-rail axis, holes), door cut-outs, door
  drilling, clearance envelope, depth, allowed rotations, notes; `validate`, `unresolved`,
  canonical bytes; `product_fields()` — the explicit, never-inventing mapping to product fields;
  `Project::product_geometry`, `device_geometry`.
- `ecad_view::import` — DXF/SVG to model shapes with a `Report` (file, SHA-256, size, format,
  units, units known, mm per unit, scale, bounds, layers, supported/unsupported counts, lossy,
  disabled, warnings). `ecad_view::worker` — the contained geometry worker.
  `ecad_view::panel` — layouts draw component geometry.
- `ecad_editor::geometry_import` — the parent side: worker required (refused where containment
  is unavailable; in-process only in the crate's own unit tests), reply re-validated.
- `ecad_editor::workspace` — `Workspace` (symbol: page `Symbol`, layers Graphics, Fields,
  Connection points, locked Origin; component: pages `Footprint` with Body, Mounting, Drilling,
  Clearance and `Front` with Front view, Cut-out, Door drilling), conversions `symbol_of` /
  `component_of` (refusing what a role can't hold, never reinterpreting), `add_point`,
  `set_origin`, `import` (needs known units or a scale; layer mapping; one undo step).
- `ecad_editor::registry::geometry` — queries `symbol_details`, `symbol_impact`,
  `product_geometry`, `preview_geometry_import` (not MCP); operations `duplicate_symbol`
  (Global, like `add_symbol_definition`), `update_symbol` (**Replace**: a person reviews; digest
  confirmation when consequential), `set_product_geometry` (Edit). `add_symbol_definition` now
  uses the same checks (`records::check_new_symbol`) and accepts the new graphics.
- `ecad_editor::session::geometry` — `UiEvent::{OpenSymbolEditor, OpenComponentEditor,
  WorkspaceImport (preview or place), WorkspaceMeta, WorkspaceAddPoint, WorkspaceSetOrigin,
  WorkspacePreview, WorkspaceSave, WorkspaceCancel}`, `Frame.workspace`. While an editor is open
  its scratch editor takes the session's place (every C1 event works on it) and every other
  event is refused; the lifecycle lock still targets the project's editor. Saving runs the
  registry operation on the project, as one undo step, or is refused with the editor kept open.
- `apps/ecad-app/src/geometry.rs` — the Symbols window (edit, duplicate, new; products'
  geometry) and the editor panel (properties and role, connection points, origin, import with
  its report, issues, unresolved items, impact preview with confirmation, save, cancel). The CAD
  window stays open with it for drawing. It only sends events and paints the frame.
- `ecad` CLI — `ecad import-geometry <file> [--scale f] [--json]` (contained worker, read-only);
  every registry entry through `ecad query` / `ecad run`.

## 3. Requirements traceability

| Requirement | Implementation | Evidence | State |
|---|---|---|---|
| C2.1 Create, duplicate, edit symbols with C1 tools and exact coordinates | `Workspace::symbol/from_symbol`; session `OpenSymbolEditor {new, duplicate, edit}`; C1 tools on the scratch editor | acceptance steps 1–3 (C1 rectangle tool with typed coordinates); `session::geometry::tests::a_new_symbol_…`; `registry::geometry::tests::duplicating_…` | Implemented, Auto |
| C2.1 Origin and insertion point | `set_origin` (one undo step), `SymbolDef::with_origin` | acceptance step 3 (points moved by the origin); `workspace::tests::a_black_box_symbol_…` | Implemented, Auto |
| C2.1 Connection points: stable identity, orientation, terminal mappings | point inserts with `NAME` and quarter-turn direction; name = identity; mappings by name in the model | `workspace::tests` (direction, refusal of non-quarter turns); acceptance step 3 (placed relay resolves all six points) | Implemented, Auto |
| C2.1 Fields, labels, text placement | `Graphic::Field` (`{tag}`, `{description}`, `{product}`); the renderer prints them at their place (a symbol with a tag field doesn't place the tag itself) | `symbol_edit::tests::graphics_map_to_shapes_and_back_exactly`; acceptance step 3 | Implemented, Auto (canvas appearance: Manual) |
| C2.1 Functional roles | `SymbolMeta.role` chosen by a person; `check` enforces minimum points per role; never inferred | acceptance step 3 (`Role::Single` kept) | Implemented, Auto (picker: Manual) |
| C2.1 Preview at schematic scale; validation; save, cancel, undo, redo | workspace drawn at 1:1 page mm on the canvas; `WorkspaceInfo.issues/problems`; save/cancel events; workspace and project undo | session tests; acceptance steps 0, 15 | Implemented, Auto (visual: Manual) |
| C2.1 IEC-style and black-box symbols | the full built-in IEC set round-trips through the workspace; a black-box relay is drawn | `every_symbol_of_the_reference_project_round_trips_…`, `every_built_in_symbol_passes_the_editor_checks`; acceptance steps 1–3 | Implemented, Auto |
| C2.1 Existing symbols, rendering and exports preserved | existing variants unchanged; golden files unchanged | golden suite passing, no golden change | Implemented, Auto |
| C2.2 Graphical vs semantic changes | `SymbolImpact.graphical_only/consequential` | acceptance step 9; `registry::geometry::tests::a_graphical_change_…` | Implemented, Auto |
| C2.2 Impact preview: functions, pages, mappings, wires, nodes, displacement, added/removed/incompatible, unresolved, safety, approval invalidation | `impact()`; approval warning from the open package | acceptance steps 10–12 (two drawings, displacements, wire ends, pages); `symbol_edit::tests::moving_…` | Implemented, Auto |
| C2.2 Explicit confirmation; identities preserved; no automatic reassignment | `update_symbol` requires the digest; renames only via remap; removed used points, ambiguous/colliding renames, role or bridge changes of used symbols refused | acceptance steps 10–13; `symbol_edit::tests::ambiguous_colliding_and_semantic_changes_are_refused`; MCP test (unconfirmed proposal refused) | Implemented, Auto |
| C2.2 Baselines unchanged; atomic; exact undo | one `UpdateSymbol` command with exact inverse | acceptance steps 15, 17 | Implemented, Auto |
| C2.3 Footprint, front view, mounting reference, DIN rail, screw drilling, cut-outs, door drilling, dimensions, clearance envelope, origin and orientation (mm) | `ComponentGeometry`; component workspace roles; allowed rotations | `component::tests`; `workspace::tests::component_geometry_keeps_its_roles_apart_…`; acceptance steps 4–5 | Implemented, Auto |
| C2.3 Equipment, clearance, mounting and schematic geometry kept distinct | separate fields and layers; a wrong shape on a role layer is refused | same tests | Implemented, Auto |
| C2.3 Manufacturer identity, order number, revisions preserved; versioned/pinned; no silent project update | geometry is a product asset; product fields change only with `fields: yes`; library revisions and pins as M9 | acceptance step 5 (identity, number); `product_geometry_is_an_asset_and_fields_change_only_when_asked` | Implemented, Auto (library publish of a geometry asset: code path shared with other assets, not separately exercised) |
| C2.3 Installed equipment not moved; plate/door/machine layouts use it | panel renderer; placements untouched; outline changes reported ("keeps its position") | acceptance steps 5, 8, 14 | Implemented, Auto (drawing appearance: Manual) |
| C2.3 Never invent dimensions, drilling, clearances | `unresolved()`; `product_fields()` maps only what is drawn | `nothing_missing_is_invented_…`; acceptance steps 4 (E-stop clearance unresolved) | Implemented, Auto |
| C2.4 DXF mappings (entities, layers, blocks, units, transforms) | `ecad_view::import` (§6) | `import::tests`; acceptance steps 4–5 | Implemented, Auto |
| C2.4 Preview (digest, units, scale, origin, bounds, counts, losses, warnings); adapt before commit | `WorkspaceImport {preview}`; `Report`; placement into the scratch workspace only; saved later | acceptance steps 4–5 | Implemented, Auto |
| C2.4 Worker, limits, bounded nesting/expansion, no file or network access, external references, malformed files | contained worker; limits in `import`; xrefs disabled and reported | `geometry_worker.rs` (Landlock + seccomp on Linux), acceptance step 20 | Implemented, Auto (Windows containment: CI Windows build only; Manual) |
| C2.4 No silent approximation of manufacturing geometry | non-circular ellipses, splines, non-uniform inserts, curved hatch boundaries left out and counted; bulges become exact arcs, reported | `import::tests`; acceptance step 4 (Spline, Ellipse) | Implemented, Auto |
| C2.5 SVG: units/viewBox, nested transforms, paths/shapes, text, gradients/styling, scripts/handlers, external images, `file:`, XXE/entities, nesting, complexity; px never mm | `prescan_svg` + CADCraft reader | `import::tests`; acceptance steps 6–7; CLI test | Implemented, Auto |
| C2.5 Import never alters installed products or connectivity | imports land in a scratch workspace; save goes through the registry | acceptance step 14 | Implemented, Auto |
| C2.6 Desktop, registry, CLI, MCP proposal-only; one implementation; imports human-controlled | §2 | `assistants_propose_symbol_and_geometry_changes_only`; `classes_and_assistant_exposure_are_as_designed`; CLI test | Implemented, Auto |
| C2.6 Numbering, states, baselines/packages, approval invalidation, change reports, archive/recovery, documentation, layouts, connectivity | existing paths | acceptance steps 14–18 | Implemented, Auto |

### Cumulative acceptance mapping

`tests/acceptance/tests/lifecycle/geometry.rs::symbol_and_component_geometry_on_the_installed_conveyor`
runs on the installed M13/M14/M15 retrofit conveyor through `Session`, inside a modification
package, with imports in the contained acceptance worker (`src/bin/geometry-worker.rs`).

| # | Criterion | Step |
|---|---|---|
| 1 | Safety relay black-box symbol | 1–3 |
| 2 | Its connection points, fields and role | 1–3 |
| 3 | Saved and reused | 3 (placed, six points resolved; placement taken back) |
| 4 | Motor protector footprint, mounting, front, drilling, clearance | 4–5 (protector), E-stop front |
| 5 | DXF import and adaptation | 4–5 |
| 6 | SVG import and adaptation | 6 |
| 7 | Malicious SVG disabled and reported | 7 |
| 8 | Gradient and text-on-path lossy | 7 |
| 9 | Authored geometry in cabinet and door layouts | 8 |
| 10 | Graphical-only edit of a used symbol, connectivity unchanged | 9 |
| 11 | Impact preview for moving a used point | 10–12 |
| 12 | Nothing changes before confirmation | 10 (and wrong digest refused) |
| 13 | Confirmed change keeps mappings and identities | 12 |
| 14 | Incompatible or ambiguous remap refused | 13 |
| 15 | Placements and installed equipment preserved | 5, 8, 14 |
| 16 | Byte-exact undo/redo | 15 |
| 17 | Save, reopen, archive, recovery equivalence | 16 |
| 18 | Released baselines unchanged | 17 |
| 19 | Approval invalidation and release restriction | 18 |
| 20 | C0/C1 behaviour intact | drawing with C1 tools; C0/C1 suites unchanged and passing; C0 annotations untouched (step 14) |
| 21 | Bounded failures for malformed and oversized imports | 20 |
| 22 | Outside a package: refused, work kept, nothing changed | 0 |

Plus `assistants_propose_symbol_and_geometry_changes_only` (MCP) and
`crates/ecad-cli/tests/geometry_worker.rs` (real binary, containment, crash, deadline).

## 4. Geometry ownership and compatibility decisions

- **Symbol geometry** is owned by `SymbolDef.graphics` (model). The workspace's annotations are a
  transient editing view, never stored. Conversion is exact both ways; anything a symbol can't
  hold (images, dimensions, turned or aligned text, patterned hatches, dashed curves, inserts
  other than connection points) is refused at save, never dropped.
- **Component geometry** is owned by the product (an immutable asset object), not by layouts or
  symbols. Layouts read it; schematic symbols never do.
- **Compatibility.** A project using none of the new graphics writes byte-identical symbol
  files. A symbol using them is refused by an older reader with an unknown-variant error rather
  than silently losing geometry (serde's externally tagged enum, no `#[serde(other)]`), so no
  format number changes (D-C2-1). An unknown asset role is kept by older readers (`role` is a
  string), so geometry assets survive an older round trip (D-C2-2).

## 5. DXF/SVG support and lossiness matrix

| Source | Result | Reported as |
|---|---|---|
| DXF line, circle, arc, ellipse with ratio 1 | exact | supported |
| DXF lightweight polyline; bulges | polyline; bulges as exact arcs | supported; lossy note (segmentation, geometry exact) |
| DXF polyline widths | centre line | lossy |
| DXF 3D polyline | when planar | supported / unsupported |
| DXF text | text (alignment, width factor, oblique dropped) | lossy |
| DXF MText | plain text | lossy |
| DXF solid hatch; pattern hatch | solid; parallel-line fill | supported; lossy |
| DXF hatch islands, gradients | outer boundary only / no gradient | lossy |
| DXF hatch with curved boundary | left out | unsupported |
| DXF insert: uniform scale, rotation, mirror | expanded exactly (depth ≤ 8, ≤ 500 000 visits) | supported |
| DXF insert: non-uniform scale, arrays, missing block | left out | unsupported / warning |
| DXF block loop, too deep | file refused | error |
| DXF xref | not resolved, no file read | disabled |
| DXF image | not loaded | disabled |
| DXF non-circular ellipse, spline, others | left out, counted by type | unsupported |
| DXF units `$INSUNITS` | mm, cm, m, in, ft …; unitless → units unknown, scale required | units |
| DXF tilted extrusion | skipped | warning |
| DWG | refused (convert to DXF) | error |
| SVG rect, circle, ellipse (circular), line, polyline, polygon, path | CADCraft reader | supported |
| SVG nested transforms, viewBox | applied | — |
| SVG units mm/cm/in/pt/pc | known; `px` or none → read at 96 px/in, units unknown, scale required | units |
| SVG text, `textPath` | not imported; values listed | lossy |
| SVG gradients, patterns, filters, masks, `style`, `<use>` | not imported | lossy |
| SVG scripts, event handlers, animations | not imported | disabled |
| SVG external images, external and `file:` references | not loaded or fetched | disabled |
| SVG `<!ENTITY>`/DTD | file refused | error |
| SVG nesting > 64, elements > 200 000, file > 16 MB | file refused | error |
| Coordinates beyond ±5 000 mm after scaling; > 50 000 shapes | file refused | error |

## 6. Threat model and security validation

Assets: the user's machine and files, the project's integrity. Attacker: a supplier or
downloaded DXF/SVG.

| Threat | Control | Evidence |
|---|---|---|
| Parser memory corruption or exploit | parsing only in the worker, contained before reading input: Linux resource limits, Landlock (no file system), seccomp allowlist (no network); Windows AppContainer and job object (D48) | `geometry_worker.rs` prints `Linux: resource limits, Landlock, seccomp allowlist` |
| Containment unavailable | import refused; no in-process fallback outside unit tests | `geometry_import.rs` |
| Hang, CPU or memory exhaustion | 60 s deadline, 1 GB / 60 s CPU limits, reply cap 128 MB, kill and reap | CLI and acceptance tests (deadline, crash) |
| Entity expansion, XXE | DTD/entity declarations refused before parsing | `entity-bomb.svg` in unit, CLI and acceptance tests |
| Deep nesting, huge element counts, block recursion | limits in the pre-scan and mapper | unit tests, `block-loop.dxf` |
| Oversized files | refused by size before reading (16 MB) in the parent and the worker | acceptance step 20 |
| Scripts, handlers, external/`file:` resources, xrefs | never executed or fetched; reported as disabled | `malicious.svg` (unit, CLI, acceptance) |
| Malformed reply from a compromised worker | `deny_unknown_fields`, re-validation of every shape, size and coordinate | `geometry_import::check` |
| Silent approximation of manufacturing geometry | unsupported entities left out and counted; lossy conversions listed | §5 |
| Imports changing installed equipment or connectivity | scratch workspace; save through the registry with its gates | acceptance step 14 |
| Assistants importing files | file-reading entries are not MCP tools | MCP test |

## 7. Validation evidence

Local, Linux build container (not the Legion), on the final tree (exact head in the PR):

- `cargo fmt --all --check`: clean.
- `cargo clippy --workspace --all-targets --locked -- -D warnings`: clean.
- `cargo test --workspace --locked --no-fail-fast`: **668 passed, 0 failed, 3 ignored** (C1: 635).
  New: model (symbol editing 7, component 2), view import 7, editor (workspace 5, registry 6,
  session 3), acceptance 2, CLI worker 2.
- `git diff --check`: clean. Golden files unchanged.
- `ecad-bench suite --size smoke` + `compare bench/baseline-smoke.json`: **counts match**.

Performance (indicative; debug test binaries on a cloud container, **not** qualified Legion
measurements): the cumulative acceptance scenario, including seven contained imports, runs in
about 14 s; a contained import of the fixtures takes tens of milliseconds end to end. Symbol
impact is computed only on preview or save, not per frame.

## 8. Owner decisions requested (with recommendations)

- **D-C2-1 Symbol graphics extended without a format change.** Five additive `Graphic`
  variants; an older reader refuses a symbol using them loudly instead of dropping geometry.
  *Recommend approve.* Alternative: a format bump only for projects using them.
- **D-C2-2 Component geometry as a product asset.** Role `geometry`, schema
  `ecad.component-geometry/1`, immutable object; product fields set only on explicit request,
  only where stated. *Recommend approve.*
- **D-C2-3 Changing a used symbol.** `update_symbol` is `Replace` (a person reviews); point
  identity is the name; renames only via explicit remap; a consequential change applies only
  with its impact digest; removing a used point and changing role or bridges of a used symbol
  are refused (draw a new symbol and replace devices instead). *Recommend approve.*
- **D-C2-4 Unknown units.** Unitless DXF and px/unitless SVG need a person's scale before
  placing; `scale` multiplies the units as read (unitless DXF as mm, px at 96 per inch).
  *Recommend approve.*
- **D-C2-5 Geometry worker.** The programs serve `--geometry-worker`; `ecad-view` depends on
  `ecad-isolation` for self-containment; no in-process parse in production. *Recommend approve.*
- **D-C2-6 SVG text.** Not imported (CADCraft's SVG reader skips it); values listed in the
  report for re-entry as native text. *Recommend accept as a limitation*, revisit with a CADCraft
  upgrade.

## 9. Known limitations

- SVG text, `<use>`, gradients, patterns and filters are not imported (reported).
- Non-circular ellipses, splines, non-uniform block scales, arrays and curved hatch boundaries
  are left out (reported); no approximation by design.
- Symbol fields are `tag`, `description` and `product`; role editing in the app covers single,
  main, potential, interruption and terminal (contact and PLC roles keep their kind).
- A library revision of a product with geometry follows the existing M9 publish/take/refresh
  paths; no C2 test publishes one end to end.
- Machine layouts draw the footprint; there is no separate side or 3D view.
- The desktop panels and canvas appearance are unverified by a person (§10).
- No qualified performance measurement (#39/#51).

## 10. Manual Windows acceptance checklist (unverified; owner-deferred pattern of #61)

1. Symbols window: edit, copy (duplicate), new; the editor opens with the CAD window.
2. Draw a symbol with the C1 tools; add fields and connection points; set origin; role picker.
3. Import a DXF and an SVG: read and report, map layers, place; malicious SVG shows disabled
   and lossy items; pixel SVG asks for a scale.
4. Save a new symbol; place it; undo.
5. Edit a used symbol: graphical change saves directly; moving a point shows the impact,
   requires the checkbox, then applies.
6. Component editor: footprint, mounting, drilling, clearance, front, cut-out, door drilling;
   save with and without product fields; plate and door layouts show it at the device.
7. Cancel discards; the project's Save is refused while an editor is open.
8. Windows containment of the geometry worker (AppContainer, job object).

## 11. Remaining production gates

#39 (qualified benchmark), #51 (scalability), #61 (manufacturing readiness, Windows desktop
acceptance including this checklist), #63 — all open and not waived by C2.
