import { WAITING_ON } from "./Board";
import { Session, formatRunTime } from "./api";
import { getNeedAction } from "./family";
import { Glyph } from "./icons";

export function getNeedText(session: Session): string {
  const action = getNeedAction(session);
  if (action) return action.label === "Open Verdict" ? "Verdict is ready for you" : "Plan waits for your answer";
  return `Waits for ${WAITING_ON[session.waiting_source ?? ""] ?? "your reply"}`;
}

interface NeedButtonProps {
  session: Session;
  fallbackLabel: string;
  onFallback?: () => void;
}

export function NeedButton({ session, fallbackLabel, onFallback }: NeedButtonProps) {
  const action = getNeedAction(session);
  if (action) {
    return (
      <a className="btn" href={action.href} target="_blank" rel="noopener noreferrer">
        {action.label}
      </a>
    );
  }
  if (!onFallback) return null;
  return (
    <button type="button" className="btn" onClick={onFallback}>
      {fallbackLabel}
    </button>
  );
}

interface NeedsYouProps {
  sessions: Session[];
  groupNames: Map<number, string>;
  onOpenSession: (id: number) => void;
}

export default function NeedsYou({ sessions, groupNames, onOpenSession }: NeedsYouProps) {
  return (
    <section className="board-needs" aria-label="Needs You">
      {sessions.map((session) => {
        const text = getNeedText(session);
        const place = session.parent?.title ?? groupNames.get(session.group_id) ?? "";
        return (
          <div key={session.id} className="board-need" data-testid={`need-${session.id}`}>
            <Glyph look="needs" />
            <span className="board-need-title cut" title={session.title}>
              {session.title}
            </span>
            <span className="board-need-text cut" title={text}>
              {text}
            </span>
            <span className="board-need-place cut" title={place}>
              {place}
            </span>
            <span className="board-need-time num">
              {session.waiting_since != null && formatRunTime(Date.now() / 1000 - session.waiting_since)}
            </span>
            <NeedButton session={session} fallbackLabel="Open Session" onFallback={() => onOpenSession(session.id)} />
          </div>
        );
      })}
    </section>
  );
}
