use crate::service::{AadStudio, CreateJobRequest, ExportRequest};
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::Arc;
use tower_http::cors::{Any, CorsLayer};
use uuid::Uuid;

#[derive(Debug, Deserialize)]
struct ApproveBody {
    #[serde(default = "default_lead")]
    role: String,
    #[serde(default)]
    note: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ReworkBody {
    reason: String,
    #[serde(default)]
    extra_hint: Option<String>,
    #[serde(default = "default_lead")]
    role: String,
}

#[derive(Debug, Deserialize)]
struct DemoBody {
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    reference_target_mm: Option<f64>,
}

fn default_lead() -> String {
    "lead".to_string()
}

/// Build the axum `Router` for AAD Studio REST API.
pub fn router(studio: Arc<AadStudio>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);
    Router::new()
        .route("/api/aad/health", get(health))
        .route("/api/aad/workspace", get(workspace))
        .route("/api/aad/jobs", get(list_jobs).post(create_job))
        .route("/api/aad/jobs/{id}", get(get_job))
        .route("/api/aad/jobs/{id}/approve", post(approve_job))
        .route("/api/aad/jobs/{id}/release", post(release_job))
        .route("/api/aad/jobs/{id}/rework", post(rework_job))
        .route("/api/aad/jobs/{id}/export", post(export_job))
        .route("/api/aad/jobs/{id}/file/{kind}", get(job_file))
        .route("/api/aad/demo", post(run_demo))
        .layer(DefaultBodyLimit::max(50 * 1024 * 1024))
        .layer(cors)
        .with_state(studio)
}

/// Serve the AAD HTTP API on `bind` until the server stops.
pub async fn serve(studio: Arc<AadStudio>, bind: SocketAddr) -> Result<(), crate::StudioError> {
    let app = router(studio);
    let listener = tokio::net::TcpListener::bind(bind)
        .await
        .map_err(|e| crate::StudioError::Storage(format!("无法绑定 {bind}: {e}")))?;
    axum::serve(listener, app)
        .await
        .map_err(|e| crate::StudioError::Storage(format!("HTTP 服务退出: {e}")))
}

async fn health(State(studio): State<Arc<AadStudio>>) -> Json<Value> {
    let _ = studio;
    Json(json!({"status": "ok", "service": "aad-studio", "brand": "AAD — AI Auto Drafting"}))
}

async fn workspace(State(studio): State<Arc<AadStudio>>) -> Json<Value> {
    Json(studio.workspace_overview().await)
}

async fn list_jobs(State(studio): State<Arc<AadStudio>>) -> Json<Value> {
    let jobs = studio.list_jobs().await;
    let summaries: Vec<Value> = jobs.iter().map(|j| j.summary()).collect();
    Json(json!({"jobs": summaries, "count": summaries.len()}))
}

async fn create_job(
    State(studio): State<Arc<AadStudio>>,
    Json(req): Json<CreateJobRequest>,
) -> Result<Json<Value>, crate::StudioError> {
    let job = studio.create_job(req).await?;
    Ok(Json(json!({"ok": true, "job": job})))
}

async fn get_job(
    State(studio): State<Arc<AadStudio>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, crate::StudioError> {
    let uuid = parse_uuid(&id)?;
    let job = studio.get_job(uuid).await?;
    Ok(Json(json!({"ok": true, "job": job})))
}

async fn approve_job(
    State(studio): State<Arc<AadStudio>>,
    Path(id): Path<String>,
    body: Result<Json<ApproveBody>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<Value>, crate::StudioError> {
    let uuid = parse_uuid(&id)?;
    let parsed = match body {
        Ok(Json(b)) => b,
        Err(_) => ApproveBody { role: default_lead(), note: None },
    };
    let job = studio.approve_job(uuid, &parsed.role, parsed.note).await?;
    Ok(Json(json!({"ok": true, "job": job})))
}

async fn release_job(
    State(studio): State<Arc<AadStudio>>,
    Path(id): Path<String>,
    body: Result<Json<ApproveBody>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<Value>, crate::StudioError> {
    let uuid = parse_uuid(&id)?;
    let role = match body {
        Ok(Json(b)) => b.role,
        Err(_) => default_lead(),
    };
    let job = studio.release_job(uuid, &role).await?;
    Ok(Json(json!({"ok": true, "job": job})))
}

async fn rework_job(
    State(studio): State<Arc<AadStudio>>,
    Path(id): Path<String>,
    Json(body): Json<ReworkBody>,
) -> Result<Json<Value>, crate::StudioError> {
    let uuid = parse_uuid(&id)?;
    let job = studio.rework_job(uuid, body.reason, body.extra_hint, &body.role).await?;
    Ok(Json(json!({"ok": true, "job": job})))
}

async fn export_job(
    State(studio): State<Arc<AadStudio>>,
    Path(id): Path<String>,
    Json(req): Json<ExportRequest>,
) -> Result<Json<Value>, crate::StudioError> {
    let uuid = parse_uuid(&id)?;
    let result = studio.export_job(uuid, req).await?;
    Ok(Json(result))
}

async fn job_file(
    State(studio): State<Arc<AadStudio>>,
    Path((id, kind)): Path<(String, String)>,
) -> Result<Response, crate::StudioError> {
    let uuid = parse_uuid(&id)?;
    let job = studio.get_job(uuid).await?;
    let (content, mime) = studio
        .job_file_content(&job, &kind)
        .ok_or_else(|| crate::StudioError::BadRequest(format!("未知文件类型 `{kind}`（可选 dxf/svg/lsp/scr/vbs/csv/plm/nema）")))?;
    let ext = match kind.as_str() {
        "lsp" => "lsp",
        "scr" => "scr",
        "vbs" => "vbs",
        "csv" => "csv",
        "plm" => "json",
        "nema" => "nema",
        other => other,
    };
    let fname = format!("{}{}", cad_engine::export::safe_file_stem(&job.drawing.title_block.drawing_no), if kind == "lsp" || kind == "scr" || kind == "vbs" { format!("_{kind}") } else { String::new() });
    let download_name = format!("{fname}.{ext}");
    let mut res = (StatusCode::OK, content).into_response();
    let headers = res.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&mime) {
        headers.insert(header::CONTENT_TYPE, v);
    }
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{download_name}\"")) {
        headers.insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(res)
}

async fn run_demo(
    State(studio): State<Arc<AadStudio>>,
    body: Result<Json<DemoBody>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<Value>, crate::StudioError> {
    let parsed = match body {
        Ok(Json(b)) => b,
        Err(_) => DemoBody { kind: None, provider: None, reference_target_mm: None },
    };
    let kind = parsed.kind.unwrap_or_else(|| "sketch".to_string());
    let provider = parsed.provider.unwrap_or_else(|| "heuristic".to_string());
    let seq = Uuid::new_v4().simple().to_string()[..6].to_uppercase();
    let req = match kind.as_str() {
        "sketch" => CreateJobRequest {
            filename: format!("hand_sketch_{seq}.png"),
            content_base64: Some(base64::Engine::encode(&base64::engine::general_purpose::STANDARD, cad_engine::demo_sketch_png())),
            text: None,
            options: cad_engine::PipelineOptions {
                provider,
                drawing_no: Some(format!("AAD-SK-{seq}")),
                title: Some("手画法兰盘草图".into()),
                reference_target_mm: Some(parsed.reference_target_mm.unwrap_or(160.0)),
                prompt_hint: Some("总长 160 毫米手画法兰盘".into()),
                ..cad_engine::PipelineOptions::default()
            },
        },
        "flange" | "bracket" | "plate" | "shaft" => {
            let text = match kind.as_str() {
                "flange" => "法兰盘 外径120 内孔40 四个直径10螺栓孔 厚20".to_string(),
                "bracket" => "角支架 宽80 高100 厚10 安装孔直径10".to_string(),
                "shaft" => "传动轴 总长220 直径30".to_string(),
                _ => "画一个120×80的安装板，四个直径10的孔，板厚12".to_string(),
            };
            CreateJobRequest {
                filename: format!("parametric_{kind}_{seq}.txt"),
                content_base64: None,
                text: Some(text),
                options: cad_engine::PipelineOptions {
                    provider,
                    drawing_no: Some(format!("AAD-PM-{seq}")),
                    reference_target_mm: parsed.reference_target_mm,
                    ..cad_engine::PipelineOptions::default()
                },
            }
        }
        other => {
            return Err(crate::StudioError::BadRequest(format!("未知演示类型 `{other}`，可选 sketch / flange / bracket / plate / shaft")));
        }
    };
    let job = studio.create_job(req).await?;
    Ok(Json(json!({"ok": true, "job": job})))
}

fn parse_uuid(s: &str) -> Result<Uuid, crate::StudioError> {
    Uuid::parse_str(s).map_err(|_| crate::StudioError::BadRequest(format!("无效 UUID `{s}`")))
}
