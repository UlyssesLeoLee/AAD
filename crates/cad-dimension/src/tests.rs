//! Unit tests for the GB/T dimension, tolerance and annotation engine.

use super::*;
use domain_cad::{BoundingBox, Dimension, Entity, Point2, LAYER_DIM, LAYER_OUTLINE, LAYER_THIN};

fn rect_with_step() -> Vec<Entity> {
    vec![
        Entity::line(Point2::new(0.0, 0.0), Point2::new(100.0, 0.0), LAYER_OUTLINE),
        Entity::line(Point2::new(100.0, 0.0), Point2::new(100.0, 60.0), LAYER_OUTLINE),
        Entity::line(Point2::new(100.0, 60.0), Point2::new(0.0, 60.0), LAYER_OUTLINE),
        Entity::line(Point2::new(0.0, 60.0), Point2::new(0.0, 0.0), LAYER_OUTLINE),
        Entity::line(Point2::new(40.0, 0.0), Point2::new(40.0, 60.0), LAYER_OUTLINE),
    ]
}

fn horizontal_dims(dims: &[Dimension]) -> Vec<&Dimension> {
    dims.iter()
        .filter(|d| matches!(d, Dimension::Linear { horizontal: true, .. }))
        .collect()
}

fn dim_text(d: &Dimension) -> String {
    match d {
        Dimension::Linear { text, .. } | Dimension::Diameter { text, .. } => {
            text.clone().unwrap_or_default()
        }
        Dimension::Radius { text, .. } => text.clone().unwrap_or_default(),
    }
}

#[test]
fn style_defaults_follow_gbt_and_units_convert() {
    let s = DimensionStyle::default();
    assert_eq!(s.arrow_length_mm, 3.0);
    assert_eq!(s.text_height_mm, 3.5);
    assert_eq!(s.gap_mm, 1.0);
    assert_eq!(s.extension_offset_mm, 2.0);
    assert_eq!(s.unit, DimensionUnit::Millimeter);
    assert!(s.tier_spacing() > s.text_height_mm);
    assert_eq!(s.format_value(25.4), "25.4");
    assert_eq!(s.format_value(12.0), "12");
    let inch = DimensionStyle { unit: DimensionUnit::Inch, ..s };
    assert_eq!(inch.format_value(25.4), "1");
    let cm = DimensionStyle { unit: DimensionUnit::Centimeter, ..s };
    assert_eq!(cm.format_value(25.4), "2.54");
    let m = DimensionStyle { unit: DimensionUnit::Meter, ..s };
    assert_eq!(m.format_value(2500.0), "2.5");
}

#[test]
fn tolerance_formatting_covers_symmetric_limits_and_fits() {
    assert_eq!(ToleranceClass::None.format_tolerance(), "");
    assert_eq!(
        ToleranceClass::Symmetric { plus: 0.05, minus: 0.05 }.format_tolerance(),
        "±0.05"
    );
    assert_eq!(
        ToleranceClass::Symmetric { plus: 0.02, minus: 0.01 }.format_tolerance(),
        "+0.02/-0.01"
    );
    assert_eq!(
        ToleranceClass::Limits { upper: 0.02, lower: -0.01 }.format_tolerance(),
        "+0.02/-0.01"
    );
    assert_eq!(
        ToleranceClass::Fit {
            hole: "H7".into(),
            shaft: "g6".into(),
        }
        .format_tolerance(),
        "H7/g6"
    );
    assert_eq!(
        ToleranceClass::Symmetric { plus: 0.05, minus: 0.05 }.format_dimension_text(20.0),
        "20 ±0.05"
    );
}

#[test]
fn tolerance_bounds_for_none_symmetric_and_limits() {
    assert_eq!(ToleranceClass::None.tolerance_bounds(20.0), Some((20.0, 20.0)));
    assert_eq!(
        ToleranceClass::Symmetric { plus: 0.05, minus: 0.05 }.tolerance_bounds(20.0),
        Some((19.95, 20.05))
    );
    assert_eq!(
        ToleranceClass::Limits { upper: 0.02, lower: -0.01 }.tolerance_bounds(20.0),
        Some((19.99, 20.02))
    );
}

#[test]
fn iso_fit_deviations_and_clearance_bounds() {
    assert_eq!(iso_deviations("H7", 20.0), Some((0.0, 0.021)));
    assert_eq!(iso_deviations("g6", 20.0), Some((-0.020, -0.007)));
    assert_eq!(iso_deviations("h6", 20.0), Some((-0.013, 0.0)));
    assert_eq!(iso_deviations("f7", 20.0), Some((-0.041, -0.020)));
    assert_eq!(iso_deviations("k6", 20.0), Some((0.002, 0.015)));
    assert_eq!(iso_deviations("H8", 20.0), Some((0.0, 0.033)));

    let fit = ToleranceClass::Fit {
        hole: "H7".into(),
        shaft: "g6".into(),
    };
    assert_eq!(fit.tolerance_bounds(20.0), Some((0.007, 0.041)));
    let transition = ToleranceClass::Fit {
        hole: "H7".into(),
        shaft: "k6".into(),
    };
    let (lo, hi) = transition.tolerance_bounds(20.0).unwrap();
    assert!((lo - (-0.015)).abs() < 1e-9);
    assert!((hi - 0.019).abs() < 1e-9);
    let h8f7 = ToleranceClass::Fit {
        hole: "H8".into(),
        shaft: "f7".into(),
    };
    assert_eq!(h8f7.tolerance_bounds(20.0), Some((0.020, 0.074)));
}

#[test]
fn unknown_or_out_of_range_fits_return_none() {
    let bad = ToleranceClass::Fit {
        hole: "Z9".into(),
        shaft: "g6".into(),
    };
    assert_eq!(bad.tolerance_bounds(20.0), None);
    assert_eq!(iso_deviations("H7", 600.0), None);
    assert_eq!(iso_deviations("H7", 0.0), None);
    assert_eq!(iso_deviations("H20", 20.0), None);
    assert_eq!(parse_iso_designation("H7"), Some(('H', 7)));
    assert_eq!(parse_iso_designation("H5"), None);
}

#[test]
fn auto_dimension_derives_linear_sizes_from_outline_lines() {
    let dims = auto_dimension_geometry(&rect_with_step(), &DimensionStyle::default(), PlacementMode::Baseline);
    assert_eq!(dims.len(), 3);
    let h: Vec<_> = horizontal_dims(&dims);
    assert_eq!(h.len(), 2);
    assert_eq!(dim_text(h[0]), "40");
    assert_eq!(dim_text(h[1]), "100");
    let v: Vec<_> = dims
        .iter()
        .filter(|d| matches!(d, Dimension::Linear { horizontal: false, .. }))
        .collect();
    assert_eq!(v.len(), 1);
    assert_eq!(dim_text(v[0]), "60");
    for d in &dims {
        match d {
            Dimension::Linear { layer, offset_mm, .. } => {
                assert_eq!(layer, LAYER_DIM);
                assert!(*offset_mm < 0.0);
            }
            _ => panic!("expected linear dimension"),
        }
    }
}

#[test]
fn auto_dimension_derives_diameter_from_outline_circle() {
    let entities = vec![
        Entity::circle(Point2::new(50.0, 30.0), 10.0, LAYER_OUTLINE),
        Entity::line(Point2::new(0.0, 0.0), Point2::new(100.0, 0.0), "THIN"),
    ];
    let dims = auto_dimension_geometry(&entities, &DimensionStyle::default(), PlacementMode::Chain);
    // The THIN line is ignored; circle extents at x = 40/60 and y = 20/40
    // produce one chain horizontal size, one chain vertical size and one diameter.
    assert_eq!(dims.len(), 3);
    let diameters: Vec<_> = dims
        .iter()
        .filter(|d| matches!(d, Dimension::Diameter { .. }))
        .collect();
    assert_eq!(diameters.len(), 1);
    assert_eq!(
        *diameters[0],
        Dimension::Diameter {
            center: Point2::new(50.0, 30.0),
            diameter: 20.0,
            angle_deg: 45.0,
            text: Some("\u{00D8}20".to_string()),
            tolerance: None,
            layer: LAYER_DIM.to_string(),
        }
    );
    let style = DimensionStyle::default();
    let many = vec![
        Entity::circle(Point2::new(10.0, 10.0), 5.0, LAYER_OUTLINE),
        Entity::circle(Point2::new(40.0, 10.0), 8.0, LAYER_OUTLINE),
    ];
    let ds = auto_dimension_geometry(&many, &style, PlacementMode::Baseline);
    let angles: Vec<f64> = ds
        .iter()
        .filter_map(|d| match d {
            Dimension::Diameter { angle_deg, .. } => Some(*angle_deg),
            _ => None,
        })
        .collect();
    assert_eq!(angles, vec![45.0, 105.0]);
}

#[test]
fn baseline_chain_and_ordinate_placement_differ() {
    let entities = rect_with_step();
    let style = DimensionStyle::default();
    let base = auto_dimension_geometry(&entities, &style, PlacementMode::Baseline);
    let chain = auto_dimension_geometry(&entities, &style, PlacementMode::Chain);
    let ord = auto_dimension_geometry(&entities, &style, PlacementMode::Ordinate);

    let base_h: Vec<_> = horizontal_dims(&base);
    let chain_h: Vec<_> = horizontal_dims(&chain);
    assert_eq!(base_h.len(), 2);
    assert_eq!(chain_h.len(), 2);
    // Baseline measures every size from the same datum with increasing tiers.
    for d in &base_h {
        if let Dimension::Linear { p1, .. } = d {
            assert_eq!(p1.x, 0.0);
        }
    }
    assert!(offset_of(base_h[0]) > offset_of(base_h[1]));
    // Chain measures successive segments.
    assert_eq!(start_x(chain_h[0]), 0.0);
    assert_eq!(start_x(chain_h[1]), 40.0);
    assert_eq!(end_x(chain_h[0]), 40.0);
    assert_eq!(end_x(chain_h[1]), 100.0);
    // Ordinate emits X/Y prefixed datum-referenced labels.
    let ord_labels: Vec<String> = ord.iter().map(dim_text).collect();
    assert!(ord_labels.contains(&"X0".to_string()));
    assert!(ord_labels.contains(&"X40".to_string()));
    assert!(ord_labels.contains(&"X100".to_string()));
    assert!(ord_labels.contains(&"Y0".to_string()));
    assert!(ord_labels.contains(&"Y60".to_string()));
    assert_eq!(ord.len(), 5);
}

fn offset_of(d: &Dimension) -> f64 {
    match d {
        Dimension::Linear { offset_mm, .. } => *offset_mm,
        _ => 0.0,
    }
}
fn start_x(d: &Dimension) -> f64 {
    match d {
        Dimension::Linear { p1, .. } => p1.x,
        _ => 0.0,
    }
}
fn end_x(d: &Dimension) -> f64 {
    match d {
        Dimension::Linear { p2, .. } => p2.x,
        _ => 0.0,
    }
}

#[test]
fn auto_dimension_applies_tolerance_and_ignores_empty_or_other_layers() {
    let tol = ToleranceClass::Symmetric { plus: 0.05, minus: 0.05 };
    let dims = auto_dimension_geometry_with_tolerance(
        &rect_with_step(),
        &DimensionStyle::default(),
        PlacementMode::Chain,
        &tol,
    );
    assert_eq!(dim_text(&dims[0]), "40 ±0.05");
    assert_eq!(dim_text(&dims[1]), "60 ±0.05");
    assert_eq!(
        dims[0],
        Dimension::Linear {
            p1: Point2::new(0.0, 0.0),
            p2: Point2::new(40.0, 0.0),
            offset_mm: -6.5,
            horizontal: true,
            text: Some("40 ±0.05".to_string()),
            tolerance: Some(domain_cad::Tolerance::symmetric(0.05)),
            layer: LAYER_DIM.to_string(),
        }
    );
    assert!(auto_dimension_geometry(&[], &DimensionStyle::default(), PlacementMode::Baseline).is_empty());
    let only_thin = vec![Entity::line(Point2::new(0.0, 0.0), Point2::new(10.0, 0.0), LAYER_THIN)];
    assert!(auto_dimension_geometry(&only_thin, &DimensionStyle::default(), PlacementMode::Baseline).is_empty());
}

#[test]
fn gdt_frame_formats_cells_and_modifiers() {
    let frame = GdtFrame::from_standard(GdtSymbol::Perpendicularity, 0.02, vec!["A".into()]);
    assert_eq!(frame.format_gdt_frame(), "[⊥|0.02|A]");
    assert_eq!(
        GdtFrame::new("◎", 0.05, vec!["A".into(), "B".into()]).format_gdt_frame(),
        "[◎|0.05|A|B]"
    );
    assert_eq!(GdtFrame::from_standard(GdtSymbol::Parallelism, 0.1, vec![]).format_gdt_frame(), "[∥|0.1]");
    assert_eq!(GdtFrame::from_standard(GdtSymbol::Position, 0.03, vec!["A".into()]).format_gdt_frame(), "[⌖|0.03|A]");
    let mut mc = frame.clone();
    mc.material_condition = Some(MaterialCondition::MaximumMaterial);
    assert_eq!(mc.format_gdt_frame(), "[⊥|0.02Ⓜ|A]");
    assert_eq!(GdtSymbol::Concentricity.glyph(), "◎");
}

#[test]
fn surface_roughness_formats_symbols() {
    let ra = SurfaceRoughness {
        parameter: RoughnessParameter::Ra,
        value_um: 3.2,
        requirement: MachiningRequirement::MachiningRequired,
        sampling_length_mm: None,
    };
    assert_eq!(ra.format_symbol(), "▽ Ra 3.2");
    let rz = SurfaceRoughness {
        parameter: RoughnessParameter::Rz,
        value_um: 6.3,
        requirement: MachiningRequirement::NoMachining,
        sampling_length_mm: Some(0.8),
    };
    assert_eq!(rz.format_symbol(), "○ Rz 6.3/0.8");
    let optional = SurfaceRoughness {
        parameter: RoughnessParameter::Ry,
        value_um: 12.5,
        requirement: MachiningRequirement::Optional,
        sampling_length_mm: None,
    };
    assert_eq!(optional.format_symbol(), "Ry 12.5");
    let ents = ra.compose_roughness_entities(Point2::new(0.0, 0.0), &DimensionStyle::default(), 90.0);
    assert!(ents.iter().any(|e| e.layer() == LAYER_THIN));
    assert!(ents.iter().any(|e| matches!(e, Entity::Text { value, .. } if value == "▽ Ra 3.2")));
}

#[test]
fn compose_annotation_entities_generates_dim_and_thin_layers() {
    let items = vec![
        AnnotationItem::LinearDimension {
            p1: Point2::new(0.0, 0.0),
            p2: Point2::new(40.0, 0.0),
            horizontal: true,
            offset_mm: -8.0,
            tolerance: ToleranceClass::Symmetric { plus: 0.05, minus: 0.05 },
        },
        AnnotationItem::DiameterDimension {
            center: Point2::new(60.0, 30.0),
            diameter: 20.0,
            angle_deg: 45.0,
            tolerance: ToleranceClass::Fit { hole: "H7".into(), shaft: "g6".into() },
        },
        AnnotationItem::Gdt {
            frame: GdtFrame::from_standard(GdtSymbol::Perpendicularity, 0.02, vec!["A".into()]),
            position: Point2::new(10.0, 80.0),
            leader_anchor: Some(Point2::new(0.0, 0.0)),
        },
        AnnotationItem::Roughness {
            roughness: SurfaceRoughness {
                parameter: RoughnessParameter::Ra,
                value_um: 1.6,
                requirement: MachiningRequirement::MachiningRequired,
                sampling_length_mm: None,
            },
            position: Point2::new(100.0, 0.0),
            leader_angle_deg: 90.0,
        },
        AnnotationItem::Note {
            position: Point2::new(5.0, 100.0),
            text: "未注公差 GB/T 1804-m".to_string(),
            height_mm: None,
        },
    ];
    let ents = compose_annotation_entities(&items);
    assert!(ents.len() > 20);
    assert!(ents.iter().all(|e| matches!(e.layer(), LAYER_DIM | LAYER_THIN)));
    assert!(ents.iter().any(|e| e.layer() == LAYER_THIN));
    assert!(ents.iter().any(|e| e.layer() == LAYER_DIM));
    let texts: Vec<&str> = ents
        .iter()
        .filter_map(|e| match e {
            Entity::Text { value, .. } => Some(value.as_str()),
            _ => None,
        })
        .collect();
    assert!(texts.contains(&"40 ±0.05"));
    assert!(texts.contains(&"\u{00D8}20 H7/g6"));
    assert!(texts.contains(&"⊥"));
    assert!(texts.contains(&"0.02"));
    assert!(texts.contains(&"A"));
    assert!(texts.contains(&"▽ Ra 1.6"));
    assert!(texts.contains(&"未注公差 GB/T 1804-m"));
}

#[test]
fn annotation_items_and_tolerance_classes_roundtrip_json() {
    let items = vec![
        AnnotationItem::LinearDimension {
            p1: Point2::new(1.0, 2.0),
            p2: Point2::new(41.0, 2.0),
            horizontal: true,
            offset_mm: -8.0,
            tolerance: ToleranceClass::Limits { upper: 0.02, lower: -0.01 },
        },
        AnnotationItem::DiameterDimension {
            center: Point2::new(10.0, 10.0),
            diameter: 12.0,
            angle_deg: 30.0,
            tolerance: ToleranceClass::Fit { hole: "H7".into(), shaft: "h6".into() },
        },
        AnnotationItem::Gdt {
            frame: GdtFrame::from_standard(GdtSymbol::Position, 0.03, vec!["A".into(), "B".into()]),
            position: Point2::new(0.0, 50.0),
            leader_anchor: Some(Point2::new(5.0, 5.0)),
        },
        AnnotationItem::Roughness {
            roughness: SurfaceRoughness {
                parameter: RoughnessParameter::Ra,
                value_um: 3.2,
                requirement: MachiningRequirement::Optional,
                sampling_length_mm: Some(2.5),
            },
            position: Point2::new(20.0, 0.0),
            leader_angle_deg: 60.0,
        },
        AnnotationItem::Note {
            position: Point2::new(0.0, 0.0),
            text: "GB/T 1804-m".to_string(),
            height_mm: Some(2.5),
        },
    ];
    let json = serde_json::to_string(&items).expect("serialize");
    let back: Vec<AnnotationItem> = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(items, back);

    let tol = ToleranceClass::Symmetric { plus: 0.05, minus: 0.05 };
    let tol_json = serde_json::to_string(&tol).expect("serialize tol");
    assert_eq!(serde_json::from_str::<ToleranceClass>(&tol_json).unwrap(), tol);
    let style = DimensionStyle::default();
    let style_json = serde_json::to_string(&style).expect("serialize style");
    assert_eq!(serde_json::from_str::<DimensionStyle>(&style_json).unwrap(), style);
}

#[test]
fn composed_entities_have_finite_bounds_and_cover_geometry() {
    let items = vec![
        AnnotationItem::LinearDimension {
            p1: Point2::new(0.0, 0.0),
            p2: Point2::new(100.0, 0.0),
            horizontal: true,
            offset_mm: -8.0,
            tolerance: ToleranceClass::None,
        },
        AnnotationItem::Gdt {
            frame: GdtFrame::new("∥", 0.04, vec!["A".into()]),
            position: Point2::new(20.0, 70.0),
            leader_anchor: None,
        },
    ];
    let ents = compose_annotation_entities(&items);
    let mut bounds = BoundingBox {
        min_x: f64::INFINITY,
        min_y: f64::INFINITY,
        max_x: f64::NEG_INFINITY,
        max_y: f64::NEG_INFINITY,
    };
    for e in &ents {
        if let Some(b) = e.bounds() {
            assert!(b.min_x.is_finite() && b.max_x.is_finite());
            bounds.include_box(&b);
        }
    }
    assert!(bounds.min_x <= 0.0);
    assert!(bounds.max_x >= 100.0);
    assert!(bounds.min_y < 0.0);
    assert!(bounds.max_y > 70.0);
}
