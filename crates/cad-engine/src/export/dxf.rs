use crate::ingest::dxf_escape_text;
use domain_cad::{composed_sheet_entities, CadDrawing, Entity, LineStyle};

fn f(v: f64) -> String {
    format!("{v:.4}").trim_end_matches('0').trim_end_matches('.').to_string()
}

fn tag(out: &mut String, code: i32, value: &str) {
    out.push_str(&format!("{code}\n{value}\n"));
}

/// Serialize a `CadDrawing` into AutoCAD R2000 (AC1015) ASCII DXF in millimetres.
///
/// Non-ASCII text (e.g. Chinese title block, `±`, `Ø`) is encoded with standard DXF `\U+XXXX` /
/// `%%p` / `%%c` control sequences inside an ASCII stream so it renders identically in CAXA
/// 电子图板, AutoCAD and ZWCAD without codepage corruption.
pub fn to_dxf(drawing: &CadDrawing) -> String {
    let (pw, ph) = drawing.paper.dimensions_mm();
    let entities = composed_sheet_entities(drawing, true);
    let mut out = String::with_capacity(entities.len() * 140 + 8192);

    // HEADER
    tag(&mut out, 0, "SECTION");
    tag(&mut out, 2, "HEADER");
    tag(&mut out, 9, "$ACADVER");
    tag(&mut out, 1, "AC1015");
    tag(&mut out, 9, "$DWGCODEPAGE");
    tag(&mut out, 3, "ANSI_1252");
    tag(&mut out, 9, "$INSUNITS");
    tag(&mut out, 70, "4");
    tag(&mut out, 9, "$MEASUREMENT");
    tag(&mut out, 70, "1");
    tag(&mut out, 9, "$LTSCALE");
    tag(&mut out, 40, "8.0");
    tag(&mut out, 9, "$EXTMIN");
    tag(&mut out, 10, "0.0");
    tag(&mut out, 20, "0.0");
    tag(&mut out, 30, "0.0");
    tag(&mut out, 9, "$EXTMAX");
    tag(&mut out, 10, &f(pw));
    tag(&mut out, 20, &f(ph));
    tag(&mut out, 30, "0.0");
    tag(&mut out, 0, "ENDSEC");

    // TABLES: LTYPE + LAYER + STYLE
    tag(&mut out, 0, "SECTION");
    tag(&mut out, 2, "TABLES");

    // LTYPE table
    tag(&mut out, 0, "TABLE");
    tag(&mut out, 2, "LTYPE");
    tag(&mut out, 100, "AcDbSymbolTable");
    tag(&mut out, 70, "3");
    emit_ltype(&mut out, "CONTINUOUS", "Solid line", &[], 0.0);
    emit_ltype(&mut out, "DASHED", "Dashed __ __ __", &[6.0, -3.0], 9.0);
    emit_ltype(&mut out, "CENTER", "Center ____ _ ____", &[12.0, -3.0, 1.5, -3.0], 19.5);
    tag(&mut out, 0, "ENDTAB");

    // LAYER table
    tag(&mut out, 0, "TABLE");
    tag(&mut out, 2, "LAYER");
    tag(&mut out, 100, "AcDbSymbolTable");
    tag(&mut out, 70, &drawing.layers.len().to_string());
    for layer in &drawing.layers {
        tag(&mut out, 0, "LAYER");
        tag(&mut out, 100, "AcDbSymbolTableRecord");
        tag(&mut out, 100, "AcDbLayerTableRecord");
        tag(&mut out, 2, &layer.name);
        tag(&mut out, 70, "0");
        tag(&mut out, 62, &layer.aci_color.to_string());
        let lt = match layer.line_style {
            LineStyle::Continuous => "CONTINUOUS",
            LineStyle::Dashed => "DASHED",
            LineStyle::Center => "CENTER",
        };
        tag(&mut out, 6, lt);
        tag(&mut out, 370, &((layer.lineweight_mm * 100.0).round() as i32).to_string());
    }
    tag(&mut out, 0, "ENDTAB");

    // STYLE table (STANDARD + CJK SimSun for engineering Chinese glyphs)
    tag(&mut out, 0, "TABLE");
    tag(&mut out, 2, "STYLE");
    tag(&mut out, 100, "AcDbSymbolTable");
    tag(&mut out, 70, "2");
    emit_style(&mut out, "STANDARD", "txt.shx");
    emit_style(&mut out, "CJK", "simsun.ttc");
    tag(&mut out, 0, "ENDTAB");

    tag(&mut out, 0, "ENDSEC");

    // ENTITIES
    tag(&mut out, 0, "SECTION");
    tag(&mut out, 2, "ENTITIES");
    for e in &entities {
        emit_entity(&mut out, e);
    }
    tag(&mut out, 0, "ENDSEC");
    tag(&mut out, 0, "EOF");
    out
}

fn emit_ltype(out: &mut String, name: &str, desc: &str, pattern: &[f64], total: f64) {
    tag(out, 0, "LTYPE");
    tag(out, 100, "AcDbSymbolTableRecord");
    tag(out, 100, "AcDbLinetypeTableRecord");
    tag(out, 2, name);
    tag(out, 70, "0");
    tag(out, 3, desc);
    tag(out, 72, "65");
    tag(out, 73, &pattern.len().to_string());
    tag(out, 40, &f(total));
    for d in pattern {
        tag(out, 49, &f(*d));
    }
}

fn emit_style(out: &mut String, name: &str, font_file: &str) {
    tag(out, 0, "STYLE");
    tag(out, 100, "AcDbSymbolTableRecord");
    tag(out, 100, "AcDbTextStyleTableRecord");
    tag(out, 2, name);
    tag(out, 70, "0");
    tag(out, 40, "0.0");
    tag(out, 41, "0.85");
    tag(out, 50, "0.0");
    tag(out, 71, "0");
    tag(out, 42, "2.5");
    tag(out, 3, font_file);
    tag(out, 4, "");
}

fn emit_entity(out: &mut String, e: &Entity) {
    match e {
        Entity::Line { start, end, layer } => {
            tag(out, 0, "LINE");
            tag(out, 100, "AcDbEntity");
            tag(out, 8, layer);
            tag(out, 100, "AcDbLine");
            tag(out, 10, &f(start.x));
            tag(out, 20, &f(start.y));
            tag(out, 30, "0.0");
            tag(out, 11, &f(end.x));
            tag(out, 21, &f(end.y));
            tag(out, 31, "0.0");
        }
        Entity::Circle {
            center,
            radius,
            layer,
        } => {
            tag(out, 0, "CIRCLE");
            tag(out, 100, "AcDbEntity");
            tag(out, 8, layer);
            tag(out, 100, "AcDbCircle");
            tag(out, 10, &f(center.x));
            tag(out, 20, &f(center.y));
            tag(out, 30, "0.0");
            tag(out, 40, &f(*radius));
        }
        Entity::Arc {
            center,
            radius,
            start_angle_deg,
            end_angle_deg,
            layer,
        } => {
            tag(out, 0, "ARC");
            tag(out, 100, "AcDbEntity");
            tag(out, 8, layer);
            tag(out, 100, "AcDbCircle");
            tag(out, 10, &f(center.x));
            tag(out, 20, &f(center.y));
            tag(out, 30, "0.0");
            tag(out, 40, &f(*radius));
            tag(out, 100, "AcDbArc");
            tag(out, 50, &f(*start_angle_deg));
            tag(out, 51, &f(*end_angle_deg));
        }
        Entity::Polyline {
            points,
            closed,
            layer,
        } => {
            tag(out, 0, "LWPOLYLINE");
            tag(out, 100, "AcDbEntity");
            tag(out, 8, layer);
            tag(out, 100, "AcDbPolyline");
            tag(out, 90, &points.len().to_string());
            tag(out, 70, if *closed { "1" } else { "0" });
            tag(out, 43, "0.0");
            for p in points {
                tag(out, 10, &f(p.x));
                tag(out, 20, &f(p.y));
            }
        }
        Entity::Text {
            position,
            height,
            value,
            rotation_deg,
            layer,
        } => {
            tag(out, 0, "TEXT");
            tag(out, 100, "AcDbEntity");
            tag(out, 8, layer);
            tag(out, 100, "AcDbText");
            tag(out, 10, &f(position.x));
            tag(out, 20, &f(position.y));
            tag(out, 30, "0.0");
            tag(out, 40, &f(*height));
            tag(out, 1, &dxf_escape_text(value));
            tag(out, 50, &f(*rotation_deg));
            if value.is_ascii() {
                tag(out, 7, "STANDARD");
            } else {
                tag(out, 7, "CJK");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain_cad::{PaperSize, Point2, SourceKind, TitleBlock};

    #[test]
    fn dxf_roundtrips_through_parser_with_unicode_escapes() {
        let mut d = CadDrawing::new(TitleBlock::default(), SourceKind::HandSketch, PaperSize::A3, "test");
        d.entities.push(Entity::line(Point2::new(10.0, 10.0), Point2::new(110.0, 10.0), "OUTLINE"));
        d.entities.push(Entity::circle(Point2::new(60.0, 40.0), 15.0, "OUTLINE"));
        d.entities.push(Entity::text(Point2::new(20.0, 60.0), 3.5, "内孔Ø30±0.05", "DIM"));
        let dxf = to_dxf(&d);
        assert!(dxf.contains("AC1015") && dxf.contains("\\U+5B54"));
        let (parsed, _) = crate::ingest::parse_dxf(&dxf);
        // Model geometry at least appears among parsed entities (composed sheet also adds frame lines).
        let has_model_circle = parsed.iter().any(|e| matches!(e, Entity::Circle { radius, .. } if (*radius - 15.0).abs() < 1e-6));
        assert!(has_model_circle, "composed circle should survive DXF round-trip");
        assert!(dxf.ends_with("0\nEOF\n"));
    }
}
