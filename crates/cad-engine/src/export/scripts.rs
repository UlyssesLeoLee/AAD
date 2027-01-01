use domain_cad::{arc_point, composed_sheet_entities, trim_float, CadDrawing, Entity};

fn lsp_str(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_ascii() => out.push(c),
            c if (c as u32) <= 0xFFFF => out.push_str(&format!("\\U+{:04X}", c as u32)),
            _ => out.push('?'),
        }
    }
    out
}

/// Generate an AutoLISP script using `(entmake ...)` — independent of UI language locale and command aliases.
pub fn to_autocad_lisp(drawing: &CadDrawing) -> String {
    let entities = composed_sheet_entities(drawing, true);
    let mut out = String::new();
    out.push_str(&format!(
        ";;; AAD 自动生成 AutoLISP — 图号 {}\n;;; 用法: AutoCAD 中 APPLOAD 加载本文件，然后命令行输入 AAD_IMPORT 回车。\n",
        drawing.title_block.drawing_no
    ));
    out.push_str("(defun c:AAD_IMPORT (/ )\n  (setvar \"CMDECHO\" 0)\n");
    // Create missing layers with deterministic ACI colors via entmake.
    for layer in &drawing.layers {
        out.push_str(&format!(
            "  (entmake (list '(0 . \"LAYER\") '(100 . \"AcDbSymbolTableRecord\") '(100 . \"AcDbLayerTableRecord\") (cons 2 \"{}\") (cons 70 0) (cons 62 {})))\n",
            layer.name, layer.aci_color
        ));
    }

    let mut count = 0usize;
    for e in &entities {
        match e {
            Entity::Line { start, end, layer } => {
                out.push_str(&format!(
                    "  (entmake (list '(0 . \"LINE\") (cons 8 \"{layer}\") (list 10 {} {} 0.0) (list 11 {} {} 0.0)))\n",
                    trim_float(start.x), trim_float(start.y), trim_float(end.x), trim_float(end.y)
                ));
                count += 1;
            }
            Entity::Circle {
                center,
                radius,
                layer,
            } => {
                out.push_str(&format!(
                    "  (entmake (list '(0 . \"CIRCLE\") (cons 8 \"{layer}\") (list 10 {} {} 0.0) (cons 40 {})))\n",
                    trim_float(center.x), trim_float(center.y), trim_float(*radius)
                ));
                count += 1;
            }
            Entity::Arc {
                center,
                radius,
                start_angle_deg,
                end_angle_deg,
                layer,
            } => {
                out.push_str(&format!(
                    "  (entmake (list '(0 . \"ARC\") (cons 8 \"{layer}\") (list 10 {} {} 0.0) (cons 40 {}) (cons 50 {}) (cons 51 {})))\n",
                    trim_float(center.x), trim_float(center.y), trim_float(*radius), trim_float(start_angle_deg.to_radians()), trim_float(end_angle_deg.to_radians())
                ));
                count += 1;
            }
            Entity::Polyline {
                points,
                closed,
                layer,
            } => {
                let flag = if *closed { 1 } else { 0 };
                let mut items = format!(
                    "'(0 . \"LWPOLYLINE\") '(100 . \"AcDbEntity\") (cons 8 \"{layer}\") '(100 . \"AcDbPolyline\") (cons 90 {}) (cons 70 {flag})",
                    points.len()
                );
                for p in points {
                    items.push_str(&format!(" (list 10 {} {})", trim_float(p.x), trim_float(p.y)));
                }
                out.push_str(&format!("  (entmake (list {items}))\n"));
                count += 1;
            }
            Entity::Text {
                position,
                height,
                value,
                rotation_deg,
                layer,
            } => {
                out.push_str(&format!(
                    "  (entmake (list '(0 . \"TEXT\") (cons 8 \"{layer}\") (list 10 {} {} 0.0) (cons 40 {}) (cons 1 \"{}\") (cons 50 {})))\n",
                    trim_float(position.x), trim_float(position.y), trim_float(*height), lsp_str(value), trim_float(*rotation_deg)
                ));
                count += 1;
            }
        }
    }
    out.push_str(&format!(
        "  (setvar \"CMDECHO\" 1)\n  (command \"_.ZOOM\" \"_E\")\n  (princ \"\\nAAD 导入完成：{count} 个实体已写入当前图纸\\n\")\n  (princ)\n)\n(princ)\n"
    ));
    out
}

/// Generate an AutoCAD `.SCR` command script using underscore-prefixed international commands.
pub fn to_autocad_scr(drawing: &CadDrawing) -> String {
    let entities = composed_sheet_entities(drawing, true);
    let mut lines = Vec::new();
    for layer in &drawing.layers {
        lines.push(format!(
            "_.-LAYER _M {} _C {} {} ",
            layer.name, layer.aci_color, layer.name
        ));
    }
    for e in &entities {
        match e {
            Entity::Line { start, end, .. } => {
                lines.push(format!(
                    "_.LINE {},{} {},{} ",
                    trim_float(start.x), trim_float(start.y), trim_float(end.x), trim_float(end.y)
                ));
            }
            Entity::Circle { center, radius, .. } => {
                lines.push(format!(
                    "_.CIRCLE {},{} {}",
                    trim_float(center.x), trim_float(center.y), trim_float(*radius)
                ));
            }
            Entity::Arc {
                center,
                radius,
                start_angle_deg,
                end_angle_deg,
                ..
            } => {
                lines.push(format!(
                    "_.ARC _C {},{} {},{} {},{}",
                    trim_float(center.x),
                    trim_float(center.y),
                    trim_float(center.x + radius * start_angle_deg.to_radians().cos()),
                    trim_float(radius * start_angle_deg.to_radians().sin() + center.y),
                    trim_float(radius * end_angle_deg.to_radians().cos() + center.x),
                    trim_float(radius * end_angle_deg.to_radians().sin() + center.y)
                ));
            }
            Entity::Polyline { points, closed, .. } => {
                let mut cmd = String::from("_.PLINE");
                for p in points {
                    cmd.push_str(&format!(" {},{}", trim_float(p.x), trim_float(p.y)));
                }
                if *closed {
                    cmd.push_str(" _C");
                } else {
                    cmd.push(' ');
                }
                lines.push(cmd);
            }
            Entity::Text {
                position,
                height,
                value,
                rotation_deg,
                ..
            } => {
                lines.push(format!(
                    "_.TEXT {},{} {} {} \"{}\"",
                    trim_float(position.x),
                    trim_float(position.y),
                    trim_float(*height),
                    trim_float(*rotation_deg),
                    value.replace('"', "'")
                ));
            }
        }
    }
    lines.push("_.ZOOM _E".to_string());
    lines.join("\n") + "\n"
}

/// Generate a CAXA 电子图板 VBScript using the officially documented COM interface
/// (`GetObject(, "CAXA.Application")` with `ActiveDocument.AddLine` / `AddCircle`).
/// Polylines and arcs are decomposed into `AddLine` chords for maximum CAXA version compatibility;
/// use the companion `.dxf` file to retain exact text, Chinese fonts, GB frame and title block.
pub fn to_caxa_vbs(drawing: &CadDrawing) -> String {
    let entities = composed_sheet_entities(drawing, true);
    let mut out = String::new();
    out.push_str(&format!(
        "' AAD 自动生成 CAXA COM 自动化脚本 — 图号 {}\r\n' 用法: 启动 CAXA 电子图板并新建空白图纸后，用 Windows 脚本宿主(cscript)或宏运行环境执行本脚本。\r\n' 提示: 完整保留图框/标题栏/中文标注请直接在 CAXA 中打开同名 .dxf 文件。\r\nOption Explicit\r\nDim CAXA, doc, drawn, skipped\r\nOn Error Resume Next\r\nSet CAXA = GetObject(, \"CAXA.Application\")\r\nIf CAXA Is Nothing Then\r\n    Set CAXA = CreateObject(\"CAXA.Application\")\r\nEnd If\r\nIf CAXA Is Nothing Then\r\n    WScript.Echo \"未找到运行中的 CAXA.Application，请确认已安装并注册 CAXA 电子图板 COM 组件。\"\r\n    WScript.Quit 1\r\nEnd If\r\nCAXA.Visible = True\r\nSet doc = CAXA.ActiveDocument\r\ndrawn = 0\r\nskipped = 0\r\n",
        drawing.title_block.drawing_no
    ));
    let fmt = |v: f64| format!("{v:.4}");
    for e in &entities {
        match e {
            Entity::Line { start, end, .. } => {
                out.push_str(&format!(
                    "doc.AddLine {}, {}, {}, {}\r\ndrawn = drawn + 1\r\n",
                    fmt(start.x),
                    fmt(start.y),
                    fmt(end.x),
                    fmt(end.y)
                ));
            }
            Entity::Circle { center, radius, .. } => {
                out.push_str(&format!(
                    "doc.AddCircle {}, {}, {}\r\ndrawn = drawn + 1\r\n",
                    fmt(center.x),
                    fmt(center.y),
                    fmt(*radius)
                ));
            }
            Entity::Polyline { points, closed, .. } => {
                for pair in points.windows(2) {
                    out.push_str(&format!(
                        "doc.AddLine {}, {}, {}, {}\r\n",
                        fmt(pair[0].x),
                        fmt(pair[0].y),
                        fmt(pair[1].x),
                        fmt(pair[1].y)
                    ));
                }
                if *closed && points.len() > 2 {
                    let first = points[0];
                    let last = *points.last().unwrap();
                    out.push_str(&format!(
                        "doc.AddLine {}, {}, {}, {}\r\n",
                        fmt(last.x),
                        fmt(last.y),
                        fmt(first.x),
                        fmt(first.y)
                    ));
                }
                out.push_str("drawn = drawn + 1\r\n");
            }
            Entity::Arc {
                center,
                radius,
                start_angle_deg,
                end_angle_deg,
                ..
            } => {
                let mut sweep = end_angle_deg - start_angle_deg;
                while sweep <= 0.0 {
                    sweep += 360.0;
                }
                let steps = ((sweep / 6.0).ceil() as usize).clamp(4, 96);
                let mut prev = arc_point(*center, *radius, *start_angle_deg);
                for i in 1..=steps {
                    let a = start_angle_deg + sweep * i as f64 / steps as f64;
                    let cur = arc_point(*center, *radius, a);
                    out.push_str(&format!(
                        "doc.AddLine {}, {}, {}, {}\r\n",
                        fmt(prev.x),
                        fmt(prev.y),
                        fmt(cur.x),
                        fmt(cur.y)
                    ));
                    prev = cur;
                }
                out.push_str("drawn = drawn + 1\r\n");
            }
            Entity::Text { .. } => {
                // Text kept in DXF; avoid undocumented Text COM signatures across CAXA versions.
            }
        }
    }
    out.push_str(&format!(
        "If Err.Number <> 0 Then\r\n    WScript.Echo \"执行中部分图元未能写入，请在 CAXA 内打开同名 DXF 获取完整图纸。Err=\" & Err.Description\r\nEnd If\r\nWScript.Echo \"AAD CAXA 脚本完成，写入逻辑对象 \" & drawn & \" 组\"\r\n"
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain_cad::{PaperSize, Point2, SourceKind, TitleBlock};

    #[test]
    fn scripts_emit_entities_and_guarded_caxa_calls() {
        let mut d = CadDrawing::new(TitleBlock::default(), SourceKind::ParametricTemplate, PaperSize::A4, "test");
        d.entities.push(Entity::line(Point2::new(0.0, 0.0), Point2::new(50.0, 0.0), "OUTLINE"));
        let lsp = to_autocad_lisp(&d);
        assert!(lsp.contains("c:AAD_IMPORT") && lsp.contains("entmake"));
        let vbs = to_caxa_vbs(&d);
        assert!(vbs.contains("GetObject(, \"CAXA.Application\")") && vbs.contains("doc.AddLine"));
        let scr = to_autocad_scr(&d);
        assert!(scr.contains("_.LINE"));
    }
}
