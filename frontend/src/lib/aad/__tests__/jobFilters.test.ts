import { describe, expect, it } from "vitest";
import {
  EMPTY_JOB_FILTER,
  STATE_GROUPS,
  filterJobs,
  formatTraceTimeline,
  stateGroupOf,
  summarizeJobCounts,
} from "../jobFilters";
import type { JobSummary } from "../types";

const base = { quality: { passed: true, score: 0.9, entity_count: 2, dimension_count: 1, warning_count: 0 } };
const JOBS = [
  { ...base, id: "1", drawing_no: "AAD-0001", title: "法兰盘", state: "REVIEW", lane_name: "04-人工校审与试制" },
  { ...base, id: "2", drawing_no: "AAD-0002", title: "安装板", state: "APPROVED", lane_name: "05-出图归档与PLM" },
  { ...base, id: "3", drawing_no: "AAD-0003", title: "传动轴", state: "BLOCKED", lane_name: "01-资料接入" },
  { ...base, id: "4", drawing_no: "AAD-0004", title: "角支架", state: "REWORK", lane_name: "01-资料接入" },
] as JobSummary[];

describe("AAD jobFilters", () => {
  it("filters jobs by keyword across drawing number, title, state and lane", () => {
    expect(filterJobs(JOBS, EMPTY_JOB_FILTER)).toHaveLength(4);
    expect(filterJobs(JOBS, { keyword: "aad-0002", stateGroup: "all", lane: null }).map((j) => j.id)).toEqual(["2"]);
    expect(filterJobs(JOBS, { keyword: "法兰", stateGroup: "all", lane: null }).map((j) => j.id)).toEqual(["1"]);
    expect(filterJobs(JOBS, { keyword: "blocked", stateGroup: "all", lane: null }).map((j) => j.id)).toEqual(["3"]);
    expect(filterJobs(JOBS, { keyword: "PLM 安装", stateGroup: "all", lane: null }).map((j) => j.id)).toEqual(["2"]);
    expect(filterJobs(JOBS, { keyword: "不存在的词", stateGroup: "all", lane: null })).toHaveLength(0);
  });

  it("combines state group and lane filters", () => {
    expect(STATE_GROUPS.active).toContain("REWORK");
    expect(stateGroupOf("REWORK")).toBe("active");
    expect(stateGroupOf("UNKNOWN")).toBe("active");
    expect(
      filterJobs(JOBS, { keyword: "", stateGroup: "active", lane: "01-资料接入" }).map((j) => j.id),
    ).toEqual(["4"]);
    expect(filterJobs(JOBS, { keyword: "", stateGroup: "done", lane: null }).map((j) => j.id)).toEqual(["2"]);
    expect(filterJobs(JOBS, { keyword: "", stateGroup: "blocked", lane: null }).map((j) => j.id)).toEqual(["3"]);
  });

  it("summarizes counts by state, lane and state group", () => {
    const counts = summarizeJobCounts(JOBS);
    expect(counts.total).toBe(4);
    expect(counts.byState.REVIEW).toBe(1);
    expect(counts.byLane["01-资料接入"]).toBe(2);
    expect(counts.byStateGroup).toEqual({ all: 4, active: 1, review: 1, done: 1, blocked: 1 });
    expect(summarizeJobCounts([]).total).toBe(0);
  });

  it("formats .nema collaboration traces into a timeline view model", () => {
    expect(formatTraceTimeline([])).toEqual([]);
    const timeline = formatTraceTimeline([
      { editor: "cad-engine", edited_at: "2027-01-01T08:05:00.000Z", change: "生成 AAD-0001" },
      { editor: "lead", edited_at: "not-a-date", change: "人工校审批准" },
      { editor: "", edited_at: "", change: "" },
    ]);
    expect(timeline).toHaveLength(3);
    expect(timeline[0]).toMatchObject({ index: 1, revision: 1, editor: "cad-engine", hasTimestamp: true });
    expect(timeline[0].timeLabel).toMatch(/^\d{4}-\d{2}-\d{2} \d{2}:\d{2}$/);
    expect(timeline[1]).toMatchObject({ index: 2, revision: 2, editor: "lead", timeLabel: "not-a-date", hasTimestamp: false });
    expect(timeline[2]).toMatchObject({ index: 3, revision: 3, editor: "unknown", change: "", timeLabel: "时间未记录" });
  });
});
