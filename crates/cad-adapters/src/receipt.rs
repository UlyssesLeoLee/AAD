//! PLM delivery receipt parsing and SHA-256 format validation.

use crate::error::AdapterError;
use crate::validate::validate_drawing_number;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Receipt produced by an enterprise-side PLM adapter after importing an AAD package.
///
/// This struct validates format only: parsing a receipt does not mean that any
/// external PLM server was contacted or that a file digest was recomputed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlmReceipt {
    /// Drawing number (图号) matching the delivered package.
    pub drawing_no: String,
    /// 64-character hexadecimal SHA-256 digest of the delivered file.
    pub sha256: String,
    /// ISO-8601 export timestamp string (e.g. `2027-01-01T00:00:00Z`).
    pub exported_at: String,
    /// CAXA stage marker at export time (`S` or `C`).
    pub stage_marker: String,
}

/// Parse and validate a JSON PLM receipt.
///
/// Requires string fields `drawing_no`, `sha256`, `exported_at` and `stage_marker`,
/// a legal drawing number, a legal stage marker (`S` / `C`) and a 64-hex SHA-256.
pub fn parse_receipt(raw: &str) -> Result<PlmReceipt, AdapterError> {
    let value: Value = serde_json::from_str(raw)
        .map_err(|e| AdapterError::MalformedReceipt(format!("invalid JSON: {e}")))?;
    let obj = value.as_object().ok_or_else(|| {
        AdapterError::MalformedReceipt("root JSON value must be an object".to_string())
    })?;
    let field = |key: &str| -> Result<String, AdapterError> {
        match obj.get(key) {
            Some(Value::String(s)) if !s.trim().is_empty() => Ok(s.clone()),
            Some(Value::String(_)) => Err(AdapterError::MalformedReceipt(format!(
                "`{key}` must not be empty"
            ))),
            Some(_) => Err(AdapterError::MalformedReceipt(format!(
                "`{key}` must be a string"
            ))),
            None => Err(AdapterError::MalformedReceipt(format!("missing `{key}`"))),
        }
    };
    let receipt = PlmReceipt {
        drawing_no: field("drawing_no")?,
        sha256: field("sha256")?,
        exported_at: field("exported_at")?,
        stage_marker: field("stage_marker")?,
    };
    validate_receipt(&receipt)?;
    Ok(receipt)
}

/// Validate an already-constructed [`PlmReceipt`] without parsing JSON.
pub fn validate_receipt(receipt: &PlmReceipt) -> Result<(), AdapterError> {
    validate_drawing_number(&receipt.drawing_no)?;
    if receipt.sha256.len() != 64 || !receipt.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(AdapterError::MalformedReceipt(
            "sha256 must be exactly 64 ASCII hexadecimal characters".to_string(),
        ));
    }
    if !matches!(receipt.stage_marker.as_str(), "S" | "C") {
        return Err(AdapterError::MalformedReceipt(format!(
            "illegal stage_marker `{}` (expected S or C)",
            receipt.stage_marker
        )));
    }
    if receipt.exported_at.trim().is_empty()
        || receipt.exported_at.chars().any(|c| c.is_control())
    {
        return Err(AdapterError::MalformedReceipt(
            "exported_at must be a non-empty timestamp string".to_string(),
        ));
    }
    Ok(())
}
