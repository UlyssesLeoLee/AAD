use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use uuid::Uuid;

/// Standard engineering layer identifiers used across DXF, SVG and CAXA outputs.
pub const LAYER_OUTLINE: &str = "OUTLINE";
/// Thin continuous layer for hatches, extension lines and secondary geometry.
pub const LAYER_THIN: &str = "THIN";
/// Centerline layer (axis of symmetry, hole axes).
pub const LAYER_CENTER: &str = "CENTER";
/// Hidden/dashed layer.
pub const LAYER_HIDDEN: &str = "HIDDEN";
/// Dimension annotation layer.
pub const LAYER_DIM: &str = "DIM";
/// GB/T drawing frame layer.
pub const LAYER_FRAME: &str = "FRAME";
/// Title block and BOM annotation layer.
pub const LAYER_TITLE: &str = "TITLE";

/// A 2D point in millimetres (CAD Y-up convention).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point2 {
    /// Horizontal coordinate in mm.
    pub x: f64,
    /// Vertical coordinate in mm.
    pub y: f64,
}

impl Point2 {
    /// Construct a point.
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    /// Euclidean distance to another point in mm.
    pub fn distance_to(self, other: Self) -> f64 {
        (self.x - other.x).hypot(self.y - other.y)
    }

    /// Linear interpolation between `self` and `other` by factor `t`.
    pub fn lerp(self, other: Self, t: f64) -> Self {
        Self {
            x: self.x + (other.x - self.x) * t,
            y: self.y + (other.y - self.y) * t,
        }
    }

    /// Round coordinates to a millimetre precision grid (e.g. `0.01` = 0.01 mm).
    pub fn snap(self, grid_mm: f64) -> Self {
        if grid_mm <= 0.0 {
            return self;
        }
        Self {
            x: (self.x / grid_mm).round() * grid_mm,
            y: (self.y / grid_mm).round() * grid_mm,
        }
    }
}

/// Axis-aligned bounding box in drawing millimetres.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BoundingBox {
    /// Minimum X.
    pub min_x: f64,
    /// Minimum Y.
    pub min_y: f64,
    /// Maximum X.
    pub max_x: f64,
    /// Maximum Y.
    pub max_y: f64,
}

impl BoundingBox {
    /// Width of the bounding box in mm.
    pub fn width(&self) -> f64 {
        (self.max_x - self.min_x).max(0.0)
    }

    /// Height of the bounding box in mm.
    pub fn height(&self) -> f64 {
        (self.max_y - self.min_y).max(0.0)
    }

    /// Centre point of the bounding box.
    pub fn center(&self) -> Point2 {
        Point2::new((self.min_x + self.max_x) * 0.5, (self.min_y + self.max_y) * 0.5)
    }

    /// Include a point into the box.
    pub fn include_point(&mut self, p: Point2) {
        self.min_x = self.min_x.min(p.x);
        self.min_y = self.min_y.min(p.y);
        self.max_x = self.max_x.max(p.x);
        self.max_y = self.max_y.max(p.y);
    }

    /// Include another box.
    pub fn include_box(&mut self, other: &Self) {
        self.min_x = self.min_x.min(other.min_x);
        self.min_y = self.min_y.min(other.min_y);
        self.max_x = self.max_x.max(other.max_x);
        self.max_y = self.max_y.max(other.max_y);
    }
}

/// Line style / linetype family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineStyle {
    /// Continuous solid stroke.
    Continuous,
    /// Dashed hidden stroke.
    Dashed,
    /// Chain (long-dash short-dash) centerline stroke.
    Center,
}

/// CAD layer definition (color is AutoCAD ACI index + hex preview color).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    /// Unique layer name (ASCII names maximise cross-CAD portability).
    pub name: String,
    /// Human-readable Chinese description.
    pub label_zh: String,
    /// AutoCAD Color Index (ACI, 1..=255).
    pub aci_color: u16,
    /// CSS hex color used for SVG/web preview.
    pub preview_color: String,
    /// Linetype family.
    pub line_style: LineStyle,
    /// Nominal lineweight in mm (GB/T 4457.4 uses 0.5 / 0.25 ratio).
    pub lineweight_mm: f64,
    /// Whether the layer is visible in preview.
    pub visible: bool,
}

impl Layer {
    /// Built-in mechanical drafting layer table compatible with CAXA/AutoCAD conventions.
    pub fn mechanical_defaults() -> Vec<Self> {
        vec![
            Self {
                name: LAYER_OUTLINE.to_string(),
                label_zh: "粗实线（可见轮廓）".to_string(),
                aci_color: 7,
                preview_color: "#e5e7eb".to_string(),
                line_style: LineStyle::Continuous,
                lineweight_mm: 0.5,
                visible: true,
            },
            Self {
                name: LAYER_THIN.to_string(),
                label_zh: "细实线".to_string(),
                aci_color: 8,
                preview_color: "#9ca3af".to_string(),
                line_style: LineStyle::Continuous,
                lineweight_mm: 0.25,
                visible: true,
            },
            Self {
                name: LAYER_CENTER.to_string(),
                label_zh: "中心线（轴线）".to_string(),
                aci_color: 1,
                preview_color: "#ef4444".to_string(),
                line_style: LineStyle::Center,
                lineweight_mm: 0.25,
                visible: true,
            },
            Self {
                name: LAYER_HIDDEN.to_string(),
                label_zh: "虚线（不可见轮廓）".to_string(),
                aci_color: 4,
                preview_color: "#22d3ee".to_string(),
                line_style: LineStyle::Dashed,
                lineweight_mm: 0.25,
                visible: true,
            },
            Self {
                name: LAYER_DIM.to_string(),
                label_zh: "尺寸与公差标注".to_string(),
                aci_color: 3,
                preview_color: "#34d399".to_string(),
                line_style: LineStyle::Continuous,
                lineweight_mm: 0.25,
                visible: true,
            },
            Self {
                name: LAYER_FRAME.to_string(),
                label_zh: "图幅边框".to_string(),
                aci_color: 7,
                preview_color: "#94a3b8".to_string(),
                line_style: LineStyle::Continuous,
                lineweight_mm: 0.5,
                visible: true,
            },
            Self {
                name: LAYER_TITLE.to_string(),
                label_zh: "标题栏与明细栏".to_string(),
                aci_color: 2,
                preview_color: "#fbbf24".to_string(),
                line_style: LineStyle::Continuous,
                lineweight_mm: 0.25,
                visible: true,
            },
        ]
    }
}

/// 2D CAD geometric entity in millimetres.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Entity {
    /// Straight line segment.
    Line {
        /// Start point.
        start: Point2,
        /// End point.
        end: Point2,
        /// Owning layer name.
        layer: String,
    },
    /// Full circle.
    Circle {
        /// Centre point.
        center: Point2,
        /// Radius in mm.
        radius: f64,
        /// Owning layer name.
        layer: String,
    },
    /// Circular arc with counter-clockwise angles in degrees (0° = +X axis).
    Arc {
        /// Centre point.
        center: Point2,
        /// Radius in mm.
        radius: f64,
        /// Start angle in degrees.
        start_angle_deg: f64,
        /// End angle in degrees (CCW from `start_angle_deg`).
        end_angle_deg: f64,
        /// Owning layer name.
        layer: String,
    },
    /// Polyline (closed or open).
    Polyline {
        /// Ordered vertices.
        points: Vec<Point2>,
        /// Whether segment from last vertex back to first exists.
        closed: bool,
        /// Owning layer name.
        layer: String,
    },
    /// Single-line text annotation.
    Text {
        /// Insertion baseline start point.
        position: Point2,
        /// Cap height in mm.
        height: f64,
        /// Text content.
        value: String,
        /// Rotation in degrees CCW.
        rotation_deg: f64,
        /// Owning layer name.
        layer: String,
    },
}

impl Entity {
    /// Owning layer name.
    pub fn layer(&self) -> &str {
        match self {
            Self::Line { layer, .. }
            | Self::Circle { layer, .. }
            | Self::Arc { layer, .. }
            | Self::Polyline { layer, .. }
            | Self::Text { layer, .. } => layer,
        }
    }

    /// Convenience constructor for a line on a named layer.
    pub fn line(start: Point2, end: Point2, layer: &str) -> Self {
        Self::Line {
            start,
            end,
            layer: layer.to_string(),
        }
    }

    /// Convenience constructor for a circle on a named layer.
    pub fn circle(center: Point2, radius: f64, layer: &str) -> Self {
        Self::Circle {
            center,
            radius,
            layer: layer.to_string(),
        }
    }

    /// Convenience constructor for text on a named layer.
    pub fn text(position: Point2, height: f64, value: impl Into<String>, layer: &str) -> Self {
        Self::Text {
            position,
            height,
            value: value.into(),
            rotation_deg: 0.0,
            layer: layer.to_string(),
        }
    }

    /// Transform a copy of the entity by uniform scale and translation.
    pub fn scaled_translated(&self, scale: f64, dx: f64, dy: f64) -> Self {
        let map_p = |p: Point2| Point2::new(p.x * scale + dx, p.y * scale + dy);
        match self {
            Self::Line { start, end, layer } => Self::line(map_p(*start), map_p(*end), layer),
            Self::Circle {
                center,
                radius,
                layer,
            } => Self::circle(map_p(*center), radius * scale.abs(), layer),
            Self::Arc {
                center,
                radius,
                start_angle_deg,
                end_angle_deg,
                layer,
            } => Self::Arc {
                center: map_p(*center),
                radius: radius * scale.abs(),
                start_angle_deg: *start_angle_deg,
                end_angle_deg: *end_angle_deg,
                layer: layer.clone(),
            },
            Self::Polyline {
                points,
                closed,
                layer,
            } => Self::Polyline {
                points: points.iter().map(|p| map_p(*p)).collect(),
                closed: *closed,
                layer: layer.clone(),
            },
            Self::Text {
                position,
                height,
                value,
                rotation_deg,
                layer,
            } => Self::Text {
                position: map_p(*position),
                height: height * scale.abs(),
                value: value.clone(),
                rotation_deg: *rotation_deg,
                layer: layer.clone(),
            },
        }
    }

    /// Axis-aligned bounds contributed by this entity (text approximated by character width).
    pub fn bounds(&self) -> Option<BoundingBox> {
        let mut b = match self {
            Self::Line { start, end, .. } => {
                let mut b = BoundingBox {
                    min_x: start.x.min(end.x),
                    min_y: start.y.min(end.y),
                    max_x: start.x.max(end.x),
                    max_y: start.y.max(end.y),
                };
                b.include_point(*start);
                b.include_point(*end);
                b
            }
            Self::Circle { center, radius, .. } => BoundingBox {
                min_x: center.x - radius,
                min_y: center.y - radius,
                max_x: center.x + radius,
                max_y: center.y + radius,
            },
            Self::Arc {
                center,
                radius,
                start_angle_deg,
                end_angle_deg,
                ..
            } => {
                let start = arc_point(*center, *radius, *start_angle_deg);
                let end = arc_point(*center, *radius, *end_angle_deg);
                let mut b = BoundingBox {
                    min_x: start.x.min(end.x),
                    min_y: start.y.min(end.y),
                    max_x: start.x.max(end.x),
                    max_y: start.y.max(end.y),
                };
                for q in 0..=24 {
                    let t = q as f64 / 24.0;
                    b.include_point(arc_point(*center, *radius, start_angle_deg + (end_angle_deg - start_angle_deg) * t));
                }
                b
            }
            Self::Polyline { points, .. } => {
                let first = *points.first()?;
                let mut b = BoundingBox {
                    min_x: first.x,
                    min_y: first.y,
                    max_x: first.x,
                    max_y: first.y,
                };
                for p in points.iter().skip(1) {
                    b.include_point(*p);
                }
                b
            }
            Self::Text {
                position,
                height,
                value,
                ..
            } => {
                let width = value.chars().count() as f64 * height * 0.72;
                BoundingBox {
                    min_x: position.x,
                    min_y: position.y - height * 0.2,
                    max_x: position.x + width,
                    max_y: position.y + height,
                }
            }
        };
        b.min_x = b.min_x.min(b.max_x);
        b.min_y = b.min_y.min(b.max_y);
        Some(b)
    }
}

/// Compute a point on a circle at `angle_deg` degrees CCW from +X.
pub fn arc_point(center: Point2, radius: f64, angle_deg: f64) -> Point2 {
    let rad = angle_deg.to_radians();
    Point2::new(center.x + radius * rad.cos(), center.y + radius * rad.sin())
}

/// Geometric relationship type inferred or specified for a CAD model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConstraintKind {
    /// Line is horizontal.
    Horizontal,
    /// Line is vertical.
    Vertical,
    /// Two entities share a centre point.
    Concentric,
    /// Two points/entities touch.
    Coincident,
    /// Two lines are parallel.
    Parallel,
    /// Two lines are perpendicular.
    Perpendicular,
    /// Two radii/lengths are equal.
    Equal,
    /// Feature is symmetric about an axis.
    Symmetric,
    /// Radius is dimensioned/fixed.
    FixedRadius,
    /// Tangent continuity.
    Tangent,
}

/// Geometric constraint linked to entity indices in `CadDrawing::entities`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Constraint {
    /// Kind of constraint.
    pub kind: ConstraintKind,
    /// Zero-based indices into `CadDrawing::entities`.
    pub entity_indices: Vec<usize>,
    /// Optional numeric parameter (mm or degrees).
    #[serde(default)]
    pub value: Option<f64>,
}

/// Tolerance representation for a linear or radial dimension.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tolerance {
    /// Upper deviation in mm (or symmetric ± value).
    pub upper: f64,
    /// Lower deviation in mm (negative or 0 for unilateral minus).
    pub lower: f64,
    /// Optional fit designation such as `H7` / `g6` rendered after nominal value.
    #[serde(default)]
    pub fit: Option<String>,
}

impl Tolerance {
    /// Symmetric tolerance `±v`.
    pub fn symmetric(v: f64) -> Self {
        Self {
            upper: v,
            lower: -v,
            fit: None,
        }
    }

    /// Render dimension display string for a nominal value.
    pub fn label(&self, nominal: f64) -> String {
        let nominal_s = trim_float(nominal);
        if let Some(fit) = &self.fit {
            return format!("{nominal_s} {fit}");
        }
        if (self.upper - (-self.lower)).abs() < 1e-9 && (self.upper + self.lower).abs() < 1e-9 {
            format!("{nominal_s}±{}", trim_float(self.upper))
        } else {
            let signed = |v: f64| {
                let body = trim_float(v.abs());
                if v >= 0.0 {
                    format!("+{body}")
                } else {
                    format!("-{body}")
                }
            };
            format!("{nominal_s}({}/{})", signed(self.upper), signed(self.lower))
        }
    }
}

/// Format number without trailing zeros.
pub fn trim_float(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 {
        format!("{}", v.round() as i64)
    } else {
        let s = format!("{v:.3}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// Geometric dimension annotation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Dimension {
    /// Horizontal or vertical linear size between two points.
    Linear {
        /// First measured point (drawing coordinates).
        p1: Point2,
        /// Second measured point (drawing coordinates).
        p2: Point2,
        /// Offset of dimension line from measurement segment (mm; sign sets side).
        offset_mm: f64,
        /// Whether measurement is horizontal (`true`) or vertical (`false`).
        horizontal: bool,
        /// Optional explicit text override.
        #[serde(default)]
        text: Option<String>,
        /// Optional tolerance.
        #[serde(default)]
        tolerance: Option<Tolerance>,
        /// Annotation layer.
        #[serde(default = "default_dim_layer")]
        layer: String,
    },
    /// Diameter dimension of a circle/arc.
    Diameter {
        /// Circle centre.
        center: Point2,
        /// Diameter value in mm.
        diameter: f64,
        /// Leader angle in degrees.
        angle_deg: f64,
        /// Optional text override.
        #[serde(default)]
        text: Option<String>,
        /// Optional tolerance.
        #[serde(default)]
        tolerance: Option<Tolerance>,
        /// Annotation layer.
        #[serde(default = "default_dim_layer")]
        layer: String,
    },
    /// Radius dimension of an arc/circle.
    Radius {
        /// Arc/circle centre.
        center: Point2,
        /// Radius value in mm.
        radius: f64,
        /// Leader angle in degrees.
        angle_deg: f64,
        /// Optional text override.
        #[serde(default)]
        text: Option<String>,
        /// Annotation layer.
        #[serde(default = "default_dim_layer")]
        layer: String,
    },
}

fn default_dim_layer() -> String {
    LAYER_DIM.to_string()
}

/// BOM (明细栏) row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BomItem {
    /// Item sequence number (1-based).
    pub item_no: u32,
    /// Part / standard number (代号).
    pub code: String,
    /// Part name (名称).
    pub name: String,
    /// Quantity (数量).
    pub quantity: u32,
    /// Material mark (材料标记).
    pub material: String,
    /// Remark (备注) e.g. spec or surface finish.
    pub remark: String,
}

/// Source category of an AAD drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// Hand-drawn sketch photograph / scan.
    HandSketch,
    /// Design drawing image or vector PDF.
    DesignDrawing,
    /// Existing DXF/DWG exchange file re-imported and cleaned.
    VectorExchange,
    /// Parametric / template-driven generation (哑图参数化).
    ParametricTemplate,
}

/// GB/T 14689 standard drawing sheet sizes (landscape orientation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum PaperSize {
    /// A0 841×1189 landscape (1189×841).
    A0,
    /// A1 841×594.
    A1,
    /// A2 594×420.
    A2,
    /// A3 420×297.
    A3,
    /// A4 297×210 (portrait 210×297 supported via `portrait`).
    A4,
}

impl PaperSize {
    /// Landscape outer dimensions `(width_mm, height_mm)`; A4 defaults to landscape 297×210.
    pub fn dimensions_mm(self) -> (f64, f64) {
        match self {
            Self::A0 => (1189.0, 841.0),
            Self::A1 => (841.0, 594.0),
            Self::A2 => (594.0, 420.0),
            Self::A3 => (420.0, 297.0),
            Self::A4 => (297.0, 210.0),
        }
    }

    /// Binding margin (`a`) and outer margin (`c`) per GB/T 14689.
    pub fn margins_mm(self) -> (f64, f64) {
        match self {
            Self::A0 | Self::A1 => (25.0, 10.0),
            Self::A2 | Self::A3 | Self::A4 => (25.0, 5.0),
        }
    }
}

impl Default for PaperSize {
    fn default() -> Self {
        Self::A3
    }
}

/// Title block fields aligned with GB/T 10609.1 style metadata and CAXA PDM properties.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TitleBlock {
    /// Drawing number (图号).
    pub drawing_no: String,
    /// Part/drawing title (图样名称).
    pub title: String,
    /// Material mark (材料标记).
    pub material: String,
    /// Scale label e.g. `1:1` (比例).
    pub scale_label: String,
    /// Estimated mass kg (重量), optional.
    #[serde(default)]
    pub mass_kg: Option<f64>,
    /// Designer (设计).
    pub designer: String,
    /// Reviewer (校核).
    pub checker: String,
    /// Approver (批准/工艺审核).
    pub approver: String,
    /// Enterprise / team name (单位名称).
    pub company: String,
    /// Sheet number within multi-sheet set (第几张).
    pub sheet_no: u32,
    /// Total sheets (共几张).
    pub sheets_total: u32,
}

impl Default for TitleBlock {
    fn default() -> Self {
        Self {
            drawing_no: "AAD-0001".to_string(),
            title: "AI 生成零件图".to_string(),
            material: "45钢".to_string(),
            scale_label: "1:1".to_string(),
            mass_kg: None,
            designer: "AAD-Agent".to_string(),
            checker: String::new(),
            approver: String::new(),
            company: "Ulysses Engineering".to_string(),
            sheet_no: 1,
            sheets_total: 1,
        }
    }
}

/// Traceability metadata linking a CAD drawing back to its source and AI pipeline run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DrawingProvenance {
    /// Original source file name.
    pub source_filename: String,
    /// SHA-256 hex digest of raw source bytes.
    pub source_sha256: String,
    /// Provider identifier that produced the draft (e.g. `vector-dxf-exact`, `heuristic-cv`, `openai-vision:<model>`).
    pub provider: String,
    /// Human-readable explanation of what was extracted / assumed.
    pub notes: String,
    /// Overall recognition confidence 0..=1.
    pub confidence: f64,
    /// Pipeline creation timestamp (UTC).
    pub created_at: DateTime<Utc>,
}

/// Complete 2D CAD drawing model shared across pipeline, persistence, web UI and exporters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CadDrawing {
    /// Unique drawing UUID.
    pub id: Uuid,
    /// Drawing metadata / title block fields.
    pub title_block: TitleBlock,
    /// Source category.
    pub source_kind: SourceKind,
    /// Paper sheet size.
    pub paper: PaperSize,
    /// Drawing scale denominator/numerator ratio (2.0 = 2:1 magnification, 0.5 = 1:2 reduction).
    pub scale_factor: f64,
    /// Layers table.
    pub layers: Vec<Layer>,
    /// Primary geometry entities (in drawing coordinates, mm).
    pub entities: Vec<Entity>,
    /// Dimensions and tolerances.
    pub dimensions: Vec<Dimension>,
    /// Geometric constraints.
    pub constraints: Vec<Constraint>,
    /// BOM / parts list.
    pub bom: Vec<BomItem>,
    /// Traceability and confidence metadata.
    pub provenance: DrawingProvenance,
}

impl CadDrawing {
    /// Construct an empty drawing on default mechanical layers for the given paper.
    pub fn new(title_block: TitleBlock, source_kind: SourceKind, paper: PaperSize, provider: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            title_block,
            source_kind,
            paper,
            scale_factor: 1.0,
            layers: Layer::mechanical_defaults(),
            entities: Vec::new(),
            dimensions: Vec::new(),
            constraints: Vec::new(),
            bom: Vec::new(),
            provenance: DrawingProvenance {
                source_filename: "unknown".to_string(),
                source_sha256: String::new(),
                provider: provider.into(),
                notes: String::new(),
                confidence: 0.0,
                created_at: Utc::now(),
            },
        }
    }

    /// Bounding box of non-frame geometry (excludes `FRAME` and `TITLE` layers).
    pub fn geometry_bounds(&self) -> Option<BoundingBox> {
        let mut iter = self
            .entities
            .iter()
            .filter(|e| !matches!(e.layer(), LAYER_FRAME | LAYER_TITLE))
            .filter_map(Entity::bounds);
        let first = iter.next()?;
        let mut acc = first;
        for b in iter {
            acc.include_box(&b);
        }
        for d in &self.dimensions {
            // Include dimension origin extents roughly via p1/p2 when present.
            if let Dimension::Linear { p1, p2, .. } = d {
                acc.include_point(*p1);
                acc.include_point(*p2);
            }
        }
        Some(acc)
    }

    /// Compute overall bounding box including frame and dimensions.
    pub fn total_bounds(&self) -> Option<BoundingBox> {
        let mut iter = self.entities.iter().filter_map(Entity::bounds);
        let first = iter.next()?;
        let mut acc = first;
        for b in iter {
            acc.include_box(&b);
        }
        Some(acc)
    }

    /// Ordered set of unique layer names referenced by entities.
    pub fn used_layer_names(&self) -> BTreeSet<String> {
        self.entities.iter().map(|e| e.layer().to_string()).collect()
    }

    /// Look up a layer definition by name.
    pub fn layer(&self, name: &str) -> Option<&Layer> {
        self.layers.iter().find(|l| l.name == name)
    }

    /// Scale label like `1:1` derived from `scale_factor`.
    pub fn scale_label(&self) -> String {
        if (self.scale_factor - self.scale_factor.round()).abs() < 1e-6 {
            format!("{}:1", trim_float(self.scale_factor))
        } else if self.scale_factor > 0.0 {
            format!("1:{}", trim_float(1.0 / self.scale_factor))
        } else {
            "1:1".to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tolerance_labels_and_layer_defaults_work() {
        assert_eq!(Tolerance::symmetric(0.1).label(120.0), "120±0.1");
        assert_eq!(
            Tolerance {
                upper: 0.025,
                lower: 0.0,
                fit: None
            }
            .label(20.0),
            "20(+0.025/+0)"
        );
        assert_eq!(
            Tolerance {
                upper: 0.0,
                lower: -0.013,
                fit: Some("H7".to_string())
            }
            .label(20.0),
            "20 H7"
        );
        let layers = Layer::mechanical_defaults();
        assert_eq!(layers.len(), 7);
        let mut d = CadDrawing::new(TitleBlock::default(), SourceKind::HandSketch, PaperSize::A4, "test");
        assert!(d.geometry_bounds().is_none());
        d.entities.push(Entity::line(Point2::new(0.0, 0.0), Point2::new(40.0, 0.0), LAYER_OUTLINE));
        assert_eq!(d.geometry_bounds().unwrap().width(), 40.0);
        assert_eq!(PaperSize::A3.dimensions_mm(), (420.0, 297.0));
    }
}
