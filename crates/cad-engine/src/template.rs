use domain_cad::{
    trim_float, BomItem, CadDrawing, Dimension, Entity, PaperSize, Point2, SourceKind, TitleBlock,
    Tolerance, LAYER_CENTER, LAYER_DIM, LAYER_HIDDEN, LAYER_OUTLINE, LAYER_THIN,
};
use regex::Regex;

/// Parameters for deterministic parametric part generation (哑图参数化).
#[derive(Debug, Clone)]
pub struct TemplateParams {
    /// Template family: `flange`, `bracket`, `plate`, `shaft`.
    pub kind: String,
    /// Primary width / outer diameter in mm.
    pub d1: f64,
    /// Secondary height / bore diameter in mm.
    pub d2: f64,
    /// Tertiary thickness / hole size in mm.
    pub d3: f64,
    /// Hole count for flanges or patterns (default depends on family).
    pub holes: u32,
}

impl Default for TemplateParams {
    fn default() -> Self {
        Self {
            kind: "flange".to_string(),
            d1: 120.0,
            d2: 50.0,
            d3: 12.0,
            holes: 6,
        }
    }
}

/// Extract numeric values from a Chinese/English text prompt.
pub fn numbers_in(text: &str) -> Vec<f64> {
    let re = Regex::new(r"\d+(?:\.\d+)?").expect("valid regex");
    re.find_iter(text)
        .filter_map(|m| m.as_str().parse::<f64>().ok())
        .collect()
}

/// Best-effort mapping from natural language description to parametric template parameters.
pub fn params_from_text(text: &str) -> TemplateParams {
    let lower = text.to_ascii_lowercase();
    let nums = numbers_in(text);
    let n = |i: usize, def: f64| nums.get(i).copied().filter(|v| *v > 0.0).unwrap_or(def);

    if text.contains("法兰") || lower.contains("flange") {
        // 法兰 外径120 内孔50 螺栓孔12 6孔 -> [120, 50, 12, 6]
        let holes = nums
            .get(3)
            .copied()
            .filter(|v| *v >= 3.0 && *v <= 24.0)
            .map(|v| v as u32)
            .unwrap_or(6);
        return TemplateParams {
            kind: "flange".into(),
            d1: n(0, 120.0),
            d2: n(1, (n(0, 120.0) * 0.42).round()),
            d3: n(2, 12.0),
            holes,
        };
    }
    if text.contains("支架") || text.contains("支座") || lower.contains("bracket") {
        return TemplateParams {
            kind: "bracket".into(),
            d1: n(0, 120.0),
            d2: n(1, 90.0),
            d3: n(2, 14.0),
            holes: 2,
        };
    }
    if text.contains("阶梯轴") || lower.contains("shaft") || (text.contains("轴") && !text.contains("轴承")) {
        return TemplateParams {
            kind: "shaft".into(),
            d1: n(0, 30.0),
            d2: n(1, 40.0),
            d3: n(2, 50.0),
            holes: 3,
        };
    }
    // Default to rectangular mounting plate.
    let holes = if text.contains("孔") {
        nums.iter()
            .zip(nums.iter().skip(1))
            .find_map(|(a, b)| {
                // Look for a number adjacent to 孔 keyword — regex-free approximation: small integer near hole keyword
                if *a >= 2.0 && *a <= 16.0 && *b > 2.0 && *b < 40.0 {
                    Some(*a as u32)
                } else {
                    None
                }
            })
            .unwrap_or(4)
    } else {
        4
    };
    let (w, h) = if text.contains('×') || text.contains('x') || text.contains('X') || text.contains('*') {
        (n(0, 120.0), n(1, 80.0))
    } else {
        (n(0, 120.0), n(1, 80.0))
    };
    let hole_d = nums
        .iter()
        .copied()
        .find(|&v| v > 2.0 && v < 30.0 && v != w && v != h)
        .unwrap_or(10.0);
    TemplateParams {
        kind: "plate".into(),
        d1: w,
        d2: h,
        d3: hole_d,
        holes,
    }
}

fn center_cross(cx: f64, cy: f64, span: f64, layer: &str) -> Vec<Entity> {
    vec![
        Entity::line(Point2::new(cx - span, cy), Point2::new(cx + span, cy), layer),
        Entity::line(Point2::new(cx, cy - span), Point2::new(cx, cy + span), layer),
    ]
}

/// Build a parametric mechanical template drawing in model space (mm).
pub fn build_parametric_drawing(params: &TemplateParams, title_block: TitleBlock, paper: PaperSize, source_name: &str) -> CadDrawing {
    let mut d = CadDrawing::new(title_block, SourceKind::ParametricTemplate, paper, "parametric-template");
    let mut entities = Vec::new();
    let mut dims = Vec::new();
    let notes;

    match params.kind.as_str() {
        "bracket" => {
            let w = params.d1.max(40.0);
            let h = params.d2.max(30.0);
            let t = params.d3.clamp(6.0, w * 0.4).min(h * 0.5);
            // L-shaped angle bracket profile (front elevation).
            let pts = vec![
                Point2::new(0.0, 0.0),
                Point2::new(w, 0.0),
                Point2::new(w, t),
                Point2::new(t, t),
                Point2::new(t, h),
                Point2::new(0.0, h),
            ];
            entities.push(Entity::Polyline {
                points: pts,
                closed: true,
                layer: LAYER_OUTLINE.to_string(),
            });
            // Inner fillet arc at the inner corner (radius = t * 0.8).
            let rf = t * 0.8;
            entities.push(Entity::Arc {
                center: Point2::new(t + rf, t + rf),
                radius: rf,
                start_angle_deg: 180.0,
                end_angle_deg: 270.0,
                layer: LAYER_OUTLINE.to_string(),
            });
            // Hidden bolt holes in base.
            let hole_r = (t * 0.42).max(3.0);
            for hx in [w * 0.2, w * 0.8] {
                entities.push(Entity::circle(Point2::new(hx, t * 0.5), hole_r, LAYER_HIDDEN));
                entities.extend(center_cross(hx, t * 0.5, hole_r * 1.7, LAYER_CENTER));
            }
            dims.push(Dimension::Linear {
                p1: Point2::new(0.0, 0.0),
                p2: Point2::new(w, 0.0),
                offset_mm: -16.0,
                horizontal: true,
                text: None,
                tolerance: Some(Tolerance::symmetric(0.2)),
                layer: LAYER_DIM.to_string(),
            });
            dims.push(Dimension::Linear {
                p1: Point2::new(w, 0.0),
                p2: Point2::new(w, h),
                offset_mm: 18.0,
                horizontal: false,
                text: None,
                tolerance: None,
                layer: LAYER_DIM.to_string(),
            });
            dims.push(Dimension::Linear {
                p1: Point2::new(0.0, h),
                p2: Point2::new(t, h),
                offset_mm: 10.0,
                horizontal: true,
                text: Some(format!("t={}", trim_float(t))),
                tolerance: None,
                layer: LAYER_DIM.to_string(),
            });
            d.bom = vec![BomItem {
                item_no: 1,
                code: "AAD-BRK-01".into(),
                name: "角支座".into(),
                quantity: 1,
                material: params_material(&d.title_block),
                remark: "未注圆角 R2".into(),
            }];
            notes = format!("参数化角支架模板：宽 {w}×高 {h}×厚 {t} mm，含内圆角与底座安装孔示意");
        }
        "shaft" => {
            // Stepped shaft half-profile revolved symmetrically about X axis (3 steps).
            let r1 = (params.d1 * 0.5).max(5.0);
            let r2 = (params.d2 * 0.5).max(r1 + 2.0);
            let l1 = 40.0;
            let l2 = params.d3.max(25.0);
            let l3 = 35.0;
            let l_tot = l1 + l2 + l3;
            let top = vec![
                Point2::new(0.0, r1),
                Point2::new(l1, r1),
                Point2::new(l1, r2),
                Point2::new(l1 + l2, r2),
                Point2::new(l1 + l2, r1),
                Point2::new(l_tot, r1),
            ];
            let mut profile = vec![Point2::new(0.0, 0.0)];
            profile.extend(top.iter().cloned());
            profile.push(Point2::new(l_tot, 0.0));
            // Bottom mirror.
            for p in top.iter().rev() {
                profile.push(Point2::new(p.x, -p.y));
            }
            profile.push(Point2::new(0.0, 0.0));
            entities.push(Entity::Polyline {
                points: profile[..profile.len() - 1].to_vec(),
                closed: true,
                layer: LAYER_OUTLINE.to_string(),
            });
            // Shoulder lines (solid visible steps) and centerline.
            entities.push(Entity::line(Point2::new(0.0, 0.0), Point2::new(l_tot, 0.0), LAYER_CENTER));
            entities.push(Entity::line(Point2::new(l1, -r1), Point2::new(l1, r1), LAYER_OUTLINE));
            entities.push(Entity::line(Point2::new(l1 + l2, -r1), Point2::new(l1 + l2, r1), LAYER_OUTLINE));
            dims.push(Dimension::Linear {
                p1: Point2::new(0.0, -r1),
                p2: Point2::new(l1, -r1),
                offset_mm: -12.0,
                horizontal: true,
                text: None,
                tolerance: None,
                layer: LAYER_DIM.to_string(),
            });
            dims.push(Dimension::Linear {
                p1: Point2::new(l1, -r2),
                p2: Point2::new(l1 + l2, -r2),
                offset_mm: -22.0,
                horizontal: true,
                text: None,
                tolerance: None,
                layer: LAYER_DIM.to_string(),
            });
            dims.push(Dimension::Diameter {
                center: Point2::new(l1 + l2 * 0.5, 0.0),
                diameter: r2 * 2.0,
                angle_deg: 55.0,
                text: None,
                tolerance: Some(Tolerance {
                    upper: 0.02,
                    lower: -0.01,
                    fit: Some("k6".to_string()),
                }),
                layer: LAYER_DIM.to_string(),
            });
            dims.push(Dimension::Diameter {
                center: Point2::new(l1 * 0.5, 0.0),
                diameter: r1 * 2.0,
                angle_deg: -50.0,
                text: None,
                tolerance: None,
                layer: LAYER_DIM.to_string(),
            });
            d.bom = vec![BomItem {
                item_no: 1,
                code: "AAD-SHF-01".into(),
                name: "阶梯传动轴".into(),
                quantity: 1,
                material: "40Cr 调质".into(),
                remark: "未注倒角 C1".into(),
            }];
            notes = format!("参数化阶梯轴模板：总长 {l_tot} mm，外径阶梯 Ø{} / Ø{} mm", trim_float(r1 * 2.0), trim_float(r2 * 2.0));
        }
        "plate" => {
            let w = params.d1.max(30.0);
            let h = params.d2.max(20.0);
            entities.extend(rect_outline(w, h));
            let hr = (params.d3 * 0.5).clamp(2.0, w.min(h) * 0.2);
            let inset_x = (w * 0.12).clamp(hr * 2.2, w * 0.3);
            let inset_y = (h * 0.14).clamp(hr * 2.2, h * 0.3);
            let centers = [
                (inset_x, inset_y),
                (w - inset_x, inset_y),
                (w - inset_x, h - inset_y),
                (inset_x, h - inset_y),
            ];
            for (cx, cy) in centers {
                entities.push(Entity::circle(Point2::new(cx, cy), hr, LAYER_OUTLINE));
                entities.extend(center_cross(cx, cy, hr * 1.8, LAYER_CENTER));
            }
            entities.extend(center_cross(w * 0.5, h * 0.5, w * 0.18, LAYER_THIN));
            dims.push(Dimension::Linear {
                p1: Point2::new(0.0, 0.0),
                p2: Point2::new(w, 0.0),
                offset_mm: -16.0,
                horizontal: true,
                text: None,
                tolerance: Some(Tolerance::symmetric(0.15)),
                layer: LAYER_DIM.to_string(),
            });
            dims.push(Dimension::Linear {
                p1: Point2::new(w, 0.0),
                p2: Point2::new(w, h),
                offset_mm: 16.0,
                horizontal: false,
                text: None,
                tolerance: None,
                layer: LAYER_DIM.to_string(),
            });
            dims.push(Dimension::Diameter {
                center: Point2::new(inset_x, inset_y),
                diameter: hr * 2.0,
                angle_deg: 135.0,
                text: Some(format!("4-Ø{} 均布", trim_float(hr * 2.0))),
                tolerance: None,
                layer: LAYER_DIM.to_string(),
            });
            d.bom = vec![BomItem {
                item_no: 1,
                code: "AAD-PLT-01".into(),
                name: "安装连接板".into(),
                quantity: 1,
                material: params_material(&d.title_block),
                remark: "四周倒钝 C0.5".into(),
            }];
            notes = format!("参数化安装板模板：{w}×{h} mm，四角 4-Ø{} 安装孔", trim_float(hr * 2.0));
        }
        _ => {
            // flange (default)
            let od = params.d1.max(30.0);
            let bore = params.d2.min(od * 0.8).max(10.0);
            let bolt_r = (params.d3 * 0.5).clamp(2.0, od * 0.15);
            let pcd = ((od + bore) * 0.5).max(bore + bolt_r * 3.0).min(od - bolt_r * 3.0);
            let n_holes = params.holes.clamp(3, 24);
            let ro = od * 0.5;
            let rb = bore * 0.5;
            entities.push(Entity::circle(Point2::new(0.0, 0.0), ro, LAYER_OUTLINE));
            entities.push(Entity::circle(Point2::new(0.0, 0.0), rb, LAYER_OUTLINE));
            // Bolt pitch circle on CENTER layer (thin chain line).
            entities.push(Entity::circle(Point2::new(0.0, 0.0), pcd * 0.5, LAYER_CENTER));
            for i in 0..n_holes {
                let ang = (i as f64 / n_holes as f64) * std::f64::consts::TAU;
                let cx = (pcd * 0.5) * ang.cos();
                let cy = (pcd * 0.5) * ang.sin();
                entities.push(Entity::circle(Point2::new(cx, cy), bolt_r, LAYER_OUTLINE));
            }
            entities.extend(center_cross(0.0, 0.0, ro * 1.2, LAYER_CENTER));
            dims.push(Dimension::Diameter {
                center: Point2::new(0.0, 0.0),
                diameter: od,
                angle_deg: 40.0,
                text: None,
                tolerance: Some(Tolerance::symmetric(0.2)),
                layer: LAYER_DIM.to_string(),
            });
            dims.push(Dimension::Diameter {
                center: Point2::new(0.0, 0.0),
                diameter: bore,
                angle_deg: -35.0,
                text: None,
                tolerance: None,
                layer: LAYER_DIM.to_string(),
            });
            dims.push(Dimension::Diameter {
                center: Point2::new(0.0, 0.0),
                diameter: pcd,
                angle_deg: 125.0,
                text: Some(format!("{n_holes}-Ø{} 均布 PCD {}", trim_float(bolt_r * 2.0), trim_float(pcd))),
                tolerance: None,
                layer: LAYER_DIM.to_string(),
            });
            d.bom = vec![
                BomItem {
                    item_no: 1,
                    code: "AAD-FLG-01".into(),
                    name: "法兰盘".into(),
                    quantity: 1,
                    material: params_material(&d.title_block),
                    remark: "车削成形".into(),
                },
                BomItem {
                    item_no: 2,
                    code: "GB/T 5783".into(),
                    name: format!("六角螺栓 M{}", trim_float(bolt_r * 2.0)),
                    quantity: n_holes,
                    material: "8.8级".into(),
                    remark: "配套螺母垫圈".into(),
                },
            ];
            notes = format!("参数化法兰模板：外径 Ø{}、内孔 Ø{}、PCD Ø{} 上均布 {}-Ø{} 螺栓孔", trim_float(od), trim_float(bore), trim_float(pcd), n_holes, trim_float(bolt_r * 2.0));
        }
    }

    d.entities = entities;
    d.dimensions = dims;
    d.title_block.scale_label = d.scale_label();
    d.provenance.notes = notes;
    d.provenance.confidence = 0.95;
    d.provenance.source_filename = source_name.to_string();
    d
}

fn params_material(tb: &TitleBlock) -> String {
    if tb.material.trim().is_empty() {
        "45钢".to_string()
    } else {
        tb.material.clone()
    }
}

fn rect_outline(w: f64, h: f64) -> Vec<Entity> {
    vec![Entity::Polyline {
        points: vec![
            Point2::new(0.0, 0.0),
            Point2::new(w, 0.0),
            Point2::new(w, h),
            Point2::new(0.0, h),
        ],
        closed: true,
        layer: LAYER_OUTLINE.to_string(),
    }]
}

/// Generate overall linear dimensions and up to 4 major circle diameters for imported/extracted geometry.
pub fn auto_dimensions_for_entities(entities: &[Entity]) -> Vec<Dimension> {
    let mut min_x = f64::MAX;
    let mut max_x = f64::MIN;
    let mut min_y = f64::MAX;
    let mut max_y = f64::MIN;
    let mut circles: Vec<(Point2, f64)> = Vec::new();
    for e in entities {
        match e {
            Entity::Line { start, end, layer } if !matches!(layer.as_str(), "FRAME" | "TITLE") => {
                min_x = min_x.min(start.x.min(end.x));
                max_x = max_x.max(start.x.max(end.x));
                min_y = min_y.min(start.y.min(end.y));
                max_y = max_y.max(start.y.max(end.y));
            }
            Entity::Circle { center, radius, .. } => {
                min_x = min_x.min(center.x - radius);
                max_x = max_x.max(center.x + radius);
                min_y = min_y.min(center.y - radius);
                max_y = max_y.max(center.y + radius);
                circles.push((*center, *radius));
            }
            _ => {
                if let Some(b) = e.bounds() {
                    min_x = min_x.min(b.min_x);
                    max_x = max_x.max(b.max_x);
                    min_y = min_y.min(b.min_y);
                    max_y = max_y.max(b.max_y);
                }
            }
        }
    }
    if !min_x.is_finite() || max_x <= min_x || max_y <= min_y {
        return Vec::new();
    }
    let span_x = max_x - min_x;
    let span_y = max_y - min_y;
    let mut dims = vec![
        Dimension::Linear {
            p1: Point2::new(min_x, min_y),
            p2: Point2::new(max_x, min_y),
            offset_mm: -(span_y * 0.08).max(10.0),
            horizontal: true,
            text: None,
            tolerance: None,
            layer: LAYER_DIM.to_string(),
        },
        Dimension::Linear {
            p1: Point2::new(max_x, min_y),
            p2: Point2::new(max_x, max_y),
            offset_mm: (span_x * 0.08).max(10.0),
            horizontal: false,
            text: None,
            tolerance: None,
            layer: LAYER_DIM.to_string(),
        },
    ];

    circles.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut added: Vec<f64> = Vec::new();
    let mut angles = [35.0, -45.0, 135.0, -135.0];
    for (c, r) in circles {
        let d_val = r * 2.0;
        // Skip concentric circle of same diameter already annotated.
        if added.iter().any(|prev| (*prev - d_val).abs() < 0.5) {
            continue;
        }
        added.push(d_val);
        let angle = angles[0];
        angles.rotate_left(1);
        dims.push(Dimension::Diameter {
            center: c,
            diameter: (d_val * 10.0).round() / 10.0,
            angle_deg: angle,
            text: None,
            tolerance: None,
            layer: LAYER_DIM.to_string(),
        });
        if added.len() >= 4 {
            break;
        }
    }
    dims
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parametric_templates_and_text_parsing_produce_geometry() {
        let tb = TitleBlock::default();
        for kind in ["flange", "bracket", "shaft", "plate"] {
            let p = TemplateParams {
                kind: kind.to_string(),
                ..TemplateParams::default()
            };
            let d = build_parametric_drawing(&p, tb.clone(), PaperSize::A3, "ut");
            assert!(d.entities.len() >= 4, "{kind} too few entities");
            assert!(!d.dimensions.is_empty(), "{kind} has no dimensions");
            assert!(d.geometry_bounds().is_some());
        }
        let p = params_from_text("画一个法兰 外径140 内孔60 螺栓孔14 8孔");
        assert_eq!(p.kind, "flange");
        assert!((p.d1 - 140.0).abs() < 1e-6 && p.holes == 8);
    }
}
