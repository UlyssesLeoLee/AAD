//! Composable annotation items and their DXF/SVG-ready CAD entities.

use crate::gdt::GdtFrame;
use crate::roughness::SurfaceRoughness;
use crate::style::DimensionStyle;
use crate::tolerance::ToleranceClass;
use domain_cad::{arc_point, Entity, Point2, LAYER_DIM, LAYER_THIN};
use serde::{Deserialize, Serialize};

/// A single GB/T annotation item ready to be rendered onto `LAYER_DIM` / `LAYER_THIN`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AnnotationItem {
    /// Linear horizontal or vertical dimension with tolerance class.
    LinearDimension {
        /// First measured point in drawing coordinates.
        p1: Point2,
        /// Second measured point in drawing coordinates.
        p2: Point2,
        /// `true` for horizontal measurement, `false` for vertical.
        horizontal: bool,
        /// Signed offset of the dimension line from the measured points.
        offset_mm: f64,
        /// Tolerance class applied to the dimension text.
        tolerance: ToleranceClass,
    },
    /// Diameter dimension of a circle or arc.
    DiameterDimension {
        /// Circle centre.
        center: Point2,
        /// Diameter in millimetres.
        diameter: f64,
        /// Leader angle in degrees CCW from +X.
        angle_deg: f64,
        /// Tolerance class applied to the diameter text.
        tolerance: ToleranceClass,
    },
    /// Geometric tolerance frame anchored at `position`.
    Gdt {
        /// Boxed GD&T frame.
        frame: GdtFrame,
        /// Bottom-left insertion point of the frame box.
        position: Point2,
        /// Optional measured feature point connected by a leader.
        #[serde(default)]
        leader_anchor: Option<Point2>,
    },
    /// Surface roughness callout anchored at `position`.
    Roughness {
        /// Surface texture callout.
        roughness: SurfaceRoughness,
        /// Surface point where the leader starts.
        position: Point2,
        /// Leader angle in degrees CCW from +X.
        leader_angle_deg: f64,
    },
    /// Free-form technical note text.
    Note {
        /// Text insertion baseline point.
        position: Point2,
        /// Note content.
        text: String,
        /// Optional explicit cap height override in mm.
        #[serde(default)]
        height_mm: Option<f64>,
    },
}

/// Compose annotation entities using GB/T [`DimensionStyle::default`].
pub fn compose_annotation_entities(items: &[AnnotationItem]) -> Vec<Entity> {
    compose_annotation_entities_with_style(items, &DimensionStyle::default())
}

/// Compose annotation entities using a custom GB/T dimension style.
///
/// Extension lines, leaders and frame boxes use `LAYER_THIN`; dimension lines,
/// arrowheads, symbol strokes and text use `LAYER_DIM`.
pub fn compose_annotation_entities_with_style(
    items: &[AnnotationItem],
    style: &DimensionStyle,
) -> Vec<Entity> {
    let mut out = Vec::new();
    for item in items {
        match item {
            AnnotationItem::LinearDimension {
                p1,
                p2,
                horizontal,
                offset_mm,
                tolerance,
            } => out.extend(compose_linear(*p1, *p2, *horizontal, *offset_mm, tolerance, style)),
            AnnotationItem::DiameterDimension {
                center,
                diameter,
                angle_deg,
                tolerance,
            } => out.extend(compose_diameter(*center, *diameter, *angle_deg, tolerance, style)),
            AnnotationItem::Gdt {
                frame,
                position,
                leader_anchor,
            } => out.extend(compose_gdt(frame, *position, *leader_anchor, style)),
            AnnotationItem::Roughness {
                roughness,
                position,
                leader_angle_deg,
            } => out.extend(roughness.compose_roughness_entities(
                *position,
                style,
                *leader_angle_deg,
            )),
            AnnotationItem::Note {
                position,
                text,
                height_mm,
            } => out.push(Entity::text(
                *position,
                height_mm.unwrap_or(style.text_height_mm),
                text.clone(),
                LAYER_DIM,
            )),
        }
    }
    out
}

/// Chevron arrowhead whose point is `tip` and whose wings extend along
/// `direction_deg` (so the arrow points opposite `direction_deg`).
fn arrowhead(tip: Point2, direction_deg: f64, size: f64, layer: &str) -> Vec<Entity> {
    let a = arc_point(tip, size, direction_deg + 20.0);
    let b = arc_point(tip, size, direction_deg - 20.0);
    vec![
        Entity::line(tip, a, layer),
        Entity::line(tip, b, layer),
        Entity::line(a, b, layer),
    ]
}

fn compose_linear(
    p1: Point2,
    p2: Point2,
    horizontal: bool,
    offset_mm: f64,
    tolerance: &ToleranceClass,
    style: &DimensionStyle,
) -> Vec<Entity> {
    let mut out = Vec::new();
    let h = style.text_height_mm;
    let gap = style.gap_mm;
    let overrun = style.extension_offset_mm;
    let arrow = style.arrow_length_mm;
    let sign = if offset_mm >= 0.0 { 1.0 } else { -1.0 };

    if horizontal {
        let y_line = if sign > 0.0 {
            p1.y.max(p2.y) + offset_mm
        } else {
            p1.y.min(p2.y) + offset_mm
        };
        let (lx, rx) = (p1.x.min(p2.x), p1.x.max(p2.x));
        for p in [p1, p2] {
            out.push(Entity::line(
                p,
                Point2::new(p.x, y_line + sign * overrun),
                LAYER_THIN,
            ));
        }
        out.push(Entity::line(Point2::new(lx, y_line), Point2::new(rx, y_line), LAYER_DIM));
        out.extend(arrowhead(Point2::new(lx, y_line), 0.0, arrow, LAYER_DIM));
        out.extend(arrowhead(Point2::new(rx, y_line), 180.0, arrow, LAYER_DIM));
        let nominal = (p2.x - p1.x).abs();
        let label = tolerance.format_dimension_text_with_style(nominal, style);
        let text_w = label.chars().count() as f64 * h * 0.72;
        let ty = if sign > 0.0 {
            y_line + gap
        } else {
            y_line - gap - h
        };
        out.push(Entity::text(
            Point2::new((lx + rx) * 0.5 - text_w * 0.5, ty),
            h,
            label,
            LAYER_DIM,
        ));
    } else {
        let x_line = if sign > 0.0 {
            p1.x.max(p2.x) + offset_mm
        } else {
            p1.x.min(p2.x) + offset_mm
        };
        let (by, ty) = (p1.y.min(p2.y), p1.y.max(p2.y));
        for p in [p1, p2] {
            out.push(Entity::line(
                p,
                Point2::new(x_line + sign * overrun, p.y),
                LAYER_THIN,
            ));
        }
        out.push(Entity::line(Point2::new(x_line, by), Point2::new(x_line, ty), LAYER_DIM));
        out.extend(arrowhead(Point2::new(x_line, by), 90.0, arrow, LAYER_DIM));
        out.extend(arrowhead(Point2::new(x_line, ty), -90.0, arrow, LAYER_DIM));
        let nominal = (p2.y - p1.y).abs();
        let label = tolerance.format_dimension_text_with_style(nominal, style);
        out.push(Entity::Text {
            position: Point2::new(x_line - gap - h, (by + ty) * 0.5),
            height: h,
            value: label,
            rotation_deg: 90.0,
            layer: LAYER_DIM.to_string(),
        });
    }
    out
}

fn compose_diameter(
    center: Point2,
    diameter: f64,
    angle_deg: f64,
    tolerance: &ToleranceClass,
    style: &DimensionStyle,
) -> Vec<Entity> {
    let mut out = Vec::new();
    let h = style.text_height_mm;
    let rim = arc_point(center, diameter * 0.5, angle_deg);
    let far = arc_point(center, diameter * 0.5 + style.base_offset(), angle_deg);
    let shelf_end = Point2::new(far.x + h * 3.0, far.y);
    out.push(Entity::line(center, rim, LAYER_THIN));
    out.push(Entity::line(rim, far, LAYER_DIM));
    out.push(Entity::line(far, shelf_end, LAYER_DIM));
    out.extend(arrowhead(rim, angle_deg, style.arrow_length_mm, LAYER_DIM));
    let label = format!(
        "\u{00D8}{}",
        tolerance.format_dimension_text_with_style(diameter, style)
    );
    out.push(Entity::text(
        Point2::new(far.x + style.gap_mm, far.y + style.gap_mm),
        h,
        label,
        LAYER_DIM,
    ));
    out
}

fn compose_gdt(
    frame: &GdtFrame,
    position: Point2,
    leader_anchor: Option<Point2>,
    style: &DimensionStyle,
) -> Vec<Entity> {
    let mut out = Vec::new();
    let h = style.text_height_mm;
    let gap = style.gap_mm;
    let box_h = h + 2.0 * gap;
    let inner = frame
        .format_gdt_frame()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_string();
    let mut x = position.x;
    for cell in inner.split('|') {
        let w = (cell.chars().count() as f64 * h * 0.72 + 2.0 * gap).max(box_h);
        out.push(Entity::line(
            Point2::new(x, position.y),
            Point2::new(x + w, position.y),
            LAYER_THIN,
        ));
        out.push(Entity::line(
            Point2::new(x, position.y + box_h),
            Point2::new(x + w, position.y + box_h),
            LAYER_THIN,
        ));
        out.push(Entity::line(
            Point2::new(x, position.y),
            Point2::new(x, position.y + box_h),
            LAYER_THIN,
        ));
        out.push(Entity::text(
            Point2::new(x + gap, position.y + gap),
            h,
            cell.to_string(),
            LAYER_DIM,
        ));
        x += w;
    }
    out.push(Entity::line(
        Point2::new(x, position.y),
        Point2::new(x, position.y + box_h),
        LAYER_THIN,
    ));
    if let Some(anchor) = leader_anchor {
        let elbow = Point2::new(position.x, position.y + box_h * 0.5);
        out.push(Entity::line(anchor, elbow, LAYER_THIN));
        let angle = (elbow.y - anchor.y).atan2(elbow.x - anchor.x).to_degrees();
        out.extend(arrowhead(anchor, angle, style.arrow_length_mm, LAYER_DIM));
    }
    out
}
