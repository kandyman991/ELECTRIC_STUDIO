# M11 — Equipment requirements: implementation handover

Owner authorized starting M11 on 30 November 2026. Branch `m11-equipment-requirements`
starts at main `bcdd5c50482900a3a294aadce1bd7f86ff63689e` (merged S2 PR #55).
This is development, not acceptance. Do not start M12 or merge this branch before the
prerequisite acceptance and the M11 milestone review are complete.

## Prerequisite evidence

S2 final PR head `d430159192b2f68c0b518af7845570ed29267ff4`: all six hosted jobs
passed ([CI](https://github.com/kandyman991/ELECTRIC_STUDIO/actions/runs/46518773790),
[Windows build](https://github.com/kandyman991/ELECTRIC_STUDIO/actions/runs/46518773793)).
Ubuntu and Windows logs contain passing scoped allocation, stable drawing labels, direct
desktop placement/deletion, retirement validation, and early format-4 tests. The final
handover describes the F01–F06 corrections. The stable drawing-label lookup no longer
scans all devices. The scoped render/check measurements requested in F05 have not been
independently verified; default benchmark CI is not evidence of those measurements.
S2 remains formally unaccepted in ROADMAP/HANDOVER; reconcile after the remaining
focused verification, not by silently changing the acceptance state. No waiver of #39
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
