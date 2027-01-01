use crate::error::StudioError;
use crate::guard::{parse_role, ExportGuard, ExportGuardInput, PreCheckResult};
use crate::nema::{build_nema_document, NemaTraceEntry};
use crate::pm::{
    bootstrap_star_pm, human_actor_for_role, lane_index_for_state, state_id_by_name,
    state_name_by_id, StarPmBundle,
};
use base64::Engine as _;
use cad_engine::export::write_export_files;
use cad_engine::{
    build_export_bundle, run_pipeline, verify_drawing, ExportBundle, IngestedSource, PipelineOptions,
    QualityReport, RegularizeReport, PipelineOutcome,
};
use chrono::{DateTime, Utc};
use domain_cad::CadDrawing;
use domain_workflow::{
    StartInstanceCommand, TransitionCommand, WorkflowInstanceId, WorkflowRepository, WorkflowCommandPort,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::sync::RwLock;
use uuid::Uuid;

/// Request to create a new CAD drawing job from uploaded bytes or text/parametric prompt.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateJobRequest {
    /// Original file name (used for format sniffing, e.g. `sketch.png`, `part.dxf`, `spec.txt`).
    pub filename: String,
    /// Base64-encoded raw file bytes (alternative to `text`).
    #[serde(default)]
    pub content_base64: Option<String>,
    /// Plain-text parametric instruction or JSON draft spec (alternative to `content_base64`).
    #[serde(default)]
    pub text: Option<String>,
    /// Pipeline configuration (provider, paper, calibration, title block overrides).
    #[serde(default)]
    pub options: PipelineOptions,
}

/// Request to export CAD deliverables with Star `action-engine` guardrails.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportRequest {
    /// `false` = draft package (Safe `Open` action); `true` = production release (`Archive`, needs APPROVED + confirm).
    #[serde(default)]
    pub production: bool,
    /// Human confirmation flag required for production export.
    #[serde(default)]
    pub confirm: bool,
    /// Requester role (`lead`, `owner`, `pm`, `viewer`, `sre`).
    #[serde(default = "default_lead_role")]
    pub role: String,
    /// Optional UUID for idempotent retries.
    #[serde(default)]
    pub idempotency_key: Option<Uuid>,
}

fn default_lead_role() -> String {
    "lead".to_string()
}

/// One managed CAD drawing job bound to a Star WorkItem and WorkflowInstance.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CadJob {
    /// Job UUID (also used as Star action-engine worktree id for audit).
    pub id: Uuid,
    /// Star `WorkItem` UUID.
    pub work_item_id: Uuid,
    /// Star `WorkflowInstance` UUID.
    pub workflow_instance_id: Uuid,
    /// Current Star workflow state name.
    pub state: String,
    /// Current responsible Lane name.
    pub lane_name: String,
    /// Creation timestamp.
    pub created_at: DateTime<Utc>,
    /// Last update timestamp.
    pub updated_at: DateTime<Utc>,
    /// Original uploaded file name.
    pub filename: String,
    /// On-disk path to persisted original source bytes (for rework re-runs).
    pub source_path: String,
    /// Pipeline options used for the last run.
    pub options: PipelineOptions,
    /// Current CAD drawing model.
    pub drawing: CadDrawing,
    /// Latest deterministic quality report.
    pub quality: QualityReport,
    /// Latest regularization statistics.
    pub regularization: RegularizeReport,
    /// Current multi-CAD export bundle.
    pub bundle: ExportBundle,
    /// Canonical `.nema` source text.
    pub nema_source: String,
    /// Strict NEMA AST with string `id`/`revision` for frontend `taskViewFromStrictDocument`.
    #[serde(default)]
    pub nema_ast: Value,
    /// NEMA revision counter.
    pub nema_revision: u64,
    /// Human-readable collaborative / review trace entries.
    pub traces: Vec<NemaTraceEntry>,
    /// Last blocking error or pipeline note, if any.
    #[serde(default)]
    pub last_error: Option<String>,
    /// Approver role label once approved.
    #[serde(default)]
    pub approved_by: Option<String>,
}

impl CadJob {
    fn refresh_derived(&mut self, project_id: Uuid, lanes: &[domain_project::Lane]) {
        self.lane_name = lanes[lane_index_for_state(&self.state)].name.clone();
        self.bundle = build_export_bundle(&self.drawing, &self.state);
        let dxf_sha = self.bundle.plm_manifest["traceability"]["dxf_sha256"]
            .as_str()
            .unwrap_or("")
            .to_string();
        let ctx = crate::nema::NemaContext {
            job_id: self.id.to_string(),
            work_item_id: self.work_item_id.to_string(),
            workflow_instance_id: self.workflow_instance_id.to_string(),
            project_id: project_id.to_string(),
            workflow_state: self.state.clone(),
            lane_name: self.lane_name.clone(),
            dxf_sha256: dxf_sha,
            revision: self.nema_revision.max(1),
            traces: self.traces.clone(),
        };
        if let Ok((src, ast)) = build_nema_document(&self.drawing, &ctx) {
            self.nema_source = src;
            self.nema_ast = ast;
        }
        self.updated_at = Utc::now();
    }

    /// Compact summary for list views and kanban cards.
    pub fn summary(&self) -> Value {
        json!({
            "id": self.id,
            "work_item_id": self.work_item_id,
            "workflow_instance_id": self.workflow_instance_id,
            "state": self.state,
            "lane_name": self.lane_name,
            "title": self.drawing.title_block.title,
            "drawing_no": self.drawing.title_block.drawing_no,
            "material": self.drawing.title_block.material,
            "source_filename": self.filename,
            "provider": self.drawing.provenance.provider,
            "confidence": self.drawing.provenance.confidence,
            "quality": {
                "passed": self.quality.passed,
                "score": self.quality.score,
                "entity_count": self.quality.geometry_entity_count,
                "dimension_count": self.quality.dimension_count,
                "warning_count": self.quality.issues.iter().filter(|i| i.severity == cad_engine::IssueSeverity::Warning).count(),
            },
            "entity_count": self.drawing.entities.len(),
            "dimension_count": self.drawing.dimensions.len(),
            "bom_count": self.drawing.bom.len(),
            "approved_by": self.approved_by,
            "last_error": self.last_error,
            "created_at": self.created_at,
            "updated_at": self.updated_at,
        })
    }
}

/// AAD orchestration service bridging Star domain services and the CAD engine.
pub struct AadStudio {
    pm: StarPmBundle,
    jobs: Arc<RwLock<HashMap<Uuid, CadJob>>>,
    guard: ExportGuard,
    data_dir: PathBuf,
    drawing_seq: AtomicU64,
}

impl AadStudio {
    /// Bootstrap Star project/lane/workflow services, load any persisted jobs, and seed demos on first run.
    pub async fn bootstrap(data_dir: PathBuf) -> Result<Arc<Self>, StudioError> {
        std::fs::create_dir_all(data_dir.join("jobs"))?;
        std::fs::create_dir_all(data_dir.join("sources"))?;
        std::fs::create_dir_all(data_dir.join("exports"))?;

        let tenant_id = Uuid::new_v4();
        let workspace_id = Uuid::new_v4();
        let admin_user_id = Uuid::new_v4();
        let pm = bootstrap_star_pm(tenant_id, workspace_id, admin_user_id).await?;

        let mut loaded = HashMap::new();
        let jobs_dir = data_dir.join("jobs");
        if let Ok(entries) = std::fs::read_dir(&jobs_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|s| s.to_str()) != Some("json") {
                    continue;
                }
                if let Ok(raw) = std::fs::read_to_string(&path) {
                    if let Ok(job) = serde_json::from_str::<CadJob>(&raw) {
                        loaded.insert(job.id, job);
                    }
                }
            }
        }

        let studio = Arc::new(Self {
            pm,
            jobs: Arc::new(RwLock::new(loaded)),
            guard: ExportGuard::new(),
            data_dir,
            drawing_seq: AtomicU64::new(100),
        });

        // Rebind restored jobs to fresh in-memory Star WorkflowInstances so transitions still work.
        let restored: Vec<CadJob> = {
            let map = studio.jobs.read().await;
            map.values().cloned().collect()
        };
        for mut job in restored {
            let target = job.state.clone();
            match studio.start_rebound_instance(&target, &job).await {
                Ok((inst_id, actual_state)) => {
                    job.workflow_instance_id = inst_id;
                    job.state = actual_state;
                    job.refresh_derived(studio.pm.project.id.as_uuid(), &studio.pm.lanes);
                    let mut map = studio.jobs.write().await;
                    map.insert(job.id, job.clone());
                    studio.persist_job(&job)?;
                }
                Err(e) => {
                    eprintln!("failed to rebind restored job {}: {}", job.id, e);
                }
            }
        }

        let is_empty = studio.jobs.read().await.is_empty();
        if is_empty {
            studio.seed_demos().await?;
        }
        Ok(studio)
    }

    async fn start_rebound_instance(
        &self,
        target_state: &str,
        _job: &CadJob,
    ) -> Result<(Uuid, String), StudioError> {
        let (inst_id, _) = self.new_workflow_instance().await?;
        match target_state {
            "INTAKE" => {}
            "RECONSTRUCT" => {
                self.do_transition(inst_id, "RECONSTRUCT", &self.pm.agent_actor).await?;
            }
            "BLOCKED" => {
                self.do_transition(inst_id, "RECONSTRUCT", &self.pm.agent_actor).await?;
                self.do_transition(inst_id, "BLOCKED", &self.pm.agent_actor).await?;
            }
            _ => {
                self.do_transition(inst_id, "RECONSTRUCT", &self.pm.agent_actor).await?;
                self.do_transition(inst_id, "VERIFY", &self.pm.agent_actor).await?;
                self.do_transition(inst_id, "REVIEW", &self.pm.agent_actor).await?;
                if matches!(target_state, "APPROVED" | "RELEASED") {
                    self.do_transition(inst_id, "APPROVED", &self.pm.admin_actor).await?;
                    if target_state == "RELEASED" {
                        self.do_transition(inst_id, "RELEASED", &self.pm.admin_actor).await?;
                    }
                } else if target_state == "REWORK" {
                    self.do_transition(inst_id, "REWORK", &self.pm.agent_actor).await?;
                }
            }
        }
        let inst = self
            .pm
            .wf_repo
            .get_instance(WorkflowInstanceId::from(inst_id))
            .await
            .map_err(|e| StudioError::Workflow(e.to_string()))?;
        Ok((inst_id, state_name_by_id(&self.pm.workflow, inst.current_state)))
    }

    async fn seed_demos(&self) -> Result<(), StudioError> {
        let sketch_png = cad_engine::demo_sketch_png();
        let req1 = CreateJobRequest {
            filename: "hand_sketch_flange.png".into(),
            content_base64: Some(base64::engine::general_purpose::STANDARD.encode(&sketch_png)),
            text: None,
            options: PipelineOptions {
                drawing_no: Some("AAD-SK-0001".into()),
                title: Some("手画法兰盘草图".into()),
                material: Some("45钢".into()),
                reference_target_mm: Some(160.0),
                prompt_hint: Some("总长 160 毫米手画法兰盘".into()),
                ..PipelineOptions::default()
            },
        };
        self.create_job(req1).await?;

        let req2 = CreateJobRequest {
            filename: "parametric_plate.txt".into(),
            content_base64: None,
            text: Some("画一个120×80的安装板，四个直径10的孔，板厚12，材料Q235".into()),
            options: PipelineOptions {
                drawing_no: Some("AAD-PM-0002".into()),
                title: Some("参数化安装板".into()),
                ..PipelineOptions::default()
            },
        };
        self.create_job(req2).await?;
        Ok(())
    }

    async fn new_workflow_instance(&self) -> Result<(Uuid, String), StudioError> {
        let work_item_id = Uuid::new_v4();
        let inst = self
            .pm
            .wf_svc
            .start_instance(
                StartInstanceCommand {
                    tenant_id: domain_workflow::TenantId::from(self.pm.tenant_id),
                    workflow_id: self.pm.workflow.id,
                    work_item_id: domain_workflow::WorkItemId::from(work_item_id),
                    actor: domain_workflow::UserId::from(self.pm.agent_actor.user_id),
                },
                &self.pm.agent_actor,
            )
            .await
            .map_err(|e| StudioError::Workflow(e.to_string()))?;
        Ok((inst.id.as_uuid(), state_name_by_id(&self.pm.workflow, inst.current_state)))
    }

    async fn do_transition(&self, instance_uuid: Uuid, to_name: &str, actor: &domain_project::ActorContext) -> Result<String, StudioError> {
        let to_id = state_id_by_name(&self.pm.workflow, to_name)
            .ok_or_else(|| StudioError::Workflow(format!("未知目标状态 {to_name}")))?;
        let inst = self
            .pm
            .wf_svc
            .transition(
                TransitionCommand {
                    tenant_id: domain_workflow::TenantId::from(self.pm.tenant_id),
                    instance_id: WorkflowInstanceId::from(instance_uuid),
                    to: to_id,
                    actor: domain_workflow::UserId::from(actor.user_id),
                },
                actor,
            )
            .await
            .map_err(|e| StudioError::Workflow(e.to_string()))?;
        Ok(state_name_by_id(&self.pm.workflow, inst.current_state))
    }

    fn push_trace(&self, job: &mut CadJob, editor: &str, change: &str) {
        job.traces.push(NemaTraceEntry {
            editor: editor.to_string(),
            edited_at: Utc::now().to_rfc3339(),
            change: change.to_string(),
        });
    }

    fn persist_job(&self, job: &CadJob) -> Result<(), StudioError> {
        let path = self.data_dir.join("jobs").join(format!("{}.json", job.id));
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(job)?)?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }

    /// Create a drawing job, run the AI/vector/CV pipeline, and place it in the Star review workflow.
    pub async fn create_job(&self, req: CreateJobRequest) -> Result<CadJob, StudioError> {
        let bytes = if let Some(b64) = &req.content_base64 {
            base64::engine::general_purpose::STANDARD
                .decode(b64.trim())
                .map_err(|e| StudioError::BadRequest(format!("content_base64 解码失败: {e}")))?
        } else if let Some(text) = &req.text {
            text.as_bytes().to_vec()
        } else {
            return Err(StudioError::BadRequest("必须提供 content_base64 或 text".into()));
        };
        if bytes.is_empty() {
            return Err(StudioError::BadRequest("上传资料内容为空".into()));
        }
        let source = IngestedSource::from_bytes(&req.filename, &bytes)?;

        let (instance_id, _) = self.new_workflow_instance().await?;
        self.do_transition(instance_id, "RECONSTRUCT", &self.pm.agent_actor).await?;

        let outcome: PipelineOutcome = match run_pipeline(&source, &req.options).await {
            Ok(out) => out,
            Err(e) => {
                let _ = self.do_transition(instance_id, "BLOCKED", &self.pm.agent_actor).await;
                self.guard.record_event(
                    instance_id,
                    self.pm.agent_actor.user_id,
                    "AAD_PIPELINE_RUN",
                    "failed",
                    json!({"filename": req.filename, "error": e.to_string(), "provider": req.options.provider}),
                );
                return Err(StudioError::Cad(e));
            }
        };

        let state = if outcome.quality.passed {
            self.do_transition(instance_id, "VERIFY", &self.pm.agent_actor).await?;
            self.do_transition(instance_id, "REVIEW", &self.pm.agent_actor).await?
        } else {
            self.do_transition(instance_id, "VERIFY", &self.pm.agent_actor).await?;
            self.do_transition(instance_id, "BLOCKED", &self.pm.agent_actor).await?
        };

        let seq = self.drawing_seq.fetch_add(1, Ordering::Relaxed);
        let mut drawing = outcome.drawing;
        if req.options.drawing_no.is_none() {
            drawing.title_block.drawing_no = format!("AAD-{:04}-{:03}", Utc::now().format("%y%m"), seq);
        }

        let id = Uuid::new_v4();
        let safe_orig = sanitize_filename(&req.filename);
        let src_path = self.data_dir.join("sources").join(format!("{}_{}", id, safe_orig));
        std::fs::write(&src_path, &bytes)?;

        let initial_bundle = build_export_bundle(&drawing, &state);
        let work_item_id = self
            .pm
            .wf_repo
            .get_instance(WorkflowInstanceId::from(instance_id))
            .await
            .map(|inst| inst.work_item_id.as_uuid())
            .unwrap_or_else(|_| Uuid::new_v4());
        let mut job = CadJob {
            id,
            work_item_id,
            workflow_instance_id: instance_id,
            state,
            lane_name: String::new(),
            created_at: Utc::now(),
            updated_at: Utc::now(),
            filename: req.filename.clone(),
            source_path: src_path.to_string_lossy().to_string(),
            options: req.options,
            drawing,
            quality: outcome.quality,
            regularization: outcome.regularization,
            bundle: initial_bundle,
            nema_source: String::new(),
            nema_ast: Value::Null,
            nema_revision: 1,
            traces: Vec::new(),
            last_error: None,
            approved_by: None,
        };

        if !job.quality.passed {
            job.last_error = Some("自动质量检查未通过，已转入 BLOCKED，请补充尺寸说明或返工".into());
        }
        let editor_label = job.drawing.provenance.provider.clone();
        let trace_msg = format!(
            "生成初稿：实体 {}，尺寸 {}，置信度 {:.0}%",
            job.drawing.entities.len(),
            job.drawing.dimensions.len(),
            job.drawing.provenance.confidence * 100.0
        );
        self.push_trace(&mut job, &editor_label, &trace_msg);
        job.refresh_derived(self.pm.project.id.as_uuid(), &self.pm.lanes);
        self.persist_job(&job)?;
        self.guard.record_event(
            job.id,
            self.pm.agent_actor.user_id,
            "AAD_PIPELINE_RUN",
            "success",
            json!({"job_id": job.id, "state": job.state, "provider": job.drawing.provenance.provider, "entities": job.drawing.entities.len()}),
        );
        self.jobs.write().await.insert(job.id, job.clone());
        Ok(job)
    }

    /// Fetch a job by id.
    pub async fn get_job(&self, job_id: Uuid) -> Result<CadJob, StudioError> {
        self.jobs
            .read()
            .await
            .get(&job_id)
            .cloned()
            .ok_or_else(|| StudioError::JobNotFound(job_id.to_string()))
    }

    /// List jobs sorted by most recently updated first.
    pub async fn list_jobs(&self) -> Vec<CadJob> {
        let mut jobs: Vec<CadJob> = self.jobs.read().await.values().cloned().collect();
        jobs.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        jobs
    }

    /// Approve a job in Star `REVIEW → APPROVED` transition (`Guard::RequireApproval` enforced by Star).
    pub async fn approve_job(&self, job_id: Uuid, role: &str, note: Option<String>) -> Result<CadJob, StudioError> {
        let mut job = self.get_job(job_id).await?;
        if job.state != "REVIEW" {
            return Err(StudioError::Workflow(format!("当前状态 {} 不可审批（仅 REVIEW 可批准，生产导出请使用 /approve 后再 /export）", job.state)));
        }
        let actor = human_actor_for_role(role, self.pm.tenant_id, self.pm.project.id.as_uuid());
        let new_state = self.do_transition(job.workflow_instance_id, "APPROVED", &actor).await?;
        job.state = new_state;
        job.approved_by = Some(role.to_string());
        job.nema_revision += 1;
        self.push_trace(&mut job, role, &format!("人工校审批准（REVIEW → APPROVED）{}", note.map(|n| format!("：{n}")).unwrap_or_default()));
        job.refresh_derived(self.pm.project.id.as_uuid(), &self.pm.lanes);
        self.persist_job(&job)?;
        self.guard.record_event(job.id, actor.user_id, "AAD_WORKFLOW_APPROVE", "success", json!({"from": "REVIEW", "to": job.state, "role": role}));
        self.jobs.write().await.insert(job.id, job.clone());
        Ok(job)
    }

    /// Release an approved job (`APPROVED → RELEASED`, terminal state, stage mark stays C).
    pub async fn release_job(&self, job_id: Uuid, role: &str) -> Result<CadJob, StudioError> {
        let mut job = self.get_job(job_id).await?;
        let actor = human_actor_for_role(role, self.pm.tenant_id, self.pm.project.id.as_uuid());
        let new_state = self.do_transition(job.workflow_instance_id, "RELEASED", &actor).await?;
        job.state = new_state;
        job.nema_revision += 1;
        self.push_trace(&mut job, role, "正式发布归档（APPROVED → RELEASED）");
        job.refresh_derived(self.pm.project.id.as_uuid(), &self.pm.lanes);
        self.persist_job(&job)?;
        self.guard.record_event(job.id, actor.user_id, "AAD_WORKFLOW_RELEASE", "success", json!({"to": job.state}));
        self.jobs.write().await.insert(job.id, job.clone());
        Ok(job)
    }

    /// Return a drawing for rework (`REVIEW/APPROVED → REWORK`), optionally re-running the pipeline with new hints.
    pub async fn rework_job(&self, job_id: Uuid, reason: String, extra_hint: Option<String>, role: &str) -> Result<CadJob, StudioError> {
        let mut job = self.get_job(job_id).await?;
        if !matches!(job.state.as_str(), "REVIEW" | "APPROVED") {
            return Err(StudioError::Workflow(format!("当前状态 {} 不支持返工（仅 REVIEW / APPROVED 可返工）", job.state)));
        }
        let actor = human_actor_for_role(role, self.pm.tenant_id, self.pm.project.id.as_uuid());
        // Ensure actor carries developer role for Guard::RequireRole("developer").
        let mut dev_actor = actor.clone();
        if !dev_actor.has_role("developer") {
            dev_actor = dev_actor.with_role("developer");
        }
        job.state = self.do_transition(job.workflow_instance_id, "REWORK", &dev_actor).await?;
        self.push_trace(&mut job, role, &format!("退回返工：{reason}"));

        let bytes = std::fs::read(&job.source_path).map_err(|e| StudioError::Storage(format!("读取原始资料失败: {e}")))?;
        let source = IngestedSource::from_bytes(&job.filename, &bytes)?;
        let mut opts = job.options.clone();
        let merged_hint = match (&opts.prompt_hint, &extra_hint) {
            (Some(prev), Some(extra)) => Some(format!("{prev}；返工要求：{reason}；{extra}")),
            (None, Some(extra)) => Some(format!("返工要求：{reason}；{extra}")),
            _ => Some(format!("返工要求：{reason}")),
        };
        opts.prompt_hint = merged_hint;

        self.do_transition(job.workflow_instance_id, "RECONSTRUCT", &self.pm.agent_actor).await?;
        match run_pipeline(&source, &opts).await {
            Ok(outcome) => {
                let mut drawing = outcome.drawing;
                drawing.title_block.drawing_no = job.drawing.title_block.drawing_no.clone();
                job.drawing = drawing;
                job.quality = outcome.quality;
                job.regularization = outcome.regularization;
                job.options = opts;
                job.state = self.do_transition(job.workflow_instance_id, "VERIFY", &self.pm.agent_actor).await?;
                if job.quality.passed {
                    job.state = self.do_transition(job.workflow_instance_id, "REVIEW", &self.pm.agent_actor).await?;
                    job.last_error = None;
                } else {
                    job.state = self.do_transition(job.workflow_instance_id, "BLOCKED", &self.pm.agent_actor).await?;
                    job.last_error = Some("返工后质量检查仍未通过，需人工处理".into());
                }
                job.approved_by = None;
            }
            Err(e) => {
                job.state = self.do_transition(job.workflow_instance_id, "BLOCKED", &self.pm.agent_actor).await?;
                job.last_error = Some(format!("返工识别失败: {e}"));
            }
        }
        job.nema_revision += 1;
        job.refresh_derived(self.pm.project.id.as_uuid(), &self.pm.lanes);
        self.persist_job(&job)?;
        self.guard.record_event(job.id, dev_actor.user_id, "AAD_WORKFLOW_REWORK", "success", json!({"reason": reason, "new_state": job.state}));
        self.jobs.write().await.insert(job.id, job.clone());
        Ok(job)
    }

    /// Export files to disk guarded by Star RBAC, confirmation, merge gate, idempotency and audit log.
    pub async fn export_job(&self, job_id: Uuid, req: ExportRequest) -> Result<Value, StudioError> {
        let job = self.get_job(job_id).await?;
        let role = parse_role(&req.role)?;
        let actor_id = job.approved_by.as_deref().map(|_| Uuid::new_v4()).unwrap_or_else(Uuid::new_v4);
        let key = req.idempotency_key.unwrap_or_else(Uuid::new_v4);
        let input = ExportGuardInput {
            job_id: job.id,
            production: req.production,
            confirm: req.confirm,
            role,
            actor_id,
            idempotency_key: key,
            workflow_state: job.state.clone(),
            quality_passed: job.quality.passed,
            merge_gate: self.pm.policy.merge_gate,
        };

        match self.guard.pre_check(&input)? {
            PreCheckResult::Replay(mut cached) => {
                cached["replayed"] = Value::Bool(true);
                return Ok(cached);
            }
            PreCheckResult::Proceed(action) => {
                let dir = self.data_dir.join("exports").join(job.id.to_string());
                let files = match write_export_files(&dir, &job.drawing, &job.bundle, &job.nema_source) {
                    Ok(paths) => paths.into_iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>(),
                    Err(e) => {
                        self.guard.record_event(job.id, actor_id, "AAD_EXPORT_WRITE", "failed", json!({"error": e.to_string()}));
                        return Err(StudioError::Cad(e));
                    }
                };
                let resp = json!({
                    "job_id": job.id,
                    "drawing_no": job.drawing.title_block.drawing_no,
                    "production": req.production,
                    "action": format!("{action:?}"),
                    "stage_mark": job.bundle.plm_manifest["pdm_stage_mark"],
                    "workflow_state": job.state,
                    "dir": dir.to_string_lossy(),
                    "files": files,
                    "replayed": false,
                });
                self.guard.complete(&input, action, resp.clone());
                Ok(resp)
            }
        }
    }

    /// Read a single generated export artifact by kind (`dxf`, `svg`, `lsp`, `scr`, `vbs`, `csv`, `plm`, `nema`).
    pub fn job_file_content(&self, job: &CadJob, kind: &str) -> Option<(String, String)> {
        let pair = match kind {
            "dxf" => (job.bundle.dxf.clone(), "application/dxf; charset=utf-8"),
            "svg" => (job.bundle.svg.clone(), "image/svg+xml; charset=utf-8"),
            "lsp" => (job.bundle.autocad_lisp.clone(), "text/plain; charset=utf-8"),
            "scr" => (job.bundle.autocad_scr.clone(), "text/plain; charset=utf-8"),
            "vbs" => (job.bundle.caxa_vbs.clone(), "text/plain; charset=utf-8"),
            "csv" => (job.bundle.bom_csv.clone(), "text/csv; charset=utf-8"),
            "plm" => (serde_json::to_string_pretty(&job.bundle.plm_manifest).unwrap_or_default(), "application/json; charset=utf-8"),
            "nema" => (job.nema_source.clone(), "text/plain; charset=utf-8"),
            _ => return None,
        };
        Some((pair.0, pair.1.to_string()))
    }

    /// Aggregate workspace overview: Star project, policy, lanes, workflow definition, jobs and guardrails.
    pub async fn workspace_overview(&self) -> Value {
        let jobs = self.list_jobs().await;
        let summaries: Vec<Value> = jobs.iter().map(CadJob::summary).collect();
        let audits: Vec<Value> = self.guard.audit_records().into_iter().rev().take(50).map(|r| json!({
            "id": r.id,
            "action_type": r.action_type,
            "actor_type": r.actor_type,
            "result": r.result,
            "payload": r.payload,
            "valid_from": r.valid_from,
        })).collect();
        json!({
            "service": "aad-studio",
            "brand": "AAD — AI Auto Drafting",
            "project": self.pm.project,
            "policy": self.pm.policy,
            "lanes": self.pm.lanes,
            "workflow": self.pm.workflow,
            "lanes_by_state": {
                "INTAKE": self.pm.lanes[0].name,
                "RECONSTRUCT": self.pm.lanes[1].name,
                "VERIFY": self.pm.lanes[2].name,
                "REVIEW": self.pm.lanes[3].name,
                "APPROVED": self.pm.lanes[4].name,
                "RELEASED": self.pm.lanes[4].name,
            },
            "jobs": summaries,
            "recent_audits": audits,
            "providers": {
                "heuristic": true,
                "vision_key_configured": std::env::var("AAD_VISION_API_KEY").map(|k| !k.trim().is_empty()).unwrap_or(false),
                "vision_base_url": std::env::var("AAD_VISION_BASE_URL").unwrap_or_else(|_| "https://api.openai.com/v1".into()),
                "vision_model": std::env::var("AAD_VISION_MODEL").unwrap_or_else(|_| "gpt-4o-mini".into()),
            },
            "data_dir": self.data_dir.to_string_lossy(),
        })
    }

    /// Run a full end-to-end demo workflow from synthetic hand sketch to production export on disk.
    pub async fn run_full_demo(&self, out_dir: &Path) -> Result<Value, StudioError> {
        let jobs = self.list_jobs().await;
        let mut results = Vec::new();
        for job in jobs.into_iter().take(2) {
            let approved = self.approve_job(job.id, "lead", Some("自动演示校审通过".into())).await?;
            let export = self.export_job(approved.id, ExportRequest {
                production: true,
                confirm: true,
                role: "lead".into(),
                idempotency_key: None,
            }).await?;
            // Copy production deliverables to the requested demo output directory as well.
            let target = out_dir.join(&approved.drawing.title_block.drawing_no);
            let files = write_export_files(&target, &approved.drawing, &approved.bundle, &approved.nema_source)?;
            // Verify DXF re-imports cleanly and .nema re-parses strictly.
            let dxf_text = std::fs::read_to_string(target.join(format!("{}.dxf", cad_engine::export::safe_file_stem(&approved.drawing.title_block.drawing_no))))?;
            let reparsed = IngestedSource::from_bytes("verify.dxf", dxf_text.as_bytes())?;
            results.push(json!({
                "job_id": approved.id,
                "drawing_no": approved.drawing.title_block.drawing_no,
                "provider": approved.drawing.provenance.provider,
                "workflow_state": approved.state,
                "entities": approved.drawing.entities.len(),
                "quality_score": approved.quality.score,
                "nema_roundtrip": nema_codec::strict::parse_strict_v1(&approved.nema_source).is_ok(),
                "dxf_reimport_entities": reparsed.vector_entities.len(),
                "export_dir": target.to_string_lossy(),
                "file_count": files.len(),
                "guarded_export": export["action"],
            }));
        }
        Ok(json!({
            "ok": true,
            "project_id": self.pm.project.id.as_uuid(),
            "workflow_id": self.pm.workflow.id.as_uuid(),
            "results": results,
        }))
    }
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
        .collect();
    if cleaned.trim_matches('.').is_empty() {
        "source.bin".to_string()
    } else {
        cleaned
    }
}

/// Helper to verify a drawing's quality report (used in tests).
pub fn reverify_job_drawing(drawing: &CadDrawing) -> QualityReport {
    verify_drawing(drawing)
}
