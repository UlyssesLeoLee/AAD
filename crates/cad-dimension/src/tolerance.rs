//! Tolerance classes, ISO/GB fit deviation tables and limit calculations.
//!
//! The fit tables implement the common ISO 286 / GB/T 1800.2 fundamental
//! deviations and IT6–IT9 tolerance grades for nominal sizes `0 < d <= 500 mm`.

use crate::style::format_number;
use serde::{Deserialize, Serialize};

/// Tolerance class attached to a linear or diameter dimension.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ToleranceClass {
    /// No tolerance specified (exact nominal size).
    None,
    /// Plus/minus deviations given as positive magnitudes, e.g. `plus = 0.05`,
    /// `minus = 0.05` renders `±0.05`; `plus = 0.02`, `minus = 0.01` renders
    /// `+0.02/-0.01`.
    Symmetric {
        /// Upper deviation magnitude in mm.
        plus: f64,
        /// Lower deviation magnitude in mm (subtracted from nominal).
        minus: f64,
    },
    /// Explicit upper and lower deviations in mm relative to nominal, e.g.
    /// `upper = 0.02`, `lower = -0.01` renders `+0.02/-0.01`.
    Limits {
        /// Upper deviation in mm.
        upper: f64,
        /// Lower deviation in mm (typically negative).
        lower: f64,
    },
    /// ISO/GB hole-shaft fit designation assembled from an uppercase hole code
    /// and a lowercase shaft code, e.g. `H7` / `g6` renders `H7/g6`.
    Fit {
        /// Hole tolerance zone code (e.g. `H7`, `H8`, `F7`, `G7`, `JS7`).
        hole: String,
        /// Shaft tolerance zone code (e.g. `g6`, `h6`, `k6`, `f7`, `js6`).
        shaft: String,
    },
}

impl ToleranceClass {
    /// Render the tolerance text (without the nominal dimension value).
    pub fn format_tolerance(&self) -> String {
        match self {
            Self::None => String::new(),
            Self::Symmetric { plus, minus } => {
                if (plus - minus).abs() < 1e-9 {
                    format!("±{}", format_number(*plus))
                } else {
                    format!("+{}/-{}", format_number(*plus), format_number(*minus))
                }
            }
            Self::Limits { upper, lower } => {
                format!("{}/{}", format_signed(*upper), format_signed(*lower))
            }
            Self::Fit { hole, shaft } => {
                if shaft.is_empty() {
                    hole.clone()
                } else {
                    format!("{hole}/{shaft}")
                }
            }
        }
    }

    /// Compute tolerance bounds for a nominal size in millimetres.
    ///
    /// - For `None`, `Symmetric` and `Limits`, returns `(lower_limit, upper_limit)`
    ///   as absolute dimension limits in mm.
    /// - For `Fit`, returns `(min_clearance, max_clearance)` in mm where
    ///   `min_clearance = hole_min - shaft_max` and
    ///   `max_clearance = hole_max - shaft_min`; negative values indicate
    ///   interference. Returns `None` for unknown codes or sizes outside the
    ///   supported ISO 286 / GB/T 1800.2 tables.
    pub fn tolerance_bounds(&self, nominal: f64) -> Option<(f64, f64)> {
        match self {
            Self::None => Some((nominal, nominal)),
            Self::Symmetric { plus, minus } => Some((nominal - minus, nominal + plus)),
            Self::Limits { upper, lower } => {
                let hi = nominal + upper;
                let lo = nominal + lower;
                Some((lo.min(hi), lo.max(hi)))
            }
            Self::Fit { hole, shaft } => {
                let (hole_lo, hole_hi) = iso_deviations(hole, nominal)?;
                let (shaft_lo, shaft_hi) = iso_deviations(shaft, nominal)?;
                Some((round_mm(hole_lo - shaft_hi), round_mm(hole_hi - shaft_lo)))
            }
        }
    }

    /// Compose a full dimension label: formatted nominal plus tolerance text.
    pub fn format_dimension_text(&self, nominal: f64) -> String {
        let base = format_number(nominal);
        let tol = self.format_tolerance();
        if tol.is_empty() {
            base
        } else {
            format!("{base} {tol}")
        }
    }

    /// Compose a dimension label using the unit and formatting of `style`.
    pub fn format_dimension_text_with_style(
        &self,
        nominal_mm: f64,
        style: &crate::style::DimensionStyle,
    ) -> String {
        let base = style.format_value(nominal_mm);
        let tol = self.format_tolerance();
        if tol.is_empty() {
            base
        } else {
            format!("{base} {tol}")
        }
    }

    /// Convert a non-fit tolerance class to the `domain_cad::Tolerance` model.
    ///
    /// Returns `None` for `None` (no tolerance annotation) and for `Fit`, which
    /// has no single deviation pair on a one-sided nominal dimension.
    pub fn to_domain_tolerance(&self) -> Option<domain_cad::Tolerance> {
        match self {
            Self::None => None,
            Self::Symmetric { plus, minus } => Some(domain_cad::Tolerance {
                upper: *plus,
                lower: -minus,
                fit: None,
            }),
            Self::Limits { upper, lower } => Some(domain_cad::Tolerance {
                upper: *upper,
                lower: *lower,
                fit: None,
            }),
            Self::Fit { .. } => None,
        }
    }
}

fn format_signed(v: f64) -> String {
    let body = format_number(v.abs());
    if v >= 0.0 {
        format!("+{body}")
    } else {
        format!("-{body}")
    }
}

/// Parse an ISO/GB tolerance zone designation such as `H7`, `g6` or `JS8`.
///
/// Returns `(uppercase_letter, it_grade)` when the code is well-formed.
pub fn parse_iso_designation(code: &str) -> Option<(char, u8)> {
    let code = code.trim();
    let mut chars = code.chars();
    let letter = chars.next()?.to_ascii_uppercase();
    if !letter.is_ascii_alphabetic() {
        return None;
    }
    let grade = chars.as_str().parse::<u8>().ok()?;
    if !(6..=9).contains(&grade) {
        return None;
    }
    Some((letter, grade))
}

/// Compute `(lower_deviation, upper_deviation)` in mm for one ISO/GB tolerance zone.
///
/// Supported hole zones: `H`, `F`, `G`, `JS` (grades IT6–IT9).
/// Supported shaft zones: `h`, `g`, `f`, `k`, `m`, `n`, `p`, `js` (grades IT6–IT9).
/// For `k` shafts the positive fundamental deviation applies to grades IT6–IT7;
/// IT8–IT9 use `ei = 0` per ISO 286-2. Returns `None` for unsupported zones
/// or nominal sizes outside `0 < nominal <= 500 mm`.
pub fn iso_deviations(code: &str, nominal: f64) -> Option<(f64, f64)> {
    if !nominal.is_finite() || nominal <= 0.0 || nominal > 500.0 {
        return None;
    }
    let (letter, grade) = parse_iso_designation(code)?;
    // Require case matching: uppercase for holes, lowercase for shafts.
    let raw = code.trim().chars().next()?;
    let is_hole = raw.is_ascii_uppercase();
    let step = ISO_STEPS.iter().find(|s| nominal <= s.upper_exclusive)?;
    let it_um = step.it[(grade - 6) as usize] as f64;

    let (lo_um, hi_um) = if is_hole {
        match letter {
            'H' => (0.0, it_um),
            'F' => (step.f_um as f64, step.f_um as f64 + it_um),
            'G' => (step.g_um as f64, step.g_um as f64 + it_um),
            'J' if code.trim().eq_ignore_ascii_case("JS") => (-it_um / 2.0, it_um / 2.0),
            _ => return None,
        }
    } else {
        match letter {
            'H' => (-it_um, 0.0),
            'G' => (-step.g_um as f64 - it_um, -step.g_um as f64),
            'F' => (-step.f_um as f64 - it_um, -step.f_um as f64),
            'K' => {
                let ei = if grade <= 7 { step.k_um as f64 } else { 0.0 };
                (ei, ei + it_um)
            }
            'M' => (step.m_um as f64, step.m_um as f64 + it_um),
            'N' => (step.n_um as f64, step.n_um as f64 + it_um),
            'P' => (step.p_um as f64, step.p_um as f64 + it_um),
            'J' if code.trim().eq_ignore_ascii_case("js") => (-it_um / 2.0, it_um / 2.0),
            _ => return None,
        }
    };
    Some((round_mm(lo_um / 1000.0), round_mm(hi_um / 1000.0)))
}

fn round_mm(mm: f64) -> f64 {
    (mm * 1e6).round() / 1e6
}

/// One ISO 286 / GB/T 1800.2 nominal size step; all deviations in micrometres.
struct IsoStep {
    /// Exclusive upper bound of the size step in mm.
    upper_exclusive: f64,
    /// Standard tolerance unit values for IT6, IT7, IT8, IT9 in µm.
    it: [i32; 4],
    /// Fundamental deviation magnitude for F/f in µm.
    f_um: i32,
    /// Fundamental deviation magnitude for G/g in µm.
    g_um: i32,
    /// Fundamental deviation for k shaft ei in µm (IT6–IT7).
    k_um: i32,
    /// Fundamental deviation for m shaft ei in µm.
    m_um: i32,
    /// Fundamental deviation for n shaft ei in µm.
    n_um: i32,
    /// Fundamental deviation for p shaft ei in µm.
    p_um: i32,
}

const ISO_STEPS: &[IsoStep] = &[
    IsoStep { upper_exclusive: 3.0,  it: [6, 10, 14, 25],  f_um: 6,  g_um: 2,  k_um: 0, m_um: 2,  n_um: 4,  p_um: 6  },
    IsoStep { upper_exclusive: 6.0,  it: [8, 12, 18, 30],  f_um: 10, g_um: 4,  k_um: 1, m_um: 4,  n_um: 8,  p_um: 12 },
    IsoStep { upper_exclusive: 10.0, it: [9, 15, 22, 36],  f_um: 13, g_um: 5,  k_um: 1, m_um: 6,  n_um: 10, p_um: 15 },
    IsoStep { upper_exclusive: 18.0, it: [11, 18, 27, 43], f_um: 16, g_um: 6,  k_um: 1, m_um: 7,  n_um: 12, p_um: 18 },
    IsoStep { upper_exclusive: 30.0, it: [13, 21, 33, 52], f_um: 20, g_um: 7,  k_um: 2, m_um: 8,  n_um: 15, p_um: 22 },
    IsoStep { upper_exclusive: 50.0, it: [16, 25, 39, 62], f_um: 25, g_um: 9,  k_um: 2, m_um: 9,  n_um: 17, p_um: 26 },
    IsoStep { upper_exclusive: 80.0, it: [19, 30, 46, 74], f_um: 30, g_um: 10, k_um: 2, m_um: 11, n_um: 20, p_um: 32 },
    IsoStep { upper_exclusive: 120.0, it: [22, 35, 54, 87], f_um: 36, g_um: 12, k_um: 3, m_um: 13, n_um: 23, p_um: 37 },
    IsoStep { upper_exclusive: 180.0, it: [25, 40, 63, 100], f_um: 43, g_um: 14, k_um: 3, m_um: 15, n_um: 27, p_um: 43 },
    IsoStep { upper_exclusive: 250.0, it: [29, 46, 72, 115], f_um: 50, g_um: 15, k_um: 4, m_um: 17, n_um: 31, p_um: 50 },
    IsoStep { upper_exclusive: 315.0, it: [32, 52, 81, 130], f_um: 56, g_um: 17, k_um: 4, m_um: 20, n_um: 34, p_um: 56 },
    IsoStep { upper_exclusive: 400.0, it: [36, 57, 89, 140], f_um: 62, g_um: 18, k_um: 5, m_um: 22, n_um: 37, p_um: 62 },
    IsoStep { upper_exclusive: 500.0, it: [40, 63, 97, 155], f_um: 68, g_um: 20, k_um: 5, m_um: 25, n_um: 40, p_um: 68 },
];
