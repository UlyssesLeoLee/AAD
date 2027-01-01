//! `cad-engine` — AAD (AI Auto Drafting) 图转 CAD 核心引擎。
//!
//! 支持 DXF/PDF 矢量精确提取、PNG/BMP/PGM 本地确定性 CV（Otsu + Hough）、
//! OpenAI 兼容多模态视觉模型（GPT-4o / Qwen-VL / GLM-4V / vLLM）以及参数化中文尺寸模板；
//! 经几何规整（标定、横平竖直吸附、端点合并、约束推断）与质量校核后输出统一 `CadDrawing`，
//! 并导出 DXF、SVG、AutoLISP、SCR、CAXA VBScript、BOM CSV 与 PLM 属性清单。

#![forbid(unsafe_code)]

/// Raster geometry detector (Otsu threshold, Hough lines and circle voting).
pub mod cv;
/// Error types for CAD ingestion, recognition and export.
pub mod error;
/// DXF, SVG, AutoLISP, SCR, CAXA VBScript, BOM and PLM exporters.
pub mod export;
/// Format sniffing and DXF / PDF / PNG / BMP / PGM source extraction.
pub mod ingest;
/// Geometry calibration, H/V snapping, endpoint merge and constraint inference.
pub mod regularize;
/// Parametric mechanical templates and Chinese dimension hint parsing.
pub mod template;
/// Deterministic CAD drawing quality and completeness verification.
pub mod verify;
/// Offline heuristic and OpenAI-compatible multimodal vision providers.
pub mod vision;

pub use error::CadEngineError;
pub use export::{build_export_bundle, to_dxf, write_export_files, ExportBundle};
pub use ingest::{IngestedSource, RasterImage};
pub use regularize::{regularize_entities, RegularizeOptions, RegularizeReport};
pub use verify::{verify_drawing, IssueSeverity, QualityReport};
pub use vision::{HeuristicProvider, OpenAiVisionProvider, PipelineOptions, VisionProvider};

use domain_cad::{CadDrawing, Dimension, Point2, TitleBlock};

/// Complete output of the drawing/sketch-to-CAD pipeline.
#[derive(Debug, Clone)]
pub struct PipelineOutcome {
    /// Final regularized CAD drawing (model space in real mm + sheet metadata).
    pub drawing: CadDrawing,
    /// Deterministic quality gate report.
    pub quality: QualityReport,
    /// Regularization change statistics.
    pub regularization: RegularizeReport,
}

/// Run the full ingestion → recognition → regularization → verification pipeline.
///
/// Provider selection follows `options.provider`:
/// - `"heuristic"` (or `"local"`): offline deterministic pipeline only.
/// - `"openai"` (or `"vision"`): OpenAI-compatible multimodal model configured via env vars.
/// - `"auto"`: try multimodal model when `AAD_VISION_API_KEY` is configured, otherwise fall back to heuristic.
pub async fn run_pipeline(
    source: &IngestedSource,
    options: &PipelineOptions,
) -> Result<PipelineOutcome, CadEngineError> {
    let provider_name = options.provider.trim().to_ascii_lowercase();
    let (mut draft, provider_label) = match provider_name.as_str() {
        "heuristic" | "local" | "" => HeuristicProvider.analyze(source, options).await?,
        "openai" | "vision" => OpenAiVisionProvider::from_env(None)?.analyze(source, options).await?,
        "auto" => {
            if std::env::var("AAD_VISION_API_KEY").map(|k| !k.trim().is_empty()).unwrap_or(false) {
                OpenAiVisionProvider::from_env(None)?.analyze(source, options).await?
            } else {
                HeuristicProvider.analyze(source, options).await?
            }
        }
        other => {
            return Err(CadEngineError::ProviderNotConfigured(format!(
                "未知的识别提供方 `{other}`，可选值: heuristic / openai / auto"
            )))
        }
    };

    let reg_opts = RegularizeOptions {
        point_snap_mm: options.point_snap_mm.unwrap_or_else(|| {
            if provider_label == "heuristic-cv" { 2.0 } else { 1.0 }
        }),
        reference_source_mm: options.reference_source_mm,
        reference_target_mm: options.reference_target_mm,
        ..RegularizeOptions::default()
    };
    let reg = regularize_entities(&draft.entities, &draft.constraints, &reg_opts);

    // Keep dimension geometry aligned with calibrated model geometry.
    let calib = reg.report.calibration_factor;
    if (calib - 1.0).abs() > 1e-9 {
        for d in &mut draft.dimensions {
            match d {
                Dimension::Linear { p1, p2, offset_mm, .. } => {
                    *p1 = Point2::new(p1.x * calib, p1.y * calib);
                    *p2 = Point2::new(p2.x * calib, p2.y * calib);
                    *offset_mm *= calib;
                }
                Dimension::Diameter { center, diameter, .. } => {
                    *center = Point2::new(center.x * calib, center.y * calib);
                    *diameter *= calib;
                }
                Dimension::Radius { center, radius, .. } => {
                    *center = Point2::new(center.x * calib, center.y * calib);
                    *radius *= calib;
                }
            }
        }
    }

    let mut tb = TitleBlock::default();
    tb.title = options
        .title
        .clone()
        .or(draft.title.clone())
        .unwrap_or_else(|| default_title_for(&source.filename));
    if let Some(no) = &options.drawing_no {
        tb.drawing_no = no.clone();
    }
    tb.material = options.material.clone().or(draft.material).unwrap_or(tb.material);
    if let Some(company) = &options.company {
        tb.company = company.clone();
    }
    if let Some(designer) = &options.designer {
        tb.designer = designer.clone();
    }
    tb.scale_label = draft
        .scale_label
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| scale_label_for_factor(options.scale_factor));

    let mut drawing = CadDrawing::new(tb, source.source_kind, options.paper, &provider_label);
    drawing.scale_factor = if options.scale_factor > 0.0 { options.scale_factor } else { 1.0 };
    let constraint_count = reg.constraints.len();
    drawing.entities = reg.entities;
    drawing.dimensions = draft.dimensions;
    drawing.constraints = reg.constraints;
    drawing.bom = draft.bom;
    drawing.provenance.source_filename = source.filename.clone();
    drawing.provenance.source_sha256 = source.sha256.clone();
    drawing.provenance.confidence = draft.confidence.unwrap_or(0.6).clamp(0.0, 1.0);
    let mut notes = draft.notes.unwrap_or_default();
    if !source.ingest_notes.is_empty() {
        if !notes.is_empty() {
            notes.push('；');
        }
        notes.push_str(&source.ingest_notes.join("；"));
    }
    notes.push_str(&format!(
        "；规整：标定 ×{:.4}，横平竖直吸附 {} 条，端点合并 {} 组，新增中心线 {} 条，几何约束 {}",
        reg.report.calibration_factor,
        reg.report.hv_snapped_lines,
        reg.report.merged_endpoint_groups,
        reg.report.added_centerlines,
        constraint_count
    ));
    if !options.auto_approve {
        notes.push_str("；正式生产导出前须经过人工校审批准（Star 工作流 REVIEW → APPROVED 门禁）");
    }
    drawing.provenance.notes = notes;
    regularize::ensure_layers_present(&mut drawing.layers, &drawing.entities);

    let quality = verify_drawing(&drawing);
    Ok(PipelineOutcome {
        drawing,
        quality,
        regularization: reg.report,
    })
}

fn scale_label_for_factor(factor: f64) -> String {
    if (factor - 1.0).abs() < 1e-6 {
        "1:1".to_string()
    } else if factor < 1.0 {
        format!("1:{}", domain_cad::trim_float(1.0 / factor))
    } else {
        format!("{}:1", domain_cad::trim_float(factor))
    }
}

fn default_title_for(filename: &str) -> String {
    let stem = filename.rsplit_once('.').map(|(s, _)| s).unwrap_or(filename);
    if stem.trim().is_empty() {
        "AAD 零件图".to_string()
    } else {
        format!("{stem} 零件图")
    }
}

/// Generate a synthetic hand-sketched flange drawing (slightly jittered lines, concentric circles and noise)
/// as PNG bytes. Used by `aad demo` and tests to exercise the real offline CV pipeline end-to-end.
pub fn demo_sketch_png() -> Vec<u8> {
    let mut canvas = cv::RasterCanvas::new(900, 680);
    let wobble = |x: f64, y: f64| -> (f64, f64) { (x + 1.3 * (y * 0.07).sin(), y + 1.1 * (x * 0.05).cos()) };
    let p1 = wobble(180.0, 140.0);
    let p2 = wobble(720.0, 143.0);
    let p3 = wobble(718.0, 530.0);
    let p4 = wobble(183.0, 527.0);
    canvas.draw_line(p1, p2, 2.4, 25);
    canvas.draw_line(p2, p3, 2.4, 25);
    canvas.draw_line(p3, p4, 2.4, 25);
    canvas.draw_line(p4, p1, 2.4, 25);
    canvas.draw_circle((451.0, 334.0), 92.0, 2.4, 25);
    canvas.draw_circle((449.5, 335.5), 58.0, 2.2, 30);
    for (cx, cy) in [(265.0, 215.0), (635.0, 217.0), (264.0, 455.0), (634.0, 453.0)] {
        canvas.draw_circle((cx, cy), 24.0, 2.0, 35);
    }
    let mut seed: u64 = 42;
    for _ in 0..350 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let x = (seed >> 32) as u32 % 900;
        let y = ((seed >> 16) as u32 % 680) as i32;
        if x > 5 && y > 5 {
            canvas.draw_line((x as f64, y as f64), (x as f64 + 1.0, y as f64), 1.0, 190);
        }
    }
    canvas.into_image().to_png_bytes().expect("encode demo sketch PNG")
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain_cad::{PaperSize, SourceKind};

    #[tokio::test]
    async fn dxf_roundtrip_pipeline_preserves_geometry_and_exports() {
        let mut tb = TitleBlock::default();
        tb.drawing_no = "AAD-RT-001".into();
        let mut d = CadDrawing::new(tb, SourceKind::VectorExchange, PaperSize::A3, "unit-test");
        d.entities.push(domain_cad::Entity::line(Point2::new(0.0, 0.0), Point2::new(120.0, 0.0), "OUTLINE"));
        d.entities.push(domain_cad::Entity::circle(Point2::new(60.0, 40.0), 15.0, "OUTLINE"));
        d.bom.push(domain_cad::BomItem {
            item_no: 1,
            code: "AAD-001".into(),
            name: "测试板".into(),
            quantity: 1,
            material: "Q235".into(),
            remark: String::new(),
        });
        let dxf = to_dxf(&d);
        assert!(dxf.is_ascii(), "DXF must be ASCII-safe for cross-CAD encoding");
        let src = IngestedSource::from_bytes("roundtrip.dxf", dxf.as_bytes()).unwrap();
        let out = run_pipeline(&src, &PipelineOptions::default()).await.unwrap();
        assert!(out.quality.passed);
        assert!(out.drawing.entities.len() >= 2);
        let bundle = build_export_bundle(&out.drawing, "APPROVED");
        assert!(bundle.plm_manifest["pdm_stage_mark"] == serde_json::json!("C"));
        assert!(bundle.caxa_vbs.contains("CAXA.Application"));
    }

    #[tokio::test]
    async fn demo_hand_sketch_runs_through_cv_pipeline() {
        let png = demo_sketch_png();
        let src = IngestedSource::from_bytes("hand_sketch.png", &png).unwrap();
        assert_eq!(src.source_kind, SourceKind::HandSketch);
        let opts = PipelineOptions {
            reference_target_mm: Some(160.0),
            ..PipelineOptions::default()
        };
        let out = run_pipeline(&src, &opts).await.unwrap();
        assert_eq!(out.drawing.provenance.provider, "heuristic-cv");
        assert!(out.drawing.entities.len() >= 4, "expected detected circles/lines, got {}", out.drawing.entities.len());
    }
}
