//! GB/T 4458.4 dimension style definitions and numeric formatting helpers.

use serde::{Deserialize, Serialize};

/// Linear unit used when rendering dimension values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DimensionUnit {
    /// Millimetres (GB/T default engineering unit).
    Millimeter,
    /// Centimetres (1 cm = 10 mm).
    Centimeter,
    /// Metres (1 m = 1000 mm).
    Meter,
    /// Inches (1 in = 25.4 mm).
    Inch,
}

impl DimensionUnit {
    /// Short unit suffix appended to dimension text.
    pub fn suffix(self) -> &'static str {
        match self {
            Self::Millimeter => "mm",
            Self::Centimeter => "cm",
            Self::Meter => "m",
            Self::Inch => "in",
        }
    }

    /// Number of millimetres contained in one unit of `self`.
    pub fn mm_per_unit(self) -> f64 {
        match self {
            Self::Millimeter => 1.0,
            Self::Centimeter => 10.0,
            Self::Meter => 1000.0,
            Self::Inch => 25.4,
        }
    }

    /// Convert a length in millimetres into this unit.
    pub fn from_mm(self, mm: f64) -> f64 {
        mm / self.mm_per_unit()
    }
}

/// GB/T dimensioning style parameters controlling arrows, extension lines and text.
///
/// All lengths are in drawing millimetres.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DimensionStyle {
    /// Arrowhead length along the dimension line (GB/T 4458.4 recommends ~3 mm).
    pub arrow_length_mm: f64,
    /// Dimension text cap height (GB/T 14691 recommends 3.5 mm).
    pub text_height_mm: f64,
    /// Clearance gap between text and dimension line / extension line start.
    pub gap_mm: f64,
    /// Extension-line overrun past the dimension line (GB/T ~2 mm).
    pub extension_offset_mm: f64,
    /// Linear unit used for dimension value formatting.
    pub unit: DimensionUnit,
}

impl Default for DimensionStyle {
    fn default() -> Self {
        Self {
            arrow_length_mm: 3.0,
            text_height_mm: 3.5,
            gap_mm: 1.0,
            extension_offset_mm: 2.0,
            unit: DimensionUnit::Millimeter,
        }
    }
}

impl DimensionStyle {
    /// Distance between consecutive parallel dimension lines so labels do not collide.
    pub fn tier_spacing(&self) -> f64 {
        self.text_height_mm + 2.0 * self.gap_mm + 1.0
    }

    /// Distance from outline geometry to the first dimension line tier.
    pub fn base_offset(&self) -> f64 {
        self.extension_offset_mm + self.text_height_mm + self.gap_mm
    }

    /// Format a millimetre length in `self.unit` without trailing zeros.
    pub fn format_value(&self, mm: f64) -> String {
        format_number(self.unit.from_mm(mm))
    }
}

/// Format a floating-point engineering value without trailing zeros (3 decimal places max).
pub fn format_number(value: f64) -> String {
    let rounded = (value * 1000.0).round() / 1000.0;
    if (rounded - rounded.round()).abs() < 1e-9 {
        format!("{}", rounded.round() as i64)
    } else {
        let s = format!("{rounded:.3}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}
