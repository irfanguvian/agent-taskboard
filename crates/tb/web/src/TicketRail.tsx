import PhaseBar from "./PhaseBar";
import { Session, formatEta } from "./api";
import { getWatchingText, getWorkerPhaseText } from "./family";

interface TicketRailProps {
  lead: Session;
  shownId: number;
  sessionsById: Map<number, Session>;
  busy: boolean;
  isStopClicked: boolean;
  onOpenSession: (id: number) => void;
  onStopWorkers: () => void;
  onResumeWorkers: () => void;
}

export default function TicketRail({
  lead,
  shownId,
  sessionsById,
  busy,
  isStopClicked,
  onOpenSession,
  onStopWorkers,
  onResumeWorkers,
}: TicketRailProps) {
  const workers = lead.workers ?? [];
  const upNext = lead.up_next ?? [];
  const isLeadShown = lead.id === shownId;
  const canResume = isStopClicked || workers.some((worker) => worker.stopped && !worker.paused);

  return (
    <nav className="rail" aria-label="Tickets">
      <button
        type="button"
        className="rail-row"
        aria-current={isLeadShown ? "true" : undefined}
        aria-label={isLeadShown ? undefined : `Back to ${lead.title}`}
        onClick={() => onOpenSession(lead.id)}
      >
        <span className="cell-title">{lead.title}</span>
        <span className="t-footnote subtle">{getWatchingText(lead) ?? "Orchestrator"}</span>
      </button>
      {workers.length > 0 && <p className="t-footnote subtle rail-label">Tickets</p>}
      {workers.map((worker) => {
        const etaText = formatEta(sessionsById.get(worker.id)?.eta);
        return (
          <button
            key={worker.id}
            type="button"
            className="rail-row"
            data-testid={`worker-${worker.id}`}
            aria-current={worker.id === shownId ? "true" : undefined}
            onClick={() => onOpenSession(worker.id)}
          >
            <span className="cell-title">{worker.title}</span>
            <span className="child-state">
              <PhaseBar worker={worker} />
              <span className="t-footnote subtle">{getWorkerPhaseText(worker)}</span>
              {etaText && <span className="t-footnote subtle num">{etaText}</span>}
              {worker.waiting && (
                <span className="pill hue-peach">
                  <span>Needs You</span>
                </span>
              )}
            </span>
          </button>
        );
      })}
      {upNext.length > 0 && (
        <section aria-label="Up Next">
          <p className="t-footnote subtle rail-label">Up Next</p>
          <ul className="rail-next">
            {upNext.map((item, index) => (
              <li key={`${index}-${item.title}`}>
                <span>{item.title}</span>
                {item.why && <span className="t-footnote subtle">{item.why}</span>}
              </li>
            ))}
          </ul>
        </section>
      )}
      {workers.length > 0 && (
        <div className="rail-foot">
          <button type="button" className="btn btn-gray btn-sm" disabled={busy} onClick={onStopWorkers}>
            Stop workers
          </button>
          {canResume && (
            <button type="button" className="btn btn-gray btn-sm" disabled={busy} onClick={onResumeWorkers}>
              Resume workers
            </button>
          )}
        </div>
      )}
    </nav>
  );
}
