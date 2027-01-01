//! Offline round-trip tests for AAD v0.2 input ingestion (SVG, JPEG/WebP/BMP/PNG, DXF text clues).

use cad_engine::cv::{detect_geometry, RasterCanvas};
use cad_engine::{run_pipeline, IngestedSource, PipelineOptions, RasterImage};
use domain_cad::{Entity, SourceKind, LAYER_OUTLINE, LAYER_THIN};
use image::codecs::{bmp::BmpEncoder, jpeg::JpegEncoder, webp::WebPEncoder};
use image::{ExtendedColorType, ImageEncoder};
use sha2::{Digest, Sha256};

const SVG_BASIC: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 100" width="200mm" height="100mm">
  <line x1="10" y1="20" x2="110" y2="20" stroke="#000" stroke-width="0.5"/>
  <circle cx="50" cy="50" r="12" stroke="#000" stroke-width="0.5"/>
  <rect x="5" y="10" width="30" height="20" stroke="#000" stroke-width="0.2"/>
  <path d="M 0 0 H 40 V 20 L 0 20 Z" stroke="#000"/>
</svg>"##;

fn approx(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

fn point_eq(p: domain_cad::Point2, x: f64, y: f64) -> bool {
    approx(p.x, x) && approx(p.y, y)
}

fn sketch_gray() -> RasterImage {
    let mut canvas = RasterCanvas::new(600, 450);
    canvas.draw_line((120.0, 100.0), (480.0, 100.0), 1.6, 20);
    canvas.draw_line((480.0, 100.0), (480.0, 360.0), 1.6, 20);
    canvas.draw_line((480.0, 360.0), (120.0, 360.0), 1.6, 20);
    canvas.draw_line((120.0, 360.0), (120.0, 100.0), 1.6, 20);
    canvas.draw_circle((240.0, 230.0), 42.0, 1.6, 20);
    canvas.draw_circle((380.0, 230.0), 42.0, 1.6, 20);
    canvas.into_image()
}

fn rgb_samples(img: &RasterImage) -> Vec<u8> {
    let mut rgb = Vec::with_capacity(img.gray.len() * 3);
    for &g in &img.gray {
        rgb.extend_from_slice(&[g, g, g]);
    }
    rgb
}

fn encode_jpeg(img: &RasterImage) -> Vec<u8> {
    let rgb = rgb_samples(img);
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 95)
        .write_image(&rgb, img.width, img.height, ExtendedColorType::Rgb8)
        .expect("encode JPEG");
    out
}

fn encode_webp(img: &RasterImage) -> Vec<u8> {
    let rgb = rgb_samples(img);
    let mut out = Vec::new();
    WebPEncoder::new_lossless(&mut out)
        .write_image(&rgb, img.width, img.height, ExtendedColorType::Rgb8)
        .expect("encode WebP");
    out
}

fn encode_bmp(img: &RasterImage) -> Vec<u8> {
    let rgb = rgb_samples(img);
    let mut out = Vec::new();
    BmpEncoder::new(&mut out)
        .write_image(&rgb, img.width, img.height, ExtendedColorType::Rgb8)
        .expect("encode BMP");
    out
}

#[test]
fn svg_line_circle_rect_path_coordinates_and_layers() {
    let src = IngestedSource::from_bytes("plate.svg", SVG_BASIC.as_bytes()).unwrap();
    assert_eq!(src.source_kind, SourceKind::VectorExchange);
    assert_eq!(src.mime, "image/svg+xml");
    assert_eq!(src.vector_entities.len(), 4);
    assert!(src.ingest_notes.iter().any(|n| n.contains("SVG 矢量图元")));

    let Entity::Line { start, end, layer } = &src.vector_entities[0] else {
        panic!("expected line");
    };
    assert!(point_eq(*start, 10.0, 80.0) && point_eq(*end, 110.0, 80.0));
    assert_eq!(layer, LAYER_OUTLINE);

    let Entity::Circle {
        center,
        radius,
        layer,
    } = &src.vector_entities[1]
    else {
        panic!("expected circle");
    };
    assert!(point_eq(*center, 50.0, 50.0));
    assert!(approx(*radius, 12.0));
    assert_eq!(layer, LAYER_OUTLINE);

    let Entity::Polyline { points, closed, layer } = &src.vector_entities[2] else {
        panic!("expected rect polyline");
    };
    assert!(*closed);
    assert_eq!(layer, LAYER_THIN);
    assert_eq!(points.len(), 4);
    assert!(point_eq(points[0], 5.0, 90.0));
    assert!(point_eq(points[1], 35.0, 90.0));
    assert!(point_eq(points[2], 35.0, 70.0));
    assert!(point_eq(points[3], 5.0, 70.0));

    let Entity::Polyline { points, closed, .. } = &src.vector_entities[3] else {
        panic!("expected path polyline");
    };
    assert!(*closed);
    assert_eq!(points.len(), 4);
    assert!(point_eq(points[0], 0.0, 100.0));
    assert!(point_eq(points[2], 40.0, 80.0));
}

#[test]
fn svg_relative_path_and_explicit_layer_attributes() {
    let svg = r#"<svg viewBox="0 0 100 100" width="100mm" height="100mm">
      <path class="THIN" d="m 10 10 l 20 0 h 10 v 20 z"/>
      <line data-layer="CENTER" x1="0" y1="50" x2="100" y2="50"/>
    </svg>"#;
    let src = IngestedSource::from_bytes("rel.svg", svg.as_bytes()).unwrap();
    assert_eq!(src.vector_entities.len(), 2);
    let Entity::Polyline { points, closed, layer } = &src.vector_entities[0] else {
        panic!("expected relative path polyline");
    };
    assert!(*closed);
    assert_eq!(layer, LAYER_THIN);
    assert!(point_eq(points[0], 10.0, 90.0));
    assert!(point_eq(points[1], 30.0, 90.0));
    assert!(point_eq(points[2], 40.0, 90.0));
    assert!(point_eq(points[3], 40.0, 70.0));
    assert_eq!(src.vector_entities[1].layer(), domain_cad::LAYER_CENTER);
}

#[test]
fn svg_group_transform_and_skipped_elements() {
    let svg = r#"<svg viewBox="0 0 100 100" width="100mm" height="100mm">
      <g transform="translate(10, 20)">
        <line x1="0" y1="0" x2="20" y2="0"/>
      </g>
      <text x="5" y="5">NOTE</text>
    </svg>"#;
    let src = IngestedSource::from_bytes("transform.svg", svg.as_bytes()).unwrap();
    assert_eq!(src.vector_entities.len(), 1);
    let Entity::Line { start, end, .. } = &src.vector_entities[0] else {
        panic!("expected line");
    };
    assert!(point_eq(*start, 10.0, 80.0) && point_eq(*end, 30.0, 80.0));
    assert!(src.ingest_notes.iter().any(|n| n.contains("跳过 1 个")));
}

#[test]
fn svg_viewbox_scaling_and_curve_flattening() {
    let svg = r#"<svg viewBox="0 0 200 100" width="400mm" height="200mm">
      <circle cx="10" cy="10" r="5"/>
      <path d="M 10 10 Q 30 40 50 10 C 70 -20 90 40 110 10"/>
    </svg>"#;
    let src = IngestedSource::from_bytes("scaled.svg", svg.as_bytes()).unwrap();
    assert_eq!(src.vector_entities.len(), 2);
    let Entity::Circle { center, radius, .. } = &src.vector_entities[0] else {
        panic!("expected circle");
    };
    assert!(point_eq(*center, 20.0, 180.0));
    assert!(approx(*radius, 10.0));
    let Entity::Polyline { points, closed, .. } = &src.vector_entities[1] else {
        panic!("expected flattened curve polyline");
    };
    assert!(!*closed);
    assert!(points.len() >= 20, "expected flattened curve points, got {}", points.len());
    assert!(point_eq(points[0], 20.0, 180.0));
    assert!(src.ingest_notes.iter().any(|n| n.contains("贝塞尔曲线")));
    assert!(src.ingest_notes.iter().any(|n| n.contains("2.0000")));
}

#[tokio::test]
async fn svg_runs_through_pipeline_end_to_end() {
    let src = IngestedSource::from_bytes("svg_plate.svg", SVG_BASIC.as_bytes()).unwrap();
    let out = run_pipeline(&src, &PipelineOptions::default()).await.unwrap();
    assert!(out.drawing.entities.len() >= 4);
    assert_eq!(out.drawing.source_kind, SourceKind::VectorExchange);
    assert_eq!(out.drawing.provenance.source_sha256, src.sha256);
    assert!(out.drawing.provenance.notes.contains("SVG 矢量图元"));
    assert!(out.drawing.provenance.provider == "vector-dxf-exact"
        || out.drawing.provenance.provider == "pdf-vector-extract");
}

#[test]
fn jpeg_decodes_offline_to_grayscale_and_runs_cv() {
    let sketch = sketch_gray();
    let bytes = encode_jpeg(&sketch);
    let src = IngestedSource::from_bytes("photo.jpg", &bytes).unwrap();
    assert_eq!(src.mime, "image/jpeg");
    assert_eq!(src.source_kind, SourceKind::HandSketch);
    let raster = src.raster.as_ref().unwrap();
    assert_eq!((raster.width, raster.height), (sketch.width, sketch.height));
    assert_eq!(raster.gray.len(), (sketch.width * sketch.height) as usize);
    assert!(src.ingest_notes.iter().any(|n| n.contains("离线解码")));
    let det = detect_geometry(raster);
    assert!(det.lines_detected >= 4, "JPEG CV lines: {}", det.lines_detected);
    assert!(det.circles_detected >= 1, "JPEG CV circles: {}", det.circles_detected);
}

#[test]
fn webp_decodes_offline_to_grayscale_and_runs_cv() {
    let sketch = sketch_gray();
    let bytes = encode_webp(&sketch);
    let src = IngestedSource::from_bytes("photo.webp", &bytes).unwrap();
    assert_eq!(src.mime, "image/webp");
    assert_eq!(src.source_kind, SourceKind::HandSketch);
    let raster = src.raster.as_ref().unwrap();
    assert_eq!((raster.width, raster.height), (sketch.width, sketch.height));
    assert_eq!(raster.gray[0], 255);
    let det = detect_geometry(raster);
    assert!(det.lines_detected >= 4, "WebP CV lines: {}", det.lines_detected);
    assert!(det.circles_detected >= 1, "WebP CV circles: {}", det.circles_detected);
}

#[test]
fn png_and_bmp_regression_roundtrip() {
    let sketch = sketch_gray();
    let png = sketch.to_png_bytes().unwrap();
    let png_src = IngestedSource::from_bytes("sketch.png", &png).unwrap();
    assert_eq!(png_src.mime, "image/png");
    assert_eq!(png_src.raster.as_ref().unwrap().gray, sketch.gray);

    let bmp = encode_bmp(&sketch);
    let bmp_src = IngestedSource::from_bytes("sketch.bmp", &bmp).unwrap();
    assert_eq!(bmp_src.mime, "image/bmp");
    let bmp_gray = &bmp_src.raster.as_ref().unwrap().gray;
    assert_eq!(bmp_gray.len(), sketch.gray.len());
    assert_eq!(bmp_gray[0], 255);
    assert_eq!(bmp_gray.iter().filter(|&&g| g < 60).count(), sketch.gray.iter().filter(|&&g| g < 60).count());

    let pgm = b"P5\n4 2\n255\n\x00\x40\x80\xff\x10\x20\x30\x40";
    let pgm_src = IngestedSource::from_bytes("legacy.pgm", pgm).unwrap();
    assert_eq!((pgm_src.raster.as_ref().unwrap().width, pgm_src.raster.as_ref().unwrap().height), (4, 2));
}

#[test]
fn dxf_text_clues_extract_dimensions_tolerances_fits_and_diameters() {
    let dxf = concat!(
        "0\nSECTION\n2\nENTITIES\n",
        "0\nLINE\n8\nOUTLINE\n10\n0\n20\n0\n11\n100\n21\n0\n",
        "0\nTEXT\n8\nDIM\n10\n5\n20\n5\n40\n3\n1\n%%c20 H7/g6\n",
        "0\nTEXT\n8\nDIM\n10\n5\n20\n10\n40\n3\n1\n120±0.05\n",
        "0\nMTEXT\n8\nDIM\n10\n5\n20\n15\n40\n3\n1\n50 +0.02/-0.01\n",
        "0\nTEXT\n8\nDIM\n10\n5\n20\n20\n40\n3\n1\nR12\n",
        "0\nTEXT\n8\nDIM\n10\n5\n20\n25\n40\n3\n1\n140\n",
        "0\nENDSEC\n0\nEOF\n"
    );
    let src = IngestedSource::from_bytes("clues.dxf", dxf.as_bytes()).unwrap();
    let notes = src.ingest_notes.join("\n");
    for expected in [
        "直径 Ø20",
        "配合 H7/g6",
        "对称公差 ±0.05",
        "单向公差 +0.02/-0.01",
        "半径 R12",
        "尺寸 140",
        "未据此推断或新增几何",
    ] {
        assert!(notes.contains(expected), "missing DXF clue `{expected}` in:\n{notes}");
    }
    assert_eq!(
        src.vector_entities.iter().filter(|e| !matches!(e, Entity::Text { .. })).count(),
        1,
        "DXF text clues must never invent geometry"
    );
}

#[test]
fn invalid_or_truncated_inputs_return_errors() {
    let bad = [
        ("broken.svg", &b"<svg><line x1=\"0\""[..]),
        ("not_svg.svg", &b"<html><body/></html>"[..]),
        ("empty.svg", &b""[..]),
        ("trunc.jpg", &b"\xff\xd8\xff"[..]),
        ("trunc.webp", &b"RIFF\x00\x00\x00\x00WEBP"[..]),
        ("trunc.png", &b"\x89PNG\r\n\x1a\n"[..]),
        ("trunc.bmp", &b"BM"[..]),
        ("unknown.bin", &b"\x00\x01\x02\x03"[..]),
    ];
    for (name, bytes) in bad {
        let res = IngestedSource::from_bytes(name, bytes);
        assert!(res.is_err(), "{name} should fail to ingest");
    }
}

#[test]
fn sha256_stability_across_formats() {
    let sketch = sketch_gray();
    let jpeg = encode_jpeg(&sketch);
    let pdf_free_svg = SVG_BASIC.as_bytes();
    let dxf = b"0\nSECTION\n2\nENTITIES\n0\nLINE\n8\nOUTLINE\n10\n0\n20\n0\n11\n50\n21\n0\n0\nENDSEC\n0\nEOF\n";
    let png = sketch.to_png_bytes().unwrap();

    for (name, bytes) in [
        ("stable.svg", pdf_free_svg),
        ("stable.jpg", jpeg.as_slice()),
        ("stable.png", png.as_slice()),
        ("stable.dxf", dxf.as_slice()),
    ] {
        let expected = hex::encode(Sha256::digest(bytes));
        let first = IngestedSource::from_bytes(name, bytes).unwrap();
        let second = IngestedSource::from_bytes(name, bytes).unwrap();
        assert_eq!(first.sha256, expected, "{name} SHA-256");
        assert_eq!(second.sha256, first.sha256, "{name} SHA-256 stability");
        assert_eq!(first.raw_bytes, bytes, "{name} raw bytes preserved");
    }
}

#[test]
fn aad_exported_svg_roundtrips_into_ingest() {
    use cad_engine::build_export_bundle;
    use domain_cad::{CadDrawing, PaperSize, Point2, TitleBlock};

    let mut d = CadDrawing::new(
        TitleBlock::default(),
        SourceKind::HandSketch,
        PaperSize::A4,
        "unit-test",
    );
    d.entities.push(Entity::line(
        Point2::new(10.0, 10.0),
        Point2::new(70.0, 10.0),
        LAYER_OUTLINE,
    ));
    d.entities.push(Entity::circle(
        Point2::new(40.0, 60.0),
        15.0,
        LAYER_OUTLINE,
    ));
    let bundle = build_export_bundle(&d, "APPROVED");
    let src = IngestedSource::from_bytes("export.svg", bundle.svg.as_bytes()).unwrap();
    assert!(src.vector_entities.len() >= 2, "exported SVG should yield geometry");
    assert!(src.ingest_notes.iter().any(|n| n.contains("纸张背景矩形")));
    assert!(src.vector_entities.iter().any(|e| matches!(e, Entity::Circle { radius, .. } if approx(*radius, 15.0))));
}
