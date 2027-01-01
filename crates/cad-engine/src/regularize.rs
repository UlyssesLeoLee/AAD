use domain_cad::{
    Constraint, ConstraintKind, Entity, Layer, Point2, LAYER_CENTER, LAYER_OUTLINE,
};

/// Tuning knobs for geometry regularization (clean-up of pixel/sketch noise into engineering geometry).
#[derive(Debug, Clone)]
pub struct RegularizeOptions {
    /// Angle tolerance in degrees within which slanted lines snap to exact horizontal or vertical.
    pub angle_tol_deg: f64,
    /// Distance threshold in model mm for merging near-coincident endpoints.
    pub point_snap_mm: f64,
    /// Coordinate rounding grid in model mm.
    pub coord_grid_mm: f64,
    /// Remove zero-length and duplicate geometry.
    pub remove_degenerate: bool,
    /// Generate cross centerlines through circles on `CENTER` layer when missing.
    pub auto_centerlines: bool,
    /// If provided, scale the whole model uniformly around origin by `reference_target_mm / reference_source_mm`.
    pub reference_source_mm: Option<f64>,
    /// Target overall span (or reference source span) in true mm. If `reference_source_mm` is `None`, longest axis-aligned bbox span is scaled to this value.
    pub reference_target_mm: Option<f64>,
}

impl Default for RegularizeOptions {
    fn default() -> Self {
        Self {
            angle_tol_deg: 6.0,
            point_snap_mm: 1.2,
            coord_grid_mm: 0.05,
            remove_degenerate: true,
            auto_centerlines: true,
            reference_source_mm: None,
            reference_target_mm: None,
        }
    }
}

/// Statistics describing what regularization changed in the raw draft.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct RegularizeReport {
    /// Number of slanted lines snapped to exact horizontal or vertical.
    pub hv_snapped_lines: usize,
    /// Number of endpoint clusters merged to eliminate hand-drawn gaps.
    pub merged_endpoint_groups: usize,
    /// Number of degenerate (zero-length) entities removed.
    pub removed_degenerate: usize,
    /// Number of duplicate entities removed.
    pub removed_duplicates: usize,
    /// Number of geometric constraints inferred automatically.
    pub inferred_constraints: usize,
    /// Uniform scale factor applied to model coordinates before constraints.
    pub calibration_factor: f64,
    /// Number of centerlines auto-generated through circular features.
    pub added_centerlines: usize,
}

/// Result of regularization stage.
#[derive(Debug, Clone)]
pub struct RegularizedGeometry {
    /// Cleaned entities (centerlines appended at the end).
    pub entities: Vec<Entity>,
    /// Inferred and supplied constraints (entity indices match `entities`).
    pub constraints: Vec<Constraint>,
    /// Change summary.
    pub report: RegularizeReport,
}

/// Run calibration, H/V snapping, endpoint merging, deduplication and constraint inference.
pub fn regularize_entities(
    input_entities: &[Entity],
    existing_constraints: &[Constraint],
    opts: &RegularizeOptions,
) -> RegularizedGeometry {
    let mut report = RegularizeReport {
        calibration_factor: 1.0,
        ..RegularizeReport::default()
    };
    let mut entities = input_entities.to_vec();

    // 1. Uniform calibration into real millimetre dimensions.
    let mut calib = 1.0;
    if let (Some(src), Some(target)) = (opts.reference_source_mm, opts.reference_target_mm) {
        if src > 1e-6 && target > 0.0 {
            calib = target / src;
        }
    } else if let Some(target) = opts.reference_target_mm {
        let span = model_span(&entities);
        if span > 1e-6 && target > 0.0 {
            calib = target / span;
        }
    }
    if (calib - 1.0).abs() > 1e-9 {
        for e in &mut entities {
            *e = e.scaled_translated(calib, 0.0, 0.0);
        }
    }
    report.calibration_factor = round_to(calib, 6);

    // 2. Snap near-horizontal / near-vertical lines to exact orthogonality.
    for e in &mut entities {
        if let Entity::Line { start, end, .. } = e {
            let dx = end.x - start.x;
            let dy = end.y - start.y;
            let len = dx.hypot(dy);
            if len < 1e-6 {
                continue;
            }
            let angle = dy.atan2(dx).to_degrees(); // -180..=180
            let a = angle.abs();
            let horiz_dev = a.min(180.0 - a); // deviation from 0 or 180
            let vert_dev = (a - 90.0).abs(); // deviation from ±90
            if horiz_dev <= opts.angle_tol_deg {
                let y_mid = (start.y + end.y) * 0.5;
                let (s, t) = (start.x.min(end.x), start.x.max(end.x));
                *start = Point2::new(s, y_mid);
                *end = Point2::new(t, y_mid);
                report.hv_snapped_lines += 1;
            } else if vert_dev <= opts.angle_tol_deg {
                let x_mid = (start.x + end.x) * 0.5;
                let (b, t) = (start.y.min(end.y), start.y.max(end.y));
                *start = Point2::new(x_mid, b);
                *end = Point2::new(x_mid, t);
                report.hv_snapped_lines += 1;
            }
        }
    }

    // 3. Merge near-coincident endpoints (greedy centroid clusters within `point_snap_mm`).
    let snap_r = opts.point_snap_mm.max(0.0);
    let mut clusters: Vec<Vec<Point2>> = Vec::new();
    let find_or_assign = |p: Point2, clusters: &mut Vec<Vec<Point2>>| -> usize {
        for (ci, members) in clusters.iter_mut().enumerate() {
            let cx: f64 = members.iter().map(|q| q.x).sum::<f64>() / members.len() as f64;
            let cy: f64 = members.iter().map(|q| q.y).sum::<f64>() / members.len() as f64;
            if (p.x - cx).hypot(p.y - cy) <= snap_r {
                members.push(p);
                return ci;
            }
        }
        clusters.push(vec![p]);
        clusters.len() - 1
    };

    // First pass: greedily cluster all line endpoints within snap radius.
    for e in &entities {
        if let Entity::Line { start, end, .. } = e {
            find_or_assign(*start, &mut clusters);
            find_or_assign(*end, &mut clusters);
        }
    }

    // Compute one stable centroid per cluster and rewrite endpoints to snapped centroids.
    let centroid: Vec<Point2> = clusters
        .iter()
        .map(|members| {
            let n = members.len() as f64;
            Point2::new(
                members.iter().map(|p| p.x).sum::<f64>() / n,
                members.iter().map(|p| p.y).sum::<f64>() / n,
            )
            .snap(opts.coord_grid_mm)
        })
        .collect();
    // Materialize cluster assignment cleanly without dead bookkeeping above.
    let mut assigned: Vec<Option<(usize, usize)>> = Vec::with_capacity(entities.len());
    for e in &entities {
        match e {
            Entity::Line { start, end, .. } => {
                let cs = find_cluster_for(*start, &clusters, snap_r);
                let ce = find_cluster_for(*end, &clusters, snap_r);
                assigned.push(Some((cs, ce)));
            }
            _ => assigned.push(None),
        }
    }
    report.merged_endpoint_groups = clusters.iter().filter(|m| m.len() > 1).count();

    for (idx, e) in entities.iter_mut().enumerate() {
        if let Some((cs, ce)) = assigned[idx] {
            if let Entity::Line { start, end, .. } = e {
                *start = centroid[cs];
                *end = centroid[ce];
            }
        }
        // Snap polyline vertices and circle centres/radii to coordinate grid.
        match e {
            Entity::Polyline { points, .. } => {
                for p in points.iter_mut() {
                    *p = p.snap(opts.coord_grid_mm);
                }
            }
            Entity::Circle { center, radius, .. } => {
                *center = center.snap(opts.coord_grid_mm);
                *radius = round_to(*radius, 3).max(0.05);
            }
            _ => {}
        }
    }

    // 4. Remove degenerate entities.
    if opts.remove_degenerate {
        let before = entities.len();
        entities.retain(|e| match e {
            Entity::Line { start, end, .. } => start.distance_to(*end) >= 0.1,
            Entity::Circle { radius, .. } | Entity::Arc { radius, .. } => *radius >= 0.05,
            Entity::Polyline { points, .. } => points.len() >= 2,
            Entity::Text { value, .. } => !value.trim().is_empty(),
        });
        report.removed_degenerate = before - entities.len();
    }

    // 5. Remove exact/near duplicates (ignoring direction on lines and layers on circles).
    let mut deduped: Vec<Entity> = Vec::with_capacity(entities.len());
    let mut dup_count = 0usize;
    'outer: for e in entities {
        for existing in &deduped {
            if same_geometry(existing, &e) {
                dup_count += 1;
                continue 'outer;
            }
        }
        deduped.push(e);
    }
    report.removed_duplicates = dup_count;
    let mut entities = deduped;

    // 6. Ensure all referenced layers exist in the table (caller also ensures defaults; here normalize names).
    for e in &mut entities {
        let lname = e.layer().to_string();
        if !matches!(lname.as_str(), "OUTLINE" | "THIN" | "CENTER" | "HIDDEN" | "DIM" | "FRAME" | "TITLE") {
            set_entity_layer(e, LAYER_OUTLINE);
        }
    }

    // 7. Infer geometric constraints on primary geometry (indices into final `entities`).
    let mut constraints = existing_constraints.to_vec();
    fn has_constraint(list: &[Constraint], kind: ConstraintKind, indices: &[usize]) -> bool {
        list.iter().any(|c| c.kind == kind && c.entity_indices == indices)
    }
    let n_primary = entities.len();
    for (i, e) in entities.iter().enumerate().take(n_primary) {
        match e {
            Entity::Line { start, end, .. } => {
                if (start.y - end.y).abs() < 1e-6 && !has_constraint(&constraints, ConstraintKind::Horizontal, &[i]) {
                    constraints.push(Constraint {
                        kind: ConstraintKind::Horizontal,
                        entity_indices: vec![i],
                        value: None,
                    });
                } else if (start.x - end.x).abs() < 1e-6 && !has_constraint(&constraints, ConstraintKind::Vertical, &[i]) {
                    constraints.push(Constraint {
                        kind: ConstraintKind::Vertical,
                        entity_indices: vec![i],
                        value: None,
                    });
                }
            }
            _ => {}
        }
    }
    // Concentric circles (within 0.4 mm after snap).
    for i in 0..n_primary {
        if let Entity::Circle { center: c1, .. } = &entities[i] {
            for j in (i + 1)..n_primary {
                if let Entity::Circle { center: c2, .. } = &entities[j] {
                    if c1.distance_to(*c2) <= 0.4
                        && !has_constraint(&constraints, ConstraintKind::Concentric, &[i, j])
                    {
                        constraints.push(Constraint {
                            kind: ConstraintKind::Concentric,
                            entity_indices: vec![i, j],
                            value: None,
                        });
                    }
                }
            }
        }
    }
    // Coincident line endpoints sharing exact snapped points (cap 120).
    let mut coincident_added = 0usize;
    for i in 0..n_primary {
        if coincident_added >= 120 {
            break;
        }
        for j in (i + 1)..n_primary {
            if coincident_added >= 120 {
                break;
            }
            if let (Entity::Line { start: s1, end: e1, .. }, Entity::Line { start: s2, end: e2, .. }) =
                (&entities[i], &entities[j])
            {
                let share = s1.distance_to(*s2) < 1e-6
                    || s1.distance_to(*e2) < 1e-6
                    || e1.distance_to(*s2) < 1e-6
                    || e1.distance_to(*e2) < 1e-6;
                if share && !has_constraint(&constraints, ConstraintKind::Coincident, &[i, j]) {
                    constraints.push(Constraint {
                        kind: ConstraintKind::Coincident,
                        entity_indices: vec![i, j],
                        value: None,
                    });
                    coincident_added += 1;
                }
            }
        }
    }
    report.inferred_constraints = constraints.len();

    // 8. Auto centerlines through primary circles (kept separate from inferred constraint indices).
    let mut added_centerlines = 0usize;
    if opts.auto_centerlines {
        let mut centers_to_mark: Vec<(Point2, f64)> = Vec::new();
        for e in entities.iter().take(n_primary) {
            if let Entity::Circle { center, radius, layer } = e {
                if layer == LAYER_OUTLINE {
                    centers_to_mark.push((*center, *radius));
                }
            }
        }
        for (center, radius) in centers_to_mark {
            let span = radius * 1.35;
            let has_h = entities.iter().any(|e| match e {
                Entity::Line { start, end, layer } if layer == LAYER_CENTER => {
                    (start.y - center.y).abs() < 0.3
                        && (end.y - center.y).abs() < 0.3
                        && start.x.min(end.x) <= center.x - radius
                        && start.x.max(end.x) >= center.x + radius
                }
                _ => false,
            });
            if !has_h {
                entities.push(Entity::line(
                    Point2::new(center.x - span, center.y),
                    Point2::new(center.x + span, center.y),
                    LAYER_CENTER,
                ));
                added_centerlines += 1;
            }
            let has_v = entities.iter().any(|e| match e {
                Entity::Line { start, end, layer } if layer == LAYER_CENTER => {
                    (start.x - center.x).abs() < 0.3
                        && (end.x - center.x).abs() < 0.3
                        && start.y.min(end.y) <= center.y - radius
                        && start.y.max(end.y) >= center.y + radius
                }
                _ => false,
            });
            if !has_v {
                entities.push(Entity::line(
                    Point2::new(center.x, center.y - span),
                    Point2::new(center.x, center.y + span),
                    LAYER_CENTER,
                ));
                added_centerlines += 1;
            }
        }
    }
    report.added_centerlines = added_centerlines;

    RegularizedGeometry {
        entities,
        constraints,
        report,
    }
}

fn find_cluster_for(p: Point2, clusters: &[Vec<Point2>], _snap_r: f64) -> usize {
    // clusters were formed in insertion order; match to the cluster whose centroid is closest.
    let mut best_i = 0usize;
    let mut best_d = f64::MAX;
    for (i, members) in clusters.iter().enumerate() {
        let n = members.len() as f64;
        let cx = members.iter().map(|q| q.x).sum::<f64>() / n;
        let cy = members.iter().map(|q| q.y).sum::<f64>() / n;
        let d = (p.x - cx).hypot(p.y - cy);
        if d < best_d {
            best_d = d;
            best_i = i;
        }
    }
    best_i
}

fn set_entity_layer(e: &mut Entity, layer: &str) {
    match e {
        Entity::Line { layer: l, .. }
        | Entity::Circle { layer: l, .. }
        | Entity::Arc { layer: l, .. }
        | Entity::Polyline { layer: l, .. }
        | Entity::Text { layer: l, .. } => *l = layer.to_string(),
    }
}

fn round_to(v: f64, decimals: i32) -> f64 {
    let m = 10f64.powi(decimals);
    (v * m).round() / m
}

fn model_span(entities: &[Entity]) -> f64 {
    let mut bounds: Option<domain_cad::BoundingBox> = None;
    for e in entities {
        if let Some(b) = e.bounds() {
            if matches!(e.layer(), "FRAME" | "TITLE") {
                continue;
            }
            match &mut bounds {
                Some(acc) => acc.include_box(&b),
                None => bounds = Some(b),
            }
        }
    }
    bounds.map(|b| b.width().max(b.height())).unwrap_or(0.0)
}

fn same_geometry(a: &Entity, b: &Entity) -> bool {
    match (a, b) {
        (
            Entity::Line {
                start: s1,
                end: e1,
                layer: l1,
            },
            Entity::Line {
                start: s2,
                end: e2,
                layer: l2,
            },
        ) => {
            l1 == l2
                && ((s1.distance_to(*s2) < 0.05 && e1.distance_to(*e2) < 0.05)
                    || (s1.distance_to(*e2) < 0.05 && e1.distance_to(*s2) < 0.05))
        }
        (
            Entity::Circle {
                center: c1,
                radius: r1,
                ..
            },
            Entity::Circle {
                center: c2,
                radius: r2,
                ..
            },
        ) => c1.distance_to(*c2) < 0.05 && (r1 - r2).abs() < 0.05,
        _ => false,
    }
}

/// Filter layers that are referenced so exporters never emit empty duplicate layer names.
pub fn ensure_layers_present(layers: &mut Vec<Layer>, entities: &[Entity]) {
    for e in entities {
        let lname = e.layer();
        if !layers.iter().any(|l| l.name == lname) {
            layers.push(Layer {
                name: lname.to_string(),
                label_zh: lname.to_string(),
                aci_color: 7,
                preview_color: "#e5e7eb".to_string(),
                line_style: domain_cad::LineStyle::Continuous,
                lineweight_mm: 0.35,
                visible: true,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regularization_closes_gaps_snaps_hv_and_infers_constraints() {
        let input = vec![
            Entity::line(Point2::new(0.0, 0.0), Point2::new(99.2, 0.8), LAYER_OUTLINE), // near horizontal
            Entity::line(Point2::new(99.4, 0.4), Point2::new(100.1, 59.5), LAYER_OUTLINE), // near vertical with 0.8mm gap
            Entity::circle(Point2::new(50.0, 30.0), 10.0, LAYER_OUTLINE),
            Entity::circle(Point2::new(50.1, 29.9), 5.0, LAYER_OUTLINE), // concentric after merge
        ];
        let opts = RegularizeOptions {
            angle_tol_deg: 6.0,
            point_snap_mm: 1.5,
            reference_target_mm: Some(100.0),
            reference_source_mm: Some(100.0),
            ..RegularizeOptions::default()
        };
        let r = regularize_entities(&input, &[], &opts);
        assert_eq!(r.report.hv_snapped_lines, 2);
        assert!(r.report.merged_endpoint_groups >= 1);
        assert!(r.constraints.iter().any(|c| c.kind == ConstraintKind::Horizontal));
        assert!(r.constraints.iter().any(|c| c.kind == ConstraintKind::Concentric));
        assert!(r.report.added_centerlines >= 2);
    }
}
