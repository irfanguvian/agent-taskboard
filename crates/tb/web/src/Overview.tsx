import { getActivityLine } from "./Board";
import PhaseBar, { getStepState } from "./PhaseBar";
import WhatHappened from "./WhatHappened";
import { MateUpdate, PHASE_LABELS, Phase, Session, SessionWorker, formatEta } from "./api";
import { getWorkerPhaseText } from "./family";
import { Icon } from "./icons";

const STEPS: Phase[] = ["planning", "working", "reviewing", "final"];

function TicketRow({ worker, session, onOpenSession }: { worker: SessionWorker; session: Session | undefined; onOpenSession: (id: number) => void }) {
  const doing = session ? getActivityLine(session) : null;
  return (
    <button type="button" className="ticket-row" data-testid={`ticket-${worker.id}`} onClick={() => onOpenSession(worker.id)}>
      <span className="cell-title">{worker.title}</span>
      <span className="child-state">
        <PhaseBar worker={worker} />
        <span className="t-footnote subtle">{getWorkerPhaseText(worker)}</span>
      </span>
      <span className="ticket-doing t-footnote subtle">
        {worker.waiting ? (
          <span className="pill hue-peach">
            <span>Needs You</span>
          </span>
        ) : (
          doing
        )}
      </span>
      <span className="t-footnote subtle num">{formatEta(session?.eta)}</span>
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
  const doing = getActivityLine(session);

  return (
    <>
      {workers.length > 0 ? (
        <div className="card card-flush rows" role="group" aria-label="All Tickets">
          {workers.map((worker) => (
            <TicketRow key={worker.id} worker={worker} session={sessionsById.get(worker.id)} onOpenSession={onOpenSession} />
          ))}
        </div>
      ) : (
        <ol className="phase-steps" aria-label="Phases">
          {STEPS.map((step) => (
            <li
              key={step}
              className="t-footnote"
              data-step={getStepState(session.phase, step, session.waiting)}
              aria-current={step === session.phase ? "step" : undefined}
            >
              {PHASE_LABELS[step]}
            </li>
          ))}
        </ol>
      )}
      <dl className="facts">
        {workers.length === 0 && (
          <>
            <dt>Doing Now</dt>
            <dd>{doing ?? <span className="subtle">{session.paused ? "Paused" : PHASE_LABELS[session.phase]}</span>}</dd>
            <dt>Finish</dt>
            <dd>{formatEta(session.eta) ?? <span className="subtle">not known yet</span>}</dd>
          </>
        )}
        {session.goal && (
          <>
            <dt>Goal</dt>
            <dd>{session.goal}</dd>
          </>
        )}
        <dt>Pages</dt>
        <dd>
          {session.pages.length === 0 ? (
            <span className="subtle">no pages yet</span>
          ) : (
            <ul className="page-links">
              {session.pages.map((page) => (
                <li key={page.id}>
                  <a href={`/api/pages/${page.id}`} target="_blank" rel="noopener noreferrer">
                    {page.path}
                    <Icon name="external" />
                  </a>
                  <span className={`pill ${page.state === "live" ? "hue-mint" : "hue-gray"}`}>{page.state}</span>
                </li>
              ))}
            </ul>
          )}
        </dd>
      </dl>
      <WhatHappened session={session} updates={updates} updatesVersion={updatesVersion} />
    </>
  );
}
