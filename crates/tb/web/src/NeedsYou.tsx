import { ReactNode } from "react";
import { WAITING_ON } from "./Board";
import { Session, formatRunTime } from "./api";
import { getNeedAction } from "./family";

export function getNeedText(session: Session): string {
  const action = getNeedAction(session);
  if (action) return action.label === "Open Verdict" ? "Verdict is ready for you" : "Plan waits for your answer";
  return `Waits for ${WAITING_ON[session.waiting_source ?? ""] ?? "your reply"}`;
}

interface NeedButtonProps {
  session: Session;
  fallbackLabel: string;
  onFallback: () => void;
}

export function NeedButton({ session, fallbackLabel, onFallback }: NeedButtonProps) {
  const action = getNeedAction(session);
  if (action) {
    return (
      <a className="btn btn-sm" href={action.href} target="_blank" rel="noopener noreferrer">
        {action.label}
      </a>
    );
  }
  return (
    <button type="button" className="btn btn-sm" onClick={onFallback}>
      {fallbackLabel}
    </button>
  );
}

interface NeedTicketProps {
  session: Session;
  place: string | undefined;
  hasPill?: boolean;
  children: ReactNode;
}

export function NeedTicket({ session, place, hasPill = false, children }: NeedTicketProps) {
  return (
    <div className="need" data-testid={`need-${session.id}`}>
      {hasPill && (
        <span className="pill hue-peach">
          <span>Needs You</span>
        </span>
      )}
      <div className="need-text">
        <span className="cell-title">{session.title}</span>
        <span className="cell-sub">
          {getNeedText(session)}
          {place ? ` · ${place}` : ""}
        </span>
      </div>
      {session.waiting_since != null && (
        <span className="t-footnote need-since num">{formatRunTime(Date.now() / 1000 - session.waiting_since)}</span>
      )}
      {children}
    </div>
  );
}

interface NeedsYouProps {
  sessions: Session[];
  groupNames: Map<number, string>;
  onOpenSession: (id: number) => void;
}

export default function NeedsYou({ sessions, groupNames, onOpenSession }: NeedsYouProps) {
  return (
    <section className="needs" aria-label="Needs You">
      {sessions.map((session) => (
        <NeedTicket key={session.id} session={session} place={session.parent?.title ?? groupNames.get(session.group_id)} hasPill>
          <NeedButton session={session} fallbackLabel="Open Session" onFallback={() => onOpenSession(session.id)} />
        </NeedTicket>
      ))}
    </section>
  );
}
