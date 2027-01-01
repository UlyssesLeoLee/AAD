"use client";

import { Clock, GitCommitHorizontal } from "lucide-react";
import { formatTraceTimeline } from "@/lib/aad/jobFilters";
import type { TraceEntry } from "@/lib/aad/types";

/** `.nema` collaboration trace timeline (append-only editing trail). */
export function TraceTimeline({ traces }: { traces: TraceEntry[] }) {
  const items = formatTraceTimeline(traces);
  return (
    <div className="pt-2 border-t border-slate-800 space-y-2">
      <div className="text-[11px] text-slate-400 font-medium flex items-center gap-1.5">
        <GitCommitHorizontal size={13} className="text-cyan-400" />
        .nema 协作轨迹时间线（{items.length} 条）
      </div>
      {items.length === 0 ? (
        <div className="text-[11px] text-slate-600">暂无协作痕迹</div>
      ) : (
        <ol className="max-h-48 overflow-y-auto space-y-2 border-l border-slate-700 ml-2 pl-3">
          {items.map((item) => (
            <li key={item.index} className="relative text-[10px] leading-snug">
              <span className="absolute -left-[17px] top-1 w-2 h-2 rounded-full bg-cyan-500/80 ring-2 ring-slate-900" />
              <div className="flex items-center justify-between gap-2">
                <span className="text-cyan-300 font-medium truncate">{item.editor}</span>
                <span className="font-mono text-slate-600 shrink-0">#{item.revision}</span>
              </div>
              <div className="text-slate-300 mt-0.5 break-words">{item.change}</div>
              <div className="text-slate-500 mt-0.5 flex items-center gap-1">
                <Clock size={9} />
                {item.timeLabel}
              </div>
            </li>
          ))}
        </ol>
      )}
    </div>
  );
}
