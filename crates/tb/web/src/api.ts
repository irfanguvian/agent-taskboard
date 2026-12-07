export const PHASES = ["backlog", "planning", "working", "reviewing", "final", "done"] as const;

export type Phase = (typeof PHASES)[number];

export const PHASE_LABELS: Record<Phase, string> = {
  backlog: "Backlog",
  planning: "Planning",
  working: "Working",
  reviewing: "Reviewing",
  final: "Final",
  done: "Done",
};

export interface SessionPage {
  id: number;
  path: string;
  state: "live" | "saved";
  touched_at: number;
}

export interface SessionCopy {
  focus: string | null;
  resume: string | null;
}

export interface Session {
  id: number;
  title: string;
  repo: string;
  group_id: number;
  job_id: number | null;
  prompt: string | null;
  scope: string | null;
  goal: string | null;
  done_check: string | null;
  phase: Phase;
  queued: boolean;
  state: string | null;
  waiting: boolean;
  waiting_source: string | null;
  error: string | null;
  branch: string | null;
  worktree: string | null;
  workspace_id: string | null;
  pane_id: string | null;
  agent_name: string | null;
  first_mate?: boolean;
  claude_session_id: string | null;
  claude_session_ids: string[];
  pages: SessionPage[];
  copy: SessionCopy;
  created_at: number;
  started_at: number | null;
  ended_at: number | null;
}

export interface Status {
  running: number;
  queued: number;
  waiting: number;
  ram_free_percent: number;
  max_running: number;
  min_free_percent: number;
}

export interface Group {
  id: number;
  name: string;
  folders: string[];
  running: number;
  queued: number;
  waiting: number;
}

export interface Job {
  id: number;
  title: string;
  repo: string;
  parts_total: number;
  parts_final: number;
  sessions: number[];
}

export interface NewSession {
  title: string;
  repo: string;
  prompt: string;
}

export async function getJson<T>(url: string): Promise<T> {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`Request failed (${response.status})`);
  return response.json();
}

export async function sendRequest(url: string, method: "POST" | "PATCH", body?: unknown): Promise<string | null> {
  try {
    const response = await fetch(url, {
      method,
      headers: { "Content-Type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    if (response.ok) return null;
    const failure = await response.json().catch(() => null);
    return failure?.error ?? `Request failed (${response.status})`;
  } catch {
    return "Could not reach the server";
  }
}

export async function startFirstMate(): Promise<Session | string> {
  try {
    const response = await fetch("/api/firstmate", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: "{}",
    });
    const body = await response.json().catch(() => null);
    if (!response.ok) return body?.error ?? `Request failed (${response.status})`;
    return body as Session;
  } catch {
    return "Could not reach the server";
  }
}

export function withGroup(url: string, groupId: number | null): string {
  return groupId === null ? url : `${url}?group=${groupId}`;
}

export function formatTime(seconds: number | null): string {
  return seconds === null ? "" : new Date(seconds * 1000).toLocaleString();
}
