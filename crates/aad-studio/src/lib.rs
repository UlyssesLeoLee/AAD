//! `aad-studio` — AAD 项目与出图编排层。
//!
//! 复用 Star 的 `domain-project`（项目/策略/Lane）、`domain-workflow`（状态机/审批守卫/审计历史）、
//! `nema-codec`（strict `.nema` 文件即任务）、`action-engine`（RBAC/二次确认/幂等/不可篡改审计）
//! 与 `domain-llm`，将 `cad-engine` 的 AI 出图能力纳入可管理的工程项目流程。

#![forbid(unsafe_code)]

/// Error types for AAD Studio orchestration.
pub mod error;
/// HTTP REST service built on axum.
pub mod http;
/// Export RBAC, confirmation, idempotency and audit guardrails from Star `action-engine`.
pub mod guard;
/// Strict `.nema` sidecar generation using Star `nema-codec`.
pub mod nema;
/// Star project, lane and workflow bootstrap (`domain-project`, `domain-workflow`).
pub mod pm;
/// Main orchestration service connecting `cad-engine` with Star domain services.
pub mod service;

pub use error::StudioError;
pub use service::{AadStudio, CreateJobRequest, ExportRequest};
