import { FormEvent, ReactNode, useEffect, useState } from "react";
import AgentFiles from "./AgentFiles";
import AgentPages from "./AgentPages";
import CopyText from "./CopyText";
import { NeedButton, getNeedText } from "./NeedsYou";
import Overview from "./Overview";
import SessionTerminal from "./SessionTerminal";
import Sheet from "./Sheet";
import TicketRail from "./TicketRail";
import { MateUpdate, Session, formatClock, formatEta, formatRam, formatRunTime, formatTime, getJson, sendRequest } from "./api";
import { getPausedSince, getWatchingText, getWorkerPhaseText } from "./family";
import { Glyph, Icon } from "./icons";
import { getFirstView, getTicketLook } from "./runs";
import useKeys from "./useKeys";

interface DetailProps {
  session: Session;
  sessionsById: Map<number, Session>;
  groupName: string;
  mateUpdates: MateUpdate[];
  updatesVersion: number;
  filesVersion: number;
  onOpenSession: (id: number) => void;
  onChanged: () => void;
  onClose: () => void;
}

type View = "overview" | "terminal" | "details";

const VIEWS: { id: View; label: string }[] = [
  { id: "overview", label: "Overview" },
  { id: "terminal", label: "Terminal" },
  { id: "details", label: "Details" },
];

const QUEUE_MOVES = [
  { to: "top", label: "Move to top" },
  { to: "up", label: "Move up" },
  { to: "down", label: "Move down" },
];

function getClaudeSessionIds(session: Session): string[] {
  const { claude_session_id, claude_session_ids } = session;
  return [...new Set(claude_session_id ? [...claude_session_ids, claude_session_id] : claude_session_ids)];
}

function getStateText(session: Session): string {
  if (session.paused) return `Paused${getPausedSince(session)}`;
  if (session.waiting) return getNeedText(session);
  return getWatchingText(session) ?? getWorkerPhaseText(session);
}

interface Fact {
  name: string;
  value: ReactNode;
}

function Facts({ facts }: { facts: Fact[] }) {
  return (
    <dl className="popup-facts">
      {facts.map(({ name, value }) => (
        <div key={name}>
          <dt>{name}</dt>
          <dd>{value}</dd>
        </div>
      ))}
    </dl>
  );
}

function getSessionFacts(session: Session): Fact[] {
  const facts: Fact[] = [
    { name: "Agent", value: session.agent_name && <code>{session.agent_name}</code> },
    { name: "RAM", value: session.ram_mb == null ? null : formatRam(session.ram_mb) },
    { name: "Started", value: session.started_at == null ? null : formatClock(session.started_at) },
    { name: "Ready", value: formatEta(session.eta) },
  ];
  return facts.filter((fact) => fact.value);
}

function DetailFacts({ session }: { session: Session }) {
  const claudeSessionIds = getClaudeSessionIds(session);
  const shells = session.background ?? [];
  return (
    <Facts
      facts={[
        ...getSessionFacts(session),
        {
          name: "Last step",
          value: (
            <span data-testid="detail-activity">
              {session.activity ? (
                <>
                  {session.activity.text}
                  {session.activity.at !== null && <span className="subtle">, {formatTime(session.activity.at)}</span>}
                </>
              ) : (
                <span className="subtle">none yet</span>
              )}
            </span>
          ),
        },
        {
          name: "Shells running",
          value: (
            <span data-testid="detail-background">
              {shells.length === 0 ? (
                <span className="subtle">none</span>
              ) : (
                shells.map((shell, index) => (
                  <span key={`${index}-${shell.label}`} className="popup-line">
                    <code>{shell.label}</code>
                    <span className="subtle">, {formatRunTime(Date.now() / 1000 - shell.since)}</span>
                  </span>
                ))
              )}
            </span>
          ),
        },
        {
          name: "Claude session",
          value:
            claudeSessionIds.length === 0 ? (
              <span className="subtle">none yet</span>
            ) : (
              claudeSessionIds.map((id) => (
                <code key={id} className="popup-line">
                  {id}
                </code>
              ))
            ),
        },
        { name: "Branch", value: session.branch ? <code>{session.branch}</code> : <span className="subtle">none yet</span> },
        { name: "Scope", value: session.scope ?? <span className="subtle">not set</span> },
      ]}
    />
  );
}

export default function Detail({ session, sessionsById, groupName, mateUpdates, updatesVersion, filesVersion, onOpenSession, onChanged, onClose }: DetailProps) {
  const [chosenView, setChosenView] = useState<View | null>(null);
  const [first, setFirst] = useState({ sessionId: session.id, view: getFirstView(session) });
  if (first.sessionId !== session.id) setFirst({ sessionId: session.id, view: getFirstView(session) });
  const [stoppedLeadId, setStoppedLeadId] = useState<number | null>(null);
  const [pauseDraft, setPauseDraft] = useState<{ sessionId: number; note: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<{ sessionId: number; text: string } | null>(null);
  const isDone = session.phase === "done";
  const canStop = !session.stopped && !session.closed && !isDone;
  const parent = session.parent ?? null;
  const lead = parent === null ? session : (sessionsById.get(parent.id) ?? null);
  const hasRail = lead !== null && ((lead.workers ?? []).length > 0 || (lead.up_next ?? []).length > 0);
  const view = chosenView ?? first.view;
  const look = getTicketLook(session);
  const where = [groupName, getStateText(session)].filter(Boolean).join(", ");
  const canStartMate = session.first_mate && (session.agent_name === null || session.closed) && !session.queued && !session.stopped;
  const shownPause = canStop && pauseDraft?.sessionId === session.id ? pauseDraft : null;
  const isPauseShown = shownPause !== null;
  const shownFailure = failure?.sessionId === session.id ? failure.text : null;
  const [orchestratorUpdates, setOrchestratorUpdates] = useState<MateUpdate[]>([]);
  const updates = session.first_mate ? mateUpdates : orchestratorUpdates;

  useEffect(() => {
    if (!session.orchestrator) {
      setOrchestratorUpdates([]);
      return;
    }
    let isCurrent = true;
    getJson<MateUpdate[]>(`/api/sessions/${session.id}/updates`)
      .then((next) => isCurrent && setOrchestratorUpdates(next))
      .catch(() => isCurrent && setOrchestratorUpdates([]));
    return () => {
      isCurrent = false;
    };
  }, [session.id, session.orchestrator, updatesVersion]);

  useEffect(() => {
    if (!canStop) setPauseDraft((current) => (current?.sessionId === session.id ? null : current));
  }, [session.id, canStop]);

  useKeys({ t: () => setChosenView(view === "terminal" ? "overview" : "terminal") });

  async function runRequest(url: string, body?: unknown): Promise<boolean> {
    setBusy(true);
    const error = await sendRequest(url, "POST", body);
    setBusy(false);
    setFailure(error === null ? null : { sessionId: session.id, text: error });
    if (error === null) onChanged();
    return error === null;
  }

  function runAction(path: string, body?: unknown): Promise<boolean> {
    return runRequest(`/api/sessions/${session.id}/${path}`, body);
  }

  function stopWorkers(leadId: number) {
    setStoppedLeadId(leadId);
    runRequest(`/api/sessions/${leadId}/stop-workers`);
  }

  function resumeWorkers(leadId: number) {
    setStoppedLeadId(null);
    runRequest(`/api/sessions/${leadId}/resume-workers`);
  }

  async function pauseTicket(event: FormEvent) {
    event.preventDefault();
    if (shownPause === null) return;
    const { sessionId, note } = shownPause;
    const isPaused = await runAction("pause", { note });
    if (isPaused) setPauseDraft((current) => (current?.sessionId === sessionId ? null : current));
  }

  return (
    <Sheet
      label={`Session ${session.title}`}
      testId="detail"
      isBottom
      parts={hasRail ? (view === "terminal" ? "row" : "side") : undefined}
      onClose={onClose}
    >
      <header className="popup-head">
        <Glyph look={look} lastStepAt={session.activity?.at} />
        <h2 className="popup-title t-title cut" title={session.title}>
          {session.title}
        </h2>
        <span className="popup-where cut" data-look={look} title={where}>
          {where}
        </span>
        {parent && !hasRail && (
          <button type="button" className="link-btn popup-back cut" title={parent.title} onClick={() => onOpenSession(parent.id)}>
            Back to {parent.title}
          </button>
        )}
        {session.waiting && (
          <NeedButton
            session={session}
            fallbackLabel="Open Terminal"
            onFallback={view === "terminal" ? undefined : () => setChosenView("terminal")}
          />
        )}
        <span className="grow" />
        <div className="tabs" role="tablist" aria-label="Session view">
          {VIEWS.map((entry) => (
            <button
              key={entry.id}
              type="button"
              role="tab"
              id={`view-tab-${entry.id}`}
              aria-controls={`view-${entry.id}`}
              aria-selected={view === entry.id}
              onClick={() => setChosenView(entry.id)}
            >
              {entry.label}
            </button>
          ))}
        </div>
        <AgentFiles key={session.id} query={`session=${session.id}`} filesVersion={filesVersion} />
        {session.queued && session.error && (
          <button type="button" className="btn" disabled={busy} onClick={() => runAction("retry")}>
            Retry
          </button>
        )}
        {session.queued &&
          !session.stopped &&
          QUEUE_MOVES.map((move) => (
            <button key={move.to} type="button" className="btn" disabled={busy} onClick={() => runAction("priority", { to: move.to })}>
              {move.label}
            </button>
          ))}
        {canStop && (
          <button
            type="button"
            className="btn"
            disabled={busy}
            aria-expanded={isPauseShown}
            onClick={() => setPauseDraft(isPauseShown ? null : { sessionId: session.id, note: "" })}
          >
            Pause
          </button>
        )}
        {session.stopped && (
          <button type="button" className="btn" disabled={busy} onClick={() => runAction("resume")}>
            Resume
          </button>
        )}
        {isDone && !session.first_mate && (
          <button type="button" className="btn" disabled={busy} onClick={() => runAction("reopen")}>
            Resume
          </button>
        )}
        {canStartMate && (
          <button type="button" className="btn" disabled={busy} onClick={() => runRequest("/api/firstmate")}>
            Resume
          </button>
        )}
        {!isDone && (
          <button type="button" className="btn" disabled={busy} onClick={() => runAction("done")}>
            Done
          </button>
        )}
        <button type="button" className="icon-btn" aria-label="Close" title="Close" onClick={onClose}>
          <Icon name="x" />
        </button>
      </header>

      {(shownPause || shownFailure || session.error) && (
        <div className="popup-band">
          {shownPause && (
            <form className="popup-pause" onSubmit={pauseTicket}>
              <label className="field-label" htmlFor="pause-note">
                Waiting for
              </label>
              <input
                id="pause-note"
                className="input"
                autoFocus
                maxLength={200}
                placeholder="What are you waiting for? (optional)"
                value={shownPause.note}
                onChange={(event) => setPauseDraft({ sessionId: session.id, note: event.target.value })}
              />
              <button type="submit" className="btn btn-primary" disabled={busy}>
                Pause Ticket
              </button>
              <button type="button" className="btn" disabled={busy} onClick={() => setPauseDraft(null)}>
                Cancel
              </button>
            </form>
          )}
          {shownFailure && (
            <p className="err" role="alert">
              {shownFailure}
            </p>
          )}
          {session.error && <p className="err">{session.error}</p>}
        </div>
      )}

      {hasRail && lead && (
        <TicketRail
          lead={lead}
          shownId={session.id}
          sessionsById={sessionsById}
          busy={busy}
          isStopClicked={stoppedLeadId === lead.id}
          onOpenSession={onOpenSession}
          onStopWorkers={() => stopWorkers(lead.id)}
          onResumeWorkers={() => resumeWorkers(lead.id)}
        />
      )}

      <div className="popup-overview" role="tabpanel" id="view-overview" aria-labelledby="view-tab-overview" hidden={view !== "overview"}>
        <Overview session={session} sessionsById={sessionsById} updates={updates} updatesVersion={updatesVersion} onOpenSession={onOpenSession} />
        {view === "overview" && <AgentPages key={session.id} query={`session=${session.id}`} />}
      </div>
      <div className="popup-terminal" role="tabpanel" id="view-terminal" aria-labelledby="view-tab-terminal" hidden={view !== "terminal"}>
        <SessionTerminal session={session} />
      </div>
      <div className="popup-details" role="tabpanel" id="view-details" aria-labelledby="view-tab-details" hidden={view !== "details"}>
        <DetailFacts session={session} />
        <CopyText label="Focus" text={session.copy.focus} testId="copy-focus" emptyText="no agent pane yet" />
        <CopyText label="Resume" text={session.copy.resume} testId="copy-resume" emptyText="no claude session yet" />
      </div>
    </Sheet>
  );
}
