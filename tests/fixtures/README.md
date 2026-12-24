# Browser interaction fixture

`browser_interaction_form.html` is a local, no-network page for exercising the staged browser completion flow.

Use **Fixture** in the Browser toolbar to serve and open the local page. It contains contact and eligibility sections, required email/select fields, safe checkbox/radio/select controls, a disabled control, and direct-human password, file upload and submit controls. It also includes local download and external-protocol links, a delayed-acknowledgement control, a protected-value echo, and a control that changes the inspected surface for stale-proposal checks.

The form's submit handler deliberately prevents network submission and records only a local confirmation message.

The Browser toolbar also exposes **Map fixture**. It serves a local same-origin root with 24 child pages, pacing child responses so pause/resume and restart recovery can be verified without touching an external site.
