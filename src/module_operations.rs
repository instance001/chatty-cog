//! Versioned, declarative operation capabilities for ChattyCog modules.
//!
//! This module intentionally describes only what a module says it can accept.
//! It does not grant authority, perform transport, or schedule execution.

use std::collections::HashSet;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const MODULE_OPERATION_CONTRACT_VERSION_V1: &str = "1.0";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModuleOperationCapabilities {
    pub contract_version: String,
    pub module_id: String,
    #[serde(default)]
    pub documentation_path: Option<String>,
    pub interface: ModuleOperationInterface,
    #[serde(default)]
    pub observation: Option<ModuleObservationInterface>,
    pub operations: Vec<ModuleOperation>,
}

impl ModuleOperationCapabilities {
    pub fn validate_for_module(&self, manifest_module_id: &str) -> Result<()> {
        if self.contract_version.trim() != MODULE_OPERATION_CONTRACT_VERSION_V1 {
            bail!(
                "unsupported module operation contract version '{}'; supported version is {}",
                self.contract_version.trim(),
                MODULE_OPERATION_CONTRACT_VERSION_V1
            );
        }
        if self.module_id.trim().is_empty() || self.module_id.trim() != manifest_module_id.trim() {
            bail!(
                "operation capability module_id '{}' does not match manifest module_id '{}'",
                self.module_id.trim(),
                manifest_module_id.trim()
            );
        }
        if let Some(path) = self.documentation_path.as_deref() {
            validate_relative_documentation_path(path)?;
        }
        self.interface.validate()?;
        if let Some(observation) = &self.observation {
            observation.validate()?;
        }
        if self.operations.is_empty() {
            bail!("operation capabilities must declare at least one operation");
        }

        let mut operation_ids = HashSet::new();
        for operation in &self.operations {
            operation.validate()?;
            let key = operation.operation_id.trim().to_ascii_lowercase();
            if !operation_ids.insert(key) {
                bail!(
                    "operation_id '{}' is declared more than once",
                    operation.operation_id
                );
            }
        }
        Ok(())
    }

    /// Digest of the exact declared contract used to bind an immutable snapshot.
    /// Runtime endpoint resolution is deliberately excluded because it is live host state.
    pub fn contract_sha256(&self) -> Result<String> {
        self.validate_for_module(&self.module_id)?;
        let value = serde_json::to_value(self).context("serialize operation capabilities")?;
        canonical_json_sha256(&value)
    }
}

/// Digest a JSON value after recursively sorting its object keys. Module owners
/// can implement this small, dependency-free rule in their own runtime when
/// validating an approval-bound contract snapshot.
pub fn canonical_json_sha256(value: &serde_json::Value) -> Result<String> {
    let bytes = serde_json::to_vec(&canonicalize_json(value))
        .context("serialize canonical JSON")?;
    Ok(Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModuleOperationInterface {
    pub kind: ModuleOperationInterfaceKind,
    pub endpoint_path: String,
}

/// A separately declared, read-only endpoint for live module-owned state.
/// It describes observation only; declaring it grants no operation authority.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModuleObservationInterface {
    pub kind: ModuleOperationInterfaceKind,
    pub endpoint_path: String,
    #[serde(default)]
    pub min_poll_interval_ms: Option<u64>,
}

impl ModuleObservationInterface {
    fn validate(&self) -> Result<()> {
        ModuleOperationInterface {
            kind: self.kind,
            endpoint_path: self.endpoint_path.clone(),
        }
        .validate()?;
        if self.min_poll_interval_ms == Some(0) {
            bail!("observation min_poll_interval_ms must be greater than zero");
        }
        Ok(())
    }
}

impl ModuleOperationInterface {
    fn validate(&self) -> Result<()> {
        match self.kind {
            ModuleOperationInterfaceKind::LocalHttp => {
                let endpoint_path = self.endpoint_path.trim();
                if !endpoint_path.starts_with('/')
                    || endpoint_path.starts_with("//")
                    || endpoint_path.contains('?')
                    || endpoint_path.contains('#')
                    || endpoint_path.split('/').any(|part| part == "..")
                {
                    bail!("local_http endpoint_path must be an absolute relative path without query, fragment, or parent traversal");
                }
            }
            ModuleOperationInterfaceKind::HostedBridge => {
                if self.endpoint_path.trim() != "status" {
                    bail!("hosted_bridge endpoint_path must be the existing 'status' bridge channel");
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ModuleOperationInterfaceKind {
    LocalHttp,
    /// The module reports the standard observation envelope through the
    /// existing hosted-webview bridge's `updateStatus` call. This is read-only
    /// from Cog's side and does not add a second communication pathway.
    HostedBridge,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModuleOperation {
    pub operation_id: String,
    pub display_name: String,
    pub description: String,
    pub supported_actions: Vec<ModuleOperationAction>,
    #[serde(default)]
    pub inputs: Vec<ModuleOperationInput>,
    #[serde(default)]
    pub outputs: Vec<ModuleOperationOutput>,
    #[serde(default)]
    pub resource_limits: ModuleOperationResourceLimits,
    #[serde(default)]
    pub approval: ModuleOperationApprovalRequirements,
}

impl ModuleOperation {
    fn validate(&self) -> Result<()> {
        if !is_safe_identifier(&self.operation_id) {
            bail!(
                "operation_id '{}' must use lowercase letters, digits, '_' or '-'",
                self.operation_id
            );
        }
        if self.display_name.trim().is_empty() || self.description.trim().is_empty() {
            bail!(
                "operation '{}' needs a display_name and description",
                self.operation_id
            );
        }
        if self.supported_actions.is_empty() {
            bail!(
                "operation '{}' must declare at least one supported action",
                self.operation_id
            );
        }
        let mut actions = HashSet::new();
        for action in &self.supported_actions {
            if !actions.insert(*action) {
                bail!(
                    "operation '{}' declares duplicate action '{}'",
                    self.operation_id,
                    action.as_str()
                );
            }
        }
        if self
            .supported_actions
            .contains(&ModuleOperationAction::Execute)
            && (!self.approval.required || !self.approval.immutable_snapshot_required)
        {
            bail!(
                "executable operation '{}' must require approval and an immutable snapshot",
                self.operation_id
            );
        }
        validate_named_fields(
            &self.operation_id,
            "input",
            self.inputs.iter().map(|field| &field.name),
        )?;
        validate_named_fields(
            &self.operation_id,
            "output",
            self.outputs.iter().map(|field| &field.name),
        )?;
        for field in &self.inputs {
            field.validate(&self.operation_id)?;
        }
        for field in &self.outputs {
            field.validate(&self.operation_id)?;
        }
        self.resource_limits.validate(&self.operation_id)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ModuleOperationAction {
    Prepare,
    Stage,
    Execute,
    Status,
    Cancel,
    Retry,
}

impl ModuleOperationAction {
    fn as_str(self) -> &'static str {
        match self {
            Self::Prepare => "prepare",
            Self::Stage => "stage",
            Self::Execute => "execute",
            Self::Status => "status",
            Self::Cancel => "cancel",
            Self::Retry => "retry",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModuleOperationInput {
    pub name: String,
    pub value_type: ModuleOperationValueType,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub accepted_media_types: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModuleOperationOutput {
    pub name: String,
    pub value_type: ModuleOperationValueType,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub media_types: Vec<String>,
}

impl ModuleOperationInput {
    fn validate(&self, operation_id: &str) -> Result<()> {
        validate_field_shape(
            operation_id,
            "input",
            &self.name,
            self.value_type,
            &self.accepted_media_types,
        )
    }
}

impl ModuleOperationOutput {
    fn validate(&self, operation_id: &str) -> Result<()> {
        validate_field_shape(
            operation_id,
            "output",
            &self.name,
            self.value_type,
            &self.media_types,
        )
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ModuleOperationValueType {
    String,
    Integer,
    Number,
    Boolean,
    Object,
    Array,
    File,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModuleOperationResourceLimits {
    #[serde(default)]
    pub max_jobs_per_operation: Option<u32>,
    #[serde(default)]
    pub max_concurrency: Option<u32>,
    #[serde(default)]
    pub max_input_bytes: Option<u64>,
    #[serde(default)]
    pub max_retries_per_job: Option<u32>,
}

impl ModuleOperationResourceLimits {
    fn validate(&self, operation_id: &str) -> Result<()> {
        if self.max_jobs_per_operation == Some(0)
            || self.max_concurrency == Some(0)
            || self.max_input_bytes == Some(0)
        {
            bail!(
                "operation '{}' resource limits must be greater than zero",
                operation_id
            );
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModuleOperationApprovalRequirements {
    #[serde(default = "default_true")]
    pub required: bool,
    #[serde(default = "default_true")]
    pub immutable_snapshot_required: bool,
}

impl Default for ModuleOperationApprovalRequirements {
    fn default() -> Self {
        Self {
            required: true,
            immutable_snapshot_required: true,
        }
    }
}

fn validate_named_fields<'a>(
    operation_id: &str,
    kind: &str,
    names: impl Iterator<Item = &'a String>,
) -> Result<()> {
    let mut seen = HashSet::new();
    for name in names {
        if !is_safe_identifier(name) {
            bail!(
                "operation '{}' has invalid {} name '{}'",
                operation_id,
                kind,
                name
            );
        }
        if !seen.insert(name.to_ascii_lowercase()) {
            bail!(
                "operation '{}' declares duplicate {} name '{}'",
                operation_id,
                kind,
                name
            );
        }
    }
    Ok(())
}

fn validate_field_shape(
    operation_id: &str,
    kind: &str,
    name: &str,
    value_type: ModuleOperationValueType,
    media_types: &[String],
) -> Result<()> {
    if value_type != ModuleOperationValueType::File && !media_types.is_empty() {
        bail!(
            "operation '{}' {} '{}' declares media types but is not a file",
            operation_id,
            kind,
            name
        );
    }
    for media_type in media_types {
        if !is_media_type(media_type) {
            bail!(
                "operation '{}' {} '{}' has invalid media type '{}'",
                operation_id,
                kind,
                name,
                media_type
            );
        }
    }
    Ok(())
}

fn validate_relative_documentation_path(path: &str) -> Result<()> {
    let path = path.trim();
    if path.is_empty() || path.starts_with('/') || path.starts_with('\\') || path.contains("..") {
        bail!("documentation_path must be a non-empty relative module path");
    }
    Ok(())
}

fn is_safe_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_' || byte == b'-'
        })
}

fn is_media_type(value: &str) -> bool {
    let value = value.trim();
    let Some((top, sub)) = value.split_once('/') else {
        return false;
    };
    !top.is_empty()
        && !sub.is_empty()
        && !sub.contains('/')
        && top
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        && sub
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'+' | b'*'))
}

fn default_true() -> bool {
    true
}

fn canonicalize_json(value: &serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Array(values) => {
            serde_json::Value::Array(values.iter().map(canonicalize_json).collect())
        }
        serde_json::Value::Object(values) => {
            let mut ordered = serde_json::Map::new();
            let mut keys = values.keys().collect::<Vec<_>>();
            keys.sort();
            for key in keys {
                ordered.insert(key.clone(), canonicalize_json(&values[key]));
            }
            serde_json::Value::Object(ordered)
        }
        scalar => scalar.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_capabilities() -> ModuleOperationCapabilities {
        serde_json::from_str(r#"{
          "contract_version":"1.0",
          "module_id":"demo_module",
          "documentation_path":"module.md",
          "interface":{"kind":"local_http","endpoint_path":"/api"},
          "operations":[{
            "operation_id":"prepare_media",
            "display_name":"Prepare media",
            "description":"Validate a media draft.",
            "supported_actions":["prepare","execute","status","cancel","retry"],
            "inputs":[{"name":"brief","value_type":"string","required":true}],
            "outputs":[{"name":"result","value_type":"object"}],
            "resource_limits":{"max_jobs_per_operation":64,"max_concurrency":1,"max_input_bytes":1000,"max_retries_per_job":1},
            "approval":{"required":true,"immutable_snapshot_required":true}
          }]
        }"#).unwrap()
    }

    #[test]
    fn accepts_a_complete_v1_contract() {
        valid_capabilities()
            .validate_for_module("demo_module")
            .unwrap();
    }

    #[test]
    fn rejects_executable_operation_without_snapshot_approval() {
        let mut caps = valid_capabilities();
        caps.operations[0].approval.immutable_snapshot_required = false;
        assert!(
            caps.validate_for_module("demo_module")
                .unwrap_err()
                .to_string()
                .contains("immutable snapshot")
        );
    }

    #[test]
    fn rejects_unsafe_endpoint_paths_and_duplicate_operation_ids() {
        let mut caps = valid_capabilities();
        caps.interface.endpoint_path = "https://example.com/api".to_string();
        assert!(caps.validate_for_module("demo_module").is_err());

        let mut caps = valid_capabilities();
        caps.operations.push(caps.operations[0].clone());
        assert!(
            caps.validate_for_module("demo_module")
                .unwrap_err()
                .to_string()
                .contains("more than once")
        );
    }

    #[test]
    fn accepts_explicit_module_side_staging_declaration() {
        let mut caps = valid_capabilities();
        caps.operations[0]
            .supported_actions
            .push(ModuleOperationAction::Stage);

        caps.validate_for_module("demo_module").unwrap();
    }

    #[test]
    fn accepts_a_read_only_observation_declaration() {
        let mut caps = valid_capabilities();
        caps.observation = Some(ModuleObservationInterface {
            kind: ModuleOperationInterfaceKind::LocalHttp,
            endpoint_path: "/api/module-state".to_string(),
            min_poll_interval_ms: Some(1_000),
        });

        caps.validate_for_module("demo_module").unwrap();
    }

    #[test]
    fn accepts_the_existing_hosted_bridge_for_read_only_observation() {
        let mut caps = valid_capabilities();
        caps.interface = ModuleOperationInterface {
            kind: ModuleOperationInterfaceKind::HostedBridge,
            endpoint_path: "status".to_string(),
        };
        caps.observation = Some(ModuleObservationInterface {
            kind: ModuleOperationInterfaceKind::HostedBridge,
            endpoint_path: "status".to_string(),
            min_poll_interval_ms: Some(1_500),
        });

        caps.validate_for_module("demo_module").unwrap();
    }

    #[test]
    fn rejects_an_unknown_hosted_bridge_channel() {
        let mut caps = valid_capabilities();
        caps.observation = Some(ModuleObservationInterface {
            kind: ModuleOperationInterfaceKind::HostedBridge,
            endpoint_path: "other".to_string(),
            min_poll_interval_ms: Some(1_500),
        });

        assert!(caps.validate_for_module("demo_module").is_err());
    }
}
