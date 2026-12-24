# Browser workspace

The permanent **Browser** tab provides ordinary multi-tab browsing inside ChattyCog. It is part of the host, not a drop-in module. Use the page tabs and `+` / `×`, address bar, navigation controls and bookmarks as needed. Windows uses the WebView2 runtime; browsing and model access require connectivity when their destinations require it.

## Chat and browser surfaces

**AI panel** shows the main ChattyCog conversation, composer, Hot Memory and Luke Warm in the Browser tab. Drag its divider to resize it; at narrower widths the memory panels move above the conversation. The Chat tab's **Show browser** control displays the selected live browser page beside chat. These are two presentation surfaces for the same conversation and browser authority, not independent chat or browser sessions. The live WebView moves between surfaces; simultaneous page mirroring is not provided.

## Maps and finding a page

1. Navigate to an HTTP(S) site. Set **Map bounds** for the maximum number of pages (1–50) and link depth (0–3), then choose **Map this site**. Mapping is opt-in, stays within the approved origin and records a bounded navigation inventory; it may navigate through the mapped pages. It is not a full content crawl or permission to interact with forms.
2. Use **Stop map** to pause. A paused queue can be resumed or discarded. Captured workflow artifacts remain when the queue is discarded. If protected input blocked a queue, discard that blocked queue rather than resuming it.
3. Open **Saved site maps** to see maps grouped by origin. Select a map to choose up to five captured page inventories for bounded AI analysis, or open its durable index in Sandbox. **Remove map** removes it from the browser collection after confirmation; its Sandbox workflow artifacts remain.
4. Choose **Find on site…** and describe what you want. The finder uses the most recent completed map for the current origin. If none is available, explicitly check **Map this site first if it is not mapped** to start one using the displayed bounds. The request and up to 100 mapped page titles and addresses are sent to the selected model in bounded passes. The finder may open a likely same-origin destination in the originating tab and reports its result in chat. It stops if the originating tab or page changes, the tab becomes protected, the model cannot provide a usable choice, or the context is insufficient. Results are suggestions, not a guarantee that the requested information exists there.

## Capturing a page for review

**View page** captures a read-only text view locally; it is not automatically sent to the model. If the capture is incomplete, **Continue capture** requests the next bounded segment. Save the source to Sandbox to use **Prepare scratchpad note** or **Start durable review**. Review prompts are prepared for the shared composer and sandbox actions remain subject to approval. Dynamic pages can change while being captured; verify the captured text before relying on it. See [Inference budgets and document review](INFERENCE_BUDGETS.md).

## Assisted form completion

1. On a suitable page, choose **Interact…** to inspect actionable controls. Inspection is read-only and does not reveal existing field values to the model.
2. Choose **Create editable staged draft**, or **Ask ChattyCog to propose draft** for a model-assisted proposal. An incomplete proposal is valid. Review selections and proposed values, enter or amend fields yourself, and exclude unwanted actions.
3. Apply selected changes only after reviewing them. The action applies eligible fields and choices; it does **not** submit the form. Inspect the actual page and directly handle anything the sheet missed, including passwords, file uploads and consequential controls such as final submission.

Private human input is held in host-managed temporary state and delivered through the live browser channel. **Remember for this app session only** is an explicit per-field opt-in, not a saved profile or browser autofill; otherwise values are one-time. Protected contents are not recorded in proposal artifacts or value-free receipts. Before private input is delivered, the originating tab is guarded: capture, interaction inspection, mapping and AI analysis are withheld for the rest of that tab session, including when delivery is interrupted or its outcome is unknown. Continue on the live page or open a clean analysis tab. **Stop waiting for result** resolves an outstanding wait without declaring success or unlocking the tab.

This is a boundary in ChattyCog's own pipeline. The destination website, WebView profile/storage and operating system can handle data separately. Check the page after application; a receipt does not guarantee a website accepted or retained a value. Do not enter credentials or other high-risk values in the assisted sheet; operate those directly on the page.

## Blocked requests and downloads

Pop-ups and non-web protocol requests are blocked by default. The originating tab can show the destination and, for supported requests, an explicit one-time allow action. Review the destination and warning first; external protocols are handed to an OS-registered application, which controls what happens next.

A website download requires approval. The save dialog offers the portable ChattyCog `downloads/` folder or a user-chosen location. The originating tab displays started, completed or failed/interrupted feedback. If the ChattyCog downloads folder is unavailable, that choice cancels the download.

## Local fixtures

The toolbar's **Fixture** and **Map fixture** open local validation pages. See [tests/fixtures/README.md](../tests/fixtures/README.md) for their scope. They are development aids, not browser permissions or production sites.
