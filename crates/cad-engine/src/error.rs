use thiserror::Error;

/// Errors produced by the AAD drawing-to-CAD pipeline and exporters.
#[derive(Debug, Error)]
pub enum CadEngineError {
    /// Input file format is unsupported or could not be sniffed.
    #[error("不支持的资料格式: {0}")]
    UnsupportedFormat(String),
    /// Vector/raster decoding failed (corrupt PNG, malformed DXF, PDF without extractable vectors, etc.).
    #[error("资料解析失败: {0}")]
    Decode(String),
    /// Vision LLM call failed (network, HTTP status or invalid response).
    #[error("视觉大模型调用失败: {0}")]
    VisionHttp(String),
    /// Vision LLM returned content that did not contain a usable CAD JSON draft.
    #[error("视觉大模型输出不是有效 CAD JSON: {0}")]
    VisionSchema(String),
    /// Requested provider is missing required configuration (e.g. API key not set).
    #[error("Provider 配置缺失: {0}")]
    ProviderNotConfigured(String),
    /// Input produced no geometry and fallback is not permitted.
    #[error("未能从资料中提取有效几何: {0}")]
    EmptyDraft(String),
    /// Filesystem write error.
    #[error("文件写入失败: {0}")]
    Io(String),
}

impl From<std::io::Error> for CadEngineError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}
