use crate::cv;
use crate::error::CadEngineError;
use crate::ingest::IngestedSource;
use crate::template::{auto_dimensions_for_entities, build_parametric_drawing, params_from_text};
use async_trait::async_trait;
use domain_cad::{
    BomItem, Constraint, ConstraintKind, Dimension, Entity, PaperSize, Point2, SourceKind, TitleBlock,
    Tolerance, LAYER_DIM, LAYER_HIDDEN, LAYER_OUTLINE,
};
use domain_llm::{ChatMessage, ChatRequest, LlmProvider};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

/// Structured intermediate draft produced by vision providers before regularization.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VisionDraft {
    /// Extracted CAD geometry entities (model space, mm).
    pub entities: Vec<Entity>,
    /// Extracted dimensions.
    #[serde(default)]
    pub dimensions: Vec<Dimension>,
    /// Explicit geometric constraints.
    #[serde(default)]
    pub constraints: Vec<Constraint>,
    /// Extracted or generated BOM parts list.
    #[serde(default)]
    pub bom: Vec<BomItem>,
    /// Suggested drawing title if found in image.
    #[serde(default)]
    pub title: Option<String>,
    /// Suggested material mark if found in title block.
    #[serde(default)]
    pub material: Option<String>,
    /// Suggested scale label (e.g. `1:1`, `2:1`).
    #[serde(default)]
    pub scale_label: Option<String>,
    /// Provider self-assessed confidence 0..=1.
    #[serde(default)]
    pub confidence: Option<f64>,
    /// Recognition notes / assumptions.
    #[serde(default)]
    pub notes: Option<String>,
}

/// Options controlling drawing-to-CAD pipeline execution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PipelineOptions {
    /// Provider selector: `"heuristic"` (offline default), `"openai"` (OpenAI-compatible multimodal LLM), or `"auto"`.
    #[serde(default = "default_provider")]
    pub provider: String,
    /// Paper size for output sheet.
    #[serde(default)]
    pub paper: PaperSize,
    /// Paper print scale factor (`1.0` = 1:1, `0.5` = 1:2).
    #[serde(default = "default_scale")]
    pub scale_factor: f64,
    /// Optional drawing number override.
    #[serde(default)]
    pub drawing_no: Option<String>,
    /// Optional drawing title override.
    #[serde(default)]
    pub title: Option<String>,
    /// Optional material override (e.g. `45钢`, `6061-T6`).
    #[serde(default)]
    pub material: Option<String>,
    /// Optional company / unit name.
    #[serde(default)]
    pub company: Option<String>,
    /// Optional designer name.
    #[serde(default)]
    pub designer: Option<String>,
    /// Calibration: known measured length of a reference span in source units/mm (`reference_source_mm`).
    /// When omitted but `reference_target_mm` is set, the longest horizontal span is calibrated to `reference_target_mm`.
    #[serde(default)]
    pub reference_source_mm: Option<f64>,
    /// Calibration target length in real part mm (e.g. user knows overall width is 120 mm).
    #[serde(default)]
    pub reference_target_mm: Option<f64>,
    /// Endpoint merge tolerance in model mm (default 1.2 mm, or auto-scaled for hand sketches).
    #[serde(default)]
    pub point_snap_mm: Option<f64>,
    /// Extra natural-language instruction / dimensions hint from user.
    #[serde(default)]
    pub prompt_hint: Option<String>,
    /// Whether pipeline may transition past human review automatically (off by default).
    #[serde(default)]
    pub auto_approve: bool,
}

fn default_provider() -> String {
    "heuristic".to_string()
}
fn default_scale() -> f64 {
    1.0
}

impl Default for PipelineOptions {
    fn default() -> Self {
        Self {
            provider: default_provider(),
            paper: PaperSize::A3,
            scale_factor: 1.0,
            drawing_no: None,
            title: None,
            material: None,
            company: None,
            designer: None,
            reference_source_mm: None,
            reference_target_mm: None,
            point_snap_mm: None,
            prompt_hint: None,
            auto_approve: false,
        }
    }
}

/// Pluggable CAD vision understanding provider.
#[async_trait]
pub trait VisionProvider: Send + Sync {
    /// Analyze source drawing/sketch and produce a structured CAD draft plus provider identifier string.
    async fn analyze(
        &self,
        source: &IngestedSource,
        options: &PipelineOptions,
    ) -> Result<(VisionDraft, String), CadEngineError>;
}

/// Deterministic offline provider combining exact vector import, parametric templates and local CV.
#[derive(Debug, Default)]
pub struct HeuristicProvider;

#[async_trait]
impl VisionProvider for HeuristicProvider {
    async fn analyze(
        &self,
        source: &IngestedSource,
        options: &PipelineOptions,
    ) -> Result<(VisionDraft, String), CadEngineError> {
        // 1. Exact vector geometry from DXF or vector PDF takes priority when available.
        if !source.vector_entities.is_empty() {
            let is_dxf = source.mime == "application/dxf" || source.source_kind == SourceKind::VectorExchange;
            let dims = auto_dimensions_for_entities(&source.vector_entities);
            let draft = VisionDraft {
                entities: source.vector_entities.clone(),
                dimensions: dims,
                constraints: Vec::new(),
                bom: Vec::new(),
                title: None,
                material: None,
                scale_label: None,
                confidence: Some(if is_dxf { 0.97 } else { 0.9 }),
                notes: Some(source.ingest_notes.join("；")),
            };
            let label = if is_dxf {
                "vector-dxf-exact".to_string()
            } else {
                "pdf-vector-extract".to_string()
            };
            return Ok((draft, label));
        }

        // 2. Structured JSON draft passed directly by caller.
        if let Some(text) = &source.text_hint {
            if let Ok(val) = serde_json::from_str::<Value>(text) {
                let draft = vision_draft_from_value(&val)?;
                if !draft.entities.is_empty() {
                    return Ok((draft, "structured-json-spec".to_string()));
                }
            }
            // 3. Natural language / parametric template description.
            let merged_hint = match &options.prompt_hint {
                Some(extra) => format!("{text} {extra}"),
                None => text.clone(),
            };
            let params = params_from_text(&merged_hint);
            let mut tb = TitleBlock::default();
            tb.material = options.material.clone().unwrap_or_else(|| tb.material);
            let tmp = build_parametric_drawing(&params, tb, options.paper, &source.filename);
            return Ok((
                VisionDraft {
                    entities: tmp.entities,
                    dimensions: tmp.dimensions,
                    constraints: Vec::new(),
                    bom: tmp.bom,
                    title: options.title.clone(),
                    material: None,
                    scale_label: None,
                    confidence: Some(0.94),
                    notes: Some(tmp.provenance.notes),
                },
                "parametric-nl-parser".to_string(),
            ));
        }

        // 4. Raster image — local CV for PNG/BMP/PGM, or explicit error asking for vision model on JPEG/WebP.
        if let Some(raster) = &source.raster {
            let det = cv::detect_geometry(raster);
            if det.entities.is_empty() {
                return Err(CadEngineError::EmptyDraft(
                    "本地 CV 未能在该图片中检测到稳定的直线或圆轮廓。建议使用 OpenAI 兼容多模态视觉模型（provider=openai）或更清晰的线稿。".into(),
                ));
            }
            let mut entities = det.entities;
            // If user supplied prompt dimensions like "外径 100 总长 120", calibrate the raster to a known span.
            if let Some(hint) = &options.prompt_hint {
                if let Some(want_mm) = parse_first_hint_number(hint) {
                    let span = longest_span_mm(&entities).max(1.0);
                    let factor = want_mm / span;
                    for e in &mut entities {
                        *e = e.scaled_translated(factor, 0.0, 0.0);
                    }
                }
            }
            let dims = auto_dimensions_for_entities(&entities);
            let mut notes = format!(
                "本地确定性 CV（Otsu 阈值 + Hough 直线投票 + 圆周支持度）：检测到 {} 条线段、{} 个圆；未接入视觉大模型，尺寸需人工校审",
                det.lines_detected, det.circles_detected
            );
            if !source.ingest_notes.is_empty() {
                notes.push_str(&format!("；{}", source.ingest_notes.join("；")));
            }
            return Ok((
                VisionDraft {
                    entities,
                    dimensions: dims,
                    constraints: Vec::new(),
                    bom: Vec::new(),
                    title: None,
                    material: None,
                    scale_label: None,
                    confidence: Some(0.68),
                    notes: Some(notes),
                },
                "heuristic-cv".to_string(),
            ));
        }

        // Non-decoded raster formats (JPEG/WebP) require a vision provider.
        Err(CadEngineError::ProviderNotConfigured(
            "JPEG/WebP 输入需要多模态视觉模型：请设置 AAD_VISION_API_KEY 并使用 provider=openai，或将图片转为 PNG 使用本地离线识别"
                .into(),
        ))
    }
}

fn parse_first_hint_number(hint: &str) -> Option<f64> {
    hint.split(|c: char| !c.is_ascii_digit() && c != '.')
        .filter_map(|s| s.parse::<f64>().ok())
        .find(|v| *v > 5.0)
}

fn longest_span_mm(entities: &[Entity]) -> f64 {
    entities
        .iter()
        .filter_map(|e| e.bounds())
        .map(|b| b.width().max(b.height()))
        .fold(0.0_f64, f64::max)
}

/// OpenAI-compatible multimodal vision provider (supports OpenAI GPT-4o, Qwen-VL DashScope, GLM-4V, vLLM/Ollama gateways).
pub struct OpenAiVisionProvider {
    api_key: String,
    base_url: String,
    model: String,
    timeout_secs: u64,
}

impl std::fmt::Debug for OpenAiVisionProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenAiVisionProvider")
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("api_key", &"[REDACTED]")
            .finish()
    }
}

impl OpenAiVisionProvider {
    /// Construct from explicit parameters (API key never logged).
    pub fn new(api_key: impl Into<String>, base_url: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            base_url: base_url.into().trim_end_matches('/').to_string(),
            model: model.into(),
            timeout_secs: 120,
        }
    }

    /// Load configuration from environment variables:
    /// - `AAD_VISION_API_KEY` (required)
    /// - `AAD_VISION_BASE_URL` (optional, default `https://api.openai.com/v1`; e.g. Qwen-VL DashScope compatible endpoint)
    /// - `AAD_VISION_MODEL` (optional, default `gpt-4o-mini`)
    pub fn from_env(model_override: Option<&str>) -> Result<Self, CadEngineError> {
        let key = std::env::var("AAD_VISION_API_KEY").map_err(|_| {
            CadEngineError::ProviderNotConfigured("环境变量 AAD_VISION_API_KEY 未设置".into())
        })?;
        if key.trim().is_empty() {
            return Err(CadEngineError::ProviderNotConfigured(
                "环境变量 AAD_VISION_API_KEY 为空".into(),
            ));
        }
        let base = std::env::var("AAD_VISION_BASE_URL")
            .unwrap_or_else(|_| "https://api.openai.com/v1".to_string());
        let model = model_override
            .map(str::to_string)
            .or_else(|| std::env::var("AAD_VISION_MODEL").ok())
            .unwrap_or_else(|| "gpt-4o-mini".to_string());
        Ok(Self::new(key, base, model))
    }

    fn endpoint(&self) -> String {
        if self.base_url.ends_with("/chat/completions") {
            self.base_url.clone()
        } else {
            format!("{}/chat/completions", self.base_url)
        }
    }

    /// Build the system prompt specifying the exact JSON schema understood by AAD.
    pub fn system_prompt() -> &'static str {
        r#"你是 AAD 机械制图与工程图识别专家。请分析用户上传的设计图或手画草图，提取可用于二维 CAD 出图的精确几何。
只输出一个合法 JSON 对象（不要 Markdown 代码块外文字），坐标单位为毫米(mm)，Y 轴向上为正。
JSON 结构如下（字段名必须完全一致）：
{
  "title": "零件名称",
  "material": "45钢",
  "scale_label": "1:1",
  "confidence": 0.85,
  "notes": "识别依据与不确定处说明",
  "entities": [
    {"type":"line","start":{"x":0,"y":0},"end":{"x":120,"y":0},"layer":"OUTLINE"},
    {"type":"circle","center":{"x":60,"y":40},"radius":25,"layer":"OUTLINE"},
    {"type":"arc","center":{"x":0,"y":0},"radius":10,"start_angle_deg":0,"end_angle_deg":90,"layer":"OUTLINE"},
    {"type":"polyline","points":[{"x":0,"y":0},{"x":100,"y":0},{"x":100,"y":80}],"closed":true,"layer":"OUTLINE"},
    {"type":"text","position":{"x":10,"y":-20},"height":3.5,"value":"技术要求：未注公差 IT12","rotation_deg":0,"layer":"DIM"}
  ],
  "dimensions": [
    {"kind":"linear","p1":{"x":0,"y":0},"p2":{"x":120,"y":0},"offset_mm":-15,"horizontal":true,"tolerance":{"upper":0.1,"lower":-0.1}},
    {"kind":"diameter","center":{"x":60,"y":40},"diameter":50,"angle_deg":45}
  ],
  "constraints": [
    {"kind":"horizontal","entity_indices":[0]},
    {"kind":"concentric","entity_indices":[1,2]}
  ],
  "bom": [{"item_no":1,"code":"AAD-001","name":"法兰体","quantity":1,"material":"45钢","remark":""}]
}
规则：
1. 图层使用 OUTLINE(可见粗实线)、HIDDEN(虚线)、CENTER(中心线)、THIN(细实线)、DIM(标注文字)。
2. 优先按图中标注的真实毫米尺寸建模；若草图无标注，按比例合理估计并在 notes 说明假设，同时设置 confidence 不高于 0.7。
3. 同轴圆心保持完全一致（同心圆共享 center）；矩形闭合轮廓使用 closed=true 的 polyline 或闭合 line 端点重合。
4. 不要编造图中不存在的内部结构；若关键尺寸看不清，写入 notes 提醒人工校审。"#
    }

    fn parse_llm_content(text: &str) -> Result<VisionDraft, CadEngineError> {
        let cleaned = strip_code_fences(text);
        if let Ok(v) = serde_json::from_str::<Value>(&cleaned) {
            return vision_draft_from_value(&v);
        }
        // Find first `{` and matching last `}` for prose-wrapped JSON responses.
        if let (Some(start), Some(end)) = (cleaned.find('{'), cleaned.rfind('}')) {
            if end > start {
                if let Ok(v) = serde_json::from_str::<Value>(&cleaned[start..=end]) {
                    return vision_draft_from_value(&v);
                }
            }
        }
        Err(CadEngineError::VisionSchema(format!(
            "未能解析模型返回的 JSON（前 200 字符）: {}",
            cleaned.chars().take(200).collect::<String>()
        )))
    }
}

#[async_trait]
impl VisionProvider for OpenAiVisionProvider {
    async fn analyze(
        &self,
        source: &IngestedSource,
        options: &PipelineOptions,
    ) -> Result<(VisionDraft, String), CadEngineError> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(self.timeout_secs))
            .build()
            .map_err(|e| CadEngineError::VisionHttp(format!("构建 HTTP client 失败: {e}")))?;

        let mut user_prompt = String::from(
            "请识别这张 CAD 图纸/手画草图，输出规定的 CAD JSON 对象。请仔细区分粗实线轮廓、中心线、虚线与尺寸标注文字。",
        );
        if let Some(hint) = &options.prompt_hint {
            user_prompt.push_str(&format!("\n用户补充说明（必须优先采纳其尺寸要求）：{hint}"));
        }
        if !source.ingest_notes.is_empty() {
            user_prompt.push_str(&format!("\n文件解析背景：{}", source.ingest_notes.join("；")));
        }
        if let Some(file_vec) = extract_text_summary_for_llm(source) {
            user_prompt.push_str(&format!("\n本地预提取参考（用于交叉核对坐标量级）：{file_vec}"));
        }

        let mut content = Vec::new();
        content.push(json!({"type": "text", "text": user_prompt}));
        if let Some(url) = source.image_data_url() {
            content.push(json!({
                "type": "image_url",
                "image_url": { "url": url }
            }));
        } else if source.source_kind == SourceKind::ParametricTemplate {
            if let Some(t) = &source.text_hint {
                content.push(json!({"type": "text", "text": format!("参数化输入资料：\n{t}")}));
            }
        }

        let body = json!({
            "model": self.model,
            "temperature": 0.1,
            "max_tokens": 8192,
            "messages": [
                {"role": "system", "content": Self::system_prompt()},
                {"role": "user", "content": content}
            ]
        });

        let resp = client
            .post(self.endpoint())
            .bearer_auth(&self.api_key)
            .header("Content-Type", "application/json")
            .json(&body)
            .send()
            .await
            .map_err(|e| CadEngineError::VisionHttp(format!("请求 {} 失败: {e}", self.endpoint())))?;

        let status = resp.status();
        let body_text = resp
            .text()
            .await
            .map_err(|e| CadEngineError::VisionHttp(format!("读取响应体失败: {e}")))?;
        if !status.is_success() {
            let snippet: String = body_text.chars().take(500).collect();
            return Err(CadEngineError::VisionHttp(format!("HTTP {status}: {snippet}")));
        }

        let val: Value = serde_json::from_str(&body_text)
            .map_err(|e| CadEngineError::VisionSchema(format!("响应非 JSON: {e}")))?;
        let content_val = val
            .pointer("/choices/0/message/content")
            .ok_or_else(|| CadEngineError::VisionSchema("响应缺少 choices[0].message.content".into()))?;
        let text_content = match content_val {
            Value::String(s) => s.clone(),
            Value::Array(arr) => arr
                .iter()
                .filter_map(|part| part.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n"),
            other => other.to_string(),
        };
        let mut draft = Self::parse_llm_content(&text_content)?;
        if draft.dimensions.is_empty() {
            draft.dimensions = auto_dimensions_for_entities(&draft.entities);
        }
        if draft.entities.is_empty() {
            return Err(CadEngineError::EmptyDraft(
                "视觉模型未提取到实体几何，请检查图片清晰度或改用本地参数化输入".into(),
            ));
        }
        let label = format!("openai-vision:{}", self.model);
        Ok((draft, label))
    }
}

fn extract_text_summary_for_llm(source: &IngestedSource) -> Option<String> {
    if source.vector_entities.is_empty() {
        return None;
    }
    let sample: Vec<String> = source
        .vector_entities
        .iter()
        .take(12)
        .map(|e| serde_json::to_string(e).unwrap_or_default())
        .collect();
    Some(format!(
        "文件内含 {} 个矢量图元，示例: [{}]",
        source.vector_entities.len(),
        sample.join(", ")
    ))
}

fn strip_code_fences(text: &str) -> String {
    let t = text.trim();
    if let Some(rest) = t.strip_prefix("```") {
        let after_lang = rest.split_once('\n').map(|(_, r)| r).unwrap_or(rest);
        if let Some(inner) = after_lang.trim_end().strip_suffix("```") {
            return inner.trim().to_string();
        }
    }
    t.to_string()
}

/// Optional refiner that reuses Star's `domain-llm` `LlmProvider` trait (`OpenAiProvider` etc.)
/// to normalize or enrich CAD drafting text instructions (尺寸清单、技术要求、BOM) into structured JSON.
pub struct StarLlmDraftRefiner {
    provider: Arc<dyn LlmProvider>,
    model: String,
}

impl std::fmt::Debug for StarLlmDraftRefiner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StarLlmDraftRefiner")
            .field("model", &self.model)
            .finish()
    }
}

impl StarLlmDraftRefiner {
    /// Wrap an existing Star `domain_llm::LlmProvider` instance.
    pub fn new(provider: Arc<dyn LlmProvider>, model: impl Into<String>) -> Self {
        Self {
            provider,
            model: model.into(),
        }
    }

    /// Ask Star's LLM provider to refine BOM / technical notes of a draft via `chat_completion`.
    /// Returns `None` if the LLM call or schema parsing fails (caller keeps deterministic draft).
    pub async fn enrich_metadata(&self, draft: &VisionDraft) -> Option<VisionDraft> {
        let system = "你是机械制图 BOM 与技术要求助手。根据输入的零件草图 JSON 摘要，输出严格 JSON：{\"title\": string|null, \"material\": string|null, \"bom\": [{\"item_no\":1,\"code\":\"...\",\"name\":\"...\",\"quantity\":1,\"material\":\"...\",\"remark\":\"...\"}], \"technical_note\": string}。不要输出多余文字。";
        let summary = json!({
            "title": draft.title,
            "material": draft.material,
            "notes": draft.notes,
            "entity_count": draft.entities.len(),
            "dimension_count": draft.dimensions.len(),
            "existing_bom": draft.bom,
        });
        let req = ChatRequest {
            model: self.model.clone(),
            messages: vec![
                ChatMessage::system(system),
                ChatMessage::user(summary.to_string()),
            ],
            temperature: Some(0.1),
            max_tokens: Some(2048),
            request_id: None,
            thinking_level: None,
        };
        let resp = self.provider.chat_completion(req).await.ok()?;
        let val: Value = serde_json::from_str(strip_code_fences(&resp.message.content).as_str()).ok()?;
        let mut out = draft.clone();
        if let Some(t) = val.get("title").and_then(Value::as_str) {
            if !t.trim().is_empty() {
                out.title = Some(t.to_string());
            }
        }
        if let Some(m) = val.get("material").and_then(Value::as_str) {
            if !m.trim().is_empty() {
                out.material = Some(m.to_string());
            }
        }
        if let Ok(items) = serde_json::from_value::<Vec<BomItem>>(val.get("bom")?.clone()) {
            out.bom = items;
        }
        if let Some(note) = val.get("technical_note").and_then(Value::as_str) {
            let base = out.notes.take().unwrap_or_default();
            out.notes = Some(format!("{base}；{note}"));
        }
        Some(out)
    }
}

/// Parse flexible LLM JSON into a `VisionDraft` (tolerates flat coordinate fields and Chinese aliases).
pub fn vision_draft_from_value(v: &Value) -> Result<VisionDraft, CadEngineError> {
    let root = if v.get("drawing").is_some() {
        &v["drawing"]
    } else {
        v
    };
    let mut draft = VisionDraft {
        title: root.get("title").and_then(Value::as_str).map(str::to_string),
        material: root.get("material").and_then(Value::as_str).map(str::to_string),
        scale_label: root.get("scale_label").and_then(Value::as_str).map(str::to_string),
        confidence: root.get("confidence").and_then(Value::as_f64),
        notes: root.get("notes").and_then(Value::as_str).map(str::to_string),
        ..VisionDraft::default()
    };

    if let Some(arr) = root.get("entities").and_then(Value::as_array) {
        for item in arr {
            if let Some(e) = coerce_entity(item) {
                draft.entities.push(e);
            }
        }
    }
    if let Some(arr) = root.get("dimensions").and_then(Value::as_array) {
        for item in arr {
            if let Some(d) = coerce_dimension(item) {
                draft.dimensions.push(d);
            }
        }
    }
    if let Some(arr) = root.get("constraints").and_then(Value::as_array) {
        for item in arr {
            if let Ok(c) = serde_json::from_value::<Constraint>(item.clone()) {
                draft.constraints.push(c);
            } else if let Some(kind_str) = item.get("kind").and_then(Value::as_str) {
                let kind = match kind_str {
                    "horizontal" => Some(ConstraintKind::Horizontal),
                    "vertical" => Some(ConstraintKind::Vertical),
                    "concentric" => Some(ConstraintKind::Concentric),
                    "coincident" => Some(ConstraintKind::Coincident),
                    "parallel" => Some(ConstraintKind::Parallel),
                    "perpendicular" => Some(ConstraintKind::Perpendicular),
                    "equal" => Some(ConstraintKind::Equal),
                    "symmetric" => Some(ConstraintKind::Symmetric),
                    _ => None,
                };
                if let Some(kind) = kind {
                    let idx = item
                        .get("entity_indices")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().filter_map(Value::as_u64).map(|n| n as usize).collect())
                        .unwrap_or_default();
                    draft.constraints.push(Constraint {
                        kind,
                        entity_indices: idx,
                        value: None,
                    });
                }
            }
        }
    }
    if let Some(arr) = root.get("bom").and_then(Value::as_array) {
        for (i, item) in arr.iter().enumerate() {
            draft.bom.push(BomItem {
                item_no: item.get("item_no").and_then(Value::as_u64).unwrap_or((i + 1) as u64) as u32,
                code: item.get("code").and_then(Value::as_str).unwrap_or("").to_string(),
                name: item.get("name").and_then(Value::as_str).unwrap_or("零件").to_string(),
                quantity: item.get("quantity").and_then(Value::as_u64).unwrap_or(1) as u32,
                material: item.get("material").and_then(Value::as_str).unwrap_or("").to_string(),
                remark: item.get("remark").and_then(Value::as_str).unwrap_or("").to_string(),
            });
        }
    }

    if draft.entities.is_empty() {
        return Err(CadEngineError::VisionSchema("JSON 中 entities 为空或无可识别图元".into()));
    }
    Ok(draft)
}

fn point_from(v: &Value) -> Option<Point2> {
    if let Some(arr) = v.as_array() {
        if arr.len() >= 2 {
            return Some(Point2::new(arr[0].as_f64()?, arr[1].as_f64()?));
        }
    }
    if let (Some(x), Some(y)) = (v.get("x").and_then(Value::as_f64), v.get("y").and_then(Value::as_f64)) {
        return Some(Point2::new(x, y));
    }
    None
}

fn point_xy(obj: &Value, key_a: &str, key_b: &str) -> Option<Point2> {
    let x = obj.get(key_a).and_then(Value::as_f64)?;
    let y = obj.get(key_b).and_then(Value::as_f64)?;
    Some(Point2::new(x, y))
}

fn layer_of(item: &Value, default_layer: &str) -> String {
    let raw = item.get("layer").and_then(Value::as_str).unwrap_or(default_layer).to_ascii_uppercase();
    match raw.as_str() {
        "OUTLINE" | "THIN" | "CENTER" | "HIDDEN" | "DIM" => raw,
        "DIMENSION" | "ANNOTATION" | "TEXT" => domain_cad::LAYER_DIM.to_string(),
        "CENTERLINE" | "AXIS" => domain_cad::LAYER_CENTER.to_string(),
        "HIDDENLINE" | "DASHED" => LAYER_HIDDEN.to_string(),
        _ => default_layer.to_string(),
    }
}

fn coerce_entity(item: &Value) -> Option<Entity> {
    if let Ok(e) = serde_json::from_value::<Entity>(item.clone()) {
        return Some(e);
    }
    let kind = item
        .get("type")
        .or_else(|| item.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let layer = layer_of(item, LAYER_OUTLINE);
    match kind.as_str() {
        "line" => {
            let start = item.get("start").or_else(|| item.get("from")).or_else(|| item.get("p1")).and_then(point_from)
                .or_else(|| point_xy(item, "x1", "y1"))?;
            let end = item.get("end").or_else(|| item.get("to")).or_else(|| item.get("p2")).and_then(point_from)
                .or_else(|| point_xy(item, "x2", "y2"))?;
            Some(Entity::line(start, end, &layer))
        }
        "circle" => {
            let center = item.get("center").and_then(point_from)
                .or_else(|| point_xy(item, "cx", "cy"))
                .or_else(|| point_xy(item, "x", "y"))?;
            let radius = item.get("radius").or_else(|| item.get("r")).and_then(Value::as_f64)
                .or_else(|| item.get("diameter").and_then(Value::as_f64).map(|d| d * 0.5))?;
            if radius <= 0.0 { return None; }
            Some(Entity::circle(center, radius, &layer))
        }
        "arc" => {
            let center = item.get("center").and_then(point_from)
                .or_else(|| point_xy(item, "cx", "cy"))?;
            let radius = item.get("radius").or_else(|| item.get("r")).and_then(Value::as_f64)?;
            let s = item.get("start_angle_deg").or_else(|| item.get("start_angle")).and_then(Value::as_f64).unwrap_or(0.0);
            let e = item.get("end_angle_deg").or_else(|| item.get("end_angle")).and_then(Value::as_f64).unwrap_or(90.0);
            Some(Entity::Arc { center, radius, start_angle_deg: s, end_angle_deg: e, layer })
        }
        "polyline" | "lwpolyline" | "polygon" => {
            let arr = item.get("points")?.as_array()?;
            let mut pts: Vec<Point2> = arr.iter().filter_map(point_from).collect();
            if pts.len() < 2 { return None; }
            let closed = item.get("closed").and_then(Value::as_bool).unwrap_or(kind == "polygon" || (pts.len() > 3 && pts.first().unwrap().distance_to(*pts.last().unwrap()) < 0.5));
            if closed && pts.len() > 3 && pts.first().unwrap().distance_to(*pts.last().unwrap()) < 0.05 {
                pts.pop();
            }
            Some(Entity::Polyline { points: pts, closed, layer })
        }
        "text" | "mtext" => {
            let position = item.get("position").or_else(|| item.get("at")).and_then(point_from)
                .or_else(|| point_xy(item, "x", "y"))?;
            let value = item.get("value").or_else(|| item.get("text")).or_else(|| item.get("content")).and_then(Value::as_str)?;
            let height = item.get("height").and_then(Value::as_f64).unwrap_or(3.0).max(1.0);
            let rotation_deg = item.get("rotation_deg").or_else(|| item.get("rotation")).and_then(Value::as_f64).unwrap_or(0.0);
            Some(Entity::Text { position, height, value: value.to_string(), rotation_deg, layer })
        }
        _ => None,
    }
}

fn coerce_dimension(item: &Value) -> Option<Dimension> {
    let kind = item.get("kind").or_else(|| item.get("type")).and_then(Value::as_str).unwrap_or("linear").to_ascii_lowercase();
    match kind.as_str() {
        "linear" | "horizontal" | "vertical" => {
            let p1 = item.get("p1").and_then(point_from).or_else(|| point_xy(item, "x1", "y1"))?;
            let p2 = item.get("p2").and_then(point_from).or_else(|| point_xy(item, "x2", "y2"))?;
            let horizontal = item.get("horizontal").and_then(Value::as_bool).unwrap_or(kind != "vertical");
            let offset_mm = item.get("offset_mm").or_else(|| item.get("offset")).and_then(Value::as_f64).unwrap_or(if horizontal { -15.0 } else { 15.0 });
            let tolerance = item.get("tolerance").and_then(|t| serde_json::from_value::<Tolerance>(t.clone()).ok());
            Some(Dimension::Linear {
                p1, p2, offset_mm, horizontal,
                text: item.get("text").and_then(Value::as_str).map(str::to_string),
                tolerance,
                layer: LAYER_DIM.to_string(),
            })
        }
        "diameter" => {
            let center = item.get("center").and_then(point_from).or_else(|| point_xy(item, "cx", "cy"))?;
            let diameter = item.get("diameter").and_then(Value::as_f64)?;
            let angle_deg = item.get("angle_deg").and_then(Value::as_f64).unwrap_or(45.0);
            Some(Dimension::Diameter {
                center, diameter, angle_deg,
                text: item.get("text").and_then(Value::as_str).map(str::to_string),
                tolerance: item.get("tolerance").and_then(|t| serde_json::from_value::<Tolerance>(t.clone()).ok()),
                layer: LAYER_DIM.to_string(),
            })
        }
        "radius" => {
            let center = item.get("center").and_then(point_from).or_else(|| point_xy(item, "cx", "cy"))?;
            let radius = item.get("radius").and_then(Value::as_f64)?;
            let angle_deg = item.get("angle_deg").and_then(Value::as_f64).unwrap_or(45.0);
            Some(Dimension::Radius {
                center, radius, angle_deg,
                text: item.get("text").and_then(Value::as_str).map(str::to_string),
                layer: LAYER_DIM.to_string(),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coerces_flat_llm_json_into_entities() {
        let raw = serde_json::json!({
            "title": "连接板",
            "material": "Q235",
            "entities": [
                {"type":"line","x1":0,"y1":0,"x2":100,"y2":0},
                {"type":"circle","cx":50,"cy":30,"r":10},
                {"type":"polyline","points":[[0,0],[80,0],[80,50],[0,50]],"closed":true}
            ],
            "dimensions": [{"kind":"diameter","center":{"x":50,"y":30},"diameter":20}]
        });
        let d = vision_draft_from_value(&raw).unwrap();
        assert_eq!(d.entities.len(), 3);
        assert_eq!(d.dimensions.len(), 1);
        assert_eq!(d.title.as_deref(), Some("连接板"));
    }

    #[tokio::test]
    async fn heuristic_provider_handles_natural_language_and_vector() {
        let hp = HeuristicProvider;
        let src = IngestedSource::from_bytes("note.txt", "画一个120×80的安装板，四个直径10的孔".as_bytes()).unwrap();
        let (draft, label) = hp.analyze(&src, &PipelineOptions::default()).await.unwrap();
        assert_eq!(label, "parametric-nl-parser");
        assert!(draft.entities.len() >= 5);
        assert_eq!(draft.bom.len(), 1);
    }
}
