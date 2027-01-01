use crate::frame::composed_sheet_entities;
use crate::model::{arc_point, trim_float, CadDrawing, Entity, LineStyle, Point2};
use std::collections::BTreeSet;

/// Options controlling SVG sheet rendering.
#[derive(Debug, Clone, Default)]
pub struct SvgRenderOptions {
    /// Draw outer sheet border and inner frame (`false` renders pure geometry view).
    pub include_frame: bool,
    /// Restrict output to these layer names (`None` = all layers).
    pub layer_allowlist: Option<BTreeSet<String>>,
    /// Render light background grid lines for hand sketch comparison.
    pub show_grid: bool,
    /// Render CAD geometry in dark ink on white paper (`false` = dark engineering blueprint theme).
    pub light_theme: bool,
}

impl SvgRenderOptions {
    /// Default light paper style with frame and title block.
    pub fn light_paper() -> Self {
        Self {
            include_frame: true,
            layer_allowlist: None,
            show_grid: false,
            light_theme: true,
        }
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn fmt(v: f64) -> String {
    format!("{v:.3}").trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Render an SVG polyline approximation of a circular arc (counter-clockwise in CAD Y-up).
fn polyline_for_arc(center: Point2, radius: f64, start_deg: f64, end_deg: f64) -> Vec<Point2> {
    let mut sweep = end_deg - start_deg;
    while sweep <= 0.0 {
        sweep += 360.0;
    }
    let steps = ((sweep / 4.0).ceil() as usize).clamp(8, 120);
    (0..=steps)
        .map(|i| arc_point(center, radius, start_deg + sweep * i as f64 / steps as f64))
        .collect()
}

/// Render `drawing` onto a standalone SVG document sized to its paper in mm.
pub fn render_svg(drawing: &CadDrawing, options: &SvgRenderOptions) -> String {
    let (pw, ph) = drawing.paper.dimensions_mm();
    let entities = composed_sheet_entities(drawing, options.include_frame);
    let (bg, paper_fill, default_stroke) = if options.light_theme {
        ("#e2e8f0", "#ffffff", "#0f172a")
    } else {
        ("#0f172a", "#111827", "#e5e7eb")
    };

    let mut out = String::new();
    out.push_str(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {pw} {ph}" width="{pw}mm" height="{ph}mm" style="background:{bg}" data-paper-width="{pw}" data-paper-height="{ph}">
<rect x="0" y="0" width="{pw}" height="{ph}" fill="{paper_fill}"/>
"#
    ));
    if options.show_grid {
        out.push_str("<g stroke=\"#94a3b8\" stroke-opacity=\"0.25\" stroke-width=\"0.2\">");
        let mut x = 10.0;
        while x < pw {
            out.push_str(&format!("<line x1=\"{x}\" y1=\"0\" x2=\"{x}\" y2=\"{ph}\"/>"));
            x += 10.0;
        }
        let mut y = 10.0;
        while y < ph {
            out.push_str(&format!("<line x1=\"0\" y1=\"{y}\" x2=\"{pw}\" y2=\"{y}\"/>"));
            y += 10.0;
        }
        out.push_str("</g>");
    }

    for e in &entities {
        let lname = e.layer();
        if let Some(allow) = &options.layer_allowlist {
            if !allow.contains(lname) {
                continue;
            }
        }
        let layer = drawing.layer(lname);
        if let Some(l) = layer {
            if !l.visible {
                continue;
            }
        }
        let stroke = match layer {
            Some(l) if l.preview_color == "#e5e7eb" => default_stroke.to_string(),
            Some(l) if options.light_theme => match l.preview_color.as_str() {
                // 深底亮色在白纸底上对比度不足，映射为高对比工程墨色。
                "#fbbf24" => "#92400e".to_string(),
                "#34d399" => "#047857".to_string(),
                "#22d3ee" => "#0369a1".to_string(),
                "#9ca3af" => "#475569".to_string(),
                other => other.to_string(),
            },
            Some(l) => l.preview_color.clone(),
            None => default_stroke.to_string(),
        };
        let width = layer
            .map(|l| l.lineweight_mm.max(0.25))
            .unwrap_or(0.35)
            .min(0.6);
        let dash = match layer.map(|l| l.line_style) {
            Some(LineStyle::Dashed) => " stroke-dasharray=\"4 2\"",
            Some(LineStyle::Center) => " stroke-dasharray=\"12 2 2 2\"",
            _ => "",
        };
        let attrs = format!("stroke=\"{stroke}\" stroke-width=\"{width}\" fill=\"none\" stroke-linecap=\"round\"{dash}");
        let sy = |p: Point2| Point2::new(p.x, ph - p.y);
        match e {
            Entity::Line { start, end, .. } => {
                let a = sy(*start);
                let b = sy(*end);
                out.push_str(&format!(
                    "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" {attrs}/>\n",
                    fmt(a.x),
                    fmt(a.y),
                    fmt(b.x),
                    fmt(b.y)
                ));
            }
            Entity::Circle { center, radius, .. } => {
                let c = sy(*center);
                out.push_str(&format!(
                    "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" {attrs}/>\n",
                    fmt(c.x),
                    fmt(c.y),
                    fmt(*radius)
                ));
            }
            Entity::Arc {
                center,
                radius,
                start_angle_deg,
                end_angle_deg,
                ..
            } => {
                let pts = polyline_for_arc(*center, *radius, *start_angle_deg, *end_angle_deg);
                let d = pts
                    .iter()
                    .map(|p| {
                        let s = sy(*p);
                        format!("{},{}", fmt(s.x), fmt(s.y))
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                out.push_str(&format!("<polyline points=\"{d}\" {attrs}/>\n"));
            }
            Entity::Polyline { points, closed, .. } => {
                let tag = if *closed { "polygon" } else { "polyline" };
                let d = points
                    .iter()
                    .map(|p| {
                        let s = sy(*p);
                        format!("{},{}", fmt(s.x), fmt(s.y))
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                out.push_str(&format!("<{tag} points=\"{d}\" {attrs}/>\n"));
            }
            Entity::Text {
                position,
                height,
                value,
                rotation_deg,
                ..
            } => {
                let s = sy(*position);
                let mut transform = String::new();
                if rotation_deg.abs() > 1e-6 {
                    transform = format!(" transform=\"rotate({} {} {})\"", trim_float(-*rotation_deg), fmt(s.x), fmt(s.y));
                }
                out.push_str(&format!(
                    "<text x=\"{}\" y=\"{}\" font-family=\"SimSun, Microsoft YaHei, sans-serif\" font-size=\"{}\" fill=\"{stroke}\"{transform}>{value}</text>\n",
                    fmt(s.x),
                    fmt(s.y),
                    fmt(*height),
                    value = xml_escape(value)
                ));
            }
        }
    }

    // Legend / provenance footer inside outer margin for traceability (only with frame on).
    if options.include_frame {
        out.push_str(&format!(
            "<text x=\"28\" y=\"{}\" font-family=\"sans-serif\" font-size=\"3\" fill=\"#64748b\">AAD · AI Auto Drafting | 图号 {} | 源: {} | Provider: {}</text>\n",
            fmt(ph - 2.0),
            xml_escape(&drawing.title_block.drawing_no),
            xml_escape(&drawing.provenance.source_filename),
            xml_escape(&drawing.provenance.provider)
        ));
    }
    out.push_str("</svg>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{PaperSize, Point2, SourceKind, TitleBlock, LAYER_OUTLINE};

    #[test]
    fn svg_escapes_xml_and_flips_y_axis() {
        let mut d = CadDrawing::new(TitleBlock::default(), SourceKind::HandSketch, PaperSize::A4, "test");
        d.entities.push(Entity::line(Point2::new(10.0, 0.0), Point2::new(30.0, 20.0), LAYER_OUTLINE));
        d.entities.push(Entity::text(Point2::new(12.0, 10.0), 3.0, "孔 <A&B>", "DIM"));
        let s = render_svg(&d, &SvgRenderOptions::light_paper());
        assert!(s.contains("孔 &lt;A&amp;B&gt;"));
        assert!(s.contains("viewBox=\"0 0 297 210\""));
        // y=0 should map near bottom of sheet (sy = 210 - y_paper), never negative.
        assert!(!s.contains("y1=\"-"));
    }
}
