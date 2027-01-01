"use client";

import { Search, X } from "lucide-react";
import {
  STATE_GROUP_LABELS,
  STATE_GROUP_ORDER,
  summarizeJobCounts,
  type JobFilter,
  type StateGroup,
} from "@/lib/aad/jobFilters";
import type { JobSummary } from "@/lib/aad/types";

interface JobFilterBarProps {
  jobs: JobSummary[];
  lanes: string[];
  filter: JobFilter;
  onChange: (filter: JobFilter) => void;
  resultCount: number;
}

export function JobFilterBar({ jobs, lanes, filter, onChange, resultCount }: JobFilterBarProps) {
  const counts = summarizeJobCounts(jobs);
  return (
    <div className="space-y-2">
      <div className="relative">
        <Search size={13} className="absolute left-2.5 top-2.5 text-slate-500" />
        <input
          value={filter.keyword}
          onChange={(e) => onChange({ ...filter, keyword: e.target.value })}
          placeholder="搜索图号 / 标题 / 状态 / 泳道"
          aria-label="搜索图纸任务"
          className="w-full bg-slate-950 border border-slate-700 rounded-lg pl-8 pr-7 py-1.5 text-xs text-slate-200 placeholder:text-slate-600"
        />
        {filter.keyword && (
          <button
            type="button"
            onClick={() => onChange({ ...filter, keyword: "" })}
            aria-label="清空搜索"
            className="absolute right-2 top-2 text-slate-500 hover:text-slate-300"
          >
            <X size={13} />
          </button>
        )}
      </div>
      <div className="flex flex-wrap gap-1">
        {STATE_GROUP_ORDER.map((group: StateGroup) => (
          <button
            key={group}
            type="button"
            onClick={() => onChange({ ...filter, stateGroup: group })}
            className={`px-2 py-0.5 rounded-md border text-[10px] transition ${
              filter.stateGroup === group
                ? "bg-cyan-500/20 border-cyan-500/40 text-cyan-200"
                : "bg-slate-950 border-slate-800 text-slate-500 hover:text-slate-300"
            }`}
          >
            {STATE_GROUP_LABELS[group]} {counts.byStateGroup[group]}
          </button>
        ))}
      </div>
      <div className="flex items-center gap-2">
        <select
          value={filter.lane ?? ""}
          onChange={(e) => onChange({ ...filter, lane: e.target.value || null })}
          aria-label="按泳道筛选"
          className="flex-1 bg-slate-950 border border-slate-700 rounded-lg px-2 py-1 text-[11px] text-slate-300"
        >
          <option value="">全部泳道（{lanes.length}）</option>
          {lanes.map((lane) => (
            <option key={lane} value={lane}>
              {lane} · {counts.byLane[lane] ?? 0}
            </option>
          ))}
        </select>
        <span className="text-[10px] text-slate-500 shrink-0" data-testid="job-filter-count">
          命中 {resultCount}/{counts.total}
        </span>
      </div>
    </div>
  );
}
