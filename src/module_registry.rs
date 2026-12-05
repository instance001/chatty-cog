use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::module_host::ModuleVisualLoad;
use crate::module_operations::ModuleOperationCapabilities;

#[derive(
    serde::Deserialize, serde::Serialize, Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord,
)]
#[serde(rename_all = "snake_case")]
pub enum ModuleNetworkFeature {
    SharedStatePublish,
    SharedStateReceive,
    WorkflowBundleSend,
    WorkflowBundleReceive,
    PackSend,
    PackReceive,
    LukewarmContextPublish,
    LukewarmContextReceive,
    RoomAware,
    Multiplayer,
    HostAuthoritative,
}

impl ModuleNetworkFeature {
    pub fn label(self) -> &'static str {
        match self {
            Self::SharedStatePublish => "Shared state out",
            Self::SharedStateReceive => "Shared state in",
            Self::WorkflowBundleSend => "Workflow bundles out",
            Self::WorkflowBundleReceive => "Workflow bundles in",
            Self::PackSend => "Packs out",
            Self::PackReceive => "Packs in",
            Self::LukewarmContextPublish => "Luke warm out",
            Self::LukewarmContextReceive => "Luke warm in",
            Self::RoomAware => "Room-aware",
            Self::Multiplayer => "Multiplayer",
            Self::HostAuthoritative => "Host-authoritative",
        }
    }
}

#[derive(
    serde::Deserialize,
    serde::Serialize,
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Default,
)]
#[serde(rename_all = "snake_case")]
pub enum ModuleAssetDirection {
    Incoming,
    Outgoing,
    #[default]
    InOut,
}

impl ModuleAssetDirection {
    pub fn label(self) -> &'static str {
        match self {
            Self::Incoming => "Incoming",
            Self::Outgoing => "Outgoing",
            Self::InOut => "In + out",
        }
    }

    pub fn supports_receive(self) -> bool {
        matches!(self, Self::Incoming | Self::InOut)
    }

    pub fn supports_send(self) -> bool {
        matches!(self, Self::Outgoing | Self::InOut)
    }

    fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::InOut, _) | (_, Self::InOut) => Self::InOut,
            (Self::Incoming, Self::Outgoing) | (Self::Outgoing, Self::Incoming) => Self::InOut,
            (_, incoming) => incoming,
        }
    }
}

#[derive(
    serde::Deserialize,
    serde::Serialize,
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Default,
)]
#[serde(rename_all = "snake_case")]
pub enum ModuleAssetDeliveryMode {
    InboxOnly,
    #[default]
    BridgeInbox,
}

impl ModuleAssetDeliveryMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::InboxOnly => "Inbox only",
            Self::BridgeInbox => "Bridge inbox",
        }
    }
}

#[derive(serde::Deserialize, serde::Serialize, Clone, Debug, Default)]
pub struct ModuleNetworkAssetLane {
    #[serde(default)]
    pub lane_id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub direction: ModuleAssetDirection,
    #[serde(default)]
    pub delivery_mode: ModuleAssetDeliveryMode,
    #[serde(default)]
    pub artifact_kinds: Vec<String>,
    #[serde(default)]
    pub accepted_content_types: Vec<String>,
    #[serde(default)]
    pub max_bytes: Option<u64>,
    #[serde(default = "default_true")]
    pub replayable: bool,
    #[serde(default)]
    pub notes: Vec<String>,
}

impl ModuleNetworkAssetLane {
    pub fn normalize(mut self) -> Self {
        self.lane_id = canonical_asset_lane_id(&self.lane_id, &self.label, &self.artifact_kinds);
        self.label = self.label.trim().to_string();
        if self.label.is_empty() {
            self.label = self
                .lane_id
                .replace(['-', '_'], " ")
                .split_whitespace()
                .map(|part| {
                    let mut chars = part.chars();
                    match chars.next() {
                        Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
                        None => String::new(),
                    }
                })
                .collect::<Vec<_>>()
                .join(" ");
        }
        self.artifact_kinds = normalize_string_list(self.artifact_kinds);
        self.accepted_content_types = normalize_string_list(self.accepted_content_types);
        self.notes = normalize_string_list(self.notes);
        if matches!(self.max_bytes, Some(0)) {
            self.max_bytes = None;
        }
        self
    }

    pub fn merge(self, other: Self) -> Self {
        let mut merged = self;
        merged.label = if other.label.trim().is_empty() {
            merged.label
        } else {
            other.label.trim().to_string()
        };
        merged.direction = merged.direction.merge(other.direction);
        merged.delivery_mode = other.delivery_mode;
        merged.artifact_kinds.extend(other.artifact_kinds);
        merged
            .accepted_content_types
            .extend(other.accepted_content_types);
        merged.notes.extend(other.notes);
        merged.max_bytes = match (merged.max_bytes, other.max_bytes) {
            (Some(left), Some(right)) => Some(left.min(right)),
            (Some(left), None) => Some(left),
            (None, Some(right)) => Some(right),
            (None, None) => None,
        };
        merged.replayable = merged.replayable && other.replayable;
        merged.normalize()
    }

    pub fn supports_receive(&self) -> bool {
        self.direction.supports_receive()
    }

    pub fn supports_send(&self) -> bool {
        self.direction.supports_send()
    }

    pub fn matches_artifact(&self, kind: &str, content_type: &str, byte_len: u64) -> bool {
        if !self.supports_receive() {
            return false;
        }
        if self.max_bytes.is_some_and(|max_bytes| byte_len > max_bytes) {
            return false;
        }

        let kind = kind.trim().to_ascii_lowercase();
        let expected_kinds = if self.artifact_kinds.is_empty() {
            vec![self.lane_id.to_ascii_lowercase()]
        } else {
            self.artifact_kinds
                .iter()
                .map(|value| value.to_ascii_lowercase())
                .collect::<Vec<_>>()
        };
        let kind_matches = expected_kinds.iter().any(|expected| {
            expected == "*"
                || (!kind.is_empty()
                    && (expected == &kind
                        || expected
                            .strip_suffix("/*")
                            .is_some_and(|prefix| kind.starts_with(prefix))))
        });
        if !kind_matches {
            return false;
        }

        if self.accepted_content_types.is_empty() {
            return true;
        }
        let content_type = content_type.trim().to_ascii_lowercase();
        self.accepted_content_types.iter().any(|accepted| {
            let accepted = accepted.to_ascii_lowercase();
            accepted == "*"
                || accepted == content_type
                || accepted
                    .strip_suffix("/*")
                    .is_some_and(|prefix| content_type.starts_with(prefix))
        })
    }
}

#[derive(serde::Deserialize, serde::Serialize, Clone, Debug, Default)]
pub struct ModuleNetworkCapabilities {
    #[serde(default)]
    pub features: Vec<ModuleNetworkFeature>,
    #[serde(default)]
    pub asset_lanes: Vec<ModuleNetworkAssetLane>,
    #[serde(default)]
    pub notes: Vec<String>,
}

impl ModuleNetworkCapabilities {
    pub fn normalize(mut self) -> Self {
        self.features.sort();
        self.features.dedup();
        self.asset_lanes = self
            .asset_lanes
            .into_iter()
            .map(ModuleNetworkAssetLane::normalize)
            .filter(|lane| !lane.lane_id.is_empty())
            .fold(Vec::<ModuleNetworkAssetLane>::new(), |mut lanes, lane| {
                if let Some(existing) = lanes
                    .iter_mut()
                    .find(|existing| existing.lane_id == lane.lane_id)
                {
                    *existing = existing.clone().merge(lane);
                } else {
                    lanes.push(lane);
                }
                lanes
            });
        self.notes = normalize_string_list(self.notes);
        self
    }

    pub fn merge(self, other: Self) -> Self {
        let mut merged = self;
        merged.features.extend(other.features);
        merged.asset_lanes.extend(other.asset_lanes);
        merged.notes.extend(other.notes);
        merged.normalize()
    }

    pub fn is_empty(&self) -> bool {
        self.features.is_empty() && self.asset_lanes.is_empty() && self.notes.is_empty()
    }

    pub fn has(&self, feature: ModuleNetworkFeature) -> bool {
        self.features.contains(&feature)
    }

    pub fn matching_receive_asset_lanes<'a>(
        &'a self,
        kind: &str,
        content_type: &str,
        byte_len: u64,
    ) -> Vec<&'a ModuleNetworkAssetLane> {
        self.asset_lanes
            .iter()
            .filter(|lane| lane.matches_artifact(kind, content_type, byte_len))
            .collect()
    }
}

#[derive(serde::Deserialize, Clone, Debug)]
pub struct ModuleManifest {
    pub module_id: String,
    pub display_name: String,
    pub icon: String,
    pub description: String,

    /// On-disk folder path for this module (filled by discovery).
    #[serde(skip, default)]
    pub dir: PathBuf,

    // Optional (reserved for future module-owned AI/runtime config)
    #[serde(default)]
    pub ai_enabled: bool,
    #[serde(default)]
    pub default_model: Option<String>,
    #[serde(default)]
    pub visual_load: Option<ModuleVisualLoad>,
    #[serde(default)]
    pub network_capabilities: Option<ModuleNetworkCapabilities>,
    #[serde(default)]
    pub operation_capabilities: Option<ModuleOperationCapabilities>,
}

/// The discovery-level compatibility that Cog can safely infer without
/// assuming anything about the module's runtime or functions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleCompatibilityStatus {
    OperationContract,
    LegacyHandshake,
    ConnectOnly,
}

impl ModuleCompatibilityStatus {
    pub fn selector_note(self) -> &'static str {
        match self {
            Self::OperationContract => "operation contract declared",
            Self::LegacyHandshake => "legacy handshake; local preparation only",
            Self::ConnectOnly => "no operation plug; connect only",
        }
    }
}

impl ModuleManifest {
    pub fn compatibility_status(&self) -> ModuleCompatibilityStatus {
        if self.operation_capabilities.is_some() {
            ModuleCompatibilityStatus::OperationContract
        } else if self.dir.join("HANDSHAKE.md").is_file() {
            ModuleCompatibilityStatus::LegacyHandshake
        } else {
            ModuleCompatibilityStatus::ConnectOnly
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct ModuleRegistry {
    pub modules_dir: Option<PathBuf>,
    pub modules: Vec<ModuleManifest>,
    /// Per-module discovery failures. These are diagnostic only: a malformed
    /// module must not make otherwise valid installed modules disappear.
    pub discovery_errors: Vec<String>,
}

impl ModuleRegistry {
    pub fn scan(modules_dir: Option<PathBuf>) -> Self {
        let (modules, discovery_errors) = discover_modules_resilient(modules_dir.as_deref());
        Self {
            modules_dir,
            modules,
            discovery_errors,
        }
    }

    pub fn refresh(&mut self) {
        let (modules, discovery_errors) = discover_modules_resilient(self.modules_dir.as_deref());
        self.modules = modules;
        self.discovery_errors = discovery_errors;
    }
}

pub fn discover_modules(modules_dir: Option<&Path>) -> Result<Vec<ModuleManifest>> {
    let Some(dir) = modules_dir else {
        return Ok(Vec::new());
    };
    if !dir.is_dir() {
        return Ok(Vec::new());
    }

    let mut out = Vec::new();
    for ent in std::fs::read_dir(dir).with_context(|| format!("read_dir {}", dir.display()))? {
        let Ok(ent) = ent else { continue };
        let p = ent.path();
        if !p.is_dir() {
            continue;
        }
        if let Some(module) = discover_module(&p)? {
            out.push(module);
        }
    }

    out.sort_by(|a, b| {
        a.display_name
            .to_lowercase()
            .cmp(&b.display_name.to_lowercase())
    });
    Ok(out)
}

/// Discovers each installed module independently, keeping valid modules
/// available when another module's manifest or companion declaration fails.
/// The strict `discover_modules` helper remains available to callers/tests
/// that explicitly need a whole-directory validation result.
fn discover_modules_resilient(modules_dir: Option<&Path>) -> (Vec<ModuleManifest>, Vec<String>) {
    let Some(dir) = modules_dir else {
        return (Vec::new(), Vec::new());
    };
    if !dir.is_dir() {
        return (Vec::new(), Vec::new());
    }

    let mut modules = Vec::new();
    let mut errors = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => return (modules, vec![format!("read {}: {error}", dir.display())]),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() || !path.join("manifest.json").is_file() {
            continue;
        }
        match discover_module(&path) {
            Ok(Some(module)) => modules.push(module),
            Ok(None) => {}
            Err(error) => errors.push(format!("{}: {error:#}", path.display())),
        }
    }
    modules.sort_by(|a, b| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()));
    (modules, errors)
}

fn discover_module(path: &Path) -> Result<Option<ModuleManifest>> {
    let manifest_path = path.join("manifest.json");
    let bytes = std::fs::read(&manifest_path)
        .with_context(|| format!("read {}", manifest_path.display()))?;
    let mut mf: ModuleManifest = serde_json::from_slice(&bytes)
        .with_context(|| format!("parse {}", manifest_path.display()))?;
    if mf.module_id.trim().is_empty() || mf.display_name.trim().is_empty() {
        return Ok(None);
    }
    mf.dir = path.to_path_buf();
    if mf.visual_load.is_none() {
        let visual_path = path.join("visual_load.json");
        if visual_path.is_file() {
            let visual_bytes = std::fs::read(&visual_path)
                .with_context(|| format!("read {}", visual_path.display()))?;
            let visual: ModuleVisualLoad = serde_json::from_slice(&visual_bytes)
                .with_context(|| format!("parse {}", visual_path.display()))?;
            mf.visual_load = Some(visual);
        }
    }
    let companion_network_caps = load_network_capabilities(path)?;
    mf.network_capabilities = match (mf.network_capabilities.take(), companion_network_caps) {
        (Some(inline), Some(file)) => Some(inline.merge(file)),
        (Some(inline), None) => Some(inline.normalize()),
        (None, Some(file)) => Some(file.normalize()),
        (None, None) => None,
    }
    .filter(|caps| !caps.is_empty());
    let companion_operation_caps = load_operation_capabilities(path, &mf.module_id)?;
    mf.operation_capabilities = match (mf.operation_capabilities.take(), companion_operation_caps) {
        (Some(_), Some(_)) => anyhow::bail!(
            "module '{}' declares operation capabilities both inline and in operation_capabilities.json; use the companion file only",
            mf.module_id
        ),
        (Some(inline), None) => {
            inline.validate_for_module(&mf.module_id)?;
            Some(inline)
        }
        (None, Some(file)) => Some(file),
        (None, None) => None,
    };
    Ok(Some(mf))
}

fn load_network_capabilities(dir: &Path) -> Result<Option<ModuleNetworkCapabilities>> {
    let path = dir.join("network_capabilities.json");
    if !path.is_file() {
        return Ok(None);
    }
    let bytes = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
    let caps: ModuleNetworkCapabilities =
        serde_json::from_slice(&bytes).with_context(|| format!("parse {}", path.display()))?;
    Ok(Some(caps.normalize()))
}

fn load_operation_capabilities(
    dir: &Path,
    module_id: &str,
) -> Result<Option<ModuleOperationCapabilities>> {
    let path = dir.join("operation_capabilities.json");
    if !path.is_file() {
        return Ok(None);
    }
    let bytes = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
    let capabilities: ModuleOperationCapabilities = serde_json::from_slice(&bytes)
        .with_context(|| format!("parse {}", path.display()))?;
    capabilities
        .validate_for_module(module_id)
        .with_context(|| format!("validate {}", path.display()))?;
    Ok(Some(capabilities))
}

fn default_true() -> bool {
    true
}

fn normalize_string_list(values: Vec<String>) -> Vec<String> {
    let mut values = values
        .into_iter()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>();
    values.sort();
    values.dedup();
    values
}

fn canonical_asset_lane_id(raw: &str, label: &str, kinds: &[String]) -> String {
    for candidate in [raw, label]
        .into_iter()
        .chain(kinds.first().map(|value| value.as_str()))
    {
        let normalized = candidate
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() {
                    ch.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .collect::<String>()
            .trim_matches('_')
            .to_string();
        if !normalized.is_empty() {
            return normalized;
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::{discover_modules, ModuleCompatibilityStatus, ModuleRegistry};
    use crate::module_operations::canonical_json_sha256;

    fn temporary_modules_dir() -> std::path::PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "chattycog-module-registry-test-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn write_module(dir: &std::path::Path, capabilities: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(
            dir.join("manifest.json"),
            r#"{"module_id":"demo_module","display_name":"Demo module","icon":"cube","description":"A test module."}"#,
        )
        .unwrap();
        std::fs::write(dir.join("operation_capabilities.json"), capabilities).unwrap();
    }

    const VALID_OPERATION_CAPABILITIES: &str = r#"{
      "contract_version":"1.0",
      "module_id":"demo_module",
      "interface":{"kind":"local_http","endpoint_path":"/api"},
      "operations":[{
        "operation_id":"prepare_demo",
        "display_name":"Prepare demo",
        "description":"Prepare a test payload.",
        "supported_actions":["prepare","status"],
        "inputs":[{"name":"brief","value_type":"string","required":true}],
        "outputs":[{"name":"preview","value_type":"object"}]
      }]
    }"#;

    #[test]
    fn discovery_loads_valid_operation_capabilities_companion() {
        let root = temporary_modules_dir();
        write_module(&root.join("demo"), VALID_OPERATION_CAPABILITIES);

        let modules = discover_modules(Some(&root)).unwrap();
        assert_eq!(modules.len(), 1);
        let capabilities = modules[0].operation_capabilities.as_ref().unwrap();
        assert_eq!(capabilities.module_id, "demo_module");
        assert_eq!(capabilities.operations[0].operation_id, "prepare_demo");

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn discovery_rejects_invalid_operation_capabilities_companion() {
        let root = temporary_modules_dir();
        write_module(
            &root.join("demo"),
            &VALID_OPERATION_CAPABILITIES.replace("\"module_id\":\"demo_module\"", "\"module_id\":\"wrong_module\""),
        );

        let error = discover_modules(Some(&root)).unwrap_err();
        assert!(error.to_string().contains("validate"));

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn registry_keeps_valid_modules_when_another_module_is_invalid() {
        let root = temporary_modules_dir();
        write_module(&root.join("valid"), VALID_OPERATION_CAPABILITIES);
        write_module(
            &root.join("invalid"),
            &VALID_OPERATION_CAPABILITIES
                .replace("\"module_id\":\"demo_module\"", "\"module_id\":\"wrong_module\""),
        );

        let registry = ModuleRegistry::scan(Some(root.clone()));
        assert_eq!(registry.modules.len(), 1);
        assert_eq!(registry.modules[0].module_id, "demo_module");
        assert_eq!(registry.discovery_errors.len(), 1);
        assert!(registry.discovery_errors[0].contains("invalid"));

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn installed_review_queue_adapter_is_discoverable() {
        let modules_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("modules");
        let registry = ModuleRegistry::scan(Some(modules_dir));
        let review_queue = registry
            .modules
            .iter()
            .find(|module| module.module_id == "demo_review_queue")
            .expect("installed Review Queue adapter should be discoverable");

        assert_eq!(
            review_queue.compatibility_status(),
            ModuleCompatibilityStatus::OperationContract
        );
        assert!(review_queue.visual_load.is_some());
        assert!(review_queue
            .operation_capabilities
            .as_ref()
            .is_some_and(|contract| contract.operations.iter().any(|operation| {
                operation.operation_id == "stage_review_queue"
            })));

        // The demo module validates the canonical JSON it reads from disk.
        // Keep optional protocol defaults explicit in its declaration so that
        // its independently-computed digest stays equal to Cog's typed view.
        let raw: serde_json::Value = serde_json::from_slice(
            &std::fs::read(review_queue.dir.join("operation_capabilities.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            review_queue
                .operation_capabilities
                .as_ref()
                .unwrap()
                .contract_sha256()
                .unwrap(),
            canonical_json_sha256(&raw).unwrap()
        );
    }

    #[test]
    fn discovery_keeps_legacy_handshake_modules_and_loads_an_observing_peer() {
        let root = temporary_modules_dir();
        let legacy = root.join("legacy");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(
            legacy.join("manifest.json"),
            r#"{"module_id":"legacy_tool","display_name":"Legacy tool","icon":"cube","description":"Handshake-only module."}"#,
        ).unwrap();
        std::fs::write(legacy.join("HANDSHAKE.md"), "# Legacy handshake").unwrap();

        let observing = root.join("observing");
        std::fs::create_dir_all(&observing).unwrap();
        std::fs::write(
            observing.join("manifest.json"),
            r#"{"module_id":"second_tool","display_name":"Second tool","icon":"cube","description":"Observation-capable module."}"#,
        ).unwrap();
        std::fs::write(
            observing.join("operation_capabilities.json"),
            r#"{"contract_version":"1.0","module_id":"second_tool","interface":{"kind":"local_http","endpoint_path":"/api/stage"},"observation":{"kind":"local_http","endpoint_path":"/api/state","min_poll_interval_ms":2000},"operations":[{"operation_id":"stage_work","display_name":"Stage work","description":"Stages work without execution.","supported_actions":["stage"]}]}"#,
        ).unwrap();

        let modules = discover_modules(Some(&root)).unwrap();
        assert_eq!(modules.len(), 2);
        assert!(modules.iter().any(|module| {
            module.module_id == "legacy_tool"
                && module.operation_capabilities.is_none()
                && module.compatibility_status() == ModuleCompatibilityStatus::LegacyHandshake
        }));
        assert!(modules.iter().any(|module| module.module_id == "second_tool" && module.operation_capabilities.as_ref().and_then(|caps| caps.observation.as_ref()).is_some()));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn discovery_marks_manifest_only_module_as_connect_only() {
        let root = temporary_modules_dir();
        let bare = root.join("bare");
        std::fs::create_dir_all(&bare).unwrap();
        std::fs::write(
            bare.join("manifest.json"),
            r#"{"module_id":"bare_tool","display_name":"Bare tool","icon":"cube","description":"No optional plug."}"#,
        )
        .unwrap();

        let modules = discover_modules(Some(&root)).unwrap();
        assert_eq!(modules.len(), 1);
        assert_eq!(
            modules[0].compatibility_status(),
            ModuleCompatibilityStatus::ConnectOnly
        );
        assert_eq!(
            modules[0].compatibility_status().selector_note(),
            "no operation plug; connect only"
        );

        std::fs::remove_dir_all(root).unwrap();
    }
}
