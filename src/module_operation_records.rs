//! Durable, non-executing records for the governed module-operation lifecycle.
//!
//! These records preserve a proposal, an immutable approval-bound snapshot, and
//! a human approval receipt. They intentionally do not provide authority to
//! invoke a module: accepting modules must validate the snapshot and approval
//! binding themselves when an invocation protocol is introduced.

use std::collections::{BTreeSet, HashSet};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const MODULE_OPERATION_RECORD_VERSION_V1: &str = "1.0";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskSourceReference {
    pub source_ref_id: String,
    pub sandbox_relative_path: String,
    pub content_sha256: String,
}

impl TaskSourceReference {
    pub fn from_bytes(
        source_ref_id: impl Into<String>,
        path: impl Into<String>,
        bytes: &[u8],
    ) -> Result<Self> {
        let reference = Self {
            source_ref_id: source_ref_id.into(),
            sandbox_relative_path: path.into(),
            content_sha256: sha256_digest(bytes),
        };
        reference.validate()?;
        Ok(reference)
    }

    fn validate(&self) -> Result<()> {
        if !is_safe_identifier(&self.source_ref_id) {
            bail!("source_ref_id '{}' is invalid", self.source_ref_id);
        }
        validate_sandbox_relative_path(&self.sandbox_relative_path)?;
        validate_sha256(&self.content_sha256, "source content")
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProposedOperationDisposition {
    Prepared,
    Unsupported,
    Ambiguous,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProposedOperationItem {
    pub item_id: String,
    pub source_ref_id: String,
    pub disposition: ProposedOperationDisposition,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub payload: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OperationProposal {
    pub record_version: String,
    pub proposal_id: String,
    pub created_at_unix_ms: u64,
    pub module_id: String,
    pub contract_version: String,
    pub operation_id: String,
    pub source_refs: Vec<TaskSourceReference>,
    pub items: Vec<ProposedOperationItem>,
}

impl OperationProposal {
    pub fn validate(&self) -> Result<()> {
        validate_record_version(&self.record_version)?;
        if !is_safe_identifier(&self.proposal_id)
            || !is_safe_identifier(&self.module_id)
            || !is_safe_identifier(&self.operation_id)
        {
            bail!("proposal identifiers must use lowercase letters, digits, '_' or '-'");
        }
        if self.contract_version.trim().is_empty() {
            bail!("proposal contract_version cannot be empty");
        }
        if self.source_refs.is_empty() || self.items.is_empty() {
            bail!("proposal must contain source references and item dispositions");
        }

        let mut refs = HashSet::new();
        for source in &self.source_refs {
            source.validate()?;
            if !refs.insert(source.source_ref_id.as_str()) {
                bail!(
                    "proposal declares duplicate source_ref_id '{}'",
                    source.source_ref_id
                );
            }
        }

        let mut items = HashSet::new();
        for item in &self.items {
            if !is_safe_identifier(&item.item_id) {
                bail!("proposal item_id '{}' is invalid", item.item_id);
            }
            if !items.insert(item.item_id.as_str()) {
                bail!("proposal declares duplicate item_id '{}'", item.item_id);
            }
            if !refs.contains(item.source_ref_id.as_str()) {
                bail!(
                    "proposal item '{}' refers to an unknown source reference",
                    item.item_id
                );
            }
            match item.disposition {
                ProposedOperationDisposition::Prepared if item.payload.is_none() => {
                    bail!("prepared proposal item '{}' needs a payload", item.item_id)
                }
                ProposedOperationDisposition::Prepared => {}
                _ if item.payload.is_some() => {
                    bail!(
                        "non-prepared proposal item '{}' cannot carry a payload",
                        item.item_id
                    )
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub fn prepared_item_ids(&self) -> BTreeSet<String> {
        self.items
            .iter()
            .filter(|item| item.disposition == ProposedOperationDisposition::Prepared)
            .map(|item| item.item_id.clone())
            .collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovedOperationJob {
    pub item_id: String,
    pub source_ref_id: String,
    pub payload: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovedOperationSnapshot {
    pub record_version: String,
    pub snapshot_id: String,
    pub created_at_unix_ms: u64,
    pub proposal_id: String,
    pub module_id: String,
    pub contract_version: String,
    pub contract_sha256: String,
    pub operation_id: String,
    pub source_refs: Vec<TaskSourceReference>,
    pub jobs: Vec<ApprovedOperationJob>,
    pub snapshot_sha256: String,
}

impl ApprovedOperationSnapshot {
    pub fn from_proposal(
        proposal: &OperationProposal,
        contract_sha256: impl Into<String>,
        selected_item_ids: &BTreeSet<String>,
        created_at_unix_ms: u64,
    ) -> Result<Self> {
        proposal.validate()?;
        let contract_sha256 = contract_sha256.into();
        validate_sha256(&contract_sha256, "contract")?;
        let expected_ids = proposal.prepared_item_ids();
        if expected_ids.is_empty() {
            bail!("proposal has no prepared items to snapshot");
        }
        if selected_item_ids != &expected_ids {
            bail!("approved snapshot must include exactly every prepared proposal item");
        }
        let jobs = proposal
            .items
            .iter()
            .filter(|item| item.disposition == ProposedOperationDisposition::Prepared)
            .map(|item| ApprovedOperationJob {
                item_id: item.item_id.clone(),
                source_ref_id: item.source_ref_id.clone(),
                payload: item
                    .payload
                    .clone()
                    .expect("validated prepared proposal item"),
            })
            .collect();
        let mut snapshot = Self {
            record_version: MODULE_OPERATION_RECORD_VERSION_V1.to_string(),
            snapshot_id: String::new(),
            created_at_unix_ms,
            proposal_id: proposal.proposal_id.clone(),
            module_id: proposal.module_id.clone(),
            contract_version: proposal.contract_version.clone(),
            contract_sha256,
            operation_id: proposal.operation_id.clone(),
            source_refs: proposal.source_refs.clone(),
            jobs,
            snapshot_sha256: String::new(),
        };
        let digest = snapshot.recompute_digest()?;
        snapshot.snapshot_id = format!("snapshot-{}", &digest[..16]);
        snapshot.snapshot_sha256 = snapshot.recompute_digest()?;
        snapshot.validate_integrity()?;
        Ok(snapshot)
    }

    pub fn validate_integrity(&self) -> Result<()> {
        validate_record_version(&self.record_version)?;
        if !is_safe_identifier(&self.proposal_id)
            || !is_safe_identifier(&self.module_id)
            || !is_safe_identifier(&self.operation_id)
            || !self.snapshot_id.starts_with("snapshot-")
        {
            bail!("snapshot identifiers are invalid");
        }
        validate_sha256(&self.contract_sha256, "contract")?;
        validate_sha256(&self.snapshot_sha256, "snapshot")?;
        if self.jobs.is_empty() {
            bail!("approved snapshot must contain at least one job");
        }
        let mut source_ids = HashSet::new();
        for source in &self.source_refs {
            source.validate()?;
            if !source_ids.insert(source.source_ref_id.as_str()) {
                bail!(
                    "approved snapshot declares duplicate source_ref_id '{}'",
                    source.source_ref_id
                );
            }
        }
        let mut job_ids = HashSet::new();
        for job in &self.jobs {
            if !is_safe_identifier(&job.item_id) || !source_ids.contains(job.source_ref_id.as_str())
            {
                bail!("approved snapshot has an invalid job binding");
            }
            if !job_ids.insert(job.item_id.as_str()) {
                bail!("approved snapshot declares duplicate job '{}", job.item_id);
            }
        }
        let expected_digest = self.recompute_digest()?;
        if self.snapshot_sha256 != expected_digest {
            bail!("approved snapshot digest does not match its canonical contents");
        }
        if self.snapshot_id != format!("snapshot-{}", &self.snapshot_sha256[..16]) {
            bail!("approved snapshot ID does not match its digest");
        }
        Ok(())
    }

    pub fn canonical_bytes(&self) -> Result<Vec<u8>> {
        let mut value = serde_json::to_value(self).context("serialize operation snapshot")?;
        let object = value
            .as_object_mut()
            .context("snapshot must serialize as an object")?;
        object.insert(
            "snapshot_id".to_string(),
            serde_json::Value::String(String::new()),
        );
        object.insert(
            "snapshot_sha256".to_string(),
            serde_json::Value::String(String::new()),
        );
        canonical_json_bytes(&value)
    }

    fn recompute_digest(&self) -> Result<String> {
        Ok(sha256_digest(&self.canonical_bytes()?))
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalState {
    Approved,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HumanApprovalRecord {
    pub record_version: String,
    pub approval_id: String,
    pub state: ApprovalState,
    pub approved_at_unix_ms: u64,
    pub approved_by: String,
    pub snapshot_id: String,
    pub snapshot_sha256: String,
}

impl HumanApprovalRecord {
    pub fn for_snapshot(
        snapshot: &ApprovedOperationSnapshot,
        approved_by: impl Into<String>,
        approved_at_unix_ms: u64,
    ) -> Result<Self> {
        snapshot.validate_integrity()?;
        let approved_by = approved_by.into();
        if approved_by.trim().is_empty() {
            bail!("approved_by cannot be empty");
        }
        Ok(Self {
            record_version: MODULE_OPERATION_RECORD_VERSION_V1.to_string(),
            approval_id: format!("approval-{}", &snapshot.snapshot_sha256[..16]),
            state: ApprovalState::Approved,
            approved_at_unix_ms,
            approved_by,
            snapshot_id: snapshot.snapshot_id.clone(),
            snapshot_sha256: snapshot.snapshot_sha256.clone(),
        })
    }

    /// Verifies only structural binding to an immutable snapshot.
    /// This is not an invocation authorization decision and must not be used as one.
    pub fn verify_binding(&self, snapshot: &ApprovedOperationSnapshot) -> Result<()> {
        snapshot.validate_integrity()?;
        validate_record_version(&self.record_version)?;
        if self.state != ApprovalState::Approved
            || self.approved_by.trim().is_empty()
            || self.approval_id != format!("approval-{}", &snapshot.snapshot_sha256[..16])
            || self.snapshot_id != snapshot.snapshot_id
            || self.snapshot_sha256 != snapshot.snapshot_sha256
        {
            bail!("approval record does not bind to the exact immutable snapshot");
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct ModuleOperationRecordStore {
    pub root: PathBuf,
}

impl ModuleOperationRecordStore {
    pub fn under_memory_dir(memory_dir: impl AsRef<Path>) -> Self {
        Self {
            root: memory_dir.as_ref().join("module_operations"),
        }
    }

    pub fn persist_proposal(&self, proposal: &OperationProposal) -> Result<PathBuf> {
        proposal.validate()?;
        self.persist_immutable("proposals", &proposal.proposal_id, proposal)
    }

    pub fn persist_snapshot(&self, snapshot: &ApprovedOperationSnapshot) -> Result<PathBuf> {
        snapshot.validate_integrity()?;
        self.persist_immutable("snapshots", &snapshot.snapshot_id, snapshot)
    }

    pub fn persist_approval(
        &self,
        approval: &HumanApprovalRecord,
        snapshot: &ApprovedOperationSnapshot,
    ) -> Result<PathBuf> {
        approval.verify_binding(snapshot)?;
        self.persist_immutable("approvals", &approval.approval_id, approval)
    }

    pub fn load_snapshot(&self, snapshot_id: &str) -> Result<ApprovedOperationSnapshot> {
        let snapshot: ApprovedOperationSnapshot = self.read_record("snapshots", snapshot_id)?;
        snapshot.validate_integrity()?;
        Ok(snapshot)
    }

    pub fn load_approval(
        &self,
        approval_id: &str,
        snapshot: &ApprovedOperationSnapshot,
    ) -> Result<HumanApprovalRecord> {
        let approval: HumanApprovalRecord = self.read_record("approvals", approval_id)?;
        approval.verify_binding(snapshot)?;
        Ok(approval)
    }

    fn persist_immutable<T: Serialize>(
        &self,
        bucket: &str,
        record_id: &str,
        record: &T,
    ) -> Result<PathBuf> {
        if !is_safe_identifier(record_id) {
            bail!("record ID '{}' is invalid", record_id);
        }
        let directory = self.root.join(bucket);
        std::fs::create_dir_all(&directory)
            .with_context(|| format!("create {}", directory.display()))?;
        let path = directory.join(format!("{record_id}.json"));
        let bytes = canonical_json_bytes(
            &serde_json::to_value(record).context("serialize operation record")?,
        )?;
        write_immutable_file(&path, &bytes)?;
        Ok(path)
    }

    fn read_record<T: for<'de> Deserialize<'de>>(
        &self,
        bucket: &str,
        record_id: &str,
    ) -> Result<T> {
        if !is_safe_identifier(record_id) {
            bail!("record ID '{}' is invalid", record_id);
        }
        let path = self.root.join(bucket).join(format!("{record_id}.json"));
        let bytes = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        serde_json::from_slice(&bytes).with_context(|| format!("parse {}", path.display()))
    }
}

fn write_immutable_file(path: &Path, bytes: &[u8]) -> Result<()> {
    if path.exists() {
        let existing = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
        if existing == bytes {
            return Ok(());
        }
        bail!(
            "refusing to overwrite immutable operation record {}",
            path.display()
        );
    }
    let temporary = path.with_extension(format!(
        "{}.{}.tmp",
        path.extension()
            .and_then(|value| value.to_str())
            .unwrap_or("record"),
        std::process::id()
    ));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    let mut file = options
        .open(&temporary)
        .with_context(|| format!("create {}", temporary.display()))?;
    file.write_all(bytes)
        .with_context(|| format!("write {}", path.display()))?;
    file.sync_all()
        .with_context(|| format!("sync {}", path.display()))?;
    drop(file);
    match std::fs::hard_link(&temporary, path) {
        Ok(()) => {
            std::fs::remove_file(&temporary)
                .with_context(|| format!("remove {}", temporary.display()))?;
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            std::fs::remove_file(&temporary).ok();
            let existing =
                std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
            if existing == bytes {
                Ok(())
            } else {
                bail!(
                    "refusing to overwrite immutable operation record {}",
                    path.display()
                );
            }
        }
        // Some Windows volumes and app containers deny hard links outright.
        // Reserve the final name with CREATE_NEW in that case: this preserves
        // the no-overwrite invariant even though the optimized atomic-link
        // commit path is unavailable.
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            std::fs::remove_file(&temporary).ok();
            write_exclusive_immutable_file(path, bytes)
        }
        Err(error) => {
            std::fs::remove_file(&temporary).ok();
            Err(error).with_context(|| format!("commit immutable record {}", path.display()))
        }
    }
}

fn write_exclusive_immutable_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    match options.open(path) {
        Ok(mut file) => {
            if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
                drop(file);
                std::fs::remove_file(path).ok();
                return Err(error).with_context(|| format!("write {}", path.display()));
            }
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            let existing =
                std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
            if existing == bytes {
                Ok(())
            } else {
                bail!(
                    "refusing to overwrite immutable operation record {}",
                    path.display()
                );
            }
        }
        Err(error) => Err(error).with_context(|| format!("create {}", path.display())),
    }
}

fn canonical_json_bytes(value: &serde_json::Value) -> Result<Vec<u8>> {
    serde_json::to_vec(&canonicalize_json(value)).context("serialize canonical JSON")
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

fn validate_record_version(version: &str) -> Result<()> {
    if version != MODULE_OPERATION_RECORD_VERSION_V1 {
        bail!("unsupported module operation record version '{version}'");
    }
    Ok(())
}

fn validate_sandbox_relative_path(path: &str) -> Result<()> {
    let path = path.trim();
    if path.is_empty() || path.starts_with('/') || path.starts_with('\\') || path.contains("..") {
        bail!("task source must use a non-empty sandbox-relative path");
    }
    Ok(())
}

fn validate_sha256(value: &str, label: &str) -> Result<()> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        bail!("{label} SHA-256 digest is invalid");
    }
    Ok(())
}

fn is_safe_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_' || byte == b'-'
        })
}

pub fn sha256_digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    fn proposal() -> OperationProposal {
        OperationProposal {
            record_version: MODULE_OPERATION_RECORD_VERSION_V1.to_string(),
            proposal_id: "proposal-demo".to_string(),
            created_at_unix_ms: 10,
            module_id: "demo_module".to_string(),
            contract_version: "1.0".to_string(),
            operation_id: "prepare_demo".to_string(),
            source_refs: vec![
                TaskSourceReference::from_bytes("source-1", "jobs.md", b"one\ntwo").unwrap(),
            ],
            items: vec![
                ProposedOperationItem {
                    item_id: "job-1".to_string(),
                    source_ref_id: "source-1".to_string(),
                    disposition: ProposedOperationDisposition::Prepared,
                    detail: String::new(),
                    payload: Some(serde_json::json!({"prompt":"one"})),
                },
                ProposedOperationItem {
                    item_id: "job-2".to_string(),
                    source_ref_id: "source-1".to_string(),
                    disposition: ProposedOperationDisposition::Ambiguous,
                    detail: "missing model".to_string(),
                    payload: None,
                },
            ],
        }
    }

    fn contract_digest() -> String {
        sha256_digest(b"declared contract")
    }

    fn snapshot() -> ApprovedOperationSnapshot {
        let proposal = proposal();
        ApprovedOperationSnapshot::from_proposal(
            &proposal,
            contract_digest(),
            &proposal.prepared_item_ids(),
            20,
        )
        .unwrap()
    }

    fn temporary_store() -> (ModuleOperationRecordStore, PathBuf) {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "chattycog-operation-record-test-{}-{unique}",
            std::process::id()
        ));
        (ModuleOperationRecordStore::under_memory_dir(&root), root)
    }

    #[test]
    fn snapshot_requires_every_prepared_item_and_preserves_unresolved_dispositions_in_proposal() {
        let proposal = proposal();
        assert_eq!(
            proposal.prepared_item_ids(),
            BTreeSet::from(["job-1".to_string()])
        );
        let empty = BTreeSet::new();
        assert!(
            ApprovedOperationSnapshot::from_proposal(&proposal, contract_digest(), &empty, 20)
                .is_err()
        );
        snapshot().validate_integrity().unwrap();
    }

    #[test]
    fn persisted_snapshot_detects_tampering_and_rejects_replacement() {
        let (store, root) = temporary_store();
        let snapshot = snapshot();
        let path = store.persist_snapshot(&snapshot).unwrap();
        assert_eq!(
            store
                .load_snapshot(&snapshot.snapshot_id)
                .unwrap()
                .snapshot_sha256,
            snapshot.snapshot_sha256
        );

        let mut tampered: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        tampered["jobs"][0]["payload"]["prompt"] = serde_json::json!("changed");
        std::fs::write(&path, serde_json::to_vec(&tampered).unwrap()).unwrap();
        assert!(
            store
                .load_snapshot(&snapshot.snapshot_id)
                .unwrap_err()
                .to_string()
                .contains("digest")
        );

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn approval_must_bind_to_the_exact_snapshot_and_is_not_execution_authority() {
        let snapshot = snapshot();
        let approval = HumanApprovalRecord::for_snapshot(&snapshot, "local-human", 30).unwrap();
        approval.verify_binding(&snapshot).unwrap();

        let mut other = snapshot.clone();
        other.created_at_unix_ms = 31;
        other.snapshot_sha256 = other.recompute_digest().unwrap();
        other.snapshot_id = format!("snapshot-{}", &other.snapshot_sha256[..16]);
        assert!(approval.verify_binding(&other).is_err());

        // `verify_binding` only establishes record integrity. There is intentionally no
        // invocation or authorization method in this record layer.
    }

    #[test]
    fn approval_and_proposal_records_are_immutable_and_idempotent_when_identical() {
        let (store, root) = temporary_store();
        let proposal = proposal();
        let snapshot = snapshot();
        let approval = HumanApprovalRecord::for_snapshot(&snapshot, "local-human", 30).unwrap();
        store.persist_proposal(&proposal).unwrap();
        store.persist_proposal(&proposal).unwrap();
        store.persist_snapshot(&snapshot).unwrap();
        store.persist_approval(&approval, &snapshot).unwrap();

        let mut changed = proposal.clone();
        changed.created_at_unix_ms = 99;
        assert!(
            store
                .persist_proposal(&changed)
                .unwrap_err()
                .to_string()
                .contains("overwrite")
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
