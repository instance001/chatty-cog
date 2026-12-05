# Review Queue protocol demo

This standalone module owns a small editable checklist queue. Its only declared operation is `stage_review_queue`: it accepts an approval-bound snapshot, validates it, and replaces its own reviewable queue. It has no execution capability.

The dashboard can edit the queue independently. Those edits mark the queue dirty, and a later staging request must explicitly confirm replacement.
