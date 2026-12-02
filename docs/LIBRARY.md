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

For BMEcat XML and ETIM xChange JSON, see [Manufacturer catalogue import](MANUFACTURER_IMPORT.md).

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
- The parent admits a workbook **by streaming** (`zipsafe::scan`): every entry decompressed
  through a small buffer and counted, its XML scanned for DTDs across chunk boundaries,
  nothing kept. The worker admits it again in full, sheet extents included.
- Workbooks are then parsed in the **contained worker** (`--table-worker`, a copy of the
  program, F04), contained by `ecad-isolation` before it reads a byte: see "Workbook worker
  isolation" below. Production has no in-process parse: without a worker, or where it can't
  be contained, an import is refused. Tests use the real worker (`ecad`, or the acceptance
  crate's `table-worker`).
- No formula is evaluated, no macro run, no external link followed. `.xls`, `.xlsb` and
  `.ods` are refused: save as `.xlsx` or `.csv`.
- No network, no outside file reads.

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
- **Product references** (F01) are resolved once, everywhere (`catalogue::resolve_product`):
  `id:<UUID>` (or a bare UUID), the order number, the company code, the manufacturer-qualified
  label (`Example EX-CT-9`) and the order and old numbers it is known by, all collected and
  deduplicated. Two products are refused, naming each by id; so is an `id:` selector that is
  also some product's literal number. In libraries, `lib:<library>/<reference>` names the
  library; an ambiguous reference in the preferred library stops there (a less preferred one is
  never used for it); while a listed library can't be opened, unqualified references are
  refused; a name two listed libraries share is refused (use the id or position).
- **Replace / select** keeps the device: id, tag, section, location, drawings, wires, PLC
  assignments, layout position. The plan proposes a mapping from each existing terminal to the
  new product's pattern, by designation and then by function; a person confirms or edits it
  (`mapping=13=23 21=`): each target must be a terminal of the new pattern, used once, of the
  same role. Mapped terminals keep their `TerminalId`s and so their wires; unmatched ones are
  kept and flagged (`unreconciled-terminal`, a release blocker) until a person maps them, adds
  a product that has them or moves their wires and drawings: a wired or drawn terminal without
  a match can't simply be accepted (F02).
- **Compatibility** (F02) is checked against the design definition (the generic product the
  device was designed with, or the one the new product realises): realised or declared
  compatible; rated current, power and voltage at least the definition's; the same coil
  voltage. A required rating that is missing or can't be read is a finding: absent data never
  implies compatibility. Larger footprints and clearances are reported. An incompatible product
  is refused unless accepted explicitly; the device's **selection** then records the product,
  its definition and the findings accepted. The selection is evaluated again by every check and
  release (after edits, refreshes and reopening): `incompatible-selection` blocks release while
  a finding stands, so an accepted draft never becomes releasable. This is not M11's
  requirements engine.
- **Consequential changes** (F03, D46) go through one test, `Project::product_consequences`,
  whatever the path (registry, change sets, CLI automation, the app's part controls): a wired
  or drawn terminal newly without a terminal of the device's products; a selection newly
  incompatible or no longer among the device's products; a first product for a device already
  wired, drawn or safety-related; a device's last product removed; a used product's kind,
  class, safety, mechanical or realised definition changed. Such a change is a replacement:
  `refresh_product`, `revise_product` and `remove_device_product` are the `replace` class;
  `edit_product` and `add_device_product` refuse it (ordinary data, accessory and quantity
  edits stay ordinary); a change set gains the `replace` class from its effect; automation
  refuses it; the app previews it with its mapping, findings and safety impact, a safety impact
  confirmed explicitly. Unmatched terminals are computed from the products' terminal patterns,
  not only stored as flags, so no path can drop one silently.
- **Layout items** (F09): rails and ducts named their part by number. `link_panel_products`
  migrates them to product ids, explicitly and previewed: each number naming exactly one
  project product is linked (quantities, positions, lengths and the number kept); a number
  two makers share is refused (link each item with `item=` and `product=`); unknown numbers
  are listed and left. The BOM and the cut list order linked items by the product; a product a
  layout item names can't be removed.
- **User-created products** (`create_product`): generic, custom or commercial, entered and
  unverified. `complete_product` and `verify_product` are a person's acts (class `verify`):
  assistants can't, automation can't `--apply` them. A completion is bound to the product's
  definition as it stands (its hash): any later change makes it a placeholder again.
- **Verification** (F07): every product in use participates (device products, design
  definitions, location products, layout items). No provenance is never verification. All
  data of a safety-related device's products is always required, whatever the policy; for
  the rest the project's policy decides by origin (`set_verification_policy`, a person's act:
  imported and suggested by default, entered optionally). A verification is bound to the value
  verified. Records (`add_catalogue_part`), lists and packages bring no verification or
  completion: only a person verifies, here.
- **Direct imports into a project** (F06, D47): the preview keeps the exact plan, the exact
  commands, their impact (product consequences and safety included), the project state and
  the source's digest. Confirming applies those commands, only if the project is unchanged; a
  decision on an older state is refused; a safety impact needs an explicit confirmation. Each
  import (applied, unchanged, cancelled or refused) leaves a report, written with the
  engineering files in the next save, one transaction.
- **Objects** (F08): the content hash covers the canonical closure — each pinned revision, the
  assets that revision names (even ones the current copy no longer does) and the current
  assets — loaded to a fixed point on open. Earlier revisions retained after a refresh stay
  in `objects/` (history) and aren't content. A missing, damaged or foreign pinned revision is
  reported, blocks release and refuses exact applies and automation.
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
  project's products) and the product-change preview (terminal mapping, compatibility and
  consequence findings, conflicts to decide, safety impact with its own confirmation); the
  Parts window's part controls and list import are previewed and confirmed the same way.
  **Library authoring** (F09): create a library and list it for the project; create, edit and
  verify its products; import a list with conflicts decided; each previewed and committed as
  one revision against the generation and manifest digest previewed (a library changed
  meanwhile refuses it). No CAD or geometry editing (C2).
- `ecad library add <lib> <project> <product>`: the dry run prints the plan to pass to
  `--apply --expect`: a digest of the library (id, generation, manifest digest), the
  product's exact revision bytes and its assets' contents (F05). A generation alone no longer
  binds it.

## Workbook worker isolation (F04, D48)

Supported: **Excel `.xlsx` and `.xlsm` on Windows and Linux**, parsed in a contained worker;
macros in `.xlsm` are listed as ignored and never run. **CSV on every system.** Refused
everywhere: `.xls`, `.xlsb`, `.ods`. Refused on macOS: workbooks (deferred; CSV works).

**Threat model.** A manufacturer list is untrusted. A hostile workbook may try to exploit
the ZIP, XML or spreadsheet parser to read the user's files (projects, libraries, keys),
write or plant files, reach the network or local services, start programs, signal or
attach to other processes, exhaust memory or CPU, hang, or feed the editor a crafted reply.
The aim is that a compromised parser can do none of these, and that whatever it does the
import fails closed with nothing written. Out of scope: kernel or hypervisor exploits, and an
attacker who already runs code as the user.

**Linux** (`ecad-isolation/src/linux.rs`, safe Rust over maintained crates: `landlock`,
`rlimit`, `seccompiler`, except the descriptor closing between fork and exec). The parent starts the worker with an empty environment in `/` and
three descriptors (stdin and stdout pipes, stderr `/dev/null`): between fork and exec the child
closes every other descriptor (`close_range`), including ones the parent itself inherited
without close-on-exec (a launcher's, a build tool's job server). The worker, first thing, before reading input:

1. refuses set-uid or set-gid execution, and any inherited descriptor beyond 0, 1 and 2;
2. sets resource limits (read back): address space (3 GiB, or less if the parent asks), CPU
   time (125 s), file size 0, core 0, processes 0, locked memory 0, message queues 0;
3. applies Landlock (ABI 4): every filesystem access and TCP bind/connect handled, none
   allowed, fully enforced or refused;
4. limits itself to three descriptors;
5. applies a seccomp-BPF **allowlist** (`no_new_privs`): read, write, close, `fstat` on an
   open descriptor, memory management (never executable), futexes, time, sleeping,
   randomness, its own signal mask and handlers, `tgkill` to itself only, exit. Every other
   system call returns `EPERM`: all sockets (TCP, UDP, Unix, abstract, netlink, raw), System
   V and POSIX IPC, `pipe`, `dup`, `memfd`, `fork`/`clone`/threads, `execve`, `ptrace`,
   `kill`, `ioctl`, `open`/`openat` of any path, `mmap`/`mprotect` with execute.

`RLIMIT_NPROC` is defence in depth only (privileged users are exempt): the filter is what
refuses process creation. Root is not refused: with the allowlist no privileged system call
remains. Without Landlock ABI 4 (Linux 6.7+, enabled), seccomp, or on an architecture the
filter compiler doesn't know, the worker refuses and the import fails.

**Windows** (`ecad-isolation/src/windows.rs`, the workspace's one module with `unsafe`,
over Microsoft's `windows-sys`). The parent, without administrator rights:

1. creates (once per user) or derives the AppContainer profile `ElectricStudio.TableWorker`,
   with **no capabilities** (no `internetClient`, no `privateNetworkClientServer`, no
   library or user-folder capabilities);
2. (one thread at a time: concurrent first registrations of a profile race) grants that
   AppContainer read and execute on the worker program file (an installed
   program usually allows app containers already);
3. creates a job object: one active process, per-process and job memory limit (3 GiB),
   per-process CPU-time limit (125 s), all UI restrictions (desktop, clipboard, global
   atoms, user handles, system parameters, exit), kill on close, die on unhandled exception;
   no breakaway allowed;
4. creates the worker **suspended** (`CREATE_SUSPENDED`, `DETACHED_PROCESS`: no console,
   whose host would be a second process) with an extended attribute list: the AppContainer's
   security capabilities, as a **less privileged AppContainer** (the `ALL_APPLICATION_PACKAGES`
   opt-out; Windows 10 1703 and later) — no fallback to a plain AppContainer, which keeps
   Winsock and only filters traffic; the explicit handle list (the worker's two pipe ends
   only, so no other inheritable handle reaches it); the job list (the job applies from
   creation); the child-process restriction; an environment of system and profile locations
   only (Windows derives the AppContainer's own folders from them); its working folder the
   system folder;
5. verifies, while it is suspended, that it is in the job and that its token is a
   less privileged AppContainer token with no capabilities; only then resumes it. Any failure terminates
   the never-run process and refuses the import.

Both the parent (while suspended) and the worker (`verify_self`, before reading) independently
verify LPAC containment via `DuplicateToken` (`SecurityIdentification`) and `AccessCheck`
against in-memory absolute security descriptors: a positive control granting the user and
exact package SID (`TokenAppContainerSid`) must succeed, while a discriminator granting the
user and `ALL APPLICATION PACKAGES` (`WinBuiltinAnyPackageSid`) must fail with
`ERROR_ACCESS_DENIED` (LPAC opts out of `ALL APPLICATION PACKAGES`); any API error fails
closed. In addition, the worker verifies its job has the process, memory, CPU-time and
kill-on-close limits; otherwise it refuses.

The programs start the dedicated worker `ecad-table-worker` shipped beside them (the parser
alone: it imports only the C runtime, `kernel32`, `advapi32`, `bcryptprimitives`, `ws2_32` and
`ntdll`), or a copy of themselves when it is absent.

**What a contained worker can still reach** is what the operating system and the runtime need
to run any program: on Windows the system's own libraries and folders that Windows grants to
all restricted application packages, and its AppContainer's own profile folder (Winsock
can't even start); on
Linux the libraries already mapped at start-up and its three descriptors. It can't reach the
user's, the project's or the library's files, the network (loopback included), local IPC,
other processes, or the desktop. The tests show this per platform rather than assuming it.

**Supervision** (`ecad-exchange/src/worker.rs`). One deadline (120 s) covers starting,
writing the request, the reply and the exit; a cancellation flag is checked throughout. A
reply counts only if it is complete and the worker then exits by itself with status 0 within
the deadline: a valid reply followed by a hang, a crash or a non-zero exit is refused. On the
deadline, a cancellation, an oversized reply (320 MB) or a broken pipe the worker is killed
(Windows: its whole job) and reaped with a bounded wait. On Linux, worker admission uses an atomic RAII permit bounded to 32 concurrent workers; if
a killed child has not yet exited, a single persistent named reaper thread (`ecad-reaper`)
retains and polls it without blocking the caller, new worker starts are refused while
deferred reaping is outstanding, and any reaper failure permanently closes admission. The pipe threads are joined once they
have finished, waited for a bounded time, and otherwise left and counted (never seen in the
tests). The reply is untrusted: checked against every bound in all (rows, columns, 5 million
cells, 64 MB of cell text) before anything uses it.

## Project format 3 (D45)

A project with M9 data (products beyond the format 2 fields, objects, libraries, selections,
flagged terminals, location or layout products, a verification policy) is written in format
3; one without is written in format 2, byte for byte as before, and an untouched format 2
project is never rewritten. The first save that persists M9 data says so first (the app's
save message, the CLI's note), copies the folder's format 2 files to
`.ecad/backup-before-format-3` (staged, then one rename; an interrupted copy is cleaned and
redone) and commits as always, transactionally. Formats 1, 2 and 3 are read; older versions
refuse format 3; a format 3 project is never written back as format 2. The committed revision
changes with the format, so an approval of the format 2 revision can't be applied after it.

## Library storage integrity (F05)

Every managed path — the manifest, its staging file, the objects folder, each object and its
temporary file, quarantine targets, the format 3 backup — is checked before any I/O: a link
(or a Windows reparse point) or anything other than a plain file or folder where one is
expected is refused, never followed. Temporary files are created exclusively (`create_new`).
A library change is bound to the library's id, generation and manifest digest, rechecked
under the lock: a change made outside Electric Studio that kept the generation, or another
library put in the folder, refuses it. Before publishing, a change is validated: no product
twice, every manufacturer reference known, no number or order number naming two products of
one maker, every source key naming a product the library will have, every asset present
and matching its hash. History and recovery are unchanged.

## Known limitations

- BMEcat, ETIM xChange, ECLASS, AASX and STEP imports are follow-on milestones (manufacturer-data
  track). DXF and SVG drawings can be imported into a product's component geometry in the C2
  editor (awaiting review), which stores it as the product's `geometry` asset (schema
  `ecad.component-geometry/1`, an immutable object): published, taken, pinned and refreshed with
  the product like any other asset. DWG is refused there (convert to DXF).
- A list imported straight into a project's catalogue (the Parts window) has no last-import
  base: every difference from an existing product is a conflict. Repeated imports belong in a
  library.
- Packages aren't signed; manifests and hashes give integrity, not authentication.
- Excel workbooks import on Windows and Linux in the contained worker; on macOS they are
  refused (deferred), CSV works everywhere. Linux needs Landlock ABI 4 (6.7+) and seccomp.
- Real manufacturer files are not in the public repository; interoperability with them has not
  been validated here.
