# Architecture

Summary of the approved architecture (owner's design doc, 25 Nov 2026). Decisions marked
*open* have a proposed default but aren't settled yet.

## Layers

```
 Editor app        CLI            MCP server            entry points
      \             |              /
       ---- command layer (undo, redo, scripting, agents) ----
                    |
   ecad-model  ecad-rules  ecad-reports                  electrical core: source of truth
        |                         |
 ecad-project / symbols / parts   ecad-view              storage and libraries | CADCraft adapter
                                    |
             CADCraft crates (geom, doc, render, io), pinned commit
```

Dependencies point downward only. The core never depends on the UI or on CADCraft.

## Data model

| Object | What it is |
| --- | --- |
| Project | The whole job: standards, numbering rules, structure, revisions |
| Page | One sheet: number (`1`, `3a`), content description, position in the project |
| Sheet | Size (A3 landscape by default), border, numbered columns (from 1 or 0) and optional lettered rows, title block; gives addresses like `2.4` (page 2, column 4) or, with rows, `A3/2F` (page A3, column 2, row F) |
| Naming | A project setting. Device tags from a format: `-{letters}{n}` (`-K1`, the default) or `{page}{letters}{n}` (`A2SB1`: page A2, letter code SB). Wire numbers one per wire (`W1`…) or one per potential: every wire of a potential carries its name (`+A100`, `L1`) or a number from a format such as `{page}{n:02}` (`P201`). Since S0 a wire that joins two numbered potentials renumbers neither: it takes the `from` side's number and `wire-numbers-differ` reports the mismatch; renumbering a wire renumbers its potential (the explicit reconciliation); global renumbering is a separate previewed operation |
| Numbering (S0) | `ecad_model::numbering`, one implementation for the editor, CLI and MCP, stored in `numbering.json` (optional; loaded last through its commands, so conflicting records are refused). Identifiers: device and cable tags, wire numbers, terminal designations per device, canonical PLC addresses, cable cores, page names. Policies per kind: **sequential** by default (after the highest ever allocated, retired included, D22) or lowest free. **Bounded resources** (PLC channels within a card's capacity, terminals of a strip of known size, a cable's cores) take the first free slot and report exhaustion, never adding anything. **Reserved** identifiers are skipped and need `Unreserve` before use; **retired** ones (what `Project::removal` frees: tags, cable tags, wire numbers, pages, D23) are never reused automatically and need `Reclaim`. Pages are inserted with a sort key between their neighbours and named `3a`/`3b` (or `3.1`, D25), so no other page changes. `ecad_model::renumber` previews wires, devices, a strip's terminals or pages and applies only to the project previewed (one undo step; ids never change). `ReplaceDevice` keeps a device's identity with explicit terminal reconciliation, distinct from removal |
| Title block | Along the bottom of every page: the last three revisions, diagram code, project, customer, designer, plant, date, the page title in two lines (e.g. two languages), the page number and the next page. Set in File > Project settings |
| Device | A real component with an IEC 81346 tag (`-K1`, `=A1+B2-K1`) and a part number |
| Function | One drawing of a device on a page (a coil here, its contacts elsewhere), with its own terminal designations (`23`/`24` for a second NO contact) |
| Symbol role | Main function (a coil or a breaker: shows a contact table of its contacts), contact (NO/NC auxiliary contacts numbered 13-14, 21-22…, or main contacts 1-2 3-4 5-6; each refers back to its main function), or single (terminal, supply) |
| Symbol library | `ecad-model::library`: about 40 IEC 60617 symbols in categories (coils and valves, contacts, operator devices, sensors and switches, protection, signalling, loads and supplies, PLC, wiring), with IEC 81346 letter codes (`-KM`, `-KA`, `-QF`, `-SB`, `-SH`, `-HL`, `-FU`, `-M`…). New projects get the library; opening an older project adds the symbols it lacks without touching its own. `ecad new-sample <dir> library` draws them all |
| Black box | A device drawn as a box with its own named terminals on any side (an inverter, a safety module, a power supply): a symbol made for it (`box.1`…), added to the project with an undoable command |
| Multi-pole device | One symbol for all poles, 8 mm apart, with the dashed mechanical link: contactor main contacts, 3-pole breaker, motor-protection breaker, 3P+N residual-current breaker, switch-disconnector with fuses |
| Contact table | Under a coil or breaker, one row per pole of each contact: `14 ⌐ 13  3/6C`, the designations around a small NO or NC contact and where it is drawn |
| Connection point | A designated terminal (`A1`, `13`) with the direction a wire leaves in |
| Connection | A wire between two connection points, with wire number, cross-section, colour |
| Potential | A net of the netlist: points joined by wires, inside junctions, and across all drawings of a potential or interruption device. Named by its potential points (device tag `L+`, `M`); two names on one potential is flagged |
| Connectivity (derived, M7a) | `Project::connectivity()` derives, in memory and without changing the files, what format 2 will store (docs/PLATFORM-ARCHITECTURE.md 4.5): a **terminal** per physical drawn point (deterministic UUID v5 from the drawing and symbol point), with its physical group (a stable `GroupId` from the drawing, not the printed number: a numbered drawing such as a strip terminal is one group with a point per side or level; any other point is its own group), its printed designation, its point in the group and its kind (PLC channels with typed, canonical addresses); a **node** per potential or interruption device (all its drawings, one node, a potential if any drawing is one) and per junction drawing; explicit **bridges**, which since M10 (PR #42, R7) are canonical project data saved in `bridges.json` (normalized terminal pairs of one device), not derived from drawings: a drawing only depicts them (a bridged symbol's points, a symbol's bridge groups, so levels stay isolated); placing a drawing creates the bridges it depicts between the terminals it creates, a repeated representation over existing terminals may only depict bridges that exist (`UnbridgedRepresentation` otherwise), removing a drawing keeps every bridge between surviving terminals, and `AddBridge`/`RemoveBridge` are the explicit engineering edits; and **ambiguities**: groups of one device that print the same designation (every group and point listed, never merged on a label), a device drawn as both potential and interruption, a junction drawn twice. `Project::netlist()` joins endpoints by wires and bridges and lists wire ends it can't resolve; potentials are computed from it. `ecad report <dir> netlist` lists it, and refuses an incomplete netlist |
| Content hash | `Project::content_hash()`: SHA-256 of the canonical JSON (sorted maps) of the project and its underlays, as `sha256:<hex>`. Stable across runs and save/load; the folder fingerprint stays the session-only change detector. Non-finite numbers are refused where they enter (`Place`, `Move`, boxes, sheet, parts, symbols) and by the hash itself, which names the first one found rather than hashing it as `null` |
| Acceptance projects (M7) | `ecad_model::conveyor::conveyor()`: the belt conveyor drawn with today's commands, its machine structure first since M8 (`conveyor::schematic_first()` is the version with the designations in the tags) (`ecad new-sample <dir> conveyor`), fictitious maker `Example`. `tests/acceptance` (crate `ecad-acceptance`) proves the M7 criteria on it and pins its reports, counts, content hash and pages; hostile cases (a coil drawn twice, a lost wire end, a junction drawn twice, a non-finite coordinate) must be reported, never merged. Expected results change only with `ECAD_UPDATE_GOLDEN=1` |
| Benchmarks (M7) | `crates/ecad-bench`: projects `conveyor`, `reference`, `synthetic` (the conveyor replicated, with an underlay); workloads open, save, edit, check, netlist, hash, render, pdf, one process each. Deterministic counts are compared with `bench/baseline-smoke.json` in CI (a difference fails); instruction counts under cachegrind against `bench/instructions-conveyor.json` (a warning); setup-subtracted heap allocation counts with Valgrind DHAT; wall clock and peak memory from `bench/run-controlled.sh` on the Legion, with prepared filesystem-cold open kept separate from process-first and warm operations. See bench/README.md |
| Interruption point | An arrow; all arrows of one device (same tag) are connected, so a potential continues on another page. Each shows where its partners are |
| Junction | A dot whose four connection points are one potential, so wiring can branch |
| Part (product) | Catalogue entry with a canonical id (`ProductId`, D7): order number, manufacturer, description; unique per manufacturer and number, so two makers' products with one number coexist. Kept in the project (`products.json`), importable from CSV (matched by manufacturer and number). Format 1's `parts.json` is read with ids from the number (`ProductId::for_number`) |
| Device parts | The products a device is built from, by id (the file keeps each number beside it), with quantities; the BOM adds them up, one line per product |
| Terminals (M10b) | Persistent entities (D2) in `terminals.json`: id, device, physical group, point key, designation. A drawing maps each of its connection points to the terminal it shows (`Function.terminals`); placing creates the missing ones (ids as M7 derived them, so format 1 converts to the same ids) or shows existing terminals of the same device, so a repeated drawing adds no endpoint. Renumbering changes the terminals' designations, never their ids or wires. Moving a drawing to another device (`Reassign`) is a rewiring: it shows that device's terminals |
| Nodes (M10c) | Junctions, potentials and interruptions are nodes (D1) in `nodes.json`, not devices: id, kind, display name, naming scope (D33), description. Their drawings bind to a node by id (`Function.node`); a lookup by name gives kind and scope and refuses ambiguity, so independent networks may share labels; only an explicit `Rebind` joins a drawing to another network. Converting format 1 keeps ambiguous mappings apart and reports them (`ecad_project::ConversionFinding`); a person saves such a conversion knowingly |
| Wires (M10d) | Every wire is in `wires.json`: id, two ends (a terminal or a node), number, cross-section, colour, cable core. Page files keep only how a wire is drawn (the drawn points and the bend). A wire can exist without a drawing (`Project.undrawn`): it is in the netlist, the wire list ("not drawn") and the checks; `DrawWire` draws it later with the same id. Renumbering, moving drawings and re-routing never change a wire's id or ends |
| PLC channels (M10b′) | A channel is a terminal of the card: its kind, address as written, symbol and comment are typed `ChannelData` on the channel terminal (`terminals.json`); `Project::property` reads them |
| Project format | Format 2 is written for projects without M9 data (M10); format 3 for projects with component-library data (D45: upgraded explicitly on the first save of M9 data, the format 2 files kept in `.ecad/backup-before-format-3`, never downgraded, untouched format 2 projects not rewritten); format 4 adds section-scoped numbering, format 5 adds equipment requirements, and format 6 adds circuit template instances. Older formats remain in use until their content needs an upgrade. Format 1 is read and converted on load. `ecad_project::upgrade_note` and `format_3_note` tell the editor and the CLI to say so first. Pages are ordered by sparse sort keys (`PAGE_STEP` apart; a reorder re-keys only the pages that move) |
| Terminal strip | A device (`-X2`) whose drawings are its terminals, each with a number unique on the strip (`-X2:3`); ordinary bridged sides are one potential; multi-level terminals retain explicit independent bridge groups, reported separately with symbol point identities; parts count once per physical terminal |
| PLC card | A device (`-KF1`) whose drawings are its channels: digital or analog input or output (DI, DO, AI, AO), numbered per card from 0 (`-KF1:3`). Each channel has an address (`I0.0`, `Q1.3`, `IW256`; new channels get the next free one), a PLC symbol and a comment. Addresses and symbols are unique in the project. The PLC I/O list reports them with what each channel is wired to |
| Wire details | Each wire can carry its cross-section (`2,5`) and colour (`BK`, upper case), shown under its number, and the cable core it is |
| Location box | A dashed rectangle on a page with a label: a location (`+A101`), a connector housing (`-XCPR1`) or a field device (`EXT`). Drawn with the Box tool, moved by its edge. Since M8 a box can **show a location** of the structure, by id: it is then labelled with that location's designation (renaming the location relabels the box; its stored text is kept for when it is unlinked), and `location-box-mismatch` reports a device drawn in it that is installed elsewhere or nowhere. Saved with the page |
| Machine structure (M8) | `ecad_model::structure`: **sections** (function aspect, `=CONV.DRV`) and **locations** (location aspect, `+CAB.P`, with a kind: cabinet, plate, door, field, junction box), each a tree of one-level names with a UUID identity, a description, a sort key; sections can be marked safety-related. Designations are computed from the tree and the project's **convention** (D4: levels joined by `.` or by repeating the sign, function or location aspect first, either aspect left out; the default is `=CONV.DRV+CAB.P-K1`). A device refers to its section and location by id (`devices.json`); its **full designation** is computed (D3) and is what reports print; a device in neither is its tag, so a project without structure prints and saves exactly as before. Commands: `AddSection`/`UpdateSection`/`RemoveSection`, the same for locations, `AssignDevice`, `SetConvention`; names are letters, digits and `_`; siblings are unique case-insensitively; cycles, missing parents and removing anything in use (children, devices, linked boxes) are refused. A device is **safety-related** when marked or when its section or one above it is (`Project::is_safety_related`). `Project::propose_structure` reads tags that embed `=`/`+` (`=CONV.DRV+CAB.P-K1`) into sections, locations and assignments with ids from the paths (UUID v5), shortening the tags so no printed designation changes; clashes and unreadable tags are left and listed. Saved in `structure.json` (only when there is a structure; a save without one deletes it), loaded before the devices, parents first; a hand-edited file out of order still loads if it is a tree. **Identity:** sections and locations share one id namespace, nil ids are refused, and removed ones' ids are retired (kept in the file, restored by undo), so no id is ever given twice; trees are at most 16 levels and 10 000 entries per aspect. **Names (F01):** a tag or full designation of one device is never a tag or full designation of another, checked after every command that can change one (and at save and load); references (`script::find_device`: a device's tag, full designation, `id:<UUID>` or bare UUID, every reading collected and deduplicated by identity; points as `REFERENCE:POINT`) that could mean two devices are refused, a UUID that is also another device's tag included; tags are never reinterpreted or forbidden. Tags stay unique project-wide (D44; section-scoped numbering is the optional S2 milestone) |
| Relabelling (M8, D3) | Any change to a device's printed designation (renaming or moving a section or location, reassigning a device, changing the convention, renaming a device, renumbering) is a **relabelling**: the change impact lists every device before and after (`Impact.relabelled`, with sections and locations in `Impact.structure`); it needs the same separate authorisation as a global operation in the app (and for `ecad apply`), is never applied by trusted automation, and in the desktop session is previewed and changes nothing until confirmed. Relabelled devices are analysed like changed ones, so relabelling directly or indirectly safety-related equipment (the conveyor's -F3) is a safety impact. Section safety is classified independently of what is in the sections; the impact lists every section whose classification changes. An assistant can't take anything out of safety: moving a device out of a safety-related section, moving, removing or unmarking such a section (even empty, even as a no-op unmark, even transiently inside one change set), or removing a device safety-related through it, is refused at prepare and again, step by step, when a stored proposal is replayed; automation refuses any safety impact. In the desktop a device rename, a relabelling and any safety-impact structure edit are previewed and confirmed |
| Plug connector | A device (`-XD1`) whose drawings are its pins, numbered like terminals on a strip (`-XD1:3`), both halves one potential; listed in the terminal diagram |
| Layout page | A page with a mounting plate (width × height in mm) instead of a schematic, drawn at the largest standard scale that fits (1:1 … 1:50). On it: DIN rails (TS 35), cable ducts (`60 x 80`) and device footprints, each at a position in plate millimetres from the lower-left corner, across or upright. Rails are hidden behind the devices on them; devices too narrow to write in share a label above (`O3KA0/1/5/6`). Saved with the page |
| Device footprint | Width × height from the device's parts that have a size (catalogue column "Size", CSV `width`/`height`/`depth`), side by side and counted as the BOM counts them: a strip's terminals once per terminal, end brackets once per strip. Without sizes: one module, dashed, and a check. A device is on one plate position at most; `ecad report <dir> panel-cut-list` lists the rails and ducts to cut |
| Wire length | Estimated from the layout: from the middle of a device's footprint straight across and along (no slants) to the centre line of its nearest duct, along the ducts by the shortest way, and out of the duct nearest the other device; plus a spare length at each end (150 mm), rounded up (to 50 mm), both in the project settings (spare 0–10000 mm, rounding off or 1–10000 mm, checked on load too). Ducts join only where their footprints overlap or touch. If the nearest ducts aren't joined the wire is measured straight across and marked `straight`, even when a farther duct would connect: wires don't cross the open plate to reach one. An end on a junction, potential point or page arrow counts from the one other placed device on its potential on that plate and the length is marked `inferred`; with none or several, or both ends like that, there is no length rather than a guess. Nor is there for a wire to a device not on a plate (a motor). The wire list shows `length_mm` (0.1 mm), `route` and `length_basis`; `wire-totals` adds metres up by cross-section and colour (to the millimetre, matching the wire list), counts inferred and unestimated wires, leaves out cable cores, and is exported whenever the project has a layout. Not modelled: terminal positions within a device, duct fill, bend radii |
| TIA Portal tag table | The PLC channels as TIA Portal PLC tags: an Excel file (`tia-plc-tags.xlsx`, sheet `PLC Tags`, columns as TIA Portal's English export) written with the reports. Name: the channel's symbol, or `KF1_DI3` (card and channel, `_2`… if taken) without one; `Bool` for digital, `Int` for analog; the address canonical with `%` (`%I0.3`, `%IW256`; `i 00.3` is the same address, and the model refuses it on a second channel); the channel's comment; all in `Default tag table`; HMI visible and accessible, **not writeable** (an HMI writing to an I/O tag is the PLC programmer's decision). Left out and listed: channels without an address, with one that isn't an input or output of their kind, or sharing one with another channel. With PLC channels the file is always rewritten (the header alone if none can be a tag); without, an older one is removed. Import (File > Import TIA Portal tags, `ecad import-tia`) reads a TIA Portal export (English or German titles; at most 16 MB, 128 MB unpacked, 200 000 rows), matches tags to channels by canonical address, and sets symbols and comments in one undoable step. Nothing changes if two channels share an address. Empty cells change nothing; the export's own made-up name coming back stays unset (so a rename in TIA to exactly that name is not applied). Listed, not applied: tags at other addresses, at a channel of another kind, addresses given twice with different names or comments, and rows without name or address; an exact repeat of a row counts once |
| Underlay | An existing drawing (DXF ASCII or binary, or DWG R13 and later, read by CADCraft in `ecad-view`) shown faintly behind a page to redraw over: model space, or the first layout with content if model space is empty. Read in a **worker process** (a copy of the program started with `--underlay-worker`; `ecad_view::worker`), so a hostile or broken file costs only that import: the reply is size-capped, timed out after 5 minutes, and checked as untrusted. The worker has no OS memory limit (that needs `unsafe` system calls, which the workspace forbids); inside it the file is at most 64 MB, read with a bounded reader, and the flattening is estimated before anything is drawn (nested blocks, arrays, text, hatch patterns, dimensions; blocks nested over 32 deep or in a loop are refused) and counted again before anything is copied: at most 2 million points. Flattened once into polylines and filled triangles (linetypes drawn continuous), from the lower-left corner of what is drawn, rounded to 0.001. Units from `$INSUNITS` (mm, cm, m, inch, feet), chosen on import, or assumed mm and said so; placed at real size where drawn if that is on the sheet, otherwise fitted. Validated in the model: polylines of two points or more, every point within the declared size, and within 10 km of the page once placed. Saved compact in `underlays/<page-id>.json`, read back with a 96 MB limit; fingerprints and saves read files in pieces. The geometry is shared between copies of the project. Reference only: not snapped to, not checked, never exported. Import, show/hide, place and remove are each one undo step (Pages panel, `ecad import-dxf [--units]`, `ecad remove-underlay`). Tested against outside files: docs/UNDERLAY-INTEROP.md |
| Cable | Tag (`-WM1`), type (`4G2,5`), number of cores and shield. Its wires are marked with a slash and joined by a dashed line, with the tag and type beside them. A core is used once per cable; a cable with wires can't be removed. Saved in `cables.json` |

Every object has a stable UUID; tags and names are attributes. Implemented so far: project,
page, symbol, device, function, connection point, connection, routing, commands and undo.

## Checks

`ecad-rules` reads the model and lists what looks wrong; it never changes anything. The editor
reruns it after every change (cached per revision) and shows the result in the checks panel,
where clicking a finding opens its page and selects the symbol or wire. `ecad check` prints the
same list and exits with 1 when there are errors, for use in CI.

| Rule | Severity | Finds |
| --- | --- | --- |
| `potential-clash` | error | Differently named potentials (L+ and M) connected |
| `wire-number-shared` | error | One wire number on two different potentials |
| `wire-numbers-differ` | warning | With one number per potential: a potential whose wires carry different numbers |
| `unconnected-point` | warning | A connection point without a wire |
| `junction-unused` | warning | A junction joining fewer than three wires |
| `wire-end-missing` | error | A wire ends on a connection point its symbol no longer has: the netlist is incomplete |
| `mixed-logical-roles` | warning | A device drawn both as a potential point and as an interruption point; one node, named as a potential |
| `shared-designation` | warning | Two drawn points of one device print the same designation (drawn twice, or numbered twice); kept apart until reconciled |
| `junction-drawn-twice` | warning | A junction device drawn more than once; each drawing is its own junction |
| `lonely-interruption` | warning | An interruption point without a partner of the same name |
| `wire-unnumbered` | warning | A wire without a number |
| `missing-part` | warning | A device without a catalogue part (missing from the BOM) |
| `plc-no-address` | warning | A PLC channel without an address |
| `cable-cores` | warning | A cable carrying more wires than it has cores |
| `overlap` | warning | Two symbols overlapping on a page |
| `location-box-mismatch` | warning | A device drawn in a box that shows a location, but installed elsewhere or nowhere (M8) |
| `unassigned-device` | warning | The project has sections or locations, but a drawn device is in none (tags that write their structure as text are left to a proposal from tags) |
| `tag-embeds-structure` | warning | A device in a section or location whose tag also carries `=` or `+`, so its designation prints them twice |
| `ambiguous-designation` | error | Two devices named alike by tag or full designation: only in a project damaged outside Electric Studio, since the model refuses it; blocks release |

Some mistakes can't be made at all, because the model refuses the command: duplicate device
tags, wire numbers, terminal or channel numbers, PLC addresses or symbols, and a second wire on
one connection point.

## Drawing output

`ecad-view` turns each page into a CADCraft drawing and writes it with `cadcraft-io`:

- **PDF**: the whole project in one file (`drawings.pdf`), one A3 landscape page per page, in
  page order, at 1:1. CADCraft plots sheets of one drawing, so the pages are laid side by side
  in a working drawing and each PDF page plots its sheet's window. Text is CADCraft's stroke
  font drawn as outlines: it prints like the screen but isn't searchable yet.
- **DXF** and **DWG** per page, with symbols as blocks and the device tag as a `TAG`
  attribute. DWG goes through CADCraft's DWG bridge (the `acadrust` crate, MPL-2.0, used
  unmodified). That bridge is meant to run untrusted input in a child process; we only write
  drawings this process just built, so it runs in process.
- **PNG** per page, as a preview.

File > Export drawings… and `ecad export` write all of them.

## Editing

`ecad-editor` holds all editing behaviour without any UI toolkit: Select (click, drag with
grid snapping, R to rotate, Delete), Place (new device with the next free tag) and Wire (click
two connection points; the next free wire number). A shell feeds it pointer events in page
millimetres and keys, and draws `Editor::base` (the page as plain polylines and triangles from
`ecad-view`) plus `Editor::overlays` (markers, outlines, rubber band, ghost symbol).

On a layout page the editor works in plate millimetres (the page's `PanelFrame` maps the
pointer): Select picks a device before the rail under it and a rail before the duct behind it;
dragging moves an item on a 5 mm grid, and a device whose middle comes within 30 mm of a rail's
centre line sits on it; R turns an item upright, Delete takes it off (a device goes back to the
"Not on a plate yet" list). The Rail and Duct tools draw along the drag, which becomes the
item's centre line; a device picked from the list is placed with one click, snapped onto a rail.
Every change is one undo step. Deleting a page takes its plate and items with it.

CADCraft's own editing engine is not used: it treats the drawing as the source of truth, which
is the opposite of this design. Only its drawing, rendering and file output are used.

## Engineering interface (AI0)

One registry, `ecad_editor::registry`, defines the typed queries and operations that the
editor's scripted paths, the CLI (`ecad run`, `ecad prepare`, `ecad operations`) and the MCP
server share. The MCP tools are generated from it.

Each operation has a class: query, edit, numbering, import, global or safety. It is lowered on
a scratch copy of the project into the model `Command`s it would execute, so a proposal stores
exactly what applying it will run.

Consequential edits go through `ecad_editor::change`:

1. `prepare` builds a `ChangeSet` with its actor, base revision, operations, scope and
   commands. Its hash covers all of these.
2. `preview` compares before and after. It reports the affected devices, terminals and wires
   with their old and new identifiers, the pages, the check delta, and the direct and indirect
   safety impact. The safety impact covers devices marked safety-related, devices sharing an
   unnamed potential with a safety terminal, and cables carrying one.
3. Approval happens in the app only. It is bound to the proposal hash, the committed revision,
   the scope and the preview digest.
4. The apply is transactional: the change, the consumed approval and the change record are
   committed together under the folder lock.

Actors are assigned by trusted host code:

- the app records a person, by OS user;
- the CLI records the OS user, host, command line and version;
- MCP records an assistant, by the client's claimed name and version and a session id;
- outside changes are recorded as External.

### Committed state (D43)

`.ecad/state.json` is the committed manifest:

- the project identity and generation;
- the engineering content digest, a hash of the canonical rendered files;
- SHA-256 and size for every engineering and workflow file (`proposals/`, `approvals/`,
  `changes/`).

It is committed in the same store transaction as the files. `.ecad/objects/` keeps the last
committed contents, addressed by hash.

A revision is `project@generation:content`. Its generation advances only when the content
changes, so content that returns to an earlier value is still a later revision.

The manifest is verified at open, preview, apply and save:

- Unsafe paths are refused: absolute paths, `..`, devices, case collisions and symlinks.
- Changed, missing, damaged and added files are reported and block applying and saving until
  a person reconciles them. The person either restores the committed files, with the changed
  ones quarantined, or accepts the changes as a new generation, recorded as External, which
  revokes outstanding approvals.
- Unexpected files are listed and ignored.
- A folder without a manifest is adopted as generation 1. Its files stay byte for byte as they
  are: a format 1 project stays format 1 until a person saves it.

### Entry points

Everything that changes a project, and how it routes:

| Entry point | Changes | Route |
|---|---|---|
| Desktop app: canvas, inspector, panels, dialogs (`UiEvent`s such as `PointerUp`, `Key`, `Rename`, `AddPage`, `RenumberTerminal`, `ConfirmRenumbering`, `ImportTiaTags`, `ImportUnderlay`, `SetSafetyRelated`, `SetAutomation`) | Edits, numbering, imports | `Session` → `Editor` → `Command`s with undo; a person's save commits them under the manifest with an Edits change record (actor: the person, steps: the undo labels) |
| Desktop app: Proposals (`ReviewProposal`, `ApproveProposal`, `ApproveForCli`, `RejectProposal`) | Applies proposals | Review; then apply as one undo step and one commit with the consumed approval and a ChangeSet record, or an approval for `ecad apply`, or a Rejection record |
| Desktop app: reconciliation (`AcceptOutsideChanges`, `RestoreCommitted`), `VerifyProject` (cancellable task), `ReleaseCheck` | Reconciles the folder | `state::accept` / `state::restore`, with records |
| `ecad check`, `export`, `report`, `numbering`, `renumber` (preview), `operations`, `proposals`, `preview`, `revision`, `verify` | Nothing | Read only |
| `ecad import-tia`, `import-dxf`, `remove-underlay`, `reserve`, `unreserve`, `retire`, `reclaim`, `run <operation>` | With `--apply` only | Scoped trusted automation: the class must be in the project's automation scope (set in the app); global and safety-impact changes are refused; Automation record. Without `--apply`, a dry run |
| `ecad renumber --apply` | Refused | Global: `ecad prepare` then `ecad apply` |
| `ecad prepare`, `ecad apply <id> --expect <revision>` | Proposal, then apply | `change::save_proposal`; `change::apply_approved`, which consumes an app-issued CLI approval atomically; refusals recorded |
| `ecad new-sample` | Writes a new folder | Creates a project; not an edit of an existing one |
| Desktop app: Engineering states (`OpenPackage`, `CreateBaseline`, `ReviewPackage`, `ReviewRelease`, `ReviewInstallation`, `ReviewCancelPackage`, `ReviewReopenPackage`, `ConfirmLifecycle`, `ArchiveProject`, `RestoreArchive`, `VerifyObjects`) | Baselines, packages, installation, archives (S1) | `ecad_editor::lifecycle` as the person; binding actions reviewed, then confirmed against the reviewed revision |
| `ecad states`, `baseline list/show/verify/issued`, `change-report`, `package status`, `objects verify` | Nothing (`objects verify --repair` quarantines damaged objects) | Read only |
| `ecad baseline create`, `package open`, `archive`, `restore`, `objects cleanup --apply` | Draft baselines, opening a package, archive files, a new restored folder, unreferenced objects | Trusted CLI automation; approving, releasing, confirming installation, cancelling and reopening are refused (the app's) |
| MCP server (`ecad-mcp`) | Proposals only | Queries; `prepare_*`, `prepare_change`; `--write` refused |
| `ecad_editor::script` | — | Name lookups used by the registry; no separate edit path |
| Scripts in the repository (`bench/run-controlled.sh`, `tests/acceptance/ambiguous/make.py`, `crates/ecad-mcp/tests/client/check.py`) | Test and benchmark folders only | Not product entry points; `check.py` uses the MCP server |

### Trust boundary (D31)

This is application-level enforcement inside Electric Studio, not a security boundary:

- A program with write access to the folder can change any file. Electric Studio detects such
  a change at its next open, preview, apply or save, and refuses to build on it until a person
  reconciles it.
- Actors are recorded as each interface asserts them. There is no enterprise authentication.
- An agent that controls the desktop itself (clicking the app's buttons) is outside the
  boundary.

## Component library (M9)

One canonical product schema (`ecad_model::Part`, extended additively by `ecad_model::product`),
with kinds (commercial, generic, custom), completeness, per-field provenance and a separate,
value-bound verification. Libraries are folders (`ecad_project::library`) with a transactional
manifest and durable, content-addressed `objects/` (revisions, source snapshots, reports,
assets), kept apart from AI0's last-commit cache. Imports read files into neutral candidates
(`ecad_exchange::products`: bounded CSV, admitted and worker-isolated Excel), plan identities and
three-way conflicts against each source's last import (`ecad_model::catalogue`), and apply only
the reviewed plan as one transaction with a report. Projects take pinned, self-contained copies
(revision and assets in the project's own `objects/`), refresh them three ways, and replace a
device's product keeping the device, with explicit terminal reconciliation
(`Project::plan_replacement`, registry class `replace`). Release blocks on unresolved
selections, incompatible selections, unreconciled terminals, missing objects and required
verifications. After the independent review (F01–F09): one product resolver for every
reference; compatibility from the data (absent ratings are findings) with selections
re-evaluated on every check; one consequence test (`Project::product_consequences`) that makes
any terminal-pattern, classification, first-selection or removal effect a person-reviewed
replacement on every path (D46); a contained workbook worker (D48, `crates/ecad-isolation`: resource limits, Landlock
and a seccomp allowlist on Linux; a less privileged AppContainer and a job object on Windows;
macOS deferred); library commits bound to the library's
id, generation and manifest digest, with every managed path guarded; exact, reported direct
imports (D47); the content hash over the canonical object closure; desktop library authoring
and an explicit layout-item migration to product ids. Details: [LIBRARY.md](LIBRARY.md).

## Circuit templates (M12)

`ecad_model::templates` validates revisioned, declarative definitions and plans one batch
of existing model commands. Each instance pins the complete definition and its digest,
effective parameters, and explicit terminal or node port bindings. UUID v5 derives the
generated identities from the instance and local keys. The live engineering entities are
saved in the project's ordinary device, terminal, node, wire and cable files. The instance
record and its relative drawing are kept in `circuit-templates.json` (format 6). Template
instantiation uses the existing registry, change preview, safety review and lifecycle gate.
See [Circuit templates](CIRCUIT-TEMPLATES.md).

## Native CAD geometry (C0)

`ecad_model::cad` owns page annotations (line, polyline, arc, circle, rectangle, text, hatch,
image, dimension, block insert), layers with attribute inheritance and a deterministic rendering
order, and blocks with attributes, with validation and resource limits (cycles, nesting,
expansion, points, text, image size). Eight commands with exact inverses edit them; none touches
connectivity, devices or numbering. `ecad_view::cad` is the single mapping onto CADCraft entities
for the screen, PNG, PDF, DXF, DWG and SVG (`page_svg`), with `export_notes` listing lossy
conversions. Storage: `cad.json`, the page files' `annotations`, images in `objects/` (format
10). See [Native CAD](NATIVE-CAD.md) and [C0_REVIEW.md](C0_REVIEW.md).


**Interactive tools (C1).** Geometry algorithms the tools need (curves, key points, intersections,
perpendicular feet, grips, dimension status) are small model functions in
`ecad_model::cad::geometry`. The tools, snapping (a bounded, per-revision index), selection and
grips are interaction state in `ecad_editor::cad`; a gesture commits one command batch through
the editor (one undo step), and previews are overlays. Shared edits (`cad::edit`) back both the
tools and the registry. The app only sends events and paints. See [C1_REVIEW.md](C1_REVIEW.md).

## Functional modules (M16)

`ecad_model::modules` composes circuit templates into a machine unit: typed parameters,
external interfaces, declared sections and requirements, and circuits pinning template
revisions by digest with parameter mappings and port bindings. It adds no connectivity model:
`instantiate` validates, then plans `AddSection`, `PutRequirement`, M12 instantiation and
`LinkRequirement` on a scratch copy and returns one batch, with identities derived from the
instance UUID and the project's numbering. `plan_update` and `plan_removal` report what they
would regenerate, rebind or destroy as conflicts instead of doing it. Instances retain their
definitions; `modules.json` (format 9, only with a module instance) stores each definition
once by content digest. Libraries: `ecad_project::module_library`. Registry
`registry/modules.rs`; desktop `session/modules.rs`. See
[Functional modules](FUNCTIONAL-MODULES.md) and [M16_REVIEW.md](M16_REVIEW.md).

## Baselines, engineering states and change impact (S1)

Persistence is in `ecad_project::lifecycle`; operations in `ecad_editor::lifecycle`, the change
report in `ecad_editor::report`, archives in `ecad_editor::archive` and
`ecad_exchange::archive`; the registry's entries in `ecad_editor::registry::lifecycle`. User
guide: [ENGINEERING-STATES.md](ENGINEERING-STATES.md).

- **Baselines** (D26, D27): `baselines/<id>.json` records (kind, provenance, every engineering
  file's SHA-256 and size, the durable objects its content references, issued documents) with
  their contents in the durable `objects/` store. Creation stages and syncs every object, then
  commits the record through the journal with the manifest: no baseline, or a complete one.
  Verification checks every object; an incomplete or damaged baseline is never opened or
  restored.
- **Modification packages** (D29, D36, D40): `modifications/<id>.json`, one open (proposed or
  approved) at a time, with its base baseline, the exact approval (revision and comparison
  digest), its release, its installation and an event history; each transition is one commit
  with a change record (kinds `baseline`, `package`, `installation`).
- **The gate** runs inside the one engineering commit path (`state::commit`): once an as-built
  baseline exists, a change to engineering content needs an open package, and a change while it
  is approved returns it to proposed in the same transaction, naming the change records.
  Lifecycle transitions (cancel, reopen, installation deviations, restoring a baseline) pass it
  explicitly. The desktop editor closes engineering edits (`Editor::set_locked`) until a
  package is open; viewing, checking, exporting and preferences are untouched.
- **Installation** builds the as-built from the exact released baseline (id and record hash)
  plus reviewed commissioning deviations, never from the working project; a later revision's
  pending changes stay in the working project and its package is rebased.
- **Cancel and reopen**: cancel snapshots the working state as a package baseline and restores
  the base; reopen merges base → snapshot onto the current project by stable id (three-way,
  `lifecycle::merge3`), refusing any conflict.
- **Change report** (D28): AI0's `change::compare`, read as equipment (added, removed,
  replaced, modified, relabelled), products, terminal reconciliation, connectivity, drawings,
  reports, physical work, safety, pending installation against the latest as-built, and issued
  documents whose regenerated content differs. `ecad change-report --since`.
- **Archive and restore** (D38, D43): a ZIP with the committed project, workflow records,
  manifest, retained contents and every reachable durable object, with a SHA-256 manifest;
  restore admits it through `zipsafe` limits, writes a staging folder, verifies the manifest,
  every baseline and every object, then renames it into place. Cleanup marks every object
  reachable from the working project and every baseline, and deletes only unreferenced ones
  older than a grace period, rechecked under the lock.

## Project files

A project is a folder of pretty-printed JSON: `project.json`, `devices.json`,
`symbols/<id>.json`, `pages/<page-id>.json`, and (M9, format 3) `libraries.json` and the durable
`objects/<sha256>` its products' pinned revisions and assets need. S1 adds the workflow
records `baselines/<id>.json` and `modifications/<id>.json`, whose contents also live in
`objects/`. Output is stable (sorted, no timestamps) so it
diffs cleanly in git. Loading replays everything through the model's commands, so a broken
hand edit is rejected with the file named.

## Standards

IEC 60617 symbols, IEC 81346 reference designations, IEC 61082 documentation, IEC 60204-1
machine wiring rules. ANSI/NFPA 79 later.

## Decisions

| Decision | Status |
| --- | --- |
| Incremental engineering and as-built preservation: an operation changes only what it names; numbering never changes as a side effect; baselines and change impact without git (docs/PLATFORM-ARCHITECTURE.md section 12) | Approved in principle (D9, D22–D28, 2026-11-27); revision under review |
| Machine-centric platform: structure, requirements, products, devices, connectivity and representations as separate layers; schematic-first stays fully supported (docs/PLATFORM-ARCHITECTURE.md, docs/ROADMAP.md) | D1–D43 resolved with conditions (2026-11-27); final revision under architecture review |
| Separate product from HMI Studio, with no direct tag exchange: HMI tags come in from TIA Portal, which gets them from the TIA tag table | Decided (2026-11-27) |
| CADCraft crates as libraries, not a fork | Decided |
| Milestones M0 to M6 with an MVP gate after M4 | Decided |
| UI technology: egui, a thin shell (`apps/ecad-app`) over `ecad-editor` | Decided in M1b (docs/UI-DECISION.md) |
| Project files: a folder of JSON files | Implemented in M1a |
| MCP server (`ecad-mcp`): stdio, hand-written JSON-RPC (no async runtime); tools generated from the engineering registry; queries and proposals only, approval in the app (`--write` removed) | M6b; proposal-only since AI0 (docs/MCP.md) |
| Engineering interface: one registry, change sets approved in the app, CLI authority classes, committed manifest and retained contents, change records | Implemented in AI0 (above) |
| Component library: canonical schema, libraries with durable objects, imports with three-way conflicts and reports, pinned project copies, replacement with terminal reconciliation | Implemented in M9 with review corrections F01–F09 and owner decisions D45–D47 (docs/LIBRARY.md); in verification, not accepted |
| Project saves: all-or-nothing (staged files, a journal as the commit point, recovery on open), one saver at a time (`.ecad-lock`), refused over someone else's save (folder fingerprint) — in the editor and the MCP server alike | Implemented in M6b (`ecad_project::store`) |
| Licence and business model | *Open*, no licence until the owner decides |
| IEC first; Windows and Linux first | *Open*, proposed |
