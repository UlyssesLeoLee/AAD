//! Error types for CAXA script generation and PLM delivery validation.

/// Deterministic validation failures produced by the CAXA / PLM adapter contracts.
///
/// No variant represents a live CAXA or PLM connection failure: this crate never
/// claims that external systems are reachable.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AdapterError {
    /// Drawing number contains characters unsafe for file stems or VBScript literals.
    #[error("invalid drawing number `{0}` (only ASCII letters/digits/-/_/. allowed, no traversal or script metacharacters)")]
    InvalidDrawingNumber(String),
    /// Workflow state has no defined CAXA PDM stage marker.
    #[error("unsupported workflow state `{0}` (expected REVIEW, APPROVED or RELEASED)")]
    UnsupportedWorkflowState(String),
    /// Text would break VBScript syntax or inject control characters into a script.
    #[error("unsafe VBScript text: {0}")]
    UnsafeScriptText(String),
    /// PLM receipt JSON is invalid, incomplete or fails digest validation.
    #[error("malformed PLM receipt: {0}")]
    MalformedReceipt(String),
    /// A mandatory CAXA PDM property is absent or empty.
    #[error("missing required PLM property: {0}")]
    MissingRequiredProperty(String),
    /// A numeric attribute is non-finite, out of range or malformed.
    #[error("invalid numeric value: {0}")]
    InvalidNumericValue(String),
    /// A BOM row violates quantity or sequence rules.
    #[error("invalid BOM row {item_no}: {reason}")]
    InvalidBom {
        /// 1-based BOM item number from the offending row.
        item_no: u32,
        /// Human-readable reason in English.
        reason: &'static str,
    },
    /// Stage marker is not one of the legal CAXA PDM markers `S` / `C`.
    #[error("illegal stage marker `{0}` (expected S or C)")]
    InvalidStageMarker(String),
    /// Drawing layer table is empty, duplicated or contains an unsafe layer name.
    #[error("invalid layer definition: {0}")]
    InvalidLayer(String),
}
