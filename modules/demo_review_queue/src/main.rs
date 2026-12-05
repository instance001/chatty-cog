use std::{collections::HashSet, env, fs, net::SocketAddr, sync::Arc, time::{SystemTime, UNIX_EPOCH}};

use axum::{extract::State, http::StatusCode, response::Html, routing::{get, post}, Json, Router};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;
use uuid::Uuid;

#[derive(Clone)]
struct AppState { root: Arc<std::path::PathBuf>, queue: Arc<RwLock<Queue>> }

#[derive(Clone, Default, Deserialize, Serialize)]
struct Queue { revision: u64, dirty: bool, jobs: Vec<QueueJob> }

#[derive(Clone, Deserialize, Serialize)]
struct QueueJob { staged_job_id: String, title: String, notes: Option<String> }

#[derive(Deserialize)]
struct StageRequest {
    request_version: String, module_id: String, operation_id: String, snapshot: serde_json::Value,
    approval: Approval, #[serde(default)] expected_module_revision: Option<u64>,
    #[serde(default)] confirm_replace_dirty_queue: bool,
}
#[derive(Deserialize)]
struct Approval { record_version: String, approval_id: String, state: String, snapshot_id: String, snapshot_sha256: String }
#[derive(Deserialize)]
struct Snapshot { record_version: String, snapshot_id: String, module_id: String, contract_version: String, contract_sha256: String, operation_id: String, source_refs: Vec<Source>, jobs: Vec<SnapshotJob>, snapshot_sha256: String }
#[derive(Deserialize)]
struct Source { source_ref_id: String }
#[derive(Deserialize)]
struct SnapshotJob { item_id: String, source_ref_id: String, payload: serde_json::Value }
#[derive(Deserialize)]
struct ReviewPayload { title: String, #[serde(default)] notes: Option<String> }
#[derive(Debug, Serialize)]
struct StageReceipt { staged_job_ids: Vec<String>, revision: u64 }

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Cog supplies the installed-module directory when it hosts us. Retain a
    // current-directory fallback so the module remains independently usable.
    // Module-owned queue state and the live endpoint record must share this
    // same root; a launcher working directory is not authoritative.
    let root = Arc::new(module_root()?);
    fs::create_dir_all(root.join("bridge"))?;
    let state = AppState { root: root.clone(), queue: Arc::new(RwLock::new(load_queue(&root)?)) };
    let app = Router::new()
        .route("/", get(index))
        .route("/api/module-state", get(module_state))
        .route("/api/module-operations/stage", post(stage))
        .route("/api/manual-edit", post(manual_edit))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    write_runtime_endpoint(&root, address)?;
    println!("Review Queue is running at http://{address}");
    axum::serve(listener, app).await?;
    Ok(())
}

fn module_root() -> std::io::Result<std::path::PathBuf> {
    match env::var_os("CHATTYCOG_MODULE_DIR") {
        Some(path) if !path.is_empty() => Ok(std::path::PathBuf::from(path)),
        _ => env::current_dir(),
    }
}

fn write_runtime_endpoint(root: &std::path::Path, address: SocketAddr) -> std::io::Result<()> {
    let record = serde_json::json!({"module_id":"demo_review_queue","hosted_base_url":format!("http://{address}"),"updated_at_unix_ms":now_ms()});
    fs::write(root.join("bridge").join("runtime_endpoint.json"), serde_json::to_vec(&record).unwrap())
}

fn queue_path(root: &std::path::Path) -> std::path::PathBuf { root.join("runtime").join("review_queue.json") }

fn load_queue(root: &std::path::Path) -> std::io::Result<Queue> {
    match fs::read(queue_path(root)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Queue::default()),
        Err(error) => Err(error),
    }
}

fn persist_queue(root: &std::path::Path, queue: &Queue) -> std::io::Result<()> {
    let path = queue_path(root);
    fs::create_dir_all(path.parent().expect("queue path has a parent"))?;
    fs::write(path, serde_json::to_vec_pretty(queue).expect("queue serializes"))
}

async fn module_state(State(state): State<AppState>) -> Json<serde_json::Value> {
    let queue = state.queue.read().await.clone();
    Json(serde_json::json!({
        "observation_version":"1.0", "module_id":"demo_review_queue", "availability":"ready", "observed_at_unix_ms":now_ms(),
        "operation_states":[{"operation_id":"stage_review_queue","state":if queue.jobs.is_empty(){"idle"}else if queue.dirty{"edited"}else{"staged"},"correlation_ids":queue.jobs.iter().map(|job| job.staged_job_id.clone()).collect::<Vec<_>>() }],
        "state":{"reviewable_queue":{"revision":queue.revision,"dirty":queue.dirty,"item_count":queue.jobs.len()}}
    }))
}

async fn stage(State(state): State<AppState>, Json(request): Json<StageRequest>) -> Result<Json<StageReceipt>, (StatusCode, String)> {
    if request.request_version != "1.0" || request.module_id != "demo_review_queue" || request.operation_id != "stage_review_queue" { return Err((StatusCode::BAD_REQUEST, "Unsupported module stage request.".into())); }
    let contract: serde_json::Value = serde_json::from_slice(&fs::read(state.root.join("operation_capabilities.json")).map_err(internal)?).map_err(internal)?;
    let declares_stage = contract.get("module_id").and_then(serde_json::Value::as_str) == Some("demo_review_queue")
        && contract.get("contract_version").and_then(serde_json::Value::as_str) == Some("1.0")
        && contract.get("operations").and_then(serde_json::Value::as_array).is_some_and(|operations| operations.iter().any(|operation| {
            operation.get("operation_id").and_then(serde_json::Value::as_str) == Some("stage_review_queue")
                && operation.get("supported_actions").and_then(serde_json::Value::as_array).is_some_and(|actions| actions.iter().any(|action| action.as_str() == Some("stage")))
        }));
    if !declares_stage { return Err((StatusCode::INTERNAL_SERVER_ERROR, "Installed contract no longer declares this staging operation.".into())); }
    let snapshot: Snapshot = serde_json::from_value(request.snapshot.clone()).map_err(|_| (StatusCode::BAD_REQUEST, "Invalid operation snapshot.".into()))?;
    if snapshot.record_version != "1.0" || snapshot.module_id != request.module_id || snapshot.contract_version != "1.0" || snapshot.operation_id != request.operation_id || snapshot.jobs.is_empty() || snapshot.jobs.len() > 32 { return Err((StatusCode::BAD_REQUEST, "Operation snapshot does not match this staging capability.".into())); }
    if snapshot.contract_sha256 != canonical_sha256(&contract) || snapshot.snapshot_sha256 != snapshot_sha256(&request.snapshot)? { return Err((StatusCode::CONFLICT, "Operation snapshot integrity or contract binding failed.".into())); }
    if request.approval.record_version != "1.0" || request.approval.state != "approved" || request.approval.snapshot_id != snapshot.snapshot_id || request.approval.snapshot_sha256 != snapshot.snapshot_sha256 || request.approval.approval_id != format!("approval-{}", &snapshot.snapshot_sha256[..16]) { return Err((StatusCode::FORBIDDEN, "Operation approval does not bind to this exact snapshot.".into())); }
    let mut sources = HashSet::new();
    for source in snapshot.source_refs { if source.source_ref_id.trim().is_empty() || !sources.insert(source.source_ref_id) { return Err((StatusCode::BAD_REQUEST, "Invalid source bindings.".into())); } }
    let mut items = HashSet::new(); let mut jobs = Vec::new();
    for item in snapshot.jobs {
        if item.item_id.trim().is_empty() || !items.insert(item.item_id) || !sources.contains(&item.source_ref_id) { return Err((StatusCode::BAD_REQUEST, "Invalid job bindings.".into())); }
        let payload: ReviewPayload = serde_json::from_value(item.payload).map_err(|_| (StatusCode::BAD_REQUEST, "Each review item needs a title.".into()))?;
        if payload.title.trim().is_empty() || payload.title.len() > 240 { return Err((StatusCode::BAD_REQUEST, "Review item title must be 1 to 240 characters.".into())); }
        jobs.push(QueueJob { staged_job_id: Uuid::new_v4().to_string(), title: payload.title.trim().to_string(), notes: payload.notes.filter(|notes| !notes.trim().is_empty()) });
    }
    let mut queue = state.queue.write().await;
    if request.expected_module_revision != Some(queue.revision) { return Err((StatusCode::CONFLICT, "Queue revision is stale.".into())); }
    if queue.dirty && !request.confirm_replace_dirty_queue { return Err((StatusCode::CONFLICT, "Queue has module-side edits; explicit replacement confirmation is required.".into())); }
    let next = Queue { revision: queue.revision + 1, dirty: false, jobs };
    persist_queue(&state.root, &next).map_err(internal)?;
    *queue = next;
    Ok(Json(StageReceipt { staged_job_ids: queue.jobs.iter().map(|job| job.staged_job_id.clone()).collect(), revision: queue.revision }))
}

#[derive(Deserialize)] struct ManualEdit { titles: Vec<String> }
async fn manual_edit(State(state): State<AppState>, Json(edit): Json<ManualEdit>) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    if edit.titles.is_empty() || edit.titles.len() > 32 || edit.titles.iter().any(|title| title.trim().is_empty() || title.len() > 240) { return Err((StatusCode::BAD_REQUEST, "Provide one to 32 non-empty titles.".into())); }
    let mut queue = state.queue.write().await;
    let next = Queue { jobs: edit.titles.into_iter().map(|title| QueueJob { staged_job_id: Uuid::new_v4().to_string(), title, notes: None }).collect(), revision: queue.revision + 1, dirty: true };
    persist_queue(&state.root, &next).map_err(internal)?;
    *queue = next;
    Ok(Json(serde_json::json!({"revision":queue.revision,"dirty":true})))
}

fn internal(error: impl std::fmt::Display) -> (StatusCode, String) { (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()) }
fn snapshot_sha256(snapshot: &serde_json::Value) -> Result<String, (StatusCode, String)> { let mut value = snapshot.clone(); let object = value.as_object_mut().ok_or((StatusCode::BAD_REQUEST, "Operation snapshot must be an object.".into()))?; object.insert("snapshot_id".into(), serde_json::Value::String(String::new())); object.insert("snapshot_sha256".into(), serde_json::Value::String(String::new())); Ok(canonical_sha256(&value)) }
fn canonical_sha256(value: &serde_json::Value) -> String { let bytes = serde_json::to_vec(&canonical(value)).unwrap(); Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect() }
fn canonical(value: &serde_json::Value) -> serde_json::Value { match value { serde_json::Value::Array(items) => serde_json::Value::Array(items.iter().map(canonical).collect()), serde_json::Value::Object(items) => { let mut keys = items.keys().collect::<Vec<_>>(); keys.sort(); let mut ordered = serde_json::Map::new(); for key in keys { ordered.insert(key.clone(), canonical(&items[key])); } serde_json::Value::Object(ordered) }, value => value.clone() } }
fn now_ms() -> u128 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() }
async fn index(State(state): State<AppState>) -> Html<String> { let queue = state.queue.read().await; let items = queue.jobs.iter().map(|job| format!("<li>{}</li>", html_escape(&job.title))).collect::<String>(); Html(format!("<!doctype html><title>Review Queue</title><style>body{{font:16px system-ui;max-width:760px;margin:3rem auto}}textarea{{width:100%;min-height:9rem}}button{{padding:.5rem 1rem}}small{{color:#555}}</style><h1>Review Queue</h1><p>This module owns its editable queue. It has no execution control.</p><p><b>Revision {}</b> · {} · {} item(s)</p><ul>{}</ul><h2>Edit locally</h2><textarea id=t placeholder='One review item per line'></textarea><p><button onclick='save()'>Save module-side edits</button> <small>Saved edits make the queue dirty; a new staging request must explicitly confirm replacement.</small></p><script>const revision={};async function save(){{let titles=t.value.split('\\n').map(x=>x.trim()).filter(Boolean);let r=await fetch('/api/manual-edit',{{method:'POST',headers:{{'content-type':'application/json'}},body:JSON.stringify({{titles}})}});if(r.ok)location.reload();else alert(await r.text())}}async function refreshIfChanged(){{try{{let r=await fetch('/api/module-state');if(!r.ok)return;let state=(await r.json()).state.reviewable_queue;if(state&&state.revision!==revision)location.reload()}}catch(_error){{}}}}setInterval(refreshIfChanged,1000)</script>", queue.revision, if queue.dirty{"edited locally"}else{"staged/clean"}, queue.jobs.len(), items, queue.revision)) }
fn html_escape(value: &str) -> String { value.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;") }

#[cfg(test)]
mod tests {
    use super::*;

    fn test_root() -> std::path::PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "demo-review-queue-test-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("operation_capabilities.json"),
            include_str!("../operation_capabilities.json"),
        )
        .unwrap();
        root
    }

    fn test_state(root: &std::path::Path) -> AppState {
        AppState {
            root: Arc::new(root.to_path_buf()),
            queue: Arc::new(RwLock::new(Queue::default())),
        }
    }

    fn staging_request(
        root: &std::path::Path,
        snapshot_id: &str,
        expected_module_revision: u64,
        jobs: serde_json::Value,
    ) -> StageRequest {
        let contract: serde_json::Value = serde_json::from_slice(
            &fs::read(root.join("operation_capabilities.json")).unwrap(),
        )
        .unwrap();
        let mut snapshot = serde_json::json!({
            "record_version":"1.0",
            "snapshot_id":"",
            "module_id":"demo_review_queue",
            "contract_version":"1.0",
            "contract_sha256":canonical_sha256(&contract),
            "operation_id":"stage_review_queue",
            "source_refs":[{"source_ref_id":"sandbox-task"}],
            "jobs":jobs,
            "snapshot_sha256":""
        });
        let hash = snapshot_sha256(&snapshot).unwrap();
        snapshot["snapshot_id"] = serde_json::json!(snapshot_id);
        snapshot["snapshot_sha256"] = serde_json::json!(hash.clone());
        serde_json::from_value(serde_json::json!({
            "request_version":"1.0",
            "module_id":"demo_review_queue",
            "operation_id":"stage_review_queue",
            "snapshot":snapshot,
            "approval":{
                "record_version":"1.0",
                "approval_id":format!("approval-{}", &hash[..16]),
                "state":"approved",
                "snapshot_id":snapshot_id,
                "snapshot_sha256":hash
            },
            "expected_module_revision":expected_module_revision,
            "confirm_replace_dirty_queue":false
        }))
        .unwrap()
    }

    #[test]
    fn snapshot_hash_ignores_only_its_identifier_and_hash_fields() {
        let mut snapshot = serde_json::json!({
            "record_version":"1.0", "snapshot_id":"", "module_id":"demo_review_queue",
            "contract_version":"1.0", "contract_sha256":"a".repeat(64),
            "operation_id":"stage_review_queue", "source_refs":[{"source_ref_id":"source-1"}],
            "jobs":[{"item_id":"job-1","source_ref_id":"source-1","payload":{"title":"Review this"}}],
            "snapshot_sha256":""
        });
        let hash = snapshot_sha256(&snapshot).unwrap();
        snapshot["snapshot_id"] = serde_json::json!("snapshot-test");
        snapshot["snapshot_sha256"] = serde_json::json!(hash.clone());
        assert_eq!(snapshot_sha256(&snapshot).unwrap(), hash);
        snapshot["jobs"][0]["payload"]["title"] = serde_json::json!("Changed");
        assert_ne!(snapshot_sha256(&snapshot).unwrap(), hash);
    }

    #[test]
    fn installed_contract_declares_the_staging_operation() {
        let contract: serde_json::Value = serde_json::from_str(include_str!("../operation_capabilities.json")).unwrap();
        assert!(contract.get("operations").and_then(serde_json::Value::as_array).unwrap().iter().any(|operation| {
            operation.get("operation_id").and_then(serde_json::Value::as_str) == Some("stage_review_queue")
                && operation.get("supported_actions").and_then(serde_json::Value::as_array).unwrap().iter().any(|action| action.as_str() == Some("stage"))
        }));
    }

    #[tokio::test]
    async fn dirty_module_queue_rejects_unconfirmed_replacement() {
        let root = test_root();
        let state = test_state(&root);
        let first = staging_request(
            &root,
            "snapshot-first",
            0,
            serde_json::json!([{"item_id":"job-1","source_ref_id":"sandbox-task","payload":{"title":"Initial review"}}]),
        );
        assert_eq!(stage(State(state.clone()), Json(first)).await.unwrap().0.revision, 1);

        let _ = manual_edit(
            State(state.clone()),
            Json(ManualEdit {
                titles: vec!["Human revision".to_string()],
            }),
        )
        .await
        .unwrap();
        let replacement = staging_request(
            &root,
            "snapshot-replacement",
            2,
            serde_json::json!([{"item_id":"job-2","source_ref_id":"sandbox-task","payload":{"title":"Replacement"}}]),
        );

        let error = stage(State(state.clone()), Json(replacement)).await.unwrap_err();
        assert_eq!(error.0, StatusCode::CONFLICT);
        let queue = state.queue.read().await;
        assert!(queue.dirty);
        assert_eq!(queue.revision, 2);
        assert_eq!(queue.jobs[0].title, "Human revision");
        drop(queue);
        fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn invalid_job_rejects_the_whole_stage_without_queue_mutation() {
        let root = test_root();
        let state = test_state(&root);
        let request = staging_request(
            &root,
            "snapshot-invalid",
            0,
            serde_json::json!([
                {"item_id":"job-1","source_ref_id":"sandbox-task","payload":{"title":"Valid item"}},
                {"item_id":"job-2","source_ref_id":"sandbox-task","payload":{"title":""}}
            ]),
        );

        let error = stage(State(state.clone()), Json(request)).await.unwrap_err();
        assert_eq!(error.0, StatusCode::BAD_REQUEST);
        let queue = state.queue.read().await;
        assert_eq!(queue.revision, 0);
        assert!(queue.jobs.is_empty());
        drop(queue);
        fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn observation_publishes_the_optional_reviewable_queue_extension() {
        let root = test_root();
        let state = test_state(&root);
        {
            let mut queue = state.queue.write().await;
            *queue = Queue {
                revision: 7,
                dirty: true,
                jobs: vec![QueueJob {
                    staged_job_id: "job-1".to_string(),
                    title: "Edited locally".to_string(),
                    notes: None,
                }],
            };
        }
        let body = module_state(State(state)).await.0;
        assert_eq!(body["state"]["reviewable_queue"]["revision"], 7);
        assert_eq!(body["state"]["reviewable_queue"]["dirty"], true);
        assert_eq!(body["state"]["reviewable_queue"]["item_count"], 1);
        fs::remove_dir_all(root).unwrap();
    }
}
