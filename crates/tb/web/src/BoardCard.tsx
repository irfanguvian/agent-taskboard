import { MouseEvent, useState } from "react";
import { getActivityLine, getStatusPill, getWorkerSummary } from "./Board";
import { getNeedText } from "./NeedsYou";
import PhaseBar from "./PhaseBar";
import { HerdrPane, Job, Session, SessionVerdict, SessionWorker, formatEta, formatRam } from "./api";
import { getFamilyFooter, getPausedSince, getWatchingText, getWorkerPhaseText } from "./family";
import { Glyph, LOOK_LABELS, Look } from "./icons";
import {
  getPaneLabel,
  getPaneLook,
  getPaneTitle,
  getRunDoing,
  getRunLabel,
  getRunLook,
  getTicketLook,
  isNeedingYou,
  isPaneNeedingYou,
  isPaneReady,
  isRunReady,
} from "./runs";

const ASKS_YOU = "Asks you a question";

function getResultLine(verdict: SessionVerdict | null | undefined): string {
  return verdict?.word ? `${verdict.word}, verdict is ready` : "Finished, ready to read";
}

function CardTitle({ title }: { title: string }) {
  return (
    <span className="board-card-title" title={title}>
      {title}
    </span>
  );
}

interface AgentCardProps {
  id: number | string;
  title: string;
  place: string;
  ram: string | null;
  look: Look;
  lastStepAt?: number | null;
  text: string;
  isLive?: boolean;
  time?: string | null;
  isTurn: boolean;
  onOpen: () => void;
}

function AgentCard({ id, title, place, ram, look, lastStepAt, text, isLive = false, time, isTurn, onOpen }: AgentCardProps) {
  return (
    <button
      type="button"
      className="board-card board-card-head"
      data-testid={`card-${id}`}
      data-waiting={String(isTurn)}
      aria-haspopup="dialog"
      onClick={onOpen}
    >
      <CardTitle title={title} />
      <span className="board-line">
        <span className="cut" title={place}>
          {place}
        </span>
        {ram && <span className="board-end">{ram}</span>}
      </span>
      <span className="board-line">
        <Glyph look={look} lastStepAt={lastStepAt} />
        <span className={`cut${isLive ? " mono" : ""}${look === "needs" ? " board-turn" : ""}`} title={text}>
          {text}
        </span>
        {time && <span className="board-end">{time}</span>}
      </span>
    </button>
  );
}

export function RunCard({ run, projectName, onOpen }: { run: Session; projectName: string; onOpen: () => void }) {
  const ram = run.ram_mb == null ? null : formatRam(run.ram_mb);
  const isAtWork = run.run_state === "working" || run.run_state === "starting";
  const doing = isAtWork ? getRunDoing(run) : null;
  const text = run.run_state === "needs_you" ? ASKS_YOU : isRunReady(run) ? getResultLine(run.verdict) : (doing ?? getRunLabel(run));
  return (
    <AgentCard
      id={run.id}
      title={run.title}
      place={run.by_itself ? `${projectName}, by itself` : projectName}
      ram={run.asleep ? "asleep" : ram}
      look={getRunLook(run)}
      lastStepAt={run.activity?.at}
      text={text}
      isLive={run.run_state === "working" && doing !== null}
      time={formatEta(run.eta)}
      isTurn={isNeedingYou(run)}
      onOpen={onOpen}
    />
  );
}

export function PaneCard({ pane, projectName, onOpen }: { pane: HerdrPane; projectName: string; onOpen: () => void }) {
  const look = getPaneLook(pane);
  return (
    <AgentCard
      id={pane.pane}
      title={getPaneTitle(pane)}
      place={`${projectName}, in herdr`}
      ram={pane.ram_mb == null ? null : formatRam(pane.ram_mb)}
      look={look}
      text={isPaneNeedingYou(pane) ? ASKS_YOU : isPaneReady(pane) ? getResultLine(pane.verdict) : getPaneLabel(pane)}
      isTurn={look === "needs"}
      onOpen={onOpen}
    />
  );
}

interface TicketLinesProps {
  session: Session;
  groupName: string;
  job: Job | undefined;
  queuePosition: number | undefined;
  queueReason: string | null;
}

function getTicketRam(session: Session): string | null {
  if (session.queued) return session.ram_estimate_mb == null ? null : `~${formatRam(session.ram_estimate_mb)}`;
  return session.ram_mb == null ? null : formatRam(session.ram_mb);
}

function getTicketText(session: Session, look: Look, queuePosition: number | undefined): string {
  if (look === "needs") return getNeedText(session);
  if (look === "ready" && session.state !== "working") return getResultLine(null);
  return getStatusPill(session, queuePosition)?.label ?? LOOK_LABELS[look];
}

function TicketLines({ session, groupName, job, queuePosition, queueReason }: TicketLinesProps) {
  const watchingText = getWatchingText(session);
  const look = getTicketLook(session);
  const stateText = watchingText ?? getTicketText(session, look, queuePosition);
  const activityLine = watchingText === null && look !== "needs" ? getActivityLine(session) : null;
  const ram = getTicketRam(session);
  const finishTime = formatEta(session.eta);
  return (
    <>
      <CardTitle title={session.title} />
      <span className="board-line">
        <span className="num">#{session.id}</span>
        <span className="cut" title={groupName}>
          {groupName}
        </span>
        {ram && <span className="board-end">{ram}</span>}
      </span>
      <span className="board-line board-line-wrap">
        <Glyph look={look} lastStepAt={session.activity?.at} />
        <span className={look === "needs" ? "cut board-turn" : "cut"} data-testid={watchingText === null ? undefined : "activity-line"}>
          {stateText}
        </span>
        {finishTime && <span className="board-end">done {finishTime}</span>}
      </span>
      {queueReason && <span className="board-note">{queueReason}</span>}
      {activityLine && (
        <span className={`board-note cut${session.waiting ? "" : " mono"}`} title={activityLine} data-testid="activity-line">
          {activityLine}
        </span>
      )}
      {session.paused && session.pause_note && <span className="board-note">waiting for: {session.pause_note}</span>}
      {session.paused && <span className="board-note">paused{getPausedSince(session)}</span>}
      {session.job_id !== null && (
        <span className="board-note" data-testid="job-line">
          {job ? `${job.title} ${job.parts_final}/${job.parts_total}` : `Job ${session.job_id}`}
        </span>
      )}
      {session.workers && session.workers.length > 0 && (
        <span className="board-note" data-testid="worker-line">
          {getWorkerSummary(session.workers)}
        </span>
      )}
      {session.error && <span className="board-note err">{session.error}</span>}
    </>
  );
}

interface PartRowProps {
  worker: SessionWorker;
  session: Session | undefined;
  onOpenSession: (id: number) => void;
}

function PartRow({ worker, session, onOpenSession }: PartRowProps) {
  const finishTime = formatEta(session?.eta);

  function openPart(event: MouseEvent) {
    event.stopPropagation();
    onOpenSession(worker.id);
  }

  return (
    <button type="button" className="board-part" data-testid={`child-${worker.id}`} aria-haspopup="dialog" onClick={openPart}>
      <Glyph look={getTicketLook(worker)} lastStepAt={session?.activity?.at} />
      <span className="cut" title={worker.title}>
        {worker.title}
      </span>
      {finishTime && <span className="num">{finishTime}</span>}
      <span className="board-part-phase">
        <PhaseBar worker={worker} />
        <span>{getWorkerPhaseText(worker)}</span>
        {worker.waiting && <span className="board-turn">Needs You</span>}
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
    <div className="board-card-foot" onClick={(event) => event.stopPropagation()}>
      <button type="button" className="btn" disabled={busy} onClick={resumeSession}>
        Resume
      </button>
    </div>
  );
}

interface TicketCardProps extends TicketLinesProps {
  sessionsById: Map<number, Session>;
  onSelect: (session: Session) => void;
  onOpenSession: (id: number) => void;
  onResume: (id: number) => Promise<void>;
}

export function TicketCard({ sessionsById, onSelect, onOpenSession, onResume, ...lines }: TicketCardProps) {
  const { session } = lines;
  const workers = session.workers ?? [];
  const card = {
    "data-testid": `card-${session.id}`,
    "data-waiting": String(session.waiting),
    onClick: () => onSelect(session),
  };
  if (workers.length === 0 && !session.paused) {
    return (
      <button type="button" className="board-card board-card-head" aria-haspopup="dialog" {...card}>
        <TicketLines {...lines} />
      </button>
    );
  }
  return (
    <div className="board-card" {...card}>
      <button type="button" className="board-card-head" aria-haspopup="dialog">
        <TicketLines {...lines} />
      </button>
      {workers.length > 0 && (
        <div className="board-parts">
          {workers.map((worker) => (
            <PartRow key={worker.id} worker={worker} session={sessionsById.get(worker.id)} onOpenSession={onOpenSession} />
          ))}
          <p className="board-note">{getFamilyFooter(workers, sessionsById)}</p>
        </div>
      )}
      {session.paused && <ResumeFoot sessionId={session.id} onResume={onResume} />}
    </div>
  );
}
