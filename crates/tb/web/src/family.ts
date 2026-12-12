import { PHASE_LABELS, Session, SessionPage, SessionWorker, formatClock, formatEta } from "./api";

export interface NeedAction {
  label: "Open Plan" | "Open Verdict";
  href: string;
}

function isFinished(worker: SessionWorker): boolean {
  return worker.phase === "final" || worker.phase === "done";
}

export function getWorkerPhaseText(worker: SessionWorker): string {
  if (worker.paused) return "Paused";
  return worker.stopped ? "Stopped" : PHASE_LABELS[worker.phase];
}

export function getPausedSince(session: Session): string {
  const clock = session.paused_at == null ? "" : ` ${formatClock(session.paused_at)}`;
  const phase = session.paused_phase == null ? "" : ` · was ${PHASE_LABELS[session.paused_phase]}`;
  return clock + phase;
}

export function getWatchingText(session: Session): string | null {
  if (session.waiting || session.stopped || session.waiting_source !== "notify") return null;
  const busyCount = (session.workers ?? []).filter((worker) => !isFinished(worker) && !worker.stopped).length;
  if (busyCount === 0) return null;
  return `Watching ${busyCount} ${busyCount === 1 ? "ticket" : "tickets"}`;
}

export function getFamilyFooter(workers: SessionWorker[], sessionsById: Map<number, Session>): string {
  const unfinished = workers.filter((worker) => !isFinished(worker));
  const summary = `${workers.length - unfinished.length} of ${workers.length} finished`;
  const etas = unfinished.map((worker) => sessionsById.get(worker.id)?.eta ?? null);
  if (etas.length === 0 || etas.includes(null)) return summary;
  const known = etas.filter((eta) => eta !== null);
  const allDone = formatEta({ at: Math.max(...known.map((eta) => eta.at)), guess: known.some((eta) => eta.guess) });
  return allDone === null ? summary : `${summary} · all done ${allDone}`;
}

function getNewestPage(pages: SessionPage[]): SessionPage | null {
  return [...pages].sort((first, second) => second.touched_at - first.touched_at || second.id - first.id)[0] ?? null;
}

export function getNeedAction(session: Session): NeedAction | null {
  const pages = session.pages ?? [];
  const isVerdictTurn = session.waiting_source === "notify" && session.phase === "final";
  if (session.waiting_source !== "page" && !isVerdictTurn) return null;
  const page = getNewestPage(isVerdictTurn ? pages.filter((entry) => entry.verdict) : pages);
  if (page === null) return null;
  return { label: page.verdict ? "Open Verdict" : "Open Plan", href: `/api/pages/${page.id}/open` };
}
