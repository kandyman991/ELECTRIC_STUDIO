# M11 — Equipment requirements: implementation handover

Owner authorized starting M11 on 30 November 2026. Branch `m11-equipment-requirements`
starts at main `bcdd5c50482900a3a294aadce1bd7f86ff63689e` (merged S2 PR #55).
The owner [accepted M11 and authorized M12](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/56#issuecomment-7305629308)
on 1 December 2026. All six hosted checks passed on corrective head `6b29610`.
PR #56 merged as `e356802`, with the same tree as the reviewed head. The checkpoints
below record the work leading to that acceptance.

## Prerequisite evidence

S2 final PR head `d430159192b2f68c0b518af7845570ed29267ff4`: all six hosted jobs
passed ([CI](https://github.com/kandyman991/ELECTRIC_STUDIO/actions/runs/46518773790),
[Windows build](https://github.com/kandyman991/ELECTRIC_STUDIO/actions/runs/46518773793)).
Ubuntu and Windows logs contain passing scoped allocation, stable drawing labels, direct
desktop placement/deletion, retirement validation, and early format-4 tests. The final
handover describes the F01–F06 corrections. The stable drawing-label lookup no longer
scans all devices. The scoped render/check measurements requested in F05 have now been independently
executed on the Legion at the exact S2 revision. S2 was formally accepted on 1 December
2026; see [acceptance evidence](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/55#issuecomment-7302773057) and HANDOVER.md. No waiver of #39
(qualified Legion benchmark) or #51 (save scalability) is implied.

## Initial source checkpoint (M11a)

- `ecad-model/src/requirements.rs`: maker-independent requirement identity, approved
  kinds D12, typed physical quantities/counts/booleans/text, optional ETIM mappings,
  unresolved values, stable parameter dependency references, separate provenance and
  verification records. The existing catalogue unit table is reused, not duplicated.
- Basic local shape validation rejects nil identities, zero equipment quantity, invalid
  parameter keys, nonfinite/unknown-unit values, malformed dependency references and
  direct self-dependencies. Three unit tests are added.
- This module is exposed from ecad-model; it has **not** been wired into Project,
  commands, persistence, release, or any consumer. The new data cannot yet be used in a
  saved project. No claim is made that M11a is complete or that verification is enforced.
- Source checkpoint `8382e3ae2d5c1a3558b32060008e84c4c63ca5c9`. No local cargo,
  rustc or direct GitHub network in the chat container; no connected remote desktop.
  No compiler, rustfmt or tests have run. Validate before building on this checkpoint.
  Branch only; no PR yet to avoid starting a premature full hosted run.

## Implementation order within the single M11 milestone

1. **M11a model and persistence.** Finish kind-specific parameter contracts and unit
   handling. Decide field schemas from D12/D14 and R1–R10, without a new unit system.
   Add stable requirement-to-device identity links and validate references, section and
   location deletion, quantity, dependency graph (missing refs, cycles, bounds),
   provenance/verification and trusted mutation paths. No automatic synchronization
   between requirement and selected product. Add an optional canonical requirements file
   only if previous readers fail closed rather than silently dropping engineering data.
   Inspect format dispatch and lifecycle object closure before deciding the exact
   on-disk compatibility mechanism. Include commands, inverse/undo, content hash,
   journal/manifest, save/load, archives, lifecycle baseline/impact and legacy
   byte-equivalence. Keep inactive projects unchanged.
2. **M11b constraints and selection.** Use M9 product definitions and the existing
   replacement planner; do not make a parallel product catalogue. Explicitly model
   exact vs minimum vs range constraints as appropriate, including AC/DC and phase,
   motor power/current, protector adjustment range, PLC I/O capacity/reservations,
   sensor output/contact type, supply and operator equipment. Missing, unparsed,
   incompatible, or ambiguous data is not compatible. R5's current dependency uses
   the current declared for R4, never a guessed current from power. Re-evaluate the
   selected products when inputs change; do not automatically replace or rewire.
   Preview and require the existing authorization and terminal reconciliation.
3. **M11c authority, diagnostics, release and lifecycle.** Extend the common checks,
   approval impact and revision binding to requirements and their indirect dependents.
   Keep requirement/product provenance separate from verification. Only a person may
   verify; verification is bound to the exact value and dependency inputs. Safety
   classification by product class and section must apply transitively; assistant
   operations cannot weaken it or approve safety work. No bypass through commands,
   registry, CLI, MCP, direct imports or stale previews. Post-as-built changes must
   obey the S1 package gate. Missing/unverified required data, unresolved derived
   inputs, placeholders, incompatible selections and unmatched terminals block release
   through the existing common gate, not draft exports.
4. **M11d interfaces.** One typed registry for requirement CRUD, links, queries,
   candidate selection and review. Expose read/prepare/preview through CLI/MCP as
   appropriate; human-controlled operations remain person-only. Minimal requirements
   panel by functional section and location with validation and explicit product
   selection/reconciliation. UI emits events, editor owns behavior. Keep devices,
   symbols and connections independent of requirement drawings; no automatic
   circuit generation (M12/M13).
5. **M11e cumulative acceptance.** R1–R10 from ROADMAP, typed units, product selections
   and capacity/reservation checks. Change R4 from 0.55 kW/1.5 A to 1.1 kW/2.6 A:
   R5 fails against the old adjustment range and passes after an explicit compatible
   reselection; identities, labels, terminals, drawing positions, wire endpoints and
   unrelated serialized files remain unchanged. Exercise exact approval and undo,
   safety-related -K3, invalid dependencies, malformed persistence, CLI/MCP
   proposal/refusal, draft vs release, baseline comparison and archive restoration.
   Preserve existing default conveyor behavior and S0/S1/S2 invariants. Explain any
   benchmark or golden change rather than refreshing baselines silently.

Use targeted local checks while developing. At milestone completion open one PR,
run full exact-head hosted CI and Windows build, record actual acceptance evidence
and limitations, then obtain independent milestone review. No automatic merge.

## Choices in this initial draft

The first slice uses a single typed parameter enum rather than a separate struct
for every equipment kind, shares M9's physical-unit table, and uses stable
requirement/parameter references for dependencies. These are provisional
implementation choices within D12/D14/D39; kind contracts, dependency evaluation,
hash-bound verification, file-format admission and safety authority still require
implementation and tests. No new owner architecture decision is claimed.


## Subsequent implementation checkpoint (30 November 2026)

Source head `2e036e51905b817eb70a90c6861ce3e19e33e2b4` extends the core:
- `Requirements` stores independent requirement records and explicit device links.
  It validates map identities and existing sections, locations, devices, and requirement
  references against the current Project.
- Bounded iterative parameter resolution refuses missing references, dependency cycles,
  conflicting literal/dependency sources, nonfinite quantities and unknown units.
  A missing literal remains unresolved. The SHA-256 fingerprint covers the complete
  dependency path and its provenance; changing an upstream input invalidates a
  downstream verification's value hash. This is a hash-match helper, not issuance
  authority.
- Explicit exact/minimum/range constraints compare typed catalogue values, reject
  ambiguous, missing and malformed specs and refuse wrong dimensions. Counts and
  booleans have explicit typed representations. Physical unit matching is strict
  and case-sensitive for new requirements; M9's existing import behavior is unchanged.
- Read-only `assess_selection` combines the supplied requirement constraints and
  the existing M9 replacement preview. It never mutates the project or authorizes
  a selection. The complete authoritative kind-to-constraint contract and caller
  authority are still missing; the caller-provided constraints are not a release gate.
- Nine model tests in total, including the 1.5 A to 2.6 A motor-current change,
  protector-range refusal/reselection, stale verification, graph cycles, missing
  references, ambiguous catalogue data, exact/minimum constraints, device links,
  and a replacement preview against the real project model with no mutation.
  These tests are written, not executed.

**Still open:** M11a command and transactional persistence integration, authoritative
kind contracts for R1–R10, catalogue field mapping, persistent selection and
compatibility enforcement, person-only verification and safety impact, release
blocking, lifecycle integration, registry/CLI/MCP, desktop requirements panel,
and the complete conveyor acceptance. No format upgrade or release behavior has
been enabled by the new module. Do not treat this source as M11 acceptance.

Execution constraints were rechecked: no Cargo/rustc in the chat container,
GitHub DNS/network unavailable there, and both remote devices disconnected from
Desktop Commander. GitHub API source editing worked. No PR was opened and no
hosted CI was triggered, consistent with the earlier milestone-level CI plan.
The next development environment must compile and test this checkpoint before
connecting it to the canonical model and safety-critical paths. No M12 work,
no changes to main, no new owner decision and no acceptance of S2 or M11.

## Local development checkpoint (1 December 2026)

The existing branch built locally and all 114 model tests passed before integration.
Requirements and their explicit device links now belong to `Project`. The internal
`SetRequirements` command validates the complete dependency graph and returns an
exact inverse. A device, section or location referenced by a requirement must be
unlinked or reassigned before removal.

Projects with requirements use format 5. Format 4 readers accept older project
headers without interpreting `requirements.json`, so an additive file alone could
silently lose requirements. Format 5 requires that file, even after the last
requirement is removed. The first upgrade keeps the old engineering files in
`.ecad/backup-before-format-5`. Existing projects without requirements keep their
current format. The existing journal, manifest, draft baselines and archives carry
the new file. Baseline merging treats requirement and device link IDs independently.

Engineering comparisons report requirement edits and reach linked devices through
parameter dependencies. A linked device inherits safety classification from safety
equipment requirements and safety-related functional sections. The shared release
check treats projects with requirements as drafts until authoritative compatibility
and person-issued verification are implemented. The read-only registry query
`list_requirements` is available through MCP and `ecad requirements <project-dir>`.

Local Linux validation passed with 495 workspace tests and three ignored tests.
Workspace Clippy completed without warnings and formatting checks passed.

Open implementation work includes the R1–R10 parameter and catalogue contracts,
user-facing authoring and approved selection, verification issuance, the definitive
release checks, desktop editing and full M11 acceptance.

## Authoring and selecting equipment

Open **Requirements** in the desktop app. Filter by functional section or location,
open a record or create a new one, and save it with its typed parameters. Link each
device by designation. Product selection uses the same replacement review as the
library panel. The review shows selection findings and terminal mappings before the
engineer confirms. To select a compatible product already on the device, name it as
both the current and candidate product.

The CLI lists saved records with `ecad requirements <project-dir>`. The CLI and MCP
can prepare and preview edits with `put_requirement`, `remove_requirement`,
`link_requirement`, `reserve_requirement_io` and `replace_product`. Use
`preview_replacement` in MCP to inspect a product without preparing a change.
A person verifies values in the desktop panel. Verification binds to the resolved
value and its dependency inputs.

The requirements use canonical M9 catalogue keys. Enter quantities with units,
counts as integers, and catalogue boolean values as `true` or `false`.

| Requirement | Required parameters |
| --- | --- |
| R1 main switch | `role=main_switch`, `line_voltage`, `phase_voltage`, `frequency`, `phases`, `current_type`, `neutral`, `protective_earth`, `lockable`, `rated_current` |
| R2 power supply | `input_voltage`, `input_current_type`, `output_voltage`, `output_current_type`, `output_current`, `input_protected`, `output_protected` |
| R3 PLC | `supply_voltage`, `supply_current_type`, `digital_inputs`, `digital_outputs`, `reserved_inputs`, `reserved_outputs` |
| R4 motor | `power`, `rated_voltage`, `current_type`, `phases`, `rated_current`, `poles`, `reversing`, `starting` |
| R5 motor protector | `motor_current` referencing R4 `rated_current`, and `auxiliary_contact`. The catalogue supplies `trip_min` and `trip_max` |
| R6 and R7 sensors | `sensing_method`, `output_type`, `contact`, `supply_voltage`, `supply_current_type`, `connector` |
| R8 pushbuttons | `role=pushbutton`, `color`, `contact`. Enter one record per color and contact combination |
| R9 lamps | `role=indicator`, `color`, `supply_voltage`, `supply_current_type` |
| R10 safety equipment | `role=emergency_stop` with `nc_contacts`, and a separate `role=safety_relay` with `input_channels` and `contactor_outputs`. Both selected products need a safety classification |

Use the same PLC contract for remote I/O. Valve, actuator and drive contracts cover
their supply and operating data. A generic requirement compares its declared fields
against explicitly typed catalogue specs with the same keys. PLC reservations retain
capacity by channel kind. Existing numbering rules continue to manage concrete addresses.

Format 5 makes the requirement records and selections available to release validation.
Projects with incomplete inputs, insufficient linked equipment, incompatible selections,
or stale required verification can still be saved and exported as drafts.


## Independent review corrections — 1 December 2026

[Review F01–F04](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/56#pullrequestreview-6126012357)
is addressed on the existing branch:

- F01: requirements share the project verification policy with product data. Safety
  and derived-input obligations remain mandatory. Test policy combinations, unknown
  origin, current and stale verification.
- F02: safety impact includes devices linked to upstream requirements in the
  before/after dependency closure, including link removal and connected nets. Test
  isolated upstream devices, desktop confirmation, MCP preview, CLI automation
  refusal and unrelated edits.
- F03: reject unsupported phase counts, invalid motor pole counts, contradictory
  start configurations, zero safety contact/channel counts and AC PNP/NPN supply
  configurations. Conventional 1/3-phase AC motor contracts are supported. DC motors
  remain draft findings until a dedicated contract exists; this is a conservative
  engineering scope decision, not a new electrical standard. Zero reserved I/O
  remains valid.
- F04: independently authored synthetic library candidates, including an incompatible
  protector, exercise real MCP proposals, desktop approval, undo/redo, stale CLI
  approval refusal, the as-built package gate and blocked/successful package release.
  The executable CLI tests cover draft versus blocked release exports and refusal to
  issue verification. Existing identity, terminal, wire and drawing checks retained.

S2 has been reconciled. #39/#51 remain open. No manual GUI or real manufacturer
validation is claimed. Final local and exact-head hosted validation are required
before merging PR #56 and authorizing M12.
