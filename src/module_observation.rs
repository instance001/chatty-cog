//! Generic, read-only queries of module-owned live state.
//!
//! Observation reports what a module says is currently true. It does not
//! mutate the module, grant execution authority, or replace its own state.

use std::time::Duration;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

/// Observation is advisory.  A module that fails to answer must not freeze
/// discovery, staging read-back, or the surrounding Cog UI.
const MODULE_OBSERVATION_TRANSPORT_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModuleObservation {
    pub observation_version: String,
    pub module_id: String,
    pub availability: String,
    pub observed_at_unix_ms: u64,
    #[serde(default)]
    pub operation_states: Vec<ModuleObservedOperation>,
    #[serde(default)]
    pub state: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModuleObservedOperation {
    pub operation_id: String,
    pub state: String,
    #[serde(default)]
    pub correlation_ids: Vec<String>,
}

/// Optional common description of a reviewable queue owned by a module.
///
/// This is deliberately observation-only: it lets Cog present a current
/// revision and explain whether user edits need explicit replacement, but the
/// module still decides whether a staging request is acceptable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleReviewableQueueState {
    pub revision: u64,
    pub dirty: bool,
    pub item_count: usize,
}

impl ModuleObservation {
    /// Reads the optional standard queue-state extension without making it a
    /// requirement for legacy or non-queue modules.
    pub fn reviewable_queue_state(&self) -> Option<ModuleReviewableQueueState> {
        serde_json::from_value(self.state.get("reviewable_queue")?.clone()).ok()
    }
}

pub fn query_module_observation(endpoint: &str, expected_module_id: &str) -> Result<ModuleObservation> {
    let endpoint = url::Url::parse(endpoint.trim())
        .map_err(|error| anyhow::anyhow!("invalid resolved module observation endpoint: {error}"))?;
    if endpoint.scheme() != "http" || endpoint.host_str() != Some("127.0.0.1") {
        bail!("resolved module observation endpoint must be loopback http://127.0.0.1");
    }
    if endpoint.query().is_some() || endpoint.fragment().is_some() {
        bail!("resolved module observation endpoint cannot contain a query or fragment");
    }
    let agent = ureq::AgentBuilder::new()
        .timeout(MODULE_OBSERVATION_TRANSPORT_TIMEOUT)
        .build();
    let observation = agent
        .get(endpoint.as_str())
        .call()
        .map_err(|error| anyhow::anyhow!("module observation request failed: {error}"))?
        .into_json::<ModuleObservation>()
        .map_err(|error| anyhow::anyhow!("module observation response was invalid: {error}"))?;
    validate_module_observation(observation, expected_module_id)
}

/// Validates the standard observation envelope independently of transport.
/// Local HTTP and the existing hosted bridge deliberately share these exact
/// module-owned semantics.
pub fn validate_module_observation(
    observation: ModuleObservation,
    expected_module_id: &str,
) -> Result<ModuleObservation> {
    if observation.observation_version != "1.0" {
        bail!("unsupported module observation version '{}'", observation.observation_version);
    }
    if observation.module_id.trim() != expected_module_id.trim() {
        bail!("module observation belongs to '{}' instead of '{}'", observation.module_id, expected_module_id);
    }
    if observation.observed_at_unix_ms == 0 {
        bail!("module observation is missing its observed timestamp");
    }
    Ok(observation)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_minimal_read_only_observation() {
        let value: ModuleObservation = serde_json::from_str(r#"{
          "observation_version":"1.0","module_id":"demo","availability":"ready",
          "observed_at_unix_ms":1,"operation_states":[{"operation_id":"stage","state":"staged","correlation_ids":["job-1"]}],"state":{}
        }"#).unwrap();
        assert_eq!(value.operation_states[0].correlation_ids, ["job-1"]);
    }

    #[test]
    fn validates_the_same_envelope_from_any_declared_transport() {
        let observation: ModuleObservation = serde_json::from_str(r#"{
          "observation_version":"1.0","module_id":"demo","availability":"ready",
          "observed_at_unix_ms":1,"state":{"items":0}
        }"#).unwrap();
        assert_eq!(
            validate_module_observation(observation, "demo").unwrap().availability,
            "ready"
        );
    }

    #[test]
    fn reads_optional_reviewable_queue_state_without_affecting_legacy_state() {
        let observation: ModuleObservation = serde_json::from_str(r#"{
          "observation_version":"1.0","module_id":"demo","availability":"ready",
          "observed_at_unix_ms":1,
          "state":{"reviewable_queue":{"revision":3,"dirty":true,"item_count":2}}
        }"#).unwrap();
        assert_eq!(
            observation.reviewable_queue_state(),
            Some(ModuleReviewableQueueState { revision: 3, dirty: true, item_count: 2 })
        );
    }
}
