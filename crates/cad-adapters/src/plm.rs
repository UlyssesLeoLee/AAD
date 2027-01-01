//! CAXA PDM property mapping and PLM payload validation.

use crate::caxa::CaxaImportPlan;
use crate::error::AdapterError;
use crate::validate::{require_finite, validate_drawing_number};
use domain_cad::CadDrawing;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// CAXA / GB/T native title-block property keys used in `<图号>_PLM.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PdmProperties {
    /// 图号 (drawing number).
    #[serde(rename = "图号")]
    pub drawing_no: String,
    /// 名称 (drawing title).
    #[serde(rename = "名称")]
    pub name: String,
    /// 材料标记 (material mark).
    #[serde(rename = "材料标记")]
    pub material_mark: String,
    /// 比例 (scale label, e.g. `1:1`).
    #[serde(rename = "比例")]
    pub scale: String,
    /// 重量 (estimated mass in kg, may be `null`).
    #[serde(rename = "重量")]
    pub mass_kg: Option<f64>,
    /// 单位名称 (company / team).
    #[serde(rename = "单位名称")]
    pub company: String,
    /// 设计 (designer).
    #[serde(rename = "设计")]
    pub designer: String,
    /// 校核 (checker; may be empty before review).
    #[serde(rename = "校核")]
    pub checker: String,
    /// 批准 (approver; may be empty before approval).
    #[serde(rename = "批准")]
    pub approver: String,
    /// 张数 (total sheets).
    #[serde(rename = "张数")]
    pub sheets_total: u32,
    /// 张次 (current sheet number).
    #[serde(rename = "张次")]
    pub sheet_no: u32,
    /// 阶段标记 (`S` for REVIEW, `C` for APPROVED / RELEASED).
    #[serde(rename = "阶段标记")]
    pub stage_marker: String,
}

/// One BOM / 明细栏 row aligned with `<图号>_BOM.csv` and `_PLM.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlmBomRow {
    /// 1-based item sequence number (序号).
    pub item_no: u32,
    /// Part / standard number (代号).
    pub code: String,
    /// Part name (名称).
    pub name: String,
    /// Quantity (数量).
    pub quantity: u32,
    /// Material mark (材料标记).
    pub material: String,
    /// Remark (备注).
    pub remark: String,
}

/// Complete, serializable PLM delivery payload generated from a [`CadDrawing`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlmPayload {
    /// Manifest schema identifier (`aad-cad-plm/1.0`).
    pub schema_version: String,
    /// Drawing UUID as a string.
    pub drawing_id: String,
    /// Source Star workflow state.
    pub workflow_state: String,
    /// Stage marker (`S` or `C`), serialized as `pdm_stage_mark`.
    #[serde(rename = "pdm_stage_mark")]
    pub stage_marker: String,
    /// CAXA PDM title-block property map with Chinese field keys.
    pub pdm_properties: PdmProperties,
    /// BOM rows.
    pub bom: Vec<PlmBomRow>,
    /// Honest DXF→EXB / COM / ObjectCRX integration steps as data.
    pub caxa_integration: CaxaImportPlan,
}

/// Maps a [`CadDrawing`] and a Star workflow state into a validated [`PlmPayload`].
#[derive(Debug, Clone, Copy, Default)]
pub struct PlmPropertyMapper;

impl PlmPropertyMapper {
    /// Construct the default mapper.
    pub const fn new() -> Self {
        Self
    }

    /// Resolve the CAXA PDM stage marker for a workflow state.
    ///
    /// `REVIEW` maps to `"S"` (校审阶段); `APPROVED` and `RELEASED` map to `"C"`
    /// (生产归档件). All other states (`INTAKE`, `RECONSTRUCT`, `VERIFY`, `REWORK`,
    /// `BLOCKED`) are rejected as [`AdapterError::UnsupportedWorkflowState`].
    pub fn stage_marker_for_state(workflow_state: &str) -> Result<&'static str, AdapterError> {
        match workflow_state {
            "REVIEW" => Ok("S"),
            "APPROVED" | "RELEASED" => Ok("C"),
            other => Err(AdapterError::UnsupportedWorkflowState(other.to_string())),
        }
    }

    /// Map `drawing` at `workflow_state` into a [`PlmPayload`] and validate it.
    pub fn map(
        &self,
        drawing: &CadDrawing,
        workflow_state: &str,
    ) -> Result<PlmPayload, AdapterError> {
        let stage_marker = Self::stage_marker_for_state(workflow_state)?;
        let tb = &drawing.title_block;
        let payload = PlmPayload {
            schema_version: "aad-cad-plm/1.0".to_string(),
            drawing_id: drawing.id.to_string(),
            workflow_state: workflow_state.to_string(),
            stage_marker: stage_marker.to_string(),
            pdm_properties: PdmProperties {
                drawing_no: tb.drawing_no.clone(),
                name: tb.title.clone(),
                material_mark: tb.material.clone(),
                scale: drawing.scale_label(),
                mass_kg: tb.mass_kg,
                company: tb.company.clone(),
                designer: tb.designer.clone(),
                checker: tb.checker.clone(),
                approver: tb.approver.clone(),
                sheets_total: tb.sheets_total,
                sheet_no: tb.sheet_no,
                stage_marker: stage_marker.to_string(),
            },
            bom: drawing
                .bom
                .iter()
                .map(|b| PlmBomRow {
                    item_no: b.item_no,
                    code: b.code.clone(),
                    name: b.name.clone(),
                    quantity: b.quantity,
                    material: b.material.clone(),
                    remark: b.remark.clone(),
                })
                .collect(),
            caxa_integration: CaxaImportPlan::default(),
        };
        validate_payload(&payload)?;
        Ok(payload)
    }
}

/// Validate required CAXA PDM fields, numeric sanity, BOM rows and stage marker legality.
pub fn validate_payload(payload: &PlmPayload) -> Result<(), AdapterError> {
    if payload.schema_version.trim().is_empty() {
        return Err(AdapterError::MissingRequiredProperty("schema_version".into()));
    }
    if payload.drawing_id.trim().is_empty() {
        return Err(AdapterError::MissingRequiredProperty("drawing_id".into()));
    }
    let expected_stage = PlmPropertyMapper::stage_marker_for_state(&payload.workflow_state)?;

    let p = &payload.pdm_properties;
    validate_drawing_number(&p.drawing_no)?;
    for (key, value) in [
        ("名称", p.name.as_str()),
        ("材料标记", p.material_mark.as_str()),
        ("比例", p.scale.as_str()),
        ("单位名称", p.company.as_str()),
        ("设计", p.designer.as_str()),
        ("阶段标记", p.stage_marker.as_str()),
    ] {
        if value.trim().is_empty() {
            return Err(AdapterError::MissingRequiredProperty(key.to_string()));
        }
    }
    if payload.stage_marker != expected_stage || p.stage_marker != expected_stage {
        return Err(AdapterError::InvalidStageMarker(format!(
            "payload={}, pdm_properties={}, expected={expected_stage}",
            payload.stage_marker, p.stage_marker
        )));
    }
    validate_scale(&p.scale)?;

    if p.sheets_total == 0 || p.sheet_no == 0 || p.sheet_no > p.sheets_total {
        return Err(AdapterError::InvalidNumericValue(format!(
            "张次/张数 out of range: {}/{}",
            p.sheet_no, p.sheets_total
        )));
    }
    if let Some(mass) = p.mass_kg {
        require_finite(mass, "重量")?;
        if mass < 0.0 {
            return Err(AdapterError::InvalidNumericValue(
                "重量 must be non-negative".to_string(),
            ));
        }
    }

    let mut seen_items = BTreeSet::new();
    for row in &payload.bom {
        if row.item_no == 0 {
            return Err(AdapterError::InvalidBom {
                item_no: row.item_no,
                reason: "item_no must be 1-based",
            });
        }
        if !seen_items.insert(row.item_no) {
            return Err(AdapterError::InvalidBom {
                item_no: row.item_no,
                reason: "duplicate item_no",
            });
        }
        if row.quantity == 0 {
            return Err(AdapterError::InvalidBom {
                item_no: row.item_no,
                reason: "quantity must be positive",
            });
        }
        if row.code.trim().is_empty() {
            return Err(AdapterError::MissingRequiredProperty(format!(
                "bom[{}].code",
                row.item_no
            )));
        }
        if row.name.trim().is_empty() {
            return Err(AdapterError::MissingRequiredProperty(format!(
                "bom[{}].name",
                row.item_no
            )));
        }
    }
    Ok(())
}

fn validate_scale(scale: &str) -> Result<(), AdapterError> {
    let mut parts = scale.split(':');
    let numerator = parts
        .next()
        .and_then(|s| s.trim().parse::<f64>().ok())
        .ok_or_else(|| AdapterError::InvalidNumericValue(format!("比例 `{scale}` is not N:M")))?;
    let denominator = parts
        .next()
        .and_then(|s| s.trim().parse::<f64>().ok())
        .ok_or_else(|| AdapterError::InvalidNumericValue(format!("比例 `{scale}` is not N:M")))?;
    if parts.next().is_some() || !numerator.is_finite() || !denominator.is_finite()
        || numerator <= 0.0
        || denominator <= 0.0
    {
        return Err(AdapterError::InvalidNumericValue(format!(
            "比例 `{scale}` must be positive finite N:M"
        )));
    }
    Ok(())
}
