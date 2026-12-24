//! Privacy-preserving staged Browser interaction primitives.
//!
//! Proposals are safe to serialize and review. Protected human values are held
//! separately in host memory and intentionally have no serializable form.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum BrowserActionKind { Click, SetText, SelectOption, SetChecked, Expand }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ProposalValue {
    None,
    LlmProposed(String),
    HumanAmended(String),
    /// The proposal records only that a direct human value is required.
    /// Its contents live in `ProtectedInputStore`, never here.
    ProtectedHumanInputRequired,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProposedBrowserAction {
    pub action_id: String,
    pub target_id: String,
    pub kind: BrowserActionKind,
    pub description: String,
    #[serde(default)]
    pub section: String,
    pub value: ProposalValue,
    #[serde(default)]
    pub available_options: Vec<String>,
    #[serde(default)]
    pub desired_checked: Option<bool>,
    #[serde(default)]
    pub current_checked: Option<bool>,
    #[serde(default)]
    pub required: bool,
    pub selected: bool,
    pub eligible_for_batch: bool,
    pub requires_direct_human_operation: bool,
    pub side_effect_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserInteractionProposal {
    pub proposal_id: String,
    pub tab_id: String,
    pub document_url: String,
    /// Hash of the inspected actionable surface used to create this draft.
    /// Execution must refuse a proposal whose live surface no longer matches.
    #[serde(default)]
    pub actionable_fingerprint: String,
    pub actions: Vec<ProposedBrowserAction>,
}

/// A non-persisted value intentionally lacks Serialize, Deserialize, Debug,
/// and Clone. The host may send it directly to an approved browser executor,
/// but must never place it in an artifact, log, prompt, or receipt.
pub struct ProtectedInputStore {
    values: HashMap<String, String>,
    remembered_for_session: HashMap<String, String>,
}

impl ProtectedInputStore {
    pub fn new() -> Self { Self { values: HashMap::new(), remembered_for_session: HashMap::new() } }

    pub fn set_use_once(&mut self, action_id: &str, value: String) {
        self.values.insert(action_id.to_string(), value);
    }

    /// Explicit session-only remembering. It is cleared on app shutdown and is
    /// not a substitute for a future encrypted local credential store.
    pub fn set_remember_for_session(&mut self, action_id: &str, value: String) {
        self.remembered_for_session.insert(action_id.to_string(), value.clone());
        self.values.insert(action_id.to_string(), value);
    }

    pub fn clear_session_remembered(&mut self, action_id: &str) {
        self.remembered_for_session.remove(action_id);
    }

    pub fn has_value(&self, action_id: &str) -> bool {
        self.values.contains_key(action_id) || self.remembered_for_session.contains_key(action_id)
    }

    /// Copies a value only into the short-lived transport assembly path.
    /// Callers must not persist, format, or log the returned value.
    pub fn value_for_ephemeral_delivery(&self, action_id: &str) -> Option<String> {
        self.values
            .get(action_id)
            .cloned()
            .or_else(|| self.remembered_for_session.get(action_id).cloned())
    }

    /// Removes the one-time execution copy. A session-remembered value may be
    /// reintroduced only by explicit in-session consent, never from disk.
    pub fn take_for_execution(&mut self, action_id: &str) -> Option<String> {
        self.values.remove(action_id).or_else(|| self.remembered_for_session.get(action_id).cloned())
    }

    pub fn clear(&mut self) { self.values.clear(); self.remembered_for_session.clear(); }
}

impl Default for ProtectedInputStore { fn default() -> Self { Self::new() } }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageExportDecision { PermitSanitized, Withhold }

/// Protected input taints subsequent page-derived material. Callers should
/// only permit export after a confident, tested sanitizer has cleared it.
pub fn protected_page_export_decision(confidently_sanitized: bool) -> PageExportDecision {
    if confidently_sanitized { PageExportDecision::PermitSanitized } else { PageExportDecision::Withhold }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_value_cannot_enter_serialized_proposal() {
        let sentinel = "do-not-persist-velvet-otter";
        let proposal = BrowserInteractionProposal { proposal_id: "p".into(), tab_id: "t".into(), document_url: "https://example.test".into(), actionable_fingerprint: "surface".into(), actions: vec![ProposedBrowserAction { action_id: "a".into(), target_id: "email".into(), kind: BrowserActionKind::SetText, description: "Enter email".into(), section: "Contact".into(), value: ProposalValue::ProtectedHumanInputRequired, available_options: Vec::new(), desired_checked: None, current_checked: None, required: true, selected: true, eligible_for_batch: true, requires_direct_human_operation: false, side_effect_note: String::new() }] };
        let mut protected = ProtectedInputStore::new();
        protected.set_use_once("a", sentinel.into());
        let serialized = serde_json::to_string(&proposal).unwrap();
        assert!(!serialized.contains(sentinel));
        assert_eq!(protected.take_for_execution("a").as_deref(), Some(sentinel));
        assert!(!protected.has_value("a"));
    }

    #[test]
    fn untrusted_page_export_is_withheld() {
        assert_eq!(protected_page_export_decision(false), PageExportDecision::Withhold);
    }

    #[test]
    fn session_remembering_is_explicit_and_can_be_revoked() {
        let mut protected = ProtectedInputStore::new();
        protected.set_remember_for_session("field", "private-value".into());
        assert_eq!(protected.take_for_execution("field").as_deref(), Some("private-value"));
        assert!(protected.has_value("field"));
        protected.clear_session_remembered("field");
        assert!(!protected.has_value("field"));
    }

    #[test]
    fn clearing_protected_inputs_discards_one_time_and_remembered_values() {
        let mut store = ProtectedInputStore::new();
        store.set_use_once("one", "synthetic-one".into());
        store.set_remember_for_session("two", "synthetic-two".into());
        store.clear();
        assert!(!store.has_value("one"));
        assert!(!store.has_value("two"));
        assert!(store.value_for_ephemeral_delivery("one").is_none());
        assert!(store.value_for_ephemeral_delivery("two").is_none());
    }

    #[test]
    fn controlled_fixture_keeps_sensitive_and_consequential_cases_visible() {
        let fixture = include_str!("../tests/fixtures/browser_interaction_form.html");
        assert!(fixture.contains("<legend>Contact details</legend>"));
        assert!(fixture.contains("type=\"email\""));
        assert!(fixture.contains("type=\"file\""));
        assert!(fixture.contains("type=\"submit\""));
        assert!(fixture.contains("event.preventDefault()"));
    }
}
