# M16 functional modules: review evidence

Status: **implemented and locally validated; hosted CI on the PR's exact head is reported in
the PR conversation; not formally accepted.** M16 stops at the independent milestone review
boundary. Production gates [#39](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/39),
[#51](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/51) and
[#61](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/61) remain open; nothing here
waives C1/C2, the manufacturing-release policy, mechanical BOM reconciliation, layout
diagnostics, cable routing limits, Windows desktop acceptance, Legion benchmarks or
large-project scalability. M16 does not make the product production-ready.

Branch `m16-functional-modules` from main `973a24d` (M15 accepted at `dea64d15`, acceptance
docs `973a24d`). User guide: [FUNCTIONAL-MODULES.md](FUNCTIONAL-MODULES.md).

## 1. Scope

| Part | Delivered |
|---|---|
| M16A model | `ecad_model::modules`: `Definition` (namespaced name, revision, title; typed `Parameter`s with unit dimension, choices and bounds; `Interface`s; `SectionDecl`s; `RequirementDecl`s with parameter, fixed or derived sources; `Circuit`s pinning `TemplateRef {name, revision, digest}` with parameter mappings, port `Binding`s to interfaces or to another circuit's terminal or node, and device–requirement links), `Resolved` (definition + pinned templates), `Instance` (identity, digest, definition, templates, effective `Configuration`). No scripting, no expressions, no connectivity of its own: connectivity is the M12 templates' and the bindings'. |
| M16B library | `ecad_project::module_library`: one immutable `<name>@<revision>.json` per revision; `publish` (admission, no replacement), `list` (rejected entries reported), `load`, `assemble` (resolve a bare definition's pinned templates from a circuit library, built-ins from the program; missing and different-digest dependencies refused). The project retains every definition it uses; a second definition under the same name and revision (or a conflicting template revision) is refused as ambiguous. |
| M16C instantiation | `modules::instantiate`: everything validated before planning (definition, dependencies, parameter types/units/values, interface kinds and existence, designation, parent and location, identity collisions), then canonical `AddSection`, `PutRequirement`, M12 `templates::instantiate`, `LinkRequirement` and `AddModuleInstance` on a scratch copy, returned as one undo step. Identities derived from the instance UUID (v5). Tags, wire numbers and PLC addresses from the project's numbering in the target section (S0/S2). No drawing, product selection or release. |
| M16D lifecycle | `modules::plan_update` (parameter change, revision update; `Refined::Conflict`/`Keep`) and `modules::plan_removal`: supported changes planned as one step; everything else reported as conflicts, nothing planned. Integrated with change impact (`functional module instances`), S1 merges (`module_instances` root), packages and approval invalidation (the ordinary commit path), baselines and comparisons (the project files). |
| M16E conveyor zone | `example.conveyor_zone@1` (fixture `conveyor-zone-module.json`) and the supply/control circuits (`conveyor-supply-control.json`), derived mechanically from `conveyor-circuits.json` by `tests/acceptance/tests/support/conveyor_zone.rs`. |
| M16F interfaces | Registry `registry/modules.rs` (8 entries); MCP tools generated from it (queries and `prepare_*` only); CLI `ecad module list/show/publish` and `ecad run … record=@file`; desktop `session/modules.rs` (`OpenModuleLibrary`, `ModuleOp`, previewed with the structure-change preview) and the app's **Modules** window. |
| M16G persistence | Format 9 `modules.json` (each definition once, by digest; instances by digest with configuration), written only with a module instance; backup `.ecad/backup-before-format-9`; load refuses format < 9 with the file, tampered or unused definitions, and instances missing their sections or circuits. |

## 2. Architecture and persistence decisions

- **No parallel engineering model.** A module instance owns no devices, wires or requirements
  of its own; it is a record of what was instantiated and from what. Everything it created is
  ordinary project data (sections, requirements, circuit instances, devices, wires), edited,
  checked, documented and baselined exactly like data created by hand.
- **Definitions never change instances.** The instance keeps the complete definition and its
  templates; a library change has no effect until an explicit, previewed `update_module`.
- **Atomic and deterministic.** One `Command::Batch` per instantiation, update or removal;
  the instance record is added last (and removed first), so undo restores it after what it
  owns. Planning twice gives identical commands.
- **Persistence (decision D-M16-1 below).** The roadmap lists M16 as "no format change". A
  module instance can't be stored compatibly in format 8: every format 8 file is
  `deny_unknown_fields` or would drop the record silently on an older reader. M16 therefore
  follows the established additive pattern of M12, M14 and M15: **format 9 is written only
  when a project has a module instance**; every other project keeps its format and bytes, and
  every earlier format still opens. Older programs refuse a format 9 folder explicitly rather
  than lose data. This is raised for the owner's decision, not assumed.
- **Content-addressed definitions.** `modules.json` stores each pinned definition once under
  its SHA-256 content digest (which pins every template digest); instances refer to it. 20
  zone instances: 189 KB instead of 2.5 MB when embedded per instance.

## 3. Criteria mapped to tests

| Criterion | Test |
|---|---|
| Typed parameters, units, choices, bounds; refusals before planning | `ecad_model::modules::tests::invalid_parameters_bindings_and_dependencies_are_refused_before_planning`; acceptance `invalid_module_operations_are_refused_and_change_nothing` |
| Stable identities, deterministic planning, one undo step, byte-exact undo/redo | `instantiation_is_one_undoable_step_with_derived_identities`; acceptance `Built::apply` (every operation undone and redone, project equality); `modules_persist_…` (undo/redo in the app, file bytes) |
| Sections, requirements (fixed, parameter, derived), requirement links, internal bindings | `instantiation_is_one_undoable_step_with_derived_identities`; `the_conveyor_from_one_zone_module_is_electrically_the_accepted_conveyor` (R4–R7) |
| Missing, incompatible, ambiguous dependencies; unused templates; cycles | unit test above; `invalid_module_operations_…`; `the_module_library_admits_lists_and_resolves_pinned_revisions` |
| Duplicate identity and designation | `a_second_instance_changes_nothing_existing_and_numbers_in_its_scope`; `invalid_module_operations_…` |
| Project-wide and section-scoped numbering; repeated instantiation | `a_second_instance_…` (both scopes); `a_second_zone_changes_nothing_in_the_first` (both scopes) |
| Retrofit stability (no renumbering, relabelling, moving, rewiring, page change, baseline change) | `a_second_zone_changes_nothing_in_the_first`; cumulative `lifecycle::modules::a_second_zone_from_the_module_retrofits_the_installed_conveyor_without_touching_it` |
| Parameter change, revision update, refined requirements, removal and its conflicts | `updates_change_only_what_the_module_still_owns_and_report_conflicts`; `removal_restores_the_project_or_reports_what_was_built_on_it`; `invalid_module_operations_…`; `the_module_library_…` (revision 2 update); cumulative step 8 |
| Library: admission, immutability, listing with rejections, assembly from a circuit library | `the_module_library_admits_lists_and_resolves_pinned_revisions`; CLI `functional_module_library_and_instantiation_from_the_command_line` |
| Electrical equivalence with M12 | `the_conveyor_from_one_zone_module_is_electrically_the_accepted_conveyor` |
| Derivation without new data | `the_zone_module_is_derived_from_the_accepted_circuits_without_new_data` (+ committed fixtures equal the derivation) |
| M13, M14, M15 integration | equivalence test (generation by section); cumulative steps 4–6 |
| Deterministic save/reopen, format 9, backup, tampering, pinned dependencies, archive/restore, baseline | `modules_persist_and_go_through_mcp_proposals_and_explicit_approval`; `ecad_project::tests::modules_need_format_9_save_atomically_and_reload_identically`; cumulative step 7 |
| Crash recovery (interrupted save at every step) | `modules_need_format_9_save_atomically_and_reload_identically` |
| MCP proposal-only, stale approval refused, assistant proposal adding check errors refused, explicit safety confirmation, person's desktop path | `modules_persist_and_go_through_mcp_proposals_and_explicit_approval` |
| CLI dry run; global module changes never applied with `--apply` | `functional_module_library_and_instantiation_from_the_command_line` |
| Operation without an AI provider | every test above runs with no AI provider; MCP is exercised in-process as a client |

## 4. Conveyor equivalence evidence

The zone module pins the accepted `example.conveyor_drive@1` and `example.conveyor_sensors@1`
unchanged and two templates partitioned from accepted ones:

- `example.conveyor_zone_junctions@1`: the six junctions only the drive uses (`node_02`, `09`,
  `12`, `13`, `24`, `29`) and their six junction drawings, taken out of the distribution;
- `example.conveyor_zone_signals@1`: interconnection wires `w010`, `w011` (main switch to
  motor protection) and `w084`, `w090`, `w092`, `w095`, `w097` (zone feedback to the PLC).

Supply and control are `example.conveyor_supply@1` (the distribution without those junctions),
the accepted control, safety and operator circuits, and `example.conveyor_control_signals@1`
(the five operator interconnections). The derivation test proves supply ∪ junctions =
distribution (nodes, drawings, devices, wires) and zone signals ∪ control signals =
interconnections, with no device added anywhere.

Built as supply and control plus **one** zone module (bindings: each interface to the endpoint
its port had in the accepted conveyor), compared with the schematic-first conveyor and with the
accepted M12 seven-circuit build:

| Compared | Result |
|---|---|
| Nets (names and `device:designation:point` terminals) | identical to both |
| Devices, terminals, bridges, wires, nodes | 20 / same / same / same as the source's connections / same as M12 |
| Terminal mappings per device | identical |
| Cable/core assignments (tag, kind, cores, shielded, core, cross-section) | identical (`-W1` drive, `-W2`/`-W3` sensors) |
| PLC allocations (device, designation, kind, address, symbol) | identical |
| Requirements R4 motor, R5 protection (derived from R4 rated current), R6/R7 sensors | same kinds, parameters and values; linked to `M1`, `Q1`, `B1`, `B2` |

**Expected identity differences.** Device, terminal, node, wire and cable UUIDs derive from the
module's circuit instances (v5 of the instance UUID), not from the accepted fixture. Tags come
from the project's numbering in instantiation order: the zone's contactors are `-K2`/`-K3`
because safety's `-K3` of the original was numbered `-K1` first; full designations carry the
zone's sections (`=Z1.DRV-M1`, `=Z1.SNS-B1`). Section and requirement identities are the
module's. None of these affect connectivity, terminals, cores or PLC addresses.

M13 generation from the pinned drawings by section (`=Z1`) generates the junctions, drive and
sensors pages and leaves the netlist unchanged. The accepted drawings keep their authored
coordinates, laid out over the original's five A3 sheets side by side: the equivalence test
draws them on one 2200 x 297 mm strip sheet (limitation L3).

## 5. Retrofit evidence

- **Second zone on the module-built conveyor** (`a_second_zone_changes_nothing_in_the_first`):
  zone 2 binds the shared supply potentials and junctions, the main switch outputs and the
  safety-switched commands, and five inputs of a synthetic generic input card whose channels
  take the next free addresses. Every device, terminal, wire, node, cable, requirement,
  section, circuit instance and the first module instance are unchanged; the first zone's nets
  keep all their terminals; new cables are `-W4`–`-W6`; new PLC addresses are new; zone 2's
  motor is `=Z2.DRV-M2` project-wide and `=Z2.DRV-M1` with section-scoped numbering.
- **Cumulative scenario** (`lifecycle::modules`): the M13 generated conveyor, verified, its
  documentation set generated, released and installed; a modification package; an input card
  (generated so its channels are drawn and tagged), the zone module bound to the installed
  supply, safety commands and card, the installed zone's verified products selected for the
  zone's devices (explicitly accepted, D-M16-3), field devices assigned to `+CONV.*`, cabinet
  devices to `+CAB.P`, schematics generated by section. Installed devices, terminals, drawn and
  undrawn wires, cables, layout items, requirements, circuit instances, every installed
  schematic and layout page file (byte for byte) and the installed connectivity are unchanged.
  The zone's cabinet equipment is in "not placed yet"; the documentation is stale until
  regenerated, then consistent; the BOM counts two motors; the change report has no move or
  removal; the original baseline restores the installed devices with no module; save and
  reopen are identical; removing the zone is refused (selected products, generated schematics).

## 6. Authorization and transaction evidence

- `instantiate_module` is an **edit** (like `instantiate_circuit`): previewable, preparable,
  and applicable by trusted automation only within an automation scope a person set.
  `update_module` and `remove_module` are **global**: reviewed change sets only, never
  `--apply` (CLI exit 2), never in an automation scope.
- MCP lists the queries and `prepare_instantiate_module`, `prepare_update_module`,
  `prepare_remove_module`; never the operations. A proposal leaves the project unchanged.
- A proposal prepared before the project changed is **stale**: the review shows it and the
  approval applies nothing.
- The zone touches safety-related equipment (the safety-switched commands): approval without
  the separate safety confirmation is refused.
- An **assistant's** proposal that adds check errors is refused as it is (unchanged AI0
  rule): the zone's requirements have placeholder products until selection. The person makes
  the instantiation in the app's module tool: preview, then explicit confirmation, one undo
  step, refused if the project changed since the preview.
- Every refusal (bad parameter type, unit or value; missing or wrong-kind binding; missing,
  incompatible or ambiguous dependency; duplicate identity or designation; unknown retained
  definition; update with nothing to change; removal with conflicts) leaves the project equal
  to before.

## 7. Local results

On the implementation environment (Linux, 2 cores), at the PR head before push:

- `cargo fmt --all --check`: clean.
- `cargo clippy --workspace --all-targets --locked -- -D warnings`: clean.
- `cargo test --workspace --locked`: **573 passed, 0 failed, 3 ignored** (558 at M15
  acceptance + 15 new: 6 model, 1 persistence, 1 CLI, 6 acceptance, 1 cumulative lifecycle).
- `git diff --check`: clean.

Hosted CI: the six jobs and the Windows build on the PR's exact head are reported in the PR
conversation (a commit cannot record its own CI result).

## 8. Performance observations

Debug build, implementation environment (not the qualified Legion; #39/#51 unchanged):

| Measure | Result |
|---|---|
| Zone instantiation (lowering), 1st / 10th / 20th zone | 58 ms / 179 ms / 330 ms |
| Applying the batch | 27 ms / 54 ms / 100 ms |
| Save / load with 20 zones (172 devices) | 343 ms / 390 ms |
| `modules.json` with 20 zones | 189 KB (definition stored once) |

Lowering grows with project size because planning runs on a scratch copy of the project (the
M12 approach). No regression was observed in the existing performance or cumulative tests.

## 9. Limitations

- **L1** No circuit-level options or repetition in a module (e.g. "n sensors"): a module
  parameter maps to template parameters, which keep their own M12 options.
- **L2** A parameter change that feeds a circuit template, a different template revision,
  changed bindings, sections or interfaces are reported as conflicts; nothing regenerates or
  rebinds a circuit automatically. Removal works only on an instance nobody has built on.
- **L3** The accepted M12 drive drawing spans five A3 sheets: generation on a standard sheet
  reports it does not fit (the cumulative scenario shows the report; the connectivity stays
  undrawn). Re-authoring the drawing would be a new template and module revision.
- **L4** The desktop module window is minimal and covered at session level only; no Windows
  GUI acceptance (#61).
- **L5** MCP sees the definitions a project retains, not library folders (no path access for
  assistants); library listing is in the app and CLI.
- **L6** Product selection for module devices needs an explicit acceptance (D-M16-3).
- **L7** Templates pinned by modules are also stored per circuit instance in
  `circuit-templates.json`, as M12 does for every circuit instance.

## 10. Decisions for the owner

- **D-M16-1 Format 9.** Approve the additive format 9 for `modules.json` (only with a module
  instance; earlier formats unchanged), amending the roadmap's "no format change"; or direct
  another storage.
- **D-M16-2 Reference composition.** Approve the zone as drive + sensors + derived zone
  junctions + derived zone signals, and the four derived template names, as the reference
  module of the accepted conveyor.
- **D-M16-3 Products for module devices.** Each instance has its own generic definitions
  (M12), so an existing verified product doesn't declare it realises them, and selection needs
  `accept_incompatible`. Options: keep explicit acceptance; let a module declare shared generic
  definitions per equipment (one per module revision and local device) that products can
  realise; or add a "realises module equipment" relation.
- **D-M16-4 Second-zone test design.** The second zone shares the existing safety-switched
  direction commands and uses a synthetic generic input card: a connectivity demonstration,
  not an engineered second zone. Approve as test data, or name the reference expansion.
- **D-M16-5 Lifecycle scope.** Approve requirement-only updates and conflict-free removal as
  M16's supported lifecycle, with circuit regeneration on module change left to a later
  milestone.
- **D-M16-6 Classes.** Approve `instantiate_module` as an edit (automation-scope eligible,
  like `instantiate_circuit`) and update/removal as global.

## 11. Independent milestone review (2 Dec 2026)

Reviewed implementation head `bf2b335efd36fce4d8b741203d30ff575d816a97`, PR #62. All
six original exact-head hosted jobs passed. This does not validate the corrective revision.

| Finding | Severity | Correction |
|---|---|---|
| F01 | High | A cross-circuit binding to a missing pinned dependency could panic during admission. Use checked lookups; reject missing required ports at default configuration. |
| F02 | High | Recursive dependency ordering could exhaust the stack on a deep untrusted graph; case-variant sibling sections could pass admission. Use iterative traversal and case-insensitive uniqueness. |
| F03 | High | Updating a sole instance could replace the definition under its existing revision, and a new requirement could overwrite an existing derived identity. Refuse both, including same-revision mutation at the command boundary. |
| F04 | Medium | A later revision update/removal could mistake its own previous provenance for a manual refinement. Advance untouched requirements' provenance to the new revision; existing verification must be renewed when its bound provenance changes. Manual refinements are retained or reported, not overwritten implicitly. |
| F05 | High | Owned circuit/section records could be removed independently; matching UUIDs were insufficient to prove pinned circuit integrity. Refuse direct removal, check pinned definitions, effective parameters and bindings on admission and save. |
| F06 | High | Removing a module could silently delete a wire that had been rewired manually. Refuse removal and report the changed endpoints. |

Regression cases cover these findings, including a 20,000-vertex dependency chain,
successive revision changes, undo/redo, a colliding requirement identity, a substituted
circuit, tampered bindings/parameters, and a rewired module wire. The correction deliberately
preserves the existing canonical model, registry authority boundaries and format-9 scope.

**Acceptance remains pending** until corrective-head validation and hosted CI pass. Original
CI and developer-reported tests are not a substitute for the new revision's evidence. The
owner decisions are resolved below; production gates #39/#51/#61 remain mandatory; no
manufacturing or safety approval is inferred from the synthetic second-zone fixture.

## 12. Owner decision resolution (2 Dec 2026)

[Owner approval record](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/62#issuecomment-7340592250):
D-M16-1 additive format 9; D-M16-2 reference composition; D-M16-3 explicit product selection
without inferred compatibility or release eligibility; D-M16-4 synthetic second zone for
connectivity testing only; D-M16-5 conservative requirement-only updates and conflict-free
removal; D-M16-6 existing registry classes and proposal-only MCP. All six approved.
No approval waives production gates or corrective validation.

## 13. Corrective local validation (2 Dec 2026)

Full Legion workspace validation completed with exit code 0: formatting and diff checks,
Clippy (`--workspace --all-targets --locked -- -D warnings`) and workspace tests
(`--workspace --locked`): **583 passed, 0 failed, 3 ignored**. This includes all 155 model
unit tests, six functional-module acceptance tests, format-9 atomic persistence and the
cumulative second-zone retrofit. Corrective exact-head hosted CI remains required before
merge; no production gate is waived.

## 14. Formal acceptance (2 Dec 2026)

**Accepted and merged.** PR #62 was merged at `1db179a05e698604d302210e2b8c0126ad2e1aec`
after all six hosted jobs passed on exact corrective head
`22e2e49e159c60c164a244df8ba2f51cb569603e`.
[CI](https://github.com/kandyman991/ELECTRIC_STUDIO/actions/runs/46849461928);
[Windows build](https://github.com/kandyman991/ELECTRIC_STUDIO/actions/runs/46849462196).
Local validation: 583 passed, 0 failed, 3 ignored. F01–F06 are closed and D-M16-1–6 are
approved. This final disposition supersedes earlier pending-status statements in this record.
C0 — CAD geometry model is authorized next; no implementation is started by this acceptance.
Production release remains gated on #39, #51 and #61, including C1/C2.
