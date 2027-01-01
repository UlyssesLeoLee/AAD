//! CAXA Electronic Board bridge contracts: deterministic VBScript generation
//! and honest documentation of the DXF→EXB / COM / ObjectCRX boundaries.

use crate::error::AdapterError;
use crate::validate::{
    require_finite, require_no_control_chars, vbs_comment_line, vbs_string_expr,
    validate_drawing_number, validate_layers,
};
use domain_cad::{arc_point, CadDrawing, Entity};
use serde::{Deserialize, Serialize};

/// Contract for a CAXA-side automation bridge.
///
/// Implementations generate scripts deterministically from a [`CadDrawing`]; they
/// never claim that a CAXA installation or a PLM service is connected.
pub trait CaxaBridge {
    /// Generate a VBScript containing `GetObject(, "CAXA.Application")` COM calls
    /// derived from `drawing.entities`.
    fn generate_vbs(&self, drawing: &CadDrawing) -> Result<String, AdapterError>;

    /// Honest description of the external prerequisites needed to execute the
    /// generated artifact on a licensed CAXA host.
    fn external_requirement(&self) -> &'static str;
}

/// Deterministic CAXA COM VBScript generator (`CAXA.Application`).
///
/// Lines and circles map directly onto `doc.AddLine` / `doc.AddCircle`; polylines
/// and arcs are decomposed into `AddLine` chords, while text, GB/T frames and
/// title blocks remain in the companion DXF file.
#[derive(Debug, Clone, Copy, Default)]
pub struct CaxaVbsAdapter;

impl CaxaVbsAdapter {
    /// Construct the default adapter.
    pub const fn new() -> Self {
        Self
    }
}

impl CaxaBridge for CaxaVbsAdapter {
    fn generate_vbs(&self, drawing: &CadDrawing) -> Result<String, AdapterError> {
        let tb = &drawing.title_block;
        validate_drawing_number(&tb.drawing_no)?;
        require_no_control_chars(&tb.title, "drawing.title_block.title")?;
        if tb.title.trim().is_empty() {
            return Err(AdapterError::MissingRequiredProperty("名称".to_string()));
        }
        validate_layers(drawing)?;

        let mut out = String::new();
        let line = |out: &mut String, text: &str| -> Result<(), AdapterError> {
            out.push_str(text);
            out.push_str("\r\n");
            Ok(())
        };
        line(
            &mut out,
            &vbs_comment_line(&format!(
                "AAD 自动生成 CAXA COM 自动化脚本 — 图号 {} / 名称 {}",
                tb.drawing_no, tb.title
            ))?,
        )?;
        line(
            &mut out,
            &vbs_comment_line(
                "外部依赖: 需授权主机安装并注册 CAXA.Application COM 组件；本脚本不连接 PLM 服务器。",
            )?,
        )?;
        line(
            &mut out,
            &vbs_comment_line("完整图框/标题栏/中文标注请使用同名 .dxf 导入并另存为 .exb。")?,
        )?;
        line(&mut out, "Option Explicit")?;
        line(&mut out, "Dim CAXA, doc, drawn, skipped, layerName")?;
        line(&mut out, "On Error Resume Next")?;
        line(&mut out, "Set CAXA = GetObject(, \"CAXA.Application\")")?;
        line(&mut out, "If CAXA Is Nothing Then")?;
        line(
            &mut out,
            "    WScript.Echo \"未找到运行中的 CAXA.Application，请确认已安装并注册 CAXA 电子图板 COM 组件。\"",
        )?;
        line(&mut out, "    WScript.Quit 1")?;
        line(&mut out, "End If")?;
        line(&mut out, "CAXA.Visible = True")?;
        line(&mut out, "Set doc = CAXA.ActiveDocument")?;
        line(&mut out, "drawn = 0")?;
        line(&mut out, "skipped = 0")?;

        let fmt = |v: f64| -> Result<String, AdapterError> {
            require_finite(v, "entity coordinate")?;
            Ok(format!("{v:.4}"))
        };
        let add_line = |out: &mut String,
                            layer: &str,
                            x1: f64,
                            y1: f64,
                            x2: f64,
                            y2: f64|
         -> Result<(), AdapterError> {
            line(
                out,
                &format!("layerName = {}", vbs_string_expr(layer)?),
            )?;
            line(
                out,
                &format!(
                    "doc.AddLine {}, {}, {}, {}",
                    fmt(x1)?,
                    fmt(y1)?,
                    fmt(x2)?,
                    fmt(y2)?
                ),
            )?;
            Ok(())
        };

        for entity in &drawing.entities {
            match entity {
                Entity::Line { start, end, layer } => {
                    add_line(&mut out, layer, start.x, start.y, end.x, end.y)?;
                    line(&mut out, "drawn = drawn + 1")?;
                }
                Entity::Circle {
                    center,
                    radius,
                    layer,
                } => {
                    require_finite(*radius, "circle.radius")?;
                    if *radius <= 0.0 {
                        return Err(AdapterError::InvalidNumericValue(
                            "circle.radius must be positive".to_string(),
                        ));
                    }
                    line(&mut out, &format!("layerName = {}", vbs_string_expr(layer)?))?;
                    line(
                        &mut out,
                        &format!(
                            "doc.AddCircle {}, {}, {}",
                            fmt(center.x)?,
                            fmt(center.y)?,
                            fmt(*radius)?
                        ),
                    )?;
                    line(&mut out, "drawn = drawn + 1")?;
                }
                Entity::Polyline {
                    points,
                    closed,
                    layer,
                } => {
                    for p in points {
                        require_finite(p.x, "polyline.point")?;
                        require_finite(p.y, "polyline.point")?;
                    }
                    for pair in points.windows(2) {
                        add_line(
                            &mut out,
                            layer,
                            pair[0].x,
                            pair[0].y,
                            pair[1].x,
                            pair[1].y,
                        )?;
                    }
                    if *closed && points.len() > 2 {
                        let first = points[0];
                        let last = *points.last().unwrap();
                        add_line(&mut out, layer, last.x, last.y, first.x, first.y)?;
                    }
                    line(&mut out, "drawn = drawn + 1")?;
                }
                Entity::Arc {
                    center,
                    radius,
                    start_angle_deg,
                    end_angle_deg,
                    layer,
                } => {
                    require_finite(*radius, "arc.radius")?;
                    require_finite(*start_angle_deg, "arc.start_angle_deg")?;
                    require_finite(*end_angle_deg, "arc.end_angle_deg")?;
                    if *radius <= 0.0 {
                        return Err(AdapterError::InvalidNumericValue(
                            "arc.radius must be positive".to_string(),
                        ));
                    }
                    let mut sweep = end_angle_deg - start_angle_deg;
                    while sweep <= 0.0 {
                        sweep += 360.0;
                    }
                    let steps = ((sweep / 6.0).ceil() as usize).clamp(4, 96);
                    let mut prev = arc_point(*center, *radius, *start_angle_deg);
                    for i in 1..=steps {
                        let angle = start_angle_deg + sweep * i as f64 / steps as f64;
                        let cur = arc_point(*center, *radius, angle);
                        add_line(&mut out, layer, prev.x, prev.y, cur.x, cur.y)?;
                        prev = cur;
                    }
                    line(&mut out, "drawn = drawn + 1")?;
                }
                Entity::Text {
                    position,
                    height,
                    value,
                    layer,
                    ..
                } => {
                    require_finite(*height, "text.height")?;
                    require_finite(position.x, "text.position")?;
                    require_finite(position.y, "text.position")?;
                    let layer_expr = vbs_string_expr(layer)?;
                    let value_expr = vbs_string_expr(value)?;
                    line(
                        &mut out,
                        &vbs_comment_line(&format!(
                            "TEXT 实体保留在同名 DXF: layerName = {layer_expr}, value = {value_expr}"
                        ))?,
                    )?;
                    line(&mut out, "skipped = skipped + 1")?;
                }
            }
        }

        line(
            &mut out,
            "If Err.Number <> 0 Then\r\n    WScript.Echo \"CAXA COM 执行出错，请打开同名 DXF 获取完整图纸。Err=\" & Err.Description\r\nEnd If",
        )?;
        line(
            &mut out,
            "WScript.Echo \"AAD CAXA 脚本完成: 逻辑对象 \" & drawn & \" 组，文本实体 \" & skipped & \" 个保留在 DXF\"",
        )?;
        Ok(out)
    }

    fn external_requirement(&self) -> &'static str {
        "需本机安装并注册 CAXA 电子图板 COM 组件 CAXA.Application，由 cscript 或 CAXA 宏编辑器在授权主机上运行；本 crate 仅生成脚本，不连接 CAXA 或 PLM 服务器。完整图框/标题栏/中文标注请使用同名 DXF 导入并另存为 .exb；深度集成须从数码大方官方获取 ObjectCRX/PDM SDK。"
    }
}

/// Boundary where an import step is executed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaxaStepBoundary {
    /// Deterministic local file produced by AAD (no external software needed).
    LocalExchange,
    /// Script generated by AAD but executed only on a licensed CAXA host.
    ComScript,
    /// Human check or save operation inside CAXA Electronic Board.
    ManualInCaxa,
    /// Vendor-supplied SDK / enterprise PLM instance outside this crate.
    OfficialSdk,
}

/// One ordered step of the direct DXF→EXB delivery workflow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaxaImportStep {
    /// 1-based execution order.
    pub order: u32,
    /// Execution boundary for this step.
    pub boundary: CaxaStepBoundary,
    /// Short Chinese step title.
    pub title_zh: String,
    /// Chinese instruction describing the exact action.
    pub instruction_zh: String,
}

/// Data-only description of the recommended direct DXF→EXB workflow and its
/// honest manual / COM / ObjectCRX boundaries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaxaImportPlan {
    /// Primary cross-CAD interchange format produced by AAD.
    pub primary_exchange: String,
    /// Native CAXA document format produced by the human operator.
    pub native_format: String,
    /// Ordered import steps.
    pub steps: Vec<CaxaImportStep>,
    /// Boundary statement for the generated VBScript.
    pub com_boundary: String,
    /// Boundary statement for ObjectCRX (CRX) deep integration.
    pub objectcrx_boundary: String,
    /// Boundary statement for enterprise PLM/PDM APIs.
    pub plm_api_boundary: String,
}

impl Default for CaxaImportPlan {
    fn default() -> Self {
        Self {
            primary_exchange: "ASCII DXF (AC1015, mm, \\U+XXXX 中文转义)".to_string(),
            native_format: "CAXA 电子图板原生 .exb".to_string(),
            steps: vec![
                CaxaImportStep {
                    order: 1,
                    boundary: CaxaStepBoundary::LocalExchange,
                    title_zh: "导出交换文件".to_string(),
                    instruction_zh: "AAD 生成 <图号>.dxf 与同名 <图号>_PLM.json / <图号>_BOM.csv，离线可复现。".to_string(),
                },
                CaxaImportStep {
                    order: 2,
                    boundary: CaxaStepBoundary::ManualInCaxa,
                    title_zh: "直接打开 DXF".to_string(),
                    instruction_zh: "在 CAXA 电子图板执行 文件 → 打开 选择 <图号>.dxf，核对 GB/T 图幅、标题栏与图层线型。".to_string(),
                },
                CaxaImportStep {
                    order: 3,
                    boundary: CaxaStepBoundary::ManualInCaxa,
                    title_zh: "另存为 EXB".to_string(),
                    instruction_zh: "核对后另存为 .exb，按需套用企业标题栏模板并归档 PDF。".to_string(),
                },
                CaxaImportStep {
                    order: 4,
                    boundary: CaxaStepBoundary::ComScript,
                    title_zh: "可选 COM 自动绘制".to_string(),
                    instruction_zh: "cscript <图号>_caxa.vbs 或 CAXA 宏编辑器执行 AddLine/AddCircle；仅绘制几何，需已注册 CAXA.Application，未安装时明确报错退出。".to_string(),
                },
                CaxaImportStep {
                    order: 5,
                    boundary: CaxaStepBoundary::OfficialSdk,
                    title_zh: "PLM 属性回填".to_string(),
                    instruction_zh: "由企业侧 PDM 集成组件读取 _PLM.json 的 pdm_properties 与 BOM 调用 CAXA PDM/PLM 接口；AAD 不臆造服务端点。".to_string(),
                },
                CaxaImportStep {
                    order: 6,
                    boundary: CaxaStepBoundary::OfficialSdk,
                    title_zh: "ObjectCRX 深度开发".to_string(),
                    instruction_zh: "自定义实体/电子签名/批量打印需从数码大方官方按版本与加密锁获取 ObjectCRX (CRX) C++ SDK 与 PDM API 手册。".to_string(),
                },
            ],
            com_boundary: "AAD 仅输出 VBScript 文本；脚本在 CAXA 主机本地执行，不向任何 PLM 服务器发起网络请求。".to_string(),
            objectcrx_boundary: "ObjectCRX (CRX) C++ SDK 与 CAXA PDM/PLM 二次开发接口须从数码大方官方或实施服务商按版本与授权获取。".to_string(),
            plm_api_boundary: "不同企业 PLM 部署的 REST/WebService/.NET 组件接口与字段编码各异，AAD 仅提供标准字段清单供企业侧薄适配器使用。".to_string(),
        }
    }
}

/// Escape arbitrary text into a complete VBScript string expression.
///
/// Double quotes are doubled (`""`), backslashes are escaped (`\\`), and CR/LF
/// become `vbCrLf` / `vbCr` concatenations. Control characters other than CR, LF
/// and TAB are rejected with [`AdapterError::UnsafeScriptText`].
pub fn escape_vbs_string(input: &str) -> Result<String, AdapterError> {
    vbs_string_expr(input)
}
