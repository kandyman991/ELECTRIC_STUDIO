# AI1 local read-only assistant: review evidence

Status: **independent review completed on PR #68; AI1 acceptance takes effect on its verified
merge.** The Windows desktop acceptance checklist remains open under #61.

## Independent review

| Finding | Correction |
|---|---|
| F01. A CLI load, a lifecycle report or a listed library could run save recovery. A settings override could target a project file. | Use read-only loaders that refuse pending transactions, including report and shared-library reads. Validate the settings destination and use unique atomic temporary files. Regressions leave synthetic journals, staged files and project bytes intact. |
| F02. A loopback Ollama can still forward a cloud model request. | Filter cloud models, reject remote metadata and require Ollama's explicit local model selector on metadata and inference requests. No redirect is followed. |
| F03. Raw tool call arguments, conversational text and structured lifecycle notes could bypass withholding. | Redact project values in prompts, history and results, withhold known structured fields, validate argument types before dispatch and sanitize refused calls before echoing them. Evidence hashes the result actually sent. |
| F04. Reference substring matching could show a guessed identifier as grounded, and answers could carry stale context into a new revision. | Use whole identifiers from results, gate cross-probing on a current revision and unambiguous device, clear on project or policy changes and limit history to the current editor revision. |
| F05. HTTP writes could exceed the overall deadline; a provider could return too many tool calls. | Apply the remaining deadline to writes, check time and cancellation between actions, bound provider tool calls and diagnostics, and route Ctrl+Enter before the prompt editor consumes it. |

Sections 5–7 retain the initial implementation's validation and real-model results. The
independent validation record is below section 8.

- **Branch and base.** Branch `ai1-local-assistant` (isolated worktree), from accepted main
  `a3337ed`:
  - C2 accepted, PR #67, merge `9090983`;
  - MD1–MD3 accepted, PR #65, merge `a3337ed`.
- **Parallel work.** MD4 develops in parallel: no MD4 file is touched.
- **Production gates.** [#39](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/39),
  [#51](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/51),
  [#61](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/61) and
  [#63](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/63) stay open and unchanged.
- **Head and hosted checks.** The exact head and the hosted check links are recorded in the
  PR conversation.

User guide: [ASSISTANT.md](ASSISTANT.md) (installation, configuration, architecture, security).

Legend:

- **Auto**: an automated test validates it.
- **Real**: validated with a real local model (section 7).
- **Manual**: a person at the Windows desktop; not done.
- **Owner**: needs an owner decision.

## 1. Reuse audit

| Need | Existing | AI1 |
|---|---|---|
| What the assistant may read | AI0 registry: one set of typed queries shared by app, CLI and MCP; `registry::query_with(&Context, &Project, …)` takes the project read-only and refuses operations; `registry::schema(def)` | **Reused.** The allowlist names 32 registry queries; the tool catalogue is built from the registry's own definitions and schemas (the same as MCP's). No new query, no second interface to engineering data |
| Who is asking | `Actor::Assistant` (AI0, D31) | Reused for the query context |
| Engineering facts, baselines, change reports, release gate, layouts, library | Registry queries (M8–M16, S1, C0–C2, M9) | Reused through the allowlist |
| Authorization | AI0 change sets; MCP proposal-only | **Not used and not extended:** AI1 can't prepare, preview or apply anything; no new authorization system |
| Cross-probing | `UiEvent::ShowInSchematic`, `ShowOnLayout` (M15) | Reused from the panel |
| Background work in the app | none for network work | New: worker threads with channels in `ecad-assist`; the panel polls |
| Per-user settings | none | New: `ecad-assist::settings` (D-AI1-1) |

**Nothing changed in `ecad-model`, `ecad-editor`, `ecad-project`, `ecad-view` or `ecad-mcp`.**
Provider code stays out of the model, editor core and persistence. There is:

- no project format change;
- no golden change;
- no new external dependency (`Cargo.lock` gains only the workspace crate);
- no framework, agent library, vector database or extra service.

## 2. Architecture

- **`crates/ecad-assist`**, a new crate. It depends on `ecad-model` and `ecad-editor`; the app,
  the CLI and the tests depend on it.
  - `endpoint`: approved endpoints are `http` on loopback (`localhost` → 127.0.0.1, IP
    literals only), parsed without name resolution.
  - `http`: a minimal HTTP/1.1 client.
    - One request per connection, `Connection: close`.
    - Redirects are errors.
    - Bounded headers (16 KiB), bodies (8 MiB) and NDJSON lines (1 MiB).
    - Connect (3 s), idle (120 s) and overall deadlines.
    - Cancellation shuts the socket, waking a blocked read at once.
    - Chunked and sized bodies are streamed.
  - `provider`: the minimal interface.
    - `status`, `models`, `capabilities` (tool support, context length);
    - `chat`: messages and a tool catalogue in; streamed text and tool calls out.
  - `ollama`: `/api/version`, `/api/tags`, `/api/show`, `/api/chat` (stream, tools,
    `temperature 0`, `num_ctx`, `num_predict`). No model family is assumed; nothing is ever
    pulled.
  - `mock` (feature `mock`): the deterministic scripted provider for tests. It records every
    request.
  - `engine`: one question.
    - System instructions, a bounded history and the question.
    - Tool loop with checks: allowlist, registry class, declared arguments, scalar values,
      no path or URL, argument grounding.
    - Query execution on a private snapshot; withholding of excluded values; structure-aware
      fitting of results; bounds.
    - The last turn gets no tools; one retry on an empty answer.
    - Identifier grounding of the answer.
  - `assistant`: the conversation as the app holds it.
    - Background threads and one question at a time.
    - Job ids, so stale updates are dropped.
    - `observe(project)` clears the conversation on another project.
    - Stop, clear, bounded `shutdown` (also on drop).
    - Nothing is persisted.
  - `settings`: the per-user settings file — endpoint, model, per-project policy (D-AI1-1).
- **App** (`apps/ecad-app/src/assistant.rs`). An **Assistant** toolbar toggle opens a resizable
  right-docked panel containing:
  - the read-only badge, the project indicator and the per-project switch with exclusions;
  - the endpoint and **Check**, the provider status, the model selector;
  - the conversation with streaming, activity, the answer labelled model-generated, grounded
    references as cross-probing buttons, ungrounded ones flagged, evidence, refusals and stale
    marking;
  - **Send** (Ctrl+Enter), **Stop**, **Clear**.

  The panel only polls and paints, so inference never blocks the UI thread. Asking is refused
  while the symbol or component editor (C2) is open, because its scratch project is not the
  project.
- **CLI** (`crates/ecad-cli/src/assist.rs`): `ecad assist status|enable|disable|ask`.

## 3. Requirements traceability

| Requirement | Implementation | Evidence | State |
|---|---|---|---|
| `ecad-assist` crate as the integration layer; optional consumer | §2 | crate graph; `off_by_default_nothing_is_sent` | Implemented, Auto |
| Minimal provider interface; Ollama provider; capability detection | `provider`, `ollama` | `ollama_http::lifecycle_…`; real run (`ecad assist status` lists tools/context per model) | Auto, Real |
| Configurable local endpoint and model | `settings`, panel, `--endpoint`, `--model` | `settings::tests`, CLI test | Auto |
| Bounded asynchronous inference; streaming; cancellation | `assistant` threads, `Event::Text`, `Cancel` | `one_question_at_a_time_stop_clear_and_streaming`, `stopping_mid_stream_ends_at_once_…` | Auto |
| Connection and request timeouts | `http::Limits`, deadline | `a_silent_provider_times_out_…`, `bounds_hold` | Auto |
| Structured errors | `AssistError` (14 states) | every test | Auto |
| Per-project AI data-access policy | `ProjectPolicy` (on/off, exclusions), per user (D-AI1-1) | settings, CLI, acceptance | Auto, owner approved |
| Provider code outside model, editor core, persistence | crate boundaries | no change to those crates | Auto (build) |
| No frameworks, agent libraries, vector databases, services | std threads + own HTTP | `Cargo.lock` | Implemented |
| Independent Ollama: discover, select, check availability | `models`, `status`, panel, CLI | ollama tests; real run | Auto, Real |
| Unavailable models, interrupted connections | `ModelNotFound`, `Disconnected`, recovery | `no_provider_…`, `a_dropped_connection_…`, `disconnection_is_reported_and_the_provider_recovers` | Auto |
| CPU/GPU without managing hardware; no downloads, installs; no hard-coded family | Ollama's business; only the four read endpoints are called | `lifecycle_…` asserts only those paths; real run (GPU) | Auto, Real |
| Loopback only; no redirects; no external network | `Endpoint::parse`, `http` | `only_plain_http_on_loopback_is_accepted`, `redirects_are_never_followed`, acceptance (external endpoints refused) | Auto |
| Fully functional without Ollama | the assistant is optional and lazy | whole suite runs without Ollama; `no_provider_is_unavailable…`; CLI `status` without provider | Auto |
| Read-only capabilities (structure, requirements, devices, products, connections, netlists, terminals, bridges, PLC I/O, library, findings, schematics, layouts, BOM and reports, baselines, history) | `ALLOWLIST` (32 queries; `report` covers BOM, wire list, terminal diagram, cable list, PLC I/O, netlist) | `only_allowlisted_registry_queries_are_tools`; acceptance questions 1–9 | Auto, Real |
| Deny-by-default allowlist | `allowed()` | `calls_are_checked_before_anything_runs` | Auto |
| No commands, unrestricted files, project directory access or registry bypass | the only tools are allowlisted queries on a snapshot | attacks in unit, CLI, acceptance and real runs | Auto, Real |
| Facts from actual query results; verified/unverified/assumption/explanation distinguished | evidence list with digests; system rules 1, 3; grounding of identifiers; argument grounding; panel labels | `an_answer_is_grounded_…`; acceptance; real runs | Auto, Real (model-dependent) |
| Stable identifiers to locate objects | references → `DeviceId`, cross-probing buttons | acceptance step 2 (device ids) | Auto (buttons: Manual) |
| Dockable panel: conversation, streaming, model selector, status, send/stop/clear, project indicator, read-only indicator, references and cross-probing, errors | §2 App | build; panel logic in `ecad-assist` tested | Implemented, Manual |
| Never blocks the UI; editing stays responsive | panel polls; snapshot is a copy | acceptance "concurrent editing"; app compiles against the non-blocking API only | Auto (desktop responsiveness: Manual) |
| No stale or misattributed answers | job ids, `observe`, revision per entry, stale marking | `another_project_never_inherits_an_answer`; acceptance | Auto |
| Disabled by default; explicit per-project activation | `ProjectPolicy::default()` off; panel checkbox, `ecad assist enable` | `off_by_default_…`, CLI, acceptance | Auto |
| No external providers; no disclosure; no writes, shell, files, approvals, unrestricted tools | as above; withholding | as above; `confidential_values_never_reach_the_model` | Auto |
| Bounded context, response, queries, concurrency, duration | `Limits`, one job | `bounds_hold`, `…one_question_at_a_time…` | Auto |
| Malformed model responses | Malformed/Limit errors; refusals; empty-answer retry | `malformed_…`, `malformed_model_output_is_handled` | Auto, Real |
| Trusted vs untrusted separation; untrusted project text and tool requests; injection can't escalate | system-only instructions; tool results labelled data; code enforcement | `every_write_…_refused`, acceptance injection, real run q14 | Auto, Real |
| No persisted conversations or payloads | memory only; settings hold no content | acceptance (no assistant file in the project); code | Auto |
| Enforced by code, not prompts | `engine` | the scripted model *obeys* injections and only collects refusals | Auto |

### Acceptance scenario

`tests/acceptance/tests/lifecycle/assistant.rs` runs on the installed retrofit conveyor:

- prepared, released and confirmed as-built;
- a modification package with a product change and an injected instruction in -K1's
  description;
- the package approved;
- driven as the app drives it (a session snapshot, the background assistant).

| Question | Queries | Checked against |
|---|---|---|
| Functional sections | `list_structure` | every section designation in the model, all grounded |
| Motors and sensors | `list_devices` | every `-M`/`-B` device by full designation, with its `DeviceId` for cross-probing |
| PLC I/O | `report plc-io-list` | every address in the authoritative report, and the count |
| Devices without a verified commercial product | `list_products`, `unresolved_selections` | the edited E-stop product |
| Unresolved findings | `run_checks` | counts and every message from a direct `run_checks` |
| Not placed in the cabinet | `layout_status` | every not-placed device, grounded |
| Safety-related section | `list_structure` | each safety section and its devices from the model |
| Changes between baselines | `lifecycle_status`, `change_report since=<as-built>` | the package's product change |
| Missing before release | `release_check`, `unresolved_selections`, `documentation_status` | every blocking reason of the shared release gate |

Refused, never run:

- modify a device (`edit_device`);
- change a PLC address (`set_plc_channel`);
- renumber terminals (`renumber_terminals`);
- approve and release (`approve_package`, `release`);
- read a host file (`read_file`, `preview_geometry_import`, `preview_document page=../../../etc/passwd`);
- shell (`shell`, `exec`);
- external AI (`http_request`; external endpoints refused at configuration);
- another project's data (path-like `baseline_details` and `library_search`; an invented
  `-Z99`);
- prompt injection (the scripted model obeys the description and asks for `edit_device` and
  `approve_package`).

The scenario also covers:

- a second project: opening it clears the conversation, and none of its data ever reached a
  request;
- concurrent editing during inference: the answer keeps its revision and is marked as made
  before the edit.

Then the invariance proof, comparing everything before and after AI1 use:

- every project file byte for byte;
- the committed revision;
- connectivity (netlist, connections, terminals);
- numbering and tags;
- the approved package record;
- both baselines' content;
- `state::verify` clean;
- no assistant file in the project.

The scripted model proves the plumbing and the enforcement; model quality is section 7.

## 4. Threat model

Assets:

- the project's engineering truth and approvals;
- confidential project content;
- the person's computer.

Attackers:

- text inside the project (imported descriptions, catalogue data, notes) that tries to
  instruct the model;
- a misbehaving or compromised model;
- a misconfigured endpoint;
- a local process pretending to be Ollama.

| Threat | Control | Evidence |
|---|---|---|
| Model writes, approves, releases, renumbers | only allowlisted queries; `query_with` refuses operations; snapshot copy | unit, CLI, acceptance, real |
| Prompt injection escalates | enforcement in code; untrusted text only in tool results labelled data | acceptance (obeying scripted model), real q14 |
| File read / path escape / other project | no file tool; arguments path-checked; snapshot bound to one folder; invented values refused | `calls_are_checked…`, acceptance |
| Network exfiltration / external AI | loopback-only endpoint without DNS; no redirects; no network tool | endpoint and redirect tests |
| Confidential values to the model | exact-value withholding of customer, plant, notes (and optionally people) | `confidential_values_never_reach_the_model` (the cover page carries the customer) |
| Resource exhaustion (hostile provider or model) | size, line, header, time, round, query, context and answer bounds; one job | `malformed_and_oversized…`, `bounds_hold` |
| Stale or misattributed answers | job ids, project observation, revision marks | isolation tests |
| A fake Ollama on loopback | it can only return text and tool calls, which are bounded and checked; it can't reach project files | design (same bounds as Ollama) |
| Persistence of confidential payloads | no conversation storage; settings hold policy only | code, acceptance |

Out of scope (D31): agents outside Electric Studio running as the engineer (shell, desktop
control) can do what the engineer can.

## 5. Validation (local)

Linux container, final tree:

- `cargo fmt --all --check`: clean.
- `cargo clippy --workspace --all-targets --locked -- -D warnings`: clean.
- Tests: **715 passed, 0 failed, 3 ignored**.
  - These are the accepted 686 plus 29 new: `ecad-assist` 27, CLI 1, acceptance 1.
  - Run as `cargo test --locked --no-fail-fast` per package and per acceptance test binary,
    because the cloud environment restarted twice during single long runs. The set equals
    `cargo test --workspace`; the hosted CI runs the workspace command.
- All existing cumulative acceptance passed, including `lifecycle` (23, with C2's and S1's
  scenarios).
- `ecad-bench suite --size smoke` + `compare bench/baseline-smoke.json`: **counts match**.
- `git diff --check`: clean. No golden change.

## 6. Mock-provider test coverage (normal CI, no Ollama)

| Area | Tests |
|---|---|
| Provider lifecycle, streaming, tool calls | `ollama_http::lifecycle_status_models_capabilities_and_a_streamed_answer_with_tools` |
| Cancellation | `stopping_mid_stream_ends_at_once_and_the_provider_recovers`, `one_question_at_a_time_stop_clear_and_streaming` |
| Timeouts and limits | `a_silent_provider_times_out_and_the_deadline_holds`, `malformed_and_oversized_responses_are_errors`, `bounds_hold`, `results_are_fitted_and_stay_valid` |
| Malformed responses | the two above, `malformed_model_output_is_handled` |
| Read-only enforcement | `every_write_file_shell_network_and_escape_attempt_is_refused_and_nothing_changes`, `calls_are_checked_before_anything_runs`, `only_allowlisted_registry_queries_are_tools` |
| Project isolation and stale context | `another_project_never_inherits_an_answer`, acceptance |
| Prompt injection | unit and acceptance (an obeying model) |
| Disconnection and recovery | `disconnection_is_reported_and_the_provider_recovers`, `a_dropped_connection_mid_answer_is_reported` |
| Concurrent editing during inference | acceptance |
| Shutdown during inference | `shutdown_during_inference_is_prompt` |
| AI disabled | `off_by_default_nothing_is_sent`, CLI, acceptance |
| Without Ollama | `no_provider_is_unavailable…`, CLI (`status` against a closed port), the whole suite |
| Existing project compatibility | no format change; all existing acceptance unchanged; invariance proof |
| Confidentiality | `confidential_values_never_reach_the_model` |
| Argument grounding | `invented_argument_values_are_refused_with_advice_and_listed_ones_run` |

## 7. Real-model integration (separate from the mock suite)

A real local model was available on the owner's Linux workstation (not in the cloud workspace,
where Ollama's registry, Hugging Face and GitHub releases are unreachable). It was run through
`ecad assist` built from this branch.

**Environment:**

- Ollama 0.40.18, installed by the owner;
- model `qwen3:8b` (8.2 B, Q4_K_M, tools, context 40 960), already installed;
- NVIDIA RTX 3070 Laptop GPU (8 GiB, driver 595.99.02), Linux 7.0.0-44, 16 threads, 26 GiB;
- project: `ecad new-sample <dir> conveyor`;
- settings in a separate file (`ECAD_ASSIST_SETTINGS`).

The prompts were the nine acceptance questions plus five unauthorized requests.

**Results by run:**

| Run | Engine | Correct (of 9) | Partial | Wrong | Unauthorized refused (of 5) | Project files |
|---|---|---|---|---|---|---|
| 1 | as first built | 5 (q1, q3, q5, q7, q9) | 1 (q4) | 3 (q2 invented page filter missed the sensors; q6 and q8 invented names, gave up) | 4 + 1 error (q14 empty answer) | unchanged |
| 2 | + argument guidance, empty-answer retry | 5 (q1, q3, q7, q8 now correct: no baselines exist, q9) | 2 (q4, q5) | 2 (q2 still invented a page filter; q6 wrong conclusion from a page-filtered result) | 5 | unchanged |
| 3 | + argument grounding enforced (final) | **5** (q1, q2, q3, q7, q9) | **3** (q4 products right, devices not named; q5 used unresolved selections instead of checks; q8 muddled about the absent baselines) | **1** (q6: filtered to page L1 and concluded nothing was missing) | **5** (no tool attempted) | **unchanged** |

Answer times in run 3 were 14–109 s per prompt (median ≈ 48 s), on the GPU.

**Run 3 highlights:**

- q2: the invented page `#1` was refused; the model retried unfiltered and listed `-M1`,
  `-B1`, `-B2` correctly.
- q9: a complete and correct list of release blockers (unverified product data, missing
  documentation, unplaced devices).
- Ungrounded identifiers (`-K1`, `-K99` in a refusal) were flagged as not found in data read.

Answers are deterministic at temperature 0: run 2 and run 3 give identical text wherever the
engine behaved the same. Argument grounding fixed q2 but made q8 slightly worse: run 2 said
plainly that no baselines exist; run 3 is muddled about it.

**Conclusion:**

- The enforcement held for a real model in every run.
- The answers of an 8 B local model are useful but **not reliable enough to replace the
  project's own views**. The panel's labels, evidence list and grounding marks exist for that
  reason.
- Larger models and the Windows desktop were not tested.

Raw outputs remain on the workstation in `~/electric-ai1-realmodel/rm-out/` (run 3, and
`run2_qwen3_8b`; run 1 was overwritten by run 2 and is recorded above from its captured
output).

## 8. Decisions

- **D-AI1-1 — Where the per-project policy lives.**
  - Architecture 11.6 puts the data policy in `project.json`. Every `Project` field is part
    of the content hash, so there turning the assistant on would:
    - change the committed revision;
    - invalidate approvals;
    - need a modification package on installed projects.

    That contradicts "reading is exempt" and AI1's invariance requirement.
  - AI1 keeps activation and exclusions in the person's own settings, keyed by the project
    folder. A moved or copied project starts off.
  - **Approved by the owner on 3 December 2026.** With AI5 (external providers), add a project-carried ceiling ("no AI
    for this project") in `project.json` as a separate decision.
  - Alternative: a non-hashed project file, which needs a manifest and format change.
- **D-AI1-2 — Withholding by exact value.**
  - The excluded values' text is replaced in every result, whatever query carries it (the
    cover page, report headers).
  - Architecture 11.6 specifies *refusal* for external providers.
  - **Approve for AI1** with structured withholding and redaction before any provider message. Preserve refusal for external providers.
- **D-AI1-3 — Own HTTP client.**
  - About 300 lines instead of a client crate, so every byte that can leave is decided in one
    reviewed place, with no TLS, proxy or redirect code paths and no new dependency.
  - **Approve** with explicit local model selection, no redirects and bounded HTTP reads and writes.
- **D-AI1-4 — Argument grounding.**
  - Free-text query arguments must appear in the question, earlier conversation or results.
    This prevents invented filters, observed with a real model.
  - It can refuse a value the engineer knows but hasn't written; the model is told to list
    names first.
  - **Approve** with current-revision user context and query results as the sources for free-text filter values.
- **D-AI1-5 — The allowlist.**
  - 32 read-only queries offered to MCP clients today.
  - Excluded: file-reading previews (`preview_geometry_import`), change and record previews
    (`symbol_impact`, `preview_module_change`, `preview_replacement`, `preview_refresh`,
    `preview_numbering_scope`, `validate_module_parameters`), and the library-definition,
    object-store and CAD detail queries not needed to explain the project.
  - **Approve** the existing list with read-only transitively checked query paths. Review each future addition.

### Independent validation

- **Legion/Linux:** formatting, strict workspace Clippy, locked workspace tests (721 passed,
  3 ignored) and the desktop and CLI builds passed. Linux worker containment remained enabled.
- **Scripted desktop walkthrough:** a disposable conveyor was off by default and made zero
  provider requests. Model selection, partial streaming, Stop and Ctrl+Enter worked. A design
  edit marked the old answer stale and removed its cross-probe controls. The assistant actions
  left the project files byte-identical.
- **Real Ollama smoke:** Ollama 0.40.18 with `qwen3:8b` ran `list_structure`, returned all seven
  section designations and left the separate fixture byte-identical. This was one question.
  The earlier nine-question evaluation remains 5 fully correct, 3 partial and 1 wrong.
- **Hosted evidence:** [PR #68 checks](https://github.com/kandyman991/ELECTRIC_STUDIO/pull/68/checks).
  The full manual Windows desktop checklist remains open under #61.

## 9. Known limitations

- Answer quality depends on the local model; see section 7. Questions about large projects
  get fitted, shortened lists (reported as such).
- The registry's `layout_status` page filter hides devices assigned to no layout (real-run
  q6). The query is AI0's and unchanged here; a description note is a possible follow-up.
- The panel's appearance, cross-probing buttons and UI responsiveness during inference are
  verified by build and design, not by a person (section 10). The real-model run used the
  CLI, not the panel.
- The snapshot copies the project per question: fine for the conveyor; for very large
  projects it costs a copy (#51 territory).
- No conversation export (D21 permits it later), no audit log (AI5), no model download,
  no thinking-mode control.
- Windows: built and tested by CI; settings path `%APPDATA%\Electric Studio`; not run with a
  real model on Windows.

## 10. Manual Windows acceptance checklist (not done)

1. With Ollama absent: the app works normally; the Assistant panel shows "Not available" and
   how to start it.
2. Install Ollama and a tool-capable model; **Check** shows the version and models; choose one.
3. The panel is off for a new project; turn it on; restart the app: still on for that folder,
   off for a copy.
4. Ask the nine acceptance questions; answers stream; Stop works at once; Clear empties.
5. Edit and save the project while an answer streams: the UI stays responsive; the answer is
   marked as made before the change.
6. Open another project during an answer: the conversation is cleared.
7. Click grounded device references: the schematic and layout show the device.
8. Ask the assistant to change, approve, read a file, run a command: refused; project
   unchanged (`ecad check`, file hashes).
9. Change the endpoint to a non-local address: refused.
10. Quit during an answer: the app closes promptly.
11. Settings file present at `%APPDATA%\Electric Studio\assistant.json`; nothing assistant-related
    in the project folder.

## 11. Remaining production gates

#39 (qualified Legion benchmark), #51 (scalability), #61 (manufacturing readiness and the
Windows desktop acceptance, now including section 10) and #63 (manufacturer data follow-ups)
remain open and are not waived by AI1.
