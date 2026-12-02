# C1 interactive CAD tools: review evidence

Status: **formally accepted 2 Dec 2026**, PR #66 merged at `781e410`, validated head `0b15592`. See §11 for final acceptance and owner-approved Windows manual deferral.

- C2 authorized, not started. AI1 not started. Manufacturer data (PR #65) remains separate; MD4 deferred until C2 acceptance.
- Production gates [#39](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/39),
  [#51](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/51) and
  [#61](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/61) remain open. C1 does not make
  the product production-ready.

Branch `c1-interactive-cad-tools`, from main `c1f9c5f` (C0 accepted, merge `e09c01c`, accepted
implementation `2f91fbb`). User and developer guide: [NATIVE-CAD.md](NATIVE-CAD.md).

Legend used below: **Implemented** (in the code), **Auto** (validated by an automated test),
**Manual** (needs a person at the Windows desktop; not yet done), **Deferred**, **Blocked**,
**Owner** (needs owner approval).

## 1. Reuse and architecture audit

| Need | Existing (before C1) | C1 decision |
|---|---|---|
| Canonical geometry, transforms, validation, limits | `ecad_model::cad` (C0): shapes, `Transform`, `Shape::transformed`, `validate`, bounds, block expansion limits | **Reused** unchanged in semantics. `Transform::apply` now uses an exact sine/cosine for multiples of 90° (no rounding noise on quarter turns); results for other angles are identical |
| Curves, key points, distances, intersections, perpendicular feet, grips, dimension status | none (C0 had bounds only); CADCraft has an editing engine and snapping, excluded by D30 | **New small model functions** in `ecad_model::cad::geometry` (no UI, no CADCraft), shared by the editor, registry, checks and export notes |
| Commands, transactions, undo | `Command::{AddAnnotation, UpdateAnnotation, RemoveAnnotation, PutCadLayer …}`, `Command::Batch`, `History` | **Reused.** Every C1 gesture commits one `Batch` through `Editor::execute` (one undo step, exact inverse). No new command |
| Registry, CLI, MCP proposals, authorisation classes | `registry/cad.rs` (C0): 3 queries, 8 edits, `add_cad_image` (import, not MCP) | **Reused and extended**: 1 query and 6 edits, all ordinary `Class::Edit` (MCP proposals only); the image tool commits through the existing `add_cad_image` import |
| Interaction state, pointer and key handling | `Editor` (tools, drags, hit testing in page mm, `hit_tolerance` from the zoom), `Session` (`UiEvent` → editor, `Frame` with overlays) | **Reused**: a `Tool::Cad` variant, `crate::cad::State` inside the editor, new overlay variants, a few `UiEvent`s. Existing electrical tools are untouched |
| Rendering, canvas, exports | `ecad_view` adapter (C0), egui canvas painting `Primitive`s; images as frames | **Reused**; new `ecad_view::canvas_images` and `image_rgba` (CADCraft's hardened decoder) so the canvas draws raster images |
| Engineering states, approval invalidation, change impact, archive | S1, M14 (unchanged) | **Reused** unchanged: CAD edits are ordinary engineering edits |
| CADCraft | pinned at `0d4b100` | **No upgrade, no fork**, no new CADCraft use beyond the raster decoder already used in C0. Its editing engine is not used (D30) |

No new dependency was added (the app now names `uuid`, already in the workspace). No new
project format: C1 reads and writes format 10 exactly as C0 does.

## 2. Architecture

- `ecad_model::cad::geometry` — model-owned geometry algorithms: `geometry()` (curves, key
  points, click areas; blocks expanded, hidden items left out, cut at a 4 096-element budget per
  annotation), `intersections`, `perpendicular`, `nearest`, `grips`/`with_grip` (stable indices,
  kind preserved, degenerate results refused), `dimension_status` (free, current, stale),
  `follow` and `reconcile`. `Project::stale_dimensions`, `dimension_status`, `dimensions_of`.
- `ecad_editor::cad` — the tools (`CadTool`), settings (`Settings`), the interaction state,
  previews as overlays, typed coordinates, selection, grips, window/crossing, overlap cycling.
  `cad::snap` — a per-revision uniform-grid index of the page's visible annotations and the
  bounded snap query. `cad::edit` — the edits shared by tools and registry (transform with
  followers, grip, copy, align, distribute, remove, reconcile, detach).
- `ecad_editor::session` — `UiEvent::{Tool "cad:…", CadSettings, CadInput, CadSelect,
  Modifiers}`, `KeyName::Enter`, `Frame.images`, `Frame.cad` (tool, prompt, snapped cursor,
  settings, selection properties, stale dimensions), `Session::image_rgba`.
- `ecad_rules` — rule `stale-dimension` (warning in the checks) and a release blocker.
- `ecad_view` — `canvas_images`, `image_rgba`; export notes list stale dimensions.
- `apps/ecad-app` — the CAD window (tool palette, typed coordinates, snaps and settings, layer
  table with active layer, order, colour, style and weight, the selection's properties, align
  and distribute, stale dimensions), overlay painting, raster images on the canvas, status bar
  feedback and keyboard shortcuts. It only sends events and paints the frame (AGENTS rule 6).

Graphics stay independent of connectivity: no C1 code reads or writes devices, terminals,
nodes, wires, PLC data or numbering. A snap to a connection point copies its coordinates only.

## 3. Requirements traceability

| Requirement | Implementation | Evidence | State |
|---|---|---|---|
| C1.1 Lines, polylines, rectangles, circles, arcs, text, hatches, dimensions, block inserts | `CadTool`, `Editor::cad_click`, `tool_shape`, `finish_path` | `cad::tests::every_drawing_tool_previews_without_changing_the_project_and_commits_one_step`; acceptance steps 1, 5, 10 | Implemented, Auto |
| C1.1 Image placement through the controlled import | image tool → registry `add_cad_image` (`Class::Import`, not MCP) | acceptance step 10 (object stored, canvas pixels) | Implemented, Auto |
| C1.1 Previews, coordinate entry, cancellation, completion, validation; nothing committed early | overlays `CadShape{Preview}`; `cad_input` (`x;y`, `@dx;dy`, `@d<a`, values); Escape/Enter | `…previews_without_changing_the_project…`, `escape_cancels_a_gesture_atomically…`; acceptance steps 1, 10 | Implemented, Auto |
| C1.2 Single and multiple selection, window and crossing, highlighting, geometry-aware hit testing | `cad_pointer_down` (Select), `Index::hits`, `Index::window`, `Geometry::hit/touches` | `selection_by_click_shift_window_crossing_and_overlap_cycling`; acceptance step 7 | Implemented, Auto |
| C1.2 Grips (end, mid, centre, corner, edge, radius, offset), drag with preview, identity and kind kept | `geometry::grips/with_grip`, `Drag::Grip`, `edit::grip` | `grips_keep_the_kind_and_refuse_degenerate_results`, `grips_edit_in_place_keep_identity_and_carry_measuring_dimensions`; acceptance step 6 | Implemented, Auto |
| C1.2 Move, copy, delete; overlapping objects; locked and hidden layers | `Drag::Body` (Ctrl copies), move/copy tools, `edit::remove`, overlap cycling; locked/hidden excluded from picking; the model refuses locked edits | `move_copy_rotate_scale…`, `deleting_and_locked_layers_are_refused_at_the_model_boundary`; acceptance step 9 | Implemented, Auto |
| C1.3 Endpoint, midpoint, centre, intersection, perpendicular, connection point, grid (plus quadrant, insertion) | `cad::snap::snap` | `snapping_to_endpoints_intersections_centres_midpoints_perpendiculars_and_the_grid`, `snapping_to_a_connection_point_borrows_its_position_and_connects_nothing`; acceptance steps 2–3 | Implemented, Auto |
| C1.3 Modes and tolerance, indicators, prioritisation, zoom-consistent tolerance | `Settings::snap`, `aperture` in pixels × mm-per-pixel; `Overlay::Snap`; nearest wins, then kind priority, then coordinates | `snapping_is_the_same_on_screen_at_every_zoom`; acceptance step 4 | Implemented, Auto |
| C1.3 Transformed geometry, nested blocks, hidden layers, coincident geometry, degeneracies | `geometry()` places blocks, skips hidden items; coincident candidates collapse to the best kind; degenerate curves skipped | `blocks_expand_without_hidden_items_and_within_the_budget`, `intersections_of_lines_arcs_and_circles` | Implemented, Auto |
| C1.3 Bounded candidate search | per-revision grid index; ≤ 64 annotations, ≤ 48 curves (≤ 1 128 intersection pairs) per query | `snap_work_is_bounded_on_a_large_drawing` (50 000 annotations, 5 000 nested inserts) | Implemented, Auto |
| C1.4 Move, copy, rotate, uniform scale, reference points, numeric entry | move/copy/rotate/scale tools with base points and typed values; `edit::about` | `move_copy_rotate_scale_and_align_give_exact_coordinates_in_one_step_each`; acceptance step 7 | Implemented, Auto |
| C1.4 Alignment (edges, centres), distribution, ortho | `edit::align/distribute`, registry ops, `Settings::ortho` (F8) | same test; acceptance step 7; `align_annotations` via MCP proposal | Implemented, Auto (ortho: unit-level via typed path; Manual on the desktop) |
| C1.4 C0 projected-dimension restriction; unsupported transforms refused; atomic multi-object transforms | `Shape::transformed` (C0) refuses non-quarter turns of projected dimensions, image rotation; mirroring refused; one `Batch` per gesture | acceptance step 7 (45° refused, project unchanged); `deleting_and_locked…` (mirror refused) | Implemented, Auto |
| C1.5 Interactive dimensions with snapping, previews, placement, offsets, label and style controls, editing | dimension tools (H, V, aligned, radius, diameter, angle); `measures` inferred when both points snap to the same annotation; offset grip; precision, height and text override in the panel | `dimension_tools_measure_snap_points_and_stale_ones_are_flagged_and_reconciled`; acceptance step 5, 8 | Implemented, Auto (panel controls: Manual) |
| C1.5 Stale non-associative dimensions never shown silently as current | `dimension_status`; dimensions follow C1/registry edits of their geometry (`follow`); otherwise stale: canvas marker, panel, `stale-dimension` check, release blocker, export notes; `reconcile_dimension`, `detach_dimension` | model test `dimensions_are_current_stale_follow_and_reconcile`; acceptance step 8 and `a_stale_dimension_blocks_release_until_reconciled` | Implemented, Auto; **Owner** D-C1-1, D-C1-2 |
| C1.6 Layers: create, rename, remove, active, visibility, lock, order, colour, style, weight, inherited vs explicit | existing `put_cad_layer`/`remove_cad_layer`; `Settings::layer`; panel shows explicit vs by-layer attributes | acceptance steps 9, 10 (active layer, lock refusal); `native_cad.rs` (visibility toggle undo) | Implemented, Auto (panel: Manual) |
| C1.6 Locking enforced at the authoritative boundary | `Project::apply_cad` refuses add/update/remove on locked layers (C0); tools rely on it | `deleting_and_locked…`, acceptance step 9 | Implemented, Auto |
| C1.7 Toolbar/palette, properties, indicators, layer controls, coordinates, shortcuts, zoom/pan | `apps/ecad-app/src/cad.rs`, `main.rs` | builds with `-D warnings`; Windows checklist §6 | Implemented, **Manual (unverified)** |
| C1.8 Registry, CLI, MCP proposal-only, image import human-only | 7 registry defs, MCP `prepare_*` generated | `native_cad.rs`, `cli.rs::native_cad_exports_svg_and_reports_lossy_conversions` | Implemented, Auto |
| C1.8 States, approval invalidation, change reporting, baselines, recovery, persistence, archive, atomicity, exact undo | existing S1/M14 paths | acceptance steps 0, 12, 13 | Implemented, Auto |
| C1.8 No persistent change from pointer movement or incomplete gestures; one transaction per gesture | previews are overlays; `Batch` per commit | acceptance step 1 (project unchanged while previewing), step 12 (undo count) | Implemented, Auto |
| §4 Canvas raster images | `Frame.images`, `Session::image_rgba`, app textures | acceptance step 10 | Implemented, Auto (pixels decoded); display Manual |
| §4 Stale dimension detection and reconciliation | as C1.5 | as C1.5 | Implemented, Auto |
| §4 CAD resource usage during editing | bounded snap work; index rebuilt per change, not per movement; stale list cached per revision | `snap_work_is_bounded_on_a_large_drawing` | Implemented, Auto (not a qualified benchmark) |
| §4 PDF raster embedding | unchanged: frame plus export report (D-C0-3) | — | **Deferred** to #61 (upstream CADCraft) |
| §4 M14 generated-document ownership | model refuses annotations on generated pages (C0 F05) | acceptance step 11 | Preserved, Auto |

### Acceptance scenario (§5) mapping

`tests/acceptance/tests/lifecycle/cad_tools.rs::interactive_cad_tools_on_the_installed_conveyor`
runs on the installed M13/M14 retrofit conveyor through `Session` with screen pixels:

| # | Criterion | Step |
|---|---|---|
| 1 | Interactive creation | 1, 5, 10 |
| 2 | Exact endpoint and intersection snapping | 2 |
| 3 | Centre, midpoint, perpendicular, grid | 3 |
| 4 | Zoom-consistent snapping | 4 |
| 5 | Grip editing, stable ids | 6 |
| 6 | Selection and multi-object transforms | 7 |
| 7 | Exact coordinates after rotation, scaling, alignment | 7 |
| 8 | Dimension creation and editing | 5, 8 |
| 9 | Locked and hidden layers | 9 |
| 10 | Atomic cancellation, refusal of invalid edits | 7 (45°), 10 |
| 11 | Byte-exact undo/redo | 12 |
| 12 | Save, reopen, archive equivalence | 12 |
| 13 | Engineering states and approval | 0, 13 |
| 14 | Netlist, terminals, tags, wires unchanged | 11, 13 |
| 15 | C0 export fidelity, nested blocks, limits, generated documents | C0 suites unchanged and passing; step 8 (export notes), step 11 (document page) |
| 16 | Bounded behaviour on a large project | `cad::tests::snap_work_is_bounded_on_a_large_drawing` |

## 4. Validation evidence

Local, on the Linux build container (not the Legion), at the PR head (the exact SHA is in the PR
conversation with the hosted results):

- `cargo fmt --all --check`: clean.
- `cargo clippy --workspace --all-targets --locked -- -D warnings`: clean.
- `cargo test --workspace --locked`: **629 passed, 0 failed, 3 ignored** (C0 acceptance: 607).
  New: 7 model geometry tests, 13 editor CAD tool tests, 2 acceptance tests; extended: MCP
  (`native_cad.rs`), CLI (`cli.rs`), rules (`stale-dimension` listed with the tests elsewhere).
- `git diff --check`: clean.
- Golden files: unchanged (no `ECAD_UPDATE_GOLDEN`).
- Benchmarks: `ecad-bench suite --size smoke` + `compare` against `bench/baseline-smoke.json`:
  **counts match** (no baseline change).

Interactive resource figures (debug-profile test binary with optimised dependencies, cloud
container; indicative only, **not** qualified Legion measurements): indexing a page of 50 000
annotations including 5 000 nested logo inserts ≈ 117 ms (once per change); 100 snapped pointer
movements at a far-out zoom ≈ 94 ms (≈ 1 ms each); worst query 64 annotations, 48 curves, 1 128
intersection pairs.

## 5. Decisions

Ordinary implementation decisions taken:

- Typed coordinates use `;` between x and y; a comma is a decimal separator (`7,5`), matching
  how the drawings print numbers.
- Snap choice: nearest candidate; at equal distance (within 1 µm) the kind decides: connection
  point, endpoint, intersection, centre, quadrant, midpoint, insertion, perpendicular; then the
  coordinates. Grid only when no object snap is in the aperture.
- In the Select tool, electrical items (connection points, symbols, wires, boxes) are picked
  before CAD annotations; window and crossing selection pick annotations only. A repeated click
  on the same spot picks the next of overlapping annotations.
- Locked-layer annotations snap but can't be picked; hidden-layer annotations neither.
- Mirroring is refused (the model has uniform scale only), not approximated.
- Copying a dimension whose measured geometry isn't copied makes the copy free.

**Owner decisions (approved 2 Dec 2026; see §11):**

- **D-C1-1. Stale dimensions block release.** Implemented: `stale-dimension` is a *warning* in
  the checks (editing continues) and a *blocker* in the common release gate (all release paths).
  Alternatives: (a) warning only, release allowed with the export notes; (b) error in the checks
  too. **Recommendation:** as implemented — it satisfies "never silently display a stale value as
  current" without stopping work in progress, and fits the #61 condition from D-C0-3.
- **D-C1-2. Dimensions follow edits of what they measure.** Implemented: moves, turns, scales,
  grip edits, alignment and distribution made by C1 tools *and* by the registry's
  `transform_annotations` (C0 operation) carry dimensions that measure the edited geometry when
  they aren't edited themselves; a dimension that can't follow (e.g. a horizontal dimension
  under a 45° turn) stays put and is reported stale. Raw `update_annotation` records don't
  follow. This changes `transform_annotations`' effect from C0 (the dimension previously stayed
  behind). Alternatives: (a) never follow, rely on staleness alone; (b) follow only in the
  interactive tools. **Recommendation:** as implemented — fewer stale dimensions, one
  behaviour across app, CLI and MCP, still one transaction and exact undo.

No new project format, no persistence change, no security boundary change.

## 6. Manual Windows acceptance checklist (unverified; owner-deferred to #61)

Not executed: no Windows desktop session was available. Each item is **unverified** until a
person runs it on Windows with `electric-studio` and the conveyor sample (`ecad new-sample <dir>
cad` for a quick start):

1. CAD window: every tool button activates (status bar shows the prompt); L, P, C, T, D, Enter,
   Esc, Delete, R and M (with an annotation selection), F3, F8 behave as documented.
2. Drawing: line chain, closed polyline, rectangle, circle (typed radius), arc, text, hatch,
   each dimension kind, block insert, image (file picker); previews follow the pointer;
   nothing appears in Undo until the gesture completes.
3. Snapping: the marker shape and label for end, mid, centre, quadrant, intersection,
   perpendicular, connection point; same pixel feel after zooming in and out with the wheel;
   panning with the middle button doesn't disturb a gesture.
4. Selection: hover highlight; click, Shift-click, window (left to right, blue) and crossing
   (right to left, green); repeated click cycles overlapping shapes; grips appear and drag
   with a preview; Ctrl-drag copies.
5. Properties: layer, own colour, line style and weight vs "by layer"; text value and height;
   dimension decimals, height and text override; stale dimension shows Reconcile and Detach.
6. Layers: active radio, rename, colour, style, weight, ▲/▼ order, visibility, lock (a locked
   layer refuses drawing with a message), remove.
7. Raster images draw inside their frames on the canvas, including inside a turned block.
8. Coordinate read-out in the status bar; ORTHO and SNAP OFF indicators.
9. Performance feel on `ecad-bench`'s `cad` project at `full` (50 000 annotations).

## 7. Known limitations

- **L1 — PDF raster images:** still frames plus the export report (D-C0-3); actual embedding
  remains a #61 production task, preferably upstream in CADCraft.
- **L2 — associativity is edit-time:** a dimension records *what* it measures, not which key
  points. It follows edits made through C1 tools and the registry; any other change (a raw
  record, an outside edit) is detected as stale and must be reconciled or detached. Full
  persistent associativity would need a model/format change (not proposed).
- **L3 — reconcile** fits to the nearest key points (radius/diameter: the nearest circle or arc);
  it is explicit and may need a person's check for ambiguous geometry.
- **L4 — no mirror, no non-uniform scale, no arbitrary rotation of images or projected
  dimensions** (refused).
- **L5 — snapping work** is bounded per query; an annotation expanding beyond 4 096 curves and
  points only offers what fits (renders and exports in full). The index is rebuilt after each
  change (≈ 0.1 s at 50 000 annotations in the indicative run).
- **L6 — text extents** are estimated from character count and height (as C0 bounds), so text
  picking and alignment use that box.
- **L7 — desktop UI** is not automatically tested beyond compilation; see §6.
- **L8 — resource figures** above are indicative, not the qualified Legion benchmark (#39) or
  scalability verification (#51).

## 8. Guidance for independent review

- Start at `crates/ecad-editor/src/cad.rs` (state machine), `cad/snap.rs` (bounded query),
  `cad/edit.rs` (transactions and dimension following), then
  `crates/ecad-model/src/cad/geometry.rs`.
- Check that no C1 path mutates the project outside `Editor::execute`/`run` (search for
  `project.apply` in `ecad-editor/src/cad*`: none).
- Check D-C1-2's effect on `transform_annotations` (registry) against the C0 acceptance test,
  which still passes.
- The cumulative scenario is `tests/acceptance/tests/lifecycle/cad_tools.rs`; it drives the
  session with screen pixels at two zoom levels and saves through the S1 commit path.
- Run §6 on Windows before acceptance, or record it as an accepted gap.

## 9. Independent review corrections (PR #66)

Reviewed original head `2fcf4ba` with all six hosted jobs green. Corrections:
- Wide apertures now visit all occupied cells within range instead of an arbitrary prefix;
  moving annotations are excluded before the 64-entry budget. Ranking is anchored to the
  actual nearest distance and the selected candidate retains its own source. A crossing
  between distinct annotations does not invent a unique measured identity.
- Grips and body drags preserve the original pointer-to-handle offset; release coordinates
  are authoritative even if no intermediate movement arrives. Clicking or returning to the
  starting point does not move geometry. Newly locked annotations leave the selection.
- Interactive creation and grip edits reject collapsed lines, and grip edits refuse collapsed
  polyline segments. Repeated registry IDs are refused, and align/distribute require a
  single page. F3 and SNAP OFF now reflect all object modes, not just endpoint mode.

The 64-annotation/48-curve limits bound the geometric work, **not** total pointer latency
or candidate-discovery work. Dense cells, electrical connection candidates and overlapping
large shapes remain data-dependent; the capped geometric search can omit candidates in
dense drawings. A production scalability claim still requires #51 and the qualified Legion
benchmark #39. No project-format change or approval of D-C1-1/D-C1-2 is implied by these fixes.
Windows manual acceptance remains outstanding.
- The desktop M shortcut moves CAD selections (electrical mirror remains unchanged). Image
  textures are evicted when they leave the displayed page; oversized GPU previews are
  downsampled to the renderer's limit without altering the source or exports.
- Dimension follower discovery scans the annotations once instead of once for every
  transformed object. Its stale count follows the actual status after the edit. Rectangle
  corner grips refuse crossing the opposite corner rather than silently remapping the
  definition points of a measuring dimension. This is a conservative interaction decision;
  full persistent feature associativity remains outside C1.

Corrected-source local validation on mircea-gitmachine (Legion, Linux), 2026-12-02:
- `cargo fmt --all --check` and `git diff --check`: passed.
- `cargo clippy --workspace --all-targets --locked -- -D warnings`: passed.
- `cargo test --workspace --locked --no-fail-fast`: 634 passed, 0 failed, 3 ignored
  across 58 suites, including the cumulative installed-conveyor interactive CAD acceptance,
  geometry/transaction regressions and raster preview test.
- Original hosted CI applies to the original head only; corrected-head hosted checks,
  owner decisions and manual Windows acceptance remain pending.

## 10. CI230 dimension association correction

CI230 on `05b595f` failed the same unchanged conveyor acceptance assertion on Ubuntu
and Windows (lifecycle/cad_tools.rs:246): correct coordinates and value, but no rectangle
reference. The previous independent-review correction used a UUID tie-breaker at a shared
endpoint, so the independently generated UUIDs could select the diagonal line rather than
the rectangle. A passing single local run did not exclude that failure.

The corrected snap result preserves the coincident source set for the winning snap kind.
A dimension associates only with one eligible common annotation across its definition
points, and only if the resulting measurement is current. No arbitrary UUID assignment,
no invented association at a cross-object intersection. Truly ambiguous dimensions are
free; no format or model change. The original cumulative acceptance assertion is unchanged.

Added a deterministic regression exercising both UUID orders and coincident rectangles.
The original failing acceptance test passed eight separate repetitions with fresh
project identities on the Legion. Strict workspace Clippy, formatting and whitespace checks
passed. Dense-drawing candidate limits, owner decisions and manual Windows acceptance remain
as documented above.

Final corrected-source workspace validation on the Legion, 2026-12-02:
`cargo test --workspace --locked --no-fail-fast`: 635 passed, 0 failed, 3 ignored
across 58 suites. The cumulative CAD acceptance also passed in this run.
Exact-head hosted CI is required before merge; no acceptance or release gate is waived.


## 11. Formal acceptance — 2 Dec 2026

PR #66 merged at `781e410e83b932c3f8630340f11f81f608e2c051`, exact reviewed head
`0b155923934267cbbd983742aa26dc65365123b0`. Independent review F01–F08 and CI230
dimension association correction resolved. Local validation 635 passed, 0 failed,
3 ignored, 58 suites; original failing test passed 8 additional repetitions.
[CI #231](https://github.com/kandyman991/ELECTRIC_STUDIO/actions/runs/46920029474)
and [Windows build #211](https://github.com/kandyman991/ELECTRIC_STUDIO/actions/runs/46920029562)
completed successfully, all six checks on that exact head. Since the merge's parent
main was the tested branch's base, the merged source is identical to that head.

[Owner decision record](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/66#issuecomment-7352165825):
- D-C1-1 approved: stale dimensions warn during editing and block common release.
- D-C1-2 approved: supported edits carry measuring dimensions atomically, respecting
  locks and exact undo; ambiguous dimensions stay free and unsupported following
  becomes stale. No persistent feature associativity claimed.
- Manual Windows checklist explicitly deferred to mandatory production gate #61.
  Compilation and automated Windows tests passed; GUI acceptance has not been run.

C1 technical acceptance is not manufacturing or production acceptance. The outstanding
checklist, PDF raster fidelity, dense snap completeness/latency and qualified resource
tests remain tracked in #61/#39/#51. No production gate waived. C2 is authorized from
accepted main; PR #65 remains a separate manufacturer-data track; MD4 waits for C2.
