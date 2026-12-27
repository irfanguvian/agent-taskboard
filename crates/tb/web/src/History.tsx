import { useState } from "react";
import CopyText from "./CopyText";
import ScreenHead from "./ScreenHead";
import Sheet from "./Sheet";
import { Group, Session, SessionPage, sendRequest } from "./api";
import { formatDay } from "./moments";
import { getResultText } from "./runs";

const RECENT_SECONDS = 7 * 86_400;

interface HistoryProps {
  sessions: Session[];
  groups: Group[];
  onOpen: (session: Session) => void;
  onChanged: () => void;
}

function getVerdictPage(session: Session): SessionPage | undefined {
  return session.pages.filter((page) => page.verdict).sort((first, second) => second.touched_at - first.touched_at)[0];
}

function getHistoryGroups(sessions: Session[]): { name: string; sessions: Session[] }[] {
  const oldest = Date.now() / 1000 - RECENT_SECONDS;
  const isRecent = (session: Session) => session.ended_at != null && session.ended_at >= oldest;
  return [
    { name: "Last 7 Days", sessions: sessions.filter(isRecent) },
    { name: "Older, Context Only", sessions: sessions.filter((session) => !isRecent(session)) },
  ].filter((group) => group.sessions.length > 0);
}

interface HistoryRowProps {
  session: Session;
  groupName: string;
  isChecked: boolean;
  isBusy: boolean;
  onToggle: () => void;
  onOpen: () => void;
  onReopen: () => void;
}

function HistoryRow({ session, groupName, isChecked, isBusy, onToggle, onOpen, onReopen }: HistoryRowProps) {
  const verdictPage = getVerdictPage(session);
  const { verdict } = session;
  return (
    <tr className="history-row" data-testid={`history-${session.id}`} onClick={onOpen}>
      <td className="history-tick" onClick={(event) => event.stopPropagation()}>
        <input type="checkbox" className="check" aria-label={`Select ${session.title}`} checked={isChecked} onChange={onToggle} />
      </td>
      <td>
        <button type="button" className="history-title" aria-haspopup="dialog">
          <span className="history-name cut" title={session.title}>
            {session.title}
          </span>
          {verdict && (
            <span className="subtle cut" title={getResultText(verdict)}>
              {verdict.word && (
                <>
                  <span className="word" data-word={verdict.word}>
                    {verdict.word}
                  </span>{" "}
                </>
              )}
              {verdict.text}
            </span>
          )}
        </button>
      </td>
      <td className="history-group muted">
        <span className="history-cell cut" title={groupName}>
          {groupName}
        </span>
      </td>
      <td className="history-ended muted">{session.ended_at != null && `Ended ${formatDay(session.ended_at)}`}</td>
      <td className="history-ids subtle">
        {session.claude_session_ids.length === 0
          ? "no claude session"
          : session.claude_session_ids.map((id) => (
              <code key={id} className="history-cell cut" title={id}>
                {id}
              </code>
            ))}
      </td>
      <td className="history-end" onClick={(event) => event.stopPropagation()}>
        <div className="history-actions">
          {verdictPage && (
            <a href={`/api/pages/${verdictPage.id}`} target="_blank" rel="noopener noreferrer">
              Verdict
            </a>
          )}
          {session.copy.resume !== null && (
            <CopyText label="Resume" text={session.copy.resume} testId="copy-resume" emptyText="no claude session yet" />
          )}
          {!session.first_mate && (
            <button type="button" className="btn" disabled={isBusy} onClick={onReopen}>
              Resume
            </button>
          )}
        </div>
      </td>
    </tr>
  );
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

  return (
    <>
      <ScreenHead
        title="History"
        subtitle={`${sessions.length} finished ${sessions.length === 1 ? "agent" : "agents"}. After 7 days only the context stays`}
      />
      <div className="scroll">
        <div className="pad">
          {sessions.length === 0 && <p className="empty">Agents show here once you mark them as Done.</p>}
          {sessions.length > 0 && (
            <div className="history-tools">
              <label className="history-all">
                <input type="checkbox" className="check" checked={isAllSelected} onChange={toggleAll} />
                Select all
              </label>
              <button type="button" className="btn btn-danger" disabled={selectedIds.length === 0} onClick={() => setIsConfirming(true)}>
                Delete {selectedIds.length}
              </button>
            </div>
          )}
          {failure !== null && (
            <p className="err" role="alert">
              {failure}
            </p>
          )}
          {getHistoryGroups(sessions).map((group) => (
            <section key={group.name} aria-label={group.name}>
              <h2 className="history-group-name">
                {group.name} <span className="num">{group.sessions.length}</span>
              </h2>
              <table className="table history-table">
                <tbody>
                  {group.sessions.map((session) => (
                    <HistoryRow
                      key={session.id}
                      session={session}
                      groupName={groupNames.get(session.group_id) ?? ""}
                      isChecked={checkedIds.has(session.id)}
                      isBusy={busy}
                      onToggle={() => toggleSession(session.id)}
                      onOpen={() => onOpen(session)}
                      onReopen={() => reopenSession(session.id)}
                    />
                  ))}
                </tbody>
              </table>
            </section>
          ))}
        </div>
      </div>
      {isConfirming && (
        <Sheet labelledBy="delete-sessions-title" onClose={() => setIsConfirming(false)}>
          <h2 className="sheet-title" id="delete-sessions-title">
            Delete sessions
          </h2>
          <p className="sheet-sub">
            Delete {selectedIds.length} {selectedIds.length === 1 ? "session" : "sessions"}? This can't be undone.
          </p>
          <div className="sheet-actions">
            <button type="button" className="btn" onClick={() => setIsConfirming(false)}>
              Cancel
            </button>
            <button type="button" className="btn btn-danger" disabled={busy} onClick={deleteSelectedSessions}>
              Delete
            </button>
          </div>
        </Sheet>
      )}
    </>
  );
}
