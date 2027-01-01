//! Unit tests for the deterministic CAXA / PLM adapter contracts.

use crate::{
    adapter_contract_markdown, escape_vbs_string, parse_receipt, validate_payload, AdapterError,
    CaxaBridge, CaxaImportPlan, CaxaStepBoundary, CaxaVbsAdapter, PdmProperties, PlmBomRow,
    PlmPayload, PlmPropertyMapper, PlmReceipt,
};
use domain_cad::{
    BomItem, CadDrawing, Entity, PaperSize, Point2, SourceKind, TitleBlock, LAYER_OUTLINE,
};
use serde_json::Value;

fn sample_drawing() -> CadDrawing {
    let mut d = CadDrawing::new(
        TitleBlock::default(),
        SourceKind::ParametricTemplate,
        PaperSize::A4,
        "unit-test",
    );
    d.entities.push(Entity::line(
        Point2::new(0.0, 0.0),
        Point2::new(50.0, 0.0),
        LAYER_OUTLINE,
    ));
    d.entities.push(Entity::circle(
        Point2::new(25.0, 25.0),
        10.0,
        LAYER_OUTLINE,
    ));
    d.bom.push(BomItem {
        item_no: 1,
        code: "GB/T 70.1-M8".to_string(),
        name: "内六角螺钉".to_string(),
        quantity: 4,
        material: "35钢".to_string(),
        remark: "发黑".to_string(),
    });
    d
}

fn sample_payload(state: &str) -> PlmPayload {
    PlmPropertyMapper::new().map(&sample_drawing(), state).unwrap()
}

#[test]
fn stage_marker_for_state_maps_s_and_c() {
    assert_eq!(PlmPropertyMapper::stage_marker_for_state("REVIEW"), Ok("S"));
    assert_eq!(PlmPropertyMapper::stage_marker_for_state("APPROVED"), Ok("C"));
    assert_eq!(PlmPropertyMapper::stage_marker_for_state("RELEASED"), Ok("C"));
    for (state, marker) in [("REVIEW", "S"), ("APPROVED", "C"), ("RELEASED", "C")] {
        let payload = sample_payload(state);
        assert_eq!(payload.stage_marker, marker);
        assert_eq!(payload.pdm_properties.stage_marker, marker);
        assert_eq!(payload.workflow_state, state);
        assert!(validate_payload(&payload).is_ok());
    }
}

#[test]
fn unsupported_workflow_states_are_rejected() {
    for state in [
        "INTAKE",
        "RECONSTRUCT",
        "VERIFY",
        "REWORK",
        "BLOCKED",
        "UNKNOWN",
        "",
    ] {
        assert!(matches!(
            PlmPropertyMapper::stage_marker_for_state(state),
            Err(AdapterError::UnsupportedWorkflowState(_))
        ));
        assert!(matches!(
            PlmPropertyMapper::new().map(&sample_drawing(), state),
            Err(AdapterError::UnsupportedWorkflowState(_))
        ));
    }
}

#[test]
fn required_pdm_fields_are_enforced() {
    let base = sample_payload("REVIEW");
    let mut empty_name = base.clone();
    empty_name.pdm_properties.name = String::new();
    assert!(matches!(
        validate_payload(&empty_name),
        Err(AdapterError::MissingRequiredProperty(k)) if k == "名称"
    ));

    let cases: Vec<(&str, fn(&mut PlmPayload))> = vec![
        ("材料标记", |p: &mut PlmPayload| p.pdm_properties.material_mark.clear()),
        ("比例", |p: &mut PlmPayload| p.pdm_properties.scale.clear()),
        ("单位名称", |p: &mut PlmPayload| p.pdm_properties.company.clear()),
        ("设计", |p: &mut PlmPayload| p.pdm_properties.designer.clear()),
        ("阶段标记", |p: &mut PlmPayload| p.pdm_properties.stage_marker.clear()),
        ("schema_version", |p: &mut PlmPayload| p.schema_version.clear()),
        ("drawing_id", |p: &mut PlmPayload| p.drawing_id.clear()),
    ];
    for (label, mutate) in cases {
        let mut bad = base.clone();
        mutate(&mut bad);
        assert!(
            matches!(&validate_payload(&bad), Err(AdapterError::MissingRequiredProperty(k)) if k == label),
            "expected MissingRequiredProperty({label})"
        );
    }

    let mut bad_no = base;
    bad_no.pdm_properties.drawing_no = String::new();
    assert!(matches!(
        validate_payload(&bad_no),
        Err(AdapterError::InvalidDrawingNumber(_))
    ));
}

#[test]
fn numeric_sanity_and_stage_marker_consistency_are_enforced() {
    let base = sample_payload("REVIEW");
    let mut cases = Vec::new();

    let mut p = base.clone();
    p.pdm_properties.sheet_no = 2;
    p.pdm_properties.sheets_total = 1;
    cases.push(p);

    let mut p = base.clone();
    p.pdm_properties.sheets_total = 0;
    cases.push(p);

    let mut p = base.clone();
    p.pdm_properties.mass_kg = Some(-0.5);
    cases.push(p);

    let mut p = base.clone();
    p.pdm_properties.mass_kg = Some(f64::NAN);
    cases.push(p);

    for bad_scale in ["0:1", "1:0", "abc", "1:2:3"] {
        let mut p = base.clone();
        p.pdm_properties.scale = bad_scale.to_string();
        cases.push(p);
    }
    for bad in cases {
        assert!(
            matches!(validate_payload(&bad), Err(AdapterError::InvalidNumericValue(_))),
            "expected InvalidNumericValue for {:?}",
            bad.pdm_properties.scale
        );
    }

    let mut inconsistent = base.clone();
    inconsistent.stage_marker = "C".to_string();
    assert!(matches!(
        validate_payload(&inconsistent),
        Err(AdapterError::InvalidStageMarker(_))
    ));

    let mut illegal = base;
    illegal.stage_marker = "Z".to_string();
    illegal.pdm_properties.stage_marker = "Z".to_string();
    assert!(matches!(
        validate_payload(&illegal),
        Err(AdapterError::InvalidStageMarker(_))
    ));
}

#[test]
fn bom_rows_map_and_validate() {
    let payload = sample_payload("APPROVED");
    assert_eq!(payload.bom.len(), 1);
    assert_eq!(payload.bom[0], PlmBomRow {
        item_no: 1,
        code: "GB/T 70.1-M8".to_string(),
        name: "内六角螺钉".to_string(),
        quantity: 4,
        material: "35钢".to_string(),
        remark: "发黑".to_string(),
    });

    let mut zero_qty = payload.clone();
    zero_qty.bom[0].quantity = 0;
    assert!(matches!(
        validate_payload(&zero_qty),
        Err(AdapterError::InvalidBom { item_no: 1, .. })
    ));

    let mut dup = payload.clone();
    dup.bom.push(dup.bom[0].clone());
    assert!(matches!(
        validate_payload(&dup),
        Err(AdapterError::InvalidBom { reason: "duplicate item_no", .. })
    ));

    let mut empty_code = payload;
    empty_code.bom[0].code.clear();
    assert!(matches!(
        validate_payload(&empty_code),
        Err(AdapterError::MissingRequiredProperty(k)) if k == "bom[1].code"
    ));
}

#[test]
fn vbs_generation_from_minimal_drawing_emits_com_calls() {
    let adapter = CaxaVbsAdapter::new();
    let vbs = adapter.generate_vbs(&sample_drawing()).unwrap();
    assert!(vbs.contains("GetObject(, \"CAXA.Application\")"));
    assert!(vbs.contains("doc.AddLine 0.0000, 0.0000, 50.0000, 0.0000"));
    assert!(vbs.contains("doc.AddCircle 25.0000, 25.0000, 10.0000"));
    assert!(vbs.contains("Option Explicit"));
    let req = adapter.external_requirement();
    assert!(req.contains("CAXA.Application") && req.contains("不连接"));
}

#[test]
fn vbs_escaping_handles_quotes_newlines_and_backslashes() {
    assert_eq!(
        escape_vbs_string("a\"b\nc\\d").unwrap(),
        r#""a""b" & vbCrLf & "c\\d""#
    );
    assert_eq!(escape_vbs_string("line1\r\nline2").unwrap(), r#""line1" & vbCrLf & "line2""#);
    assert!(matches!(
        escape_vbs_string("bad\u{0000}text"),
        Err(AdapterError::UnsafeScriptText(_))
    ));

    let mut d = sample_drawing();
    d.entities.push(Entity::text(
        Point2::new(1.0, 2.0),
        3.5,
        "a\"b\nc\\d",
        LAYER_OUTLINE,
    ));
    let vbs = CaxaVbsAdapter.generate_vbs(&d).unwrap();
    assert!(vbs.contains(r#"value = "a""b" & vbCrLf & "c\\d""#));
}

#[test]
fn dangerous_drawing_numbers_are_rejected() {
    for bad in [
        "AAD/../../evil",
        "AAD-001\"; CreateObject(\"WScript.Shell\")",
        "AAD\nWScript.Quit 1",
        "..",
        "",
        "AAD:001",
    ] {
        assert!(
            matches!(
                CaxaVbsAdapter.generate_vbs(&{
                    let mut d = sample_drawing();
                    d.title_block.drawing_no = bad.to_string();
                    d
                }),
                Err(AdapterError::InvalidDrawingNumber(_))
            ),
            "VBS should reject {bad:?}"
        );
        let mut d = sample_drawing();
        d.title_block.drawing_no = bad.to_string();
        assert!(
            matches!(
                PlmPropertyMapper.map(&d, "REVIEW"),
                Err(AdapterError::InvalidDrawingNumber(_))
            ),
            "PLM should reject {bad:?}"
        );
    }
}

#[test]
fn receipt_parses_and_validates_sha256() {
    let sha = "a".repeat(64);
    let raw = format!(
        r#"{{"drawing_no":"AAD-0001","sha256":"{sha}","exported_at":"2027-01-01T00:00:00Z","stage_marker":"C"}}"#
    );
    let receipt = parse_receipt(&raw).unwrap();
    assert_eq!(receipt.drawing_no, "AAD-0001");
    assert_eq!(receipt.sha256, sha);
    assert_eq!(receipt.stage_marker, "C");
    assert_eq!(
        serde_json::from_str::<PlmReceipt>(&serde_json::to_string(&receipt).unwrap()).unwrap(),
        receipt
    );

    assert!(matches!(parse_receipt("{not json"), Err(AdapterError::MalformedReceipt(_))));
    assert!(matches!(parse_receipt("[]"), Err(AdapterError::MalformedReceipt(_))));
    assert!(matches!(
        parse_receipt(&raw.replace("\"drawing_no\":\"AAD-0001\",", "")),
        Err(AdapterError::MalformedReceipt(_))
    ));
    let short = format!(
        r#"{{"drawing_no":"AAD-0001","sha256":"{}","exported_at":"2027-01-01T00:00:00Z","stage_marker":"C"}}"#,
        "a".repeat(63)
    );
    assert!(matches!(parse_receipt(&short), Err(AdapterError::MalformedReceipt(_))));
    let non_hex = format!(
        r#"{{"drawing_no":"AAD-0001","sha256":"{}","exported_at":"2027-01-01T00:00:00Z","stage_marker":"C"}}"#,
        "g".repeat(64)
    );
    assert!(matches!(parse_receipt(&non_hex), Err(AdapterError::MalformedReceipt(_))));
    let bad_stage = raw.replace("\"stage_marker\":\"C\"", "\"stage_marker\":\"Z\"");
    assert!(matches!(parse_receipt(&bad_stage), Err(AdapterError::MalformedReceipt(_))));
    let bad_no = raw.replace("AAD-0001", "AAD/../evil");
    assert!(matches!(parse_receipt(&bad_no), Err(AdapterError::InvalidDrawingNumber(_))));
}

#[test]
fn plm_payload_json_roundtrip_preserves_chinese_keys() {
    let payload = sample_payload("RELEASED");
    let json = serde_json::to_string_pretty(&payload).unwrap();
    let back: PlmPayload = serde_json::from_str(&json).unwrap();
    assert_eq!(back, payload);

    let value: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["pdm_stage_mark"], "C");
    let props = value["pdm_properties"].as_object().unwrap();
    for key in [
        "图号",
        "名称",
        "材料标记",
        "比例",
        "单位名称",
        "设计",
        "校核",
        "批准",
        "张数",
        "张次",
        "阶段标记",
        "重量",
    ] {
        assert!(props.contains_key(key), "missing PDM key {key}");
    }
    assert_eq!(props["图号"], "AAD-0001");
    assert_eq!(props["阶段标记"], "C");
}

#[test]
fn import_plan_documents_manual_com_and_objectcrx_boundaries() {
    let plan: CaxaImportPlan = serde_json::from_str(
        &serde_json::to_string(&sample_payload("REVIEW").caxa_integration).unwrap(),
    )
    .unwrap();
    assert!(plan.steps.len() >= 5);
    assert_eq!(plan.steps[0].order, 1);
    let boundaries: Vec<CaxaStepBoundary> = plan.steps.iter().map(|s| s.boundary).collect();
    for expected in [
        CaxaStepBoundary::LocalExchange,
        CaxaStepBoundary::ManualInCaxa,
        CaxaStepBoundary::ComScript,
        CaxaStepBoundary::OfficialSdk,
    ] {
        assert!(boundaries.contains(&expected));
    }
    assert!(plan.objectcrx_boundary.contains("数码大方官方"));
    assert!(plan.primary_exchange.contains("DXF"));
}

#[test]
fn contract_markdown_states_external_boundaries() {
    let md = adapter_contract_markdown();
    for needle in ["DXF", "EXB", "CAXA.Application", "ObjectCRX", "不连接"] {
        assert!(md.contains(needle), "contract missing {needle}");
    }
}

#[test]
fn vbs_rejects_undeclared_layers_and_invalid_geometry() {
    let mut d = sample_drawing();
    d.entities.push(Entity::line(
        Point2::new(0.0, 0.0),
        Point2::new(1.0, 1.0),
        "GHOST",
    ));
    assert!(matches!(
        CaxaVbsAdapter.generate_vbs(&d),
        Err(AdapterError::InvalidLayer(_))
    ));

    let mut d = sample_drawing();
    d.entities.push(Entity::line(
        Point2::new(f64::NAN, 0.0),
        Point2::new(1.0, 1.0),
        LAYER_OUTLINE,
    ));
    assert!(matches!(
        CaxaVbsAdapter.generate_vbs(&d),
        Err(AdapterError::InvalidNumericValue(_))
    ));

    let mut d = sample_drawing();
    d.entities.push(Entity::circle(
        Point2::new(0.0, 0.0),
        -2.0,
        LAYER_OUTLINE,
    ));
    assert!(matches!(
        CaxaVbsAdapter.generate_vbs(&d),
        Err(AdapterError::InvalidNumericValue(_))
    ));
}

#[test]
fn vbs_decomposes_polylines_and_arcs_and_skips_text() {
    let mut d = sample_drawing();
    d.entities.push(Entity::Polyline {
        points: vec![
            Point2::new(0.0, 0.0),
            Point2::new(10.0, 0.0),
            Point2::new(10.0, 10.0),
        ],
        closed: true,
        layer: LAYER_OUTLINE.to_string(),
    });
    d.entities.push(Entity::Arc {
        center: Point2::new(0.0, 0.0),
        radius: 5.0,
        start_angle_deg: 0.0,
        end_angle_deg: 90.0,
        layer: LAYER_OUTLINE.to_string(),
    });
    d.entities.push(Entity::text(
        Point2::new(1.0, 1.0),
        3.0,
        "中文标注",
        LAYER_OUTLINE,
    ));
    let vbs = CaxaVbsAdapter.generate_vbs(&d).unwrap();
    assert!(vbs.matches("doc.AddLine").count() >= 6);
    assert!(vbs.contains("skipped = skipped + 1"));
    assert!(vbs.contains("TEXT 实体保留在同名 DXF"));
}

#[test]
fn empty_title_rejected_and_explicit_pdm_properties_validate() {
    let mut d = sample_drawing();
    d.title_block.title.clear();
    assert!(matches!(
        CaxaVbsAdapter.generate_vbs(&d),
        Err(AdapterError::MissingRequiredProperty(k)) if k == "名称"
    ));
    let mut bad = PlmPropertyMapper.map(&sample_drawing(), "REVIEW").unwrap();
    bad.pdm_properties = PdmProperties {
        drawing_no: "AAD-0001".to_string(),
        name: "图".to_string(),
        material_mark: "45钢".to_string(),
        scale: "1:1".to_string(),
        mass_kg: None,
        company: "Ulysses Engineering".to_string(),
        designer: "AAD-Agent".to_string(),
        checker: String::new(),
        approver: String::new(),
        sheets_total: 1,
        sheet_no: 1,
        stage_marker: "S".to_string(),
    };
    assert!(validate_payload(&bad).is_ok());
}
