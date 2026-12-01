# M14 documentation set — implementation evidence

Branch `m14-documentation-set` from `b06c548` (M13, PR #58, merged and accepted). **Formally
accepted:** PR #59 merged at `706e2f5` after independent review (F01–F08 corrected in
`c40acbb`), 539 local tests and six exact-head checks; decision 1 (stored generated content)
approved as an architecture amendment. [Final acceptance](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/59#issuecomment-7323966140). User guide:
[DOCUMENTATION.md](DOCUMENTATION.md).

## What was built

| Part | Where |
|---|---|
| Model: documents, keys, stable page ids, settings, translations, refinements, deletion suppression; the documentation commands (validated, invertible); the deterministic three-way merge `plan` | `crates/ecad-model/src/documentation.rs`, `project.rs` (commands, `RemovePage` refuses documentation pages, nothing drawn on a documentation page) |
| Persistence: format 7, `documentation.json`, migration backup, refusal below format 7 | `crates/ecad-project/src/lib.rs`, `store.rs` |
| Rendering in the drawing frame (one renderer: PDF, DXF, DWG, PNG): headings, proportional columns, header repeated, grid, sheet and continuation notes; opt-in device data on schematics | `crates/ecad-view/src/document.rs`, `lib.rs` |
| Generators for the nine documents from the canonical model and the existing reports, pagination, fixed point for contents/consistency/cover, status, findings, the release context, issued index and TIA tag table, issued retrieval | `crates/ecad-editor/src/documents.rs` |
| Common release gate extended through `ecad_rules::release::Context` / `validate_in`; every release call site uses it | `crates/ecad-rules/src/release.rs`; registry `release_check`, session review and lifecycle, `lifecycle::release`, `ecad check --release`, `ecad export --release` |
| Registry (one definition for app, CLI, MCP): `documentation_status`, `preview_document`, `issued_documents`, `generate_documentation` (global), `set_documentation_language`, `set_translation`, `set_document_cell`, `remove_document_page`, `restore_document` | `crates/ecad-editor/src/registry/documentation.rs` |
| Desktop: Documentation window (state, generate with preview and confirmation, page list and preview by showing the page, refinements, languages, translations, working export, issued retrieval) | `crates/ecad-editor/src/session/documentation.rs`, `apps/ecad-app/src/main.rs` |
| CLI: `ecad docs`, `ecad baseline issued` now lists and retrieves through the checked path | `crates/ecad-cli/src/main.rs`, `lifecycle.rs` |
| Issued documents: `documentation/index.json` and `documentation/tia-tags.csv` added with a documentation set (projects without one issue exactly what they did) | `crates/ecad-editor/src/report.rs` |

## Acceptance criteria → tests

| Criterion | Test |
|---|---|
| Cumulative scenario steps 1–16 on the M13 generated conveyor and retrofit | `tests/acceptance/tests/lifecycle/documentation.rs::the_documentation_set_is_issued_reissued_and_preserved_through_the_retrofit` (steps numbered in the test) |
| Generated pages in the frame, stable ids, numbering, ordering, unaffected pages byte-identical, repeated generation empty | model unit tests `generation_is_placed_named_stable_and_repeatable`; scenario steps 1, 7, 10; `generation_undo_redo_and_save_keep_identities_and_never_touch_engineering` |
| Explicit scoped regeneration; refinements kept, conflicts reported, deletions respected | `overrides_titles_orphans_and_deletions_follow_the_three_way_rules`; `refinements_survive_regeneration_and_conflicts_are_reported`; `generation_undo_redo…` (delete, restore) |
| Pagination, repeated headers, continuations, cross-references | `long_tables_paginate_with_repeated_headers_and_resolved_continuations`; scenario step 2 |
| BOM from the model with correct quantities, mechanical and accessory items; "to be selected" blocks release | scenario steps 2, 8, 16 |
| Terminal documentation (groups, sides, bridges, connections, destinations) | scenario steps 2, 8 (one diagram per strip, new terminals documented) |
| PLC documentation (addresses, kinds, symbols, comments, reserved and used) and the TIA tag table corresponding exactly | scenario steps 2, 3, 8; negative `plc-io` in step 16 |
| Second language: never identifiers, deterministic, missing-translation fallback, no connectivity change | `second_language_never_translates_identifiers_and_falls_back_when_missing`; scenario step 16 (translation) |
| Existing projects compatible; additive persistence with migration | `legacy_projects_stay_compatible_and_the_first_set_upgrades_the_format` |
| Issued documents immutable, checksummed, retrieved byte for byte, never regenerated, unaffected by working changes, missing/corrupt detected, interrupted release leaves nothing, archive/restore | scenario steps 3, 5, 11, 13, 14, 15, 16; CLI `documentation_status_preview_and_issued_documents_from_the_command_line` |
| Desktop, CLI and MCP through the registry; assistants only propose; global approval needed; automation refused | `assistants_propose_documentation_and_never_bypass_approval_or_release`; `the_cli_reports_status_and_previews_without_applying`; CLI test (`--apply` refused) |
| Release validation: missing, stale, BOM quantities, terminal references, PLC mismatches, cable references, unresolved selections, page references, issued artifacts — one policy; drafts unaffected | scenario step 16 (each rule asserted), CLI test (`check --release`), MCP test (`release_check` equals the gate) |
| M13 behaviour unchanged | `the_generated_retrofit_preserves_installed_equipment_and_manual_refinements` (its setup and extension moved into shared helpers, assertions unchanged) |

## Local validation

Recorded in the PR: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked
-- -D warnings`, `cargo test --workspace --locked`, `git diff --check`.

## Decisions for the owner

1. **Stored generated content (architecture §3, "generated page: nothing stored but its
   settings").** M14 stores each document's last generated content alongside its
   refinements. Alternatives: (a) store settings only and regenerate on load — then a
   refinement can't be told apart from a generator change, so D10's three-way rule, conflict
   reporting and "unaffected pages byte-identical" can't hold, and issued documents could not
   be compared with what was generated; (b) store content (implemented) — deterministic,
   the merge works, the price is a larger `documentation.json`. Recommendation: (b), recorded
   as an amendment to §3. Reversible until merge.
2. **Front matter first.** Cover and contents go before the first page, so the existing pages'
   internal sort keys may be respaced (their names, titles and relative order never change)
   and every page's title-block "n of N" and "next page" change, as with any added page.
   Alternative: every document after the schematics. Recommendation: keep front matter first
   (conventional for issued sets).
3. **Required documents** are fixed at the first generation (all nine kinds). A person can
   delete a document page, which then blocks release while required. Changing the required set
   is a settings change (not exposed as its own operation). Recommendation: keep; expose a
   "required documents" setting later if needed.
4. **Change report baseline.** The report compares with the latest release; after each release
   the set is stale until regenerated (only the change report changes). Alternative: freeze the
   report at release. Recommendation: keep (the next issue's report is always current).
5. **Issued documentation format.** Issued index and TIA tags are JSON/CSV (deterministic) rather
   than the `.xlsx` the export writes (its archive timestamps would break byte identity across
   regenerations).

## Limitations and risks

- The drawings PDF is still the one issued drawing file; documentation pages are in it. DXF and
  DWG of documentation pages come from the same renderer through the existing export.
- Text that doesn't fit a cell is shrunk to fit (down to a minimum) rather than wrapped.
- `ecad run … generate_documentation` dry runs and `prepare` need the project folder to compare
  with releases; without it the change report says so.
- Status and release checks regenerate the set in memory (fixed point); on very large projects
  this costs time. Not profiled; #51 tracks save/profile work. #39 and #51 stay open.
- The built-in label tables cover `de`, `fr`, `it`; other languages need labels in the
  settings or print English labels.
- Interrupted saves are simulated from a real save's before/after files (as M13 does), and
  interrupted releases use the existing object-write fault injection; not an OS process kill.
- No general document editor: refinements are per cell and title.
- Plate-full placement stays in M15; M15, M16 and the AI milestones are not started.


## Independent review corrections (1 Dec 2026)

- F01 (high): a required deleted continuation now blocks release, and missing continuation references are checked even when suppression is intentional. Document status also rejects orphaned sheets.
- F02 (high): canonical non-prose cell overrides remain editable draft refinements but block release if they differ from generated engineering facts. Descriptions and PLC comments remain refinable.
- F03 (high): baseline enumeration and committed-record failures fail closed in the common release gate, including records removed from disk.
- F04 (medium): terminal diagram ownership is resolved by full designation only, not the ambiguous short tag.
- F05 (low): TIA CSV quotes carriage returns.

- F06 (high): continuation checks are bounded by actual stored pages rather than an untrusted sheet count; page ids must match the stable key, and cell keys and column widths are validated.
- F07 (medium): orphaned cell refinements remain visible as persistent release findings; a page with an edited subtitle cannot be removed as untouched. Refinements moved by repagination require manual resolution, not silent loss.
- F08 (high): all document kinds become required on first generation, but terminal diagrams apply only when a strip exists. Newly introduced strips must be documented even if the first set had none.

The original implementation's six hosted jobs passed on `fe80ba8`. Corrections require a new exact-head checkpoint before acceptance. The independent reviewer recommends the stored-content amendment, front matter first, applicable required document policy (F08), latest-release change report and deterministic JSON/CSV. The architecture amendment remains an explicit owner decision.
