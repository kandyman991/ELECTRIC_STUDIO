# M12 independent review — PR #57

Reviewed the M12 implementation at `6891bc9` against D8, the roadmap's conveyor acceptance
criterion and the already accepted M9, M10, S0, S2 and M11 contracts. The original exact-head
Windows build and CI workflows passed all six checks. This evidence does not cover subsequent
corrections.

## Findings and corrections

| Finding | Defect | Correction / regression |
|---|---|---|
| F01 | A custom definition could claim the same name/revision as a standard template before the standard definition had been instantiated. A later built-in revision could also collide with a custom one. | Reserve the `iec.` template namespace for the standard catalogue; check the exact canonical digest. Custom forks use a separate namespace and can have their own immutable revisions. Test shadowing and future-revision refusal, and custom revision round trips. |
| F02 | Set comparison could admit a symbol with duplicate point names. | Reject empty or duplicate point names before mapping; test the duplicate case. |
| F03 | Text expansion allocated its entire result before enforcing the 4096-byte limit. | Check each append before allocation; test the exact boundary, one byte beyond and repeated substitutions. |
| F04 | A relative drawing could bind multiple owners, alias physical points, use the wrong PLC channel kind or depict a bridge that was absent from the model. | Validate local endpoint roles and ownership; preflight resolved port endpoints, physical terminal uniqueness, node kind, PLC channel and canonical bridges during instantiation. Tests cover mixed device owners, a port with the wrong endpoint type, invented bridges and incompatible channels. M13 still uses canonical placement commands. |
| F05 | Pinned instance admission checked parameter types but not effective text expansion. | Check effective descriptions and node names on instantiation and pinned record admission; test a configuration that would exceed the expansion limit. |

Format 6 is retained intentionally: an older reader must refuse rather than save and discard
the pinned template records. Generated entities are ordinary model entities, and a template
instance is a historical definition/configuration, not an instruction to re-create equipment
deleted by the engineer. M13 owns incremental placement and deletion overrides.

## Acceptance gate

The review corrections are one consolidated change. The full Linux workspace passed 514 tests
with three ignored before the final namespace refinement; final targeted model, conveyor,
library, MCP and CLI template regression results and exact-head hosted CI are recorded in
the [PR conversation](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/57).
Acceptance requires successful exact-head hosted checks, focused verification and merge of
PR #57. M13 is eligible only after this gate passes. The previously deferred production-release
Legion benchmark (#39) and other pre-release gates are not waived by M12 acceptance.
