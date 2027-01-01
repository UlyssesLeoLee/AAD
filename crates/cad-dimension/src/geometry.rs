//! Deterministic derivation of GB/T dimensions from 2D outline geometry.

use crate::style::DimensionStyle;
use crate::tolerance::ToleranceClass;
use domain_cad::{Dimension, Entity, Point2, LAYER_DIM, LAYER_OUTLINE};
use serde::{Deserialize, Serialize};

/// Strategy used to place dimensions relative to the outline geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlacementMode {
    /// Baseline (基准标注): every size is measured from a single datum and
    /// stacked on successive parallel dimension-line tiers.
    Baseline,
    /// Chain (链式标注): consecutive feature coordinates are dimensioned in
    /// sequence, with alternating tiers so adjacent labels do not collide.
    Chain,
    /// Ordinate (坐标标注): each feature is referenced to the datum with an
    /// `X`/`Y` prefixed coordinate label on its own tier.
    Ordinate,
}

const COORD_EPS: f64 = 1e-4;

/// Derive linear and diameter dimensions from `LAYER_OUTLINE` lines and circles.
///
/// Only horizontal/vertical lines and full circles on `LAYER_OUTLINE` are
/// considered; all other entities and layers are ignored. Horizontal dimension
/// lines are placed below the outline and vertical dimension lines to the left,
/// with tier spacing derived from `style` so labels do not overlap.
pub fn auto_dimension_geometry(
    entities: &[Entity],
    style: &DimensionStyle,
    mode: PlacementMode,
) -> Vec<Dimension> {
    auto_dimension_geometry_with_tolerance(entities, style, mode, &ToleranceClass::None)
}

/// Same as [`auto_dimension_geometry`] with an explicit tolerance class applied
/// to every generated dimension label.
pub fn auto_dimension_geometry_with_tolerance(
    entities: &[Entity],
    style: &DimensionStyle,
    mode: PlacementMode,
    tolerance: &ToleranceClass,
) -> Vec<Dimension> {
    let outline = collect_outline(entities);
    let mut out = Vec::new();
    if outline.xs.len() < 2 && outline.ys.len() < 2 && outline.circles.is_empty() {
        return out;
    }

    let datum_x = outline.min_x;
    let datum_y = outline.min_y;
    let base = style.base_offset();
    let tier = style.tier_spacing();
    let ref_y = outline.min_y;
    let ref_x = outline.min_x;

    if outline.xs.len() >= 2 {
        match mode {
            PlacementMode::Baseline => {
                for (i, &x) in outline.xs.iter().enumerate().skip(1) {
                    let nominal = x - datum_x;
                    if nominal <= COORD_EPS {
                        continue;
                    }
                    out.push(Dimension::Linear {
                        p1: Point2::new(datum_x, ref_y),
                        p2: Point2::new(x, ref_y),
                        offset_mm: -(base + (i - 1) as f64 * tier),
                        horizontal: true,
                        text: Some(tolerance.format_dimension_text_with_style(nominal, style)),
                        tolerance: tolerance.to_domain_tolerance(),
                        layer: LAYER_DIM.to_string(),
                    });
                }
            }
            PlacementMode::Chain => {
                for (i, pair) in outline.xs.windows(2).enumerate() {
                    let nominal = pair[1] - pair[0];
                    if nominal <= COORD_EPS {
                        continue;
                    }
                    out.push(Dimension::Linear {
                        p1: Point2::new(pair[0], ref_y),
                        p2: Point2::new(pair[1], ref_y),
                        offset_mm: -(base + (i % 2) as f64 * tier),
                        horizontal: true,
                        text: Some(tolerance.format_dimension_text_with_style(nominal, style)),
                        tolerance: tolerance.to_domain_tolerance(),
                        layer: LAYER_DIM.to_string(),
                    });
                }
            }
            PlacementMode::Ordinate => {
                for (i, &x) in outline.xs.iter().enumerate() {
                    let nominal = x - datum_x;
                    let label = format!(
                        "X{}",
                        tolerance.format_dimension_text_with_style(nominal, style)
                    );
                    out.push(Dimension::Linear {
                        p1: Point2::new(datum_x, ref_y),
                        p2: Point2::new(x, ref_y),
                        offset_mm: -(base + i as f64 * tier),
                        horizontal: true,
                        text: Some(label),
                        tolerance: tolerance.to_domain_tolerance(),
                        layer: LAYER_DIM.to_string(),
                    });
                }
            }
        }
    }

    if outline.ys.len() >= 2 {
        match mode {
            PlacementMode::Baseline => {
                for (i, &y) in outline.ys.iter().enumerate().skip(1) {
                    let nominal = y - datum_y;
                    if nominal <= COORD_EPS {
                        continue;
                    }
                    out.push(Dimension::Linear {
                        p1: Point2::new(ref_x, datum_y),
                        p2: Point2::new(ref_x, y),
                        offset_mm: -(base + (i - 1) as f64 * tier),
                        horizontal: false,
                        text: Some(tolerance.format_dimension_text_with_style(nominal, style)),
                        tolerance: tolerance.to_domain_tolerance(),
                        layer: LAYER_DIM.to_string(),
                    });
                }
            }
            PlacementMode::Chain => {
                for (i, pair) in outline.ys.windows(2).enumerate() {
                    let nominal = pair[1] - pair[0];
                    if nominal <= COORD_EPS {
                        continue;
                    }
                    out.push(Dimension::Linear {
                        p1: Point2::new(ref_x, pair[0]),
                        p2: Point2::new(ref_x, pair[1]),
                        offset_mm: -(base + (i % 2) as f64 * tier),
                        horizontal: false,
                        text: Some(tolerance.format_dimension_text_with_style(nominal, style)),
                        tolerance: tolerance.to_domain_tolerance(),
                        layer: LAYER_DIM.to_string(),
                    });
                }
            }
            PlacementMode::Ordinate => {
                for (i, &y) in outline.ys.iter().enumerate() {
                    let nominal = y - datum_y;
                    let label = format!(
                        "Y{}",
                        tolerance.format_dimension_text_with_style(nominal, style)
                    );
                    out.push(Dimension::Linear {
                        p1: Point2::new(ref_x, datum_y),
                        p2: Point2::new(ref_x, y),
                        offset_mm: -(base + i as f64 * tier),
                        horizontal: false,
                        text: Some(label),
                        tolerance: tolerance.to_domain_tolerance(),
                        layer: LAYER_DIM.to_string(),
                    });
                }
            }
        }
    }

    for (i, &(center, radius)) in outline.circles.iter().enumerate() {
        let diameter = 2.0 * radius;
        let label = format!(
            "\u{00D8}{}",
            tolerance.format_dimension_text_with_style(diameter, style)
        );
        out.push(Dimension::Diameter {
            center,
            diameter,
            angle_deg: (45.0 + 60.0 * i as f64) % 360.0,
            text: Some(label),
            tolerance: tolerance.to_domain_tolerance(),
            layer: LAYER_DIM.to_string(),
        });
    }

    out
}

struct OutlineGeometry {
    xs: Vec<f64>,
    ys: Vec<f64>,
    circles: Vec<(Point2, f64)>,
    min_x: f64,
    min_y: f64,
}

fn collect_outline(entities: &[Entity]) -> OutlineGeometry {
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    let mut circles = Vec::new();
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;

    for e in entities {
        if e.layer() != LAYER_OUTLINE {
            continue;
        }
        match e {
            Entity::Line { start, end, .. } => {
                if (start.y - end.y).abs() <= COORD_EPS && (start.x - end.x).abs() > COORD_EPS {
                    ys.push(start.y);
                    xs.push(start.x.min(end.x));
                    xs.push(start.x.max(end.x));
                    min_x = min_x.min(start.x.min(end.x));
                    min_y = min_y.min(start.y);
                } else if (start.x - end.x).abs() <= COORD_EPS
                    && (start.y - end.y).abs() > COORD_EPS
                {
                    xs.push(start.x);
                    ys.push(start.y.min(end.y));
                    ys.push(start.y.max(end.y));
                    min_x = min_x.min(start.x);
                    min_y = min_y.min(start.y.min(end.y));
                }
            }
            Entity::Circle { center, radius, .. } if *radius > COORD_EPS => {
                circles.push((*center, *radius));
                xs.push(center.x - radius);
                xs.push(center.x + radius);
                ys.push(center.y - radius);
                ys.push(center.y + radius);
                min_x = min_x.min(center.x - radius);
                min_y = min_y.min(center.y - radius);
            }
            _ => {}
        }
    }

    dedup_sorted(&mut xs);
    dedup_sorted(&mut ys);
    circles.sort_by(|a, b| {
        (a.0.x, a.0.y, a.1)
            .partial_cmp(&(b.0.x, b.0.y, b.1))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    if !min_x.is_finite() {
        min_x = 0.0;
    }
    if !min_y.is_finite() {
        min_y = 0.0;
    }
    OutlineGeometry {
        xs,
        ys,
        circles,
        min_x,
        min_y,
    }
}

fn dedup_sorted(values: &mut Vec<f64>) {
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut kept: Vec<f64> = Vec::with_capacity(values.len());
    for v in values.drain(..) {
        if kept.last().map_or(true, |last| (v - last).abs() > COORD_EPS) {
            kept.push(v);
        }
    }
    *values = kept;
}
