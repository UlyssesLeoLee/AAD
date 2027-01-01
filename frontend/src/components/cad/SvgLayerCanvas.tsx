"use client";

import { useCallback, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { Eye, EyeOff, Maximize2, Move, ZoomIn } from "lucide-react";
import {
  UNATTRIBUTED_LAYER,
  ZOOM_STEP,
  clampCompareRatio,
  groupSvgByLayer,
  panBy,
  parseSvgDocument,
  zoomBy,
  type LayerVisibilityState,
  type Point2,
  type SvgPrimitive,
} from "@/lib/aad/viewControls";
import type { Layer } from "@/lib/aad/types";

const PAN_LIMIT = 600;

interface SvgLayerCanvasProps {
  /** Backend SVG markup fetched from `jobFileUrl(job.id, "svg")` (or `job.bundle.svg`). */
  svg: string;
  layers: Layer[];
  visibility: LayerVisibilityState;
  onToggleLayer: (name: string) => void;
  onShowAllLayers: () => void;
  zoom: number;
  pan: Point2;
  onZoomChange: (zoom: number) => void;
  onPanChange: (pan: Point2) => void;
  onResetView: () => void;
  compareMode?: boolean;
  originalImageUrl?: string | null;
  compareRatio: number;
  onCompareRatioChange: (ratio: number) => void;
  showLayerChips?: boolean;
  compact?: boolean;
}

/**
 * Safe SVG viewer: backend markup is parsed into whitelisted primitives by
 * `parseSvgDocument` and rendered by React — never via `dangerouslySetInnerHTML`.
 * Each CAD layer becomes a `<g data-layer="...">` group; toggling a chip sets
 * `display="none"` on that group, so hidden layers really disappear.
 */
export function SvgLayerCanvas({
  svg,
  layers,
  visibility,
  onToggleLayer,
  onShowAllLayers,
  zoom,
  pan,
  onZoomChange,
  onPanChange,
  onResetView,
  compareMode = false,
  originalImageUrl = null,
  compareRatio,
  onCompareRatioChange,
  showLayerChips = true,
  compact = false,
}: SvgLayerCanvasProps) {
  const model = useMemo(() => parseSvgDocument(svg), [svg]);
  const groups = useMemo(() => (model ? groupSvgByLayer(model, layers) : []), [model, layers]);
  const [dragging, setDragging] = useState(false);
  const dragRef = useRef<{ startX: number; startY: number; pan: Point2 } | null>(null);

  const onPointerDown = useCallback(
    (e: ReactPointerEvent<HTMLDivElement>) => {
      if (e.button !== 0) return;
      dragRef.current = { startX: e.clientX, startY: e.clientY, pan };
      setDragging(true);
      e.currentTarget.setPointerCapture(e.pointerId);
    },
    [pan],
  );

  const onPointerMove = useCallback(
    (e: ReactPointerEvent<HTMLDivElement>) => {
      const start = dragRef.current;
      if (!start) return;
      onPanChange(
        panBy(start.pan, e.clientX - start.startX, e.clientY - start.startY, {
          minX: -PAN_LIMIT,
          maxX: PAN_LIMIT,
          minY: -PAN_LIMIT,
          maxY: PAN_LIMIT,
        }),
      );
    },
    [onPanChange],
  );

  const onPointerUp = useCallback((e: ReactPointerEvent<HTMLDivElement>) => {
    dragRef.current = null;
    setDragging(false);
    if (e.currentTarget.hasPointerCapture(e.pointerId)) e.currentTarget.releasePointerCapture(e.pointerId);
  }, []);

  const ratio = clampCompareRatio(compareRatio);
  const canSlider = compareMode && !!originalImageUrl && !!model;

  const drawingPane = model ? (
    <div
      className={`absolute inset-0 flex items-center justify-center select-none ${dragging ? "cursor-grabbing" : "cursor-grab"}`}
      style={{ transform: `translate(${pan.x}px, ${pan.y}px) scale(${zoom})`, transformOrigin: "center center" }}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerUp}
      title="拖拽平移图纸，使用上方按钮缩放"
    >
      <svg viewBox={model.viewBox} className="w-full h-full" style={{ background: model.background }} role="img" aria-label="AAD 工程图矢量预览">
        {groups.map((group) => {
          const shown = group.layer === UNATTRIBUTED_LAYER || visibility[group.layer] !== false;
          return (
            <g key={group.layer} data-layer={group.layer} style={{ display: shown ? undefined : "none" }}>
              {group.elements.map((element, idx) => renderPrimitive(element, idx))}
            </g>
          );
        })}
      </svg>
    </div>
  ) : (
    <div className="flex-1 flex items-center justify-center text-xs text-slate-500">SVG 解析失败或暂不可用</div>
  );

  return (
    <div className="space-y-2">
      {showLayerChips && (
        <div className="flex flex-wrap items-center gap-1.5 rounded-xl bg-slate-950/70 border border-slate-800 p-2">
          <span className="text-[10px] text-slate-400 font-medium mr-1 flex items-center gap-1">
            <Move size={12} /> 图层开关
          </span>
          {layers.map((layer) => {
            const on = visibility[layer.name] !== false;
            return (
              <button
                key={layer.name}
                type="button"
                aria-pressed={on}
                data-layer-toggle={layer.name}
                onClick={() => onToggleLayer(layer.name)}
                className={`inline-flex items-center gap-1.5 px-2 py-1 rounded-lg border text-[10px] transition ${
                  on
                    ? "bg-slate-800 border-slate-600 text-slate-100"
                    : "bg-slate-950 border-slate-800 text-slate-600 line-through"
                }`}
                title={`${layer.label_zh} / ${layer.name} · ACI ${layer.aci_color} · ${layer.line_style}`}
              >
                {on ? <Eye size={11} className="text-cyan-400" /> : <EyeOff size={11} />}
                <span className="w-2 h-2 rounded-full" style={{ backgroundColor: on ? layer.preview_color : "#475569" }} />
                {layer.name}
              </button>
            );
          })}
          <button
            type="button"
            onClick={onShowAllLayers}
            className="ml-auto text-[10px] text-cyan-400 hover:underline px-1"
          >
            全部显示
          </button>
        </div>
      )}

      <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-slate-400">
        <div className="flex items-center gap-1">
          <button
            type="button"
            onClick={() => onZoomChange(zoomBy(zoom, -ZOOM_STEP))}
            className="px-2 py-1 rounded bg-slate-800 hover:bg-slate-700 text-slate-200"
            aria-label="缩小"
          >
            <ZoomIn size={13} className="rotate-180" />
          </button>
          <span className="w-14 text-center font-mono">{Math.round(zoom * 100)}%</span>
          <button
            type="button"
            onClick={() => onZoomChange(zoomBy(zoom, ZOOM_STEP))}
            className="px-2 py-1 rounded bg-slate-800 hover:bg-slate-700 text-slate-200"
            aria-label="放大"
          >
            <ZoomIn size={13} />
          </button>
          <button
            type="button"
            onClick={onResetView}
            className="px-2 py-1 rounded bg-slate-800 hover:bg-slate-700 text-slate-200 flex items-center gap-1"
            title="重置缩放与平移"
          >
            <Maximize2 size={12} /> 重置
          </button>
        </div>
        {canSlider && (
          <div className="flex items-center gap-2 text-[11px]">
            <span>原图</span>
            <input
              type="range"
              min={5}
              max={95}
              value={Math.round(ratio * 100)}
              onChange={(e) => onCompareRatioChange(clampCompareRatio(Number(e.target.value) / 100))}
              className="w-40 accent-cyan-500"
              aria-label="原图与图纸对比滑块"
            />
            <span>图纸</span>
            <span className="font-mono text-cyan-300">{Math.round(ratio * 100)}%</span>
          </div>
        )}
      </div>

      <div
        className={`relative overflow-hidden rounded-xl bg-slate-200 border border-slate-800 ${compact ? "h-[420px]" : "h-[540px]"}`}
      >
        {canSlider && originalImageUrl ? (
          <>
            {/* eslint-disable-next-line @next/next/no-img-element */}
            <img
              src={originalImageUrl}
              alt="原始设计资料"
              className="absolute inset-0 w-full h-full object-contain bg-white"
            />
            <div className="absolute inset-0" style={{ clipPath: `inset(0 0 0 ${ratio * 100}%)` }}>
              {drawingPane}
            </div>
            <div
              className="absolute top-0 bottom-0 w-0.5 bg-cyan-500 pointer-events-none shadow-[0_0_8px_rgba(6,182,212,0.9)]"
              style={{ left: `${ratio * 100}%` }}
            />
            <div className="absolute top-2 left-2 px-2 py-0.5 rounded bg-slate-900/80 text-[10px] text-slate-200">原始资料</div>
            <div className="absolute top-2 right-2 px-2 py-0.5 rounded bg-slate-900/80 text-[10px] text-cyan-200">AI 生成图纸</div>
          </>
        ) : (
          drawingPane
        )}
      </div>
    </div>
  );
}

function renderPrimitive(p: SvgPrimitive, key: number) {
  const a = p.attrs;
  switch (p.tag) {
    case "rect":
      return (
        <rect
          key={key}
          x={a.x}
          y={a.y}
          width={a.width}
          height={a.height}
          fill={a.fill}
          stroke={a.stroke}
          strokeWidth={a["stroke-width"]}
          strokeDasharray={a["stroke-dasharray"]}
        />
      );
    case "line":
      return (
        <line
          key={key}
          x1={a.x1}
          y1={a.y1}
          x2={a.x2}
          y2={a.y2}
          fill={a.fill}
          stroke={a.stroke}
          strokeWidth={a["stroke-width"]}
          strokeDasharray={a["stroke-dasharray"]}
        />
      );
    case "circle":
      return (
        <circle
          key={key}
          cx={a.cx}
          cy={a.cy}
          r={a.r}
          fill={a.fill}
          stroke={a.stroke}
          strokeWidth={a["stroke-width"]}
          strokeDasharray={a["stroke-dasharray"]}
        />
      );
    case "polyline":
      return (
        <polyline
          key={key}
          points={a.points}
          fill={a.fill}
          stroke={a.stroke}
          strokeWidth={a["stroke-width"]}
          strokeDasharray={a["stroke-dasharray"]}
        />
      );
    case "polygon":
      return (
        <polygon
          key={key}
          points={a.points}
          fill={a.fill}
          stroke={a.stroke}
          strokeWidth={a["stroke-width"]}
          strokeDasharray={a["stroke-dasharray"]}
        />
      );
    case "text":
      return (
        <text
          key={key}
          x={a.x}
          y={a.y}
          fill={a.fill}
          fontFamily={a["font-family"]}
          fontSize={a["font-size"]}
          transform={a.transform}
        >
          {p.text}
        </text>
      );
  }
}
