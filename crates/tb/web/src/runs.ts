import { getActivityLine } from "./Board";
import { HerdrPane, OlderResult, Phase, Project, RunState, Session, SessionVerdict, SessionWorker, formatRam, formatRunTime } from "./api";
import { Look } from "./icons";
import { formatMoment } from "./moments";

const RUN_STATE_LABELS: Record<RunState, string> = {
  starting: "Starting",
  not_started: "Not Started",
  working: "Working",
  needs_you: "Needs You",
  ready: "Ready",
  paused: "Paused",
  idle: "Idle",
};

const PANE_STATE_LABELS: Record<HerdrPane["state"], string> = {
  blocked: "Waiting",
  working: "Working",
  idle: "Idle",
  unknown: "Unknown",
};

const RUN_LOOKS: Record<Exclude<RunState, "ready">, Look> = {
  starting: "working",
  not_started: "failed",
  working: "working",
  needs_you: "needs",
  paused: "paused",
  idle: "idle",
};

const RUNNING_STATES: RunState[] = ["starting", "working", "paused", "idle"];
const WORKING_PHASES: Phase[] = ["planning", "working", "reviewing"];
const FAILED_WORDS = ["FAIL", "BLOCKED"];

function getResultLook(verdict: SessionVerdict | null | undefined): Look {
  return FAILED_WORDS.includes(verdict?.word ?? "") ? "failed" : "ready";
}

export function getRunLabel(session: Session): string {
  return RUN_STATE_LABELS[session.run_state ?? "idle"];
}

export function getRunLook(session: Session): Look {
  const state = session.run_state ?? "idle";
  return state === "ready" ? getResultLook(session.verdict) : RUN_LOOKS[state];
}

export function getPaneLabel(pane: HerdrPane): string {
  return PANE_STATE_LABELS[pane.state] ?? PANE_STATE_LABELS.unknown;
}

export function getPaneLook(pane: HerdrPane): Look {
  if (isPaneNeedingYou(pane) || pane.state === "blocked") return "needs";
  if (isPaneReady(pane)) return getResultLook(pane.verdict);
  return pane.state === "working" ? "working" : "idle";
}

export function getTicketLook(ticket: Session | SessionWorker): Look {
  if (ticket.paused) return "paused";
  if (ticket.stopped) return "stopped";
  if (ticket.waiting) return "needs";
  if (ticket.phase === "backlog") return "queued";
  if (ticket.phase === "final" || ticket.phase === "done") return "ready";
  return ticket.state === "idle" ? "idle" : "working";
}

export function getColumn(work: Session | HerdrPane): Phase | null {
  if (!("pane" in work) && !work.dispatch) return work.phase;
  return work.step === undefined ? "working" : work.step;
}

export function getPaneTitle(pane: HerdrPane): string {
  return pane.title || pane.pane;
}

export function isPaneNeedingYou(pane: HerdrPane): boolean {
  return Boolean(pane.question);
}

export function isPaneReady(pane: HerdrPane): boolean {
  return pane.unread === true && !isPaneNeedingYou(pane);
}

export function getPaneWhere(pane: HerdrPane): string {
  const label = isPaneNeedingYou(pane) ? "Needs You" : isPaneReady(pane) ? "Finished" : getPaneLabel(pane);
  return `${label}, you opened it in herdr`;
}

export function isRunRunning(session: Session): boolean {
  return session.dispatch === true && RUNNING_STATES.includes(session.run_state ?? "ready");
}

export function isTicketRunning(session: Session): boolean {
  return !session.dispatch && !session.waiting && !session.queued && !session.stopped && WORKING_PHASES.includes(session.phase);
}

export function isRunReady(session: Session): boolean {
  return session.dispatch === true && session.run_state === "ready";
}

export function isWaitingReport(session: Session): boolean {
  return session.audit === "report" && isRunReady(session);
}

export function isNeedingYou(session: Session): boolean {
  if (!session.dispatch) return session.waiting;
  return session.run_state === "needs_you" || session.run_state === "not_started";
}

export function getProjectName(projects: Project[] | null, projectId: number | null | undefined, folder: string): string {
  return projects?.find((project) => project.id === projectId)?.name ?? folder;
}

export function getRunProject(projects: Project[] | null, session: Session): string {
  return getProjectName(projects, session.project_id, session.repo.split("/").pop() ?? "");
}

function getRunTime(session: Session): string {
  return formatRunTime(Date.now() / 1000 - (session.started_at ?? session.created_at));
}

export function getFirstView(session: Session): "overview" | "terminal" {
  if (session.closed) return session.last_screen === null ? "overview" : "terminal";
  if (isRunReady(session) || session.run_state === "not_started") return "overview";
  return session.agent_name !== null || session.run_state === "starting" ? "terminal" : "overview";
}

export function getRunDoing(session: Session): string | null {
  if (session.held) return "Opens Claude, your words are not sent yet";
  if (session.run_state !== "starting") return getActivityLine(session);
  return session.by_itself ? "Started by itself" : "Opens Claude in the project folder";
}

export function getRunWhere(session: Session): string {
  const since = session.waiting_since == null ? null : formatRunTime(Date.now() / 1000 - session.waiting_since);
  const ram = session.ram_mb == null ? null : formatRam(session.ram_mb);
  const finishedAt = session.closed ? session.ended_at : session.run_state === "ready" ? (session.verdict?.at ?? null) : null;
  const words =
    session.closed || isRunReady(session)
      ? [finishedAt === null ? "Finished" : `Finished ${formatMoment(finishedAt)}`, session.asleep && !session.closed && "asleep, press Enter to wake it"]
      : isNeedingYou(session)
        ? [getRunLabel(session), since]
        : [getRunLabel(session), getRunTime(session), ram];
  return words.filter(Boolean).join(", ");
}

export function getResultText({ word, text }: Pick<OlderResult, "word" | "text">): string {
  return word === null ? text : `${word}: ${text}`;
}
