ChattyCog - Windows portable release

Double-click:

  Run ChattyCog.bat

Included binaries:

  chattycog_gui.exe
  chattycog_webview_host.exe

Included runtime:

  runtime\windows\llama.dll and the required ggml CPU/Vulkan backends

Models are intentionally not bundled. Put your `.gguf` model files in
`models\` beside the launcher after extracting the release.

Writable folders are created beside the launcher on first run.

The permanent Browser tab uses the Microsoft Edge WebView2 runtime.
Browser session data and the optional portable download location are created
in `browser\` and `downloads\` beside the launcher. Site mapping is opt-in.
For browser controls, privacy boundaries and long-document review, see the
repository documentation in docs/BROWSER.md and docs/INFERENCE_BUDGETS.md.
