# The MCP server

`ecad-mcp` lets an AI assistant work with one Electric Studio project through the
[Model Context Protocol](https://modelcontextprotocol.io). The assistant can read the
schematic, run the checks, the release check and the reports, and **prepare proposals**:
change sets with a preview of what they would do. It cannot change the project. A person
reviews each proposal in the desktop app, approves the exact proposal there, and the app
applies it as one transaction, one undo step (AI0, D18, D32).

```sh
cargo build --release -p ecad-mcp
ecad-mcp my-project
```

`--write` no longer exists: the server refuses it (exit status 2). There is no setting that
lets an assistant apply changes.

The server talks JSON-RPC over stdin and stdout (MCP's stdio transport). The client starts
it. Log lines go to stderr.

### Explicit construction records (AI0)

The registry also exposes named `prepare_*_exact` and other construction operations for
building projects with stable UUID references in a multi-operation proposal. Use
`tools/list` for their schemas, and `prepare_change` to submit the ordered operations;
each structured operation has a typed `record` argument. These operations cover
pages, devices, electrical nodes, drawings with explicit bindings, wire specifications,
custom symbols, catalogue parts, cables, location boxes, mounting plates, panel items
and sheet/title definitions. They do not accept raw model commands or an automation-policy
override. Unknown fields (including nested fields) are refused; the project model checks
the engineering references and identifier rules. An empty page removal retires its name.
The CLI accepts the same structured record as JSON in `record=<json>`.

The construction proposal is reviewed and approved in the app, not by MCP. Global
changes and any detected safety impact require their separate confirmations. The
full-conveyor conformance test builds and undoes an entire reference project through
this path; it does not confer electrical or functional safety certification.

## Connecting a client

Claude Code:

```sh
claude mcp add electric-studio -- /path/to/ecad-mcp /path/to/my-project
```

Claude Desktop, in `claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "electric-studio": {
      "command": "/path/to/ecad-mcp",
      "args": ["/path/to/my-project"]
    }
  }
}
```

## Tools

The tools are generated from the engineering registry (`ecad_editor::registry`), which the
editor and the CLI share. `ecad operations` lists the same registry.

Use `prepare_generate_documentation` (optionally `kinds`, `strip`) to propose generating or
regenerating the documentation set; it is a global operation, so the person approves it in the
app with the global confirmation. Languages, translations and cell refinements
(`prepare_set_documentation_language`, `prepare_set_translation`, `prepare_set_document_cell`)
change texts only. See [Documentation set](DOCUMENTATION.md).

Layout edits (`prepare_place_on_layout`, `prepare_move_layout_item`, `prepare_set_cable_route`,
`prepare_set_cable_lengths` …) never change connectivity; `prepare_place_unplaced` (placing the
not-placed equipment into free rail space) is global and needs the person's global
confirmation in the app. See [Layouts](LAYOUTS.md).

Use `prepare_instantiate_circuit` to propose a circuit with explicit terminal or node port
bindings. The ordinary desktop proposal review applies it in one step. See
[Circuit templates](CIRCUIT-TEMPLATES.md) for the request format.

Native CAD (C0): `prepare_put_cad_layer`, `prepare_put_cad_block`, `prepare_add_annotation`,
`prepare_update_annotation`, `prepare_remove_annotations` and `prepare_transform_annotations`; C1 adds `prepare_copy_annotations`, `prepare_edit_annotation_grip`, `prepare_align_annotations`, `prepare_distribute_annotations`, `prepare_reconcile_dimension` and `prepare_detach_dimension`
propose graphics only: they never connect, renumber or relabel anything. Invalid geometry and
cyclic blocks are refused when proposed. Placing an image reads a file a person names, so it
isn't offered. See [Native CAD](NATIVE-CAD.md).

Functional modules (M16): `prepare_instantiate_module` proposes a whole machine unit (sections,
requirements, circuits) with every interface bound; `prepare_update_module` and
`prepare_remove_module` are global and are refused while they have conflicts (see
`preview_module_change`). A person approves in the app, with the safety confirmation when the
unit touches safety-related equipment; an assistant's proposal that adds check errors (such as
requirements without selected products) is not applied as it is. See
[Functional modules](FUNCTIONAL-MODULES.md).

Queries:

| Tool | What it gives |
|---|---|
| `project_overview` | Name, pages, counts, errors and warnings |
| `list_devices` | Every device with description, products and drawings; optionally one page |
| `list_requirements` | Draft equipment requirements with typed parameters and linked device IDs, optionally filtered by section. Pass the returned `next` UUID as `after` to read another page |
| `list_circuit_templates`, `get_circuit_template` | Discover the built-in circuit revisions and read their typed parameters and port contracts |
| `list_cad_layers`, `list_cad_blocks`, `list_annotations` | Native CAD (C0): layers with their attributes and use, blocks with attributes and expansion, a page's annotations with bounds and dimension values |
| `annotation_details` | Native CAD (C1): an annotation's grips, snap points, bounds, and a dimension's value and status (current, free or stale) |
| `list_module_definitions`, `get_module_definition` | The functional module definitions the project retains, with their pinned templates |
| `validate_module_parameters` | A module's effective parameter values, or why a value is refused |
| `list_module_instances`, `get_module_instance`, `module_dependencies`, `preview_module_change` | Module instances, what each created, pinned dependencies and conflicts, and the plan or conflicts of an update or removal |
| `list_circuit_instances` | Instance UUIDs, names, pinned revisions and digests. Pass the returned `next` UUID as `after` to read another page |
| `device_details` | One device's drawings, properties, and each point's wire |
| `list_wires` | The wire list, optionally for one device |
| `run_checks` | Errors and warnings with their locations |
| `documentation_status` | Every document sheet as current, stale, missing, orphaned or deleted, and the documentation findings (M14) |
| `preview_document` | A documentation page's title, columns and rows as printed |
| `layout_status` | Every plate, door and machine layout with its location, the not-placed-yet equipment and where it belongs, and the layout findings (M15) |
| `layout_items` | One layout's items: outline (mm), rotation, clearances, mounting rail, cut-out |
| `cable_lengths` | Every cable's calculated route length, entered allowance and installed length, or why it is unknown |
| `issued_documents` | A baseline's issued documents with SHA-256 and size, as recorded (never regenerated) |
| `release_check` | The shared release-validation policy: whether the project can be released, and why not (with the documentation rules and the issued-document checks, M14) |
| `report` | A report as CSV |
| `list_symbols` | Symbols that can be placed, with their points |
| `numbering` | Numbering policies, capacities, reserved and retired identifiers |
| `list_structure` | Sections (=) and locations (+) as trees, with designations, safety marking, devices and boxes; the designation convention; devices in neither (M8) |
| `list_products`, `product_details` | The project's products: kind, complete or placeholder, pinned library revision, every field with provenance and verification (M9) |
| `unresolved_selections` | Devices to be selected, unreconciled terminals, missing objects, unverified data: what blocks release (M9) |
| `library_search`, `library_product` | The project's own components libraries, in order of preference; never a folder the client names (M9) |
| `preview_refresh`, `preview_replacement` | Preview a three-way library refresh or a replacement's terminal mapping, unmatched terminals, product and equipment requirement findings, and alternatives |
| `lifecycle_status` | Baselines, modification packages, the open package, the latest as-built, releases awaiting installation, whether changes need a package (S1) |
| `baseline_details` | One baseline: provenance, files, objects, issued documents, installed-from release and deviations, integrity (S1) |
| `change_report` | A baseline against the working project or another baseline: equipment added, removed, replaced and modified; reconciliation; connectivity; drawings; reports; physical work; safety; pending installation; documents to reissue (S1) |
| `package_report` | The open package against its base, as a person reviews it before approving (S1) |
| `installation_status` | Not installed yet, installed with a modification pending, removal pending; or one device's status (S1) |
| `verify_objects` | Missing, damaged and unreferenced objects, with what needs each (S1) |

`list_devices` and `device_details` give each device's full designation
(`=CONV.DRV+CAB.P-K1`), section, location and safety classification (marked, or through its
section). Every tool that takes a device or a point (`REFERENCE:POINT`) accepts its tag, its
full designation, `id:<UUID>` (the explicit canonical selector) or a bare UUID, so what a query
returns can be passed straight back. Every reading of a reference is considered: one that could
mean two devices (a UUID that is one device's id and another's tag, say), or both a device and
a node, is refused, and the error names each device as `id:<UUID>` to choose by.

Proposals. Each `prepare_<operation>` tool prepares a change set of one operation; it also
takes an optional `title` and `rationale`. The operations are:

- `renumber_devices`, `renumber_wires`, `renumber_pages` and `renumber_terminals` (global);
- `place_symbol`, `connect`, `add_wire`, `delete_wire`, `delete_device`, `edit_device`,
  `set_plc_channel` and `add_page`;
- `reserve`, `unreserve`, `retire` and `reclaim`;
- equipment requirements (M11): `put_requirement`, `remove_requirement`,
  `link_requirement` and `reserve_requirement_io`. Equipment selection uses
  `replace_product` with the requirement's compatibility rules. A person verifies
  requirement inputs in the desktop app.
- `mark_safety_related`. An assistant can mark a device safety-related, but only a person can
  unmark one;
- products and libraries (M9): `take_product`, `refresh_product`, `create_product`,
  `edit_product`, `replace_product`, `reconcile_terminal`, `add_device_product`,
  `add_location_product`. Replacements and reconciliations are applied only after a person
  reviewed the terminal mapping. `verify_product` and `complete_product` are listed but a
  proposal of them by an assistant is refused: verification is a person's act. An assistant
  can't weaken a safety classification through a product's safety class or a replacement;
- machine structure (M8): `add_section`, `edit_section`, `rename_section`, `move_section`,
  `remove_section`, `mark_section_safety`, `add_location`, `edit_location`,
  `rename_location`, `move_location`, `remove_location`, `assign_device`,
  `link_location_box`, `set_designation_convention` and `propose_structure`. Renaming and
  moving a section or location and changing the convention are global; any change to a
  device's printed designation is listed as a relabelling in the preview and needs the same
  separate authorisation in the app. An assistant can't take anything out of safety through
  the structure: moving a device out of a safety-related section, moving or unmarking such a
  section, or removing a device that is safety-related through it, is refused.

| Tool | What it does |
|---|---|
| `prepare_change` | One change set of several operations, approved and applied as one transaction |
| `preview_change` | A stored proposal's preview against the project now |
| `list_proposals` | Proposals with their status: pending, approved, applied or rejected |
| `reload` | Load the folder again, as last committed |

A preview lists:

- the affected devices, terminals and wires, with their old and new identifiers;
- sections and locations changed, and devices relabelled (old and new full designation);
- the pages and other changes;
- the check result before and after;
- the direct and indirect safety impact.

Imports (`import_tia`, `import_dxf`, `remove_underlay`), library imports and `use_library` are
not offered to assistants.

Baselines and modification packages (S1) are read through the queries above. Creating
baselines, opening, approving, releasing, cancelling and reopening packages and confirming
installation are lifecycle operations: never tools, never part of a change set
(`prepare_change` refuses them), and refused for an assistant actor. Once an as-built baseline
exists, a proposal is applied in the app only while a modification package is open, and
applying it after the package's approval returns the package to proposed.

Names, not ids: a page is its name (or `#2`), a device its tag, a point `TAG:POINT`.
Arguments are checked against each tool's schema. Every tool is marked non-destructive,
because none changes the project. A proposal is stored under `proposals/` in the project
folder, committed in the folder's manifest.

## Who the assistant is

The server records the client as an *assistant* actor. It uses the `clientInfo` name and
version from `initialize` and a session id. Those are what the client claims, not a proof of
identity (D31). Only trusted host code assigns actors: the app records a person, and the CLI
records the OS user, host, command line and version. A proposal cannot claim to be from a
person.

## Approval and applying

In the desktop app, **Proposals** lists the stored proposals. Opening one shows the affected
objects with their old and new identifiers, the pages, the check changes and the safety
impact. Changes with safety impact, and global operations, need an explicit confirmation.

- **Approve and apply** checks the proposal against the folder, then applies it and commits it
  in one transaction. The checks are:
  - its hash is the one reviewed;
  - its base is the committed revision;
  - the folder has no outside changes;
  - it still previews as reviewed;
  - an assistant's proposal adds no check errors.

  The approval is recorded as used, and a change record names the assistant, the person and
  the result. One undo restores the state before.
- **Reject** records the rejection.
- **Approve for the CLI** is only for proposals prepared from the command line (`ecad apply`).
  An assistant's proposal is applied in the app only.

A proposal that no longer matches is refused, nothing changes, and the refusal is recorded.
That covers a stale proposal (the project moved on, even if its content returned to an earlier
value), a modified one, and a replayed one.

## The folder

`.ecad/state.json` is the committed manifest. It lists every engineering and workflow file
with its SHA-256, and `.ecad/objects/` keeps the last committed contents. The manifest is
checked at open, preview, apply and save:

- A file changed outside Electric Studio blocks applying and saving until a person reconciles
  it in the app. They either restore the committed files, with the changed ones moved to
  `.ecad/quarantine/` and never deleted, or accept the changes as a new revision, which
  revokes outstanding approvals.
- The same applies to a missing, damaged or added file.
- Unexpected files are listed and ignored.
- A project saved before AI0 gets its first manifest when it is opened. No engineering file is
  rewritten.

`crates/ecad-mcp/tests/client/check.py` drives the server with the official MCP Python SDK. CI
runs it, and then approves the client's proposal in a desktop session and undoes it
(`tests/pilot.rs`).

## Previewing a numbering policy change

Read `numbering` for the active policy. Call `preview_numbering_scope` with `scope` set to `project` or `section` to check the migration against the current project. Confirm the migration in desktop project settings. After an as-built baseline exists, saving the change requires an open modification package.
