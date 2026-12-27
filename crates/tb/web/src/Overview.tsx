import { ReactNode } from "react";
import { getActivityLine } from "./Board";
import CopyText from "./CopyText";
import { getNeedText } from "./NeedsYou";
import PhaseBar, { getStepState } from "./PhaseBar";
import WhatHappened from "./WhatHappened";
import { MateUpdate, PHASE_LABELS, STEPS, Session, SessionWorker, formatEta } from "./api";
import { getPausedSince, getWatchingText, getWorkerPhaseText } from "./family";
import { Glyph } from "./icons";
import { getTicketLook } from "./runs";

interface BigLineProps {
  said: ReactNode;
  doing: string | null;
  state: string;
}

export function BigLine({ said, doing, state }: BigLineProps) {
  if (said) return <p className="popup-big">{said}</p>;
  return <p className={doing === null ? "popup-big" : "popup-big mono"}>{doing ?? state}</p>;
}

function getSaidText(session: Session): string | null {
  if (session.paused) return session.pause_note ? `Waiting for: ${session.pause_note}` : `Paused${getPausedSince(session)}`;
  return session.waiting ? getNeedText(session) : null;
}

function TicketRow({ worker, session, onOpenSession }: { worker: SessionWorker; session: Session | undefined; onOpenSession: (id: number) => void }) {
  const doing = session ? getActivityLine(session) : null;
  return (
    <button type="button" className="popup-ticket" data-testid={`ticket-${worker.id}`} data-ask={worker.waiting} onClick={() => onOpenSession(worker.id)}>
      <Glyph look={getTicketLook(worker)} lastStepAt={session?.activity?.at} />
      <span className="popup-ticket-title cut" title={worker.title}>
        {worker.title}
      </span>
      {worker.waiting ? (
        <span className="popup-turn cut">Needs You</span>
      ) : (
        <span className="muted cut" title={doing ?? undefined}>
          {doing}
        </span>
      )}
      <PhaseBar worker={worker} />
      <span className="subtle">{getWorkerPhaseText(worker)}</span>
      <span className="subtle num">{formatEta(session?.eta)}</span>
    </button>
  );
}

interface OverviewProps {
  session: Session;
  sessionsById: Map<number, Session>;
  updates: MateUpdate[];
  updatesVersion: number;
  onOpenSession: (id: number) => void;
}

export default function Overview({ session, sessionsById, updates, updatesVersion, onOpenSession }: OverviewProps) {
  const workers = session.workers ?? [];
  const watching = getWatchingText(session);

  return (
    <div className="popup-main">
      <div>
        {session.goal && <p className="popup-goal">{session.goal}</p>}
        <BigLine
          said={getSaidText(session)}
          doing={watching === null ? getActivityLine(session) : null}
          state={watching ?? getWorkerPhaseText(session)}
        />
        {session.paused && <CopyText label="Resume in terminal" text={`tb resume ${session.id}`} testId="copy-tb-resume" emptyText="" />}
      </div>
      {workers.length > 0 ? (
        <div role="group" aria-label="All Tickets">
          <h3>All Tickets</h3>
          {workers.map((worker) => (
            <TicketRow key={worker.id} worker={worker} session={sessionsById.get(worker.id)} onOpenSession={onOpenSession} />
          ))}
        </div>
      ) : (
        <ol className="popup-phases" aria-label="Phases">
          {STEPS.slice(1).map((step) => (
            <li
              key={step}
              data-step={getStepState(session.phase, step, session.waiting)}
              aria-current={step === session.phase ? "step" : undefined}
            >
              {PHASE_LABELS[step]}
            </li>
          ))}
        </ol>
      )}
      <WhatHappened session={session} updates={updates} updatesVersion={updatesVersion} />
    </div>
  );
}
