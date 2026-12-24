//! Durable, host-owned state for resumable long-document reading.
//!
//! This module intentionally contains no model calls. It records what the
//! human approved and what the host has actually read, so a future inference
//! pass can resume without guessing from chat history.

use std::{fs, path::{Path, PathBuf}};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

pub const LONG_DOCUMENT_SESSION_VERSION: &str = "1.0";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LongDocumentBudget {
    pub context_tokens: usize,
    pub reply_reserve_tokens: usize,
    pub host_reserve_tokens: usize,
    pub planned_chunk_chars: usize,
    pub tokenizer_kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LongDocumentSession {
    pub session_version: String,
    pub session_id: String,
    pub source_path: String,
    pub source_sha256: String,
    pub source_bytes: usize,
    pub notes_path: String,
    /// Parent host-owned workflow. Older sessions receive one on resume.
    #[serde(default)]
    pub workflow_id: String,
    /// Immutable artifact selected by the last committed review range.
    #[serde(default)]
    pub last_artifact_id: Option<String>,
    pub next_offset: usize,
    #[serde(default)]
    pub pending_checkpoint: Option<LongDocumentPendingCheckpoint>,
    pub completed_chunks: usize,
    pub status: String,
    pub budget: LongDocumentBudget,
    pub created_at_unix_ms: i64,
    pub updated_at_unix_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LongDocumentPendingCheckpoint {
    pub checkpoint_id: String,
    pub start_offset: usize,
    pub end_offset: usize,
    pub retrieved_at_unix_ms: i64,
    #[serde(default)]
    pub logical_step_id: String,
    #[serde(default)]
    pub attempt_id: String,
}

/// Conservative fallback when the active runtime cannot expose its tokenizer.
/// The caller supplies a host reserve for system prompt, ledger, and running
/// notes; the configured reply cap remains reserved for completion.
pub fn plan_chunk_chars(
    context_tokens: usize,
    reply_reserve_tokens: usize,
    host_reserve_tokens: usize,
) -> usize {
    let input_tokens = context_tokens
        .saturating_sub(reply_reserve_tokens)
        .saturating_sub(host_reserve_tokens);
    let estimated_chars = input_tokens.saturating_mul(3).min(60_000);
    // Below a useful source range, report context pressure instead of
    // fabricating a minimum or scheduling many nearly empty passes.
    if estimated_chars < 1_000 { 0 } else { estimated_chars }
}

/// Abandon only the uncommitted attempt after the runtime trimmed its prompt.
/// A note already on disk needs human review and is never silently reconciled.
pub fn retry_context_exhausted_checkpoint(sandbox: &Path, session: &mut LongDocumentSession, notes: &str, now: i64) -> Result<bool> {
    if session.status != "context_exhausted" { return Ok(false); }
    let Some(pending) = session.pending_checkpoint.as_ref() else { return Ok(false); };
    let marker = format!("<!-- long-document-checkpoint:{} -->", pending.checkpoint_id);
    if notes.contains(&marker) { bail!("The context-exhausted range already has a note on disk; review it before resolving this checkpoint. No progress was advanced."); }
    let mut workflow = crate::inference_workflow::load_workflow(sandbox, &session.workflow_id)?;
    workflow.fail_attempt(&pending.attempt_id, "Prompt exceeded the runtime context; the range must be reviewed again.".to_string(), now)?;
    crate::inference_workflow::save_workflow(sandbox, &workflow)?;
    session.pending_checkpoint = None;
    session.status = "active".to_string();
    Ok(true)
}

impl LongDocumentSession {
    pub fn new(
        session_id: String,
        source_path: String,
        source_sha256: String,
        source_bytes: usize,
        notes_path: String,
        budget: LongDocumentBudget,
        now_unix_ms: i64,
    ) -> Self {
        Self {
            session_version: LONG_DOCUMENT_SESSION_VERSION.to_string(),
            session_id,
            source_path,
            source_sha256,
            source_bytes,
            notes_path,
            workflow_id: String::new(),
            last_artifact_id: None,
            next_offset: 0,
            pending_checkpoint: None,
            completed_chunks: 0,
            status: "ready".to_string(),
            budget,
            created_at_unix_ms: now_unix_ms,
            updated_at_unix_ms: now_unix_ms,
        }
    }

    pub fn is_complete(&self) -> bool {
        self.status == "complete" || (self.next_offset >= self.source_bytes && self.pending_checkpoint.is_none())
    }
}

pub fn session_dir(sandbox_dir: &Path) -> PathBuf {
    sandbox_dir.join("scratchpad").join("long_document_reviews")
}

pub fn session_path(sandbox_dir: &Path, session_id: &str) -> PathBuf {
    session_dir(sandbox_dir).join(format!("{session_id}.json"))
}

pub fn save_session(sandbox_dir: &Path, session: &LongDocumentSession) -> Result<PathBuf> {
    if session.session_version != LONG_DOCUMENT_SESSION_VERSION {
        bail!("unsupported long-document session version");
    }
    let path = session_path(sandbox_dir, &session.session_id);
    let parent = path.parent().context("session path has no parent")?;
    fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    let bytes = serde_json::to_vec_pretty(session).context("serialize long-document session")?;
    fs::write(&path, bytes).with_context(|| format!("write {}", path.display()))?;
    Ok(path)
}

pub fn load_session(sandbox_dir: &Path, session_id: &str) -> Result<LongDocumentSession> {
    let path = session_path(sandbox_dir, session_id);
    let bytes = fs::read(&path).with_context(|| format!("read {}", path.display()))?;
    let session: LongDocumentSession = serde_json::from_slice(&bytes).context("parse long-document session")?;
    if session.session_version != LONG_DOCUMENT_SESSION_VERSION {
        bail!("unsupported long-document session version '{}'", session.session_version);
    }
    Ok(session)
}

pub fn find_session_for_source(
    sandbox_dir: &Path,
    source_path: &str,
) -> Result<Option<LongDocumentSession>> {
    let dir = session_dir(sandbox_dir);
    let Ok(entries) = fs::read_dir(&dir) else {
        return Ok(None);
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("json") {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else { continue };
        let Ok(session) = serde_json::from_slice::<LongDocumentSession>(&bytes) else { continue };
        if session.session_version == LONG_DOCUMENT_SESSION_VERSION && session.source_path == source_path {
            return Ok(Some(session));
        }
    }
    Ok(None)
}

pub fn find_session_for_notes(
    sandbox_dir: &Path,
    notes_path: &str,
) -> Result<Option<LongDocumentSession>> {
    let dir = session_dir(sandbox_dir);
    let Ok(entries) = fs::read_dir(&dir) else {
        return Ok(None);
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("json") { continue; }
        let Ok(bytes) = fs::read(&path) else { continue };
        let Ok(session) = serde_json::from_slice::<LongDocumentSession>(&bytes) else { continue };
        if session.session_version == LONG_DOCUMENT_SESSION_VERSION && session.notes_path == notes_path {
            return Ok(Some(session));
        }
    }
    Ok(None)
}

pub fn list_sessions(sandbox_dir: &Path) -> Vec<LongDocumentSession> {
    let dir = session_dir(sandbox_dir);
    let Ok(entries) = fs::read_dir(&dir) else { return Vec::new() };
    let mut sessions = entries
        .flatten()
        .filter_map(|entry| fs::read(entry.path()).ok())
        .filter_map(|bytes| serde_json::from_slice::<LongDocumentSession>(&bytes).ok())
        .filter(|session| session.session_version == LONG_DOCUMENT_SESSION_VERSION)
        .collect::<Vec<_>>();
    sessions.sort_by(|left, right| right.updated_at_unix_ms.cmp(&left.updated_at_unix_ms));
    sessions
}

#[cfg(test)]
mod tests {
    use super::plan_chunk_chars;

    #[test]
    fn context_exhaustion_retries_without_advancing_review() {
        use super::*;
        use crate::inference_workflow::{self as wf, *};
        let root = std::env::temp_dir().join(format!("chattycog-budget-retry-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let mut workflow = InferenceWorkflow::new("budget-wf".into(), "test".into(), 1);
        workflow.ensure_step(LogicalStep { step_id: "step".into(), objective: "review".into(), expected_output: "note".into(), dependencies: vec![], budget: InferenceBudget { context_tokens: 2048, reply_reserve_tokens: 512 }, state: StepState::Pending, selected_attempt_id: None, selected_artifact_id: None }).unwrap();
        workflow.begin_attempt("step", "attempt".into(), 2).unwrap();
        wf::save_workflow(&root, &workflow).unwrap();
        let mut session = LongDocumentSession::new("session".into(), "source.md".into(), "digest".into(), 200, "notes.md".into(), LongDocumentBudget { context_tokens: 2048, reply_reserve_tokens: 512, host_reserve_tokens: 1200, planned_chunk_chars: 1000, tokenizer_kind: "test".into() }, 1);
        session.workflow_id = "budget-wf".into(); session.next_offset = 25; session.status = "context_exhausted".into();
        session.pending_checkpoint = Some(LongDocumentPendingCheckpoint { checkpoint_id: "checkpoint".into(), start_offset: 25, end_offset: 100, retrieved_at_unix_ms: 2, logical_step_id: "step".into(), attempt_id: "attempt".into() });
        let mut with_note = session.clone();
        assert!(retry_context_exhausted_checkpoint(&root, &mut with_note, "<!-- long-document-checkpoint:checkpoint -->", 3).is_err());
        assert_eq!(with_note.next_offset, 25);
        assert!(with_note.pending_checkpoint.is_some());
        assert!(retry_context_exhausted_checkpoint(&root, &mut session, "", 3).unwrap());
        assert_eq!(session.next_offset, 25);
        assert!(session.pending_checkpoint.is_none());
        assert_eq!(wf::load_workflow(&root, "budget-wf").unwrap().attempts[0].state, AttemptState::Failed);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn fallback_chunk_reserves_output_and_host_context() {
        assert_eq!(plan_chunk_chars(8_192, 1_024, 1_200), 17_904);
        assert_eq!(plan_chunk_chars(1_024, 1_024, 1_200), 0);
        assert_eq!(plan_chunk_chars(2_300, 1_024, 1_200), 0);
        assert_eq!(plan_chunk_chars(4_096, 512, 1_200), 7_152);
    }
}
