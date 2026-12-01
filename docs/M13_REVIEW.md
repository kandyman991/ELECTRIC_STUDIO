# M13 independent review — PR #58

Review base: d0e68feb70d6d93f9caa5ff567654b3dfc9eaaf8; main base 2caa580.
The original head passed six hosted checks; those results do not validate the corrective head.

## Findings

- F01 (high, corrected; final hosted verification pending): the original acceptance test began with a
  hand-drawn conveyor, not a generated original installation. It also changed
  the extension motor rather than original R4. The revised fixture uses the
  pinned M12 design, partitioned by its five authored sheet coordinate ranges.
  It creates canonical equipment, terminals, nodes, cables and wires first,
  generates every original schematic page, compares normalized nets with the
  schematic-first reference, sets up typed original R4/R5 and product selections,
  verifies derived current through the desktop review, and releases/installs
  the generated baseline. The retrofit preserves original page bytes and
  engineering identities. Repeated generation is an empty plan and saving it
  preserves canonical file bytes. Original R4 is edited to 0.75 kW and the
  motor and protector reselected; regeneration retains manual -K1 position and
  wire number, refreshes the product labels, and passes error checks. Extension
  conflict and deletion-override tests also execute the regeneration commands.
  The fixture uses A2 rather than A3 because the existing densely authored A3
  drawings exceed the generator's fixed margins. It does not weaken fit
  validation or rescale symbols. Catalogue, structure and original panel
  metadata are borrowed from the existing reference fixture, not its schematic
  functions or connections. Product selections are synthetic test data.

  **F01 follow-up:** the entire extension is now prepared from the untouched
  working project as a single registry proposal and approved in the desktop
  session. The new reviewed-only operations allocate two-sided feed-through
  terminal groups and PLC channels without drawings, using explicit stable
  UUIDs, model numbering and capacity checks, and explicit reservation
  consumption. Tests reject invalid devices, wrong address kind, duplicate/nil
  identities and unapproved automation. Existing PLC spare requirements and
  reservations are reduced explicitly by two inputs and one output as part of
  the reviewed change; the existing hardware is unchanged. The proposal also
  includes section creation, template instances, requirements, synthetic
  commercial product selection and generation. No engineering preparation
  is saved separately. The original fixture now uses all fourteen typed records
  covering R1–R10, with the original derived current and safety inputs verified
  through desktop review. Undo/redo compare every canonical file by SHA-256,
  with retained history and advancing revisions. The recovery regression
  reconstructs the exact real approval transaction before journal publication
  and after a partial rename, runs production recovery, and checks canonical
  files, manifest, workflow history and approval bytes. This is interrupted-state
  simulation, not an operating-system process kill; the project store's existing
  fault-injection tests separately exercise actual interrupted saves. Unreferenced
  immutable objects may remain after a crash. Plate-full placement remains M15.
- F02 (high, corrected): restoring an undrawn standalone wire previously
  removed its provenance before reconstruction, invalidating a surviving
  generated continuation. Restoration is now part of the same scoped merge,
  retaining the complete ownership record. Regression covers delete,
  persistence, no-op regeneration, explicit restoration and undo.
- F03 (high, corrected): unplacing generated representations on a regeneration
  scratch copy temporarily undrew independent manual wires; the standalone
  planner could adopt those wires and add continuations. The scratch basis now
  excludes temporarily undrawn non-owned wires. Regression asserts the entire
  project remains identical and the manual wire never becomes generator-owned.

## Gate

F01/F02/F03 corrective implementation is complete. Focused local evidence:
allocation 1/1, lifecycle 14/14, requirements 6/6; workspace formatting and
Clippy passed. Full local workspace tests passed (524 passed, 3 ignored, zero failures). After adding an original hand-refined wire to the installed baseline and explicit requirement/relabel assertions, the focused retrofit and acceptance Clippy passed again. Exact-head hosted CI must pass before the authorized merge of PR #58. M13 is formally accepted only upon
verified merge with these gates satisfied; M14 is the next authorized milestone
once M13 is accepted. Existing production release gates #39/#51 are unchanged.

## Hosted CI follow-up

At 85eb33f, five of six hosted checks passed. Ubuntu failed the existing
M9 concurrent worker-leak test at the warm-up thread snapshot (four tasks
instead of three); the log is Actions job 142763642417. The observed
extra task is consistent with the Linux kernel finishing removal of a
joined pthread after join returns. The test now polls for the exact expected
task identities within the existing bounded cleanup interval, including
the single named reaper; disappearing proc entries are handled explicitly.
Both leak tests still require zero detached pipe threads and zero remaining
children, and warm-up now also asserts zero detached threads. No production
isolation code or cleanup bound changed. Both leak tests passed locally;
the concurrent test passed five additional consecutive runs and targeted
CLI clippy and formatting passed. All six hosted jobs subsequently passed at 9a68589 (CI run 46686152065); that result does not cover the F01 follow-up.
