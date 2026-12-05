//! Durable, bounded evidence collection for installed-module inspection.
//!
//! The ledger is Cog-owned. A module neither needs to know it exists nor needs
//! to change for inspection to be resumed after a restart.

use std::{collections::BTreeSet, fs, path::{Path, PathBuf}};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::module_operations::ModuleOperationCapabilities;

pub const MODULE_INSPECTION_LEDGER_VERSION: &str = "1.0";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum InspectionClassification { Verified, InspectedUnverified, Unsupported, Unknown }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InspectionTarget { pub target_id: String, pub evidence_path: String, pub kind: String }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InspectionFinding {
    pub target_id: String,
    pub classification: InspectionClassification,
    pub summary: String,
    pub evidence_sha256: String,
    pub recorded_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModuleInspectionLedger {
    pub ledger_version: String,
    pub module_id: String,
    pub source_fingerprint: String,
    pub targets: Vec<InspectionTarget>,
    #[serde(default)] pub findings: Vec<InspectionFinding>,
}

#[derive(Debug, Clone)]
pub struct HandshakeUpgradeDraft {
    pub proposal_path: PathBuf,
    pub integration_kit_path: PathBuf,
}

impl ModuleInspectionLedger {
    pub fn next_target(&self) -> Option<&InspectionTarget> {
        let complete = self.findings.iter().map(|finding| finding.target_id.as_str()).collect::<BTreeSet<_>>();
        self.targets.iter().find(|target| !complete.contains(target.target_id.as_str()))
    }

    pub fn has_finding(&self, target_id: &str) -> bool {
        self.findings.iter().any(|finding| finding.target_id == target_id)
    }
}

pub struct ModuleInspectionStore { root: PathBuf }

pub fn default_inspection_targets(module_dir: &Path) -> Vec<InspectionTarget> {
    [
        ("manifest", "manifest.json", "manifest"),
        ("operation_contract", "operation_capabilities.json", "operation_contract"),
        ("handshake", "HANDSHAKE.md", "handshake"),
        ("runtime_endpoint", "bridge/runtime_endpoint.json", "runtime_endpoint"),
    ]
    .into_iter()
    .filter(|(_, relative, _)| module_dir.join(relative).is_file())
    .map(|(target_id, evidence_path, kind)| InspectionTarget { target_id: target_id.into(), evidence_path: evidence_path.into(), kind: kind.into() })
    .collect()
}

pub fn inspection_source_fingerprint(module_dir: &Path, targets: &[InspectionTarget]) -> Result<String> {
    let mut digest = Sha256::new();
    for target in targets {
        digest.update(target.target_id.as_bytes());
        digest.update(fs::read(module_dir.join(&target.evidence_path)).with_context(|| format!("read inspection evidence {}", target.evidence_path))?);
    }
    Ok(format!("{:x}", digest.finalize()))
}

impl ModuleInspectionStore {
    pub fn under_memory_dir(memory_dir: &Path) -> Self { Self { root: memory_dir.join("module_inspections") } }
    fn ledger_path(&self, module_id: &str) -> PathBuf { self.root.join(module_id).join("ledger.json") }

    pub fn open_or_start(&self, module_id: &str, source_fingerprint: String, targets: Vec<InspectionTarget>) -> Result<ModuleInspectionLedger> {
        let path = self.ledger_path(module_id);
        if let Ok(bytes) = fs::read(&path) {
            let ledger: ModuleInspectionLedger = serde_json::from_slice(&bytes).context("parse module inspection ledger")?;
            if ledger.ledger_version == MODULE_INSPECTION_LEDGER_VERSION && ledger.module_id == module_id && ledger.source_fingerprint == source_fingerprint {
                return Ok(ledger);
            }
        }
        let ledger = ModuleInspectionLedger { ledger_version: MODULE_INSPECTION_LEDGER_VERSION.to_string(), module_id: module_id.to_string(), source_fingerprint, targets, findings: Vec::new() };
        self.save(&ledger)?;
        Ok(ledger)
    }

    pub fn record(&self, ledger: &mut ModuleInspectionLedger, finding: InspectionFinding) -> Result<()> {
        if !ledger.targets.iter().any(|target| target.target_id == finding.target_id) { bail!("inspection finding refers to an unknown target") }
        if ledger.findings.iter().any(|existing| existing.target_id == finding.target_id) { bail!("inspection target was already recorded") }
        ledger.findings.push(finding);
        self.save(ledger)
    }

    /// Records a successful live query separately from file inspection. It is
    /// idempotent for an installed-module fingerprint, so polling cannot
    /// manufacture a growing stream of identical verification findings.
    pub fn record_live_observation(&self, ledger: &mut ModuleInspectionLedger, finding: InspectionFinding) -> Result<bool> {
        if ledger.findings.iter().any(|existing| existing.target_id == "live_observation") {
            return Ok(false);
        }
        ledger.targets.push(InspectionTarget {
            target_id: "live_observation".to_string(),
            evidence_path: "live://declared-observation-endpoint".to_string(),
            kind: "live_observation".to_string(),
        });
        self.record(ledger, finding)?;
        Ok(true)
    }

    fn save(&self, ledger: &ModuleInspectionLedger) -> Result<()> {
        let path = self.ledger_path(&ledger.module_id);
        let parent = path.parent().expect("ledger has parent");
        fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
        let bytes = serde_json::to_vec_pretty(ledger)?;
        let temp = path.with_extension("json.tmp");
        fs::write(&temp, bytes).with_context(|| format!("write {}", temp.display()))?;
        fs::rename(&temp, &path).with_context(|| format!("replace {}", path.display()))
    }

    pub fn write_generated_docs(
        &self,
        ledger: &ModuleInspectionLedger,
        display_name: &str,
        capabilities: Option<&ModuleOperationCapabilities>,
    ) -> Result<(PathBuf, PathBuf)> {
        let directory = self.root.join(&ledger.module_id);
        fs::create_dir_all(&directory)?;
        let manual_path = directory.join("module.md");
        let guide_path = directory.join("quick-use.md");
        let mut manual = format!("# {display_name} module manual\n\n## module.identity\n\nModule ID: `{}`. This manual is generated and owned by Chatty-Cog. It describes declared and inspected evidence; it does not grant execution authority.\n\n", ledger.module_id);
        manual.push_str("## module.inspection\n\n");
        for finding in &ledger.findings {
            manual.push_str(&format!("- `{}`: {:?}. {} Evidence fingerprint: `{}`.\n", finding.target_id, finding.classification, finding.summary, finding.evidence_sha256));
        }
        if let Some(capabilities) = capabilities {
            manual.push_str("\n## module.operations\n\n");
            for operation in &capabilities.operations {
                manual.push_str(&format!("### module.operations.{}\n\n{}\n\nDeclared actions: {}. Inputs: {}. Outputs: {}. Live acceptance and parameter values must be queried from the module.\n\n", operation.operation_id, operation.description, operation.supported_actions.iter().map(|action| format!("{action:?}").to_lowercase()).collect::<Vec<_>>().join(", "), operation.inputs.iter().map(|input| input.name.as_str()).collect::<Vec<_>>().join(", "), operation.outputs.iter().map(|output| output.name.as_str()).collect::<Vec<_>>().join(", ")));
            }
        }
        let mut guide = format!("# {display_name} quick use\n\nInstalled module `{}`. This guide is Cog-owned and descriptive; the module's live contract and validation remain authoritative.\n\n", ledger.module_id);
        if let Some(capabilities) = capabilities {
            guide.push_str("## Declared capabilities\n\n");
            for operation in &capabilities.operations {
                guide.push_str(&format!("- {} → [details](module.md#moduleoperations{})\n", operation.display_name, operation.operation_id.replace('_', "")));
            }
        }
        guide.push_str("\n## Inspection status\n\n");
        guide.push_str(&format!("{} of {} bounded evidence items recorded. See [inspection details](module.md#moduleinspection).\n", ledger.findings.len(), ledger.targets.len()));
        fs::write(&manual_path, manual)?;
        fs::write(&guide_path, guide)?;
        Ok((guide_path, manual_path))
    }

    /// Drafts a *Cog-owned* upgrade proposal for a legacy handshake module.
    ///
    /// This deliberately does not write `operation_capabilities.json` into the
    /// module. Inspection can establish files and declared prose, not a live
    /// endpoint or a module's validation/execution boundaries. A human or the
    /// module owner must review and implement those missing declarations.
    pub fn write_handshake_upgrade_proposal(
        &self,
        ledger: &ModuleInspectionLedger,
        display_name: &str,
    ) -> Result<HandshakeUpgradeDraft> {
        if !ledger.has_finding("manifest") || !ledger.has_finding("handshake") {
            bail!("inspect the manifest and HANDSHAKE.md before drafting an upgrade proposal");
        }
        let directory = self.root.join(&ledger.module_id);
        fs::create_dir_all(&directory)?;
        let proposal_path = directory.join("handshake-upgrade-proposal.json");
        let evidence = ledger
            .findings
            .iter()
            .map(|finding| {
                serde_json::json!({
                    "target_id": finding.target_id,
                    "classification": finding.classification,
                    "evidence_sha256": finding.evidence_sha256,
                })
            })
            .collect::<Vec<_>>();
        let proposal = serde_json::json!({
            "proposal_version": "1.0",
            "proposal_kind": "cog_handshake_upgrade",
            "status": "draft_only_not_installed",
            "module_id": ledger.module_id,
            "display_name": display_name,
            "source_fingerprint": ledger.source_fingerprint,
            "evidence": evidence,
            "known_compatibility": {
                "connect": true,
                "local_preparation": true,
                "module_side_staging": false,
                "module_state_observation": false,
                "execution_authority": false
            },
            "operation_contract_template": {
                "contract_version": "1.0",
                "module_id": ledger.module_id,
                "documentation_path": "HANDSHAKE.md",
                "interface": {
                    "kind": "local_http",
                    "endpoint_path": "REQUIRES_MODULE_OWNER_DECISION"
                },
                "observation": "OPTIONAL_REQUIRES_MODULE_OWNER_DECISION",
                "operations": "REQUIRES_MODULE_OWNER_DECLARATIONS"
            },
            "required_before_adoption": [
                "The module owner implements and validates a live local interface.",
                "The module owner declares only functions it actually supports.",
                "Any executable operation requires human approval and immutable snapshot validation.",
                "The reviewed declaration is installed as operation_capabilities.json by the module owner, then rediscovered by Cog."
            ]
        });
        let bytes = serde_json::to_vec_pretty(&proposal)?;
        let temporary_path = proposal_path.with_extension("json.tmp");
        fs::write(&temporary_path, bytes)
            .with_context(|| format!("write {}", temporary_path.display()))?;
        fs::rename(&temporary_path, &proposal_path)
            .with_context(|| format!("replace {}", proposal_path.display()))?;
        let integration_kit_path = self.write_module_integration_kit(ledger, display_name)?;
        Ok(HandshakeUpgradeDraft {
            proposal_path,
            integration_kit_path,
        })
    }

    /// Writes a Cog-owned, transport-specific adoption kit alongside a legacy
    /// handshake proposal. The templates are deliberately valid but inert:
    /// they advertise only read-only `status`, and still require the module
    /// owner to implement the corresponding transport before installation.
    fn write_module_integration_kit(
        &self,
        ledger: &ModuleInspectionLedger,
        display_name: &str,
    ) -> Result<PathBuf> {
        let directory = self.root.join(&ledger.module_id).join("integration-kit");
        fs::create_dir_all(&directory)?;
        let status_operation = serde_json::json!({
            "operation_id": "status",
            "display_name": "Read module status",
            "description": "Reports module-owned current state. This operation is read-only.",
            "supported_actions": ["status"],
            "outputs": [{
                "name": "state",
                "value_type": "object",
                "description": "Module-owned observable state."
            }]
        });
        let local_http = serde_json::json!({
            "contract_version": "1.0",
            "module_id": ledger.module_id,
            "documentation_path": "HANDSHAKE.md",
            "interface": { "kind": "local_http", "endpoint_path": "/api/module-operations" },
            "observation": { "kind": "local_http", "endpoint_path": "/api/module-state", "min_poll_interval_ms": 1500 },
            "operations": [status_operation.clone()]
        });
        let hosted_bridge = serde_json::json!({
            "contract_version": "1.0",
            "module_id": ledger.module_id,
            "documentation_path": "HANDSHAKE.md",
            "interface": { "kind": "hosted_bridge", "endpoint_path": "status" },
            "observation": { "kind": "hosted_bridge", "endpoint_path": "status", "min_poll_interval_ms": 1500 },
            "operations": [status_operation]
        });
        let local_http_staging = serde_json::json!({
            "contract_version": "1.0",
            "module_id": ledger.module_id,
            "documentation_path": "HANDSHAKE.md",
            "interface": { "kind": "local_http", "endpoint_path": "/api/module-operations/stage" },
            "observation": { "kind": "local_http", "endpoint_path": "/api/module-state", "min_poll_interval_ms": 1500 },
            "operations": [{
                "operation_id": "stage_reviewable_queue",
                "display_name": "Stage reviewable queue",
                "description": "Validates and stages module-owned reviewable inputs without execution.",
                "supported_actions": ["stage"],
                "inputs": [{ "name": "jobs", "value_type": "array", "required": true, "description": "Module-specific reviewed inputs." }],
                "outputs": [{ "name": "staged_job_ids", "value_type": "array", "description": "Module-owned staged input identifiers." }, { "name": "revision", "value_type": "integer", "description": "The new module-owned queue revision." }],
                "approval": { "required": true, "immutable_snapshot_required": true }
            }]
        });
        fs::write(
            directory.join("operation_capabilities.local_http.json"),
            serde_json::to_vec_pretty(&local_http)?,
        )?;
        fs::write(
            directory.join("operation_capabilities.hosted_bridge.json"),
            serde_json::to_vec_pretty(&hosted_bridge)?,
        )?;
        fs::write(
            directory.join("operation_capabilities.local_http.staging.json"),
            serde_json::to_vec_pretty(&local_http_staging)?,
        )?;
        let readme_path = directory.join("README.md");
        let readme = format!(
            "# {display_name} integration kit\n\nThis kit is generated and owned by Chatty-Cog from inspected evidence fingerprint `{}`. It is a review aid, not an installed capability declaration.\n\n## Choose one transport\n\n- `operation_capabilities.local_http.json`: use only if the module owns a loopback HTTP service and implements `/api/module-state`.\n- `operation_capabilities.hosted_bridge.json`: use only for a hosted webview that publishes the standard observation envelope through the existing `chattyCogBridge.updateStatus` status channel.\n\nCopy the reviewed choice to the module root as `operation_capabilities.json` only after the module owner has implemented and tested it. Never install both.\n\n## Optional module-owned staging\n\n`operation_capabilities.local_http.staging.json` is a separate review-only scaffold for a module that already owns a loopback service. It is not suitable for hosted-bridge-only modules and must not be installed until the module implements all of the following:\n\n1. A module-owned `POST /api/module-operations/stage` endpoint.\n2. Validation of request version, module and operation identity, the live installed contract hash, the canonical immutable snapshot hash, and approval binding.\n3. Validation of every job before changing its own reviewable queue, with all-or-nothing replacement.\n4. A current queue revision check and rejection of dirty user-edited queues unless the request explicitly confirms replacement.\n5. A read-only `GET /api/module-state` response that reports queue revision, dirty state, and the staged operation result.\n\nStaging prepares reviewable inputs only. It never calls the module's execution control.\n\n## Standard observation envelope\n\n```json\n{{\n  \"observation_version\": \"1.0\",\n  \"module_id\": \"{}\",\n  \"availability\": \"ready\",\n  \"observed_at_unix_ms\": 1730000000000,\n  \"operation_states\": [{{ \"operation_id\": \"status\", \"state\": \"reported\" }}],\n  \"state\": {{}}\n}}\n```\n\n## Module-owner checklist\n\n1. Keep `HANDSHAKE.md`; legacy context remains supported.\n2. Declare only interfaces and operations the module implements and validates itself.\n3. Start with read-only `status`; do not declare staging or execution speculatively.\n4. For every executable operation, require human approval and validate the immutable approved snapshot at execution time.\n5. Restart Cog, rescan modules, and verify the selector says `operation contract declared`.\n\n## Compatibility verification\n\nFrom the Chatty-Cog repository after integrating the reviewed declaration:\n\n```powershell\ncargo test module_ --offline\n```\n\nThen connect the module and verify `Live state` is present. A contract file alone is never authority; the module must publish a valid live observation through its declared transport.\n",
            ledger.source_fingerprint, ledger.module_id
        );
        fs::write(&readme_path, readme)?;
        Ok(readme_path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        module_operation_records::{
            ApprovedOperationSnapshot, HumanApprovalRecord, OperationProposal,
            ProposedOperationDisposition, ProposedOperationItem, TaskSourceReference,
            MODULE_OPERATION_RECORD_VERSION_V1,
        },
        module_operation_staging::ModuleStageSubmission,
    };
    #[test]
    fn resumes_completed_findings_and_selects_only_the_next_target() {
        let root = std::env::temp_dir().join(format!("chatty-inspection-{}", std::process::id()));
        let store = ModuleInspectionStore::under_memory_dir(&root);
        let targets = vec![InspectionTarget { target_id: "manifest".into(), evidence_path: "module.json".into(), kind: "manifest".into() }, InspectionTarget { target_id: "contract".into(), evidence_path: "operation_capabilities.json".into(), kind: "contract".into() }];
        let mut ledger = store.open_or_start("demo", "abc".into(), targets.clone()).unwrap();
        store.record(&mut ledger, InspectionFinding { target_id: "manifest".into(), classification: InspectionClassification::InspectedUnverified, summary: "read".into(), evidence_sha256: "x".into(), recorded_at_unix_ms: 1 }).unwrap();
        let resumed = store.open_or_start("demo", "abc".into(), targets).unwrap();
        assert_eq!(resumed.findings.len(), 1);
        assert_eq!(resumed.next_target().unwrap().target_id, "contract");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn records_live_verification_once_per_source_fingerprint() {
        let root = std::env::temp_dir().join(format!("chatty-live-observation-{}", std::process::id()));
        let store = ModuleInspectionStore::under_memory_dir(&root);
        let mut ledger = store.open_or_start("demo", "abc".into(), Vec::new()).unwrap();
        let finding = || InspectionFinding { target_id: "live_observation".into(), classification: InspectionClassification::Verified, summary: "queried".into(), evidence_sha256: "x".into(), recorded_at_unix_ms: 1 };
        assert!(store.record_live_observation(&mut ledger, finding()).unwrap());
        assert!(!store.record_live_observation(&mut ledger, finding()).unwrap());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn drafts_handshake_upgrade_outside_the_module_and_requires_inspected_evidence() {
        let root = std::env::temp_dir().join(format!("chatty-handshake-upgrade-{}", std::process::id()));
        let module_dir = root.join("module");
        fs::create_dir_all(&module_dir).unwrap();
        fs::write(module_dir.join("manifest.json"), "manifest").unwrap();
        fs::write(module_dir.join("HANDSHAKE.md"), "handshake").unwrap();
        let store = ModuleInspectionStore::under_memory_dir(&root);
        let targets = default_inspection_targets(&module_dir);
        let mut ledger = store.open_or_start("legacy_tool", "source-a".into(), targets).unwrap();
        assert!(store.write_handshake_upgrade_proposal(&ledger, "Legacy tool").is_err());
        for target_id in ["manifest", "handshake"] {
            store.record(&mut ledger, InspectionFinding {
                target_id: target_id.into(),
                classification: InspectionClassification::InspectedUnverified,
                summary: "read".into(),
                evidence_sha256: target_id.into(),
                recorded_at_unix_ms: 1,
            }).unwrap();
        }
        let draft = store.write_handshake_upgrade_proposal(&ledger, "Legacy tool").unwrap();
        let proposal: serde_json::Value = serde_json::from_slice(&fs::read(&draft.proposal_path).unwrap()).unwrap();
        assert_eq!(proposal["status"], "draft_only_not_installed");
        assert_eq!(proposal["known_compatibility"]["module_side_staging"], false);
        assert!(draft.integration_kit_path.is_file());
        let kit_dir = draft.integration_kit_path.parent().unwrap();
        assert!(kit_dir.join("operation_capabilities.local_http.json").is_file());
        assert!(kit_dir.join("operation_capabilities.hosted_bridge.json").is_file());
        let staging_contract: ModuleOperationCapabilities = serde_json::from_slice(
            &fs::read(kit_dir.join("operation_capabilities.local_http.staging.json")).unwrap(),
        )
        .unwrap();
        staging_contract.validate_for_module("legacy_tool").unwrap();
        let proposal = OperationProposal {
            record_version: MODULE_OPERATION_RECORD_VERSION_V1.to_string(),
            proposal_id: "proposal-staging-template".to_string(),
            created_at_unix_ms: 1,
            module_id: "legacy_tool".to_string(),
            contract_version: staging_contract.contract_version.clone(),
            operation_id: "stage_reviewable_queue".to_string(),
            source_refs: vec![
                TaskSourceReference::from_bytes("source-1", "task.md", b"reviewed jobs")
                    .unwrap(),
            ],
            items: vec![ProposedOperationItem {
                item_id: "job-1".to_string(),
                source_ref_id: "source-1".to_string(),
                disposition: ProposedOperationDisposition::Prepared,
                detail: String::new(),
                payload: Some(serde_json::json!({"prompt":"review-only"})),
            }],
        };
        let snapshot = ApprovedOperationSnapshot::from_proposal(
            &proposal,
            staging_contract.contract_sha256().unwrap(),
            &BTreeSet::from(["job-1".to_string()]),
            2,
        )
        .unwrap();
        let approval = HumanApprovalRecord::for_snapshot(&snapshot, "human", 3).unwrap();
        ModuleStageSubmission::from_approved_snapshot(&staging_contract, snapshot, approval)
            .unwrap()
            .validate_for_capabilities(&staging_contract)
            .unwrap();
        assert!(!module_dir.join("operation_capabilities.json").exists());
        let _ = fs::remove_dir_all(root);
    }
}
