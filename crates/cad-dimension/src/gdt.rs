//! GB/T 1182 geometric dimensioning and tolerancing (GD&T) frames.

use crate::style::format_number;
use serde::{Deserialize, Serialize};

/// Standard GB/T 1182 / ISO 1101 geometric characteristic symbols.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GdtSymbol {
    /// Straightness (直线度).
    Straightness,
    /// Flatness (平面度).
    Flatness,
    /// Circularity (圆度).
    Circularity,
    /// Cylindricity (圆柱度).
    Cylindricity,
    /// Parallelism (平行度).
    Parallelism,
    /// Perpendicularity (垂直度).
    Perpendicularity,
    /// Angularity (倾斜度).
    Angularity,
    /// Position (位置度).
    Position,
    /// Concentricity / coaxiality (同轴度).
    Concentricity,
    /// Symmetry (对称度).
    Symmetry,
    /// Circular runout (圆跳动).
    CircularRunout,
    /// Total runout (全跳动).
    TotalRunout,
}

impl GdtSymbol {
    /// Unicode glyph used in boxed GD&T frame text.
    pub fn glyph(self) -> &'static str {
        match self {
            Self::Straightness => "—",
            Self::Flatness => "▱",
            Self::Circularity => "○",
            Self::Cylindricity => "⌭",
            Self::Parallelism => "∥",
            Self::Perpendicularity => "⊥",
            Self::Angularity => "∠",
            Self::Position => "⌖",
            Self::Concentricity => "◎",
            Self::Symmetry => "⌯",
            Self::CircularRunout => "↗",
            Self::TotalRunout => "↗↗",
        }
    }
}

/// Material condition modifier appended to the tolerance value cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialCondition {
    /// Maximum material requirement (最大实体要求, Ⓜ).
    MaximumMaterial,
    /// Least material requirement (最小实体要求, Ⓛ).
    LeastMaterial,
    /// Regardless of feature size (独立原则, Ⓡ).
    RegardlessOfFeatureSize,
}

impl MaterialCondition {
    /// Unicode modifier glyph.
    pub fn glyph(self) -> &'static str {
        match self {
            Self::MaximumMaterial => "Ⓜ",
            Self::LeastMaterial => "Ⓛ",
            Self::RegardlessOfFeatureSize => "Ⓡ",
        }
    }
}

/// A boxed geometric tolerance frame (形位公差框格).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GdtFrame {
    /// Geometric characteristic symbol text (e.g. `⊥`, `◎`, `∥`, `⌖`).
    pub symbol: String,
    /// Tolerance zone width in millimetres.
    pub tolerance_mm: f64,
    /// Ordered datum reference letters (e.g. `["A"]` or `["A", "B"]`).
    #[serde(default)]
    pub datums: Vec<String>,
    /// Optional material condition modifier on the tolerance value.
    #[serde(default)]
    pub material_condition: Option<MaterialCondition>,
}

impl GdtFrame {
    /// Construct a frame from a custom symbol string.
    pub fn new(symbol: impl Into<String>, tolerance_mm: f64, datums: Vec<String>) -> Self {
        Self {
            symbol: symbol.into(),
            tolerance_mm,
            datums,
            material_condition: None,
        }
    }

    /// Construct a frame from a standard [`GdtSymbol`].
    pub fn from_standard(
        symbol: GdtSymbol,
        tolerance_mm: f64,
        datums: Vec<String>,
    ) -> Self {
        Self::new(symbol.glyph(), tolerance_mm, datums)
    }

    /// Format the frame as GB/T-style boxed cell text such as `[⊥|0.02|A]`.
    pub fn format_gdt_frame(&self) -> String {
        let mut cells = vec![self.symbol.clone()];
        let value = format_number(self.tolerance_mm);
        let value_cell = match self.material_condition {
            Some(mc) => format!("{value}{}", mc.glyph()),
            None => value,
        };
        cells.push(value_cell);
        cells.extend(self.datums.iter().cloned());
        format!("[{}]", cells.join("|"))
    }
}
