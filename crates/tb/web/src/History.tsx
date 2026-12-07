import CopyText from "./CopyText";
import { Group, Session, formatTime } from "./api";

interface HistoryProps {
  sessions: Session[];
  groups: Group[];
}

export default function History({ sessions, groups }: HistoryProps) {
  const groupNames = new Map(groups.map((group) => [group.id, group.name]));

  if (sessions.length === 0) {
    return (
      <div className="card empty-state">
        <p className="empty-title">No finished sessions yet</p>
        <p>Sessions you mark as Done show up here with their resume command.</p>
      </div>
    );
  }

  return (
    <ul className="card card-flush rows history">
      {sessions.map((session) => (
        <li key={session.id} className="history-row" data-testid={`history-${session.id}`}>
          <div className="history-main">
            <span className="cell-title">{session.title}</span>
            <span className="t-footnote subtle">
              {groupNames.get(session.group_id) ?? ""}
              {session.ended_at !== null && ` · ended ${formatTime(session.ended_at)}`}
            </span>
          </div>
          <div className="history-ids">
            {session.claude_session_ids.length === 0 ? (
              <span className="t-footnote subtle">no claude session</span>
            ) : (
              session.claude_session_ids.map((id) => <code key={id}>{id}</code>)
            )}
          </div>
          <CopyText label="Resume" text={session.copy.resume} testId="copy-resume" emptyText="no claude session yet" />
        </li>
      ))}
    </ul>
  );
}
