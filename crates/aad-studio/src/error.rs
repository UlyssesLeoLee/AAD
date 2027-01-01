use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

/// Unified error type for AAD Studio orchestration, guardrails and HTTP API.
#[derive(Debug, thiserror::Error)]
pub enum StudioError {
    /// CAD pipeline or file decoding failure.
    #[error("CAD 引擎错误: {0}")]
    Cad(#[from] cad_engine::CadEngineError),
    /// Star `domain-project` error.
    #[error("项目服务错误: {0}")]
    Project(String),
    /// Star `domain-workflow` error.
    #[error("工作流错误: {0}")]
    Workflow(String),
    /// NEMA strict codec error.
    #[error(".nema 规约错误: {0}")]
    Nema(String),
    /// Guardrail rejection (RBAC, confirmation or merge gate).
    #[error("{message}")]
    Guard {
        /// Stable error code (e.g. `ACTION_DENIED_BY_RBAC`).
        code: String,
        /// Human-readable message.
        message: String,
        /// HTTP status code to return.
        status: u16,
    },
    /// Job not found.
    #[error("图纸任务不存在: {0}")]
    JobNotFound(String),
    /// Invalid client request.
    #[error("请求参数无效: {0}")]
    BadRequest(String),
    /// Filesystem or serialization error.
    #[error("存储错误: {0}")]
    Storage(String),
}

impl From<std::io::Error> for StudioError {
    fn from(e: std::io::Error) -> Self {
        Self::Storage(e.to_string())
    }
}

impl From<serde_json::Error> for StudioError {
    fn from(e: serde_json::Error) -> Self {
        Self::Storage(e.to_string())
    }
}

impl StudioError {
    /// HTTP status code for this error.
    pub fn status_code(&self) -> StatusCode {
        match self {
            Self::Guard { status, .. } => StatusCode::from_u16(*status).unwrap_or(StatusCode::FORBIDDEN),
            Self::JobNotFound(_) => StatusCode::NOT_FOUND,
            Self::BadRequest(_) | Self::Cad(_) | Self::Nema(_) => StatusCode::BAD_REQUEST,
            Self::Workflow(msg) => {
                if msg.contains("permission denied") || msg.contains("Permission") || msg.contains("权限") || msg.contains("审批") {
                    StatusCode::FORBIDDEN
                } else {
                    StatusCode::CONFLICT
                }
            }
            Self::Project(_) | Self::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// Stable machine-readable error code.
    pub fn code(&self) -> String {
        match self {
            Self::Guard { code, .. } => code.clone(),
            Self::JobNotFound(_) => "JOB_NOT_FOUND".into(),
            Self::Workflow(_) => "WORKFLOW_TRANSITION_DENIED".into(),
            Self::Project(_) => "PROJECT_SERVICE_ERROR".into(),
            Self::Cad(_) => "CAD_PIPELINE_ERROR".into(),
            Self::Nema(_) => "NEMA_CODEC_ERROR".into(),
            Self::BadRequest(_) => "BAD_REQUEST".into(),
            Self::Storage(_) => "STORAGE_ERROR".into(),
        }
    }
}

impl IntoResponse for StudioError {
    fn into_response(self) -> Response {
        let status = self.status_code();
        let body = json!({
            "ok": false,
            "error": {
                "code": self.code(),
                "message": self.to_string(),
            }
        });
        (status, axum::Json(body)).into_response()
    }
}
