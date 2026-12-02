# M15 cabinet and machine layouts — implementation evidence

Branch `m15-layouts` from `706e2f5` (M14, PR #59, merged and formally accepted). One PR;
**implemented and locally validated; hosted CI on the exact head is reported in the PR; not
merged or accepted by the implementer.** Guide: [LAYOUTS.md](LAYOUTS.md).

State of each part: *implemented* (code in this PR), *locally validated* (the full workspace
suite below passed), *hosted-CI validated* (the six checks on the exact head, see the PR),
*formally accepted* (only by the owner after independent review — not yet).

## What was built

| Part | Where |
|---|---|
| M15A model: layout kind (plate, door, machine), canonical location, margin; turned items (four orientations with `vertical`); mechanical-product and location items; `CableRoute` (points, allowance, installed length); product `Cutout` (rectangle/round, mounting holes); validated, invertible commands (`SetPanel`, panel items, `SetCableRoute`); removal of a routed cable or a shown location refused | `crates/ecad-model/src/panel.rs`, `product.rs`, `parts.rs`, `project.rs`, `structure.rs` |
| Persistence: format 8, `cable-routes.json`, page and product fields, migration backup, refusal of format 8 data in older folders; legacy projects keep format and bytes | `crates/ecad-project/src/lib.rs`, `store.rs` |
| M15B–E geometry and checks: sizes from products only, clearances turned with items, rail mounting, door cut-outs, target layout and "not placed yet", free rail space and the explicit placement plan (deterministic ids), cable ends, complete routes and lengths, replacement layout notes, `layout_findings` | `crates/ecad-model/src/layouts.rs` |
| Checks in the common gate: layout rules as `ecad-rules` checks (errors block release) | `crates/ecad-rules/src/lib.rs` |
| Rendering through the existing pipeline: door front views, dashed cut-outs, holes, overall and ordinate dimensions, cut-out sizes; machine routes with lengths; components and locations; dashed placeholder for unknown sizes | `crates/ecad-view/src/panel.rs` |
| Reports and documents: `cable-lengths.csv` (issued with a machine layout or entered length); the M14 cable list document gains route/allowance/total/installed columns then; cut list unchanged | `crates/ecad-reports/src/lib.rs`, `crates/ecad-editor/src/documents.rs`, `report.rs` |
| Change impact and report: route pages and "cable routes and entered lengths" in the impact; *place* and *route*/*re-route* physical lines | `crates/ecad-editor/src/change.rs`, `report.rs` |
| Registry (app, CLI, MCP): `layout_status`, `layout_items`, `cable_lengths`; `add_layout_page`, `set_layout`, `place_on_layout`, `add_rail`, `add_duct`, `move_layout_item`, `align_layout_items`, `remove_layout_item`, `set_cable_route`, `set_cable_lengths`; global `place_unplaced`; `edit_product field=cutout`; replacement previews list layout notes | `crates/ecad-editor/src/registry/layouts.rs`, `registry/products.rs` |
| Desktop: layout side panel (kind, location, checks, cable lengths, not-placed list with targets, previewed placement), cross-probing *Show on layout* / *Show in schematic*, rotation shown | `crates/ecad-editor/src/session/layouts.rs`, `session.rs`, `apps/ecad-app/src/main.rs` |
| CLI: `ecad layout <dir> [--json]` | `crates/ecad-cli/src/main.rs` |

## Acceptance criteria → tests

| Criterion | Test |
|---|---|
| Cumulative scenario steps 1–16 on the M13/M14 generated conveyor and retrofit | `tests/acceptance/tests/lifecycle/layouts.rs::layouts_place_route_and_survive_the_retrofit_without_moving_anything` (steps numbered in the test) |
| 2–3 Cabinet equipment with actual fixture geometry; enclosure, plate, rails, ducts, end stops | scenario: every plate device's outline equals its products' size (numerical), on a rail; enclosure and end stops on the BOM through their locations |
| 4 Door with front views, cut-outs and dimensions | scenario: cut-out extents to 1e-9 mm (including a mounting hole), DXF carries the cut-out size, centre ordinates (115, 515) and overall size (600, 800); `door_cutouts_are_validated_against_the_door_and_each_other` |
| 5–6 Machine layout; -W1–-W3 lengths against independently calculated ranges | scenario: hand-calculated 7500/1385/7180 mm, within straight-gap and 2 × Manhattan bounds, allowance and installed apart; DXF shows `-W1 9 m`; `cable_lengths_come_from_complete_routes_only` |
| 7 Save, reopen, original baseline | scenario: format 8, reopen equal, gate releasable, `initial_as_built` |
| 8–10 Retrofit; new equipment can't fit; `plate-full`, nothing original moved | scenario: not-placed targets, `plate-full` (blocking, both new devices), positions identical, gate blocks, placement plan refuses with the reason |
| 11 `rail-full` independently | scenario (scratch copy); `rail_full_overlaps_clearances_and_plate_full_are_found_without_moving_anything` |
| 12 Contactor inside another's clearance → warning | scenario; model unit test with exact clearance geometry |
| 13 Positions, identifiers, connectivity, unaffected schematic pages unchanged | scenario: positions, items, tags, terminals, cables, original nets, schematic page files byte-identical |
| 14 Explicit resolution without rearrangement | scenario: a person adds a rail, moves only the new contactor, places field equipment, routes new cables; no blocking or clearance finding; originals never moved |
| 15 BOM, cable documentation, change report | scenario: BOM quantities, `cable-lengths.csv` values, *mount … on plate L1* and *route cable …* lines, no *move* line |
| 16 Byte-exact undo/redo, deterministic persistence, baseline restoration, crash recovery | scenario: app undo restores page and route bytes, redo equals the expected project, two saves give equal bytes, the original baseline restores the original layout, interrupted save of a re-route recovers committed or new |
| Footprints, clearances, rotation numerically | `footprints_clearances_and_rotation_are_numerically_exact` |
| Explicit placement deterministic, no existing item moved | `explicit_placement_fills_free_rail_left_to_right_and_is_deterministic`; `placing_not_placed_equipment_is_global_previewed_and_never_automatic` |
| Layout model validation and undo | `layouts_take_kinds_locations_and_margins_validated_and_invertible`; `invalid_layout_input_is_refused_and_changes_nothing`; `layout_edits_are_one_undo_step_and_never_touch_connectivity` |
| Persistence and compatibility | `layouts_persist_as_format_8_and_older_projects_are_untouched` |
| Authorization: assistants only propose; global placement needs the person's confirmation; automation refused | `assistants_read_layouts_and_only_propose_changes`; `placing_not_placed_equipment_is_global_previewed_and_never_automatic`; CLI `layout_status_from_the_command_line` |
| Cross-probing | `layout_edits_are_one_undo_step_and_never_touch_connectivity` |
| Cut-out parsing | `cutouts_parse_and_print` |
| Earlier milestones unchanged | every earlier test passes unmodified except the two noted below |

Changed earlier assertions (intentional, not weakened): `ecad-rules`
`devices_overlapping_or_off_the_plate_are_reported` now expects the renamed rule
`missing-geometry` (was `panel-no-size`) with the same message strength plus a severity
assertion; `finds_each_kind_of_problem` lists the M15 rules among those covered elsewhere. The
M14 helper `interrupted_save` was generalised (`interrupted_save_of`) without changing what it
asserts for M14.

## Local validation

On the final tree before the push: `cargo fmt --all --check` clean; `cargo clippy --workspace
--all-targets --locked -- -D warnings` clean; `cargo test --workspace --locked` **554 passed, 0
failed, 3 ignored** (M14 acceptance: 539); `git diff --check` clean. Hosted CI on the exact head
is reported in the PR.

The first exact-head run (`f3f0436`) failed `test (windows-latest)`: two CLI tests overflowed
the 1 MB Windows main-thread stack in an unoptimised build. Measured on Linux with a limited
stack, the base already needed ~784 KB for a TIA import dry run (the model's command
dispatch frame is ~200 KB in debug and nests); M15 added ~30 KB. Fixed by running `ecad` and
`ecad-mcp` on a 32 MB command thread (the CLI then works with a 256 KB main stack), splitting
batch application out of the large dispatch frame and moving the new arms out of line.

## Decisions for the owner

1. **C1/C2 not built.** The roadmap lists C1 (CAD tools) and C2 (geometry editors, DXF/SVG
   import) as M15 prerequisites; neither exists. M15 is built on the existing capabilities:
   product dimensions, a small typed cut-out field, grid and rail snapping, alignment as an
   explicit operation, the existing renderer. Recommendation: accept M15 on that basis and keep
   C1/C2 as their own milestones (product front-view and cut-out outlines from DXF/SVG then
   replace the typed shape where present).
2. **Release severities.** New rules `plate-full`, `rail-full`, `invalid-mounting` and
   `invalid-cutout` block release. The M5 rules `panel-overlap`, `panel-off-plate` and
   `missing-geometry` stay warnings so no project released before M15 changes status (the M9
   replacement acceptance produces a wider device that overlaps its neighbour and was releasable
   once verified). Recommendation: promote overlap and missing geometry to blockers for door
   and machine layouts in a later, explicit policy change if wanted.
3. **`plate-full` definition.** A plate is full when not-placed rail-mountable equipment with a
   known size finds no free rail position without moving anything (the same deterministic
   search the explicit placement uses). Free plate area without a rail doesn't count: a person
   adds a rail. Alternative: free-area search for screw-mounted equipment (not implemented).
4. **Cable lengths.** Lengths are calculated only along complete routes; allowance and
   installed length are separate, person-entered values; units are mm in the model and metres
   in reports. Recommendation: keep.
5. **Mechanical components** placed on a layout are geometry only; the BOM counts them through
   their location's products (single source), with `mechanical-not-in-bom` warning when not
   listed.

## Limitations and risks

- Front views are rectangles of the product's width × height (a round cut-out is drawn round);
  product outlines from manufacturer geometry wait for C2.
- Placement fills horizontal rails only; vertical rails, screw-mounted and door equipment are
  placed by hand.
- Route ends are checked against outlines (within 1 mm); routes don't follow ducts or cable
  trays automatically and don't check bend radii.
- Strip footprints grow with terminals; existing strips are never moved, so growth can create an
  overlap or `rail-full` that a person resolves.
- Layout findings are recomputed with the checks; not profiled on very large layouts (#51).
- Desktop: placement by clicking, the side panel and cross-probing work through the session;
  door and machine items have no dedicated drawing tools beyond the registry operations, and
  manual desktop acceptance on Windows is unverified, as for earlier milestones.
- The desktop app still runs edits on its main thread; an unoptimised Windows build of the app
  shares the stack headroom risk the CLI had (release builds are far below it).
- #39 and #51 remain open. M16 not started. No installers.


## Independent review — PR #60, base reviewed head de55b166

Corrective implementation, not formal acceptance. The original exact-head hosted CI and
Windows build workflows succeeded (runs 46755248635 and 46755248638). Corrected-head CI
must be checked separately.

| ID | Finding | Correction / regression |
|---|---|---|
| F01 | A rail starting outside the usable margin could be reported as full even when the usable segment had space. | Start the deterministic search at max(rail start, usable margin); numeric regression `placement_starts_inside_usable_margin_even_when_rail_starts_outside`. |
| F02 | Placeholder outlines could certify a calculated route endpoint. | Refuse a calculated total when an endpoint has no known product geometry; regression in `cable_lengths_come_from_complete_routes_only` places the route end inside the placeholder. |
| F03 | A machine layout could be resized to exclude existing route points; save followed by load could reject the route. | Validate existing route bounds before changing the layout; same route regression proves refusal and unchanged project. |
| F04 | Product replacement notes filtered out newly introduced overlap, off-plate and missing-geometry warnings. | Include those warnings without changing release severity; regression in `rail_full_overlaps_clearances_and_plate_full_are_found_without_moving_anything` increases a product width and verifies unchanged positions and overlap notes. |
| F05 | Mechanical layout items use a product reference in their item kind, not the legacy optional rail/duct product field. Existing product removal, classification and used-product verification did not account for that reference. | Protect removal and reclassification; include the product in used-product and unresolved-selection checks; regression `placed_mechanical_products_are_referenced_and_cannot_be_deleted_or_reclassified`. |
| F06 | Typed cut-outs bypassed positivity checks in the text parser. | Validate dimensions and hole diameters/offsets at model admission; regression `typed_cutouts_reject_invalid_dimensions_before_persistence`. |
| F07 | Mechanical BOM validation checked only presence, so two placements against a quantity of one passed. | Reconcile the minimum displayed quantity per layout page with its location chain; do not sum across potentially duplicate views or mutate the BOM. Regression `mechanical_placements_check_bom_quantity_without_counting_twice`. |

### Owner decisions approved 2 Dec 2026 (remaining implementation gated by #61)

- D1: Explicitly amend M15 prerequisites to allow model/layout foundation acceptance after
  review; retain C1 and C2 as mandatory CAD/product-geometry milestones and gate full CAD
  usability on them.
- D2: Separate historical baseline validity from readiness of a new manufacturing release.
  Require known geometry, physically valid placement and cut-outs for issued manufacturing
  drawings; require engineering assessment of clearance conflicts; do not approve calculated
  cable lengths from incomplete routes. Current severity policy is unchanged in these fixes.
- D3: Keep non-moving deterministic placement. Clarify plate-full describes exhausted
  supported horizontal rail capacity, not proof that no physical placement exists.
- D4: Keep complete-route-only calculation, allowance and independently entered installed
  length with explicit units.
- D5: Keep location products authoritative for BOM. Per-page minimum quantity checking is
  implemented above; exact cross-view reconciliation still needs explicit physical occurrence
  identity rather than counting duplicate drawings.

Windows manual desktop acceptance remains outstanding, including the debug stack headroom
risk. No installer or milestone acceptance is implied by these corrections. C1/C2, #39,
#51 and M16 remain unchanged.

### Corrected-tree local validation (Legion)

- `cargo fmt --all --check`: passed.
- `cargo clippy --workspace --all-targets --locked -- -D warnings`: passed.
- `cargo test --workspace --locked`: **558 passed, 0 failed, 3 ignored**.
- Cumulative M15 retrofit lifecycle and format-8 acceptance: passed.
- `git diff --check`: passed.

## Formal acceptance — 2 Dec 2026

All six corrected-head hosted jobs at `32f9537d612818052c63a5a3460034da7171e489`
passed: [CI](https://github.com/kandyman991/ELECTRIC_STUDIO/actions/runs/46823767928)
and [Windows build](https://github.com/kandyman991/ELECTRIC_STUDIO/actions/runs/46823767930).
The owner approved all five M15-specific decisions with the amendments above.
PR #60 merged successfully as `dea64d15d232e12533c0afc0b96e70ac55b741e1`.
F01–F07 closed within the reviewed foundation scope. [Owner acceptance](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/60#issuecomment-7337700538).

**Accepted as layout engineering foundation only.** C1/C2 remain mandatory for production;
outstanding manufacturing validation, physical BOM reconciliation, diagnostic refinement,
actual Windows desktop acceptance and other limitations are tracked in [#61](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/61).
#39 and #51 remain mandatory before first production release. The current implemented
release policy is unchanged. M16 has not started. No new installer generation or
manufacturing release is authorized.
