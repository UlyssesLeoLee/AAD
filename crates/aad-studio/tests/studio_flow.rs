//! End-to-end integration tests for AAD Studio Star orchestration, guardrails and HTTP API.

use aad_studio::{AadStudio, CreateJobRequest, ExportRequest};
use std::path::PathBuf;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = tempfile::Builder::new()
        .prefix(&format!("aad-{tag}-"))
        .tempdir_in("F:/Temp")
        .expect("F:/Temp exists");
    dir.keep()
}

#[tokio::test]
async fn star_pm_workflow_guard_and_export_guard_work_end_to_end() {
    let dir = temp_dir("e2e");
    let studio = AadStudio::bootstrap(dir.clone()).await.unwrap();

    let overview = studio.workspace_overview().await;
    assert_eq!(overview["policy"]["merge_gate"], serde_json::json!(true));
    assert_eq!(overview["lanes"].as_array().unwrap().len(), 5);
    assert_eq!(overview["workflow"]["states"].as_array().unwrap().len(), 8);
    let jobs = studio.list_jobs().await;
    assert_eq!(jobs.len(), 2, "bootstrap seeds sketch CV and parametric demo jobs");
    let sketch_job = jobs
        .iter()
        .find(|j| j.drawing.provenance.provider == "heuristic-cv")
        .unwrap();
    assert_eq!(sketch_job.state, "REVIEW");

    // Unauthorized role fails inside Star Guard::RequireApproval.
    let denied = studio.approve_job(sketch_job.id, "viewer", None).await;
    assert!(denied.is_err());
    assert_eq!(denied.unwrap_err().status_code().as_u16(), 403);

    // Lead approves → Star workflow state becomes APPROVED.
    let approved = studio.approve_job(sketch_job.id, "lead", Some("测试批准".into())).await.unwrap();
    assert_eq!(approved.state, "APPROVED");
    assert_eq!(approved.bundle.plm_manifest["pdm_stage_mark"], serde_json::json!("C"));
    assert_eq!(approved.nema_ast["domains"][0]["id"], serde_json::json!("1"));
    assert!(nema_codec::strict::parse_strict_v1(&approved.nema_source).is_ok());

    // Production export blocked without confirm (merge gate + Warning confirmation).
    let no_confirm = studio.export_job(approved.id, ExportRequest {
        production: true, confirm: false, role: "lead".into(), idempotency_key: None,
    }).await;
    assert!(no_confirm.is_err());

    // Production export allowed for lead with confirm; idempotent replay avoids duplicate writes.
    let key = uuid::Uuid::new_v4();
    let ex1 = studio.export_job(approved.id, ExportRequest {
        production: true, confirm: true, role: "lead".into(), idempotency_key: Some(key),
    }).await.unwrap();
    assert_eq!(ex1["replayed"], serde_json::json!(false));
    let files = ex1["files"].as_array().unwrap();
    assert_eq!(files.len(), 8);
    for f in files {
        assert!(std::path::Path::new(f.as_str().unwrap()).exists());
    }
    let ex2 = studio.export_job(approved.id, ExportRequest {
        production: true, confirm: true, role: "lead".into(), idempotency_key: Some(key),
    }).await.unwrap();
    assert_eq!(ex2["replayed"], serde_json::json!(true));

    // PM role denied Archive permission even with confirm.
    let pm_export = studio.export_job(approved.id, ExportRequest {
        production: true, confirm: true, role: "pm".into(), idempotency_key: None,
    }).await;
    assert!(pm_export.is_err());

    // Rework triggers real re-run on source bytes and returns to REVIEW.
    let reworked = studio.rework_job(approved.id, "孔径标注偏小，请复核".into(), Some("总长 150".into()), "lead").await.unwrap();
    assert_eq!(reworked.state, "REVIEW");
    assert!(reworked.traces.iter().any(|t| t.change.contains("退回返工")));

    // Restore from disk into a brand-new Star PM bundle keeps jobs and workflow instances bound.
    let studio2 = AadStudio::bootstrap(dir.clone()).await.unwrap();
    let restored = studio2.get_job(reworked.id).await.unwrap();
    let approved_again = studio2.approve_job(restored.id, "owner", None).await.unwrap();
    assert_eq!(approved_again.state, "APPROVED");
}

#[tokio::test]
async fn http_router_serves_real_endpoints() {
    let dir = temp_dir("http");
    let studio = AadStudio::bootstrap(dir).await.unwrap();
    let app = aad_studio::http::router(studio);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let client = reqwest::Client::new();
    let base = format!("http://{addr}");
    let health: serde_json::Value = client.get(format!("{base}/api/aad/health")).send().await.unwrap().json().await.unwrap();
    assert_eq!(health["status"], "ok");

    let ws: serde_json::Value = client.get(format!("{base}/api/aad/workspace")).send().await.unwrap().json().await.unwrap();
    let job_id = ws["jobs"][0]["id"].as_str().unwrap().to_string();

    let dxf_resp = client.get(format!("{base}/api/aad/jobs/{job_id}/file/dxf")).send().await.unwrap();
    assert_eq!(dxf_resp.status(), 200);
    let dxf_text = dxf_resp.text().await.unwrap();
    assert!(dxf_text.contains("AC1015"));

    let param_req = CreateJobRequest {
        filename: "custom_plate.txt".into(),
        content_base64: None,
        text: Some("画一个150×90的安装板，四个直径12的孔".into()),
        options: cad_engine::PipelineOptions {
            drawing_no: Some("AAD-HTTP-001".into()),
            ..cad_engine::PipelineOptions::default()
        },
    };
    let created: serde_json::Value = client.post(format!("{base}/api/aad/jobs"))
        .json(&param_req)
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(created["ok"], true);

    // Bad workflow approval role via HTTP returns 403 JSON error.
    let pm_only_job: serde_json::Value = client.post(format!("{base}/api/aad/demo"))
        .json(&serde_json::json!({"kind": "bracket"}))
        .send().await.unwrap().json().await.unwrap();
    let demo_id = pm_only_job["job"]["id"].as_str().unwrap();
    let forbidden = client.post(format!("{base}/api/aad/jobs/{demo_id}/approve"))
        .json(&serde_json::json!({"role": "viewer"}))
        .send().await.unwrap();
    assert_eq!(forbidden.status(), 403);
}
