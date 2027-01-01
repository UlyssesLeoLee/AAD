mod dxf;
mod scripts;

pub use dxf::to_dxf;
pub use scripts::{to_autocad_lisp, to_autocad_scr, to_caxa_vbs};

use domain_cad::{render_svg, BomItem, CadDrawing, SvgRenderOptions};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// In-memory collection of all export artifacts generated for a drawing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportBundle {
    /// AutoCAD R2000 ASCII DXF (primary cross-CAD interchange format; opens directly in CAXA/AutoCAD/ZWCAD).
    pub dxf: String,
    /// Standalone SVG preview including sheet frame, dimensions, title block and BOM.
    pub svg: String,
    /// AutoLISP `(entmake ...)` script (locale-independent).
    pub autocad_lisp: String,
    /// AutoCAD `.SCR` command script.
    pub autocad_scr: String,
    /// CAXA COM automation VBScript (`CAXA.Application` `AddLine`/`AddCircle`).
    pub caxa_vbs: String,
    /// CSV of the BOM / 明细栏.
    pub bom_csv: String,
    /// CAXA PDM/PLM integration metadata JSON (properties, stage mark, BOM, file hashes).
    pub plm_manifest: serde_json::Value,
}

/// Build all exports for a drawing. `workflow_state` comes from Star `domain-workflow` (e.g. `REVIEW`, `APPROVED`).
pub fn build_export_bundle(drawing: &CadDrawing, workflow_state: &str) -> ExportBundle {
    let dxf = to_dxf(drawing);
    let svg = render_svg(drawing, &SvgRenderOptions::light_paper());
    let autocad_lisp = to_autocad_lisp(drawing);
    let autocad_scr = to_autocad_scr(drawing);
    let caxa_vbs = to_caxa_vbs(drawing);
    let dxf_sha256 = hex::encode(Sha256::digest(dxf.as_bytes()));
    let stage_mark = if matches!(workflow_state, "RELEASED" | "APPROVED") {
        "C"
    } else {
        "S"
    };

    let mut bom_csv = String::from("序号,代号,名称,数量,材料,备注\n");
    for item in &drawing.bom {
        bom_csv.push_str(&format!(
            "{},{},{},{},{},{}\n",
            item.item_no,
            csv_cell(&item.code),
            csv_cell(&item.name),
            item.quantity,
            csv_cell(&item.material),
            csv_cell(&item.remark)
        ));
    }

    let plm_manifest = serde_json::json!({
        "schema_version": "aad-cad-plm/1.0",
        "drawing_id": drawing.id,
        "workflow_state": workflow_state,
        "pdm_stage_mark": stage_mark,
        "caxa_integration": {
            "primary_exchange": "DXF (AC1015, mm, UTF-8 escaped)",
            "native_open_steps": [
                "CAXA 电子图板 → 文件 → 打开 → 选择同名 .dxf（或在命令行执行 open 选择该 DXF）",
                "核对图幅/标题栏模板（GB/T A3/A4 模板）与图层线型（粗实线、中心线、虚线）",
                "PDM 集成组件回填图号/名称/材料/比例/阶段标记及明细栏字段",
                "另存为 CAXA 原生 .exb 或导出 PDF 归档至 CAXA PLM"
            ],
            "script_editor_path": "工具 → 宏 / 脚本编辑器 或 cscript 执行同名 _caxa.vbs（COM: CAXA.Application）",
            "crx_path": "深度二次开发可基于官方 ObjectCRX (CRX) C++ SDK 与 PDM/Info/View 组件对接 PLM 属性与电子签名",
            "plm_api_note": "PLM/PDM REST/WebService 端点因企业部署实例而异，本清单提供标准字段映射供 AAD 侧适配器推送"
        },
        "pdm_properties": {
            "图号": drawing.title_block.drawing_no,
            "名称": drawing.title_block.title,
            "材料标记": drawing.title_block.material,
            "比例": drawing.scale_label(),
            "重量": drawing.title_block.mass_kg,
            "设计": drawing.title_block.designer,
            "校核": drawing.title_block.checker,
            "批准": drawing.title_block.approver,
            "单位名称": drawing.title_block.company,
            "张数": drawing.title_block.sheets_total,
            "张次": drawing.title_block.sheet_no,
            "阶段标记": stage_mark,
        },
        "title_block": drawing.title_block,
        "bom": drawing.bom.iter().map(|b| serde_json::json!({
            "item_no": b.item_no, "code": b.code, "name": b.name,
            "quantity": b.quantity, "material": b.material, "remark": b.remark
        })).collect::<Vec<_>>(),
        "traceability": {
            "source_filename": drawing.provenance.source_filename,
            "source_sha256": drawing.provenance.source_sha256,
            "dxf_sha256": dxf_sha256,
            "provider": drawing.provenance.provider,
            "confidence": drawing.provenance.confidence,
            "entity_count": drawing.entities.len(),
            "dimension_count": drawing.dimensions.len(),
            "constraint_count": drawing.constraints.len(),
        }
    });

    ExportBundle {
        dxf,
        svg,
        autocad_lisp,
        autocad_scr,
        caxa_vbs,
        bom_csv,
        plm_manifest,
    }
}

fn csv_cell(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Sanitize a drawing number into a safe file stem (no path separators or traversal sequences).
pub fn safe_file_stem(drawing_no: &str) -> String {
    let cleaned: String = drawing_no
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' })
        .collect();
    let trimmed = cleaned.trim_matches('.');
    if trimmed.is_empty() {
        "AAD_DRAWING".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Persist export bundle + `.nema` sidecar to a directory and return created file paths.
pub fn write_export_files(
    dir: &Path,
    drawing: &CadDrawing,
    bundle: &ExportBundle,
    nema_source: &str,
) -> Result<Vec<PathBuf>, crate::CadEngineError> {
    std::fs::create_dir_all(dir)?;
    let stem = safe_file_stem(&drawing.title_block.drawing_no);
    let files = [
        (format!("{stem}.dxf"), bundle.dxf.clone()),
        (format!("{stem}.svg"), bundle.svg.clone()),
        (format!("{stem}_autocad.lsp"), bundle.autocad_lisp.clone()),
        (format!("{stem}_autocad.scr"), bundle.autocad_scr.clone()),
        (format!("{stem}_caxa.vbs"), bundle.caxa_vbs.clone()),
        (format!("{stem}_BOM.csv"), bundle.bom_csv.clone()),
        (format!("{stem}_PLM.json"), serde_json::to_string_pretty(&bundle.plm_manifest).unwrap_or_default()),
        (format!("{stem}.nema"), nema_source.to_string()),
    ];
    let mut out = Vec::with_capacity(files.len());
    for (name, content) in files {
        let path = dir.join(name);
        std::fs::write(&path, content.as_bytes())?;
        out.push(path);
    }
    Ok(out)
}

/// Small helper re-export so callers can build empty BOM safely when needed.
pub fn empty_bom() -> Vec<BomItem> {
    Vec::new()
}
