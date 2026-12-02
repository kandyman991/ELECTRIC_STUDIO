# Functional modules (M16)

A functional module is a reusable machine unit: a conveyor zone, a pump station, a door
interlock. It brings together what engineering a unit takes, in the machine-first order the
platform follows:

1. **functional sections** it creates (one root section, named when you instantiate it, and
   the sub-sections the module declares, e.g. `=Z2.DRV`, `=Z2.SNS`);
2. **equipment requirements** (M11) with typed parameters, before any product is chosen;
3. **circuit templates** (M12) that realise them, pinned by name, revision and content digest;
4. **typed parameters** with units, defaults, choices and bounds;
5. **internal relationships**: which circuit port connects to which terminal or node of
   another circuit of the module;
6. **external interfaces**: the terminals and nodes the unit needs from the machine around it
   (supply, PE, 0 V, safety-switched commands, PLC inputs), bound explicitly each time.

Instantiating a module creates exactly that, through the same canonical commands as creating
sections, requirements and circuits one by one. It does not draw anything, choose products,
generate documentation or release: those stay the M13, M9/M11, M14 and S1 steps you run
afterwards on the created equipment.

## What an instance creates

- the root section (your designation, under the section you choose) and the declared
  sub-sections;
- the declared requirements, with values from the module's parameters, marked *suggested by
  the functional module* (with its name, revision and digest);
- one circuit template instance per module circuit, in its section, with its ports bound to
  the interfaces or to the other circuits; devices get tags, wires numbers and PLC channels
  addresses from the project's numbering (project-wide or section-scoped, S0/S2), exactly as
  a circuit instantiated on its own would;
- the links between the declared requirements and the devices that realise them;
- the instance record, which keeps the complete definition and every template it pins.

Every identity (sections, requirements, circuits and, through them, devices, terminals, nodes,
wires and cables) is derived from the instance identity, so the same reviewed instantiation
always produces the same result. The whole instantiation is one undo step.

Existing equipment is never touched: no renumbering, relabelling, moving, rewiring or page
rearrangement. A module that needs PLC inputs binds to channels that exist (allocate them or
add an input card first); a module never takes a channel or terminal on its own.

## Module libraries

A module library is a folder with one immutable file per revision, `<name>@<revision>.json`,
holding the definition and the circuit templates it pins. It sits beside the circuit template
libraries (M12) and works the same way:

```sh
ecad module publish <module-library> <module.json> [circuit-library]
ecad module list <module-library> [--json]
ecad module show <name> <revision> <module-library>
```

`publish` admits a complete module, or resolves a bare definition's pinned templates from a
circuit library (built-in `iec.` circuits come from the program). A missing template, a
template whose digest differs from the pinned one, an unreferenced template or an invalid
mapping is refused with the reason. A published revision is never replaced: publish a new
revision. `list` reports entries that fail admission instead of skipping them.

A project never reads the library behind your back. The definition travels with the
instantiation request and is retained in the project (`modules.json`), so the project opens,
archives, restores and compares baselines without any library. A project holds one definition
per name and revision: a different definition under the same name and revision is refused as
ambiguous, and so is a template revision that conflicts with one the project already has.

## In the app

**Modules** in the toolbar opens the module window:

1. Enter a module library folder and **Open** it; its revisions appear beside the definitions
   the project already retains. Entries that fail admission are listed in red with the reason.
2. Select a definition. Enter the **designation** of the new section (e.g. `Z2`), the
   section it goes **in** (e.g. `=CONV`, empty for the top) and, optionally, a location.
3. Edit the **parameters**: a value in the default's unit (`0.75`), a value with a unit
   (`750 W`), a choice or text. Types, units, choices and bounds are checked before anything is
   planned.
4. Bind every **interface**: `node:<name>` (a uniquely named potential, interruption or
   junction), `terminal:<device>:<designation>` (e.g. `terminal:-Q0:4`), or an endpoint by UUID.
5. **Preview**: the structure-change window lists the circuits with the devices they create,
   the safety-related items touched and the pages affected. Nothing changes until you
   **confirm**; the confirmation is refused if the project changed since the preview.

The same window lists the instances and offers **Remove…** (see below).

## From the command line and MCP

The registry operations are the same for the app, the CLI and MCP:

| Operation | Class | What it does |
|---|---|---|
| `list_module_definitions`, `get_module_definition` | query | definitions the project retains |
| `validate_module_parameters` | query | effective values, or why they are refused |
| `list_module_instances`, `get_module_instance` | query | instances, their sections, requirements, circuits and devices |
| `module_dependencies` | query | pinned templates, presence, conflicting revisions |
| `preview_module_change` | query | what an update or removal would do, and every conflict |
| `instantiate_module` | edit | create the unit (one undo step) |
| `update_module` | global | parameter change or revision update (reviewed change set only) |
| `remove_module` | global | remove the unit (reviewed change set only) |

`ecad run <dir> instantiate_module record=@record.json` previews (a dry run) or, with
`--apply` and an automation scope that allows edits, applies; `update_module` and
`remove_module` are never applied with `--apply`: prepare them and have them approved in the
app. MCP offers the queries and `prepare_*` proposals only; a person reviews and approves in
the app, with the separate safety confirmation when the unit connects to safety-related
equipment. An assistant's proposal that adds check errors is not applied as it is: a module
with requirements whose products are not selected yet does add them, so an assistant's
instantiation is reviewed and then made by the person in the module window.

The record:

```json
{
  "module": { "definition": { ... }, "templates": { "name@1": { ... } } },
  "id": "optional instance UUID",
  "configuration": {
    "designation": "Z2",
    "parent": "=CONV",
    "location": "+CAB.P",
    "parameters": { "motor_power": { "type": "quantity", "value": 0.75, "unit": "kW" } },
    "bindings": { "pe": "node:PE", "l2": "terminal:-Q0:4" }
  }
}
```

Instead of `module`, `"retained": "name@revision"` reuses a definition the project retains.

## Changing and removing an instance

A definition never changes an instance on its own. Changes are explicit and previewed:

- **Parameter change** (`update_module` with `parameters`): requirement values the module
  still owns as it wrote them are updated. A requirement a person refined since is a conflict;
  with `"refined": "keep"` the refinement is kept and the plan says so. A parameter that feeds
  a circuit template would regenerate that circuit: a conflict, nothing planned.
- **Revision update** (`update_module` with another revision): supported when the circuits,
  their template revisions, parameters, bindings and sections, the sections and the interfaces
  are the same (for example a new title, description or requirement value). Anything else is
  listed as a conflict; there is no destructive regeneration or automatic rebinding.
- **Removal** (`remove_module`): only an instance nobody has built on is removed, in one undo
  step. Generated schematics, drawn or placed devices, selected products, wires from outside,
  moved devices, refined requirements, cable routes and anything added to its sections are
  conflicts, reported and left alone.

Every conflict needs an engineering decision: make the change yourself through the ordinary
operations (which keep their own history and impact preview), or keep what is there.

## Storage

`modules.json` (format 9) holds the instances: identity, digest, the definition, its pinned
templates and the effective configuration. A project is upgraded to format 9 only when it
gets its first module instance; the previous files are kept in
`.ecad/backup-before-format-9`. Every earlier format still opens and is written in its own
format while it has no module instance.

## The conveyor zone

`tests/acceptance/fixtures/conveyor-zone-module.json` is the first module,
`example.conveyor_zone@1`, derived mechanically from the accepted M12 conveyor circuits: the
reversing drive with motor protection and the infeed and outfeed sensors (pinned unchanged),
the six junctions only the drive uses and the zone's signals to the supply and the PLC
(partitioned from the accepted distribution and interconnection circuits, not invented). It
declares the motor, protection and sensor requirements of the accepted conveyor (R4–R7) and 17
interfaces. Supply and control remain ordinary circuits. See [M16_REVIEW.md](M16_REVIEW.md)
for the equivalence evidence.
