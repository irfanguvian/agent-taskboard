import { ReactNode } from "react";
import { PaneCard, RunCard, TicketCard } from "./BoardCard";
import { Group, HerdrPane, Job, PHASE_LABELS, Phase, Project, STEPS, Session, SessionWorker, Status, formatRunTime } from "./api";
import { getColumn, getPaneLook, getProjectName, getRunProject, isNeedingYou } from "./runs";

interface BoardProps {
  sessions: Session[];
  runs?: Session[];
  panes?: HerdrPane[];
  projects?: Project[] | null;
  groups: Group[];
  jobs: Job[];
  status?: Status | null;
  queuePositions: Map<number, number>;
  sessionsById: Map<number, Session>;
  onSelect: (session: Session) => void;
  onOpenRun?: (session: Session) => void;
  onOpenPane?: (pane: HerdrPane) => void;
  onOpenSession: (id: number) => void;
  onResume: (id: number) => Promise<void>;
}

export function getStatusPill(session: Session, queuePosition: number | undefined): { label: string; hue: string } | null {
  if (session.paused) return { label: "Paused", hue: "hue-sky" };
  if (session.stopped) return { label: "Stopped", hue: "hue-gray" };
  if (session.queued) return { label: queuePosition ? `Queued #${queuePosition}` : "Queued", hue: "hue-butter" };
  if (session.state === null) return null;
  if (session.state === "working") return { label: "Working", hue: "hue-mint" };
  return { label: "Idle", hue: "hue-gray" };
}

export const WAITING_ON: Record<string, string> = {
  page: "plan page",
  ask: "question",
  notify: "your reply",
  herdr: "your input in the pane",
};

export function getActivityLine(session: Session, nowSeconds: number = Date.now() / 1000): string | null {
  if (session.stopped || session.queued) return null;
  if (session.waiting) return `waiting on you: ${WAITING_ON[session.waiting_source ?? ""] ?? "your reply"}`;
  const shells = session.background ?? [];
  if (shells.length > 0) {
    const more = shells.length > 1 ? ` +${shells.length - 1}` : "";
    return `background: ${shells[0].label} · ${formatRunTime(nowSeconds - shells[0].since)}${more}`;
  }
  return session.activity?.text ?? null;
}

export function getQueueReason(session: Session, status: Status | null | undefined): string | null {
  if (!session.queued || session.stopped || session.error || status?.queue_needs_percent === undefined) return null;
  const free = status.ram_free_percent;
  const isByHand = session.resumed_by_hand || session.made_by_hand;
  const needs = isByHand ? status.min_free_percent : status.queue_needs_percent;
  if (free < needs) return `waits for RAM: needs ${needs}%, free ${free}%`;
  return free < status.queue_needs_percent ? "starts soon, one per minute" : null;
}

const RESTING_PHASES = ["backlog", "final", "done"];

export function getWorkerSummary(workers: SessionWorker[]): string {
  const working = workers.filter((worker) => !RESTING_PHASES.includes(worker.phase)).length;
  const final = workers.filter((worker) => worker.phase === "final").length;
  const count = workers.length === 1 ? "1 worker" : `${workers.length} workers`;
  return `${count} · ${working} working · ${final} final`;
}

interface BoardEntry {
  column: Phase | null;
  isTurn: boolean;
  card: ReactNode;
}

export default function Board({
  sessions,
  runs = [],
  panes = [],
  projects = null,
  groups,
  jobs,
  status,
  queuePositions,
  sessionsById,
  onSelect,
  onOpenRun,
  onOpenPane,
  onOpenSession,
  onResume,
}: BoardProps) {
  const groupNames = new Map(groups.map((group) => [group.id, group.name]));
  const jobsById = new Map(jobs.map((job) => [job.id, job]));
  const entries: BoardEntry[] = [
    ...sessions.map((session) => ({
      column: getColumn(session),
      isTurn: session.waiting,
      card: (
        <TicketCard
          key={session.id}
          session={session}
          groupName={groupNames.get(session.group_id) ?? ""}
          job={session.job_id === null ? undefined : jobsById.get(session.job_id)}
          queuePosition={queuePositions.get(session.id)}
          queueReason={getQueueReason(session, status)}
          sessionsById={sessionsById}
          onSelect={onSelect}
          onOpenSession={onOpenSession}
          onResume={onResume}
        />
      ),
    })),
    ...runs.map((run) => ({
      column: getColumn(run),
      isTurn: isNeedingYou(run),
      card: <RunCard key={run.id} run={run} projectName={getRunProject(projects, run)} onOpen={() => onOpenRun?.(run)} />,
    })),
    ...panes.map((pane) => ({
      column: getColumn(pane),
      isTurn: getPaneLook(pane) === "needs",
      card: (
        <PaneCard
          key={pane.pane}
          pane={pane}
          projectName={getProjectName(projects, pane.project_id, pane.cwd.split("/").pop() ?? "")}
          onOpen={() => onOpenPane?.(pane)}
        />
      ),
    })),
  ];

  return (
    <div className="board" data-testid="board">
      {STEPS.map((step) => {
        const inColumn = entries.filter((entry) => entry.column === step);
        return (
          <section key={step} className="board-column" data-testid={`column-${step}`}>
            <h2 className="board-column-name">
              {PHASE_LABELS[step]} <span className="num">{inColumn.length}</span>
            </h2>
            {inColumn.length === 0 && <p className="board-empty">Empty</p>}
            {inColumn.filter((entry) => entry.isTurn).map((entry) => entry.card)}
            {inColumn.filter((entry) => !entry.isTurn).map((entry) => entry.card)}
          </section>
        );
      })}
    </div>
  );
}
