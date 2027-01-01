use domain_cad::{composed_sheet_entities, inner_frame_rect, CadDrawing, Constraint, ConstraintKind, Dimension, Entity, LineStyle, Point2};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Minimum segment length (mm) considered for topology checks.
const GEOM_EPS_MM: f64 = 0.05;
/// Perpendicular distance tolerance (mm) for collinearity decisions.
const COLLINEAR_TOL_MM: f64 = 0.25;
/// Orientation cross-product tolerance normalised by segment length (mm).
const ORIENT_EPS_MM: f64 = 1e-3;
/// Minimum collinear overlap length (mm) reported as a duplicate stroke.
const MIN_OVERLAP_MM: f64 = 1.0;
/// Neighbour tolerance (mm) for endpoint connectivity on OUTLINE chains.
const DANGLING_TOL_MM: f64 = 1.5;
/// Minimum number of OUTLINE lines before dangling endpoints are checked.
const DANGLING_MIN_LINES: usize = 3;
/// Maximum number of issues emitted by one bounded topology scan.
const MAX_TOPOLOGY_ISSUES: usize = 12;
/// Maximum separation (mm) allowed for a `Concentric` constraint.
const CENTER_CONFLICT_TOL_MM: f64 = 0.6;
/// Maximum number of constraints per entity before flagging over-constraint.
const MAX_CONSTRAINTS_PER_ENTITY: usize = 3;
/// Value tolerance (mm) for duplicate dimension detection.
const DIM_VALUE_TOL_MM: f64 = 0.1;
/// Location tolerance (mm / degrees) for duplicate dimension detection.
const DIM_LOC_TOL_MM: f64 = 0.5;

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
                if polyline_self_intersects(points, *closed) {
                    issues.push(QualityIssue {
                        code: "E_POLYLINE_SELF_INTERSECT".into(),
                        severity: IssueSeverity::Error,
                        message: "折线存在非相邻线段自交或共线重叠，无法形成有效加工轮廓".into(),
                        entity_index: Some(*idx),
                    });
                }
            }
            _ => {}
        }
    }

    check_overlapping_lines(&primary, &mut issues);
    check_dangling_endpoints(&primary, &mut issues);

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

    check_title_block(drawing, &mut issues);
    check_constraints(drawing, &mut issues);
    check_duplicate_dimensions(drawing, &mut issues);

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
    let infos = issues
        .iter()
        .filter(|i| i.severity == IssueSeverity::Info)
        .count() as f64;

    // Score blends geometry hygiene and recognition confidence. Error penalty is linear
    // (each blocking defect matters), while warning/info penalties are strictly monotonic
    // yet bounded so a noisy hand-drawn CV sketch is not crushed by many minor warnings.
    let warning_penalty = 0.30 * (1.0 - (-warnings / 6.0).exp());
    let info_penalty = 0.08 * (1.0 - (-infos / 8.0).exp());
    let hygiene = (1.0 - errors * 0.2 - warning_penalty - info_penalty).clamp(0.05, 1.0);
    let score = (0.55 * hygiene + 0.45 * drawing.provenance.confidence.clamp(0.0, 1.0)).clamp(0.0, 1.0);

    issues.sort_by_key(|i| (severity_rank(i.severity), i.code.clone(), i.entity_index.unwrap_or(usize::MAX)));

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

fn severity_rank(severity: IssueSeverity) -> u8 {
    match severity {
        IssueSeverity::Error => 0,
        IssueSeverity::Warning => 1,
        IssueSeverity::Info => 2,
    }
}

fn make_issue(code: &str, severity: IssueSeverity, message: String, entity_index: Option<usize>) -> QualityIssue {
    QualityIssue {
        code: code.to_string(),
        severity,
        message,
        entity_index,
    }
}

/// Signed 2D orientation cross product `(b-a) × (c-a)` in mm².
fn cross2(a: Point2, b: Point2, c: Point2) -> f64 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

fn point_to_segment_distance(p: Point2, a: Point2, b: Point2) -> f64 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len2 = dx * dx + dy * dy;
    if len2 <= 1e-12 {
        return p.distance_to(a);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0);
    Point2::new(a.x + t * dx, a.y + t * dy).distance_to(p)
}

/// True iff segments `ab` and `cd` cross strictly in their interiors (epsilon-tolerant orientation tests).
fn segments_properly_cross(a: Point2, b: Point2, c: Point2, d: Point2) -> bool {
    let scale = a.distance_to(b).max(c.distance_to(d)).max(1.0);
    let eps = ORIENT_EPS_MM * scale;
    let o1 = cross2(a, b, c);
    let o2 = cross2(a, b, d);
    let o3 = cross2(c, d, a);
    let o4 = cross2(c, d, b);
    let opposite = |x: f64, y: f64| (x > eps && y < -eps) || (x < -eps && y > eps);
    opposite(o1, o2) && opposite(o3, o4)
}

/// Overlap length (mm) of two collinear segments, or `None` if not collinear / overlap too short.
fn collinear_overlap_mm(a: Point2, b: Point2, c: Point2, d: Point2) -> Option<f64> {
    let len = a.distance_to(b);
    if len < GEOM_EPS_MM || c.distance_to(d) < GEOM_EPS_MM {
        return None;
    }
    let ux = (b.x - a.x) / len;
    let uy = (b.y - a.y) / len;
    let perp = |p: Point2| ((p.x - a.x) * uy - (p.y - a.y) * ux).abs();
    if perp(c) > COLLINEAR_TOL_MM || perp(d) > COLLINEAR_TOL_MM {
        return None;
    }
    let proj = |p: Point2| (p.x - a.x) * ux + (p.y - a.y) * uy;
    let (tc, td) = (proj(c), proj(d));
    let overlap = len.min(tc.max(td)) - 0.0_f64.max(tc.min(td));
    if overlap >= MIN_OVERLAP_MM {
        Some(overlap)
    } else {
        None
    }
}

fn polyline_segments(points: &[Point2], closed: bool) -> Vec<(Point2, Point2)> {
    if points.len() < 2 {
        return Vec::new();
    }
    let mut segs = Vec::with_capacity(points.len());
    for i in 0..points.len() - 1 {
        segs.push((points[i], points[i + 1]));
    }
    if closed && points.len() >= 3 {
        segs.push((*points.last().unwrap(), points[0]));
    }
    segs
}

fn polyline_self_intersects(points: &[Point2], closed: bool) -> bool {
    let segs = polyline_segments(points, closed);
    let n = segs.len();
    for i in 0..n {
        for j in (i + 2)..n {
            // In a closed polyline the first and last segments are adjacent through vertex 0.
            if closed && i == 0 && j == n - 1 {
                continue;
            }
            let (a, b) = segs[i];
            let (c, d) = segs[j];
            if segments_properly_cross(a, b, c, d) || collinear_overlap_mm(a, b, c, d).is_some() {
                return true;
            }
        }
    }
    false
}

fn check_overlapping_lines(primary: &[(usize, &Entity)], issues: &mut Vec<QualityIssue>) {
    let mut segs: Vec<(usize, Point2, Point2)> = Vec::new();
    for (idx, e) in primary {
        if e.layer() != "OUTLINE" {
            continue;
        }
        match e {
            Entity::Line { start, end, .. } if start.distance_to(*end) >= GEOM_EPS_MM => {
                segs.push((*idx, *start, *end));
            }
            Entity::Polyline { points, closed, .. } => {
                for (a, b) in polyline_segments(points, *closed) {
                    if a.distance_to(b) >= GEOM_EPS_MM {
                        segs.push((*idx, a, b));
                    }
                }
            }
            _ => {}
        }
    }
    let mut reported = 0usize;
    'outer: for i in 0..segs.len() {
        for j in (i + 1)..segs.len() {
            if segs[i].0 == segs[j].0 {
                continue; // overlaps inside one polyline are reported as self-intersection
            }
            if let Some(overlap) = collinear_overlap_mm(segs[i].1, segs[i].2, segs[j].1, segs[j].2) {
                issues.push(make_issue(
                    "W_OVERLAPPING_LINE",
                    IssueSeverity::Warning,
                    format!("OUTLINE 共线线段重叠 {overlap:.2} mm，可能为重复绘制"),
                    Some(segs[j].0),
                ));
                reported += 1;
                if reported >= MAX_TOPOLOGY_ISSUES {
                    break 'outer;
                }
            }
        }
    }
}

fn check_dangling_endpoints(primary: &[(usize, &Entity)], issues: &mut Vec<QualityIssue>) {
    let outline_lines: Vec<(usize, Point2, Point2)> = primary
        .iter()
        .filter_map(|(idx, e)| match e {
            Entity::Line { start, end, layer } if layer == "OUTLINE" && start.distance_to(*end) >= 0.5 => {
                Some((*idx, *start, *end))
            }
            _ => None,
        })
        .collect();
    // A lone open line or tiny 2-segment profile is a legitimate open profile, not a broken chain.
    if outline_lines.len() < DANGLING_MIN_LINES {
        return;
    }

    let mut endpoints: Vec<(usize, Point2)> = Vec::new();
    let mut circles: Vec<(Point2, f64)> = Vec::new();
    let mut poly_segs: Vec<(Point2, Point2)> = Vec::new();
    for (idx, e) in primary {
        match e {
            Entity::Line { start, end, .. } => {
                endpoints.push((*idx, *start));
                endpoints.push((*idx, *end));
            }
            Entity::Polyline { points, closed, .. } => {
                for p in points {
                    endpoints.push((*idx, *p));
                }
                poly_segs.extend(polyline_segments(points, *closed));
            }
            Entity::Circle { center, radius, .. } if *radius > GEOM_EPS_MM => {
                circles.push((*center, *radius));
            }
            _ => {}
        }
    }

    let mut reported = 0usize;
    for (idx, a, b) in &outline_lines {
        for p in [*a, *b] {
            let matched_endpoint = endpoints
                .iter()
                .any(|(other_idx, q)| *other_idx != *idx && p.distance_to(*q) <= DANGLING_TOL_MM);
            let matched_circle = circles.iter().any(|(c, r)| {
                let d = p.distance_to(*c);
                d <= DANGLING_TOL_MM || (d - r).abs() <= DANGLING_TOL_MM
            });
            let matched_polyline = poly_segs
                .iter()
                .any(|(s, t)| point_to_segment_distance(p, *s, *t) <= DANGLING_TOL_MM);
            if !matched_endpoint && !matched_circle && !matched_polyline {
                issues.push(make_issue(
                    "W_DANGLING_ENDPOINT",
                    IssueSeverity::Warning,
                    format!("OUTLINE 轮廓端点 ({:.1}, {:.1}) mm 附近无相邻端点或圆轮廓，可能存在断口", p.x, p.y),
                    Some(*idx),
                ));
                reported += 1;
                if reported >= MAX_TOPOLOGY_ISSUES {
                    return;
                }
            }
        }
    }
}

fn check_title_block(drawing: &CadDrawing, issues: &mut Vec<QualityIssue>) {
    let tb = &drawing.title_block;
    let required = [
        ("图号", tb.drawing_no.as_str()),
        ("图样名称", tb.title.as_str()),
        ("材料标记", tb.material.as_str()),
        ("比例", tb.scale_label.as_str()),
        ("设计", tb.designer.as_str()),
    ];
    for (label, value) in required {
        if value.trim().is_empty() {
            issues.push(make_issue(
                "W_MISSING_TITLE_FIELD",
                IssueSeverity::Warning,
                format!("标题栏必填字段「{label}」为空，请补充 GB/T 10609.1 标题栏信息"),
                None,
            ));
        }
    }
}

fn normalized_indices(indices: &[usize]) -> Vec<usize> {
    let mut key = indices.to_vec();
    key.sort_unstable();
    key.dedup();
    key
}

fn distinct_kind_count(kinds: &[ConstraintKind]) -> usize {
    let mut unique: Vec<ConstraintKind> = Vec::new();
    for k in kinds {
        if !unique.contains(k) {
            unique.push(*k);
        }
    }
    unique.len()
}

fn entity_line(drawing: &CadDrawing, idx: usize) -> Option<(Point2, Point2)> {
    match drawing.entities.get(idx)? {
        Entity::Line { start, end, .. } => Some((*start, *end)),
        _ => None,
    }
}

fn entity_circle_center(drawing: &CadDrawing, idx: usize) -> Option<Point2> {
    match drawing.entities.get(idx)? {
        Entity::Circle { center, .. } | Entity::Arc { center, .. } => Some(*center),
        _ => None,
    }
}

fn check_constraints(drawing: &CadDrawing, issues: &mut Vec<QualityIssue>) {
    let mut groups: BTreeMap<Vec<usize>, Vec<&Constraint>> = BTreeMap::new();
    let mut per_entity: BTreeMap<usize, usize> = BTreeMap::new();
    for c in &drawing.constraints {
        groups.entry(normalized_indices(&c.entity_indices)).or_default().push(c);
        for &idx in &c.entity_indices {
            *per_entity.entry(idx).or_insert(0) += 1;
        }
    }

    let mut emitted = 0usize;
    for (key, list) in &groups {
        if emitted >= MAX_TOPOLOGY_ISSUES * 2 {
            break;
        }
        let kinds: Vec<ConstraintKind> = list.iter().map(|c| c.kind).collect();
        let has = |k: ConstraintKind| kinds.contains(&k);
        let label = format!("{:?}", key);

        let conflict = if has(ConstraintKind::Horizontal) && has(ConstraintKind::Vertical) {
            Some("同一图元同时施加水平与竖直约束，几何上相互矛盾".to_string())
        } else if has(ConstraintKind::Parallel) && has(ConstraintKind::Perpendicular) {
            Some("同一图元组同时施加平行与垂直约束，几何上相互矛盾".to_string())
        } else if key.len() == 1 {
            if let Some((a, b)) = entity_line(drawing, key[0]) {
                let len = a.distance_to(b);
                if len >= GEOM_EPS_MM && has(ConstraintKind::Horizontal) && (a.y - b.y).abs() > len * 0.15 {
                    Some("水平约束与线段实际倾斜方向冲突".to_string())
                } else if len >= GEOM_EPS_MM && has(ConstraintKind::Vertical) && (a.x - b.x).abs() > len * 0.15 {
                    Some("竖直约束与线段实际倾斜方向冲突".to_string())
                } else {
                    None
                }
            } else {
                None
            }
        } else if key.len() == 2 && has(ConstraintKind::Concentric) {
            match (entity_circle_center(drawing, key[0]), entity_circle_center(drawing, key[1])) {
                (Some(c1), Some(c2)) if c1.distance_to(c2) > CENTER_CONFLICT_TOL_MM => {
                    Some(format!("同心约束与两圆圆心偏差 {:.2} mm 冲突", c1.distance_to(c2)))
                }
                _ => None,
            }
        } else if key.len() == 2 && has(ConstraintKind::Coincident) {
            match (entity_line(drawing, key[0]), entity_line(drawing, key[1])) {
                (Some((a1, b1)), Some((a2, b2))) => {
                    let touch = a1.distance_to(a2) <= DANGLING_TOL_MM
                        || a1.distance_to(b2) <= DANGLING_TOL_MM
                        || b1.distance_to(a2) <= DANGLING_TOL_MM
                        || b1.distance_to(b2) <= DANGLING_TOL_MM;
                    let overlap = collinear_overlap_mm(a1, b1, a2, b2).is_some();
                    if !touch && !overlap {
                        Some("重合约束施加于既不相交也不共线的两条线段".to_string())
                    } else {
                        None
                    }
                }
                _ => None,
            }
        } else {
            None
        };

        // Two numeric constraints of the same kind with incompatible values are also a conflict.
        let numeric_conflict = kinds.iter().enumerate().find_map(|(i, kind)| {
            let vi = list[i].value?;
            list.iter().skip(i + 1).enumerate().find_map(|(j, other)| {
                let vj = list[i + j + 1].value?;
                if other.kind == *kind && (vi - vj).abs() > DIM_VALUE_TOL_MM {
                    Some(format!("同一约束类型存在冲突数值（{vi:.2} 与 {vj:.2}）"))
                } else {
                    None
                }
            })
        });

        if let Some(reason) = conflict.or(numeric_conflict) {
            issues.push(make_issue(
                "E_CONFLICTING_CONSTRAINT",
                IssueSeverity::Error,
                format!("图元集 {label} 约束冲突：{reason}"),
                key.first().copied(),
            ));
            emitted += 1;
            continue;
        }

        let mut seen: Vec<&Constraint> = Vec::new();
        let mut duplicate = false;
        for c in list {
            if seen.iter().any(|p| p.kind == c.kind && p.value == c.value) {
                duplicate = true;
                break;
            }
            seen.push(c);
        }
        if duplicate || distinct_kind_count(&kinds) > 1 {
            issues.push(make_issue(
                "W_OVERCONSTRAINED",
                IssueSeverity::Warning,
                format!("图元集 {label} 存在重复或多重叠加约束，请检查自由度"),
                key.first().copied(),
            ));
            emitted += 1;
        }
    }

    for (&idx, &count) in &per_entity {
        if count > MAX_CONSTRAINTS_PER_ENTITY && emitted < MAX_TOPOLOGY_ISSUES * 2 {
            issues.push(make_issue(
                "W_OVERCONSTRAINED",
                IssueSeverity::Warning,
                format!("图元 #{idx} 关联 {count} 条约束，疑似过约束"),
                Some(idx),
            ));
            emitted += 1;
        }
    }
}

struct DimensionSignature {
    tag: u8,
    text: String,
    value: f64,
    x: f64,
    y: f64,
    offset: f64,
    angle: f64,
}

fn dimension_signature(d: &Dimension) -> DimensionSignature {
    let text = match d {
        Dimension::Linear { text, .. }
        | Dimension::Diameter { text, .. }
        | Dimension::Radius { text, .. } => text.clone().unwrap_or_default().trim().to_string(),
    };
    match d {
        Dimension::Linear {
            p1,
            p2,
            offset_mm,
            horizontal,
            ..
        } => DimensionSignature {
            tag: 0,
            text,
            value: if *horizontal {
                (p2.x - p1.x).abs()
            } else {
                (p2.y - p1.y).abs()
            },
            x: (p1.x + p2.x) * 0.5,
            y: (p1.y + p2.y) * 0.5,
            offset: *offset_mm,
            angle: if *horizontal { 0.0 } else { 90.0 },
        },
        Dimension::Diameter {
            center,
            diameter,
            angle_deg,
            ..
        } => DimensionSignature {
            tag: 1,
            text,
            value: *diameter,
            x: center.x,
            y: center.y,
            offset: 0.0,
            angle: *angle_deg,
        },
        Dimension::Radius {
            center,
            radius,
            angle_deg,
            ..
        } => DimensionSignature {
            tag: 2,
            text,
            value: *radius,
            x: center.x,
            y: center.y,
            offset: 0.0,
            angle: *angle_deg,
        },
    }
}

fn same_dimension(a: &DimensionSignature, b: &DimensionSignature) -> bool {
    a.tag == b.tag
        && a.text == b.text
        && (a.value - b.value).abs() <= DIM_VALUE_TOL_MM
        && (a.x - b.x).abs() <= DIM_LOC_TOL_MM
        && (a.y - b.y).abs() <= DIM_LOC_TOL_MM
        && (a.offset - b.offset).abs() <= DIM_LOC_TOL_MM
        && (a.angle - b.angle).abs() <= 1.0
}

fn check_duplicate_dimensions(drawing: &CadDrawing, issues: &mut Vec<QualityIssue>) {
    let mut seen: Vec<DimensionSignature> = Vec::new();
    for d in &drawing.dimensions {
        let sig = dimension_signature(d);
        if seen.iter().any(|prev| same_dimension(prev, &sig)) {
            issues.push(make_issue(
                "W_DUPLICATE_DIMENSION",
                IssueSeverity::Warning,
                "检测到数值与标注位置均相同的重复尺寸".into(),
                None,
            ));
        } else {
            seen.push(sig);
        }
    }
}
