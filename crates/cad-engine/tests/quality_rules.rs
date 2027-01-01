//! Integration tests for AAD v0.2 deterministic engineering quality rules.
//!
//! Each test builds a minimal `CadDrawing` that isolates one new issue code and asserts
//! severity, release gate (`passed`), monotonic score behaviour and deterministic issue order.

use cad_engine::{verify_drawing, IssueSeverity, QualityReport};
use domain_cad::{
    CadDrawing, Constraint, ConstraintKind, Dimension, Entity, PaperSize, Point2, SourceKind,
    TitleBlock,
};

const OUTLINE: &str = "OUTLINE";
const DIM: &str = "DIM";

fn p(x: f64, y: f64) -> Point2 {
    Point2::new(x, y)
}

fn line(a: Point2, b: Point2) -> Entity {
    Entity::line(a, b, OUTLINE)
}

fn linear_dim(a: Point2, b: Point2, offset_mm: f64, horizontal: bool) -> Dimension {
    Dimension::Linear {
        p1: a,
        p2: b,
        offset_mm,
        horizontal,
        text: None,
        tolerance: None,
        layer: DIM.to_string(),
    }
}

/// A clean, production-shaped drawing with complete title block and confidence 0.9.
fn clean_drawing() -> CadDrawing {
    let mut d = CadDrawing::new(
        TitleBlock::default(),
        SourceKind::VectorExchange,
        PaperSize::A3,
        "quality-rules-test",
    );
    d.entities.push(Entity::Polyline {
        points: vec![p(0.0, 0.0), p(100.0, 0.0), p(100.0, 60.0), p(0.0, 60.0)],
        closed: true,
        layer: OUTLINE.to_string(),
    });
    d.entities.push(Entity::circle(p(50.0, 30.0), 10.0, OUTLINE));
    d.dimensions.push(linear_dim(p(0.0, 0.0), p(100.0, 0.0), -12.0, true));
    d.provenance.confidence = 0.9;
    d
}

fn codes(report: &QualityReport) -> Vec<&str> {
    report.issues.iter().map(|i| i.code.as_str()).collect()
}

fn assert_sorted(report: &QualityReport) {
    let rank = |s: IssueSeverity| match s {
        IssueSeverity::Error => 0u8,
        IssueSeverity::Warning => 1u8,
        IssueSeverity::Info => 2u8,
    };
    let ranks: Vec<u8> = report.issues.iter().map(|i| rank(i.severity)).collect();
    let mut sorted = ranks.clone();
    sorted.sort_unstable();
    assert_eq!(ranks, sorted, "issues must be sorted by severity: {:?}", codes(report));
    assert!((0.0..=1.0).contains(&report.score));
}

fn assert_issue(report: &QualityReport, code: &str, severity: IssueSeverity) {
    let found = report.issues.iter().find(|i| i.code == code);
    assert!(found.is_some(), "missing {code} in {:?}", codes(report));
    assert_eq!(found.unwrap().severity, severity, "wrong severity for {code}");
}

#[test]
fn clean_drawing_has_no_errors_and_high_score() {
    let report = verify_drawing(&clean_drawing());
    assert_sorted(&report);
    assert!(report.passed);
    assert!(report.issues.is_empty(), "unexpected issues: {:?}", codes(&report));
    assert!((report.score - 0.955).abs() < 1e-6);
    assert!(report.paper_fit_ok);
    assert_eq!(report.geometry_entity_count, 2);
    assert_eq!(report.dimension_count, 1);
}

#[test]
fn polyline_self_intersection_is_blocking_error() {
    let mut d = clean_drawing();
    // Bowtie: non-adjacent segments (0,0)-(40,40) and (40,0)-(0,40) cross at (20,20).
    d.entities.push(Entity::Polyline {
        points: vec![p(0.0, 0.0), p(40.0, 40.0), p(40.0, 0.0), p(0.0, 40.0)],
        closed: true,
        layer: OUTLINE.to_string(),
    });
    let report = verify_drawing(&d);
    assert_sorted(&report);
    assert!(!report.passed);
    assert_issue(&report, "E_POLYLINE_SELF_INTERSECT", IssueSeverity::Error);
    let bad = report.issues.iter().find(|i| i.code == "E_POLYLINE_SELF_INTERSECT").unwrap();
    assert_eq!(bad.entity_index, Some(2));
    assert!(report.score < 0.955);
}

#[test]
fn collinear_overlapping_outline_segments_emit_warning() {
    let mut d = clean_drawing();
    d.entities.push(line(p(0.0, 90.0), p(50.0, 90.0)));
    d.entities.push(line(p(20.0, 90.0), p(70.0, 90.0)));
    d.entities.push(line(p(0.0, 90.0), p(0.0, 120.0)));
    let report = verify_drawing(&d);
    assert_sorted(&report);
    assert!(report.passed);
    assert_issue(&report, "W_OVERLAPPING_LINE", IssueSeverity::Warning);
    assert!(report.score < 0.955);
}

#[test]
fn dangling_endpoints_on_open_outline_chain_emit_bounded_warnings() {
    let mut d = clean_drawing();
    d.entities.push(line(p(0.0, 90.0), p(40.0, 90.0)));
    d.entities.push(line(p(40.0, 90.0), p(40.0, 130.0)));
    d.entities.push(line(p(40.0, 130.0), p(80.0, 130.0)));
    d.entities.push(line(p(80.0, 130.0), p(120.0, 170.0)));
    let report = verify_drawing(&d);
    assert_sorted(&report);
    assert!(report.passed);
    assert_issue(&report, "W_DANGLING_ENDPOINT", IssueSeverity::Warning);
    let dangling = report.issues.iter().filter(|i| i.code == "W_DANGLING_ENDPOINT").count();
    assert!(dangling >= 1 && dangling <= 8, "unexpected dangling count {dangling}");
    assert!(report.score < 0.955);
}

#[test]
fn dangling_check_tolerates_nearby_endpoints_and_circle_attachments() {
    let mut d = CadDrawing::new(
        TitleBlock::default(),
        SourceKind::VectorExchange,
        PaperSize::A3,
        "quality-rules-test",
    );
    // Chain endpoints are within 1.0 mm of each other; outer ends attach to circles.
    d.entities.push(line(p(0.0, 0.0), p(40.0, 0.4)));
    d.entities.push(line(p(40.8, 0.0), p(80.0, 0.0)));
    d.entities.push(line(p(80.0, 0.0), p(80.0, 40.0)));
    d.entities.push(Entity::circle(p(0.0, 0.0), 8.0, OUTLINE));
    d.entities.push(Entity::circle(p(80.0, 50.0), 10.0, OUTLINE));
    d.dimensions.push(linear_dim(p(0.0, 0.0), p(80.0, 0.0), -12.0, true));
    d.provenance.confidence = 0.9;
    let report = verify_drawing(&d);
    assert_sorted(&report);
    assert!(report.passed);
    assert!(!codes(&report).contains(&"W_DANGLING_ENDPOINT"), "false positive: {:?}", codes(&report));
    assert!(!codes(&report).contains(&"W_OVERLAPPING_LINE"));
    assert!(report.score > 0.9);
}

#[test]
fn missing_required_title_fields_emit_warnings() {
    let mut d = clean_drawing();
    d.title_block.drawing_no.clear();
    d.title_block.title = "  ".into();
    d.title_block.material.clear();
    d.title_block.scale_label.clear();
    d.title_block.designer.clear();
    let report = verify_drawing(&d);
    assert_sorted(&report);
    assert!(report.passed);
    let missing = report.issues.iter().filter(|i| i.code == "W_MISSING_TITLE_FIELD").count();
    assert_eq!(missing, 5);
    assert!(report.score < 0.955);
}

#[test]
fn conflicting_horizontal_and_vertical_constraints_are_errors() {
    let mut d = clean_drawing();
    d.entities.push(line(p(0.0, 90.0), p(60.0, 90.0)));
    d.constraints.push(Constraint {
        kind: ConstraintKind::Horizontal,
        entity_indices: vec![2],
        value: None,
    });
    d.constraints.push(Constraint {
        kind: ConstraintKind::Vertical,
        entity_indices: vec![2],
        value: None,
    });
    let report = verify_drawing(&d);
    assert_sorted(&report);
    assert!(!report.passed);
    assert_issue(&report, "E_CONFLICTING_CONSTRAINT", IssueSeverity::Error);
    assert!(report.score < 0.955);
}

#[test]
fn concentric_constraint_on_offset_circles_is_error() {
    let mut d = clean_drawing();
    d.entities.push(Entity::circle(p(10.0, 90.0), 5.0, OUTLINE));
    d.entities.push(Entity::circle(p(40.0, 90.0), 8.0, OUTLINE));
    d.constraints.push(Constraint {
        kind: ConstraintKind::Concentric,
        entity_indices: vec![2, 3],
        value: None,
    });
    let report = verify_drawing(&d);
    assert_sorted(&report);
    assert!(!report.passed);
    assert_issue(&report, "E_CONFLICTING_CONSTRAINT", IssueSeverity::Error);
}

#[test]
fn coincident_constraint_on_disjoint_lines_is_error() {
    let mut d = clean_drawing();
    d.entities.push(line(p(0.0, 90.0), p(30.0, 90.0)));
    d.entities.push(line(p(0.0, 110.0), p(30.0, 110.0)));
    d.constraints.push(Constraint {
        kind: ConstraintKind::Coincident,
        entity_indices: vec![2, 3],
        value: None,
    });
    let report = verify_drawing(&d);
    assert_sorted(&report);
    assert!(!report.passed);
    assert_issue(&report, "E_CONFLICTING_CONSTRAINT", IssueSeverity::Error);
}

#[test]
fn duplicate_and_layered_constraints_emit_overconstrained_warnings() {
    let mut d = clean_drawing();
    d.entities.push(line(p(0.0, 90.0), p(60.0, 90.0)));
    for _ in 0..2 {
        d.constraints.push(Constraint {
            kind: ConstraintKind::Horizontal,
            entity_indices: vec![2],
            value: None,
        });
    }
    d.constraints.push(Constraint {
        kind: ConstraintKind::FixedRadius,
        entity_indices: vec![2],
        value: Some(60.0),
    });
    let report = verify_drawing(&d);
    assert_sorted(&report);
    assert!(report.passed);
    assert_issue(&report, "W_OVERCONSTRAINED", IssueSeverity::Warning);
    assert!(report.score < 0.955);
}

#[test]
fn duplicate_dimensions_emit_warning() {
    let mut d = clean_drawing();
    d.dimensions.push(linear_dim(p(0.0, 0.0), p(100.0, 0.0), -12.0, true));
    d.dimensions.push(Dimension::Diameter {
        center: p(50.0, 30.0),
        diameter: 20.0,
        angle_deg: 35.0,
        text: None,
        tolerance: None,
        layer: DIM.to_string(),
    });
    d.dimensions.push(Dimension::Diameter {
        center: p(50.0, 30.0),
        diameter: 20.0,
        angle_deg: 35.0,
        text: None,
        tolerance: None,
        layer: DIM.to_string(),
    });
    let report = verify_drawing(&d);
    assert_sorted(&report);
    assert!(report.passed);
    assert_eq!(report.issues.iter().filter(|i| i.code == "W_DUPLICATE_DIMENSION").count(), 2);
    assert!(report.score < 0.955);
}

#[test]
fn score_is_monotonic_and_passed_tracks_only_errors() {
    let clean = verify_drawing(&clean_drawing());
    let mut with_warning = clean_drawing();
    with_warning.title_block.material.clear();
    let warning = verify_drawing(&with_warning);
    let mut with_error = clean_drawing();
    with_error.entities.push(Entity::Polyline {
        points: vec![p(0.0, 90.0), p(30.0, 120.0), p(30.0, 90.0), p(0.0, 120.0)],
        closed: true,
        layer: OUTLINE.to_string(),
    });
    let error = verify_drawing(&with_error);

    assert_sorted(&clean);
    assert_sorted(&warning);
    assert_sorted(&error);
    assert!(clean.passed && warning.passed && !error.passed);
    assert!(clean.score > warning.score && warning.score > error.score);
    assert!(warning.issues.iter().all(|i| i.severity != IssueSeverity::Error));
    assert!(error.issues.iter().any(|i| i.severity == IssueSeverity::Error));
}
