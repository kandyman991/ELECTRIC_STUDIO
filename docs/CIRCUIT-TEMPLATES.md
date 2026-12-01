# Circuit templates

A circuit template is a revisioned JSON definition. It describes equipment, physical terminals,
bridges, logical nodes, conductors and named ports. Its relative drawing carries symbols,
point mappings and route hints. Instantiating it builds the engineering model, with wires
available to the netlist, checks and reports immediately. Placing the relative drawing on
schematic pages is part of M13.

## Use a template

```bash
ecad template list
ecad template show iec.lamp 1
```

The standard library includes a supply disconnect, direct-on-line and reversing starters, a
protected 24 V supply, PLC DI and DO, a sensor, a pushbutton, a lamp and a safety relay.
The definition lists the active ports and their required endpoint types. Bind each to an
existing terminal or node by UUID. The node display name is a label, so two equal names can
identify different networks.

For example, prepare a lamp circuit by replacing the UUIDs below with the command and return
nodes in the destination project.

```json
{
  "builtin": "iec.lamp",
  "revision": 1,
  "configuration": {
    "ports": {
      "command": {"type": "node", "id": "1deccd9d-7638-4ed1-bc1a-05ae79f1b6eb"},
      "M": {"type": "node", "id": "4870c3f5-51ae-4a3e-bfa8-68d98b797a40"}
    }
  }
}
```

```bash
ecad prepare <project-dir> instantiate_circuit "record=$(cat request.json)"
ecad preview <project-dir> <proposal-id>
```

Review the proposal in the desktop app. The preview includes devices, terminals, wires, check
changes and any effect on a safety-related circuit. Approval applies the instance as one undo
step. The same operation can be prepared with MCP's `prepare_instantiate_circuit` tool. MCP also
offers `list_circuit_templates`, `get_circuit_template` and `list_circuit_instances`. A CLI dry run
uses `ecad run <project-dir> instantiate_circuit "record=$(cat request.json)"`.

Specify the destination's section and location with `configuration.section` and
`configuration.location`. The current tag policy allocates new tags within the chosen section
or the project, observes reserved and retired identifiers, and keeps existing designations.
Supply a `numbering_page` UUID if the project's tag or wire format uses a page name. Device,
terminal, node, cable and wire identities are derived from the instance UUID and the local keys.

New equipment defaults to a generic M9 product with the specified class and terminal pattern.
The configuration can name an existing generic product for a local device. Later product
selection uses the normal replacement review. The checks list undrawn wires. Unresolved
product selections block release.

## Share a new revision

Start with the JSON from `ecad template show`, give a new definition a namespaced name and a
positive revision, and publish it to a library folder. The `iec.` template namespace is reserved
for the standard library, including future revisions. Fork a built-in into your own namespace
before editing it; subsequent revisions of that custom template retain the custom name. This
prevents a future built-in revision from colliding with an already pinned project definition.

```bash
ecad template publish <library-dir> custom-template.json
ecad template show <name> <revision> <library-dir>
```

A library stores one immutable file per name and revision. To instantiate a library revision,
put its complete JSON in the request's `template` field in place of the `builtin` and
`revision` fields. The project saves the revision, SHA-256 digest, effective parameter values,
and bindings in `circuit-templates.json`, so it opens without the library.

Parameters use `boolean`, `count`, `text`, `choice` or `quantity` values. A quantity has a magnitude and
unit. Choice values must be listed in the parameter declaration. Set a block's `option` to a
boolean parameter key. A false option omits that block and its ports. Use `${parameter}` in
device descriptions or node names, or map template parameter keys to typed equipment
requirement inputs. Requirement values supplied by the template are recorded as Suggested.

The first instance upgrades a saved project to format 6 and keeps the previous engineering
files in `.ecad/backup-before-format-6`. Format 6 prevents earlier versions from opening and
saving a project while discarding its template records. Projects without template instances
keep their previous format. Baselines and archives include the pinned definitions.
