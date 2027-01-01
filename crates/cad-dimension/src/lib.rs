//! GB/T engineering dimension, tolerance and annotation engine for AAD.
//!
//! This crate performs deterministic dimension geometry derivation, ISO/GB
//! tolerance formatting and CAD annotation entity composition on top of
//! `domain_cad`. It does not perform recognition or external CAD connectivity.

/// GB/T dimension style parameters and numeric formatting helpers.
pub mod style;
/// Tolerance classes, ISO/GB fit deviation tables and limit calculations.
pub mod tolerance;
/// Deterministic derivation of GB/T dimensions from outline geometry.
pub mod geometry;
/// GB/T 1182 geometric dimensioning and tolerancing frames.
pub mod gdt;
/// GB/T 131 surface texture (roughness) symbols and leaders.
pub mod roughness;
/// Composable annotation items and their DXF/SVG-ready CAD entities.
pub mod annotation;

pub use annotation::{
    compose_annotation_entities, compose_annotation_entities_with_style, AnnotationItem,
};
pub use gdt::{GdtFrame, GdtSymbol, MaterialCondition};
pub use geometry::{
    auto_dimension_geometry, auto_dimension_geometry_with_tolerance, PlacementMode,
};
pub use roughness::{MachiningRequirement, RoughnessParameter, SurfaceRoughness};
pub use style::{DimensionStyle, DimensionUnit};
pub use tolerance::{iso_deviations, parse_iso_designation, ToleranceClass};

#[cfg(test)]
mod tests;
