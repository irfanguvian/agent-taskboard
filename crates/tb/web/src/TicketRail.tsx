import PhaseBar from "./PhaseBar";
import { Session, SessionWorker, formatEta } from "./api";
import { getFamilyFooter, getWatchingText, getWorkerPhaseText } from "./family";
import { Glyph } from "./icons";
import { getTicketLook } from "./runs";

interface TicketPartProps {
  ticket: Session | SessionWorker;
  state: string;
  session: Session | undefined;
  isShown: boolean;
  label?: string;
  testId?: string;
  onOpen: () => void;
}

function TicketPart({ ticket, state, session, isShown, label, testId, onOpen }: TicketPartProps) {
  const etaText = formatEta(session?.eta);
  return (
    <button
      type="button"
      className="popup-part"
      title={ticket.title}
      data-testid={testId}
      aria-current={isShown ? "true" : undefined}
      aria-label={label}
      onClick={onOpen}
    >
      <Glyph look={getTicketLook(ticket)} lastStepAt={session?.activity?.at} />
      <span className="popup-part-text">
        <b>{ticket.title}</b>
        <small>
          {ticket.waiting && <span className="popup-turn">Needs You, </span>}
          {state}
          {etaText && `, ${etaText}`}
        </small>
      </span>
      <PhaseBar worker={ticket} />
    </button>
  );
}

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
    <nav className="popup-parts" aria-label="Tickets">
      <h3>Ticket</h3>
      <TicketPart
        ticket={lead}
        state={getWatchingText(lead) ?? "Orchestrator"}
        session={lead}
        isShown={isLeadShown}
        label={isLeadShown ? undefined : `Back to ${lead.title}`}
        onOpen={() => onOpenSession(lead.id)}
      />
      {workers.length > 0 && <h3>Tickets, {getFamilyFooter(workers, sessionsById)}</h3>}
      {workers.map((worker) => (
        <TicketPart
          key={worker.id}
          ticket={worker}
          state={getWorkerPhaseText(worker)}
          session={sessionsById.get(worker.id)}
          isShown={worker.id === shownId}
          testId={`worker-${worker.id}`}
          onOpen={() => onOpenSession(worker.id)}
        />
      ))}
      {upNext.length > 0 && (
        <section className="popup-next" aria-label="Up Next">
          <h3>Up Next</h3>
          <ul>
            {upNext.map((item, index) => (
              <li key={`${index}-${item.title}`}>
                <span>{item.title}</span>
                {item.why && <small>{item.why}</small>}
              </li>
            ))}
          </ul>
        </section>
      )}
      {workers.length > 0 && (
        <div className="popup-parts-foot">
          <button type="button" className="btn btn-quiet" disabled={busy} onClick={onStopWorkers}>
            Stop workers
          </button>
          {canResume && (
            <button type="button" className="btn btn-quiet" disabled={busy} onClick={onResumeWorkers}>
              Resume workers
            </button>
          )}
        </div>
      )}
    </nav>
  );
}
