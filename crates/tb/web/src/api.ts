export const PHASES = ["backlog", "planning", "working", "reviewing", "final", "done"] as const;

export type Phase = (typeof PHASES)[number];

export type Step = Exclude<Phase, "done">;

export const STEPS = PHASES.filter((phase): phase is Step => phase !== "done");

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
  verdict: boolean;
}

export interface SessionCopy {
  focus: string | null;
  resume: string | null;
}

export interface SessionActivity {
  text: string;
  at: number | null;
}

export interface BackgroundShell {
  label: string;
  since: number;
}

export function formatRunTime(seconds: number): string {
  const minutes = Math.max(0, Math.floor(seconds / 60));
  if (minutes < 1) return "<1m";
  if (minutes < 60) return `${minutes}m`;
  return `${Math.floor(minutes / 60)}h ${minutes % 60}m`;
}

export interface SessionEta {
  at: number;
  guess: boolean;
}

export interface SessionLink {
  id: number;
  title: string;
}

export interface SessionWorker {
  id: number;
  title: string;
  phase: Phase;
  state: string | null;
  stopped: boolean;
  paused?: boolean;
  waiting: boolean;
  group_id?: number | null;
}

export interface UpNextItem {
  title: string;
  why: string;
}

export interface TimelineEntry {
  at: number;
  kind: string;
  detail: string | null;
  session: SessionLink | null;
}

export interface PageEntry {
  id: string;
  title: string;
  kind: "verdict" | "plan" | "page";
  state: "live" | "saved" | "text";
  waiting: boolean;
  at: number;
  kept?: boolean;
  goes_at?: number;
  group: string;
  session_id: number | null;
  session_title: string | null;
  url: string;
  answer_url: string | null;
}

export interface AgentFile {
  id: number;
  kind: "md" | "pdf" | "csv" | "docx" | "xlsx";
  title: string;
  folder: string;
  path: string;
  at: number;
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
  resumed_by_hand?: boolean;
  made_by_hand?: boolean;
  stopped: boolean;
  closed: boolean;
  paused?: boolean;
  paused_at?: number | null;
  pause_note?: string | null;
  paused_phase?: Phase | null;
  priority: number;
  state: string | null;
  waiting: boolean;
  waiting_source: string | null;
  waiting_since?: number | null;
  activity: SessionActivity | null;
  background: BackgroundShell[];
  error: string | null;
  branch: string | null;
  worktree: string | null;
  workspace_id: string | null;
  pane_id: string | null;
  agent_name: string | null;
  first_mate?: boolean;
  orchestrator?: boolean;
  parent?: SessionLink | null;
  workers?: SessionWorker[];
  up_next?: UpNextItem[];
  claude_session_id: string | null;
  claude_session_ids: string[];
  pages: SessionPage[];
  copy: SessionCopy;
  last_screen: string | null;
  ram_mb: number | null;
  ram_peak_mb: number | null;
  ram_estimate_mb: number | null;
  eta: SessionEta | null;
  created_at: number;
  started_at: number | null;
  ended_at: number | null;
  dispatch?: boolean;
  step?: Step | null;
  project_id?: number | null;
  button_id?: number | null;
  by_itself?: boolean;
  held?: boolean;
  run_state?: RunState | null;
  question?: string | null;
  quick?: string[];
  verdict?: SessionVerdict | null;
  code?: boolean;
  asleep?: boolean;
  older?: OlderResult[];
  audit?: "report" | "approved" | null;
}

export type RunState = "starting" | "not_started" | "working" | "needs_you" | "ready" | "paused" | "idle";

export interface SessionVerdict {
  word: string | null;
  text: string;
  needs: string | null;
  at: number;
}

export interface OlderResult {
  id: number;
  at: number;
  word: string | null;
  text: string;
}

export interface Project {
  id: number;
  name: string;
  folder: string;
  last_used_at: number | null;
  prompts_this_month: number;
  rules?: string | null;
}

export type AuditResult =
  | "not_checked"
  | "checked"
  | "in_line"
  | "checking"
  | "needs_yes"
  | "nothing_to_change"
  | "changing"
  | "changed"
  | "failed";

export interface AuditPlace {
  project_id: number;
  name: string;
  is_global: boolean;
  rules: string;
  checked_at: number | null;
  result: AuditResult;
  session_id: number | null;
}

export interface Audit {
  model: string;
  is_new_model: boolean;
  places: AuditPlace[];
}

export interface ProjectGuess {
  state: "sure" | "unsure";
  project_id: number | null;
  three: number[];
  risky: boolean;
  votes: number;
}

export interface RamApp {
  name: string;
  mb: number;
}

export interface LowRam {
  free: number;
  apps: RamApp[];
  asleep: number;
}

export interface StartedRun {
  session: Session;
  others: number[];
}

export interface RepeatPlan {
  every_hours: number;
  from: string;
  until: string;
  days: boolean[];
}

export interface TaskButton extends Partial<RepeatPlan> {
  id: number;
  name: string;
  icon: "case" | "chart" | "gym" | "disk" | "cal" | "checks" | "folder" | "play";
  kind: "run" | "audit";
  project_id: number | null;
  prompt: string;
  repeats?: boolean;
  last_run_at: number | null;
  next_run_at: number | null;
}

export interface Status {
  running: number;
  queued: number;
  waiting: number;
  ram_free_percent: number;
  max_running: number | null;
  min_free_percent: number;
  queue_needs_percent?: number;
  sessions_ram_mb: number;
  ram_estimate_mb: number;
  room_for_runs?: number;
  ram_apps?: RamApp[];
}

export interface Group {
  id: number;
  name: string;
  folders: string[];
  running: number;
  queued: number;
  waiting: number;
  task_sessions?: number;
  mate_sessions?: number;
}

export interface Job {
  id: number;
  title: string;
  repo: string;
  parts_total: number;
  parts_final: number;
  sessions: number[];
}

export interface Reminder {
  id: number;
  text: string;
  due: string | null;
  session_id: number | null;
  session_title: string | null;
  created_at: number;
}

export interface MateUpdate {
  text: string;
  at: number;
  author?: "you" | "mate";
}

export interface FirstMateInfo {
  session: Session | null;
  updates: MateUpdate[];
}

export interface HerdrPane {
  pane: string;
  cwd: string;
  title: string;
  state: "idle" | "working" | "blocked" | "unknown";
  step?: Step | null;
  project_id?: number | null;
  question?: string | null;
  quick?: string[];
  waiting_since?: number | null;
  verdict?: SessionVerdict | null;
  unread?: boolean;
  ram_mb?: number | null;
  started_at?: number | null;
}

export interface ModelSettings {
  model: string;
  effort: string;
  models: { id: string; name: string }[];
  efforts: string[];
}

export interface Skill {
  name: string;
  description: string;
  source: "user" | "repo";
}

export interface FolderMatch {
  path: string;
  known: boolean;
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

type SendMethod = "POST" | "PATCH" | "DELETE";

export interface Answer<T> {
  status: number;
  body: T | null;
  error: string | null;
  lowRam: LowRam | null;
}

export async function askServer<T>(url: string, method: SendMethod, body?: unknown, signal?: AbortSignal): Promise<Answer<T>> {
  try {
    const response = await fetch(url, {
      method,
      headers: { "Content-Type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
      signal,
    });
    const answer = await response.json().catch(() => null);
    if (response.ok) return { status: response.status, body: answer, error: null, lowRam: null };
    const error = answer?.error ?? `Request failed (${response.status})`;
    return { status: response.status, body: null, error, lowRam: answer?.low_ram ?? null };
  } catch {
    return { status: 0, body: null, error: "Could not reach the server", lowRam: null };
  }
}

export async function sendRequest(url: string, method: SendMethod, body?: unknown): Promise<string | null> {
  return (await askServer(url, method, body)).error;
}

export function isRamLow(status: Status): boolean {
  return status.ram_free_percent < status.min_free_percent;
}

export function formatTime(seconds: number | null): string {
  return seconds === null ? "" : new Date(seconds * 1000).toLocaleString();
}

export function getLavishLink(page: PageEntry): string | null {
  return page.answer_url?.startsWith("http://127.0.0.1:") ? page.answer_url : null;
}

export function formatRam(megabytes: number): string {
  return megabytes >= 1000 ? `${(megabytes / 1024).toFixed(1)} GB` : `${megabytes} MB`;
}

export function formatFinishTime(seconds: number): string {
  const date = new Date(seconds * 1000);
  return `${String(date.getHours()).padStart(2, "0")}:${String(date.getMinutes()).padStart(2, "0")}`;
}

export function formatClock(seconds: number): string {
  const date = new Date(seconds * 1000);
  const time = formatFinishTime(seconds);
  if (date.toDateString() === new Date().toDateString()) return time;
  return `${date.toLocaleDateString("en-GB", { day: "numeric", month: "short" })} ${time}`;
}

export function formatEta(eta: SessionEta | null | undefined): string | null {
  if (eta == null || Number.isNaN(new Date(eta.at * 1000).getTime())) return null;
  return `~${formatFinishTime(eta.at)}${eta.guess ? " guess" : ""}`;
}

export function getQueuePositions(sessions: Session[]): Map<number, number> {
  const queued = sessions
    .filter((session) => session.queued && !session.first_mate)
    .sort((first, second) => (second.priority ?? 0) - (first.priority ?? 0) || first.id - second.id);
  return new Map(queued.map((session, index) => [session.id, index + 1]));
}

export function approveAudit(projectId: number): Promise<string | null> {
  return sendRequest(`/api/audit/${projectId}/approve`, "POST", {});
}
