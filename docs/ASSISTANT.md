# Local assistant (AI1)

[AI1 acceptance and validation](AI1_REVIEW.md).

Electric Studio's assistant explains the open project in plain language: its sections, devices,
products, wiring, PLC I/O, checks, layouts, baselines and what still blocks a release. It is
**read-only**: it reads the project only through Electric Studio's read-only queries and can
never change, approve, release, renumber or import anything. It connects only to a loopback address and asks [Ollama](https://ollama.com) to run a local model. Use a loopback endpoint you control.

It is **off** until you turn it on for a project, and Electric Studio works fully without it
or without Ollama installed.

## Installing a local model

Electric Studio never installs Ollama or downloads models; you do both, once:

1. Install Ollama from ollama.com (Windows, macOS or Linux) and start it. It listens on
   `http://127.0.0.1:11434`. It uses your GPU when it can and the CPU otherwise.
2. Use an Ollama version that supports its explicit local model selector (validated on 0.40.18). Download a **local model that supports tool calls** (the assistant reads the project through
   them), for example `ollama pull qwen3:8b`. Any tool-capable model works; Electric Studio
   assumes no particular family. `ecad assist status` shows which installed models can call
   tools.
3. Larger models answer better and need more memory. With 8 GB of GPU memory, a 7–8 billion
   parameter model at 4-bit quantisation is a practical size.

## Using it in the app

1. Press **Assistant** in the toolbar: the panel docks on the right.
2. Tick **Let the assistant read this project**. This is your choice for this project folder
   only. It is kept in your own settings, not in the project, so it changes no project file,
   revision or approval. A copied or moved project starts with the assistant off again.
3. Choose which confidential values are never given to the model: the customer, the plant
   name, free-text notes (numbering reservations, product verification notes) and people's
   names. Customer, plant and notes are excluded by default. The assistant redacts recognized
   fields and known exact values from results, prompts and history. Keep other confidential
   free text out of model prompts.
4. The panel shows the connection (`Connected: Ollama 0.x at http://127.0.0.1:11434`) and your
   models. Choose one. If Ollama isn't running, the panel says so; start it and press
   **Check**. You can change the address, but only to one on this computer (`127.0.0.1`, `::1`
   or `localhost`).
5. Ask a question and press **Send** (or Ctrl+Enter). The answer streams in while the
   assistant runs queries; **Stop** ends it at once, **Clear** forgets the conversation. You can
   keep working on the project meanwhile.

Each answer is labelled as a **model-generated explanation** and shows:

- **In the project**: the identifiers it names that appear in the data it read; a device's
  button shows it in the schematic, ⌖ on its layout;
- **Not found in the project data it read**: identifiers the model named that no query
  returned. Treat these with suspicion;
- **Project data read**: every query it ran, with its arguments, size, whether it was
  shortened to fit and how many confidential values were withheld;
- **Refused**: anything it asked for that it may not do;
- a warning when the project has changed since the question was asked.

The model is told to mark facts from the project (*From the project*), unverified data
(*Not verified*), its own inferences (*Assumption*) and general explanations. Read the answer
as an explanation of the listed query results, not as a source of engineering truth. The
project, its checks and its reports remain the reference.

Conversations are kept in memory only and are never saved.

## From the command line

```
ecad assist status                        # Ollama's version and models, with tool support
ecad assist enable <project-dir> --model qwen3:8b [--exclude customer,plant,notes]
ecad assist ask <project-dir> Which PLC inputs are allocated?
ecad assist ask <project-dir> What blocks the release? --json
ecad assist disable <project-dir>
```

`ask` streams the answer to standard output and lists each query and refusal on standard error.
`--json` prints the whole answer with its evidence. `--endpoint` uses another local address.

## Settings

One file per person: `%APPDATA%\Electric Studio\assistant.json` on Windows,
`~/Library/Application Support/Electric Studio/assistant.json` on macOS,
`$XDG_CONFIG_HOME/electric-studio/assistant.json` (or `~/.config/electric-studio/`) on
Linux. Set `ECAD_ASSIST_SETTINGS` to use another file. It holds the endpoint, the chosen model
and, per project folder, whether the assistant is on and what is excluded. A damaged file is
reported and treated as "off".

## How it works and why it can't change anything

```
app panel / ecad assist ─▶ ecad-assist ─▶ engine ──▶ registry read-only queries ─▶ project snapshot
                                         │
                                         └─▶ provider (Ollama, loopback HTTP only)
```

- **`ecad-assist`** is a separate crate. The model, editor, persistence and registry don't
  depend on it, and nothing provider-specific is in them.
- **Provider interface.** A provider reports its status, models and capabilities, and runs a
  conversation with a tool catalogue, streaming text and returning tool calls. Ollama is the
  only provider in AI1; a scripted one exists for tests.
- **Network.** The endpoint must be plain `http` on a loopback address. It is parsed without
  any name lookup, so nothing can resolve or connect elsewhere. The HTTP client is
  Electric Studio's own and small:
  - it never follows redirects and requires Ollama to select the local model source;
  - it bounds headers, bodies and line lengths;
  - it has connection, idle and overall timeouts;
  - stopping closes the socket at once.
- **Tools are queries.** The model is offered exactly the allowlisted read-only registry
  queries (the same definitions and schemas as MCP's), and the engine checks every call it
  makes:
  - the name must be allowlisted *and* a registry query;
  - the arguments must be the query's own arguments and plain values;
  - nothing that looks like a path or address is accepted;
  - a free-text value (a page, tag, baseline or product name) must appear in your question,
    an earlier user message from the same revision or a result it already read. Small models otherwise guess filters
    ("page #1") and answer from the wrong subset; a guessed value is refused with the advice
    to list the valid names first;
  - queries run on a private copy of the project taken when you asked, through the registry
    function that takes the project read-only and refuses operations.

  Everything else is refused and listed: edits, numbering, approval, release, imports, file
  reading, commands, network. **These restrictions are code, not instructions to the model:**
  a model that is talked into trying something else (for example by text inside a device
  description) only collects refusals.
- **Untrusted content.**
  - Project text (descriptions, notes, imported product data) reaches the model only inside
    tool results labelled as data. Only Electric Studio's fixed instructions are system
    messages.
  - The model's output is untrusted: its tool calls are checked as above, and its text is
    shown as plain text.
- **Bounds:**
  - one question at a time;
  - question length; earlier turns kept as context (four);
  - model turns (eight), queries per question (sixteen) and per turn (six);
  - each result (24,000 characters, shortened to valid data saying what was left out);
  - the whole request (120,000 characters) and the answer (24,000 characters);
  - five minutes per question.
- **Isolation.**
  - Answers are tied to the project folder and the editor revision they were asked at.
  - Opening another project stops anything running and clears the conversation; updates from
    a stopped answer are dropped.
  - An answer made before a later edit is marked as such. Its cross-probe buttons are inactive,
    and its question and answer are excluded from later model context.

## Limits of AI1

- Answers are only as good as the model; small local models make mistakes. Check what
  matters against the project's own windows and reports.
- Very large lists are shortened to fit the model's context (the answer says so), so prefer
  specific questions ("devices on page 4", "device -K3") on big projects.
- No external providers, no proposals or edits (AI2), no datasheet reading (AI3).
