# M13 independent review — PR #58

Review base: d0e68feb70d6d93f9caa5ff567654b3dfc9eaaf8; main base 2caa580.
The original head passed six hosted checks; those results do not validate the corrective head.

## Findings

- F01 (high, partially corrected): the original acceptance test began with a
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

  **Remaining acceptance gate:** the complete extension (PLC/strip terminal
  allocation, product selection and generation) is still not one reviewed
  registry change set. The test persists engineering preparation separately
  before the approved generation; undo/redo covers the latter, not all of
  roadmap retrofit step 10. The registry has no engineering-only operation for
  allocating the necessary terminal groups/channels on existing devices without
  drawing. Do not circumvent the reviewed-operation boundary to make this test
  pass. Complete the missing operations with stable identity, explicit
  reservation consumption and permission/approval tests, then exercise the
  entire addition as one change set, byte-exact undo/redo and crash recovery.
  The generated baseline establishes R4/R5; full integration of the other
  typed R1–R10 requirements with the generated baseline is also outstanding.
  Plate-full placement remains M15, not M13.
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

Local model generation tests: 5 passed. Lifecycle suite: 14 passed including
the revised generated retrofit and standalone regression. The corrective
branch requires exact-head hosted CI and focused re-verification. M13 remains
unaccepted until F01 is fully closed; do not merge on green CI alone.
Existing production release gates #39/#51 are unchanged.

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
CLI clippy and formatting passed. Hosted confirmation remains required.
