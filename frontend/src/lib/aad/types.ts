/** Types mirroring `domain-cad`, `cad-engine` and `aad-studio` JSON payloads. */

export interface Point2 {
  x: number;
  y: number;
}

export interface Layer {
  name: string;
  label_zh: string;
  aci_color: number;
  preview_color: string;
  line_style: string;
  lineweight_mm: number;
  visible: boolean;
}

export type CadEntity =
  | { type: "line"; start: Point2; end: Point2; layer: string }
  | { type: "circle"; center: Point2; radius: number; layer: string }
  | { type: "arc"; center: Point2; radius: number; start_angle_deg: number; end_angle_deg: number; layer: string }
  | { type: "polyline"; points: Point2[]; closed: boolean; layer: string }
  | { type: "text"; position: Point2; height: number; value: string; rotation_deg: number; layer: string };

export interface BomItem {
  item_no: number;
  code: string;
  name: string;
  quantity: number;
  material: string;
  remark: string;
}

export interface CadDrawing {
  id: string;
  title_block: {
    drawing_no: string;
    title: string;
    material: string;
    scale_label: string;
    mass_kg?: number | null;
    designer: string;
    checker: string;
    approver: string;
    company: string;
    sheet_no: number;
    sheets_total: number;
  };
  source_kind: string;
  paper: string;
  scale_factor: number;
  layers: Layer[];
  entities: CadEntity[];
  dimensions: unknown[];
  constraints: unknown[];
  bom: BomItem[];
  provenance: {
    source_filename: string;
    source_sha256: string;
    provider: string;
    notes: string;
    confidence: number;
    created_at: string;
  };
}

export interface QualityIssue {
  code: string;
  severity: "info" | "warning" | "error";
  message: string;
  entity_index?: number | null;
}

export interface QualityReport {
  passed: boolean;
  score: number;
  geometry_entity_count: number;
  dimension_count: number;
  constraint_count: number;
  bom_count: number;
  paper_fit_ok: boolean;
  issues: QualityIssue[];
}

export interface ExportBundle {
  dxf: string;
  svg: string;
  autocad_lisp: string;
  autocad_scr: string;
  caxa_vbs: string;
  bom_csv: string;
  plm_manifest: Record<string, unknown>;
}

export interface TraceEntry {
  editor: string;
  edited_at: string;
  change: string;
}

export interface CadJob {
  id: string;
  work_item_id: string;
  workflow_instance_id: string;
  state: string;
  lane_name: string;
  created_at: string;
  updated_at: string;
  filename: string;
  options: Record<string, unknown>;
  drawing: CadDrawing;
  quality: QualityReport;
  regularization: Record<string, number>;
  bundle: ExportBundle;
  nema_source: string;
  nema_ast: NemaStrictAst;
  nema_revision: number;
  traces: TraceEntry[];
  last_error?: string | null;
  approved_by?: string | null;
}

/** Loose AST shape matching NemaStrictDocument so taskViewFromStrictDocument can consume it. */
export interface NemaStrictAst {
  domains: Array<{
    mode: string;
    id: string;
    revision: string;
    columns: string[] | null;
    explicit_header: boolean;
    declared_width: number | null;
    records: Array<Array<{ kind: string; value?: string }>>;
  }>;
}

export interface JobSummary {
  id: string;
  state: string;
  lane_name: string;
  title: string;
  drawing_no: string;
  material: string;
  provider: string;
  confidence: number;
  entity_count: number;
  dimension_count: number;
  bom_count: number;
  approved_by?: string | null;
  last_error?: string | null;
  updated_at: string;
  quality: {
    passed: boolean;
    score: number;
    entity_count: number;
    dimension_count: number;
    warning_count: number;
  };
}

export interface WorkspaceOverview {
  service: string;
  brand: string;
  project: { id: string; display_name: string; slug: string };
  policy: { merge_gate: boolean; commit_requires_user: boolean; pr_creation_requires_user: boolean };
  lanes: Array<{ id: string; name: string; description?: string | null }>;
  workflow: {
    id: string;
    name: string;
    states: Array<{ id: string; name: string; category: string; is_initial: boolean; is_terminal: boolean }>;
    transitions: Array<{ id: string; from: string; to: string; guard: unknown }>;
  };
  jobs: JobSummary[];
  recent_audits: Array<{ id: number; action_type: string; result: string; payload: Record<string, unknown>; valid_from: string }>;
  providers: {
    heuristic: boolean;
    vision_key_configured: boolean;
    vision_base_url: string;
    vision_model: string;
  };
  data_dir: string;
}

export interface PipelineOptionsInput {
  provider?: string;
  paper?: string;
  scale_factor?: number;
  drawing_no?: string;
  title?: string;
  material?: string;
  reference_target_mm?: number;
  point_snap_mm?: number;
  prompt_hint?: string;
}

export interface ExportResult {
  job_id: string;
  drawing_no: string;
  production: boolean;
  action: string;
  stage_mark: string;
  workflow_state: string;
  dir: string;
  files: string[];
  replayed: boolean;
}
