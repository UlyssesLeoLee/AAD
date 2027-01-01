use crate::error::CadEngineError;
use domain_cad::{Entity, Point2, SourceKind, LAYER_HIDDEN, LAYER_OUTLINE, LAYER_THIN};
use flate2::read::ZlibDecoder;
use regex::Regex;
use roxmltree::{Document, Node};
use sha2::{Digest, Sha256};
use std::io::{Cursor, Read};
use std::sync::OnceLock;

/// Maximum number of pixels accepted for a decoded raster image (memory guard).
const MAX_RASTER_PIXELS: u64 = 36_000_000;
/// Maximum width or height in pixels accepted for a decoded raster image.
const MAX_RASTER_DIM: u32 = 16_384;
/// Maximum encoded byte size accepted for a single raster image.
const MAX_RASTER_INPUT_BYTES: usize = 64 * 1024 * 1024;
/// Maximum number of diagnostic DXF text clues appended to `ingest_notes`.
const MAX_DXF_TEXT_CLUES: usize = 12;

/// Grayscale raster image (row-major, 0 = black ink, 255 = white background).
#[derive(Debug, Clone, Default)]
pub struct RasterImage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels (top-down storage).
    pub height: u32,
    /// Grayscale samples `width * height` in row-major order.
    pub gray: Vec<u8>,
}

impl RasterImage {
    /// Get pixel luminance at `(x, y)`, returning `255` outside bounds.
    pub fn get(&self, x: i32, y: i32) -> u8 {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return 255;
        }
        let idx = y as usize * self.width as usize + x as usize;
        self.gray.get(idx).copied().unwrap_or(255)
    }

    /// Encode as an 8-bit grayscale PNG (used for demo sketches and round-trip tests).
    pub fn to_png_bytes(&self) -> Result<Vec<u8>, CadEngineError> {
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
            encoder.set_color(png::ColorType::Grayscale);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder
                .write_header()
                .map_err(|e| CadEngineError::Decode(format!("PNG header encode failed: {e}")))?;
            writer
                .write_image_data(&self.gray)
                .map_err(|e| CadEngineError::Decode(format!("PNG data encode failed: {e}")))?;
        }
        Ok(out)
    }
}

/// Unified ingested source envelope produced by format sniffers and extractors.
#[derive(Debug, Clone)]
pub struct IngestedSource {
    /// Original file name.
    pub filename: String,
    /// MIME type guess.
    pub mime: String,
    /// SHA-256 hex of original bytes.
    pub sha256: String,
    /// Original raw bytes (used for base64 vision payloads; never persisted into JSON manifests).
    pub raw_bytes: Vec<u8>,
    /// Recognized input category.
    pub source_kind: SourceKind,
    /// Exact geometry extracted directly from vector sources (DXF/PDF).
    pub vector_entities: Vec<Entity>,
    /// Decoded grayscale raster if input was a raster image.
    pub raster: Option<RasterImage>,
    /// Optional plain-text / structured prompt embedded in input (`.json` or `.txt`).
    pub text_hint: Option<String>,
    /// Human-readable notes about parsing fidelity or skipped content.
    pub ingest_notes: Vec<String>,
}

impl IngestedSource {
    /// Build an in-memory source from raw bytes by sniffing extension and magic bytes.
    pub fn from_bytes(filename: &str, bytes: &[u8]) -> Result<Self, CadEngineError> {
        let ext = filename
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        let sha256 = hex::encode(Sha256::digest(bytes));
        let mut src = Self {
            filename: filename.to_string(),
            mime: mime_for_ext(&ext).to_string(),
            sha256,
            raw_bytes: bytes.to_vec(),
            source_kind: SourceKind::HandSketch,
            vector_entities: Vec::new(),
            raster: None,
            text_hint: None,
            ingest_notes: Vec::new(),
        };

        if ext == "dxf" || bytes.starts_with(b"0\r\nSECTION") || bytes.starts_with(b"0\nSECTION") {
            let text = String::from_utf8_lossy(bytes);
            let (entities, skipped) = parse_dxf(&text);
            if entities.is_empty() {
                return Err(CadEngineError::Decode(
                    "DXF 中未解析到受支持的 ENTITIES 图元（支持 LINE/CIRCLE/ARC/LWPOLYLINE/POLYLINE/TEXT）".into(),
                ));
            }
            src.source_kind = SourceKind::VectorExchange;
            src.mime = "application/dxf".into();
            src.vector_entities = entities;
            if skipped > 0 {
                src.ingest_notes.push(format!("跳过暂不支持的 {skipped} 个 DXF 图元（如 SPLINE/HATCH/INSERT，保留已提取主体几何）"));
            }
            src.ingest_notes.push("DXF 矢量图元按精确几何导入，无像素识别误差".to_string());
            let clues = extract_dxf_text_clues(&text);
            if !clues.is_empty() {
                src.ingest_notes.extend(clues);
                src.ingest_notes.push("DXF 文本线索仅供人工校审参考，未据此推断或新增几何".to_string());
            }
            return Ok(src);
        }

        if ext == "svg" || looks_like_svg(bytes) {
            let text = String::from_utf8(bytes.to_vec())
                .map_err(|e| CadEngineError::Decode(format!("SVG 不是 UTF-8: {e}")))?;
            let (entities, notes) = parse_svg(&text)?;
            src.mime = "image/svg+xml".into();
            src.source_kind = SourceKind::VectorExchange;
            src.vector_entities = entities;
            src.ingest_notes = notes;
            return Ok(src);
        }

        if ext == "pdf" || bytes.starts_with(b"%PDF") {
            src.mime = "application/pdf".into();
            src.source_kind = SourceKind::DesignDrawing;
            let vectors = extract_pdf_vectors(bytes);
            if !vectors.is_empty() {
                src.vector_entities = vectors;
                src.ingest_notes.push("从 PDF 内容流提取矢量路径并转换为毫米坐标".to_string());
            } else {
                src.ingest_notes.push(
                    "该 PDF 未提取到未压缩/Flate 矢量路径（可能是扫描图片型 PDF），请导出为 PNG 后走视觉识别，或使用 CAXA 原生 PDF 导入".into(),
                );
            }
            return Ok(src);
        }

        if ext == "png" || bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
            src.raster = Some(decode_png(bytes)?);
            src.source_kind = SourceKind::HandSketch;
            src.mime = "image/png".into();
            return Ok(src);
        }

        if ext == "bmp" || bytes.starts_with(b"BM") {
            src.raster = Some(decode_bmp(bytes)?);
            src.source_kind = SourceKind::HandSketch;
            src.mime = "image/bmp".into();
            return Ok(src);
        }

        if ext == "pgm" || bytes.starts_with(b"P5") || bytes.starts_with(b"P2") {
            src.raster = Some(decode_pgm(bytes)?);
            src.source_kind = SourceKind::HandSketch;
            src.mime = "image/x-portable-graymap".into();
            return Ok(src);
        }

        if ext == "jpg"
            || ext == "jpeg"
            || ext == "webp"
            || bytes.starts_with(&[0xFF, 0xD8, 0xFF])
            || (bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
        {
            let is_webp = ext == "webp"
                || (bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP");
            src.mime = if is_webp { "image/webp" } else { "image/jpeg" }.into();
            src.source_kind = SourceKind::HandSketch;
            src.raster = Some(decode_image_raster(bytes, if is_webp { "WebP" } else { "JPEG" })?);
            src.ingest_notes.push(format!(
                "{} 已离线解码为 8 位灰度图并进入本地确定性 CV（无需视觉大模型 API Key）",
                if is_webp { "WebP" } else { "JPEG" }
            ));
            return Ok(src);
        }

        if ext == "json" || (ext.is_empty() && looks_like_json(bytes)) || ext == "txt" {
            let text = String::from_utf8(bytes.to_vec())
                .map_err(|e| CadEngineError::Decode(format!("文本/JSON 不是 UTF-8: {e}")))?;
            src.text_hint = Some(text.clone());
            src.source_kind = SourceKind::ParametricTemplate;
            src.mime = if ext == "json" || text.trim_start().starts_with('{') {
                "application/json"
            } else {
                "text/plain"
            }
            .into();
            return Ok(src);
        }

        Err(CadEngineError::UnsupportedFormat(format!(
            "扩展名 .{ext} 或文件头无法识别；支持 dxf/svg/pdf/png/bmp/pgm/jpg/jpeg/webp/json/txt"
        )))
    }

    /// Base64 data URL for multimodal vision input (only for raster image formats).
    pub fn image_data_url(&self) -> Option<String> {
        use base64::Engine;
        if !self.mime.starts_with("image/") || self.raw_bytes.is_empty() {
            return None;
        }
        let b64 = base64::engine::general_purpose::STANDARD.encode(&self.raw_bytes);
        Some(format!("data:{};base64,{b64}", self.mime))
    }
}

fn looks_like_json(bytes: &[u8]) -> bool {
    let t = String::from_utf8_lossy(bytes);
    let t = t.trim_start();
    t.starts_with('{') || t.starts_with('[')
}

fn looks_like_svg(bytes: &[u8]) -> bool {
    let t = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]);
    let head = t.trim_start_matches('\u{feff}').trim_start();
    head.starts_with("<svg") || head.starts_with("<?xml") && head.contains("<svg")
}

fn check_raster_limits(width: u32, height: u32) -> Result<(), CadEngineError> {
    if width == 0 || height == 0 || width > MAX_RASTER_DIM || height > MAX_RASTER_DIM {
        return Err(CadEngineError::Decode(format!(
            "栅格尺寸 {width}×{height} 超出上限 {MAX_RASTER_DIM}"
        )));
    }
    if u64::from(width) * u64::from(height) > MAX_RASTER_PIXELS {
        return Err(CadEngineError::Decode(format!(
            "栅格像素数 {} 超出上限 {MAX_RASTER_PIXELS}，拒绝分配",
            u64::from(width) * u64::from(height)
        )));
    }
    Ok(())
}

/// Decode JPEG/WebP/BMP/PNG bytes offline with the `image` crate into 8-bit grayscale.
fn decode_image_raster(bytes: &[u8], label: &str) -> Result<RasterImage, CadEngineError> {
    if bytes.len() > MAX_RASTER_INPUT_BYTES {
        return Err(CadEngineError::Decode(format!(
            "{label} 文件 {} 字节超出上限 {MAX_RASTER_INPUT_BYTES}",
            bytes.len()
        )));
    }
    let (width, height) = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| CadEngineError::Decode(format!("{label} 格式探测失败: {e}")))?
        .into_dimensions()
        .map_err(|e| CadEngineError::Decode(format!("{label} 读取尺寸失败: {e}")))?;
    check_raster_limits(width, height)?;
    let decoded = image::load_from_memory(bytes)
        .map_err(|e| CadEngineError::Decode(format!("{label} 解码失败: {e}")))?;
    let luma = decoded.to_luma8();
    let (w, h) = luma.dimensions();
    Ok(RasterImage {
        width: w,
        height: h,
        gray: luma.into_raw(),
    })
}

fn mime_for_ext(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "bmp" => "image/bmp",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "dxf" => "application/dxf",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "json" => "application/json",
        _ => "application/octet-stream",
    }
}

fn map_layer_name(raw: &str) -> String {
    let up = raw.to_ascii_uppercase();
    if up.contains("CENTER") || raw.contains("中心") || up.contains("AXIS") || raw.contains("轴线") {
        domain_cad::LAYER_CENTER.to_string()
    } else if up.contains("HIDDEN") || up.contains("DASH") || raw.contains("虚线") {
        LAYER_HIDDEN.to_string()
    } else if up.contains("THIN") || raw.contains("细实") {
        LAYER_THIN.to_string()
    } else if up.contains("DIM") || raw.contains("标注") || raw.contains("尺寸") {
        domain_cad::LAYER_DIM.to_string()
    } else {
        LAYER_OUTLINE.to_string()
    }
}

/// Parse ASCII DXF group codes and extract common 2D entities from the `ENTITIES` section.
pub fn parse_dxf(source: &str) -> (Vec<Entity>, usize) {
    let lines: Vec<&str> = source.lines().collect();
    let mut pairs: Vec<(i32, String)> = Vec::with_capacity(lines.len() / 2);
    let mut i = 0;
    while i + 1 < lines.len() {
        let code = lines[i].trim().parse::<i32>().unwrap_or(-1);
        pairs.push((code, lines[i + 1].trim_end_matches('\r').to_string()));
        i += 2;
    }

    let mut in_entities = false;
    let mut entities = Vec::new();
    let mut skipped = 0usize;
    let mut idx = 0;

    while idx < pairs.len() {
        let (code, val) = &pairs[idx];
        if *code == 0 && val == "SECTION" {
            if let Some((2, name)) = pairs.get(idx + 1) {
                in_entities = name == "ENTITIES";
            }
            idx += 2;
            continue;
        }
        if *code == 0 && val == "ENDSEC" {
            in_entities = false;
            idx += 1;
            continue;
        }
        if !in_entities || *code != 0 {
            idx += 1;
            continue;
        }

        let kind = val.as_str();
        idx += 1;
        let start = idx;
        while idx < pairs.len() && pairs[idx].0 != 0 {
            idx += 1;
        }
        let group: &[(i32, String)] = &pairs[start..idx];
        let layer = group
            .iter()
            .find(|(c, _)| *c == 8)
            .map(|(_, v)| map_layer_name(v))
            .unwrap_or_else(|| LAYER_OUTLINE.to_string());
        let get_f = |c: i32| -> Option<f64> {
            group
                .iter()
                .find(|(gc, _)| *gc == c)
                .and_then(|(_, v)| v.parse::<f64>().ok())
        };
        let f_or = |c: i32, def: f64| get_f(c).unwrap_or(def);

        match kind {
            "LINE" => {
                entities.push(Entity::line(
                    Point2::new(f_or(10, 0.0), f_or(20, 0.0)),
                    Point2::new(f_or(11, 0.0), f_or(21, 0.0)),
                    &layer,
                ));
            }
            "CIRCLE" => {
                let r = f_or(40, 0.0);
                if r > 0.0 {
                    entities.push(Entity::circle(Point2::new(f_or(10, 0.0), f_or(20, 0.0)), r, &layer));
                }
            }
            "ARC" => {
                let r = f_or(40, 0.0);
                if r > 0.0 {
                    entities.push(Entity::Arc {
                        center: Point2::new(f_or(10, 0.0), f_or(20, 0.0)),
                        radius: r,
                        start_angle_deg: f_or(50, 0.0),
                        end_angle_deg: f_or(51, 90.0),
                        layer,
                    });
                }
            }
            "LWPOLYLINE" => {
                let flags = f_or(70, 0.0) as i64;
                let mut pts = Vec::new();
                let mut cur_x: Option<f64> = None;
                for (c, v) in group {
                    if *c == 10 {
                        if let Some(x) = cur_x.take() {
                            pts.push(Point2::new(x, 0.0));
                        }
                        cur_x = v.parse::<f64>().ok();
                    } else if *c == 20 {
                        if let (Some(x), Ok(y)) = (cur_x.take(), v.parse::<f64>()) {
                            pts.push(Point2::new(x, y));
                        }
                    }
                }
                if let Some(x) = cur_x.take() {
                    pts.push(Point2::new(x, 0.0));
                }
                if pts.len() >= 2 {
                    entities.push(Entity::Polyline {
                        points: pts,
                        closed: flags & 1 != 0,
                        layer,
                    });
                }
            }
            "POLYLINE" => {
                skipped += 1; // legacy heavy polyline rare in modern DXF; users have LWPOLYLINE
            }
            "TEXT" | "MTEXT" => {
                let pos = Point2::new(f_or(10, 0.0), f_or(20, 0.0));
                let h = f_or(40, 3.0).max(0.5);
                if let Some((_, raw)) = group.iter().find(|(c, _)| *c == 1) {
                    let clean = clean_mtext(raw);
                    if !clean.is_empty() {
                        entities.push(Entity::text(pos, h, clean, &layer));
                    }
                }
            }
            "POINT" | "INSERT" | "SPLINE" | "ELLIPSE" | "HATCH" | "SOLID" | "DIMENSION" => {
                skipped += 1;
            }
            _ => {}
        }
    }

    (entities, skipped)
}

fn clean_mtext(raw: &str) -> String {
    let mut s = String::with_capacity(raw.len());
    let mut depth_brace = 0usize;
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '{' {
            depth_brace += 1;
            i += 1;
            continue;
        }
        if ch == '}' {
            depth_brace = depth_brace.saturating_sub(1);
            i += 1;
            continue;
        }
        if ch == '\\' && i + 1 < chars.len() {
            if chars[i + 1] == 'P' || chars[i + 1] == 'n' {
                s.push(' ');
                i += 2;
                continue;
            }
            // Skip control code up to ';' if present (e.g. \fSimSun|b0|i0;)
            let mut j = i + 1;
            while j < chars.len() && chars[j] != ';' && j - i < 32 {
                j += 1;
            }
            if j < chars.len() && chars[j] == ';' {
                i = j + 1;
                continue;
            }
        }
        if depth_brace == 0 || ch.is_alphanumeric() || ch.is_whitespace() || ch == '-' || ch == '.' {
            s.push(ch);
        }
        i += 1;
    }
    s.trim().to_string()
}

/// Escape non-ASCII characters as DXF `\U+XXXX` codes so Chinese text survives GBK/UTF-8 codepage differences.
pub fn dxf_escape_text(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        if ch == '±' {
            out.push_str("%%p");
        } else if ch == 'Ø' || ch == '\u{2205}' {
            out.push_str("%%c");
        } else if ch.is_ascii() {
            out.push(ch);
        } else if (ch as u32) <= 0xFFFF {
            out.push_str(&format!("\\U+{:04X}", ch as u32));
        } else {
            // Surrogate pair encoding per DXF convention for supplementary planes.
            let v = ch as u32 - 0x10000;
            let hi = 0xD800 + (v >> 10);
            let lo = 0xDC00 + (v & 0x3FF);
            out.push_str(&format!("\\U+{hi:04X}\\U+{lo:04X}"));
        }
    }
    out
}

fn decode_png(bytes: &[u8]) -> Result<RasterImage, CadEngineError> {
    if bytes.len() > MAX_RASTER_INPUT_BYTES {
        return Err(CadEngineError::Decode("PNG 文件超出大小上限".into()));
    }
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder
        .read_info()
        .map_err(|e| CadEngineError::Decode(format!("PNG read_info failed: {e}")))?;
    check_raster_limits(reader.info().width, reader.info().height)?;
    let buf_size = reader
        .output_buffer_size()
        .ok_or_else(|| CadEngineError::Decode("PNG 尺寸超出可分配缓冲".into()))?;
    let mut buf = vec![0u8; buf_size];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| CadEngineError::Decode(format!("PNG next_frame failed: {e}")))?;
    let used = info.buffer_size();
    let data = &buf[..used];
    let (w, h) = (info.width, info.height);
    let channels = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => {
            return Err(CadEngineError::Decode("PNG Indexed 颜色未展开".into()));
        }
    };
    let mut gray = Vec::with_capacity((w * h) as usize);
    for px in data.chunks_exact(channels) {
        let v = match info.color_type {
            png::ColorType::Grayscale | png::ColorType::GrayscaleAlpha => px[0],
            png::ColorType::Rgb | png::ColorType::Rgba => {
                (0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32).round() as u8
            }
            png::ColorType::Indexed => 255,
        };
        gray.push(v);
    }
    Ok(RasterImage {
        width: w,
        height: h,
        gray,
    })
}

fn decode_bmp(bytes: &[u8]) -> Result<RasterImage, CadEngineError> {
    if bytes.len() > MAX_RASTER_INPUT_BYTES {
        return Err(CadEngineError::Decode("BMP 文件超出大小上限".into()));
    }
    if bytes.len() < 54 || &bytes[0..2] != b"BM" {
        return Err(CadEngineError::Decode("BMP 文件头不完整".into()));
    }
    let rd_u32 = |off: usize| u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
    let rd_i32 = |off: usize| i32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
    let rd_u16 = |off: usize| u16::from_le_bytes(bytes[off..off + 2].try_into().unwrap());
    let data_offset = rd_u32(10) as usize;
    let width = rd_i32(18).unsigned_abs();
    let height_signed = rd_i32(22);
    let top_down = height_signed < 0;
    let height = height_signed.unsigned_abs();
    let bpp = rd_u16(28);
    let compression = rd_u32(30);
    if compression != 0 {
        return Err(CadEngineError::Decode("仅支持无压缩 BMP".into()));
    }
    if !matches!(bpp, 8 | 24 | 32) {
        return Err(CadEngineError::Decode(format!("不支持 {bpp} bpp BMP，支持 8/24/32 位")));
    }
    let row_bytes = ((width as usize * bpp as usize + 31) / 32) * 4;
    check_raster_limits(width, height)?;
    if data_offset.saturating_add(row_bytes.saturating_mul(height as usize)) > bytes.len() {
        return Err(CadEngineError::Decode("BMP 像素数据截断".into()));
    }
    let mut gray = vec![0u8; (width * height) as usize];
    for r in 0..height as usize {
        let src_row = if top_down { r } else { height as usize - 1 - r };
        let base = data_offset + src_row * row_bytes;
        for x in 0..width as usize {
            let lum = match bpp {
                24 | 32 => {
                    let p = base + x * (bpp as usize / 8);
                    (0.299 * bytes[p + 2] as f32 + 0.587 * bytes[p + 1] as f32 + 0.114 * bytes[p] as f32)
                        .round() as u8
                }
                8 => {
                    let idx = bytes[base + x] as usize;
                    let pal = 14 + 40;
                    let off = pal + idx * 4;
                    if off + 3 < data_offset && off + 3 <= bytes.len() {
                        bytes[off + 2]
                    } else {
                        bytes[base + x]
                    }
                }
                _ => 255,
            };
            gray[r * width as usize + x] = lum;
        }
    }
    Ok(RasterImage { width, height, gray })
}

fn decode_pgm(bytes: &[u8]) -> Result<RasterImage, CadEngineError> {
    let mut pos = 0usize;
    let mut tokens = Vec::new();
    while tokens.len() < 4 && pos < bytes.len() {
        while pos < bytes.len() && (bytes[pos] as char).is_whitespace() {
            pos += 1;
        }
        if pos < bytes.len() && bytes[pos] == b'#' {
            while pos < bytes.len() && bytes[pos] != b'\n' {
                pos += 1;
            }
            continue;
        }
        let start = pos;
        while pos < bytes.len() && !(bytes[pos] as char).is_whitespace() {
            pos += 1;
        }
        if pos > start {
            tokens.push(String::from_utf8_lossy(&bytes[start..pos]).to_string());
        }
    }
    if tokens.len() < 4 || (tokens[0] != "P5" && tokens[0] != "P2") {
        return Err(CadEngineError::Decode("PGM 头非法".into()));
    }
    let w: u32 = tokens[1]
        .parse()
        .map_err(|_| CadEngineError::Decode("PGM width 非数字".into()))?;
    let h: u32 = tokens[2]
        .parse()
        .map_err(|_| CadEngineError::Decode("PGM height 非数字".into()))?;
    let maxv: u32 = tokens[3]
        .parse()
        .map_err(|_| CadEngineError::Decode("PGM maxval 非数字".into()))?;
    if maxv == 0 || maxv > 255 || w == 0 || h == 0 {
        return Err(CadEngineError::Decode("PGM 尺寸或 maxval 超限".into()));
    }
    pos += 1; // single whitespace separator after maxval
    check_raster_limits(w, h)?;
    let need = (w as usize).saturating_mul(h as usize);
    if tokens[0] == "P5" {
        if pos + need > bytes.len() {
            return Err(CadEngineError::Decode("PGM 像素数据不足".into()));
        }
        let mut gray = bytes[pos..pos + need].to_vec();
        if maxv != 255 {
            for g in &mut gray {
                *g = (*g as u32 * 255 / maxv) as u8;
            }
        }
        Ok(RasterImage { width: w, height: h, gray })
    } else {
        let rest = String::from_utf8_lossy(&bytes[pos..]);
        let mut gray = Vec::with_capacity(need);
        for tok in rest.split_whitespace() {
            if let Ok(v) = tok.parse::<u32>() {
                gray.push(((v.min(maxv)) * 255 / maxv) as u8);
            }
        }
        if gray.len() < need {
            return Err(CadEngineError::Decode("PGM ASCII 像素数量不足".into()));
        }
        gray.truncate(need);
        Ok(RasterImage { width: w, height: h, gray })
    }
}

#[derive(Debug, Clone, Copy)]
struct SvgView {
    /// Millimetres per SVG user unit along X.
    sx: f64,
    /// Millimetres per SVG user unit along Y.
    sy: f64,
    /// viewBox origin X in user units.
    vb_x: f64,
    /// viewBox origin Y in user units.
    vb_y: f64,
    /// viewBox width in user units.
    vb_w: f64,
    /// viewBox height in user units.
    vb_h: f64,
}

impl SvgView {
    /// Map an SVG user-space point (Y-down) into CAD millimetre space (Y-up).
    fn point(&self, frame: SvgFrame, x: f64, y: f64) -> Point2 {
        let ux = x * frame.kx + frame.tx;
        let uy = y * frame.ky + frame.ty;
        Point2::new(
            (ux - self.vb_x) * self.sx,
            (self.vb_y + self.vb_h - uy) * self.sy,
        )
    }

    /// Uniform millimetre scale used for circle radii and stroke widths.
    fn radius_scale(&self, frame: SvgFrame) -> f64 {
        ((self.sx * frame.kx).abs() + (self.sy * frame.ky).abs()) * 0.5
    }
}

#[derive(Debug, Clone, Copy)]
struct SvgFrame {
    tx: f64,
    ty: f64,
    kx: f64,
    ky: f64,
}

impl Default for SvgFrame {
    fn default() -> Self {
        Self {
            tx: 0.0,
            ty: 0.0,
            kx: 1.0,
            ky: 1.0,
        }
    }
}

struct SvgWalker {
    view: SvgView,
    entities: Vec<Entity>,
    notes: Vec<String>,
    skipped: usize,
    bg_rects: usize,
    flattened_curves: usize,
    unsupported_transform: bool,
}

/// Parse a leading SVG numeric value (ignoring an optional unit suffix).
fn svg_number(raw: Option<&str>) -> Option<f64> {
    let s = raw?.trim();
    let end = s
        .find(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | '+' | '-' | 'e' | 'E'))
        .unwrap_or(s.len());
    let v = s[..end].parse::<f64>().ok()?;
    v.is_finite().then_some(v)
}

/// Parse an SVG length into `(value, mm_per_unit)`.
fn svg_length(raw: &str) -> Option<(f64, f64)> {
    let s = raw.trim();
    let num = svg_number(Some(s))?;
    let unit = s
        .find(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | '+' | '-' | 'e' | 'E'))
        .map(|i| s[i..].trim().to_ascii_lowercase())
        .unwrap_or_default();
    let mm_per_unit = match unit.as_str() {
        "" => 1.0, // bare engineering SVG coordinates are treated as mm
        "mm" => 1.0,
        "cm" => 10.0,
        "in" => 25.4,
        "pt" => 25.4 / 72.0,
        "pc" => 25.4 / 6.0,
        "px" => 25.4 / 96.0,
        _ => return None,
    };
    Some((num, mm_per_unit))
}

fn parse_view_box(raw: &str) -> Option<(f64, f64, f64, f64)> {
    let nums: Vec<f64> = raw
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<f64>().ok())
        .take(4)
        .collect();
    if nums.len() == 4 && nums[2] > 0.0 && nums[3] > 0.0 && nums.iter().all(|v| v.is_finite()) {
        Some((nums[0], nums[1], nums[2], nums[3]))
    } else {
        None
    }
}

fn svg_view(root: Node<'_, '_>, notes: &mut Vec<String>) -> Result<SvgView, CadEngineError> {
    let vb = root.attribute("viewBox").and_then(parse_view_box);
    let w = root.attribute("width").and_then(svg_length);
    let h = root.attribute("height").and_then(svg_length);
    let (vb_x, vb_y, vb_w, vb_h, sx, sy) = match (vb, w, h) {
        (Some((vx, vy, vw, vh)), Some((wm, wu)), Some((hm, hu))) => {
            let sx = wm * wu / vw;
            let sy = hm * hu / vh;
            (vx, vy, vw, vh, sx, sy)
        }
        (Some((vx, vy, vw, vh)), Some((wm, wu)), None) => {
            let s = wm * wu / vw;
            (vx, vy, vw, vh, s, s)
        }
        (Some((vx, vy, vw, vh)), None, Some((hm, hu))) => {
            let s = hm * hu / vh;
            (vx, vy, vw, vh, s, s)
        }
        (Some((vx, vy, vw, vh)), None, None) => (vx, vy, vw, vh, 1.0, 1.0),
        (None, Some((wv, wu)), Some((hv, hu))) => (0.0, 0.0, wv, hv, wu, hu),
        (None, _, _) => {
            notes.push("SVG 未声明 viewBox/width/height，按 1 用户单位 = 1 mm 且 Y 轴翻转导入".into());
            (0.0, 0.0, 0.0, 0.0, 1.0, 1.0)
        }
    };
    if !sx.is_finite() || !sy.is_finite() || sx <= 0.0 || sy <= 0.0 || sx > 10_000.0 || sy > 10_000.0 {
        return Err(CadEngineError::Decode("SVG viewBox/尺寸比例非法".into()));
    }
    notes.push(format!(
        "SVG 矢量图元按毫米精确导入（viewBox 归一化 {sx:.4}×{sy:.4} mm/单位，Y 轴翻转）；曲线按折线近似，未支持 CSS 样式表/渐变/嵌入位图"
    ));
    Ok(SvgView {
        sx,
        sy,
        vb_x,
        vb_y,
        vb_w,
        vb_h,
    })
}

fn svg_layer(node: Node<'_, '_>, stroke_width_mm: f64) -> String {
    for attr in ["data-layer", "class", "id"] {
        if let Some(raw) = node.attribute(attr) {
            let tokens: Vec<&str> = raw
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .filter(|s| !s.is_empty())
                .collect();
            if let Some(tok) = tokens.iter().find(|t| {
                matches!(
                    t.to_ascii_uppercase().as_str(),
                    "OUTLINE" | "THIN" | "CENTER" | "HIDDEN" | "DIM" | "FRAME" | "TITLE"
                )
            }) {
                return map_layer_name(tok);
            }
            let up = raw.to_ascii_uppercase();
            if up.contains("CENTER")
                || up.contains("HIDDEN")
                || up.contains("DASH")
                || up.contains("中心")
                || up.contains("虚线")
                || up.contains("THIN")
                || up.contains("细实")
                || up.contains("DIM")
                || up.contains("尺寸")
                || up.contains("标注")
            {
                return map_layer_name(raw);
            }
        }
    }
    if stroke_width_mm > 0.0 && stroke_width_mm <= 0.3 {
        LAYER_THIN.to_string()
    } else {
        LAYER_OUTLINE.to_string()
    }
}

fn parse_svg_frame(raw: Option<&str>, notes: &mut bool) -> Option<SvgFrame> {
    let raw = raw?;
    let mut frame = SvgFrame {
        kx: 1.0,
        ky: 1.0,
        ..SvgFrame::default()
    };
    let mut matched = false;
    let re = transform_regex();
    for caps in re.captures_iter(raw) {
        let op = caps.get(1)?.as_str().to_ascii_lowercase();
        let args: Vec<f64> = caps
            .get(2)
            .map(|m| {
                m.as_str()
                    .split(|c: char| c.is_whitespace() || c == ',')
                    .filter(|s| !s.is_empty())
                    .filter_map(|s| s.parse::<f64>().ok())
                    .collect()
            })
            .unwrap_or_default();
        match (op.as_str(), args.first().copied(), args.get(1).copied()) {
            ("translate", Some(dx), dy) => {
                frame.tx += dx;
                frame.ty += dy.unwrap_or(0.0);
                matched = true;
            }
            ("scale", Some(sx), sy) => {
                frame.kx *= sx;
                frame.ky *= sy.unwrap_or(sx);
                matched = true;
            }
            _ => {}
        }
    }
    if !matched && !raw.trim().is_empty() {
        *notes = true;
    }
    Some(frame)
}

fn transform_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(translate|scale)\s*\(([^)]*)\)").expect("valid SVG transform regex")
    })
}

fn compose_frame(parent: SvgFrame, extra: SvgFrame) -> SvgFrame {
    SvgFrame {
        tx: parent.tx + extra.tx * parent.kx,
        ty: parent.ty + extra.ty * parent.ky,
        kx: parent.kx * extra.kx,
        ky: parent.ky * extra.ky,
    }
}

fn walk_svg_node(node: Node<'_, '_>, frame: SvgFrame, w: &mut SvgWalker) {
    let local = node.tag_name().name();
    let extra = parse_svg_frame(node.attribute("transform"), &mut w.unsupported_transform)
        .unwrap_or_default();
    let frame = compose_frame(frame, extra);
    let stroke_width = svg_number(node.attribute("stroke-width"))
        .unwrap_or(0.0)
        * w.view.radius_scale(frame);
    let layer = svg_layer(node, stroke_width);

    match local {
        "g" | "svg" | "a" => {
            for child in node.children().filter(|n| n.is_element()) {
                walk_svg_node(child, frame, w);
            }
        }
        "line" => {
            if let (Some(x1), Some(y1), Some(x2), Some(y2)) = (
                svg_number(node.attribute("x1")),
                svg_number(node.attribute("y1")),
                svg_number(node.attribute("x2")),
                svg_number(node.attribute("y2")),
            ) {
                let a = w.view.point(frame, x1, y1);
                let b = w.view.point(frame, x2, y2);
                if a.distance_to(b) > 1e-6 {
                    w.entities.push(Entity::line(a, b, &layer));
                }
            } else {
                w.skipped += 1;
            }
        }
        "circle" => {
            if let (Some(cx), Some(cy), Some(r)) = (
                svg_number(node.attribute("cx")),
                svg_number(node.attribute("cy")),
                svg_number(node.attribute("r")),
            ) {
                let radius = r * w.view.radius_scale(frame);
                if radius > 1e-6 {
                    w.entities.push(Entity::circle(
                        w.view.point(frame, cx, cy),
                        radius,
                        &layer,
                    ));
                }
            } else {
                w.skipped += 1;
            }
        }
        "rect" => {
            let x = svg_number(node.attribute("x")).unwrap_or(0.0);
            let y = svg_number(node.attribute("y")).unwrap_or(0.0);
            let rw = svg_number(node.attribute("width")).unwrap_or(0.0);
            let rh = svg_number(node.attribute("height")).unwrap_or(0.0);
            if rw <= 0.0 || rh <= 0.0 {
                w.skipped += 1;
                return;
            }
            let fill = node.attribute("fill").unwrap_or("none").trim();
            let stroke = node.attribute("stroke").unwrap_or("none").trim();
            let covers_canvas = w.view.vb_w > 0.0
                && w.view.vb_h > 0.0
                && x <= w.view.vb_x + 0.5
                && y <= w.view.vb_y + 0.5
                && x + rw >= w.view.vb_x + w.view.vb_w - 0.5
                && y + rh >= w.view.vb_y + w.view.vb_h - 0.5;
            if covers_canvas && fill != "none" && (stroke == "none" || stroke.is_empty()) {
                w.bg_rects += 1;
                return;
            }
            let pts = vec![
                w.view.point(frame, x, y),
                w.view.point(frame, x + rw, y),
                w.view.point(frame, x + rw, y + rh),
                w.view.point(frame, x, y + rh),
            ];
            w.entities.push(Entity::Polyline {
                points: pts,
                closed: true,
                layer,
            });
        }
        "polyline" | "polygon" => {
            if let Some(raw) = node.attribute("points") {
                let nums: Vec<f64> = raw
                    .split(|c: char| c.is_whitespace() || c == ',')
                    .filter(|s| !s.is_empty())
                    .filter_map(|s| s.parse::<f64>().ok())
                    .collect();
                let pts: Vec<Point2> = nums
                    .chunks_exact(2)
                    .map(|p| w.view.point(frame, p[0], p[1]))
                    .collect();
                if pts.len() >= 2 {
                    w.entities.push(Entity::Polyline {
                        points: pts,
                        closed: local == "polygon",
                        layer,
                    });
                } else {
                    w.skipped += 1;
                }
            } else {
                w.skipped += 1;
            }
        }
        "path" => {
            if let Some(d) = node.attribute("d") {
                parse_svg_path(d, frame, &layer, w);
            } else {
                w.skipped += 1;
            }
        }
        "defs" | "clipPath" | "mask" | "metadata" | "title" | "desc" | "style" => {}
        _ => w.skipped += 1,
    }
}

#[derive(Debug, Clone, Copy)]
enum PathToken {
    Cmd(char),
    Num(f64),
}

fn tokenize_svg_path(d: &str) -> Vec<PathToken> {
    let bytes = d.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let ch = bytes[i] as char;
        if ch.is_ascii_alphabetic() {
            tokens.push(PathToken::Cmd(ch));
            i += 1;
        } else if ch.is_ascii_digit() || matches!(ch, '.' | '+' | '-') {
            let start = i;
            while i < bytes.len() {
                let c = bytes[i] as char;
                if c.is_ascii_digit() || matches!(c, '.' | '+' | '-' | 'e' | 'E') {
                    i += 1;
                } else {
                    break;
                }
            }
            if let Ok(v) = d[start..i].parse::<f64>() {
                tokens.push(PathToken::Num(v));
            } else {
                i = start + 1;
            }
        } else {
            i += 1;
        }
    }
    tokens
}

fn path_flush(subpath: &mut Vec<Point2>, closed: bool, layer: &str, entities: &mut Vec<Entity>) {
    if subpath.len() >= 2 {
        if subpath.len() == 2 && !closed {
            entities.push(Entity::line(subpath[0], subpath[1], layer));
        } else {
            entities.push(Entity::Polyline {
                points: std::mem::take(subpath),
                closed,
                layer: layer.to_string(),
            });
        }
    }
    subpath.clear();
}

fn path_push(
    view: SvgView,
    frame: SvgFrame,
    x: f64,
    y: f64,
    pos: &mut (f64, f64),
    subpath: &mut Vec<Point2>,
) {
    *pos = (x, y);
    subpath.push(view.point(frame, x, y));
}

fn flatten_cubic(
    p0: (f64, f64),
    p1: (f64, f64),
    p2: (f64, f64),
    p3: (f64, f64),
    view: SvgView,
    frame: SvgFrame,
    steps: usize,
    subpath: &mut Vec<Point2>,
) {
    for i in 1..=steps {
        let t = i as f64 / steps as f64;
        let u = 1.0 - t;
        let x = u * u * u * p0.0 + 3.0 * u * u * t * p1.0 + 3.0 * u * t * t * p2.0 + t * t * t * p3.0;
        let y = u * u * u * p0.1 + 3.0 * u * u * t * p1.1 + 3.0 * u * t * t * p2.1 + t * t * t * p3.1;
        subpath.push(view.point(frame, x, y));
    }
}

fn flatten_quad(
    p0: (f64, f64),
    p1: (f64, f64),
    p2: (f64, f64),
    view: SvgView,
    frame: SvgFrame,
    steps: usize,
    subpath: &mut Vec<Point2>,
) {
    for i in 1..=steps {
        let t = i as f64 / steps as f64;
        let u = 1.0 - t;
        let x = u * u * p0.0 + 2.0 * u * t * p1.0 + t * t * p2.0;
        let y = u * u * p0.1 + 2.0 * u * t * p1.1 + t * t * p2.1;
        subpath.push(view.point(frame, x, y));
    }
}

/// Parse an SVG `d` path attribute into CAD line/polyline entities.
fn parse_svg_path(d: &str, frame: SvgFrame, layer: &str, w: &mut SvgWalker) {
    let tokens = tokenize_svg_path(d);
    let view = w.view;
    let mut idx = 0usize;
    let mut cmd: Option<char> = None;
    let mut pos = (0.0_f64, 0.0_f64);
    let mut start = (0.0_f64, 0.0_f64);
    let mut last_ctrl: Option<(f64, f64)> = None;
    let mut subpath: Vec<Point2> = Vec::new();

    while idx < tokens.len() {
        if let PathToken::Cmd(c) = tokens[idx] {
            idx += 1;
            if matches!(c, 'Z' | 'z') {
                path_flush(&mut subpath, true, layer, &mut w.entities);
                pos = start;
                cmd = None;
                last_ctrl = None;
                continue;
            }
            cmd = Some(c);
            if matches!(c, 'M' | 'm') {
                path_flush(&mut subpath, false, layer, &mut w.entities);
                last_ctrl = None;
            }
        }
        let Some(c) = cmd else {
            idx += 1;
            continue;
        };
        if !matches!(
            c.to_ascii_uppercase(),
            'M' | 'L' | 'H' | 'V' | 'C' | 'S' | 'Q' | 'T' | 'A'
        ) {
            w.skipped += 1;
            cmd = None;
            idx += 1;
            continue;
        }
        let take = |n: usize, idx: &mut usize| -> Option<Vec<f64>> {
            if *idx + n > tokens.len() {
                return None;
            }
            let mut vals = Vec::with_capacity(n);
            for t in &tokens[*idx..*idx + n] {
                match *t {
                    PathToken::Num(v) => vals.push(v),
                    PathToken::Cmd(_) => return None,
                }
            }
            *idx += n;
            Some(vals)
        };
        let rel = c.is_ascii_lowercase();
        let base = if rel { pos } else { (0.0, 0.0) };
        let up = c.to_ascii_uppercase();
        let n = match up {
            'M' | 'L' | 'T' => 2,
            'H' | 'V' => 1,
            'Q' | 'S' => 4,
            'C' => 6,
            'A' => 7,
            _ => 0,
        };
        let Some(v) = take(n, &mut idx) else {
            cmd = None;
            continue;
        };
        match up {
            'M' | 'L' => {
                let x = v[0] + base.0;
                let y = v[1] + base.1;
                if up == 'M' {
                    start = (x, y);
                    cmd = Some(if rel { 'l' } else { 'L' });
                }
                path_push(view, frame, x, y, &mut pos, &mut subpath);
                last_ctrl = None;
            }
            'H' => {
                path_push(view, frame, v[0] + base.0, pos.1, &mut pos, &mut subpath);
                last_ctrl = None;
            }
            'V' => {
                path_push(view, frame, pos.0, v[0] + base.1, &mut pos, &mut subpath);
                last_ctrl = None;
            }
            'C' | 'S' => {
                let (p1, p2, p3) = if up == 'C' {
                    (
                        (v[0] + base.0, v[1] + base.1),
                        (v[2] + base.0, v[3] + base.1),
                        (v[4] + base.0, v[5] + base.1),
                    )
                } else {
                    let reflected = last_ctrl
                        .map(|(cx, cy)| (2.0 * pos.0 - cx, 2.0 * pos.1 - cy))
                        .unwrap_or(pos);
                    (
                        reflected,
                        (v[0] + base.0, v[1] + base.1),
                        (v[2] + base.0, v[3] + base.1),
                    )
                };
                flatten_cubic(pos, p1, p2, p3, view, frame, 12, &mut subpath);
                pos = p3;
                last_ctrl = Some(p2);
                w.flattened_curves += 1;
            }
            'Q' | 'T' => {
                let q = if up == 'Q' {
                    (v[0] + base.0, v[1] + base.1)
                } else {
                    last_ctrl
                        .map(|(cx, cy)| (2.0 * pos.0 - cx, 2.0 * pos.1 - cy))
                        .unwrap_or(pos)
                };
                let p = if up == 'Q' {
                    (v[2] + base.0, v[3] + base.1)
                } else {
                    (v[0] + base.0, v[1] + base.1)
                };
                flatten_quad(pos, q, p, view, frame, 10, &mut subpath);
                pos = p;
                last_ctrl = Some(q);
                w.flattened_curves += 1;
            }
            'A' => {
                w.skipped += 1;
                last_ctrl = None;
            }
            _ => {}
        }
    }
    path_flush(&mut subpath, false, layer, &mut w.entities);
}

/// Parse an SVG vector document into millimetre CAD entities and parsing fidelity notes.
pub fn parse_svg(text: &str) -> Result<(Vec<Entity>, Vec<String>), CadEngineError> {
    let doc = Document::parse(text)
        .map_err(|e| CadEngineError::Decode(format!("SVG XML 解析失败: {e}")))?;
    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        return Err(CadEngineError::Decode(format!(
            "SVG 根元素应为 <svg>，实际为 <{}>",
            root.tag_name().name()
        )));
    }
    let mut notes = Vec::new();
    let view = svg_view(root, &mut notes)?;
    let mut walker = SvgWalker {
        view,
        entities: Vec::new(),
        notes,
        skipped: 0,
        bg_rects: 0,
        flattened_curves: 0,
        unsupported_transform: false,
    };
    walk_svg_node(root, SvgFrame::default(), &mut walker);
    if walker.entities.is_empty() {
        return Err(CadEngineError::Decode(
            "SVG 中未解析到受支持的矢量图元（支持 line/circle/rect/path/polyline/polygon）".into(),
        ));
    }
    if walker.skipped > 0 {
        walker.notes.push(format!(
            "跳过 {} 个暂不支持的 SVG 元素或路径指令（如 text/image/use/arc）",
            walker.skipped
        ));
    }
    if walker.bg_rects > 0 {
        walker
            .notes
            .push(format!("跳过 {} 个纸张背景矩形", walker.bg_rects));
    }
    if walker.flattened_curves > 0 {
        walker.notes.push(format!(
            "将 {} 段二次/三次贝塞尔曲线离散为折线",
            walker.flattened_curves
        ));
    }
    if walker.unsupported_transform {
        walker
            .notes
            .push("忽略部分 SVG transform 指令（仅支持 translate/scale）".into());
    }
    Ok((walker.entities, walker.notes))
}

/// Extract concise diagnostic dimension/tolerance/fit clues from DXF `TEXT`/`MTEXT` values.
///
/// Returned strings are notes for human review only; they never create or modify geometry.
pub fn extract_dxf_text_clues(source: &str) -> Vec<String> {
    let lines: Vec<&str> = source.lines().collect();
    let mut pairs: Vec<(i32, String)> = Vec::with_capacity(lines.len() / 2);
    let mut i = 0;
    while i + 1 < lines.len() {
        let code = lines[i].trim().parse::<i32>().unwrap_or(-1);
        pairs.push((code, lines[i + 1].trim_end_matches('\r').to_string()));
        i += 2;
    }
    let mut in_entities = false;
    let mut idx = 0;
    let mut clues = Vec::new();
    let mut seen = std::collections::BTreeSet::new();

    let re_dia = Regex::new(r"(?:%%c|Ø|⌀|Φ|φ)\s*(\d+(?:\.\d+)?)").expect("valid regex");
    let re_rad = Regex::new(r"(?:^|[^A-Za-z0-9])R\s*(\d+(?:\.\d+)?)").expect("valid regex");
    let re_tol_sym = Regex::new(r"(?:±|%%p)\s*(\d+(?:\.\d+)?)").expect("valid regex");
    let re_tol_uni = Regex::new(r"([+-]\d+(?:\.\d+)?)\s*/\s*([+-]\d+(?:\.\d+)?)").expect("valid regex");
    let re_fit = Regex::new(r"(?:^|[^A-Za-z0-9])([A-Za-z]\d{1,2}\s*/\s*[A-Za-z]\d{1,2})(?:[^A-Za-z0-9]|$)")
        .expect("valid regex");
    let re_num = Regex::new(r"(?:^|[^0-9.+-])(\d+(?:\.\d+)?)(?:[^0-9.]|$)").expect("valid regex");

    while idx < pairs.len() {
        let (code, val) = &pairs[idx];
        if *code == 0 && val == "SECTION" {
            if let Some((2, name)) = pairs.get(idx + 1) {
                in_entities = name == "ENTITIES";
            }
            idx += 2;
            continue;
        }
        if *code == 0 && val == "ENDSEC" {
            in_entities = false;
            idx += 1;
            continue;
        }
        if !in_entities || *code != 0 || !matches!(val.as_str(), "TEXT" | "MTEXT") {
            idx += 1;
            continue;
        }
        idx += 1;
        let start = idx;
        while idx < pairs.len() && pairs[idx].0 != 0 {
            idx += 1;
        }
        let mut raw = String::new();
        for (gc, v) in &pairs[start..idx] {
            if *gc == 3 || *gc == 1 {
                raw.push_str(v);
            }
        }
        let decoded = decode_dxf_text_escapes(&raw);
        let snippet: String = decoded.chars().take(48).collect();
        let mut found: Vec<String> = Vec::new();
        for caps in re_dia.captures_iter(&decoded) {
            found.push(format!("直径 Ø{}", &caps[1]));
        }
        for caps in re_rad.captures_iter(&decoded) {
            found.push(format!("半径 R{}", &caps[1]));
        }
        for caps in re_tol_sym.captures_iter(&decoded) {
            found.push(format!("对称公差 ±{}", &caps[1]));
        }
        for caps in re_tol_uni.captures_iter(&decoded) {
            found.push(format!("单向公差 {}/{}", &caps[1], &caps[2]));
        }
        for caps in re_fit.captures_iter(&decoded) {
            found.push(format!("配合 {}", caps[1].trim()));
        }
        for caps in re_num.captures_iter(&decoded) {
            if let Ok(v) = caps[1].parse::<f64>() {
                if v >= 1.0 && v <= 10_000.0 {
                    found.push(format!("尺寸 {}", &caps[1]));
                }
            }
        }
        for clue in found {
            if clues.len() >= MAX_DXF_TEXT_CLUES {
                return clues;
            }
            let entry = format!("DXF 文本线索：{clue}（来自 \"{snippet}\"）");
            if seen.insert(entry.clone()) {
                clues.push(entry);
            }
        }
    }
    clues
}

fn decode_dxf_text_escapes(raw: &str) -> String {
    let normalized = raw
        .replace("%%p", "±")
        .replace("%%P", "±")
        .replace("%%c", "Ø")
        .replace("%%C", "Ø")
        .replace("%%d", "°")
        .replace("%%D", "°");
    let re = Regex::new(r"\\U\+([0-9A-Fa-f]{4})").expect("valid regex");
    let mut out = String::with_capacity(normalized.len());
    let mut last = 0;
    for caps in re.captures_iter(&normalized) {
        let m = caps.get(0).expect("capture 0");
        out.push_str(&normalized[last..m.start()]);
        if let Ok(code) = u32::from_str_radix(&caps[1], 16) {
            if let Some(ch) = char::from_u32(code) {
                out.push(ch);
            }
        }
        last = m.end();
    }
    out.push_str(&normalized[last..]);
    out
}

/// Extract vector geometry from Flate-compressed or raw PDF page content streams.
pub fn extract_pdf_vectors(bytes: &[u8]) -> Vec<Entity> {
    let page_h_pt = find_media_box_height(bytes).unwrap_or(842.0);
    let text = String::from_utf8_lossy(bytes);
    let mut entities = Vec::new();
    let mut search_from = 0usize;
    while let Some(rel) = text[search_from..].find("stream") {
        let s_pos = search_from + rel + 5;
        let after = if text[s_pos..].starts_with("\r\n") {
            s_pos + 2
        } else if text[s_pos..].starts_with('\n') || text[s_pos..].starts_with('\r') {
            s_pos + 1
        } else {
            s_pos
        };
        let Some(end_rel) = text[after..].find("endstream") else {
            break;
        };
        let raw_stream = text[after..after + end_rel].as_bytes();
        let dict_header = &text[search_from..s_pos];
        let mut decoded = None;
        if dict_header.contains("FlateDecode") {
            let mut out = Vec::new();
            if let Ok(n) = ZlibDecoder::new(raw_stream).read_to_end(&mut out) {
                if n > 0 {
                    decoded = Some(out);
                }
            }
        } else {
            decoded = Some(raw_stream.to_vec());
        }
        if let Some(buf) = decoded {
            if let Ok(content) = String::from_utf8(buf) {
                if content.contains('m') || content.contains(" re") {
                    let ents = parse_pdf_content_ops(&content, page_h_pt);
                    entities.extend(ents);
                }
            }
        }
        search_from = after + end_rel + 9;
    }
    entities
}

fn find_media_box_height(bytes: &[u8]) -> Option<f64> {
    let text = String::from_utf8_lossy(bytes);
    let pos = text.find("/MediaBox")?;
    let sub = &text[pos..(pos + 120).min(text.len())];
    let lb = sub.find('[')?;
    let rb = sub.find(']')?;
    let nums: Vec<f64> = sub[lb + 1..rb]
        .split_whitespace()
        .filter_map(|s| s.parse::<f64>().ok())
        .collect();
    if nums.len() >= 4 {
        Some(nums[3] - nums[1])
    } else {
        None
    }
}

fn parse_pdf_content_ops(content: &str, page_h_pt: f64) -> Vec<Entity> {
    const PT_TO_MM: f64 = 0.352_777_778;
    let to_paper = |x: f64, y: f64| Point2::new(x * PT_TO_MM, (page_h_pt - y) * PT_TO_MM);
    let mut tokens = Vec::new();
    for tok in content.split_whitespace() {
        let clean: &str = tok.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | '<' | '>'));
        if !clean.is_empty() {
            tokens.push(clean.to_string());
        }
    }
    let mut nums: Vec<f64> = Vec::new();
    let mut subpath: Vec<Point2> = Vec::new();
    let mut current = Point2::new(0.0, 0.0);
    let mut entities = Vec::new();

    let flush = |subpath: &mut Vec<Point2>, closed: bool, entities: &mut Vec<Entity>| {
        if subpath.len() >= 2 {
            if subpath.len() == 2 {
                entities.push(Entity::line(subpath[0], subpath[1], LAYER_OUTLINE));
            } else {
                entities.push(Entity::Polyline {
                    points: std::mem::take(subpath),
                    closed,
                    layer: LAYER_OUTLINE.to_string(),
                });
            }
        }
        subpath.clear();
    };

    for t in &tokens {
        if let Ok(v) = t.parse::<f64>() {
            nums.push(v);
            continue;
        }
        match t.as_str() {
            "m" if nums.len() >= 2 => {
                flush(&mut subpath, false, &mut entities);
                let y = nums.pop().unwrap();
                let x = nums.pop().unwrap();
                current = to_paper(x, y);
                subpath.push(current);
            }
            "l" if nums.len() >= 2 => {
                let y = nums.pop().unwrap();
                let x = nums.pop().unwrap();
                current = to_paper(x, y);
                subpath.push(current);
            }
            "c" if nums.len() >= 6 => {
                let y3 = nums.pop().unwrap();
                let x3 = nums.pop().unwrap();
                let y2 = nums.pop().unwrap();
                let x2 = nums.pop().unwrap();
                let y1 = nums.pop().unwrap();
                let x1 = nums.pop().unwrap();
                let p0 = current;
                let p1 = to_paper(x1, y1);
                let p2 = to_paper(x2, y2);
                let p3 = to_paper(x3, y3);
                for i in 1..=12 {
                    let u = i as f64 / 12.0;
                    let v = 1.0 - u;
                    let bx = v * v * v * p0.x
                        + 3.0 * v * v * u * p1.x
                        + 3.0 * v * u * u * p2.x
                        + u * u * u * p3.x;
                    let by = v * v * v * p0.y
                        + 3.0 * v * v * u * p1.y
                        + 3.0 * v * u * u * p2.y
                        + u * u * u * p3.y;
                    subpath.push(Point2::new(bx, by));
                }
                current = p3;
            }
            "re" if nums.len() >= 4 => {
                flush(&mut subpath, false, &mut entities);
                let h = nums.pop().unwrap();
                let w = nums.pop().unwrap();
                let y = nums.pop().unwrap();
                let x = nums.pop().unwrap();
                let a = to_paper(x, y);
                let b = to_paper(x + w, y);
                let c = to_paper(x + w, y + h);
                let d = to_paper(x, y + h);
                entities.push(Entity::Polyline {
                    points: vec![a, b, c, d],
                    closed: true,
                    layer: LAYER_OUTLINE.to_string(),
                });
            }
            "h" => {
                if subpath.len() > 2 {
                    // mark closure via duplicate first point removal + closed flush at next paint op
                }
            }
            "S" | "s" => {
                let closed = t == "s";
                flush(&mut subpath, closed, &mut entities);
            }
            "f" | "f*" | "B" | "b" => {
                flush(&mut subpath, true, &mut entities);
            }
            "n" => {
                subpath.clear();
            }
            _ => {
                if t.len() <= 4 {
                    nums.clear();
                }
            }
        }
        if nums.len() > 64 {
            nums.clear();
        }
    }
    flush(&mut subpath, false, &mut entities);
    entities
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bmp_and_pgm_and_dxf_parsers_work() {
        // PGM round-trip through ingest_bytes
        let pgm = b"P5\n4 2\n255\n\x00\x40\x80\xff\x10\x20\x30\x40";
        let s = IngestedSource::from_bytes("sample.pgm", pgm).unwrap();
        let r = s.raster.unwrap();
        assert_eq!((r.width, r.height), (4, 2));
        assert_eq!(r.gray[3], 255);

        let dxf = "0\nSECTION\n2\nENTITIES\n0\nLINE\n8\nOUTLINE\n10\n0\n20\n0\n11\n100\n21\n0\n0\nCIRCLE\n8\n中心线层\n10\n50\n20\n30\n40\n12.5\n0\nENDSEC\n0\nEOF\n";
        let (ents, skipped) = parse_dxf(dxf);
        assert_eq!(skipped, 0);
        assert_eq!(ents.len(), 2);
        assert_eq!(ents[1].layer(), domain_cad::LAYER_CENTER);
        assert_eq!(dxf_escape_text("孔Ø10±0.1"), "\\U+5B54%%c10%%p0.1");
    }

    #[test]
    fn png_roundtrip_grayscale() {
        let img = RasterImage {
            width: 8,
            height: 4,
            gray: (0..32).map(|i| (i * 7) as u8).collect(),
        };
        let png = img.to_png_bytes().unwrap();
        let s = IngestedSource::from_bytes("t.png", &png).unwrap();
        let decoded = s.raster.unwrap();
        assert_eq!(decoded.gray, img.gray);
    }
}
