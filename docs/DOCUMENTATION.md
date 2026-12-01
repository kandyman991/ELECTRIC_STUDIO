# The documentation set (M14)

Electric Studio generates a project's documentation from its engineering model: a cover, a
table of contents, the bill of materials, one terminal diagram per terminal strip, the cable
list, the PLC I/O list, a symbol legend, an engineering change report and a documentation
consistency report. Each document is one or more pages in the drawing frame, printed with the
schematics through the same renderer, and stored with every release exactly as issued.

The model is the only source: a document never holds engineering data of its own, and
generating, regenerating, translating or deleting a document never changes a device, terminal,
wire, channel, cable, identifier or the connectivity.

## Pages and identities

- Every document sheet has a stable identity: its kind, its scope (a terminal strip's device
  id) and its sheet number. The page id is derived from it, so a document keeps its page
  across regeneration, save and load, undo and redo.
- The first set is named `D1`, `D2`… Front matter (cover, contents) goes before the first page;
  the other documents go after the last schematic or layout page. A document added later takes
  a suffix name after the document before it (`D3a`), so no other page is renamed, renumbered
  or moved.
- Long tables run over several sheets with the header repeated, "Sheet i of n" and
  "Continued from / on page X" notes. The contents page lists every page; page references are
  checked.
- A documentation page holds its document and nothing drawn: placing a symbol, a box or an
  underlay on it is refused. A schematic page is never turned into a documentation page.
- New schematic pages (manual or generated, M13) are inserted before the documentation, never
  among it.

## Generating and regenerating

Generation is an explicit, scoped operation, previewed and applied as one undo step:

- **App:** the **Documents** button opens the Documentation window. *Check* lists every
  document sheet as current, stale, missing, orphaned or deleted, with the findings.
  *Generate / regenerate…* previews the change (which documents are added, regenerated or
  removed, and any conflicts); confirming applies it. Scope it with kinds
  (`bom,terminals`) and one strip (`-X1`).
- **CLI:** `ecad docs <dir>` prints the state (exit 1 when not consistent).
  `ecad run <dir> generate_documentation [kinds=…] [strip=…]` is a dry run.
  Generation is a global operation: `--apply` is refused; `ecad prepare` stores it as a
  proposal that a person approves in the app.
- **MCP:** `documentation_status`, `preview_document`, `issued_documents` and
  `prepare_generate_documentation`. Assistants propose; a person approves in the app with the
  global confirmation.

With unchanged inputs generation is an empty plan ("the documents are current; nothing to
change"). Regenerating rewrites only the documents whose content changed: every other page,
schematic or documentation, keeps its bytes.

The first generation records all nine kinds as **required**: from then on a release
needs each applicable document present and current. Terminal diagrams apply only to existing strips,
including strips added after the first generation. A project that never generated documentation requires
none and releases as before.

## Refinements and ownership

The generator owns each document's generated content; a person owns the refinements:

- **A cell refinement** (`set_document_cell`, or the window's *Refine cell*) replaces one cell's
  text. Regeneration keeps it; when the generated value under it changes too, the plan lists the
  conflict ("kept") and the refinement stays. Changes to canonical data (quantities, addresses,
  connections and other non-prose fields) are retained in draft but block release until resolved.
  A refinement whose row disappears (including after repagination) remains stored and blocks
  release until explicitly resolved; it is not silently discarded.
- **A page title** changed by hand is kept the same way.
- **A deleted document page** (`remove_document_page`) is not recreated by regeneration until
  restored (`restore_document`). A required document that was deleted blocks release.
- **An orphaned document** (its strip removed) is kept, not deleted, when a person refined it,
  and reported; otherwise regeneration removes it.

The stored document records the last generated content and the refinements separately (D10's
three-way rule), so nothing a person wrote is overwritten silently.

## Languages

`set_documentation_language` (or the window's *Languages and translations*) sets the primary
language (the texts as entered, `en` by default), an optional second language and what prints:
`primary`, `secondary` or `both` ("primary / second").

- Second-language texts are kept per object: a device's, section's, location's or cable's
  description and a PLC channel's comment (`set_translation key=device:-K1 text=…`,
  `channel:I1.0`, `cable:-W1`). Fixed labels (column headings, titles) come from built-in tables
  for `de`, `fr` and `it`, or from the settings.
- **Never translated:** device tags, terminal and page names, PLC addresses, symbolic names,
  order numbers, manufacturer codes and technical values.
- **Missing translation:** the primary text prints and the text is listed under the missing
  translations (a warning in the consistency report; it doesn't block release).
- A translation changes texts only; connectivity and identities never change. Language
  selection is deterministic: the same inputs give the same documents.
- *Device data on drawings* (opt-in) prints each device's description and ordered product next
  to its main symbol on the schematics; an unresolved selection prints "to be selected".

## The documents

| Document | Content |
|---|---|
| Cover | Project, plant, customer, code, designer, date, latest revision, page count, languages |
| Contents | Every page in order: name, title, kind (schematic, layout, document) |
| Bill of materials | One line per product: quantity, order number, manufacturer, description, code, devices, pages. Electrical, mechanical and accessory items (location products, per-terminal and per-strip parts) with their quantities. Unresolved selections print "to be selected" and block release |
| Terminal diagram | Per strip: terminals, inside and outside connections (destinations), potential, bridges, drawn at |
| Cable list | Cable, type, cores, shield, core, wire, from, to |
| PLC I/O list | Card, channel, kind, address, symbolic name, comment, wired to, drawn at, status (used, reserved). Reserved resources without a channel are listed too |
| Symbol legend | Every symbol used, its description, count and first page |
| Engineering change report | Against the latest release (or the baseline the settings name): equipment, products, connectivity, physical work, drawings and reports, and the documents to reissue. The first issue says so |
| Consistency report | The documentation findings below |

After a release, the change report compares with that release: the next issue's report is due,
and the set is stale until it is regenerated.

## Release validation

The common release gate (`ecad check --release`, the app's release check and review, release
itself, `ecad export --release`, MCP `release_check`) adds the documentation rules to the
existing ones; there is no separate validator. For a project with a documentation set it
blocks on:

- `documentation-missing`: a required document has no page (or was deleted);
- `documentation-stale`: a required document differs from what the model gives now;
- `documentation-orphaned`: a document whose subject no longer exists;
- `bom-quantity`: a product listed with quantity 0;
- `terminal-reference`: two physical terminals with one designation on a strip, or a wire to a
  terminal that doesn't exist;
- `plc-io`: a channel that isn't exactly one TIA Portal tag (address, data type, comment);
- `cable-reference`: a core carrying two wires, more cores used than the cable has, or a wire
  naming a cable that doesn't exist;
- `page-reference`: a page reference that doesn't resolve, or a missing continuation sheet;
- `issued-artifact`: an issued document of a release missing or damaged;

plus the existing `unresolved-selection` and every other rule. Drafts never need release
approval: editing, generating, previewing, checking, working exports and draft baselines go on
while documentation is inconsistent.

## Issued documents

Every release stores its issued documents with the baseline, content-addressed and checked:
the reports as CSV, the drawings as one PDF (every page, documentation included) and, with a
documentation set, `documentation/index.json` (each documentation page, its document and a
content digest) and `documentation/tia-tags.csv` (the TIA Portal tag table: one tag per PLC
channel).

- `ecad baseline issued <dir> <baseline>` lists them with their SHA-256;
  `ecad baseline issued <dir> <baseline> <out>` hands them out byte for byte as issued, every
  one checked against its record before anything is written. The app's *Export and issued
  documents* does the same. An old release is never regenerated.
- Changing the working project never changes an issued document.
- A missing or damaged issued document fails the retrieval and blocks the next release.
- An interrupted release leaves no apparently valid partial baseline; archive and restore keep
  every issued document.
- *Export working documents* writes the same set from the working project as a draft: it is
  not issued.

## Compatibility

A project that has a documentation set is saved as format 7 (`documentation.json`); the
previous files are kept in `.ecad/backup-before-format-7`. Projects without one keep their
format and load, save and release exactly as before. A `documentation.json` in a folder of an
older format is refused, not read.
