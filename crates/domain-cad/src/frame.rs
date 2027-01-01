use crate::model::{
    arc_point, trim_float, BoundingBox, CadDrawing, Dimension, Entity, PaperSize, Point2,
    LAYER_FRAME, LAYER_TITLE,
};

/// Uniform placement transform mapping model-space entities onto a GB/T sheet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SheetPlacement {
    /// Effective paper scale factor (drawing scale × fit-to-frame ratio).
    pub scale: f64,
    /// X translation in paper mm.
    pub dx: f64,
    /// Y translation in paper mm.
    pub dy: f64,
}

impl SheetPlacement {
    /// Map a model-space point to paper coordinates.
    pub fn map_point(self, p: Point2) -> Point2 {
        Point2::new(p.x * self.scale + self.dx, p.y * self.scale + self.dy)
    }

    /// Map a model-space entity to paper coordinates.
    pub fn map_entity(self, e: &Entity) -> Entity {
        e.scaled_translated(self.scale, self.dx, self.dy)
    }
}

/// Calculate placement transform so geometry sits centered in the usable drawing region.
pub fn compute_placement(drawing: &CadDrawing) -> SheetPlacement {
    let (pw, ph) = drawing.paper.dimensions_mm();
    let (a, c) = drawing.paper.margins_mm();
    let inner_x0 = a;
    let inner_x1 = pw - c;
    let inner_y0 = c;
    let inner_y1 = ph - c;
    // Reserve right-bottom region for title block + BOM.
    let usable_w = ((inner_x1 - inner_x0) - 175.0).max(60.0);
    let usable_h = (inner_y1 - inner_y0).max(50.0);
    let cx = inner_x0 + usable_w * 0.5 + 8.0;
    let cy = inner_y0 + (inner_y1 - inner_y0) * 0.52;

    let base_scale = if drawing.scale_factor.is_finite() && drawing.scale_factor > 0.0 {
        drawing.scale_factor
    } else {
        1.0
    };

    if let Some(b) = drawing.geometry_bounds() {
        let raw_w = (b.width() * base_scale).max(1.0);
        let raw_h = (b.height() * base_scale).max(1.0);
        let fit = (usable_w / raw_w).min(usable_h / raw_h).min(1.0);
        let s = base_scale * fit;
        let center = b.center();
        SheetPlacement {
            scale: s,
            dx: cx - center.x * s,
            dy: cy - center.y * s,
        }
    } else {
        let _ = ph;
        SheetPlacement {
            scale: base_scale,
            dx: cx,
            dy: cy,
        }
    }
}

fn rect_lines(x0: f64, y0: f64, x1: f64, y1: f64, layer: &str) -> Vec<Entity> {
    vec![
        Entity::line(Point2::new(x0, y0), Point2::new(x1, y0), layer),
        Entity::line(Point2::new(x1, y0), Point2::new(x1, y1), layer),
        Entity::line(Point2::new(x1, y1), Point2::new(x0, y1), layer),
        Entity::line(Point2::new(x0, y1), Point2::new(x0, y0), layer),
    ]
}

/// Build GB/T 14689 outer frame, inner border, GB/T 10609.1 style title block and BOM table.
pub fn build_frame_and_title(drawing: &CadDrawing) -> Vec<Entity> {
    let (pw, ph) = drawing.paper.dimensions_mm();
    let (a, c) = drawing.paper.margins_mm();
    let (x0, y0, x1, y1) = (a, c, pw - c, ph - c);
    let mut out = Vec::new();
    out.extend(rect_lines(0.5, 0.5, pw - 0.5, ph - 0.5, LAYER_FRAME));
    out.extend(rect_lines(x0, y0, x1, y1, LAYER_FRAME));

    // Title block: 180 × 56 mm anchored at bottom-right of the inner frame.
    let tb_w = 180.0;
    let tb_h = 56.0;
    let tx0 = x1 - tb_w;
    let ty0 = y0;
    let tx1 = tx0 + tb_w;
    let ty1 = ty0 + tb_h;
    out.extend(rect_lines(tx0, ty0, tx1, ty1, LAYER_TITLE));

    // Horizontal grid lines (8 rows of 7 mm).
    for r in 1..8 {
        let y = ty0 + r as f64 * 7.0;
        out.push(Entity::line(Point2::new(tx0, y), Point2::new(tx1, y), LAYER_TITLE));
    }
    // Column dividers tuned to GB/T 10609.1 cell rhythm.
    for (frac, r_start, r_end) in [
        (0.16, 0, 4),
        (0.32, 0, 8),
        (0.58, 0, 4),
        (0.80, 0, 8),
    ] {
        let x = tx0 + tb_w * frac;
        out.push(Entity::line(
            Point2::new(x, ty0 + r_start as f64 * 7.0),
            Point2::new(x, ty0 + r_end as f64 * 7.0),
            LAYER_TITLE,
        ));
    }

    let tb = &drawing.title_block;
    let labels: Vec<(f64, f64, String, f64)> = vec![
        (tx0 + 2.0, ty1 - 5.2, "标记  处数  分区  更改文件号  签名  年月日".to_string(), 2.2),
        (tx0 + 2.0, ty1 - 12.2, format!("设计  {}", tb.designer), 2.6),
        (tx0 + 2.0, ty1 - 19.2, format!("校核  {}", tb.checker), 2.6),
        (tx0 + 2.0, ty1 - 26.2, format!("审核  {}", tb.approver), 2.6),
        (tx0 + 2.0, ty1 - 33.2, format!("工艺  {}   批准", tb.company), 2.4),
        (tx0 + tb_w * 0.34, ty1 - 5.2, "阶段标记  S  C  Z".to_string(), 2.4),
        (tx0 + tb_w * 0.34, ty1 - 12.2, format!("重量  {}", tb.mass_kg.map(trim_float).unwrap_or_else(|| "-".into())), 2.4),
        (tx0 + tb_w * 0.34, ty1 - 19.2, format!("比例  {}", drawing.scale_label()), 2.6),
        (tx0 + tb_w * 0.34, ty1 - 26.2, format!("图号  {}", tb.drawing_no), 3.0),
        (tx0 + tb_w * 0.34, ty1 - 33.2, format!("材料标记  {}", tb.material), 2.5),
        (tx0 + tb_w * 0.61, ty1 - 12.2, tb.title.clone(), 4.0),
        (tx0 + tb_w * 0.82, ty1 - 12.2, format!("第 {} 张 共 {} 张", tb.sheet_no, tb.sheets_total), 2.3),
        (tx0 + tb_w * 0.82, ty1 - 19.2, format!("幅面 {}  {}×{}", paper_name(drawing.paper), drawing.paper.dimensions_mm().0 as i64, drawing.paper.dimensions_mm().1 as i64), 2.2),
    ];
    for (x, y, text, h) in labels {
        if !text.trim().is_empty() {
            out.push(Entity::text(Point2::new(x, y), h, text, LAYER_TITLE));
        }
    }

    // BOM 明细栏 above title block, width 180 mm.
    if !drawing.bom.is_empty() || true {
        let col_widths = [12.0, 46.0, 48.0, 12.0, 34.0, 28.0];
        let row_h = 7.0;
        let header_labels = ["序号", "代号", "名称", "数量", "材料", "备注"];
        let n_rows = drawing.bom.len().min(6) + 1; // up to 6 items shown on-sheet; full list in PLM JSON
        let b_top = ty1 + row_h * n_rows as f64;
        out.extend(rect_lines(tx0, ty1, tx1, b_top, LAYER_TITLE));
        for r in 1..n_rows {
            let y = ty1 + r as f64 * row_h;
            out.push(Entity::line(Point2::new(tx0, y), Point2::new(tx1, y), LAYER_TITLE));
        }
        let mut cx_acc = tx0;
        for w in col_widths {
            cx_acc += w;
            out.push(Entity::line(Point2::new(cx_acc, ty1), Point2::new(cx_acc, b_top), LAYER_TITLE));
        }
        // Header at bottom of 明细栏 per GB convention (bottom-up fill).
        let mut x_cursor = tx0;
        for (i, w) in col_widths.iter().enumerate() {
            out.push(Entity::text(
                Point2::new(x_cursor + 1.2, ty1 + 2.0),
                2.4,
                header_labels[i],
                LAYER_TITLE,
            ));
            x_cursor += w;
        }
        for (idx, item) in drawing.bom.iter().take(6).enumerate() {
            let row_y = ty1 + (idx + 1) as f64 * row_h + 2.0;
            let cells = [
                item.item_no.to_string(),
                item.code.clone(),
                item.name.clone(),
                item.quantity.to_string(),
                item.material.clone(),
                item.remark.clone(),
            ];
            let mut xc = tx0;
            for (i, w) in col_widths.iter().enumerate() {
                let cell_text: String = cells[i].chars().take(14).collect();
                out.push(Entity::text(Point2::new(xc + 1.0, row_y), 2.2, cell_text, LAYER_TITLE));
                xc += w;
            }
        }
    }
    out
}

fn paper_name(p: PaperSize) -> &'static str {
    match p {
        PaperSize::A0 => "A0",
        PaperSize::A1 => "A1",
        PaperSize::A2 => "A2",
        PaperSize::A3 => "A3",
        PaperSize::A4 => "A4",
    }
}

/// Draw an arrowhead chevron at `tip` pointing along `direction_deg`.
fn arrowhead(tip: Point2, direction_deg: f64, size: f64, layer: &str) -> Vec<Entity> {
    let back1 = arc_point(tip, size, direction_deg + 22.0);
    let back2 = arc_point(tip, size, direction_deg - 22.0);
    vec![
        Entity::line(tip, back1, layer),
        Entity::line(tip, back2, layer),
        Entity::line(back1, back2, layer),
    ]
}

/// Render a linear dimension between paper-space points with extension lines and label.
pub fn linear_dimension_entities(
    a: Point2,
    b: Point2,
    horizontal: bool,
    offset_mm: f64,
    label: &str,
    layer: &str,
) -> Vec<Entity> {
    let mut out = Vec::new();
    let ext = if offset_mm >= 0.0 { 2.0 } else { -2.0 };
    if horizontal {
        let y_line = if offset_mm >= 0.0 {
            a.y.max(b.y) + offset_mm
        } else {
            a.y.min(b.y) + offset_mm
        };
        let (lx, rx) = (a.x.min(b.x), a.x.max(b.x));
        out.push(Entity::line(Point2::new(a.x, a.y), Point2::new(a.x, y_line + ext), layer));
        out.push(Entity::line(Point2::new(b.x, b.y), Point2::new(b.x, y_line + ext), layer));
        out.push(Entity::line(Point2::new(lx, y_line), Point2::new(rx, y_line), layer));
        out.extend(arrowhead(Point2::new(lx, y_line), 0.0, 3.0, layer));
        out.extend(arrowhead(Point2::new(rx, y_line), 180.0, 3.0, layer));
        let tx = (lx + rx) * 0.5 - (label.chars().count() as f64 * 1.3);
        let ty = if offset_mm >= 0.0 { y_line + 1.5 } else { y_line - 4.5 };
        out.push(Entity::text(Point2::new(tx.max(1.0), ty), 3.0, label, layer));
    } else {
        let x_line = if offset_mm >= 0.0 {
            a.x.max(b.x) + offset_mm
        } else {
            a.x.min(b.x) + offset_mm
        };
        let (ty0, ty1) = (a.y.min(b.y), a.y.max(b.y));
        out.push(Entity::line(Point2::new(a.x, a.y), Point2::new(x_line + ext, a.y), layer));
        out.push(Entity::line(Point2::new(b.x, b.y), Point2::new(x_line + ext, b.y), layer));
        out.push(Entity::line(Point2::new(x_line, ty0), Point2::new(x_line, ty1), layer));
        out.extend(arrowhead(Point2::new(x_line, ty0), 90.0, 3.0, layer));
        out.extend(arrowhead(Point2::new(x_line, ty1), -90.0, 3.0, layer));
        out.push(Entity::Text {
            position: Point2::new(x_line - 4.2, (ty0 + ty1) * 0.5),
            height: 3.0,
            value: label.to_string(),
            rotation_deg: 90.0,
            layer: layer.to_string(),
        });
    }
    out
}

/// Render a dimension onto paper coordinates given the model→paper placement scale.
pub fn dimension_entities_on_sheet(d: &Dimension, placement: SheetPlacement) -> Vec<Entity> {
    match d {
        Dimension::Linear {
            p1,
            p2,
            offset_mm,
            horizontal,
            text,
            tolerance,
            layer,
        } => {
            let a = placement.map_point(*p1);
            let b = placement.map_point(*p2);
            let nominal = if *horizontal {
                (p2.x - p1.x).abs()
            } else {
                (p2.y - p1.y).abs()
            };
            let label = text.clone().unwrap_or_else(|| {
                tolerance
                    .as_ref()
                    .map(|t| t.label(nominal))
                    .unwrap_or_else(|| trim_float(nominal))
            });
            linear_dimension_entities(a, b, *horizontal, *offset_mm * placement.scale.signum(), &label, layer)
        }
        Dimension::Diameter {
            center,
            diameter,
            angle_deg,
            text,
            tolerance,
            layer,
        } => {
            let c = placement.map_point(*center);
            let r_paper = diameter * 0.5 * placement.scale;
            let label = text.clone().unwrap_or_else(|| match tolerance {
                Some(t) => {
                    let nominal = trim_float(*diameter);
                    let body = t.label(*diameter);
                    format!("\u{00D8}{}", body.replacen(&nominal, "", 1))
                }
                None => format!("\u{00D8}{}", trim_float(*diameter)),
            });
            radial_leader(c, r_paper, *angle_deg, &label, layer, true)
        }
        Dimension::Radius {
            center,
            radius,
            angle_deg,
            text,
            layer,
        } => {
            let c = placement.map_point(*center);
            let r_paper = radius * placement.scale;
            let label = text
                .clone()
                .unwrap_or_else(|| format!("R{}", trim_float(*radius)));
            radial_leader(c, r_paper, *angle_deg, &label, layer, false)
        }
    }
}

fn radial_leader(center: Point2, radius_paper: f64, angle_deg: f64, label: &str, layer: &str, _is_diameter: bool) -> Vec<Entity> {
    let mut out = Vec::new();
    let rim = arc_point(center, radius_paper, angle_deg);
    let far = arc_point(center, radius_paper + 10.0, angle_deg);
    out.push(Entity::line(center, rim, layer));
    out.push(Entity::line(rim, far, layer));
    let horiz_end = Point2::new(far.x + 8.0, far.y);
    out.push(Entity::line(far, horiz_end, layer));
    out.extend(arrowhead(rim, angle_deg + 180.0, 3.0, layer));
    out.push(Entity::text(Point2::new(far.x + 1.0, far.y + 1.5), 3.0, label, layer));
    out
}

/// Compose complete sheet entities: placed model geometry + dimensions + optional GB frame/title/BOM.
pub fn composed_sheet_entities(drawing: &CadDrawing, include_frame: bool) -> Vec<Entity> {
    let placement = compute_placement(drawing);
    let mut out: Vec<Entity> = drawing.entities.iter().map(|e| placement.map_entity(e)).collect();
    for d in &drawing.dimensions {
        out.extend(dimension_entities_on_sheet(d, placement));
    }
    if include_frame {
        out.extend(build_frame_and_title(drawing));
    }
    out
}

/// Inner drawing rectangle on paper `(x0, y0, x1, y1)` (used for paper-fit quality checks).
pub fn inner_frame_rect(paper: PaperSize) -> (f64, f64, f64, f64) {
    let (pw, ph) = paper.dimensions_mm();
    let (a, c) = paper.margins_mm();
    (a, c, pw - c, ph - c)
}

/// Full paper bounding box.
pub fn paper_bounds(paper: PaperSize) -> BoundingBox {
    let (pw, ph) = paper.dimensions_mm();
    BoundingBox {
        min_x: 0.0,
        min_y: 0.0,
        max_x: pw,
        max_y: ph,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{SourceKind, TitleBlock};

    #[test]
    fn placement_and_sheet_composition_keep_entities_inside_frame() {
        let mut d = CadDrawing::new(TitleBlock::default(), SourceKind::ParametricTemplate, PaperSize::A3, "test");
        d.entities = vec![
            Entity::line(Point2::new(0.0, 0.0), Point2::new(100.0, 0.0), "OUTLINE"),
            Entity::line(Point2::new(100.0, 0.0), Point2::new(100.0, 60.0), "OUTLINE"),
            Entity::line(Point2::new(100.0, 60.0), Point2::new(0.0, 60.0), "OUTLINE"),
            Entity::line(Point2::new(0.0, 60.0), Point2::new(0.0, 0.0), "OUTLINE"),
            Entity::circle(Point2::new(50.0, 30.0), 15.0, "OUTLINE"),
        ];
        d.dimensions.push(Dimension::Linear {
            p1: Point2::new(0.0, 0.0),
            p2: Point2::new(100.0, 0.0),
            offset_mm: -14.0,
            horizontal: true,
            text: None,
            tolerance: None,
            layer: "DIM".to_string(),
        });
        let all = composed_sheet_entities(&d, true);
        assert!(all.len() > 20);
        let model_lines: Vec<_> = all.iter().filter(|e| matches!(e.layer(), "OUTLINE" | "DIM")).collect();
        assert!(!model_lines.is_empty());
        for e in model_lines {
            let b = e.bounds().unwrap();
            assert!(b.min_x >= 0.0 && b.max_x <= 420.0, "entity out of paper: {b:?}");
            assert!(b.min_y >= -5.0 && b.max_y <= 297.0, "entity out of paper: {b:?}");
        }
    }
}
