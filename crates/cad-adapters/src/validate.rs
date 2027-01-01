//! Shared validation helpers used by both CAXA and PLM contracts.

use crate::error::AdapterError;
use std::collections::BTreeSet;

/// Validate a drawing number for safe use in file stems and generated VBScript.
pub(crate) fn validate_drawing_number(value: &str) -> Result<(), AdapterError> {
    let ok = !value.is_empty()
        && value.len() <= 64
        && value == value.trim()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && !value.starts_with('.')
        && !value.ends_with('.')
        && !value.contains("..")
        && value.bytes().any(|b| b.is_ascii_alphanumeric());
    if ok {
        Ok(())
    } else {
        Err(AdapterError::InvalidDrawingNumber(value.to_string()))
    }
}

/// Validate an ASCII CAD layer name before interpolating it into VBScript.
pub(crate) fn validate_layer_name(value: &str) -> Result<(), AdapterError> {
    let ok = !value.is_empty()
        && value.len() <= 48
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        && value.bytes().any(|b| b.is_ascii_alphanumeric());
    if ok {
        Ok(())
    } else {
        Err(AdapterError::InvalidLayer(value.to_string()))
    }
}

/// Reject non-finite floating-point values before emitting numeric literals.
pub(crate) fn require_finite(value: f64, context: &str) -> Result<(), AdapterError> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(AdapterError::InvalidNumericValue(format!(
            "{context} must be finite"
        )))
    }
}

/// Reject control characters that cannot be represented safely in VBScript text.
pub(crate) fn require_no_control_chars(value: &str, context: &str) -> Result<(), AdapterError> {
    if value
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
    {
        return Err(AdapterError::UnsafeScriptText(context.to_string()));
    }
    Ok(())
}

/// Render an escaped VBScript string expression (including surrounding quotes).
///
/// `"` becomes `""`, `\` becomes `\\`, and line breaks become `vbCrLf` / `vbCr`
/// concatenations so that user text can never terminate a literal and inject code.
pub(crate) fn vbs_string_expr(value: &str) -> Result<String, AdapterError> {
    require_no_control_chars(value, "control character in VBScript string literal")?;
    let mut segments = vec![String::new()];
    let mut breaks: Vec<&'static str> = Vec::new();
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                    breaks.push(" & vbCrLf & ");
                } else {
                    breaks.push(" & vbCr & ");
                }
                segments.push(String::new());
            }
            '\n' => {
                breaks.push(" & vbCrLf & ");
                segments.push(String::new());
            }
            '"' => segments.last_mut().unwrap().push_str("\"\""),
            '\\' => segments.last_mut().unwrap().push_str("\\\\"),
            other => segments.last_mut().unwrap().push(other),
        }
    }
    let mut out = String::new();
    for (idx, seg) in segments.iter().enumerate() {
        if idx > 0 {
            out.push_str(breaks[idx - 1]);
        }
        out.push('"');
        out.push_str(seg);
        out.push('"');
    }
    Ok(out)
}

/// Render one safe single-line VBScript comment (no embedded line breaks).
pub(crate) fn vbs_comment_line(value: &str) -> Result<String, AdapterError> {
    require_no_control_chars(value, "control character in VBScript comment")?;
    let flat = value.replace('\r', " ").replace('\n', " ");
    Ok(format!("' {flat}"))
}

/// Validate that a layer table is well-formed and that every entity uses a declared layer.
pub(crate) fn validate_layers(
    drawing: &domain_cad::CadDrawing,
) -> Result<BTreeSet<String>, AdapterError> {
    if drawing.layers.is_empty() {
        return Err(AdapterError::InvalidLayer("layer table is empty".to_string()));
    }
    let mut known = BTreeSet::new();
    for layer in &drawing.layers {
        validate_layer_name(&layer.name)?;
        if !known.insert(layer.name.clone()) {
            return Err(AdapterError::InvalidLayer(format!(
                "duplicate layer `{}`",
                layer.name
            )));
        }
        require_finite(layer.lineweight_mm, "layer.lineweight_mm")?;
    }
    for entity in &drawing.entities {
        if !known.contains(entity.layer()) {
            return Err(AdapterError::InvalidLayer(format!(
                "entity references undeclared layer `{}`",
                entity.layer()
            )));
        }
    }
    Ok(known)
}
