# Development handover

The current state of development, for whoever picks it up next. It is kept up to date with every
merged PR.

## Where things stand

- **Architecture:** approved and merged (PR #31). All decisions D1–D48 are resolved (D45–D48
  approved by the owner in the M9 review, 29 Nov 2026):
  - docs/PLATFORM-ARCHITECTURE.md holds the architecture and its decision record;
  - docs/ROADMAP.md holds the milestones and acceptance criteria.
- **Review policy:** milestone-based. Implementation slices are merged once CI is green. Independent
  review happens when a milestone is ready for formal acceptance, or when a significant
  architectural issue needs a decision.
- **Previously accepted milestone:** M13 incremental schematic generation, PR #58 merged at `b06c548` (M12 circuit templates before it, PR #57 at `2caa580`). See [M13 review](M13_REVIEW.md).
- **Previously accepted milestone:** M14 documentation set, PR #59 merged at `706e2f5` after independent review (F01–F08 closed); the stored-generated-content amendment approved. [Final acceptance](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/59#issuecomment-7323966140).
- **Previously accepted milestone:** C0 native CAD geometry, PR #64 merged at `e09c01c` on 2 Dec 2026. All six hosted checks passed on corrective head `2f91fbb`; 607 local tests passed, zero failed, three ignored. F01–F05 closed; D-C0-1–5 approved with production conditions. [Owner approval](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/64#issuecomment-7345606008); [evidence](C0_REVIEW.md). Production gates #39/#51/#61 remain mandatory.
- **Latest accepted milestones:** C2 symbol and component geometry editors ([PR #67](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/67), merge `9090983`, D-C2-1–6 approved) and MD1–MD3 manufacturer catalogue interoperability ([PR #65](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/65), merge `a3337ed`), both on 2 Dec 2026.
- **In review:** AI1 local read-only assistant, implemented on branch `ai1-local-assistant` from `a3337ed`, **awaiting independent review** ([evidence](AI1_REVIEW.md), [guide](ASSISTANT.md)); not accepted; AI2 not started; MD4 develops in parallel.
- **Previously accepted milestone:** C1 interactive CAD tools, PR #66 merged at `781e410` on 2 Dec 2026. All six hosted checks passed on corrective head `0b15592`; 635 local tests passed, zero failed, three ignored; eight additional fresh conveyor acceptance runs passed. F01–F08 and CI230 correction resolved. D-C1-1/2 approved; Windows manual checklist explicitly deferred to #61 (not passed). [Owner approval](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/66#issuecomment-7352165825); [evidence](C1_REVIEW.md). **C2 accepted:** [PR #67](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/67) merged at `9090983` on 2 Dec 2026. All six hosted checks passed on corrective head `449c9d0`; 671 Legion tests passed, zero failed, three ignored. D-C2-1–6 approved; the Windows manual checklist is deferred to #61 (not passed). [Evidence](C2_REVIEW.md). PR #65 remains separate; MD4 follows its verified acceptance. Production gates #39/#51/#61/#63 remain mandatory.
- **Previously accepted milestone:** M16 functional modules, PR #62 merged at `1db179a` on 2 Dec 2026. All six hosted checks passed on corrective head `22e2e49`; 583 local tests passed, zero failed, three ignored. F01–F06 closed; all six owner decisions approved. [Evidence](M16_REVIEW.md). Production gates #39/#51/#61 remain mandatory.
- **Previously accepted milestone:** M15 layout engineering foundation, PR #60 merged at `dea64d15` on 2 Dec 2026. All six exact-head jobs at `32f9537` and 558 Legion local tests passed; F01–F07 closed. Owner approved the five M15 decisions with amendments. [Owner acceptance](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/60#issuecomment-7337700538). [Evidence](M15_REVIEW.md); [guide](LAYOUTS.md). C1/C2 and all outstanding manufacturing requirements are mandatory before first production release ([#61](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/61), #39, #51). M11 equipment requirements merged as `e356802`. [M11 owner acceptance and verification](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/56#issuecomment-7305629308).
  S1 — baselines, engineering states and change impact; PR #54 merged at `0005f0c` and formally accepted on 30 Nov 2026. All six exact-head checks passed at `7963ee3`; F01–F09 closed. See "S1 final acceptance" below.
  M9 formally accepted on 30 Nov 2026: PR #53 merged at `e56bb67a` after all six exact-head checks passed at `40e774f1` and independent focused verification of F04. F01–F09 closed; D45–D48 preserved. PR #32 closed without merging. See "M9 final acceptance" below, [LIBRARY.md](LIBRARY.md) and [M9 reconciliation](M9_RECONCILIATION.md).
  M8 formally accepted on 29 Nov 2026 after PR #52 merged at `3efab31` following six
  successful exact-head checks at `e6480c6`. F01–F06 and the focused resolver follow-up
  closed. [Independent acceptance](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/52#issuecomment-7253728876).
  See "M8 plan and state" and "M8 review corrections".
- **D44 (approved 28 Nov 2026):** device tags stay unique project-wide by default;
  section-scoped numbering is an optional project policy in its own milestone, **S2**, before
  M11/M12 (ROADMAP). Implemented and accepted in S2; not part of M8.
  AI0 formally accepted on 28 Nov 2026 after the independent corrective PR #50 merged.
  - M10 format 2 canonical connectivity (M10a #37, M10b #38, M10c #40, M10b′ and M10d #41)
    formally accepted on 28 Nov 2026; corrective PR #42 merged at `6e223ec`.
    R1–R8 and R7.1/R7.2/R8.1 closed; [final acceptance evidence](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/42#issuecomment-7236646425).
  - M7a (PR #33) and M7b (PR #34) merged; corrective PR #35 merged at `e258a59`.
  - M7 formally accepted on 27 Nov 2026 with R5 (controlled Legion wall-clock and peak RSS)
    explicitly deferred by the owner, not passed. All six exact-head CI jobs passed at `90d6dfb`.
  - **AI0:** formally accepted on 28 Nov 2026; corrective PR #50 merged at `8e51bd9`,
    all six exact-head checks passed at `cb69a20`. [Acceptance evidence](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/50#issuecomment-7241059749).
  - **Save scalability:** #51 tracks the explained save overhead and workflow-history profiling before production release.
  - **Outstanding pre-release gate:** qualified D41 Legion benchmark ([#39](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/39)) when access returns;
    retain recorded conditions and cold/warm timing and RSS evidence before first production release.
- **M9 input:** PR #32 (component library, draft) was reconciled ([M9_RECONCILIATION.md](M9_RECONCILIATION.md)) and selectively reused; it was closed without merging on 30 Nov 2026 after M9 acceptance.

## M14 documentation set (accepted)

- **Model:** `ecad_model::documentation` — documents keyed by (kind, scope, sheet) with UUID v5
  page ids, settings (languages, required kinds, device data, change-report baseline, labels),
  translations, refinements and deletion suppression; five documentation commands; `plan` is
  the deterministic three-way merge. Format 7 stores `documentation.json`.
- **Generators:** `ecad_editor::documents` builds the nine documents from the model and the
  existing reports, paginates, computes contents/consistency/cover to a fixed point, reports
  status and findings, and provides the common release gate with the documentation rules
  (`documents::release`, through `ecad_rules::release::Context`). Use it for every release
  path; `ecad_rules::release::validate` alone is the model-only part.
- **Interfaces:** registry module `registry/documentation.rs`; desktop window "Documentation";
  `ecad docs`; `ecad baseline issued` lists and hands out issued documents through the checked
  path.
- **Tests:** `tests/acceptance/tests/lifecycle/documentation.rs` (cumulative 16 steps on the
  M13 retrofit; shares `prepared_retrofit_original` and `retrofit::extension` with the M13
  test), `tests/acceptance/tests/documentation.rs`, model unit tests, CLI test.
- **Open decisions and limitations:** [M14_REVIEW.md](M14_REVIEW.md).

## AI1 local read-only assistant (implemented, awaiting independent review)

- **Crate `ecad-assist`** (depends on `ecad-model` and `ecad-editor`; nothing depends on it but
  the app, the CLI and tests): `endpoint` (loopback-only parsing, no name resolution), `http`
  (own HTTP/1.1 client: no redirects, bounded, timeouts, cancellation by socket shutdown,
  chunked streaming), `provider` (interface), `ollama` (version, tags, show, streaming chat
  with tools), `mock` (feature `mock`: scripted provider for tests), `engine` (allowlist,
  argument checks, `registry::query_with` on a project snapshot, withholding, fitting, bounds,
  grounding), `assistant` (background threads, one question at a time, stop/clear,
  project/revision isolation, bounded shutdown), `settings` (per-user file outside the
  project: endpoint, model, per-project policy; D-AI1-1).
- **App:** `apps/ecad-app/src/assistant.rs` (Assistant toolbar button, right-docked panel).
  **CLI:** `ecad assist status|enable|disable|ask` (`crates/ecad-cli/src/assist.rs`).
- **Tests:** `crates/ecad-assist/tests/{ollama_http,assistant}.rs` (fake Ollama over loopback
  HTTP; scripted provider on the conveyor), unit tests, `crates/ecad-cli/tests/assist.rs`,
  `tests/acceptance/tests/lifecycle/assistant.rs` (nine questions, attacks, invariance on the
  installed conveyor in an approved package). Real-model run recorded in AI1_REVIEW.md.
- **Owner decisions requested:** D-AI1-1…5 ([AI1_REVIEW.md](AI1_REVIEW.md)). No project
  format change; no new external dependency.

## C2 symbol and component geometry editors (accepted)

- **Model:** `symbol::Graphic` gains `Arc`, `Polyline`, `Rectangle`, `Filled`, `Field` (D-C2-1,
  no format change); `symbol_edit` (lossless `Graphic` ↔ `cad::Shape`, `SymbolDef::check`,
  `with_origin`, `impact()` → `SymbolImpact` with digest, `Project::update_symbol`);
  `Command::UpdateSymbol { symbol, remap }`; `component::ComponentGeometry`
  (`ecad.component-geometry/1`, product asset role `geometry`, D-C2-2), `product_fields()`,
  `Project::product_geometry/device_geometry`.
- **View:** `import` (DXF/SVG → shapes + `Report`; limits; SVG pre-scan), `worker` serves
  `--geometry-worker` contained by `ecad_isolation`; `panel` draws component geometry in layouts.
- **Editor:** `geometry_import` (parent side, worker required), `workspace` (symbol and component
  workspaces over a scratch `Project` + C1 `Editor`), `registry::geometry` (`symbol_details`,
  `symbol_impact`, `product_geometry`, `preview_geometry_import`; `duplicate_symbol`,
  `update_symbol` (Replace, digest confirmation), `set_product_geometry`), session
  `UiEvent::{OpenSymbolEditor, OpenComponentEditor, Workspace*}`, `Frame.workspace`.
- **App:** `apps/ecad-app/src/geometry.rs` (Symbols window, editor panel). **CLI:** `ecad
  import-geometry`.
- **Tests:** `tests/acceptance/tests/lifecycle/geometry.rs` (22-item cumulative scenario, MCP),
  `crates/ecad-cli/tests/geometry_worker.rs`, unit tests in each module. Fixtures in
  `tests/fixtures/c2/` are synthetic.
- **Owner decisions:** D-C2-1–6 approved ([C2_REVIEW.md §8](C2_REVIEW.md)). Windows manual
  checklist §10 explicitly deferred to #61, not passed. #39/#51/#61/#63 open.

## C1 interactive CAD tools (accepted)

- **Model:** `ecad_model::cad::geometry` (curves, key points, click areas, intersections,
  perpendicular feet, grips, dimension status, `follow`, `reconcile`), `Project::stale_dimensions`,
  `dimension_status`, `dimensions_of`; `Transform::apply` exact for quarter turns.
- **Editor:** `ecad_editor::cad` (`CadTool`, `Settings`, interaction state in `Editor`,
  previews as overlays, typed coordinates, selection, grips, window/crossing, overlap cycling),
  `cad::snap` (per-revision grid index, bounded query: 64 annotations, 48 curves), `cad::edit`
  (transactions shared with the registry; measuring dimensions follow).
- **Interfaces:** registry `annotation_details`, `copy_annotations`, `edit_annotation_grip`,
  `align_annotations`, `distribute_annotations`, `reconcile_dimension`, `detach_dimension`
  (edits are MCP proposals only); `transform_annotations` now carries measuring dimensions
  (D-C1-2, owner approved). Session `UiEvent::{Tool "cad:…", CadSettings, CadInput,
  CadSelect, Modifiers}`, `KeyName::Enter`, `Frame.cad`, `Frame.images`, `Session::image_rgba`.
- **Rules and exports:** `stale-dimension` (check warning, release blocker; D-C1-1 approved),
  export notes list stale dimensions; `ecad_view::canvas_images`, `image_rgba`.
- **App:** CAD window (palette, typed coordinates, snaps, layers with active layer and order,
  properties, align/distribute, stale list), overlays, canvas raster images, shortcuts
  (L, P, C, T, D, Enter, F3, F8; R and M with an annotation selection).
- **Tests:** `ecad_model::cad::geometry::tests`, `ecad_editor::cad::tests`,
  `tests/acceptance/tests/lifecycle/cad_tools.rs`, MCP and CLI extensions. Final corrected-source validation: 635 local tests passed; all six exact-head hosted checks passed.
- **Open production gates:** Windows manual checklist (C1_REVIEW §6, deferred by owner to #61), PDF raster embedding (#61), qualified performance and dense drawing snap accuracy (#39/#51). D-C1-1/2 approved. C2 authorized.

## MD1–MD3 manufacturer catalogue interoperability (accepted, PR #65 merged at `a3337ed`)

- Structured BMEcat 2005/ETIM 4.0–5.0 and ETIM xChange 2.0 full imports use the
  contained M9 worker, exact manufacturer order numbers, source-only unknown data,
  bounded ETIM 8.0/10.0 mappings, preview, conflicts, immutable revisions and
  transactional reports. No automatic verification or asset download.
- Independent review F01–F05 corrected on the C0-integrated branch. Local
  formatting, strict Clippy and 621 tests passed (0 failed, 3 ignored); the
  independent IXF audit and both real BMEcat catalogue reruns passed. Exact
  hosted evidence and merge authorization are recorded in [PR #65](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/65).
- [Review](MANUFACTURER_DATA_REVIEW.md), [guide](MANUFACTURER_IMPORT.md) and
  [tracking issue #63](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/63).
  MD4 follows verified acceptance of MD1–MD3. Real manufacturer xChange data is
  unverified, the file-size limit remains 64 MiB, and mapping remains selective. #39/#51/#61 remain mandatory production gates.

## C0 native CAD geometry (accepted)

- **Model:** `ecad_model::cad` (shapes, layers, styles and inheritance, blocks with attributes,
  dimensions, transforms, bounds, limits); commands `PutCadLayer`, `RemoveCadLayer`,
  `PutCadBlock`, `RemoveCadBlock`, `AddAnnotation`, `UpdateAnnotation`, `RemoveAnnotation`,
  `SetCad`, applied out of line in `apply_cad`. Images in the M9 object store (object closure).
  Sample `ecad_model::sample::with_cad`.
- **Adapter:** `ecad_view::cad` (CADCraft layers, linetypes, blocks, `AttDef`/`Attrib`,
  dimensions, hatches, images through `cadcraft_io::raster::decode`), `page_svg` (CADCraft SVG
  exporter + physical size + embedded images), `export_notes`, `Formats::svg`,
  `export-report.txt`, `images/` beside DXF/DWG.
- **Persistence:** format 10, `cad.json`, page files' `annotations`, `load_cad`.
- **Interfaces:** `registry/cad.rs` (3 queries, 8 edits, `add_cad_image` import not on MCP),
  `ecad query`, `ecad export --only svg`, `ecad new-sample <dir> cad`, `session/cad.rs`
  (`UiEvent::CadOp`), the app's CAD window. Benchmark project `cad`.
- **Tests:** `ecad_model::cad::tests`, `crates/ecad-view/tests/cad.rs`, golden
  `with_cad_page1.{dxf,png,svg}`, `ecad_project` format 10 test,
  `tests/acceptance/tests/native_cad.rs`, cumulative `tests/acceptance/tests/lifecycle/cad.rs`.
- **Accepted:** owner decisions D-C0-1–5, including frame/report PDF behavior for development only. F01–F05 closed. The remaining limitations in [C0_REVIEW.md](C0_REVIEW.md) and production requirements in #61 are not waived. C1 must retain model ownership, exact undo and electrical invariants; no arbitrary-angle rotation of projected dimensions or arbitrary generated-document overlays without an explicit validated policy.

## M16 functional modules (accepted)

- **Model:** `ecad_model::modules` (`Definition`, `Resolved`, `Instance`, `instantiate`,
  `plan_update`, `plan_removal`; commands `Set/Add/Remove/UpdateModuleInstance`, applied out of
  line in `apply_modules`). Format 9 `modules.json` (`ecad_project`, definitions once by
  digest). Library `ecad_project::module_library`.
- **Interfaces:** `registry/modules.rs` (queries `list_module_definitions`,
  `get_module_definition`, `validate_module_parameters`, `list_module_instances`,
  `get_module_instance`, `module_dependencies`, `preview_module_change`; edit
  `instantiate_module`; global `update_module`, `remove_module`); MCP from the registry;
  `ecad module list/show/publish`, `ecad run … record=@file`; `session/modules.rs`
  (`OpenModuleLibrary`, `ModuleOp`) and the app's Modules window.
- **Tests:** `ecad_model::modules::tests`, `ecad_project` format 9 test,
  `tests/acceptance/tests/functional_modules.rs`, cumulative
  `tests/acceptance/tests/lifecycle/modules.rs`, CLI test. Reference fixtures
  `conveyor-zone-module.json` and `conveyor-supply-control.json`, derived by
  `tests/support/conveyor_zone.rs` (`ECAD_UPDATE_FIXTURES=1` regenerates).
- **Owner decisions:** D-M16-1–6 approved on 2 Dec 2026 ([decision record](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/62#issuecomment-7340592250)).
  Corrective workspace validation and exact-head CI passed; limitations in
  [M16_REVIEW.md](M16_REVIEW.md) and #39, #51, #61 unchanged.

## M15 layouts (accepted engineering foundation)

- **Model:** `ecad_model::panel` (layout kinds, locations, margins, turned items, mechanical and
  location items, `CableRoute`) and `ecad_model::layouts` (sizes from products, clearances,
  rail mounting, cut-outs, target layouts and "not placed yet", free rail space and the
  explicit placement plan, cable ends and lengths, `layout_findings`). Product cut-outs:
  `ecad_model::product::Cutout`. Format 8 with `cable-routes.json`.
- **Checks:** the layout findings are `ecad-rules` check rules; blocking ones are errors, so
  the common release gate blocks on them.
- **Interfaces:** registry module `registry/layouts.rs` (queries `layout_status`,
  `layout_items`, `cable_lengths`; edits; global `place_unplaced`); `session/layouts.rs`
  (layout edits, previewed placement, cross-probing `ShowOnLayout` / `ShowInSchematic`); the
  app's layout side panel; `ecad layout`; reports `cable-lengths.csv`; the M14 cable list
  document gains length columns with a machine layout or entered length.
- **Tests:** `tests/acceptance/tests/lifecycle/layouts.rs` (cumulative 16 steps on the
  retrofit), `tests/acceptance/tests/layouts.rs`, `ecad_model::layouts` unit tests, CLI test.
- **Approved decisions and remaining release gates:** [M15_REVIEW.md](M15_REVIEW.md), [#61](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/61), #39 and #51. Current release severities are unchanged; Windows GUI acceptance and manufacturing readiness are not established.

## How to build and test

```sh
export CARGO_TARGET_DIR=<a shared target dir> CARGO_PROFILE_DEV_DEBUG=0   # faster local builds
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

- CI runs fmt, clippy, tests on Ubuntu and Windows (the conveyor acceptance tests included), the
  benchmark job (smoke suite, counts against the baseline, instruction and allocation counts), a Windows build,
  and the MCP server against the official client.
- Expected results: `ECAD_UPDATE_GOLDEN=1 cargo test -p ecad-acceptance --test conveyor` (and
  `-p ecad-view --test golden`); benchmark baselines as in bench/README.md. Any change to the
  conveyor or a rule refreshes them in the same PR, with the reason.
- `ecad-bench` is slow in debug: build it with `--release` (about 10 minutes cold on 2 cores).
- CI's toolchain is newer than some local ones, so newer clippy lints can appear there first.

## Conventions

- Every change goes through a `Command` (`Project::apply`), and editing behaviour lives in
  `ecad-editor` (AGENTS.md).
- One branch and one PR per milestone slice. Commits end with the Co-Authored-By and
  Claude-Session lines.
- No real customer or company names in the repository.
- The owner's SPAC project and the LibreDWG corpus are used locally only.

## M7 notes

- **Derived ids:** terminal ids are UUID v5 of `terminal/<function uuid>/<point>`; node ids are
  `node/<device uuid>` (potential or interruption) or `node/junction/<function uuid>`; group ids
  are `group/drawing/<function uuid>` (numbered drawings) or `group/terminal/<terminal uuid>`.
  M10 persists these, so they must not change.
- **Ambiguities** are reported, never merged. M10's conversion has to reconcile them explicitly:
  - shared designations;
  - mixed potential and interruption roles;
  - junctions drawn twice.
- **The oracle:** `Project::potentials_legacy` (test-only) is the pre-M7a potential computation.
  The netlist must keep matching it on every sample and the reference project.
- **The conveyor** (`crates/ecad-model/src/conveyor.rs`) is built with the shared `Builder`
  (`builder.rs`, also used by the reference project) and has ids from `0xC0_0000`; its ids,
  tags and drawing are pinned by the acceptance tests, so a change there is deliberate. It
  checks with 0 errors and 0 warnings; keep it that way (CI runs `ecad check --strict` on it).
- **Benchmarks:** the synthetic project replicates the conveyor through commands (tags
  `=M<k>`, pages `<k>.<page>`, PLC addresses moved up two bytes per copy). First observation:
  at the full size (2 000 devices, 240 pages) `check` (~8 s) and `render` (~16 s) grow faster
  than linearly; candidates for work once the Legion baseline exists.

## M7 acceptance closure (PR #35)

M7 accepted with the owner-approved R5 exception. R1–R4 validated: multi-level terminal report identity and completeness, strict benchmark comparison, prepared-fixture disk-cold open, allocation counting with DHAT, and controlled benchmark provenance. [Validation evidence and allocation reference](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/35#issuecomment-7226987361); [owner decision](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/35#issuecomment-7228169838). The qualified Legion run has not been performed and is mandatory before first production release. Track check/render scaling as a dedicated profiling follow-up, not a sandbox-timing acceptance gate.

## M8 plan and state

M8 (machine structure, D3, D4, D19; ROADMAP M8) as one milestone PR, built in internal slices:
model and persistence; registry, change impact, reports and checks; the desktop session and
app; the conveyor, acceptance tests, benchmarks and documents.

What it adds:

- `ecad_model::structure`: sections (`=`) and locations (`+`) with UUID identities, one-level
  names, descriptions, sort keys, location kinds and section safety marking; devices assigned
  by id; computed designations and full designations under the project's convention; linked
  location boxes; `propose_structure` from tags with `=`/`+` prefixes.
- `structure.json` (written only when there is a structure, removed when it goes), device
  assignments in `devices.json`, box links in the page files; all in the AI0 manifest, so
  verified at open, preview, apply and save like every engineering file.
- Registry operations and the `list_structure` query (MCP tools generated from them),
  `ecad structure`, structure items and relabelled devices in every change impact, the
  Structure window, inspector assignment and box linking and the relabelling preview in the
  app, three new checks, full designations in every report.
- The conveyor is built structure first: the roadmap's sections and locations, every device
  assigned as it is made, its boxes linked; `=SAF` marks the emergency stop and safety relay
  (no device-level marks any more). `conveyor::schematic_first()` is the same project with the
  designations written into the tags and no structure.

Acceptance criteria (ROADMAP M8 and the milestone instructions), with the tests that prove them
(`tests/acceptance/tests/structure.rs` unless named otherwise):

| Criterion | Evidence |
| --- | --- |
| Sections and locations as the roadmap lists them; every device assigned | `the_conveyor_has_the_roadmap_structure_and_every_device_is_assigned`: seven sections, seven locations in tree order, all 20 devices against `conveyor::ASSIGNMENTS`, no `unassigned-device` or other check |
| Full designations (`=CONV.DRV+CAB.P-K1`) in reports | Same test (BOM, wire list, PLC I/O list); the conveyor goldens (`tests/acceptance/conveyor/expected/*.csv`) changed only in device columns: stripping the designations gives the previous files byte for byte; drawings (DXF/PNG goldens, `ecad-view` goldens) unchanged |
| Renaming `=CONV.DRV` previews the relabelling of its devices and changes nothing until confirmed | `renaming_conv_drv_previews_the_relabelling_and_changes_nothing_until_confirmed`: the preview lists -K1, -K2, -M1, -Q1, -X2 before and after; project, undo history and folder unchanged until confirmed and after cancel; confirmed: one undo step, same section id, devices, drawings, wires and terminals equal, only `structure.json` changes, every page's DXF identical; undo and save restore the files byte for byte; a preview made stale by another edit is refused |
| Relabelling through MCP and the CLI needs a person's separate authorisation | `renaming_through_mcp_needs_the_relabelling_authorised_in_the_app` (approval without the global confirmation refused, nothing applied; an assistant's relabelling assignment needs it too); `crates/ecad-cli/tests/authority.rs` `structure_is_listed_read_only_and_a_relabelling_goes_through_the_app` (dry run lists the relabelling, `--apply` refused, `ecad prepare` → app approval for the CLI → `ecad apply --expect`) |
| Location boxes linked | Conveyor test (every `+` box linked to its location, labelled from it); `renaming_a_location_relabels_its_devices_and_its_boxes` (pages 3–5 listed, the DXF shows the new designation, the stored label is untouched, unlinking keeps the box); `ecad-rules` `structure_checks_compare_devices_with_boxes_and_the_tree` |
| A proposal from tag prefixes on the schematic-first version gives the same tree | `a_proposal_from_tag_prefixes_on_the_schematic_first_conveyor_gives_the_same_tree`: the same section and location designations, every device in the same section and location with the same tag, no printed designation changed; through the model, the desktop session (previewed: 20 tags shortened, nothing relabelled) and an MCP proposal. Descriptions, kinds and the `=SAF` marking aren't in tags, so they aren't proposed |
| Stable identity independent of designations | `identity_survives_rename_move_save_reopen_and_undo`, `ecad-model` `structure::tests` (rename keeps the id; designations follow the tree) |
| Save, reopen and undo | Same tests; `registry_conveyor.rs` (the structure built through the registry and an MCP proposal, byte-exact files, one-step undo removes `structure.json` again) |
| Existing projects without structure | `a_project_without_structure_saves_and_prints_as_before` (no `structure.json`, no new fields, designations equal tags, the format 1 conveyor loads with none, adding and removing a section brings the file back to byte-identical); `conveyor.rs` `the_format_1_conveyor_converts_to_the_same_project` against the conveyor without its structure |
| Renaming and reassignment impact | `reassigning_a_device_is_a_relabelling_and_keeps_everything_else` (one device relabelled, every other device, drawing, wire, terminal and box unchanged, only `devices.json` written; a mismatch with its box reported; an empty new section applies without a preview) |
| Section-level safety classification in AI0 impact and approval | `an_assistant_cant_take_anything_out_of_safety_by_structure`; `ecad-model` `section_safety_covers_everything_below_it`; relabelling `=SAF` is a safety impact; the person's unmarking is previewed, names what loses its classification, and applies only when confirmed |
| Authorization bypass attempts | Same test: moving -S0 out of `=SAF`, -K3 into no section, unmarking `=SAF` (also as a later step of one change set), moving a sub-section out from under `=SAF`, deleting -K3 — all refused for an assistant; `trusted_automation_never_relabels_or_weakens_safety` (CLI `--apply` refuses relabelling and safety changes, applies an edit that relabels nothing); the official MCP client (`check.py`) gets the reassignment of -S0 refused |
| Invalid hierarchy, circular references and duplicate designations | `invalid_trees_circular_references_and_duplicates_are_refused_everywhere` (registry, change sets and the session; hand-edited `structure.json` with a cycle, a duplicate designation, a missing parent, a bad name, a duplicate id, and a device in a missing section: each refused naming the file); `structure::tests::invalid_trees_and_duplicates_are_refused` |
| Unrelated engineering and graphical files preserved; S0 stability | The rename, reassignment and no-structure tests compare files; `adding_a_device_in_a_section_renumbers_reconnects_and_moves_nothing_else` (a new -K4 in `=CONV.DRV`: no relabelling, nothing existing changes, only devices, terminals and one page file written); the S0 tests (`numbering.rs`, `retrofit.rs`) pass unchanged |
| Consistency across desktop editor, CLI, MCP and reports | `every_interface_gives_the_same_designations` (registry queries, MCP tools, reports, the inspector's selection info and the structure panel); `ecad structure` in the CLI test; the official MCP client reads `list_structure` and `device_details` |
| Transactional persistence and integrity verification | `structure.json` goes through the store's journal and the committed manifest like every project file (`store::OPTIONAL` lets a save delete it); the AI0 interrupted-commit and outside-change tests cover it; `invalid_trees…` restores the original file and reloads identically |

Benchmarks (cachegrind, conveyor, release, measured on the same machine against `main`
built alongside, because this sandbox's absolute counts differ from the recorded baseline):
open 13.82M vs 13.66M instructions (+1.2%), save 32.36M vs 31.79M (+1.8%: `structure.json`
and the assignments in `devices.json`), edit and check +0.9%, hash +2.0%, render and PDF
+0.1%. Heap allocation blocks (DHAT, net of setup): save 11,739 vs 11,580, open 13,304 vs
13,220, hash 22,569 vs 22,157, others within 0.1%. Smoke counts unchanged except the
conveyor's and the synthetic project's content hashes (the structure); the synthetic copies
are schematic-first (their machine in their tags, no section), so the large project still
has no findings. The instruction baseline file is unchanged.

Known limitations and technical debt (M8):

- **Tags stay unique project-wide** (D44, the approved default): two `-K1` in different
  sections aren't possible, so a proposal from tags leaves a device whose shortened tag would
  clash, and lists it. Section-scoped numbering is the planned, opt-in S2 milestone.
- **Drawings print the tag, not the full designation;** reports print the full designation.
  Page-level structure (a page or a box implying a section, IEC's "structure on the
  drawing") is not modelled.
- **The proposal from tags** takes sections and locations, not descriptions, location kinds or
  safety marking, which tags don't carry; a person adds them (the schematic-first conveyor's
  tree matches the machine-centric one by designation, not by these properties).
- **Relabelling after a released baseline** needs a separate approval (section 3); baselines
  are S1, so this is not implemented yet.
- **Cables** have no section or location yet (their tags are printed as they are).
- **The structure window** is a working editor (add, describe, rename, move, mark, remove,
  convention, structure from tags), not yet drag-and-drop; it was compiled and exercised
  through the session in tests, not driven interactively in this environment.
- The AI0 limitations stand (trust boundary, records for some refusals, lock contention).

Decisions: the numbering scope was approved as D44 (project-wide by default, section-scoped
as the optional S2 milestone). None other is open.

## M8 review corrections

The independent review of `4d73067`
([findings](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/52#issuecomment-7246754502))
asked for six corrections and a set of robustness items, all made in PR #52 in one corrective
commit. Regressions: `tests/acceptance/tests/structure_review.rs` unless named otherwise.

| Finding | Correction | Regression |
| --- | --- | --- |
| **F01** ambiguous device identification | One name space for devices: a tag or full designation of one device is never a tag or full designation of another. Enforced by the model after every command that can change a name (add, rename, assign, section or location rename or move, restore, convention), undone when a step would break it; refused when rendering a save and at load; a check (`ambiguous-designation`, an error, so release is blocked) for a project damaged outside Electric Studio. References that could mean two devices are refused, never resolved to one | `f01_a_legacy_tag_and_a_computed_designation_never_name_two_devices` (both add orders, assign, rename, section rename, convention, batch rollback); `f01_references_queries_reports_and_files_refuse_ambiguity` (registry, change sets, queries, points, wire list, checks, release, save, load; legacy textual projects still load) |
| **F02** structure identity integrity | Sections and locations share one id namespace with the retired ids; nil ids refused; the same rules at load; nothing load refuses can be saved | `f02_section_and_location_ids_are_one_namespace_and_never_nil` (both orders, registry, one change set, MCP, hand-edited files); `f02_every_committed_project_reopens_through_edits_and_undo` (each save reopens identically, undo back to the original byte for byte) |
| **F03** safety classification authority | Section safety computed independently of what is in the sections (`Project::safety_sections`); `weakened` covers removed or no longer safety-related sections, marked or inherited; the impact lists every section whose classification changes (added marked, removed, moved under or out); assistants checked after every leaf step at prepare and again when a stored proposal is replayed (`change::replay_guarded`), and an explicit unmark is refused even as a no-op; automation refuses any safety impact; the desktop previews any safety-impact edit | `f03_empty_and_inherited_safety_sections_cant_be_weakened_by_assistants_or_automation` (remove a marked empty section, move an empty inherited subtree out, transient move out and back, no-op unmark, a stored proposal weakening inside one batch; adding a marked section: an assistant may propose, a person confirms, automation is refused) |
| **F04** indirect safety impact of relabelling | Relabelled devices count as changed for pages and safety, so a device whose record is unchanged but whose designation changes is analysed directly and indirectly | `f04_relabelling_the_supply_protection_is_an_indirect_safety_impact`: renaming `=CTRL` lists -F3 as indirectly safety-related and its pages, and needs both the safety and the global confirmation; isolated by an ancestor location rename and a convention change with -F3's record unchanged; the desktop preview shows it; only `structure.json` is written |
| **F05** reference resolution | One resolver (`script::find_device`, `device_reference`) for queries, operations, the CLI and MCP: a device by its tag, full designation, `id:<UUID>` or bare UUID, all readings collected (see F01.1/F05.1 below); points `REFERENCE:POINT` through it; a name that is both a device and a node is refused | `f05_endpoints_and_devices_returned_by_queries_round_trip_into_operations` (list_wires endpoints into `delete_wire` and `find_point`, equal by designation, tag and id; every designation from list_devices into device_details and edit_device; connect by designations) |
| **F06** desktop relabelling confirmation | A device rename in the desktop (`UiEvent::Rename`) is previewed with its full designations and safety effects and applied only when confirmed (one undo step; stale previews refused; a node rename stays immediate); the renumbering preview lists full designations and safety effects | `f06_a_desktop_rename_is_previewed_with_full_designations_and_safety` |

**F01.1 / F05.1** (focused review of `477d84e`,
[comment](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/52#issuecomment-7253363122)): the
resolver returned a device whose UUID matched a bare-UUID reference before looking at tags, so
device B tagged with device A's UUID (a legal tag, also in older projects) was shadowed by A.
Now every reading is collected (the id match, raw tags and full designations), matches are
deduplicated by identity, and more than one distinct device is refused, with each listed as
`id:<UUID>`. `id:<UUID>` is the explicit canonical selector. It goes through the same
collection, so a tag literally `id:<UUID>` makes it ambiguous rather than silently winning, and
an unknown id is an error. No tag is forbidden, reinterpreted or migrated.
Regressions: `f01_1_a_device_uuid_that_is_another_device_s_tag_is_refused_never_shadowed`
covers structured and schematic-first projects:

- query, wire list, edit, change set, endpoint and `delete_wire` all refused;
- explicit resolution of both devices and their points;
- MCP refuses by text and answers by id, storing no proposal;
- trusted automation is refused;
- the project and files are unchanged, and save and reopen give the same answers.

`f01_1_references_to_one_device_by_id_and_by_text_are_not_ambiguous` covers:

- tag, designation, bare UUID and `id:` all naming one device;
- a device tagged with its own UUID;
- a UUID-tagged device's full designation;
- the `id:` selector colliding with a tag.

Robustness corrections:

- **Proposal ids:** a derived id taken by another section or location (renamed or moved away
  from the path) or retired is never reused; the next deterministic candidate is taken.
  Removed sections' and locations' ids are retired (`structure.json` `retired`, restored by
  undo), so no later addition can take them (`proposals_never_reuse_an_id_taken_by_a_moved_renamed_or_removed_entry`).
  Consequence: removing the last section leaves `structure.json` holding the retired id;
  undoing the addition removes the file again.
- **Bounded traversal:** trees at most 16 levels (`structure::MAX_DEPTH`) and 10 000 entries
  per aspect; tree order built iteratively from a children map; ancestor walks bounded
  (`hostile_trees_are_bounded`: a 1000-deep file refused quickly, 5000 siblings load).
- **Approvals issued before the impact extension:** their preview digest no longer matches;
  `ecad apply` refuses, revokes the approval with the reason, records the refusal and changes
  no engineering content, so the proposal is pending again for re-review
  (`an_approval_from_before_the_impact_extension_is_revoked_for_re_review`).
- **Removing `structure.json`** is transactional with the manifest and retained objects at
  every injected failure (`ecad-project` `an_interrupted_removal_of_structure_json_is_one_generation_or_the_other`);
  a removed or damaged file is restored from the retained commit (`structure_json_is_restored_from_the_retained_commit`).

All existing M8, AI0, S0, M10 and conveyor acceptance tests pass unchanged, except one M8
assertion adapted to the retired-id behaviour above (adding and removing a section now leaves
the retired id; undoing both restores the files byte for byte).

Benchmarks after the corrections (cachegrind, conveyor, this sandbox, the same machine as the
original M8 measurements): open 14.03M instructions (original M8 13.82M, +1.5%; the name check
on each device added at load, narrowed to one device against the others), save 32.45M (+0.3%),
edit and check within 1%, render and PDF unchanged. Allocation blocks: open 13,579 (13,304),
save 12,020 (11,739), check and edit 34,798 (34,521), others unchanged. Smoke counts match the
baseline. Hosted figures against accepted AI0 and the original M8 are in PR #52. #39 (qualified
Legion validation) and #51 (save scalability) stay open.

## AI0 plan and state

AI0 (engineering interface, D16–D19, D31, D32, D34, D42, D43). The pilot came first: S0 device
renumbering on the conveyor through the official MCP client, approved in a desktop session.
It was proven end to end locally before the remaining operations moved to the registry. Pilot
and contract were merged as one slice once all of its exact-head checks passed.

| Slice | Scope | Tested head | CI (6 jobs) | Merge |
| --- | --- | --- | --- | --- |
| AI0a ([#48](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/48)) | Registry, change sets, authority, committed state, records, release validation, progress and cancellation, pilot, adversarial tests, docs | `3bb80dc` | fmt+clippy, test ubuntu, test windows, benchmarks, MCP official client (with the pilot step), build: all success | `fea0ae4` |
| AI0b ([#49](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/49)) | Evidence and limitations. Fix found by CI on its first head (`5ecd314`, test ubuntu failed): `ecad apply` could pick a revoked earlier approval of the same proposal over an issued one, depending on file order. It now prefers the issued approval. The regression test places revoked approvals on both sides of the issued one, and fails without the fix | see the PR's final head | all six jobs on the final head (see the PR) | — |

Acceptance criteria:

| Criterion | Evidence |
| --- | --- |
| **Pilot:** an official-client proposal of S0 device renumbering is approved in the desktop app, shown with old/new tags, applied as one transaction; one undo restores | `crates/ecad-mcp/tests/client/check.py` (MCP Python SDK 2.3.0): prepares `renumber_devices`, previews and lists it, and asserts no engineering file changed. The CI step `pilot.rs` `the_official_client_s_proposal_is_approved_in_the_desktop_session` then reviews it in a `Session` (affected devices with old/new tags, e.g. -K7→-K2 and -S0→-S1, safety-direct -S1), approves and applies it (one commit, approval consumed, record by the assistant and the person), and checks that one undo gives the original project. The in-process test runs the same on every test run |
| Pilot through the CLI under its authority rules | `crates/ecad-cli/tests/authority.rs`: `ecad renumber --apply` is refused (global). Then `ecad prepare` → the app's *Approve for the CLI* → `ecad apply <id> --expect <revision>` applies it, and a replay is refused. Automation scope and read-only classes are also covered |
| One typed registry for editor, CLI and MCP; MCP tools generated from it; inventory of entry points including scripts | `ecad_editor::registry` (`DEFS`, `schema`, `lower`). MCP `tools.rs` generates the query and `prepare_*` tools from it; the CLI's `run`, `prepare` and `operations` use it. Inventory: docs/ARCHITECTURE.md "Entry points" |
| Consequential edits through the shared policy; actor identity assigned by trusted host code | `change::prepare`, `apply_approved` and `automate`, and the session's review. `Actor::person()`, `Actor::cli(args)`, the MCP assistant (from `initialize`), `External`. A proposal from an assistant can't carry a person actor; `pilot.rs` and `engineering.rs` check the recorded actors |
| Change sets: prepare, impact preview (objects, pages, checks, direct and indirect safety) | `change::preview` / `compare`. Tests: `engineering.rs` `a_multi_operation_change_set…` (pages, numbering), `pilot.rs` (old/new tags, safety direct and indirect), `ecad-editor` unit tests |
| App-only approval bound to hash, base, committed revision and scope; transactional apply | `session/review.rs` `try_apply`. `engineering.rs`: `stale_and_modified_proposals_are_refused` and `cli_approvals_are_bound_to_hash_revision_scope_and_used_once` (an assistant's proposal is app only, a narrower scope is refused, confirmations are required) |
| Engineering content distinct from committed revision, also when content returns to an earlier value | `Revision{project, generation, content}`. `stale_and_modified_proposals_are_refused` restores the earlier content: content equal, revision different, proposal stale |
| MCP `--write` removed; AI/MCP only query, prepare and preview | `main.rs` exits 2 on `--write` (`check.py` asserts it); the old edit names return an error; `tests/mcp.rs` |
| CLI classes; `ecad apply --expect`; approval consumed atomically; actor, scope and result persisted | `authority.rs`. `engineering.rs` concurrent apply: four threads, exactly one applies, the approval is Consumed, there is one ChangeSet record (actor, scope, base, result, impact), and losers change nothing. `ecad-project` `an_interrupted_commit_with_workflow_files_is_one_generation_or_the_other` |
| Last committed contents retained; manifest committed with the files, verified at open, preview, apply and save | `ecad_project::state` (`commit`, `verify`, `committed_files`). `engineering.rs` `outside_changes_between_preview_and_apply…` (session apply, save and CLI apply refused) and `missing_damaged_unexpected_and_unsafe_files` |
| Path safety; reconciliation of missing, damaged, unexpected and outside-changed files | `state.rs` `unsafe_paths_are_refused`. `engineering.rs`: restore quarantines and deletes nothing; accept records External and revokes approvals; damaged objects make the comparison incomplete and need an acknowledgement; unexpected files are ignored and kept |
| Compatibility path for existing projects | `engineering.rs` `a_project_saved_before_ai0_opens_and_is_adopted`: an MCP server and the session adopt the folder as generation 1; engineering files byte for byte, a format 1 folder stays format 1. `migration.rs` still passes |
| Persistent change records | `changes/<at>-<id>.json` for ChangeSet, Edits (with undo/redo steps), Automation, Reconciliation, Rejection, Refusal and Approval; `rejection_and_the_app_s_own_edits_are_recorded` |
| Shared release validation | `ecad_rules::release::validate` (check errors, unresolved products, safety classification), used by `ecad check/export --release`, MCP `release_check` and the app; `release_validation_is_one_policy_for_every_path` |
| Progress and cancellation for long operations | `ecad_editor::task`; cancellable `verify` and `compare`; the session's Verify task with Cancel. `long_operations_report_progress_and_cancel…` (nothing changed) |
| Validation through desktop session, CLI and official MCP client; interrupted saves | All of the above. Interrupted saves: `ecad-project` failure injection at every store and object step, plus `an_interrupted_apply_leaves_the_folder_consistent` (locked folder, staged leftovers) |
| S0 retrofit regressions retained | `tests/acceptance/tests/retrofit.rs` and `numbering.rs` unchanged in substance (`.ecad/` excluded when counting changed files) and passing |

### Independent AI0 review — corrective PR #50

The cumulative independent review corrected authority, safety and persistence defects.
**AI0 accepted** after all six exact-head jobs passed at `cb69a20` and PR #50 merged at `8e51bd9`.

- Rejecting a CLI-approved proposal revokes all issued approvals atomically; rejected proposals
  cannot be applied, including legacy records with an issued approval.
- Sample creation refuses a nonempty project folder, and the app can reject an issued approval.
- Safety impact includes changes to wiring, nodes, bridges and safety-net topology (including
  named supply conductors). Assistant unmarking is refused even inside a composite proposal.
- Transactions hold a persistent OS file lock instead of taking over a lock based on its age.
  Close old AI0 executables before opening a project with the corrected version. Mixed-version
  concurrent access is not supported.
- Journal targets and manifest object identifiers are checked before filesystem operations.
  Retained workflow files are content-addressed, and clean legacy workflow files are backfilled.
  Already-damaged legacy workflow files without a retained copy require a verified backup;
  the app refuses to adopt them or fabricate approval records.
- Reconciliation uses the actual reviewed disk snapshot, rechecks it under the transaction
  lock, revokes approvals under that lock, and advances the generation even when canonical
  content is unchanged. Journaled apply and reconciliation verify the recovered outcome.
- Same-length object damage is detected and repaired from verified bytes only. Reconstruction
  uses private temporary directories.
- Workflow-only commits stage workflow files and the manifest, not all engineering files,
  after verifying the folder and retained objects. The normal save path uses streaming
  byte comparisons and avoids heap allocation for the per-file read buffer. This is a
  source-level optimization, not measured performance acceptance.

Regression coverage was added to the engineering, CLI and project-store suites. All six
hosted jobs passed at `557d57a` (see PR #50). Smoke counts matched; normal conveyor save
31,114,694 instructions (+5.4% versus the AI0 baseline), 11,580 heap allocations. Retained
object and journal integrity work explains the extra cost; workflow-only speedup is not
measured by the normal-save workload. See #51 for profiling; #39 remains mandatory before
production release.

Original roadmap audit: the pilot and four-operation proposal did not cover the complete
conveyor, forty-operation and -F3 cases. PR #50 now adds 21 explicit identity-preserving
construction operations to the same registry, with strict nested record schemas and domain
validation. They cover pages, devices, nodes, drawings, wires, symbols, catalogue parts,
cables, location boxes, mounting plates, panel items, sheet and title metadata. No arbitrary
Command or privileged fixture-specific tool is exposed. Operations remain proposals for MCP;
global operations and safety changes require their separate confirmations. Empty-page removal
retires its name; initial product assignment and mounting-plate creation cannot silently
replace existing engineering data.

`tests/acceptance/tests/registry_conveyor.rs` captures the forward steps of the existing
reference builder, translates every step to the public named operations (fails on an
unmapped step), independently replays the registry, and submits the identical full sequence
via MCP from an otherwise empty project with an IEC library and one starter page. The
starter page is removed through S0 retirement and explicitly reclaimed within the proposal.
The test requires no pre-approval writes, refuses CLI approval and missing confirmations,
then checks one atomic app apply, byte-exact canonical and graphical files against the
original conveyor, a consumed approval and audit record, one undo and byte-exact saved
restoration with a later revision. Separate forty-operation and -F3 regressions remain.
All five new regression tests, including the full conveyor, forty-operation transaction,
-F3 safety impact, nested input refusal and S0 page-identifier stability, passed on both
Ubuntu and Windows at `cb69a20`. All six exact-head jobs passed:
[CI](https://github.com/kandyman991/ELECTRIC_STUDIO/actions/runs/46156405495),
[Windows build](https://github.com/kandyman991/ELECTRIC_STUDIO/actions/runs/46156405504).
Final benchmark: deterministic counts match; save 31,067,896 instructions (+5.2% versus
the AI0 baseline), 11,580 heap allocation blocks; other instruction workloads decreased
3.7–9.1%. Hosted timing is unqualified. The explained save cost is tracked in #51;
#39 remains a mandatory pre-release gate. [Formal acceptance record](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/50#issuecomment-7241059749).
AI0 formally accepted; M8 authorized. No production release or safety certification implied.

Known limitations and review points (AI0):

- **Trust boundary (D31).** Enforcement is at application level. A program with folder access
  can write anything; that is detected at the next open, preview, apply or save. Actors are
  recorded as asserted: MCP's client name is a claim, and there is no enterprise
  authentication. Agents that control the desktop app itself are outside the boundary.
- **Indirect safety impact** conservatively includes devices sharing named or unnamed
  potentials with a safety-related terminal, including protection on a common supply
  (D19's conveyor -F3 case). This can flag unrelated loads sharing the supply; a separate
  human confirmation is preferable to missing a dependency. Finer rules need M8's section
  safety marking.
- **Records for some refusals.** A refusal because the folder changed outside Electric Studio
  can't be committed into that folder. It is reported, and the reconciliation that follows is
  recorded. Refusals for lock contention aren't recorded either, because nothing was read or
  changed.
- **Concurrency.** The lock is not blocking: a second concurrent apply gets "another program
  is saving" and can retry.
- **Approvals for the CLI** are recorded when issued; the app's own approvals when used (one
  transaction with the change).
- **Retained objects** hold the last committed engineering contents and committed workflow
  files. Engineering revision history is S1's baselines.
- **Performance.** cachegrind, conveyor, against the S0 baseline:
  - save: 13.0M → 29.5M instructions (+127%). One SHA-256 verification pass over the folder
    per save, plus writing the manifest and objects. Mitigated: the content digest comes from
    the rendered files, byte-identical files keep their manifest hash, and objects are checked
    when read.
  - open: +9% (the M10/S0 figures, unchanged by AI0); other workloads within ±4%.
  - allocation blocks: save 5 226 → 9 088 (+74%: manifest, hashes, reading files to compare), others unchanged.
  - Smoke content hashes changed because the model now carries the `safety_related` and
    `automation` fields (and the conveyor marks -S0 and -K3).
  - Wall clock in the sandbox is noise; qualified timing remains #39.
- **Imports are not offered to assistants.** They run in the app or as CLI automation.

## S0 plan and state

S0 (stable numbering, D22–D25) is implemented in three slices, each merged when CI is green;
independent review comes at S0 acceptance.

| Slice | Scope | State |
| --- | --- | --- |
| S0a (PR #44) | `ecad_model::numbering`: identifiers, policies (sequential default, lowest free), `Reserve`/`Unreserve`, `Retire`/`Reclaim`, `SetNumberingPolicies`, `SetCapacity`; explicit assignments of reserved or retired identifiers refused at every assignment point; `Project::removal` retires what a removal frees, in the same transaction, and the editor's deletions use it; resource-aware allocation of tags, wires, strip terminals, PLC channels and addresses, cable cores, page names; `insert_page` with a key between neighbours; `numbering.json` | Merged |
| S0b (PR #45) | Joining keeps both numbers (`wire-numbers-differ`); `ecad_model::renumber` (preview, stale check, one undo step) for wires, devices, a strip's terminals, pages, in the app (preview dialog), the CLI (`ecad renumber … [--apply]`) and MCP (read-only `preview_renumbering`); CLI `numbering`, `reserve`, `unreserve`, `retire`, `reclaim` with identifier ranges; MCP `numbering`; `ReplaceDevice` | Merged |
| S0c (PR #46) | Retrofit acceptance (`tests/acceptance/tests/retrofit.rs`), adversarial tests, benchmarks, documentation | Merged |

Acceptance criteria (ROADMAP S0 row and the task's criteria):

| Criterion | Evidence |
| --- | --- |
| Adding a device, a wire, a terminal and a page changes only those | `retrofit.rs` `assert_unaffected` by id, after the retrofit, save/load and undo/redo; `numbering.rs` `a_page_inserted_after_3_is_3a_and_no_other_page_changes` (only `project.json` and the new page file change on save) |
| Joining two numbered potentials keeps both numbers and reports `wire-numbers-differ` | `retrofit.rs` per-potential run; `naming.rs` `tags_follow_the_format_and_potentials_share_one_number`; conflict detection kept: `joining_named_potentials_is_still_reported_as_a_clash` |
| Removing `-B2` changes nothing else and retires it; the next sensor is `-B3` | `numbering.rs` `removing_b2_retires_it_and_the_next_sensor_is_b3` (also under lowest free; reuse only after `Reclaim`) |
| A new DI for an unrelated device skips the reserved four | `retrofit.rs` (I1.1–I1.4 reserved, the new input is I1.5), `numbering.rs` `a_new_di_skips_the_reserved_four…` through the editor path |
| Allocating past the last free channel reports exhaustion and adds nothing | `numbering.rs` `allocating_past_the_last_free_channel…` (editor path, project unchanged), cores `cable_cores_are_allocated_from_the_cables_size` |
| A page inserted after 3 is `3a`, and no other page file changes | as above; `3b` after `3a`; dotted `3.1`; appended pages continue the numbers |
| Explicit renumbering with preview and confirmation; ids preserved | `numbering.rs` `renumbering_is_previewed_confirmed_and_keeps_every_identity` (stale preview refused, exact undo), session test, CLI and MCP tests |
| Persistence, exact undo/redo, rollback, conflicting records refused | `numbering_json_round_trips_and_conflicting_records_are_refused`, `numbering_commands_undo_and_redo_exactly`, `conflicting_allocations_and_interrupted_transactions_change_nothing` |
| Format 1 migration and format 2 compatibility | conversion test asserts equal pages and empty numbering; format 2 projects without `numbering.json` load with the defaults |

### Independent S0 acceptance decision

Reviewed the cumulative changes from M10 through S0c against D22–D25 and the matrix above.
The corrective PR covers removal of owners with scoped numbering, PLC slot bounds,
whole-family page renumbering, staging-name conflicts, strip-only renumbering, derived wire
numbers blocked by reservations, and counter and address-range boundaries. Its regression
tests extend the conveyor acceptance suite. The PR discussion records the verified head and
hosted job results. On verified merge, S0 is formally accepted and AI0 development is authorized.
The qualified Legion benchmark remains a pre-release gate under issue #39.

Known limitations and review points (S0):
- **Retirement is by removal operation**, not by the low-level `RemoveDevice`/`Disconnect`
  commands (which are also the inverses of additions, and must not retire). Every removal in
  the editor, CLI script and MCP goes through `Project::removal`; a custom caller of raw
  commands must do the same.
- **Bounded resources are freed, not retired,** on removal (section 12.6): PLC channels,
  strip terminal numbers, cores. They can be retired or reserved explicitly.
- **Capacities** (PLC card channels, strip terminals) are numbering data until M9 gives
  products their own; without one, channels count from 0 and strips sequentially.
- **Baselines** don't exist yet (S1): retirement records have a note, not the change record and
  last baseline; reuse after release needs approval once S1 adds releases.
- **Node names** (junctions `J<n>`, potential points) keep lowest-free naming, skipping
  reserved and retired tags; they are names, not engineering identifiers.
- **Renumbering** covers wires, device tags `<prefix><n>`, a strip's drawn terminal groups
  (undrawn groups keep their numbers) and numeric pages (suffixed pages follow their page).
  PLC addresses are not renumbered globally.
- **Replacement** takes explicit terminal renames by id; proposing a mapping from the new
  product's terminal pattern needs M9's product model.
- **Performance** (cachegrind, conveyor, sandbox, against main's baseline; M10's accepted head
  in brackets): open +9.0% (+8.0%), save +2.4% (+1.1%), hash +1.0% (+0.6%), edit and check
  −4.0% (−4.1%), netlist, render and pdf +0.2%. S0's own share: open about +1%
  (`numbering.json` read through its commands, availability lookups in every assignment
  check, O(log n) each), save +1.3% (`numbering.json` written), hash +0.4% (sparse page keys
  in the serialized pages). Allocation blocks: open 13 179 (+2.6%), save 5 226 (+2.3%), the
  rest unchanged. Workload counts match; content hashes changed only by the builders' sparse
  page keys. Allocation helpers scan linearly and run per edit, never per load. Sandbox wall
  clock is noise (±50% between runs); qualified timing remains #39.
- **MCP** stays read-only for numbering (D32): it lists numbering and previews renumbering;
  people apply renumbering in the app or with `ecad renumber --apply`.

## M10 plan and state

M10 (format 2: canonical connectivity) is implemented and accepted. All four slices and
corrective PR #42 are merged.

| Slice | Scope | State |
| --- | --- | --- |
| M10a (PR #37, merged) | Format 2 groundwork: `FORMAT = 2`, format 1 read and converted on load, first-save note (`ecad_project::upgrade_note`); products by canonical id (`ProductId`, `products.json`, `PartRef.product`, two makers' same number coexist; BOM one line per product); sparse page sort keys (`PAGE_STEP`, `sparse_keys`, `SetPageKeys` for undo); the M7 conveyor committed as a format 1 fixture (`tests/acceptance/conveyor/format1`, written by `ecad new-sample` at e258a59) and shown to convert to the same project and drawings | Merged |
| M10b | Terminals as entities: `Project.terminals` (`TerminalEntry`: id, device, group, point, designation) saved in `terminals.json`; `Function.terminals` maps each point to the terminal it shows; `Place` creates missing terminals (id `terminal/<drawing>/<point>` as M7, designation from `Function.designations`, then cleared) or shows existing ones of the same device (repeated drawings, no new endpoint); `Unplace` removes the terminals only it showed and undo restores them exactly; `SetDesignations` renumbers terminals (ids and wires unchanged); `AddTerminal`/`RemoveTerminal` (undrawn terminals); `Reassign` gives the drawing the other device's terminals (rewiring, so named in the editor) with exact undo; `Project::designation(f, point)` replaces `Function::designation` | PR #38, merged |
| M10b′ | Typed PLC channel data: `ChannelData` (kind, address as written, symbol, comment) on the terminal of the channel's first point, in `terminals.json`; `Place` moves the channel keys off the drawing (undo restores them); `SetProperties` routes them to the terminal; `Project::property(f, key)` / `properties_of(f)` read them everywhere | PR #41, merged |
| M10c | Nodes (D1, D33): `Project.nodes` (`NodeEntry`: id, kind, name, scope, description) saved in `nodes.json`; junctions, potentials and interruptions are no longer devices; a node drawing is a `Function` with `node: Some(id)` and `device: DeviceId::NONE` (omitted on disk); `Place` checks the symbol's kind against the node's, and a junction is drawn once; `AddNode`/`RemoveNode`/`SetNode`/`Rebind` (the explicit join); `Project::node_by_name(kind, name, scope)` refuses ambiguity; `label_of(f)` gives a drawing's tag or node name. Format 1 conversion (`ecad_project::load_with_findings`) gives nodes the ids M7 derived (`NodeId::for_device`, `for_junction`), keeps tags as names (junctions' too, so drawings are identical), and keeps ambiguous mappings apart with a `ConversionFinding` each: potential and interruption sharing a name (`NodeId::interruption_of`), an interruption joining differently named potentials (each drawing `NodeId::split`), a junction drawn twice. The app then saves only on a second save, the CLI only with `--accept-conversion`, MCP not at all. Fixture: `tests/acceptance/ambiguous/` | PR #40, merged |
| M10d | Wires (D1): `wires.json` holds every wire (id, ends as terminal or node, number, make); page files hold only wire graphics (wire id, the drawn points, bend). In memory a drawn wire is a `Connection` (its graphics plus number and make) whose ends are read through the drawings' persistent terminal and node maps; a wire not drawn yet is a `Wire` in `Project.undrawn` (`AddWire`, `RemoveWire`, `DrawWire` keeps id, number and make). Load checks that each drawn wire's graphics show the ends `wires.json` gives (`WireDrawnElsewhere` otherwise). Undrawn wires are in the netlist, the wire list ("not drawn") and the checks (`wire-not-drawn`); terminals and nodes they end on can't be removed. Script and MCP `add_wire`; MCP `list_wires` says `drawn`. Acceptance: `tests/acceptance/tests/wires.rs` | PR #41, merged |

Notes:
- **Product ids** of format 1 projects and of the built-in samples are UUID v5 of the number
  (`ProductId::for_number`), so converting twice gives the same ids and `PartRef::new(number)`
  still names a sample's product. Products made in the app or imported from CSV get random
  ids; imports match the catalogue by manufacturer and number.
- **Retired files:** a save removes format 1's top-level `parts.json` (`store::RETIRED`).
- **Page keys:** format 1's dense order becomes `PAGE_STEP * (i + 1)`. Samples built in code
  may still use small keys; only the relative order matters.

M10 acceptance corrections (PR #42, findings in
[the review](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/42#issuecomment-7234132366)):

| Finding | Resolution | Evidence |
|---|---|---|
| R1 canonical record integrity | Format 2 requires `terminals.json`, `nodes.json`, `wires.json`, `bridges.json`, `products.json`; duplicate ids, missing product ids, foreign page ownership, mixed legacy/canonical wire graphics and out-of-order bridge ends are refused; save refuses unresolved wire ends (`BadWireEnds`) | `wires.rs` `format_2_refuses_missing_or_duplicate_canonical_records`, `bridges.rs` `bridges_json_is_required_and_validated_on_load` |
| R2 exact terminal restoration | `RestoreDrawing` inverse snapshots terminal entries and the bridges touching them; undo, redo and failed transactions restore them exactly | `terminal_records_survive_unplace_and_undo_without_reconstruction`, `a_failed_batch_rolls_back_terminals_and_bridges_exactly` |
| R3 undrawn wire resources | Undrawn wires reserve cable cores and numbers (`check_core`, `SetWireSpec`, `RemoveCable`) | `undrawn_wire_reserves_cable_core_and_number` |
| R4 checks and reports cover undrawn wires | Wire numbering, potential clashes and the cable list include them | `undrawn_wire_short_is_reported_as_an_electrical_error` |
| R5 canonical PLC identity | `check_plc` by terminal identity, `plc_channels_of` deduplicated, `next_address` reserves every terminal's channel, drawn or not | `undrawn_plc_channels_and_strip_terminals_stay_typed_and_reported` |
| R6 physical group consistency | `check_terminal_point` (point unique per group), whole-group renumbering including undrawn points, `RemoveDevice` refuses remaining terminals | `renumber_includes_undrawn_points_of_the_same_physical_group` |
| R7 canonical bridges | `Project.bridges` in `bridges.json`; drawings only depict; repeated representations cannot add; drawing removal keeps surviving bridges; `AddBridge`/`RemoveBridge` explicit; format 1 conversion yields deterministic bridges equal to the built project; the temporary `BridgeInUse` safeguard is removed | `bridges.rs`, `deleting_a_bridge_drawing_keeps_the_bridges_of_surviving_undrawn_terminals`, `the_format_1_conveyor_converts_to_the_same_project` |
| R8 remaining coverage | Undrawn terminals typed from their record (PLC channel, strip point); PLC I/O list and terminal diagram list undrawn channels and strip terminals as "not drawn" with what their wires reach; graphical-only edits never change drawn wire ends, `Rebind`/`Reassign` do | `bridges.rs` `graphical_operations_never_change_drawn_wire_ends`, `reassigning_a_drawing_creates_the_new_devices_bridges_and_keeps_the_old_ones` |

### Final corrective acceptance (28 Nov 2026)

Exact head `05f838f4f846dc616e32b0dfba4f81cbddc62143`: all six jobs passed
([CI](https://github.com/kandyman991/ELECTRIC_STUDIO/actions/runs/46125168129),
[Windows build](https://github.com/kandyman991/ELECTRIC_STUDIO/actions/runs/46125168093)).
Linux and Windows each passed 12 bridge, 19 conveyor, 5 migration and 10 wire acceptance
tests, including depicted bridge removal refusal, intermediate endpoint retention, exact
history, nonadjacent bridge components, repeated/partial representations and undrawn
wire reporting. Original format 1 migration and golden drawings/reports passed.
Benchmark counts matched and instruction/allocation measurements were retained in the
[acceptance record](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/42#issuecomment-7236646425).
The two instruction warnings were decreases (edit/check); the existing manual underlay
measurement remains ignored. Qualified Legion validation is NOT RUN (#39).
M10 accepted; S0 authorized. No release authorization implied.

Known limitations and review points (M10):
- **Bridges are canonical** and only change through `AddBridge`/`RemoveBridge`, through placing
  a drawing that creates the terminals it bridges, or with the terminals they join. A terminal
  can't be removed while bridged. There is no editor panel for bridges yet (script/model only).
- **Saving refuses a project with unresolved drawn wire ends** (R1), rather than writing
  something load would reject.
- **Undrawn report rows** identify canonical physical points and bridge components, with
  `not drawn` in the location column for points lacking representations. When no complete
  symbol representation supplies inside/outside order, the two legacy columns are ordered
  point slots, not inferred cabinet/field sides. Drawn and undrawn wires are aggregated by
  terminal identity across repeated representations.
- **Bridge mutation consistency:** removing a depicted bridge is refused until its
  representation is reconciled; save validates the same invariant as load. Detaching a
  drawing retains any bridge component touching a surviving terminal, including intermediate
  points without direct wires. Only wholly unused components are discarded.
- Format 2 was not released before M10 acceptance; interim development snapshots without
  `bridges.json` are refused, not silently reconstructed. Preserve the format 1 source for
  deterministic migration.
- **Node drawings are `Function`s** with `device: DeviceId::NONE` (nil, omitted on disk) and
  `node: Some(id)`, rather than a separate `NodeDrawing` type: routing, rendering, selection
  and editing work unchanged. Code that needs a device checks `f.node` first.
- **A drawn wire's ends are not stored twice in memory:** they are read from its graphics
  through the persistent terminal and node maps, which renumbering, moving and re-routing
  never change; `wires.json` stores them, and load verifies they agree.
- **Wire numbering** (`renumber_all_wires`, per-potential numbering) includes drawn and
  undrawn wires; ordinary graphical edits do not renumber either.
- **The editor UI** has no panel for undrawn wires yet (they are added by script or MCP and
  shown by the wire list and checks); schematic generation (M13) draws them.
- **New potentials placed in the editor** are new nodes; joining one to an existing
  potential is the explicit `bind_selected` (renaming to a taken name is refused).
- **Format 1 junctions keep their tag as display name** (section 9: tags become display
  names), so converted drawings are byte-identical; new junctions are named `J<n>`.
- **Performance:** sandbox smoke timings are within noise except `open`, about +20% on the
  reference project from the load-time check that wire graphics show their saved ends (one
  connectivity derivation). Instruction counts are compared in CI. PR #42 vs main's
  baseline (cachegrind, conveyor; 435fcb7 measured separately to attribute): open +8.0%
  (+7.4% from the R1–R6 corrections, +0.6% from R7's `bridges.json`), save +1.1% (+0.8% R7),
  edit and check −4.1% (R1–R6), hash +0.6% (R7, bridges are serialized), others within
  ±0.2%; workload counts identical, content hashes changed (bridges are part of the
  project). The open increase is, by estimate, mostly `check_terminal_point`, which scans every terminal
  for each terminal added: linear per edit, **quadratic on load** (about 64 k comparisons, ~1 M
  instructions, on the conveyor's 358 terminals). It stays within the 10% warning threshold; replacing it with
  an indexed check belongs with the profiling follow-up below, before projects of thousands
  of terminals. Allocation blocks moved by under 1%. Wall clock remains unqualified until
  the Legion run (#39).

## M8 formal acceptance closure (29 Nov 2026)

PR #52 merged at `3efab31`. All six exact-head checks at `e6480c62fec0c04faf4343bac0c7aad869f50e6f` passed. Both Linux and Windows executed the F01–F06 and F01.1/F05.1 regressions and full conveyor registry acceptance. The resolver collects UUID, tag and full-designation matches, deduplicates identity and refuses conflicts, including conflicting explicit selectors. Legacy tags are unchanged; pathological selector collisions fail closed. [CI](https://github.com/kandyman991/ELECTRIC_STUDIO/actions/runs/46245650761), [Windows build](https://github.com/kandyman991/ELECTRIC_STUDIO/actions/runs/46245650818), [independent acceptance](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/52#issuecomment-7253728876).

Final benchmark counts match. Save 31,764,900 instructions (+2.24% vs accepted AI0, +0.06% vs prior M8), open 13,152,746; save/open allocations 12,020/13,579 unchanged from prior M8. Hosted timing remains unqualified. #39 is mandatory before production release; #51 remains open. Interactive desktop operation remains untested manually; session tests and Windows build passed. M8 accepted; M9 authorized. D44/S2 remains a separate planned milestone before M11/M12. No production release or electrical safety certification implied.

## M9 implementation (component library)

Branch `m9-component-library`, from accepted main `86cebce`; one PR. Implemented and tested
locally and in CI; **independent milestone review outstanding**. The contracts are in
[LIBRARY.md](LIBRARY.md).

**What was built, by internal slice:**

- **M9a, canonical product model.** `Part` extended additively (`ecad_model::product`): kinds
  (commercial, generic, custom) and completeness; manufacturer ids and aliases, old numbers,
  source keys; typed specs with units, raw text, unknown and unparsed values; per-field
  provenance and value-bound verification; functions with terminal patterns and symbol
  mappings, class defaults as Suggested; mounting, clearances, assets by hash; accessories,
  compatible, replaces, variants, the generic realised; the library pin. ProductIds, PartRefs,
  format 2 bytes and the content hash of every existing project are unchanged.
  - Model collections and commands: `Project::objects` (immutable, content-addressed),
    `Project::libraries`, `TerminalEntry::unreconciled`, `Location::products`;
    `AddObjects`/`RemoveObjects`, `SetLibraries`, `MarkUnreconciled`.
  - Checks and release: `unresolved-selection`, `unreconciled-terminal`, `missing-object`,
    `unverified-data`, each also a release blocker.
  - BOM: placeholders as `to be selected`; location products (mechanical items) under their
    location; complete custom products by their code. A product's safety class makes its users
    safety-related (11.5).
- **M9b, library persistence.**
  - `ecad_project::objects`: the durable object store for libraries and projects, distinct
    from AI0's pruned `.ecad/objects` cache. Never overwritten or deleted; damaged objects
    quarantined; unreferenced ones listed.
  - `ecad_project::library`: the transactional manifest (generation, single-writer lock,
    stale refusal, objects before the manifest, recovery of an interrupted commit), the
    history of earlier revisions, integrity verification.
  - Projects save the pinned objects in their own `objects/` before the commit and load them
    checked, so a missing or damaged one is reported and blocks what depends on it.
  - `libraries.json` lists a project's libraries in order of preference.
- **M9c, import engine.**
  - `ecad_exchange::csv`: hardened, with bounds while parsing and decoding notes.
  - `ecad_exchange::products`: titles in four languages, header and sheet search, profiles,
    typed values, unknown columns kept, blank cells absent.
  - `ecad_exchange::zipsafe`: actual-size ZIP admission, path safety, no DTD/XXE, sheet extent
    bounds.
  - `ecad_exchange::worker`: workbooks parsed in a child process with a time limit and a
    capped, untrusted reply.
  - `ecad_model::catalogue`: deterministic plans (identity by source key, number and aliases;
    likely duplicates listed; three-way against the source's last snapshot, fail closed
    without one), `admit`, and persistent import reports.
- **M9d, engineering integration.**
  - `ecad_exchange::package`: portable packages with complete asset closure and hash checks.
  - `ecad_editor::library`: the `Context` of the project's own libraries; prepare and apply
    an import or package against the reviewed plan's hash and generation.
  - Registry entries (`registry/products.rs`, all generated into MCP):
    - queries: `list_products`, `product_details`, `unresolved_selections`, `library_search`,
      `library_product`, `preview_refresh`, `preview_replacement`;
    - operations: `take_product`, `refresh_product`, `create_product`, `edit_product`,
      `verify_product`, `complete_product`, `replace_product`, `reconcile_terminal`,
      `add_device_product`, `add_location_product`, `use_library` (not MCP).
  - Two new classes with no automation scope:
    - `verify`, a person's act: assistants are refused at prepare;
    - `replace`, applied after a person reviewed the mapping.
  - `Project::plan_replacement` and `replacement_commands`: a mapping by designation, then
    function, then a person's edits; compatibility, footprint and clearance findings; safety
    weakening detected; one `ReplaceDevice` keeping every identity, plus flags for unmatched
    terminals.
  - Change impact lists products and counts their users as changed (pages, safety), and the
    assistant safety guard covers product safety classes and replacements.
  - CLI: `ecad library create|show|search|import|import-package|package|verify|reports|add|use`.
  - Desktop: the Session's Library panel data and product-change previews; the app's Library
    window.
  - The old direct CSV route (`ecad_project::csv`, `Editor::import_parts`) is removed: the
    Parts window's import is planned, previewed and confirmed.
- **M9e, acceptance.**
  - `tests/acceptance/tests/library.rs`: 8 cumulative tests on the conveyor and a dedicated
    library fixture.
  - Unit tests in every crate touched; a CLI test through the real worker.
  - The large-catalogue benchmark: `ecad-bench catalogue`, smoke in CI.

**PR #32 reuse and replacement inventory:**

| #32 | In M9 |
| --- | --- |
| `ecad-exchange/src/csv.rs` | **Ported and hardened**: decoding (UTF-16 both orders, CP1252 with loss notes), separators, quoted records; bounds while parsing (rows, fields, characters, cells) and before decoding |
| `ecad-exchange/src/parts.rs` | **Parser reused, model replaced**: multilingual titles, header search, sheet selection, column map, unknown-column capture, size and contact parsing, diagnostics → neutral `Candidate`s with typed values and raw text; no ids, no `Part` construction; profiles saved per source |
| `read_workbook` (calamine auto) | **Replaced**: admission before any parse, `.xlsx`/`.xlsm` only, parse in the worker; `.xls`/`.xlsb`/`.ods` refused |
| `ecad-model/src/parts.rs` (`Datum`, string data) | **Replaced** by the typed, provenance-carrying extension of the current `Part`; field-validation concepts kept |
| `ecad-model/src/parts_library.rs` | **Rewritten**: UUID identities, alias matching, deterministic plans, three-way conflicts against the source's snapshot (not "non-empty incoming wins"), likely duplicates listed; search ranking idea kept |
| `ecad-project/src/library.rs` (`library.json`, slug paths) | **Redesigned**: stable-id manifest with generation, lock, stale refusal, durable content-addressed objects, history, verification; no slug paths, no project whitelist broadening |
| `ecad-cli/src/library.rs`, `main.rs` | **UX kept, mutation replaced**: search/show/import mapping options kept; every write is a reviewed plan (`--apply --expect <hash>`), project changes through the registry and AI0 authority |
| `ecad-editor` import dialog, preserve-existing fix | **Integrated anew**: Session plans, previews, decides conflicts and confirms; a missing value never erases |
| `ecad-model` lib/project/panel/sample/reference, `ecad-reports`, `ecad-rules` diffs | **Not transplanted**: BOM, checks and release extended in place for M9 |
| `docs/LIBRARY.md` | **Rewritten** against M9 |

**ROADMAP M9 acceptance → tests** (`tests/acceptance/tests/library.rs` unless named):

| Criterion | Test |
| --- | --- |
| Imports from CSV, Excel and a package | `m9_imports_profiles_identities_conflicts_reports_and_packages`; CLI `a_library_is_created_imported_through_the_worker_packaged_and_used` (Excel through the worker) |
| A saved profile imports next month's list the same way | same test (`profile_for` reuses it; CLI re-import unchanged) |
| Ids kept across re-imports and number changes; same number, two makers, two products | same test; `catalogue::tests` |
| Hostile set (XXE, zip bomb, path traversal, oversize) refused, nothing written; mid-import fault leaves the library unchanged | `m9_hostile_files_and_faults_change_nothing`; `zipsafe`, `products`, `package`, `csv`, `objects`, `library` unit tests |
| Every import leaves a report | first test (three reports, file hash checked) |
| Likely duplicate listed, not merged | first test; `catalogue::tests` |
| Library edit vs next import: conflict; list-only change updates | first test (`description` conflict, `width` taken) |
| Unknown columns survive | first test (`Prezzo`, `Lieferzeit`) |
| Class-default symbol mappings Suggested | first test (`functions` provenance Suggested) |
| Mechanical products, an accessory, a variant, a user-created generic product in the BOM | `m9_bom_mechanical_accessory_variant_user_created_and_custom_completion` |
| Imported and manual data unverified until a person verifies | generic-to-commercial test (release blocks on `unverified-data`; assistant refused); BOM test (entered, unverified) |
| Generic contactor designed, drawn and wired; commercial selected; same id; terminals reconciled by a person; wires and drawings untouched; "to be selected" and release failure before | `m9_generic_to_commercial_selection_keeps_the_device_and_reconciles_terminals` |
| Custom component a placeholder until complete | BOM test |
| Library-to-project three-way with the base from `objects/` | `m9_library_to_project_refresh_is_three_way_from_the_pinned_revision` (missing base refused) |
| Safety-related and indirectly safety-related product changes | `m9_product_changes_carry_safety_impact_and_assistants_cant_weaken_it` |
| Consistency across desktop, CLI, MCP and reports | `m9_the_desktop_session_previews_confirms_and_agrees_with_the_registry`, `m9_mcp_reads_the_project_s_libraries_and_only_proposes`, BOM test (registry, checks, release, BOM CSV agree), CLI test |
| Stale plans, modified plans, concurrent writers | first test (stale, other hash), `library::tests` (lock, generation) |
| Earlier guarantees (M8, AI0, S0, M10) | every existing suite passes unchanged except one Session test updated on purpose (import now previewed, then confirmed) |

**Security and fault results (local):**

- Refused with no write: XXE, a 300 MB-unpacking bomb, `../` and absolute package entries,
  case collisions, unlisted package entries, tampered objects, oversize lists, `.xls`, and
  sparse sheets reaching row 1,048,576.
- Faults injected at each object write and at the manifest publish leave the manifest
  byte-identical.
- Damaged objects are reported and quarantined, never deleted.
- A crashed worker costs only its import (the existing drawing-worker pattern).

**Benchmarks (local, valgrind; accepted M8 main → M9, same machine):**

| Measure | M8 | M9 | Change |
| --- | --- | --- | --- |
| open, instructions | 13,997,353 | 14,281,445 | +2.0% (17 optional product fields, objects and libraries at load) |
| save, instructions | 32,472,240 | 32,463,638 | −0.03% |
| check, instructions | 29,398,148 | 29,800,657 | +1.4% (the four library checks) |
| hash, instructions | 22,399,453 | 22,574,972 | +0.8% |

Smoke suite counts match the baseline.

Large catalogue (`ecad-bench catalogue`, this sandbox, release build, unqualified hardware):

| Size | Products | Parse | Plan | Commit (fsync per object) | Reopen | Re-plan | Verify | Peak RSS |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| smoke | 2,000 | 5 ms | 30 ms | 1.5 s | 53 ms | 94 ms | 122 ms | 51 MB |
| full | 50,000 | 0.14 s | 0.78 s | 37 s | 1.3 s | 2.4 s | 3.4 s | 1.07 GB |

At full size every row becomes a product, every re-imported product is unchanged, there are
no conflicts and every object is intact. The final PR gives the exact-head CI figures.

**Known limitations and technical debt** (as at `b9527f9`; format, library editing, layout
items and the worker are superseded by "M9 review corrections" below):

- Forward compatibility: format stays 2 (additive). A build from before M9 ignores the new
  product fields and `libraries.json` and would drop them if it saved the project. See the
  decisions below.
- A list imported straight into a project's catalogue has no base, so differences are
  conflicts. Repeated imports belong in a library.
- Library-level product editing is by API, `ecad library add` (from a project) and imports.
  There is no in-app library editor.
- `PanelItem.part` stays a number for the cut list.
- No OS memory limit in the workbook worker.
- Commit time is dominated by one fsync per object (2,000 products in about 2 s here).
- Peak memory at 50,000 products is about 1.1 GB: plans hold full product copies. Streaming
  plans are follow-on work.
- Packages aren't signed.
- No real manufacturer files have been validated.
- The desktop Library window is minimal and was not exercised manually: the session tests
  and the Windows build cover it.
- BMEcat, ETIM xChange and geometry imports are follow-on milestones.
- #39 (qualified Legion benchmark) and #51 (save profiling) remain open.

**Decisions for the owner** (resolved 29 Nov 2026 as D45–D47; see "M9 review corrections"):

1. **Format version.** Keep format 2 with additive M9 data (proposed: pre-release, no
   deployed older builds), or bump to format 3 so pre-M9 builds refuse M9 projects rather
   than silently drop their product data.
2. **New registry classes `verify` and `replace`.** They have no automation scope: a person
   approves them in the app. Confirm this reading of 11.4 and 12.6.
3. **Direct project-catalogue imports** now fail closed: differences are conflicts to decide,
   instead of the old update-on-import. Confirm, or ask for per-source bases in projects.

## M9 review corrections

Independent review of PR #53 at `b9527f9b7c7c8169d58153f5835ff77004b9a2c3`
([review](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/53#issuecomment-7256182288)):
nine findings, F01–F09, corrected in the same PR. At that review checkpoint M9 was not yet accepted; see final acceptance below. #39 and #51 remain open.

**Owner decisions** (29 Nov 2026), recorded as D45–D47 in PLATFORM-ARCHITECTURE.md:

- **D45, format 3** for projects with M9 data. Formats 1 and 2 read; identities and content
  kept; upgraded explicitly when M9 data is first saved, with a notice first (app save
  message, CLI note) and the format 2 files kept in `.ecad/backup-before-format-3`; older
  versions refuse format 3; never downgraded; untouched format 2 projects not rewritten;
  transactional and crash-safe (staged backup, one rename, then the journalled commit);
  approvals not reused across it (the committed revision changes).
- **D46, Verify and Replace** are person-controlled classes with no unattended automation:
  only a person verifies or completes; assistants propose replacements, never approve or apply
  them; the approval shows the actual mapping and findings; an accepted incompatible draft
  never releases; AI0's boundaries unchanged.
- **D47, direct catalogue imports fail closed:** conflicts decided explicitly, nothing
  overwritten silently, the confirmation bound to the exact plan, reports and records kept,
  rollback and undo preserved.

**Resolutions and regressions** (acceptance tests in `tests/acceptance/tests/library.rs`):

| Finding | What changed | Regressions |
| --- | --- | --- |
| F01 references | `catalogue::resolve_product` everywhere (project and libraries, query, edit, replace, take, CLI, MCP): every reading collected and deduplicated, ambiguity and `id:` collisions refused, no fall-through past an ambiguous preferred library, `lib:<library>/<ref>`, maker-qualified labels, duplicate library names and unopenable libraries handled | `f01_references_collect_every_reading_and_refuse_ambiguity_everywhere` |
| F02 compatibility | Missing or unparsed ratings are findings; `Device.selection` records product, definition and accepted findings; `incompatible-selection` check and release blocker, re-evaluated on every check; person's mapping validated (exists, role, unique); wired terminals can't be accepted unmatched | `f02_compatibility_needs_the_data_and_an_accepted_draft_never_releases`, `f02_reconciliation_needs_a_real_target_and_wired_terminals_stay_flagged` |
| F03 bypasses | `Project::product_consequences`; `refresh_product` → Replace; `revise_product`, `remove_device_product` (Replace); `edit_product`/`add_device_product` refuse consequences; change sets gain Replace from their effect; automation refuses; the Session's old part controls (`AddPart`, `UpdatePart`, `PartSize`, `PartContacts`, `RemovePart`, device part edits) go through `product_commands`: previewed with mapping, findings and safety, `ConfirmProductChange { confirm_safety }`; unmatched terminals computed from patterns | `f03_consequential_product_changes_are_reviewed_on_every_path`, `f03_the_app_s_old_part_controls_preview_consequential_changes_with_their_safety_impact`; existing safety test now uses `revise_product` for a classification change (on purpose) |
| F04 worker (completed by "F04 security correction" below) | Rewritten `ecad_exchange::worker`: no production in-process parse; Linux containment (rlimits AS 3 GiB, CPU, FSIZE 0, CORE 0, NPROC 0, NOFILE 8; Landlock ABI 4 over all filesystem and TCP access, fully enforced or refused); empty environment; one deadline; kill and reap before joining; capped reply (320 MB); aggregate bounds (5 M cells, 64 MB text); streaming parent admission (`zipsafe::scan`); debug-only misbehaviour hooks; workbook import refused on Windows and macOS. Acceptance uses a real worker binary (`tests/acceptance/src/bin/table-worker.rs`); MCP starts its own | `crates/ecad-cli/tests/worker.rs` (hang, never reads, flood, out-of-bounds reply, crash, Linux containment probe: no file read or write, no TCP, no exec; hostile sparse sheet and garbage in the worker; refusal elsewhere); `zipsafe` scan test (DTD split across chunks) |
| F05 storage | Every managed library and object path guarded (links, reparse points, non-plain files refused), exclusive temporary files, quarantine validated; `Change` bound to library id, generation and manifest digest; references, aliases, manufacturers, source keys validated before publishing; `ecad library add --expect` bound to library, product bytes and asset contents | `library::tests::changes_are_bound_to_the_exact_library_and_manifest_reviewed`, `links_and_odd_files_in_a_library_are_refused` (Unix); CLI `a_library_is_created_…` (stale product refused) |
| F06 imports | `ImportReview`: exact plan, commands, impact, project state, source digest; stale decisions and confirmations refused; safety shown and confirmed; reports (`RecordKind::Import`: applied, unchanged, cancelled, refused) written with the next save | `f06_a_direct_import_applies_exactly_what_was_previewed_and_is_reported` |
| F07 verification | Used products everywhere; no provenance never verification; safety data always required; `VerificationPolicy` and `set_verification_policy` (Verify, not MCP); completion bound to the definition hash; records and packages bring none | `f07_verification_covers_every_used_product_and_no_record_brings_its_own`; conveyor tests updated on purpose (below) |
| F08 objects | Hash over the canonical closure; closure loaded to a fixed point; pinned revisions validated (identity, damage); missing objects refuse exact applies and automation | `f08_the_content_hash_is_the_referenced_closure_through_refresh_reopen_and_undo` |
| F09 authoring | Session `CreateLibrary`, `LibraryProduct` (create, edit, verify), `LibraryImport` with conflicts, each previewed and committed against generation and digest; the app's Library authoring panel; `link_panel_products` (PanelItem number → ProductId, ambiguity refused, geometry kept); BOM and cut list by id | `f09_libraries_are_authored_in_the_app_and_layout_items_migrate_to_product_ids` |
| Format 3 | `written_format`, `backup_before_format_3`, `format_3_note` | `ecad-project` `format_3_only_with_m9_data_with_a_backup_never_downgraded` (no rewrite of format 2, upgrade with backup, interrupted migration, revision change, no downgrade, format 4 refused) |

**Tests changed on purpose** (no acceptance criterion weakened):

- The conveyor's two safety devices (`-S0` EX-ES-2NC, `-K3` EX-SR-2CH) carry legacy product
  data without provenance. Under F07 that data is unverified and blocks release, so
  `checks_find_nothing` now expects exactly those two `unverified-data` warnings,
  `release_validation_is_one_policy_for_every_path` expects exactly those products'
  verification blockers besides the check errors, and the structure tests ignore only those
  two findings. The smoke benchmark baseline's `findings` counts change accordingly (conveyor
  0 → 2, synthetic 0 → 8; content hashes unchanged).
- The generic-to-commercial acceptance verifies those two products too before release.
- CI's `ecad check out/conveyor --strict` step now expects exactly those two warnings (and
  the failing exit `--strict` gives for them) and nothing else.
- `two_makers_products_with_one_number_save_and_load_by_id` expects format 2 (no M9 data).
- `ConfirmProductChange` takes `confirm_safety`; `commit_products` takes the library.

**Local validation** (rustc 1.97; CI uses 1.100.1, which can't be downloaded here):
`cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test
--workspace` (all targets pass), the official MCP client check and its desktop approval test
pass. Windows can't be built here; the Windows paths are compile-checked by CI's Windows
jobs, and their behaviour (workbook refusal, CSV fallback) is in the tests above.

**Benchmarks** (local, valgrind instructions, release build; same machine):

| Measure | M8 main | M9 (b9527f9) | Corrected M9 |
| --- | --- | --- | --- |
| open | 13,997,353 | 14,281,445 | 14,064,168 |
| save | 32,472,240 | 32,463,638 | 32,785,437 (+1.0% vs M8: the format decision reads `project.json`) |
| check | 29,398,148 | 29,800,657 | 29,630,852 (the per-device scans of the library checks now done once) |
| edit | — | — | 29,660,579 |
| hash | 22,399,453 | 22,574,972 | 22,409,103 |

Allocations: open 13,581 blocks (13,579 M8), save 12,208 (12,020 M8). The instruction tool
warns that save is 11% over the AI0-era baseline file, as it was for M8 already; it is not a
regression of this cycle. Smoke suite counts match the updated baseline. Large catalogue,
full size (50,000 products): commit 34.2 s (was 37 s), reopen 1.3 s, re-plan 1.9 s, verify
3.2 s, peak 1.09 GB (was 1.07 GB).

**Limitations:**

- (Superseded by D48 and "F04 security correction" below: Excel imports contained on Windows
  too.) Excel import was refused on Windows and macOS at `7073842`.
- Landlock needs Linux 6.7+ (ABI 4) enabled in the kernel; elsewhere on Linux the worker
  refuses and workbook import fails closed.
- Library authoring in the app is a minimal form (create, edit a field, verify, import), not
  a product editor; no geometry (C2).
- Packages still aren't signed; real manufacturer files still not validated here.
- #39 (qualified Legion benchmark) and #51 (save profiling) remain open.

**Final head and CI:** see the PR #53 comment for this cycle (exact head, six job results).

## F04 security correction (D48)

Focused follow-up review of `7073842` ([review](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/53#issuecomment-7257941641)):
Excel import had to be natively contained on Windows too, Landlock's TCP rules were not
network isolation on Linux, `RLIMIT_NPROC` doesn't stop privileged process creation, and the
supervisor could accept a reply from a failed worker or block on a pipe join.

**Owner decision D48** (29 Nov 2026; PLATFORM-ARCHITECTURE decision record, ROADMAP): native,
isolated Excel import is mandatory on Windows and Linux; a narrowly scoped isolation adapter
may use `unsafe`; the workspace-wide prohibition stays elsewhere; maintained safe wrappers and
official OS APIs preferred; macOS native Excel deferred; unsupported formats refused; CSV
everywhere; no WSL, VM, Windows Sandbox or administrator rights; M9 not acceptable until F04 is
resolved and validated. AGENTS.md records the one exception.

**Design and threat model:** docs/LIBRARY.md "Workbook worker isolation".

**New crate `crates/ecad-isolation`** (the platform adapter): `spawn`, `contain_self`,
`Process` (try_wait, bounded kill), `Limits`; safe interface, no raw handle leaves it.

- `linux.rs`, over `landlock` 0.4, `rlimit` 0.10 and `seccompiler` 0.5 (rust-vmm,
  maintained; it sets `no_new_privs` and installs the BPF): set-uid refusal, inherited
  descriptor refusal, resource limits read back, Landlock ABI 4 fully enforced, three
  descriptors, a seccomp **allowlist** (default `EPERM`). `unsafe` in two places:
  `close_inherited_descriptors` (a `pre_exec` closure making only async-signal-safe
  `close_range`/`close` system calls in the child before exec) and `raw_probes` (debug
  builds only: raw system calls with integer arguments to show the filter refuses calls the
  standard library has no safe wrapper for). Worker admission is gated atomically via RAII
  permits (max 32 in-flight), a single persistent named reaper (`ecad-reaper`), and
  fail-closed handling on pending deferred reaps or reaper exit.
- `windows.rs`, the workspace's one `unsafe` module, over `windows-sys` 0.61 (Microsoft):
  AppContainer profile and SID (`CreateAppContainerProfile`,
  `DeriveAppContainerSidFromAppContainerName`, freed with `FreeSid`), the program's ACL
  (`GetNamedSecurityInfoW`, `SetEntriesInAclW`, `SetNamedSecurityInfoW`, `LocalFree`), job
  object (`CreateJobObjectW`, `SetInformationJobObject`, `TerminateJobObject`,
  `AssignProcessToJobObject`, `IsProcessInJob`, `QueryInformationJobObject`), pipes
  (`CreatePipe`, `SetHandleInformation`), the attribute list
  (`Initialize/Update/DeleteProcThreadAttributeList`), `CreateProcessW` suspended,
  `ResumeThread`, `TerminateProcess`, token checks (`OpenProcessToken`,
  `GetTokenInformation`), `WaitForSingleObject`, `GetExitCodeProcess`,
  `GetSystemDirectoryW`, `GetLastError`, `IsValidSid`, and independent LPAC verification via
  `DuplicateToken` (`SecurityIdentification`), `CreateWellKnownSid` (`WinBuiltinAnyPackageSid`),
  `InitializeSecurityDescriptor`, `SetSecurityDescriptorOwner`/`Group`/`Dacl`, and
  `AccessCheck` (positive control on `[user, package]` allowed; discriminator on
  `[user, ALL APPLICATION PACKAGES]` denied with `ERROR_ACCESS_DENIED`); test helpers (debug builds) `DuplicateHandle`,
  `CompareObjectHandles`, `CreateNamedPipeW`. Every block has a `SAFETY:` comment and one
  operation (`clippy::undocumented_unsafe_blocks`, `multiple_unsafe_ops_per_block` denied);
  every handle, SID, ACL and attribute list is owned by a guard (`Handle`, `Sid`, `Local`,
  `Attributes`) released on every path; every return value checked. The crate's own lint
  table denies `unsafe_code` and allows it on that module only.
- `ecad-table-worker`, a dedicated worker program (in `ecad-cli`), shipped beside the
  programs and preferred by `use_own_worker`; the Windows build artifact includes it.
- `ecad-exchange/src/worker.rs`: the supervisor rewritten on `ecad-isolation` (one deadline,
  cancellation, exit-before-accept, bounded kill and reap, bounded joins with a counter of
  detached threads), and debug-only misbehaviour hooks run **after** containment.

**Regressions (each run on the real OS):** `crates/ecad-cli/tests/worker.rs`,
`worker_leaks.rs` (explicitly accounts for the single `ecad-reaper` thread after warm-up),
`worker_concurrent_leaks.rs` (2 waves of 6 concurrent mixed failures/cancellations),
`ecad-isolation` Linux admission/reaper unit tests (`admission_bounds_in_flight_workers_and_releases_on_drop`,
`deferred_reaping_atomically_blocks_concurrent_admissions_until_reaped`, `reaper_failure_fails_closed`)
and Windows LPAC token tests (`real_lpac_token_passes_and_ordinary_appcontainer_is_refused`,
`non_appcontainer_and_invalid_token_are_refused`); acceptance `f04_a_workbook_the_worker_refuses_changes_no_project_and_saves_nothing`
and the worker-refused workbook in `m9_hostile_files_and_faults_change_nothing`.

| Requirement | Test | Linux | Windows |
| --- | --- | --- | --- |
| Legitimate `.xlsx` parses contained | `a_legitimate_workbook_parses_in_the_contained_worker`; acceptance Excel source | pass | pass (less privileged AppContainer) |
| `.xlsm` parses, macros never run | `a_macro_workbook_parses_and_its_macros_are_never_run` | pass | pass |
| Containment failure refused (worker side, parent side) | `a_worker_that_cant_be_contained_is_refused_on_both_sides` | pass | pass (never resumed) |
| No worker configured | `without_a_worker_a_workbook_is_refused` | pass | pass |
| Reads of controlled files, directory listing, user profile | probe `read-file`, `list-dir`, `user-profile` | EPERM | access denied |
| Writes | probe `write-file` (and the fixture checked untouched) | EPERM | access denied |
| TCP, UDP | probes `tcp-connect`, `tcp-listen`, `udp-send`, `udp-socket`; fixtures receive nothing | EPERM | Winsock can't start (10107) |
| Local IPC | Unix and abstract sockets, System V msg/shm/sem, `pipe`, `memfd`, netlink; named pipe | EPERM | access denied |
| Child processes | `spawn-process`, `spawn-process-direct`, `fork`, `spawn-thread`; `ptrace`, `kill` parent | EPERM | blocked (error 367, child-process policy) |
| Inherited descriptors / handles | `on_linux_an_inherited_descriptor_is_refused` (fd 5 via a shell: the worker refuses); `on_linux_a_parent_s_inherited_descriptor_never_reaches_the_worker` (the parent's fd 7: closed before exec, the import works); `dup`; `on_windows_no_handle_beyond_the_pipes_is_inherited` (checked from the parent) | refused | not inherited |
| Memory exhaustion | `memory_is_limited_by_the_operating_system` (512 MB limit) | 448 MB reserved, then refused | 480 MB, then refused |
| CPU exhaustion | `cpu_time_is_limited_by_the_operating_system` (1 s limit) | killed at 1.0 s (SIGKILL) | killed at 5–7 s (job time limit, checked periodically; 0xC0000044) |
| Hung worker, never reads, excessive output | `a_hung_worker…`, `a_worker_that_never_reads…`, `excessive_output…` | killed at the deadline | same |
| Malformed and out-of-bounds replies | `malformed_and_out_of_bounds_replies_are_refused` | refused | refused |
| Crash | `a_crash_costs_only_the_import` | refused | refused |
| Valid reply then hang / then failure | `a_valid_reply_from_a_worker_that_then_hangs_or_fails_is_refused` | refused | refused |
| Cancellation | `cancelling_stops_the_worker_at_once` | < 1 s | < 1 s |
| Repeated and concurrent failures leak nothing | `repeated_timeouts_and_cancellations_leak_nothing` (20 sequential failures); `concurrent_failures_leak_nothing` (12 concurrent failures) | 0 detached threads, thread count matches warm-up baseline (1 `ecad-reaper` thread), no child or zombie | 0 detached threads |
| Hostile workbooks in the worker | `hostile_workbooks_are_refused_in_the_worker`; acceptance hostile set | refused | refused |
| No engineering write after a failed import | acceptance `f04_…`, hostile set | pass | pass |

Windows validation ran on GitHub's hosted Windows Server runner (rustc 1.100.1) on a scratch
branch, then in the PR's final checks; it isn't available locally (no Windows machine or
target here) and cross-compilation is not taken as evidence. The hosted runner's account is an
elevated administrator, so the "no administrator rights" property rests on the APIs used
(per-user AppContainer profiles, no privilege requested), not on a run as a standard user;
the AppContainer token is the same either way.

Found on the way and fixed: hosted Linux runs passed the build tool's job-server pipes
(without close-on-exec) to the worker, which refused them: the child now closes every
descriptor above stderr before exec (`on_linux_a_parent_s_inherited_descriptor_never_reaches_the_worker`);
concurrent first registrations of the AppContainer profile raced (`ERROR_FILE_NOT_FOUND`),
so setup is serialised; the release build referenced the debug-only probes; a console host is a second process (the job's one-process limit
failed DLL initialisation), so the worker starts without a console (`DETACHED_PROCESS`);
AppContainer creation needs the profile location variables in the environment block; a plain
AppContainer keeps Winsock (sockets open, traffic only filtered), so the less privileged one
is required, with no fallback; the worker's strict handle checks crash on a query of an
invalid handle, so handle leakage is checked from the parent.

**Supported:** `.xlsx`, `.xlsm` on Windows 10 1703+ and Linux 6.7+ (Landlock ABI 4 enabled)
on x86-64 and AArch64; CSV everywhere; `.xls`, `.xlsb`, `.ods` refused; workbooks on macOS
refused.

**Local validation on Legion (30 Nov 2026)** (`mircea-gitmachine`, Linux `7.0.0-44-generic`,
`rustc 1.100.1`, AMD Ryzen 7 5800H): `cargo fmt --all --check`,
`cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`
(48 suites: 455 passed, 0 failed, 3 ignored), `ecad-cli --test worker` (17/17 passed, all 25
Linux containment probes refused with `EPERM`, memory capped at 448/512 MB, CPU killed at
1.001 s), 5 consecutive stress iterations of `ecad-isolation` + `worker_leaks` +
`worker_concurrent_leaks`, `ecad-acceptance` `conveyor` (19/19) & `library` (18/18), official
MCP client check (`protocol 2025-11-25`) and desktop approval test, and `ecad-bench` `--release`
smoke suite (counts match baseline; `catalogue --size smoke` 2000 products / 4000 objects /
52,204 KiB peak; `measure-open conveyor` 8,232 KiB peak, ~1.68 ms warm). Cross-target
`cargo clippy -p ecad-isolation --tests --target x86_64-pc-windows-gnu --locked -- -D warnings`
passed (sanity check only; Windows runtime validation is via hosted `windows-latest` CI).

**Limitations and technical debt:**

- The Windows CPU limit is enforced by the job's periodic accounting (stopped within
  seconds, not at the exact limit); the deadline (120 s) bounds the rest.
- On Windows, LPAC verification relies on `DuplicateToken` (`SecurityIdentification`) +
  `AccessCheck` differentiating `[user, package]` (allowed) from
  `[user, ALL APPLICATION PACKAGES]` (denied), because `GetTokenInformation(TokenIsLessPrivilegedAppContainer)`
  returns Windows error 87 from user mode.
- The AppContainer profile `ElectricStudio.TableWorker` stays registered per user (Windows
  keeps profiles; no data is in it).
- The DXF/DWG underlay worker (`ecad-view`, CADCraft) still uses the older, uncontained
  pattern; moving it onto `ecad-isolation` is follow-on work outside M9.
- macOS: workbooks refused (deferred by D48).
- #39 (qualified Legion benchmark) and #51 (save profiling) remain open.

## M9 final acceptance (30 Nov 2026)

Owner authorized merge, formal acceptance, superseded PR closure and S1. Independent focused review of the correction at `40e774f1e6660b4057da84e422db12d69ab5cc94` inspected the diff and confirmed the actual hosted job logs execute the LPAC positive/ordinary AppContainer negative and invalid-token tests, real contained Excel import, Linux admission/reaping, sequential and concurrent leak tests and hostile workbook acceptance. All six jobs succeeded: [CI](https://github.com/kandyman991/ELECTRIC_STUDIO/actions/runs/46381850258), [Windows build](https://github.com/kandyman991/ELECTRIC_STUDIO/actions/runs/46381850218). Gemini reported full Legion local validation (455 passed, 0 failed, 3 ignored) and five consecutive stress runs; hosted Linux and Windows results independently confirmed. [Developer evidence](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/53#issuecomment-7273188972).

PR #53 merged with expected-head guard at `e56bb67af4256da4888e7c5c6b95b4b4fe32a5fe`. M9 accepted; PR #32 closed without merging. No S1 implementation has started. Standard-user Windows desktop execution, real manufacturer catalogues and manual desktop acceptance remain unverified; existing D48 platform limits apply. #39 qualified Legion benchmark (not run) and #51 save/history profiling remain pre-release follow-ups. This is milestone acceptance, not production release or electrical safety certification.

**S1 authorized:** baselines, engineering states, modification packages and change impact; archive/restore and object integrity, exact revision approval, installed versus released state and retrofit acceptance as specified in ROADMAP. Maintain stable identifiers, transactional writes and AI0 authority. Use milestone-based independent review; no unrelated redesign.

## S1 implementation (PR #54, initial implementation evidence)

Branch `s1-engineering-lifecycle` from accepted main `fffcc2d`. One PR, slices S1a–S1g.
The following records the original implementation before independent review; see the correction
checkpoint and final acceptance below. Issues #39 and #51 stay open.

### What was built

| Slice | Where | What |
| --- | --- | --- |
| S1a baselines | `ecad_project::lifecycle` | `baselines/<id>.json` records (kind draft/released/as-built/revision/package snapshot, provenance, files, referenced objects, issued documents, installed-from, deviations, approval) with contents in `objects/`. Staged objects first, record committed through the journal with the manifest. Verify, load (refused when incomplete), issued documents as issued, restore into the working project (`lifecycle::restore_baseline`) |
| S1b packages | `ecad_project::lifecycle`, `ecad_editor::lifecycle` | `modifications/<id>.json`; open (one at a time), approve (exact revision and comparison digest), invalidation in the same commit as any later engineering change, release, cancel (snapshot, back to base), reopen (three-way by stable id, conflicts refused), recovery through the journal |
| The gate | `state::commit` → `lifecycle::gate` | Once an as-built exists, every engineering commit (app save, `ecad apply`, `--apply`, imports, reconciliation) needs the open package; lifecycle transitions are marked and pass. The desktop editor closes engineering edits until a package is open (`Editor::set_locked`); viewing, checking, exporting, preferences unaffected |
| S1c installed vs released | `lifecycle::confirm_installation` | The as-built is the exact released baseline (id and record hash) plus reviewed deviations (a change set lowered against the release, hash bound), never the working project; a later revision stays pending, its package rebased; deviations applied to the working project or reported for reconciliation |
| S1d change report | `ecad_editor::report` on `change::compare` | Equipment (added/removed/replaced/modified/relabelled), products, terminal reconciliation, connectivity (added/removed/rewired wires, joined/split potentials), drawings, reports, physical work, safety, checks, pending installation, issued documents to reissue; text, CSV, JSON; `ecad change-report --since [--to]` |
| S1e archive and objects | `ecad_exchange::archive`, `ecad_editor::archive`, `lifecycle::{roots, plan_cleanup, cleanup}` | ZIP with manifest; admitted through `zipsafe` limits (1 GiB file, 200 000 entries, 96 MiB entry, 2 GiB total, 500:1 ratio); every entry exactly as listed; staging folder verified (manifest clean, every baseline complete, every object intact) before rename. Missing/damaged objects with what needs them; quarantine; cleanup of unreferenced objects past a grace period, plan recomputed under the lock, roots never deleted |
| S1f interfaces | registry `lifecycle` (class `Lifecycle`), CLI `lifecycle.rs`, MCP queries, `session/lifecycle.rs`, app *Engineering states* window | Queries for every client; lifecycle operations never lowered into change sets, never MCP tools, refused for assistants; CLI may make draft baselines, open a package, archive, restore, verify and clean up; approval, release, installation, cancel and reopen only in the app, each reviewed then confirmed against the reviewed revision |
| S1g acceptance | `tests/acceptance/tests/lifecycle.rs`, `crates/ecad-cli/tests/cli.rs`, `ecad-project` and `ecad-exchange` unit tests | Below |

### Acceptance evidence (ROADMAP S1)

| Criterion | Evidence |
| --- | --- |
| Staged retrofit fixture with existing devices, products and explicit operations: baseline, reopen, add devices, compare, report, undo; stability checks | `the_cumulative_retrofit_lifecycle` 1–7 (every unrelated device, drawing, wire, terminal, page and layout item compared by id); undo/redo inside a package in `every_interface_…` |
| Package proposed → approved → released; as-built unchanged until marked installed | cumulative 8–10: `latest_as_built` still the original after release; `awaiting_installation` lists the revision |
| Objects added show *not installed yet* | cumulative 7 and 12 (`report.pending`), `installation_status` query |
| `-Q1` replacement keeps id, tag, terminals, drawings, wires, position; reported *replace* | cumulative 5 and 7 |
| `-Q1` replaced by a product missing its auxiliary terminal: terminal and wire unmatched, nothing dropped until a person decides | `an_incompatible_replacement_…`: same terminals (flagged `unreconciled`), wires, undrawn wires and drawings; reconciliation lines with the wires; accepting a wired terminal refused; release gate refuses |
| Removing and re-adding is removal plus addition with a new tag | `an_incompatible_replacement_…` (`-B2` removed, a new device added; no *replaced*) |
| Crash during baseline creation: none or complete | cumulative 14 (before the journal; during object writes); `ecad-project` `a_baseline_interrupted_at_any_step_…` (every store step, both outcomes) |
| Cancel (back to as-built, kept cancelled), reopen (reapplied), survives a crash as open | cumulative 13–14; `tampered_…` (interrupted cancel: nothing published, still open) |
| A change with no package after as-built waits for a person to open one in one step; viewing, searching, printing, panel layout need no package | cumulative (refused, folder byte-identical; queries, checks, reports untouched); `every_interface_…` (session: edit refused with the reason, `OpenPackage` one event, then applied) |
| Approve, then one more wire: approval invalidated, back to proposed | cumulative 9 (event names the change record); `ecad-project` `an_approved_package_is_invalidated_in_the_same_commit…` |
| Release needs a valid approval and the common release gate; release marks nothing installed | cumulative 9–10; `an_incompatible_replacement_…` (gate) |
| Release A, edit B, confirm A plus confirmed deviations: as-built excludes B, B pending | cumulative 11–12 (wrong hash, assistant and CLI refused; deviation in the as-built and the working project; B rebased) |
| Crash recovery preserves the released reference and confirmation | `tampered_…` (interrupted installation: no as-built, release still awaiting; then confirmed once, twice refused); journal unit test |
| `ecad archive` then `ecad restore`: identical, every object verified | cumulative 15 (byte for byte, except unreferenced objects and the pre-format-3 backup); CLI test |
| Removed object reported missing with what needs it; corrupted quarantined; cleanup removes an orphan, never a referenced object | cumulative 16 (forged plan naming every root deletes none; grace period); CLI test |
| Adversarial: stale approvals, tampering, missing objects, interrupted writes, unauthorized operations, conflicting changes, deletion of referenced objects | `tampered_records_stale_reviews_conflicts_and_interruptions_are_refused`, `every_interface_…`, `ecad-exchange` `an_archive_round_trips_and_every_tampering_is_refused`, hostile archive (traversal) and partial archive restores refused with nothing written |

### Validation (original implementation, local Linux, rustc 1.97.0)

- `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace`: 463 passed, 0 failed, 3 ignored (M9: 455; S1 adds 8 tests).
  Includes the conveyor, M9 library, AI0 engineering and registry, golden drawings,
  persistence fault injection and worker tests.
- Official MCP client (Python SDK 2.3.0) `check.py` and the pilot approval step: pass.
- Benchmarks: see "S1 performance".

### S1 performance

Same sandbox, same toolchain (rustc 1.97.0), release builds of accepted M9 main (`fffcc2d`,
built in a separate worktree) and of S1, conveyor workloads:

| Workload | Instructions M9 → S1 | Allocation blocks M9 → S1 |
| --- | --- | --- |
| open | 14 062 432 → 14 074 783 (+0.09%) | 13 581 → 13 593 (+12) |
| save | 32 785 737 → 32 808 681 (+0.07%) | 12 208 → 12 250 (+42) |
| edit | 29 655 718 → 29 685 567 (+0.10%) | 35 160 → 35 160 |
| check | 29 636 074 → 29 757 980 (+0.41%, code unchanged: layout) | 35 158 → 35 158 |
| netlist, hash, render, pdf | within ±0.01% | unchanged |

- The commit gate reads nothing in a project without baseline records (it answers from the
  committed manifest the commit already verified); recovery and verification look in two more
  workflow folders (`baselines/`, `modifications/`): the few extra allocations above.
- `ecad-bench suite --size smoke` counts match `bench/baseline-smoke.json` exactly. Both M9 and
  S1 measure `save` about 11% above `bench/instructions-conveyor.json` in this sandbox, so the
  committed reference is not refreshed (the change is the environment's, not S1's).
- Baseline creation, release (with issued reports and PDF), archive and restore are new
  operations without a committed benchmark; on the conveyor they complete within the
  acceptance test's seconds in a debug build. Qualified timing remains #39.

### Security and crash-recovery assumptions

- Records are workflow files under the committed manifest: changed, missing or added ones are
  refused wherever read (D43). Anyone able to rewrite records, objects and the manifest
  together defeats detection (D31, unchanged).
- Actors are assigned by trusted code; the app's person is the OS user (no enterprise
  authentication, as in AI0).
- Archives are untrusted input: admitted in memory within fixed limits (an archive is held
  whole, up to 1 GiB), never extracted outside a new staging folder, verified before use.
  Restore is in-process (ZIP and JSON only; no third-party format parser).
- Every transition is one journalled commit; durable objects are written and synced before any
  record names them, so an interruption leaves unreferenced objects at most (listed; cleaned
  only explicitly, after a grace period).

### Limitations

- Restoring a baseline into the working project is an operation (`lifecycle::restore_baseline`,
  a person's) without a button in the app yet; the app offers cancel, which restores the base.
- Deviations are entered as registry operations (JSON) in the app; no dedicated editor.
- Issued documents are the CSV reports and the drawings PDF; DXF/DWG and the TIA table are not
  stored with releases yet (M14 adds generated documentation pages; with a documentation set
  the TIA tag table is issued as `documentation/tia-tags.csv`).
- The as-built of a deviation that conflicts with a later revision being edited is correct; the
  working project is then reported for reconciliation in the open package, not merged.
- Reopen conflicts are per entity (a device, a wire, a page): two compatible edits to different
  fields of the same entity are reported as a conflict, never merged silently.
- Change-report wording is English text, as other reports; M14 makes it a generated page
  (labels translatable).
- Desktop UI is functional, not polished; manual desktop acceptance on Windows remains
  unverified, as for M9. #39 and #51 remain pre-release follow-ups.

### Decisions

None requested: D26–D29, D36, D38, D40 and D43 decide S1. Implementation notes for the
reviewer are in PLATFORM-ARCHITECTURE.md "S1 implementation notes" (one record per package
instead of one `modifications.json`, the gate in the commit path, the package base, three-way
reopen).


## S1 independent review correction checkpoint

At the correction checkpoint, PR #54 remained open and S1 was not yet accepted. The independent
review of `f080558` identified F01–F09. The corrective source and regression tests were submitted
together in `81837be`; the owner explicitly authorized hosted CI-only validation. No local
compilation, formatting check or test execution of the corrections is claimed.

- F01/F04: commissioning uses a three-way comparison with the exact released snapshot; a
  conflicting or invalid merge leaves the entire working state unchanged and reports the
  need to reconcile, while the actual installed snapshot and approval invalidation are recorded
  atomically. Nonconflicting changes are merged. A later package is returned to proposed.
- F02/F05: only the exact active release reference is eligible. A confirmed newer release
  supersedes older candidates, and a released predecessor cannot be reopened while a newer
  release awaits installation. No implicit rollback of installed state.
- F03/F09: person-controlled operations require the engineering revision plus the digest of
  baseline and package records; checks run under the transaction lock. Editor changes since
  preview invalidate the confirmation. The package comparison is checked again for release.
- F06: unique exclusive archive temporary files, no-clobber publication, unique restore staging,
  destination checks and directory synchronization. An existing archive must be explicitly
  removed or a different filename chosen.
- F07: baseline verification reconstructs engineering snapshots and their transitive object
  closure, checks lifecycle references and content digests for archive admission, and refuses
  unsafe cleanup when required objects are missing.
- F08: the same three-way conflict rules apply to underlay additions, changes and removals.

Regression cases are in `tests/acceptance/tests/lifecycle.rs` (s1_f01_f04 through s1_f09);
the existing cumulative retrofit and authority tests now use the exact review token.
The correction checkpoint is complete; see the final acceptance below.

## S1 final acceptance (30 Nov 2026)

Owner authorized merge of PR #54 at exact head `7963ee35161c45234374d4b3df5a0364232902e5` and formal S1 acceptance. Independent milestone review of `f080558` identified F01–F09; the corrective commit `81837be` addressed them in one cycle. CI #1183 passed both platform test suites, MCP, benchmarks and Windows build but failed rustfmt. The follow-up `7963ee3` applied the four exact rustfmt corrections only; no tests, behavior or CI safeguards were changed.

The final exact-head checkpoint passed all six jobs: [CI](https://github.com/kandyman991/ELECTRIC_STUDIO/actions/runs/46434929751) and [Windows build](https://github.com/kandyman991/ELECTRIC_STUDIO/actions/runs/46434930345). Both Ubuntu and Windows job logs were inspected and confirmed execution of all seven new corrective regression tests covering F01–F09, the cumulative conveyor retrofit, person-controlled authority, tampered records, stale reviews and interrupted transactions. Formatting and Clippy also passed. All nine findings are closed for milestone acceptance. Original local implementation measurements above do not constitute local validation of the corrective commits; the final checkpoint is hosted CI under the owner-authorized exception.

PR #54 merged with expected-head guard at `0005f0ca58df4b3b52321f5f39dfef7edbc02dae`. **S1 formally accepted.** D26–D29, D36, D38, D40 and D43 retained; no new architecture decisions. Existing limitations remain, including manual Windows desktop acceptance, no dedicated commissioning-deviation editor or baseline-restore button, and incomplete issued-document coverage. Qualified Legion performance [#39](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/39) and save/history profiling [#51](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/51) remain outstanding before production release. Milestone acceptance is not production release or electrical safety certification.

**Next milestone: S2 (D44), section-scoped numbering.** The owner subsequently authorized S2 completion. PR #55 is in development; project-wide numbering remains the default. No M11/M12 implementation authorized.

### S2 follow-up to independent review

- Drawing labels record their qualification on the device. Migration preserves existing short labels. When a new or explicitly renamed device would duplicate an existing short label, the incoming device uses its full designation. It keeps that convention on deletion of the other device, reopen and policy migration. Early format 4 files with implicit duplicate qualification retain both printed labels when loaded. Reference resolution still requires a full designation or UUID when the raw tag is ambiguous.
- The desktop symbol palette has a **Place in** section selector. New equipment allocates directly in the selected section. Root placement and node names retain their existing behavior. Reassigning a qualified device uses the existing relabelling and safety preview.
- Scoped retirement validates section identity and tag syntax on edit and load. Diagnostics, selectors and endpoint descriptions use unambiguous references. Drawing and panel exports use stable labels, while engineering CSVs use full designations.
- `structure_review` covers direct desktop placement, repeated section allocation, device and page deletion, section reassignment and confirmation, render stability, DXF and CSV, diagnostics, retirement, persistence, the registry and MCP. The CLI integration suite checks ambiguity through the executable. The lifecycle suite exercises the migration backup, package gate, approval invalidation, retained as-built baseline and archive restore.
- Drawing-label lookup uses the device record and, for full labels, its section and location paths. It no longer scans the device collection. Use `ecad-bench run scoped render --size full` and `ecad-bench run scoped check --size full` for repeated conveyor tags across functional sections. The established CI benchmark fixtures remain the default.

S2 was subsequently merged and formally accepted; see the record below.

### S2 final acceptance — 1 December 2026

Exact reviewed head `d430159192b2f68c0b518af7845570ed29267ff4`, identical
source tree at merged main base `bcdd5c50482900a3a294aadce1bd7f86ff63689e`.
All six hosted jobs passed. Ubuntu and Windows logs confirm the scoped allocation,
stable drawing labels, retirement validation, direct desktop placement and deletion,
migration, ambiguity refusal, lifecycle and archive tests. F01–F06 closed.
[Formal acceptance](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/55#issuecomment-7302773057).

The Legion release benchmark at the exact S2 head completed both scoped full workloads
(10 iterations each, 800 devices, 240 pages, 3,640 drawings, 4,680 terminals, 3,880 wires).
Matching content hash `sha256:bdba41dba68831c02e15ef6edc272a98d4338d7537445b465d964dc279e04187`.
Render median 9.472 s, 260,105 primitives, peak 52,808 KiB; check median 5.211 s,
zero errors, 860 findings, peak 50,948 KiB. These are scoped observations, not qualified
hardware performance acceptance; other development work was active. #39 and #51 remain
mandatory pre-release follow-ups. No manual interactive Windows acceptance or actual M12
template engine validation is claimed. S2 formally accepted; M11 authorized.
