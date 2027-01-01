//! GB/T 131 surface texture (roughness) symbols and leader entities.

use crate::style::{format_number, DimensionStyle};
use domain_cad::{arc_point, Entity, Point2, LAYER_DIM, LAYER_THIN};
use serde::{Deserialize, Serialize};

/// Surface roughness parameter defined by GB/T 131 / ISO 1302.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum RoughnessParameter {
    /// Arithmetical mean deviation of the profile (轮廓算术平均偏差).
    Ra,
    /// Ten-point mean roughness (微观不平度十点高度).
    Rz,
    /// Maximum height of the profile (轮廓最大高度).
    Ry,
}

impl RoughnessParameter {
    /// Short parameter label used in symbol text.
    pub fn label(self) -> &'static str {
        match self {
            Self::Ra => "Ra",
            Self::Rz => "Rz",
            Self::Ry => "Ry",
        }
    }
}

/// Machining requirement associated with a surface texture callout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MachiningRequirement {
    /// Material removal by machining is required (必须切削加工).
    MachiningRequired,
    /// Material removal is prohibited (不允许切削加工).
    NoMachining,
    /// Machining is optional (加工与否均可).
    Optional,
}

/// Surface roughness callout value in micrometres.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SurfaceRoughness {
    /// Roughness parameter (`Ra`, `Rz`, `Ry`).
    pub parameter: RoughnessParameter,
    /// Roughness limit in micrometres (µm).
    pub value_um: f64,
    /// Machining requirement modifier.
    pub requirement: MachiningRequirement,
    /// Optional sampling length / lay spacing in millimetres.
    #[serde(default)]
    pub sampling_length_mm: Option<f64>,
}

impl SurfaceRoughness {
    /// Render a GB/T-style surface texture symbol string, e.g. `▽ Ra 3.2`.
    ///
    /// The leading mark denotes the material-removal requirement: `▽` for
    /// required machining, `○` when machining is prohibited, and no mark when
    /// optional. An optional sampling length is appended as `/0.8`.
    pub fn format_symbol(&self) -> String {
        let prefix = match self.requirement {
            MachiningRequirement::MachiningRequired => "▽ ",
            MachiningRequirement::NoMachining => "○ ",
            MachiningRequirement::Optional => "",
        };
        let base = format!(
            "{}{} {}",
            prefix,
            self.parameter.label(),
            format_number(self.value_um)
        );
        match self.sampling_length_mm {
            Some(l) => format!("{base}/{}", format_number(l)),
            None => base,
        }
    }

    /// Compose leader, surface texture checkmark and text entities for a callout
    /// anchored at `position` on a surface.
    pub fn compose_roughness_entities(
        &self,
        position: Point2,
        style: &DimensionStyle,
        leader_angle_deg: f64,
    ) -> Vec<Entity> {
        let mut out = Vec::new();
        let leader_len = style.base_offset() * 1.5;
        let elbow = arc_point(position, leader_len, leader_angle_deg);
        let shelf = style.text_height_mm * 4.0;
        let shelf_end = Point2::new(elbow.x + shelf, elbow.y);

        out.push(Entity::line(position, elbow, LAYER_THIN));
        out.push(Entity::line(elbow, shelf_end, LAYER_THIN));

        // GB/T 131 checkmark-like texture symbol sitting on the leader shelf.
        let h = style.text_height_mm;
        let left = Point2::new(elbow.x + h * 0.3, elbow.y + h * 1.4);
        let right = Point2::new(elbow.x + h * 1.5, elbow.y + h * 1.4);
        out.push(Entity::line(left, elbow, LAYER_DIM));
        out.push(Entity::line(elbow, right, LAYER_DIM));
        if self.requirement == MachiningRequirement::MachiningRequired {
            out.push(Entity::line(
                Point2::new(left.x, left.y),
                Point2::new(right.x, right.y),
                LAYER_DIM,
            ));
        }
        out.push(Entity::text(
            Point2::new(right.x + style.gap_mm, elbow.y + h * 1.1),
            h,
            self.format_symbol(),
            LAYER_DIM,
        ));
        out
    }
}
