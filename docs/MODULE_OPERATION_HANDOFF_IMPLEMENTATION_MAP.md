# Governed module-operation handoff: implementation map

## Purpose and scope

This is an implementation map for the proposed reusable Cog-to-module operation handshake. It is based on inspection of the current `chatty-cog` and `chatty-art` source trees, not on an assumed API.

The target boundary is:

- **Cog** discovers declared capability, helps prepare a proposal from approved sandbox inputs, validates it locally for review, records human approval, and asks the selected module to accept a bounded operation.
- **The module** independently validates the submitted approval-bound snapshot, owns execution, persistence, resource control, progress, cancellation, retry/resume, and result records.
- **The human** approves the exact immutable snapshot and judges the resulting assets.

The first vertical slice is Chatty-Art's different-prompt media queue. Its implementation must preserve the current one-prompt/many-random-seeds batch mode.

### Preparation and staging boundary

The workflow has four deliberately separate capabilities:

1. **Connect:** select a discovered module, make its bounded metadata/handshake context available to Cog, and open or focus its workspace. Connection carries no input-write or execution authority.
2. **Prepare locally:** interpret instructions and create sandbox task specifications or a proposal. This does not modify module-owned state.
3. **Stage in module:** a module-owned, explicitly advertised `stage` operation may populate that module's reviewable input fields or queue without execution. Opening a tab does not imply staging support.
4. **Execute:** remains a distinct, explicitly authorized module-side operation.

Legacy `HANDSHAKE.md` modules can support Connect and local preparation without a capability contract or staging implementation.

This document plans changes only. It does not alter the existing module bridge protocol, network protocol, or generation behavior.

## Current system map

### Chatty-Cog: reusable foundations

| Concern | Existing implementation | What it already provides | Reuse decision |
| --- | --- | --- | --- |
| Module discovery | `src/module_registry.rs`: `ModuleRegistry::scan`, `discover_modules`, `ModuleManifest` | Discovers `modules/*/manifest.json`; loads optional `visual_load.json`; merges inline and `network_capabilities.json` companion metadata. | Extend this discovery path with a separate operation-capability companion, rather than inventing a second module registry. |
| Capability projection | `src/capability_orchestrator.rs`: `HostCapabilityOrchestrator::from_registry`, `HostedModuleCapabilityRecord`, lane ranking methods | Converts declared *network* features and asset lanes into host-visible records and refuses an ambiguous preferred receiving lane. | Keep it for network/asset routing. Add a parallel operation-capability projection; do not overload `ModuleNetworkFeature` with execution verbs. |
| File-backed module bridge | `src/module_bridge.rs`: `ModuleBridgeStatus`, shared-state structures, `read_bridge_*`/`write_bridge_*` | Bounded status, state, room-event, log-source and incoming-asset files below a module's `bridge/` directory. | Reuse its safe path/layout conventions and status reporting shape, but do not treat generic bridge status as an approval or execution protocol. |
| Hosted module UI | `src/module_host.rs`, `src/module_ui.rs`: `ModuleHostState`, `render_module_host_tab`, `render_module_support_panels` | Runs a module's native/web surface in an existing Cog tab and exposes its bridge/handshake support panels. | Reuse as the human-facing module view. Add an operation review/status panel alongside it rather than attempting to control module HTML fields directly. |
| Sandbox and LLM file work | `src/main.rs`: `SandboxAction`, `parse_sandbox_rel_path`, `sandbox_ai_*_guard`, `sandbox_read/write/append`; `src/sandbox_ops.rs`: `apply_pending_sandbox_actions`, `preload_sandbox_and_continue` | LLM proposes constrained read/write/list/preload actions; the user approves; paths are contained under `Chatty_Sandbox`; images can be attached for continuation. | Reuse as the shared instruction/source environment. A task file supplies content only; it must never confer capability or execution authority. |
| Existing approval precedent | `src/chat_ui.rs` pending sandbox panel; `src/sandbox_ops.rs::apply_pending_sandbox_actions`; semantic review flows in `src/logs_ui.rs` and `src/memory/semantic_index.rs` | Proposed work remains inert until a deliberate UI approval; current semantic review records approved/rejected IDs and receipts. | Reuse the interaction pattern and receipt style. A new operation approval must be a distinct artifact, not a sandbox approval or an LLM message. |
| Logging/audit | `src/main.rs` Bookkeeper use; `src/memory/bookkeeper.rs` and `memory/` JSONL stores | Local event history and module-related summaries. | Append proposal, approval, submit, status and result summaries; do not put unbounded prompts/media into general logs. |
| Existing module handoffs | `src/main.rs` workflow/shared-state/asset transfer methods; `src/host_policy.rs`; `src/networking.rs` | Peer handoffs, mediated copies, module asset inbox routing, capability checks and stale-state checks. | Keep separate. These are ChattyCog-to-ChattyCog networking/state-transfer paths, not a local module-operation API. |

### Chatty-Art: reusable foundations

| Concern | Existing implementation | What it already provides | Reuse decision |
| --- | --- | --- | --- |
| Hosted local service | `src/main.rs::main`, `claim_server_address` | Axum service bound only to `127.0.0.1`, normally port 7878 (with fallback ports); Cog's `visual_load.json` starts and docks it. | Add module-owned operation endpoints to this service. Do not use LAN networking for this local handshake. |
| Human preview / prepare | `POST /api/prepare` → `prepare_generate`; `build_prompt_handoff` | Resolves model/reference assets, runs optional prompt/vision assistance, returns reviewed prompt, effective negative prompt, assumptions, estimates and selection metadata. | Use for individual queue-item preparation/normalization where appropriate. It is an excellent implementation base but is not currently a stored proposal. |
| Generate validation | `resolve_generate_context` | Validates model, prompt, assets, selected LoRAs, generation lane and seed before work is spawned. | Extract/reuse as the module-side validation layer for every submitted queue item. |
| Execution | `POST /api/generate` → `start_generate` → `run_generation_batch` → `run_generation_job` | Background Tokio task; a `Semaphore(1)` serializes generator access; progress is emitted, output and compiler/planner sidecars are saved, cancellation is checked at multiple stages. | Reuse `run_generation_job` as the per-item engine. Do not create a second image-generation engine. |
| Existing batch mode | `GenerateRequest::normalized_batch_count` and `run_generation_batch` | One request is repeated sequentially from 1–64 times. Later items receive fresh random seeds. | Preserve unchanged. The new queue is a separate operation whose items can each have unique `GenerateRequest` data. |
| Status and cancellation | `AppState.active_jobs`, `JobControl`, `POST /api/cancel`, WebSocket `ServerEvent` | In-memory active job controls, progress/completed/canceled/error events. | Reuse event vocabulary and cancellation behavior, but replace in-memory-only operation status for governed queues with durable queue records. |
| Output inspection | `GET /api/outputs`, `scan_outputs`, `OutputEntry`; output sidecars written by `run_generation_job` | Lists saved output metadata and stores local prompt/planner trace sidecars. | Reuse per-output facts; add operation/job IDs to a queue-owned result record so outputs can be attributed deterministically. |
| Existing bridge boundary | `HANDSHAKE.md`, `bridge/status.json`, LoRA import bridge | Art owns real files and generation state; Cog mediates optional summaries and approved copy-only artifact transfers. | Preserve this boundary. The new module-owned operation API is not a claim that Cog owns Art state. |

## Exact attachment points

### 1. Module contract discovery: extend the current registry

**Attach at:** `chatty-cog/src/module_registry.rs`

1. Add an optional `operation_capabilities` field to `ModuleManifest` **or**, preferably for compatibility, a new `operation_capabilities.json` companion loaded next to the existing `network_capabilities.json` in `discover_modules`.
2. Keep `manifest.json` identity-only and preserve `network_capabilities.json` for network/share semantics.
3. Load `module.md`/`HANDSHAKE.md` only as human/LLM-readable reference material. The machine-readable capability file is authoritative for shape validation; neither document is authority to execute.
4. Add a typed `ModuleOperationCapabilities` model with a contract version, endpoint/transport descriptor, declared operations, schemas/field constraints, media types, limits, and approval requirements.

**Why here:** this is the sole current discovery path. Extending it allows a second module or mock to prove agnosticism without adding IDs or Chatty-Art branches to Cog core.

### 2. Host-side capability projection: parallel to, not inside, network lanes

**Attach at:** `chatty-cog/src/capability_orchestrator.rs`

1. Add an operation-capability record derived from the registry's new typed metadata.
2. Expose discovery/description/list methods which return a module's declared operations without contacting the module or executing anything.
3. Reuse the current preference for deterministic selection and explicit ambiguity rejection. If two modules satisfy a request and the user has not selected one, return candidates for human/LLM review instead of silently selecting.

**Do not attach to:** `HostCapabilityLaneKind`, `ModuleNetworkFeature`, workflow bundles, or peer routing. Those types model state and artifact exchange, not local execution authority.

### 3. Proposal and approval state: a new Cog-owned, durable layer

**Attach near:** `ChattyCogApp` state and helpers in `chatty-cog/src/main.rs`; a new focused module is preferable, for example `src/module_operations.rs`.

The missing host types should distinguish:

1. `TaskSourceRef` — sandbox-relative path, content digest, selected source item/range and source revision observed during interpretation.
2. `OperationProposal` — stable operation/job IDs, LLM interpretation, declared target capability, normalized payload, validation findings and disposition for *every* source item.
3. `ApprovedOperationSnapshot` — canonical serialization of exactly the approved operation/job list; module ID, contract version, capability ID, payload digest, limit snapshot, selected job IDs, approver action/time and snapshot digest.
4. `OperationSubmissionReceipt` — snapshot ID/digest, module-returned operation ID and acknowledgement facts.
5. `OperationStatus`/`OperationResult` — module-owned execution state projected into Cog without becoming Cog's source of truth.

Store proposals and approvals under Cog's data root (for example a dedicated `memory/module_operations/` directory) with atomic write/rename behavior. Do not store a mutable path as the thing approved; store canonical bytes plus a digest.

### 4. Prepare and review UI: reuse the existing approval posture

**Attach at:** `chatty-cog/src/module_ui.rs` and/or the existing Modules tab wiring in `src/main.rs`.

Add a generic operation review surface that shows:

- original sandbox source and its digest;
- LLM interpretation separately from each normalized module payload;
- unsupported/ambiguous/failed item dispositions;
- declared limits and required approvals;
- exact proposed job list and snapshot digest before approval;
- operation status and result records after submission.

This should not emulate Chatty-Art's form field by field. Its purpose is review/approval of declared capability payloads; Art keeps its own rich dashboard.

### 5. Sandbox-source ingestion: reuse existing guards, add source identity

**Attach at:** `chatty-cog/src/main.rs::sandbox_read`, `parse_sandbox_rel_path`, and the `SandboxAction` path in `src/sandbox_ops.rs`.

No general filesystem access is required. Add a deliberate action that takes an already-allowed sandbox-relative task file and records its bytes/digest as a `TaskSourceRef`. For image/media inputs, stage explicit module inputs only after validating them against the selected capability's declared input media/path policy.

The source file can change after proposal or approval. That must create a new source digest and a new proposal; it must not mutate an approved snapshot.

### 6. Chatty-Art adapter/operation service: module owns acceptance

**Attach at:** `chatty-art/src/main.rs` router and `AppState`.

Add a small operation API alongside the existing local dashboard routes, conceptually:

- `GET /api/module-capabilities` — serves the actual versioned Art operation declaration;
- `POST /api/operations/validate` — validates a proposed Art payload using Art's own current model/assets/limits, no execution;
- `POST /api/operations/submit` — verifies and durably accepts an approved immutable snapshot, returns an operation ID;
- `GET /api/operations/{id}` — durable status and per-job records;
- `POST /api/operations/{id}/cancel` — asks the module-owned executor to stop;
- `POST /api/operations/{id}/retry` — produces a new bounded attempt for eligible job IDs, never mutates/duplicates an existing successful job.

These names are implementation candidates, not a mandate to expose a remote/public API. The existing service is loopback-only; retain that restriction. Cog should resolve the actual URL from module launch metadata rather than hard-coding port 7878.

### 7. Chatty-Art queue executor: adapt the existing engine

**Attach at:** `chatty-art/src/main.rs::run_generation_batch` and `run_generation_job`; shared types belong in `chatty-art/src/types.rs` or a focused new queue module.

Introduce an Art-owned persisted operation record containing an immutable accepted snapshot and per-job state. The executor should select the next pending distinct-prompt item sequentially, then invoke the existing `run_generation_job` for each item. Keep `generation_gate: Semaphore(1)` as the resource/concurrency control for this first vertical slice.

`run_generation_batch` stays the existing single-prompt randomized-seed feature. The new executor must not reinterpret `batch_count`; a distinct-prompt queue item may itself use an allowed existing batch count only if the declared operation contract explicitly permits it and the resulting expanded total remains within approved limits.

## Approval enforcement: required module-side rule

Cog approval is evidence, not an authority assertion that Art may blindly trust.

On `submit`, Chatty-Art must independently perform all of the following before it creates an executable operation:

1. Decode the canonical submitted snapshot and recompute its digest from canonical bytes.
2. Verify the snapshot declares `chatty_art`, a supported contract version and a currently supported capability ID.
3. Verify the snapshot's capability declaration/digest matches the version Art serves or otherwise reject it as stale/incompatible.
4. Verify required approval fields are present and bind to the exact snapshot digest, selected job IDs, declared limits and expiry policy. A free-text `approved: true`, UI state, task file, or Cog log entry is insufficient.
5. Enforce a replay/idempotency key keyed to the approved snapshot digest. A duplicate submit returns the existing operation receipt; it does not enqueue another run.
6. Re-validate every item with the same module-owned validation used for normal generation: model availability, references, LoRAs, media type, paths, resource limits and supported settings.
7. Store the accepted snapshot and initial job records durably *before* scheduling the executor.
8. Enforce the approved upper bounds again during execution (job count, expansion count, concurrency, output destination and retry budget). A changed source task, a changed Cog proposal or a changed dashboard field cannot alter the accepted queue.

For a local loopback integration, the approval proof can initially be a module-validated receipt written after the human action in Cog and submitted together with the canonical snapshot. The receipt needs a versioned, canonical schema and snapshot digest binding. If threat modeling later includes another local process impersonating Cog, add authenticated local IPC/capability tokens; do not misrepresent an unauthenticated HTTP flag as cryptographic proof.

## Genuinely missing mechanisms

The following do **not** exist today and should be implemented explicitly rather than inferred from current names:

| Missing mechanism | Evidence of gap | Minimum addition |
| --- | --- | --- |
| Operation capability contract | Current `network_capabilities.json` only declares network features/asset lanes. `HANDSHAKE.md` is prose. | Versioned `operation_capabilities.json` plus typed discovery model and documentation. |
| Generic operation lifecycle | Cog has no discover/describe/prepare/validate/invoke/status/result operation abstraction. | New host operation service/state module, independent of network bundle code. |
| Immutable approval binding | Sandbox approval exists, but it authorizes sandbox actions; no module operation snapshot or digest exists. | Canonical snapshot, digest-bound approval receipt and visible approval UI. |
| Module-side approval verification | Art's `/api/generate` accepts `GenerateRequest` directly; no approval or snapshot verification is present. | Module-owned submit validation as specified above. |
| Multi-distinct-prompt queue | Art only loops one `GenerateRequest` in `run_generation_batch`; `batch_count` clamps to 1–64. | Persistent operation with individually identified job payloads and outcomes. |
| Durable queue recovery/resume | `AppState.active_jobs` is an in-memory `HashMap`; `JobControl` is only an atomic cancel flag. | Persisted operation/job journal and restart reconciliation/resume policy owned by Art. |
| Operation status/result API | Art has WebSocket live events and output listing but no durable job/operation query endpoint. | Durable status/result records and generic query endpoints. |
| Generic second-capability proof | Existing demo modules are UI/bridge examples, not a declared operation adapter. | Small mock or simple non-media module implementing the same contract and lifecycle. |

## Smallest coherent delivery order

1. **Define and test contract types in Cog.** Add companion discovery and a checked-in schema/example document. Keep all old modules compatible when no operation-capability file is present.
2. **Implement Cog proposal/approval persistence.** Start with a manually authored structured proposal; retain source-item mapping and dispositions. Add snapshot/digest/receipt tests before LLM parsing convenience.
3. **Implement the Art declaration and validation endpoint.** Its declaration must describe only currently supported image/GIF/video/audio request fields and real limits. Reuse `resolve_generate_context` rather than duplicate validation.
4. **Implement Art's durable distinct-prompt queue.** Submit only accepted snapshots; use the current `run_generation_job`; preserve current batch behavior. Implement idempotency, cancellation, restart state and no-overwrite behavior.
5. **Connect Cog submit/status UI to Art.** Show review before approval, then poll status and render results without assuming Cog owns execution.
6. **Add the second, structurally different mock adapter.** Use it to test discovery, validation, approval binding and result flow without a Chatty-Art branch in Cog.
7. **Add LLM-assisted task-file interpretation last.** It creates proposals only. Any ambiguity/unsupported source item remains explicit and blocks or narrows approval as appropriate.

## Test map

### Cog tests

- Companion contract discovery: absent, malformed, unsupported version, duplicate operation ID and capability merge behavior.
- Contract-level payload validation: required fields, typed values, defaults, declared media, size/path limits.
- Source mapping: a multi-item sandbox file produces stable IDs and every source item has a disposition.
- Approval: canonicalization/digest stability; approval receipt must bind to the selected immutable jobs and limits; changed source or payload forces a new snapshot.
- Host behavior: ambiguous module/capability selection remains unresolved; prepare never invokes; unsupported capability cannot be submitted.
- Status/result projection: malformed module responses are surfaced as failures and cannot overwrite an approved snapshot.

### Chatty-Art tests

- Capability declaration agrees with accepted payloads and real `resolve_generate_context` validation.
- Submit rejects missing/altered/mismatched snapshot digest, wrong module/contract/capability, stale declaration, missing approval binding and over-limit jobs.
- Submit idempotency returns one operation rather than duplicate execution.
- Distinct-prompt items execute sequentially through the existing generator, report individual outputs/errors and preserve source/job identity.
- Cancel, restart recovery/resume policy, retry eligibility and retry budget; completed jobs are never regenerated by recovery.
- Existing `batch_count` behavior remains 1–64 and continues to use fresh random seeds for repeated runs.

## Non-goals / boundaries

- Do not give Cog unrestricted local filesystem or arbitrary process/HTTP access.
- Do not route this through ChattyCog LAN peer transport or treat workflow bundles as operation authorizations.
- Do not auto-accept a generated asset into Chatty-Quest or another module.
- Do not allow documentation, task files, bridge status, WebSocket events or an LLM response to become an executable permission grant.
- Do not replace Art's dashboard, renderers or `run_generation_job` pipeline.

## Evidence inspected

- `chatty-cog/src/module_registry.rs` — current manifest/companion discovery and network-only capability model.
- `chatty-cog/src/capability_orchestrator.rs` — capability records and ambiguity-safe asset routing.
- `chatty-cog/src/module_bridge.rs` — bridge status/state/asset file structures and bounded I/O.
- `chatty-cog/src/sandbox_ops.rs` and `chatty-cog/src/main.rs` — user-approved sandbox action flow and path guards.
- `chatty-cog/src/module_ui.rs` and `chatty-cog/src/module_host.rs` — hosted module and support-panel surfaces.
- `chatty-art/src/main.rs` — loopback Axum routes, prompt preparation, direct generation, in-memory job control and sequential batch implementation.
- `chatty-art/src/types.rs` — `GenerateRequest`, batch constraint and server event types.
- `chatty-art/HANDSHAKE.md`, `manifest.json`, `network_capabilities.json`, and `visual_load.json` — current identity, hosted UI and bridge boundaries.
