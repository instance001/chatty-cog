# Module operation capabilities

`operation_capabilities.json` is an optional, versioned declaration of a module's supported operation interface. ChattyCog uses it for discovery and validation only. It does not grant permission, invoke an operation, or replace module-side validation.

Place it beside `manifest.json`:

```text
modules/<module>/
  manifest.json
  operation_capabilities.json
  module.md                 # optional human/LLM-readable detail
```

Only contract version `1.0` is currently accepted. An invalid companion file makes module discovery fail rather than silently treating an undeclared operation as available.

## Version 1.0 shape

```json
{
  "contract_version": "1.0",
  "module_id": "example_module",
  "documentation_path": "module.md",
  "interface": {
    "kind": "local_http",
    "endpoint_path": "/api/module-operations/stage"
  },
  "operations": [
    {
      "operation_id": "stage_example",
      "display_name": "Stage example",
      "description": "Validates and stages a proposed example without executing it.",
      "supported_actions": ["stage"],
      "inputs": [
        { "name": "jobs", "value_type": "array", "required": true }
      ],
      "outputs": [
        { "name": "preview", "value_type": "object" }
      ],
      "resource_limits": {
        "max_jobs_per_operation": 16,
        "max_concurrency": 1,
        "max_input_bytes": 1048576,
        "max_retries_per_job": 1
      },
      "approval": {
        "required": true,
        "immutable_snapshot_required": true
      }
    }
  ]
}
```

Supported actions are `prepare`, `stage`, `execute`, `status`, `cancel`, and `retry`.

- `prepare` is validation or preview work that leaves the module's reviewable input state unchanged.
- `stage` is an explicit module-owned capability to populate its reviewable input fields or job queue without execution. It must never be inferred merely because a module is open.
- `execute` is consequential work and must require approval plus an immutable snapshot.

For an explicit stage operation, Cog can construct a `ModuleStageSubmission` only after validating that the immutable snapshot and approval receipt bind to this exact declared contract digest. The accepting module must still validate the request and its live queue state before staging. No capability declaration or stored receipt is execution authority.

Supported value types are `string`, `integer`, `number`, `boolean`, `object`, `array`, and `file`. Only `file` fields may declare `accepted_media_types` or output `media_types`; media entries use MIME types such as `image/png` or `image/*`.

Version 1.0 supports two interface kinds:

- `local_http` is for module-owned operations such as staging. Its `endpoint_path` is an absolute path relative to the module's *live hosted endpoint*, for example `/api/module-operations/stage`. It must not contain a query, fragment, or parent traversal. A capability declaration never carries a host, port, development-repository location, or credential. Runtime staging resolves and verifies the live hosted-module endpoint before combining it with this path.
- `hosted_bridge` is for the existing hosted bridge channel. It is appropriate for a read-only `status` operation or observation. It does not create a second transport, a command endpoint, or host authority to edit the module. The module publishes module-owned state through the bridge it already uses while the host only observes it.

`observation` is optional. When present, it identifies the module's read-only state surface and a minimum polling interval. Observation is never execution authority. A module can expose only an observation, only operations, or both.

`documentation_path` is a relative path inside the module folder. It is explanatory material only, never an executable permission grant.
