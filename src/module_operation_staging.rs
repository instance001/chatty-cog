//! Transport-neutral construction and validation of explicit module staging requests.
//!
//! A valid request is still not authority to execute. It can only be sent after a
//! user selects an explicit Stage action and the accepting module validates it.

use std::time::Duration;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use crate::{
    module_operation_records::{ApprovedOperationSnapshot, HumanApprovalRecord},
    module_operations::{ModuleOperationAction, ModuleOperationCapabilities},
};

pub const MODULE_STAGE_REQUEST_VERSION_V1: &str = "1.0";
/// A module is independently owned code.  A stalled loopback service must not
/// leave Cog's review UI waiting forever for a staging receipt.
const MODULE_STAGE_TRANSPORT_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModuleStageSubmission {
    pub request_version: String,
    pub module_id: String,
    pub operation_id: String,
    pub snapshot: ApprovedOperationSnapshot,
    pub approval: HumanApprovalRecord,
    /// The module's reviewable-queue revision the human reviewed before staging.
    /// `None` is intentionally rejected by modules that require replacement safety.
    #[serde(default)]
    pub expected_module_revision: Option<u64>,
    /// Explicitly acknowledges replacement of a module-owned dirty queue.
    #[serde(default)]
    pub confirm_replace_dirty_queue: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModuleStageReceipt {
    pub staged_job_ids: Vec<String>,
    pub revision: u64,
}

impl ModuleStageSubmission {
    /// Creates a request bound to the exact declared contract and immutable
    /// snapshot. This validates structure only; the module remains responsible
    /// for accepting or rejecting a staging request against its live state.
    pub fn from_approved_snapshot(
        capabilities: &ModuleOperationCapabilities,
        snapshot: ApprovedOperationSnapshot,
        approval: HumanApprovalRecord,
    ) -> Result<Self> {
        capabilities.validate_for_module(&capabilities.module_id)?;
        snapshot.validate_integrity()?;
        approval.verify_binding(&snapshot)?;

        if snapshot.module_id != capabilities.module_id
            || snapshot.contract_version != capabilities.contract_version
        {
            bail!("approved snapshot does not match the declared module contract");
        }
        if snapshot.contract_sha256 != capabilities.contract_sha256()? {
            bail!("approved snapshot is not bound to the current declared contract");
        }
        let operation = capabilities
            .operations
            .iter()
            .find(|operation| operation.operation_id == snapshot.operation_id)
            .ok_or_else(|| anyhow::anyhow!("approved snapshot operation is not declared"))?;
        if !operation
            .supported_actions
            .contains(&ModuleOperationAction::Stage)
        {
            bail!("declared operation does not support explicit module staging");
        }

        Ok(Self {
            request_version: MODULE_STAGE_REQUEST_VERSION_V1.to_string(),
            module_id: snapshot.module_id.clone(),
            operation_id: snapshot.operation_id.clone(),
            snapshot,
            approval,
            expected_module_revision: None,
            confirm_replace_dirty_queue: false,
        })
    }

    pub fn validate_for_capabilities(&self, capabilities: &ModuleOperationCapabilities) -> Result<()> {
        if self.request_version != MODULE_STAGE_REQUEST_VERSION_V1 {
            bail!("unsupported module stage request version '{}'", self.request_version);
        }
        let rebuilt = Self::from_approved_snapshot(
            capabilities,
            self.snapshot.clone(),
            self.approval.clone(),
        )?;
        if self.module_id != rebuilt.module_id || self.operation_id != rebuilt.operation_id {
            bail!("module stage request identity does not match its snapshot");
        }
        Ok(())
    }
}

/// Sends an already validated, explicitly user-triggered staging request.
/// This function does not resolve endpoints, create approvals, or execute work.
pub fn submit_stage_request(
    endpoint: &str,
    submission: &ModuleStageSubmission,
) -> Result<ModuleStageReceipt> {
    let endpoint = url::Url::parse(endpoint.trim()).map_err(|error| {
        anyhow::anyhow!("invalid resolved module stage endpoint: {error}")
    })?;
    if endpoint.scheme() != "http" || endpoint.host_str() != Some("127.0.0.1") {
        bail!("resolved module stage endpoint must be loopback http://127.0.0.1");
    }
    if endpoint.query().is_some() || endpoint.fragment().is_some() {
        bail!("resolved module stage endpoint cannot contain a query or fragment");
    }
    let agent = ureq::AgentBuilder::new()
        .timeout(MODULE_STAGE_TRANSPORT_TIMEOUT)
        .build();
    let response = match agent
        .post(endpoint.as_str())
        .set("Content-Type", "application/json")
        .send_json(serde_json::to_value(submission)?)
    {
        Ok(response) => response,
        Err(ureq::Error::Status(status, response)) => {
            let detail = response
                .into_string()
                .unwrap_or_else(|_| "module returned no readable rejection detail".to_string());
            bail!("module staging request was rejected with HTTP {status}: {detail}");
        }
        Err(error) => bail!("module staging request failed: {error}"),
    };
    response
        .into_json::<ModuleStageReceipt>()
        .map_err(|error| anyhow::anyhow!("module staging response was invalid: {error}"))
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeSet,
        io::{Read, Write},
        net::TcpListener,
        thread,
    };

    use super::*;
    use crate::{
        module_operation_records::{
            MODULE_OPERATION_RECORD_VERSION_V1, OperationProposal, ProposedOperationDisposition,
            ProposedOperationItem, TaskSourceReference,
        },
        module_operations::ModuleOperationCapabilities,
    };

    fn capabilities() -> ModuleOperationCapabilities {
        serde_json::from_str(
            r#"{
              "contract_version":"1.0",
              "module_id":"demo_module",
              "interface":{"kind":"local_http","endpoint_path":"/api/module-operations/stage"},
              "operations":[{
                "operation_id":"stage_demo",
                "display_name":"Stage demo",
                "description":"Stages reviewed inputs without execution.",
                "supported_actions":["stage"],
                "inputs":[{"name":"jobs","value_type":"array","required":true}]
              }]
            }"#,
        )
        .unwrap()
    }

    fn snapshot_and_approval(
        capabilities: &ModuleOperationCapabilities,
    ) -> (ApprovedOperationSnapshot, HumanApprovalRecord) {
        let proposal = OperationProposal {
            record_version: MODULE_OPERATION_RECORD_VERSION_V1.to_string(),
            proposal_id: "proposal-demo".to_string(),
            created_at_unix_ms: 1,
            module_id: "demo_module".to_string(),
            contract_version: "1.0".to_string(),
            operation_id: "stage_demo".to_string(),
            source_refs: vec![
                TaskSourceReference::from_bytes("source-1", "jobs.md", b"prompt").unwrap(),
            ],
            items: vec![ProposedOperationItem {
                item_id: "job-1".to_string(),
                source_ref_id: "source-1".to_string(),
                disposition: ProposedOperationDisposition::Prepared,
                detail: String::new(),
                payload: Some(serde_json::json!({"prompt":"one"})),
            }],
        };
        let snapshot = ApprovedOperationSnapshot::from_proposal(
            &proposal,
            capabilities.contract_sha256().unwrap(),
            &BTreeSet::from(["job-1".to_string()]),
            2,
        )
        .unwrap();
        let approval = HumanApprovalRecord::for_snapshot(&snapshot, "human", 3).unwrap();
        (snapshot, approval)
    }

    #[test]
    fn accepts_a_stage_submission_bound_to_current_contract_and_snapshot() {
        let capabilities = capabilities();
        let (snapshot, approval) = snapshot_and_approval(&capabilities);
        let submission = ModuleStageSubmission::from_approved_snapshot(&capabilities, snapshot, approval)
            .unwrap();

        submission.validate_for_capabilities(&capabilities).unwrap();
    }

    #[test]
    fn rejects_a_snapshot_from_a_different_contract() {
        let capabilities = capabilities();
        let (mut snapshot, approval) = snapshot_and_approval(&capabilities);
        snapshot.contract_sha256 = "0".repeat(64);

        assert!(ModuleStageSubmission::from_approved_snapshot(&capabilities, snapshot, approval).is_err());
    }

    #[test]
    #[ignore = "requires loopback sockets; run explicitly on a desktop host"]
    fn submits_the_approval_bound_envelope_and_reads_a_module_receipt() {
        let declared_capabilities = capabilities();
        let (snapshot, approval) = snapshot_and_approval(&declared_capabilities);
        let mut submission =
            ModuleStageSubmission::from_approved_snapshot(&declared_capabilities, snapshot, approval)
                .unwrap();
        submission.expected_module_revision = Some(4);
        submission.confirm_replace_dirty_queue = true;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!(
            "http://{}/api/module-operations/stage",
            listener.local_addr().unwrap()
        );
        let server_capabilities = declared_capabilities.clone();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut bytes = Vec::new();
            let mut chunk = [0_u8; 1024];
            let header_end = loop {
                let read = stream.read(&mut chunk).unwrap();
                assert!(read > 0);
                bytes.extend_from_slice(&chunk[..read]);
                if let Some(position) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
                    break position + 4;
                }
            };
            let headers = String::from_utf8(bytes[..header_end].to_vec()).unwrap();
            assert!(headers.starts_with("POST /api/module-operations/stage HTTP/1.1\r\n"));
            let content_length = headers
                .lines()
                .find_map(|line| line.strip_prefix("Content-Length: "))
                .unwrap()
                .parse::<usize>()
                .unwrap();
            while bytes.len() - header_end < content_length {
                let read = stream.read(&mut chunk).unwrap();
                assert!(read > 0);
                bytes.extend_from_slice(&chunk[..read]);
            }
            let received: ModuleStageSubmission =
                serde_json::from_slice(&bytes[header_end..header_end + content_length]).unwrap();
            assert_eq!(received.module_id, "demo_module");
            assert_eq!(received.operation_id, "stage_demo");
            assert_eq!(received.expected_module_revision, Some(4));
            assert!(received.confirm_replace_dirty_queue);
            received.validate_for_capabilities(&server_capabilities).unwrap();

            let receipt = b"{\"staged_job_ids\":[\"module-job-1\"],\"revision\":5}";
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
                receipt.len(),
            )
            .unwrap();
            stream.write_all(receipt).unwrap();
        });

        let receipt = submit_stage_request(&endpoint, &submission).unwrap();
        assert_eq!(receipt.staged_job_ids, vec!["module-job-1"]);
        assert_eq!(receipt.revision, 5);
        server.join().unwrap();
    }
}
