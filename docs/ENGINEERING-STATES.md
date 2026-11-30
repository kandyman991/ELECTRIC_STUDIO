# Baselines, modification packages and archives

How a machine's documentation is kept through its life: released, built, modified, released
again and confirmed installed, without losing what was installed or what is still pending
(S1; PLATFORM-ARCHITECTURE.md sections 4.7, 12.4–12.7; decisions D26–D29, D36, D38, D40, D43).

Electric Studio documents and checks engineering data. Release validation, approvals and
installation confirmations are records of what people decided; they are not electrical or
functional safety certification.

## The states

| State | What it is | Where it is |
| --- | --- | --- |
| **Designed** | The working project | The project files |
| **Released** | A design issued for manufacturing, or a modification issued to be carried out | A *released* (first) or *revision* baseline |
| **As built** | What is physically installed, confirmed by a person | An *as-built* baseline (the latest is the machine's current state) |
| **Proposed modification** | A change to an as-built machine being designed, approved or carried out | The open modification package |

Approving or releasing never means installed. Installation is a separate confirmation.

## Baselines

A baseline is an immutable snapshot of the whole project: every engineering file, the product
revisions and assets it uses, and (for releases) the documents issued with it — the reports as
CSV and the drawings as PDF, stored exactly as issued. Its record is `baselines/<id>.json`; its
contents are in `objects/`, shared with other baselines.

- **Draft** baselines can be made any time, for comparison: *Engineering states → Baselines →
  Create draft baseline*, or `ecad baseline create <project> --name … [--issue]`.
- **Released**, **revision** and **as-built** baselines are made only by release and by
  installation confirmation.
- A baseline is created all at once or not at all. `ecad baseline verify <project>` checks
  every object; a missing or damaged one is reported with what needs it, and a baseline that
  isn't complete is never opened or restored.
- `ecad baseline issued <project> <baseline> <dir>` hands out the documents issued with a
  baseline, byte for byte as issued.

## Before the machine is built

Work on the project directly. When it is ready: *Engineering states → Review first release →
Confirm*. The shared release gate (the same as `ecad check --release`) must pass. When the
machine has been built and commissioned: *Review installation* of that release (with any
commissioning deviations, below), *Confirm*. That makes the first as-built baseline.

## After the machine is built: modification packages

From the first as-built baseline on, every engineering change belongs to a modification
package (D40). There is one open package at a time (D36).

1. **Open** it: title and reason, *Open package* (or `ecad package open <project> --title …
   --reason …`). Until one is open, the editor says so when you try to change something, and
   changes nothing. Viewing, searching, checking, exporting, printing and arranging the
   workspace never need a package.
2. **Make the changes** as usual: they are saved into the package. Assistants' proposals are
   reviewed and applied in the app as always.
3. **Review for approval**: the comparison with the package's base (below). *Confirm* approves
   it at the exact revision reviewed. Any later engineering change returns it to *proposed*,
   and its history names the change.
4. **Review release → Confirm**: needs the valid approval and the release gate. It makes a
   *revision* baseline with its issued documents. Nothing is marked installed.
5. When the work has been done on the machine: **Review installation** of that exact revision
   baseline (its id, from the baselines list; the review shows its record hash) with any
   commissioning deviations, **Confirm**. The new as-built is the release plus those
   deviations.

### Working on the next revision before the last one is installed

After releasing A, open package B and keep working. Confirming A's installation builds the
as-built from A's released content plus A's deviations; B's changes are not in it and stay
pending. B is rebased onto the new as-built, and the deviations are applied to the working
project too (or reported, if they conflict with B's changes).

### Commissioning deviations

Differences found on site are entered as operations of the engineering registry, as a JSON
array, for example:

```json
[{ "op": "edit_device", "args": { "tag": "-M1", "description": "Motor as commissioned" } }]
```

They are lowered against the released content, shown in the review, and bound to the
confirmation: the as-built records their hash and each line.

### Cancel and reopen

- **Cancel** discards the package's changes: the project returns to the package's base. The
  package is kept, cancelled, with a snapshot of its changes.
- **Reopen** a cancelled package reapplies its changes onto the project as it is now. Anything
  changed both ways since (another package installed meanwhile, say) is listed as a conflict,
  and reopening is refused until it is resolved. A released package not installed yet can be
  reopened too: its release no longer awaits installation.

If Electric Studio stops part way through any of these, the folder is as before or as after,
and an open package is open again.

## Change reports

*Report since* a baseline in the baselines list, or `ecad change-report <project> --since
<baseline> [--to <baseline>] [--csv|--json]`. The report lists, by engineering meaning:

- equipment added, removed, **replaced** (same device, tag, terminals, wiring and position;
  another product), modified and relabelled; removing one device and adding another is two
  changes, never a replacement;
- products, and terminal reconciliation: terminals of a replaced device without a terminal of
  the new product, kept with their wires until a person maps them or rewires;
- connectivity: wires added, removed and rewired, potentials joined or split;
- drawings and reports whose content changes;
- physical work: new wiring, wiring removed, rewiring, relabelling, relocation, replacement,
  equipment to install or remove;
- safety-related items reached directly or indirectly;
- pending installation against the latest as-built: *not installed yet*, *installed,
  modification pending*, *installed, removal pending*;
- documents issued with the baseline that would now differ, to reissue.

## Archives

`ecad archive <project> <file>` (or *Archive* in the app) writes one file with the project,
its records, its committed manifest and every object anything needs. It refuses if an object
is missing or damaged, naming what needs it. `ecad restore <file> <new-folder>` checks every
entry against the archive's manifest, restores into a staging folder, verifies the committed
manifest, every baseline and every object, and only then puts the folder in place. An archive
is how a project travels with its libraries' revisions. No Git or other version control is
needed; companies that use Git may keep `objects/` in Git LFS, and may exclude it only with a
separate verified backup.

Not archived: unreferenced objects, locks and transaction files, quarantined files, and the
convenience copy `.ecad/backup-before-format-3/`.

## Objects

`ecad objects verify <project>` lists missing and damaged objects with what needs each, and
unreferenced ones; `--repair` moves damaged objects to `objects/damaged/` (never deletes them).
A missing object can be put back from an archive or backup: it is checked against its name.

`ecad objects cleanup <project> [--grace-days N]` lists objects nothing references (left by an
interrupted import or baseline) older than the grace period (7 days); `--apply` deletes them.
Everything the working project or any baseline references — releases, as-builts, package
snapshots, issued documents, product revisions — is never deleted.

## Who may do what

| Act | App (person) | CLI | MCP (assistant) |
| --- | --- | --- | --- |
| Read states, baselines, reports, objects | yes | yes | yes |
| Draft baseline, open a package, archive, restore, verify, cleanup | yes | yes | no |
| Approve, release, confirm installation, cancel, reopen | yes | no | no |
