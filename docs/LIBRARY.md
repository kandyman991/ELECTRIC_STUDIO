# Component library (M9)

How Electric Studio keeps products: one canonical schema, libraries on disk with immutable
revisions, imports that never wipe or invent data, self-contained project copies, and product
replacement that keeps the equipment. Authority: PLATFORM-ARCHITECTURE.md sections 4.4, 4.7,
5.1, 11.4, 11.5, 12.6 and 15; the [M9 reconciliation](M9_RECONCILIATION.md).

## Product model (`ecad-model`: `parts.rs`, `product.rs`)

`Part` is the one canonical product schema. M9 extends it additively: every new field is
optional and skipped when empty, so a project saved before M9 writes exactly the same
`products.json`, and its products keep their `ProductId`s and `PartRef`s.

| Field | Meaning |
| --- | --- |
| `kind` | `commercial` (default), `generic`, `custom` (D39) |
| `class`, `mechanical`, `safety` | Product class; purely mechanical (no terminals, counted in the BOM); a safety component (its devices are safety-related, 11.5) |
| `manufacturer_id`, `aliases` | The manufacturer by id (D7); other order numbers, old numbers and source keys: found by, never the identity |
| `realises`, `relations` | The generic definition it realises; accessories, compatible, replaces, variants, by product id |
| `specs` | Typed technical data: canonical key, raw text, parsed value with unit; unknown properties under their source names; unparsed values flagged |
| `functions` | Electrical functions with their terminal pattern and symbol mapping |
| `mounting`, `clearances`, `width`/`height`/`depth` | Neutral mechanical metadata (no CAD geometry: that is C0/C2) |
| `assets` | Files it depends on, by SHA-256 (immutable objects) |
| `pin` | For a project's copy: the library and the exact revision it was taken or refreshed at |
| `provenance`, `verified` | Per field key: where the value came from (entered, imported, suggested, derived), and a person's verification bound to the hash of the value checked |
| `completed` | A custom product marked complete by a person |

- **Completeness.** A generic product is always a placeholder; a custom one until a person
  marks it complete (with its article code); a commercial one without an order number is a
  placeholder; a missing manufacturer is a warning only.
- **Unresolved selections.** A device whose product is a placeholder is listed by the
  `unresolved-selection` check, shown in the BOM as `to be selected` (never an orderable line),
  and blocks release.
- **Verification is separate from provenance.** Imported, suggested and entered values start
  unverified. A verification records the hash of the value checked, so a changed value is
  unverified again by construction. Release requires verification of imported and suggested
  data and of every recorded value of a safety-related device's products. Products saved before
  M9 have no provenance and claim nothing either way.
- **Nothing fabricated.** Class defaults (functions, terminals, symbols from the class, e.g. a
  contactor's coil and main poles) are `Suggested` and unverified, never authoritative.

## Libraries on disk (`ecad-project`: `library.rs`, `objects.rs`)

```text
my-library/
  library.json      format, id, name, generation; manufacturers; each product's current and
                    earlier revisions; each source's saved profile, keys and last snapshots;
                    import reports; the change log
  objects/<sha256>  product revisions, source snapshots, import reports, assets
  .ecad-lock        the single-writer lock
```

- **Durable objects, not AI0's cache.** `objects/` (in a library or a project folder) is a
  separate, durable namespace: content-addressed, written before the manifest or file that
  names it, never overwritten (a damaged one is moved to `objects/damaged/`), never deleted by
  any automatic step. AI0's `.ecad/objects` remains the last-commit recovery cache it was, with
  its pruning: no library revision or pinned copy is ever put there.
- **Transactions.** A change is prepared against a generation and committed under the lock:
  objects first, then the manifest by one rename. A crash before the rename leaves the library
  as it was (at most unreferenced objects, listed by `verify`); a change prepared against
  another generation is refused (stale); a second writer is refused while the lock is held.
- **Identity.** Library, manufacturer and product ids are UUIDs; names never name a file.
- **Integrity.** Opening reads and checks every current revision and source snapshot; a
  missing or damaged object is listed and blocks what depends on it (taking that product, the
  next import's base). `ecad library verify [--repair]` checks everything the manifest reaches
  (current and earlier revisions, their assets, snapshots, reports) and lists unreferenced
  objects, which are kept.

## Imports (`ecad-exchange`: `products.rs`, `csv.rs`, `zipsafe.rs`, `worker.rs`; `ecad-model`: `catalogue.rs`)

1. **Read** CSV (`,` `;` or tab; UTF-8, UTF-16, Windows-1252, decoding losses reported) or
   Excel (`.xlsx`, `.xlsm`) into neutral candidates: no ids, no matching. Column titles are
   recognised in English, Italian, German and French, or mapped by the profile; the header is
   found under title rows; typed values with units keep their raw text; unknown columns are
   kept; blank cells are absent.
2. **Plan** (`plan_import`, deterministic): manufacturers resolve through names and recorded
   aliases (an unknown one is created and listed; an ambiguous one rejects the row; none stays
   none); products by the source's own key, else the exact number or an alias of that maker,
   else an old number (a renumbering keeps the id). Two makers' identical numbers are two
   products. A number written differently (`EX-CT 9`, `EX-CT-9`) is a likely duplicate: listed,
   never merged, unless a person says `--same <row>=same:<id>`.
3. **Three-way** against what this source said last time (its snapshot in `objects/`): fields
   only the file changed update; fields edited in the library since are kept; fields both
   changed are conflicts a person decides (`--decide <product>/<field>=ours|theirs`). Without a
   snapshot (another source, or a product a person created) any difference is a conflict (fail
   closed); a field the library lacks is added. A missing value never erases.
4. **Apply** only the reviewed plan: `--apply --expect <plan hash>`, every conflict decided,
   the library still at the plan's generation. One transaction with the source's new profile,
   keys and snapshots and a persistent **import report** (file name and SHA-256, rows read,
   added, updated, unchanged, rejected with why, likely duplicates, conflicts and decisions,
   unparsed values, warnings). Assistants preview; they never apply.

**Saved import profiles.** Each source's profile (default manufacturer, sheet, header row,
column map, decimal separator, kind, whether unknown columns are dropped) is saved with the
library and reused for the source's next file.

**Import security.** Bounds are enforced while reading, not after:

- CSV: file size before decoding; rows, fields per row, characters per field and total cells
  as each record is built.
- Workbooks are admitted before any parser sees them:
  - a real ZIP; every entry actually decompressed and counted against per-entry and total
    limits and a bomb ratio;
  - no absolute, parent, backslash, drive or device paths, duplicates, case collisions or
    links;
  - no DTD or entity declaration in any XML (XXE, entity expansion);
  - every sheet's extent (cell references and `dimension`) and cell count within bounds, so a
    sparse sheet naming a far-away cell is refused before anything allocates for it.
- Workbooks are then parsed in the **worker process** (`--table-worker`, a copy of the program)
  with a time limit and a capped reply checked as untrusted; a crash costs that import.
- No formula is evaluated, no macro run, no external link followed. `.xls`, `.xlsb` and
  `.ods` are refused: save as `.xlsx` or `.csv`.
- No network, no outside file reads.
- The worker has no OS memory limit of its own (that needs per-platform system calls the
  workspace's `unsafe_code = "forbid"` excludes); the admission bounds apply inside it.

**Portable packages** (`package.rs`). One ZIP: `package.json` (format, version, library id and
name, manufacturers, every product with its revision object, the object list with SHA-256 and
sizes) and `objects/<sha256>` (revisions and every asset they name). Reading admits the archive
as above, then requires every entry to be the manifest or a listed object exactly once, every
object to match its hash and size, every revision to be a product with the listed id, and the
asset closure to be complete. A package import is a library import like any other: three-way
against that package's last import, never overwriting. Hash integrity is not authentication:
packages aren't signed yet.

## Projects (`ecad-editor`: `registry/products.rs`, `library.rs`)

- `libraries.json` lists the libraries a project uses, in order of preference (company library
  first); trusted code loads them (`Context::load`), so no client names a folder.
- **Take** copies a library product into the project pinned to its current revision; the
  revision and its assets are kept in the project's own `objects/`, so the project stays
  self-contained (it opens, checks and exports without the library).
- **Refresh** is three-way: base the pinned revision (read from the project's `objects/`), ours
  the project's copy, theirs the library's current revision. Fields only the library changed
  update, project edits are kept, both changed are conflicts (`choices=<field>=library|project`).
  A missing base refuses the refresh and blocks release.
- **Replace / select** keeps the device: id, tag, section, location, drawings, wires, PLC
  assignments, layout position. The plan proposes a mapping from each existing terminal to the
  new product's pattern, by designation and then by function; a person confirms or edits it
  (`mapping=13=23 21=`). Mapped terminals keep their `TerminalId`s and so their wires;
  unmatched ones are kept and flagged (`unreconciled-terminal`, a release blocker) until a
  person maps or accepts them (`reconcile_terminal`). Compatibility is checked against the
  generic definition (realised or declared compatible; ratings at least the definition's; the
  same coil voltage), larger footprints and clearances are reported, and incompatible products
  are refused unless accepted explicitly. Replacement and reconciliation are a new class,
  `replace`: applied only after a person reviewed the mapping, never by automation alone.
- **User-created products** (`create_product`): generic, custom or commercial, entered and
  unverified. `complete_product` and `verify_product` are a person's acts (class `verify`):
  assistants can't, automation can't `--apply` them.
- **Mechanical products** go in a location (`add_location_product`: an enclosure, plates,
  rails) and appear in the BOM under it; accessories go on a device beside its product
  (`add_device_product`).
- **Impact.** A product change counts every device using it as changed (its pages, its direct
  and indirect safety impact), so a product-only change is never missed. An assistant can't
  weaken a safety classification through a product's safety class or a replacement.
- **Release** (the shared policy) blocks on unresolved selections, unreconciled terminals,
  missing or damaged objects and required verifications. Draft exports stay available.

## Interfaces

- CLI: `ecad library create|show|search|import|import-package|package|verify|reports|use`
  (see `ecad --help`); project operations through `ecad run`/`ecad prepare` as any registry
  operation.
- MCP: the library queries and product operations are registry entries, so MCP offers them
  (`library_search`, `preview_replacement`, `prepare_take_product`, ...). Library imports and
  `use_library` are not offered; verification proposals from assistants are refused.
- Desktop: the Library window (search, take, refresh, preview a replacement, verify, the
  project's products) and the product-change preview (terminal mapping, conflicts to decide,
  safety impact); the Parts window's list import is previewed and confirmed the same way.

## Known limitations

- BMEcat, ETIM xChange, ECLASS, AASX, DXF/SVG/DWG/STEP geometry imports are follow-on milestones
  (manufacturer-data track, C2); geometry is neutral metadata only.
- A list imported straight into a project's catalogue (the Parts window) has no last-import
  base: every difference from an existing product is a conflict. Repeated imports belong in a
  library.
- Panel items (`PanelItem.part`, rails and ducts on a layout) still name their part by number
  for the cut list; mechanical BOM lines come from location products.
- Packages aren't signed; manifests and hashes give integrity, not authentication.
- The workbook worker has time and output limits but no OS memory limit.
- Real manufacturer files are not in the public repository; interoperability with them has not
  been validated here.
