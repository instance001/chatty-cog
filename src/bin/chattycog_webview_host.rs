use anyhow::{Context, Result, bail};
use chattycog_gui::module_bridge::{
    ModuleBridgeOutgoingRoomEvent, ModuleBridgeSharedRoomEvents, ModuleBridgeSharedRoomState,
    ModuleBridgeSharedState, ModuleBridgeStatus, append_bridge_outgoing_room_event,
    clear_bridge_shared_state, clear_bridge_status, read_bridge_incoming_assets,
    read_bridge_incoming_shared_state, read_bridge_shared_room_events,
    read_bridge_shared_room_state, remove_bridge_incoming_asset, write_bridge_shared_state,
    write_bridge_status,
};
use std::borrow::Cow;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoop},
    window::WindowBuilder,
};
use wry::{
    NewWindowResponse, WebContext, WebViewBuilder,
    http::{Request, Response, header::CONTENT_TYPE},
};

const MODULE_FILE_SCHEME: &str = "chattycogmodule";

fn main() {
    let module_dir = module_dir_from_args();
    if let Err(error) = run() {
        eprintln!("chattycog webview host failed: {error:#}");
        if let Some(module_dir) = module_dir.as_deref() {
            let status = ModuleBridgeStatus {
                summary: format!("Hosted webview could not start: {error:#}"),
                event_type: "host_error".to_string(),
                tags: vec!["hosted-webview".to_string(), "error".to_string()],
                ..Default::default()
            };
            if let Err(status_error) = write_bridge_status(module_dir, &status) {
                eprintln!("chattycog webview host could not write bridge diagnostic: {status_error:#}");
            }
        }
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args = parse_args()?;
    let parent_pid = args.parent_pid;
    let init_script = build_init_script(args.module_dir.as_deref());
    let bridge_dir = args.module_dir.clone();
    let browser_surface = args.module_dir.as_deref().is_some_and(|dir| dir.join(".chattycog-browser").is_file());
    let browser_policy_dir = args.module_dir.clone();
    let hosted_content = resolve_hosted_content(&args)?;
    let mut web_context = WebContext::new(Some(webview_data_directory(args.module_dir.as_deref())?));
    let event_loop = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title(args.title.clone())
        .with_inner_size(LogicalSize::new(1200.0, 800.0))
        .build(&event_loop)
        .context("failed to create webview host window")?;

    let mut builder = WebViewBuilder::new_with_web_context(&mut web_context)
        // The host window is immediately embedded by Cog. Asking WebView2 to
        // move focus while that transition is in progress can return
        // E_INVALIDARG on Windows, even after the view itself was created.
        .with_focused(false)
        .with_initialization_script(&init_script)
        .with_ipc_handler(move |req| {
            if let Some(module_dir) = bridge_dir.as_deref() {
                if let Err(err) = handle_ipc_message(module_dir, req.body().clone()) {
                    eprintln!("chattycog webview bridge error: {err:#}");
                }
            }
        });

    // Browser navigation stays inside the deliberately embedded HTTP(S)
    // surface. A page cannot spawn an unmanaged second WebView or start a
    // download behind the user's back; modules retain their existing host
    // behavior because this policy applies only to the permanent browser.
    if browser_surface {
        let navigation_policy_dir = browser_policy_dir.clone();
        let popup_policy_dir = browser_policy_dir.clone();
        let download_policy_dir = browser_policy_dir.clone();
        let download_complete_dir = browser_policy_dir;
        builder = builder
            .with_navigation_handler(move |url| {
                let allowed = url.starts_with("https://") || url.starts_with("http://");
                if !allowed { write_browser_policy_event(navigation_policy_dir.as_deref(), "non_web_navigation_blocked", &url); }
                allowed
            })
            .with_new_window_req_handler(move |url, _| {
                write_browser_policy_event(popup_policy_dir.as_deref(), "popup_blocked", &url);
                NewWindowResponse::Deny
            })
            .with_download_started_handler(move |url, path| {
                let choice = rfd::MessageDialog::new()
                    .set_title("Download from website")
                    .set_description(format!("A website requested a download. Files can contain malicious content; proceed only if you trust the source.\n\nSource: {url}\n\nSave in the ChattyCog downloads folder?\nYes: ChattyCog downloads folder\nNo: choose another folder\nCancel: block this download"))
                    .set_buttons(rfd::MessageButtons::YesNoCancel)
                    .set_level(rfd::MessageLevel::Warning)
                    .show();
                if choice == rfd::MessageDialogResult::Cancel { return false; }
                let mut dialog = rfd::FileDialog::new().set_title("Save browser download");
                if let Some(name) = path.file_name() { dialog = dialog.set_file_name(name.to_string_lossy()); }
                if choice == rfd::MessageDialogResult::Yes {
                    let Some(dir) = chattycog_gui::app_paths::find_or_create_downloads_dir() else {
                        write_browser_policy_event(download_policy_dir.as_deref(), "download_directory_unavailable", "");
                        return false;
                    };
                    dialog = dialog.set_directory(dir);
                }
                let Some(destination) = dialog.save_file() else { return false; };
                *path = destination;
                write_browser_policy_event(download_policy_dir.as_deref(), "download_started", "");
                true
            })
            .with_download_completed_handler(move |_, _, success| {
                write_browser_policy_event(download_complete_dir.as_deref(), if success { "download_completed" } else { "download_failed" }, "");
            });
    }

    let target_url = match hosted_content {
        HostedContent::DirectUrl(url) => url,
        HostedContent::ModuleFiles {
            root_dir,
            entry_path,
        } => {
            let entry_path_for_url = entry_path.clone();
            builder = builder
                .with_custom_protocol(MODULE_FILE_SCHEME.into(), move |_id, request| {
                    serve_module_request(&root_dir, &entry_path_for_url, request)
                });
            format!("{MODULE_FILE_SCHEME}://localhost/{entry_path}")
        }
    };

    // Register browser navigation feedback before starting the first load.
    if !browser_surface { builder = builder.with_url(&target_url); }
    #[cfg(any(
        target_os = "windows",
        target_os = "macos",
        target_os = "ios",
        target_os = "android"
    ))]
    let webview = builder
        .build(&window)
        .context("failed to build embedded webview")?;

    #[cfg(not(any(
        target_os = "windows",
        target_os = "macos",
        target_os = "ios",
        target_os = "android"
    )))]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window
            .default_vbox()
            .context("failed to create unix webview host container")?;
        builder
            .build_gtk(vbox)
            .context("failed to build unix embedded webview")?
    };

    if browser_surface {
        #[cfg(windows)]
        install_navigation_feedback(&webview).context("install browser navigation feedback")?;
        webview.load_url(&target_url).context("load initial browser page")?;
    }

    let mut last_browser_command_id = String::new();
    let ephemeral_rx = start_ephemeral_input_reader();
    event_loop.run(move |event, _, control_flow| {
        // Browser commands are written by the Cog shell rather than delivered
        // as OS events, so wake on a small bounded cadence to service them.
        *control_flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(80));
        if matches!(event, Event::MainEventsCleared)
            && let Some(module_dir) = args.module_dir.as_deref()
            && let Some(command) = read_browser_command(module_dir)
            && command.id != last_browser_command_id
        {
            if let Err(error) = apply_browser_command(&webview, &command, module_dir) {
                eprintln!("chattycog browser command failed: {error:#}");
            } else {
                last_browser_command_id = command.id;
            }
        }
        if matches!(event, Event::MainEventsCleared) {
            if parent_pid.is_some_and(parent_process_has_exited) {
                *control_flow = ControlFlow::Exit;
                return;
            }
            while let Ok(message) = ephemeral_rx.try_recv() {
                // Never report this error: it could otherwise become a route
                // by which protected input is copied into diagnostics.
                if let Some(module_dir) = args.module_dir.as_deref() {
                    let _ = apply_ephemeral_browser_message(&webview, message, module_dir);
                }
            }
        }
        if let Event::WindowEvent {
            event: WindowEvent::CloseRequested,
            ..
        } = event
        {
            *control_flow = ControlFlow::Exit;
        }
    });
}

#[cfg(windows)]
fn install_navigation_feedback(webview: &wry::WebView) -> Result<()> {
    use std::cell::Cell;
    use std::rc::Rc;
    use webview2_com::{NavigationCompletedEventHandler, NavigationStartingEventHandler};
    use webview2_com::Microsoft::Web::WebView2::Win32::{COREWEBVIEW2_WEB_ERROR_STATUS, COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED};
    use windows_core::BOOL;
    use wry::WebViewExtWindows;

    let latest = Rc::new(Cell::new(None::<u64>));
    let starting_latest = latest.clone();
    let view = unsafe { webview.controller().CoreWebView2()? };
    unsafe {
        view.add_NavigationStarting(&NavigationStartingEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                let mut id = 0;
                args.NavigationId(&mut id)?;
                starting_latest.set(Some(id));
                emit_navigation_event("navigation_started");
            }
            Ok(())
        })), &mut 0)?;
        view.add_NavigationCompleted(&NavigationCompletedEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                let mut id = 0;
                args.NavigationId(&mut id)?;
                if latest.get() != Some(id) { return Ok(()); }
                let mut success = BOOL::default();
                args.IsSuccess(&mut success)?;
                if success.as_bool() {
                    emit_navigation_event("navigation_succeeded");
                } else {
                    let mut status = COREWEBVIEW2_WEB_ERROR_STATUS::default();
                    args.WebErrorStatus(&mut status)?;
                    if status != COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED {
                        emit_navigation_event("navigation_failed");
                    }
                }
            }
            Ok(())
        })), &mut 0)?;
    }
    Ok(())
}

#[cfg(windows)]
fn emit_navigation_event(event: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{{\"event\":\"{event}\"}}").and_then(|_| out.flush());
}

/// Wire format for the private host channel. Keeping this wrapper separate
/// from BrowserCommand prevents accidentally placing protected input into the
/// file-polled control protocol.
#[derive(serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum EphemeralBrowserMessage {
    ProtectedTextBatch {
        batch_id: String,
        document_url: String,
        actions: Vec<EphemeralProtectedTextAction>,
        #[serde(default)]
        safe_actions: Vec<SafeBrowserAction>,
    },
}

#[derive(serde::Deserialize, serde::Serialize)]
struct EphemeralProtectedTextAction {
    target_id: String,
    element_type: String,
    label: String,
    value: String,
}

fn apply_ephemeral_browser_message(webview: &wry::WebView, message: EphemeralBrowserMessage, module_dir: &Path) -> Result<()> {
    match message {
        EphemeralBrowserMessage::ProtectedTextBatch { batch_id, document_url, actions, safe_actions } => {
            if batch_id.len() > 160 || actions.is_empty() || actions.len() + safe_actions.len() > 200 || actions.iter().any(|action| action.value.len() > 48_000 || !action.target_id.starts_with("actionable-")) {
                bail!("invalid protected browser input command");
            }
            let expected_targets = safe_actions.iter().map(|a| a.target_id.clone()).chain(actions.iter().map(|a| a.target_id.clone())).collect::<Vec<_>>();
            let receipt_dir = module_dir.to_path_buf();
            let receipt_batch = batch_id.clone();
            let url = serde_json::to_string(&document_url)?;
            let actions = serde_json::to_string(&actions)?;
            let safe_actions = serde_json::to_string(&safe_actions)?;
            webview.evaluate_script_with_callback(&format!(r#"
(() => {{
  const actions = {actions};
  const safeActions = {safe_actions};
  const outcomes = [];
  const reject = (item, outcome) => outcomes.push({{ target_id: String(item.target_id || ''), outcome }});
  if (String(location.href || '') !== {url}) {{
    [...safeActions, ...actions].forEach(item => reject(item, 'rejected_document_changed'));
  }} else {{
  const nodes = Array.from(document.querySelectorAll('input, textarea, select, button, a[href], [role="button"], [role="checkbox"], [role="combobox"]'));
    const radioGroups = new Set();
    for (const item of safeActions) {{
      const match = String(item.target_id || '').match(/^actionable-(\d+)$/);
      const node = match ? nodes[Number(match[1])] : null;
      if (!node || node.disabled) {{ reject(item, 'rejected_target_unavailable'); continue; }}
      const tag = String(node.tagName || '').toLowerCase();
      const type = String(node.getAttribute('type') || tag);
      const label = String(node.getAttribute('aria-label') || node.labels?.[0]?.innerText || node.innerText || node.getAttribute('name') || node.getAttribute('placeholder') || type).trim().slice(0, 240);
      if (type !== item.element_type || label !== item.label) {{ reject(item, 'rejected_target_changed'); continue; }}
      if (item.kind === 'set_checked' && tag === 'input' && (type === 'checkbox' || type === 'radio')) {{
        const checked = String(item.value || '') === 'true';
        const group = type === 'radio' && checked ? String(node.name || '') : '';
        if (group && radioGroups.has(group)) {{ reject(item, 'rejected_radio_group_conflict'); continue; }}
        if (group) radioGroups.add(group);
        node.checked = checked;
      }} else if (item.kind === 'select_option' && tag === 'select') {{
        const option = Array.from(node.options || []).find(opt => String(opt.text || '').trim() === String(item.value || ''));
        if (!option) {{ reject(item, 'rejected_option_changed'); continue; }}
        node.value = option.value;
      }} else {{ reject(item, 'rejected_not_low_risk'); continue; }}
      node.dispatchEvent(new Event('input', {{ bubbles: true }}));
      node.dispatchEvent(new Event('change', {{ bubbles: true }}));
      reject(item, 'applied');
    }}
    for (const item of actions) {{
      const match = String(item.target_id || '').match(/^actionable-(\d+)$/);
      const node = match ? nodes[Number(match[1])] : null;
      if (!node || node.disabled) {{ reject(item, 'rejected_target_unavailable'); continue; }}
      const tag = String(node.tagName || '').toLowerCase();
      const type = String(node.getAttribute('type') || tag);
      const label = String(node.getAttribute('aria-label') || node.labels?.[0]?.innerText || node.innerText || node.getAttribute('name') || node.getAttribute('placeholder') || type).trim().slice(0, 240);
      if (type !== item.element_type || label !== item.label || !(tag === 'input' || tag === 'textarea') || type.toLowerCase() === 'password') {{ reject(item, 'rejected_target_changed'); continue; }}
      const setter = tag === 'textarea' ? Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')?.set : Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set;
      if (!setter) {{ reject(item, 'rejected_not_text_input'); continue; }}
      setter.call(node, String(item.value || ''));
      node.dispatchEvent(new Event('input', {{ bubbles: true }}));
      node.dispatchEvent(new Event('change', {{ bubbles: true }}));
      reject(item, 'applied');
    }}
  }}
  const delayFixtureAck = location.hostname === '127.0.0.1' && location.pathname === '/browser_interaction_form.html' && document.documentElement.dataset.chattycogFixtureDelayAck === 'yes';
  if (delayFixtureAck) delete document.documentElement.dataset.chattycogFixtureDelayAck;
  return {{ outcomes, fixture_delay: delayFixtureAck }};
}})();
"#), move |result| persist_native_action_result(&receipt_dir, &receipt_batch, &expected_targets, &result, true)).context("apply protected browser text batch")
        }
    }
}

fn start_ephemeral_input_reader() -> Receiver<EphemeralBrowserMessage> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        let mut reader = BufReader::new(stdin.lock());
        loop {
            let mut line = String::new();
            let Ok(read) = reader.read_line(&mut line) else { break; };
            if read == 0 { break; }
            // Never echo parse failures: this channel may contain private data.
            if line.len() <= 64 * 1024
                && let Ok(message) = serde_json::from_str::<EphemeralBrowserMessage>(&line)
            {
                let _ = tx.send(message);
            }
        }
    });
    rx
}

#[derive(serde::Deserialize)]
struct BrowserCommand {
    id: String,
    action: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    offset: usize,
    #[serde(default)]
    limit: usize,
    #[serde(default)]
    safe_actions: Vec<SafeBrowserAction>,
}

#[derive(serde::Deserialize, serde::Serialize)]
struct SafeBrowserAction {
    target_id: String,
    element_type: String,
    label: String,
    kind: String,
    #[serde(default)]
    value: Option<String>,
}

fn read_browser_command(host_dir: &Path) -> Option<BrowserCommand> {
    let path = host_dir.join("browser_command.json");
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn apply_browser_command(webview: &wry::WebView, command: &BrowserCommand, module_dir: &Path) -> Result<()> {
    match command.action.as_str() {
        "navigate" => {
            if !(command.url.starts_with("https://") || command.url.starts_with("http://")) {
                bail!("browser navigation accepts only http(s) URLs");
            }
            // The native WebView2 load route can acknowledge while leaving an
            // already embedded child view unchanged. Navigation from the live
            // page context is reliable for both ordinary and loopback URLs.
            let url = serde_json::to_string(&command.url)?;
            webview
                .evaluate_script(&format!("window.location.assign({url});"))
                .context("navigate browser URL")
        }
        "back" => webview
            .evaluate_script("history.back()")
            .context("run browser back command"),
        "forward" => webview
            .evaluate_script("history.forward()")
            .context("run browser forward command"),
        "reload" => webview
            .evaluate_script("location.reload()")
            .context("run browser reload command"),
        "inspect" => {
            let offset = command.offset.min(10_000_000);
            let limit = command.limit.clamp(1, 60_000);
            webview.evaluate_script(&format!(r#"
(() => {{
  if (!window.ipc || typeof window.ipc.postMessage !== "function") return;
  const source = String((document.body && document.body.innerText) || "");
  const offset = {offset};
  const text = source.slice(offset, offset + {limit});
  window.ipc.postMessage(JSON.stringify({{
    kind: "browser.page_snapshot",
    payload: {{ url: String(location.href || ""), title: String(document.title || ""), text, offset,
      next_offset: Math.min(source.length, offset + text.length), total: source.length }}
  }}));
}})();
"#)).context("inspect current browser page")
        }
        "map_links" => webview.evaluate_script(r#"
(() => {
  if (!window.ipc || typeof window.ipc.postMessage !== "function") return;
  const links = Array.from(document.querySelectorAll("a[href]"))
    .map((node) => String(node.href || ""))
    .filter((href) => href.startsWith("http://") || href.startsWith("https://"))
    .slice(0, 300);
  window.ipc.postMessage(JSON.stringify({
    kind: "browser.site_map_snapshot",
    payload: { url: String(location.href || ""), title: String(document.title || ""), links }
  }));
})();
"#).context("inspect current page links"),
        "inspect_actions" => webview.evaluate_script(r#"
(() => {
  if (!window.ipc || typeof window.ipc.postMessage !== "function") return;
  const nodes = Array.from(document.querySelectorAll('input, textarea, select, button, a[href], [role="button"], [role="checkbox"], [role="combobox"]'));
  const actions = nodes.slice(0, 200).map((node, index) => {
    const tag = String(node.tagName || '').toLowerCase();
    const type = String(node.getAttribute('type') || tag);
    const label = String(node.getAttribute('aria-label') || node.labels?.[0]?.innerText || node.innerText || node.getAttribute('name') || node.getAttribute('placeholder') || type).trim().slice(0, 240);
    const fieldset = node.closest('fieldset');
    const form = node.closest('form');
    const section = String(fieldset?.querySelector('legend')?.innerText || form?.getAttribute('aria-label') || form?.getAttribute('name') || form?.getAttribute('id') || '').trim().slice(0, 160);
    const options = tag === 'select' ? Array.from(node.options || []).slice(0, 80).map((option) => String(option.text || '').trim().slice(0, 160)) : [];
    const consequential = /submit|publish|purchase|buy|pay|delete|remove|send|upload|agree|accept|sign/i.test(`${type} ${label}`);
    return { target_id: `actionable-${index}`, element_type: type, label, section, options, disabled: !!node.disabled, consequential,
      has_value: (tag === 'input' || tag === 'textarea' || tag === 'select') ? String(node.value || '').length > 0 : false,
      required: !!node.required || String(node.getAttribute('aria-required') || '').toLowerCase() === 'true',
      checked: (tag === 'input' && (type === 'checkbox' || type === 'radio')) ? !!node.checked : null };
  });
  window.ipc.postMessage(JSON.stringify({ kind: 'browser.actionable_snapshot', payload: { url: String(location.href || ''), actions } }));
})();
"#).context("inspect current page actions"),
        "execute_safe_actions" => {
            let expected_targets = command.safe_actions.iter().map(|a| a.target_id.clone()).collect::<Vec<_>>();
            let receipt_dir = module_dir.to_path_buf();
            let receipt_batch = command.id.clone();
            let url = serde_json::to_string(&command.url)?;
            let actions = serde_json::to_string(&command.safe_actions)?;
            webview.evaluate_script_with_callback(&format!(r#"
(() => {{
  const actions = {actions};
  const outcomes = [];
  const selectedRadioGroups = new Set();
  const reject = (item, outcome) => outcomes.push({{ target_id: String(item.target_id || ''), outcome }});
  if (String(location.href || '') !== {url}) {{
    actions.forEach(item => reject(item, 'rejected_document_changed'));
  }} else {{
    const nodes = Array.from(document.querySelectorAll('input, textarea, select, button, a[href], [role="button"], [role="checkbox"], [role="combobox"]'));
    for (const item of actions) {{
      const match = String(item.target_id || '').match(/^actionable-(\d+)$/);
      const node = match ? nodes[Number(match[1])] : null;
      if (!node || node.disabled) {{ reject(item, 'rejected_target_unavailable'); continue; }}
      const tag = String(node.tagName || '').toLowerCase();
      const type = String(node.getAttribute('type') || tag);
      const label = String(node.getAttribute('aria-label') || node.labels?.[0]?.innerText || node.innerText || node.getAttribute('name') || node.getAttribute('placeholder') || type).trim().slice(0, 240);
      if (type !== item.element_type || label !== item.label) {{ reject(item, 'rejected_target_changed'); continue; }}
      if (item.kind === 'set_checked' && tag === 'input' && (type === 'checkbox' || type === 'radio')) {{
        const checked = String(item.value || '') === 'true';
        const radioGroup = type === 'radio' && checked ? String(node.name || '') : '';
        if (radioGroup && selectedRadioGroups.has(radioGroup)) {{
          reject(item, 'rejected_radio_group_conflict');
          continue;
        }}
        if (radioGroup) selectedRadioGroups.add(radioGroup);
        node.checked = checked;
        node.dispatchEvent(new Event('input', {{ bubbles: true }}));
        node.dispatchEvent(new Event('change', {{ bubbles: true }}));
        reject(item, 'applied');
      }} else if (item.kind === 'select_option' && tag === 'select') {{
        const option = Array.from(node.options || []).find(opt => String(opt.text || '').trim() === String(item.value || ''));
        if (!option) {{ reject(item, 'rejected_option_changed'); continue; }}
        node.value = option.value;
        node.dispatchEvent(new Event('input', {{ bubbles: true }}));
        node.dispatchEvent(new Event('change', {{ bubbles: true }}));
        reject(item, 'applied');
      }} else {{ reject(item, 'rejected_not_low_risk'); }}
    }}
  }}
  return {{ outcomes }};
}})();
"#), move |result| persist_native_action_result(&receipt_dir, &receipt_batch, &expected_targets, &result, false)).context("apply selected low-risk browser actions")
        }
        other => bail!("unknown browser command: {other}"),
    }
}

fn webview_data_directory(module_dir: Option<&Path>) -> Result<PathBuf> {
    let base = module_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(std::env::temp_dir);
    let path = base.join("bridge").join("webview-data");
    std::fs::create_dir_all(&path)
        .with_context(|| format!("create WebView2 data directory {}", path.display()))?;
    Ok(path)
}

fn module_dir_from_args() -> Option<PathBuf> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--module-dir" {
            return args.next().map(PathBuf::from);
        }
    }
    None
}

struct Args {
    title: String,
    url: String,
    module_dir: Option<std::path::PathBuf>,
    parent_pid: Option<u32>,
}

enum HostedContent {
    DirectUrl(String),
    ModuleFiles {
        root_dir: PathBuf,
        entry_path: String,
    },
}

fn parse_args() -> Result<Args> {
    let mut title = None;
    let mut url = None;
    let mut module_dir = None;
    let mut parent_pid = None;

    let mut iter = std::env::args().skip(1);
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--title" => {
                title = iter.next();
            }
            "--url" => {
                url = iter.next();
            }
            "--module-dir" => {
                module_dir = iter.next().map(std::path::PathBuf::from);
            }
            "--parent-pid" => {
                parent_pid = iter.next().and_then(|value| value.parse::<u32>().ok()).filter(|pid| *pid != 0);
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            _ => {}
        }
    }

    let title = title
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "ChattyCog Webview".to_string());
    let url = url
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| anyhow::anyhow!("missing required --url"))?;

    if !(url.starts_with("http://") || url.starts_with("https://") || url.starts_with("file://")) {
        bail!("--url must start with http://, https://, or file://");
    }

    Ok(Args {
        title,
        url,
        module_dir,
        parent_pid,
    })
}

#[cfg(windows)]
fn parent_process_has_exited(pid: u32) -> bool {
    use windows_sys::Win32::{Foundation::{CloseHandle, WAIT_OBJECT_0}, System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject}};

    // SYNCHRONIZE lets us observe process termination without asking for
    // inspection or mutation rights. Failure to open means the parent is no
    // longer a viable owner, so the child must not remain detached.
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        return true;
    }
    let exited = unsafe { WaitForSingleObject(handle, 0) } == WAIT_OBJECT_0;
    unsafe { CloseHandle(handle) };
    exited
}

#[cfg(not(windows))]
fn parent_process_has_exited(_pid: u32) -> bool {
    false
}

fn print_help() {
    eprintln!(
        "chattycog_webview_host --title <window title> --url <http(s)://...|file://...> [--module-dir <path>]"
    );
}

fn resolve_hosted_content(args: &Args) -> Result<HostedContent> {
    if !args.url.starts_with("file://") {
        return Ok(HostedContent::DirectUrl(args.url.clone()));
    }

    let parsed = url::Url::parse(&args.url).context("parse file URL")?;
    let file_path = parsed
        .to_file_path()
        .map_err(|_| anyhow::anyhow!("file URL could not be converted to a local path"))?;
    let file_path = file_path;
    let root_dir = if let Some(module_dir) = args.module_dir.as_ref() {
        module_dir.to_path_buf()
    } else {
        file_path
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| anyhow::anyhow!("file URL has no parent directory"))?
    };

    let root_dir = root_dir
        .canonicalize()
        .with_context(|| format!("canonicalize {}", root_dir.display()))?;
    let file_path = file_path
        .canonicalize()
        .with_context(|| format!("canonicalize {}", file_path.display()))?;

    let rel = file_path
        .strip_prefix(&root_dir)
        .map_err(|_| anyhow::anyhow!("file URL target is outside the hosted module directory"))?;
    let entry_path = rel
        .iter()
        .map(|component| component.to_string_lossy().replace('\\', "/"))
        .collect::<Vec<_>>()
        .join("/");

    if entry_path.trim().is_empty() {
        bail!("file URL target resolved to an empty module-relative path");
    }

    Ok(HostedContent::ModuleFiles {
        root_dir,
        entry_path,
    })
}

fn build_init_script(module_dir: Option<&std::path::Path>) -> String {
    let module_dir_js = serde_json::to_string(&module_dir.map(|path| path.display().to_string()))
        .unwrap_or_else(|_| "null".to_string());
    let bridge_enabled = if module_dir.is_some() {
        "true"
    } else {
        "false"
    };
    let browser_page_reporting = module_dir
        .is_some_and(|dir| dir.join(".chattycog-browser").is_file());
    let browser_page_reporting = if browser_page_reporting { "true" } else { "false" };
    format!(
        r#"
(function() {{
  const bridge = {{
    available: {bridge_enabled},
    hosted: true,
    moduleDir: {module_dir_js},
    updateStatus(payload) {{
      if (!window.ipc || typeof window.ipc.postMessage !== "function") return false;
      try {{
        window.ipc.postMessage(JSON.stringify({{ kind: "bridge.update_status", payload: payload || {{}} }}));
        return true;
      }} catch (err) {{
        console.warn("chattyCogBridge.updateStatus failed", err);
        return false;
      }}
    }},
    clearStatus() {{
      if (!window.ipc || typeof window.ipc.postMessage !== "function") return false;
      try {{
        window.ipc.postMessage(JSON.stringify({{ kind: "bridge.clear_status" }}));
        return true;
      }} catch (err) {{
        console.warn("chattyCogBridge.clearStatus failed", err);
        return false;
      }}
    }},
    updateSharedState(payload) {{
      if (!window.ipc || typeof window.ipc.postMessage !== "function") return false;
      try {{
        window.ipc.postMessage(JSON.stringify({{ kind: "bridge.update_shared_state", payload: payload || {{}} }}));
        return true;
      }} catch (err) {{
        console.warn("chattyCogBridge.updateSharedState failed", err);
        return false;
      }}
    }},
    clearSharedState() {{
      if (!window.ipc || typeof window.ipc.postMessage !== "function") return false;
      try {{
        window.ipc.postMessage(JSON.stringify({{ kind: "bridge.clear_shared_state" }}));
        return true;
      }} catch (err) {{
        console.warn("chattyCogBridge.clearSharedState failed", err);
        return false;
      }}
    }},
    async readIncomingSharedState() {{
      if (!bridge.available) return null;
      try {{
        const response = await fetch("/__chattycog_bridge__/incoming_shared_state.json?ts=" + Date.now(), {{ cache: "no-store" }});
        if (!response.ok) return null;
        return await response.json();
      }} catch (err) {{
        console.warn("chattyCogBridge.readIncomingSharedState failed", err);
        return null;
      }}
    }},
    async readSharedRoomState() {{
      if (!bridge.available) return null;
      try {{
        const response = await fetch("/__chattycog_bridge__/shared_room_state.json?ts=" + Date.now(), {{ cache: "no-store" }});
        if (!response.ok) return null;
        return await response.json();
      }} catch (err) {{
        console.warn("chattyCogBridge.readSharedRoomState failed", err);
        return null;
      }}
    }},
    async readSharedRoomEvents() {{
      if (!bridge.available) return null;
      try {{
        const response = await fetch("/__chattycog_bridge__/shared_room_events.json?ts=" + Date.now(), {{ cache: "no-store" }});
        if (!response.ok) return null;
        return await response.json();
      }} catch (err) {{
        console.warn("chattyCogBridge.readSharedRoomEvents failed", err);
        return null;
      }}
    }},
    emitRoomEvent(payload) {{
      if (!window.ipc || typeof window.ipc.postMessage !== "function") return false;
      try {{
        window.ipc.postMessage(JSON.stringify({{ kind: "bridge.emit_room_event", payload: payload || {{}} }}));
        return true;
      }} catch (err) {{
        console.warn("chattyCogBridge.emitRoomEvent failed", err);
        return false;
      }}
    }},
    async readIncomingAssets(laneId) {{
      if (!bridge.available || !laneId) return [];
      try {{
        const response = await fetch("/__chattycog_bridge__/incoming_assets.json?lane=" + encodeURIComponent(laneId) + "&ts=" + Date.now(), {{ cache: "no-store" }});
        if (!response.ok) return [];
        const payload = await response.json();
        return Array.isArray(payload) ? payload : [];
      }} catch (err) {{
        console.warn("chattyCogBridge.readIncomingAssets failed", err);
        return [];
      }}
    }},
    incomingAssetUrl(laneId, payloadFileName) {{
      if (!bridge.available || !laneId || !payloadFileName) return "";
      return "/__chattycog_bridge__/incoming_assets/" + encodeURIComponent(laneId) + "/" + encodeURIComponent(payloadFileName);
    }},
    consumeIncomingAsset(laneId, assetId) {{
      if (!window.ipc || typeof window.ipc.postMessage !== "function" || !laneId || !assetId) return false;
      try {{
        window.ipc.postMessage(JSON.stringify({{
          kind: "bridge.consume_incoming_asset",
          payload: {{ lane_id: laneId, asset_id: assetId }}
        }}));
        return true;
      }} catch (err) {{
        console.warn("chattyCogBridge.consumeIncomingAsset failed", err);
        return false;
      }}
    }}
  }};
  window.chattyCogBridge = Object.assign({{}}, window.chattyCogBridge || {{}}, bridge);
  if ({browser_page_reporting}) {{
    const reportBrowserPage = () => {{
      if (!window.ipc || typeof window.ipc.postMessage !== "function") return;
      try {{
        window.ipc.postMessage(JSON.stringify({{
          kind: "browser.page_state",
          payload: {{ url: String(location.href || ""), title: String(document.title || "") }}
        }}));
      }} catch (_) {{}}
    }};
    window.addEventListener("DOMContentLoaded", reportBrowserPage);
    window.addEventListener("popstate", reportBrowserPage);
    setTimeout(reportBrowserPage, 0);
  }}
}})();
"#
    )
}

#[derive(serde::Deserialize)]
struct IpcEnvelope {
    kind: String,
    #[serde(default)]
    payload: serde_json::Value,
}

#[derive(serde::Deserialize)]
struct ConsumeIncomingAssetPayload {
    lane_id: String,
    asset_id: String,
}

fn handle_ipc_message(module_dir: &std::path::Path, msg: String) -> Result<()> {
    if module_dir.join("protected_input_guard").exists() {
        // A page may echo protected data through any page-derived bridge
        // message; withhold it before it can reach a file or diagnostics.
        return Ok(());
    }
    let envelope: IpcEnvelope = serde_json::from_str(&msg).context("parse IPC envelope")?;
    match envelope.kind.as_str() {
        "browser.page_state" => write_browser_page_state(module_dir, envelope.payload),
        "browser.page_snapshot" => write_browser_page_snapshot(module_dir, envelope.payload),
        "browser.site_map_snapshot" => write_browser_site_map_snapshot(module_dir, envelope.payload),
        "browser.actionable_snapshot" => write_browser_actionable_snapshot(module_dir, envelope.payload),
        // Web pages can call the bridge directly; only the native script
        // completion callback may produce an interaction receipt.
        "browser.safe_execution_result" | "browser.protected_execution_result" => Ok(()),
        "bridge.update_status" => {
            let mut status: ModuleBridgeStatus =
                serde_json::from_value(envelope.payload).context("parse bridge status payload")?;
            status.normalize();
            write_bridge_status(module_dir, &status)
        }
        "bridge.clear_status" => clear_bridge_status(module_dir),
        "bridge.update_shared_state" => {
            let mut state: ModuleBridgeSharedState = serde_json::from_value(envelope.payload)
                .context("parse bridge shared-state payload")?;
            state.normalize();
            write_bridge_shared_state(module_dir, &state)
        }
        "bridge.clear_shared_state" => clear_bridge_shared_state(module_dir),
        "bridge.emit_room_event" => {
            let mut event: ModuleBridgeOutgoingRoomEvent = serde_json::from_value(envelope.payload)
                .context("parse bridge room-event payload")?;
            event.normalize();
            append_bridge_outgoing_room_event(module_dir, &event)
        }
        "bridge.consume_incoming_asset" => {
            let payload: ConsumeIncomingAssetPayload = serde_json::from_value(envelope.payload)
                .context("parse consume incoming-asset payload")?;
            remove_bridge_incoming_asset(module_dir, &payload.lane_id, &payload.asset_id)
                .map(|_| ())
        }
        other => bail!("unknown IPC kind: {other}"),
    }
}

// The transport is host-owned, but script output is still page-derived. Only
// accept one known outcome per expected target, and never retain other fields.
fn validated_native_outcomes(result: &str, expected: &[String]) -> Option<(Vec<serde_json::Value>, bool)> {
    if result.len() > 64 * 1024 || expected.is_empty() || expected.len() > 200 { return None; }
    let value: serde_json::Value = serde_json::from_str(result).ok()?;
    let entries = value.get("outcomes")?.as_array()?;
    if entries.len() != expected.len() { return None; }
    let mut remaining = expected.iter().collect::<std::collections::HashSet<_>>();
    if remaining.len() != expected.len() { return None; }
    let mut outcomes = Vec::with_capacity(entries.len());
    for entry in entries {
        let target = entry.get("target_id")?.as_str()?;
        if !target.strip_prefix("actionable-").is_some_and(|suffix| !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit())) || !remaining.remove(&target.to_string()) { return None; }
        let outcome = entry.get("outcome")?.as_str()?;
        if !matches!(outcome, "applied" | "rejected_document_changed" | "rejected_target_unavailable" | "rejected_target_changed" | "rejected_not_text_input" | "rejected_radio_group_conflict" | "rejected_option_changed" | "rejected_not_low_risk") { return None; }
        outcomes.push(serde_json::json!({"target_id": target, "outcome": outcome}));
    }
    Some((outcomes, value.get("fixture_delay").and_then(serde_json::Value::as_bool).unwrap_or(false)))
}

fn persist_native_action_result(dir: &Path, batch: &str, expected: &[String], result: &str, protected: bool) {
    let Some((outcomes, delay)) = validated_native_outcomes(result, expected) else { return; };
    let payload = serde_json::json!({"batch_id": batch, "outcomes": outcomes});
    let dir = dir.to_path_buf();
    let persist = move || {
        let _ = if protected { write_browser_protected_execution_result(&dir, payload) } else { write_browser_safe_execution_result(&dir, payload) };
    };
    if protected && delay {
        std::thread::spawn(move || { std::thread::sleep(Duration::from_secs(30)); persist(); });
    } else {
        persist();
    }
}

fn write_browser_safe_execution_result(module_dir: &Path, payload: serde_json::Value) -> Result<()> {
    if !module_dir.join(".chattycog-browser").is_file() { bail!("browser action receipt is unavailable for this hosted surface"); }
    let outcomes = payload.get("outcomes").and_then(serde_json::Value::as_array).cloned().unwrap_or_default().into_iter().take(200).map(|item| serde_json::json!({
        "target_id": item.get("target_id").and_then(serde_json::Value::as_str).unwrap_or_default().chars().take(120).collect::<String>(),
        "outcome": item.get("outcome").and_then(serde_json::Value::as_str).unwrap_or("rejected").chars().take(80).collect::<String>(),
    })).collect::<Vec<_>>();
    let batch_id = payload.get("batch_id").and_then(serde_json::Value::as_str).unwrap_or_default().chars().take(160).collect::<String>();
    std::fs::write(module_dir.join("browser_safe_execution_result.json"), serde_json::to_vec(&serde_json::json!({"batch_id": batch_id, "outcomes": outcomes}))?).context("write browser safe action receipt")
}

fn write_browser_protected_execution_result(module_dir: &Path, payload: serde_json::Value) -> Result<()> {
    if !module_dir.join(".chattycog-browser").is_file() { bail!("browser protected receipt is unavailable for this hosted surface"); }
    let batch = payload.get("batch_id").and_then(serde_json::Value::as_str).unwrap_or_default();
    if !batch.strip_suffix("-protected-inputs").is_some_and(|prefix| !prefix.is_empty() && prefix.bytes().all(|byte| byte.is_ascii_digit())) { return Ok(()); }
    let outcomes = payload.get("outcomes").and_then(serde_json::Value::as_array).cloned().unwrap_or_default().into_iter().take(200).map(|item| serde_json::json!({
        "target_id": item.get("target_id").and_then(serde_json::Value::as_str).filter(|target| target.strip_prefix("actionable-").is_some_and(|suffix| !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit()))).unwrap_or("invalid"),
        "outcome": item.get("outcome").and_then(serde_json::Value::as_str).filter(|outcome| matches!(*outcome, "applied" | "rejected_document_changed" | "rejected_target_unavailable" | "rejected_target_changed" | "rejected_not_text_input" | "rejected_radio_group_conflict" | "rejected_option_changed" | "rejected_not_low_risk")).unwrap_or("rejected"),
    })).collect::<Vec<_>>();
    let batch_id = payload.get("batch_id").and_then(serde_json::Value::as_str).unwrap_or_default().chars().take(160).collect::<String>();
    std::fs::write(module_dir.join("browser_protected_execution_result.json"), serde_json::to_vec(&serde_json::json!({"batch_id": batch_id, "outcomes": outcomes}))?).context("write browser protected-input receipt")
}

#[cfg(test)]
mod interaction_receipt_tests {
    use super::*;

    #[test]
    fn page_bridge_cannot_create_receipts_even_with_a_matching_batch() {
        let dir = std::env::temp_dir().join(format!("chattycog-receipt-spoof-{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".chattycog-browser"), b"fixture").unwrap();
        for kind in ["browser.safe_execution_result", "browser.protected_execution_result"] {
            let msg = serde_json::json!({"kind":kind,"payload":{"batch_id":"123-protected-inputs","outcomes":[{"target_id":"actionable-1","outcome":"applied"}]}}).to_string();
            handle_ipc_message(&dir, msg).unwrap();
        }
        std::fs::write(dir.join("protected_input_guard"), b"guard").unwrap();
        handle_ipc_message(&dir, "sensitive invalid json".to_string()).unwrap();
        assert!(!dir.join("browser_safe_execution_result.json").exists());
        assert!(!dir.join("browser_protected_execution_result.json").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn native_result_requires_exact_targets_and_discards_extra_material() {
        let expected = vec!["actionable-1".to_string(), "actionable-2".to_string()];
        let good = r#"{"outcomes":[{"target_id":"actionable-1","outcome":"applied","value":"private"},{"target_id":"actionable-2","outcome":"rejected_target_changed"}],"extra":"private"}"#;
        let (outcomes, _) = validated_native_outcomes(good, &expected).unwrap();
        assert!(!serde_json::to_string(&outcomes).unwrap().contains("private"));
        for bad in [
            r#"{"outcomes":[{"target_id":"actionable-1","outcome":"applied"}]}"#,
            r#"{"outcomes":[{"target_id":"actionable-1","outcome":"applied"},{"target_id":"actionable-1","outcome":"applied"}]}"#,
            r#"{"outcomes":[{"target_id":"actionable-1","outcome":"private"},{"target_id":"actionable-2","outcome":"applied"}]}"#,
        ] { assert!(validated_native_outcomes(bad, &expected).is_none()); }
    }
}

/// Blocked destinations may contain private data. Send them only through the
/// browser child's temporary stdout pipe, never the file-backed bridge.
fn write_browser_policy_event(module_dir: Option<&Path>, event: &str, url: &str) {
    let Some(module_dir) = module_dir.filter(|dir| dir.join(".chattycog-browser").is_file()) else { return; };
    // A destination can echo private input. Withhold it even from the
    // temporary policy-event channel once this tab is protected.
    let url = if module_dir.join("protected_input_guard").exists() { "" } else { url };
    let payload = serde_json::json!({ "event": event, "url": url.chars().take(4_096).collect::<String>(), "truncated": url.chars().count() > 4_096 });
    if let Ok(bytes) = serde_json::to_vec(&payload) {
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(&bytes).and_then(|_| out.write_all(b"\n")).and_then(|_| out.flush());
    }
}

fn write_browser_site_map_snapshot(module_dir: &Path, payload: serde_json::Value) -> Result<()> {
    if !module_dir.join(".chattycog-browser").is_file() { bail!("browser mapping is unavailable for this hosted surface"); }
    let url = payload.get("url").and_then(serde_json::Value::as_str).unwrap_or_default().trim().to_string();
    if !(url.starts_with("https://") || url.starts_with("http://")) { bail!("browser map URL must be http(s)"); }
    let title = payload.get("title").and_then(serde_json::Value::as_str).unwrap_or_default().chars().take(240).collect::<String>();
    let links = payload.get("links").and_then(serde_json::Value::as_array).into_iter().flatten().filter_map(serde_json::Value::as_str).filter(|href| href.starts_with("https://") || href.starts_with("http://")).take(300).map(|href| href.chars().take(2_000).collect::<String>()).collect::<Vec<_>>();
    std::fs::write(module_dir.join("browser_site_map_snapshot.json"), serde_json::to_vec(&serde_json::json!({"url": url, "title": title, "links": links}))?).context("write browser site-map snapshot")
}

fn write_browser_actionable_snapshot(module_dir: &Path, payload: serde_json::Value) -> Result<()> {
    if !module_dir.join(".chattycog-browser").is_file() { bail!("browser actionable inspection is unavailable for this hosted surface"); }
    let url = payload.get("url").and_then(serde_json::Value::as_str).unwrap_or_default().trim();
    if !(url.starts_with("https://") || url.starts_with("http://")) { bail!("browser actionable snapshot URL must be http(s)"); }
    let actions = payload.get("actions").and_then(serde_json::Value::as_array).cloned().unwrap_or_default().into_iter().take(200).map(|item| serde_json::json!({
        "target_id": item.get("target_id").and_then(serde_json::Value::as_str).unwrap_or_default().chars().take(120).collect::<String>(),
        "element_type": item.get("element_type").and_then(serde_json::Value::as_str).unwrap_or_default().chars().take(80).collect::<String>(),
        "label": item.get("label").and_then(serde_json::Value::as_str).unwrap_or_default().chars().take(240).collect::<String>(),
        "section": item.get("section").and_then(serde_json::Value::as_str).unwrap_or_default().chars().take(160).collect::<String>(),
        "options": item.get("options").and_then(serde_json::Value::as_array).cloned().unwrap_or_default(),
        "disabled": item.get("disabled").and_then(serde_json::Value::as_bool).unwrap_or(false),
        "consequential": item.get("consequential").and_then(serde_json::Value::as_bool).unwrap_or(false),
        "has_value": item.get("has_value").and_then(serde_json::Value::as_bool).unwrap_or(false),
        "checked": item.get("checked").and_then(serde_json::Value::as_bool),
        "required": item.get("required").and_then(serde_json::Value::as_bool).unwrap_or(false),
    })).collect::<Vec<_>>();
    std::fs::write(module_dir.join("browser_actionable_snapshot.json"), serde_json::to_vec(&serde_json::json!({"url":url,"actions":actions}))?).context("write browser actionable snapshot")
}

fn write_browser_page_snapshot(module_dir: &Path, payload: serde_json::Value) -> Result<()> {
    if !module_dir.join(".chattycog-browser").is_file() {
        bail!("browser page snapshots are unavailable for this hosted surface");
    }
    let url = payload
        .get("url")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .trim();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        bail!("browser snapshot URL must be http(s)");
    }
    let title = payload
        .get("title")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .trim()
        .chars()
        .take(240)
        .collect::<String>();
    let text = payload
        .get("text")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .chars()
        .take(60_000)
        .collect::<String>();
    let offset = payload.get("offset").and_then(serde_json::Value::as_u64).unwrap_or(0);
    let next_offset = payload.get("next_offset").and_then(serde_json::Value::as_u64).unwrap_or(offset);
    let total = payload.get("total").and_then(serde_json::Value::as_u64).unwrap_or(0);
    let snapshot = serde_json::json!({ "url": url, "title": title, "text": text, "offset": offset, "next_offset": next_offset, "total": total });
    std::fs::write(
        module_dir.join("browser_page_snapshot.json"),
        serde_json::to_vec(&snapshot).context("serialize browser page snapshot")?,
    )
    .context("write browser page snapshot")
}

fn write_browser_page_state(module_dir: &Path, payload: serde_json::Value) -> Result<()> {
    if !module_dir.join(".chattycog-browser").is_file() {
        bail!("browser page-state reporting is unavailable for this hosted surface");
    }
    let url = payload
        .get("url")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .trim();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        bail!("browser page-state URL must be http(s)");
    }
    let title = payload
        .get("title")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .trim()
        .chars()
        .take(240)
        .collect::<String>();
    let state = serde_json::json!({ "url": url, "title": title });
    std::fs::write(
        module_dir.join("browser_page_state.json"),
        serde_json::to_vec(&state).context("serialize browser page state")?,
    )
    .context("write browser page state")
}

fn serve_module_request(
    root_dir: &Path,
    entry_path: &str,
    request: Request<Vec<u8>>,
) -> Response<Cow<'static, [u8]>> {
    match try_serve_module_request(root_dir, entry_path, request) {
        Ok(response) => response.map(Cow::Owned),
        Err(err) => Response::builder()
            .status(500)
            .header(CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Cow::Owned(err.to_string().into_bytes()))
            .unwrap(),
    }
}

fn try_serve_module_request(
    root_dir: &Path,
    entry_path: &str,
    request: Request<Vec<u8>>,
) -> Result<Response<Vec<u8>>> {
    let request_path = normalize_request_path(request.uri().path(), entry_path);
    if request_path == PathBuf::from("__chattycog_bridge__/incoming_shared_state.json") {
        let incoming = read_bridge_incoming_shared_state(root_dir)?;
        let body = serde_json::to_vec(&incoming).context("serialize incoming shared state")?;
        return Ok(Response::builder()
            .status(200)
            .header(CONTENT_TYPE, "application/json; charset=utf-8")
            .body(body)?);
    }
    if request_path == PathBuf::from("__chattycog_bridge__/shared_room_state.json") {
        let room_state: Option<ModuleBridgeSharedRoomState> =
            read_bridge_shared_room_state(root_dir)?;
        let body = serde_json::to_vec(&room_state).context("serialize shared room state")?;
        return Ok(Response::builder()
            .status(200)
            .header(CONTENT_TYPE, "application/json; charset=utf-8")
            .body(body)?);
    }
    if request_path == PathBuf::from("__chattycog_bridge__/shared_room_events.json") {
        let room_events: Option<ModuleBridgeSharedRoomEvents> =
            read_bridge_shared_room_events(root_dir)?;
        let body = serde_json::to_vec(&room_events).context("serialize shared room events")?;
        return Ok(Response::builder()
            .status(200)
            .header(CONTENT_TYPE, "application/json; charset=utf-8")
            .body(body)?);
    }
    if request_path == PathBuf::from("__chattycog_bridge__/incoming_assets.json") {
        let lane_id = request
            .uri()
            .query()
            .and_then(parse_lane_query)
            .unwrap_or_default();
        let assets = if lane_id.is_empty() {
            Vec::new()
        } else {
            read_bridge_incoming_assets(root_dir, Some(&lane_id))?
        };
        let body = serde_json::to_vec(&assets).context("serialize incoming assets")?;
        return Ok(Response::builder()
            .status(200)
            .header(CONTENT_TYPE, "application/json; charset=utf-8")
            .body(body)?);
    }
    if request_path
        .iter()
        .map(|segment| segment.to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .starts_with(&[
            "__chattycog_bridge__".to_string(),
            "incoming_assets".to_string(),
        ])
    {
        let parts = request_path
            .iter()
            .map(|segment| segment.to_string_lossy().to_string())
            .collect::<Vec<_>>();
        if parts.len() >= 4 {
            let lane_id = &parts[2];
            let payload_file_name = &parts[3];
            let assets = read_bridge_incoming_assets(root_dir, Some(lane_id))?;
            if let Some(asset) = assets
                .into_iter()
                .find(|asset| asset.payload_file_name == *payload_file_name)
            {
                let payload_path =
                    chattycog_gui::module_bridge::bridge_incoming_asset_lane_dir(root_dir, lane_id)
                        .join(payload_file_name);
                if payload_path.is_file() {
                    let body = std::fs::read(&payload_path)
                        .with_context(|| format!("read {}", payload_path.display()))?;
                    return Ok(Response::builder()
                        .status(200)
                        .header(
                            CONTENT_TYPE,
                            if asset.content_type.trim().is_empty() {
                                mime_for_path(&payload_path)
                            } else {
                                &asset.content_type
                            },
                        )
                        .body(body)?);
                }
            }
        }
        return Ok(Response::builder()
            .status(404)
            .header(CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(b"Not Found".to_vec())?);
    }
    let candidate = root_dir.join(&request_path);
    let root = root_dir
        .canonicalize()
        .with_context(|| format!("canonicalize {}", root_dir.display()))?;
    let resolved = candidate
        .canonicalize()
        .with_context(|| format!("canonicalize {}", candidate.display()))?;
    if !resolved.starts_with(&root) {
        return Ok(Response::builder()
            .status(403)
            .header(CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(b"Forbidden".to_vec())?);
    }
    if !resolved.is_file() {
        return Ok(Response::builder()
            .status(404)
            .header(CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(b"Not Found".to_vec())?);
    }

    let bytes = std::fs::read(&resolved).with_context(|| format!("read {}", resolved.display()))?;
    let mime = mime_for_path(&resolved);
    Ok(Response::builder()
        .status(200)
        .header(CONTENT_TYPE, mime)
        .body(bytes)?)
}

fn parse_lane_query(query: &str) -> Option<String> {
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=')?;
        if key == "lane" {
            return Some(percent_decode(value));
        }
    }
    None
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                if let Ok(hex) = std::str::from_utf8(&bytes[index + 1..index + 3]) {
                    if let Ok(decoded) = u8::from_str_radix(hex, 16) {
                        out.push(decoded);
                        index += 3;
                        continue;
                    }
                }
                out.push(bytes[index]);
                index += 1;
            }
            other => {
                out.push(other);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn normalize_request_path(request_path: &str, entry_path: &str) -> PathBuf {
    let mut raw = request_path.trim().trim_start_matches('/');
    if raw.is_empty() {
        raw = entry_path.trim_start_matches('/');
    }

    let mut out = PathBuf::new();
    for component in Path::new(raw).components() {
        match component {
            std::path::Component::Normal(part) => out.push(part),
            _ => {}
        }
    }
    out
}

fn mime_for_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "txt" | "log" | "md" => "text/plain; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}
