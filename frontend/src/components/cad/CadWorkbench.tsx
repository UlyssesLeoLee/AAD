"use client";

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Download,
  FileText,
  Layers,
  RefreshCw,
  ShieldCheck,
  Sparkles,
  Upload,
  Workflow,
} from "lucide-react";
import {
  approveJob,
  createJobFromFile,
  createTextJob,
  exportJob,
  getJob,
  getWorkspace,
  jobFileUrl,
  releaseJob,
  reworkJob,
  runDemo,
  stateBadgeClass,
  AadApiError,
} from "@/lib/aad/client";
import type { CadJob, JobSummary, WorkspaceOverview } from "@/lib/aad/types";
import { taskViewFromStrictDocument, type NemaStrictDocument } from "@/lib/nema/nema";
import {
  EMPTY_JOB_FILTER,
  filterJobs,
  type JobFilter,
} from "@/lib/aad/jobFilters";
import {
  initialLayerVisibility,
  toggleLayer,
  visibleLayers,
  type LayerVisibilityState,
  type Point2,
} from "@/lib/aad/viewControls";
import { JobFilterBar } from "./JobFilterBar";
import { SvgLayerCanvas } from "./SvgLayerCanvas";
import { TraceTimeline } from "./TraceTimeline";

const FLOW_STATES = ["INTAKE", "RECONSTRUCT", "VERIFY", "REVIEW", "APPROVED", "RELEASED"];
const STATE_LABELS: Record<string, string> = {
  INTAKE: "资料接入",
  RECONSTRUCT: "AI 重建",
  VERIFY: "几何校核",
  REVIEW: "人工校审",
  APPROVED: "已批准",
  RELEASED: "已归档",
  REWORK: "返工重建",
  BLOCKED: "阻塞待处理",
};

const DOWNLOAD_ITEMS: Array<{ kind: string; label: string; hint: string }> = [
  { kind: "dxf", label: "DXF", hint: "CAXA 电子图板 / AutoCAD / 中望CAD 直接打开" },
  { kind: "svg", label: "SVG", hint: "矢量预览图（含图框/标题栏）" },
  { kind: "lsp", label: "AutoLISP", hint: "AutoCAD APPLOAD 加载后输入 AAD_IMPORT" },
  { kind: "scr", label: "SCR", hint: "AutoCAD SCRIPT 命令脚本" },
  { kind: "vbs", label: "CAXA VBS", hint: "CAXA COM (CAXA.Application) 自动绘制脚本" },
  { kind: "csv", label: "BOM CSV", hint: "明细栏清单表格" },
  { kind: "plm", label: "PLM JSON", hint: "PDM 属性映射与 SHA-256 溯源清单" },
  { kind: "nema", label: ".nema", hint: "Star 文件即任务规约侧车" },
];

export function CadWorkbench() {
  const [workspace, setWorkspace] = useState<WorkspaceOverview | null>(null);
  const [connected, setConnected] = useState(false);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [job, setJob] = useState<CadJob | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState<string | null>(null);
  const [notice, setNotice] = useState<{ tone: "ok" | "err" | "info"; text: string } | null>(null);

  // Ingest form state
  const [file, setFile] = useState<File | null>(null);
  const [previewUrl, setPreviewUrl] = useState<string | null>(null);
  const [provider, setProvider] = useState("heuristic");
  const [targetMm, setTargetMm] = useState("");
  const [drawingNo, setDrawingNo] = useState("");
  const [material, setMaterial] = useState("");
  const [paramText, setParamText] = useState("法兰盘 外径120 内孔40 四个直径10螺栓孔 厚20");

  // Review / export guard state
  const [role, setRole] = useState("lead");
  const [reworkReason, setReworkReason] = useState("请复核关键尺寸与公差标注");
  const [confirmChecked, setConfirmChecked] = useState(false);
  const [exportResult, setExportResult] = useState<string | null>(null);
  const [viewMode, setViewMode] = useState<"preview" | "compare" | "nema">("preview");
  const [zoom, setZoom] = useState(1);
  const [pan, setPan] = useState<Point2>({ x: 0, y: 0 });
  const [compareRatio, setCompareRatio] = useState(0.5);
  const [layerVisibility, setLayerVisibility] = useState<LayerVisibilityState>({});
  const [svgText, setSvgText] = useState("");
  const [showNemaRaw, setShowNemaRaw] = useState(false);
  const [jobFilter, setJobFilter] = useState<JobFilter>(EMPTY_JOB_FILTER);

  const fileInputRef = useRef<HTMLInputElement>(null);
  const previewUrlRef = useRef<string | null>(null);

  const refreshJobDetail = useCallback(async (id: string) => {
    const detail = await getJob(id);
    setJob(detail);
    return detail;
  }, []);

  const refreshWorkspace = useCallback(async () => {
    const ws = await getWorkspace();
    setWorkspace(ws);
    setConnected(true);
    return ws;
  }, []);

  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const ws = await refreshWorkspace();
        if (cancelled) return;
        const first = ws.jobs[0];
        if (first) {
          setSelectedId(first.id);
          await refreshJobDetail(first.id);
        }
      } catch (e) {
        if (cancelled) return;
        setConnected(false);
        setNotice({
          tone: "err",
          text: e instanceof AadApiError ? e.message : "无法连接 AAD Studio 后端服务（端口 8787）",
        });
      } finally {
        if (!cancelled) setLoading(false);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [refreshWorkspace, refreshJobDetail]);

  useEffect(() => {
    return () => {
      if (previewUrlRef.current) URL.revokeObjectURL(previewUrlRef.current);
    };
  }, []);

  // Reset per-job viewport state when a different drawing is selected.
  useEffect(() => {
    setLayerVisibility(initialLayerVisibility(job?.drawing.layers ?? []));
    setZoom(1);
    setPan({ x: 0, y: 0 });
    setCompareRatio(0.5);
  }, [job?.id]);

  // Fetch the real backend SVG text so layer groups can be attributed and toggled.
  // Falls back to `job.bundle.svg` from the detail payload when fetch fails.
  useEffect(() => {
    if (!job) {
      setSvgText("");
      return;
    }
    let cancelled = false;
    setSvgText(job.bundle.svg);
    (async () => {
      try {
        const res = await fetch(jobFileUrl(job.id, "svg"), { cache: "no-store" });
        if (!res.ok) return;
        const text = await res.text();
        if (!cancelled && text.trim().startsWith("<svg")) setSvgText(text);
      } catch {
        // Keep the detail payload fallback; the backend-unreachable banner is already shown.
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [job]);

  const selectJob = useCallback(
    async (id: string) => {
      setSelectedId(id);
      setExportResult(null);
      setNotice(null);
      try {
        await refreshJobDetail(id);
      } catch (e) {
        setNotice({ tone: "err", text: e instanceof Error ? e.message : "读取任务详情失败" });
      }
    },
    [refreshJobDetail],
  );

  const runAction = useCallback(
    async (label: string, fn: () => Promise<void>) => {
      setBusy(label);
      setNotice(null);
      try {
        await fn();
      } catch (e) {
        const text = e instanceof AadApiError ? `[${e.code}] ${e.message}` : e instanceof Error ? e.message : "操作失败";
        setNotice({ tone: "err", text });
      } finally {
        setBusy(null);
      }
    },
    [],
  );

  const handleSelectFile = (picked: File | null) => {
    setFile(picked);
    if (previewUrlRef.current) {
      URL.revokeObjectURL(previewUrlRef.current);
      previewUrlRef.current = null;
    }
    if (picked && picked.type.startsWith("image/")) {
      const url = URL.createObjectURL(picked);
      previewUrlRef.current = url;
      setPreviewUrl(url);
    } else {
      setPreviewUrl(null);
    }
  };

  const commonOptions = useMemo(() => {
    const opts: Record<string, unknown> = { provider };
    if (targetMm.trim() && Number(targetMm) > 0) opts.reference_target_mm = Number(targetMm);
    if (drawingNo.trim()) opts.drawing_no = drawingNo.trim();
    if (material.trim()) opts.material = material.trim();
    return opts;
  }, [provider, targetMm, drawingNo, material]);

  const handleUpload = () =>
    runAction("AI 出图", async () => {
      if (!file) {
        setNotice({ tone: "info", text: "请先选择设计图、手画照片、DXF 或 PDF 文件（也可点击下方内置示例）" });
        return;
      }
      const created = await createJobFromFile(file, commonOptions);
      await refreshWorkspace();
      setSelectedId(created.id);
      setJob(created);
      setNotice({ tone: "ok", text: `已完成识别并进入 ${created.state}（${STATE_LABELS[created.state] ?? created.state}）` });
    });

  const handleTextCreate = () =>
    runAction("参数化生成", async () => {
      const created = await createTextJob(paramText, commonOptions);
      await refreshWorkspace();
      setSelectedId(created.id);
      setJob(created);
      setNotice({ tone: "ok", text: `参数化哑图已生成，当前状态 ${created.state}` });
    });

  const handleDemo = (kind: string) =>
    runAction("示例识别", async () => {
      const created = await runDemo(kind, provider);
      await refreshWorkspace();
      setSelectedId(created.id);
      setJob(created);
      setNotice({
        tone: "ok",
        text: `示例已通过真实 ${created.drawing.provenance.provider} 管线生成（${created.drawing.entities.length} 个实体，置信度 ${Math.round(created.drawing.provenance.confidence * 100)}%）`,
      });
    });

  const nemaTaskView = useMemo(() => {
    if (!job?.nema_ast?.domains?.length) return null;
    try {
      return taskViewFromStrictDocument(job.nema_ast as unknown as NemaStrictDocument);
    } catch {
      return null;
    }
  }, [job]);

  const allSummaries: JobSummary[] = useMemo(() => workspace?.jobs ?? [], [workspace]);
  const laneNames = useMemo(
    () => Array.from(new Set(allSummaries.map((j) => j.lane_name))),
    [allSummaries],
  );
  const filteredSummaries: JobSummary[] = useMemo(
    () => filterJobs(allSummaries, jobFilter),
    [allSummaries, jobFilter],
  );
  const shownLayerCount = job ? visibleLayers(job.drawing.layers, layerVisibility).length : 0;
  const originalImageUrl = previewUrl && job && job.filename === file?.name ? previewUrl : null;

  const renderCanvas = (compact = false) =>
    job ? (
      <SvgLayerCanvas
        svg={svgText || job.bundle.svg}
        layers={job.drawing.layers}
        visibility={layerVisibility}
        onToggleLayer={(name) => setLayerVisibility((s) => toggleLayer(s, name))}
        onShowAllLayers={() => setLayerVisibility(initialLayerVisibility(job.drawing.layers))}
        zoom={zoom}
        pan={pan}
        onZoomChange={setZoom}
        onPanChange={setPan}
        onResetView={() => {
          setZoom(1);
          setPan({ x: 0, y: 0 });
        }}
        compareMode={viewMode === "compare"}
        originalImageUrl={originalImageUrl}
        compareRatio={compareRatio}
        onCompareRatioChange={setCompareRatio}
        showLayerChips={false}
        compact={compact}
      />
    ) : null;

  return (
    <div className="min-h-screen bg-slate-950 text-slate-100">
      {/* Header */}
      <header className="border-b border-slate-800 bg-slate-900/90 backdrop-blur sticky top-0 z-20">
        <div className="max-w-[1800px] mx-auto px-5 py-3 flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-3">
            <div className="w-10 h-10 rounded-xl bg-gradient-to-br from-cyan-400 to-blue-600 flex items-center justify-center font-black text-slate-950 text-lg shadow-lg shadow-cyan-500/20">
              AAD
            </div>
            <div>
              <h1 className="text-lg font-bold tracking-wide flex items-center gap-2">
                AI Auto Drafting 智能 CAD 自动制作工作台
                <span className="text-[11px] font-normal px-2 py-0.5 rounded-full bg-cyan-500/15 text-cyan-300 border border-cyan-500/30">
                  Star 项目治理内核
                </span>
              </h1>
              <p className="text-xs text-slate-400">
                设计图 / 手画图 → CAD（DXF / CAXA / AutoLISP） · 继承 Star 的 Project / Lane / Workflow / Action 门禁 / .nema 规约
              </p>
            </div>
          </div>
          <div className="flex items-center gap-2 text-xs">
            <span
              className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full border ${
                connected
                  ? "bg-emerald-500/10 text-emerald-300 border-emerald-500/30"
                  : "bg-rose-500/10 text-rose-300 border-rose-500/30"
              }`}
            >
              <span className={`w-2 h-2 rounded-full ${connected ? "bg-emerald-400" : "bg-rose-400"}`} />
              {connected ? "已连接 AAD 引擎与 Star 领域服务" : "AAD 后端未连接"}
            </span>
            <a href="/nema" className="px-3 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-300 border border-slate-700">
              Star NEMA
            </a>
            <button
              onClick={() => runAction("刷新", async () => { await refreshWorkspace(); if (selectedId) await refreshJobDetail(selectedId); })}
              className="p-2 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-300 border border-slate-700"
              title="刷新工作区"
            >
              <RefreshCw size={15} className={busy ? "animate-spin" : ""} />
            </button>
          </div>
        </div>
      </header>

      {!connected && !loading && (
        <div className="max-w-[1800px] mx-auto mt-4 px-5">
          <div className="rounded-xl border border-amber-500/40 bg-amber-500/10 p-4 text-sm text-amber-100">
            <div className="font-semibold flex items-center gap-2">
              <AlertTriangle size={16} /> 尚未启动 AAD Studio 后端，当前页面不会伪造识别结果
            </div>
            <p className="mt-1 text-amber-200/80 text-xs leading-relaxed">
              在仓库根目录执行以下命令启动服务后刷新页面即可真实出图（如需多模态视觉识别，设置环境变量 AAD_VISION_API_KEY / AAD_VISION_BASE_URL / AAD_VISION_MODEL）：
            </p>
            <pre className="mt-2 text-xs bg-slate-950/80 rounded-lg p-3 overflow-x-auto text-cyan-200">
              TMP=F:/Temp CARGO_TARGET_DIR=F:/AAD/target cargo run --offline -p aad-studio --bin aad -- serve --bind 127.0.0.1:8787
            </pre>
          </div>
        </div>
      )}

      {notice && (
        <div className="max-w-[1800px] mx-auto mt-4 px-5">
          <div
            className={`rounded-xl border px-4 py-3 text-sm flex items-start justify-between gap-3 ${
              notice.tone === "ok"
                ? "bg-emerald-500/10 border-emerald-500/30 text-emerald-200"
                : notice.tone === "err"
                  ? "bg-rose-500/10 border-rose-500/30 text-rose-200"
                  : "bg-sky-500/10 border-sky-500/30 text-sky-200"
            }`}
          >
            <span>{notice.text}</span>
            <button onClick={() => setNotice(null)} className="text-xs opacity-70 hover:opacity-100">关闭</button>
          </div>
        </div>
      )}

      <main className="max-w-[1800px] mx-auto p-5 grid grid-cols-1 xl:grid-cols-12 gap-5">
        {/* Left column: Ingest + Jobs */}
        <section className="xl:col-span-3 space-y-4">
          <div className="rounded-2xl border border-slate-800 bg-slate-900/70 p-4 space-y-3">
            <h2 className="text-sm font-semibold flex items-center gap-2 text-cyan-200">
              <Upload size={16} /> 资料接入与 AI 出图
            </h2>

            <input
              ref={fileInputRef}
              type="file"
              accept=".png,.bmp,.pgm,.jpg,.jpeg,.webp,.dxf,.pdf,.json,.txt"
              className="hidden"
              onChange={(e) => handleSelectFile(e.target.files?.[0] ?? null)}
            />
            <button
              onClick={() => fileInputRef.current?.click()}
              className="w-full rounded-xl border-2 border-dashed border-slate-700 hover:border-cyan-500/60 bg-slate-950/60 p-4 text-left transition"
            >
              {file ? (
                <div>
                  <div className="text-sm font-medium text-cyan-200 truncate">{file.name}</div>
                  <div className="text-xs text-slate-400 mt-1">{(file.size / 1024).toFixed(1)} KB · 点击重新选择</div>
                </div>
              ) : (
                <div className="text-center py-2">
                  <div className="text-xs text-slate-300 font-medium">选择设计图 / 手画照片 / DXF / PDF</div>
                  <div className="text-[11px] text-slate-500 mt-1">支持 PNG/BMP/PGM 离线 CV、JPEG/WebP 视觉模型、DXF/PDF 矢量导入</div>
                </div>
              )}
            </button>

            <div className="grid grid-cols-2 gap-2 text-xs">
              <label className="space-y-1">
                <span className="text-slate-400">识别提供方</span>
                <select
                  value={provider}
                  onChange={(e) => setProvider(e.target.value)}
                  className="w-full bg-slate-950 border border-slate-700 rounded-lg px-2 py-1.5 text-slate-200"
                >
                  <option value="heuristic">离线确定性 (CV/矢量/参数)</option>
                  <option value="auto">auto（有 Key 用视觉模型）</option>
                  <option value="openai">OpenAI 兼容多模态</option>
                </select>
              </label>
              <label className="space-y-1">
                <span className="text-slate-400">标定总长 (mm，选填)</span>
                <input
                  value={targetMm}
                  onChange={(e) => setTargetMm(e.target.value)}
                  placeholder="如 160"
                  className="w-full bg-slate-950 border border-slate-700 rounded-lg px-2 py-1.5 text-slate-200"
                />
              </label>
              <label className="space-y-1">
                <span className="text-slate-400">图号（选填）</span>
                <input
                  value={drawingNo}
                  onChange={(e) => setDrawingNo(e.target.value)}
                  placeholder="AAD-XXXX"
                  className="w-full bg-slate-950 border border-slate-700 rounded-lg px-2 py-1.5 text-slate-200"
                />
              </label>
              <label className="space-y-1">
                <span className="text-slate-400">材料（选填）</span>
                <input
                  value={material}
                  onChange={(e) => setMaterial(e.target.value)}
                  placeholder="45钢 / Q235"
                  className="w-full bg-slate-950 border border-slate-700 rounded-lg px-2 py-1.5 text-slate-200"
                />
              </label>
            </div>

            <button
              onClick={handleUpload}
              disabled={!!busy || !connected}
              className="w-full py-2 rounded-xl bg-cyan-500 hover:bg-cyan-400 disabled:opacity-40 text-slate-950 font-semibold text-sm transition"
            >
              {busy === "AI 出图" ? "AI 正在识别与规整..." : "开始 AI 出图"}
            </button>

            <div className="pt-2 border-t border-slate-800 space-y-2">
              <div className="text-xs text-slate-400 font-medium">参数化哑图模板（中文尺寸直接驱动）</div>
              <input
                value={paramText}
                onChange={(e) => setParamText(e.target.value)}
                className="w-full bg-slate-950 border border-slate-700 rounded-lg px-2.5 py-1.5 text-xs text-slate-200"
              />
              <div className="flex flex-wrap gap-1.5">
                <button onClick={handleTextCreate} disabled={!!busy || !connected} className="flex-1 py-1.5 rounded-lg bg-blue-500/20 hover:bg-blue-500/30 border border-blue-500/30 text-blue-200 text-xs disabled:opacity-40">
                  生成哑图
                </button>
                <button onClick={() => handleDemo("sketch")} disabled={!!busy || !connected} className="px-2.5 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs text-slate-200 disabled:opacity-40">
                  手画草图示例
                </button>
              </div>
              <div className="grid grid-cols-4 gap-1.5">
                {[["flange", "法兰盘"], ["plate", "安装板"], ["bracket", "角支架"], ["shaft", "传动轴"]].map(([k, label]) => (
                  <button
                    key={k}
                    onClick={() => handleDemo(k)}
                    disabled={!!busy || !connected}
                    className="py-1 rounded-lg bg-slate-950 border border-slate-800 hover:border-slate-600 text-[11px] text-slate-300 disabled:opacity-40"
                  >
                    {label}
                  </button>
                ))}
              </div>
            </div>
            {workspace?.providers && (
              <p className="text-[11px] text-slate-500">
                视觉模型配置：{workspace.providers.vision_key_configured ? `已配置（${workspace.providers.vision_model}）` : "未设置 AAD_VISION_API_KEY（离线模式可用）"}
              </p>
            )}
          </div>

          {/* Task list */}
          <div className="rounded-2xl border border-slate-800 bg-slate-900/70 p-4 space-y-3">
            <div className="flex items-center justify-between">
              <h2 className="text-sm font-semibold flex items-center gap-2">
                <FileText size={15} /> 图纸任务（{workspace?.jobs.length ?? 0}）
              </h2>
              {jobFilter.lane && (
                <button onClick={() => setJobFilter((f) => ({ ...f, lane: null }))} className="text-[11px] text-cyan-400 hover:underline">
                  清除泳道过滤
                </button>
              )}
            </div>
            <JobFilterBar
              jobs={allSummaries}
              lanes={laneNames}
              filter={jobFilter}
              onChange={setJobFilter}
              resultCount={filteredSummaries.length}
            />
            <div className="space-y-2 max-h-[420px] overflow-y-auto pr-1">
              {filteredSummaries.map((j) => (
                <button
                  key={j.id}
                  onClick={() => selectJob(j.id)}
                  className={`w-full text-left rounded-xl p-3 border transition ${
                    selectedId === j.id
                      ? "bg-cyan-500/10 border-cyan-500/50"
                      : "bg-slate-950/60 border-slate-800 hover:border-slate-700"
                  }`}
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="font-medium text-xs text-slate-100 truncate">{j.title}</span>
                    <span className={`text-[10px] px-1.5 py-0.5 rounded border shrink-0 ${stateBadgeClass(j.state)}`}>
                      {j.state}
                    </span>
                  </div>
                  <div className="text-[11px] text-slate-400 mt-1 font-mono">{j.drawing_no}</div>
                  <div className="flex items-center justify-between text-[10px] text-slate-500 mt-1.5">
                    <span className="truncate max-w-[60%]">{j.lane_name}</span>
                    <span>{j.entity_count} 图元</span>
                  </div>
                </button>
              ))}
              {filteredSummaries.length === 0 && connected && (
                <div className="text-xs text-slate-500 text-center py-4">暂无任务，上传资料或点击示例开始</div>
              )}
            </div>
          </div>
        </section>

        {/* Center column: Preview */}
        <section className="xl:col-span-6 space-y-4">
          <div className="rounded-2xl border border-slate-800 bg-slate-900/70 p-4 space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-1.5">
                <button
                  onClick={() => setViewMode("preview")}
                  className={`px-3 py-1.5 rounded-lg text-xs font-medium ${viewMode === "preview" ? "bg-cyan-500 text-slate-950" : "bg-slate-800 text-slate-300"}`}
                >
                  CAD 工程图预览
                </button>
                <button
                  onClick={() => setViewMode("compare")}
                  className={`px-3 py-1.5 rounded-lg text-xs font-medium ${viewMode === "compare" ? "bg-cyan-500 text-slate-950" : "bg-slate-800 text-slate-300"}`}
                >
                  原图 / 图纸对比
                </button>
                <button
                  onClick={() => setViewMode("nema")}
                  className={`px-3 py-1.5 rounded-lg text-xs font-medium ${viewMode === "nema" ? "bg-cyan-500 text-slate-950" : "bg-slate-800 text-slate-300"}`}
                >
                  .nema 任务规约
                </button>
              </div>
              {viewMode !== "nema" && job && (
                <span className="text-[11px] text-slate-500 font-mono">
                  可见图层 {shownLayerCount}/{job.drawing.layers.length} · 缩放 {Math.round(zoom * 100)}%
                </span>
              )}
            </div>

            {job && viewMode !== "nema" && (
              <div className="flex flex-wrap items-center gap-1.5 rounded-xl bg-slate-950/70 border border-slate-800 p-2">
                <span className="text-[10px] text-slate-400 font-medium mr-1 flex items-center gap-1">
                  <Layers size={12} /> 图层开关（实时隐藏/显示 SVG 图层组）
                </span>
                {job.drawing.layers.map((layer) => {
                  const on = layerVisibility[layer.name] !== false;
                  return (
                    <button
                      key={layer.name}
                      type="button"
                      aria-pressed={on}
                      data-layer-toggle={layer.name}
                      onClick={() => setLayerVisibility((s) => toggleLayer(s, layer.name))}
                      className={`inline-flex items-center gap-1.5 px-2 py-1 rounded-lg border text-[10px] transition ${
                        on ? "bg-slate-800 border-slate-600 text-slate-100" : "bg-slate-950 border-slate-800 text-slate-600 line-through"
                      }`}
                      title={`${layer.label_zh} / ${layer.name} · ACI ${layer.aci_color} · ${layer.line_style}`}
                    >
                      <span className="w-2 h-2 rounded-full" style={{ backgroundColor: on ? layer.preview_color : "#475569" }} />
                      {layer.name}
                    </button>
                  );
                })}
                <button
                  type="button"
                  onClick={() => setLayerVisibility(initialLayerVisibility(job.drawing.layers))}
                  className="ml-auto text-[10px] text-cyan-400 hover:underline px-1"
                >
                  全部显示
                </button>
              </div>
            )}

            {!job ? (
              <div className="h-[540px] flex items-center justify-center text-sm text-slate-500 rounded-xl bg-slate-950/50 border border-slate-800">
                {loading ? "正在加载工作区与图纸..." : "暂无选中图纸（启动后端后自动加载内置示例）"}
              </div>
            ) : viewMode === "preview" ? (
              renderCanvas()
            ) : viewMode === "compare" ? (
              originalImageUrl ? (
                renderCanvas()
              ) : (
                <div className="grid grid-cols-1 md:grid-cols-2 gap-3 h-[540px]">
                  <div className="rounded-xl bg-slate-950 border border-slate-800 p-3 overflow-auto flex flex-col">
                    <div className="text-xs text-slate-400 mb-2">输入资料：{job.filename}</div>
                    <div className="flex-1 flex flex-col items-center justify-center text-center text-xs text-slate-500 gap-2 p-4">
                      <Sparkles size={28} className="text-cyan-400/60" />
                      <p>历史任务原始资料已归档于后端 sources 目录（SHA-256 溯源记录如下）。</p>
                      <p className="font-mono break-all text-[10px] text-slate-600">{job.drawing.provenance.source_sha256}</p>
                    </div>
                  </div>
                  <div className="rounded-xl bg-slate-200 p-2 overflow-auto">{renderCanvas(true)}</div>
                </div>
              )
            ) : (
              <div className="h-[540px] overflow-auto rounded-xl bg-slate-950 border border-slate-800 p-4 space-y-4">
                {nemaTaskView && (
                  <div className="rounded-xl bg-slate-900/80 border border-cyan-500/20 p-4 space-y-2 text-xs">
                    <div className="text-sm font-semibold text-cyan-200">Star 文件即任务视图（由 taskViewFromStrictDocument 实时解析）</div>
                    <dl className="grid grid-cols-3 gap-y-2 gap-x-4">
                      <dt className="text-slate-500">What / 标题</dt><dd className="col-span-2 text-slate-200">{nemaTaskView.what}</dd>
                      <dt className="text-slate-500">Why / 目标</dt><dd className="col-span-2 text-slate-300">{nemaTaskView.why}</dd>
                      <dt className="text-slate-500">How / 方法</dt><dd className="col-span-2 text-slate-300">{nemaTaskView.how}</dd>
                      <dt className="text-slate-500">Who / 参与</dt><dd className="col-span-2 text-slate-300">{nemaTaskView.who.join(", ")}</dd>
                      <dt className="text-slate-500">When / 创建</dt><dd className="col-span-2 text-slate-400">{nemaTaskView.when}</dd>
                      <dt className="text-slate-500">Where / 关联文件</dt><dd className="col-span-2 font-mono text-emerald-300">{nemaTaskView.filePath || nemaTaskView.where}</dd>
                    </dl>
                  </div>
                )}
                <div>
                  <button onClick={() => setShowNemaRaw((s) => !s)} className="text-xs text-cyan-400 hover:underline mb-2">
                    {showNemaRaw ? "收起原始 NEMA 文本" : "展开原始 .nema 严格格式文本"}
                  </button>
                  {showNemaRaw && (
                    <pre className="text-xs bg-slate-900 rounded-lg p-3 overflow-x-auto text-slate-300 border border-slate-800">{job.nema_source}</pre>
                  )}
                </div>
              </div>
            )}

            {job && (
              <div className="grid grid-cols-2 md:grid-cols-4 gap-2 text-xs">
                <StatBox label="识别提供方" value={job.drawing.provenance.provider} />
                <StatBox label="识别置信度" value={`${Math.round(job.drawing.provenance.confidence * 100)}%`} />
                <StatBox label="图幅 / 比例" value={`${job.drawing.paper} · ${job.drawing.title_block.scale_label}`} />
                <StatBox label="材料标记" value={job.drawing.title_block.material || "未指定"} />
              </div>
            )}
          </div>

          {/* Quality + BOM */}
          {job && (
            <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
              <div className="rounded-2xl border border-slate-800 bg-slate-900/70 p-4 space-y-2">
                <h3 className="text-xs font-semibold text-slate-200 flex items-center justify-between">
                  <span>自动质量校核报告</span>
                  <span className={`px-2 py-0.5 rounded-full ${job.quality.passed ? "bg-emerald-500/20 text-emerald-300" : "bg-rose-500/20 text-rose-300"}`}>
                    得分 {(job.quality.score * 100).toFixed(1)} · {job.quality.passed ? "通过" : "存在阻塞问题"}
                  </span>
                </h3>
                <div className="max-h-40 overflow-y-auto space-y-1 text-[11px]">
                  {job.quality.issues.map((iss, idx) => (
                    <div key={`${iss.code}-${idx}`} className={iss.severity === "error" ? "text-rose-300" : "text-amber-200/90"}>
                      [{iss.severity.toUpperCase()}] {iss.message}
                    </div>
                  ))}
                </div>
                <p className="text-[11px] text-slate-500 leading-relaxed border-t border-slate-800 pt-2">{job.drawing.provenance.notes}</p>
              </div>

              <div className="rounded-2xl border border-slate-800 bg-slate-900/70 p-4 space-y-2">
                <h3 className="text-xs font-semibold text-slate-200 flex items-center gap-2">
                  <Layers size={14} /> 图层与明细栏（BOM）
                </h3>
                <div className="flex flex-wrap gap-1.5 text-[10px]">
                  {job.drawing.layers.map((l) => (
                    <span key={l.name} className="px-1.5 py-0.5 rounded bg-slate-950 border border-slate-800 text-slate-300 flex items-center gap-1">
                      <span className="w-2 h-2 rounded-full" style={{ backgroundColor: l.preview_color }} />
                      {l.name}
                    </span>
                  ))}
                </div>
                <div className="max-h-28 overflow-y-auto">
                  <table className="w-full text-[11px] text-left">
                    <thead className="text-slate-500"><tr><th className="py-1">序号</th><th>代号</th><th>名称</th><th>数量</th><th>材料</th></tr></thead>
                    <tbody>
                      {job.drawing.bom.map((b) => (
                        <tr key={b.item_no} className="border-t border-slate-800/60 text-slate-300">
                          <td className="py-1">{b.item_no}</td><td>{b.code}</td><td>{b.name}</td><td>{b.quantity}</td><td>{b.material}</td>
                        </tr>
                      ))}
                      {job.drawing.bom.length === 0 && (
                        <tr><td colSpan={5} className="py-2 text-slate-500 text-center">单件图或草图识别未含明细栏（完整属性见 PLM JSON）</td></tr>
                      )}
                    </tbody>
                  </table>
                </div>
              </div>
            </div>
          )}
        </section>

        {/* Right column: Star Workflow + Guardrails + Downloads */}
        <section className="xl:col-span-3 space-y-4">
          <div className="rounded-2xl border border-slate-800 bg-slate-900/70 p-4 space-y-3">
            <h2 className="text-sm font-semibold flex items-center gap-2 text-cyan-200">
              <Workflow size={16} /> Star 工作流与审批门禁
            </h2>
            {workspace && (
              <div className="rounded-lg bg-slate-950/80 p-2.5 text-[11px] text-slate-400 space-y-1">
                <div className="flex justify-between"><span>Star Project</span><span className="text-slate-200 truncate max-w-[65%]">{workspace.project.display_name}</span></div>
                <div className="flex justify-between"><span>merge_gate 人工门禁</span><span className={workspace.policy.merge_gate ? "text-emerald-300" : "text-slate-300"}>{String(workspace.policy.merge_gate)}</span></div>
              </div>
            )}
            {job && (
              <>
                <div className="grid grid-cols-3 gap-1.5">
                  {FLOW_STATES.map((st) => {
                    const curIdx = FLOW_STATES.indexOf(job.state);
                    const stIdx = FLOW_STATES.indexOf(st);
                    const active = job.state === st;
                    const done = curIdx > stIdx;
                    return (
                      <div
                        key={st}
                        className={`rounded-lg p-2 text-center border text-[10px] ${
                          active
                            ? "bg-cyan-500/25 border-cyan-400 text-cyan-100 font-semibold"
                            : done
                              ? "bg-emerald-500/10 border-emerald-500/25 text-emerald-300"
                              : "bg-slate-950/60 border-slate-800 text-slate-500"
                        }`}
                      >
                        <div>{STATE_LABELS[st]}</div>
                        <div className="text-[9px] opacity-70 font-mono">{st}</div>
                      </div>
                    );
                  })}
                </div>
                {job.state !== "REVIEW" && FLOW_STATES.includes(job.state) === false && (
                  <div className={`rounded-lg px-3 py-2 text-xs border ${stateBadgeClass(job.state)}`}>
                    当前处于分支状态 {job.state}（{STATE_LABELS[job.state] ?? job.state}）—— {job.last_error ?? "可通过返工重新进入重建流程"}
                  </div>
                )}

                <div className="space-y-1">
                  <label className="text-xs text-slate-400">当前操作人角色（驱动 Star Guard 与 Action RBAC 真实裁决）</label>
                  <select value={role} onChange={(e) => setRole(e.target.value)} className="w-full bg-slate-950 border border-slate-700 rounded-lg px-2.5 py-1.5 text-xs">
                    <option value="lead">Lead 设计负责人（可批准、可生产导出）</option>
                    <option value="owner">Owner 所有者（可批准、可生产导出）</option>
                    <option value="pm">PM 项目经理（不可批准、仅可导出草稿）</option>
                    <option value="viewer">Viewer 访客（仅只读/草稿导出）</option>
                  </select>
                </div>

                <div className="grid grid-cols-2 gap-2">
                  <button
                    onClick={() => runAction("审批", async () => {
                      const updated = await approveJob(job.id, role, "工作台人工校审批准");
                      setJob(updated);
                      await refreshWorkspace();
                      setNotice({ tone: "ok", text: "审批通过：Star 工作流已进入 APPROVED，阶段标记为 C" });
                    })}
                    disabled={!!busy || job.state !== "REVIEW"}
                    className="py-2 rounded-xl bg-emerald-500 hover:bg-emerald-400 disabled:opacity-35 text-slate-950 font-semibold text-xs flex items-center justify-center gap-1"
                  >
                    <ShieldCheck size={14} /> 批准图纸
                  </button>
                  <button
                    onClick={() => runAction("返工", async () => {
                      const updated = await reworkJob(job.id, reworkReason, undefined, role);
                      setJob(updated);
                      await refreshWorkspace();
                      setNotice({ tone: "ok", text: `返工完成：已自动重跑识别管线，当前状态 ${updated.state}` });
                    })}
                    disabled={!!busy || !["REVIEW", "APPROVED"].includes(job.state)}
                    className="py-2 rounded-xl bg-orange-500/20 hover:bg-orange-500/30 disabled:opacity-35 border border-orange-500/30 text-orange-200 text-xs font-semibold"
                  >
                    退回并自动返工
                  </button>
                </div>
                <input
                  value={reworkReason}
                  onChange={(e) => setReworkReason(e.target.value)}
                  placeholder="返工原因"
                  className="w-full bg-slate-950 border border-slate-800 rounded-lg px-2.5 py-1.5 text-[11px] text-slate-300"
                />

                <div className="pt-2 border-t border-slate-800 space-y-2">
                  <div className="rounded-lg bg-slate-950/80 border border-amber-500/30 p-2.5 text-[10px] text-slate-400 space-y-1 leading-relaxed">
                    <div className="font-semibold text-amber-200 flex items-center gap-1">
                      <AlertTriangle size={11} /> 导出门禁说明（merge_gate / ACTION_CONFIRM_REQUIRED）
                    </div>
                    <div>
                      <code className="text-cyan-300">merge_gate</code>：项目策略开启（当前 {String(workspace?.policy.merge_gate ?? true)}）时，
                      生产导出必须先由 project_admin 在 REVIEW 审批进入 APPROVED/RELEASED，且质量校核无 Error 级问题，
                      否则后端以 <code className="text-rose-300">ACTION_DENIED_BY_MERGE_READINESS</code>（HTTP 409）拒绝。
                    </div>
                    <div>
                      <code className="text-cyan-300">ACTION_CONFIRM_REQUIRED</code>：生产导出映射为 Warning 级 Archive Action，
                      未勾选下方校审确认时后端拒绝执行（HTTP 409）；草稿包为 Safe 级 Open Action，无需确认。
                    </div>
                    <div className="font-mono text-[9px] text-slate-500">
                      当前状态={job.state} · 质量={job.quality.passed ? "通过" : "未通过"} · 角色={role} · 确认={confirmChecked ? "已勾选" : "未勾选（默认）"}
                    </div>
                  </div>
                  <label className="flex items-center gap-2 text-[11px] text-slate-300 cursor-pointer">
                    <input type="checkbox" checked={confirmChecked} onChange={(e) => setConfirmChecked(e.target.checked)} className="accent-cyan-500" />
                    我已校审确认本次生产发布（生产导出必须勾选，否则 Action 拒绝）
                  </label>
                  <div className="grid grid-cols-2 gap-2">
                    <button
                      onClick={() => runAction("草稿导出", async () => {
                        const res = await exportJob(job.id, { production: false, confirm: confirmChecked, role });
                        setExportResult(`草稿包已写入磁盘：${res.dir}`);
                      })}
                      disabled={!!busy}
                      className="py-2 rounded-xl bg-slate-800 hover:bg-slate-700 border border-slate-700 text-xs text-slate-200 disabled:opacity-35"
                    >
                      导出草稿包
                    </button>
                    <button
                      onClick={() => runAction("生产导出", async () => {
                        const res = await exportJob(job.id, { production: true, confirm: confirmChecked, role });
                        setExportResult(`生产交付包已归档：${res.dir}（阶段标记 ${res.stage_mark}，回放=${res.replayed}）`);
                        await refreshJobDetail(job.id);
                      })}
                      disabled={!!busy}
                      className="py-2 rounded-xl bg-cyan-500 hover:bg-cyan-400 disabled:opacity-35 text-slate-950 font-semibold text-xs"
                    >
                      生产归档导出
                    </button>
                  </div>
                  {job.state === "APPROVED" && (
                    <button
                      onClick={() => runAction("发布", async () => {
                        const updated = await releaseJob(job.id, role);
                        setJob(updated);
                        await refreshWorkspace();
                      })}
                      disabled={!!busy}
                      className="w-full py-1.5 rounded-lg bg-emerald-500/10 border border-emerald-500/30 text-emerald-300 text-xs disabled:opacity-35"
                    >
                      正式归档为 RELEASED（终态）
                    </button>
                  )}
                  {exportResult && (
                    <div className="text-[11px] text-emerald-300 bg-emerald-500/10 border border-emerald-500/20 rounded-lg p-2 break-all">{exportResult}</div>
                  )}
                </div>

                <TraceTimeline traces={job.traces} />
              </>
            )}
          </div>

          {job && (
            <div className="rounded-2xl border border-slate-800 bg-slate-900/70 p-4 space-y-2">
              <h2 className="text-sm font-semibold text-slate-100">下载 CAD / CAXA / PLM 交付物</h2>
              <p className="text-[11px] text-slate-500">推荐 CAXA 电子图板直接打开同名 DXF（保留中文标题栏、尺寸与图层线型）；VBS 用于 COM 自动绘制。</p>
              <div className="grid grid-cols-2 gap-2">
                {DOWNLOAD_ITEMS.map((d) => (
                  <a
                    key={d.kind}
                    href={jobFileUrl(job.id, d.kind)}
                    title={d.hint}
                    className="flex items-center justify-between px-3 py-2 rounded-xl bg-slate-950 hover:bg-slate-800 border border-slate-800 text-xs text-slate-200 transition"
                  >
                    <span>{d.label}</span>
                    <Download size={13} className="text-cyan-400" />
                  </a>
                ))}
              </div>
              <div className="rounded-xl bg-slate-950/70 p-2.5 text-[10px] text-slate-400 space-y-1 border border-slate-800/70">
                <div className="font-medium text-slate-300">CAXA 与 PLM 落地方位</div>
                <div>1. 电子图板「文件 → 打开」选 DXF，核对 A3/A4 国标图框与标题栏，另存为 .exb。</div>
                <div>2. CAXA PDM 集成组件将 PLM JSON 中的图号/名称/材料/比例/阶段标记与明细栏回填属性卡。</div>
                <div>3. 深度集成可基于 ObjectCRX (C++) 与 PDM/Info 组件对接企业 PLM 工作流与电子签名。</div>
              </div>
            </div>
          )}
        </section>
      </main>

      {/* Bottom Star Lanes Kanban */}
      {workspace && (
        <section className="max-w-[1800px] mx-auto px-5 pb-8">
          <div className="rounded-2xl border border-slate-800 bg-slate-900/70 p-4 space-y-3">
            <h2 className="text-sm font-semibold text-slate-200">Star Lane 生产泳道看板（InMemoryLaneService 真实实例 · 点击卡片定位任务）</h2>
            <div className="grid grid-cols-1 md:grid-cols-3 xl:grid-cols-5 gap-3">
              {workspace.lanes.map((lane) => {
                const laneJobs = (workspace.jobs as JobSummary[]).filter((j) => j.lane_name === lane.name);
                const activeFilter = jobFilter.lane === lane.name;
                return (
                  <div
                    key={lane.id}
                    onClick={() => setJobFilter((f) => ({ ...f, lane: activeFilter ? null : lane.name }))}
                    className={`rounded-xl border p-3 min-h-[120px] cursor-pointer transition ${
                      activeFilter ? "bg-cyan-500/10 border-cyan-500/40" : "bg-slate-950/60 border-slate-800 hover:border-slate-700"
                    }`}
                  >
                    <div className="text-xs font-semibold text-slate-200 flex justify-between">
                      <span>{lane.name}</span>
                      <span className="text-slate-500 font-mono">{laneJobs.length}</span>
                    </div>
                    <div className="mt-2 space-y-1.5">
                      {laneJobs.map((j) => (
                        <button
                          key={j.id}
                          onClick={(e) => { e.stopPropagation(); void selectJob(j.id); }}
                          className={`w-full text-left px-2 py-1.5 rounded border text-[11px] ${selectedId === j.id ? "bg-cyan-500/15 border-cyan-500/40 text-cyan-100" : "bg-slate-900 border-slate-800 text-slate-300"}`}
                        >
                          <div className="truncate">{j.title}</div>
                          <div className="text-[10px] text-slate-500 font-mono">{j.drawing_no} · {j.state}</div>
                        </button>
                      ))}
                    </div>
                  </div>
                );
              })}
            </div>
          </div>
        </section>
      )}
    </div>
  );
}

function StatBox({ label, value }: { label: string; value: string }) {
  return (
    <div className="rounded-xl bg-slate-950/80 border border-slate-800 px-3 py-2">
      <div className="text-[10px] text-slate-500">{label}</div>
      <div className="text-xs font-medium text-slate-200 truncate mt-0.5">{value}</div>
    </div>
  );
}
