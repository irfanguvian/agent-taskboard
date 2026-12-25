import { getActivityLine } from "./Board";
import { HerdrPane, OlderResult, Project, RunState, Session, formatRam, formatRunTime } from "./api";
import { formatMoment } from "./moments";

interface StatePill {
  label: string;
  hue: string;
}

const RUN_STATE_PILLS: Record<RunState, StatePill> = {
  starting: { label: "Starting", hue: "hue-sky" },
  not_started: { label: "Not Started", hue: "hue-peach" },
  working: { label: "Working", hue: "hue-mint" },
  needs_you: { label: "Needs You", hue: "hue-peach" },
  ready: { label: "Ready", hue: "hue-gray" },
  paused: { label: "Paused", hue: "hue-butter" },
  idle: { label: "Idle", hue: "hue-gray" },
};

const PANE_STATE_PILLS: Record<HerdrPane["state"], StatePill> = {
  blocked: { label: "Waiting", hue: "hue-peach" },
  working: { label: "Working", hue: "hue-mint" },
  idle: { label: "Idle", hue: "hue-gray" },
  unknown: { label: "Unknown", hue: "hue-gray" },
};

const RUNNING_STATES: RunState[] = ["starting", "working", "paused", "idle"];

export function getRunPill(session: Session): StatePill {
  return RUN_STATE_PILLS[session.run_state ?? "idle"];
}

export function getPanePill(pane: HerdrPane): StatePill {
  return PANE_STATE_PILLS[pane.state] ?? PANE_STATE_PILLS.unknown;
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
  const label = isPaneNeedingYou(pane) ? "Needs You" : isPaneReady(pane) ? "Finished" : getPanePill(pane).label;
  return `${label} · you opened it in herdr`;
}

export function isRunRunning(session: Session): boolean {
  return session.dispatch === true && RUNNING_STATES.includes(session.run_state ?? "ready");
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

export function getRunTime(session: Session): string {
  return formatRunTime(Date.now() / 1000 - (session.started_at ?? session.created_at));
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
      ? [finishedAt === null ? "Finished" : `Finished ${formatMoment(finishedAt)}`, session.asleep && !session.closed && "asleep, your next message wakes it"]
      : isNeedingYou(session)
        ? [getRunPill(session).label, since]
        : [getRunPill(session).label, getRunTime(session), ram];
  return words.filter(Boolean).join(" · ");
}

export function getResultText({ word, text }: Pick<OlderResult, "word" | "text">): string {
  return word === null ? text : `${word}: ${text}`;
}
