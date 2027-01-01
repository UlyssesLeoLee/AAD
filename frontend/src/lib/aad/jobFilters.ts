/** Pure job search/filter + `.nema` collaboration trace timeline helpers. */

import type { JobSummary, TraceEntry } from "./types";

export type StateGroup = "all" | "active" | "review" | "done" | "blocked";

export const STATE_GROUP_ORDER: StateGroup[] = ["all", "active", "review", "done", "blocked"];

export const STATE_GROUP_LABELS: Record<StateGroup, string> = {
  all: "全部",
  active: "进行中",
  review: "待校审",
  done: "已通过",
  blocked: "异常",
};

export const STATE_GROUPS: Record<StateGroup, readonly string[]> = {
  all: [],
  active: ["INTAKE", "RECONSTRUCT", "VERIFY", "REWORK"],
  review: ["REVIEW"],
  done: ["APPROVED", "RELEASED"],
  blocked: ["BLOCKED"],
};

export interface JobFilter {
  keyword: string;
  stateGroup: StateGroup;
  lane: string | null;
}

export const EMPTY_JOB_FILTER: JobFilter = { keyword: "", stateGroup: "all", lane: null };

export interface JobCountSummary {
  total: number;
  byState: Record<string, number>;
  byLane: Record<string, number>;
  byStateGroup: Record<StateGroup, number>;
}

export function stateGroupOf(state: string): StateGroup {
  for (const group of STATE_GROUP_ORDER) {
    if (group !== "all" && (STATE_GROUPS[group] as readonly string[]).includes(state)) return group;
  }
  return "active";
}

/** Match keyword tokens (all tokens must appear in drawing_no / title / state / lane_name). */
export function filterJobs(jobs: JobSummary[], filter: JobFilter): JobSummary[] {
  const tokens = filter.keyword.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const allowedStates = filter.stateGroup === "all" ? null : new Set(STATE_GROUPS[filter.stateGroup]);
  return jobs.filter((job) => {
    if (allowedStates && !allowedStates.has(job.state)) return false;
    if (filter.lane && job.lane_name !== filter.lane) return false;
    if (tokens.length === 0) return true;
    const haystack = [job.drawing_no, job.title, job.state, job.lane_name].join(" ").toLowerCase();
    return tokens.every((token) => haystack.includes(token));
  });
}

export function summarizeJobCounts(jobs: JobSummary[]): JobCountSummary {
  const summary: JobCountSummary = {
    total: jobs.length,
    byState: {},
    byLane: {},
    byStateGroup: { all: jobs.length, active: 0, review: 0, done: 0, blocked: 0 },
  };
  for (const job of jobs) {
    summary.byState[job.state] = (summary.byState[job.state] ?? 0) + 1;
    summary.byLane[job.lane_name] = (summary.byLane[job.lane_name] ?? 0) + 1;
    summary.byStateGroup[stateGroupOf(job.state)] += 1;
  }
  return summary;
}

export interface TraceTimelineItem {
  index: number;
  editor: string;
  change: string;
  editedAt: string;
  timeLabel: string;
  hasTimestamp: boolean;
  revision: number;
}

function formatTimestamp(raw: string): { label: string; valid: boolean } {
  if (!raw || !raw.trim()) return { label: "时间未记录", valid: false };
  const date = new Date(raw);
  if (Number.isNaN(date.getTime())) return { label: raw.trim(), valid: false };
  const pad = (n: number) => String(n).padStart(2, "0");
  return {
    label: `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`,
    valid: true,
  };
}

/** Format `.nema` trace entries into an append-only timeline view model. */
export function formatTraceTimeline(traces: TraceEntry[]): TraceTimelineItem[] {
  return traces.map((trace, idx) => {
    const formatted = formatTimestamp(trace.edited_at ?? "");
    return {
      index: idx + 1,
      editor: trace.editor || "unknown",
      change: trace.change || "",
      editedAt: trace.edited_at ?? "",
      timeLabel: formatted.label,
      hasTimestamp: formatted.valid,
      revision: idx + 1,
    };
  });
}
