use domain_cad::{composed_sheet_entities, inner_frame_rect, CadDrawing, Entity, LineStyle};
use serde::{Deserialize, Serialize};

/// Severity of a CAD quality-check finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueSeverity {
    /// Informational note.
    Info,
    /// Non-blocking warning requiring reviewer attention.
    Warning,
    /// Blocking geometry error (must fix before production release).
    Error,
}

/// Single quality-check finding.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QualityIssue {
    /// Stable machine-readable issue code.
    pub code: String,
    /// Severity level.
    pub severity: IssueSeverity,
    /// Human-readable Chinese explanation.
    pub message: String,
    /// Optional model entity index implicated by this finding.
    #[serde(default)]
    pub entity_index: Option<usize>,
}

/// Aggregate quality report produced before human review / release gates.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QualityReport {
    /// `true` iff there are zero `Error`-severity issues (warnings are surfaced for reviewers).
    pub passed: bool,
    /// Composite quality score in `0.0..=1.0`.
    pub score: f64,
    /// Entity count of model geometry (excluding frame/title).
    pub geometry_entity_count: usize,
    /// Number of dimensions.
    pub dimension_count: usize,
    /// Number of constraints.
    pub constraint_count: usize,
    /// Number of BOM items.
    pub bom_count: usize,
    /// Whether composed geometry fits within the printable inner frame of the paper.
    pub paper_fit_ok: bool,
    /// List of issues sorted by severity.
    pub issues: Vec<QualityIssue>,
}

/// Run deterministic geometric and engineering completeness checks on a `CadDrawing`.
pub fn verify_drawing(drawing: &CadDrawing) -> QualityReport {
    let mut issues = Vec::new();
    let primary: Vec<(usize, &Entity)> = drawing
        .entities
        .iter()
        .enumerate()
        .filter(|(_, e)| !matches!(e.layer(), "FRAME" | "TITLE"))
        .collect();

    if primary.len() < 2 {
        issues.push(QualityIssue {
            code: "W_SPARSE_GEOMETRY".into(),
            severity: IssueSeverity::Warning,
            message: format!("主几何实体过少（仅 {} 个），请确认资料是否清晰或补充几何输入", primary.len()),
            entity_index: None,
        });
    }

    let mut seen_circles: Vec<(domain_cad::Point2, f64)> = Vec::new();
    for (idx, e) in &primary {
        match e {
            Entity::Line { start, end, layer } => {
                let len = start.distance_to(*end);
                if len < 0.05 {
                    issues.push(QualityIssue {
                        code: "E_ZERO_LENGTH_LINE".into(),
                        severity: IssueSeverity::Error,
                        message: format!("零长度或极短线段 (len={len:.4} mm)"),
                        entity_index: Some(*idx),
                    });
                } else if *layer == "CENTER" {
                    // Centerline extending beyond nothing is fine, skip.
                }
            }
            Entity::Circle { radius, center, .. } => {
                if *radius <= 0.05 {
                    issues.push(QualityIssue {
                        code: "E_INVALID_RADIUS".into(),
                        severity: IssueSeverity::Error,
                        message: format!("圆半径非法 ({radius} mm)"),
                        entity_index: Some(*idx),
                    });
                }
                for (c, r) in &seen_circles {
                    if center.distance_to(*c) < 0.1 && (radius - r).abs() < 0.1 {
                        issues.push(QualityIssue {
                            code: "W_OVERLAPPING_CIRCLE".into(),
                            severity: IssueSeverity::Warning,
                            message: "检测到完全重叠的同心同径圆（可能重复绘制）".into(),
                            entity_index: Some(*idx),
                        });
                    }
                }
                seen_circles.push((*center, *radius));
            }
            Entity::Polyline { points, closed, .. } => {
                if !closed && points.len() >= 2 {
                    let gap = points.first().unwrap().distance_to(*points.last().unwrap());
                    let span = (0..points.len() - 1)
                        .map(|i| points[i].distance_to(points[i + 1]))
                        .sum::<f64>();
                    if span > 0.0 && gap / span < 0.02 && gap < 5.0 {
                        issues.push(QualityIssue {
                            code: "W_NEAR_OPEN_POLYLINE".into(),
                            severity: IssueSeverity::Warning,
                            message: format!("折线接近闭合但首尾尚差 {gap:.2} mm，建议闭合以便后续拉伸/加工识别"),
                            entity_index: Some(*idx),
                        });
                    }
                }
            }
            _ => {}
        }
    }

    if drawing.dimensions.is_empty() {
        issues.push(QualityIssue {
            code: "W_NO_DIMENSIONS".into(),
            severity: IssueSeverity::Warning,
            message: "当前图纸未包含尺寸标注，正式加工前需补充关键尺寸".into(),
            entity_index: None,
        });
    }

    for (i, b) in drawing.bom.iter().enumerate() {
        if b.quantity == 0 {
            issues.push(QualityIssue {
                code: "W_BOM_ZERO_QTY".into(),
                severity: IssueSeverity::Warning,
                message: format!("明细栏第 {} 行数量为 0", i + 1),
                entity_index: None,
            });
        }
    }

    // Check composed paper entities against inner frame area.
    let (fx0, fy0, fx1, fy1) = inner_frame_rect(drawing.paper);
    let sheet_entities = composed_sheet_entities(drawing, false);
    let mut fit_ok = true;
    for e in &sheet_entities {
        if let Some(b) = e.bounds() {
            if b.min_x < fx0 - 6.0 || b.max_x > fx1 + 6.0 || b.min_y < fy0 - 6.0 || b.max_y > fy1 + 6.0 {
                fit_ok = false;
                break;
            }
        }
    }
    if !fit_ok {
        issues.push(QualityIssue {
            code: "W_OUTSIDE_INNER_FRAME".into(),
            severity: IssueSeverity::Warning,
            message: "合成图面部分图元超出图框内框，请调大图纸幅面或减小比例".into(),
            entity_index: None,
        });
    }

    let _ = LineStyle::Continuous;
    let errors = issues
        .iter()
        .filter(|i| i.severity == IssueSeverity::Error)
        .count() as f64;
    let warnings = issues
        .iter()
        .filter(|i| i.severity == IssueSeverity::Warning)
        .count() as f64;

    // Score blends geometry hygiene and recognition confidence.
    let hygiene = (1.0 - errors * 0.2 - warnings * 0.06).clamp(0.05, 1.0);
    let score = (0.55 * hygiene + 0.45 * drawing.provenance.confidence.clamp(0.0, 1.0)).clamp(0.0, 1.0);

    issues.sort_by_key(|i| match i.severity {
        IssueSeverity::Error => 0,
        IssueSeverity::Warning => 1,
        IssueSeverity::Info => 2,
    });

    QualityReport {
        passed: errors == 0.0,
        score: (score * 1000.0).round() / 1000.0,
        geometry_entity_count: primary.len(),
        dimension_count: drawing.dimensions.len(),
        constraint_count: drawing.constraints.len(),
        bom_count: drawing.bom.len(),
        paper_fit_ok: fit_ok,
        issues,
    }
}
