# C0 native CAD geometry model: review evidence

Status: **formally accepted on 2 Dec 2026; PR #64 merged at `e09c01c` after independent review,
owner approval and all six hosted checks on corrective head `2f91fbb`.** See section 9.

- C1 is authorized, not started; C2 and AI1 are not started.
- Production gates [#39](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/39),
  [#51](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/51) and
  [#61](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/61) remain open.
- C0 does not make the product production-ready.

Branch: `c0-native-cad-geometry`, from main `17917b8` (M16 accepted, merge `1db179a`). The user
and developer guide is [NATIVE-CAD.md](NATIVE-CAD.md).

## 1. Reuse-first audit

The audit covered Electric Studio's geometry (`ecad_model::geometry`, the symbols' `Graphic`,
panels, underlays), the `ecad-view` adapter and its exports, and CADCraft at the pinned revision
`0d4b100209990e485891d85c70ff465c8e709156`. The CADCraft crates read were `cadcraft-doc`
(entities, tables, blocks, dimensions, hatches, images, rasters, the linetype library),
`cadcraft-render` (display list, dimension and hatch drawing), and `cadcraft-io` (DXF, DWG, PDF,
SVG export, raster decoding).

### Capability matrix

| Capability | CADCraft at the pin | C0 |
|---|---|---|
| Canonical geometry, validation, limits, identities | Entities are drawing data, and CADCraft treats the drawing as the source of truth (D30) | **New**: `ecad_model::cad`, owned by the model, with no CADCraft dependency |
| Line, polyline, arc, circle | `Line`, `LwPolyline`, `Arc`, `Circle` | **Reused** for rendering and export. Model types are new. Rectangles map to closed `LwPolyline`; dashed lines are a line style |
| Text | `Text` with alignment and rotation; stroke font | **Reused** |
| Hatch | `Hatch`: `SOLID`, user pattern lines, the hatch filler | **Reused**. The model stores solid or parallel-line fills |
| Images | `Image` entity, `Rasters`, `cadcraft_io::raster::decode` (hardened, size-checked) | **Reused**. Pixels live in the M9 object store (reused); the model checks the PNG header |
| Layers | Layer table: colour, linetype, lineweight, on and locked | **Reused**. Model layers, inheritance and order are new |
| Linetypes | `standard_linetypes_for` (metric-scaled DASHED, DOT, DASHDOT) | **Reused**, at a schematic scale |
| Blocks and attributes | `Block`, `Insert`, `AttDef`/`Attrib`, nested inserts | **Reused**. Model blocks with cycle, depth and expansion limits are new |
| Dimensions | `Dimension` entity; arrows, extension lines and text via `dim_draw` | **Reused** for drawing. Measurement and label are **new** in the model, so the value is deterministic and passed to CADCraft as the text |
| Transformations | `EntityKind::transform`, insert transforms | **Reused** for inserts. A small model `Transform` (rotate, uniform scale, move) is **new**, because the model can't depend on CADCraft |
| Bounding boxes | `extents` on drawings | **New** in the model (blocks expanded, arcs exact) for queries and limits |
| Screen and PNG rendering | `cadcraft_render`, `cadcraft_io::png` | **Reused**. The egui canvas draws images as frames |
| PDF | `cadcraft_io::pdf` (krilla) | **Reused**. CADCraft's PDF writer skips raster images: the adapter draws the frame and reports it |
| DXF, DWG | `cadcraft_io::write_dxf`, DWG writer | **Reused**. Images reference `images/<sha256>.png`, written beside them |
| SVG export | `cadcraft_io::svg::export_list` (craft-svg) | **Reused**. The adapter sets the physical size and embeds images; CADCraft's SVG writer skips them |
| SVG/DXF import | `svg_read`, DXF readers | Not used: secure import is C2 |
| Snapping, grips, editing engine | CADCraft engine | Not used: C1, and D30 excludes the engine |

No CADCraft upgrade or fork was needed. Nothing CADCraft already does was duplicated: the model
re-implements only what the model must own without a rendering dependency (D30).

### SVG library selection (D35)

The criteria are maintenance, licence, the geometry supported, numerical correctness, and
resource limits.

**Selected: CADCraft's own SVG exporter** (`cadcraft_io::svg::export_list`, writing through
`craft-svg` from craft-libs).

- **Licence and maintenance.** It is MIT OR Apache-2.0, maintained with CADCraft, and already in
  the pinned dependency graph. It adds no new crate.
- **Geometry.** It writes CADCraft's display list, the same one that drives the screen, PNG and
  PDF. Lines, arcs, text, hatches, dimensions and blocks therefore come out with the same
  geometry everywhere.
- **Numerical correctness.** It writes at least 6 decimals. The tests read coordinates back to
  1e-6 mm, and a byte-for-byte golden file guards it.
- **Limits.** Output is bounded by the display list. Images are embedded only from the object
  store and are size-limited.
- **Security.** It writes no scripts, external references or links.

**What the adapter adds:**

- the physical size (`width="420mm"`);
- the `viewBox` fixed to the sheet;
- embedded PNG images.

**Alternatives considered:**

- *A second SVG writer crate.* It would duplicate the display-list conversion and diverge from
  the other outputs.
- *A hand-written writer.* It would duplicate CADCraft.
- *An SVG parser or renderer.* That is the import side (paths, external resources), which is C2
  under D35's import rules. CADCraft's `svg_read` is to be evaluated there.

## 2. Architecture and persistence decisions

- **Ownership (D11, D30, D37).** `ecad-model` owns geometry and semantics, `ecad-editor` the
  operations, and `ecad-view` the CADCraft mapping. `ecad-model` gained no dependency.
- **Connectivity independence.** CAD commands touch only `cad` and `annotations`. Pages with
  annotations can't be removed silently.
- **One command path.** CAD changes use eight commands, each with an exact inverse. There are no
  CAD-specific transactions or storage: the ordinary undo history, change sets, lifecycle gate,
  journal and manifest apply.
- **Format 10** (owner decision D-C0-1).
  - The roadmap listed C0 as "No (additive)". However, page files don't refuse unknown fields, so
    a format 9 reader would load a page with annotations and **drop them silently** on its next
    save. That is the data loss the instructions ask to prevent.
  - C0 therefore follows the established additive pattern. Format 10 is written only when a
    project has a CAD layer, block or annotation; every other project keeps its format and bytes.
  - Earlier formats still open. A format 9 folder with CAD data is refused.
  - The previous files are backed up to `.ecad/backup-before-format-10`.
- **Hashes and baselines.** Annotations and CAD tables are part of the serialized project, so
  they are in the content hash. Images join the object closure, so they are hashed, archived,
  baselined and protected from removal. A missing image blocks release, through M9's
  missing-object rule.

## 3. Requirements traceability

| Requirement | Test |
|---|---|
| C0A geometry: validation, serialization, identities, bounds, transforms, limits | `ecad_model::cad::tests`: `every_entity_is_validated_stored_and_undone_exactly`, `invalid_geometry_and_excessive_resources_are_refused`, `transforms_and_dimensions_are_exact` |
| C0B layers: identity, names, visibility, lock, colour, style, weight, order, inheritance | `layers_inherit_lock_and_order_deterministically`; `ecad-view` `every_entity_maps_onto_its_layer_with_attributes_and_blocks`; acceptance `mcp_proposes_cad_edits_and_a_person_applies_them` (panel toggle, undo) |
| C0C blocks: attributes, deterministic resolution, missing references, cycles, depth, expansion | `blocks_resolve_deterministically_and_refuse_cycles_depth_and_expansion`; `ecad-view` `moved_turned_and_scaled_blocks_render_where_the_model_puts_them`; cumulative step 4 |
| C0D dimensions: references, units, determinism | `transforms_and_dimensions_are_exact`; `every_entity_maps…` (text `80`, `R8`); DXF/DWG round trip |
| C0E integration: commands, undo/redo, persistence, lifecycle, impact, registry, CLI, MCP, desktop | cumulative `native_cad_geometry_on_the_installed_conveyor_changes_nothing_electrical`; `native_cad.rs`; CLI `native_cad_exports_svg_and_reports_lossy_conversions` |
| C0F rendering and export: physical size, transforms, layers, text, blocks, attributes, hatches, images, lossy reports | `crates/ecad-view/tests/cad.rs` (5 tests); golden `native_cad_annotations` (DXF, PNG, SVG) |
| C0G compatibility, determinism, atomic persistence, archive, baselines | `ecad_project::tests::native_cad_needs_format_10_saves_atomically_and_reloads_identically`; cumulative steps 1, 7; every earlier format and golden test unchanged |

The acceptance requirements in the milestone brief map to the tests as follows.

| # | Acceptance | Evidence |
|---|---|---|
| 1 | Every entity survives save and reopen | Format 10 test (byte-identical resave); cumulative step 7 (archive, restore, release baseline) |
| 2 | Exports keep physical dimensions and transformations | `ecad-view` tests: DXF/DWG corners exact; SVG at 1e-6 mm; PDF 80 mm line at y 140 mm; turned and scaled insert and image matrix |
| 3 | Blocks, attributes, layers and dimensions are deterministic | Model tests; golden files; repeated output is equal |
| 4 | Geometry operations are atomic and undoable | One batch per operation; byte-exact undo and redo in the app (cumulative step 6); refusals change nothing |
| 5 | Electrical connectivity and identities are unchanged | `geometry_never_touches_connectivity`; cumulative steps 2–3 (logo moved onto a connection point) |
| 6 | Drawings, layouts, documentation and numbering are unchanged unless edited | Cumulative step 2 (every page file equal except `annotations`); step 7 (only the change-report documents are regenerated) |
| 7 | Existing formats still load | All earlier format tests pass; format gating test |
| 8 | Invalid geometry, cycles and excessive resources are refused | Model refusal tests; cumulative step 4; MCP refusals |
| 9 | Golden tests remain valid | All earlier golden files are byte-identical; the new golden file is added |
| 10 | The M16 cumulative retrofit still passes | `lifecycle::modules::…` passes unchanged |
| 11 | No safeguard is weakened | MCP proposal-only; image import is not offered to MCP; release refused while documents are stale (step 7 regenerates first); automation scope unchanged |

## 4. Local results

Implementation environment: Linux, 2 cores, at the PR head before push.

- `cargo fmt --all --check`: clean.
- `cargo clippy --workspace --all-targets --locked -- -D warnings`: clean.
- `cargo test --workspace --locked`: **599 passed, 0 failed, 3 ignored**. That is 583 at M16
  acceptance plus 16 new tests:
  - 6 model;
  - 6 view, including 1 golden;
  - 1 persistence;
  - 1 CLI;
  - 1 acceptance;
  - 1 cumulative.
- `git diff --check`: clean (golden files are marked `-whitespace` in `.gitattributes`: DXF uses CRLF and space-padded group codes, which the check would otherwise flag on every DXF golden, old and new).
- Benchmarks: `ecad-bench suite --size smoke` counts match the baseline, extended with the `cad`
  project rows.

One existing test changed on purpose. `export_writes_what_only_asks_for` asserted that
`--only svg` was an unknown format. SVG is now a supported export, so the test checks an unknown
format (`gif`) and that SVG is written.

## 5. Performance

These are deterministic benchmark results from the release build on the implementation
environment. They are not qualified Legion measurements, and #39 and #51 are unchanged.

| Workload | Smoke: 2 212 annotations, 200 inserts | Full: 55 012 annotations, 5 000 inserts |
|---|---|---|
| open | 5.6 ms | 100–123 ms |
| save | 9.6 ms (warm) | 96–101 ms (warm) |
| content hash | 7.6 ms | 300–370 ms |
| render (display list) | 15 ms, 12 211 primitives | 420–535 ms, 312 930 primitives |
| PDF | 50 ms | 1.25–1.49 s |
| peak memory | 28 MB | 287 MB (render), 353 MB (PDF) |

**Why expansion stays bounded:**

- Blocks are expanded by CADCraft once per definition per page. Inserts reference them; nothing
  is copied per insert.
- Expansion counts are memoized per validation.
- Images are decoded once per page drawing.

## 6. Limitations

- **L1. PDF images.** CADCraft's PDF writer at the pin embeds no raster images. The PDF shows the
  image frame, and `export-report.txt` says so.
- **L2. Canvas images.** The app canvas shows images as frames. PNG, SVG, DXF and DWG carry the
  pixels.
- **L3. No interactive tools.** There are no drawing tools, grips, snapping, alignment or
  interactive dimensioning (C1). Annotations are made through the registry, CLI and MCP
  proposals, and the CAD window only edits layers.
- **L4. Non-associative dimensions.** A dimension's `measures` reference is checked but doesn't
  move with the geometry. This is by design: there is no constraint solver.
- **L5. Line weights per output.** Line weights are written to DXF and DWG. Their appearance in
  screen, PNG, SVG and PDF output follows CADCraft's renderer and is not asserted by the tests.
- **L6. Text as outlines.** Text in SVG and PDF is drawn as outlines, so it can't be searched.
  This was already true of the PDF.
- **L7. Image transforms.** Images are PNG only and don't rotate on their own; inside a turned
  block they do. A rectangle turned off-axis becomes a polyline.
- **L8. Import.** There is no DXF or SVG geometry import (C2).
- **L9. Underlays.** As before, underlays are not part of PDF, DXF or SVG exports.

## 7. Original decisions submitted to the owner (resolved in section 9)

- **D-C0-1. Format 10.** Approve the additive format 10, written only with CAD data, replacing
  the roadmap's "No (additive)" for C0. The reason is that page files would otherwise lose
  annotations silently on older readers.
- **D-C0-2. SVG exporter.** Approve CADCraft's own SVG exporter (craft-svg) plus the adapter's
  physical size and embedded images as the D35 choice for export. Import evaluation stays in C2.
- **D-C0-3. PDF images.** Choose between:
  - accepting frames plus the report as the C0 behaviour, with an upstream CADCraft contribution
    for raster images in PDF (no fork);
  - requiring PDF raster embedding before C0 acceptance.
- **D-C0-4. Default colour.** Pure black `[0, 0, 0]` maps to the drawing's foreground colour, so
  it prints black and shows white on dark screens. Approve, or require literal black.
- **D-C0-5. Operation classes.** CAD edits are ordinary edits: they are eligible for the
  automation scope and offered to MCP as proposals. The image import is an import class, not
  offered to MCP. Approve these classes.


## 8. Independent review corrections (closed)

Review of implementation head `5989db7` found the following issues despite all six original
hosted CI jobs passing. Corrective work is kept on the C0 branch, separate from manufacturer
data PR #65.

- **F01 — block integrity:** depth-aware expansion memoization prevents a shallow cached
  definition bypassing the eight-level limit. Refuse removing a tag still used by direct or
  nested inserts; query bounds use actual visible insert values. Enforce layer/block count
  limits on bulk validation.
- **F02 — dimensions:** refuse non-quarter-turn rotation of projected dimensions instead of
  changing measured length; preserve signed offset on quarter/half turns. Refuse degenerate
  measurements and invalid self, dimension-to-dimension or cross-page references.
- **F03 — export fidelity:** nested hidden images do not leak into SVG or frame fallbacks;
  DXF/DWG retain sidecar assets for hidden references. Copy linetypes into multi-page PDF.
  Reserve electrical symbol block names, including mirrored variants, before naming CAD blocks.
  Isolate annotated PDF pages in separate paper spaces with explicit metric plot windows and
  zero margins: off-sheet geometry cannot appear on another page. Regressions cover both
  block collisions and PDF page isolation, alongside the 1:1 scale test.
- **F04 — resource and object integrity:** reject aggregate page expansion before rendering,
  excessive decoded image pixels and embedded SVG image data; check PNG header/size metadata
  in object integrity checks, and refuse invalid visible raster decoding. These render-time
  limits do not establish qualified worst-case scalability; #39/#51/#61 remain mandatory.
- **F05 — documentation:** maintain the accepted M14 generated-document ownership invariant;
  both drawing onto a generated page and turning an annotated page into a generated document
  are refused. General document overlays require an explicit future policy.

Original independent-review recommendations (subsequently approved in section 9): approve format 10, CADCraft SVG, black
as foreground and existing operation classes. Accept PDF frame/report only for development;
require actual PDF and canvas raster display and explicit handling of stale non-associative
dimensions before production. Track under #61 on owner approval. No merge or milestone
acceptance is implied by these recommendations.

Independent local validation on mircea-gitmachine (Linux): final corrected source passed
`cargo test --workspace --locked` (607 passed, 0 failed, 3 ignored), including CAD export
regressions and the cumulative installed-conveyor CAD lifecycle. Workspace Clippy with
`-D warnings`, formatting and diff checks passed. This local evidence is not controlled hardware benchmarking, Windows interactive acceptance
or hosted CI; hosted evidence is recorded separately below.


## 9. Formal C0 acceptance — 2 Dec 2026

Owner approval: [PR #64 decision record](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/64#issuecomment-7345606008).
- D-C0-1: additive format 10 approved, with migration protection.
- D-C0-2: CADCraft SVG exporter approved, physical dimensions and embedded assets preserved.
- D-C0-3: frame plus export report approved for development only; actual PDF raster embedding
  (prefer upstream CADCraft, no permanent fork), canvas image fidelity and explicit stale
  non-associative dimension handling mandatory before production.
- D-C0-4: black as contrasting foreground approved.
- D-C0-5: ordinary authorized CAD edits, MCP proposals only, explicit human-controlled image import approved.

F01–F05 closed. 607 workspace tests passed locally, zero failed, three ignored. Strict Clippy,
formatting and diff checks passed. All six hosted jobs passed on exact corrective head
`2f91fbb5f4ce8c52a37bd77d0d8f6ea7f72edba0`
([CI](https://github.com/kandyman991/ELECTRIC_STUDIO/actions/runs/46868974291),
[build](https://github.com/kandyman991/ELECTRIC_STUDIO/actions/runs/46868974149)).
PR #64 merged at `e09c01c2126b8b4650a329efc48d0392083c7048`.
Production release gate [#61](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/61)
updated with the approved conditions; #39 and #51 remain mandatory. No production readiness
or Windows interactive acceptance claimed. C1 authorized; preserve C0 canonical model,
registry and authorization boundaries, stable electrical identities, undo and export fidelity.
Manufacturer data PR #65 remains separate.
