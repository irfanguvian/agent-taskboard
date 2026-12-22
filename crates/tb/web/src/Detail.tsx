import { FormEvent, useEffect, useRef, useState } from "react";
import CopyText from "./CopyText";
import { NeedButton, getNeedText } from "./NeedsYou";
import Overview from "./Overview";
import Sheet from "./Sheet";
import SlashField from "./SlashField";
import Terminal from "./Terminal";
import TicketRail from "./TicketRail";
import { Icon } from "./icons";
import { getPausedSince, getWatchingText } from "./family";
import { MateUpdate, PHASE_LABELS, Session, formatRunTime, formatTime, getJson, sendRequest } from "./api";

interface DetailProps {
  session: Session;
  sessionsById: Map<number, Session>;
  groupName: string;
  mateUpdates: MateUpdate[];
  updatesVersion: number;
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

function getClaudeSessionIds(session: Session): string[] {
  const { claude_session_id, claude_session_ids } = session;
  return [...new Set(claude_session_id ? [...claude_session_ids, claude_session_id] : claude_session_ids)];
}

export default function Detail({ session, sessionsById, groupName, mateUpdates, updatesVersion, onOpenSession, onChanged, onClose }: DetailProps) {
  const [drafts, setDrafts] = useState<Map<number, string>>(new Map());
  const [chosenView, setChosenView] = useState<View | null>(null);
  const [stoppedLeadId, setStoppedLeadId] = useState<number | null>(null);
  const [pauseDraft, setPauseDraft] = useState<{ sessionId: number; note: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<{ sessionId: number; text: string } | null>(null);
  const claudeSessionIds = getClaudeSessionIds(session);
  const isDone = session.phase === "done";
  const canStop = !session.stopped && !session.closed && !isDone;
  const parent = session.parent ?? null;
  const lead = parent === null ? session : (sessionsById.get(parent.id) ?? null);
  const hasRail = lead !== null && ((lead.workers ?? []).length > 0 || (lead.up_next ?? []).length > 0);
  const view = chosenView ?? (session.closed ? "terminal" : "overview");
  const message = drafts.get(session.id) ?? "";
  const statusText = session.paused ? "Paused" : (getWatchingText(session) ?? PHASE_LABELS[session.phase]);
  const shownPause = canStop && pauseDraft?.sessionId === session.id ? pauseDraft : null;
  const isPauseShown = shownPause !== null;
  const contentRef = useRef<HTMLDivElement>(null);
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

  useEffect(() => {
    if (!isPauseShown && document.activeElement === document.body) {
      contentRef.current?.closest<HTMLElement>('[role="dialog"]')?.focus();
    }
  }, [isPauseShown]);

  function setMessage(text: string, sessionId: number = session.id) {
    setDrafts((current) => new Map(current).set(sessionId, text));
  }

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

  async function sendMessage(event: FormEvent) {
    event.preventDefault();
    if (message.trim() === "") return;
    const sessionId = session.id;
    const isSent = session.first_mate
      ? await runRequest("/api/firstmate/message", { text: message })
      : await runAction("send", { text: message });
    if (isSent) setMessage("", sessionId);
  }

  return (
    <Sheet label={`Session ${session.title}`} testId="detail" isBottom isWide onClose={onClose}>
      <div ref={contentRef} className={hasRail ? "split" : "split split-single"}>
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
        <div className="detail-main">
          <div className="card-head detail-head">
            <div className="detail-title">
              {parent && !hasRail && (
                <button type="button" className="link-btn" onClick={() => onOpenSession(parent.id)}>
                  Back to {parent.title}
                </button>
              )}
              <h2 className="sheet-title">{session.title}</h2>
              <p className="t-footnote subtle">
                {groupName ? `${groupName} · ` : ""}
                {statusText}
              </p>
            </div>
            <div className="actions">
              {session.queued && session.error && (
                <button type="button" className="btn btn-gray btn-sm" disabled={busy} onClick={() => runAction("retry")}>
                  Retry
                </button>
              )}
              {session.queued && !session.stopped && (
                <button
                  type="button"
                  className="btn btn-gray btn-sm"
                  disabled={busy}
                  onClick={() => runAction("priority", { to: "top" })}
                >
                  Move to top
                </button>
              )}
              {session.queued && !session.stopped && (
                <button type="button" className="btn btn-gray btn-sm" disabled={busy} onClick={() => runAction("priority", { to: "up" })}>
                  Move up
                </button>
              )}
              {session.queued && !session.stopped && (
                <button type="button" className="btn btn-gray btn-sm" disabled={busy} onClick={() => runAction("priority", { to: "down" })}>
                  Move down
                </button>
              )}
              {canStop && (
                <button
                  type="button"
                  className="btn btn-gray btn-sm"
                  disabled={busy}
                  aria-expanded={isPauseShown}
                  onClick={() => setPauseDraft(isPauseShown ? null : { sessionId: session.id, note: "" })}
                >
                  Pause
                </button>
              )}
              {session.stopped && (
                <button type="button" className="btn btn-gray btn-sm" disabled={busy} onClick={() => runAction("resume")}>
                  Resume
                </button>
              )}
              {isDone && !session.first_mate && (
                <button type="button" className="btn btn-gray btn-sm" disabled={busy} onClick={() => runAction("reopen")}>
                  Resume
                </button>
              )}
              {!isDone && (
                <button type="button" className="btn btn-gray btn-sm" disabled={busy} onClick={() => runAction("done")}>
                  Done
                </button>
              )}
              <button type="button" className="icon-btn" aria-label="Close" onClick={onClose}>
                <Icon name="x" />
              </button>
            </div>
          </div>

          {shownPause && (
            <form className="inline-form pause-form" onSubmit={pauseTicket}>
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
              <button type="submit" className="btn" disabled={busy}>
                Pause Ticket
              </button>
              <button type="button" className="btn btn-gray" disabled={busy} onClick={() => setPauseDraft(null)}>
                Cancel
              </button>
            </form>
          )}
          {failure?.sessionId === session.id && (
            <p className="err" role="alert">
              {failure.text}
            </p>
          )}
          {session.error && <p className="err">{session.error}</p>}

          {session.waiting && (
            <div className="needs">
              <div className="need">
                <div className="need-text">
                  <span className="cell-title">Needs You</span>
                  <span className="cell-sub">{getNeedText(session)}</span>
                </div>
                <NeedButton session={session} fallbackLabel="Open Terminal" onFallback={() => setChosenView("terminal")} />
              </div>
            </div>
          )}

          {session.paused && (
            <div className="card pause-block">
              {session.pause_note && <p className="cell-title">Waiting for: {session.pause_note}</p>}
              <p className="t-footnote subtle">Paused{getPausedSince(session)}</p>
              <CopyText label="Resume in terminal" text={`tb resume ${session.id}`} testId="copy-tb-resume" emptyText="" />
            </div>
          )}

          <div className="seg detail-tabs" role="tablist" aria-label="Session view">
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

          <div className="detail-views">
            <div className="view-panel" role="tabpanel" id="view-overview" aria-labelledby="view-tab-overview" hidden={view !== "overview"}>
                <Overview
                  session={session}
                  sessionsById={sessionsById}
                  updates={updates}
                  updatesVersion={updatesVersion}
                  onOpenSession={onOpenSession}
                />
            </div>

            <div className="view-panel view-terminal" role="tabpanel" id="view-terminal" aria-labelledby="view-tab-terminal" hidden={view !== "terminal"}>
              {session.closed ? (
                <pre className="last-screen" data-testid="last-screen">
                  {session.last_screen ?? "No saved screen."}
                </pre>
              ) : session.agent_name ? (
                <Terminal key={session.id} sessionId={session.id} />
              ) : (
                <p className="subtle">The live terminal shows here once the session starts.</p>
              )}
            </div>

            <div className="view-panel" role="tabpanel" id="view-details" aria-labelledby="view-tab-details" hidden={view !== "details"}>
              <dl className="facts">
                <dt>Last step</dt>
                <dd data-testid="detail-activity">
                  {session.activity ? (
                    <>
                      {session.activity.text}
                      {session.activity.at !== null && <span className="subtle"> · {formatTime(session.activity.at)}</span>}
                    </>
                  ) : (
                    <span className="subtle">none yet</span>
                  )}
                </dd>
                <dt>Shells running</dt>
                <dd data-testid="detail-background">
                  {(session.background ?? []).length === 0 ? (
                    <span className="subtle">none</span>
                  ) : (
                    <ul className="shell-rows">
                      {session.background.map((shell, index) => (
                        <li key={`${index}-${shell.label}`}>
                          <code>{shell.label}</code>
                          <span className="subtle"> · {formatRunTime(Date.now() / 1000 - shell.since)}</span>
                        </li>
                      ))}
                    </ul>
                  )}
                </dd>
                <dt>Claude session</dt>
                <dd>
                  {claudeSessionIds.length === 0 ? (
                    <span className="subtle">none yet</span>
                  ) : (
                    claudeSessionIds.map((id) => <code key={id}>{id}</code>)
                  )}
                </dd>
                <dt>Branch</dt>
                <dd>{session.branch ? <code>{session.branch}</code> : <span className="subtle">none yet</span>}</dd>
                <dt>Scope</dt>
                <dd>{session.scope ?? <span className="subtle">not set</span>}</dd>
              </dl>

              <div className="copies">
                <CopyText label="Focus" text={session.copy.focus} testId="copy-focus" emptyText="no agent pane yet" />
                <CopyText label="Resume" text={session.copy.resume} testId="copy-resume" emptyText="no claude session yet" />
              </div>
            </div>
          </div>

          {!session.closed && (
            <form className="inline-form send-form" onSubmit={sendMessage}>
              <SlashField
                className="input"
                ariaLabel="Message to the session"
                placeholder={session.first_mate ? "Tell First mate · / for skills" : "Send a message · / for skills"}
                repo={session.repo}
                opensUp
                value={message}
                onValueChange={(text) => setMessage(text)}
              />
              <button type="submit" className="btn btn-tinted" disabled={busy || message.trim() === ""}>
                <Icon name="send" />
                Send
              </button>
            </form>
          )}
        </div>
      </div>
    </Sheet>
  );
}
