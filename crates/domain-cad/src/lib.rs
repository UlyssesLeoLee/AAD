//! `domain-cad` — AAD (AI Auto Drafting) 核心 CAD 领域模型与图面合成。
//!
//! 提供图层、二维图元、几何约束、尺寸公差、BOM 明细、GB/T 图框/标题栏与 SVG 预览。
//! 与 Star 的关系：本 crate 只负责 CAD 纯领域语义，项目/看板/工作流由 `aad-studio`
//! 复用 Star `domain-project` / `domain-workflow` / `nema-codec` / `action-engine` 承载。

#![forbid(unsafe_code)]

mod frame;
mod model;
mod svg;

pub use frame::{
    build_frame_and_title, composed_sheet_entities, compute_placement, dimension_entities_on_sheet,
    inner_frame_rect, linear_dimension_entities, paper_bounds, SheetPlacement,
};
pub use model::{
    arc_point, trim_float, BomItem, BoundingBox, CadDrawing, Constraint, ConstraintKind, Dimension,
    DrawingProvenance, Entity, Layer, LineStyle, PaperSize, Point2, SourceKind, TitleBlock, Tolerance,
    LAYER_CENTER, LAYER_DIM, LAYER_FRAME, LAYER_HIDDEN, LAYER_OUTLINE, LAYER_THIN, LAYER_TITLE,
};
pub use svg::{render_svg, SvgRenderOptions};
