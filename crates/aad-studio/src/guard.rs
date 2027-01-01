use crate::error::StudioError;
use action_engine::rbac::{require_confirm_or_die, require_permission, Role, User};
use action_engine::{ActionType, AuditWriter, IdempotencyRecord, IdempotencyStore};
use chrono::Utc;
use serde_json::{json, Value};
use uuid::Uuid;

/// Parse a role string from HTTP/CLI input into Star `action-engine` `Role`.
pub fn parse_role(raw: &str) -> Result<Role, StudioError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "owner" => Ok(Role::Owner),
        "lead" => Ok(Role::Lead),
        "pm" => Ok(Role::PM),
        "viewer" => Ok(Role::Viewer),
        "sre" => Ok(Role::SRE),
        other => Err(StudioError::BadRequest(format!(
            "未知导出角色 `{other}`，可选: owner / lead / pm / viewer / sre"
        ))),
    }
}

/// Input describing a guarded export side-effect request.
pub struct ExportGuardInput {
    /// Job / worktree UUID.
    pub job_id: Uuid,
    /// `true` for production release export (`Archive`, Warning, needs confirm); `false` for draft package (`Open`, Safe).
    pub production: bool,
    /// Whether the human confirmed the Warning action.
    pub confirm: bool,
    /// RBAC role of the requester.
    pub role: Role,
    /// Acting user UUID.
    pub actor_id: Uuid,
    /// Idempotency key for replay protection.
    pub idempotency_key: Uuid,
    /// Current Star workflow state name.
    pub workflow_state: String,
    /// Quality verification gate result.
    pub quality_passed: bool,
    /// Project policy `merge_gate` (human release required).
    pub merge_gate: bool,
}

/// Result of guard pre-check: either replay cached output or proceed with execution.
pub enum PreCheckResult {
    /// Cached result from a prior identical idempotency key (no re-execution).
    Replay(Value),
    /// Proceed with the mapped Star `ActionType`.
    Proceed(ActionType),
}

/// Wraps Star `action-engine` RBAC, confirmation, 24h idempotency store and append-only `AuditWriter`.
#[derive(Default)]
pub struct ExportGuard {
    idempotency: IdempotencyStore,
    audit: AuditWriter,
}

impl ExportGuard {
    /// Create a new guard instance.
    pub fn new() -> Self {
        Self::default()
    }

    /// Validate workflow state, merge gate, RBAC and confirmation, then check idempotency cache.
    pub fn pre_check(&self, input: &ExportGuardInput) -> Result<PreCheckResult, StudioError> {
        let action = if input.production {
            ActionType::Archive
        } else {
            ActionType::Open
        };

        if input.production {
            if input.merge_gate && !matches!(input.workflow_state.as_str(), "APPROVED" | "RELEASED") {
                return Err(self.fail(input, action, "ACTION_DENIED_BY_MERGE_READINESS", "项目开启 merge_gate：生产导出必须先由 project_admin 在 REVIEW 状态完成审批（APPROVED/RELEASED）", 409));
            }
            if !input.quality_passed {
                return Err(self.fail(input, action, "ACTION_DENIED_BY_MERGE_READINESS", "图纸质量检查未通过（存在 Error 级问题），禁止生产导出", 409));
            }
        } else if input.workflow_state == "BLOCKED" {
            return Err(self.fail(input, action, "ACTION_DENIED_BY_MERGE_READINESS", "当前任务处于 BLOCKED 阻塞状态，请先解决识别/校核问题", 409));
        }

        let user = User::new(input.actor_id, input.role);
        if let Err(e) = require_permission(&user, action) {
            return Err(self.fail(input, action, &e.code, &e.message, 403));
        }
        if let Err(e) = require_confirm_or_die(action, input.confirm) {
            return Err(self.fail(input, action, &e.code, &e.message, 409));
        }

        if let Some(record) = self.idempotency.check(input.idempotency_key) {
            return Ok(PreCheckResult::Replay(record.result));
        }
        Ok(PreCheckResult::Proceed(action))
    }

    /// Record successful execution into the 24h idempotency store and append-only audit log.
    pub fn complete(&self, input: &ExportGuardInput, action: ActionType, result: Value) {
        self.idempotency.record(IdempotencyRecord {
            key: input.idempotency_key,
            worktree_id: input.job_id,
            result: result.clone(),
            created_at: Utc::now(),
        });
        let actor_type = if input.production { "user" } else { "agent_or_user" };
        let _ = self.audit.append(
            format!("AAD_EXPORT_{action:?}"),
            input.job_id,
            input.actor_id,
            actor_type,
            "success",
            input.idempotency_key,
            result,
        );
    }

    /// Record a non-export domain event (approval, rework, pipeline failure) into the same Star audit log.
    pub fn record_event(&self, worktree_id: Uuid, actor_id: Uuid, action_name: &str, result: &str, payload: Value) {
        let key = Uuid::new_v4();
        let _ = self.audit.append(action_name.to_string(), worktree_id, actor_id, "user_or_agent", result.to_string(), key, payload);
    }

    /// Read all audit records (SCD Type 2 append-only log).
    pub fn audit_records(&self) -> Vec<action_engine::AuditRecord> {
        self.audit.all()
    }

    fn fail(
        &self,
        input: &ExportGuardInput,
        action: ActionType,
        code: &str,
        message: &str,
        status: u16,
    ) -> StudioError {
        let _ = self.audit.append(
            format!("AAD_EXPORT_{action:?}"),
            input.job_id,
            input.actor_id,
            "user",
            "failed",
            input.idempotency_key,
            json!({"error_code": code, "reason": message, "workflow_state": input.workflow_state}),
        );
        StudioError::Guard {
            code: code.to_string(),
            message: message.to_string(),
            status,
        }
    }
}
