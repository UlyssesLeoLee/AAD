import type {
  CadJob,
  ExportResult,
  JobSummary,
  PipelineOptionsInput,
  WorkspaceOverview,
} from "./types";

const API_BASE = "/api/aad";

export class AadApiError extends Error {
  code: string;
  status: number;

  constructor(message: string, code = "AAD_REQUEST_FAILED", status = 500) {
    super(message);
    this.name = "AadApiError";
    this.code = code;
    this.status = status;
  }
}

async function requestJson<T>(path: string, init?: RequestInit): Promise<T> {
  const res = await fetch(`${API_BASE}${path}`, {
    cache: "no-store",
    ...init,
    headers: {
      ...(init?.body ? { "content-type": "application/json" } : {}),
      ...(init?.headers ?? {}),
    },
  });
  const text = await res.text();
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    throw new AadApiError(`后端返回非 JSON 响应（HTTP ${res.status}）`, "INVALID_RESPONSE", res.status);
  }
  if (!res.ok) {
    const err = (parsed as { error?: { code?: string; message?: string } | string })?.error;
    if (typeof err === "object" && err !== null) {
      throw new AadApiError(err.message ?? `HTTP ${res.status}`, err.code ?? "AAD_ERROR", res.status);
    }
    throw new AadApiError(String(err ?? `HTTP ${res.status}`), "AAD_ERROR", res.status);
  }
  return parsed as T;
}

export function getWorkspace(): Promise<WorkspaceOverview> {
  return requestJson<WorkspaceOverview>("/workspace");
}

export async function listJobs(): Promise<JobSummary[]> {
  const data = await requestJson<{ jobs: JobSummary[] }>("/jobs");
  return data.jobs;
}

export async function getJob(id: string): Promise<CadJob> {
  const data = await requestJson<{ job: CadJob }>(`/jobs/${encodeURIComponent(id)}`);
  return data.job;
}

export function arrayBufferToBase64(buffer: ArrayBuffer): string {
  const bytes = new Uint8Array(buffer);
  let binary = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}

export async function createJobFromFile(file: File, options: PipelineOptionsInput): Promise<CadJob> {
  const content_base64 = arrayBufferToBase64(await file.arrayBuffer());
  const data = await requestJson<{ job: CadJob }>("/jobs", {
    method: "POST",
    body: JSON.stringify({ filename: file.name, content_base64, options }),
  });
  return data.job;
}

export async function createTextJob(text: string, options: PipelineOptionsInput): Promise<CadJob> {
  const data = await requestJson<{ job: CadJob }>("/jobs", {
    method: "POST",
    body: JSON.stringify({ filename: "parametric_spec.txt", text, options }),
  });
  return data.job;
}

export async function runDemo(kind: string, provider = "heuristic"): Promise<CadJob> {
  const data = await requestJson<{ job: CadJob }>("/demo", {
    method: "POST",
    body: JSON.stringify({ kind, provider }),
  });
  return data.job;
}

export async function approveJob(id: string, role: string, note?: string): Promise<CadJob> {
  const data = await requestJson<{ job: CadJob }>(`/jobs/${encodeURIComponent(id)}/approve`, {
    method: "POST",
    body: JSON.stringify({ role, note }),
  });
  return data.job;
}

export async function releaseJob(id: string, role: string): Promise<CadJob> {
  const data = await requestJson<{ job: CadJob }>(`/jobs/${encodeURIComponent(id)}/release`, {
    method: "POST",
    body: JSON.stringify({ role }),
  });
  return data.job;
}

export async function reworkJob(
  id: string,
  reason: string,
  extraHint?: string,
  role = "lead",
): Promise<CadJob> {
  const data = await requestJson<{ job: CadJob }>(`/jobs/${encodeURIComponent(id)}/rework`, {
    method: "POST",
    body: JSON.stringify({ reason, extra_hint: extraHint, role }),
  });
  return data.job;
}

export function exportJob(
  id: string,
  params: { production: boolean; confirm: boolean; role: string; idempotency_key?: string },
): Promise<ExportResult> {
  return requestJson<ExportResult>(`/jobs/${encodeURIComponent(id)}/export`, {
    method: "POST",
    body: JSON.stringify(params),
  });
}

export function jobFileUrl(id: string, kind: string): string {
  return `${API_BASE}/jobs/${encodeURIComponent(id)}/file/${encodeURIComponent(kind)}`;
}

export function stateBadgeClass(state: string): string {
  switch (state) {
    case "RELEASED":
      return "bg-emerald-500/20 text-emerald-300 border-emerald-500/40";
    case "APPROVED":
      return "bg-sky-500/20 text-sky-300 border-sky-500/40";
    case "REVIEW":
      return "bg-amber-500/20 text-amber-200 border-amber-500/40";
    case "BLOCKED":
      return "bg-rose-500/20 text-rose-300 border-rose-500/40";
    case "REWORK":
      return "bg-orange-500/20 text-orange-300 border-orange-500/40";
    default:
      return "bg-slate-500/20 text-slate-300 border-slate-500/40";
  }
}

export function groupJobsByLane(jobs: JobSummary[], laneNames: string[]): Record<string, JobSummary[]> {
  const out: Record<string, JobSummary[]> = {};
  for (const name of laneNames) out[name] = [];
  for (const job of jobs) {
    if (!out[job.lane_name]) out[job.lane_name] = [];
    out[job.lane_name].push(job);
  }
  return out;
}
