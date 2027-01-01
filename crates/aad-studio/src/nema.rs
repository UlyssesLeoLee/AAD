use crate::error::StudioError;
use domain_cad::CadDrawing;
use nema_codec::strict::{format_strict_v1, parse_strict_v1, Cell, Document, Domain, Mode};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A single collaborative edit / review trace entry stored in the `.nema` sidecar.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NemaTraceEntry {
    /// Editor or approver label.
    pub editor: String,
    /// ISO-8601 timestamp.
    pub edited_at: String,
    /// Change summary.
    pub change: String,
}

/// Context metadata linking a drawing to its Star project, workflow and lane identifiers.
#[derive(Debug, Clone)]
pub struct NemaContext {
    /// AAD job UUID.
    pub job_id: String,
    /// Star WorkItem UUID (stringified).
    pub work_item_id: String,
    /// Star WorkflowInstance UUID (stringified).
    pub workflow_instance_id: String,
    /// Star Project UUID (stringified).
    pub project_id: String,
    /// Current workflow state name (e.g. `REVIEW`).
    pub workflow_state: String,
    /// Current Lane display name.
    pub lane_name: String,
    /// DXF SHA-256 digest.
    pub dxf_sha256: String,
    /// NEMA revision counter (starts at 1, incremented on rework/approval).
    pub revision: u64,
    /// Collaborative trace entries.
    pub traces: Vec<NemaTraceEntry>,
}

fn cell(s: &str) -> Cell {
    let cleaned = s.replace('\u{3000}', " ").trim().to_string();
    if cleaned.is_empty() {
        Cell::Empty
    } else {
        Cell::Value(cleaned)
    }
}

fn table_domain(id: u64, revision: u64, columns: &[&str], rows: Vec<Vec<Cell>>) -> Domain {
    Domain {
        mode: Mode::Table,
        id,
        revision,
        columns: Some(columns.iter().map(|c| c.to_string()).collect()),
        explicit_header: true,
        declared_width: None,
        records: rows,
    }
}

/// Build a strict NEMA document + canonical text verified by lossless round-trip parsing.
///
/// Layout follows Star's convention: domain 1 = 5W1H task header, domain 2 = Field/Value metadata
/// (contains the `file` row consumed by frontend `taskViewFromStrictDocument`), domain 3 = edit trace
/// log, domain 4 = BOM parts table. All u64 ids are converted to strings in `ast_json` for JavaScript.
pub fn build_nema_document(
    drawing: &CadDrawing,
    ctx: &NemaContext,
) -> Result<(String, Value), StudioError> {
    let rev = ctx.revision.max(1);
    let five_w_one_h = Domain {
        mode: Mode::FiveWOneH,
        id: 1,
        revision: rev,
        columns: None,
        explicit_header: false,
        declared_width: None,
        records: vec![vec![
            cell(&format!("{}（{}）CAD 自动出图与校审", drawing.title_block.title, drawing.title_block.drawing_no)),
            cell("将设计图/手画资料转换为符合 GB/T 图框的可制造工程图并对接 CAXA/PLM"),
            cell(&format!("提供方 {}；几何约束 {}；尺寸 {}；经 Star 工作流人工校审门禁", drawing.provenance.provider, drawing.constraints.len(), drawing.dimensions.len())),
            cell("cad-engine,aad-studio,project_admin"),
            cell(&drawing.provenance.created_at.to_rfc3339()),
            cell(&format!("{} -> {}.dxf", drawing.provenance.source_filename, safe_name(&drawing.title_block.drawing_no))),
        ]],
    };

    let meta_rows = vec![
        vec![cell("file"), cell(&format!("{}.dxf", safe_name(&drawing.title_block.drawing_no)))],
        vec![cell("drawing_no"), cell(&drawing.title_block.drawing_no)],
        vec![cell("title"), cell(&drawing.title_block.title)],
        vec![cell("material"), cell(&drawing.title_block.material)],
        vec![cell("scale"), cell(&drawing.title_block.scale_label)],
        vec![cell("paper"), cell(&format!("{:?}", drawing.paper))],
        vec![cell("workflow_state"), cell(&ctx.workflow_state)],
        vec![cell("lane"), cell(&ctx.lane_name)],
        vec![cell("provider"), cell(&drawing.provenance.provider)],
        vec![cell("confidence"), cell(&format!("{:.2}", drawing.provenance.confidence))],
        vec![cell("source_sha256"), cell(&drawing.provenance.source_sha256)],
        vec![cell("dxf_sha256"), cell(&ctx.dxf_sha256)],
        vec![cell("job_id"), cell(&ctx.job_id)],
        vec![cell("work_item_id"), cell(&ctx.work_item_id)],
        vec![cell("workflow_instance_id"), cell(&ctx.workflow_instance_id)],
        vec![cell("project_id"), cell(&ctx.project_id)],
        vec![cell("merge_gate"), cell("human_approval_required")],
    ];

    let trace_rows: Vec<Vec<Cell>> = ctx
        .traces
        .iter()
        .map(|t| vec![cell(&t.editor), cell(&t.edited_at), cell(&t.change)])
        .collect();

    let bom_rows: Vec<Vec<Cell>> = drawing
        .bom
        .iter()
        .map(|b| {
            vec![
                cell(&b.item_no.to_string()),
                cell(&b.code),
                cell(&b.name),
                cell(&b.quantity.to_string()),
                cell(&b.material),
                cell(&b.remark),
            ]
        })
        .collect();

    let mut domains = vec![
        five_w_one_h,
        table_domain(2, rev, &["Field", "Value"], meta_rows),
        table_domain(3, rev, &["Editor", "EditedAt", "Change"], trace_rows),
        table_domain(
            4,
            rev,
            &["ItemNo", "Code", "Name", "Quantity", "Material", "Remark"],
            bom_rows,
        ),
    ];
    // Keep domains stable even with empty traces (explicit_header tables allow 0 records).
    domains.shrink_to_fit();

    let doc = Document { domains };
    let text = format_strict_v1(&doc).map_err(|e| StudioError::Nema(e.to_string()))?;
    let parsed = parse_strict_v1(&text).map_err(|e| StudioError::Nema(e.to_string()))?;
    if parsed != doc {
        return Err(StudioError::Nema("round-trip AST mismatch".into()));
    }

    let mut ast_json = serde_json::to_value(&doc)?;
    if let Some(arr) = ast_json.get_mut("domains").and_then(Value::as_array_mut) {
        for d in arr {
            if let Some(id) = d.get("id").and_then(Value::as_u64) {
                d["id"] = Value::String(id.to_string());
            }
            if let Some(r) = d.get("revision").and_then(Value::as_u64) {
                d["revision"] = Value::String(r.to_string());
            }
        }
    }
    Ok((text, ast_json))
}

fn safe_name(drawing_no: &str) -> String {
    cad_engine::export::safe_file_stem(drawing_no)
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain_cad::{BomItem, Point2, SourceKind, TitleBlock};

    #[test]
    fn nema_strict_roundtrip_and_frontend_shape() {
        let mut d = CadDrawing::new(TitleBlock::default(), SourceKind::HandSketch, domain_cad::PaperSize::A3, "test-provider");
        d.entities.push(domain_cad::Entity::line(Point2::new(0.0, 0.0), Point2::new(100.0, 0.0), "OUTLINE"));
        d.bom.push(BomItem { item_no: 1, code: "AAD-01".into(), name: "法兰盘".into(), quantity: 1, material: "45钢".into(), remark: "".into() });
        let ctx = NemaContext {
            job_id: "j1".into(), work_item_id: "w1".into(), workflow_instance_id: "i1".into(), project_id: "p1".into(),
            workflow_state: "REVIEW".into(), lane_name: "04-人工校审与试制".into(), dxf_sha256: "abc".into(), revision: 1,
            traces: vec![NemaTraceEntry { editor: "aad-agent".into(), edited_at: "2027-01-01T00:00:00Z".into(), change: "生成初稿".into() }],
        };
        let (text, json) = build_nema_document(&d, &ctx).unwrap();
        assert!(text.starts_with(" \\?1 1"));
        assert_eq!(json["domains"][0]["id"], serde_json::json!("1"));
        assert_eq!(json["domains"][1]["mode"], serde_json::json!("table"));
        let cols = json["domains"][1]["columns"].as_array().unwrap();
        assert_eq!(cols[0], "Field");
    }
}
