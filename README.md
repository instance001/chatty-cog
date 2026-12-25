# chatty-cog

Local-first, tabbed desktop GUI for hybrid AI workflows on Windows.

## License

ChattyCog is released under the [GNU Affero General Public License v3.0](LICENSE).

Core stance:

Your brain.
Your lane.
Your AI venue.

- local when you want privacy, low friction, and no account dependency
- cloud when you need a stronger or more specialized model
- hybrid when the task calls for the right tool rather than one ideology

chatty-cog does not require internet or cloud services to function. Local use remains the default foundation. But the app can now also surface optional BYO cloud model entries beside local GGUFs so the user can decide what fits the current job best instead of being trapped in one lane.

That means user sovereignty is the point:

- keep local-first as the baseline
- make cloud optional, not mandatory
- let the operator choose the right model for the task at hand

That peer-to-peer mode is only for chatty-cog-to-chatty-cog connections. It is intentionally incompatible with chatty-edu networking.

This repo currently contains one Rust GUI app crate: `chattycog_gui`.

## Screenshots

![ChattyCog main workspace](<./assets/Screenshot 2026-07-30 122131.png>)

| Workspace views | Supporting panels |
| --- | --- |
| ![ChattyCog chat workspace](<./assets/Screenshot 2026-07-30 122141.png>) | ![ChattyCog model selection](<./assets/Screenshot 2026-07-30 122150.png>) |
| ![ChattyCog module workspace](<./assets/Screenshot 2026-07-30 122158.png>) | ![ChattyCog logs view](<./assets/Screenshot 2026-07-30 122209.png>) |
| ![ChattyCog sandbox view](<./assets/Screenshot 2026-07-30 122310.png>) |  |

## Architecture Map

```mermaid
flowchart TB
    user["Operator<br/>local desktop user"] --> shell["ChattyCog GUI shell<br/>Chat, Browser, Models, Logs, Modules, Sandbox, Networking"]
    shell --> orchestrator["Orchestrator chat<br/>main working assistant"]
    shell --> modelPicker["Unified model selector<br/>local GGUF + BYO cloud entries"]

    modelPicker --> localLane["Local GGUF lane<br/>llama.cpp runtime, Vulkan or CPU"]
    modelPicker --> cloudLane["Optional cloud lane<br/>OpenAI-compatible, Anthropic, Gemini"]
    localLane --> orchestrator
    cloudLane --> orchestrator

    shell --> bookkeeper["Bookkeeper<br/>memory, logging, search"]
    bookkeeper --> hot["Hot Memory / active context<br/>visible working set"]
    bookkeeper --> luke["Luke Warm / rolling summary<br/>recent activity rollup"]
    bookkeeper --> cold["Cold log / audit history<br/>append-only JSONL"]
    bookkeeper --> departments["Module status rundowns<br/>per-module summaries"]
    hot --> orchestrator
    luke --> orchestrator
    departments --> orchestrator

    shell --> browser["Browser workspace<br/>tabbed pages + opt-in site maps"]
    browser --> orchestrator
    browser --> sandbox

    shell --> sandbox["Chatty_Sandbox<br/>approved local file work"]
    sandbox --> scratchpad["Scratchpad + task ledger<br/>durable working notes"]
    scratchpad --> orchestrator

    shell --> modules["Drop-in modules<br/>manifest-driven tabs"]
    modules --> hosted["Hosted module UI<br/>native window or webview"]
    modules --> bridge["ChattyCog bridge<br/>status, logs, assets, rundowns"]
    bridge --> departments

    shell --> peers["Optional LAN peers<br/>ChattyCog-to-ChattyCog only"]
    peers --> bundles["Workflow bundles + handoff notes<br/>local, user-approved sharing"]

    classDef userLayer fill:#eef7f2,stroke:#25624f,color:#14231d;
    classDef hostLayer fill:#fff8ec,stroke:#9b5b2e,color:#2a1b10;
    classDef memoryLayer fill:#f3f0ea,stroke:#777,color:#333;

    class user,shell,orchestrator,modelPicker userLayer;
    class localLane,cloudLane,browser,sandbox,scratchpad,modules,hosted,bridge,peers,bundles hostLayer;
    class bookkeeper,hot,luke,cold,departments memoryLayer;
```

## Quickstart (Windows)

1) Prereqs
- Install Rust (stable).
- Install LLVM (for bindgen / libclang). The normal Windows installer path is `C:\Program Files\LLVM\bin`; if LLVM is elsewhere, set `LIBCLANG_PATH` to its `bin` folder.

2) Folder layout
ChattyCog creates its working folders on first run. In a source checkout, the active base is the repo root. In a packaged unzip-and-run release, the active base is the folder beside `chattycog_gui.exe`. Set `CHATTYCOG_BASE_PATH` to force a different portable or shared location.

- `models/` - put your `.gguf` files here
- `runtime/windows/` - put `llama.dll` + `ggml-*.dll` backends here (Vulkan + CPU)
- `modules/` - drop-in modules (each module needs a `manifest.json`)
- `browser/` - browser workspace and profile data; `downloads/` is the portable download destination
- `Chatty_Sandbox/` - scratch folder the app can browse/edit (and the orchestrator can access via user-approved tool requests)
- `memory/` - local audit history and summaries:
  - `cold_log.jsonl` (long-term, append-only event log)
  - `lukewarm.txt` (rolling summary; the app's `Luke Warm` UI label)
  - `departments.md` / `departments.json` (compatibility filenames for latest per-module "what happened" rundowns)

3) Build + run
```bash
cargo build --bin chattycog_gui
cargo run --bin chattycog_gui
```

Optional smoke test (loads runtime + runs a tiny generation):
```bash
cargo run --bin smoke_llama
```

## ChattyCog at a glance

**ChattyCog is a desktop workspace where you can work with an AI assistant, browse the web, manage files, and use specialised tools—all in one place.** You can run supported models on your own computer or choose to connect a cloud model.

With ChattyCog, you can:

- **Talk things through** with an AI assistant that keeps useful working context close at hand.
- **Browse alongside your assistant**, map a site, find likely pages, and review information without constantly switching windows.
- **Get help with forms** by reviewing suggested entries and filling in private details yourself before anything is applied.
- **Work through longer text documents** in manageable sections, with notes and progress saved along the way.
- **Connect specialised modules** for different kinds of work while keeping each tool in its own workspace.
- **Choose your setup:** keep work local, bring your own cloud models, or connect with nearby ChattyCog instances.

Together, these features give you a place to explore, plan, create, and carry work forward with your AI alongside you.

**Your brain. Your lane. Your AI venue.**

## What you get

- **Chat tab**: talk to a selected local or BYO cloud model.
- **Browser tab**: browse with multiple page tabs, opt into bounded same-origin site maps, find a likely page using a saved map, capture page text, and review staged form completion. A resizable chat surface shares the main conversation and memory; the Chat tab can show the same live browser page. See [Browser workspace](docs/BROWSER.md).
- **Inference budgets and long documents**: configure practical context and reply cap independently in Models. The shared reader reviews supported Sandbox text in checkpointed ranges. See [Inference budgets and document review](docs/INFERENCE_BUDGETS.md).
- **Chat runtime visibility**:
  - runtime status shows whether ChattyCog is on a local GPU/Vulkan path, local CPU path, cloud path, or error path
  - the chat header now includes a unified model selector, `Open GGUF...`, `Refresh`, and a live `Reply cap` readout
  - the chat composer enters a `Please wait` state while a reply is still generating, so rapid-fire extra turns do not get injected into the same inference run
  - assistant reasoning can be expanded/collapsed in-place from a dedicated disclosure row
  - inline `Interrupt` button lets you stop the current reply without leaving the composer
- **Chat layout**:
  - responsive chat workspace with `Hot Memory`, the main transcript, and `Luke Warm`; memory panels move above the transcript when space is narrow
  - the transcript and assistant thinking views are clamped to the center panel width so long sessions should wrap inward instead of slowly widening the whole workspace
  - multiline composer (`Enter` sends, `Shift+Enter` adds a new line)
- **Hot Memory / active context**: small, user-visible working set of recent/pinned items.
- **Models tab control surface**:
  - add BYO cloud model entries in-app
  - choose between OpenAI, OpenAI-compatible, Anthropic, and Gemini provider families
  - test connection health before saving or selecting an entry
  - keep last-known health state and last-check freshness visible in the saved list
  - retest stale saved cloud entries in one sweep
  - retest failed saved cloud entries in one sweep
  - filter the saved list down to unhealthy cloud entries only
  - float unhealthy cloud entries to the top in the normal all-entries view
  - click failure reason chips to jump a saved entry back into the editor with likely-fix focus
  - show a short provider-aware repair hint after those chip-driven editor jumps
  - offer one-click safe autofills in that hint area when ChattyCog knows the correction
  - offer one-click exact-value helpers beside provider example model strings
  - remember last verified working model strings per saved cloud entry
  - keep cloud models listed beside local GGUFs
  - choose separate model targets for the main orchestrator and the Bookkeeper
- **Logs tab**:
  - **Bookkeeper** support role that records events/messages to the local audit history (`cold_log.jsonl`)
  - semantic search (Option B, embeddings) + keyword search fallback (Option A)
  - `Luke Warm` rolling summary persisted to `lukewarm.txt`
  - semantic search filters by `module_id` (module identifier, historically called department) and/or `tag`
  - append ad-hoc events with `module_id` + `tags` + optional `payload_json`
- **Sandbox tab**: browse/edit/save files inside `Chatty_Sandbox/`.
- **Sandbox task mode**:
  - the chat composer can explicitly mark a turn as a sandbox file task
  - choose `Create file` or `Edit file`, set a target `.md` / `.txt` path, and ChattyCog will steer the model toward deterministic sandbox JSON instead of making it infer intent from freeform wording
  - approved sandbox actions automatically open the touched file and focus the Sandbox tab
- **Behaviour profile library**:
  - the Models tab includes the `Capsule library` product surface for saved behaviour/style injections
  - users can save multiple named profiles, activate one for the current task, or fall back to native ChattyCog voice
- **Networking tab**:
  - discover nearby ChattyCog instances on the same trusted local network
  - connect/disconnect peers
  - make this device available for connectivity
  - send and receive short local handoff notes
  - send and receive generic workflow bundles for sharing a whole ChattyCog setup between nearby instances
  - rename/group nearby devices locally so larger peer lists stay manageable
  - peer networking is intentionally limited to other ChattyCog instances, not Chatty-EDU devices
- **Modules**:
  - scan `modules/*/manifest.json`, open modules from the **Modules** menu into closable tabs
  - module state surfaces (`ui.json` form -> `state.json`, or `STATE_TEMPLATE.md`/`workspace.md`)
  - auto "suspend rundown" (Bookkeeper-generated) on tab leave, used as cross-module context
  - optional module shared-state transfer stays separate from the generic workflow-bundle lane

## Compounding workflow loops

One of ChattyCog's strongest use cases is not just "open a module in a tab."
It is using the orchestrator, sandbox, hosted module tabs, and handoff lanes together to build a compounding workflow loop without bouncing back out to the desktop.

```mermaid
flowchart LR
    cog["ChattyCog<br/>orchestrator + sandbox + module host"] --> plan["Plan / brief<br/>goals, prompts, asset needs, mod notes"]
    plan --> art["Chatty-art<br/>generate candidate images, GIFs, video, audio"]
    art --> quest["Chatty Quest / other modules<br/>use media in scenarios, docs, packs, UI"]
    art --> lora["Chatty-lora<br/>curate candidates into datasets<br/>train or prepare LoRAs"]
    lora --> art
    lora --> quest

    quest --> feedback["Playtest / inspect / compare<br/>what worked, what failed, what is missing"]
    feedback --> rundown["Module rundown + bridge status<br/>receipts back to ChattyCog"]
    rundown --> cog

    cog --> next["Next iteration<br/>refine prompt, dataset, asset request, or module plan"]
    next --> art
    next --> lora
    next --> quest

    sandbox["Chatty_Sandbox<br/>durable notes, templates, task ledgers"] -. supports .-> cog
    cog -. writes/reads .-> sandbox
```

In practical terms, that means:

- the main ChattyCog AI can help you plan the next move
- the sandbox can hold working notes, templates, prompts, and task ledgers
- a hosted module can keep its own real dashboard or native UI open in a tab
- the bridge or module rundown can feed back "what happened" into the next step
- you can iterate across tools while staying inside one window

Example flywheel:

1. Use ChattyCog to help draft a dataset template or content structure for a `chatty-quest` modding pack.
2. Keep those notes in `Chatty_Sandbox/` so the orchestrator can refine them over multiple turns.
3. Open a hosted tool module such as `chatty-art` in a tab and generate candidate media without minimizing to desktop.
4. Have ChattyCog inspect or discuss those outputs through the hosted surface, sandbox notes, and module handoff context.
5. Move to a `chatty-lora` module lane and ask for training-plan advice, dataset cleanup ideas, or prompt adjustments based on what just worked or failed.
6. Feed the improved prompts, media decisions, or training notes back into the next `chatty-quest` or `chatty-art` pass.

That creates a flywheel:

- plan
- generate
- inspect
- adjust
- hand off
- repeat

Why ChattyCog is useful here:

- the orchestrator can keep the wider goal in view
- the sandbox gives you a durable local working area
- hosted module tabs keep the real tool surfaces in front of you
- suspend rundowns and bridge status give the next step usable context
- the whole loop can stay inside the app instead of becoming a desktop juggling act

This is especially useful for "compound creation" work where one tool's output becomes another tool's input:

- game modding datasets
- media generation loops
- LoRA training preparation
- prompt refinement across tools
- iterative asset pipelines

ChattyCog does not magically collapse those tools into one monolith.
What it does is give them a shared working surface, a shared handoff language, and a shared iteration loop.

## Troubleshooting

- If chat replies still feel cut off too early:
  - confirm the chat header `Reply cap` value is what you expect
  - the Models tab now updates live chat settings immediately, and the next Save will persist them to `config/preferences.json`
- If the app can't load the runtime, check:
  - `runtime/windows/llama.dll` exists
  - `runtime/windows/ggml.dll` exists
  - Vulkan driver is installed (Vulkan loader typically comes with the GPU driver)
- If build fails in `build.rs` with libclang errors:
  - ensure LLVM is installed and `LIBCLANG_PATH` points to the LLVM `bin` folder

## Docs

- User manual: `docs/USER_MANUAL.md`
- Browser workspace and interaction boundaries: `docs/BROWSER.md`
- Inference budgets and long-document review: `docs/INFERENCE_BUDGETS.md`
- Networking guide: `docs/NETWORKING.md`
- Architecture notes: `docs/ARCHITECTURE.md`
- Chat UI smoke checklist: `docs/CHAT_UI_SMOKE_CHECKLIST.md`
- Modules / plug-in system: `docs/MODULES.md`
- Module operation and observation contract: `docs/MODULE_OPERATION_CAPABILITIES.md`
- Module packaging and release guide: `docs/MODULE_PACKAGING_GUIDE.md`
- Demo modules onboarding: `docs/DEMO_MODULES.md`
- Changelog: `docs/CHANGELOG.md`
