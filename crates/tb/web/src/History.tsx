import { useState } from "react";
import CopyText from "./CopyText";
import Sheet from "./Sheet";
import { Icon } from "./icons";
import { Group, Session, SessionPage, formatTime, sendRequest } from "./api";

interface HistoryProps {
  sessions: Session[];
  groups: Group[];
  onOpen: (session: Session) => void;
  onChanged: () => void;
}

function getVerdictPage(session: Session): SessionPage | undefined {
  return session.pages.filter((page) => page.verdict).sort((first, second) => second.touched_at - first.touched_at)[0];
}

export default function History({ sessions, groups, onOpen, onChanged }: HistoryProps) {
  const [checkedIds, setCheckedIds] = useState<Set<number>>(new Set());
  const [isConfirming, setIsConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const groupNames = new Map(groups.map((group) => [group.id, group.name]));
  const selectedIds = sessions.filter((session) => checkedIds.has(session.id)).map((session) => session.id);
  const isAllSelected = sessions.length > 0 && selectedIds.length === sessions.length;

  function toggleSession(sessionId: number) {
    setCheckedIds((current) => {
      const next = new Set(current);
      if (!next.delete(sessionId)) next.add(sessionId);
      return next;
    });
  }

  function toggleAll() {
    setCheckedIds(isAllSelected ? new Set() : new Set(sessions.map((session) => session.id)));
  }

  async function deleteSelectedSessions() {
    setBusy(true);
    const error = await sendRequest("/api/history/delete", "POST", { ids: selectedIds });
    setBusy(false);
    setFailure(error);
    setIsConfirming(false);
    if (error !== null) return;
    setCheckedIds(new Set());
    onChanged();
  }

  async function reopenSession(sessionId: number) {
    setBusy(true);
    const error = await sendRequest(`/api/sessions/${sessionId}/reopen`, "POST");
    setBusy(false);
    setFailure(error);
    if (error === null) onChanged();
  }

  if (sessions.length === 0) {
    return (
      <div className="card empty-state">
        <p className="empty-title">No finished sessions yet</p>
        <p>Sessions you mark as Done show up here with their resume command.</p>
      </div>
    );
  }

  return (
    <>
      <div className="history-tools">
        <label className="switch-row">
          <input type="checkbox" className="check" checked={isAllSelected} onChange={toggleAll} />
          Select all
        </label>
        <button
          type="button"
          className="btn btn-danger btn-sm"
          disabled={selectedIds.length === 0}
          onClick={() => setIsConfirming(true)}
        >
          Delete {selectedIds.length}
        </button>
      </div>
      {failure !== null && (
        <p className="err" role="alert">
          {failure}
        </p>
      )}
      <ul className="card card-flush rows history">
        {sessions.map((session) => {
          const verdictPage = getVerdictPage(session);
          return (
            <li key={session.id} className="history-row" data-testid={`history-${session.id}`} onClick={() => onOpen(session)}>
              <input
                type="checkbox"
                className="check"
                aria-label={`Select ${session.title}`}
                checked={checkedIds.has(session.id)}
                onClick={(event) => event.stopPropagation()}
                onChange={() => toggleSession(session.id)}
              />
              <div className="history-body">
                <button type="button" className="history-main" aria-haspopup="dialog">
                  <span className="cell-title">{session.title}</span>
                  <span className="t-footnote subtle">
                    {groupNames.get(session.group_id) ?? ""}
                    {session.ended_at !== null && ` · ended ${formatTime(session.ended_at)}`}
                  </span>
                </button>
                <div className="history-ids">
                  {session.claude_session_ids.length === 0 ? (
                    <span className="t-footnote subtle">no claude session</span>
                  ) : (
                    session.claude_session_ids.map((id) => <code key={id}>{id}</code>)
                  )}
                </div>
                <div className="history-links" onClick={(event) => event.stopPropagation()}>
                  {!session.first_mate && (
                    <button
                      type="button"
                      className="btn btn-tinted btn-sm"
                      disabled={busy}
                      onClick={() => reopenSession(session.id)}
                    >
                      <Icon name="play" />
                      Resume
                    </button>
                  )}
                  <CopyText label="Resume" text={session.copy.resume} testId="copy-resume" emptyText="no claude session yet" />
                  {verdictPage && (
                    <a href={`/api/pages/${verdictPage.id}`} target="_blank" rel="noopener noreferrer">
                      Verdict
                      <Icon name="external" />
                    </a>
                  )}
                </div>
              </div>
            </li>
          );
        })}
      </ul>
      {isConfirming && (
        <Sheet labelledBy="delete-sessions-title" onClose={() => setIsConfirming(false)}>
          <h2 className="sheet-title" id="delete-sessions-title">
            Delete sessions
          </h2>
          <p className="sheet-sub">
            Delete {selectedIds.length} {selectedIds.length === 1 ? "session" : "sessions"}? This can't be undone.
          </p>
          <div className="sheet-actions">
            <button type="button" className="btn btn-gray" onClick={() => setIsConfirming(false)}>
              Cancel
            </button>
            <button type="button" className="btn btn-danger-fill" disabled={busy} onClick={deleteSelectedSessions}>
              Delete
            </button>
          </div>
        </Sheet>
      )}
    </>
  );
}
