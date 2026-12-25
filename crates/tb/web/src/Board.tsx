import { useState } from "react";
import PhaseBar from "./PhaseBar";
import { Group, Job, PHASES, PHASE_LABELS, Session, SessionWorker, Status, formatEta, formatRam, formatRunTime } from "./api";
import { getFamilyFooter, getPausedSince, getWatchingText, getWorkerPhaseText } from "./family";

const BOARD_PHASES = PHASES.filter((phase) => phase !== "done");

interface BoardProps {
  sessions: Session[];
  groups: Group[];
  jobs: Job[];
  status?: Status | null;
  queuePositions: Map<number, number>;
  sessionsById: Map<number, Session>;
  onSelect: (session: Session) => void;
  onOpenSession: (id: number) => void;
  onResume: (id: number) => Promise<void>;
}

interface CardProps {
  session: Session;
  groupName: string;
  job: Job | undefined;
  queuePosition: number | undefined;
  queueReason: string | null;
  sessionsById: Map<number, Session>;
  onSelect: (session: Session) => void;
  onOpenSession: (id: number) => void;
  onResume: (id: number) => Promise<void>;
}

export function getStatusPill(session: Session, queuePosition: number | undefined): { label: string; hue: string } | null {
  if (session.paused) return { label: "Paused", hue: "hue-sky" };
  if (session.stopped) return { label: "Stopped", hue: "hue-gray" };
  if (session.queued) return { label: queuePosition ? `Queued #${queuePosition}` : "Queued", hue: "hue-butter" };
  if (session.waiting) return { label: "Waiting", hue: "hue-peach" };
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

function getRamText(session: Session): string | null {
  if (session.queued) return session.ram_estimate_mb == null ? null : `~${formatRam(session.ram_estimate_mb)}`;
  return session.ram_mb == null ? null : formatRam(session.ram_mb);
}

function getEtaText(session: Session): string | null {
  const eta = formatEta(session.eta);
  return eta === null ? null : `done ${eta}`;
}

const RESTING_PHASES = ["backlog", "final", "done"];

export function getWorkerSummary(workers: SessionWorker[]): string {
  const working = workers.filter((worker) => !RESTING_PHASES.includes(worker.phase)).length;
  const final = workers.filter((worker) => worker.phase === "final").length;
  const count = workers.length === 1 ? "1 worker" : `${workers.length} workers`;
  return `${count} · ${working} working · ${final} final`;
}

function CardLines({ session, groupName, job, queuePosition, queueReason }: Omit<CardProps, "sessionsById" | "onSelect" | "onOpenSession" | "onResume">) {
  const watchingText = getWatchingText(session);
  const statusPill = watchingText === null ? getStatusPill(session, queuePosition) : null;
  const ramText = getRamText(session);
  const etaText = getEtaText(session);
  const activityLine = watchingText ?? getActivityLine(session);
  return (
    <>
      <span className="cell-title">{session.title}</span>
      <span className="t-footnote subtle">
        <span className="num">#{session.id}</span> · <span>{groupName}</span>
      </span>
      {statusPill && (
        <span className={`pill card-pill ${statusPill.hue}`}>
          <span>{statusPill.label}</span>
        </span>
      )}
      {queueReason && <span className="t-footnote subtle">{queueReason}</span>}
      {activityLine && (
        <span className="t-footnote subtle activity-line" data-testid="activity-line">
          {activityLine}
        </span>
      )}
      {session.paused && session.pause_note && <span className="t-footnote pause-line">waiting for: {session.pause_note}</span>}
      {session.paused && <span className="t-footnote subtle">paused{getPausedSince(session)}</span>}
      {session.job_id !== null && (
        <span className="t-footnote" data-testid="job-line">
          {job ? `${job.title} ${job.parts_final}/${job.parts_total}` : `Job ${session.job_id}`}
        </span>
      )}
      {session.workers && session.workers.length > 0 && (
        <span className="t-footnote" data-testid="worker-line">
          {getWorkerSummary(session.workers)}
        </span>
      )}
      {(ramText || etaText) && (
        <span className="t-footnote subtle card-meta">
          {ramText && <span>{ramText}</span>}
          {etaText && <span>{etaText}</span>}
        </span>
      )}
      {session.error && <span className="err">{session.error}</span>}
    </>
  );
}

function ChildRow({ worker, session, onOpenSession }: { worker: SessionWorker; session: Session | undefined; onOpenSession: (id: number) => void }) {
  const etaText = formatEta(session?.eta);
  return (
    <button
      type="button"
      className="child-row"
      data-testid={`child-${worker.id}`}
      aria-haspopup="dialog"
      onClick={(event) => {
        event.stopPropagation();
        onOpenSession(worker.id);
      }}
    >
      <span className="cell-title">{worker.title}</span>
      {etaText && <span className="t-footnote subtle num">{etaText}</span>}
      <span className="child-state">
        <PhaseBar worker={worker} />
        <span className="t-footnote subtle">{getWorkerPhaseText(worker)}</span>
        {worker.waiting && (
          <span className="pill hue-peach">
            <span>Needs You</span>
          </span>
        )}
      </span>
    </button>
  );
}

function ResumeFoot({ sessionId, onResume }: { sessionId: number; onResume: (id: number) => Promise<void> }) {
  const [busy, setBusy] = useState(false);

  async function resumeSession() {
    setBusy(true);
    await onResume(sessionId);
    setBusy(false);
  }

  return (
    <div className="family-foot resume-foot" onClick={(event) => event.stopPropagation()}>
      <button type="button" className="btn btn-gray btn-sm" disabled={busy} onClick={resumeSession}>
        Resume
      </button>
    </div>
  );
}

function Card({ sessionsById, onSelect, onOpenSession, onResume, ...lines }: CardProps) {
  const { session } = lines;
  const workers = session.workers ?? [];
  if (workers.length === 0 && !session.paused) {
    return (
      <button
        type="button"
        className="card session-card"
        data-testid={`card-${session.id}`}
        data-waiting={String(session.waiting)}
        aria-haspopup="dialog"
        onClick={() => onSelect(session)}
      >
        <CardLines {...lines} />
      </button>
    );
  }
  return (
    <div
      className="card card-flush family-card"
      data-testid={`card-${session.id}`}
      data-waiting={String(session.waiting)}
      onClick={() => onSelect(session)}
    >
      <button type="button" className="session-card family-head" aria-haspopup="dialog">
        <CardLines {...lines} />
      </button>
      {workers.map((worker) => (
        <ChildRow key={worker.id} worker={worker} session={sessionsById.get(worker.id)} onOpenSession={onOpenSession} />
      ))}
      {workers.length > 0 && <p className="t-footnote subtle family-foot">{getFamilyFooter(workers, sessionsById)}</p>}
      {session.paused && <ResumeFoot sessionId={session.id} onResume={onResume} />}
    </div>
  );
}

export default function Board({ sessions, groups, jobs, status, queuePositions, sessionsById, onSelect, onOpenSession, onResume }: BoardProps) {
  const groupNames = new Map(groups.map((group) => [group.id, group.name]));
  const jobsById = new Map(jobs.map((job) => [job.id, job]));

  return (
    <div className="board" data-testid="board">
      {BOARD_PHASES.map((phase) => {
        const inPhase = sessions.filter((session) => session.phase === phase);
        return (
          <section key={phase} className="column" data-testid={`column-${phase}`}>
            <div className="column-head">
              <h2 className="t-headline">{PHASE_LABELS[phase]}</h2>
              <span className="t-footnote subtle num">{inPhase.length}</span>
            </div>
            {inPhase.length === 0 && <p className="t-footnote subtle">Nothing here</p>}
            {inPhase.map((session) => (
              <Card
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
            ))}
          </section>
        );
      })}
    </div>
  );
}
