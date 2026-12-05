# Governed module-operation lifecycle records

This layer records preparation and human approval for future module-operation handoffs. It does not grant execution authority.

## Lifecycle boundaries

1. A `TaskSourceReference` identifies a sandbox-relative source and fixes its SHA-256 content digest.
2. An `OperationProposal` records every interpreted item as `prepared`, `unsupported`, `ambiguous`, or `failed`. Only prepared items contain a normalized payload.
3. `ApprovedOperationSnapshot::from_proposal` creates an immutable, canonical snapshot. It includes exactly all prepared items, the source references, operation target, contract version and contract digest.
4. `HumanApprovalRecord` binds a local human approval event to one exact snapshot ID and digest.
5. `ModuleStageSubmission::from_approved_snapshot` can construct a transport-neutral, explicit staging request only when the snapshot, approval receipt and current declared contract digest all bind exactly.

The proposal remains a record of interpretation; the snapshot remains a record of bounded prepared work; the approval remains evidence that a local human approved that snapshot. None of these files authorizes a module to execute work simply by existing.

Before transport, the host must resolve the installed module's verified live hosted endpoint and append the capability's relative endpoint path. The accepting module must independently verify the canonical snapshot, digest, capability/contract compatibility, approval binding, scope and idempotency before it stages or schedules anything.

## Persistence

`ModuleOperationRecordStore::under_memory_dir(...)` stores immutable JSON under:

```text
memory/module_operations/
  proposals/
  snapshots/
  approvals/
```

Records are canonicalized before persistence. Re-persisting identical bytes is idempotent; attempting to replace an existing record with different bytes is rejected. Snapshot loads recompute the canonical digest and reject tampering.

This layer does not yet create these records from the UI or LLM, nor does it send staging HTTP requests. That deliberate omission keeps preparation, approval and invocation separate until their user-facing and module-side protocols are implemented.

Module-side staging is also separate from local preparation. A future host may submit prepared inputs to a module only when that module explicitly advertises and implements `stage`; the module must keep the staged values reviewable and must not run them as a side effect.
