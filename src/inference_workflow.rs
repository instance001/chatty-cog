//! Host-owned, durable decomposition of work into logical inference steps.
//!
//! A logical step is not an inference call. Each execution attempt is recorded
//! independently, while only a committed artifact can satisfy a step and move
//! its parent workflow forward.

use std::{fs, path::{Path, PathBuf}};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const INFERENCE_WORKFLOW_VERSION: &str = "1.0";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum WorkflowState { Active, Complete, Paused, Cancelled, Blocked }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum StepState { Pending, Running, Complete, Stale, Blocked, Cancelled }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum AttemptState { Running, Succeeded, Failed, Cancelled, Superseded }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ArtifactState { Current, Superseded, Stale }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InferenceBudget {
    pub context_tokens: usize,
    pub reply_reserve_tokens: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactDependency {
    pub artifact_id: String,
    pub version: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogicalStep {
    pub step_id: String,
    pub objective: String,
    pub expected_output: String,
    #[serde(default)]
    pub dependencies: Vec<ArtifactDependency>,
    pub budget: InferenceBudget,
    pub state: StepState,
    #[serde(default)]
    pub selected_attempt_id: Option<String>,
    #[serde(default)]
    pub selected_artifact_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionAttempt {
    pub attempt_id: String,
    pub step_id: String,
    pub state: AttemptState,
    pub started_at_unix_ms: i64,
    #[serde(default)]
    pub finished_at_unix_ms: Option<i64>,
    #[serde(default)]
    pub rendered_prompt_tokens: Option<usize>,
    #[serde(default)]
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowArtifact {
    pub artifact_id: String,
    pub step_id: String,
    pub attempt_id: String,
    pub version: u32,
    pub state: ArtifactState,
    pub content_path: String,
    pub sha256: String,
    pub created_at_unix_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InferenceWorkflow {
    pub version: String,
    pub workflow_id: String,
    pub title: String,
    pub state: WorkflowState,
    pub created_at_unix_ms: i64,
    pub updated_at_unix_ms: i64,
    #[serde(default)]
    pub steps: Vec<LogicalStep>,
    #[serde(default)]
    pub attempts: Vec<ExecutionAttempt>,
    #[serde(default)]
    pub artifacts: Vec<WorkflowArtifact>,
}

impl InferenceWorkflow {
    pub fn new(workflow_id: String, title: String, now: i64) -> Self {
        Self { version: INFERENCE_WORKFLOW_VERSION.to_string(), workflow_id, title, state: WorkflowState::Active, created_at_unix_ms: now, updated_at_unix_ms: now, steps: Vec::new(), attempts: Vec::new(), artifacts: Vec::new() }
    }

    pub fn ensure_step(&mut self, step: LogicalStep) -> Result<()> {
        if let Some(existing) = self.steps.iter().find(|item| item.step_id == step.step_id) {
            if existing.objective != step.objective { bail!("step id {} conflicts with existing objective", step.step_id); }
            return Ok(());
        }
        self.steps.push(step);
        Ok(())
    }

    /// A new attempt never creates another logical step. Previous in-flight
    /// attempts are retained and marked superseded for audit/recovery.
    pub fn begin_attempt(&mut self, step_id: &str, attempt_id: String, now: i64) -> Result<()> {
        let step = self.steps.iter_mut().find(|item| item.step_id == step_id).context("logical step not found")?;
        if matches!(step.state, StepState::Complete | StepState::Cancelled) { bail!("logical step is not runnable"); }
        if self.attempts.iter().any(|item| item.attempt_id == attempt_id) { return Ok(()); }
        for attempt in self.attempts.iter_mut().filter(|item| item.step_id == step_id && item.state == AttemptState::Running) {
            attempt.state = AttemptState::Superseded;
            attempt.finished_at_unix_ms = Some(now);
        }
        step.state = StepState::Running;
        self.attempts.push(ExecutionAttempt { attempt_id, step_id: step_id.to_string(), state: AttemptState::Running, started_at_unix_ms: now, finished_at_unix_ms: None, rendered_prompt_tokens: None, detail: String::new() });
        self.updated_at_unix_ms = now;
        Ok(())
    }

    pub fn set_attempt_prompt_tokens(&mut self, attempt_id: &str, tokens: usize, now: i64) -> Result<()> {
        let attempt = self.attempts.iter_mut().find(|item| item.attempt_id == attempt_id).context("attempt not found")?;
        attempt.rendered_prompt_tokens = Some(tokens);
        self.updated_at_unix_ms = now;
        Ok(())
    }

    pub fn fail_attempt(&mut self, attempt_id: &str, detail: String, now: i64) -> Result<()> {
        let attempt = self.attempts.iter_mut().find(|item| item.attempt_id == attempt_id).context("attempt not found")?;
        if attempt.state == AttemptState::Running {
            attempt.state = AttemptState::Failed;
            attempt.finished_at_unix_ms = Some(now);
            attempt.detail = detail;
        }
        self.updated_at_unix_ms = now;
        Ok(())
    }

    /// Persist immutable output, select this attempt, and invalidate outputs
    /// downstream of any artifact this step replaces.
    pub fn commit_attempt_artifact(&mut self, sandbox_dir: &Path, attempt_id: &str, contents: &str, now: i64) -> Result<WorkflowArtifact> {
        let step_id = {
            let attempt = self.attempts.iter().find(|item| item.attempt_id == attempt_id).context("attempt not found")?;
            if attempt.state != AttemptState::Running { bail!("attempt is not running"); }
            attempt.step_id.clone()
        };
        let prior = self.steps.iter().find(|item| item.step_id == step_id).and_then(|item| item.selected_artifact_id.clone());
        if let Some(prior_id) = prior { self.supersede_artifact(&prior_id, now)?; }
        let artifact_id = format!("artifact-{attempt_id}");
        let relative = format!("scratchpad/inference_workflows/{}/artifacts/{artifact_id}.md", self.workflow_id);
        let path = sandbox_dir.join(&relative);
        let parent = path.parent().context("artifact path has no parent")?;
        fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
        fs::write(&path, contents.as_bytes()).with_context(|| format!("write {}", path.display()))?;
        let version = self.artifacts.iter().filter(|item| item.step_id == step_id).map(|item| item.version).max().unwrap_or(0) + 1;
        let artifact = WorkflowArtifact { artifact_id: artifact_id.clone(), step_id: step_id.clone(), attempt_id: attempt_id.to_string(), version, state: ArtifactState::Current, content_path: relative, sha256: sha256(contents.as_bytes()), created_at_unix_ms: now };
        let attempt = self.attempts.iter_mut().find(|item| item.attempt_id == attempt_id).context("attempt not found")?;
        attempt.state = AttemptState::Succeeded;
        attempt.finished_at_unix_ms = Some(now);
        let step = self.steps.iter_mut().find(|item| item.step_id == step_id).context("logical step not found")?;
        step.state = StepState::Complete;
        step.selected_attempt_id = Some(attempt_id.to_string());
        step.selected_artifact_id = Some(artifact_id);
        self.artifacts.push(artifact.clone());
        self.updated_at_unix_ms = now;
        Ok(artifact)
    }

    /// Mark an artifact superseded and explicitly stale every transitive step
    /// that declared the old artifact/version as an input.
    pub fn supersede_artifact(&mut self, artifact_id: &str, now: i64) -> Result<()> {
        let (version, _) = self.artifacts.iter().enumerate().find(|(_, item)| item.artifact_id == artifact_id).context("artifact not found")?;
        let artifact_version = self.artifacts[version].version;
        self.artifacts[version].state = ArtifactState::Superseded;
        let mut stale_artifacts = vec![(artifact_id.to_string(), artifact_version)];
        while let Some((dependency_id, dependency_version)) = stale_artifacts.pop() {
            let stale_steps = self.steps.iter().filter(|step| step.dependencies.iter().any(|dep| dep.artifact_id == dependency_id && dep.version == dependency_version)).map(|step| step.step_id.clone()).collect::<Vec<_>>();
            for step_id in stale_steps {
                let step = self.steps.iter_mut().find(|item| item.step_id == step_id).expect("step exists");
                if step.state == StepState::Stale { continue; }
                step.state = StepState::Stale;
                if let Some(output_id) = step.selected_artifact_id.clone()
                    && let Some(output) = self.artifacts.iter_mut().find(|item| item.artifact_id == output_id)
                {
                    output.state = ArtifactState::Stale;
                    stale_artifacts.push((output.artifact_id.clone(), output.version));
                }
            }
        }
        self.updated_at_unix_ms = now;
        Ok(())
    }
}

pub fn workflow_dir(sandbox_dir: &Path) -> PathBuf { sandbox_dir.join("scratchpad").join("inference_workflows") }
pub fn workflow_path(sandbox_dir: &Path, workflow_id: &str) -> PathBuf { workflow_dir(sandbox_dir).join(format!("{workflow_id}.json")) }
pub fn save_workflow(sandbox_dir: &Path, workflow: &InferenceWorkflow) -> Result<()> {
    if workflow.version != INFERENCE_WORKFLOW_VERSION { bail!("unsupported inference workflow version"); }
    let path = workflow_path(sandbox_dir, &workflow.workflow_id);
    fs::create_dir_all(path.parent().context("workflow path has no parent")?)?;
    fs::write(&path, serde_json::to_vec_pretty(workflow)?).with_context(|| format!("write {}", path.display()))?;
    Ok(())
}
pub fn load_workflow(sandbox_dir: &Path, workflow_id: &str) -> Result<InferenceWorkflow> {
    let path = workflow_path(sandbox_dir, workflow_id);
    let workflow: InferenceWorkflow = serde_json::from_slice(&fs::read(&path).with_context(|| format!("read {}", path.display()))?)?;
    if workflow.version != INFERENCE_WORKFLOW_VERSION { bail!("unsupported inference workflow version"); }
    Ok(workflow)
}

fn sha256(bytes: &[u8]) -> String { Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn superseding_upstream_artifact_stales_downstream_step() {
        let root = std::env::temp_dir().join(format!("chattycog-workflow-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let mut workflow = InferenceWorkflow::new("wf".into(), "test".into(), 1);
        workflow.ensure_step(LogicalStep { step_id: "a".into(), objective: "extract".into(), expected_output: "facts".into(), dependencies: vec![], budget: InferenceBudget { context_tokens: 4096, reply_reserve_tokens: 512 }, state: StepState::Pending, selected_attempt_id: None, selected_artifact_id: None }).unwrap();
        workflow.begin_attempt("a", "a-1".into(), 2).unwrap();
        let first = workflow.commit_attempt_artifact(&root, "a-1", "first", 3).unwrap();
        workflow.ensure_step(LogicalStep { step_id: "b".into(), objective: "analyze".into(), expected_output: "analysis".into(), dependencies: vec![ArtifactDependency { artifact_id: first.artifact_id.clone(), version: first.version }], budget: InferenceBudget { context_tokens: 4096, reply_reserve_tokens: 512 }, state: StepState::Pending, selected_attempt_id: None, selected_artifact_id: None }).unwrap();
        workflow.begin_attempt("b", "b-1".into(), 4).unwrap();
        workflow.commit_attempt_artifact(&root, "b-1", "analysis", 5).unwrap();
        workflow.supersede_artifact(&first.artifact_id, 6).unwrap();
        assert_eq!(workflow.steps.iter().find(|step| step.step_id == "b").unwrap().state, StepState::Stale);
        let _ = fs::remove_dir_all(&root);
    }
}
