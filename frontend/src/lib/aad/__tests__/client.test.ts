import { afterEach, describe, expect, it, vi } from "vitest";
import { groupJobsByLane, jobFileUrl, stateBadgeClass } from "../client";
import { taskViewFromStrictDocument, type NemaStrictDocument } from "@/lib/nema/nema";
import type { JobSummary } from "../types";

afterEach(() => {
  vi.restoreAllMocks();
});

describe("AAD client helpers", () => {
  it("builds file download URLs and stable state badge styles", () => {
    expect(jobFileUrl("abc", "dxf")).toBe("/api/aad/jobs/abc/file/dxf");
    expect(stateBadgeClass("APPROVED")).toContain("sky");
    expect(stateBadgeClass("UNKNOWN")).toContain("slate");
  });

  it("groups kanban summaries into Star lanes", () => {
    const base = { quality: { passed: true, score: 0.9, entity_count: 2, dimension_count: 1, warning_count: 0 } };
    const jobs = [
      { ...base, id: "1", lane_name: "04-人工校审与试制", state: "REVIEW" },
      { ...base, id: "2", lane_name: "05-出图归档与PLM", state: "APPROVED" },
    ] as JobSummary[];
    const grouped = groupJobsByLane(jobs, ["01-资料接入", "04-人工校审与试制", "05-出图归档与PLM"]);
    expect(grouped["01-资料接入"]).toHaveLength(0);
    expect(grouped["04-人工校审与试制"][0].id).toBe("1");
    expect(grouped["05-出图归档与PLM"][0].state).toBe("APPROVED");
  });

  it("Star taskViewFromStrictDocument consumes the backend NEMA AST shape", () => {
    const doc: NemaStrictDocument = {
      domains: [
        {
          mode: "five_w_one_h",
          id: "1",
          revision: "1",
          columns: null,
          explicit_header: false,
          declared_width: null,
          records: [[
            { kind: "value", value: "法兰盘 CAD 出图" },
            { kind: "value", value: "手画图转 CAD" },
            { kind: "value", value: "CV 识别 + 人工校审" },
            { kind: "value", value: "cad-engine,lead" },
            { kind: "value", value: "2027-01-01" },
            { kind: "value", value: "sketch.png" },
          ]],
        },
        {
          mode: "table",
          id: "2",
          revision: "1",
          columns: ["Field", "Value"],
          explicit_header: true,
          declared_width: null,
          records: [
            [{ kind: "value", value: "file" }, { kind: "value", value: "AAD-0001.dxf" }],
          ],
        },
      ],
    };
    const view = taskViewFromStrictDocument(doc);
    expect(view.title).toBe("法兰盘 CAD 出图");
    expect(view.who).toEqual(["cad-engine", "lead"]);
    expect(view.filePath).toBe("AAD-0001.dxf");
  });
});
