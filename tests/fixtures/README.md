# Browser interaction fixture

`browser_interaction_form.html` is a local, no-network page for exercising the staged browser completion flow.

Serve `tests/fixtures` from a local HTTP server, then open `browser_interaction_form.html` in ChattyCog's Browser tab. Inspecting it should expose three sections, required email/select fields, safe checkbox/radio/select controls, a direct-human file upload, and a direct-human submit button.

The form's submit handler deliberately prevents network submission and records only a local confirmation message.

The Browser toolbar also exposes **Map fixture**. It serves a local same-origin root with 24 child pages, pacing child responses so pause/resume and restart recovery can be verified without touching an external site.
